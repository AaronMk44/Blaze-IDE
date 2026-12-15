//! Find in files: searches the project's files on a thread of its own, one per search.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use regex::Regex;

use crate::files::find::excerpt;
use crate::files::listing::{from_relative, list_all};
use crate::files::load::looks_binary;
use crate::workers::files::ALL_FILES_CAP;

/// Bigger files are skipped.
pub const FILE_LIMIT: u64 = 2 * 1024 * 1024;
/// The search stops after this many matches.
pub const MATCH_CAP: usize = 5_000;
/// A result line is cut to about this many characters around its first match.
pub const EXCERPT_CHARS: usize = 200;
/// After the first file with matches (sent at once), what was found goes out this often.
const BATCH_EVERY: Duration = Duration::from_millis(100);

/// One line with matches.
#[derive(Clone, Debug, PartialEq)]
pub struct LineHit {
    /// 1-based.
    pub line: u32,
    /// The line as shown (see [`excerpt`]).
    pub text: String,
    /// Where the matches are in `text`.
    pub ranges: Vec<Range<usize>>,
    /// Matches on the line, including any cut off from `text`.
    pub count: usize,
}

/// A file's matching lines.
#[derive(Clone, Debug, PartialEq)]
pub struct FileHits {
    /// Relative to the project, with `/`.
    pub path: String,
    pub lines: Vec<LineHit>,
}

impl FileHits {
    /// Matches in the file (a line can have several, not all of them in its excerpt).
    pub fn count(&self) -> usize {
        self.lines.iter().map(|l| l.count).sum()
    }
}

pub enum Event {
    Found(Vec<FileHits>),
    /// The search ended (not sent once cancelled). `capped`: it stopped at [`MATCH_CAP`].
    Done {
        capped: bool,
    },
}

/// Search every file Ctrl+P lists, in path order, sending what's found in batches. Checks
/// `cancel` before each file. Returns true if it stopped at [`MATCH_CAP`] with more to find.
pub fn search(
    root: &Path,
    regex: &Regex,
    cancel: &AtomicBool,
    send: &mut dyn FnMut(Vec<FileHits>),
) -> bool {
    let all = list_all(root, ALL_FILES_CAP);
    let mut batch = Vec::new();
    let mut sent_at: Option<Instant> = None;
    let mut total = 0;
    let mut capped = false;
    for relative in &all.files {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let path = from_relative(root, relative);
        let Some((lines, more)) = search_file(&path, regex, MATCH_CAP - total) else {
            continue;
        };
        if !lines.is_empty() {
            let hits = FileHits {
                path: relative.clone(),
                lines,
            };
            total += hits.count();
            batch.push(hits);
            if sent_at.is_none_or(|at| at.elapsed() >= BATCH_EVERY) {
                send(std::mem::take(&mut batch));
                sent_at = Some(Instant::now());
            }
        }
        if more {
            capped = true;
            break;
        }
    }
    if !batch.is_empty() && !cancel.load(Ordering::Relaxed) {
        send(batch);
    }
    capped
}

/// A file's matching lines, at most `room` matches. None for a file that is skipped
/// (unreadable, too big, binary). The flag: there were more matches than `room`.
fn search_file(path: &Path, regex: &Regex, room: usize) -> Option<(Vec<LineHit>, bool)> {
    if std::fs::metadata(path).ok()?.len() > FILE_LIMIT {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if looks_binary(&bytes) {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let mut lines = Vec::new();
    let mut count = 0;
    for (i, line) in text.lines().enumerate() {
        let mut ranges: Vec<Range<usize>> = regex
            .find_iter(line)
            .filter(|m| !m.is_empty())
            .map(|m| m.range())
            .collect();
        if ranges.is_empty() {
            continue;
        }
        let more = count + ranges.len() > room;
        ranges.truncate(room - count);
        count += ranges.len();
        if !ranges.is_empty() {
            let count = ranges.len();
            let (text, ranges) = excerpt(line, &ranges, EXCERPT_CHARS);
            lines.push(LineHit {
                line: i as u32 + 1,
                text,
                ranges,
                count,
            });
        }
        if more {
            return Some((lines, true));
        }
    }
    Some((lines, false))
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

/// Start searching `root` for `regex`. Results arrive on `rx`; `ctx` is woken for each.
pub fn start(root: PathBuf, regex: Regex, ctx: egui::Context) -> Running {
    let (tx, rx) = crossbeam_channel::unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let spawned = std::thread::Builder::new()
        .name("blaze-search".into())
        .spawn(move || {
            let capped = search(&root, &regex, &stop, &mut |batch| {
                let _ = tx.send(Event::Found(batch));
                ctx.request_repaint();
            });
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send(Event::Done { capped });
                ctx.request_repaint();
            }
        });
    if let Err(e) = spawned {
        log::warn!("couldn't start a search: {e}");
    }
    Running { rx, cancel }
}

#[cfg(test)]
// One match in a line is the usual case here, not a mistaken range.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::files::find::{FindOptions, compile};
    use crate::testutil::TempDir;
    use std::fs;

    fn needle() -> Regex {
        compile("needle", FindOptions::default()).unwrap()
    }

    /// Everything `search` sends, and whether it stopped at the cap.
    fn run(root: &Path, regex: &Regex) -> (Vec<FileHits>, bool) {
        let mut all = Vec::new();
        let cancel = AtomicBool::new(false);
        let capped = search(root, regex, &cancel, &mut |batch| all.extend(batch));
        (all, capped)
    }

    fn paths(hits: &[FileHits]) -> Vec<&str> {
        hits.iter().map(|f| f.path.as_str()).collect()
    }

    #[test]
    fn every_match_on_a_long_line_is_counted() {
        let t = TempDir::new("search-long-line");
        fs::write(t.path().join("a.txt"), "needle ".repeat(101)).unwrap();
        let (hits, _) = run(t.path(), &needle());
        assert_eq!(hits[0].count(), 101);
    }

    #[test]
    fn matches_come_grouped_by_file_in_path_order() {
        let t = TempDir::new("search-order");
        fs::create_dir_all(t.path().join("a")).unwrap();
        fs::write(t.path().join("b.rs"), "x needle").unwrap();
        fs::write(t.path().join("a/c.rs"), "needle\nno\nneedle needle").unwrap();
        let (hits, capped) = run(t.path(), &needle());
        assert!(!capped);
        assert_eq!(paths(&hits), ["a/c.rs", "b.rs"]);
        let lines: Vec<u32> = hits[0].lines.iter().map(|l| l.line).collect();
        assert_eq!(lines, [1, 3]);
        assert_eq!(hits[0].count(), 3);
        assert_eq!(
            hits[1].lines[0],
            LineHit {
                line: 1,
                text: "x needle".into(),
                ranges: vec![2..8],
                count: 1,
            }
        );
    }

    #[test]
    fn ignored_and_git_files_are_skipped() {
        let t = TempDir::new("search-ignored");
        let root = t.path();
        for dir in [".git", "target", "src"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".git/HEAD"), "").unwrap();
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        for file in ["target/out.rs", ".git/config", "src/main.rs"] {
            fs::write(root.join(file), "needle").unwrap();
        }
        assert_eq!(paths(&run(root, &needle()).0), ["src/main.rs"]);
    }

    #[test]
    fn binary_and_big_files_are_skipped() {
        let t = TempDir::new("search-skip");
        let root = t.path();
        fs::write(root.join("bin.dat"), b"needle\0rest").unwrap();
        let big = format!("needle\n{}", "x".repeat(FILE_LIMIT as usize));
        fs::write(root.join("big.txt"), big).unwrap();
        fs::write(root.join("ok.txt"), "needle").unwrap();
        assert_eq!(paths(&run(root, &needle()).0), ["ok.txt"]);
    }

    #[test]
    fn the_search_stops_at_5000_matches() {
        let t = TempDir::new("search-cap");
        fs::write(t.path().join("many.txt"), "x\n".repeat(6000)).unwrap();
        let x = compile("x", FindOptions::default()).unwrap();
        let (hits, capped) = run(t.path(), &x);
        assert!(capped);
        assert_eq!(hits.iter().map(FileHits::count).sum::<usize>(), MATCH_CAP);
    }

    #[test]
    fn a_cancelled_search_stops_between_files() {
        let t = TempDir::new("search-cancel");
        for i in 0..50 {
            fs::write(t.path().join(format!("f{i:02}.txt")), "needle").unwrap();
        }
        let cancel = AtomicBool::new(false);
        let mut sent = 0;
        search(t.path(), &needle(), &cancel, &mut |batch| {
            sent += batch.len();
            cancel.store(true, Ordering::Relaxed);
        });
        assert!(sent < 50, "{sent} files sent after cancelling");
    }

    #[test]
    fn crlf_and_latin1_files_are_searched() {
        let t = TempDir::new("search-text");
        fs::write(t.path().join("crlf.txt"), "a needle\r\nb").unwrap();
        fs::write(t.path().join("latin1.txt"), b"caf\xe9 needle").unwrap();
        let (hits, _) = run(t.path(), &needle());
        assert_eq!(paths(&hits), ["crlf.txt", "latin1.txt"]);
        assert_eq!(hits[0].lines[0].text, "a needle");
        assert_eq!(hits[1].count(), 1);
    }

    #[test]
    fn start_streams_then_says_done() {
        let t = TempDir::new("search-start");
        fs::write(t.path().join("a.txt"), "needle").unwrap();
        let running = start(t.path().to_path_buf(), needle(), egui::Context::default());
        let mut files = Vec::new();
        loop {
            match running
                .rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("an event")
            {
                Event::Found(batch) => files.extend(batch),
                Event::Done { capped } => {
                    assert!(!capped);
                    break;
                }
            }
        }
        assert_eq!(paths(&files), ["a.txt"]);
    }
}
