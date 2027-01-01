//! Tables of routes and the paths that are looked up in them, for `routes.rs` and the original's side in `oracle/examples/`.

pub struct Routes {
    pub name: &'static str,
    pub routes: Vec<String>,
    pub paths: Vec<String>,
}

const KINDS: [&str; 12] = [
    "users", "teams", "projects", "issues", "invoices", "orders", "products", "reviews", "events", "files", "messages", "reports",
];

/// A few routes, and an API of 12 kinds of things with 11 routes each and a folder of files.
pub fn all() -> Vec<Routes> {
    let few = ["/", "/health", "/users/{id}", "/users/{id}/posts/{post}", "/static/{*rest}"];
    let few_paths = ["/", "/health", "/users/4711", "/users/4711/posts/12", "/static/css/site.css", "/nowhere"];
    let mut routes: Vec<String> = vec!["/".to_string(), "/assets/{*rest}".to_string()];
    let mut paths: Vec<String> = vec!["/".to_string(), "/assets/js/app/main.js".to_string()];
    for kind in KINDS {
        for end in ["", "/new", "/search", "/{id}", "/{id}/edit", "/{id}/history", "/{id}/members", "/{id}/members/{member}",
            "/{id}/comments", "/{id}/comments/{comment}", "/{id}/comments/{comment}/likes"]
        {
            routes.push(format!("/api/v1/{kind}{end}"));
        }
        for end in ["", "/new", "/newest", "/4711", "/4711/edit", "/4711/members/99", "/4711/comments/12/likes", "/4711/nothing"] {
            paths.push(format!("/api/v1/{kind}{end}"));
        }
    }
    vec![
        Routes { name: "routes_5", routes: few.map(String::from).to_vec(), paths: few_paths.map(String::from).to_vec() },
        Routes { name: "routes_134", routes, paths },
    ]
}

/// Looks up each path many times, and prints `<name> <lookups> <total_nanos> <checksum>`. `find` gives the number of a
/// path's route and the length of its values, if it has one.
pub fn measure(name: &str, paths: &[String], find: impl Fn(&str) -> Option<(usize, usize)>) {
    let rounds = 2_400_000 / paths.len();
    let mut sum: u64 = 0;
    let start = std::time::Instant::now();
    for _ in 0..rounds {
        for path in paths {
            let found = match find(std::hint::black_box(path.as_str())) {
                Some((route, length)) => (route * 1000 + length + 1) as u64,
                None => 0,
            };
            sum = sum.wrapping_mul(31).wrapping_add(found);
        }
    }
    let spent = start.elapsed().as_nanos();
    println!("{} {} {} {:016x}", name, rounds * paths.len(), spent, sum);
}
