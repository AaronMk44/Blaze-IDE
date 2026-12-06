//! Previews of images, SVG, PDF, Word and PowerPoint files in the code tabs.
//!
//! Blaze itself never decodes these files. A helper process (the same program started with
//! `--preview-helper`) does it, so a broken file can't take Blaze and its sessions down.

use std::path::Path;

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

#[cfg(test)]
mod tests {
    use super::*;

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
