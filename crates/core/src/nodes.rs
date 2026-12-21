//! Shared parser for standalone nodes. Do not execute a user's YAML as a configuration.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const MAX_FILE: u64 = 8 * 1024 * 1024;

#[derive(Serialize)]
pub struct Node {
    pub name: String,
    pub kind: String,
    pub value: Value,
}

pub fn parse(bytes: &[u8]) -> Result<(Vec<Node>, usize)> {
    ensure!(bytes.len() as u64 <= MAX_FILE, "代理配置文件不能超过 8 MB");
    #[derive(Deserialize)]
    struct Source {
        proxies: Vec<yaml_serde::Value>,
    }
    // Do not surface YAML errors verbatim. They may quote secrets.
    let source: Source = yaml_serde::from_slice(bytes)
        .map_err(|_| anyhow::anyhow!("需要包含 proxies 节点列表的 Mihomo / Clash YAML 文件"))?;
    ensure!(source.proxies.len() <= 5000, "单个文件最多支持 5000 个节点");
    let mut nodes = Vec::new();
    let mut skipped = 0;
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
            nodes.push(node);
        } else {
            skipped += 1;
        }
    }
    ensure!(
        !nodes.is_empty(),
        "没有可用的独立节点，请检查协议、证书选项和 proxies 列表"
    );
    Ok((nodes, skipped))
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
    pub fn parse(mut value: Value) -> Result<Self> {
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
}

pub fn config(mut node: Value, port: u16) -> Value {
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

/// Local configuration supplied by a platform adapter. No DNS lookup or
/// credential-bearing URL is accepted here.
pub fn http_address(value: &str) -> Result<std::net::SocketAddr> {
    let addr = value.strip_prefix("http://").unwrap_or(value);
    let addr = addr
        .strip_prefix("localhost:")
        .map(|port| format!("127.0.0.1:{port}"))
        .unwrap_or_else(|| addr.to_string());
    let socket: std::net::SocketAddr = addr
        .parse()
        .context("HTTP 代理请输入 IP:端口 或 localhost:端口，不支持密码和路径")?;
    ensure!(
        socket.port() != 0 && !socket.ip().is_unspecified(),
        "代理地址或端口无效"
    );
    Ok(socket)
}

pub fn http_url(address: std::net::SocketAddr) -> String {
    format!("http://{address}")
}

pub fn browser_route(url: &str) -> String {
    if url.is_empty() {
        "--no-proxy-server".into()
    } else {
        format!("--proxy-server={url}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Environment {
    Windows,
    Posix,
}

/// Empty values remove inherited settings. Keep platform-specific ALL_PROXY
/// behaviour and the exact loopback exceptions used by existing clients.
pub fn environment(url: &str, flavor: Environment) -> impl Iterator<Item = (&'static str, &str)> {
    let (keys, bypass): (&[&str], _) = match flavor {
        Environment::Windows => (
            &[
                "HTTP_PROXY",
                "HTTPS_PROXY",
                "ALL_PROXY",
                "NO_PROXY",
                "NODE_USE_ENV_PROXY",
            ],
            "localhost,127.0.0.1,::1,[::1]",
        ),
        Environment::Posix => (
            &[
                "http_proxy",
                "https_proxy",
                "HTTP_PROXY",
                "HTTPS_PROXY",
                "ALL_PROXY",
                "all_proxy",
                "NO_PROXY",
                "no_proxy",
            ],
            "localhost,127.0.0.1,::1",
        ),
    };
    keys.iter().copied().map(move |key| {
        let value = match key {
            "NO_PROXY" | "no_proxy" => bypass,
            "NODE_USE_ENV_PROXY" => "1",
            "ALL_PROXY" | "all_proxy" if flavor == Environment::Posix => "",
            _ => url,
        };
        (key, value)
    })
}
