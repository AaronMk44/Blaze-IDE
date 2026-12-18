//! The Blaze bolt: two orange triangles on a dark rounded square. Drawn with shapes in the
//! header and rasterized for the window icon, so no image files are needed.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

use crate::theme::{DARK_LOCAL, local_look};

/// The bolt keeps one look in both themes (the window icon stays dark).
const BOLT: Color32 = Color32::from_rgb(0xE8, 0x95, 0x5F);
const BOLT_DEEP: Color32 = Color32::from_rgb(0xC8, 0x74, 0x3F);
const BACKGROUND: Color32 = Color32::from_rgb(0x1E, 0x1F, 0x23);
/// Corner radius of the icon's square, as a share of its size.
const CORNER: f32 = 0.17;
/// Upper half of the bolt (light), in a 0..1 square.
const UPPER: [[f32; 2]; 3] = [[0.605, 0.080], [0.250, 0.531], [0.506, 0.531]];
/// Lower half (darker).
const LOWER: [[f32; 2]; 3] = [[0.506, 0.463], [0.767, 0.463], [0.392, 0.923]];

/// The bolt's two colors: orange, or blue while the session on screen runs on a local
/// model. The window icon stays orange.
fn bolt_colors(local: bool) -> (Color32, Color32) {
    if local {
        (DARK_LOCAL.accent, DARK_LOCAL.accent_deep)
    } else {
        (BOLT, BOLT_DEEP)
    }
}

/// Draw the bolt alone (no square) into `rect`.
pub fn paint_bolt(painter: &Painter, rect: Rect) {
    let (upper, lower) = bolt_colors(local_look());
    for (tri, color) in [(UPPER, upper), (LOWER, lower)] {
        let points = tri.iter().map(|p| place(rect, *p)).collect();
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    }
}

fn place(rect: Rect, [x, y]: [f32; 2]) -> Pos2 {
    pos2(
        rect.left() + x * rect.width(),
        rect.top() + y * rect.height(),
    )
}

/// The app icon, `size`×`size` RGBA, anti-aliased by 4×4 supersampling.
pub fn icon(size: u32) -> egui::IconData {
    const SS: u32 = 4;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / size as f32;
                    if let Some(c) = color_at(x, y) {
                        r += c.r() as f32;
                        g += c.g() as f32;
                        b += c.b() as f32;
                        a += 255.0;
                    }
                }
            }
            let n = (SS * SS) as f32;
            if a > 0.0 {
                // Average colour over covered samples; alpha = coverage.
                let covered = a / 255.0;
                rgba.extend([
                    (r / covered) as u8,
                    (g / covered) as u8,
                    (b / covered) as u8,
                    (a / n) as u8,
                ]);
            } else {
                rgba.extend([0, 0, 0, 0]);
            }
        }
    }
    egui::IconData {
        rgba,
        width: size,
        height: size,
    }
}

fn color_at(x: f32, y: f32) -> Option<Color32> {
    if !in_rounded_square(x, y) {
        return None;
    }
    if in_triangle(x, y, LOWER) {
        Some(BOLT_DEEP)
    } else if in_triangle(x, y, UPPER) {
        Some(BOLT)
    } else {
        Some(BACKGROUND)
    }
}

fn in_rounded_square(x: f32, y: f32) -> bool {
    let cx = x.clamp(CORNER, 1.0 - CORNER);
    let cy = y.clamp(CORNER, 1.0 - CORNER);
    (x - cx).powi(2) + (y - cy).powi(2) <= CORNER * CORNER
}

fn in_triangle(x: f32, y: f32, [a, b, c]: [[f32; 2]; 3]) -> bool {
    let side = |p: [f32; 2], q: [f32; 2]| (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0]);
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(icon: &egui::IconData, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * icon.width + x) * 4) as usize;
        icon.rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn the_bolt_is_orange_and_blue_for_a_local_model() {
        assert_eq!(bolt_colors(false), (BOLT, BOLT_DEEP));
        let (upper, lower) = bolt_colors(true);
        assert!(upper.b() > upper.r() && lower.b() > lower.r());
    }

    #[test]
    fn icon_has_round_corners_a_dark_square_and_an_orange_bolt() {
        let icon = icon(64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert_eq!(pixel(&icon, 0, 0)[3], 0, "corner is transparent");
        let bg = pixel(&icon, 8, 56);
        assert_eq!(&bg, &[0x1E, 0x1F, 0x23, 255]);
        // Inside the upper triangle, near its middle.
        let upper = pixel(&icon, (0.45 * 64.0) as u32, (0.45 * 64.0) as u32);
        assert_eq!(&upper[..3], &[BOLT.r(), BOLT.g(), BOLT.b()]);
        // Inside the lower triangle.
        let lower = pixel(&icon, (0.55 * 64.0) as u32, (0.6 * 64.0) as u32);
        assert_eq!(&lower[..3], &[BOLT_DEEP.r(), BOLT_DEEP.g(), BOLT_DEEP.b()]);
    }

    /// Frame sizes in assets/blaze.ico.
    const ICON_SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

    /// assets/blaze.ico as it should be: one PNG frame per size, drawn by `icon`.
    fn ico_bytes() -> Vec<u8> {
        use image::codecs::ico::{IcoEncoder, IcoFrame};
        let frames: Vec<IcoFrame> = ICON_SIZES
            .iter()
            .map(|&size| {
                let rgba = icon(size).rgba;
                IcoFrame::as_png(&rgba, size, size, image::ExtendedColorType::Rgba8).unwrap()
            })
            .collect();
        let mut out = Vec::new();
        IcoEncoder::new(&mut out).encode_images(&frames).unwrap();
        out
    }

    /// Each frame of an ICO file whose frames are PNGs: (size, RGBA pixels).
    fn ico_frames(bytes: &[u8]) -> Vec<(u32, Vec<u8>)> {
        let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((u16_at(0), u16_at(2)), (0, 1), "not an icon file");
        (0..u16_at(4) as usize)
            .map(|i| {
                let entry = 6 + 16 * i;
                let size = match bytes[entry] {
                    0 => 256,
                    n => u32::from(n),
                };
                let (len, offset) = (u32_at(entry + 8) as usize, u32_at(entry + 12) as usize);
                let png = &bytes[offset..offset + len];
                let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
                    .expect("PNG frame");
                (size, image.to_rgba8().into_raw())
            })
            .collect()
    }

    #[test]
    fn the_committed_icon_matches_the_logo() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/blaze.ico");
        if std::env::var_os("BLAZE_WRITE_ICON").is_some() {
            std::fs::write(path, ico_bytes()).unwrap();
        }
        let bytes =
            std::fs::read(path).expect("assets/blaze.ico (make it with BLAZE_WRITE_ICON=1)");
        let frames = ico_frames(&bytes);
        let sizes: Vec<u32> = frames.iter().map(|(s, _)| *s).collect();
        assert_eq!(sizes, ICON_SIZES);
        for (size, rgba) in frames {
            assert!(
                rgba == icon(size).rgba,
                "the {size} px frame differs from the logo"
            );
        }
    }
}
