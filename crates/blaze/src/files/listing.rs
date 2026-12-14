//! One folder level of the file tree.

use std::io;
use std::path::{Path, PathBuf};

use super::ignore_rules::IgnoreRules;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    /// git ignores it (`.gitignore`, `.git/info/exclude`, the global gitignore); drawn greyed.
    pub ignored: bool,
}

/// What is directly inside `dir`: folders first, then by name ignoring case.
///
/// Everything is listed except `.git`. Entries git ignores are marked, using the project's
/// `rules` (the same ones the watcher uses, so the tree and "changed by Claude" agree).
pub fn list_dir(dir: &Path, rules: &mut IgnoreRules) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let path = item.path();
        // Follow symlinks for the folder check.
        let is_dir = item.file_type().is_ok_and(|t| t.is_dir()) || path.is_dir();
        let ignored = rules.is_ignored(&path, is_dir);
        entries.push(Entry {
            name,
            path,
            is_dir,
            ignored,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

/// `root/src/main.rs` → `src/main.rs` (always `/`, as saved in the config).
pub fn to_relative(root: &Path, path: &Path) -> Option<String> {
    let parts: Vec<_> = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect();
    Some(parts.join("/"))
}

/// `src/main.rs` under `root`, with the platform's separators (so it matches tree paths).
pub fn from_relative(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .filter(|part| !part.is_empty())
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

/// Every file under a project, for quick-open.
#[derive(Debug, Default, PartialEq)]
pub struct AllFiles {
    /// Relative paths with `/` separators, sorted.
    pub files: Vec<String>,
    /// Stopped at the cap; there are more.
    pub truncated: bool,
}

impl AllFiles {
    /// The list's own spelling of `relative` (`/` separators), if it is one of the files.
    /// Windows paths ignore letter case, so there `SRC/Chart.rs` finds `src/chart.rs`.
    pub fn find(&self, relative: &str) -> Option<String> {
        // The list is sorted by lowercase first, so every spelling of a path sits together.
        let key = relative.to_lowercase();
        let from = self.files.partition_point(|f| f.to_lowercase() < key);
        let mut same = self.files[from..]
            .iter()
            .take_while(|f| f.to_lowercase() == key);
        let found = if cfg!(windows) {
            let first = same.clone().next();
            same.find(|f| *f == relative).or(first)
        } else {
            same.find(|f| *f == relative)
        };
        found.cloned()
    }
}

/// Every file under `root`, up to `cap` files, for quick-open. Hides what `.gitignore` hides
/// (also `.ignore`, `.git/info/exclude` and the global gitignore, the same rules as ripgrep)
/// and always hides `.git`. Other dotfiles are listed.
pub fn list_all(root: &Path, cap: usize) -> AllFiles {
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build();
    let mut all = AllFiles::default();
    for entry in walker.filter_map(Result::ok) {
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if all.files.len() == cap {
            all.truncated = true;
            break;
        }
        if let Some(relative) = to_relative(root, entry.path()) {
            all.files.push(relative);
        }
    }
    all.files.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    fn ignored(entries: &[Entry]) -> Vec<&str> {
        entries
            .iter()
            .filter(|e| e.ignored)
            .map(|e| e.name.as_str())
            .collect()
    }

    /// List `dir` of the project at `root`.
    fn list(root: &Path, dir: &Path) -> io::Result<Vec<Entry>> {
        list_dir(dir, &mut IgnoreRules::new(root))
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
        let entries = list(t.path(), t.path()).unwrap();
        assert_eq!(names(&entries), ["Alpha", "zeta", "A.rs", "b.rs", "c.rs"]);
        assert!(entries[0].is_dir && !entries[2].is_dir);
        assert_eq!(entries[0].path, t.path().join("Alpha"));
    }

    #[test]
    fn only_one_level_is_listed() {
        let t = TempDir::new("list-depth");
        fs::create_dir_all(t.path().join("src").join("deep")).unwrap();
        fs::write(t.path().join("src").join("main.rs"), "").unwrap();
        assert_eq!(names(&list(t.path(), t.path()).unwrap()), ["src"]);
        assert_eq!(
            names(&list(t.path(), &t.path().join("src")).unwrap()),
            ["deep", "main.rs"]
        );
    }

    #[test]
    fn ignored_entries_are_listed_and_marked_but_dot_git_is_hidden() {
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
        let mut rules = IgnoreRules::new(root);
        let top = list_dir(root, &mut rules).unwrap();
        assert_eq!(
            names(&top),
            ["src", "target", ".env.example", ".gitignore", "app.log"]
        );
        assert_eq!(ignored(&top), ["target", "app.log"]);
        // Rules from the parent folder's .gitignore apply when listing a subfolder too.
        let src = list_dir(&root.join("src"), &mut rules).unwrap();
        assert_eq!(names(&src), ["debug.log", "lib.rs"]);
        assert_eq!(ignored(&src), ["debug.log"]);
    }

    #[test]
    fn everything_inside_an_ignored_folder_is_marked() {
        let t = TempDir::new("list-ignore-inside");
        let root = t.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("target").join("debug")).unwrap();
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        let inside = list(root, &root.join("target")).unwrap();
        assert_eq!(names(&inside), ["debug"]);
        assert_eq!(ignored(&inside), ["debug"]);
    }

    #[test]
    fn nothing_is_marked_outside_a_git_repo() {
        let t = TempDir::new("list-ignore-no-repo");
        let root = t.path();
        fs::write(root.join(".gitignore"), "*.log\n").unwrap();
        fs::write(root.join("a.log"), "").unwrap();
        let entries = list(root, root).unwrap();
        assert_eq!(names(&entries), [".gitignore", "a.log"]);
        assert!(ignored(&entries).is_empty());
    }

    #[test]
    fn all_files_are_listed_relative_with_forward_slashes() {
        let t = TempDir::new("list-all");
        let root = t.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("src").join("ui")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        fs::write(root.join(".git").join("HEAD"), "").unwrap();
        fs::write(root.join("target").join("out.bin"), "").unwrap();
        fs::write(root.join("README.md"), "").unwrap();
        fs::write(root.join("src").join("main.rs"), "").unwrap();
        fs::write(root.join("src").join("ui").join("view.rs"), "").unwrap();
        let all = list_all(root, 100);
        assert_eq!(
            all.files,
            [".gitignore", "README.md", "src/main.rs", "src/ui/view.rs"]
        );
        assert!(!all.truncated);
    }

    #[test]
    fn listing_all_files_stops_at_the_cap() {
        let t = TempDir::new("list-all-cap");
        for i in 0..5 {
            fs::write(t.path().join(format!("f{i}.txt")), "").unwrap();
        }
        let all = list_all(t.path(), 3);
        assert_eq!(all.files.len(), 3);
        assert!(all.truncated);
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let t = TempDir::new("list-missing");
        assert!(list(t.path(), &t.path().join("nope")).is_err());
    }

    fn all(files: &[&str]) -> AllFiles {
        AllFiles {
            files: files.iter().map(|f| f.to_string()).collect(),
            truncated: false,
        }
    }

    #[test]
    fn find_uses_the_list() {
        let list = all(&["a.rs", "README.md", "src/chart.rs", "src/z.rs"]);
        assert_eq!(list.find("src/chart.rs").as_deref(), Some("src/chart.rs"));
        assert_eq!(list.find("README.md").as_deref(), Some("README.md"));
        assert_eq!(list.find("src/x.rs"), None);
        assert_eq!(list.find("src"), None);
        assert_eq!(all(&[]).find("a.rs"), None);
    }

    #[cfg(windows)]
    #[test]
    fn find_ignores_case_on_windows() {
        let list = all(&["README.md", "src/chart.rs"]);
        assert_eq!(list.find("SRC/Chart.rs").as_deref(), Some("src/chart.rs"));
        assert_eq!(list.find("readme.md").as_deref(), Some("README.md"));
    }
}
