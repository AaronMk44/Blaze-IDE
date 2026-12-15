//! What one tab holds of its preview: the file's info, its drawn pictures and its errors.
//! Results for an older version of the file are ignored; a picture stays shown until the
//! one replacing it arrives, so nothing flickers.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::preview::protocol::{Info, Job};
use crate::workers::preview::{Done, Picture, Want};

/// A preview's pictures are dropped after its tab has been out of sight this long.
pub const HIDE_AFTER: Duration = Duration::from_secs(30);

/// One picture a preview can hold.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shot {
    /// The whole image or SVG.
    Whole,
    /// A PDF page (0-based).
    Page(usize),
    /// A picture inside a Word or PowerPoint file, by its entry name.
    Embedded(String),
    /// A picture file a Markdown file shows.
    Linked(PathBuf),
}

/// Which picture a job draws. `Inspect` draws none.
pub fn shot_of(job: &Job) -> Option<Shot> {
    match job {
        Job::Inspect => None,
        Job::Draw { .. } => Some(Shot::Whole),
        Job::Page { index, .. } => Some(Shot::Page(*index)),
        Job::Embedded { entry, .. } => Some(Shot::Embedded(entry.clone())),
        Job::Linked { file, .. } => Some(Shot::Linked(file.clone())),
    }
}

/// A picture, with the version and job that drew it.
pub struct Shown {
    pub version: u64,
    pub job: Job,
    pub picture: Picture,
}

/// What the person chose for this tab's view.
#[derive(Default)]
pub struct ViewChoices {
    /// None = fit to the tab.
    pub zoom: Option<f32>,
    /// Show the file's text (SVG) instead of the picture.
    pub show_source: bool,
}

#[derive(Default)]
pub struct PreviewState {
    pub info: Option<(u64, Info)>,
    /// Inspect/Draw failures: the whole preview shows this note.
    pub error: Option<(u64, String)>,
    /// Page/Embedded failures: only that page or picture shows it.
    pub shot_errors: HashMap<Shot, (u64, String)>,
    pub pictures: HashMap<Shot, Shown>,
    pub last_seen: Option<Instant>,
    pub view: ViewChoices,
    /// Frames since the tab was last drawn (counted by `drop_if_hidden`).
    unseen_frames: u32,
}

impl PreviewState {
    /// Keeps the newest; a result older than what's held is ignored. An older picture
    /// stays until the newer one for the same Shot arrives.
    pub fn received(&mut self, want: &Want, result: Result<Done, String>) {
        let version = want.version;
        if version < self.newest() {
            return;
        }
        if self.error.as_ref().is_some_and(|(v, _)| *v < version) {
            self.error = None;
        }
        match (shot_of(&want.job), result) {
            (None, Ok(Done::Info(info))) => self.info = Some((version, info)),
            (None, Err(message)) => self.error = Some((version, message)),
            (Some(shot), Ok(Done::Picture(picture))) => {
                self.shot_errors.remove(&shot);
                let shown = Shown {
                    version,
                    job: want.job.clone(),
                    picture,
                };
                self.pictures.insert(shot, shown);
            }
            (Some(Shot::Whole), Err(message)) => self.error = Some((version, message)),
            (Some(shot), Err(message)) => {
                self.shot_errors.insert(shot, (version, message));
            }
            // A reply that doesn't fit its job: nothing to keep.
            (None, Ok(Done::Picture(_))) | (Some(_), Ok(Done::Info(_))) => {}
        }
    }

    /// The newest version anything held is for.
    fn newest(&self) -> u64 {
        let info = self.info.as_ref().map(|(v, _)| *v);
        let error = self.error.as_ref().map(|(v, _)| *v);
        let pictures = self.pictures.values().map(|s| s.version);
        let errors = self.shot_errors.values().map(|(v, _)| *v);
        info.into_iter()
            .chain(error)
            .chain(pictures)
            .chain(errors)
            .max()
            .unwrap_or(0)
    }

    /// No info and no error for `version` yet.
    pub fn wants_info(&self, version: u64) -> bool {
        let has_info = self.info.as_ref().is_some_and(|(v, _)| *v == version);
        !has_info && self.failed(version).is_none()
    }

    /// The note to show instead of the whole preview, if it failed for `version`.
    pub fn failed(&self, version: u64) -> Option<&str> {
        self.error
            .as_ref()
            .filter(|(v, _)| *v == version)
            .map(|(_, message)| message.as_str())
    }

    /// False if this exact (version, job) is shown, or failed for this version.
    pub fn needs(&self, version: u64, shot: &Shot, job: &Job) -> bool {
        if self.failed(version).is_some() {
            return false;
        }
        if self
            .shot_errors
            .get(shot)
            .is_some_and(|(v, _)| *v == version)
        {
            return false;
        }
        !self
            .pictures
            .get(shot)
            .is_some_and(|s| s.version == version && s.job == *job)
    }

    /// The tab was drawn at `now`.
    pub fn seen(&mut self, now: Instant) {
        self.last_seen = Some(now);
        self.unseen_frames = 0;
    }

    /// Drop pictures (not info) when unseen for HIDE_AFTER. True if any were dropped.
    /// Call once per frame. A tab drawn in the previous frame is on screen, however long
    /// ago that frame was: the window doesn't repaint while nothing changes.
    pub fn drop_if_hidden(&mut self, now: Instant) -> bool {
        self.unseen_frames = self.unseen_frames.saturating_add(1);
        let hidden = self.unseen_frames > 1
            && self
                .last_seen
                .is_some_and(|seen| now.saturating_duration_since(seen) > HIDE_AFTER);
        if !hidden || self.pictures.is_empty() {
            return false;
        }
        self.pictures.clear();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PreviewKind;
    use std::time::{Duration, Instant};

    #[test]
    fn a_linked_picture_is_its_own_shot() {
        let job = Job::Linked {
            file: "a.png".into(),
            long_side: 512,
        };
        assert_eq!(shot_of(&job), Some(Shot::Linked("a.png".into())));
    }

    fn want(version: u64, job: Job) -> Want {
        Want {
            path: "a.png".into(),
            version,
            kind: PreviewKind::Image,
            job,
        }
    }

    fn picture() -> Result<Done, String> {
        let texture = egui::Context::default().load_texture(
            "test",
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[255, 0, 0, 255]),
            egui::TextureOptions::LINEAR,
        );
        Ok(Done::Picture(Picture {
            texture,
            size: [1, 1],
        }))
    }

    fn info(width: u32) -> Result<Done, String> {
        Ok(Done::Info(Info::Image {
            width,
            height: 4,
            format: "PNG".into(),
        }))
    }

    const DRAW: Job = Job::Draw { long_side: 512 };

    #[test]
    fn a_newer_version_replaces_pictures_only_when_it_arrives() {
        let mut s = PreviewState::default();
        s.received(&want(1, DRAW), picture());
        assert!(s.needs(2, &Shot::Whole, &DRAW));
        assert_eq!(
            s.pictures[&Shot::Whole].version,
            1,
            "the old picture stays meanwhile"
        );
        s.received(&want(2, DRAW), picture());
        assert_eq!(s.pictures[&Shot::Whole].version, 2);
        assert!(!s.needs(2, &Shot::Whole, &DRAW));
    }

    #[test]
    fn old_results_are_ignored() {
        let mut s = PreviewState::default();
        s.received(&want(2, Job::Inspect), info(20));
        s.received(&want(1, Job::Inspect), info(10));
        assert!(matches!(s.info, Some((2, Info::Image { width: 20, .. }))));
        s.received(&want(1, DRAW), picture());
        assert!(s.pictures.is_empty());
    }

    #[test]
    fn an_error_stops_asking_for_that_version_but_a_new_version_asks_again() {
        let mut s = PreviewState::default();
        assert!(s.wants_info(1));
        s.received(&want(1, Job::Inspect), Err("broken".into()));
        assert!(!s.wants_info(1));
        assert_eq!(s.failed(1), Some("broken"));
        assert!(s.wants_info(2));
        assert_eq!(s.failed(2), None);
    }

    #[test]
    fn a_page_error_only_marks_that_page() {
        let mut s = PreviewState::default();
        let page = Job::Page {
            index: 3,
            width: 800,
        };
        s.received(&want(1, page.clone()), Err("bad page".into()));
        assert_eq!(s.error, None);
        assert!(!s.needs(1, &Shot::Page(3), &page));
        let other = Job::Page {
            index: 4,
            width: 800,
        };
        assert!(s.needs(1, &Shot::Page(4), &other));
        assert_eq!(s.shot_errors[&Shot::Page(3)].1, "bad page");
    }

    #[test]
    fn a_new_size_keeps_the_old_picture_until_it_arrives() {
        let mut s = PreviewState::default();
        s.received(&want(1, DRAW), picture());
        let bigger = Job::Draw { long_side: 1024 };
        assert!(s.needs(1, &Shot::Whole, &bigger));
        assert_eq!(s.pictures[&Shot::Whole].job, DRAW);
    }

    #[test]
    fn hidden_previews_drop_their_pictures_after_30_seconds_but_keep_their_info() {
        let mut s = PreviewState::default();
        let t0 = Instant::now();
        s.received(&want(1, Job::Inspect), info(8));
        s.received(&want(1, DRAW), picture());
        s.seen(t0);
        assert!(!s.drop_if_hidden(t0 + Duration::from_secs(29)));
        assert_eq!(s.pictures.len(), 1);
        assert!(s.drop_if_hidden(t0 + Duration::from_secs(31)));
        assert!(s.pictures.is_empty());
        assert!(s.info.is_some());
        assert!(
            !s.drop_if_hidden(t0 + Duration::from_secs(40)),
            "nothing left to drop"
        );
    }

    #[test]
    fn a_preview_drawn_in_the_last_frame_keeps_its_pictures_after_a_long_pause() {
        // The window may not repaint for over 30 s while a preview sits on screen. The
        // check runs before the tabs are drawn, so it must not take that pause for hiding.
        let mut s = PreviewState::default();
        let t0 = Instant::now();
        s.received(&want(1, DRAW), picture());
        s.seen(t0);
        assert!(!s.drop_if_hidden(t0 + Duration::from_secs(61)));
        assert_eq!(s.pictures.len(), 1);
    }

    #[test]
    fn shots_follow_their_jobs() {
        assert_eq!(shot_of(&Job::Inspect), None);
        assert_eq!(shot_of(&DRAW), Some(Shot::Whole));
        assert_eq!(
            shot_of(&Job::Page {
                index: 2,
                width: 10
            }),
            Some(Shot::Page(2))
        );
        assert_eq!(
            shot_of(&Job::Embedded {
                entry: "word/media/a.png".into(),
                long_side: 512
            }),
            Some(Shot::Embedded("word/media/a.png".into()))
        );
    }
}
