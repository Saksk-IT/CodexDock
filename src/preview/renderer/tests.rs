use super::*;
use crate::{
    app::{App, Popup},
    model::TestSettings,
    store::Store,
    tests::{account, Sandbox},
};
use std::{
    io::Cursor,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    System::Com::*,
    UI::{Shell::SHCreateMemStream, WindowsAndMessaging::*},
};

fn pump() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    thread::sleep(Duration::from_millis(12));
}

// Check pixels rendered by the actual engine, not just whether navigation started.
fn expect_color(app: &App, color: [u8; 3]) -> Result<()> {
    expect_view_color(&app.previews.renderer.as_ref().unwrap().0, color)
}

fn expect_view_color(view: &State, color: [u8; 3]) -> Result<()> {
    with_frame(view, |info, pixels| {
        let pos =
            (info.width * (info.height / 2) + info.width / 2) as usize * info.color_type.samples();
        pixels[pos..pos + 3] == color
    })
}

// The Direct2D test surface does not contain WebView2 child surfaces.
// Read the two actual frames at the controller's pixel bounds, never the screen.
impl Renderer {
    pub(crate) fn print_review(&self, dest: &mut [u8], width: usize) -> Result<()> {
        let view = &self.0;
        with_frame(view, |info, pixels| {
            let Some(r) = view.bounds.get() else {
                return false;
            };
            let n = info.color_type.samples();
            if !self.presented()
                || r.left < 0
                || r.top < 0
                || n < 3
                || r.right as usize > width
                || r.bottom as usize * width * 4 > dest.len()
                || r.right - r.left != info.width as i32
                || r.bottom - r.top != info.height as i32
            {
                return false;
            }
            // Wait for the isolated example document to replace the blank startup frame.
            if pixels
                .chunks_exact(n)
                .filter(|p| p[0].abs_diff(p[2]) > 24)
                .take(500)
                .count()
                < 500
            {
                return false;
            }
            for (y, row) in pixels.chunks_exact(info.width as usize * n).enumerate() {
                let off = ((r.top as usize + y) * width + r.left as usize) * 4;
                for (p, d) in row.chunks_exact(n).zip(dest[off..].as_chunks_mut::<4>().0) {
                    d.copy_from_slice(&[p[2], p[1], p[0], 255]);
                }
            }
            true
        })
    }
}
fn with_frame(view: &State, mut accept: impl FnMut(&png::OutputInfo, &[u8]) -> bool) -> Result<()> {
    let start = Instant::now();
    loop {
        pump();
        assert!(
            start.elapsed().as_secs() < 18,
            "WebView2 did not present the expected frame within 18 seconds"
        );
        assert!(!view.failed.get(), "WebView2 failed to initialize");
        let Some(controller) = view.controller.get() else {
            continue;
        };
        unsafe {
            let stream = SHCreateMemStream(None).unwrap();
            let done = Rc::new(Cell::new(None));
            let finished = done.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
                finished.set(Some(result.is_ok()));
                Ok(())
            }));
            if controller
                .CoreWebView2()?
                .CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                    &stream,
                    &handler,
                )
                .is_err()
            {
                continue;
            }
            while done.get().is_none() && start.elapsed().as_secs() < 18 {
                pump();
            }
            if done.get() != Some(true) {
                continue;
            }
            let mut size = 0;
            stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut data = vec![0u8; size as usize];
            stream
                .Read(data.as_mut_ptr().cast(), size as u32, None)
                .ok()?;
            let mut reader = png::Decoder::new(Cursor::new(&data)).read_info()?;
            let mut pixels = vec![0u8; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut pixels)?;
            if accept(&info, &pixels[..info.buffer_size()]) {
                return Ok(());
            }
        }
    }
}

#[test]
#[ignore = "requires an installed WebView2 runtime"]
fn pelican_preview_renders_isolated_html_and_replays_svg() -> Result<()> {
    let tmp = Sandbox::new();
    let mut db = Store::open(&tmp.0)?;
    let mut data = db.read()?;
    data.accounts = (0..3).map(account).collect();
    data.refresh = 0;
    data.updates.automatic = false;
    db.save(&data)?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let html = format!(
        r#"请保存为 pelican.html
```html
<!doctype html><html><body style="background:red">鹈鹕
<script>
  document.body.style.background = 'blue';
  fetch('http://{}/').catch(() => {{}});
  let isolated = false;
  try {{ void parent.document; }} catch {{ isolated = true; }}
  if (isolated && !window.RTCPeerConnection) {{
    setTimeout(() => document.body.style.background = 'rgb(23, 156, 101)', 70);
  }}
</script></body></html>
```"#,
        listener.local_addr()?
    );
    let svg = "<svg width='100%' height='100%'><rect width='100%' height='100%' fill='rgb(20,85,215)'/></svg>";
    let mut batch = db.start_test(
        &data,
        &[0, 1, 2],
        "鹈鹕测试",
        "test".into(),
        &TestSettings::new("test", "low")?,
    )?;
    for (row, result) in
        batch
            .rows
            .iter_mut()
            .zip([Err("未完成".into()), Ok(html.clone()), Ok(svg.into())])
    {
        row.outcome = Some(result);
        db.record_test(batch.id, row)?;
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let hwnd = crate::create_window()?;
        let mut app = App::open(hwnd, Canvas::create(hwnd, 1120, 768)?, tmp.0.clone())?;
        app.test_batches.push(batch);
        app.tick();
        assert!(matches!(app.popup, Some(Popup::TestResults(0))));
        assert_eq!(app.previews.comparison, Some(0));
        app.draw()?;
        assert_eq!(app.previews.pair[0].0, 2);
        expect_view_color(&app.previews.pair[0].1 .0, [23, 156, 101])?;
        app.click_visible(("resultList", 0));
        app.draw()?;
        app.click_visible(("previewResult", 2));
        assert_eq!(app.previews.current(), Some(2));
        app.draw()?;
        expect_color(&app, [23, 156, 101])?;
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        app.act(("readResult", 2));
        app.draw()?;
        assert_eq!(
            app.form.as_ref().unwrap().values()?[0].replace("\r\n", "\n"),
            html
        );
        app.dismiss();
        app.act(("previewResult", 3));
        app.act(("previewResult", 2));
        app.act(("previewResult", 3));
        app.draw()?;
        expect_color(&app, [20, 85, 215])?;
        assert_eq!(app.previews.current(), Some(3));
        app.act(("flagResult", 3));
        assert!(app.data.accounts[2].low_quality() && !app.data.accounts[1].low_quality());
        app.act(("resultList", 0));
        app.draw()?;
        assert!(app.previews.renderer.is_none());
        assert!(app
            .canvas
            .hits
            .iter()
            .any(|(_, k)| *k == ("previewResult", 2)));
        app.dismiss();
        app.act(("nav", 4));
        app.act(("history", 0));
        app.act(("reopenTest", 0));
        app.draw()?;
        assert_eq!(app.previews.comparison, Some(0));
        assert_eq!(app.previews.pair.len(), 1);
        expect_view_color(&app.previews.pair[0].1 .0, [23, 156, 101])?;
        app.dismiss();
        assert!(app.previews.renderer.is_none() && app.idle());
        app.dismiss();
        app.act(("reply", 2));
        app.draw()?;
        assert_eq!(app.test_batches[0].rows.len(), 1);
        assert_eq!(app.test_batches[0].rows[0].account_id, data.accounts[2].id);
        expect_color(&app, [20, 85, 215])?;
        app.dismiss();
        app.act(("reply", 0));
        assert!(app.previews.renderer.is_none());
        app.dismiss();
        // A custom drawing batch may return complete documents too. Both
        // panes must use their own private controllers and original row IDs.
        let mut pair = db.start_test(
            &data,
            &[0, 1],
            "自定义测智",
            "本机绘图样本".into(),
            &TestSettings::new("test", "low")?,
        )?;
        for (row, msg) in pair.rows.iter_mut().zip([html, svg.to_string()]) {
            row.outcome = Some(Ok(msg));
            db.record_test(pair.id, row)?;
        }
        app.go(crate::app::workbench::TASKS);
        app.act(("batchRecord", 0));
        app.draw()?;
        assert_eq!(app.previews.pair.len(), 2);
        assert_eq!(app.previews.pair[0].0, 1);
        assert_eq!(app.previews.pair[1].0, 2);
        let left = &app.previews.pair[0].1 .0;
        let right = &app.previews.pair[1].1 .0;
        expect_view_color(left, [23, 156, 101])?;
        expect_view_color(right, [20, 85, 215])?;
        assert!(left.bounds.get().unwrap().right < right.bounds.get().unwrap().left);
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        app.act(("readResult", 2));
        app.draw()?;
        assert!(app
            .previews
            .pair
            .iter()
            .all(|(_, r)| r.0.bounds.get().is_none()));
        app.dismiss();
        app.dismiss();
        assert!(app.previews.pair.is_empty());
        drop(app);
        DestroyWindow(hwnd)?;
        CoUninitialize();
    }
    Ok(())
}
