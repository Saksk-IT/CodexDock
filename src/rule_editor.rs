use super::*;
use crate::app::rules::RuleDraft;

fn rule_switch(
    c: &mut Canvas,
    x: f32,
    y: f32,
    title: &str,
    description: &str,
    active: bool,
    key: &'static str,
) {
    let r = Rect(x, y, 688., 48.);
    c.hit(r, (key, 0));
    if c.over(r) {
        c.fill(r, BG, 6.);
    }
    c.t(x, y - 1., 610., title, 13, INK, true);
    c.t(x, y + 21., 645., description, 12, SUB, false);
    c.fill(
        Rect(x + 648., y + 9., 36., 20.),
        if active { BLUE | FIXED } else { 0xc4cfdf },
        10.,
    );
    c.fill(
        Rect(x + if active { 666. } else { 650. }, y + 11., 16., 16.),
        PAPER | FIXED,
        8.,
    );
}

pub(in crate::view) fn rule_editor(c: &mut Canvas, m: &Model, d: &RuleDraft) {
    let r = &d.rule;
    let mode = d.mode();
    let automatic = mode >= 3;
    let consent = d.needs_consent(m);
    let h = if automatic {
        (if d.scope.is_none() { 686_f32 } else { 692_f32 }).min(c.height - 50.)
    } else {
        498.
    };
    let Some((title, note)) = (match d.scope {
        Some(i) => m.units.get(i).map(|u| {
            (
                format!("实例恢复规则  ·  {}", u.profile.name),
                format!(
                    "仅对「{}」生效。其他实例的恢复方式保持不变。",
                    u.profile.name
                ),
            )
        }),
        None => Some((
            "全局恢复规则".into(),
            "适用于跟随全局设置的实例。已有独立规则的实例不受影响。".into(),
        )),
    }) else {
        return;
    };
    let (x, y) = box_head(c, 742., h, &title);
    let l = x + 27.;
    let foot = y + h - 68.;
    let compact = if automatic { (692. - h) / 64. } else { 0. };
    let modes = if d.scope.is_none() {
        y + 90.
    } else {
        c.t(l, y + 86. - 10. * compact, 684., &note, 13, SUB, false);
        y + 127. - 15. * compact
    };
    c.fill(Rect(l, modes, 688., 37.), 0xe3e9f2, 8.);
    let first = usize::from(d.scope.is_none());
    let width = 682. / (5 - first) as f32;
    for (i, name) in ["跟随全局", "关闭", "仅提醒", "单会话恢复", "多会话恢复"]
        .iter()
        .enumerate()
        .skip(first)
    {
        let rect = Rect(l + 3. + width * (i - first) as f32, modes + 3., width, 31.);
        c.hit(rect, ("draftMode", i));
        if mode == i || c.over(rect) {
            c.fill(rect, if mode == i { PAPER } else { LIGHT }, 6.);
        }
        c.center(
            rect,
            name,
            13,
            if mode == i { BLUE } else { SUB },
            mode == i,
        );
    }
    let desc = match mode {
        0 => "保存后移除当前实例的独立设置。更改全局规则时，本实例会同步使用新设置。",
        1 => "不进行自动换号和恢复。仍可在会话总览手动恢复。",
        2 => "任一剩余额度达到阈值时提醒，保留当前账号。",
        3 => "恢复最近一条符合条件的会话。等待审批或输入时暂不换号。",
        _ if r.serial_directory => "不同项目可并行恢复，同一目录每次执行一条。",
        _ => "不同项目轮流分配名额，同一目录允许同时执行多条。",
    };
    let explanation = if d.scope.is_none() {
        format!("{desc}  {note}")
    } else {
        desc.into()
    };
    c.t(
        l,
        modes + 49. - 4. * compact,
        688.,
        &explanation,
        13,
        SUB,
        false,
    );
    if mode <= 1 {
        c.fill(Rect(l, y + 224., 688., 88.), BG, 9.);
        if d.inherit {
            let g = &m.global;
            c.t(
                l + 18.,
                y + 236.,
                580.,
                &format!("当前生效     {}", g.mode()),
                14,
                INK,
                true,
            );
            c.t(
                l + 18.,
                y + 269.,
                646.,
                &format!(
                    "5 小时剩余 ≤ {}% 或本周剩余 ≤ {}% 时触发。{}",
                    g.hourly,
                    g.weekly,
                    if g.auto_resume {
                        "将自动换号、重启并发送续跑提示词。"
                    } else if g.quota_alert {
                        "仅通知，不自动换号。"
                    } else {
                        "全局自动处理已关闭。"
                    }
                ),
                13,
                SUB,
                false,
            );
        } else {
            c.t(
                l + 18.,
                y + 253.,
                644.,
                "保存后，此范围的自动提醒与自动恢复将关闭。",
                14,
                SUB,
                false,
            );
        }
    } else {
        let top = modes + 87. - 12. * compact;
        c.t(l, top, 248., "触发条件", 15, INK, true);
        let row = top + 39. - 6. * compact;
        for (dx, caption, value) in [
            (0., "5 小时剩余 ≤", r.hourly),
            (235., "本周剩余 ≤", r.weekly),
        ] {
            c.t(l + dx, row + 4., 98., caption, 13, INK, false);
            c.button(
                Rect(l + dx + 101., row, 113., 35.),
                &format!("{value}%     ⌄"),
                ("draftLimit", 0),
                0,
            );
        }
        if automatic {
            c.t(l + 467., row + 4., 90., "并发会话", 13, INK, false);
            let num = Rect(l + 570., row, 114., 35.);
            c.outline(num, LINE, 8.);
            c.center(
                num,
                &format!("{} 条", if mode == 4 { r.parallel } else { 1 }),
                13,
                INK,
                false,
            );
            if mode == 4 {
                c.button(
                    Rect(num.0 + 2., row + 2., 28., 31.),
                    "−",
                    ("parallel", 0),
                    4,
                );
                c.button(
                    Rect(num.0 + 84., row + 2., 28., 31.),
                    "+",
                    ("parallel", 1),
                    4,
                );
            }
            let options = row + 65. - 13. * compact;
            c.fill(Rect(l, options - 12. + compact * 5., 688., 1.), LINE, 0.);
            if mode == 4 {
                rule_switch(
                    c,
                    l,
                    options,
                    "同一工作目录逐条恢复",
                    "启用时，同一目录内其余会话等待前一条结束。",
                    r.serial_directory,
                    "serial",
                );
                rule_switch(
                    c,
                    l,
                    options + 53. - 3. * compact,
                    "允许中断运行中的任务",
                    "换号前倒计时 8 秒。中断不会撤销已执行的命令。等待审批或输入时暂不换号。",
                    r.allow_interrupt,
                    "interrupt",
                );
            } else {
                c.t(l, options, 550., "使用工作台推荐的备用账号", 14, INK, true);
                c.wrap(Rect(l,options+30.,670.,50.),"仅在满足恢复条件时自动切换账号并重启。续跑提示词将发送到原会话，请避免填写账号或密钥。",13,SUB);
            }
            c.t(l, foot - 191., 688., "续跑指令", 13, INK, true);
            let field = Rect(l, foot - 160., 688., 40.);
            c.hit(field, ("draftPrompt", 0));
            c.outline(field, if c.over(field) { BLUE } else { LINE }, 8.);
            c.t(
                l + 12.,
                field.1 + 7.,
                635.,
                &r.prompt.replace(['\r', '\n'], " "),
                13,
                INK,
                false,
            );
            c.glyph("edit", l + 656., field.1 + 12., 16., SUB);
        }
    }
    if consent {
        let warn = Rect(l, foot - 100., 688., 78.);
        c.fill(warn, 0xfff1dd, 9.);
        c.hit(warn, ("ruleConsent", 0));
        check(c, l + 15., warn.1 + 16., d.confirmed, ("ruleConsent", 0));
        c.t(
            l + 44.,
            warn.1 + 9.,
            630.,
            "我确认自动换号、重启，并允许推荐账号访问这些项目和本地会话。",
            13,
            INK,
            true,
        );
        c.t(
            l + 44.,
            warn.1 + 39.,
            635.,
            "新加入的账号也会参与推荐。续跑会发送提示词、执行真实任务并消耗额度。",
            13,
            SUB,
            false,
        );
    }
    c.fill(Rect(x + 1., foot, 740., 1.), LINE, 0.);
    if automatic {
        c.button(
            Rect(l, foot + 16., 116., 36.),
            "复制提示词",
            ("copyRulePrompt", 0),
            4,
        );
    }
    if mode == 4 && !r.excluded_projects.is_empty() {
        c.button(
            Rect(l + 126., foot + 16., 188., 36.),
            &format!("取消 {} 个项目排除项", r.excluded_projects.len()),
            ("includeAll", 0),
            4,
        );
    }
    c.button(Rect(x + 482., foot + 16., 76., 36.), "取消", ("back", 0), 0);
    let save = Rect(x + 568., foot + 16., 150., 36.);
    let caption = if consent {
        "确认启用并保存"
    } else if d.scope.is_some() {
        "保存实例规则"
    } else {
        "保存全局规则"
    };
    if consent && !d.confirmed {
        c.fill(save, BG, 8.);
        c.center(save, caption, 13, SUB, true);
    } else {
        c.button(save, caption, ("saveRule", 0), 1);
    }
}
