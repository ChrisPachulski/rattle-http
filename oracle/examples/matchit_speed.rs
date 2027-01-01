//! The lookups of bench/src/routes.rs with matchit 0.8.4, which axum 0.8.9 uses.

#[path = "../../bench/src/paths.rs"]
mod paths;

fn main() {
    for set in paths::all() {
        let mut router = matchit::Router::new();
        for (number, route) in set.routes.iter().enumerate() {
            router.insert(route.as_str(), number).unwrap();
        }
        paths::measure(set.name, set.paths.as_slice(), |path| {
            let found = router.at(path).ok()?;
            Some((*found.value, found.params.iter().map(|(_, value)| value.len()).sum::<usize>()))
        });
    }
}
