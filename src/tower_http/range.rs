//! The `range` header, as `http-range-header` reads it.

/// What a request asks for of a file.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Wanted {
    /// The first and the last byte.
    Part(u64, u64),
    /// Two parts or more.
    Many,
    /// No such part, or a malformed header.
    Unsatisfiable,
}

enum Range {
    FromTo(u64, Option<u64>),
    Last(u64),
}

/// No sign, and no zero in front.
fn number(text: &str) -> Option<u64> {
    if text.starts_with('+') || (text.len() != 1 && text.starts_with('0')) {
        return None;
    }
    text.parse::<u64>().ok()
}

fn parse_one(text: &str) -> Option<Range> {
    let blanks = text.chars().filter(|c| c.is_whitespace()).count();
    if text.ends_with(char::is_whitespace) || blanks > 1 {
        return None;
    }
    let (start, end) = text.trim().split_once('-')?;
    if start.is_empty() {
        let count = number(end)?;
        return if count == 0 {
            None
        } else {
            Some(Range::Last(count))
        };
    }
    let start = number(start)?;
    if end.is_empty() {
        return Some(Range::FromTo(start, None));
    }
    Some(Range::FromTo(start, Some(number(end)?)))
}

pub(super) fn parse_range(header: &str, size: u64) -> Wanted {
    let Some(ranges) = header.strip_prefix("bytes=") else {
        return Wanted::Unsatisfiable;
    };
    if ranges.starts_with(char::is_whitespace) {
        return Wanted::Unsatisfiable;
    }
    let ranges: Option<Vec<Range>> = ranges.split(',').map(parse_one).collect();
    let Some(ranges) = ranges else {
        return Wanted::Unsatisfiable;
    };
    if ranges.len() > 1 {
        return Wanted::Many;
    }
    let last = size.saturating_sub(1);
    let (start, end) = match ranges.first() {
        Some(Range::FromTo(start, Some(end))) => (*start, last.min(*end)),
        Some(Range::FromTo(start, None)) => (*start, last),
        Some(Range::Last(count)) if *count <= size => (size - count, last),
        _ => return Wanted::Unsatisfiable,
    };
    if start > end {
        Wanted::Unsatisfiable
    } else {
        Wanted::Part(start, end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_of_ten_bytes() {
        for (text, wanted) in [
            ("bytes=0-0", Wanted::Part(0, 0)),
            ("bytes=2-", Wanted::Part(2, 9)),
            ("bytes=-3", Wanted::Part(7, 9)),
            ("bytes=5-99", Wanted::Part(5, 9)),
            ("bytes=0-1, 3-4", Wanted::Many),
            ("bytes=10-", Wanted::Unsatisfiable),
            ("bytes=-11", Wanted::Unsatisfiable),
            ("bytes=3-2", Wanted::Unsatisfiable),
            ("bytes=01-2", Wanted::Unsatisfiable),
            ("bytes=1-2 ", Wanted::Unsatisfiable),
            ("bytes=-0", Wanted::Unsatisfiable),
            ("bytes=", Wanted::Unsatisfiable),
            ("items=1-2", Wanted::Unsatisfiable),
        ] {
            assert_eq!(parse_range(text, 10), wanted, "{text}");
        }
    }
}
