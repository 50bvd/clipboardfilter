//! Default filters and the order in which filters are applied.

use serde::Deserialize;

use crate::engine::Rule;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultFilter {
    pub category: String,
    pub description_key: String,
    pub pattern: String,
    #[serde(default)]
    pub replacement: String,
    pub use_regex: bool,
    pub enabled: bool,
    #[serde(default)]
    pub case_sensitive: bool,
}

impl DefaultFilter {
    /// The rule for this filter, identified by its description key.
    pub fn rule(&self) -> Rule {
        Rule {
            id: self.description_key.clone(),
            pattern: self.pattern.clone(),
            replacement: self.replacement.clone(),
            use_regex: self.use_regex,
            enabled: self.enabled,
            case_sensitive: self.case_sensitive,
        }
    }
}

/// The filters shipped with the app, from the same file as the 1.x versions.
pub fn default_filters() -> Vec<DefaultFilter> {
    #[derive(Deserialize)]
    struct File {
        filters: Vec<DefaultFilter>,
    }
    let json = include_str!("../../../default-filters.json");
    serde_json::from_str::<File>(json)
        .expect("default-filters.json is valid")
        .filters
}

/// E-mail addresses come after the specific filters: a Sentry DSN or a
/// vCenter login contains one.
const LATE: &str = "filters.personal.email";

/// Broad filters (paths, plain numbers, generic tokens) come last, most
/// structured first, so that a card number, a connection string or a hash is
/// masked as such before a generic pattern cuts it up.
const BROAD: [&str; 26] = [
    "filters.system.sha256Hash",
    "filters.system.md5Hash",
    "filters.system.macAddress",
    "filters.personal.mac",
    "filters.personal.ipv6",
    "filters.personal.ipv4",
    "filters.finance.iban",
    "filters.finance.ribFrance",
    "filters.finance.siretFrance",
    "filters.finance.nirFrance",
    "filters.finance.sirenFrance",
    "filters.finance.ssnUsa",
    "filters.finance.itinUsa",
    "filters.finance.einUsa",
    "filters.finance.routingUsa",
    "filters.finance.utrUk",
    "filters.finance.cvv",
    "filters.personal.birthdate",
    "filters.personal.phone",
    "filters.personal.gps",
    "filters.personal.address",
    "filters.personal.postalCode",
    "filters.system.windowsPath",
    "filters.system.unixPath",
    "filters.finance.solana",
    "filters.developer.azureClientSecret",
];

fn match_rank(key: Option<&str>) -> usize {
    match key {
        Some(LATE) => 1,
        Some(key) => BROAD.iter().position(|b| *b == key).map_or(0, |i| i + 2),
        None => 0,
    }
}

/// Sorts filters in the order they are applied. `key` gives the description
/// key of a default filter; user filters have none and keep their place.
pub fn in_match_order<T>(filters: &mut [T], key: impl Fn(&T) -> Option<&str>) {
    filters.sort_by_key(|f| match_rank(key(f)));
}
