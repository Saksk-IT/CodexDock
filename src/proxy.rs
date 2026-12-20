//! A YAML source supplies individual nodes, never a runnable configuration.
use crate::nodes::{config, Node};
use crate::{
    model::{Account, Model, Unit},
    protected::Protected,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io::Read, path::Path};
use uuid::Uuid;
use zeroize::Zeroizing;

mod engine;
mod maintenance;
#[cfg(test)]
pub(crate) mod tests;
mod uplink;
pub use engine::{helper, installed, Lease, HELPER};
pub use maintenance::{install, probe};

// Keep network failures distinct from authentication, even across the
// account worker, the profile transaction and the progress window.
#[derive(Debug)]
pub(crate) struct ConnectionFailure(pub &'static str);
impl std::fmt::Display for ConnectionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for ConnectionFailure {}

/// The only information passed to Codex, Chromium, and Store activation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint(std::num::NonZeroU16);

impl Endpoint {
    pub fn new(port: u16) -> Result<Self> {
        Ok(Self(port.try_into()?))
    }
    pub fn url(self) -> String {
        format!("http://127.0.0.1:{}", self.0)
    }
    pub fn port(self) -> u16 {
        self.0.get()
    }
    pub fn environment(self, command: &mut std::process::Command) {
        // Windows environment variable names are case insensitive.
        for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            command.env(key, self.url());
        }
        command
            .env("NO_PROXY", "localhost,127.0.0.1,::1,[::1]")
            .env("NODE_USE_ENV_PROXY", "1");
    }
    pub fn browser_args(self) -> [String; 3] {
        [
            format!("--proxy-server={}", self.url()),
            "--disable-quic".into(),
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into(),
        ]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Route {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    /// Opt out of Clash TUN detection for this node, including when chaining proxies.
    #[serde(default)]
    pub follow_system: bool,
    sealed: Protected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Account(usize),
    Unit(usize),
    NewAccount,
}

impl Account {
    pub fn effective_proxy(&self, bound: Option<&Unit>) -> Option<Uuid> {
        self.proxy.or_else(|| bound.and_then(|unit| unit.proxy))
    }
}

impl Model {
    pub fn proxy_node(&self, id: Uuid) -> Option<&Route> {
        self.proxies.iter().find(|route| route.id == id)
    }

    pub fn proxy_name(&self, id: Uuid) -> &str {
        self.proxy_node(id)
            .map_or("节点缺失，请重新选择", |node| node.name.as_str())
    }

    /// Only an absent selection can fall through. A stale ID is a hard error.
    pub fn route(&self, id: Option<Uuid>) -> Result<Option<Route>> {
        id.map(|id| {
            self.proxy_node(id)
                .cloned()
                .context(ConnectionFailure("已分配的代理节点缺失，请重新选择"))
        })
        .transpose()
    }

    pub fn account_proxy(&self, k: usize) -> Option<Uuid> {
        self.accounts[k].effective_proxy(self.owner(k).map(|i| &self.units[i]))
    }

    pub fn proxy_used(&self, id: Uuid) -> bool {
        self.units
            .iter()
            .any(|u| u.proxy == Some(id) || u.launch_proxy() == Some(id))
            || self.accounts.iter().any(|a| a.proxy == Some(id))
    }
}

pub struct Catalog {
    pub nodes: Vec<Route>,
    pub skipped: usize,
}

const MAX_FILE: u64 = 8 * 1024 * 1024;

impl Catalog {
    pub fn load(path: &Path) -> Result<Self> {
        let mut bytes = Zeroizing::new(Vec::new());
        let file = fs::File::open(path).context("无法打开代理配置文件")?;
        file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_FILE, "代理配置文件不能超过 8 MB");
        Self::parse(&bytes)
    }

    pub(crate) fn parse(bytes: &[u8]) -> Result<Self> {
        let (nodes, skipped) = crate::nodes::parse(bytes)?;
        Ok(Self {
            nodes: nodes.into_iter().map(Node::seal).collect::<Result<_>>()?,
            skipped,
        })
    }
}

impl Node {
    fn seal(self) -> Result<Route> {
        let id = Uuid::new_v4();
        Ok(Route {
            id,
            name: self.name,
            kind: self.kind,
            follow_system: false,
            sealed: Protected::seal(&format!("proxy/{id}"), &self.value)
                .context("无法加密代理节点")?,
        })
    }
}

impl Route {
    fn node(&self) -> Result<Value> {
        let raw = self
            .sealed
            .open(&format!("proxy/{}", self.id))
            .context("代理节点无法解密，请重新导入")?;
        let node = Node::parse(raw)?;
        ensure!(
            node.name == self.name && node.kind == self.kind,
            "代理资料已变化，请重新导入"
        );
        Ok(node.value)
    }
}
