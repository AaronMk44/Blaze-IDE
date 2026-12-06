//! One folder level of the file tree.

use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

/// What is directly inside `dir`: folders first, then by name ignoring case.
///
/// Hides what `.gitignore` hides (also `.ignore`, `.git/info/exclude` and the global
/// gitignore, the same rules as ripgrep) and always hides `.git`. Other dotfiles are shown.
pub fn list_dir(dir: &Path) -> io::Result<Vec<Entry>> {
    // The walker skips unreadable folders silently; we want the error.
    std::fs::read_dir(dir)?;
    let walker = ignore::WalkBuilder::new(dir)
        .max_depth(Some(1))
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build();
    let mut entries: Vec<Entry> = walker
        .filter_map(Result::ok)
        .filter(|e| e.depth() == 1)
        .map(|e| {
            // Follow symlinks for the folder check (the walker doesn't).
            let is_dir = e.file_type().is_some_and(|t| t.is_dir()) || e.path().is_dir();
            Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                path: e.into_path(),
                is_dir,
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn folders_come_first_then_names_ignoring_case() {
        let t = TempDir::new("list-sort");
        for f in ["b.rs", "A.rs", "c.rs"] {
            fs::write(t.path().join(f), "").unwrap();
        }
        for d in ["zeta", "Alpha"] {
            fs::create_dir(t.path().join(d)).unwrap();
        }
        let entries = list_dir(t.path()).unwrap();
        assert_eq!(names(&entries), ["Alpha", "zeta", "A.rs", "b.rs", "c.rs"]);
        assert!(entries[0].is_dir && !entries[2].is_dir);
        assert_eq!(entries[0].path, t.path().join("Alpha"));
    }

    #[test]
    fn only_one_level_is_listed() {
        let t = TempDir::new("list-depth");
        fs::create_dir_all(t.path().join("src").join("deep")).unwrap();
        fs::write(t.path().join("src").join("main.rs"), "").unwrap();
        assert_eq!(names(&list_dir(t.path()).unwrap()), ["src"]);
        assert_eq!(
            names(&list_dir(&t.path().join("src")).unwrap()),
            ["deep", "main.rs"]
        );
    }

    #[test]
    fn gitignored_files_and_dot_git_are_hidden_but_dotfiles_are_shown() {
        let t = TempDir::new("list-ignore");
        let root = t.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("target").join("debug")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
        fs::write(root.join("app.log"), "").unwrap();
        fs::write(root.join(".env.example"), "").unwrap();
        fs::write(root.join("src").join("debug.log"), "").unwrap();
        fs::write(root.join("src").join("lib.rs"), "").unwrap();
        assert_eq!(
            names(&list_dir(root).unwrap()),
            ["src", ".env.example", ".gitignore"]
        );
        // Rules from the parent folder's .gitignore apply when listing a subfolder too.
        assert_eq!(names(&list_dir(&root.join("src")).unwrap()), ["lib.rs"]);
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let t = TempDir::new("list-missing");
        assert!(list_dir(&t.path().join("nope")).is_err());
    }
}
