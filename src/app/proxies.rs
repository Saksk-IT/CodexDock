use super::*;
use crate::proxy::{self, Catalog};
use std::collections::HashMap;
use uuid::Uuid;

enum Finished {
    Import(Catalog),
    Install,
    Probe(Uuid, Result<String>),
}

#[derive(Default)]
pub struct ProxyPanel {
    pub tab: usize,
    pub filter: String,
    pub node_filter: String,
    pub mail: Option<Form>,
    pub results: HashMap<Uuid, String>,
    pub status: String,
    pending: Option<Receiver<Result<Finished>>>,
}

impl ProxyPanel {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn selection(&self, m: &Model, target: Target) -> Option<Uuid> {
        match target {
            Target::Unit(i) => m.units[i].launch_proxy(),
            Target::Account(k) => m.accounts[k].proxy,
            Target::NewAccount => self.mail.as_ref()?.mail_proxy.as_ref().map(|(id, _)| *id),
        }
    }
}

impl App {
    pub(super) fn open_proxy(&mut self, target: Target) {
        self.popup = Some(Popup::Proxy(target));
        self.proxy_ui.node_filter.clear();
        let id = self.proxy_ui.selection(&self.data, target);
        self.picked = self.data.proxies.iter().position(|r| Some(r.id) == id);
        self.sheet = self.picked.unwrap_or_default().saturating_sub(2) as f32 * 41.;
    }

    pub(super) fn proxy_action(&mut self, target: Target, key: &str, k: usize) -> Result<()> {
        match key {
            "proxyFile" | "proxyTest" => return self.proxy_manager(key, k),
            "proxyFind" => {
                self.form = Some(Form::new(
                    self.hwnd,
                    &self.canvas,
                    ("proxyFind", 0),
                    "搜索节点",
                    "输入节点名的一部分，留空显示全部节点。",
                    "搜索",
                    &[("节点名称", self.proxy_ui.node_filter.clone())],
                )?);
            }
            "proxyShowAll" => {
                self.proxy_ui.node_filter.clear();
                self.sheet = 0.;
                self.picked = None;
            }
            "proxyPick" => {
                ensure!(k < self.data.proxies.len(), "请选择代理节点");
                self.picked = Some(k);
            }
            "proxyClear" | "proxySave" | "proxyRevert" => {
                if key == "proxyRevert" {
                    ensure!(
                        matches!(target, Target::Unit(i) if self.data.units[i].pending_proxy.is_some()),
                        "此实例没有预设的代理更改"
                    );
                }
                let node = if key == "proxySave" {
                    Some(
                        self.picked
                            .and_then(|j| self.data.proxies.get(j))
                            .context("请先选择一个节点")?,
                    )
                } else {
                    None
                };
                let id = node.map(|r| r.id);
                match target {
                    Target::NewAccount => {
                        self.proxy_ui
                            .mail
                            .as_mut()
                            .context("请重新添加账号")?
                            .mail_proxy = node.map(|r| (r.id, r.name.clone()));
                        self.dismiss();
                        return Ok(());
                    }
                    Target::Unit(i) => {
                        self.check_unit(i)?;
                        let unit = &self.data.units[i];
                        ensure!(
                            !unit.bound().is_some_and(|id| self.tasks.busy(id)),
                            "请等待关联账号的后台任务结束"
                        );
                        // This is a settings-only write. Directory ownership
                        // is checked at login handoff and client launch.
                        let node = if key == "proxyRevert" { unit.proxy } else { id };
                        self.data.units[i].configure_proxy(node);
                    }
                    Target::Account(k) => {
                        ensure!(
                            !self.reserved(&self.data.accounts[k].id),
                            "请等待此账号的实例操作结束"
                        );
                        let a = &mut self.data.accounts[k];
                        ensure!(!self.tasks.busy(&a.id), "请等待此账号的后台任务或授权结束");
                        a.proxy = id;
                    }
                }
                self.commit()?;
                self.dismiss();
                self.toast(match (target, id) {
                    (Target::Unit(i), _) if self.data.units[i].pending_proxy.is_some() => {
                        "已保存，实例重启后生效。当前窗口继续使用原网络。"
                    }
                    (Target::Unit(i), _) if self.data.units[i].profile.last_pid.is_some() => {
                        "已保留当前实例的网络设置"
                    }
                    (Target::Unit(_), None) => "已取消实例代理，下次启动使用默认网络",
                    (Target::Unit(_), Some(_)) => "已保存实例代理，下次启动时生效",
                    (Target::Account(_), None) => {
                        "已取消账号专用代理，将跟随绑定实例或使用默认网络"
                    }
                    _ => "已保存代理设置",
                });
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn proxy_manager(&mut self, key: &str, k: usize) -> Result<()> {
        match key {
            "proxyTab" | "proxyResetSearch" => {
                if key == "proxyTab" {
                    self.proxy_ui.tab = k;
                }
                self.proxy_ui.filter.clear();
                self.scroll = 0.;
            }
            "proxySearch" => self.form(
                ("proxySearch", 0),
                "搜索代理管理列表",
                "输入当前列表中的节点名、实例名或账号邮箱。留空显示全部。",
                "应用搜索",
                &[("搜索内容", self.proxy_ui.filter.clone())],
            )?,
            "proxyPath" => {
                ensure!(!self.proxy_ui.busy(), "请等待代理管理任务结束");
                let route = self.data.proxies.get(k).context("找不到节点")?;
                let (help, label) = if route.follow_system {
                    ("若 Clash TUN 接管此节点的公网 IP，改用可用的物理网卡连接节点。目标请求仍走此节点，已启动实例重启后生效。","启用自动选路")
                } else {
                    ("由 Windows 决定如何连接此节点，包括通过 Clash TUN。需要串联代理时可选此项。已启动实例重启后生效。","改为跟随系统")
                };
                self.form(
                    ("proxyPath", k),
                    &format!("节点选路 · {}", route.name),
                    help,
                    label,
                    &[],
                )?;
            }
            "proxyDelete" => {
                let route = self.data.proxies.get(k).context("找不到节点")?;
                ensure!(
                    !self.data.proxy_used(route.id),
                    "此节点已分配，请先更改关联账号或实例的代理设置"
                );
                let info = format!(
                    "将从本机节点库移除「{}」。原 YAML 文件保持不变。",
                    route.name
                );
                self.form(("proxyDelete", k), "删除代理节点", &info, "删除节点", &[])?;
            }
            "proxyFile" | "proxyInstall" | "proxyDownload" | "proxyTest" => {
                ensure!(!self.proxy_ui.busy(), "代理管理任务正在执行，请稍候");
                let (tx, rx) = channel();
                let status = match key {
                    "proxyTest" => {
                        let route = self.data.proxies.get(k).context("找不到节点")?.clone();
                        self.proxy_ui.results.insert(route.id, "正在检测…".into());
                        self.runtime.spawn(async move {
                            let id = route.id;
                            let _ = tx.send(Ok(Finished::Probe(id, proxy::probe(route).await)));
                        });
                        "正在通过所选节点检测出口 IP…"
                    }
                    "proxyFile" => {
                        let Some(path) = crate::forms::proxy_file(self.hwnd, false)? else {
                            return Ok(());
                        };
                        self.runtime.spawn_blocking(move || {
                            let _ = tx.send(Catalog::load(&path).map(Finished::Import));
                        });
                        "正在解析并加密节点…"
                    }
                    _ => {
                        let archive = if key == "proxyInstall" {
                            let Some(path) = crate::forms::proxy_file(self.hwnd, true)? else {
                                return Ok(());
                            };
                            Some(path)
                        } else {
                            None
                        };
                        let root = self.root.clone();
                        self.runtime.spawn_blocking(move || {
                            let _ = tx.send(
                                proxy::install(&root, archive.as_deref())
                                    .map(|_| Finished::Install),
                            );
                        });
                        if key == "proxyInstall" {
                            "正在校验并安装内核…"
                        } else {
                            "正在从 GitHub 下载并校验 Mihomo 内核…"
                        }
                    }
                };
                self.proxy_ui.status = status.into();
                self.proxy_ui.pending = Some(rx);
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn change_proxy_path(&mut self, k: usize) -> Result<()> {
        ensure!(!self.proxy_ui.busy(), "请等待代理管理任务结束");
        let mut nodes = self.data.proxies.clone();
        let node = nodes.get_mut(k).context("找不到节点")?;
        node.follow_system = !node.follow_system;
        let id = node.id;
        self.db.save_proxies(&nodes)?;
        self.data.proxies = nodes;
        self.proxy_ui.results.remove(&id);
        self.proxy_ui.status = "选路方式已保存。新任务立即生效，运行中的实例需重启。".into();
        Ok(())
    }

    pub(super) fn delete_proxy(&mut self, k: usize) -> Result<()> {
        ensure!(!self.proxy_ui.busy(), "请等待代理管理任务结束");
        let id = self.data.proxies.get(k).context("找不到节点")?.id;
        ensure!(!self.data.proxy_used(id), "请先解除节点的所有分配");
        let mut nodes = self.data.proxies.clone();
        nodes.remove(k);
        self.db.save_proxies(&nodes)?;
        self.data.proxies = nodes;
        self.proxy_ui.results.remove(&id);
        self.proxy_ui.status.clear();
        self.toast("已删除节点");
        Ok(())
    }

    pub(super) fn import_proxies(&mut self, catalog: Catalog) -> Result<String> {
        let mut nodes = self.data.proxies.clone();
        let known: HashSet<_> = self.data.proxies.iter().map(|r| &r.name).collect();
        let total = catalog.nodes.len();
        nodes.extend(
            catalog
                .nodes
                .into_iter()
                .filter(|r| !known.contains(&r.name)),
        );
        let added = nodes.len() - self.data.proxies.len();
        ensure!(nodes.len() <= 5000, "节点库最多保存 5000 个节点");
        if added > 0 {
            self.db.save_proxies(&nodes)?;
            self.data.proxies = nodes;
        }
        if matches!(self.popup, Some(Popup::Proxy(_))) {
            self.proxy_ui.node_filter.clear();
            self.sheet = if added > 0 {
                (self.data.proxies.len() - added) as f32 * 41.
            } else {
                0.
            };
            self.picked = None;
        } else if self.page == 6 {
            self.proxy_ui.tab = 0;
            self.proxy_ui.filter.clear();
            self.scroll = 0.;
        }
        Ok(format!(
            "新增 {added} 个节点，跳过 {} 个同名和 {} 个不支持的条目",
            total - added,
            catalog.skipped
        ))
    }

    pub(super) fn poll_proxy(&mut self) -> bool {
        let Some(rx) = &self.proxy_ui.pending else {
            return false;
        };
        let finished = match rx.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err(anyhow::anyhow!("代理管理任务中断")),
        };
        self.proxy_ui.pending = None;
        let result = finished.and_then(|event| match event {
            Finished::Import(catalog) => self.import_proxies(catalog),
            Finished::Install => Ok("已校验并安装 Mihomo 1.19.33".into()),
            Finished::Probe(id, result) => {
                diagnostic!(
                    "proxy.probe",
                    result = result
                        .as_ref()
                        .err()
                        .map_or("ok", |e| crate::diagnostics::category(&e.to_string()))
                );
                let message = result.as_deref().unwrap_or("检测失败");
                self.proxy_ui.results.insert(id, message.to_owned());
                result.map(|s| format!("出口检测完成 · {s}"))
            }
        });
        self.proxy_ui.status = result.unwrap_or_else(|e| {
            diagnostic!("proxy.task_error", error = crate::diagnostics::failure(&e));
            e.to_string()
        });
        if self.page != 6 || self.popup.is_some() {
            self.toast(self.proxy_ui.status.clone());
        }
        true
    }
}
