//! Clipboard access.

use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use crate::platform::{self, SESSION, Session, find_command};

/// On Wayland, a background client is not allowed to use the clipboard through
/// the core protocol. wl-clipboard works around this (data-control protocol on
/// KDE and wlroots, focus trick on GNOME), so it is preferred when installed.
fn use_wl_clipboard() -> bool {
    *SESSION == Session::Wayland
        && find_command("wl-paste").is_some()
        && find_command("wl-copy").is_some()
}

pub fn backend_name() -> &'static str {
    if use_wl_clipboard() {
        "wl-clipboard"
    } else {
        "native"
    }
}

/// Kept open: on X11 the text is served by the app that copied it.
#[derive(Default)]
pub struct Clipboard(Mutex<Option<arboard::Clipboard>>);

impl Clipboard {
    fn with<T>(
        &self,
        action: impl Fn(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, String> {
        let mut clipboard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if clipboard.is_none() {
            *clipboard = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        let opened = clipboard.as_mut().expect("just opened");
        // Another app may be using it (Windows)
        let mut result = action(opened);
        for _ in 0..5 {
            if !matches!(result, Err(arboard::Error::ClipboardOccupied)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            result = action(opened);
        }
        result.map_err(|e| e.to_string())
    }

    /// The text of the clipboard, empty when it has none.
    pub fn read(&self) -> Result<String, String> {
        if use_wl_clipboard() {
            let args = ["--no-newline", "--type", "text"];
            let read = platform::run("wl-paste", &args, None, Duration::from_millis(1500));
            if let Some(output) = read {
                let error = output.stderr.to_lowercase();
                if output.ok {
                    return Ok(output.stdout);
                }
                if error.contains("no selection") || error.contains("no suitable type") {
                    return Ok(String::new());
                }
            }
        }
        self.with(|c| match c.get_text() {
            Err(arboard::Error::ContentNotAvailable) => Ok(String::new()),
            other => other,
        })
    }

    pub fn write(&self, text: &str) -> Result<(), String> {
        if use_wl_clipboard() && wl_copy(text).is_some() {
            return Ok(());
        }
        self.with(|c| c.set_text(text))
    }

    pub fn clear(&self) -> Result<(), String> {
        if use_wl_clipboard() {
            let cleared = platform::run("wl-copy", &["--clear"], None, Duration::from_millis(1500));
            if cleared.is_some_and(|o| o.ok) {
                return Ok(());
            }
        }
        self.with(|c| c.clear())
    }
}

/// `wl-copy` forks and keeps serving the text: its outputs are not read.
fn wl_copy(text: &str) -> Option<()> {
    use std::io::Write;
    let mut child = Command::new(find_command("wl-copy")?)
        .args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(text.as_bytes()).ok()?;
    child.wait().ok()?.success().then_some(())
}
