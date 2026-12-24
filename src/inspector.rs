//! Native workbench dialogs. No credential or callback text is drawn here.
use super::*;
use crate::app::inspector::{Inspector, Notice as Message, Page};
pub(crate) fn footer(
    c: &mut Canvas,
    r: Rect,
    cancel: &str,
    label: &str,
    action: Action,
    warn: bool,
) {
    let Rect(x, y, w, h) = r;
    let right = x + w - 24.;
    let bottom = y + h - 52.;
    let bw = if label == "完成" || label == "返回" {
        96.
    } else {
        (label.chars().count() as f32 * 14. + 35.).max(125.)
    };
    c.fill(Rect(x + 1., bottom - 16., w - 2., 1.), LINE, 0.);
    if !cancel.is_empty() {
        c.button(
            Rect(right - bw - 86., bottom, 76., 36.),
            cancel,
            ("back", 0),
            0,
        );
    }
    let button = Rect(right - bw, bottom, bw, 36.);
    if warn {
        c.hit(button, action);
        let color = if c.over(button) {
            if c.pressed == Some(action) {
                0x941f31
            } else {
                0xaa2738
            }
        } else {
            RED
        };
        c.fill(button, color | FIXED, 8.);
        c.center(button, label, 13, PAPER | FIXED, true);
    } else {
        c.button(button, label, action, 1);
    }
}
pub(crate) fn head(c: &mut Canvas, w: f32, h: f32, title: &str) -> Rect {
    let (x, y) = box_head(c, w, h, title);
    Rect(x, y, w, h)
}
pub(super) fn field(c: &mut Canvas, r: Rect, label: &str, text: &str, icon: &str, key: Action) {
    let Rect(x, y, w, h) = r;
    c.t(x, y + 4., 118., label, 14, INK, false);
    let rect = Rect(x + 124., y, w - 124., h);
    if key.0 != "none" {
        c.hit(rect, key);
    }
    c.fill(rect, PAPER, 8.);
    c.outline(
        rect,
        if c.over(rect) && key.0 != "none" {
            BLUE
        } else {
            0xcbd9ff
        },
        8.,
    );
    let empty = text.is_empty();
    c.t(
        x + 136.,
        y + 5.,
        w - 176.,
        if empty { "未填写" } else { text },
        13,
        if empty { SUB } else { 0x35425a },
        false,
    );
    if !icon.is_empty() {
        c.glyph(icon, x + w - 27., y + 10., 16., SUB);
    }
}
pub(super) fn hint(c: &Canvas, r: Rect, text: &str) {
    c.fill(r, PALES[2], 9.);
    c.glyph("info", r.0 + 13., r.1 + 14., 17., 0xaa560e);
    c.t(r.0 + 40., r.1 + 10., r.2 - 48., text, 13, 0x35425a, false);
}
pub(super) fn message(c: &mut Canvas, n: &Message, action: Action, error: &str) {
    let (w, h) = if n.unit { (608., 272.) } else { (594., 260.) };
    let r = head(c, w, h + if error.is_empty() { 0. } else { 54. }, &n.title);
    let y = r.1 + if n.unit { 113. } else { 112. };
    c.glyph(
        if n.icon.is_empty() { "info" } else { n.icon },
        r.0 + 28.,
        y - 12.,
        24.,
        if n.warning { RED } else { BLUE },
    );
    if n.line.chars().count() > 60 {
        c.wrap(Rect(r.0 + 66., y - 15., w - 94., 43.), &n.line, 14, INK);
    } else {
        c.t(r.0 + 66., y - 13., w - 94., &n.line, 14, INK, true);
    }
    if !error.is_empty() {
        c.wrap(Rect(r.0 + 28., r.1 + h - 65., w - 56., 48.), error, 13, RED);
    }
    c.wrap(
        Rect(r.0 + 28., y + 34., w - 56., h - 220.),
        &n.info,
        13,
        SUB,
    );
    footer(
        c,
        r,
        if n.button == "完成" && n.unit {
            ""
        } else if n.unit {
            "取消"
        } else {
            "返回"
        },
        &n.button,
        action,
        n.warning,
    );
}
fn segments(c: &mut Canvas, r: Rect, labels: [&str; 2], second: bool, key: &'static str) {
    let [first, last] = labels;
    choices(c, r, &[(first, 0), (last, 1)], second as usize, key);
}
/// Each choice carries its own action value, so the order can change freely.
fn choices(c: &mut Canvas, r: Rect, list: &[(&str, usize)], current: usize, key: &'static str) {
    let width = r.2 / list.len() as f32;
    c.fill(r, LINE, 8.);
    for (i, (label, value)) in list.iter().enumerate() {
        let selected = *value == current;
        let cell = Rect(r.0 + 3. + i as f32 * width, r.1 + 3., width - 6., r.3 - 6.);
        c.hit(cell, (key, *value));
        if selected || c.over(cell) {
            c.fill(cell, if selected { PAPER } else { BG }, 6.);
        }
        c.center(cell, label, 13, if selected { BLUE } else { SUB }, selected);
    }
}
pub(super) fn pager(c: &mut Canvas, x: f32, y: f32, start: usize, len: usize, step: usize) {
    if len <= step {
        return;
    }
    if start > 0 {
        c.button(
            Rect(x, y, 60., 31.),
            "上一页",
            ("sheetPage", start.saturating_sub(step)),
            4,
        );
    }
    c.center(
        Rect(x + 61., y, 56., 31.),
        &format!("{} / {}", start / step + 1, len.div_ceil(step)),
        12,
        SUB,
        false,
    );
    if start + step < len {
        c.button(
            Rect(x + 117., y, 60., 31.),
            "下一页",
            ("sheetPage", start + step),
            4,
        );
    }
}
pub(super) fn draw(c: &mut Canvas, m: &Model, d: &Inspector, _offset: f32) -> f32 {
    use Page::*;
    let count = d.ids.len();
    let mail = d.contact.email.as_str();
    let owner = d.index(m, 0).and_then(|k| m.owner(k)).map(|i| &m.units[i]);
    let net = if d.page == Batch && !d.network_changed {
        "保持不变".into()
    } else if let Some(id) = d.network {
        m.proxy_name(id).to_string()
    } else if let Some(u) = owner {
        format!(
            "跟随实例 · {}",
            u.proxy.map_or("默认网络", |id| m.proxy_name(id))
        )
    } else {
        "跟随绑定实例".into()
    };
    match d.page {
        LiveLog => live_log(c, m, d),
        UnitEdit | UnitNetwork | UnitAccount | UnitRate | UnitClient | UnitFolder => {
            unit_editor::draw(c, m, d)
        }
        Profile => {
            let add = count == 0;
            let title = if add {
                "添加账号".into()
            } else {
                owner.map_or_else(
                    || "账号资料".into(),
                    |u| format!("账号资料 · {}", u.profile.name),
                )
            };
            let r = head(c, 600., 590., &title);
            let x = r.0 + 28.;
            let y = r.1;
            let tags = d.contact.tags.join("、");
            let a = &d.contact;
            for (i, (label, value, icon)) in [
                ("登录邮箱", mail, ""),
                ("显示名称", a.alias.as_str(), ""),
                ("账号分组", a.group.as_str(), "edit"),
                ("标签", &tags, "tag"),
                ("账号代理", &net, "right"),
            ]
            .into_iter()
            .enumerate()
            {
                field(
                    c,
                    Rect(x, y + 93. + 58. * i as f32, 544., 36.),
                    label,
                    value,
                    icon,
                    match i {
                        0 if !add => ("none", 0),
                        4 => ("profileNetwork", 0),
                        _ => ("profileField", i),
                    },
                );
            }
            c.button(
                Rect(x, y + 385., 134., 35.),
                "    本机私密资料",
                ("privateFields", 0),
                4,
            );
            c.glyph("lock", x + 9., y + 395., 16., BLUE);
            if !add {
                c.button(
                    Rect(x + 195., y + 385., 128., 35.),
                    "账号管理",
                    ("accountTools", 0),
                    4,
                );
            }
            c.button(
                Rect(x + 415., y + 385., 128., 35.),
                "有效期与备注",
                ("profileField", 4),
                4,
            );
            hint(
                c,
                Rect(x, y + 447., 544., 46.),
                "私密字段由当前 Windows 用户的 DPAPI 保护。",
            );
            if add {
                c.button(
                    Rect(x, y + 538., 105., 35.),
                    "仅保存待授权",
                    ("saveContacts", 0),
                    4,
                );
            }
            footer(
                c,
                r,
                "取消",
                if add {
                    "添加并授权"
                } else {
                    "保存资料"
                },
                ("saveContacts", usize::from(add)),
                false,
            );
        }
        Batch => {
            let r = head(c, 600., 590., "批量编辑");
            let x = r.0 + 28.;
            let y = r.1;
            c.t(
                x,
                y + 91.,
                320.,
                &format!("已选择 {count} 个账号"),
                14,
                INK,
                true,
            );
            pager(c, x + 359., y + 88., d.start, count, 3);
            for (i, n) in (d.start..count).take(3).enumerate() {
                let b = y + 142. + 44. * i as f32;
                if let Some(k) = d.index(m, n) {
                    if let Some(u) = m.owner(k) {
                        workspace::number(c, Rect(x, b, 25., 25.), m.units[u].number);
                    }
                    c.t(x + 36., b, 500., &m.account_label(k), 14, INK, false);
                }
                c.fill(Rect(x, b + 33., 544., 1.), LINE, 0.);
            }
            let tags = d.contact.tags.join("、");
            for (j, (label, value, key)) in [
                (
                    "分组",
                    if d.group_changed {
                        d.contact.group.as_str()
                    } else {
                        "保持不变"
                    },
                    ("profileField", 2),
                ),
                (
                    "标签",
                    if d.tags_changed {
                        tags.as_str()
                    } else {
                        "保持不变"
                    },
                    ("profileField", 3),
                ),
                ("账号代理", &net, ("profileNetwork", 0)),
            ]
            .into_iter()
            .enumerate()
            {
                field(
                    c,
                    Rect(x, y + 307. + 58. * j as f32, 544., 36.),
                    label,
                    value,
                    "right",
                    key,
                );
            }
            footer(c, r, "取消", "保存更改", ("saveContacts", 0), false);
        }
        AccountNetwork => {
            let r = head(c, 600., 472., "选择账号代理");
            for (j, n) in (d.start..=m.proxies.len()).take(6).enumerate() {
                let node = n.checked_sub(1).and_then(|i| m.proxies.get(i));
                let row = Rect(r.0 + 28., r.1 + 80. + j as f32 * 50., 544., 44.);
                c.button(
                    row,
                    node.map_or("跟随绑定实例", |p| p.name.as_str()),
                    ("draftProxy", n),
                    if node.map(|p| p.id) == d.network {
                        3
                    } else {
                        4
                    },
                );
            }
            pager(c, r.0 + 28., r.1 + 420., d.start, m.proxies.len() + 1, 6);
            footer(c, r, "", "取消", ("back", 0), false);
        }
        Private => {
            let r = head(c, 590., 410., "本机私密资料");
            let x = r.0 + 30.;
            let y = r.1;
            c.glyph("lock", x, y + 94., 21., BLUE);
            c.t(
                x + 35.,
                y + 92.,
                480.,
                if mail.is_empty() {
                    "尚未添加账号"
                } else {
                    mail
                },
                14,
                INK,
                true,
            );
            for (i, (name, has, mask)) in [
                ("密码", d.password, "••••••••"),
                ("动态验证码", d.code, "•••  •••"),
            ]
            .into_iter()
            .enumerate()
            {
                let rect = Rect(x, y + 147. + 53. * i as f32, 530., 36.);
                field(
                    c,
                    rect,
                    name,
                    if has { mask } else { "未导入" },
                    "",
                    ("none", 0),
                );
                if has {
                    c.button(
                        Rect(x + 463., rect.1 + 3., 60., 30.),
                        "复制",
                        ("copyField", i + 1),
                        4,
                    );
                }
            }
            hint(
                c,
                Rect(x, y + 269., 530., 46.),
                "敏感信息仅在本机使用，请勿分享账号凭据。",
            );
            footer(c, r, "", "返回", ("back", 0), false);
        }
        Auth => {
            let r = head(c, 600., if d.full { 590. } else { 480. }, "重新授权");
            let x = r.0 + 28.;
            let y = r.1;
            c.glyph("globe", x, y + 94., 22., BLUE);
            c.t(x + 37., y + 92., 432., mail, 15, INK, true);
            if let Some(k) = d.index(m, 0) {
                c.badge(
                    Rect(x + 460., y + 94., 84., 24.),
                    m.accounts[k].access.text(),
                    SUB,
                    BG,
                );
            }
            let bar = Rect(x, y + if d.full { 142. } else { 148. }, 544., 36.);
            if d.can_automate() {
                choices(
                    c,
                    bar,
                    &[("自动授权", 2), ("内置浏览器", 0), ("系统浏览器", 1)],
                    if d.auto { 2 } else { d.external as usize },
                    "authMode",
                );
            } else {
                segments(c, bar, ["内置浏览器", "系统浏览器"], d.external, "authMode");
            }
            if d.full {
                c.t(x, y + 201., 100., "本机资料", 14, INK, true);
                c.t(x + 76., y + 203., 300., "仅在本机复制使用", 12, SUB, false);
                for (i, (key, value, enable)) in [
                    ("登录邮箱", mail, true),
                    ("密码", "••••••••••••", d.password),
                    ("动态验证码", "•••  •••", d.code),
                ]
                .into_iter()
                .enumerate()
                {
                    let ty = y + 250. + 54. * i as f32;
                    c.t(x, ty, 113., key, 13, SUB, false);
                    c.t(
                        x + 118.,
                        ty,
                        352.,
                        if enable { value } else { "未导入" },
                        13,
                        INK,
                        false,
                    );
                    if enable {
                        c.button(
                            Rect(x + 471., ty - 3., 73., 32.),
                            "复制",
                            ("copyField", i),
                            4,
                        );
                    }
                    c.fill(Rect(x, ty + 39., 544., 1.), LINE, 0.);
                }
                c.t(
                    x,
                    y + 411.,
                    544.,
                    if d.auto {
                        "在内置浏览器自动填写以上资料。遇到人机验证等步骤时由你完成。"
                    } else {
                        "请核对授权页面和目标账号。验证码仅在当前周期内有效。"
                    },
                    13,
                    SUB,
                    false,
                );
                c.t(
                    x,
                    y + 443.,
                    544.,
                    "可在系统浏览器完成登录后手动粘贴回调地址。",
                    13,
                    SUB,
                    false,
                );
                c.button(
                    Rect(x + 413., y + 469., 131., 35.),
                    "粘贴回调地址  ›",
                    ("manualHelp", 0),
                    4,
                );
            } else {
                c.t(x, y + 215., 220., "本机资料", 14, INK, true);
                c.button(
                    Rect(x + 412., y + 211., 132., 35.),
                    "本机私密资料  ›",
                    ("privateFields", 0),
                    4,
                );
                c.fill(Rect(x, y + 265., 544., 1.), LINE, 0.);
                c.wrap(
                    Rect(x, y + 295., 544., 55.),
                    if d.auto {
                        "在内置浏览器自动填写密码和 2FA。遇到人机验证或邮箱验证码时由你完成，之后自动继续。"
                    } else if d.external {
                        "授权窗口提供独立链接，请复制到系统浏览器。完成后只提交本次授权的回调地址。"
                    } else {
                        "请先核对授权页面和目标账号。账号不匹配时不会覆盖现有资料。"
                    },
                    13,
                    SUB,
                );
                c.button(
                    Rect(x + 409., y + 350., 135., 35.),
                    "手动回调说明",
                    ("manualHelp", 0),
                    4,
                );
            }
            footer(c, r, "取消", "开始授权", ("reviewIdentity", 0), false);
        }
        Callback | Identity | CheckImport | CheckExport | Notice => {
            let mut n = crate::app::inspector::Notice::default();
            let action = match d.page {
                Callback => {
                    n.title = "手动回调".into();
                    n.line = "在系统浏览器完成登录后，粘贴完整的本机回调地址。".into();
                    n.info = "请使用本次授权窗口中的专属链接。请勿将回调地址发送给他人。".into();
                    n.button = "进入授权".into();
                    n.icon = "paste";
                    ("prepareCallback", 0)
                }
                Identity => {
                    n.unit = !d.full;
                    n.title = "核对登录身份".into();
                    n.line = format!("{mail}   ·   本次授权的目标账号");
                    n.info = if d.auto {
                        "将在官方登录页填写本机保存的密码和 2FA，并确认允许 Codex 访问此账号。身份不匹配时禁止覆盖。"
                    } else {
                        "授权完成后核对实际登录身份。身份不匹配时禁止覆盖。"
                    }
                    .into();
                    n.button = "确认授权".into();
                    n.icon = "guard";
                    ("authorizeTarget", 0)
                }
                CheckImport => {
                    n.title = "检查导入结果".into();
                    let qty = d.imports.len() - d.skipped;
                    if d.update_existing {
                        n.line = format!("共 {qty} 条资料，允许更新匹配的账号和工作区。");
                        n.info =
                            "可能覆盖现有资料。导入时仍需核对身份，正在使用的账号受保护。".into();
                        n.warning = true;
                        n.button = "确认导入并更新".into();
                    } else {
                        n.line = format!(
                            "可导入 {qty} 个账号，跳过 {} 个重复或同邮箱账号。",
                            d.skipped
                        );
                        n.info = "保留现有资料。带登录资料的账号必须通过身份核对才能绑定。".into();
                        n.button = if qty == 0 {
                            "返回".into()
                        } else {
                            format!("导入 {qty} 个账号")
                        };
                    }
                    n.icon = "guard";
                    ("applyImport", 0)
                }
                CheckExport => {
                    n.title = format!("确认导出 {count} 个账号？");
                    n.line = "导出前核对账号与本机登录资料，如不匹配将中止。".into();
                    n.info = if d.complete_export {
                        "将导出全部私密和扩展字段，包括密码、验证器密钥及登录凭据。"
                    } else if d.export[1] || d.export[2] {
                        "文件包含选中的私密字段和明文登录凭据，请妥善保管。"
                    } else {
                        "文件可能包含可直接登录的明文凭据，请保存在安全位置。"
                    }
                    .into();
                    n.warning = d.complete_export || d.export[1] || d.export[2];
                    n.icon = "lock";
                    n.button = "选择位置".into();
                    ("writeExport", 0)
                }
                _ => {
                    message(c, &d.notice, ("noticeOK", 0), "");
                    return 0.;
                }
            };
            message(c, &n, action, "");
        }
        Import | Export => {
            let imp = d.page == Import;
            let r = head(c, 600., 590., if imp { "导入账号" } else { "导出账号" });
            let x = r.0 + 28.;
            let y = r.1;
            if imp {
                segments(
                    c,
                    Rect(x, y + 99., 544., 36.),
                    ["账号文件", "粘贴文本"],
                    d.paste,
                    "importMode",
                );
                c.outline(Rect(x, y + 158., 544., 176.), LINE, 12.);
                c.glyph("upload", x + 257., y + 178., 30., BLUE);
                let label = if !d.imports.is_empty() {
                    format!("已读取 {} 条资料", d.imports.len())
                } else if d.paste {
                    "每行一个邮箱或带密码和验证器密钥的资料".into()
                } else {
                    "选择 JSON 或 JSONL 账号文件".into()
                };
                c.center(Rect(x, y + 222., 544., 32.), &label, 14, INK, true);
                c.button(
                    Rect(x + 215., y + 272., 114., 35.),
                    if d.paste {
                        "输入文本"
                    } else {
                        "选择文件"
                    },
                    ("pickSource", 0),
                    0,
                );
                check(c, x, y + 359., d.update_existing, ("updateExisting", 0));
                c.t(
                    x + 28.,
                    y + 354.,
                    340.,
                    "更新匹配账号的已有资料",
                    14,
                    INK,
                    false,
                );
                c.hit(Rect(x + 22., y + 350., 310., 34.), ("updateExisting", 0));
                if !d.failed_files.is_empty() {
                    c.button(
                        Rect(x + 350., y + 349., 194., 34.),
                        &format!("{} 个文件失败 · 查看原因", d.failed_files.len()),
                        ("fileErrors", 0),
                        4,
                    );
                }
                c.t(
                    x,
                    y + 400.,
                    544.,
                    if d.update_existing {
                        "匹配邮箱和工作区后更新。登录资料仍需通过身份核对。"
                    } else {
                        "默认跳过已有邮箱。导入后核对登录身份，通过后才可用于绑定。"
                    },
                    13,
                    SUB,
                    false,
                );
            } else {
                field(
                    c,
                    Rect(x, y + 97., 544., 36.),
                    "导出范围",
                    &format!("当前选择或筛选结果 · {count} 个账号"),
                    "",
                    ("none", 0),
                );
                field(
                    c,
                    Rect(x, y + 157., 544., 36.),
                    "文件格式",
                    "JSON",
                    "",
                    ("none", 0),
                );
                c.t(x, y + 224., 200., "附加资料", 14, INK, true);
                for (i, name) in ["分组、标签和备注", "本机密码", "验证器密钥"]
                    .into_iter()
                    .enumerate()
                {
                    let b = y + 274. + i as f32 * 45.;
                    check(
                        c,
                        x,
                        b,
                        d.complete_export || d.export[i],
                        ("includeField", i),
                    );
                    c.t(x + 28., b - 5., 450., name, 14, INK, false);
                    c.hit(Rect(x + 24., b - 7., 450., 31.), ("includeField", i));
                }
            }
            hint(
                c,
                Rect(x, y + if imp { 453. } else { 439. }, 544., 46.),
                if imp {
                    "仅导入可信来源的文件，登录资料可能包含敏感信息。"
                } else {
                    "导出文件可能包含可直接登录的明文凭据。请妥善保存。"
                },
            );
            if imp {
                c.button(
                    Rect(x, y + 538., 172., 35.),
                    "读取本机登录账号",
                    ("local", 0),
                    4,
                );
            } else {
                check(c, x, y + 409., d.complete_export, ("fullExport", 0));
                c.t(
                    x + 28.,
                    y + 404.,
                    500.,
                    "导出上面全部资料及其他私密扩展字段",
                    14,
                    INK,
                    false,
                );
                c.hit(Rect(x + 24., y + 402., 480., 31.), ("fullExport", 0));
            }
            footer(
                c,
                r,
                "取消",
                if !imp {
                    "核对并导出"
                } else if d.paste {
                    "检查文本"
                } else {
                    "检查文件"
                },
                (if imp { "reviewImport" } else { "reviewExport" }, 0),
                false,
            );
        }
    }
    0.
}

fn live_log(c: &mut Canvas, m: &Model, d: &Inspector) {
    use crate::launch::batch::Stage;
    let Some(b) = &d.review else { return };
    let Some(unit) = m.units.iter().find(|u| u.profile.id == b.unit) else {
        return;
    };
    let v = b.live.lock().unwrap();
    let title = if b.detail {
        format!("本批日志 · {}", unit.profile.name)
    } else {
        "恢复日志".to_string()
    };
    let r = head(c, 820., 638., &title);
    let (l, y) = (r.0 + 28., r.1);
    let projects = v
        .rows
        .iter()
        .map(|r| r.project_no)
        .max()
        .unwrap_or_default();
    let name_width = (unit.profile.name.chars().count() as f32 * 16. + 18.).clamp(84., 206.);
    c.t(
        l,
        y + 90.,
        name_width - 8.,
        &unit.profile.name,
        15,
        INK,
        true,
    );
    c.badge(
        Rect(l + name_width, y + 92., 73., 23.),
        &format!("批次 {:03}", v.batch),
        BLUE,
        LIGHT,
    );
    c.t(
        l + name_width + 90.,
        y + 91.,
        400. - name_width,
        &format!("{projects} 个项目 · {} 条会话", v.rows.len()),
        13,
        SUB,
        false,
    );
    c.button(
        Rect(l + 500., y + 85., 122., 36.),
        &if b.project == 0 {
            "全部项目".into()
        } else {
            format!("项目 {:02}", b.project)
        },
        ("projectFilter", 0),
        0,
    );
    c.button(
        Rect(l + 632., y + 85., 132., 36.),
        if b.pending {
            "仅待核对"
        } else {
            "全部状态"
        },
        ("pendingFilter", 0),
        0,
    );
    c.fill(Rect(l, y + 138., 764., 1.), LINE, 0.);
    let mut rows = vec![];
    for row in &v.rows {
        let stage = v.display_stage(row);
        if b.project != 0 && b.project != row.project_no || b.pending && stage != Stage::Unknown {
            continue;
        }
        let (why, color) = automation::log_status(&v, row);
        rows.push((
            "当前",
            automation::short_stage(stage),
            color,
            format!("项目 {:02} · 会话 #{}　{}", row.project_no, row.number, why),
            (stage == Stage::Unknown && v.active).then_some(row.number),
        ));
    }
    if !b.pending {
        for event in &b.events {
            if b.project == 0 || event.message.contains(&format!("项目 {} · ", b.project)) {
                let (label, color) = automation::event_label(&event.event);
                rows.push((
                    event.time.as_str(),
                    label,
                    color,
                    event.message.clone(),
                    None,
                ));
            }
        }
    }
    drop(v);
    if rows.is_empty() {
        c.center(
            Rect(l, y + 171., 760., 270.),
            "没有匹配的记录",
            14,
            SUB,
            false,
        );
    }
    let start = d.start.min((rows.len().saturating_sub(1) / 7) * 7);
    for (n, (stamp, stage, color, msg, check)) in rows.iter().skip(start).take(7).enumerate() {
        let yy = y + 149. + n as f32 * 49.;
        if n > 0 {
            c.line(l + 95., yy - 18., l + 95., yy + 15., LINE, 1.);
        }
        c.t(
            l,
            yy + 11.,
            85.,
            stamp,
            if stamp.len() > 8 { 10 } else { 13 },
            SUB,
            false,
        );
        c.dot(l + 95., yy + 24., 4., *color);
        c.t(l + 117., yy + 11., 127., stage, 13, INK, true);
        c.t(
            l + 258.,
            yy + 11.,
            if check.is_some() { 388. } else { 500. },
            msg,
            13,
            INK,
            false,
        );
        if let Some(number) = check {
            c.button(
                Rect(l + 662., yy + 7., 87., 34.),
                "核对",
                ("liveCheck", *number),
                4,
            );
        }
    }
    c.fill(Rect(l, y + 510., 764., 46.), BG, 9.);
    c.glyph("info", l + 13., y + 526., 16., SUB);
    c.t(
        l + 41.,
        y + 520.,
        395.,
        "导出仅含批次、项目序号与会话状态，排除对话正文。",
        13,
        SUB,
        false,
    );
    pager(c, l + 449., y + 518., start, rows.len(), 7);
    c.button(
        Rect(l + 654., y + 516., 98., 34.),
        "导出诊断",
        ("liveExport", 0),
        4,
    );
    c.button(
        Rect(l, y + 586., 114., 36.),
        "历史记录",
        ("allHistory", 0),
        4,
    );
    footer(c, r, "返回", "完成", ("back", 0), false);
}
