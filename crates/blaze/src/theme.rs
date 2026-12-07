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

/// Build egui's style for both themes from Blaze's two color sets, then pick the theme
/// (System follows the OS).
pub fn apply_style(ctx: &egui::Context, preference: egui::ThemePreference) {
    // Ctrl+Minus / Ctrl+Plus must reach the terminal, not zoom the window.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.style_mut_of(Theme::Dark, |s| style(s, &DARK));
    ctx.style_mut_of(Theme::Light, |s| style(s, &LIGHT));
    ctx.set_theme(preference);
}

fn style(style: &mut Style, c: &Colors) {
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
    v.dark_mode = c.dark;
    v.panel_fill = c.bg_panel;
    v.window_fill = c.bg_panel;
    v.extreme_bg_color = c.bg_input;
    v.faint_bg_color = c.bg_panel_alt;
    v.window_stroke = Stroke::new(1.0, c.border);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(RADIUS);
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 40,
        spread: 0,
        color: c.shadow_window,
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: c.shadow_popup,
    };
    v.selection.bg_fill = c.selection;
    v.selection.stroke = Stroke::new(1.0, c.accent);
    v.hyperlink_color = c.accent;
    v.text_cursor.stroke = Stroke::new(1.5, c.accent);
    v.error_fg_color = c.error;
    v.warn_fg_color = c.accent;

    let r = CornerRadius::same(RADIUS);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = c.bg_panel;
    w.noninteractive.weak_bg_fill = c.bg_panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, c.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, c.text_secondary);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = c.bg_input;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_stroke = Stroke::new(1.0, c.border_input);
    w.inactive.fg_stroke = Stroke::new(1.0, c.text);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = c.bg_input;
    w.hovered.weak_bg_fill = c.bg_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, c.border_hover);
    w.hovered.fg_stroke = Stroke::new(1.0, c.text);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = c.bg_input;
    w.active.weak_bg_fill = c.bg_selected;
    w.active.bg_stroke = Stroke::new(1.0, c.accent);
    w.active.fg_stroke = Stroke::new(1.0, c.text);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open.weak_bg_fill = c.bg_selected;
    w.open.bg_stroke = Stroke::new(1.0, c.border_input);
    w.open.corner_radius = r;
}

/// Every color Blaze draws with, for one theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    /// egui's `dark_mode` for this set.
    pub dark: bool,
    pub bg_window: Color32,
    pub bg_terminal: Color32,
    pub bg_panel: Color32,
    pub bg_panel_alt: Color32,
    pub bg_selected: Color32,
    pub bg_hover: Color32,
    pub bg_input: Color32,
    pub border: Color32,
    pub border_input: Color32,
    pub border_hover: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub accent_deep: Color32,
    pub on_accent: Color32,
    pub running: Color32,
    pub needs_you: Color32,
    pub error: Color32,
    pub ok_fill: Color32,
    pub ok_border: Color32,
    pub bad_fill: Color32,
    pub bad_border: Color32,
    pub code_gutter: Color32,
    pub code_comment: Color32,
    pub code_string: Color32,
    pub code_number: Color32,
    pub code_keyword: Color32,
    pub code_type: Color32,
    pub code_function: Color32,
    pub selection: Color32,
    pub canvas: Color32,
    pub banner: Color32,
    pub backdrop: Color32,
    pub shadow_window: Color32,
    pub shadow_popup: Color32,
    pub page_note: Color32,
}

/// Today's dark look. Pinned by `dark_colors_are_todays`.
pub const DARK: Colors = Colors {
    dark: true,
    bg_window: hex(0x121316),
    bg_terminal: hex(0x0F1012),
    bg_panel: hex(0x18191D),
    bg_panel_alt: hex(0x16171A),
    bg_selected: hex(0x26282E),
    bg_hover: hex(0x1F2025),
    bg_input: hex(0x131417),
    border: hex(0x2A2C32),
    border_input: hex(0x33363D),
    border_hover: hex(0x464951),
    text: hex(0xE2E3E6),
    text_secondary: hex(0xC4C6CC),
    text_muted: hex(0xA4A7AF),
    text_faint: hex(0x8A8D95),
    accent: hex(0xE8955F),
    accent_deep: hex(0xC8743F),
    on_accent: hex(0x1E140D),
    running: hex(0x63C38D),
    needs_you: hex(0xE8955F),
    error: hex(0xE08484),
    ok_fill: hex(0x17241C),
    ok_border: hex(0x2B4A36),
    bad_fill: hex(0x261A1B),
    bad_border: hex(0x4E2E30),
    code_gutter: hex(0x5F626A),
    code_comment: hex(0x7D8089),
    code_string: hex(0xA9C98A),
    code_number: hex(0xE5866E),
    code_keyword: hex(0xE8955F),
    code_type: hex(0x7FAEE6),
    code_function: hex(0xE6C580),
    selection: hex(0x2F4466),
    // Behind PDF pages and pictures.
    canvas: hex(0x0F1012),
    banner: hex(0x1C1D21),
    backdrop: Color32::from_black_alpha(150),
    shadow_window: Color32::from_black_alpha(140),
    shadow_popup: Color32::from_black_alpha(110),
    page_note: Color32::from_gray(90),
};

/// Warm off-white; accent, green and red deeper so they read on white.
pub const LIGHT: Colors = Colors {
    dark: false,
    bg_window: hex(0xEEECE8),
    // The terminal frame is always dark.
    bg_terminal: hex(0x0F1012),
    bg_panel: hex(0xF7F6F3),
    bg_panel_alt: hex(0xF1EFEB),
    bg_selected: hex(0xE4E1DB),
    bg_hover: hex(0xECE9E4),
    bg_input: hex(0xFFFFFF),
    border: hex(0xDDD9D2),
    border_input: hex(0xCFCAC2),
    border_hover: hex(0xB9B3AA),
    text: hex(0x1F2023),
    text_secondary: hex(0x3A3C41),
    text_muted: hex(0x5C5F66),
    text_faint: hex(0x76797F),
    accent: hex(0xB85A24),
    accent_deep: hex(0x9A4719),
    on_accent: hex(0xFFFFFF),
    running: hex(0x2B7D4E),
    needs_you: hex(0xB85A24),
    error: hex(0xB83A38),
    ok_fill: hex(0xE6F2EA),
    ok_border: hex(0xA9D3B6),
    bad_fill: hex(0xF8E6E6),
    bad_border: hex(0xE2B1B1),
    code_gutter: hex(0x8A8780),
    code_comment: hex(0x7A776F),
    code_string: hex(0x4A7023),
    code_number: hex(0xA84B27),
    // A shade deeper than the accent: keywords are text and need 4.5:1.
    code_keyword: hex(0xAC5321),
    code_type: hex(0x2C62A0),
    code_function: hex(0x80600E),
    selection: hex(0xCFE0F7),
    canvas: hex(0xE6E3DE),
    // Only drawn inside the dark terminal frame.
    banner: hex(0x1C1D21),
    backdrop: Color32::from_black_alpha(60),
    shadow_window: Color32::from_black_alpha(40),
    shadow_popup: Color32::from_black_alpha(30),
    // Drawn on a white PDF page.
    page_note: Color32::from_gray(90),
};

/// The set for `ui`: dark or light, by its style.
#[allow(dead_code)] // used from Task 2 of the light-theme plan
pub fn colors(ui: &egui::Ui) -> &'static Colors {
    colors_of(ui.visuals().dark_mode)
}

#[allow(dead_code)] // used from Task 2 of the light-theme plan
pub fn colors_of(dark: bool) -> &'static Colors {
    if dark { &DARK } else { &LIGHT }
}

/// Give `ui` (and everything inside it) the dark style, whatever the window's theme.
#[allow(dead_code)] // used from Task 2 of the light-theme plan
pub fn use_dark(ui: &mut egui::Ui) {
    let dark = ui.ctx().style_of(Theme::Dark);
    ui.set_style(dark);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_colors_are_todays() {
        let d = DARK;
        assert!(d.dark);
        assert_eq!(d.bg_window, hex(0x121316));
        assert_eq!(d.bg_terminal, hex(0x0F1012));
        assert_eq!(d.bg_panel, hex(0x18191D));
        assert_eq!(d.bg_panel_alt, hex(0x16171A));
        assert_eq!(d.bg_selected, hex(0x26282E));
        assert_eq!(d.bg_hover, hex(0x1F2025));
        assert_eq!(d.bg_input, hex(0x131417));
        assert_eq!(d.border, hex(0x2A2C32));
        assert_eq!(d.border_input, hex(0x33363D));
        assert_eq!(d.border_hover, hex(0x464951));
        assert_eq!(d.text, hex(0xE2E3E6));
        assert_eq!(d.text_secondary, hex(0xC4C6CC));
        assert_eq!(d.text_muted, hex(0xA4A7AF));
        assert_eq!(d.text_faint, hex(0x8A8D95));
        assert_eq!(d.accent, hex(0xE8955F));
        assert_eq!(d.accent_deep, hex(0xC8743F));
        assert_eq!(d.on_accent, hex(0x1E140D));
        assert_eq!(d.running, hex(0x63C38D));
        assert_eq!(d.needs_you, hex(0xE8955F));
        assert_eq!(d.error, hex(0xE08484));
        assert_eq!((d.ok_fill, d.ok_border), (hex(0x17241C), hex(0x2B4A36)));
        assert_eq!((d.bad_fill, d.bad_border), (hex(0x261A1B), hex(0x4E2E30)));
        assert_eq!(d.code_gutter, hex(0x5F626A));
        assert_eq!(d.code_comment, hex(0x7D8089));
        assert_eq!(d.code_string, hex(0xA9C98A));
        assert_eq!(d.code_number, hex(0xE5866E));
        assert_eq!(d.code_keyword, hex(0xE8955F));
        assert_eq!(d.code_type, hex(0x7FAEE6));
        assert_eq!(d.code_function, hex(0xE6C580));
        assert_eq!(d.selection, hex(0x2F4466));
        assert_eq!(d.canvas, hex(0x0F1012)); // the PDF backdrop used BG_TERMINAL
        assert_eq!(d.banner, hex(0x1C1D21));
        assert_eq!(d.backdrop, Color32::from_black_alpha(150));
        assert_eq!(d.shadow_window, Color32::from_black_alpha(140));
        assert_eq!(d.shadow_popup, Color32::from_black_alpha(110));
        assert_eq!(d.page_note, Color32::from_gray(90));
    }

    /// WCAG contrast ratio between two opaque colors.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |c: Color32| {
            let channel = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.039_28 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
        };
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn light_colors_are_readable() {
        let l = LIGHT;
        assert!(!l.dark);
        for (name, c) in [
            ("text", l.text),
            ("text_secondary", l.text_secondary),
            ("text_muted", l.text_muted),
            ("code_string", l.code_string),
            ("code_number", l.code_number),
            ("code_type", l.code_type),
            ("code_function", l.code_function),
            ("code_keyword", l.code_keyword),
        ] {
            assert!(contrast(c, l.bg_panel) >= 4.5, "{name}");
        }
        for (name, c) in [
            ("text_faint", l.text_faint),
            ("accent", l.accent),
            ("running", l.running),
            ("error", l.error),
            ("code_gutter", l.code_gutter),
            ("code_comment", l.code_comment),
        ] {
            assert!(contrast(c, l.bg_panel) >= 3.0, "{name}");
        }
        assert!(contrast(l.on_accent, l.accent) >= 4.5, "on_accent");
    }

    #[test]
    fn a_light_window_gets_the_light_set_and_a_dark_ui_inside_it_the_dark_set() {
        let ctx = egui::Context::default();
        apply_style(&ctx, egui::ThemePreference::Light);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert_eq!(colors(ui), &LIGHT);
            ui.scope(|ui| {
                use_dark(ui);
                assert_eq!(colors(ui), &DARK);
            });
            assert_eq!(colors(ui), &LIGHT, "the dark style leaked out");
        });
        output.textures_delta.clear(); // no painter here
    }

    #[test]
    fn each_theme_style_is_built_from_its_set() {
        let ctx = egui::Context::default();
        apply_style(&ctx, egui::ThemePreference::System);
        for (theme, set) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
            let v = &ctx.style_of(theme).visuals;
            assert_eq!(v.dark_mode, set.dark);
            assert_eq!(v.panel_fill, set.bg_panel);
            assert_eq!(v.extreme_bg_color, set.bg_input);
            assert_eq!(v.selection.bg_fill, set.selection);
            assert_eq!(v.hyperlink_color, set.accent);
            assert_eq!(v.widgets.noninteractive.fg_stroke.color, set.text_secondary);
            assert_eq!(v.widgets.inactive.fg_stroke.color, set.text);
        }
    }
}
