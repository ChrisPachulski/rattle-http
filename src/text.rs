//! Percent-encoding and the parameters of queries and forms.

use rattle_json::{TextPair, Value};

fn hex(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

/// A percent sign without two digits stays as it is.
pub(crate) fn percent_decode(text: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let mut i = 0usize;
    while i < text.len() {
        if text[i] == b'%' && i + 2 < text.len() {
            if let (Some(high), Some(low)) = (hex(text[i + 1]), hex(text[i + 2])) {
                out.push(high * 16 + low);
                i += 3;
                continue;
            }
        }
        out.push(text[i]);
        i += 1;
    }
    out
}

/// None if that is no UTF-8.
pub(crate) fn percent_decode_text(text: &str) -> Option<String> {
    String::from_utf8(percent_decode(text.as_bytes())).ok()
}

fn decode_form_text(text: &[u8]) -> String {
    let spaced: Vec<u8> = text
        .iter()
        .map(|b| if *b == b'+' { b' ' } else { *b })
        .collect();
    let bytes = percent_decode(spaced.as_slice());
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

/// The names and values of `a=1&b=2`.
pub(crate) fn parse_form(text: &[u8]) -> Vec<TextPair> {
    let mut pairs: Vec<TextPair> = Vec::new();
    for part in text.split(|b| *b == b'&') {
        if part.is_empty() {
            continue;
        }
        let (name, value) = match part.iter().position(|b| *b == b'=') {
            Some(at) => (&part[..at], &part[at + 1..]),
            None => (part, &part[..0]),
        };
        pairs.push((
            Value::String(decode_form_text(name)),
            Value::String(decode_form_text(value)),
        ));
    }
    pairs
}

/// Writes one name and value for a form.
fn encode_form_text(text: &str, out: &mut String) {
    for b in text.bytes() {
        match b {
            b'*' | b'-' | b'.' | b'_' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(format!("%{:02X}", b).as_str()),
        }
    }
}

/// An object, or an array of pairs, as a form. Members that are null are left out.
pub(crate) fn write_form(value: &Value) -> Result<String, &'static str> {
    let mut out = String::new();
    match value {
        Value::Object(map) => {
            for (name, value) in map {
                write_pair(name.as_str(), value, &mut out)?;
            }
        }
        Value::Array(pairs) => {
            for pair in pairs {
                match pair.as_array().map(|pair| pair.as_slice()) {
                    Some([Value::String(name), value]) => {
                        write_pair(name.as_str(), value, &mut out)?;
                    }
                    _ => return Err("unsupported pair"),
                }
            }
        }
        Value::Null => {}
        _ => return Err("top-level serializer supports only maps and structs"),
    }
    Ok(out)
}

fn write_pair(name: &str, value: &Value, out: &mut String) -> Result<(), &'static str> {
    let text = match value {
        Value::Null => return Ok(()),
        Value::String(text) => text.clone(),
        Value::Bool(_) | Value::Number(_) => value.to_string(),
        _ => return Err("unsupported value"),
    };
    if !out.is_empty() {
        out.push('&');
    }
    encode_form_text(name, out);
    out.push('=');
    encode_form_text(text.as_str(), out);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes() {
        assert_eq!(percent_decode(b"a%20b%2"), b"a b%2");
        assert_eq!(percent_decode(b"%zz%41"), b"%zzA");
        assert_eq!(percent_decode_text("%ff"), None);
        let pairs = parse_form(b"a=1+2&&b&c=%26=&%C3%A9=%ff");
        let pairs: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(k, v)| (k.as_str().unwrap(), v.as_str().unwrap()))
            .collect();
        assert_eq!(
            pairs,
            [("a", "1 2"), ("b", ""), ("c", "&="), ("é", "\u{fffd}")]
        );
    }

    #[test]
    fn writes_forms() {
        let value = rattle_json::json!({"a b": "é&", "n": 1, "none": null});
        assert_eq!(write_form(&value).unwrap(), "a+b=%C3%A9%26&n=1");
        assert!(write_form(&rattle_json::json!([1])).is_err());
    }
}
