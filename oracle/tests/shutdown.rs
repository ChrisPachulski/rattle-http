//! Graceful shutdown, dropped servers, and files over sockets, on axum and on rattle_http.

use std::future::{Future, IntoFuture};
use std::io;
use std::pin::Pin;
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::time::Instant;

use oracle_http::random::{Random, scaled, seed};
use oracle_http::routes;
use oracle_http::wait::wait;
use oracle_http::wire::{Connector, End, Seen, Step, Streams, streams, talk, with_paused_clock};
use oracle_http::{port, real};

type Server = Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;

fn on_axum(streams: Streams, signal: oneshot::Receiver<()>) -> Server {
    let server = axum::serve(streams, real::app());
    let server = server.with_graceful_shutdown(async { signal.await.unwrap_or(()) });
    Box::pin(server.into_future())
}

fn on_rattle_http(streams: Streams, signal: oneshot::Receiver<()>) -> Server {
    let server = rattle_http::serve(streams, port::app());
    let server = server.with_graceful_shutdown(async { signal.await.unwrap_or(()) });
    Box::pin(server.into_future())
}

/// What several clients see, and after how many milliseconds the server ends, if the signal comes
/// at `at`.
async fn run(
    server: fn(Streams, oneshot::Receiver<()>) -> Server,
    clients: &[Vec<Step>],
    at: u64,
) -> (Vec<Seen>, u128) {
    let (connector, streams): (Connector, Streams) = streams();
    let (signal, is_signaled) = oneshot::channel();
    let start = Instant::now();
    let server = tokio::spawn(server(streams, is_signaled));
    let mut running = Vec::new();
    for steps in clients {
        let io = connector.connect(1 << 16);
        let steps = steps.clone();
        running.push(tokio::spawn(async move {
            talk(io, &steps, Duration::from_secs(90)).await
        }));
    }
    wait(at).await;
    signal.send(()).unwrap();
    server.await.unwrap().unwrap();
    let ended = start.elapsed().as_millis();
    let mut seen = Vec::new();
    for one in running {
        seen.push(one.await.unwrap());
    }
    (seen, ended)
}

fn client(random: &mut Random) -> Vec<Step> {
    const REQUESTS: [&str; 12] = [
        "GET /values/text HTTP/1.1\r\n\r\n",
        "GET /values/text HTTP/1.0\r\nconnection: keep-alive\r\n\r\n",
        "GET /bodies/slow/20 HTTP/1.1\r\n\r\n",
        "GET /bodies/slowly/20/5 HTTP/1.1\r\n\r\n",
        "GET /bodies/stream/2/5 HTTP/1.1\r\n\r\n",
        "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 5\r\n\r\nabcde",
        "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 5\r\n\r\nab",
        "POST /bodies/ignore HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n2\r\nab\r\n",
        "GET /values/te",
        "\r\n",
        "",
        "GET /bodies/slow/8 HTTP/1.1\r\n\r\nGET /values/text HTTP/1.1\r\n\r\n",
    ];
    let mut steps: Vec<Step> = Vec::new();
    for _ in 0..random.below(4) {
        if random.one_in(2) {
            steps.push(Step::Wait(2 * random.below(8) as u64));
        }
        steps.push(Step::Send(random.pick(&REQUESTS).as_bytes().to_vec()));
    }
    // Otherwise the server would wait for ever for what never comes.
    steps.extend([Step::Wait(2 * random.below(30) as u64), Step::End]);
    steps
}

#[test]
fn graceful_shutdown() {
    with_paused_clock(async {
        let seed = seed(51);
        let mut random = Random::new(seed);
        let count = scaled(2_000);
        let (mut clients, mut cut, mut waited) = (0, 0, 0);
        for _ in 0..count {
            let all: Vec<Vec<Step>> = (0..random.below(4)).map(|_| client(&mut random)).collect();
            // Never when something else happens, since axum picks which of both it does first.
            let at = 2 * random.below(25) as u64 + 1;
            let expected = run(on_axum, &all, at).await;
            let found = run(on_rattle_http, &all, at).await;
            assert_eq!(found, expected, "signal after {at} ms, {all:?}");
            clients += all.len();
            cut += expected
                .0
                .iter()
                .filter(|seen| seen.text.contains("connection: close"))
                .count();
            waited += usize::from(expected.1 > u128::from(at) + 1);
        }
        println!(
            "graceful shutdown: seed {seed}, {count} servers with {clients} clients, {cut} told to \
             close, {waited} servers waited for a request"
        );
        assert!(cut > count / 10 && waited > count / 10);
    });
}

/// Connections go on if the server is dropped, and new ones aren't accepted.
#[test]
fn dropped_server() {
    with_paused_clock(async {
        let mut seen = Vec::new();
        for server in [on_axum, on_rattle_http] {
            let (connector, streams) = streams();
            let (signal, is_signaled) = oneshot::channel();
            let server = tokio::spawn(server(streams, is_signaled));
            let io = connector.connect(1 << 16);
            let request = || Step::Send(b"GET /values/text HTTP/1.1\r\n\r\n".to_vec());
            let steps = [
                request(),
                Step::Wait(50),
                request(),
                Step::Wait(50),
                Step::End,
            ];
            let client =
                tokio::spawn(async move { talk(io, &steps, Duration::from_secs(1)).await });
            wait(20).await;
            server.abort();
            seen.push(client.await.unwrap());
            drop(signal);
        }
        assert_eq!(seen[0], seen[1]);
        assert_eq!(seen[0].text.matches("200 OK").count(), 2);
        println!("dropped server: 1 connection each");
    });
}

fn socket_runtime() -> tokio::runtime::Runtime {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    runtime.worker_threads(4).enable_all().build().unwrap()
}

#[test]
fn shutdown_of_a_listener() {
    socket_runtime().block_on(async {
        for is_axum in [true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let (signal, is_signaled) = oneshot::channel::<()>();
            let signaled = async { is_signaled.await.unwrap_or(()) };
            let (at, server): (_, Server) = if is_axum {
                let server = axum::serve(listener, real::app()).with_graceful_shutdown(signaled);
                (server.local_addr().unwrap(), Box::pin(server.into_future()))
            } else {
                let server = rattle_http::serve(listener, port::app()).with_graceful_shutdown(signaled);
                (server.local_addr().unwrap(), Box::pin(server.into_future()))
            };
            let server = tokio::spawn(server);
            let slow = TcpStream::connect(at).await.unwrap();
            let steps = [Step::Send(
                b"GET /bodies/slow/300 HTTP/1.1\r\n\r\n".to_vec(),
            )];
            let client =
                tokio::spawn(async move { talk(slow, &steps, Duration::from_secs(5)).await });
            wait(100).await;
            signal.send(()).unwrap();
            wait(50).await;
            assert!(!server.is_finished());
            assert!(TcpStream::connect(at).await.is_err());
            server.await.unwrap().unwrap();
            let seen = client.await.unwrap();
            assert_eq!(seen.end, End::Closed);
            assert!(seen.text.contains("connection: close"), "{seen:?}");
            assert!(seen.text.ends_with("after 300 with 0"), "{seen:?}");
        }
        println!("shutdown of a listener: 1 connection each");
    });
}

#[test]
fn files_cors_and_timeouts_over_sockets() {
    let files = routes::files("sockets");
    socket_runtime().block_on(async {
        let listen = || TcpListener::bind("127.0.0.1:0");
        let (one, two) = (listen().await.unwrap(), listen().await.unwrap());
        let (expected_at, found_at) = (one.local_addr().unwrap(), two.local_addr().unwrap());
        tokio::spawn(axum::serve(one, real::other_app(&files)).into_future());
        tokio::spawn(rattle_http::serve(two, port::other_app(&files)).into_future());
        let mut count = 0;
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
            "/no",
        ] {
            for method in ["GET", "HEAD", "POST", "OPTIONS"] {
                for line in [
                    "",
                    "range: bytes=5-1000\r\n",
                    "origin: https://a.example\r\n",
                ] {
                    let head =
                        format!("{method} {path} HTTP/1.1\r\nconnection: close\r\n{line}\r\n");
                    let steps = [Step::Send(head.into_bytes())];
                    let patience = Duration::from_secs(5);
                    let io = TcpStream::connect(expected_at).await.unwrap();
                    let expected = talk(io, &steps, patience).await;
                    let io = TcpStream::connect(found_at).await.unwrap();
                    let found = talk(io, &steps, patience).await;
                    assert_eq!(found, expected, "{method} {path} {line}");
                    assert_eq!(expected.end, End::Closed);
                    count += 1;
                }
            }
        }
        println!("files, CORS, timeouts over sockets: {count} connections");
    });
    routes::remove(&files);
}
