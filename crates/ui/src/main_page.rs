//! The main window.

use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use web_sys::{Event, HtmlElement, KeyboardEvent, MediaQueryList, MouseEvent};

use crate::api::{call, send};
use crate::dom::{self, attribute, toggle_class};
use crate::i18n::{set_translations, translate_page};
use crate::state::{self, Data, Settings};
use crate::{
    diagnostics, filters, form, library, settings, shortcut, templates, test_tab, updates,
};

pub fn system_is_dark() -> Option<MediaQueryList> {
    let query = dom::window().match_media("(prefers-color-scheme: dark)");
    query.ok().flatten()
}

pub fn is_dark(theme: &str) -> bool {
    theme == "dark" || (theme == "auto" && system_is_dark().is_some_and(|query| query.matches()))
}

pub fn update_theme() {
    let theme = state::read(|s| s.settings.theme.clone());
    toggle_class(&dom::body(), "dark-theme", is_dark(&theme));
}

pub fn translate() {
    translate_page(&state::read(|s| s.settings.language.clone()));
    form::update_categories();
    updates::translate();
}

pub fn open_modal(id: &str) {
    let modal = dom::html(id);
    toggle_class(&modal, "active", true);
    // The first field, rather than the cross that closes the window
    let find = |selector| modal.query_selector(selector).ok().flatten();
    let first = find("input, select, textarea").or_else(|| find("button"));
    if let Some(first) = first.and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        let _ = first.focus();
    }
}

fn close_modal(id: &str) {
    match id {
        "filter-modal" => form::close(),
        _ => shortcut::close(),
    }
}

fn open_tab(tab: &str) {
    for button in dom::all(".tab-button") {
        toggle_class(&button, "active", attribute(&button, "data-tab") == tab);
    }
    for content in dom::all(".tab-content") {
        toggle_class(&content, "active", content.id() == format!("content-{tab}"));
    }
    if tab == "settings" {
        wasm_bindgen_futures::spawn_local(diagnostics::refresh());
    }
    if tab == "templates" {
        wasm_bindgen_futures::spawn_local(library::refresh());
    }
}

fn listen() {
    for button in dom::all(".tab-button") {
        let tab = attribute(&button, "data-tab");
        dom::on(&button, "click", move |_: Event| open_tab(&tab));
    }
    for button in dom::all("[data-close]") {
        let modal = attribute(&button, "data-close");
        dom::on(&button, "click", move |_: Event| close_modal(&modal));
    }
    // A click next to a window closes it
    for id in ["filter-modal", "shortcut-modal"] {
        let modal = dom::html(id);
        dom::on(&modal.clone(), "mousedown", move |event: MouseEvent| {
            if event.target().as_ref() == Some(modal.as_ref()) {
                close_modal(id);
            }
        });
    }
    dom::on(&dom::document(), "keydown", |event: KeyboardEvent| {
        if event.key() == "Escape"
            && dom::all(".dialog-overlay").is_empty()
            && dom::has_class(&dom::html("filter-modal"), "active")
        {
            form::close();
        }
    });
    if let Some(query) = system_is_dark() {
        dom::on(&query, "change", |_: Event| update_theme());
    }
    filters::listen();
    form::listen();
    test_tab::listen();
    templates::listen();
    library::listen();
    settings::listen();
    shortcut::listen();
    diagnostics::listen();
    updates::listen();
}

pub async fn start() {
    #[derive(Deserialize)]
    struct Initial {
        settings: Settings,
        translations: Value,
        locales: Vec<String>,
        platform: String,
        #[serde(flatten)]
        data: Data,
    }
    let initial: Initial = match call("app:get-state", json!([])).await {
        Ok(initial) => initial,
        Err(code) => return web_sys::console::error_1(&code.into()),
    };
    set_translations(initial.translations);
    toggle_class(
        &dom::body(),
        &format!("platform-{}", initial.platform),
        true,
    );
    state::change(|s| {
        s.settings = initial.settings;
        s.locales = initial.locales;
        s.platform = initial.platform;
    });
    filters::load_collapsed();
    update_theme();
    translate();
    settings::render();
    filters::apply(initial.data);
    listen();
    diagnostics::refresh().await;
    send("app:ready", json!([]));
}
