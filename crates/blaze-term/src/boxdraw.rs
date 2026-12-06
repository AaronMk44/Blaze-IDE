//! Draws box-drawing (U+2500–257F) and block elements (U+2580–259F) with shapes instead of
//! font glyphs, so lines meet the cell edges exactly and join with their neighbours.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

/// Line weight of one arm of a box-drawing character.
const NONE: u8 = 0;
const LIGHT: u8 = 1;
const HEAVY: u8 = 2;
const DOUBLE: u8 = 3;

/// True if `draw` handles this character.
pub fn handles(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F)
}

/// Draw `c` filling `rect` (one cell). Returns false if `c` isn't handled here.
pub fn draw(painter: &Painter, rect: Rect, c: char, color: Color32, pixels_per_point: f32) -> bool {
    let cp = c as u32;
    let snap = |v: f32| (v * pixels_per_point).round() / pixels_per_point;
    let px = 1.0 / pixels_per_point;
    // Light line: ~1/14 of the cell height, at least one physical pixel.
    let light = snap((rect.height() / 14.0).max(px)).max(px);
    let g = Geom {
        rect,
        snap: &snap,
        light,
        px,
    };

    match cp {
        0x2580..=0x259F => {
            block(painter, &g, cp, color);
            true
        }
        0x256D..=0x2570 => {
            rounded_corner(painter, &g, cp, color);
            true
        }
        0x2571..=0x2573 => {
            let stroke = Stroke::new(light, color);
            let r = rect;
            if cp == 0x2571 || cp == 0x2573 {
                painter.line_segment([r.left_bottom(), r.right_top()], stroke);
            }
            if cp == 0x2572 || cp == 0x2573 {
                painter.line_segment([r.left_top(), r.right_bottom()], stroke);
            }
            true
        }
        0x2504..=0x250B | 0x254C..=0x254F => {
            dashed(painter, &g, cp, color);
            true
        }
        0x2500..=0x257F => match arms(cp) {
            Some(a) => {
                lines(painter, &g, a, color);
                true
            }
            None => false,
        },
        _ => false,
    }
}

struct Geom<'a> {
    rect: Rect,
    snap: &'a dyn Fn(f32) -> f32,
    light: f32,
    px: f32,
}

impl Geom<'_> {
    fn center(&self) -> Pos2 {
        let c = self.rect.center();
        // Center lines on whole pixels so 1px lines stay crisp.
        pos2(
            (self.snap)(c.x - self.light / 2.0),
            (self.snap)(c.y - self.light / 2.0),
        )
    }

    fn width(&self, weight: u8) -> f32 {
        match weight {
            HEAVY => self.light * 2.0,
            _ => self.light,
        }
    }

    /// Gap between the two strokes of a double line.
    fn double_gap(&self) -> f32 {
        (self.light * 2.0).max(self.px * 2.0)
    }
}

/// (up, right, down, left) weights for the plain line characters.
fn arms(cp: u32) -> Option<[u8; 4]> {
    const L: u8 = LIGHT;
    const H: u8 = HEAVY;
    const D: u8 = DOUBLE;
    const N: u8 = NONE;
    Some(match cp {
        0x2500 => [N, L, N, L],
        0x2501 => [N, H, N, H],
        0x2502 => [L, N, L, N],
        0x2503 => [H, N, H, N],
        0x250C => [N, L, L, N],
        0x250D => [N, H, L, N],
        0x250E => [N, L, H, N],
        0x250F => [N, H, H, N],
        0x2510 => [N, N, L, L],
        0x2511 => [N, N, L, H],
        0x2512 => [N, N, H, L],
        0x2513 => [N, N, H, H],
        0x2514 => [L, L, N, N],
        0x2515 => [L, H, N, N],
        0x2516 => [H, L, N, N],
        0x2517 => [H, H, N, N],
        0x2518 => [L, N, N, L],
        0x2519 => [L, N, N, H],
        0x251A => [H, N, N, L],
        0x251B => [H, N, N, H],
        0x251C => [L, L, L, N],
        0x251D => [L, H, L, N],
        0x251E => [H, L, L, N],
        0x251F => [L, L, H, N],
        0x2520 => [H, L, H, N],
        0x2521 => [H, H, L, N],
        0x2522 => [L, H, H, N],
        0x2523 => [H, H, H, N],
        0x2524 => [L, N, L, L],
        0x2525 => [L, N, L, H],
        0x2526 => [H, N, L, L],
        0x2527 => [L, N, H, L],
        0x2528 => [H, N, H, L],
        0x2529 => [H, N, L, H],
        0x252A => [L, N, H, H],
        0x252B => [H, N, H, H],
        0x252C => [N, L, L, L],
        0x252D => [N, L, L, H],
        0x252E => [N, H, L, L],
        0x252F => [N, H, L, H],
        0x2530 => [N, L, H, L],
        0x2531 => [N, L, H, H],
        0x2532 => [N, H, H, L],
        0x2533 => [N, H, H, H],
        0x2534 => [L, L, N, L],
        0x2535 => [L, L, N, H],
        0x2536 => [L, H, N, L],
        0x2537 => [L, H, N, H],
        0x2538 => [H, L, N, L],
        0x2539 => [H, L, N, H],
        0x253A => [H, H, N, L],
        0x253B => [H, H, N, H],
        0x253C => [L, L, L, L],
        0x253D => [L, L, L, H],
        0x253E => [L, H, L, L],
        0x253F => [L, H, L, H],
        0x2540 => [H, L, L, L],
        0x2541 => [L, L, H, L],
        0x2542 => [H, L, H, L],
        0x2543 => [H, L, L, H],
        0x2544 => [H, H, L, L],
        0x2545 => [L, L, H, H],
        0x2546 => [L, H, H, L],
        0x2547 => [H, H, L, H],
        0x2548 => [L, H, H, H],
        0x2549 => [H, L, H, H],
        0x254A => [H, H, H, L],
        0x254B => [H, H, H, H],
        0x2550 => [N, D, N, D],
        0x2551 => [D, N, D, N],
        0x2552 => [N, D, L, N],
        0x2553 => [N, L, D, N],
        0x2554 => [N, D, D, N],
        0x2555 => [N, N, L, D],
        0x2556 => [N, N, D, L],
        0x2557 => [N, N, D, D],
        0x2558 => [L, D, N, N],
        0x2559 => [D, L, N, N],
        0x255A => [D, D, N, N],
        0x255B => [L, N, N, D],
        0x255C => [D, N, N, L],
        0x255D => [D, N, N, D],
        0x255E => [L, D, L, N],
        0x255F => [D, L, D, N],
        0x2560 => [D, D, D, N],
        0x2561 => [L, N, L, D],
        0x2562 => [D, N, D, L],
        0x2563 => [D, N, D, D],
        0x2564 => [N, D, L, D],
        0x2565 => [N, L, D, L],
        0x2566 => [N, D, D, D],
        0x2567 => [L, D, N, D],
        0x2568 => [D, L, N, L],
        0x2569 => [D, D, N, D],
        0x256A => [L, D, L, D],
        0x256B => [D, L, D, L],
        0x256C => [D, D, D, D],
        0x2574 => [N, N, N, L],
        0x2575 => [L, N, N, N],
        0x2576 => [N, L, N, N],
        0x2577 => [N, N, L, N],
        0x2578 => [N, N, N, H],
        0x2579 => [H, N, N, N],
        0x257A => [N, H, N, N],
        0x257B => [N, N, H, N],
        0x257C => [N, H, N, L],
        0x257D => [L, N, H, N],
        0x257E => [N, L, N, H],
        0x257F => [H, N, L, N],
        _ => return None,
    })
}

/// Draw the four arms. Each arm runs from the cell edge to the center and overlaps the
/// crossing arms, so corners and tees are solid.
fn lines(painter: &Painter, g: &Geom<'_>, [up, right, down, left]: [u8; 4], color: Color32) {
    let r = g.rect;
    let c = g.center(); // top-left of the 1-light-wide center square
    let fill = |x0: f32, y0: f32, x1: f32, y1: f32| {
        painter.rect_filled(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), 0.0, color);
    };

    // Widest crossing arm, so the joins cover each other.
    let vert_w = g.width(up.max(down));
    let horiz_w = g.width(left.max(right));
    let gap = g.double_gap();

    // Vertical arms.
    for (weight, y0, y1) in [(up, r.top(), c.y + horiz_w), (down, c.y, r.bottom())] {
        match weight {
            NONE => {}
            DOUBLE => {
                for dx in [-gap, gap] {
                    fill(c.x + dx, y0, c.x + dx + g.light, y1);
                }
            }
            w => {
                let t = g.width(w);
                let x = c.x + g.light / 2.0 - t / 2.0;
                fill(x, y0, x + t, y1);
            }
        }
    }
    // Horizontal arms.
    for (weight, x0, x1) in [(left, r.left(), c.x + vert_w), (right, c.x, r.right())] {
        match weight {
            NONE => {}
            DOUBLE => {
                for dy in [-gap, gap] {
                    fill(x0, c.y + dy, x1, c.y + dy + g.light);
                }
            }
            w => {
                let t = g.width(w);
                let y = c.y + g.light / 2.0 - t / 2.0;
                fill(x0, y, x1, y + t);
            }
        }
    }
}

/// ╭ ╮ ╯ ╰ — a quarter circle joining two edge midpoints.
fn rounded_corner(painter: &Painter, g: &Geom<'_>, cp: u32, color: Color32) {
    let r = g.rect;
    let c = g.center();
    let (cx, cy) = (c.x + g.light / 2.0, c.y + g.light / 2.0);
    let radius = (r.width().min(r.height()) / 2.0).max(1.0);
    // (horizontal edge x, vertical edge y, x direction, y direction) toward the arc.
    let (edge_x, edge_y, sx, sy) = match cp {
        0x256D => (r.right(), r.bottom(), 1.0, 1.0), // ╭ right + down
        0x256E => (r.left(), r.bottom(), -1.0, 1.0), // ╮ left + down
        0x256F => (r.left(), r.top(), -1.0, -1.0),   // ╯ left + up
        _ => (r.right(), r.top(), 1.0, -1.0),        // ╰ right + up
    };
    let arc_center = pos2(cx + sx * radius, cy + sy * radius);
    let mut points = vec![pos2(edge_x, cy)];
    const STEPS: usize = 8;
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2;
        // From (cx + sx*radius, cy) around to (cx, cy + sy*radius).
        points.push(pos2(
            arc_center.x - sx * radius * t.sin(),
            arc_center.y - sy * radius * t.cos(),
        ));
    }
    points.push(pos2(cx, edge_y));
    painter.add(Shape::line(points, Stroke::new(g.light, color)));
}

/// ┄ ┅ ┆ ┇ ┈ ┉ ┊ ┋ ╌ ╍ ╎ ╏
fn dashed(painter: &Painter, g: &Geom<'_>, cp: u32, color: Color32) {
    let (count, heavy, vertical) = match cp {
        0x2504 => (3, false, false),
        0x2505 => (3, true, false),
        0x2506 => (3, false, true),
        0x2507 => (3, true, true),
        0x2508 => (4, false, false),
        0x2509 => (4, true, false),
        0x250A => (4, false, true),
        0x250B => (4, true, true),
        0x254C => (2, false, false),
        0x254D => (2, true, false),
        0x254E => (2, false, true),
        _ => (2, true, true),
    };
    let r = g.rect;
    let c = g.center();
    let t = if heavy { g.light * 2.0 } else { g.light };
    let len = if vertical { r.height() } else { r.width() };
    let seg = len / count as f32;
    for i in 0..count {
        let a = i as f32 * seg + seg * 0.15;
        let b = a + seg * 0.7;
        let rect = if vertical {
            let x = c.x + g.light / 2.0 - t / 2.0;
            Rect::from_min_max(pos2(x, r.top() + a), pos2(x + t, r.top() + b))
        } else {
            let y = c.y + g.light / 2.0 - t / 2.0;
            Rect::from_min_max(pos2(r.left() + a, y), pos2(r.left() + b, y + t))
        };
        painter.rect_filled(rect, 0.0, color);
    }
}

/// Block elements and quadrants (▀ ▄ █ ▌ ▐ ░ ▒ ▓ ▖ ▗ ▘ ▙ ▚ ▛ ▜ ▝ ▞ ▟ …).
fn block(painter: &Painter, g: &Geom<'_>, cp: u32, color: Color32) {
    let r = g.rect;
    let snap = g.snap;
    let fill = |rect: Rect, color: Color32| {
        painter.rect_filled(rect, 0.0, color);
    };
    let frac_y = |f: f32| snap(r.top() + r.height() * f);
    let frac_x = |f: f32| snap(r.left() + r.width() * f);
    let (mx, my) = (frac_x(0.5), frac_y(0.5));

    match cp {
        0x2580 => fill(Rect::from_min_max(r.min, pos2(r.right(), my)), color),
        0x2581..=0x2588 => {
            // Lower n/8.
            let n = (cp - 0x2580) as f32;
            fill(
                Rect::from_min_max(pos2(r.left(), frac_y(1.0 - n / 8.0)), r.max),
                color,
            );
        }
        0x2589..=0x258F => {
            // Left n/8, from 7/8 down to 1/8.
            let n = (0x2590 - cp) as f32;
            fill(
                Rect::from_min_max(r.min, pos2(frac_x(n / 8.0), r.bottom())),
                color,
            );
        }
        0x2590 => fill(Rect::from_min_max(pos2(mx, r.top()), r.max), color),
        0x2591..=0x2593 => {
            let alpha = [0.25, 0.5, 0.75][(cp - 0x2591) as usize];
            fill(r, color.gamma_multiply(alpha));
        }
        0x2594 => fill(
            Rect::from_min_max(r.min, pos2(r.right(), frac_y(1.0 / 8.0))),
            color,
        ),
        0x2595 => fill(
            Rect::from_min_max(pos2(frac_x(7.0 / 8.0), r.top()), r.max),
            color,
        ),
        _ => {
            // Quadrants: bit 1 = upper left, 2 = upper right, 4 = lower left, 8 = lower right.
            let bits = match cp {
                0x2596 => 4,
                0x2597 => 8,
                0x2598 => 1,
                0x2599 => 1 | 4 | 8,
                0x259A => 1 | 8,
                0x259B => 1 | 2 | 4,
                0x259C => 1 | 2 | 8,
                0x259D => 2,
                0x259E => 2 | 4,
                _ => 2 | 4 | 8, // 0x259F
            };
            let quads = [
                (1, Rect::from_min_max(r.min, pos2(mx, my))),
                (
                    2,
                    Rect::from_min_max(pos2(mx, r.top()), pos2(r.right(), my)),
                ),
                (
                    4,
                    Rect::from_min_max(pos2(r.left(), my), pos2(mx, r.bottom())),
                ),
                (8, Rect::from_min_max(pos2(mx, my), r.max)),
            ];
            for (bit, q) in quads {
                if bits & bit != 0 {
                    fill(q, color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handled_ranges() {
        assert!(handles('─'));
        assert!(handles('╭'));
        assert!(handles('█'));
        assert!(handles('▟'));
        assert!(!handles('a'));
        assert!(!handles('⎿'));
    }

    #[test]
    fn every_plain_line_char_has_arms() {
        for cp in 0x2500..=0x257F_u32 {
            let special = matches!(cp, 0x2504..=0x250B | 0x254C..=0x254F | 0x256D..=0x2573);
            assert_eq!(arms(cp).is_some(), !special, "U+{cp:04X}");
        }
    }
}
