//! The Win11 XAML task list can extend past the legacy ReBar HWND.
//! Only read the type and geometry of taskbar controls, never names or values.
use super::*;
use windows::Win32::{System::Com::*, UI::Accessibility::*};

unsafe fn buttons(shell: HWND) -> Result<Vec<RECT>> {
    let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let cache = ui.CreateCacheRequest()?;
    cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
    cache.AddProperty(UIA_ControlTypePropertyId)?;
    let rows = ui.ElementFromHandle(shell)?.FindAllBuildCache(
        TreeScope_Descendants,
        &ui.CreateTrueCondition()?,
        &cache,
    )?;
    let mut result = vec![];
    for i in 0..rows.Length()? {
        let item = rows.GetElement(i)?;
        let kind = item.CachedControlType()?;
        let r = item.CachedBoundingRectangle()?;
        if [
            UIA_ButtonControlTypeId,
            UIA_ListItemControlTypeId,
            UIA_TabItemControlTypeId,
            UIA_CheckBoxControlTypeId,
            UIA_SplitButtonControlTypeId,
            UIA_EditControlTypeId,
            UIA_MenuItemControlTypeId,
            UIA_HyperlinkControlTypeId,
        ]
        .contains(&kind)
            && r.left < r.right
            && r.top < r.bottom
        {
            result.push(r);
        }
    }
    Ok(result)
}

pub(super) fn free(mut area: RECT, buttons: &[RECT]) -> Option<RECT> {
    if buttons.is_empty() {
        return None;
    }
    for button in buttons {
        if button.bottom > area.top
            && button.top < area.bottom
            && button.left < area.right
            && button.right > area.left
        {
            area.left = area.left.max(button.right);
        }
    }
    (area.left < area.right).then_some(area)
}

fn read(id: usize) -> Option<Vec<RECT>> {
    unsafe {
        use windows::Win32::UI::HiDpi::*;
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let rows = buttons(HWND(id as _)).ok();
        SetThreadDpiAwarenessContext(old);
        CoUninitialize();
        rows
    }
}

// A single worker per UI thread avoids blocking the message loop on Explorer.
// Never reuse a result after the taskbar moves, changes size or stops responding.
pub(super) fn measure(shell: HWND, area: RECT) -> Option<RECT> {
    use std::cell::RefCell;
    use std::sync::mpsc::{channel, Receiver, Sender};
    type Region = (usize, RECT);
    type Measurement = (Region, Instant, Option<Vec<RECT>>);
    struct Probe {
        tx: Sender<Region>,
        rx: Receiver<Measurement>,
        busy: bool,
        ready: Option<Measurement>,
    }
    impl Probe {
        fn new() -> Option<Self> {
            let (tx, jobs) = channel::<Region>();
            let (result, rx) = channel();
            std::thread::Builder::new()
                .name("taskbar bounds".into())
                .spawn(move || {
                    while let Ok(job) = jobs.recv() {
                        let reading = (job, Instant::now(), read(job.0));
                        if result.send(reading).is_err() {
                            break;
                        }
                    }
                })
                .ok()?;
            Some(Self {
                tx,
                rx,
                busy: false,
                ready: None,
            })
        }
    }
    thread_local! { static PROBE:RefCell<Option<Probe>>=RefCell::new(Probe::new()); }
    let id = shell.0 as usize;
    PROBE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let state = guard.as_mut()?;
        if let Ok(measured) = state.rx.try_recv() {
            state.busy = false;
            state.ready = Some(measured);
        }
        let valid = state
            .ready
            .as_ref()
            .filter(|(key, _, _)| *key == (id, area));
        let answer = valid
            .filter(|(_, t, _)| t.elapsed() < Duration::from_secs(2))
            .and_then(|(_, _, r)| free(area, r.as_ref()?));
        if !state.busy && valid.is_none_or(|(_, t, _)| t.elapsed() >= Duration::from_millis(500)) {
            state.busy = state.tx.send((id, area)).is_ok();
            // The unit-test harness has no UI timer to consume the initial probe.
            #[cfg(test)]
            if state.busy && valid.is_none() {
                state.ready = Some(state.rx.recv_timeout(Duration::from_secs(2)).ok()?);
                state.busy = false;
                return free(area, state.ready.as_ref()?.2.as_ref()?);
            }
        }
        answer
    })
}
