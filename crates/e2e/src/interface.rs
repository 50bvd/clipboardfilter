//! Uses every part of the main window, as a user does.

use std::fs;
use std::path::Path;

use serde_json::json;

use crate::common::{Checked, ensure, same, step, until, wait_for};
use crate::driver::{ALT, CONTROL, Driver, ENTER, ESCAPE, SHIFT};
use crate::fixtures;
use crate::linux::Session;

const CARD: &str = ".filter-card";
const OK: &str = ".dialog-buttons button:last-child";
const CANCEL: &str = ".dialog-buttons button:first-child";

/// The default filters, and the one of the copied configuration.
pub const FILTERS: usize = 113;

pub struct Interface<'a> {
    pub driver: &'a Driver,
    pub session: &'a Session,
    pub shots: Option<&'a Path>,
}

impl Interface<'_> {
    fn open_tab(&self, name: &str) -> Checked {
        self.driver.click(&format!("[data-tab={name}]"))?;
        self.driver.wait_for(&format!("#content-{name}.active"))
    }

    /// Answers the message on the screen; returns its text.
    fn answer(&self, button: &str) -> Checked<String> {
        self.driver.wait_for(".dialog-overlay")?;
        let text = self.driver.text(".dialog-message")?;
        self.driver.click(button)?;
        Ok(text)
    }

    fn choose(&self, list: &str, value: &str) -> Checked {
        self.driver
            .click(&format!("{list} option[value='{value}']"))
    }

    fn setting(&self, name: &str, expected: serde_json::Value) -> Checked {
        wait_for(name, || {
            Ok(self.session.config()?["settings"][name] == expected)
        })
    }

    pub fn run(&self) -> Checked {
        step("the page has no access to the system", || self.access())?;
        step("searches the filters", || self.search())?;
        step("adds and changes a filter", || self.filter_form())?;
        step("organizes filters in folders", || self.folders())?;
        step("enables and folds a category", || self.category())?;
        step("filters the text of the Test tab", || self.test_tab())?;
        step("imports a template", || self.templates())?;
        step("enables filters by country and by job", || self.library())?;
        step("makes a template from some filters", || self.own_template())?;
        step("changes the settings and stores them", || self.settings())?;
        step("records another shortcut", || self.shortcut())?;
        step("describes the system", || self.diagnostics())?;
        step("deletes the user's filters", || self.data())
    }

    fn access(&self) -> Checked {
        let found = "typeof require + typeof process + typeof window.__TAURI__";
        same(
            self.driver.evaluate(found)?,
            json!("undefinedundefinedundefined"),
        )?;
        for command in [
            "plugin:opener|open_url",
            "plugin:dialog|open",
            "plugin:event|emit",
            "plugin:autostart|enable",
        ] {
            let answer = self.driver.invoke(command, &json!({}))?.to_string();
            ensure(
                answer.contains("not allowed"),
                format!("{command}: {answer}"),
            )?;
        }
        let forbidden = json!({ "channel": "files:read", "args": [] });
        same(
            self.driver.invoke("ipc", &forbidden)?,
            json!("error forbidden"),
        )
    }

    fn search(&self) -> Checked {
        let d = self.driver;
        d.type_in("#filter-search", "SLACK")?;
        until("fewer filters", || {
            let count = d.count(CARD)?;
            Ok((count > 0 && count < 10).then_some(()))
        })?;
        d.fill("#filter-search", "nothing like this")?;
        d.wait_for(".no-results")?;
        d.fill("#filter-search", "")?;
        d.wait_for_count(CARD, FILTERS)
    }

    fn filter_form(&self) -> Checked {
        let d = self.driver;
        d.click("#add-filter-btn")?;
        d.wait_for("#filter-modal.active")?;
        d.click("#filter-save")?;
        self.answer(OK)?;
        d.type_in("#filter-description", "Ticket <b>&amp;</b>")?;
        d.click("#filter-save")?;
        self.answer(OK)?;

        // The pattern is checked while it is typed
        let (error, pattern) = ("#filter-pattern-error", "#filter-pattern");
        d.click("#filter-regex")?;
        d.type_in(pattern, "(TICKET")?;
        d.wait_for_property(error, "hidden", "false")?;
        ensure(!d.text(error)?.is_empty(), "no error is shown")?;
        d.click("#filter-save")?;
        d.fill(pattern, "a*")?;
        d.wait_for_property(error, "hidden", "false")?;
        d.fill(pattern, r"TICKET-\d+")?;
        d.wait_for_property(error, "hidden", "true")?;
        d.type_in("#filter-replacement", "[ticket]")?;
        self.choose("#filter-category", "default:Finance")?;
        d.click("#filter-save")?;
        d.wait_for_count(CARD, FILTERS + 1)?;
        same(d.count("#filter-modal.active")?, 0)?;

        // Its name is a text, not HTML
        same(d.count(&format!("{CARD} b"))?, 0)?;
        let config = self.session.config()?;
        let added = config["filters"]
            .as_array()
            .ok_or("no filters")?
            .last()
            .unwrap();
        same(&added["description"], &json!("Ticket <b>&amp;</b>"))?;
        same(&added["category"], &json!("Finance"))?;
        same(&added["useRegex"], &json!(true))?;

        let id = added["id"].as_str().ok_or("no id")?.to_owned();
        let edit = format!("[data-action=edit-filter][data-id='{id}']");
        d.click(&edit)?;
        d.wait_for_property(pattern, "value", r"TICKET-\d+")?;
        d.wait_for_property("#filter-category", "value", "default:Finance")?;
        d.fill("#filter-description", "Ticket")?;
        d.click("#filter-save")?;
        d.wait_for_count("#filter-modal.active", 0)?;
        let config = self.session.config()?;
        let changed = config["filters"].as_array().and_then(|f| f.last());
        same(
            &changed.ok_or("no filters")?["description"],
            &json!("Ticket"),
        )?;

        // Escape and the cross change nothing
        d.click(&edit)?;
        d.wait_for("#filter-modal.active")?;
        d.type_in("#filter-description", ESCAPE)?;
        d.wait_for_count("#filter-modal.active", 0)?;
        d.click(&edit)?;
        d.click("#filter-modal .modal-close")?;
        d.wait_for_count("#filter-modal.active", 0)?;

        // A default filter which is not renamed stays translated
        d.click("[data-action=edit-filter][data-id=id0]")?;
        d.wait_for("#filter-modal.active")?;
        d.fill("#filter-replacement", "changed")?;
        d.click("#filter-save")?;
        d.wait_for_count("#filter-modal.active", 0)?;
        let config = self.session.config()?;
        same(&config["filters"][0]["replacement"], &json!("changed"))?;
        ensure(
            config["filters"][0]["description"].is_null(),
            "a name was added",
        )
    }

    fn folders(&self) -> Checked {
        let d = self.driver;
        let copy = "[data-action=copy-to-folder][data-id=mine]";
        // No folder yet: proposes to add one
        d.click(copy)?;
        self.answer(OK)?;
        d.wait_for(".emoji-picker")?;
        d.click(".emoji-btn:nth-child(3)")?;
        same(d.count(".emoji-btn.selected")?, 1)?;
        d.type_in(".dialog-box input", "Client A")?;
        d.type_in(".dialog-box input", ENTER)?;
        d.wait_for("[data-action=edit-folder]")?;

        d.click(copy)?;
        d.click(".dialog-list-item")?;
        d.wait_for("[data-action=remove-from-folder]")?;
        d.wait_for_count(CARD, FILTERS + 2)?;
        let config = self.session.config()?;
        same(&config["customFolders"][0]["name"], &json!("Client A"))?;
        same(&config["customFolders"][0]["icon"], &json!("🎯"))?;

        d.click("[data-action=toggle-group][data-type=folder]")?;
        d.wait_for(".filter-category:first-child .filter-card.disabled")?;

        d.click("[data-action=edit-folder]")?;
        d.fill(".dialog-box input", "Client B")?;
        d.click(OK)?;
        until("another name", || {
            let title = d.text(".filter-category:first-child .category-title")?;
            Ok(title.contains("🎯 Client B").then_some(()))
        })?;

        d.click("[data-action=delete-folder]")?;
        self.answer(CANCEL)?;
        d.wait_for_count(CARD, FILTERS + 2)?;
        d.click("[data-action=delete-folder]")?;
        let question = self.answer(OK)?;
        ensure(question.contains('1'), question)?;
        d.wait_for_count(CARD, FILTERS + 1)
    }

    fn category(&self) -> Checked {
        let d = self.driver;
        let enabled = || -> Checked<usize> {
            let config = self.session.config()?;
            let filters = config["filters"].as_array().ok_or("no filters")?;
            let enabled = filters
                .iter()
                .filter(|f| f["category"] == "HR" && f["enabled"] == true);
            Ok(enabled.count())
        };
        let group = "[data-action=toggle-group][data-id=HR]";
        d.click(group)?;
        let first = until("category", || {
            Ok(Some(enabled()?).filter(|n| [0, 5].contains(n)))
        })?;
        d.click(group)?;
        wait_for("the other state", || Ok(enabled()? == 5 - first))?;
        // Once the list is shown again: a click during this change is lost
        let count = ".category-header[data-key=category-HR] .category-count";
        let shown = format!("({}/5)", 5 - first);
        d.wait_for_property(count, "textContent", &shown)?;
        d.click(".category-header[data-key=category-HR] .category-title")?;
        d.wait_for(".filter-category.collapsed [data-id=HR]")?;
        d.click(".category-header[data-key=category-HR] .category-title")?;
        d.wait_for_count(".filter-category.collapsed", 0)?;

        d.click("[data-action=delete-filter][data-id=id1]")?;
        self.answer(OK)?;
        d.wait_for_count(CARD, FILTERS)
    }

    fn test_tab(&self) -> Checked {
        let d = self.driver;
        self.open_tab("test")?;
        d.click("#apply-filters-btn")?;
        self.answer(OK)?;
        let (input, output) = ("#test-input", "#test-output");
        d.paste(
            input,
            &format!("{}\nPROJET-42 é😀 TICKET-7", fixtures::sample()),
        )?;
        let text = until("result", || {
            let text = d.property(output, "value")?;
            Ok(text.contains("[ticket]").then_some(text))
        })?;
        for secret in [fixtures::OPENAI, fixtures::GITHUB, fixtures::PASSWORD] {
            ensure(!text.contains(secret), "a secret is not masked")?;
        }
        ensure(text.ends_with("[projet] é😀 [ticket]"), &text)?;
        ensure(d.count("#test-details li")? > 5, "no details")?;
        d.paste(input, "nothing")?;
        d.wait_for_property(output, "value", "nothing")?;
        d.wait_for("#test-status.info")?;

        // Without the live preview: only on demand
        d.click("#test-live")?;
        d.paste(input, "PROJET-5")?;
        d.click("#apply-filters-btn")?;
        d.wait_for_property(output, "value", "[projet]")
    }

    fn templates(&self) -> Checked {
        let d = self.driver;
        self.open_tab("templates")?;
        let template = self.session.home.join("template.json");
        let import = |content: String| {
            fs::write(&template, content)?;
            d.type_in("#import-file-input", template.to_str().unwrap())
        };
        import("{ not json".into())?;
        self.answer(OK)?;
        let filter = |pattern: &str| json!({ "category": "Imported", "description": pattern, "pattern": pattern, "replacement": "-", "useRegex": true });
        let filters = [filter("one"), filter("two"), filter("(invalid")];
        import(format!(
            "\u{FEFF}{}",
            json!({ "name": "My <i>template", "filters": filters })
        ))?;
        let question = self.answer(OK)?;
        ensure(question.contains("My <i>template"), &question)?;
        ensure(question.contains('3'), question)?;
        let result = self.answer(OK)?;
        ensure(result.contains('2') && result.contains('1'), result)?;
        d.wait_for_count(CARD, FILTERS + 2)?;

        // The name, then cancelled
        d.click("#export-template-btn")?;
        d.wait_for(".dialog-box input")?;
        d.wait_for_property(".dialog-box input", "value", "My Template")?;
        d.click(OK)?;
        d.wait_for_property(".dialog-box input", "value", "")?;
        d.type_in(".dialog-box input", ESCAPE)?;
        d.wait_for_count(".dialog-overlay", 0)?;

        // Kept in the library, where it can be disabled and deleted
        let own = "[data-key^='user/']";
        d.wait_for(&format!("{own} [data-action=group]:checked"))?;
        d.click(&format!("{own} [data-action=group]"))?;
        d.wait_for_count(CARD, FILTERS)?;
        d.click(&format!("{own} [data-action=group]"))?;
        d.wait_for_count(CARD, FILTERS + 2)?;
        d.click(&format!("{own} [data-action=delete]"))?;
        let question = self.answer(OK)?;
        ensure(question.contains("My <i>template"), question)?;
        d.wait_for_count(CARD, FILTERS)?;
        d.wait_for(".library-list .no-results")
    }

    fn library(&self) -> Checked {
        let d = self.driver;
        self.open_tab("templates")?;
        d.click(".library-section[data-section=countries]")?;
        d.wait_for_count(".library-list > .filter-category", 40)?;

        // One filter of one theme
        d.click("[data-key='country/fr'] .category-title")?;
        d.click("[data-key='country/fr#identity'] .category-title")?;
        d.screenshot(self.shots, "3-library")?;
        d.click("[data-preset='country/fr'][data-filter=cni]")?;
        d.wait_for_count(CARD, FILTERS + 1)?;
        let group = "[data-action=group][data-preset='country/fr'][data-theme='']";
        d.wait_for_property(group, "indeterminate", "true")?;

        // The whole country, then none of it
        d.click(group)?;
        wait_for("the filters of France", || {
            let config = self.session.config()?;
            let filters = config["filters"].as_array().ok_or("no filters")?;
            let nir = filters
                .iter()
                .find(|f| f["descriptionKey"] == "filters.finance.nirFrance");
            Ok(nir.ok_or("no NIR filter")?["enabled"] == true)
        })?;
        let config = self.session.config()?;
        same(&config["customFolders"][0]["name"], &json!("France"))?;
        d.wait_for(&format!("{group}:checked"))?;
        ensure(d.count(CARD)? > FILTERS + 5, "the filters are missing")?;
        self.open_tab("test")?;
        d.paste("#test-input", "Permis n° 123456789012, tél. 06 12 34 56 78")?;
        d.click("#apply-filters-btn")?;
        d.wait_for_property(
            "#test-output",
            "value",
            "Permis n° ***PERMIS***, tél. ***PHONE***",
        )?;
        self.open_tab("templates")?;
        d.click(group)?;
        d.wait_for_count(CARD, FILTERS)?;
        same(
            self.session.config()?["customFolders"]
                .as_array()
                .map(Vec::len),
            Some(0),
        )?;

        // The search opens what it finds
        d.type_in("#library-search", "aadhaar")?;
        d.wait_for_count(".library-list > .filter-category", 1)?;
        d.wait_for("[data-preset='country/in'][data-filter=aadhaar]")?;
        d.fill("#library-search", "")?;

        d.click(".library-section[data-section=jobs]")?;
        d.wait_for_count(".library-list > .filter-category", 12)?;
        let health = "[data-action=group][data-preset='job/health'][data-theme='']";
        d.click(health)?;
        d.wait_for("[data-action=edit-folder]")?;
        d.wait_for(&format!("{health}:checked"))?;
        d.click(health)?;
        d.wait_for_count(CARD, FILTERS)
    }

    fn own_template(&self) -> Checked {
        let d = self.driver;
        d.click("#create-template-btn")?;
        d.wait_for(".dialog-filters")?;
        d.wait_for(&format!("{OK}[disabled]"))?;
        d.type_in(".dialog-wide input[type=search]", "projet")?;
        d.click(".dialog-filters .library-filter:not([hidden]) input")?;
        d.screenshot(self.shots, "4-choose-filters")?;
        d.click(OK)?;
        d.wait_for(".emoji-picker")?;
        d.type_in(".dialog-box input", &format!("Chantier{ENTER}"))?;
        let own = "[data-key^='user/']";
        d.wait_for(&format!("{own} [data-action=export]"))?;
        ensure(d.text(own)?.contains("Chantier"), "another name")?;
        d.click(&format!("{own} [data-action=group]"))?;
        d.wait_for_count(CARD, FILTERS + 1)?;
        d.click(&format!("{own} [data-action=delete]"))?;
        self.answer(OK)?;
        d.wait_for_count(CARD, FILTERS)
    }

    fn settings(&self) -> Checked {
        let d = self.driver;
        self.open_tab("settings")?;
        self.choose("#theme-select", "dark")?;
        d.wait_for("body.dark-theme")?;
        self.setting("theme", json!("dark"))?;
        self.choose("#clearclipboard-select", "30")?;
        self.setting("clearClipboardSeconds", json!(30))?;
        self.choose("#clearclipboard-select", "0")?;
        self.setting("clearClipboardSeconds", json!(0))?;
        self.choose("#updatechannel-select", "stable")?;
        self.setting("updateChannel", json!("stable"))?;
        d.click("#startminimized-check")?;
        self.setting("startMinimized", json!(true))?;

        let tab = "[data-tab=settings]";
        let french = d.text(tab)?;
        self.choose("#language-select", "en")?;
        d.wait_for_property(tab, "textContent", "Settings")?;
        d.wait_for_property("html", "lang", "en")?;
        let placeholder = d.property("#filter-search", "placeholder")?;
        ensure(placeholder.starts_with("Search"), placeholder)?;
        self.choose("#language-select", "fr")?;
        d.wait_for_property(tab, "textContent", &french)
    }

    fn shortcut(&self) -> Checked {
        let d = self.driver;
        let record = |keys: &str| {
            d.click("#change-shortcut-btn")?;
            d.wait_for("#shortcut-modal.active")?;
            d.type_in("body", keys)?;
            d.wait_for_count("#shortcut-modal.active", 0)
        };
        record(ESCAPE)?;
        d.wait_for_property("#shortcut-display", "textContent", "Ctrl+Shift+V")?;
        record(&format!("{CONTROL}{ALT}p"))?;
        d.wait_for_property("#shortcut-display", "textContent", "Ctrl+Alt+P")?;
        self.setting("shortcutPaste", json!("CommandOrControl+Alt+P"))?;
        record(&format!("{CONTROL}{SHIFT}v"))?;
        d.wait_for_property("#shortcut-display", "textContent", "Ctrl+Shift+V")?;
        self.setting("shortcutPaste", json!("CommandOrControl+Shift+V"))
    }

    fn diagnostics(&self) -> Checked {
        let d = self.driver;
        d.wait_for("#shortcut-badge.ok")?;
        until("system", || {
            Ok(d.text("#diag-table")?.contains("X11").then_some(()))
        })?;
        println!("     {}", d.text("#diag-table")?);
        ensure(
            d.property("#diag-command", "value")?.contains("--paste"),
            "no command",
        )
    }

    fn data(&self) -> Checked {
        let d = self.driver;
        // One filter in one folder, and two own filters
        self.open_tab("filters")?;
        d.click("#add-folder-btn")?;
        d.type_in(".dialog-box input", &format!("Temporary{ENTER}"))?;
        d.wait_for("[data-action=edit-folder]")?;
        d.click("[data-action=copy-to-folder][data-id=id2]")?;
        d.click(".dialog-list-item")?;
        d.wait_for_count(CARD, FILTERS + 1)?;

        self.open_tab("settings")?;
        d.click("#delete-all-custom-btn")?;
        let question = self.answer(OK)?;
        ensure(question.contains('3'), question)?;
        let result = self.answer(OK)?;
        ensure(result.starts_with("3 ") && result.contains(" 1 "), result)?;
        d.click("#delete-all-custom-btn")?;
        self.answer(OK)?;
        d.click("#reset-all-defaults-btn")?;
        self.answer(OK)?;
        let result = self.answer(OK)?;
        ensure(result.starts_with("112 "), result)?;
        self.open_tab("filters")?;
        d.wait_for_count(CARD, 112)?;
        d.wait_for_count(".filter-card.disabled", 0)?;

        // Needed by the next steps
        d.click("#add-filter-btn")?;
        d.type_in("#filter-description", "Projet secret")?;
        d.type_in("#filter-pattern", "PROJET-[0-9]+")?;
        d.type_in("#filter-replacement", "[projet]")?;
        d.click("#filter-regex")?;
        d.click("#filter-save")?;
        d.wait_for_count(CARD, FILTERS)
    }
}
