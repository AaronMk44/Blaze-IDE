//! Reading one session file (`<session-id>.jsonl`).
//!
//! Files can be 100+ MB, so we read the start (until the first prompt is found) and the
//! last 64 KB (titles and the current git branch are re-written there), never the middle.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::time::parse_timestamp_ms;

/// First read from the start of the file.
const HEAD: usize = 64 * 1024;
/// Further reads from the start, only while no prompt has been found yet.
const MORE: usize = 256 * 1024;
/// Stop looking for the first prompt after this many bytes.
const MAX_HEAD: u64 = 8 * 1024 * 1024;
/// Read from the end. Real files had their last title up to ~32 KB from the end.
const TAIL: u64 = 64 * 1024;

const TITLE_MAX: usize = 80;
const PREVIEW_MAX: usize = 200;

/// What Blaze shows about one Claude Code session.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionMeta {
    /// Session id (the file name without `.jsonl`).
    pub id: String,
    /// The `.jsonl` file.
    pub file: PathBuf,
    /// Folder the session was started in (its first recorded `cwd`).
    pub cwd: PathBuf,
    /// `/rename` title, else Claude's AI title, else the first prompt (≤ 80 chars).
    pub title: String,
    /// First line of the first prompt you typed (≤ 200 chars).
    pub first_message: String,
    /// Git branch at the latest record we read.
    pub git_branch: Option<String>,
    /// First timestamp in the file, in Unix milliseconds.
    pub started_ms: Option<i64>,
    /// File modification time.
    pub last_activity: SystemTime,
    /// File size in bytes.
    pub size: u64,
    /// The model that wrote the latest reply we read (e.g. `claude-opus-5-5`, or the name of
    /// a local model). None when no reply is in the parts of the file we read.
    pub model: Option<String>,
}

impl SessionMeta {
    /// Case-insensitive search in the title and first message. Empty query matches all.
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty()
            || self.title.to_lowercase().contains(&q)
            || self.first_message.to_lowercase().contains(&q)
    }
}

/// Read the session metadata from a `.jsonl` file.
///
/// Returns `Ok(None)` for files that aren't a user session: no prompt typed by a person,
/// or only sidechain (subagent) records.
pub fn read_session(path: &Path) -> io::Result<Option<SessionMeta>> {
    let meta = std::fs::metadata(path)?;
    let size = meta.len();
    let mut file = File::open(path)?;
    let mut acc = Collected::default();

    // Start of the file, until we have the first prompt (or hit the limit).
    let mut pos: u64 = 0;
    let mut pending: Vec<u8> = Vec::new(); // an incomplete last line
    let mut reached_end = false;
    loop {
        let want = if pos == 0 { HEAD } else { MORE };
        let mut chunk = Vec::with_capacity(want);
        let n = (&mut file).take(want as u64).read_to_end(&mut chunk)?;
        if n == 0 {
            acc.line(&pending);
            reached_end = true;
            break;
        }
        pos += n as u64;
        pending.extend_from_slice(&chunk);
        if let Some(last_nl) = pending.iter().rposition(|b| *b == b'\n') {
            for line in pending[..last_nl].split(|b| *b == b'\n') {
                acc.line(line);
            }
            pending.drain(..=last_nl);
        }
        if pos >= size {
            acc.line(&pending);
            reached_end = true;
            break;
        }
        if acc.first_message.is_some() || pos >= MAX_HEAD {
            break;
        }
    }

    // End of the file: latest titles and branch.
    if !reached_end {
        let start = pos.max(size.saturating_sub(TAIL));
        let mut tail = Vec::new();
        if start == pos {
            tail.append(&mut pending);
        }
        file.seek(SeekFrom::Start(start))?;
        file.read_to_end(&mut tail)?;
        let mut lines = tail.split(|b| *b == b'\n');
        if start > pos {
            lines.next(); // we landed mid-line
        }
        for line in lines {
            acc.line(line);
        }
    }

    let (Some(first_message), Some(cwd)) = (acc.first_message, acc.cwd) else {
        return Ok(None);
    };
    let title = [acc.custom_title, acc.ai_title, acc.summary]
        .into_iter()
        .flatten()
        .map(|t| t.trim().to_owned())
        .find(|t| !t.is_empty())
        .unwrap_or_else(|| first_message.clone());

    Ok(Some(SessionMeta {
        id: path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        file: path.to_path_buf(),
        cwd: PathBuf::from(cwd),
        title: cut(&title, TITLE_MAX),
        first_message,
        git_branch: acc.git_branch,
        started_ms: acc.started_ms,
        last_activity: meta.modified()?,
        size,
        model: acc.model,
    }))
}

/// The fields we read from each line. Everything else is ignored, and a line that doesn't
/// fit (bad JSON, wrong field types) is skipped.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Record<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    cwd: Option<String>,
    #[serde(rename = "gitBranch")]
    git_branch: Option<String>,
    timestamp: Option<&'a str>,
    #[serde(rename = "isMeta")]
    is_meta: Option<bool>,
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<bool>,
    #[serde(rename = "isCompactSummary")]
    is_compact_summary: Option<bool>,
    #[serde(rename = "isVisibleInTranscriptOnly")]
    transcript_only: Option<bool>,
    #[serde(rename = "turnOrigin")]
    turn_origin: Option<&'a str>,
    /// Kept raw: only parsed for user records that might be the first prompt.
    #[serde(borrow)]
    message: Option<&'a RawValue>,
    #[serde(rename = "aiTitle")]
    ai_title: Option<String>,
    #[serde(rename = "customTitle")]
    custom_title: Option<String>,
    summary: Option<String>,
}

#[derive(Default)]
struct Collected {
    cwd: Option<String>,
    started_ms: Option<i64>,
    first_message: Option<String>,
    git_branch: Option<String>,
    ai_title: Option<String>,
    custom_title: Option<String>,
    summary: Option<String>,
    model: Option<String>,
}

impl Collected {
    /// Take what we need from one line. Lines arrive in file order.
    fn line(&mut self, line: &[u8]) {
        let line = line.trim_ascii();
        if line.is_empty() {
            return;
        }
        let Ok(rec) = serde_json::from_slice::<Record>(line) else {
            return;
        };
        if self.cwd.is_none() {
            self.cwd = rec.cwd.clone().filter(|c| !c.is_empty());
        }
        if self.started_ms.is_none() {
            self.started_ms = rec.timestamp.and_then(parse_timestamp_ms);
        }
        if let Some(branch) = rec.git_branch.as_ref().filter(|b| !b.is_empty()) {
            self.git_branch = Some(branch.clone());
        }
        match rec.kind {
            Some("ai-title") => keep_latest(&mut self.ai_title, rec.ai_title.clone()),
            Some("custom-title") => keep_latest(&mut self.custom_title, rec.custom_title.clone()),
            Some("summary") => keep_latest(&mut self.summary, rec.summary.clone()),
            Some("user") if self.first_message.is_none() => {
                self.first_message = typed_prompt(&rec);
            }
            Some("assistant") if rec.is_sidechain != Some(true) => {
                keep_latest(&mut self.model, reply_model(&rec));
            }
            _ => {}
        }
    }
}

fn keep_latest(slot: &mut Option<String>, value: Option<String>) {
    if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
        *slot = Some(v);
    }
}

/// The model named in a reply. Replies Claude Code writes itself (`<synthetic>`, for an
/// error or an interrupted turn) name no model.
fn reply_model(rec: &Record<'_>) -> Option<String> {
    #[derive(Deserialize)]
    struct Reply {
        model: Option<String>,
    }
    let reply: Reply = serde_json::from_str(rec.message?.get()).ok()?;
    reply.model.filter(|m| !m.starts_with('<'))
}

/// The first line of a prompt a person typed, or `None` for everything else: meta records,
/// command wrappers and injected context (start with `<`), tool results, compaction
/// summaries, messages from other agents, and subagent (sidechain) records.
fn typed_prompt(rec: &Record<'_>) -> Option<String> {
    let flagged = [
        rec.is_meta,
        rec.is_sidechain,
        rec.is_compact_summary,
        rec.transcript_only,
    ];
    if flagged.contains(&Some(true)) {
        return None;
    }
    if rec.turn_origin.is_some_and(|o| o != "human") {
        return None;
    }
    let message: serde_json::Value = serde_json::from_str(rec.message?.get()).ok()?;
    let text = match message.get("content")? {
        serde_json::Value::String(s) => s.as_str(),
        serde_json::Value::Array(blocks) => {
            if blocks.iter().any(|b| block_type(b) == Some("tool_result")) {
                return None;
            }
            blocks
                .iter()
                .find(|b| block_type(b) == Some("text"))?
                .get("text")?
                .as_str()?
        }
        _ => return None,
    };
    let text = text.trim_start();
    if text.is_empty() || text.starts_with('<') {
        return None;
    }
    let first_line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(cut(first_line, PREVIEW_MAX))
}

fn block_type(block: &serde_json::Value) -> Option<&str> {
    block.get("type").and_then(|t| t.as_str())
}

/// At most `max` characters; longer text ends with "…".
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}
