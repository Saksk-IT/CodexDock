use super::skydive;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(super) use super::settings::Options;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Instance {
    pub id: Uuid,
    pub name: String,
    pub project: Option<PathBuf>,
    #[serde(default)]
    pub options: Options,
}

pub(super) struct Store {
    root: PathBuf,
    pub instances: Vec<Instance>,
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
        for name in ["instances", "workspaces"] {
            private_dir(&root.join(name))?;
        }
        let path = root.join("instances.json");
        check_file(&path)?;
        let instances: Vec<Instance> = match fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).context("无法读取实例列表，已保留原文件")?
            }
            Err(e) if e.kind() == ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.into()),
        };
        let mut ids = std::collections::HashSet::new();
        ensure!(
            instances.iter().all(|item| ids.insert(item.id)),
            "实例编号重复，已停止启动"
        );
        Ok(Self {
            root,
            instances,
            _lock: lock,
        })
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

    pub fn change(
        &mut self,
        change: &super::settings::Change,
        ids: &std::collections::HashSet<Uuid>,
    ) -> Result<()> {
        // Validate the entire selection before replacing the single settings file.
        let mut changes = Vec::new();
        let mut leases = Vec::new();
        for (index, item) in self
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| ids.contains(&i.id))
        {
            if change.action == super::settings::Action::Archive {
                let home = self.prepare_home(item.id)?;
                leases.push(super::switch::idle(&home)?);
            }
            changes.push((index, change.apply(&item.options)?));
        }
        ensure!(changes.len() == ids.len(), "实例列表已变化，请刷新后重试");
        for (index, options) in &mut changes {
            std::mem::swap(&mut self.instances[*index].options, options);
        }
        if let Err(error) = self.commit() {
            for (index, original) in changes {
                self.instances[index].options = original;
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn commit(&self) -> Result<()> {
        write_private(
            &self.root.join("instances.json"),
            &serde_json::to_vec_pretty(&self.instances)?,
            0o600,
        )
    }

    pub fn home(&self, id: Uuid) -> PathBuf {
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
        private_dir(&home.join("desktop"))?;
        Ok(home)
    }
}
