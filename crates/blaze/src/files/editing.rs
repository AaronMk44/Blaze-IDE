//! One file being edited in Blaze: its text, whether it's saved, and what happened on disk
//! since Blaze read it. No drawing here (see `ui::editor`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::edit_text::{
    CantEdit, Expect, ForEdit, LineEnding, SaveError, decode, encode, indent_unit, raw_text_file,
};
use super::highlight::Span;
use super::load::TextFile;

/// Colors are worked out again once typing has stopped this long.
pub const RECOLOR_PAUSE: Duration = Duration::from_millis(300);

/// The disk compared with what Blaze last read or wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskState {
    Same,
    /// Changed by Claude or another program while there were unsaved edits.
    Changed,
    Deleted,
}

/// What happens once a save succeeds (or the owner says "Don't save").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum After {
    #[default]
    Stay,
    /// Stop editing.
    Done,
    /// Close the tab.
    Close,
}

/// A question the editor is asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// "Save changes to main.rs?" before stopping editing or closing the tab.
    SaveChanges(After),
    /// The disk changed since Blaze read it: overwrite it?
    Overwrite,
}

/// What a fresh read of the disk meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskOutcome {
    /// It holds what Blaze read or wrote (Blaze's own save, or no real change).
    Nothing,
    /// There were no unsaved edits: the editor took the new text.
    Reloaded,
    /// There were unsaved edits: the bar asks what to do.
    Conflict,
    Deleted,
    /// No unsaved edits, and the new contents can't be edited (binary, too large).
    Unreadable,
}

/// What's on disk now, when it differs from what Blaze read or wrote.
enum Theirs {
    Text(ForEdit),
    Gone,
    Unreadable,
}

pub struct Editing {
    /// The text being edited, lines ending in `\n`.
    pub text: String,
    pub ending: LineEnding,
    pub bom: bool,
    pub mixed: bool,
    pub read_only: bool,
    /// What Tab inserts.
    pub indent: String,
    pub disk: DiskState,
    pub save_error: Option<String>,
    pub ask: Option<Ask>,
    /// What to do once the save under way succeeds.
    pub after_save: After,
    /// Put the cursor at the start of this line (1-based) and show it.
    pub goto: Option<u32>,
    /// The text was replaced (a reload, Load theirs): put the cursor at the start of this
    /// line, leaving the view and the keyboard where they are.
    pub keep_line: Option<u32>,
    /// Give the editor the keyboard on the next frame.
    pub focus: bool,
    /// The cursor's line (1-based), kept up to date by the view.
    pub cursor_line: u32,
    /// Colors per line. After an edit the old ones stay until new ones arrive.
    pub spans: Option<Arc<Vec<Vec<Span>>>>,
    /// The view has set this session up (fresh cursor, undo sized for the file).
    pub view_ready: bool,
    /// Grows with every change to `text`.
    pub generation: u64,
    /// The text as last read or saved.
    saved: String,
    /// What the disk should hold for a save to go ahead without asking.
    base: Expect,
    theirs: Option<Theirs>,
    /// The text being saved, while a save runs.
    saving: Option<String>,
    edited_at: Option<Instant>,
    /// The generation last sent for coloring.
    colored: Option<u64>,
    /// The generation `spans` were worked out for.
    spans_for: Option<u64>,
    lines: Option<(u64, Arc<TextFile>)>,
}

impl Editing {
    /// Start editing what was read, with the cursor on `line` (1-based) if given.
    pub fn new(read: ForEdit, line: Option<u32>) -> Self {
        let indent = indent_unit(&read.raw.text);
        Self {
            saved: read.raw.text.clone(),
            text: read.raw.text,
            ending: read.raw.ending,
            bom: read.raw.bom,
            mixed: read.raw.mixed,
            read_only: read.read_only,
            indent,
            disk: DiskState::Same,
            save_error: None,
            ask: None,
            after_save: After::Stay,
            goto: line,
            focus: true,
            cursor_line: 1,
            spans: None,
            view_ready: false,
            generation: 0,
            base: Expect::Same(read.bytes),
            theirs: None,
            keep_line: None,
            saving: None,
            edited_at: None,
            colored: None,
            spans_for: None,
            lines: None,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.text != self.saved
    }

    pub fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    /// The text was changed (by typing): note it for the colors and the cached lines.
    pub fn edited(&mut self, now: Instant) {
        self.generation += 1;
        self.edited_at = Some(now);
    }

    /// The bytes to write and what the disk must hold. None while a save runs.
    pub fn save_job(&mut self) -> Option<(Vec<u8>, Expect)> {
        let expect = if self.disk == DiskState::Deleted {
            Expect::Missing
        } else {
            self.base.clone()
        };
        self.start_save(expect)
    }

    /// The owner chose Overwrite: save whatever the disk holds.
    pub fn overwrite_job(&mut self) -> Option<(Vec<u8>, Expect)> {
        self.ask = None;
        self.start_save(Expect::Anything)
    }

    fn start_save(&mut self, expect: Expect) -> Option<(Vec<u8>, Expect)> {
        if self.saving.is_some() {
            return None;
        }
        self.saving = Some(self.text.clone());
        self.save_error = None;
        Some((encode(&self.text, self.ending, self.bom), expect))
    }

    /// A save finished. Ok holds the bytes written. Returns what to do next when it worked.
    pub fn saved(&mut self, result: Result<Vec<u8>, SaveError>) -> Option<After> {
        let text = self.saving.take();
        match result {
            Ok(bytes) => {
                self.saved = text.unwrap_or_else(|| self.text.clone());
                self.base = Expect::Same(bytes);
                self.theirs = None;
                self.disk = DiskState::Same;
                self.save_error = None;
                Some(std::mem::take(&mut self.after_save))
            }
            Err(SaveError::Changed(current)) => {
                let theirs = match current {
                    None => Theirs::Gone,
                    Some(bytes) => match decode(&bytes) {
                        Ok(raw) => Theirs::Text(ForEdit {
                            raw,
                            bytes,
                            read_only: self.read_only,
                        }),
                        Err(_) => Theirs::Unreadable,
                    },
                };
                self.disk = match theirs {
                    Theirs::Gone => DiskState::Deleted,
                    _ => DiskState::Changed,
                };
                self.theirs = Some(theirs);
                self.ask = Some(Ask::Overwrite);
                None
            }
            Err(SaveError::Failed(reason)) => {
                self.save_error = Some(format!("Couldn't save: {reason}"));
                self.after_save = After::Stay;
                None
            }
        }
    }

    /// The disk was read again after a change on it.
    pub fn disk_read(&mut self, read: Result<ForEdit, CantEdit>) -> DiskOutcome {
        match read {
            Ok(read) => {
                if self.base == Expect::Same(read.bytes.clone()) {
                    // Back to what Blaze knows (a change undone): no bar.
                    self.back_to_base();
                    DiskOutcome::Nothing
                } else if !self.is_dirty() {
                    self.take(read);
                    // Undo starts again: Ctrl+Z mustn't quietly take back their change.
                    self.view_ready = false;
                    DiskOutcome::Reloaded
                } else {
                    self.theirs = Some(Theirs::Text(read));
                    self.disk = DiskState::Changed;
                    DiskOutcome::Conflict
                }
            }
            Err(CantEdit::Missing) => {
                if self.base == Expect::Missing {
                    self.back_to_base();
                    return DiskOutcome::Nothing;
                }
                self.theirs = Some(Theirs::Gone);
                self.disk = DiskState::Deleted;
                DiskOutcome::Deleted
            }
            // A read that failed (another program has the file open) says nothing about
            // what's on disk: the next change reads again, and a save checks first.
            Err(CantEdit::Error(_)) => DiskOutcome::Nothing,
            Err(_) if !self.is_dirty() => DiskOutcome::Unreadable,
            // Keep mine was already chosen over a version Blaze can't read.
            Err(_) if self.base == Expect::Anything => DiskOutcome::Nothing,
            Err(_) => {
                self.theirs = Some(Theirs::Unreadable);
                self.disk = DiskState::Changed;
                DiskOutcome::Conflict
            }
        }
    }

    /// The disk holds what Blaze last read or saved again: drop the changed or deleted bar.
    fn back_to_base(&mut self) {
        self.theirs = None;
        self.disk = DiskState::Same;
    }

    /// Replace the text with what's on disk, keeping the cursor's line.
    fn take(&mut self, read: ForEdit) {
        self.text = read.raw.text;
        self.saved = self.text.clone();
        self.ending = read.raw.ending;
        self.bom = read.raw.bom;
        self.mixed = read.raw.mixed;
        self.read_only = read.read_only;
        self.base = Expect::Same(read.bytes);
        self.theirs = None;
        self.disk = DiskState::Same;
        self.generation += 1;
        // Colored again at once: nobody is typing.
        self.edited_at = None;
        self.keep_line = Some(self.cursor_line);
    }

    /// "Load theirs": take the disk's text, dropping the unsaved edits. False when the disk
    /// has no text to take (deleted, or it can't be edited): stop editing instead.
    pub fn load_theirs(&mut self) -> bool {
        // Refused, it changes nothing.
        if matches!(self.theirs, Some(Theirs::Gone | Theirs::Unreadable)) {
            return false;
        }
        if let Some(Theirs::Text(read)) = self.theirs.take() {
            self.take(read);
        }
        true
    }

    /// "Keep mine": hide the bar; the next save overwrites what's on disk without asking.
    pub fn keep_mine(&mut self) {
        match self.theirs.take() {
            Some(Theirs::Text(read)) => self.base = Expect::Same(read.bytes),
            Some(Theirs::Gone) => self.base = Expect::Missing,
            Some(Theirs::Unreadable) => self.base = Expect::Anything,
            None => {}
        }
        self.disk = DiskState::Same;
    }

    /// The text to color now (and its generation): once per change, after a pause in typing.
    pub fn recolor(&mut self, now: Instant) -> Option<(u64, String)> {
        if self.colored == Some(self.generation) {
            return None;
        }
        if self.edited_at.is_some_and(|at| now < at + RECOLOR_PAUSE) {
            return None;
        }
        self.colored = Some(self.generation);
        Some((self.generation, self.text.clone()))
    }

    /// The text changed since it was last sent for coloring.
    pub fn wants_color(&self) -> bool {
        self.colored != Some(self.generation)
    }

    /// Colors for `generation` arrived. Older ones than those held are dropped.
    pub fn colored(&mut self, generation: u64, spans: Arc<Vec<Vec<Span>>>) {
        if self.spans_for.is_some_and(|held| held > generation) {
            return;
        }
        self.spans = Some(spans);
        self.spans_for = Some(generation);
    }

    /// The text as lines (tabs kept), for the find bar and the colors.
    pub fn lines(&mut self) -> Arc<TextFile> {
        if let Some((generation, lines)) = &self.lines
            && *generation == self.generation
        {
            return lines.clone();
        }
        let lines = Arc::new(raw_text_file(&self.text));
        self.lines = Some((self.generation, lines.clone()));
        lines
    }

    /// The edit bar's left text.
    pub fn status(&self) -> &'static str {
        if self.is_saving() {
            "Editing · saving…"
        } else if self.is_dirty() {
            "Editing · unsaved changes"
        } else {
            "Editing · saved"
        }
    }

    /// Notes for the edit bar: read-only on disk, mixed line endings.
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.read_only {
            notes.push("This file is read-only on disk. Saving will fail.".to_owned());
        }
        if self.mixed {
            let ending = match self.ending {
                LineEnding::CrLf => "CRLF",
                LineEnding::Lf => "LF",
            };
            notes.push(format!(
                "This file mixes line endings. Saving uses {ending} everywhere."
            ));
        }
        notes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::edit_text::decode;

    fn read(bytes: &[u8]) -> ForEdit {
        ForEdit {
            raw: decode(bytes).unwrap(),
            bytes: bytes.to_vec(),
            read_only: false,
        }
    }

    fn typed(ed: &mut Editing, s: &str) {
        ed.text.push_str(s);
        ed.edited(Instant::now());
    }

    fn conflict(disk: &[u8]) -> Editing {
        let mut ed = Editing::new(read(b"old"), None);
        typed(&mut ed, " mine");
        assert_eq!(ed.disk_read(Ok(read(disk))), DiskOutcome::Conflict);
        ed
    }

    #[test]
    fn a_new_editor_is_clean_and_goes_to_its_line() {
        let ed = Editing::new(read(b"a\nb"), Some(2));
        assert!(!ed.is_dirty() && ed.focus);
        assert_eq!((ed.goto, ed.status()), (Some(2), "Editing · saved"));
    }

    #[test]
    fn a_save_sends_the_files_own_format_and_expects_the_disk_as_read() {
        let mut ed = Editing::new(read(b"a\r\nb"), None);
        typed(&mut ed, "c");
        assert_eq!(ed.status(), "Editing · unsaved changes");
        assert_eq!(
            ed.save_job(),
            Some((b"a\r\nbc".to_vec(), Expect::Same(b"a\r\nb".to_vec())))
        );
        assert_eq!((ed.save_job(), ed.status()), (None, "Editing · saving…"));
        assert!(ed.is_saving());
    }

    #[test]
    fn one_edit_changes_only_its_own_bytes() {
        let disk = b"\xEF\xBB\xBF\tfn a() {}\r\n\tlet x = 1;\r\n}";
        let mut ed = Editing::new(read(disk), None);
        ed.text = ed.text.replace("x = 1", "x = 2");
        ed.edited(Instant::now());
        let (bytes, _) = ed.save_job().unwrap();
        assert_eq!(
            bytes,
            b"\xEF\xBB\xBF\tfn a() {}\r\n\tlet x = 2;\r\n}".to_vec()
        );
    }

    #[test]
    fn a_finished_save_makes_it_clean() {
        let mut ed = Editing::new(read(b"a"), None);
        typed(&mut ed, "b");
        let (bytes, _) = ed.save_job().unwrap();
        assert_eq!(ed.saved(Ok(bytes)), Some(After::Stay));
        assert!(!ed.is_dirty() && !ed.is_saving());
        assert_eq!(ed.status(), "Editing · saved");

        typed(&mut ed, "c");
        ed.after_save = After::Close;
        let (bytes, _) = ed.save_job().unwrap();
        assert_eq!(ed.saved(Ok(bytes)), Some(After::Close));
        assert_eq!(ed.after_save, After::Stay);
    }

    #[test]
    fn typing_during_a_save_stays_unsaved() {
        let mut ed = Editing::new(read(b"a"), None);
        typed(&mut ed, "b");
        let (bytes, _) = ed.save_job().unwrap();
        typed(&mut ed, "c");
        ed.saved(Ok(bytes));
        assert!(ed.is_dirty());
    }

    #[test]
    fn a_changed_disk_on_save_asks_to_overwrite() {
        let mut ed = Editing::new(read(b"a"), None);
        typed(&mut ed, "b");
        ed.save_job();
        let changed = SaveError::Changed(Some(b"theirs".to_vec()));
        assert_eq!(ed.saved(Err(changed)), None);
        assert_eq!(
            (ed.ask, ed.disk),
            (Some(Ask::Overwrite), DiskState::Changed)
        );
        assert!(!ed.is_saving());
        assert_eq!(ed.overwrite_job(), Some((b"ab".to_vec(), Expect::Anything)));
    }

    #[test]
    fn a_failed_save_keeps_the_edits_and_says_why() {
        let mut ed = Editing::new(read(b"a"), None);
        typed(&mut ed, "b");
        ed.after_save = After::Done;
        ed.save_job();
        let failed = SaveError::Failed("Access is denied.".into());
        assert_eq!(ed.saved(Err(failed)), None);
        assert_eq!(
            ed.save_error.as_deref(),
            Some("Couldn't save: Access is denied.")
        );
        assert!(ed.is_dirty());
        assert_eq!(ed.after_save, After::Stay);
    }

    #[test]
    fn our_own_save_coming_back_changes_nothing() {
        let mut ed = Editing::new(read(b"a"), None);
        typed(&mut ed, "x");
        let (bytes, _) = ed.save_job().unwrap();
        ed.saved(Ok(bytes));
        let generation = ed.generation;
        assert_eq!(ed.disk_read(Ok(read(b"ax"))), DiskOutcome::Nothing);
        assert_eq!((ed.text.as_str(), ed.generation), ("ax", generation));
    }

    #[test]
    fn a_disk_change_reloads_a_clean_editor() {
        let mut ed = Editing::new(read(b"a\nb\nc"), None);
        ed.cursor_line = 3;
        ed.goto = None;
        let generation = ed.generation;
        assert_eq!(ed.disk_read(Ok(read(b"new"))), DiskOutcome::Reloaded);
        assert_eq!((ed.text.as_str(), ed.keep_line), ("new", Some(3)));
        assert_eq!(ed.goto, None, "the view stays where it is");
        assert!(ed.generation > generation && !ed.is_dirty());
    }

    #[test]
    fn a_disk_change_with_unsaved_edits_shows_the_bar() {
        let ed = conflict(b"theirs");
        assert_eq!(
            (ed.disk, ed.text.as_str()),
            (DiskState::Changed, "old mine")
        );
    }

    #[test]
    fn load_theirs_takes_the_disk_text() {
        let mut ed = conflict(b"theirs");
        assert!(ed.load_theirs());
        assert_eq!((ed.text.as_str(), ed.disk), ("theirs", DiskState::Same));
        assert!(!ed.is_dirty());
    }

    #[test]
    fn keep_mine_saves_over_theirs_without_asking() {
        let mut ed = conflict(b"theirs");
        ed.keep_mine();
        assert_eq!(ed.disk, DiskState::Same);
        let (_, expect) = ed.save_job().unwrap();
        assert_eq!(expect, Expect::Same(b"theirs".to_vec()));
    }

    #[test]
    fn saving_over_an_undecided_change_asks() {
        let mut ed = conflict(b"theirs");
        let (_, expect) = ed.save_job().unwrap();
        assert_eq!(expect, Expect::Same(b"old".to_vec()));
    }

    #[test]
    fn a_deleted_file_saves_by_creating_it() {
        let mut ed = Editing::new(read(b"a"), None);
        assert_eq!(ed.disk_read(Err(CantEdit::Missing)), DiskOutcome::Deleted);
        assert_eq!(ed.disk, DiskState::Deleted);
        let (_, expect) = ed.save_job().unwrap();
        assert_eq!(expect, Expect::Missing);
    }

    #[test]
    fn a_save_that_finds_the_file_gone_says_deleted() {
        let mut ed = Editing::new(read(b"a"), None);
        typed(&mut ed, "b");
        ed.save_job();
        ed.saved(Err(SaveError::Changed(None)));
        assert_eq!(
            (ed.disk, ed.ask),
            (DiskState::Deleted, Some(Ask::Overwrite))
        );
    }

    #[test]
    fn a_change_that_goes_back_clears_the_bar() {
        // Claude changes the file, then reverts it (git checkout -- file).
        let mut ed = conflict(b"theirs");
        assert_eq!(ed.disk_read(Ok(read(b"old"))), DiskOutcome::Nothing);
        assert_eq!(ed.disk, DiskState::Same);
        let (_, expect) = ed.save_job().unwrap();
        assert_eq!(
            expect,
            Expect::Same(b"old".to_vec()),
            "no Overwrite question"
        );
        // Deleted, then put back the same (git stash, git stash pop).
        let mut ed = Editing::new(read(b"old"), None);
        typed(&mut ed, " mine");
        assert_eq!(ed.disk_read(Err(CantEdit::Missing)), DiskOutcome::Deleted);
        assert_eq!(ed.disk_read(Ok(read(b"old"))), DiskOutcome::Nothing);
        assert_eq!(ed.disk, DiskState::Same);
        ed.load_theirs();
        assert_eq!(ed.text, "old mine", "nothing of theirs left to load");
    }

    #[test]
    fn keep_mine_over_an_unreadable_file_stays_kept() {
        // Read again later (the project watched again): still unreadable, nothing new.
        let mut ed = Editing::new(read(b"a"), None);
        typed(&mut ed, "b");
        assert_eq!(ed.disk_read(Err(CantEdit::NotUtf8)), DiskOutcome::Conflict);
        ed.keep_mine();
        assert_eq!(ed.disk_read(Err(CantEdit::NotUtf8)), DiskOutcome::Nothing);
        assert_eq!(ed.disk, DiskState::Same);
    }

    #[test]
    fn a_passing_read_error_keeps_editing() {
        // Another program has the file open while it writes: the next change reads again.
        let locked = || Err(CantEdit::Error("The file is in use.".into()));
        let mut clean = Editing::new(read(b"a"), None);
        assert_eq!(clean.disk_read(locked()), DiskOutcome::Nothing);
        let mut dirty = Editing::new(read(b"a"), None);
        typed(&mut dirty, "b");
        assert_eq!(dirty.disk_read(locked()), DiskOutcome::Nothing);
        assert_eq!(dirty.disk, DiskState::Same);
    }

    #[test]
    fn an_unreadable_disk_change() {
        let mut clean = Editing::new(read(b"a"), None);
        assert_eq!(
            clean.disk_read(Err(CantEdit::Binary)),
            DiskOutcome::Unreadable
        );
        let mut dirty = Editing::new(read(b"a"), None);
        typed(&mut dirty, "b");
        assert_eq!(
            dirty.disk_read(Err(CantEdit::Binary)),
            DiskOutcome::Conflict
        );
        assert!(!dirty.load_theirs());
        dirty.keep_mine();
        let (_, expect) = dirty.save_job().unwrap();
        assert_eq!(expect, Expect::Anything);
    }

    #[test]
    fn colors_wait_for_a_pause_in_typing() {
        let t0 = Instant::now();
        let mut ed = Editing::new(read(b"fn a() {}"), None);
        assert_eq!(ed.recolor(t0), Some((0, "fn a() {}".to_owned())));
        assert_eq!(ed.recolor(t0), None);
        let t1 = t0 + Duration::from_secs(1);
        ed.text.push('x');
        ed.edited(t1);
        assert_eq!(ed.recolor(t1 + Duration::from_millis(100)), None);
        assert_eq!(
            ed.recolor(t1 + Duration::from_millis(300)),
            Some((1, "fn a() {}x".to_owned()))
        );
        assert_eq!(ed.recolor(t1 + Duration::from_secs(1)), None);
    }

    #[test]
    fn old_colors_dont_replace_newer_ones() {
        let mut ed = Editing::new(read(b"a"), None);
        let newer = Arc::new(vec![Vec::new()]);
        let older = Arc::new(vec![Vec::new(), Vec::new()]);
        ed.colored(2, newer.clone());
        ed.colored(1, older);
        assert!(Arc::ptr_eq(ed.spans.as_ref().unwrap(), &newer));
    }

    #[test]
    fn notes_say_read_only_and_mixed_endings() {
        let mut f = read(b"a\r\nb\r\nc\n");
        f.read_only = true;
        assert_eq!(
            Editing::new(f, None).notes(),
            [
                "This file is read-only on disk. Saving will fail.",
                "This file mixes line endings. Saving uses CRLF everywhere.",
            ]
        );
        assert_eq!(
            Editing::new(read(b"a\nb\nc\r\n"), None).notes(),
            ["This file mixes line endings. Saving uses LF everywhere."]
        );
        assert!(Editing::new(read(b"a\n"), None).notes().is_empty());
    }

    #[test]
    fn lines_follow_the_text() {
        let mut ed = Editing::new(read(b"a\n\tb"), None);
        let first = ed.lines();
        assert!(Arc::ptr_eq(&first, &ed.lines()));
        assert_eq!(first.line(1), "\tb");
        typed(&mut ed, "c");
        let second = ed.lines();
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(second.line(1), "\tbc");
    }

    #[test]
    fn the_indent_unit_comes_from_the_file() {
        assert_eq!(Editing::new(read(b"a\n\tb"), None).indent, "\t");
    }
}
