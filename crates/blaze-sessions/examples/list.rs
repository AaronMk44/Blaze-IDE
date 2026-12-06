//! Print Claude Code sessions. Read-only.
//!
//! ```text
//! cargo run -p blaze-sessions --example list -- <folder>   sessions started in <folder>
//! cargo run -p blaze-sessions --example list               every folder with history
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use blaze_sessions::{SessionIndex, default_projects_dir};

fn main() {
    let Some(root) = default_projects_dir() else {
        eprintln!("Can't find your home folder.");
        std::process::exit(1);
    };
    println!("Reading {}", root.display());
    let mut index = SessionIndex::new(&root);
    match std::env::args_os().nth(1) {
        Some(folder) => {
            let folder = std::path::absolute(PathBuf::from(folder)).expect("a usable path");
            sessions(&mut index, &folder);
        }
        None => folders(&mut index),
    }
}

fn sessions(index: &mut SessionIndex, folder: &Path) {
    let t = Instant::now();
    let list = index.list_sessions(folder);
    let first = t.elapsed();
    let t = Instant::now();
    index.list_sessions(folder);
    let cached = t.elapsed();

    println!(
        "{}: {} session(s). First read {}, cached {}.\n",
        folder.display(),
        list.len(),
        ms(first),
        ms(cached)
    );
    for s in &list {
        let branch = s.git_branch.as_deref().unwrap_or("-");
        println!(
            "{:>11}  {:>8}  {:<18}  {}",
            ago(s.last_activity),
            size(s.size),
            branch,
            s.title
        );
        println!("{:>11}  {}", "", s.id);
    }
    if list.is_empty() {
        println!("No sessions. Run with no folder to see every folder that has history.");
    }
}

fn folders(index: &mut SessionIndex) {
    let t = Instant::now();
    let list = index.list_projects_with_history();
    let first = t.elapsed();
    let t = Instant::now();
    index.list_projects_with_history();
    let cached = t.elapsed();

    let total: usize = list.iter().map(|f| f.session_count).sum();
    println!(
        "{} folder(s), {} session(s). First read {}, cached {}.\n",
        list.len(),
        total,
        ms(first),
        ms(cached)
    );
    for f in &list {
        let missing = if f.exists { "" } else { "  (folder missing)" };
        println!(
            "{:>11}  {:>4} session(s)  {}{}",
            ago(f.last_activity),
            f.session_count,
            f.path.display(),
            missing
        );
    }
}

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

fn ago(t: SystemTime) -> String {
    let secs = SystemTime::now()
        .duration_since(t)
        .unwrap_or_default()
        .as_secs();
    match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86_400),
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.0} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}
