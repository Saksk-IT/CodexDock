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

fn selector(
    c: &mut Canvas,
    x: f32,
    y: f32,
    action: &'static str,
    selected: usize,
    choices: [(&str, f32); 3],
) {
    let width = choices.iter().map(|(_, w)| w).sum::<f32>() + 6.;
    c.fill(Rect(x, y, width, 33.), BG, 8.);
    let mut x = x + 3.;
    for (key, (label, w)) in choices.into_iter().enumerate() {
        let r = Rect(x, y + 3., w, 27.);
        let active = selected == key;
        c.hit(r, (action, key));
        if active || c.over(r) {
            c.fill(r, if active { PAPER } else { LIGHT }, 6.);
        }
        c.center(r, label, 12, if active { TAB } else { SUB }, active);
        x += w;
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
            Verification::Manual => ("授权已失效", "唤醒和测智已暂停"),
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
    let Rect(l, top, width, _) = body;
    let end = l + width;
    // Only reorder the drawing indices. Selection pruning and pending batch
    // confirmations rely on stable account order, even as reset times change.
    let at = now();
    sort_resets(state.ids, m, state.order, at);
    let sel = state.selected;
    let n = state.ids.len();
    let latest = state.ids.iter().map(|&k| m.accounts[k].updated).max();
    let bottom = accounts(c, m, body, state, at);
    // Keep batch actions reachable after selecting the last row of a long list.
    let scrolled = top < crate::frame::HEIGHT;
    let top = crate::frame::HEIGHT;
    let bar = Rect(l - 32., top, width + 64., 67.);
    c.fill(bar, BG, 0.);
    if scrolled {
        c.fill(Rect(bar.0, top + bar.3 - 1., bar.2, 1.), LINE, 0.);
    }
    c.hit(bar, ("none", 0));
    c.heading(Rect(l, top + 13., 96., 35.), "账号库", 26, INK);
    let mut subtitle = if !sel.is_empty() {
        format!("已选 {} 个", sel.len())
    } else if n == m.accounts.len() {
        format!("共 {n} 个")
    } else {
        format!("显示 {n} / {} 个", m.accounts.len())
    };
    if !sel.is_empty() {
        c.action(
            Rect(l + 164., top + 13., 102., 35.),
            "edit",
            "批量编辑",
            ("editBatch", 0),
            false,
        );
    }
    if let Some(time) = latest.and_then(|t| update_time(t, at)) {
        subtitle.push_str(&format!("    ·    最近更新  {time}"));
    }
    let actions = end - 445.;
    c.t(
        l + 94.,
        top + 17.,
        if sel.is_empty() {
            actions - l - 325.
        } else {
            68.
        },
        &subtitle,
        12,
        SUB,
        false,
    );
    c.action(
        Rect(actions - 222., top + 13., 103., 35.),
        "history",
        "测试记录",
        ("history", 0),
        false,
    );
    c.action(
        Rect(actions - 111., top + 13., 103., 35.),
        "lab",
        "批量测智",
        ("libraryTest", 0),
        !sel.is_empty(),
    );
    if sel.is_empty() {
        c.action(
            Rect(end - 445., top + 13., 103., 35.),
            "upload",
            "导入",
            ("importSheet", 0),
            false,
        );
    } else {
        c.action(
            Rect(end - 445., top + 13., 103., 35.),
            "bin",
            "删除所选",
            ("remove", 0),
            false,
        )
    }
    c.action(
        Rect(end - 224., top + 13., 113., 35.),
        "refresh",
        if sel.is_empty() {
            "刷新验证"
        } else {
            "验证所选"
        },
        ("refresh", 0),
        false,
    );
    c.action(
        Rect(end - 335., top + 13., 103., 35.),
        "export",
        "导出",
        ("exportSheet", 0),
        false,
    );
    c.action(
        Rect(end - 103., top + 13., 103., 35.),
        "plus",
        "添加账号",
        ("addSheet", 0),
        sel.is_empty(),
    );
    bottom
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
    let height = 41. + 59. * state.ids.len() as f32;
    c.panel(Rect(x, y, w, height));
    c.fill(Rect(x + 1., y + 1., w - 2., 39.), 0xf5f7fb, 10.);
    c.fill(Rect(x + 1., y + 25., w - 2., 15.), 0xf5f7fb, 0.);
    check(
        c,
        x + 15.,
        y + 12.,
        state.ids.iter().all(|k| state.selected.contains(k)),
        ("all", 0),
    );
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
        let y = y + 41. + j as f32 * 59.;
        if y > c.height || y + 59. < crate::frame::HEIGHT {
            continue;
        }
        let a = &m.accounts[k];
        let owner = m.identity_owner(k);
        let row = Rect(x + 1., y, w - 2., 58.);
        let selected = state.selected.contains(&k);
        if selected || c.over(row) {
            c.fill(row, if selected { 0xf2f6ff } else { BG }, 4.)
        }
        c.fill(Rect(x + 1., y, w - 2., 1.), LINE, 0.);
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
        let label = if a.contact.tags.is_empty() {
            plan.to_string()
        } else {
            format!("{plan}    {}", a.contact.tags.join(" · "))
        };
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
        if !a.active()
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

pub(super) fn filters(c: &mut Canvas, d: &crate::app::workbench::FilterDraft) {
    let (x, y) = box_head(c, 600., 590., "筛选与排序");
    let left = x + 152.;
    let label = |i: usize, j: usize| -> &str {
        match (i, j) {
            (0, 0) => "全部分组",
            (1, 0) => "全部标签",
            _ => &d.choices[i][j],
        }
    };
    for (i, title) in ["分组", "标签", "账号标记", "排序依据"]
        .into_iter()
        .enumerate()
    {
        let top = y + 98. + i as f32 * 64.;
        c.t(x + 28., top + 5., 112., title, 14, INK, false);
        let field = Rect(left, top, 420., 37.);
        let interactive = i < d.choices.len();
        let active = interactive && (c.over(field) || d.menu.is_some_and(|(row, _)| row == i));
        c.outline(field, if active { TAB } else { LINE }, 8.);
        let text = if interactive {
            c.hit(field, ("labelMenu", i));
            c.center(Rect(left + 384., top, 35., 34.), "⌄", 15, SUB, false);
            label(i, d.selected[i])
        } else {
            "5 小时额度重置时间"
        };
        c.t(left + 12., top + 5., 365., text, 13, INK, false);
    }
    selector(
        c,
        left,
        y + 353.,
        "draftOrder",
        match d.order {
            ResetOrder::Shortest => 0,
            ResetOrder::Longest => 1,
            ResetOrder::Original => 2,
        },
        [("最短优先", 138.), ("最长优先", 138.), ("默认顺序", 138.)],
    );
    c.t(
        x + 28.,
        y + 442.,
        545.,
        "切换筛选将清空勾选。全选仅包含筛选后可见的账号。",
        13,
        SUB,
        false,
    );
    c.fill(Rect(x + 1., y + 522., 598., 1.), LINE, 0.);
    c.button(
        Rect(x + 20., y + 538., 88., 36.),
        "重置",
        ("resetDraft", 0),
        4,
    );
    c.button(Rect(x + 365., y + 538., 76., 36.), "取消", ("back", 0), 0);
    c.button(
        Rect(x + 451., y + 538., 125., 36.),
        "应用筛选",
        ("applyFilters", 0),
        1,
    );
    if let Some((i, start)) = d.menu {
        c.hit(
            Rect(-c.left, 0., WIDTH + 2. * c.left, c.height),
            ("closeLabels", 0),
        );
        let top = y + 139. + i as f32 * 64.;
        let count = d.choices[i].len();
        let rows = (count - start).min(5);
        let bottom = top + 5. + rows as f32 * 34.;
        c.panel(Rect(
            left,
            top,
            420.,
            bottom - top + if count > 5 { 43. } else { 5. },
        ));
        for n in 0..rows {
            let j = start + n;
            let r = Rect(left + 5., top + 5. + n as f32 * 34., 410., 34.);
            let active = d.selected[i] == j;
            c.hit(r, ("labelChoice", j));
            if active || c.over(r) {
                c.fill(r, if active { LIGHT } else { BG }, 6.);
            }
            c.t(
                left + 13.,
                r.1 + 4.,
                392.,
                label(i, j),
                13,
                if active { TAB } else { INK },
                active,
            );
        }
        if start > 0 {
            c.button(
                Rect(left + 6., bottom, 90., 34.),
                "上一页",
                ("labelPage", start.saturating_sub(5)),
                4,
            );
        }
        if start + rows < count {
            c.button(
                Rect(left + 324., bottom, 90., 34.),
                "下一页",
                ("labelPage", start + rows),
                4,
            );
        }
    }
}

fn accounts(c: &mut Canvas, m: &Model, body: Rect, state: Library<'_>, at: i64) -> f32 {
    let Library {
        ref ids,
        tasks,
        selected: sel,
        filter,
        order,
        cards,
        ..
    } = state;
    let Rect(l, top, width, _) = body;
    let end = l + width;
    let counts = counts(m, filter);
    let pending = counts.total - counts.verified;
    let errors = pending - counts.waiting - counts.retry;
    c.fill(Rect(l, top + 114., width, 1.), LINE, 0.);
    let mut x = l;
    for (key, title, n, w) in [
        (0, "全部", counts.total, 54.),
        (1, "已绑定", counts.bound, 73.),
        (2, "备用", counts.reserve, 60.),
        (3, "待处理", pending, 78.),
        (5, "即将到期", counts.soon, 94.),
    ] {
        workspace::tab(
            c,
            Rect(x, top + 69., w, 46.),
            &format!("{title}  {n}"),
            filter.group == key,
            ("filter", key),
        );
        x += w + 19.;
    }
    c.action(
        Rect(end - 427., top + 74., 125., 35.),
        "sort",
        if filter.group_name.is_empty() {
            "筛选与排序"
        } else {
            &filter.group_name
        },
        ("libraryFilters", 0),
        false,
    );
    workspace::search_box(
        c,
        Rect(end - 290., top + 74., 290., 35.),
        &filter.query,
        "搜索账号、实例、标签或备注",
        ("searchAccounts", 0),
        ("clearAccounts", 0),
    );
    let y = top + 133.;
    let all = !ids.is_empty() && ids.iter().all(|k| sel.contains(k));
    check(c, l + 4., y + 8., all, ("all", 0));
    c.t(l + 28., y + 3., 38., "全选", 13, INK, false);
    c.hit(Rect(l + 25., y, 38., 33.), ("all", 0));
    let tags = Rect(l + 74., y, 113., 33.);
    c.fill(tags, PAPER, 7.);
    c.outline(tags, if c.over(tags) { TAB } else { LINE }, 7.);
    c.hit(tags, ("tags", 0));
    c.t(
        tags.0 + 11.,
        y + 3.,
        78.,
        if filter.tag.is_empty() {
            "全部标签"
        } else {
            &filter.tag
        },
        13,
        if filter.tag.is_empty() { INK } else { TAB },
        false,
    );
    c.center(Rect(tags.0 + 86., y + 1., 18., 27.), "⌄", 15, SUB, false);
    selector(
        c,
        l + 201.,
        y,
        "quality",
        match filter.low_quality {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        },
        [
            ("全部标记", 69.),
            (&format!("降智 {}", counts.flagged), 67.),
            (&format!("非降智 {}", counts.unflagged), 83.),
        ],
    );
    c.glyph("sort", l + 446., y + 9., 15., SUB);
    c.t(l + 468., y + 3., 79., "5 小时倒计时", 12, INK, false);
    selector(
        c,
        l + 551.,
        y,
        "resetOrder",
        order as usize,
        [("默认", 49.), ("最短优先", 70.), ("最长优先", 70.)],
    );
    c.button(
        Rect(end - 191., y, 103., 33.),
        if state.details {
            "收起详情"
        } else {
            "详细列表"
        },
        ("layout", if state.details { 1 } else { 2 }),
        4,
    );
    c.fill(Rect(end - 74., y, 74., 34.), LINE, 8.);
    for (j, icon) in ["grid", "list"].into_iter().enumerate() {
        c.tile(
            Rect(end - 71. + j as f32 * 34., y + 3., 34., 28.),
            icon,
            ("layout", j),
            !state.details && cards == (j == 0),
        );
    }
    let mut start = top + 190.;
    if state.details {
        c.panel(Rect(l, start, width, 50.));
        for (dx, label, n, ink) in [
            (17., "验证通过", counts.verified, GREEN),
            (156., "需要重新授权", errors, WARN),
            (317., "待首次授权", counts.waiting, TAB),
            (474., "待刷新验证", counts.retry, TAB),
        ] {
            c.dot(l + dx + 4., start + 25., 3.5, ink);
            c.t(
                l + dx + 15.,
                start + 12.,
                124.,
                &format!("{label}  {n}"),
                13,
                ink,
                false,
            );
        }
        if pending > 0 {
            c.button(
                Rect(end - 146., start + 8., 130., 34.),
                &format!("待处理（{pending}）"),
                ("filter", 3),
                3,
            );
        }
        start += 62.;
    }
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
            (if empty { "add" } else { "clearFilters" }, 0),
            true,
        );
        return start + 275.;
    }
    if cards {
        let cw = (width - 32.) / 3.;
        for (j, &k) in ids.iter().enumerate() {
            let x = l + (j % 3) as f32 * (cw + 16.);
            let y = start + (j / 3) as f32 * 230.;
            if y <= c.height && y + 214. >= crate::frame::HEIGHT {
                account_card(c, m, &state, k, Rect(x, y, cw, 214.), at);
            }
        }
        return start + ids.len().div_ceil(3) as f32 * 230. + 2.;
    }
    if !state.details {
        return compact(c, m, &state, Rect(l, start, width, 0.), at);
    }
    let base = 69.;
    let mut height = 0.;
    let rows = ids
        .chunks(1)
        .map(|ids| {
            let extra = ids
                .iter()
                .map(|&k| skydive_height(&m.accounts[k]))
                .fold(0., f32::max);
            let y = start + height;
            height += base + extra;
            (y, extra)
        })
        .collect::<Vec<_>>();
    c.panel(Rect(l, start, width, height));
    for (j, &k) in ids.iter().enumerate() {
        let x = l;
        let (y, extra) = rows[j];
        if y > c.height || y + base + extra < crate::frame::HEIGHT {
            continue;
        }
        let a = &m.accounts[k];
        let status = Verification::for_account(m, a, tasks);
        let selected = sel.contains(&k);
        let r = Rect(x, y, width, base + extra);
        if j > 0 {
            c.fill(Rect(l, y, width, 1.), LINE, 0.)
        }
        if selected {
            c.fill(Rect(l + 1., y + 1., width - 2., 67. + extra), 0xf5f8ff, 9.)
        }
        c.hit(r, ("select", k));
        let edt = end;
        let ey = y + 21.;
        let proxy = Rect(edt - 90., ey, 27., 26.);
        c.tile(proxy, "globe", ("accountProxy", k), false);
        if m.account_proxy(k).is_some() {
            c.dot(
                proxy.0 + 21.,
                ey + 6.,
                3.,
                if a.proxy.is_some() { BLUE } else { GREEN },
            );
        }
        c.tile(
            Rect(edt - 63., ey, 27., 26.),
            "edit",
            ("profileSheet", k),
            false,
        );
        c.tile(Rect(edt - 36., ey, 27., 26.), "more", ("more", k), false);
        let dy = -5.;
        check(c, x + 16., y + 17. + dy, selected, ("select", k));
        let email = m.account_label(k);
        let name_w = width * 0.31 - 48.;
        c.t(x + 41., y + 13. + dy, name_w, &email, 13, INK, false);
        c.hit(Rect(x + 39., y + 13. + dy, name_w, 26.), ("more", k));
        let updated = update_time(a.updated, at)
            .map(|time| format!("额度更新  {time}"))
            .unwrap_or_else(|| "额度尚未更新".into());
        let split = x + width * 0.34;
        assignment(c, m, k, x + 15., y + 35., width * 0.34 - 118.);
        credit(c, k, a, split - 16., y + 35., false, status);
        plan_line(
            c,
            Rect(split, y + if a.active() { 5. } else { 12. }, 166., 43.),
            a,
            false,
        );
        if a.active() {
            c.t(split, y + 42., 166., &updated, 11, SUB, false);
        }
        let qx = split + 177.;
        quota_pair(
            c,
            Rect(
                qx,
                y + if a.active() { 6. } else { 16. },
                end - qx - 101.,
                if a.active() { 59. } else { 37. },
            ),
            a,
            k,
            &state,
            status,
            at,
        );
        if extra > 0. {
            skydive_meter(
                c,
                Rect(qx, y + 65., end - qx - 101., extra),
                a,
                k,
                tasks,
                at,
            );
        }
    }
    start + height + 16.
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
