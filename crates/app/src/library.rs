//! The library of the Templates tab: filters by country, by job, and the
//! user's own templates. What is enabled there goes in a folder, except the
//! default filters, which are only switched on.

use std::collections::HashSet;
use std::sync::LazyLock;

use filter_core::{OwnFilter, Preset, PresetFilter, countries, jobs, validate_pattern};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::manager::{
    Filter, Folder, Invalid, MAX_FILTERS, MAX_FOLDERS, Manager, clean_text, new_id, shipped_filters,
};

const MAX_TEMPLATES: usize = 200;

static COUNTRIES: LazyLock<Vec<Preset>> = LazyLock::new(countries);
static JOBS: LazyLock<Vec<Preset>> = LazyLock::new(jobs);

/// A template made or imported by the user.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Template {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    pub filters: Vec<TemplateFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateFilter {
    pub description: String,
    pub category: String,
    pub pattern: String,
    pub replacement: String,
    pub use_regex: bool,
    #[serde(default)]
    pub case_sensitive: bool,
}

/// What an entry of the library does.
enum Content {
    /// Switches on the default filter with this key
    Default(String),
    /// Adds this filter
    Own(Box<Filter>),
}

struct Entry {
    id: String,
    content: Content,
}

fn presets() -> impl Iterator<Item = (String, &'static Preset)> {
    let countries = COUNTRIES.iter().map(|p| (format!("country/{}", p.id), p));
    let jobs = JOBS.iter().map(|p| (format!("job/{}", p.id), p));
    countries.chain(jobs)
}

fn own_filter(preset: &str, id: &str) -> Filter {
    Filter {
        id: new_id(),
        description_key: None,
        description: None,
        pattern: String::new(),
        replacement: String::new(),
        use_regex: true,
        enabled: true,
        case_sensitive: false,
        category: "Custom".into(),
        folder: None,
        preset: Some(format!("{preset}/{id}")),
    }
}

fn preset_entry(preset: &str, filter: &PresetFilter) -> Entry {
    let content = match filter {
        PresetFilter::Default { default, .. } => Content::Default(default.clone()),
        PresetFilter::Own(OwnFilter {
            id,
            pattern,
            replacement,
            case_sensitive,
            ..
        }) => Content::Own(Box::new(Filter {
            pattern: pattern.clone(),
            replacement: replacement.clone(),
            case_sensitive: *case_sensitive,
            ..own_filter(preset, id)
        })),
    };
    Entry {
        id: filter.id().to_owned(),
        content,
    }
}

impl Template {
    fn key(&self) -> String {
        format!("user/{}", self.id)
    }

    fn entries(&self) -> Vec<Entry> {
        let key = self.key();
        let entry = |(i, f): (usize, &TemplateFilter)| Entry {
            id: i.to_string(),
            content: Content::Own(Box::new(Filter {
                description: Some(f.description.clone()),
                category: f.category.clone(),
                pattern: f.pattern.clone(),
                replacement: f.replacement.clone(),
                use_regex: f.use_regex,
                case_sensitive: f.case_sensitive,
                ..own_filter(&key, &i.to_string())
            })),
        };
        self.filters.iter().enumerate().map(entry).collect()
    }

    /// The content of a template file.
    pub fn file_filters(&self) -> Vec<Value> {
        let read = |f: &TemplateFilter| {
            let mut value = json!(f);
            value["enabled"] = true.into();
            value
        };
        self.filters.iter().map(read).collect()
    }
}

impl Manager {
    fn default_filter(&mut self, key: &str) -> Option<&mut Filter> {
        let mut filters = self.filters.iter_mut();
        filters.find(|f| f.folder.is_none() && f.description_key.as_deref() == Some(key))
    }

    /// The whole library, with what is enabled.
    pub fn library(&self) -> Value {
        let enabled: HashSet<&str> = self
            .filters
            .iter()
            .filter(|f| f.enabled)
            .filter_map(|f| match &f.preset {
                Some(preset) => Some(preset.as_str()),
                None if f.folder.is_none() => f.description_key.as_deref(),
                None => None,
            })
            .collect();
        let show = |section: &str, presets: &[Preset]| -> Vec<Value> {
            let show_preset = |preset: &Preset| {
                let key = format!("{section}/{}", preset.id);
                let filters = preset.filters.iter().map(|filter| match filter {
                    PresetFilter::Default { default, example } => json!({
                        "id": default, "key": default, "example": example,
                        "on": enabled.contains(default.as_str())
                    }),
                    PresetFilter::Own(f) => json!({
                        "id": f.id, "kind": f.kind, "name": f.name, "example": f.example,
                        "on": enabled.contains(format!("{key}/{}", f.id).as_str())
                    }),
                });
                let filters: Vec<Value> = filters.collect();
                json!({ "id": key, "icon": preset.icon, "filters": filters })
            };
            presets.iter().map(show_preset).collect()
        };
        let templates = self.templates.iter().map(|template| {
            let key = template.key();
            let filters = template.filters.iter().enumerate().map(|(i, f)| {
                json!({
                    "id": i.to_string(), "name": f.description, "example": f.pattern,
                    "on": enabled.contains(format!("{key}/{i}").as_str())
                })
            });
            let filters: Vec<Value> = filters.collect();
            json!({ "id": key, "icon": template.icon, "name": template.name, "filters": filters })
        });
        json!({
            "countries": show("country", &COUNTRIES),
            "jobs": show("job", &JOBS),
            "templates": templates.collect::<Vec<_>>()
        })
    }

    /// Enables or disables filters of the library. `input` gives the preset,
    /// the name of its folder, and the filters with their name.
    pub fn set_preset(&mut self, input: &Value, on: bool) -> Result<(), Invalid> {
        let key = input["preset"].as_str().unwrap_or_default();
        let (icon, entries) = match presets().find(|(id, _)| id == key) {
            Some((_, preset)) => {
                let entries = preset.filters.iter().map(|f| preset_entry(key, f));
                (preset.icon.clone(), entries.collect::<Vec<_>>())
            }
            None => {
                let template = self.templates.iter().find(|t| t.key() == key);
                let template = template.ok_or(Invalid("notFound"))?;
                (template.icon.clone(), template.entries())
            }
        };
        let chosen = input["filters"].as_array().ok_or(Invalid("invalidInput"))?;
        let name_of = |id: &str| {
            let chosen = chosen.iter().find(|f| f["id"] == id)?;
            Some(clean_text(&chosen["name"], 200))
        };
        let chosen_entries: Vec<(Entry, String)> = entries
            .into_iter()
            .filter_map(|e| name_of(&e.id).map(|name| (e, name)))
            .collect();
        if on {
            let name = clean_text(&input["name"], 80);
            self.enable_entries(key, &name, &icon, chosen_entries)?;
        } else {
            self.disable_entries(key, &chosen_entries);
        }
        self.save();
        Ok(())
    }

    fn enable_entries(
        &mut self,
        key: &str,
        name: &str,
        icon: &str,
        entries: Vec<(Entry, String)>,
    ) -> Result<(), Invalid> {
        if self.filters.len() + entries.len() > MAX_FILTERS {
            return Err(Invalid("tooManyFilters"));
        }
        for (entry, name_of_filter) in entries {
            match entry.content {
                Content::Default(description_key) => {
                    if let Some(filter) = self.default_filter(&description_key) {
                        filter.enabled = true;
                        continue;
                    }
                    // Deleted by the user
                    let mut shipped = shipped_filters().into_iter();
                    let same = |f: &Filter| f.description_key.as_ref() == Some(&description_key);
                    if let Some(filter) = shipped.find(same) {
                        self.filters.push(Filter {
                            enabled: true,
                            ..filter
                        });
                    }
                }
                Content::Own(filter) => {
                    let existing = self.filters.iter_mut().find(|f| f.preset == filter.preset);
                    if let Some(existing) = existing {
                        existing.enabled = true;
                        continue;
                    }
                    let folder = self.preset_folder(key, name, icon)?;
                    self.filters.push(Filter {
                        description: Some(name_of_filter),
                        folder: Some(folder),
                        ..*filter
                    });
                }
            }
        }
        Ok(())
    }

    /// The folder of a preset, created when it is missing.
    fn preset_folder(&mut self, key: &str, name: &str, icon: &str) -> Result<String, Invalid> {
        let folder = self
            .folders
            .iter()
            .find(|f| f.preset.as_deref() == Some(key));
        if let Some(folder) = folder {
            return Ok(folder.id.clone());
        }
        if name.is_empty() {
            return Err(Invalid("nameRequired"));
        }
        if self.folders.len() >= MAX_FOLDERS {
            return Err(Invalid("tooManyFolders"));
        }
        let id = new_id();
        self.folders.push(Folder {
            id: id.clone(),
            name: name.to_owned(),
            icon: if icon.is_empty() { "📁" } else { icon }.to_owned(),
            expanded: true,
            preset: Some(key.to_owned()),
        });
        Ok(id)
    }

    fn disable_entries(&mut self, key: &str, entries: &[(Entry, String)]) {
        // A single filter: exactly what was asked. A whole group: what the
        // app enables by default, or another preset uses, stays enabled.
        let single = entries.len() == 1;
        let enabled_at_first: HashSet<String> = shipped_filters()
            .into_iter()
            .filter(|f| f.enabled)
            .filter_map(|f| f.description_key)
            .collect();
        let used_elsewhere: HashSet<String> = presets()
            .filter(|(other, _)| other != key)
            .filter(|(other, _)| {
                let same = |f: &Folder| f.preset.as_ref() == Some(other);
                self.folders.iter().any(same)
            })
            .flat_map(|(_, preset)| preset.filters.iter().map(|f| f.id().to_owned()))
            .collect();
        for (entry, _) in entries {
            match &entry.content {
                Content::Default(key) => {
                    let kept = enabled_at_first.contains(key) || used_elsewhere.contains(key);
                    if (single || !kept)
                        && let Some(filter) = self.default_filter(key)
                    {
                        filter.enabled = false;
                    }
                }
                Content::Own(filter) => self.filters.retain(|f| f.preset != filter.preset),
            }
        }
        self.remove_empty_folder(key);
    }

    fn remove_empty_folder(&mut self, key: &str) {
        let filters = &self.filters;
        self.folders.retain(|folder| {
            let used = || {
                filters
                    .iter()
                    .any(|f| f.folder.as_ref() == Some(&folder.id))
            };
            folder.preset.as_deref() != Some(key) || used()
        });
    }

    // ---------- The user's templates ----------

    pub fn template(&self, key: &str) -> Option<&Template> {
        self.templates.iter().find(|t| t.key() == key)
    }

    /// Adds a template to the library; returns its key and the number of
    /// filters that are not valid.
    pub fn add_template(
        &mut self,
        name: &Value,
        icon: &Value,
        filters: &[Value],
    ) -> Result<(String, usize), Invalid> {
        let name = clean_text(name, 80);
        if name.is_empty() {
            return Err(Invalid("nameRequired"));
        }
        if self.templates.len() >= MAX_TEMPLATES {
            return Err(Invalid("tooManyTemplates"));
        }
        let read = |value: &Value| {
            let f = self.validated(value, None).ok()?;
            validate_pattern(&f.pattern, f.use_regex, f.case_sensitive).ok()?;
            Some(TemplateFilter {
                description: f.description?,
                category: f.category,
                pattern: f.pattern,
                replacement: f.replacement,
                use_regex: f.use_regex,
                case_sensitive: f.case_sensitive,
            })
        };
        let valid: Vec<TemplateFilter> =
            filters.iter().take(MAX_FILTERS).filter_map(read).collect();
        if valid.is_empty() {
            return Err(Invalid("importError"));
        }
        let skipped = filters.len() - valid.len();
        let template = Template {
            id: new_id(),
            name,
            icon: clean_text(icon, 8),
            filters: valid,
        };
        let key = template.key();
        self.templates.push(template);
        self.save();
        Ok((key, skipped))
    }

    /// Makes a template from some of the filters, given with their name.
    pub fn create_template(&mut self, input: &Value) -> Result<(), Invalid> {
        let chosen = input["filters"].as_array().ok_or(Invalid("invalidInput"))?;
        let read = |chosen: &Value| {
            let filter = self.filter(chosen["id"].as_str()?)?;
            let mut value = json!(filter);
            value["description"] = chosen["name"].clone();
            Some(value)
        };
        let filters: Vec<Value> = chosen.iter().filter_map(read).collect();
        self.add_template(&input["name"], &input["icon"], &filters)?;
        Ok(())
    }

    /// Deletes a template, and its filters if they are enabled.
    pub fn delete_template(&mut self, key: &str) {
        let prefix = format!("{key}/");
        let inside = |f: &Filter| f.preset.as_ref().is_some_and(|p| p.starts_with(&prefix));
        self.filters.retain(|f| !inside(f));
        self.remove_empty_folder(key);
        self.templates.retain(|t| t.key() != key);
        self.save();
    }
}

/// The names of all the filters of a template, to enable it entirely.
pub fn whole_template(template: &Template) -> Value {
    let filters = template.filters.iter().enumerate();
    let filters: Vec<Value> = filters
        .map(|(i, f)| json!({ "id": i.to_string(), "name": f.description }))
        .collect();
    json!({ "preset": template.key(), "name": template.name, "filters": filters })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager() -> Manager {
        let path = std::env::temp_dir().join(format!("cf2-test-{}.json", new_id()));
        let missing = path.with_extension("missing");
        Manager::load(path, &missing, vec!["en"]).0
    }

    /// The request of the interface for some filters of a preset (all: none).
    fn request(manager: &Manager, preset: &str, ids: &[&str]) -> Value {
        let library = manager.library();
        let mut presets = library.as_object().unwrap().values();
        let preset = presets
            .find_map(|list| list.as_array()?.iter().find(|p| p["id"] == preset))
            .unwrap();
        let filters = preset["filters"].as_array().unwrap().iter();
        let chosen = filters.filter(|f| ids.is_empty() || ids.contains(&f["id"].as_str().unwrap()));
        let filters: Vec<Value> = chosen
            .map(|f| json!({ "id": f["id"], "name": format!("Name of {}", f["id"].as_str().unwrap()) }))
            .collect();
        json!({ "preset": preset["id"], "name": "Folder", "filters": filters })
    }

    fn on(manager: &Manager, preset: &str) -> Vec<String> {
        let library = manager.library();
        let mut presets = library.as_object().unwrap().values();
        let preset = presets
            .find_map(|list| list.as_array()?.iter().find(|p| p["id"] == preset))
            .unwrap();
        let filters = preset["filters"].as_array().unwrap().iter();
        let on = filters.filter(|f| f["on"] == true);
        on.map(|f| f["id"].as_str().unwrap().to_owned()).collect()
    }

    fn is_enabled(manager: &Manager, key: &str) -> bool {
        let same = |f: &&Filter| f.folder.is_none() && f.description_key.as_deref() == Some(key);
        manager.filters.iter().find(same).unwrap().enabled
    }

    const NIR: &str = "filters.finance.nirFrance";
    /// Enabled by default
    const RPPS: &str = "filters.health.rppsFrance";
    const EMAIL: &str = "filters.personal.email";

    #[test]
    fn a_country_is_enabled_then_disabled() {
        let mut m = manager();
        let before = m.filters.len();
        let france = request(&m, "country/fr", &[]);
        let count = france["filters"].as_array().unwrap().len();
        m.set_preset(&france, true).unwrap();
        m.set_preset(&france, true).unwrap(); // Nothing twice
        assert_eq!(on(&m, "country/fr").len(), count);
        assert_eq!((m.folders.len(), m.folders[0].icon.as_str()), (1, "🇫🇷"));
        assert!(is_enabled(&m, NIR));
        let cni = m
            .filters
            .iter()
            .find(|f| f.preset.as_deref() == Some("country/fr/cni"));
        assert_eq!(cni.unwrap().description.as_deref(), Some("Name of cni"));

        m.set_preset(&france, false).unwrap();
        assert_eq!((m.filters.len(), m.folders.len()), (before, 0));
        assert!(!is_enabled(&m, NIR));
    }

    #[test]
    fn a_single_filter_is_switched() {
        let mut m = manager();
        m.set_preset(&request(&m, "country/fr", &["cni", "plate"]), true)
            .unwrap();
        assert_eq!(on(&m, "country/fr"), ["cni", RPPS, "plate"]);
        m.set_preset(&request(&m, "country/fr", &["cni"]), false)
            .unwrap();
        assert_eq!(
            (on(&m, "country/fr"), m.folders.len()),
            (vec![RPPS.into(), "plate".into()], 1)
        );
        m.set_preset(&request(&m, "country/fr", &["plate"]), false)
            .unwrap();
        assert_eq!(m.folders.len(), 0);
        // Even one that the app enables by default
        m.set_preset(&request(&m, "job/hr", &[EMAIL]), false)
            .unwrap();
        assert!(!is_enabled(&m, EMAIL));
    }

    #[test]
    fn filters_used_elsewhere_stay_enabled() {
        let mut m = manager();
        m.set_preset(&request(&m, "country/fr", &[]), true).unwrap();
        m.set_preset(&request(&m, "job/hr", &[]), true).unwrap();
        m.set_preset(&request(&m, "job/hr", &[]), false).unwrap();
        // By France, and by default
        assert!(is_enabled(&m, NIR) && is_enabled(&m, EMAIL));
        assert!(!is_enabled(&m, "filters.hr.employeeId"));
    }

    #[test]
    fn templates_of_the_user() {
        let mut m = manager();
        let before = m.filters.len();
        let chosen = json!([
            { "id": m.filters[0].id, "name": "First" },
            { "id": m.filters[1].id, "name": "Second" },
            { "id": "unknown", "name": "x" }
        ]);
        let input = json!({ "name": "Mine", "icon": "🚀", "filters": chosen });
        m.create_template(&input).unwrap();
        let key = m.templates[0].key();
        m.set_preset(&whole_template(&m.templates[0].clone()), true)
            .unwrap();
        assert_eq!((m.filters.len(), on(&m, &key).len()), (before + 2, 2));
        assert_eq!(
            (m.folders[0].name.as_str(), m.folders[0].icon.as_str()),
            ("Mine", "🚀")
        );

        // Kept from one launch to another
        let path = m.path().to_owned();
        let (reloaded, _) = Manager::load(path.clone(), &path, vec!["en"]);
        assert_eq!(on(&reloaded, &key).len(), 2);

        m.delete_template(&key);
        assert_eq!(
            (m.filters.len(), m.folders.len(), m.templates.len()),
            (before, 0, 0)
        );
        assert_eq!(
            m.create_template(&json!({ "name": "Empty", "filters": [] })),
            Err(Invalid("importError"))
        );
        assert_eq!(
            m.set_preset(&json!({ "preset": "country/xx", "filters": [] }), true),
            Err(Invalid("notFound"))
        );
        let _ = std::fs::remove_file(path);
    }

    /// Every preset together: no text is left, nothing is masked twice.
    #[test]
    fn the_whole_library_together() {
        let mut m = manager();
        for (key, _) in presets().collect::<Vec<_>>() {
            m.set_preset(&request(&m, &key, &[]), true).unwrap();
        }
        let set = filter_core::RuleSet::compile(&m.rules());
        assert!(set.errors.is_empty());
        for (key, preset) in presets() {
            for filter in &preset.filters {
                let example = filter.example();
                let once = set.apply(example).filtered;
                assert_ne!(once, example, "{key}");
                assert_eq!(set.apply(&once).filtered, once, "{key} {example}");
            }
        }
    }
}
