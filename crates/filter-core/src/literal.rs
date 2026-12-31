//! Fast pre-check: most patterns contain a literal that every match must
//! contain ("AKIA", "://"…). When the text does not have it, the regular
//! expression is not run at all.

const SYNTAX: &str = "^$.*+?{}|)]";

/// Longest ASCII literal (original case) that every match of `source` must
/// contain. Only the top level of the pattern is analysed and any doubt ends
/// the current literal: if it is absent from the text, nothing can match.
pub fn required_literal(source: &str) -> Option<String> {
    let s: Vec<char> = source.chars().collect();
    let at = |i: usize| s.get(i).copied();
    if has_top_level_alternation(&s) {
        return None;
    }

    let mut runs: Vec<String> = Vec::new();
    let mut run = String::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let mut literal = None;
        let mut next = i + 1;
        match c {
            '\\' => {
                let e = at(i + 1)?;
                next = i + 2;
                match e {
                    '0'..='9' => {
                        // Back reference or legacy octal
                        while at(next).is_some_and(|d| d.is_ascii_digit()) {
                            next += 1;
                        }
                    }
                    'x' => next += 2,
                    'c' => next += 1,
                    'u' if at(next) == Some('{') => next = find(&s, '}', next)? + 1,
                    'u' => next += 4,
                    'k' if at(next) == Some('<') => next = find(&s, '>', next)? + 1,
                    'p' | 'P' if at(next) == Some('{') => next = find(&s, '}', next)? + 1,
                    e if e.is_ascii_alphabetic() => {}
                    e => literal = Some(e),
                }
                if next > s.len() {
                    return None;
                }
            }
            '[' => next = class_end(&s, i),
            '(' => next = group_end(&s, i),
            c if !SYNTAX.contains(c) => literal = Some(c),
            _ => {}
        }

        // Quantifier applied to this token?
        let mut optional = false;
        let mut repeated = false;
        match at(next) {
            Some('*' | '?') => {
                optional = true;
                next += 1;
            }
            Some('+') => {
                repeated = true;
                next += 1;
            }
            Some('{') => {
                // An ambiguous literal brace: give up
                let (min_is_zero, end) = braces(&s, next)?;
                optional = min_is_zero;
                repeated = !optional;
                next = end;
            }
            _ => {}
        }
        if (optional || repeated) && at(next) == Some('?') {
            next += 1; // lazy
        }

        match literal.filter(|l| l.is_ascii() && !optional) {
            Some(l) if repeated => {
                runs.push(std::mem::take(&mut run));
                runs.push(l.to_string());
            }
            Some(l) => run.push(l),
            None => runs.push(std::mem::take(&mut run)),
        }
        i = next;
    }
    runs.push(run);

    // The first of the longest ones
    runs.into_iter()
        .filter(|r| !r.is_empty())
        .reduce(|best, r| if r.len() > best.len() { r } else { best })
}

fn find(s: &[char], c: char, from: usize) -> Option<usize> {
    s[from..].iter().position(|&x| x == c).map(|p| from + p)
}

pub(crate) fn has_top_level_alternation(s: &[char]) -> bool {
    let mut depth = 0;
    let mut in_class = false;
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            '\\' => i += 1,
            ']' if in_class => in_class = false,
            _ if in_class => {}
            '[' => in_class = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            '|' if depth == 0 => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// Index after the character class starting at `start`.
fn class_end(s: &[char], start: usize) -> usize {
    let mut i = start + 1;
    while i < s.len() && s[i] != ']' {
        i += if s[i] == '\\' { 2 } else { 1 };
    }
    i + 1
}

/// Index after the group starting at `start`.
pub(crate) fn group_end(s: &[char], start: usize) -> usize {
    let mut depth = 1;
    let mut i = start + 1;
    while i < s.len() && depth > 0 {
        match s[i] {
            '\\' => i += 1,
            '[' => {
                i = class_end(s, i);
                continue;
            }
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    i
}

/// Parses `{n}`, `{n,}` or `{n,m}`: whether n is zero, and the index after it.
pub(crate) fn braces(s: &[char], start: usize) -> Option<(bool, usize)> {
    let end = find(s, '}', start)?;
    let body: String = s[start + 1..end].iter().collect();
    let (min, max) = body.split_once(',').unwrap_or((&body, ""));
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    if min.is_empty() || !digits(min) || !digits(max) {
        return None;
    }
    Some((min.bytes().all(|b| b == b'0'), end + 1))
}

/// Searches literals in a text, whatever their case.
pub struct LiteralIndex(Vec<u8>);

impl LiteralIndex {
    /// Units that are not ASCII are never part of a required literal.
    pub fn new(text: impl Iterator<Item = u16>) -> Self {
        LiteralIndex(
            text.map(|unit| match u8::try_from(unit) {
                Ok(byte) if byte.is_ascii() => byte.to_ascii_lowercase(),
                _ => 0xFF,
            })
            .collect(),
        )
    }

    pub fn contains(&self, literal: &Finder) -> bool {
        literal.find(&self.0).is_some()
    }
}

pub type Finder = memchr::memmem::Finder<'static>;

pub fn finder(literal: &str) -> Finder {
    memchr::memmem::Finder::new(&literal.to_ascii_lowercase()).into_owned()
}
