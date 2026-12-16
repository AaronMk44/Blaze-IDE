//! Test helpers: temp folders and session-file builders.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// A folder under the system temp dir, deleted when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "blaze-sessions-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        );
        let p = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

/// One JSON line.
pub fn line(v: serde_json::Value) -> String {
    let mut s = v.to_string();
    s.push('\n');
    s
}

pub fn attachment(cwd: &str, branch: &str, ts: &str) -> String {
    line(serde_json::json!({
        "parentUuid": null, "isSidechain": false, "type": "attachment",
        "attachment": {"type": "hook_success"}, "timestamp": ts,
        "cwd": cwd, "sessionId": "s", "gitBranch": branch
    }))
}

pub fn user(cwd: &str, branch: &str, ts: &str, text: &str) -> String {
    line(serde_json::json!({
        "isSidechain": false, "type": "user",
        "message": {"role": "user", "content": text},
        "turnOrigin": "human", "timestamp": ts, "cwd": cwd, "sessionId": "s", "gitBranch": branch
    }))
}

pub fn ai_title(title: &str) -> String {
    line(serde_json::json!({"type": "ai-title", "aiTitle": title, "sessionId": "s"}))
}

/// An assistant line padded to roughly `bytes` long (like the big lines in real files).
pub fn big_assistant(cwd: &str, branch: &str, bytes: usize) -> String {
    line(serde_json::json!({
        "isSidechain": false, "type": "assistant",
        "message": {"role": "assistant", "content": [{"type": "text", "text": "x".repeat(bytes)}]},
        "timestamp": "2026-12-05T10:00:00.000Z", "cwd": cwd, "sessionId": "s", "gitBranch": branch
    }))
}

/// A tool-result user line padded to roughly `bytes` long.
pub fn big_tool_result(cwd: &str, bytes: usize) -> String {
    line(serde_json::json!({
        "isSidechain": false, "type": "user",
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "content": "y".repeat(bytes)}]},
        "timestamp": "2026-12-05T10:00:00.000Z", "cwd": cwd, "sessionId": "s", "gitBranch": "main"
    }))
}

/// A reply from Claude with a `usage` record (and a short text).
pub fn reply(id: &str, model: &str, usage: serde_json::Value) -> String {
    line(serde_json::json!({
        "type": "assistant", "isSidechain": false,
        "message": {"id": id, "model": model, "role": "assistant",
                    "content": [{"type": "text", "text": "ok"}], "usage": usage},
        "timestamp": "2026-12-05T10:00:00.000Z", "cwd": "C:\\work\\demo-app", "sessionId": "s"
    }))
}
