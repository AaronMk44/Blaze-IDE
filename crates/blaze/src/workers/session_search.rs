//! Searches the messages in a project's session files on a thread of its own, one per
//! search.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_sessions::messages::{FileMatches, Needle, search_file};
use crossbeam_channel::Receiver;

pub enum Event {
    /// A session with matching messages.
    Found { id: String, found: FileMatches },
    /// Files searched so far, of how many.
    Progress { done: usize, of: usize },
    /// The search ended (not sent once cancelled).
    Done,
}

/// A search running on its own thread. Dropping it stops the search.
pub struct Running {
    pub rx: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Search `files` (session id, file), in this order, for `needle`. Results arrive on `rx`;
/// `ctx` is woken for each.
pub fn start(files: Vec<(String, PathBuf)>, needle: Needle, ctx: egui::Context) -> Running {
    let (tx, rx) = crossbeam_channel::unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let spawned = std::thread::Builder::new()
        .name("blaze-session-search".into())
        .spawn(move || {
            let of = files.len();
            for (done, (id, file)) in files.into_iter().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                match search_file(&file, &needle, &stop) {
                    Ok(found) if found.total > 0 && !stop.load(Ordering::Relaxed) => {
                        let _ = tx.send(Event::Found { id, found });
                    }
                    Ok(_) => {}
                    Err(e) => log::debug!("couldn't search {}: {e}", file.display()),
                }
                let _ = tx.send(Event::Progress { done: done + 1, of });
                ctx.request_repaint();
            }
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send(Event::Done);
                ctx.request_repaint();
            }
        });
    if let Err(e) = spawned {
        log::warn!("couldn't start a message search: {e}");
    }
    Running { rx, cancel }
}
