use std::time::{Duration, Instant};

use filter_core::{FilterError, FilterRunner, Rule};

fn runner() -> FilterRunner {
    FilterRunner::new(env!("CARGO_BIN_EXE_filter-worker"), Vec::new())
}

fn rule(id: &str, pattern: &str) -> Rule {
    Rule {
        id: id.into(),
        pattern: pattern.into(),
        replacement: "X".into(),
        use_regex: true,
        enabled: true,
        case_sensitive: false,
    }
}

#[test]
fn filters_in_a_worker_process() {
    let mut runner = runner();
    runner.set_rules(vec![rule("a", r"secret\d+")]);
    let result = runner.filter("my secret42 and\nSECRET7 é").unwrap();
    assert_eq!(result.filtered, "my X and\nX é");
    assert_eq!(result.count, 2);
    assert_eq!(runner.filter("").unwrap().filtered, "");
}

#[test]
fn rule_updates_apply_to_the_next_text() {
    let mut runner = runner();
    runner.set_rules(vec![rule("a", "foo")]);
    assert_eq!(runner.filter("foo bar").unwrap().filtered, "X bar");
    runner.set_rules(vec![rule("b", "bar")]);
    assert_eq!(runner.filter("foo bar").unwrap().filtered, "foo X");
}

#[test]
fn a_catastrophic_pattern_times_out_and_the_runner_recovers() {
    let mut runner = runner().with_base_timeout(Duration::from_millis(300));
    runner.set_rules(vec![rule("ok", "foo"), rule("evil", "(a+)+$")]);
    let started = Instant::now();
    let error = runner.filter(&format!("{}!", "a".repeat(60))).unwrap_err();
    let rule_id = Some("evil".to_owned());
    assert_eq!(error, FilterError::Timeout { rule_id });
    assert!(started.elapsed() < Duration::from_secs(3));

    // The next text gets a new worker, with the same rules
    assert_eq!(runner.filter("foo").unwrap().filtered, "X");
}

#[test]
fn a_missing_worker_is_an_error_not_an_unfiltered_text() {
    let mut runner = FilterRunner::new("/nonexistent/filter-worker", Vec::new());
    runner.set_rules(vec![rule("a", "foo")]);
    assert!(matches!(runner.filter("foo"), Err(FilterError::Worker(_))));
}
