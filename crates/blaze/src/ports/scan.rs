//! Reads the system: every process listening on a TCP port, and ends one when asked.

use std::collections::BTreeMap;
use std::path::PathBuf;

use listeners::{Protocol, SocketState};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System, UpdateKind};

/// A process as far as it could be read. Unknown parts are empty, `None` or 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    /// The command line; the first item is the program.
    pub cmd: Vec<String>,
    /// The folder it was started in.
    pub cwd: Option<PathBuf>,
    /// Bytes.
    pub memory: u64,
    /// Seconds since the Unix epoch; 0 when unknown.
    pub started: u64,
}

/// One process listening on one TCP port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listening {
    pub port: u16,
    /// Every address it listens on for this port is a loopback address.
    pub local_only: bool,
    pub proc: Proc,
}

/// Reads processes through sysinfo, which is only set up at the first use.
#[derive(Default)]
pub struct Scanner {
    system: Option<System>,
}

impl Scanner {
    pub fn new() -> Self {
        Self::default()
    }

    fn system(&mut self) -> Result<&mut System, String> {
        if self.system.is_none() {
            let system =
                System::new().map_err(|e| format!("Couldn't read the running programs: {e}"))?;
            self.system = Some(system);
        }
        Ok(self.system.as_mut().expect("just set"))
    }

    /// Read `pids` again: only what the tab shows, and the slow parts only once.
    fn refresh(&mut self, pids: &[Pid]) -> Result<&System, String> {
        let system = self.system()?;
        let kind = ProcessRefreshKind::nothing()
            .with_memory()
            .with_cwd(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(pids), true, kind);
        Ok(system)
    }

    /// Every process listening on a TCP port: one entry per (pid, port), sorted by port,
    /// then pid.
    pub fn scan(&mut self) -> Result<Vec<Listening>, String> {
        let all = listeners::get_all().map_err(|e| format!("Couldn't read the open ports: {e}"))?;
        // (port, pid) -> (name, every address is loopback)
        let mut found: BTreeMap<(u16, u32), (String, bool)> = BTreeMap::new();
        for listener in all {
            let port = listener.socket.port();
            if listener.protocol != Protocol::TCP
                || listener.state != SocketState::Listen
                || port == 0
            {
                continue;
            }
            let local = listener.socket.ip().is_loopback();
            found
                .entry((port, listener.process.pid))
                .and_modify(|(_, all_local)| *all_local &= local)
                .or_insert((listener.process.name, local));
        }
        let mut pids: Vec<Pid> = found.keys().map(|&(_, pid)| Pid::from_u32(pid)).collect();
        pids.sort_unstable();
        pids.dedup();
        let system = self.refresh(&pids)?;
        Ok(found
            .into_iter()
            .map(|((port, pid), (name, local_only))| Listening {
                port,
                local_only,
                proc: proc_from(pid, &name, system.process(Pid::from_u32(pid))),
            })
            .collect())
    }

    /// When the process `pid` started, if it runs.
    #[cfg(test)]
    fn start_time(&mut self, pid: u32) -> Option<u64> {
        let pid = Pid::from_u32(pid);
        let system = self.refresh(&[pid]).ok()?;
        system.process(pid).map(|p| p.start_time())
    }

    /// End the process `pid`, if it is still the one that started at `started` (process ids
    /// are used again). A process that is already gone is fine. Without `force`, macOS and
    /// Linux ask it to quit; Windows only has the hard way.
    pub fn stop(&mut self, pid: u32, started: u64, force: bool) -> Result<(), String> {
        let id = Pid::from_u32(pid);
        let system = self.refresh(&[id])?;
        let Some(process) = system.process(id) else {
            return Ok(());
        };
        if process.start_time() != started {
            return Err("That program has already ended.".to_owned());
        }
        let sent = if force || cfg!(windows) {
            process.kill()
        } else {
            process
                .kill_with(Signal::Term)
                .unwrap_or_else(|| process.kill())
        };
        if sent {
            Ok(())
        } else {
            let name = process.name().to_string_lossy();
            Err(format!("Blaze isn't allowed to stop {name}."))
        }
    }
}

/// What is known about a process: `process` is sysinfo's reading, if it has one (it has
/// none for processes Blaze isn't allowed to look at); `name` is the port reader's.
fn proc_from(pid: u32, name: &str, process: Option<&sysinfo::Process>) -> Proc {
    let Some(process) = process else {
        return Proc {
            pid,
            name: name.to_owned(),
            cmd: Vec::new(),
            cwd: None,
            memory: 0,
            started: 0,
        };
    };
    let own_name = process.name().to_string_lossy();
    Proc {
        pid,
        name: if own_name.is_empty() {
            name.to_owned()
        } else {
            own_name.into_owned()
        },
        cmd: process
            .cmd()
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect(),
        cwd: process.cwd().map(PathBuf::from),
        memory: process.memory(),
        started: process.start_time(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A child that just waits.
    fn sleeper() -> std::process::Child {
        let mut command = if cfg!(windows) {
            let mut c = std::process::Command::new("ping");
            c.args(["-n", "30", "127.0.0.1"]);
            c
        } else {
            let mut c = std::process::Command::new("sleep");
            c.arg("30");
            c
        };
        command
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("start a child that waits")
    }

    #[test]
    fn finds_a_listener_of_this_process() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let found = Scanner::new().scan().unwrap();
        let mine = found
            .iter()
            .find(|l| l.port == port)
            .expect("our port is listed");
        assert_eq!(mine.proc.pid, std::process::id());
        assert!(mine.local_only);
        assert!(mine.proc.started > 0);
        assert!(mine.proc.memory > 0);
        let cwd = std::env::current_dir().unwrap();
        assert!(blaze_sessions::paths::same_path(
            mine.proc.cwd.as_deref().unwrap(),
            &cwd
        ));
    }

    #[test]
    fn a_port_open_to_the_network_is_not_local_only() {
        let socket = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let found = Scanner::new().scan().unwrap();
        assert!(!found.iter().find(|l| l.port == port).unwrap().local_only);
    }

    #[test]
    fn an_unknown_process_keeps_its_name() {
        let p = proc_from(4, "System", None);
        assert_eq!(
            (p.pid, p.name.as_str(), p.cwd, p.memory, p.started),
            (4, "System", None, 0, 0)
        );
    }

    #[test]
    fn stop_refuses_a_different_start_time() {
        let mut child = sleeper();
        let err = Scanner::new().stop(child.id(), 1, false).unwrap_err();
        assert_eq!(err, "That program has already ended.");
        assert!(child.try_wait().unwrap().is_none(), "still running");
        let _ = child.kill();
    }

    #[test]
    fn stop_ends_the_process() {
        let mut child = sleeper();
        let mut scanner = Scanner::new();
        let started = scanner.start_time(child.id()).unwrap();
        scanner.stop(child.id(), started, false).unwrap();
        assert!(!child.wait().unwrap().success());
    }

    #[test]
    fn stopping_a_gone_process_is_fine() {
        let mut child = sleeper();
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(Scanner::new().stop(child.id(), 123, false), Ok(()));
    }
}
