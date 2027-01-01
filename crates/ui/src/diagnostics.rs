//! Settings › System compatibility.

use serde::Deserialize;
use serde_json::json;
use web_sys::Event;

use crate::api::call;
use crate::dom::{self, escape};
use crate::i18n::t;
use crate::shortcut;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Diagnostics {
    platform: String,
    session: String,
    desktop: String,
    is_app_image: bool,
    version: String,
    tauri: String,
    shortcut: Shortcut,
    paste_backends: Vec<PasteBackend>,
    clipboard_backend: String,
    watch_mode: String,
    tray_available: bool,
    accessibility: bool,
    paste_command: String,
}

#[derive(Deserialize)]
struct Shortcut {
    accelerator: String,
    registered: bool,
    method: Option<String>,
}

#[derive(Deserialize)]
struct PasteBackend {
    name: String,
    available: bool,
    reliable: bool,
}

impl Diagnostics {
    fn is_gnome_shortcut(&self) -> bool {
        self.shortcut.method.as_deref() == Some("gnome")
    }

    fn available_backends(&self) -> impl Iterator<Item = &PasteBackend> {
        self.paste_backends.iter().filter(|b| b.available)
    }

    fn rows(&self) -> [(String, String); 7] {
        let mark = |on: bool| if on { "✔" } else { "✖" };
        let mut session = match self.session.as_str() {
            "windows" => "Windows",
            "macos" => "macOS",
            "x11" => "X11",
            "wayland" => "Wayland",
            "unknown" => "?",
            other => other,
        }
        .to_owned();
        if !self.desktop.is_empty() {
            session += &format!(" — {}", self.desktop);
        }
        if self.is_app_image {
            session += " (AppImage)";
        }
        let mut shortcut = format!(
            "{} — {}",
            shortcut::display(&self.shortcut.accelerator),
            mark(self.shortcut.registered)
        );
        if self.is_gnome_shortcut() {
            shortcut += &format!(" ({})", t("system.viaGnome"));
        }
        let backends: Vec<String> = self
            .available_backends()
            .map(|b| b.name.clone() + if b.reliable { "" } else { " (XWayland)" })
            .collect();
        let paste = if backends.is_empty() {
            format!("✖ {}", t("system.none"))
        } else {
            backends.join(", ")
        };
        let watch = crate::i18n::lookup(&format!("system.watch.{}", self.watch_mode));
        [
            (t("system.session"), session),
            (t("system.shortcut"), shortcut),
            (t("system.pasteBackend"), paste),
            (t("system.clipboardBackend"), self.clipboard_backend.clone()),
            (
                t("system.autoMode"),
                watch.unwrap_or_else(|| self.watch_mode.clone()),
            ),
            (t("system.tray"), mark(self.tray_available).to_owned()),
            (
                "Version".to_owned(),
                format!("{} (Tauri {})", self.version, self.tauri),
            ),
        ]
    }

    /// Advice for what does not work on this computer.
    fn hints(&self) -> Vec<String> {
        let registered = self.shortcut.registered;
        let mut hints = Vec::new();
        if self.platform == "linux" {
            let gnome = self.is_gnome_shortcut();
            if gnome {
                hints.push(t("system.hintGnomeShortcut"));
            }
            if self.session == "wayland" {
                if !gnome {
                    hints.push(t("system.hintWaylandShortcut"));
                }
                if !self.available_backends().any(|b| b.reliable) {
                    hints.push(t("system.hintWaylandPaste"));
                }
                if self.clipboard_backend != "wl-clipboard" {
                    hints.push(t("system.hintWlClipboard"));
                }
                if self.watch_mode == "limited" {
                    hints.push(t("system.hintWatchLimited"));
                }
            } else if self.available_backends().next().is_none() {
                hints.push(t("system.hintX11Paste"));
            }
            if !registered {
                hints.push(t("system.hintShortcutFailed"));
            }
            hints.push(t("system.hintTray"));
        } else if self.needs_accessibility() {
            hints.push(t("system.hintMacAccessibility"));
        } else if !registered {
            hints.push(t("system.hintShortcutFailed"));
        }
        hints
    }

    fn needs_accessibility(&self) -> bool {
        self.platform == "darwin" && !self.accessibility
    }
}

pub async fn refresh() {
    let d: Diagnostics = match call("app:diagnostics", json!([])).await {
        Ok(diagnostics) => diagnostics,
        Err(code) => return web_sys::console::error_1(&code.into()),
    };
    let (text, class) = if d.shortcut.registered {
        (t("system.active"), "badge ok")
    } else {
        (t("system.unavailable"), "badge warn")
    };
    dom::set_text("shortcut-badge", &text);
    dom::html("shortcut-badge").set_class_name(class);
    dom::show("shortcut-badge", true);

    let rows = d.rows().map(|(name, value)| {
        let (name, value) = (escape(&name), escape(&value));
        format!("<tr><th>{name}</th><td>{value}</td></tr>")
    });
    dom::html("diag-table").set_inner_html(&rows.concat());

    let hints = d.hints();
    dom::show("diag-hint", !hints.is_empty());
    let hints = hints.iter().map(|h| format!("<p>{}</p>", escape(h)));
    dom::html("diag-hint").set_inner_html(&hints.collect::<String>());

    dom::show("diag-command-group", d.platform == "linux");
    dom::set_value("diag-command", &d.paste_command);
    dom::show("diag-accessibility-btn", d.needs_accessibility());
}

pub fn listen() {
    dom::on(&dom::html("diag-command"), "focus", |_: Event| {
        dom::input("diag-command").select();
    });
    dom::on_async("diag-accessibility-btn", "click", || async {
        let _ = call::<bool>("app:request-accessibility", json!([])).await;
        dom::after(1500, || wasm_bindgen_futures::spawn_local(refresh()));
    });
}
