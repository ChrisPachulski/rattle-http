//! How fast a path's route is found in the proved table of `rules/`, without a server.

#[cfg(all(target_os = "linux", target_env = ""))]
use rattle_http_rules as rules;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "../../rules/src/lib.rs"]
#[allow(dead_code, unused_imports)]
mod rules;

mod paths;

/// The pieces of a route whose text has no braces but those of its parameters.
fn pieces(route: &str) -> Vec<u16> {
    let mut all: Vec<u16> = Vec::new();
    let mut is_name = false;
    for byte in route.bytes() {
        match byte {
            b'{' => {
                all.push(rules::PARAMETER);
                is_name = true;
            }
            b'*' if is_name => {
                all.pop();
                all.push(rules::WILDCARD);
            }
            b'}' => is_name = false,
            _ if is_name => {}
            _ => all.push(u16::from(byte)),
        }
    }
    all
}

fn main() {
    for set in paths::all() {
        let mut table = rules::Table::new();
        for (number, route) in set.routes.iter().enumerate() {
            table.insert(pieces(route), number).expect("no route is in another one's way");
        }
        paths::measure(set.name, set.paths.as_slice(), |path| {
            let (number, values) = table.find(path.as_bytes())?;
            Some((number, values.iter().map(|value| value.len()).sum::<usize>()))
        });
    }
}
