//! The tab body for files shown as a preview: images, SVG, PDF, Word and PowerPoint.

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
    _size: u64,
    wants: &mut Vec<Want>,
    _font: &TermFont,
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
