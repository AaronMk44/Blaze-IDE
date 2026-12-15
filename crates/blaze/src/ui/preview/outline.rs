//! Word and PowerPoint files as a readable outline: headings, paragraphs, lists, tables and
//! pictures in one centered column; slides as cards.

use std::path::Path;
use std::time::Instant;

use blaze_term::TermFont;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Id, Label, Layout, Margin, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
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
pub(super) const LIST_INDENT: f32 = 18.0;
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
    let cache_id = Id::unique(("preview-outline-heights", path));
    let mut cache = ui
        .data_mut(|d| d.remove_temp::<Heights>(cache_id))
        .filter(|c| c.version == *info_version)
        .unwrap_or_else(|| Heights {
            version: *info_version,
            bar: outline_bar_text(outline),
            width: 0.0,
            items: Vec::new(),
        });
    bar(ui, &cache.bar, |_| {});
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
        version,
        state,
        ppp: ui.ctx().pixels_per_point(),
        measuring: false,
        near: Vec::new(),
        asked: Vec::new(),
    };
    let items = match outline {
        Outline::Document(blocks) => blocks.len(),
        Outline::Slides(slides) => slides.len(),
    };
    column(
        ui,
        Id::unique(("preview-outline", path)),
        &mut cache,
        items,
        None,
        &mut |ui, i, measuring| {
            draw.measuring = measuring;
            draw.item(ui, outline, i);
        },
    );
    ui.data_mut(|d| d.insert_temp(cache_id, cache));

    // One ask per picture, at the biggest size it's shown at.
    if *info_version == version {
        for (entry, long_side) in draw.asked {
            let shot = Shot::Embedded(entry.clone());
            let job = Job::Embedded { entry, long_side };
            if state.needs(version, &shot, &job) {
                wants.push(Want {
                    path: path.to_path_buf(),
                    version,
                    kind,
                    job,
                });
            }
        }
    }

    // Keep only the pictures in or near the view.
    let near = draw.near;
    file.preview
        .pictures
        .retain(|shot, _| !matches!(shot, Shot::Embedded(e) if !near.contains(e)));
}

/// Space above the first item and below the last.
const TOP_GAP: f32 = 16.0;
const BOTTOM_GAP: f32 = 24.0;

/// Draws items `0..count` in a column at most [`COLUMN`] wide, centred in a vertical scroll
/// area with id `id`. Heights are measured unseen once per width (the caller starts a new
/// `cache` when the file changes); only items within one view height of the view are drawn.
/// `draw(ui, i, measuring)` draws item `i`. `scroll_to`: put item `i` at the top. Returns
/// false if that couldn't be done yet (heights not measured), so the caller asks again.
pub(super) fn column(
    ui: &mut Ui,
    id: Id,
    cache: &mut Heights,
    count: usize,
    scroll_to: Option<usize>,
    draw: &mut dyn FnMut(&mut Ui, usize, bool),
) -> bool {
    let mut area = ScrollArea::vertical().id_salt(id).auto_shrink(false);
    let mut scrolled = false;
    if let Some(i) = scroll_to
        && cache.items.len() == count
    {
        let i = i.min(count.saturating_sub(1));
        area = area.vertical_scroll_offset(TOP_GAP + cache.items[..i].iter().sum::<f32>());
        scrolled = true;
    }
    area.show_viewport(ui, |ui, viewport| {
        let room = ui.available_width();
        let width = (room - 32.0).clamp(80.0, COLUMN);
        let side = ((room - width) / 2.0).max(0.0);
        if cache.width != width || cache.items.len() != count {
            cache.width = width;
            cache.items = measure(ui, width, count, draw);
        }
        let total = TOP_GAP + cache.items.iter().sum::<f32>() + BOTTOM_GAP;
        let (rect, _) = ui.allocate_exact_size(vec2(room, total), Sense::hover());
        // Items in view, and one view height either side so pictures load early.
        let near = viewport.expand2(vec2(0.0, viewport.height()));
        let mut top = TOP_GAP;
        for (i, height) in cache.items.iter_mut().enumerate() {
            if top + *height >= near.top() && top <= near.bottom() {
                let min = rect.min + vec2(side, top);
                let mut item = ui.new_child(
                    UiBuilder::new()
                        .id_salt(("outline-item", i))
                        .max_rect(Rect::from_min_size(min, vec2(width, f32::INFINITY)))
                        .layout(Layout::top_down(Align::Min)),
                );
                draw(&mut item, i, false);
                let drawn = item.cursor().top() - min.y;
                // A picture's shape is known only once it arrives.
                if (drawn - *height).abs() > 0.5 {
                    *height = drawn;
                    ui.ctx().request_repaint();
                }
            }
            top += *height;
        }
    });
    scrolled
}

/// Every item's height at `width`, found by laying them out unseen.
fn measure(
    ui: &mut Ui,
    width: f32,
    count: usize,
    draw: &mut dyn FnMut(&mut Ui, usize, bool),
) -> Vec<f32> {
    let mut unseen = ui.new_child(
        UiBuilder::new()
            .id_salt("outline-measure")
            .max_rect(Rect::from_min_size(
                ui.min_rect().min,
                vec2(width, f32::INFINITY),
            ))
            .layout(Layout::top_down(Align::Min))
            .invisible(),
    );
    (0..count)
        .map(|i| {
            let top = unseen.cursor().top();
            draw(&mut unseen, i, true);
            unseen.cursor().top() - top
        })
        .collect()
}

/// Each item's height (a block, or a slide card) at one column width, so only the items in
/// view are drawn. Also the bar text, so the words aren't counted every frame.
#[derive(Clone, Default)]
/// A column's item heights at one width, and its bar text, for one version of the file.
pub(super) struct Heights {
    pub version: u64,
    pub bar: String,
    pub width: f32,
    pub items: Vec<f32>,
}

/// Draws blocks and collects the pictures to ask for.
struct Drawer<'a> {
    version: u64,
    state: &'a PreviewState,
    ppp: f32,
    /// Only finding sizes: nothing is asked for or kept.
    measuring: bool,
    /// Pictures in or near the view this frame.
    near: Vec<String>,
    /// Pictures to ask for, each at the biggest size it's shown at this frame.
    asked: Vec<(String, u32)>,
}

impl Drawer<'_> {
    /// One top-level block, or one slide card.
    fn item(&mut self, ui: &mut Ui, outline: &Outline, i: usize) {
        let t = colors(ui);
        match outline {
            Outline::Document(blocks) => self.block(ui, &blocks[i], t.text),
            Outline::Slides(slides) => self.slide(ui, i, &slides[i]),
        }
    }

    fn blocks(&mut self, ui: &mut Ui, blocks: &[Block], color: Color32) {
        for block in blocks {
            self.block(ui, block, color);
        }
    }

    fn block(&mut self, ui: &mut Ui, block: &Block, color: Color32) {
        let t = colors(ui);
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
                ui.label(RichText::new(text).size(BODY_SIZE).color(t.text_faint));
                ui.add_space(6.0);
            }
        }
    }

    fn slide(&mut self, ui: &mut Ui, index: usize, slide: &Slide) {
        let t = colors(ui);
        Frame::new()
            .fill(t.bg_panel_alt)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(CornerRadius::same(RADIUS))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!("Slide {}", index + 1))
                        .size(SMALL_SIZE)
                        .color(t.text_faint),
                );
                ui.add_space(8.0);
                if slide.title.iter().any(|r| !r.text.trim().is_empty()) {
                    paragraph(ui, &slide.title, heading_size(2), true, t.text, None);
                    ui.add_space(10.0);
                }
                self.blocks(ui, &slide.body, t.text);
                if !slide.notes.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Notes").size(SMALL_SIZE).color(t.text_faint));
                        let rest = ui.available_rect_before_wrap();
                        ui.painter().hline(
                            rest.left() + 8.0..=rest.right(),
                            rest.center().y,
                            Stroke::new(1.0, t.border),
                        );
                    });
                    ui.add_space(8.0);
                    self.blocks(ui, &slide.notes, t.text_muted);
                }
            });
        ui.add_space(12.0);
    }

    /// The picture once drawn; a box of its shape until then; "[picture]" if it failed.
    fn picture(&mut self, ui: &mut Ui, entry: &str, size_pt: Option<[f32; 2]>) {
        let t = colors(ui);
        let shot = Shot::Embedded(entry.to_string());
        if self
            .state
            .shot_errors
            .get(&shot)
            .is_some_and(|(v, _)| *v == self.version)
        {
            ui.label(
                RichText::new("[picture]")
                    .size(BODY_SIZE)
                    .color(t.text_faint),
            );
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
        if self.measuring || !view.expand2(vec2(0.0, view.height())).intersects(rect) {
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
                ui.painter().rect_filled(rect, 4, t.bg_hover);
                ui.painter()
                    .rect_stroke(rect, 4, Stroke::new(1.0, t.border), StrokeKind::Inside);
            }
        }
        let long_side = size_step(size.max_elem() * self.ppp, STEPS[STEPS.len() - 1]);
        match self.asked.iter_mut().find(|(e, _)| e == entry) {
            Some((_, biggest)) => *biggest = (*biggest).max(long_side),
            None => self.asked.push((entry.to_string(), long_side)),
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
    let t = colors(ui);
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
                t.text_muted,
            );
        }
        ui.add(Label::new(galley));
    });
}

/// A grid with borders; each cell's text wraps inside its column.
pub(super) fn table(ui: &mut Ui, rows: &[Vec<String>]) {
    let t = colors(ui);
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return;
    }
    let width = ui.available_width();
    let column = width / columns as f32;
    let font = FontId::proportional(BODY_SIZE - 0.5);
    for (r, row) in rows.iter().enumerate() {
        let color = if r == 0 { t.text } else { t.text_secondary };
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
                painter.rect_filled(cell, 0, t.bg_hover);
            }
            painter.rect_stroke(cell, 0, Stroke::new(1.0, t.border), StrokeKind::Middle);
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
    use crate::workers::preview::{Done, Picture};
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

    fn file_with(outline: Outline) -> OpenFile {
        let kind = match outline {
            Outline::Document(_) => PreviewKind::Word,
            Outline::Slides(_) => PreviewKind::Slides,
        };
        let mut file = OpenFile {
            version: 1,
            content: Some(Arc::new(Content::Preview {
                kind,
                size: 9000,
                source: None,
            })),
            spans: None,
            preview: PreviewState::default(),
            goto_line: None,
            mark: None,
            pick: Default::default(),
            ..Default::default()
        };
        file.preview.info = Some((1, Info::Outline(outline)));
        file
    }

    use crate::testutil::{ready_ctx, tab_input};

    /// One frame of the outline in an 800×900 tab; returns every painted shape.
    fn draw_frame(
        ctx: &egui::Context,
        file: &mut OpenFile,
        wants: &mut Vec<Want>,
        font: &TermFont,
    ) -> Vec<egui::Shape> {
        let path = match file.content.as_deref() {
            Some(Content::Preview {
                kind: PreviewKind::Slides,
                ..
            }) => "deck.pptx",
            _ => "plan.docx",
        };
        let mut output = ctx.run_ui(tab_input(), |ui| {
            show(ui, Path::new(path), file, wants, font);
        });
        output.textures_delta.clear(); // no painter here
        // Unseen drawing leaves empty placeholders: not painted.
        output
            .shapes
            .into_iter()
            .map(|s| s.shape)
            .filter(|s| !matches!(s, egui::Shape::Noop))
            .collect()
    }

    fn texts(shapes: &[egui::Shape]) -> Vec<String> {
        shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect()
    }

    fn embedded(wants: &[Want]) -> Vec<Want> {
        wants
            .iter()
            .filter(|w| matches!(w.job, Job::Embedded { .. }))
            .cloned()
            .collect()
    }

    #[test]
    fn a_picture_shown_twice_is_asked_for_once_at_the_bigger_size() {
        // Two sizes for one picture used to ask for each in turn, forever.
        let logo = |side: f32| Block::Picture {
            entry: "word/media/logo.png".into(),
            size_pt: Some([side, side]),
        };
        let mut file = file_with(Outline::Document(vec![logo(100.0), logo(400.0)]));
        let (ctx, font) = ready_ctx();
        let mut wants = Vec::new();
        draw_frame(&ctx, &mut file, &mut wants, &font);
        let asked = embedded(&wants);
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(
            matches!(asked[0].job, Job::Embedded { long_side, .. } if long_side >= 400),
            "{asked:?}"
        );

        let texture = ctx.load_texture(
            "logo",
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 0, 0, 255]),
            egui::TextureOptions::LINEAR,
        );
        let picture = Picture {
            texture,
            size: [1, 1],
        };
        file.preview.received(&asked[0], Ok(Done::Picture(picture)));
        wants.clear();
        draw_frame(&ctx, &mut file, &mut wants, &font);
        assert_eq!(embedded(&wants), Vec::new(), "asked again once it arrived");
    }

    #[test]
    fn a_long_document_only_draws_what_is_in_view() {
        let blocks = (0..3000)
            .map(|i| Block::Table {
                rows: vec![vec![format!("Cell {i}")]],
            })
            .collect();
        let mut file = file_with(Outline::Document(blocks));
        let (ctx, font) = ready_ctx();
        // The first frame finds the sizes; the next ones reuse them.
        for _ in 0..2 {
            let shapes = draw_frame(&ctx, &mut file, &mut Vec::new(), &font);
            assert!(texts(&shapes).iter().any(|t| t == "Cell 0"));
            assert!(shapes.len() < 500, "{} shapes painted", shapes.len());
        }
    }

    #[test]
    fn the_outline_stops_repainting_once_its_sizes_are_found() {
        // If drawn heights didn't match the found ones, it would repaint forever.
        let mut blocks = Vec::new();
        for i in 0..40 {
            blocks.push(Block::Heading {
                level: 2,
                runs: vec![run(&format!("Part {i}"))],
            });
            blocks.push(Block::Paragraph {
                runs: vec![run(&"some words here ".repeat(30))],
                list_level: Some(1),
            });
            blocks.push(Block::Table {
                rows: vec![
                    vec!["Name".into(), "Count".into()],
                    vec!["a".into(), "1".into()],
                ],
            });
            blocks.push(Block::Picture {
                entry: format!("word/media/{i}.png"),
                size_pt: Some([123.4, 77.7]),
            });
            blocks.push(Block::Placeholder("[chart]".into()));
        }
        let mut file = file_with(Outline::Document(blocks));
        let (ctx, font) = ready_ctx();
        ctx.set_pixels_per_point(1.25);
        let mut settled = false;
        for frame in 0..5 {
            // A second per frame, so the scroll bar's fade-in animation ends.
            let input = egui::RawInput {
                time: Some(f64::from(frame)),
                ..tab_input()
            };
            let mut output = ctx.run_ui(input, |ui| {
                show(
                    ui,
                    Path::new("plan.docx"),
                    &mut file,
                    &mut Vec::new(),
                    &font,
                );
            });
            output.textures_delta.clear();
            settled = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                == std::time::Duration::MAX;
        }
        assert!(settled, "still repainting after 5 frames");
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
        let mut file = file_with(outline);
        let (ctx, font) = ready_ctx();
        let mut wants = Vec::new();
        let texts = texts(&draw_frame(&ctx, &mut file, &mut wants, &font));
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
