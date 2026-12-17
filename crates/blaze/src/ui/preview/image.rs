//! Images and SVG: the picture at fit or zoomed, on a checkerboard, with a bar.

use std::path::Path;
use std::time::Instant;

use blaze_term::TermFont;
use egui::{Color32, Id, Painter, Pos2, Rect, ScrollArea, Sense, Ui, Vec2, pos2, vec2};

use super::bar::{BAR_HEIGHT, bar, bar_button, image_bar_text, switch};
use super::zoom::{MAX_ZOOM, MIN_ZOOM, fit_zoom, keep_point_under_cursor, zoom_by};
use crate::files::load::Content;
use crate::files::project::OpenFile;
use crate::preview::protocol::{Info, Job};
use crate::preview::state::Shot;
use crate::preview::{PreviewKind, STEPS, size_step};
use crate::theme::*;
use crate::ui::editor::EditButton;
use crate::ui::files_panel::text_view;
use crate::ui::widgets::note;
use crate::workers::preview::Want;

/// Checkerboard squares, in points.
const CHECK: f32 = 8.0;

/// A zoom change asked for this frame.
enum ZoomTo {
    Fit,
    /// The new zoom, and the point in the view (from its top left) to keep still.
    Zoom(f32, Option<Vec2>),
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    path: &Path,
    file: &mut OpenFile,
    kind: PreviewKind,
    size: u64,
    wants: &mut Vec<Want>,
    font: &TermFont,
    mut edit: EditButton,
) {
    let version = file.version;
    let OpenFile {
        content,
        spans,
        preview: state,
        find,
        found,
        ..
    } = file;
    state.seen(Instant::now());
    if state.wants_info(version) {
        wants.push(Want {
            path: path.to_path_buf(),
            version,
            kind,
            job: Job::Inspect,
        });
    }
    if let Some(message) = state.failed(version) {
        // A broken SVG is still text: show it under the note.
        if let Some(Content::Preview {
            source: Some(text), ..
        }) = content.as_deref()
            && kind == PreviewKind::Svg
        {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            bar(ui, message, |ui| edit.show(ui, path));
            let find = Some((find, found));
            return text_view(
                ui,
                path,
                text,
                spans.as_deref(),
                font,
                None,
                None,
                None,
                find,
            );
        }
        return note(ui, message);
    }
    let Some((
        info_version,
        Info::Image {
            width,
            height,
            format,
        },
    )) = &state.info
    else {
        return note(ui, "Loading preview…");
    };
    let (info_version, width, height) = (*info_version, (*width).max(1), (*height).max(1));
    let format = format.clone();
    let source = match content.as_deref() {
        Some(Content::Preview {
            source: Some(text), ..
        }) if kind == PreviewKind::Svg => Some(text),
        _ => None,
    };

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let ppp = ui.ctx().pixels_per_point();
    let image_px = vec2(width as f32, height as f32);
    let view = vec2(
        ui.available_width(),
        (ui.available_height() - BAR_HEIGHT).max(1.0),
    );
    let zoom = state
        .view
        .zoom
        .unwrap_or_else(|| fit_zoom(image_px, view, ppp));

    // Ask for a picture drawn at the size it is shown (in steps), once the info is current.
    let long_px = image_px.max_elem() * zoom;
    let job = Job::Draw {
        long_side: draw_side(kind, long_px, width.max(height)),
    };
    let picture_shown = !state.view.show_source || source.is_none();
    if picture_shown && info_version == version && state.needs(version, &Shot::Whole, &job) {
        wants.push(Want {
            path: path.to_path_buf(),
            version,
            kind,
            job,
        });
    }

    let mut zoom_to = None;
    let mut tab = usize::from(!picture_shown);
    bar(
        ui,
        &image_bar_text(width, height, &format, size, zoom),
        |ui| {
            if source.is_some() {
                edit.show(ui, path);
                ui.add_space(8.0);
                switch(ui, &["Picture", "Source"], &mut tab);
                ui.add_space(8.0);
            }
            if tab == 0 {
                if bar_button(ui, "+", "Zoom in") {
                    zoom_to = Some(ZoomTo::Zoom(zoom_by(zoom, 1.0), None));
                }
                if bar_button(ui, "−", "Zoom out") {
                    zoom_to = Some(ZoomTo::Zoom(zoom_by(zoom, -1.0), None));
                }
                if bar_button(ui, "1:1", "Show real pixels") {
                    zoom_to = Some(ZoomTo::Zoom(1.0, None));
                }
                if bar_button(ui, "Fit", "Fit to the tab") {
                    zoom_to = Some(ZoomTo::Fit);
                }
            }
        },
    );
    state.view.show_source = tab == 1;
    if state.view.show_source
        && let Some(text) = source
    {
        let find = Some((find, found));
        return text_view(
            ui,
            path,
            text,
            spans.as_deref(),
            font,
            None,
            None,
            None,
            find,
        );
    }

    let Some(shown) = state.pictures.get(&Shot::Whole) else {
        return note(ui, "Loading preview…");
    };
    let texture = shown.picture.texture.id();
    let size_pt = image_px * zoom / ppp;
    let scroll_id = Id::unique(("preview-scroll", path));
    let mut scroll = ScrollArea::both().id_salt(scroll_id).auto_shrink(false);
    if let Some(offset) = ui.data_mut(|d| d.remove_temp::<Vec2>(scroll_id)) {
        scroll = scroll.scroll_offset(offset);
    }
    let output = scroll.show(ui, |ui| {
        let (rect, _) = ui.allocate_exact_size(size_pt.max(view), Sense::hover());
        // On whole pixels, so 1:1 is sharp.
        let min = ((rect.center() - size_pt / 2.0) * ppp).round() / ppp;
        let image_rect = Rect::from_min_size(min, size_pt);
        checkerboard(
            ui.painter(),
            image_rect.intersect(ui.clip_rect()),
            image_rect.min,
            colors(ui),
        );
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter()
            .image(texture, image_rect, whole, Color32::WHITE);
    });

    // Ctrl + wheel zooms around the cursor.
    let wheel = ui.input(|i| i.zoom_delta());
    if wheel != 1.0
        && let Some(cursor) = ui.input(|i| i.pointer.hover_pos())
        && output.inner_rect.contains(cursor)
    {
        let new = (zoom * wheel).clamp(MIN_ZOOM, MAX_ZOOM);
        zoom_to = Some(ZoomTo::Zoom(new, Some(cursor - output.inner_rect.min)));
    }
    match zoom_to {
        None => {}
        Some(ZoomTo::Fit) => state.view.zoom = None,
        Some(ZoomTo::Zoom(new, at)) => {
            let at = at.unwrap_or(output.inner_rect.size() / 2.0);
            let offset = keep_point_under_cursor(output.state.clamped_offset(), at, zoom, new);
            ui.data_mut(|d| d.insert_temp(scroll_id, offset));
            state.view.zoom = Some(new);
            ui.ctx().request_repaint();
        }
    }
}

/// The long side to draw the picture at, shown `long_px` pixels long.
fn draw_side(kind: PreviewKind, long_px: f32, original_long: u32) -> u32 {
    match kind {
        // Below the first step, an SVG is drawn at exactly the shown size: sharp.
        PreviewKind::Svg if long_px < STEPS[0] as f32 => long_px.ceil().max(1.0) as u32,
        PreviewKind::Svg => size_step(long_px, STEPS[STEPS.len() - 1]),
        _ => size_step(long_px, original_long),
    }
}

/// Squares of the hover and border colors over `visible`, lined up with `origin`.
fn checkerboard(painter: &Painter, visible: Rect, origin: Pos2, t: &Colors) {
    if !visible.is_positive() {
        return;
    }
    painter.rect_filled(visible, 0, t.bg_hover);
    let cells = |from: f32, to: f32, start: f32| {
        ((from - start) / CHECK).floor() as i64..((to - start) / CHECK).ceil() as i64
    };
    for row in cells(visible.top(), visible.bottom(), origin.y) {
        for col in cells(visible.left(), visible.right(), origin.x) {
            if (row + col).rem_euclid(2) == 0 {
                let min = origin + vec2(col as f32, row as f32) * CHECK;
                let square = Rect::from_min_size(min, Vec2::splat(CHECK)).intersect(visible);
                painter.rect_filled(square, 0, t.border);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::load::Content;
    use crate::preview::protocol::Info;
    use crate::preview::state::PreviewState;
    use std::sync::Arc;

    #[test]
    fn the_image_bar_is_painted() {
        let mut file = OpenFile {
            version: 1,
            content: Some(Arc::new(Content::Preview {
                kind: PreviewKind::Image,
                size: 2048,
                source: None,
            })),
            spans: None,
            preview: PreviewState::default(),
            goto_line: None,
            mark: None,
            pick: Default::default(),
            ..Default::default()
        };
        file.preview.info = Some((
            1,
            Info::Image {
                width: 640,
                height: 480,
                format: "PNG".into(),
            },
        ));
        let ctx = egui::Context::default();
        let mut wants = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut actions = Vec::new();
            let edit = EditButton::new(&file, None, &mut actions);
            show(
                ui,
                Path::new("a.png"),
                &mut file,
                PreviewKind::Image,
                2048,
                &mut wants,
                &TermFont::default(),
                edit,
            );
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
        for label in ["Fit", "1:1", "640 × 480 · PNG · 2.0 KB"] {
            assert!(
                texts.iter().any(|t| t.contains(label)),
                "{label} not in {texts:?}"
            );
        }
        // No picture yet, so it asks for one.
        assert!(
            wants
                .iter()
                .any(|w| matches!(w.job, crate::preview::protocol::Job::Draw { .. })),
            "{wants:?}"
        );
    }

    #[test]
    fn a_broken_svg_still_shows_its_text() {
        let t = crate::testutil::TempDir::new("broken-svg");
        let path = t.path().join("logo.svg");
        std::fs::write(&path, "<svg oops").unwrap();
        let mut file = OpenFile {
            version: 1,
            content: Some(Arc::new(crate::files::load::load(&path))),
            spans: None,
            preview: PreviewState::default(),
            goto_line: None,
            mark: None,
            pick: Default::default(),
            ..Default::default()
        };
        let inspect = Want {
            path: path.clone(),
            version: 1,
            kind: PreviewKind::Svg,
            job: Job::Inspect,
        };
        file.preview
            .received(&inspect, Err("Couldn't show this SVG: bad".into()));

        let ctx = egui::Context::default();
        let font = crate::theme::install_fonts(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut actions = Vec::new();
            let edit = EditButton::new(&file, None, &mut actions);
            show(
                ui,
                &path,
                &mut file,
                PreviewKind::Svg,
                9,
                &mut Vec::new(),
                &font,
                edit,
            );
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
        for expected in ["Couldn't show this SVG: bad", "<svg oops"] {
            assert!(
                texts.iter().any(|t| t.contains(expected)),
                "{expected} not in {texts:?}"
            );
        }
    }

    #[test]
    fn a_small_svg_is_drawn_at_the_size_it_is_shown() {
        // Drawn bigger and shrunk, a small icon comes out rough.
        assert_eq!(draw_side(PreviewKind::Svg, 16.0, 16), 16);
        assert_eq!(draw_side(PreviewKind::Svg, 15.2, 16), 16);
        // Bigger SVGs are drawn in steps, and may grow past their own size.
        assert_eq!(draw_side(PreviewKind::Svg, 700.0, 16), 1024);
        // Photos keep their steps, never above the original.
        assert_eq!(draw_side(PreviewKind::Image, 16.0, 4000), 512);
        assert_eq!(draw_side(PreviewKind::Image, 900.0, 600), 600);
    }
}
