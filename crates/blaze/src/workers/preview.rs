//! Owns the preview helper process. The visible tabs say what they want; this thread asks
//! the helper one thing at a time, ends it when it hangs or sits idle, and turns the pixels
//! it sends back into textures.

use std::collections::HashSet;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::preview::PreviewKind;
use crate::preview::helper::HELPER_FLAG;
use crate::preview::protocol::{Info, Job, Reply, Request, read_message, write_message};

/// One thing a visible tab wants from the helper.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Want {
    pub path: PathBuf,
    /// Changes when the file changes on disk, so an old answer is never used for it.
    pub version: u64,
    pub kind: PreviewKind,
    pub job: Job,
}

/// A drawn picture, ready to paint.
#[derive(Clone)]
pub struct Picture {
    pub texture: egui::TextureHandle,
    pub size: [u32; 2],
}

#[derive(Clone)]
pub enum Done {
    Info(Info),
    Picture(Picture),
}

/// The answer to one want.
pub struct Event {
    pub want: Want,
    pub result: Result<Done, String>,
}

pub const TOO_SLOW: &str = "This file took too long to draw.";
pub const STOPPED: &str = "Couldn't show this file (the previewer stopped).";
const BAD_PICTURE: &str = "Couldn't show this file (the previewer sent a broken picture).";

/// A running helper: where to write requests and where its replies come from.
pub struct HelperProcess {
    pub to_helper: Box<dyn Write + Send>,
    pub from_helper: Box<dyn Read + Send>,
    /// None for a helper running inside this process (tests).
    pub child: Option<Child>,
}

impl HelperProcess {
    /// Start `command` with its input and output piped to us. Its error output is dropped.
    pub fn start(mut command: Command) -> io::Result<Self> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("the previewer has no pipes"));
        };
        Ok(Self {
            to_helper: Box::new(BufWriter::new(input)),
            from_helper: Box::new(output),
            child: Some(child),
        })
    }
}

/// Starts a helper when one is needed.
pub type Launcher = Box<dyn Fn() -> io::Result<HelperProcess> + Send>;

/// Start this same program as the helper.
pub fn this_program() -> Launcher {
    Box::new(|| {
        let mut command = Command::new(std::env::current_exe()?);
        command.arg(HELPER_FLAG);
        HelperProcess::start(command)
    })
}

pub struct Timing {
    /// Longest wait for one answer before the helper is ended.
    pub time_limit: Duration,
    /// How long the helper may sit with nothing to do before it is closed.
    pub idle: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            time_limit: Duration::from_secs(10),
            idle: Duration::from_secs(30),
        }
    }
}

pub struct PreviewWorker {
    tx: Sender<Vec<Want>>,
    rx: Receiver<Event>,
    sent: Vec<Want>,
    pid: Arc<AtomicU32>,
    child: Arc<Mutex<Option<Child>>>,
}

impl PreviewWorker {
    pub fn spawn(ctx: egui::Context, launch: Launcher, timing: Timing) -> Self {
        let (tx, wants) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        let pid = Arc::new(AtomicU32::new(0));
        let child = Arc::new(Mutex::new(None));
        let mut thread = Thread {
            ctx,
            launch,
            timing,
            wants,
            events,
            pid: pid.clone(),
            child: child.clone(),
            helper: None,
        };
        std::thread::Builder::new()
            .name("preview".into())
            .spawn(move || thread.run())
            .expect("start the preview thread");
        Self {
            tx,
            rx,
            sent: Vec::new(),
            pid,
            child,
        }
    }

    /// The things visible tabs want, most important first. Sent only when it changed.
    pub fn want(&mut self, wants: Vec<Want>) {
        if wants != self.sent {
            let _ = self.tx.send(wants.clone());
            self.sent = wants;
        }
    }

    pub fn rx(&self) -> &Receiver<Event> {
        &self.rx
    }

    /// The helper's process id while one runs (0 = none). For the memory readout.
    pub fn helper_pid(&self) -> Arc<AtomicU32> {
        self.pid.clone()
    }

    /// End the helper process now, busy or not. For when Blaze exits: a helper stuck on a
    /// file would otherwise keep running after Blaze is gone.
    pub fn end_helper(&self) {
        if let Some(mut child) = lock(&self.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn lock(child: &Mutex<Option<Child>>) -> std::sync::MutexGuard<'_, Option<Child>> {
    child.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The first want that isn't done.
fn next_want<'a>(wanted: &'a [Want], done: &HashSet<Want>) -> Option<&'a Want> {
    wanted.iter().find(|w| !done.contains(*w))
}

/// Forget done wants that left the list, so they can be asked again later.
fn prune_done(done: &mut HashSet<Want>, wanted: &[Want]) {
    done.retain(|w| wanted.contains(w));
}

/// Take every waiting list and keep the newest. A false return means the app is gone.
fn take_newest(
    lists: &Receiver<Vec<Want>>,
    wanted: &mut Vec<Want>,
    done: &mut HashSet<Want>,
) -> bool {
    loop {
        match lists.try_recv() {
            Ok(list) => use_list(list, wanted, done),
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => return false,
        }
    }
}

/// Switch to `list`. Every list prunes `done`, even one replaced at once: a want that left
/// and came back has lost its picture, so it must be asked again.
fn use_list(list: Vec<Want>, wanted: &mut Vec<Want>, done: &mut HashSet<Want>) {
    prune_done(done, &list);
    *wanted = list;
}

type ReplyResult = io::Result<Option<(Reply, Vec<u8>)>>;

/// A started helper, with a thread reading its replies. Its process, if it has one, is in
/// `Thread::child`.
struct Running {
    to_helper: Box<dyn Write + Send>,
    replies: Receiver<ReplyResult>,
}

struct Thread {
    ctx: egui::Context,
    launch: Launcher,
    timing: Timing,
    wants: Receiver<Vec<Want>>,
    events: Sender<Event>,
    pid: Arc<AtomicU32>,
    /// Shared so the app can end it on exit.
    child: Arc<Mutex<Option<Child>>>,
    helper: Option<Running>,
}

impl Thread {
    fn run(&mut self) {
        let mut wanted: Vec<Want> = Vec::new();
        let mut done: HashSet<Want> = HashSet::new();
        let mut last_work = Instant::now();
        loop {
            // Always work from the newest list.
            if !take_newest(&self.wants, &mut wanted, &mut done) {
                return self.close();
            }
            let Some(want) = next_want(&wanted, &done).cloned() else {
                // Nothing to do: wait for a new list, closing the helper once it sits idle.
                let next = if self.helper.is_some() {
                    let left = self.timing.idle.saturating_sub(last_work.elapsed());
                    self.wants.recv_timeout(left)
                } else {
                    self.wants
                        .recv()
                        .map_err(|_| RecvTimeoutError::Disconnected)
                };
                match next {
                    Ok(list) => use_list(list, &mut wanted, &mut done),
                    Err(RecvTimeoutError::Timeout) => self.close(),
                    Err(RecvTimeoutError::Disconnected) => return self.close(),
                }
                continue;
            };
            let result = self.ask(&want);
            done.insert(want.clone());
            last_work = Instant::now();
            if self.events.send(Event { want, result }).is_err() {
                return self.close();
            }
            self.ctx.request_repaint();
        }
    }

    /// Send one request and wait for its answer.
    fn ask(&mut self, want: &Want) -> Result<Done, String> {
        if self.helper.is_none() {
            let process =
                (self.launch)().map_err(|e| format!("Couldn't start the previewer: {e}"))?;
            self.helper = Some(self.started(process));
        }
        let running = self.helper.as_mut().expect("started above");
        let request = Request {
            path: want.path.clone(),
            version: want.version,
            kind: want.kind,
            job: want.job.clone(),
        };
        if write_message(&mut running.to_helper, &request, &[]).is_err() {
            self.kill();
            return Err(STOPPED.into());
        }
        match running.replies.recv_timeout(self.timing.time_limit) {
            Ok(Ok(Some((reply, payload)))) => self.done(want, reply, payload),
            Err(RecvTimeoutError::Timeout) => {
                self.kill();
                Err(TOO_SLOW.into())
            }
            Ok(Ok(None) | Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                self.kill();
                Err(STOPPED.into())
            }
        }
    }

    fn done(&self, want: &Want, reply: Reply, payload: Vec<u8>) -> Result<Done, String> {
        match reply {
            Reply::Info(info) => Ok(Done::Info(info)),
            Reply::Failed(message) => Err(message),
            Reply::Pixels { width, height } => {
                let size = [width as usize, height as usize];
                if width == 0 || height == 0 || payload.len() != size[0] * size[1] * 4 {
                    return Err(BAD_PICTURE.into());
                }
                let texture = self.ctx.load_texture(
                    format!("preview:{}", want.path.display()),
                    egui::ColorImage::from_rgba_unmultiplied(size, &payload),
                    egui::TextureOptions::LINEAR,
                );
                Ok(Done::Picture(Picture {
                    texture,
                    size: [width, height],
                }))
            }
        }
    }

    fn started(&self, process: HelperProcess) -> Running {
        let (tx, replies) = mpsc::channel();
        let mut from_helper = BufReader::new(process.from_helper);
        std::thread::Builder::new()
            .name("preview-replies".into())
            .spawn(move || {
                loop {
                    let reply = read_message::<Reply>(&mut from_helper);
                    let last = !matches!(reply, Ok(Some(_)));
                    if tx.send(reply).is_err() || last {
                        break;
                    }
                }
            })
            .expect("start the preview reader thread");
        let pid = process.child.as_ref().map_or(0, Child::id);
        *lock(&self.child) = process.child;
        self.pid.store(pid, Ordering::SeqCst);
        Running {
            to_helper: process.to_helper,
            replies,
        }
    }

    /// End the helper now: it hung or broke.
    fn kill(&mut self) {
        self.helper = None;
        if let Some(mut child) = lock(&self.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.pid.store(0, Ordering::SeqCst);
    }

    /// Ask the helper to stop by closing its input; end it if it hasn't after a second.
    fn close(&mut self) {
        if let Some(running) = self.helper.take() {
            drop(running);
            let child = lock(&self.child).take();
            if let Some(mut child) = child {
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(1) {
                    if let Ok(Some(_)) = child.try_wait() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        self.pid.store(0, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{TempDir, in_process_helper};
    use std::sync::atomic::AtomicUsize;

    fn want(path: &str, job: Job) -> Want {
        Want {
            path: path.into(),
            version: 1,
            kind: PreviewKind::Image,
            job,
        }
    }

    fn png(t: &TempDir) -> PathBuf {
        let path = t.path().join("a.png");
        image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 0, 0, 255]))
            .save_with_format(&path, image::ImageFormat::Png)
            .unwrap();
        path
    }

    fn next_event(worker: &PreviewWorker) -> Event {
        worker
            .rx()
            .recv_timeout(Duration::from_secs(5))
            .expect("an event within 5 s")
    }

    /// A program that starts, reads nothing and says nothing for 30 s.
    fn hanging() -> Command {
        if cfg!(windows) {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-Command", "Start-Sleep 30"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("30");
            c
        }
    }

    /// A program that exits at once with an error.
    fn crashing() -> Command {
        if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/c", "exit 3"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "exit 3"]);
            c
        }
    }

    /// The first start runs `first`; later starts run the real helper code in-process.
    fn first_then_real(first: fn() -> Command) -> Launcher {
        let (real, _) = in_process_helper();
        let starts = AtomicUsize::new(0);
        Box::new(move || {
            if starts.fetch_add(1, Ordering::SeqCst) == 0 {
                HelperProcess::start(first())
            } else {
                real()
            }
        })
    }

    #[test]
    fn the_first_wanted_thing_not_done_is_next() {
        let (a, b, c) = (
            want("a", Job::Inspect),
            want("b", Job::Inspect),
            want("c", Job::Inspect),
        );
        let wanted = [a.clone(), b.clone(), c];
        let done = HashSet::from([a]);
        assert_eq!(next_want(&wanted, &done), Some(&b));
        assert_eq!(next_want(&[], &done), None);
    }

    #[test]
    fn done_wants_are_forgotten_once_they_leave_the_list() {
        let (a, b) = (want("a", Job::Inspect), want("b", Job::Inspect));
        let mut done = HashSet::from([a, b.clone()]);
        prune_done(&mut done, std::slice::from_ref(&b));
        assert_eq!(done, HashSet::from([b]));
    }

    #[test]
    fn a_want_that_left_and_came_back_while_busy_is_asked_again() {
        // A was done; then [B] and [A] arrive together. The page dropped A's picture when it
        // left, so A must be asked again.
        let (a, b) = (want("a", Job::Inspect), want("b", Job::Inspect));
        let (tx, rx) = std::sync::mpsc::channel();
        let mut wanted = vec![a.clone()];
        let mut done = HashSet::from([a.clone()]);
        tx.send(vec![b]).unwrap();
        tx.send(vec![a.clone()]).unwrap();
        assert!(take_newest(&rx, &mut wanted, &mut done));
        assert_eq!(next_want(&wanted, &done), Some(&a));
    }

    #[test]
    fn a_wanted_picture_comes_back_as_a_texture() {
        let t = TempDir::new("pw-picture");
        let path = png(&t);
        let (launch, _) = in_process_helper();
        let mut worker = PreviewWorker::spawn(egui::Context::default(), launch, Timing::default());
        let w = Want {
            path,
            version: 1,
            kind: PreviewKind::Image,
            job: Job::Draw { long_side: 512 },
        };
        worker.want(vec![w.clone()]);
        let event = next_event(&worker);
        assert_eq!(event.want, w);
        match event.result {
            Ok(Done::Picture(p)) => assert_eq!(p.size, [8, 4]),
            Ok(Done::Info(i)) => panic!("{i:?}"),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn info_comes_back_for_inspect() {
        let t = TempDir::new("pw-info");
        let path = png(&t);
        let (launch, _) = in_process_helper();
        let mut worker = PreviewWorker::spawn(egui::Context::default(), launch, Timing::default());
        worker.want(vec![Want {
            path,
            version: 1,
            kind: PreviewKind::Image,
            job: Job::Inspect,
        }]);
        match next_event(&worker).result {
            Ok(Done::Info(Info::Image { width, height, .. })) => {
                assert_eq!((width, height), (8, 4))
            }
            Ok(_) => panic!("not image info"),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn a_helper_that_hangs_is_stopped_after_the_time_limit() {
        let t = TempDir::new("pw-hang");
        let path = png(&t);
        let timing = Timing {
            time_limit: Duration::from_millis(500),
            idle: Duration::from_secs(30),
        };
        let mut worker =
            PreviewWorker::spawn(egui::Context::default(), first_then_real(hanging), timing);
        let slow = Want {
            path: path.clone(),
            version: 1,
            kind: PreviewKind::Image,
            job: Job::Draw { long_side: 512 },
        };
        worker.want(vec![slow]);
        assert_eq!(next_event(&worker).result.err().as_deref(), Some(TOO_SLOW));
        // The next request starts a new helper and works.
        worker.want(vec![Want {
            path,
            version: 1,
            kind: PreviewKind::Image,
            job: Job::Inspect,
        }]);
        assert!(next_event(&worker).result.is_ok());
    }

    #[test]
    fn a_helper_that_crashes_gives_the_stopped_note() {
        let t = TempDir::new("pw-crash");
        let path = png(&t);
        let mut worker = PreviewWorker::spawn(
            egui::Context::default(),
            first_then_real(crashing),
            Timing::default(),
        );
        worker.want(vec![Want {
            path,
            version: 1,
            kind: PreviewKind::Image,
            job: Job::Inspect,
        }]);
        assert_eq!(next_event(&worker).result.err().as_deref(), Some(STOPPED));
    }

    #[test]
    fn ending_the_helper_stops_a_busy_one_at_once() {
        let t = TempDir::new("pw-end");
        let path = png(&t);
        let mut worker = PreviewWorker::spawn(
            egui::Context::default(),
            first_then_real(hanging),
            Timing::default(),
        );
        worker.want(vec![Want {
            path,
            version: 1,
            kind: PreviewKind::Image,
            job: Job::Inspect,
        }]);
        let pid = worker.helper_pid();
        let start = Instant::now();
        while pid.load(Ordering::SeqCst) == 0 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_ne!(pid.load(Ordering::SeqCst), 0, "the stand-in never started");
        worker.end_helper();
        // Without the kill, the answer would only come after the 10 s time limit.
        let event = worker
            .rx()
            .recv_timeout(Duration::from_secs(3))
            .expect("an answer soon after the kill");
        assert_eq!(event.result.err().as_deref(), Some(STOPPED));
    }

    #[test]
    fn the_helper_is_closed_when_idle() {
        let t = TempDir::new("pw-idle");
        let path = png(&t);
        let (launch, ended) = in_process_helper();
        let timing = Timing {
            time_limit: Duration::from_secs(10),
            idle: Duration::from_millis(300),
        };
        let mut worker = PreviewWorker::spawn(egui::Context::default(), launch, timing);
        worker.want(vec![Want {
            path,
            version: 1,
            kind: PreviewKind::Image,
            job: Job::Inspect,
        }]);
        assert!(next_event(&worker).result.is_ok());
        worker.want(vec![]);
        let start = Instant::now();
        while !ended.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(ended.load(Ordering::SeqCst), "the helper is still running");
    }
}
