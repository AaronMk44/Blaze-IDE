//! Colors, fonts and egui style (BLAZE_SPEC.md §6). Dark only for v1.

use std::sync::Arc;

use blaze_term::{FontBytes, TermFont};
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke, Style,
    TextStyle, Theme, vec2,
};

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const BG_WINDOW: Color32 = hex(0x121316);
pub const BG_TERMINAL: Color32 = hex(0x0F1012);
pub const BG_PANEL: Color32 = hex(0x18191D);
pub const BG_PANEL_ALT: Color32 = hex(0x16171A);
pub const BG_SELECTED: Color32 = hex(0x26282E);
pub const BORDER: Color32 = hex(0x2A2C32);
pub const BORDER_INPUT: Color32 = hex(0x33363D);
pub const TEXT: Color32 = hex(0xE2E3E6);
pub const TEXT_SECONDARY: Color32 = hex(0xC4C6CC);
pub const TEXT_MUTED: Color32 = hex(0xA4A7AF);
pub const TEXT_FAINT: Color32 = hex(0x8A8D95);
pub const ACCENT: Color32 = hex(0xE8955F);
pub const RUNNING: Color32 = hex(0x63C38D);
#[allow(dead_code)] // the needs-you badge arrives in Milestone 5
pub const NEEDS_YOU: Color32 = hex(0xE8955F);
pub const ERROR: Color32 = hex(0xE08484);

// Not in the spec's table; picked to sit between the ones above.
/// Row hover.
pub const BG_HOVER: Color32 = hex(0x1F2025);
/// Text inputs.
pub const BG_INPUT: Color32 = hex(0x131417);
/// Dark text on accent buttons.
pub const ON_ACCENT: Color32 = hex(0x1E140D);
/// Darker half of the logo bolt.
pub const ACCENT_DEEP: Color32 = hex(0xC8743F);
/// Detection box: green (sessions found) and red (problem) tints.
pub const OK_FILL: Color32 = hex(0x17241C);
pub const OK_BORDER: Color32 = hex(0x2B4A36);
pub const BAD_FILL: Color32 = hex(0x261A1B);
pub const BAD_BORDER: Color32 = hex(0x4E2E30);

// Code viewer (files panel).
pub const CODE_GUTTER: Color32 = hex(0x5F626A);
pub const CODE_COMMENT: Color32 = hex(0x7D8089);
pub const CODE_STRING: Color32 = hex(0xA9C98A);
pub const CODE_NUMBER: Color32 = hex(0xE5866E);
pub const CODE_KEYWORD: Color32 = ACCENT;
pub const CODE_TYPE: Color32 = hex(0x7FAEE6);
pub const CODE_FUNCTION: Color32 = hex(0xE6C580);

pub const UI_SIZE: f32 = 13.0;
pub const SMALL_SIZE: f32 = 11.5;
pub const MONO_SIZE: f32 = 12.5;
pub const TERMINAL_SIZE: f32 = 13.0;
pub const RADIUS: u8 = 6;

const TERMINAL_FONTS: FontBytes = FontBytes {
    regular: include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf"),
    bold: include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.ttf"),
    italic: include_bytes!("../../../assets/fonts/JetBrainsMono-Italic.ttf"),
    bold_italic: include_bytes!("../../../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
    fallbacks: &[
        include_bytes!("../../../assets/fonts/NotoSansSymbols-Regular.ttf"),
        include_bytes!("../../../assets/fonts/NotoSansSymbols2-Regular.ttf"),
    ],
};
const INTER_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf");

/// Inter SemiBold, for titles and the active project.
pub fn semibold() -> FontFamily {
    FontFamily::Name("inter-semibold".into())
}

pub fn ui_font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn strong_font(size: f32) -> FontId {
    FontId::new(size, semibold())
}

pub fn mono_font(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Load the fonts and return the terminal's.
pub fn install_fonts(ctx: &egui::Context) -> TermFont {
    let mut defs = FontDefinitions::default();
    // Adds JetBrains Mono, and the symbol fonts as fallbacks for UI text too.
    let term = TermFont::install(&mut defs, &TERMINAL_FONTS, TERMINAL_SIZE);

    defs.font_data.insert(
        "inter".into(),
        Arc::new(FontData::from_static(INTER_REGULAR)),
    );
    defs.font_data.insert(
        "inter-semibold".into(),
        Arc::new(FontData::from_static(INTER_SEMIBOLD)),
    );
    let proportional = defs.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "inter".into());
    let mut strong = vec!["inter-semibold".to_owned()];
    strong.extend(proportional.iter().skip(1).cloned());
    defs.families.insert(semibold(), strong);

    ctx.set_fonts(defs);
    term
}

pub fn apply_style(ctx: &egui::Context) {
    // Ctrl+Minus / Ctrl+Plus must reach the terminal, not zoom the window.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.set_theme(Theme::Dark);
    ctx.style_mut_of(Theme::Dark, style);
}

fn style(style: &mut Style) {
    style.text_styles = [
        (TextStyle::Small, ui_font(SMALL_SIZE)),
        (TextStyle::Body, ui_font(UI_SIZE)),
        (TextStyle::Button, ui_font(UI_SIZE)),
        (TextStyle::Heading, strong_font(18.0)),
        (TextStyle::Monospace, mono_font(MONO_SIZE)),
    ]
    .into();
    style.spacing.item_spacing = vec2(8.0, 6.0);
    style.spacing.button_padding = vec2(12.0, 6.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.menu_margin = 6.into();

    let v = &mut style.visuals;
    v.dark_mode = true;
    v.panel_fill = BG_PANEL;
    v.window_fill = BG_PANEL;
    v.extreme_bg_color = BG_INPUT;
    v.faint_bg_color = BG_PANEL_ALT;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(RADIUS);
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 40,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    v.selection.bg_fill = Color32::from_rgb(0x2F, 0x44, 0x66);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    v.text_cursor.stroke = Stroke::new(1.5, ACCENT);
    v.error_fg_color = ERROR;
    v.warn_fg_color = ACCENT;

    let r = CornerRadius::same(RADIUS);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = BG_PANEL;
    w.noninteractive.weak_bg_fill = BG_PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_SECONDARY);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = BG_INPUT;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER_INPUT);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = BG_INPUT;
    w.hovered.weak_bg_fill = BG_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x46, 0x49, 0x51));
    w.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = BG_INPUT;
    w.active.weak_bg_fill = BG_SELECTED;
    w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    w.active.fg_stroke = Stroke::new(1.0, TEXT);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open.weak_bg_fill = BG_SELECTED;
    w.open.bg_stroke = Stroke::new(1.0, BORDER_INPUT);
    w.open.corner_radius = r;
}
