//! Recovery settings and the current readiness of each affected instance.
use super::*;
use crate::launch::batch::{Progress, Stage, View};
use std::collections::HashMap;

type Operations = HashMap<String, Operation>;
#[path = "batch_view.rs"]
mod dialogs;
#[path = "rule_editor.rs"]
mod editor;
pub(super) use dialogs::batch_dialog;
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
    c.tile(
        Rect(end - 286., top + 13., 36., 35.),
        "refresh",
        ("refresh", 0),
        false,
    );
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
    c.t(x + 90., y + 60., w - 358., &note, 13, SUB, false);
    c.button(
        Rect(end - 258., y + 38., 98., 35.),
        "备用账号",
        ("viewCandidates", 0),
        4,
    );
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

    if batch.is_none() {
        for (j, (label, key)) in [
            ("恢复日志", ("recoveryLog", 0)),
            ("上次恢复", ("batchLast", i)),
            ("检查会话", ("checkSession", i)),
            ("切换账号", ("pick", i)),
        ]
        .into_iter()
        .enumerate()
        {
            c.button(
                Rect(end - 372. + 94. * j as f32, y + 139., 90., 34.),
                label,
                key,
                4,
            );
        }
    }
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
