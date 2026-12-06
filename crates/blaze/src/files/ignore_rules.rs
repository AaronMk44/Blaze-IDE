//! Decides whether a changed path is one the file tree hides (`.git`, `.gitignore`d), so
//! builds writing to `target/` or `node_modules/` don't count as "changed by Claude".
//!
//! Follows git: `.gitignore` files at every level, deeper files win, `!pattern` re-includes,
//! and nothing inside an ignored folder can be re-included. Rules only apply inside a git
//! repo (like the tree's listing). `.gitignore` files are read once and cached; call
//! [`IgnoreRules::forget`] when one changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

pub struct IgnoreRules {
    root: PathBuf,
    /// The git repo's top folder (the project folder or one above it); None if not in a repo.
    /// Worked out on first use.
    repo: Option<Option<PathBuf>>,
    /// Each folder's own `.gitignore` (empty if it has none).
    dirs: HashMap<PathBuf, Gitignore>,
    exclude: Option<Gitignore>,
    global: Option<Gitignore>,
}

impl IgnoreRules {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            repo: None,
            dirs: HashMap::new(),
            exclude: None,
            global: None,
        }
    }

    /// True if `path` (under the project folder) should not be reported.
    pub fn is_ignored(&mut self, path: &Path, is_dir: bool) -> bool {
        let Ok(rel) = path.strip_prefix(&self.root) else {
            return true;
        };
        if rel.components().any(|c| c.as_os_str() == ".git") {
            return true;
        }
        let Some(top) = self.repo().map(Path::to_path_buf) else {
            return false;
        };
        let Ok(from_top) = path.strip_prefix(&top) else {
            return false;
        };
        // Check each folder on the way down: if one is ignored, so is everything in it.
        let parts: Vec<_> = from_top.components().collect();
        let mut prefix = top.clone();
        for (i, part) in parts.iter().enumerate() {
            prefix.push(part);
            let last = i + 1 == parts.len();
            if self.matched(&top, &prefix, !last || is_dir) {
                return true;
            }
        }
        false
    }

    /// The `.gitignore` in `dir` changed: read it again next time.
    pub fn forget(&mut self, dir: &Path) {
        self.dirs.remove(dir);
    }

    fn repo(&mut self) -> Option<&Path> {
        if self.repo.is_none() {
            let top = self
                .root
                .ancestors()
                .find(|d| d.join(".git").exists())
                .map(Path::to_path_buf);
            self.repo = Some(top);
        }
        self.repo.as_ref().and_then(|r| r.as_deref())
    }

    /// Whether `path` itself is ignored: the closest `.gitignore` with an opinion wins,
    /// then `.git/info/exclude`, then the global gitignore.
    fn matched(&mut self, top: &Path, path: &Path, is_dir: bool) -> bool {
        let mut dir = path.parent();
        while let Some(d) = dir.filter(|d| d.starts_with(top)) {
            match self.dir_rules(d).matched(path, is_dir) {
                Match::Ignore(_) => return true,
                Match::Whitelist(_) => return false,
                Match::None => dir = d.parent(),
            }
        }
        let exclude = self.exclude.get_or_insert_with(|| {
            let mut b = GitignoreBuilder::new(top);
            b.add(top.join(".git").join("info").join("exclude"));
            b.build().unwrap_or_else(|_| Gitignore::empty())
        });
        match exclude.matched(path, is_dir) {
            Match::Ignore(_) => return true,
            Match::Whitelist(_) => return false,
            Match::None => {}
        }
        let global = self.global.get_or_insert_with(|| Gitignore::global().0);
        global.matched(path, is_dir).is_ignore()
    }

    fn dir_rules(&mut self, dir: &Path) -> &Gitignore {
        self.dirs.entry(dir.to_path_buf()).or_insert_with(|| {
            let file = dir.join(".gitignore");
            if file.is_file() {
                Gitignore::new(&file).0
            } else {
                Gitignore::empty()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    /// A git repo with a root .gitignore and a nested one in web/.
    fn repo(name: &str) -> TempDir {
        let t = TempDir::new(name);
        let root = t.path();
        fs::create_dir_all(root.join(".git").join("info")).unwrap();
        fs::create_dir_all(root.join("web")).unwrap();
        fs::write(
            root.join(".gitignore"),
            "target/\n*.tmpbuild\n!keep.tmpbuild\n",
        )
        .unwrap();
        fs::write(root.join("web").join(".gitignore"), "dist/\n").unwrap();
        t
    }

    #[test]
    fn dot_git_is_always_ignored() {
        let t = repo("ign-git");
        let mut r = IgnoreRules::new(t.path());
        assert!(r.is_ignored(&t.path().join(".git").join("index"), false));
        assert!(r.is_ignored(&t.path().join(".git"), true));
    }

    #[test]
    fn root_rules_cover_files_and_everything_in_ignored_folders() {
        let t = repo("ign-root");
        let root = t.path();
        let mut r = IgnoreRules::new(root);
        assert!(r.is_ignored(&root.join("target").join("debug").join("app.exe"), false));
        assert!(r.is_ignored(&root.join("a.tmpbuild"), false));
        assert!(r.is_ignored(&root.join("src").join("b.tmpbuild"), false));
        assert!(!r.is_ignored(&root.join("src").join("main.rs"), false));
        assert!(!r.is_ignored(&root.join("keep.tmpbuild"), false));
    }

    #[test]
    fn nested_gitignore_applies_only_below_its_folder() {
        let t = repo("ign-nested");
        let root = t.path();
        let mut r = IgnoreRules::new(root);
        assert!(r.is_ignored(&root.join("web").join("dist").join("app.js"), false));
        assert!(!r.is_ignored(&root.join("dist").join("app.js"), false));
    }

    #[test]
    fn nothing_inside_an_ignored_folder_is_re_included() {
        let t = repo("ign-parent");
        let root = t.path();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(root.join("target").join(".gitignore"), "!*\n").unwrap();
        let mut r = IgnoreRules::new(root);
        assert!(r.is_ignored(&root.join("target").join("x.rs"), false));
    }

    #[test]
    fn info_exclude_is_used() {
        let t = repo("ign-exclude");
        let root = t.path();
        fs::write(
            root.join(".git").join("info").join("exclude"),
            "secret.txt\n",
        )
        .unwrap();
        let mut r = IgnoreRules::new(root);
        assert!(r.is_ignored(&root.join("secret.txt"), false));
    }

    #[test]
    fn gitignore_is_not_used_outside_a_git_repo() {
        let t = TempDir::new("ign-nogit");
        fs::write(t.path().join(".gitignore"), "*.tmpbuild\n").unwrap();
        let mut r = IgnoreRules::new(t.path());
        assert!(!r.is_ignored(&t.path().join("a.tmpbuild"), false));
    }

    #[test]
    fn paths_outside_the_project_are_ignored() {
        let t = repo("ign-outside");
        let mut r = IgnoreRules::new(&t.path().join("web"));
        assert!(r.is_ignored(&t.path().join("README.md"), false));
    }

    #[test]
    fn edited_gitignore_is_read_again_after_forget() {
        let t = repo("ign-forget");
        let root = t.path();
        let mut r = IgnoreRules::new(root);
        let file = root.join("notes.md");
        assert!(!r.is_ignored(&file, false));
        fs::write(root.join(".gitignore"), "notes.md\n").unwrap();
        r.forget(root);
        assert!(r.is_ignored(&file, false));
    }

    #[test]
    fn a_project_inside_a_bigger_repo_uses_the_parent_rules() {
        let t = repo("ign-mono");
        let web = t.path().join("web");
        let mut r = IgnoreRules::new(&web);
        assert!(r.is_ignored(&web.join("x.tmpbuild"), false));
        assert!(r.is_ignored(&web.join("dist").join("a.js"), false));
        assert!(!r.is_ignored(&web.join("index.html"), false));
    }
}
