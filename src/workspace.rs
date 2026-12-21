//! Dimensions follow the workbench canvas: mast 73, hero 77, identity 48,
//! footer 39. A completely unbound card uses its own 275px empty state.
use super::*;
use crate::desktop::{State, Versions};
use chrono::NaiveDate;
const TITLE: [u32; 3] = [0x08655e, 0x514398, 0x924917];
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

fn metric(c: &Canvas, r: Rect, a: &Account, weekly: bool, rule: &Rule, color: u32) {
    let Rect(x, y, w, _) = r;
    let (_, time, value) = quota(Some(a), weekly);
    let bad = value.is_some_and(|n| {
        n == 0
            || (rule.quota_alert || rule.auto_resume)
                && n <= if weekly { rule.weekly } else { rule.hourly }
    });
    let fg = if bad { RED } else { INK };
    c.t(
        x,
        y - 1.,
        100.,
        if weekly {
            "周额度剩余"
        } else {
            "5 小时剩余"
        },
        13,
        INK,
        true,
    );
    if bad {
        c.badge(
            Rect(x + 76., y + 2., 65., 20.),
            if value == Some(0) {
                "已耗尽"
            } else {
                "已达阈值"
            },
            RED,
            0xfff0ef,
        );
    }
    if let Some(v) = value {
        c.right(x + w - 77., y, 61., &v.to_string(), 22, fg, true);
        c.right(x + w - 17., y + 3., 17., "%", 15, fg, true);
    } else {
        c.right(x + w - 50., y, 50., "—", 18, SUB, false)
    }
    let track = Rect(x, y + 32.2, w, 8.);
    c.fill(track, if bad { 0xf6dfdd } else { 0xeaecf0 }, 3.);
    if let Some(n) = value {
        c.fill(
            Rect(x, track.1, w * n as f32 / 100., 8.),
            if bad { RED } else { color },
            2.,
        );
    }
    for i in 1..=32 {
        c.fill(
            Rect(x + w * i as f32 / 32. - 2., track.1, 2., 8.),
            PAPER,
            0.,
        )
    }
    let label = if value.is_none() {
        "暂无数据".to_owned()
    } else if time.is_none() {
        "尚未起算".to_owned()
    } else {
        format!("{} 重置", date(time))
    };
    c.t(x, y + 42., w * 0.56, &label, 12, SUB, false);
    c.right(
        x + w * 0.54,
        y + 42.,
        w * 0.46,
        &countdown(time),
        12,
        if bad { RED } else { SUB },
        false,
    );
}

fn mini(c: &mut Canvas, a: &Account, r: Rect, i: usize, color: u32) {
    let Rect(x, y, w, _) = r;
    c.fill(Rect(x, y, w, 1.), LINE, 0.);
    let value = tokens(a.total(1));
    c.t(x, y + 11., 27., "今日", 12, SUB, false);
    c.t(x + 29., y + 10., 80., &value, 15, INK, true);
    c.t(
        x + 35. + value.len() as f32 * 8.,
        y + 11.,
        55.,
        "Tokens",
        12,
        SUB,
        false,
    );
    let history = a.daily.values().rev().take(33).copied().collect::<Vec<_>>();
    if history.len() >= 2 {
        let peak = history.iter().max().copied().unwrap_or(1).max(1) as f32;
        let width = w * 0.29;
        let points = history
            .iter()
            .rev()
            .enumerate()
            .map(|(j, &n)| {
                (
                    j as f32 * width / (history.len() - 1) as f32,
                    24. - n as f32 / peak * 22.,
                )
            })
            .collect::<Vec<_>>();
        let ox = x + w - width;
        let mut fill = points.clone();
        fill.extend([(width, 25.), (0., 25.)]);
        c.poly(ox, y + 11., &fill, PALES[tone(i as i32 + 1)]);
        for pair in points.windows(2) {
            let [(x1, y1), (x2, y2)] = pair else { continue };
            c.line(ox + x1, y + 11. + y1, ox + x2, y + 11. + y2, color, 1.45)
        }
    }
    let stamp = Local
        .timestamp_opt(a.updated, 0)
        .single()
        .filter(|_| a.updated > 0)
        .map(|v| v.format("刷新于 %H:%M:%S").to_string())
        .unwrap_or_else(|| "刷新额度".into());
    let age = (now() - a.updated).max(0);
    let age = if a.updated <= 0 {
        String::new()
    } else if age < 60 {
        format!("{age} 秒前")
    } else if age < 3600 {
        format!("{} 分钟前", age / 60)
    } else {
        format!("{} 小时前", age / 3600)
    };
    let button = Rect(x, y + 38., 142., 25.);
    let fg = if c.over(button) { TAB } else { SUB };
    c.hit(button, ("refreshUnit", i));
    c.glyph("refresh", x, y + 44.5, 13., fg);
    c.t(x + 18., y + 38., 143., &stamp, 12, fg, false);
    c.right(x + w - 108., y + 38., 108., &age, 12, SUB, false);
}

fn unit(
    c: &mut Canvas,
    m: &Model,
    i: usize,
    r: Rect,
    op: Option<&crate::app::Operation>,
    tasks: &Tasks,
    versions: &Versions,
) {
    let Rect(x, y, w, _) = r;
    let u = &m.units[i];
    let a = m.account(i).map(|k| &m.accounts[k]);
    let p = &u.profile;
    let running = p.last_pid.is_some();
    let j = tone(u.number);
    let color = TONES[j];
    let rule = m.rule(i);
    let pad = if w < 285. { 14. } else { 20. };
    let l = x + 1. + pad;
    let inner = w - 2. - 2. * pad;
    let end = l + inner;
    c.panel(Rect(x + 0.5, y + 0.5, w - 1., r.3 - 1.));
    c.scenery(Rect(x + 1., y + 1., w - 2., 77.), j, running, pad);
    c.center(
        Rect(l, y + 20., 39., 39.),
        &format!("{:02}", u.number),
        18,
        PAPER,
        true,
    );
    c.t(l + 50., y + 16., inner - 50., &p.name, 17, INK, true);
    let failed = op.is_some_and(|op| op.failure().is_some());
    let folder = if failed {
        "操作失败 · 查看并重试"
    } else if u.restore_from.is_some() {
        "下次启动将恢复旧数据"
    } else if running || op.is_some() {
        p.working_dir
            .as_ref()
            .and_then(|v| std::path::Path::new(v).file_name()?.to_str())
            .unwrap_or("独立工作区")
    } else {
        "已停止"
    };
    let tint = if running {
        TITLE[j]
    } else {
        [0x345b59, 0x595477, 0x75533d][j]
    };
    if failed {
        c.glyph("alert", l + 50., y + 46., 13., RED);
        c.t(l + 68., y + 40., inner - 68., folder, 12, RED, true);
        c.hit(Rect(l + 46., y + 40., inner - 46., 28.), ("progress", i));
    } else if let Some(pending) = &u.pending_proxy {
        c.glyph("globe", l + 50., y + 46., 13., tint);
        let name = pending.node.map_or("默认网络", |id| m.proxy_name(id));
        c.t(
            l + 68.,
            y + 40.,
            inner - 68.,
            &format!("下次启动 · {name}"),
            12,
            tint,
            true,
        );
        c.hit(Rect(l + 47., y + 39., inner - 47., 29.), ("proxy", i));
    } else if let Some(binding) = u.proxy.as_ref().filter(|_| u.restore_from.is_none()) {
        c.glyph("globe", l + 50., y + 46., 13., tint);
        c.t(
            l + 68.,
            y + 40.,
            inner - 68.,
            &format!("{folder}  ·  {}", m.proxy_name(*binding)),
            12,
            tint,
            true,
        );
        c.hit(Rect(l + 47., y + 39., inner - 47., 29.), ("proxy", i));
    } else {
        c.glyph("folder", l + 50., y + 46., 13., tint);
        c.t(l + 68., y + 40., inner - 68., folder, 12, tint, false);
    }
    c.glyph("user", l, y + 93., 17., 0x69758a);
    let (label, warn) = tier(a);
    let bw = (label
        .chars()
        .map(|c| if c.is_ascii() { 5.7 } else { 11. })
        .sum::<f32>()
        + 11.)
        .clamp(32., 100.);
    c.t(
        l + 24.,
        y + 88.,
        inner - bw - 30.,
        a.map_or("未登录", |a| &a.contact.email),
        13,
        INK,
        false,
    );
    c.fill(
        Rect(end - bw, y + 91.5, bw, 20.),
        if warn { 0xfff3e6 } else { LIGHT },
        5.,
    );
    c.center(
        Rect(end - bw, y + 91.5, bw, 20.),
        &label,
        11,
        if warn { 0xa65312 } else { TAB },
        true,
    );
    c.fill(Rect(l, y + 125., inner, 1.), LINE, 0.);
    let py = match (a, m.account(i)) {
        (Some(a), Some(k)) => {
            c.hit(Rect(l, y + 78., inner, 47.), ("more", k));
            let extra = skydive_height(a);
            if a.active() {
                metric(c, Rect(l, y + 140., inner, 64.), a, false, rule, color);
                metric(c, Rect(l, y + 216.6, inner, 64.), a, true, rule, color);
                if extra > 0. {
                    skydive_meter(c, Rect(l, y + 293.2, inner, extra), a, k, tasks, now());
                }
                mini(c, a, Rect(l, y + 293.2 + extra, inner, 71.), i, color);
            } else {
                let status = Verification::for_account(m, a, tasks);
                let title = if status == Verification::Retry {
                    retry_countdown(a, now())
                } else {
                    status.label(a).to_owned()
                };
                c.fill(Rect(l, y + 181., inner, 91.), 0xfff3e6, 8.);
                c.glyph("alert", l + 12., y + 194., 16., 0xa65312);
                c.t(l + 36., y + 189., inner - 48., &title, 13, 0xa65312, true);
                if !status.busy() {
                    let (icon, label, key) = match a.access {
                        Access::Offline => ("refresh", "立即重试", "refreshOne"),
                        Access::Imported => ("refresh", "刷新验证", "refreshOne"),
                        _ => ("outside", "重新授权", "login"),
                    };
                    c.action(
                        Rect(l + 12., y + 222., 118., 34.),
                        icon,
                        label,
                        (key, k),
                        false,
                    );
                }
                c.t(
                    l,
                    y + 280.,
                    inner,
                    &format!("账号仍由实例 {:02} 独占", u.number),
                    12,
                    SUB,
                    false,
                );
            }
            y + 364.2 + extra
        }
        _ => {
            c.glyph("user", x + w / 2. - 13., y + 234., 26., SUB);
            c.center(
                Rect(l, y + 271., inner, 25.),
                "此实例还未登录",
                14,
                SUB,
                false,
            );
            let action = if op.is_some_and(|o| o.failure().is_none()) {
                "progress"
            } else {
                "pick"
            };
            c.hit(Rect(l, y + 78., inner, 323.), (action, i));
            y + 401.
        }
    };
    let link = Rect(l, py, inner, 32.);
    c.hit(link, ("rule", i));
    c.fill(link, if c.over(link) { LIGHT } else { BG }, 7.);
    c.glyph("history", l + 9., py + 9.5, 13., color);
    c.t(
        l + 27.,
        py + 3.,
        79.,
        "会话恢复",
        12,
        if rule.auto_resume { TAB } else { INK },
        true,
    );
    let label = if rule.quota_alert || rule.auto_resume {
        format!(
            "{} · 5h ≤ {}%  周 ≤ {}%",
            rule.mode(),
            rule.hourly,
            rule.weekly
        )
    } else {
        "已关闭".into()
    };
    c.right(l + 88., py + 3., inner - 116., &label, 12, SUB, false);
    c.glyph("right", end - 22., py + 9.5, 13., SUB);
    let w1 = (inner - 46.) / 2.06;
    let by = py + 44.;
    if let Some(op) = op.filter(|o| o.failure().is_none()) {
        let r = Rect(l, by, inner, 35.);
        c.hit(r, ("progress", i));
        c.fill(r, if c.over(r) { 0xdce8ff } else { LIGHT }, 8.);
        let ink = automation::operation_color(op);
        c.glyph("clock", l + 11., by + 10., 15., ink);
        c.t(l + 34., by + 4., inner - 130., op.status(), 13, ink, true);
        c.right(end - 96., by + 4., 65., "查看进度", 13, TAB, true);
        c.glyph("right", end - 24., by + 11., 13., TAB);
        return;
    }
    c.action(
        Rect(l, by, w1, 35.),
        "focus",
        if running && u.background {
            "恢复窗口"
        } else if running {
            "定位窗口"
        } else {
            "启动实例"
        },
        (if running { "focus" } else { "run" }, i),
        false,
    );
    c.action(
        Rect(l + w1 + 7., by, inner - 46. - w1, 35.),
        "swap",
        if a.is_some() {
            "切换账号"
        } else {
            "选择账号"
        },
        ("pick", i),
        a.is_none(),
    );
    let more = Rect(end - 32., by, 32., 35.);
    c.hit(more, ("options", i));
    if c.over(more) {
        c.fill(more, 0xeef2f8, 7.)
    }
    c.glyph("more", end - 25.5, by + 8., 19., SUB);
    if let Some(pid) = p.last_pid {
        let row = by + 41.;
        let (status, fg) = if let Some(reason) = u.process_issue {
            (reason, RED)
        } else if u.background {
            ("后台运行", SUB)
        } else {
            ("运行中", GREEN)
        };
        c.dot(l + 5., row + 13., 3., fg);
        c.t(
            l + 15.,
            row,
            inner - 127.,
            &format!("{status} · PID {pid}"),
            12,
            fg,
            false,
        );
        for (offset, label, action, ink) in
            [(110., "重启", "restart", TAB), (50., "停止", "stop", RED)]
        {
            let button = Rect(end - offset, row - 1., 50., 28.);
            c.hit(button, (action, i));
            if c.over(button) {
                c.fill(button, if action == "stop" { 0xffeeee } else { LIGHT }, 6.);
            }
            c.center(button, label, 13, ink, true);
        }
        c.fill(Rect(end - 55., row + 7., 1., 12.), LINE, 0.);
        if p.launch_mode == InstanceLaunchMode::App {
            let button = Rect(l, row + 27., inner, 25.);
            let behind = versions.behind(u);
            let fg = if behind { 0xa65312 } else { SUB };
            c.hit(button, ("desktopUpdates", 0));
            if c.over(button) {
                c.fill(button, LIGHT, 5.);
            }
            c.t(
                l + 4.,
                button.1,
                inner - 88.,
                &versions.client_label(u),
                12,
                fg,
                false,
            );
            c.right(
                end - 83.,
                button.1,
                64.,
                if behind { "待重启" } else { "查看版本" },
                12,
                TAB,
                false,
            );
            c.glyph("right", end - 16., button.1 + 7., 12., TAB);
        }
    }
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

pub fn draw(
    c: &mut Canvas,
    m: &Model,
    top: f32,
    operations: &std::collections::HashMap<String, crate::app::Operation>,
    tasks: &Tasks,
    versions: &Versions,
) -> f32 {
    let width = WIDTH + 2. * c.left;
    let l = 1. + (width * 0.0245).clamp(14., 28.) - c.left;
    let end = WIDTH - l;
    let gap = (width * 0.016).clamp(10., 19.);
    let cw = (end - l - 2. * gap) / 3.;
    c.t(l, top + 23., 98., "实例总览", 22, INK, true);
    let n = m
        .units
        .iter()
        .filter(|u| u.profile.last_pid.is_some())
        .count();
    c.dot(l + 103.5, top + 36.5, 3.5, GREEN);
    c.t(
        l + 113.,
        top + 23.5,
        170.,
        &format!("{n} 个运行中"),
        12,
        SUB,
        false,
    );
    let (label, highlight) = match versions.state(m) {
        State::Available => ("ChatGPT 有更新", true),
        State::Staged => ("ChatGPT 已下载", true),
        State::Restart => ("ChatGPT 待重启", true),
        _ => ("ChatGPT 版本", false),
    };
    let desktop = Rect(end - 364., top + 19., 142., 35.);
    c.hit(desktop, ("desktopUpdates", 0));
    let bg = if c.over(desktop) {
        0xdce8ff
    } else if highlight {
        LIGHT
    } else {
        PAPER
    };
    c.fill(desktop, bg, 8.);
    c.outline(
        Rect(desktop.0 + 0.5, desktop.1 + 0.5, 141., 34.),
        if highlight { 0xc2d5fc } else { LINE },
        7.5,
    );
    let ink = if highlight { TAB } else { INK };
    if highlight {
        c.dot(desktop.0 + 12., desktop.1 + 17.5, 3., TAB);
    }
    c.center(
        Rect(desktop.0 + 12., desktop.1, 114., 35.),
        label,
        13,
        ink,
        highlight,
    );
    c.glyph("right", desktop.0 + 117., desktop.1 + 11., 13., ink);
    c.action(
        Rect(end - 214., top + 19., 103., 35.),
        "refresh",
        "全部刷新",
        ("refresh", 0),
        false,
    );
    c.action(
        Rect(end - 103., top + 19., 103., 35.),
        "plus",
        "新建实例",
        ("new", 0),
        true,
    );
    let mut y = top + 73.;
    if m.units.is_empty() {
        c.panel(Rect(l, y, end - l, 219.));
        c.glyph("grid", WIDTH / 2. - 14., y + 39., 28., TAB);
        c.center(Rect(l, y + 77., end - l, 30.), "还没有实例", 18, INK, true);
        c.center(
            Rect(l, y + 106., end - l, 24.),
            "账号仍保存在账号库中。",
            12,
            SUB,
            false,
        );
        c.action(
            Rect(WIDTH / 2. - 52., y + 148., 104., 35.),
            "plus",
            "新建实例",
            ("new", 0),
            true,
        );
        return y + 235.;
    }
    for start in (0..m.units.len()).step_by(3) {
        let ids = start..(start + 3).min(m.units.len());
        let h = ids
            .clone()
            .map(|i| {
                let p = &m.units[i].profile;
                let base = m
                    .account(i)
                    .map_or(498., |k| 461.2 + skydive_height(&m.accounts[k]));
                base + match (p.last_pid, &p.launch_mode) {
                    (Some(_), InstanceLaunchMode::App) => 52.,
                    (Some(_), InstanceLaunchMode::Cli) => 36.8,
                    _ => 0.,
                }
            })
            .fold(0., f32::max);
        if y < c.height && y + h >= crate::frame::HEIGHT {
            for i in ids {
                unit(
                    c,
                    m,
                    i,
                    Rect(l + (i % 3) as f32 * (cw + gap), y, cw, h),
                    operations.get(&m.units[i].profile.id),
                    tasks,
                    versions,
                );
            }
        }
        y += h + gap;
    }
    y += 13. - gap;
    c.fill(Rect(l, y, end - l, 66.4), PAPER, 13.);
    c.outline(Rect(l + 0.5, y + 0.5, end - l - 1., 65.4), LINE, 12.5);
    c.fill(Rect(l + 17., y + 15.7, 35., 35.), LIGHT, 10.);
    c.glyph("guard", l + 25.5, y + 24., 18., TAB);
    let needs = m.units.iter().enumerate().find(|(i, _)| {
        m.account(*i)
            .is_some_and(|k| m.rule(*i).hit(&m.accounts[k]))
    });
    if let Some((i, u)) = needs {
        let count = m.available(i).len();
        let (title, icon, action, key) = if m.rule(i).auto_resume {
            let (status, _) =
                automation::readiness(m, i, count, operations.get(&u.profile.id), tasks);
            (
                format!("实例 {:02} 自动恢复 · {status}", u.number),
                "history",
                "查看状态",
                "rule",
            )
        } else {
            (
                format!("实例 {:02} 已达到提醒阈值", u.number),
                "swap",
                "切换账号",
                "pick",
            )
        };
        c.t(l + 64., y + 9., 620., &title, 13, INK, true);
        c.t(
            l + 64.,
            y + 30.,
            680.,
            &format!("有 {count} 个额度充足的备用账号，已排除占用和降智账号"),
            12,
            SUB,
            false,
        );
        c.action(
            Rect(end - 123., y + 16., 106., 34.),
            icon,
            action,
            (key, i),
            false,
        )
    } else {
        c.t(
            l + 64.,
            y + 9.,
            620.,
            "没有实例需要切换账号",
            13,
            INK,
            false,
        );
        c.t(
            l + 64.,
            y + 30.,
            680.,
            "只推荐额度充足、未标记降智且未被占用的账号",
            12,
            SUB,
            false,
        );
        c.action(
            Rect(end - 123., y + 16., 106., 34.),
            "settings",
            "会话恢复",
            ("nav", 2),
            false,
        )
    }
    y + 82.4
}

pub fn footer(c: &mut Canvas, m: &Model, foot: f32, tasks: &crate::tasks::Tasks) {
    let width = WIDTH + 2. * c.left;
    let l = 1. + (width * 0.0245).clamp(14., 28.) - c.left;
    let end = WIDTH - l;
    c.fill(Rect(-c.left, foot, width, crate::frame::FOOT), PAPER, 0.);
    c.fill(Rect(-c.left, foot, width, 1.), LINE, 0.);
    c.hit(Rect(-c.left, foot, width, crate::frame::FOOT), ("none", 0));
    let owner = m.identity_owners();
    let ready = m
        .accounts
        .iter()
        .enumerate()
        .filter(|(k, a)| owner(*k).is_none() && a.can_wake())
        .count();
    let flagged = m.accounts.iter().filter(|a| a.low_quality()).count();
    c.fill(Rect(l + 84., foot + 11.5, 1., 16.), LINE, 0.);
    let interval_x = end - 282.;
    for (x, w, glyph, label, action) in [
        (l, 78., "guard", "账号独占".to_owned(), ("nav", 1)),
        (
            l + 98.,
            108.,
            "alarm",
            format!("{ready} 个可提前唤醒"),
            ("nav", 3),
        ),
        (
            l + 212.,
            145.,
            "tag",
            format!("{flagged} 个降智已排除"),
            ("riskList", 0),
        ),
        (
            interval_x,
            218.,
            "clock",
            refresh_summary(m),
            ("interval", 0),
        ),
    ] {
        let r = Rect(x, foot + 4., w, 31.);
        let fg = if c.over(r) {
            TAB
        } else if glyph == "guard" {
            GREEN
        } else {
            SUB
        };
        c.glyph(glyph, x, foot + 12., 15., fg);
        c.t(
            x + 22.,
            foot + 6.5,
            w - 16.,
            &label,
            12,
            fg,
            glyph == "guard",
        );
        c.hit(r, action)
    }
    c.fill(Rect(end - 57., foot + 11.5, 1., 16.), LINE, 0.);
    c.right(end - 54., foot + 6.5, 54., "本机数据", 12, SUB, false);
    use crate::tasks::{Kind, KindLabel};
    let counts: Vec<_> = tasks.counts().collect();
    let mut right = interval_x - 13.;
    let width = ((right - l - 361.) / counts.len().max(1) as f32 - 6.).min(116.);
    for (kind, running, queued) in counts.into_iter().rev() {
        let (icon, color, bg) = match kind {
            Kind::Login => ("globe", BLUE, LIGHT),
            Kind::Wake => ("alarm", GREEN, PALES[0]),
            Kind::Test => ("lab", TONES[1], PALES[1]),
            Kind::Refresh => ("refresh", BLUE, LIGHT),
            _ => ("clock", INK, BG),
        };
        let title = if kind == Kind::Login && running + queued == 1 {
            if width < 90. {
                "查看授权".to_string()
            } else {
                "返回授权窗口".to_string()
            }
        } else if queued > 0 && width >= 105. {
            format!("{} {running}/{}", kind.title(), running + queued)
        } else {
            format!("{} {}", kind.title(), running + queued)
        };
        let r = Rect(right - width, foot + 6., width, 27.);
        c.fill(r, bg, 8.);
        if c.over(r) {
            c.outline(r, color, 8.);
        }
        let pad = if width >= 105. {
            c.glyph(icon, r.0 + 9., foot + 12.5, 14., color);
            19.
        } else {
            0.
        };
        c.center(
            Rect(r.0 + pad, r.1, width - pad, r.3),
            &title,
            12,
            color,
            true,
        );
        c.hit(
            r,
            if kind == Kind::Login {
                ("showAuth", 0)
            } else {
                ("tasks", kind as usize)
            },
        );
        right -= width + 6.;
    }
}
