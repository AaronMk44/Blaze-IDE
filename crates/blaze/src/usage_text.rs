//! How Blaze writes a session's tokens and cost: "$4.10", "2.4M tokens", the usage block.

use blaze_sessions::Usage;

use crate::files::find::thousands;

/// What the price means, for hover text.
const PLAN_NOTE: &str =
    "Costs are at API prices. On a Claude plan (Pro, Max), tokens aren't billed one by one.";

/// "$4.10"; "<$0.01" under a cent; "$212" (no cents) from $100. `partial`: some model had
/// no price, so the real figure is higher ("$4.10+").
pub fn money(usd: f64, partial: bool) -> String {
    let plus = if partial { "+" } else { "" };
    if usd < 0.01 {
        format!("<$0.01{plus}")
    } else if usd < 99.995 {
        format!("${usd:.2}{plus}")
    } else {
        format!("${}{plus}", thousands(usd.round() as usize))
    }
}

/// "830", "1.5k", "830k", "2.4M", "1.2B".
pub fn tokens(n: u64) -> String {
    let (unit, suffix) = if n >= 999_500_000 {
        (1e9, "B")
    } else if n >= 999_500 {
        (1e6, "M")
    } else if n >= 1_000 {
        (1e3, "k")
    } else {
        return n.to_string();
    };
    let v = n as f64 / unit;
    let digits = if v < 9.95 {
        let one = format!("{v:.1}");
        one.strip_suffix(".0").map(str::to_owned).unwrap_or(one)
    } else {
        format!("{v:.0}")
    };
    format!("{digits}{suffix}")
}

/// The cost ("$4.10", "$4.10+"), or the tokens ("2.4M tokens") when no model had a price.
/// None when nothing was used.
pub fn short(u: &Usage) -> Option<String> {
    if u.is_empty() {
        return None;
    }
    Some(if u.priced() {
        money(u.cost(), !u.unpriced().is_empty())
    } else {
        format!("{} tokens", tokens(u.tokens().total()))
    })
}

/// The usage block: the cost and tokens, the tokens by kind, the cost by model, and the
/// models Blaze has no price for.
pub fn lines(u: &Usage) -> Vec<String> {
    let t = u.tokens();
    let all = format!("{} tokens", tokens(t.total()));
    let mut out = vec![if u.priced() {
        let cost = money(u.cost(), !u.unpriced().is_empty());
        format!("≈ {cost} at API prices · {all}")
    } else {
        all
    }];
    let mut kinds = format!(
        "in {} · out {} · cache write {} · cache read {}",
        tokens(t.input),
        tokens(t.output),
        tokens(t.cache_write_5m + t.cache_write_1h),
        tokens(t.cache_read)
    );
    match t.web_searches {
        0 => {}
        1 => kinds.push_str(" · 1 web search"),
        n => kinds.push_str(&format!(" · {n} web searches")),
    }
    out.push(kinds);
    let mut priced: Vec<_> = u.models.iter().filter(|(_, m)| m.priced).collect();
    priced.sort_by(|a, b| b.1.cost.total_cmp(&a.1.cost).then_with(|| a.0.cmp(b.0)));
    if !priced.is_empty() {
        let each: Vec<String> = priced
            .iter()
            .map(|(name, m)| format!("{name} {}", money(m.cost, false)))
            .collect();
        out.push(each.join(" · "));
    }
    let unpriced = u.unpriced();
    if !unpriced.is_empty() {
        out.push(format!(
            "No price for {} (its tokens are counted)",
            unpriced.join(", ")
        ));
    }
    out
}

/// The usage block and what the price means, for hover text.
pub fn hover(u: &Usage) -> String {
    format!("{}\n\n{PLAN_NOTE}", lines(u).join("\n"))
}

/// The project screen's line: "46 sessions · ≈ $212 at API prices", or "Adding up… 20 of 46"
/// while sessions are still being counted. None for a project without sessions.
pub fn project_line(sessions: usize, counted: usize, total: &Usage) -> Option<String> {
    if sessions == 0 {
        return None;
    }
    if counted < sessions {
        return Some(format!("Adding up… {counted} of {sessions}"));
    }
    let noun = if sessions == 1 { "session" } else { "sessions" };
    let count = format!("{} {noun}", thousands(sessions));
    Some(match short(total) {
        Some(_) if total.priced() => {
            let cost = money(total.cost(), !total.unpriced().is_empty());
            format!("{count} · ≈ {cost} at API prices")
        }
        Some(tokens_only) => format!("{count} · {tokens_only}"),
        None => count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use blaze_sessions::Usage;
    use blaze_sessions::prices::Tokens;
    use blaze_sessions::usage::ModelTotals;

    fn totals(input: u64, output: u64, write: u64, read: u64, cost: f64) -> ModelTotals {
        ModelTotals {
            tokens: Tokens {
                input,
                output,
                cache_write_5m: write,
                cache_write_1h: 0,
                cache_read: read,
                web_searches: 0,
            },
            cost,
            priced: true,
        }
    }

    fn usage(models: Vec<(&str, ModelTotals)>) -> Usage {
        Usage {
            models: models.into_iter().map(|(k, m)| (k.to_owned(), m)).collect(),
        }
    }

    /// Opus 5.5 $3.80 and Haiku 5.5 $0.30: in 120k, out 80k, write 300k, read 1.9M.
    fn two_models() -> Usage {
        usage(vec![
            (
                "Opus 5.5",
                totals(100_000, 70_000, 300_000, 1_500_000, 3.80),
            ),
            ("Haiku 5.5", totals(20_000, 10_000, 0, 400_000, 0.30)),
        ])
    }

    fn unpriced(input: u64) -> ModelTotals {
        ModelTotals {
            priced: false,
            ..totals(input, 0, 0, 0, 0.0)
        }
    }

    #[test]
    fn money_formats() {
        assert_eq!(money(0.004, false), "<$0.01");
        assert_eq!(money(4.1, false), "$4.10");
        assert_eq!(money(4.1, true), "$4.10+");
        assert_eq!(money(99.994, false), "$99.99");
        assert_eq!(money(99.996, false), "$100");
        assert_eq!(money(212.4, false), "$212");
        assert_eq!(money(1234.0, false), "$1,234");
    }

    #[test]
    fn token_formats() {
        assert_eq!(tokens(830), "830");
        assert_eq!(tokens(1_500), "1.5k");
        assert_eq!(tokens(2_000), "2k");
        assert_eq!(tokens(12_345), "12k");
        assert_eq!(tokens(830_000), "830k");
        assert_eq!(tokens(999_999), "1M");
        assert_eq!(tokens(2_400_000), "2.4M");
        assert_eq!(tokens(38_000_000), "38M");
        assert_eq!(tokens(1_200_000_000), "1.2B");
    }

    #[test]
    fn the_usage_block_lines() {
        assert_eq!(
            lines(&two_models()),
            [
                "≈ $4.10 at API prices · 2.4M tokens",
                "in 120k · out 80k · cache write 300k · cache read 1.9M",
                "Opus 5.5 $3.80 · Haiku 5.5 $0.30",
            ]
        );
        assert_eq!(short(&two_models()).as_deref(), Some("$4.10"));
    }

    #[test]
    fn an_unpriced_model_is_named() {
        let mut u = two_models();
        u.models.insert("claude-next-9".into(), unpriced(1_000));
        let lines = lines(&u);
        assert!(
            lines[0].starts_with("≈ $4.10+ at API prices · "),
            "{lines:?}"
        );
        assert_eq!(
            lines.last().unwrap(),
            "No price for claude-next-9 (its tokens are counted)"
        );
        assert_eq!(short(&u).as_deref(), Some("$4.10+"));
    }

    #[test]
    fn nothing_priced_shows_tokens_only() {
        let u = usage(vec![("claude-next-9", unpriced(2_400_000))]);
        assert_eq!(short(&u).as_deref(), Some("2.4M tokens"));
        assert_eq!(lines(&u)[0], "2.4M tokens");
        assert_eq!(short(&Usage::default()), None);
    }

    #[test]
    fn web_searches_join_the_token_line() {
        let mut u = two_models();
        u.models.get_mut("Opus 5.5").unwrap().tokens.web_searches = 3;
        assert!(
            lines(&u)[1].ends_with(" · 3 web searches"),
            "{:?}",
            lines(&u)
        );
        u.models.get_mut("Opus 5.5").unwrap().tokens.web_searches = 1;
        assert!(lines(&u)[1].ends_with(" · 1 web search"));
    }

    #[test]
    fn hover_says_what_the_price_means() {
        let h = hover(&two_models());
        assert!(h.contains("at API prices"), "{h}");
        assert!(h.contains("On a Claude plan (Pro, Max), tokens aren't billed one by one."));
    }

    #[test]
    fn project_line_while_adding_up_and_done() {
        let total = usage(vec![("Opus 5.5", totals(1, 0, 0, 0, 212.4))]);
        let tiny = usage(vec![("Opus 5.5", totals(1, 0, 0, 0, 0.001))]);
        assert_eq!(project_line(0, 0, &Usage::default()), None);
        assert_eq!(
            project_line(46, 20, &total).as_deref(),
            Some("Adding up… 20 of 46")
        );
        assert_eq!(
            project_line(46, 46, &total).as_deref(),
            Some("46 sessions · ≈ $212 at API prices")
        );
        assert_eq!(
            project_line(1, 1, &tiny).as_deref(),
            Some("1 session · ≈ <$0.01 at API prices")
        );
    }
}
