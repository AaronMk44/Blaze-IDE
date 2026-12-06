//! How Claude Code names its per-project folders, and comparing project paths.

use std::path::Path;

/// Folder name Claude Code uses under `~/.claude/projects` for a project path:
/// every character that isn't an ASCII letter or digit becomes `-`.
///
/// `/home/u/my_app` → `-home-u-my-app`, `C:\code\x` → `C--code-x`.
/// The mapping is lossy (`a_b` and `a-b` collide), so always check a session's `cwd` too.
pub fn encode_project_path(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// A path in a form that can be compared: no `\\?\` prefix, no trailing separator,
/// and on Windows `/` → `\` and lowercase (Windows paths ignore case).
pub fn normalize(path: &Path) -> String {
    let s = path.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let s = if cfg!(windows) {
        s.replace('/', "\\").to_lowercase()
    } else {
        s.to_owned()
    };
    let trimmed = s.trim_end_matches(['/', '\\']);
    // Keep a lone root ("/" or "C:\") meaningful.
    if trimmed.is_empty() || trimmed.ends_with(':') {
        s
    } else {
        trimmed.to_owned()
    }
}

/// True if two paths name the same folder (see [`normalize`]).
pub fn same_path(a: &Path, b: &Path) -> bool {
    normalize(a) == normalize(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_unix_paths() {
        assert_eq!(
            encode_project_path(Path::new("/home/u/my_app")),
            "-home-u-my-app"
        );
    }

    #[test]
    fn encodes_windows_paths() {
        assert_eq!(encode_project_path(Path::new(r"C:\code\x")), "C--code-x");
        assert_eq!(
            encode_project_path(Path::new(r"D:\DEV SANDBOX\New folder (2)")),
            "D--DEV-SANDBOX-New-folder--2-"
        );
        assert_eq!(
            encode_project_path(Path::new(r"D:\DEV SANDBOX\Network Maangement - RouterOS")),
            "D--DEV-SANDBOX-Network-Maangement---RouterOS"
        );
    }

    #[test]
    fn non_ascii_letters_become_dashes() {
        assert_eq!(encode_project_path(Path::new("/home/é")), "-home--");
    }

    #[test]
    fn trailing_separator_does_not_matter() {
        assert!(same_path(Path::new("/a/b/"), Path::new("/a/b")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_ignore_case_slashes_and_verbatim_prefix() {
        assert!(same_path(
            Path::new(r"C:\Work\App"),
            Path::new(r"c:\work\app")
        ));
        assert!(same_path(
            Path::new("C:/work/app"),
            Path::new(r"C:\work\app")
        ));
        assert!(same_path(
            Path::new(r"\\?\C:\work\app"),
            Path::new(r"C:\work\app")
        ));
        assert!(!same_path(
            Path::new(r"C:\work\app"),
            Path::new(r"C:\work\app2")
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_paths_keep_case() {
        assert!(!same_path(Path::new("/a/App"), Path::new("/a/app")));
    }
}
