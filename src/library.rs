use super::*;
use crate::app::{LibraryFilter, ResetOrder};
use chrono::NaiveDate;
const TAB: u32 = 0x2853d8;
const WARN: u32 = 0xaa5110;

// The effective 5h percentage can be capped by an exhausted week. Each clock
// still belongs to its own window, both on screen and when ordering the rows.
fn reset_at(a: &Account, weekly: bool) -> Option<i64> {
    if !a.active() || a.limit(weekly).is_none() {
        return None;
    }
    let t = a.remaining(weekly)?.1?;
    (t > 0 && chrono::DateTime::from_timestamp(t, 0).is_some()).then_some(t)
}

fn sort_resets(ids: &mut [usize], m: &Model, order: ResetOrder, at: i64) {
    if order == ResetOrder::Original {
        return;
    }
    ids.sort_by_cached_key(|&k| {
        let reset = reset_at(&m.accounts[k], false).map_or(f64::NAN, |t| t as f64);
        codexdock_core::workbench::account_sort_key(
            reset,
            true,
            order != ResetOrder::Shortest,
            at as f64,
        ) as i64
    });
}

fn update_time(updated: i64, at: i64) -> Option<String> {
    if updated <= 0 {
        return None;
    }
    let time = Local.timestamp_opt(updated, 0).single()?;
    let stamp = if time.date_naive() == Local.timestamp_opt(at, 0).single()?.date_naive() {
        time.format("%H:%M:%S")
    } else {
        time.format("%m/%d %H:%M")
    };
    let age = match at - updated {
        ..=-1 => return Some(stamp.to_string()),
        0..=59 => "刚刚".into(),
        n @ 60..=3599 => format!("{} 分钟前", n / 60),
        n @ 3600..=86399 => format!("{} 小时前", n / 3600),
        n => format!("{} 天前", n / 86400),
    };
    Some(format!("{age}  ·  {stamp}"))
}

fn reset_line(
    c: &Canvas,
    r: Rect,
    value: Option<i32>,
    reset: Option<i64>,
    at: i64,
    tone: u32,
    card: bool,
) {
    let Rect(x, y, w, _) = r;
    let (primary, detail, ink) = match (value, reset) {
        (None, _) => ("暂无额度数据".into(), String::new(), SUB),
        (Some(100), None) => ("尚未起算".into(), "首次使用后计时".into(), SUB),
        (Some(_), None) => ("重置时间未知".into(), String::new(), SUB),
        (_, Some(t)) if t <= at => ("等待刷新".into(), format!("原定 {}", date(reset)), WARN),
        (_, Some(t)) => (countdown_at(t, at), format!("{} 重置", date(reset)), tone),
    };
    if card {
        c.glyph("clock", x, y + 5.5, 15., ink);
        c.t(x + 20., y, w - 20., &primary, 14, ink, true);
        c.t(x + 20., y + 19., w - 20., &detail, 12, SUB, false);
    } else {
        c.t(x, y, w - 90., &primary, 13, ink, true);
        c.right(x + w - 90., y, 90., &detail, 11, SUB, false);
    }
}

fn plan_line(c: &Canvas, r: Rect, a: &Account, card: bool) {
    let Rect(x, y, w, _) = r;
    let label = &a.contact.plan;
    if label.is_empty() {
        c.glyph("calendar", x, y + 4., 15., SUB);
        c.t(
            x + 22.,
            y - 2.,
            w - 22.,
            "套餐及有效期待同步",
            12,
            SUB,
            false,
        );
        return;
    }
    let width = (label.chars().count() as f32 * 6.5 + 14.).clamp(36., 85.);
    c.badge(
        Rect(x, y, width, 22.),
        label,
        if label == "Pro" { TONES[1] } else { TAB },
        if label == "Pro" { PALES[1] } else { LIGHT },
    );
    if let Ok(date) = NaiveDate::parse_from_str(&a.contact.until, "%Y-%m-%d") {
        let days = (date - Local::now().date_naive()).num_days();
        let remaining = if days < 0 {
            "已过期".to_owned()
        } else {
            format!("剩 {days} 天")
        };
        let right = if card { x + w } else { x + width + 69. };
        if days <= 3 {
            c.fill(Rect(right - 56., y, 56., 22.), 0xfff3e6, 5.)
        }
        c.right(
            right - 56.,
            y - 2.,
            54.,
            &remaining,
            12,
            if days <= 3 { WARN } else { SUB },
            false,
        );
        let dx = if card { width + 7. } else { 0. };
        c.t(
            x + dx,
            y + if card { -2. } else { 18. },
            (w - dx - if card { 58. } else { 0. }).max(64.),
            &date.format("%Y/%m/%d 到期").to_string(),
            12,
            SUB,
            false,
        );
    } else {
        c.t(
            x + width + 7.,
            y - 2.,
            w - width - 7.,
            "有效期待同步",
            12,
            SUB,
            false,
        )
    }
}
fn credit(c: &mut Canvas, k: usize, a: &Account, x: f32, y: f32, card: bool, status: Verification) {
    let (label, fg) = match a.cards {
        _ if !a.active() => (
            match status {
                Verification::Queued => "已排队",
                Verification::Running => "验证中",
                Verification::Retry => "等待重试",
                Verification::NextCheck => "待自动验证",
                Verification::Manual if matches!(a.access, Access::Pending | Access::Imported) => {
                    "未同步"
                }
                Verification::Manual => "同步暂停",
            }
            .to_string(),
            SUB,
        ),
        Some(n) => (format!("重置卡 {n} 张"), if n > 0 { TAB } else { SUB }),
        None => ("重置卡 —".to_owned(), SUB),
    };
    let when = card
        .then_some(a.card_until)
        .flatten()
        .filter(|_| a.active() && a.cards.unwrap_or(0) > 0)
        .and_then(|v| Local.timestamp_opt(v, 0).single());
    let y = if when.is_some() { y - 8. } else { y };
    if a.active() {
        c.glyph("ticket", x - 81., y + 5.5, 15., fg)
    }
    c.right(x - 69., y, 69., &label, 12, fg, false);
    if let Some(date) = when {
        c.right(
            x - 96.,
            y + 15.,
            96.,
            &date.format("%m/%d 到期").to_string(),
            11,
            SUB,
            false,
        )
    }
    if a.active() {
        c.hit(
            Rect(x - 86., y, 86., if when.is_some() { 37. } else { 26. }),
            ("credit", k),
        )
    }
}
fn assignment(c: &mut Canvas, m: &Model, k: usize, x: f32, y: f32, w: f32) {
    let a = &m.accounts[k];
    let width = if let Some(i) = m.identity_owner(k) {
        let u = &m.units[i];
        mark(c, x, y + 2., u.number, 22.);
        let width = (u.profile.name.chars().count() as f32 * 12. + 29.).min(w - 22.);
        c.t(x + 29., y, width - 27., &u.profile.name, 12, INK, true);
        c.hit(Rect(x, y, width, 26.), ("options", i));
        width
    } else {
        let (icon, s, col) = if !a.active() {
            (
                "lock",
                if a.access == Access::Pending {
                    "待首次授权"
                } else {
                    a.access.text()
                },
                SUB,
            )
        } else if a.low_quality() {
            ("tag", "降智 · 仅手动", RED)
        } else {
            ("layers", "备用", GREEN)
        };
        c.glyph(icon, x, y + 5.5, 15., col);
        let width = 20. + s.chars().count() as f32 * 12.;
        c.t(x + 20., y, width, s, 12, col, true);
        width
    };
    let dx = width + 10.;
    if w - dx >= 34. {
        c.glyph("tag", x + dx, y + 6., 14., SUB);
        let tag = a
            .contact
            .tags
            .iter()
            .find(|v| v.as_str() != "降智")
            .map_or("标签", |v| v.as_str());
        c.t(x + dx + 18., y, w - dx - 18., tag, 12, SUB, false);
        c.hit(Rect(x + dx, y, w - dx, 26.), ("profileSheet", k));
    }
}
fn quota_pair(
    c: &mut Canvas,
    r: Rect,
    a: &Account,
    k: usize,
    state: &Library<'_>,
    status: Verification,
    at: i64,
) {
    let Rect(x, y, w, h) = r;
    let card = state.cards;
    if let Some(label) = state.authorizations.get(&a.id).and_then(|a| a.label()) {
        c.fill(r, LIGHT, 9.);
        let top = y + (h - 26.) / 2.;
        c.glyph("globe", x + 12., top + 5., 16., BLUE);
        c.t(x + 36., top, w - 142., &label, 13, INK, true);
        c.right(x + w - 104., top, 92., "返回授权窗口", 12, BLUE, true);
        c.hit(r, ("resumeAuth", k));
        return;
    }
    if !a.active() {
        let pending = a.access == Access::Pending;
        let imported = a.access == Access::Imported;
        let retry = a.access.retryable();
        let (bg, fg) = if pending || imported || status.busy() {
            (LIGHT, TAB)
        } else {
            (0xfff3e6, WARN)
        };
        c.fill(r, bg, 9.);
        c.glyph(
            if imported || status.busy() {
                "refresh"
            } else if pending {
                "globe"
            } else {
                "alert"
            },
            x + 11.,
            y + 12.,
            16.,
            fg,
        );
        let countdown;
        let (title, detail) = match status {
            Verification::Retry => {
                countdown = retry_countdown(a, at);
                if card {
                    (status.label(a), countdown.as_str())
                } else {
                    (countdown.as_str(), "")
                }
            }
            Verification::NextCheck if !card => ("已导入 · 待自动验证", ""),
            Verification::NextCheck => ("已导入", status.label(a)),
            Verification::Running => (status.label(a), "正在核对身份并同步额度"),
            Verification::Queued => (status.label(a), "前面的任务完成后开始验证"),
            Verification::Manual if pending => ("尚未授权", "首次授权后同步套餐与额度"),
            Verification::Manual if imported => ("已导入", "刷新或切换实例时验证并同步额度"),
            Verification::Manual if retry => ("刷新失败", "自动重试已关闭，可手动重试"),
            Verification::Manual => ("授权已失效", a.login_issue().unwrap_or("唤醒和测智已暂停")),
        };
        c.t(
            x + 33.,
            y + 7.,
            w - if card { 45. } else { 125. },
            title,
            13,
            fg,
            true,
        );
        if card {
            c.t(x + 12., y + 30., w - 24., detail, 12, SUB, false)
        }
        if status.busy() {
            return;
        }
        let (bx, by) = if card {
            (x + 12., y + 54.)
        } else {
            (x + w - 85., y + 6.)
        };
        c.glyph(
            if retry { "refresh" } else { "outside" },
            bx,
            by + 6.,
            14.,
            TAB,
        );
        c.t(
            bx + 19.,
            by,
            64.,
            if a.access == Access::Offline {
                "立即重试"
            } else if retry {
                "刷新验证"
            } else if pending {
                "立即授权"
            } else {
                "重新授权"
            },
            12,
            TAB,
            true,
        );
        c.hit(
            Rect(bx - 3., by, 88., 27.),
            (
                if retry {
                    "refreshOne"
                } else if a.access == Access::Reauthorize {
                    "authFull"
                } else {
                    "login"
                },
                k,
            ),
        );
        return;
    }
    let half = w * 0.5 - 11.;
    c.fill(Rect(x + w / 2., y + 4., 1., h - 12.), LINE, 0.);
    for (j, &color) in TONES.iter().take(2).enumerate() {
        let v = a.limit(j == 1).map(|(v, _)| v);
        let t = reset_at(a, j == 1);
        let fg = if v.is_some_and(|n| n < 5) { RED } else { color };
        let blocked = j == 0 && v == Some(0) && a.remaining(true).is_some_and(|(p, _)| p == 0.);
        let l = x + j as f32 * (half + 22.);
        c.t(
            l,
            y,
            half - 43.,
            if blocked {
                "5 小时 · 周已用尽"
            } else if j == 0 {
                "5 小时剩余"
            } else {
                "周额度剩余"
            },
            12,
            if blocked { RED } else { INK },
            true,
        );
        if let Some(v) = v {
            c.right(
                l + half - 65.,
                y,
                53.,
                &v.to_string(),
                if card { 20 } else { 16 },
                if fg == RED { RED } else { INK },
                true,
            );
            c.right(l + half - 13., y + 2., 13., "%", 12, INK, false);
        } else {
            c.right(l + half - 42., y, 42., "—", 14, SUB, false)
        }
        let ty = y + if card { 32. } else { 27. };
        let h = if card { 6. } else { 5. };
        c.fill(Rect(l, ty, half, h), 0xe9edf4, 3.);
        if let Some(n) = v {
            c.fill(Rect(l, ty, half * n as f32 / 100., h), fg, 3.)
        }
        reset_line(
            c,
            Rect(l, ty + if card { 10. } else { 6. }, half, 26.),
            v,
            t,
            at,
            if fg == RED {
                RED
            } else {
                [0x08655e, 0x5746ad][j]
            },
            card,
        );
    }
}
pub struct Library<'a> {
    pub ids: &'a mut [usize],
    pub tasks: &'a Tasks,
    pub authorizations: &'a std::collections::HashMap<String, crate::app::Authorization>,
    pub selected: &'a std::collections::HashSet<usize>,
    pub filter: &'a LibraryFilter,
    pub order: ResetOrder,
    pub cards: bool,
    pub details: bool,
}
pub fn draw(c: &mut Canvas, m: &Model, body: Rect, state: Library<'_>) -> f32 {
    let Rect(l, _, width, _) = body;
    let end = l + width;
    // Only reorder the drawing indices. Selection pruning and pending batch
    // confirmations rely on stable account order, even as reset times change.
    let at = now();
    sort_resets(state.ids, m, state.order, at);
    let sel = state.selected;
    let n = state.ids.len();
    let bottom = accounts(c, m, body, &state, at);
    let top = crate::frame::HEIGHT;
    let bar = Rect(l - 32., top, width + 64., 67.);
    c.fill(bar, BG, 0.);
    c.hit(bar, ("none", 0));
    c.heading(Rect(l, top + 13., 96., 35.), "账号库", 26, INK);
    let subtitle = if n == m.accounts.len() {
        format!("{n} 个账号")
    } else {
        format!("{n} / {} 个账号", m.accounts.len())
    };
    c.t(
        l + 94.,
        top + 21.,
        (width - 580.).max(96.),
        &subtitle,
        12,
        SUB,
        false,
    );
    for (dx, w, icon, label, key) in [
        (445., 92., "upload", "导入", "importSheet"),
        (343., 92., "export", "导出", "exportSheet"),
        (241., 115., "refresh", "刷新验证", "refresh"),
        (116., 116., "plus", "添加账号", "addSheet"),
    ] {
        let selected = !sel.is_empty();
        let text = if key == "refresh" && selected {
            "验证所选"
        } else {
            label
        };
        c.action(
            Rect(end - dx, top + 14., w, 34.),
            icon,
            text,
            (key, 0),
            key == "addSheet",
        );
    }
    bottom
}

pub(super) fn footer(
    c: &mut Canvas,
    m: &Model,
    ui: &crate::app::workbench::Workbench,
    state: (usize, bool, bool, f32, f32),
) {
    let (n, cards, details, scroll, end) = state;
    let foot = c.height - crate::frame::FOOT;
    let Rect(x, _, w, _) = workspace::body(c, ui, foot);
    let step = if cards {
        230.
    } else if details {
        134.
    } else {
        58.
    };
    let first = (scroll / step).round() as usize * if cards { 3 } else { 1 };
    let count = if cards {
        (((foot - 230. + 16.) / 230.).floor().max(1.) as usize) * 3
    } else {
        ((foot - 272.) / step).floor().max(1.) as usize
    };
    let note = if cards && n > count {
        format!(
            "显示 {}–{} / {n} 个账号",
            first.min(n - 1) + 1,
            (first + count).min(n)
        )
    } else if n < m.accounts.len() {
        format!("显示 {n} / {} 个账号", m.accounts.len())
    } else {
        format!("显示 {n} / {n} 个账号")
    };
    c.t(x, foot + 10., w - 435., &note, 12, SUB, false);
    if cards && end > 0. {
        if scroll > 0. {
            c.button(
                Rect(x + w - 262., foot + 5., 70., 34.),
                "上一页",
                ("libraryJump", 0),
                4,
            );
        }
        if scroll < end {
            c.button(
                Rect(x + w - 190., foot + 5., 70., 34.),
                "下一页",
                ("libraryJump", 1),
                4,
            );
        }
    }
    let (caption, action) = if cards {
        ("全部账号  ›", ("layout", 1))
    } else {
        ("查看任务记录  ›", ("nav", crate::app::workbench::TASKS))
    };
    c.button(Rect(x + w - 116., foot + 5., 116., 34.), caption, action, 4);
}

pub(super) fn actions(
    c: &mut Canvas,
    anchor: Option<Rect>,
    selected: bool,
    renewing: Option<(usize, usize)>,
) {
    let stop = renewing.map(|(n, total)| format!("停止批量授权 {n}/{total}"));
    let renew = match &stop {
        Some(label) => ("stop", label.as_str(), ("stopRenew", 0)),
        None if selected => ("key", "批量授权", ("renewSheet", 0)),
        None => ("key", "授权失效账号", ("renewSheet", 0)),
    };
    let mut rows = vec![("lab", "新建任务", ("newTask", 0)), renew];
    if selected {
        rows.push(("bin", "删除所选", ("remove", 0)));
    } else {
        rows.push(("history", "测试记录", ("history", 0)));
    }
    workspace::drop_menu(c, anchor, &rows);
}

#[derive(Default)]
struct Counts {
    flagged: usize,
    unflagged: usize,
    total: usize,
    verified: usize,
    waiting: usize,
    retry: usize,
    bound: usize,
    reserve: usize,
    soon: usize,
}

fn counts(m: &Model, filter: &LibraryFilter) -> Counts {
    let mut n = Counts::default();
    let owner = m.identity_owners();
    for (k, a) in m
        .accounts
        .iter()
        .enumerate()
        .filter(|(k, a)| filter.matches_tag(a) && filter.matches_query(m, *k))
    {
        if a.low_quality() {
            n.flagged += 1;
        } else {
            n.unflagged += 1;
        }
        // Each status tab counts the accounts it would show with these labels.
        if !filter.matches_quality(a) {
            continue;
        }
        n.total += 1;
        n.verified += usize::from(a.active());
        n.waiting += usize::from(a.access == Access::Pending);
        n.retry += usize::from(a.access.retryable());
        n.bound += usize::from(m.owner(k).is_some());
        n.reserve += usize::from(a.active() && owner(k).is_none());
        n.soon += usize::from(a.expiring());
    }
    n
}

fn card_meter(
    c: &Canvas,
    line: Rect,
    name: &str,
    value: Option<f64>,
    text: &str,
    hint: &str,
    tone: u32,
) {
    let Rect(x, y, width, _) = line;
    let bar = width * 0.245;
    c.t(x, y, 65., name, 13, INK, false);
    c.fill(Rect(x + 68., y + 11., bar, 5.), LINE, 2.5);
    if let Some(percent) = value.filter(|p| *p > 0.) {
        c.fill(
            Rect(
                x + 68.,
                y + 11.,
                bar * (percent.min(100.) as f32 / 100.),
                5.,
            ),
            tone,
            2.5,
        );
    }
    c.right(x + 68. + bar, y, 50., text, 14, INK, true);
    c.right(x + 120. + bar, y, width - 120. - bar, hint, 12, SUB, false);
}

fn account_card(c: &mut Canvas, m: &Model, state: &Library<'_>, k: usize, r: Rect, at: i64) {
    let Rect(x, y, w, _) = r;
    let a = &m.accounts[k];
    let selected = state.selected.contains(&k);
    let owner = m.identity_owner(k);
    let status = Verification::for_account(m, a, state.tasks);
    c.fill(r, if selected { 0xf5f8ff } else { PAPER }, 12.);
    c.outline(r, if selected { TAB } else { LINE }, 12.);
    c.hit(r, ("select", k));
    check(c, x + 16., y + 17., selected, ("select", k));
    c.t(
        x + 40.,
        y + 13.,
        w - 87.,
        &m.account_label(k),
        13,
        INK,
        true,
    );
    c.hit(Rect(x + 40., y + 13., w - 87., 26.), ("profileSheet", k));
    c.tile(
        Rect(x + w - 42., y + 12., 28., 28.),
        "more",
        ("more", k),
        false,
    );
    let plan = &a.contact.plan;
    let label = if plan.eq_ignore_ascii_case("plus") {
        "Plus"
    } else if plan.is_empty() {
        "—"
    } else {
        plan
    };
    let badge = Rect(x + 16., y + 46., 54., 22.);
    c.badge(badge, label, TAB, LIGHT);
    c.hit(badge, ("accountProxy", k));
    let name = owner.map_or(
        if a.active() {
            "备用账号"
        } else {
            "未绑定"
        },
        |i| m.units[i].profile.name.as_str(),
    );
    c.t(x + 80., y + 44., w - 181., name, 13, SUB, false);
    if let Some(i) = owner {
        c.hit(Rect(x + 80., y + 44., w - 181., 26.), ("options", i));
    }
    let (label, tone) = if !a.active() {
        ("待处理", WARN)
    } else if a.low_quality() {
        ("已降智", WARN)
    } else {
        ("已验证", GREEN)
    };
    c.dot(x + w - 78., y + 57., 3.5, tone);
    c.t(x + w - 67., y + 44., 60., label, 12, tone, true);
    c.fill(Rect(x + 16., y + 79., w - 32., 1.), LINE, 0.);
    if !a.active()
        || state
            .authorizations
            .get(&a.id)
            .and_then(|v| v.label())
            .is_some()
    {
        quota_pair(
            c,
            Rect(x + 16., y + 94., w - 32., 96.),
            a,
            k,
            state,
            status,
            at,
        );
        return;
    }
    let line = |dy| Rect(x + 16., y + dy, w - 32., 26.);
    for (j, (value, text, hint)) in readings(a, owner.is_some(), at).into_iter().enumerate() {
        card_meter(
            c,
            line(92. + 39. * j as f32),
            ["5 小时", "本周", "Skydive"][j],
            value,
            &text,
            &hint,
            [TONES[0], TONES[1], TAB][j],
        );
    }
    let plus = skydive::for_plus(plan);
    let row = line(170.);
    if plus && at < skydive::ENDS_AT && !state.tasks.busy(&a.id) {
        c.hit(row, ("refreshOne", k));
    }
}

fn readings(a: &Account, bound: bool, at: i64) -> [(Option<f64>, String, String); 3] {
    let window = |weekly: bool| {
        let value = a.limit(weekly).map(|(p, _)| f64::from(p));
        let text = value.map_or_else(|| "—".into(), |n| format!("{n}%"));
        let wake = !weekly && !bound && !a.low_quality() && a.can_wake();
        let hint =
            codexdock_core::workbench::account_card_hint(value, reset_at(a, weekly), at, wake);
        (value, text, hint)
    };
    let plus = skydive::for_plus(&a.contact.plan);
    let status = skydive::status(
        a.skydive.is_some(),
        a.skydive.as_ref().and_then(|t| t.reset_at),
        skydive::ENDS_AT,
        at,
    );
    let trial = if let Some(t) = a.skydive.as_ref().filter(|_| plus && status.is_none()) {
        let h = skydive::hints(t.remaining, t.exhausted, t.will_reset);
        let text = if h.percent.is_empty() {
            format!("{}%", (t.remaining * 100.).round() / 100.)
        } else {
            h.percent.to_owned()
        };
        let hint = if h.estimate.is_empty() {
            format!("约 {} 分钟", t.minutes)
        } else {
            h.estimate.to_owned()
        };
        (Some(t.remaining), text, hint)
    } else {
        (
            None,
            "—".into(),
            if plus {
                status.unwrap_or("").into()
            } else {
                String::new()
            },
        )
    };
    [window(false), window(true), trial]
}

fn compact(c: &mut Canvas, m: &Model, state: &Library<'_>, area: Rect, at: i64) -> f32 {
    let Rect(x, y, w, _) = area;
    let right = x + w;
    let extra = w - 1004.;
    let owner_x = x + 312. + extra * 0.52;
    let qs = [
        x + 451. + extra * 0.65,
        x + 593. + extra * 0.76,
        x + 731. + extra * 0.87,
    ];
    let status_x = right - 159.;
    let step = if state.details { 134. } else { 58. };
    let height = 42. + step * state.ids.len() as f32;
    c.panel(Rect(x, y, w, height));
    c.fill(Rect(x + 1., y + 1., w - 2., 39.), 0xf5f7fb, 10.);
    c.fill(Rect(x + 1., y + 25., w - 2., 15.), 0xf5f7fb, 0.);
    check(
        c,
        x + 15.,
        y + 12.,
        !state.ids.is_empty() && state.ids.iter().all(|k| state.selected.contains(k)),
        ("all", 0),
    );
    if state.ids.iter().any(|id| state.selected.contains(id))
        && state.ids.iter().any(|id| !state.selected.contains(id))
    {
        partial(c, x + 15., y + 12.);
    }
    for (col, text) in [
        (x + 46., "账号与套餐"),
        (owner_x, "绑定实例"),
        (qs[0], "5 小时剩余"),
        (qs[1], "本周剩余"),
        (qs[2], "Skydive"),
        (status_x, "状态"),
        (right - 65., "操作"),
    ] {
        c.t(col, y + 7., 103., text, 12, SUB, true);
    }
    for (j, &k) in state.ids.iter().enumerate() {
        let y = y + 42. + j as f32 * step;
        if y > c.height || y + step < crate::frame::HEIGHT {
            continue;
        }
        let a = &m.accounts[k];
        let owner = m.identity_owner(k);
        let row = Rect(x + 1., y, w - 2., 58.);
        if state.details {
            let status = Verification::for_account(m, a, state.tasks);
            let details = Rect(x + 16., y + 57., w - 32., 70.);
            c.fill(details, BG, 7.);
            assignment(c, m, k, x + 27., y + 65., 219.);
            credit(c, k, a, x + 340., y + 71., true, status);
            plan_line(c, Rect(x + 355., y + 63., 176., 48.), a, true);
            let stamp = update_time(a.updated, at).unwrap_or_else(|| "尚未刷新".to_owned());
            c.t(
                x + 27.,
                y + 90.,
                238.,
                &format!("最近更新  {stamp}"),
                12,
                SUB,
                false,
            );
            if skydive_height(a) > 0. {
                skydive_meter(
                    c,
                    Rect(x + 545., y + 72., w - 575., 39.),
                    a,
                    k,
                    state.tasks,
                    at,
                );
            }
        }
        let selected = state.selected.contains(&k);
        if selected || c.over(row) {
            c.fill(
                Rect(x + 1., y, w - 2., 58.),
                if selected { 0xf2f6ff } else { BG },
                4.,
            )
        }
        c.fill(Rect(x + 15., y, w - 30., 1.), LINE, 0.);
        c.hit(row, ("select", k));
        check(c, x + 15., y + 21., selected, ("select", k));
        c.t(
            x + 46.,
            y + 7.,
            owner_x - x - 60.,
            &m.account_label(k),
            13,
            INK,
            true,
        );
        c.hit(
            Rect(x + 44., y + 6., owner_x - x - 60., 25.),
            ("profileSheet", k),
        );
        let plan = &a.contact.plan;
        let plan = if plan.eq_ignore_ascii_case("plus") {
            "Plus"
        } else if plan.is_empty() {
            "—"
        } else {
            plan
        };
        let mut label = plan.to_string();
        if !a.contact.group.is_empty() {
            label.push_str("    ");
            label.push_str(&a.contact.group);
        }
        if !a.contact.tags.is_empty() {
            label.push_str("    ");
            label.push_str(&a.contact.tags.join(" · "));
        }
        c.t(x + 46., y + 28., owner_x - x - 61., &label, 12, SUB, false);
        c.hit(
            Rect(x + 44., y + 30., owner_x - x - 59., 24.),
            ("accountProxy", k),
        );
        if let Some(i) = owner {
            let u = &m.units[i];
            workspace::number(c, Rect(owner_x, y + 18., 23., 23.), u.number);
            c.t(
                owner_x + 29.,
                y + 16.,
                qs[0] - owner_x - 36.,
                &u.profile.name,
                13,
                INK,
                false,
            );
            c.hit(
                Rect(owner_x, y + 9., qs[0] - owner_x - 5., 40.),
                ("options", i),
            );
        } else {
            c.t(
                owner_x,
                y + 16.,
                112.,
                if a.active() { "备用" } else { "未绑定" },
                13,
                SUB,
                false,
            );
        }
        if a.access == Access::Reauthorize
            && state
                .authorizations
                .get(&a.id)
                .and_then(|r| r.label())
                .is_none()
        {
            if let Some(issue) = a.login_issue() {
                let width = status_x - qs[0] - 16.;
                c.t(qs[0], y + 16., width, issue, 12, WARN, false);
            } else {
                for left in qs {
                    c.t(left, y + 16., 48., "—", 13, SUB, false);
                }
            }
            c.t(status_x, y + 16., 78., "重新授权", 12, BLUE, true);
            c.hit(Rect(status_x - 3., y + 9., 76., 40.), ("authFull", k));
            c.tile(
                Rect(right - 78., y + 15., 30., 29.),
                "key",
                ("authFull", k),
                false,
            );
        } else if !a.active()
            || state
                .authorizations
                .get(&a.id)
                .and_then(|r| r.label())
                .is_some()
        {
            quota_pair(
                c,
                Rect(qs[0], y + 10., right - qs[0] - 86., 39.),
                a,
                k,
                state,
                Verification::for_account(m, a, state.tasks),
                at,
            );
        } else {
            for (n, (value, text, hint)) in readings(a, owner.is_some(), at).into_iter().enumerate()
            {
                let left = qs[n];
                let width = qs.get(n + 1).copied().unwrap_or(status_x) - left - 17.;
                let tone = [TONES[0], TONES[1], TAB][n];
                c.t(left, y + 7., 56., &text, 13, INK, true);
                if let Some(v) = value {
                    let bar = (width - 51.).clamp(27., 82.);
                    c.fill(Rect(left + 51., y + 17., bar, 5.), LINE, 2.5);
                    c.fill(
                        Rect(
                            left + 51.,
                            y + 17.,
                            bar * v.clamp(0., 100.) as f32 / 100.,
                            5.,
                        ),
                        tone,
                        2.5,
                    );
                }
                c.t(left, y + 28., width + 10., &hint, 12, SUB, false);
            }
            let (text, color) = if state.tasks.busy(&a.id) {
                ("进行中", BLUE)
            } else if a.low_quality() {
                ("已降智", WARN)
            } else {
                ("已验证", GREEN)
            };
            c.dot(status_x + 4., y + 29., 3.5, color);
            c.t(status_x + 14., y + 16., 59., text, 12, color, true);
            if !state.tasks.busy(&a.id) {
                c.tile(
                    Rect(right - 78., y + 15., 30., 29.),
                    "refresh",
                    ("refreshAccount", k),
                    false,
                );
                if skydive::for_plus(&a.contact.plan) && at < skydive::ENDS_AT {
                    c.hit(
                        Rect(qs[2], y + 5., status_x - qs[2] - 5., 49.),
                        ("refreshOne", k),
                    );
                }
            }
        }
        c.tile(
            Rect(right - 42., y + 15., 30., 29.),
            "more",
            ("more", k),
            false,
        );
    }
    y + height + 3.
}

pub(super) fn choices(
    c: &mut Canvas,
    field: Rect,
    index: usize,
    choices: &crate::app::workbench::LibraryChoices,
) {
    use crate::app::workbench::LibraryChoices;
    let n = choices.labels.len();
    let count = n.min(LibraryChoices::ROWS);
    let pages = n > count;
    let empty = n == 1 && index != 2;
    let width = if index == 2 { field.2 } else { 226. };
    let height = 12. + count as f32 * 34. + if pages || empty { 40. } else { 0. };
    let x = field.0;
    let y = field.1 + field.3 + 5.;
    c.outline(field, BLUE, 8.);
    let panel = Rect(x, y, width, height);
    workspace::menu_surface(c, panel);
    c.hit(panel, ("none", 0));
    c.menu_actions.extend((0..n).map(|i| ("libraryChoice", i)));
    for (row, label) in choices
        .labels
        .iter()
        .skip(choices.first)
        .take(count)
        .enumerate()
    {
        let i = choices.first + row;
        let action = ("libraryChoice", i);
        let r = Rect(x + 5., y + 6. + row as f32 * 34., width - 10., 34.);
        c.hit(r, action);
        let active = choices.selected == i;
        let hover = c.menu_focus.map_or_else(|| c.over(r), |key| key == action);
        if active || hover {
            c.fill(
                r,
                if active || c.pressed == Some(action) {
                    LIGHT
                } else {
                    BG
                },
                6.,
            );
        }
        if hover {
            c.outline(r, 0x89adff, 6.);
        }
        c.t(
            r.0 + 10.,
            r.1 + 4.,
            r.2 - 44.,
            label,
            13,
            if active { BLUE } else { INK },
            active,
        );
        if active {
            c.glyph("check", x + width - 31., r.1 + 10., 15., BLUE);
        }
    }
    let bottom = y + 6. + count as f32 * 34.;
    if empty {
        c.center(
            Rect(x + 8., bottom + 4., width - 16., 34.),
            if index == 0 {
                "暂无分组"
            } else {
                "暂无标签"
            },
            12,
            SUB,
            false,
        );
    } else if pages {
        c.fill(Rect(x + 9., bottom + 3., width - 18., 1.), LINE, 0.);
        if choices.first > 0 {
            c.button(
                Rect(x + 5., bottom + 7., 58., 30.),
                "上一页",
                ("libraryPage", 0),
                4,
            );
        }
        if choices.first + count < n {
            c.button(
                Rect(x + width - 63., bottom + 7., 58., 30.),
                "下一页",
                ("libraryPage", 1),
                4,
            );
        }
        c.center(
            Rect(x + 63., bottom + 7., width - 126., 30.),
            &format!("{}–{} / {n}", choices.first + 1, choices.first + count),
            12,
            SUB,
            false,
        );
    }
}

fn quality_switch(c: &mut Canvas, right: f32, y: f32, room: f32, selected: Option<bool>) {
    let show_keys = room >= 222.;
    let width = if show_keys { 218. } else { 131. };
    let mut x = right - width;
    for (i, label, hint, w) in [
        (1, "降智", "Ctrl+1", if show_keys { 100. } else { 56. }),
        (2, "非降智", "Ctrl+2", if show_keys { 110. } else { 67. }),
    ] {
        let action = ("quality", i);
        let active = selected == Some(i == 1);
        let r = Rect(x, y, w, 34.);
        c.hit(r, action);
        c.fill(
            r,
            if active || c.pressed == Some(action) {
                LIGHT
            } else {
                PAPER
            },
            8.,
        );
        c.outline(r, if active || c.over(r) { BLUE } else { LINE }, 8.);
        let ink = if active { BLUE } else { INK };
        if show_keys {
            c.center(Rect(x + 6., y, w - 59., 34.), label, 13, ink, active);
            c.center(
                Rect(x + w - 55., y + 1., 48., 32.),
                hint,
                11,
                if active { BLUE } else { SUB },
                false,
            );
        } else {
            c.center(r, label, 13, ink, active);
        }
        x += w + 8.;
    }
}

fn partial(c: &Canvas, x: f32, y: f32) {
    c.fill(Rect(x, y, 17., 17.), BLUE | FIXED, 4.);
    c.line(x + 4., y + 8.5, x + 13., y + 8.5, PAPER | FIXED, 2.);
}

fn accounts(c: &mut Canvas, m: &Model, body: Rect, state: &Library<'_>, at: i64) -> f32 {
    let (ids, sel, filter, order, cards) = (
        &state.ids,
        state.selected,
        state.filter,
        state.order,
        state.cards,
    );
    let Rect(l, top, width, _) = body;
    let end = l + width;
    let counts = counts(m, filter);
    let pending = counts.total - counts.verified;
    let fixed = crate::frame::HEIGHT;
    let mut x = l;
    c.fill(Rect(l, fixed + 114., width, 1.), LINE, 0.);
    let tabs = [
        (0, "全部", counts.total, 52.),
        (1, "已绑定", counts.bound, 64.),
        (2, "备用", counts.reserve, 52.),
        (3, "待处理", pending, 64.),
        (5, "即将到期", counts.soon, 80.),
    ];
    let gap = if counts.total > 9999 { 8. } else { 17. };
    for (key, title, n, w) in tabs {
        let w = w + 8. * (n.to_string().len() - 1) as f32;
        workspace::tab(
            c,
            Rect(x, fixed + 69., w, 46.),
            &format!("{title}  {n}"),
            filter.group == key,
            ("filter", key),
        );
        x += w + gap;
    }
    let search_width = (end - x - 152.).clamp(180., 290.);
    let search_x = end - search_width;
    quality_switch(
        c,
        search_x - 12.,
        fixed + 75.,
        search_x - 12. - x,
        filter.low_quality,
    );
    workspace::search_box(
        c,
        Rect(search_x, fixed + 75., search_width, 34.),
        &filter.query,
        "搜索账号、实例、标签或备注",
        ("searchAccounts", 0),
        ("clearAccounts", 0),
    );
    let y = fixed + 134.;
    let group = if filter.group_name.is_empty() {
        "全部分组"
    } else {
        &filter.group_name
    };
    let tag = if filter.tag.is_empty() {
        "全部标签"
    } else {
        &filter.tag
    };
    let sort = match order {
        ResetOrder::Original => "5 小时重置时间",
        ResetOrder::Shortest => "5 小时重置时间 ↑",
        ResetOrder::Longest => "5 小时重置时间 ↓",
    };
    for (i, (dx, w, text)) in [(0., 118., group), (128., 118., tag), (256., 177., sort)]
        .into_iter()
        .enumerate()
    {
        workspace::dropdown(c, Rect(l + dx, y, w, 34.), text, ("libraryField", i));
    }
    if (!ids.is_empty() || m.accounts.is_empty())
        && (!filter.group_name.is_empty()
            || !filter.tag.is_empty()
            || filter.low_quality.is_some()
            || order != ResetOrder::Original
            || filter.group != 0
            || !filter.query.is_empty())
    {
        c.button(Rect(l + 443., y, 58., 34.), "重置", ("clearFilters", 0), 4);
    }
    if sel.is_empty() {
        if cards && !ids.is_empty() {
            let cx = end - 395.;
            check(c, cx, y + 8., false, ("all", 0));
            c.t(cx + 25., y + 4., 50., "全选", 13, INK, false);
            c.hit(Rect(cx + 22., y, 42., 34.), ("all", 0));
        }
        c.button(
            Rect(end - 307., y, 98., 34.),
            "批量任务",
            ("libraryMenu", 0),
            4,
        );
        let modes = Rect(end - 192., y, 192., 34.);
        c.fill(modes, LINE, 8.);
        for (j, icon) in ["grid", "list"].into_iter().enumerate() {
            c.tile(
                Rect(modes.0 + 3. + j as f32 * 35., y + 3., 34., 28.),
                icon,
                ("layout", j),
                !state.details && cards == (j == 0),
            );
        }
        let details = Rect(modes.0 + 74., y + 3., 115., 28.);
        c.hit(details, ("layout", 2));
        if state.details || c.over(details) {
            c.fill(details, if state.details { PAPER } else { LIGHT }, 6.);
        }
        c.center(
            details,
            "用量详情",
            13,
            if state.details { BLUE } else { SUB },
            state.details,
        );
    } else {
        let left = end - 492.;
        let panel = Rect(left, y - 4., 492., 42.);
        c.fill(panel, 0xf2f6ff, 9.);
        c.outline(panel, 0xcbd9ff, 9.);
        if cards {
            check(
                c,
                left + 10.,
                y + 8.,
                ids.iter().all(|j| sel.contains(j)),
                ("all", 0),
            );
            if ids.iter().any(|j| !sel.contains(j)) {
                partial(c, left + 10., y + 8.);
            }
        }
        let start = if cards { 35. } else { 12. };
        c.t(
            left + start,
            y + 4.,
            113. - start,
            &format!("已选 {}", sel.len()),
            13,
            TAB,
            true,
        );
        c.button(
            Rect(left + 114., y, 78., 34.),
            "取消选择",
            ("unselect", 0),
            4,
        );
        c.button(
            Rect(left + 198., y, 83., 34.),
            "批量编辑",
            ("editBatch", 0),
            0,
        );
        c.action(
            Rect(left + 289., y, 92., 34.),
            "history",
            "任务记录",
            ("history", 0),
            false,
        );
        c.action(
            Rect(left + 389., y, 60., 34.),
            "lab",
            "测智",
            ("libraryTest", 0),
            true,
        );
        c.tile(
            Rect(end - 39., y, 34., 34.),
            "more",
            ("libraryMenu", 0),
            false,
        );
    }
    let start = top + 190.;
    if ids.is_empty() {
        let empty = m.accounts.is_empty();
        c.panel(Rect(l, start, width, 259.));
        c.glyph("users", l + width / 2. - 14., start + 39., 28., TAB);
        c.center(
            Rect(l, start + 81., width, 34.),
            if empty {
                "添加第一个 Codex 账号"
            } else {
                "当前筛选条件下没有账号"
            },
            18,
            INK,
            true,
        );
        c.center(
            Rect(l, start + 115., width, 34.),
            if empty {
                "内置浏览器授权   ·   JSON 或本机账号   ·   临时邮箱列表"
            } else {
                "试试其他账号标记、使用状态或标签"
            },
            13,
            SUB,
            false,
        );
        c.action(
            Rect(l + width / 2. - 57., start + 172., 114., 35.),
            if empty { "plus" } else { "refresh" },
            if empty {
                "添加账号"
            } else {
                "清除筛选"
            },
            (if empty { "addSheet" } else { "clearFilters" }, 0),
            true,
        );
        return start + 275.;
    }
    let clip_top = fixed + 190.;
    let available = (c.height - crate::frame::FOOT - clip_top).max(1.);
    let rows = (((available + 16.) / 230.).floor() as usize).max(1);
    let h = if cards {
        (rows as f32 * 230. - 16.).min(available)
    } else {
        available
    };
    c.clip(Rect(l - 1., clip_top - 1., width + 2., h + 2.));
    let index = c.hits.len();
    let bottom = if cards {
        let cw = (width - 32.) / 3.;
        for (j, &k) in ids.iter().enumerate() {
            let x = l + (j % 3) as f32 * (cw + 16.);
            let y = start + (j / 3) as f32 * 230.;
            if y < clip_top + h && y + 214. > clip_top {
                account_card(c, m, state, k, Rect(x, y, cw, 214.), at);
            }
        }
        start + ids.len().div_ceil(3) as f32 * 230. - 16. + available - h
    } else {
        compact(c, m, state, Rect(l, start, width, 0.), at)
    };
    c.pop();
    for (r, _) in &mut c.hits[index..] {
        let bottom = (r.1 + r.3).min(clip_top + h);
        r.1 = r.1.max(clip_top);
        r.3 = (bottom - r.1).max(0.);
    }
    bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_counts_follow_both_labels_and_keep_quality_alternatives_visible() {
        let mut m = Model::fresh();
        m.accounts = (0..5).map(crate::tests::account).collect();
        m.assign(0, Some(0)).unwrap();
        for a in &mut m.accounts[..4] {
            a.contact.tags.push("工作".into());
        }
        m.accounts[1].contact.tags.push("降智".into());
        m.accounts[2].access = Access::Pending;
        let mut filter = LibraryFilter {
            group: 2,
            low_quality: Some(false),
            tag: "工作".into(),
            ..Default::default()
        };
        let n = counts(&m, &filter);
        assert_eq!((n.flagged, n.unflagged), (1, 3));
        assert_eq!((n.total, n.bound, n.reserve, n.waiting), (3, 1, 1, 1));
        filter.low_quality = Some(true);
        let n = counts(&m, &filter);
        assert_eq!((n.flagged, n.unflagged), (1, 3));
        assert_eq!((n.total, n.bound, n.reserve, n.waiting), (1, 0, 1, 0));
        filter.query = " ReMy ".into();
        assert_eq!(counts(&m, &filter).total, 1);
        filter.query = m.units[0].profile.name.clone();
        assert_eq!(counts(&m, &filter).total, 0);
        filter.low_quality = None;
        assert_eq!(counts(&m, &filter).bound, 1);
    }

    #[test]
    fn quota_times_show_remaining_minutes_and_age_of_the_last_reading() {
        let at = now();
        for (delta, label) in [
            (-1, "等待刷新"),
            (0, "等待刷新"),
            (1, "1 分钟后"),
            (60, "1 分钟后"),
            (61, "2 分钟后"),
            (3600, "1 小时后"),
            (3 * 3600 + 27 * 60, "3 小时 27 分后"),
            (86400, "1 天后"),
            (6 * 86400 + 23 * 3600, "6 天 23 小时后"),
        ] {
            assert_eq!(countdown_at(at + delta, at), label);
        }
        assert!(update_time(0, at).is_none());
        assert!(update_time(i64::MAX, at).is_none());
        for (age, label) in [
            (59, "刚刚"),
            (60, "1 分钟前"),
            (3600, "1 小时前"),
            (86400, "1 天前"),
        ] {
            let updated = at - age;
            let display = update_time(updated, at).unwrap();
            assert!(display.starts_with(label));
            let clock = Local
                .timestamp_opt(updated, 0)
                .unwrap()
                .format("%H:%M")
                .to_string();
            assert!(display.contains(&clock));
        }
    }

    #[test]
    fn countdown_order_uses_only_live_five_hour_resets_and_keeps_ties_stable() {
        let mut m = Model::fresh();
        m.accounts = (0..9).map(crate::tests::account).collect();
        let at = now();
        for (k, seconds) in [121, 0, 120, 15, 120, -1, 1, 2, 3].into_iter().enumerate() {
            let q = m.accounts[k].quota.as_mut().unwrap();
            q.hourly_reset_time = Some(at + seconds);
            q.weekly_reset_time = Some(at + 60000 - seconds);
        }
        m.accounts[3].quota.as_mut().unwrap().weekly_percentage = 0;
        m.accounts[6].access = Access::Offline;
        m.accounts[7].quota.as_mut().unwrap().hourly_reset_time = None;
        m.accounts[8].quota = None;
        let ordered = |order, time| {
            let mut ids = [0, 1, 2, 3, 4, 5, 6, 7, 8];
            sort_resets(&mut ids, &m, order, time);
            ids
        };
        assert_eq!(
            ordered(ResetOrder::Original, at),
            [0, 1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!(
            ordered(ResetOrder::Shortest, at),
            [3, 2, 4, 0, 1, 5, 6, 7, 8]
        );
        assert_eq!(
            ordered(ResetOrder::Longest, at),
            [0, 2, 4, 3, 1, 5, 6, 7, 8]
        );
        assert_eq!(
            ordered(ResetOrder::Shortest, at + 15),
            [2, 4, 0, 1, 3, 5, 6, 7, 8]
        );
    }
}
