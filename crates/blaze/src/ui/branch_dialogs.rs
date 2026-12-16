//! The branch-folder dialogs: "New session on its own branch", and the Merge and Remove
//! questions.

use egui::{Align, Button, Frame, Id, Key, Layout, Modal, RichText, Stroke, Ui, vec2};

use crate::app::{Action, App};
use crate::git::worktree::{StartPoint, folder_for, valid_branch_name};
use crate::project_info::display_path;
use crate::theme::*;
use crate::ui::widgets::*;

const WIDTH: f32 = 440.0;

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

    fn start(uncommitted: usize, has_include: bool) -> StartPoint {
        StartPoint {
            branch: Some("main".into()),
            commit: "a1b2c3d Add cart page".into(),
            uncommitted,
            has_include,
        }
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
}
