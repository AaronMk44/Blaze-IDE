//! Adds up what each session of the open project used, on a thread of its own.
//!
//! What it counted stays in memory while Blaze runs, so a session is read again only from
//! where it stopped (see [`SessionCount`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use blaze_sessions::{SessionCount, Usage};
use crossbeam_channel::{Receiver, Sender};

pub enum Cmd {
    /// Count these sessions (id, file), in this order. Replaces the list being worked on.
    Want(Vec<(String, PathBuf)>),
}

pub enum Event {
    /// A session's usage, sent the first time it is counted and whenever it grew.
    Counted { id: String, usage: Usage },
}

pub struct UsageWorker {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
}

pub fn spawn(ctx: egui::Context) -> UsageWorker {
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    std::thread::Builder::new()
        .name("blaze-usage".into())
        .spawn(move || run(&cmd_rx, &event_tx, &ctx))
        .expect("start the usage thread");
    UsageWorker {
        tx: cmd_tx,
        rx: event_rx,
    }
}

fn run(rx: &Receiver<Cmd>, tx: &Sender<Event>, ctx: &egui::Context) {
    let mut counts: HashMap<String, SessionCount> = HashMap::new();
    // Sessions whose file couldn't be read (logged once, sent as empty).
    let mut failed: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<(String, PathBuf)> = VecDeque::new();
    loop {
        if queue.is_empty() {
            match rx.recv() {
                Ok(Cmd::Want(list)) => queue = list.into(),
                Err(_) => return, // Blaze is closing
            }
        }
        // A newer list replaces what's left of this one.
        while let Ok(Cmd::Want(list)) = rx.try_recv() {
            queue = list.into();
        }
        let Some((id, file)) = queue.pop_front() else {
            continue;
        };
        let count = counts.entry(id.clone()).or_default();
        let usage = match count.refresh(&file) {
            Ok(false) => continue,
            Ok(true) => {
                failed.remove(&id);
                count.usage()
            }
            Err(e) => {
                counts.remove(&id);
                if !failed.insert(id.clone()) {
                    continue;
                }
                log::warn!("couldn't add up session {id}: {e}");
                Usage::default()
            }
        };
        if tx.send(Event::Counted { id, usage }).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;
    use std::io::Write;
    use std::time::Duration;

    fn reply(id: &str, input: u64) -> String {
        let v = serde_json::json!({
            "type": "assistant",
            "message": {"id": id, "model": "claude-opus-5-5", "role": "assistant",
                "content": [{"type": "text", "text": "ok"}],
                "usage": {"input_tokens": input, "output_tokens": 0}}
        });
        format!("{v}\n")
    }

    fn next(w: &UsageWorker) -> Option<(String, u64)> {
        match w.rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Counted { id, usage }) => Some((id, usage.tokens().input)),
            Err(_) => None,
        }
    }

    #[test]
    fn counted_sessions_are_sent_and_resent_only_when_they_grow() {
        let dir = TempDir::new("usage-worker");
        let (a, b) = (dir.path().join("a.jsonl"), dir.path().join("b.jsonl"));
        fs::write(&a, reply("1", 10)).unwrap();
        fs::write(&b, reply("2", 20)).unwrap();
        let w = spawn(egui::Context::default());
        let want = || Cmd::Want(vec![("a".into(), a.clone()), ("b".into(), b.clone())]);
        w.tx.send(want()).unwrap();
        assert_eq!(next(&w), Some(("a".into(), 10)));
        assert_eq!(next(&w), Some(("b".into(), 20)));

        w.tx.send(want()).unwrap();
        assert!(
            w.rx.recv_timeout(Duration::from_millis(300)).is_err(),
            "nothing changed, nothing sent"
        );

        let mut f = fs::OpenOptions::new().append(true).open(&b).unwrap();
        f.write_all(reply("3", 5).as_bytes()).unwrap();
        drop(f);
        w.tx.send(want()).unwrap();
        assert_eq!(next(&w), Some(("b".into(), 25)));
    }

    #[test]
    fn an_unreadable_session_counts_as_empty() {
        let dir = TempDir::new("usage-worker-gone");
        let w = spawn(egui::Context::default());
        w.tx.send(Cmd::Want(vec![(
            "gone".into(),
            dir.path().join("gone.jsonl"),
        )]))
        .unwrap();
        match w.rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Counted { id, usage }) => {
                assert_eq!(id, "gone");
                assert!(usage.is_empty());
            }
            Err(e) => panic!("nothing sent: {e}"),
        }
    }
}
