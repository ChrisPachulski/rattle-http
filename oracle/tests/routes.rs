//! The same routes on axum and on rattle_http give the same status, headers, body and trailers.

use std::collections::BTreeMap;

use oracle_http::random::{Random, scaled, seed};
use oracle_http::routes::{self, Asked, compare};
use oracle_http::{port, real};

const METHODS: [&str; 9] = [
    "GET", "HEAD", "POST", "PUT", "DELETE", "OPTIONS", "PATCH", "CONNECT", "TRACE",
];

/// All paths of `app` with parameters that fit and that don't.
const PATHS: &str = "
    / /values /values/ /values/text /values/string /values/bytes /values/vec /values/unit
    /values/status /values/nocontent /values/notmodified /values/html /values/json /values/jsonlist
    /values/tuple /values/names /values/append /values/headermap /values/badheader /values/badname
    /values/optheader /values/optheader?a=b /values/optheader?a=%0a /values/result /values/result?
    /values/to /values/temporary /values/permanent /values/built /values/setlength /values/closes
    /values/upgrade /values/dated /values/early /values/switch /values/text/ /values//text
    /bodies/stream/0/0 /bodies/stream/1/5 /bodies/stream/3/0 /bodies/stream/40/70
    /bodies/slowly/3/2 /bodies/fails /bodies/sized /bodies/trailers /bodies/bytes /bodies/string
    /bodies/read /bodies/first /bodies/ignore /bodies/json /bodies/form?page=1&kind=show
    /bodies/form /bodies/rawform?a=b /bodies/slow/1
    /params/i64/5 /params/i64/-5 /params/i64/+5 /params/i64/x /params/i64/ /params/i64/5/
    /params/i64/9223372036854775808 /params/i64/%35 /params/i64/%ff /params/i64/5?q
    /params/u8/255 /params/u8/256 /params/u8/-1 /params/f64/1.5 /params/f64/1e400 /params/f64/NaN
    /params/f64/.5 /params/f64/1_0 /params/bool/true /params/bool/True /params/char/a
    /params/char/ab /params/char/%C3%A9 /params/string/a%2Fb /params/string/a+b /params/string/%zz
    /params/string/%F0%9F%98%80 /params/string/%C3 /params/pair/a/1 /params/pair/a/b
    /params/pair/a%20b/1 /params/pair/%ff/1 /params/pair//1 /params/three/a/x/1/c
    /params/three/a/x/y/c /params/three/a/y/1/c /params/toofew/a /params/toomany/a/b /params/none
    /params/maybe /params/maybe/1 /params/maybe/x /params/struct/1/movie /params/struct/1/Movie
    /params/struct/x/movie /params/struct/70000/show /params/missing/1 /params/map/a/b
    /params/map/a%26/b /params/list/a/b /params/named/a/b /params/numbers/1/2 /params/numbers/1/x
    /params/kind/song /params/kind/x /params/rest/a/b/c /params/rest/a/ /params/rest/ /params/rest
    /params/rest/%2F%2f /params/query /params/query?page=1 /params/query?page=-1
    /params/query?page= /params/query?page=1&page=2 /params/query?page=1&all=true&sort=a+b%21
    /params/query?page=1&all=1 /params/query?page=1&ratio=x /params/query?page=1&ratio=-1.5e3
    /params/query?page=1&kind=show /params/query?page=1&kind=Show /params/query?page=1&from-x=-128
    /params/query?page=1&from-x=128 /params/query?page=1&initial=ab /params/query?page=1&initial=
    /params/query?page=1&initial=%C3%A9 /params/query?&&page=1&&x&=y /params/query?page
    /params/query?page=4294967296 /params/pairs /params/pairs?a=1&a=2&b /params/pairs?%ff=%zz
    /params/querymap?a=1&b=2&a=3 /params/querymap?a=1&b=x /params/rawquery /params/rawquery?
    /params/rawquery?a=%20b&c /params/head /params/head?q=1 /params/caller /params/state
    /params/number /params/maybenumber /numbered/number /numbered/maybenumber /numbered/i64/5
    /numbered/nothing
    /nested /nested/ /nested/plain /nested/plain/ /nested/plain/a /nested/plain/a?b=c
    /nested/plain/a/b /nested/plain/late /nested/plain/x /nested/slash /nested/slash/
    /nested/slash/a /nested/slash/a/b?c /nested/slash/late /nested/fallback /nested/fallback/
    /nested/fallback/x /nested/fallback/y/z?q /nested/fallback/x/ /nested/by/1/2 /nested/by/1/2?3
    /nested/by/%20/%41 /nested/by/%ff/2 /nested/by/1 /nested/service /nested/service/
    /nested/service/in /nested/service/in?x /nested/service/out /nested/routeservice
    /nested/routeservice/ /nested/merged /guarded/text /guarded/json /guarded/nothing /nothing
    /%6eested/merged //nested/merged http://host/nested/plain/a http://host:1/params/head?x=y
    http://host https://u@h/values/text * host:80";

async fn all(asked: Vec<Asked>) -> BTreeMap<u16, usize> {
    let (axum, rattle_http) = (real::app(), port::app());
    let mut statuses: BTreeMap<u16, usize> = BTreeMap::new();
    for asked in asked {
        if let Some(status) = compare(&axum, &rattle_http, &asked).await {
            *statuses.entry(status).or_default() += 1;
        }
    }
    statuses
}

#[tokio::test]
async fn every_path_with_every_method() {
    let mut asked: Vec<Asked> = Vec::new();
    for path in PATHS.split_whitespace() {
        for method in METHODS {
            asked.push(
                Asked::new(method, path)
                    .header("host", "h")
                    .header("x-caller", "me"),
            );
        }
        asked.push(Asked::new("GET", path));
        asked.push(
            Asked::new("GET", path)
                .header("x-caller", "bad")
                .header("x-refuse", ""),
        );
        asked.push(Asked::new("BREW", path));
    }
    let count = asked.len();
    let statuses = all(asked).await;
    println!("paths and methods: {count} requests, by status {statuses:?}");
    assert!(statuses.len() > 15);
}

#[tokio::test]
async fn bodies_and_their_types() {
    let types = "
        application/json|application/json; charset=utf-8|APPLICATION/JSON|application/x+json
        |application/json+x|application/+json|application/json;|application/json; a|text/json|
        |application/jsonx|application/json ; a=b|application/json; a=\"b;c\"|application/ json
        |application/x-www-form-urlencoded|application/x-www-form-urlencoded; charset=utf-8
        |application/x-www-form-urlencodedx|Application/x-www-form-urlencoded|text/plain|é";
    let long = "x".repeat(300);
    let bodies = [
        "",
        " ",
        "null",
        "{}",
        "[]",
        "{\"id\":1,\"name\":\"a\"}",
        " {\"id\":1,\"name\":\"a\",\"tags\":[\"b\",\"c\"],\"ratio\":1.5,\"more\":[{}]} ",
        "{\"id\":1,\"name\":\"a\"} x",
        "{\"id\":1,\"name\":\"a\"",
        "{\"id\":-1,\"name\":\"a\"}",
        "{\"id\":1,\"id\":2,\"name\":\"a\"}",
        "{\"id\":1,\"name\":7}",
        "{\"id\":1,\"name\":\"a\",\"tags\":[\"b\",3]}",
        "{\"id\":1.5,\"name\":\"a\"}",
        "[1,\"a\",[],null]",
        "[1]",
        "{\"id\":1,\n\"name\":tru}",
        "page=1&sort=%C3%A9+x&kind=song",
        "page=x",
        "sort=1",
        "page=1&page=2",
        "0123456789",
        "01234567890",
        "é",
        long.as_str(),
    ];
    let mut asked: Vec<Asked> = Vec::new();
    for path in [
        "bytes",
        "string",
        "body",
        "read",
        "first",
        "ignore",
        "collect",
        "small",
        "large",
        "json",
        "jsonwhy",
        "jsonopt",
        "jsonvalue",
        "form",
        "rawform",
    ] {
        let path = format!("/bodies/{path}");
        for body in bodies {
            for content_type in types.split('|') {
                let asked_one = Asked::new("POST", &path).body(body);
                asked.push(asked_one.header("content-type", content_type.trim()));
            }
            asked.push(Asked::new("POST", &path).body(body));
        }
        let json = Asked::new("POST", &path).header("content-type", "application/json");
        asked.push(json.clone().body(b"\xff\xfe"));
        asked.push(json.clone().body(b"{\"id\":1,\"name\":\"\xff\"}"));
        for size in [2 * 1024 * 1024, 2 * 1024 * 1024 + 1] {
            asked.push(json.clone().body(vec![b' '; size]));
        }
    }
    let count = asked.len();
    let statuses = all(asked).await;
    println!("bodies: {count} requests, by status {statuses:?}");
    assert!(
        [200, 400, 413, 415, 422]
            .iter()
            .all(|status| statuses.contains_key(status))
    );
}

#[tokio::test]
async fn generated_requests() {
    const SEGMENTS: [&str; 34] = [
        "values", "bodies", "params", "nested", "numbered", "guarded", "i64", "u8", "bool", "pair",
        "three", "x", "string", "struct", "map", "list", "rest", "query", "pairs", "plain",
        "slash", "fallback", "by", "a", "1", "true", "movie", "%41", "%2F", "%ff", "%", "", "é",
        "service",
    ];
    const TEXT: [&str; 20] = [
        "page", "all", "sort", "ratio", "kind", "from-x", "initial", "=", "=", "=", "&", "&", "1",
        "true", "show", "+", "%20", "%c3", "a", "é",
    ];
    let seed = seed(20261222);
    let mut random = Random::new(seed);
    let count = scaled(60_000);
    let mut asked: Vec<Asked> = Vec::new();
    let known: Vec<&str> = PATHS.split_whitespace().collect();
    while asked.len() < count {
        // Most are paths that exist with a segment replaced, and the rest is put together freely.
        let mut uri = if random.one_in(4) {
            (0..random.below(5) + 1)
                .map(|_| format!("/{}", random.pick(&SEGMENTS)))
                .collect()
        } else {
            let path = random.pick(&known);
            let path = path.split('?').next().unwrap_or(path);
            let mut parts: Vec<&str> = path.split('/').collect();
            if random.one_in(2) && parts.len() > 3 {
                let at = parts.len() - 1 - random.below(parts.len() - 3);
                parts[at] = random.pick(&SEGMENTS);
            }
            parts.join("/")
        };
        if random.one_in(2) {
            uri.push('?');
            uri.push_str(&random.text(&TEXT, 12));
        }
        let method = if random.one_in(3) {
            random.pick(&METHODS)
        } else {
            "GET"
        };
        let mut one = Asked::new(method, &uri);
        if random.one_in(2) {
            one = one.header("x-caller", random.pick(&["me", "bad", "é"]));
        }
        asked.push(one);
    }
    let statuses = all(asked).await;
    let sent: usize = statuses.values().sum();
    println!("generated requests: seed {seed}, {count} made, {sent} valid, by status {statuses:?}");
    assert!(sent > count / 2 && statuses[&200] > count / 10 && statuses[&400] > count / 50);
}

#[tokio::test]
async fn generated_ranges() {
    const PIECES: [&str; 14] = [
        "0", "1", "3", "9", "10", "200000", "-", "-", "-", ",", " ", "bytes=", "x", "=",
    ];
    let files = routes::files("ranges");
    let (axum, rattle_http) = (real::other_app(&files), port::other_app(&files));
    let seed = seed(99);
    let mut random = Random::new(seed);
    let count = scaled(20_000);
    let mut statuses: BTreeMap<u16, usize> = BTreeMap::new();
    for _ in 0..count {
        let path = random.pick(&["/dir/a.txt", "/dir/a.txt", "/dir/empty.css", "/one"]);
        let range = if random.one_in(3) {
            format!("bytes={}", random.text(&PIECES, 6))
        } else {
            let (from, to) = (random.below(14).to_string(), random.below(14).to_string());
            let from = if random.one_in(4) {
                String::new()
            } else {
                from
            };
            let to = if random.one_in(4) { String::new() } else { to };
            format!("bytes={from}-{to}")
        };
        let asked = Asked::new(random.pick(&["GET", "HEAD"]), path).header("range", range);
        let status = compare(&axum, &rattle_http, &asked).await.unwrap();
        *statuses.entry(status).or_default() += 1;
    }
    routes::remove(&files);
    println!("generated ranges: seed {seed}, {count} requests, by status {statuses:?}");
    assert!(statuses[&206] > count / 5 && statuses[&416] > count / 5);
}

#[tokio::test]
async fn generated_forms_and_json() {
    let seed = seed(7);
    let mut random = Random::new(seed);
    let (axum, rattle_http) = (real::app(), port::app());
    let count = scaled(40_000);
    let mut statuses: BTreeMap<u16, usize> = BTreeMap::new();
    for _ in 0..count {
        let is_json = random.one_in(2);
        let good: &[u8] = if is_json {
            b"{\"id\":17,\"name\":\"a\\nb\",\"tags\":[\"c\",\"d\"],\"ratio\":1.25}"
        } else {
            b"page=12&all=true&sort=a+%C3%A9&ratio=2.5&kind=movie&from-x=-7&initial=%41"
        };
        let mut body = good.to_vec();
        random.damage(&mut body, b"\"{}[],:%&=+0129aeltruf\\ \n\xc3\xff-.");
        let (path, content_type) = if is_json {
            (
                random.pick(&["/bodies/json", "/bodies/jsonwhy"]),
                "application/json",
            )
        } else {
            ("/bodies/form", "application/x-www-form-urlencoded")
        };
        let asked = Asked::new("POST", path)
            .header("content-type", content_type)
            .body(body);
        let status = compare(&axum, &rattle_http, &asked).await.unwrap();
        *statuses.entry(status).or_default() += 1;
    }
    println!("generated bodies: seed {seed}, {count} requests, by status {statuses:?}");
    assert!(statuses[&200] > 1000 && statuses[&422] > 1000 && statuses[&400] > 1000);
}

#[tokio::test]
async fn fallbacks_cors_timeouts_and_files() {
    let files = routes::files("routes");
    let (axum, rattle_http) = (real::other_app(&files), port::other_app(&files));
    let mut asked: Vec<Asked> = Vec::new();
    for path in [
        "/cors", "/open", "/mirror", "/fast", "/slow", "/several", "/get", "/post", "/no",
    ] {
        for method in METHODS {
            asked.push(Asked::new(method, path));
            for origin in [
                "https://a.example",
                "https://b.example",
                "http://localhost:1",
                "",
            ] {
                let one = Asked::new(method, path).header("origin", origin);
                asked.push(one.clone());
                let one = one.header("access-control-request-method", "PUT");
                asked.push(one.header("access-control-request-headers", "x-a, x-b"));
            }
        }
    }
    let conditions: [(&str, &str); 24] = [
        ("range", "bytes=0-3"),
        ("range", "bytes=5-"),
        ("range", "bytes=-4"),
        ("range", "bytes=-400"),
        ("range", "bytes=9-9"),
        ("range", "bytes=10-"),
        ("range", "bytes=0-0,2-3"),
        ("range", "bytes=3-1"),
        ("range", "lines=1-2"),
        ("range", "bytes= 1-2"),
        ("range", "bytes=100000-"),
        ("if-none-match", "\"6553f100.075bcd15-a\""),
        ("if-none-match", "W/\"6553f100.075bcd15-a\", \"x\""),
        ("if-none-match", "*"),
        ("if-none-match", "\"x\""),
        ("if-match", "\"6553f100.075bcd15-a\""),
        ("if-match", "W/\"6553f100.075bcd15-a\""),
        ("if-match", "*"),
        ("if-match", "\"x\""),
        ("if-modified-since", "Tue, 14 Nov 2023 22:13:20 GMT"),
        ("if-modified-since", "Tue, 14 Nov 2023 22:13:19 GMT"),
        ("if-unmodified-since", "Tue, 14 Nov 2023 22:13:20 GMT"),
        ("if-unmodified-since", "Tue, 14 Nov 2023 22:13:19 GMT"),
        ("if-modified-since", "yesterday"),
    ];
    for path in [
        "",
        "/",
        "/index.html",
        "/a.txt",
        "/a.txt/",
        "/a.txt/b",
        "/empty.css",
        "/b%20c.JS",
        "/noext",
        "/large.bin",
        "/sub",
        "/sub?q=1",
        "/sub/",
        "/sub//index.html",
        "/sub/deep",
        "/sub/deep/",
        "/sub/deep/x.m3u8",
        "/bare/",
        "/bare",
        "/none",
        "/none/",
        "/../a.txt",
        "/sub/../a.txt",
        "/%2e%2e/a.txt",
        "/./a.txt",
        "/%2Fa.txt",
        "/%00",
        "/%ff",
        "/a.txt%00",
    ] {
        for prefix in ["/dir", "/spa", "/one"] {
            let uri = format!("{prefix}{path}");
            for method in METHODS {
                asked.push(Asked::new(method, &uri));
            }
            for (name, value) in conditions {
                asked.push(Asked::new("GET", &uri).header(name, value));
                asked.push(Asked::new("HEAD", &uri).header(name, value));
            }
        }
    }
    let count = asked.len();
    let mut statuses: BTreeMap<u16, usize> = BTreeMap::new();
    for asked in asked {
        if let Some(status) = compare(&axum, &rattle_http, &asked).await {
            *statuses.entry(status).or_default() += 1;
        }
    }
    routes::remove(&files);
    println!("fallbacks, CORS, timeouts, files: {count} requests, by status {statuses:?}");
    let wanted = [200, 206, 304, 307, 404, 405, 412, 416, 418, 504];
    assert!(wanted.iter().all(|status| statuses.contains_key(status)));
}

/// Every file extension of the table in rattle_http, and some that aren't in it.
#[tokio::test]
async fn types_of_files() {
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../src/tower_http/mime_types.rs"
    );
    let source = std::fs::read_to_string(source).unwrap();
    let mut names: Vec<String> = Vec::new();
    for text in source
        .split('"')
        .skip(1)
        .step_by(2)
        .filter(|text| !text.contains('/'))
    {
        names.extend([format!("x.{text}"), format!("x.{}", text.to_uppercase())]);
    }
    assert!(names.len() > 2000);
    names.extend(["x.zzz", "x", ".mp4", "x.tar.gz", "x.mp4.", "x.é"].map(String::from));
    let dir = routes::files("types");
    for name in &names {
        let path = dir.join(name);
        std::fs::write(&path, "").unwrap();
        let real =
            axum::Router::new().route_service("/", tower_http::services::ServeFile::new(&path));
        let port = rattle_http::Router::new()
            .route_service("/", rattle_http::tower_http::services::ServeFile::new(&path));
        assert_eq!(
            compare(&real, &port, &Asked::new("GET", "/")).await,
            Some(200)
        );
    }
    routes::remove(&dir);
    println!("types of files: {} names", names.len());
}
