//! The preview helper: the code that runs only in the `blaze --preview-helper` process.
//! Everything that decodes a file from outside Blaze lives here.

pub mod office;
pub mod pdf;
pub mod raster;
pub mod svg;

use std::io::{self, BufRead, BufWriter, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use crate::files::load::{PREVIEW_LIMIT, format_size};
use crate::preview::protocol::{Info, Job, Reply, Request, read_message, write_message};
use crate::preview::{PreviewKind, Rgba, STEPS};
use pdf::Pdfs;

/// The first argument that starts Blaze as a preview helper instead of the app.
pub const HELPER_FLAG: &str = "--preview-helper";
/// Deeply nested files recurse deeply; a big stack keeps that from crashing the helper.
const STACK: usize = 64 * 1024 * 1024;

/// The helper process's `main`. Returns its exit code.
pub fn run_helper() -> i32 {
    // Panics become error replies; don't print them.
    std::panic::set_hook(Box::new(|_| {}));
    let worker = std::thread::Builder::new()
        .name("preview-helper".into())
        .stack_size(STACK)
        .spawn(|| serve(io::stdin().lock(), BufWriter::new(io::stdout().lock())));
    match worker.map(|w| w.join()) {
        Ok(Ok(Ok(()))) => 0,
        _ => 1,
    }
}

/// Answer requests until the input ends: one reply per request, in order.
pub fn serve(mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    let mut pdfs = Pdfs::new();
    while let Some((request, _)) = read_message::<Request>(&mut input)? {
        let (reply, payload) = guarded(|| match answer(&mut pdfs, &request) {
            Ok(Answer::Info(info)) => (Reply::Info(info), Vec::new()),
            Ok(Answer::Pixels(rgba)) => (
                Reply::Pixels {
                    width: rgba.width,
                    height: rgba.height,
                },
                rgba.pixels,
            ),
            Err(message) => (Reply::Failed(message), Vec::new()),
        });
        write_message(&mut output, &reply, &payload)?;
    }
    Ok(())
}

/// Run `f`; a panic becomes an error reply instead of ending the helper.
fn guarded(f: impl FnOnce() -> (Reply, Vec<u8>)) -> (Reply, Vec<u8>) {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        (
            Reply::Failed("Couldn't show this file (the previewer hit a bug).".into()),
            Vec::new(),
        )
    })
}

enum Answer {
    Info(Info),
    Pixels(Rgba),
}

fn answer(pdfs: &mut Pdfs, request: &Request) -> Result<Answer, String> {
    use PreviewKind::*;
    let path = &request.path;
    // A Markdown file's picture: its own size counts, not the Markdown file's.
    check_size(match &request.job {
        Job::Linked { file, .. } => file,
        _ => path,
    })?;
    // Never draw past the biggest step, whatever was asked.
    let most = STEPS[STEPS.len() - 1];
    Ok(match (&request.job, request.kind) {
        (Job::Inspect, Image) => Answer::Info(raster::inspect(&read(path)?)?),
        (Job::Inspect, Svg) => Answer::Info(svg::inspect(&read(path)?)?),
        (Job::Inspect, Pdf) => Answer::Info(pdfs.inspect(path, request.version)?),
        (Job::Inspect, Word | Slides) => Answer::Info(office::inspect(path, request.kind)?),
        (Job::Draw { long_side }, Image) => {
            Answer::Pixels(raster::draw(&read(path)?, (*long_side).min(most))?)
        }
        (Job::Draw { long_side }, Svg) => {
            Answer::Pixels(svg::draw(&read(path)?, (*long_side).min(most))?)
        }
        (Job::Page { index, width }, Pdf) => {
            Answer::Pixels(pdfs.draw_page(path, request.version, *index, *width)?)
        }
        (Job::Embedded { entry, long_side }, Word | Slides) => {
            Answer::Pixels(office::draw_embedded(path, entry, (*long_side).min(most))?)
        }
        (Job::Linked { file, long_side }, Image) => {
            Answer::Pixels(raster::draw(&read(file)?, (*long_side).min(most))?)
        }
        (Job::Linked { file, long_side }, Svg) => {
            Answer::Pixels(svg::draw(&read(file)?, (*long_side).min(most))?)
        }
        _ => return Err("Blaze asked the previewer for something it can't do.".into()),
    })
}

/// Blaze checked the size, but the file may have grown since.
fn check_size(path: &Path) -> Result<(), String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("Couldn't read this file: {e}"))?
        .len();
    if size > PREVIEW_LIMIT {
        return Err(format!("Too large to show — {}", format_size(size)));
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("Couldn't read this file: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::io::Cursor;
    use std::path::Path;

    fn png(path: &Path) {
        image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 0, 0, 255]))
            .save_with_format(path, image::ImageFormat::Png)
            .unwrap();
    }

    fn request(path: &Path, job: Job) -> Request {
        Request {
            path: path.to_path_buf(),
            version: 1,
            kind: PreviewKind::Image,
            job,
        }
    }

    /// Run `serve` over `requests` and return its replies.
    fn exchange(requests: &[Request]) -> Vec<(Reply, Vec<u8>)> {
        let mut input = Vec::new();
        for r in requests {
            write_message(&mut input, r, &[]).unwrap();
        }
        let mut output = Vec::new();
        serve(Cursor::new(input), &mut output).unwrap();
        let mut output = Cursor::new(output);
        let mut replies = Vec::new();
        while let Some(reply) = read_message::<Reply>(&mut output).unwrap() {
            replies.push(reply);
        }
        replies
    }

    #[test]
    fn serve_answers_each_request_in_order() {
        let t = TempDir::new("helper-serve");
        let path = t.path().join("a.png");
        png(&path);
        let replies = exchange(&[
            request(&path, Job::Inspect),
            request(&path, Job::Draw { long_side: 512 }),
        ]);
        assert_eq!(replies.len(), 2);
        assert_eq!(
            replies[0].0,
            Reply::Info(Info::Image {
                width: 8,
                height: 4,
                format: "PNG".into()
            })
        );
        assert_eq!(
            replies[1].0,
            Reply::Pixels {
                width: 8,
                height: 4
            }
        );
        assert_eq!(replies[1].1.len(), 8 * 4 * 4);
    }

    #[test]
    fn a_request_for_a_missing_file_fails_politely() {
        let t = TempDir::new("helper-missing");
        let replies = exchange(&[request(&t.path().join("gone.png"), Job::Inspect)]);
        assert!(
            matches!(replies[0].0, Reply::Failed(_)),
            "{:?}",
            replies[0].0
        );
    }

    #[test]
    fn serve_reads_files_with_non_ascii_names() {
        let t = TempDir::new("helper-names");
        let path = t.path().join("café 图.png");
        png(&path);
        let replies = exchange(&[request(&path, Job::Inspect)]);
        assert!(matches!(replies[0].0, Reply::Info(_)), "{:?}", replies[0].0);
    }

    #[test]
    fn a_linked_picture_is_drawn_from_its_own_file() {
        let t = TempDir::new("helper-linked");
        let md = t.path().join("notes.md");
        std::fs::write(&md, "![a](a.png)\n").unwrap();
        let picture = t.path().join("a.png");
        png(&picture);
        let replies = exchange(&[request(
            &md,
            Job::Linked {
                file: picture,
                long_side: 512,
            },
        )]);
        assert_eq!(
            replies[0].0,
            Reply::Pixels {
                width: 8,
                height: 4
            }
        );
    }

    #[test]
    fn a_linked_picture_too_large_is_refused() {
        let t = TempDir::new("helper-linked-big");
        let md = t.path().join("notes.md");
        std::fs::write(&md, "![a](big.png)\n").unwrap();
        let big = t.path().join("big.png");
        std::fs::File::create(&big)
            .unwrap()
            .set_len(PREVIEW_LIMIT + 1)
            .unwrap();
        let replies = exchange(&[request(
            &md,
            Job::Linked {
                file: big,
                long_side: 512,
            },
        )]);
        assert!(
            matches!(&replies[0].0, Reply::Failed(m) if m.starts_with("Too large")),
            "{:?}",
            replies[0].0
        );
    }

    #[test]
    fn guarded_turns_a_panic_into_an_error_reply() {
        let (reply, payload) = guarded(|| panic!("boom"));
        assert_eq!(
            reply,
            Reply::Failed("Couldn't show this file (the previewer hit a bug).".into())
        );
        assert!(payload.is_empty());
    }
}
