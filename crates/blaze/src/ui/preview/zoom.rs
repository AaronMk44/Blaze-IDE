//! Zoom math for pictures. Zoom 1.0 means one image pixel per physical screen pixel, so
//! "1:1" shows the real pixels.


use egui::Vec2;

pub const MIN_ZOOM: f32 = 0.05;
pub const MAX_ZOOM: f32 = 8.0;
/// One click of `+` / `−`.
pub const ZOOM_STEP: f32 = 1.25;

/// The zoom that fits the whole image in the area. Never above 1:1, so small images stay
/// sharp.
pub fn fit_zoom(image_px: Vec2, area_pt: Vec2, pixels_per_point: f32) -> f32 {
    if image_px.x <= 0.0 || image_px.y <= 0.0 {
        return 1.0;
    }
    let fit = (area_pt.x * pixels_per_point / image_px.x)
        .min(area_pt.y * pixels_per_point / image_px.y);
    if fit.is_finite() && fit > 0.0 {
        fit.min(1.0)
    } else {
        1.0
    }
}

/// `zoom` × ZOOM_STEP^steps, kept between MIN_ZOOM and MAX_ZOOM.
pub fn zoom_by(zoom: f32, steps: f32) -> f32 {
    (zoom * ZOOM_STEP.powf(steps)).clamp(MIN_ZOOM, MAX_ZOOM)
}

/// New scroll offset so the content point under the cursor stays under it.
pub fn keep_point_under_cursor(offset: Vec2, cursor_in_view: Vec2, old: f32, new: f32) -> Vec2 {
    if old <= 0.0 {
        return offset;
    }
    ((offset + cursor_in_view) * (new / old) - cursor_in_view).max(Vec2::ZERO)
}

/// "63%".
pub fn percent(zoom: f32) -> String {
    format!("{}%", (zoom * 100.0).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn fit_never_enlarges_small_images() {
        assert_eq!(fit_zoom(vec2(100.0, 50.0), vec2(800.0, 600.0), 1.0), 1.0);
    }

    #[test]
    fn fit_shrinks_big_images_to_the_area() {
        assert_eq!(fit_zoom(vec2(4000.0, 1000.0), vec2(800.0, 600.0), 2.0), 0.4);
    }

    #[test]
    fn zooming_is_clamped() {
        assert_eq!(zoom_by(8.0, 1.0), 8.0);
        assert_eq!(zoom_by(0.05, -1.0), 0.05);
        assert_eq!(zoom_by(1.0, 1.0), 1.25);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        assert_eq!(
            keep_point_under_cursor(vec2(0.0, 0.0), vec2(100.0, 100.0), 1.0, 2.0),
            vec2(100.0, 100.0)
        );
    }

    #[test]
    fn zoom_reads_as_a_percent() {
        assert_eq!(percent(0.63), "63%");
        assert_eq!(percent(1.0), "100%");
    }
}
