use super::Login;
use crate::{forms::Form, model::now, paint::*};
use std::time::Instant;

impl Login {
    pub fn draw(&self, form: &Form, c: &mut Canvas) {
        let Rect(x, y, w, h) = form.rect;
        c.fill(Rect(x + 24., y + 20., 36., 36.), LIGHT, 10.);
        c.glyph("globe", x + 32., y + 28., 20., BLUE);
        c.t(
            x + 72.,
            y + 24.,
            154.,
            &format!("账号授权 {:02}", self.number),
            19,
            INK,
            true,
        );
        let failed = !self.failure.is_empty();
        let ready = self.entry.is_some() && !self.submitting && !failed;
        let (status, ink) = if failed {
            ("授权未完成".into(), RED)
        } else if self.checking {
            ("正在核对账号".into(), GREEN)
        } else if self.submitting {
            ("正在处理回调".into(), BLUE)
        } else if let Some(deadline) = self.deadline {
            let seconds = deadline.saturating_duration_since(Instant::now()).as_secs();
            (
                format!("等待浏览器授权   {}:{:02}", seconds / 60, seconds % 60),
                BLUE,
            )
        } else if self.worker.is_some() {
            ("正在排队，开始后再计时".into(), SUB)
        } else {
            ("正在生成授权链接".into(), SUB)
        };
        c.right(x + w - 320., y + 24., 296., &status, 13, ink, true);

        let now = now();
        let code = self.private.code(now);
        c.fill(Rect(x + 24., y + 76., 600., 156.), BG, 12.);
        for (i, (icon, label, value, button, action, enabled)) in [
            (
                "user",
                "账号",
                self.email.as_str(),
                "复制账号",
                "copyEmail",
                true,
            ),
            (
                "lock",
                "密码",
                if self.private.password().is_some() {
                    "••••••••••••"
                } else {
                    "未导入密码"
                },
                "复制密码",
                "copyPassword",
                self.private.password().is_some(),
            ),
            (
                "guard",
                "2FA 验证码",
                code.as_ref()
                    .map(|c| c.as_str())
                    .unwrap_or_else(|| self.private.missing_code()),
                "复制验证码",
                "copyCode",
                code.is_some(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let top = y + 76. + i as f32 * 52.;
            if i > 0 {
                c.fill(Rect(x + 40., top, 568., 1.), LINE, 0.);
            }
            c.glyph(icon, x + 40., top + 18., 16., SUB);
            c.t(x + 65., top + 13., 88., label, 13, SUB, true);
            c.t(
                x + 164.,
                top + 13.,
                318.,
                value,
                if i == 2 && enabled { 20 } else { 14 },
                if enabled { INK } else { SUB },
                i == 2 && enabled,
            );
            if i == 2 && enabled {
                let left = 30 - now.rem_euclid(30);
                let color = if left <= 5 { RED } else { GREEN };
                c.t(
                    x + 253.,
                    top + 14.,
                    150.,
                    &format!("{left} 秒后更新"),
                    12,
                    color,
                    false,
                );
            }
            if enabled {
                c.action(
                    Rect(x + 494., top + 10., 116., 32.),
                    "copy",
                    button,
                    (action, 0),
                    false,
                );
            }
        }

        c.t(x + 24., y + 249., 100., "浏览器授权", 15, INK, true);
        if ready && self.browser.is_some() {
            c.glyph("outside", x + 118., y + 256., 14., BLUE);
            c.t(x + 137., y + 250., 135., "返回登录页", 13, BLUE, true);
            c.hit(Rect(x + 112., y + 248., 102., 30.), ("focusAuth", 0));
        }
        if ready && self.can_automate() {
            c.glyph("lock", x + 226., y + 256., 14., BLUE);
            c.t(x + 245., y + 250., 80., "自动填写", 13, BLUE, true);
            c.hit(Rect(x + 220., y + 248., 94., 30.), ("autoAuth", 0));
        }
        c.t(
            x + 24.,
            y + 277.,
            304.,
            if let Some(pilot) = &self.pilot {
                if pilot.pause.is_some() {
                    "自动填写已暂停，请返回登录页处理。"
                } else {
                    "自动填写密码和 2FA，结束后清除会话。"
                }
            } else if self.proxy.is_some() {
                "内置登录已使用代理，外部浏览器需单独设置。"
            } else if self.browser.is_some() {
                "重开会话将关闭当前窗口，清除登录进度。"
            } else {
                "每次打开使用独立会话，登录后自动回调。"
            },
            13,
            SUB,
            false,
        );
        if ready {
            c.action(
                Rect(x + 334., y + 258., 135., 36.),
                "copy",
                "复制授权链接",
                ("copyUrl", 0),
                false,
            );
            c.action(
                Rect(x + 479., y + 258., 145., 36.),
                "globe",
                if self.browser.is_some() {
                    "重开独立会话"
                } else {
                    "打开内置浏览器"
                },
                ("openAuth", 0),
                true,
            );
        }
        c.fill(Rect(x + 24., y + 319., 600., 1.), LINE, 0.);
        c.t(x + 24., y + 331., 260., "手动回调", 15, INK, true);
        c.outline(Rect(x + 24., y + 366., 512., 36.), 0xc8d4e4, 8.);
        c.action(
            Rect(x + 546., y + 366., 78., 36.),
            "paste",
            "粘贴",
            ("pasteCallback", 0),
            false,
        );
        c.t(
            x + 24.,
            y + 406.,
            600.,
            "外部浏览器未自动完成时，粘贴地址栏中含 code 和 state 的完整回调链接。",
            12,
            SUB,
            false,
        );
        let (message, color) = if !form.error.is_empty() {
            (form.error.as_str(), RED)
        } else if failed {
            (self.failure.as_str(), RED)
        } else if let Some((hint, _)) = self.hint.filter(|(_, until)| *until > now) {
            (hint, GREEN)
        } else if let Some(pilot) = &self.pilot {
            (pilot.status, if pilot.pause.is_some() { RED } else { BLUE })
        } else if self.private_error {
            ("无法解密本机登录资料，请手动登录或重新导入。", RED)
        } else {
            ("", SUB)
        };
        c.wrap(Rect(x + 24., y + 436., 600., 39.), message, 13, color);

        let bottom = y + h - 57.;
        if failed {
            c.button(Rect(x + 396., bottom, 96., 36.), "关闭", ("back", 0), 0);
            c.button(
                Rect(x + 504., bottom, 120., 36.),
                "重新授权",
                ("retryAuth", 0),
                1,
            );
        } else {
            c.button(Rect(x + 24., bottom, 100., 36.), "取消授权", ("back", 0), 2);
            c.button(
                Rect(x + 392., bottom, 100., 36.),
                "收起",
                ("hideAuth", 0),
                0,
            );
            if ready {
                c.button(
                    Rect(x + 504., bottom, 120., 36.),
                    "提交回调",
                    ("submit", 0),
                    1,
                );
            } else {
                c.fill(Rect(x + 504., bottom, 120., 36.), BG, 8.);
                c.center(
                    Rect(x + 504., bottom, 120., 36.),
                    "提交回调",
                    14,
                    SUB,
                    false,
                );
            }
        }
    }
}
