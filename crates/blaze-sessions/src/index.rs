//! Finding sessions under `~/.claude/projects`, with a cache so repeat listings are cheap.
//!
//! Claude Code stores each session as `<projects>/<encoded folder>/<session id>.jsonl`.
//! The encoded name can be shared by two folders ("a b" and "a-b"), and old Windows
//! sessions use a lowercase drive letter ("c--Users-…"), so a session belongs to a
//! project when its first recorded `cwd` is that project folder, not when its parent
//! folder name matches.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::paths::{encode_project_path, normalize, same_path};
use crate::session::{SessionMeta, read_session};

/// A folder that has Claude Code history (for the Add Project dialog).
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryFolder {
    /// The project folder, as recorded in its newest session.
    pub path: PathBuf,
    pub session_count: usize,
    /// Newest session's file modification time.
    pub last_activity: SystemTime,
    /// False if the folder no longer exists on disk.
    pub exists: bool,
}

/// What we last read from one file, and the file's size and time when we read it.
struct Cached {
    size: u64,
    modified: SystemTime,
    meta: Option<SessionMeta>,
}

/// Lists sessions and remembers what it has read. A file is read again only when its
/// size or modification time changes.
pub struct SessionIndex {
    root: PathBuf,
    cache: HashMap<PathBuf, Cached>,
}

impl SessionIndex {
    /// `projects_dir` is usually [`default_projects_dir`].
    pub fn new(projects_dir: impl Into<PathBuf>) -> Self {
        Self {
            root: projects_dir.into(),
            cache: HashMap::new(),
        }
    }

    pub fn projects_dir(&self) -> &Path {
        &self.root
    }

    /// Sessions started in `project`, newest first.
    pub fn list_sessions(&mut self, project: &Path) -> Vec<SessionMeta> {
        let wanted = encode_project_path(Path::new(&normalize(project)));
        let (named, others): (Vec<PathBuf>, Vec<PathBuf>) =
            project_dirs(&self.root).into_iter().partition(|d| {
                d.file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&wanted))
            });

        let mut found = self.sessions_in(&named, project);
        if found.is_empty() {
            // No folder with the expected name (e.g. Claude Code shortened a long name):
            // check the cwd of every session instead.
            found = self.sessions_in(&others, project);
        }
        found.sort_by(|a, b| {
            b.last_activity
                .cmp(&a.last_activity)
                .then_with(|| a.id.cmp(&b.id))
        });
        found
    }

    /// Every project folder with at least one session, newest activity first.
    pub fn list_projects_with_history(&mut self) -> Vec<HistoryFolder> {
        let mut groups: HashMap<String, HistoryFolder> = HashMap::new();
        let mut seen = HashSet::new();
        for dir in project_dirs(&self.root) {
            for file in session_files(&dir) {
                let session = self.read(&file);
                seen.insert(file);
                let Some(s) = session else { continue };
                let group = groups
                    .entry(normalize(&s.cwd))
                    .or_insert_with(|| HistoryFolder {
                        path: s.cwd.clone(),
                        session_count: 0,
                        last_activity: s.last_activity,
                        exists: false,
                    });
                group.session_count += 1;
                if s.last_activity > group.last_activity {
                    group.last_activity = s.last_activity;
                    group.path = s.cwd;
                }
            }
        }
        // This walked every file, so anything else in the cache was deleted.
        self.cache.retain(|file, _| seen.contains(file));

        let mut folders: Vec<HistoryFolder> = groups
            .into_values()
            .map(|mut f| {
                f.exists = f.path.is_dir();
                f
            })
            .collect();
        folders.sort_by(|a, b| {
            b.last_activity
                .cmp(&a.last_activity)
                .then_with(|| a.path.cmp(&b.path))
        });
        folders
    }

    fn sessions_in(&mut self, dirs: &[PathBuf], project: &Path) -> Vec<SessionMeta> {
        dirs.iter()
            .flat_map(|d| session_files(d))
            .filter_map(|f| self.read(&f))
            .filter(|s| same_path(&s.cwd, project))
            .collect()
    }

    /// The session in `file`, from the cache when the file hasn't changed.
    fn read(&mut self, file: &Path) -> Option<SessionMeta> {
        let md = fs::metadata(file).ok()?;
        let (size, modified) = (md.len(), md.modified().ok()?);
        if let Some(c) = self.cache.get(file)
            && c.size == size
            && c.modified == modified
        {
            return c.meta.clone();
        }
        // A read error isn't cached, so the file is tried again next time.
        let meta = read_session(file).ok()?;
        self.cache.insert(
            file.to_path_buf(),
            Cached {
                size,
                modified,
                meta: meta.clone(),
            },
        );
        meta
    }
}

/// The per-project folders directly under the projects folder.
fn project_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect()
}

/// Top-level `*.jsonl` files in a project folder. Subagent logs (`agent-*.jsonl`, and
/// anything in `<id>/subagents/`) are not sessions.
fn session_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .filter(|p| {
            !p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("agent-"))
        })
        .collect()
}

/// `$CLAUDE_CONFIG_DIR/projects`, else `~/.claude/projects`.
pub fn default_projects_dir() -> Option<PathBuf> {
    projects_dir_from(std::env::var_os("CLAUDE_CONFIG_DIR"), dirs::home_dir())
}

fn projects_dir_from(config_dir: Option<OsString>, home: Option<PathBuf>) -> Option<PathBuf> {
    match config_dir.filter(|d| !d.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir).join("projects")),
        None => home.map(|h| h.join(".claude").join("projects")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_dir_uses_claude_config_dir_when_set() {
        assert_eq!(
            projects_dir_from(Some("/cfg".into()), Some("/home/me".into())),
            Some(PathBuf::from("/cfg").join("projects"))
        );
    }

    #[test]
    fn projects_dir_defaults_to_home_dot_claude() {
        let want = Some(PathBuf::from("/home/me").join(".claude").join("projects"));
        assert_eq!(projects_dir_from(None, Some("/home/me".into())), want);
        assert_eq!(
            projects_dir_from(Some("".into()), Some("/home/me".into())),
            want
        );
        assert_eq!(projects_dir_from(None, None), None);
    }
}
