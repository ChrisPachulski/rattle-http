//! Media types, as the `mime` crate reads them.

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn is_quoted_byte(b: u8) -> bool {
    b > 31 && b != 127
}

/// Whether `text` is a list of parameters: what follows the semicolon after a type.
fn are_parameters(text: &[u8]) -> bool {
    let mut at = 0usize;
    loop {
        while at < text.len() && text[at] == b' ' {
            at += 1;
        }
        if at == text.len() {
            return true;
        }
        let name = at;
        while at < text.len() && is_token_byte(text[at]) {
            at += 1;
        }
        if at == name || at == text.len() || text[at] != b'=' {
            return false;
        }
        at += 1;
        if at < text.len() && text[at] == b'"' {
            // The first byte may be a quote itself, as in `""a"`.
            let value = at + 1;
            at = value;
            while at < text.len() && is_quoted_byte(text[at]) && (text[at] != b'"' || at == value) {
                at += 1;
            }
            if at == text.len() || text[at] != b'"' {
                return false;
            }
            at += 1;
            while at < text.len() && text[at] == b' ' {
                at += 1;
            }
        } else {
            let value = at;
            while at < text.len() && is_token_byte(text[at]) {
                at += 1;
            }
            if at < text.len() && at == value {
                return false;
            }
        }
        if at == text.len() {
            return true;
        }
        if text[at] != b';' {
            return false;
        }
        at += 1;
    }
}

/// Whether this is a well-formed media type of JSON: `application/json` or `application/x+json`.
pub(crate) fn is_json(text: &str) -> bool {
    let Some((kind, rest)) = text.split_once('/') else {
        return false;
    };
    let rest = rest.as_bytes();
    let end = rest
        .iter()
        .position(|b| !is_token_byte(*b))
        .unwrap_or(rest.len());
    if end == 0 {
        // A semicolon here is part of no valid type.
        return false;
    }
    if end < rest.len() && (rest[end] != b';' || !are_parameters(&rest[end + 1..])) {
        return false;
    }
    let name = &rest[..end];
    // A plus sign in front begins no suffix.
    let (subtype, suffix) = match name[1..].iter().rposition(|b| *b == b'+') {
        Some(at) => (&name[..at + 1], &name[at + 2..]),
        None => (name, &name[..0]),
    };
    kind.eq_ignore_ascii_case("application")
        && (subtype.eq_ignore_ascii_case(b"json") || suffix.eq_ignore_ascii_case(b"json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_of_json() {
        for text in [
            "application/json",
            "Application/JSON; charset=utf-8",
            "application/vnd.api+json",
            "application/a+b+json;",
            "application/json+x",
            "application/json;  a=\"b;c\" ; d=e",
        ] {
            assert!(is_json(text), "{text}");
        }
        for text in [
            "",
            "json",
            "text/json",
            "application/json2",
            "application/json ",
            "application/json; charset",
            "application/json; a=\"b",
            "application/+json",
            "application/;json",
        ] {
            assert!(!is_json(text), "{text}");
        }
    }
}
