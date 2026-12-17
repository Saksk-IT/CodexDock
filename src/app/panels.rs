//! Modeless top-level windows on the main UI thread. No owner, nested event
//! loop or main-window input filter. App owns each HWND and its controls.
use super::*;
use crate::{forms::AUTH_SIZE, frame, size, APP};
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::WM_MOUSELEAVE, HiDpi::*, WindowsAndMessaging::*},
    },
};

pub(super) struct Authorization {
    // Destroy the EDIT before its parent window.
    pub form: Form,
    pub panel: Panel,
}
pub(super) struct Panel {
    pub hwnd: HWND,
    pub canvas: Canvas,
    design: (f32, f32),
}

impl Drop for Panel {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Panel {
    fn create(main: HWND, title: &str, design: (f32, f32)) -> Result<Self> {
        unsafe {
            let module = GetModuleHandleW(None)?;
            let class = w!("CodexDock.TaskWindow");
            RegisterClassW(&WNDCLASSW {
                hInstance: module.into(),
                lpfnWndProc: Some(wndproc),
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: HICON(GetClassLongPtrW(main, GCLP_HICON) as _),
                ..Default::default()
            });
            let dpi = GetDpiForWindow(main).max(96);
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
            .ok()?;
            let r = monitor.rcWork;
            let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
            let mut border = RECT::default();
            AdjustWindowRectExForDpi(&mut border, style, false, WINDOW_EX_STYLE::default(), dpi)?;
            let dx = border.right - border.left;
            let dy = border.bottom - border.top;
            let scale = (dpi as f32 / 96.)
                .min((r.right - r.left - dx) as f32 / design.0)
                .min((r.bottom - r.top - dy) as f32 / design.1);
            let width = (design.0 * scale).round() as i32 + dx;
            let height = (design.1 * scale).round() as i32 + dy;
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                &HSTRING::from(format!("{title}  ·  CodexDock")),
                style,
                r.left + (r.right - r.left - width) / 2,
                r.top + (r.bottom - r.top - height) / 2,
                width,
                height,
                None,
                None,
                module,
                None,
            )?;
            let canvas = match Self::canvas(hwnd, design) {
                Ok(canvas) => canvas,
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(e.into());
                }
            };
            Ok(Self {
                hwnd,
                canvas,
                design,
            })
        }
    }
    fn canvas(hwnd: HWND, (width, height): (f32, f32)) -> windows::core::Result<Canvas> {
        let (w, h) = size(hwnd)?;
        let mut canvas = Canvas::create(hwnd, w, h)?;
        canvas.resize_for(w, h, width, height)?;
        Ok(canvas)
    }
    fn show(&self) {
        #[cfg(not(test))]
        unsafe {
            crate::show_window(self.hwnd)
        }
    }
    pub fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }
    fn resize(&mut self) {
        if let Ok((w, h)) = size(self.hwnd) {
            self.canvas
                .dpi(unsafe { GetDpiForWindow(self.hwnd) } as f32 / 96.);
            let _ = self.canvas.resize_for(w, h, self.design.0, self.design.1);
        }
    }
    fn paint(&mut self, draw: impl Fn(&mut Canvas)) {
        for attempt in 0..2 {
            let c = &mut self.canvas;
            c.start();
            c.fill(
                Rect(-c.left, 0., self.design.0 + 2. * c.left, c.height),
                PAPER,
                0.,
            );
            draw(c);
            if c.finish().is_ok() || attempt == 1 {
                break;
            }
            let Ok(canvas) = Self::canvas(self.hwnd, self.design) else {
                break;
            };
            self.canvas = canvas;
        }
    }
}

impl App {
    pub fn auth_hwnd(&self) -> Option<HWND> {
        self.authorization.as_ref().map(|a| a.panel.hwnd)
    }
    pub(super) fn login_index(&self) -> Result<usize> {
        let login = self.login.as_ref().context("本次授权已结束")?;
        self.data
            .accounts
            .iter()
            .position(|a| a.id == login.id)
            .context("此账号已移除")
    }
    pub(super) fn start_login(&mut self, k: usize, auto_open: bool) -> Result<()> {
        let account = self.data.accounts.get(k).context("此账号已移除")?;
        ensure!(
            !self.reserved(&account.id),
            "该账号正在用于实例操作，请稍后再授权"
        );
        ensure!(
            self.data
                .owner(k)
                .is_none_or(|i| self.data.units[i].profile.last_pid.is_none()),
            "请先停止使用这个账号的实例，再重新授权"
        );
        let active = self.login.as_mut().filter(|l| l.failure.is_empty());
        if let Some(login) = &active {
            ensure!(login.id == account.id, "请先完成或取消当前账号的授权");
            if let Some(auth) = &self.authorization {
                auth.panel.show();
                return Ok(());
            }
        }
        let panel = Panel::create(self.hwnd, "账号授权", AUTH_SIZE)?;
        let form = Form::new(
            panel.hwnd,
            &panel.canvas,
            ("authorize", 0),
            "账号授权",
            "",
            "提交回调",
            &[("回调链接", String::new())],
        )?;
        let fresh = active.is_none();
        if let Some(login) = active {
            login.show(account)?;
        } else {
            let mut login = Login::new(account, auto_open, &self.root);
            login.show(account)?;
            self.login = Some(login);
        }
        self.authorization = Some(Authorization { form, panel });
        if fresh {
            self.enqueue(k, Job::Login);
        }
        if let Some(auth) = &self.authorization {
            auth.panel.show();
        }
        Ok(())
    }
    pub(super) fn show_progress(&mut self, i: usize) -> Result<()> {
        let unit = self.data.units.get(i).context("找不到实例")?;
        let id = &unit.profile.id;
        let op = self.operations.get(id).context("此操作已结束")?;
        if !self.progress.contains_key(id) {
            let title = format!("{}  ·  实例 {:02}", op.title, unit.number);
            let panel = Panel::create(self.hwnd, &title, crate::view::progress_size(op))?;
            self.progress.insert(id.clone(), panel);
        }
        self.progress[id].show();
        Ok(())
    }
    fn auth_action(&mut self, key: &str) -> Result<()> {
        match key {
            "back" => {
                self.authorization = None;
                if let Some(mut login) = self.login.take().filter(|l| l.failure.is_empty()) {
                    self.tasks.cancel_login();
                    login.cancel();
                    self.toast("已取消授权");
                }
            }
            "retryAuth" => self.start_login(self.login_index()?, false)?,
            "hideAuth" => {
                if let Some(login) = &mut self.login {
                    login.hide();
                }
                self.authorization = None;
            }
            _ => {
                let auth = self.authorization.as_mut().context("授权窗口已关闭")?;
                self.login.as_mut().context("授权已结束")?.action(
                    key,
                    auth.panel.hwnd,
                    &mut auth.form,
                )?;
            }
        }
        Ok(())
    }
    pub(super) fn panel_action(&mut self, hwnd: HWND, key: &str) {
        if self.auth_hwnd() == Some(hwnd) {
            if let Err(e) = self.auth_action(key) {
                if let Some(auth) = &mut self.authorization {
                    auth.form.error = e.to_string();
                }
            }
            if let Some(auth) = &self.authorization {
                auth.panel.invalidate();
            }
        } else if key == "back" {
            if let Some(id) = self
                .progress
                .iter()
                .find(|(_, p)| p.hwnd == hwnd)
                .map(|(id, _)| id.clone())
            {
                self.progress.remove(&id);
                if self
                    .operations
                    .get(&id)
                    .is_some_and(|op| op.failure().is_some())
                {
                    self.operations.remove(&id);
                }
            }
        }
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }
    fn panel_mut(&mut self, hwnd: HWND) -> Option<&mut Panel> {
        if let Some(auth) = self.authorization.as_mut().filter(|a| a.panel.hwnd == hwnd) {
            Some(&mut auth.panel)
        } else {
            self.progress.values_mut().find(|p| p.hwnd == hwnd)
        }
    }
    pub(super) fn paint_panel(&mut self, hwnd: HWND) {
        if let Some(auth) = self.authorization.as_mut().filter(|a| a.panel.hwnd == hwnd) {
            if let Some(login) = &self.login {
                auth.panel.paint(|c| login.draw(&auth.form, c));
            }
        } else if let Some((id, panel)) = self.progress.iter_mut().find(|(_, p)| p.hwnd == hwnd) {
            if let (Some(op), Some(unit)) = (
                self.operations.get(id),
                self.data.units.iter().find(|u| u.profile.id == *id),
            ) {
                panel.paint(|c| crate::view::progress(c, &self.data, unit, op));
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DPICHANGED {
        let r = &*(lp.0 as *const RECT);
        let _ = SetWindowPos(
            hwnd,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        return LRESULT(0);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if msg == WM_PAINT {
        let mut paint = PAINTSTRUCT::default();
        let _ = BeginPaint(hwnd, &mut paint);
        APP.with(|cell| {
            if let Ok(mut app) = cell.try_borrow_mut() {
                if let Some(app) = app.as_mut() {
                    app.paint_panel(hwnd);
                }
            }
        });
        let _ = EndPaint(hwnd, &paint);
        return LRESULT(0);
    }
    // Destruction and activation can synchronously re-enter this procedure.
    // Never let DefWindowProc destroy a window still held by the App.
    let handled = APP.with(|cell| {
        let Ok(mut ctx) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(app) = ctx.as_mut() else {
            return false;
        };
        let Some(panel) = app.panel_mut(hwnd) else {
            return false;
        };
        match msg {
            WM_CLOSE => app.panel_action(hwnd, "back"),
            WM_KEYDOWN if wp.0 == 27 => app.panel_action(hwnd, "back"),
            WM_SIZE if !IsIconic(hwnd).as_bool() => {
                panel.resize();
                panel.invalidate();
                if let Some(a) = app.authorization.as_mut().filter(|a| a.panel.hwnd == hwnd) {
                    a.form.layout(&a.panel.canvas);
                }
            }
            WM_MOUSELEAVE | WM_CANCELMODE | WM_CAPTURECHANGED => {
                panel.canvas.mouse = (-1., -1.);
                panel.canvas.pressed = None;
                panel.invalidate();
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                let c = &mut panel.canvas;
                let x = lp.0 as i16 as f32 / c.scale - c.left;
                let y = (lp.0 >> 16) as i16 as f32 / c.scale;
                let prev = c.which(c.mouse.0, c.mouse.1);
                c.mouse = (x, y);
                let hit = c.which(x, y);
                if msg == WM_LBUTTONDOWN {
                    c.pressed = hit;
                } else if msg == WM_LBUTTONUP {
                    if let Some((key, _)) = c.pressed.take().filter(|p| Some(*p) == hit) {
                        app.panel_action(hwnd, key);
                    }
                } else {
                    frame::track(hwnd, false);
                    if hit.is_some() {
                        if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                            SetCursor(cursor);
                        }
                    }
                    if hit != prev {
                        panel.invalidate();
                    }
                }
            }
            _ => return false,
        }
        true
    });
    if handled || msg == WM_CLOSE {
        LRESULT(0)
    } else {
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
