//! Reading one session file: title, first message, cwd, branch, start time.

mod common;

use std::path::Path;

use blaze_sessions::read_session;
use common::*;

fn read(name: &str) -> blaze_sessions::SessionMeta {
    read_session(&fixture(name))
        .expect("readable")
        .expect("a session")
}

#[test]
fn ai_title_is_used_as_title() {
    assert_eq!(read("ai_title.jsonl").title, "Add login page");
}

#[test]
fn custom_title_beats_ai_title() {
    assert_eq!(read("custom_title.jsonl").title, "Payments v2");
}

#[test]
fn legacy_summary_record_is_a_title() {
    assert_eq!(read("messy.jsonl").title, "Fix flaky test");
}

#[test]
fn first_message_is_the_first_line_of_the_first_real_prompt() {
    assert_eq!(
        read("ai_title.jsonl").first_message,
        "Add a login page with email and password."
    );
}

#[test]
fn without_a_title_record_the_first_real_prompt_is_the_title() {
    // Skips: isMeta, <command-name>, <system-reminder>, <task-notification>, the compaction
    // summary, a message from another agent, and a tool result. Takes the text block of a
    // text+image message, first non-empty line, cut to 80 characters.
    let s = read("no_title.jsonl");
    assert_eq!(
        s.title,
        "Why does the build fail on Windows? It works on Linux and macOS, and the error…"
    );
    assert_eq!(
        s.first_message,
        "Why does the build fail on Windows? It works on Linux and macOS, and the error mentions a missing linker."
    );
}

#[test]
fn session_without_a_real_prompt_is_skipped() {
    assert!(
        read_session(&fixture("no_real_message.jsonl"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn cwd_is_the_first_one_recorded() {
    // Later records move into a subfolder and an unrelated folder.
    assert_eq!(read("messy.jsonl").cwd, Path::new(r"C:\work\demo-app"));
}

#[test]
fn git_branch_is_the_latest_seen() {
    assert_eq!(
        read("ai_title.jsonl").git_branch.as_deref(),
        Some("feature/login")
    );
}

#[test]
fn started_is_the_first_valid_timestamp() {
    assert_eq!(read("ai_title.jsonl").started_ms, Some(1_796_030_102_120));
    // messy.jsonl's first timestamp is "not-a-time".
    assert_eq!(read("messy.jsonl").started_ms, Some(1_796_401_800_000));
}

#[test]
fn bad_lines_do_not_break_parsing() {
    let s = read("messy.jsonl");
    assert_eq!(
        s.first_message,
        "The date test fails about once in ten runs"
    );
    assert_eq!(s.git_branch.as_deref(), Some("fix/flaky"));
}

#[test]
fn id_and_size_come_from_the_file() {
    let s = read("ai_title.jsonl");
    assert_eq!(s.id, "ai_title");
    assert_eq!(
        s.size,
        std::fs::metadata(fixture("ai_title.jsonl")).unwrap().len()
    );
    assert_eq!(s.file, fixture("ai_title.jsonl"));
}

#[test]
fn title_far_from_the_end_of_a_big_file_is_found() {
    // Real files re-write the title every so often; the last one can be ~30 KB from the end,
    // past a 16 KB tail.
    let dir = TempDir::new("tail");
    let cwd = r"C:\work\big";
    let mut body = attachment(cwd, "main", "2026-12-05T09:00:00.000Z");
    body += &user(cwd, "main", "2026-12-05T09:00:01.000Z", "Make it faster");
    for _ in 0..20 {
        body += &big_assistant(cwd, "main", 10_000);
    }
    body += &ai_title("Speed up startup");
    for _ in 0..4 {
        body += &big_assistant(cwd, "main", 10_000);
    }
    let file = dir.path().join("big.jsonl");
    std::fs::write(&file, body).unwrap();

    let s = read_session(&file).unwrap().unwrap();
    assert_eq!(s.title, "Speed up startup");
    assert_eq!(s.first_message, "Make it faster");
}

#[test]
fn first_prompt_after_a_big_head_is_found() {
    // One real file has its first typed prompt ~500 KB in (after long tool output).
    let dir = TempDir::new("head");
    let cwd = r"C:\work\big";
    let mut body = attachment(cwd, "main", "2026-12-05T09:00:00.000Z");
    for _ in 0..30 {
        body += &big_tool_result(cwd, 10_000);
    }
    body += &user(
        cwd,
        "main",
        "2026-12-05T09:05:00.000Z",
        "Now write the docs",
    );
    for _ in 0..10 {
        body += &big_assistant(cwd, "main", 10_000);
    }
    let file = dir.path().join("late.jsonl");
    std::fs::write(&file, body).unwrap();

    let s = read_session(&file).unwrap().unwrap();
    assert_eq!(s.first_message, "Now write the docs");
    assert_eq!(s.title, "Now write the docs");
}

#[test]
fn sidechain_only_sessions_are_skipped() {
    let dir = TempDir::new("side");
    let body = serde_json::json!({
        "isSidechain": true, "type": "user",
        "message": {"role": "user", "content": "Explore the repo"},
        "timestamp": "2026-12-05T09:00:00.000Z", "cwd": r"C:\work\x", "sessionId": "s"
    })
    .to_string();
    let file = dir.path().join("agent-1.jsonl");
    std::fs::write(&file, body).unwrap();
    assert!(read_session(&file).unwrap().is_none());
}

#[test]
fn matches_searches_title_and_first_message_ignoring_case() {
    let s = read("custom_title.jsonl");
    assert!(s.matches("payments"));
    assert!(s.matches("PAYMENT MODULE"));
    assert!(s.matches(""));
    assert!(!s.matches("login"));
}

#[test]
fn model_is_the_one_named_in_the_latest_reply() {
    assert_eq!(
        read("ai_title.jsonl").model.as_deref(),
        Some("claude-opus-5-5")
    );
    // No reply in the file.
    assert_eq!(read("custom_title.jsonl").model, None);
}

#[test]
fn model_skips_subagent_replies_and_the_ones_claude_code_writes_itself() {
    let dir = TempDir::new("model");
    let body = [
        line(serde_json::json!({
            "type": "user", "message": {"role": "user", "content": "Fix the build"},
            "timestamp": "2026-12-05T09:00:00.000Z", "cwd": r"C:\work\x", "sessionId": "s"
        })),
        line(serde_json::json!({
            "type": "assistant", "message": {"role": "assistant", "model": "claude-opus-5-5", "content": []}
        })),
        line(serde_json::json!({
            "type": "assistant", "message": {"role": "assistant", "model": "flint-1.1", "content": []}
        })),
        line(serde_json::json!({
            "type": "assistant", "isSidechain": true,
            "message": {"role": "assistant", "model": "claude-haiku-5-5", "content": []}
        })),
        line(serde_json::json!({
            "type": "assistant", "message": {"role": "assistant", "model": "<synthetic>", "content": []}
        })),
    ]
    .join("\n");
    let file = dir.path().join("mixed.jsonl");
    std::fs::write(&file, body).unwrap();
    assert_eq!(
        read_session(&file).unwrap().unwrap().model.as_deref(),
        Some("flint-1.1")
    );
}
