#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod clipboard;
mod installer;
mod ipc;
mod library;
mod locale;
mod manager;
mod paste;
mod platform;
mod shortcut;
mod updates;
mod watcher;

fn main() {
    if std::env::args().nth(1).as_deref() == Some(app::WORKER_ARG) {
        filter_core::worker::run();
        return;
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // Without it the window stays blank with some graphics drivers.
        // SAFETY: no other thread is running yet
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    app::run();
}
