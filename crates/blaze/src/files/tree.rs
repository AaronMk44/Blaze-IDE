//! The file tree's state: which folders are listed and open, and the rows to draw.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::listing::Entry;

pub enum DirListing {
    Loading,
    Ready(Vec<Entry>),
    Failed(String),
}

#[derive(Debug, PartialEq)]
pub enum RowKind<'a> {
    Entry {
        entry: &'a Entry,
        expanded: bool,
    },
    /// A folder that couldn't be read; shown under it.
    Error(&'a str),
}

#[derive(Debug, PartialEq)]
pub struct Row<'a> {
    /// 0 for things directly in the project folder.
    pub depth: usize,
    pub kind: RowKind<'a>,
}

pub struct FileTree {
    pub root: PathBuf,
    dirs: HashMap<PathBuf, DirListing>,
    expanded: HashSet<PathBuf>,
}

impl FileTree {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            dirs: HashMap::new(),
            expanded: HashSet::new(),
        }
    }

    /// The project folder's own listing, if asked for yet.
    pub fn root_listing(&self) -> Option<&DirListing> {
        self.dirs.get(&self.root)
    }

    /// Mark the project folder as being listed. Returns false if it already is.
    pub fn start_root(&mut self) -> bool {
        if self.dirs.contains_key(&self.root) {
            return false;
        }
        self.dirs.insert(self.root.clone(), DirListing::Loading);
        true
    }

    /// Rows to draw, top to bottom.
    pub fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        self.push_rows(&self.root, 0, &mut rows);
        rows
    }

    fn push_rows<'a>(&'a self, dir: &Path, depth: usize, rows: &mut Vec<Row<'a>>) {
        match self.dirs.get(dir) {
            Some(DirListing::Ready(entries)) => {
                for entry in entries {
                    let expanded = entry.is_dir && self.expanded.contains(&entry.path);
                    rows.push(Row {
                        depth,
                        kind: RowKind::Entry { entry, expanded },
                    });
                    if expanded {
                        self.push_rows(&entry.path, depth + 1, rows);
                    }
                }
            }
            Some(DirListing::Failed(e)) if dir != self.root => rows.push(Row {
                depth,
                kind: RowKind::Error(e),
            }),
            // Still loading (usually a few ms), or the root's state is shown by the panel.
            _ => {}
        }
    }

    #[cfg(test)]
    pub fn is_expanded(&self, dir: &Path) -> bool {
        self.expanded.contains(dir)
    }

    /// Open or close a folder. Returns the folder if it should be listed (again).
    pub fn toggle(&mut self, dir: &Path) -> Option<PathBuf> {
        if self.expanded.remove(dir) {
            return None;
        }
        self.expanded.insert(dir.to_path_buf());
        // Keep showing an old listing while the fresh one loads.
        if !matches!(self.dirs.get(dir), Some(DirListing::Ready(_))) {
            self.dirs.insert(dir.to_path_buf(), DirListing::Loading);
        }
        Some(dir.to_path_buf())
    }

    /// A listing arrived from the worker.
    pub fn listed(&mut self, dir: PathBuf, result: Result<Vec<Entry>, String>) {
        let listing = match result {
            Ok(entries) => DirListing::Ready(entries),
            Err(e) => DirListing::Failed(e),
        };
        self.dirs.insert(dir, listing);
    }

    /// Already-listed folders that hold any of `paths` (things created or removed there).
    pub fn dirs_to_refresh<'a>(&self, paths: impl IntoIterator<Item = &'a Path>) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        for parent in paths.into_iter().filter_map(Path::parent) {
            if self.dirs.contains_key(parent) && !dirs.iter().any(|d| d == parent) {
                dirs.push(parent.to_path_buf());
            }
        }
        dirs
    }

    /// True if `dir` has a listing (or one is on its way).
    pub fn is_listed(&self, dir: &Path) -> bool {
        self.dirs.contains_key(dir)
    }

    /// `dir`, if listed, and every listed folder below it.
    pub fn listed_under(&self, dir: &Path) -> Vec<PathBuf> {
        self.dirs
            .keys()
            .filter(|d| d.starts_with(dir))
            .cloned()
            .collect()
    }

    /// Whether git ignores `path`, as its folder's listing says; None if not listed there.
    pub fn listed_ignored(&self, path: &Path) -> Option<bool> {
        let Some(DirListing::Ready(entries)) = path.parent().and_then(|p| self.dirs.get(p)) else {
            return None;
        };
        entries.iter().find(|e| e.path == path).map(|e| e.ignored)
    }

    /// True if `path` is a folder the tree has seen (listed, or shown as a folder).
    pub fn knows_dir(&self, path: &Path) -> bool {
        if self.dirs.contains_key(path) {
            return true;
        }
        let Some(DirListing::Ready(entries)) = path.parent().and_then(|p| self.dirs.get(p)) else {
            return false;
        };
        entries.iter().any(|e| e.is_dir && e.path == path)
    }

    /// A folder was removed: forget it and everything under it.
    pub fn forget(&mut self, dir: &Path) {
        if dir == self.root {
            return;
        }
        self.dirs.retain(|d, _| !d.starts_with(dir));
        self.expanded.retain(|d| !d.starts_with(dir));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, is_dir: bool) -> Entry {
        let path = PathBuf::from(path);
        Entry {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            path,
            is_dir,
            ignored: false,
        }
    }

    /// /p with src/ (main.rs) and Cargo.toml; src listed and open.
    fn sample() -> FileTree {
        let mut t = FileTree::new(PathBuf::from("/p"));
        assert!(t.start_root());
        t.listed(
            "/p".into(),
            Ok(vec![entry("/p/src", true), entry("/p/Cargo.toml", false)]),
        );
        assert_eq!(t.toggle(Path::new("/p/src")), Some(PathBuf::from("/p/src")));
        t.listed("/p/src".into(), Ok(vec![entry("/p/src/main.rs", false)]));
        t
    }

    fn shown(t: &FileTree) -> Vec<(usize, String)> {
        t.rows()
            .into_iter()
            .map(|r| match r.kind {
                RowKind::Entry { entry, .. } => (r.depth, entry.name.clone()),
                RowKind::Error(e) => (r.depth, format!("error: {e}")),
            })
            .collect()
    }

    #[test]
    fn open_folders_show_their_contents_indented() {
        let t = sample();
        assert_eq!(
            shown(&t),
            [
                (0, "src".to_owned()),
                (1, "main.rs".to_owned()),
                (0, "Cargo.toml".to_owned())
            ]
        );
        assert!(matches!(
            t.rows()[0].kind,
            RowKind::Entry { expanded: true, .. }
        ));
    }

    #[test]
    fn closing_a_folder_hides_its_contents_and_reopening_relists_it() {
        let mut t = sample();
        assert_eq!(t.toggle(Path::new("/p/src")), None);
        assert_eq!(shown(&t).len(), 2);
        // Reopening shows the old listing straight away and asks for a fresh one.
        assert_eq!(t.toggle(Path::new("/p/src")), Some(PathBuf::from("/p/src")));
        assert_eq!(shown(&t).len(), 3);
    }

    #[test]
    fn the_root_is_only_started_once() {
        let mut t = FileTree::new(PathBuf::from("/p"));
        assert!(t.start_root());
        assert!(!t.start_root());
        assert!(matches!(t.root_listing(), Some(DirListing::Loading)));
    }

    #[test]
    fn unreadable_folders_show_an_error_row() {
        let mut t = sample();
        t.listed("/p/src".into(), Err("Access is denied".into()));
        assert_eq!(shown(&t)[1], (1, "error: Access is denied".to_owned()));
    }

    #[test]
    fn refresh_only_listed_parents_once() {
        let t = sample();
        let paths = [
            Path::new("/p/src/new.rs"),
            Path::new("/p/src/other.rs"),
            Path::new("/p/README.md"),
            Path::new("/p/docs/guide.md"), // docs/ was never listed
        ];
        let mut dirs = t.dirs_to_refresh(paths);
        dirs.sort();
        assert_eq!(dirs, [PathBuf::from("/p"), PathBuf::from("/p/src")]);
    }

    #[test]
    fn knows_folders_it_has_seen() {
        let t = sample();
        assert!(t.knows_dir(Path::new("/p/src")));
        assert!(!t.knows_dir(Path::new("/p/Cargo.toml")));
        assert!(!t.knows_dir(Path::new("/p/src/main.rs")));
        assert!(!t.knows_dir(Path::new("/p/other")));
    }

    #[test]
    fn forgetting_a_folder_forgets_what_is_under_it() {
        let mut t = sample();
        t.forget(Path::new("/p/src"));
        assert!(!t.is_expanded(Path::new("/p/src")));
        assert!(t.dirs_to_refresh([Path::new("/p/src/x.rs")]).is_empty());
    }

    #[test]
    fn listed_under_finds_the_folder_and_those_below() {
        let mut t = FileTree::new("/p".into());
        t.start_root();
        t.listed(
            "/p".into(),
            Ok(vec![entry("/p/src", true), entry("/p/docs", true)]),
        );
        t.toggle(Path::new("/p/src"));
        t.listed("/p/src".into(), Ok(vec![]));
        assert!(t.is_listed(Path::new("/p/src")));
        assert!(!t.is_listed(Path::new("/p/docs")));
        let mut under = t.listed_under(Path::new("/p"));
        under.sort();
        assert_eq!(under, [PathBuf::from("/p"), PathBuf::from("/p/src")]);
        assert_eq!(
            t.listed_under(Path::new("/p/src")),
            [PathBuf::from("/p/src")]
        );
        assert!(t.listed_under(Path::new("/p/docs")).is_empty());
    }
}
