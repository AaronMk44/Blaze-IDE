//! "Where should this session run?": asked before a session starts, when it could run on
//! Claude or on a local model (see `engine::must_ask`).
//!
//! Nothing is chosen for you. No button has the keyboard and Enter does nothing; C picks
//! Claude, L picks the local model, and Esc or a click outside starts nothing.

use egui::{
    Align, CursorIcon, Frame, Id, Key, Label, Layout, Margin, Modal, RichText, Sense, Stroke,
    StrokeKind, Ui,
};

use crate::app::{Action, App};
use crate::engine::{Engine, LastRun, LocalTarget, StartPrompt};
use crate::launch::LaunchMode;
use crate::theme::*;
use crate::ui::widgets::*;

const WIDTH: f32 = 440.0;

/// "Resume “Fix the login bug”".
pub fn heading(mode: LaunchMode, title: Option<&str>) -> String {
    let verb = match mode {
        LaunchMode::New => return "New session".to_owned(),
        LaunchMode::Resume => "Resume",
        LaunchMode::Fork => "Fork",
    };
    match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) => format!("{verb} “{title}”"),
        None => format!("{verb} session"),
    }
}

/// What the session ran on before, when its file says.
pub fn last_text(last: &LastRun) -> Option<String> {
    match last {
        LastRun::Claude => Some("It last ran on Claude.".to_owned()),
        LastRun::Other(model) => Some(format!("It last ran on the local model {model}.")),
        LastRun::Unknown => None,
    }
}

pub fn claude_text(mode: LaunchMode) -> &'static str {
    match mode {
        LaunchMode::New => "Runs on Anthropic's servers, with your Claude sign-in.",
        LaunchMode::Resume | LaunchMode::Fork => {
            "Runs on Anthropic's servers, with your Claude sign-in. The conversation so far is sent there."
        }
    }
}

pub fn local_text(target: &LocalTarget) -> String {
    let mut text = if target.on_this_computer() {
        format!(
            "Runs on this computer ({}). Nothing is sent to Anthropic.",
            target.url
        )
    } else {
        format!(
            "Runs on the model server at {}. Nothing is sent to Anthropic.",
            target.url
        )
    };
    if target.hands_off {
        text.push_str(
            " Asks fewer questions: edits and commands inside the project run without asking.",
        );
    }
    text
}

/// Said in the warning colour when Claude would be given a conversation that has only
/// been on a local model.
pub fn warning(mode: LaunchMode, last: &LastRun) -> Option<&'static str> {
    match (mode, last) {
        (LaunchMode::Resume | LaunchMode::Fork, LastRun::Other(_)) => Some(
            "This session ran on a local model. Choosing Claude sends its whole conversation to Anthropic.",
        ),
        _ => None,
    }
}

pub fn show(app: &mut App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let Some(prompt) = app.start_prompt.as_ref() else {
        return;
    };
    let local = app.cfg.local_model.target();
    draw(ctx, prompt, local.as_ref(), actions);
}

/// The dialog for `prompt`, with the local model set up now (if any).
fn draw(
    ctx: &egui::Context,
    prompt: &StartPrompt,
    local: Option<&LocalTarget>,
    actions: &mut Vec<Action>,
) {
    let mode = prompt.launch.mode;
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(22)
        .shadow(ctx.global_style().visuals.window_shadow);
    let mut answer = None;
    let modal = Modal::new(Id::unique("start-prompt"))
        .backdrop_color(t.backdrop)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.horizontal(|ui| {
                // A long session title is cut to leave room for the close button.
                let text = heading(mode, prompt.title.as_deref());
                let width = ui.available_width() - 34.0;
                let galley = one_line(ui, &text, strong_font(18.0), t.text, width);
                ui.add(Label::new(galley).selectable(false));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if close_button(ui).clicked() {
                        actions.push(Action::CancelStart);
                    }
                });
            });
            ui.add_space(6.0);
            let question = match last_text(&prompt.last) {
                Some(last) => format!("{last} Where should it run now?"),
                None => "Where should it run?".to_owned(),
            };
            ui.add(Label::new(RichText::new(question).color(t.text_muted)).wrap());
            ui.add_space(14.0);

            if choice(ui, "claude", "Claude", claude_text(mode), true) {
                answer = Some(Engine::Claude);
            }
            ui.add_space(8.0);
            match local {
                Some(target) => {
                    let title = format!("Local model · {}", target.model);
                    if choice(ui, "local", &title, &local_text(target), true) {
                        answer = Some(Engine::Local);
                    }
                }
                None => {
                    choice(
                        ui,
                        "local",
                        "Local model",
                        "None is set up. Choose Local model settings below to add one.",
                        false,
                    );
                }
            }
            if let Some(text) = warning(mode, &prompt.last) {
                ui.add_space(12.0);
                ui.add(Label::new(RichText::new(text).color(t.needs_you)).wrap());
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if text_button(ui, "Local model settings…", t.text_secondary).clicked() {
                    actions.push(Action::OpenLocalModel);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if outlined_button(ui, "Cancel").clicked() {
                        actions.push(Action::CancelStart);
                    }
                });
            });
        });
    // The keys work only for what is on offer.
    let key = |k| ctx.input(|i| i.key_pressed(k) && i.modifiers.is_none());
    if answer.is_none() && key(Key::C) {
        answer = Some(Engine::Claude);
    }
    if answer.is_none() && local.is_some() && key(Key::L) {
        answer = Some(Engine::Local);
    }
    match answer {
        Some(engine) => actions.push(Action::StartOn(engine)),
        None if modal.should_close() => actions.push(Action::CancelStart),
        None => {}
    }
}

/// One place a session can run: a name, a line on what choosing it means, and the whole
/// box is the button. Returns whether it was clicked.
fn choice(ui: &mut Ui, id: &str, title: &str, text: &str, enabled: bool) -> bool {
    let t = colors(ui);
    let title_color = if enabled { t.text } else { t.text_faint };
    let boxed = Frame::new()
        .fill(t.bg_input)
        .stroke(Stroke::new(1.0, t.border_input))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                Label::new(
                    RichText::new(title)
                        .font(strong_font(14.0))
                        .color(title_color),
                )
                .selectable(false),
            );
            ui.add_space(2.0);
            ui.add(
                Label::new(RichText::new(text).size(12.0).color(t.text_muted))
                    .selectable(false)
                    .wrap(),
            );
        });
    if !enabled {
        return false;
    }
    let rect = boxed.response.rect;
    let response = ui
        .interact(rect, ui.scope_id().with(("start-on", id)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if response.hovered() {
        ui.painter()
            .rect_stroke(rect, RADIUS, Stroke::new(1.5, t.accent), StrokeKind::Inside);
    }
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::Launch;

    /// Every text the dialog draws for a resume of a session that last ran on `last`.
    fn resume_texts(last: LastRun, local: Option<&LocalTarget>) -> (Vec<String>, Vec<Action>) {
        let prompt = StartPrompt {
            project: "p".into(),
            launch: Launch::resume("7f3a91c2-1111-4222-8333-444455556666"),
            title: Some("Fix the login bug".into()),
            last,
        };
        let mut actions = Vec::new();
        let shapes = crate::testutil::shapes_on_frame(3, egui::ThemePreference::Dark, |ui| {
            draw(ui.ctx(), &prompt, local, &mut actions);
        });
        let mut texts = Vec::new();
        fn collect(shapes: &[egui::Shape], out: &mut Vec<String>) {
            for shape in shapes {
                match shape {
                    egui::Shape::Vec(inner) => collect(inner, out),
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    _ => {}
                }
            }
        }
        collect(&shapes, &mut texts);
        (texts, actions)
    }

    fn has(texts: &[String], part: &str) -> bool {
        texts.iter().any(|t| t.contains(part))
    }

    #[test]
    fn the_dialog_offers_both_and_starts_neither() {
        let target = LocalTarget {
            url: "http://127.0.0.1:11434".into(),
            model: "flint-1.1".into(),
            hands_off: false,
            context: None,
        };
        let (texts, actions) = resume_texts(LastRun::Other("flint-1.1".into()), Some(&target));
        assert!(has(&texts, "Resume “Fix the login bug”"), "{texts:?}");
        assert!(
            has(&texts, "It last ran on the local model flint-1.1."),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t == "Claude"), "{texts:?}");
        assert!(has(&texts, "Local model · flint-1.1"), "{texts:?}");
        assert!(
            has(&texts, "sends its whole conversation to Anthropic"),
            "{texts:?}"
        );
        // Drawing it answers nothing: only a click or a key does.
        assert!(actions.is_empty(), "nothing may start by itself");
    }

    #[test]
    fn without_a_local_model_the_dialog_says_none_is_set_up() {
        let (texts, actions) = resume_texts(LastRun::Other("flint-1.1".into()), None);
        assert!(has(&texts, "None is set up"), "{texts:?}");
        assert!(has(&texts, "Local model settings"), "{texts:?}");
        assert!(actions.is_empty());
    }

    #[test]
    fn heading_names_the_session() {
        assert_eq!(heading(LaunchMode::New, Some("ignored")), "New session");
        assert_eq!(
            heading(LaunchMode::Resume, Some("Fix the login bug")),
            "Resume “Fix the login bug”"
        );
        assert_eq!(heading(LaunchMode::Fork, Some("  ")), "Fork session");
        assert_eq!(heading(LaunchMode::Resume, None), "Resume session");
    }

    #[test]
    fn resuming_on_claude_says_the_conversation_is_sent() {
        assert!(!claude_text(LaunchMode::New).contains("conversation"));
        assert!(claude_text(LaunchMode::Resume).contains("conversation so far is sent"));
        assert!(claude_text(LaunchMode::Fork).contains("conversation so far is sent"));
    }

    #[test]
    fn a_local_session_going_to_claude_is_warned_about() {
        let local = LastRun::Other("flint-1.1".into());
        assert!(warning(LaunchMode::Resume, &local).is_some());
        assert!(warning(LaunchMode::Fork, &local).is_some());
        assert!(warning(LaunchMode::New, &local).is_none());
        assert!(warning(LaunchMode::Resume, &LastRun::Claude).is_none());
        assert!(warning(LaunchMode::Resume, &LastRun::Unknown).is_none());
    }

    #[test]
    fn last_text_names_the_local_model() {
        assert_eq!(
            last_text(&LastRun::Other("flint-1.1".into())).unwrap(),
            "It last ran on the local model flint-1.1."
        );
        assert!(last_text(&LastRun::Unknown).is_none());
    }

    #[test]
    fn local_text_says_where_the_server_is() {
        let at = |url: &str| LocalTarget {
            url: url.into(),
            model: "m".into(),
            hands_off: false,
            context: None,
        };
        assert!(!local_text(&at("http://127.0.0.1:11434")).contains("fewer questions"));
        let mut quiet = at("http://127.0.0.1:11434");
        quiet.hands_off = true;
        assert!(local_text(&quiet).contains("Asks fewer questions"));
        assert!(local_text(&at("http://127.0.0.1:11434")).starts_with("Runs on this computer"));
        assert!(
            local_text(&at("http://192.168.0.108:11434"))
                .starts_with("Runs on the model server at http://192.168.0.108:11434")
        );
    }
}
