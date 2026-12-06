//! Previews of images, SVG, PDF, Word and PowerPoint files in the code tabs.
//!
//! Blaze itself never decodes these files. A helper process (the same program started with
//! `--preview-helper`) does it, so a broken file can't take Blaze and its sessions down.

use std::path::Path;

pub mod helper;
pub mod outline;
pub mod protocol;
pub mod state;

/// Files shown as a picture or outline instead of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PreviewKind {
    Image,
    Svg,
    Pdf,
    Word,
    Slides,
}

/// Picked by extension, not case-sensitive.
pub fn preview_kind(path: &Path) -> Option<PreviewKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" => PreviewKind::Image,
        "svg" => PreviewKind::Svg,
        "pdf" => PreviewKind::Pdf,
        "docx" => PreviewKind::Word,
        "pptx" => PreviewKind::Slides,
        _ => return None,
    })
}

/// Decoded pixels: RGBA, not premultiplied, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Pictures are decoded with their long side at one of these sizes, so a small change of
/// zoom or tab size doesn't decode again. 4096 is the most ever kept.
pub const STEPS: [u32; 4] = [512, 1024, 2048, 4096];

/// The smallest step at least `drawn_px` (4096 if none), but never above the original.
pub fn size_step(drawn_px: f32, original_px: u32) -> u32 {
    let step = STEPS
        .iter()
        .copied()
        .find(|&s| s as f32 >= drawn_px)
        .unwrap_or(STEPS[STEPS.len() - 1]);
    step.min(original_px.max(1))
}

/// Scale `width` × `height` so the long side is `long_side`, keeping the shape. Never
/// larger than the original; each side at least 1.
pub fn fit_long_side(width: u32, height: u32, long_side: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= long_side {
        return (width.max(1), height.max(1));
    }
    let scale = long_side as f64 / long as f64;
    let side = |v: u32| ((v as f64 * scale).round() as u32).max(1);
    (side(width), side(height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_round_up_and_stop_at_the_original() {
        assert_eq!(size_step(300.0, 5000), 512);
        assert_eq!(size_step(513.0, 5000), 1024);
        assert_eq!(size_step(3000.0, 5000), 4096);
        assert_eq!(size_step(9000.0, 20000), 4096);
        assert_eq!(size_step(300.0, 200), 200);
    }

    #[test]
    fn long_side_keeps_the_shape() {
        assert_eq!(fit_long_side(4000, 1000, 1024), (1024, 256));
        assert_eq!(fit_long_side(100, 50, 1024), (100, 50));
        assert_eq!(fit_long_side(20000, 3, 512), (512, 1));
    }

    #[test]
    fn preview_kinds_come_from_the_extension() {
        for name in [
            "a.png", "b.JPG", "c.jpeg", "d.gif", "e.webp", "f.bmp", "g.ico",
        ] {
            assert_eq!(
                preview_kind(Path::new(name)),
                Some(PreviewKind::Image),
                "{name}"
            );
        }
        assert_eq!(preview_kind(Path::new("logo.SVG")), Some(PreviewKind::Svg));
        assert_eq!(preview_kind(Path::new("r.pdf")), Some(PreviewKind::Pdf));
        assert_eq!(preview_kind(Path::new("w.docx")), Some(PreviewKind::Word));
        assert_eq!(preview_kind(Path::new("s.pptx")), Some(PreviewKind::Slides));
        for name in ["a.rs", "Makefile", "old.doc", "t.csv"] {
            assert_eq!(preview_kind(Path::new(name)), None, "{name}");
        }
    }
}
