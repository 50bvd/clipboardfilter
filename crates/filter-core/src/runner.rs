//! Runs the filters in a worker process with a timeout, so that a
//! pathological regular expression (ReDoS) can never freeze the app.
//! Fails closed: on any error the text is NOT returned unfiltered.

use std::ffi::OsString;
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use crate::engine::{FilterResult, Rule};
use crate::worker::{Request, Response};

/// Time left to the worker to report a timeout itself before it is killed.
const GRACE: Duration = Duration::from_millis(500);

#[derive(Debug, PartialEq, Eq)]
pub enum FilterError {
    /// The rule that was running, when known.
    Timeout {
        rule_id: Option<String>,
    },
    Worker(String),
}

impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FilterError::Timeout { rule_id } => {
                let rule = rule_id.as_deref().unwrap_or("unknown");
                write!(f, "filtering timed out (rule: {rule})")
            }
            FilterError::Worker(message) => write!(f, "filter worker: {message}"),
        }
    }
}

impl std::error::Error for FilterError {}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    responses: Receiver<Response>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Worker {
    fn spawn(program: &PathBuf, args: &[OsString]) -> Result<Self, FilterError> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command
            .spawn()
            .map_err(|e| FilterError::Worker(e.to_string()))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let (sender, responses) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(response) = serde_json::from_str(&line) else {
                    break;
                };
                if sender.send(response).is_err() {
                    break;
                }
            }
        });
        Ok(Worker {
            child,
            stdin,
            responses,
        })
    }

    fn request(&mut self, request: &Request, timeout: Duration) -> Result<Response, FilterError> {
        let mut line =
            serde_json::to_vec(request).map_err(|e| FilterError::Worker(e.to_string()))?;
        line.push(b'\n');
        // The worker always reads a whole request before it answers
        self.stdin
            .write_all(&line)
            .map_err(|e| FilterError::Worker(e.to_string()))?;
        self.responses
            .recv_timeout(timeout + GRACE)
            .map_err(|e| match e {
                RecvTimeoutError::Timeout => FilterError::Timeout { rule_id: None },
                RecvTimeoutError::Disconnected => FilterError::Worker("stopped".into()),
            })
    }
}

pub struct FilterRunner {
    program: PathBuf,
    args: Vec<OsString>,
    base_timeout: Duration,
    rules: Vec<Rule>,
    worker: Option<Worker>,
}

impl FilterRunner {
    /// `program` with `args` must call [`crate::worker::run`].
    pub fn new(program: impl Into<PathBuf>, args: Vec<OsString>) -> Self {
        FilterRunner {
            program: program.into(),
            args,
            base_timeout: Duration::from_secs(3),
            rules: Vec::new(),
            worker: None,
        }
    }

    pub fn with_base_timeout(mut self, timeout: Duration) -> Self {
        self.base_timeout = timeout;
        self
    }

    /// Sets the rules, in the order they are applied (see `in_match_order`).
    pub fn set_rules(&mut self, rules: Vec<Rule>) {
        self.rules = rules;
        if let Some(mut worker) = self.worker.take()
            && self.send_rules(&mut worker).is_ok()
        {
            self.worker = Some(worker);
        }
    }

    /// Ends the worker. The next text starts a new one.
    pub fn stop(&mut self) {
        self.worker = None;
    }

    /// Filters a text. After an error the next call starts a new worker.
    pub fn filter(&mut self, text: &str) -> Result<FilterResult, FilterError> {
        if text.is_empty() {
            return Ok(FilterResult::default());
        }
        let mut worker = match self.worker.take() {
            Some(worker) => worker,
            None => {
                let mut worker = Worker::spawn(&self.program, &self.args)?;
                self.send_rules(&mut worker)?;
                worker
            }
        };
        // Scale the timeout with the input size (2 ms per KB, for slow computers)
        let timeout = self.base_timeout + Duration::from_millis(text.len() as u64 / 512);
        let request = Request::Filter {
            text: text.to_owned(),
            timeout_ms: timeout.as_millis() as u64,
        };
        match worker.request(&request, timeout)? {
            Response::Filtered(result) => {
                self.worker = Some(worker);
                Ok(result)
            }
            Response::Timeout { rule_id } => Err(FilterError::Timeout { rule_id }),
            Response::Rules { .. } => Err(FilterError::Worker("unexpected answer".into())),
        }
    }

    fn send_rules(&self, worker: &mut Worker) -> Result<(), FilterError> {
        let request = Request::Rules {
            rules: self.rules.clone(),
        };
        match worker.request(&request, Duration::from_secs(10))? {
            Response::Rules { .. } => Ok(()),
            _ => Err(FilterError::Worker("unexpected answer".into())),
        }
    }
}
