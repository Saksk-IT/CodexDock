//! Recovery settings and the current readiness of each affected instance.
use super::*;
use std::collections::HashMap;

type Operations = HashMap<String, Operation>;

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
    let mode = if rule.auto_resume {
        2
    } else {
        usize::from(rule.quota_alert)
    };
    for (j, (x, w, title, note)) in [
        (308., 202., "关闭", "不提醒，也不换号"),
        (522., 230., "仅提醒", "在工作台提醒你手动切换"),
        (
            764.,
            306.,
            "自动换号并续跑",
            "自动切换备用账号，接着做中断的任务",
        ),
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
        "仅在自动换号后，向因额度中断的原会话发送一次",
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
    y + 307.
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
        return (op.status(), if op.failure().is_some() { RED } else { BLUE });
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
    if unit.restore_from.is_some() {
        return ("等待恢复旧数据", AMBER);
    }
    if let RecoveryCheck::Waiting(note) = unit.recovery_check {
        return (note, AMBER);
    }
    if count == 0 {
        return ("等待备用账号", AMBER);
    }
    if m.refresh == 0 && unit.recovery_check != RecoveryCheck::Pending {
        return ("等待手动刷新", AMBER);
    }
    if unit.recovery_check == RecoveryCheck::Pending {
        return ("等待核验备用账号", BLUE);
    }
    if a.limit(false).is_none() && a.limit(true).is_none() || rule.hit(a) {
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
        "仅处理运行中的实例，任务执行期间暂缓换号",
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
            let (s, _, left) = quota(a, weekly);
            let low = left.is_some_and(|n| n <= threshold);
            c.t(x, yy + 11., 88., &s, 14, if low { RED } else { INK }, true);
        }
        let (label, fg) = readiness(m, i, count, op, tasks);
        let last = unit.last_recovery.as_ref().filter(|_| op.is_none());
        let dy = if last.is_some() { 2. } else { 11. };
        c.dot(732., yy + dy + 13., 3., fg);
        c.t(743., yy + dy, 169., label, 12, fg, true);
        if let Some(last) = last {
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
                "检查会话",
                ("checkSession", i),
                4,
            );
        }
        let (title, key) = if op.is_some() {
            ("查看进度", "progress")
        } else if k.is_none() {
            ("绑定账号", "pick")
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
    c.t(28., top + 15., 310., "自动恢复会话", 22, INK, true);
    c.t(
        28.,
        top + 44.,
        725.,
        "开启后，额度不足时自动切换备用账号，在原会话中继续中断的任务。",
        13,
        SUB,
        false,
    );
    let interval = match m.refresh {
        0 => "仅手动刷新".into(),
        n if n % 60 == 0 => format!("每 {} 分钟检查", n / 60),
        n => format!("每 {n} 秒检查"),
    };
    let r = Rect(812., top + 23., 156., 35.);
    c.hit(r, ("interval", 0));
    c.right(
        812.,
        top + 27.,
        130.,
        &interval,
        13,
        if m.refresh == 0 { AMBER } else { SUB },
        false,
    );
    c.glyph(
        "settings",
        950.,
        top + 32.,
        16.,
        if c.over(r) { BLUE } else { SUB },
    );
    c.action(
        Rect(982., top + 23., 110., 35.),
        "refresh",
        "刷新额度",
        ("refresh", 0),
        false,
    );
    let y = top + 84.;
    let count = m
        .candidate_ids(rule)
        .filter(|&k| !operations.values().any(|op| op.reserves(&m.accounts[k].id)))
        .count();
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
