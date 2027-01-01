//! Texts of the interface, in the chosen language (English when a text is not
//! translated).

use std::cell::RefCell;

use serde_json::Value;

use crate::dom::{all, attribute, document};

thread_local! {
    static TRANSLATIONS: RefCell<Value> = const { RefCell::new(Value::Null) };
}

pub fn set_translations(translations: Value) {
    TRANSLATIONS.set(translations);
}

fn find<'a>(translations: &'a Value, key: &str) -> Option<&'a str> {
    let mut value = translations;
    for part in key.split('.') {
        value = value.get(part)?;
    }
    value.as_str()
}

pub fn lookup(key: &str) -> Option<String> {
    TRANSLATIONS.with_borrow(|t| find(t, key).map(|text| text.replace("\\n", "\n")))
}

/// The text of a key.
pub fn t(key: &str) -> String {
    lookup(key).unwrap_or_else(|| key.to_owned())
}

/// The text of a key, where `{name}` is replaced by each given value.
pub fn t_with(key: &str, values: &[(&str, &str)]) -> String {
    let mut text = t(key);
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

pub fn error_message(code: &str) -> String {
    lookup(&format!("errors.{code}")).unwrap_or_else(|| t("errors.unknown"))
}

/// `filters.developer.openaiKey` → `Openai Key`
pub fn humanize(key: &str) -> String {
    let last = key.rsplit('.').next().unwrap_or_default();
    let mut text = String::new();
    let mut previous = '.';
    for c in last.chars() {
        if c.is_ascii_uppercase() && (previous.is_ascii_lowercase() || previous.is_ascii_digit()) {
            text.push(' ');
        }
        if text.is_empty() {
            text.extend(c.to_uppercase());
        } else {
            text.push(c);
        }
        previous = c;
    }
    text
}

/// Translates the page.
pub fn translate_page(language: &str) {
    if let Some(root) = document().document_element() {
        let _ = root.set_attribute("lang", language);
    }
    for element in all("[data-i18n]") {
        if let Some(text) = lookup(&attribute(&element, "data-i18n")) {
            element.set_text_content(Some(&text));
        }
    }
    for name in ["placeholder", "title"] {
        let source = format!("data-i18n-{name}");
        for element in all(&format!("[{source}]")) {
            if let Some(text) = lookup(&attribute(&element, &source)) {
                let _ = element.set_attribute(name, &text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        set_translations(serde_json::json!({ "a": { "b": "{n} of {total}\\n{n}" } }));
        assert_eq!(t_with("a.b", &[("n", "1"), ("total", "2")]), "1 of 2\n1");
        assert_eq!((t("a"), t("a.c")), ("a".into(), "a.c".into()));
    }

    #[test]
    fn names_of_unknown_filters() {
        assert_eq!(humanize("filters.developer.openaiKey2Go"), "Openai Key2 Go");
        assert_eq!(humanize(""), "");
    }

    /// Every text the interface asks for must exist.
    #[test]
    fn every_key_is_translated() {
        let english: Value =
            serde_json::from_str(include_str!("../../../locales/en.json")).unwrap();
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut checked = 0;
        for (directory, starts) in [
            (
                manifest.join("src"),
                &["t(\"", "t_with(\"", "t_with(\n"][..],
            ),
            (
                manifest.join("../app/ui"),
                &[
                    "data-i18n=\"",
                    "data-i18n-placeholder=\"",
                    "data-i18n-title=\"",
                ][..],
            ),
        ] {
            for file in std::fs::read_dir(directory).unwrap() {
                let path = file.unwrap().path();
                let extension = path.extension().and_then(|e| e.to_str());
                if !matches!(extension, Some("rs" | "html")) || path.ends_with("i18n.rs") {
                    continue;
                }
                let source = std::fs::read_to_string(&path).unwrap();
                for start in starts {
                    for (i, _) in source.match_indices(start) {
                        // `t(`, not the end of another name
                        if source[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let rest = source[i + start.len()..].trim_start();
                        let key = rest.trim_start_matches('"').split('"').next().unwrap();
                        assert!(find(&english, key).is_some(), "{key} in {path:?}");
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 100, "only {checked} keys");
    }
}
