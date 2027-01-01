//! Form to add or change a filter.

use serde::Deserialize;
use serde_json::json;
use web_sys::{Event, HtmlOptionElement, HtmlSelectElement};

use crate::api::{call, call_or_alert};
use crate::dom::{self, create};
use crate::i18n::{error_message, t};
use crate::state::{self, DEFAULT_CATEGORIES, category_name, is_default_category};
use crate::{dialogs, filters, main_page};

const MODAL: &str = "filter-modal";
/// Before the name of a default category in the list; folders have their id
const DEFAULT: &str = "default:";

/// Fills the list of categories, and keeps the chosen one.
pub fn update_categories() {
    let select: HtmlSelectElement = dom::find("filter-category");
    let chosen = select.value();
    select.set_text_content(None);
    let add = |value: &str, text: &str| {
        let option: HtmlOptionElement = create("option", "", text);
        option.set_value(value);
        dom::append(&select, &option);
    };
    let mut values = vec![String::new()];
    add("", &t("filterForm.noCategoryOption"));
    for (name, icon) in DEFAULT_CATEGORIES {
        let value = format!("{DEFAULT}{name}");
        add(&value, &format!("{icon} {}", category_name(name)));
        values.push(value);
    }
    let folders = state::read(|s| s.folders.clone());
    if !folders.is_empty() {
        let line: HtmlOptionElement = create("option", "", "──────────");
        line.set_disabled(true);
        dom::append(&select, &line);
    }
    for folder in folders {
        add(&folder.id, &format!("{} {}", folder.icon(), folder.name));
        values.push(folder.id);
    }
    let known = values.contains(&chosen);
    select.set_value(if known { &chosen } else { "" });
}

fn open() {
    main_page::open_modal(MODAL);
}

pub fn close() {
    dom::toggle_class(&dom::html(MODAL), "active", false);
    state::change(|s| s.edited_filter = None);
    clear();
}

fn clear() {
    for id in [
        "filter-description",
        "filter-category",
        "filter-pattern",
        "filter-replacement",
    ] {
        dom::set_value(id, "");
    }
    dom::set_checked("filter-regex", false);
    dom::set_checked("filter-case", false);
    dom::set_checked("filter-enabled", true);
    dom::show("filter-pattern-error", false);
}

pub fn edit(id: &str) {
    let Some(filter) = state::filter(id) else {
        return;
    };
    state::change(|s| s.edited_filter = Some(id.to_owned()));
    update_categories();
    let category = match &filter.folder {
        Some(folder) => folder.clone(),
        None if is_default_category(&filter.category) => format!("{DEFAULT}{}", filter.category),
        None => String::new(),
    };
    dom::set_value("filter-category", &category);
    dom::set_value("filter-description", &filter.name());
    dom::set_value("filter-pattern", &filter.pattern);
    dom::set_value("filter-replacement", &filter.replacement);
    dom::set_checked("filter-regex", filter.use_regex);
    dom::set_checked("filter-case", filter.case_sensitive);
    dom::set_checked("filter-enabled", filter.enabled);
    wasm_bindgen_futures::spawn_local(async {
        check_pattern().await;
    });
    open();
}

/// Shows whether the filtering engine accepts the pattern.
async fn check_pattern() -> bool {
    #[derive(Deserialize)]
    struct Checked {
        error: Option<String>,
        detail: Option<String>,
    }
    let read = || {
        let pattern = dom::value("filter-pattern");
        let (regex, case) = (
            dom::is_checked("filter-regex"),
            dom::is_checked("filter-case"),
        );
        (pattern, regex, case)
    };
    let checked = read();
    let (pattern, regex, case) = &checked;
    let mut error = None;
    if *regex && !pattern.is_empty() {
        error = match call::<Checked>("filters:validate", json!([pattern, case])).await {
            Ok(Checked { error, detail }) => error.map(|code| match detail {
                Some(detail) => format!("{}: {detail}", error_message(&code)),
                None => error_message(&code),
            }),
            Err(code) => Some(error_message(&code)),
        };
    }
    // Typed meanwhile: this answer is outdated
    if read() == checked {
        let message = error.as_deref().unwrap_or_default();
        dom::set_text("filter-pattern-error", message);
        dom::show("filter-pattern-error", error.is_some());
    }
    error.is_none()
}

async fn save() {
    let description = dom::value("filter-description").trim().to_owned();
    let pattern = dom::value("filter-pattern");
    if description.is_empty() {
        return dialogs::alert(&t("errors.descriptionRequired")).await;
    }
    if pattern.trim().is_empty() {
        return dialogs::alert(&t("filterForm.patternRequired")).await;
    }
    if !check_pattern().await {
        return;
    }
    let chosen = dom::value("filter-category");
    let mut data = json!({
        "description": description,
        "pattern": pattern,
        "replacement": dom::value("filter-replacement"),
        "useRegex": dom::is_checked("filter-regex"),
        "caseSensitive": dom::is_checked("filter-case"),
        "enabled": dom::is_checked("filter-enabled"),
        "folder": null
    });
    if let Some(category) = chosen.strip_prefix(DEFAULT) {
        data["category"] = category.into();
    } else if !chosen.is_empty() {
        data["folder"] = chosen.as_str().into();
    }

    let edited = state::read(|s| s.edited_filter.clone()).and_then(|id| state::filter(&id));
    let result = if let Some(filter) = edited {
        if chosen.is_empty() {
            // A category of the user or of a template has no entry in the list
            let removed = is_default_category(&filter.category) && filter.folder.is_none();
            let category = if removed { "Custom" } else { &filter.category };
            data["category"] = category.into();
        }
        // The name of a default filter stays translated if it is not changed
        let unnamed = filter.description.as_deref().unwrap_or_default().is_empty();
        if filter.is_default() && unnamed && description == filter.name() {
            data.as_object_mut().map(|data| data.remove("description"));
        }
        call_or_alert("filters:update", json!([filter.id, data])).await
    } else {
        if data["category"].is_null() {
            data["category"] = "Custom".into();
        }
        call_or_alert("filters:add", json!([data])).await
    };
    if let Some(result) = result {
        filters::apply(result);
        close();
    }
}

pub fn listen() {
    dom::on(&dom::html("add-filter-btn"), "click", |_: Event| {
        state::change(|s| s.edited_filter = None);
        clear();
        open();
    });
    dom::on_async("filter-save", "click", save);
    let check = || async {
        check_pattern().await;
    };
    dom::on_async("filter-regex", "change", check);
    dom::on_async("filter-case", "change", check);
    let typing = dom::Debounce::new(150);
    dom::on(&dom::html("filter-pattern"), "input", move |_: Event| {
        typing.run(move || wasm_bindgen_futures::spawn_local(check()));
    });
}
