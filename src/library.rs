use super::*;
use chrono::NaiveDate;
const TAB: u32 = 0x2853d8;
const EDGE: u32 = 0xd9dfe9;
const WARN: u32 = 0xaa5110;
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
            y + if card { -2. } else { 23. },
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
        c.hit(Rect(x + dx, y, w - dx, 26.), ("edit", k));
    }
}
fn quota_pair(
    c: &mut Canvas,
    r: Rect,
    a: &Account,
    k: usize,
    card: bool,
    authorization: Option<&crate::app::Authorization>,
    status: Verification,
) {
    let Rect(x, y, w, h) = r;
    if let Some(label) = authorization.and_then(|a| a.label()) {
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
                countdown = retry_countdown(a, now());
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
            (if retry { "refreshOne" } else { "login" }, k),
        );
        return;
    }
    let half = w * 0.5 - 11.;
    c.fill(Rect(x + w / 2., y + 4., 1., h - 12.), LINE, 0.);
    for (j, &color) in TONES.iter().take(2).enumerate() {
        let (s, t, v) = quota(Some(a), j == 1);
        let fg = if v.is_some_and(|n| n < 5) { RED } else { color };
        let l = x + j as f32 * (half + 22.);
        c.t(
            l,
            y,
            79.,
            if j == 0 {
                "5 小时剩余"
            } else {
                "周额度剩余"
            },
            12,
            INK,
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
            c.right(l + half - 42., y, 42., &s, 14, SUB, false)
        }
        let ty = y + if card { 32. } else { 27. };
        let h = if card { 6. } else { 5. };
        c.fill(Rect(l, ty, half, h), 0xe9edf4, 3.);
        if let Some(n) = v {
            c.fill(Rect(l, ty, half * n as f32 / 100., h), fg, 3.)
        }
        let label = if v.is_none() {
            "暂无数据".into()
        } else if t.is_none() {
            "尚未起算".into()
        } else {
            format!("{} 重置", date(t))
        };
        c.t(
            l,
            ty + if card { 9. } else { 6. },
            half,
            &label,
            12,
            INK,
            false,
        );
        if card {
            let time = if t.is_none() && v.is_some() {
                "首次使用后计时".to_owned()
            } else {
                countdown(t)
            };
            c.t(
                l,
                ty + 28.,
                half,
                &time,
                12,
                if fg == RED { RED } else { SUB },
                false,
            )
        }
    }
}
pub struct Library<'a> {
    pub ids: &'a [usize],
    pub tasks: &'a Tasks,
    pub authorizations: &'a std::collections::HashMap<String, crate::app::Authorization>,
    pub selected: &'a std::collections::HashSet<usize>,
    pub filter: usize,
    pub cards: bool,
    pub tag: &'a str,
}
pub fn draw(c: &mut Canvas, m: &Model, top: f32, state: Library<'_>) -> f32 {
    let sel = state.selected;
    let bottom = accounts(c, m, top, state);
    // Keep batch actions reachable after selecting the last row of a long list.
    let scrolled = top < crate::frame::HEIGHT;
    let top = crate::frame::HEIGHT;
    let bar = Rect(-c.left, top, WIDTH + 2. * c.left, 73.);
    c.fill(bar, BG, 0.);
    if scrolled {
        c.fill(Rect(bar.0, top + bar.3 - 1., bar.2, 1.), LINE, 0.);
    }
    c.hit(bar, ("none", 0));
    let l = 28. - c.left;
    let end = WIDTH - l;
    c.t(l, top + 24., 78., "账号库", 22, INK, true);
    let updated = m
        .accounts
        .iter()
        .map(|a| a.updated)
        .max()
        .filter(|t| *t > 0)
        .and_then(|t| Local.timestamp_opt(t, 0).single());
    let subtitle = if !sel.is_empty() {
        format!("已选 {} 个", sel.len())
    } else {
        updated
            .map(|t| t.format("更新于 %H:%M:%S").to_string())
            .unwrap_or_else(|| format!("共 {} 个", m.accounts.len()))
    };
    c.t(l + 79., top + 24., 240., &subtitle, 12, SUB, false);
    let actions = end - if sel.is_empty() { 335. } else { 445. };
    c.action(
        Rect(actions - 222., top + 20., 103., 35.),
        "history",
        "测试记录",
        ("history", 0),
        false,
    );
    c.action(
        Rect(actions - 111., top + 20., 103., 35.),
        "lab",
        "批量测智",
        ("libraryTest", 0),
        !sel.is_empty(),
    );
    if !sel.is_empty() {
        c.action(
            Rect(end - 445., top + 20., 103., 35.),
            "bin",
            "删除所选",
            ("remove", 0),
            false,
        )
    }
    c.action(
        Rect(end - 335., top + 20., 103., 35.),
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
        Rect(end - 224., top + 20., 113., 35.),
        "export",
        "导出 JSON",
        ("backup", 0),
        false,
    );
    c.action(
        Rect(end - 103., top + 20., 103., 35.),
        "plus",
        "添加账号",
        ("add", 0),
        sel.is_empty(),
    );
    bottom
}

fn accounts(c: &mut Canvas, m: &Model, top: f32, state: Library<'_>) -> f32 {
    let Library {
        ids,
        tasks,
        authorizations,
        selected: sel,
        filter,
        cards,
        tag,
    } = state;
    let l = 28. - c.left;
    let end = WIDTH - l;
    let width = end - l;
    let count = m.accounts.len();
    let ok = m.accounts.iter().filter(|a| a.active()).count();
    let waiting = m
        .accounts
        .iter()
        .filter(|a| a.access == Access::Pending)
        .count();
    let retry = m.accounts.iter().filter(|a| a.access.retryable()).count();
    let errors = count - ok - waiting - retry;
    let bound = m.units.iter().filter(|u| u.bound().is_some()).count();
    let owner = m.identity_owners();
    let reserve = m
        .accounts
        .iter()
        .enumerate()
        .filter(|(i, a)| owner(*i).is_none() && a.active())
        .count();
    let soon = m.accounts.iter().filter(|a| a.expiring()).count();
    let health = Rect(l, top + 74., width, 56.);
    let row = Rect(l, top + 142., width, 49.);
    for r in [health, row] {
        c.fill(r, PAPER, 11.);
        c.outline(r, LINE, 11.)
    }
    for (dx, label, n, ink) in [
        (16., "验证通过", ok, GREEN),
        (139., "需要重新授权", errors, WARN),
        (283., "待首次授权", waiting, TAB),
        (416., "待刷新验证", retry, TAB),
    ] {
        c.dot(l + dx + 3.5, top + 101.5, 3.5, ink);
        c.t(
            l + dx + 13.,
            top + 88.,
            111.,
            &format!("{label}  {n}"),
            13,
            ink,
            false,
        );
    }
    if count > ok {
        c.action(
            Rect(end - 141., top + 86., 125., 32.),
            "play",
            &format!("待处理（{}）", count - ok),
            ("filter", 3),
            true,
        )
    }
    check(
        c,
        l + 16.,
        top + 158.,
        !ids.is_empty() && ids.iter().all(|k| sel.contains(k)),
        ("all", 0),
    );
    c.t(l + 39., top + 153., 39., "全选", 13, INK, false);
    c.hit(Rect(l + 37., top + 150., 36., 32.), ("all", 0));
    c.fill(Rect(l + 77., top + 157., 1., 19.), EDGE, 0.);
    let mut x = l + 90.;
    for (key, title, n, w) in [
        (0, "全部", count, 61.),
        (1, "实例占用", bound, 89.),
        (2, "备用", reserve, 61.),
        (3, "待处理", count - ok, 74.),
        (5, "即将到期", soon, 90.),
    ] {
        let r = Rect(x, top + 150., w, 33.);
        c.hit(r, ("filter", key));
        if filter == key || c.over(r) {
            c.fill(r, if filter == key { LIGHT } else { BG }, 7.)
        }
        c.center(
            r,
            &format!("{title}  {n}"),
            13,
            if filter == key { TAB } else { SUB },
            key == filter,
        );
        x += w + 5.;
    }
    let tag_label = if filter == 4 {
        "降智"
    } else if tag.is_empty() {
        "全部标签"
    } else {
        tag
    };
    c.glyph("tag", end - 190., top + 159., 15., SUB);
    c.t(end - 166., top + 154., 64., tag_label, 13, INK, false);
    c.glyph("sort", end - 110., top + 160., 13., SUB);
    c.hit(Rect(end - 195., top + 150., 110., 33.), ("tags", 0));
    c.fill(Rect(end - 84., top + 150., 73., 33.), BG, 8.);
    c.tile(
        Rect(end - 81., top + 153., 32., 27.),
        "grid",
        ("layout", 0),
        cards,
    );
    c.tile(
        Rect(end - 46., top + 153., 32., 27.),
        "list",
        ("layout", 1),
        !cards,
    );
    let start = top + 205.;
    if ids.is_empty() {
        c.panel(Rect(l, start, width, 259.));
        c.glyph("users", 546., start + 39., 28., TAB);
        c.center(
            Rect(l, start + 81., width, 34.),
            if count == 0 {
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
            "内置浏览器授权   ·   JSON 或本机账号   ·   临时邮箱列表",
            13,
            SUB,
            false,
        );
        c.action(
            Rect(503., start + 172., 114., 35.),
            "plus",
            "添加账号",
            ("add", 0),
            true,
        );
        return start + 275.;
    }
    let cw = (width - 28.) / 3.;
    let pitch = if cards { 242. } else { 69. };
    let cols = if cards { 3 } else { 1 };
    let height = ids.len().div_ceil(cols) as f32 * pitch;
    if !cards {
        c.panel(Rect(l, start, width, height))
    }
    for (j, &k) in ids.iter().enumerate() {
        let x = l + (j % cols) as f32 * (cw + 14.);
        let y = start + (j / cols) as f32 * pitch;
        if y > c.height || y + pitch < crate::frame::HEIGHT {
            continue;
        }
        let a = &m.accounts[k];
        let status = Verification::for_account(m, a, tasks);
        let selected = sel.contains(&k);
        let r = Rect(
            x,
            y,
            if cards { cw } else { width },
            if cards { 228. } else { 69. },
        );
        if cards {
            c.panel(r);
            if selected {
                c.fill(r, 0xf5f8ff, 15.);
                c.outline(r, TAB, 15.)
            }
        } else {
            if j > 0 {
                c.fill(Rect(l, y, width, 1.), LINE, 0.)
            }
            if selected {
                c.fill(Rect(l + 1., y + 1., width - 2., 67.), 0xf5f8ff, 9.)
            }
        }
        c.hit(r, ("select", k));
        let edt = if cards { x + cw } else { end };
        let ey = y + if cards { 13. } else { 21. };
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
        c.tile(Rect(edt - 63., ey, 27., 26.), "edit", ("edit", k), false);
        c.tile(Rect(edt - 36., ey, 27., 26.), "more", ("more", k), false);
        let dy = if cards { 0. } else { -5. };
        check(c, x + 16., y + 17. + dy, selected, ("select", k));
        let email = m.account_label(k);
        let name_w = if cards { cw - 135. } else { width * 0.31 - 48. };
        c.t(x + 41., y + 13. + dy, name_w, &email, 13, INK, false);
        c.hit(Rect(x + 39., y + 13. + dy, name_w, 26.), ("more", k));
        if cards {
            plan_line(c, Rect(x + 16., y + 46., cw - 32., 22.), a, true);
            quota_pair(
                c,
                Rect(x + 16., y + 82., cw - 32., 87.),
                a,
                k,
                true,
                authorizations.get(&a.id),
                status,
            );
            c.fill(Rect(x + 16., y + 178., cw - 32., 1.), LINE, 0.);
            assignment(c, m, k, x + 16., y + 190., cw - 122.);
            credit(c, k, a, x + cw - 16., y + 190., true, status)
        } else {
            let split = x + width * 0.34;
            assignment(c, m, k, x + 15., y + 35., width * 0.34 - 118.);
            credit(c, k, a, split - 16., y + 35., false, status);
            plan_line(c, Rect(split, y + 12., 166., 43.), a, false);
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
                false,
                authorizations.get(&a.id),
                status,
            )
        }
    }
    start + height + if cards { 2. } else { 16. }
}
