//! The Blaze bolt: two orange triangles on a dark rounded square. Drawn with shapes in the
//! header and rasterized for the window icon, so no image files are needed.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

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

/// Draw the bolt alone (no square) into `rect`.
pub fn paint_bolt(painter: &Painter, rect: Rect) {
    for (tri, color) in [(UPPER, BOLT), (LOWER, BOLT_DEEP)] {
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
}
