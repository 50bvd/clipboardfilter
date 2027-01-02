//! Filters by country and by job (`presets/*.json`), which users can enable
//! in the Templates tab.

use serde::Deserialize;

use crate::defaults::default_filters;
use crate::engine::Rule;

/// The filters of a country or of a job.
#[derive(Debug, Clone, Deserialize)]
pub struct Preset {
    pub id: String,
    /// Countries have the one of their flag
    #[serde(default)]
    pub icon: String,
    pub filters: Vec<PresetFilter>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum PresetFilter {
    /// A filter shipped with the app, often disabled
    Default {
        default: String,
        example: String,
    },
    Own(OwnFilter),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnFilter {
    pub id: String,
    /// `nationalId`, `taxId`… translated by the interface
    pub kind: String,
    /// Local name: `NIR`, `SSN`… or nothing
    pub name: String,
    pub pattern: String,
    pub replacement: String,
    #[serde(default)]
    pub case_sensitive: bool,
    /// An invented text that it masks
    pub example: String,
}

impl OwnFilter {
    pub fn rule(&self) -> Rule {
        Rule {
            id: self.id.clone(),
            pattern: self.pattern.clone(),
            replacement: self.replacement.clone(),
            use_regex: true,
            enabled: true,
            case_sensitive: self.case_sensitive,
        }
    }
}

impl PresetFilter {
    pub fn example(&self) -> &str {
        match self {
            PresetFilter::Default { example, .. } => example,
            PresetFilter::Own(filter) => &filter.example,
        }
    }

    /// Identifier inside its preset.
    pub fn id(&self) -> &str {
        match self {
            PresetFilter::Default { default, .. } => default,
            PresetFilter::Own(filter) => &filter.id,
        }
    }

    pub fn rule(&self) -> Rule {
        match self {
            PresetFilter::Default { default, .. } => {
                let mut filters = default_filters().into_iter();
                let filter = filters.find(|f| f.description_key == *default);
                let mut rule = filter.expect("a default filter").rule();
                rule.enabled = true;
                rule
            }
            PresetFilter::Own(filter) => filter.rule(),
        }
    }
}

pub fn countries() -> Vec<Preset> {
    #[derive(Deserialize)]
    struct File {
        countries: Vec<Preset>,
    }
    let json = include_str!("../../../presets/countries.json");
    let file: File = serde_json::from_str(json).expect("countries.json is valid");
    let mut countries = file.countries;
    for country in &mut countries {
        // A flag is made of the two letters of the country
        let letters = country.id.bytes().map(|b| u32::from(b - b'a') + 0x1F1E6);
        country.icon = letters.filter_map(char::from_u32).collect();
    }
    countries
}

pub fn jobs() -> Vec<Preset> {
    #[derive(Deserialize)]
    struct File {
        jobs: Vec<Preset>,
    }
    let json = include_str!("../../../presets/jobs.json");
    let file: File = serde_json::from_str(json).expect("jobs.json is valid");
    file.jobs
}
