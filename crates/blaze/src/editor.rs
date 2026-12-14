//! "Open in <editor>": which editor Blaze starts for a file, and with what arguments.
//!
//! Never the system's default app for the file: for `.exe`, `.bat` or `.ps1` files that
//! would run them.

use std::path::{Path, PathBuf};
use std::process::Command;

/// An editor Blaze can open files in.
#[derive(Clone, Debug, PartialEq)]
pub struct Editor {
    /// Shown in the menu: "Open in VS Code".
    pub name: String,
    program: PathBuf,
    /// `{file}` and `{line}` are filled in (see [`Editor::args_for`]).
    args: Vec<String>,
}

/// Editors looked for on PATH, in this order: program, name, arguments.
const KNOWN: [(&str, &str, &[&str]); 4] = [
    ("code", "VS Code", &["-g", "{file}:{line}"]),
    ("cursor", "Cursor", &["-g", "{file}:{line}"]),
    ("zed", "Zed", &["{file}:{line}"]),
    ("subl", "Sublime Text", &["{file}:{line}"]),
];

impl Editor {
    fn new(name: &str, program: PathBuf, args: &[&str]) -> Self {
        Self {
            name: name.to_owned(),
            program,
            args: args.iter().map(|a| a.to_string()).collect(),
        }
    }

    /// The arguments for opening `file`, at `line` if given. Without a line, `:{line}` is
    /// dropped, and so is any argument still holding `{line}`. If no argument holds
    /// `{file}`, the file goes last.
    pub fn args_for(&self, file: &Path, line: Option<u32>) -> Vec<String> {
        let file = file.to_string_lossy();
        let mut has_file = false;
        let mut args = Vec::new();
        for arg in &self.args {
            let arg = match line {
                Some(line) => arg.replace("{line}", &line.to_string()),
                None => {
                    let arg = arg.replace(":{line}", "");
                    if arg.contains("{line}") {
                        continue;
                    }
                    arg
                }
            };
            has_file |= arg.contains("{file}");
            args.push(arg.replace("{file}", &file));
        }
        if !has_file {
            args.push(file.into_owned());
        }
        args
    }

    /// Start the editor on `file` (at `line`). It outlives Blaze; failures are logged.
    pub fn open(&self, file: &Path, line: Option<u32>) {
        let mut command = Command::new(&self.program);
        command.args(self.args_for(file, line));
        crate::external::detach_quietly(&mut command);
        if let Err(e) = command.spawn() {
            log::warn!("couldn't start {}: {e}", self.name);
        }
    }
}

/// The editor to use: `custom` (from the config: program first, then arguments) if set,
/// else the first known editor `lookup` finds on PATH, else the system's plain text editor
/// (none on Linux).
pub fn find_editor(
    custom: Option<&[String]>,
    lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<Editor> {
    if let Some([program, args @ ..]) = custom {
        let name = Path::new(program).file_stem().map_or_else(
            || program.clone(),
            |stem| stem.to_string_lossy().into_owned(),
        );
        // A bare name like `code` is `code.cmd` on Windows, which starting "code" won't find.
        let program = lookup(program).unwrap_or_else(|| PathBuf::from(program));
        return Some(Editor {
            name,
            program,
            args: args.to_vec(),
        });
    }
    KNOWN
        .iter()
        .find_map(|(program, name, args)| Some(Editor::new(name, lookup(program)?, args)))
        .or_else(|| plain_text_editor(lookup))
}

#[cfg(windows)]
fn plain_text_editor(lookup: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Editor> {
    let program = lookup("notepad").unwrap_or_else(|| PathBuf::from("notepad.exe"));
    Some(Editor::new("Notepad", program, &["{file}"]))
}

#[cfg(target_os = "macos")]
fn plain_text_editor(_lookup: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Editor> {
    Some(Editor::new(
        "TextEdit",
        PathBuf::from("open"),
        &["-t", "{file}"],
    ))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn plain_text_editor(_lookup: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Editor> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake PATH holding only `names`.
    fn path_with(names: &'static [&'static str]) -> impl Fn(&str) -> Option<PathBuf> {
        move |name| {
            names
                .contains(&name)
                .then(|| PathBuf::from(format!("/bin/{name}")))
        }
    }

    fn custom(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|p| p.to_string()).collect()
    }

    fn file() -> &'static Path {
        Path::new("/p/a.rs")
    }

    #[test]
    fn a_custom_editor_fills_file_and_line() {
        let parts = custom(&["/opt/np/notepad++", "-n{line}", "{file}"]);
        let e = find_editor(Some(&parts), &path_with(&["code"])).unwrap();
        assert_eq!(e.name, "notepad++");
        assert_eq!(e.args_for(file(), Some(12)), ["-n12", "/p/a.rs"]);
    }

    #[test]
    fn a_custom_program_name_is_found_on_path() {
        // On Windows `code` is `code.cmd`, which starting "code" as is wouldn't find.
        let parts = custom(&["code", "-g", "{file}:{line}"]);
        let e = find_editor(Some(&parts), &path_with(&["code"])).unwrap();
        assert_eq!(e.program, PathBuf::from("/bin/code"));
        assert_eq!(e.name, "code");
        let parts = custom(&["/opt/np/notepad++"]);
        let e = find_editor(Some(&parts), &path_with(&[])).unwrap();
        assert_eq!(e.program, PathBuf::from("/opt/np/notepad++"));
    }

    #[test]
    fn no_file_placeholder_puts_the_file_last() {
        let parts = custom(&["ed", "--wait"]);
        let e = find_editor(Some(&parts), &path_with(&[])).unwrap();
        assert_eq!(e.args_for(file(), Some(3)), ["--wait", "/p/a.rs"]);
    }

    #[test]
    fn no_line_drops_the_line_parts() {
        let code = find_editor(None, &path_with(&["code"])).unwrap();
        assert_eq!(code.args_for(file(), None), ["-g", "/p/a.rs"]);
        let parts = custom(&["/opt/np/notepad++", "-n{line}", "{file}"]);
        let np = find_editor(Some(&parts), &path_with(&[])).unwrap();
        assert_eq!(np.args_for(file(), None), ["/p/a.rs"]);
    }

    #[test]
    fn file_with_spaces_is_one_argument() {
        let code = find_editor(None, &path_with(&["code"])).unwrap();
        assert_eq!(code.name, "VS Code");
        assert_eq!(
            code.args_for(Path::new("/p/my docs/a.rs"), Some(3)),
            ["-g", "/p/my docs/a.rs:3"]
        );
    }

    #[test]
    fn the_first_known_editor_on_path_wins() {
        let e = find_editor(None, &path_with(&["subl", "cursor"])).unwrap();
        assert_eq!(e.name, "Cursor");
        let e = find_editor(None, &path_with(&["subl", "zed"])).unwrap();
        assert_eq!(e.name, "Zed");
        assert_eq!(e.args_for(file(), Some(9)), ["/p/a.rs:9"]);
    }

    #[test]
    fn an_empty_custom_list_is_ignored() {
        let e = find_editor(Some(&[]), &path_with(&["code"])).unwrap();
        assert_eq!(e.name, "VS Code");
    }

    #[cfg(windows)]
    #[test]
    fn without_a_known_editor_windows_uses_notepad() {
        let e = find_editor(None, &path_with(&[])).unwrap();
        assert_eq!(e.name, "Notepad");
        assert_eq!(e.args_for(file(), Some(4)), ["/p/a.rs"]);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn without_an_editor_linux_has_none() {
        assert!(find_editor(None, &path_with(&[])).is_none());
    }
}
