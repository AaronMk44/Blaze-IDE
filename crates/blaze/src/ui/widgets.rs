//! Small drawing helpers shared by the panels.

use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Button, Color32, CornerRadius, FontId, Galley, Label, Margin, Painter, Pos2, Rect, Response,
    RichText, Sense, Stroke, TextEdit, Ui, Vec2, pos2, vec2,
};

use crate::theme::*;

/// Faint centered text for empty and loading states.
pub fn note(ui: &mut Ui, text: &str) {
    note_with(ui, text, None);
}

/// A note with a second line under it (why the last ✎ Edit didn't work).
pub fn note_with(ui: &mut Ui, text: &str, more: Option<&str>) {
    let t = colors(ui);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.35).min(120.0));
        ui.set_max_width(ui.available_width() - 32.0);
        ui.add(Label::new(RichText::new(text).color(t.text_faint)).wrap());
        if let Some(more) = more {
            ui.add_space(6.0);
            ui.add(Label::new(RichText::new(more).color(t.text_muted)).wrap());
        }
    });
}

/// A section label such as "Projects" or "Running": 11 px semibold, shown uppercase, letter-spaced, faint.
pub fn section_label(text: &str, t: &Colors) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        TextFormat {
            font_id: strong_font(11.0),
            color: t.text_faint,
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
pub fn accent_bar(painter: &Painter, rect: Rect, t: &Colors) {
    let bar = Rect::from_min_max(rect.left_top(), pos2(rect.left() + 2.0, rect.bottom()));
    painter.rect_filled(
        bar,
        CornerRadius {
            nw: RADIUS,
            sw: RADIUS,
            ne: 0,
            se: 0,
        },
        t.accent,
    );
}

/// Background of a clickable row: selected, hovered or nothing.
pub fn row_background(painter: &Painter, rect: Rect, selected: bool, hovered: bool, t: &Colors) {
    if selected {
        painter.rect_filled(rect, RADIUS, t.bg_selected);
        accent_bar(painter, rect, t);
    } else if hovered {
        painter.rect_filled(rect, RADIUS, t.bg_hover);
    }
}

/// A 1 px horizontal line across the available width.
pub fn divider(ui: &mut Ui) {
    let t = colors(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, t.border);
}

pub fn outlined_button(ui: &mut Ui, text: &str) -> Response {
    let t = colors(ui);
    ui.add(
        Button::new(RichText::new(text).color(t.text).font(ui_font(UI_SIZE)))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, t.border_input))
            .corner_radius(RADIUS)
            .min_size(vec2(0.0, 30.0)),
    )
}

pub fn accent_button(ui: &mut Ui, text: &str) -> Response {
    let t = colors(ui);
    ui.add(
        Button::new(
            RichText::new(text)
                .color(t.on_accent)
                .font(strong_font(UI_SIZE)),
        )
        .fill(t.accent)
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
    let t = colors(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 5, t.bg_hover);
    }
    painter.rect_stroke(
        rect,
        5,
        Stroke::new(1.0, t.border_input),
        egui::StrokeKind::Inside,
    );
    let c = rect.center();
    let stroke = Stroke::new(1.4, t.text_secondary);
    painter.line_segment([c - vec2(4.5, 0.0), c + vec2(4.5, 0.0)], stroke);
    painter.line_segment([c - vec2(0.0, 4.5), c + vec2(0.0, 4.5)], stroke);
    response.on_hover_text("Add project")
}

/// Size of the magnifier drawn on search buttons and boxes.
pub const MAGNIFIER_RADIUS: f32 = 4.5;

/// A magnifying glass: a ring with a handle down to the right.
pub fn magnifier(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.3, color);
    painter.circle_stroke(center, MAGNIFIER_RADIUS, stroke);
    painter.line_segment([center + vec2(3.3, 3.3), center + vec2(6.5, 6.5)], stroke);
}

/// A small on/off button with a short label ("Aa"), filled while on. True when clicked.
pub fn toggle_button(ui: &mut Ui, label: &str, hover: &str, on: &mut bool) -> bool {
    let t = colors(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 24.0), Sense::click());
    let painter = ui.painter();
    let (fill, text) = if *on {
        (t.accent, t.on_accent)
    } else if response.hovered() {
        (t.bg_hover, t.text)
    } else {
        (Color32::TRANSPARENT, t.text_secondary)
    };
    painter.rect_filled(rect, 4, fill);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        mono_font(SMALL_SIZE),
        text,
    );
    let clicked = response.clicked();
    if clicked {
        *on = !*on;
    }
    response
        .on_hover_text(hover)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    clicked
}

/// Select all of a text box's text (with the state `TextEdit::show` gave back), e.g. when
/// it is given the keyboard.
/// After a row of a text box and its buttons: a click on the row (one of its buttons) leaves
/// the keyboard in box `id`. egui takes it from the box on any click outside it, and then a
/// terminal would take it and read the next Enter.
pub fn keep_keys_on_click(ui: &Ui, id: egui::Id) {
    let clicked = ui.input(|i| i.pointer.any_pressed() || i.pointer.any_click());
    if clicked && ui.rect_contains_pointer(ui.min_rect()) {
        ui.memory_mut(|m| m.request_focus(id));
    }
}

pub fn select_all(ui: &Ui, id: egui::Id, mut state: egui::text_edit::TextEditState, text: &str) {
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::select_all_str(text)));
    state.store(ui.ctx(), id);
}

/// "×" close button.
pub fn close_button(ui: &mut Ui) -> Response {
    let t = colors(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let color = if response.hovered() {
        t.text
    } else {
        t.text_faint
    };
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
    let t = colors(ui);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), ui_font(UI_SIZE), t.text_secondary);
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
        painter.rect_filled(box_rect, 4, t.accent);
        check_mark(painter, box_rect.center(), t.on_accent);
    } else {
        painter.rect_stroke(
            box_rect,
            4,
            Stroke::new(1.0, t.border_input),
            egui::StrokeKind::Inside,
        );
    }
    painter.galley(
        pos2(
            box_rect.right() + 10.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        t.text,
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
    let t = colors(ui);
    ui.add(
        TextEdit::singleline(text)
            .font(font)
            .hint_text(RichText::new(hint).color(t.text_faint))
            .text_color(t.text)
            .background_color(t.bg_input)
            .margin(Margin::symmetric(12, 9))
            .desired_width(width),
    )
}

/// Search field with a magnifier drawn on the left.
pub fn search_field(ui: &mut Ui, text: &mut String, width: f32) -> Response {
    let t = colors(ui);
    let response = ui.add(
        TextEdit::singleline(text)
            .font(ui_font(UI_SIZE))
            .hint_text(RichText::new("Search sessions").color(t.text_faint))
            .text_color(t.text)
            .background_color(t.bg_input)
            .margin(Margin {
                left: 32,
                right: 10,
                top: 8,
                bottom: 8,
            })
            .desired_width(width),
    );
    let c = pos2(response.rect.left() + 16.0, response.rect.center().y - 1.0);
    magnifier(ui.painter(), c, t.text_faint);
    response
}

/// A git branch drawn with lines: a trunk with a commit at each end, and a branch off it.
pub fn branch_icon(painter: &Painter, rect: Rect, color: Color32) {
    let at = |x: f32, y: f32| {
        pos2(
            rect.left() + x * rect.width(),
            rect.top() + y * rect.height(),
        )
    };
    let stroke = Stroke::new(1.4, color);
    let r = rect.width() * 0.13;
    painter.circle_stroke(at(0.28, 0.16), r, stroke);
    painter.circle_stroke(at(0.28, 0.84), r, stroke);
    painter.circle_stroke(at(0.76, 0.3), r, stroke);
    painter.line_segment([at(0.28, 0.29), at(0.28, 0.71)], stroke);
    painter.line_segment([at(0.76, 0.43), at(0.76, 0.5)], stroke);
    painter.line_segment([at(0.76, 0.5), at(0.28, 0.68)], stroke);
}
