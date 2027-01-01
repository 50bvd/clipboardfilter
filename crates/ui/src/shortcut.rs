//! Name of the shortcut, and the window that records a new one.

use std::cell::RefCell;

use serde_json::json;
use web_sys::{Event, KeyboardEvent};

use crate::api::send;
use crate::dom::{self, Capture};
use crate::i18n::t;
use crate::{main_page, settings, state};

const MODAL: &str = "shortcut-modal";

thread_local! {
    static KEYS: RefCell<Option<Capture<KeyboardEvent>>> = const { RefCell::new(None) };
}

fn is_mac() -> bool {
    state::read(|s| s.platform == "darwin")
}

/// A shortcut as it is shown: `CommandOrControl+Shift+V` → `Ctrl+Shift+V`
pub fn display(shortcut: &str) -> String {
    display_on(shortcut, is_mac())
}

fn display_on(shortcut: &str, mac: bool) -> String {
    let name = |key| match key {
        "CommandOrControl" if mac => "Cmd",
        "CommandOrControl" | "Control" => "Ctrl",
        "Command" => "Cmd",
        "Super" if mac => "Cmd",
        key => key,
    };
    let keys: Vec<&str> = shortcut.split('+').map(name).collect();
    keys.join("+")
}

/// Name of a key from its place on the keyboard (`KeyboardEvent.code`).
fn key_name(code: &str) -> Option<String> {
    let one = |text: &str, allowed: fn(&char) -> bool| {
        let mut chars = text.chars();
        let c = chars.next().filter(allowed)?;
        chars.next().is_none().then(|| c.to_string())
    };
    if let Some(letter) = code.strip_prefix("Key") {
        return one(letter, char::is_ascii_uppercase);
    }
    if let Some(digit) = code.strip_prefix("Digit") {
        return one(digit, char::is_ascii_digit);
    }
    if let Some(digit) = code.strip_prefix("Numpad") {
        return Some(format!("num{}", one(digit, char::is_ascii_digit)?));
    }
    if is_function_key(code) {
        return Some(code.to_owned());
    }
    let name = match code {
        "Enter" => "Return",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "Space" | "Tab" | "Backspace" | "Delete" | "Insert" | "Home" | "End" | "PageUp"
        | "PageDown" => code,
        _ => return None,
    };
    Some(name.to_owned())
}

fn is_function_key(code: &str) -> bool {
    let number = code
        .strip_prefix('F')
        .filter(|n| !n.starts_with(['0', '+']));
    let number = number.and_then(|n| n.parse::<u8>().ok());
    number.is_some_and(|n| (1..=24).contains(&n))
}

fn show_status(kind: &str, text: &str) {
    dom::set_text("shortcut-modal-status", text);
    dom::html("shortcut-modal-status").set_class_name(&format!("shortcut-status {kind}"));
}

fn open() {
    main_page::open_modal(MODAL);
    show_status("waiting", &t("shortcut.waiting"));
    // The current shortcut would be caught by the system
    send("shortcut:suspend", json!([true]));
    KEYS.set(Some(Capture::new("keydown", on_key)));
}

pub fn close() {
    let modal = dom::html(MODAL);
    if dom::has_class(&modal, "active") {
        dom::toggle_class(&modal, "active", false);
        KEYS.take();
        send("shortcut:suspend", json!([false]));
    }
}

fn on_key(event: KeyboardEvent) {
    event.prevent_default();
    event.stop_propagation();
    if event.key() == "Escape" {
        return close();
    }
    let mac = is_mac();
    let mut keys = Vec::new();
    for (pressed, name) in [
        (mac && event.meta_key(), "Command"),
        (mac && event.ctrl_key(), "Control"),
        (!mac && event.ctrl_key(), "CommandOrControl"),
        (!mac && event.meta_key(), "Super"),
        (event.alt_key(), "Alt"),
        (event.shift_key(), "Shift"),
    ] {
        if pressed {
            keys.push(name.to_owned());
        }
    }
    // `None`: only Ctrl, Shift… for now
    let Some(key) = key_name(&event.code()) else {
        return;
    };
    if keys.is_empty() && !is_function_key(&key) {
        return;
    }
    keys.push(key);
    let shortcut = keys.join("+");
    show_status("success", &format!("✔ {}", display(&shortcut)));
    KEYS.take();
    dom::after(600, move || {
        close();
        let changes = json!({ "shortcutPaste": shortcut });
        wasm_bindgen_futures::spawn_local(settings::update(changes));
    });
}

pub fn listen() {
    dom::on(&dom::html("change-shortcut-btn"), "click", |_: Event| {
        open()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(
            display_on("CommandOrControl+Shift+V", false),
            "Ctrl+Shift+V"
        );
        assert_eq!(display_on("CommandOrControl+Shift+V", true), "Cmd+Shift+V");
        assert_eq!(display_on("Control+Super+F5", false), "Ctrl+Super+F5");
        assert_eq!(
            display_on("Command+Control+Alt+num1", true),
            "Cmd+Ctrl+Alt+num1"
        );
    }

    #[test]
    fn keys() {
        for (code, name) in [
            ("KeyV", Some("V")),
            ("Digit7", Some("7")),
            ("Numpad0", Some("num0")),
            ("F1", Some("F1")),
            ("F24", Some("F24")),
            ("Enter", Some("Return")),
            ("ArrowLeft", Some("Left")),
            ("PageUp", Some("PageUp")),
            ("F25", None),
            ("F01", None),
            ("ControlLeft", None),
            ("ShiftRight", None),
            ("NumpadEnter", None),
            ("Key", None),
            ("", None),
        ] {
            assert_eq!(key_name(code).as_deref(), name, "{code}");
        }
    }
}
