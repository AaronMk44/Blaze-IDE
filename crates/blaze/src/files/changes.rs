//! Files changed on disk since Blaze started (from the watcher), for the green "M" markers
//! and the "N changed by Claude" count.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Created,
    Modified,
    Removed,
}

struct Change {
    at: SystemTime,
    /// First seen being created, so it didn't exist before.
    new: bool,
}

#[derive(Default)]
pub struct ChangeLog {
    files: HashMap<PathBuf, Change>,
}

impl ChangeLog {
    pub fn record(&mut self, path: PathBuf, kind: ChangeKind, at: SystemTime) {
        match (kind, self.files.get_mut(&path)) {
            // Came and went while we watched (a temp file): it never really changed anything.
            (ChangeKind::Removed, Some(change)) if change.new => {
                self.files.remove(&path);
            }
            (_, Some(change)) => change.at = at,
            (kind, None) => {
                let new = kind == ChangeKind::Created;
                self.files.insert(path, Change { at, new });
            }
        }
    }

    pub fn is_changed(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    /// Files whose last change was at or after `since`.
    pub fn count_since(&self, since: SystemTime) -> usize {
        self.files.values().filter(|c| c.at >= since).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn t(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn changed_files_are_marked() {
        let mut log = ChangeLog::default();
        log.record("/p/a.rs".into(), ChangeKind::Modified, t(10));
        log.record("/p/b.rs".into(), ChangeKind::Created, t(20));
        assert!(log.is_changed(Path::new("/p/a.rs")));
        assert!(log.is_changed(Path::new("/p/b.rs")));
        assert!(!log.is_changed(Path::new("/p/c.rs")));
    }

    #[test]
    fn count_uses_the_latest_change_of_each_file() {
        let mut log = ChangeLog::default();
        log.record("/p/a.rs".into(), ChangeKind::Modified, t(10));
        log.record("/p/a.rs".into(), ChangeKind::Modified, t(30));
        log.record("/p/b.rs".into(), ChangeKind::Modified, t(20));
        assert_eq!(log.count_since(t(0)), 2);
        assert_eq!(log.count_since(t(25)), 1);
        assert_eq!(log.count_since(t(31)), 0);
    }

    #[test]
    fn a_file_created_then_removed_is_forgotten() {
        // Editors and tools write a temp file, then rename it over the real one.
        let mut log = ChangeLog::default();
        log.record("/p/a.rs.tmp".into(), ChangeKind::Created, t(10));
        log.record("/p/a.rs.tmp".into(), ChangeKind::Modified, t(11));
        log.record("/p/a.rs.tmp".into(), ChangeKind::Removed, t(12));
        assert!(!log.is_changed(Path::new("/p/a.rs.tmp")));
        assert_eq!(log.count_since(t(0)), 0);
    }

    #[test]
    fn deleting_an_existing_file_counts_as_a_change() {
        let mut log = ChangeLog::default();
        log.record("/p/old.rs".into(), ChangeKind::Removed, t(10));
        assert_eq!(log.count_since(t(0)), 1);
        log.record("/p/edited.rs".into(), ChangeKind::Modified, t(10));
        log.record("/p/edited.rs".into(), ChangeKind::Removed, t(11));
        assert!(log.is_changed(Path::new("/p/edited.rs")));
    }
}
