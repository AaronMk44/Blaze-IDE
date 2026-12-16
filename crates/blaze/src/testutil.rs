//! Helpers shared by unit tests.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A folder under the system temp dir, deleted when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("blaze-app-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A preview helper running inside this process: the real `serve` code on a thread, over
/// pipes. The flag is set when it stops (its input closed).
pub fn in_process_helper() -> (
    crate::workers::preview::Launcher,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    let ended = Arc::new(AtomicBool::new(false));
    let flag = ended.clone();
    let launch: crate::workers::preview::Launcher = Box::new(move || {
        let (helper_reads, blaze_writes) = std::io::pipe()?;
        let (blaze_reads, helper_writes) = std::io::pipe()?;
        let flag = flag.clone();
        std::thread::spawn(move || {
            let _ =
                crate::preview::helper::serve(std::io::BufReader::new(helper_reads), helper_writes);
            flag.store(true, Ordering::SeqCst);
        });
        Ok(crate::workers::preview::HelperProcess {
            to_helper: Box::new(blaze_writes),
            from_helper: Box::new(blaze_reads),
            child: None,
        })
    });
    (launch, ended)
}

/// Draw `f` in an 800×600 window using `preference` (fonts and Blaze's styles installed)
/// and return every painted shape.
pub fn shapes(preference: egui::ThemePreference, f: impl FnMut(&mut egui::Ui)) -> Vec<egui::Shape> {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    crate::theme::apply_style(&ctx, preference);
    let input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    // The fonts take effect from the next frame.
    ctx.run_ui(input(), |_| {}).textures_delta.clear();
    let mut output = ctx.run_ui(input(), f);
    output.textures_delta.clear(); // no painter here
    output.shapes.into_iter().map(|s| s.shape).collect()
}

/// Every shape, with `Shape::Vec`s opened up.
pub fn flat_shapes(shapes: &[egui::Shape]) -> Vec<&egui::Shape> {
    flat(shapes)
}

fn flat(shapes: &[egui::Shape]) -> Vec<&egui::Shape> {
    let mut out = Vec::new();
    for shape in shapes {
        match shape {
            egui::Shape::Vec(inner) => out.extend(flat(inner)),
            other => out.push(other),
        }
    }
    out
}

/// How many rectangles are filled with `color`.
pub fn fill_count(shapes: &[egui::Shape], color: egui::Color32) -> usize {
    flat(shapes)
        .into_iter()
        .filter(|s| matches!(s, egui::Shape::Rect(r) if r.fill == color))
        .count()
}

/// How many circles are filled with `color` (dots).
pub fn circle_count(shapes: &[egui::Shape], color: egui::Color32) -> usize {
    flat(shapes)
        .into_iter()
        .filter(|s| matches!(s, egui::Shape::Circle(c) if c.fill == color))
        .count()
}

/// Some rectangle is filled with `color`.
pub fn has_fill(shapes: &[egui::Shape], color: egui::Color32) -> bool {
    flat(shapes)
        .into_iter()
        .any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == color))
}

/// Some line is drawn in `color` (painted icons).
pub fn line_count(shapes: &[egui::Shape], color: egui::Color32) -> usize {
    flat(shapes)
        .into_iter()
        .filter(|s| matches!(s, egui::Shape::LineSegment { stroke, .. } if stroke.color == color))
        .count()
}

/// Some text is drawn in `color` (a section's own color, or the fallback for sections
/// without one, or an override).
pub fn has_text_color(shapes: &[egui::Shape], color: egui::Color32) -> bool {
    flat(shapes).into_iter().any(|s| {
        let egui::Shape::Text(t) = s else {
            return false;
        };
        if t.override_text_color == Some(color) {
            return true;
        }
        t.galley.job.sections.iter().any(|section| {
            let own = section.format.color;
            own == color || (own == egui::Color32::PLACEHOLDER && t.fallback_color == color)
        })
    })
}

/// One frame of `f` in an 800×900 window with these events, `time` seconds in. Returns the
/// painted shapes.
pub fn frame_at(
    ctx: &egui::Context,
    time: f64,
    events: Vec<egui::Event>,
    f: impl FnMut(&mut egui::Ui),
) -> Vec<egui::Shape> {
    let input = egui::RawInput {
        time: Some(time),
        events,
        ..tab_input()
    };
    let mut output = ctx.run_ui(input, f);
    output.textures_delta.clear();
    output.shapes.into_iter().map(|s| s.shape).collect()
}

/// Move to `pos`, then press and let go of the main button there: three frames of `f`.
pub fn click(ctx: &egui::Context, pos: egui::Pos2, mut f: impl FnMut(&mut egui::Ui)) {
    let t = ctx.input(|i| i.time) + 1.0;
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame_at(ctx, t, vec![egui::Event::PointerMoved(pos)], &mut f);
    frame_at(ctx, t + 0.1, vec![button(true)], &mut f);
    frame_at(ctx, t + 0.2, vec![button(false)], &mut f);
}

/// The middle of the painted text that reads exactly `text`.
pub fn text_center(shapes: &[egui::Shape], text: &str) -> Option<egui::Pos2> {
    flat(shapes).into_iter().find_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text() == text => {
            Some(t.pos + t.galley.rect.center().to_vec2())
        }
        _ => None,
    })
}

/// A context whose fonts are in place (they take effect from the next frame).
pub fn ready_ctx() -> (egui::Context, blaze_term::TermFont) {
    let ctx = egui::Context::default();
    let font = crate::theme::install_fonts(&ctx);
    ctx.run_ui(tab_input(), |_| {}).textures_delta.clear();
    (ctx, font)
}

/// One frame's input for an 800×900 tab.
pub fn tab_input() -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 900.0),
        )),
        ..Default::default()
    }
}

/// A temp folder plus env that keeps git away from the owner's settings: its own global
/// config file, no system config, and no repo search above the folder.
pub struct GitScratch {
    pub dir: TempDir,
    pub env: Vec<(OsString, OsString)>,
}

impl GitScratch {
    /// None when git isn't installed.
    pub fn new(tag: &str) -> Option<Self> {
        Command::new("git").arg("--version").output().ok()?;
        let dir = TempDir::new(tag);
        let config = dir.path().join("gitconfig");
        fs::write(
            &config,
            "[user]\n\tname = Test\n\temail = test@example.com\n[init]\n\tdefaultBranch = main\n\
             [commit]\n\tgpgsign = false\n[core]\n\tautocrlf = false\n[pull]\n\trebase = false\n",
        )
        .unwrap();
        let env = vec![
            ("GIT_CONFIG_GLOBAL".into(), config.into_os_string()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            (
                "GIT_CEILING_DIRECTORIES".into(),
                dir.path().as_os_str().to_owned(),
            ),
        ];
        Some(Self { dir, env })
    }

    /// Runs real git; panics with git's message if it fails.
    pub fn git(&self, cwd: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// A new repo in the scratch folder, as Blaze stores project folders.
    pub fn repo(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::create_dir_all(&path).unwrap();
        self.git(&path, &["init", "-q"]);
        crate::project_info::canonical(&path).unwrap()
    }

    pub fn commit_file(&self, repo: &Path, file: &str, text: &str, message: &str) {
        fs::write(repo.join(file), text).unwrap();
        self.git(repo, &["add", "--", file]);
        self.git(repo, &["commit", "-q", "-m", message]);
    }
}

/// A [`GitScratch`], or the test returns early when git isn't installed.
macro_rules! git_scratch {
    ($tag:expr) => {
        match $crate::testutil::GitScratch::new($tag) {
            Some(s) => s,
            None => return eprintln!("git isn't installed; skipped"),
        }
    };
}
pub(crate) use git_scratch;
