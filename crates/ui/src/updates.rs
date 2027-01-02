//! Settings › Updates (the update window is in `update_page.rs`).

use std::cell::RefCell;

use serde::Deserialize;
use serde_json::json;
use web_sys::{Event, HtmlElement};

use crate::api::{call, listen as listen_app, send};
use crate::dom;
use crate::i18n::{t, t_with};

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct UpdateInfo {
    /// `idle`, `checking`, `up-to-date`, `available` or `error`
    pub status: String,
    pub current: String,
    pub latest: String,
    pub notes: String,
}

impl UpdateInfo {
    pub fn is_available(&self) -> bool {
        self.status == "available"
    }
}

thread_local! {
    /// The last result, to show it again in another language
    static LAST: RefCell<Option<UpdateInfo>> = const { RefCell::new(None) };
}

fn show(info: &UpdateInfo) {
    let (text, class) = match info.status.as_str() {
        "checking" => (t("updates.checking"), ""),
        "available" => {
            let text = t_with("updates.available", &[("version", &info.latest)]);
            (text, " available")
        }
        "up-to-date" => {
            let text = t_with("updates.upToDate", &[("version", &info.current)]);
            (text, "")
        }
        "error" => (t("updates.error"), " error"),
        _ => {
            let text = t_with("updates.current", &[("version", &info.current)]);
            (text, "")
        }
    };
    dom::set_text("update-status", &text);
    dom::html("update-status").set_class_name(&format!("update-status{class}"));
    dom::show("download-update-btn", info.is_available());
    disable("check-updates-btn", info.status == "checking");
}

pub fn disable(button: &str, disabled: bool) {
    let button: HtmlElement = dom::html(button);
    let _ = button.toggle_attribute_with_force("disabled", disabled);
}

fn receive(info: UpdateInfo) {
    show(&info);
    LAST.with_borrow_mut(|last| {
        if info.status != "checking" || last.is_none() {
            *last = Some(info);
        }
    });
}

pub fn translate() {
    if let Some(info) = LAST.with_borrow(Clone::clone) {
        show(&info);
    }
}

async fn ask(channel: &str) {
    let with_status = |status: &str| UpdateInfo {
        status: status.to_owned(),
        ..UpdateInfo::default()
    };
    if channel == "updates:check" {
        receive(with_status("checking"));
    }
    let result = call(channel, json!([])).await;
    receive(result.unwrap_or_else(|_| with_status("error")));
}

pub fn listen() {
    dom::on_async("check-updates-btn", "click", || ask("updates:check"));
    dom::on(&dom::html("download-update-btn"), "click", |_: Event| {
        send("updates:show-window", json!([]));
    });
    listen_app("update-status", receive);
    wasm_bindgen_futures::spawn_local(ask("updates:status"));
}
