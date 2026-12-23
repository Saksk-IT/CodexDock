//! Instance dialogs only keep a draft until Save. Verification, binding and
//! launch always go through the normal operation queue.
use super::*;
use inspector::{Inspector, Page};
use uuid::Uuid;
#[derive(Default)]
pub struct Draft {
    pub id: Option<String>,
    pub name: String,
    pub path: String,
    pub cli: bool,
    pub pin: bool,
    pub detail: bool,
    pub run: bool,
    pub account: Option<usize>,
    pub route: Option<Uuid>,
    pub original: Option<Uuid>,
    pub choice: Option<usize>,
}
impl Draft {
    pub fn index(&self, m: &Model) -> Option<usize> {
        m.units
            .iter()
            .position(|u| Some(&u.profile.id) == self.id.as_ref())
    }
}
impl App {
    pub(super) fn confirm_unit(&mut self, action: Action) -> Result<()> {
        let (key, k) = action;
        let i = if key == "assign" { k / 100000 } else { k };
        let unit = self.data.units.get(i).context("实例已变化")?;
        let detail = self.page == workbench::DETAIL;
        let running = unit.profile.last_pid.is_some();
        let name = &unit.profile.name;
        let current = self
            .data
            .account(i)
            .map(|a| self.data.account_label(a))
            .unwrap_or_else(|| "未绑定账号".to_owned());
        let title = |text: &str| {
            if detail {
                format!("{text} · {name}")
            } else {
                format!("{text}？")
            }
        };
        let mut n = inspector::Notice {
            action,
            unit: detail,
            ..Default::default()
        };
        match key {
            "assign" => {
                let j = k % 100000;
                let a = self.data.accounts.get(j).context("请重新选择账号")?;
                let target = self.data.account_label(j);
                n.title = if running {
                    "确认切换并重启？"
                } else {
                    "确认切换账号？"
                }
                .into();
                n.line = if detail
                    && name.chars().count() + current.chars().count() + target.chars().count() <= 58
                {
                    format!("{name}   ·   {current}  →  {target}")
                } else {
                    format!("实例 {:02} 将切换到 {target}。", unit.number)
                };
                n.info = if running {
                    "请先保存工作。重启会结束该实例的托盘进程，可能中断请求。项目和会话保留。"
                } else {
                    "保留本机项目与原会话，下次启动使用选中的新账号。"
                }
                .into();
                if a.low_quality() {
                    n.info.push_str("此账号已标记降智。");
                }
                n.icon = "swap";
                n.button = if running {
                    "切换并重启"
                } else {
                    "确认切换"
                }
                .into();
            }
            "restart" => {
                n.title = title("重启实例");
                n.line = "重启会中断当前请求，请先保存工作。".into();
                n.info = if unit.restore_from.is_some() {
                    "这次重启将接回已选的旧项目和会话，保留当前账号和现在的目录。"
                } else {
                    "核验账号后原地重启，保留项目与会话。若退到托盘，将结束该实例的后台进程。"
                }
                .into();
                n.icon = "refresh";
                n.button = "确认重启".into();
            }
            "stop" => {
                n.title = title("退出实例");
                n.line = "退出将关闭当前实例的窗口，请先保存工作。".into();
                n.info =
                    "保留账号绑定。若退到托盘，将结束该实例的后台进程，当前请求可能中断。".into();
                n.icon = "stop";
                n.warning = true;
                n.button = "退出实例".into();
            }
            "release" => {
                n.title = title("解除账号绑定");
                n.line = format!("将解除实例 {:02} 与 {current} 的绑定。", unit.number);
                n.info = concat!(
                    "请先保存工作。将关闭此实例并解绑，保留账号、项目和会话。",
                    "若无法正常退出，将强制关闭，未保存的内容可能丢失。"
                )
                .into();
                n.icon = "unbound";
                n.button = "关闭并解绑".into();
                n.warning = true;
            }
            _ => bail!("不支持的实例操作"),
        }
        let mut form = Form::new(
            self.hwnd,
            &self.canvas,
            action,
            &n.title,
            &n.info,
            &n.button,
            &[],
        )?;
        let (w, h) = if detail { (608., 272.) } else { (594., 260.) };
        form.rect = crate::paint::Rect(
            (crate::paint::WIDTH - w) / 2.,
            (self.canvas.height - h) / 2.,
            w,
            h,
        );
        form.unit_confirmation = Some(n);
        self.popup = None;
        self.form = Some(form);
        Ok(())
    }
    pub(super) fn unit_panel(&mut self, key: &str, i: usize) -> Result<()> {
        let mut d = Inspector {
            page: Page::UnitEdit,
            ..Default::default()
        };
        if key == "createUnit" {
            d.ids = self
                .data
                .candidates(&self.data.global)
                .into_iter()
                .filter(|&k| {
                    let a = &self.data.accounts[k];
                    !self.tasks.busy(&a.id) && !self.reserved(&a.id)
                })
                .map(|k| {
                    let a = &self.data.accounts[k];
                    (a.id.clone(), a.workspace.clone())
                })
                .collect();
        } else {
            let u = self.data.units.get(i).context("实例已变化")?;
            let p = &u.profile;
            if key == "archiveUnit" {
                ensure!(p.last_pid.is_none(), "请先停止实例");
                let detail = self.page == workbench::DETAIL;
                let title = if detail {
                    format!("归档实例 · {}", p.name)
                } else {
                    "归档实例？".into()
                };
                let label = format!("将从「我的实例」移出 {} 并解除账号绑定。", p.name);
                self.prompt(
                    &title,
                    &label,
                    "保留本地目录和原会话。重新使用时需新建实例并找回旧数据。",
                    "folder",
                    "归档实例",
                    ("applyArchive", i),
                );
                self.inspector.notice.unit = detail;
                self.inspector.notice.warning = true;
                self.inspector.unit.id = Some(self.data.units[i].profile.id.clone());
                return Ok(());
            }
            d.page = match key {
                "editClient" => Page::UnitClient,
                "editFolder" => Page::UnitFolder,
                "showRate" => Page::UnitRate,
                _ => Page::UnitEdit,
            };
            d.unit = Draft {
                detail: self.page == workbench::DETAIL,
                id: Some(p.id.clone()),
                name: p.name.clone(),
                path: p.working_dir.clone().unwrap_or_default(),
                cli: p.launch_mode == InstanceLaunchMode::Cli,
                pin: self.ui.pins.contains(&p.id),
                route: u.launch_proxy(),
                original: u.launch_proxy(),
                ..Default::default()
            };
        }
        self.show_inspector(d);
        Ok(())
    }
    fn apply_unit(&mut self) -> Result<()> {
        let panel = &self.inspector;
        let d = &panel.unit;
        let creating = d.id.is_none();
        let (i, key) = if creating {
            (self.data.units.len(), "new")
        } else {
            (d.index(&self.data).context("实例已变化")?, "editUnit")
        };
        let (pin, run) = (d.pin, d.run);
        let account = if let Some(pos) = d.account {
            let k = panel.index(&self.data, pos).context("账号或工作区已变化")?;
            let a = &self.data.accounts[k];
            ensure!(
                creating
                    && self.data.candidate_ids(&self.data.global).any(|j| k == j)
                    && !self.tasks.busy(&a.id)
                    && !self.reserved(&a.id),
                "备用账号已变化，请重新选择"
            );
            Some(k)
        } else {
            None
        };
        ensure!(!run || account.is_some(), "请先选择可绑定的账号");
        if d.route != d.original {
            if !creating {
                let u = &self.data.units[i];
                ensure!(u.launch_proxy() == d.original, "实例网络已变化，请重新打开");
                ensure!(
                    !u.bound().is_some_and(|id| self.tasks.busy(id)),
                    "请等待关联账号的后台任务结束"
                );
            }
            self.data.route(d.route)?;
        }
        let values = vec![
            d.name.trim().to_owned(),
            d.path.trim().to_owned(),
            if d.cli { "CLI" } else { "App" }.into(),
        ];
        self.submit((key, i), values)?;
        let id = self.data.units[i].profile.id.clone();
        if pin {
            self.ui.pins.insert(id);
            self.ui.rail_start = 0;
        } else {
            self.ui.pins.remove(&id);
        }
        self.dismiss();
        if let Some(k) = account {
            self.begin(i, k, run)
                .context("实例已创建，绑定未完成，可在实例详情重新绑定")?;
            return self.show_progress(i);
        }
        self.toast(if creating {
            "已创建实例，绑定账号后即可启动"
        } else {
            "实例设置已保存"
        });
        Ok(())
    }
    pub(super) fn unit_input(&mut self, k: usize, v: Vec<String>) -> Result<()> {
        ensure!(self.popup == Some(Popup::Inspector), "请重新打开实例设置");
        let text = v.into_iter().next().context("字段不能为空")?;
        if k == 0 {
            self.inspector.unit.name = text;
        } else {
            self.inspector.unit.path = text;
        }
        Ok(())
    }
    pub(super) fn unit_control(&mut self, key: &str, k: usize) -> Result<()> {
        use Page::*;
        let d = &mut self.inspector;
        match (d.page, key) {
            (UnitEdit | UnitFolder, "unitField") => {
                let (label, old) = if k == 0 {
                    ("实例名称", &d.unit.name)
                } else {
                    ("项目目录", &d.unit.path)
                };
                self.form = Some(Form::new(
                    self.hwnd,
                    &self.canvas,
                    ("unitInput", k),
                    label,
                    if k == 0 {
                        "请输入 1 到 16 字的实例名称。"
                    } else {
                        "请填写现有目录的完整路径，留空使用独立工作区。"
                    },
                    "完成",
                    &[(label, old.clone())],
                )?);
            }
            (UnitEdit | UnitClient, "unitMode") => d.unit.cli = !d.unit.cli,
            (UnitEdit, "unitTools") => {
                let i = d.unit.index(&self.data).context("实例已变化")?;
                let profile = &self.data.units[i].profile;
                ensure!(
                    profile.name == d.unit.name
                        && profile.working_dir.as_deref().unwrap_or_default() == d.unit.path
                        && (profile.launch_mode == InstanceLaunchMode::Cli) == d.unit.cli
                        && self.ui.pins.contains(&profile.id) == d.unit.pin
                        && d.unit.original == d.unit.route,
                    "请先保存实例改动，再打开维护菜单"
                );
                self.dismiss();
                return self.handle(("unitTools", i));
            }
            (UnitEdit, "unitOption") => {
                if d.unit.id.is_some() {
                    d.unit.pin = !d.unit.pin
                } else {
                    d.unit.run = !d.unit.run
                }
            }
            (UnitEdit, "unitAccount") if d.unit.id.is_none() => {
                d.unit.choice = d.unit.account;
                d.open(UnitAccount);
            }
            (UnitEdit, "unitRoute") => {
                d.unit.choice = if let Some(id) = d.unit.route {
                    self.data
                        .proxies
                        .iter()
                        .position(|p| p.id == id)
                        .map(|j| j + 1)
                } else {
                    Some(0)
                };
                d.open(UnitNetwork);
            }
            (UnitAccount | UnitNetwork, "sheetPage") => d.start = k,
            (UnitAccount | UnitNetwork, "unitChoose") => d.unit.choice = Some(k),
            (UnitAccount, "unitNone") => {
                d.unit.account = None;
                d.unit.run = false;
                d.back();
            }
            (UnitAccount, "commitChoice") => {
                let j = d.unit.choice.context("请选择一个账号")?;
                d.index(&self.data, j).context("此账号已移除")?;
                d.unit.account = Some(j);
                d.back();
            }
            (UnitNetwork, "commitChoice") => {
                let j = d.unit.choice.context("请选择网络")?;
                d.unit.route = if j == 0 {
                    None
                } else {
                    Some(self.data.proxies.get(j - 1).context("请重新选择节点")?.id)
                };
                d.back();
            }
            (UnitClient | UnitFolder, "localInfo") => {
                let i = d.unit.index(&self.data).context("实例已变化")?;
                let action = if d.page == UnitClient {
                    "unitClient"
                } else {
                    "unitFolders"
                };
                self.dismiss();
                return self.workbench_action(action, i);
            }
            (UnitRate, "rateSettings") => {
                self.dismiss();
                return self.handle(("preferences", 1));
            }
            (UnitEdit | UnitClient | UnitFolder, "applyUnit") => return self.apply_unit(),
            _ => {}
        }
        Ok(())
    }
    pub(crate) fn unit_feedback(&mut self, i: usize, kind: &str) {
        let Some(u) = self.data.units.get(i) else {
            return;
        };
        let name = u.profile.name.clone();
        let client = if u.profile.launch_mode == InstanceLaunchMode::Cli {
            "CLI"
        } else {
            "Codex 桌面版"
        };
        let path = u
            .profile
            .working_dir
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_name())
            .and_then(|p| p.to_str())
            .unwrap_or("独立工作区");
        let mail = self
            .data
            .account(i)
            .map(|k| self.data.account_label(k))
            .unwrap_or_else(|| "未绑定账号".into());
        let (title, info) = match kind {
            "focus" => (
                "已定位窗口",
                format!("已将 {path} 的窗口带到前台，保留当前会话。"),
            ),
            "cli" => (
                "已启动 CLI",
                format!("已在 {path} 中打开终端。使用此实例的账号与网络。"),
            ),
            _ => {
                self.ui.completed.insert(
                    0,
                    workbench::Record {
                        stamp: now(),
                        title: "启动实例".into(),
                        who: name.clone(),
                        state: "已完成",
                        message: format!("已打开{client}"),
                    },
                );
                self.ui.completed.truncate(100);
                (
                    "已启动实例",
                    format!("已核对账号身份，在 {path} 中打开 {client}。"),
                )
            }
        };
        if self.form.is_some() || self.popup.is_some() {
            return;
        }
        if self.page == workbench::DETAIL && self.scope == Some(i) {
            self.prompt(
                &format!("{title} · {name}"),
                &mail,
                &info,
                if kind == "cli" { "terminal" } else { "focus" },
                "完成",
                ("back", 0),
            );
            self.inspector.notice.unit = true;
        } else if self.page == 0 && kind == "start" {
            self.prompt(
                "打开实例",
                "已核对账号身份并启动客户端。",
                &format!("{name} · {client}。启动结果可在任务记录中查看。"),
                "focus",
                "查看任务记录",
                ("nav", workbench::TASKS),
            );
        }
    }
}
