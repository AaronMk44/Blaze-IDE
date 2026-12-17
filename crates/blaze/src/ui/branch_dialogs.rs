//! The branch-folder dialogs: "New session on its own branch", and the Merge and Remove
//! questions.

use egui::{Align, Button, Frame, Id, Key, Layout, Modal, RichText, Stroke, Ui, vec2};

use crate::app::{Action, App};
use crate::git::state::Confirm;
use crate::git::worktree::{BranchFolder, Counts, StartPoint, folder_for, valid_branch_name};
use crate::project_info::display_path;
use crate::theme::*;
use crate::ui::widgets::*;

const WIDTH: f32 = 440.0;

/// The grey line of a branch folder on the project screen: "2 sessions · 3 commits not in
/// main · 2 uncommitted". `counts` is None until git has counted; `target` is the project
/// folder's branch.
pub fn folder_line(
    sessions: usize,
    counts: Option<&Counts>,
    target: Option<&str>,
    gone: bool,
) -> String {
    if gone {
        return "folder is gone".to_owned();
    }
    let mut parts = vec![match sessions {
        0 => "no sessions".to_owned(),
        1 => "1 session".to_owned(),
        n => format!("{n} sessions"),
    }];
    if let Some(c) = counts {
        let target = target
            .filter(|_| !c.project_detached)
            .unwrap_or("the project folder");
        match c.ahead {
            0 => {}
            1 => parts.push(format!("1 commit not in {target}")),
            n => parts.push(format!("{n} commits not in {target}")),
        }
        if c.uncommitted > 0 {
            parts.push(format!("{} uncommitted", c.uncommitted));
        }
        if c.ahead == 0 && c.uncommitted == 0 {
            parts.push("nothing new".to_owned());
        }
    }
    parts.join(" · ")
}

/// What a branch-folder question is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchAsk {
    Merge,
    /// `force`: the folder has uncommitted changes, and they go with it.
    Remove {
        force: bool,
    },
}

/// An open Merge or Remove question.
pub struct BranchConfirm {
    /// Project id.
    pub project: String,
    pub folder: BranchFolder,
    pub ask: BranchAsk,
    pub confirm: Confirm,
}

/// The Merge question's text, and its warnings (shown red).
pub fn merge_text(
    branch: &str,
    target: &str,
    project_name: &str,
    counts: &Counts,
    claude_in_project: bool,
    unsaved: usize,
) -> (String, Vec<String>) {
    let text = match counts.ahead {
        1 => format!("Its 1 commit goes into {target} in {project_name} (git merge {branch})."),
        n => format!("Its {n} commits go into {target} in {project_name} (git merge {branch})."),
    };
    let mut warnings = Vec::new();
    match counts.uncommitted {
        0 => {}
        1 => warnings.push(format!(
            "1 uncommitted change in {branch} won't be included. Commit it first to include it."
        )),
        n => warnings.push(format!(
            "{n} uncommitted changes in {branch} won't be included. Commit them first to include them."
        )),
    }
    if claude_in_project {
        warnings.push(format!(
            "Claude is working in {project_name}'s own folder; the merge changes files under it."
        ));
    }
    match unsaved {
        0 => {}
        1 => warnings.push(
            "1 file in this folder has unsaved changes in Blaze. Merge uses what's saved on disk."
                .to_owned(),
        ),
        n => warnings.push(format!(
            "{n} files in this folder have unsaved changes in Blaze. Merge uses what's saved on disk."
        )),
    }
    (text, warnings)
}

/// The Remove question's text, one paragraph per point, and its warnings (shown red).
/// `shown_path` is the folder as the user reads it ("~\...").
pub fn remove_text(
    folder: &BranchFolder,
    shown_path: &str,
    sessions: usize,
    counts: &Counts,
) -> (String, Vec<String>) {
    let (mut lines, mut warnings) = (Vec::new(), Vec::new());
    if folder.gone {
        lines.push("The folder is already gone. Blaze tidies git's record of it.".to_owned());
    } else {
        lines.push(match sessions {
            0 => format!("Deletes {shown_path}."),
            1 => format!(
                "Deletes {shown_path}. Its 1 session leaves Blaze's list (its history stays in Claude's files)."
            ),
            n => format!(
                "Deletes {shown_path}. Its {n} sessions leave Blaze's list (their history stays in Claude's files)."
            ),
        });
    }
    if let Some(branch) = &folder.branch {
        lines.push(if counts.merged {
            format!("The branch {branch} is merged, so it is deleted too.")
        } else {
            match counts.ahead {
                1 => format!("The branch {branch} keeps its 1 commit. Only the folder goes."),
                n => format!("The branch {branch} keeps its {n} commits. Only the folder goes."),
            }
        });
    }
    if !folder.gone {
        match counts.uncommitted {
            0 => {}
            1 => warnings.push("1 uncommitted change will be lost.".to_owned()),
            n => warnings.push(format!("{n} uncommitted changes will be lost.")),
        }
        lines.push("Ignored files in the folder (like .env) are deleted too.".to_owned());
    }
    (lines.join("\n\n"), warnings)
}

/// The Remove question's button: it says so when uncommitted changes go too.
pub fn remove_button(counts: &Counts) -> &'static str {
    if counts.uncommitted > 0 {
        "Remove and lose changes"
    } else {
        "Remove"
    }
}

/// How a menu item is offered.
#[derive(Debug, Clone, PartialEq)]
pub enum Offer {
    Hidden,
    Enabled(String),
    /// Shown greyed, with why on hover.
    Disabled(String, &'static str),
}

/// The Merge item of a branch folder: shown when its branch has commits the project
/// folder's branch (`target`) lacks, or while that isn't counted yet.
pub fn merge_offer(folder: &BranchFolder, counts: Option<&Counts>, target: Option<&str>) -> Offer {
    if folder.gone || folder.branch.is_none() || counts.is_some_and(|c| c.ahead == 0) {
        return Offer::Hidden;
    }
    match target {
        Some(target) if !counts.is_some_and(|c| c.project_detached) => {
            Offer::Enabled(format!("Merge into {target}…"))
        }
        _ => Offer::Disabled("Merge…".to_owned(), "The project folder isn't on a branch."),
    }
}

/// What a branch folder's buttons and menu items need.
pub struct FolderMenu {
    /// Project id.
    pub project: String,
    pub folder: BranchFolder,
    pub merge: Offer,
    /// Sessions and terminals running in the folder (Remove waits for them).
    pub running: usize,
    /// Files in the folder with unsaved changes in Blaze (Remove waits for them too).
    pub unsaved: usize,
}

/// Why Remove is greyed, if it is: running sessions first, then unsaved files.
pub fn folder_remove_block(menu: &FolderMenu) -> Option<&'static str> {
    if menu.running > 0 {
        Some("Stop it first")
    } else if menu.unsaved > 0 {
        Some("Save or close its unsaved files first")
    } else {
        None
    }
}

/// "New session here", "Merge into main…" and `remove` ("Remove…" or "Remove folder…"),
/// as buttons or menu items. Returns true when one was clicked.
pub fn folder_buttons(
    ui: &mut Ui,
    menu: &FolderMenu,
    remove: &str,
    actions: &mut Vec<Action>,
) -> bool {
    let mut clicked = false;
    let ask = |folder: &BranchFolder| (menu.project.clone(), folder.path.clone());
    if !menu.folder.gone
        && ui
            .button("New session here")
            .on_hover_text("A new Claude session in this branch's folder")
            .clicked()
    {
        let (project, folder) = ask(&menu.folder);
        actions.push(Action::NewSessionIn { project, folder });
        clicked = true;
    }
    let merge = match &menu.merge {
        Offer::Hidden => None,
        Offer::Enabled(text) => Some(ui.button(text)),
        Offer::Disabled(text, why) => Some(
            ui.add_enabled(false, Button::new(text.as_str()))
                .on_disabled_hover_text(*why),
        ),
    };
    if merge.is_some_and(|m| m.clicked()) {
        let (project, folder) = ask(&menu.folder);
        actions.push(Action::AskMerge { project, folder });
        clicked = true;
    }
    let block = folder_remove_block(menu);
    if ui
        .add_enabled(block.is_none(), Button::new(remove))
        .on_disabled_hover_text(block.unwrap_or_default())
        .clicked()
    {
        let (project, folder) = ask(&menu.folder);
        actions.push(Action::AskRemove { project, folder });
        clicked = true;
    }
    clicked
}

/// The "New session on its own branch" dialog.
pub struct NewBranch {
    /// Project id.
    pub project: String,
    pub name: String,
    /// Where the branch would start; None until the check is back.
    pub start: Option<Result<StartPoint, String>>,
    /// The branch and folder are being made.
    pub busy: bool,
    /// git's message when making them failed.
    pub error: Option<String>,
    /// Put the keyboard in the name field on the next frame.
    pub focus_name: bool,
}

impl NewBranch {
    pub fn new(project: String) -> Self {
        Self {
            project,
            name: String::new(),
            start: None,
            busy: false,
            error: None,
            focus_name: true,
        }
    }

    /// Start session can be clicked.
    pub fn ready(&self) -> bool {
        !self.busy
            && valid_branch_name(self.name.trim()).is_ok()
            && matches!(self.start, Some(Ok(_)))
    }
}

/// The dialog's lines about the start point: (text, is a warning).
pub fn start_lines(project_name: &str, start: &StartPoint) -> Vec<(String, bool)> {
    let mut lines = vec![(
        match &start.branch {
            Some(branch) => format!(
                "Starts from {branch} in {project_name}, at its last commit ({})",
                start.commit
            ),
            None => format!(
                "Starts from {project_name}'s current commit ({})",
                start.commit
            ),
        },
        false,
    )];
    match start.uncommitted {
        0 => {}
        1 => lines.push((
            format!(
                "1 uncommitted change in {project_name} stays there; the new branch won't have it."
            ),
            true,
        )),
        n => lines.push((
            format!(
                "{n} uncommitted changes in {project_name} stay there; the new branch won't have them."
            ),
            true,
        )),
    }
    if !start.has_include {
        lines.push((
            "Ignored files like .env aren't copied. List the ones you need in .worktreeinclude."
                .to_owned(),
            false,
        ));
    }
    lines
}

/// Draws the "New session on its own branch" dialog while it is open.
pub fn show_new_branch(app: &mut App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let Some(project) = app
        .new_branch
        .as_ref()
        .and_then(|d| app.cfg.project(&d.project))
        .cloned()
    else {
        return;
    };
    let home = app.home.clone();
    let Some(dialog) = app.new_branch.as_mut() else {
        return;
    };
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(22)
        .shadow(ctx.global_style().visuals.window_shadow);
    let modal = Modal::new(Id::unique("new-branch"))
        .backdrop_color(t.backdrop)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("New session on its own branch")
                        .font(strong_font(18.0))
                        .color(t.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if close_button(ui).clicked() {
                        actions.push(Action::CloseNewBranch);
                    }
                });
            });
            ui.add_space(16.0);
            field_label(ui, "Branch name");
            let field = text_field(
                ui,
                &mut dialog.name,
                mono_font(MONO_SIZE),
                WIDTH,
                "fix-login",
            );
            if dialog.focus_name {
                field.request_focus();
                dialog.focus_name = false;
            }
            let name = dialog.name.trim().to_owned();
            if !name.is_empty()
                && let Err(why) = valid_branch_name(&name)
            {
                ui.add_space(4.0);
                ui.label(RichText::new(why).size(SMALL_SIZE).color(t.error));
            }
            ui.add_space(12.0);
            match &dialog.start {
                None => {
                    ui.label(RichText::new("Checking the project…").color(t.text_faint));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(t.error));
                }
                Some(Ok(start)) => {
                    for (i, (text, warn)) in start_lines(&project.name, start).iter().enumerate() {
                        if i > 0 {
                            ui.add_space(6.0);
                        }
                        let (text, color, size) = match (i, warn) {
                            (0, _) => (text.clone(), t.text_secondary, UI_SIZE),
                            (_, true) => (format!("! {text}"), t.needs_you, SMALL_SIZE),
                            _ => (text.clone(), t.text_faint, SMALL_SIZE),
                        };
                        ui.add(
                            egui::Label::new(RichText::new(text).size(size).color(color)).wrap(),
                        );
                    }
                }
            }
            if valid_branch_name(&name).is_ok()
                && let Some(folder) = folder_for(&project.path, &name)
            {
                ui.add_space(12.0);
                field_label(ui, "Folder");
                ui.label(
                    RichText::new(display_path(&folder, home.as_deref()))
                        .font(mono_font(MONO_SIZE))
                        .color(t.text_secondary),
                );
            }
            if let Some(error) = &dialog.error {
                ui.add_space(10.0);
                ui.add(egui::Label::new(RichText::new(error).color(t.error)).wrap());
            }
            ui.add_space(16.0);
            footer(ui, dialog, actions);
        });
    if modal.should_close() {
        actions.push(Action::CloseNewBranch);
    }
}

fn field_label(ui: &mut Ui, text: &str) {
    let t = colors(ui);
    ui.label(
        RichText::new(text)
            .font(strong_font(12.5))
            .color(t.text_secondary),
    );
    ui.add_space(2.0);
}

fn footer(ui: &mut Ui, dialog: &NewBranch, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let ready = dialog.ready();
    let mut submit = false;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let label = if dialog.busy {
            "Starting…"
        } else {
            "Start session"
        };
        let start = Button::new(
            RichText::new(label)
                .font(strong_font(UI_SIZE))
                .color(t.on_accent),
        )
        .fill(t.accent)
        .corner_radius(RADIUS)
        .min_size(vec2(120.0, 34.0));
        if ui.add_enabled(ready, start).clicked() {
            submit = true;
        }
        if text_button(ui, "Cancel", t.text_secondary).clicked() {
            actions.push(Action::CloseNewBranch);
        }
    });
    if ready && ui.input(|i| i.key_pressed(Key::Enter)) {
        submit = true;
    }
    if submit {
        actions.push(Action::StartBranch {
            project: dialog.project.clone(),
            branch: dialog.name.trim().to_owned(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn start(uncommitted: usize, has_include: bool) -> StartPoint {
        StartPoint {
            branch: Some("main".into()),
            commit: "a1b2c3d Add cart page".into(),
            uncommitted,
            has_include,
        }
    }

    fn fix_login(gone: bool) -> BranchFolder {
        BranchFolder {
            path: PathBuf::from("/w/shop-app.worktrees/fix-login"),
            branch: Some("fix-login".into()),
            locked: false,
            gone,
        }
    }

    #[test]
    fn the_merge_question_warns_about_uncommitted_work_and_claude() {
        let c = Counts {
            ahead: 3,
            uncommitted: 2,
            merged: false,
            project_detached: false,
        };
        let (t, warnings) = merge_text("fix-login", "main", "shop-app", &c, true, 0);
        assert_eq!(
            t,
            "Its 3 commits go into main in shop-app (git merge fix-login)."
        );
        // The warnings show red, each after a "!".
        assert_eq!(
            warnings,
            [
                "2 uncommitted changes in fix-login won't be included. Commit them first to include them.",
                "Claude is working in shop-app's own folder; the merge changes files under it.",
            ]
        );
        let one = Counts {
            ahead: 1,
            ..Default::default()
        };
        let (t, warnings) = merge_text("fix-login", "main", "shop-app", &one, false, 0);
        assert!(t.starts_with("Its 1 commit goes into main in shop-app (git merge fix-login)."));
        assert!(warnings.is_empty());
    }

    #[test]
    fn the_remove_question_says_what_goes() {
        let path = r"~\Work\shop-app.worktrees\fix-login";
        let merged = Counts {
            merged: true,
            ..Default::default()
        };
        let (t, warnings) = remove_text(&fix_login(false), path, 2, &merged);
        assert!(warnings.is_empty());
        assert!(t.starts_with(&format!(
            "Deletes {path}. Its 2 sessions leave Blaze's list (their history stays in Claude's files)."
        )), "{t}");
        assert!(t.contains("The branch fix-login is merged, so it is deleted too."));
        assert!(t.contains("Ignored files in the folder (like .env) are deleted too."));
        assert!(!t.contains("will be lost"));
        assert_eq!(remove_button(&merged), "Remove");

        let work = Counts {
            ahead: 3,
            uncommitted: 2,
            merged: false,
            project_detached: false,
        };
        let (t, warnings) = remove_text(&fix_login(false), path, 0, &work);
        assert!(t.starts_with(&format!("Deletes {path}.\n")), "{t}");
        assert!(t.contains("The branch fix-login keeps its 3 commits. Only the folder goes."));
        assert!(!t.contains("will be lost"));
        assert_eq!(warnings, ["2 uncommitted changes will be lost."]);
        assert_eq!(remove_button(&work), "Remove and lose changes");

        let (t, _) = remove_text(&fix_login(true), path, 0, &merged);
        assert!(t.starts_with("The folder is already gone. Blaze tidies git's record of it."));
        assert!(t.contains("is merged, so it is deleted too."));
        assert!(!t.contains("Ignored files"));

        let detached = BranchFolder {
            branch: None,
            ..fix_login(false)
        };
        assert!(
            !remove_text(&detached, path, 0, &merged)
                .0
                .contains("branch")
        );
    }

    /// A detached project folder: git_branch gives its short commit, never None.
    #[test]
    fn nothing_merges_into_a_detached_project_folder() {
        let detached = Counts {
            ahead: 3,
            project_detached: true,
            ..Default::default()
        };
        assert_eq!(
            merge_offer(&fix_login(false), Some(&detached), Some("a1b2c3d")),
            Offer::Disabled("Merge…".into(), "The project folder isn't on a branch.")
        );
        assert_eq!(
            folder_line(1, Some(&detached), Some("a1b2c3d"), false),
            "1 session · 3 commits not in the project folder"
        );
    }

    #[test]
    fn a_folder_row_says_what_is_in_it() {
        let c = Counts {
            ahead: 3,
            uncommitted: 2,
            merged: false,
            project_detached: false,
        };
        assert_eq!(
            folder_line(2, Some(&c), Some("main"), false),
            "2 sessions · 3 commits not in main · 2 uncommitted"
        );
        let nothing = Counts {
            merged: true,
            ..Default::default()
        };
        assert_eq!(
            folder_line(0, Some(&nothing), Some("main"), false),
            "no sessions · nothing new"
        );
        let one = Counts {
            ahead: 1,
            ..Default::default()
        };
        assert_eq!(
            folder_line(1, Some(&one), Some("main"), false),
            "1 session · 1 commit not in main"
        );
        assert_eq!(folder_line(2, None, Some("main"), false), "2 sessions");
        assert_eq!(folder_line(2, None, Some("main"), true), "folder is gone");
    }

    #[test]
    fn merge_is_offered_only_when_there_is_something_to_merge() {
        let folder = BranchFolder {
            path: PathBuf::from("/w/shop-app.worktrees/fix-login"),
            branch: Some("fix-login".into()),
            locked: false,
            gone: false,
        };
        let ahead = Counts {
            ahead: 3,
            ..Default::default()
        };
        assert_eq!(
            merge_offer(&folder, Some(&ahead), Some("main")),
            Offer::Enabled("Merge into main…".into())
        );
        assert_eq!(
            merge_offer(&folder, Some(&Counts::default()), Some("main")),
            Offer::Hidden
        );
        assert_eq!(
            merge_offer(&folder, Some(&ahead), None),
            Offer::Disabled("Merge…".into(), "The project folder isn't on a branch.")
        );
        let detached = BranchFolder {
            branch: None,
            ..folder.clone()
        };
        assert_eq!(
            merge_offer(&detached, Some(&ahead), Some("main")),
            Offer::Hidden
        );
        assert_eq!(
            merge_offer(&folder, None, Some("main")),
            Offer::Enabled("Merge into main…".into())
        );
    }

    #[test]
    fn the_dialog_says_where_the_branch_starts() {
        let lines = start_lines("shop-app", &start(3, false));
        assert_eq!(
            lines[0],
            (
                "Starts from main in shop-app, at its last commit (a1b2c3d Add cart page)".into(),
                false
            )
        );
        assert_eq!(
            lines[1],
            (
                "3 uncommitted changes in shop-app stay there; the new branch won't have them."
                    .into(),
                true
            )
        );
        assert_eq!(
            lines[2].0,
            "Ignored files like .env aren't copied. List the ones you need in .worktreeinclude."
        );
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn a_clean_project_with_worktreeinclude_gets_one_line() {
        assert_eq!(start_lines("shop-app", &start(0, true)).len(), 1);
    }

    #[test]
    fn one_uncommitted_change_is_singular() {
        let lines = start_lines("shop-app", &start(1, true));
        assert_eq!(
            lines[1].0,
            "1 uncommitted change in shop-app stays there; the new branch won't have it."
        );
    }

    #[test]
    fn a_detached_project_folder_starts_from_its_commit() {
        let detached = StartPoint {
            branch: None,
            ..start(0, true)
        };
        assert_eq!(
            start_lines("shop-app", &detached)[0].0,
            "Starts from shop-app's current commit (a1b2c3d Add cart page)"
        );
    }

    #[test]
    fn a_branch_folder_with_unsaved_files_cant_be_removed() {
        let menu = |running, unsaved| FolderMenu {
            project: "p1".into(),
            folder: fix_login(false),
            merge: Offer::Hidden,
            running,
            unsaved,
        };
        assert_eq!(
            folder_remove_block(&menu(0, 1)),
            Some("Save or close its unsaved files first")
        );
        assert_eq!(folder_remove_block(&menu(1, 1)), Some("Stop it first"));
        assert_eq!(folder_remove_block(&menu(0, 0)), None);
        let (ctx, _font) = crate::testutil::ready_ctx();
        let mut actions = Vec::new();
        let draw = |ui: &mut egui::Ui, actions: &mut Vec<Action>| {
            folder_buttons(ui, &menu(0, 1), "Remove…", actions);
        };
        let shapes = crate::testutil::frame_at(&ctx, 1.0, vec![], |ui| draw(ui, &mut actions));
        let at = crate::testutil::text_center(&shapes, "Remove…").unwrap();
        crate::testutil::click(&ctx, at, |ui| draw(ui, &mut actions));
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a, Action::AskRemove { .. })),
            "{actions:?}"
        );
    }

    #[test]
    fn merge_warns_about_unsaved_files() {
        let c = Counts {
            ahead: 1,
            ..Default::default()
        };
        let (_, warnings) = merge_text("fix-login", "main", "shop-app", &c, false, 1);
        assert_eq!(
            warnings,
            [
                "1 file in this folder has unsaved changes in Blaze. Merge uses what's saved on disk."
            ]
        );
        let (_, warnings) = merge_text("fix-login", "main", "shop-app", &c, false, 2);
        assert_eq!(
            warnings,
            [
                "2 files in this folder have unsaved changes in Blaze. Merge uses what's saved on disk."
            ]
        );
    }
}
