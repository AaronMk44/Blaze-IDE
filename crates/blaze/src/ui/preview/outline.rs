//! Word and PowerPoint files as a readable outline: headings, paragraphs, lists, tables and
//! pictures in one centered column; slides as cards.

use std::path::Path;
use std::time::Instant;

use blaze_term::TermFont;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Color32, CornerRadius, FontId, Frame, Id, Label, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use super::bar::bar;
use super::table::thousands;
use crate::files::project::OpenFile;
use crate::preview::outline::{Block, Outline, Run, Slide};
use crate::preview::protocol::{Info, Job};
use crate::preview::state::{PreviewState, Shot};
use crate::preview::{PreviewKind, STEPS, preview_kind, size_step};
use crate::theme::*;
use crate::ui::widgets::note;
use crate::workers::preview::Want;

/// The text column is at most this wide, centered in the tab.
pub const COLUMN: f32 = 720.0;
const BODY_SIZE: f32 = UI_SIZE;
/// Indent per list level.
const LIST_INDENT: f32 = 18.0;
const CELL_PAD: Vec2 = vec2(8.0, 5.0);

/// "Word · 2,340 words · outline view" / "PowerPoint · 14 slides · outline view".
pub fn outline_bar_text(outline: &Outline) -> String {
    let count = |n: usize, word: &str| {
        if n == 1 {
            format!("1 {word}")
        } else {
            format!("{} {word}s", thousands(n))
        }
    };
    match outline {
        Outline::Document(_) => format!(
            "Word · {} · outline view",
            count(outline.word_count(), "word")
        ),
        Outline::Slides(slides) => {
            format!(
                "PowerPoint · {} · outline view",
                count(slides.len(), "slide")
            )
        }
    }
}

/// Heading text size by level: 1 → 20, 2 → 17, 3 → 15, deeper → 13 (all bold).
pub fn heading_size(level: u8) -> f32 {
    match level {
        0 | 1 => 20.0,
        2 => 17.0,
        3 => 15.0,
        _ => 13.0,
    }
}

pub fn show(
    ui: &mut Ui,
    path: &Path,
    file: &mut OpenFile,
    wants: &mut Vec<Want>,
    _font: &TermFont,
) {
    let version = file.version;
    let kind = match preview_kind(path) {
        Some(PreviewKind::Slides) => PreviewKind::Slides,
        _ => PreviewKind::Word,
    };
    file.preview.seen(Instant::now());
    let state = &file.preview;
    if state.wants_info(version) {
        wants.push(Want {
            path: path.to_path_buf(),
            version,
            kind,
            job: Job::Inspect,
        });
    }
    if let Some(message) = state.failed(version) {
        return note(ui, message);
    }
    let Some((info_version, Info::Outline(outline))) = &state.info else {
        return note(ui, "Loading preview…");
    };
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    bar(ui, &outline_bar_text(outline), |_| {});
    match outline {
        Outline::Document(blocks) if blocks.is_empty() => {
            return note(ui, "This document has no text.");
        }
        Outline::Slides(slides) if slides.is_empty() => {
            return note(ui, "This presentation has no slides.");
        }
        _ => {}
    }

    let mut draw = Drawer {
        path,
        version,
        kind,
        state,
        wants,
        ask: *info_version == version,
        ppp: ui.ctx().pixels_per_point(),
        near: Vec::new(),
    };
    ScrollArea::vertical()
        .id_salt(Id::unique(("preview-outline", path)))
        .auto_shrink(false)
        .show(ui, |ui| {
            let room = ui.available_width();
            let width = (room - 32.0).clamp(80.0, COLUMN);
            let side = ((room - width) / 2.0).max(0.0);
            ui.add_space(16.0);
            ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    match outline {
                        Outline::Document(blocks) => draw.blocks(ui, blocks, TEXT),
                        Outline::Slides(slides) => {
                            for (i, slide) in slides.iter().enumerate() {
                                draw.slide(ui, i, slide);
                            }
                        }
                    }
                });
            });
            ui.add_space(24.0);
        });

    // Keep only the pictures in or near the view.
    let near = draw.near;
    file.preview
        .pictures
        .retain(|shot, _| !matches!(shot, Shot::Embedded(e) if !near.contains(e)));
}

/// Draws blocks and collects the pictures to ask for.
struct Drawer<'a> {
    path: &'a Path,
    version: u64,
    kind: PreviewKind,
    state: &'a PreviewState,
    wants: &'a mut Vec<Want>,
    /// The info is for the current version, so pictures can be asked for.
    ask: bool,
    ppp: f32,
    /// Pictures in or near the view this frame.
    near: Vec<String>,
}

impl Drawer<'_> {
    fn blocks(&mut self, ui: &mut Ui, blocks: &[Block], color: Color32) {
        for block in blocks {
            self.block(ui, block, color);
        }
    }

    fn block(&mut self, ui: &mut Ui, block: &Block, color: Color32) {
        match block {
            Block::Heading { level, runs } => {
                ui.add_space(10.0);
                paragraph(ui, runs, heading_size(*level), true, color, None);
                ui.add_space(6.0);
            }
            Block::Paragraph { runs, list_level } => {
                paragraph(ui, runs, BODY_SIZE, false, color, *list_level);
                ui.add_space(6.0);
            }
            Block::Table { rows } => {
                ui.add_space(2.0);
                table(ui, rows);
                ui.add_space(10.0);
            }
            Block::Picture { entry, size_pt } => {
                ui.add_space(2.0);
                self.picture(ui, entry, *size_pt);
                ui.add_space(10.0);
            }
            Block::Placeholder(text) => {
                ui.label(RichText::new(text).size(BODY_SIZE).color(TEXT_FAINT));
                ui.add_space(6.0);
            }
        }
    }

    fn slide(&mut self, ui: &mut Ui, index: usize, slide: &Slide) {
        Frame::new()
            .fill(BG_PANEL_ALT)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(RADIUS))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!("Slide {}", index + 1))
                        .size(SMALL_SIZE)
                        .color(TEXT_FAINT),
                );
                ui.add_space(8.0);
                if slide.title.iter().any(|r| !r.text.trim().is_empty()) {
                    paragraph(ui, &slide.title, heading_size(2), true, TEXT, None);
                    ui.add_space(10.0);
                }
                self.blocks(ui, &slide.body, TEXT);
                if !slide.notes.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Notes").size(SMALL_SIZE).color(TEXT_FAINT));
                        let rest = ui.available_rect_before_wrap();
                        ui.painter().hline(
                            rest.left() + 8.0..=rest.right(),
                            rest.center().y,
                            Stroke::new(1.0, BORDER),
                        );
                    });
                    ui.add_space(8.0);
                    self.blocks(ui, &slide.notes, TEXT_MUTED);
                }
            });
        ui.add_space(12.0);
    }

    /// The picture once drawn; a box of its shape until then; "[picture]" if it failed.
    fn picture(&mut self, ui: &mut Ui, entry: &str, size_pt: Option<[f32; 2]>) {
        let shot = Shot::Embedded(entry.to_string());
        if self
            .state
            .shot_errors
            .get(&shot)
            .is_some_and(|(v, _)| *v == self.version)
        {
            ui.label(RichText::new("[picture]").size(BODY_SIZE).color(TEXT_FAINT));
            return;
        }
        let shown = self.state.pictures.get(&shot);
        let room = ui.available_width();
        let (width, aspect) = match size_pt {
            Some([w, h]) if w > 0.0 && h > 0.0 => (w.min(room), h / w),
            _ => {
                let aspect = shown.map_or(9.0 / 16.0, |s| {
                    s.picture.size[1] as f32 / s.picture.size[0].max(1) as f32
                });
                (room.min(480.0), aspect)
            }
        };
        let size = vec2(width, width * aspect);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let view = ui.clip_rect();
        if !view.expand2(vec2(0.0, view.height())).intersects(rect) {
            return; // far from the view: not asked for, not drawn
        }
        self.near.push(entry.to_string());
        match shown {
            Some(shown) => {
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter()
                    .image(shown.picture.texture.id(), rect, whole, Color32::WHITE);
            }
            None => {
                ui.painter().rect_filled(rect, 4, BG_HOVER);
                ui.painter()
                    .rect_stroke(rect, 4, Stroke::new(1.0, BORDER), StrokeKind::Inside);
            }
        }
        if self.ask {
            let long_side = size_step(size.max_elem() * self.ppp, STEPS[STEPS.len() - 1]);
            let job = Job::Embedded {
                entry: entry.to_string(),
                long_side,
            };
            if self.state.needs(self.version, &shot, &job) {
                self.wants.push(Want {
                    path: self.path.to_path_buf(),
                    version: self.version,
                    kind: self.kind,
                    job,
                });
            }
        }
    }
}

/// One paragraph as wrapped text. A list item gets a "•" and an indent per level.
fn paragraph(
    ui: &mut Ui,
    runs: &[Run],
    size: f32,
    bold: bool,
    color: Color32,
    list_level: Option<u8>,
) {
    let indent = list_level.map_or(0.0, |level| (f32::from(level) + 1.0) * LIST_INDENT);
    let mut job = LayoutJob::default();
    job.wrap.max_width = (ui.available_width() - indent).max(40.0);
    for run in runs {
        let family = if bold || run.bold {
            semibold()
        } else {
            egui::FontFamily::Proportional
        };
        job.append(
            &run.text,
            0.0,
            TextFormat {
                font_id: FontId::new(size, family),
                italics: run.italic,
                color,
                ..Default::default()
            },
        );
    }
    let galley = ui.painter().layout_job(job);
    ui.horizontal_top(|ui| {
        if list_level.is_some() {
            let (rect, _) = ui.allocate_exact_size(vec2(indent, size * 1.3), Sense::hover());
            ui.painter().text(
                pos2(rect.right() - LIST_INDENT + 4.0, rect.top()),
                egui::Align2::LEFT_TOP,
                "•",
                FontId::proportional(size),
                TEXT_MUTED,
            );
        }
        ui.add(Label::new(galley));
    });
}

/// A grid with borders; each cell's text wraps inside its column.
fn table(ui: &mut Ui, rows: &[Vec<String>]) {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return;
    }
    let width = ui.available_width();
    let column = width / columns as f32;
    let font = FontId::proportional(BODY_SIZE - 0.5);
    for (r, row) in rows.iter().enumerate() {
        let color = if r == 0 { TEXT } else { TEXT_SECONDARY };
        let galleys: Vec<_> = (0..columns)
            .map(|c| {
                let text = row.get(c).cloned().unwrap_or_default();
                ui.painter().layout(
                    text,
                    font.clone(),
                    color,
                    (column - 2.0 * CELL_PAD.x).max(10.0),
                )
            })
            .collect();
        let height = galleys.iter().map(|g| g.size().y).fold(0.0, f32::max) + 2.0 * CELL_PAD.y;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let painter = ui.painter();
        for (c, galley) in galleys.into_iter().enumerate() {
            let cell = Rect::from_min_size(
                rect.min + vec2(c as f32 * column, 0.0),
                vec2(column, height),
            );
            if r == 0 {
                painter.rect_filled(cell, 0, BG_HOVER);
            }
            painter.rect_stroke(cell, 0, Stroke::new(1.0, BORDER), StrokeKind::Middle);
            painter.galley(cell.min + CELL_PAD, galley, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::load::Content;
    use crate::preview::outline::{Block, Run, Slide};
    use crate::preview::protocol::Info;
    use crate::preview::state::PreviewState;
    use std::sync::Arc;

    fn run(text: &str) -> Run {
        Run {
            text: text.into(),
            bold: false,
            italic: false,
        }
    }

    fn words(n: usize) -> Outline {
        let text = vec!["word"; n].join(" ");
        Outline::Document(vec![Block::Paragraph {
            runs: vec![run(&text)],
            list_level: None,
        }])
    }

    fn slides(n: usize) -> Outline {
        let slide = Slide {
            title: vec![run("A title")],
            body: Vec::new(),
            notes: Vec::new(),
        };
        Outline::Slides(vec![slide; n])
    }

    #[test]
    fn word_bar_counts_words() {
        assert_eq!(
            outline_bar_text(&words(2340)),
            "Word · 2,340 words · outline view"
        );
        assert_eq!(outline_bar_text(&words(1)), "Word · 1 word · outline view");
    }

    #[test]
    fn slides_bar_counts_slides() {
        assert_eq!(
            outline_bar_text(&slides(14)),
            "PowerPoint · 14 slides · outline view"
        );
        assert_eq!(
            outline_bar_text(&slides(1)),
            "PowerPoint · 1 slide · outline view"
        );
    }

    #[test]
    fn heading_sizes_shrink_with_level() {
        assert_eq!(heading_size(1), 20.0);
        assert_eq!(heading_size(2), 17.0);
        assert_eq!(heading_size(3), 15.0);
        assert_eq!(heading_size(4), 13.0);
        assert_eq!(heading_size(9), 13.0);
    }

    #[test]
    fn slide_cards_are_painted() {
        let outline = Outline::Slides(vec![
            Slide {
                title: vec![run("Quarterly plan")],
                body: vec![Block::Paragraph {
                    runs: vec![run("Grow the garden club")],
                    list_level: Some(0),
                }],
                notes: vec![Block::Paragraph {
                    runs: vec![run("Speak slowly")],
                    list_level: None,
                }],
            },
            Slide {
                title: Vec::new(),
                body: vec![Block::Picture {
                    entry: "ppt/media/image1.png".into(),
                    size_pt: Some([320.0, 180.0]),
                }],
                notes: Vec::new(),
            },
        ]);
        let mut file = OpenFile {
            version: 1,
            content: Some(Arc::new(Content::Preview {
                kind: PreviewKind::Slides,
                size: 9000,
                source: None,
            })),
            spans: None,
            preview: PreviewState::default(),
        };
        file.preview.info = Some((1, Info::Outline(outline)));

        let ctx = egui::Context::default();
        let font = crate::theme::install_fonts(&ctx);
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 900.0),
            )),
            ..Default::default()
        };
        // The fonts take effect from the next frame.
        ctx.run_ui(input(), |_| {}).textures_delta.clear();
        let mut wants = Vec::new();
        let mut output = ctx.run_ui(input(), |ui| {
            show(ui, Path::new("deck.pptx"), &mut file, &mut wants, &font);
        });
        output.textures_delta.clear(); // no painter here
        let texts: Vec<String> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        for expected in [
            "Slide 1",
            "Slide 2",
            "Quarterly plan",
            "Grow the garden club",
            "Notes",
            "Speak slowly",
        ] {
            assert!(
                texts.iter().any(|t| t.contains(expected)),
                "{expected} not in {texts:?}"
            );
        }
        // The picture in view is asked for.
        assert!(
            wants.iter().any(|w| matches!(
                &w.job,
                Job::Embedded { entry, .. } if entry == "ppt/media/image1.png"
            )),
            "{wants:?}"
        );
    }
}
