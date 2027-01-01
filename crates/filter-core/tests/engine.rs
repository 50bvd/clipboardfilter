use std::collections::HashSet;

use filter_core::{
    FilterDetail, FilterResult, Rule, RuleError, RuleSet, default_filters, explain_invalid_regex,
    in_match_order, required_literal, validate_pattern,
};

const NORMAL_TEXT: &str = include_str!("normal-text.txt");

fn rule(pattern: &str, replacement: &str) -> Rule {
    Rule {
        id: "r".into(),
        pattern: pattern.into(),
        replacement: replacement.into(),
        use_regex: true,
        enabled: true,
        case_sensitive: false,
    }
}

fn filter(rule: Rule, text: &str) -> FilterResult {
    RuleSet::compile(&[rule]).apply(text)
}

/// The default filters in the order of the app.
fn defaults(all_enabled: bool) -> RuleSet {
    let mut filters = default_filters();
    in_match_order(&mut filters, |f| Some(&f.description_key));
    let mut rules: Vec<Rule> = filters.iter().map(|f| f.rule()).collect();
    if all_enabled {
        rules.iter_mut().for_each(|r| r.enabled = true);
    }
    let set = RuleSet::compile(&rules);
    assert_eq!(set.errors, []);
    set
}

fn ids(result: &FilterResult) -> Vec<&str> {
    result.details.iter().map(|d| d.id.as_str()).collect()
}

#[test]
fn default_filters_are_valid_and_unique() {
    let filters = default_filters();
    assert_eq!(filters.len(), 112);
    let keys: HashSet<_> = filters.iter().map(|f| &f.description_key).collect();
    assert_eq!(keys.len(), 112);
    defaults(true);
}

#[test]
fn normal_text_is_left_alone() {
    let result = defaults(false).apply(NORMAL_TEXT);
    assert_eq!(result.details, []);
    assert_eq!(result.filtered, NORMAL_TEXT);
}

#[test]
fn specific_filters_win_over_broad_ones() {
    let set = defaults(true);
    let card = "4111".repeat(4);
    assert_eq!(set.apply(&card).filtered, "****-****-****-XXXX");
    let hash = "a1".repeat(16);
    assert_eq!(ids(&set.apply(&hash)), ["filters.system.md5Hash"]);
    let url = concat!("postgres", "://admin:pw@db.internal:5432/app");
    assert_eq!(set.apply(url).filtered, "postgresql://***REDACTED***");
    let bic = "Code BIC : DEUTDEFF";
    assert_eq!(ids(&set.apply(bic)), ["filters.finance.swift"]);
}

#[test]
fn real_formats_are_masked() {
    let samples = [
        (
            concat!(
                "OPENAI_API_KEY=",
                "sk-",
                "proj-",
                "abcdefghijklmnopqrstuvwxyz0123456789ABCD"
            ),
            "abcdefgh",
        ),
        (
            concat!("export AWS_ACCESS_KEY_ID=", "AK", "IA", "IOSFODNN7EXAMPLE"),
            "IOSFODNN7",
        ),
        (
            concat!(
                "github: ",
                "gh",
                "p_",
                "abcdefghijklmnopqrstuvwxyz0123456789AB"
            ),
            "abcdefgh",
        ),
        (
            concat!(
                "db: ",
                "postgres",
                "://",
                "admin:hun",
                "ter2@db.internal:5432/app"
            ),
            "hunter2",
        ),
        ("Contact: jane.doe@example.com", "jane.doe"),
        ("Card 4111111111111111 exp 12/29", "4111111111111111"),
        ("BIC BNPAFRPPXXX", "BNPAFRPP"),
        ("SWIFT code: CRLYFRPP", "CRLYFRPP"),
        ("N° RPPS : 10001234567", "10001234567"),
        ("rocommunity public123 10.0.0.0/24", "public123"),
        ("community=s3cret", "s3cret"),
        (
            concat!("\"pass", "phrase\": \"Correct", "Horse9\""),
            "Horse9",
        ),
        ("set secret \"$9$abcDEF123\"", "abcDEF123"),
        (
            concat!("?sv=2022-11-02&se=2026-01-01&s", "ig=abcDEF%3D"),
            "abcDEF",
        ),
    ];
    let set = defaults(false);
    for (i, (text, hidden)) in samples.iter().enumerate() {
        assert!(!set.apply(text).filtered.contains(hidden), "sample {i}");
    }
    // Filtering twice changes nothing more
    let all = samples.map(|(text, _)| text).join("\n");
    for set in [defaults(false), defaults(true)] {
        let once = set.apply(&all).filtered;
        let twice = set.apply(&once);
        assert_eq!((twice.filtered, twice.count), (once, 0));
    }
}

#[test]
fn each_format_keeps_its_own_filter() {
    let set = defaults(false);
    let private_key = |body: &str| {
        let line = |name: &str| format!("-----{name} PRIVATE KEY-----");
        format!("{}\n{body}\n{}", line("BEGIN"), line("END"))
    };
    for (text, expected) in [
        // "passphrase=" contains "se=", which is also a part of Azure addresses
        (
            concat!("wpa_pass", "phrase=", "MonWifiDeTest").to_owned(),
            "wpa_passphrase: ***REDACTED***".to_owned(),
        ),
        (
            concat!("snmp-server community ", "TestCommunaute").to_owned(),
            "snmp-server community ***REDACTED***".to_owned(),
        ),
        (private_key("MIIEvQIBADANBg"), private_key("***REDACTED***")),
    ] {
        let result = set.apply(&text);
        assert_eq!((result.filtered, result.count), (expected, 1));
    }

    let set = defaults(true);
    for (text, id) in [
        (
            "7EcDhSYGxXyscszYEp35KHN8vvw3svAuLKTzXwCFLtV",
            "filters.finance.solana",
        ),
        ("FR7630006000011234567890189", "filters.finance.iban"),
    ] {
        assert_eq!(ids(&set.apply(text)), [id]);
    }
    // Numbers at the end of a line are not joined with the next line
    let lines = "UTR : 1234567890\n066 next line\nMatricule: 123456\n091 next line";
    assert_eq!(set.apply(lines).filtered.lines().count(), 4);
    let prose = "Budget : 1500 euros. Réseau / système. Réunion à 14h30, version 1.2.3.";
    assert_eq!(set.apply(prose).filtered, prose);
}

#[test]
fn a_wifi_key_is_masked_whole() {
    let key = format!("PSK:{}", "ab".repeat(32));
    assert_eq!(defaults(true).apply(&key).filtered, "PSK:***REDACTED***");
}

#[test]
fn already_masked_text_is_neither_changed_nor_counted() {
    let set = defaults(true);
    for f in default_filters() {
        let text = format!(" {} ", f.replacement);
        let result = set.apply(&text);
        assert_eq!((result.filtered, result.count), (text, 0));
    }
}

#[test]
fn details_report_counts_per_rule() {
    let named = |id: &str, pattern: &str, replacement: &str| Rule {
        id: id.into(),
        ..rule(pattern, replacement)
    };
    let set = RuleSet::compile(&[
        named("a", "foo", "X"),
        named("b", "ba[rz]", "Y"),
        named("c", "nope", "Z"),
    ]);
    let result = set.apply("foo bar baz FOO");
    assert_eq!(result.filtered, "X Y Y X");
    assert_eq!(result.count, 4);
    let detail = |id: &str, count| FilterDetail {
        id: id.into(),
        count,
    };
    assert_eq!(result.details, [detail("a", 2), detail("b", 2)]);
}

#[test]
fn replacement_templates() {
    for (pattern, replacement, text, expected) in [
        (
            r"(\w+)@(\w+)\.com",
            "$2 at $1",
            "mail bob@corp.com now",
            "mail corp at bob now",
        ),
        (
            r"(?<user>\w+)@(?<host>\w+)",
            "$<host>/$<user>",
            "bob@corp",
            "corp/bob",
        ),
        ("secret", "[$&]", "my secret", "my [secret]"),
        ("x", "$$", "axb", "a$b"),
        ("b", "<$`|$'>", "abc", "a<a|c>c"),
        ("(a)", "$2$1", "a", "$2a"),
        (
            "(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)",
            "$11-$1",
            "abcdefghijk",
            "k-a",
        ),
        ("a", "$", "a", "$"),
    ] {
        let result = filter(rule(pattern, replacement), text);
        assert_eq!(result.filtered, expected, "{pattern} / {replacement}");
    }
}

#[test]
fn literal_filters_are_escaped_and_ignore_the_case() {
    let literal = Rule {
        use_regex: false,
        ..rule("a.b(c)", "$&$1")
    };
    let result = filter(literal, "A.B(C) axb(c)");
    assert_eq!(result.filtered, "$&$1 axb(c)");
    assert_eq!(result.count, 1);
}

#[test]
fn case_sensitive_filters() {
    let sensitive = Rule {
        case_sensitive: true,
        ..rule("AKIA[0-9]{4}", "X")
    };
    assert_eq!(
        filter(sensitive, "AKIA1234 akia1234").filtered,
        "X akia1234"
    );
}

#[test]
fn texts_and_patterns_beyond_ascii() {
    let masked = |pattern, text| filter(rule(pattern, "é"), text).filtered;
    assert_eq!(masked("secret", "🔑 SECRET 🔑"), "🔑 é 🔑");
    assert_eq!(masked("café", "un CAFÉ"), "un é");
    assert_eq!(masked("🔑+", "a 🔑 b"), "a é b");
    // As in JavaScript, these are not s, i and k
    assert_eq!(masked("[a-z]{2}", "ſa ıb \u{212A}c"), "ſa ıb \u{212A}c");
    assert_eq!(masked("ſ", "s ſ"), "s é");
    assert_eq!(filter(rule("a", "$&"), "").filtered, "");
}

#[test]
fn invalid_patterns_are_refused() {
    let validate = |pattern: &str, use_regex| validate_pattern(pattern, use_regex, false);
    assert_eq!(validate("(", true), Err(RuleError::InvalidRegex));
    assert_eq!(validate(r"\b+a", true), Err(RuleError::InvalidRegex));
    assert_eq!(validate("a*", true), Err(RuleError::EmptyMatch));
    assert_eq!(validate("é?", true), Err(RuleError::EmptyMatch));
    assert_eq!(validate("", true), Err(RuleError::PatternRequired));
    let long = "x".repeat(5000);
    assert_eq!(validate(&long, false), Err(RuleError::PatternTooLong));
    assert_eq!(validate("a*", false), Ok(()));
}

#[test]
fn invalid_or_disabled_rules_are_skipped() {
    let disabled = Rule {
        enabled: false,
        ..rule("a", "X")
    };
    let set = RuleSet::compile(&[rule("(", "X"), disabled, rule("b", "Y")]);
    assert_eq!(set.errors, [("r".to_owned(), RuleError::InvalidRegex)]);
    assert_eq!(set.apply("ab").filtered, "aY");
}

#[test]
fn required_literals() {
    for (source, expected) in [
        ("sk-ant-[a-z]{90,}", Some("sk-ant-")),
        (r"[a-z0-9._%+-]+@[a-z.-]+\.[a-z]{2,}", Some("@")),
        (r"https://discord(?:app)?\.com/api", Some("https://discord")),
        ("abc|def", None),
        ("(?:abc|def)ghi", Some("ghi")),
        ("ab?c", Some("a")),
        ("ab*cd", Some("cd")),
        ("ab{0,2}cd", Some("cd")),
        ("x+yz", Some("yz")),
        (r"\u0041BC", Some("BC")),
        (r"\x41BC", Some("BC")),
        (r"(a)\1234", None),
        (r"(?<n>a)\k<n>zz", Some("zz")),
        (r"\012abc", Some("abc")),
        ("a{b", None),
        ("€uro", Some("uro")),
        ("[a-z]{32}", None),
    ] {
        assert_eq!(required_literal(source).as_deref(), expected, "{source}");
    }
}

#[test]
fn lazy_repetitions() {
    for (pattern, text, expected) in [
        ("<.+?>", "<a><b>", "**"),
        ("<.*?>", "<><b>", "**"),
        (r"<[\s\S]{2,}?>", "<a><b> <\n>>", "* *"),
        (r"a\w{1,3}?b", "abb a12345b", "* a12345b"),
        ("a.??b", "ab axb", "* *"),
        ("(<[^>]+?>)+", "<a><b>c", "*c"),
    ] {
        assert_eq!(
            filter(rule(pattern, "*"), text).filtered,
            expected,
            "{pattern}"
        );
    }
}

/// Neither many keys nor an unfinished one take more than a moment.
#[test]
fn private_keys_in_a_large_text() {
    let set = defaults(true);
    let part = |name: &str| format!("-----{name} PRIVATE KEY-----");
    let begin = part("BEGIN");
    let key = format!("{begin}\n{}\n{}\n", "A".repeat(300), part("END"));
    let started = std::time::Instant::now();
    assert_eq!(set.apply(&key.repeat(3000)).count, 3000);
    set.apply(&format!("{begin}\n{}", "A b ".repeat(20_000)));
    assert!(started.elapsed().as_secs() < 30);
}

#[test]
fn an_invalid_pattern_is_explained() {
    for pattern in [
        "(a",
        "a)",
        "[a",
        "a{2,1}",
        "*",
        "(?<n>a)(?<n>b)",
        r"\k<n>(?<m>)",
    ] {
        assert_eq!(
            validate_pattern(pattern, true, false),
            Err(RuleError::InvalidRegex)
        );
        let text = explain_invalid_regex(pattern);
        assert!(text.is_some_and(|t| !t.is_empty()), "{pattern}");
    }
    assert_eq!(explain_invalid_regex("(a)"), None);
}

#[test]
fn card_numbers_with_or_without_separators() {
    let set = defaults(false);
    let part = |i: usize, size: usize| "4111111111111111"[i..i + size].to_owned();
    let groups = |separator: &str| [0, 4, 8, 12].map(|i| part(i, 4)).join(separator);
    for text in [
        groups(""),
        groups(" "),
        groups("-"),
        format!("{} 12/29 123", groups(" ")),
        "3782 822463 10005".to_owned(),
        "2223 0031 2200 3222".to_owned(),
    ] {
        let result = set.apply(&text);
        assert!(result.filtered.starts_with("****-****-****-XXXX"), "{text}");
        assert_eq!(result.count, 1);
    }
    // Not the middle of an IBAN, nor of a longer number
    for text in ["DE89 4704 0044 0532 0130 00", "4111 1111-1111 1111"] {
        assert_eq!(set.apply(text).filtered, text);
    }
}
