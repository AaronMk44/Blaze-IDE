//! Adding up what a session used: the `usage` record on each of Claude's replies.
//!
//! Files grow while Claude works and can be 100+ MB, so a [`FileCount`] remembers how far
//! it read and reads only what was added since. Claude Code writes one reply over several
//! lines (one per content block) with the same message id; it is counted once, with the
//! largest numbers seen for it.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use serde::Deserialize;

use crate::prices::{Reply, Tokens, model_name, reply_cost};

/// Read this much at a time.
const CHUNK: usize = 1024 * 1024;
/// Message ids remembered for spotting a reply's later lines.
const RECENT: usize = 16;
/// The key for replies that don't say which model wrote them.
const NO_MODEL: &str = "unknown model";

/// One model's share of a session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelTotals {
    pub tokens: Tokens,
    /// USD at API prices; 0 when the model has no price.
    pub cost: f64,
    /// Blaze has a price for the model.
    pub priced: bool,
}

/// What a session (or several) used, per model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// Keyed by the model's name ("Opus 5.5"), or its id when Blaze has no price for it.
    pub models: BTreeMap<String, ModelTotals>,
}

impl Usage {
    pub fn tokens(&self) -> Tokens {
        let mut sum = Tokens::default();
        for m in self.models.values() {
            sum.add(&m.tokens);
        }
        sum
    }

    /// USD at API prices, for the models Blaze has a price for.
    pub fn cost(&self) -> f64 {
        self.models.values().map(|m| m.cost).sum()
    }

    /// Some model has a price.
    pub fn priced(&self) -> bool {
        self.models.values().any(|m| m.priced)
    }

    /// Models without a price (their tokens are counted, their cost isn't).
    pub fn unpriced(&self) -> Vec<&str> {
        self.models
            .iter()
            .filter(|(_, m)| !m.priced)
            .map(|(k, _)| k.as_str())
            .collect()
    }

    /// No tokens and no web searches.
    pub fn is_empty(&self) -> bool {
        let t = self.tokens();
        t.total() == 0 && t.web_searches == 0
    }

    pub fn add(&mut self, other: &Usage) {
        for (key, m) in &other.models {
            let entry = self.models.entry(key.clone()).or_default();
            entry.tokens.add(&m.tokens);
            entry.cost += m.cost;
            entry.priced = m.priced;
        }
    }

    /// Count a reply, replacing `before` if it was counted already.
    fn record(&mut self, model: &str, before: Option<&Reply>, after: &Reply) {
        let key = model_name(model).unwrap_or_else(|| model.to_owned());
        let entry = self.models.entry(key).or_default();
        let cost = |r: &Reply| reply_cost(model, r);
        entry.priced = cost(after).is_some();
        if let Some(b) = before {
            entry.tokens = entry.tokens.minus(&b.tokens);
            entry.cost -= cost(b).unwrap_or(0.0);
        }
        entry.tokens.add(&after.tokens);
        entry.cost += cost(after).unwrap_or(0.0);
    }
}

/// How far one file has been read, and what it held up to there.
#[derive(Debug, Default)]
pub struct FileCount {
    /// Just after the last complete line read.
    read_to: u64,
    /// The file's length and modified time when it was last read.
    seen: Option<(u64, SystemTime)>,
    /// The last few message ids, their model, and what was counted for them.
    recent: VecDeque<(String, String, Reply)>,
    usage: Usage,
}

impl FileCount {
    pub fn new() -> Self {
        Self::default()
    }

    /// The byte just after the last complete line read.
    pub fn read_to(&self) -> u64 {
        self.read_to
    }

    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    /// Take what one line holds.
    fn line(&mut self, line: &[u8]) {
        static USAGE: OnceLock<regex::bytes::Regex> = OnceLock::new();
        let usage = USAGE.get_or_init(|| regex::bytes::Regex::new(r#""usage""#).unwrap());
        if !usage.is_match(line) {
            return;
        }
        let Ok(rec) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        if rec.kind.as_deref() != Some("assistant") {
            return;
        }
        let Some(message) = rec.message else {
            return;
        };
        let Some(raw) = message.usage else {
            return;
        };
        let model = message.model.unwrap_or_else(|| NO_MODEL.to_owned());
        if model == "<synthetic>" {
            return;
        }
        let reply = raw.reply();
        let Some(id) = message.id else {
            self.usage.record(&model, None, &reply);
            return;
        };
        match self.recent.iter_mut().find(|(seen, _, _)| *seen == id) {
            Some((_, model, before)) => {
                let after = Reply {
                    tokens: before.tokens.max(reply.tokens),
                    fast: before.fast || reply.fast,
                    us_only: before.us_only || reply.us_only,
                };
                self.usage.record(model, Some(before), &after);
                *before = after;
            }
            None => {
                self.usage.record(&model, None, &reply);
                self.recent.push_back((id, model, reply));
                if self.recent.len() > RECENT {
                    self.recent.pop_front();
                }
            }
        }
    }
}

/// Read what was added to `path` since `state` last read it. Returns false (without opening
/// the file) when its length and modified time haven't changed. A file that got shorter is
/// read again from the start.
pub fn count_file(path: &Path, state: &mut FileCount) -> io::Result<bool> {
    let md = fs::metadata(path)?;
    let (len, modified) = (md.len(), md.modified()?);
    if state.seen == Some((len, modified)) {
        return Ok(false);
    }
    if len < state.read_to {
        *state = FileCount::new();
    }
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(state.read_to))?;
    let mut pos = state.read_to;
    let mut carry: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let old = carry.len();
        carry.extend_from_slice(&buf[..n]);
        // Only the new bytes can hold the line's end.
        let Some(at) = carry[old..].iter().rposition(|b| *b == b'\n') else {
            continue;
        };
        let end = old + at;
        for line in carry[..end].split(|b| *b == b'\n') {
            state.line(line);
        }
        pos += end as u64 + 1;
        carry.drain(..=end);
    }
    // An unfinished last line (Claude is still writing it) waits for the next read.
    state.read_to = pos;
    state.seen = Some((len, modified));
    Ok(true)
}

/// A session's main file and its subagent logs (`<id>/subagents/*.jsonl`).
#[derive(Debug, Default)]
pub struct SessionCount {
    files: BTreeMap<PathBuf, FileCount>,
}

impl SessionCount {
    pub fn new() -> Self {
        Self::default()
    }

    /// Read what's new in the session's files. True when any file was read. An error
    /// reading the main file is returned; a subagent log that can't be read is skipped.
    pub fn refresh(&mut self, main: &Path) -> io::Result<bool> {
        let mut paths = vec![main.to_path_buf()];
        paths.extend(subagent_logs(main));
        self.files.retain(|p, _| paths.contains(p));
        let mut read = false;
        for path in &paths {
            let state = self.files.entry(path.clone()).or_default();
            match count_file(path, state) {
                Ok(r) => read |= r,
                Err(e) if path == main => return Err(e),
                Err(_) => {}
            }
        }
        Ok(read)
    }

    /// Everything the session's files hold.
    pub fn usage(&self) -> Usage {
        let mut sum = Usage::default();
        for f in self.files.values() {
            sum.add(f.usage());
        }
        sum
    }
}

/// `<folder>/<stem>/subagents/*.jsonl` for `<folder>/<stem>.jsonl`.
fn subagent_logs(main: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (main.parent(), main.file_stem()) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir.join(stem).join("subagents")) else {
        return Vec::new();
    };
    let mut logs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    logs.sort();
    logs
}

/// The fields read from a line. Anything else is skipped; a line that doesn't fit is
/// ignored.
#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<RawUsage>,
}

/// A reply's `usage`. Every number may be missing or null.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation: Option<CacheCreation>,
    server_tool_use: Option<ServerToolUse>,
    speed: Option<String>,
    inference_geo: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CacheCreation {
    ephemeral_5m_input_tokens: Option<u64>,
    ephemeral_1h_input_tokens: Option<u64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ServerToolUse {
    web_search_requests: Option<u64>,
}

impl RawUsage {
    fn reply(&self) -> Reply {
        let n = |v: Option<u64>| v.unwrap_or(0);
        // With the 5m / 1h breakdown, use it; without, every cache write is a 5m one.
        let (write_5m, write_1h) = match &self.cache_creation {
            Some(c)
                if c.ephemeral_5m_input_tokens.is_some()
                    || c.ephemeral_1h_input_tokens.is_some() =>
            {
                (
                    n(c.ephemeral_5m_input_tokens),
                    n(c.ephemeral_1h_input_tokens),
                )
            }
            _ => (n(self.cache_creation_input_tokens), 0),
        };
        Reply {
            tokens: Tokens {
                input: n(self.input_tokens),
                output: n(self.output_tokens),
                cache_write_5m: write_5m,
                cache_write_1h: write_1h,
                cache_read: n(self.cache_read_input_tokens),
                web_searches: n(self
                    .server_tool_use
                    .as_ref()
                    .and_then(|s| s.web_search_requests)),
            },
            fast: self.speed.as_deref() == Some("fast"),
            us_only: self.inference_geo.as_deref() == Some("us"),
        }
    }
}
