use super::catalog::{identity_key, AccountRecord, Catalog, Instance};
use super::skydive;
use super::transfer::binding;
use anyhow::{ensure, Context, Result};
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(super) use super::settings::Options;

pub(super) struct Store {
    root: PathBuf,
    pub instances: Vec<Instance>,
    pub accounts: Vec<AccountRecord>,
    _lock: File,
}

pub(super) fn private_dir(path: &Path) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            let meta = path.symlink_metadata()?;
            ensure!(
                meta.is_dir() && !meta.is_symlink(),
                "实例目录存在符号链接或同名文件"
            );
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

pub(super) fn check_file(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Ok(meta) => ensure!(
            meta.is_file() && meta.nlink() == 1,
            "实例文件存在重定向或同名目录"
        ),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

pub(super) fn write_private(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let temp = path.with_file_name(format!(".{}.tmp", Uuid::new_v4()));
    let mut f = File::options()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&temp)?;
    let result = (|| {
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    Ok(result?)
}

fn safe_home(home: &Path) -> bool {
    home.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn legacy_unused(home: &Path, work: &Path) -> bool {
    let absent = |p: &Path| {
        p.symlink_metadata()
            .is_err_and(|e| e.kind() == ErrorKind::NotFound)
    };
    if !absent(work) {
        return false;
    }
    if absent(home) {
        return true;
    }
    if !safe_home(home) {
        return false;
    }
    for child in ["desktop", "skydive", "sessions", "archived_sessions"] {
        let path = home.join(child);
        if !absent(&path)
            && (!safe_home(&path) || !fs::read_dir(path).is_ok_and(|mut r| r.next().is_none()))
        {
            return false;
        }
    }
    true
}

impl Store {
    pub fn open(user: &Path) -> Result<Self> {
        ensure!(
            user.is_absolute() && user.is_dir(),
            "无法确定 macOS 用户主目录"
        );
        let support = user.join("Library/Application Support");
        fs::create_dir_all(&support)?;
        let root = support.join("CodexDock");
        private_dir(&root)?;
        let lock = root.join(".instances.lock");
        check_file(&lock)?;
        let lock = File::options()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(lock)?;
        lock.lock()?;
        for name in ["instances", "accounts", "workspaces"] {
            private_dir(&root.join(name))?;
        }
        let path = root.join("instances.json");
        check_file(&path)?;
        let mut migrated = false;
        let catalog = match fs::read(&path) {
            Ok(bytes) if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[') => {
                let old: Vec<Instance> =
                    serde_json::from_slice(&bytes).context("无法读取旧版资料，已保留原文件")?;
                let catalog = Catalog::migrate(old, |item| {
                    let home = root.join("instances").join(item.id.to_string());
                    let work = root.join("workspaces").join(item.id.to_string());
                    let unused = legacy_unused(&home, &work);
                    let login = if unused {
                        binding(&home).ok().flatten().map(|b| b.identity)
                    } else {
                        None
                    };
                    Ok((unused, login))
                })?;
                let backup = root.join("instances.before-v2.json");
                check_file(&backup)?;
                if !backup.try_exists()? {
                    write_private(&backup, &bytes, 0o600)?;
                }
                migrated = true;
                catalog
            }
            Ok(bytes) => serde_json::from_slice(&bytes).context("无法读取账号库，已保留原文件")?,
            Err(e) if e.kind() == ErrorKind::NotFound => Catalog {
                schema: 2,
                instances: vec![],
                accounts: vec![],
            },
            Err(e) => return Err(e.into()),
        };
        catalog.validate()?;
        let mut store = Self {
            root,
            instances: catalog.instances,
            accounts: catalog.accounts,
            _lock: lock,
        };
        if store.reconcile() || migrated {
            store.commit()?;
        }
        Ok(store)
    }

    pub fn account(&self, id: Uuid) -> Result<&AccountRecord> {
        self.accounts
            .iter()
            .find(|a| a.id == id)
            .context("找不到账号，请刷新账号库")
    }

    pub fn profile(&self, id: Uuid) -> Result<&Instance> {
        self.get(id)
            .or_else(|_| self.account(id).map(|a| &a.profile))
    }

    pub fn bound(&self, id: Uuid) -> Option<&AccountRecord> {
        self.accounts.iter().find(|a| a.owner == Some(id))
    }

    pub fn own_home(&self, a: &AccountRecord) -> PathBuf {
        self.root
            .join(if a.legacy_home {
                "instances"
            } else {
                "accounts"
            })
            .join(a.id.to_string())
    }

    // Rebuild links from live file identities, never from display names.
    fn reconcile(&mut self) -> bool {
        let mut changed = false;
        for index in 0..self.accounts.len() {
            let row = &self.accounts[index];
            if row.key.is_some() {
                continue;
            }
            let home = self.own_home(row);
            if !safe_home(&home) {
                continue;
            }
            if let Ok(Some(proof)) = binding(&home) {
                let key = identity_key(&proof.identity);
                let row = &mut self.accounts[index];
                row.email = Some(proof.identity.0);
                row.key = Some(key);
                changed = true;
            }
        }
        for item in &self.instances {
            let home = self.root.join("instances").join(item.id.to_string());
            if !safe_home(&home) {
                continue;
            }
            let Ok(Some(proof)) = binding(&home) else {
                continue;
            };
            let key = identity_key(&proof.identity);
            let position = self
                .accounts
                .iter()
                .position(|a| a.key.as_ref() == Some(&key))
                .or_else(|| {
                    self.accounts.iter().position(|a| {
                        a.key.is_none()
                            && a.email.as_ref() == Some(&proof.identity.0)
                            && !self
                                .own_home(a)
                                .join("auth.json")
                                .try_exists()
                                .unwrap_or(true)
                    })
                });
            if let Some(index) = position {
                let a = &self.accounts[index];
                if a.owner.is_some()
                    || self
                        .own_home(a)
                        .join("auth.json")
                        .try_exists()
                        .unwrap_or(true)
                {
                    continue;
                }
                let a = &mut self.accounts[index];
                if a.key.is_none() {
                    a.key = Some(key);
                    changed = true;
                }
                a.owner = Some(item.id);
            } else {
                let email = proof.identity.0;
                self.accounts.push(AccountRecord {
                    profile: Instance {
                        id: Uuid::new_v4(),
                        name: email.clone(),
                        project: None,
                        options: Options::default(),
                    },
                    email: Some(email),
                    key: Some(key),
                    legacy_home: false,
                    owner: Some(item.id),
                });
                changed = true;
            }
        }
        changed
    }

    pub fn save_account(
        &mut self,
        id: Option<Uuid>,
        name: &str,
        email: &str,
        options: Options,
    ) -> Result<Uuid> {
        let email = super::records::email_address(email)?;
        let name = if name.trim().is_empty() {
            &email
        } else {
            name.trim()
        };
        ensure!(
            name.chars().count() <= 64 && !name.chars().any(char::is_control),
            "账号别名最多 64 个字符"
        );
        let options = options.validated()?;
        let old = id.map(|i| self.account(i)).transpose()?;
        ensure!(
            old.is_some_and(|a| a.options.archived) == options.archived,
            "归档状态已变化，请刷新"
        );
        if !old.is_some_and(|a| a.email.as_ref() == Some(&email)) {
            ensure!(
                !self
                    .accounts
                    .iter()
                    .any(|a| a.email.as_ref() == Some(&email) && Some(a.id) != id),
                "该邮箱已在账号库中"
            );
            if let Some(a) = old {
                ensure!(
                    a.key.is_none() && !self.home(a.id).join("auth.json").try_exists()?,
                    "已登录账号不能修改邮箱"
                );
            }
        }
        let profile = Instance {
            id: id.unwrap_or_else(Uuid::new_v4),
            name: name.to_owned(),
            project: None,
            options,
        };
        let saved = profile.id;
        if let Some(a) = self.accounts.iter_mut().find(|a| a.id == saved) {
            a.profile = profile;
            a.email = Some(email);
        } else {
            self.accounts.push(AccountRecord {
                profile,
                email: Some(email),
                key: None,
                legacy_home: false,
                owner: None,
            });
        }
        self.commit()?;
        Ok(saved)
    }

    pub fn effective(&self, id: Uuid) -> Result<Options> {
        let mut opts = self.profile(id)?.options.clone();
        if let Some(a) = self.bound(id) {
            opts.flagged |= a.options.flagged;
            if !a.options.background_route().is_empty() {
                opts.task_proxy = a.options.background_route().to_owned();
            }
        } else if let Some(owner) = self.account(id).ok().and_then(|a| a.owner) {
            let unit = self.get(owner)?;
            if opts.background_route().is_empty() {
                opts.task_proxy = unit.options.background_route().to_owned();
            }
        }
        Ok(opts)
    }

    pub fn classify(&mut self, id: Uuid, email: Option<&str>) -> Result<()> {
        if let Some(raw) = email {
            let mail = super::records::email_address(raw)?;
            let unit = self.get(id)?;
            let home = self.home(id);
            ensure!(
                unit.project.is_none()
                    && legacy_unused(&home, &self.workdir(unit))
                    && !home.join("auth.json").try_exists()?,
                "仅可整理没有项目、历史或登录的空实例"
            );
            ensure!(
                !self
                    .accounts
                    .iter()
                    .any(|a| a.email.as_deref() == Some(&mail)),
                "账号库中已有该邮箱"
            );
            let _lock = super::switch::idle(&self.prepare_home(id)?)?;
            self.accounts.push(AccountRecord {
                profile: unit.clone(),
                key: None,
                owner: None,
                legacy_home: true,
                email: Some(mail),
            });
            self.instances.retain(|i| i.id != id);
        } else {
            let row = self.account(id)?;
            ensure!(
                row.legacy_home && row.owner.is_none(),
                "仅支持还原未绑定的旧版记录"
            );
            ensure!(
                !self.instances.iter().any(|i| i.name == row.name),
                "已有同名实例，请先改名"
            );
            let _lock = super::switch::idle(&self.prepare_home(id)?)?;
            self.instances.push(row.profile.clone());
            self.accounts.retain(|a| a.id != id);
        }
        self.commit()
    }

    pub fn get(&self, id: Uuid) -> Result<&Instance> {
        self.instances
            .iter()
            .find(|item| item.id == id)
            .context("找不到该实例，请刷新")
    }

    pub fn save(&mut self, id: Option<Uuid>, name: &str, project: Option<PathBuf>) -> Result<Uuid> {
        let options = match id {
            Some(id) => self.get(id)?.options.clone(),
            None => Options::default(),
        };
        self.configure(id, name, project, options)
    }

    pub fn configure(
        &mut self,
        id: Option<Uuid>,
        name: &str,
        project: Option<PathBuf>,
        options: Options,
    ) -> Result<Uuid> {
        let options = options.validated()?;
        let archived = match id {
            Some(id) => self.get(id)?.options.archived,
            None => false,
        };
        ensure!(
            options.archived == archived,
            "归档状态已变化，请刷新账号库后重试"
        );
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control),
            "请输入 1 至 64 个字符的实例名称"
        );
        ensure!(
            !self
                .instances
                .iter()
                .any(|i| i.name == name && Some(i.id) != id),
            "实例名称重复"
        );
        if let Some(dir) = &project {
            ensure!(dir.is_absolute() && dir.is_dir(), "请选取有效的项目文件夹");
        }
        let item = Instance {
            id: id.unwrap_or_else(Uuid::new_v4),
            name: name.to_owned(),
            project,
            options,
        };
        let saved = item.id;
        if let Some(id) = id {
            *self
                .instances
                .iter_mut()
                .find(|i| i.id == id)
                .context("找不到该实例")? = item;
        } else {
            self.instances.push(item);
        }
        self.commit()?;
        Ok(saved)
    }

    // Move only the UUID's managed home. Project directories (including the
    // default workspace) are user data and must survive removal of the profile.
    pub fn remove_archived(&mut self, id: Uuid, expected_name: &str) -> Result<PathBuf> {
        let item = self.get(id)?;
        ensure!(
            item.options.archived && item.name == expected_name,
            "实例已恢复或名称已更改，请刷新后重试"
        );
        let home = self.prepare_home(id)?;
        let _leases = super::switch::idle(&home)?;
        ensure!(
            self.bound(id).is_none() && !home.join("auth.json").try_exists()?,
            "请先恢复此实例并解绑账号，再归档删除"
        );
        let real = home.canonicalize()?;
        for project in self.instances.iter().filter_map(|row| row.project.as_ref()) {
            ensure!(
                !project.starts_with(&home)
                    && !project
                        .canonicalize()
                        .is_ok_and(|dir| dir.starts_with(&real)),
                "实例目录中仍有项目，请先移出项目再删除"
            );
        }
        let removed = self.root.join("removed-instances");
        private_dir(&removed)?;
        let destination = removed.join(format!("{id}-{}", Uuid::new_v4()));
        fs::rename(&home, &destination).context("无法移出实例目录，已保留实例")?;
        let index = self.instances.iter().position(|row| row.id == id).unwrap();
        let row = self.instances.remove(index);
        if let Err(error) = self.commit() {
            self.instances.insert(index, row);
            fs::rename(&destination, &home)
                .context("清单保存失败，原目录保留在 removed-instances")?;
            return Err(error);
        }
        Ok(destination)
    }

    pub fn change(
        &mut self,
        change: &super::settings::Change,
        ids: &std::collections::HashSet<Uuid>,
    ) -> Result<()> {
        let mut leases = Vec::new();
        let mut changes = Vec::new();
        for id in ids {
            let item = self.profile(*id)?;
            if change.action == super::settings::Action::Archive {
                ensure!(
                    self.account(*id).ok().is_none_or(|a| a.owner.is_none()),
                    "请先从实例解绑该账号"
                );
                let home = self.prepare_home(*id)?;
                leases.push(super::switch::idle(&home)?);
            }
            changes.push((*id, change.apply(&item.options)?));
        }
        let mut replace = |store: &mut Self| {
            for (id, value) in &mut changes {
                if let Some(i) = store.instances.iter_mut().find(|i| i.id == *id) {
                    std::mem::swap(&mut i.options, value);
                } else if let Some(a) = store.accounts.iter_mut().find(|a| a.id == *id) {
                    std::mem::swap(&mut a.profile.options, value);
                }
            }
        };
        replace(self);
        if let Err(e) = self.commit() {
            replace(self);
            return Err(e);
        }
        Ok(())
    }

    pub fn commit(&self) -> Result<()> {
        let catalog =
            serde_json::json!({"schema":2,"instances":self.instances,"accounts":self.accounts});
        write_private(
            &self.root.join("instances.json"),
            &serde_json::to_vec_pretty(&catalog)?,
            0o600,
        )
    }

    pub fn home(&self, id: Uuid) -> PathBuf {
        let id = match self.account(id) {
            Ok(account) => match account.owner {
                Some(id) => id,
                None => return self.own_home(account),
            },
            Err(_) => id,
        };
        self.root.join("instances").join(id.to_string())
    }

    pub fn workdir(&self, item: &Instance) -> PathBuf {
        item.project
            .clone()
            .unwrap_or_else(|| self.root.join("workspaces").join(item.id.to_string()))
    }

    pub fn prepare(&self, item: &Instance) -> Result<(PathBuf, PathBuf)> {
        let work = self.workdir(item);
        if item.project.is_some() {
            ensure!(
                work.is_absolute() && work.is_dir(),
                "项目文件夹不可用，请编辑实例重新选择"
            );
        } else {
            private_dir(&work)?;
        }
        Ok((self.prepare_home(item.id)?, work))
    }

    pub fn prepare_home(&self, id: Uuid) -> Result<PathBuf> {
        let home = self.home(id);
        // Preserve the literal path. Skydive and Codex use it as part of their storage identity.
        skydive::check_storage(&home)?;
        for name in ["auth.json", "config.toml"] {
            check_file(&home.join(name))?;
        }
        private_dir(&home)?;
        if self.get(id).is_ok() {
            private_dir(&home.join("desktop"))?;
        }
        Ok(home)
    }
}
