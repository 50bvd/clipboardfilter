//! Test tab: shows what the filters do to a text.

use serde::Deserialize;
use serde_json::json;
use web_sys::Event;

use crate::api::call;
use crate::dialogs;
use crate::dom::{self, escape};
use crate::i18n::{error_message, t, t_with};
use crate::state;

#[derive(Deserialize)]
struct Detail {
    id: String,
    count: usize,
}

#[derive(Deserialize)]
struct Filtered {
    filtered: String,
    count: usize,
    details: Vec<Detail>,
}

fn show_status(kind: &str, text: &str) {
    dom::set_text("test-status", text);
    dom::html("test-status").set_class_name(&format!("test-status {kind}"));
    dom::show("test-status", true);
}

async fn run(asked: bool) {
    let text = dom::value("test-input");
    if text.trim().is_empty() {
        dom::set_value("test-output", "");
        dom::show("test-status", false);
        dom::set_text("test-details", "");
        if asked {
            dialogs::alert(&t("test.noInput")).await;
        }
        return;
    }
    let result: Filtered = match call("filters:test", json!([text])).await {
        Ok(result) => result,
        Err(code) => return show_status("error", &error_message(&code)),
    };
    dom::set_value("test-output", &result.filtered);
    if result.count > 0 {
        let count = result.count.to_string();
        show_status("success", &t_with("test.filtered", &[("count", &count)]));
    } else {
        show_status("info", &t("test.noMatches"));
    }
    let details = result.details.iter().filter_map(|detail| {
        let name = state::filter(&detail.id)?.name();
        Some(format!(
            r#"<li><span>{}</span><span class="badge">{}</span></li>"#,
            escape(&name),
            detail.count
        ))
    });
    dom::html("test-details").set_inner_html(&details.collect::<String>());
}

pub fn listen() {
    dom::on_async("apply-filters-btn", "click", || run(true));
    let typing = dom::Debounce::new(250);
    dom::on(&dom::html("test-input"), "input", move |_: Event| {
        typing.run(|| {
            if dom::is_checked("test-live") {
                wasm_bindgen_futures::spawn_local(run(false));
            }
        });
    });
}
