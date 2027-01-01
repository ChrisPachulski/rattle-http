//! Reads the text of routes, as `matchit` 0.8 does, and finds the route of a path with the proved table of `rules/`.

use std::fmt;
use std::sync::Arc;

use crate::rules::{PARAMETER, Table, WILDCARD};

/// A route's text without its escapes: `{{` and `}}` stand for one brace, which begins no parameter.
#[derive(Clone, Debug, Default, PartialEq)]
struct Pattern(Vec<Part>);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    byte: u8,
    is_escaped: bool,
}

impl Part {
    fn plain(byte: u8) -> Part {
        Part {
            byte,
            is_escaped: false,
        }
    }

    /// Whether it is this brace and has its meaning.
    fn is(self, brace: u8) -> bool {
        self.byte == brace && !self.is_escaped
    }
}

impl Pattern {
    fn new(route: &str) -> Pattern {
        let bytes = route.as_bytes();
        let mut parts: Vec<Part> = Vec::with_capacity(bytes.len());
        let mut i = 0usize;
        while i < bytes.len() {
            let byte = bytes[i];
            let is_escaped =
                matches!(byte, b'{' | b'}') && i + 1 < bytes.len() && bytes[i + 1] == byte;
            parts.push(Part { byte, is_escaped });
            i += if is_escaped { 2 } else { 1 };
        }
        Pattern(parts)
    }
}

fn text_of(parts: &[Part]) -> String {
    let bytes: Vec<u8> = parts.iter().map(|part| part.byte).collect();
    String::from_utf8_lossy(bytes.as_slice()).into_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InsertError {
    Conflict { with: String },
    InvalidParamSegment,
    InvalidParam,
    InvalidCatchAll,
}

impl fmt::Display for InsertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InsertError::Conflict { with } => write!(
                f,
                "Insertion failed due to conflict with previously registered route: {}",
                with
            ),
            InsertError::InvalidParamSegment => {
                f.write_str("Only one parameter is allowed per path segment")
            }
            InsertError::InvalidParam => {
                f.write_str("Parameters must be registered with a valid name")
            }
            InsertError::InvalidCatchAll => {
                f.write_str("Catch-all parameters are only allowed at the end of a route")
            }
        }
    }
}

/// Where the first parameter is, from its opening brace to after its closing one.
fn find_wildcard(path: &[Part]) -> Result<Option<(usize, usize)>, InsertError> {
    for (start, part) in path.iter().enumerate() {
        if part.is(b'}') {
            return Err(InsertError::InvalidParam);
        }
        if !part.is(b'{') {
            continue;
        }
        if path.get(start + 1).is_some_and(|next| next.byte == b'}') {
            return Err(InsertError::InvalidParam);
        }
        for i in start + 2..path.len() {
            match path[i].byte {
                b'}' => {
                    if path[i].is_escaped {
                        continue;
                    }
                    if path[i - 1].byte == b'*' {
                        return Err(InsertError::InvalidParam);
                    }
                    if path.get(i + 1).is_some_and(|next| next.byte != b'/') {
                        return Err(InsertError::InvalidParamSegment);
                    }
                    return Ok(Some((start, i + 1)));
                }
                b'*' | b'/' => return Err(InsertError::InvalidParam),
                _ => {}
            }
        }
        return Err(InsertError::InvalidParam);
    }
    Ok(None)
}

/// Names the parameters `a`, `b` and so on, so that routes with other names share nodes. Wildcards
/// keep their names.
fn normalize(route: &Pattern) -> Result<(Pattern, Vec<String>), InsertError> {
    let mut parts = route.0.clone();
    let mut names: Vec<String> = Vec::new();
    let mut at = 0usize;
    while let Some((start, end)) = find_wildcard(&parts[at..])? {
        let (start, end) = (start + at, end + at);
        if parts[start + 1].byte == b'*' {
            at = end;
            continue;
        }
        assert!(names.len() < 26, "Too many route parameters.");
        let name = b'a' + names.len() as u8;
        names.push(text_of(&parts[start + 1..end - 1]));
        let mut renamed = parts[..start].to_vec();
        renamed.extend_from_slice(&[Part::plain(b'{'), Part::plain(name), Part::plain(b'}')]);
        renamed.extend_from_slice(&parts[end..]);
        parts = renamed;
        at = start + 3;
    }
    Ok((Pattern(parts), names))
}

/// The other way round.
fn denormalize(route: &[Part], names: &[String]) -> String {
    let mut out = String::new();
    let mut at = 0usize;
    let mut names = names.iter();
    while let Ok(Some((start, end))) = find_wildcard(&route[at..]) {
        let (start, end) = (start + at, end + at);
        let Some(name) = names.next() else {
            break;
        };
        out.push_str(text_of(&route[at..start]).as_str());
        out.push('{');
        out.push_str(name.as_str());
        out.push('}');
        at = end;
    }
    out.push_str(text_of(&route[at..]).as_str());
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Kind {
    #[default]
    Static,
    Param,
    CatchAll,
}

#[derive(Clone, Debug)]
struct Node<T> {
    prefix: Pattern,
    /// The same as bytes.
    text: Vec<u8>,
    kind: Kind,
    /// The first bytes of the static children, in their order.
    indices: Vec<u8>,
    /// Whether the last child is a parameter or a wildcard.
    has_wild_child: bool,
    children: Vec<Node<T>>,
    /// With the names of the route's parameters.
    value: Option<(T, Vec<String>)>,
}

impl<T> Node<T> {
    fn new(kind: Kind) -> Node<T> {
        Node {
            prefix: Pattern(Vec::new()),
            text: Vec::new(),
            kind,
            indices: Vec::new(),
            has_wild_child: false,
            children: Vec::new(),
            value: None,
        }
    }

    fn set_prefix(&mut self, prefix: &[Part]) {
        self.prefix = Pattern(prefix.to_vec());
        self.text = prefix.iter().map(|part| part.byte).collect();
    }

    /// Splits off all but the first `len` bytes of the prefix.
    fn split(&mut self, len: usize) {
        let mut child: Node<T> = Node::new(Kind::Static);
        child.set_prefix(&self.prefix.0[len..]);
        child.value = self.value.take();
        child.indices = std::mem::take(&mut self.indices);
        child.has_wild_child = self.has_wild_child;
        child.children = std::mem::take(&mut self.children);
        self.indices.push(child.text[0]);
        self.children.push(child);
        self.has_wild_child = false;
        let kept = self.prefix.0[..len].to_vec();
        self.set_prefix(kept.as_slice());
    }

    /// The path of a new static child.
    fn add_static(&mut self, first: u8) -> &mut Node<T> {
        self.indices.push(first);
        let at = if self.has_wild_child {
            self.children.len() - 1
        } else {
            self.children.len()
        };
        self.children.insert(at, Node::new(Kind::Static));
        &mut self.children[at]
    }

    /// Adds the rest of a route below this node, which is empty or before a parameter.
    fn fill(&mut self, mut rest: &[Part], value: T, names: Vec<String>) -> Result<(), InsertError> {
        let mut current = self;
        while let Some((start, end)) = find_wildcard(rest)? {
            let is_catch_all = rest[start + 1].byte == b'*';
            if is_catch_all && end != rest.len() {
                return Err(InsertError::InvalidCatchAll);
            }
            if start > 0 {
                current.set_prefix(&rest[..start]);
            }
            let mut child: Node<T> = Node::new(if is_catch_all {
                Kind::CatchAll
            } else {
                Kind::Param
            });
            child.set_prefix(&rest[start..end]);
            rest = &rest[end..];
            current.has_wild_child = true;
            current.children.push(child);
            current = current.children.last_mut().expect("a child was added");
            if rest.is_empty() {
                current.value = Some((value, names));
                return Ok(());
            }
            current.children.push(Node::new(Kind::Static));
            current = current.children.last_mut().expect("a child was added");
        }
        current.set_prefix(rest);
        current.value = Some((value, names));
        Ok(())
    }

    /// The route that is in the way of `route`, of which `rest` is not matched yet.
    fn conflict(&self, route: &Pattern, rest: &[Part]) -> InsertError {
        let names_of = |node: &Node<T>| match &node.value {
            Some((_, names)) => names.clone(),
            None => Vec::new(),
        };
        if text_of(rest) == text_of(self.prefix.0.as_slice()) {
            let names = names_of(self);
            return InsertError::Conflict {
                with: denormalize(&route.0, names.as_slice()),
            };
        }
        let mut with = route.0[..route.0.len() - rest.len()].to_vec();
        if !with.ends_with(self.prefix.0.as_slice()) {
            with.extend_from_slice(&self.prefix.0);
        }
        let mut last = self;
        while let Some(child) = last.children.first() {
            with.extend_from_slice(&child.prefix.0);
            last = child;
        }
        InsertError::Conflict {
            with: denormalize(with.as_slice(), names_of(last).as_slice()),
        }
    }
}

/// The tree in which `matchit` looks for what is in a route's way. It only serves the words of a refusal: the routes
/// themselves are in the proved table of `rules/`.
struct Tree {
    root: Node<()>,
}

impl Tree {
    fn insert(&mut self, route: &str) -> Result<(), InsertError> {
        let (route, names) = normalize(&Pattern::new(route))?;
        let mut rest: &[Part] = route.0.as_slice();
        let mut current = &mut self.root;
        if current.text.is_empty() && current.children.is_empty() {
            return current.fill(rest, (), names);
        }
        loop {
            let common = rest
                .iter()
                .zip(current.prefix.0.iter())
                .take_while(|(a, b)| a == b)
                .count();
            if common < current.prefix.0.len() {
                current.split(common);
            }
            if rest.len() == common {
                if current.value.is_some() {
                    return Err(current.conflict(&route, rest));
                }
                current.value = Some(((), names));
                return Ok(());
            }
            rest = &rest[common..];
            let next = rest[0];
            // After a parameter there is only a slash.
            if current.kind == Kind::Param && current.children.len() == 1 {
                current = &mut current.children[0];
                continue;
            }
            let is_wild = next.is(b'{');
            if !is_wild && let Some(i) = current.indices.iter().position(|b| *b == next.byte) {
                current = &mut current.children[i];
                continue;
            }
            if !is_wild && current.kind != Kind::CatchAll {
                return current.add_static(next.byte).fill(rest, (), names);
            }
            if !current.has_wild_child {
                return current.fill(rest, (), names);
            }
            current = current.children.last_mut().expect("there is a wild child");
            let len = current.prefix.0.len();
            let is_other = rest.len() >= len && rest[..len] != current.prefix.0[..];
            if is_other || current.kind == Kind::CatchAll {
                return Err(current.conflict(&route, rest));
            }
        }
    }
}

/// Why `matchit` refuses a route, after these others.
fn refusal(others: &[Arc<str>], route: &str) -> InsertError {
    let mut tree = Tree { root: Node::new(Kind::Static) };
    for other in others {
        let _ = tree.insert(other);
    }
    match tree.insert(route) {
        Err(e) => e,
        Ok(()) => InsertError::Conflict { with: route.to_string() },
    }
}

/// A route's pieces, and the names of its parameters and its wildcard in order.
fn read(route: &str) -> Result<(Vec<u16>, Vec<String>), InsertError> {
    let parts = Pattern::new(route).0;
    let mut pieces: Vec<u16> = Vec::with_capacity(parts.len());
    let mut names: Vec<String> = Vec::new();
    let mut at = 0usize;
    while let Some((start, end)) = find_wildcard(&parts[at..])? {
        let (start, end) = (start + at, end + at);
        pieces.extend(parts[at..start].iter().map(|part| u16::from(part.byte)));
        at = end;
        if parts[start + 1].byte != b'*' {
            pieces.push(PARAMETER);
            names.push(text_of(&parts[start + 1..end - 1]));
            continue;
        }
        pieces.push(WILDCARD);
        names.push(text_of(&parts[start + 2..end - 1]));
        if end != parts.len() {
            return Err(InsertError::InvalidCatchAll);
        }
    }
    pieces.extend(parts[at..].iter().map(|part| u16::from(part.byte)));
    Ok((pieces, names))
}

/// All routes. `rules::Table` finds the best one of a path, which is proved.
#[derive(Clone, Debug)]
pub(crate) struct Matcher {
    table: Table,
    /// The text of each route, and the names of its parameters. Its place here is its number.
    routes: Vec<(Arc<str>, Arc<[String]>)>,
}

/// The number of a path's route, and its parameters by name.
pub(crate) type Found<'n, 'p> = (usize, Vec<(&'n str, &'p str)>);

impl Matcher {
    pub(crate) fn new() -> Matcher {
        Matcher {
            table: Table::new(),
            routes: Vec::new(),
        }
    }

    /// Adds a route, whose number is how many were added before.
    pub(crate) fn insert(&mut self, route: &str) -> Result<(), InsertError> {
        let others = || {
            let others: Vec<Arc<str>> = self.routes.iter().map(|(text, _)| Arc::clone(text)).collect();
            refusal(others.as_slice(), route)
        };
        let Ok((pieces, names)) = read(route) else {
            return Err(others());
        };
        // matchit names parameters by a letter.
        let parameters = pieces.iter().filter(|piece| **piece == PARAMETER).count();
        assert!(parameters <= 26, "Too many route parameters.");
        if self.table.insert(pieces, self.routes.len()).is_err() {
            return Err(others());
        }
        self.routes.push((Arc::from(route), Arc::from(names)));
        Ok(())
    }

    pub(crate) fn at<'n, 'p>(&'n self, path: &'p str) -> Option<Found<'n, 'p>> {
        let (number, values) = self.table.find(path.as_bytes())?;
        let names = self.routes[number].1.iter().map(|name| name.as_str());
        // A value begins and ends at a slash or beside a route's text, so it is text.
        let values = values.into_iter().map(|value| std::str::from_utf8(value).unwrap_or(""));
        Some((number, names.zip(values).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(routes: &[&str]) -> Matcher {
        let mut all = Matcher::new();
        for route in routes {
            all.insert(route).unwrap();
        }
        all
    }

    #[test]
    fn static_before_parameter_before_wildcard() {
        let all = matcher(&[
            "/a/b",
            "/a/{x}",
            "/a/b/c/{y}",
            "/d/e",
            "/d/{*rest}",
            "/{z}/b",
            "/",
        ]);
        for (path, route, params) in [
            ("/a/b", "/a/b", ""),
            ("/a/bc", "/a/{x}", "x=bc"),
            ("/a/b/c/1", "/a/b/c/{y}", "y=1"),
            ("/d/e", "/d/e", ""),
            ("/d/ef/", "/d/{*rest}", "rest=ef/"),
            ("/b/b", "/{z}/b", "z=b"),
            ("/", "/", ""),
        ] {
            let (found, values) = all.at(path).unwrap();
            let values: Vec<String> = values.iter().map(|(k, v)| format!("{k}={v}")).collect();
            assert_eq!(
                (&*all.routes[found].0, values.join("&").as_str()),
                (route, params),
                "{path}"
            );
        }
        for path in ["", "a", "/a", "/a/", "/b", "/b/c", "//"] {
            assert!(all.at(path).is_none(), "{path}");
        }
    }

    #[test]
    fn refused_routes() {
        let mut all = matcher(&["/a/{x}/b", "/c/{*r}", "/{{d}}"]);
        assert_eq!(all.at("/{d}").unwrap().0, 2);
        let conflict = |with: &str| InsertError::Conflict {
            with: with.to_string(),
        };
        assert_eq!(
            all.insert("/a/{y}/b").unwrap_err(),
            conflict("/a/{x}/b")
        );
        assert_eq!(all.insert("/c/{*s}").unwrap_err(), conflict("/c/{*r}"));
        assert_eq!(all.insert("/c/{s}").unwrap_err(), conflict("/c/{*r}"));
        assert_eq!(
            all.insert("/e/{}").unwrap_err(),
            InsertError::InvalidParam
        );
        assert_eq!(
            all.insert("/e/{a}b").unwrap_err(),
            InsertError::InvalidParamSegment
        );
        assert_eq!(
            all.insert("/e/{*a}/b").unwrap_err(),
            InsertError::InvalidCatchAll
        );
    }
}
