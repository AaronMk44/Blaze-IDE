//! Finding programs and building the command line a PTY runs.

use std::io;
use std::path::{Path, PathBuf};

/// The program a PTY should start, ready for alacritty's `tty::Shell`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Launch {
    pub program: String,
    /// On Windows these are already quoted/escaped (we pass `escape_args: false`).
    pub args: Vec<String>,
}

/// The shell to run when no program is given.
///
/// - Windows: `pwsh.exe` (PowerShell 7) if installed, else `powershell.exe`.
/// - Elsewhere: `None`, which makes alacritty use the login shell from `$SHELL` / passwd.
pub fn default_shell() -> Option<String> {
    if cfg!(windows) {
        let shell = find_program("pwsh").unwrap_or_else(|| PathBuf::from("powershell.exe"));
        Some(shell.to_string_lossy().into_owned())
    } else {
        None
    }
}

/// Look a program up on `PATH`. Names containing a path separator are checked as-is.
///
/// On Windows this tries the `PATHEXT` extensions, and prefers a real executable
/// (`.exe`/`.com`) anywhere on `PATH` over a `.cmd`/`.bat` wrapper.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let candidate = Path::new(name);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let exts: Vec<String> = if cfg!(windows) {
        let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let mut v: Vec<String> = Vec::new();
        if candidate.extension().is_some() {
            v.push(String::new()); // already has an extension, e.g. "claude.exe"
        }
        v.extend([".exe".to_owned(), ".com".to_owned()]);
        for e in pathext.split(';').filter(|e| !e.is_empty()) {
            let e = e.to_ascii_lowercase();
            if !v.contains(&e) {
                v.push(e);
            }
        }
        v
    } else {
        vec![String::new()]
    };
    let path = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    for ext in &exts {
        for dir in &dirs {
            let p = dir.join(format!("{name}{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Work out how to start `program` with `args`.
///
/// On Windows, `.cmd`/`.bat` files can't be started directly, so they run through
/// `cmd.exe /d /s /c "…"`. Paths with spaces are quoted.
pub(crate) fn launch(program: &str, args: &[String]) -> io::Result<Launch> {
    if !cfg!(windows) {
        return Ok(Launch {
            program: program.to_owned(),
            args: args.to_vec(),
        });
    }
    let path = find_program(program).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("`{program}` was not found on PATH"),
        )
    })?;
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    let path_str = path.to_string_lossy().into_owned();
    if matches!(ext.as_deref(), Some("cmd" | "bat")) {
        let mut inner = quote_windows_arg(&path_str);
        for a in args {
            inner.push(' ');
            inner.push_str(&quote_windows_arg(a));
        }
        let cmd = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
        Ok(Launch {
            program: quote_windows_arg(&cmd),
            args: vec![
                "/d".into(),
                "/s".into(),
                "/c".into(),
                format!("\"{inner}\""),
            ],
        })
    } else {
        Ok(Launch {
            program: quote_windows_arg(&path_str),
            args: args.iter().map(|a| quote_windows_arg(a)).collect(),
        })
    }
}

/// Quote one argument using the Microsoft C runtime rules.
pub(crate) fn quote_windows_arg(arg: &str) -> String {
    let needs_quotes = arg.is_empty() || arg.contains([' ', '\t', '"']);
    if !needs_quotes {
        return arg.to_owned();
    }
    let mut out = String::from('"');
    let mut backslashes = 0usize;
    for c in arg.chars() {
        if c == '\\' {
            backslashes += 1;
        } else {
            if c == '"' {
                // Double the backslashes before a quote, then escape the quote.
                out.extend(std::iter::repeat_n('\\', backslashes + 1));
            }
            backslashes = 0;
        }
        out.push(c);
    }
    // Double trailing backslashes so they don't escape the closing quote.
    out.extend(std::iter::repeat_n('\\', backslashes));
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(quote_windows_arg("abc"), "abc");
        assert_eq!(quote_windows_arg(""), "\"\"");
        assert_eq!(
            quote_windows_arg("C:\\Program Files\\x.exe"),
            "\"C:\\Program Files\\x.exe\""
        );
        assert_eq!(quote_windows_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(
            quote_windows_arg("dir with space\\"),
            "\"dir with space\\\\\""
        );
    }

    #[cfg(windows)]
    #[test]
    fn finds_cmd_exe_on_windows() {
        let p = find_program("cmd").expect("cmd.exe should be on PATH");
        assert!(
            p.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("cmd.exe")
        );
    }

    #[test]
    fn missing_program_is_an_error_on_windows() {
        let r = launch("definitely-not-a-real-program-xyz", &[]);
        if cfg!(windows) {
            assert_eq!(r.unwrap_err().kind(), io::ErrorKind::NotFound);
        } else {
            assert!(r.is_ok());
        }
    }
}
