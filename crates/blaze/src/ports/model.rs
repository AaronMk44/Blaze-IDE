//! From what the system says to what the tab shows: one row per port, grouped by project.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use blaze_sessions::paths::normalize;

use super::scan::Listening;
#[cfg(test)]
use super::scan::Proc;

/// The longest command text a row shows.
const COMMAND_CHARS: usize = 40;

/// One port and the program holding it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub port: u16,
    /// The leading process's name, without `.exe`.
    pub name: String,
    /// Its command, shortened (see [`short_command`]).
    pub command: String,
    /// Its whole command line.
    pub full_command: String,
    /// The folder it was started in.
    pub cwd: Option<PathBuf>,
    /// Every process holding the port, as (process id, start time). The leading one, the
    /// oldest, is first.
    pub pids: Vec<(u32, u64)>,
    /// Bytes, of all of them together.
    pub memory: u64,
    /// When the leading process started: seconds since the Unix epoch, 0 when unknown.
    pub started: u64,
    /// Other machines can reach the port: it isn't bound to this machine only.
    pub network: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    /// The project open in Blaze.
    Current,
    Project,
    /// Outside every project, or started in a folder Blaze can't read.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub kind: GroupKind,
    pub rows: Vec<Row>,
}

impl Row {
    /// The leading process's id. With the port, it names the row.
    pub fn pid(&self) -> u32 {
        self.pids[0].0
    }
}

/// One row per port and program, sorted by port. Processes of one program sharing a port
/// (a server and its workers) become one row led by the oldest of them. Different programs
/// on one port number (one on `127.0.0.1`, one on every address) stay apart: stopping one
/// must never end the other.
pub fn rows(listening: Vec<Listening>) -> Vec<Row> {
    let mut by_port: BTreeMap<(u16, String), Vec<Listening>> = BTreeMap::new();
    for l in listening {
        let key = (l.port, l.proc.name.to_lowercase());
        by_port.entry(key).or_default().push(l);
    }
    by_port
        .into_iter()
        .map(|((port, _), mut holders)| {
            // Oldest first; an unknown start time (0) goes last.
            holders.sort_by_key(|l| (l.proc.started == 0, l.proc.started, l.proc.pid));
            let lead = &holders[0].proc;
            let name = strip_exe(&lead.name).to_owned();
            Row {
                port,
                command: short_command(&lead.name, &lead.cmd),
                full_command: if lead.cmd.is_empty() {
                    name.clone()
                } else {
                    lead.cmd.join(" ")
                },
                name,
                cwd: holders.iter().find_map(|l| l.proc.cwd.clone()),
                pids: holders
                    .iter()
                    .map(|l| (l.proc.pid, l.proc.started))
                    .collect(),
                memory: holders.iter().map(|l| l.proc.memory).sum(),
                started: lead.started,
                network: holders.iter().any(|l| !l.local_only),
            }
        })
        .collect()
}

/// The rows by project. A row belongs to the project whose folder holds the folder its
/// program was started in; when project folders nest, the deepest wins. `projects` are
/// (name, folder) and `current` is the open project's folder. Order: the current project,
/// the other projects by name, then "Other". Groups without rows are left out.
pub fn groups(rows: &[Row], projects: &[(String, PathBuf)], current: Option<&Path>) -> Vec<Group> {
    let folders: Vec<String> = projects.iter().map(|(_, path)| normalize(path)).collect();
    let current = current.map(normalize);
    let mut by_project: Vec<Vec<Row>> = vec![Vec::new(); projects.len()];
    let mut other = Vec::new();
    for row in rows {
        let cwd = row.cwd.as_deref().map(normalize);
        let home = cwd.and_then(|cwd| {
            (0..folders.len())
                .filter(|&i| Path::new(&cwd).starts_with(Path::new(&folders[i])))
                .max_by_key(|&i| folders[i].len())
        });
        match home {
            Some(i) => by_project[i].push(row.clone()),
            None => other.push(row.clone()),
        }
    }
    let mut order: Vec<usize> = (0..projects.len()).collect();
    order.sort_by_key(|&i| {
        let is_current = current.as_deref() == Some(folders[i].as_str());
        (!is_current, projects[i].0.to_lowercase())
    });
    let mut groups: Vec<Group> = order
        .into_iter()
        .map(|i| Group {
            title: projects[i].0.clone(),
            kind: if current.as_deref() == Some(folders[i].as_str()) {
                GroupKind::Current
            } else {
                GroupKind::Project
            },
            rows: std::mem::take(&mut by_project[i]),
        })
        .collect();
    groups.push(Group {
        title: "Other".to_owned(),
        kind: GroupKind::Other,
        rows: other,
    });
    groups.retain(|g| !g.rows.is_empty());
    groups
}

fn strip_exe(name: &str) -> &str {
    match name.len().checked_sub(4) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".exe") => {
            &name[..at]
        }
        _ => name,
    }
}

/// A command short enough for a row: the program's name, then its first two arguments
/// that aren't flags, each without its folders. `node C:\app\node_modules\vite\bin\vite.js`
/// reads `node vite.js`.
pub fn short_command(name: &str, cmd: &[String]) -> String {
    let mut text = strip_exe(name).to_owned();
    let args = cmd
        .iter()
        .skip(1)
        .filter(|arg| !arg.is_empty() && !arg.starts_with('-') && !is_windows_switch(arg));
    for arg in args.take(2) {
        let last = arg.rsplit(['/', '\\']).find(|part| !part.is_empty());
        text.push(' ');
        text.push_str(last.unwrap_or(arg));
    }
    if text.chars().count() > COMMAND_CHARS {
        text = text.chars().take(COMMAND_CHARS - 1).collect();
        text.push('…');
    }
    text
}

/// `/prefetch:14`: on Windows a lone `/word` is a switch, not a path.
fn is_windows_switch(arg: &str) -> bool {
    cfg!(windows) && arg.starts_with('/') && !arg[1..].contains(['/', '\\'])
}

/// How long something has run, in one unit: "<1 min", "12 min", "2 h", "3 days".
pub fn running_for(seconds: u64) -> String {
    match seconds {
        0..60 => "<1 min".to_owned(),
        60..3600 => format!("{} min", seconds / 60),
        3600..86_400 => format!("{} h", seconds / 3600),
        86_400..172_800 => "1 day".to_owned(),
        _ => format!("{} days", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(path: &str) -> PathBuf {
        PathBuf::from(path)
    }

    fn listening(
        port: u16,
        pid: u32,
        started: u64,
        cwd: Option<&str>,
        local_only: bool,
    ) -> Listening {
        Listening {
            port,
            local_only,
            proc: Proc {
                pid,
                name: "node".to_owned(),
                cmd: vec!["node".to_owned(), "server.js".to_owned()],
                cwd: cwd.map(PathBuf::from),
                memory: 10,
                started,
            },
        }
    }

    #[test]
    fn processes_sharing_a_port_become_one_row() {
        let r = rows(vec![
            listening(3000, 30, 200, None, true),
            listening(3000, 20, 100, None, false),
            listening(80, 5, 0, None, true),
        ]);
        assert_eq!(r.iter().map(|r| r.port).collect::<Vec<_>>(), [80, 3000]);
        assert_eq!(r[1].pids, [(20, 100), (30, 200)]);
        assert_eq!((r[1].memory, r[1].started, r[1].network), (20, 100, true));
        assert!(!r[0].network);
        assert_eq!(
            (
                r[0].name.as_str(),
                r[0].command.as_str(),
                r[0].full_command.as_str()
            ),
            ("node", "node server.js", "node server.js")
        );
    }

    /// macOS's AirPlay receiver on `*:5000` and a Flask server on `127.0.0.1:5000` are two
    /// programs: Stop on one must never end the other.
    #[test]
    fn different_programs_on_one_port_number_stay_apart() {
        let mut airplay = listening(5000, 40, 10, None, false);
        airplay.proc.name = "ControlCenter".to_owned();
        let r = rows(vec![
            listening(5000, 90, 500, Some("/code/api"), true),
            airplay,
        ]);
        let seen: Vec<_> = r
            .iter()
            .map(|r| (r.port, r.name.as_str(), r.pids.clone(), r.network))
            .collect();
        assert_eq!(
            seen,
            [
                (5000, "ControlCenter", vec![(40, 10)], true),
                (5000, "node", vec![(90, 500)], false)
            ]
        );
        assert_eq!((r[0].pid(), r[1].pid()), (40, 90));
        assert_eq!(r[1].cwd, Some(PathBuf::from("/code/api")));
    }

    #[test]
    fn a_process_with_an_unknown_start_never_leads_a_known_one() {
        let r = rows(vec![
            listening(3000, 1, 0, None, true),
            listening(3000, 9, 50, None, true),
        ]);
        assert_eq!(r[0].pids, [(9, 50), (1, 0)]);
        assert_eq!(r[0].started, 50);
    }

    #[test]
    fn the_deepest_project_wins_and_the_current_one_comes_first() {
        let projects = [
            ("zeta".to_owned(), p("/code/zeta")),
            ("Alpha".to_owned(), p("/code/alpha")),
            ("inner".to_owned(), p("/code/alpha/inner")),
        ];
        let r = rows(vec![
            listening(1, 1, 1, Some("/code/alpha/src"), true),
            listening(2, 2, 1, Some("/code/alpha/inner/web"), true),
            listening(3, 3, 1, Some("/code/zeta"), true),
            listening(4, 4, 1, Some("/elsewhere"), true),
        ]);
        let g = groups(&r, &projects, Some(Path::new("/code/zeta")));
        let seen: Vec<_> = g
            .iter()
            .map(|g| (g.title.as_str(), g.kind, g.rows[0].port))
            .collect();
        assert_eq!(
            seen,
            [
                ("zeta", GroupKind::Current, 3),
                ("Alpha", GroupKind::Project, 1),
                ("inner", GroupKind::Project, 2),
                ("Other", GroupKind::Other, 4)
            ]
        );
    }

    #[test]
    fn no_folder_goes_to_other() {
        let r = rows(vec![listening(9, 9, 0, None, true)]);
        let g = groups(&r, &[("a".to_owned(), p("/a"))], None);
        assert_eq!((g.len(), g[0].kind), (1, GroupKind::Other));
    }

    #[test]
    fn a_folder_that_only_starts_like_a_project_is_not_in_it() {
        let r = rows(vec![listening(9, 9, 1, Some("/code/app-old"), true)]);
        let g = groups(&r, &[("app".to_owned(), p("/code/app"))], None);
        assert_eq!(g[0].kind, GroupKind::Other);
    }

    #[cfg(windows)]
    #[test]
    fn windows_path_forms_match() {
        let r = rows(vec![listening(9, 9, 1, Some(r"d:\code\app\web"), true)]);
        let projects = [("App".to_owned(), PathBuf::from(r"\\?\D:\Code\App"))];
        let g = groups(&r, &projects, None);
        assert_eq!(g[0].title, "App");
    }

    #[test]
    fn commands_are_shortened() {
        let s = |name: &str, cmd: &[&str]| {
            short_command(name, &cmd.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            s(
                "node.exe",
                &["node", r"C:\app\node_modules\vite\bin\vite.js"]
            ),
            "node vite.js"
        );
        assert_eq!(
            s("python", &["python", "manage.py", "runserver"]),
            "python manage.py runserver"
        );
        assert_eq!(
            s("node", &["/usr/bin/node", "--inspect", "server.js"]),
            "node server.js"
        );
        assert_eq!(s("postgres", &[]), "postgres");
        assert_eq!(s("java", &["java", &"x".repeat(60)]).chars().count(), 40);
    }

    /// `Code.exe --type=utility /prefetch:14`: Windows programs also take `/switches`.
    #[cfg(windows)]
    #[test]
    fn windows_switches_are_left_out_like_flags() {
        let cmd = [
            "Code.exe",
            "--type=utility",
            "/prefetch:14",
            r"C:\app\server.js",
        ];
        let cmd: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
        assert_eq!(short_command("Code.exe", &cmd), "Code server.js");
    }

    #[test]
    fn running_time_reads_in_one_unit() {
        assert_eq!(
            [
                running_for(59),
                running_for(60),
                running_for(3599),
                running_for(7200),
                running_for(86_400),
                running_for(3 * 86_400)
            ],
            ["<1 min", "1 min", "59 min", "2 h", "1 day", "3 days"]
        );
    }
}
