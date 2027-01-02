//! The filters by country and by job.

use std::collections::HashSet;

use filter_core::{Preset, PresetFilter, Rule, RuleSet, countries, jobs, validate_pattern};

fn all() -> Vec<Preset> {
    countries().into_iter().chain(jobs()).collect()
}

fn own_rules(preset: &Preset) -> Vec<Rule> {
    let own = preset.filters.iter().filter_map(|f| match f {
        PresetFilter::Own(filter) => Some(filter.rule()),
        PresetFilter::Default { .. } => None,
    });
    own.collect()
}

#[test]
fn identifiers_are_unique() {
    assert_eq!((countries().len(), jobs().len()), (40, 12));
    let ids: HashSet<String> = all().into_iter().map(|p| p.id).collect();
    assert_eq!(ids.len(), 52);
    for preset in all() {
        let ids: HashSet<&str> = preset.filters.iter().map(PresetFilter::id).collect();
        assert_eq!(ids.len(), preset.filters.len(), "{}", preset.id);
    }
}

#[test]
fn every_example_is_masked_by_its_filter() {
    let mut failures = Vec::new();
    for preset in all() {
        for filter in &preset.filters {
            let rule = filter.rule();
            let valid = validate_pattern(&rule.pattern, true, rule.case_sensitive);
            let text = format!("Before {}\nafter.", filter.example());
            let result = RuleSet::compile(&[rule]).apply(&text);
            let masked = result.filtered.starts_with("Before ")
                && result.filtered.ends_with("\nafter.")
                && !result.filtered.contains(filter.example());
            if valid.is_err() || result.count != 1 || !masked {
                let (preset, id) = (&preset.id, filter.id());
                failures.push(format!(
                    "{preset}.{id}: {valid:?} {}",
                    result.filtered.trim()
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// What a filter writes is not masked again, by itself or by another one.
#[test]
fn filtering_twice_changes_nothing() {
    let mut failures = Vec::new();
    for preset in all() {
        let set = RuleSet::compile(&own_rules(&preset));
        for filter in &preset.filters {
            let once = set.apply(filter.example()).filtered;
            let twice = set.apply(&once);
            if twice.filtered != once {
                failures.push(format!(
                    "{}.{}: {once} → {}",
                    preset.id,
                    filter.id(),
                    twice.filtered
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn normal_text_is_left_alone() {
    let texts = [
        include_str!("normal-text.txt"),
        include_str!("normal-numbers.txt"),
    ];
    let mut failures = Vec::new();
    for preset in all() {
        for rule in own_rules(&preset) {
            let id = rule.id.clone();
            // These texts hold a phone number and an order number on purpose
            if id == "phone" || id == "order" {
                continue;
            }
            let set = RuleSet::compile(&[rule]);
            for line in texts.iter().flat_map(|t| t.lines()) {
                let result = set.apply(line);
                if result.count > 0 {
                    failures.push(format!(
                        "{}.{id}: {line}\n    → {}",
                        preset.id, result.filtered
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
