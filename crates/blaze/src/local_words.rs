//! What a local session's terminal says in place of Claude's own labels.
//!
//! A local session still runs through the `claude` program, which names Claude on its
//! start screen, in its hints and in its questions ("Auto mode lets Claude handle…"). None
//! of that is true of a local model, so Blaze shows those labels in other words: the
//! model's name, where it runs, how much it can read at once. Only the picture changes
//! (see `blaze_term::Rewording`); messages, typed text and command output are never
//! reworded.

use blaze_term::{Reword, Rewording};

use crate::engine::{LocalTarget, split_url};

/// `claude` starts a message with one of these in the first column: `❯` for what you
/// typed, `⏺` (macOS) or `●` for what the model wrote or ran.
const MESSAGE_MARKS: [char; 3] = ['❯', '⏺', '●'];

/// The three rows of Claude's mascot on the start screen.
const MASCOT: [&str; 3] = ["▐▛███▛█", "▝▜██████▀", "▝▝   ▝▝"];

pub fn rewording(target: &LocalTarget) -> Rewording {
    let model = target.model.as_str();
    let mut rules: Vec<Reword> = MASCOT
        .iter()
        .map(|row| Reword::new(*row, " ".repeat(row.chars().count())))
        .collect();
    rules.extend([
        // The start screen: "Claude Code v2.1.345" / "<model> · API Usage Billing".
        Reword::new("Claude Code v", "Local model").rest_of_word(),
        Reword::new("API Usage Billing", facts(target)),
        // Claude Code's advice for a model whose size it wasn't told.
        Reword::new(
            "update Claude Code, or see the docs",
            "set its context size under Local model in Blaze",
        ),
        Reword::new("Claude Code", "this tool"),
        Reword::new("Claude", model).or_short("the AI"),
    ]);
    Rewording {
        rules,
        keep: MESSAGE_MARKS.to_vec(),
    }
}

/// What to know about the model, for the start screen's second line.
pub fn facts(target: &LocalTarget) -> String {
    let mut facts = vec![place(target)];
    if let Some(tokens) = target.context {
        facts.push(format!("reads {} tokens at once", short_count(tokens)));
    }
    if target.on_this_computer() {
        facts.push("no usage charges".to_owned());
    }
    facts.join(" · ")
}

fn place(target: &LocalTarget) -> String {
    if target.on_this_computer() {
        return "on this computer".to_owned();
    }
    match split_url(&target.url) {
        Some(url) => format!("on {}", url.host),
        None => "on your server".to_owned(),
    }
}

/// 262144 → `262k`, 1000000 → `1m`, 8192 → `8k`.
pub fn short_count(n: u32) -> String {
    match n {
        1_000_000.. if n % 1_000_000 < 50_000 => format!("{}m", n / 1_000_000),
        1_000_000.. => format!("{:.1}m", f64::from(n) / 1_000_000.0),
        1_000.. => format!("{}k", n / 1_000),
        _ => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::DEFAULT_URL;

    fn target() -> LocalTarget {
        LocalTarget {
            url: DEFAULT_URL.into(),
            model: "flint-1.1".into(),
            hands_off: true,
            context: Some(262_144),
        }
    }

    #[test]
    fn the_facts_say_where_it_runs_and_how_much_it_reads() {
        assert_eq!(
            facts(&target()),
            "on this computer · reads 262k tokens at once · no usage charges"
        );
        let unknown = LocalTarget {
            context: None,
            ..target()
        };
        assert_eq!(facts(&unknown), "on this computer · no usage charges");
        // Someone else's server may well charge.
        let away = LocalTarget {
            url: "http://192.168.0.20:11434".into(),
            context: None,
            ..target()
        };
        assert_eq!(facts(&away), "on 192.168.0.20");
    }

    #[test]
    fn counts_are_short() {
        assert_eq!(short_count(262_144), "262k");
        assert_eq!(short_count(8_192), "8k");
        assert_eq!(short_count(1_000_000), "1m");
        assert_eq!(short_count(1_048_576), "1m");
        assert_eq!(short_count(1_500_000), "1.5m");
        assert_eq!(short_count(512), "512");
    }

    /// What `claude` 2.1.345 printed for a local model: its start screen, a message typed
    /// and answered, a notice, and lines of its help.
    const SCREEN: [&str; 19] = [
        " ▐▛███▛█   Claude Code v2.1.345",
        "▝▜██████▀  flint-1.1 · API Usage Billing",
        " ▝▝   ▝▝   ~/claude-local-test",
        "",
        "⚠ Model \"flint-1.1\" isn't recognized · context assumed to be 1m tokens · update Claude Code, or see the docs",
        "",
        "❯ ask Claude about Claude Code",
        "⏺ Claude Code is made by Anthropic. Claude is its model.",
        "  More about Claude here.",
        "",
        "  Claude's second paragraph.",
        "✻ Churned for 31s",
        "──────────────────────────────────────────",
        " Auto mode lets Claude handle permission prompts automatically. Claude checks each tool",
        " call for risky actions.",
        "──────────────────────────────────────────",
        "  Claude understands your codebase, makes edits with your permission.",
        "    /team-onboarding            Help teammates ramp on Claude Code with a guide",
        "  For more help: https://code.claude.com/docs/en/overview",
    ];

    /// The rows as a terminal `width` cells wide holds them.
    fn screen(width: usize) -> String {
        let rows: Vec<String> = SCREEN.iter().map(|row| format!("{row:<width$}")).collect();
        rows.join("\n")
    }

    #[test]
    fn a_real_screen_names_the_local_model_instead_of_claude() {
        let printed = screen(130);
        let shown = rewording(&target()).shown(&printed);
        let rows: Vec<&str> = shown.lines().map(str::trim_end).collect();
        assert_eq!(rows[0], "           Local model");
        assert_eq!(
            rows[1],
            "           flint-1.1 · on this computer · reads 262k tokens at once · no usage charges"
        );
        assert_eq!(rows[2], "           ~/claude-local-test");
        assert_eq!(
            rows[4],
            "⚠ Model \"flint-1.1\" isn't recognized · context assumed to be 1m tokens · set its context size under Local model in Blaze"
        );
        // What was typed and what the model wrote are shown as they are.
        for row in [6, 7, 8, 10] {
            assert_eq!(rows[row], SCREEN[row]);
        }
        // Claude Code's own notices, hints and help name the model.
        assert_eq!(
            rows[13],
            " Auto mode lets flint-1.1 handle permission prompts automatically. flint-1.1 checks each tool"
        );
        assert_eq!(
            rows[16],
            "  flint-1.1 understands your codebase, makes edits with your permission."
        );
        assert_eq!(
            rows[17],
            "    /team-onboarding            Help teammates ramp on this tool with a guide"
        );
        // A link still shows where it goes.
        assert_eq!(rows[18], SCREEN[18]);
        // Every row keeps its width.
        for (was, now) in printed.lines().zip(shown.lines()) {
            assert_eq!(was.chars().count(), now.chars().count(), "{now}");
        }
        // Outside messages nothing says Claude any more.
        for row in [0, 1, 4, 13, 16, 17] {
            assert!(!rows[row].contains("Claude"), "{}", rows[row]);
        }
    }

    #[test]
    fn a_row_with_no_room_for_the_model_name_says_the_ai() {
        let words = rewording(&target());
        assert_eq!(words.shown("* lets Claude run"), "* lets the AI run");
        assert_eq!(words.shown("* lets Claude run   "), "* lets flint-1.1 run");
    }

    #[test]
    fn the_rules_name_the_model_and_never_claude() {
        let words = rewording(&target());
        assert!(words.rules.iter().any(|r| r.put == "flint-1.1"));
        for rule in &words.rules {
            assert!(!rule.put.contains("Claude"), "{rule:?}");
            assert!(!rule.short.contains("Claude"), "{rule:?}");
            assert!(
                rule.short.chars().count() <= rule.find.chars().count(),
                "{rule:?}"
            );
        }
        // The product's name is swapped before the bare name inside it.
        let at = |find: &str| words.rules.iter().position(|r| r.find == find).unwrap();
        assert!(at("Claude Code v") < at("Claude Code"));
        assert!(at("Claude Code") < at("Claude"));
        assert_eq!(words.keep, MESSAGE_MARKS);
    }
}
