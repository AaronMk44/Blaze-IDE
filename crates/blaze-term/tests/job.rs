//! Windows: when the app is killed, the programs it started end too.

#![cfg(windows)]

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Set when this test binary runs as the stand-in app.
const STAND_IN: &str = "BLAZE_JOB_TEST_STAND_IN";

#[test]
fn killing_the_app_ends_the_programs_it_started() {
    if std::env::var_os(STAND_IN).is_some() {
        blaze_term::end_children_with_this_process().expect("set up the job");
        let mut child = Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .expect("start ping");
        println!("child {}", child.id());
        let _ = child.wait(); // the test kills this process long before ping ends
        return;
    }

    let mut app = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "killing_the_app_ends_the_programs_it_started",
            "--nocapture",
        ])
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
    let start = Instant::now();
    while alive(child) && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!alive(child), "the child outlived the app");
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
