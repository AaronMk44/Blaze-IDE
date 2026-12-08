//! The Diff tab: one file's changes, in one column.

use egui::{
    Align, Align2, Frame, Label, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    TextWrapMode, Ui, pos2, vec2,
};

use crate::git::command::DiffOf;
use crate::git::parse::{Diff, LineKind};
use crate::git::state::ShownDiff;
use crate::theme::*;
use crate::ui::widgets::{divider, note};

/// Characters drawn per line (the rest of a minified line isn't useful to draw).
const MAX_DRAW_CHARS: usize = 2000;

pub fn show(ui: &mut Ui, shown: Option<&ShownDiff>) {
    let Some(shown) = shown else {
        return note(ui, "Click a file in the Git tab to see its changes here.");
    };
    let t = colors(ui);
    let renamed = match &shown.diff {
        Some(Ok(diff)) => diff.renamed_from.as_deref(),
        _ => None,
    };
    Frame::new()
        .inner_margin(Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(&shown.heading)
                        .font(strong_font(UI_SIZE))
                        .color(t.text_secondary),
                );
                if let Some(old) = renamed {
                    ui.label(
                        RichText::new(format!("{old} → {}", path_of(&shown.of)))
                            .font(mono_font(MONO_SIZE))
                            .color(t.text_muted),
                    );
                }
            });
        });
    divider(ui);
    match &shown.diff {
        None => note(ui, "Loading…"),
        Some(Err(why)) => note(ui, &format!("Couldn't show this change: {why}")),
        Some(Ok(diff)) if diff.binary => note(ui, "Binary file changed"),
        Some(Ok(diff)) if diff.lines.is_empty() => note(ui, "No changes left in this file."),
        Some(Ok(diff)) => lines(ui, diff, &shown.of),
    }
}

fn path_of(of: &DiffOf) -> &str {
    match of {
        DiffOf::Unstaged(path) | DiffOf::Staged(path) | DiffOf::Untracked(path) => path,
        DiffOf::InCommit { path, .. } => path,
    }
}

/// The diff's lines: old and new line numbers, then − or +, then the text.
fn lines(ui: &mut Ui, diff: &Diff, of: &DiffOf) {
    let t = colors(ui);
    let mono = mono_font(MONO_SIZE);
    let (char_w, line_h) = ui
        .ctx()
        .fonts_mut(|f| (f.glyph_width(&mono, '0'), f.row_height(&mono)));
    let row_h = (line_h + 5.0).round();
    let biggest = diff
        .lines
        .iter()
        .filter_map(|l| l.old.max(l.new))
        .max()
        .unwrap_or(0);
    let number_w = biggest.to_string().len().max(2) as f32 * char_w;
    let old_right = 12.0 + number_w;
    let new_right = old_right + 10.0 + number_w;
    let marker_x = new_right + 12.0;
    let text_x = marker_x + char_w + 10.0;
    let longest = diff
        .lines
        .iter()
        .map(|l| l.text.chars().count().min(MAX_DRAW_CHARS))
        .max()
        .unwrap_or(0);
    let text_w = longest as f32 * char_w + 24.0;
    let rows = diff.lines.len() + usize::from(diff.cut);

    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::both()
        .id_salt(("git_diff", of))
        .auto_shrink(false)
        .show_rows(ui, row_h, rows, |ui, range| {
            let width = (text_x + text_w).max(ui.available_width());
            ui.set_min_width(width);
            for i in range {
                let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                let y = rect.center().y;
                let painter = ui.painter().clone();
                let Some(line) = diff.lines.get(i) else {
                    // MAX_DIFF_LINES, written out.
                    painter.text(
                        pos2(rect.left() + text_x, y),
                        Align2::LEFT_CENTER,
                        "Stopped after 20,000 lines.",
                        ui_font(SMALL_SIZE),
                        t.text_faint,
                    );
                    continue;
                };
                let (fill, marker, marker_color) = match line.kind {
                    LineKind::Hunk => {
                        // A faint line where a changed part starts, with git's hint after it.
                        painter.line_segment(
                            [pos2(rect.left(), y), pos2(rect.left() + text_x - 8.0, y)],
                            Stroke::new(1.0, t.border),
                        );
                        let hint = cut(&line.text);
                        painter.text(
                            pos2(rect.left() + text_x, y),
                            Align2::LEFT_CENTER,
                            hint,
                            mono.clone(),
                            t.text_faint,
                        );
                        continue;
                    }
                    LineKind::Context => (None, "", t.text_faint),
                    LineKind::Added => (Some(t.running.gamma_multiply(0.15)), "+", t.running),
                    LineKind::Removed => (Some(t.error.gamma_multiply(0.15)), "−", t.error),
                };
                if let Some(fill) = fill {
                    painter.rect_filled(rect, 0.0, fill);
                }
                for (number, right) in [(line.old, old_right), (line.new, new_right)] {
                    if let Some(n) = number {
                        painter.text(
                            pos2(rect.left() + right, y),
                            Align2::RIGHT_CENTER,
                            n.to_string(),
                            mono.clone(),
                            t.code_gutter,
                        );
                    }
                }
                if !marker.is_empty() {
                    painter.text(
                        pos2(rect.left() + marker_x, y),
                        Align2::LEFT_CENTER,
                        marker,
                        mono.clone(),
                        marker_color,
                    );
                }
                let text = Rect::from_min_max(pos2(rect.left() + text_x, rect.top()), rect.max);
                let layout = Layout::left_to_right(Align::Center);
                ui.scope_builder(egui::UiBuilder::new().max_rect(text).layout(layout), |ui| {
                    ui.add(
                        Label::new(
                            RichText::new(cut(&line.text))
                                .font(mono.clone())
                                .color(t.text),
                        )
                        .wrap_mode(TextWrapMode::Extend)
                        .selectable(true),
                    );
                });
            }
        });
}

/// At most `MAX_DRAW_CHARS` characters of a line.
fn cut(text: &str) -> &str {
    match text.char_indices().nth(MAX_DRAW_CHARS) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::command::DiffOf;
    use crate::git::parse::{Diff, DiffLine, LineKind};
    use crate::testutil::{has_fill, shapes};
    use crate::theme::{DARK, LIGHT};

    fn texts(shapes: &[egui::Shape]) -> Vec<String> {
        let mut out = Vec::new();
        for shape in shapes {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(inner) => out.extend(texts(inner)),
                _ => {}
            }
        }
        out
    }

    fn line(kind: LineKind, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
        DiffLine {
            kind,
            old,
            new,
            text: text.into(),
        }
    }

    fn shown(diff: Diff) -> ShownDiff {
        ShownDiff {
            of: DiffOf::Staged("src/login.rs".into()),
            heading: "Staged changes".into(),
            ticket: 1,
            diff: Some(Ok(diff)),
        }
    }

    fn small_diff() -> Diff {
        Diff {
            lines: vec![
                line(LineKind::Hunk, None, None, "fn login() {"),
                line(LineKind::Context, Some(12), Some(12), "fn login() {"),
                line(
                    LineKind::Removed,
                    Some(13),
                    None,
                    "    let url = \"/home\";",
                ),
                line(LineKind::Added, None, Some(13), "    let url = next_url();"),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn added_and_removed_lines_are_green_and_red() {
        let s = shown(small_diff());
        for (preference, t) in [
            (egui::ThemePreference::Dark, &DARK),
            (egui::ThemePreference::Light, &LIGHT),
        ] {
            let painted = shapes(preference, |ui| show(ui, Some(&s)));
            assert!(has_fill(&painted, t.running.gamma_multiply(0.15)), "added");
            assert!(has_fill(&painted, t.error.gamma_multiply(0.15)), "removed");
            let texts = texts(&painted);
            for want in ["12", "13", "−", "+", "    let url = next_url();"] {
                assert!(texts.iter().any(|t| t == want), "{want} in {texts:?}");
            }
        }
    }

    #[test]
    fn binary_and_cut_diffs_say_so() {
        let binary = shown(Diff {
            binary: true,
            ..Default::default()
        });
        let painted = shapes(egui::ThemePreference::Dark, |ui| show(ui, Some(&binary)));
        assert!(texts(&painted).contains(&"Binary file changed".to_owned()));

        let mut cut = small_diff();
        cut.cut = true;
        let cut = shown(cut);
        let painted = shapes(egui::ThemePreference::Dark, |ui| show(ui, Some(&cut)));
        assert!(texts(&painted).contains(&"Stopped after 20,000 lines.".to_owned()));
    }

    #[test]
    fn the_heading_says_what_is_shown() {
        let mut renamed = small_diff();
        renamed.renamed_from = Some("src/old_login.rs".into());
        let s = shown(renamed);
        let painted = texts(&shapes(egui::ThemePreference::Dark, |ui| {
            show(ui, Some(&s))
        }));
        assert!(
            painted.contains(&"Staged changes".to_owned()),
            "{painted:?}"
        );
        assert!(painted.contains(&"src/old_login.rs → src/login.rs".to_owned()));

        let painted = texts(&shapes(egui::ThemePreference::Dark, |ui| show(ui, None)));
        assert!(
            painted.contains(&"Click a file in the Git tab to see its changes here.".to_owned())
        );
    }
}
