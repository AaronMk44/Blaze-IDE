//! The find bar shared by code tabs and terminals: a box, "3 of 12", Aa, up, down and ×.

use egui::{Key, Label, Margin, Modifiers, RichText, Sense, Stroke, TextEdit, Ui, vec2};

use crate::files::find::{FindBar, thousands};
use crate::theme::*;
use crate::ui::widgets::{close_button, keep_keys_on_click, select_all, toggle_button};

/// The box's id is made from this, in the `Ui` the bar is drawn in.
pub const BOX_SALT: &str = "find_bar_box";

/// What happened in the bar this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarEvent {
    /// The text or Aa changed: find again.
    Edited,
    /// Enter or the down arrow.
    Next,
    /// Shift+Enter or the up arrow.
    Prev,
    /// Esc or ×. The bar is closed already.
    Close,
}

/// "3 of 12"; "1 of 10,000+" when the count stopped at its cap; "No results".
pub fn count_text(current: Option<usize>, total: usize, capped: bool) -> String {
    if total == 0 {
        return "No results".into();
    }
    let plus = if capped { "+" } else { "" };
    match current {
        Some(i) => format!("{} of {}{plus}", thousands(i + 1), thousands(total)),
        None => format!("{}{plus} found", thousands(total)),
    }
}

/// Enter, Shift+Enter and Esc, used up, while the bar's box has the keyboard. Its box had
/// it at the end of last frame and nothing else has it now (egui lets go of the keyboard
/// on Esc before anything is drawn). A terminal's bar calls this before the terminal is
/// drawn, so those keys never reach the program. Esc closes the bar.
pub fn take_keys(ui: &Ui, bar: &mut FindBar) -> Option<BarEvent> {
    let id = bar.keys.filter(|_| bar.open)?;
    if ui.memory(|m| m.focused().is_some_and(|f| f != id)) {
        return None;
    }
    let event = ui.input_mut(|i| {
        // Shift+Enter first: the plain Enter pattern matches it too.
        if i.consume_key(Modifiers::SHIFT, Key::Enter) {
            Some(BarEvent::Prev)
        } else if i.consume_key(Modifiers::NONE, Key::Enter) {
            Some(BarEvent::Next)
        } else if i.consume_key(Modifiers::NONE, Key::Escape) {
            Some(BarEvent::Close)
        } else {
            None
        }
    });
    if event == Some(BarEvent::Close) {
        bar.open = false;
        bar.keys = None;
    }
    event
}

/// One row: the box, `count`, Aa, previous, next and close. Takes its keys first (see
/// [`take_keys`]); draws nothing once closed.
pub fn show(ui: &mut Ui, bar: &mut FindBar, count: &str) -> Option<BarEvent> {
    let t = colors(ui);
    let id = ui.make_persistent_id(BOX_SALT);
    let mut event = take_keys(ui, bar);
    if !bar.open {
        return event;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let output = TextEdit::singleline(&mut bar.query)
            .id(id)
            .font(mono_font(MONO_SIZE))
            .hint_text(RichText::new("Find").color(t.text_faint))
            .text_color(t.text)
            .background_color(t.bg_input)
            .margin(Margin::symmetric(8, 4))
            .desired_width(200.0)
            .show(ui);
        if bar.take_focus() {
            output.response.request_focus();
            select_all(ui, id, output.state, &bar.query);
        }
        if output.response.changed() {
            event.get_or_insert(BarEvent::Edited);
        }
        let label = Label::new(RichText::new(count).size(SMALL_SIZE).color(t.text_muted));
        ui.add_sized(vec2(90.0, 24.0), label);
        if toggle_button(ui, "Aa", "Match case", &mut bar.match_case) {
            event = Some(BarEvent::Edited);
        }
        if arrow_button(ui, true, "Previous (Shift+Enter)") {
            event = Some(BarEvent::Prev);
        }
        if arrow_button(ui, false, "Next (Enter)") {
            event = Some(BarEvent::Next);
        }
        if close_button(ui).on_hover_text("Close (Esc)").clicked() {
            event = Some(BarEvent::Close);
        }
        keep_keys_on_click(ui, id);
    });
    if event == Some(BarEvent::Close) {
        bar.open = false;
    }
    bar.keys = (bar.open && ui.memory(|m| m.has_focus(id))).then_some(id);
    event
}

/// A chevron pointing up or down, drawn with lines. True when clicked.
fn arrow_button(ui: &mut Ui, up: bool, hover: &str) -> bool {
    let t = colors(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 4, t.bg_hover);
    }
    let c = rect.center();
    let d = if up { -2.5 } else { 2.5 };
    let stroke = Stroke::new(1.4, t.text_secondary);
    let tip = c + vec2(0.0, d);
    ui.painter().line_segment([c + vec2(-4.5, -d), tip], stroke);
    ui.painter().line_segment([tip, c + vec2(4.5, -d)], stroke);
    response
        .on_hover_text(hover)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::find::FindBar;
    use crate::testutil::{click, frame_at, ready_ctx, text_center};
    use egui::{Event, Key, Modifiers};

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// Frames of the bar alone: returns its event and the box's id.
    struct Bar {
        ctx: egui::Context,
        time: f64,
    }

    impl Bar {
        fn new() -> Self {
            let (ctx, _font) = ready_ctx();
            crate::theme::apply_style(&ctx, egui::ThemePreference::Dark);
            Self { ctx, time: 1.0 }
        }

        fn frame(
            &mut self,
            bar: &mut FindBar,
            events: Vec<Event>,
        ) -> (Option<BarEvent>, egui::Id, bool) {
            self.time += 0.1;
            let (mut event, mut id, mut esc_left) = (None, egui::Id::NULL, true);
            frame_at(&self.ctx, self.time, events, |ui| {
                id = ui.make_persistent_id(BOX_SALT);
                event = show(ui, bar, "");
                esc_left = ui.input(|i| i.key_pressed(Key::Escape));
            });
            (event, id, esc_left)
        }
    }

    #[test]
    fn keys_stay_with_whatever_has_the_keyboard_now() {
        // The bar had the keyboard when its terminal was hidden; back on screen, the
        // terminal has it. Enter is the terminal's.
        let (ctx, _font) = ready_ctx();
        let mut bar = FindBar::default();
        bar.open_now();
        let mut event = None;
        frame_at(&ctx, 1.0, vec![], |ui| {
            show(ui, &mut bar, "");
        });
        let terminal = egui::Id::unique("a terminal");
        ctx.memory_mut(|m| m.request_focus(terminal));
        let mut enter_left = false;
        frame_at(&ctx, 1.1, vec![key(Key::Enter, Modifiers::NONE)], |ui| {
            ui.interact(ui.max_rect(), terminal, egui::Sense::FOCUSABLE);
            event = take_keys(ui, &mut bar);
            enter_left = ui.input(|i| i.key_pressed(Key::Enter));
        });
        assert_eq!(event, None);
        assert!(
            enter_left,
            "Enter was used up by a bar without the keyboard"
        );
    }

    #[test]
    fn clicking_the_bar_buttons_keeps_the_keys_in_the_box() {
        let (ctx, _font) = ready_ctx();
        crate::theme::apply_style(&ctx, egui::ThemePreference::Dark);
        let mut bar = FindBar::default();
        bar.query = "needle".into();
        bar.open_now();
        let mut id = egui::Id::NULL;
        let shapes = frame_at(&ctx, 1.0, vec![], |ui| {
            id = ui.make_persistent_id(BOX_SALT);
            show(ui, &mut bar, "");
        });
        assert!(ctx.memory(|m| m.has_focus(id)));
        let aa = text_center(&shapes, "Aa").expect("Aa is drawn");
        click(&ctx, aa, |ui| {
            show(ui, &mut bar, "");
        });
        assert!(bar.match_case, "the click missed Aa");
        assert!(ctx.memory(|m| m.has_focus(id)), "the box lost the keys");
    }

    #[test]
    fn the_count_reads_like_3_of_12() {
        assert_eq!(count_text(Some(2), 12, false), "3 of 12");
        assert_eq!(count_text(Some(0), 10_000, true), "1 of 10,000+");
        assert_eq!(count_text(None, 0, false), "No results");
    }

    #[test]
    fn enter_and_shift_enter_step() {
        let mut h = Bar::new();
        let mut bar = FindBar::default();
        bar.query = "needle".into();
        bar.open_now();
        h.frame(&mut bar, vec![]);
        let (event, id, _) = h.frame(&mut bar, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(event, Some(BarEvent::Next));
        assert!(h.ctx.memory(|m| m.has_focus(id)));
        let (event, id, _) = h.frame(&mut bar, vec![key(Key::Enter, Modifiers::SHIFT)]);
        assert_eq!(event, Some(BarEvent::Prev));
        assert!(h.ctx.memory(|m| m.has_focus(id)));
    }

    #[test]
    fn esc_closes_the_bar_and_is_used_up() {
        let mut h = Bar::new();
        let mut bar = FindBar::default();
        bar.open_now();
        h.frame(&mut bar, vec![]);
        let (event, _, esc_left) = h.frame(&mut bar, vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(event, Some(BarEvent::Close));
        assert!(!bar.open);
        assert!(!esc_left, "Esc went on to whatever is drawn next");
    }

    #[test]
    fn opening_selects_the_last_query() {
        let mut h = Bar::new();
        let mut bar = FindBar::default();
        bar.query = "needle".into();
        bar.open_now();
        let (_, id, _) = h.frame(&mut bar, vec![]);
        let state = egui::text_edit::TextEditState::load(&h.ctx, id).expect("the box's state");
        let range = state.cursor.char_range().expect("a selection");
        let mut ends = [range.primary.index.0, range.secondary.index.0];
        ends.sort();
        assert_eq!(ends, [0, 6]);
    }
}
