//! Text-free artwork from the CodexDock workbench canvas. SVG icons are drawn
//! as Direct2D paths, as are the three text-free mountain illustrations.
use super::*;
use kurbo::{BezPath, PathEl};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

struct Layer {
    origin: (f32, f32),
    color: u32,
    weight: f32,
    path: ID2D1PathGeometry,
}
pub(super) struct Artwork {
    shapes: HashMap<&'static str, ID2D1PathGeometry>,
    stroke: ID2D1StrokeStyle,
    landscape: [Vec<Layer>; 3],
    logo: ID2D1Bitmap,
    bird: ID2D1Bitmap,
}

fn bitmap(target: &ID2D1RenderTarget, source: &'static [u8]) -> Result<ID2D1Bitmap> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(source))
        .read_info()
        .expect("embedded PNG");
    let mut bytes = vec![0; reader.output_buffer_size().expect("artwork size")];
    let info = reader.next_frame(&mut bytes).expect("artwork pixels");
    if info.color_type == png::ColorType::Rgb {
        bytes = bytes
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect();
    } else {
        assert_eq!(info.color_type, png::ColorType::Rgba);
    }
    for p in bytes.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        let alpha = u16::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
        }
    }
    unsafe {
        target.CreateBitmap(
            D2D_SIZE_U {
                width: info.width,
                height: info.height,
            },
            Some(bytes.as_ptr().cast()),
            info.width * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )
    }
}
fn geometry(factory: &ID2D1Factory, path: &str, fill: bool) -> Result<ID2D1PathGeometry> {
    unsafe {
        let g = factory.CreatePathGeometry()?;
        let sink = g.Open()?;
        let point = |p: kurbo::Point| pt(p.x as f32, p.y as f32);
        let mut open = false;
        for el in BezPath::from_svg(path).expect("canvas path").iter() {
            match el {
                PathEl::MoveTo(p) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN)
                    }
                    sink.BeginFigure(
                        point(p),
                        if fill {
                            D2D1_FIGURE_BEGIN_FILLED
                        } else {
                            D2D1_FIGURE_BEGIN_HOLLOW
                        },
                    );
                    open = true;
                }
                PathEl::LineTo(p) => sink.AddLine(point(p)),
                PathEl::QuadTo(a, b) => sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                    point1: point(a),
                    point2: point(b),
                }),
                PathEl::CurveTo(a, b, c) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: point(a),
                    point2: point(b),
                    point3: point(c),
                }),
                PathEl::ClosePath => {
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    open = false
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(g)
    }
}
impl Artwork {
    pub(super) fn new(factory: &ID2D1Factory, target: &ID2D1RenderTarget) -> Result<Self> {
        let mut shapes = HashMap::new();
        for line in include_str!("../assets/glyphs.txt").lines() {
            if let Some((name, path)) = line.split_once(' ') {
                shapes.insert(name, geometry(factory, path, false)?);
            }
        }
        shapes.insert(
            "restore",
            geometry(factory, "M8 8h11v11H8z M5 15V5h10v1", false)?,
        );
        let mut landscape: [Vec<Layer>; 3] = Default::default();
        // index, local origin, RGB, stroke width (0 for fill), SVG path.
        for line in include_str!("../assets/scenery.txt").lines() {
            let mut f = line.splitn(6, ' ');
            let index: usize = f.next().unwrap().parse().unwrap();
            let x = f.next().unwrap().parse().unwrap();
            let y = f.next().unwrap().parse().unwrap();
            let rgb = u32::from_str_radix(f.next().unwrap(), 16).unwrap();
            let weight = f.next().unwrap().parse().unwrap();
            landscape[index].push(Layer {
                origin: (x, y),
                color: rgb | FIXED,
                weight,
                path: geometry(factory, f.next().unwrap(), weight == 0.)?,
            });
        }
        let stroke = unsafe {
            factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 4.,
                    ..Default::default()
                },
                None,
            )?
        };
        Ok(Self {
            shapes,
            stroke,
            landscape,
            logo: bitmap(target, include_bytes!("../assets/logo.png"))?,
            bird: bitmap(target, include_bytes!("../assets/pelican.png"))?,
        })
    }
}
impl Canvas {
    pub fn glyph(&self, key: &str, x: f32, y: f32, size: f32, ink: u32) {
        let Some(g) = self.art.shapes.get(key) else {
            return;
        };
        unsafe {
            let mut old = windows::Foundation::Numerics::Matrix3x2::default();
            self.render.GetTransform(&mut old);
            let mut m = old;
            m.M11 *= size / 24.;
            m.M22 *= size / 24.;
            m.M31 += x * old.M11;
            m.M32 += y * old.M22;
            self.render.SetTransform(&m);
            self.render.DrawGeometry(
                g,
                self.pen(ink, 1.),
                if key == "more" { 3.6 } else { 1.75 },
                &self.art.stroke,
            );
            self.render.SetTransform(&old);
        }
    }
    pub fn bird(&self, r: Rect) {
        unsafe {
            self.render.DrawBitmap(
                &self.art.bird,
                Some(&r.d()),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            )
        }
    }
    pub fn logo(&self, r: Rect) {
        unsafe {
            self.render.DrawBitmap(
                &self.art.logo,
                Some(&r.d()),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            )
        }
    }
    pub fn scenery(&self, r: Rect, j: usize) {
        unsafe {
            let mut base = windows::Foundation::Numerics::Matrix3x2::default();
            self.render.GetTransform(&mut base);
            let mut scale = base;
            scale.M11 *= r.2 / 324.;
            scale.M22 *= r.3 / 91.;
            self.clip(r);
            for layer in &self.art.landscape[j] {
                scale.M31 = base.M31 + r.0 * base.M11 + layer.origin.0 * scale.M11;
                scale.M32 = base.M32 + r.1 * base.M22 + layer.origin.1 * scale.M22;
                self.render.SetTransform(&scale);
                if layer.weight == 0. {
                    self.render
                        .FillGeometry(&layer.path, self.pen(layer.color, 1.), None)
                } else {
                    self.render.DrawGeometry(
                        &layer.path,
                        self.pen(layer.color, 1.),
                        layer.weight,
                        &self.art.stroke,
                    )
                }
            }
            self.render.SetTransform(&base);
            self.pop();
        }
    }

    pub fn action(&mut self, r: Rect, icon: &str, title: &str, act: Action, primary: bool) {
        self.hit(r, act);
        let over = self.over(r);
        let down = over && self.pressed == Some(act);
        let (bg, ink, edge) = if primary {
            (
                if down {
                    0x1e399b
                } else if over {
                    0x274ec6
                } else {
                    0x2e54d5
                },
                PAPER | super::FIXED,
                BLUE | super::FIXED,
            )
        } else {
            (
                if down {
                    LIGHT
                } else if over {
                    BG
                } else {
                    PAPER
                },
                INK,
                if over { 0x69758a } else { 0xd9dfe9 },
            )
        };
        self.fade_round(Rect(r.0, r.1 + 1., r.2, r.3), 0x243d5a, 8., 0.06);
        self.fill(r, bg, 8.);
        self.outline(Rect(r.0 + 0.5, r.1 + 0.5, r.2 - 1., r.3 - 1.), edge, 7.5);
        let width = title
            .chars()
            .map(|c| if c.is_ascii() { 7. } else { 13. })
            .sum::<f32>();
        let width = width.min(r.2 - 22.);
        let x = r.0 + (r.2 - width - 23.) * 0.5;
        self.glyph(icon, x, r.1 + r.3 / 2. - 8., 16., ink);
        self.center(Rect(x + 20., r.1, width + 6., r.3), title, 13, ink, primary);
    }
    pub fn tile(&mut self, r: Rect, icon: &str, action: Action, selected: bool) {
        self.hit(r, action);
        if selected || self.over(r) {
            self.fill(
                r,
                if self.pressed == Some(action) {
                    LIGHT
                } else if selected {
                    PAPER
                } else {
                    0xeef2f8
                },
                6.,
            )
        }
        let z = 16.;
        self.glyph(
            icon,
            r.0 + (r.2 - z) * 0.5,
            r.1 + (r.3 - z) * 0.5,
            z,
            if selected { BLUE } else { SUB },
        )
    }
    pub fn fade_round(&self, r: Rect, c: u32, rad: f32, alpha: f32) {
        unsafe {
            self.render.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r.d(),
                    radiusX: rad,
                    radiusY: rad,
                },
                self.pen(c, alpha),
            );
        }
    }
}
