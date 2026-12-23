use crate::{
    model::{AutoVerify, TestSettings, DEFAULT_TEST_MODEL, PELICAN_LABEL},
    paint::*,
    upstream::{TEST_EFFORTS, TEST_MODELS},
};
use anyhow::{ensure, Result};
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use windows::{
    core::{w, HSTRING, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::Dialogs::*, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
    },
};

fn selection(buffer: &[u16]) -> Vec<PathBuf> {
    // Explorer returns either path\0 or folder\0file1\0file2\0\0.
    let mut names = buffer
        .split(|&c| c == 0)
        .take_while(|part| !part.is_empty())
        .map(OsString::from_wide);
    let Some(first) = names.next() else {
        return Vec::new();
    };
    let first = PathBuf::from(first);
    let files: Vec<_> = names.map(|name| first.join(name)).collect();
    if files.is_empty() {
        vec![first]
    } else {
        files
    }
}

pub fn file_dialog(owner: HWND, save: bool) -> Result<Vec<PathBuf>> {
    files(owner, save.then_some("codex_accounts_codexdock.json"), None)
}

pub fn batch_destination(owner: HWND) -> Result<Option<PathBuf>> {
    let filter = (w!("CodexDock 批次诊断\0*.log\0\0"), w!("log"));
    Ok(files(owner, Some("CodexDock-batch.log"), Some(filter))?.pop())
}

pub fn export_log(owner: HWND, root: &Path) {
    let export = || -> Result<bool> {
        let suggested = chrono::Local::now()
            .format("CodexDock-%Y%m%d-%H%M%S.log")
            .to_string();
        let filter = (w!("CodexDock 诊断日志\0*.log\0\0"), w!("log"));
        let Some(path) = files(owner, Some(&suggested), Some(filter))?.pop() else {
            return Ok(false);
        };
        crate::diagnostics::export(root, &path)?;
        Ok(true)
    };
    let (message, icon) = match export() {
        Ok(false) => return,
        Ok(true) => (
            "已导出诊断日志。排查问题时只需提供这个 .log 文件。".to_owned(),
            MB_ICONINFORMATION,
        ),
        Err(e) => (format!("导出失败，{e}"), MB_ICONERROR),
    };
    unsafe {
        MessageBoxW(
            owner,
            &HSTRING::from(message),
            w!("CodexDock · 诊断日志"),
            icon,
        );
    }
}

pub fn proxy_file(owner: HWND, core: bool) -> Result<Option<PathBuf>> {
    let filter = if core {
        (w!("Mihomo 官方压缩包\0*.zip\0\0"), w!("zip"))
    } else {
        (w!("Mihomo / Clash 配置\0*.yaml;*.yml\0\0"), w!("yaml"))
    };
    Ok(files(owner, None, Some(filter))?.pop())
}

fn files(
    owner: HWND,
    suggestion: Option<&str>,
    filter: Option<(windows::core::PCWSTR, windows::core::PCWSTR)>,
) -> Result<Vec<PathBuf>> {
    let mut name = vec![0u16; 65536];
    let save = suggestion.is_some();
    if let Some(suggestion) = suggestion {
        for (a, b) in name.iter_mut().zip(suggestion.encode_utf16()) {
            *a = b
        }
    }
    let mut opts = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.map_or(w!("JSON 文件\0*.json\0\0"), |f| f.0),
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        lpstrDefExt: filter.map_or(w!("json"), |f| f.1),
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else if filter.is_some() {
                OFN_FILEMUSTEXIST
            } else {
                OFN_FILEMUSTEXIST | OFN_ALLOWMULTISELECT
            },
        ..Default::default()
    };
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut opts)
        } else {
            GetOpenFileNameW(&mut opts)
        }
    };
    if !ok.as_bool() {
        let error = unsafe { CommDlgExtendedError() };
        ensure!(
            error != FNERR_BUFFERTOOSMALL,
            "文件名总长超出选择框限制，请分批选择"
        );
        ensure!(error.0 == 0, "打开文件选择框失败（{}）", error.0);
        return Ok(Vec::new());
    }
    // When saving, the old suggested filename can still be in the buffer.
    if save {
        let end = name.iter().position(|&v| v == 0).unwrap_or(name.len());
        name.truncate(end);
    }
    Ok(selection(&name))
}

#[test]
fn dialog_selection_handles_spaces_and_unicode() {
    let read = |s: &str| selection(&s.encode_utf16().collect::<Vec<_>>());
    assert_eq!(
        read("C:\\示例\\a b.json\0\0"),
        [PathBuf::from(r"C:\示例\a b.json")]
    );
    assert_eq!(
        read("C:\\示例\0a b.json\0二.json\0\0"),
        [
            PathBuf::from(r"C:\示例\a b.json"),
            PathBuf::from(r"C:\示例\二.json")
        ]
    );
    assert!(read("\0\0").is_empty());
}

pub struct Entry {
    label: String,
    hwnd: HWND,
    rect: Rect,
}
pub const AUTH_SIZE: (f32, f32) = (648., 534.);
pub struct Form {
    pub mail_proxy: Option<(uuid::Uuid, String)>,
    pub title: String,
    pub key: Action,
    pub submit: String,
    help: String,
    fields: Vec<Entry>,
    font: HFONT,
    font_height: i32,
    pub rect: Rect,
    pub error: String,
    pub test_accounts: Vec<String>,
    model_picker: Option<HWND>,
    effort: &'static str,
    pub taskbar_quota: bool,
    pub taskbar_sessions: bool,
    pub auto_verify: AutoVerify,
    pub auto_update: bool,
    pub install_on_exit: bool,
    other_prompt: String,
    reply_kind: Option<&'static str>,
    pub unit_confirmation: Option<crate::app::inspector::Notice>,
}
impl Drop for Form {
    fn drop(&mut self) {
        unsafe {
            for e in &self.fields {
                let _ = DestroyWindow(e.hwnd);
            }
            if let Some(picker) = self.model_picker {
                let _ = DestroyWindow(picker);
            }
            let _ = DeleteObject(self.font);
        }
    }
}
impl Form {
    fn input_font(height: i32) -> HFONT {
        unsafe {
            CreateFontW(
                -height,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                w!("Microsoft YaHei UI"),
            )
        }
    }
    pub fn new(
        owner: HWND,
        canvas: &Canvas,
        key: Action,
        title: &str,
        help: &str,
        submit: &str,
        items: &[(&str, String)],
    ) -> Result<Self> {
        let font_height = (15. * canvas.scale) as i32;
        let font = Self::input_font(font_height);
        let mut f = Self {
            mail_proxy: None,
            title: title.to_string(),
            key,
            submit: submit.into(),
            help: help.to_owned(),
            fields: vec![],
            font,
            font_height,
            rect: Rect(268., 0., 584., 0.),
            error: String::new(),
            test_accounts: Vec::new(),
            model_picker: None,
            effort: TestSettings::default_effort(DEFAULT_TEST_MODEL),
            taskbar_quota: false,
            taskbar_sessions: false,
            auto_verify: AutoVerify::default(),
            auto_update: false,
            install_on_exit: true,
            other_prompt: String::new(),
            reply_kind: None,
            unit_confirmation: None,
        };
        let mut y = if help.is_empty() { 56. } else { 111. };
        if key.0 == "libraryTest" {
            f.other_prompt = crate::upstream::PELICAN.into();
            y += 46.;
        }
        for (label, value) in items {
            let (left, width) = match (key.0, f.fields.len()) {
                ("interval", 0) => (26., 256.),
                ("interval", 1) => (302., 256.),
                _ => (26., 532.),
            };
            let multi = label.starts_with('*');
            let read = matches!(key.0, "view" | "resumeSelected");
            let h = if key.0 == "resumeSelected" {
                (value.lines().count() as f32 * 23. + 12.).min(256.)
            } else if read {
                320.
            } else if multi {
                134.
            } else {
                32.
            };
            let style = if multi {
                ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL
            } else {
                ES_AUTOHSCROLL
            };
            let mut flags = WS_CHILD | WS_TABSTOP | WINDOW_STYLE(style as u32);
            if multi {
                flags |= WS_VSCROLL
            }
            if read {
                flags |= WINDOW_STYLE(ES_READONLY as u32)
            }
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    &HSTRING::from(value.replace("\r\n", "\n").replace('\n', "\r\n")),
                    flags,
                    0,
                    0,
                    10,
                    10,
                    owner,
                    None,
                    None,
                    None,
                )?
            };
            unsafe {
                SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(0));
                if key.0 == "text" {
                    // Leave room for the overflow sentinel checked by values().
                    SendMessageW(
                        hwnd,
                        windows::Win32::UI::Controls::EM_SETLIMITTEXT,
                        WPARAM(150001),
                        LPARAM(0),
                    );
                }
            }
            f.fields.push(Entry {
                label: label.trim_start_matches('*').to_owned(),
                hwnd,
                rect: Rect(left, y + 28., width, h),
            });
            if key.0 != "interval" || f.fields.len() != 1 {
                y += h + 41.;
            }
        }
        f.rect.3 = y + 90.;
        if key.0 == "backup" {
            f.rect.3 += 36.;
        }
        if key.0 == "interval" {
            f.rect.3 = 531.;
        }
        if matches!(key.0, "mail" | "text" | "files") {
            f.rect = Rect(240., 0., 640., if key.0 == "text" { 472. } else { 403. });
            if let Some(field) = f.fields.first_mut() {
                field.rect = Rect(23., 195., 594., if key.0 == "mail" { 38. } else { 153. });
            }
        }
        if key.0 == "authorize" {
            f.rect = Rect(0., 0., AUTH_SIZE.0, AUTH_SIZE.1);
            f.fields[0].rect = Rect(24., 366., 512., 36.);
            unsafe {
                SendMessageW(
                    f.fields[0].hwnd,
                    windows::Win32::UI::Controls::EM_SETLIMITTEXT,
                    WPARAM(16385),
                    LPARAM(0),
                );
            }
        }
        f.layout(canvas);
        if let Some(e) = f.fields.first() {
            unsafe {
                let _ = SetFocus(e.hwnd);
            }
        }
        Ok(f)
    }
    pub fn add_test_settings(&mut self, owner: HWND, canvas: &Canvas) -> Result<()> {
        unsafe {
            let picker = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("COMBOBOX"),
                None,
                WS_CHILD
                    | WS_TABSTOP
                    | WS_VSCROLL
                    | WINDOW_STYLE((CBS_DROPDOWN | CBS_AUTOHSCROLL) as u32),
                0,
                0,
                10,
                10,
                owner,
                None,
                None,
                None,
            )?;
            self.model_picker = Some(picker);
            SendMessageW(picker, WM_SETFONT, WPARAM(self.font.0 as usize), LPARAM(0));
            for &model in TEST_MODELS {
                let text = HSTRING::from(model);
                let index = SendMessageW(
                    picker,
                    CB_ADDSTRING,
                    WPARAM(0),
                    LPARAM(text.as_ptr() as isize),
                );
                ensure!(index.0 >= 0, "加载模型列表失败");
            }
            let default = TEST_MODELS
                .iter()
                .position(|&id| id == DEFAULT_TEST_MODEL)
                .ok_or_else(|| anyhow::anyhow!("缺少默认测智模型"))?;
            SendMessageW(picker, CB_SETCURSEL, WPARAM(default), LPARAM(0));
        }
        self.rect.3 += 80.;
        self.layout(canvas);
        Ok(())
    }
    pub fn restore_test_settings(&mut self, test: &TestSettings) -> Result<()> {
        let picker = self
            .model_picker
            .ok_or_else(|| anyhow::anyhow!("请先打开测智设置"))?;
        unsafe {
            SetWindowTextW(picker, &HSTRING::from(test.model.as_str()))?;
        }
        self.effort = TEST_EFFORTS
            .iter()
            .find(|(id, _)| *id == test.effort)
            .ok_or_else(|| anyhow::anyhow!("请选择思考强度"))?
            .0;
        Ok(())
    }
    pub fn model_selected(&mut self, hwnd: HWND) {
        if self.model_picker == Some(hwnd) {
            let index = unsafe { SendMessageW(hwnd, CB_GETCURSEL, WPARAM(0), LPARAM(0)) };
            if let Some(model) = TEST_MODELS.get(index.0 as usize) {
                self.effort = TestSettings::default_effort(model);
                self.error.clear();
            }
        }
    }
    pub fn select_effort(&mut self, index: usize) {
        if let Some(&(effort, _)) = TEST_EFFORTS.get(index) {
            self.effort = effort;
            self.error.clear();
        }
    }
    pub fn test_settings(&self) -> Result<TestSettings> {
        let picker = self
            .model_picker
            .ok_or_else(|| anyhow::anyhow!("请选择模型"))?;
        let mut buf = [0u16; 130];
        let len = unsafe { GetWindowTextW(picker, &mut buf) } as usize;
        ensure!(len <= 128, "模型名称过长");
        TestSettings::new(&String::from_utf16_lossy(&buf[..len]), self.effort)
    }
    pub fn hide_inputs(&self) {
        for field in &self.fields {
            unsafe {
                let _ = ShowWindow(field.hwnd, SW_HIDE);
            }
        }
    }
    pub fn layout(&mut self, c: &Canvas) {
        self.rect.1 = (c.height - self.rect.3) * 0.5;
        // A modeless authorization window can move to a monitor with a
        // different scale while its callback EDIT contains unsent input.
        let height = (15. * c.scale) as i32;
        if height != self.font_height && !self.fields.is_empty() {
            let font = Self::input_font(height);
            if !font.is_invalid() {
                unsafe {
                    for field in &self.fields {
                        SendMessageW(field.hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
                    }
                    if let Some(picker) = self.model_picker {
                        SendMessageW(picker, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
                    }
                    let _ = DeleteObject(self.font);
                }
                self.font = font;
                self.font_height = height;
            }
        }
        if let Some(picker) = self.model_picker {
            let Rect(x, y, _, h) = self.rect;
            let s = c.scale;
            unsafe {
                SendMessageW(
                    picker,
                    CB_SETITEMHEIGHT,
                    WPARAM(usize::MAX),
                    LPARAM((28. * s) as isize),
                );
                let _ = SetWindowPos(
                    picker,
                    None,
                    ((c.left + x + 26.) * s) as i32,
                    ((y + h - 140.) * s) as i32,
                    (201. * s) as i32,
                    (300. * s) as i32,
                    SWP_NOZORDER | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
            }
        }
        for e in &self.fields {
            let r = e.rect;
            let s = c.scale;
            unsafe {
                let _ = SetWindowPos(
                    e.hwnd,
                    None,
                    ((c.left + self.rect.0 + r.0 + 8.) * s) as i32,
                    ((self.rect.1 + r.1 + 5.) * s) as i32,
                    ((r.2 - 16.) * s) as i32,
                    ((r.3 - 8.) * s) as i32,
                    SWP_NOZORDER | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
            }
        }
    }
    pub fn switch_test_prompt(&mut self, mode: usize) -> Result<()> {
        if self.key.0 == "libraryTest" && self.key.1 != mode {
            let current = self.values()?.remove(0);
            let input = self.fields[0].hwnd;
            unsafe {
                SetWindowTextW(input, &HSTRING::from(&self.other_prompt))?;
                let _ = SetFocus(input);
            }
            self.other_prompt = current;
            self.key.1 = mode;
            self.error.clear();
        }
        Ok(())
    }
    pub fn paste(&self) {
        if let Some(e) = self.fields.first() {
            unsafe {
                let _ = SetFocus(e.hwnd);
                SendMessageW(
                    e.hwnd,
                    windows::Win32::UI::Controls::EM_SETSEL,
                    WPARAM(0),
                    LPARAM(-1),
                );
                SendMessageW(e.hwnd, WM_PASTE, WPARAM(0), LPARAM(0));
            }
        }
    }
    pub fn clear_input(&self) {
        if let Some(e) = self.fields.first() {
            unsafe {
                let _ = SetWindowTextW(e.hwnd, w!(""));
            }
        }
    }
    pub fn values(&self) -> Result<Vec<String>> {
        let mut values = Vec::new();
        for e in &self.fields {
            unsafe {
                let len = GetWindowTextLengthW(e.hwnd);
                ensure!((0..=150000).contains(&len), "输入内容过长");
                let mut buf = zeroize::Zeroizing::new(vec![0u16; (len + 1) as usize]);
                let n = GetWindowTextW(e.hwnd, &mut buf);
                values.push(
                    String::from_utf16_lossy(&buf[..n as usize])
                        .trim()
                        .to_owned(),
                );
            }
        }
        Ok(values)
    }
    fn add_account(&self, c: &mut Canvas) {
        let Rect(x, y, w, h) = self.rect;
        let key = self.key.0;
        c.panel(self.rect);
        c.t(x + 22., y + 26., 336., "添加账号", 18, INK, true);
        c.tile(
            Rect(x + w - 54., y + 22., 32., 32.),
            "close",
            ("back", 0),
            false,
        );
        c.fill(Rect(x + 22., y + 71., 596., 43.), BG, 11.);
        for (idx, (action, icon, label)) in [
            ("mail", "globe", "内置浏览器授权"),
            ("files", "folder", "JSON / 本机账号"),
            ("text", "paste", "临时文本导入"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect(x + 26. + idx as f32 * 196., y + 75., 193., 35.);
            let selected = action == key;
            let ink = if selected { BLUE } else { SUB };
            c.hit(r, (action, 0));
            if selected {
                c.fade_round(Rect(r.0, r.1 + 1., r.2, r.3), INK, 7., 0.06);
                c.fill(r, PAPER, 7.)
            } else if c.over(r) {
                c.fill(r, LINE, 7.)
            }
            c.glyph(icon, r.0 + 32., r.1 + 9.5, 16., ink);
            c.t(r.0 + 55., r.1 + 4., 132., label, 13, ink, true);
        }
        c.glyph("guard", x + 22., y + 130., 15., GREEN);
        c.t(x + 44., y + 125., 566., &self.help, 12, SUB, false);
        match key {
            "files" => {
                for (i, icon, title, note, key, label) in [
                    (
                        0,
                        "upload",
                        "从 JSON 文件导入",
                        "可多选 Cockpit Tools 和 CodexDock 导出的 JSON 文件。",
                        "import",
                        "选择文件",
                    ),
                    (
                        1,
                        "user",
                        "读取本机账号",
                        "通过 Codex CLI 核对本机已登录账号的邮箱和套餐。",
                        "local",
                        "获取账号",
                    ),
                ] {
                    let yy = y + 162. + i as f32 * 84.;
                    c.fill(Rect(x + 22., yy, 596., 74.), BG, 11.);
                    c.glyph(icon, x + 39., yy + 26., 22., BLUE);
                    c.t(x + 77., yy + 11., 362., title, 14, INK, true);
                    c.t(x + 77., yy + 36., 388., note, 12, SUB, false);
                    c.action(
                        Rect(x + 492., yy + 20., 110., 35.),
                        icon,
                        label,
                        (key, 0),
                        i == 0,
                    );
                }
            }
            _ => {
                let field = &self.fields[0];
                c.t(x + 23., y + 163., 461., &field.label, 13, INK, true);
                let r = field.rect;
                c.outline(Rect(x + r.0, y + r.1, r.2, r.3), 0xd9dfe9, 8.);
                if key == "mail" {
                    c.fill(Rect(x + 22., y + 248., 596., 66.), BG, 10.);
                    c.glyph("globe", x + 36., y + 272., 17., BLUE);
                    let network = self
                        .mail_proxy
                        .as_ref()
                        .map_or("默认网络", |(_, name)| name.as_str());
                    c.t(
                        x + 66.,
                        y + 257.,
                        351.,
                        &format!("账号代理 · {network}"),
                        13,
                        INK,
                        true,
                    );
                    c.t(
                        x + 66.,
                        y + 280.,
                        351.,
                        "登录、核对身份和首次刷新都使用此设置。",
                        12,
                        SUB,
                        false,
                    );
                    c.button(
                        Rect(x + 475., y + 264., 124., 34.),
                        "选择代理",
                        ("mailProxy", 0),
                        0,
                    );
                }
                let bottom = y + h - 56.;
                c.button(Rect(x + 401., bottom, 60., 35.), "取消", ("back", 0), 0);
                c.action(
                    Rect(x + 470., bottom, 148., 35.),
                    if key == "mail" { "globe" } else { "plus" },
                    &self.submit,
                    ("submit", 0),
                    true,
                );
                if key == "mail" {
                    c.glyph("plus", x + 23., bottom + 10., 15., BLUE);
                    c.t(x + 44., bottom + 4., 190., "保存待授权卡片", 13, BLUE, true);
                    c.hit(Rect(x + 22., bottom, 145., 35.), ("pending", 0));
                }
            }
        }
        let (error_y, error_width) = if key == "files" {
            (h - 53., 512.)
        } else {
            (h - 87., w - 44.)
        };
        c.t(
            x + 22.,
            y + error_y,
            error_width,
            &self.error,
            12,
            RED,
            false,
        );
        if key == "files" {
            c.button(
                Rect(x + 547., y + h - 56., 70., 35.),
                "取消",
                ("back", 0),
                0,
            )
        }
    }
    // Keep the original text in the native read-only EDIT. Classification is
    // only a label and is never used to choose a renderer or change the reply.
    pub fn show_reply(&mut self, canvas: &Canvas, text: &str, failed: bool) {
        let source = text.trim_start();
        self.reply_kind = Some(if failed {
            "错误"
        } else if source.starts_with("<svg") {
            "SVG"
        } else if source.starts_with("<html") || source.starts_with("<!DOCTYPE html") {
            "HTML"
        } else {
            "文本"
        });
        if !failed {
            self.title = "回复原文".into();
        }
        self.rect = Rect((WIDTH - 794.) / 2., 0., 794., 566.);
        self.fields[0].rect = Rect(27., 144., 740., 309.);
        self.layout(canvas);
    }
    fn draw_reply(&self, c: &mut Canvas, kind: &str) {
        let Rect(x, y, w, h) = self.rect;
        c.panel(self.rect);
        c.t(x + 26., y + 21., w - 100., &self.title, 20, INK, true);
        c.tile(
            Rect(x + w - 54., y + 20., 32., 32.),
            "close",
            ("back", 0),
            false,
        );
        c.line(x + 1., y + 65., x + w - 1., y + 65., LINE, 1.);
        let n = self.key.1;
        let tone = (n.saturating_sub(1)) % TONES.len();
        c.badge(
            Rect(x + 28., y + 90., 27., 26.),
            &format!("{n:02}"),
            TONES[tone],
            PALES[tone],
        );
        c.t(x + 64., y + 89., 610., &self.help, 15, INK, true);
        c.badge(Rect(x + w - 76., y + 91., 47., 24.), kind, BLUE, LIGHT);
        let Rect(l, t, b, a) = self.fields[0].rect;
        let body = Rect(x + l, y + t, b, a);
        c.fill(body, PAPER, 9.);
        c.outline(body, LINE, 9.);
        c.t(x + 27., y + 461., w - 54., &self.error, 13, RED, false);
        c.line(x + 1., y + h - 68., x + w - 1., y + h - 68., LINE, 1.);
        c.button(
            Rect(x + w - 230., y + h - 52., 76., 36.),
            "返回",
            ("submit", 0),
            0,
        );
        c.button(
            Rect(x + w - 144., y + h - 52., 120., 36.),
            "复制回复",
            ("copyResult", n),
            1,
        );
    }
    pub fn draw(&self, c: &mut Canvas, updater: &crate::update::Updater) {
        if let Some(kind) = self.reply_kind {
            self.draw_reply(c, kind);
            return;
        }
        if matches!(self.key.0, "mail" | "files" | "text") {
            self.add_account(c);
            return;
        }
        let Rect(x, y, w, h) = self.rect;
        c.panel(self.rect);
        c.t(x + 26., y + 19., w - 90., &self.title, 20, INK, true);
        c.tile(
            Rect(x + w - 52., y + 13., 36., 34.),
            "close",
            ("back", 0),
            false,
        );
        c.wrap(Rect(x + 26., y + 57., w - 52., 51.), &self.help, 14, SUB);
        if self.key.0 == "libraryTest" {
            for (mode, dx, icon, label) in [
                (1, 0., "pen", "自定义提示词"),
                (0, 270., "lab", PELICAN_LABEL),
            ] {
                let r = Rect(x + 26. + dx, y + 106., 262., 36.);
                let selected = self.key.1 == mode;
                let ink = if selected { BLUE } else { INK };
                c.hit(r, ("testMode", mode));
                c.fill(r, if selected { LIGHT } else { PAPER }, 8.);
                c.outline(r, if selected || c.over(r) { BLUE } else { LINE }, 8.);
                c.glyph(icon, r.0 + 14., r.1 + 10., 16., ink);
                c.t(r.0 + 39., r.1 + 5., 180., label, 13, ink, selected);
                if selected {
                    c.glyph("check", r.0 + r.2 - 30., r.1 + 10., 16., BLUE);
                }
            }
        }
        if self.key.0 == "backup" {
            let action = ("includePrivate", 0);
            crate::view::check(c, x + 27., y + 117., self.key.1 != 0, action);
            c.t(
                x + 53.,
                y + 112.,
                w - 80.,
                "同时导出备注、密码、2FA 等私密信息和扩展字段",
                13,
                INK,
                false,
            );
            c.hit(Rect(x + 49., y + 110., 338., 30.), action);
        }
        for e in &self.fields {
            let r = e.rect;
            c.t(x + r.0, y + r.1 - 29., r.2, &e.label, 13, INK, true);
            c.outline(Rect(x + r.0, y + r.1, r.2, r.3), 0xc8d4e4, 7.);
        }
        if self.model_picker.is_some() {
            let top = y + h - 140.;
            c.t(
                x + 26.,
                top - 29.,
                201.,
                "模型（可直接输入）",
                13,
                INK,
                true,
            );
            c.t(
                x + 243.,
                top - 29.,
                310.,
                &format!("思考强度 · {}", self.effort),
                13,
                INK,
                true,
            );
            for (i, &(effort, label)) in TEST_EFFORTS.iter().enumerate() {
                let selected = self.effort == effort;
                let r = Rect(x + 243. + 53. * i as f32, top, 50., 34.);
                c.hit(r, ("testEffort", i));
                c.fill(r, if selected { LIGHT } else { PAPER }, 7.);
                c.outline(r, if selected || c.over(r) { BLUE } else { LINE }, 7.);
                c.center(r, label, 13, if selected { BLUE } else { SUB }, selected);
            }
        }
        if self.key.0 == "interval" {
            c.t(
                x + 26.,
                y + 174.,
                532.,
                "可设 30 到 86400 秒，填 0 暂停该组自动刷新与验证。实例停止后按账号池间隔刷新。",
                12,
                SUB,
                false,
            );
            let quota = ("taskbarQuota", 0);
            crate::view::check(c, x + 27., y + 214., self.taskbar_quota, quota);
            c.t(x + 53., y + 209., 112., "任务栏显示额度", 13, INK, true);
            c.t(x + 168., y + 209., 130., "关闭后移至托盘", 12, SUB, false);
            c.hit(Rect(x + 49., y + 207., 235., 31.), quota);
            let sessions = ("taskbarSessions", 0);
            crate::view::check(c, x + 303., y + 214., self.taskbar_sessions, sessions);
            c.t(x + 329., y + 209., 115., "任务栏会话状态", 13, INK, true);
            c.t(x + 441., y + 209., 120., "重启桌面实例生效", 12, SUB, false);
            c.hit(Rect(x + 325., y + 207., 233., 31.), sessions);

            for (left, checked, key, label) in [
                (
                    27.,
                    self.auto_verify.retry_failed,
                    "retryFailed",
                    "刷新失败后自动重试验证",
                ),
                (
                    303.,
                    self.auto_verify.verify_imported,
                    "verifyImported",
                    "自动验证已导入的账号",
                ),
            ] {
                let action = (key, 0);
                crate::view::check(c, x + left, y + 250., checked, action);
                c.t(x + left + 26., y + 245., 222., label, 13, INK, true);
                c.hit(Rect(x + left + 22., y + 243., 160., 31.), action);
            }
            c.fill(Rect(x + 26., y + 281., 532., 111.), BG, 9.);
            c.t(
                x + 39.,
                y + 289.,
                340.,
                concat!(
                    "CodexDock  v",
                    env!("CARGO_PKG_VERSION"),
                    "    ·    GitHub Releases"
                ),
                14,
                INK,
                true,
            );
            c.button(
                Rect(x + 429., y + 290., 116., 31.),
                "查看更新日志",
                ("releaseNotes", 0),
                0,
            );
            let latest = updater.latest.as_deref().unwrap_or("未获取");
            let checked = updater.checked.as_deref().unwrap_or("尚未检查");
            c.t(
                x + 39.,
                y + 319.,
                493.,
                &format!("最新版本　{latest}　　　 上次检查　{checked}"),
                12,
                SUB,
                false,
            );
            let status = if updater.status.is_empty() {
                "可手动检查，下载后将验证签名和文件"
            } else {
                &updater.status
            };
            c.t(x + 39., y + 347., 500., status, 13, INK, false);
            if let Some(percent) = updater.percent {
                c.fill(Rect(x + 39., y + 379., 504., 4.), LINE, 2.);
                if percent > 0 {
                    c.fill(
                        Rect(x + 39., y + 379., 504. * percent as f32 / 100., 4.),
                        BLUE,
                        2.,
                    );
                }
            }
            for (left, enabled, key, text) in [
                (
                    27.,
                    self.auto_update,
                    "autoUpdate",
                    "启动时及每小时自动检查并下载",
                ),
                (
                    303.,
                    self.install_on_exit,
                    "installOnExit",
                    "自动更新时，彻底退出后安装",
                ),
            ] {
                let action = (key, 0);
                crate::view::check(c, x + left, y + 408., enabled, action);
                c.t(x + left + 26., y + 403., 230., text, 13, INK, true);
                c.hit(Rect(x + left + 22., y + 401., 210., 31.), action);
            }
            let (label, key) = if updater.ready() {
                ("重启并更新", "restartUpdate")
            } else {
                ("保存并检查更新", "checkUpdate")
            };
            c.button(Rect(x + 26., y + h - 56., 146., 36.), label, (key, 0), 0);
            c.button(
                Rect(x + 182., y + h - 56., 122., 36.),
                "导出诊断日志",
                ("exportLog", 0),
                0,
            );
        }
        c.t(x + 26., y + h - 84., w - 52., &self.error, 13, RED, false);
        if self.key.0 != "view" {
            c.button(
                Rect(x + w - 270., y + h - 56., 88., 36.),
                "取消",
                ("back", 0),
                0,
            )
        }
        c.button(
            Rect(x + w - 170., y + h - 56., 144., 36.),
            &self.submit,
            ("submit", 0),
            if self.key.0.starts_with("remove") {
                2
            } else {
                1
            },
        );
    }
}
