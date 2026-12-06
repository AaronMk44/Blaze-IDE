//! The native folder picker, run off the UI thread so the window keeps drawing.

use std::path::PathBuf;
use std::thread;

use crossbeam_channel::Receiver;

#[derive(Default)]
pub struct FolderPicker {
    pending: Option<Receiver<Option<PathBuf>>>,
}

impl FolderPicker {
    /// Open the picker (does nothing if it's already open).
    pub fn open(&mut self, ctx: &egui::Context, start: Option<PathBuf>) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        let ctx = ctx.clone();
        let spawned = thread::Builder::new()
            .name("blaze-folder-picker".into())
            .spawn(move || {
                let mut dialog = rfd::AsyncFileDialog::new().set_title("Choose a project folder");
                if let Some(dir) = start.filter(|d| d.is_dir()) {
                    dialog = dialog.set_directory(dir);
                }
                let picked =
                    pollster::block_on(dialog.pick_folder()).map(|h| h.path().to_path_buf());
                let _ = tx.send(picked);
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            self.pending = Some(rx);
        }
    }

    pub fn is_open(&self) -> bool {
        self.pending.is_some()
    }

    /// The folder picked, once the dialog has closed with a choice.
    pub fn poll(&mut self) -> Option<PathBuf> {
        let rx = self.pending.as_ref()?;
        match rx.try_recv() {
            Ok(picked) => {
                self.pending = None;
                picked
            }
            Err(crossbeam_channel::TryRecvError::Empty) => None,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.pending = None;
                None
            }
        }
    }
}
