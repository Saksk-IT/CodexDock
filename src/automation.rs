//! Recovery settings and the current readiness of each affected instance.
use super::*;
use crate::launch::batch::{Progress, Stage, View};
use std::collections::HashMap;

type Operations = HashMap<String, Operation>;
#[path = "batch_view.rs"]
mod dialogs;
#[path = "rule_editor.rs"]
mod editor;
pub(super) use dialogs::{batch_dialog, batch_settings};
pub(super) use editor::rule_editor;

pub(super) fn event_label(event: &str) -> (&'static str, u32) {
    match event {
        "monitor" => ("监测中", GREEN),
        "handoff" => ("已保留任务", BLUE),
        "thread" => ("会话进度", BLUE),
        "batch" => ("恢复批次", BLUE),
        "config" => ("设置变更", SUB),
        "check" => ("检查额度", SUB),
        "trigger" => ("触发恢复", BLUE),
        "wait" => ("等待", AMBER),
        "skip" => ("未换号", AMBER),
        "retry" => ("重试", AMBER),
        "candidate" => ("核验账号", BLUE),
        "verified" => ("核验通过", GREEN),
        "session" => ("检查会话", BLUE),
        "close" => ("关闭实例", BLUE),
        "closed" => ("已关窗", BLUE),
        "switch" => ("切换账号", BLUE),
        "switched" => ("已换号", GREEN),
        "resume" => ("续跑", BLUE),
        "prompt" => ("提交提示词", BLUE),
        "cancel" => ("取消续跑", AMBER),
        "rollback" => ("还原绑定", AMBER),
        "resumed" => ("续跑完成", GREEN),
        "restart" => ("重开实例", BLUE),
        "reopened" => ("已重开", GREEN),
        "unknown" => ("待确认", AMBER),
        "error" => ("失败", RED),
        _ => ("记录", SUB),
    }
}

pub(super) fn short_stage(stage: Stage) -> &'static str {
    match stage {
        Stage::Queued => "排队中",
        Stage::Running => "执行中",
        Stage::Waiting => "等待交互",
        Stage::Unknown => "待核对",
        s => s.label(),
    }
}

pub(super) fn log_status(v: &View, row: &crate::launch::batch::Row) -> (String, u32) {
    (dialogs::status_text(v, row), dialogs::status_ink(v, row))
}

fn scopes(c: &mut Canvas, m: &Model, y: f32, scope: Option<usize>, inherited: usize) -> f32 {
    let h = 63. + 61. * (m.units.len() + 1) as f32;
    c.panel(Rect(28., y, 242., h));
    c.t(48., y + 13., 162., "设置范围", 15, INK, true);
    for j in 0..=m.units.len() {
        let i = j.checked_sub(1);
        let yy = y + 49. + j as f32 * 61.;
        if yy + 56. < crate::frame::HEIGHT || yy > c.height {
            continue;
        }
        let row = Rect(38., yy, 222., 56.);
        let selected = scope == i;
        if selected || c.over(row) {
            c.fill(row, if selected { LIGHT } else { BG }, 9.);
        }
        let (title, note) = if let Some(i) = i {
            let u = &m.units[i];
            mark(c, 50., yy + 15., u.number, 26.);
            let source = if u.custom.is_some() {
                "独立设置"
            } else {
                "跟随全局"
            };
            (
                u.profile.name.as_str(),
                format!("{source} · {}", m.rule(i).mode()),
            )
        } else {
            c.glyph("globe", 52., yy + 17., 22., BLUE);
            ("全局设置", format!("{inherited} 个实例跟随"))
        };
        c.t(
            87.,
            yy + 5.,
            143.,
            title,
            14,
            if selected { BLUE } else { INK },
            true,
        );
        c.t(87., yy + 25., 154., &note, 12, SUB, false);
        if selected {
            c.glyph("right", 238., yy + 21., 14., BLUE);
        }
        c.hit(row, ("scope", j));
    }
    y + h
}

fn backups(c: &mut Canvas, count: usize, y: f32) -> f32 {
    c.panel(Rect(28., y, 242., 226.));
    c.t(48., y + 14., 160., "备用账号", 15, INK, true);
    c.glyph("users", 231., y + 18., 18., SUB);
    c.t(
        48.,
        y + 52.,
        204.,
        &format!("{count} 个可用"),
        22,
        if count > 0 { GREEN } else { AMBER },
        true,
    );
    let help = if count == 0 {
        "请刷新额度或添加空闲账号。没有合适的备用账号时，当前实例会保持原样。"
    } else {
        "只选近 10 分钟刷新过、两项额度都高于阈值的空闲账号。优先选余量最多的账号。"
    };
    c.wrap(Rect(48., y + 94., 202., 62.), help, 13, SUB);
    let action = Rect(48., y + 172., 202., 35.);
    if count > 0 {
        c.action(action, "list", "查看备用账号", ("viewCandidates", 0), false);
    } else {
        c.action(action, "users", "前往账号库", ("nav", 1), false);
    }
    y + 226.
}

fn settings(c: &mut Canvas, m: &Model, scope: Option<usize>, y: f32) -> f32 {
    let rule = m.scoped_rule(scope);
    c.panel(Rect(286., y, 806., 307.));
    c.t(308., y + 14., 166., "额度不足时", 17, INK, true);
    match scope {
        Some(i) if m.units[i].custom.is_some() => {
            c.button(
                Rect(954., y + 10., 118., 32.),
                "重新跟随全局",
                ("inherit", i),
                4,
            );
        }
        Some(_) => c.right(
            600.,
            y + 14.,
            470.,
            "当前跟随全局，修改后仅对此实例生效",
            12,
            SUB,
            false,
        ),
        None => c.right(
            600.,
            y + 14.,
            470.,
            "适用于所有跟随全局设置的实例",
            12,
            SUB,
            false,
        ),
    }
    let mode = if rule.auto_resume && rule.multi {
        3
    } else if rule.auto_resume {
        2
    } else {
        usize::from(rule.quota_alert)
    };
    for (j, (x, w, title, note)) in [
        (308., 135., "关闭", "不提醒"),
        (453., 169., "仅提醒", "手动切换账号"),
        (632., 188., "单会话恢复", "换号后续跑一条"),
        (830., 240., "多会话恢复", "换号后跨项目并行续跑"),
    ]
    .into_iter()
    .enumerate()
    {
        let r = Rect(x, y + 54., w, 70.);
        let selected = mode == j;
        let hot = c.over(r);
        c.hit(r, ("recoveryMode", j));
        c.fill(
            r,
            if selected {
                LIGHT
            } else if hot {
                BG
            } else {
                PAPER
            },
            9.,
        );
        c.outline(
            r,
            if selected {
                BLUE
            } else if hot {
                0x9db7f5
            } else {
                LINE
            },
            9.,
        );
        c.dot(x + 22., y + 77., 8., if selected { BLUE } else { 0xa9b4c5 });
        c.dot(x + 22., y + 77., if selected { 3. } else { 6.6 }, PAPER);
        c.t(
            x + 40.,
            y + 64.,
            w - 48.,
            title,
            15,
            if selected { BLUE } else { INK },
            true,
        );
        c.t(x + 40., y + 88., w - 46., note, 12, SUB, false);
        if j == 3 {
            c.glyph("right", x + w - 27., y + 69., 14., BLUE);
        }
    }
    c.t(308., y + 144., 103., "触发条件", 14, INK, true);
    for (x, icon, text) in [
        (410., "clock", format!("5 小时剩余 ≤ {}%", rule.hourly)),
        (629., "calendar", format!("周额度剩余 ≤ {}%", rule.weekly)),
    ] {
        let r = Rect(x, y + 139., 176., 36.);
        c.fill(r, if c.over(r) { LIGHT } else { BG }, 7.);
        c.glyph(icon, x + 13., y + 149., 16., BLUE);
        c.t(x + 37., y + 144., 134., &text, 13, INK, true);
        c.hit(r, ("changeRule", 0));
    }
    c.center(Rect(586., y + 139., 43., 36.), "或", 13, SUB, false);
    c.button(
        Rect(980., y + 140., 92., 34.),
        "修改阈值",
        ("changeRule", 0),
        4,
    );
    c.fill(Rect(308., y + 191., 762., 1.), LINE, 0.);
    c.t(308., y + 204., 102., "续跑提示词", 14, INK, true);
    c.t(
        410.,
        y + 204.,
        466.,
        if rule.multi {
            "每条符合条件的原会话各发一次，已接手的会话跳过"
        } else {
            "仅在自动换号后，向因额度中断的原会话发送一次"
        },
        12,
        SUB,
        false,
    );
    if !rule.prompt.is_empty() {
        c.action(
            Rect(921., y + 201., 70., 31.),
            "copy",
            "复制",
            ("copyRulePrompt", 0),
            false,
        );
    }
    c.action(
        Rect(1000., y + 201., 70., 31.),
        "pen",
        "编辑",
        ("editResumePrompt", 0),
        false,
    );
    let r = Rect(308., y + 240., 762., 50.);
    c.fill(r, if c.over(r) { LIGHT } else { BG }, 7.);
    c.hit(r, ("editResumePrompt", 0));
    if rule.prompt.trim().is_empty() {
        c.t(
            322.,
            y + 252.,
            732.,
            "开启自动恢复前，请先填写续跑提示词",
            13,
            AMBER,
            false,
        );
    } else {
        let (h, _) = c
            .wrapped_height(&rule.prompt, 732., 13, 2)
            .unwrap_or((37., false));
        c.wrap(
            Rect(322., y + 265. - h / 2., 732., h),
            &rule.prompt,
            13,
            INK,
        );
    }
    if rule.multi {
        let y = y + 321.;
        c.panel(Rect(286., y, 806., 85.));
        c.t(
            308.,
            y + 10.,
            540.,
            &format!(
                "跨项目恢复   ·   最多同时 {} 条   ·   跟随工作台推荐",
                codexdock_core::recovery::parallel(rule.parallel)
            ),
            15,
            INK,
            true,
        );
        let msg = format!(
            "{}   ·   {}   ·   已排除 {} 个目录",
            if rule.parallel == 1 {
                "所有目录合计一次只运行 1 条"
            } else if rule.serial_directory {
                "同一工作目录一次只运行 1 条"
            } else {
                "同一工作目录可同时运行多条"
            },
            if rule.allow_interrupt {
                "允许倒计时中断"
            } else {
                "等待运行中的任务结束"
            },
            rule.excluded_projects.len()
        );
        c.t(308., y + 44., 616., &msg, 13, SUB, false);
        c.button(
            Rect(947., y + 24., 123., 36.),
            "修改恢复设置",
            ("recoveryMode", 3),
            4,
        );
        return y + 85.;
    }
    y + 307.
}

pub(super) fn operation_color(op: &Operation) -> u32 {
    if op.failure().is_some() {
        return RED;
    }
    match op.batch_progress() {
        Some(p) if p.waiting + p.unknown + p.failed > 0 => AMBER,
        Some(p) if p.restored() => GREEN,
        _ => BLUE,
    }
}

fn activity_counts(p: Progress) -> Option<String> {
    if p.restored() {
        return None;
    }
    let counts = [
        ("运行", p.running),
        ("待交互", p.waiting),
        ("排队", p.queued),
        ("待确认", p.submitted + p.sending),
        ("待核对", p.unknown),
        ("异常", p.failed),
        ("停止", p.stopped),
        ("完成", p.done),
    ];
    if counts.iter().map(|(_, n)| n).sum::<usize>() <= 1 {
        return None;
    }
    Some(
        counts
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .take(3)
            .map(|(label, n)| format!("{label} {n}"))
            .collect::<Vec<_>>()
            .join(" · "),
    )
}

pub(super) fn readiness(
    m: &Model,
    i: usize,
    count: usize,
    op: Option<&Operation>,
    tasks: &Tasks,
) -> (&'static str, u32) {
    let unit = &m.units[i];
    let rule = m.rule(i);
    if let Some(op) = op {
        if let Some(p) = op.batch_progress().filter(|p| p.restored()) {
            if let Some(a) = m.account(i).map(|k| &m.accounts[k]).filter(|a| !a.active()) {
                return (a.access.text(), AMBER);
            }
            if let RecoveryCheck::Pending {
                wait: Some(note), ..
            } = unit.recovery_check
            {
                return (note, AMBER);
            }
            if p.waiting > 0 {
                return ("等待审批或输入", AMBER);
            }
            if m.running_interval() == 0 {
                return ("等待手动刷新", AMBER);
            }
        }
        return (op.status(), operation_color(op));
    }
    let Some(k) = m.account(i) else {
        return ("请先绑定账号", SUB);
    };
    let a = &m.accounts[k];
    if !a.active() {
        return (a.access.text(), AMBER);
    }
    if tasks.contains(Kind::Refresh, &a.id) {
        return ("正在刷新额度", BLUE);
    }
    if !rule.auto_resume {
        return if rule.hit(a) {
            ("额度不足，请手动切换", AMBER)
        } else {
            (rule.mode(), SUB)
        };
    }
    if let Some(note) = unit.process_issue {
        return (note, RED);
    }
    if unit.profile.last_pid.is_none() {
        return ("等待实例启动", SUB);
    }
    if rule.multi && !rule.batch(unit) {
        return ("仅桌面版可用", SUB);
    }
    if rule.batch(unit) && !crate::launch::connected(unit) {
        return ("需重启实例以连接", AMBER);
    }
    if unit.restore_from.is_some() {
        return ("等待恢复旧数据", AMBER);
    }
    if let RecoveryCheck::Waiting(note) = unit.recovery_check {
        return (note, AMBER);
    }
    if let RecoveryCheck::Pending {
        wait: Some(note), ..
    } = unit.recovery_check
    {
        return (note, AMBER);
    }
    if count == 0 {
        return ("等待备用账号", AMBER);
    }
    if matches!(unit.recovery_check, RecoveryCheck::Pending { .. }) {
        return ("等待核验备用账号", BLUE);
    }
    if m.running_interval() == 0 {
        return ("等待手动刷新", AMBER);
    }
    if a.limit(false).is_none() && a.limit(true).is_none() {
        return ("等待刷新额度", SUB);
    }
    ("监测中", GREEN)
}

fn instances(
    c: &mut Canvas,
    m: &Model,
    ids: &[usize],
    count: usize,
    operations: &Operations,
    tasks: &Tasks,
    y: f32,
) -> f32 {
    let h = 82. + 48. * ids.len().max(1) as f32;
    c.panel(Rect(286., y, 806., h));
    c.t(308., y + 13., 166., "恢复状态", 16, INK, true);
    c.right(
        535.,
        y + 13.,
        535.,
        if ids.iter().any(|&i| m.rule(i).batch(&m.units[i])) {
            "按项目恢复原会话，续跑后继续监测。等待审批或输入时暂缓换号。"
        } else {
            "多会话恢复支持桌面版跨项目并行续跑，CLI 仅续跑一条。"
        },
        12,
        SUB,
        false,
    );
    if ids.is_empty() {
        let note = if m.units.is_empty() {
            "请先在工作台新建实例"
        } else {
            "当前没有实例跟随全局设置"
        };
        c.center(Rect(308., y + 46., 762., 62.), note, 13, SUB, false);
        return y + h;
    }
    for (x, title) in [
        (308., "实例 / 当前账号"),
        (550., "5 小时剩余"),
        (638., "周额度剩余"),
        (728., "当前状态"),
    ] {
        c.t(x, y + 43., 155., title, 12, SUB, false);
    }
    for (j, &i) in ids.iter().enumerate() {
        let yy = y + 73. + 48. * j as f32;
        if yy + 48. < crate::frame::HEIGHT || yy > c.height {
            continue;
        }
        let unit = &m.units[i];
        let op = operations.get(&unit.profile.id);
        let k = m.account(i);
        let a = k.map(|k| &m.accounts[k]);
        let rule = m.rule(i);
        c.fill(Rect(308., yy, 762., 1.), LINE, 0.);
        mark(c, 308., yy + 11., unit.number, 26.);
        c.t(345., yy + 2., 195., &unit.profile.name, 13, INK, true);
        let label = k
            .map(|k| m.account_label(k))
            .unwrap_or_else(|| "未绑定账号".into());
        c.t(345., yy + 21., 195., &label, 12, SUB, false);
        for (x, weekly, threshold) in [(550., false, rule.hourly), (638., true, rule.weekly)] {
            let left = a
                .filter(|a| a.active())
                .and_then(|a| a.remaining(weekly))
                .map(|w| w.0);
            let s = left.map_or_else(
                || "—".to_owned(),
                |v| crate::diagnostics::recovery::Percent(Some(v)).to_string(),
            );
            let low = left.is_some_and(|n| n <= f64::from(threshold));
            c.t(x, yy + 11., 88., &s, 14, if low { RED } else { INK }, true);
        }
        let (label, fg) = readiness(m, i, count, op, tasks);
        let last = unit.last_recovery.as_ref().filter(|_| op.is_none());
        let counts = op
            .and_then(Operation::batch_progress)
            .and_then(activity_counts);
        let dy = if last.is_some() || counts.is_some() {
            2.
        } else {
            11.
        };
        c.dot(732., yy + dy + 13., 3., fg);
        c.t(743., yy + dy, 169., label, 12, fg, true);
        if let Some(text) = counts {
            c.t(743., yy + 21., 234., &text, 11, SUB, false);
        } else if let Some(last) = last {
            let color = if matches!(
                last.result,
                RecoveryResult::Failed | RecoveryResult::Unconfirmed
            ) {
                RED
            } else {
                SUB
            };
            c.t(
                728.,
                yy + 21.,
                181.,
                &format!("{} {}", date(Some(last.at)), last.result.label()),
                11,
                color,
                false,
            );
        }
        if k.is_some() && op.is_none() {
            c.button(
                Rect(911., yy + 7., 78., 34.),
                if rule.batch(unit) {
                    "检查全部"
                } else {
                    "检查会话"
                },
                ("checkSession", i),
                4,
            );
        }
        let (title, key) = if op.is_some() {
            ("查看进度", "progress")
        } else if k.is_none() {
            ("绑定账号", "pick")
        } else if rule.batch(unit) {
            ("上次恢复", "batchLast")
        } else {
            ("切换账号", "pick")
        };
        c.button(Rect(992., yy + 7., 80., 34.), title, (key, i), 4);
    }
    y + h
}

pub(super) fn check_session(
    c: &mut Canvas,
    m: &Model,
    i: usize,
    preview: Option<&crate::launch::SessionPreview>,
    loading: bool,
) {
    let unit = &m.units[i];
    let (x, y) = box_head(c, 546., 369., &format!("检查会话 · {}", unit.profile.name));
    let source = match unit.profile.launch_mode {
        InstanceLaunchMode::App => "桌面版上次打开的本地会话",
        InstanceLaunchMode::Cli => "当前项目最近的 CLI 会话",
    };
    c.t(x + 26., y + 79., 492., source, 13, SUB, false);
    c.fill(Rect(x + 26., y + 112., 494., 92.), BG, 9.);
    if let Some(p) = preview {
        c.wrap(Rect(x + 41., y + 124., 464., 39.), &p.title, 14, INK);
        c.t(
            x + 41.,
            y + 165.,
            464.,
            &format!("上次更新　{}", date(p.updated)),
            12,
            SUB,
            false,
        );
    } else {
        let label = if loading {
            "正在检查本地会话…"
        } else {
            "未找到可恢复的本地会话"
        };
        c.center(Rect(x + 26., y + 112., 494., 92.), label, 14, SUB, false);
    }
    let note = if loading {
        "正在检查"
    } else if let Some(p) = preview {
        p.note
    } else {
        "请在该实例中打开未归档的本地会话，再重新检查"
    };
    for (dy, label, value) in [
        (215., "任务状态", note),
        (250., "处理方式", m.rule(i).mode()),
    ] {
        c.t(x + 26., y + dy, 86., label, 13, SUB, false);
        c.t(x + 120., y + dy, 402., value, 13, INK, true);
    }
    c.fill(Rect(x + 26., y + 292., 494., 1.), LINE, 0.);
    c.t(
        x + 26.,
        y + 317.,
        288.,
        "检查不会换号或发送提示词。",
        12,
        SUB,
        false,
    );
    c.button(
        Rect(x + 312., y + 312., 108., 36.),
        "重新检查",
        ("checkSession", i),
        0,
    );
    c.button(Rect(x + 431., y + 312., 89., 36.), "关闭", ("back", 0), 1);
}

pub(super) fn history(
    c: &mut Canvas,
    entries: &[crate::diagnostics::recovery::Entry],
    unit: Option<i32>,
    filter: Option<&(i32, String)>,
    details: bool,
    selected: Option<crate::diagnostics::recovery::RunKey>,
    offset: &mut f32,
) -> f32 {
    let h = (c.height - 56.).clamp(310., 604.);
    let scope = unit.map_or_else(|| "全部实例".into(), |n| format!("实例 {n:02}"));
    let (x, y) = box_head(c, 946., h, &format!("恢复日志 · {scope}"));
    let summary = filter.is_none() && !details && selected.is_none();
    if let Some((_, prefix)) = filter {
        c.t(
            x + 243.,
            y + 21.,
            384.,
            prefix.trim_end_matches(" · "),
            13,
            BLUE,
            true,
        );
        c.button(
            Rect(x + 641., y + 16., 111., 34.),
            "清除筛选",
            ("unfilterLog", 0),
            4,
        );
    } else if let Some((_, n, ticket)) = selected {
        c.t(
            x + 258.,
            y + 21.,
            300.,
            &format!("实例 {n:02}  ·  检查 #{ticket}"),
            13,
            BLUE,
            true,
        );
        c.button(
            Rect(x + 641., y + 16., 111., 34.),
            "返回摘要",
            ("unfilterLog", 0),
            4,
        );
    } else {
        c.button(
            Rect(x + 641., y + 16., 111., 34.),
            if details {
                "查看摘要"
            } else {
                "全部明细"
            },
            ("logMode", 0),
            4,
        );
    }
    c.action(
        Rect(x + 775., y + 16., 104., 34.),
        "refresh",
        "刷新日志",
        ("recoveryLog", 0),
        false,
    );
    let body = Rect(x + 25., y + 113., 890., h - 180.);
    let row = if summary { 91. } else { 56. };
    let end = (entries.len() as f32 * row - body.3).max(0.);
    *offset = offset.clamp(0., end);
    let headers = if summary {
        [
            (0., "实例"),
            (87., "最近状态"),
            (220., "换号原因与结果"),
            (793., "检查编号"),
            (0., ""),
        ]
    } else {
        [
            (0., "时间"),
            (138., "实例"),
            (202., "检查编号"),
            (293., "阶段"),
            (395., "详细记录"),
        ]
    };
    for (dx, title) in headers {
        c.t(body.0 + dx, y + 76., 112., title, 12, SUB, false);
    }
    c.clip(body);
    if entries.is_empty() {
        c.center(
            body,
            if summary {
                "暂无换号或异常记录。正常额度检查可在「全部明细」中查看。"
            } else {
                "暂无恢复记录。开启自动恢复后，刷新额度即可查看检查结果。"
            },
            14,
            SUB,
            false,
        );
    }
    for (j, entry) in entries.iter().enumerate().skip((*offset / row) as usize) {
        let top = body.1 + j as f32 * row - *offset;
        if top >= body.1 + body.3 {
            break;
        }
        let (label, fg) = event_label(&entry.event);
        let left = body.0;
        let number = if entry.unit == 0 {
            "全局".into()
        } else {
            format!("{:02}", entry.unit)
        };
        let id = if entry.ticket == 0 {
            "—".into()
        } else {
            format!("#{}", entry.ticket)
        };
        c.fill(Rect(left, top, body.2, 1.), LINE, 0.);
        if summary {
            c.t(left, top + 16., 78., &number, 15, INK, true);
            c.dot(left + 91., top + 28., 3., fg);
            c.t(left + 101., top + 16., 114., label, 13, fg, true);
            c.t(left, top + 47., 195., &entry.time, 12, SUB, false);
            let lines = entry.message.lines().count();
            let y = top + (row - 22. * lines as f32) * 0.5;
            for (index, line) in entry.message.lines().enumerate() {
                let result = index + 1 == lines;
                c.t(
                    left + 220.,
                    y + index as f32 * 22.,
                    561.,
                    line,
                    12,
                    if result { INK } else { SUB },
                    result,
                );
            }
            if entry.ticket != 0 {
                let rect = Rect(
                    left + 787.,
                    top.max(body.1),
                    100.,
                    (top + row).min(body.1 + body.3) - top.max(body.1),
                );
                c.t(left + 793., top + 16., 96., &id, 12, SUB, false);
                c.t(left + 793., top + 43., 96., "查看明细", 13, BLUE, true);
                c.hit(rect, ("logRun", j));
            }
            continue;
        }
        c.t(left, top + 8., 135., &entry.time, 12, SUB, false);
        c.t(left + 138., top + 8., 58., &number, 13, INK, true);
        c.t(left + 202., top + 8., 85., &id, 12, SUB, false);
        c.dot(left + 297., top + 21., 3., fg);
        c.t(left + 307., top + 8., 86., label, 12, fg, true);
        let (height, _) = c
            .wrapped_height(&entry.message, 490., 12, 3)
            .unwrap_or((36., false));
        c.wrap(
            Rect(left + 395., top + (row - height) / 2., 490., height),
            &entry.message,
            12,
            INK,
        );
    }
    c.pop();
    activity::scrollbar(c, body, *offset, end);
    c.fill(Rect(body.0, body.1 + body.3, body.2, 1.), LINE, 0.);
    let failed = crate::diagnostics::recovery::write_failed();
    let note = if failed {
        "本次运行中有部分日志写入失败，请检查磁盘空间和日志目录权限。".to_owned()
    } else if summary {
        format!(
            "共 {} 条摘要 · 已隐藏正常额度检查，可在「全部明细」中查看。",
            entries.len()
        )
    } else {
        format!(
            "共 {} 条 · 最新记录在前。同一次检查和后续操作使用相同编号。",
            entries.len()
        )
    };
    c.t(
        body.0,
        y + h - 46.,
        620.,
        &note,
        12,
        if failed { RED } else { SUB },
        false,
    );
    c.button(
        Rect(x + 659., y + h - 51., 151., 35.),
        "导出全部诊断日志",
        ("exportLog", 0),
        0,
    );
    c.button(
        Rect(x + 822., y + h - 51., 98., 35.),
        "关闭",
        ("back", 0),
        1,
    );
    end
}

fn spare_count(m: &Model, rule: &Rule, ops: &Operations, tasks: &Tasks) -> usize {
    m.candidate_ids(rule)
        .filter(|&k| !tasks.busy(&m.accounts[k].id))
        .filter(|&k| !ops.values().any(|op| op.reserves(&m.accounts[k].id)))
        .count()
}

/// Read-only summary. Editing rules and dispatching work retain their own confirmation flows.
pub(super) fn board(
    c: &mut Canvas,
    m: &Model,
    top: f32,
    ui: &crate::app::workbench::Workbench,
    ops: &Operations,
    tasks: &Tasks,
) -> f32 {
    let Rect(x, _, w, _) = workspace::body(c, ui, top);
    let end = x + w;
    let rule = &m.global;
    let count = spare_count(m, rule, ops, tasks);
    c.heading(Rect(x, top + 13., 260., 35.), "会话恢复", 26, INK);
    c.action(
        Rect(end - 242., top + 13., 116., 35.),
        "history",
        "恢复日志",
        ("recoveryLog", 0),
        false,
    );
    if ui.loading {
        c.center(
            Rect(end - 116., top + 13., 116., 35.),
            "检查中…",
            13,
            SUB,
            true,
        );
    } else {
        c.action(
            Rect(end - 116., top + 13., 116., 35.),
            "refresh",
            "检查全部",
            ("checkAllSessions", 0),
            true,
        );
    }
    let y = top + 72.;
    c.panel(Rect(x, y, w, 84.));
    c.fill(Rect(x + 18., y + 21., 42., 42.), LIGHT, 11.);
    c.glyph("history", x + 29., y + 32., 20., BLUE);
    c.t(x + 76., y + 13., 110., "全局自动恢复", 16, INK, true);
    c.badge(Rect(x + 188., y + 16., 92., 22.), rule.mode(), BLUE, LIGHT);
    let note = if rule.quota_alert || rule.auto_resume {
        format!(
            "5 小时剩余 ≤ {}% 或本周剩余 ≤ {}% 时触发",
            rule.hourly, rule.weekly
        )
    } else {
        "每个实例都可以单独设置恢复规则。".into()
    };
    c.t(x + 76., y + 43., w - 386., &note, 13, SUB, false);
    c.button(
        Rect(end - 286., y + 24., 132., 35.),
        &format!("{count} 个备用账号"),
        ("viewCandidates", 0),
        4,
    );
    c.action(
        Rect(end - 138., y + 24., 118., 35.),
        "settings",
        "全局设置",
        ("openRule", 0),
        false,
    );
    let y = y + 109.;
    c.t(
        x,
        y,
        170.,
        &format!("全部实例  ·  {}", m.units.len()),
        16,
        INK,
        true,
    );
    let mut recent = vec![Vec::new(); m.units.len()];
    let mut total = 0;
    for (j, row) in ui.recent.iter().enumerate() {
        if let Some(i) = row.owner(m) {
            recent[i].push(j);
            total += 1;
        }
    }
    if ui.recovery_checked && !ui.loading {
        let mut summary = format!("已读取 {total} 条会话");
        if ui.unreadable > 0 {
            summary.push_str(&format!("  ·  {} 个实例读取失败", ui.unreadable));
        }
        c.right(
            end - 400.,
            y,
            400.,
            &summary,
            13,
            if ui.unreadable > 0 { AMBER } else { SUB },
            false,
        );
    }
    let mut y = y + 43.;
    if m.units.is_empty() {
        c.panel(Rect(x, y, w, 105.));
        c.center(
            Rect(x, y, w, 105.),
            "请先创建实例，再检查可恢复的会话。",
            14,
            SUB,
            false,
        );
        y += 105.;
    }
    for (i, indices) in recent.iter().enumerate() {
        let unit = &m.units[i];
        let folded = ui.folded_units.contains(&unit.profile.id);
        let live = ops
            .get(&unit.profile.id)
            .and_then(|op| op.live.as_ref())
            .and_then(|v| v.try_lock().ok())
            .filter(|v| !v.rows.is_empty() && v.batch != 0);
        let rows = if folded {
            0
        } else {
            live.as_ref()
                .map_or_else(|| indices.len().min(5), |v| v.rows.len())
        };
        let h = 64.
            + if rows > 0 {
                36. + 42. * rows as f32
            } else {
                0.
            };
        if y + h < crate::frame::HEIGHT || y > c.height {
            y += h + 11.;
            continue;
        }
        let op = ops.get(&unit.profile.id);
        if let Some(v) = live.as_deref().filter(|_| !folded) {
            c.panel(Rect(x, y, w, 65.));
            workspace::number(c, Rect(x + 18., y + 18., 28., 28.), unit.number);
            c.t(x + 57., y + 19., 150., &unit.profile.name, 14, INK, true);
            c.hit(Rect(x + 12., y + 10., 191., 44.), ("foldUnit", i));
            c.t(
                x + 210.,
                y + 19.,
                125.,
                &format!("批次 {:03}", v.batch),
                13,
                SUB,
                false,
            );
            batch_toolbar(c, end, y + 14., i, v);
            y = local_rows(c, Rect(x, y + 64., w, 0.), i, v, ui.session_hidden, true) + 11.;
            continue;
        }
        let available = if unit.custom.is_some() {
            spare_count(m, m.rule(i), ops, tasks)
        } else {
            count
        };
        let (status, ink) = readiness(m, i, available, op, tasks);
        c.panel(Rect(x, y, w, h));
        if !indices.is_empty() {
            c.hit(Rect(x + 8., y + 9., w * 0.23 - 14., 46.), ("foldUnit", i));
            c.center(
                Rect(x + w * 0.23 - 29., y + 14., 23., 34.),
                if folded { "›" } else { "⌄" },
                17,
                SUB,
                true,
            );
        }
        workspace::number(c, Rect(x + 18., y + 18., 28., 28.), unit.number);
        c.t(
            x + 57.,
            y + 19.,
            w * 0.23 - 88.,
            &unit.profile.name,
            14,
            INK,
            true,
        );
        c.badge(
            Rect(x + w * 0.23, y + 21., 88., 22.),
            m.rule(i).mode(),
            BLUE,
            LIGHT,
        );
        c.t(
            x + w * 0.23 + 105.,
            y + 19.,
            132.,
            if unit.custom.is_some() {
                "独立规则"
            } else {
                "跟随全局"
            },
            13,
            SUB,
            false,
        );
        c.dot(x + w * 0.51, y + 32., 3., ink);
        c.t(
            x + w * 0.51 + 11.,
            y + 19.,
            w * 0.49 - 205.,
            status,
            13,
            ink,
            true,
        );
        let (name, key) = if op.is_some() {
            ("查看进度", "progress")
        } else if m.account(i).is_none() {
            ("绑定账号", "pick")
        } else {
            ("检查会话", "checkSession")
        };
        c.button(Rect(end - 188., y + 15., 96., 34.), name, (key, i), 4);
        c.action(
            Rect(end - 90., y + 15., 76., 34.),
            "settings",
            "设置",
            ("openRule", i + 1),
            false,
        );
        if rows > 0 {
            let yy = y + 64.;
            c.fill(Rect(x + 16., yy, w - 32., 1.), LINE, 0.);
            for (dx, label) in [
                (18., "项目"),
                (w * 0.23, "最近会话"),
                (w * 0.53, "当前状态"),
                (w * 0.69, "最近更新"),
            ] {
                c.t(x + dx, yy + 4., 120., label, 12, SUB, true);
            }
            if rows < indices.len() {
                c.button(
                    Rect(end - 122., yy + 1., 107., 32.),
                    &format!("全部 {} 条", indices.len()),
                    ("detailRecent", i),
                    4,
                );
            }
            for (n, &j) in indices.iter().take(rows).enumerate() {
                let t = &ui.recent[j].thread;
                let yy = yy + 35. + n as f32 * 42.;
                c.fill(Rect(x + 16., yy, w - 32., 1.), LINE, 0.);
                let linked = n > 0
                    && !t.directory.as_os_str().is_empty()
                    && ui.recent[indices[n - 1]].thread.directory == t.directory;
                if !ui.session_hidden {
                    if linked {
                        c.fill(Rect(x + 26., yy - 10., 1., 31.), LINE, 0.);
                        c.fill(Rect(x + 26., yy + 21., 15., 1.), LINE, 0.);
                    } else {
                        c.glyph("folder", x + 18., yy + 13., 16., SUB);
                        c.t(x + 42., yy + 8., w * 0.23 - 63., &t.project, 13, SUB, false);
                    }
                }
                c.right(
                    x + w * 0.23 - 36.,
                    yy + 8.,
                    29.,
                    &format!("#{}", n + 1),
                    12,
                    SUB,
                    false,
                );
                c.t(
                    x + w * 0.23,
                    yy + 8.,
                    w * 0.30 - 16.,
                    if ui.session_hidden {
                        "标题已隐藏"
                    } else {
                        &t.title
                    },
                    13,
                    INK,
                    true,
                );
                let (tag, color) = workspace::session_status(t.status);
                c.t(x + w * 0.53, yy + 8., w * 0.16 - 12., tag, 13, color, true);
                c.t(
                    x + w * 0.69,
                    yy + 8.,
                    w * 0.31 - 132.,
                    &date(Some(t.updated)),
                    12,
                    SUB,
                    false,
                );
                if unit.profile.last_pid.is_some() {
                    c.button(
                        Rect(end - 122., yy + 4., 107., 34.),
                        "定位窗口",
                        ("viewThread", j),
                        4,
                    );
                } else {
                    c.button(
                        Rect(end - 122., yy + 4., 107., 34.),
                        "查看实例",
                        ("detailRecent", i),
                        4,
                    );
                }
            }
        }
        y += h + 11.;
    }
    c.t(
        x,
        y + 9.,
        w - 180.,
        "检查只读取本机会话，不会切换账号或发送消息。",
        12,
        SUB,
        false,
    );
    c.button(
        Rect(end - 140., y + 5., 140., 34.),
        "全部任务记录  ›",
        ("nav", crate::app::workbench::TASKS),
        4,
    );
    y + 55.
}

pub(super) fn draw(
    c: &mut Canvas,
    m: &Model,
    top: f32,
    scope: Option<usize>,
    operations: &Operations,
    tasks: &Tasks,
) -> f32 {
    let rule = m.scoped_rule(scope);
    let inherited: Vec<_> = (0..m.units.len())
        .filter(|&i| m.units[i].custom.is_none())
        .collect();
    c.heading(
        Rect(28., top + 13., 268., 35.),
        if scope.is_some() {
            "实例恢复规则"
        } else {
            "全局恢复规则"
        },
        26,
        INK,
    );
    c.button(
        Rect(293., top + 13., 128., 35.),
        "返回会话恢复",
        ("recoveryBoard", 0),
        4,
    );
    c.action(
        Rect(565., top + 13., 113., 35.),
        "list",
        "恢复日志",
        ("recoveryLog", 0),
        false,
    );
    let r = Rect(694., top + 13., 274., 35.);
    c.hit(r, ("preferences", 1));
    c.right(
        r.0,
        top + 17.,
        r.2 - 26.,
        &refresh_summary(m),
        13,
        if m.running_interval() == 0 {
            AMBER
        } else {
            SUB
        },
        false,
    );
    c.glyph(
        "settings",
        950.,
        top + 22.,
        16.,
        if c.over(r) { BLUE } else { SUB },
    );
    c.action(
        Rect(982., top + 13., 110., 35.),
        "refresh",
        "刷新额度",
        ("refresh", 0),
        false,
    );
    let y = top + 72.;
    let count = spare_count(m, rule, operations, tasks);
    let left = scopes(c, m, y, scope, inherited.len());
    let left = backups(c, count, left + 16.);
    let right = settings(c, m, scope, y);
    let ids = if scope.is_some() {
        scope.as_slice()
    } else {
        &inherited
    };
    let right = instances(c, m, ids, count, operations, tasks, right + 16.);
    left.max(right) + 18.
}

/// Keep the selected rule and queue bound to the detail page's own unit.
pub(super) fn local(
    c: &mut Canvas,
    m: &Model,
    y: f32,
    i: usize,
    ops: &Operations,
    tasks: &Tasks,
) -> f32 {
    let count = spare_count(m, m.rule(i), ops, tasks);
    c.panel(Rect(28., y, 242., 206.));
    c.t(48., y + 14., 200., "实例恢复规则", 16, INK, true);
    c.t(48., y + 52., 200., &m.units[i].profile.name, 14, SUB, false);
    c.button(
        Rect(48., y + 104., 198., 36.),
        "本实例恢复日志",
        ("recoveryLog", 0),
        0,
    );
    c.button(
        Rect(48., y + 150., 198., 36.),
        "返回恢复进度",
        ("detailTab", 2),
        4,
    );
    let bottom = settings(c, m, Some(i), y);
    instances(c, m, &[i], count, ops, tasks, bottom + 16.) + 18.
}

/// Only read an already available snapshot here. All controls that affect a batch
/// go through the progress dialog, which validates the current batch and row.
pub(super) fn local_progress(
    c: &mut Canvas,
    m: &Model,
    Rect(x, y, w, _): Rect,
    i: usize,
    ops: &Operations,
    tasks: &Tasks,
    ui: &crate::app::workbench::Workbench,
) -> f32 {
    let unit = &m.units[i];
    let rule = m.rule(i);
    let end = x + w;
    let op = ops.get(&unit.profile.id);
    let live = op
        .and_then(|o| o.live.as_ref())
        .and_then(|v| v.try_lock().ok());
    let batch = live.as_deref().filter(|v| !v.rows.is_empty());
    let mode = if rule.batch(unit) {
        "多会话"
    } else if rule.auto_resume {
        "单会话"
    } else {
        rule.mode()
    };
    let suffix = if rule.batch(unit) {
        format!("时，最多并行恢复 {} 条会话。", rule.parallel)
    } else if rule.auto_resume {
        "时触发。".into()
    } else {
        "时提醒，当前不会自动切换账号。".into()
    };
    let note = if rule.auto_resume || rule.quota_alert {
        format!(
            "5 小时剩余 ≤ {}% 或本周剩余 ≤ {}% {suffix}",
            rule.hourly, rule.weekly
        )
    } else {
        format!("可为「{}」单独设置恢复条件。", unit.profile.name)
    };
    c.panel(Rect(x, y, w, 110.));
    c.fill(Rect(x + 22., y + 31., 48., 48.), LIGHT, 12.);
    c.glyph("history", x + 34., y + 43., 24., BLUE);
    c.t(x + 90., y + 22., 80., "自动恢复", 16, INK, true);
    let (ink, fill) = if rule.auto_resume {
        (GREEN, 0xe5f6ef)
    } else if rule.quota_alert {
        (BLUE, LIGHT)
    } else {
        (SUB, BG)
    };
    c.badge(Rect(x + 170., y + 24., 54., 22.), mode, ink, fill);
    c.t(
        x + 252.,
        y + 22.,
        118.,
        if unit.custom.is_some() {
            "独立规则"
        } else {
            "跟随全局"
        },
        12,
        SUB,
        false,
    );
    c.t(x + 90., y + 60., w - 260., &note, 13, SUB, false);
    c.action(
        Rect(end - 154., y + 38., 132., 35.),
        "settings",
        "实例规则",
        ("openRule", i + 1),
        false,
    );
    c.t(
        x,
        y + 145.,
        88.,
        if batch.is_some() {
            "本批进度"
        } else {
            "恢复进度"
        },
        16,
        INK,
        true,
    );

    let top = y + 194.;
    let bottom = if let Some(v) = batch {
        let projects = v
            .rows
            .iter()
            .map(|r| r.project_no)
            .max()
            .unwrap_or_default();
        let caption = format!(
            "批次 {}   ·   {projects} 个项目   ·   {} 条会话",
            v.batch,
            v.rows.len()
        );
        c.t(
            x + 86.,
            y + 146.,
            (w - 545.).max(80.),
            &caption,
            12,
            SUB,
            false,
        );
        batch_toolbar(c, end, y + 138., i, v);
        local_rows(c, Rect(x, top, w, 0.), i, v, ui.session_hidden, false)
    } else if op.is_none() && ui.ended.contains_key(&unit.profile.id) {
        c.panel(Rect(x, top, w, 302.));
        c.center(Rect(x, top + 111., w, 40.), "本批已停止", 18, INK, true);
        c.center(
            Rect(x, top + 157., w, 32.),
            "原会话和本批日志已保留。",
            14,
            SUB,
            false,
        );
        c.button(
            Rect(x + w * 0.5 - 55., top + 208., 110., 36.),
            "本批日志",
            ("liveLog", i),
            0,
        );
        top + 302.
    } else {
        let stopped = unit.profile.last_pid.is_none();
        let (state, tone) = readiness(m, i, spare_count(m, rule, ops, tasks), op, tasks);
        let mut detail = state.to_owned();
        let (title, action, key, icon) = if op.is_some() {
            ("实例操作", "查看进度", "progress", "history")
        } else if let Some(k) = m.account(i) {
            let a = &m.accounts[k];
            if !a.active() {
                ("账号待处理", "切换账号", "pick", "swap")
            } else if let Some(issue) = unit.process_issue {
                detail = issue.into();
                ("需要处理", "最近会话", "detailRecent", "reply")
            } else if stopped {
                detail = format!(
                    "启动{}后，可在这里查看该实例的恢复进度。",
                    unit.profile.name
                );
                ("实例已停止", "启动实例", "run", "play")
            } else {
                let at = now() as f64;
                if let Some((value, _)) = a.remaining(false).filter(|_| {
                    rule.quota_alert
                        && !rule.auto_resume
                        && !rule.hit(a)
                        && tone == SUB
                        && a.limits().current(at)
                        && codexdock_core::quota::fresh(at, a.updated as f64, 0.)
                }) {
                    detail = format!(
                        "5 小时剩余 {}，尚未达到 {}% 的提醒阈值。",
                        crate::diagnostics::recovery::Percent(Some(value)),
                        rule.hourly
                    );
                }
                ("当前没有恢复任务", "最近会话", "detailRecent", "reply")
            }
        } else {
            ("未绑定账号", "绑定账号", "pick", "unbound")
        };
        let mid = x + w / 2.;
        c.panel(Rect(x, top, w, 303.));
        c.fill(Rect(mid - 29., top + 52., 58., 58.), BG, 15.);
        if key == "run" {
            for dx in [-5., 5.] {
                c.line(mid + dx, top + 71., mid + dx, top + 91., SUB, 2.);
            }
        } else {
            c.glyph("guard", mid - 14., top + 67., 28., SUB);
        }
        c.center(
            Rect(x + 22., top + 127., w - 44., 31.),
            title,
            18,
            INK,
            true,
        );
        c.center(
            Rect(x + 22., top + 166., w - 44., 26.),
            &detail,
            14,
            if stopped { SUB } else { tone },
            false,
        );
        c.action(
            Rect(mid - 66., top + 214., 132., 35.),
            icon,
            action,
            (key, i),
            false,
        );
        top + 303.
    };
    let footer = (bottom + 16.).max(y + c.height - crate::frame::FOOT - 214.);
    c.glyph("guard", x + 1., footer + 4., 16., GREEN);
    c.t(
        x + 24.,
        footer,
        w - 156.,
        &format!(
            "恢复操作仅适用于「{}」，不会向未确认的会话重复发送指令。",
            unit.profile.name
        ),
        12,
        SUB,
        false,
    );
    c.button(
        Rect(end - 105., footer - 4., 105., 32.),
        "最近会话  ›",
        ("detailRecent", i),
        4,
    );
    footer + 32.
}

fn local_rows(
    c: &mut Canvas,
    Rect(x, y, w, _): Rect,
    i: usize,
    v: &View,
    hidden: bool,
    compact: bool,
) -> f32 {
    let step = if compact { 44. } else { 59. };
    let dy = (step - 59.) / 2.;
    let h = 44. + v.rows.len() as f32 * step;
    let left = x + 20.;
    let width = w - 40.;
    let thread = left + width * 0.196;
    let state = left + width * 0.46;
    let reason = left + width * 0.61;
    c.panel(Rect(x, y, w, h));
    c.fill(Rect(x + 1., y + 1., w - 2., 43.), BG, 12.);
    for (dx, label) in [
        (left, "项目"),
        (thread, "原会话"),
        (state, "当前状态"),
        (reason, "原因与下一步"),
        (x + w - 130., "操作"),
    ] {
        c.t(dx, y + 9., 108., label, 12, SUB, true);
    }
    for (index, row) in v.rows.iter().enumerate() {
        let top = y + 44. + step * index as f32;
        if top + 59. < crate::frame::HEIGHT || top > c.height {
            continue;
        }
        c.fill(Rect(left, top, width, 1.), LINE, 0.);
        let top = top + dy;
        if index == 0 || v.rows[index - 1].project_no != row.project_no {
            c.glyph("folder", left, top + 20., 17., SUB);
            c.t(
                left + 26.,
                top + 16.,
                thread - left - 36.,
                &if hidden {
                    format!("项目 {}", row.project_no)
                } else {
                    row.project_name()
                },
                13,
                INK,
                true,
            );
        } else {
            c.line(left + 8., top - 10., left + 8., top + 29., LINE, 1.);
            c.line(left + 8., top + 29., left + 21., top + 29., LINE, 1.);
        }
        c.t(
            thread,
            top + 16.,
            36.,
            &format!("#{}", row.number),
            12,
            SUB,
            false,
        );
        c.t(
            thread + 33.,
            top + 16.,
            state - thread - 44.,
            if hidden {
                "原会话"
            } else if row.title.is_empty() {
                "未命名会话"
            } else {
                &row.title
            },
            13,
            INK,
            true,
        );
        let ink = dialogs::status_ink(v, row);
        c.dot(state + 4., top + 29., 3., ink);
        c.t(
            state + 16.,
            top + 16.,
            reason - state - 27.,
            short_stage(v.display_stage(row)),
            13,
            ink,
            true,
        );
        c.t(
            reason,
            top + 16.,
            x + w - 142. - reason,
            &dialogs::status_text(v, row),
            13,
            SUB,
            false,
        );
        c.button(
            Rect(x + w - 144., top + 12., 110., 34.),
            if v.display_stage(row) == Stage::Unknown {
                "核对原会话"
            } else {
                "查看"
            },
            (
                if v.display_stage(row) == Stage::Unknown {
                    "liveCheck"
                } else {
                    "progress"
                },
                if v.display_stage(row) == Stage::Unknown {
                    row.number * 100 + i
                } else {
                    i
                },
            ),
            4,
        );
    }
    y + h
}

fn batch_toolbar(c: &mut Canvas, end: f32, y: f32, i: usize, v: &View) {
    if v.active && !v.cancel {
        if v.dispatching && v.progress().queued > 0 {
            c.button(
                Rect(end - 433., y, 99., 34.),
                if v.paused {
                    "继续派发"
                } else {
                    "暂停派发"
                },
                ("livePause", i),
                0,
            );
        }
        c.button(
            Rect(end - 325., y, 92., 34.),
            "停止本批",
            ("liveStop", i),
            2,
        );
    }
    c.button(Rect(end - 226., y, 98., 34.), "本批日志", ("liveLog", i), 0);
    c.button(
        Rect(end - 120., y, 108., 34.),
        "查看进度",
        ("progress", i),
        4,
    );
}
