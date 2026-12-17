//! One project's files panel: its tree, open tabs, file contents and what changed on disk.
//! The app feeds it worker events and sends the commands it asks for.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use egui_dock::{DockState, NodeIndex};

use super::changes::{ChangeKind, ChangeLog};
use super::edit_text::{CantEdit, ForEdit, SaveError, indent_for};
use super::editing::{After, Ask, DiskOutcome, Editing};
use super::find::{FindBar, Found};
use super::highlight::Span;
use super::line_pick::LinePick;
use super::listing::{AllFiles, from_relative, to_relative};
use super::load::Content;
use super::search::SearchPanel;
use super::tree::FileTree;
use crate::config::OpenTabs;
use crate::git::state::GitPanel;
use crate::preview::PreviewKind;
use crate::preview::state::PreviewState;
use crate::workers::files::Change;

/// What a code tab shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    File(PathBuf),
    /// The project's Git tab.
    Git,
    /// The diff of the file last clicked in the Git tab.
    Diff,
    /// Find in files (not saved across restarts).
    Search,
}

/// Of the Diff tab's first split, the part the tabs above it keep.
const DIFF_SPLIT: f32 = 0.4;

/// Whether a file tab is being edited in Blaze.
#[derive(Default)]
pub enum Edit {
    #[default]
    Off,
    /// ✎ Edit was pressed and the file is being read; the cursor goes to this line
    /// (1-based) once it's in.
    Opening(Option<u32>),
    On(Box<Editing>),
}

/// A file shown in a tab.
#[derive(Default)]
pub struct OpenFile {
    /// Grows each time the file is read again; older results are dropped.
    pub version: u64,
    /// None until the first read finishes.
    pub content: Option<Arc<Content>>,
    /// Colors. After a reload the old ones stay until the new ones arrive (no flicker).
    pub spans: Option<Arc<Vec<Vec<Span>>>>,
    /// Pictures and info for a file shown as a preview.
    pub preview: PreviewState,
    /// Line to scroll to once the text is shown (a terminal link with `:line`).
    pub goto_line: Option<u32>,
    /// Line marked for a moment after a jump, and since when.
    pub mark: Option<(u32, Instant)>,
    /// Lines picked by clicking line numbers.
    pub pick: LinePick,
    /// The find bar (Ctrl+F) over the file's text, and what it found.
    pub find: FindBar,
    pub found: Found,
    /// Editing in Blaze.
    pub edit: Edit,
    /// Why the last ✎ Edit failed (worded when drawn, with the editor's name). Cleared by
    /// the next one.
    pub edit_error: Option<CantEdit>,
}

impl OpenFile {
    pub fn editing(&mut self) -> Option<&mut Editing> {
        match &mut self.edit {
            Edit::On(ed) => Some(ed),
            _ => None,
        }
    }

    /// Being edited, with changes not saved yet.
    pub fn is_dirty(&self) -> bool {
        matches!(&self.edit, Edit::On(ed) if ed.is_dirty())
    }

    /// Stop editing and go back to the preview (Markdown, CSV, SVG).
    fn stop_editing(&mut self) {
        self.edit = Edit::Off;
        self.preview.view.show_source = false;
    }

    /// May this tab close now? Not with unsaved changes: the editor asks "Save changes?"
    /// first.
    pub fn may_close(&mut self) -> bool {
        match self.editing() {
            Some(ed) if ed.is_dirty() => {
                ed.ask = Some(Ask::SaveChanges(After::Close));
                ed.focus = true;
                false
            }
            _ => true,
        }
    }

    /// Ctrl+F: open the find bar, switching a Markdown, CSV or SVG tab to its text first.
    /// False for a file without text to search (a picture, a PDF, a binary file).
    pub fn open_find(&mut self) -> bool {
        let has_text = match self.content.as_deref() {
            Some(Content::Text(_)) => true,
            Some(
                Content::Markdown { .. }
                | Content::Table { .. }
                | Content::Preview {
                    kind: PreviewKind::Svg,
                    source: Some(_),
                    ..
                },
            ) => {
                self.preview.view.show_source = true;
                true
            }
            _ => false,
        };
        if has_text {
            self.find.open_now();
        }
        has_text
    }
}

/// The project folder as text for spotting full paths in a terminal: no `\\?\` prefix,
/// which Blaze's stored folders have on Windows but programs don't print.
pub fn root_text(root: &Path) -> String {
    blaze_sessions::paths::normalize(root)
}

/// What the app should ask the files worker to do after a change on disk.
#[derive(Debug, Default, PartialEq)]
pub struct Refresh {
    pub list: Vec<PathBuf>,
    /// (file, version) to read again.
    pub load: Vec<(PathBuf, u64)>,
    /// Files being edited to read again for the editor (to see what changed on disk).
    pub edit: Vec<PathBuf>,
}

pub struct ProjectFiles {
    pub tree: FileTree,
    pub dock: DockState<Tab>,
    pub open: HashMap<PathBuf, OpenFile>,
    pub changes: ChangeLog,
    /// The Git tab's state (kept even while the tab is closed: the FILES header shows the
    /// branch).
    pub git: GitPanel,
    /// The Search tab's state (kept while the tab is closed, for its last query).
    pub search: SearchPanel,
    /// Every file in the project, for quick-open.
    pub index: Option<Arc<AllFiles>>,
    /// No file came or went since the index was asked for.
    index_fresh: bool,
    index_loading: bool,
}

impl ProjectFiles {
    pub fn new(root: PathBuf) -> Self {
        Self {
            git: GitPanel::new(root.clone()),
            search: SearchPanel::default(),
            tree: FileTree::new(root),
            dock: DockState::new(Vec::new()),
            open: HashMap::new(),
            changes: ChangeLog::default(),
            index: None,
            index_fresh: false,
            index_loading: false,
        }
    }

    /// Show `path` in a tab, opening one if needed. Returns the version to load, if any.
    pub fn open_file(&mut self, path: PathBuf) -> Option<u64> {
        let tab = Tab::File(path.clone());
        let is_new = self.dock.find_tab(&tab).is_none();
        if is_new {
            self.dock.push_to_focused_leaf(tab.clone());
            self.open.insert(
                path.clone(),
                OpenFile {
                    version: 1,
                    content: None,
                    spans: None,
                    preview: PreviewState::default(),
                    goto_line: None,
                    mark: None,
                    pick: LinePick::default(),
                    ..Default::default()
                },
            );
        }
        self.bring_to_front(&tab);
        is_new.then_some(1)
    }

    /// Makes `tab` the one shown in its part, and focuses that part.
    fn bring_to_front(&mut self, tab: &Tab) {
        if let Some(at) = self.dock.find_tab(tab) {
            let _ = self.dock.set_active_tab(at);
            self.dock.set_focused_node_and_surface(at.node_path());
        }
    }

    /// Open the Git tab in the focused part, or bring it to the front.
    pub fn show_git(&mut self) {
        if !self.has_git_tab() {
            self.dock.push_to_focused_leaf(Tab::Git);
        }
        self.bring_to_front(&Tab::Git);
    }

    pub fn has_git_tab(&self) -> bool {
        self.dock.find_tab(&Tab::Git).is_some()
    }

    /// Open the Search tab in the focused part, or bring it to the front.
    pub fn show_search(&mut self) {
        if !self.has_search_tab() {
            self.dock.push_to_focused_leaf(Tab::Search);
        }
        self.bring_to_front(&Tab::Search);
    }

    pub fn has_search_tab(&self) -> bool {
        self.dock.find_tab(&Tab::Search).is_some()
    }

    /// Show the Diff tab. The first time, the tab area splits: what was there stays on top
    /// and the Diff tab opens below. After that it is brought to the front where it is,
    /// without moving the focus, so new file tabs keep opening on top.
    pub fn show_diff(&mut self) {
        if let Some(at) = self.dock.find_tab(&Tab::Diff) {
            let _ = self.dock.set_active_tab(at);
            return;
        }
        if self.dock.iter_all_tabs().next().is_none() {
            self.dock.push_to_focused_leaf(Tab::Diff);
            return;
        }
        let [top, _] = self.dock.main_surface_mut().split_below(
            NodeIndex::root(),
            DIFF_SPLIT,
            vec![Tab::Diff],
        );
        let focus = self
            .dock
            .find_tab(&Tab::Git)
            .map(|at| at.node_path())
            .unwrap_or(egui_dock::NodePath {
                surface: egui_dock::SurfaceIndex::main(),
                node: top,
            });
        self.dock.set_focused_node_and_surface(focus);
    }

    /// Like [`Self::open_file`], then scroll to `line` once the text is shown.
    pub fn open_file_at(&mut self, path: PathBuf, line: Option<u32>) -> Option<u64> {
        let load = self.open_file(path.clone());
        if let Some(file) = self.open.get_mut(&path) {
            match file.editing() {
                Some(ed) => {
                    if line.is_some() {
                        ed.goto = line;
                    }
                    ed.focus = true;
                }
                None => file.goto_line = line,
            }
        }
        load
    }

    /// ✎ Edit: start editing `path`'s tab, at `line` if given. True when the file must be read
    /// for editing (send a `ReadForEdit`). An editor that is already on goes to the line and
    /// takes the keyboard.
    pub fn start_edit(&mut self, path: &Path, line: Option<u32>) -> bool {
        let Some(file) = self.open.get_mut(path) else {
            return false;
        };
        file.edit_error = None;
        match &mut file.edit {
            Edit::Off => {
                file.edit = Edit::Opening(line);
                true
            }
            Edit::Opening(at) => {
                if line.is_some() {
                    *at = line;
                }
                false
            }
            Edit::On(ed) => {
                if line.is_some() {
                    ed.goto = line;
                }
                ed.focus = true;
                false
            }
        }
    }

    /// Edit from a menu or the palette: at `asked` if given, else (a file not being edited
    /// yet) at `shown`, the line its text view showed. An editor already open keeps its place.
    pub fn start_edit_at(&mut self, path: &Path, asked: Option<u32>, shown: Option<u32>) -> bool {
        let editing = (self.open.get(path)).is_some_and(|f| !matches!(f.edit, Edit::Off));
        let line = asked.or(shown.filter(|_| !editing));
        self.start_edit(path, line)
    }

    /// A read for editing finished: start editing, or say why it can't. For a file already
    /// being edited, it is a fresh look at the disk after a change.
    pub fn edit_read(
        &mut self,
        path: &Path,
        result: Result<ForEdit, CantEdit>,
    ) -> Option<DiskOutcome> {
        let file = self.open.get_mut(path)?;
        match &mut file.edit {
            Edit::Off => None,
            Edit::Opening(line) => {
                let line = *line;
                match result {
                    Ok(read) => {
                        // A Markdown, CSV or SVG tab shows its text while it's edited.
                        file.preview.view.show_source = true;
                        let mut ed = Editing::new(read, line);
                        ed.indent = indent_for(path, &ed.text);
                        file.edit = Edit::On(Box::new(ed));
                    }
                    Err(e) => {
                        file.edit = Edit::Off;
                        file.edit_error = Some(e);
                    }
                }
                None
            }
            Edit::On(ed) => {
                let error = result.as_ref().err().cloned();
                let outcome = ed.disk_read(result);
                if outcome == DiskOutcome::Unreadable {
                    file.stop_editing();
                    file.edit_error = error;
                }
                Some(outcome)
            }
        }
    }

    /// Done: stop editing. With unsaved changes it asks first (false).
    pub fn done_editing(&mut self, path: &Path) -> bool {
        let Some(file) = self.open.get_mut(path) else {
            return true;
        };
        if let Some(ed) = file.editing()
            && ed.is_dirty()
        {
            ed.ask = Some(Ask::SaveChanges(After::Done));
            ed.focus = true;
            return false;
        }
        file.stop_editing();
        true
    }

    /// "Don't save": drop the unsaved changes and stop editing. Returns what the question
    /// was for: `After::Close` means close the tab too.
    pub fn discard_edits(&mut self, path: &Path) -> After {
        let Some(file) = self.open.get_mut(path) else {
            return After::Stay;
        };
        let after = match file.editing().and_then(|ed| ed.ask) {
            Some(Ask::SaveChanges(after)) => after,
            _ => After::Stay,
        };
        file.stop_editing();
        after
    }

    /// May `tab` close now? A file with unsaved changes is brought to the front and asks
    /// "Save changes?" instead.
    pub fn request_close(&mut self, tab: &Tab) -> bool {
        let Tab::File(path) = tab else {
            return true;
        };
        if self.open.get_mut(path).is_none_or(OpenFile::may_close) {
            return true;
        }
        self.bring_to_front(tab);
        false
    }

    /// Close `path`'s tab without asking.
    pub fn close_file(&mut self, path: &Path) {
        if let Some(at) = self.dock.find_tab(&Tab::File(path.to_path_buf())) {
            self.dock.remove_tab(at);
        }
        self.forget_closed();
    }

    /// A save finished. Returns what to read again (the viewer's copy, which the save
    /// changed). The tab may close or stop editing if the save was asked for that, and a
    /// save that needs an answer brings its tab to the front.
    pub fn saved(&mut self, path: &Path, result: Result<Vec<u8>, SaveError>) -> Refresh {
        let mut refresh = Refresh::default();
        let Some(file) = self.open.get_mut(path) else {
            return refresh;
        };
        let Some(ed) = file.editing() else {
            return refresh;
        };
        let worked = result.is_ok();
        let after = ed.saved(result);
        let asks = ed.ask.is_some();
        if worked {
            file.version += 1;
            refresh.load.push((path.to_path_buf(), file.version));
        }
        let tab = Tab::File(path.to_path_buf());
        match after {
            Some(After::Done) => {
                self.done_editing(path);
            }
            Some(After::Close) => {
                if self.request_close(&tab) {
                    self.close_file(path);
                    refresh.load.clear();
                }
            }
            Some(After::Stay) | None => {}
        }
        if asks {
            self.bring_to_front(&tab);
        }
        refresh
    }

    /// Files with unsaved changes, sorted.
    pub fn unsaved(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = self
            .open
            .iter()
            .filter(|(_, f)| f.is_dirty())
            .map(|(p, _)| p.clone())
            .collect();
        paths.sort();
        paths
    }

    /// An editor here is asking a question (it holds the keyboard).
    pub fn asking(&self) -> bool {
        self.open
            .values()
            .any(|f| matches!(&f.edit, Edit::On(ed) if ed.ask.is_some()))
    }

    /// The file in the focused tab.
    pub fn active_file(&mut self) -> Option<PathBuf> {
        match self.dock.find_active_focused() {
            Some((_, Tab::File(path))) => Some(path.clone()),
            _ => None,
        }
    }

    /// Should the app ask for the file list? True once until the answer arrives, then
    /// again only after files are added or removed.
    pub fn wants_index(&mut self) -> bool {
        if self.index_fresh || self.index_loading {
            return false;
        }
        self.index_loading = true;
        self.index_fresh = true; // until a file comes or goes
        true
    }

    /// The watcher stopped watching this project, so changes from now on go unseen.
    pub fn unwatched(&mut self) {
        self.index_fresh = false;
    }

    /// Watched again after a gap (or for the first time): git and the files being edited
    /// may have changed while nobody looked. Returns those files, to read again.
    pub fn watched(&mut self, now: Instant) -> Refresh {
        self.git.mark_git_stale(now);
        let mut edit: Vec<PathBuf> = (self.open.iter())
            .filter(|(_, f)| matches!(f.edit, Edit::On(_)))
            .map(|(p, _)| p.clone())
            .collect();
        edit.sort();
        Refresh {
            edit,
            ..Default::default()
        }
    }

    pub fn indexed(&mut self, all: Arc<AllFiles>) {
        self.index = Some(all);
        self.index_loading = false;
    }

    /// The open tabs, to save in the config.
    pub fn saved_tabs(&mut self) -> OpenTabs {
        let root = &self.tree.root;
        let files = self
            .dock
            .iter_all_tabs()
            .filter_map(|(_, tab)| match tab {
                Tab::File(path) => to_relative(root, path),
                _ => None,
            })
            .collect();
        let active = self
            .active_file()
            .and_then(|path| to_relative(&self.tree.root, &path));
        let git = self.has_git_tab();
        OpenTabs { files, active, git }
    }

    /// Open the saved tabs again. Returns the files to read.
    pub fn restore_tabs(&mut self, saved: &OpenTabs) -> Vec<(PathBuf, u64)> {
        let root = self.tree.root.clone();
        let mut loads = Vec::new();
        for relative in &saved.files {
            let path = from_relative(&root, relative);
            if let Some(version) = self.open_file(path.clone()) {
                loads.push((path, version));
            }
        }
        if saved.git {
            self.show_git();
        }
        if let Some(active) = &saved.active {
            self.open_file(from_relative(&root, active));
        }
        loads
    }

    /// Close the tab in front (a file with unsaved changes asks first). False if there are
    /// no tabs.
    pub fn close_active_tab(&mut self) -> bool {
        let Some(tab) = self.dock.find_active_focused().map(|(_, tab)| tab.clone()) else {
            return false;
        };
        if self.request_close(&tab)
            && let Some(at) = self.dock.find_tab(&tab)
        {
            self.dock.remove_tab(at);
            self.forget_closed();
        }
        true
    }

    /// Drop the contents of tabs that were closed.
    pub fn forget_closed(&mut self) {
        let dock = &self.dock;
        self.open.retain(|path, _| {
            dock.iter_all_tabs()
                .any(|(_, tab)| matches!(tab, Tab::File(p) if p == path))
        });
    }

    /// Free the pictures of previews that have been out of sight for a while.
    pub fn drop_hidden_previews(&mut self, now: Instant) {
        for file in self.open.values_mut() {
            file.preview.drop_if_hidden(now);
        }
    }

    fn current(&mut self, path: &Path, version: u64) -> Option<&mut OpenFile> {
        self.open.get_mut(path).filter(|f| f.version == version)
    }

    pub fn loaded(&mut self, path: &Path, version: u64, content: Arc<Content>) {
        if let Some(file) = self.current(path, version) {
            file.content = Some(content);
        }
    }

    pub fn highlighted(&mut self, path: &Path, version: u64, spans: Arc<Vec<Vec<Span>>>) {
        if let Some(file) = self.current(path, version) {
            file.spans = Some(spans);
        }
    }

    /// Things changed on disk: note them, and say what to list or read again.
    pub fn changed(&mut self, changes: Vec<Change>, now: SystemTime) -> Refresh {
        let mut refresh = Refresh::default();
        for change in changes {
            // Different ignore rules: what's greyed below it may change.
            if change.path.file_name().is_some_and(|n| n == ".gitignore")
                && let Some(dir) = change.path.parent()
            {
                for dir in self.tree.listed_under(dir) {
                    if !refresh.list.contains(&dir) {
                        refresh.list.push(dir);
                    }
                }
            }
            let known_dir = change.is_dir || self.tree.knows_dir(&change.path);
            if change.kind != ChangeKind::Modified {
                self.index_fresh = false;
                for dir in self.tree.dirs_to_refresh([change.path.as_path()]) {
                    if !refresh.list.contains(&dir) {
                        refresh.list.push(dir);
                    }
                }
            }
            if known_dir {
                if change.kind == ChangeKind::Removed {
                    self.tree.forget(&change.path);
                }
                continue;
            }
            if let Some(file) = self.open.get_mut(&change.path) {
                file.version += 1;
                let entry = (change.path.clone(), file.version);
                refresh.load.retain(|(p, _)| *p != entry.0);
                refresh.load.push(entry);
                if matches!(file.edit, Edit::On(_)) && !refresh.edit.contains(&change.path) {
                    refresh.edit.push(change.path.clone());
                }
            }
            self.changes.record(change.path, change.kind, now);
        }
        refresh
    }

    /// Files git ignores changed in `dirs` (each folder once): list again the folders the
    /// tree has listed, and read again the open files in them. Not marked or counted as
    /// changed, and the quick-open list (which leaves ignored files out) stays as it is.
    pub fn ignored_changed(&mut self, dirs: Vec<PathBuf>) -> Refresh {
        let mut refresh = Refresh::default();
        for dir in &dirs {
            if self.tree.is_listed(dir) && !refresh.list.contains(dir) {
                refresh.list.push(dir.clone());
            }
        }
        for (path, file) in &mut self.open {
            // Files git tracks there get their own change event: don't read them again.
            let tracked = self.tree.listed_ignored(path) == Some(false);
            if !tracked && path.parent().is_some_and(|p| dirs.iter().any(|d| d == p)) {
                file.version += 1;
                refresh.load.push((path.clone(), file.version));
                if matches!(file.edit, Edit::On(_)) {
                    refresh.edit.push(path.clone());
                }
            }
        }
        refresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::edit_text::{CantEdit, ForEdit, SaveError};
    use crate::files::editing::{After, Ask};
    use crate::files::listing::Entry;
    use crate::files::load::TextFile;

    fn text(s: &str) -> Arc<Content> {
        Arc::new(Content::Text(TextFile {
            text: s.into(),
            lines: std::iter::once(0..s.len()).collect(),
            longest: s.len(),
            highlight: true,
            cant_edit: None,
        }))
    }

    fn change(path: &str, kind: ChangeKind, is_dir: bool) -> Change {
        Change {
            path: path.into(),
            kind,
            is_dir,
        }
    }

    fn tabs(p: &ProjectFiles) -> Vec<PathBuf> {
        p.dock
            .iter_all_tabs()
            .filter_map(|(_, t)| match t {
                Tab::File(path) => Some(path.clone()),
                _ => None,
            })
            .collect()
    }

    fn entry(path: &str, is_dir: bool) -> Entry {
        Entry {
            name: Path::new(path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into(),
            path: path.into(),
            is_dir,
            ignored: false,
        }
    }

    /// Project /p: root listed with src/ (open, listed) and a.rs open in a tab.
    fn sample() -> ProjectFiles {
        let mut p = ProjectFiles::new("/p".into());
        p.tree.start_root();
        p.tree.listed(
            "/p".into(),
            Ok(vec![entry("/p/src", true), entry("/p/a.rs", false)]),
        );
        p.tree.toggle(Path::new("/p/src"));
        p.tree.listed("/p/src".into(), Ok(vec![]));
        assert_eq!(p.open_file("/p/a.rs".into()), Some(1));
        p
    }

    #[test]
    fn an_ignored_change_relists_only_open_folders() {
        let mut p = sample();
        let refresh = p.ignored_changed(vec!["/p/src".into(), "/p/dist".into()]);
        assert_eq!(refresh.list, [PathBuf::from("/p/src")]);
        assert!(refresh.load.is_empty(), "{:?}", refresh.load);
    }

    #[test]
    fn an_ignored_change_reloads_open_tabs_in_that_folder() {
        let mut p = sample();
        assert_eq!(p.open_file("/p/.env".into()), Some(1));
        let refresh = p.ignored_changed(vec!["/p".into()]);
        assert_eq!(refresh.list, [PathBuf::from("/p")]);
        assert!(
            refresh.load.contains(&("/p/.env".into(), 2)),
            "{:?}",
            refresh.load
        );
    }

    #[test]
    fn an_ignored_change_doesnt_reload_open_files_git_tracks() {
        // A database or log written at the root on every request mustn't reload a.rs.
        let mut p = sample();
        let mut env = entry("/p/.env", false);
        env.ignored = true;
        p.tree.listed(
            "/p".into(),
            Ok(vec![entry("/p/src", true), entry("/p/a.rs", false), env]),
        );
        assert_eq!(p.open_file("/p/.env".into()), Some(1));
        let refresh = p.ignored_changed(vec!["/p".into()]);
        assert_eq!(refresh.load, [(PathBuf::from("/p/.env"), 2)]);
    }

    #[test]
    fn an_ignored_change_is_not_counted() {
        let mut p = sample();
        p.open_file("/p/.env".into());
        assert!(p.wants_index());
        p.indexed(Arc::new(AllFiles::default()));
        p.ignored_changed(vec!["/p".into()]);
        assert_eq!(p.changes.count_since(SystemTime::UNIX_EPOCH), 0);
        assert!(!p.changes.is_changed(Path::new("/p/.env")));
        assert!(
            !p.wants_index(),
            "ignored files aren't in the quick-open list"
        );
    }

    #[test]
    fn editing_a_gitignore_relists_the_folders_below_it() {
        let mut p = sample();
        p.tree
            .listed("/p/src".into(), Ok(vec![entry("/p/src/ui", true)]));
        p.tree.toggle(Path::new("/p/src/ui"));
        p.tree.listed("/p/src/ui".into(), Ok(vec![]));
        let mut relisted = |path: &str| {
            let mut list = p
                .changed(
                    vec![change(path, ChangeKind::Modified, false)],
                    SystemTime::now(),
                )
                .list;
            list.sort();
            list
        };
        let all: Vec<PathBuf> = ["/p", "/p/src", "/p/src/ui"].map(PathBuf::from).into();
        assert_eq!(relisted("/p/.gitignore"), all);
        assert_eq!(relisted("/p/src/.gitignore"), all[1..]);
    }

    #[test]
    fn the_quick_open_list_is_fetched_again_only_after_files_come_or_go() {
        let mut p = sample();
        assert!(p.wants_index());
        assert!(!p.wants_index(), "already asked");
        p.indexed(Arc::new(AllFiles::default()));
        assert!(p.index.is_some());
        assert!(!p.wants_index());
        p.changed(
            vec![change("/p/a.rs", ChangeKind::Modified, false)],
            SystemTime::now(),
        );
        assert!(!p.wants_index(), "edits don't change the list");
        p.changed(
            vec![change("/p/b.rs", ChangeKind::Created, false)],
            SystemTime::now(),
        );
        assert!(p.wants_index());
    }

    #[test]
    fn a_project_that_stopped_being_watched_is_listed_again() {
        // While nobody watched, files may have come or gone (a `git checkout`, say).
        let mut p = sample();
        assert!(p.wants_index());
        p.indexed(Arc::new(AllFiles::default()));
        p.unwatched();
        assert!(p.wants_index());
    }

    #[test]
    fn a_file_added_while_listing_makes_the_list_stale() {
        let mut p = sample();
        assert!(p.wants_index());
        p.changed(
            vec![change("/p/b.rs", ChangeKind::Created, false)],
            SystemTime::now(),
        );
        p.indexed(Arc::new(AllFiles::default()));
        assert!(p.wants_index());
    }

    #[test]
    fn open_tabs_are_saved_relative_to_the_project() {
        let mut p = sample();
        p.open_file(Path::new("/p").join("src").join("lib.rs"));
        p.open_file("/p/a.rs".into());
        assert_eq!(
            p.saved_tabs(),
            OpenTabs {
                files: vec!["a.rs".into(), "src/lib.rs".into()],
                active: Some("a.rs".into()),
                git: false,
            }
        );
        assert_eq!(
            ProjectFiles::new("/q".into()).saved_tabs(),
            OpenTabs::default()
        );
    }

    #[test]
    fn saved_tabs_come_back_with_the_same_one_in_front() {
        let saved = OpenTabs {
            files: vec!["a.rs".into(), "src/lib.rs".into()],
            active: Some("a.rs".into()),
            git: false,
        };
        let mut p = ProjectFiles::new("/p".into());
        let lib = Path::new("/p").join("src").join("lib.rs");
        let loads = p.restore_tabs(&saved);
        assert_eq!(loads, [(PathBuf::from("/p/a.rs"), 1), (lib.clone(), 1)]);
        assert_eq!(tabs(&p), [PathBuf::from("/p/a.rs"), lib]);
        assert_eq!(p.active_file(), Some(PathBuf::from("/p/a.rs")));
        assert_eq!(p.saved_tabs(), saved);
    }

    #[test]
    fn closing_the_active_tab_forgets_its_file() {
        let mut p = sample();
        p.open_file("/p/b.rs".into());
        assert!(p.close_active_tab());
        assert_eq!(tabs(&p), [PathBuf::from("/p/a.rs")]);
        assert!(!p.open.contains_key(Path::new("/p/b.rs")));
        assert!(p.close_active_tab());
        assert!(!p.close_active_tab(), "no tabs left");
    }

    #[test]
    fn opening_a_file_adds_a_tab_once_and_focuses_it() {
        let mut p = sample();
        assert_eq!(p.open_file("/p/b.rs".into()), Some(1));
        assert_eq!(p.active_file(), Some(PathBuf::from("/p/b.rs")));
        // Already open: just focus it, nothing to load.
        assert_eq!(p.open_file("/p/a.rs".into()), None);
        assert_eq!(p.active_file(), Some(PathBuf::from("/p/a.rs")));
        assert_eq!(tabs(&p).len(), 2);
    }

    #[test]
    fn only_the_current_version_is_kept() {
        let mut p = sample();
        let a = Path::new("/p/a.rs");
        p.loaded(a, 1, text("one"));
        assert!(p.open[a].content.is_some());
        p.highlighted(a, 0, Arc::new(vec![]));
        assert!(p.open[a].spans.is_none(), "stale colors are dropped");
        p.highlighted(a, 1, Arc::new(vec![vec![]]));
        assert!(p.open[a].spans.is_some());
        // Results for files with no tab are ignored.
        p.loaded(Path::new("/p/closed.rs"), 1, text("x"));
        assert!(!p.open.contains_key(Path::new("/p/closed.rs")));
    }

    #[test]
    fn closed_tabs_lose_their_contents() {
        let mut p = sample();
        let path = tabs(&p).remove(0);
        let at = p.dock.find_tab(&Tab::File(path.clone())).unwrap();
        p.dock.remove_tab(at);
        p.forget_closed();
        assert!(p.open.is_empty());
    }

    #[test]
    fn changes_mark_files_relist_folders_and_reload_open_files() {
        let mut p = sample();
        let now = SystemTime::now();
        let refresh = p.changed(
            vec![
                change("/p/a.rs", ChangeKind::Modified, false),
                change("/p/src/new.rs", ChangeKind::Created, false),
                change("/p/docs", ChangeKind::Created, true),
            ],
            now,
        );
        assert_eq!(
            refresh,
            Refresh {
                list: vec![PathBuf::from("/p/src"), PathBuf::from("/p")],
                load: vec![(PathBuf::from("/p/a.rs"), 2)],
                edit: Vec::new(),
            }
        );
        assert!(p.changes.is_changed(Path::new("/p/a.rs")));
        assert!(p.changes.is_changed(Path::new("/p/src/new.rs")));
        assert!(
            !p.changes.is_changed(Path::new("/p/docs")),
            "folders aren't files"
        );
        assert_eq!(p.changes.count_since(now), 2);
        // The reload's result is the one kept now.
        p.loaded(Path::new("/p/a.rs"), 1, text("old"));
        assert!(p.open[Path::new("/p/a.rs")].content.is_none());
    }

    #[test]
    fn a_removed_folder_is_forgotten_not_counted() {
        let mut p = sample();
        let refresh = p.changed(
            vec![change("/p/src", ChangeKind::Removed, false)],
            SystemTime::now(),
        );
        assert_eq!(refresh.list, [PathBuf::from("/p")]);
        assert!(!p.tree.is_expanded(Path::new("/p/src")));
        assert_eq!(p.changes.count_since(SystemTime::UNIX_EPOCH), 0);
    }

    #[test]
    fn opening_at_a_line_asks_the_view_to_jump() {
        let mut p = ProjectFiles::new("/p".into());
        let path = PathBuf::from("/p/src/chart.rs");
        assert_eq!(p.open_file_at(path.clone(), Some(42)), Some(1));
        assert_eq!(p.open[&path].goto_line, Some(42));
        // Already open: nothing to load, but jump again.
        assert_eq!(p.open_file_at(path.clone(), Some(7)), None);
        assert_eq!(p.open[&path].goto_line, Some(7));
        assert_eq!(tabs(&p), [path]);
    }

    #[test]
    fn terminal_paths_open_the_same_tab_as_the_tree() {
        let root = PathBuf::from("/p");
        let mut p = ProjectFiles::new(root.clone());
        let from_tree = root.join("src").join("chart.rs");
        let from_terminal = from_relative(&root, "src/chart.rs");
        assert_eq!(from_terminal, from_tree);
        p.open_file(from_tree);
        p.open_file_at(from_terminal, Some(3));
        assert_eq!(tabs(&p).len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn root_text_drops_the_windows_prefix() {
        let text = root_text(Path::new(r"\\?\D:\My Code\app"));
        assert!(text.eq_ignore_ascii_case(r"D:\My Code\app"), "{text}");
    }

    fn leaves(pf: &ProjectFiles) -> usize {
        pf.dock.iter_leaves().count()
    }

    #[test]
    fn the_first_diff_splits_below_and_later_ones_reuse_it() {
        let mut pf = ProjectFiles::new(PathBuf::from("/p"));
        pf.open_file(PathBuf::from("/p/a.rs"));
        pf.show_git();
        pf.show_diff();
        assert_eq!(leaves(&pf), 2);
        pf.show_diff();
        assert_eq!(leaves(&pf), 2);
        assert_eq!(
            pf.dock
                .iter_all_tabs()
                .filter(|(_, t)| **t == Tab::Diff)
                .count(),
            1
        );
        // New files still open on top, next to Git, not next to Diff.
        pf.open_file(PathBuf::from("/p/b.rs"));
        let top = pf.dock.find_tab(&Tab::Git).unwrap().node_path();
        let b = Tab::File(PathBuf::from("/p/b.rs"));
        assert_eq!(pf.dock.find_tab(&b).unwrap().node_path(), top);
    }

    #[test]
    fn closing_the_diff_removes_the_bottom_part() {
        let mut pf = ProjectFiles::new(PathBuf::from("/p"));
        pf.show_git();
        pf.show_diff();
        let at = pf.dock.find_tab(&Tab::Diff).unwrap();
        pf.dock.remove_tab(at);
        assert_eq!(leaves(&pf), 1);
        pf.show_diff();
        assert_eq!(leaves(&pf), 2);
    }

    #[test]
    fn open_find_switches_previews_to_their_text() {
        use crate::files::load::text_file;
        use crate::files::table::Table;
        let text = || text_file("a,b");
        let contents = [
            Content::Markdown {
                doc: crate::files::markdown::parse(&text()),
                text: text(),
            },
            Content::Table {
                table: Table::parse("a,b", b','),
                text: text(),
            },
            Content::Preview {
                kind: crate::preview::PreviewKind::Svg,
                size: 3,
                source: Some(text()),
            },
        ];
        for content in contents {
            let mut file = OpenFile {
                content: Some(Arc::new(content)),
                ..Default::default()
            };
            assert!(file.open_find());
            assert!(file.find.open);
            assert!(file.preview.view.show_source);
        }
        let mut plain = OpenFile {
            content: Some(Arc::new(Content::Text(text()))),
            ..Default::default()
        };
        assert!(plain.open_find());
        let mut binary = OpenFile {
            content: Some(Arc::new(Content::Binary { size: 9 })),
            ..Default::default()
        };
        assert!(!binary.open_find());
        assert!(!binary.find.open);
    }

    #[test]
    fn the_search_tab_opens_once_and_is_not_saved() {
        let mut pf = ProjectFiles::new(PathBuf::from("/p"));
        pf.open_file(PathBuf::from("/p/a.rs"));
        pf.show_search();
        pf.show_search();
        let count = pf
            .dock
            .iter_all_tabs()
            .filter(|(_, t)| **t == Tab::Search)
            .count();
        assert_eq!(count, 1);
        assert!(pf.has_search_tab());
        let saved = pf.saved_tabs();
        let mut again = ProjectFiles::new(PathBuf::from("/p"));
        again.restore_tabs(&saved);
        assert!(!again.has_search_tab());
    }

    #[test]
    fn the_git_tab_is_saved_and_restored() {
        let mut pf = ProjectFiles::new(PathBuf::from("/p"));
        pf.open_file(PathBuf::from("/p/a.rs"));
        pf.show_git();
        pf.show_diff();
        let saved = pf.saved_tabs();
        assert!(saved.git);
        assert_eq!(saved.files, ["a.rs"]);
        let mut again = ProjectFiles::new(PathBuf::from("/p"));
        again.restore_tabs(&saved);
        assert!(again.has_git_tab());
        assert!(
            again.dock.find_tab(&Tab::Diff).is_none(),
            "the Diff tab isn't saved"
        );
    }

    #[test]
    fn watching_again_reads_git_again() {
        use crate::git::parse::Status;
        use crate::workers::git::{Cmd, Event, Progress};
        use std::time::Duration;
        let root = PathBuf::from("/p");
        let mut pf = ProjectFiles::new(root.clone());
        let t0 = Instant::now();
        pf.git.requests(t0, true);
        pf.git.apply(Event::Status {
            root: root.clone(),
            top: root.clone(),
            status: Status::default(),
            remotes: Vec::new(),
            progress: Progress::None,
        });
        let t1 = t0 + Duration::from_secs(5);
        pf.git.requests(t1, true);
        pf.git.apply(Event::Log {
            root: root.clone(),
            skip: 0,
            commits: Vec::new(),
            unpushed: Default::default(),
        });
        pf.git.apply(Event::Branches {
            root: root.clone(),
            branches: Vec::new(),
        });
        assert_eq!(pf.git.requests(t1, true), vec![], "nothing left to read");
        pf.unwatched();
        pf.watched(t1);
        let cmds = pf.git.requests(t1 + Duration::from_secs(1), true);
        assert!(cmds.contains(&Cmd::Status(root.clone())), "{cmds:?}");
        assert!(cmds.contains(&Cmd::Branches(root)), "{cmds:?}");
    }

    #[test]
    fn ctrl_w_closes_the_git_tab_too() {
        let mut pf = ProjectFiles::new(PathBuf::from("/p"));
        pf.show_git();
        assert!(pf.close_active_tab());
        assert!(!pf.has_git_tab());
    }

    fn for_edit(text: &str) -> ForEdit {
        ForEdit {
            raw: crate::files::edit_text::decode(text.as_bytes()).unwrap(),
            bytes: text.as_bytes().to_vec(),
            read_only: false,
        }
    }

    /// sample(), with a.rs being edited and its text `text` typed over the disk's `old`.
    fn editing(text: &str) -> ProjectFiles {
        let mut p = sample();
        let a = Path::new("/p/a.rs");
        assert!(p.start_edit(a, None));
        p.edit_read(a, Ok(for_edit("old")));
        let ed = p.open.get_mut(a).unwrap().editing().unwrap();
        ed.text = text.to_owned();
        ed.edited(Instant::now());
        p
    }

    #[test]
    fn watched_again_reads_edited_files_again() {
        // Another program may have changed a.rs while nobody watched.
        let mut p = editing("mine");
        assert_eq!(
            p.watched(Instant::now()).edit,
            vec![PathBuf::from("/p/a.rs")]
        );
        assert_eq!(sample().watched(Instant::now()), Refresh::default());
    }

    fn ask(p: &mut ProjectFiles, path: &str) -> Option<Ask> {
        p.open
            .get_mut(Path::new(path))
            .unwrap()
            .editing()
            .unwrap()
            .ask
    }

    #[test]
    fn start_edit_asks_for_a_read_once() {
        let mut p = sample();
        assert!(p.start_edit(Path::new("/p/a.rs"), None));
        assert!(!p.start_edit(Path::new("/p/a.rs"), None));
        assert!(!p.start_edit(Path::new("/p/not-open.rs"), None));
    }

    #[test]
    fn an_edit_read_turns_editing_on_at_the_line() {
        let mut p = sample();
        let a = Path::new("/p/a.rs");
        p.start_edit(a, Some(4));
        assert_eq!(p.edit_read(a, Ok(for_edit("x"))), None);
        assert!(p.open[a].preview.view.show_source);
        let ed = p.open.get_mut(a).unwrap().editing().unwrap();
        assert_eq!((ed.goto, ed.text.as_str()), (Some(4), "x"));
    }

    #[test]
    fn edit_from_a_menu_keeps_an_open_editors_place() {
        // The text view last showed line 20; the editor has since moved on.
        let mut p = editing("mine");
        let a = Path::new("/p/a.rs");
        p.open.get_mut(a).unwrap().editing().unwrap().goto = None;
        assert!(!p.start_edit_at(a, None, Some(20)));
        assert_eq!(p.open.get_mut(a).unwrap().editing().unwrap().goto, None);
        assert!(!p.start_edit_at(a, Some(7), Some(20)));
        assert_eq!(p.open.get_mut(a).unwrap().editing().unwrap().goto, Some(7));
        // Not being edited yet: it starts where the view was.
        let mut p = sample();
        assert!(p.start_edit_at(a, None, Some(20)));
        assert!(matches!(p.open[a].edit, Edit::Opening(Some(20))));
        assert_eq!(p.open[a].goto_line, None, "the viewer isn't moved");
    }

    #[test]
    fn a_tab_separated_file_is_edited_with_real_tabs() {
        let mut p = sample();
        let rows = PathBuf::from("/p/rows.tsv");
        p.open_file(rows.clone());
        p.start_edit(&rows, None);
        p.edit_read(&rows, Ok(for_edit("a\tb\n  c\td")));
        assert_eq!(
            p.open.get_mut(&rows).unwrap().editing().unwrap().indent,
            "\t"
        );
    }

    #[test]
    fn a_failed_edit_read_turns_it_off_and_says_why() {
        let mut p = sample();
        let a = Path::new("/p/a.rs");
        p.start_edit(a, None);
        p.edit_read(a, Err(CantEdit::NotUtf8));
        let file = &p.open[a];
        assert!(matches!(file.edit, Edit::Off));
        assert_eq!(file.edit_error, Some(CantEdit::NotUtf8));
        assert!(!file.preview.view.show_source, "a preview stays a preview");
        // The next Edit clears it.
        p.start_edit(a, None);
        assert_eq!(p.open[a].edit_error, None);
    }

    #[test]
    fn done_with_unsaved_changes_asks() {
        let mut p = editing("mine");
        assert!(!p.done_editing(Path::new("/p/a.rs")));
        assert_eq!(ask(&mut p, "/p/a.rs"), Some(Ask::SaveChanges(After::Done)));
    }

    #[test]
    fn done_when_saved_goes_back_to_the_preview() {
        let mut p = editing("old");
        let a = Path::new("/p/a.rs");
        assert!(p.done_editing(a));
        assert!(matches!(p.open[a].edit, Edit::Off));
        assert!(!p.open[a].preview.view.show_source);
    }

    #[test]
    fn closing_an_unsaved_tab_asks_first() {
        let mut p = editing("mine");
        p.close_active_tab();
        assert_eq!(tabs(&p), [PathBuf::from("/p/a.rs")]);
        assert_eq!(ask(&mut p, "/p/a.rs"), Some(Ask::SaveChanges(After::Close)));
    }

    #[test]
    fn dont_save_closes_the_tab_it_was_asked_for() {
        let mut p = editing("mine");
        let a = Path::new("/p/a.rs");
        p.close_active_tab();
        assert_eq!(p.discard_edits(a), After::Close);
        assert!(matches!(p.open[a].edit, Edit::Off));
        p.close_file(a);
        assert!(tabs(&p).is_empty());
    }

    #[test]
    fn request_close_asks_for_an_unsaved_tab() {
        let a = Tab::File("/p/a.rs".into());
        assert!(!editing("mine").request_close(&a));
        assert!(editing("old").request_close(&a));
        assert!(sample().request_close(&Tab::Git));
    }

    #[test]
    fn changes_to_a_file_being_edited_ask_for_an_edit_read() {
        let mut p = editing("mine");
        p.open_file("/p/b.rs".into());
        let refresh = p.changed(
            vec![
                change("/p/a.rs", ChangeKind::Modified, false),
                change("/p/b.rs", ChangeKind::Modified, false),
            ],
            SystemTime::now(),
        );
        assert_eq!(refresh.edit, [PathBuf::from("/p/a.rs")]);
    }

    #[test]
    fn a_viewer_reload_leaves_the_edit_buffer_alone() {
        let mut p = editing("mine");
        let a = Path::new("/p/a.rs");
        let version = p.open[a].version;
        p.loaded(a, version, text("disk"));
        assert_eq!(p.open.get_mut(a).unwrap().editing().unwrap().text, "mine");
    }

    #[test]
    fn unsaved_lists_dirty_files() {
        let mut p = editing("mine");
        let b = Path::new("/p/b.rs");
        p.open_file(b.into());
        p.start_edit(b, None);
        p.edit_read(b, Ok(for_edit("same")));
        assert_eq!(p.unsaved(), [PathBuf::from("/p/a.rs")]);
        assert!(p.open[Path::new("/p/a.rs")].is_dirty() && !p.open[b].is_dirty());
    }

    #[test]
    fn opening_an_edited_file_at_a_line_moves_its_cursor() {
        let mut p = editing("mine");
        let a = Path::new("/p/a.rs");
        let ed = p.open.get_mut(a).unwrap().editing().unwrap();
        ed.focus = false;
        assert_eq!(p.open_file_at(a.into(), Some(9)), None);
        let ed = p.open.get_mut(a).unwrap().editing().unwrap();
        assert_eq!((ed.goto, ed.focus), (Some(9), true));
    }

    fn save_job(p: &mut ProjectFiles, path: &str) -> Vec<u8> {
        let ed = p.open.get_mut(Path::new(path)).unwrap().editing().unwrap();
        ed.save_job().unwrap().0
    }

    #[test]
    fn a_finished_save_reads_the_viewer_copy_again() {
        let mut p = editing("mine");
        let a = Path::new("/p/a.rs");
        let bytes = save_job(&mut p, "/p/a.rs");
        let version = p.open[a].version;
        let refresh = p.saved(a, Ok(bytes));
        assert_eq!(refresh.load, [(a.to_path_buf(), version + 1)]);
        assert!(!p.open[a].is_dirty());
    }

    #[test]
    fn a_save_asked_for_by_close_closes_the_tab() {
        let mut p = editing("mine");
        let a = Path::new("/p/a.rs");
        p.open.get_mut(a).unwrap().editing().unwrap().after_save = After::Close;
        let bytes = save_job(&mut p, "/p/a.rs");
        let refresh = p.saved(a, Ok(bytes));
        assert!(tabs(&p).is_empty() && refresh.load.is_empty());
    }

    #[test]
    fn a_save_asked_for_by_done_stops_editing() {
        let mut p = editing("mine");
        let a = Path::new("/p/a.rs");
        p.open.get_mut(a).unwrap().editing().unwrap().after_save = After::Done;
        let bytes = save_job(&mut p, "/p/a.rs");
        p.saved(a, Ok(bytes));
        assert!(matches!(p.open[a].edit, Edit::Off));
        assert!(!p.open[a].preview.view.show_source);
    }

    #[test]
    fn a_save_that_must_ask_brings_its_tab_to_the_front() {
        let mut p = editing("mine");
        let a = Path::new("/p/a.rs");
        save_job(&mut p, "/p/a.rs");
        p.open_file("/p/b.rs".into());
        assert!(!p.asking());
        p.saved(a, Err(SaveError::Changed(Some(b"theirs".to_vec()))));
        assert_eq!(p.active_file(), Some(a.to_path_buf()));
        assert!(p.asking());
    }
}
