//! The program in `src/main.rs`, which is rattle_http on rattle_rt, against axum on tokio, over sockets.
//! It is the one that cargo built, or the one at the path in `SERVER`, such as Rattle's.

use std::future::IntoFuture;
use std::io::Read;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use oracle_http::random::{Random, scaled, seed};
use oracle_http::requests::{HEADS, request, requests_until_close};
use oracle_http::wait::wait;
use oracle_http::wire::{End, Seen, Step, talk};
use oracle_http::{real, routes};
use oracle_http_server::Program;

fn start(files: &Path) -> Program {
    let built = env!("CARGO_BIN_EXE_oracle_http_server");
    let path = std::env::var_os("SERVER").unwrap_or(built.into());
    println!("server: {}", path.display());
    Program::start(&path, files)
}

/// axum with `app` and with `other_app`.
async fn start_axum(files: &Path) -> [SocketAddr; 2] {
    let one = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let two = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addresses = [one.local_addr().unwrap(), two.local_addr().unwrap()];
    tokio::spawn(axum::serve(one, real::app()).into_future());
    tokio::spawn(axum::serve(two, real::other_app(files)).into_future());
    addresses
}

/// If a server closes a connection without reading all, what it sent before may get lost.
fn is_same(expected: &Seen, found: &Seen) -> bool {
    if expected.end == End::Failed || found.end == End::Failed {
        return expected.text.starts_with(&found.text) || found.text.starts_with(&expected.text);
    }
    expected == found
}

fn print_difference(steps: &[Step], expected: &Seen, found: &Seen) {
    print!("---");
    for step in steps {
        match step {
            Step::Send(bytes) => print!(" {}", bytes[..bytes.len().min(600)].escape_ascii()),
            step => print!(" <{step:?}>"),
        }
    }
    println!();
    for (name, seen) in [("axum", expected), ("rattle_http", found)] {
        let text = seen.text.get(..1500).unwrap_or(&seen.text);
        println!("{name:7} {:?} {} {text}", seen.end, seen.text.len());
    }
}

/// Each on a connection of its own.
fn sent(cases: Vec<Vec<u8>>) -> Vec<Vec<Step>> {
    cases
        .into_iter()
        .map(|bytes| vec![Step::Send(bytes)])
        .collect()
}

/// Every wait takes `slower` times as long.
async fn ask_both(real: SocketAddr, port: SocketAddr, steps: &[Step], slower: u64) -> (Seen, Seen) {
    let steps: Vec<Step> = steps
        .iter()
        .map(|step| match step {
            Step::Wait(time) => Step::Wait(time * slower),
            step => step.clone(),
        })
        .collect();
    let patience = Duration::from_millis(700 * slower);
    let expected = talk(TcpStream::connect(real).await.unwrap(), &steps, patience);
    let found = talk(TcpStream::connect(port).await.unwrap(), &steps, patience);
    tokio::join!(expected, found)
}

async fn compare_all(name: &str, real: SocketAddr, port: SocketAddr, cases: Vec<Vec<Step>>) {
    let (mut cut, mut open, mut late, mut different) = (0, 0, 0, 0);
    let count = cases.len();
    let mut cases = cases.into_iter();
    loop {
        let some: Vec<Vec<Step>> = cases.by_ref().take(64).collect();
        if some.is_empty() {
            break;
        }
        let mut running = Vec::new();
        for steps in some {
            running.push(tokio::spawn(async move {
                let (expected, found) = ask_both(real, port, &steps, 1).await;
                (steps, expected, found)
            }));
        }
        for one in running {
            let (steps, mut expected, mut found) = one.await.unwrap();
            // On a busy machine one of them may not be done when the next piece comes, which changes
            // the outcome. Alone and with more time that doesn't happen.
            for _ in 0..3 {
                if is_same(&expected, &found) || !steps.iter().any(|s| matches!(s, Step::Wait(_))) {
                    break;
                }
                late += 1;
                (expected, found) = ask_both(real, port, &steps, 10).await;
            }
            cut += usize::from(expected.end == End::Failed || found.end == End::Failed);
            open += usize::from(expected.end == End::Open);
            if !is_same(&expected, &found) {
                different += 1;
                if different < 5 {
                    print_difference(&steps, &expected, &found);
                }
            }
        }
    }
    println!("{name}: {count} connections, {open} left open, {cut} cut off, {late} repeated");
    assert_eq!(different, 0, "connections differ");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_answers() {
    let files = routes::files("server");
    let program = start(&files);
    let [port, other_port] = program.addresses;
    let [real, other_real] = start_axum(&files).await;

    let next = "GET /values/string HTTP/1.1\r\n\r\n";
    let mut cases: Vec<Vec<u8>> = Vec::new();
    for head in HEADS {
        cases.push(head.as_bytes().to_vec());
        cases.push(format!("{head}{next}").into_bytes());
    }
    compare_all("chosen requests", real, port, sent(cases)).await;

    let mut cases: Vec<Vec<u8>> = Vec::new();
    for path in [
        "/params/query?page=1&all=true&sort=a+b%21&ratio=-1.5e3&kind=show&from-x=-128",
        "/params/query?page=x",
        "/params/pair/a%20b/7",
        "/params/struct/1/movie",
        "/params/struct/1/none",
        "/params/map/a/b",
        "/nested/plain/a?b",
        "/nested/by/1/2",
        "/nested/fallback/y",
        "/numbered/number",
        "/guarded/text",
        "/values/json",
        "/values/headermap",
        "/bodies/stream/40/7000",
        "/bodies/slowly/9/9",
    ] {
        for method in ["GET", "HEAD", "POST"] {
            cases.push(format!("{method} {path} HTTP/1.1\r\nx-caller: me\r\n\r\n").into_bytes());
        }
    }
    let long = format!("[{}1.5e300]", "\"é \\\"\\n\",{\"a\":-7},".repeat(4000));
    for (path, body) in [
        (
            "json",
            "{\"id\":1,\"name\":\"a\",\"tags\":[\"b\"],\"ratio\":0.1}",
        ),
        ("json", "{\"id\":1,\"name\":7}"),
        ("json", "{\"id\":1"),
        ("jsonwhy", "[1,\"a\",[],null]"),
        ("jsonvalue", long.as_str()),
    ] {
        let head = format!("POST /bodies/{path} HTTP/1.1\r\ncontent-type: application/json\r\n");
        let length = body.len();
        cases.push(format!("{head}content-length: {length}\r\n\r\n{body}").into_bytes());
    }
    compare_all("extractors", real, port, sent(cases)).await;

    let mut cases: Vec<Vec<u8>> = Vec::new();
    for path in [
        "/dir/",
        "/dir/a.txt",
        "/dir/large.bin",
        "/dir/empty.css",
        "/dir/none",
        "/dir/sub",
        "/spa/none",
        "/spa/sub/deep/x.m3u8",
        "/one",
        "/fast",
        "/slow",
        "/cors",
        "/open",
        "/several",
        "/post",
        "/no",
    ] {
        for method in ["GET", "HEAD", "OPTIONS"] {
            for line in [
                "",
                "range: bytes=5-1000\r\n",
                "origin: https://a.example\r\n",
            ] {
                cases.push(format!("{method} {path} HTTP/1.1\r\n{line}\r\n").into_bytes());
            }
        }
    }
    compare_all("files, CORS, timeouts", other_real, other_port, sent(cases)).await;

    let seed = seed(71);
    let mut random = Random::new(seed);
    let mut cases: Vec<Vec<u8>> = Vec::new();
    for _ in 0..scaled(2_000) {
        let count = random.below(4) + 1;
        let mut bytes: Vec<u8> = (0..count).flat_map(|_| request(&mut random)).collect();
        if random.one_in(2) {
            random.damage(
                &mut bytes,
                b"\r\n\r\n :;,/?%#\"\0\x7f\xff\t0159aAfFxhHtTpP.-+=",
            );
        }
        cases.push(bytes);
    }
    compare_all(
        &format!("generated requests, seed {seed}"),
        real,
        port,
        sent(cases),
    )
    .await;

    // The cases of loopback_sockets in oracle_http, where rattle_http is on tokio.
    let seed = oracle_http::random::seed(44);
    let mut closing = Random::new(seed);
    let cases: Vec<Vec<u8>> = (0..scaled(3_000))
        .map(|_| requests_until_close(&mut closing))
        .collect();
    let name = format!("requests until the connection closes, seed {seed}");
    compare_all(&name, real, port, sent(cases)).await;

    // The same in pieces, and with an early end. The times are far apart, so that both servers have
    // done all they can before the next piece, and nothing here takes time on its own.
    let mut cases: Vec<Vec<Step>> = Vec::new();
    while cases.len() < scaled(1_500) {
        let count = random.below(4) + 1;
        let mut bytes: Vec<u8> = (0..count).flat_map(|_| request(&mut random)).collect();
        let text = String::from_utf8_lossy(&bytes);
        if text.contains("slow") || text.contains("fails") {
            continue;
        }
        if random.one_in(3) {
            bytes.truncate(random.below(bytes.len()));
        }
        let mut steps: Vec<Step> = Vec::new();
        let mut rest = bytes.as_slice();
        for _ in 0..random.below(4) {
            let (piece, more) = rest.split_at(random.below(rest.len() + 1));
            steps.extend([Step::Send(piece.to_vec()), Step::Wait(30)]);
            rest = more;
        }
        steps.push(Step::Send(rest.to_vec()));
        if random.one_in(2) {
            steps.extend([Step::Wait(30), Step::End]);
        }
        cases.push(steps);
    }
    compare_all("requests in pieces", real, port, cases).await;

    let mut cases: Vec<Vec<u8>> = Vec::new();
    for size in [70_000, 2_097_152, 2_097_153, 5_000_000] {
        let long = "x".repeat(size);
        for path in ["bytes", "large", "read", "collect", "ignore", "small"] {
            let head = format!("POST /bodies/{path} HTTP/1.1\r\n");
            cases.push(format!("{head}content-length: {size}\r\n\r\n{long}{next}").into_bytes());
            let head = format!("{head}transfer-encoding: chunked\r\n\r\n{size:x}\r\n");
            cases.push(format!("{head}{long}\r\n0\r\n\r\n{next}").into_bytes());
        }
        cases.push(format!("GET /{long} HTTP/1.1\r\n\r\n").into_bytes());
        cases.push(format!("GET /bodies/stream/9/{size} HTTP/1.1\r\n\r\n").into_bytes());
    }
    compare_all("large bodies", real, port, sent(cases)).await;
    drop(program);
    routes::remove(&files);
}

/// The body that a client gets that starts to read late, so that the server has to wait with its
/// writes.
async fn read_late(address: SocketAddr) -> Vec<u8> {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let request = b"GET /bodies/stream/300/100000 HTTP/1.1\r\nconnection: close\r\n\r\n";
    stream.write_all(request).await.unwrap();
    wait(300).await;
    let mut all: Vec<u8> = Vec::new();
    stream.read_to_end(&mut all).await.unwrap();
    let head = all.windows(4).position(|four| four == b"\r\n\r\n");
    all.split_off(head.unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_readers() {
    let files = routes::files("slow_readers");
    let program = start(&files);
    let port = program.addresses[0];
    let real = start_axum(&files).await[0];
    let expected = read_late(real).await;
    assert!(expected.len() > 30_000_000);
    let running: Vec<_> = (0..8).map(|_| tokio::spawn(read_late(port))).collect();
    for one in running {
        assert!(one.await.unwrap() == expected);
    }
    println!(
        "slow readers: 8 connections with {} bytes each",
        expected.len()
    );
    drop(program);
    routes::remove(&files);
}

/// What clients see of a server that is told to stop 150 ms after they connected.
async fn see_the_end(address: SocketAddr, stop: impl FnOnce()) -> Vec<Seen> {
    let get = |path: &str| Step::Send(format!("GET {path} HTTP/1.1\r\n\r\n").into_bytes());
    let half = b"POST /bodies/bytes HTTP/1.1\r\ncontent-length: 6\r\n\r\nabc".to_vec();
    let clients: Vec<Vec<Step>> = vec![
        vec![get("/values/text")],
        vec![get("/bodies/slow/400")],
        vec![get("/bodies/slow/400"), get("/values/text")],
        vec![get("/bodies/slowly/300/5")],
        vec![
            Step::Send(half),
            Step::Wait(300),
            Step::Send(b"def".to_vec()),
        ],
        vec![Step::Wait(1)],
    ];
    let mut running = Vec::new();
    for steps in clients {
        running.push(tokio::spawn(async move {
            let stream = TcpStream::connect(address).await.unwrap();
            talk(stream, &steps, Duration::from_secs(10)).await
        }));
    }
    wait(150).await;
    stop();
    let mut seen = Vec::new();
    for one in running {
        seen.push(one.await.unwrap());
    }
    seen
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn graceful_shutdown() {
    let files = routes::files("shutdown");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let real = listener.local_addr().unwrap();
    let (tell, stop) = tokio::sync::oneshot::channel::<()>();
    let server = axum::serve(listener, real::app());
    let server = server.with_graceful_shutdown(async { stop.await.unwrap() });
    let server = tokio::spawn(server.into_future());
    let expected = see_the_end(real, || tell.send(()).unwrap()).await;
    server.await.unwrap().unwrap();

    let mut program = start(&files);
    let address = program.addresses[0];
    let found = see_the_end(address, || program.tell_to_stop()).await;
    assert_eq!(found, expected);
    assert!(expected.iter().all(|seen| seen.end == End::Closed));
    let mut rest = String::new();
    program.output.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "done\n");
    assert!(program.child.wait().unwrap().success());
    println!(
        "graceful shutdown: {} connections, and the program ended",
        found.len()
    );
    routes::remove(&files);
}
