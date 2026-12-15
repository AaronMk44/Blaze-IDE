//! PDF files: pages stacked top to bottom. Only the pages in view are drawn.

use std::ops::Range;
use std::path::Path;
use std::time::Instant;

use blaze_term::TermFont;
use egui::epaint::Shadow;
use egui::{
    Align2, Color32, FontId, Id, Label, Rect, RichText, ScrollArea, Sense, Ui, Vec2, pos2, vec2,
};

use super::bar::{BAR_HEIGHT, bar_button, bar_in};
use super::zoom::{MAX_ZOOM, MIN_ZOOM, keep_point_under_cursor, percent, zoom_by};
use crate::files::project::OpenFile;
use crate::preview::PreviewKind;
use crate::preview::protocol::{Info, Job};
use crate::preview::state::Shot;
use crate::theme::*;
use crate::ui::widgets::note;
use crate::workers::preview::Want;

/// Space above each page, in points (not zoomed).
pub const PAGE_GAP: f32 = 16.0;
/// Pages are drawn this many px wide, rounded up, so small zoom changes don't redraw.
const WIDTH_STEP: u32 = 256;
const MOST_WIDTH: u32 = 4096;

/// (top, height) of each page at `zoom`, with PAGE_GAP before each page.
pub fn page_tops(pages_pt: &[[f32; 2]], zoom: f32) -> Vec<(f32, f32)> {
    let mut top = 0.0;
    pages_pt
        .iter()
        .map(|[_, height]| {
            top += PAGE_GAP;
            let page = (top, height * zoom);
            top += height * zoom;
            page
        })
        .collect()
}

/// Pages touching [view_top, view_top + view_height], plus one each side.
pub fn visible_pages(tops: &[(f32, f32)], view_top: f32, view_height: f32) -> Range<usize> {
    let bottom = view_top + view_height;
    let first = tops.partition_point(|(top, height)| top + height < view_top);
    let end = tops.partition_point(|(top, _)| *top <= bottom);
    first.saturating_sub(1)..(end + 1).min(tops.len())
}

/// The page at the middle of the view (0-based).
pub fn current_page(tops: &[(f32, f32)], view_top: f32, view_height: f32) -> usize {
    let middle = view_top + view_height / 2.0;
    tops.partition_point(|(top, _)| *top <= middle)
        .saturating_sub(1)
        .min(tops.len().saturating_sub(1))
}

/// Physical px, rounded up to a multiple of 256, at most 4096.
pub fn page_width_px(page_w_pt: f32, zoom: f32, pixels_per_point: f32) -> u32 {
    let px = page_w_pt * zoom * pixels_per_point;
    let steps = (px / WIDTH_STEP as f32).ceil();
    if !steps.is_finite() || steps < 1.0 {
        return WIDTH_STEP;
    }
    (steps as u32).saturating_mul(WIDTH_STEP).min(MOST_WIDTH)
}

enum ZoomTo {
    FitWidth,
    Zoom(f32, Option<Vec2>),
}

pub fn show(
    ui: &mut Ui,
    path: &Path,
    file: &mut OpenFile,
    wants: &mut Vec<Want>,
    _font: &TermFont,
) {
    let t = colors(ui);
    let version = file.version;
    let state = &mut file.preview;
    state.seen(Instant::now());
    if state.wants_info(version) {
        wants.push(Want {
            path: path.to_path_buf(),
            version,
            kind: PreviewKind::Pdf,
            job: Job::Inspect,
        });
    }
    if let Some(message) = state.failed(version) {
        return note(ui, message);
    }
    let Some((info_version, Info::Pdf { pages })) = &state.info else {
        return note(ui, "Loading preview…");
    };
    if pages.is_empty() {
        return note(ui, "This PDF has no pages.");
    }
    let info_version = *info_version;
    let pages = pages.clone();

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let ppp = ui.ctx().pixels_per_point();
    let (bar_rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), BAR_HEIGHT), Sense::hover());
    let widest = pages.iter().map(|p| p[0]).fold(1.0_f32, f32::max);
    let fit = ((ui.available_width() - 2.0 * PAGE_GAP) / widest).clamp(MIN_ZOOM, MAX_ZOOM);
    let zoom = state.view.zoom.unwrap_or(fit);
    let tops = page_tops(&pages, zoom);
    let (last_top, last_height) = tops[tops.len() - 1];
    let content = vec2(
        widest * zoom + 2.0 * PAGE_GAP,
        last_top + last_height + PAGE_GAP,
    );

    let scroll_id = Id::unique(("preview-pdf", path));
    let mut scroll = ScrollArea::both().id_salt(scroll_id).auto_shrink(false);
    if let Some(offset) = ui.data_mut(|d| d.remove_temp::<Vec2>(scroll_id)) {
        scroll = scroll.scroll_offset(offset);
    }
    let mut visible = 0..0;
    let mut current = 0;
    let output = scroll.show_viewport(ui, |ui, viewport| {
        ui.painter().rect_filled(ui.clip_rect(), 0, t.canvas);
        let (rect, _) = ui.allocate_exact_size(content.max(viewport.size()), Sense::hover());
        visible = visible_pages(&tops, viewport.top(), viewport.height());
        current = current_page(&tops, viewport.top(), viewport.height());
        for i in visible.clone() {
            let (top, height) = tops[i];
            let width = pages[i][0] * zoom;
            let min = pos2(rect.center().x - width / 2.0, rect.top() + top);
            let page = Rect::from_min_size(
                (min.to_vec2() * ppp).round().to_pos2() / ppp,
                vec2(width, height),
            );
            draw_page(
                ui,
                page,
                state
                    .pictures
                    .get(&Shot::Page(i))
                    .map(|s| s.picture.texture.id()),
            );
            if let Some((v, message)) = state.shot_errors.get(&Shot::Page(i))
                && *v == version
            {
                ui.painter().text(
                    page.center(),
                    Align2::CENTER_CENTER,
                    message,
                    FontId::proportional(SMALL_SIZE),
                    t.page_note,
                );
            }
        }
    });

    let mut zoom_to = None;
    let wheel = ui.input(|i| i.zoom_delta());
    if wheel != 1.0
        && let Some(cursor) = ui.input(|i| i.pointer.hover_pos())
        && output.inner_rect.contains(cursor)
    {
        let new = (zoom * wheel).clamp(MIN_ZOOM, MAX_ZOOM);
        zoom_to = Some(ZoomTo::Zoom(new, Some(cursor - output.inner_rect.min)));
    }
    let left = format!("Page {} of {}", current + 1, pages.len());
    bar_in(ui, bar_rect, &left, |ui| {
        if bar_button(ui, "Fit width", "Fit the page width to the tab") {
            zoom_to = Some(ZoomTo::FitWidth);
        }
        if bar_button(ui, "+", "Zoom in") {
            zoom_to = Some(ZoomTo::Zoom(zoom_by(zoom, 1.0), None));
        }
        ui.add_sized(
            [44.0, 20.0],
            Label::new(
                RichText::new(percent(zoom))
                    .font(FontId::proportional(SMALL_SIZE))
                    .color(t.text_muted),
            ),
        );
        if bar_button(ui, "−", "Zoom out") {
            zoom_to = Some(ZoomTo::Zoom(zoom_by(zoom, -1.0), None));
        }
    });
    match zoom_to {
        None => {}
        Some(ZoomTo::FitWidth) => state.view.zoom = None,
        Some(ZoomTo::Zoom(new, at)) => {
            let at = at.unwrap_or(output.inner_rect.size() / 2.0);
            let offset = keep_point_under_cursor(output.state.clamped_offset(), at, zoom, new);
            ui.data_mut(|d| d.insert_temp(scroll_id, offset));
            state.view.zoom = Some(new);
            ui.ctx().request_repaint();
        }
    }

    // Ask for the pages in view, the one in the middle first; forget the others' pictures.
    if info_version == version {
        let mut order: Vec<usize> = visible.clone().collect();
        order.sort_by_key(|i| i.abs_diff(current));
        for index in order {
            let job = Job::Page {
                index,
                width: page_width_px(pages[index][0], zoom, ppp),
            };
            if state.needs(version, &Shot::Page(index), &job) {
                wants.push(Want {
                    path: path.to_path_buf(),
                    version,
                    kind: PreviewKind::Pdf,
                    job,
                });
            }
        }
    }
    state
        .pictures
        .retain(|shot, _| !matches!(shot, Shot::Page(i) if !visible.contains(i)));
}

/// A white page with a soft shadow, and its picture once drawn.
fn draw_page(ui: &Ui, page: Rect, texture: Option<egui::TextureId>) {
    let t = colors(ui);
    let shadow = Shadow {
        offset: [0, 2],
        blur: 10,
        spread: 0,
        color: t.shadow_popup,
    };
    let painter = ui.painter();
    painter.add(shadow.as_shape(page, 0));
    painter.rect_filled(page, 0, Color32::WHITE);
    if let Some(texture) = texture {
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(texture, page, whole, Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::load::Content;
    use crate::preview::PreviewKind;
    use crate::preview::protocol::Info;
    use crate::preview::state::PreviewState;
    use std::sync::Arc;

    /// Ten pages of 100 × 200 pt.
    fn ten() -> Vec<(f32, f32)> {
        page_tops(&[[100.0, 200.0]; 10], 1.0)
    }

    #[test]
    fn pages_stack_with_gaps() {
        assert_eq!(
            page_tops(&[[100.0, 200.0], [100.0, 200.0]], 1.0),
            vec![(16.0, 200.0), (232.0, 200.0)]
        );
        assert_eq!(page_tops(&[[100.0, 200.0]], 2.0), vec![(16.0, 400.0)]);
    }

    #[test]
    fn visible_pages_include_one_more_each_side() {
        let tops = ten();
        assert_eq!(visible_pages(&tops, 1000.0, 300.0), 3..7);
        assert_eq!(visible_pages(&tops, 0.0, 300.0), 0..3);
        assert_eq!(visible_pages(&tops, 1900.0, 300.0), 7..10);
        assert_eq!(visible_pages(&[], 0.0, 300.0), 0..0);
    }

    #[test]
    fn the_current_page_is_the_one_in_the_middle() {
        let tops = ten();
        assert_eq!(current_page(&tops, 0.0, 300.0), 0);
        assert_eq!(current_page(&tops, 1000.0, 300.0), 5);
        assert_eq!(current_page(&tops, 5000.0, 300.0), 9);
        assert_eq!(current_page(&[], 0.0, 300.0), 0);
    }

    #[test]
    fn page_widths_round_up_and_stop_at_4096() {
        assert_eq!(page_width_px(612.0, 1.0, 1.5), 1024);
        assert_eq!(page_width_px(5000.0, 1.0, 2.0), 4096);
        assert_eq!(page_width_px(10.0, 1.0, 1.0), 256);
    }

    fn painted_text(file: &mut OpenFile) -> (Vec<String>, Vec<Want>) {
        let ctx = egui::Context::default();
        let mut wants = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            show(
                ui,
                Path::new("a.pdf"),
                file,
                &mut wants,
                &TermFont::default(),
            );
        });
        output.textures_delta.clear(); // no painter here
        let texts = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        (texts, wants)
    }

    fn pdf_file(pages: Vec<[f32; 2]>) -> OpenFile {
        let mut file = OpenFile {
            version: 1,
            content: Some(Arc::new(Content::Preview {
                kind: PreviewKind::Pdf,
                size: 4096,
                source: None,
            })),
            spans: None,
            preview: PreviewState::default(),
            goto_line: None,
            mark: None,
            pick: Default::default(),
            ..Default::default()
        };
        file.preview.info = Some((1, Info::Pdf { pages }));
        file
    }

    #[test]
    fn pdf_bar_says_which_page() {
        let mut file = pdf_file(vec![[612.0, 792.0], [612.0, 792.0]]);
        let (texts, wants) = painted_text(&mut file);
        assert!(texts.iter().any(|t| t == "Page 1 of 2"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Fit width"), "{texts:?}");
        // Both pages are in or next to the view, so both are asked for, the first first.
        let pages: Vec<usize> = wants
            .iter()
            .filter_map(|w| match w.job {
                Job::Page { index, .. } => Some(index),
                _ => None,
            })
            .collect();
        assert_eq!(pages, vec![0, 1]);
    }

    #[test]
    fn a_pdf_with_no_pages_says_so() {
        let mut file = pdf_file(Vec::new());
        let (texts, _) = painted_text(&mut file);
        assert!(
            texts.iter().any(|t| t == "This PDF has no pages."),
            "{texts:?}"
        );
    }

    #[test]
    fn the_pdf_backdrop_uses_the_canvas_color() {
        use crate::testutil::{has_fill, shapes};
        use egui::ThemePreference;

        // A 1-page PDF with no picture yet: the area behind the page is canvas.
        let mut file = pdf_file(vec![[612.0, 792.0]]);
        let s = shapes(ThemePreference::Light, |ui| {
            show(
                ui,
                Path::new("a.pdf"),
                &mut file,
                &mut Vec::new(),
                &TermFont::default(),
            )
        });
        assert!(has_fill(&s, LIGHT.canvas));
        assert!(!has_fill(&s, DARK.canvas));
    }
}
