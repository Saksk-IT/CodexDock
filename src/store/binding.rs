//! The live login has a single authority: the home used by the bound client.
//! Exchange only auth.json after process exit. Never move a profile or its DBs.
use super::*;
use crate::{launch, protected::Protected, transfer};
use anyhow::{ensure, Context};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::ErrorKind};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
struct Undo {
    unit: String,
    directory: String,
    before: Option<Protected>,
    after_hash: Option<[u8; 32]>,
}

fn read(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn replace(path: &Path, data: Option<&[u8]>) -> Result<()> {
    match data {
        Some(bytes) => {
            fs::create_dir_all(path.parent().context("登录目录无效")?)?;
            transfer::write_atomic(path, bytes)
        }
        None if path.try_exists()? => Ok(fs::remove_file(path)?),
        None => Ok(()),
    }
}

impl Store {
    // SQLite and the native login file cannot be committed atomically together.
    // A crash before the binding commits leaves this encrypted undo record.
    pub(super) fn recover_binding(&self, root: &Path) -> Result<()> {
        let Some(raw) = self
            .0
            .query_row(
                "SELECT data FROM settings WHERE name='binding-undo'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        else {
            return Ok(());
        };
        let undo: Undo = serde_json::from_str(&raw)?;
        let model = self.read()?;
        let unit = model
            .units
            .iter()
            .find(|u| u.profile.id == undo.unit)
            .context("找不到上次切换的实例")?;
        ensure!(
            unit.profile.user_data_dir == undo.directory
                || unit
                    .restore_from
                    .is_some_and(|id| undo.directory == format!("profiles/{id}")),
            "上次切换的实例路径已改变"
        );
        let home = root.join(undo.directory.replace('/', "\\"));
        let path = home.join("auth.json");
        let current = read(&path)?;
        let before = undo
            .before
            .map(|v| v.open::<Vec<u8>>(&undo.directory).map(Zeroizing::new))
            .transpose()?;
        if before != current {
            ensure!(
                current.as_ref().map(|v| Sha256::digest(v).into()) == undo.after_hash,
                "中断后登录文件已变化，已保留现场"
            );
            launch::ensure_closed(&home)?;
            replace(&path, before.as_ref().map(|v| v.as_slice()))?;
        }
        self.0
            .execute("DELETE FROM settings WHERE name='binding-undo'", [])?;
        Ok(())
    }

    /// All users of these account IDs must be idle before entering this method.
    pub fn bind(
        &mut self,
        root: &Path,
        model: &mut Model,
        i: usize,
        k: Option<usize>,
        launching: bool,
    ) -> Result<()> {
        self.recover_binding(root)?;
        model.validate()?;
        let unit = model.units.get(i).context("未找到实例")?;
        ensure!(unit.profile.last_pid.is_none(), "请先停止目标实例");
        let mut next = model.clone();
        if launching {
            if let Some(id) = next.units[i].restore_from.take() {
                next.units[i].profile.user_data_dir = format!("profiles/{id}");
                let target = next.units[i].home(root);
                ensure!(
                    target.is_dir()
                        && (target.join("desktop").is_dir() || target.join("sessions").is_dir()),
                    "旧实例目录不可用，已取消恢复"
                );
            }
        }
        next.assign(i, k)?;
        let dest = next.units[i].home(root);
        // Reject an unsafe target before committing a switch or a restore.
        // The launcher rechecks it after the asynchronous handoff.
        if launching
            && next.units[i].profile.launch_mode == crate::upstream::InstanceLaunchMode::App
        {
            launch::check_desktop_storage(&dest)?;
        }
        let was = model.account(i);
        let switching_home = dest != unit.home(root);
        if !switching_home && was == k {
            // In particular, never re-project a stale copy on a same-account restart.
            self.save(&next)?;
            *model = next;
            return Ok(());
        }
        launch::ensure_closed(&unit.home(root))?;
        if switching_home {
            launch::ensure_closed(&dest)?;
        }
        // An explicitly restored profile may still be an unbound account's
        // login directory. Save that login separately before reusing the home.
        if let Some(displaced) = model.accounts.iter().position(|a| a.home(root) == dest) {
            ensure!(
                model.owner(displaced).is_none_or(|owner| owner == i),
                "旧目录已被占用"
            );
            if Some(displaced) != k {
                next.accounts[displaced].detach();
            }
        }
        next.validate()?;
        let incoming = k
            .map(|k| transfer::checked_login(&model.accounts[k], root))
            .transpose()?;
        for (old, new) in model.accounts.iter().zip(&next.accounts) {
            if old.login_dir != new.login_dir && new.home(root) != dest {
                let login = read(&old.home(root).join("auth.json"))?;
                replace(
                    &new.home(root).join("auth.json"),
                    login.as_ref().map(|v| v.as_slice()),
                )
                .context("无法保存原账号最新的登录信息，已取消切换")?;
            }
        }
        let path = dest.join("auth.json");
        let previous = read(&path)?;
        if previous == incoming {
            self.save(&next)?;
        } else {
            let directory = next.units[i].profile.user_data_dir.clone();
            let undo = Undo {
                unit: unit.profile.id.clone(),
                before: previous
                    .as_ref()
                    .map(|v| Protected::seal(&directory, &**v))
                    .transpose()?,
                directory,
                after_hash: incoming.as_ref().map(|v| Sha256::digest(v).into()),
            };
            self.0.execute(
                "INSERT INTO settings VALUES('binding-undo', ?)",
                [serde_json::to_string(&undo)?],
            )?;
            if let Err(err) = replace(&path, incoming.as_ref().map(|v| v.as_slice()))
                .and_then(|()| self.persist(&next, true))
            {
                self.recover_binding(root)
                    .context("未能回退登录文件，已保留恢复记录")?;
                return Err(err.context("无法写入实例登录信息，已还原"));
            }
        }
        *model = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{account, Sandbox};

    fn fixture() -> (Sandbox, Store, Model) {
        let t = Sandbox::new();
        let mut db = Store::open(&t.0).unwrap();
        let mut m = db.read().unwrap();
        m.accounts = (0..4).map(account).collect();
        for (index, a) in m.accounts.iter().enumerate() {
            fs::create_dir_all(a.home(&t.0)).unwrap();
            login(&a.home(&t.0), &format!("account-{index}"));
        }
        db.save(&m).unwrap();
        (t, db, m)
    }
    fn login(home: &Path, name: &str) {
        fs::write(
            home.join("auth.json"),
            serde_json::json!({
                "personal_access_token":name,"native_data":"preserved"
            })
            .to_string(),
        )
        .unwrap();
    }
    fn value(home: &Path) -> String {
        let auth: serde_json::Value =
            serde_json::from_slice(&fs::read(home.join("auth.json")).unwrap()).unwrap();
        assert_eq!(auth["native_data"], "preserved");
        auth["personal_access_token"].as_str().unwrap().to_owned()
    }

    #[test]
    fn desktop_storage_failure_keeps_the_original_binding_and_login() {
        let (t, mut db, mut m) = fixture();
        db.bind(&t.0, &mut m, 0, Some(0), false).unwrap();
        let home = m.units[0].home(&t.0);
        fs::create_dir_all(home.join("skydive")).unwrap();
        fs::write(home.join("skydive/tasks"), b"keep").unwrap();
        let err = db.bind(&t.0, &mut m, 0, Some(1), true).unwrap_err();
        assert!(err.to_string().contains("Skydive"));
        assert_eq!(m.account(0), Some(0));
        assert_eq!(db.read().unwrap().account(0), Some(0));
        assert_eq!(value(&home), "account-0");
        assert_eq!(fs::read(home.join("skydive/tasks")).unwrap(), b"keep");
    }

    #[test]
    fn three_instances_keep_history_and_the_live_login_across_restarts_and_swaps() {
        let (t, mut db, mut m) = fixture();
        for i in 0..3 {
            db.bind(&t.0, &mut m, i, Some(i), false).unwrap();
            let home = m.units[i].home(&t.0);
            fs::create_dir_all(home.join("sessions")).unwrap();
            fs::create_dir_all(home.join("desktop")).unwrap();
            fs::create_dir_all(home.join("skydive/tasks")).unwrap();
            for file in [
                "skydive/tasks/marker",
                "sessions/thread.jsonl",
                "desktop/Preferences",
                "config.toml",
                "session_index.jsonl",
            ] {
                fs::write(home.join(file), i.to_string()).unwrap();
            }
        }
        let home = m.units[0].home(&t.0);
        login(&home, "rotated");
        drop(db);
        let mut db = Store::open(&t.0).unwrap();
        let mut m = db.read().unwrap();
        db.bind(&t.0, &mut m, 0, Some(0), true).unwrap();
        assert_eq!(value(&home), "rotated");
        assert!(db.bind(&t.0, &mut m, 0, Some(1), true).is_err());
        db.bind(&t.0, &mut m, 0, Some(3), true).unwrap();
        assert_eq!(value(&home), "account-3");
        assert_eq!(value(&m.accounts[0].home(&t.0)), "rotated");
        assert_eq!(m.accounts[3].home(&t.0), home);
        login(&home, "rotated-3");
        db.bind(&t.0, &mut m, 0, None, false).unwrap();
        assert!(!home.join("auth.json").exists());
        db.bind(&t.0, &mut m, 0, Some(0), false).unwrap();
        db.bind(&t.0, &mut m, 1, Some(3), true).unwrap();
        let m = db.read().unwrap();
        assert_eq!(m.units[0].home(&t.0), home);
        assert_eq!(value(&home), "rotated");
        assert_eq!(value(&m.units[1].home(&t.0)), "rotated-3");
        assert_eq!(value(&m.units[2].home(&t.0)), "account-2");
        for (i, unit) in m.units.iter().enumerate() {
            for file in [
                "skydive/tasks/marker",
                "sessions/thread.jsonl",
                "desktop/Preferences",
                "config.toml",
                "session_index.jsonl",
            ] {
                assert_eq!(
                    fs::read_to_string(unit.home(&t.0).join(file)).unwrap(),
                    i.to_string()
                );
            }
        }
    }

    #[test]
    fn recovery_is_deferred_and_preserves_the_displaced_login_and_other_live_unit() {
        let (t, mut db, mut m) = fixture();
        for i in 0..2 {
            m.units[i].profile.user_data_dir = format!("profiles/{}", m.accounts[i].id);
            m.units[i].profile.bind_account_id = Some(m.accounts[i].id.clone());
            m.units[i].profile.last_pid = Some(100 + i as u32);
            m.units[i].birth = 123 + i as u64;
        }
        let prior = m.accounts[2].home(&t.0);
        fs::create_dir_all(prior.join("sessions")).unwrap();
        fs::write(prior.join("sessions/task.jsonl"), "saved").unwrap();
        let current = m.units[0].home(&t.0);
        let other = m.units[1].home(&t.0);
        let choices = launch::old_profiles(&t.0, &m).unwrap();
        assert_eq!(choices.len(), 1);
        m.units[0].restore_from = Some(choices[0].0);
        db.save(&m).unwrap();
        let mut m = db.read().unwrap();
        assert!(db.bind(&t.0, &mut m, 0, Some(0), true).is_err());
        assert_eq!(m.units[0].home(&t.0), current);
        assert_eq!(value(&prior), "account-2");
        m.units[0].stopped();
        db.bind(&t.0, &mut m, 0, Some(0), false).unwrap();
        assert_eq!(m.units[0].home(&t.0), current);
        login(&current, "current-rotated");
        db.bind(&t.0, &mut m, 0, Some(0), true).unwrap();
        let m = db.read().unwrap();
        assert!(m.units[0].restore_from.is_none());
        assert_eq!(m.units[0].home(&t.0), prior);
        assert_eq!(m.accounts[0].home(&t.0), prior);
        assert_eq!(value(&prior), "current-rotated");
        assert_eq!(value(&m.accounts[2].home(&t.0)), "account-2");
        assert_eq!(
            fs::read_to_string(prior.join("sessions/task.jsonl")).unwrap(),
            "saved"
        );
        assert_eq!(m.units[1].profile.last_pid, Some(101));
        assert_eq!(m.units[1].birth, 124);
        assert_eq!(m.units[1].home(&t.0), other);
        assert_eq!(value(&other), "account-1");
    }

    #[test]
    fn failed_write_and_interrupted_switch_both_restore_previous_binding() {
        let (t, mut db, mut m) = fixture();
        db.bind(&t.0, &mut m, 0, Some(0), true).unwrap();
        let home = m.units[0].home(&t.0);
        db.0.execute_batch(
            "CREATE TEMP TRIGGER reject_save BEFORE INSERT ON units
            BEGIN SELECT RAISE(ABORT, 'simulated disk failure'); END;",
        )
        .unwrap();
        assert!(db.bind(&t.0, &mut m, 0, Some(1), true).is_err());
        assert_eq!(db.read().unwrap().account(0), Some(0));
        assert_eq!(value(&home), "account-0");
        let before = fs::read(home.join("auth.json")).unwrap();
        let directory = m.units[0].profile.user_data_dir.clone();
        login(&home, "interrupted");
        let undo = Undo {
            unit: m.units[0].profile.id.clone(),
            before: Some(Protected::seal(&directory, &before).unwrap()),
            directory,
            after_hash: Some(Sha256::digest(fs::read(home.join("auth.json")).unwrap()).into()),
        };
        db.0.execute(
            "INSERT INTO settings VALUES('binding-undo', ?)",
            [serde_json::to_string(&undo).unwrap()],
        )
        .unwrap();
        drop(db);
        let db = Store::open(&t.0).unwrap();
        assert_eq!(db.read().unwrap().account(0), Some(0));
        assert_eq!(value(&home), "account-0");
    }

    #[test]
    fn rejects_cross_instance_and_invalid_paths() {
        let (_, _, mut m) = fixture();
        m.units[1].profile.user_data_dir = m.units[0].profile.user_data_dir.clone();
        assert!(m.validate().is_err());
        for bad in ["../default", "profiles/../unrelated", r"C:\Windows"] {
            m.units[1].profile.user_data_dir = bad.into();
            assert!(m.validate().is_err());
        }
    }
}
