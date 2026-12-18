//! A YAML source supplies individual nodes, never a runnable configuration.
use crate::{
    model::{Account, Model, Unit},
    protected::Protected,
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, fs, io::Read, path::Path};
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

struct Node {
    name: String,
    kind: String,
    value: Value,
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
        #[derive(Deserialize)]
        struct Source {
            proxies: Vec<yaml_serde::Value>,
        }
        // Do not surface YAML errors verbatim. They may quote secrets.
        let source: Source = yaml_serde::from_slice(bytes)
            .map_err(|_| anyhow::anyhow!("需要包含 proxies 节点列表的 Mihomo / Clash YAML 文件"))?;
        ensure!(source.proxies.len() <= 5000, "单个文件最多支持 5000 个节点");
        let mut catalog = Self {
            nodes: Vec::new(),
            skipped: 0,
        };
        let mut names = HashSet::new();
        for mut entry in source.proxies {
            entry
                .apply_merge()
                .map_err(|_| anyhow::anyhow!("节点合并字段无效"))?;
            let node = serde_json::to_value(entry)
                .ok()
                .and_then(|value| Node::parse(value).ok());
            if let Some(node) = node {
                ensure!(
                    names.insert(node.name.clone()),
                    "配置中有重名节点，请先修改名称"
                );
                catalog.nodes.push(node.seal()?);
            } else {
                catalog.skipped += 1;
            }
        }
        ensure!(
            !catalog.nodes.is_empty(),
            "没有可用的独立节点，请检查协议、证书选项和 proxies 列表"
        );
        Ok(catalog)
    }
}

// Never accept routing adapters, nested proxy references, local key files,
// external programs, or an instruction to disable TLS verification.
fn check_options(v: &Value, depth: u8) -> Result<()> {
    ensure!(depth <= 16, "节点参数嵌套过深");
    match v {
        Value::Object(map) => {
            for (key, value) in map {
                match key.to_ascii_lowercase().replace('_', "-").as_str() {
                    "dialer-proxy" | "interface-name" | "routing-mark" | "detour"
                    | "config-path" | "client-cert" | "client-key" | "certificate"
                    | "private-key" | "ca" | "ca-str" | "plugin-path" | "proxy-provider"
                    | "ech-opts" => bail!("节点含不支持的配置"),
                    "skip-cert-verify" | "insecure" => {
                        ensure!(value == false, "节点禁用了证书校验")
                    }
                    _ => {}
                }
                check_options(value, depth + 1)?;
            }
        }
        Value::Array(list) => {
            for value in list {
                check_options(value, depth + 1)?;
            }
        }
        Value::String(s) => ensure!(s.len() <= 65536 && !s.contains('\0'), "节点参数无效"),
        _ => {}
    }
    Ok(())
}

impl Node {
    fn parse(mut value: Value) -> Result<Self> {
        check_options(&value, 0)?;
        let name = value["name"]
            .as_str()
            .context("缺少节点名称")?
            .trim()
            .to_owned();
        ensure!(
            !name.is_empty() && name.chars().count() <= 128 && !name.chars().any(char::is_control),
            "节点名称无效"
        );
        let kind = value["type"].as_str().context("缺少协议")?.to_owned();
        ensure!(
            matches!(
                kind.as_str(),
                "ss" | "ssr"
                    | "vmess"
                    | "vless"
                    | "trojan"
                    | "hysteria"
                    | "hysteria2"
                    | "tuic"
                    | "anytls"
                    | "socks5"
                    | "http"
                    | "snell"
            ),
            "暂不支持此协议"
        );
        ensure!(
            value["server"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty()),
            "缺少节点地址"
        );
        let port = value["port"]
            .as_u64()
            .or_else(|| value["port"].as_str()?.parse().ok());
        ensure!(matches!(port, Some(1..=65535)), "节点端口无效");
        value["port"] = json!(port);
        value["name"] = json!(name);
        ensure!(
            serde_json::to_vec(&value)?.len() <= 128 * 1024,
            "节点参数过长"
        );
        Ok(Self { name, kind, value })
    }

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

fn config(mut node: Value, port: u16) -> Value {
    // A fixed internal name avoids special names and rule syntax in YAML labels.
    node["name"] = json!("dock-node");
    json!({
        "mixed-port": port, "bind-address": "127.0.0.1", "allow-lan": false,
        "mode": "rule", "log-level": "silent", "find-process-mode": "off",
        "geo-auto-update": false, "profile": {"store-selected": false, "store-fake-ip": false},
        "tun": {"enable": false}, "dns": {"enable": false},
        "proxies": [node],
        // Mihomo skips unsupported UDP nodes. Never reach its default DIRECT.
        "rules": ["MATCH,dock-node", "MATCH,REJECT"]
    })
}
