//! What the main window knows.

use std::cell::RefCell;
use std::collections::BTreeSet;

use serde::Deserialize;

use crate::i18n::{humanize, lookup};

pub const DEFAULT_CATEGORIES: [(&str, &str); 7] = [
    ("Developer", "💻"),
    ("Finance", "💰"),
    ("Personal", "👤"),
    ("Health", "🏥"),
    ("HR", "👔"),
    ("System", "⚙️"),
    ("Communication", "💬"),
];
pub const DEFAULT_ICON: &str = "📁";

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filter {
    pub id: String,
    pub description: Option<String>,
    /// Of the filters shipped with the app: their name is translated
    pub description_key: Option<String>,
    pub category: String,
    pub folder: Option<String>,
    pub pattern: String,
    pub replacement: String,
    pub use_regex: bool,
    pub case_sensitive: bool,
    pub enabled: bool,
}

impl Filter {
    pub fn name(&self) -> String {
        let own = self.description.clone().filter(|d| !d.is_empty());
        let translated = || {
            let key = self.description_key.as_deref()?;
            Some(lookup(key).unwrap_or_else(|| humanize(key)))
        };
        own.or_else(translated).unwrap_or_else(|| "Filter".into())
    }

    pub fn category(&self) -> &str {
        if self.category.is_empty() {
            "Custom"
        } else {
            &self.category
        }
    }

    pub fn is_default(&self) -> bool {
        self.description_key.is_some()
    }

    pub fn is_in(&self, group: &Group) -> bool {
        match group {
            Group::Folder(id) => self.folder.as_ref() == Some(id),
            Group::Category(name) => self.folder.is_none() && self.category() == name,
        }
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub icon: String,
}

impl Folder {
    pub fn icon(&self) -> &str {
        if self.icon.is_empty() {
            DEFAULT_ICON
        } else {
            &self.icon
        }
    }
}

/// A block of the list of filters.
#[derive(Clone, PartialEq)]
pub enum Group {
    Folder(String),
    Category(String),
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub language: String,
    pub theme: String,
    pub notifications: bool,
    pub auto_start: bool,
    pub start_minimized: bool,
    pub paste_mode: String,
    pub auto_filter: bool,
    pub clear_clipboard_seconds: u64,
    pub check_updates: bool,
    pub update_channel: String,
    pub shortcut_paste: String,
}

/// The filters and folders, returned by every command that changes them.
#[derive(Deserialize)]
pub struct Data {
    pub filters: Vec<Filter>,
    pub folders: Vec<Folder>,
}

#[derive(Default)]
pub struct State {
    pub filters: Vec<Filter>,
    pub folders: Vec<Folder>,
    pub settings: Settings,
    pub locales: Vec<String>,
    pub platform: String,
    /// Blocks of the list shown without their filters
    pub collapsed: BTreeSet<String>,
    /// In lower case
    pub search: String,
    /// Filter being changed in the form (`None`: a new one)
    pub edited_filter: Option<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Reads the state. It must not be changed meanwhile.
pub fn read<R>(action: impl FnOnce(&State) -> R) -> R {
    STATE.with_borrow(action)
}

pub fn change<R>(action: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(action)
}

pub fn filter(id: &str) -> Option<Filter> {
    read(|s| s.filters.iter().find(|f| f.id == id).cloned())
}

pub fn is_default_category(name: &str) -> bool {
    DEFAULT_CATEGORIES.iter().any(|(n, _)| *n == name)
}

pub fn category_name(category: &str) -> String {
    lookup(&format!("categories.{category}")).unwrap_or_else(|| category.to_owned())
}

pub fn category_icon(category: &str) -> &'static str {
    let found = DEFAULT_CATEGORIES.iter().find(|(n, _)| *n == category);
    found.map_or(DEFAULT_ICON, |(_, icon)| icon)
}
