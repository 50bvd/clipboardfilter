//! Templates tab: filters by country, by job, and the user's own templates.
//! Each one has themes, which have filters; every level can be checked.

use std::cell::RefCell;
use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use web_sys::{Event, HtmlElement, HtmlInputElement};

use crate::api::{call, call_or_alert};
use crate::dom::{self, attribute, escape};
use crate::i18n::{lookup, t, t_with};
use crate::state::{self, Filter};
use crate::{dialogs, filters, templates};

const LIST: &str = "library-list";

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Entry {
    id: String,
    /// Of a default filter
    key: Option<String>,
    /// `nationalId`, `taxId`…: empty for the user's templates
    kind: String,
    name: String,
    example: String,
    on: bool,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Preset {
    /// `country/fr`, `job/health`, `user/…`
    id: String,
    icon: String,
    /// Of the user's templates; the other ones are translated
    name: String,
    filters: Vec<Entry>,
}

#[derive(Default, Deserialize)]
struct Library {
    countries: Vec<Preset>,
    jobs: Vec<Preset>,
    templates: Vec<Preset>,
}

#[derive(Default)]
struct View {
    library: Library,
    /// `countries`, `jobs` or `templates`
    section: String,
    search: String,
    /// What shows its content
    open: BTreeSet<String>,
}

thread_local! {
    static VIEW: RefCell<View> = RefCell::new(View {
        section: "countries".into(),
        ..View::default()
    });
}

fn theme_of_kind(kind: &str) -> &'static str {
    match kind {
        "nationalId" | "passport" | "drivingLicense" | "residencePermit" | "voterId" | "name" => {
            "identity"
        }
        "taxId" | "vat" => "tax",
        "socialSecurity" | "healthId" | "healthData" => "social",
        "bankAccount" | "bankCode" => "bank",
        "companyId" | "documentNumber" => "company",
        "phone" | "postalCode" | "plate" => "contact",
        "salary" => "work",
        "host" | "secretCode" => "tech",
        _ => "other",
    }
}

/// Theme of a filter shipped with the app.
fn theme_of_key(key: &str) -> &'static str {
    let name = key.strip_prefix("filters.").unwrap_or(key);
    match name {
        "finance.nirFrance" | "finance.ssnUsa" | "finance.ninoUk" => "social",
        "finance.siretFrance" | "finance.sirenFrance" | "finance.einUsa" => "company",
        "finance.tvaFrance" | "finance.vatUk" | "finance.itinUsa" | "finance.utrUk" => "tax",
        "personal.passport" | "personal.drivingLicense" | "personal.birthdate" => "identity",
        "personal.ipv4" | "personal.ipv6" | "personal.mac" => "tech",
        _ => match name.split('.').next().unwrap_or_default() {
            "finance" => "bank",
            "personal" => "contact",
            "health" => "social",
            "hr" => "work",
            _ => "tech",
        },
    }
}

const THEMES: [&str; 9] = [
    "identity", "tax", "social", "bank", "company", "contact", "work", "tech", "other",
];

impl Entry {
    fn theme(&self) -> &'static str {
        match &self.key {
            Some(key) => theme_of_key(key),
            None => theme_of_kind(&self.kind),
        }
    }

    /// `Passport`, `Tax number (CPF)`…
    fn title(&self) -> String {
        if let Some(key) = &self.key {
            return lookup(key).unwrap_or_else(|| key.clone());
        }
        match lookup(&format!("presets.kinds.{}", self.kind)) {
            Some(kind) if self.name.is_empty() => kind,
            Some(kind) => format!("{kind} ({})", self.name),
            None => self.name.clone(),
        }
    }

    fn is_found(&self, search: &str) -> bool {
        self.title().to_lowercase().contains(search)
    }
}

impl Preset {
    fn title(&self) -> String {
        let (section, name) = self.id.split_once('/').unwrap_or_default();
        let section = match section {
            "country" => "countries",
            "job" => "jobs",
            _ => return self.name.clone(),
        };
        lookup(&format!("presets.{section}.{name}")).unwrap_or_else(|| name.to_owned())
    }

    fn is_own(&self) -> bool {
        self.id.starts_with("user/")
    }
}

impl View {
    fn presets(&self) -> &[Preset] {
        match self.section.as_str() {
            "jobs" => &self.library.jobs,
            "templates" => &self.library.templates,
            _ => &self.library.countries,
        }
    }

    fn preset(&self, id: &str) -> Option<&Preset> {
        self.presets().iter().find(|p| p.id == id)
    }
}

// ---------- List ----------

/// A box that shows whether all, some or none of the filters are enabled.
fn check_box(preset: &str, theme: &str, filters: &[&Entry]) -> String {
    let on = filters.iter().filter(|f| f.on).count();
    let state = match on {
        0 => "",
        _ if on == filters.len() => "checked",
        _ => "data-some",
    };
    format!(
        r#"<input type="checkbox" class="category-checkbox" data-action="group" data-preset="{}" data-theme="{theme}" {state} aria-label="{}">"#,
        escape(preset),
        escape(&t("config.toggleAll"))
    )
}

fn entry_row(preset: &str, entry: &Entry) -> String {
    let example = t_with("library.example", &[("text", &entry.example)]);
    format!(
        r#"
        <label class="library-filter">
          <input type="checkbox" data-action="filter" data-preset="{preset}" data-filter="{id}" {checked}>
          <span class="library-filter-name">{title}</span>
          <span class="library-example" title="{example}">{text}</span>
        </label>"#,
        preset = escape(preset),
        id = escape(&entry.id),
        checked = if entry.on { "checked" } else { "" },
        title = escape(&entry.title()),
        example = escape(&example),
        text = escape(&entry.example),
    )
}

/// The themes of a preset, or directly its filters when there is one theme.
fn content(view: &View, preset: &Preset, shown: &[&Entry], searching: bool) -> String {
    let themes: Vec<&str> = THEMES
        .into_iter()
        .filter(|theme| shown.iter().any(|f| f.theme() == *theme))
        .collect();
    let rows = |filters: &[&Entry]| -> String {
        filters.iter().map(|f| entry_row(&preset.id, f)).collect()
    };
    if themes.len() < 2 {
        return rows(shown);
    }
    let block = |theme: &str| {
        let filters: Vec<&Entry> = shown
            .iter()
            .filter(|f| f.theme() == theme)
            .copied()
            .collect();
        let on = filters.iter().filter(|f| f.on).count();
        let key = format!("{}#{theme}", preset.id);
        let open = searching || view.open.contains(&key);
        format!(
            r#"
      <div class="filter-subcategory {collapsed}">
        <div class="subcategory-header" data-action="open" data-key="{key}">
          <div class="category-title">
            <span class="category-arrow">▼</span>
            <span>{title}</span>
            <span class="category-count">({on}/{total})</span>
          </div>
          <div class="folder-actions">{check_box}</div>
        </div>
        <div class="subcategory-filters">{rows}</div>
      </div>"#,
            collapsed = if open { "" } else { "collapsed" },
            key = escape(&key),
            title = escape(&lookup(&format!("presets.themes.{theme}")).unwrap_or_default()),
            total = filters.len(),
            check_box = check_box(&preset.id, theme, &filters),
            rows = if open { rows(&filters) } else { String::new() },
        )
    };
    themes.into_iter().map(block).collect()
}

fn preset_block(view: &View, preset: &Preset, title: &str) -> Option<String> {
    let search = view.search.as_str();
    let all: Vec<&Entry> = preset.filters.iter().collect();
    let whole = search.is_empty() || title.to_lowercase().contains(search);
    let shown: Vec<&Entry> = if whole {
        all.clone()
    } else {
        all.iter().filter(|f| f.is_found(search)).copied().collect()
    };
    if shown.is_empty() {
        return None;
    }
    let open = !whole || view.open.contains(&preset.id);
    let on = all.iter().filter(|f| f.on).count();
    let actions = if preset.is_own() {
        let button = |action: &str, title: &str, icon: &str| {
            format!(
                r#"<button class="btn-icon-only" data-action="{action}" data-preset="{}" title="{}">{icon}</button>"#,
                escape(&preset.id),
                escape(title)
            )
        };
        button("export", &t("library.export"), "💾") + &button("delete", &t("library.delete"), "🗑")
    } else {
        String::new()
    };
    Some(format!(
        r#"
    <div class="filter-category {collapsed}">
      <div class="category-header" data-action="open" data-key="{id}">
        <div class="category-title">
          <span class="category-arrow">▼</span>
          <span>{icon} {title}</span>
          <span class="category-count">({on}/{total})</span>
        </div>
        <div class="folder-actions">{check_box}{actions}</div>
      </div>
      <div class="category-filters">{content}</div>
    </div>"#,
        collapsed = if open { "" } else { "collapsed" },
        id = escape(&preset.id),
        icon = escape(&preset.icon),
        title = escape(title),
        total = all.len(),
        check_box = check_box(&preset.id, "", &all),
        content = if open {
            content(view, preset, &shown, !whole)
        } else {
            String::new()
        },
    ))
}

/// The country of the system, shown first: `fr-CH` → `country/ch`
fn own_country() -> String {
    let language = dom::window().navigator().language().unwrap_or_default();
    let region = language.rsplit('-').next().unwrap_or_default();
    format!("country/{}", region.to_lowercase())
}

fn render() {
    let content = VIEW.with_borrow(|view| {
        let own_country = own_country();
        let mut presets: Vec<(&Preset, String)> =
            view.presets().iter().map(|p| (p, p.title())).collect();
        presets.sort_by(|(a, a_title), (b, b_title)| {
            let first = |p: &Preset| p.id != own_country;
            let by_place = first(a).cmp(&first(b));
            by_place.then_with(|| dom::compare(a_title, b_title))
        });
        let blocks = presets
            .iter()
            .filter_map(|(p, title)| preset_block(view, p, title));
        let blocks: String = blocks.collect();
        for button in dom::all(".library-section") {
            let active = attribute(&button, "data-section") == view.section;
            dom::toggle_class(&button, "active", active);
        }
        let empty = view.section == "templates" && view.library.templates.is_empty();
        match blocks.is_empty() {
            false => blocks,
            true => {
                let text = if empty {
                    t("library.empty")
                } else {
                    t("config.noResults")
                };
                format!(r#"<p class="no-results">{}</p>"#, escape(&text))
            }
        }
    });
    dom::html(LIST).set_inner_html(&content);
    for partly in dom::all("#library-list [data-some]") {
        if let Ok(partly) = partly.dyn_into::<HtmlInputElement>() {
            partly.set_indeterminate(true);
        }
    }
}

/// Reads again what is enabled.
pub async fn refresh() {
    match call("library:list", json!([])).await {
        Ok(library) => VIEW.with_borrow_mut(|view| view.library = library),
        Err(code) => return web_sys::console::error_1(&code.into()),
    }
    render();
}

pub async fn show_own_templates() {
    VIEW.with_borrow_mut(|view| view.section = "templates".into());
    refresh().await;
}

// ---------- Actions ----------

/// What a click on a box asks for.
fn request(target: &HtmlInputElement) -> Option<(Value, bool)> {
    let preset = attribute(target, "data-preset");
    VIEW.with_borrow(|view| {
        let preset = view.preset(&preset)?;
        let filter = attribute(target, "data-filter");
        let theme = attribute(target, "data-theme");
        let chosen: Vec<&Entry> = match attribute(target, "data-action").as_str() {
            "filter" => preset.filters.iter().filter(|f| f.id == filter).collect(),
            "group" => {
                let inside = |f: &&Entry| theme.is_empty() || f.theme() == theme;
                preset.filters.iter().filter(inside).collect()
            }
            _ => return None,
        };
        // A group which is partly enabled is completed
        let on = !chosen.iter().all(|f| f.on);
        let filters: Vec<Value> = chosen
            .iter()
            .map(|f| json!({ "id": f.id, "name": f.title() }))
            .collect();
        let request = json!({ "preset": preset.id, "name": preset.title(), "filters": filters });
        Some((request, on))
    })
}

async fn on_change(target: HtmlInputElement) {
    let Some((request, on)) = request(&target) else {
        return;
    };
    if let Some(data) = call_or_alert("library:set", json!([request, on])).await {
        filters::apply(data);
    }
    refresh().await;
}

fn on_click(event: Event) {
    let clicked = event
        .target()
        .and_then(|e| e.dyn_into::<web_sys::Element>().ok());
    let Some(clicked) = clicked else { return };
    let inside = |selector: &str| clicked.closest(selector).ok().flatten();
    let target = inside("[data-action]").and_then(|e| e.dyn_into::<HtmlElement>().ok());
    let Some(target) = target else { return };
    let preset = attribute(&target, "data-preset");
    match attribute(&target, "data-action").as_str() {
        "open" if inside(".folder-actions").is_none() => {
            let key = attribute(&target, "data-key");
            VIEW.with_borrow_mut(|view| {
                if !view.open.remove(&key) {
                    view.open.insert(key);
                }
            });
            render();
        }
        "export" => {
            let name = VIEW.with_borrow(|view| view.preset(&preset).map(Preset::title));
            let about = json!({ "template": preset, "name": name });
            wasm_bindgen_futures::spawn_local(templates::export_to_file(about));
        }
        "delete" => wasm_bindgen_futures::spawn_local(delete(preset)),
        _ => {}
    }
}

async fn delete(id: String) {
    let name = VIEW.with_borrow(|view| view.preset(&id).map(Preset::title));
    let question = t_with(
        "library.deleteConfirm",
        &[("name", &name.unwrap_or_default())],
    );
    if !dialogs::confirm_danger(&question).await {
        return;
    }
    if let Some(data) = call_or_alert("templates:delete", json!([id])).await {
        filters::apply(data);
    }
    refresh().await;
}

async fn create() {
    let all: Vec<Filter> = state::read(|s| s.filters.clone());
    let choices = all.iter().map(|f| {
        let category = state::category_name(f.category());
        let folder = f.folder.as_ref().and_then(|id| {
            state::read(|s| {
                s.folders
                    .iter()
                    .find(|x| x.id == *id)
                    .map(|x| x.name.clone())
            })
        });
        (f.id.clone(), f.name(), folder.unwrap_or(category))
    });
    let chosen = dialogs::choose_filters(&t("library.chooseFilters"), choices.collect()).await;
    let Some(chosen) = chosen else { return };
    let title = t("library.create");
    let Some((name, icon)) = dialogs::folder(&title, "", state::DEFAULT_ICON).await else {
        return;
    };
    let filters = all.iter().filter(|f| chosen.contains(&f.id));
    let filters: Vec<Value> = filters
        .map(|f| json!({ "id": f.id, "name": f.name() }))
        .collect();
    let template = json!([{ "name": name, "icon": icon, "filters": filters }]);
    if let Some(data) = call_or_alert("templates:create", template).await {
        filters::apply(data);
        show_own_templates().await;
    }
}

pub fn listen() {
    let list = dom::html(LIST);
    dom::on(&list, "click", on_click);
    dom::on(&list, "change", |event: Event| {
        if let Some(target) = event.target().and_then(|e| e.dyn_into().ok()) {
            wasm_bindgen_futures::spawn_local(on_change(target));
        }
    });
    for button in dom::all(".library-section") {
        let section = attribute(&button, "data-section");
        dom::on(&button, "click", move |_: Event| {
            VIEW.with_borrow_mut(|view| view.section.clone_from(&section));
            render();
        });
    }
    let typing = dom::Debounce::new(120);
    dom::on(&dom::html("library-search"), "input", move |_: Event| {
        typing.run(|| {
            let text = dom::value("library-search").trim().to_lowercase();
            VIEW.with_borrow_mut(|view| view.search = text);
            render();
        });
    });
    dom::on_async("create-template-btn", "click", create);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every country, job and kind has a name in every language, and every
    /// filter a theme.
    #[test]
    fn the_library_is_translated() {
        let read = |file: &str| -> Value {
            let path = format!("{}/../../{file}", env!("CARGO_MANIFEST_DIR"));
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
        };
        let (countries, jobs) = (read("presets/countries.json"), read("presets/jobs.json"));
        for language in ["en", "fr", "de", "es", "it"] {
            let texts = read(&format!("locales/{language}.json"));
            let mut kinds = 0;
            for (section, list) in [("countries", &countries), ("jobs", &jobs)] {
                for preset in list[section].as_array().unwrap() {
                    let id = preset["id"].as_str().unwrap();
                    assert!(texts["presets"][section][id].is_string(), "{language} {id}");
                    for filter in preset["filters"].as_array().unwrap() {
                        let Some(kind) = filter["kind"].as_str() else {
                            continue;
                        };
                        assert!(texts["presets"]["kinds"][kind].is_string(), "{kind}");
                        assert_ne!(theme_of_kind(kind), "other", "{kind}");
                        kinds += 1;
                    }
                }
            }
            assert!(kinds > 300);
            for theme in THEMES {
                assert!(texts["presets"]["themes"][theme].is_string(), "{theme}");
            }
        }
    }
}
