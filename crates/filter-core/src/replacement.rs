//! `String.prototype.replace()` replacement templates (`$1`, `$<name>`, `$&`…).

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Match,
    Before,
    After,
    Group(usize),
    Named(String),
}

pub fn parse_replacement(template: &str, group_count: usize) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut rest = template;

    while let Some(at) = rest.find('$') {
        text.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (part, used) = match after.as_bytes().first() {
            Some(b'$') => {
                text.push('$');
                rest = &after[1..];
                continue;
            }
            Some(b'&') => (Some(Part::Match), 1),
            Some(b'`') => (Some(Part::Before), 1),
            Some(b'\'') => (Some(Part::After), 1),
            Some(b'<') => match after.find('>') {
                Some(end) => (Some(Part::Named(after[1..end].to_owned())), end + 1),
                None => (None, 0),
            },
            Some(b'0'..=b'9') => group_reference(after.as_bytes(), group_count),
            _ => (None, 0),
        };
        match part {
            Some(part) => {
                if !text.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                }
                parts.push(part);
            }
            None => text.push('$'),
        }
        rest = &after[used..];
    }
    text.push_str(rest);
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    parts
}

/// `$nn` when that group exists, otherwise `$n`, otherwise plain text.
fn group_reference(digits: &[u8], group_count: usize) -> (Option<Part>, usize) {
    let one = usize::from(digits[0] - b'0');
    if let Some(second) = digits.get(1).filter(|d| d.is_ascii_digit()) {
        let two = one * 10 + usize::from(second - b'0');
        if (1..=group_count).contains(&two) {
            return (Some(Part::Group(two)), 2);
        }
    }
    if (1..=group_count).contains(&one) {
        return (Some(Part::Group(one)), 1);
    }
    (None, 0)
}
