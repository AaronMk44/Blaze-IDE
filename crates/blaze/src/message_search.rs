//! The sessions search box also looks through every message of the open project's
//! sessions, once typing pauses.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use blaze_sessions::messages::{FileMatches, Needle};

use crate::workers::session_search::{Event, Running, start};

/// Typing must pause this long before the messages are searched.
pub const PAUSE: Duration = Duration::from_millis(300);

/// The message search for the sessions search box.
#[derive(Default)]
pub struct MessageSearch {
    /// Sessions with matching messages, by session id.
    pub found: HashMap<String, FileMatches>,
    /// Session files searched so far, of how many.
    pub done: usize,
    pub of: usize,
    /// A search is running.
    pub searching: bool,
    edited_at: Option<Instant>,
    running: Option<Running>,
}

impl MessageSearch {
    /// The query changed: search again once typing pauses.
    pub fn edited(&mut self, now: Instant) {
        self.edited_at = Some(now);
    }

    /// Start the search once typing has paused, over the sessions `files` gives (id, file),
    /// newest first. Returns how long until it should be called again, while it waits.
    pub fn tick(
        &mut self,
        query: &str,
        files: impl FnOnce() -> Vec<(String, PathBuf)>,
        now: Instant,
        ctx: &egui::Context,
    ) -> Option<Duration> {
        let due = self.edited_at? + PAUSE;
        if now < due {
            return Some(due - now);
        }
        self.edited_at = None;
        // Dropping the old search stops it; nothing more of it arrives.
        self.stop_and_forget();
        if let Some(needle) = Needle::new(query.trim()) {
            let files = files();
            self.of = files.len();
            self.running = Some(start(files, needle, ctx.clone()));
            self.searching = true;
        }
        None
    }

    /// Take what the running search found since the last call.
    pub fn poll(&mut self) {
        let Some(running) = &self.running else {
            return;
        };
        let mut done = false;
        while let Ok(event) = running.rx.try_recv() {
            match event {
                Event::Found { id, found } => {
                    self.found.insert(id, found);
                }
                Event::Progress { done, of } => {
                    self.done = done;
                    self.of = of;
                }
                Event::Done => done = true,
            }
        }
        if done {
            self.running = None;
            self.searching = false;
        }
    }

    /// The box was cleared (or the project changed): stop, forget what was found, and
    /// don't start a search that was waiting for the pause.
    pub fn clear(&mut self) {
        self.edited_at = None;
        self.stop_and_forget();
    }

    fn stop_and_forget(&mut self) {
        self.running = None;
        self.searching = false;
        self.found.clear();
        self.done = 0;
        self.of = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;
    use std::path::PathBuf;

    fn prompt(text: &str) -> String {
        let v = serde_json::json!({
            "type": "user", "isSidechain": false,
            "message": {"role": "user", "content": text},
            "timestamp": "2026-12-05T10:00:00.000Z"
        });
        format!("{v}\n")
    }

    fn two_sessions(dir: &TempDir) -> Vec<(String, PathBuf)> {
        let (a, b) = (dir.path().join("a.jsonl"), dir.path().join("b.jsonl"));
        fs::write(&a, prompt("tidy the css")).unwrap();
        fs::write(&b, prompt("fix the login bug")).unwrap();
        vec![("a".into(), a), ("b".into(), b)]
    }

    /// Poll until the search ends (or 5 s pass).
    fn finish(m: &mut MessageSearch) {
        let until = Instant::now() + Duration::from_secs(5);
        while m.searching && Instant::now() < until {
            m.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_search_waits_for_the_pause_then_finds() {
        let dir = TempDir::new("msearch-pause");
        let files = two_sessions(&dir);
        let ctx = egui::Context::default();
        let mut m = MessageSearch::default();
        let t0 = Instant::now();
        m.edited(t0);
        let wait = m.tick(
            "login",
            || files.clone(),
            t0 + Duration::from_millis(100),
            &ctx,
        );
        assert!(wait.is_some());
        assert!(!m.searching);
        let wait = m.tick(
            "login",
            || files.clone(),
            t0 + Duration::from_millis(310),
            &ctx,
        );
        assert_eq!(wait, None);
        assert!(m.searching);
        finish(&mut m);
        assert!(!m.searching);
        assert_eq!(m.found.keys().collect::<Vec<_>>(), ["b"]);
        assert_eq!((m.done, m.of), (2, 2));
    }

    #[test]
    fn a_one_character_query_does_not_search() {
        let dir = TempDir::new("msearch-short");
        let files = two_sessions(&dir);
        let ctx = egui::Context::default();
        let mut m = MessageSearch::default();
        let t0 = Instant::now();
        m.edited(t0);
        m.tick("a", || files.clone(), t0 + PAUSE, &ctx);
        assert!(!m.searching);
        assert!(m.found.is_empty());
    }

    #[test]
    fn a_cleared_search_drops_late_results() {
        let dir = TempDir::new("msearch-clear");
        let big = dir.path().join("big.jsonl");
        let body: String = (0..20_000).map(|i| prompt(&format!("bug {i}"))).collect();
        fs::write(&big, body).unwrap();
        let files = vec![("big".to_owned(), big)];
        let ctx = egui::Context::default();
        let mut m = MessageSearch::default();
        let t0 = Instant::now();
        m.edited(t0);
        m.tick("bug", || files.clone(), t0 + PAUSE, &ctx);
        assert!(m.searching);
        m.clear();
        std::thread::sleep(Duration::from_millis(200));
        m.poll();
        assert!(m.found.is_empty());
        assert!(!m.searching);
        // Nothing waits to start either.
        assert_eq!(m.tick("bug", || files.clone(), t0 + PAUSE * 4, &ctx), None);
        assert!(!m.searching);
    }
}
