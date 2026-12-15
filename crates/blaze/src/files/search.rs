//! The Search tab's state: the query, its toggles, and what the running search found.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use super::find::{FindOptions, compile, thousands};
use crate::workers::search::{Event, FileHits, MATCH_CAP, Running, start};

/// A search starts once typing has paused this long.
pub const PAUSE: Duration = Duration::from_millis(250);

/// One project's Search tab.
#[derive(Default)]
pub struct SearchPanel {
    pub query: String,
    pub opts: FindOptions,
    /// Why the query can't be used (a bad regular expression).
    pub error: Option<String>,
    /// Files with matches, in path order; grows while the search runs.
    pub results: Vec<FileHits>,
    /// Matches in `results`.
    pub total: usize,
    /// The search stopped at [`MATCH_CAP`].
    pub capped: bool,
    pub searching: bool,
    /// Files whose lines are hidden (relative paths).
    pub folded: HashSet<String>,
    /// Give the search box the keyboard (with its text selected) when next drawn.
    pub focus: bool,
    /// The search box had the keyboard at the end of the last frame.
    pub keys: bool,
    edited_at: Option<Instant>,
    running: Option<Running>,
}

impl SearchPanel {
    /// The query or a toggle changed: search again once typing pauses.
    pub fn edited(&mut self, now: Instant) {
        self.edited_at = Some(now);
    }

    /// Enter in the box: search now, without waiting for a pause.
    pub fn search_now(&mut self, now: Instant) {
        self.edited_at = Some(now.checked_sub(PAUSE).unwrap_or(now));
    }

    /// Start the search once typing has paused. Returns how long until it should be called
    /// again, while it waits.
    pub fn tick(&mut self, root: &Path, now: Instant, ctx: &egui::Context) -> Option<Duration> {
        let due = self.edited_at? + PAUSE;
        if now < due {
            return Some(due - now);
        }
        self.edited_at = None;
        // Dropping the old search stops it; nothing more of it arrives.
        self.running = None;
        self.searching = false;
        self.results.clear();
        self.total = 0;
        self.capped = false;
        self.error = None;
        self.folded.clear();
        if self.query.is_empty() {
            return None;
        }
        match compile(&self.query, self.opts) {
            Ok(regex) => {
                self.running = Some(start(root.to_path_buf(), regex, ctx.clone()));
                self.searching = true;
            }
            Err(e) => self.error = Some(e),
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
                Event::Found(files) => {
                    self.total += files.iter().map(FileHits::count).sum::<usize>();
                    self.results.extend(files);
                }
                Event::Done { capped } => {
                    self.capped = capped;
                    done = true;
                }
            }
        }
        if done {
            self.running = None;
            self.searching = false;
        }
    }

    /// The tab closed: stop searching. A search cut short runs again when the tab is back.
    pub fn stop(&mut self) {
        if self.running.take().is_some() {
            self.searching = false;
            self.edited_at = Some(Instant::now());
        }
    }

    /// The line under the search box: what was found so far.
    pub fn summary(&self) -> String {
        if self.capped {
            return format!(
                "Showing the first {} matches. Narrow the search.",
                thousands(MATCH_CAP)
            );
        }
        if self.results.is_empty() {
            return match (self.searching, self.query.is_empty()) {
                (true, _) => "Searching…".into(),
                (false, true) => String::new(),
                (false, false) => "No matches".into(),
            };
        }
        let matches = if self.total == 1 { "match" } else { "matches" };
        let files = if self.results.len() == 1 {
            "file"
        } else {
            "files"
        };
        format!(
            "{} {matches} in {} {files}",
            thousands(self.total),
            thousands(self.results.len())
        )
    }
}

#[cfg(test)]
// One match in a line is the usual case here, not a mistaken range.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use crate::workers::search::LineHit;
    use std::fs;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn typing_waits_for_a_pause() {
        let t = TempDir::new("panel-pause");
        let ctx = egui::Context::default();
        let mut panel = SearchPanel {
            query: "needle".into(),
            ..Default::default()
        };
        let t0 = Instant::now();
        panel.edited(t0);
        let wait = panel.tick(t.path(), t0 + 100 * MS, &ctx);
        assert!(!panel.searching);
        assert_eq!(wait, Some(150 * MS));
        panel.tick(t.path(), t0 + 300 * MS, &ctx);
        assert!(panel.searching);
    }

    #[test]
    fn an_empty_query_clears_results_and_searches_nothing() {
        let t = TempDir::new("panel-empty");
        let ctx = egui::Context::default();
        let mut panel = SearchPanel {
            results: vec![one_hit("a.rs")],
            total: 1,
            ..Default::default()
        };
        let t0 = Instant::now();
        panel.edited(t0);
        panel.tick(t.path(), t0 + 300 * MS, &ctx);
        assert!(panel.results.is_empty());
        assert!(!panel.searching);
        assert_eq!(panel.summary(), "");
    }

    #[test]
    fn a_bad_pattern_shows_its_error_and_no_results() {
        let t = TempDir::new("panel-bad");
        let ctx = egui::Context::default();
        let mut panel = SearchPanel {
            query: "(".into(),
            results: vec![one_hit("a.rs")],
            ..Default::default()
        };
        panel.opts.regex = true;
        let t0 = Instant::now();
        panel.edited(t0);
        panel.tick(t.path(), t0 + 300 * MS, &ctx);
        assert_eq!(panel.error.as_deref(), Some("unclosed group"));
        assert!(panel.results.is_empty());
        assert!(!panel.searching);
    }

    #[test]
    fn results_from_a_replaced_search_never_show() {
        let t = TempDir::new("panel-replace");
        for i in 0..200 {
            fs::write(t.path().join(format!("old{i:03}.txt")), "old").unwrap();
        }
        fs::write(t.path().join("zz-new.txt"), "new").unwrap();
        let ctx = egui::Context::default();
        let mut panel = SearchPanel {
            query: "old".into(),
            ..Default::default()
        };
        let t0 = Instant::now();
        panel.edited(t0);
        panel.tick(t.path(), t0 + 300 * MS, &ctx);
        panel.query = "new".into();
        panel.edited(t0 + 300 * MS);
        panel.tick(t.path(), t0 + 600 * MS, &ctx);
        let end = Instant::now() + Duration::from_secs(10);
        while panel.searching && Instant::now() < end {
            std::thread::sleep(5 * MS);
            panel.poll();
        }
        assert!(!panel.searching, "the search didn't finish");
        let paths: Vec<&str> = panel.results.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["zz-new.txt"]);
        assert_eq!(panel.total, 1);
    }

    #[test]
    fn the_summary_says_what_was_found() {
        let mut panel = SearchPanel {
            query: "x".into(),
            searching: true,
            ..Default::default()
        };
        assert_eq!(panel.summary(), "Searching…");
        panel.searching = false;
        assert_eq!(panel.summary(), "No matches");
        panel.results = vec![one_hit("a.rs")];
        panel.total = 1;
        assert_eq!(panel.summary(), "1 match in 1 file");
        panel.results = vec![one_hit("a.rs"), one_hit("b.rs"), one_hit("c.rs")];
        panel.total = 12;
        assert_eq!(panel.summary(), "12 matches in 3 files");
        panel.capped = true;
        assert_eq!(
            panel.summary(),
            "Showing the first 5,000 matches. Narrow the search."
        );
    }

    fn one_hit(path: &str) -> FileHits {
        FileHits {
            path: path.into(),
            lines: vec![LineHit {
                line: 1,
                text: "x".into(),
                ranges: vec![0..1],
                count: 1,
            }],
        }
    }
}
