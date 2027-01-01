//! Filters tab: the list of filters, by folder and category.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use web_sys::{Event, HtmlElement, HtmlInputElement};

use crate::api::call_or_alert;
use crate::dom::{self, attribute, escape};
use crate::i18n::{t, t_with};
use crate::state::{self, Data, Filter, Group, State, category_icon, category_name};
use crate::{dialogs, form};

const COLLAPSED_KEY: &str = "collapsed";

/// Shows the new filters and folders.
pub fn apply(data: Data) {
    state::change(|s| {
        s.filters = data.filters;
        s.folders = data.folders;
    });
    render();
    form::update_categories();
}

/// Calls a command that changes the filters, then shows them.
async fn change(channel: &str, args: Value) {
    if let Some(data) = call_or_alert(channel, args).await {
        apply(data);
    }
}

fn is_found(filter: &Filter, search: &str) -> bool {
    let contains = |text: &str| text.to_lowercase().contains(search);
    search.is_empty()
        || contains(&filter.name())
        || contains(&filter.pattern)
        || contains(&category_name(&filter.category))
}

fn button(action: &str, id: &str, title: &str, icon: &str, danger: bool) -> String {
    let class = if danger { " danger" } else { "" };
    format!(
        r#"<button class="btn-icon-only{class}" data-action="{action}" data-id="{}" title="{}">{icon}</button>"#,
        escape(id),
        escape(title)
    )
}

fn card(filter: &Filter) -> String {
    let id = filter.id.as_str();
    let folder_button = if filter.folder.is_some() {
        button(
            "remove-from-folder",
            id,
            &t("folders.removeFrom"),
            "↩",
            false,
        )
    } else {
        button("copy-to-folder", id, &t("folders.copyTo"), "📋", false)
    };
    let edit_button = button("edit-filter", id, &t("config.editFilter"), "✎", false);
    let delete_button = button("delete-filter", id, &t("config.deleteFilter"), "🗑", true);
    format!(
        r#"
    <div class="filter-card {disabled}">
      <input type="checkbox" class="filter-checkbox" data-action="toggle-filter" data-id="{id}" {checked} aria-label="{name}">
      <div class="filter-info">
        <div class="filter-description">{name}</div>
        <div class="filter-pattern" title="{pattern}">{pattern}</div>
      </div>
      <div class="filter-actions">
        {folder_button}
        {edit_button}
        {delete_button}
      </div>
    </div>"#,
        disabled = if filter.enabled { "" } else { "disabled" },
        checked = if filter.enabled { "checked" } else { "" },
        id = escape(id),
        name = escape(&filter.name()),
        pattern = escape(&filter.pattern),
    )
}

/// One block of the list; `None` when the search finds nothing in it.
fn block(state: &State, group: &Group, icon: &str, title: &str) -> Option<String> {
    let all: Vec<&Filter> = state.filters.iter().filter(|f| f.is_in(group)).collect();
    let found: Vec<String> = all
        .iter()
        .filter(|f| is_found(f, &state.search))
        .map(|f| card(f))
        .collect();
    let searching = !state.search.is_empty();
    if searching && found.is_empty() {
        return None;
    }
    let edit = t("config.editFilter");
    let delete = t("config.deleteFilter");
    let (kind, id, actions) = match group {
        Group::Folder(id) => {
            let edit = button("edit-folder", id, &edit, "✎", false);
            let delete = button("delete-folder", id, &delete, "🗑", true);
            ("folder", id, edit + &delete)
        }
        Group::Category(name) if all.iter().any(|f| f.is_default()) => {
            ("category", name, String::new())
        }
        Group::Category(name) => {
            let delete = button("delete-category", name, &delete, "🗑", true);
            ("category", name, delete)
        }
    };
    let key = format!("{kind}-{id}");
    let enabled = all.iter().filter(|f| f.enabled).count();
    let collapsed = !searching && state.collapsed.contains(&key);
    let checked = !all.is_empty() && enabled == all.len();
    Some(format!(
        r#"
    <div class="filter-category {collapsed}">
      <div class="category-header" data-action="toggle-collapse" data-key="{key}">
        <div class="category-title">
          <span class="category-arrow">▼</span>
          <span>{icon} {title}</span>
          <span class="category-count">({enabled}/{total})</span>
        </div>
        <div class="folder-actions">
          <input type="checkbox" class="category-checkbox" data-action="toggle-group" data-type="{kind}" data-id="{id}" {checked} title="{toggle}">
          {actions}
        </div>
      </div>
      <div class="category-filters">
        {cards}
      </div>
    </div>"#,
        collapsed = if collapsed { "collapsed" } else { "" },
        checked = if checked { "checked" } else { "" },
        key = escape(&key),
        id = escape(id),
        icon = escape(icon),
        title = escape(title),
        total = all.len(),
        toggle = escape(&t("config.toggleAll")),
        cards = found.concat(),
    ))
}

fn blocks(state: &State) -> Vec<String> {
    let folders = state.folders.iter().filter_map(|folder| {
        let group = Group::Folder(folder.id.clone());
        block(state, &group, folder.icon(), &folder.name)
    });
    let without_folder = state.filters.iter().filter(|f| f.folder.is_none());
    let names: BTreeSet<&str> = without_folder.map(Filter::category).collect();
    let mut categories: Vec<(&str, String)> =
        names.into_iter().map(|c| (c, category_name(c))).collect();
    // In the order of the language
    let none = js_sys::Array::new();
    let options = js_sys::Object::new();
    categories.sort_by(|(_, a), (_, b)| {
        let a = js_sys::JsString::from(a.as_str());
        a.locale_compare(b, &none, &options).cmp(&0)
    });
    let categories = categories.iter().filter_map(|(category, title)| {
        let group = Group::Category((*category).to_owned());
        block(state, &group, category_icon(category), title)
    });
    folders.chain(categories).collect()
}

pub fn render() {
    let (total, enabled, mut content) = state::read(|s| {
        let enabled = s.filters.iter().filter(|f| f.enabled).count();
        (s.filters.len(), enabled, blocks(s).concat())
    });
    let (enabled, count) = (enabled.to_string(), total.to_string());
    let summary = t_with(
        "config.summary",
        &[("enabled", &enabled), ("total", &count)],
    );
    dom::set_text("filters-summary", &summary);
    dom::show("filters-list", total > 0);
    dom::show("no-filters", total == 0);
    if total == 0 {
        return;
    }
    if content.is_empty() {
        content = format!(
            r#"<p class="no-results">{}</p>"#,
            escape(&t("config.noResults"))
        );
    }
    dom::html("filters-list").set_inner_html(&content);
}

// ---------- Folded blocks, kept from one launch to another ----------

pub fn load_collapsed() {
    let storage = dom::window().local_storage().ok().flatten();
    let stored = storage.and_then(|s| s.get_item(COLLAPSED_KEY).ok().flatten());
    if let Some(keys) = stored.and_then(|text| serde_json::from_str(&text).ok()) {
        state::change(|s| s.collapsed = keys);
    }
}

fn toggle_collapsed(key: String) {
    let keys = state::change(|s| {
        if !s.collapsed.remove(&key) {
            s.collapsed.insert(key);
        }
        json!(s.collapsed).to_string()
    });
    if let Ok(Some(storage)) = dom::window().local_storage() {
        let _ = storage.set_item(COLLAPSED_KEY, &keys);
    }
    render();
}

// ---------- Actions ----------

/// The list is rebuilt at each change: its events are handled from the top.
pub fn listen() {
    let list = dom::html("filters-list");
    dom::on(&list, "click", on_click);
    dom::on(&list, "change", |event: Event| {
        let target = event.target().and_then(|e| e.dyn_into().ok());
        if let Some(target) = target {
            wasm_bindgen_futures::spawn_local(on_change(target));
        }
    });
    dom::on_async("add-folder-btn", "click", add_folder);
    let search = dom::Debounce::new(120);
    dom::on(&dom::html("filter-search"), "input", move |_: Event| {
        search.run(|| {
            let text = dom::value("filter-search").trim().to_lowercase();
            state::change(|s| s.search = text);
            render();
        });
    });
}

fn on_click(event: Event) {
    let Some(clicked) = event
        .target()
        .and_then(|e| e.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };
    let inside = |selector: &str| clicked.closest(selector).ok().flatten();
    let Some(target) = inside("[data-action]").and_then(|e| e.dyn_into::<HtmlElement>().ok())
    else {
        return;
    };
    let action = attribute(&target, "data-action");
    if action == "toggle-collapse" {
        if inside(".folder-actions").is_none() {
            toggle_collapsed(attribute(&target, "data-key"));
        }
        return;
    }
    // Checkboxes: see on_change
    if target.tag_name() == "INPUT" {
        return;
    }
    event.stop_propagation();
    let id = attribute(&target, "data-id");
    wasm_bindgen_futures::spawn_local(async move {
        match action.as_str() {
            "edit-filter" => form::edit(&id),
            "delete-filter" => {
                if dialogs::confirm_danger(&t("config.deleteConfirm")).await {
                    change("filters:delete", json!([[id]])).await;
                }
            }
            "copy-to-folder" => copy_to_folder(&id).await,
            "remove-from-folder" => change("filters:move-to-folder", json!([id, null])).await,
            "edit-folder" => edit_folder(&id).await,
            "delete-folder" => delete_folder(&id).await,
            "delete-category" => delete_category(id).await,
            _ => {}
        }
    });
}

async fn on_change(target: HtmlInputElement) {
    let id = attribute(&target, "data-id");
    let (ids, enabled) = match attribute(&target, "data-action").as_str() {
        "toggle-filter" => (vec![id], target.checked()),
        "toggle-group" => {
            let group = if attribute(&target, "data-type") == "folder" {
                Group::Folder(id)
            } else {
                Group::Category(id)
            };
            state::read(|s| {
                let filters = || s.filters.iter().filter(|f| f.is_in(&group));
                let ids: Vec<String> = filters().map(|f| f.id.clone()).collect();
                (ids, !filters().all(|f| f.enabled))
            })
        }
        _ => return,
    };
    if !ids.is_empty() {
        change("filters:set-enabled", json!([ids, enabled])).await;
    }
}

async fn copy_to_folder(id: &str) {
    if state::read(|s| s.folders.is_empty()) {
        if dialogs::confirm(&t("folders.noFolderPrompt")).await {
            add_folder().await;
        }
    } else if let Some(folder) = dialogs::choose_folder().await {
        change("filters:copy-to-folder", json!([id, folder])).await;
    }
}

async fn add_folder() {
    let title = t("folders.createFolder");
    if let Some((name, icon)) = dialogs::folder(&title, "", state::DEFAULT_ICON).await {
        change("folders:add", json!([{ "name": name, "icon": icon }])).await;
    }
}

async fn edit_folder(id: &str) {
    let folder = state::read(|s| s.folders.iter().find(|f| f.id == id).cloned());
    let Some(folder) = folder else { return };
    let title = t("config.editFilter");
    if let Some((name, icon)) = dialogs::folder(&title, &folder.name, folder.icon()).await {
        let changes = json!([id, { "name": name, "icon": icon }]);
        change("folders:update", changes).await;
    }
}

async fn delete_folder(id: &str) {
    let group = Group::Folder(id.to_owned());
    let count = state::read(|s| s.filters.iter().filter(|f| f.is_in(&group)).count());
    let message = if count > 0 {
        t_with(
            "folders.deleteWithFilters",
            &[("count", &count.to_string())],
        )
    } else {
        t("folders.deleteFolder")
    };
    if dialogs::confirm_danger(&message).await {
        change("folders:delete", json!([id])).await;
    }
}

async fn delete_category(category: String) {
    let name = category_name(&category);
    let group = Group::Category(category);
    let filters: Vec<Filter> = state::read(|s| {
        s.filters
            .iter()
            .filter(|f| f.is_in(&group))
            .cloned()
            .collect()
    });
    if filters.iter().any(Filter::is_default) {
        dialogs::alert(&t("errors.cannotDeleteDefault")).await;
        return;
    }
    let count = filters.len().to_string();
    let values = [("name", name.as_str()), ("count", count.as_str())];
    let message = t_with("folders.deleteCategoryConfirm", &values);
    if dialogs::confirm_danger(&message).await {
        let ids: Vec<&str> = filters.iter().map(|f| f.id.as_str()).collect();
        change("filters:delete", json!([ids])).await;
    }
}
