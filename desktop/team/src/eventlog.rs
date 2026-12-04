//! Every event numbered, so a screen that lost its connection misses nothing.
//!
//! Each event gets the next number. The newest are kept in memory; those worth
//! keeping (everything but text as it is typed) are also written to disk, so the
//! numbers go on after a restart. A screen says the last number it has
//! (`after_seq`, or the browser's own `Last-Event-ID`) and gets what came after,
//! then what comes next, each once and in order. When that is no longer all
//! here, it is told to load afresh (`reset`) rather than shown a story with a
//! hole in it.

use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;
use tokio::sync::broadcast;

use crate::events::TeamEvent;
use crate::util;

/// Pieces of text as it is typed: kept only for a screen that drops off for a moment.
const TEXT_KEPT: usize = 8_000;
/// Events kept in memory, and the size at which the file is started anew.
const KEPT: usize = 6_000;
const FILE_BYTES: u64 = 16 * 1024 * 1024;

/// One event and its number.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Numbered {
    pub seq: u64,
    pub at: u64,
    pub event: Value,
}

struct Inner {
    next: u64,
    recent: VecDeque<Arc<Numbered>>,
    /// Text as it is typed, apart: it never pushes out what matters, and is whole again when a job ends.
    text: VecDeque<Arc<Numbered>>,
    /// The first number still here: older ones can't be given.
    first: u64,
    written: u64,
    /// The file, kept open.
    out: Option<std::fs::File>,
}

pub(crate) struct EventLog {
    file: PathBuf,
    inner: Mutex<Inner>,
    live: broadcast::Sender<Arc<Numbered>>,
}

/// What a screen asking for events after a number gets first.
pub(crate) enum Replay {
    /// What it missed, oldest first.
    From(Vec<Arc<Numbered>>),
    /// That is no longer all here: load everything afresh; events go on after this number.
    Reset(u64),
}

/// Text as it is typed: many a second, and whole again when the job ends.
fn passing(event: &TeamEvent) -> bool {
    matches!(event, TeamEvent::Text { .. } | TeamEvent::Thinking { .. } | TeamEvent::TextReset { .. })
}

impl EventLog {
    pub(crate) fn open(file: PathBuf) -> Self {
        let mut recent: VecDeque<Arc<Numbered>> = VecDeque::new();
        let mut last = 0u64;
        // Started anew just before a stop? Then the numbers go on from the file before.
        let bytes: Vec<u8> = [std::fs::read(file.with_extension("old.jsonl")).unwrap_or_default(), std::fs::read(&file).unwrap_or_default()].concat();
        for line in bytes.split(|b| *b == b'\n') {
            // A line cut off by a crash is left out; the numbers before and after it stand.
            let Ok(v) = serde_json::from_slice::<Value>(line) else { continue };
            let Some(seq) = v["seq"].as_u64().filter(|s| *s > last) else { continue };
            last = seq;
            recent.push_back(Arc::new(Numbered { seq, at: v["at"].as_u64().unwrap_or(0), event: v["event"].clone() }));
            if recent.len() > KEPT {
                recent.pop_front();
            }
        }
        // A line cut off by a crash is cut away, so the next one isn't joined to it.
        if let Ok(b) = std::fs::read(&file) {
            let whole = b.iter().rposition(|c| *c == b'\n').map_or(0, |i| i + 1);
            if whole < b.len() {
                let _ = std::fs::OpenOptions::new().write(true).open(&file).and_then(|f| f.set_len(whole as u64));
            }
        }
        let written = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        // Numbers handed out before a crash may not all be on disk: start well past them.
        let next = if last == 0 { 1 } else { last + 1_000_000 };
        let first = recent.front().map_or(next, |e| e.seq);
        Self { file, inner: Mutex::new(Inner { next, recent, text: VecDeque::new(), first, written, out: None }), live: broadcast::channel(4_096).0 }
    }

    pub(crate) fn push(&self, event: &TeamEvent) {
        let Ok(value) = serde_json::to_value(event) else { return };
        let mut g = self.inner.lock().unwrap();
        let one = Arc::new(Numbered { seq: g.next, at: util::now(), event: value });
        g.next += 1;
        if passing(event) {
            g.text.push_back(one.clone());
            if g.text.len() > TEXT_KEPT {
                g.text.pop_front();
            }
        } else {
            g.recent.push_back(one.clone());
            if g.recent.len() > KEPT {
                if let Some(gone) = g.recent.pop_front() {
                    g.first = gone.seq + 1;
                }
            }
        }
        if !passing(event) {
            if g.written > FILE_BYTES {
                let _ = std::fs::rename(&self.file, self.file.with_extension("old.jsonl"));
                g.written = 0;
                g.out = None;
            }
            if let Ok(mut line) = serde_json::to_string(&*one) {
                line.push('\n');
                if g.out.is_none() {
                    g.out = std::fs::OpenOptions::new().create(true).append(true).open(&self.file).ok();
                }
                if g.out.as_mut().is_some_and(|f| f.write_all(line.as_bytes()).is_ok()) {
                    g.written += line.len() as u64;
                }
            }
        }
        // Sent under the lock, so numbers go out in order.
        let _ = self.live.send(one);
    }

    /// Everything kept of one job, oldest first.
    pub(crate) fn of_job(&self, job: &str) -> Vec<Arc<Numbered>> {
        self.inner.lock().unwrap().recent.iter().filter(|e| e.event["job"] == job).cloned().collect()
    }

    /// Everything of one job up to a number, the words it is typing too, oldest first.
    pub(crate) fn story_of(&self, job: &str, upto: u64) -> Vec<Arc<Numbered>> {
        let g = self.inner.lock().unwrap();
        let mut all: Vec<_> = g.recent.iter().chain(&g.text).filter(|e| e.seq <= upto && e.event["job"] == job).cloned().collect();
        all.sort_by_key(|e| e.seq);
        all
    }

    /// The last number given.
    pub(crate) fn last(&self) -> u64 {
        self.inner.lock().unwrap().next - 1
    }

    /// Listen from now on, and what to send first. Both under one lock: nothing falls in between.
    pub(crate) fn after(&self, seq: Option<u64>) -> (Replay, broadcast::Receiver<Arc<Numbered>>) {
        let g = self.inner.lock().unwrap();
        let live = self.live.subscribe();
        let replay = match seq {
            None => Replay::From(Vec::new()),
            // From before what is kept, or from another life of this log.
            Some(s) if s >= g.next || s + 1 < g.first => Replay::Reset(g.next - 1),
            Some(s) => {
                let mut all: Vec<Arc<Numbered>> = g.recent.iter().chain(&g.text).filter(|e| e.seq > s).cloned().collect();
                all.sort_by_key(|e| e.seq);
                Replay::From(all)
            },
        };
        (replay, live)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(n: usize) -> TeamEvent {
        TeamEvent::StepDone { job: "j".into(), agent: "a".into(), id: n.to_string(), ok: true }
    }

    #[test]
    fn a_screen_that_comes_back_gets_what_it_missed_once_and_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let log = EventLog::open(dir.path().join("events.jsonl"));
        for n in 0..5 {
            log.push(&step(n));
        }
        let (replay, mut live) = log.after(Some(2));
        let Replay::From(missed) = replay else { panic!("all here") };
        assert_eq!(missed.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3, 4, 5]);
        log.push(&step(6));
        assert_eq!(live.try_recv().unwrap().seq, 6);
    }

    #[test]
    fn numbers_go_on_after_a_restart_and_what_is_gone_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("events.jsonl");
        let log = EventLog::open(file.clone());
        for n in 0..3 {
            log.push(&step(n));
        }
        std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b"{\"seq\": 4, \"cut").unwrap();
        let log = EventLog::open(file);
        log.push(&step(9));
        assert!(log.last() > 3);
        let kept = std::fs::read_to_string(log.file.clone()).unwrap();
        assert!(kept.lines().all(|l| serde_json::from_str::<Value>(l).is_ok()), "the cut line is gone, the next is whole");
        let Replay::From(missed) = log.after(Some(1)).0 else { panic!("still here") };
        assert_eq!(missed.iter().map(|e| e.seq).take(2).collect::<Vec<_>>(), vec![2, 3]);
        assert!(matches!(log.after(Some(u64::MAX - 1)).0, Replay::Reset(_)), "a number from another life");
        for n in 0..KEPT + 10 {
            log.push(&step(n));
        }
        assert!(matches!(log.after(Some(1)).0, Replay::Reset(_)), "too long ago: told so, never half a story");
    }
}
