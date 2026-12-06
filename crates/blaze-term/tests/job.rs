//! Windows: when the app is killed, the programs it started end too.

#![cfg(windows)]

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Set when this test binary runs as the stand-in app.
const STAND_IN: &str = "BLAZE_JOB_TEST_STAND_IN";

#[test]
fn killing_the_app_ends_the_programs_it_started() {
    let child = run_stand_in("killing_the_app_ends_the_programs_it_started", false);
    assert!(!outlives(child), "the child outlived the app");
}

#[test]
fn after_a_normal_exit_other_programs_keep_running() {
    // A browser Claude opened must not close with Blaze.
    let child = run_stand_in("after_a_normal_exit_other_programs_keep_running", true);
    let survived = outlives(child);
    let _ = Command::new("taskkill")
        .args(["/F", "/PID", &child.to_string()])
        .output();
    assert!(survived, "the child ended with the app");
}

/// Start this test again as a stand-in app that joins the job and starts `ping`, then kill
/// it. With `normal_exit` it first does what Blaze does on a normal exit.
/// Returns ping's process id.
fn run_stand_in(test: &str, normal_exit: bool) -> u32 {
    if std::env::var_os(STAND_IN).is_some() {
        blaze_term::end_children_with_this_process().expect("set up the job");
        let mut child = Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .expect("start ping");
        if normal_exit {
            blaze_term::keep_other_programs_on_exit();
        }
        println!("child {}", child.id());
        let _ = child.wait(); // the test kills this process long before ping ends
        std::process::exit(0);
    }

    let mut app = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(STAND_IN, "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let out = BufReader::new(app.stdout.take().unwrap());
    let child: u32 = out
        .lines()
        .map_while(Result::ok)
        .find_map(|l| l.strip_prefix("child ")?.trim().parse().ok())
        .expect("the stand-in app reports its child");
    assert!(alive(child));
    app.kill().unwrap(); // like "End task" in Task Manager: no clean-up code runs
    app.wait().unwrap();
    child
}

/// Still running 3 s after the app ended?
fn outlives(pid: u32) -> bool {
    let start = Instant::now();
    while alive(pid) && start.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(100));
    }
    alive(pid)
}

fn alive(pid: u32) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .any(|word| word == pid.to_string())
}
