use super::*;
use crate::app::inspector::{Inspector, Page};
use inspector::{field, footer, head, hint, pager};

pub(super) fn draw(c: &mut Canvas, m: &Model, d: &Inspector) {
    use Page::*;
    let u = &d.unit;
    let current = u.index(m);
    let new = u.id.is_none();
    let name = if u.name.is_empty() {
        "新实例"
    } else {
        &u.name
    };
    let account = if new {
        u.account.and_then(|n| d.index(m, n))
    } else {
        current.and_then(|i| m.account(i))
    };
    let mail = account.map_or_else(
        || {
            if new {
                "暂不绑定".into()
            } else {
                "未绑定账号".into()
            }
        },
        |k| m.account_label(k),
    );
    let client = if u.cli {
        "Codex CLI"
    } else {
        "Codex 桌面版"
    };
    let folder = if u.path.is_empty() {
        "独立工作区"
    } else {
        std::path::Path::new(&u.path)
            .file_name()
            .and_then(|p| p.to_str())
            .unwrap_or(&u.path)
    };
    match d.page {
        UnitEdit => {
            let r = if new {
                head(c, 600., 590., "新建实例")
            } else if !u.detail {
                head(c, 600., 590., "编辑实例")
            } else {
                head(c, 620., 598., &format!("编辑实例 · {name}"))
            };
            let x = r.0 + 28.;
            let y = r.1;
            let proxy = u.route.map_or("默认网络", |id| m.proxy_name(id));
            for (i, (label, text, icon, key)) in [
                ("实例名称", u.name.as_str(), "pen", ("unitField", 0)),
                (
                    if new { "启动方式" } else { "客户端" },
                    client,
                    "down",
                    ("unitMode", 0),
                ),
                ("工作目录", folder, "folder", ("unitField", 1)),
                (
                    "绑定账号",
                    &mail,
                    if new { "down" } else { "lock" },
                    if new { ("unitAccount", 0) } else { ("none", 0) },
                ),
                ("实例代理", proxy, "down", ("unitRoute", 0)),
            ]
            .into_iter()
            .enumerate()
            {
                field(
                    c,
                    Rect(x, y + 96. + i as f32 * 59., r.2 - 56., 38.),
                    label,
                    text,
                    icon,
                    key,
                );
            }
            if !new {
                c.button(
                    Rect(x + r.2 - 170., y + 390., 113., 36.),
                    "实例维护",
                    ("unitTools", 0),
                    4,
                );
            }
            check(
                c,
                x,
                y + 399.,
                if new { u.run } else { u.pin },
                ("unitOption", 0),
            );
            c.t(
                x + 28.,
                y + 394.,
                460.,
                if new {
                    if u.cli {
                        "创建后启动 CLI"
                    } else {
                        "创建后启动桌面版"
                    }
                } else {
                    "在侧栏置顶该实例（本次运行）"
                },
                14,
                INK,
                false,
            );
            c.hit(Rect(x + 25., y + 392., 300., 34.), ("unitOption", 0));
            hint(
                c,
                Rect(x, y + r.3 - 141., r.2 - 56., 46.),
                if new {
                    "项目和会话保存在独立的实例目录。绑定前会重新核对身份。"
                } else {
                    "切换账号请使用实例详情页。代理设置在下次启动时生效。"
                },
            );
            footer(
                c,
                r,
                "取消",
                if new {
                    if u.run {
                        "创建并启动"
                    } else {
                        "创建实例"
                    }
                } else {
                    "保存设置"
                },
                ("applyUnit", 0),
                false,
            );
        }
        UnitAccount | UnitNetwork => {
            let users = d.page == UnitAccount;
            let r = head(
                c,
                600.,
                472.,
                &format!(
                    "{} · {name}",
                    if users {
                        "选择绑定账号"
                    } else {
                        "选择代理"
                    }
                ),
            );
            let (x, y) = (r.0 + 28., r.1);
            let len = if users {
                d.ids.len()
            } else {
                m.proxies.len() + 1
            };
            c.t(
                x,
                y + 92.,
                355.,
                if users {
                    "只列出符合当前规则的备用账号。"
                } else {
                    "所选网络用于此实例的桌面版与 CLI。"
                },
                14,
                SUB,
                false,
            );
            pager(c, x + 365., y + 89., d.start, len, 4);
            if len == 0 {
                c.center(
                    Rect(x, y + 145., 544., 225.),
                    "暂无可绑定的备用账号，可先创建实例",
                    14,
                    SUB,
                    false,
                );
            }
            for (n, j) in (d.start..len).take(4).enumerate() {
                let top = y + 135. + n as f32 * 60.;
                let on = u.choice == Some(j);
                let row = Rect(x, top, 544., 51.);
                let (text, info) = if users {
                    let Some(k) = d.index(m, j) else { continue };
                    (
                        m.account_label(k),
                        format!("5 小时剩余 {}", quota(Some(&m.accounts[k]), false).0),
                    )
                } else if j == 0 {
                    ("默认网络".into(), "系统网络".into())
                } else {
                    let p = &m.proxies[j - 1];
                    (p.name.clone(), p.kind.to_uppercase())
                };
                c.fill(row, if on || c.over(row) { LIGHT } else { PAPER }, 8.);
                c.outline(row, if on { BLUE } else { LINE }, 8.);
                choice_dot(c, x + 19., top + 25., on);
                c.t(x + 40., top + 12., 333., &text, 14, INK, on);
                c.right(x + 375., top + 12., 153., &info, 13, SUB, false);
                c.hit(row, ("unitChoose", j));
            }
            if users && u.account.is_some() {
                c.button(Rect(x, y + 420., 98., 36.), "暂不绑定", ("unitNone", 0), 4);
            }
            footer(c, r, "取消", "完成", ("commitChoice", 0), false);
        }
        UnitClient | UnitFolder => {
            let mode = d.page == UnitClient;
            let r = head(
                c,
                610.,
                422.,
                &format!("{} · {name}", if mode { "客户端" } else { "工作目录" }),
            );
            let (x, y) = (r.0 + 28., r.1);
            if let Some(i) = current {
                workspace::number(c, Rect(x, y + 86., 29., 29.), m.units[i].number);
            }
            c.t(x + 41., y + 88., 180., name, 15, INK, true);
            c.right(x + 225., y + 88., 329., &mail, 14, SUB, false);
            c.fill(Rect(x, y + 133., 554., 1.), LINE, 0.);
            c.t(
                x,
                y + 155.,
                468.,
                if mode {
                    "启动方式"
                } else {
                    "启动时打开的目录"
                },
                14,
                INK,
                true,
            );
            let row = Rect(x, y + 195., 554., 42.);
            c.outline(row, if c.over(row) { BLUE } else { 0xcbd9ff }, 8.);
            c.t(
                x + 12.,
                y + 203.,
                495.,
                if mode { client } else { folder },
                14,
                INK,
                false,
            );
            c.glyph(
                if mode { "down" } else { "folder" },
                x + 521.,
                y + 208.,
                16.,
                SUB,
            );
            c.hit(
                row,
                if mode {
                    ("unitMode", 0)
                } else {
                    ("unitField", 1)
                },
            );
            hint(
                c,
                Rect(x, y + 269., 554., 47.),
                if mode {
                    "启动 CLI 会沿用实例目录与账号。请先停止实例再更改启动方式。"
                } else {
                    "仅更改启动目录。已有项目文件和本地会话仍留在原处。"
                },
            );
            c.button(Rect(x, y + 370., 96., 36.), "本机信息", ("localInfo", 0), 4);
            footer(c, r, "取消", "保存设置", ("applyUnit", 0), false);
        }
        UnitRate => {
            let r = head(c, 586., 308., &format!("额度刷新 · {name}"));
            let (x, y) = (r.0 + 28., r.1);
            let running = current.is_some_and(|i| m.units[i].profile.last_pid.is_some());
            c.glyph("user", x, y + 99., 21., BLUE);
            c.t(x + 40., y + 96., 487., &mail, 15, INK, true);
            let label = if account.is_none() {
                "绑定账号后可刷新额度。".into()
            } else {
                format!(
                    "此实例{}，绑定账号{}额度。",
                    if running { "运行中" } else { "已停止" },
                    workspace::rate(if running {
                        m.running_interval()
                    } else {
                        m.refresh
                    })
                )
            };
            c.t(x, y + 141., 530., &label, 14, INK, false);
            c.t(
                x,
                y + 183.,
                530.,
                "手动刷新只更新当前绑定账号。",
                13,
                SUB,
                false,
            );
            c.button(
                Rect(x, y + 256., 114., 36.),
                "刷新设置",
                ("rateSettings", 0),
                4,
            );
            footer(c, r, "", "完成", ("back", 0), false);
        }
        _ => {}
    }
}
