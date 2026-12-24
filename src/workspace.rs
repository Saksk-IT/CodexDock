use super::*;
use crate::app::workbench::{Workbench, DETAIL, SESSIONS, SETTINGS, TASKS};
use crate::desktop::{State, Versions};
use chrono::NaiveDate;
use codexdock_core::workbench::{matches, FILTERS, TOUR};
use std::collections::HashMap;
type Operations = HashMap<String, Operation>;
const TAB: u32 = 0x2853d8;

fn tier(a: Option<&Account>) -> (String, bool) {
    let Some(a) = a else {
        return ("空闲".into(), false);
    };
    if !a.active() {
        return (a.access.text().into(), true);
    }
    if a.low_quality() {
        return ("降智".into(), true);
    }
    let plan = if a.contact.plan.is_empty() {
        "已验证"
    } else {
        &a.contact.plan
    };
    let Ok(until) = NaiveDate::parse_from_str(&a.contact.until, "%Y-%m-%d") else {
        return (plan.into(), false);
    };
    let days = (until - Local::now().date_naive()).num_days();
    (
        if days < 0 {
            format!("{plan} · 到期")
        } else {
            format!("{plan} · {days}天")
        },
        days <= 3,
    )
}

pub(super) fn desktop_updates(c: &mut Canvas, m: &Model, versions: &Versions) {
    let (x, y) = box_head(c, 562., 404., "ChatGPT 版本与更新");
    let l = x + 26.;
    let state = versions.state(m);
    for (offset, label, value) in [
        (81., "本机商店版", versions.installed_label()),
        (118., "官方发布版本", versions.latest_label()),
    ] {
        c.t(l, y + offset, 128., label, 14, SUB, false);
        c.right(l + 130., y + offset, 380., &value, 14, INK, true);
    }
    let (status, message, ink) = match state {
        State::Checking => (
            "正在检查更新",
            "正在查询 OpenAI 的商店版本。可以关闭此窗口，检查会在后台继续。",
            TAB,
        ),
        State::Staged => (
            "新版已下载，尚未对当前用户生效",
            "保存工作，退出全部 ChatGPT 和 Skydive 后重开。若版本不变，请检查商店。",
            TAB,
        ),
        State::Available => (
            "有可用更新",
            "多个实例共用商店版。请先保存工作，再到 Microsoft Store 更新 ChatGPT。",
            TAB,
        ),
        State::Restart => (
            "部分实例仍在使用旧版本",
            "请保存工作，退出仍在运行的旧版窗口，再从实例卡片启动。",
            0xa65312,
        ),
        State::Current => (
            "未发现更新",
            "各实例共用商店版。卡片上的版本来自正在运行的桌面进程。",
            GREEN,
        ),
        State::Unknown => (
            "商店版更新",
            "点击「检查更新」查询 OpenAI 发布的商店版本，也可直接打开商店查看。",
            SUB,
        ),
    };
    c.fill(Rect(l, y + 159., 510., 98.), BG, 9.);
    c.dot(l + 18., y + 183., 3.5, ink);
    c.t(l + 30., y + 170., 458., status, 14, ink, true);
    c.wrap(Rect(l + 15., y + 202., 480., 47.), message, 13, SUB);
    let auto = ("desktopAuto", 0);
    check(c, l + 1., y + 278., m.check_desktop_updates(), auto);
    c.hit(Rect(l + 24., y + 270., 445., 31.), auto);
    c.t(
        l + 27.,
        y + 273.,
        477.,
        "启动时和每小时检查 ChatGPT 更新，仅提醒",
        13,
        INK,
        true,
    );
    let (tip, color) = if versions.skydive_hint(m) {
        (
            "若 Skydive 加载任务时反复提示 Retry，请更新 ChatGPT 后完整退出再重开。",
            0xa65312,
        )
    } else {
        (
            "只查询公开版本清单。安装由 Microsoft Store 处理，CodexDock 不会关闭实例。",
            SUB,
        )
    };
    c.t(l, y + 302., 515., tip, 12, color, false);
    let refresh = Rect(x + 242., y + 346., 128., 36.);
    if versions.checking() {
        c.center(refresh, "检查中…", 13, SUB, false);
    } else {
        c.action(refresh, "refresh", "检查更新", ("checkDesktop", 0), false);
    }
    let available = state == State::Available;
    c.action(
        Rect(x + 380., y + 346., 156., 36.),
        "outside",
        if available {
            "前往商店更新"
        } else {
            "打开微软商店"
        },
        ("desktopStore", 0),
        available,
    );
}

pub(super) fn rail(ui: &Workbench) -> f32 {
    if ui.collapsed {
        80.
    } else {
        212.
    }
}

pub(super) fn body(c: &Canvas, ui: &Workbench, y: f32) -> Rect {
    let start = rail(ui) - c.left + 32.;
    Rect(
        start,
        y,
        WIDTH + c.left - start - 32.,
        c.height - y - crate::frame::FOOT,
    )
}

pub(super) fn number(c: &Canvas, r: Rect, n: i32) {
    let j = tone(n);
    c.fill(r, PALES[j], 6.);
    c.center(
        r,
        &format!("{n:02}"),
        if r.2 > 26. { 13 } else { 11 },
        TONES[j],
        true,
    );
}

pub(super) fn search_box(
    c: &mut Canvas,
    r: Rect,
    query: &str,
    hint: &str,
    open: Action,
    clear: Action,
) {
    let Rect(x, y, w, _) = r;
    c.fill(r, PAPER, 8.);
    c.outline(r, if c.over(r) { BLUE } else { LINE }, 8.);
    c.hit(r, open);
    c.glyph("search", x + 10., y + 10., 16., SUB);
    c.t(
        x + 34.,
        y + 4.,
        w - 68.,
        if query.is_empty() { hint } else { query },
        13,
        if query.is_empty() { SUB } else { INK },
        false,
    );
    if !query.is_empty() {
        c.tile(Rect(x + w - 31., y + 3., 28., 28.), "close", clear, false);
    }
}

pub(super) fn tab(c: &mut Canvas, r: Rect, name: &str, selected: bool, action: Action) {
    c.hit(r, action);
    c.center(
        r,
        name,
        14,
        if selected || c.over(r) { BLUE } else { SUB },
        selected,
    );
    if selected {
        c.fill(Rect(r.0, r.1 + r.3 - 2., r.2, 2.5), BLUE, 1.25);
    }
}

pub(super) fn chrome(
    c: &mut Canvas,
    m: &Model,
    page: usize,
    scope: Option<usize>,
    ui: &Workbench,
    tasks: &Tasks,
) {
    let left = -c.left;
    let width = rail(ui);
    let end = left + width;
    let folded = ui.collapsed;
    let mid = left + if folded { 40. } else { 35. };
    let h = c.height;
    let foot = h - crate::frame::FOOT;
    c.fill(Rect(left, 0., width, h), 0xf3f6fa, 0.);
    c.fill(Rect(end - 1., 0., 1., h), LINE, 0.);
    let toggle = Rect(if folded { end + 14. } else { end - 47. }, 5., 32., 32.);
    c.hit(toggle, ("rail", 0));
    if c.over(toggle) {
        c.fill(toggle, LINE, 6.);
    }
    c.glyph(
        if folded { "panelOut" } else { "panelIn" },
        toggle.0 + 6.5,
        11.5,
        19.,
        SUB,
    );
    c.logo(Rect(mid - 15., 54., 30., 30.));
    if !folded {
        c.t(left + 60., 56., 145., "CodexDock", 19, INK, true);
        c.t(left + 24., 104., 120., "工作台", 12, SUB, true);
    } else {
        c.fill(Rect(mid - 18., 114., 36., 1.), LINE, 0.)
    }
    let mut tip = None;
    let row = |cy: f32| {
        if folded {
            Rect(mid - 18., cy - 18., 36., 36.)
        } else {
            Rect(left + 12., cy - 18., width - 24., 36.)
        }
    };
    let active = if matches!(page, 3 | 4) { TASKS } else { page };
    let jobs: usize = if ui.tour.is_some_and(|step| step >= 2) {
        2
    } else {
        tasks.counts().map(|(_, q, r)| q + r).sum()
    };
    for (i, key, glyph, title) in [
        (0, 0, "grid", "实例总览"),
        (1, 1, "users", "账号库"),
        (2, TASKS, "history", "任务记录"),
        (3, SESSIONS, "msg", "会话总览"),
        (4, 2, "redo", "会话恢复"),
        (5, 5, "chart", "用量统计"),
        (6, 6, "globe", "代理管理"),
        (7, SETTINGS, "settings", "设置"),
    ] {
        let cy = if i == 7 {
            h - 91.
        } else {
            151. + i as f32 * 40.
        };
        let r = row(cy);
        c.hit(r, ("nav", key));
        if active == key || c.over(r) {
            c.fill(r, if active == key { LIGHT } else { LINE }, 8.);
        }
        let ink = if key == active { BLUE } else { 0x35435d };
        c.glyph(
            glyph,
            mid - 9.,
            cy - 9.,
            18.,
            if active == key { BLUE } else { SUB },
        );
        if folded && c.over(r) {
            tip = Some((cy, title))
        }
        if !folded {
            c.t(left + 56., cy - 13., 125., title, 14, ink, active == key);
        }
        if key == TASKS && jobs > 0 {
            let r = if folded {
                Rect(mid + 6., cy - 18., 19., 16.)
            } else {
                Rect(end - 51., cy - 10., 26., 20.)
            };
            c.badge(r, &jobs.to_string(), BLUE, 0xccdaff);
        }
        if key == SETTINGS && !folded {
            c.right(end - 82., cy - 13., 56., "Ctrl ,", 12, SUB, false);
        }
    }
    c.fill(Rect(left + 20., 429., width - 40., 1.), LINE, 0.);
    if !folded {
        c.t(left + 24., 444., 112., "我的实例", 12, SUB, true);
    }
    let plus = Rect(if folded { mid - 15. } else { end - 49. }, 442., 30., 30.);
    c.tile(plus, "plus", ("createUnit", 0), false);
    if c.over(plus) {
        tip = Some((457., "新建实例"));
    }
    let max = ((h - 587.) / 38.).floor().max(1.) as usize;
    let first = ui.rail_start.min(m.units.len().saturating_sub(max));
    if m.units.is_empty() {
        if !folded {
            c.button(row(493.), "＋ 新建实例", ("createUnit", 0), 4);
        }
    } else {
        let mut units = m.units.iter().enumerate().collect::<Vec<_>>();
        if !ui.pins.is_empty() {
            units.sort_by_key(|(_, u)| !ui.pins.contains(&u.profile.id));
        }
        for (j, (i, u)) in units.into_iter().skip(first).take(max).enumerate() {
            let cy = 493. + j as f32 * 38.;
            let rect = row(cy);
            let current = page == DETAIL && scope == Some(i);
            c.hit(rect, ("detail", i));
            if c.over(rect) || current {
                c.fill(rect, if current { LIGHT } else { LINE }, 8.);
            }
            number(c, Rect(mid - 11., cy - 11., 22., 22.), u.number);
            if !folded {
                c.t(
                    left + 56.,
                    cy - 13.,
                    111.,
                    &u.profile.name,
                    14,
                    if current { BLUE } else { 0x35435d },
                    current,
                );
            }
            c.dot(
                if folded { mid + 13. } else { end - 34. },
                if folded { cy - 11. } else { cy },
                3.5,
                if u.profile.last_pid.is_some() {
                    0x089e82
                } else {
                    0xc1cee1
                },
            );
            if c.over(rect) {
                tip = Some((cy, u.profile.name.as_str()))
            }
        }
        if m.units.len() > max {
            let y = h - 141.;
            if first > 0 {
                c.button(
                    Rect(left + 6., y, width / 2. - 8., 24.),
                    "‹",
                    ("railStart", first - 1),
                    3,
                );
            }
            if first + max < m.units.len() {
                c.button(
                    Rect(left + width / 2. + 2., y, width / 2. - 8., 24.),
                    "›",
                    ("railStart", first + 1),
                    3,
                );
            }
        }
    }
    c.fill(Rect(left + 20., h - 61., width - 40., 1.), LINE, 0.);
    c.glyph("guard", mid - 9., h - 40., 18., GREEN);
    if !folded {
        c.t(
            left + 50.,
            h - 44.,
            96.,
            if crate::UI_REVIEW {
                "隔离预览"
            } else {
                "本机存储"
            },
            12,
            SUB,
            true,
        );
        c.right(
            end - 94.,
            h - 44.,
            68.,
            concat!("v", env!("CARGO_PKG_VERSION")),
            12,
            SUB,
            false,
        );
    }
    let r = body(c, ui, foot);
    c.fill(Rect(end, foot, r.2 + 64., 56.), BG, 0.);
    c.hit(Rect(end, foot, r.2 + 64., 56.), ("none", 0));
    if page == 1 && jobs == 0 {
        return;
    }
    if page == SETTINGS && jobs == 0 {
        c.glyph("alert", r.0, foot + 16., 15., SUB);
        c.t(
            r.0 + 24.,
            foot + 11.,
            r.2 - 190.,
            "更改仅适用于这台电脑。",
            12,
            SUB,
            false,
        );
        c.action(
            Rect(r.0 + r.2 - 128., foot + 5., 128., 35.),
            "history",
            "新手教程",
            ("tour", 0),
            false,
        );
    } else if page == TASKS && jobs == 0 && ui.tour.is_none() {
        c.glyph("lock", r.0, foot + 16., 15., SUB);
        c.t(
            r.0 + 25.,
            foot + 11.,
            200.,
            "任务历史仅保存在本机",
            13,
            SUB,
            false,
        );
        c.button(
            Rect(r.0 + 183., foot + 7., 94., 34.),
            "记录设置",
            ("recordSettings", 0),
            4,
        );
        c.button(
            Rect(r.0 + r.2 - 129., foot + 7., 129., 34.),
            "查看会话  ›",
            ("nav", SESSIONS),
            4,
        );
    } else if matches!(page, 5 | 6) && jobs == 0 {
        let (text, link, next) = if page == 5 {
            ("用量来自账号记录。未返回的数据不计入合计。", "账号库  ›", 1)
        } else {
            (
                "账号任务优先使用专用节点，其次跟随绑定实例，最后使用默认网络。",
                "查看任务记录  ›",
                TASKS,
            )
        };
        c.t(r.0, foot + 11., r.2 - 157., text, 12, SUB, false);
        c.button(
            Rect(r.0 + r.2 - 129., foot + 7., 129., 34.),
            link,
            ("nav", next),
            4,
        );
    } else if page == SESSIONS && jobs == 0 {
        let count = ui.marked.len();
        c.t(
            r.0,
            foot + 11.,
            110.,
            &format!("已选 {count} 条"),
            13,
            BLUE,
            true,
        );
        let caption = if ui.loading {
            "正在读取本机会话…".to_owned()
        } else if ui.unreadable > 0 {
            format!(
                "{} 个实例未能读取。请核对登录、客户端和会话索引。",
                ui.unreadable
            )
        } else if ui.session_hidden {
            "已隐藏标题和项目。显示后可选择会话。".to_owned()
        } else {
            "在原项目中恢复会话，保留原有上下文。每个项目可选一条。".to_owned()
        };
        c.t(r.0 + 100., foot + 11., r.2 - 274., &caption, 13, SUB, false);
        c.button(
            Rect(r.0 + r.2 - 138., foot + 7., 138., 34.),
            "打开会话恢复  ›",
            ("nav", 2),
            4,
        );
    } else if page == DETAIL && ui.tab == 3 && jobs == 0 {
        c.glyph("info", r.0, foot + 15., 16., SUB);
        let note = "设置只影响此实例，账号专用代理保持不变。检测出口会访问 api.ipify.org，不发送账号资料。";
        c.t(r.0 + 23., foot + 10., r.2 - 26., note, 12, SUB, false);
    } else {
        let stamp = if page == DETAIL {
            scope
                .and_then(|i| m.account(i))
                .map(|k| m.accounts[k].updated)
        } else {
            m.accounts.iter().map(|a| a.updated).max()
        };
        c.glyph("clock", r.0, foot + 15., 15., SUB);
        let when = stamp
            .filter(|t| *t > 0)
            .and_then(|t| Local.timestamp_opt(t, 0).single())
            .map_or("尚未刷新".into(), |t| {
                format!("上次刷新  {}", t.format("%H:%M:%S"))
            });
        c.t(r.0 + 23., foot + 10., 222., &when, 12, SUB, false);
        if jobs > 0 && ui.tour.is_none() {
            // Keep each live queue and the independent browser sign-in window reachable
            // even while a different page is open. Seven kinds fit at minimum width.
            let count = tasks.counts().count();
            let cell = ((r.2 - 562.) / count.max(1) as f32).min(98.);
            for (j, (kind, running, queued)) in tasks.counts().enumerate() {
                let action = if kind == Kind::Login {
                    ("showAuth", 0)
                } else {
                    ("tasks", kind as usize)
                };
                let rect = Rect(r.0 + 159. + j as f32 * cell, foot + 6., cell - 4., 33.);
                c.hit(rect, action);
                c.fill(rect, if c.over(rect) { LINE } else { LIGHT }, 7.);
                c.center(
                    rect,
                    &format!("{} {}", kind.title(), running + queued),
                    12,
                    BLUE,
                    true,
                );
            }
        }
        if page == SETTINGS {
            c.action(
                Rect(r.0 + r.2 - 128., foot + 5., 128., 35.),
                "history",
                "新手教程",
                ("tour", 0),
                false,
            );
        } else {
            let label = if page == DETAIL {
                format!(
                    "当前账号{}",
                    rate(
                        if scope.is_some_and(|i| m.units[i].profile.last_pid.is_some()) {
                            m.running_interval()
                        } else {
                            m.refresh
                        }
                    )
                )
            } else {
                format!(
                    "运行中{}   ·   其他账号{}",
                    rate(m.running_interval()),
                    rate(m.refresh)
                )
            };
            c.right(r.0 + r.2 - 402., foot + 10., 376., &label, 12, SUB, false);
            if let Some(i) = scope.filter(|_| page == DETAIL) {
                c.hit(
                    Rect(r.0 + r.2 - 265., foot + 4., 228., 37.),
                    ("showRate", i),
                );
            }
            c.tile(
                Rect(r.0 + r.2 - 21., foot + 8., 28., 30.),
                "settings",
                ("preferences", 1),
                false,
            );
        }
    }
    if let Some((cy, name)) = tip.filter(|_| folded) {
        let r = Rect(
            end + 4.,
            cy - 16.,
            (name.chars().count() as f32 * 14. + 26.).min(261.),
            32.,
        );
        c.fill(r, INK, 7.);
        c.center(r, name, 13, PAPER, true);
    }
}

fn balances(a: Option<&Account>) -> [(String, String, Option<i32>); 3] {
    let window = |weekly| {
        let (label, stamp, value) = quota(a, weekly);
        let mut time = if value == Some(100) && stamp.is_none() {
            "可用".into()
        } else {
            countdown(stamp)
        };
        if time.ends_with('后') {
            time.push_str("重置")
        }
        (label, time, value)
    };
    let trial = a.filter(|a| a.active()).and_then(|a| a.skydive.as_ref());
    let sky = trial
        .map(|t| {
            let hints = skydive::hints(t.remaining, t.exhausted, t.will_reset);
            let label = if hints.percent.is_empty() {
                format!("{:.0}%", t.remaining)
            } else {
                hints.percent.to_owned()
            };
            let estimate = if hints.estimate.is_empty() {
                format!("约 {} 分钟", t.minutes)
            } else {
                hints.estimate.to_owned()
            };
            (label, estimate, Some(t.remaining as i32))
        })
        .unwrap_or_else(|| ("—".into(), String::new(), None));
    [window(false), window(true), sky]
}
const METRICS: [&str; 3] = ["5 小时剩余", "本周剩余", "Skydive"];
fn meter(c: &Canvas, r: Rect, n: Option<i32>, tone: u32) {
    c.fill(r, 0xe3e9f2, 3.);
    if let Some(value) = n {
        c.fill(
            Rect(r.0, r.1, r.2 * value.clamp(0, 100) as f32 / 100., r.3),
            if value <= 10 { 0xe58c3a } else { tone },
            3.,
        );
    }
}
pub(super) fn observations(a: &Account) -> codexdock_core::workbench::Week {
    let today = Local::now().date_naive();
    let mut days = [None; 7];
    for (date, amount) in a.daily.iter().rev() {
        if let Some(index) = codexdock_core::workbench::week_slot(today, date) {
            days[index] = Some(*amount);
        }
    }
    days
}
fn week(a: &Account) -> [u64; 7] {
    observations(a).map(Option::unwrap_or_default)
}
const LIST_COLUMNS: [f32; 6] = [0., 0.262, 0.424, 0.582, 0.728, 0.854];
fn unit_card(c: &mut Canvas, m: &Model, i: usize, r: Rect, op: Option<&Operation>, list: bool) {
    let Rect(x, y, w, h) = r;
    let u = &m.units[i];
    let j = tone(u.number);
    let a = m.account(i).map(|k| &m.accounts[k]);
    let running = u.profile.last_pid.is_some();
    let shade = [0x0d9d83, 0x745dcf, 0xc87a39][j];
    let mail = a.map_or("未绑定账号", |a| a.contact.email.as_str());
    let status = if running {
        if u.background {
            "后台运行"
        } else {
            "运行中"
        }
    } else {
        "已停止"
    };
    if !list {
        c.fade_round(Rect(x, y + 2., w, h), 0x22385a, 12., 0.04);
        c.fill(r, PAPER, 12.);
    }
    c.hit(r, ("detail", i));
    if list {
        let mid = y + h / 2.;
        let start = x + 20.;
        number(c, Rect(start, mid - 17., 34., 34.), u.number);
        c.t(start + 47., mid - 27., 90., &u.profile.name, 15, INK, true);
        let status_tone = if running { GREEN } else { SUB };
        c.dot(start + 146., mid - 14., 3.5, status_tone);
        c.t(start + 157., mid - 27., 78., status, 12, status_tone, false);
        c.t(start + 47., mid + 1., w * 0.262 - 60., mail, 13, SUB, false);
        for (n, (label, hint, value)) in balances(a).iter().enumerate() {
            let dx = start + w * LIST_COLUMNS[n + 1];
            let caption = if n == 2 {
                hint.clone()
            } else {
                let amount = a.filter(|a| a.active()).and_then(|a| a.remaining(n == 1));
                codexdock_core::workbench::account_card_hint(
                    amount.map(|v| v.0),
                    amount.and_then(|v| v.1),
                    now(),
                    false,
                )
            };
            c.t(dx, mid - 30., 47., label, 15, INK, true);
            meter(c, Rect(dx + 48., mid - 20., 70., 6.), *value, shade);
            c.t(dx, mid + 1., 135., &caption, 12, SUB, false);
        }
        let usage = start + w * LIST_COLUMNS[4];
        c.t(
            usage,
            mid - 30.,
            86.,
            &tokens(a.and_then(|a| a.total(1))),
            15,
            INK,
            true,
        );
        if let Some(account) = a {
            let days = observations(account);
            let max = days.iter().flatten().copied().max().unwrap_or(1).max(1) as f32;
            for (slot, pair) in days.windows(2).enumerate() {
                if let [Some(first), Some(last)] = pair {
                    let px = usage + 12. * slot as f32;
                    let py = mid + 21. - 18. * *last as f32 / max;
                    c.line(
                        px,
                        mid + 21. - 18. * *first as f32 / max,
                        px + 12.,
                        py,
                        shade,
                        1.5,
                    );
                    if slot == 5 {
                        c.dot(px + 12., py, 2.5, shade);
                    }
                }
            }
        }
        let bx = start + w * LIST_COLUMNS[5] - 11.;
        let r = Rect(bx, mid - 17.5, 92., 35.);
        if let Some(op) = op {
            c.button(
                r,
                op.status(),
                ("progress", i),
                if op.failure().is_some() { 2 } else { 3 },
            );
        } else if running {
            c.button(r, "定位窗口", ("focus", i), 0);
        } else {
            c.button(r, "启动实例", ("run", i), 0);
        }
        c.tile(
            Rect(x + w - 54., mid - 17.5, 34., 35.),
            "more",
            ("options", i),
            false,
        );
        return;
    }
    c.scenery(Rect(x, y, w, 91.), j);
    mark(c, x + 18., y + 25., u.number, 40.);
    c.t(
        x + 70.,
        y + 20.,
        w - 86.,
        &u.profile.name,
        17,
        0x192337 | FIXED,
        true,
    );
    c.dot(x + 74., y + 59., 3.5, if running { GREEN } else { SUB });
    c.t(x + 84., y + 46., 165., status, 12, 0x35435d | FIXED, true);
    c.glyph("user", x + 20., y + 111., 16., SUB);
    c.t(x + 45., y + 106., w - 121., mail, 13, INK, false);
    let (tag, warn) = tier(a);
    c.badge(
        Rect(x + w - 61., y + 108., 41., 22.),
        &tag,
        if warn { AMBER } else { BLUE },
        LIGHT,
    );
    c.fill(Rect(x + 20., y + 143., w - 40., 1.), LINE, 0.);
    for (n, (label, when, value)) in balances(a).iter().enumerate() {
        let yy = y + 157. + n as f32 * 63.;
        c.t(x + 20., yy, 82., METRICS[n], 13, INK, false);
        c.t(x + 103., yy, w - 188., when, 12, SUB, false);
        c.right(
            x + w - 91.,
            yy,
            71.,
            label,
            18,
            if value.is_some_and(|v| v <= 10) {
                AMBER
            } else {
                INK
            },
            true,
        );
        meter(c, Rect(x + 20., yy + 29., w - 40., 6.), *value, shade);
    }
    c.fill(Rect(x + 20., y + 336., w - 40., 1.), LINE, 0.);
    c.t(x + 20., y + 348., 62., "今日用量", 12, SUB, false);
    c.t(
        x + 80.,
        y + 348.,
        88.,
        &tokens(a.and_then(|a| a.total(1))),
        14,
        INK,
        true,
    );
    if let Some(a) = a.filter(|a| !a.daily.is_empty()) {
        let daily = week(a);
        let max = daily.iter().max().copied().unwrap_or(1).max(1) as f32;
        let point = |n: usize| {
            (
                x + w - 116. + 92. * n as f32 / 6.,
                y + 371. - 22. * daily[n] as f32 / max,
            )
        };
        for n in 1..daily.len() {
            let (a, b) = point(n - 1);
            let (p, q) = point(n);
            c.line(a, b, p, q, shade, 1.5);
            if n == daily.len() - 1 {
                c.dot(p, q, 2.6, shade);
            }
        }
    }
    c.outline(r, if c.over(r) { 0xb5c8ed } else { LINE }, 12.);
    let bx = x + 18.;
    let bw = (w - 86.) / 2.;
    let by = y + h - 53.;
    if let Some(op) = op {
        c.button(
            Rect(bx, by, bw * 2. + 10., 35.),
            op.status(),
            ("progress", i),
            if op.failure().is_some() { 2 } else { 3 },
        );
    } else {
        let r = Rect(bx, by, bw, 35.);
        c.hit(r, (if running { "focus" } else { "run" }, i));
        c.fill(r, if c.over(r) { 0xd4e1ff } else { LIGHT }, 8.);
        c.glyph(
            if running { "focus" } else { "play" },
            bx + bw / 2. - 37.,
            by + 10.,
            15.,
            BLUE,
        );
        c.center(
            Rect(bx + 18., by, bw - 18., 35.),
            if running {
                "定位窗口"
            } else {
                "启动实例"
            },
            13,
            BLUE,
            true,
        );
        c.action(
            Rect(bx + bw + 9., by, bw, 35.),
            "swap",
            if a.is_some() {
                "切换账号"
            } else {
                "选择账号"
            },
            ("pick", i),
            false,
        );
    }
    c.tile(
        Rect(bx + bw * 2. + 14., by, 34., 35.),
        "more",
        ("options", i),
        false,
    );
}

fn first_account_y(top: f32, height: f32) -> f32 {
    top + (height - 800.) * 0.5 + 371.
}

pub fn draw(c: &mut Canvas, m: &Model, top: f32, ops: &Operations, ui: &Workbench) -> f32 {
    let Rect(x, _, w, _) = body(c, ui, top);
    let right = x + w;
    let title = Rect(x, top + 13., w, 35.);
    c.heading(title, "实例总览", 26, INK);
    if ui.tour.is_none() || !m.units.is_empty() {
        c.action(
            Rect(right - 242., top + 13., 116., 35.),
            "refresh",
            "刷新额度",
            ("refresh", 0),
            false,
        );
        c.action(
            Rect(right - 116., top + 13., 116., 35.),
            "plus",
            "新建实例",
            ("createUnit", 0),
            true,
        );
    }
    if m.units.is_empty() {
        let h = (c.height - 223.).max(440.);
        let cy = first_account_y(top, c.height);
        let cx = x + w / 2.;
        c.panel(Rect(x, top + 86., w, h));
        c.logo(Rect(cx - 30., cy - 196., 60., 60.));
        c.center(
            Rect(x, cy - 107., w, 34.),
            "创建第一个工作实例",
            24,
            INK,
            true,
        );
        c.center(
            Rect(x, cy - 58., w, 26.),
            "先添加并授权账号，再为项目新建实例。每个实例单独保留登录状态和会话。",
            14,
            SUB,
            false,
        );
        c.action(
            Rect(cx - 139., cy, 135., 40.),
            "upload",
            "导入账号",
            ("importSheet", 0),
            false,
        );
        c.action(
            Rect(cx + 8., cy, 135., 40.),
            "plus",
            "添加账号",
            ("addSheet", 0),
            true,
        );
        c.fill(Rect(cx - 240., cy + 115., 480., 1.), LINE, 0.);
        for (i, name) in ["授权账号", "绑定实例", "启动项目"].into_iter().enumerate() {
            let dx = cx - 200. + i as f32 * 160.;
            c.dot(dx, cy + 167., 12., LIGHT);
            c.center(
                Rect(dx - 12., cy + 155., 24., 24.),
                &(i + 1).to_string(),
                12,
                BLUE,
                true,
            );
            c.t(dx + 22., cy + 154., 82., name, 14, SUB, false);
            if i < 2 {
                c.glyph("right", dx + 107., cy + 159., 16., SUB);
            }
        }
        return top + 86. + h;
    }
    let mut counts = [0; 4];
    let mut visible = vec![];
    let mut warning = None;
    for (i, u) in m.units.iter().enumerate() {
        let account = m.account(i).map(|k| &m.accounts[k]);
        let low = account.is_some_and(|a| {
            a.active()
                && a.limits().low(
                    codexdock_core::quota::Thresholds {
                        short: 10.,
                        week: 10.,
                    },
                    None,
                )
        });
        let running = u.profile.last_pid.is_some();
        for (j, count) in counts.iter_mut().enumerate() {
            *count += usize::from(matches(j, running, low, "", ""));
        }
        let fields = format!(
            "{}\n{}",
            u.profile.name,
            account.map_or("", |a| &a.contact.email)
        );
        if matches(ui.filter, running, low, &fields, &ui.search) {
            visible.push(i);
            if low && warning.is_none() {
                warning = Some(i);
            }
        }
    }
    c.fill(Rect(x, top + 114., w, 1.), LINE, 0.);
    for (j, label) in FILTERS.iter().enumerate() {
        tab(
            c,
            Rect(
                x + [0., 70., 154., 238.][j],
                top + 69.,
                [64., 80., 80., 80.][j],
                46.,
            ),
            &format!("{label}  {}", counts[j]),
            ui.filter == j,
            ("overviewFilter", j),
        );
    }
    search_box(
        c,
        Rect(right - 324., top + 74., 238., 35.),
        &ui.search,
        "搜索实例或账号",
        ("searchUnits", 0),
        ("clearSearch", 0),
    );
    c.fill(Rect(right - 74., top + 74., 74., 35.), LINE, 8.);
    for j in 0..2 {
        c.tile(
            Rect(right - 71. + 34. * j as f32, top + 77., 34., 29.),
            if j == 0 { "grid" } else { "list" },
            ("overviewList", j),
            ui.list == (j == 1),
        );
    }
    let mut y = top + 139.;
    let list = ui.list && ui.tour.is_none();
    let width = if list { w } else { (w - 32.) / 3. };
    let height = if list { 123. } else { 436. };
    let n = if list { 1 } else { 3 };
    if visible.is_empty() {
        c.center(Rect(x, y, w, 175.), "没有匹配的实例", 15, SUB, false);
    }
    if list && !visible.is_empty() {
        let table = Rect(x, y + 2., w, 42. + height * visible.len() as f32);
        c.panel(table);
        c.fill(Rect(x + 1., y + 3., w - 2., 40.), 0xf5f7fb, 11.);
        for (offset, label) in LIST_COLUMNS.into_iter().zip([
            "实例与账号",
            "5 小时剩余",
            "本周剩余",
            "Skydive",
            "今日用量",
            "操作",
        ]) {
            c.t(x + 20. + offset * w, y + 9., 108., label, 12, SUB, false);
        }
        y += 44.;
    }
    for (k, row) in visible.chunks(n).enumerate() {
        if list {
            let inset = if k == 0 { 0. } else { 20. };
            c.fill(Rect(x + inset, y, w - inset * 2., 1.), LINE, 0.);
        }
        for (col, &i) in row.iter().enumerate() {
            let r = Rect(x + col as f32 * (width + 16.), y, width, height);
            if y + height > crate::frame::HEIGHT && y < c.height {
                unit_card(c, m, i, r, ops.get(&m.units[i].profile.id), list);
            }
        }
        y += height + if list { 0. } else { 16. };
    }
    if list {
        y += 40.;
    }
    if let Some(i) = warning {
        y += 8.;
        let u = &m.units[i];
        c.panel(Rect(x, y, w, 76.));
        c.fill(Rect(x + 18., y + 18., 40., 40.), 0xfff1dd, 12.);
        c.glyph("bell", x + 29., y + 29., 18., AMBER);
        if let Some(k) = m.account(i) {
            let a = &m.accounts[k];
            let weekly = quota(Some(a), false).2.is_none_or(|v| v > 10);
            let (value, time, _) = quota(Some(a), weekly);
            c.t(
                x + 72.,
                y + 13.,
                w - 379.,
                &format!(
                    "{}的{}额度仅剩 {value}",
                    u.profile.name,
                    if weekly { "本周" } else { " 5 小时" }
                ),
                15,
                INK,
                true,
            );
            c.t(
                x + 72.,
                y + 38.,
                w - 379.,
                &format!("{}  可手动切换到备用账号。", countdown(time)),
                13,
                SUB,
                false,
            );
        }
        c.button(
            Rect(right - 248., y + 21., 103., 35.),
            "恢复规则",
            ("rule", i),
            4,
        );
        c.action(
            Rect(right - 133., y + 21., 113., 35.),
            "swap",
            "切换账号",
            ("pick", i),
            false,
        );
        y += 76.;
    }
    y + 14.
}

fn title(c: &Canvas, x: f32, y: f32, w: f32, label: &str) {
    c.heading(Rect(x, y + 10., w, 40.), label, 26, INK);
}
pub(super) fn detail(
    c: &mut Canvas,
    m: &Model,
    top: f32,
    i: usize,
    ui: &Workbench,
    (ops, tasks, network): (&Operations, &Tasks, &crate::app::ProxyPanel),
) -> f32 {
    let Some(unit) = m.units.get(i) else {
        return top;
    };
    let Rect(x, _, w, _) = body(c, ui, top);
    let right = x + w;
    let a = m.account(i).map(|k| &m.accounts[k]);
    let op = ops.get(&unit.profile.id);
    let running = unit.profile.last_pid.is_some();
    title(c, x, top, w - 498., &unit.profile.name);
    let label = if running {
        if unit.background {
            "后台运行"
        } else {
            "运行中"
        }
    } else {
        "已停止"
    };
    let dx = (unit
        .profile
        .name
        .chars()
        .map(|ch| if ch.is_ascii() { 15. } else { 26. })
        .sum::<f32>()
        + 16.)
        .min(w - 500.);
    c.t(x + dx, top + 21., 80., label, 13, SUB, false);
    c.action(
        Rect(right - 408., top + 13., 104., 35.),
        "terminal",
        "启动 CLI",
        ("unitCli", i),
        false,
    );
    c.action(
        Rect(right - 294., top + 13., 118., 35.),
        "swap",
        if a.is_some() {
            "切换账号"
        } else {
            "选择账号"
        },
        ("pick", i),
        false,
    );
    let primary = Rect(right - 166., top + 13., 116., 35.);
    if let Some(op) = op {
        c.button(
            primary,
            op.status(),
            ("progress", i),
            if op.failure().is_some() { 2 } else { 3 },
        );
    } else {
        c.action(
            primary,
            if running { "focus" } else { "play" },
            if running {
                "定位窗口"
            } else {
                "启动实例"
            },
            (if running { "focus" } else { "run" }, i),
            true,
        );
    }
    c.action(
        Rect(right - 39., top + 13., 39., 35.),
        "more",
        "",
        ("unitMenu", i),
        false,
    );
    c.fill(Rect(x, top + 114., w, 1.), LINE, 0.);
    for (j, name) in ["账号与额度", "最近会话", "会话恢复", "网络代理"]
        .iter()
        .enumerate()
    {
        tab(
            c,
            Rect(
                x + [0., 98., 182., 266.][j],
                top + 69.,
                if j == 0 { 70. } else { 56. },
                46.,
            ),
            name,
            ui.tab == j,
            ("detailTab", j),
        );
    }
    let y = top + 136.;
    match ui.tab {
        1 => return sessions(c, m, ui, y, Some(i)),
        2 => return automation::local_progress(c, m, Rect(x, y, w, 0.), i, ops, tasks, ui),
        3 => return proxy(c, m, ui, y, i, network),
        _ => {}
    }
    c.panel(Rect(x, y, w, 277.));
    c.glyph("user", x + 25., y + 26., 21., BLUE);
    c.t(
        x + 58.,
        y + 23.,
        264.,
        a.map_or("未绑定账号", |a| a.contact.email.as_str()),
        16,
        INK,
        true,
    );
    if let Some(k) = m.account(i) {
        let a = &m.accounts[k];
        let (label, warn) = tier(Some(a));
        c.badge(
            Rect(x + 326., y + 25., 88., 22.),
            &label,
            if warn { AMBER } else { BLUE },
            LIGHT,
        );
        let status = if tasks.busy(&a.id) {
            "正在刷新"
        } else if !a.issue.is_empty() {
            "刷新异常"
        } else if a.active() {
            "✓ 已验证"
        } else {
            a.access.text()
        };
        c.t(
            x + 428.,
            y + 23.,
            156.,
            status,
            13,
            if a.active() { GREEN } else { SUB },
            true,
        );
        c.hit(Rect(x + 20., y + 12., 570., 48.), ("more", k));
        c.action(
            Rect(right - 255., y + 19., 108., 35.),
            "pen",
            "账号资料",
            ("profileSheet", k),
            false,
        );
        c.action(
            Rect(right - 137., y + 19., 114., 35.),
            "refresh",
            "刷新额度",
            ("refreshUnit", i),
            false,
        );
    } else {
        c.action(
            Rect(right - 137., y + 19., 114., 35.),
            "user",
            "绑定账号",
            ("pick", i),
            false,
        );
    }
    c.fill(Rect(x + 24., y + 72., w - 48., 1.), LINE, 0.);
    let col = (w - 24.) / 3.;
    for (j, (value, when, remaining)) in balances(a).iter().enumerate() {
        let l = x + 26. + col * j as f32;
        if j != 0 {
            c.fill(Rect(l - 16., y + 97., 1., 150.), LINE, 0.);
        }
        c.t(
            l,
            y + 90.,
            col - 36.,
            if j == 2 { "Skydive 剩余" } else { METRICS[j] },
            14,
            SUB,
            true,
        );
        c.heading(Rect(l, y + 122., 135., 42.), value, 28, INK);
        if j == 2 {
            c.t(l + 104., y + 137., col - 140., when, 13, SUB, false);
        }
        meter(
            c,
            Rect(l, y + 179., col - 34., 7.),
            *remaining,
            [TONES[0], TONES[1], BLUE][j],
        );
        let time = match j {
            0 | 1 => quota(a, j == 1).1,
            _ => a.and_then(|a| a.skydive.as_ref()).and_then(|s| s.reset_at),
        };
        let reset = countdown(time);
        c.t(
            l,
            y + 201.,
            col - 28.,
            if reset.is_empty() { "—" } else { &reset },
            13,
            SUB,
            false,
        );
        let caption = if j == 2 {
            "试用余额单独计算".to_owned()
        } else {
            date(time)
        };
        c.t(l, y + 229., col - 28., &caption, 12, SUB, false);
    }
    let y = y + 297.;
    let cw = (w - 20.) * 0.63;
    c.panel(Rect(x, y, cw, 246.));
    c.t(x + 22., y + 20., 244., "近 7 天用量", 16, INK, true);
    if let Some((k, a)) = m.account(i).zip(a) {
        c.button(
            Rect(x + cw - 117., y + 16., 104., 34.),
            "用量统计  ›",
            ("usageDetail", k),
            4,
        );
        if a.total(7).is_some() {
            let days = week(a);
            let max = days
                .iter()
                .max()
                .copied()
                .unwrap_or(0)
                .div_ceil(2000)
                .max(1)
                .saturating_mul(2000);
            for j in 0..3 {
                let cy = y + 82. + j as f32 * 54.;
                c.t(
                    x + 23.,
                    cy - 13.,
                    48.,
                    &tokens(Some(max / 2 * (2 - j))),
                    12,
                    SUB,
                    false,
                );
                c.fill(Rect(x + 74., cy, cw - 104., 1.), LINE, 0.);
            }
            for (j, n) in days.iter().enumerate() {
                use chrono::Datelike;
                let weekday = (Local::now().weekday().num_days_from_monday() as usize + 1 + j) % 7;
                let px = x + 74. + (j as f32 + 0.5) * (cw - 104.) / 7.;
                let h = 108. * *n as f32 / max as f32;
                c.fill(
                    Rect(px - 14., y + 190. - h, 28., h),
                    if j == 6 { BLUE } else { 0xcbd9ff },
                    5.,
                );
                c.center(
                    Rect(px - 28., y + 201., 56., 24.),
                    if j == 6 {
                        "今天"
                    } else {
                        ["周一", "周二", "周三", "周四", "周五", "周六", "周日"][weekday]
                    },
                    12,
                    SUB,
                    false,
                );
            }
        } else {
            c.center(
                Rect(x, y + 75., cw, 125.),
                "暂未返回用量数据",
                14,
                SUB,
                false,
            );
        }
    } else {
        c.center(
            Rect(x, y + 75., cw, 125.),
            "绑定账号后可查看用量",
            14,
            SUB,
            false,
        );
    }
    let l = x + cw + 20.;
    c.panel(Rect(l, y, right - l, 246.));
    c.t(l + 22., y + 20., 130., "实例信息", 16, INK, true);
    c.button(
        Rect(right - 98., y + 16., 80., 34.),
        "编辑",
        ("unitSheet", i),
        4,
    );
    let rule = m.rule(i);
    let mode = if rule.auto_resume {
        if rule.multi {
            "多会话"
        } else {
            "单会话"
        }
    } else if rule.quota_alert {
        "仅提醒"
    } else {
        "关闭"
    };
    let client = if unit.profile.launch_mode == InstanceLaunchMode::Cli {
        "Codex CLI"
    } else {
        "Codex 桌面版"
    };
    let folder = unit
        .profile
        .working_dir
        .as_ref()
        .and_then(|p| std::path::Path::new(p).file_name()?.to_str())
        .unwrap_or("独立工作区");
    let proxy = unit
        .launch_proxy()
        .map_or("默认网络", |id| m.proxy_name(id));
    for (j, (name, label, key)) in [
        ("客户端", client, "editClient"),
        ("工作目录", folder, "editFolder"),
        ("代理", proxy, "detailProxy"),
        ("自动恢复", mode, "rule"),
    ]
    .iter()
    .enumerate()
    {
        let row = Rect(l + 20., y + 57. + j as f32 * 43., right - l - 40., 43.);
        c.hit(row, (key, i));
        if c.over(row) {
            c.fill(row, LIGHT, 6.);
        }
        if j > 0 {
            c.fill(Rect(row.0, row.1, row.2, 1.), LINE, 0.);
        }
        c.t(row.0 + 2., row.1 + 8., 100., name, 13, SUB, false);
        c.right(row.0 + 103., row.1 + 8., row.2 - 124., label, 13, INK, true);
        c.glyph("right", right - 35., row.1 + 14., 14., SUB);
    }
    y + 261.
}

fn proxy(
    c: &mut Canvas,
    m: &Model,
    ui: &Workbench,
    y: f32,
    i: usize,
    panel: &crate::app::ProxyPanel,
) -> f32 {
    let Rect(x, _, w, _) = body(c, ui, y);
    let unit = &m.units[i];
    let running = unit.profile.last_pid.is_some();
    let split = w * 0.364;
    c.panel(Rect(x, y, w, 142.));
    c.fill(Rect(x + 22., y + 22., 42., 42.), PALES[0], 12.);
    c.glyph("globe", x + 31., y + 31., 24., TONES[0]);
    c.fill(Rect(x + split, y + 26., 1., 90.), LINE, 0.);
    for (j, (heading, node)) in [
        (
            if running {
                "当前网络"
            } else {
                "已选网络"
            },
            unit.proxy,
        ),
        ("下次启动", unit.launch_proxy()),
    ]
    .into_iter()
    .enumerate()
    {
        let (l, width) = if j == 0 {
            (x + 80., split - 98.)
        } else {
            (x + split + 31., w - split - 222.)
        };
        c.t(l, y + 16., width, heading, 12, SUB, false);
        c.t(
            l,
            y + 47.,
            width,
            node.map_or("默认网络", |id| m.proxy_name(id)),
            20,
            INK,
            true,
        );
    }
    c.t(
        x + 22.,
        y + 96.,
        split - 40.,
        if running {
            "桌面版和 CLI 使用同一网络"
        } else {
            "实例已停止，当前没有连接"
        },
        13,
        SUB,
        false,
    );
    c.t(
        x + split + 31.,
        y + 96.,
        w - split - 222.,
        if running {
            "当前连接保持不变"
        } else {
            "启动时使用所选网络"
        },
        13,
        SUB,
        false,
    );
    c.action(
        Rect(x + w - 172., y + 27., 148., 35.),
        "settings",
        "设置代理",
        ("proxy", i),
        false,
    );
    let test = Rect(x + w - 162., y + 73., 128., 34.);
    if !panel.busy() {
        c.button(test, "    检测出口", ("currentProbe", i), 4);
        c.glyph("globe", test.0 + 26., test.1 + 9., 16., BLUE);
    } else {
        c.center(test, "任务进行中", 13, SUB, false);
    }
    c.t(x, y + 174., 80., "可用网络", 16, INK, true);
    c.t(
        x + 76.,
        y + 175.,
        w - 84.,
        &format!("默认网络和 {} 个代理节点", m.proxies.len()),
        12,
        SUB,
        false,
    );
    let mut ry = y + 220.;
    let h = 44. + (m.proxies.len() + 1) as f32 * 61.;
    c.panel(Rect(x, ry, w, h));
    c.fill(Rect(x + 1., ry + 1., w - 2., 42.), 0xf6f8fb, 11.);
    let col = [22., w * 0.283, w * 0.468, w * 0.649, w - 124.];
    for (dx, name) in col
        .into_iter()
        .zip(["网络名称", "协议", "最近检测", "使用情况", "操作"])
    {
        c.t(x + dx, ry + 9., 105., name, 12, SUB, false);
    }
    ry += 44.;
    for (j, node) in std::iter::once(None)
        .chain(m.proxies.iter().map(Some))
        .enumerate()
    {
        let id = node.map(|p| p.id);
        let pad = if j == 0 { 1. } else { 20. };
        c.fill(Rect(x + pad, ry, w - 2. * pad, 1.), LINE, 0.);
        c.glyph(
            if j == 0 { "wifi" } else { "globe" },
            x + 21.,
            ry + 22.,
            17.,
            SUB,
        );
        c.t(
            x + 52.,
            ry + 17.,
            col[1] - 66.,
            node.map_or("默认网络", |p| &p.name),
            14,
            INK,
            true,
        );
        c.t(
            x + col[1],
            ry + 17.,
            col[2] - col[1] - 12.,
            node.map_or("自动选路", |p| &p.kind),
            13,
            INK,
            false,
        );
        let status = panel.reading(id, false);
        c.t(
            x + col[2],
            ry + 17.,
            col[3] - col[2] - 12.,
            &status,
            13,
            if panel.failure(id).is_some() {
                RED
            } else {
                SUB
            },
            false,
        );
        let badge = Rect(x + col[3], ry + 20., 64., 22.);
        if running && unit.proxy == id {
            c.badge(badge, "当前使用", TONES[0], PALES[0]);
        } else if unit.launch_proxy() == id {
            c.badge(badge, "下次启动", BLUE, LIGHT);
        } else {
            c.t(badge.0, ry + 17., 64., "—", 13, SUB, false);
        }
        let action = Rect(x + w - 142., ry + 13., 88., 35.);
        if panel.busy() {
            c.center(action, "检测出口", 13, SUB, false);
        } else {
            c.button(action, "检测出口", ("unitProbe", j), 4);
        }
        ry += 61.;
    }
    ry + 16.
}

pub(super) fn outlet(
    c: &mut Canvas,
    m: &Model,
    panel: &crate::app::ProxyPanel,
    id: Option<uuid::Uuid>,
    scope: Option<usize>,
) {
    let unit = scope.and_then(|i| m.units.get(i));
    let title = unit.map_or_else(
        || "出口检测".into(),
        |u| format!("出口检测  ·  {}", u.profile.name),
    );
    let (w, h) = if unit.is_some() {
        (608., 272.)
    } else {
        (596., 262.)
    };
    let (x, y) = box_head(c, w, h, &title);
    let node = id.map_or("默认网络", |id| m.proxy_name(id));
    let reason = panel.failure(id);
    let reading = panel.reading(id, false);
    let value = if panel.busy() || reason.is_some() {
        reading
    } else {
        format!("最近响应 {reading}")
    };
    let label = format!("{node}   ·   {value}");
    let dy = if unit.is_some() { y + 112. } else { y + 105. };
    c.glyph("globe", x + 28., dy - 11., 24., BLUE);
    c.t(
        x + 66.,
        dy - 13.,
        w - 92.,
        &label,
        14,
        if reason.is_some() { RED } else { INK },
        true,
    );
    let info = if unit.is_some() {
        "仅测试此实例所选网络，不更改当前连接和账号代理。"
    } else {
        "检测会通过所选节点查询出口 IP 地址，无需传输账号资料。"
    };
    c.wrap(
        Rect(x + 28., dy + 34., w - 56., 46.),
        reason.unwrap_or(info),
        13,
        SUB,
    );
    c.fill(Rect(x + 1., y + h - 68., w - 2., 1.), LINE, 0.);
    let bottom = y + h - 52.;
    if !panel.busy() && (unit.is_none() || reason.is_some()) {
        c.button(Rect(x + w - 242., bottom, 76., 36.), "返回", ("back", 0), 0);
        c.button(
            Rect(x + w - 154., bottom, 130., 36.),
            "再次检测",
            ("retryProbe", 0),
            1,
        );
    } else {
        c.button(
            Rect(x + w - 120., bottom, 96., 36.),
            if panel.busy() {
                "后台继续"
            } else {
                "完成"
            },
            ("back", 0),
            1,
        );
    }
}

pub(super) fn session_status(status: codexdock_core::sessions::Status) -> (&'static str, u32) {
    match status {
        codexdock_core::sessions::Status::Waiting => ("等待交互", AMBER),
        codexdock_core::sessions::Status::Running => ("执行中", BLUE),
        codexdock_core::sessions::Status::Done => ("本轮完成", GREEN),
        codexdock_core::sessions::Status::Stopped => ("已停止", SUB),
        codexdock_core::sessions::Status::Failed => ("已失败", RED),
        codexdock_core::sessions::Status::Unknown => ("待核对", SUB),
    }
}

fn filter_box(c: &mut Canvas, x: f32, top: f32, label: &str, action: Action) {
    let r = Rect(x, top + 74., 130., 35.);
    c.fill(r, PAPER, 8.);
    c.outline(r, if c.over(r) { BLUE } else { LINE }, 8.);
    c.hit(r, action);
    c.t(x + 11., r.1 + 4., 93., label, 13, INK, false);
    c.center(Rect(x + 101., r.1 + 2., 22., 26.), "⌄", 15, SUB, false);
}

pub(super) fn filter_menu(
    c: &mut Canvas,
    m: &Model,
    ui: &Workbench,
    p: Popup,
    scroll: f32,
    other_tasks: bool,
) {
    use crate::app::workbench::TASK_KINDS;
    let Rect(l, _, w, _) = body(c, ui, 0.);
    if p == Popup::TaskKinds {
        let icons = [
            "", "lab", "alarm", "refresh", "history", "key", "focus", "more",
        ];
        let options = TASK_KINDS
            .iter()
            .take(TASK_KINDS.len() - usize::from(!other_tasks))
            .enumerate()
            .map(|(n, name)| {
                (
                    if n == ui.task_kind { "check" } else { icons[n] },
                    *name,
                    ("taskKind", n),
                )
            })
            .collect::<Vec<_>>();
        let anchor = Rect(l + w - 422., crate::frame::HEIGHT + 73. - scroll, 184., 35.);
        drop_menu(c, Some(anchor), &options);
        return;
    }
    let x = l + w - 444.;
    let y = (crate::frame::HEIGHT + 114. - scroll).max(42.);
    let Popup::SessionUnits(start) = p else {
        return;
    };
    let total = m.units.len() + 1;
    let range = start..(start + 9).min(total);
    let pages = total > 9;
    let h = range.len() as f32 * 36. + 12. + if pages { 38. } else { 0. };
    let r = Rect(x, y, 192., h);
    c.hit(
        Rect(-c.left, 40., WIDTH + 2. * c.left, c.height - 40.),
        ("back", 0),
    );
    for i in (1..6).rev() {
        let d = i as f32;
        c.fade_round(
            Rect(x - d, y + 3. - d, 192. + 2. * d, h + 2. * d),
            0x09142d,
            12.,
            0.024,
        );
    }
    c.panel(r);
    for (j, i) in range.enumerate() {
        let (name, chosen) = if i == 0 {
            ("全部实例".into(), ui.session_unit.is_none())
        } else {
            let u = &m.units[i - 1];
            (
                format!("{:02}  {}", u.number, u.profile.name),
                ui.session_unit.as_ref() == Some(&u.profile.id),
            )
        };
        let row = Rect(x + 6., y + 6. + 36. * j as f32, 180., 35.);
        c.hit(row, ("sessionUnit", i));
        if chosen || c.over(row) {
            c.fill(row, if chosen { LIGHT } else { BG }, 6.);
        }
        c.t(
            x + 16.,
            row.1 + 4.,
            143.,
            &name,
            13,
            if chosen { BLUE } else { INK },
            chosen,
        );
        if chosen {
            c.glyph("check", x + 159., row.1 + 10., 15., BLUE);
        }
    }
    if pages {
        if start > 0 {
            c.button(
                Rect(x + 7., y + h - 41., 85., 32.),
                "上一页",
                ("sessionUnits", start.saturating_sub(9)),
                4,
            );
        }
        if start + 9 < total {
            c.button(
                Rect(x + 99., y + h - 41., 85., 32.),
                "下一页",
                ("sessionUnits", start + 9),
                4,
            );
        }
    }
}

pub(super) fn sessions(
    c: &mut Canvas,
    m: &Model,
    ui: &Workbench,
    top: f32,
    scope: Option<usize>,
) -> f32 {
    let Rect(x, _, w, _) = body(c, ui, top);
    let right = x + w;
    let mut rows = ui.session_rows(m, scope);
    let local = scope.is_some();
    let compact = local && !ui.session_tools;
    let top = if local { top - 13. } else { top };
    let y = top + 13.;
    let hidden = ui.session_hidden;
    if local {
        c.t(x, y + 5., 100., "最近会话", 16, INK, true);
        c.tile(
            Rect(right - if compact { 253. } else { 381. }, y, 35., 35.),
            if compact { "more" } else { "close" },
            ("sessionTools", 0),
            false,
        );
    } else {
        title(c, x, top, w - 485., "会话总览");
    }
    if compact {
        let b = Rect(right - 218., y, 218., 35.);
        c.fill(b, LINE, 8.);
        let done = rows
            .iter()
            .filter(|(k, _)| ui.recent[*k].thread.status.in_tab(3))
            .count();
        for (i, label, count) in [(0, "全部", rows.len()), (3, "已完成", done)] {
            let r = Rect(b.0 + if i == 0 { 3. } else { 109. }, y + 3., 106., 29.);
            let on = ui.session_tab == i;
            if on || c.over(r) {
                c.fill(r, PAPER, 6.);
            }
            c.hit(r, ("sessionTab", i));
            c.center(
                r,
                &format!("{label}  {count}"),
                13,
                if on { BLUE } else { SUB },
                on,
            );
        }
    } else {
        c.button(
            Rect(right - 332., y, 87., 35.),
            if hidden {
                "显示标题"
            } else {
                "隐藏标题"
            },
            ("sessionPrivacy", 0),
            4,
        );
        if ui.loading {
            c.center(Rect(right - 237., y, 93., 35.), "读取中…", 13, SUB, false);
        } else {
            c.action(
                Rect(right - 237., y, 93., 35.),
                "refresh",
                "刷新",
                ("readSessions", 0),
                false,
            );
        }
        let btn = Rect(right - 135., y, 135., 35.);
        if hidden || ui.marked.is_empty() || ui.loading {
            c.fill(btn, LIGHT, 8.);
            c.center(btn, "恢复所选", 13, SUB, true);
        } else {
            c.action(btn, "history", "恢复所选", ("confirmSessions", 0), true);
        }
        c.fill(Rect(x, top + 114., w, 1.), LINE, 0.);
        let mut left = x;
        for (j, label) in ["全部", "执行中", "等待交互", "已完成", "其他"]
            .iter()
            .enumerate()
        {
            let n = rows
                .iter()
                .filter(|(k, _)| ui.recent[*k].thread.status.in_tab(j))
                .count();
            let tw = [56., 73., 88., 73., 66.][j];
            tab(
                c,
                Rect(left, top + 69., tw, 46.),
                &format!("{label}  {n}"),
                ui.session_tab == j,
                ("sessionTab", j),
            );
            left += tw + 20.;
        }
        if !local {
            let selected = ui
                .session_unit
                .as_ref()
                .and_then(|id| m.units.iter().find(|u| &u.profile.id == id));
            filter_box(
                c,
                right - 444.,
                top,
                selected.map_or("全部实例", |u| &u.profile.name),
                ("sessionUnits", 0),
            );
        }
        search_box(
            c,
            Rect(right - 303., top + 74., 303., 35.),
            &ui.session_query,
            if hidden {
                "搜索实例"
            } else {
                "搜索会话标题、项目或实例"
            },
            ("sessionSearch", 0),
            ("clearSession", 0),
        );
    }
    let total = rows.len();
    let projects = rows
        .iter()
        .map(|(k, _)| &ui.recent[*k].thread.project)
        .collect::<std::collections::HashSet<_>>()
        .len();
    rows.retain(|(j, _)| ui.recent[*j].thread.status.in_tab(ui.session_tab));
    let info = if local && ui.loading {
        "读取中…".to_string()
    } else if local && !hidden && ui.unreadable == 0 {
        format!("{projects} 个项目  ·  {total} 条会话")
    } else if local && ui.unreadable > 0 {
        "无法读取会话，请核对登录和客户端".to_owned()
    } else {
        format!("{total} 条会话")
    };
    c.t(
        x + if local { 83. } else { 118. },
        y + 5.,
        340.,
        &info,
        13,
        SUB,
        false,
    );
    let mut y = top
        + if compact {
            69.
        } else if local {
            124.
        } else {
            139.
        };
    let project = x + w * if local { 0.357 } else { 0.325 };
    let owner = x + w * 0.537;
    let state = x + w * if local { 0.566 } else { 0.704 };
    let stamp = x + w * if local { 0.745 } else { 0.83 };
    let ops = right - if compact { 110. } else { 78. };
    let inset = if compact { 24. } else { 53. };
    let row_h = if compact { 67. } else { 59. };
    c.panel(Rect(x, y, w, 43. + rows.len().max(1) as f32 * row_h));
    c.fill(Rect(x + 1., y + 1., w - 2., 41.), 0xf5f7fb, 10.);
    c.fill(Rect(x + 1., y + 26., w - 2., 16.), 0xf5f7fb, 0.);
    if !compact && !hidden && !rows.is_empty() {
        check(c, x + 17., y + 13., false, ("markSessions", 0));
        if !ui.marked.is_empty() {
            c.fill(Rect(x + 17., y + 13., 17., 17.), BLUE | FIXED, 4.);
            c.fill(Rect(x + 21., y + 21., 9., 2.), PAPER | FIXED, 1.);
        }
    }
    for (dx, label) in [
        (x + inset, "会话标题"),
        (project, "项目"),
        (owner, if local { "" } else { "所属实例" }),
        (state, "状态"),
        (
            stamp,
            if ui.session_oldest {
                "最近更新  ↑"
            } else {
                "最近更新  ↓"
            },
        ),
        (ops + 15., "操作"),
    ] {
        c.t(dx, y + 8., 98., label, 12, SUB, true);
    }
    c.hit(Rect(stamp - 6., y + 3., 89., 35.), ("sessionSort", 0));
    y += 43.;
    if rows.is_empty() {
        let label = if ui.loading {
            "正在读取…"
        } else if ui.unreadable > 0 {
            "无法读取会话，请核对登录和客户端后刷新"
        } else {
            "没有可显示的会话"
        };
        c.center(Rect(x, y, w, 59.), label, 13, SUB, false);
        return y + 70.;
    }
    for (j, i) in rows {
        let u = &m.units[i];
        let t = &ui.recent[j].thread;
        let r = Rect(x + 1., y, w - 2., row_h);
        if y + row_h >= crate::frame::HEIGHT && y < c.height {
            let selected = ui.marked.contains(&j);
            if selected || c.over(r) {
                c.fill(r, if selected { 0xf2f6ff } else { BG }, 4.);
            }
            c.fill(Rect(x + 16., y, w - 32., 1.), LINE, 0.);
            let running = u.profile.last_pid.is_some();
            if compact {
                if !hidden {
                    c.hit(r, ("dialogue", j));
                }
            } else if !hidden && running && t.status.can_resume() && t.turn.is_some() {
                c.hit(r, ("markSession", j));
                check(c, x + 17., y + 21., selected, ("markSession", j));
            } else {
                c.outline(Rect(x + 17., y + 21., 17., 17.), LINE, 4.);
            }
            let y = y + (row_h - 59.) / 2.;
            c.glyph("msg", x + inset, y + 22., 15., SUB);
            let label = if hidden {
                format!("会话 {:02}", j + 1)
            } else {
                t.title.clone()
            };
            c.t(
                x + inset + 27.,
                y + 16.,
                project - x - inset - 41.,
                &label,
                13,
                INK,
                true,
            );
            if !hidden {
                c.glyph("folder", project, y + 21., 16., SUB);
                c.t(
                    project + 24.,
                    y + 16.,
                    (if local { state } else { owner }) - project - 36.,
                    &t.project,
                    13,
                    INK,
                    false,
                );
            }
            if !local {
                number(c, Rect(owner, y + 18., 23., 23.), u.number);
                c.t(
                    owner + 29.,
                    y + 16.,
                    state - owner - 38.,
                    &u.profile.name,
                    13,
                    INK,
                    false,
                );
            }
            let (tag, ink) = session_status(t.status);
            c.dot(state + 4., y + 29., 3.5, ink);
            c.t(
                state + 15.,
                y + 16.,
                stamp - state - 22.,
                tag,
                13,
                ink,
                true,
            );
            let time = date(Some(t.updated));
            c.t(
                stamp,
                y + 16.,
                ops - stamp - 3.,
                time.strip_prefix("今天 ").unwrap_or(&time),
                12,
                SUB,
                false,
            );
            if hidden {
                c.center(Rect(ops, y + 12., 70., 35.), "已隐藏", 12, SUB, false);
            } else {
                c.button(Rect(ops, y + 12., 70., 35.), "查看", ("dialogue", j), 4);
                if compact {
                    c.glyph("right", right - 35., y + 23., 14., SUB);
                }
            }
        }
        y += row_h;
    }
    if compact {
        c.glyph("clock", x, y + 30., 15., SUB);
        c.t(
            x + 24.,
            y + 25.,
            w - 198.,
            "只显示当前实例的本地会话。点击更多可搜索、隐藏标题或批量恢复。",
            12,
            SUB,
            false,
        );
        c.button(
            Rect(right - 141., y + 20., 141., 34.),
            "查看恢复进度  ›",
            ("detailTab", 2),
            4,
        );
        y += 58.;
    }
    y + 8.
}

pub(super) fn quota_updated(c: &mut Canvas, m: &Model, k: usize) {
    let Some(a) = m.accounts.get(k) else {
        return;
    };
    let (x, y) = box_head(c, 610., 372., "额度已刷新");
    let l = x + 28.;
    c.outline(Rect(l, y + 96., 22., 22.), GREEN, 11.);
    c.glyph("check", l + 3., y + 99., 16., GREEN);
    c.t(l + 35., y + 93., 345., &m.account_label(k), 15, INK, true);
    let owner = m
        .owner(k)
        .map_or("备用账号", |i| m.units[i].profile.name.as_str());
    let width = (owner.chars().count() as f32 * 12. + 16.).min(165.);
    c.badge(Rect(l + 554. - width, y + 95., width, 24.), owner, SUB, BG);
    c.fill(Rect(l, y + 140., 554., 1.), LINE, 0.);
    for (i, (value, _, n)) in balances(Some(a)).into_iter().enumerate() {
        let x = l + i as f32 * 190.;
        let color = if n.is_some_and(|v| v <= 19) {
            RED
        } else {
            [GREEN, 0x7659dd, BLUE][i]
        };
        c.t(
            x,
            y + 157.,
            158.,
            if i == 2 { "Skydive 剩余" } else { METRICS[i] },
            13,
            SUB,
            false,
        );
        c.t(x, y + 189., 166., &value, 25, INK, true);
        meter(c, Rect(x, y + 233., 149., 6.), n, color);
    }
    c.t(
        l,
        y + 262.,
        535.,
        &format!("本次仅刷新该账号   ·   {}", date(Some(a.updated))),
        13,
        SUB,
        false,
    );
    c.fill(Rect(x + 1., y + 304., 608., 1.), LINE, 0.);
    c.button(Rect(x + 490., y + 320., 96., 36.), "完成", ("back", 0), 1);
}

pub(super) fn dialogue(
    c: &mut Canvas,
    m: &Model,
    ui: &Workbench,
    offset: &mut f32,
    local: bool,
) -> f32 {
    let h = (c.height - 60.).min(604.);
    let title = ui.dialogue_row(m).filter(|_| local).map_or_else(
        || "会话记录".to_owned(),
        |(_, i)| format!("会话记录 · {}", m.units[i].profile.name),
    );
    let (x, y) = box_head(c, 772., h, &title);
    let Some((j, i)) = ui.dialogue_row(m) else {
        c.center(
            Rect(x, y + 80., 776., h - 160.),
            "会话或绑定已变化，请关闭后刷新。",
            14,
            SUB,
            false,
        );
        return 0.;
    };
    let t = &ui.recent[j].thread;
    let d = ui.dialogue.as_ref().unwrap();
    let unit = &m.units[i];
    let l = x + 28.;
    use codexdock_core::sessions::Status;
    let (tag, ink) = session_status(t.status);
    let uncertain = matches!(t.status, Status::Waiting | Status::Unknown);
    c.t(l, y + 87., 606., &t.title, 17, INK, true);
    c.badge(
        Rect(l + 630., y + 92., 84., 23.),
        tag,
        if uncertain { AMBER } else { ink },
        if uncertain { 0xfff1dd } else { BG },
    );
    let meta = if local {
        let user = m.account(i).map(|k| m.account_label(k)).unwrap_or_default();
        format!("{}   /   {}", t.project, user)
    } else {
        format!("{}   /   {}", unit.profile.name, t.project)
    };
    c.t(
        l,
        y + 125.,
        716.,
        &format!("{meta}    ·    {}", date(Some(t.updated))),
        13,
        SUB,
        false,
    );
    let body = Rect(l, y + 191., 716., h - 415.);
    c.fill(Rect(l, y + 167., 716., 1.), LINE, 0.);
    c.clip(body);
    let mut dy = 0.;
    if let Some(messages) = d.messages.as_ref().filter(|v| !v.is_empty()) {
        for msg in messages {
            let height = c
                .wrapped_height(&msg.text, 683., 14, 128)
                .map_or(65., |v| v.0)
                .clamp(24., 2400.);
            let top = body.1 + dy - *offset;
            if top + height + 60. >= body.1 && top < body.1 + body.3 {
                c.t(
                    l,
                    top,
                    140.,
                    if msg.assistant { "Codex" } else { "你" },
                    14,
                    INK,
                    true,
                );
                c.wrap(Rect(l, top + 33., 684., height + 4.), &msg.text, 14, INK);
            }
            dy += height + 65.;
        }
    } else {
        let label = if d.loading() {
            "正在读取本地会话…"
        } else if d.messages.is_none() {
            "未能核对或读取本地记录，关闭后可刷新重试。"
        } else {
            "近期记录中暂无可显示的对话。"
        };
        c.center(body, label, 14, SUB, false);
    }
    c.pop();
    let end = (dy - body.3).max(0.);
    *offset = offset.clamp(0., end);
    if end > 0. {
        let len = (body.3 * body.3 / dy).max(22.);
        c.fill(
            Rect(l + 713., body.1 + *offset / end * (body.3 - len), 4., len),
            0xb8c4d5,
            2.,
        );
    }
    let foot = y + h - 68.;
    let active = unit.profile.last_pid.is_some();
    let (message, highlight) = if !active {
        ("实例已停止，启动后可以打开原窗口。", false)
    } else {
        match t.status {
            Status::Running => ("原会话正在执行，当前不重复派发。", false),
            Status::Waiting => ("请在原窗口确认审批或输入。", true),
            Status::Unknown => ("当前状态待核对，请先查看原窗口，避免重复发送。", true),
            Status::Done => ("本轮已完成，完整会话保存在原项目中。", false),
            Status::Failed => ("本轮执行失败，请在原窗口查看失败原因。", true),
            Status::Stopped => ("本轮已停止，完整会话保存在原项目中。", false),
        }
    };
    let ink = if highlight { AMBER } else { SUB };
    c.fill(
        Rect(l, foot - 140., 716., 54.),
        if highlight { 0xfff1dd } else { BG },
        8.,
    );
    c.glyph("info", l + 16., foot - 121., 16., ink);
    c.t(l + 40., foot - 126., 545., message, 13, INK, false);
    if active {
        c.button(
            Rect(l + 598., foot - 130., 112., 34.),
            "恢复日志",
            ("dialogueLog", 0),
            4,
        );
    }
    c.t(
        l,
        foot - 61.,
        715.,
        "只读显示最近 8 条文字记录，每条最多 1,000 字。请回到原会话处理审批和输入。",
        13,
        SUB,
        false,
    );
    c.fill(Rect(x + 1., foot, 770., 1.), LINE, 0.);
    c.button(Rect(x + 542., foot + 16., 76., 36.), "返回", ("back", 0), 0);
    c.button(
        Rect(x + 628., foot + 16., 120., 36.),
        if active {
            "定位窗口"
        } else {
            "启动实例"
        },
        ("openOriginal", 0),
        1,
    );
    end
}

pub(super) fn records(
    c: &mut Canvas,
    m: &Model,
    ui: &Workbench,
    top: f32,
    tasks: &Tasks,
    ops: &Operations,
    batches: &[TestBatch],
) -> (f32, bool) {
    use codexdock_core::workbench::{task_matches, TASK_FILTERS};
    struct Row<'a> {
        stamp: i64,
        title: &'a str,
        who: String,
        result: String,
        state: &'static str,
        failed: bool,
        replied: bool,
        action: Action,
    }
    impl Row<'_> {
        fn matches(&self, filter: usize) -> bool {
            task_matches(filter, self.state == "进行中", self.failed, self.replied)
        }
    }
    let Rect(x, _, w, _) = body(c, ui, top);
    let right = x + w;
    title(c, x, top, w - 460., "任务记录");
    let mut rows = Vec::new();
    for (kind, running, queued) in tasks.counts() {
        if running + queued > 0 && kind != Kind::Test {
            let who = tasks
                .list(kind)
                .filter_map(|(id, _)| m.accounts.iter().find(|a| a.id == id))
                .map(|a| a.contact.email.as_str())
                .collect::<Vec<_>>()
                .join("、");
            rows.push(Row {
                stamp: now(),
                title: kind.title(),
                who,
                result: format!("执行中 {running} · 排队 {queued}"),
                state: "进行中",
                failed: false,
                replied: false,
                action: ("tasks", kind as usize),
            });
        }
    }
    for (i, u) in m.units.iter().enumerate() {
        if let Some(op) = ops.get(&u.profile.id) {
            let failed = op.failure().is_some();
            rows.push(Row {
                stamp: now(),
                title: op.title,
                who: u.profile.name.clone(),
                result: if failed {
                    "查看失败原因"
                } else {
                    "等待客户端响应"
                }
                .into(),
                state: if failed { "失败" } else { "进行中" },
                failed,
                replied: false,
                action: ("progress", i),
            });
        }
    }
    for (i, item) in ui.tests.iter().enumerate() {
        let live = batches
            .iter()
            .find(|b| item.prompt.is_some() && item.id == b.id)
            .map(TestBatch::summary);
        let replies = live.map_or(item.replied, |s| s.replies);
        let failed = live.map_or(replies < item.total, |s| s.failed != 0);
        let state = if live.is_some_and(|s| s.active()) {
            "进行中"
        } else if failed {
            "失败"
        } else {
            "已完成"
        };
        rows.push(Row {
            stamp: item.started,
            title: "账号测智",
            who: item.accounts.clone(),
            result: format!("{} / {} 已回复", replies, item.total),
            state,
            failed,
            replied: replies != 0,
            action: ("batchRecord", i),
        });
    }
    for (key, items) in [("finishedRecord", &ui.completed), ("record", &ui.records)] {
        for (i, r) in items.iter().enumerate() {
            let failed = r.state == "失败";
            let replied = r.title == "提前唤醒" && r.state == "已完成";
            let result = if r.title == "启动实例" && !r.message.is_empty() {
                r.message.as_str()
            } else if replied {
                "已收到回复"
            } else if failed && r.title == Kind::Login.title() && !r.message.is_empty() {
                r.message.as_str()
            } else if failed {
                "查看失败原因"
            } else {
                r.state
            };
            rows.push(Row {
                stamp: r.stamp,
                title: &r.title,
                who: r.who.clone(),
                result: result.into(),
                state: r.state,
                failed,
                replied,
                action: (key, i),
            });
        }
    }
    use crate::app::workbench::{task_label, TASK_KINDS};
    for row in &mut rows {
        row.title = task_label(row.title);
    }
    // Keep the fallback category available for historical/uncategorized operations.
    let other_tasks = ui.task_kind == TASK_KINDS.len() - 1
        || rows
            .iter()
            .any(|r| !TASK_KINDS[..TASK_KINDS.len() - 1].contains(&r.title));
    let empty =
        rows.is_empty() && ui.task_search.is_empty() && ui.task_filter == 0 && ui.task_kind == 0;
    if !empty {
        c.action(
            Rect(right - 284., top + 13., 110., 34.),
            "export",
            "导出诊断",
            ("exportLog", 0),
            false,
        );
        c.tile(
            Rect(right - 164., top + 13., 38., 34.),
            "more",
            ("taskMenu", 0),
            false,
        );
        c.action(
            Rect(right - 116., top + 13., 116., 34.),
            "plus",
            "新建任务",
            ("newTask", 0),
            true,
        );
        if ui.task_kind != 0 {
            rows.retain(|r| {
                TASK_KINDS
                    .iter()
                    .position(|t| *t == r.title)
                    .unwrap_or(TASK_KINDS.len() - 1)
                    == ui.task_kind
            });
        }
        rows.sort_by_key(|r| std::cmp::Reverse(r.stamp));
        c.fill(Rect(x, top + 114., w, 1.), LINE, 0.);
        for (j, name) in TASK_FILTERS.iter().enumerate() {
            let count = rows.iter().filter(|r| r.matches(j)).count();
            tab(
                c,
                Rect(
                    x + [0., 70., 154., 224.][j],
                    top + 69.,
                    [64., 80., 64., 84.][j],
                    46.,
                ),
                &format!("{name}  {count}"),
                j == ui.task_filter,
                ("taskFilter", j),
            );
        }
        filter_box(
            c,
            right - 422.,
            top,
            TASK_KINDS[ui.task_kind],
            ("taskKinds", 0),
        );
        search_box(
            c,
            Rect(right - 282., top + 73., 282., 35.),
            &ui.task_search,
            "搜索账号、实例或任务",
            ("searchTasks", 0),
            ("clearSearch", 0),
        );
        rows.retain(|r| {
            r.matches(ui.task_filter)
                && matches(
                    0,
                    false,
                    false,
                    &format!("{}\n{}\n{}", r.title, r.who, r.result),
                    &ui.task_search,
                )
        });
    }
    if rows.is_empty() {
        let (label, desc, button, action, glyph) = if empty {
            (
                "还没有任务记录",
                "测智、唤醒、额度刷新及其他操作的结果都会显示在这里。",
                "新建任务",
                "newTask",
                "history",
            )
        } else {
            (
                "没有匹配的记录",
                "可换个关键词，或清除目前的筛选条件。",
                "清除筛选",
                "clearTaskFilters",
                "search",
            )
        };
        let y = top + 138.;
        let h = 512_f32.min((c.height - 263.).max(280.));
        let cx = x + w / 2.;
        let mid = y + h / 2.;
        c.panel(Rect(x, y, w, h));
        c.fill(Rect(cx - 34., mid - 109., 68., 68.), LIGHT, 18.);
        c.glyph(glyph, cx - 16., mid - 91., 32., BLUE);
        c.center(Rect(x, mid - 21., w, 27.), label, 19, INK, true);
        c.center(Rect(x, mid + 15., w, 20.), desc, 14, SUB, false);
        c.button(Rect(cx - 62., mid + 59., 124., 36.), button, (action, 0), 1);
        return (y + h + 8., other_tasks);
    }
    let expanded = ui.expanded_test.as_ref().and_then(|saved| {
        let idx = ui
            .tests
            .iter()
            .position(|s| s.prompt.is_some() && s.id == saved.id)?;
        if !rows.iter().any(|r| r.action == ("batchRecord", idx)) {
            return None;
        }
        let current = batches.iter().find(|b| b.id == saved.id).unwrap_or(saved);
        Some((idx, current))
    });
    let mut y = top + 138.;
    let extra = expanded.map_or(0., |(_, b)| b.rows.len() as f32 * 42.);
    let table = Rect(x, y, w, 42. + rows.len().max(1) as f32 * 49. + extra);
    c.panel(table);
    c.fill(Rect(x + 1., y + 1., w - 2., 40.), 0xf6f8fb, 11.);
    let who = x + 210.;
    let result = right - 504.;
    let state = right - 327.;
    let stamp = right - 209.;
    let action = right - 109.;
    for (dx, label) in [
        (x + 46., "任务"),
        (who, "账号 / 实例"),
        (result, "结果与进度"),
        (state, "状态"),
        (stamp, "时间  ↓"),
        (action, "操作"),
    ] {
        c.t(dx, y + 8., 105., label, 12, SUB, true);
    }
    y += 42.;
    for row in rows {
        let batch = row.action.0 == "batchRecord";
        let index = row.action.1;
        let open = expanded.filter(|(i, _)| batch && *i == index);
        if y + 49. > 40. && y < c.height {
            let r = Rect(x + 1., y, w - 2., 49.);
            if open.is_some() || c.over(r) {
                c.fill(r, 0xf2f6ff, 0.);
            }
            c.fill(Rect(x + 16., y - 1., w - 32., 1.), LINE, 0.);
            let (icon, link) = match row.action.0 {
                "batchRecord" if ui.tests[index].total > 1 => ("lab", "汇总查看"),
                "batchRecord" => ("lab", "查看回复"),
                "progress" => ("focus", "查看进度"),
                "tasks" => ("clock", "查看队列"),
                _ if row.failed => ("alert", "查看原因"),
                _ if row.replied => ("alarm", "查看回复"),
                _ => (
                    match row.title {
                        "启动实例" => "focus",
                        "账号授权" => "key",
                        "账号测智" => "lab",
                        "刷新额度" => "refresh",
                        "提前唤醒" => "alarm",
                        _ => "history",
                    },
                    "查看详情",
                ),
            };
            if batch && ui.tests[index].prompt.is_some() {
                let toggle = Rect(x + 4., y + 4., 193., 41.);
                c.hit(toggle, ("expandTask", index));
                c.center(
                    Rect(x + 4., y, 34., 49.),
                    if open.is_some() { "⌄" } else { "›" },
                    18,
                    if c.over(toggle) { BLUE } else { SUB },
                    false,
                );
            }
            let (fill, accent) = if batch || row.title == "账号测智" {
                (PALES[1], TONES[1])
            } else if row.title == "会话恢复" || row.title == "启动实例" {
                (PALES[0], TONES[0])
            } else if row.title.contains("唤醒") {
                (PALES[2], AMBER)
            } else {
                (LIGHT, BLUE)
            };
            c.fill(Rect(x + 42., y + 11., 27., 27.), fill, 6.);
            c.glyph(icon, x + 48., y + 17., 15., accent);
            c.t(x + 81., y + 11., 125., row.title, 14, INK, true);
            let subject = if batch {
                let b = &ui.tests[index];
                format!("{} · {} 个账号", b.label, b.total)
            } else {
                row.who
            };
            c.t(who, y + 11., result - who - 12., &subject, 13, INK, false);
            c.t(
                result,
                y + 11.,
                166.,
                &row.result,
                13,
                if row.failed { RED } else { SUB },
                false,
            );
            let tone = match row.state {
                "进行中" => BLUE,
                "失败" => RED,
                "已取消" => SUB,
                _ => GREEN,
            };
            if batch && row.state == "进行中" {
                let item = &ui.tests[index];
                if let Some(b) = batches.iter().find(|b| b.id == item.id) {
                    let value = 1. - b.summary().pending as f32 / item.total.max(1) as f32;
                    c.fill(Rect(result + 98., y + 23., 59., 4.), LINE, 2.);
                    c.fill(Rect(result + 98., y + 23., 59. * value, 4.), BLUE, 2.);
                }
            }
            c.glyph(
                match row.state {
                    "失败" => "alert",
                    "进行中" => "refresh",
                    "已取消" => "close",
                    _ => "check",
                },
                state,
                y + 17.,
                15.,
                tone,
            );
            c.t(state + 20., y + 11., 92., row.state, 13, tone, false);
            let clock = Local
                .timestamp_opt(row.stamp, 0)
                .single()
                .filter(|t| t.date_naive() == Local::now().date_naive())
                .map_or_else(
                    || date(Some(row.stamp)),
                    |t| t.format("%H:%M:%S").to_string(),
                );
            c.t(stamp, y + 11., 96., &clock, 12, SUB, false);
            let button = Rect(action - 16., y + 7., 86., 35.);
            c.hit(button, row.action);
            if c.over(button) {
                c.fill(button, LIGHT, 7.);
            }
            c.center(button, link, 13, BLUE, false);
        }
        y += 49.;
        if let Some((_, b)) = open {
            for (i, child) in b.rows.iter().enumerate() {
                if y + 42. > 40. && y < c.height {
                    let r = Rect(x + 1., y, w - 2., 42.);
                    c.fill(r, if c.over(r) { LIGHT } else { 0xf6f8fb }, 0.);
                    c.fill(
                        Rect(
                            x + 58.,
                            y,
                            1.,
                            if i + 1 == b.rows.len() { 21. } else { 42. },
                        ),
                        LINE,
                        0.,
                    );
                    c.fill(Rect(x + 58., y + 21., 16., 1.), LINE, 0.);
                    if let Some(owner) = b.account_index(m, i + 1).and_then(|k| m.owner(k)) {
                        let u = &m.units[owner];
                        number(c, Rect(x + 82., y + 10., 24., 22.), u.number);
                        c.t(x + 119., y + 8., 86., &u.profile.name, 13, INK, false);
                    } else {
                        c.t(x + 87., y + 8., 116., "未绑定", 13, SUB, false);
                    }
                    c.t(
                        who,
                        y + 8.,
                        result - who - 12.,
                        &child.account,
                        13,
                        SUB,
                        false,
                    );
                    let (label, status, col, link) = match &child.outcome {
                        Some(Ok(_)) => ("已收到回复", "已完成", GREEN, "查看回复"),
                        Some(Err(_)) => ("查看失败原因", "失败", RED, "查看原因"),
                        None => ("正在等待回复", "进行中", BLUE, "查看队列"),
                    };
                    c.t(result, y + 8., 166., label, 13, SUB, false);
                    c.glyph(
                        if status == "失败" {
                            "alert"
                        } else if status == "进行中" {
                            "clock"
                        } else {
                            "check"
                        },
                        state,
                        y + 14.,
                        14.,
                        col,
                    );
                    c.t(state + 20., y + 8., 88., status, 12, col, false);
                    let time = child
                        .completed
                        .filter(|v| *v > 0)
                        .and_then(|v| Local.timestamp_opt(v, 0).single())
                        .map_or_else(|| "—".into(), |t| t.format("%H:%M:%S").to_string());
                    c.t(stamp, y + 8., 92., &time, 12, SUB, false);
                    let hit = Rect(action - 16., y + 3., 86., 36.);
                    c.center(hit, link, 13, BLUE, false);
                    c.hit(hit, ("batchChild", i));
                }
                y += 42.;
            }
        }
    }
    (y + 6., other_tasks)
}

pub(super) fn dropdown(c: &mut Canvas, r: Rect, text: &str, action: Action) {
    c.fill(r, PAPER, 8.);
    c.outline(r, if c.over(r) { BLUE } else { LINE }, 8.);
    c.hit(r, action);
    c.t(
        r.0 + 12.,
        r.1 + (r.3 - 26.) * 0.5,
        r.2 - 41.,
        text,
        13,
        INK,
        false,
    );
    let (x, y) = (r.0 + r.2 - 18., r.1 + r.3 * 0.5);
    c.line(x - 4.5, y - 2., x, y + 2.5, SUB, 1.);
    c.line(x, y + 2.5, x + 4.5, y - 2., SUB, 1.);
}

pub(super) fn interval_menu(c: &mut Canvas, anchor: Option<Rect>, current: i64) {
    let mut rows = Vec::new();
    for (seconds, label) in [
        (30, "每 30 秒"),
        (60, "每 1 分钟"),
        (120, "每 2 分钟"),
        (300, "每 5 分钟"),
        (600, "每 10 分钟"),
        (1800, "每 30 分钟"),
        (3600, "每 1 小时"),
        (0, "仅手动刷新"),
    ] {
        rows.push((
            if current == seconds as i64 {
                "check"
            } else {
                ""
            },
            label,
            ("setRate", seconds),
        ));
    }
    rows.push(("pen", "自定义间隔…", ("interval", 0)));
    drop_menu(c, anchor, &rows);
}

const PARALLEL: [&str; codexdock_core::renewal::MAX_PARALLEL] =
    ["逐个授权", "同时 2 个", "同时 3 个", "同时 4 个"];
pub(super) fn parallel_menu(c: &mut Canvas, anchor: Option<Rect>, current: usize) {
    let rows = PARALLEL
        .iter()
        .zip(1..)
        .map(|(label, n)| {
            (
                if n == current { "check" } else { "" },
                *label,
                ("setParallel", n),
            )
        })
        .collect::<Vec<_>>();
    drop_menu(c, anchor, &rows);
}

pub(super) fn rate(seconds: i64) -> String {
    match seconds {
        0 => "手动刷新".to_owned(),
        n if n % 60 == 0 => format!("每 {} 分钟刷新", n / 60),
        _ => format!("每 {seconds} 秒刷新"),
    }
}

pub(super) fn settings(
    c: &mut Canvas,
    m: &Model,
    ui: &Workbench,
    top: f32,
    desktop: &Versions,
    updater: &crate::update::Updater,
) -> f32 {
    enum Control<'a> {
        Link(&'a str, Action),
        Choice(&'a str, Action),
        Toggle(&'static str, bool),
    }
    use Control::*;
    let Rect(x, _, w, _) = body(c, ui, top);
    let right = x + w;
    title(c, x, top, w - 316., "设置");
    c.button(
        Rect(right - 109., top + 14., 109., 34.),
        "保存设置",
        ("saveSettings", 0),
        1,
    );
    c.fill(Rect(x, top + 114., w, 1.), LINE, 0.);
    let mut left = x;
    for (j, name) in ["常规", "额度与提醒", "记录与隐私", "关于与更新"]
        .into_iter()
        .enumerate()
    {
        let width = if j == 0 { 29. } else { 72. };
        tab(
            c,
            Rect(left, top + 69., width, 46.),
            name,
            ui.settings_tab == j,
            ("settingsTab", j),
        );
        left += width + 28.;
    }
    let mut y = top + 139.;
    if ui.settings_tab == 3 {
        c.panel(Rect(x, y, w, 162.));
        c.logo(Rect(x + 34., y + 45., 72., 72.));
        c.heading(Rect(x + 138., y + 34., w - 424., 35.), "CodexDock", 25, INK);
        let arch = if cfg!(target_arch = "x86_64") {
            "x64"
        } else {
            std::env::consts::ARCH
        };
        c.t(
            x + 138.,
            y + 81.,
            w - 424.,
            &format!("Windows  ·  {arch}  ·  v{}", crate::update::VERSION),
            14,
            SUB,
            false,
        );
        if let Some(time) = updater.checked.as_deref() {
            c.t(
                x + 346.,
                y + 81.,
                w - 640.,
                &format!(
                    "最新版本 {}   ·   上次检查 {time}",
                    updater.latest.as_deref().unwrap_or("—")
                ),
                12,
                SUB,
                false,
            );
        }
        c.t(
            x + 138.,
            y + 112.,
            w - 168.,
            &updater.status,
            12,
            SUB,
            false,
        );
        if let Some(n) = updater.percent {
            c.fill(Rect(x + 138., y + 143., w - 170., 4.), LINE, 2.);
            c.fill(
                Rect(x + 138., y + 143., (w - 170.) * n as f32 / 100., 4.),
                BLUE,
                2.,
            );
        }
        c.button(
            Rect(right - 269., y + 64., 103., 34.),
            "更新说明",
            ("releaseNotes", 0),
            4,
        );
        c.action(
            Rect(right - 155., y + 64., 125., 34.),
            "refresh",
            if updater.ready() {
                "重启并更新"
            } else {
                "检查更新"
            },
            (
                if updater.ready() {
                    "restartUpdate"
                } else {
                    "aboutCheck"
                },
                0,
            ),
            false,
        );
        y += 185.;
    }
    let mut group = |section: &str, rows: &[(&str, &str, Control)]| {
        let h = 56. + rows.len() as f32 * 64.;
        c.panel(Rect(x, y, w, h));
        c.t(x + 22., y + 16., w - 44., section, 16, INK, true);
        for (j, (name, note, control)) in rows.iter().enumerate() {
            let ry = y + 56. + 64. * j as f32;
            c.fill(Rect(x + 22., ry, w - 44., 1.), LINE, 0.);
            c.t(x + 22., ry + 7., w - 204., name, 14, INK, true);
            c.t(x + 22., ry + 30., w - 204., note, 12, SUB, false);
            match control {
                Choice(label, action) => {
                    dropdown(c, Rect(right - 182., ry + 14., 158., 34.), label, *action)
                }
                Link(label, action) => {
                    c.button(Rect(right - 146., ry + 14., 123., 35.), label, *action, 0)
                }
                Toggle(key, on) => {
                    c.hit(Rect(right - 70., ry + 12., 55., 40.), (*key, 0));
                    c.fill(
                        Rect(right - 59., ry + 22., 36., 20.),
                        if *on { BLUE | FIXED } else { 0xc3cede },
                        10.,
                    );
                    c.dot(
                        right - if *on { 33. } else { 49. },
                        ry + 32.,
                        8.,
                        PAPER | FIXED,
                    );
                }
            }
        }
        y += h + if ui.settings_tab == 3 { 25. } else { 20. };
    };
    match ui.settings_tab {
        1 => {
            group(
                "后台刷新",
                &[
                    (
                        "运行中实例",
                        "优先读取运行中实例所绑定的账号。",
                        Choice(
                            rate(m.running_interval()).trim_end_matches("刷新"),
                            ("rateMenu", 0),
                        ),
                    ),
                    (
                        "其他已授权账号",
                        "包括备用和已停止实例的账号。",
                        Choice(rate(m.refresh).trim_end_matches("刷新"), ("rateMenu", 1)),
                    ),
                    (
                        "导入后自动验证",
                        "自动核验已导入的登录信息。",
                        Toggle("verifyImported", m.auto_verify.verify_imported),
                    ),
                    (
                        "临时失败时重试",
                        "手动刷新模式下暂停自动重试。",
                        Toggle("retryFailed", m.auto_verify.retry_failed),
                    ),
                ],
            );
            group(
                "后台授权",
                &[
                    (
                        "掉线后自动授权",
                        "登录失效后，用本机保存的密码和 2FA 在后台重新授权，不弹出浏览器。",
                        Toggle("renewLogin", m.auto_verify.renew_login),
                    ),
                    (
                        "同时授权数量",
                        "用于批量和自动授权。数量越多，占用内存越多，也更容易触发网站验证。",
                        Choice(PARALLEL[m.auto_verify.parallel() - 1], ("rateMenu", 2)),
                    ),
                ],
            );
            group(
                "通知",
                &[
                    (
                        "低额度提醒",
                        &format!(
                            "按全局规则处理。5 小时剩余 ≤ {}% 或本周剩余 ≤ {}% 时触发。",
                            m.global.hourly, m.global.weekly
                        ),
                        Choice(
                            &format!("剩余 {}% / {}%", m.global.hourly, m.global.weekly),
                            ("changeRule", 0),
                        ),
                    ),
                    (
                        "自动恢复",
                        "为所有实例设定处理方式，也可以在实例详情中单独调整。",
                        Link("恢复规则", ("nav", 2)),
                    ),
                ],
            );
        }
        2 => {
            group(
                "任务记录",
                &[
                    (
                        "任务记录",
                        "集中查看账号任务和会话恢复结果。",
                        Link("查看记录", ("nav", TASKS)),
                    ),
                    (
                        "恢复日志",
                        "按实例查看每次恢复的结果。",
                        Link("查看日志", ("recoveryLog", 0)),
                    ),
                    (
                        "隐藏会话标题和项目",
                        "适用于会话总览、最近会话和恢复总览。任务栏浮层可单独隐藏标题。",
                        Toggle("sessionPrivacy", ui.session_hidden),
                    ),
                ],
            );
            group(
                "隐私与诊断",
                &[
                    (
                        "导出诊断",
                        "导出后请先检查内容，再决定是否分享。",
                        Link("导出诊断", ("exportLog", 0)),
                    ),
                    (
                        "本机资料",
                        "账号和实例资料保存在本机，请勿共享数据目录。",
                        Link("查看目录", ("dataDirectory", 0)),
                    ),
                ],
            );
        }
        3 => {
            group(
                "更新偏好",
                &[
                    (
                        "自动检查新版本",
                        "检查适用于当前平台的正式版。",
                        Toggle("autoUpdate", m.updates.automatic),
                    ),
                    (
                        "自动下载并在退出时安装",
                        if crate::UI_REVIEW {
                            "隔离预览版仅检查版本与签名，不安装正式更新。"
                        } else {
                            "开启自动检查后，仅在下载完成并通过签名校验后安装。"
                        },
                        Toggle("installOnExit", m.updates.install_on_exit),
                    ),
                ],
            );
            group(
                "帮助",
                &[(
                    "使用手册",
                    "在 GitHub 查看账号、实例、代理及会话恢复的操作说明。",
                    Link("打开手册", ("openManual", 0)),
                )],
            );
        }
        _ => {
            group(
                "客户端",
                &[
                    (
                        "桌面应用",
                        &desktop.installed_label(),
                        Link("检查更新", ("desktopUpdates", 0)),
                    ),
                    (
                        "命令行工具",
                        "自动检测，用于账号验证、额度查询和终端会话。",
                        Link("检测 CLI", ("checkCli", 0)),
                    ),
                    (
                        "关闭窗口后在后台运行",
                        "从系统托盘重新打开工作台。关闭此选项后，关闭窗口将尝试退出。",
                        Toggle("closeToTray", !ui.exit_on_close),
                    ),
                ],
            );
            group(
                "任务栏与托盘",
                &[
                    (
                        "显示实例额度",
                        "在任务栏显示 5 小时和本周剩余额度，关闭后使用托盘图标。",
                        Toggle("taskbarQuota", m.taskbar_quota),
                    ),
                    (
                        "显示进行中和待处理的会话",
                        "只读监视活动会话。开启时同时显示任务栏额度。",
                        Toggle("taskbarSessions", m.monitor_sessions()),
                    ),
                    (
                        "任务栏会话监控",
                        "未连接时需重启对应实例，审批和输入请回到原窗口。",
                        Link("监控设置", ("monitorInfo", 0)),
                    ),
                ],
            );
        }
    }
    if ui.settings_tab == 2 {
        c.fill(Rect(x, y, w, 45.), 0xfff3e6, 9.);
        c.glyph("alert", x + 16., y + 14., 16., 0xaa5110);
        c.t(
            x + 40.,
            y + 10.,
            w - 61.,
            "本机保存的任务与回复可能包含敏感信息，请勿共享数据目录。",
            13,
            INK,
            false,
        );
        y += 58.;
    }
    y
}

pub(super) fn menu_surface(c: &Canvas, Rect(x, y, width, height): Rect) {
    for i in (1..=7).rev() {
        let pad = i as f32 * 0.96;
        c.fade_round(
            Rect(x - pad, y - pad + 4., width + pad * 2., height + pad * 2.),
            0x14245b,
            11. + pad * 0.5,
            0.019,
        );
    }
    let panel = Rect(x, y, width, height);
    c.fill(panel, PAPER, 11.);
    c.outline(panel, LINE, 11.);
}

// Anchor to the actual hit rectangle after scrolling, folding or changing views.
pub(super) fn drop_menu(c: &mut Canvas, anchor: Option<Rect>, rows: &[(&str, &str, Action)]) {
    let width = 184.;
    let step = 37.;
    let height = rows.len() as f32 * step + 14.;
    let Rect(ax, ay, aw, ah) = anchor.unwrap_or(Rect(WIDTH + c.left - 48., 64., 16., 22.));
    let (inset, gap) = match rows.first().map(|x| x.2 .0) {
        Some("unitCli") if ay > 100. => (4., 4.),
        Some("recordSettings") => (-8., 9.),
        Some("profileSheet") => (1., if aw <= 40. { 9. } else { 6. }),
        _ => (0., 5.),
    };
    let x = (ax + aw + inset - width).clamp(8. - c.left, WIDTH + c.left - width - 8.);
    let below = ay + ah + gap;
    let above = ay - height - gap;
    let y = if below + height <= c.height - 8. {
        below
    } else if above >= 44. {
        above
    } else {
        below.clamp(44., (c.height - height - 8.).max(44.))
    };
    c.hit(
        Rect(
            -c.left,
            crate::frame::HEIGHT,
            WIDTH + 2. * c.left,
            c.height - crate::frame::HEIGHT,
        ),
        ("back", 0),
    );
    menu_surface(c, Rect(x, y, width, height));
    for (j, &(icon, label, action)) in rows.iter().enumerate() {
        let top = y + 7. + j as f32 * step;
        let hit = Rect(x + 5., top, width - 10., step);
        c.hit(hit, action);
        c.menu_actions.push(action);
        let warning = matches!(
            action.0,
            "remove" | "removeOne" | "archiveUnit" | "stop" | "clearArchive" | "forceRestart"
        );
        if c.menu_focus
            .map_or_else(|| c.over(hit), |key| key == action)
        {
            let r = Rect(x + 5., top + 2., width - 10., step - 4.);
            c.fill(
                r,
                if c.pressed == Some(action) {
                    if warning {
                        0xffdedf
                    } else {
                        0xdce8ff
                    }
                } else if warning {
                    0xffeeee
                } else {
                    LIGHT
                },
                16.5,
            );
            c.outline(r, if warning { 0xff99a0 } else { 0x89adff }, 16.5);
            c.outline(
                Rect(r.0 + 1., r.1 + 1., r.2 - 2., r.3 - 2.),
                if warning { 0xffabb3 } else { 0x89adff },
                15.5,
            );
        }
        if !icon.is_empty() {
            c.glyph(
                icon,
                x + 17.,
                top + 11.,
                15.,
                if warning { RED } else { 0x35425a },
            );
        }
        c.t(
            x + 45.,
            top + 6.,
            width - 51.,
            label,
            14,
            if warning { RED } else { INK },
            false,
        );
    }
}

pub(super) fn scan(c: &mut Canvas, m: &Model, ui: &Workbench) {
    let (x, y) = box_head(
        c,
        594.,
        260.,
        if ui.loading {
            "正在检查会话"
        } else {
            "检查完成"
        },
    );
    let total = ui
        .recent
        .iter()
        .filter(|row| row.owner(m).is_some())
        .count();
    let (message, icon, color) = if ui.loading {
        ("正在读取已绑定实例的本机会话状态…".to_owned(), "clock", SUB)
    } else if ui.unreadable > 0 {
        (
            format!("已读取 {total} 条会话，{} 个实例未能读取。", ui.unreadable),
            "alert",
            RED,
        )
    } else {
        (format!("已读取 {total} 条会话。"), "check", BLUE)
    };
    c.glyph(icon, x + 30., y + 103., 19., color);
    c.t(x + 66., y + 98., 510., &message, 15, INK, true);
    c.t(
        x + 27.,
        y + 142.,
        534.,
        "检查过程没有切换账号或发送消息。",
        14,
        SUB,
        false,
    );
    c.line(x + 1., y + 192., x + 593., y + 192., LINE, 1.);
    c.button(Rect(x + 343., y + 208., 90., 36.), "返回", ("back", 0), 0);
    if !ui.loading {
        c.button(
            Rect(x + 444., y + 208., 124., 36.),
            "查看全部会话",
            ("scanSessions", 0),
            1,
        );
    }
}

pub(super) fn unit_menu(
    c: &mut Canvas,
    m: &Model,
    i: usize,
    anchor: Option<Rect>,
    detail: bool,
    list: bool,
) {
    let u = &m.units[i];
    let mut rows = vec![
        ("terminal", "启动 CLI", ("unitCli", i)),
        ("pen", "编辑实例", ("unitSheet", i)),
        (
            "globe",
            "设置代理",
            (if detail { "detailProxy" } else { "proxy" }, i),
        ),
        ("history", "会话恢复", ("rule", i)),
    ];
    if list {
        rows.insert(
            0,
            (
                "swap",
                if u.bound().is_some() {
                    "切换账号"
                } else {
                    "选择账号"
                },
                ("pick", i),
            ),
        );
    }
    if u.profile.last_pid.is_some() {
        rows.push(("refresh", "重启实例", ("restart", i)));
        rows.push(("stop", "退出实例", ("stop", i)));
    } else {
        if u.bound().is_some() {
            rows.push(("unbound", "解除绑定", ("release", i)));
        }
        rows.push(("archive", "归档实例", ("archiveUnit", i)));
    }
    drop_menu(c, anchor, &rows);
}

// Draw only detached examples. The real model, task queue, session reader and
// selection are never passed to the tutorial, including on a replay.
pub(crate) fn tutorial_sample(step: usize) -> Model {
    let mut sample = Model {
        refresh: 300,
        running_refresh: Some(30),
        ..Model::default()
    };
    if step >= 2 {
        let time = now();
        let today = Local::now().date_naive();
        let examples = [
            (
                "前端开发",
                "lin",
                76,
                64,
                82.,
                49,
                136,
                78,
                [10000, 16000, 21000, 12000, 17000, 25400, 18600],
            ),
            (
                "接口服务",
                "remy",
                8,
                48,
                55.,
                33,
                48,
                33,
                [18000, 24000, 17000, 29000, 16000, 26000, 32400],
            ),
            (
                "自动化测试",
                "mika",
                100,
                86,
                74.,
                44,
                0,
                122,
                [6200, 6700, 10000, 14600, 7500, 9800, 7200],
            ),
        ];
        for (i, (name, mail, short, week, sky, minutes, delay, hours, trend)) in
            examples.into_iter().enumerate()
        {
            let id = format!("example-{i}");
            let mut unit = Unit::new(i as i32 + 1, name.into(), Some("web-client".into()));
            unit.profile.last_pid = (i < 2).then_some(100 + i as u32);
            unit.profile.bind_account_id = Some(id.clone());
            sample.units.push(unit);
            sample.accounts.push(Account {
                id,
                contact: Contact {
                    email: format!("{mail}.studio@example.com"),
                    plan: "Plus".into(),
                    ..Contact::default()
                },
                access: Access::Verified,
                updated: time,
                allowed: Some(true),
                quota: Some(crate::upstream::CodexQuota {
                    fractional_remaining: [None; 2],
                    hourly_percentage: short,
                    hourly_reset_time: (delay != 0).then_some(time + delay * 60),
                    hourly_window_minutes: Some(300),
                    hourly_window_present: Some(true),
                    weekly_percentage: week,
                    weekly_reset_time: Some(time + hours * 3600),
                    weekly_window_minutes: Some(10080),
                    weekly_window_present: Some(true),
                    raw_data: None,
                }),
                skydive: Some(skydive::Trial {
                    remaining: sky,
                    minutes,
                    exhausted: false,
                    reset_at: None,
                    will_reset: Some(true),
                }),
                daily: trend
                    .into_iter()
                    .rev()
                    .enumerate()
                    .map(|(j, amount)| ((today - chrono::Days::new(j as u64)).to_string(), amount))
                    .collect(),
                ..Account::default()
            });
        }
    }
    sample
}

pub(super) fn tutorial(c: &mut Canvas, step: usize, collapsed: bool, zoomed: bool) {
    let ui = Workbench::tutorial(step, collapsed);
    let sample = tutorial_sample(step);
    let top = crate::frame::HEIGHT;
    let ops = Operations::new();
    let tasks = Tasks::default();
    c.clip(Rect(
        -c.left,
        top,
        WIDTH + 2. * c.left,
        c.height - top - crate::frame::FOOT,
    ));
    let page = match step {
        3 => {
            detail(c, &sample, top, 0, &ui, (&ops, &tasks, &Default::default()));
            DETAIL
        }
        4 => {
            records(c, &sample, &ui, top, &tasks, &ops, &[]);
            TASKS
        }
        _ => {
            draw(c, &sample, top, &ops, &ui);
            0
        }
    };
    c.pop();
    crate::frame::title(c, zoomed, false);
    chrome(c, &sample, page, (page == DETAIL).then_some(0), &ui, &tasks);
    spotlight(c, &ui, step);
}

fn spotlight(c: &mut Canvas, ui: &Workbench, step: usize) {
    let Some(&(mut label, mut description)) = TOUR.get(step) else {
        return;
    };
    if step == 5 && ui.collapsed {
        (label, description) = codexdock_core::workbench::TOUR_COLLAPSED;
    }
    let Rect(x, _, w, _) = body(c, ui, 0.);
    let left = -c.left;
    let cx = x + w / 2.;
    let (focus, radius, panel, tip) = match step {
        0 => {
            let y = first_account_y(crate::frame::HEIGHT, c.height);
            let above = y + 282. > c.height;
            (
                Rect(cx - 152., y - 13., 308., 66.),
                16.,
                Rect(
                    cx - 201.,
                    if above { y - 243. } else { y + 77. },
                    402.,
                    205.,
                ),
                cx + 1.,
            )
        }
        1 => (
            Rect(left + 8., 435., 196., 92.),
            15.,
            Rect(left + 229., 382., 408., 207.),
            478.,
        ),
        2 => (
            Rect(x - 9., 169., (w - 32.) / 3. + 18., 456.),
            22.,
            Rect(x + (w - 32.) / 3. + 34., 265., 414., 209.),
            349.,
        ),
        3 => (
            Rect(x - 14., 107., 352., 57.),
            14.,
            Rect(x - 7., 189., 418., 210.),
            x + 159.,
        ),
        4 => (
            Rect(left + 5., 206., 202., 50.),
            14.,
            Rect(left + 232., 149., 425., 208.),
            231.,
        ),
        _ => {
            let fx = left + if ui.collapsed { 85. } else { 157. };
            (
                Rect(fx, 2., 48., 39.),
                11.,
                Rect(fx + 74., 8., 435., 217.),
                28.,
            )
        }
    };
    if c.spotlight(focus, radius).is_err() {
        c.fade(Rect(left, 0., WIDTH + 2. * c.left, c.height), 0x09142d, 0.6);
    }
    c.stroke(focus, 0x93b5ff, radius, 4.);
    c.stroke(
        Rect(focus.0 + 2., focus.1 + 2., focus.2 - 4., focus.3 - 4.),
        PAPER | FIXED,
        radius - 2.,
        1.8,
    );
    c.hits
        .retain(|(_, a)| crate::frame::is_system(Some(*a)) || a.0 == "caption");
    c.hit(
        focus,
        if step == 5 {
            ("rail", 0)
        } else {
            ("tour", step + 1)
        },
    );
    let Rect(px, py, pw, ph) = panel;
    for i in (1..10).rev() {
        let d = i as f32;
        c.fade_round(
            Rect(px - d * 1.6, py + 4. - 0.6 * d, pw + d * 3.2, ph + 2.3 * d),
            0x09142d,
            17. + d,
            0.018,
        );
    }
    c.fill(panel, PAPER, 16.);
    c.outline(panel, 0xdae1ec, 16.);
    if matches!(step, 0 | 3) {
        let below = py > focus.1;
        c.poly(
            tip,
            if below { py + 1. } else { py + ph - 1. },
            &[(-12., 0.), (0., if below { -13. } else { 13. }), (12., 0.)],
            PAPER,
        );
    } else {
        c.poly(px + 1., tip, &[(-13., 0.), (0., -11.), (0., 11.)], PAPER);
    }
    c.t(px + 23., py + 17., 65., "新手教程", 13, BLUE, true);
    c.t(
        px + 89.,
        py + 17.,
        44.,
        &format!("{} / 6", step + 1),
        13,
        SUB,
        false,
    );
    if step >= 2 {
        let badge = Rect(px + 135., py + 20., 60., 20.);
        c.fill(badge, 0xf3f6fa, 6.);
        c.center(badge, "示例数据", 11, SUB, false);
    }
    let skip = Rect(px + pw - 89., py + 13., 73., 34.);
    c.hit(skip, ("tour", 6));
    c.center(
        skip,
        "跳过教程",
        13,
        if c.over(skip) { BLUE } else { SUB },
        false,
    );
    c.heading(Rect(px + 23., py + 51., pw - 46., 30.), label, 21, INK);
    for (j, line) in description.lines().enumerate() {
        c.t(
            px + 23.,
            py + 91. + 23. * j as f32,
            pw - 46.,
            line,
            14,
            0x35425a,
            false,
        );
    }
    let mut dot = px + 24.;
    let buttons = py + ph - 53.;
    for j in 0..6 {
        let width = if j == step { 17. } else { 6. };
        c.fill(
            Rect(dot, buttons + 14., width, 6.),
            if j == step { BLUE } else { 0xc3cdde },
            3.,
        );
        dot += width + 7.;
    }
    if step > 0 {
        c.button(
            Rect(px + pw - 211., buttons, 83., 34.),
            "上一步",
            ("tour", step - 1),
            0,
        );
    }
    c.button(
        Rect(px + pw - 118., buttons, 96., 34.),
        if step == 5 { "完成" } else { "下一步" },
        ("tour", step + 1),
        1,
    );
}
