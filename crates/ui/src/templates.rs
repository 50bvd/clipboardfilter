//! Templates tab: exports the user's filters to a file, and imports them.

use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Event, File};

use crate::api::call_or_alert;
use crate::i18n::{t, t_with};
use crate::state::{self, Data};
use crate::{dialogs, dom, filters, library};

const MAX_SIZE: f64 = 5.0 * 1024.0 * 1024.0;

/// Asks where to write a template; `about` says which one.
pub async fn export_to_file(about: Value) {
    #[derive(Deserialize)]
    struct Exported {
        saved: bool,
        #[serde(default)]
        count: usize,
    }
    let name = about["name"].as_str().unwrap_or_default().to_owned();
    let result: Option<Exported> = call_or_alert("templates:export", json!([about])).await;
    if let Some(result) = result.filter(|r| r.saved) {
        let values = [("0", name.as_str()), ("1", &result.count.to_string())];
        dialogs::alert(&t_with("templates.exportSuccess", &values)).await;
    }
}

async fn export() {
    if state::read(|s| s.filters.iter().all(|f| f.is_default())) {
        return dialogs::alert(&t("templates.noCustomFilters")).await;
    }
    let question = t("templates.exportPromptName");
    let Some(name) = dialogs::prompt(&question, "My Template").await else {
        return;
    };
    if name.is_empty() {
        return;
    }
    let Some(description) = dialogs::prompt(&t("templates.exportPromptDesc"), "").await else {
        return;
    };
    let Some(author) = dialogs::prompt(&t("templates.exportPromptAuthor"), "").await else {
        return;
    };
    export_to_file(json!({ "name": name, "description": description, "author": author })).await;
}

/// The text of a template, its name and its number of filters.
async fn read(file: &File) -> Option<(String, String, usize)> {
    if file.size() > MAX_SIZE {
        return None;
    }
    let content = JsFuture::from(file.text()).await.ok()?.as_string()?;
    let template: Value = serde_json::from_str(content.trim_start_matches('\u{FEFF}')).ok()?;
    let count = template["filters"].as_array()?.len();
    let name = match template["name"].as_str() {
        Some(name) => name.chars().take(100).collect(),
        None => file.name(),
    };
    Some((content, name, count))
}

async fn import() {
    #[derive(Deserialize)]
    struct Imported {
        added: usize,
        skipped: usize,
        #[serde(flatten)]
        data: Data,
    }
    let input = dom::input("import-file-input");
    let file = input.files().and_then(|files| files.get(0));
    // The same file can then be chosen again
    input.set_value("");
    let Some(file) = file else { return };
    let Some((content, name, count)) = read(&file).await else {
        return dialogs::alert(&t("errors.importError")).await;
    };
    let values = [("0", name.as_str()), ("1", &count.to_string())];
    if !dialogs::confirm(&t_with("templates.importConfirm", &values)).await {
        return;
    }
    let result = call_or_alert::<Imported>("templates:import", json!([content])).await;
    if let Some(result) = result {
        filters::apply(result.data);
        library::show_own_templates().await;
        let added = result.added.to_string();
        let mut message = t_with("templates.importSuccess", &[("0", &added)]);
        if result.skipped > 0 {
            let skipped = result.skipped.to_string();
            message += "\n";
            message += &t_with("templates.importSkipped", &[("0", &skipped)]);
        }
        dialogs::alert(&message).await;
    }
}

pub fn listen() {
    dom::on_async("export-template-btn", "click", export);
    dom::on(&dom::html("import-template-btn"), "click", |_: Event| {
        dom::html("import-file-input").click();
    });
    dom::on_async("import-file-input", "change", import);
}
