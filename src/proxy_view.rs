use super::*;
use crate::{
    app::ProxyPanel,
    proxy::{self, Target},
};
use std::collections::HashMap;

fn description(m: &Model, target: Target) -> (String, Option<uuid::Uuid>) {
    match target {
        Target::Account(k) => {
            let a = &m.accounts[k];
            let via = if a.proxy.is_some() {
                "账号专用".into()
            } else if let Some(unit) = m
                .owner(k)
                .map(|i| &m.units[i])
                .filter(|u| u.proxy.is_some())
            {
                format!("跟随实例 {:02}", unit.number)
            } else {
                "默认网络".into()
            };
            (via, m.account_proxy(k))
        }
        Target::Unit(i) => {
            let unit = &m.units[i];
            (
                if unit.pending_proxy.is_some() {
                    "运行中 · 待重启"
                } else if unit.profile.last_pid.is_some() {
                    "运行中"
                } else {
                    "已停止"
                }
                .into(),
                unit.launch_proxy(),
            )
        }
    }
}

pub(super) fn draw(c: &mut Canvas, m: &Model, top: f32, ui: &ProxyPanel, bounds: Rect) -> f32 {
    let Rect(l, _, width, _) = bounds;
    let end = l + width;
    let ready = proxy::installed();
    c.heading(Rect(l, top + 13., 310., 35.), "代理管理", 26, INK);
    if ui.tab != 0 {
        c.action(
            Rect(end - 249., top + 13., 114., 35.),
            "globe",
            "检测出口",
            ("proxyInspect", 0),
            false,
        );
    }
    c.action(
        Rect(end - 125., top + 13., 125., 35.),
        "upload",
        "导入 YAML",
        ("importNodes", 0),
        true,
    );
    c.fill(Rect(l, top + 114., width, 1.), LINE, 0.);
    let counts = [m.proxies.len(), m.accounts.len(), m.units.len()];
    let mut x = l;
    for (i, name) in [(2, "实例代理"), (1, "账号代理"), (0, "内核与节点")] {
        let w = if i == 0 { 72. } else { 58. };
        workspace::tab(
            c,
            Rect(x, top + 69., w, 46.),
            name,
            ui.tab == i,
            ("proxyTab", i),
        );
        x += w + 28.;
    }
    let search = Rect(end - 250., top + 74., 250., 35.);
    c.fill(search, PAPER, 8.);
    c.outline(search, LINE, 8.);
    c.hit(search, ("proxySearch", 0));
    c.glyph("search", search.0 + 10., search.1 + 10., 16., SUB);
    c.t(
        search.0 + 34.,
        search.1 + 4.,
        180.,
        if ui.filter.is_empty() {
            ["搜索节点", "搜索账号", "搜索实例"][ui.tab]
        } else {
            &ui.filter
        },
        13,
        SUB,
        false,
    );
    if !ui.filter.is_empty() {
        c.tile(
            Rect(end - 31., search.1 + 3., 28., 28.),
            "close",
            ("proxyResetSearch", 0),
            false,
        );
    }
    let y = top + 139.;
    c.panel(Rect(l, y, width, 86.));
    c.fill(Rect(l + 18., y + 20., 42., 42.), PALES[0], 11.);
    c.glyph("globe", l + 28., y + 30., 22., TONES[0]);
    c.t(l + 76., y + 14., 184., "Mihomo  1.19.33", 16, INK, true);
    let (label, fg, bg) = if ready {
        ("已找到内核", GREEN, PALES[0])
    } else {
        ("未安装", AMBER, PALES[2])
    };
    c.badge(Rect(l + 231., y + 16., 81., 23.), label, fg, bg);
    let description_text = format!(
        "{} 个节点  ·  Windows x64  ·  使用时校验内核和节点",
        m.proxies.len()
    );
    let info = if !ui.status.is_empty() {
        &ui.status
    } else if ready {
        &description_text
    } else {
        "先安装内核，再使用代理。也可以导入官方 Windows x64 v1 压缩包。"
    };
    c.t(
        l + 76.,
        y + 42.,
        width - 372.,
        info,
        13,
        if ui.busy() { BLUE } else { SUB },
        false,
    );
    if ui.tab != 0 {
        c.action(
            Rect(end - 145., y + 25., 126., 35.),
            "settings",
            "管理内核",
            ("proxyTab", 0),
            false,
        );
    } else if !ui.busy() {
        c.button(
            Rect(end - 275., y + 23., 126., 36.),
            "本地 ZIP 安装",
            ("proxyInstall", 0),
            0,
        );
        c.button(
            Rect(end - 139., y + 23., 120., 36.),
            if ready {
                "重新下载"
            } else {
                "下载并安装"
            },
            ("proxyDownload", 0),
            if ready { 0 } else { 1 },
        );
    }

    let y = top + 245.;
    if ui.tab != 1 {
        c.t(
            l,
            y,
            92.,
            ["代理节点", "账号分配", "实例分配"][ui.tab],
            16,
            INK,
            true,
        );
    }
    let (heads, note) = match ui.tab {
        1 => (["账号","绑定实例","生效节点"], "授权、刷新、验证、唤醒和测智优先使用账号代理，其次跟随绑定实例，最后使用默认网络。"),
        2 => (["实例","运行状态","当前网络"], "实例代理随实例保留。运行中可预设下次启动的节点，当前窗口继续使用原网络。"),
        _ => (["节点名称","分配与选路","最近检测结果"], "自动选路可避免 Clash TUN 重复代理。点击「检测出口」会通过该节点访问 api.ipify.org，不发送账号资料。"),
    };
    if ui.tab != 1 {
        c.t(l + 82., y + 1., width - 82., note, 12, SUB, false);
    }
    let y = y + if ui.tab == 1 { 4. } else { 48. };
    let x1 = l + 22.;
    let x2 = l + width * [0.34, 0.30, 0.24][ui.tab];
    let x3 = l + width * [0.53, 0.51, 0.40][ui.tab];
    let x4 = l + width * if ui.tab == 1 { 0.695 } else { 0.62 };
    let row = [78., 50., 78.][ui.tab];
    let mut usage = HashMap::new();
    if ui.tab == 0 {
        for id in m.accounts.iter().filter_map(|a| a.proxy) {
            usage.entry(id).or_insert((0, 0)).0 += 1;
        }
        for id in m
            .units
            .iter()
            .flat_map(|u| [u.proxy, u.pending_proxy.as_ref().and_then(|p| p.node)])
            .flatten()
        {
            usage.entry(id).or_insert((0, 0)).1 += 1;
        }
    }
    let matches = |k: usize| {
        if ui.filter.is_empty() {
            return true;
        }
        let text = match ui.tab {
            1 => m.account_label(k),
            2 => m.units[k].profile.name.clone(),
            _ => m.proxies[k].name.clone(),
        };
        codexdock_core::workbench::matches(0, false, false, &text, &ui.filter)
    };
    let ids = (0..counts[ui.tab])
        .filter(|k| matches(*k))
        .collect::<Vec<_>>();
    let h = if ids.is_empty() {
        225.
    } else {
        46. + ids.len() as f32 * row
    };
    c.panel(Rect(l, y, width, h));
    if ids.is_empty() {
        c.glyph("globe", l + width / 2. - 15., y + 38., 30., BLUE);
        let message = match ui.tab {
            _ if !ui.filter.is_empty() => "没有匹配的结果",
            1 => "请先在账号库中添加账号",
            2 => "请先在工作台新建实例",
            _ => "从 Mihomo / Clash 配置文件导入节点",
        };
        c.center(Rect(l, y + 80., width, 32.), message, 16, INK, true);
        let (title, action) = match ui.tab {
            _ if !ui.filter.is_empty() => ("清除筛选", ("proxyResetSearch", 0)),
            1 => ("前往账号库", ("nav", 1)),
            2 => ("前往工作台", ("nav", 0)),
            _ => ("选择 YAML", ("proxyFile", 0)),
        };
        c.button(
            Rect(l + width / 2. - 67., y + 133., 134., 36.),
            title,
            action,
            1,
        );
    } else {
        c.fill(Rect(l + 1., y + 1., width - 2., 41.), 0xf5f7fb, 11.);
        c.fill(Rect(l + 1., y + 23., width - 2., 18.), 0xf5f7fb, 0.);
        if ui.tab == 1 {
            c.t(x4, y + 8., 96., "来源", 12, SUB, true);
        }
        if ui.tab == 2 {
            c.t(x4, y + 8., 144., "下次启动", 12, SUB, true);
        }
        for (x, title) in [x1, x2, x3].into_iter().zip(heads) {
            c.t(x, y + 8., 165., title, 12, SUB, true);
        }
        c.t(end - 132., y + 8., 112., "操作", 12, SUB, true);
        for (index, k) in ids.iter().copied().enumerate() {
            let yy = y + 42. + index as f32 * row;
            if yy > c.height || yy + row < crate::frame::HEIGHT {
                continue;
            }
            c.fill(Rect(l + 16., yy, width - 32., 1.), LINE, 0.);
            let label_y = yy + (row - 27.) / 2.;
            let text_width = x2 - x1 - 18.;
            if ui.tab == 0 {
                let node = &m.proxies[k];
                c.badge(
                    Rect(x1, yy + 28., 76., 23.),
                    &node.kind.to_uppercase(),
                    BLUE,
                    LIGHT,
                );
                c.t(
                    x1 + 87.,
                    label_y,
                    text_width - 87.,
                    &node.name,
                    14,
                    INK,
                    true,
                );
                let (a, u) = usage.get(&node.id).copied().unwrap_or_default();
                c.t(
                    x2,
                    yy + 13.,
                    x3 - x2 - 10.,
                    &format!("{a} 个账号  ·  {u} 个实例"),
                    13,
                    SUB,
                    false,
                );
                let path = Rect(x2 - 3., yy + 39., 90., 25.);
                if c.over(path) {
                    c.fill(path, LIGHT, 5.);
                }
                c.hit(path, ("proxyPath", k));
                c.t(
                    x2,
                    yy + 38.,
                    82.,
                    if node.follow_system {
                        "跟随系统 ›"
                    } else {
                        "自动选路 ›"
                    },
                    12,
                    BLUE,
                    true,
                );
                let reading = ui.reading(Some(node.id), true);
                let result = reading.as_str();
                c.t(
                    x3,
                    label_y,
                    end - x3 - 211.,
                    result,
                    13,
                    match result {
                        "未检测" | "正在检测…" => SUB,
                        "检测失败" => RED,
                        _ => GREEN,
                    },
                    false,
                );
                c.button(
                    Rect(end - 193., yy + 22., 103., 33.),
                    "检测出口",
                    ("proxyTest", k),
                    0,
                );
                c.button(
                    Rect(end - 81., yy + 22., 62., 33.),
                    "删除",
                    ("proxyDelete", k),
                    4,
                );
            } else {
                let (target, key) = if ui.tab == 1 {
                    c.t(x1, label_y, text_width, &m.account_label(k), 14, INK, false);
                    (Target::Account(k), "accountProxy")
                } else {
                    let u = &m.units[k];
                    workspace::number(c, Rect(x1, yy + 24., 30., 30.), u.number);
                    c.t(
                        x1 + 36.,
                        label_y,
                        text_width - 36.,
                        &u.profile.name,
                        14,
                        INK,
                        true,
                    );
                    (Target::Unit(k), "proxy")
                };
                let (via, id) = description(m, target);
                if ui.tab == 2 {
                    let unit = &m.units[k];
                    let running = unit.profile.last_pid.is_some();
                    let color = if running { GREEN } else { SUB };
                    c.dot(x2 + 3., yy + row / 2., 3., color);
                    c.t(x2 + 12., label_y, x3 - x2 - 14., &via, 12, color, true);
                    let current = if running {
                        unit.proxy.map_or("默认网络", |v| m.proxy_name(v))
                    } else {
                        "—"
                    };
                    c.t(x3, label_y, x4 - x3 - 14., current, 14, INK, false);
                    let pending = unit.pending_proxy.is_some();
                    let next = if running && !pending {
                        "保持当前网络"
                    } else {
                        id.map_or("默认网络", |v| m.proxy_name(v))
                    };
                    c.t(
                        x4,
                        label_y,
                        end - x4 - 145.,
                        next,
                        13,
                        if pending { BLUE } else { SUB },
                        pending,
                    );
                } else {
                    let owner = m.owner(k);
                    let name = owner.map_or("未绑定", |i| m.units[i].profile.name.as_str());
                    c.t(x2, label_y, x3 - x2 - 10., name, 13, INK, false);
                    let (source, ink, bg) = if m.accounts[k].proxy.is_some() {
                        ("账号专用", GREEN, PALES[0])
                    } else if id.is_some() {
                        ("跟随实例", BLUE, LIGHT)
                    } else {
                        ("系统默认", SUB, 0xf3f6fa)
                    };
                    c.badge(Rect(x4, yy + 14., 73., 22.), source, ink, bg);
                    c.t(
                        x3,
                        label_y,
                        x4 - x3 - 12.,
                        id.map_or("默认网络", |v| m.proxy_name(v)),
                        14,
                        if id.is_some() { BLUE } else { SUB },
                        true,
                    );
                }
                if ui.tab == 1 {
                    c.button(
                        Rect(end - 144., yy + 8., 100., 34.),
                        "设置代理",
                        (key, k),
                        4,
                    );
                } else {
                    c.action(
                        Rect(end - 133., yy + (row - 35.) / 2., 112., 35.),
                        "globe",
                        "设置代理",
                        (key, k),
                        false,
                    );
                }
            }
        }
    }
    if !ids.is_empty() && ui.tab != 1 {
        let yy = y + h + 21.;
        c.fill(Rect(l, yy, width, 46.), 0xf3f6fa, 10.);
        c.glyph("alert", l + 16., yy + 15., 16., SUB);
        c.t(
            l + 41.,
            yy + 10.,
            width - 203.,
            if ui.tab == 2 {
                "运行中的实例将在下次启动时使用新节点，当前连接保持不变。"
            } else {
                "指定节点连接失败会提示错误，不会静默切换到默认网络。"
            },
            13,
            SUB,
            false,
        );
        if ui.tab == 2 {
            c.button(
                Rect(end - 116., yy + 6., 102., 34.),
                "查看节点",
                ("proxyTab", 0),
                4,
            );
        }
        yy + 54.
    } else {
        y + h + 12.
    }
}

pub(super) fn picker(
    c: &mut Canvas,
    m: &Model,
    target: Target,
    from_network: bool,
    ui: &ProxyPanel,
    picked: Option<usize>,
    offset: &mut f32,
) -> f32 {
    let unit = match target {
        Target::Unit(i) => Some(&m.units[i]),
        Target::Account(_) => None,
    };
    let running = unit.is_some_and(|u| u.profile.last_pid.is_some());
    let pending = unit.is_some_and(|u| u.pending_proxy.is_some());
    let catalog = from_network && unit.is_some();
    let h = (c.height - 28.).min(if catalog {
        590.
    } else if unit.is_some() {
        574.
    } else {
        484.
    });
    let title = unit.map_or_else(
        || "设置账号代理".to_string(),
        |u| {
            if catalog {
                "设置实例代理".into()
            } else {
                format!("设置实例代理 · {}", u.profile.name)
            }
        },
    );
    let r = inspector::head(c, 600., h, &title);
    let (l, y) = (r.0 + 28., r.1);
    let bottom = y + h;
    let top = if let Some(u) = unit {
        workspace::number(c, Rect(l, y + 94., 29., 29.), u.number);
        c.t(
            l + 41.,
            y + 94.,
            if catalog { 90. } else { 355. },
            &u.profile.name,
            15,
            INK,
            true,
        );
        c.badge(
            Rect(l + if catalog { 135. } else { 480. }, y + 97., 62., 23.),
            if running { "运行中" } else { "已停止" },
            if running { GREEN } else { SUB },
            if running { 0xe5f6ef } else { BG },
        );
        c.t(l, y + 145., 110., "当前网络", 14, SUB, false);
        c.t(
            l + 111.,
            y + 145.,
            427.,
            u.proxy.map_or("默认网络", |id| m.proxy_name(id)),
            14,
            INK,
            true,
        );
        if catalog {
            workspace::search_box(
                c,
                Rect(l, y + 192., 544., 35.),
                &ui.node_filter,
                "搜索节点名称",
                ("proxyFind", 0),
                ("proxyShowAll", 0),
            );
            y + 244.
        } else {
            c.fill(Rect(l, y + 187., 544., 1.), LINE, 0.);
            c.t(
                l,
                y + 207.,
                237.,
                if running {
                    "下次启动时使用"
                } else {
                    "选择实例网络"
                },
                15,
                INK,
                true,
            );
            y + 248.
        }
    } else {
        if let Target::Account(k) = target {
            let (via, id) = description(m, target);
            c.t(l, y + 88., 316., &m.account_label(k), 15, INK, true);
            c.right(
                l + 315.,
                y + 88.,
                228.,
                &id.map_or(via.clone(), |i| format!("{via} · {}", m.proxy_name(i))),
                13,
                SUB,
                false,
            );
            c.fill(Rect(l, y + 128., 544., 1.), LINE, 0.);
        }
        y + 146.
    };
    let tools = if unit.is_some() && !catalog {
        y + 202.
    } else {
        y + 20.
    };
    if !catalog {
        if ui.node_filter.is_empty() {
            c.tile(
                Rect(l + 404., tools, 32., 32.),
                "search",
                ("proxyFind", 0),
                false,
            );
        } else {
            c.button(
                Rect(l + 305., tools, 128., 32.),
                "清除筛选",
                ("proxyShowAll", 0),
                0,
            );
        }
    }
    c.tile(
        Rect(l + 448., tools, 32., 32.),
        "folder",
        ("proxyFile", 0),
        false,
    );
    let rows = std::iter::once(None)
        .chain(
            m.proxies
                .iter()
                .enumerate()
                .filter(|(_, node)| {
                    ui.node_filter.is_empty() || node.name.to_lowercase().contains(&ui.node_filter)
                })
                .map(|(k, _)| Some(k)),
        )
        .collect::<Vec<_>>();
    let viewport = (bottom - top - 135.).max(48.);
    let step = if catalog { 50. } else { 47. };
    let limit = (rows.len() as f32 * step - viewport).max(0.);
    *offset = offset.clamp(0., limit);

    c.clip(Rect(l - 1., top, 546., viewport));
    for (idx, &k) in rows.iter().enumerate() {
        let yy = top + idx as f32 * step - *offset;
        let a = yy.max(top);
        let b = (yy + step).min(top + viewport);
        if a >= b {
            continue;
        }
        let row = Rect(l, yy + 1., 544., 44.);
        let on = picked == k;
        if catalog && idx > 0 {
            c.fill(Rect(l, yy - 1., 544., 1.), LINE, 0.);
        }
        if on && !catalog || c.over(row) {
            c.fill(row, if on { LIGHT } else { BG }, 8.);
            if on {
                c.outline(row, 0xb5c8ff, 8.);
            }
        }
        choice_dot(c, l + 20., yy + 23., on);
        c.t(
            l + 39.,
            yy + 10.,
            356.,
            k.map_or(
                if unit.is_some() {
                    "默认网络"
                } else {
                    "跟随实例 · 默认网络"
                },
                |j| m.proxies[j].name.as_str(),
            ),
            14,
            INK,
            on,
        );
        c.right(
            l + 406.,
            yy + 10.,
            120.,
            &k.map_or_else(|| "自动选路".into(), |j| m.proxies[j].kind.to_uppercase()),
            13,
            SUB,
            false,
        );
        c.hit(
            Rect(l, a, 544., b - a),
            k.map_or(("proxyDefault", 0), |j| ("proxyPick", j)),
        );
    }
    c.pop();
    if limit > 0. {
        let h = (viewport * viewport / (limit + viewport)).max(20.);
        c.fill(
            Rect(l + 549., top + *offset / limit * (viewport - h), 4., h),
            LINE,
            2.,
        );
    }
    let note = match unit {
        Some(u) if pending => format!(
            "已预设 {}，当前连接保持不变。",
            u.launch_proxy().map_or("默认网络", |id| m.proxy_name(id))
        ),
        Some(u) if running => format!("只更改「{}」的网络。当前连接保持不变。", u.profile.name),
        Some(_) => "指定节点不可用时不会自动直连。只适用于遵循代理设置的程序。".into(),
        None => "只影响账号授权、验证与刷新等请求。指定节点不可用时不会自动直连。".into(),
    };
    c.fill(Rect(l, bottom - 131., 544., 46.), BG, 8.);
    c.glyph("info", l + 13., bottom - 116., 16., SUB);
    c.t(l + 40., bottom - 121., 495., &note, 13, SUB, false);
    if pending {
        c.button(
            Rect(l, bottom - 52., 104., 36.),
            "撤销预设",
            ("proxyRevert", 0),
            0,
        );
    }
    if unit.is_none() && picked.is_some() {
        c.button(
            Rect(l, bottom - 52., 143., 36.),
            "恢复跟随实例",
            ("proxyClear", 0),
            4,
        );
    }
    inspector::footer(
        c,
        r,
        "取消",
        if running {
            "下次启动使用"
        } else {
            "保存设置"
        },
        if picked.is_some() {
            ("proxySave", 0)
        } else {
            ("proxyClear", 0)
        },
        false,
    );
    limit
}
