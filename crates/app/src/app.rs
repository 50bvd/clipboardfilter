//! The application: windows, tray, shortcut and filtering of the clipboard.

use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use filter_core::{FilterError, FilterRunner};
use serde_json::{Value, json};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager as _, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::DialogExt as _;
use tauri_plugin_notification::NotificationExt as _;
use tauri_plugin_opener::OpenerExt as _;

use crate::clipboard::{self, Clipboard};
use crate::installer::{Installer, Restart};
use crate::locale::{self, Locale};
use crate::manager::{Manager, Settings};
use crate::platform::{self, SESSION, Session};
use crate::shortcut::{self, Method, Registered};
use crate::updates::{self, UpdateInfo};
use crate::watcher::{Watcher, fingerprint};
use crate::{ipc, paste};

pub const APP_ID: &str = "com.clipboardfilter.v2";
pub const WORKER_ARG: &str = "--filter-worker";
const HELP_URL: &str = "https://github.com/50bvd/clipboardfilter#readme";
const BRIDGE: &str = include_str!("bridge.js");
const FIRST_UPDATE_CHECK: Duration = Duration::from_secs(15);
const UPDATE_INTERVAL: Duration = Duration::from_secs(12 * 60 * 60);

/// The command that filters and pastes, for a shortcut of the desktop.
pub fn paste_command() -> String {
    let program = platform::shell_quote(&platform::LAUNCH_COMMAND);
    format!("{program} --paste")
}

pub struct Core {
    pub app: AppHandle,
    pub manager: Mutex<Manager>,
    pub runner: Mutex<FilterRunner>,
    locale: Mutex<Locale>,
    clipboard: Arc<Clipboard>,
    watcher: Arc<Watcher>,
    tray: Mutex<Option<TrayIcon>>,
    shortcut: Mutex<Option<Registered>>,
    /// While a new shortcut is being recorded
    shortcut_suspended: AtomicBool,
    pasting: AtomicBool,
    last_paste_backend: Mutex<Option<&'static str>>,
    /// Changes when the clipboard must no longer be cleared
    clearing: AtomicU64,
    last_warning: Mutex<Option<Instant>>,
    last_auto_notification: Mutex<Option<Instant>>,
    background_notice: AtomicBool,
    pub update: Mutex<UpdateInfo>,
    pub installer: Installer,
    update_schedule: AtomicU64,
    notified_update: Mutex<Option<String>>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the last call was more than `delay` ago.
fn elapsed(last: &Mutex<Option<Instant>>, delay: Duration) -> bool {
    let mut last = lock(last);
    if last.is_some_and(|l| l.elapsed() < delay) {
        return false;
    }
    *last = Some(Instant::now());
    true
}

impl Core {
    pub fn t(&self, key: &str) -> String {
        lock(&self.locale).t(key)
    }

    fn t_with(&self, key: &str, name: &str, value: &str) -> String {
        lock(&self.locale).t_with(key, name, value)
    }

    pub fn translations(&self) -> Value {
        lock(&self.locale).texts.clone()
    }

    pub fn settings(&self) -> Settings {
        lock(&self.manager).settings().clone()
    }

    pub fn rules_changed(&self) {
        let rules = lock(&self.manager).rules();
        lock(&self.runner).set_rules(rules);
    }

    // ---------- Windows ----------

    /// Creates or shows a window. Never from the main thread: creating a
    /// window there blocks on Windows.
    fn show_window(
        self: &Arc<Self>,
        label: &'static str,
        page: &'static str,
        title: String,
        size: (f64, f64),
        min: (f64, f64),
    ) {
        let core = Arc::clone(self);
        thread::spawn(move || {
            if let Some(window) = core.app.get_webview_window(label) {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
                return;
            }
            let window = WebviewWindowBuilder::new(&core.app, label, WebviewUrl::App(page.into()))
                .title(title)
                .inner_size(size.0, size.1)
                .min_inner_size(min.0, min.1)
                .center()
                .initialization_script(BRIDGE)
                .on_navigation(|url| {
                    url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost")
                })
                .build();
            if let Err(error) = window {
                eprintln!("[Window] {label}: {error}");
            }
        });
    }

    pub fn show_main_window(self: &Arc<Self>) {
        let title = "ClipboardFilter".to_owned();
        let min = (850.0, 650.0);
        self.show_window("main", "dist/renderer.html", title, (980.0, 720.0), min);
    }

    pub fn show_update_window(self: &Arc<Self>) {
        let title = self.t("updates.windowTitle");
        let min = (420.0, 460.0);
        self.show_window("update", "dist/update.html", title, (520.0, 580.0), min);
    }

    /// The window is destroyed (not hidden): the app keeps running without the
    /// memory of its interface.
    fn main_window_closed(self: &Arc<Self>) {
        let core = Arc::clone(self);
        thread::spawn(move || core.suspend_shortcut(false));
        if !self.background_notice.swap(true, Ordering::Relaxed) {
            let title = self.t("notifications.stillRunning");
            self.notify(&title, &self.t("notifications.stillRunningBody"));
        }
    }

    fn show_about(&self) {
        let text = format!(
            "ClipboardFilter {}\n\n{}: Loup LIGNON KRASNIQI\n\n{}",
            env!("CARGO_PKG_VERSION"),
            self.t("about.developer"),
            self.t("about.description")
        );
        self.app
            .dialog()
            .message(text)
            .title(self.t("about.title"))
            .show(|_| ());
    }

    pub fn open_url(&self, url: &str) {
        if let Err(error) = self.app.opener().open_url(url, None::<&str>) {
            eprintln!("[App] Could not open {url}: {error}");
        }
    }

    pub fn open_help(&self) {
        self.open_url(HELP_URL);
    }

    // ---------- Tray ----------

    fn create_tray(self: &Arc<Self>) {
        let core = Arc::clone(self);
        let build = move || -> tauri::Result<TrayIcon> {
            let on_menu = Arc::clone(&core);
            let on_click = Arc::clone(&core);
            let mut tray = TrayIconBuilder::with_id("main")
                .menu(&core.tray_menu()?)
                .tooltip(core.t("app.trayTooltip"))
                .show_menu_on_left_click(cfg!(target_os = "macos"))
                .on_menu_event(move |_, event| on_menu.tray_action(event.id().as_ref()))
                .on_tray_icon_event(move |_, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                        && !cfg!(target_os = "macos")
                    {
                        on_click.show_main_window();
                    }
                });
            if let Some(icon) = core.app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(&core.app)
        };
        // On Linux the tray needs a library that may be missing: loading it
        // then panics
        let tray = std::panic::catch_unwind(std::panic::AssertUnwindSafe(build));
        match tray {
            Ok(Ok(tray)) => *lock(&self.tray) = Some(tray),
            Ok(Err(error)) => eprintln!("[Tray] Unavailable: {error}"),
            Err(_) => eprintln!("[Tray] Unavailable: libayatana-appindicator is missing"),
        }
    }

    fn tray_menu(&self) -> tauri::Result<Menu<tauri::Wry>> {
        let app = &self.app;
        let item = |id: &str, text: String| MenuItem::with_id(app, id, text, true, None::<&str>);
        let separator = || PredefinedMenuItem::separator(app);
        let menu = Menu::new(app)?;
        let latest = lock(&self.update).latest.clone();
        if let Some(latest) = latest {
            let text = self.t_with("menu.updateAvailable", "version", &latest);
            menu.append(&item("update", text)?)?;
            menu.append(&separator()?)?;
        }
        let auto = self.settings().auto_filter;
        let text = self.t("menu.autoFilter");
        menu.append(&item("show", self.t("menu.show"))?)?;
        menu.append(&item("filter", self.t("menu.filterNow"))?)?;
        menu.append(&CheckMenuItem::with_id(
            app,
            "auto",
            text,
            true,
            auto,
            None::<&str>,
        )?)?;
        menu.append(&separator()?)?;
        menu.append(&item("about", self.t("menu.about"))?)?;
        menu.append(&item("help", self.t("menu.help"))?)?;
        menu.append(&separator()?)?;
        menu.append(&item("quit", self.t("menu.quit"))?)?;
        Ok(menu)
    }

    fn tray_action(self: &Arc<Self>, id: &str) {
        match id {
            "update" => self.show_update_window(),
            "show" => self.show_main_window(),
            "filter" => self.filter_clipboard_in_background(false),
            "auto" => self.toggle_auto(),
            "about" => self.show_about(),
            "help" => self.open_help(),
            "quit" => self.app.exit(0),
            _ => {}
        }
    }

    fn refresh_tray(self: &Arc<Self>) {
        let core = Arc::clone(self);
        let _ = self.app.run_on_main_thread(move || {
            if let Some(tray) = lock(&core.tray).as_ref()
                && let Ok(menu) = core.tray_menu()
            {
                let _ = tray.set_menu(Some(menu));
                let _ = tray.set_tooltip(Some(core.t("app.trayTooltip")));
            }
        });
    }

    // ---------- Shortcut ----------

    fn register_shortcut(self: &Arc<Self>) -> bool {
        let accelerator = self.settings().shortcut_paste;
        let mut current = lock(&self.shortcut);
        if let Some(previous) = current.take() {
            shortcut::unregister(self, previous);
        }
        *current = shortcut::register(self, &accelerator);
        match current.as_ref() {
            Some(r) => println!("[Shortcut] {accelerator} registered ({})", r.method.name()),
            None => eprintln!("[Shortcut] {accelerator} is unavailable"),
        }
        current.is_some()
    }

    /// Lets the interface receive the keys of the current shortcut while a new
    /// one is being recorded.
    pub fn suspend_shortcut(self: &Arc<Self>, suspended: bool) {
        if self.shortcut_suspended.swap(suspended, Ordering::SeqCst) == suspended {
            return;
        }
        if !suspended {
            self.register_shortcut();
            return;
        }
        let mut current = lock(&self.shortcut);
        if let Some(registered) = current.take_if(|r| r.method == Method::System) {
            shortcut::unregister(self, registered);
        }
    }

    // ---------- Filtering ----------

    pub fn filter_clipboard_in_background(self: &Arc<Self>, paste: bool) {
        let core = Arc::clone(self);
        thread::spawn(move || core.filter_clipboard(paste));
    }

    fn filter_clipboard(self: &Arc<Self>, paste: bool) {
        if self.shortcut_suspended.load(Ordering::Relaxed) {
            return;
        }
        // Ignore repeated triggers (key repeat, or our own simulated keys)
        if self.pasting.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Err(error) = self.try_filter_clipboard(paste) {
            self.filter_failed(&error);
        }
        thread::sleep(Duration::from_millis(350));
        self.pasting.store(false, Ordering::SeqCst);
    }

    fn try_filter_clipboard(self: &Arc<Self>, paste: bool) -> Result<(), FilterError> {
        let settings = self.settings();
        let original = self.clipboard.read().map_err(FilterError::Worker)?;
        if original.is_empty() {
            if !paste {
                self.notify(&self.t("notifications.clipboardEmpty"), "");
            }
            return Ok(());
        }
        let result = lock(&self.runner).filter(&original)?;
        let current = if result.count > 0 {
            self.write_filtered(&result.filtered)?;
            result.filtered
        } else {
            original
        };
        self.schedule_clear(&current);

        let simulate = paste && settings.simulates_paste();
        if simulate {
            let backend = paste::paste();
            *lock(&self.last_paste_backend) = backend;
            if backend.is_none() {
                let help = self.t(match *SESSION {
                    Session::MacOs => "notifications.macAccessibility",
                    Session::Wayland => "notifications.installWayland",
                    Session::X11 => "notifications.installX11",
                    _ => "notifications.pasteManuallyBody",
                });
                self.warn(&self.t("notifications.pasteManually"), &help);
                return Ok(());
            }
        }
        if result.count > 0 {
            let title = self.t(if simulate {
                "notifications.pasteFiltered"
            } else {
                "notifications.copyFiltered"
            });
            self.notify(&title, &self.masked_text(result.count));
        } else if !simulate {
            self.notify(&self.t("notifications.nothingFiltered"), "");
        }
        Ok(())
    }

    fn write_filtered(&self, text: &str) -> Result<(), FilterError> {
        // First, or the watcher could see the text before it is marked
        self.watcher.mark_written(text);
        self.clipboard.write(text).map_err(FilterError::Worker)
    }

    fn masked_text(&self, count: usize) -> String {
        self.t_with("notifications.itemsFiltered", "count", &count.to_string())
    }

    fn filter_automatically(self: &Arc<Self>, text: &str) {
        let filtered = lock(&self.runner).filter(text).and_then(|result| {
            if result.count > 0 {
                self.write_filtered(&result.filtered)?;
            }
            Ok(result)
        });
        match filtered {
            Ok(result) if result.count > 0 => {
                self.schedule_clear(&result.filtered);
                if elapsed(&self.last_auto_notification, Duration::from_secs(3)) {
                    let title = self.t("notifications.copyFiltered");
                    self.notify(&title, &self.masked_text(result.count));
                }
            }
            Ok(_) => {}
            Err(error) => self.filter_failed(&error),
        }
    }

    fn filter_failed(&self, error: &FilterError) {
        eprintln!("[Filter] {error}");
        if let FilterError::Timeout { rule_id } = error {
            let name = rule_id.as_ref().and_then(|id| {
                let manager = lock(&self.manager);
                let filter = manager.filter(id)?;
                let key = filter.description_key.as_deref().unwrap_or("?");
                Some(filter.description.clone().unwrap_or_else(|| self.t(key)))
            });
            let name = name.unwrap_or_else(|| "?".into());
            let body = self.t_with("notifications.filterTimeoutBody", "name", &name);
            self.warn(&self.t("notifications.filterTimeout"), &body);
        } else {
            self.warn(
                &self.t("errors.title"),
                &self.t("notifications.filterFailed"),
            );
        }
    }

    /// Clears the clipboard later, unless something else is copied meanwhile.
    fn schedule_clear(self: &Arc<Self>, content: &str) {
        let turn = self.clearing.fetch_add(1, Ordering::SeqCst) + 1;
        let seconds = self.settings().clear_clipboard_seconds;
        if seconds == 0 {
            return;
        }
        let content = fingerprint(content);
        let core = Arc::clone(self);
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(seconds));
            if core.clearing.load(Ordering::SeqCst) == turn
                && core
                    .clipboard
                    .read()
                    .is_ok_and(|text| fingerprint(&text) == content)
                && core.clipboard.clear().is_ok()
            {
                core.watcher.mark_written("");
            }
        });
    }

    fn watch_clipboard(self: &Arc<Self>, watch: bool) {
        if !watch {
            self.watcher.stop();
            return;
        }
        let core = Arc::clone(self);
        let on_text = move |text: String| core.filter_automatically(&text);
        self.watcher
            .start(Arc::clone(&self.clipboard), Arc::new(on_text));
    }

    fn toggle_auto(self: &Arc<Self>) {
        let core = Arc::clone(self);
        thread::spawn(move || {
            let auto = !core.settings().auto_filter;
            core.apply_settings(&json!({ "autoFilter": auto }));
        });
    }

    // ---------- Notifications ----------

    fn notify(&self, title: &str, body: &str) {
        if self.settings().notifications {
            self.show_notification(title, body);
        }
    }

    /// Important warnings are always shown (rate-limited).
    fn warn(&self, title: &str, body: &str) {
        if elapsed(&self.last_warning, Duration::from_secs(5)) {
            self.show_notification(title, body);
        }
    }

    fn show_notification(&self, title: &str, body: &str) {
        let mut notification = self.app.notification().builder().title(title);
        if !body.is_empty() {
            notification = notification.body(body);
        }
        if let Err(error) = notification.show() {
            eprintln!("[Notification] {error}");
        }
    }

    // ---------- Settings ----------

    /// Returns an error code when a setting could not be applied.
    pub fn apply_settings(self: &Arc<Self>, input: &Value) -> Option<&'static str> {
        let before = self.settings();
        lock(&self.manager).update_settings(input);
        let after = self.settings();
        let mut error = None;

        if after.shortcut_paste != before.shortcut_paste && !self.register_shortcut() {
            // Keep the previous working shortcut
            let previous = json!({ "shortcutPaste": before.shortcut_paste });
            lock(&self.manager).update_settings(&previous);
            self.register_shortcut();
            error = Some("shortcutUnavailable");
        }
        if after.language != before.language {
            *lock(&self.locale) = Locale::new(&after.language);
        }
        if after.auto_start != before.auto_start {
            self.start_with_session(after.auto_start);
        }
        if after.auto_filter != before.auto_filter {
            self.watch_clipboard(after.auto_filter);
        }
        if after.check_updates != before.check_updates
            || after.update_channel != before.update_channel
        {
            self.schedule_update_checks(Duration::from_secs(1));
        }
        if after.clear_clipboard_seconds == 0 {
            self.clearing.fetch_add(1, Ordering::SeqCst);
        }
        self.refresh_tray();
        let _ = self.app.emit("settings-changed", self.settings());
        error
    }

    fn start_with_session(&self, start: bool) {
        let autostart = self.app.autolaunch();
        let result = if start {
            autostart.enable()
        } else {
            autostart.disable()
        };
        if let Err(error) = result {
            eprintln!("[Autostart] {error}");
        }
    }

    pub fn diagnostics(&self) -> Value {
        let method = lock(&self.shortcut).as_ref().map(|r| r.method.name());
        json!({
            "platform": platform::name(),
            "session": SESSION.name(),
            "desktop": platform::desktop(),
            "isAppImage": platform::app_image().is_some(),
            "version": env!("CARGO_PKG_VERSION"),
            "electron": tauri::VERSION,
            "shortcut": {
                "accelerator": self.settings().shortcut_paste,
                "registered": method.is_some(),
                "method": method
            },
            "pasteBackends": paste::backends(),
            "lastPasteBackend": *lock(&self.last_paste_backend),
            "clipboardBackend": clipboard::backend_name(),
            "watchMode": self.watcher.mode(),
            "trayAvailable": lock(&self.tray).is_some(),
            "accessibility": paste::is_allowed(false),
            "pasteCommand": paste_command(),
            "configPath": lock(&self.manager).path()
        })
    }

    // ---------- Updates ----------

    pub fn schedule_update_checks(self: &Arc<Self>, first: Duration) {
        let turn = self.update_schedule.fetch_add(1, Ordering::SeqCst) + 1;
        if !self.settings().check_updates {
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            let mut delay = first;
            loop {
                thread::sleep(delay);
                if core.update_schedule.load(Ordering::SeqCst) != turn {
                    return;
                }
                core.check_updates(false);
                delay = UPDATE_INTERVAL;
            }
        });
    }

    pub fn check_updates(self: &Arc<Self>, asked: bool) -> UpdateInfo {
        let settings = self.settings();
        let _ = self.app.emit("update-status", UpdateInfo::new("checking"));
        let info = updates::check(&settings.update_channel).unwrap_or_else(|error| {
            eprintln!("[Update] {error}");
            UpdateInfo::new("error")
        });
        *lock(&self.update) = info.clone();
        self.installer.found(&info);
        if !asked && let Some(latest) = &info.latest {
            let is_new =
                lock(&self.notified_update).replace(latest.clone()).as_ref() != Some(latest);
            if is_new && *latest != settings.skipped_update {
                self.show_update_window();
            }
        }
        self.refresh_tray();
        let _ = self.app.emit("update-status", &info);
        info
    }

    pub fn download_update(self: &Arc<Self>) {
        let info = lock(&self.update).clone();
        let core = Arc::clone(self);
        thread::spawn(move || core.installer.download(&info));
    }

    /// Installs the downloaded update and restarts.
    pub fn install_update(&self) -> bool {
        let Some(restart) = self.installer.install() else {
            return false;
        };
        // The new version needs the shortcut and to be the only instance
        self.watcher.stop();
        lock(&self.runner).stop();
        if let Some(registered) = lock(&self.shortcut).take_if(|r| r.method == Method::System) {
            shortcut::unregister(self, registered);
        }
        tauri_plugin_single_instance::destroy(&self.app);
        let started = match restart {
            Restart::ByInstaller => Ok(()),
            Restart::Program(program) => Command::new(program).arg("--show").spawn().map(|_| ()),
            Restart::Bundle(bundle) => Command::new("/usr/bin/open")
                .arg("-n")
                .arg(bundle)
                .spawn()
                .map(|_| ()),
        };
        if let Err(error) = started {
            eprintln!("[Update] Restart: {error}");
        }
        self.app.exit(0);
        true
    }

    // ---------- Commands ----------

    /// Runs the command of a command line. Returns whether there was one.
    fn run_command(self: &Arc<Self>, args: &[String]) -> bool {
        let has = |name: &str| args.iter().any(|a| a == name);
        if has("--paste") {
            self.filter_clipboard_in_background(true);
        } else if has("--filter-clipboard") {
            self.filter_clipboard_in_background(false);
        } else if has("--toggle-auto") {
            self.toggle_auto();
        } else if has("--quit") {
            self.app.exit(0);
        } else if has("--show") {
            self.show_main_window();
        } else {
            return false;
        }
        true
    }

    fn start(self: &Arc<Self>, is_new: bool) {
        self.rules_changed();
        self.create_tray();
        let settings = self.settings();
        if settings.auto_start {
            self.start_with_session(true); // An AppImage may have moved
        }
        self.watch_clipboard(settings.auto_filter);
        self.schedule_update_checks(FIRST_UPDATE_CHECK);
        // The desktop may ask the user to confirm: do not wait
        let core = Arc::clone(self);
        thread::spawn(move || core.register_shortcut());

        let args: Vec<String> = std::env::args().skip(1).collect();
        let hidden = args.iter().any(|a| a == "--hidden");
        let has_tray = lock(&self.tray).is_some();
        if !self.run_command(&args)
            && (!has_tray || (!hidden && (!settings.start_minimized || is_new)))
        {
            self.show_main_window();
        }
        println!("[App] Ready ({}, {})", SESSION.name(), platform::desktop());
    }
}

fn setup(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let config = app.path().config_dir()?;
    let previous = config.join("clipboard-filter").join("config.json");
    let path = config.join(APP_ID).join("config.json");
    let (mut manager, is_new) = Manager::load(path, &previous, locale::available());
    if is_new {
        manager.update_settings(&json!({ "language": locale::of_system() }));
    }
    let locale = Locale::new(&manager.settings().language);
    let runner = FilterRunner::new(std::env::current_exe()?, vec![WORKER_ARG.into()]);
    let emitter = app.clone();
    let core = Arc::new(Core {
        app: app.clone(),
        manager: Mutex::new(manager),
        runner: Mutex::new(runner),
        locale: Mutex::new(locale),
        clipboard: Arc::default(),
        watcher: Arc::default(),
        tray: Mutex::default(),
        shortcut: Mutex::default(),
        shortcut_suspended: AtomicBool::default(),
        pasting: AtomicBool::default(),
        last_paste_backend: Mutex::default(),
        clearing: AtomicU64::default(),
        last_warning: Mutex::default(),
        last_auto_notification: Mutex::default(),
        background_notice: AtomicBool::default(),
        update: Mutex::new(UpdateInfo::new("idle")),
        installer: Installer::new(Box::new(move |progress| {
            let _ = emitter.emit("update-download", progress);
        })),
        update_schedule: AtomicU64::default(),
        notified_update: Mutex::default(),
    });
    app.manage(Arc::clone(&core));
    if std::env::args().any(|a| a == "--quit") {
        app.exit(0); // It was not running
        return Ok(());
    }
    core.start(is_new);
    Ok(())
}

pub fn run() {
    let app = tauri::Builder::default()
        // First: a second launch only forwards its arguments and exits
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if let Some(core) = app.try_state::<Arc<Core>>()
                && !core.run_command(&args)
            {
                core.show_main_window();
            }
        }))
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg("--hidden")
                .app_name("ClipboardFilter 2")
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![ipc::ipc])
        .setup(|app| setup(app.handle()))
        .build(tauri::generate_context!())
        .expect("the application starts");

    app.run(|app, event| {
        let Some(core) = app.try_state::<Arc<Core>>() else {
            return;
        };
        match event {
            // The app keeps running without any window
            RunEvent::ExitRequested {
                code: None, api, ..
            } => api.prevent_exit(),
            RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Destroyed,
                ..
            } if label == "main" => core.main_window_closed(),
            RunEvent::Exit => {
                core.watcher.stop();
                // Not while a text is being filtered: the worker then ends by itself
                if let Ok(mut runner) = core.runner.try_lock() {
                    runner.stop();
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => core.show_main_window(),
            _ => {}
        }
    });
}
