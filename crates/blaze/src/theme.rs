//! Colors (a dark and a light set), fonts and egui style (BLAZE_SPEC.md §6).

use std::sync::Arc;

use blaze_term::{FontBytes, TermFont};
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke, Style,
    TextStyle, Theme, vec2,
};

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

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

/// Keeps the Windows title bar on the chosen theme. winit only repaints the title bar when
/// asked; it doesn't remember the choice. So whenever Windows broadcasts a settings change,
/// winit puts Windows' own theme back. Send the choice again when Windows' theme changes or
/// the window gets focus back.
#[derive(Default)]
pub struct TitleBar {
    system: Option<Theme>,
    focused: bool,
}

impl TitleBar {
    /// The title-bar theme to send this frame, if any.
    pub fn update(
        &mut self,
        choice: crate::config::ThemeChoice,
        system: Option<Theme>,
        focused: bool,
    ) -> Option<egui::SystemTheme> {
        let changed = system != self.system;
        let refocused = focused && !self.focused;
        self.system = system;
        self.focused = focused;
        let follows_windows = choice == crate::config::ThemeChoice::System;
        (!follows_windows && (changed || refocused)).then(|| choice.title_bar())
    }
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
    /// Behind text a search found, and behind the match a find bar is on.
    pub find_match: Color32,
    pub find_current: Color32,
    pub canvas: Color32,
    pub banner: Color32,
    pub backdrop: Color32,
    /// The lighter dimming behind quick open.
    pub backdrop_soft: Color32,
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
    find_match: hex(0x5C4B1A),
    find_current: hex(0x9A6B12),
    // Behind PDF pages and pictures.
    canvas: hex(0x0F1012),
    banner: hex(0x1C1D21),
    backdrop: Color32::from_black_alpha(150),
    backdrop_soft: Color32::from_black_alpha(110),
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
    find_match: hex(0xFBE7A6),
    find_current: hex(0xF2B93B),
    canvas: hex(0xE6E3DE),
    // Only drawn inside the dark terminal frame.
    banner: hex(0x1C1D21),
    backdrop: Color32::from_black_alpha(60),
    backdrop_soft: Color32::from_black_alpha(45),
    shadow_window: Color32::from_black_alpha(40),
    shadow_popup: Color32::from_black_alpha(30),
    // Drawn on a white PDF page.
    page_note: Color32::from_gray(90),
};

/// The set for `ui`: dark or light, by its style.
pub fn colors(ui: &egui::Ui) -> &'static Colors {
    colors_of(ui.visuals().dark_mode)
}

pub fn colors_of(dark: bool) -> &'static Colors {
    if dark { &DARK } else { &LIGHT }
}

/// Give `ui` (and everything inside it) the dark style, whatever the window's theme.
pub fn use_dark(ui: &mut egui::Ui) {
    let dark = ui.ctx().style_of(Theme::Dark);
    ui.set_style(dark);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_colours_stand_out_from_selection_in_both_themes() {
        for c in [DARK, LIGHT] {
            let others = [c.find_current, c.selection, c.bg_selected];
            assert!(!others.contains(&c.find_match), "dark: {}", c.dark);
            assert!(
                ![c.selection, c.bg_selected].contains(&c.find_current),
                "dark: {}",
                c.dark
            );
        }
    }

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
        assert_eq!(d.backdrop_soft, Color32::from_black_alpha(110)); // quick open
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

    #[test]
    fn the_title_bar_is_sent_again_when_windows_changes_or_focus_returns() {
        use crate::config::ThemeChoice;
        use egui::{SystemTheme, Theme as T};

        let light = ThemeChoice::Light;
        let mut bar = TitleBar::default();
        bar.update(light, Some(T::Dark), true); // first frame
        assert_eq!(
            bar.update(light, Some(T::Dark), true),
            None,
            "nothing changed"
        );
        assert_eq!(
            bar.update(light, Some(T::Light), true),
            Some(SystemTheme::Light),
            "Windows switched theme"
        );
        assert_eq!(bar.update(light, Some(T::Light), false), None, "lost focus");
        assert_eq!(
            bar.update(light, Some(T::Light), true),
            Some(SystemTheme::Light),
            "focus came back"
        );

        // On System the title bar already follows Windows.
        let mut bar = TitleBar::default();
        bar.update(ThemeChoice::System, Some(T::Dark), true);
        assert_eq!(bar.update(ThemeChoice::System, Some(T::Light), true), None);
        assert_eq!(bar.update(ThemeChoice::System, Some(T::Light), false), None);
        assert_eq!(bar.update(ThemeChoice::System, Some(T::Light), true), None);
    }
}
