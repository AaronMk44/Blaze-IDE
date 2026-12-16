//! Reads the listening ports and stops programs for the Dev servers tab, on its own thread:
//! neither may hold up a frame.

use crossbeam_channel::{Receiver, Sender};

use crate::ports::scan::{Listening, Scanner};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Read the listening ports.
    Scan,
    /// End the processes holding `port`: each is (process id, start time).
    Stop {
        port: u16,
        pids: Vec<(u32, u64)>,
        force: bool,
    },
    /// The tab is hidden: let go of what reading needs, until the next `Scan`.
    Rest,
}

#[derive(Debug)]
pub enum Event {
    Scanned(Result<Vec<Listening>, String>),
    /// A `Stop` was run: its port, processes and `force`, and how it went.
    Stopped {
        port: u16,
        pids: Vec<(u32, u64)>,
        force: bool,
        /// The first process that couldn't be ended, if any.
        result: Result<(), String>,
    },
}

pub struct PortsWorker {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
}

pub fn spawn(ctx: egui::Context) -> PortsWorker {
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded::<Cmd>();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let started = std::thread::Builder::new()
        .name("blaze-ports".into())
        .spawn(move || {
            let mut scanner: Option<Scanner> = None;
            for cmd in cmd_rx {
                let event = match cmd {
                    Cmd::Scan => Event::Scanned(scanner.get_or_insert_with(Scanner::new).scan()),
                    Cmd::Stop { port, pids, force } => {
                        let scanner = scanner.get_or_insert_with(Scanner::new);
                        let mut result = Ok(());
                        for &(pid, started) in &pids {
                            let stopped = scanner.stop(pid, started, force);
                            if result.is_ok() {
                                result = stopped;
                            }
                        }
                        Event::Stopped {
                            port,
                            pids,
                            force,
                            result,
                        }
                    }
                    Cmd::Rest => {
                        scanner = None;
                        continue;
                    }
                };
                if event_tx.send(event).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
    if let Err(e) = started {
        log::warn!("no Dev servers tab: {e}");
    }
    PortsWorker {
        tx: cmd_tx,
        rx: event_rx,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_worker_scans_and_answers() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let worker = spawn(egui::Context::default());
        worker.tx.send(Cmd::Scan).unwrap();
        let Event::Scanned(Ok(found)) = worker.rx.recv_timeout(Duration::from_secs(20)).unwrap()
        else {
            panic!("no scan")
        };
        assert!(found.iter().any(|l| l.port == port));
    }

    #[test]
    fn the_worker_stops_a_process_and_says_so() {
        let mut child = if cfg!(windows) {
            std::process::Command::new("ping")
                .args(["-n", "30", "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .spawn()
        } else {
            std::process::Command::new("sleep").arg("30").spawn()
        }
        .expect("start a child that waits");
        let worker = spawn(egui::Context::default());
        // A wrong start time: the worker must refuse and report it.
        let stop = Cmd::Stop {
            port: 1234,
            pids: vec![(child.id(), 1)],
            force: false,
        };
        worker.tx.send(stop).unwrap();
        let Event::Stopped {
            port,
            pids,
            force,
            result,
        } = worker.rx.recv_timeout(Duration::from_secs(20)).unwrap()
        else {
            panic!("no answer")
        };
        assert_eq!((port, pids, force), (1234, vec![(child.id(), 1)], false));
        assert_eq!(result, Err("That program has already ended.".to_owned()));
        let _ = child.kill();
        let _ = child.wait();
    }
}
