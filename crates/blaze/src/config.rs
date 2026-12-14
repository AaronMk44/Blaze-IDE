//! Blaze's own settings file: `<config dir>/blaze/config.toml`.
//!
//! Holds the projects you added and the window layout. This is the only file Blaze
//! writes; it never writes to `~/.claude`.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use blaze_sessions::paths::same_path;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Config {
    /// Full path to the `claude` program, for when it isn't on PATH.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude_path: Option<PathBuf>,
    /// The editor for "Open in…": program, then arguments; `{file}` and `{line}` are filled
    /// in. Unset: a known editor on PATH (see `editor::find_editor`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor: Option<Vec<String>>,
    /// `false` turns off desktop notifications (the taskbar flash stays). Unset: on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notifications: Option<bool>,
    pub projects: Vec<Project>,
    /// SSH mode's saved servers. Passwords are never here (Windows Credential Manager).
    pub servers: Vec<Server>,
    pub snippets: Vec<Snippet>,
    pub ui: UiState,
}

/// A saved SSH server.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
}

/// A saved command for SSH sessions.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    /// May have several lines.
    pub command: String,
    /// The server it's for; none means every server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

/// A server as typed in the form (checked), without an id.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerFields {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
}

/// A snippet as typed in the form (checked), without an id.
#[derive(Clone, Debug, PartialEq)]
pub struct SnippetFields {
    pub name: String,
    pub command: String,
    pub server: Option<String>,
}

/// Which side of the Code | SSH switch is shown.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Code,
    Ssh,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// Stored canonicalized.
    pub path: PathBuf,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct UiState {
    pub left_width: f32,
    pub right_width: f32,
    pub right_open: bool,
    /// Height of the file tree above the code tabs.
    pub files_tree_height: f32,
    /// Height of the terminal panel under Claude's terminal.
    pub shell_height: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_project: Option<String>,
    /// Last selected session, per project id.
    pub active_session: HashMap<String, String>,
    /// Code tabs left open, per project id.
    pub open_tabs: HashMap<String, OpenTabs>,
    /// System, Light or Dark.
    #[serde(deserialize_with = "any_theme")]
    pub theme: ThemeChoice,
    /// Code or SSH, as left last time.
    #[serde(deserialize_with = "any_mode")]
    pub mode: Mode,
    /// The server shown in SSH mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_server: Option<String>,
}

/// Any value loads: one that isn't "system", "light" or "dark" means System, so a typo
/// can't stop the rest of the file from loading.
fn any_theme<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ThemeChoice, D::Error> {
    let value = toml::Value::deserialize(d)?;
    Ok(value.try_into().unwrap_or_default())
}

/// Like [`any_theme`]: anything but "code" or "ssh" means Code.
fn any_mode<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Mode, D::Error> {
    let value = toml::Value::deserialize(d)?;
    Ok(value.try_into().unwrap_or_default())
}

/// The look: follow Windows, or always light, or always dark.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    /// The footer button's order: System → Light → Dark → System.
    pub fn next(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
        }
    }

    pub fn preference(self) -> egui::ThemePreference {
        match self {
            Self::System => egui::ThemePreference::System,
            Self::Light => egui::ThemePreference::Light,
            Self::Dark => egui::ThemePreference::Dark,
        }
    }

    /// For the Windows title bar.
    pub fn title_bar(self) -> egui::SystemTheme {
        match self {
            Self::System => egui::SystemTheme::SystemDefault,
            Self::Light => egui::SystemTheme::Light,
            Self::Dark => egui::SystemTheme::Dark,
        }
    }
}

/// A project's open code tabs: paths relative to the project, with `/` separators.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct OpenTabs {
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// The Git tab is open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub git: bool,
}

impl OpenTabs {
    /// No file tabs and no Git tab: nothing worth saving.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && !self.git
    }
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            left_width: 300.0,
            right_width: 500.0,
            right_open: true,
            files_tree_height: 250.0,
            shell_height: crate::shells::DEFAULT_HEIGHT,
            active_project: None,
            active_session: HashMap::new(),
            open_tabs: HashMap::new(),
            theme: ThemeChoice::System,
            mode: Mode::Code,
            active_server: None,
        }
    }
}

/// `$BLAZE_CONFIG` if set, else `<config dir>/blaze/config.toml`
/// (e.g. `%APPDATA%\blaze\config.toml` on Windows).
pub fn default_path() -> Option<PathBuf> {
    match std::env::var_os("BLAZE_CONFIG").filter(|v| !v.is_empty()) {
        Some(path) => Some(PathBuf::from(path)),
        None => dirs::config_dir().map(|d| d.join("blaze").join("config.toml")),
    }
}

pub struct Loaded {
    pub config: Config,
    /// Set when the file couldn't be read and was moved aside.
    pub warning: Option<String>,
}

/// Read the config. A missing file gives the defaults. A file that can't be parsed is
/// renamed to `config.toml.broken` (so it isn't overwritten) and the defaults are used.
pub fn load(path: &Path) -> Loaded {
    let defaults = |warning| Loaded {
        config: Config::default(),
        warning,
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return defaults(None),
        Err(e) => {
            return defaults(Some(format!("Couldn't read {}: {e}", path.display())));
        }
    };
    match toml::from_str::<Config>(&text) {
        Ok(config) => Loaded {
            config,
            warning: None,
        },
        Err(e) => {
            let reason = e.to_string().lines().next().unwrap_or_default().to_owned();
            let aside = path.with_extension("toml.broken");
            let warning = match fs::rename(path, &aside) {
                Ok(()) => format!(
                    "Blaze's settings couldn't be read ({reason}). The file was renamed to {} and Blaze started fresh.",
                    aside.display()
                ),
                Err(_) => format!(
                    "Blaze's settings couldn't be read ({reason}): {}",
                    path.display()
                ),
            };
            defaults(Some(warning))
        }
    }
}

/// Write the config (to a temp file first, then rename, so a crash can't leave half a file).
pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let text = toml::to_string_pretty(config).map_err(io::Error::other)?;
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

impl Config {
    /// Whether to show desktop notifications: unless `notifications = false`.
    pub fn notifications_on(&self) -> bool {
        self.notifications != Some(false)
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    pub fn find_by_path(&self, path: &Path) -> Option<&Project> {
        self.projects.iter().find(|p| same_path(&p.path, path))
    }

    /// Add a project and return its new id.
    pub fn add_project(&mut self, name: String, path: PathBuf) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        self.projects.push(Project {
            id: id.clone(),
            name,
            path,
        });
        id
    }

    /// Forget a project (its files and sessions are not touched).
    pub fn remove_project(&mut self, id: &str) {
        self.projects.retain(|p| p.id != id);
        self.ui.active_session.remove(id);
        self.ui.open_tabs.remove(id);
        if self.ui.active_project.as_deref() == Some(id) {
            self.ui.active_project = None;
        }
    }

    pub fn server(&self, id: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.id == id)
    }

    /// Add a server and return its new id.
    pub fn add_server(&mut self, f: ServerFields) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        self.servers.push(Server {
            id: id.clone(),
            name: f.name,
            host: f.host,
            port: f.port,
            user: f.user,
        });
        id
    }

    pub fn update_server(&mut self, id: &str, f: ServerFields) {
        if let Some(s) = self.servers.iter_mut().find(|s| s.id == id) {
            (s.name, s.host, s.port, s.user) = (f.name, f.host, f.port, f.user);
        }
    }

    /// Forget a server and the snippets that were only for it.
    pub fn remove_server(&mut self, id: &str) {
        self.servers.retain(|s| s.id != id);
        self.snippets.retain(|s| s.server.as_deref() != Some(id));
        if self.ui.active_server.as_deref() == Some(id) {
            self.ui.active_server = None;
        }
    }

    pub fn snippet(&self, id: &str) -> Option<&Snippet> {
        self.snippets.iter().find(|s| s.id == id)
    }

    /// Add a snippet and return its new id.
    pub fn add_snippet(&mut self, f: SnippetFields) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        self.snippets.push(Snippet {
            id: id.clone(),
            name: f.name,
            command: f.command,
            server: f.server,
        });
        id
    }

    pub fn update_snippet(&mut self, id: &str, f: SnippetFields) {
        if let Some(s) = self.snippets.iter_mut().find(|s| s.id == id) {
            (s.name, s.command, s.server) = (f.name, f.command, f.server);
        }
    }

    pub fn remove_snippet(&mut self, id: &str) {
        self.snippets.retain(|s| s.id != id);
    }

    /// The snippets for every server, then the ones for `server`, each in saved order.
    pub fn snippets_for(&self, server: Option<&str>) -> (Vec<&Snippet>, Vec<&Snippet>) {
        let shared = self
            .snippets
            .iter()
            .filter(|s| s.server.is_none())
            .collect();
        let this = match server {
            Some(id) => self
                .snippets
                .iter()
                .filter(|s| s.server.as_deref() == Some(id))
                .collect(),
            None => Vec::new(),
        };
        (shared, this)
    }

    /// Show the Code or SSH side. True when that changed something.
    pub fn set_mode(&mut self, mode: Mode) -> bool {
        let changed = self.ui.mode != mode;
        self.ui.mode = mode;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn the_shell_height_defaults_to_260() {
        let c: Config = toml::from_str("").unwrap();
        assert_eq!(c.ui.shell_height, 260.0);
    }

    #[test]
    fn notifications_are_on_unless_turned_off() {
        let on: Config = toml::from_str("").unwrap();
        assert!(on.notifications_on());
        assert!(!toml::to_string(&on).unwrap().contains("notifications"));
        let off: Config = toml::from_str("notifications = false").unwrap();
        assert!(!off.notifications_on());
    }

    fn sample() -> Config {
        let mut c = Config {
            claude_path: Some(PathBuf::from("/opt/claude/bin/claude")),
            ..Config::default()
        };
        let a = c.add_project("payments-api".into(), PathBuf::from("/code/payments-api"));
        c.add_project("blog".into(), PathBuf::from("/code/blog"));
        c.ui.left_width = 280.0;
        c.ui.active_project = Some(a.clone());
        c.ui.active_session
            .insert(a.clone(), "7f3a91c2-0000-4000-8000-000000000000".into());
        c.ui.open_tabs.insert(
            a,
            OpenTabs {
                files: vec!["src/main.rs".into(), "README.md".into()],
                active: Some("README.md".into()),
                git: false,
            },
        );
        c
    }

    #[test]
    fn save_then_load_gives_the_same_config() {
        let dir = TempDir::new("cfg-roundtrip");
        let path = dir.path().join("blaze").join("config.toml");
        let c = sample();
        save(&path, &c).unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.config, c);
        assert!(loaded.warning.is_none());
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = TempDir::new("cfg-missing");
        let loaded = load(&dir.path().join("config.toml"));
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.warning.is_none());
    }

    #[test]
    fn broken_file_is_moved_aside_not_overwritten() {
        let dir = TempDir::new("cfg-broken");
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "projects = [ this is not toml").unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.warning.is_some());
        assert!(!path.exists());
        let kept = std::fs::read_to_string(dir.path().join("config.toml.broken")).unwrap();
        assert_eq!(kept, "projects = [ this is not toml");
    }

    #[test]
    fn partial_file_fills_in_defaults_and_ignores_unknown_keys() {
        let dir = TempDir::new("cfg-partial");
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "future_setting = 1\n[[projects]]\nid = \"a\"\nname = \"x\"\npath = \"/x\"\n",
        )
        .unwrap();
        let c = load(&path).config;
        assert_eq!(c.projects.len(), 1);
        assert_eq!(c.ui, UiState::default());
    }

    #[test]
    fn removing_a_project_forgets_its_ui_state() {
        let mut c = sample();
        let id = c.ui.active_project.clone().unwrap();
        c.remove_project(&id);
        assert!(c.project(&id).is_none());
        assert_eq!(c.projects.len(), 1);
        assert!(c.ui.active_project.is_none());
        assert!(c.ui.active_session.is_empty());
        assert!(c.ui.open_tabs.is_empty());
    }

    #[test]
    fn project_ids_are_unique() {
        let c = sample();
        assert_ne!(c.projects[0].id, c.projects[1].id);
    }

    #[test]
    fn find_by_path_ignores_trailing_separators() {
        let c = sample();
        let p = c.find_by_path(Path::new("/code/blog/")).unwrap();
        assert_eq!(p.name, "blog");
        assert!(c.find_by_path(Path::new("/code/other")).is_none());
    }

    #[test]
    fn the_editor_list_is_read_from_the_config() {
        let c: Config = toml::from_str("editor = [\"subl\", \"{file}:{line}\"]\n").unwrap();
        assert_eq!(
            c.editor.as_deref(),
            Some(&["subl".to_string(), "{file}:{line}".to_string()][..])
        );
        let unset = Config::default();
        assert_eq!(unset.editor, None);
        assert!(!toml::to_string(&unset).unwrap().contains("editor"));
    }

    #[test]
    fn the_theme_saves_and_loads() {
        let mut c = Config::default();
        c.ui.theme = ThemeChoice::Light;
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("theme = \"light\""), "{text}");
        assert_eq!(
            toml::from_str::<Config>(&text).unwrap().ui.theme,
            ThemeChoice::Light
        );
    }

    #[test]
    fn a_missing_theme_means_system() {
        let c: Config = toml::from_str("[ui]\nright_open = false\n").unwrap();
        assert_eq!(c.ui.theme, ThemeChoice::System);
    }

    #[test]
    fn a_bad_theme_keeps_the_other_settings() {
        for bad in ["\"purple\"", "5", "\"\"", "\"LIGHT \"", "[1, 2]"] {
            let text = format!(
                "[[projects]]\nid = \"p\"\nname = \"Garden\"\npath = \"/tmp/garden\"\n\n[ui]\ntheme = {bad}\nright_open = false\n"
            );
            let c: Config = toml::from_str(&text).unwrap_or_else(|e| panic!("{bad}: {e}"));
            assert_eq!(c.ui.theme, ThemeChoice::System, "{bad}");
            assert_eq!(c.projects.len(), 1, "{bad}");
            assert!(!c.ui.right_open, "{bad}");
        }
    }

    #[test]
    fn theme_choice_maps_to_egui_and_the_title_bar() {
        use egui::{SystemTheme, ThemePreference};
        assert_eq!(ThemeChoice::System.preference(), ThemePreference::System);
        assert_eq!(ThemeChoice::Light.preference(), ThemePreference::Light);
        assert_eq!(ThemeChoice::Dark.preference(), ThemePreference::Dark);
        assert_eq!(ThemeChoice::System.title_bar(), SystemTheme::SystemDefault);
        assert_eq!(ThemeChoice::Light.title_bar(), SystemTheme::Light);
        assert_eq!(ThemeChoice::Dark.title_bar(), SystemTheme::Dark);
    }

    fn fields(name: &str, host: &str) -> ServerFields {
        ServerFields {
            name: name.into(),
            host: host.into(),
            port: 22,
            user: "deploy".into(),
        }
    }

    fn snippet(name: &str, server: Option<&str>) -> SnippetFields {
        SnippetFields {
            name: name.into(),
            command: format!("echo {name}"),
            server: server.map(str::to_owned),
        }
    }

    fn names<'a>(list: &[&'a Snippet]) -> Vec<&'a str> {
        list.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn servers_and_snippets_round_trip() {
        let dir = TempDir::new("cfg-servers");
        let path = dir.path().join("config.toml");
        let mut c = sample();
        let web = c.add_server(ServerFields {
            port: 2222,
            ..fields("web-01", "203.0.113.10")
        });
        c.add_snippet(snippet("Disk space", None));
        c.add_snippet(SnippetFields {
            command: "cd /srv/app\n./deploy.sh".into(),
            ..snippet("Deploy", Some(&web))
        });
        c.ui.mode = Mode::Ssh;
        c.ui.active_server = Some(web.clone());
        save(&path, &c).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.to_lowercase().contains("password"), "{text}");
        assert!(text.contains("mode = \"ssh\""), "{text}");
        assert_eq!(load(&path).config, c);
        assert_eq!(c.server(&web).unwrap().port, 2222);
    }

    #[test]
    fn old_files_load_on_the_code_side() {
        let text = toml::to_string_pretty(&sample()).unwrap();
        let old: String = text
            .lines()
            .filter(|l| {
                !["mode", "servers", "snippets"]
                    .iter()
                    .any(|k| l.starts_with(k))
            })
            .collect::<Vec<_>>()
            .join("\n");
        let c: Config = toml::from_str(&old).unwrap();
        assert!(c.servers.is_empty() && c.snippets.is_empty());
        assert_eq!(c.ui.mode, Mode::Code);
        assert_eq!(c.ui.active_server, None);
        assert_eq!(c.projects.len(), 2);
    }

    #[test]
    fn odd_values_load() {
        let text = "[[snippets]]\nid = \"n1\"\nname = \"Lost\"\ncommand = \"ls\"\nserver = \"gone\"\n\n[ui]\nmode = \"sssh\"\nright_open = false\n";
        let c: Config = toml::from_str(text).unwrap();
        assert_eq!(c.ui.mode, Mode::Code);
        assert!(!c.ui.right_open);
        assert_eq!(c.snippets.len(), 1);
        let (shared, this) = c.snippets_for(Some("web-01-id"));
        assert!(shared.is_empty() && this.is_empty());
    }

    #[test]
    fn removing_a_server_removes_its_snippets() {
        let mut c = Config::default();
        let a = c.add_server(fields("web-01", "203.0.113.10"));
        let b = c.add_server(fields("db-01", "203.0.113.11"));
        c.add_snippet(snippet("shared", None));
        let for_a = c.add_snippet(snippet("for a", Some(&a)));
        c.add_snippet(snippet("for b", Some(&b)));
        c.ui.active_server = Some(a.clone());
        c.remove_server(&a);
        assert!(c.server(&a).is_none());
        assert!(c.server(&b).is_some());
        assert!(c.snippet(&for_a).is_none());
        let kept: Vec<_> = c.snippets.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(kept, ["shared", "for b"]);
        assert_eq!(c.ui.active_server, None);
        // Removing another server keeps the selection.
        let d = c.add_server(fields("cache-01", "203.0.113.12"));
        c.ui.active_server = Some(b.clone());
        c.remove_server(&d);
        assert_eq!(c.ui.active_server, Some(b));
    }

    #[test]
    fn snippets_for_lists_shared_then_this_servers() {
        let mut c = Config::default();
        let web = c.add_server(fields("web-01", "203.0.113.10"));
        let db = c.add_server(fields("db-01", "203.0.113.11"));
        c.add_snippet(snippet("s_web", Some(&web)));
        c.add_snippet(snippet("shared1", None));
        c.add_snippet(snippet("s_db", Some(&db)));
        c.add_snippet(snippet("shared2", None));
        let (shared, this) = c.snippets_for(Some(&web));
        assert_eq!(names(&shared), ["shared1", "shared2"]);
        assert_eq!(names(&this), ["s_web"]);
        let (shared, this) = c.snippets_for(None);
        assert_eq!(names(&shared), ["shared1", "shared2"]);
        assert!(this.is_empty());
    }

    #[test]
    fn servers_and_snippets_can_be_changed() {
        let mut c = Config::default();
        let web = c.add_server(fields("web-01", "203.0.113.10"));
        c.update_server(&web, fields("web-02", "203.0.113.20"));
        let s = c.server(&web).unwrap();
        assert_eq!(
            (s.name.as_str(), s.host.as_str()),
            ("web-02", "203.0.113.20")
        );
        let n = c.add_snippet(snippet("Disk", None));
        c.update_snippet(&n, snippet("Disk space", Some(&web)));
        let s = c.snippet(&n).unwrap();
        assert_eq!(
            (s.name.as_str(), s.server.as_deref()),
            ("Disk space", Some(web.as_str()))
        );
        c.remove_snippet(&n);
        assert!(c.snippets.is_empty());
    }

    #[test]
    fn switching_modes_changes_only_the_mode() {
        let mut c = sample();
        let web = c.add_server(fields("web-01", "203.0.113.10"));
        c.ui.active_server = Some(web);
        let before = c.clone();
        assert!(c.set_mode(Mode::Ssh));
        let mut expected = before.clone();
        expected.ui.mode = Mode::Ssh;
        assert_eq!(c, expected);
        assert!(!c.set_mode(Mode::Ssh));
        assert!(c.set_mode(Mode::Code));
        assert_eq!(c, before);
    }

    #[test]
    fn saved_tabs_without_git_still_load() {
        let t: OpenTabs = toml::from_str("files = [\"a.rs\"]\nactive = \"a.rs\"\n").unwrap();
        assert!(!t.git);
        assert!(!toml::to_string(&t).unwrap().contains("git"));
        assert!(OpenTabs::default().is_empty());
        assert!(
            !OpenTabs {
                git: true,
                ..Default::default()
            }
            .is_empty()
        );
    }
}
