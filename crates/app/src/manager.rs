//! Filters, folders and settings: storage, migrations and strict validation of
//! everything coming from the interface or from imported templates.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use filter_core::{
    REPLACEMENT_LENGTH_LIMIT, Rule, RuleError, default_filters, in_match_order, validate_pattern,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::library::Template;

const SCHEMA_VERSION: u32 = 2;
pub const MAX_FILTERS: usize = 5000;
pub const MAX_FOLDERS: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub pattern: String,
    #[serde(default)]
    pub replacement: String,
    #[serde(default = "yes")]
    pub use_regex: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub case_sensitive: bool,
    #[serde(default = "custom_category")]
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Entry of the library it comes from: `country/fr/cni`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

fn yes() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !value
}

fn custom_category() -> String {
    "Custom".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default = "yes")]
    pub expanded: bool,
    /// Entry of the library it was made for: `country/fr`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub language: String,
    pub auto_start: bool,
    pub notifications: bool,
    pub theme: String,
    pub shortcut_paste: String,
    pub paste_mode: String,
    pub auto_filter: bool,
    pub clear_clipboard_seconds: u64,
    pub start_minimized: bool,
    pub check_updates: bool,
    pub update_channel: String,
    /// Version the user chose to skip ('' = none)
    pub skipped_update: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: "en".into(),
            auto_start: false,
            notifications: true,
            theme: "auto".into(),
            shortcut_paste: "CommandOrControl+Shift+V".into(),
            paste_mode: "simulate".into(),
            auto_filter: false,
            clear_clipboard_seconds: 0,
            // Many Linux desktops (e.g. GNOME) have no system tray by default,
            // so the window is shown at startup there
            start_minimized: !cfg!(target_os = "linux"),
            check_updates: true,
            update_channel: "auto".into(),
            skipped_update: String::new(),
        }
    }
}

impl Settings {
    pub fn simulates_paste(&self) -> bool {
        self.paste_mode == "simulate"
    }

    /// Applies the valid values of `input`, ignores the others.
    fn update(&mut self, input: &Value, locales: &[&str]) {
        let choice = |key: &str, target: &mut String, allowed: &dyn Fn(&str) -> bool| {
            if let Some(value) = input[key].as_str().filter(|v| allowed(v)) {
                *target = value.to_owned();
            }
        };
        choice("language", &mut self.language, &|v| locales.contains(&v));
        choice("theme", &mut self.theme, &|v| {
            ["light", "dark", "auto"].contains(&v)
        });
        choice("shortcutPaste", &mut self.shortcut_paste, &is_shortcut);
        choice("pasteMode", &mut self.paste_mode, &|v| {
            ["simulate", "clipboard"].contains(&v)
        });
        choice("updateChannel", &mut self.update_channel, &|v| {
            ["auto", "stable", "beta"].contains(&v)
        });
        choice("skippedUpdate", &mut self.skipped_update, &|v| {
            v.len() <= 64
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
        });
        for (key, target) in [
            ("autoStart", &mut self.auto_start),
            ("notifications", &mut self.notifications),
            ("autoFilter", &mut self.auto_filter),
            ("startMinimized", &mut self.start_minimized),
            ("checkUpdates", &mut self.check_updates),
        ] {
            *target = input[key].as_bool().unwrap_or(*target);
        }
        if let Some(seconds) = input["clearClipboardSeconds"].as_f64() {
            self.clear_clipboard_seconds = seconds.round().clamp(0.0, 3600.0) as u64;
        }
    }
}

/// `CommandOrControl+Shift+V`: one to five names joined by `+`.
fn is_shortcut(value: &str) -> bool {
    let keys: Vec<&str> = value.split('+').collect();
    keys.len() <= 5
        && keys
            .iter()
            .all(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Strips control characters (except tab and newline) and trims.
pub fn clean_text(value: &Value, max: usize) -> String {
    let text: String = value
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !matches!(c, '\0'..='\x08' | '\x0B' | '\x0C' | '\x0E'..='\x1F' | '\x7F'))
        .collect();
    text.trim().chars().take(max).collect()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Error codes translated by the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invalid(pub &'static str);

impl From<RuleError> for Invalid {
    fn from(error: RuleError) -> Self {
        Invalid(match error {
            RuleError::PatternRequired => "patternRequired",
            RuleError::PatternTooLong => "patternTooLong",
            RuleError::InvalidRegex => "invalidRegex",
            RuleError::EmptyMatch => "emptyMatch",
        })
    }
}

#[derive(Deserialize)]
struct Migrations {
    patterns: HashMap<String, PatternMigration>,
    replacements: HashMap<String, ReplacementMigration>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PatternMigration {
    from: Vec<String>,
    to: String,
    #[serde(default)]
    case_sensitive: bool,
}

#[derive(Deserialize)]
struct ReplacementMigration {
    from: String,
    to: String,
}

/// Default patterns fixed after a release with every pattern shipped before. A
/// stored filter is updated only when it is still one of the shipped versions.
fn migrate(filters: &mut [Filter]) {
    let migrations: Migrations = serde_json::from_str(include_str!("../data/migrations.json"))
        .expect("migrations.json is valid");
    for f in filters {
        let Some(key) = &f.description_key else {
            continue;
        };
        if let Some(m) = migrations.patterns.get(key)
            && m.from.contains(&f.pattern)
        {
            f.pattern.clone_from(&m.to);
            f.case_sensitive |= m.case_sensitive;
        }
        if let Some(m) = migrations.replacements.get(key)
            && m.from == f.replacement
        {
            f.replacement.clone_from(&m.to);
        }
    }
}

pub fn shipped_filters() -> Vec<Filter> {
    default_filters()
        .into_iter()
        .map(|f| Filter {
            id: new_id(),
            description_key: Some(f.description_key),
            description: None,
            pattern: f.pattern,
            replacement: f.replacement,
            use_regex: f.use_regex,
            enabled: f.enabled,
            case_sensitive: f.case_sensitive,
            category: f.category,
            folder: None,
            preset: None,
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stored<'a> {
    schema_version: u32,
    filters: &'a [Filter],
    custom_folders: &'a [Folder],
    templates: &'a [Template],
    settings: &'a Settings,
}

pub struct Manager {
    path: PathBuf,
    locales: Vec<&'static str>,
    pub filters: Vec<Filter>,
    pub folders: Vec<Folder>,
    /// Made or imported by the user (see library.rs)
    pub templates: Vec<Template>,
    settings: Settings,
}

impl Manager {
    /// Loads the configuration. On the first run it is copied from the 1.x
    /// one when there is one (which is never modified).
    /// Returns whether there was no configuration at all.
    pub fn load(path: PathBuf, previous: &Path, locales: Vec<&'static str>) -> (Self, bool) {
        let mut stored = read_json(&path, true);
        let imported = stored.is_none();
        if imported {
            stored = read_json(previous, false);
        }
        let is_new = stored.is_none();
        let mut stored = stored.unwrap_or(Value::Null);

        let mut settings = Settings::default();
        settings.update(&stored["settings"], &locales);
        if imported {
            // The 1.x version may still start with the session
            settings.auto_start = false;
        }
        // An unreadable entry does not lose the other ones
        fn entries<T: serde::de::DeserializeOwned>(value: Value) -> Vec<T> {
            let list = match value {
                Value::Array(list) => list,
                _ => Vec::new(),
            };
            list.into_iter()
                .filter_map(|v| serde_json::from_value(v).ok())
                .collect()
        }
        let folders = entries(stored["customFolders"].take());
        let templates = entries(stored["templates"].take());
        let mut filters: Vec<Filter> = entries(stored["filters"].take());
        if filters.is_empty() {
            filters = shipped_filters();
        } else {
            migrate(&mut filters);
        }
        let manager = Manager {
            path,
            locales,
            filters,
            folders,
            templates,
            settings,
        };
        manager.save();
        (manager, is_new)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn save(&self) {
        let stored = Stored {
            schema_version: SCHEMA_VERSION,
            filters: &self.filters,
            custom_folders: &self.folders,
            templates: &self.templates,
            settings: &self.settings,
        };
        if let Err(error) = write_json(&self.path, &stored) {
            eprintln!("[Config] Could not write the configuration: {error}");
        }
    }

    pub fn data(&self) -> Value {
        json!({ "filters": self.filters, "folders": self.folders })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn update_settings(&mut self, input: &Value) {
        self.settings.update(input, &self.locales);
        self.save();
    }

    pub fn filter(&self, id: &str) -> Option<&Filter> {
        self.filters.iter().find(|f| f.id == id)
    }

    /// The rules in the order they are applied.
    pub fn rules(&self) -> Vec<Rule> {
        let mut filters: Vec<&Filter> = self.filters.iter().collect();
        in_match_order(&mut filters, |f| {
            // The phone numbers of a country are as broad as the default ones
            let is_phone = f.preset.as_ref().is_some_and(|p| p.ends_with("/phone"));
            let phone = is_phone.then_some("filters.personal.phone");
            f.description_key.as_deref().or(phone)
        });
        filters
            .into_iter()
            .map(|f| Rule {
                id: f.id.clone(),
                pattern: f.pattern.clone(),
                replacement: f.replacement.clone(),
                use_regex: f.use_regex,
                enabled: f.enabled,
                case_sensitive: f.case_sensitive,
            })
            .collect()
    }

    pub fn validated(&self, input: &Value, base: Option<&Filter>) -> Result<Filter, Invalid> {
        let input = input.as_object().ok_or(Invalid("invalidInput"))?;
        let mut f = base.cloned().unwrap_or_else(|| Filter {
            id: new_id(),
            description_key: None,
            description: None,
            pattern: String::new(),
            replacement: String::new(),
            use_regex: false,
            enabled: true,
            case_sensitive: false,
            category: custom_category(),
            folder: None,
            preset: None,
        });
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        for (key, value) in input {
            match key.as_str() {
                "description" => {
                    f.description = Some(clean_text(value, 200)).filter(|d| !d.is_empty());
                }
                "descriptionKey" => {
                    f.description_key = value.as_str().filter(|k| is_key(k)).map(str::to_owned);
                }
                "pattern" => f.pattern = text(value),
                "replacement" => {
                    f.replacement = text(value).chars().take(REPLACEMENT_LENGTH_LIMIT).collect();
                }
                "useRegex" => f.use_regex = value.as_bool().unwrap_or(false),
                "enabled" => f.enabled = value.as_bool().unwrap_or(false),
                "caseSensitive" => f.case_sensitive = value.as_bool().unwrap_or(false),
                "category" => {
                    let category = clean_text(value, 60);
                    f.category = if category.is_empty() {
                        custom_category()
                    } else {
                        category
                    };
                }
                "folder" => {
                    let known = |id: &&str| self.folders.iter().any(|x| x.id == *id);
                    f.folder = value.as_str().filter(known).map(str::to_owned);
                }
                _ => {}
            }
        }
        validate_pattern(&f.pattern, f.use_regex, f.case_sensitive)?;
        if f.description.is_none() && f.description_key.is_none() {
            return Err(Invalid("descriptionRequired"));
        }
        Ok(f)
    }

    pub fn add_filter(&mut self, input: &Value) -> Result<(), Invalid> {
        if self.filters.len() >= MAX_FILTERS {
            return Err(Invalid("tooManyFilters"));
        }
        let filter = self.validated(input, None)?;
        self.filters.push(filter);
        self.save();
        Ok(())
    }

    pub fn update_filter(&mut self, id: &str, updates: &Value) -> Result<(), Invalid> {
        let index = self.index_of(id)?;
        self.filters[index] = self.validated(updates, Some(&self.filters[index]))?;
        self.save();
        Ok(())
    }

    fn index_of(&self, id: &str) -> Result<usize, Invalid> {
        let position = self.filters.iter().position(|f| f.id == id);
        position.ok_or(Invalid("notFound"))
    }

    pub fn set_enabled(&mut self, ids: &HashSet<&str>, enabled: bool) {
        for f in &mut self.filters {
            if ids.contains(f.id.as_str()) {
                f.enabled = enabled;
            }
        }
        self.save();
    }

    pub fn delete_filters(&mut self, ids: &HashSet<&str>) {
        self.filters.retain(|f| !ids.contains(f.id.as_str()));
        self.save();
    }

    pub fn copy_to_folder(&mut self, id: &str, folder: &str) -> Result<(), Invalid> {
        if !self.folders.iter().any(|f| f.id == folder) {
            return Err(Invalid("notFound"));
        }
        if self.filters.len() >= MAX_FILTERS {
            return Err(Invalid("tooManyFilters"));
        }
        let mut copy = self.filters[self.index_of(id)?].clone();
        copy.id = new_id();
        copy.folder = Some(folder.to_owned());
        copy.preset = None;
        self.filters.push(copy);
        self.save();
        Ok(())
    }

    pub fn add_folder(&mut self, input: &Value) -> Result<(), Invalid> {
        let name = clean_text(&input["name"], 80);
        if name.is_empty() {
            return Err(Invalid("nameRequired"));
        }
        if self.folders.len() >= MAX_FOLDERS {
            return Err(Invalid("tooManyFolders"));
        }
        let icon = clean_text(&input["icon"], 8);
        self.folders.push(Folder {
            id: new_id(),
            name,
            icon: if icon.is_empty() { "📁".into() } else { icon },
            expanded: true,
            preset: None,
        });
        self.save();
        Ok(())
    }

    pub fn update_folder(&mut self, id: &str, updates: &Value) {
        let Some(folder) = self.folders.iter_mut().find(|f| f.id == id) else {
            return;
        };
        let name = clean_text(&updates["name"], 80);
        if !name.is_empty() {
            folder.name = name;
        }
        let icon = clean_text(&updates["icon"], 8);
        if !icon.is_empty() {
            folder.icon = icon;
        }
        folder.expanded = updates["expanded"].as_bool().unwrap_or(folder.expanded);
        self.save();
    }

    /// Deletes the folder and all the filters inside.
    pub fn delete_folder(&mut self, id: &str) {
        self.filters.retain(|f| f.folder.as_deref() != Some(id));
        self.folders.retain(|f| f.id != id);
        self.save();
    }

    /// Enables every default filter and restores the deleted ones.
    pub fn reset_defaults(&mut self) -> usize {
        let shipped = shipped_filters();
        let count = shipped.len();
        for f in &mut self.filters {
            if f.description_key.is_some() && f.folder.is_none() {
                f.enabled = true;
            }
        }
        for mut f in shipped {
            let same = |x: &Filter| x.folder.is_none() && x.description_key == f.description_key;
            if !self.filters.iter().any(same) {
                f.enabled = true;
                self.filters.push(f);
            }
        }
        self.save();
        count
    }

    pub fn delete_custom(&mut self) -> (usize, usize) {
        let filters = self.filters.len();
        self.filters
            .retain(|f| f.description_key.is_some() && f.folder.is_none());
        let folders = self.folders.len();
        self.folders.clear();
        self.save();
        (filters - self.filters.len(), folders)
    }

    /// The user's own filters, for a template.
    pub fn export_custom(&self) -> Vec<Value> {
        self.filters
            .iter()
            .filter(|f| f.description_key.is_none())
            .map(|f| {
                let mut value = json!({
                    "category": f.category,
                    "description": f.description,
                    "pattern": f.pattern,
                    "replacement": f.replacement,
                    "useRegex": f.use_regex,
                    "enabled": f.enabled
                });
                if f.case_sensitive {
                    value["caseSensitive"] = true.into();
                }
                value
            })
            .collect()
    }
}

fn is_key(key: &str) -> bool {
    key.strip_prefix("filters.").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.".contains(&b))
    })
}

/// Reads a JSON object. With `keep_corrupted`, an unreadable file is renamed
/// for manual recovery instead of being overwritten later.
fn read_json(path: &Path, keep_corrupted: bool) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Value>(raw.trim_start_matches('\u{FEFF}')) {
        Ok(value) if value.is_object() => Some(value),
        _ => {
            if keep_corrupted {
                let backup = path.with_extension(format!("json.corrupt-{}", new_id()));
                eprintln!("[Config] Unreadable, kept as {}", backup.display());
                let _ = fs::rename(path, backup);
            }
            None
        }
    }
}

/// Atomic write, readable by the user only.
fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("json.tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    serde_json::to_writer_pretty(options.open(&temporary)?, value)?;
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("cf2-test-{}", new_id()));
            fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        fn load(&self) -> (Manager, bool) {
            let config = self.0.join("config.json");
            Manager::load(config, &self.0.join("previous.json"), vec!["en", "fr"])
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn first_run_then_reload() {
        let dir = Dir::new();
        let (mut manager, is_new) = dir.load();
        assert!(is_new);
        assert_eq!(manager.filters.len(), 112);
        manager.update_settings(&json!({ "theme": "dark", "clearClipboardSeconds": 30 }));
        let (reloaded, is_new) = dir.load();
        assert!(!is_new);
        assert_eq!(reloaded.settings, manager.settings);
        assert_eq!(reloaded.filters[0].id, manager.filters[0].id);
    }

    #[test]
    fn the_previous_configuration_is_copied_and_migrated() {
        let dir = Dir::new();
        let legacy: Value =
            serde_json::from_str(include_str!("../data/default-filters-1.0.0.json")).unwrap();
        let mut filters = legacy["filters"].as_array().unwrap().clone();
        for (i, f) in filters.iter_mut().enumerate() {
            f["id"] = format!("id{i}").into();
        }
        filters.push(json!({ "id": "mine", "description": "Mine", "pattern": "abc", "replacement": "x", "useRegex": false, "enabled": true, "category": "Custom" }));
        filters.push(json!({ "id": "unreadable" }));
        let previous = json!({ "filters": filters, "customFolders": [{ "id": "f1", "name": "Work", "icon": "💼" }],
            "settings": { "language": "fr", "theme": "dark", "autoStart": true, "shortcutPaste": "Alt+V" } })
        .to_string();
        fs::write(dir.0.join("previous.json"), &previous).unwrap();

        let (manager, is_new) = dir.load();
        assert!(!is_new);
        assert_eq!(manager.filters.len(), 113);
        assert_eq!(manager.folders[0].name, "Work");
        assert_eq!(manager.settings.language, "fr");
        assert_eq!(manager.settings.shortcut_paste, "Alt+V");
        assert!(!manager.settings.auto_start);
        for shipped in default_filters() {
            let key = Some(shipped.description_key);
            let stored = manager.filters.iter().find(|f| f.description_key == key);
            let stored = stored.unwrap();
            assert_eq!(stored.pattern, shipped.pattern);
            assert_eq!(stored.replacement, shipped.replacement);
            assert_eq!(stored.case_sensitive, shipped.case_sensitive);
        }
        // The 1.x file is not touched
        let after = fs::read_to_string(dir.0.join("previous.json")).unwrap();
        assert_eq!(after, previous);
    }

    /// To change a default filter: add its previous pattern to migrations.json.
    #[test]
    fn every_pattern_shipped_before_is_migrated() {
        let migrations: Migrations =
            serde_json::from_str(include_str!("../data/migrations.json")).unwrap();
        let shipped = shipped_filters();
        let index = |key: &String| {
            let same = |f: &Filter| f.description_key.as_ref() == Some(key);
            shipped.iter().position(same).expect(key)
        };
        for (key, m) in &migrations.patterns {
            let i = index(key);
            for old in &m.from {
                let mut filters = shipped.clone();
                filters[i].pattern.clone_from(old);
                filters[i].case_sensitive = false;
                migrate(&mut filters);
                assert_eq!(filters[i].pattern, shipped[i].pattern, "{key}");
                let expected = shipped[i].case_sensitive;
                assert_eq!(filters[i].case_sensitive, expected, "{key}");
            }
        }
        for (key, m) in &migrations.replacements {
            let i = index(key);
            let mut filters = shipped.clone();
            filters[i].replacement.clone_from(&m.from);
            migrate(&mut filters);
            assert_eq!(filters[i].replacement, shipped[i].replacement, "{key}");
        }
    }

    #[test]
    fn an_edited_default_filter_is_not_migrated() {
        let mut filters = shipped_filters();
        filters[0].pattern = "mine".into();
        migrate(&mut filters);
        assert_eq!(filters[0].pattern, "mine");
    }

    #[test]
    fn invalid_input_is_refused() {
        let dir = Dir::new();
        let (mut m, _) = dir.load();
        let mut add = |f: Value| m.add_filter(&f).unwrap_err().0;
        assert_eq!(add(json!("x")), "invalidInput");
        assert_eq!(add(json!({ "pattern": "a" })), "descriptionRequired");
        assert_eq!(
            add(json!({ "description": "d", "pattern": "" })),
            "patternRequired"
        );
        let invalid = json!({ "description": "d", "pattern": "(", "useRegex": true });
        assert_eq!(add(invalid), "invalidRegex");
        assert_eq!(
            m.update_filter("nope", &json!({})),
            Err(Invalid("notFound"))
        );

        let before = m.settings.clone();
        m.update_settings(&json!({ "theme": "pink", "language": "../x", "shortcutPaste": "a b", "notifications": "no", "skippedUpdate": "<x>" }));
        assert_eq!(m.settings, before);
        m.update_settings(&json!({ "clearClipboardSeconds": 1e9 }));
        assert_eq!(m.settings.clear_clipboard_seconds, 3600);
    }

    #[test]
    fn folders_and_bulk_operations() {
        let dir = Dir::new();
        let (mut m, _) = dir.load();
        m.add_folder(&json!({ "name": " Work\u{0} " })).unwrap();
        let folder = m.folders[0].id.clone();
        assert_eq!(m.folders[0].name, "Work");
        let id = m.filters[0].id.clone();
        m.copy_to_folder(&id, &folder).unwrap();
        assert_eq!(m.filters.len(), 113);
        let mine = json!({ "description": "d", "pattern": "a", "folder": folder });
        m.add_filter(&mine).unwrap();
        assert_eq!(m.export_custom().len(), 1);
        assert_eq!(m.delete_custom(), (2, 1));
        m.delete_filters(&HashSet::from([id.as_str()]));
        assert_eq!(m.filters.len(), 111);
        assert_eq!(m.reset_defaults(), 112);
        assert_eq!(m.filters.len(), 112);
        assert!(m.filters.iter().all(|f| f.enabled));
    }

    #[test]
    fn a_corrupted_file_is_kept() {
        let dir = Dir::new();
        fs::write(dir.0.join("config.json"), "{ not json").unwrap();
        assert!(dir.load().1);
        let kept = fs::read_dir(&dir.0).unwrap().filter(|e| {
            let name = e.as_ref().unwrap().file_name();
            name.to_string_lossy().contains("corrupt")
        });
        assert_eq!(kept.count(), 1);
    }
}
