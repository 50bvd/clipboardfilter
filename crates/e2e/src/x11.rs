//! Linux with X11: the interface, the clipboard, the shortcut and the paste.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use serde_json::{Value, json};

use crate::common::{Checked, ensure, same, sleep, step, until, wait_for};
use crate::driver::{self, Driver};
use crate::fixtures;
use crate::interface::{FILTERS, Interface};
use crate::linux::Session;

struct Test<'a> {
    app: &'a Path,
    shots: Option<&'a Path>,
    session: Session,
}

impl Test<'_> {
    fn copy(&self, text: &str) -> Checked {
        self.session
            .copy_with("xclip", &["-selection", "clipboard", "-i"], text)
    }

    fn clipboard(&self) -> Checked<String> {
        self.session
            .run("xclip", &["-selection", "clipboard", "-o"])
    }

    fn expect(&self, text: &str) -> Checked {
        wait_for(text, || Ok(self.clipboard()? == text))
    }

    fn window(&self, name: &str) -> Checked<String> {
        until(name, || {
            let found = self.session.run("xdotool", &["search", "--name", name])?;
            Ok(found.lines().last().map(str::to_owned))
        })
    }

    /// What the 1.x versions stored.
    fn write_previous_configuration(&self) -> Checked {
        let defaults: Value = serde_json::from_str(include_str!("../../../default-filters.json"))?;
        let mut filters = defaults["filters"].as_array().cloned().unwrap_or_default();
        for (i, filter) in filters.iter_mut().enumerate() {
            filter["id"] = format!("id{i}").into();
        }
        filters.push(json!({
            "id": "mine", "description": "Projet secret", "category": "Custom",
            "pattern": "PROJET-[0-9]+", "replacement": "[projet]", "useRegex": true, "enabled": true
        }));
        let config = json!({
            "schemaVersion": 2, "filters": filters, "customFolders": [],
            "settings": { "language": "fr", "startMinimized": false, "checkUpdates": false, "notifications": false }
        });
        let directory = self.session.home.join("config/clipboard-filter");
        fs::create_dir_all(&directory)?;
        fs::write(directory.join("config.json"), config.to_string())?;
        Ok(())
    }

    /// Without WebKitWebDriver: shows that the interface works.
    fn add_filter_with_keyboard(&self) -> Checked {
        let window = self.window("^ClipboardFilter$")?;
        sleep(3000);
        let run = |args: &[&str]| self.session.run("xdotool", args);
        run(&["windowactivate", "--sync", &window])?;
        let press = |key: &str, times: &str| {
            run(&["key", "--delay", "80", "--repeat", times, key])?;
            sleep(300);
            Checked::Ok(())
        };
        press("Tab", "5")?; // The tabs, then the button to add a filter
        press("Return", "1")?;
        // The description, the category, the pattern, the replacement
        for (tabs, text) in [("0", "Clavier"), ("2", "CLAVIER"), ("1", "[clavier]")] {
            if tabs != "0" {
                press("Tab", tabs)?;
            }
            run(&["type", "--delay", "40", text])?;
        }
        press("Tab", "5")?; // Three boxes, Cancel, Save
        press("Return", "1")?;
        wait_for("new filter", || {
            let config = self.session.config()?;
            let added = config["filters"].as_array().and_then(|f| f.last()).cloned();
            let added = added.ok_or("no filters")?;
            ensure(added["pattern"] == "CLAVIER", &added)?;
            Ok(added["replacement"] == "[clavier]")
        })
    }

    fn start(&self) -> Checked<Option<Driver>> {
        self.write_previous_configuration()?;
        self.session.start("openbox", &[])?;
        let driver = if driver::is_available() {
            let driver = Driver::start(&self.session, self.app, &[])?;
            driver.wait_for_count(".filter-card", FILTERS)?;
            same(driver.property("html", "lang")?.as_str(), "fr")?;
            same(driver.text("[data-tab=settings]")?.as_str(), "Paramètres")?;
            driver.screenshot(self.shots, "1-filters")?;
            Some(driver)
        } else {
            self.session.start(self.app, &[])?;
            self.add_filter_with_keyboard()?;
            None
        };
        let filters = self.session.config()?["filters"].as_array().map(Vec::len);
        let added = usize::from(driver.is_none());
        same(filters, Some(FILTERS + added))?;
        let mode = fs::metadata(self.session.config_file())?
            .permissions()
            .mode();
        same(mode & 0o777, 0o600)?;
        Ok(driver)
    }

    fn paste(&self) -> Checked {
        let pasted = self.session.open_paste_target()?;
        let window = self.window("^paste-target$")?;
        let keys = |args: &[&str]| self.session.run("xdotool", args);
        keys(&["windowactivate", "--sync", &window])?;
        sleep(700); // The text field receives the focus after the window
        self.copy(&format!("clé {} et PROJET-7", fixtures::GITHUB))?;
        // Held for a moment, as fingers do
        keys(&[
            "keydown", "ctrl", "keydown", "shift", "keydown", "v", "sleep", "0.25",
        ])?;
        keys(&[
            "keyup", "v", "sleep", "0.1", "keyup", "shift", "keyup", "ctrl",
        ])?;
        let text = until("pasted text", || Ok(Some(fs::read_to_string(&pasted)?)))?;
        same(text.as_str(), "clé gh*_REDACTED et [projet]")?;
        same(self.clipboard()?, text)
    }

    fn commands(&self) -> Checked {
        sleep(600); // Triggers right after a paste are ignored (key repeat)
        self.copy("PROJET-1")?;
        self.session.start(self.app, &["--filter-clipboard"])?;
        self.expect("[projet]")
    }

    fn automatic_mode(&self) -> Checked {
        sleep(500);
        self.session.start(self.app, &["--toggle-auto"])?;
        wait_for("automatic mode", || self.session.is_automatic())?;
        self.copy("auto PROJET-2 é")?;
        self.expect("auto [projet] é")?;
        self.session.start(self.app, &["--toggle-auto"])?;
        wait_for("normal mode", || Ok(!self.session.is_automatic()?))?;
        sleep(700);
        self.copy("manual PROJET-3")?;
        sleep(1200);
        same(self.clipboard()?.as_str(), "manual PROJET-3")
    }

    /// Memory of the app in MB, where the shared one is counted once.
    fn memory(&self) -> u64 {
        let app = self.app.to_string_lossy();
        let is_app = |command: &str| {
            command.starts_with(&*app)
                || command.contains("WebKitWebProcess")
                || command.contains("WebKitNetworkProcess")
        };
        let processes = self.session.processes().into_iter();
        let sizes = processes
            .filter(|(_, c)| is_app(&c[0]))
            .filter_map(|(pid, _)| {
                let memory = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
                let line = memory.lines().find_map(|l| l.strip_prefix("Pss:"))?;
                line.split_whitespace().next()?.parse::<u64>().ok()
            });
        sizes.sum::<u64>() / 1024
    }

    fn closed_window(&self) -> Checked {
        let open = self.memory();
        let window = self.window("^ClipboardFilter$")?;
        self.session.run("xdotool", &["windowclose", &window])?;
        sleep(2500);
        println!(
            "     memory: {open} MB with the window, {} MB without",
            self.memory()
        );
        self.copy("PROJET-4")?;
        self.session.start(self.app, &["--filter-clipboard"])?;
        self.expect("[projet]")
    }

    fn steps(&self, driver: &mut Option<Driver>) -> Checked {
        step("starts and copies the 1.x configuration", || {
            *driver = self.start()?;
            Ok(())
        })?;
        if let Some(driver) = driver {
            let (session, shots) = (&self.session, self.shots);
            let interface = Interface {
                driver,
                session,
                shots,
            };
            interface.run()?;
            driver.screenshot(self.shots, "2-end")?;
        } else {
            println!("     no WebKitWebDriver: only a filter was added, with the keyboard");
        }
        step(
            "the shortcut pastes filtered text in another window",
            || self.paste(),
        )?;
        step("a second launch gives commands to the running app", || {
            self.commands()
        })?;
        step("automatic mode filters what is copied", || {
            self.automatic_mode()
        })?;
        step("keeps working once its window is closed", || {
            self.closed_window()
        })
    }
}

pub fn run(app: &Path, shots: Option<&Path>) -> bool {
    let mut session = Session::new();
    session.unset("WAYLAND_DISPLAY");
    session.set("TAURI_WEBVIEW_AUTOMATION", "true");
    let test = Test {
        app,
        shots,
        session,
    };
    let mut driver = None;
    let passed = test.steps(&mut driver).is_ok();
    if !passed {
        if let Some(driver) = &driver {
            let _ = driver.screenshot(shots, "failure");
            println!(
                "     {}",
                driver.describe().unwrap_or_else(|e| e.to_string())
            );
        }
        if let Some(shots) = shots {
            // When ImageMagick is installed
            let file = shots.join("failure-screen.png");
            let _ = test
                .session
                .run("import", &["-window", "root", file.to_str().unwrap()]);
        }
    }
    passed
}
