//! Where a session runs: on Claude (Anthropic's servers, with your own sign-in) or on a
//! local model server that speaks the same API (Ollama).
//!
//! Once there is a choice, Blaze never makes it for you: see [`must_ask`].

use std::collections::HashMap;

use serde::Deserialize;

use crate::config::LocalModel;
use crate::launch::{Launch, LaunchMode};

/// Ollama's address on the same computer.
pub const DEFAULT_URL: &str = "http://127.0.0.1:11434";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Claude,
    Local,
}

/// A local model server and the model to ask it for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalTarget {
    pub url: String,
    pub model: String,
    /// Start asking fewer questions: file edits, and commands kept inside the project by
    /// Claude Code's sandbox, run without asking (see [`LocalTarget::args`]).
    pub hands_off: bool,
    /// How many tokens the model reads at once, when known.
    pub context: Option<u32>,
}

/// Claude Code can keep the commands it runs inside the project folder (macOS, Linux).
/// On Windows it has no such sandbox outside WSL.
pub const SANDBOX: bool = cfg!(not(windows));

/// Claude Code settings for a hands-off local session: run shell commands in the sandbox
/// and don't ask about the ones that stay inside it.
///
/// Claude Code's own auto mode is no use to a local model. Its safety check runs on
/// Anthropic's servers, which a local session never reaches, so every checked step asks
/// ("Auto mode can't check actions in this session"). Running the check on the local model
/// (`CLAUDE_CODE_AUTO_MODE_SERVER=0`) takes most of a minute per step and often fails,
/// and Claude Code is removing that switch.
const SANDBOX_SETTINGS: &str = r#"{"sandbox":{"enabled":true,"autoAllowBashIfSandboxed":true}}"#;

impl LocalTarget {
    /// The environment that sends `claude` to the local server instead of Anthropic. Every
    /// model `claude` might pick by itself (the small one for titles, the one for
    /// subagents) is set to the local model too, so nothing leaves for another server.
    pub fn env(&self) -> HashMap<String, String> {
        let model = self.model.as_str();
        let mut env: HashMap<String, String> = [
            ("ANTHROPIC_BASE_URL", self.url.as_str()),
            // Claude Code wants a token; Ollama ignores it.
            ("ANTHROPIC_AUTH_TOKEN", "ollama"),
            ("ANTHROPIC_API_KEY", ""),
            ("ANTHROPIC_MODEL", model),
            ("ANTHROPIC_DEFAULT_OPUS_MODEL", model),
            ("ANTHROPIC_DEFAULT_SONNET_MODEL", model),
            ("ANTHROPIC_DEFAULT_HAIKU_MODEL", model),
            ("CLAUDE_CODE_SUBAGENT_MODEL", model),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
            // "How is Claude doing?" would rate a model that isn't Claude.
            ("CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY", "1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        // Claude Code doesn't know the model and would assume a million tokens: it would
        // say so on its start screen, and tidy up the conversation far too late.
        if let Some(tokens) = self.context {
            env.insert(
                "CLAUDE_CODE_MAX_CONTEXT_TOKENS".to_owned(),
                tokens.to_string(),
            );
        }
        env
    }

    /// Extra arguments for `claude`. Naming the model here as well means that if the
    /// request ever reached Anthropic anyway (a `claude` settings file can override the
    /// environment), it would be refused for an unknown model instead of answered.
    pub fn args(&self) -> Vec<String> {
        let mut args = vec!["--model".to_owned(), self.model.clone()];
        if self.hands_off {
            args.extend(["--permission-mode".to_owned(), "acceptEdits".to_owned()]);
            if SANDBOX {
                args.extend(["--settings".to_owned(), SANDBOX_SETTINGS.to_owned()]);
            }
        }
        args
    }

    /// The server is on this computer, so nothing leaves it.
    pub fn on_this_computer(&self) -> bool {
        split_url(&self.url).is_some_and(|u| {
            let host = u.host.to_ascii_lowercase();
            host == "localhost" || host == "::1" || host.starts_with("127.")
        })
    }
}

/// What a session last ran on, from the model named in its latest reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LastRun {
    Claude,
    /// A model that isn't Claude's, by name: a local one.
    Other(String),
    /// No reply was found in the session file.
    Unknown,
}

pub fn last_run(model: Option<&str>) -> LastRun {
    match model.map(str::trim).filter(|m| !m.is_empty()) {
        None => LastRun::Unknown,
        Some(m) if is_claude_model(m) => LastRun::Claude,
        Some(m) => LastRun::Other(m.to_owned()),
    }
}

/// Anthropic's model ids all carry the name, on every platform
/// (`claude-opus-5-5`, `us.anthropic.claude-…`, `claude-…@20260101`).
pub fn is_claude_model(name: &str) -> bool {
    name.to_ascii_lowercase().contains("claude")
}

/// Whether Blaze has to stop and ask where a session runs, instead of starting it.
///
/// - With a local model set up there are two places it could run, so every new session,
///   resume and fork asks.
/// - A session that last ran on a model that isn't Claude's is never resumed or forked
///   without asking, even with no local model set up now: resuming it on Claude would send
///   its whole conversation to Anthropic.
///
/// With no local model and nothing but Claude in the session's past there is nothing to
/// choose, and Blaze starts `claude` as it always did.
pub fn must_ask(mode: LaunchMode, local_ready: bool, last: &LastRun) -> bool {
    match mode {
        LaunchMode::New => local_ready,
        LaunchMode::Resume | LaunchMode::Fork => local_ready || matches!(last, LastRun::Other(_)),
    }
}

/// The question "where should this session run?", open until it is answered.
#[derive(Clone, Debug, PartialEq)]
pub struct StartPrompt {
    pub project: String,
    pub launch: Launch,
    /// The title of the session resumed or forked.
    pub title: Option<String>,
    pub last: LastRun,
}

/// The Local model dialog: what was typed, and what the server said it has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalModelForm {
    pub url: String,
    pub model: String,
    /// Start local sessions asking fewer questions.
    pub hands_off: bool,
    /// How many tokens the model reads at once, as typed; empty when not known.
    pub context: String,
    /// A local model is saved now, so "Turn off" is offered.
    pub saved: bool,
    /// The address a list of models was asked for, while waiting for it.
    pub asking: Option<String>,
    /// The server's models, or why they couldn't be listed.
    pub found: Option<Result<Vec<FoundModel>, String>>,
    pub error: Option<String>,
    /// Put the keyboard in the Model field on the next frame.
    pub focus_model: bool,
}

impl LocalModelForm {
    pub fn new(saved: &LocalModel) -> Self {
        let url = saved.url.trim();
        Self {
            url: if url.is_empty() { DEFAULT_URL } else { url }.to_owned(),
            model: saved.model.trim().to_owned(),
            hands_off: saved.hands_off,
            context: saved.context.map(|n| n.to_string()).unwrap_or_default(),
            saved: saved.target().is_some(),
            focus_model: true,
            ..Self::default()
        }
    }

    /// What to save, or the message to show.
    pub fn check(&self) -> Result<LocalModel, String> {
        let url = clean_url(&self.url)?;
        let model = self.model.trim();
        if model.is_empty() {
            return Err("Type the model's name, or pick one with Find models.".into());
        }
        if model.starts_with('-') || model.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("A model name can't start with - or contain spaces.".into());
        }
        Ok(LocalModel {
            url,
            model: model.to_owned(),
            hands_off: self.hands_off,
            context: context_typed(&self.context)?,
        })
    }

    /// Use one of the server's models: its name, and its context size when the server
    /// told it (an unknown size clears what was typed for another model).
    pub fn pick(&mut self, found: &FoundModel) {
        self.model = found.name.clone();
        self.context = found.context.map(|n| n.to_string()).unwrap_or_default();
        self.error = None;
    }
}

/// The smallest context size worth believing; less is a typing mistake.
const MIN_CONTEXT: u32 = 1_000;

/// The context size typed in the dialog: nothing, or a whole number of tokens
/// (`262144`, `262,144`).
fn context_typed(input: &str) -> Result<Option<u32>, String> {
    const HELP: &str = "The context size is a number of tokens, for example 262144. Leave it empty if you don't know it.";
    let digits: String = input
        .chars()
        .filter(|c| !matches!(c, ',' | '_' | ' '))
        .collect();
    if digits.is_empty() {
        return Ok(None);
    }
    match digits.parse::<u32>() {
        Ok(n) if n >= MIN_CONTEXT => Ok(Some(n)),
        _ => Err(HELP.to_owned()),
    }
}

/// A model the server has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundModel {
    pub name: String,
    /// How many tokens it reads at once, when the server said.
    pub context: Option<u32>,
}

/// A typed server address, tidied: no spaces around it, no `/` at the end. Nothing typed
/// means Ollama on this computer.
pub fn clean_url(input: &str) -> Result<String, String> {
    let text = input.trim().trim_end_matches('/');
    if text.is_empty() {
        return Ok(DEFAULT_URL.to_owned());
    }
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("The address can't contain spaces.".into());
    }
    match split_url(text) {
        Some(_) => Ok(text.to_owned()),
        None => Err("The address must look like http://127.0.0.1:11434.".into()),
    }
}

/// The parts of an `http://` or `https://` address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlParts<'a> {
    pub https: bool,
    /// Without the brackets of an IPv6 address.
    pub host: &'a str,
    pub port: Option<u16>,
    /// Empty, or starts with `/` and has no `/` at the end.
    pub path: &'a str,
}

pub fn split_url(url: &str) -> Option<UrlParts<'_>> {
    let (https, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://")?),
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (host, after) = v6.split_once(']')?;
        match after.strip_prefix(':') {
            Some(port) => (host, Some(port.parse().ok()?)),
            None if after.is_empty() => (host, None),
            None => return None,
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port.parse().ok()?)),
            None => (authority, None),
        }
    };
    if host.is_empty() || (host.contains(['@', ':']) && !authority.starts_with('[')) {
        return None;
    }
    Some(UrlParts {
        https,
        host,
        port,
        path: path.trim_end_matches('/'),
    })
}

/// The HTTP request for the server's list of models (Ollama's `/api/tags`). HTTP/1.0, so
/// the answer comes in one piece and the server closes the connection after it.
pub fn models_request(url: &UrlParts<'_>) -> String {
    format!(
        "GET {}/api/tags HTTP/1.0\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        url.path,
        host_header(url)
    )
}

/// The HTTP request for what the server knows about one model (Ollama's `/api/show`).
pub fn show_request(url: &UrlParts<'_>, model: &str) -> String {
    let body = serde_json::json!({ "model": model }).to_string();
    format!(
        "POST {}/api/show HTTP/1.0\r\nHost: {}\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        url.path,
        host_header(url),
        body.len()
    )
}

fn host_header(url: &UrlParts<'_>) -> String {
    let host = if url.host.contains(':') {
        format!("[{}]", url.host)
    } else {
        url.host.to_owned()
    };
    match url.port {
        Some(port) => format!("{host}:{port}"),
        None => host,
    }
}

/// The model's context size in the server's whole answer to [`show_request`]: the size it
/// is set to run with (`num_ctx`) when the model names one, else the most it can take
/// (`<family>.context_length`).
pub fn context_in(response: &[u8]) -> Option<u32> {
    #[derive(Deserialize)]
    struct Show {
        #[serde(default)]
        parameters: String,
        #[serde(default)]
        model_info: HashMap<String, serde_json::Value>,
    }
    let show: Show = serde_json::from_slice(&body_of(response).ok()?).ok()?;
    let set = show.parameters.lines().find_map(|line| {
        let (name, value) = line.trim().split_once(char::is_whitespace)?;
        (name == "num_ctx")
            .then(|| value.trim().parse::<u32>().ok())
            .flatten()
    });
    let most = show
        .model_info
        .iter()
        .find(|(key, _)| key.ends_with(".context_length"))
        .and_then(|(_, value)| u32::try_from(value.as_u64()?).ok());
    set.or(most).filter(|&n| n >= MIN_CONTEXT)
}

/// The model names in the server's whole answer to [`models_request`], sorted. A name's
/// `:latest` is left off: the server means the same model with or without it.
pub fn models_in(response: &[u8]) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Tags {
        models: Vec<Tag>,
    }
    #[derive(Deserialize)]
    struct Tag {
        name: String,
    }
    let tags: Tags = serde_json::from_slice(&body_of(response)?).map_err(|_| UNCLEAR)?;
    let mut names: Vec<String> = tags
        .models
        .into_iter()
        .map(|t| t.name.strip_suffix(":latest").unwrap_or(&t.name).to_owned())
        .filter(|n| !n.is_empty())
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

const UNCLEAR: &str = "The server's answer wasn't a list of models. Is this an Ollama address?";

/// The body of a whole HTTP answer, if the server said 200.
fn body_of(response: &[u8]) -> Result<Vec<u8>, String> {
    let split = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(UNCLEAR)?;
    let head = String::from_utf8_lossy(&response[..split]);
    let status = head.lines().next().unwrap_or_default();
    if status.split_whitespace().nth(1) != Some("200") {
        return Err(format!(
            "The server answered “{status}”. Is this an Ollama address?"
        ));
    }
    let chunked = head.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    let body = &response[split + 4..];
    if chunked {
        Ok(dechunk(body).ok_or(UNCLEAR)?)
    } else {
        Ok(body.to_vec())
    }
}

/// Join a `Transfer-Encoding: chunked` body (a server may use it even for HTTP/1.0).
fn dechunk(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = body.windows(2).position(|w| w == b"\r\n")?;
        let size = std::str::from_utf8(&body[..line_end]).ok()?;
        let size = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(body.get(..size)?);
        body = body.get(size..)?.strip_prefix(b"\r\n")?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> LocalTarget {
        LocalTarget {
            url: DEFAULT_URL.into(),
            model: "flint-1.1".into(),
            hands_off: false,
            context: None,
        }
    }

    #[test]
    fn the_context_size_is_passed_on_only_when_known() {
        assert!(
            !target()
                .env()
                .contains_key("CLAUDE_CODE_MAX_CONTEXT_TOKENS")
        );
        let sized = LocalTarget {
            context: Some(262_144),
            ..target()
        };
        assert_eq!(sized.env()["CLAUDE_CODE_MAX_CONTEXT_TOKENS"], "262144");
    }

    #[test]
    fn show_request_posts_the_model_name() {
        let url = split_url("http://127.0.0.1:11434").unwrap();
        let request = show_request(&url, "flint-1.1");
        assert!(request.starts_with("POST /api/show HTTP/1.0\r\nHost: 127.0.0.1:11434\r\n"));
        assert!(request.contains("Content-Length: 21\r\n"));
        assert!(request.ends_with("\r\n\r\n{\"model\":\"flint-1.1\"}"));
    }

    #[test]
    fn context_in_reads_the_size_the_model_runs_with() {
        let answer = |body: &str| format!("HTTP/1.0 200 OK\r\n\r\n{body}").into_bytes();
        let most = answer(
            r#"{"parameters":"temperature 1\ntop_k 20","model_info":{"general.architecture":"flint","flint.context_length":262144}}"#,
        );
        assert_eq!(context_in(&most), Some(262_144));
        let set = answer(
            r#"{"parameters":"num_ctx                        8192\ntop_k 20","model_info":{"flint.context_length":262144}}"#,
        );
        assert_eq!(context_in(&set), Some(8_192));
        assert_eq!(context_in(&answer(r#"{"model_info":{}}"#)), None);
        assert_eq!(
            context_in(&answer(r#"{"model_info":{"x.context_length":5}}"#)),
            None
        );
        assert_eq!(context_in(b"HTTP/1.0 404 Not Found\r\n\r\n{}"), None);
        assert_eq!(context_in(b"nonsense"), None);
    }

    #[test]
    fn local_env_sends_every_model_claude_might_pick_to_the_local_server() {
        let env = target().env();
        assert_eq!(env["ANTHROPIC_BASE_URL"], "http://127.0.0.1:11434");
        assert_eq!(env["ANTHROPIC_API_KEY"], "");
        assert!(!env["ANTHROPIC_AUTH_TOKEN"].is_empty());
        for key in [
            "ANTHROPIC_MODEL",
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "ANTHROPIC_DEFAULT_SONNET_MODEL",
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            "CLAUDE_CODE_SUBAGENT_MODEL",
        ] {
            assert_eq!(env[key], "flint-1.1", "{key}");
        }
    }

    #[test]
    fn local_args_name_the_model() {
        assert_eq!(target().args(), ["--model", "flint-1.1"]);
    }

    #[test]
    fn hands_off_accepts_edits_and_sandboxes_commands_only_when_it_is_on() {
        let mut target = target();
        assert!(!target.args().iter().any(|a| a == "--permission-mode"));
        assert!(!target.args().iter().any(|a| a == "--settings"));
        target.hands_off = true;
        let args = target.args();
        assert_eq!(
            args[..4],
            ["--model", "flint-1.1", "--permission-mode", "acceptEdits"]
        );
        // Never Claude Code's auto mode: its check can't reach a local model.
        assert!(!args.iter().any(|a| a == "auto"));
        if SANDBOX {
            assert_eq!(args[4], "--settings");
            let settings: serde_json::Value = serde_json::from_str(&args[5]).unwrap();
            assert_eq!(settings["sandbox"]["enabled"], true);
            assert_eq!(settings["sandbox"]["autoAllowBashIfSandboxed"], true);
            assert_eq!(args.len(), 6);
        } else {
            assert_eq!(args.len(), 4);
        }
    }

    #[test]
    fn this_computer_is_loopback_only() {
        let at = |url: &str| LocalTarget {
            url: url.into(),
            model: "m".into(),
            hands_off: false,
            context: None,
        };
        assert!(at("http://127.0.0.1:11434").on_this_computer());
        assert!(at("http://localhost:11434").on_this_computer());
        assert!(at("http://[::1]:11434").on_this_computer());
        assert!(!at("http://192.168.0.108:11434").on_this_computer());
        assert!(!at("https://models.example.com").on_this_computer());
    }

    #[test]
    fn last_run_reads_the_model_name() {
        assert_eq!(last_run(None), LastRun::Unknown);
        assert_eq!(last_run(Some("  ")), LastRun::Unknown);
        assert_eq!(last_run(Some("claude-opus-5-5")), LastRun::Claude);
        assert_eq!(
            last_run(Some("us.anthropic.claude-sonnet-5-5-v1:0")),
            LastRun::Claude
        );
        assert_eq!(
            last_run(Some("flint-1.1")),
            LastRun::Other("flint-1.1".into())
        );
    }

    #[test]
    fn without_a_local_model_claude_sessions_start_as_before() {
        for mode in [LaunchMode::New, LaunchMode::Resume, LaunchMode::Fork] {
            assert!(!must_ask(mode, false, &LastRun::Claude), "{mode:?}");
            assert!(!must_ask(mode, false, &LastRun::Unknown), "{mode:?}");
        }
    }

    #[test]
    fn with_a_local_model_every_start_asks() {
        for mode in [LaunchMode::New, LaunchMode::Resume, LaunchMode::Fork] {
            for last in [
                LastRun::Claude,
                LastRun::Unknown,
                LastRun::Other("flint-1.1".into()),
            ] {
                assert!(must_ask(mode, true, &last), "{mode:?} {last:?}");
            }
        }
    }

    #[test]
    fn a_session_that_ran_on_a_local_model_is_never_resumed_without_asking() {
        let last = LastRun::Other("flint-1.1".into());
        assert!(must_ask(LaunchMode::Resume, false, &last));
        assert!(must_ask(LaunchMode::Fork, false, &last));
        // A new session has no past.
        assert!(!must_ask(LaunchMode::New, false, &last));
    }

    #[test]
    fn clean_url_tidies_and_defaults() {
        assert_eq!(clean_url("  ").unwrap(), DEFAULT_URL);
        assert_eq!(
            clean_url(" http://localhost:11434/ ").unwrap(),
            "http://localhost:11434"
        );
        assert_eq!(
            clean_url("https://models.example.com/ollama").unwrap(),
            "https://models.example.com/ollama"
        );
        assert!(clean_url("localhost:11434").is_err());
        assert!(clean_url("http://").is_err());
        assert!(clean_url("http://local host").is_err());
        assert!(clean_url("http://host:port").is_err());
    }

    #[test]
    fn split_url_finds_host_port_and_path() {
        let u = split_url("http://127.0.0.1:11434").unwrap();
        assert_eq!(
            (u.https, u.host, u.port, u.path),
            (false, "127.0.0.1", Some(11434), "")
        );
        let u = split_url("https://models.example.com/ollama/").unwrap();
        assert_eq!(
            (u.https, u.host, u.port, u.path),
            (true, "models.example.com", None, "/ollama")
        );
        let u = split_url("http://[::1]:11434").unwrap();
        assert_eq!((u.host, u.port), ("::1", Some(11434)));
        assert!(split_url("ftp://x").is_none());
        assert!(split_url("http://user@host").is_none());
        assert!(split_url("http://[::1").is_none());
    }

    #[test]
    fn models_request_asks_for_the_tags() {
        let u = split_url("http://127.0.0.1:11434").unwrap();
        assert!(
            models_request(&u).starts_with("GET /api/tags HTTP/1.0\r\nHost: 127.0.0.1:11434\r\n")
        );
        let u = split_url("http://[::1]:11434/ollama").unwrap();
        assert!(
            models_request(&u)
                .starts_with("GET /ollama/api/tags HTTP/1.0\r\nHost: [::1]:11434\r\n")
        );
    }

    const TAGS: &str =
        r#"{"models":[{"name":"qwen3-coder:30b","size":1},{"name":"flint-1.1:latest","size":2}]}"#;

    #[test]
    fn models_in_reads_the_names_sorted_without_latest() {
        let response = format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{TAGS}");
        assert_eq!(
            models_in(response.as_bytes()).unwrap(),
            ["flint-1.1", "qwen3-coder:30b"]
        );
    }

    #[test]
    fn models_in_joins_a_chunked_answer() {
        let (a, b) = TAGS.split_at(20);
        let response = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
            a.len(),
            b.len()
        );
        assert_eq!(models_in(response.as_bytes()).unwrap().len(), 2);
    }

    #[test]
    fn models_in_explains_what_went_wrong() {
        let not_found = b"HTTP/1.0 404 Not Found\r\n\r\n404 page not found";
        assert!(models_in(not_found).unwrap_err().contains("404"));
        assert!(models_in(b"HTTP/1.0 200 OK\r\n\r\n<html>").is_err());
        assert!(models_in(b"garbage").is_err());
        let none = b"HTTP/1.0 200 OK\r\n\r\n{\"models\":[]}";
        assert!(models_in(none).unwrap().is_empty());
    }

    #[test]
    fn the_form_checks_what_was_typed() {
        let mut form = LocalModelForm::new(&LocalModel::default());
        assert_eq!(form.url, DEFAULT_URL);
        assert!(!form.saved);
        assert!(form.check().is_err(), "no model yet");
        form.model = " flint-1.1 ".into();
        form.url = "http://localhost:11434/".into();
        assert_eq!(
            form.check().unwrap(),
            LocalModel {
                url: "http://localhost:11434".into(),
                model: "flint-1.1".into(),
                hands_off: false,
                context: None,
            }
        );
        form.hands_off = true;
        assert!(form.check().unwrap().hands_off);
        form.context = " 262,144 ".into();
        assert_eq!(form.check().unwrap().context, Some(262_144));
        for wrong in ["lots", "12", "-5", "262k"] {
            form.context = wrong.into();
            assert!(form.check().is_err(), "{wrong}");
        }
        form.context.clear();
        // Picking a model takes its size, or clears the size typed for another one.
        form.pick(&FoundModel {
            name: "big".into(),
            context: Some(131_072),
        });
        assert_eq!(
            (form.model.as_str(), form.context.as_str()),
            ("big", "131072")
        );
        form.pick(&FoundModel {
            name: "odd".into(),
            context: None,
        });
        assert_eq!((form.model.as_str(), form.context.as_str()), ("odd", ""));
        form.model = "flint-1.1".into();
        form.model = "--dangerous".into();
        assert!(form.check().is_err());
        form.model = "two words".into();
        assert!(form.check().is_err());
    }
}
