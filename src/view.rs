use crate::{
    app::{App, Operation, Popup},
    model::*,
    paint::*,
    tasks::{Kind, KindLabel, Tasks},
    upstream::InstanceLaunchMode,
};
use chrono::{Local, TimeZone};
use codexdock_core::skydive;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verification {
    Manual,
    NextCheck,
    Retry,
    Queued,
    Running,
}
impl Verification {
    fn for_account(m: &Model, a: &Account, tasks: &Tasks) -> Self {
        if !a.access.retryable() {
            return Self::Manual;
        }
        for kind in [Kind::Refresh, Kind::Verify] {
            if let Some((_, running)) = tasks.list(kind).find(|(id, _)| *id == a.id) {
                return if running { Self::Running } else { Self::Queued };
            }
        }
        if m.auto_refresh_group(a).is_none() {
            Self::Manual
        } else if a.access == Access::Imported {
            Self::NextCheck
        } else {
            Self::Retry
        }
    }
    fn busy(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
    fn label(self, a: &Account) -> &'static str {
        match self {
            Self::Manual => a.access.text(),
            Self::NextCheck => "下次刷新账号池时自动验证",
            Self::Retry => "刷新失败 · 等待自动重试",
            Self::Queued => "刷新验证已排队",
            Self::Running => "正在刷新验证",
        }
    }
}

fn refresh_summary(m: &Model) -> String {
    let label = |seconds| match seconds {
        0 => "手动".to_owned(),
        n => format!("{n} 秒"),
    };
    format!(
        "账号池 {}  ·  运行中 {}",
        label(m.refresh),
        label(m.running_interval())
    )
}

fn retry_countdown(a: &Account, t: i64) -> String {
    let Some(retry) = a.retry.filter(|r| r.at > t) else {
        return "账号空闲后自动重试".into();
    };
    let seconds = retry.at - t;
    let delay = if seconds < 60 {
        format!("{seconds} 秒")
    } else if seconds % 60 == 0 {
        format!("{} 分钟", seconds / 60)
    } else {
        format!("{} 分 {} 秒", seconds / 60, seconds % 60)
    };
    format!("已连续失败 {} 次，{delay}后自动重试", retry.failures)
}

pub fn date(t: Option<i64>) -> String {
    t.and_then(|t| Local.timestamp_opt(t, 0).single())
        .map(
            |time| match (time.date_naive() - Local::now().date_naive()).num_days() {
                0 => time.format("今天 %H:%M").to_string(),
                1 => time.format("明天 %H:%M").to_string(),
                _ => time.format("%m/%d %H:%M").to_string(),
            },
        )
        .unwrap_or("未提供".into())
}
fn countdown(t: Option<i64>) -> String {
    t.map(|t| countdown_at(t, now())).unwrap_or_default()
}
use codexdock_core::workbench::countdown_at;
fn tokens(v: Option<u64>) -> String {
    match v {
        None => "—".into(),
        Some(x) if x >= 1000000 => format!("{:.2}M", x as f64 / 1e6),
        Some(x) if x >= 1000 => format!("{:.1}K", x as f64 / 1000.),
        Some(x) => x.to_string(),
    }
}
fn quota(a: Option<&Account>, w: bool) -> (String, Option<i64>, Option<i32>) {
    if let Some((account, (v, t))) = a
        .filter(|a| a.active())
        .and_then(|a| a.limit(w).map(|l| (a, l)))
    {
        let value = account
            .remaining(w)
            .map(|p| p.0)
            .filter(|f| f.floor() == f64::from(v))
            .unwrap_or(f64::from(v));
        (
            crate::diagnostics::recovery::Percent(Some(value)).to_string(),
            t,
            Some(v),
        )
    } else {
        ("—".to_string(), None, None)
    }
}
const AMBER: u32 = 0xa65312;
/// Text and bar colors for a remaining percentage.
fn level(v: Option<i32>) -> (u32, u32) {
    match v {
        None => (SUB, LINE),
        Some(..=19) => (RED, RED),
        Some(20..=49) => (AMBER, 0xe0913a),
        Some(_) => (GREEN, 0x22a37f),
    }
}
/// How a free account fits the switcher, most usable first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Fit {
    /// Meets the instance's rule; the first one is recommended.
    Ready,
    /// Login needs to be checked again while switching.
    Verify,
    /// Usable, but outside the rule (stale data, below threshold, …).
    Manual,
    LowQuality,
    /// A quota window is exhausted.
    Spent,
}
pub(crate) fn fit(a: &Account, ready: bool) -> Fit {
    if a.access.retryable() {
        Fit::Verify
    } else if [false, true]
        .into_iter()
        .any(|w| a.remaining(w).is_some_and(|v| v.0 <= 0.))
    {
        Fit::Spent
    } else if a.low_quality() {
        Fit::LowQuality
    } else if ready {
        Fit::Ready
    } else {
        Fit::Manual
    }
}
/// Why a usable account is not offered by the rule.
fn manual_reason(a: &Account, rule: &Rule) -> (&'static str, u32, u32) {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let limits = [false, true].map(|w| a.remaining(w));
    if a.allowed == Some(false) {
        ("请求受限", RED, 0xffeeee)
    } else if !a.contact.until.is_empty() && a.contact.until < today {
        ("已过期", RED, 0xffeeee)
    } else if limits.iter().any(Option::is_none) {
        ("额度未知", SUB, BG)
    } else if !(0..=600).contains(&(now() - a.updated))
        || limits
            .iter()
            .flatten()
            .any(|(_, t)| t.is_some_and(|t| t <= now()))
    {
        ("需要刷新", AMBER, 0xfff3e6)
    } else if limits[0].is_some_and(|v| v.0 <= f64::from(rule.hourly))
        || limits[1].is_some_and(|v| v.0 <= f64::from(rule.weekly))
    {
        ("低于阈值", AMBER, 0xfff3e6)
    } else {
        ("手动选择", SUB, BG)
    }
}
fn mark(c: &Canvas, x: f32, y: f32, n: i32, sz: f32) {
    c.fill(Rect(x, y, sz, sz), TONES[tone(n)] | FIXED, sz * 0.27);
    c.center(
        Rect(x, y, sz, sz),
        &format!("{n:02}"),
        (sz * 0.46) as u32,
        PAPER | FIXED,
        true,
    )
}
pub(crate) fn check(c: &mut Canvas, x: f32, y: f32, yes: bool, act: Action) {
    let r = Rect(x, y, 17., 17.);
    c.hit(Rect(x - 5., y - 5., 28., 28.), act);
    c.fill(r, if yes { BLUE | FIXED } else { PAPER }, 4.);
    c.outline(r, if yes { BLUE } else { 0x9baac1 }, 4.);
    if yes {
        c.line(x + 3., y + 8., x + 7., y + 12., PAPER | FIXED, 2.);
        c.line(x + 7., y + 12., x + 14., y + 5., PAPER | FIXED, 2.)
    }
}
fn skydive_height(a: &Account) -> f32 {
    if a.active() && skydive::for_plus(&a.contact.plan) {
        52.
    } else {
        0.
    }
}

fn skydive_meter(c: &mut Canvas, r: Rect, a: &Account, k: usize, tasks: &Tasks, at: i64) {
    let Rect(x, y, w, h) = r;
    let status = skydive::status(
        a.skydive.is_some(),
        a.skydive.as_ref().and_then(|t| t.reset_at),
        skydive::ENDS_AT,
        at,
    );
    c.fill(Rect(x, y, w, 1.), LINE, 0.);
    let top = y + if status.is_some() { (h - 26.) / 2. } else { 2. };
    c.t(x, top, 87., "Skydive 剩余", 12, INK, true);
    // Use the account index even in a sorted library or a bound instance.
    // A refresh rechecks the login and uses the same route as the normal limits.
    let open = at < skydive::ENDS_AT;
    let line = if open { w - 30. } else { w };
    if open {
        let button = Rect(x + w - 26., top, 26., 26.);
        if tasks.busy(&a.id) {
            c.hit(button, ("none", 0));
            c.glyph("clock", button.0 + 5., top + 5., 16., SUB);
        } else {
            c.tile(button, "refresh", ("refreshOne", k), false);
        }
    }
    if let Some(status) = status {
        let label = if open && tasks.contains(Kind::Refresh, &a.id) {
            "正在刷新额度"
        } else {
            status
        };
        c.right(x + 90., top, line - 90., label, 12, SUB, false);
        return;
    }
    let Some(trial) = &a.skydive else { return };
    let p = trial.remaining;
    let color = if p <= 10. { RED } else { TONES[0] };
    let hints = skydive::hints(p, trial.exhausted, trial.will_reset);
    let percent = if hints.percent.is_empty() {
        format!("{}%", (p * 100.).round() / 100.)
    } else {
        hints.percent.to_owned()
    };
    let estimate = if hints.estimate.is_empty() {
        format!("约 {} 分钟", trial.minutes)
    } else {
        hints.estimate.to_owned()
    };
    c.t(x + 88., top, 58., &percent, 14, color, true);
    c.right(x + line - 78., top, 78., &estimate, 12, INK, false);
    let bar = line - 230.;
    if bar > 10. {
        c.fill(Rect(x + 148., top + 10., bar, 6.), LINE, 3.);
        c.fill(
            Rect(
                x + 148.,
                top + 10.,
                bar * p.clamp(0., 100.) as f32 / 100.,
                6.,
            ),
            color,
            3.,
        );
    }
    if let Some(t) = trial.reset_at {
        c.t(
            x,
            y + 22.,
            124.,
            &format!("{} 重置", date(Some(t))),
            11,
            SUB,
            false,
        );
        c.right(
            x + 124.,
            y + 22.,
            w - 124.,
            &countdown_at(t, at),
            11,
            SUB,
            false,
        );
    } else {
        c.t(x, y + 22., w, hints.reset, 11, SUB, false);
    }
}

#[path = "workspace.rs"]
pub(crate) mod workspace;
fn plan(a: &Account) -> String {
    let plan = if a.contact.plan.is_empty() {
        "套餐未同步"
    } else {
        &a.contact.plan
    };
    if a.contact.until.is_empty() {
        plan.into()
    } else {
        format!("{plan} · {} 到期", a.contact.until)
    }
}
#[path = "activity.rs"]
mod activity;
#[path = "automation.rs"]
mod automation;
#[path = "inspector.rs"]
mod inspector;
#[path = "library.rs"]
mod library;
#[path = "unit_editor.rs"]
mod unit_editor;
fn box_head(c: &mut Canvas, w: f32, h: f32, title: &str) -> (f32, f32) {
    let x = (WIDTH - w) / 2.;
    let y = (c.height - h) / 2.;
    c.panel(Rect(x, y, w, h));
    c.t(x + 25., y + 22., w - 100., title, 20, INK, true);
    c.tile(
        Rect(x + w - 54., y + 20., 32., 32.),
        "close",
        ("back", 0),
        false,
    );
    c.line(x + 1., y + 65., x + w - 1., y + 65., LINE, 1.);
    (x, y)
}
fn choice_dot(c: &Canvas, x: f32, y: f32, on: bool) {
    c.dot(x, y, 7.5, if on { BLUE } else { 0x9eabc4 });
    c.dot(x, y, if on { 3. } else { 6. }, PAPER);
}
fn switcher(
    c: &mut Canvas,
    m: &Model,
    picker: Popup,
    offset: f32,
    selected: Option<usize>,
    operations: &std::collections::HashMap<String, Operation>,
    tasks: &Tasks,
) -> f32 {
    let (Popup::Pick(i) | Popup::PickDetails(i)) = picker else {
        unreachable!()
    };
    let reserved = |k: usize| operations.values().any(|op| op.reserves(&m.accounts[k].id));
    let current = m.account(i);
    let owner = m.identity_owners();
    let mut available = Vec::new();
    let mut unavailable = Vec::new();
    for (k, a) in m.accounts.iter().enumerate() {
        if current == Some(k) {
            continue;
        }
        if a.can_verify() && !reserved(k) && owner(k).is_none_or(|owner| owner == i) {
            available.push(k)
        } else {
            unavailable.push(k)
        }
    }
    let ready: std::collections::HashSet<_> = m
        .available(i)
        .into_iter()
        .filter(|&k| !tasks.busy(&m.accounts[k].id))
        .collect();
    let rule = m.rule(i);
    available.sort_by(|&a, &b| {
        fit(&m.accounts[a], ready.contains(&a))
            .cmp(&fit(&m.accounts[b], ready.contains(&b)))
            .then_with(|| m.accounts[a].recommendation_order(&m.accounts[b]))
    });
    let fits: Vec<_> = available
        .iter()
        .map(|&k| fit(&m.accounts[k], ready.contains(&k)))
        .collect();
    let recommended = fits
        .first()
        .filter(|&&f| f == Fit::Ready)
        .map(|_| available[0]);
    // Until the user clicks a row, the recommended account is preselected.
    let selected = selected.filter(|k| available.contains(k)).or(recommended);
    if matches!(picker, Popup::Pick(_)) && c.height >= 610. {
        let h = (c.height - 24.).min(640.);
        let r = inspector::head(c, 750., h, "切换账号");
        let (l, y) = (r.0 + 26., r.1);
        let u = &m.units[i];
        workspace::number(c, Rect(l, y + 92., 29., 29.), u.number);
        c.t(l + 39., y + 92., 112., &u.profile.name, 14, INK, true);
        c.t(
            l + 155.,
            y + 92.,
            350.,
            &current
                .map(|j| m.account_label(j))
                .unwrap_or_else(|| "未绑定".into()),
            14,
            SUB,
            false,
        );
        let (pct, _, _) = quota(current.map(|j| &m.accounts[j]), false);
        c.badge(
            Rect(l + 560., y + 94., 138., 25.),
            &format!("5 小时剩余 {pct}"),
            BLUE,
            LIGHT,
        );
        c.fill(Rect(r.0 + 1., y + 144., 748., 1.), LINE, 0.);
        c.t(l, y + 160., 78., "备用账号", 16, INK, true);
        c.t(
            l + 80.,
            y + 161.,
            150.,
            &format!("{} 个", available.len()),
            13,
            SUB,
            false,
        );
        c.tile(
            Rect(l + 436., y + 157., 34., 34.),
            "refresh",
            ("pickRefresh", 0),
            false,
        );
        c.button(
            Rect(l + 482., y + 155., 216., 36.),
            "推荐顺序  ·  查看详细额度",
            ("pickDetails", 0),
            0,
        );
        for (x, t) in [
            (34., "账号"),
            (305., "5 小时剩余"),
            (436., "本周剩余"),
            (568., "可用状态"),
        ] {
            c.t(l + x, y + 207., 118., t, 13, SUB, true);
        }
        let top = y + 238.;
        let height = h - 409.;
        let step = (height / available.len().clamp(4, 6) as f32).min(57.);
        let content = available.len() as f32 * step;
        let max = (content - height).max(0.);
        let offset = offset.clamp(0., max);
        let area = Rect(l - 2., top, 702., height);
        if available.is_empty() {
            c.center(
                area,
                "暂无可切换的账号，可在详细列表查看占用原因",
                14,
                SUB,
                false,
            );
        }
        c.clip(area);
        for (n, (&k, &f)) in available.iter().zip(&fits).enumerate() {
            let yy = top + n as f32 * step - offset;
            let start = yy.max(top);
            let end = (yy + step).min(top + height);
            if end <= start {
                continue;
            }
            let row = Rect(l, yy + 1., 698., step - 3.);
            let on = Some(k) == selected;
            let mid = yy + step / 2.;
            if on || c.over(row) {
                c.fill(row, if on { LIGHT } else { BG }, 8.);
                if on {
                    c.outline(row, 0xb5c8ff, 8.);
                }
            } else {
                c.fill(Rect(l + 10., yy + step - 1., 677., 1.), LINE, 0.);
            }
            choice_dot(c, l + 18., mid, on);
            c.hit(Rect(l, start, 698., end - start), ("candidate", k));
            let a = &m.accounts[k];
            c.t(l + 35., mid - 14., 263., &m.account_label(k), 14, INK, on);
            for (x, week) in [(305., false), (436., true)] {
                let (s, _, v) = quota(Some(a), week);
                c.t(l + x, mid - 14., 52., &s, 14, INK, true);
                c.fill(Rect(l + x + 47., mid - 2., 60., 4.), LINE, 2.);
                if let Some(q) = v.filter(|v| *v > 0) {
                    c.fill(
                        Rect(l + x + 47., mid - 2., 0.6 * q.min(100) as f32, 4.),
                        if week { 0x6547de } else { 0x00877e },
                        2.,
                    );
                }
            }
            let (text, fg, bg) = match f {
                Fit::Ready if recommended == Some(k) => ("推荐", GREEN, 0xe5f6ef),
                Fit::Ready => ("可用", SUB, BG),
                Fit::Verify => ("切换时验证", AMBER, 0xfff3e6),
                Fit::Manual => manual_reason(a, rule),
                Fit::LowQuality => ("降智 · 仅手动", AMBER, 0xfff3e6),
                Fit::Spent => ("额度已用完", RED, 0xffeeee),
            };
            c.badge(
                Rect(
                    l + 568.,
                    mid - 11.,
                    (22. + 12. * text.chars().count() as f32).min(127.),
                    22.,
                ),
                text,
                fg,
                bg,
            );
        }
        c.pop();
        if max > 0. {
            let thumb = (height * height / content).max(18.);
            c.fill(
                Rect(l + 704., top + (height - thumb) * offset / max, 4., thumb),
                LINE,
                2.,
            );
        }
        c.t(
            l,
            y + h - 157.,
            690.,
            if u.profile.last_pid.is_some() {
                "请先保存工作。切换会关闭当前窗口并重新启动，继续保留本地会话。"
            } else {
                "切换前会重新核对账号身份和可用额度，保留本地会话。"
            },
            14,
            INK,
            false,
        );
        c.t(
            l,
            y + h - 126.,
            690.,
            &format!(
                "另有 {} 个账号不可选。核验未通过时不更改原绑定。",
                unavailable.len()
            ),
            13,
            AMBER,
            false,
        );
        if available.is_empty() {
            inspector::footer(c, r, "取消", "添加账号", ("add", 0), false);
        } else if let Some(k) = selected.filter(|k| available.contains(k)) {
            inspector::footer(
                c,
                r,
                "取消",
                if u.profile.last_pid.is_some() {
                    "切换并重启"
                } else {
                    "确认选择"
                },
                ("choose", i * 100000 + k),
                false,
            );
        } else {
            inspector::footer(c, r, "", "取消", ("back", 0), false);
        }
        return max;
    }
    let spent = fits.iter().filter(|&&f| f == Fit::Spent).count();
    let usable = fits.iter().filter(|&&f| f == Fit::Ready).count();
    // Exhausted accounts sit under their own heading at the end of the list.
    let divider = if spent > 0 && spent < available.len() {
        30.
    } else {
        0.
    };
    let row_y = |index: usize| {
        index as f32 * 71.
            + if fits[index] == Fit::Spent {
                divider
            } else {
                0.
            }
    };
    let content =
        available.len().max(1) as f32 * 71. + divider + unavailable.len().div_ceil(3) as f32 * 36.;
    let h = (content + 292.).max(385.).min(c.height - 44.);
    let x = (WIDTH - 640.) / 2.;
    let y = (c.height - h) * 0.5;
    let u = &m.units[i];
    let l = x + 22.;
    c.panel(Rect(x, y, 640., h));
    c.t(
        l,
        y + 25.,
        524.,
        &format!("切换账号　实例 {:02}", u.number),
        18,
        INK,
        true,
    );
    c.tile(
        Rect(x + 586., y + 22., 32., 32.),
        "close",
        ("back", 0),
        false,
    );
    c.fill(Rect(l, y + 70., 596., 95.), BG, 11.);
    mark(c, l + 15., y + 83., u.number, 24.);
    c.t(l + 45., y + 82., 145., &u.profile.name, 13, INK, true);
    let account = current.map(|k| &m.accounts[k]);
    let stamp = account
        .filter(|a| a.updated > 0)
        .and_then(|a| Local.timestamp_opt(a.updated, 0).single())
        .map(|v| v.format("刷新于 %H:%M:%S").to_string())
        .unwrap_or_else(|| "当前账号".to_owned());
    c.right(l + 168., y + 82., 136., &stamp, 12, SUB, false);
    c.t(
        l + 15.,
        y + 110.,
        292.,
        &current
            .map(|k| m.account_label(k))
            .unwrap_or_else(|| "未登录".to_owned()),
        13,
        INK,
        false,
    );
    c.t(
        l + 15.,
        y + 131.,
        292.,
        &account.map(plan).unwrap_or_default(),
        12,
        SUB,
        false,
    );
    for (n, &color) in TONES.iter().take(2).enumerate() {
        let xx = l + 321. + 136. * n as f32;
        let (s, time, value) = quota(account, n == 1);
        c.t(
            xx,
            y + 90.,
            68.,
            if n == 0 { "5 小时" } else { "周额度" },
            12,
            INK,
            false,
        );
        c.right(xx + 64., y + 90., 59., &s, 14, INK, true);
        c.fill(Rect(xx, y + 118., 123., 4.), LINE, 2.);
        if let Some(value) = value {
            c.fill(Rect(xx, y + 118., 1.23 * value as f32, 4.), color, 2.)
        }
        let label = if time.is_some() {
            format!("{} 重置", date(time))
        } else if value.is_some() {
            "尚未起算".into()
        } else {
            "暂无数据".into()
        };
        c.t(xx, y + 120., 123., &label, 11, SUB, false);
    }
    c.t(
        l,
        y + 184.,
        130.,
        &format!("空闲账号（{}）", available.len()),
        14,
        INK,
        true,
    );
    if !available.is_empty() {
        let mut summary = vec![if usable > 0 {
            format!("{usable} 个符合规则")
        } else {
            "暂无符合规则的账号".into()
        }];
        if spent > 0 {
            summary.push(format!("{spent} 个额度已用完"));
        }
        c.t(
            l + 128.,
            y + 185.,
            330.,
            &summary.join(" · "),
            12,
            if usable > 0 { GREEN } else { SUB },
            false,
        );
    }
    c.glyph("sort", l + 481., y + 190., 15., SUB);
    c.t(l + 504., y + 184., 64., "可用额度", 12, SUB, false);
    c.tile(
        Rect(l + 565., y + 181., 30., 32.),
        "refresh",
        ("pickRefresh", 0),
        false,
    );
    let top = y + 221.;
    let bottom = y + h - 66.;
    let max = (content - bottom + top).max(0.);
    let offset = offset.min(max);
    c.clip(Rect(l - 2., top - 1., 600., bottom - top + 1.));
    if available.is_empty() {
        c.center(
            Rect(l, top - offset, 596., 64.),
            "暂无空闲账号，请先添加或完成授权",
            14,
            SUB,
            false,
        )
    }
    if divider > 0. {
        let yy = top + row_y(available.len() - spent) - divider - offset;
        if yy + 24. >= top && yy < bottom {
            c.line(l, yy + 15., l + 596., yy + 15., LINE, 1.);
            let label = format!("额度已用完（{spent}）· 恢复前无法使用");
            c.fill(Rect(l + 12., yy + 3., 232., 24.), PAPER, 0.);
            c.t(l + 18., yy + 2., 226., &label, 12, SUB, true);
        }
    }
    for (index, &k) in available.iter().enumerate() {
        let yy = top + row_y(index) - offset;
        if yy + 64. < top || yy >= bottom {
            continue;
        }
        let a = &m.accounts[k];
        let f = fits[index];
        let dim = f == Fit::Spent;
        let r = Rect(l, yy, 596., 64.);
        let picked = selected == Some(k);
        let best = recommended == Some(k);
        c.fill(
            r,
            if picked {
                LIGHT
            } else if dim {
                0xfafbfc
            } else {
                PAPER
            },
            10.,
        );
        c.outline(
            r,
            if picked || c.over(r) {
                BLUE
            } else if best {
                0x8fd0b8
            } else {
                LINE
            },
            10.,
        );
        c.dot(l + 20., yy + 32., 8., if picked { BLUE } else { 0xd9dfe9 });
        c.dot(l + 20., yy + 32., if picked { 3. } else { 7. }, PAPER);
        c.t(
            l + 37.,
            yy + 9.,
            198.,
            &m.account_label(k),
            13,
            if dim { SUB } else { INK },
            true,
        );
        c.t(l + 37., yy + 30., 198., &plan(a), 11, SUB, false);
        for n in 0..2 {
            let xx = l + 248. + n as f32 * 128.;
            let (s, t, v) = quota(Some(a), n == 1);
            let (ink, bar) = level(v);
            c.t(
                xx,
                yy + 5.,
                60.,
                if n == 0 { "5 小时" } else { "周额度" },
                11,
                SUB,
                false,
            );
            c.right(xx + 52., yy + 4., 60., &s, 13, ink, true);
            c.fill(Rect(xx, yy + 31., 112., 5.), LINE, 2.5);
            if let Some(v) = v.filter(|&v| v > 0) {
                c.fill(Rect(xx, yy + 31., 1.12 * v.min(100) as f32, 5.), bar, 2.5);
            }
            let when = if t.is_some() {
                format!("{} {}", date(t), if v == Some(0) { "恢复" } else { "重置" })
            } else if v.is_some() {
                "尚未起算".into()
            } else {
                "暂无数据".into()
            };
            c.t(xx, yy + 36., 120., &when, 11, SUB, false);
        }
        let (text, fg, bg) = match f {
            Fit::Ready if best => ("推荐", PAPER, GREEN),
            Fit::Ready => ("符合规则", GREEN, 0xe5f6ef),
            Fit::Verify => ("切换时验证", AMBER, 0xfff3e6),
            Fit::Manual => manual_reason(a, rule),
            Fit::LowQuality => ("已标记降智", RED, 0xffeeee),
            Fit::Spent => ("额度已用完", RED, 0xffeeee),
        };
        let w = 22. + 12. * text.chars().count() as f32;
        c.badge(Rect(l + 584. - w, yy + 10., w, 22.), text, fg, bg);
        let stamp = Local
            .timestamp_opt(a.updated, 0)
            .single()
            .filter(|_| a.updated > 0)
            .map(|d| d.format("刷新于 %H:%M").to_string())
            .unwrap_or("未刷新".into());
        c.right(l + 480., yy + 34., 104., &stamp, 11, SUB, false);
        let vis = yy.max(top);
        c.hit(
            Rect(l, vis, 596., (yy + 64.).min(bottom) - vis),
            ("candidate", k),
        )
    }
    let base = top + available.len().max(1) as f32 * 71. + divider - offset;
    for (n, &k) in unavailable.iter().enumerate() {
        let yy = base + (n / 3) as f32 * 36.;
        if yy < top - 30. || yy > bottom {
            continue;
        }
        let xx = l + (n % 3) as f32 * 200.;
        let a = &m.accounts[k];
        c.fill(Rect(xx, yy, 194., 29.), BG, 6.);
        c.glyph("lock", xx + 8., yy + 8., 13., SUB);
        c.t(
            xx + 26.,
            yy + 1.,
            83.,
            a.contact.email.split('@').next().unwrap_or(""),
            11,
            SUB,
            false,
        );
        let reason = owner(k)
            .map(|u| format!("实例 {:02} 已占用", m.units[u].number))
            .unwrap_or_else(|| {
                if reserved(k) {
                    "操作中".into()
                } else {
                    a.access.text().into()
                }
            });
        c.right(xx + 102., yy + 1., 84., &reason, 11, SUB, false);
    }
    c.pop();
    if max > 0. {
        let t = bottom - top;
        let height = (t * t / content).max(21.);
        c.fill(
            Rect(l + 601., top + offset / max * (t - height), 4., height),
            0xb4bfd1,
            2.,
        )
    }
    c.glyph("guard", l, y + h - 47., 15., SUB);
    c.t(
        l + 21.,
        y + h - 52.,
        180.,
        &format!("仅更改实例 {:02}", u.number),
        12,
        SUB,
        false,
    );
    c.button(
        Rect(l + 430., y + h - 57., 55., 35.),
        "取消",
        ("back", 0),
        0,
    );
    let r = Rect(l + 493., y + h - 57., 103., 35.);
    if available.is_empty() {
        c.action(r, "plus", "添加账号", ("add", 0), true);
    } else if let Some(k) = selected.filter(|k| available.contains(k)) {
        c.action(r, "arrow", "确认选择", ("choose", i * 100000 + k), true)
    } else {
        c.fill(r, 0x93a9ee, 8.);
        c.glyph("arrow", r.0 + 13., r.1 + 9., 16., PAPER);
        c.t(r.0 + 36., r.1 + 4., 65., "确认选择", 13, PAPER, true)
    }
    max
}
#[path = "proxy_view.rs"]
mod proxy_view;

fn menu(c: &mut Canvas, title: &str, items: Vec<(&str, &'static str, u8)>, ix: usize) {
    let (x, y) = box_head(c, 454., 91. + items.len() as f32 * 49., title);
    for (j, (label, key, style)) in items.into_iter().enumerate() {
        c.button(
            Rect(x + 24., y + 82. + j as f32 * 49., 406., 39.),
            label,
            (key, ix),
            style,
        )
    }
}
pub fn progress_size(op: &Operation) -> (f32, f32) {
    (
        580.,
        if op.release {
            312.
        } else if op.target.is_some() {
            512.
        } else {
            262.
        },
    )
}

pub fn progress(c: &mut Canvas, m: &Model, unit: &Unit, op: &Operation) {
    let (width, height) = progress_size(op);
    let y = (c.height - height) / 2.;
    let err = op.failure();
    let ink = if err.is_some() { RED } else { BLUE };
    let step = op.step();
    let stop_only = op.target.is_none();
    let progress = if stop_only {
        if step == 4 {
            80
        } else {
            40
        }
    } else {
        [0, 14, 32, 52, 70, 84][step]
    };
    mark(c, 24., y + 20., unit.number, 32.);
    c.t(70., y + 23., 318., &unit.profile.name, 17, INK, true);
    c.right(390., y + 23., 166., op.status(), 14, ink, true);
    c.fill(Rect(24., y + 65., width - 48., 6.), LINE, 3.);
    c.fill(
        Rect(24., y + 65., (width - 48.) * progress as f32 / 100., 6.),
        ink,
        3.,
    );
    let email = m
        .accounts
        .iter()
        .find(|a| Some(&a.id) == op.target.as_ref())
        .map(|a| a.contact.email.as_str())
        .unwrap_or("账号已移除");
    let rows = [
        (
            "检查目标实例",
            unit.profile.working_dir.as_deref().unwrap_or("独立工作区"),
        ),
        ("检查账号占用", "确认未由其他实例占用"),
        if step == 2 && op.proxy_failed() {
            ("连接账号所用代理", "未完成账号核验，请检查代理节点和内核")
        } else {
            ("核验账号与额度", email)
        },
        (
            "检查并关闭原实例",
            "检查窗口和后台进程，退出失败时自动重试，最多尝试 3 次",
        ),
        if op.release {
            (
                "解除账号绑定",
                "等待账号任务结束，保存登录信息并将账号放回账号库",
            )
        } else {
            ("写入实例配置", "保留实例目录，同步登录信息")
        },
        (
            if op.resuming() {
                "在原会话中继续任务"
            } else if op.proxy_failed() && step == 5 {
                "连接实例代理"
            } else {
                "启动并核对进程"
            },
            if op.resuming() {
                "正在使用新账号。续跑结束后将重新打开实例窗口。"
            } else if !op.run {
                "本次只绑定，不启动窗口"
            } else if unit.profile.launch_mode == InstanceLaunchMode::App {
                "核对桌面入口、独立目录和主进程"
            } else {
                "核对 CLI 进程及启动时间"
            },
        ),
    ];
    for (j, (label, desc)) in rows.into_iter().enumerate() {
        if stop_only && j != 3 && !(op.release && j == 4) {
            continue;
        }
        let top = y + 84. + (if stop_only { j - 3 } else { j }) as f32 * 50.;
        let (color, status) = if j < step {
            if j == 3 && !op.requested_close {
                (SUB, "已跳过")
            } else {
                (GREEN, "已完成")
            }
        } else if j == step {
            if err.is_some() {
                (RED, "失败")
            } else {
                (BLUE, "进行中")
            }
        } else if j == 5 && !op.run {
            (SUB, "无需启动")
        } else {
            (SUB, "等待中")
        };
        c.dot(34., top + 13., 8., color);
        c.center(
            Rect(24., top, 20., 26.),
            if j < step { "✓" } else { "·" },
            12,
            PAPER,
            true,
        );
        c.t(55., top, 399., label, 14, INK, true);
        c.t(55., top + 20., 500., desc, 12, SUB, false);
        c.right(452., top, 104., status, 13, color, false);
    }
    let bottom = y + height;
    c.fill(Rect(24., bottom - 125., 532., 1.), LINE, 0.);
    if let Some(reason) = err {
        c.wrap(Rect(24., bottom - 117., 532., 57.), reason, 13, RED);
        if let Some(action) = op.force_action() {
            c.button(
                Rect(139., bottom - 52., 166., 36.),
                action,
                ("forceRetry", 0),
                2,
            );
        }
        c.button(
            Rect(315., bottom - 52., 118., 36.),
            if op.release { "重试解绑" } else { "重试" },
            ("retry", 0),
            1,
        );
    } else if op.resuming() {
        c.t(
            24.,
            bottom - 103.,
            532.,
            "等待 Codex 完成本轮任务。停止后不会自动重发提示词。",
            13,
            SUB,
            false,
        );
        c.button(
            Rect(315., bottom - 52., 118., 36.),
            "停止续跑",
            ("cancelResume", 0),
            2,
        );
    } else {
        c.t(
            24.,
            bottom - 103.,
            532.,
            "关闭窗口后任务会继续，可在实例卡片查看进度。",
            13,
            SUB,
            false,
        );
    }
    c.button(
        Rect(24., bottom - 52., 105., 36.),
        "导出日志",
        ("exportLog", 0),
        0,
    );
    c.button(
        Rect(443., bottom - 52., 113., 36.),
        if err.is_some() { "关闭" } else { "收起" },
        ("back", 0),
        0,
    );
}

impl App {
    pub fn draw(&mut self) -> windows::core::Result<()> {
        self.draw_theme(Canvas::system_dark())
    }

    pub(crate) fn draw_theme(&mut self, dark: bool) -> windows::core::Result<()> {
        let modal = self.form.is_some() || self.popup.is_some();
        let zoomed =
            unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(self.hwnd).as_bool() };
        if let Some(step) = self.ui.tour.filter(|_| !modal) {
            let c = &mut self.canvas;
            c.dark = dark;
            c.start();
            workspace::tutorial(c, step, self.ui.collapsed, zoomed);
            return c.finish();
        }
        let mut visible = if let Some(d) = self
            .ui
            .composer
            .as_ref()
            .filter(|_| self.popup == Some(Popup::NewTask))
        {
            self.visible_accounts_on(d.page())
        } else {
            self.visible_accounts()
        };
        // A refresh or a tag change can hide a selection. While confirming, preserve
        // the original set so submit() rejects any change in the intended batch.
        if matches!(self.page, 1 | 3 | 4) && self.form.is_none() && !self.selected.is_empty() {
            self.selected.retain(|k| {
                visible.binary_search(k).is_ok()
                    && (self.page != 3 || self.data.accounts[*k].can_wake())
            });
        }
        let c = &mut self.canvas;
        let m = &self.data;
        c.dark = dark;
        c.start();
        let foot = c.height - crate::frame::FOOT;
        let top = crate::frame::HEIGHT - self.scroll;
        c.clip(Rect(
            -c.left,
            crate::frame::HEIGHT,
            WIDTH + 2. * c.left,
            foot - crate::frame::HEIGHT,
        ));
        use crate::app::workbench::{DETAIL, SESSIONS, SETTINGS, TASKS};
        let left = workspace::rail(&self.ui) - c.left;
        let width = WIDTH + c.left - left;
        let end = match self.page {
            0 => workspace::draw(c, m, top, &self.operations, &self.ui),
            DETAIL => workspace::detail(
                c,
                m,
                top,
                self.scope.unwrap_or(0),
                &self.ui,
                (&self.operations, &self.tasks, &self.proxy_ui),
            ),
            SESSIONS => workspace::sessions(c, m, &self.ui, top, None),
            TASKS => workspace::records(
                c,
                m,
                &self.ui,
                top,
                &self.tasks,
                &self.operations,
                &self.test_batches,
            ),
            5 => activity::usage(c, m, &self.ui, top, self.week),
            SETTINGS => {
                workspace::settings(c, m, &self.ui, top, &self.desktop, &self.updater.status)
            }
            2 if !self.ui.rules_open && self.scope.is_none() => {
                automation::board(c, m, top, &self.ui, &self.operations, &self.tasks)
            }
            6 => proxy_view::draw(c, m, top, &self.proxy_ui, workspace::body(c, &self.ui, top)),
            1 => library::draw(
                c,
                m,
                workspace::body(c, &self.ui, top),
                library::Library {
                    ids: &mut visible,
                    tasks: &self.tasks,
                    authorizations: &self.authorizations,
                    selected: &self.selected,
                    filter: &self.filter,
                    order: self.reset_order,
                    cards: self.cards_view,
                    details: self.library_details,
                },
            ),
            _ => c.in_panel(left, width, |c| match self.page {
                2 => automation::draw(c, m, top, self.scope, &self.operations, &self.tasks),
                3 => activity::wake(c, m, top, &visible, &self.selected),
                4 => activity::tests(
                    c,
                    m,
                    top,
                    &visible,
                    &self.selected,
                    self.custom_test,
                    &self.tested,
                ),
                _ => top,
            }),
        };
        c.pop();
        self.end = (end + self.scroll - foot).max(0.);
        if self.scroll > self.end {
            self.scroll = self.end;
        }
        if self.end > 0. {
            let t = foot - 68.;
            let h = (t * t / (t + self.end)).max(28.);
            c.fill(
                Rect(
                    WIDTH + c.left - 10.,
                    65. + self.scroll / self.end * (t - h),
                    5.,
                    h,
                ),
                0xb7c5d8,
                2.5,
            )
        }
        crate::frame::title(c, zoomed, self.updater.ready() && !modal);
        workspace::chrome(c, m, self.page, self.scope, &self.ui, &self.tasks);
        let anchor = self.popup.and_then(|popup| {
            let key = match popup {
                Popup::More(k) | Popup::AccountTools(k) => ("more", k),
                Popup::UnitMenu(i) => (
                    if self.page == DETAIL {
                        "unitMenu"
                    } else {
                        "options"
                    },
                    i,
                ),
                Popup::TaskMenu => ("taskMenu", 0),
                Popup::UsageFilter => ("usageFilter", 0),
                _ => return None,
            };
            c.hits
                .iter()
                .filter_map(|(r, a)| (*a == key).then_some(*r))
                .min_by_key(|r| r.2 as i32)
        });
        if modal {
            c.hits.retain(|(_, action)| {
                crate::frame::is_system(Some(*action)) || action.0 == "caption"
            });
            if !matches!(
                self.popup,
                Some(
                    Popup::UnitMenu(_)
                        | Popup::TaskKinds
                        | Popup::SessionUnits(_)
                        | Popup::More(_)
                        | Popup::AccountTools(_)
                        | Popup::TaskMenu
                        | Popup::UsageFilter
                )
            ) {
                c.fade(
                    Rect(-c.left, 0., WIDTH + 2. * c.left, c.height),
                    0x182845,
                    0.37,
                );
            }
        }
        if let Some(f) = &self.form {
            self.previews.place(None, c);
            if let Some(n) = &f.unit_confirmation {
                inspector::message(c, n, ("submit", 0), &f.error);
            } else {
                f.draw(c, &self.updater);
            }
            if let (Some(Popup::TestResults(i)), ("view", k)) = (self.popup, f.key) {
                let Rect(x, y, _, h) = f.rect;
                activity::result_flag(
                    c,
                    m,
                    &self.test_batches[i],
                    k,
                    Rect(x + 26., y + h - 56., 112., 36.),
                    f.rect,
                );
            }
        } else if let Some(p) = self.popup {
            match p {
                Popup::Inspector => {
                    self.sheet_end = inspector::draw(c, m, &self.inspector, self.sheet)
                }
                Popup::AccountUsage(i, k) => activity::account_usage(c, m, i, k),
                Popup::TaskKinds | Popup::SessionUnits(_) => {
                    workspace::filter_menu(c, m, &self.ui, p, self.scroll)
                }
                Popup::UsageFilter => {
                    let rows = codexdock_core::workbench::SCOPES
                        .iter()
                        .enumerate()
                        .map(|(i, label)| {
                            (
                                if i == self.ui.usage_filter {
                                    "check"
                                } else {
                                    ""
                                },
                                *label,
                                ("setUsageFilter", i),
                            )
                        })
                        .collect::<Vec<_>>();
                    workspace::drop_menu(c, anchor, &rows);
                }
                Popup::TaskMenu => workspace::drop_menu(
                    c,
                    anchor,
                    &[
                        ("settings", "记录设置", ("recordSettings", 0)),
                        (
                            "reply",
                            "全部会话",
                            ("nav", crate::app::workbench::SESSIONS),
                        ),
                        ("history", "恢复日志", ("recoveryLog", 0)),
                        ("lab", "测智记录", ("history", 0)),
                        ("bin", "清空任务记录", ("clearArchive", 0)),
                    ],
                ),
                Popup::QuotaUpdated(k) => workspace::quota_updated(c, m, k),
                Popup::Outlet(id) => workspace::outlet(
                    c,
                    m,
                    &self.proxy_ui,
                    id,
                    (self.page == DETAIL).then_some(self.scope).flatten(),
                ),
                Popup::Dialogue => {
                    self.sheet_end = workspace::dialogue(c, m, &self.ui, &mut self.sheet)
                }
                Popup::SessionScan => workspace::scan(c, m, &self.ui),
                Popup::RuleEditor => {
                    if let Some(draft) = &self.ui.rule_edit {
                        automation::rule_editor(c, m, draft)
                    }
                }
                Popup::LibraryFilters => {
                    if let Some(draft) = &self.ui.library_filters {
                        library::filters(c, draft)
                    }
                }
                Popup::NewTask => {
                    if let Some(d) = &self.ui.composer {
                        activity::compose(c, m, &visible, d);
                    }
                }
                Popup::UnitMenu(i) => workspace::unit_menu(
                    c,
                    m,
                    i,
                    anchor,
                    self.page == DETAIL,
                    self.page == 0 && self.ui.list,
                ),
                Popup::DesktopUpdates => workspace::desktop_updates(c, m, &self.desktop),
                Popup::BatchSettings => {
                    self.sheet_end = automation::batch_settings(
                        c,
                        m,
                        &self.batch_rule,
                        self.scope,
                        &mut self.sheet,
                    );
                }
                Popup::Batch(i) => {
                    self.sheet_end = automation::batch_dialog(
                        c,
                        m,
                        i,
                        &self.batch_view.lock().unwrap(),
                        &mut self.sheet,
                    );
                }
                Popup::RecoveryLog => {
                    self.sheet_end = automation::history(
                        c,
                        &self.recovery_log,
                        self.log_filter
                            .as_ref()
                            .map(|s| s.0)
                            .or_else(|| self.scope.map(|i| m.units[i].number)),
                        self.log_filter.as_ref(),
                        self.log_details,
                        self.log_run,
                        &mut self.sheet,
                    );
                }
                Popup::CheckSession(i) => {
                    automation::check_session(
                        c,
                        m,
                        i,
                        self.session_preview.as_ref(),
                        self.session_check.is_some(),
                    );
                }
                Popup::Proxy(target) => {
                    self.sheet_end = proxy_view::picker(
                        c,
                        m,
                        target,
                        &self.proxy_ui,
                        self.picked,
                        &mut self.sheet,
                    );
                }
                Popup::TestHistory => {
                    if let Some(history) = &self.test_history {
                        self.sheet_end = activity::test_history(c, &history.items, &mut self.sheet);
                    }
                }
                Popup::TestResults(i) => {
                    self.sheet_end = activity::test_results(
                        c,
                        m,
                        &self.test_batches[i],
                        &self.previews,
                        &mut self.sheet,
                        &self.notice,
                        self.test_history.is_some(),
                    );
                }
                Popup::Tasks(kind) => {
                    let (_, running, pending) = self
                        .tasks
                        .counts()
                        .find(|(k, _, _)| *k == kind)
                        .unwrap_or((kind, 0, 0));
                    let n = running + pending;
                    let (x, y) = box_head(
                        c,
                        536.,
                        134. + 44. * n.clamp(1, 8) as f32,
                        &format!("{}任务", kind.title()),
                    );
                    c.t(
                        x + 25.,
                        y + 76.,
                        481.,
                        &format!("进行中 {running}     等待中 {pending}"),
                        13,
                        SUB,
                        false,
                    );
                    self.sheet_end = 44. * n.saturating_sub(8) as f32;
                    self.sheet = self.sheet.min(self.sheet_end);
                    if n == 0 {
                        c.t(
                            x + 25.,
                            y + 119.,
                            480.,
                            "本组暂无进行中的任务",
                            14,
                            SUB,
                            false,
                        );
                    }
                    c.clip(Rect(x + 20., y + 110., 496., 352.));
                    for (j, (id, active)) in self
                        .tasks
                        .list(kind)
                        .enumerate()
                        .skip((self.sheet / 44.) as usize)
                        .take(9)
                    {
                        let top = y + 110. + j as f32 * 44. - self.sheet;
                        let row = m.accounts.iter().enumerate().find(|(_, a)| a.id == id);
                        let email = row.map_or("本机账号", |(_, a)| a.contact.email.as_str());
                        if let (Kind::Login, Some((k, _))) = (kind, row) {
                            let r = Rect(x + 24., top, 488., 39.);
                            c.fill(r, if c.over(r) { LIGHT } else { BG }, 7.);
                            if let Some(auth) = self.authorizations.get(id) {
                                c.t(
                                    x + 36.,
                                    top + 6.,
                                    26.,
                                    &format!("{:02}", auth.number()),
                                    13,
                                    BLUE,
                                    true,
                                );
                            }
                            c.t(x + 64., top + 6., 303., email, 14, INK, false);
                            c.right(
                                x + 372.,
                                top + 6.,
                                54.,
                                if active { "进行中" } else { "排队中" },
                                12,
                                SUB,
                                false,
                            );
                            c.right(x + 430., top + 6., 70., "返回窗口", 13, BLUE, true);
                            let start = top.max(y + 110.);
                            let end = (top + 39.).min(y + 462.);
                            if end > start {
                                c.hit(Rect(r.0, start, r.2, end - start), ("resumeAuth", k));
                            }
                            continue;
                        }
                        if let Some((k, _)) =
                            row.filter(|_| !active && matches!(kind, Kind::Test | Kind::Wake))
                        {
                            let start = top.max(y + 110.);
                            let end = (top + 39.).min(y + 462.);
                            c.fill(Rect(x + 24., top, 488., 39.), BG, 7.);
                            c.t(x + 36., top + 6., 348., email, 14, INK, false);
                            c.right(x + 386., top + 6., 110., "排队中 · 取消", 13, BLUE, false);
                            if end > start {
                                c.hit(
                                    Rect(x + 24., start, 488., end - start),
                                    (
                                        if kind == Kind::Test {
                                            "queuedTest"
                                        } else {
                                            "queuedWake"
                                        },
                                        k,
                                    ),
                                );
                            }
                            continue;
                        }
                        c.fill(Rect(x + 24., top, 488., 39.), BG, 7.);
                        c.t(x + 36., top + 6., 382., email, 14, INK, false);
                        c.right(
                            x + 426.,
                            top + 6.,
                            72.,
                            if active { "进行中" } else { "等待中" },
                            13,
                            if active { BLUE } else { SUB },
                            true,
                        );
                    }
                    c.pop();
                }
                Popup::Options(i) => {
                    let u = &m.units[i];
                    let mut actions = vec![
                        ("启动 CLI", "unitCli", 0),
                        ("编辑实例", "unitSheet", 0),
                        ("实例代理", "proxy", 0),
                        ("会话恢复", "rule", 0),
                    ];
                    if self.ui.list && self.page == 0 {
                        actions.insert(
                            0,
                            (
                                if u.bound().is_some() {
                                    "切换账号"
                                } else {
                                    "选择账号"
                                },
                                "pick",
                                0,
                            ),
                        );
                    }
                    if u.profile.last_pid.is_some() {
                        actions.push(("重启实例", "restart", 0));
                        actions.push(("停止实例", "stop", 0))
                    }
                    if u.bound().is_some() {
                        actions.push(("强制关闭并重启", "forceRestart", 2));
                        actions.push(("解除账号绑定", "release", 0))
                    }
                    actions.push(if u.restore_from.is_some() {
                        ("取消恢复旧数据", "cancelRestore", 0)
                    } else {
                        ("找回旧实例数据", "recover", 0)
                    });
                    actions.push(("归档实例", "archiveUnit", 2));
                    menu(
                        c,
                        &format!(
                            "实例 {:02}  ·  {}",
                            u.number,
                            if u.profile.launch_mode == InstanceLaunchMode::Cli {
                                "CLI"
                            } else {
                                "桌面版"
                            }
                        ),
                        actions,
                        i,
                    )
                }
                Popup::Recover(i) => {
                    let n = self.old_profiles.len();
                    let title = format!("为「{}」找回旧数据", m.units[i].profile.name);
                    let (x, y) = box_head(c, 626., 126. + 50. * n.clamp(1, 8) as f32, &title);
                    c.t(
                        x + 24.,
                        y + 74.,
                        582.,
                        "按会话时间和原账号选择目录。确认后将在下次启动时使用。",
                        13,
                        SUB,
                        false,
                    );
                    self.sheet_end = 50. * n.saturating_sub(8) as f32;
                    self.sheet = self.sheet.min(self.sheet_end);
                    c.clip(Rect(x + 20., y + 108., 586., 400.));
                    for (j, (_, label)) in self
                        .old_profiles
                        .iter()
                        .enumerate()
                        .skip((self.sheet / 50.) as usize)
                        .take(9)
                    {
                        let row = Rect(x + 24., y + 110. + j as f32 * 50. - self.sheet, 578., 42.);
                        c.button(row, label, ("chooseRestore", j), 0);
                    }
                    c.pop();
                }
                popup @ (Popup::More(k) | Popup::AccountTools(k)) => {
                    let a = &m.accounts[k];
                    let auth = if self.tasks.contains(Kind::Login, &a.id) {
                        "返回授权窗口"
                    } else if a.access == Access::Pending {
                        "立即授权"
                    } else {
                        "重新授权"
                    };
                    let mark = if a.low_quality() {
                        "取消降智标记"
                    } else {
                        "标记降智"
                    };
                    if matches!(popup, Popup::AccountTools(_)) {
                        workspace::drop_menu(
                            c,
                            anchor,
                            &[
                                ("refresh", "刷新验证", ("refreshOne", k)),
                                ("tag", mark, ("flag", k)),
                                ("ticket", "重置卡详情", ("credit", k)),
                                ("bin", "删除账号", ("removeOne", k)),
                            ],
                        );
                    } else {
                        workspace::drop_menu(
                            c,
                            anchor,
                            &[
                                ("pen", "账号资料", ("profileSheet", k)),
                                ("globe", "账号代理", ("accountProxy", k)),
                                (
                                    "key",
                                    auth,
                                    (
                                        if self.authorizations.contains_key(&a.id) {
                                            "login"
                                        } else {
                                            "authSheet"
                                        },
                                        k,
                                    ),
                                ),
                                (
                                    "history",
                                    "查看任务记录",
                                    ("nav", crate::app::workbench::TASKS),
                                ),
                                ("lab", "测智", ("accountTest", k)),
                                ("alarm", "提前唤醒", ("accountWake", k)),
                            ],
                        )
                    }
                }
                picker @ (Popup::Pick(_) | Popup::PickDetails(_)) => {
                    self.sheet_end = switcher(
                        c,
                        m,
                        picker,
                        self.sheet,
                        self.picked,
                        &self.operations,
                        &self.tasks,
                    )
                }
            }
        }
        if !self.notice.is_empty()
            && self.form.is_none()
            && !matches!(self.popup, Some(Popup::TestResults(_)))
        {
            let r = Rect(238., foot - 64., 644., 46.);
            c.fill(r, INK, 12.);
            c.center(r, &self.notice, 14, PAPER, true);
        }
        c.finish()
    }
}
