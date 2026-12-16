//! Searching the prompts and replies in a session file.

mod common;

use blaze_sessions::messages::{FileMatches, MESSAGE_CHARS, Needle, Who, search_file};
use common::{TempDir, line, user};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

const CWD: &str = "C:\\work\\demo-app";
const TS: &str = "2026-12-05T10:00:00.000Z";

fn prompt(text: &str) -> String {
    user(CWD, "main", TS, text)
}

/// A reply from Claude with these content blocks.
fn said(blocks: serde_json::Value) -> String {
    line(json!({
        "type": "assistant", "isSidechain": false,
        "message": {"id": "m", "model": "claude-opus-5-5", "role": "assistant", "content": blocks},
        "timestamp": "2026-12-05T10:01:00.000Z", "cwd": CWD, "sessionId": "s"
    }))
}

fn text(t: &str) -> serde_json::Value {
    json!([{"type": "text", "text": t}])
}

fn search(dir: &TempDir, body: &str, query: &str) -> FileMatches {
    let f = dir.path().join("s.jsonl");
    fs::write(&f, body).unwrap();
    find(&f, query)
}

fn find(f: &Path, query: &str) -> FileMatches {
    let needle = Needle::new(query).expect("a query of 2+ characters");
    search_file(f, &needle, &AtomicBool::new(false)).unwrap()
}

#[test]
fn a_prompt_and_a_reply_are_found() {
    let dir = TempDir::new("msg-found");
    let body = [
        prompt("Please fix the login bug on the start page"),
        said(text("Found the login bug: the token expired.")),
        prompt("Thanks"),
    ]
    .concat();
    let m = search(&dir, &body, "login bug");
    assert_eq!(m.total, 2);
    assert_eq!(m.hits.len(), 2);
    assert_eq!(m.hits[0].who, Who::You);
    assert_eq!(m.hits[1].who, Who::Claude);
    assert_eq!(
        m.hits[0].at_ms,
        blaze_sessions::time::parse_timestamp_ms(TS)
    );
    for hit in &m.hits {
        assert_eq!(hit.ranges.len(), 1);
        assert_eq!(&hit.text[hit.ranges[0].clone()], "login bug");
    }
}

#[test]
fn tool_output_thinking_and_wrappers_are_not_searched() {
    let dir = TempDir::new("msg-skipped");
    let phrase = "secret phrase";
    let body = [
        // Tool output and tool calls.
        line(
            json!({"type": "user", "isSidechain": false, "timestamp": TS,
            "message": {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "t", "content": phrase}]}}),
        ),
        said(
            json!([{"type": "tool_use", "id": "t", "name": "Grep", "input": {"pattern": phrase}}]),
        ),
        // Thinking.
        said(json!([{"type": "thinking", "thinking": phrase}])),
        // Injected or summarised prompts.
        line(json!({"type": "user", "isMeta": true, "timestamp": TS,
            "message": {"role": "user", "content": phrase}})),
        line(
            json!({"type": "user", "isCompactSummary": true, "timestamp": TS,
            "message": {"role": "user", "content": phrase}}),
        ),
        prompt(&format!("<command-name>/x</command-name> {phrase}")),
        // A subagent's reply.
        line(
            json!({"type": "assistant", "isSidechain": true, "timestamp": TS,
            "message": {"role": "assistant", "content": [{"type": "text", "text": phrase}]}}),
        ),
    ]
    .concat();
    assert_eq!(search(&dir, &body, phrase).total, 0);
}

#[test]
fn case_is_ignored() {
    let dir = TempDir::new("msg-case");
    let m = search(&dir, &prompt("the login bug again"), "LOGIN Bug");
    assert_eq!(m.total, 1);
}

#[test]
fn accented_text_matches_ignoring_case() {
    let dir = TempDir::new("msg-accents");
    let m = search(&dir, &prompt("Order a CAFÉ au lait ☕"), "café");
    assert_eq!(m.total, 1);
    let hit = &m.hits[0];
    let r = hit.ranges[0].clone();
    assert!(hit.text.is_char_boundary(r.start) && hit.text.is_char_boundary(r.end));
    assert_eq!(&hit.text[r], "CAFÉ");
}

#[test]
fn a_quote_or_newline_in_the_message_still_matches() {
    let dir = TempDir::new("msg-escapes");
    let body = prompt("say \"hi\"\nthen go home");
    assert_eq!(search(&dir, &body, "say \"hi\"").total, 1);
    assert_eq!(search(&dir, &body, "then go").total, 1);
    assert_eq!(
        search(&dir, &prompt("a back\\slash here"), "back\\slash").total,
        1
    );
}

#[test]
fn under_two_characters_is_no_search() {
    assert!(Needle::new(" a ").is_none());
    assert!(Needle::new("").is_none());
    assert!(Needle::new("ab").is_some());
}

#[test]
fn only_fifty_hits_are_kept_but_all_are_counted() {
    let dir = TempDir::new("msg-cap");
    let body: String = (0..60)
        .map(|i| prompt(&format!("bug number {i}")))
        .collect();
    let m = search(&dir, &body, "bug");
    assert_eq!(m.total, 60);
    assert_eq!(m.hits.len(), 50);
}

#[test]
fn a_long_message_is_cut_around_its_first_match() {
    let dir = TempDir::new("msg-long");
    let long = format!("{}needle{}", "a".repeat(40_000), "b".repeat(10_000));
    let m = search(&dir, &prompt(&long), "needle");
    let hit = &m.hits[0];
    assert!(hit.text.chars().count() <= MESSAGE_CHARS + 1);
    assert!(hit.text.starts_with('…'));
    assert_eq!(&hit.text[hit.ranges[0].clone()], "needle");

    // A match near the start keeps the start.
    let early = format!("needle{}", "c".repeat(30_000));
    let m = search(&dir, &prompt(&early), "needle");
    assert!(m.hits[0].text.starts_with("needle"));
    assert!(m.hits[0].text.chars().count() <= MESSAGE_CHARS + 1);
}

#[test]
fn a_cancelled_search_stops() {
    let dir = TempDir::new("msg-cancel");
    let f = dir.path().join("s.jsonl");
    fs::write(&f, prompt("the login bug")).unwrap();
    let needle = Needle::new("login").unwrap();
    let m = search_file(&f, &needle, &AtomicBool::new(true)).unwrap();
    assert_eq!(m.total, 0);
}

#[test]
fn a_prompt_typed_after_an_ide_note_is_found() {
    let dir = TempDir::new("msg-ide");
    let body = line(json!({
        "type": "user", "isSidechain": false, "timestamp": TS, "cwd": CWD,
        "message": {"role": "user", "content": [
            {"type": "text", "text": "<ide_opened_file>The user opened src/a.rs</ide_opened_file>"},
            {"type": "text", "text": "rename the login helper"}
        ]}
    }));
    let m = search(&dir, &body, "login helper");
    assert_eq!(m.total, 1);
    assert_eq!(m.hits[0].text, "rename the login helper");
    // The note itself is not searched.
    assert_eq!(search(&dir, &body, "opened src").total, 0);
}
