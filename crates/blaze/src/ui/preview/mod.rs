//! The tab body for files shown as a preview: images, SVG, PDF, Word and PowerPoint.

pub mod bar;
pub mod image;
pub mod markdown;
pub mod outline;
pub mod pdf;
pub mod table;
pub mod zoom;

use std::path::Path;

use blaze_term::TermFont;
use egui::Ui;

use crate::files::project::OpenFile;
use crate::preview::PreviewKind;
use crate::ui::editor::EditButton;
use crate::workers::preview::Want;

/// The tab body for `Content::Preview`. Pushes what it still needs onto `wants`. `edit`:
/// ✎ Edit, shown in an SVG's bar.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    path: &Path,
    file: &mut OpenFile,
    kind: PreviewKind,
    size: u64,
    wants: &mut Vec<Want>,
    font: &TermFont,
    edit: EditButton,
) {
    match kind {
        PreviewKind::Image | PreviewKind::Svg => {
            image::show(ui, path, file, kind, size, wants, font, edit)
        }
        PreviewKind::Pdf => pdf::show(ui, path, file, wants, font),
        PreviewKind::Word | PreviewKind::Slides => outline::show(ui, path, file, wants, font),
    }
}
