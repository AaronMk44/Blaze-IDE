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
/// A program asked to quit gets this many reads to leave before Force stop is offered.
const READS_TO_QUIT: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortsAction {
    /// Open the tab, or bring it to the front.
    Open,
    /// Open `http://localhost:<port>` in the browser.
    Browse(u16),
    AskStop(u16),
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
    /// Ports whose program was asked to quit, with the reads that still listed it since.
    asked_to_quit: HashMap<u16, u8>,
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
    /// hidden.
    pub fn next_due(&self, now: Instant) -> Option<Instant> {
        if !self.showing(now) {
            return None;
        }
        Some(self.last_asked.map_or(now, |asked| asked + EVERY))
    }

    pub fn apply(&mut self, event: Event) -> Vec<Cmd> {
        match event {
            Event::Scanned(Ok(found)) => {
                let rows = rows(found);
                let listed = |port: u16| rows.iter().any(|r| r.port == port);
                self.asked_to_quit.retain(|&port, _| listed(port));
                for reads in self.asked_to_quit.values_mut() {
                    *reads = reads.saturating_add(1);
                }
                if self.confirm.as_ref().is_some_and(|q| !listed(q.port)) {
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
            Event::Stopped { port, result } => {
                match result {
                    // Windows ends programs the hard way at once: nothing to force later.
                    Ok(()) if !cfg!(windows) => {
                        self.asked_to_quit.insert(port, 0);
                    }
                    Ok(()) => {}
                    Err(e) => self.stop_error = Some(e),
                }
                // Show the result without waiting for the next turn.
                self.waiting = true;
                self.resting = false;
                vec![Cmd::Scan]
            }
        }
    }

    /// Run a click. `Open`, `Browse` and `Copy` are the app's to run.
    pub fn act(&mut self, action: PortsAction) -> Vec<Cmd> {
        match action {
            PortsAction::Open | PortsAction::Browse(_) | PortsAction::Copy(_) => {}
            PortsAction::AskStop(port) => self.ask_stop(port),
            PortsAction::Confirmed => {
                let Some(question) = self.confirm.take() else {
                    return Vec::new();
                };
                let Some(row) = self.row(question.port) else {
                    return Vec::new();
                };
                return vec![Cmd::Stop {
                    port: row.port,
                    pids: row.pids.clone(),
                    force: self.force(row.port),
                }];
            }
            PortsAction::Cancelled => self.confirm = None,
            PortsAction::ToggleOther => self.other_open = !self.other_open,
            PortsAction::DismissError => self.stop_error = None,
        }
        Vec::new()
    }

    /// The row's button reads "Force stop": its program was asked to quit and is still
    /// listed.
    pub fn force(&self, port: u16) -> bool {
        self.asked_to_quit
            .get(&port)
            .is_some_and(|&reads| reads >= READS_TO_QUIT)
    }

    fn row(&self, port: u16) -> Option<&Row> {
        self.rows.as_ref()?.iter().find(|r| r.port == port)
    }

    fn ask_stop(&mut self, port: u16) {
        let Some(row) = self.row(port) else {
            return;
        };
        let verb = if self.force(port) {
            "Force stop"
        } else {
            "Stop"
        };
        let (pid, _) = row.pids[0];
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

    /// A scan that found "node" (process 7, started at 100) on each of `ports`.
    fn scanned(ports: &[u16]) -> Event {
        let found = ports
            .iter()
            .map(|&port| Listening {
                port,
                local_only: true,
                proc: Proc {
                    pid: 7,
                    name: "node".to_owned(),
                    cmd: vec!["node".to_owned(), "server.js".to_owned()],
                    cwd: None,
                    memory: 10,
                    started: 100,
                },
            })
            .collect();
        Event::Scanned(Ok(found))
    }

    fn with_rows(ports: &[u16]) -> PortsPanel {
        let mut p = PortsPanel::new();
        p.apply(scanned(ports));
        p
    }

    #[test]
    fn reads_every_two_seconds_only_while_seen() {
        let t0 = Instant::now();
        let mut p = PortsPanel::new();
        assert!(p.requests(t0).is_empty(), "never drawn: nothing is read");
        p.seen(t0);
        assert_eq!(p.requests(t0), [Cmd::Scan]);
        assert!(p.requests(t0 + ms(100)).is_empty(), "one read at a time");
        p.apply(scanned(&[3000]));
        assert!(p.requests(t0 + ms(1900)).is_empty());
        assert_eq!(p.next_due(t0 + ms(1900)), Some(t0 + EVERY));
        p.seen(t0 + ms(1900));
        assert_eq!(p.requests(t0 + ms(2000)), [Cmd::Scan]);
        p.apply(scanned(&[3000]));
        // Hidden: one Rest, then silence.
        assert_eq!(p.requests(t0 + ms(6000)), [Cmd::Rest]);
        assert!(p.requests(t0 + ms(9000)).is_empty());
        assert_eq!(p.next_due(t0 + ms(9000)), None);
    }

    #[test]
    fn a_failed_read_keeps_the_rows_and_retries() {
        let t0 = Instant::now();
        let mut p = PortsPanel::new();
        p.seen(t0);
        p.requests(t0);
        p.apply(scanned(&[3000]));
        p.seen(t0 + ms(2000));
        p.requests(t0 + ms(2000));
        p.apply(Event::Scanned(
            Err("Couldn't read the open ports: x".into()),
        ));
        assert_eq!(p.error.as_deref(), Some("Couldn't read the open ports: x"));
        assert_eq!(p.rows.as_ref().unwrap().len(), 1);
        p.seen(t0 + ms(4000));
        assert_eq!(p.requests(t0 + ms(4000)), [Cmd::Scan]);
        p.apply(scanned(&[3000]));
        assert_eq!(p.error, None);
    }

    #[test]
    fn stop_asks_first_and_cancel_does_nothing() {
        let mut p = with_rows(&[5173]);
        assert!(p.act(PortsAction::AskStop(5173)).is_empty());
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
        let mut p = with_rows(&[5173]);
        p.act(PortsAction::AskStop(5173));
        assert_eq!(
            p.act(PortsAction::Confirmed),
            [Cmd::Stop {
                port: 5173,
                pids: vec![(7, 100)],
                force: false
            }]
        );
        assert_eq!(p.confirm, None);
        let stopped = Event::Stopped {
            port: 5173,
            result: Ok(()),
        };
        assert_eq!(p.apply(stopped), [Cmd::Scan]);
    }

    #[test]
    fn a_failed_stop_is_shown_and_can_be_dismissed() {
        let mut p = with_rows(&[80]);
        p.act(PortsAction::AskStop(80));
        p.act(PortsAction::Confirmed);
        p.apply(Event::Stopped {
            port: 80,
            result: Err("Blaze isn't allowed to stop node.".into()),
        });
        assert_eq!(
            p.stop_error.as_deref(),
            Some("Blaze isn't allowed to stop node.")
        );
        assert!(!p.force(80), "it was never asked to quit");
        p.act(PortsAction::DismissError);
        assert_eq!(p.stop_error, None);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_server_that_ignores_quit_gets_force_stop() {
        let mut p = with_rows(&[5173]);
        p.act(PortsAction::AskStop(5173));
        p.act(PortsAction::Confirmed);
        p.apply(Event::Stopped {
            port: 5173,
            result: Ok(()),
        });
        p.apply(scanned(&[5173]));
        assert!(!p.force(5173), "it may still be shutting down");
        p.apply(scanned(&[5173]));
        assert!(p.force(5173), "still listed two reads later");
        p.act(PortsAction::AskStop(5173));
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
        p.apply(Event::Stopped {
            port: 5173,
            result: Ok(()),
        });
        p.apply(scanned(&[]));
        assert!(!p.force(5173));
    }

    #[cfg(windows)]
    #[test]
    fn windows_never_offers_force_stop() {
        let mut p = with_rows(&[5173]);
        p.act(PortsAction::AskStop(5173));
        p.act(PortsAction::Confirmed);
        p.apply(Event::Stopped {
            port: 5173,
            result: Ok(()),
        });
        p.apply(scanned(&[5173]));
        p.apply(scanned(&[5173]));
        assert!(!p.force(5173));
    }

    #[test]
    fn a_port_that_left_the_list_is_not_stopped() {
        let mut p = with_rows(&[5173]);
        p.act(PortsAction::AskStop(5173));
        p.apply(scanned(&[]));
        assert_eq!(p.confirm, None, "the question goes with its row");
        assert!(p.act(PortsAction::Confirmed).is_empty());
    }

    #[test]
    fn several_processes_are_named_in_the_question() {
        let mut p = PortsPanel::new();
        let Event::Scanned(Ok(mut found)) = scanned(&[3000]) else {
            unreachable!()
        };
        let mut worker = found[0].clone();
        worker.proc.pid = 8;
        worker.proc.started = 150;
        found.push(worker);
        p.apply(Event::Scanned(Ok(found)));
        p.act(PortsAction::AskStop(3000));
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
