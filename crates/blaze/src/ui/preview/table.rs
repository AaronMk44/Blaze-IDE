//! CSV and TSV files as a table: a row-number column, a header that stays on top, and only
//! the rows in view drawn.

use std::path::Path;

use blaze_term::TermFont;
use egui::{
    Align, Color32, FontId, Label, Layout, RichText, ScrollArea, Stroke, Ui, UiBuilder, vec2,
};
use egui_extras::{Column, TableBuilder};

use super::bar::{bar, switch};
use crate::files::highlight::Span;
use crate::files::load::TextFile;
use crate::files::table::Table;
use crate::preview::state::ViewChoices;
use crate::theme::*;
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
                .map(|row| measure(table.cell(row, col)))
                .fold(MIN_COLUMN, f32::max)
                .min(MAX_COLUMN)
        })
        .collect()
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

pub fn show(
    ui: &mut Ui,
    path: &Path,
    table: &Table,
    text: &TextFile,
    spans: Option<&Vec<Vec<Span>>>,
    view: &mut ViewChoices,
    font: &TermFont,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut tab = usize::from(view.show_source);
    bar(ui, &table_bar_text(table), |ui| {
        switch(ui, &["Table", "Text"], &mut tab);
    });
    view.show_source = tab == 1;
    if view.show_source {
        return text_view(ui, path, text, spans, font);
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
    let widths = column_widths(table, |s| {
        s.chars().count() as f32 * char_w + 2.0 * CELL_PAD
    });
    let rows = table.rows() - 1;
    let number_w = thousands(rows).len() as f32 * char_w + 2.0 * CELL_PAD;

    ScrollArea::horizontal()
        .id_salt(("table-x", path))
        .auto_shrink(false)
        .show(ui, |ui| {
            // Columns touch; each cell pads its own text. Stripes a little lighter.
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.visuals_mut().faint_bg_color = BG_HOVER;
            let mut builder = TableBuilder::new(ui)
                .id_salt(("table", path))
                .striped(true)
                .resizable(false)
                .auto_shrink(false)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::exact(number_w));
            for width in &widths {
                builder = builder.column(Column::exact(*width).clip(true));
            }
            builder
                .header(row_h, |mut header| {
                    header.col(fill_header);
                    for col in 0..table.columns() {
                        header.col(|ui| {
                            fill_header(ui);
                            cell(ui, table.cell(0, col), bold.clone(), TEXT);
                        });
                    }
                })
                .body(|body| {
                    body.rows(row_h, rows, |mut row| {
                        let r = row.index() + 1;
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                cell(ui, &thousands(r), mono.clone(), CODE_GUTTER);
                            });
                        });
                        for col in 0..table.columns() {
                            row.col(|ui| cell(ui, table.cell(r, col), mono.clone(), TEXT));
                        }
                    });
                });
        });
}

/// The header row's background, with a line under it.
fn fill_header(ui: &mut Ui) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0, BG_PANEL_ALT);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, BORDER),
    );
}

/// One cell's text on one line with CELL_PAD each side, cut with "…"; hovering a cut cell
/// shows all of it.
fn cell(ui: &mut Ui, text: &str, font: FontId, color: Color32) {
    let rect = ui.max_rect().shrink2(vec2(CELL_PAD, 0.0));
    let layout = *ui.layout();
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), |ui| {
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
