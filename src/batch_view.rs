//! Local-only recovery dialogs. Session titles and paths are never log fields.
use super::*;
fn clip_hits(c: &mut Canvas, start: usize, body: Rect) {
    for (r, _) in &mut c.hits[start..] {
        let bottom = (r.1 + r.3).min(body.1 + body.3);
        r.1 = r.1.max(body.1);
        r.3 = (bottom - r.1).max(0.);
    }
}

fn option(c: &mut Canvas, x: f32, y: f32, label: &str, yes: bool, key: &'static str) {
    check(c, x, y + 4., yes, (key, 0));
    c.t(x + 29., y, 335., label, 13, INK, true);
    c.hit(Rect(x + 23., y - 3., 320., 31.), (key, 0));
}

pub(in crate::view) fn batch_settings(
    c: &mut Canvas,
    m: &Model,
    rule: &Rule,
    scope: Option<usize>,
    offset: &mut f32,
) -> f32 {
    let h = (c.height - 54.).clamp(416., 626.);
    let label = scope.map_or_else(
        || "跟随全局的桌面实例".into(),
        |i| format!("实例 {:02}", m.units[i].number),
    );
    let (x, y) = box_head(c, 800., h, &format!("多会话恢复 · {label}"));
    let left = x + 26.;
    let body = Rect(left, y + 70., 746., h - 145.);
    let end = (257. + 45. * m.accounts.len().max(1) as f32 - body.3).max(0.);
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
        "各项目轮流获得名额，超出上限的会话自动排队",
        13,
        SUB,
        false,
    );
    option(
        c,
        left,
        top + 51.,
        "同一工作目录逐条恢复",
        rule.serial_directory,
        "serial",
    );
    option(
        c,
        left + 363.,
        top + 51.,
        "允许倒计时 8 秒后中断运行中的任务",
        rule.allow_interrupt,
        "interrupt",
    );
    c.fill(Rect(left, top + 86., 734., 55.), BG, 7.);
    c.wrap(Rect(left+14.,top+94.,700.,42.),if rule.allow_interrupt{
        "换号会打断正在执行的任务，命令可能已经产生外部影响。仅在确认由本次切换中断后续跑。等待审批或输入时保留整个窗口。"
    }else{
        "默认等待运行中的任务结束。换号后重开原生 Codex，只继续因额度中断的任务。等待审批或输入时保留整个窗口。"
    },13,if rule.allow_interrupt{AMBER}else{SUB});
    c.t(
        left,
        top + 153.,
        350.,
        &format!("允许使用的备用账号  ·  已选 {} 个", rule.backup_ids.len()),
        15,
        INK,
        true,
    );
    if !rule.excluded_projects.is_empty() {
        c.button(
            Rect(left + 535., top + 149., 198., 32.),
            &format!("取消 {} 个项目排除项", rule.excluded_projects.len()),
            ("includeAll", 0),
            4,
        );
    }
    c.wrap(Rect(left,top+186.,721.,49.),"仅勾选获准访问实例全部本地会话的账号。范围包含后续新增的项目。排除目录只能阻止自动续跑，不能隔离账号访问。续跑会执行真实任务并消耗额度。",13,SUB);
    let owners = m.identity_owners();
    if m.accounts.is_empty() {
        c.t(
            left,
            top + 252.,
            550.,
            "请先到账号库添加备用账号",
            14,
            AMBER,
            false,
        );
    }
    for (i, a) in m.accounts.iter().enumerate() {
        let yy = top + 236. + 45. * i as f32;
        if yy + 45. < body.1 || yy > body.1 + body.3 {
            continue;
        }
        let active = rule.backup_ids.contains(&a.id);
        let r = Rect(left, yy, 732., 41.);
        if active || c.over(r) {
            c.fill(r, if active { LIGHT } else { BG }, 6.)
        }
        c.hit(r, ("allowBackup", i));
        check(c, left + 10., yy + 12., active, ("allowBackup", i));
        c.t(
            left + 42.,
            yy + 8.,
            472.,
            &m.account_label(i),
            14,
            INK,
            false,
        );
        let (state, color) = if owners(i).is_some() {
            ("已绑定，空闲后可用", SUB)
        } else if a.eligible(rule) {
            ("可用", GREEN)
        } else {
            ("等待核验或额度恢复", AMBER)
        };
        c.right(left + 519., yy + 9., 197., state, 12, color, false);
    }
    c.pop();
    clip_hits(c, hit_start, body);
    activity::scrollbar(c, body, *offset, end);
    c.fill(Rect(left, y + h - 70., 747., 1.), LINE, 0.);
    c.t(
        left,
        y + h - 48.,
        464.,
        if rule.backup_ids.is_empty() {
            "请先勾选至少一个获准访问本地会话的账号。"
        } else {
            "启用后请重启实例一次。CLI 不参与多会话恢复。"
        },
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
    if rule.backup_ids.is_empty() {
        c.center(
            Rect(x + 634., y + h - 53., 140., 35.),
            "确认启用并保存",
            14,
            SUB,
            true,
        )
    } else {
        c.button(
            Rect(x + 634., y + h - 53., 140., 35.),
            "确认启用并保存",
            ("saveBatch", 0),
            1,
        );
    }
    end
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
    let progress = v.progress();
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
    let note = if v.cancel && v.active {
        "已请求停止，正在核对结果".into()
    } else if v.countdown > 0 {
        format!(
            "{} 秒后中断运行中的任务，可点「取消换号」保留原窗口",
            v.countdown
        )
    } else if v.paused && v.active && progress.queued > 0 {
        "已暂停派发，运行中的任务将继续".into()
    } else {
        v.note.to_string()
    };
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
            let color = match row.stage {
                Stage::Done | Stage::Finished | Stage::Running => GREEN,
                Stage::Failed | Stage::Missing | Stage::Unknown | Stage::Policy => RED,
                Stage::Approval | Stage::Waiting | Stage::Depleted => AMBER,
                Stage::Quota | Stage::Submitted | Stage::Queued => BLUE,
                _ => SUB,
            };
            c.dot(l + 429., yy + 21., 3., color);
            c.t(
                l + 438.,
                yy + 8.,
                184.,
                if v.stop.contains(&row.id) && row.stage.stoppable() {
                    "已请求停止"
                } else {
                    row.stage.label()
                },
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
            if v.active && row.stage.stoppable() {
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
        if v.batch > 0 {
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
