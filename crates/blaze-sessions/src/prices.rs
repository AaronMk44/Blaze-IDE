//! What a Claude reply cost at API prices, from the token counts saved with it.
//!
//! Prices are per million tokens, from Anthropic's pricing page (checked 2026-12-16). On a
//! Claude plan (Pro, Max) tokens aren't billed one by one, so this is what the same work
//! would cost on the API.

/// One reply's token counts (or a sum of them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    /// Written to the 5-minute prompt cache.
    pub cache_write_5m: u64,
    /// Written to the 1-hour prompt cache.
    pub cache_write_1h: u64,
    pub cache_read: u64,
    /// Not tokens: web searches are billed per search.
    pub web_searches: u64,
}

impl Tokens {
    /// Input, output, cache writes and cache reads (not web searches).
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_write_5m + self.cache_write_1h + self.cache_read
    }

    /// Field by field, the larger number.
    pub fn max(self, other: Tokens) -> Tokens {
        Tokens {
            input: self.input.max(other.input),
            output: self.output.max(other.output),
            cache_write_5m: self.cache_write_5m.max(other.cache_write_5m),
            cache_write_1h: self.cache_write_1h.max(other.cache_write_1h),
            cache_read: self.cache_read.max(other.cache_read),
            web_searches: self.web_searches.max(other.web_searches),
        }
    }

    pub fn add(&mut self, other: &Tokens) {
        self.input += other.input;
        self.output += other.output;
        self.cache_write_5m += other.cache_write_5m;
        self.cache_write_1h += other.cache_write_1h;
        self.cache_read += other.cache_read;
        self.web_searches += other.web_searches;
    }

    /// Field by field, `self - other` (never below 0).
    pub fn minus(&self, other: &Tokens) -> Tokens {
        Tokens {
            input: self.input.saturating_sub(other.input),
            output: self.output.saturating_sub(other.output),
            cache_write_5m: self.cache_write_5m.saturating_sub(other.cache_write_5m),
            cache_write_1h: self.cache_write_1h.saturating_sub(other.cache_write_1h),
            cache_read: self.cache_read.saturating_sub(other.cache_read),
            web_searches: self.web_searches.saturating_sub(other.web_searches),
        }
    }

    /// The prompt's size: everything the model read.
    fn prompt(&self) -> u64 {
        self.input + self.cache_write_5m + self.cache_write_1h + self.cache_read
    }
}

/// One reply's `usage` record.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reply {
    pub tokens: Tokens,
    /// `usage.speed` was `"fast"` (fast mode).
    pub fast: bool,
    /// `usage.inference_geo` was `"us"` (US-only inference).
    pub us_only: bool,
}

/// USD per million tokens.
#[derive(Clone, Copy, Debug)]
struct Price {
    input: f64,
    write_5m: f64,
    write_1h: f64,
    read: f64,
    output: f64,
}

const fn price(input: f64, write_5m: f64, write_1h: f64, read: f64, output: f64) -> Price {
    Price {
        input,
        write_5m,
        write_1h,
        read,
        output,
    }
}

const FABLE_5_2: Price = price(8.0, 10.0, 16.0, 0.20, 40.0);
const FABLE_5_1: Price = price(10.0, 12.5, 20.0, 0.25, 50.0);
const FABLE_5: Price = price(10.0, 12.5, 20.0, 1.0, 50.0);
const OPUS_5_5: Price = price(4.0, 5.0, 8.0, 0.20, 20.0);
const OPUS_5: Price = price(5.0, 6.25, 10.0, 0.50, 25.0);
const OPUS_4_1: Price = price(15.0, 18.75, 30.0, 1.50, 75.0);
const SONNET_5_5: Price = price(2.0, 2.5, 4.0, 0.10, 10.0);
const SONNET_5: Price = price(2.0, 2.5, 4.0, 0.20, 10.0);
const SONNET_4: Price = price(3.0, 3.75, 6.0, 0.30, 15.0);
const HAIKU_5_5: Price = price(0.10, 0.125, 0.20, 0.01, 0.50);
/// Haiku 5.5 when a reply's prompt is over [`HAIKU_TIER`] tokens.
const HAIKU_5_5_LONG: Price = price(0.50, 0.625, 1.0, 0.05, 2.50);
const HAIKU_4_5: Price = price(1.0, 1.25, 2.0, 0.10, 5.0);
const HAIKU_TIER: u64 = 100_000;

/// What a model is called, and how it is priced.
struct Model {
    family: &'static str,
    version: &'static str,
    price: Price,
    /// Fast mode exists (and doubles every price).
    fast: bool,
    /// 4.6 and later: US-only inference costs 1.1 times as much.
    geo: bool,
}

const fn model(
    family: &'static str,
    version: &'static str,
    price: Price,
    fast: bool,
    geo: bool,
) -> Model {
    Model {
        family,
        version,
        price,
        fast,
        geo,
    }
}

const MODELS: &[Model] = &[
    model("fable", "5.2", FABLE_5_2, true, true),
    model("mythos", "5.2", FABLE_5_2, true, true),
    model("fable", "5.1", FABLE_5_1, false, true),
    model("mythos", "5.1", FABLE_5_1, false, true),
    model("fable", "5", FABLE_5, false, true),
    model("mythos", "5", FABLE_5, false, true),
    model("opus", "5.5", OPUS_5_5, true, true),
    model("opus", "5", OPUS_5, true, true),
    model("opus", "4.8", OPUS_5, false, true),
    model("opus", "4.7", OPUS_5, false, true),
    model("opus", "4.6", OPUS_5, false, true),
    model("opus", "4.5", OPUS_5, false, false),
    model("opus", "4.1", OPUS_4_1, false, false),
    model("opus", "4", OPUS_4_1, false, false),
    model("sonnet", "5.5", SONNET_5_5, false, true),
    model("sonnet", "5", SONNET_5, false, true),
    model("sonnet", "4.6", SONNET_4, false, true),
    model("sonnet", "4.5", SONNET_4, false, false),
    model("sonnet", "4", SONNET_4, false, false),
    model("haiku", "5.5", HAIKU_5_5, false, true),
    model("haiku", "4.5", HAIKU_4_5, false, false),
];

/// A web search, in USD ($10 per 1,000).
const WEB_SEARCH: f64 = 0.01;

/// `claude-opus-4-5-20251101` → ("opus", "4.5"). Works on ids with a platform prefix
/// (`us.anthropic.claude-…`) and a date or version suffix. None for anything else, including
/// old ids that put the version first (`claude-3-5-haiku-…`).
fn parse(id: &str) -> Option<(&str, String)> {
    let start = id.rfind("claude-")? + "claude-".len();
    // Parts end at "-", and at "@" (a date), "[" (a context size) or ":" (a revision).
    let mut parts = id[start..].split(['-', '@', '[', ':']).peekable();
    let family = parts
        .next()
        .filter(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_alphabetic()))?;
    let digits = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit());
    let mut version = Vec::new();
    while let Some(p) = parts.next_if(|p| p.len() <= 2 && digits(p)) {
        version.push(p);
    }
    // "5x" is no version part; a date ("20251101") or a tag ("v1", "1m]") ends the version.
    let odd = parts.peek().is_some_and(|p| {
        p.starts_with(|c: char| c.is_ascii_digit()) && !digits(p) && !p.ends_with(']')
    });
    if version.is_empty() || odd {
        return None;
    }
    Some((family, version.join(".")))
}

fn find(id: &str) -> Option<&'static Model> {
    let (family, version) = parse(id)?;
    MODELS
        .iter()
        .find(|m| m.family == family && m.version == version)
}

/// "Opus 4.5" for `claude-opus-4-5-20251101`; None when Blaze has no price for the model.
pub fn model_name(id: &str) -> Option<String> {
    let m = find(id)?;
    let mut family = m.family.to_owned();
    family[..1].make_ascii_uppercase();
    Some(format!("{family} {}", m.version))
}

/// What `reply` cost on `model` in USD, or None when Blaze has no price for the model.
pub fn reply_cost(model: &str, reply: &Reply) -> Option<f64> {
    let m = find(model)?;
    let t = &reply.tokens;
    let long_haiku = m.family == "haiku" && m.version == "5.5" && t.prompt() > HAIKU_TIER;
    let p = if long_haiku { HAIKU_5_5_LONG } else { m.price };
    let per = |n: u64, usd: f64| n as f64 * usd / 1_000_000.0;
    let mut usd = per(t.input, p.input)
        + per(t.cache_write_5m, p.write_5m)
        + per(t.cache_write_1h, p.write_1h)
        + per(t.cache_read, p.read)
        + per(t.output, p.output);
    if reply.fast && m.fast {
        usd *= 2.0;
    }
    if reply.us_only && m.geo {
        usd *= 1.1;
    }
    Some(usd + t.web_searches as f64 * WEB_SEARCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(input: u64, output: u64, w5: u64, w1: u64, read: u64) -> Tokens {
        Tokens {
            input,
            output,
            cache_write_5m: w5,
            cache_write_1h: w1,
            cache_read: read,
            web_searches: 0,
        }
    }

    fn plain(t: Tokens) -> Reply {
        Reply {
            tokens: t,
            fast: false,
            us_only: false,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn cost(model: &str, reply: Reply) -> f64 {
        reply_cost(model, &reply).unwrap()
    }

    #[test]
    fn ids_with_a_date_or_context_suffix_get_the_right_price() {
        let name = |id: &str| model_name(id);
        assert_eq!(
            name("claude-opus-4-5@20251101").as_deref(),
            Some("Opus 4.5")
        );
        assert_eq!(
            name("claude-haiku-4-5@20251001").as_deref(),
            Some("Haiku 4.5")
        );
        assert_eq!(name("claude-opus-4-6[1m]").as_deref(), Some("Opus 4.6"));
        assert_eq!(
            name("us.anthropic.claude-opus-4-5-20251101-v1:0").as_deref(),
            Some("Opus 4.5")
        );
        // A version part with letters after its digits is not a version.
        assert_eq!(name("claude-opus-4-5x"), None);
    }

    #[test]
    fn model_ids_map_to_names() {
        let name = |id: &str| model_name(id);
        assert_eq!(name("claude-opus-5-5").as_deref(), Some("Opus 5.5"));
        assert_eq!(
            name("claude-opus-4-5-20251101").as_deref(),
            Some("Opus 4.5")
        );
        assert_eq!(name("claude-opus-4-20250514").as_deref(), Some("Opus 4"));
        assert_eq!(
            name("claude-opus-4-1-20250805").as_deref(),
            Some("Opus 4.1")
        );
        assert_eq!(
            name("claude-sonnet-4-5-20250929").as_deref(),
            Some("Sonnet 4.5")
        );
        assert_eq!(
            name("claude-haiku-4-5-20251001").as_deref(),
            Some("Haiku 4.5")
        );
        assert_eq!(name("claude-fable-5-2").as_deref(), Some("Fable 5.2"));
        assert_eq!(name("claude-mythos-5-1").as_deref(), Some("Mythos 5.1"));
        assert_eq!(
            name("us.anthropic.claude-sonnet-4-6-v1:0").as_deref(),
            Some("Sonnet 4.6")
        );
        assert_eq!(name("claude-3-5-haiku-20241022"), None);
        assert_eq!(name("<synthetic>"), None);
        assert_eq!(name("gpt-4"), None);
    }

    #[test]
    fn each_token_kind_has_its_price() {
        // Opus 5.5: $4 in, $5 5m write, $8 1h write, $0.20 read, $20 out (per million).
        let m = 1_000_000;
        let opus = "claude-opus-5-5";
        assert!(close(cost(opus, plain(tokens(m, 0, 0, 0, 0))), 4.0));
        assert!(close(cost(opus, plain(tokens(0, m, 0, 0, 0))), 20.0));
        assert!(close(cost(opus, plain(tokens(0, 0, m, 0, 0))), 5.0));
        assert!(close(cost(opus, plain(tokens(0, 0, 0, m, 0))), 8.0));
        assert!(close(cost(opus, plain(tokens(0, 0, 0, 0, m))), 0.20));
        // Opus 4.1: $15 / $75, reads $1.50.
        let old = "claude-opus-4-1-20250805";
        assert!(close(cost(old, plain(tokens(m, m, 0, 0, m))), 91.5));
    }

    #[test]
    fn haiku_5_5_costs_more_over_100k_prompt_tokens() {
        // Prompt = input + cache writes + cache reads.
        let low = cost(
            "claude-haiku-5-5",
            plain(tokens(50_000, 1_000, 0, 0, 50_000)),
        );
        assert!(
            close(low, 0.05 * 0.10 + 0.001 * 0.50 + 0.05 * 0.01),
            "{low}"
        );
        let high = cost(
            "claude-haiku-5-5",
            plain(tokens(50_000, 1_000, 0, 0, 50_001)),
        );
        assert!(
            close(high, 0.05 * 0.50 + 0.001 * 2.50 + 0.050001 * 0.05),
            "{high}"
        );
    }

    #[test]
    fn fast_mode_doubles_the_price_where_it_exists() {
        let fast = Reply {
            tokens: tokens(1_000_000, 1_000_000, 0, 0, 0),
            fast: true,
            us_only: false,
        };
        assert!(close(cost("claude-opus-5-5", fast), 48.0)); // $8 + $40
        assert!(close(cost("claude-fable-5-2", fast), 96.0)); // $16 + $80
        // No fast mode on Sonnet 5.5: the flag changes nothing.
        assert!(close(cost("claude-sonnet-5-5", fast), 12.0));
    }

    #[test]
    fn us_only_inference_costs_a_tenth_more_on_4_6_and_later() {
        let us = Reply {
            tokens: tokens(1_000_000, 0, 0, 0, 0),
            fast: false,
            us_only: true,
        };
        assert!(close(cost("claude-sonnet-4-6", us), 3.3));
        assert!(close(cost("claude-sonnet-4-5-20250929", us), 3.0));
    }

    #[test]
    fn web_searches_cost_a_cent_each() {
        let mut t = tokens(0, 0, 0, 0, 0);
        t.web_searches = 3;
        assert!(close(cost("claude-sonnet-5-5", plain(t)), 0.03));
    }

    #[test]
    fn unknown_models_have_no_cost() {
        let reply = plain(tokens(1, 1, 0, 0, 0));
        assert_eq!(reply_cost("claude-3-5-haiku-20241022", &reply), None);
    }

    #[test]
    fn total_counts_tokens_not_searches() {
        let mut t = tokens(1, 2, 3, 4, 5);
        t.web_searches = 100;
        assert_eq!(t.total(), 15);
    }
}
