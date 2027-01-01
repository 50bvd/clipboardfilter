//! End-to-end tests of the app. They need a session of their own:
//!
//! ```text
//! dbus-run-session -- xvfb-run -a target/debug/e2e x11 <app> [screenshots]
//! dbus-run-session -- target/debug/e2e wayland <app>
//! dbus-run-session -- xvfb-run -a target/debug/e2e update <app>
//! target/debug/e2e desktop <app> [screenshots]          (Windows and macOS)
//! ```

mod common;
mod desktop;

#[cfg(target_os = "linux")]
mod driver;
#[cfg(target_os = "linux")]
mod fixtures;
#[cfg(target_os = "linux")]
mod interface;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod paste_target;
#[cfg(target_os = "linux")]
mod update;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "linux")]
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let app = |path: &str| {
        let path = std::path::absolute(path).expect("path of the app");
        assert!(path.exists(), "{} does not exist", path.display());
        path
    };
    let passed = match args[..] {
        ["desktop", path] => desktop::run(&app(path), None),
        ["desktop", path, shots] => desktop::run(&app(path), Some(&app(shots))),
        #[cfg(target_os = "linux")]
        ["x11", path] => x11::run(&app(path), None),
        #[cfg(target_os = "linux")]
        ["x11", path, shots] => x11::run(&app(path), Some(Path::new(shots))),
        #[cfg(target_os = "linux")]
        ["wayland", path] => wayland::run(&app(path)),
        #[cfg(target_os = "linux")]
        ["update", path] => update::run(&app(path)),
        #[cfg(target_os = "linux")]
        [paste_target::ARGUMENT, file] => {
            paste_target::run(Path::new(file));
            true
        }
        _ => {
            eprintln!("Usage: e2e x11|wayland|update|desktop <app> [screenshots]");
            false
        }
    };
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
