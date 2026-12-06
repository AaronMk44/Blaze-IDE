//! The tab body for files shown as a preview: images, SVG, PDF, Word and PowerPoint.

pub mod bar;
pub mod image;
pub mod pdf;
pub mod table;
pub mod zoom;

use std::path::Path;
use std::time::Instant;

use blaze_term::TermFont;
use egui::Ui;

use crate::files::project::OpenFile;
use crate::preview::PreviewKind;
use crate::preview::protocol::Job;
use crate::ui::widgets::note;
use crate::workers::preview::Want;

/// The tab body for `Content::Preview`. Pushes what it still needs onto `wants`.
pub fn show(
    ui: &mut Ui,
    path: &Path,
    file: &mut OpenFile,
    kind: PreviewKind,
    size: u64,
    wants: &mut Vec<Want>,
    font: &TermFont,
) {
    match kind {
        PreviewKind::Image | PreviewKind::Svg => {
            image::show(ui, path, file, kind, size, wants, font)
        }
        PreviewKind::Pdf => pdf::show(ui, path, file, wants, font),
        PreviewKind::Word | PreviewKind::Slides => waiting(ui, path, file, kind, wants),
    }
}

/// Asks for the file's info and says "Loading preview…" (or why it failed).
fn waiting(
    ui: &mut Ui,
    path: &Path,
    file: &mut OpenFile,
    kind: PreviewKind,
    wants: &mut Vec<Want>,
) {
    let version = file.version;
    let state = &mut file.preview;
    state.seen(Instant::now());
    if state.wants_info(version) {
        wants.push(Want {
            path: path.to_path_buf(),
            version,
            kind,
            job: Job::Inspect,
        });
    }
    match state.failed(version) {
        Some(message) => note(ui, message),
        None => note(ui, "Loading preview…"),
    }
}
