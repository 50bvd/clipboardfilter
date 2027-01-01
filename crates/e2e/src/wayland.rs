//! Linux with Wayland, in a sway session without a screen: clipboard through
//! wl-clipboard, automatic mode, paste, and the shortcut registered in GNOME
//! (the desktop is declared as GNOME; its shortcut runs a command, which this
//! test runs itself).

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use crate::common::{Checked, same, sleep, step, until, wait_for};
use crate::linux::Session;

const MEDIA_KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const BINDING: &str =
    "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/clipboardfilter2/";

fn read(session: &Session) -> Checked<String> {
    session.run("wl-paste", &["--no-newline"])
}

fn copy(session: &Session, text: &str) -> Checked {
    session.copy_with("wl-copy", &[], text)
}

fn start_sway(session: &mut Session, runtime: &Path, log: &Path) -> Checked {
    let config = session.home.join("sway");
    fs::write(&config, "xwayland disable\noutput * resolution 1280x900\n")?;
    let log = File::create(log)?;
    session
        .command("sway", &["-d", "-c", config.to_str().unwrap()])
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()?;
    let display = until("sway", || {
        let names = fs::read_dir(runtime)?
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok());
        let mut displays = names.filter(|n| n.starts_with("wayland-") && !n.contains('.'));
        Ok(displays.next())
    })?;
    session.set("WAYLAND_DISPLAY", &display);
    // A session has a keyboard: without one, windows miss the first simulated keys
    session.start("wtype", &["-s", "120000", "-k", "Shift_L"])
}

fn steps(app: &Path, session: &mut Session, runtime: &Path, log: &Path) -> Checked {
    step("starts in a Wayland session", || {
        start_sway(session, runtime, log)?;
        session.start(app, &["--hidden"])?;
        wait_for("configuration", || Ok(session.config_file().exists()))
    })?;
    let session = &*session;
    step("registers the shortcut in GNOME", || {
        wait_for("custom shortcut", || {
            let list = session.run("gsettings", &["get", MEDIA_KEYS, "custom-keybindings"])?;
            Ok(list.contains(BINDING))
        })?;
        let schema = format!("{MEDIA_KEYS}.custom-keybinding:{BINDING}");
        let get = |key| session.run("gsettings", &["get", &schema, key]);
        same(get("binding")?.trim(), "'<Control><Shift>v'")?;
        same(
            get("command")?.trim(),
            &format!("'{} --paste'", app.display()),
        )
    })?;
    step("the command of the shortcut pastes filtered text", || {
        let pasted = session.open_paste_target()?;
        sleep(2500);
        copy(session, "écrire à jane.doe@example.com 😀")?;
        session.start(app, &["--paste"])?;
        let text = until("pasted text", || Ok(Some(fs::read_to_string(&pasted)?)))?;
        same(text.as_str(), "écrire à ***@***.*** 😀")?;
        same(read(session)?, text)
    })?;
    step("automatic mode filters what is copied", || {
        sleep(700);
        session.start(app, &["--toggle-auto"])?;
        wait_for("automatic mode", || session.is_automatic())?;
        sleep(500);
        copy(session, "auto john@example.com")?;
        wait_for("filtered", || Ok(read(session)? == "auto ***@***.***"))?;
        session.start(app, &["--toggle-auto"])?;
        wait_for("normal mode", || Ok(!session.is_automatic()?))?;
        copy(session, "manual john@example.com")?;
        sleep(1000);
        same(read(session)?.as_str(), "manual john@example.com")
    })
}

pub fn run(app: &Path) -> bool {
    let mut session = Session::new();
    let runtime = session.home.join("runtime");
    fs::create_dir(&runtime).expect("runtime directory");
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).expect("permissions");
    let home = session.home.to_str().unwrap().to_owned();
    for (name, value) in [
        ("HOME", home.as_str()),
        ("XDG_RUNTIME_DIR", runtime.to_str().unwrap()),
        ("XDG_CURRENT_DESKTOP", "GNOME"),
        ("XDG_SESSION_TYPE", "wayland"),
        ("GSETTINGS_BACKEND", "keyfile"),
        ("WLR_BACKENDS", "headless"),
        ("WLR_RENDERER", "pixman"),
        ("WLR_LIBINPUT_NO_DEVICES", "1"),
    ] {
        session.set(name, value);
    }
    session.unset("DISPLAY");
    session.unset("WAYLAND_DISPLAY");

    let log = session.home.join("sway.log");
    let passed = steps(app, &mut session, &runtime, &log).is_ok();
    if !passed {
        let log = fs::read_to_string(log).unwrap_or_default();
        let lines: Vec<&str> = log.lines().collect();
        println!("{}", lines[lines.len().saturating_sub(25)..].join("\n"));
    }
    passed
}
