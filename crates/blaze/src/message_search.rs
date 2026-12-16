//! The sessions search box also looks through every message of the open project's
//! sessions, once typing pauses.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use blaze_sessions::messages::{FileMatches, Needle};

use crate::workers::session_search::{Event, Running, start};

/// Typing must pause this long before the messages are searched.
pub const PAUSE: Duration = Duration::from_millis(300);
/// Text kept from matching messages, across all sessions. Past it, a session keeps only its
/// first match (every match is still counted).
const KEPT_BYTES: usize = 8 * 1024 * 1024;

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
    /// Bytes of message text in `found`.
    kept: usize,
    edited_at: Option<Instant>,
    running: Option<Running>,
}

impl MessageSearch {
    /// The query changed: what was found for the old one goes at once, and a new search
    /// starts once typing pauses.
    pub fn edited(&mut self, now: Instant) {
        self.stop_and_forget();
        self.edited_at = Some(now);
    }

    /// A search is running, or will start once typing pauses (`query` is long enough).
    pub fn busy(&self, query: &str) -> bool {
        self.searching || (self.edited_at.is_some() && Needle::new(query).is_some())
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
        let events: Vec<Event> = running.rx.try_iter().collect();
        let mut done = false;
        for event in events {
            match event {
                Event::Found { id, found } => self.keep(id, found, KEPT_BYTES),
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

    /// Keep a session's matches; past `budget` bytes of text in all, only its first.
    fn keep(&mut self, id: String, mut found: FileMatches, budget: usize) {
        let size = |f: &FileMatches| f.hits.iter().map(|h| h.text.len()).sum::<usize>();
        if self.kept + size(&found) > budget {
            found.hits.truncate(1);
        }
        self.kept += size(&found);
        self.found.insert(id, found);
    }

    fn stop_and_forget(&mut self) {
        self.running = None;
        self.searching = false;
        self.kept = 0;
        self.found.clear();
        self.done = 0;
        self.of = 0;
    }
}

#[cfg(test)]
// One match in a line is the usual case here, not a mistaken range.
#[allow(clippy::single_range_in_vec_init)]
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

    fn matches(hits: usize, chars: usize) -> FileMatches {
        use blaze_sessions::messages::{MessageHit, Who};
        let hit = MessageHit {
            who: Who::You,
            at_ms: None,
            text: format!("bug{}", "x".repeat(chars - 3)),
            ranges: vec![0..3],
        };
        FileMatches {
            hits: vec![hit; hits],
            total: hits + 5,
        }
    }

    #[test]
    fn past_the_memory_budget_a_session_keeps_only_its_first_match() {
        let mut m = MessageSearch::default();
        // 50 × 1,000 bytes fit a 60,000-byte budget; the next 50 don't.
        m.keep("a".into(), matches(50, 1_000), 60_000);
        m.keep("b".into(), matches(50, 1_000), 60_000);
        assert_eq!(m.found["a"].hits.len(), 50);
        assert_eq!(m.found["b"].hits.len(), 1);
        assert_eq!(m.found["b"].total, 55, "every match is still counted");
        // Forgetting the results frees the budget.
        m.clear();
        m.keep("c".into(), matches(50, 1_000), 60_000);
        assert_eq!(m.found["c"].hits.len(), 50);
    }

    #[test]
    fn typing_drops_the_old_results_at_once_and_counts_as_searching() {
        let dir = TempDir::new("msearch-typing");
        let files = two_sessions(&dir);
        let ctx = egui::Context::default();
        let mut m = MessageSearch::default();
        let t0 = Instant::now();
        m.edited(t0);
        m.tick("login", || files.clone(), t0 + PAUSE, &ctx);
        finish(&mut m);
        assert!(!m.found.is_empty());
        assert!(!m.busy("login"));

        // More typing: the "login" results go, and the pause counts as searching.
        m.edited(t0 + PAUSE * 2);
        assert!(m.found.is_empty());
        assert!(m.busy("login page"));
        // Too short to search: not busy.
        assert!(!m.busy("l"));
    }
}
