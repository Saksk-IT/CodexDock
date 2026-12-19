use super::*;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
};

pub(super) struct Sandbox(pub PathBuf);

impl Sandbox {
    pub fn new() -> Self {
        let root = env::temp_dir().join(format!("codexdock 工作台 {}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root.canonicalize().unwrap())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn independent_homes_survive_rename_and_cli_can_use_project_paths() -> Result<()> {
    let tmp = Sandbox::new();
    let mut store = Store::open(&tmp.0)?;
    let a = store.save(None, "A", Some(tmp.0.clone()))?;
    let b = store.save(None, "B", None)?;
    let (home, work) = store.prepare(store.get(a)?)?;
    assert!(home.starts_with(
        tmp.0
            .join("Library/Application Support/CodexDock/instances")
    ));
    assert_eq!(work, tmp.0);
    assert_eq!(home.metadata()?.permissions().mode() & 0o777, 0o700);
    let marker = "skydive/tasks/account/scope";
    for (i, value) in [(a, "one"), (b, "two")] {
        let (dir, _) = store.prepare(store.get(i)?)?;
        fs::create_dir_all(dir.join(marker))?;
        fs::write(dir.join(marker).join("primary.sqlite3"), value)?;
    }
    store.save(Some(a), "../renamed", Some(work.clone()))?;
    assert!(store.save(None, "B", None).is_err());
    assert!(store.save(None, "C", Some(PathBuf::from("."))).is_err());
    drop(store);
    let store = Store::open(&tmp.0)?;
    let (reopened, _) = store.prepare(store.get(a)?)?;
    assert_eq!(home, reopened);
    assert_eq!(
        fs::read_to_string(home.join(marker).join("primary.sqlite3"))?,
        "one"
    );
    let cli = tmp.0.join("测试 cli");
    fs::write(
        &cli,
        "#!/bin/sh\nprintf '%s\\n' \"$CODEX_HOME\" \"$PWD\" \"$1\" \"$SKYDIVE_SETTINGS_TOKEN\"\n",
    )?;
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700))?;
    let output = launch::cli(&cli, &home, &work, true)?.output()?;
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout)?,
        format!("{}\n{}\nresume\n\n", home.display(), work.display())
    );
    Ok(())
}

#[test]
fn reject_redirected_instance_tasks_and_databases() -> Result<()> {
    let tmp = Sandbox::new();
    let mut store = Store::open(&tmp.0)?;
    let id = store.save(None, "A", None)?;
    let item = store.get(id)?;
    let other = tmp.0.join("B");
    fs::create_dir(&other)?;
    let home = store.home(id);
    for path in [
        home.clone(),
        home.join("desktop"),
        home.join("skydive/tasks"),
        home.join("skydive/tasks/one/two"),
    ] {
        fs::create_dir_all(path.parent().unwrap())?;
        symlink(&other, &path)?;
        assert!(store.prepare(item).is_err());
        assert!(fs::read_dir(&other)?.next().is_none());
        fs::remove_file(path)?;
    }
    let db = home.join("skydive/tasks/one/two/primary.sqlite3");
    fs::create_dir_all(db.parent().unwrap())?;
    let original = other.join("kept");
    fs::write(&original, "keep")?;
    fs::hard_link(&original, &db)?;
    assert!(store.prepare(item).is_err());
    assert_eq!(fs::read_to_string(original)?, "keep");
    Ok(())
}
