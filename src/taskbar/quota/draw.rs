//! DirectWrite on a transparent bitmap lets the system taskbar material
//! show through, without a color-key halo around the small glyphs.
use super::{
    monitor::{Feed, Monitor},
    Entry, Layout, CELL,
};
use crate::launch::threads::Status;
use crate::paint::{color, tone};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::{COLORREF, HWND, POINT, RECT, SIZE},
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        UI::{Shell::SHRegGetBoolUSValueW, WindowsAndMessaging::*},
    },
};

pub(super) fn light_theme() -> bool {
    unsafe {
        SHRegGetBoolUSValueW(
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            false,
            true,
        )
        .as_bool()
    }
}

pub(super) fn accents(light: bool) -> [u32; 3] {
    if light {
        [0x006e68, 0x6045be, 0xa24c0c]
    } else {
        [0x62e3d4, 0xc8baff, 0xffbb80]
    }
}

pub(super) fn mark(status: Status, light: bool) -> (&'static str, &'static str, u32) {
    let (symbol, label, day, night) = match status {
        Status::Waiting => ("◆", "待处理", 0xb66400, 0xffc264),
        Status::Failed => ("×", "已失败", 0xbd2637, 0xff8791),
        Status::Running => ("●", "进行中", 0x3057da, 0x78bfff),
        Status::Done => ("✓", "本轮完成", 0x067451, 0x5cd9a8),
        Status::Stopped => ("■", "已停止", 0x586579, 0xb7c1cf),
        Status::Unknown => ("?", "待核对", 0xb66400, 0xffc264),
    };
    (symbol, label, if light { day } else { night })
}

pub(super) fn mark_count(n: usize) -> usize {
    match n {
        0..=3 => n,
        4..=11 => 2,
        _ => 1,
    }
}

pub(super) unsafe fn present(
    hwnd: HWND,
    layout: Layout,
    page: &[Entry],
    hover: Option<usize>,
    monitor: &Monitor,
) -> Result<()> {
    let r = layout.rect;
    let size = SIZE {
        cx: r.right - r.left,
        cy: r.bottom - r.top,
    };
    let bitmap = CreateDIBSection(
        None,
        &BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as _,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        },
        DIB_RGB_COLORS,
        &mut std::ptr::null_mut(),
        None,
        0,
    )?;
    let dc = CreateCompatibleDC(None);
    let previous = SelectObject(dc, bitmap);
    let result = (|| {
        paint(dc, size, layout.dpi, page, hover, monitor, light_theme())?;
        UpdateLayeredWindow(
            hwnd,
            None,
            Some(&POINT {
                x: r.left,
                y: r.top,
            }),
            Some(&size),
            dc,
            Some(&POINT::default()),
            COLORREF(0),
            Some(&BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            }),
            ULW_ALPHA,
        )
    })();
    let _ = SelectObject(dc, previous);
    let _ = DeleteDC(dc);
    let _ = DeleteObject(bitmap);
    result
}

pub(super) unsafe fn paint(
    dc: HDC,
    size: SIZE,
    dpi: u32,
    page: &[Entry],
    hover: Option<usize>,
    monitor: &Monitor,
    light: bool,
) -> Result<()> {
    let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
    let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi as f32,
        dpiY: dpi as f32,
        ..Default::default()
    })?;
    target.BindDC(
        dc,
        &RECT {
            right: size.cx,
            bottom: size.cy,
            ..Default::default()
        },
    )?;
    let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    let font = |size, weight, align| -> Result<IDWriteTextFormat> {
        let f = write.CreateTextFormat(
            w!("Segoe UI Variable Text"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("zh-CN"),
        )?;
        f.SetTextAlignment(align)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        Ok(f)
    };
    let number = font(15., DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let label = font(11., DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let percent = font(
        12.5,
        DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_TEXT_ALIGNMENT_TRAILING,
    )?;
    let marker = font(11., DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let count = font(
        9.,
        DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_TEXT_ALIGNMENT_CENTER,
    )?;
    let accent = accents(light);
    let (ink, muted, empty) = if light {
        (0x192337, 0x617087, 0xbb3943)
    } else {
        (0xffffff, 0xd3d6dc, 0xff9287)
    };
    let brush = target.CreateSolidColorBrush(&color(ink, 1.), None)?;
    let text = |rect: D2D_RECT_F, s: &str, format: &IDWriteTextFormat, rgb| {
        brush.SetColor(&color(rgb, 1.));
        target.DrawText(
            &s.encode_utf16().collect::<Vec<_>>(),
            format,
            &rect,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    };
    target.BeginDraw();
    // A zero-alpha background would pass clicks between letters to Explorer.
    target.Clear(Some(&color(ink, 1. / 255.)));
    target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    let mid = size.cy as f32 * 48. / dpi as f32;
    let width = size.cx as f32 * 96. / dpi as f32 / page.len() as f32;
    for (index, entry) in page.iter().enumerate() {
        let x = index as f32 * width;
        let rect = |left, top, right, bottom| D2D_RECT_F {
            left: x + left,
            top: mid + top,
            right: x + right,
            bottom: mid + bottom,
        };
        if hover == Some(index) {
            brush.SetColor(&color(if light { 0xffffff } else { 0x343f52 }, 0.91));
            target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(1., -20., width - 1., 20.),
                    radiusX: 8.,
                    radiusY: 8.,
                },
                &brush,
            );
        }
        if index != 0 {
            brush.SetColor(&color(ink, 0.18));
            target.FillRectangle(&rect(0., -12., 1., 12.), &brush);
        }
        let slot = monitor.slots.get(&entry.number);
        text(
            if slot.is_some() {
                rect(7., -17., 33., 2.)
            } else {
                rect(7., -12., 33., 12.)
            },
            &format!("{:02}", entry.number),
            &number,
            accent[tone(entry.number)],
        );
        if let Some(slot) = slot {
            let rows = slot.feed.rows();
            if rows.is_empty() {
                let symbol = match slot.feed {
                    Feed::Ready(_) => "○",
                    Feed::Checking => "…",
                    Feed::Cli => "—",
                    _ => "?",
                };
                text(rect(7., 1., 33., 15.), symbol, &marker, muted);
            } else {
                let n = mark_count(rows.len());
                let overflow = rows.len() - n;
                let mut left = if overflow == 0 {
                    20. - n as f32 * 4.
                } else {
                    5.
                };
                for row in rows.iter().take(n) {
                    let (symbol, _, rgb) = mark(row.status, light);
                    text(rect(left - 1., 1., left + 9., 15.), symbol, &marker, rgb);
                    left += 8.;
                }
                if overflow > 0 {
                    let extra = if overflow > 99 {
                        "99+".to_owned()
                    } else {
                        format!("+{overflow}")
                    };
                    text(rect(left - 1., 1., 36., 15.), &extra, &count, muted);
                }
            }
        }
        for (row, title) in ["5h", "周"].iter().enumerate() {
            let y = row as f32 * 16. - 8.;
            text(rect(37., y - 8., 55., y + 8.), title, &label, muted);
            let remaining = entry.remaining[row];
            let value = remaining.map_or_else(|| "—".to_owned(), |p| format!("{p}%"));
            let fg = match remaining {
                Some(..=0) => empty,
                Some(..=10) => {
                    if light {
                        0xb45609
                    } else {
                        0xffbc81
                    }
                }
                Some(_) => ink,
                None => muted,
            };
            text(
                rect(54., y - 8., CELL as f32 - 9., y + 8.),
                &value,
                &percent,
                fg,
            );
        }
    }
    target.EndDraw(None, None)
}
