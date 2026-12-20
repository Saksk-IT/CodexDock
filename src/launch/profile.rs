//! Shared launch rules for the Windows and macOS desktop and CLI.
use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn command(exe: &Path, home: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir).env("CODEX_HOME", home);
    for name in [
        "CODEX_CLI_PATH",
        "CODEX_ELECTRON_USER_DATA_PATH",
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "ELECTRON_RUN_AS_NODE",
        "CODEX_APP_TOOLS_PIPE_PATH",
        "DOCK_ARGS",
        "DOCK_APP",
        "DOCK_FAMILY",
        "DOCK_HELPER",
    ] {
        cmd.env_remove(name);
    }
    super::skydive::isolate(&mut cmd);
    cmd
}

pub(super) fn main_directory(args: &[std::ffi::OsString]) -> Option<PathBuf> {
    let mut target = None;
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy();
        if arg.starts_with("--type=")
            || matches!(arg.as_ref(), "--type" | "app-server" | "--open-skydive")
        {
            return None;
        }
        let value = if arg == "--user-data-dir" {
            Some(PathBuf::from(args.next()?))
        } else {
            arg.strip_prefix("--user-data-dir=").map(PathBuf::from)
        };
        if let Some(path) = value {
            if path.as_os_str().is_empty() || target.replace(path).is_some() {
                return None;
            }
        }
    }
    target
}
