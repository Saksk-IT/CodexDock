//! Read-only version monitoring for the shared ChatGPT installation.
//! Opening the fixed Store listing is separate from CodexDock's own updater.
use crate::{
    launch::package::version::{self, Build, Running},
    model::{Model, Unit},
    upstream::InstanceLaunchMode,
};
use anyhow::{ensure, Context, Result};
use std::{
    collections::HashMap,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use windows::{
    core::w,
    Win32::{
        Foundation::HWND,
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

const FEED: &str = "https://persistent.oaistatic.com/codex-app-prod/windows-store-update.json";
const INTERVAL: Duration = Duration::from_secs(3600);

pub fn open_store(hwnd: HWND) -> Result<()> {
    let result = unsafe {
        ShellExecuteW(
            hwnd,
            w!("open"),
            w!("ms-windows-store://pdp/?ProductId=9PLM9XGG6VKS"),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    ensure!(
        result.0 as isize > 32,
        "无法打开 Microsoft Store，请在商店中搜索 OpenAI 的 ChatGPT"
    );
    Ok(())
}

fn parse_feed(bytes: &[u8]) -> Result<Build> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Feed {
        schema_version: u32,
        package_identity: String,
        store_product_id: String,
        build_version: String,
    }
    let feed: Feed = serde_json::from_slice(bytes).context("无法读取官方版本清单")?;
    ensure!(
        feed.schema_version == 1
            && feed.package_identity == "OpenAI.Codex"
            && feed.store_product_id == "9PLM9XGG6VKS",
        "官方清单与 ChatGPT 商店包不匹配"
    );
    Build::parse(&feed.build_version).context("官方清单的商店版本号无效")
}

fn latest() -> Result<Build> {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(12)))
        .max_redirects(0)
        .user_agent(concat!("CodexDock/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent();
    let mut response = agent
        .get(FEED)
        .call()
        .context("连接失败，请检查网络后重试")?;
    ensure!(response.status().as_u16() == 200, "无法取得官方版本清单");
    let data = response
        .body_mut()
        .with_config()
        .limit(16384)
        .read_to_vec()
        .context("版本清单下载失败，请重试")?;
    parse_feed(&data)
}

type Receipt = (u32, u64);
fn receipt(unit: &Unit) -> Option<Receipt> {
    if unit.profile.launch_mode != InstanceLaunchMode::App || unit.process_issue.is_some() {
        return None;
    }
    Some((unit.profile.last_pid?, unit.birth))
}

#[derive(Default)]
struct Local {
    installed: Option<Build>,
    error: bool,
    staged: Option<Build>,
    clients: HashMap<Receipt, Option<Running>>,
}

impl Local {
    fn read(ids: Vec<Receipt>, latest: Option<Build>) -> Self {
        let result = version::registered_build();
        let error = result.is_err();
        let installed = result.ok().flatten();
        let staged = latest.filter(|v| installed.is_some_and(|i| i < *v) && v.staged());
        let clients = ids
            .into_iter()
            .map(|(pid, birth)| ((pid, birth), version::running(pid, birth)))
            .collect();
        Self {
            installed,
            error,
            staged,
            clients,
        }
    }
}

#[derive(Default)]
pub struct Versions {
    local: Local,
    scan: Option<JoinHandle<Local>>,
    scanned: Option<Instant>,
    check: Option<JoinHandle<Result<Build>>>,
    checked: Option<Instant>,
    latest: Option<Build>,
    error: Option<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum State {
    Checking,
    Unknown,
    Current,
    Available,
    Staged,
    Restart,
}

impl Versions {
    pub fn checking(&self) -> bool {
        self.check.is_some()
    }

    pub fn check(&mut self) -> Result<()> {
        ensure!(!self.checking(), "正在检查 ChatGPT 版本");
        self.checked = Some(Instant::now());
        self.rescan();
        self.check = Some(
            thread::Builder::new()
                .name("chatgpt-update".into())
                .spawn(latest)
                .context("无法启动版本检查")?,
        );
        Ok(())
    }

    pub fn rescan(&mut self) {
        self.scanned = None;
    }

    // The local scan never waits for the network. An old scan cannot populate
    // the card of a replacement process, even when Windows reuses its PID.
    pub fn tick(&mut self, m: &Model, automatic: bool) -> bool {
        let mut changed = false;
        if let Some(job) = self.check.take_if(|j| j.is_finished()) {
            match job
                .join()
                .unwrap_or_else(|_| anyhow::bail!("版本检查中断，请重试"))
            {
                Ok(build) => {
                    self.latest = Some(build);
                    self.error = None;
                }
                Err(e) => {
                    self.latest = None;
                    self.error = Some(e.to_string());
                }
            }
            self.rescan();
            changed = true;
        }
        if let Some(job) = self.scan.take_if(|j| j.is_finished()) {
            self.local = job.join().unwrap_or_else(|_| Local {
                error: true,
                ..Default::default()
            });
            changed = true;
        }
        if self.scan.is_none()
            && (self
                .scanned
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(30))
                || m.units
                    .iter()
                    .filter_map(receipt)
                    .any(|r| !self.local.clients.contains_key(&r)))
        {
            let ids = m.units.iter().filter_map(receipt).collect();
            let latest = self.latest;
            self.scanned = Some(Instant::now());
            self.scan = thread::Builder::new()
                .name("chatgpt-versions".into())
                .spawn(move || Local::read(ids, latest))
                .ok();
            if self.scan.is_none() {
                self.local.error = true;
                changed = true;
            }
        }
        if automatic
            && self.local.installed.is_some()
            && !self.checking()
            && self.checked.is_none_or(|t| t.elapsed() >= INTERVAL)
        {
            if let Err(err) = self.check() {
                self.error = Some(err.to_string());
            }
            changed = true;
        }
        changed
    }

    fn running(&self, u: &Unit) -> Option<Running> {
        self.local.clients.get(&receipt(u)?).copied().flatten()
    }

    pub fn behind(&self, u: &Unit) -> bool {
        matches!((self.running(u), self.local.installed), (Some(Running::Store(v)), Some(i)) if v < i)
    }

    pub fn client_label(&self, u: &Unit) -> String {
        match self.running(u) {
            Some(Running::Store(v)) => format!("ChatGPT  {v}"),
            Some(Running::File(v)) => format!("文件版本  {v}"),
            None if u.process_issue.is_none()
                && receipt(u).is_some_and(|r| !self.local.clients.contains_key(&r)) =>
            {
                "正在读取版本…".into()
            }
            None => "无法读取运行版本".into(),
        }
    }

    pub fn state(&self, m: &Model) -> State {
        if self.checking() {
            return State::Checking;
        }
        let Some(installed) = self.local.installed else {
            return State::Unknown;
        };
        if self.latest.is_some_and(|v| v > installed) {
            if self.latest == self.local.staged {
                State::Staged
            } else {
                State::Available
            }
        } else if m.units.iter().any(|u| self.behind(u)) {
            State::Restart
        } else if self.latest.is_some() {
            State::Current
        } else {
            State::Unknown
        }
    }

    pub fn installed_label(&self) -> String {
        match self.local.installed {
            Some(v) => v.to_string(),
            None if self.local.error => "读取失败，请重试".into(),
            None if self.scanned.is_none() || self.scan.is_some() => "读取中…".into(),
            None => "未找到商店版".into(),
        }
    }
    pub fn latest_label(&self) -> String {
        if self.checking() {
            return "正在检查…".into();
        }
        if let Some(err) = &self.error {
            return err.clone();
        }
        self.latest
            .map_or_else(|| "尚未检查".into(), |v| v.to_string())
    }

    pub fn skydive_hint(&self, m: &Model) -> bool {
        let affected = Build([26, 1215, 4371, 0]);
        self.local.installed == Some(affected)
            || m.units
                .iter()
                .any(|u| self.running(u) == Some(Running::Store(affected)))
    }
}

#[cfg(test)]
mod tests;
