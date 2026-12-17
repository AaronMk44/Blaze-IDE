//! The thin bar above a preview: what the file is on the left, buttons on the right.

use egui::{
    Align, Button, Color32, CornerRadius, FontId, Label, Layout, Rect, RichText, Sense, Stroke, Ui,
    UiBuilder, vec2,
};

use super::zoom::percent;
use crate::files::load::format_size;
use crate::theme::*;

pub const BAR_HEIGHT: f32 = 32.0;

/// The bar: `left` text, cut with "…" if it doesn't fit, and `right`'s widgets. `right`
/// lays out from right to left, so add the rightmost widget first.
pub fn bar(ui: &mut Ui, left: &str, right: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR_HEIGHT), Sense::hover());
    bar_in(ui, rect, left, right);
}

/// The bar, drawn in a place set aside earlier (for text known only after the content).
pub fn bar_in(ui: &mut Ui, rect: Rect, left: &str, right: impl FnOnce(&mut Ui)) {
    let t = colors(ui);
    let painter = ui.painter();
    painter.rect_filled(rect, 0, t.bg_panel_alt);
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, t.border),
    );
    let inner = rect.shrink2(vec2(12.0, 0.0));
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::right_to_left(Align::Center)),
    );
    ui.spacing_mut().item_spacing.x = 4.0;
    right(&mut ui);
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add(
            Label::new(
                RichText::new(left)
                    .font(FontId::proportional(SMALL_SIZE))
                    .color(t.text_muted),
            )
            .truncate(),
        );
    });
}

/// A small button for the bar.
pub fn bar_button(ui: &mut Ui, text: &str, hint: &str) -> bool {
    bar_button_ui(ui, text, true).on_hover_text(hint).clicked()
}

/// A small button for the bar, greyed unless `enabled`.
pub fn bar_button_ui(ui: &mut Ui, text: &str, enabled: bool) -> egui::Response {
    let t = colors(ui);
    ui.add_enabled(
        enabled,
        Button::new(
            RichText::new(text)
                .font(FontId::proportional(SMALL_SIZE))
                .color(t.text),
        )
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(4))
        .min_size(vec2(26.0, 20.0)),
    )
}

/// Segmented switch, e.g. ["Picture", "Source"]. Returns true when changed.
pub fn switch(ui: &mut Ui, options: &[&str], selected: &mut usize) -> bool {
    let t = colors(ui);
    let mut changed = false;
    let order: Vec<usize> = if ui.layout().prefer_right_to_left() {
        (0..options.len()).rev().collect()
    } else {
        (0..options.len()).collect()
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for i in order {
            let on = *selected == i;
            let button = Button::new(
                RichText::new(options[i])
                    .font(FontId::proportional(SMALL_SIZE))
                    .color(if on { t.text } else { t.text_muted }),
            )
            .fill(if on {
                t.bg_selected
            } else {
                Color32::TRANSPARENT
            })
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(CornerRadius::ZERO)
            .min_size(vec2(0.0, 20.0));
            if ui.add(button).clicked() && !on {
                *selected = i;
                changed = true;
            }
        }
    });
    changed
}

/// "1920 × 1080 · PNG · 245.0 KB · 63%".
pub fn image_bar_text(width: u32, height: u32, format: &str, size: u64, zoom: f32) -> String {
    format!(
        "{width} × {height} · {format} · {} · {}",
        format_size(size),
        percent(zoom)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_bar_reads_size_format_and_zoom() {
        assert_eq!(
            image_bar_text(1920, 1080, "PNG", 250_880, 0.63),
            "1920 × 1080 · PNG · 245.0 KB · 63%"
        );
    }

    #[test]
    fn the_preview_bar_follows_the_theme() {
        use crate::testutil::{has_fill, has_text_color, shapes};
        use egui::ThemePreference;

        let other = |set: &Colors| if set.dark { &LIGHT } else { &DARK };
        for (pref, set) in [
            (ThemePreference::Light, &LIGHT),
            (ThemePreference::Dark, &DARK),
        ] {
            let s = shapes(pref, |ui| bar(ui, "640 × 480 · PNG", |_| {}));
            assert!(has_fill(&s, set.bg_panel_alt), "{pref:?} fill");
            assert!(has_text_color(&s, set.text_muted), "{pref:?} text");
            assert!(
                !has_text_color(&s, other(set).text_muted),
                "{pref:?} other text"
            );
        }
    }
}
