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
    pub projects: Vec<Project>,
    pub ui: UiState,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_project: Option<String>,
    /// Last selected session, per project id.
    pub active_session: HashMap<String, String>,
    /// Code tabs left open, per project id.
    pub open_tabs: HashMap<String, OpenTabs>,
    /// System, Light or Dark.
    #[serde(deserialize_with = "any_theme")]
    pub theme: ThemeChoice,
}

/// Any value loads: one that isn't "system", "light" or "dark" means System, so a typo
/// can't stop the rest of the file from loading.
fn any_theme<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ThemeChoice, D::Error> {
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
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            left_width: 300.0,
            right_width: 500.0,
            right_open: true,
            files_tree_height: 250.0,
            active_project: None,
            active_session: HashMap::new(),
            open_tabs: HashMap::new(),
            theme: ThemeChoice::System,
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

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
}
