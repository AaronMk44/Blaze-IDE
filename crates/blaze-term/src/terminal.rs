//! A running terminal: alacritty's `Term`, a PTY, and the reader thread that connects them.
//!
//! The reader thread (alacritty's `EventLoop`) reads the PTY, feeds the parser and tells us
//! about new output. We turn that into a throttled egui repaint. Replies the terminal must
//! send back to the program (cursor position, colors, size) are written straight from that
//! thread, so they still work when the terminal isn't on screen.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg, State};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{self, Term, TermMode};
use alacritty_terminal::tty;

use crate::colors::Palette;
use crate::command;
use crate::links::LinkTarget;
use crate::search::{REFIND_EVERY, Search, SearchStatus};
use crate::view::ViewState;

/// Minimum time between repaints caused by terminal output (~60 fps).
const FRAME: Duration = Duration::from_millis(16);

/// How to start a terminal.
#[derive(Clone, Debug)]
pub struct TerminalOptions {
    /// Program to run. `None` runs the default shell (see [`command::default_shell`]).
    pub program: Option<String>,
    pub args: Vec<String>,
    /// Working directory. `None` uses the current one.
    pub cwd: Option<PathBuf>,
    /// Extra environment variables. `TERM=xterm-256color`, `COLORTERM=truecolor` and
    /// `TERM_PROGRAM=blaze` are always added unless set here.
    pub env: HashMap<String, String>,
    /// Lines of scrollback to keep.
    pub scrollback: usize,
    pub palette: Palette,
}

impl Default for TerminalOptions {
    fn default() -> Self {
        Self {
            program: None,
            args: Vec::new(),
            cwd: None,
            env: HashMap::new(),
            scrollback: 10_000,
            palette: Palette::default(),
        }
    }
}

/// Grid size in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// State shared between the UI thread and the PTY reader thread.
pub(crate) struct Shared {
    ctx: egui::Context,
    sender: OnceLock<EventLoopSender>,
    palette: Palette,
    exited: AtomicBool,
    exit_code: Mutex<Option<i32>>,
    title: Mutex<Option<String>>,
    clipboard: Mutex<Option<String>>,
    window_size: Mutex<WindowSize>,
    last_output: Mutex<Instant>,
    last_repaint: Mutex<Instant>,
}

impl Shared {
    fn last_output(&self) -> Instant {
        *self.last_output.lock().unwrap()
    }

    fn write(&self, bytes: Cow<'static, [u8]>) {
        if let Some(sender) = self.sender.get() {
            // Fails only after the reader thread has stopped; nothing to do then.
            let _ = sender.send(Msg::Input(bytes));
        }
    }

    /// Ask egui for a repaint, at most once per `FRAME`.
    fn repaint(&self) {
        let mut last = self.last_repaint.lock().unwrap();
        let elapsed = last.elapsed();
        if elapsed >= FRAME {
            *last = Instant::now();
            self.ctx.request_repaint();
        } else {
            self.ctx.request_repaint_after(FRAME - elapsed);
        }
    }
}

/// Receives events from `Term` and the reader thread.
#[derive(Clone)]
pub struct EventProxy(Arc<Shared>);

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let s = &self.0;
        match event {
            Event::Wakeup => {
                *s.last_output.lock().unwrap() = Instant::now();
                s.repaint();
            }
            Event::PtyWrite(text) => s.write(Cow::Owned(text.into_bytes())),
            Event::ColorRequest(index, format) => {
                s.write(Cow::Owned(format(s.palette.rgb(index)).into_bytes()));
            }
            Event::TextAreaSizeRequest(format) => {
                let size = *s.window_size.lock().unwrap();
                s.write(Cow::Owned(format(size).into_bytes()));
            }
            Event::Title(title) => {
                *s.title.lock().unwrap() = Some(title);
                s.repaint();
            }
            Event::ResetTitle => {
                *s.title.lock().unwrap() = None;
                s.repaint();
            }
            Event::ClipboardStore(_, text) => {
                *s.clipboard.lock().unwrap() = Some(text);
                s.repaint();
            }
            // Never let a program read the user's clipboard.
            Event::ClipboardLoad(..) => {}
            Event::ChildExit(status) => {
                *s.exit_code.lock().unwrap() = status.code();
            }
            Event::Exit => {
                s.exited.store(true, Ordering::SeqCst);
                s.ctx.request_repaint();
            }
            Event::Bell | Event::CursorBlinkingChange | Event::MouseCursorDirty => {}
        }
    }
}

type IoThread = JoinHandle<(EventLoop<tty::Pty, EventProxy>, State)>;

/// A terminal with a live (or finished) child process.
pub struct Terminal {
    pub(crate) term: Arc<FairMutex<Term<EventProxy>>>,
    shared: Arc<Shared>,
    size: GridSize,
    io_thread: Option<IoThread>,
    id: u64,
    pub(crate) view: ViewState,
}

impl Terminal {
    /// Start `options.program` (or the default shell) in a new PTY.
    pub fn spawn(ctx: &egui::Context, options: TerminalOptions) -> io::Result<Self> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);

        let size = GridSize { cols: 80, rows: 24 };
        let window_size = WindowSize {
            num_lines: 24,
            num_cols: 80,
            cell_width: 8,
            cell_height: 16,
        };

        let shared = Arc::new(Shared {
            ctx: ctx.clone(),
            sender: OnceLock::new(),
            palette: options.palette.clone(),
            exited: AtomicBool::new(false),
            exit_code: Mutex::new(None),
            title: Mutex::new(None),
            clipboard: Mutex::new(None),
            window_size: Mutex::new(window_size),
            last_output: Mutex::new(Instant::now()),
            last_repaint: Mutex::new(Instant::now() - FRAME),
        });
        let proxy = EventProxy(shared.clone());

        let config = term::Config {
            scrolling_history: options.scrollback,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, proxy.clone())));

        let mut env = options.env.clone();
        env.entry("TERM".into())
            .or_insert_with(|| "xterm-256color".into());
        env.entry("COLORTERM".into())
            .or_insert_with(|| "truecolor".into());
        // Say who we are, instead of passing on the parent terminal's name.
        env.entry("TERM_PROGRAM".into())
            .or_insert_with(|| "blaze".into());
        env.entry("TERM_PROGRAM_VERSION".into())
            .or_insert_with(|| env!("CARGO_PKG_VERSION").into());

        let program = options.program.clone().or_else(command::default_shell);
        let shell = match program {
            Some(p) => {
                let launch = command::launch(&p, &options.args)?;
                Some(tty::Shell::new(launch.program, launch.args))
            }
            None => None,
        };

        let pty_options = tty::Options {
            shell,
            working_directory: options.cwd.clone(),
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: false, // `command::launch` already quoted everything
        };
        let pty = tty::new(&pty_options, window_size, 0)?;

        let event_loop = EventLoop::new(term.clone(), proxy, pty, true, false)?;
        let _ = shared.sender.set(event_loop.channel());
        let io_thread = event_loop.spawn();

        Ok(Self {
            term,
            shared,
            size,
            io_thread: Some(io_thread),
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            view: ViewState::default(),
        })
    }

    /// Unique id, stable for the life of this terminal (used for egui ids).
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Send bytes to the program, as if typed.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.shared.write(bytes.into());
    }

    /// Resize the grid and the PTY. Does nothing if the size is unchanged.
    pub fn resize(&mut self, cols: usize, rows: usize, cell_width: f32, cell_height: f32) {
        let new = GridSize {
            cols: cols.max(2),
            rows: rows.max(1),
        };
        if new == self.size {
            return;
        }
        self.size = new;
        let window_size = WindowSize {
            num_lines: new.rows as u16,
            num_cols: new.cols as u16,
            cell_width: cell_width.round() as u16,
            cell_height: cell_height.round() as u16,
        };
        *self.shared.window_size.lock().unwrap() = window_size;
        self.term.lock().resize(new);
        if let Some(sender) = self.shared.sender.get() {
            let _ = sender.send(Msg::Resize(window_size));
        }
    }

    pub fn size(&self) -> GridSize {
        self.size
    }

    /// Scroll the view through the scrollback.
    pub fn scroll(&self, scroll: Scroll) {
        self.term.lock().scroll_display(scroll);
        self.shared.ctx.request_repaint();
    }

    /// Current terminal modes (bracketed paste, app cursor, mouse reporting, …).
    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    /// True while the child process is alive.
    pub fn is_running(&self) -> bool {
        !self.shared.exited.load(Ordering::SeqCst)
    }

    /// Exit code once the child has exited (not always known on Windows).
    pub fn exit_code(&self) -> Option<i32> {
        *self.shared.exit_code.lock().unwrap()
    }

    /// Window title set by the program (OSC 0/2), if any.
    pub fn title(&self) -> Option<String> {
        self.shared.title.lock().unwrap().clone()
    }

    /// When the program last printed something.
    pub fn last_output(&self) -> Instant {
        self.shared.last_output()
    }

    /// Text the program asked to copy (OSC 52). Taken once.
    pub(crate) fn take_clipboard(&self) -> Option<String> {
        self.shared.clipboard.lock().unwrap().take()
    }

    /// The link Ctrl+clicked (Cmd+click on macOS) since the last call. Taken once. Opening it
    /// is up to the caller: web links and project files alike.
    pub fn take_link_click(&mut self) -> Option<LinkTarget> {
        self.view.link_click.take()
    }

    pub fn palette(&self) -> &Palette {
        &self.shared.palette
    }

    /// The program's screen as plain text, one line per row (trailing spaces trimmed).
    /// Always the live bottom screen, even if the view is scrolled up into history.
    pub fn screen_text(&self) -> String {
        use alacritty_terminal::index::{Column, Line};
        use alacritty_terminal::term::cell::Flags;
        let term = self.term.lock();
        let grid = term.grid();
        let mut lines = Vec::with_capacity(grid.screen_lines());
        for row in 0..grid.screen_lines() {
            let cells = &grid[Line(row as i32)];
            let mut line = String::with_capacity(grid.columns());
            for col in 0..grid.columns() {
                let cell = &cells[Column(col)];
                if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    line.push(cell.c);
                }
            }
            line.truncate(line.trim_end().len());
            lines.push(line);
        }
        lines.join("\n")
    }

    /// Highlight every match of `pattern` in the scrollback (regex syntax: the caller escapes
    /// plain text, and sets case with `(?i)` or `(?-i)`). The newest match becomes the
    /// current one and is scrolled into view. `None` stops searching.
    pub fn set_search(&mut self, pattern: Option<&str>) -> Result<(), String> {
        // A bad pattern also stops the old search.
        self.view.search = None;
        let search = match pattern {
            Some(pattern) => {
                let mut search = Search::new(pattern)?;
                let mut term = self.term.lock();
                search.refind(&term);
                search.show_current(&mut term);
                search.output_seen = self.shared.last_output();
                Some(search)
            }
            None => None,
        };
        self.view.search = search;
        self.shared.ctx.request_repaint();
        Ok(())
    }

    /// A search is set (see [`Self::set_search`]).
    pub fn searching(&self) -> bool {
        self.view.search.is_some()
    }

    /// Where the search is. Finds again first if the program printed since, at most every
    /// 300 ms (asking for a repaint when it waits).
    pub fn search_status(&mut self) -> SearchStatus {
        let last = self.shared.last_output();
        let Some(search) = self.view.search.as_mut() else {
            return SearchStatus::default();
        };
        if last > search.output_seen {
            let since = search.found_at.elapsed();
            if since >= REFIND_EVERY {
                search.refind(&self.term.lock());
                search.output_seen = last;
            } else {
                self.shared.ctx.request_repaint_after(REFIND_EVERY - since);
            }
        }
        search.status()
    }

    /// Go to the next (down, newer) or previous match, wrapping, and scroll it into view.
    pub fn search_step(&mut self, forward: bool) {
        if let Some(search) = self.view.search.as_mut() {
            search.step(&mut self.term.lock(), forward);
            self.shared.ctx.request_repaint();
        }
    }

    /// Stop the reader thread, which closes the PTY and ends the child process.
    pub fn shutdown(&mut self) {
        if let Some(sender) = self.shared.sender.get() {
            let _ = sender.send(Msg::Shutdown);
        }
        // The reader thread stops without reporting an exit, so mark it here.
        if !self.shared.exited.swap(true, Ordering::SeqCst) {
            self.shared.ctx.request_repaint();
        }
        // Don't join here: closing a ConPTY can block briefly, and this may run on the UI
        // thread. The thread exits on its own once it sees `Shutdown`.
        self.io_thread.take();
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.shutdown();
    }
}
