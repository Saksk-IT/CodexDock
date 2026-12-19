//! Resolve the installed bundle on each use. Updates can change its name and CLI layout.
use anyhow::{bail, ensure, Context, Result};
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

const APP_ID: &str = "com.openai.codex";
const BUNDLED_CLI: [&str; 2] = [
    "Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
    "Contents/Resources/codex",
];

#[derive(Debug)]
pub(super) struct Desktop {
    pub bundle: PathBuf,
    pub executable: PathBuf,
}

fn executable(path: &Path) -> bool {
    path.is_absolute()
        && fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn cli_executable(path: &Path, desktop: Option<&Desktop>) -> bool {
    let Ok(target) = path.canonicalize() else {
        return false;
    };
    if !executable(path) || desktop.is_some_and(|app| app.executable == target) {
        return false;
    }
    // On a case-insensitive volume a PATH search for "codex" can resolve
    // Contents/MacOS/Codex. Only the nested CLI app is a terminal entry point.
    if let Some(parent) = target.parent().filter(|p| p.ends_with("Contents/MacOS")) {
        return parent
            .parent()
            .and_then(Path::parent)
            .is_some_and(|bundle| bundle.ends_with("CodexCLI.app") && target.ends_with("codex"));
    }
    true
}

fn plist(bundle: &Path, key: &str) -> Option<String> {
    // macOS accepts both binary and XML property lists.
    let output = Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(bundle.join("Contents/Info.plist"))
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

impl Desktop {
    fn read(path: &Path) -> Option<Self> {
        if !path.is_absolute() {
            return None;
        }
        let path = path.canonicalize().ok()?;
        let bundle = if path.is_dir() {
            path.clone()
        } else {
            path.parent()?.parent()?.parent()?.to_path_buf()
        };
        if bundle.extension()? != "app" || plist(&bundle, "CFBundleIdentifier")? != APP_ID {
            return None;
        }
        let name = plist(&bundle, "CFBundleExecutable")?;
        if !matches!(name.as_str(), "ChatGPT" | "Codex") {
            return None;
        }
        let binary = bundle.join("Contents/MacOS").join(name);
        if (path != bundle && path != binary) || !executable(&binary) {
            return None;
        }
        Some(Self {
            bundle,
            executable: binary,
        })
    }

    pub fn verify(&self) -> Result<()> {
        // Same signer and bundle identity as the official 'codex app' installer.
        let status = Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "--deep",
                r#"-R=identifier "com.openai.codex" and anchor apple generic and certificate leaf[subject.OU] = "2DC432GLL2""#])
            .arg(&self.bundle)
            .status()?;
        ensure!(
            status.success(),
            "无法验证 OpenAI 桌面应用签名，请检查安装来源或重新安装"
        );
        Ok(())
    }

    fn bundled_cli(&self) -> Option<PathBuf> {
        BUNDLED_CLI.iter().map(|p| self.bundle.join(p)).find(|p| {
            cli_executable(p, Some(self))
                && p.canonicalize()
                    .is_ok_and(|target| target.starts_with(&self.bundle))
        })
    }
}

pub(super) struct Search {
    applications: Vec<PathBuf>,
    bins: Vec<PathBuf>,
    desktop: Option<PathBuf>,
    cli: Option<PathBuf>,
}

impl Search {
    pub fn new(user: &Path) -> Self {
        let mut bins = vec![
            PathBuf::from("/opt/homebrew/bin"),
            "/usr/local/bin".into(),
            user.join(".local/bin"),
            user.join(".cargo/bin"),
        ];
        bins.extend(
            env::split_paths(&env::var_os("PATH").unwrap_or_default()).filter(|p| p.is_absolute()),
        );
        Self {
            applications: vec!["/Applications".into(), user.join("Applications")],
            bins,
            desktop: env::var_os("CODEXDOCK_DESKTOP").map(Into::into),
            cli: env::var_os("CODEXDOCK_CLI").map(Into::into),
        }
    }

    pub fn desktop(&self) -> Result<Desktop> {
        if let Some(path) = &self.desktop {
            return Desktop::read(path)
                .context("CODEXDOCK_DESKTOP 需指向含 Codex 的 .app 或其主程序的绝对路径");
        }
        self.applications
            .iter()
            .flat_map(|dir| ["ChatGPT.app", "Codex.app"].map(|app| dir.join(app)))
            .find_map(|path| Desktop::read(&path))
            .context("找不到含 Codex 的 ChatGPT.app 或 Codex.app，请安装桌面版或使用 CLI")
    }

    pub fn cli(&self, desktop: Option<&Desktop>) -> Result<PathBuf> {
        if let Some(path) = &self.cli {
            ensure!(
                cli_executable(path, desktop),
                "CODEXDOCK_CLI 需指向可执行的 Codex CLI 绝对路径，请勿选择桌面或辅助程序"
            );
            return Ok(path.clone());
        }
        if let Some(cli) = desktop.and_then(Desktop::bundled_cli) {
            return Ok(cli);
        }
        if let Some(cli) = self
            .bins
            .iter()
            .map(|p| p.join("codex"))
            .find(|p| cli_executable(p, desktop))
        {
            return Ok(cli);
        }
        bail!("找不到 Codex CLI，请安装 CLI 或设置 CODEXDOCK_CLI")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macos::tests::Sandbox;

    fn bundle(path: &Path, id: &str, name: &str) -> PathBuf {
        let bin = path.join("Contents/MacOS").join(name);
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::copy("/usr/bin/true", &bin).unwrap();
        fs::write(
            path.join("Contents/Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
            <plist version="1.0"><dict><key>CFBundleIdentifier</key><string>{id}</string>
            <key>CFBundleExecutable</key><string>{name}</string></dict></plist>"#
            ),
        )
        .unwrap();
        bin
    }

    #[test]
    fn updates_and_helpers_do_not_confuse_the_main_app_or_cli() {
        let tmp = Sandbox::new();
        let user = tmp.0.join("Applications");
        let system = tmp.0.join("系统 应用");
        let mut search = Search {
            applications: vec![system.clone(), user.clone()],
            bins: vec![],
            desktop: None,
            cli: None,
        };
        bundle(&system.join("ChatGPT.app"), "com.openai.chat", "ChatGPT");
        bundle(&system.join("Codex.app"), APP_ID, "Skydive");
        assert!(search.desktop().is_err());
        let old = bundle(&user.join("Codex.app"), APP_ID, "Codex");
        assert_eq!(search.desktop().unwrap().executable, old);
        let app = system.join("ChatGPT.app");
        let main = bundle(&app, APP_ID, "ChatGPT");
        let desktop = search.desktop().unwrap();
        assert_eq!(desktop.executable, main);
        assert!(desktop.verify().is_err());
        for layout in BUNDLED_CLI.iter().rev() {
            let cli = app.join(layout);
            fs::create_dir_all(cli.parent().unwrap()).unwrap();
            fs::copy("/usr/bin/true", &cli).unwrap();
            assert_eq!(search.cli(Some(&desktop)).unwrap(), cli);
        }
        search.desktop = Some(main.clone());
        assert_eq!(search.desktop().unwrap().bundle, app);
        search.cli = Some(main);
        assert!(search.cli(Some(&desktop)).is_err());
        search.cli = Some(system.join("Codex.app/Contents/MacOS/Skydive"));
        assert!(search.cli(None).is_err());
        search.cli = Some(old);
        assert!(search.cli(None).is_err());
        search.desktop = Some(app.join(BUNDLED_CLI[0]));
        assert!(search.desktop().is_err());
        search.desktop = Some("Codex.app".into());
        assert!(search.desktop().is_err());
    }

    #[test]
    fn finder_can_resolve_cli_without_shell_path_and_rejects_bad_overrides() {
        let tmp = Sandbox::new();
        let mut search = Search::new(&tmp.0);
        search.cli = None;
        assert_eq!(search.bins[0], Path::new("/opt/homebrew/bin"));
        search.bins = vec![".".into(), tmp.0.clone()];
        let bin = tmp.0.join("codex");
        fs::write(&bin, "").unwrap();
        assert!(search.cli(None).is_err());
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(search.cli(None).unwrap(), bin);
        search.cli = Some("codex".into());
        assert!(search.cli(None).is_err());
    }
}
