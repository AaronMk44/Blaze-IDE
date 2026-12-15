//! The Search tab (Ctrl+Shift+F): a search box with its toggles, and the matches grouped by
//! file. Clicking a match opens the file at its line.

use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, Color32, CursorIcon, Frame, Key, Margin, Modifiers, RichText, ScrollArea, Sense,
    TextEdit, Ui, pos2, vec2,
};

use crate::app::Action;
use crate::files::listing::from_relative;
use crate::files::search::SearchPanel;
use crate::theme::*;
use crate::ui::files_panel::chevron;
use crate::ui::widgets::{keep_keys_on_click, select_all, toggle_button};
use crate::workers::search::{FileHits, LineHit};

const ROW_H: f32 = 24.0;
/// Room for the line numbers, left of each match.
const GUTTER: f32 = 56.0;

/// A row of the results: a file, or one of its lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    File(usize),
    /// (file, line) indexes into the results.
    Line(usize, usize),
}

/// The rows to draw: each file, then its lines unless it is folded.
pub(crate) fn rows(results: &[FileHits], folded: &HashSet<String>) -> Vec<Row> {
    let mut rows = Vec::new();
    for (f, file) in results.iter().enumerate() {
        rows.push(Row::File(f));
        if !folded.contains(&file.path) {
            rows.extend((0..file.lines.len()).map(|l| Row::Line(f, l)));
        }
    }
    rows
}

pub fn show(ui: &mut Ui, root: &Path, panel: &mut SearchPanel, actions: &mut Vec<Action>) {
    let t = colors(ui);
    Frame::new()
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
            ui.horizontal(|ui| {
                let id = ui.make_persistent_id("search_files_box");
                // Enter searches now; Esc only gives the keys back. Both are used up here,
                // before any terminal (drawn later) could read them. egui lets go of the
                // keyboard on Esc before anything is drawn, so "had it last frame" counts.
                if panel.keys && ui.memory(|m| m.focused().is_none_or(|f| f == id)) {
                    ui.input_mut(|i| {
                        if i.consume_key(Modifiers::NONE, Key::Enter) {
                            panel.search_now(Instant::now());
                        }
                        i.consume_key(Modifiers::NONE, Key::Escape);
                    });
                }
                let width = (ui.available_width() - 3.0 * 30.0).max(80.0);
                let output = TextEdit::singleline(&mut panel.query)
                    .id(id)
                    .font(mono_font(MONO_SIZE))
                    .hint_text(RichText::new("Search files").color(t.text_faint))
                    .text_color(t.text)
                    .background_color(t.bg_input)
                    .margin(Margin::symmetric(10, 6))
                    .desired_width(width)
                    .show(ui);
                let mut changed = output.response.changed();
                if panel.focus {
                    panel.focus = false;
                    output.response.request_focus();
                    select_all(ui, output.response.id, output.state, &panel.query);
                }
                let opts = &mut panel.opts;
                changed |= toggle_button(ui, "Aa", "Match case", &mut opts.match_case);
                changed |= toggle_button(ui, "ab", "Whole word", &mut opts.whole_word);
                changed |= toggle_button(ui, ".*", "Regular expression", &mut opts.regex);
                if changed {
                    panel.edited(Instant::now());
                }
                keep_keys_on_click(ui, id);
                panel.keys = ui.memory(|m| m.has_focus(id));
            });
            let (text, color) = match &panel.error {
                Some(e) => (e.clone(), t.error),
                None => (panel.summary(), t.text_muted),
            };
            if !text.is_empty() {
                ui.label(RichText::new(text).size(SMALL_SIZE).color(color));
            }
        });

    let SearchPanel {
        results, folded, ..
    } = panel;
    let rows = rows(results, folded);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical()
        .id_salt("search_results")
        .auto_shrink(false)
        .show_rows(ui, ROW_H, rows.len(), |ui, range| {
            for &row in &rows[range] {
                match row {
                    Row::File(f) => {
                        let file = &results[f];
                        let open = !folded.contains(&file.path);
                        if file_row(ui, file, open).clicked() && !folded.remove(&file.path) {
                            folded.insert(file.path.clone());
                        }
                    }
                    Row::Line(f, l) => {
                        let file = &results[f];
                        let hit = &file.lines[l];
                        if line_row(ui, hit).clicked() {
                            let path = from_relative(root, &file.path);
                            actions.push(Action::OpenFileAt(path, Some(hit.line)));
                        }
                    }
                }
            }
        });
}

/// A file's row: chevron, path and how many matches it has. Click to fold.
fn file_row(ui: &mut Ui, file: &FileHits, open: bool) -> egui::Response {
    let t = colors(ui);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(rect, 0.0, t.bg_hover);
    }
    chevron(&painter, pos2(rect.left() + 18.0, rect.center().y), open, t);
    let path = painter.text(
        pos2(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        &file.path,
        mono_font(MONO_SIZE),
        t.text,
    );
    painter.text(
        pos2(path.right() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        file.count().to_string(),
        ui_font(SMALL_SIZE),
        t.text_muted,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A matching line: its number, then the line with the matches marked. Click to open.
fn line_row(ui: &mut Ui, hit: &LineHit) -> egui::Response {
    let t = colors(ui);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(rect, 0.0, t.bg_hover);
    }
    painter.text(
        pos2(rect.left() + GUTTER - 10.0, rect.center().y),
        Align2::RIGHT_CENTER,
        hit.line.to_string(),
        mono_font(MONO_SIZE),
        t.code_gutter,
    );
    let job = marked(&hit.text, &hit.ranges, t.find_match, t.text);
    let galley = painter.layout_job(job);
    let at = pos2(
        rect.left() + GUTTER,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(at, galley, t.text);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// `text` in the code font, with each of `ranges` on a `mark` background.
fn marked(text: &str, ranges: &[Range<usize>], mark: Color32, color: Color32) -> LayoutJob {
    let plain = TextFormat {
        font_id: mono_font(MONO_SIZE),
        color,
        ..Default::default()
    };
    let found = TextFormat {
        background: mark,
        ..plain.clone()
    };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for r in ranges {
        let fits = at <= r.start
            && r.start < r.end
            && r.end <= text.len()
            && text.is_char_boundary(r.start)
            && text.is_char_boundary(r.end);
        if !fits {
            continue;
        }
        job.append(&text[at..r.start], 0.0, plain.clone());
        job.append(&text[r.clone()], 0.0, found.clone());
        at = r.end;
    }
    job.append(&text[at..], 0.0, plain);
    job
}

#[cfg(test)]
// One match in a line is the usual case here, not a mistaken range.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::testutil::{click, frame_at, has_text_color, ready_ctx, text_center};
    use crate::workers::search::{FileHits, LineHit};
    use std::collections::HashSet;
    use std::path::PathBuf;

    fn file(path: &str, lines: &[(u32, &str)]) -> FileHits {
        FileHits {
            path: path.into(),
            lines: lines
                .iter()
                .map(|&(line, text)| LineHit {
                    line,
                    text: text.into(),
                    ranges: vec![0..1],
                    count: 1,
                })
                .collect(),
        }
    }

    /// A panel whose box takes the keyboard on its first frame.
    fn typing_in(query: &str) -> SearchPanel {
        let mut panel = SearchPanel::default();
        panel.query = query.into();
        panel.focus = true;
        panel
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn clicking_a_toggle_keeps_the_keys_in_the_box() {
        let (ctx, _font) = ready_ctx();
        crate::theme::apply_style(&ctx, egui::ThemePreference::Dark);
        let root = PathBuf::from("/proj");
        let mut panel = typing_in("needle");
        let mut actions = Vec::new();
        let shapes = frame_at(&ctx, 1.0, vec![], |ui| {
            show(ui, &root, &mut panel, &mut actions)
        });
        assert!(ctx.memory(|m| m.focused()).is_some());
        let aa = text_center(&shapes, "Aa").expect("Aa is drawn");
        click(&ctx, aa, |ui| show(ui, &root, &mut panel, &mut actions));
        assert!(panel.opts.match_case, "the click missed Aa");
        assert!(
            ctx.memory(|m| m.focused()).is_some(),
            "the box lost the keys"
        );
    }

    #[test]
    fn enter_in_the_box_searches_now_and_is_used_up() {
        let (ctx, _font) = ready_ctx();
        let root = PathBuf::from("no-such-folder-for-this-test");
        let mut panel = typing_in("needle");
        let mut actions = Vec::new();
        let mut left = true;
        let mut frame = |time, events, panel: &mut SearchPanel| {
            frame_at(&ctx, time, events, |ui| {
                show(ui, &root, panel, &mut actions);
                left = ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
            left
        };
        frame(1.0, vec![], &mut panel);
        assert!(
            !frame(1.1, vec![key(egui::Key::Enter)], &mut panel),
            "Enter went on"
        );
        assert!(
            ctx.memory(|m| m.focused()).is_some(),
            "Enter took the keys from the box"
        );
        assert_eq!(panel.tick(&root, Instant::now(), &ctx), None);
        assert!(panel.searching, "the search didn't start at once");
    }

    #[test]
    fn esc_in_the_box_is_used_up() {
        let (ctx, _font) = ready_ctx();
        let root = PathBuf::from("/proj");
        let mut panel = typing_in("needle");
        let mut actions = Vec::new();
        let mut left = true;
        frame_at(&ctx, 1.0, vec![], |ui| {
            show(ui, &root, &mut panel, &mut actions)
        });
        frame_at(&ctx, 1.1, vec![key(egui::Key::Escape)], |ui| {
            show(ui, &root, &mut panel, &mut actions);
            left = ui.input(|i| i.key_pressed(egui::Key::Escape));
        });
        assert!(!left, "Esc went on to whatever is drawn next");
    }

    #[test]
    fn folded_files_hide_their_lines() {
        let results = [
            file("a.rs", &[(1, "x"), (2, "x")]),
            file("b.rs", &[(5, "x")]),
        ];
        let folded: HashSet<String> = ["a.rs".to_owned()].into();
        assert_eq!(
            rows(&results, &folded),
            [Row::File(0), Row::File(1), Row::Line(1, 0)]
        );
        assert_eq!(rows(&results, &HashSet::new()).len(), 5);
    }

    #[test]
    fn clicking_a_match_opens_the_file_at_its_line() {
        let (ctx, _font) = ready_ctx();
        crate::theme::apply_style(&ctx, egui::ThemePreference::Dark);
        let root = PathBuf::from(if cfg!(windows) { r"C:\proj" } else { "/proj" });
        let mut panel = SearchPanel::default();
        panel.query = "needle".into();
        panel.total = 1;
        panel.results = vec![FileHits {
            path: "src/a.rs".into(),
            lines: vec![LineHit {
                line: 7,
                text: "let needle = 1;".into(),
                ranges: vec![4..10],
                count: 1,
            }],
        }];
        let mut actions = Vec::new();
        let shapes = frame_at(&ctx, 1.0, vec![], |ui| {
            show(ui, &root, &mut panel, &mut actions)
        });
        let at = text_center(&shapes, "let needle = 1;").expect("the match is drawn");
        click(&ctx, at, |ui| show(ui, &root, &mut panel, &mut actions));
        let want = crate::files::listing::from_relative(&root, "src/a.rs");
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::OpenFileAt(p, Some(7)) if *p == want)),
            "no OpenFileAt"
        );
    }

    #[test]
    fn a_bad_pattern_is_drawn_in_the_error_colour() {
        let mut panel = SearchPanel::default();
        panel.query = "(".into();
        panel.error = Some("unclosed group".into());
        let root = PathBuf::from("/proj");
        let mut actions = Vec::new();
        let shapes = crate::testutil::shapes(egui::ThemePreference::Dark, |ui| {
            show(ui, &root, &mut panel, &mut actions)
        });
        assert!(has_text_color(&shapes, crate::theme::DARK.error));
    }
}
