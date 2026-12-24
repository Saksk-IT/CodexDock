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

pub(crate) struct Authorization {
    pub(super) login: Login,
    pub(super) window: Option<AuthWindow>,
}

impl Authorization {
    pub fn number(&self) -> usize {
        self.login.number
    }
    pub fn label(&self) -> Option<String> {
        self.login.label()
    }
}

pub(super) struct AuthWindow {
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
    fn create(main: HWND, title: &str, design: (f32, f32), cascade: usize) -> Result<Self> {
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
            let offset = (cascade % 5) as i32 * (26. * scale) as i32;
            let position = |space: i32| (space / 2 + offset).min(space).max(0);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                &HSTRING::from(format!("{title}  ·  CodexDock")),
                style,
                r.left + position(r.right - r.left - width),
                r.top + position(r.bottom - r.top - height),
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
    pub fn auth_id(&self, hwnd: HWND) -> Option<&str> {
        self.authorizations
            .iter()
            .find_map(|(id, a)| (a.window.as_ref()?.panel.hwnd == hwnd).then_some(id.as_str()))
    }
    fn auth_window_mut(&mut self, hwnd: HWND) -> Option<&mut AuthWindow> {
        self.authorizations
            .values_mut()
            .filter_map(|a| a.window.as_mut())
            .find(|w| w.panel.hwnd == hwnd)
    }
    pub(super) fn login_index(&self, id: &str) -> Result<usize> {
        self.data
            .accounts
            .iter()
            .position(|a| a.id == id)
            .context("此账号已移除")
    }
    pub(super) fn login_ready(&self, k: usize) -> Result<()> {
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
        Ok(())
    }
    fn free_number(&self) -> usize {
        (1..)
            .find(|n| self.authorizations.values().all(|a| a.login.number != *n))
            .unwrap()
    }
    pub(super) fn start_hidden_login(&mut self, k: usize) -> Result<()> {
        self.login_ready(k)?;
        let number = self.free_number();
        let account = &self.data.accounts[k];
        let mut login = Login::new(account, true, &self.root, number, self.callbacks.clone());
        login.automate_hidden(account)?;
        let auth = Authorization {
            login,
            window: None,
        };
        self.authorizations.insert(account.id.clone(), auth);
        self.enqueue(k, Job::Login);
        Ok(())
    }
    pub(super) fn start_login(&mut self, k: usize, auto_open: bool) -> Result<()> {
        self.login_ready(k)?;
        let id = self.data.accounts[k].id.clone();
        // Opening an account takes it out of the background queue. An attempt
        // in progress continues in a visible window.
        self.release_renewal(&id);
        let account = &self.data.accounts[k];
        let active = self
            .authorizations
            .get(&id)
            .filter(|a| a.login.failure.is_empty());
        if let Some(window) = active.and_then(|a| a.window.as_ref()) {
            window.panel.show();
            return Ok(());
        }
        // Pair the two titles without exposing account details in the taskbar.
        let number = self
            .authorizations
            .get(&id)
            .map(|a| a.login.number)
            .unwrap_or_else(|| self.free_number());
        let title = format!("账号授权 {number:02}");
        let panel = Panel::create(self.hwnd, &title, AUTH_SIZE, number - 1)?;
        let form = Form::new(
            panel.hwnd,
            &panel.canvas,
            ("authorize", 0),
            "账号授权",
            "",
            "提交回调",
            &[("回调链接", String::new())],
        )?;
        let window = Some(AuthWindow { form, panel });
        if active.is_some() {
            let auth = self.authorizations.get_mut(&id).unwrap();
            auth.login.show(account)?;
            auth.login.reveal();
            auth.window = window;
        } else {
            let mut login = Login::new(
                account,
                auto_open,
                &self.root,
                number,
                self.callbacks.clone(),
            );
            login.show(account)?;
            self.authorizations
                .insert(id.clone(), Authorization { login, window });
            self.enqueue(k, Job::Login);
        }
        if let Some(window) = self.authorizations.get(&id).and_then(|a| a.window.as_ref()) {
            window.panel.show();
        }
        Ok(())
    }
    pub(super) fn show_progress(&mut self, i: usize) -> Result<()> {
        let unit = self.data.units.get(i).context("找不到实例")?;
        let id = &unit.profile.id;
        let op = self.operations.get(id).context("此操作已结束")?;
        if op.live.is_some() && op.failure().is_none() {
            return self.show_batch(i, false);
        }
        if !self.progress.contains_key(id) {
            let title = format!("{}  ·  实例 {:02}", op.title, unit.number);
            let panel = Panel::create(self.hwnd, &title, crate::view::progress_size(op), 0)?;
            self.progress.insert(id.clone(), panel);
        }
        self.progress[id].show();
        Ok(())
    }
    pub(super) fn start_auto_login(&mut self, k: usize) -> Result<()> {
        self.start_login(k, false)?;
        self.automate_login(k)
    }
    fn automate_login(&mut self, k: usize) -> Result<()> {
        let account = &self.data.accounts[k];
        let auth = self.authorizations.get_mut(&account.id);
        auth.context("授权已结束")?.login.automate(account)
    }
    fn auth_action(&mut self, id: &str, key: &str) -> Result<()> {
        match key {
            "back" => {
                if let Some(mut a) = self
                    .authorizations
                    .remove(id)
                    .filter(|a| a.login.failure.is_empty())
                {
                    self.tasks.cancel_login(id);
                    a.login.cancel();
                    self.toast(format!("已取消授权 {:02}", a.login.number));
                }
            }
            "retryAuth" => self.start_login(self.login_index(id)?, false)?,
            "autoAuth" => {
                let window = self
                    .authorizations
                    .get_mut(id)
                    .and_then(|a| a.window.as_mut());
                window.context("授权窗口已关闭")?.form.error.clear();
                self.automate_login(self.login_index(id)?)?;
            }
            "hideAuth" => {
                if let Some(a) = self.authorizations.get_mut(id) {
                    a.login.hide();
                    a.window = None;
                }
            }
            _ => {
                let a = self.authorizations.get_mut(id).context("授权已结束")?;
                let window = a.window.as_mut().context("授权窗口已关闭")?;
                a.login.action(key, window.panel.hwnd, &mut window.form)?;
            }
        }
        Ok(())
    }
    pub(super) fn panel_action(&mut self, hwnd: HWND, key: &str) {
        if let Some(id) = self.auth_id(hwnd).map(str::to_owned) {
            let result = self.auth_action(&id, key);
            if let Some(window) = self.auth_window_mut(hwnd) {
                if let Err(e) = result {
                    window.form.error = e.to_string();
                }
                window.panel.invalidate();
            }
        } else if key == "exportLog" {
            crate::forms::export_log(hwnd, &self.root);
        } else if key == "cancelResume" {
            if let Some((id, _)) = self.progress.iter().find(|(_, p)| p.hwnd == hwnd) {
                if let Some(op) = self.operations.get_mut(id) {
                    op.cancel_resume();
                }
            }
        } else if matches!(key, "retry" | "forceRetry") {
            let Some((id, _)) = self.progress.iter().find(|(_, p)| p.hwnd == hwnd) else {
                return;
            };
            let Some(i) = self.data.units.iter().position(|u| &u.profile.id == id) else {
                return;
            };
            let force = key == "forceRetry";
            let Some(op) = self.operations.get(id) else {
                return;
            };
            if force || op.release {
                let verb = if op.release {
                    "关闭并解绑"
                } else {
                    op.force_action().unwrap_or("关闭")
                };
                let msg = format!("确定对实例 {:02} 执行「{verb}」吗？\n\n将先尝试正常退出。如需强制关闭，未保存的内容可能丢失。", self.data.units[i].number);
                if unsafe {
                    MessageBoxW(
                        hwnd,
                        &HSTRING::from(msg),
                        w!("请先保存工作"),
                        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                    )
                } != IDYES
                {
                    return;
                }
            }
            if let Err(e) = self.retry_operation(i, force) {
                unsafe {
                    MessageBoxW(
                        self.progress
                            .values()
                            .find(|p| p.hwnd == hwnd)
                            .map_or(self.hwnd, |_| hwnd),
                        &HSTRING::from(format!("重试失败，{e}")),
                        w!("CodexDock"),
                        MB_ICONERROR,
                    );
                }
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
        self.authorizations
            .values_mut()
            .filter_map(|a| a.window.as_mut())
            .map(|w| &mut w.panel)
            .find(|p| p.hwnd == hwnd)
            .or_else(|| self.progress.values_mut().find(|p| p.hwnd == hwnd))
    }
    pub(super) fn paint_panel(&mut self, hwnd: HWND) {
        if let Some((login, window)) = self.authorizations.values_mut().find_map(|a| {
            let window = a.window.as_mut()?;
            (window.panel.hwnd == hwnd).then_some((&a.login, window))
        }) {
            window.panel.paint(|c| login.draw(&window.form, c));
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
    if matches!(msg, WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC) {
        if let Some(result) = crate::forms::edit_brush(wp, lp) {
            return result;
        }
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
                if let Some(a) = app.auth_window_mut(hwnd) {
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
