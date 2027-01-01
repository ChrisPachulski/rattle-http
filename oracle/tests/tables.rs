//! Random tables of routes: axum and rattle_http refuse the same ones with the same words, and find the
//! same route with the same parameters in the others.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use oracle_http::random::{Random, scaled, seed};
use oracle_http::routes::{Asked, ask_port, ask_real};

/// How a table is made. Each number stands for a handler.
#[derive(Clone, Debug)]
enum Entry {
    Route(String, u8),
    /// For all methods.
    Service(String),
    Nest(String, Vec<Entry>),
    NestService(String, Vec<Entry>),
    Merge(Vec<Entry>),
    Fallback,
    MethodFallback,
    Layer,
}

macro_rules! build {
    ($name:ident, $web:ident) => {
        fn $name(entries: &[Entry], next: &mut usize) -> $web::Router {
            use $web::extract::{Path, Request};
            use $web::http::{HeaderValue, Method, StatusCode, Uri};
            use $web::middleware::{self, Next};
            use $web::routing::{any, delete, get, post};

            type Texts = Vec<(String, String)>;

            let mut router = $web::Router::new();
            for entry in entries {
                *next += 1;
                let id = *next;
                let show = move |method: Method, uri: Uri, path: Option<Path<Texts>>| async move {
                    format!("{id} {method} {uri} {:?}", path.map(|Path(path)| path))
                };
                let not_allowed =
                    move || async move { (StatusCode::METHOD_NOT_ALLOWED, id.to_string()) };
                router = match entry {
                    Entry::Route(path, 0) => router.route(path, get(show)),
                    Entry::Route(path, 1) => router.route(path, post(show)),
                    Entry::Route(path, 2) => router.route(path, get(show).delete(show)),
                    Entry::Route(path, 3) => router.route(path, delete(show)),
                    Entry::Route(path, _) => router.route(path, any(show)),
                    Entry::Service(path) => router.route_service(path, any(show)),
                    Entry::Nest(path, inner) => router.nest(path, $name(inner, next)),
                    Entry::NestService(path, inner) => {
                        router.nest_service(path, $name(inner, next))
                    }
                    Entry::Merge(inner) => router.merge($name(inner, next)),
                    Entry::Fallback => router.fallback(show),
                    Entry::MethodFallback => router.method_not_allowed_fallback(not_allowed),
                    Entry::Layer => {
                        let mark = move |request: Request, next: Next| async move {
                            let mut response = next.run(request).await;
                            response
                                .headers_mut()
                                .append("x-layer", HeaderValue::from(id));
                            response
                        };
                        router.layer(middleware::from_fn(mark))
                    }
                };
            }
            router
        }
    };
}

build!(on_axum, axum);
build!(on_rattle_http, rattle_http);

fn table(random: &mut Random, depth: usize) -> Vec<Entry> {
    const SEGMENTS: [&str; 22] = [
        "a", "a", "b", "ab", "abc", "{x}", "{x}", "{y}", "{*r}", "{*s}", "a{x}", "{x}b", "ab{y}",
        "{x}{y}", "{{a}}", "{", "}", "{}", "{*}", ":x", "*x", "",
    ];
    let mut entries: Vec<Entry> = Vec::new();
    for _ in 0..random.below(5) + 1 {
        let common = if random.one_in(8) { SEGMENTS.len() } else { 13 };
        let count = random.below(4);
        let mut path: String = (0..count)
            .map(|_| format!("/{}", SEGMENTS[random.below(common)]))
            .collect();
        if path.is_empty() && !random.one_in(20) || random.one_in(8) {
            path.push('/');
        }
        let inner = |random: &mut Random| {
            if depth == 0 {
                Vec::new()
            } else {
                table(random, depth - 1)
            }
        };
        entries.push(match random.below(20) {
            0 => Entry::Service(path),
            1..3 => Entry::Nest(path, inner(random)),
            3 => Entry::NestService(path, inner(random)),
            4 => Entry::Merge(inner(random)),
            5 => Entry::Fallback,
            6 => Entry::MethodFallback,
            7 => Entry::Layer,
            _ => Entry::Route(path, random.below(5) as u8),
        });
    }
    entries
}

/// What a panic says. If a route is in conflict with several, either of them may be named.
fn words(panic: Box<dyn std::any::Any + Send>) -> String {
    let text = match panic.downcast::<String>() {
        Ok(text) => *text,
        Err(panic) => panic
            .downcast::<&str>()
            .map(|text| text.to_string())
            .unwrap_or_default(),
    };
    match text.split_once("previously registered route: ") {
        Some((start, _)) => start.to_string(),
        None => text,
    }
}

static IS_BUILDING: AtomicBool = AtomicBool::new(false);

#[tokio::test]
async fn generated_tables() {
    const SEGMENTS: [&str; 14] = [
        "a", "a", "b", "ab", "abc", "ac", "aab", "x", "{x}", "{a}", "%61", "a%2Fb", "", "é",
    ];
    // Refused tables panic, which needs no report. Everything else does.
    std::panic::set_hook(Box::new(|info| {
        if !IS_BUILDING.load(Ordering::Relaxed) {
            eprintln!("{info}");
        }
    }));
    let seed = seed(61);
    let mut random = Random::new(seed);
    let count = scaled(20_000);
    let (mut refused, mut broken, mut asked, mut found) = (0, 0, 0, 0);
    for _ in 0..count {
        let entries = table(&mut random, 2);
        IS_BUILDING.store(true, Ordering::Relaxed);
        let expected = catch_unwind(AssertUnwindSafe(|| on_axum(&entries, &mut 0)));
        let port = catch_unwind(AssertUnwindSafe(|| on_rattle_http(&entries, &mut 0)));
        let (expected, port) = match (expected, port) {
            (Ok(expected), Ok(port)) => (expected, port),
            (expected, port) => {
                let (expected, port) = (expected.err().map(words), port.err().map(words));
                // axum goes through the routes of an inner router in a random order, so what it
                // finds first varies.
                let is_other_order = || {
                    let again = || {
                        let result = catch_unwind(AssertUnwindSafe(|| on_axum(&entries, &mut 0)));
                        result.err().map(words) == port
                    };
                    expected.is_some() && port.is_some() && (0..200).any(|_| again())
                };
                if expected != port && !is_other_order() {
                    eprintln!("{entries:?}\naxum    {expected:?}\nrattle_http {port:?}");
                    std::process::exit(1);
                }
                refused += 1;
                continue;
            }
        };
        IS_BUILDING.store(false, Ordering::Relaxed);
        for _ in 0..25 {
            let mut path: String = (0..random.below(5) + 1)
                .map(|_| format!("/{}", random.pick(&SEGMENTS)))
                .collect();
            if random.one_in(5) {
                path.push_str("?q=1");
            }
            let method = random.pick(&["GET", "GET", "POST", "DELETE", "HEAD", "PUT"]);
            let request = Asked::new(method, &path);
            let (router, copy) = (expected.clone(), request.clone());
            IS_BUILDING.store(true, Ordering::Relaxed);
            let one = tokio::spawn(async move { ask_real(&router, &copy).await }).await;
            IS_BUILDING.store(false, Ordering::Relaxed);
            // Some services in services break a debug assertion of axum.
            let Ok(one) = one else {
                broken += 1;
                continue;
            };
            let two = ask_port(&port, &request).await;
            if one != two {
                eprintln!("{entries:?}\n{method} {path}\naxum    {one:?}\nrattle_http {two:?}");
                std::process::exit(1);
            }
            found += usize::from(one.is_some_and(|answer| answer.status == 200));
            asked += 1;
        }
    }
    IS_BUILDING.store(false, Ordering::Relaxed);
    println!(
        "tables of routes: seed {seed}, {count} tables, {refused} refused by both, {asked} \
         requests, {found} found, {broken} not compared"
    );
    assert!(refused > count / 20 && found > asked / 20);
}
