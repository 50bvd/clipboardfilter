//! Replays texts filtered by the engine of the 1.x versions (JavaScript
//! regular expressions): the results must stay exactly the same.
//!
//! `reference.jsonl.gz` was written by that engine before it was removed. It
//! holds its own rules, so the default filters can change. Its texts are
//! random ones generated from the patterns: no real data.

use std::io::{BufRead, BufReader};

use filter_core::{FilterResult, Rule, RuleError, RuleSet};
use flate2::read::GzDecoder;
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    rules: Vec<Rule>,
    errors: Vec<(String, RuleError)>,
    texts: Vec<(String, FilterResult)>,
}

#[test]
fn same_results_as_the_previous_engine() {
    let file = GzDecoder::new(&include_bytes!("reference.jsonl.gz")[..]);
    let (mut texts, mut differences) = (0, Vec::new());
    for line in BufReader::new(file).lines() {
        let case: Case = serde_json::from_str(&line.unwrap()).unwrap();
        let set = RuleSet::compile(&case.rules);
        assert_eq!(set.errors, case.errors);
        for (text, expected) in case.texts {
            texts += 1;
            let result = set.apply(&text);
            if result != expected {
                let pattern = &case.rules[0].pattern;
                differences.push(format!("{pattern}\n  {expected:?}\n  {result:?}"));
            }
        }
    }
    assert!(texts > 30_000, "only {texts} texts");
    let shown = differences.iter().take(5).cloned().collect::<Vec<_>>();
    assert!(
        differences.is_empty(),
        "{} differences:\n{}",
        differences.len(),
        shown.join("\n")
    );
}
