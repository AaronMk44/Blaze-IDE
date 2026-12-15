//! Terminal colors: the 16 ANSI colors, the 256-color table, and turning a cell's
//! `vte` color into an egui `Color32`.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use egui::Color32;

/// The colors a terminal draws with. Defaults match Blaze's dark theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    /// ANSI colors 0–15 (normal 0–7, bright 8–15).
    pub ansi: [Color32; 16],
    pub foreground: Color32,
    pub background: Color32,
    pub cursor: Color32,
    /// Background of selected text.
    pub selection: Color32,
    /// Background of text a search found, and of the match the find bar is on (whose text
    /// is drawn in `background`).
    pub search_match: Color32,
    pub search_current: Color32,
}

impl Default for Palette {
    fn default() -> Self {
        let c = Color32::from_rgb;
        Self {
            ansi: [
                c(0x1B, 0x1C, 0x20), // black
                c(0xE0, 0x84, 0x84), // red
                c(0x63, 0xC3, 0x8D), // green
                c(0xE7, 0xC7, 0x7E), // yellow
                c(0x7F, 0xB7, 0xD4), // blue
                c(0xD6, 0x8A, 0xA6), // magenta
                c(0x6F, 0xC2, 0xC0), // cyan
                c(0xC4, 0xC6, 0xCC), // white
                c(0x6B, 0x6F, 0x78), // bright black
                c(0xF0, 0xA0, 0xA0), // bright red
                c(0x86, 0xD9, 0xA9), // bright green
                c(0xF2, 0xD8, 0x9A), // bright yellow
                c(0x9C, 0xCB, 0xE6), // bright blue
                c(0xE6, 0xA5, 0xBF), // bright magenta
                c(0x8F, 0xD6, 0xD4), // bright cyan
                c(0xF2, 0xF3, 0xF5), // bright white
            ],
            foreground: c(0xE2, 0xE3, 0xE6),
            background: c(0x0F, 0x10, 0x12),
            cursor: c(0xE2, 0xE3, 0xE6),
            selection: c(0x2F, 0x44, 0x66),
            search_match: c(0x5C, 0x4B, 0x1A),
            search_current: c(0xE0, 0xA0, 0x30),
        }
    }
}

impl Palette {
    /// Color for a table index: 0–255 (ANSI + 256-color table) or a `NamedColor` index
    /// (foreground, background, cursor, dim and bright variants).
    pub fn indexed(&self, index: usize) -> Color32 {
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                // 6x6x6 color cube.
                const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
                let i = index - 16;
                Color32::from_rgb(LEVELS[i / 36], LEVELS[(i / 6) % 6], LEVELS[i % 6])
            }
            232..=255 => {
                let v = 8 + 10 * (index - 232) as u8;
                Color32::from_rgb(v, v, v)
            }
            _ => self.named(index),
        }
    }

    fn named(&self, index: usize) -> Color32 {
        const FOREGROUND: usize = NamedColor::Foreground as usize;
        const BACKGROUND: usize = NamedColor::Background as usize;
        const CURSOR: usize = NamedColor::Cursor as usize;
        const DIM_BLACK: usize = NamedColor::DimBlack as usize;
        const DIM_WHITE: usize = NamedColor::DimWhite as usize;
        const BRIGHT_FOREGROUND: usize = NamedColor::BrightForeground as usize;
        const DIM_FOREGROUND: usize = NamedColor::DimForeground as usize;
        match index {
            FOREGROUND | BRIGHT_FOREGROUND => self.foreground,
            BACKGROUND => self.background,
            CURSOR => self.cursor,
            DIM_FOREGROUND => dim(self.foreground),
            DIM_BLACK..=DIM_WHITE => dim(self.ansi[index - DIM_BLACK]),
            _ => self.foreground,
        }
    }

    /// Resolve a cell color. `overrides` holds colors the program changed with OSC 4/10/11.
    pub fn resolve(&self, color: Color, overrides: &Colors) -> Color32 {
        match color {
            Color::Spec(rgb) => to_color32(rgb),
            Color::Named(named) => self.lookup(named as usize, overrides),
            Color::Indexed(i) => self.lookup(i as usize, overrides),
        }
    }

    fn lookup(&self, index: usize, overrides: &Colors) -> Color32 {
        match overrides[index] {
            Some(rgb) => to_color32(rgb),
            None => self.indexed(index),
        }
    }

    /// Color for a table index as `Rgb`, used to answer OSC color queries.
    pub fn rgb(&self, index: usize) -> Rgb {
        let c = self.indexed(index);
        Rgb {
            r: c.r(),
            g: c.g(),
            b: c.b(),
        }
    }
}

/// The dim (SGR 2) version of a color: two thirds of its brightness, like Alacritty.
pub fn dim(c: Color32) -> Color32 {
    let f = |v: u8| ((v as f32) * 0.66).round() as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

fn to_color32(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.r, rgb.g, rgb.b)
}

/// Turn a color into its dim variant when it's a named or indexed ANSI color,
/// otherwise scale it down.
pub fn dim_color(color: Color) -> Option<Color> {
    match color {
        Color::Named(n) => Some(Color::Named(n.to_dim())),
        Color::Indexed(i) if i < 8 => {
            // Indexed 0-7 map onto the named colors.
            let named = [
                NamedColor::Black,
                NamedColor::Red,
                NamedColor::Green,
                NamedColor::Yellow,
                NamedColor::Blue,
                NamedColor::Magenta,
                NamedColor::Cyan,
                NamedColor::White,
            ][i as usize];
            Some(Color::Named(named.to_dim()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_colors_come_from_the_palette() {
        let p = Palette::default();
        assert_eq!(p.indexed(1), p.ansi[1]);
        assert_eq!(p.indexed(15), p.ansi[15]);
    }

    #[test]
    fn color_cube_and_grayscale() {
        let p = Palette::default();
        assert_eq!(p.indexed(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(p.indexed(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(p.indexed(21), Color32::from_rgb(0, 0, 255));
        assert_eq!(p.indexed(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(p.indexed(232), Color32::from_rgb(8, 8, 8));
        assert_eq!(p.indexed(255), Color32::from_rgb(238, 238, 238));
    }

    #[test]
    fn named_colors() {
        let p = Palette::default();
        let none = Colors::default();
        assert_eq!(
            p.resolve(Color::Named(NamedColor::Foreground), &none),
            p.foreground
        );
        assert_eq!(
            p.resolve(Color::Named(NamedColor::Background), &none),
            p.background
        );
        assert_eq!(
            p.resolve(Color::Named(NamedColor::DimRed), &none),
            dim(p.ansi[1])
        );
    }

    #[test]
    fn truecolor_passes_through() {
        let p = Palette::default();
        let c = p.resolve(Color::Spec(Rgb { r: 1, g: 2, b: 3 }), &Colors::default());
        assert_eq!(c, Color32::from_rgb(1, 2, 3));
    }

    #[test]
    fn program_overrides_win() {
        let p = Palette::default();
        let mut colors = Colors::default();
        colors[NamedColor::Background] = Some(Rgb { r: 9, g: 9, b: 9 });
        let c = p.resolve(Color::Named(NamedColor::Background), &colors);
        assert_eq!(c, Color32::from_rgb(9, 9, 9));
    }

    #[test]
    fn dim_of_indexed_ansi_uses_named_dim() {
        assert_eq!(
            dim_color(Color::Indexed(2)),
            Some(Color::Named(NamedColor::DimGreen))
        );
        assert_eq!(dim_color(Color::Indexed(100)), None);
    }
}
