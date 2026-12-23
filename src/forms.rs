use crate::{
    model::{TestSettings, DEFAULT_TEST_MODEL},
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
        UI::{
            Controls::{Dialogs::*, GetComboBoxInfo, COMBOBOXINFO},
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::*,
        },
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
// Only the native EDIT controls we own receive this tag. During painting the app
// may already be borrowed. Read the palette from the control, not the app.
const EDIT_THEME: isize = 0x43440000;
pub(crate) unsafe fn edit_brush(wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let field = HWND(lp.0 as _);
    let mut style = GetWindowLongPtrW(field, GWLP_USERDATA);
    if style & !3 != EDIT_THEME {
        let parent = GetParent(field).ok()?;
        style = GetWindowLongPtrW(parent, GWLP_USERDATA);
    }
    if style & !3 != EDIT_THEME {
        return None;
    }
    let dark = style & 1 != 0;
    let source = style & 2 != 0;
    let color = |n| COLORREF(Canvas::palette(dark, n).swap_bytes() >> 8);
    let dc = HDC(wp.0 as _);
    let paper = color(if source { 0xf5f7fb } else { PAPER });
    SetTextColor(dc, color(if source { BLUE } else { INK }));
    SetBkColor(dc, paper);
    SetDCBrushColor(dc, paper);
    Some(LRESULT(GetStockObject(DC_BRUSH).0 as isize))
}
impl Form {
    fn input_font(height: i32, source: bool) -> HFONT {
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
                if source {
                    w!("Consolas")
                } else {
                    w!("Microsoft YaHei UI")
                },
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
        let font = Self::input_font(font_height, false);
        let mut f = Self {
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
            reply_kind: None,
            unit_confirmation: None,
        };
        let mut y = if help.is_empty() { 84. } else { 142. };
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
                290.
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
                if key == ("panelInput", 5) {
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
        f.rect.3 = if items.is_empty() { 260. } else { y + 99. };
        if key.0 == "interval" {
            f.rect.3 = 318.;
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
        self.rect.3 += 84.;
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
    fn combo_info(picker: HWND) -> Option<COMBOBOXINFO> {
        let mut info = COMBOBOXINFO {
            cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            GetComboBoxInfo(picker, &mut info).ok()?;
        }
        Some(info)
    }
    pub fn open_models(&self) {
        if let Some(picker) = self.model_picker {
            unsafe {
                let _ = SetFocus(picker);
                SendMessageW(picker, CB_SHOWDROPDOWN, WPARAM(1), LPARAM(0));
            }
        }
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
    #[cfg(test)]
    pub(crate) unsafe fn print_review(&self, dc: HDC, c: &Canvas) {
        let paint = |hwnd, left: f32, top: f32, children: bool| {
            let saved = SaveDC(dc);
            assert!(saved > 0);
            let x = ((c.left + self.rect.0 + left) * c.scale) as i32;
            let y = ((self.rect.1 + top) * c.scale) as i32;
            assert!(SetViewportOrgEx(dc, x, y, None).as_bool());
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r).unwrap();
            IntersectClipRect(dc, 0, 0, r.right, r.bottom);
            let flags = PRF_CLIENT
                | PRF_ERASEBKGND
                | if children {
                    PRF_CHILDREN | PRF_NONCLIENT
                } else {
                    0
                };
            SendMessageW(
                hwnd,
                if children { WM_PRINT } else { WM_PRINTCLIENT },
                WPARAM(dc.0 as usize),
                LPARAM(flags as isize),
            );
            assert!(RestoreDC(dc, saved).as_bool());
        };
        for e in &self.fields {
            paint(e.hwnd, e.rect.0 + 8., e.rect.1 + 5., false);
        }
        if let Some(picker) = self.model_picker {
            if let Some(info) = Self::combo_info(picker) {
                paint(
                    info.hwndItem,
                    30. + info.rcItem.left as f32 / c.scale,
                    self.rect.3 - 139. + info.rcItem.top as f32 / c.scale,
                    false,
                );
            } else {
                paint(picker, 30., self.rect.3 - 139., true);
            }
        }
    }
    pub fn layout(&mut self, c: &Canvas) {
        self.rect.1 = (c.height - self.rect.3) * 0.5;
        self.theme_controls(c);
        // A modeless authorization window can move to a monitor with a
        // different scale while its callback EDIT contains unsent input.
        let height = ((if self.reply_kind.is_some() { 16. } else { 15. }) * c.scale) as i32;
        if height != self.font_height && !self.fields.is_empty() {
            let font = Self::input_font(height, self.reply_kind.is_some());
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
                    ((c.left + x + 30.) * s) as i32,
                    ((y + h - 139.) * s) as i32,
                    (187. * s) as i32,
                    (300. * s) as i32,
                    SWP_NOZORDER | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
                // Keep the native editable combo, list and keyboard behavior. Draw
                // only its frame and dropdown affordance in the form theme.
                if let Some(info) = Self::combo_info(picker) {
                    let r = info.rcItem;
                    if r.right > r.left && r.bottom > r.top {
                        let region = CreateRectRgnIndirect(&r);
                        if !region.is_invalid() && SetWindowRgn(picker, region, true) == 0 {
                            let _ = DeleteObject(region);
                        }
                    }
                }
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
        self.fields[0].rect = Rect(74., 158., 690., 282.);
        self.font_height = 0;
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
        let body = Rect(x + 27., y + 144., 740., 309.);
        c.fill(body, 0xf5f7fb, 9.);
        c.outline(body, LINE, 9.);
        self.draw_line_numbers(c);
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
    fn draw_line_numbers(&self, c: &mut Canvas) {
        use windows::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_LINEINDEX, EM_POSFROMCHAR};
        let e = &self.fields[0];
        let y = self.rect.1 + e.rect.1 + 5.;
        let x = self.rect.0 + 30.;
        let h = e.rect.3 - 8.;
        let get = |id, index| unsafe { SendMessageW(e.hwnd, id, WPARAM(index), LPARAM(0)).0 };
        let first = get(EM_GETFIRSTVISIBLELINE, 0).max(0) as usize;
        c.clip(Rect(x, y, 48., h));
        for number in first..first + 64 {
            let idx = get(EM_LINEINDEX, number);
            if idx < 0 {
                break;
            }
            let point = get(EM_POSFROMCHAR, idx as usize);
            if point == -1 {
                break;
            }
            let offset = ((point >> 16) as i16) as f32 / c.scale;
            if offset >= h {
                break;
            }
            c.center(
                Rect(x, y + offset - 4., 46., 26.),
                &(number + 1).to_string(),
                12,
                SUB,
                false,
            );
        }
        c.pop();
    }
    pub fn theme_controls(&self, c: &Canvas) {
        let style = EDIT_THEME | c.dark as isize | ((self.reply_kind.is_some() as isize) << 1);
        for hwnd in self.fields.iter().map(|f| f.hwnd).chain(self.model_picker) {
            unsafe {
                if GetWindowLongPtrW(hwnd, GWLP_USERDATA) != style {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, style);
                    let _ = InvalidateRect(hwnd, None, true);
                    if Some(hwnd) == self.model_picker {
                        if let Some(info) = Self::combo_info(hwnd) {
                            let _ = InvalidateRect(info.hwndItem, None, true);
                        }
                    }
                }
            }
        }
    }
    pub fn draw(&self, c: &mut Canvas, _updater: &crate::update::Updater) {
        self.theme_controls(c);
        if let Some(kind) = self.reply_kind {
            self.draw_reply(c, kind);
            return;
        }
        let Rect(x, y, w, h) = self.rect;
        use crate::view::inspector::{footer, head};
        head(c, w, h, &self.title);
        let warn = matches!(
            self.key.0,
            "forceRestart" | "remove" | "removeUnit" | "proxyDelete" | "redeem"
        );
        if self.fields.is_empty() {
            c.glyph(
                if warn { "alert" } else { "info" },
                x + 26.,
                y + 93.,
                24.,
                if warn { RED } else { BLUE },
            );
            c.wrap(Rect(x + 66., y + 91., w - 94., 66.), &self.help, 14, INK);
        } else {
            c.wrap(Rect(x + 26., y + 82., w - 52., 55.), &self.help, 13, SUB);
        }
        for e in &self.fields {
            let r = e.rect;
            c.t(x + r.0, y + r.1 - 29., r.2, &e.label, 14, INK, false);
            c.outline(Rect(x + r.0, y + r.1, r.2, r.3), 0xcbd9ff, 8.);
        }
        if self.model_picker.is_some() {
            let top = y + h - 140.;
            let r = Rect(x + 26., top, 201., 34.);
            c.fill(r, PAPER, 7.);
            c.outline(r, if c.over(r) { BLUE } else { 0xcbd9ff }, 7.);
            let xx = x + 210.;
            c.line(xx - 4., top + 15., xx, top + 19., SUB, 1.4);
            c.line(xx, top + 19., xx + 4., top + 15., SUB, 1.4);
            c.hit(Rect(x + 196., top, 31., 34.), ("testModels", 0));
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
        c.t(x + 26., y + h - 97., w - 52., &self.error, 13, RED, false);
        footer(
            c,
            self.rect,
            if self.key.0 == "view" { "" } else { "取消" },
            &self.submit,
            ("submit", 0),
            warn,
        );
    }
}
