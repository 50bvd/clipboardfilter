//! Worker process: filters texts received on stdin, one JSON message per line.
//!
//! A pathological regular expression cannot be interrupted from inside the
//! process that runs it. The filters therefore run in a separate process,
//! which ends itself when a text takes too long (see `runner.rs`). It also
//! ends when its parent does (end of stdin).

use std::io::{self, BufRead, Write};
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::engine::{FilterResult, Rule, RuleError, RuleSet};

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Request {
    Rules { rules: Vec<Rule> },
    Filter { text: String, timeout_ms: u64 },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Response {
    Rules { errors: Vec<(String, RuleError)> },
    Filtered(FilterResult),
    Timeout { rule_id: Option<String> },
}

#[derive(Default)]
struct Job {
    deadline: Option<Instant>,
    set: Arc<RuleSet>,
}

#[derive(Default)]
struct Shared {
    job: Mutex<Job>,
    changed: Condvar,
    /// Index of the rule being applied
    rule: AtomicUsize,
}

fn lock(job: &Mutex<Job>) -> MutexGuard<'_, Job> {
    job.lock().unwrap_or_else(|e| e.into_inner())
}

fn send(response: &Response) -> io::Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, response)?;
    out.write_all(b"\n")?;
    out.flush()
}

/// Ends the process when the current text takes too long. The lock is kept
/// until the end, so that the filtering thread cannot answer as well.
fn watch(shared: &Shared) {
    let mut job = lock(&shared.job);
    loop {
        let left = match job.deadline {
            None => Duration::MAX,
            Some(deadline) => deadline.saturating_duration_since(Instant::now()),
        };
        if left.is_zero() {
            let rule = job.set.rule_id(shared.rule.load(Ordering::Relaxed));
            let _ = send(&Response::Timeout {
                rule_id: rule.map(str::to_owned),
            });
            process::exit(3);
        }
        job = if left == Duration::MAX {
            shared.changed.wait(job).unwrap_or_else(|e| e.into_inner())
        } else {
            let waited = shared.changed.wait_timeout(job, left);
            waited.unwrap_or_else(|e| e.into_inner()).0
        };
    }
}

/// Runs the worker until stdin is closed.
pub fn run() {
    let shared = Arc::new(Shared::default());
    let watched = Arc::clone(&shared);
    thread::spawn(move || watch(&watched));

    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        // A malformed request would mean a mismatched parent: stop (the parent
        // reports a failure, the text is never returned unfiltered)
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            process::exit(2);
        };
        let response = match request {
            Request::Rules { rules } => {
                let set = RuleSet::compile(&rules);
                let errors = set.errors.clone();
                lock(&shared.job).set = Arc::new(set);
                Response::Rules { errors }
            }
            Request::Filter { text, timeout_ms } => {
                shared.rule.store(usize::MAX, Ordering::Relaxed);
                let set = {
                    let mut job = lock(&shared.job);
                    job.deadline = Some(Instant::now() + Duration::from_millis(timeout_ms));
                    Arc::clone(&job.set)
                };
                shared.changed.notify_one();
                let result = set.apply_with(&text, |i| shared.rule.store(i, Ordering::Relaxed));
                lock(&shared.job).deadline = None;
                Response::Filtered(result)
            }
        };
        if send(&response).is_err() {
            break;
        }
    }
}
