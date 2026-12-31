//! The global paste shortcut.
//!
//! - Windows, macOS, X11: registered with the system;
//! - GNOME on Wayland: a GNOME custom shortcut running `--paste` (apps cannot
//!   grab keys there, and its portal needs GNOME 48);
//! - other Wayland desktops (KDE…): the GlobalShortcuts portal.

use std::sync::Arc;

use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::app::Core;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    System,
    #[cfg(target_os = "linux")]
    Gnome,
    #[cfg(target_os = "linux")]
    Portal,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            // The interface only makes a difference for GNOME
            Method::System => "system",
            #[cfg(target_os = "linux")]
            Method::Gnome => "gnome",
            #[cfg(target_os = "linux")]
            Method::Portal => "portal",
        }
    }
}

/// The registered shortcut.
pub struct Registered {
    pub method: Method,
    accelerator: String,
    #[cfg(target_os = "linux")]
    portal: Option<tauri::async_runtime::JoinHandle<()>>,
}

/// Converts the key names of the interface (`Return`, `Up`, `num1`…).
fn system_accelerator(accelerator: &str) -> String {
    let (modifiers, key) = match accelerator.rsplit_once('+') {
        Some((modifiers, key)) => (format!("{modifiers}+"), key),
        None => (String::new(), accelerator),
    };
    let key = match key {
        "Return" => "Enter".to_owned(),
        "Up" | "Down" | "Left" | "Right" => format!("Arrow{key}"),
        _ => match key.strip_prefix("num") {
            Some(digit) => format!("Numpad{digit}"),
            None => key.to_owned(),
        },
    };
    modifiers + &key
}

fn register_with_system(core: &Arc<Core>, accelerator: &str) -> bool {
    let target = Arc::clone(core);
    let result = core.app.global_shortcut().on_shortcut(
        system_accelerator(accelerator).as_str(),
        move |_, _, event| {
            if event.state == ShortcutState::Pressed {
                target.filter_clipboard_in_background(true);
            }
        },
    );
    if let Err(error) = &result {
        eprintln!("[Shortcut] {accelerator}: {error}");
    }
    result.is_ok()
}

pub fn unregister(core: &Core, registered: Registered) {
    match registered.method {
        Method::System => {
            let accelerator = system_accelerator(&registered.accelerator);
            let _ = core.app.global_shortcut().unregister(accelerator.as_str());
        }
        #[cfg(target_os = "linux")]
        Method::Gnome => gnome::remove(),
        #[cfg(target_os = "linux")]
        Method::Portal => {
            if let Some(task) = registered.portal {
                task.abort();
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn register(core: &Arc<Core>, accelerator: &str) -> Option<Registered> {
    register_with_system(core, accelerator).then(|| Registered {
        method: Method::System,
        accelerator: accelerator.to_owned(),
    })
}

#[cfg(target_os = "linux")]
pub fn register(core: &Arc<Core>, accelerator: &str) -> Option<Registered> {
    use crate::platform::{SESSION, Session};

    let registered = |method, portal| Registered {
        method,
        accelerator: accelerator.to_owned(),
        portal,
    };
    let wayland = *SESSION == Session::Wayland;
    if wayland {
        if gnome::set(accelerator) {
            return Some(registered(Method::Gnome, None));
        }
        if let Some(task) = portal::register(core, accelerator) {
            return Some(registered(Method::Portal, Some(task)));
        }
        // Grabbing keys through XWayland would only work in XWayland windows
        return None;
    }
    if register_with_system(core, accelerator) {
        return Some(registered(Method::System, None));
    }
    gnome::set(accelerator).then(|| registered(Method::Gnome, None))
}

#[cfg(target_os = "linux")]
mod portal {
    use std::sync::Arc;
    use std::time::Duration;

    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_util::StreamExt;
    use tauri::async_runtime::{self, JoinHandle};

    use crate::app::{APP_ID, Core};

    /// `CommandOrControl+Shift+V` in the syntax of the XDG shortcuts
    /// specification: `CTRL+SHIFT+v`.
    pub fn trigger(accelerator: &str) -> String {
        let parts: Vec<&str> = accelerator.split('+').collect();
        let (key, modifiers) = parts.split_last().expect("split gives one part or more");
        let mut out = String::new();
        for m in modifiers {
            out.push_str(match *m {
                "Alt" | "Option" => "ALT+",
                "Shift" => "SHIFT+",
                "Super" | "Meta" | "Command" | "Cmd" => "LOGO+",
                _ => "CTRL+",
            });
        }
        out + &super::gnome::keysym(key).unwrap_or_else(|| (*key).to_owned())
    }

    pub fn register(core: &Arc<Core>, accelerator: &str) -> Option<JoinHandle<()>> {
        let core = Arc::clone(core);
        let trigger = trigger(accelerator);
        async_runtime::block_on(async move {
            // The desktop may ask the user to confirm
            let bound = tokio::time::timeout(Duration::from_secs(60), bind(trigger)).await;
            let (portal, session, mut activated) = match bound {
                Ok(Ok(bound)) => bound,
                Ok(Err(error)) => {
                    eprintln!("[Shortcut] Portal: {error}");
                    return None;
                }
                Err(_) => return None,
            };
            Some(async_runtime::spawn(async move {
                // Both must live as long as the shortcut
                let _alive = (portal, session);
                while activated.next().await.is_some() {
                    core.filter_clipboard_in_background(true);
                }
            }))
        })
    }

    type Bound = (
        GlobalShortcuts,
        ashpd::desktop::Session<GlobalShortcuts>,
        futures_util::stream::BoxStream<'static, ()>,
    );

    async fn bind(trigger: String) -> ashpd::Result<Bound> {
        // Lets the portal know which app this is (needs its .desktop file)
        if let Ok(id) = APP_ID.parse() {
            let _ = ashpd::register_host_app(id).await;
        }
        let portal = GlobalShortcuts::new().await?;
        let session = portal.create_session(Default::default()).await?;
        let shortcut = NewShortcut::new("paste", "ClipboardFilter: filtered paste")
            .preferred_trigger(trigger.as_str());
        let request = portal
            .bind_shortcuts(&session, &[shortcut], None, Default::default())
            .await?;
        request.response()?;
        let activated = portal.receive_activated().await?.map(|_| ()).boxed();
        Ok((portal, session, activated))
    }
}

#[cfg(target_os = "linux")]
pub mod gnome {
    //! GNOME custom shortcut (Settings › Keyboard › Custom Shortcuts).

    use std::time::Duration;

    use crate::app::paste_command;
    use crate::platform::{desktop, run};

    const SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
    const LIST: &str = "custom-keybindings";
    /// Not the one of the 1.x versions, which can be installed as well.
    const PATH: &str =
        "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/clipboardfilter2/";

    fn gsettings(args: &[&str]) -> Option<String> {
        let output = run("gsettings", args, None, Duration::from_secs(2))?;
        output.ok.then_some(output.stdout)
    }

    fn is_supported() -> bool {
        let desktop = desktop().to_lowercase();
        ["gnome", "unity", "pantheon", "budgie"]
            .iter()
            .any(|d| desktop.contains(d))
            && gsettings(&["list-keys", SCHEMA]).is_some()
    }

    fn paths() -> Option<Vec<String>> {
        gsettings(&["get", SCHEMA, LIST]).map(|text| parse_strings(&text))
    }

    pub fn set(accelerator: &str) -> bool {
        let Some(binding) = to_gnome(accelerator).filter(|_| is_supported()) else {
            return false;
        };
        let schema = format!("{SCHEMA}.custom-keybinding:{PATH}");
        let values = [
            ("name", "ClipboardFilter 2".to_owned()),
            ("command", paste_command()),
            ("binding", binding),
        ];
        let written = values
            .iter()
            .all(|(key, value)| gsettings(&["set", &schema, key, &quote(value)]).is_some());
        let Some(mut paths) = paths().filter(|_| written) else {
            return false;
        };
        if paths.iter().any(|p| p == PATH) {
            return true;
        }
        paths.push(PATH.to_owned());
        gsettings(&["set", SCHEMA, LIST, &quote_all(&paths)]).is_some()
    }

    pub fn remove() {
        let Some(mut paths) = paths() else { return };
        paths.retain(|p| p != PATH);
        gsettings(&["set", SCHEMA, LIST, &quote_all(&paths)]);
        let schema = format!("{SCHEMA}.custom-keybinding:{PATH}");
        gsettings(&["reset-recursively", &schema]);
    }

    /// Name of a key for GNOME and for the portal.
    pub fn keysym(key: &str) -> Option<String> {
        let named = match key {
            "Up" | "Down" | "Left" | "Right" | "Return" | "Tab" | "Delete" | "Insert" | "Home"
            | "End" | "Escape" => key,
            "Enter" => "Return",
            "Space" => "space",
            "Backspace" => "BackSpace",
            "PageUp" => "Page_Up",
            "PageDown" => "Page_Down",
            _ => "",
        };
        if !named.is_empty() {
            return Some(named.to_owned());
        }
        let is_digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
        if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
            return Some(key.to_ascii_lowercase());
        }
        if key.strip_prefix('F').is_some_and(is_digits) {
            return Some(key.to_owned());
        }
        let digit = key.strip_prefix("num").filter(|d| is_digits(d))?;
        Some(format!("KP_{digit}"))
    }

    /// `CommandOrControl+Shift+V` in GNOME syntax: `<Control><Shift>v`.
    fn to_gnome(accelerator: &str) -> Option<String> {
        let parts: Vec<&str> = accelerator.split('+').collect();
        let (key, modifiers) = parts.split_last()?;
        let mut out = String::new();
        for m in modifiers {
            let modifier = match *m {
                "CommandOrControl" | "CmdOrCtrl" | "Control" | "Ctrl" => "<Control>",
                "Alt" | "Option" => "<Alt>",
                "AltGr" => "<Mod5>",
                "Shift" => "<Shift>",
                "Super" | "Meta" | "Command" | "Cmd" => "<Super>",
                _ => return None,
            };
            if !out.contains(modifier) {
                out.push_str(modifier);
            }
        }
        Some(out + &keysym(key)?)
    }

    /// Parses `@as []` or `['/a/', '/b/']`.
    fn parse_strings(text: &str) -> Vec<String> {
        let mut strings = Vec::new();
        let mut current: Option<String> = None;
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match (c, current.as_mut()) {
                ('\'', None) => current = Some(String::new()),
                ('\'', Some(_)) => strings.extend(current.take()),
                ('\\', Some(s)) => s.extend(chars.next()),
                (c, Some(s)) => s.push(c),
                _ => {}
            }
        }
        strings
    }

    fn quote(text: &str) -> String {
        format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"))
    }

    fn quote_all(texts: &[String]) -> String {
        if texts.is_empty() {
            return "@as []".into();
        }
        let quoted: Vec<String> = texts.iter().map(|t| quote(t)).collect();
        format!("[{}]", quoted.join(", "))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn accelerators() {
            let gnome = |a| to_gnome(a);
            assert_eq!(
                gnome("CommandOrControl+Shift+V").unwrap(),
                "<Control><Shift>v"
            );
            assert_eq!(gnome("Super+num1").unwrap(), "<Super>KP_1");
            assert_eq!(gnome("F9").unwrap(), "F9");
            assert_eq!(gnome("Hyper+V"), None);
            assert_eq!(gnome("Alt+Nope"), None);
            assert_eq!(
                super::super::portal::trigger("CommandOrControl+Shift+V"),
                "CTRL+SHIFT+v"
            );
        }

        #[test]
        fn string_arrays() {
            assert!(parse_strings("@as []\n").is_empty());
            let paths = vec!["/a/".to_owned(), r"it's \ b".to_owned()];
            assert_eq!(parse_strings(&quote_all(&paths)), paths);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_plugin_global_shortcut::Shortcut;

    #[test]
    fn every_key_of_the_interface_can_be_registered() {
        let mut keys: Vec<String> = ('A'..='Z').chain('0'..='9').map(String::from).collect();
        keys.extend((1..=24).map(|n| format!("F{n}")));
        keys.extend((0..=9).map(|n| format!("num{n}")));
        keys.extend(
            "Space Return Tab Backspace Delete Insert Home End PageUp PageDown Up Down Left Right"
                .split(' ')
                .map(String::from),
        );
        for key in keys {
            let accelerator = format!("CommandOrControl+Alt+Shift+Super+{key}");
            let parsed = system_accelerator(&accelerator).parse::<Shortcut>();
            assert!(parsed.is_ok(), "{accelerator}");
        }
    }
}
