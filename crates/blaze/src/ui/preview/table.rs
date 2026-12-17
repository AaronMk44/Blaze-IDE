//! CSV and TSV files as a table: a row-number column, a header that stays on top, and only
//! the rows in view drawn.

use std::borrow::Cow;
use std::ops::Range;
use std::path::Path;

use blaze_term::TermFont;
use egui::{
    Align, Color32, FontId, Id, Label, Layout, RichText, ScrollArea, Stroke, Ui, UiBuilder, vec2,
};
use egui_extras::{Column, TableBuilder};

use super::bar::{bar, switch};
use crate::files::load::Content;
use crate::files::project::OpenFile;
use crate::files::table::Table;
use crate::theme::*;
use crate::ui::editor::EditButton;
use crate::ui::files_panel::text_view;
use crate::ui::widgets::note;

/// Column widths come from this many rows at the top (the header included).
pub const SAMPLE_ROWS: usize = 200;
pub const MIN_COLUMN: f32 = 60.0;
pub const MAX_COLUMN: f32 = 320.0;
/// Space on each side of a cell's text.
const CELL_PAD: f32 = 8.0;

/// From the first SAMPLE_ROWS rows (header included), clamped to MIN..MAX.
pub fn column_widths(table: &Table, measure: impl Fn(&str) -> f32) -> Vec<f32> {
    let rows = table.rows().min(SAMPLE_ROWS);
    (0..table.columns())
        .map(|col| {
            (0..rows)
                .map(|row| measure(&cell_text(table.cell(row, col))))
                .fold(MIN_COLUMN, f32::max)
                .min(MAX_COLUMN)
        })
        .collect()
}

/// Characters of a cell laid out; the rest becomes "…".
pub const MAX_CELL_CHARS: usize = 1_000;

/// Column widths, worked out once per file version and character width.
#[derive(Clone, Default)]
struct Widths {
    key: Option<(u64, u32)>,
    columns: Vec<f32>,
}

impl Widths {
    fn get(
        &mut self,
        version: u64,
        char_w: f32,
        table: &Table,
        measure: impl Fn(&str) -> f32,
    ) -> &[f32] {
        let key = (version, char_w.to_bits());
        if self.key != Some(key) {
            self.columns = column_widths(table, measure);
            self.key = Some(key);
        }
        &self.columns
    }
}

/// The data columns that overlap `from..to` (x from the first data column's left edge).
fn visible_columns(widths: &[f32], from: f32, to: f32) -> Range<usize> {
    let mut left = 0.0;
    let mut start = widths.len();
    let mut end = widths.len();
    for (i, width) in widths.iter().enumerate() {
        let right = left + width;
        if start == widths.len() && right > from {
            start = i;
        }
        if left >= to {
            end = i;
            break;
        }
        left = right;
    }
    start..end.max(start)
}

/// A cell's text, cut to MAX_CELL_CHARS.
fn cell_text(text: &str) -> Cow<'_, str> {
    match text.char_indices().nth(MAX_CELL_CHARS) {
        Some((cut, _)) => Cow::Owned(format!("{}…", &text[..cut])),
        None => Cow::Borrowed(text),
    }
}

/// 1204 → "1,204".
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1,204 rows · 8 columns"; rows exclude the header; "1 row", "1 column".
pub fn table_bar_text(table: &Table) -> String {
    let rows = table.rows().saturating_sub(1);
    let columns = table.columns();
    let plural = |n: usize, word: &str| {
        if n == 1 {
            format!("1 {word}")
        } else {
            format!("{} {word}s", thousands(n))
        }
    };
    format!("{} · {}", plural(rows, "row"), plural(columns, "column"))
}

/// Draws `file`, whose content is a table.
pub fn show(ui: &mut Ui, path: &Path, file: &mut OpenFile, font: &TermFont, mut edit: EditButton) {
    let t = colors(ui);
    let version = file.version;
    let OpenFile {
        content,
        spans,
        preview,
        find,
        found,
        ..
    } = file;
    let Some(Content::Table { table, text }) = content.as_deref() else {
        return;
    };
    let (spans, view) = (spans.as_deref(), &mut preview.view);
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut tab = usize::from(view.show_source);
    bar(ui, &table_bar_text(table), |ui| {
        edit.show(ui, path);
        ui.add_space(8.0);
        switch(ui, &["Table", "Text"], &mut tab);
    });
    view.show_source = tab == 1;
    if view.show_source {
        let find = Some((find, found));
        return text_view(ui, path, text, spans, font, None, None, None, find);
    }
    if table.rows() == 0 {
        return note(ui, "This file is empty.");
    }

    let mono = mono_font(MONO_SIZE);
    let bold = FontId::new(MONO_SIZE, font.bold.clone());
    let (char_w, line_h) = ui
        .ctx()
        .fonts_mut(|f| (f.glyph_width(&mono, '0'), f.row_height(&mono)));
    let row_h = (line_h + 8.0).round();
    let widths_id = Id::unique(("table-widths", path));
    let mut widths: Widths = ui
        .data_mut(|d| d.remove_temp(widths_id))
        .unwrap_or_default();
    let columns = widths.get(version, char_w, table, |s| {
        s.chars().count() as f32 * char_w + 2.0 * CELL_PAD
    });
    let rows = table.rows() - 1;
    let number_w = thousands(rows).len() as f32 * char_w + 2.0 * CELL_PAD;

    ScrollArea::horizontal()
        .id_salt(("table-x", path))
        .auto_shrink(false)
        .show_viewport(ui, |ui, viewport| {
            // Only the columns in view are drawn; one blank column stands in for those to
            // the left and one for those to the right, so the width stays the same.
            let shown = visible_columns(
                columns,
                viewport.left() - number_w,
                viewport.right() - number_w,
            );
            let before: f32 = columns[..shown.start].iter().sum();
            let after: f32 = columns[shown.end..].iter().sum();

            // Columns touch; each cell pads its own text. Stripes a little lighter.
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.visuals_mut().faint_bg_color = t.bg_hover;
            let mut builder = TableBuilder::new(ui)
                .id_salt(("table", path))
                .striped(true)
                .resizable(false)
                .auto_shrink(false)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::exact(number_w));
            if before > 0.0 {
                builder = builder.column(Column::exact(before));
            }
            for width in &columns[shown.clone()] {
                builder = builder.column(Column::exact(*width).clip(true));
            }
            if after > 0.0 {
                builder = builder.column(Column::exact(after));
            }
            builder
                .header(row_h, |mut header| {
                    header.col(fill_header);
                    if before > 0.0 {
                        header.col(fill_header);
                    }
                    for col in shown.clone() {
                        header.col(|ui| {
                            fill_header(ui);
                            cell(ui, table.cell(0, col), bold.clone(), t.text);
                        });
                    }
                    if after > 0.0 {
                        header.col(fill_header);
                    }
                })
                .body(|body| {
                    body.rows(row_h, rows, |mut row| {
                        let r = row.index() + 1;
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                cell(ui, &thousands(r), mono.clone(), t.code_gutter);
                            });
                        });
                        if before > 0.0 {
                            row.col(|_| {});
                        }
                        for col in shown.clone() {
                            row.col(|ui| cell(ui, table.cell(r, col), mono.clone(), t.text));
                        }
                        if after > 0.0 {
                            row.col(|_| {});
                        }
                    });
                });
        });
    ui.data_mut(|d| d.insert_temp(widths_id, widths));
}

/// The header row's background, with a line under it.
fn fill_header(ui: &mut Ui) {
    let t = colors(ui);
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0, t.bg_panel_alt);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, t.border),
    );
}

/// One cell's text on one line with CELL_PAD each side, cut with "…"; hovering a cut cell
/// shows all of it.
fn cell(ui: &mut Ui, text: &str, font: FontId, color: Color32) {
    let rect = ui.max_rect().shrink2(vec2(CELL_PAD, 0.0));
    let layout = *ui.layout();
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), |ui| {
        let text = cell_text(text).into_owned();
        ui.add(Label::new(RichText::new(text).font(font).color(color)).truncate());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(s: &str) -> f32 {
        s.len() as f32 * 10.0
    }

    #[test]
    fn columns_are_as_wide_as_their_text_within_limits() {
        let long = "x".repeat(100);
        let raw = format!("ab,abcdefghij,{long}\n1,2,3\n");
        let table = Table::parse(&raw, b',');
        assert_eq!(column_widths(&table, measure), vec![60.0, 100.0, 320.0]);
    }

    #[test]
    fn only_the_first_rows_set_the_width() {
        let mut raw = String::from("a\n");
        for _ in 0..SAMPLE_ROWS {
            raw.push_str("b\n");
        }
        raw.push_str(&"x".repeat(20));
        let table = Table::parse(&raw, b',');
        assert_eq!(column_widths(&table, measure), vec![MIN_COLUMN]);
    }

    #[test]
    fn only_the_columns_in_view_are_drawn() {
        let widths = [100.0; 50];
        assert_eq!(visible_columns(&widths, 250.0, 520.0), 2..6);
        assert_eq!(visible_columns(&widths, -40.0, 99.0), 0..1);
        assert_eq!(visible_columns(&widths, 4950.0, 9000.0), 49..50);
        assert_eq!(visible_columns(&[], 0.0, 100.0), 0..0);
    }

    #[test]
    fn a_huge_cell_is_cut_before_it_is_laid_out() {
        let huge = "x".repeat(50_000);
        let cut = cell_text(&huge);
        assert_eq!(cut.chars().count(), MAX_CELL_CHARS + 1);
        assert!(cut.ends_with('…'));
        assert_eq!(cell_text("short"), "short");
    }

    #[test]
    fn widths_are_measured_on_cut_text() {
        let raw = format!("{}\n", "x".repeat(50_000));
        let table = Table::parse(&raw, b',');
        let widths = column_widths(&table, |s| {
            assert!(s.chars().count() <= MAX_CELL_CHARS + 1, "measured whole");
            measure(s)
        });
        assert_eq!(widths, vec![MAX_COLUMN]);
    }

    #[test]
    fn widths_are_worked_out_once_per_version() {
        let table = Table::parse("a,b\n1,2\n", b',');
        let calls = std::cell::Cell::new(0);
        let counting = |s: &str| {
            calls.set(calls.get() + 1);
            measure(s)
        };
        let mut widths = Widths::default();
        widths.get(1, 8.0, &table, counting);
        let first = calls.get();
        widths.get(1, 8.0, &table, counting);
        assert_eq!(calls.get(), first, "measured again for the same version");
        widths.get(2, 8.0, &table, counting);
        assert!(calls.get() > first, "not measured for a new version");
    }

    #[test]
    fn a_very_wide_table_only_draws_the_columns_in_view() {
        let t = crate::testutil::TempDir::new("wide-csv");
        let path = t.path().join("wide.csv");
        let header: Vec<String> = (0..2000).map(|c| format!("c{c}")).collect();
        let row: Vec<String> = (0..2000).map(|c| c.to_string()).collect();
        let huge = "y".repeat(100_000);
        let raw = format!("{}\n{}\n{huge}\n", header.join(","), row.join(","));
        std::fs::write(&path, raw).unwrap();
        let content = crate::files::load::load(&path);
        assert!(matches!(content, Content::Table { .. }), "not a table");
        let mut file = OpenFile {
            version: 1,
            content: Some(std::sync::Arc::new(content)),
            spans: None,
            preview: Default::default(),
            goto_line: None,
            mark: None,
            pick: Default::default(),
            ..Default::default()
        };

        let ctx = egui::Context::default();
        let font = crate::theme::install_fonts(&ctx);
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        ctx.run_ui(input(), |_| {}).textures_delta.clear();
        for _ in 0..2 {
            let mut output = ctx.run_ui(input(), |ui| {
                let mut actions = Vec::new();
                let edit = EditButton::new(&file, None, &mut actions);
                show(ui, &path, &mut file, &font, edit);
            });
            output.textures_delta.clear();
            let texts: Vec<String> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
            assert!(texts.iter().any(|t| t == "c0"), "{texts:?}");
            assert!(
                output.shapes.len() < 600,
                "{} shapes painted",
                output.shapes.len()
            );
        }
    }

    #[test]
    fn thousands_get_commas() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1204), "1,204");
        assert_eq!(thousands(1_000_000), "1,000,000");
    }

    #[test]
    fn table_bar_counts_rows_without_the_header() {
        let table = Table::parse("a,b\n1,2\n3,4\n", b',');
        assert_eq!(table_bar_text(&table), "2 rows · 2 columns");
        let table = Table::parse("a\n1\n", b',');
        assert_eq!(table_bar_text(&table), "1 row · 1 column");
    }

    #[test]
    fn a_header_only_table_has_zero_rows() {
        let table = Table::parse("a,b,c\n", b',');
        assert_eq!(table_bar_text(&table), "0 rows · 3 columns");
    }
}
