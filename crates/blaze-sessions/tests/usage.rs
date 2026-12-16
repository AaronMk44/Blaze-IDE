//! Counting a session's tokens and cost from its files.

mod common;

use blaze_sessions::usage::{FileCount, SessionCount, count_file};
use common::{TempDir, reply, user};
use serde_json::json;
use std::fs;

fn u(input: u64, output: u64) -> serde_json::Value {
    json!({"input_tokens": input, "output_tokens": output,
           "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0})
}

#[test]
fn one_reply_over_several_lines_counts_once_with_its_largest_numbers() {
    let dir = TempDir::new("usage-dedupe");
    let f = dir.path().join("s.jsonl");
    let body = [
        reply("msg_1", "claude-opus-5-5", u(10, 1)),
        reply("msg_1", "claude-opus-5-5", u(10, 40)),
        reply("msg_2", "claude-opus-5-5", u(5, 5)),
    ]
    .concat();
    fs::write(&f, body).unwrap();
    let mut c = FileCount::new();
    assert!(count_file(&f, &mut c).unwrap());
    let t = c.usage().tokens();
    assert_eq!((t.input, t.output), (15, 45));
    // The cost follows the corrected numbers: 15 in at $4, 45 out at $20 (per million).
    let want = (15.0 * 4.0 + 45.0 * 20.0) / 1_000_000.0;
    assert!((c.usage().cost() - want).abs() < 1e-12);
}

#[test]
fn cache_writes_are_split_by_how_long_they_last() {
    // With the breakdown: 5m and 1h from it. Without: all of it is 5m.
    let dir = TempDir::new("usage-cache");
    let f = dir.path().join("s.jsonl");
    let with = json!({"input_tokens": 0, "output_tokens": 0, "cache_creation_input_tokens": 300,
        "cache_read_input_tokens": 7,
        "cache_creation": {"ephemeral_5m_input_tokens": 100, "ephemeral_1h_input_tokens": 200}});
    let without = json!({"input_tokens": 0, "output_tokens": 0, "cache_creation_input_tokens": 50});
    let body = [
        reply("a", "claude-opus-5-5", with),
        reply("b", "claude-opus-5-5", without),
    ]
    .concat();
    fs::write(&f, body).unwrap();
    let mut c = FileCount::new();
    count_file(&f, &mut c).unwrap();
    let t = c.usage().tokens();
    assert_eq!(
        (t.cache_write_5m, t.cache_write_1h, t.cache_read),
        (150, 200, 7)
    );
}

#[test]
fn fast_mode_and_web_searches_are_read_from_the_usage() {
    let dir = TempDir::new("usage-fast");
    let f = dir.path().join("s.jsonl");
    let usage = json!({"input_tokens": 1_000_000, "output_tokens": 0, "speed": "fast",
        "server_tool_use": {"web_search_requests": 2}});
    fs::write(&f, reply("a", "claude-opus-5-5", usage)).unwrap();
    let mut c = FileCount::new();
    count_file(&f, &mut c).unwrap();
    assert_eq!(c.usage().tokens().web_searches, 2);
    assert!(
        (c.usage().cost() - 8.02).abs() < 1e-9,
        "{}",
        c.usage().cost()
    );
}

#[test]
fn an_unknown_model_counts_tokens_but_no_cost() {
    let dir = TempDir::new("usage-unknown");
    let f = dir.path().join("s.jsonl");
    let body = [
        reply("a", "claude-opus-5-5", u(1_000_000, 0)),
        reply("b", "claude-next-9", u(1_000, 0)),
    ]
    .concat();
    fs::write(&f, body).unwrap();
    let mut c = FileCount::new();
    count_file(&f, &mut c).unwrap();
    let usage = c.usage();
    assert_eq!(usage.tokens().input, 1_001_000);
    assert!((usage.cost() - 4.0).abs() < 1e-9);
    assert_eq!(usage.unpriced(), ["claude-next-9"]);
    assert!(usage.priced());
}

#[test]
fn subagent_logs_count_toward_their_session() {
    let dir = TempDir::new("usage-subagents");
    let main = dir.path().join("abc.jsonl");
    fs::write(&main, reply("a", "claude-opus-5-5", u(10, 0))).unwrap();
    let sub = dir.path().join("abc").join("subagents");
    fs::create_dir_all(&sub).unwrap();
    fs::write(
        sub.join("agent-1.jsonl"),
        reply("b", "claude-haiku-5-5", u(5, 0)),
    )
    .unwrap();
    let mut s = SessionCount::new();
    assert!(s.refresh(&main).unwrap());
    let usage = s.usage();
    assert_eq!(usage.tokens().input, 15);
    assert_eq!(
        usage.models.keys().collect::<Vec<_>>(),
        ["Haiku 5.5", "Opus 5.5"]
    );
    assert!(!s.refresh(&main).unwrap(), "nothing changed, nothing read");
}

#[test]
fn only_the_new_part_of_a_growing_file_is_read() {
    let dir = TempDir::new("usage-grow");
    let f = dir.path().join("s.jsonl");
    let first = reply("a", "claude-opus-5-5", u(10, 0));
    fs::write(&f, &first).unwrap();
    let mut c = FileCount::new();
    count_file(&f, &mut c).unwrap();
    assert_eq!(c.read_to(), first.len() as u64);
    // Blank out what was already read (same length), then add a reply.
    let mut body = " ".repeat(first.len() - 1);
    body.push('\n');
    body.push_str(&reply("b", "claude-opus-5-5", u(5, 0)));
    fs::write(&f, body).unwrap();
    count_file(&f, &mut c).unwrap();
    assert_eq!(
        c.usage().tokens().input,
        15,
        "the old reply is still counted, the new one added"
    );
}

#[test]
fn a_file_that_got_smaller_is_read_again() {
    let dir = TempDir::new("usage-shrink");
    let f = dir.path().join("s.jsonl");
    let body = [
        reply("a", "claude-opus-5-5", u(10, 0)),
        reply("b", "claude-opus-5-5", u(20, 0)),
    ]
    .concat();
    fs::write(&f, body).unwrap();
    let mut c = FileCount::new();
    count_file(&f, &mut c).unwrap();
    fs::write(&f, reply("c", "claude-opus-5-5", u(3, 0))).unwrap();
    count_file(&f, &mut c).unwrap();
    assert_eq!(c.usage().tokens().input, 3);
}

#[test]
fn a_line_longer_than_the_read_buffer_is_counted() {
    let dir = TempDir::new("usage-long");
    let f = dir.path().join("s.jsonl");
    let mut v: serde_json::Value =
        serde_json::from_str(reply("a", "claude-opus-5-5", u(7, 0)).trim()).unwrap();
    v["message"]["content"][0]["text"] = json!("x".repeat(3 * 1024 * 1024));
    let body = format!("{v}\n{}", reply("b", "claude-opus-5-5", u(1, 0)));
    fs::write(&f, body).unwrap();
    let mut c = FileCount::new();
    count_file(&f, &mut c).unwrap();
    assert_eq!(c.usage().tokens().input, 8);
}

#[test]
fn a_half_written_last_line_is_counted_once_finished() {
    let dir = TempDir::new("usage-partial");
    let f = dir.path().join("s.jsonl");
    let done = reply("a", "claude-opus-5-5", u(10, 0));
    let next = reply("b", "claude-opus-5-5", u(5, 0));
    let cut = next.len() / 2;
    fs::write(&f, format!("{done}{}", &next[..cut])).unwrap();
    let mut c = FileCount::new();
    count_file(&f, &mut c).unwrap();
    assert_eq!(c.usage().tokens().input, 10);
    fs::write(&f, format!("{done}{next}")).unwrap();
    count_file(&f, &mut c).unwrap();
    count_file(&f, &mut c).unwrap();
    assert_eq!(c.usage().tokens().input, 15);
}

#[test]
fn odd_lines_are_skipped_or_counted_without_failing() {
    let dir = TempDir::new("usage-odd");
    let f = dir.path().join("s.jsonl");
    let body = [
        "{not json\n".to_owned(),
        reply(
            "a",
            "claude-opus-5-5",
            json!({"input_tokens": null, "output_tokens": 4}),
        ),
        reply("b", "<synthetic>", u(0, 0)),
        "{\"type\":\"assistant\",\"message\":{\"usage\":{\"input_tokens\":2}}}\n".to_owned(),
        user(
            "C:\\work\\demo-app",
            "main",
            "2026-12-05T10:00:00.000Z",
            "the usage word in a prompt",
        ),
    ]
    .concat();
    fs::write(&f, body).unwrap();
    let mut c = FileCount::new();
    count_file(&f, &mut c).unwrap();
    let t = c.usage().tokens();
    assert_eq!((t.input, t.output), (2, 4)); // no model: counted under "unknown model"
    assert!(!c.usage().models.contains_key("<synthetic>"));
}
