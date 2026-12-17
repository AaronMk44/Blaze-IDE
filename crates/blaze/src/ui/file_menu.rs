//! The right-click menus for files and folders (tree, tabs, code viewer). The items are
//! worked out by plain functions, so tests can check them; [`show`] draws them.

use std::path::Path;

use egui::Ui;

use crate::app::{Action, EditCommand};
use crate::external::reveal_label;
use crate::files::listing::to_relative;
use crate::preview::{PreviewKind, preview_kind};

/// What the menus need to know besides the file.
pub struct MenuContext<'a> {
    pub root: &'a Path,
    /// The editor's name ("VS Code"), or None if there is none.
    pub editor: Option<&'a str>,
    /// The Claude session shown for this project is running (Add to Claude types into it).
    pub claude_ready: bool,
}

pub enum Item {
    Button {
        label: String,
        enabled: bool,
        /// Shown on hover when greyed.
        hint: Option<&'static str>,
        action: Action,
    },
    Separator,
}

const NO_CLAUDE: &str = "Open a running Claude session first";
const NO_EDITOR: &str = "Set editor in Blaze's config.toml";
const UNTYPABLE: &str = "This name can't be typed into Claude";
const SAVE_FIRST: &str = "Save first. Claude reads the file on disk.";

fn button(label: impl Into<String>, action: Action) -> Item {
    Item::Button {
        label: label.into(),
        enabled: true,
        hint: None,
        action,
    }
}

fn add_to_claude(label: String, path: &Path, lines: Option<(u32, u32)>, cx: &MenuContext) -> Item {
    let relative = to_relative(cx.root, path).unwrap_or_else(|| path.display().to_string());
    // A name holding Enter (possible outside Windows) would send Claude text nobody wrote.
    let hint = if relative.chars().any(char::is_control) {
        Some(UNTYPABLE)
    } else if !cx.claude_ready {
        Some(NO_CLAUDE)
    } else {
        None
    };
    Item::Button {
        label,
        enabled: hint.is_none(),
        hint,
        action: Action::AddToClaude(mention(&relative, lines)),
    }
}

fn open_in_editor(path: &Path, line: Option<u32>, cx: &MenuContext) -> Item {
    let at = line.map(|l| format!(" at line {l}")).unwrap_or_default();
    let action = Action::OpenInEditor(path.to_path_buf(), line);
    match cx.editor {
        Some(name) => button(format!("Open in {name}{at}"), action),
        None => Item::Button {
            label: format!("Open in editor{at}"),
            enabled: false,
            hint: Some(NO_EDITOR),
            action,
        },
    }
}

/// Files Blaze can edit: text, and the text behind Markdown, CSV and SVG previews.
fn editable(path: &Path) -> bool {
    matches!(preview_kind(path), None | Some(PreviewKind::Svg))
}

fn edit_in_blaze(path: &Path, line: Option<u32>) -> Item {
    button(
        "Edit in Blaze",
        Action::EditFile {
            path: path.to_path_buf(),
            line,
        },
    )
}

/// Greyed with "Save first" while the file has unsaved changes.
fn unless_unsaved(item: Item, dirty: bool) -> Item {
    match item {
        Item::Button { label, action, .. } if dirty => Item::Button {
            label,
            enabled: false,
            hint: Some(SAVE_FIRST),
            action,
        },
        item => item,
    }
}

/// The menu of a file or folder in the tree; also a file tab's (`is_dir` false).
pub fn tree_items(path: &Path, is_dir: bool, cx: &MenuContext) -> Vec<Item> {
    let mut items = vec![add_to_claude("Add to Claude".into(), path, None, cx)];
    if !is_dir && editable(path) {
        items.push(edit_in_blaze(path, None));
    }
    if !is_dir {
        items.push(open_in_editor(path, None, cx));
    }
    items.push(button(
        reveal_label(),
        Action::RevealItem(path.to_path_buf()),
    ));
    items.push(Item::Separator);
    items.push(button(
        "Copy path",
        Action::CopyText(path.display().to_string()),
    ));
    if let Ok(relative) = path.strip_prefix(cx.root) {
        let text = relative.display().to_string();
        items.push(button("Copy relative path", Action::CopyText(text)));
    }
    items
}

fn add_lines_label((first, last): (u32, u32)) -> String {
    if first == last {
        format!("Add line {first} to Claude")
    } else {
        format!("Add lines {first}–{last} to Claude")
    }
}

/// The code viewer's menu for lines `first..=last`.
pub fn code_items(path: &Path, (first, last): (u32, u32), cx: &MenuContext) -> Vec<Item> {
    vec![
        add_to_claude(
            add_lines_label((first, last)),
            path,
            Some((first, last)),
            cx,
        ),
        edit_in_blaze(path, Some(first)),
        open_in_editor(path, Some(first), cx),
        Item::Separator,
        button("Copy path", Action::CopyText(path.display().to_string())),
    ]
}

/// The editor's menu for lines `first..=last`. Claude and the other editor read the file
/// on disk, so their items are greyed while it has unsaved changes (`dirty`).
pub fn editing_items(
    path: &Path,
    (first, last): (u32, u32),
    dirty: bool,
    cx: &MenuContext,
) -> Vec<Item> {
    let command =
        |label: &str, command| button(label, Action::EditCommand(path.to_path_buf(), command));
    let add = add_to_claude(
        add_lines_label((first, last)),
        path,
        Some((first, last)),
        cx,
    );
    vec![
        command("Cut", EditCommand::Cut),
        command("Copy", EditCommand::Copy),
        command("Paste", EditCommand::Paste),
        command("Select all", EditCommand::SelectAll),
        Item::Separator,
        unless_unsaved(add, dirty),
        unless_unsaved(open_in_editor(path, Some(first), cx), dirty),
        Item::Separator,
        button("Copy path", Action::CopyText(path.display().to_string())),
    ]
}

/// What Add to Claude types: `@src/main.rs ` with the lines if any, a trailing space and
/// no Enter. A path with spaces is quoted.
pub fn mention(relative: &str, lines: Option<(u32, u32)>) -> String {
    let path = if relative.chars().any(char::is_whitespace) {
        format!("\"{relative}\"")
    } else {
        relative.to_owned()
    };
    match lines {
        None => format!("@{path} "),
        Some((first, last)) if first == last => format!("@{path} line {first} "),
        Some((first, last)) => format!("@{path} lines {first}-{last} "),
    }
}

/// Draw the items in an open menu. A click pushes the item's action and closes the menu.
pub fn show(ui: &mut Ui, items: Vec<Item>, actions: &mut Vec<Action>) {
    for item in items {
        match item {
            Item::Separator => {
                ui.separator();
            }
            Item::Button {
                label,
                enabled,
                hint,
                action,
            } => {
                let mut response = ui.add_enabled(enabled, egui::Button::new(label));
                if let Some(hint) = hint {
                    response = response.on_disabled_hover_text(hint);
                }
                if response.clicked() {
                    actions.push(action);
                    ui.close();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::EditCommand;
    use crate::external::reveal_label;
    use std::path::PathBuf;

    fn labels(items: &[Item]) -> Vec<(String, bool)> {
        items
            .iter()
            .map(|item| match item {
                Item::Button { label, enabled, .. } => (label.clone(), *enabled),
                Item::Separator => ("—".to_owned(), true),
            })
            .collect()
    }

    fn cx(editor: Option<&'static str>, claude_ready: bool) -> MenuContext<'static> {
        MenuContext {
            root: Path::new("/p"),
            editor,
            claude_ready,
        }
    }

    fn file() -> PathBuf {
        Path::new("/p").join("src").join("main.rs")
    }

    fn own(items: &[(&str, bool)]) -> Vec<(String, bool)> {
        items.iter().map(|(l, e)| (l.to_string(), *e)).collect()
    }

    #[test]
    fn a_files_menu_has_every_item_in_order() {
        let items = tree_items(&file(), false, &cx(Some("VS Code"), true));
        assert_eq!(
            labels(&items),
            own(&[
                ("Add to Claude", true),
                ("Edit in Blaze", true),
                ("Open in VS Code", true),
                (reveal_label(), true),
                ("—", true),
                ("Copy path", true),
                ("Copy relative path", true),
            ])
        );
        let Item::Button { action, .. } = &items[0] else {
            panic!("not a button");
        };
        assert!(matches!(action, Action::AddToClaude(text) if text == "@src/main.rs "));
        let Item::Button { action, .. } = &items[1] else {
            panic!("not a button");
        };
        assert!(
            matches!(action, Action::EditFile { path, line: None } if *path == file()),
            "{action:?}"
        );
        let Item::Button { action, .. } = &items[2] else {
            panic!("not a button");
        };
        assert!(matches!(action, Action::OpenInEditor(p, None) if *p == file()));
        let Item::Button { action, .. } = &items[6] else {
            panic!("not a button");
        };
        let relative = Path::new("src").join("main.rs").display().to_string();
        assert!(matches!(action, Action::CopyText(text) if *text == relative));
    }

    #[test]
    fn a_folders_menu_has_no_editor_item() {
        let dir = Path::new("/p").join("src");
        let items = tree_items(&dir, true, &cx(Some("VS Code"), true));
        assert_eq!(
            labels(&items),
            own(&[
                ("Add to Claude", true),
                (reveal_label(), true),
                ("—", true),
                ("Copy path", true),
                ("Copy relative path", true),
            ])
        );
    }

    #[test]
    fn add_to_claude_is_greyed_without_a_running_session() {
        let items = tree_items(&file(), false, &cx(Some("VS Code"), false));
        let Item::Button {
            label,
            enabled,
            hint,
            ..
        } = &items[0]
        else {
            panic!("not a button");
        };
        assert_eq!(label, "Add to Claude");
        assert!(!enabled);
        assert_eq!(*hint, Some("Open a running Claude session first"));
    }

    #[test]
    fn add_to_claude_is_greyed_for_a_name_with_control_characters() {
        // A name holding Enter would send Claude text the user never wrote.
        for name in ["a\rb.rs", "a\nb.rs", "a\u{1b}[2Jb.rs"] {
            let path = Path::new("/p").join(name);
            for items in [
                tree_items(&path, false, &cx(Some("VS Code"), true)),
                code_items(&path, (1, 1), &cx(Some("VS Code"), true)),
            ] {
                let Item::Button { enabled, hint, .. } = &items[0] else {
                    panic!("not a button");
                };
                assert!(!enabled, "{name:?}");
                assert_eq!(*hint, Some("This name can't be typed into Claude"));
            }
        }
    }

    #[test]
    fn without_an_editor_the_item_is_greyed_with_a_hint() {
        let items = tree_items(&file(), false, &cx(None, true));
        let Item::Button {
            label,
            enabled,
            hint,
            ..
        } = &items[2]
        else {
            panic!("not a button");
        };
        assert_eq!(label, "Open in editor");
        assert!(!enabled);
        assert_eq!(*hint, Some("Set editor in Blaze's config.toml"));
    }

    #[test]
    fn the_code_menu_names_the_lines() {
        let one = code_items(&file(), (12, 12), &cx(Some("VS Code"), true));
        assert_eq!(
            labels(&one),
            own(&[
                ("Add line 12 to Claude", true),
                ("Edit in Blaze", true),
                ("Open in VS Code at line 12", true),
                ("—", true),
                ("Copy path", true),
            ])
        );
        let Item::Button { action, .. } = &one[1] else {
            panic!("not a button");
        };
        assert!(matches!(action, Action::EditFile { line: Some(12), .. }));
        let range = code_items(&file(), (10, 20), &cx(Some("VS Code"), true));
        assert_eq!(labels(&range)[0].0, "Add lines 10–20 to Claude");
        assert_eq!(labels(&range)[2].0, "Open in VS Code at line 10");
        let Item::Button { action, .. } = &range[0] else {
            panic!("not a button");
        };
        assert!(matches!(action, Action::AddToClaude(t) if t == "@src/main.rs lines 10-20 "));
        let Item::Button { action, .. } = &range[2] else {
            panic!("not a button");
        };
        assert!(matches!(action, Action::OpenInEditor(p, Some(10)) if *p == file()));
    }

    #[test]
    fn mention_cases() {
        assert_eq!(mention("src/main.rs", None), "@src/main.rs ");
        assert_eq!(
            mention("src/main.rs", Some((12, 12))),
            "@src/main.rs line 12 "
        );
        assert_eq!(
            mention("src/main.rs", Some((10, 20))),
            "@src/main.rs lines 10-20 "
        );
        assert_eq!(mention("my docs/a.md", None), "@\"my docs/a.md\" ");
    }

    #[test]
    fn pictures_have_no_edit_item() {
        for name in ["logo.png", "report.pdf", "plan.docx", "deck.pptx"] {
            let items = tree_items(&Path::new("/p").join(name), false, &cx(None, true));
            assert!(
                labels(&items).iter().all(|(l, _)| l != "Edit in Blaze"),
                "{name}"
            );
        }
        for name in ["README.md", "data.csv", "icon.svg", "main.rs"] {
            let items = tree_items(&Path::new("/p").join(name), false, &cx(None, true));
            assert_eq!(labels(&items)[1].0, "Edit in Blaze", "{name}");
        }
    }

    #[test]
    fn the_editing_menu_greys_claude_and_the_editor_while_unsaved() {
        let saved = editing_items(&file(), (3, 3), false, &cx(Some("VS Code"), true));
        assert_eq!(
            labels(&saved),
            own(&[
                ("Cut", true),
                ("Copy", true),
                ("Paste", true),
                ("Select all", true),
                ("—", true),
                ("Add line 3 to Claude", true),
                ("Open in VS Code at line 3", true),
                ("—", true),
                ("Copy path", true),
            ])
        );
        let Item::Button { action, .. } = &saved[0] else {
            panic!("not a button");
        };
        assert!(matches!(action, Action::EditCommand(p, EditCommand::Cut) if *p == file()));
        let unsaved = editing_items(&file(), (3, 4), true, &cx(Some("VS Code"), true));
        for i in [5, 6] {
            let Item::Button { enabled, hint, .. } = &unsaved[i] else {
                panic!("not a button");
            };
            assert!(!enabled);
            assert_eq!(*hint, Some("Save first. Claude reads the file on disk."));
        }
        assert_eq!(labels(&unsaved)[5].0, "Add lines 3–4 to Claude");
    }
}
