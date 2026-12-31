//! Session detection (X11, Wayland, desktop) and external tools.

use std::env;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Windows,
    MacOs,
    X11,
    Wayland,
    Unknown,
}

impl Session {
    pub fn name(self) -> &'static str {
        match self {
            Session::Windows => "windows",
            Session::MacOs => "macos",
            Session::X11 => "x11",
            Session::Wayland => "wayland",
            Session::Unknown => "unknown",
        }
    }
}

fn variable(name: &str) -> String {
    env::var(name).unwrap_or_default()
}

pub static SESSION: LazyLock<Session> = LazyLock::new(|| {
    let kind = variable("XDG_SESSION_TYPE").to_lowercase();
    if cfg!(windows) {
        Session::Windows
    } else if cfg!(target_os = "macos") {
        Session::MacOs
    } else if !variable("WAYLAND_DISPLAY").is_empty() || kind == "wayland" {
        Session::Wayland
    } else if !variable("DISPLAY").is_empty() || kind == "x11" {
        Session::X11
    } else {
        Session::Unknown
    }
});

pub fn desktop() -> String {
    let current = variable("XDG_CURRENT_DESKTOP");
    if current.is_empty() {
        variable("DESKTOP_SESSION")
    } else {
        current
    }
}

/// The name used by the interface (the one of Node.js).
pub fn name() -> &'static str {
    match env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        os => os,
    }
}

pub fn app_image() -> Option<String> {
    env::var("APPIMAGE").ok().filter(|p| !p.is_empty())
}

/// The program starting the app. Read at startup: it changes on Linux when an
/// update replaces the running file.
pub static LAUNCH_COMMAND: LazyLock<String> = LazyLock::new(|| {
    app_image().unwrap_or_else(|| {
        let exe = env::current_exe().unwrap_or_default();
        exe.to_string_lossy().into_owned()
    })
});

/// Absolute path of a program found in `PATH`. Relative entries would resolve
/// against the working directory and are ignored.
pub fn find_command(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| is_executable(path))
}

#[cfg(unix)]
fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &std::path::Path) -> bool {
    path.is_file()
}

pub struct Output {
    pub ok: bool,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a program (no shell, no injection possible) with a timeout.
/// `None` when it is missing, cannot start or takes too long.
pub fn run(name: &str, args: &[&str], input: Option<&str>, timeout: Duration) -> Option<Output> {
    let mut child = Command::new(find_command(name)?)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let input = input.map(str::to_owned);
    thread::spawn(move || {
        if let Some(input) = input {
            let _ = stdin.write_all(input.as_bytes());
        }
    });
    let read = |mut source: Box<dyn std::io::Read + Send>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = source.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let stdout = read(Box::new(child.stdout.take()?));
    let stderr = read(Box::new(child.stderr.take()?));

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    };
    Some(Output {
        ok: status.success(),
        code: status.code(),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// Quotes an argument for a command line shown to the user or run by GNOME.
pub fn shell_quote(arg: &str) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"_-./=:@%+,".contains(&b);
    if !arg.is_empty() && arg.bytes().all(safe) {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}
