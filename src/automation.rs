//! Automation controls use the same rules and quota snapshots as the workspace.
use super::*;

fn scopes(c: &mut Canvas, m: &Model, y: f32, scope: Option<usize>, inherited: usize) -> f32 {
    let h = 66. + 65. * (m.units.len() + 1) as f32;
    c.panel(Rect(28., y, 254., h));
    c.t(48., y + 15., 150., "规则范围", 15, INK, true);
    for j in 0..=m.units.len() {
        let i = j.checked_sub(1);
        let yy = y + 52. + j as f32 * 65.;
        let row = Rect(38., yy, 234., 59.);
        let selected = scope == i;
        if selected || c.over(row) {
            c.fill(row, if selected { LIGHT } else { BG }, 9.);
        }
        let (title, note) = if let Some(i) = i {
            let u = &m.units[i];
            mark(c, 50., yy + 16., u.number, 27.);
            let source = if u.custom.is_some() {
                "独立规则"
            } else {
                "跟随全局"
            };
            let state = if m.rule(i).enabled {
                "提醒开启"
            } else {
                "提醒关闭"
            };
            (u.profile.name.as_str(), format!("{source} · {state}"))
        } else {
            c.glyph("globe", 53., yy + 19., 21., BLUE);
            ("全局规则", format!("{inherited} 个实例跟随"))
        };
        c.t(
            89.,
            yy + 6.,
            154.,
            title,
            14,
            if selected { BLUE } else { INK },
            true,
        );
        c.t(89., yy + 27., 169., &note, 12, SUB, false);
        if selected {
            c.glyph("right", 246., yy + 22., 15., BLUE);
        }
        c.hit(row, ("scope", j));
    }
    y + h
}

fn candidates(c: &mut Canvas, count: usize, y: f32) -> f32 {
    c.panel(Rect(28., y, 254., 224.));
    c.t(48., y + 16., 142., "切号候选", 15, INK, true);
    c.glyph("users", 239., y + 20., 18., SUB);
    c.t(
        48.,
        y + 59.,
        210.,
        &format!("{count} 个备用账号"),
        21,
        if count > 0 { BLUE } else { INK },
        true,
    );
    c.wrap(
        Rect(48., y + 99., 214., 62.),
        "仅推荐最近 10 分钟内刷新过、两项额度都高于阈值的备用账号。已排除降智和过期账号。",
        12,
        SUB,
    );
    let action = Rect(48., y + 170., 214., 35.);
    if count > 0 {
        c.action(action, "list", "查看候选账号", ("viewCandidates", 0), false);
    } else {
        c.action(action, "users", "前往账号库", ("nav", 1), false);
    }
    y + 224.
}

fn alert(c: &mut Canvas, rule: &Rule, source: &str, hint: &str, y: f32) -> f32 {
    c.panel(Rect(298., y, 794., 164.));
    c.t(320., y + 17., 90., "额度提醒", 17, INK, true);
    c.badge(Rect(407., y + 18., 139., 24.), source, BLUE, LIGHT);
    let switch = Rect(959., y + 11., 115., 38.);
    let on = rule.enabled;
    c.right(
        958.,
        y + 17.,
        58.,
        if on { "已开启" } else { "已关闭" },
        13,
        if on { BLUE } else { SUB },
        false,
    );
    c.fill(
        Rect(1027., y + 19., 42., 22.),
        if on {
            BLUE
        } else if c.over(switch) {
            0x94a3bd
        } else {
            0xb9c2d2
        },
        11.,
    );
    c.dot(if on { 1058. } else { 1038. }, y + 30., 8., PAPER);
    c.hit(switch, ("switchAlert", 0));
    c.t(320., y + 50., 750., hint, 13, SUB, false);
    for (x, icon, label, value, ink) in [
        (320., "clock", "5 小时剩余", rule.hourly, BLUE),
        (702., "calendar", "周额度剩余", rule.weekly, TONES[1]),
    ] {
        let r = Rect(x, y + 88., 368., 56.);
        c.fill(r, if c.over(r) { LIGHT } else { BG }, 9.);
        c.glyph(icon, x + 16., y + 107., 18., ink);
        c.t(x + 44., y + 103., 155., label, 14, INK, false);
        c.right(
            x + 201.,
            y + 103.,
            149.,
            &format!("≤ {value}%"),
            20,
            INK,
            true,
        );
        c.hit(r, ("changeRule", 0));
    }
    y + 164.
}

fn instance_status(a: Option<&Account>, rule: &Rule) -> (&'static str, u32, u32) {
    let Some(a) = a else {
        return ("未绑定", SUB, BG);
    };
    if !a.active() {
        (a.access.text(), SUB, BG)
    } else if !rule.enabled {
        ("提醒关闭", SUB, BG)
    } else if rule.hit(a) {
        ("已达阈值", RED, 0xffeeee)
    } else if a.limit(false).is_none() && a.limit(true).is_none() {
        ("暂无额度数据", SUB, BG)
    } else {
        ("未达阈值", GREEN, 0xe5f6ef)
    }
}

fn instances(c: &mut Canvas, m: &Model, ids: &[usize], y: f32) -> f32 {
    let h = 89. + 52. * ids.len().max(1) as f32;
    c.panel(Rect(298., y, 794., h));
    c.t(320., y + 13., 204., "实例状态", 16, INK, true);
    c.right(
        611.,
        y + 13.,
        459.,
        "切换前需要确认，运行中的实例会重启",
        12,
        SUB,
        false,
    );
    if ids.is_empty() {
        c.center(
            Rect(320., y + 44., 750., 70.),
            "当前没有实例使用全局规则",
            13,
            SUB,
            false,
        );
        return y + h;
    }
    for (x, title) in [
        (320., "实例 / 当前账号"),
        (598., "5 小时剩余"),
        (724., "周额度剩余"),
        (850., "提醒状态"),
    ] {
        c.t(x, y + 46., 125., title, 12, SUB, false);
    }
    for (j, &i) in ids.iter().enumerate() {
        let yy = y + 78. + 52. * j as f32;
        if yy + 52. < crate::frame::HEIGHT || yy > c.height {
            continue;
        }
        let unit = &m.units[i];
        let k = m.account(i);
        let a = k.map(|k| &m.accounts[k]);
        let rule = m.rule(i);
        c.fill(Rect(320., yy, 750., 1.), LINE, 0.);
        mark(c, 320., yy + 13., unit.number, 26.);
        c.t(356., yy + 4., 229., &unit.profile.name, 13, INK, true);
        let label = k
            .map(|k| m.account_label(k))
            .unwrap_or_else(|| "尚未绑定账号".into());
        c.t(356., yy + 23., 229., &label, 12, SUB, false);
        for (x, weekly, threshold) in [(598., false, rule.hourly), (724., true, rule.weekly)] {
            let (s, _, left) = quota(a, weekly);
            let low = left.is_some_and(|n| n <= threshold);
            c.t(x, yy + 13., 109., &s, 14, if low { RED } else { INK }, true);
        }
        let (label, fg, bg) = instance_status(a, rule);
        c.badge(Rect(839., yy + 14., 95., 25.), label, fg, bg);
        c.button(Rect(972., yy + 9., 98., 34.), "选择账号", ("pick", i), 4);
    }
    y + h
}

fn prompt(c: &mut Canvas, rule: &Rule, y: f32) -> f32 {
    c.panel(Rect(298., y, 794., 125.));
    c.t(320., y + 16., 149., "会话续跑提示词", 16, INK, true);
    c.t(
        465.,
        y + 16.,
        472.,
        "保存在本机，切换后可粘贴到会话中手动发送",
        12,
        SUB,
        false,
    );
    c.fill(Rect(320., y + 54., 750., 54.), BG, 8.);
    if rule.prompt.is_empty() {
        c.t(
            334.,
            y + 68.,
            680.,
            "编辑规则时可填写续跑提示词",
            13,
            SUB,
            false,
        );
    } else {
        c.wrap(Rect(334., y + 63., 722., 37.), &rule.prompt, 13, INK);
        c.action(
            Rect(962., y + 12., 108., 34.),
            "copy",
            "复制提示词",
            ("copyRulePrompt", 0),
            false,
        );
    }
    y + 125.
}

pub(super) fn draw(c: &mut Canvas, m: &Model, top: f32, scope: Option<usize>) -> f32 {
    let rule = m.scoped_rule(scope);
    let inherited: Vec<_> = (0..m.units.len())
        .filter(|&i| m.units[i].custom.is_none())
        .collect();
    c.t(28., top + 23., 220., "自动化设置", 22, INK, true);
    c.action(
        Rect(844., top + 20., 105., 35.),
        "refresh",
        "刷新额度",
        ("refresh", 0),
        false,
    );
    c.action(
        Rect(960., top + 20., 132., 35.),
        "pen",
        if scope.is_some() {
            "编辑实例规则"
        } else {
            "编辑全局规则"
        },
        ("changeRule", 0),
        true,
    );
    let y = top + 74.;
    let left = scopes(c, m, y, scope, inherited.len());
    let left = candidates(c, m.candidate_ids(rule).count(), left + 16.);
    let (source, hint) = match scope {
        Some(i) if m.units[i].custom.is_some() => {
            c.button(
                Rect(687., top + 20., 142., 35.),
                "恢复全局规则",
                ("inherit", i),
                4,
            );
            (
                format!("实例 {:02} · 独立规则", m.units[i].number),
                "任一项剩余额度达到或低于阈值时，工作台会提醒你。此规则仅适用于当前实例。",
            )
        }
        Some(i) => (
            format!("实例 {:02} · 跟随全局", m.units[i].number),
            "当前使用全局规则。调整开关或保存修改后，此实例会改用独立规则。",
        ),
        None => (
            format!("全局规则 · {} 个实例", inherited.len()),
            "任一项剩余额度达到或低于阈值时，工作台会提醒你选择备用账号。",
        ),
    };
    let right = alert(c, rule, &source, hint, y);
    let ids = if scope.is_some() {
        scope.as_slice()
    } else {
        &inherited
    };
    let right = instances(c, m, ids, right + 16.);
    let right = prompt(c, rule, right + 16.);
    left.max(right) + 18.
}
