//! Translations, from the same files as the 1.x versions.

use serde_json::Value;

const LOCALES: [(&str, &str); 5] = [
    ("de", include_str!("../../../locales/de.json")),
    ("en", include_str!("../../../locales/en.json")),
    ("es", include_str!("../../../locales/es.json")),
    ("fr", include_str!("../../../locales/fr.json")),
    ("it", include_str!("../../../locales/it.json")),
];

pub fn available() -> Vec<&'static str> {
    LOCALES.iter().map(|(name, _)| *name).collect()
}

/// The locale for the language of the system.
pub fn of_system() -> &'static str {
    let system = sys_locale::get_locale().unwrap_or_default().to_lowercase();
    let short = system.get(..2).unwrap_or("en");
    LOCALES
        .iter()
        .find(|(name, _)| *name == short)
        .map_or("en", |(name, _)| *name)
}

pub struct Locale {
    pub texts: Value,
}

impl Locale {
    pub fn new(name: &str) -> Self {
        let read = |name: &str| -> Value {
            LOCALES
                .iter()
                .find(|(n, _)| *n == name)
                .and_then(|(_, json)| {
                    serde_json::from_str(json.trim_start_matches('\u{FEFF}')).ok()
                })
                .unwrap_or_default()
        };
        // Missing texts fall back to English
        let mut texts = read("en");
        merge(&mut texts, read(name));
        Locale { texts }
    }

    pub fn t(&self, key: &str) -> String {
        let text = key.split('.').try_fold(&self.texts, |v, k| v.get(k));
        text.and_then(Value::as_str).unwrap_or(key).to_owned()
    }

    pub fn t_with(&self, key: &str, name: &str, value: &str) -> String {
        self.t(key).replace(&format!("{{{name}}}"), value)
    }
}

fn merge(base: &mut Value, other: Value) {
    match (base, other) {
        (Value::Object(base), Value::Object(other)) => {
            for (key, value) in other {
                merge(base.entry(key).or_insert(Value::Null), value);
            }
        }
        (base, other) if !other.is_null() => *base = other,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations() {
        for name in available() {
            let locale = Locale::new(name);
            assert_ne!(locale.t("menu.quit"), "menu.quit");
        }
        let fr = Locale::new("fr");
        let text = fr.t_with("notifications.itemsFiltered", "count", "3");
        assert!(text.contains('3') && !text.contains('{'));
        assert_eq!(fr.t("no.such.key"), "no.such.key");
    }
}
