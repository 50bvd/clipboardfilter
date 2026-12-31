//! Automatic mode: filters the clipboard as soon as something is copied, so
//! that a normal Ctrl+V pastes filtered text.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::clipboard::Clipboard;
use crate::platform::{SESSION, Session, find_command};

const INTERVAL: Duration = Duration::from_millis(500);

/// Recognizes a text without keeping it: what was copied may be secret.
pub type Fingerprint = [u8; 32];

pub fn fingerprint(text: &str) -> Fingerprint {
    Sha256::digest(text).into()
}

#[derive(Default)]
struct State {
    /// `off`, `poll`, `wl-watch` or `limited`, as in the interface
    mode: &'static str,
    last_seen: Option<Fingerprint>,
    last_written: Option<Fingerprint>,
    process: Option<Child>,
}

#[derive(Default)]
pub struct Watcher {
    state: Mutex<State>,
    /// Changes at every start and stop: older threads end.
    run: AtomicU64,
}

type OnText = dyn Fn(String) + Send + Sync;

impl Watcher {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn mode(&self) -> &'static str {
        match self.state().mode {
            "" => "off",
            mode => mode,
        }
    }

    /// Remembers a text written by the app, which is not filtered again.
    pub fn mark_written(&self, text: &str) {
        let text = Some(fingerprint(text));
        let mut state = self.state();
        state.last_written = text;
        state.last_seen = text;
    }

    pub fn stop(&self) {
        self.run.fetch_add(1, Ordering::SeqCst);
        let mut state = self.state();
        state.mode = "off";
        if let Some(mut process) = state.process.take() {
            let _ = process.kill();
            let _ = process.wait();
        }
    }

    /// Starts watching. The current text is filtered right away.
    pub fn start(self: &Arc<Self>, clipboard: Arc<Clipboard>, on_text: Arc<OnText>) {
        self.stop();
        let run = self.run.load(Ordering::SeqCst);
        let wayland = *SESSION == Session::Wayland;
        {
            let mut state = self.state();
            state.last_seen = None;
            state.mode = if wayland { "limited" } else { "poll" };
        }
        let watcher = Arc::clone(self);
        thread::spawn(move || {
            if wayland {
                watcher.watch_wayland(run, &clipboard, &*on_text);
            }
            #[cfg(windows)]
            let mut last_change = None;
            while watcher.is_current(run) {
                // Opening the clipboard may disturb other apps: only when it changed
                #[cfg(windows)]
                {
                    // SAFETY: no argument
                    let change = unsafe {
                        windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber()
                    };
                    if last_change == Some(change) && change != 0 {
                        thread::sleep(INTERVAL);
                        continue;
                    }
                    last_change = Some(change);
                }
                watcher.check(&clipboard, &*on_text);
                thread::sleep(INTERVAL);
            }
        });
    }

    fn is_current(&self, run: u64) -> bool {
        self.run.load(Ordering::SeqCst) == run
    }

    fn check(&self, clipboard: &Clipboard, on_text: &OnText) {
        let Ok(text) = clipboard.read() else { return };
        if text.is_empty() {
            return;
        }
        let seen = Some(fingerprint(&text));
        {
            let mut state = self.state();
            if state.last_seen == seen {
                return;
            }
            state.last_seen = seen;
            if state.last_written == seen {
                return;
            }
        }
        on_text(text);
    }

    /// `wl-paste --watch` runs a command at every change. It needs the
    /// data-control protocol (KDE, wlroots…). GNOME does not have it: wl-paste
    /// then exits at once, and the caller polls instead.
    fn watch_wayland(&self, run: u64, clipboard: &Clipboard, on_text: &OnText) {
        while self.is_current(run) {
            let started = Instant::now();
            let Some(program) = find_command("wl-paste") else {
                return;
            };
            let process = Command::new(program)
                .args(["--type", "text", "--watch", "echo", "changed"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut process) = process else { return };
            let Some(stdout) = process.stdout.take() else {
                return;
            };
            {
                let mut state = self.state();
                if !self.is_current(run) {
                    let _ = process.kill();
                    let _ = process.wait();
                    return;
                }
                state.process = Some(process);
                state.mode = "wl-watch";
            }
            for _ in BufReader::new(stdout).lines().map_while(Result::ok) {
                if !self.is_current(run) {
                    return;
                }
                self.check(clipboard, on_text);
            }
            let mut state = self.state();
            if !self.is_current(run) {
                return;
            }
            if let Some(mut ended) = state.process.take() {
                let _ = ended.kill();
                let _ = ended.wait();
            }
            state.mode = "limited";
            if started.elapsed() < Duration::from_secs(3) {
                return;
            }
        }
    }
}
