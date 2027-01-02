//! What the interface may ask. Everything it sends is validated.

use std::collections::HashSet;
use std::fs;
use std::sync::Arc;

use filter_core::{FilterError, explain_invalid_regex, validate_pattern};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager as _, State};
use tauri_plugin_dialog::DialogExt as _;

use crate::app::{Core, lock};
use crate::library::whole_template;
use crate::locale;
use crate::manager::{Invalid, Manager, clean_text};
use crate::{paste, platform};

const MAX_TEST_TEXT: usize = 10 * 1024 * 1024;
const MAX_IMPORT: usize = 5 * 1024 * 1024;

/// Runs outside of the main thread; errors are codes translated by the
/// interface.
#[tauri::command(async)]
pub fn ipc(
    core: State<'_, Arc<Core>>,
    app: AppHandle,
    channel: &str,
    args: Vec<Value>,
) -> Result<Value, String> {
    let mut args = args.into_iter();
    let first = args.next().unwrap_or_default();
    let second = args.next().unwrap_or_default();
    handle(&core, &app, channel, first, second).map_err(|error| error.0.to_owned())
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn ids(value: &Value) -> HashSet<&str> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(Value::as_str).collect()
}

/// Joins the fields of two JSON objects.
fn with(mut value: Value, other: Value) -> Value {
    if let (Value::Object(value), Value::Object(other)) = (&mut value, other) {
        value.extend(other);
    }
    value
}

fn handle(
    core: &Arc<Core>,
    app: &AppHandle,
    channel: &str,
    first: Value,
    second: Value,
) -> Result<Value, Invalid> {
    // A change of the filters: the new list is returned
    let change = |action: &dyn Fn(&mut Manager) -> Result<Value, Invalid>| {
        let (result, data) = {
            let mut manager = lock(&core.manager);
            (action(&mut manager)?, manager.data())
        };
        core.rules_changed();
        Ok(with(result, data))
    };
    let done = || json!({});

    match channel {
        "app:get-state" => {
            let state = json!({
                "settings": core.settings(),
                "translations": core.translations(),
                "locales": locale::available(),
                "platform": platform::name()
            });
            Ok(with(state, lock(&core.manager).data()))
        }
        "app:get-translations" => Ok(core.translations()),
        "app:diagnostics" => Ok(core.diagnostics()),
        // Sent once the window is complete
        "app:ready" => {
            println!("[Window] Interface ready");
            Ok(true.into())
        }
        "app:open-help" => {
            core.open_help();
            Ok(true.into())
        }
        "app:request-accessibility" => Ok(paste::is_allowed(true).into()),

        "updates:status" => Ok(json!(*lock(&core.update))),
        "updates:check" => Ok(json!(core.check_updates(true))),
        "updates:open" => {
            let info = lock(&core.update).clone();
            core.open_url(info.page());
            Ok(true.into())
        }
        "updates:show-window" => {
            core.show_update_window();
            Ok(true.into())
        }
        "updates:download-state" => Ok(json!(core.installer.progress())),
        "updates:download" => {
            core.download_update();
            Ok(json!(core.installer.progress()))
        }
        "updates:cancel" => {
            core.installer.cancel();
            Ok(true.into())
        }
        "updates:install" => Ok(core.install_update().into()),
        "updates:skip" | "updates:close-window" => {
            if channel == "updates:skip"
                && let Some(latest) = &lock(&core.update).latest
            {
                lock(&core.manager).update_settings(&json!({ "skippedUpdate": latest }));
            }
            if let Some(window) = app.get_webview_window("update") {
                let _ = window.close();
            }
            Ok(true.into())
        }

        "filters:add" => change(&|m| m.add_filter(&first).map(|()| done())),
        "filters:update" => change(&|m| m.update_filter(text(&first), &second).map(|()| done())),
        "filters:set-enabled" => change(&|m| {
            m.set_enabled(&ids(&first), second.as_bool().unwrap_or(false));
            Ok(done())
        }),
        "filters:delete" => change(&|m| {
            m.delete_filters(&ids(&first));
            Ok(done())
        }),
        "filters:copy-to-folder" => change(&|m| {
            m.copy_to_folder(text(&first), text(&second))
                .map(|()| done())
        }),
        "filters:move-to-folder" => change(&|m| {
            let folder = json!({ "folder": second });
            m.update_filter(text(&first), &folder).map(|()| done())
        }),
        "filters:validate" => {
            let pattern = text(&first);
            let result = validate_pattern(pattern, true, second.as_bool().unwrap_or(false));
            let error = result.err().map(|error| Invalid::from(error).0);
            let detail = error.and_then(|_| explain_invalid_regex(pattern));
            Ok(json!({ "error": error, "detail": detail }))
        }
        "filters:test" => {
            if text(&first).len() > MAX_TEST_TEXT {
                return Err(Invalid("textTooLong"));
            }
            match lock(&core.runner).filter(text(&first)) {
                Ok(result) => Ok(json!(result)),
                Err(FilterError::Timeout { .. }) => Err(Invalid("filterTimeout")),
                Err(error) => {
                    eprintln!("[Filter] {error}");
                    Err(Invalid("unknown"))
                }
            }
        }

        "folders:add" => change(&|m| m.add_folder(&first).map(|()| done())),
        "folders:update" => change(&|m| {
            m.update_folder(text(&first), &second);
            Ok(done())
        }),
        "folders:delete" => change(&|m| {
            m.delete_folder(text(&first));
            Ok(done())
        }),

        "settings:update" => {
            let error = core.apply_settings(&first);
            let mut result = json!({
                "settings": core.settings(),
                "translations": core.translations()
            });
            if let Some(error) = error {
                result["error"] = error.into();
            }
            Ok(result)
        }
        "shortcut:suspend" => {
            core.suspend_shortcut(first.as_bool().unwrap_or(false));
            Ok(true.into())
        }

        "data:reset-defaults" => change(&|m| Ok(json!({ "count": m.reset_defaults() }))),
        "data:delete-custom" => change(&|m| {
            let (filters, folders) = m.delete_custom();
            Ok(json!({ "deletedFilters": filters, "deletedFolders": folders }))
        }),

        "library:list" => Ok(lock(&core.manager).library()),
        "library:set" => change(&|m| {
            let on = second.as_bool().unwrap_or(false);
            m.set_preset(&first, on).map(|()| done())
        }),
        "templates:create" => change(&|m| m.create_template(&first).map(|()| done())),
        "templates:delete" => change(&|m| {
            m.delete_template(text(&first));
            Ok(done())
        }),
        "templates:export" => export_template(core, app, &first),
        "templates:import" => {
            let (about, filters) =
                read_template(core, text(&first)).ok_or(Invalid("importError"))?;
            change(&|m| {
                // In the library, and enabled at once
                let (key, skipped) = m.add_template(&about["name"], &about["icon"], &filters)?;
                let template = whole_template(m.template(&key).ok_or(Invalid("notFound"))?);
                m.set_preset(&template, true)?;
                Ok(json!({ "added": filters.len() - skipped, "skipped": skipped }))
            })
        }
        _ => Err(Invalid("forbidden")),
    }
}

fn export_template(core: &Core, app: &AppHandle, meta: &Value) -> Result<Value, Invalid> {
    // One of the library, or all the user's own filters
    let (filters, icon) = {
        let manager = lock(&core.manager);
        match manager.template(text(&meta["template"])) {
            Some(template) => (template.file_filters(), template.icon.clone()),
            None => (manager.export_custom(), String::new()),
        }
    };
    if filters.is_empty() {
        return Err(Invalid("noCustomFilters"));
    }
    let field = |key: &str, max: usize, default: &str| -> String {
        let value: String = text(&meta[key]).trim().chars().take(max).collect();
        if value.is_empty() {
            default.into()
        } else {
            value
        }
    };
    let name = field("name", 100, "Template");
    let count = filters.len();
    let mut template = json!({
        "name": name,
        "description": field("description", 500, "Custom template"),
        "author": field("author", 100, "Anonymous"),
        "version": "1.0.0",
        "filters": filters
    });
    if !icon.is_empty() {
        template["icon"] = icon.into();
    }
    let safe = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let file: String = name
        .chars()
        .map(|c| if safe(c) { c } else { '_' })
        .collect();
    let mut dialog = app
        .dialog()
        .file()
        .set_file_name(format!("{file}.json"))
        .add_filter("JSON", &["json"]);
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    let chosen = dialog.blocking_save_file().and_then(|p| p.into_path().ok());
    let Some(path) = chosen else {
        return Ok(json!({ "saved": false }));
    };
    let content = serde_json::to_string_pretty(&template).map_err(|_| Invalid("unknown"))?;
    fs::write(path, content).map_err(|error| {
        eprintln!("[Template] {error}");
        Invalid("unknown")
    })?;
    Ok(json!({ "saved": true, "count": count }))
}

/// A template file, and its filters without their folder and default key.
fn read_template(core: &Core, content: &str) -> Option<(Value, Vec<Value>)> {
    if content.len() > MAX_IMPORT {
        return None;
    }
    let mut template: Value = serde_json::from_str(content.trim_start_matches('\u{FEFF}')).ok()?;
    let filters = template["filters"].as_array()?;
    let read = |f: &Value| {
        let description = match (text(&f["description"]), text(&f["descriptionKey"])) {
            ("", "") => String::new(),
            ("", key) => core.t(key),
            (description, _) => description.to_owned(),
        };
        json!({
            "description": description,
            "category": f["category"].as_str().unwrap_or("Custom"),
            "pattern": f["pattern"],
            "replacement": f["replacement"],
            "useRegex": f["useRegex"] != json!(false),
            "caseSensitive": f["caseSensitive"] == json!(true),
            "enabled": f["enabled"] != json!(false)
        })
    };
    let filters = filters.iter().map(read).collect();
    if clean_text(&template["name"], 80).is_empty() {
        template["name"] = "Template".into();
    }
    Some((template, filters))
}
