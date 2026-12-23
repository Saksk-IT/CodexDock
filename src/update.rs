//! Signed portable updates. Only the release feed is queried, with no account data.
mod backups;
mod github;
pub use backups::archive_previous;
#[cfg(test)]
mod tests;
use anyhow::{bail, ensure, Context, Result};
use codexdock_core::release::{upgrade, Manifest, Package::Windows, MAX_MANIFEST};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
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
    pub install_on_exit: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            automatic: !crate::UI_REVIEW,
            install_on_exit: !crate::UI_REVIEW,
        }
    }
}

impl Settings {
    fn auto_install(&self) -> bool {
        self.automatic && self.install_on_exit
    }
}

pub enum ProjectPage {
    Releases,
    Manual,
}

pub fn open_project_page(owner: windows::Win32::Foundation::HWND, page: ProjectPage) -> Result<()> {
    let url = match page {
        ProjectPage::Releases => github::RELEASES,
        ProjectPage::Manual => "https://github.com/Saksk-IT/CodexDock/blob/main/docs/%E4%BD%BF%E7%94%A8%E6%89%8B%E5%86%8C.md",
    };
    use windows::{
        core::w,
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    let result = unsafe {
        ShellExecuteW(
            owner,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    ensure!(
        result.0 as isize > 32,
        "无法打开浏览器，请直接访问 CodexDock 的 GitHub 项目页面"
    );
    Ok(())
}

struct Release {
    manifest: Manifest,
    bytes: Vec<u8>,
}

enum Check {
    NoUpdate(Version),
    Available(Release),
}

enum Event {
    Progress { version: String, percent: u64 },
    Finished(Result<Check>),
}

fn check(
    key: &str,
    current: &str,
    mut fetch: impl FnMut(&str, u64, &mut dyn FnMut(u64)) -> Result<Vec<u8>>,
    report: impl Fn(Event),
) -> Result<Check> {
    let bytes = fetch(&github::latest_url(), MAX_MANIFEST, &mut |_| {})?;
    let (manifest, version) = Manifest::read(Windows, &bytes, key)?;
    if !upgrade(&version, &Version::parse(current)?) {
        return Ok(Check::NoUpdate(version));
    }
    let mut progress = |percent| {
        report(Event::Progress {
            version: manifest.version.clone(),
            percent,
        })
    };
    progress(0);
    let bytes = fetch(&github::exe_url(&manifest), manifest.size, &mut progress)?;
    manifest.verify_file(Windows, &bytes)?;
    Ok(Check::Available(Release { manifest, bytes }))
}

fn check_github(current: &str, report: impl Fn(Event)) -> Result<Check> {
    check(
        KEY,
        current,
        |url, limit, progress| github::fetch(url, limit, progress),
        report,
    )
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
        upgrade(
            &release.manifest.verify(Windows, key)?,
            &Version::parse(current)?
        ),
        "不允许降级或重复安装"
    );
    release.manifest.verify_file(Windows, &release.bytes)?;
    // Preserve original artifacts in the local publisher cache.
    let artifact = Windows.file_name(current);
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
        release.manifest.verify_file(Windows, &fs::read(&tmp)?)?;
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
    job: Option<Receiver<Event>>,
    pub checked: Option<String>,
    pub latest: Option<String>,
    pub percent: Option<u64>,
    #[cfg(test)]
    live: bool,
    last: Option<Instant>,
    pending: Option<Release>,
    manual: bool,
    pub status: String,
    pub restart: bool,
}
impl Updater {
    pub(crate) fn manual_check(&self) -> bool {
        self.manual
    }
    pub fn ready(&self) -> bool {
        self.pending.is_some()
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn begin(&mut self, manual: bool) -> Result<()> {
        ensure!(self.job.is_none(), "正在检查更新");
        self.last = Some(Instant::now());
        self.percent = None;
        diagnostic!("update.check", manual = manual, source = "github");
        let (tx, rx) = mpsc::channel();
        #[cfg(test)]
        let live = self.live;
        std::thread::Builder::new()
            .name("update".into())
            .spawn(move || {
                #[cfg(test)]
                if !live {
                    let _ = tx.send(Event::Finished(Ok(Check::NoUpdate(
                        Version::parse(VERSION).unwrap(),
                    ))));
                    return;
                }
                let result = check_github(VERSION, |event| {
                    let _ = tx.send(event);
                });
                let _ = tx.send(Event::Finished(result));
            })?;
        self.manual = manual;
        self.job = Some(rx);
        self.status = "正在从 GitHub 检查签名更新…".into();
        Ok(())
    }

    pub fn tick(&mut self, settings: &Settings) -> Option<bool> {
        if let Some(rx) = &self.job {
            let mut changed = false;
            let result = loop {
                match rx.try_recv() {
                    Ok(Event::Progress { version, percent }) => {
                        self.status = if percent == 100 {
                            format!("正在校验 v{version} 的文件…")
                        } else {
                            format!("正在下载 v{version}　{percent}%")
                        };
                        self.latest = Some(version);
                        self.percent = Some(percent);
                        changed = true;
                    }
                    Ok(Event::Finished(result)) => break result,
                    Err(mpsc::TryRecvError::Empty) => return changed.then_some(false),
                    Err(_) => break Err(anyhow::anyhow!("更新任务中断，请重试")),
                }
            };
            self.job = None;
            self.percent = None;
            self.checked = Some(chrono::Local::now().format("%m-%d %H:%M").to_string());
            self.status = match result {
                // Never replace a sandboxed build with one pointing at production profiles.
                Ok(Check::Available(release)) if crate::UI_REVIEW => {
                    self.latest = Some(release.manifest.version.clone());
                    format!(
                        "v{} 已通过校验。隔离预览版不安装正式更新。",
                        release.manifest.version
                    )
                }
                Ok(Check::Available(release)) => {
                    diagnostic!("update.verified", automatic = settings.automatic);
                    self.latest = Some(release.manifest.version.clone());
                    let msg = format!(
                        "v{} 已验证，{}",
                        release.manifest.version,
                        if settings.auto_install() {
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
                    self.latest = Some(version.to_string());
                    if version.to_string() == VERSION {
                        "当前已是最新正式版".into()
                    } else {
                        format!("GitHub 正式版 v{version}，保留当前较新版本")
                    }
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
            if let Err(e) = self.begin(false) {
                self.status = e.to_string();
            }
            return Some(false);
        }
        None
    }

    pub fn on_exit(&mut self, root: &Path, settings: &Settings) -> Result<()> {
        if self.restart || settings.auto_install() {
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
