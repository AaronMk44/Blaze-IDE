//! Small drawing helpers shared by the panels.

use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Button, Color32, CornerRadius, FontId, Galley, Label, Margin, Painter, Pos2, Rect, Response,
    RichText,
    Sense, Stroke, TextEdit, Ui, Vec2, pos2, vec2,
};

use crate::theme::*;

/// Faint centered text for empty and loading states.
pub fn note(ui: &mut Ui, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.35).min(120.0));
        ui.set_max_width(ui.available_width() - 32.0);
        ui.add(Label::new(RichText::new(text).color(TEXT_FAINT)).wrap());
    });
}

/// "PROJECTS", "RUNNING": 11 px semibold, uppercase, letter-spaced, faint.
pub fn section_label(text: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        TextFormat {
            font_id: strong_font(11.0),
            color: TEXT_FAINT,
            extra_letter_spacing: 0.8,
            ..Default::default()
        },
    );
    job
}

/// Text on one line, cut with "…" to fit `max_width`.
pub fn one_line(ui: &Ui, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping {
        max_width: max_width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

pub fn dot(painter: &Painter, center: Pos2, color: Color32) {
    painter.circle_filled(center, 3.0, color);
}

/// 2 px accent bar on the left edge of a selected row.
pub fn accent_bar(painter: &Painter, rect: Rect) {
    let bar = Rect::from_min_max(rect.left_top(), pos2(rect.left() + 2.0, rect.bottom()));
    painter.rect_filled(
        bar,
        CornerRadius {
            nw: RADIUS,
            sw: RADIUS,
            ne: 0,
            se: 0,
        },
        ACCENT,
    );
}

/// Background of a clickable row: selected, hovered or nothing.
pub fn row_background(painter: &Painter, rect: Rect, selected: bool, hovered: bool) {
    if selected {
        painter.rect_filled(rect, RADIUS, BG_SELECTED);
        accent_bar(painter, rect);
    } else if hovered {
        painter.rect_filled(rect, RADIUS, BG_HOVER);
    }
}

/// A 1 px horizontal line across the available width.
pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, BORDER);
}

pub fn outlined_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        Button::new(RichText::new(text).color(TEXT).font(ui_font(UI_SIZE)))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, BORDER_INPUT))
            .corner_radius(RADIUS)
            .min_size(vec2(0.0, 30.0)),
    )
}

pub fn accent_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        Button::new(
            RichText::new(text)
                .color(ON_ACCENT)
                .font(strong_font(UI_SIZE)),
        )
        .fill(ACCENT)
        .stroke(Stroke::NONE)
        .corner_radius(RADIUS)
        .min_size(vec2(0.0, 32.0)),
    )
}

/// A plain text button (no frame), e.g. "Cancel".
pub fn text_button(ui: &mut Ui, text: &str, color: Color32) -> Response {
    ui.add(
        Button::new(RichText::new(text).color(color))
            .frame(false)
            .min_size(vec2(0.0, 30.0)),
    )
}

/// Small square button with a "+".
pub fn plus_button(ui: &mut Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 5, BG_HOVER);
    }
    painter.rect_stroke(
        rect,
        5,
        Stroke::new(1.0, BORDER_INPUT),
        egui::StrokeKind::Inside,
    );
    let c = rect.center();
    let stroke = Stroke::new(1.4, TEXT_SECONDARY);
    painter.line_segment([c - vec2(4.5, 0.0), c + vec2(4.5, 0.0)], stroke);
    painter.line_segment([c - vec2(0.0, 4.5), c + vec2(0.0, 4.5)], stroke);
    response.on_hover_text("Add project")
}

/// "×" close button.
pub fn close_button(ui: &mut Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let color = if response.hovered() { TEXT } else { TEXT_FAINT };
    let c = rect.center();
    let stroke = Stroke::new(1.4, color);
    let d = 4.5;
    ui.painter()
        .line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
    ui.painter()
        .line_segment([c + vec2(-d, d), c + vec2(d, -d)], stroke);
    response
}

/// A ✓ drawn with lines (doesn't depend on a font having the glyph).
pub fn check_mark(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.6, color);
    let a = center + vec2(-4.0, 0.0);
    let b = center + vec2(-1.2, 2.8);
    let c = center + vec2(4.2, -3.2);
    painter.line_segment([a, b], stroke);
    painter.line_segment([b, c], stroke);
}

/// Accent-coloured checkbox with a label.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), ui_font(UI_SIZE), TEXT_SECONDARY);
    let size = vec2(16.0 + 10.0 + galley.size().x, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    let box_rect =
        Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(16.0));
    let painter = ui.painter();
    if *checked {
        painter.rect_filled(box_rect, 4, ACCENT);
        check_mark(painter, box_rect.center(), ON_ACCENT);
    } else {
        painter.rect_stroke(
            box_rect,
            4,
            Stroke::new(1.0, BORDER_INPUT),
            egui::StrokeKind::Inside,
        );
    }
    painter.galley(
        pos2(
            box_rect.right() + 10.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        TEXT,
    );
    response
}

/// A 34 px tall single-line text field.
pub fn text_field(
    ui: &mut Ui,
    text: &mut String,
    font: FontId,
    width: f32,
    hint: &str,
) -> Response {
    ui.add(
        TextEdit::singleline(text)
            .font(font)
            .hint_text(RichText::new(hint).color(TEXT_FAINT))
            .text_color(TEXT)
            .background_color(BG_INPUT)
            .margin(Margin::symmetric(12, 9))
            .desired_width(width),
    )
}

/// Search field with a magnifier drawn on the left.
pub fn search_field(ui: &mut Ui, text: &mut String, width: f32) -> Response {
    let response = ui.add(
        TextEdit::singleline(text)
            .font(ui_font(UI_SIZE))
            .hint_text(RichText::new("Search sessions").color(TEXT_FAINT))
            .text_color(TEXT)
            .background_color(BG_INPUT)
            .margin(Margin {
                left: 32,
                right: 10,
                top: 8,
                bottom: 8,
            })
            .desired_width(width),
    );
    let c = pos2(response.rect.left() + 16.0, response.rect.center().y - 1.0);
    let stroke = Stroke::new(1.3, TEXT_FAINT);
    ui.painter().circle_stroke(c, 4.5, stroke);
    ui.painter()
        .line_segment([c + vec2(3.3, 3.3), c + vec2(6.5, 6.5)], stroke);
    response
}
