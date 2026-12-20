//! Keep import, instance editing and batch changes on the same validation path.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

pub(super) fn managed(value: &str) -> Result<Option<String>> {
    value
        .strip_prefix("node:")
        .map(|id| {
            let id = Uuid::parse_str(id).context("节点编号无效")?;
            Ok(format!("CODEXDOCK_NODE_{}", id.simple()))
        })
        .transpose()
}

pub(super) fn endpoint(value: &str) -> Result<std::net::SocketAddr> {
    if let Some(key) = managed(value)? {
        let port = std::env::var(key)
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|port| *port > 1023)
            .context("代理节点未启动，请在工作台检查内核")?;
        return Ok(([127, 0, 0, 1], port).into());
    }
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

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Options {
    pub group: String,
    pub note: String,
    pub tags: Vec<String>,
    pub proxy: String,
    pub task_proxy: String,
    pub favorite: bool,
    pub flagged: bool,
    pub archived: bool,
}

pub(super) fn normalize_tags(tags: Vec<String>) -> Result<Vec<String>> {
    let mut values = Vec::new();
    let mut seen = HashSet::new();
    for raw in tags {
        let tag = raw.trim();
        if tag.is_empty() || tag == "降智" || !seen.insert(tag.to_lowercase()) {
            continue;
        }
        ensure!(
            tag.chars().count() <= 48 && !tag.chars().any(char::is_control),
            "标签最多 48 个字符，不得包含控制字符"
        );
        ensure!(values.len() < 32, "每个实例最多 32 个标签");
        values.push(tag.to_owned());
    }
    Ok(values)
}

impl Options {
    pub fn validated(mut self) -> Result<Self> {
        self.group = self.group.trim().to_owned();
        self.tags = normalize_tags(self.tags)?;
        ensure!(
            self.group.chars().count() <= 48 && self.note.chars().count() <= 500,
            "分组最多 48 个字符，备注最多 500 个字符"
        );
        for addr in [&self.proxy, &self.task_proxy] {
            if !matches!(addr.as_str(), "" | "direct") && managed(addr)?.is_none() {
                endpoint(addr)?;
            }
        }
        Ok(self)
    }

    pub fn background_route(&self) -> &str {
        if self.task_proxy.is_empty() {
            &self.proxy
        } else {
            &self.task_proxy
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Change {
    pub ids: Vec<Uuid>,
    pub action: Action,
    #[serde(default)]
    pub value: String,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Action {
    SetGroup,
    AddTag,
    RemoveTag,
    ClearTags,
    Flag,
    Unflag,
    Pin,
    Unpin,
    Archive,
    Restore,
    SetProxy,
    SetTaskProxy,
}

impl Change {
    pub fn targets(&self) -> Result<HashSet<Uuid>> {
        let ids: HashSet<_> = self.ids.iter().copied().collect();
        ensure!(
            (1..=500).contains(&ids.len()) && ids.len() == self.ids.len(),
            "请选择 1 至 500 个不同实例"
        );
        Ok(ids)
    }

    pub fn apply(&self, original: &Options) -> Result<Options> {
        let mut next = original.clone();
        let value = self.value.trim();
        match self.action {
            Action::SetGroup => next.group = value.into(),
            Action::AddTag | Action::RemoveTag => {
                ensure!(
                    !value.is_empty() && value != "降智",
                    "请填写普通标签，降智标记可单独设置"
                );
                if self.action == Action::AddTag {
                    next.tags.push(value.into());
                } else {
                    next.tags
                        .retain(|t| t.to_lowercase() != value.to_lowercase());
                }
            }
            Action::ClearTags => next.tags.clear(),
            Action::Flag | Action::Unflag => next.flagged = self.action == Action::Flag,
            Action::Pin | Action::Unpin => next.favorite = self.action == Action::Pin,
            Action::Archive | Action::Restore => next.archived = self.action == Action::Archive,
            Action::SetProxy => next.proxy = value.into(),
            Action::SetTaskProxy => next.task_proxy = value.into(),
        }
        next.validated()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn managed_proxies_require_the_selected_engine() -> Result<()> {
        let id = Uuid::new_v4();
        let slot = format!("node:{id}");
        let item = Options {
            proxy: slot.clone(),
            ..Options::default()
        }
        .validated()?;
        assert_eq!(item.background_route(), slot);
        assert!(endpoint(&slot).is_err());
        assert!(managed("node:../bad").is_err());
        assert_eq!(
            managed(&slot)?,
            Some(format!("CODEXDOCK_NODE_{}", id.simple()))
        );
        Ok(())
    }

    #[test]
    fn legacy_settings_and_overrides_keep_client_and_background_separate() -> Result<()> {
        let item: Options =
            serde_json::from_value(json!({"proxy":"localhost:8080","favorite":true}))?;
        assert_eq!(item.background_route(), "localhost:8080");
        let id = Uuid::new_v4();
        let change: Change =
            serde_json::from_value(json!({"ids":[id],"action":"setTaskProxy","value":"direct"}))?;
        assert!(change.targets()?.contains(&id));
        let new = change.apply(&item)?;
        assert_eq!(new.background_route(), "direct");
        assert_eq!(new.proxy, item.proxy);
        assert!(new.favorite);
        assert_eq!(serde_json::to_value(new)?["taskProxy"], "direct");
        for addr in [
            "host:666",
            "127.0.0.1:0",
            "user@localhost:86",
            "http://127.0.0.1:88/path",
        ] {
            assert!(endpoint(addr).is_err());
        }
        Ok(())
    }

    #[test]
    fn tag_operations_preserve_quality_and_validate_whole_selection() -> Result<()> {
        let id = Uuid::new_v4();
        let mut change = Change {
            ids: vec![id, id],
            action: Action::AddTag,
            value: "dev".into(),
        };
        assert!(change.targets().is_err());
        change.ids.clear();
        assert!(change.targets().is_err());
        let old = Options {
            tags: vec![" Dev ".into(), "工具".into()],
            flagged: true,
            ..Default::default()
        };
        let mut new = change.apply(&old)?;
        assert_eq!(new.tags, ["Dev", "工具"]);
        change.action = Action::RemoveTag;
        new = change.apply(&new)?;
        assert_eq!(new.tags, ["工具"]);
        assert!(new.flagged);
        change.action = Action::AddTag;
        for invalid in ["".to_owned(), "降智".into(), "x".repeat(49)] {
            change.value = invalid;
            assert!(change.apply(&new).is_err());
        }
        assert!(normalize_tags((0..33).map(|n| n.to_string()).collect()).is_err());
        assert_eq!(old.tags.len(), 2);
        Ok(())
    }
}
