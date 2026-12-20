//! Shared parser for standalone nodes. Do not execute a user's YAML as a configuration.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Serialize)]
pub(crate) struct Node {
    pub name: String,
    pub kind: String,
    pub value: Value,
}

pub(crate) fn parse(bytes: &[u8]) -> Result<(Vec<Node>, usize)> {
    ensure!(bytes.len() <= 8 * 1024 * 1024, "代理配置文件不能超过 8 MB");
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

pub(crate) fn config(mut node: Value, port: u16) -> Value {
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
