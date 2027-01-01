//! Applies the filters to a text.
//!
//! Patterns are JavaScript regular expressions (users wrote theirs for the
//! 1.x engine), run by `regress`, which implements the ECMAScript syntax and
//! semantics, lookbehind included. Texts are matched as UTF-16 code units like
//! JavaScript does, with a faster path for pure ASCII texts.

use regress::{Flags, Match, Regex};
use serde::{Deserialize, Serialize};

use crate::literal::{Finder, LiteralIndex, finder, required_literal};
use crate::replacement::{Part, parse_replacement};
use crate::syntax::{look_ahead_first, normalize, with_stand_ins};

/// Longest accepted pattern, in UTF-16 code units.
pub const PATTERN_LENGTH_LIMIT: usize = 2000;
/// Longest accepted replacement, in UTF-16 code units.
pub const REPLACEMENT_LENGTH_LIMIT: usize = 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub pattern: String,
    #[serde(default)]
    pub replacement: String,
    pub use_regex: bool,
    pub enabled: bool,
    #[serde(default)]
    pub case_sensitive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterDetail {
    pub id: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FilterResult {
    pub filtered: String,
    pub count: usize,
    pub details: Vec<FilterDetail>,
}

/// Why a pattern is refused. Serialized as the error codes of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleError {
    PatternRequired,
    PatternTooLong,
    InvalidRegex,
    /// The pattern matches the empty string: the replacement would be
    /// inserted between every character of the clipboard.
    EmptyMatch,
}

struct CompiledRule {
    id: String,
    regex: Regex,
    required: Option<Finder>,
    parts: Vec<Part>,
    /// The pattern and the replacement only name ASCII characters: an ASCII
    /// text can be filtered as such.
    ascii: bool,
    ignore_case: bool,
}

#[derive(Default)]
pub struct RuleSet {
    rules: Vec<CompiledRule>,
    pub errors: Vec<(String, RuleError)>,
}

pub fn escape_regex(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if r".*+?^${}()|[]\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn build(source: &str, case_sensitive: bool) -> Result<(Regex, String), RuleError> {
    let pattern = normalize(source, !case_sensitive)?;
    let flags = Flags {
        icase: !case_sensitive,
        ..Flags::default()
    };
    let regex = Regex::with_flags(
        look_ahead_first(&pattern).as_deref().unwrap_or(&pattern),
        flags,
    )
    .map_err(|_| RuleError::InvalidRegex)?;
    Ok((regex, pattern))
}

struct CompiledPattern {
    source: String,
    regex: Regex,
    /// The regular expression only names ASCII characters. `regress` does not
    /// search the other ones in an ASCII text, even when they are optional.
    ascii: bool,
}

fn compile_pattern(
    pattern: &str,
    use_regex: bool,
    case_sensitive: bool,
) -> Result<CompiledPattern, RuleError> {
    if pattern.is_empty() {
        return Err(RuleError::PatternRequired);
    }
    if pattern.encode_utf16().count() > PATTERN_LENGTH_LIMIT {
        return Err(RuleError::PatternTooLong);
    }
    let source = if use_regex {
        pattern.to_owned()
    } else {
        escape_regex(pattern)
    };
    let (regex, normalized) = build(&source, case_sensitive)?;
    if use_regex && matches_empty(&regex).is_some() {
        return Err(RuleError::EmptyMatch);
    }
    Ok(CompiledPattern {
        source,
        regex,
        ascii: !normalized.contains("\\u"),
    })
}

pub fn validate_pattern(
    pattern: &str,
    use_regex: bool,
    case_sensitive: bool,
) -> Result<(), RuleError> {
    compile_pattern(pattern, use_regex, case_sensitive).map(|_| ())
}

/// What is wrong in a regular expression, in English.
pub fn explain_invalid_regex(pattern: &str) -> Option<String> {
    Regex::new(pattern).err().map(|error| error.text)
}

fn matches_empty(regex: &Regex) -> Option<Match> {
    regex.find_from_ucs2(&[], 0).next()
}

fn count_groups(source: &str) -> usize {
    // An alternation with the empty string always matches and exposes the
    // number of capture groups of the original expression.
    build(&format!("{source}|"), true)
        .ok()
        .and_then(|(regex, _)| matches_empty(&regex))
        .map_or(0, |m| m.captures.len())
}

/// The text being filtered.
enum Buffer {
    Ascii(String),
    Wide(Vec<u16>),
}

impl Buffer {
    fn new(text: &str) -> Self {
        if text.is_ascii() {
            Buffer::Ascii(text.to_owned())
        } else {
            Buffer::Wide(text.encode_utf16().collect())
        }
    }

    fn index(&self) -> LiteralIndex {
        match self {
            Buffer::Ascii(s) => LiteralIndex::new(s.bytes().map(u16::from)),
            Buffer::Wide(w) => LiteralIndex::new(w.iter().copied()),
        }
    }

    fn matches(&self, rule: &CompiledRule) -> Vec<Match> {
        match self {
            Buffer::Ascii(s) => rule.regex.find_iter_ascii(s).collect(),
            Buffer::Wide(w) => {
                let other = rule.ignore_case.then(|| with_stand_ins(w)).flatten();
                let text = other.as_deref().unwrap_or(w);
                rule.regex.find_from_ucs2(text, 0).collect()
            }
        }
    }

    fn widen(&mut self) {
        if let Buffer::Ascii(s) = self {
            *self = Buffer::Wide(s.encode_utf16().collect());
        }
    }

    fn into_string(self) -> String {
        match self {
            Buffer::Ascii(s) => s,
            Buffer::Wide(w) => String::from_utf16_lossy(&w),
        }
    }
}

/// Replaces the matches. Returns the new text and how many replacements
/// changed it: already masked text is not counted again.
fn replace<T: Copy + PartialEq>(
    text: &[T],
    matches: &[Match],
    parts: &[Part],
    push_text: impl Fn(&mut Vec<T>, &str),
) -> (Vec<T>, usize) {
    let mut out = Vec::with_capacity(text.len());
    let mut last = 0;
    let mut count = 0;
    for m in matches {
        let range = m.range();
        out.extend_from_slice(&text[last..range.start]);
        last = range.end;
        if range.is_empty() {
            continue;
        }
        let from = out.len();
        for part in parts {
            let group = match part {
                Part::Text(t) => {
                    push_text(&mut out, t);
                    continue;
                }
                Part::Match => Some(range.clone()),
                Part::Before => Some(0..range.start),
                Part::After => Some(range.end..text.len()),
                Part::Group(i) => m.group(*i),
                Part::Named(name) => m.named_group(name),
            };
            if let Some(g) = group {
                out.extend_from_slice(&text[g]);
            }
        }
        if out[from..] != text[range] {
            count += 1;
        }
    }
    out.extend_from_slice(&text[last..]);
    (out, count)
}

impl RuleSet {
    /// Compiles the enabled rules. Invalid ones are skipped and reported.
    pub fn compile(rules: &[Rule]) -> Self {
        let mut set = RuleSet::default();
        for rule in rules.iter().filter(|r| r.enabled) {
            let compiled = match compile_pattern(&rule.pattern, rule.use_regex, rule.case_sensitive)
            {
                Ok(compiled) => compiled,
                Err(error) => {
                    set.errors.push((rule.id.clone(), error));
                    continue;
                }
            };
            // Literal filters always use their replacement verbatim
            let parts = if rule.use_regex && rule.replacement.contains('$') {
                parse_replacement(&rule.replacement, count_groups(&compiled.source))
            } else {
                vec![Part::Text(rule.replacement.clone())]
            };
            set.rules.push(CompiledRule {
                id: rule.id.clone(),
                required: required_literal(&compiled.source).map(|l| finder(&l)),
                ascii: rule.replacement.is_ascii() && compiled.ascii,
                regex: compiled.regex,
                ignore_case: !rule.case_sensitive,
                parts,
            });
        }
        set
    }

    pub fn rule_id(&self, index: usize) -> Option<&str> {
        self.rules.get(index).map(|r| r.id.as_str())
    }

    pub fn apply(&self, text: &str) -> FilterResult {
        self.apply_with(text, |_| ())
    }

    /// Applies every rule in order (each one sees the output of the previous
    /// ones). `on_rule` is called with the index of each rule before it runs.
    pub fn apply_with(&self, text: &str, mut on_rule: impl FnMut(usize)) -> FilterResult {
        let mut buffer = Buffer::new(text);
        let mut literals = buffer.index();
        let mut result = FilterResult::default();
        for (index, rule) in self.rules.iter().enumerate() {
            if let Some(literal) = &rule.required
                && !literals.contains(literal)
            {
                continue;
            }
            on_rule(index);
            if !rule.ascii {
                buffer.widen();
            }
            let matches = buffer.matches(rule);
            if matches.is_empty() {
                continue;
            }
            let (next, count) = match &buffer {
                Buffer::Ascii(s) => {
                    let (bytes, count) = replace(s.as_bytes(), &matches, &rule.parts, |out, t| {
                        out.extend_from_slice(t.as_bytes())
                    });
                    let text = String::from_utf8(bytes).expect("ASCII text and replacement");
                    (Buffer::Ascii(text), count)
                }
                Buffer::Wide(w) => {
                    let (units, count) = replace(w, &matches, &rule.parts, |out, t| {
                        out.extend(t.encode_utf16())
                    });
                    (Buffer::Wide(units), count)
                }
            };
            if count > 0 {
                buffer = next;
                literals = buffer.index();
                result.count += count;
                result.details.push(FilterDetail {
                    id: rule.id.clone(),
                    count,
                });
            }
        }
        result.filtered = buffer.into_string();
        result
    }
}
