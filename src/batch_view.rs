//! Local-only recovery dialogs. Session titles and paths are never log fields.
use super::*;
use crate::launch::batch::{QueueWait, Row, PROGRESS_NOTE};
use crate::launch::threads::Status;

fn clip_hits(c: &mut Canvas, start: usize, body: Rect) {
    for (r, _) in &mut c.hits[start..] {
        let bottom = (r.1 + r.3).min(body.1 + body.3);
        r.1 = r.1.max(body.1);
        r.3 = (bottom - r.1).max(0.);
    }
}

fn option(c: &mut Canvas, x: f32, y: f32, label: &str, yes: bool, key: &'static str) {
    check(c, x, y + 4., yes, (key, 0));
    c.t(x + 29., y, 252., label, 13, INK, true);
    c.hit(Rect(x + 23., y - 3., 258., 31.), (key, 0));
}

pub(in crate::view) fn batch_settings(
    c: &mut Canvas,
    m: &Model,
    rule: &Rule,
    scope: Option<usize>,
    offset: &mut f32,
) -> f32 {
    let h = (c.height - 54.).clamp(416., 508.);
    let label = scope.map_or_else(
        || "跟随全局的桌面实例".into(),
        |i| format!("实例 {:02}", m.units[i].number),
    );
    let (x, y) = box_head(c, 800., h, &format!("多会话恢复 · {label}"));
    let left = x + 26.;
    let body = Rect(left, y + 70., 746., h - 145.);
    let end = (350. - body.3).max(0.);
    *offset = offset.clamp(0., end);
    let hit_start = c.hits.len();
    c.clip(body);
    let top = y + 82. - *offset;
    c.t(left, top + 5., 140., "每实例并发上限", 14, INK, true);
    c.button(Rect(left + 134., top, 34., 32.), "−", ("parallel", 0), 4);
    c.center(
        Rect(left + 170., top, 56., 32.),
        &format!("{} 条", rule.parallel),
        14,
        INK,
        true,
    );
    c.button(Rect(left + 228., top, 34., 32.), "+", ("parallel", 1), 4);
    c.t(
        left + 286.,
        top + 5.,
        435.,
        "所有目录共用这个上限。各目录轮流获得名额，超出的会话排队。",
        13,
        SUB,
        false,
    );
    option(
        c,
        left,
        top + 51.,
        "同一工作目录一次只运行 1 条会话",
        rule.serial_directory,
        "serial",
    );
    let example = if rule.parallel == 1 {
        "并发上限为 1，所有目录的会话都要逐条运行。想让多条会话同时运行，请先调高上限。".into()
    } else if rule.serial_directory {
        format!(
            "即使上限为 {} 条，同一目录也只能先运行 1 条。前一条本轮结束后，下一条会自动开始。",
            rule.parallel
        )
    } else {
        "同一目录的会话可以同时运行。如果它们会修改同一批文件，建议勾选左侧选项，避免互相覆盖。"
            .into()
    };
    c.wrap(Rect(left + 286., top + 44., 442., 50.), &example, 13, SUB);
    option(
        c,
        left,
        top + 111.,
        "允许换号时中断任务（倒计时 8 秒）",
        rule.allow_interrupt,
        "interrupt",
    );
    c.wrap(
        Rect(left + 286., top + 104., 442., 66.),
        if rule.allow_interrupt {
            "中断不会撤销已执行的命令。换号后仅续跑因额度或本次换号中断的任务。有会话等待审批或输入时暂不换号。"
        } else {
            "等任务结束后再换号，只续跑因额度中断的任务。有会话等待审批或输入时暂不换号。"
        },
        13,
        if rule.allow_interrupt { AMBER } else { SUB },
    );
    c.fill(Rect(left, top + 173., 734., 1.), LINE, 0.);
    c.t(
        left,
        top + 193.,
        350.,
        "备用账号跟随工作台推荐",
        15,
        INK,
        true,
    );
    if !rule.excluded_projects.is_empty() {
        c.button(
            Rect(left + 535., top + 189., 198., 32.),
            &format!("取消 {} 个项目排除项", rule.excluded_projects.len()),
            ("includeAll", 0),
            4,
        );
    }
    c.wrap(Rect(left,top+227.,722.,49.),"从账号库自动选择空闲、有效且两项额度均高于阈值的账号，排除已标记降智的账号。换号前再次核验，暂无可用账号时自动等待。",13,SUB);
    c.wrap(Rect(left,top+278.,722.,55.),"新加入的账号也会参与推荐。换入的账号可访问本实例的本地会话，排除项目只能阻止自动续跑。续跑会执行真实任务并消耗额度。",13,SUB);
    c.pop();
    clip_hits(c, hit_start, body);
    activity::scrollbar(c, body, *offset, end);
    c.fill(Rect(left, y + h - 70., 747., 1.), LINE, 0.);
    c.t(
        left,
        y + h - 48.,
        464.,
        "仅支持桌面实例。并发设置从下一批生效。退出后原窗口和任务会保留。",
        12,
        SUB,
        false,
    );
    c.button(
        Rect(x + 529., y + h - 53., 92., 35.),
        "取消",
        ("back", 0),
        0,
    );
    c.button(
        Rect(x + 634., y + h - 53., 140., 35.),
        "确认启用并保存",
        ("saveBatch", 0),
        1,
    );
    end
}

pub(super) fn status_ink(v: &View, row: &Row) -> u32 {
    match v.display_stage(row) {
        Stage::Done | Stage::Finished | Stage::Running => GREEN,
        Stage::Failed | Stage::Missing | Stage::Unknown | Stage::Policy => RED,
        Stage::Approval | Stage::Waiting | Stage::Depleted => AMBER,
        Stage::Quota | Stage::Submitted | Stage::Queued => BLUE,
        _ => SUB,
    }
}

pub(super) fn status_text(v: &View, row: &Row) -> String {
    if let Some(status) = v.later_turn(row) {
        return match status {
            Status::Running => "新一轮 · 执行中",
            Status::Waiting => "新一轮 · 等待交互",
            Status::Done => "新一轮 · 已完成",
            Status::Failed => "新一轮 · 执行失败",
            Status::Stopped => "新一轮 · 已停止",
            Status::Unknown => "新一轮 · 待核对",
        }
        .into();
    }
    if v.active && (v.cancel || v.stop.contains(&row.id)) && row.stage.stoppable() {
        return "已请求停止".into();
    }
    if row.stage != Stage::Queued {
        return v.display_stage(row).label().into();
    }
    if v.history || !v.active || v.handoff || v.settings_changed {
        return "未发送续跑指令".into();
    }
    if v.paused {
        return "已暂停派发".into();
    }
    if !v.dispatching {
        return "等待 Codex 就绪".into();
    }
    v.waits
        .get(&row.id)
        .map_or_else(|| "正在核对会话".into(), ToString::to_string)
}

fn progress_note(v: &View, progress: Progress) -> String {
    if v.cancel && v.active {
        return "已请求停止，正在核对结果".into();
    }
    if v.countdown > 0 {
        return format!(
            "{} 秒后中断运行中的任务，可点「取消换号」保留原窗口",
            v.countdown
        );
    }
    if v.paused && v.active && progress.queued > 0 {
        return "已暂停发送续跑指令。点击右上角「继续派发」即可恢复，已开始的任务不受影响。".into();
    }
    if !v.active || v.handoff || v.settings_changed || v.note != PROGRESS_NOTE || progress.stopping
    {
        return v.note.into();
    }
    // Surface anything that needs the user's attention before routine waits.
    let Some((row, reason)) = v
        .rows
        .iter()
        .filter(|r| r.stage == Stage::Queued)
        .filter_map(|r| v.waits.get(&r.id).map(|reason| (r, reason)))
        .min_by_key(|(_, reason)| {
            !matches!(reason, QueueWait::NeedsInput(_) | QueueWait::Unconfirmed(_))
        })
    else {
        return v.note.into();
    };
    match reason {
        QueueWait::SameDirectory(n) if progress.queued == 1 => format!(
            "同一工作目录一次只运行 1 条会话。#{n} 本轮结束后，#{} 会自动开始，无需手动重发。",
            row.number
        ),
        QueueWait::SameDirectory(_) | QueueWait::DirectoryBusy => {
            "同一工作目录一次只运行 1 条会话。该目录的任务结束后，下一条会自动开始。".into()
        }
        QueueWait::NeedsInput(n) => {
            format!("请打开 #{n} 处理审批或回复提问。它本轮结束后，同目录的下一条会话会自动开始。")
        }
        QueueWait::Unconfirmed(n) => {
            format!("请打开 #{n} 核对任务状态。确认它已结束前，同目录的会话会继续排队。")
        }
        QueueWait::Limit(n) => {
            format!("这个实例最多同时运行 {n} 条会话。有空位后，下一条会自动开始，无需手动重发。")
        }
    }
}

pub(in crate::view) fn batch_dialog(
    c: &mut Canvas,
    m: &Model,
    i: usize,
    v: &View,
    offset: &mut f32,
) -> f32 {
    let h = (c.height - 54.).clamp(339., 624.);
    let unit = &m.units[i];
    let progress = v.display_progress();
    let title = if v.history {
        "上次恢复"
    } else if v.active && progress.tracking() {
        "续跑进度"
    } else if v.active || v.batch > 0 {
        "恢复进度"
    } else {
        "检查全部会话"
    };
    let (x, y) = box_head(
        c,
        954.,
        h,
        &format!(
            "{} · 实例 {:02}   {}",
            title, unit.number, unit.profile.name
        ),
    );
    let l = x + 26.;
    if v.active && v.dispatching && !v.cancel && progress.queued > 0 {
        c.button(
            Rect(x + 644., y + 17., 105., 34.),
            if v.paused {
                "继续派发"
            } else {
                "暂停派发"
            },
            ("pauseBatch", 0),
            4,
        );
    }
    if v.active {
        c.button(
            Rect(x + 760., y + 17., 117., 34.),
            if v.dispatching {
                "停止本批"
            } else {
                "取消换号"
            },
            ("stopBatch", 0),
            2,
        );
    } else {
        c.button(
            Rect(x + 757., y + 17., 117., 34.),
            if v.history {
                "检查全部"
            } else {
                "上次恢复"
            },
            (
                if v.history {
                    "checkSession"
                } else {
                    "batchLast"
                },
                i,
            ),
            4,
        );
    }
    let projects = v
        .rows
        .iter()
        .map(|r| r.project_no)
        .max()
        .unwrap_or_default();
    let count = |s| v.rows.iter().filter(|r| r.stage == s).count();
    let detail = if v.active || v.history || v.batch > 0 {
        format!(
            "{} 个项目 · {} 条会话    排队 {}    待确认 {}    执行中 {}    等待交互 {}    本轮完成 {}    待核对 {}",
            projects,
            v.rows.len(),
            progress.queued,
            progress.sending + progress.submitted,
            progress.running,
            progress.waiting,
            progress.done,
            progress.unknown
        )
    } else {
        format!(
            "{} 个项目  ·  {} 条会话     额度中断 {}    运行 {}    等待交互 {}",
            projects,
            v.rows.len(),
            count(Stage::Quota),
            count(Stage::Active),
            count(Stage::Approval)
        )
    };
    c.t(l, y + 80., 730., &detail, 15, INK, true);
    if v.batch > 0 {
        c.button(
            Rect(x + 800., y + 78., 125., 32.),
            "本批日志",
            ("batchLog", 0),
            4,
        );
    }
    let note = progress_note(v, progress);
    c.t(
        l,
        y + 110.,
        892.,
        &note,
        13,
        if v.countdown > 0 { RED } else { SUB },
        false,
    );
    let body = Rect(l, y + 148., 902., h - 218.);
    let mut prev = 0;
    let height = v
        .rows
        .iter()
        .map(|r| {
            let group = prev != r.project_no;
            prev = r.project_no;
            if group {
                91.
            } else {
                45.
            }
        })
        .sum::<f32>();
    let end = (height - body.3).max(0.);
    *offset = offset.clamp(0., end);
    let hit_start = c.hits.len();
    c.clip(body);
    if v.rows.is_empty() {
        c.center(
            body,
            if v.done {
                "本次没有可展示的本地会话"
            } else {
                "正在加载会话…"
            },
            14,
            SUB,
            false,
        );
    }
    let mut yy = body.1 - *offset;
    prev = 0;
    for (j, row) in v.rows.iter().enumerate() {
        if yy > body.1 + body.3 {
            break;
        }
        if row.project_no != prev {
            prev = row.project_no;
            c.fill(Rect(l, yy, 889., 42.), BG, 6.);
            c.t(
                l + 12.,
                yy + 9.,
                218.,
                &format!("{:02}    {}", prev, row.project_name()),
                14,
                INK,
                true,
            );
            c.t(l + 238., yy + 10., 517., &row.directory(), 12, SUB, false);
            if v.batch > 0 {
                c.button(
                    Rect(l + 767., yy + 6., 108., 30.),
                    "项目日志",
                    ("projectLog", j),
                    4,
                );
            } else if v.done {
                c.button(
                    Rect(l + 767., yy + 6., 108., 30.),
                    if row.stage == Stage::Excluded {
                        "恢复此目录"
                    } else {
                        "排除此目录"
                    },
                    ("excludeProject", j),
                    4,
                );
            }
            yy += 46.;
        }
        if yy + 44. >= body.1 {
            let label = if row.title.is_empty() {
                "未命名会话"
            } else {
                &row.title
            };
            c.t(
                l + 17.,
                yy + 8.,
                42.,
                &format!("#{}", row.number),
                12,
                SUB,
                false,
            );
            c.t(l + 62., yy + 8., 351., label, 13, INK, false);
            let color = status_ink(v, row);
            c.dot(l + 429., yy + 21., 3., color);
            c.t(
                l + 438.,
                yy + 8.,
                184.,
                &status_text(v, row),
                13,
                color,
                true,
            );
            if unit.profile.last_pid.is_some() {
                c.button(
                    Rect(l + 632., yy + 5., 77., 32.),
                    "打开",
                    ("openThread", j),
                    4,
                );
            }
            if v.batch > 0 {
                c.button(Rect(l + 717., yy + 5., 73., 32.), "日志", ("rowLog", j), 4);
            }
            if v.can_stop(row) {
                c.button(Rect(l + 798., yy + 5., 77., 32.), "停止", ("stopRow", j), 2);
            }
            c.fill(Rect(l + 12., yy + 43., 863., 1.), LINE, 0.);
        }
        yy += 45.;
    }
    c.pop();
    clip_hits(c, hit_start, body);
    activity::scrollbar(c, body, *offset, end);
    c.fill(Rect(l, y + h - 65., 899., 1.), LINE, 0.);
    c.t(
        l,
        y + h - 45.,
        606.,
        if v.rows.iter().any(|r| v.later_turn(r).is_some()) {
            "「新一轮」表示原会话有后续任务，计入上方统计，不受「停止本批」影响。"
        } else if v.batch > 0 {
            "只停止本批发起的轮次。状态不明时不会自动重发。"
        } else {
            "已完成、手动停止、已归档和其他实例的会话不会收到续跑指令。"
        },
        12,
        SUB,
        false,
    );
    if v.resumable {
        c.button(
            Rect(x + 649., y + h - 50., 155., 34.),
            "继续未发送的队列",
            ("resumeQueue", 0),
            4,
        );
    }
    c.button(
        Rect(x + 819., y + h - 50., 106., 34.),
        "关闭",
        ("back", 0),
        1,
    );
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_queue_explains_what_to_wait_for_and_when_to_act() {
        let mut row = Row::default();
        row.number = 2;
        row.stage = Stage::Queued;
        let mut v = View {
            active: true,
            dispatching: true,
            note: PROGRESS_NOTE,
            rows: vec![row.clone()],
            ..Default::default()
        };
        let note = |v: &View| progress_note(v, v.progress());
        v.waits.insert(row.id, QueueWait::SameDirectory(1));
        assert_eq!(status_text(&v, &row), "同目录 · 等 #1 本轮结束");
        assert!(note(&v).contains("#1 本轮结束后，#2 会自动开始"));

        v.waits.insert(row.id, QueueWait::Limit(5));
        assert!(status_text(&v, &row).contains("上限（5 条）"));
        assert!(note(&v).contains("有空位后"));
        v.waits.insert(row.id, QueueWait::NeedsInput(1));
        assert!(note(&v).contains("打开 #1 处理审批"));
        v.paused = true;
        assert_eq!(status_text(&v, &row), "已暂停派发");
        assert!(note(&v).contains("继续派发"));
        v.stop.insert(row.id);
        assert_eq!(status_text(&v, &row), "已请求停止");
        v.active = false;
        v.history = true;
        v.note = "上次记录";
        assert_eq!(status_text(&v, &row), "未发送续跑指令");
        assert_eq!(note(&v), "上次记录");
    }
}
