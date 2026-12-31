//! Differences between `regress` and JavaScript regular expressions without
//! the `u` flag (the ones of the 1.x versions).
//!
//! JavaScript reads both the pattern and the text as UTF-16 code units, so
//! this module does as well.

use std::fmt::Write;

use crate::engine::RuleError;

/// U+0131 (dotless i), U+017F (long s) and U+212A (kelvin sign): when the case
/// is ignored, `regress` makes them equal to `i`, `s` and `k`, JavaScript does
/// not. They are replaced in the pattern and in the text by private use
/// characters, which are neither letters, digits nor spaces either.
const STAND_INS: [(u16, u16); 3] = [(0x0131, 0xE131), (0x017F, 0xE17F), (0x212A, 0xE12A)];

fn stand_in(unit: u16) -> Option<u16> {
    let (_, other) = STAND_INS.iter().find(|(folded, _)| *folded == unit)?;
    Some(*other)
}

/// The text to search for a pattern that ignores the case (offsets are the
/// same), or `None` when it is the text itself.
pub fn with_stand_ins(text: &[u16]) -> Option<Vec<u16>> {
    if !text.iter().any(|&u| stand_in(u).is_some()) {
        return None;
    }
    Some(text.iter().map(|&u| stand_in(u).unwrap_or(u)).collect())
}

/// Rewrites a pattern so that `regress` reads it like JavaScript, and refuses
/// the patterns that only `regress` accepts. The result is ASCII when the
/// pattern is, and other characters are written `\uXXXX`.
pub fn normalize(source: &str, ignore_case: bool) -> Result<String, RuleError> {
    let mut parser = Parser {
        source: source.encode_utf16().collect(),
        at: 0,
        ignore_case,
        out: String::with_capacity(source.len()),
    };
    parser.pattern()?;
    Ok(parser.out)
}

/// One member of a character class, or one character outside of a class.
enum Atom {
    /// A character, with how to write it
    Unit(u16, String),
    /// `\w`, `\S`…
    Set(char),
}

struct Parser {
    source: Vec<u16>,
    at: usize,
    ignore_case: bool,
    out: String,
}

fn escaped(unit: u16) -> String {
    format!("\\u{unit:04X}")
}

fn is_surrogate(unit: u16) -> bool {
    (0xD800..0xE000).contains(&unit)
}

impl Parser {
    fn peek(&self) -> Option<char> {
        let unit = *self.source.get(self.at)?;
        Some(char::from_u32(unit.into()).unwrap_or(char::REPLACEMENT_CHARACTER))
    }

    fn hex(&self, len: usize) -> Option<u16> {
        let digits = self.source.get(self.at..self.at + len)?;
        digits.iter().try_fold(0, |n, &d| {
            let digit = char::from_u32(d.into())?.to_digit(16)?;
            Some(n * 16 + digit as u16)
        })
    }

    fn atom(&mut self, in_class: bool) -> Option<Atom> {
        let unit = *self.source.get(self.at)?;
        self.at += 1;
        if unit != u16::from(b'\\') {
            return Some(self.plain(unit, in_class));
        }
        let Some(e) = self.peek() else {
            return Some(Atom::Unit(unit, "\\".into()));
        };
        self.at += 1;
        Some(match e {
            'd' | 'D' | 's' | 'S' | 'w' | 'W' => Atom::Set(e),
            'u' | 'x' => {
                let len = if e == 'u' { 4 } else { 2 };
                match self.hex(len) {
                    Some(value) => {
                        self.at += len;
                        let value = if in_class {
                            value
                        } else {
                            self.substitute(value)
                        };
                        Atom::Unit(value, escaped(value))
                    }
                    // `\u{62}` is the letter u, 62 times
                    None => Atom::Unit(e as u16, e.into()),
                }
            }
            'b' if in_class => Atom::Unit(8, "\\b".into()),
            _ if e.is_ascii() => Atom::Unit(e as u16, format!("\\{e}")),
            _ => self.plain(self.source[self.at - 1], in_class),
        })
    }

    fn plain(&self, unit: u16, in_class: bool) -> Atom {
        // In a class it may be the bound of a range: see `range`
        let unit = if in_class {
            unit
        } else {
            self.substitute(unit)
        };
        match char::from_u32(unit.into()) {
            Some(c) if c.is_ascii() => Atom::Unit(unit, c.into()),
            _ => Atom::Unit(unit, escaped(unit)),
        }
    }

    fn substitute(&self, unit: u16) -> u16 {
        stand_in(unit).filter(|_| self.ignore_case).unwrap_or(unit)
    }

    fn pattern(&mut self) -> Result<(), RuleError> {
        while let Some(c) = self.peek() {
            let written = self.out.len();
            if c == '[' {
                self.class();
                self.lazy_repetition(written);
                continue;
            }
            let start = self.at;
            match self.atom(false) {
                Some(Atom::Set(set)) => {
                    let _ = write!(self.out, "\\{set}");
                    self.lazy_repetition(written);
                }
                Some(Atom::Unit(..)) if c == '.' => {
                    self.out.push('.');
                    self.lazy_repetition(written);
                }
                // `regress` would join the two halves of a character
                Some(Atom::Unit(unit, text)) if is_surrogate(unit) => {
                    let _ = write!(self.out, "(?:{text})");
                }
                Some(Atom::Unit(_, text)) => self.out.push_str(&text),
                None => {}
            }
            // `\b+`: nothing to repeat
            let is_boundary = c == '\\' && matches!(self.source.get(start + 1), Some(0x42 | 0x62));
            if is_boundary && self.at_quantifier() {
                return Err(RuleError::InvalidRegex);
            }
        }
        Ok(())
    }

    /// For `[^]+?`, `regress` first looks for the longest repetition, up to
    /// the end of the text, at every match. It does not when what is
    /// repeated is more than one character, assertion included.
    fn lazy_repetition(&mut self, written: usize) {
        let rest: String = self.source[self.at..]
            .iter()
            .take(24)
            .map(|&u| char::from_u32(u.into()).unwrap_or(' '))
            .collect();
        let end = match rest.chars().next() {
            Some('*' | '+') => 1,
            Some('{') => rest.find('}').map_or(0, |end| end + 1),
            _ => 0,
        };
        if end > 0 && rest[end..].starts_with('?') && self.at_quantifier() {
            let repeated = self.out.split_off(written);
            let _ = write!(self.out, "(?:(?={repeated}){repeated})");
        }
    }

    fn at_quantifier(&self) -> bool {
        match self.peek() {
            Some('*' | '+' | '?') => true,
            Some('{') => {
                let rest = String::from_utf16_lossy(&self.source[self.at..]);
                let rest: Vec<char> = rest.chars().collect();
                crate::literal::braces(&rest, 0).is_some()
            }
            _ => false,
        }
    }

    fn class(&mut self) {
        self.at += 1;
        self.out.push('[');
        if self.peek() == Some('^') {
            self.at += 1;
            self.out.push('^');
        }
        let mut surrogates = Vec::new();
        while self.peek().is_some_and(|c| c != ']') {
            let (first, text) = match self.atom(true) {
                Some(Atom::Unit(unit, text)) => (unit, text),
                Some(Atom::Set('W')) if self.ignore_case => {
                    // It contains the characters that `regress` folds
                    for (a, b) in [(0, 47), (58, 64), (91, 94), (96, 96), (123, 0xFFFF)] {
                        self.range(a, &escaped(a), b);
                    }
                    continue;
                }
                Some(Atom::Set(set)) => {
                    let _ = write!(self.out, "\\{set}");
                    continue;
                }
                None => break,
            };
            // A range, unless the dash ends the class or precedes a set
            let after_first = self.at;
            if self.peek() == Some('-') {
                self.at += 1;
                if self.peek().is_some_and(|c| c != ']')
                    && let Some(Atom::Unit(last, _)) = self.atom(true)
                {
                    self.range(first, &text, last);
                    continue;
                }
                self.at = after_first;
            }
            if is_surrogate(first) {
                surrogates.push(first);
            } else if self.substitute(first) != first {
                self.out.push_str(&escaped(self.substitute(first)));
            } else {
                self.out.push_str(&text);
            }
        }
        // Second halves first: `regress` would join a first half and a second
        surrogates.sort_unstable_by(|a, b| b.cmp(a));
        for unit in surrogates {
            self.out.push_str(&escaped(unit));
        }
        if self.peek() == Some(']') {
            self.at += 1;
            self.out.push(']');
        }
    }

    /// Writes a range without the characters that have a stand-in, and with
    /// their stand-ins.
    fn range(&mut self, first: u16, first_text: &str, last: u16) {
        let (mut from, mut from_text) = (first, first_text.to_owned());
        if self.ignore_case {
            for (folded, other) in STAND_INS {
                if !(from..=last).contains(&folded) {
                    continue;
                }
                if from < folded {
                    let _ = write!(self.out, "{from_text}-{}", escaped(folded - 1));
                }
                self.out.push_str(&escaped(other));
                from = folded + 1;
                from_text = escaped(from);
            }
            if from > last && first <= last {
                return;
            }
        }
        let _ = write!(self.out, "{from_text}-{}", escaped(last));
    }
}

/// Checks what follows before the assertions that start a pattern:
/// `(?<=A)B` becomes `(?=B)(?<=A)B`, which matches the same texts but does not
/// look back from every position. `None` when there is nothing to gain or when
/// it could change the meaning.
pub fn look_ahead_first(pattern: &str) -> Option<String> {
    const ASSERTIONS: [&str; 4] = ["(?<=", "(?<!", "(?=", "(?!"];
    let chars: Vec<char> = pattern.chars().collect();
    let mut rest = pattern.to_owned();
    let mut start = 0;
    while ASSERTIONS.iter().any(|a| rest.starts_with(a)) {
        start = crate::literal::group_end(&chars, start);
        rest = chars.get(start..)?.iter().collect();
    }
    if start == 0 || rest.is_empty() || rest.starts_with(['*', '+', '?', '{']) {
        return None;
    }
    // Groups would be numbered twice, and references read too early
    let has_captures = rest
        .replace("(?:", "")
        .replace("(?=", "")
        .replace("(?!", "")
        .contains('(');
    let bytes = pattern.as_bytes();
    let has_references = bytes
        .windows(2)
        .any(|w| w[0] == b'\\' && (w[1].is_ascii_digit() || w[1] == b'k'));
    if has_captures || has_references || crate::literal::has_top_level_alternation(&chars) {
        return None;
    }
    Some(format!("(?={rest}){pattern}"))
}
