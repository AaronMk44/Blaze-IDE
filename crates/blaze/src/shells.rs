//! Plain terminals ("Terminal 1", "Terminal 2"…) in a panel under Claude's terminal, one
//! set per project.

/// The panel's smallest height, and the room it always leaves Claude's terminal.
pub const MIN_HEIGHT: f32 = 100.0;
pub const DEFAULT_HEIGHT: f32 = 260.0;
const ROOM_FOR_CLAUDE: f32 = 160.0;

use std::path::{Path, PathBuf};

use blaze_sessions::paths::same_path;

/// One terminal tab: "Terminal {number}", plus "⎇ branch" when it runs in a branch folder.
pub struct Tab<T> {
    pub number: usize,
    pub term: T,
    /// The folder it started in.
    pub folder: PathBuf,
    /// The branch of that folder when it is a branch folder (None: the project folder).
    pub branch: Option<String>,
}

/// A project's terminal tabs, and whether its panel is shown.
pub struct Tabs<T> {
    pub tabs: Vec<Tab<T>>,
    pub active: usize,
    pub open: bool,
}

impl<T> Default for Tabs<T> {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            open: false,
        }
    }
}

impl<T> Tabs<T> {
    /// Add a tab with the lowest free number, show it and open the panel. Returns the number.
    pub fn add(&mut self, term: T, folder: PathBuf, branch: Option<String>) -> usize {
        let number = (1..)
            .find(|n| self.tabs.iter().all(|t| t.number != *n))
            .unwrap_or(1);
        self.tabs.push(Tab {
            number,
            term,
            folder,
            branch,
        });
        self.active = self.tabs.len() - 1;
        self.open = true;
        number
    }

    /// Remove a tab. The one on its left is shown next; closing the last hides the panel.
    pub fn close(&mut self, index: usize) -> Option<T> {
        if index >= self.tabs.len() {
            return None;
        }
        let tab = self.tabs.remove(index);
        if self.active >= index && self.active > 0 {
            self.active -= 1;
        }
        if self.tabs.is_empty() {
            self.open = false;
        }
        Some(tab.term)
    }

    /// Put a new terminal in a tab (Restart), keeping its number. Returns the old one.
    pub fn replace(&mut self, index: usize, term: T) -> Option<T> {
        let tab = self.tabs.get_mut(index)?;
        Some(std::mem::replace(&mut tab.term, term))
    }

    pub fn label(&self, index: usize) -> String {
        match self.tabs.get(index) {
            Some(Tab {
                number,
                branch: Some(branch),
                ..
            }) => format!("Terminal {number} ⎇ {branch}"),
            Some(tab) => format!("Terminal {}", tab.number),
            None => "Terminal 0".to_owned(),
        }
    }

    /// Tabs started in `folder` whose terminal is still `running`.
    pub fn count_in(&self, folder: &Path, running: impl Fn(&T) -> bool) -> usize {
        (self.tabs.iter())
            .filter(|t| running(&t.term) && same_path(&t.folder, folder))
            .count()
    }

    pub fn active_mut(&mut self) -> Option<&mut Tab<T>> {
        self.tabs.get_mut(self.active)
    }
}

/// The files state whose paths a terminal in `folder` may turn into links: the one on
/// screen (`shown`, a files key), and only when the terminal runs in that folder. Links then
/// always open the right folder's copy of a file, in the panel that shows it.
pub fn links_key(
    project_id: &str,
    project: &Path,
    folder: &Path,
    shown: Option<&str>,
) -> Option<String> {
    let key = crate::app::files_key(project_id, project, folder);
    (shown == Some(key.as_str())).then_some(key)
}

/// Whether the shown shell should get the keyboard now: it was `asked` for, or it `had_keys`
/// last and the keys are being given back (a dialog or menu closed, nothing has focus).
pub fn shell_takes_keys(asked: bool, had_keys: bool, give_back: bool) -> bool {
    asked || (had_keys && give_back)
}

/// The panel's height: the saved one, but never more than leaves Claude's terminal room.
pub fn panel_height(saved: f32, available: f32) -> f32 {
    let most = (available - ROOM_FOR_CLAUDE).max(MIN_HEIGHT);
    saved.clamp(MIN_HEIGHT, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_links_files_only_of_the_folder_on_screen() {
        let project = Path::new("/w/shop-app");
        let branch = Path::new("/w/shop-app.worktrees/fix-login");
        let branch_key = crate::app::files_key("p1", project, branch);
        // The project folder is on screen.
        assert_eq!(
            links_key("p1", project, project, Some("p1")),
            Some("p1".into())
        );
        assert_eq!(links_key("p1", project, branch, Some("p1")), None);
        // The branch folder is on screen.
        assert_eq!(
            links_key("p1", project, branch, Some(&branch_key)),
            Some(branch_key.clone())
        );
        assert_eq!(links_key("p1", project, project, Some(&branch_key)), None);
        assert_eq!(links_key("p1", project, project, None), None);
    }

    #[test]
    fn tabs_count_the_ones_running_in_a_folder() {
        let f = PathBuf::from("/w/shop-app.worktrees/fix-login");
        let mut tabs: Tabs<bool> = Tabs::default();
        tabs.add(true, f.clone(), Some("fix-login".into()));
        tabs.add(false, f.clone(), Some("fix-login".into()));
        tabs.add(true, PathBuf::from("/w/shop-app"), None);
        assert_eq!(tabs.count_in(&f, |running| *running), 1);
    }

    #[test]
    fn tabs_remember_their_folder_and_branch() {
        let mut tabs = Tabs::default();
        let branch_folder = PathBuf::from("/w/shop-app.worktrees/fix-login");
        tabs.add('a', PathBuf::from("/w/shop-app"), None);
        tabs.add('b', branch_folder.clone(), Some("fix-login".into()));
        assert_eq!(tabs.tabs[1].folder, branch_folder);
        assert_eq!(tabs.tabs[1].branch.as_deref(), Some("fix-login"));
        assert_eq!(tabs.label(0), "Terminal 1");
        assert_eq!(tabs.label(1), "Terminal 2 ⎇ fix-login");
    }

    #[test]
    fn tabs_are_numbered_from_one_and_reuse_free_numbers() {
        let mut tabs = Tabs::default();
        assert_eq!(
            (
                tabs.add('a', PathBuf::new(), None),
                tabs.add('b', PathBuf::new(), None),
                tabs.add('c', PathBuf::new(), None)
            ),
            (1, 2, 3)
        );
        assert_eq!(tabs.close(0), Some('a'));
        assert_eq!(tabs.add('d', PathBuf::new(), None), 1);
        assert_eq!(tabs.label(tabs.active), "Terminal 1");
    }

    #[test]
    fn closing_moves_left_and_the_last_close_hides_the_panel() {
        let mut tabs = Tabs::default();
        tabs.add('a', PathBuf::new(), None);
        tabs.add('b', PathBuf::new(), None);
        assert!(tabs.open);
        assert_eq!(tabs.active, 1);
        tabs.close(1);
        assert_eq!(tabs.active, 0);
        assert!(tabs.open);
        tabs.close(0);
        assert!(!tabs.open);
        assert!(tabs.tabs.is_empty());
    }

    #[test]
    fn restart_keeps_the_tab_number() {
        let mut tabs = Tabs::default();
        tabs.add('a', PathBuf::new(), None);
        tabs.add('b', PathBuf::new(), None);
        assert_eq!(tabs.replace(1, 'c'), Some('b'));
        assert_eq!(tabs.label(1), "Terminal 2");
    }

    #[test]
    fn the_shell_gets_the_keys_back_if_it_had_them() {
        // After a dialog or menu closes, keys go back to the terminal you typed in.
        assert!(shell_takes_keys(true, false, false), "asked for");
        assert!(shell_takes_keys(false, true, true), "had them, giving back");
        assert!(!shell_takes_keys(false, false, true), "Claude had them");
        assert!(
            !shell_takes_keys(false, true, false),
            "nothing to give back"
        );
    }

    #[test]
    fn the_panel_leaves_room_for_claude() {
        assert_eq!(panel_height(260.0, 900.0), 260.0);
        assert_eq!(panel_height(800.0, 600.0), 440.0);
        assert_eq!(panel_height(260.0, 200.0), MIN_HEIGHT);
        assert_eq!(panel_height(20.0, 900.0), MIN_HEIGHT);
    }
}
