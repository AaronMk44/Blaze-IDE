//! One line of a session file, and the text people and Claude wrote in it.

use serde::Deserialize;
use serde_json::value::RawValue;

/// The fields we read from each line. Everything else is ignored, and a line that doesn't
/// fit (bad JSON, wrong field types) is skipped.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct Record<'a> {
    #[serde(rename = "type")]
    pub kind: Option<&'a str>,
    pub cwd: Option<String>,
    #[serde(rename = "gitBranch")]
    pub git_branch: Option<String>,
    pub timestamp: Option<&'a str>,
    #[serde(rename = "isMeta")]
    pub is_meta: Option<bool>,
    #[serde(rename = "isSidechain")]
    pub is_sidechain: Option<bool>,
    #[serde(rename = "isCompactSummary")]
    pub is_compact_summary: Option<bool>,
    #[serde(rename = "isVisibleInTranscriptOnly")]
    pub transcript_only: Option<bool>,
    #[serde(rename = "turnOrigin")]
    pub turn_origin: Option<&'a str>,
    /// Kept raw: only parsed when its text is needed.
    #[serde(borrow)]
    pub message: Option<&'a RawValue>,
    #[serde(rename = "aiTitle")]
    pub ai_title: Option<String>,
    #[serde(rename = "customTitle")]
    pub custom_title: Option<String>,
    pub summary: Option<String>,
}

/// The whole prompt a person typed (its text blocks, one per line, leaving out blocks that
/// start with `<`, such as an IDE's note of the open file), or `None` for everything else:
/// meta records, command wrappers and injected context (start with `<`),
/// tool results, compaction summaries, messages from other agents, and subagent (sidechain)
/// records.
pub(crate) fn prompt_text(rec: &Record<'_>) -> Option<String> {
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
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(blocks) => {
            if blocks.iter().any(|b| block_type(b) == Some("tool_result")) {
                return None;
            }
            texts(blocks, |t| !t.trim_start().starts_with('<'))?
        }
        _ => return None,
    };
    let text = text.trim();
    if text.is_empty() || text.starts_with('<') {
        return None;
    }
    Some(text.to_owned())
}

/// The text of a reply from Claude (its text blocks, one per line; no thinking, no tool
/// calls), or `None` when it has none or comes from a subagent.
pub(crate) fn reply_text(rec: &Record<'_>) -> Option<String> {
    if rec.is_sidechain == Some(true) {
        return None;
    }
    let message: serde_json::Value = serde_json::from_str(rec.message?.get()).ok()?;
    let text = match message.get("content")? {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(blocks) => texts(blocks, |_| true)?,
        _ => return None,
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The `text` blocks that `keep` accepts, one per line. None when there are none.
fn texts(blocks: &[serde_json::Value], keep: impl Fn(&str) -> bool) -> Option<String> {
    let parts: Vec<&str> = blocks
        .iter()
        .filter(|b| block_type(b) == Some("text"))
        .filter_map(|b| b.get("text")?.as_str())
        .filter(|t| keep(t))
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

fn block_type(block: &serde_json::Value) -> Option<&str> {
    block.get("type").and_then(|t| t.as_str())
}
