//! How Blaze starts `claude` for a session (BLAZE_SPEC.md §7.3).

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    New,
    Resume,
    Fork,
}

impl LaunchMode {
    /// Shown in the session header.
    pub fn label(self) -> &'static str {
        match self {
            LaunchMode::New => "claude --session-id",
            LaunchMode::Resume => "claude --resume",
            LaunchMode::Fork => "claude --fork-session",
        }
    }
}

/// One `claude` start. `id` is the session the terminal writes to, known before the
/// `.jsonl` file exists, so the terminal and the session list can be linked right away.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub mode: LaunchMode,
    pub id: String,
    /// The session resumed or forked.
    pub source: Option<String>,
}

impl Launch {
    pub fn new_session() -> Self {
        Self {
            mode: LaunchMode::New,
            id: new_id(),
            source: None,
        }
    }

    pub fn resume(id: &str) -> Self {
        Self {
            mode: LaunchMode::Resume,
            id: id.to_owned(),
            source: Some(id.to_owned()),
        }
    }

    /// A copy of `source` under a new id.
    pub fn fork(source: &str) -> Self {
        Self {
            mode: LaunchMode::Fork,
            id: new_id(),
            source: Some(source.to_owned()),
        }
    }

    /// Arguments for `claude`.
    pub fn args(&self) -> Vec<String> {
        let source = self.source.clone().unwrap_or_else(|| self.id.clone());
        let args: Vec<&str> = match self.mode {
            LaunchMode::New => vec!["--session-id", &self.id],
            LaunchMode::Resume => vec!["--resume", &self.id],
            LaunchMode::Fork => vec![
                "--resume",
                &source,
                "--fork-session",
                "--session-id",
                &self.id,
            ],
        };
        args.into_iter().map(str::to_owned).collect()
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The `claude` program: `custom` if set, else the first one on PATH.
pub fn find_claude(custom: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = custom {
        return if path.is_file() {
            Ok(path.to_path_buf())
        } else {
            Err(format!(
                "The claude_path in Blaze's config.toml doesn't exist: {}",
                path.display()
            ))
        };
    }
    blaze_term::command::find_program("claude").ok_or_else(|| {
        "Couldn't find `claude` on your PATH. Install Claude Code, or set claude_path in Blaze's config.toml."
            .to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "7f3a91c2-1111-4222-8333-444455556666";

    #[test]
    fn new_session_passes_its_own_id() {
        let l = Launch::new_session();
        assert_eq!(l.mode, LaunchMode::New);
        assert_eq!(l.args(), ["--session-id", l.id.as_str()]);
        assert!(l.source.is_none());
    }

    #[test]
    fn resume_keeps_the_session_id() {
        let l = Launch::resume(SRC);
        assert_eq!(l.id, SRC);
        assert_eq!(l.args(), ["--resume", SRC]);
    }

    #[test]
    fn fork_gets_a_new_id_up_front() {
        // `--session-id` with `--resume` needs `--fork-session` (checked with claude 2.1).
        let l = Launch::fork(SRC);
        assert_ne!(l.id, SRC);
        assert_eq!(l.source.as_deref(), Some(SRC));
        assert_eq!(
            l.args(),
            [
                "--resume",
                SRC,
                "--fork-session",
                "--session-id",
                l.id.as_str()
            ]
        );
    }

    #[test]
    fn new_ids_are_v4_uuids() {
        let a = Launch::new_session().id;
        let b = Launch::new_session().id;
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(a.as_bytes()[14], b'4');
    }

    #[test]
    fn custom_claude_path_is_used_when_it_exists() {
        let exe = std::env::current_exe().unwrap();
        assert_eq!(find_claude(Some(&exe)), Ok(exe));
    }

    #[test]
    fn missing_custom_claude_path_is_an_error_naming_it() {
        let err = find_claude(Some(Path::new("/no/such/claude"))).unwrap_err();
        assert!(err.contains("/no/such/claude"), "{err}");
    }
}
