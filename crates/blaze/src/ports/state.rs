//! The Dev servers tab's state: what to read and when, and what to ask before stopping.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::model::{Row, rows};
use crate::workers::ports::{Cmd, Event};

/// How often the ports are read while the tab shows.
pub const EVERY: Duration = Duration::from_secs(2);
/// The tab counts as showing this long after it was last drawn. Longer than [`EVERY`]:
/// an idle window is only drawn again when the next read is due.
pub const SEEN_FOR: Duration = Duration::from_secs(3);
/// A program asked to quit gets this long to leave before Force stop is offered.
pub const QUIT_TIME: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortsAction {
    /// Open the tab, or bring it to the front.
    Open,
    /// Open `http://localhost:<port>` in the browser.
    Browse(u16),
    /// Ask before stopping the row with this port and leading process.
    AskStop {
        port: u16,
        pid: u32,
    },
    Confirmed,
    Cancelled,
    /// Open or close the "Other" group.
    ToggleOther,
    Copy(String),
    DismissError,
}

/// The question before a program is stopped. Cancel is the default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StopQuestion {
    pub title: String,
    pub text: String,
    /// The label on the button that goes ahead.
    pub risky: String,
    pub focus_cancel: bool,
    pub port: u16,
    /// The processes the question is about, as (process id, start time): exactly these are
    /// ended, whatever holds the port by then.
    pub pids: Vec<(u32, u64)>,
}

pub struct PortsPanel {
    /// None until the first read is back.
    pub rows: Option<Vec<Row>>,
    /// Why the last read failed. The rows of the read before it stay.
    pub error: Option<String>,
    /// Why the last Stop failed.
    pub stop_error: Option<String>,
    pub other_open: bool,
    pub confirm: Option<StopQuestion>,
    /// When the tab was last drawn.
    last_seen: Option<Instant>,
    last_asked: Option<Instant>,
    /// A read is on its way.
    waiting: bool,
    /// The worker has been told the tab is hidden (or was never asked to read).
    resting: bool,
    /// Rows (port, leading process) whose program was asked to quit: when, and whether it
    /// was still listed [`QUIT_TIME`] later.
    asked_to_quit: HashMap<(u16, u32), (Instant, bool)>,
}

impl Default for PortsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl PortsPanel {
    pub fn new() -> Self {
        Self {
            rows: None,
            error: None,
            stop_error: None,
            other_open: false,
            confirm: None,
            last_seen: None,
            last_asked: None,
            waiting: false,
            resting: true,
            asked_to_quit: HashMap::new(),
        }
    }

    /// The tab was drawn.
    pub fn seen(&mut self, now: Instant) {
        self.last_seen = Some(now);
    }

    fn showing(&self, now: Instant) -> bool {
        self.last_seen
            .is_some_and(|seen| now.saturating_duration_since(seen) < SEEN_FOR)
    }

    /// What to ask the worker now: a read when one is due and the tab shows; one `Rest`
    /// when it stopped showing.
    pub fn requests(&mut self, now: Instant) -> Vec<Cmd> {
        if !self.showing(now) {
            if self.resting {
                return Vec::new();
            }
            self.resting = true;
            return vec![Cmd::Rest];
        }
        let due = self.last_asked.is_none_or(|asked| now >= asked + EVERY);
        if self.waiting || !due {
            return Vec::new();
        }
        self.waiting = true;
        self.resting = false;
        self.last_asked = Some(now);
        vec![Cmd::Scan]
    }

    /// When [`requests`](Self::requests) next has something to do; None while the tab is
    /// hidden, and while a read is on its way (its answer asks for a frame itself).
    pub fn next_due(&self, now: Instant) -> Option<Instant> {
        if !self.showing(now) || self.waiting {
            return None;
        }
        Some(self.last_asked.map_or(now, |asked| asked + EVERY))
    }

    pub fn apply(&mut self, event: Event, now: Instant) -> Vec<Cmd> {
        match event {
            Event::Scanned(Ok(found)) => {
                let rows = rows(found);
                let listed =
                    |port: u16, pid: u32| rows.iter().any(|r| (r.port, r.pid()) == (port, pid));
                self.asked_to_quit
                    .retain(|&(port, pid), _| listed(port, pid));
                for (asked, still_there) in self.asked_to_quit.values_mut() {
                    *still_there = now.saturating_duration_since(*asked) >= QUIT_TIME;
                }
                // A question is about the processes it named: it goes when they change.
                let still_asked =
                    |q: &StopQuestion| rows.iter().any(|r| r.port == q.port && r.pids == q.pids);
                if self.confirm.as_ref().is_some_and(|q| !still_asked(q)) {
                    self.confirm = None;
                }
                self.rows = Some(rows);
                self.error = None;
                self.waiting = false;
                Vec::new()
            }
            Event::Scanned(Err(e)) => {
                self.error = Some(e);
                self.waiting = false;
                Vec::new()
            }
            Event::Stopped {
                port,
                pids,
                force,
                result,
            } => {
                let row = pids.first().map(|&(pid, _)| (port, pid));
                match (result, row) {
                    // Asked to quit: Force stop is offered if it is still there after a
                    // while. (Windows ends programs the hard way at once.)
                    (Ok(()), Some(row)) if !force && !cfg!(windows) => {
                        self.asked_to_quit.insert(row, (now, false));
                    }
                    (Ok(()), _) => {}
                    (Err(e), _) => self.stop_error = Some(e),
                }
                // Show the result without waiting for the next turn.
                self.waiting = true;
                self.resting = false;
                self.last_asked = Some(now);
                vec![Cmd::Scan]
            }
        }
    }

    /// Run a click. `Open`, `Browse` and `Copy` are the app's to run.
    pub fn act(&mut self, action: PortsAction) -> Vec<Cmd> {
        match action {
            PortsAction::Open | PortsAction::Browse(_) | PortsAction::Copy(_) => {}
            PortsAction::AskStop { port, pid } => self.ask_stop(port, pid),
            PortsAction::Confirmed => {
                let Some(question) = self.confirm.take() else {
                    return Vec::new();
                };
                let force = question
                    .pids
                    .first()
                    .is_some_and(|&(pid, _)| self.force(question.port, pid));
                return vec![Cmd::Stop {
                    port: question.port,
                    pids: question.pids,
                    force,
                }];
            }
            PortsAction::Cancelled => self.confirm = None,
            PortsAction::ToggleOther => self.other_open = !self.other_open,
            PortsAction::DismissError => self.stop_error = None,
        }
        Vec::new()
    }

    /// The button of the row with this port and leading process reads "Force stop": the
    /// program was asked to quit and was still listed [`QUIT_TIME`] later.
    pub fn force(&self, port: u16, pid: u32) -> bool {
        self.asked_to_quit
            .get(&(port, pid))
            .is_some_and(|&(_, still_there)| still_there)
    }

    fn row(&self, port: u16, pid: u32) -> Option<&Row> {
        let rows = self.rows.as_ref()?;
        rows.iter().find(|r| (r.port, r.pid()) == (port, pid))
    }

    fn ask_stop(&mut self, port: u16, pid: u32) {
        let Some(row) = self.row(port, pid) else {
            return;
        };
        let verb = if self.force(port, pid) {
            "Force stop"
        } else {
            "Stop"
        };
        let text = match row.pids.len() - 1 {
            0 => format!(
                "{} (process {pid}) will be ended. Anything it hasn't saved is lost.",
                row.command
            ),
            more => format!(
                "{} (process {pid}) and {more} more will be ended. Anything they haven't saved is lost.",
                row.command
            ),
        };
        self.confirm = Some(StopQuestion {
            title: format!("{verb} {} on port {port}?", row.name),
            text,
            risky: verb.to_owned(),
            focus_cancel: true,
            port,
            pids: row.pids.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::scan::{Listening, Proc};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn node(port: u16, pid: u32, started: u64) -> Listening {
        Listening {
            port,
            local_only: true,
            proc: Proc {
                pid,
                name: "node".to_owned(),
                cmd: vec!["node".to_owned(), "server.js".to_owned()],
                cwd: None,
                memory: 10,
                started,
            },
        }
    }

    /// A scan that found "node" (process 7, started at 100) on each of `ports`.
    fn scanned(ports: &[u16]) -> Event {
        Event::Scanned(Ok(ports.iter().map(|&port| node(port, 7, 100)).collect()))
    }

    fn with_rows(ports: &[u16], now: Instant) -> PortsPanel {
        let mut p = PortsPanel::new();
        p.apply(scanned(ports), now);
        p
    }

    fn ask(port: u16) -> PortsAction {
        PortsAction::AskStop { port, pid: 7 }
    }

    fn stopped(port: u16, force: bool, result: Result<(), &str>) -> Event {
        Event::Stopped {
            port,
            pids: vec![(7, 100)],
            force,
            result: result.map_err(str::to_owned),
        }
    }

    #[test]
    fn reads_every_two_seconds_only_while_seen() {
        let t0 = Instant::now();
        let mut p = PortsPanel::new();
        assert!(p.requests(t0).is_empty(), "never drawn: nothing is read");
        p.seen(t0);
        assert_eq!(p.requests(t0), [Cmd::Scan]);
        assert!(p.requests(t0 + ms(100)).is_empty(), "one read at a time");
        p.apply(scanned(&[3000]), t0 + ms(150));
        assert!(p.requests(t0 + ms(1900)).is_empty());
        assert_eq!(p.next_due(t0 + ms(1900)), Some(t0 + EVERY));
        p.seen(t0 + ms(1900));
        assert_eq!(p.requests(t0 + ms(2000)), [Cmd::Scan]);
        p.apply(scanned(&[3000]), t0 + ms(2100));
        // Hidden: one Rest, then silence.
        assert_eq!(p.requests(t0 + ms(6000)), [Cmd::Rest]);
        assert!(p.requests(t0 + ms(9000)).is_empty());
        assert_eq!(p.next_due(t0 + ms(9000)), None);
    }

    /// A read that takes long (or a worker that died) must not make Blaze redraw non-stop:
    /// the answer itself asks for the next frame.
    #[test]
    fn nothing_is_due_while_a_read_is_on_its_way() {
        let t0 = Instant::now();
        let mut p = PortsPanel::new();
        p.seen(t0);
        assert_eq!(p.requests(t0), [Cmd::Scan]);
        p.seen(t0 + ms(2500));
        assert_eq!(p.next_due(t0 + ms(2500)), None);
        p.apply(scanned(&[3000]), t0 + ms(2600));
        assert_eq!(p.next_due(t0 + ms(2600)), Some(t0 + EVERY));
    }

    #[test]
    fn a_failed_read_keeps_the_rows_and_retries() {
        let t0 = Instant::now();
        let mut p = PortsPanel::new();
        p.seen(t0);
        p.requests(t0);
        p.apply(scanned(&[3000]), t0);
        p.seen(t0 + ms(2000));
        p.requests(t0 + ms(2000));
        let failed = Event::Scanned(Err("Couldn't read the open ports: x".into()));
        p.apply(failed, t0 + ms(2000));
        assert_eq!(p.error.as_deref(), Some("Couldn't read the open ports: x"));
        assert_eq!(p.rows.as_ref().unwrap().len(), 1);
        p.seen(t0 + ms(4000));
        assert_eq!(p.requests(t0 + ms(4000)), [Cmd::Scan]);
        p.apply(scanned(&[3000]), t0 + ms(4000));
        assert_eq!(p.error, None);
    }

    #[test]
    fn stop_asks_first_and_cancel_does_nothing() {
        let mut p = with_rows(&[5173], Instant::now());
        assert!(p.act(ask(5173)).is_empty());
        let q = p.confirm.clone().unwrap();
        assert_eq!(
            (q.title.as_str(), q.risky.as_str(), q.focus_cancel, q.port),
            ("Stop node on port 5173?", "Stop", true, 5173)
        );
        assert_eq!(
            q.text,
            "node server.js (process 7) will be ended. Anything it hasn't saved is lost."
        );
        assert!(p.act(PortsAction::Cancelled).is_empty());
        assert_eq!(p.confirm, None);
    }

    #[test]
    fn confirmed_stops_the_ports_processes_then_reads_again() {
        let t0 = Instant::now();
        let mut p = with_rows(&[5173], t0);
        p.act(ask(5173));
        assert_eq!(
            p.act(PortsAction::Confirmed),
            [Cmd::Stop {
                port: 5173,
                pids: vec![(7, 100)],
                force: false
            }]
        );
        assert_eq!(p.confirm, None);
        assert_eq!(p.apply(stopped(5173, false, Ok(())), t0), [Cmd::Scan]);
    }

    /// The question named process 7. If the server restarted (or another program took the
    /// port) while the question was open, Confirm must not end the newcomer.
    #[test]
    fn the_question_goes_when_its_processes_change() {
        let t0 = Instant::now();
        let mut p = with_rows(&[5173], t0);
        p.act(ask(5173));
        p.apply(Event::Scanned(Ok(vec![node(5173, 8, 900)])), t0);
        assert_eq!(p.confirm, None);
        assert!(p.act(PortsAction::Confirmed).is_empty());
    }

    /// Two programs on one port number are two rows: each is asked about by its own id.
    #[test]
    fn stop_ends_only_the_row_that_was_asked_about() {
        let t0 = Instant::now();
        let mut p = PortsPanel::new();
        let mut airplay = node(5000, 40, 10);
        airplay.proc.name = "ControlCenter".to_owned();
        p.apply(Event::Scanned(Ok(vec![airplay, node(5000, 90, 500)])), t0);
        p.act(PortsAction::AskStop {
            port: 5000,
            pid: 90,
        });
        assert_eq!(p.confirm.as_ref().unwrap().title, "Stop node on port 5000?");
        assert_eq!(
            p.act(PortsAction::Confirmed),
            [Cmd::Stop {
                port: 5000,
                pids: vec![(90, 500)],
                force: false
            }]
        );
    }

    #[test]
    fn a_failed_stop_is_shown_and_can_be_dismissed() {
        let t0 = Instant::now();
        let mut p = with_rows(&[80], t0);
        p.act(ask(80));
        p.act(PortsAction::Confirmed);
        let failed = stopped(80, false, Err("Blaze isn't allowed to stop node."));
        p.apply(failed, t0);
        assert_eq!(
            p.stop_error.as_deref(),
            Some("Blaze isn't allowed to stop node.")
        );
        p.apply(scanned(&[80]), t0 + QUIT_TIME + ms(500));
        assert!(!p.force(80, 7), "it was never asked to quit");
        p.act(PortsAction::DismissError);
        assert_eq!(p.stop_error, None);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_server_that_ignores_quit_gets_force_stop_after_a_while() {
        let t0 = Instant::now();
        let mut p = with_rows(&[5173], t0);
        p.act(ask(5173));
        p.act(PortsAction::Confirmed);
        p.apply(stopped(5173, false, Ok(())), t0);
        // However many reads come back, it gets time to shut down.
        p.apply(scanned(&[5173]), t0 + ms(50));
        p.apply(scanned(&[5173]), t0 + ms(2000));
        assert!(!p.force(5173, 7), "it may still be shutting down");
        p.apply(scanned(&[5173]), t0 + QUIT_TIME);
        assert!(p.force(5173, 7), "still listed after the wait");
        p.act(ask(5173));
        let q = p.confirm.clone().unwrap();
        assert_eq!(
            (q.title.as_str(), q.risky.as_str()),
            ("Force stop node on port 5173?", "Force stop")
        );
        assert_eq!(
            p.act(PortsAction::Confirmed),
            [Cmd::Stop {
                port: 5173,
                pids: vec![(7, 100)],
                force: true
            }]
        );
        p.apply(stopped(5173, true, Ok(())), t0 + QUIT_TIME);
        p.apply(scanned(&[]), t0 + QUIT_TIME + ms(100));
        assert!(!p.force(5173, 7));
    }

    /// Another program that takes the port right after is not offered Force stop.
    #[cfg(not(windows))]
    #[test]
    fn force_stop_is_for_the_program_that_was_asked_to_quit() {
        let t0 = Instant::now();
        let mut p = with_rows(&[5173], t0);
        p.act(ask(5173));
        p.act(PortsAction::Confirmed);
        p.apply(stopped(5173, false, Ok(())), t0);
        p.apply(Event::Scanned(Ok(vec![node(5173, 8, 900)])), t0 + QUIT_TIME);
        assert!(!p.force(5173, 8));
        assert!(!p.force(5173, 7));
    }

    #[cfg(windows)]
    #[test]
    fn windows_never_offers_force_stop() {
        let t0 = Instant::now();
        let mut p = with_rows(&[5173], t0);
        p.act(ask(5173));
        p.act(PortsAction::Confirmed);
        p.apply(stopped(5173, false, Ok(())), t0);
        p.apply(scanned(&[5173]), t0 + QUIT_TIME + ms(100));
        assert!(!p.force(5173, 7));
    }

    #[test]
    fn a_port_that_left_the_list_is_not_stopped() {
        let t0 = Instant::now();
        let mut p = with_rows(&[5173], t0);
        p.act(ask(5173));
        p.apply(scanned(&[]), t0);
        assert_eq!(p.confirm, None, "the question goes with its row");
        assert!(p.act(PortsAction::Confirmed).is_empty());
    }

    #[test]
    fn several_processes_are_named_in_the_question() {
        let t0 = Instant::now();
        let mut p = PortsPanel::new();
        let found = vec![node(3000, 7, 100), node(3000, 8, 150)];
        p.apply(Event::Scanned(Ok(found)), t0);
        p.act(ask(3000));
        assert_eq!(
            p.confirm.as_ref().unwrap().text,
            "node server.js (process 7) and 1 more will be ended. Anything they haven't saved is lost."
        );
        assert_eq!(
            p.act(PortsAction::Confirmed),
            [Cmd::Stop {
                port: 3000,
                pids: vec![(7, 100), (8, 150)],
                force: false
            }]
        );
    }

    #[test]
    fn other_starts_closed_and_toggles() {
        let mut p = PortsPanel::new();
        assert!(!p.other_open);
        p.act(PortsAction::ToggleOther);
        assert!(p.other_open);
    }
}
