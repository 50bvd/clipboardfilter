//! Settings tab.

use serde::Deserialize;
use serde_json::{Value, json};
use web_sys::{Event, HtmlOptionElement, HtmlSelectElement};

use crate::api::{call, call_or_alert, listen as listen_app};
use crate::dom::{self, create};
use crate::i18n::{error_message, set_translations, t, t_with};
use crate::state::{self, Data, Settings};
use crate::{diagnostics, dialogs, filters, main_page, shortcut};

const LOCALE_NAMES: [(&str, &str); 5] = [
    ("en", "English"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("it", "Italiano"),
];

/// The fields that are saved as soon as they change.
const FIELDS: [&str; 10] = [
    "language-select",
    "theme-select",
    "notifications-check",
    "autostart-check",
    "startminimized-check",
    "pastemode-select",
    "autofilter-check",
    "clearclipboard-select",
    "checkupdates-check",
    "updatechannel-select",
];

fn add_option(select: &HtmlSelectElement, value: &str, text: &str) {
    let option: HtmlOptionElement = create("option", "", text);
    option.set_value(value);
    dom::append(select, &option);
}

pub fn render() {
    let (s, locales) = state::read(|s| (s.settings.clone(), s.locales.clone()));
    let languages: HtmlSelectElement = dom::find("language-select");
    languages.set_text_content(None);
    for locale in &locales {
        let name = LOCALE_NAMES.iter().find(|(code, _)| code == locale);
        add_option(&languages, locale, name.map_or(locale, |(_, name)| name));
    }
    languages.set_value(&s.language);

    // The configuration file can hold another delay than the proposed ones
    let delays: HtmlSelectElement = dom::find("clearclipboard-select");
    let delay = s.clear_clipboard_seconds.to_string();
    delays.set_value(&delay);
    if delays.value() != delay {
        add_option(&delays, &delay, &format!("{delay} s"));
        delays.set_value(&delay);
    }

    dom::set_value("theme-select", &s.theme);
    dom::set_value("pastemode-select", &s.paste_mode);
    dom::set_value("updatechannel-select", &s.update_channel);
    dom::set_checked("notifications-check", s.notifications);
    dom::set_checked("autostart-check", s.auto_start);
    dom::set_checked("startminimized-check", s.start_minimized);
    dom::set_checked("autofilter-check", s.auto_filter);
    dom::set_checked("checkupdates-check", s.check_updates);
    dom::set_text("shortcut-display", &shortcut::display(&s.shortcut_paste));
}

fn read_form() -> Value {
    json!({
        "language": dom::value("language-select"),
        "theme": dom::value("theme-select"),
        "notifications": dom::is_checked("notifications-check"),
        "autoStart": dom::is_checked("autostart-check"),
        "startMinimized": dom::is_checked("startminimized-check"),
        "pasteMode": dom::value("pastemode-select"),
        "autoFilter": dom::is_checked("autofilter-check"),
        "clearClipboardSeconds": dom::value("clearclipboard-select").parse().unwrap_or(0),
        "checkUpdates": dom::is_checked("checkupdates-check"),
        "updateChannel": dom::value("updatechannel-select")
    })
}

/// Saves some settings, and shows the result.
pub async fn update(changes: Value) {
    #[derive(Deserialize)]
    struct Updated {
        settings: Settings,
        translations: Value,
        error: Option<String>,
    }
    let result: Updated = match call("settings:update", json!([changes])).await {
        Ok(result) => result,
        Err(code) => {
            dialogs::alert(&error_message(&code)).await;
            return render();
        }
    };
    if replace(result.settings) {
        translate(result.translations);
    }
    if let Some(code) = result.error {
        dialogs::alert(&error_message(&code)).await;
    }
    diagnostics::refresh().await;
}

/// Shows new settings; returns whether the language is another one.
fn replace(settings: Settings) -> bool {
    let language = settings.language.clone();
    let before = state::change(|s| std::mem::replace(&mut s.settings, settings));
    render();
    main_page::update_theme();
    before.language != language
}

fn translate(translations: Value) {
    set_translations(translations);
    main_page::translate();
    filters::render();
}

async fn reset_defaults() {
    #[derive(Deserialize)]
    struct Reset {
        count: usize,
        #[serde(flatten)]
        data: Data,
    }
    if !dialogs::confirm(&t("settings.resetAllConfirm")).await {
        return;
    }
    if let Some(result) = call_or_alert::<Reset>("data:reset-defaults", json!([])).await {
        filters::apply(result.data);
        let message = format!("{} {}.", result.count, t("settings.filtersReset"));
        dialogs::alert(&message).await;
    }
}

async fn delete_custom() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Deleted {
        deleted_filters: usize,
        deleted_folders: usize,
        #[serde(flatten)]
        data: Data,
    }
    let (count, folders) = state::read(|s| {
        let own = s
            .filters
            .iter()
            .filter(|f| !f.is_default() || f.folder.is_some());
        (own.count(), s.folders.len())
    });
    if count == 0 && folders == 0 {
        return dialogs::alert(&t("settings.noCustomFilters")).await;
    }
    let question = t_with("settings.deleteAllConfirm", &[("0", &count.to_string())]);
    if !dialogs::confirm_danger(&question).await {
        return;
    }
    if let Some(result) = call_or_alert::<Deleted>("data:delete-custom", json!([])).await {
        filters::apply(result.data);
        let message = format!(
            "{} {} {} {} {}.",
            result.deleted_filters,
            t("settings.customFiltersDeleted"),
            t("settings.and"),
            result.deleted_folders,
            t("settings.foldersDeleted")
        );
        dialogs::alert(&message).await;
    }
}

pub fn listen() {
    for id in FIELDS {
        dom::on(&dom::html(id), "change", |_: Event| {
            wasm_bindgen_futures::spawn_local(update(read_form()));
        });
    }
    dom::on_async("reset-all-defaults-btn", "click", reset_defaults);
    dom::on_async("delete-all-custom-btn", "click", delete_custom);
    // Changed from the tray icon, for example
    listen_app("settings-changed", |settings: Settings| {
        if replace(settings) {
            wasm_bindgen_futures::spawn_local(async {
                if let Ok(translations) = call("app:get-translations", json!([])).await {
                    translate(translations);
                }
            });
        }
    });
}
