//! Direct2D panels for the three account activity pages in the original canvas.
use super::*;
use std::collections::HashSet;

pub(super) fn compose(
    c: &mut Canvas,
    m: &Model,
    ids: &[usize],
    d: &crate::app::composer::TaskDraft,
) {
    let wake = d.wake();
    let count = d.selected.len();
    if d.confirming {
        let (x, y) = box_head(
            c,
            594.,
            260.,
            if wake {
                "确认提前唤醒？"
            } else {
                "确认发送测智任务？"
            },
        );
        c.glyph(
            if wake { "alarm" } else { "lab" },
            x + 29.,
            y + 104.,
            22.,
            BLUE,
        );
        let summary = if wake {
            format!("将向 {count} 个备用账号各发送一条唤醒请求。发送前会复查额度。")
        } else {
            format!(
                "将向 {count} 个账号各发送一条请求，使用 {} · {}。",
                d.settings.model, d.settings.effort
            )
        };
        c.t(x + 66., y + 98., 510., &summary, 14, INK, true);
        c.t(
            x + 29.,
            y + 141.,
            544.,
            "发送会消耗所选账号的额度。任务进入队列后请勿重复提交。",
            13,
            SUB,
            false,
        );
        c.fill(Rect(x + 1., y + 192., 592., 1.), LINE, 0.);
        c.button(
            Rect(x + 349., y + 208., 76., 36.),
            "返回",
            ("reviseTask", 0),
            0,
        );
        c.button(
            Rect(x + 435., y + 208., 132., 36.),
            "确认发送",
            ("dispatchTask", 0),
            1,
        );
        return;
    }
    let (x, y) = box_head(c, 624., 548., "新建任务");
    let l = x + 27.;
    c.fill(Rect(l, y + 88., 570., 36.), 0xe3e9f2, 8.);
    for (i, caption) in ["自定义测智", "鹈鹕测试", "提前唤醒"]
        .into_iter()
        .enumerate()
    {
        let r = Rect(l + 3. + i as f32 * 188., y + 91., 188., 30.);
        c.hit(r, ("composeMode", i));
        if d.mode == i || c.over(r) {
            c.fill(r, if d.mode == i { PAPER } else { LIGHT }, 6.);
        }
        c.center(
            r,
            caption,
            13,
            if d.mode == i { BLUE } else { SUB },
            d.mode == i,
        );
    }
    if wake {
        c.t(l, y + 143., 92., "唤醒提示词", 13, SUB, true);
        let r = Rect(l + 94., y + 138., 476., 36.);
        c.hit(r, ("editTask", 0));
        c.outline(r, if c.over(r) { BLUE } else { LINE }, 8.);
        c.t(
            r.0 + 12.,
            r.1 + 5.,
            421.,
            &d.prompt().replace(['\n', '\r'], " "),
            13,
            INK,
            false,
        );
        c.glyph("edit", r.0 + 446., r.1 + 10., 16., SUB);
        c.fill(Rect(l, y + 194., 570., 96.), BG, 8.);
        c.wrap(Rect(l+14.,y+207.,540.,75.),"仅向 5 小时额度剩余 100% 且重置时间已到或未提供的备用账号发送。周额度用完、普通请求不可用或标记为降智时跳过。发送前会复查额度。",13,SUB);
    } else {
        c.t(l, y + 144., 42., "模型", 13, SUB, false);
        c.t(l + 310., y + 144., 70., "推理强度", 13, SUB, false);
        for (dx, w, value) in [
            (48., 240., &d.settings.model),
            (382., 188., &d.settings.effort),
        ] {
            let r = Rect(l + dx, y + 139., w, 36.);
            c.hit(r, ("editTask", 0));
            c.outline(r, if c.over(r) { BLUE } else { LINE }, 8.);
            c.t(r.0 + 12., r.1 + 5., w - 45., value, 13, INK, false);
            c.glyph("edit", r.0 + w - 27., r.1 + 10., 16., SUB);
        }
        c.t(l, y + 191., 180., "测试内容", 13, INK, true);
        let prompt = Rect(l, y + 221., 570., 68.);
        c.hit(prompt, ("editTask", 0));
        c.outline(prompt, if c.over(prompt) { BLUE } else { LINE }, 8.);
        c.wrap(Rect(l + 12., y + 230., 509., 50.), d.prompt(), 13, INK);
        c.glyph("edit", l + 543., y + 233., 16., SUB);
    }
    let start = d.offset.min(ids.len().saturating_sub(1) / 3 * 3);
    let y0 = y + 305.;
    c.t(
        l,
        y0,
        178.,
        &format!("已选账号   {count} / {}", ids.len()),
        14,
        INK,
        true,
    );
    c.button(
        Rect(l + 180., y0 - 2., 95., 30.),
        "全选 / 取消",
        ("taskAll", 0),
        4,
    );
    if start > 0 {
        c.button(
            Rect(l + 335., y0 - 2., 69., 29.),
            "上一页",
            ("taskPage", start - 3),
            4,
        );
    }
    if ids.len() > start + 3 {
        c.button(
            Rect(l + 412., y0 - 2., 69., 29.),
            "下一页",
            ("taskPage", start + 3),
            4,
        );
    }
    c.button(
        Rect(l + 483., y0 - 2., 88., 29.),
        "完整列表",
        ("fullTask", 0),
        4,
    );
    if ids.is_empty() {
        c.center(
            Rect(l, y + 341., 570., 95.),
            if wake {
                "暂无已验证的备用账号"
            } else {
                "请在账号库中添加并验证账号"
            },
            13,
            SUB,
            false,
        );
    }
    for (i, &k) in ids.iter().skip(start).take(3).enumerate() {
        let a = &m.accounts[k];
        let selected = d.selected.contains(&a.id);
        let ok = d.enabled(a);
        let row = Rect(l, y + 338. + i as f32 * 34., 570., 34.);
        if ok || selected {
            c.hit(row, ("taskAccount", k));
            if c.over(row) {
                c.fill(row, BG, 6.);
            }
            check(c, l + 3., row.1 + 8., selected, ("taskAccount", k));
        }
        c.t(
            l + 29.,
            row.1 + 4.,
            239.,
            &m.account_label(k),
            13,
            if ok { INK } else { SUB },
            false,
        );
        c.t(
            l + 277.,
            row.1 + 4.,
            135.,
            m.owner(k)
                .map_or("备用账号", |j| m.units[j].profile.name.as_str()),
            12,
            SUB,
            false,
        );
        let status = if wake {
            a.wake_blocker().map_or("可唤醒", |v| v.0)
        } else {
            "可发送"
        };
        c.center(
            Rect(l + 412., row.1, 158., 34.),
            status,
            12,
            if ok { GREEN } else { 0xaa5110 },
            false,
        );
        c.fill(Rect(l, row.1 + 33., 570., 1.), LINE, 0.);
    }
    let skipped = d.library.iter().filter(|(_, active)| !active).count();
    let warning = if skipped > 0 {
        format!("跳过 {skipped} 个未验证账号。发送将消耗额度。打开完整列表会保留勾选并重置草稿。")
    } else {
        "每个可用账号各发送一次请求，会消耗额度。打开完整列表会保留勾选并重置草稿。".into()
    };
    c.t(l, y + 444., 562., &warning, 12, SUB, false);
    c.fill(Rect(x + 1., y + 480., 622., 1.), LINE, 0.);
    c.button(Rect(x + 421., y + 496., 76., 36.), "取消", ("back", 0), 0);
    let next = Rect(x + 508., y + 496., 92., 36.);
    if count > 0 {
        c.button(next, "继续", ("reviewTask", 0), 1);
    } else {
        c.fill(next, BG, 8.);
        c.center(next, "继续", 13, SUB, true);
    }
}

/// Secondary account selection for testing and wake-up. Both task modes
/// keep the same row geometry and the original eligibility and submit paths.
pub(super) fn recipients(
    c: &mut Canvas,
    m: &Model,
    top: f32,
    ids: &[usize],
    selected: &HashSet<usize>,
    mode: Option<bool>,
    tested: &HashSet<String>,
) -> f32 {
    let wake = mode.is_none();
    let eligible = ids
        .iter()
        .filter(|&&k| !wake || m.accounts[k].can_wake())
        .count();
    let x = 32.;
    let end = WIDTH - 32.;
    let w = end - x;
    c.heading(
        Rect(x, top + 13., 260., 35.),
        if wake { "提前唤醒" } else { "账号测智" },
        26,
        INK,
    );
    c.t(
        x + 132.,
        top + 19.,
        302.,
        &format!("已选 {} / {eligible} 个账号", selected.len()),
        13,
        SUB,
        false,
    );
    c.button(
        Rect(end - 374., top + 13., 103., 35.),
        "返回任务记录",
        ("nav", crate::app::workbench::TASKS),
        4,
    );
    c.action(
        Rect(end - 260., top + 13., 110., 35.),
        "history",
        if wake { "唤醒记录" } else { "测试记录" },
        ("history", 0),
        false,
    );
    let send = Rect(end - 140., top + 13., 140., 35.);
    let label = if wake { "提前唤醒" } else { "开始测试" };
    if !selected.is_empty() {
        c.action(
            send,
            if wake { "alarm" } else { "lab" },
            label,
            ("send", 0),
            true,
        );
    } else {
        c.fill(send, LIGHT, 8.);
        c.center(send, label, 13, SUB, true);
    }
    let tools = top + 73.;
    if let Some(custom) = mode {
        c.fill(Rect(x, tools, 312., 36.), LINE, 8.);
        for (k, dx, title) in [(1, 3., "自定义测智"), (0, 156., PELICAN_LABEL)] {
            let r = Rect(x + dx, tools + 3., 153., 30.);
            let on = custom == (k == 1);
            if on || c.over(r) {
                c.fill(r, PAPER, 6.);
            }
            c.hit(r, ("mode", k));
            if k == 0 {
                c.bird(Rect(r.0 + 7., r.1 + 6., 27., 18.));
            }
            c.center(
                Rect(r.0 + 16., r.1, 131., 30.),
                title,
                13,
                if on { BLUE } else { SUB },
                on,
            );
        }
        for (dx, label, key) in [
            (515., "全选降智账号", "selectFlagged"),
            (652., "全选非降智账号", "selectUnflagged"),
            (790., "选中备用账号", "reserve"),
        ] {
            c.button(Rect(x + dx, tools, 132., 35.), label, (key, 0), 4);
        }
    } else {
        c.t(x, tools + 4., 94., "唤醒提示词", 14, INK, true);
        c.badge(
            Rect(x + 100., tools + 6., 68., 24.),
            DEFAULT_WAKE_PROMPT,
            BLUE,
            LIGHT,
        );
        c.t(
            x + 184.,
            tools + 4.,
            550.,
            "5 小时额度须为 100%，重置时间已到或未提供。提交前会复查。",
            13,
            SUB,
            false,
        );
        c.action(
            Rect(end - 225., tools, 110., 35.),
            "refresh",
            "刷新额度",
            ("refresh", 0),
            false,
        );
    }
    if eligible > 0 {
        c.button(
            Rect(end - 106., tools, 106., 35.),
            if selected.len() == eligible {
                "取消全选"
            } else {
                "全选可用"
            },
            ("all", 0),
            0,
        );
    }
    c.fill(Rect(x, top + 122., w, 1.), LINE, 0.);
    let caption = if wake {
        "每个选中账号发送一次请求。周额度已用完、普通请求不可用或标为降智的账号会跳过。"
    } else if mode == Some(true) {
        "确认前可以修改提示词和模型，发送将消耗额度。标为降智的账号会从自动候选中排除。"
    } else {
        crate::upstream::PELICAN
    };
    c.glyph("info", x + 2., top + 143., 16., SUB);
    c.t(x + 26., top + 138., w - 30., caption, 13, SUB, false);
    let table = top + 184.;
    let h = 43. + ids.len().max(1) as f32 * 62.;
    c.panel(Rect(x, table, w, h));
    c.fill(Rect(x + 1., table + 1., w - 2., 40.), 0xf5f7fb, 10.);
    for (dx, label) in [
        (48., "账号与套餐"),
        (333., if wake { "标签" } else { "绑定实例" }),
        (519., "5 小时剩余"),
        (662., "本周剩余"),
        (805., if wake { "唤醒状态" } else { "账号标记" }),
        (982., "操作"),
    ] {
        if !wake || dx < 980. {
            c.t(x + dx, table + 8., 140., label, 12, SUB, true);
        }
    }
    if ids.is_empty() {
        c.t(
            x + 28.,
            table + 60.,
            604.,
            if wake {
                "暂无通过验证的备用账号。"
            } else {
                "请到账号库刷新验证后选择测试账号。"
            },
            13,
            SUB,
            false,
        );
        c.action(
            Rect(end - 150., table + 55., 126., 35.),
            "users",
            "前往账号库",
            ("nav", 1),
            false,
        );
    }
    for (n, &k) in ids.iter().enumerate() {
        let y = table + 42. + n as f32 * 62.;
        if y + 62. < crate::frame::HEIGHT || y > c.height {
            continue;
        }
        let a = &m.accounts[k];
        let allowed = !wake || a.can_wake();
        let marked = a.low_quality();
        let sel = selected.contains(&k);
        let r = Rect(x + 1., y, w - 2., 62.);
        if allowed {
            if sel || c.over(r) {
                c.fill(r, if sel { 0xf2f6ff } else { BG }, 5.);
            }
            c.hit(r, ("select", k));
            check(c, x + 16., y + 22., sel, ("select", k));
        } else {
            c.outline(Rect(x + 16., y + 22., 17., 17.), LINE, 4.);
        }
        c.fill(Rect(x + 15., y, w - 30., 1.), LINE, 0.);
        c.t(
            x + 48.,
            y + 8.,
            273.,
            &a.contact.email,
            13,
            if allowed { INK } else { SUB },
            true,
        );
        c.t(
            x + 48.,
            y + 30.,
            273.,
            &format!("{}   {}", a.contact.plan, a.contact.alias),
            12,
            SUB,
            false,
        );
        if wake {
            c.t(
                x + 333.,
                y + 18.,
                174.,
                &a.contact.tags.join("  "),
                13,
                if marked { RED } else { SUB },
                false,
            );
        } else if let Some(i) = m.owner(k) {
            workspace::number(c, Rect(x + 333., y + 19., 23., 23.), m.units[i].number);
            c.t(
                x + 363.,
                y + 18.,
                140.,
                &m.units[i].profile.name,
                13,
                INK,
                false,
            );
        } else {
            c.t(x + 333., y + 18., 152., "备用账号", 13, SUB, false);
        }
        for (dx, week, ink) in [(519., false, TONES[0]), (662., true, TONES[1])] {
            let (value, _, left) = quota(Some(a), week);
            c.t(
                x + dx,
                y + 8.,
                126.,
                &value,
                13,
                if left == Some(0) { RED } else { INK },
                true,
            );
            c.fill(Rect(x + dx, y + 40., 100., 5.), LINE, 2.5);
            if let Some(v) = left.filter(|v| *v > 0) {
                c.fill(Rect(x + dx, y + 40., v.min(100) as f32, 5.), ink, 2.5);
            }
        }
        if wake {
            if let Some((reason, reset)) = a.wake_blocker() {
                c.t(
                    x + 805.,
                    y + if reset.is_some() { 8. } else { 18. },
                    236.,
                    reason,
                    12,
                    SUB,
                    false,
                );
                if let Some(t) = reset {
                    let hint = if t > now() {
                        format!("{} 重置", date(reset))
                    } else {
                        "已到重置时间，请刷新额度".into()
                    };
                    c.t(x + 805., y + 30., 236., &hint, 12, SUB, false);
                }
            } else {
                c.badge(Rect(x + 805., y + 19., 73., 24.), "可唤醒", GREEN, 0xe5f6ef);
            }
        } else {
            let flag = Rect(x + 804., y + if marked { 4. } else { 15. }, 118., 31.);
            c.button(
                flag,
                if marked {
                    "移除降智标记"
                } else {
                    "标为降智"
                },
                ("flag", k),
                4,
            );
            if marked {
                let stamp = a
                    .low_quality_at
                    .map(test_time)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "标记时间未知".into());
                c.t(x + 806., y + 31., 162., &stamp, 12, RED, false);
            }
            if tested.contains(&a.id) {
                c.button(Rect(end - 86., y + 14., 74., 34.), "回复", ("reply", k), 4);
            }
        }
    }
    table + h + 18.
}

const RESULT_WIDTH: f32 = 776.;
const BLOCK_WIDTH: f32 = RESULT_WIDTH - 48.;

fn test_time(at: i64) -> String {
    Local
        .timestamp_opt(at, 0)
        .single()
        .map(|time| time.format("%Y/%m/%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

fn history_line(text: &str) -> String {
    let mut line = String::new();
    let mut width = 0;
    for ch in text.chars() {
        width += if ch.is_ascii() { 1 } else { 2 };
        if width > 82 {
            line.push('…');
            break;
        }
        line.push(if ch.is_whitespace() { ' ' } else { ch });
    }
    line
}

pub(super) fn test_history(
    c: &mut Canvas,
    items: &[crate::store::TestSummary],
    offset: &mut f32,
) -> f32 {
    const PITCH: f32 = 101.;
    let total = PITCH * items.len() as f32;
    let h = (total + 158.).max(282.).min(c.height - 52.);
    let x = (WIDTH - RESULT_WIDTH) * 0.5;
    let y = (c.height - h) * 0.5;
    let left = x + 24.;
    let right = left + BLOCK_WIDTH;
    let panel = inspector::head(c, RESULT_WIDTH, h, "测试记录");
    c.t(
        left + 112.,
        y + 22.,
        320.,
        &format!("{} 条记录", items.len()),
        13,
        SUB,
        false,
    );
    let body = Rect(left - 1., y + 82., BLOCK_WIDTH + 2., h - 158.);
    let end = (total - body.3).max(0.);
    *offset = offset.min(end);
    if items.is_empty() {
        c.center(
            body,
            "暂无测试记录，完成测智后可在这里回看回复。",
            14,
            SUB,
            false,
        );
    }
    c.clip(body);
    for (i, item) in items.iter().enumerate().skip((*offset / PITCH) as usize) {
        let top = body.1 + i as f32 * PITCH - *offset + 1.;
        let bottom = (top + 90.).min(body.1 + body.3);
        if top >= bottom {
            break;
        }
        let hit = Rect(left, top.max(body.1), BLOCK_WIDTH, bottom - top.max(body.1));
        if hit.3 <= 0. {
            continue;
        }
        let r = Rect(left, top, BLOCK_WIDTH, 90.);
        c.hit(hit, ("reopenTest", i));
        if c.over(hit) {
            c.fill(r, 0xf6f9ff, 10.);
        }
        c.outline(r, if c.over(hit) { 0xb4c7fc } else { LINE }, 10.);
        let (icon, ink, bg) = if item.prompt.is_none() {
            ("history", SUB, BG)
        } else if item.label == PELICAN_LABEL {
            ("lab", TONES[1], PALES[1])
        } else {
            ("pen", BLUE, LIGHT)
        };
        c.fill(Rect(left + 14., top + 15., 34., 34.), bg, 9.);
        c.glyph(icon, left + 22., top + 23., 18., ink);
        let tx = left + 62.;
        c.t(tx, top + 8., 96., &item.label, 14, INK, true);
        c.t(
            tx + 97.,
            top + 8.,
            162.,
            &test_time(item.started),
            12,
            SUB,
            false,
        );
        c.t(
            tx + 259.,
            top + 8.,
            100.,
            &format!("{} 个账号", item.total),
            12,
            SUB,
            false,
        );
        let failed = item.total - item.replied;
        if item.replied > 0 {
            let dx = if failed == 0 { 134. } else { 232. };
            c.badge(
                Rect(right - dx, top + 11., 88., 23.),
                &format!("已回复 {}", item.replied),
                GREEN,
                0xe5f6ef,
            );
        }
        if failed > 0 {
            c.badge(
                Rect(right - 134., top + 11., 88., 23.),
                &format!("未完成 {failed}"),
                RED,
                0xffeeee,
            );
        }
        let prompt = item
            .prompt
            .as_deref()
            .unwrap_or("旧版单条记录 · 未保存提示词");
        c.t(tx, top + 34., 612., &history_line(prompt), 14, INK, false);
        let details = match &item.settings {
            Some(settings) => format!("{}  ·  {}", settings.summary(), item.accounts),
            None => item.accounts.clone(),
        };
        c.t(tx, top + 56., 612., &history_line(&details), 12, SUB, false);
        c.glyph(
            "right",
            right - 32.,
            top + 36.,
            18.,
            if c.over(hit) { BLUE } else { SUB },
        );
    }
    c.pop();
    scrollbar(c, body, *offset, end);
    if !items.is_empty() {
        c.t(
            left,
            y + h - 46.,
            510.,
            "点击记录查看当时的回复，可直接标记降智。",
            12,
            SUB,
            false,
        );
    }
    inspector::footer(c, panel, "", "关闭", ("back", 0), false);
    end
}

pub(super) fn scrollbar(c: &Canvas, body: Rect, offset: f32, end: f32) {
    if end > 0. {
        let thumb = (body.3 * body.3 / (body.3 + end)).max(25.);
        let pos = body.1 + offset / end * (body.3 - thumb);
        c.fill(Rect(body.0 + body.2 + 8., pos, 5., thumb), 0xb7c5d8, 3.);
    }
}

struct Preview<'a> {
    text: &'a str,
    height: f32,
    truncated: bool,
}

// Bound the layout work for long HTML replies. Full text and copy always use
// the original output, independently of how many lines fit in the card.
fn preview<'a>(c: &Canvas, text: &'a str, lines: u32) -> Preview<'a> {
    let s = text
        .char_indices()
        .nth(1024)
        .map_or(text, |(end, _)| &text[..end]);
    let (h, clipped) = c
        .wrapped_height(s, BLOCK_WIDTH - 32., 15, lines)
        .unwrap_or((22. * lines as f32, true));
    Preview {
        text: s,
        height: 60. + h.max(21.),
        truncated: clipped || s.len() < text.len(),
    }
}

fn result_actions(c: &mut Canvas, x: f32, y: f32, k: usize, clip: Rect, truncated: bool) {
    let top = y.max(clip.1);
    let bottom = (y + 28.).min(clip.1 + clip.3);
    if bottom <= top {
        return;
    }
    let mut button = |left, width, key| {
        let hit = Rect(left, top, width, bottom - top);
        c.hit(hit, (key, k));
        let r = Rect(left, y, width, 28.);
        if c.over(hit) {
            c.fill(r, 0xdfeaff, 6.);
        }
        r
    };
    let copy = button(x + 72., 58., "copyResult");
    if truncated {
        let read = button(x, 68., "readResult");
        c.center(read, "查看全文", 12, BLUE, true);
    }
    c.glyph("copy", copy.0 + 6., y + 7., 14., BLUE);
    c.t(copy.0 + 25., y + 1., 31., "复制", 12, BLUE, false);
}

pub(super) fn result_flag(
    c: &mut Canvas,
    m: &Model,
    batch: &TestBatch,
    k: usize,
    r: Rect,
    clip: Rect,
) {
    let top = r.1.max(clip.1);
    let bottom = (r.1 + r.3).min(clip.1 + clip.3);
    if bottom <= top {
        return;
    }
    let Some(index) = batch.account_index(m, k) else {
        return;
    };
    let hit = Rect(r.0, top, r.2, bottom - top);
    c.hit(hit, ("flagResult", k));
    let hover = c.over(hit);
    if m.accounts[index].low_quality() {
        c.badge(
            r,
            "取消降智标记",
            RED,
            if hover { 0xffdedf } else { 0xffeeee },
        );
    } else {
        let ink = if hover { RED } else { SUB };
        c.fill(r, if hover { 0xffeeee } else { BG }, 6.);
        let x = r.0 + (r.2 - 68.) * 0.5;
        c.glyph("tag", x, r.1 + r.3 * 0.5 - 7., 14., ink);
        c.center(Rect(x + 18., r.1, 50., r.3), "标记降智", 12, ink, false);
    }
}

fn comparison(
    c: &mut Canvas,
    m: &Model,
    batch: &TestBatch,
    views: &crate::preview::Previews,
    first: usize,
    notice: &str,
) {
    let h = 676f32.min(c.height - 32.);
    let x = (WIDTH - 996.) / 2.;
    let y = (c.height - h) / 2.;
    let n = batch.rows.len();
    c.panel(Rect(x, y, 996., h));
    c.heading(Rect(x + 26., y + 17., 320., 34.), "汇总查看", 20, INK);
    c.tile(
        Rect(x + 945., y + 17., 32., 32.),
        "close",
        ("back", 0),
        false,
    );
    c.fill(Rect(x, y + 68., 996., 1.), LINE, 0.);
    let settings = batch
        .settings
        .as_ref()
        .map(|s| s.summary())
        .unwrap_or_else(|| "未记录模型设置".into());
    c.t(x + 30., y + 86., 98., &batch.label, 14, INK, true);
    c.t(
        x + 133.,
        y + 86.,
        580.,
        &format!("{}   ·   {settings}", test_time(batch.started)),
        13,
        SUB,
        false,
    );
    c.badge(
        Rect(x + 867., y + 87., 99., 26.),
        &format!("已回复 {} / {n}", batch.summary().replies),
        BLUE,
        LIGHT,
    );
    let prompt = Rect(x + 30., y + 120., 830., 34.);
    c.t(
        prompt.0,
        prompt.1 + 4.,
        prompt.2,
        &history_line(&batch.prompt),
        13,
        INK,
        false,
    );
    if !batch.prompt.is_empty() {
        c.hit(prompt, ("readResult", 0));
        c.button(
            Rect(x + 862., prompt.1, 108., 33.),
            "复制提示词",
            ("copyResult", 0),
            4,
        );
    }
    let ch = h - 293.;
    for (j, row) in batch.rows.iter().enumerate().skip(first).take(2) {
        let k = j + 1;
        let l = x + 28. + (j - first) as f32 * 481.;
        let t = y + 167.;
        let b = t + ch;
        let card = Rect(l, t, 459., ch);
        c.outline(card, LINE, 12.);
        let index = batch.account_index(m, k);
        let unit = index.and_then(|v| m.owner(v)).map(|i| &m.units[i]);
        if let Some(u) = unit {
            workspace::number(c, Rect(l + 16., t + 16., 24., 24.), u.number);
        } else {
            c.glyph("user", l + 19., t + 19., 18., SUB);
        }
        c.t(l + 50., t + 15., 311., &row.account, 14, INK, true);
        let (state, ink) = match row.outcome {
            Some(Ok(_)) => ("已回复", GREEN),
            Some(Err(_)) => ("失败", RED),
            None => ("等待回复", BLUE),
        };
        let duration = row
            .completed
            .and_then(|at| at.checked_sub(batch.started))
            .filter(|v| (1..=86400).contains(v) && row.outcome.as_ref().is_some_and(|v| v.is_ok()))
            .map(|seconds| format!("{seconds} 秒"));
        c.right(
            l + 356.,
            t + 15.,
            86.,
            duration.as_deref().unwrap_or(state),
            12,
            if duration.is_some() { SUB } else { ink },
            false,
        );
        let content = Rect(l + 16., t + 53., 426., ch - 181.);
        c.fill(content, 0xf6f8fb, 9.);
        if views.place_pair(k, content, c) {
            c.center(content, "正在载入绘图…", 13, SUB, false);
        } else if row.outcome.is_none() {
            c.center(content, "正在等待回复", 14, SUB, false);
        } else {
            c.wrap(
                Rect(
                    content.0 + 14.,
                    content.1 + 12.,
                    content.2 - 28.,
                    content.3 - 24.,
                ),
                row.text(),
                14,
                if state == "失败" { RED } else { INK },
            );
        }
        if row.outcome.is_some() {
            if views.has(k) {
                c.button(
                    Rect(l + 178., b - 121., 108., 33.),
                    "放大预览",
                    ("previewResult", k),
                    4,
                );
            }
            c.button(
                Rect(l + 14., b - 121., 111., 33.),
                if state == "失败" {
                    "查看原因"
                } else {
                    "查看原文"
                },
                ("readResult", k),
                4,
            );
            c.button(
                Rect(l + 335., b - 121., 106., 33.),
                "复制回复",
                ("copyResult", k),
                4,
            );
        } else {
            c.t(
                l + 16.,
                b - 117.,
                390.,
                "收到回复后自动更新本批次",
                13,
                SUB,
                false,
            );
        }
        c.fill(Rect(l + 16., b - 80., 426., 1.), LINE, 0.);
        c.t(l + 16., b - 66., 119., "账号标记", 13, INK, false);
        if let Some(idx) = index {
            let user = &m.accounts[idx];
            let last = user
                .low_quality_at
                .map(|v| format!("上次标记  {}", test_time(v)))
                .unwrap_or_else(|| {
                    if user.low_quality() {
                        "标记时间未知".to_owned()
                    } else {
                        "当前未标记降智".to_owned()
                    }
                });
            c.t(l + 16., b - 37., 308., &last, 12, SUB, false);
            result_flag(c, m, batch, k, Rect(l + 292., b - 69., 149., 32.), card);
        } else {
            c.t(l + 124., b - 66., 290., "账号已移除", 13, SUB, false);
        }
    }
    let foot = y + h - 68.;
    c.fill(Rect(x, foot, 996., 1.), LINE, 0.);
    c.t(
        x + 28.,
        foot - 39.,
        900.,
        if !notice.is_empty() {
            notice
        } else if batch.summary().active() {
            "正在等待其余账号回复，收到后加入本批次。"
        } else {
            "回复仅保留在本机。点击提示词可查看完整内容。"
        },
        13,
        SUB,
        false,
    );
    c.button(
        Rect(x + 28., foot + 16., 105., 36.),
        "全部结果",
        ("resultList", 0),
        0,
    );
    if n > 2 {
        if first > 0 {
            c.button(
                Rect(x + 306., foot + 16., 90., 36.),
                "上一页",
                ("compareResults", first.saturating_sub(2)),
                0,
            );
        }
        c.center(
            Rect(x + 399., foot + 16., 130., 36.),
            &format!("{} / {}", first / 2 + 1, n.div_ceil(2)),
            13,
            SUB,
            true,
        );
        if first + 2 < n {
            c.button(
                Rect(x + 532., foot + 16., 90., 36.),
                "下一页",
                ("compareResults", first + 2),
                0,
            );
        }
    }
    c.button(Rect(x + 796., foot + 16., 76., 36.), "返回", ("back", 0), 0);
    c.button(Rect(x + 882., foot + 16., 90., 36.), "完成", ("back", 0), 1);
}

pub(super) fn test_results(
    c: &mut Canvas,
    m: &Model,
    batch: &TestBatch,
    pages: &crate::preview::Previews,
    offset: &mut f32,
    notice: &str,
    from_history: bool,
) -> f32 {
    if let Some(first) = pages.comparison {
        *offset = 0.;
        comparison(c, m, batch, pages, first, notice);
        return 0.;
    }
    let n = batch.rows.len();
    let prompt = preview(c, &batch.prompt, 2);
    let ph = prompt.height;
    let selected = pages.current();
    let replies: Vec<_> = batch
        .rows
        .iter()
        .filter(|_| selected.is_none())
        .map(|row| preview(c, row.text(), if n == 1 { 10 } else { 4 }))
        .collect();
    let total = replies.iter().map(|p| p.height + 10.).sum::<f32>() - 10.;
    let fixed = 76. + ph + 14. + 74.;
    let (width, h) = if selected.is_some() {
        (976., (c.height - 52.).min(920.))
    } else {
        (RESULT_WIDTH, (fixed + total).min(c.height - 52.))
    };
    let inner = width - 48.;
    let x = (WIDTH - width) * 0.5;
    let y = (c.height - h) * 0.5;
    let left = x + 24.;
    let right = left + inner;
    inspector::head(
        c,
        width,
        h,
        if selected.is_some() {
            "网页预览"
        } else {
            "测试结果"
        },
    );
    c.t(
        left + 115.,
        y + 21.,
        inner - 288.,
        &format!(
            "{}  ·  {n} 个账号  ·  {}",
            batch.label,
            test_time(batch.started)
        ),
        13,
        SUB,
        false,
    );
    if n > 1 {
        c.button(
            Rect(right - 146., y + 20., 105., 34.),
            "汇总查看",
            ("compareResults", 0),
            3,
        );
    }
    let py = y + 76.;
    let prompt_box = Rect(left, py, inner, ph);
    c.fill(prompt_box, LIGHT, 10.);
    c.glyph("pen", left + 16., py + 15., 15., BLUE);
    c.t(left + 38., py + 9., 80., "测试提示词", 13, BLUE, true);
    if let Some(settings) = &batch.settings {
        c.t(
            left + 126.,
            py + 9.,
            inner - 278.,
            &settings.summary(),
            13,
            SUB,
            false,
        );
    }
    c.wrap(
        Rect(left + 16., py + 44., inner - 32., ph - 60.),
        if batch.prompt.is_empty() {
            "旧版记录未保存提示词"
        } else {
            prompt.text
        },
        15,
        INK,
    );
    if !batch.prompt.is_empty() {
        result_actions(c, right - 140., py + 8., 0, prompt_box, prompt.truncated);
    }

    let body = Rect(left - 1., py + ph + 13., inner + 2., h - fixed + 2.);
    let end = (fixed + total - h).max(0.);
    *offset = offset.min(end);
    c.clip(body);
    let mut top = body.1 + 1. - *offset;
    let succeeded = batch.summary().replies;
    if let Some(k) = selected {
        let row = &batch.rows[k - 1];
        c.outline(Rect(left, top, inner, h - fixed), LINE, 10.);
        c.badge(
            Rect(left + 14., top + 11., 74., 23.),
            "网页预览",
            BLUE,
            LIGHT,
        );
        c.t(
            left + 100.,
            top + 9.,
            inner - 352.,
            &row.account,
            14,
            INK,
            true,
        );
        result_actions(c, right - 242., top + 8., k, body, true);
        result_flag(c, m, batch, k, Rect(right - 104., top + 8., 92., 28.), body);
        let frame = Rect(left + 8., top + 46., inner - 16., h - fixed - 54.);
        c.center(frame, "正在加载网页预览…", 14, SUB, false);
        pages.place(Some(frame), c);
    }
    for (i, (row, preview)) in batch.rows.iter().zip(replies).enumerate() {
        let height = preview.height;
        let ok = matches!(row.outcome, Some(Ok(_)));
        if top + height >= body.1 && top < body.1 + body.3 {
            let r = Rect(left, top, BLOCK_WIDTH, height);
            c.outline(r, LINE, 10.);
            let (label, ink, fill) = if ok {
                ("已回复", GREEN, 0xe5f6ef)
            } else {
                ("未完成", RED, 0xffeeee)
            };
            c.badge(Rect(left + 16., top + 11., 55., 23.), label, ink, fill);
            let has_page = pages.has(i + 1);
            if has_page {
                let r = Rect(right - 320., top + 8., 76., 28.);
                let hit_top = r.1.max(body.1);
                let bottom = (r.1 + r.3).min(body.1 + body.3);
                if bottom > hit_top {
                    c.hit(
                        Rect(r.0, hit_top, r.2, bottom - hit_top),
                        ("previewResult", i + 1),
                    );
                    c.center(r, "网页预览", 12, BLUE, true);
                }
            }
            c.t(
                left + 82.,
                top + 9.,
                BLOCK_WIDTH - if has_page { 416. } else { 338. },
                &row.account,
                14,
                INK,
                true,
            );
            result_actions(
                c,
                right - 242.,
                top + 8.,
                i + 1,
                body,
                preview.truncated || has_page,
            );
            result_flag(
                c,
                m,
                batch,
                i + 1,
                Rect(right - 104., top + 8., 92., 28.),
                body,
            );
            c.wrap(
                Rect(left + 16., top + 44., BLOCK_WIDTH - 32., height - 60.),
                preview.text,
                15,
                if ok { INK } else { RED },
            );
        }
        top += height + 10.;
    }
    c.pop();
    scrollbar(c, body, *offset, end);
    let foot = y + h - 52.;
    c.line(x + 1., foot - 16., x + width - 1., foot - 16., LINE, 1.);
    c.dot(left + 5., foot + 18., 4., GREEN);
    c.t(
        left + 16.,
        foot + 5.,
        106.,
        &format!("已回复 {succeeded}"),
        13,
        INK,
        true,
    );
    if succeeded < n {
        c.dot(left + 119., foot + 18., 4., RED);
        c.t(
            left + 130.,
            foot + 5.,
            112.,
            &format!("未完成 {}", n - succeeded),
            13,
            INK,
            true,
        );
    }
    let mut actions_left = right - 108.;
    if selected.is_some() && n > 1 {
        actions_left -= 104.;
        c.button(
            Rect(actions_left, foot, 94., 36.),
            "全部结果",
            ("resultList", 0),
            0,
        );
        if let Some((prev, next, pos, count)) = pages.neighbors() {
            actions_left -= 220.;
            c.button(
                Rect(actions_left, foot, 72., 36.),
                "上一个",
                ("previewResult", prev),
                0,
            );
            c.center(
                Rect(actions_left + 72., foot, 66., 36.),
                &format!("{pos} / {count}"),
                13,
                SUB,
                true,
            );
            c.button(
                Rect(actions_left + 138., foot, 72., 36.),
                "下一个",
                ("previewResult", next),
                0,
            );
        }
    }
    c.right(
        left + 238.,
        foot + 5.,
        actions_left - left - 246.,
        notice,
        12,
        SUB,
        false,
    );
    c.button(
        Rect(right - 96., foot, 96., 36.),
        if from_history {
            "返回记录"
        } else {
            "完成"
        },
        ("back", 0),
        1,
    );
    end
}

use crate::app::workbench::Workbench;
use codexdock_core::workbench::{
    daily_average, usage_report, usage_share, usage_visible, UsageReport, Week, SCOPES,
};

fn trend(c: &Canvas, week: &Week, x: f32, y: f32, ink: u32) {
    let max = week.iter().flatten().copied().max().unwrap_or(1).max(1);
    let mut prev = None;
    for (day, value) in week.iter().enumerate() {
        if let Some(value) = value {
            let px = x + day as f32 * 18.;
            let py = y + 18. - 18. * (*value as f32 / max as f32);
            if let Some((ox, oy)) = prev {
                c.line(ox, oy, px, py, ink, 1.6);
            }
            c.dot(px, py, 2., ink);
            prev = Some((px, py));
        } else {
            prev = None;
        }
    }
}

fn summary(c: &Canvas, report: &UsageReport, Rect(x, y, w, h): Rect) {
    use chrono::Datelike;
    c.panel(Rect(x, y, w, h));
    let divider = x + w * 0.26;
    c.t(x + 22., y + 19., 170., "已返回合计", 14, SUB, true);
    c.heading(
        Rect(x + 22., y + 54., w * 0.26 - 28., 44.),
        &tokens(report.total),
        34,
        INK,
    );
    c.t(x + 22., y + 101., 120., "Tokens", 14, SUB, true);
    let returned = report.rows.iter().filter(|r| r.1.is_some()).count();
    let missing = report.rows.len() - returned;
    c.t(
        x + 22.,
        y + 145.,
        w * 0.26 - 32.,
        &format!("{returned} 个有数据  ·  {missing} 个未返回"),
        12,
        SUB,
        false,
    );
    c.fill(Rect(divider, y + 23., 1., h - 46.), LINE, 0.);
    c.t(divider + 25., y + 20., 180., "近 7 天用量", 14, INK, true);
    c.right(x + w - 175., y + 20., 154., "单位  Tokens", 12, SUB, false);
    let peak = report
        .trend
        .iter()
        .flatten()
        .copied()
        .max()
        .unwrap_or(1)
        .max(1);
    let weekday = Local::now().weekday().num_days_from_monday() as usize;
    let col = (x + w - divider - 32.) / 7.;
    for (j, n) in report.trend.iter().enumerate() {
        let px = divider + 16. + col * (j as f32 + 0.5);
        let height = 78. * n.unwrap_or(0) as f32 / peak as f32;
        let ink = if j == 6 { BLUE } else { SUB };
        if height > 0. {
            c.fill(
                Rect(px - col * 0.26, y + 151. - height, col * 0.52, height),
                if j == 6 { BLUE } else { 0xcbd9ff },
                5.,
            );
        }
        c.center(
            Rect(px - col / 2., y + 125. - height, col, 22.),
            &tokens(*n),
            12,
            ink,
            true,
        );
        let label = if j == 6 {
            "今天"
        } else {
            ["周一", "周二", "周三", "周四", "周五", "周六", "周日"][(weekday + 1 + j) % 7]
        };
        c.center(
            Rect(px - col / 2., y + 157., col, 23.),
            label,
            12,
            SUB,
            false,
        );
    }
}

pub(super) fn account_usage(c: &mut Canvas, m: &Model, i: usize, k: usize) {
    use chrono::Datelike;
    let Some(unit) = m.units.get(i).filter(|_| m.account(i) == Some(k)) else {
        let (x, y) = box_head(c, 762., 536., "用量统计");
        c.t(
            x + 28.,
            y + 86.,
            690.,
            "账号绑定已变化，请重新打开。",
            14,
            SUB,
            false,
        );
        return;
    };
    let (x, y) = box_head(
        c,
        762.,
        536.,
        &format!("用量统计  ·  {}", unit.profile.name),
    );
    let a = &m.accounts[k];
    let days = workspace::observations(a);
    let report = usage_report(&[days], true);
    c.glyph("user", x + 30., y + 97., 19., BLUE);
    c.t(x + 62., y + 96., 555., &a.contact.email, 16, INK, true);
    let plan = &a.contact.plan;
    if !plan.is_empty() {
        c.badge(
            Rect(x + 659., y + 94., 73., 24.),
            if plan.eq_ignore_ascii_case("plus") {
                "Plus"
            } else {
                plan
            },
            BLUE,
            0xe7efff,
        );
    }
    c.line(x + 28., y + 139., x + 734., y + 139., LINE, 1.);
    for (offset, label, value) in [
        (31., "今日用量", days[6]),
        (273., "近 7 天用量", report.total),
        (515., "日均用量", daily_average(&days)),
    ] {
        let left = x + offset;
        if offset > 31. {
            c.line(left - 22., y + 157., left - 22., y + 222., LINE, 1.);
        }
        c.t(left, y + 158., 205., label, 13, SUB, false);
        let amount = tokens(value);
        c.t(left, y + 186., 152., &amount, 24, INK, true);
        c.t(
            left + (amount.chars().count() as f32 * 14. + 8.).min(154.),
            y + 197.,
            54.,
            "Tokens",
            12,
            SUB,
            false,
        );
    }
    let peak = days.iter().flatten().copied().max().unwrap_or(0);
    let scale = (peak as f64 / 20000.).ceil().max(1.) * 20000.;
    for j in 0..3 {
        let top = y + 262. + j as f32 * 55.;
        c.right(
            x + 17.,
            top - 9.,
            42.,
            &tokens(Some((scale * (2 - j) as f64 / 2.) as u64)),
            12,
            SUB,
            false,
        );
        c.line(x + 69., top, x + 728., top, LINE, 1.);
    }
    let weekday = Local::now().weekday().num_days_from_monday() as usize;
    for (j, n) in days.iter().enumerate() {
        let height = 110. * (n.unwrap_or(0) as f64 / scale) as f32;
        let left = x + 69. + 93. * j as f32;
        let ink = if j == 6 { BLUE } else { SUB };
        if height > 0. {
            c.fill(
                Rect(left + 25., y + 372. - height, 43., height),
                if j == 6 { BLUE } else { 0xcbd9ff },
                5.,
            );
        }
        let value = n
            .map(|v| {
                format!("{:.3}", v as f64 / 1000.)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned()
            })
            .unwrap_or_else(|| "—".into());
        c.center(
            Rect(left, y + 347. - height, 93., 23.),
            &value,
            12,
            ink,
            true,
        );
        let label = if j == 6 {
            "今天"
        } else {
            ["周一", "周二", "周三", "周四", "周五", "周六", "周日"][(weekday + 1 + j) % 7]
        };
        c.center(Rect(left, y + 385., 93., 23.), label, 12, ink, false);
    }
    c.t(
        x + 30.,
        y + 430.,
        700.,
        "仅统计当前绑定账号的用量。切换账号后，历史用量仍归原账号。",
        13,
        SUB,
        false,
    );
    c.line(x + 1., y + 468., x + 761., y + 468., LINE, 1.);
    c.button(Rect(x + 642., y + 484., 96., 36.), "完成", ("back", 0), 1);
}

pub(super) fn usage(c: &mut Canvas, m: &Model, ui: &Workbench, top: f32, week: bool) -> f32 {
    let Rect(x, _, w, _) = workspace::body(c, ui, top);
    let right = x + w;
    c.heading(Rect(x, top + 13., 300., 35.), "用量统计", 26, INK);
    c.action(
        Rect(right - 116., top + 13., 116., 35.),
        "refresh",
        "刷新额度",
        ("refresh", 0),
        false,
    );
    c.fill(Rect(x, top + 114., w, 1.), LINE, 0.);
    for (i, label) in ["今天", "近 7 天"].into_iter().enumerate() {
        workspace::tab(
            c,
            Rect(
                x + 56. * i as f32,
                top + 69.,
                if i == 0 { 29. } else { 57. },
                46.,
            ),
            label,
            week == (i == 1),
            ("week", i),
        );
    }
    let scope = Rect(right - 166., top + 74., 166., 35.);
    c.button(
        scope,
        &format!("{}    ﹀", SCOPES[ui.usage_filter]),
        ("usageFilter", 0),
        0,
    );
    let ids: Vec<_> = (0..m.accounts.len())
        .filter(|k| usage_visible(ui.usage_filter, m.owner(*k).is_some()))
        .collect();
    let weeks: Vec<_> = ids
        .iter()
        .map(|&k| workspace::observations(&m.accounts[k]))
        .collect();
    let report = usage_report(&weeks, week);
    summary(c, &report, Rect(x, top + 139., w, 195.));
    let mut y = top + 354.;
    c.panel(Rect(x, y, w, 42. + ids.len().max(1) as f32 * 42.));
    for (dx, label) in [
        (20., "账号"),
        (268., "当前实例"),
        (460., "近 7 天趋势"),
        (
            632.,
            if week {
                "近 7 天用量 ↓"
            } else {
                "今日用量 ↓"
            },
        ),
        (w - 208., "占比"),
    ] {
        c.t(x + dx, y + 8., 145., label, 12, SUB, true);
    }
    y += 42.;
    if ids.is_empty() {
        c.center(Rect(x, y, w, 42.), "当前范围内没有账号", 13, SUB, false);
        y += 42.;
    }
    for &(index, amount) in &report.rows {
        let k = ids[index];
        let a = &m.accounts[k];
        if y + 42. > crate::frame::HEIGHT && y < c.height {
            c.fill(Rect(x + 16., y, w - 32., 1.), LINE, 0.);
            let row = Rect(x + 1., y + 1., w - 2., 40.);
            if c.over(row) {
                c.fill(row, LIGHT, 4.);
            }
            c.hit(row, ("usageDetail", k));
            c.t(x + 20., y + 8., 232., &a.contact.email, 13, INK, true);
            let ink = if let Some(i) = m.owner(k) {
                let u = &m.units[i];
                workspace::number(c, Rect(x + 268., y + 11., 20., 20.), u.number);
                c.t(x + 297., y + 8., 148., &u.profile.name, 13, INK, false);
                TONES[tone(u.number)]
            } else {
                c.t(
                    x + 268.,
                    y + 8.,
                    162.,
                    if a.can_verify() {
                        "备用"
                    } else {
                        "待授权"
                    },
                    13,
                    SUB,
                    false,
                );
                BLUE
            };
            if weeks[index].iter().any(Option::is_some) {
                trend(c, &weeks[index], x + 460., y + 12., ink);
            } else {
                c.t(x + 460., y + 8., 110., "—", 13, SUB, false);
            }
            c.t(x + 632., y + 8., 120., &tokens(amount), 14, INK, true);
            let share = amount.map_or(-1, |v| usage_share(v, report.total.unwrap_or_default()));
            if share >= 0 {
                c.fill(Rect(right - 208., y + 20., 72., 4.), LINE, 2.);
                c.fill(
                    Rect(right - 208., y + 20., 72. * share as f32 / 1000., 4.),
                    BLUE,
                    2.,
                );
                c.right(
                    right - 132.,
                    y + 8.,
                    66.,
                    &format!("{:.1}%", share as f32 / 10.),
                    12,
                    SUB,
                    true,
                );
            } else {
                c.t(right - 208., y + 8., 72., "—", 13, SUB, false);
            }
            if a.can_verify() {
                c.tile(
                    Rect(right - 49., y + 5., 32., 32.),
                    "refresh",
                    ("refreshOne", k),
                    false,
                );
            }
        }
        y += 42.;
    }
    c.t(
        x,
        y + 17.,
        w - 120.,
        "用量归属账号。切换实例不会转移历史用量，未返回的数据不计入合计。",
        12,
        SUB,
        false,
    );
    c.button(
        Rect(right - 95., y + 11., 95., 34.),
        "账号库  ›",
        ("nav", 1),
        4,
    );
    y + 54.
}
