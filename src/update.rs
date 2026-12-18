//! Signed portable updates. Only the release feed is queried, with no account data.
mod backups;
mod manifest;
pub use backups::archive_previous;
#[cfg(test)]
mod tests;
use anyhow::{bail, ensure, Context, Result};
use manifest::Manifest;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use windows::{
    core::HSTRING,
    Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const KEY: &str = include_str!("../assets/update.pub");
const INTERVAL: Duration = Duration::from_secs(3600);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub automatic: bool,
    pub source: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            automatic: true,
            source: String::new(),
        }
    }
}

enum Feed {
    Folder(PathBuf),
    Https(String),
}
impl Feed {
    fn parse(root: &Path, value: &str) -> Result<Self> {
        let value = value.trim().trim_matches('"');
        if value.is_empty() {
            return Ok(Self::Folder(root.join("releases")));
        }
        if value.starts_with("https://") {
            let uri = value
                .parse::<ureq::http::Uri>()
                .context("请输入有效的 HTTPS 更新地址")?;
            ensure!(
                uri.host().is_some() && !value.contains(['@', '?', '#', '\\']),
                "请使用不含账号、参数或片段的 HTTPS 地址"
            );
            let base = value.strip_suffix("/latest.json").unwrap_or(value);
            return Ok(Self::Https(base.trim_end_matches('/').to_owned()));
        }
        let mut path = PathBuf::from(value);
        ensure!(
            path.is_absolute() && !value.starts_with(r"\\.\") && !value.starts_with(r"\\?\"),
            "请输入本机或共享目录的完整路径，或 HTTPS 地址"
        );
        if path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("latest.json"))
        {
            path.pop();
        }
        Ok(Self::Folder(path))
    }
    fn read(&self, file: &str, limit: u64) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        match self {
            Self::Folder(dir) => {
                return manifest::read_file(&dir.join(file), limit)
                    .with_context(|| format!("无法读取 {file}，请检查更新目录和读取权限"));
            }
            Self::Https(base) => {
                let tls = TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .root_certs(RootCerts::PlatformVerifier)
                    .build();
                let agent = ureq::Agent::config_builder()
                    .https_only(true)
                    .tls_config(tls)
                    .timeout_global(Some(Duration::from_secs(60)))
                    .max_redirects(4)
                    .user_agent(concat!("CodexDock/", env!("CARGO_PKG_VERSION")))
                    .build()
                    .new_agent();
                let response = agent
                    .get(format!("{base}/{file}"))
                    .call()
                    .context("HTTPS 更新请求失败，请检查地址、网络和证书")?;
                ensure!(
                    response.status().as_u16() == 200,
                    "更新服务器没有返回完整文件"
                );
                response
                    .into_body()
                    .into_reader()
                    .take(limit + 1)
                    .read_to_end(&mut bytes)
                    .context("下载更新文件失败")?;
            }
        }
        ensure!(bytes.len() as u64 <= limit, "更新文件过大");
        Ok(bytes)
    }
}

pub fn validate_source(root: &Path, source: &str) -> Result<()> {
    Feed::parse(root, source).map(|_| ())
}

struct Release {
    manifest: Manifest,
    bytes: Vec<u8>,
}

enum Check {
    NoUpdate(Version),
    Available(Release),
}

fn check(feed: Feed, key: &str, current: &str) -> Result<Check> {
    let bytes = feed.read("latest.json", manifest::MAX_MANIFEST)?;
    let manifest: Manifest = serde_json::from_slice(&bytes).context("无法解析更新清单")?;
    let version = manifest.verify(key)?;
    if version <= Version::parse(current)? {
        return Ok(Check::NoUpdate(version));
    }
    let bytes = feed.read(&manifest.file_name(), manifest.size)?;
    manifest.verify_exe(&bytes)?;
    Ok(Check::Available(Release { manifest, bytes }))
}

// Windows permits renaming a running portable EXE, but not overwriting its
// image. Never replace an existing backup. Both moves stay on one volume.
fn move_new(from: &Path, to: &Path) -> windows::core::Result<()> {
    unsafe {
        MoveFileExW(
            &HSTRING::from(from),
            &HSTRING::from(to),
            MOVEFILE_WRITE_THROUGH,
        )
    }
}

fn install(
    exe: &Path,
    root: &Path,
    release: &Release,
    key: &str,
    current: &str,
) -> Result<PathBuf> {
    ensure!(
        release.manifest.verify(key)? > Version::parse(current)?,
        "不允许降级或重复安装"
    );
    release.manifest.verify_exe(&release.bytes)?;
    // Running a versioned EXE directly from a writable share must not
    // replace the published artifact for every other computer.
    let artifact = format!("{}-{current}.exe", manifest::TARGET);
    ensure!(
        !exe.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(artifact.as_str()))
            || !exe.with_file_name("latest.json").try_exists()?,
        "正在从发布目录运行，请将程序复制到本机单独的文件夹再更新"
    );
    let archive = backups::directory(root);
    fs::create_dir_all(&archive).context("无法创建更新备份目录，当前版本未更改")?;
    if let Some(backup) = replace_in(&archive, exe, release, current)? {
        return Ok(backup);
    }
    // A running image cannot be copied and deleted across drives. Keep both
    // renames local and archive the old image when the new version starts.
    let folder = exe.parent().context("无法定位当前程序目录")?;
    replace_in(folder, exe, release, current)?.context("无法在当前程序所在磁盘安装更新")
}

// None means the old executable is on another volume and is still untouched.
fn replace_in(dir: &Path, exe: &Path, release: &Release, current: &str) -> Result<Option<PathBuf>> {
    let id = uuid::Uuid::new_v4();
    let tmp = dir.join(format!(".codexdock-{id}.new"));
    let backup = dir.join(format!("CodexDock-{current}-{id}.bak"));
    let mut out = fs::File::create_new(&tmp).context("无法创建更新临时文件，当前版本未更改")?;
    let stage = || -> Result<Option<PathBuf>> {
        out.write_all(&release.bytes)?;
        out.sync_all()?;
        drop(out);
        release.manifest.verify_exe(&fs::read(&tmp)?)?;
        if let Err(error) = move_new(exe, &backup) {
            if error.code() == windows::Win32::Foundation::ERROR_NOT_SAME_DEVICE.to_hresult() {
                return Ok(None);
            }
            return Err(error).context("无法备份当前程序，请检查程序和备份目录权限");
        }
        if move_new(&tmp, exe).is_err() {
            move_new(&backup, exe)
                .with_context(|| format!("请从 {} 恢复旧版", backup.display()))?;
            bail!("无法安装新版，已恢复旧版");
        }
        Ok(Some(backup))
    };
    let result = stage();
    if !matches!(result, Ok(Some(_))) {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[derive(Default)]
pub struct Updater {
    job: Option<Receiver<Result<Check>>>,
    last: Option<Instant>,
    pending: Option<Release>,
    manual: bool,
    pub status: String,
    pub restart: bool,
}
impl Updater {
    pub fn ready(&self) -> bool {
        self.pending.is_some()
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn begin(&mut self, root: &Path, settings: &Settings, manual: bool) -> Result<()> {
        ensure!(self.job.is_none(), "正在检查更新");
        self.last = Some(Instant::now());
        let feed = Feed::parse(root, &settings.source)?;
        diagnostic!(
            "update.check",
            manual = manual,
            source = match &feed {
                Feed::Https(_) => "https",
                Feed::Folder(_) if settings.source.trim().is_empty() => "default",
                Feed::Folder(_) if settings.source.trim().trim_matches('"').starts_with(r"\\") =>
                    "share",
                Feed::Folder(_) => "folder",
            }
        );
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("update".into())
            .spawn(move || {
                let _ = tx.send(check(feed, KEY, VERSION));
            })?;
        self.manual = manual;
        self.job = Some(rx);
        self.status = "正在检查并验证新版本…".into();
        Ok(())
    }

    pub fn tick(&mut self, root: &Path, settings: &Settings) -> Option<bool> {
        if let Some(rx) = &self.job {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(_) => Err(anyhow::anyhow!("更新任务中断")),
            };
            self.job = None;
            self.status = match result {
                Ok(Check::Available(release)) => {
                    diagnostic!("update.verified", automatic = settings.automatic);
                    let msg = format!(
                        "v{} 已验证，{}",
                        release.manifest.version,
                        if settings.automatic {
                            "退出时安装，也可立即重启"
                        } else {
                            "可重启安装"
                        }
                    );
                    self.pending = Some(release);
                    msg
                }
                Ok(Check::NoUpdate(version)) => {
                    diagnostic!("update.current");
                    format!("更新源版本 v{version}，没有更高版本")
                }
                Err(err) => {
                    diagnostic!("update.failed", error = crate::diagnostics::failure(&err));
                    err.to_string()
                }
            };
            return Some(self.manual || self.ready());
        }
        if settings.automatic && !self.ready() && self.last.is_none_or(|t| t.elapsed() >= INTERVAL)
        {
            if let Err(e) = self.begin(root, settings, false) {
                self.status = e.to_string();
            }
            return Some(false);
        }
        None
    }

    pub fn on_exit(&mut self, root: &Path, settings: &Settings) -> Result<()> {
        if self.restart || settings.automatic {
            if let Some(release) = self.pending.take() {
                if let Err(err) = install(&std::env::current_exe()?, root, &release, KEY, VERSION) {
                    diagnostic!(
                        "update.install_error",
                        error = crate::diagnostics::failure(&err)
                    );
                    self.restart = false;
                    self.status = err.to_string();
                    return Err(err);
                }
            }
        }
        Ok(())
    }
}
