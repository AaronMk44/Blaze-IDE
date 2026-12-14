//! Facts about a project folder: git branch, CLAUDE.md, display names.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Turn what was typed in the Folder field into a path: trims spaces and surrounding
/// quotes ("Copy as path" in Explorer adds them), expands `~`, makes it absolute.
pub fn expand_input(input: &str, home: Option<&Path>, cwd: &Path) -> Option<PathBuf> {
    let s = input.trim();
    let s = ['"', '\'']
        .iter()
        .find_map(|q| s.strip_prefix(*q).and_then(|x| x.strip_suffix(*q)))
        .unwrap_or(s)
        .trim();
    if s.is_empty() {
        return None;
    }
    let home_rest = if s == "~" {
        Some("")
    } else {
        s.strip_prefix("~/").or_else(|| {
            if cfg!(windows) {
                s.strip_prefix("~\\")
            } else {
                None
            }
        })
    };
    let path = match home_rest {
        Some("") => home?.to_path_buf(),
        Some(rest) => home?.join(rest),
        None => PathBuf::from(s),
    };
    // `join` keeps `path` as is when it is absolute.
    Some(cwd.join(path))
}

/// `fs::canonicalize` without Windows' `\\?\` prefix (for plain drive paths).
pub fn canonical(path: &Path) -> io::Result<PathBuf> {
    let c = fs::canonicalize(path)?;
    #[cfg(windows)]
    {
        let s = c.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return Ok(PathBuf::from(rest));
        }
    }
    Ok(c)
}

/// Current git branch of the repo containing `dir` (looks in parent folders too).
/// A detached HEAD gives the short commit hash. `None` if it isn't in a git repo.
pub fn git_branch(dir: &Path) -> Option<String> {
    let mut current = Some(dir);
    while let Some(d) = current {
        let dot_git = d.join(".git");
        if dot_git.is_dir() {
            return head_branch(&dot_git);
        }
        if dot_git.is_file() {
            // Worktrees and submodules: ".git" is a file saying where the git dir is.
            let text = fs::read_to_string(&dot_git).ok()?;
            let target = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
            return head_branch(&d.join(target));
        }
        current = d.parent();
    }
    None
}

fn head_branch(git_dir: &Path) -> Option<String> {
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(reference) = head.strip_prefix("ref:") {
        let reference = reference.trim();
        return Some(
            reference
                .strip_prefix("refs/heads/")
                .unwrap_or(reference)
                .to_owned(),
        );
    }
    let is_hash = head.len() >= 7 && head.chars().all(|c| c.is_ascii_hexdigit());
    is_hash.then(|| head[..7].to_owned())
}

/// `CLAUDE.md` or `.claude/CLAUDE.md` exists.
pub fn has_claude_md(dir: &Path) -> bool {
    dir.join("CLAUDE.md").is_file() || dir.join(".claude").join("CLAUDE.md").is_file()
}

/// Path for display, with the home folder shown as `~`.
pub fn display_path(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home
        && let Some(rest) = strip_prefix_loose(path, home)
    {
        return if rest.as_os_str().is_empty() {
            "~".to_owned()
        } else {
            format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
        };
    }
    path.display().to_string()
}

/// Like `Path::strip_prefix`, but ignoring case on Windows.
fn strip_prefix_loose<'a>(path: &'a Path, base: &Path) -> Option<&'a Path> {
    let same = |a: Component, b: Component| {
        if cfg!(windows) {
            a.as_os_str().to_string_lossy().to_lowercase()
                == b.as_os_str().to_string_lossy().to_lowercase()
        } else {
            a == b
        }
    };
    let mut rest = path.components();
    for b in base.components() {
        if !same(rest.next()?, b) {
            return None;
        }
    }
    Some(rest.as_path())
}

/// Display name guessed from what was typed in the Folder field (no disk access).
pub fn name_from_input(input: &str) -> String {
    let s = input.trim().trim_matches(['"', '\'']);
    // Split on both separators so a Windows path pasted on another OS still works.
    s.split(['/', '\\'])
        .rfind(|part| !part.is_empty())
        .unwrap_or("")
        .to_owned()
}

/// Last part of the path ("my-app"), or the whole path for a drive root.
pub fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// `file` spelled the way the tree spells paths: under `root` as `root` is written.
pub fn in_tree_form(root: &Path, file: &Path) -> PathBuf {
    let (Ok(canon_root), Ok(canon_file)) = (fs::canonicalize(root), fs::canonicalize(file)) else {
        return file.to_path_buf();
    };
    canon_file
        .strip_prefix(&canon_root)
        .map_or_else(|_| file.to_path_buf(), |rel| root.join(rel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    fn repo(dir: &Path, head: &str) {
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".git").join("HEAD"), head).unwrap();
    }

    #[test]
    fn branch_from_head() {
        let t = TempDir::new("git-branch");
        repo(t.path(), "ref: refs/heads/feature/login\n");
        assert_eq!(git_branch(t.path()).as_deref(), Some("feature/login"));
    }

    #[test]
    fn detached_head_gives_short_hash() {
        let t = TempDir::new("git-detached");
        repo(t.path(), "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678\n");
        assert_eq!(git_branch(t.path()).as_deref(), Some("a1b2c3d"));
    }

    #[test]
    fn subfolder_uses_the_repo_above() {
        let t = TempDir::new("git-sub");
        repo(t.path(), "ref: refs/heads/main\n");
        let sub = t.path().join("crates").join("x");
        fs::create_dir_all(&sub).unwrap();
        assert_eq!(git_branch(&sub).as_deref(), Some("main"));
    }

    #[test]
    fn worktree_git_file_points_to_head() {
        let t = TempDir::new("git-worktree");
        let real = t
            .path()
            .join("main-repo")
            .join(".git")
            .join("worktrees")
            .join("wt");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("HEAD"), "ref: refs/heads/wt-branch\n").unwrap();
        let wt = t.path().join("wt");
        fs::create_dir_all(&wt).unwrap();
        fs::write(wt.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
        assert_eq!(git_branch(&wt).as_deref(), Some("wt-branch"));
    }

    #[test]
    fn relative_gitdir_is_relative_to_the_folder() {
        let t = TempDir::new("git-relative");
        let real = t.path().join("store").join("wt");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("HEAD"), "ref: refs/heads/rel\n").unwrap();
        let wt = t.path().join("wt");
        fs::create_dir_all(&wt).unwrap();
        fs::write(wt.join(".git"), "gitdir: ../store/wt\n").unwrap();
        assert_eq!(git_branch(&wt).as_deref(), Some("rel"));
    }

    #[test]
    fn no_repo_no_branch() {
        let t = TempDir::new("git-none");
        // The temp dir itself might sit inside a repo on some machines; use a folder we
        // know has a .git *file* that points nowhere, which must stop the search.
        fs::write(t.path().join(".git"), "gitdir: does-not-exist\n").unwrap();
        assert_eq!(git_branch(t.path()), None);
    }

    #[test]
    fn claude_md_in_root_or_dot_claude() {
        let t = TempDir::new("claude-md");
        assert!(!has_claude_md(t.path()));
        fs::create_dir_all(t.path().join(".claude")).unwrap();
        fs::write(t.path().join(".claude").join("CLAUDE.md"), "x").unwrap();
        assert!(has_claude_md(t.path()));
        let t2 = TempDir::new("claude-md-root");
        fs::write(t2.path().join("CLAUDE.md"), "x").unwrap();
        assert!(has_claude_md(t2.path()));
    }

    #[test]
    fn input_expands_home_and_strips_quotes() {
        let home = Path::new("/home/me");
        let cwd = Path::new("/work");
        assert_eq!(expand_input("~", Some(home), cwd), Some(home.to_path_buf()));
        assert_eq!(
            expand_input("~/code/x", Some(home), cwd),
            Some(home.join("code/x"))
        );
        assert_eq!(
            expand_input("  \"/srv/app\"  ", Some(home), cwd),
            Some(PathBuf::from("/srv/app"))
        );
        assert_eq!(expand_input("rel", Some(home), cwd), Some(cwd.join("rel")));
        assert_eq!(expand_input("   ", Some(home), cwd), None);
        assert_eq!(expand_input("~", None, cwd), None);
    }

    #[cfg(windows)]
    #[test]
    fn input_expands_home_with_backslash() {
        let home = Path::new(r"C:\Users\me");
        assert_eq!(
            expand_input(r"~\code", Some(home), Path::new(r"C:\")),
            Some(home.join("code"))
        );
    }

    #[test]
    fn canonical_has_no_verbatim_prefix() {
        let t = TempDir::new("canon");
        let c = canonical(t.path()).unwrap();
        assert!(!c.to_string_lossy().starts_with(r"\\?\"), "{}", c.display());
        // Compare with std's result, not t.path(): canonicalizing also expands short
        // 8.3 names like "LONGNA~1" in the temp path.
        let std_canon = fs::canonicalize(t.path()).unwrap();
        assert!(blaze_sessions::paths::same_path(&c, &std_canon));
    }

    #[test]
    fn a_file_is_spelled_the_way_the_tree_spells_it() {
        let t = TempDir::new("tree-form");
        let root = t.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src").join("main.rs"), "").unwrap();
        // The Git tab finds files from git's top folder, in std's canonical spelling
        // (`\\?\` and long names on Windows); the tree spells them under the project folder
        // as it is stored.
        let from_git = fs::canonicalize(root.join("src").join("main.rs")).unwrap();
        assert_eq!(
            in_tree_form(root, &from_git),
            root.join("src").join("main.rs")
        );
        let outside = fs::canonicalize(std::env::temp_dir()).unwrap();
        assert_eq!(in_tree_form(root, &outside), outside);
    }

    #[test]
    fn display_path_uses_tilde_for_home() {
        let home = Path::new("/home/me");
        assert_eq!(
            display_path(&home.join("code").join("x"), Some(home)),
            format!("~{0}code{0}x", std::path::MAIN_SEPARATOR)
        );
        assert_eq!(display_path(home, Some(home)), "~");
        assert_eq!(
            display_path(Path::new("/srv/app"), Some(home)),
            Path::new("/srv/app").display().to_string()
        );
        assert_eq!(
            display_path(Path::new("/home/meow"), Some(home)),
            Path::new("/home/meow").display().to_string()
        );
    }

    #[cfg(windows)]
    #[test]
    fn display_path_ignores_case_on_windows() {
        let home = Path::new(r"C:\Users\Me");
        assert_eq!(
            display_path(Path::new(r"c:\users\me\code"), Some(home)),
            r"~\code"
        );
    }

    #[test]
    fn name_from_typed_folder() {
        assert_eq!(name_from_input(r"C:\code\my-app\"), "my-app");
        assert_eq!(name_from_input("~/code/x"), "x");
        assert_eq!(name_from_input(r#"  "C:\a b\checkout""#), "checkout");
        assert_eq!(name_from_input("   "), "");
    }

    #[test]
    fn folder_names() {
        assert_eq!(folder_name(Path::new("/code/my-app")), "my-app");
        assert_eq!(folder_name(Path::new("/")), "/");
    }
}
