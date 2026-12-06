//! Saves the config off the UI thread. Saves that come in quick succession (e.g. while a
//! column is being dragged) are merged into one write.

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{RecvTimeoutError, Sender};

use crate::config::Config;

/// Wait this long for more changes before writing.
const QUIET: Duration = Duration::from_millis(400);

pub struct ConfigWriter {
    tx: Option<Sender<Config>>,
    thread: Option<JoinHandle<()>>,
}

impl ConfigWriter {
    /// `path` None: nowhere to save (no config folder); saves are dropped.
    pub fn spawn(path: Option<PathBuf>) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded::<Config>();
        let thread = std::thread::Builder::new()
            .name("blaze-config".into())
            .spawn(move || {
                while let Ok(mut latest) = rx.recv() {
                    // Take whatever else arrives before things go quiet.
                    loop {
                        match rx.recv_timeout(QUIET) {
                            Ok(newer) => latest = newer,
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => {
                                write(path.as_deref(), &latest);
                                return;
                            }
                        }
                    }
                    write(path.as_deref(), &latest);
                }
            })
            .ok();
        Self {
            tx: Some(tx),
            thread,
        }
    }

    pub fn save(&self, config: &Config) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(config.clone());
        }
    }

    /// Write anything pending and stop. Call on exit.
    pub fn finish(&mut self) {
        self.tx = None; // closes the channel; the thread writes and returns
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn write(path: Option<&Path>, config: &Config) {
    if let Some(path) = path
        && let Err(e) = crate::config::save(path, config)
    {
        log::warn!("couldn't save {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn last_save_wins_and_finish_flushes() {
        let t = TempDir::new("writer");
        let path = t.path().join("config.toml");
        let mut w = ConfigWriter::spawn(Some(path.clone()));
        let mut c = Config::default();
        for width in [250.0, 260.0, 270.0] {
            c.ui.left_width = width;
            w.save(&c);
        }
        w.finish();
        assert_eq!(crate::config::load(&path).config.ui.left_width, 270.0);
    }

    #[test]
    fn no_path_is_fine() {
        let mut w = ConfigWriter::spawn(None);
        w.save(&Config::default());
        w.finish();
    }
}
