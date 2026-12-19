use super::*;
use crate::{
    launch::{clean_command, desktop_command, main_profile},
    tests::Sandbox,
};
use rusqlite::Connection;
use std::{ffi::OsString, os::windows::process::CommandExt, path::PathBuf};

fn variable(cmd: &Command, key: &str) -> PathBuf {
    cmd.get_envs()
        .find(|(name, _)| *name == key)
        .unwrap()
        .1
        .unwrap()
        .into()
}

#[test]
fn skydive_switch_retains_each_home_and_task_history() {
    let tmp = Sandbox::new();
    let root = tmp.0.join("工作 台");
    let a = root.join("profiles").join(crate::model::new_id());
    let b = root.join("instances").join(crate::model::new_id());
    let exe = root.join("ChatGPT.exe");
    for (home, value, first) in [
        (&a, "A", true),
        (&b, "B", true),
        (&a, "A", false),
        (&b, "B", false),
    ] {
        check_storage(home).unwrap();
        let cmd = desktop_command(&exe, home, &root, None);
        let selected = variable(&cmd, "CODEX_HOME");
        assert_eq!(&selected, home);
        assert_eq!(
            variable(&cmd, "CODEX_ELECTRON_USER_DATA_PATH"),
            home.join("desktop")
        );
        let args: Vec<OsString> = std::iter::once(cmd.get_program())
            .chain(cmd.get_args())
            .map(Into::into)
            .collect();
        assert!(main_profile(&args, &home.join("desktop")));
        assert!(!args.iter().any(|arg| arg == "--open-skydive"));
        for name in COMPANION_ENV {
            assert!(cmd.get_envs().any(|(k, v)| k == *name && v.is_none()));
        }
        // Identical relative database names in two independent fixture homes.
        let dir = selected.join("skydive/tasks/same-account/same-workspace");
        fs::create_dir_all(&dir).unwrap();
        let db = Connection::open(dir.join("primary.sqlite3")).unwrap();
        if first {
            db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE task(value TEXT)")
                .unwrap();
            db.execute("INSERT INTO task VALUES (?1)", [value]).unwrap();
        }
        let read = db
            .query_row("SELECT value FROM task", [], |r| r.get::<_, String>(0))
            .unwrap();
        assert_eq!(read, value);
        assert_eq!(
            &variable(&clean_command(&exe, home, &root, None), "CODEX_HOME"),
            home
        );
    }
}

#[test]
fn redirected_tasks_are_rejected_without_writing_to_the_other_instance() {
    let tmp = Sandbox::new();
    let home = tmp.0.join("instances/A");
    let tasks = home.join("skydive/tasks");
    let other = tmp.0.join("instances/B/skydive/tasks");
    fs::create_dir_all(&other).unwrap();
    fs::create_dir_all(tasks.parent().unwrap()).unwrap();
    let ps = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let link = |path: &Path| {
        let script = concat!(
            "$ErrorActionPreference='Stop'; ",
            "New-Item -ItemType Junction -Path $env:DOCK_TEST_LINK ",
            "-Target $env:DOCK_TEST_TARGET | Out-Null"
        );
        let result = Command::new(&ps)
            .creation_flags(0x08000000)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("DOCK_TEST_LINK", path)
            .env("DOCK_TEST_TARGET", &other)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    link(&tasks);
    assert!(check_storage(&home).is_err());
    assert!(fs::read_dir(&other).unwrap().next().is_none());
    fs::remove_dir(&tasks).unwrap();
    assert!(other.is_dir());
    check_storage(&home).unwrap();
    fs::write(&tasks, "keep").unwrap();
    assert!(check_storage(&home).is_err());
    assert_eq!(fs::read_to_string(tasks).unwrap(), "keep");
    let nested_home = tmp.0.join("instances/C");
    let scope = nested_home
        .join("skydive/tasks")
        .join(format!("com.openai.skydive.{}", "a".repeat(64)));
    fs::create_dir_all(&scope).unwrap();
    let nested = scope.join("b".repeat(64));
    link(&nested);
    assert!(check_storage(&nested_home).is_err());
    fs::remove_dir(&nested).unwrap();
    assert!(other.is_dir());
    fs::create_dir_all(&nested).unwrap();
    let db = nested.join("primary.sqlite3");
    fs::write(&db, b"independent").unwrap();
    check_storage(&nested_home).unwrap();
    assert_eq!(fs::read(db).unwrap(), b"independent");
}

#[test]
#[ignore = "read-only metadata check of existing homes listed in CODEXDOCK_TEST_SKYDIVE_HOMES"]
fn existing_skydive_homes() {
    let paths = std::env::var_os("CODEXDOCK_TEST_SKYDIVE_HOMES").unwrap();
    let mut count = 0;
    for home in std::env::split_paths(&paths) {
        assert!(home.is_absolute() && home.join("skydive/tasks").is_dir());
        check_storage(&home).unwrap();
        count += 1;
    }
    assert!(count >= 2);
    eprintln!("verified {count} existing task directories");
}
