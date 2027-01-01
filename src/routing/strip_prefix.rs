use rattle_httpcore::Uri;

/// Whether it is a parameter, but not a wildcard and not an escaped brace.
fn is_capture(segment: &str) -> bool {
    segment.starts_with('{')
        && segment.ends_with('}')
        && !segment.starts_with("{{")
        && !segment.ends_with("}}")
        && !segment.starts_with("{*")
}

/// How much of `path` the route `prefix` matches. None if it doesn't.
fn prefix_len(path: &str, prefix: &str) -> Option<usize> {
    let mut len = 0usize;
    let mut segments = path.split('/').skip(1);
    for wanted in prefix.split('/').skip(1) {
        let found = segments.next()?;
        // The slash.
        len += 1;
        if is_capture(wanted) || found == wanted {
            len += found.len();
        } else if wanted.is_empty() {
            // The prefix ends with a slash.
            return Some(len);
        } else {
            return None;
        }
    }
    // What follows begins with a slash, which is counted if there is another segment.
    if segments.next().is_some() {
        Some(len + 1)
    } else {
        Some(len)
    }
}

pub(super) fn strip_prefix(uri: &Uri, prefix: &str) -> Option<Uri> {
    let query = uri.path_and_query()?.query();
    let path = uri.path();
    let rest = &path[prefix_len(path, prefix)?..];
    let slash = if rest.starts_with('/') { "" } else { "/" };
    let target = match query {
        Some(query) => format!("{}{}?{}", slash, rest, query),
        None => format!("{}{}", slash, rest),
    };
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(target.parse().expect("a part of a valid path"));
    Some(Uri::from_parts(parts).expect("only the path changed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes() {
        for (uri, prefix, rest) in [
            ("/a", "/a", Some("/")),
            ("/a/b", "/a", Some("/b")),
            ("/a/b?q=/a", "/a", Some("/b?q=/a")),
            ("/a//b", "/a", Some("/b")),
            ("/a/", "/a", Some("/")),
            ("/a/b", "/a/", Some("/b")),
            ("/b/c/d", "/{x}/c", Some("/d")),
            ("/{x}/c", "/{{x}}", None),
            ("/a", "/b", None),
            ("/a", "/a/b", None),
            ("http://h/a/b", "/a", Some("http://h/b")),
        ] {
            let found = strip_prefix(&uri.parse::<Uri>().unwrap(), prefix);
            let found = found.map(|uri| uri.to_string());
            assert_eq!(found.as_deref(), rest, "{uri} {prefix}");
        }
    }
}
