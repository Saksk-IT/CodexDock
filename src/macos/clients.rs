//! Scope desktop actions to a single CodexDock home. A name, bundle identifier
//! or the presence of a singleton socket is never enough to target a process.
use super::{apps::Desktop, launch};
use anyhow::{ensure, Result};
use serde::Serialize;
use std::{ffi::OsString, path::Path};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Serialize)]
pub(super) struct Client {
    pid: u32,
    started: u64,
}

#[derive(Default, Serialize)]
pub(super) struct Clients {
    pub desktop: Option<Client>,
    pub skydive: Vec<Client>,
}

impl Clients {
    pub fn idle(&self) -> bool {
        self.desktop.is_none() && self.skydive.is_empty()
    }
}

fn companion(bundle: &Path, executable: &Path) -> bool {
    executable.starts_with(bundle.join("Contents"))
        && executable.ends_with("Skydive.app/Contents/MacOS/Skydive")
}

// LaunchServices may reparent a companion to launchd. In that case the exact
// home or data directory inherited from the launching instance identifies it.
// Never pass environment values (including settings credentials) to the UI.
fn belongs(home: &Path, environ: &[OsString], child: bool) -> bool {
    let data = home.join("desktop");
    let mut matched = child;
    for var in environ {
        let bytes = var.as_encoded_bytes();
        if let Some(value) = bytes.strip_prefix(b"CODEX_HOME=") {
            if value != home.as_os_str().as_encoded_bytes() {
                return false;
            }
            matched = true;
        }
        if let Some(value) = bytes.strip_prefix(b"CODEX_ELECTRON_USER_DATA_PATH=") {
            if value != data.as_os_str().as_encoded_bytes() {
                return false;
            }
            matched = true;
        }
    }
    matched
}

pub(super) fn inspect(app: &Desktop, home: &Path) -> Result<Clients> {
    let main = launch::running(app).get(&home.join("desktop")).copied();
    let desktop = main.map(|(pid, started)| Client { pid, started });
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let ids: Vec<_> = system
        .processes()
        .iter()
        .filter_map(|(&id, p)| (p.name() == "Skydive").then_some(id))
        .collect();
    let mut skydive = Vec::new();
    if !ids.is_empty() {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&ids),
            true,
            ProcessRefreshKind::nothing()
                .with_exe(UpdateKind::Always)
                .with_environ(UpdateKind::Always),
        );
        for id in ids {
            let Some(p) = system.process(id) else {
                continue;
            };
            if !p.exe().is_some_and(|exe| companion(&app.bundle, exe)) {
                continue;
            }
            let child = main.is_some_and(|(pid, start)| {
                p.parent().is_some_and(|ppid| ppid.as_u32() == pid) && p.start_time() >= start
            });
            if belongs(home, p.environ(), child) {
                ensure!(
                    p.start_time() > 0,
                    "无法确认此实例的 Skydive 进程，请先保存并退出。"
                );
                skydive.push(Client {
                    pid: id.as_u32(),
                    started: p.start_time(),
                });
            }
        }
    }
    skydive.sort_unstable_by_key(|c| c.pid);
    Ok(Clients { desktop, skydive })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_embedded_companion_with_matching_profile_or_parent_is_in_scope() {
        let app = Path::new("/Applications/ChatGPT.app");
        let sky = app.join("Contents/Resources/Skydive.app/Contents/MacOS/Skydive");
        assert!(companion(app, &sky));
        assert!(!companion(Path::new("/Applications/Codex.app"), &sky));
        assert!(!companion(app, &sky.with_file_name("Helper")));
        let home = Path::new("/test/项目 A");
        assert!(!belongs(home, &[], false));
        assert!(belongs(home, &[], true));
        assert!(belongs(home, &["CODEX_HOME=/test/项目 A".into()], false));
        assert!(belongs(
            home,
            &["CODEX_ELECTRON_USER_DATA_PATH=/test/项目 A/desktop".into()],
            false
        ));
        assert!(!belongs(home, &["CODEX_HOME=/test/项目 AA".into()], true));
        assert!(!belongs(
            home,
            &[
                "CODEX_HOME=/test/项目 A".into(),
                "CODEX_ELECTRON_USER_DATA_PATH=/test/项目 B/desktop".into()
            ],
            true
        ));
    }
}
