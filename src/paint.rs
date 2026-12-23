#[path = "art.rs"]
mod art;
use std::{cell::RefCell, collections::HashMap};
use windows::{
    core::{w, Interface, Result},
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
        },
    },
};

// Preserve fixed contrast on solid accent buttons and illustrated headers.
pub const FIXED: u32 = 0x01000000;
pub const BG: u32 = 0xfbfcfe;
pub const PAPER: u32 = 0xffffff;
pub const INK: u32 = 0x192337;
pub const SUB: u32 = 0x617087;
pub const LINE: u32 = 0xe1e6ee;
pub const BLUE: u32 = 0x2d56d9;
pub const LIGHT: u32 = 0xe8effe;
pub const GREEN: u32 = 0x087c61;
pub const RED: u32 = 0xbb3943;
pub const TONES: [u32; 3] = [0x087f7a, 0x6950bf, 0xa36032];
pub const PALES: [u32; 3] = [0xe3f5f3, 0xf0ecfd, 0xfff2df];
pub const WIDTH: f32 = 1120.;
pub fn tone(n: i32) -> usize {
    (n as usize - 1) % 3
}
pub type Action = (&'static str, usize);
#[derive(Clone, Copy, Debug)]
pub struct Rect(pub f32, pub f32, pub f32, pub f32);
impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.0 && x < self.0 + self.2 && y >= self.1 && y < self.1 + self.3
    }
    fn d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.0,
            top: self.1,
            right: self.0 + self.2,
            bottom: self.1 + self.3,
        }
    }
}
pub(crate) fn color(v: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((v >> 16) & 255) as f32 / 255.,
        g: ((v >> 8) & 255) as f32 / 255.,
        b: (v & 255) as f32 / 255.,
        a: alpha,
    }
}
fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}
pub struct Canvas {
    factory: ID2D1Factory,
    art: art::Artwork,
    dpi_scale: f32,
    pub dark: bool,
    pub pressed: Option<Action>,
    pub menu_focus: Option<Action>,
    pub menu_actions: Vec<Action>,
    render: ID2D1RenderTarget,
    write: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    fonts: RefCell<HashMap<(u32, bool, bool), IDWriteTextFormat>>,
    pub hits: Vec<(Rect, Action)>,
    pub mouse: (f32, f32),
    pub height: f32,
    pub scale: f32,
    pub left: f32,
}
impl Canvas {
    pub fn create(hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: w,
                    height: h,
                },
                ..Default::default()
            };
            let render: ID2D1RenderTarget = factory
                .CreateHwndRenderTarget(&Default::default(), &target)?
                .cast()?;
            let brush = render.CreateSolidColorBrush(&color(INK, 1.), None)?;
            let mut c = Self {
                art: art::Artwork::new(&factory, &render)?,
                dpi_scale: (windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as f32 / 96.).max(1.),
                pressed: None,
                menu_focus: None,
                menu_actions: vec![],
                dark: false,
                factory,
                write,
                render,
                brush,
                fonts: RefCell::new(HashMap::new()),
                hits: vec![],
                mouse: (-1., -1.),
                scale: 1.,
                height: 0.,
                left: 0.,
            };
            c.resize(w, h)?;
            Ok(c)
        }
    }
    pub fn dpi(&mut self, scale: f32) {
        self.dpi_scale = scale.max(1.);
    }
    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        self.resize_for(w, h, 1280., 680.)
    }
    pub fn resize_for(&mut self, w: u32, h: u32, width: f32, height: f32) -> Result<()> {
        if w == 0 || h == 0 {
            return Ok(());
        }
        unsafe {
            self.render
                .cast::<ID2D1HwndRenderTarget>()?
                .Resize(&D2D_SIZE_U {
                    width: w,
                    height: h,
                })?;
        }
        self.transform(w, h, width, height);
        Ok(())
    }
    fn transform(&mut self, w: u32, h: u32, width: f32, height: f32) {
        self.scale = (w as f32 / width)
            .min(h as f32 / height)
            .min(self.dpi_scale);
        self.height = h as f32 / self.scale;
        self.left =
            ((w as f32 / self.scale - if width == 1280. { WIDTH } else { width }) * 0.5).max(0.);
        unsafe {
            self.render
                .SetTransform(&windows::Foundation::Numerics::Matrix3x2 {
                    M11: 1.,
                    M12: 0.,
                    M21: 0.,
                    M22: 1.,
                    M31: self.left,
                    M32: 0.,
                });
        }
        unsafe {
            self.render.SetDpi(96. * self.scale, 96. * self.scale);
        }
    }
    pub fn system_dark() -> bool {
        unsafe {
            !windows::Win32::UI::Shell::SHRegGetBoolUSValueW(
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
                false,
                true,
            )
            .as_bool()
        }
    }
    fn themed(&self, c: u32) -> u32 {
        Self::palette(self.dark, c)
    }
    pub(crate) fn palette(dark: bool, c: u32) -> u32 {
        if !dark {
            return c;
        }
        match c {
            BG => 0x111823,
            0xf3f6fa => 0x141c29,
            PAPER => 0x1d2736,
            LINE => 0x303b4c,
            0xd9dfe9 | 0xdae1ec => 0x3b465b,
            0xe3e9f2 | 0xe9edf4 => 0x364358,
            0xc3cede => 0x56657c,
            0x35435d | 0x35425a => 0xd9e2f1,
            INK => 0xeff3fb,
            SUB => 0xa9b6cb,
            BLUE | 0x2853d8 => 0x88a9ff,
            0x2e54d5 => 0x355fe5,
            LIGHT | 0xd4e1ff | 0xdce8ff => 0x273d6b,
            0xccdaff | 0xcbd9ff => 0x405c8c,
            0xf5f8ff | 0xf2f6ff | 0xeef2f8 => 0x212f4b,
            0xf5f7fb | 0xf6f8fb => 0x1a2230,
            GREEN => 0x6acfad,
            0x087f7a | 0x087f78 => 0x6ad0c9,
            0x0d9d83 => 0x45c4ae,
            0x745dcf => 0x9d89ef,
            0x6950bf | 0x6952c4 => 0xb8a4ff,
            0xb56233 | 0xa65312 | 0xaa560e | 0xa36032 => 0xf6b671,
            0xe3f5f3 | 0xddf5f1 => 0x1d4046,
            0xf0ecfd | 0xeeeaff => 0x362e52,
            0xfff2df | 0xffefd9 | 0xfff1dd | 0xfff3e6 => 0x432f21,
            0xaa5110 | 0x9e490e => 0xffbb80,
            0x08655e => 0x6ad0c9,
            0x5746ad => 0xb8a4ff,
            0xffdedf | 0xffeeee | 0xfbd8db => 0x492932,
            RED => 0xff8a8b,
            _ => c,
        }
    }
    fn pen(&self, c: u32, alpha: f32) -> &ID2D1SolidColorBrush {
        unsafe {
            self.brush.SetColor(&color(self.themed(c), alpha));
        }
        &self.brush
    }
    // Embedded workbench tools keep their native drawing coordinates.
    // Transform pointer input and registered targets with the same matrix.
    pub fn in_panel(&mut self, x: f32, width: f32, draw: impl FnOnce(&mut Self) -> f32) -> f32 {
        let sx = width / WIDTH;
        let first = self.hits.len();
        let mouse = self.mouse;
        self.mouse.0 = (mouse.0 - x) / sx;
        let transform = |scale, offset| windows::Foundation::Numerics::Matrix3x2 {
            M11: scale,
            M22: 1.,
            M31: offset,
            ..Default::default()
        };
        unsafe {
            self.render.SetTransform(&transform(sx, self.left + x));
        }
        let margin = self.left;
        self.left = 0.;
        let bottom = draw(self);
        self.left = margin;
        unsafe {
            self.render.SetTransform(&transform(1., self.left));
        }
        self.mouse = mouse;
        for (r, _) in &mut self.hits[first..] {
            r.0 = x + r.0 * sx;
            r.2 *= sx;
        }
        bottom
    }
    pub fn start(&mut self) {
        self.hits.clear();
        self.menu_actions.clear();
        unsafe {
            self.render.BeginDraw();
            self.render.Clear(Some(&color(self.themed(BG), 1.)))
        }
    }
    pub fn finish(&self) -> Result<()> {
        unsafe { self.render.EndDraw(None, None) }
    }
    pub fn clip(&self, r: Rect) {
        unsafe {
            self.render
                .PushAxisAlignedClip(&r.d(), D2D1_ANTIALIAS_MODE_ALIASED)
        }
    }
    pub fn pop(&self) {
        unsafe { self.render.PopAxisAlignedClip() }
    }
    pub fn fade(&self, r: Rect, c: u32, alpha: f32) {
        unsafe { self.render.FillRectangle(&r.d(), self.pen(c, alpha)) }
    }
    pub fn fill(&self, r: Rect, c: u32, rad: f32) {
        if r.2 <= 0. || r.3 <= 0. {
            return;
        }
        unsafe {
            self.render.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r.d(),
                    radiusX: rad,
                    radiusY: rad,
                },
                self.pen(c, 1.),
            )
        }
    }
    pub fn outline(&self, r: Rect, c: u32, radius: f32) {
        self.stroke(r, c, radius, 1.)
    }
    pub fn stroke(&self, r: Rect, c: u32, radius: f32, width: f32) {
        unsafe {
            self.render.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r.d(),
                    radiusX: radius,
                    radiusY: radius,
                },
                self.pen(c, 1.),
                width,
                None,
            )
        }
    }
    pub fn spotlight(&self, focus: Rect, radius: f32) -> Result<()> {
        unsafe {
            let screen = self.factory.CreateRectangleGeometry(
                &Rect(-self.left, 0., WIDTH + 2. * self.left, self.height).d(),
            )?;
            let hole = self
                .factory
                .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                    rect: focus.d(),
                    radiusX: radius,
                    radiusY: radius,
                })?;
            let shade = self.factory.CreateGeometryGroup(
                D2D1_FILL_MODE_ALTERNATE,
                &[Some(screen.cast()?), Some(hole.cast()?)],
            )?;
            self.render
                .FillGeometry(&shade, self.pen(0x09142d, 0.6), None)
        }
        Ok(())
    }
    pub fn panel(&self, r: Rect) {
        for i in 0..3 {
            let d = i as f32;
            self.fade_round(
                Rect(r.0 - d, r.1 + 2. - d, r.2 + 2. * d, r.3 + 2. * d),
                0x243d5a,
                15. + d,
                0.012 - d * 0.003,
            );
        }
        self.fill(r, PAPER, 15.);
        self.outline(r, LINE, 15.);
    }
    pub fn line(&self, x: f32, y: f32, end: f32, bottom: f32, c: u32, width: f32) {
        unsafe {
            self.render
                .DrawLine(pt(x, y), pt(end, bottom), self.pen(c, 1.), width, None)
        }
    }
    pub fn dot(&self, x: f32, y: f32, r: f32, c: u32) {
        unsafe {
            self.render.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(x, y),
                    radiusX: r,
                    radiusY: r,
                },
                self.pen(c, 1.),
            )
        }
    }
    pub fn poly(&self, x: f32, y: f32, points: &[(f32, f32)], c: u32) {
        if points.is_empty() {
            return;
        }
        unsafe {
            let Ok(g) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(s) = g.Open() else { return };
            s.BeginFigure(
                pt(x + points[0].0, y + points[0].1),
                D2D1_FIGURE_BEGIN_FILLED,
            );
            for &(a, b) in &points[1..] {
                s.AddLine(pt(x + a, y + b))
            }
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            if s.Close().is_ok() {
                self.render.FillGeometry(&g, self.pen(c, 1.), None)
            }
        }
    }
    fn text_format(&self, size: u32, bold: bool, align: i32) -> IDWriteTextFormat {
        let key = (size, bold, align == 4);
        let mut fonts = self.fonts.borrow_mut();
        unsafe {
            let format = fonts.entry(key).or_insert_with(|| {
                let font = w!("Segoe UI Variable Text");
                let weight = if bold && size >= 17 {
                    DWRITE_FONT_WEIGHT_BOLD
                } else if bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                };
                let f = self
                    .write
                    .CreateTextFormat(
                        font,
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size as f32,
                        w!("zh-CN"),
                    )
                    .expect("DirectWrite");
                if align != 4 {
                    if let Ok(ellipsis) = self.write.CreateEllipsisTrimmingSign(&f) {
                        let _ = f.SetTrimming(
                            &DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                ..Default::default()
                            },
                            &ellipsis,
                        );
                    }
                }
                f
            });
            let _ = format.SetTextAlignment(match align {
                0 | 4 => DWRITE_TEXT_ALIGNMENT_LEADING,
                2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_CENTER,
            });
            let _ = format.SetWordWrapping(if align == 4 {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            let _ = format.SetParagraphAlignment(if align == 4 {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            });
            format.clone()
        }
    }
    /// Height through the last complete preview line and whether more text follows.
    pub fn wrapped_height(
        &self,
        s: &str,
        width: f32,
        size: u32,
        lines: u32,
    ) -> Result<(f32, bool)> {
        let format = self.text_format(size, false, 4);
        let text: Vec<_> = s.encode_utf16().collect();
        unsafe {
            let layout = self.write.CreateTextLayout(&text, &format, width, 4096.)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            if metrics.lineCount <= lines {
                return Ok((metrics.height.ceil(), false));
            }
            let mut heights = vec![DWRITE_LINE_METRICS::default(); metrics.lineCount as usize];
            layout.GetLineMetrics(Some(&mut heights), &mut metrics.lineCount)?;
            let height = heights
                .iter()
                .take(lines as usize)
                .map(|line| line.height)
                .sum::<f32>()
                .ceil();
            Ok((height, true))
        }
    }
    fn text(&self, r: Rect, s: &str, size: u32, c: u32, bold: bool, align: i32) {
        let format = self.text_format(size, bold, align);
        unsafe {
            let s: Vec<_> = s.encode_utf16().collect();
            self.render.DrawText(
                &s,
                &format,
                &r.d(),
                self.pen(c, 1.),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn t(&self, x: f32, y: f32, w: f32, s: &str, z: u32, c: u32, b: bool) {
        self.text(Rect(x, y, w, 26.), s, z, c, b, 0)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn right(&self, x: f32, y: f32, w: f32, s: &str, z: u32, c: u32, b: bool) {
        self.text(Rect(x, y, w, 26.), s, z, c, b, 2)
    }
    pub fn heading(&self, r: Rect, s: &str, z: u32, ink: u32) {
        self.text(r, s, z, ink, true, 0)
    }
    pub fn center(&self, r: Rect, s: &str, z: u32, c: u32, b: bool) {
        self.text(r, s, z, c, b, 1)
    }
    pub fn wrap(&self, r: Rect, s: &str, z: u32, c: u32) {
        self.text(r, s, z, c, false, 4)
    }
    pub fn hit(&mut self, r: Rect, a: Action) {
        self.hits.push((r, a))
    }
    pub fn which(&self, x: f32, y: f32) -> Option<Action> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map(|p| p.1)
    }
    pub fn over(&self, r: Rect) -> bool {
        r.contains(self.mouse.0, self.mouse.1)
    }
    pub fn button(&mut self, r: Rect, label: &str, a: Action, style: u8) {
        self.hit(r, a);
        let hover = self.over(r);
        let (mut bg, fg, edge) = match style {
            1 => (
                if hover { 0x1846c4 } else { BLUE | FIXED },
                PAPER | FIXED,
                BLUE | FIXED,
            ),
            2 => (if hover { 0xffdedf } else { 0xffeeee }, RED, 0xfbd8db),
            3 => (if hover { 0xdce8ff } else { LIGHT }, BLUE, LIGHT),
            4 => (
                if hover { LIGHT } else { PAPER },
                BLUE,
                if hover { LIGHT } else { PAPER },
            ),
            _ => (
                if hover { BG } else { PAPER },
                INK,
                if hover { 0xb5c3d6 } else { LINE },
            ),
        };
        if self.pressed == Some(a) && hover {
            bg = if style == 1 {
                0x1e399b
            } else if style == 2 {
                0xfbd8db
            } else {
                LINE
            };
        }
        self.fill(r, bg, 8.);
        self.outline(r, edge, 8.);
        self.center(r, label, 13, fg, style == 1)
    }
    pub fn badge(&self, r: Rect, s: &str, fg: u32, bg: u32) {
        self.fill(r, bg, 6.);
        self.center(r, s, 12, fg, true)
    }
}
#[cfg(test)]
impl Canvas {
    pub fn test_scale(&mut self, w: u32, h: u32, dpi: u32) {
        self.dpi(dpi as f32 / 96.);
        self.transform(w, h, 1280., 680.);
    }

    pub unsafe fn bind_test_dc(
        &mut self,
        dc: windows::Win32::Graphics::Gdi::HDC,
        width: i32,
        height: i32,
    ) -> Result<()> {
        use windows::Win32::{
            Foundation::RECT, Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        };
        let target = self
            .factory
            .CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
        target.BindDC(
            dc,
            &RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
        )?;
        self.render = target.cast()?;
        self.scale = 1.;
        self.height = height as f32;
        self.left = ((width as f32 - WIDTH) / 2.).max(0.);
        self.render
            .SetTransform(&windows::Foundation::Numerics::Matrix3x2 {
                M11: 1.,
                M22: 1.,
                M31: self.left,
                ..Default::default()
            });
        self.art = art::Artwork::new(&self.factory, &self.render)?;
        self.brush = self.render.CreateSolidColorBrush(&color(INK, 1.), None)?;
        Ok(())
    }
}
