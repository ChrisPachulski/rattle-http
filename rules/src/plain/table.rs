//! Which route a path picks. This is `../table.rt` without its contracts, for cargo.
//!
//! The routes are in a list, sorted so that of two routes for the same path the better one comes first: where they begin
//! to differ, a letter goes before a parameter, and a parameter before a wildcard. So the first one that fits is the
//! answer. To find it, a search narrows the range of routes that begin like the path, one piece after the other.

/// A piece that stands for a path's text up to the next slash.
pub const PARAMETER: u16 = 256;
/// A piece that stands for all that is left of a path.
pub const WILDCARD: u16 = 257;

/// A route, as its pieces. A piece below 256 is that byte.
#[derive(Clone, Debug)]
pub struct Route {
    pub pieces: Vec<u16>,
    pub id: usize,
}

/// All routes, in the order in which they are preferred.
#[derive(Clone, Debug)]
pub struct Table {
    routes: Vec<Route>,
}

impl Table {
    pub fn new() -> Table {
        Table { routes: Vec::new() }
    }

    /// Adds a route. It is refused if another one is in its way, whose id is the error: one with the same pieces, or one
    /// with a wildcard where this one has a parameter, or the other way round.
    pub fn insert(&mut self, pieces: Vec<u16>, id: usize) -> Result<(), usize> {
        let mut at = 0;
        while at < self.routes.len() {
            if is_in_the_way(self.routes[at].pieces.as_slice(), pieces.as_slice()) {
                return Err(self.routes[at].id);
            }
            at += 1;
        }
        let mut at = 0;
        while at < self.routes.len() && goes_first(self.routes[at].pieces.as_slice(), pieces.as_slice()) {
            at += 1;
        }
        self.routes.insert(at, Route { pieces, id });
        Ok(())
    }

    /// The id of the best route that has this path, and the values of its parameters and its wildcard in order.
    pub fn find<'p>(&self, path: &'p [u8]) -> Option<(usize, Vec<&'p [u8]>)> {
        let at = seek(self.routes.as_slice(), 0, self.routes.len(), 0, path)?;
        let route = &self.routes[at];
        Some((route.id, values_of(route.pieces.as_slice(), path)))
    }
}

/// Whether two routes can't both be in a table.
fn is_in_the_way(one: &[u16], two: &[u16]) -> bool {
    let (mut one, mut two) = (one, two);
    loop {
        if one.is_empty() || two.is_empty() {
            return one.is_empty() && two.is_empty();
        }
        if one[0] != two[0] {
            return one[0] >= PARAMETER && two[0] >= PARAMETER;
        }
        one = &one[1..];
        two = &two[1..];
    }
}

/// Whether the first of two routes is preferred.
fn goes_first(one: &[u16], two: &[u16]) -> bool {
    let (mut one, mut two) = (one, two);
    loop {
        if one.is_empty() || two.is_empty() {
            return one.is_empty() && !two.is_empty();
        }
        if one[0] != two[0] {
            return one[0] < two[0];
        }
        one = &one[1..];
        two = &two[1..];
    }
}

/// What a route is sorted by after its first `depth` pieces: 0 if it ends there, and else 1 more than the next piece.
#[inline]
fn key_at(routes: &[Route], at: usize, depth: usize) -> u32 {
    let pieces = &routes[at].pieces;
    if depth < pieces.len() { pieces[depth] as u32 + 1 } else { 0 }
}

/// The first route of a range whose key isn't below this one.
#[inline]
fn first_from(routes: &[Route], from: usize, to: usize, depth: usize, least: u32) -> usize {
    if from == to || key_at(routes, from, depth) >= least {
        return from;
    }
    if key_at(routes, to - 1, depth) < least {
        return to;
    }
    let (mut low, mut high) = (from + 1, to - 1);
    while low < high {
        let middle = low + (high - low) / 2;
        if key_at(routes, middle, depth) < least {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

/// The first route of a range that has the path after its first `depth` pieces.
fn seek(routes: &[Route], from: usize, to: usize, depth: usize, path: &[u8]) -> Option<usize> {
    let (mut from, mut to, mut depth, mut path) = (from, to, depth, path);
    while from < to {
        if path.is_empty() {
            return if key_at(routes, from, depth) == 0 { Some(from) } else { None };
        }
        let letter = path[0] as u32 + 1;
        // All of them go on with this letter.
        if key_at(routes, from, depth) == letter && key_at(routes, to - 1, depth) == letter {
            (depth, path) = (depth + 1, &path[1..]);
            continue;
        }
        let first = first_from(routes, from, to, depth, letter);
        let end = first_from(routes, first, to, depth, letter + 1);
        let wild = first_from(routes, end, to, depth, PARAMETER as u32 + 1);
        if wild == to && first < end {
            (from, to, depth, path) = (first, end, depth + 1, &path[1..]);
            continue;
        }
        if first < end {
            let found = seek(routes, first, end, depth + 1, &path[1..]);
            if found.is_some() {
                return found;
            }
        }
        let rest = first_from(routes, wild, to, depth, WILDCARD as u32 + 1);
        if wild < rest {
            let found = seek(routes, wild, rest, depth + 1, after_segment(path));
            if found.is_some() {
                return found;
            }
        }
        return if rest < to && key_at(routes, rest, depth) == WILDCARD as u32 + 1 { Some(rest) } else { None };
    }
    None
}

/// How much is before the first slash.
fn segment_len(path: &[u8]) -> usize {
    let mut at = 0;
    while at < path.len() && path[at] != b'/' {
        at += 1;
    }
    at
}

fn after_segment(path: &[u8]) -> &[u8] {
    &path[segment_len(path)..]
}

/// The values of a route's parameters and wildcard in a path that it has.
fn values_of<'p>(pieces: &[u16], path: &'p [u8]) -> Vec<&'p [u8]> {
    let (mut pieces, mut path) = (pieces, path);
    let mut all: Vec<&'p [u8]> = Vec::new();
    while !pieces.is_empty() && !path.is_empty() {
        if pieces[0] == WILDCARD {
            all.push(path);
            return all;
        }
        if pieces[0] == PARAMETER {
            let size = segment_len(path);
            all.push(&path[..size]);
            path = &path[size..];
        } else {
            path = &path[1..];
        }
        pieces = &pieces[1..];
    }
    all
}
