//! Finding text in the prompts you typed and in Claude's replies, one session file at a
//! time. Tool calls, tool output, thinking, compaction summaries and subagent messages are
//! not searched.

use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::record::{Record, prompt_text, reply_text};
use crate::time::parse_timestamp_ms;

/// Matching messages kept per session (all of them are counted).
pub const HITS_KEPT: usize = 50;
/// A message is cut to about this many characters, around its first match.
pub const MESSAGE_CHARS: usize = 20_000;
/// When the first match is past this character, the cut starts [`LEAD`] characters before it.
const KEEP_START: usize = 19_000;
const LEAD: usize = 200;
/// Check for cancelling this often (lines).
const CANCEL_EVERY: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    You,
    Claude,
}

/// A message with a match.
#[derive(Clone, Debug, PartialEq)]
pub struct MessageHit {
    pub who: Who,
    /// When it was written, in Unix milliseconds.
    pub at_ms: Option<i64>,
    /// The message, cut to about [`MESSAGE_CHARS`] characters around its first match.
    pub text: String,
    /// Where the matches are in `text`.
    pub ranges: Vec<Range<usize>>,
}

/// A session file's matching messages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileMatches {
    /// The first [`HITS_KEPT`].
    pub hits: Vec<MessageHit>,
    /// Matching messages, including those not kept.
    pub total: usize,
}

/// What to look for: the query as one phrase, ignoring case.
pub struct Needle {
    /// Over the raw line: the query written the way JSON writes it, so a quote or a
    /// backslash in it still finds the line.
    raw: regex::bytes::Regex,
    /// Over a message's text.
    text: regex::Regex,
}

impl Needle {
    /// None for a query under 2 characters (after trimming).
    pub fn new(query: &str) -> Option<Needle> {
        let q = query.trim();
        if q.chars().count() < 2 {
            return None;
        }
        let json = serde_json::to_string(q).ok()?;
        let json = &json[1..json.len() - 1];
        let raw = regex::bytes::RegexBuilder::new(&regex::escape(json))
            .case_insensitive(true)
            .build()
            .ok()?;
        let text = regex::RegexBuilder::new(&regex::escape(q))
            .case_insensitive(true)
            .build()
            .ok()?;
        Some(Needle { raw, text })
    }

    fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        self.text
            .find_iter(text)
            .filter(|m| !m.is_empty())
            .map(|m| m.range())
            .collect()
    }
}

/// The messages in `path` that match. Reads one line at a time; lines that can't hold a
/// match are skipped without parsing. Stops early (with nothing found) once `cancel` is set.
pub fn search_file(path: &Path, needle: &Needle, cancel: &AtomicBool) -> io::Result<FileMatches> {
    let mut reader = BufReader::with_capacity(256 * 1024, File::open(path)?);
    let mut line = Vec::new();
    let mut found = FileMatches::default();
    for n in 0.. {
        if n % CANCEL_EVERY == 0 && cancel.load(Ordering::Relaxed) {
            return Ok(FileMatches::default());
        }
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if !needle.raw.is_match(&line) {
            continue;
        }
        let Ok(rec) = serde_json::from_slice::<Record>(line.trim_ascii()) else {
            continue;
        };
        let (who, text) = match rec.kind {
            Some("user") => (Who::You, prompt_text(&rec)),
            Some("assistant") => (Who::Claude, reply_text(&rec)),
            _ => continue,
        };
        let Some(text) = text.filter(|t| needle.text.is_match(t)) else {
            continue;
        };
        found.total += 1;
        if found.hits.len() < HITS_KEPT {
            let text = cut(&text, needle);
            found.hits.push(MessageHit {
                who,
                at_ms: rec.timestamp.and_then(parse_timestamp_ms),
                ranges: needle.ranges(&text),
                text,
            });
        }
    }
    Ok(found)
}

/// At most about [`MESSAGE_CHARS`] characters of `text`: from the start, unless the first
/// match is far in; then from a little before it. A cut end gets "…".
fn cut(text: &str, needle: &Needle) -> String {
    if text.chars().count() <= MESSAGE_CHARS {
        return text.to_owned();
    }
    let first = needle.text.find(text).map_or(0, |m| m.start());
    let first_char = text[..first].chars().count();
    let (lead, rest) = if first_char < KEEP_START {
        ("", text)
    } else {
        ("…", &text[byte_at(text, first_char - LEAD)..])
    };
    let end = byte_at(rest, MESSAGE_CHARS);
    let tail = if end < rest.len() { "…" } else { "" };
    format!("{lead}{}{tail}", &rest[..end])
}

/// The byte where character `n` starts (the length when there are fewer).
fn byte_at(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}
