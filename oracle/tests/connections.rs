//! The same bytes to axum's server and to rattle_http's give the same bytes back.

use std::collections::BTreeMap;
use std::future::IntoFuture;
use std::time::Duration;

use oracle_http::random::{Random, scaled, seed};
use oracle_http::requests::{HEADS, request, requests_until_close};
use oracle_http::wire::{End, Seen, Servers, Step, talk, with_paused_clock};
use oracle_http::{port, real};

const LARGE: usize = 1 << 20;

fn sent(text: &str) -> Vec<Step> {
    vec![Step::Send(text.as_bytes().to_vec())]
}

/// Counts what was seen, for the report of a test.
#[derive(Default)]
struct Tally {
    cases: usize,
    responses: BTreeMap<String, usize>,
    ends: BTreeMap<String, usize>,
}

impl Tally {
    fn add(&mut self, seen: &Seen) {
        self.cases += 1;
        for part in seen.text.split("HTTP/1.").skip(1) {
            if let Some(status) = part.get(2..5).filter(|text| text.parse::<u16>().is_ok()) {
                *self.responses.entry(status.to_string()).or_default() += 1;
            }
        }
        *self.ends.entry(format!("{:?}", seen.end)).or_default() += 1;
    }

    fn print(&self, name: &str, seed: Option<u64>) {
        let seed = seed
            .map(|seed| format!("seed {seed}, "))
            .unwrap_or_default();
        let (cases, responses, ends) = (self.cases, &self.responses, &self.ends);
        println!("{name}: {seed}{cases} connections, responses {responses:?}, ends {ends:?}");
    }
}

/// Prints the first few differences of a test and fails if there were any.
#[derive(Default)]
struct Differences(usize);

impl Differences {
    fn add(&mut self, steps: &[Step], expected: &Seen, found: &Seen) {
        self.0 += 1;
        if self.0 > 4 {
            return;
        }
        println!("--- difference {}", self.0);
        let mut line = String::new();
        for step in steps {
            match step {
                Step::Send(bytes) => line.push_str(&bytes.escape_ascii().to_string()),
                step => line.push_str(&format!(" <{step:?}> ")),
            }
        }
        println!("{}", line.get(..900).unwrap_or(&line));
        for (name, seen) in [("axum", expected), ("rattle_http", found)] {
            let text = seen.text.get(..1500).unwrap_or(&seen.text);
            println!("{name:7} {:?} {} {text}", seen.end, seen.text.len());
        }
    }

    fn check(self) {
        assert_eq!(self.0, 0, "connections differ");
    }
}

async fn compare_all(name: &str, seed: Option<u64>, cases: Vec<Vec<Step>>) -> Tally {
    let servers = Servers::start();
    let mut tally = Tally::default();
    let mut differences = Differences::default();
    for steps in &cases {
        match servers.compare(steps, LARGE).await {
            Ok(seen) => tally.add(&seen),
            Err((expected, found)) => differences.add(steps, &expected, &found),
        }
    }
    tally.print(name, seed);
    differences.check();
    tally
}

const NEXT: &str = "GET /values/string HTTP/1.1\r\n\r\n";

#[test]
fn chosen_requests() {
    with_paused_clock(async {
        let mut cases: Vec<Vec<Step>> = Vec::new();
        for head in HEADS {
            cases.push(sent(head));
            // Another one right behind it, and one after the response.
            cases.push(sent(&format!("{head}{NEXT}")));
            let mut steps = sent(head);
            steps.extend([Step::Wait(1000), Step::Send(NEXT.as_bytes().to_vec())]);
            cases.push(steps.clone());
            steps.push(Step::End);
            cases.push(steps);
            // The client ends early.
            let mut steps = sent(head);
            steps.push(Step::End);
            cases.push(steps);
            // Byte by byte.
            let bytes = head.bytes().chain(NEXT.bytes());
            let steps = bytes.flat_map(|b| [Step::Send(vec![b]), Step::Wait(1)]);
            cases.push(steps.collect());
        }
        let tally = compare_all("chosen requests", None, cases).await;
        assert!(tally.responses.len() > 10);
    });
}

#[test]
fn every_early_end() {
    with_paused_clock(async {
        let mut cases: Vec<Vec<Step>> = Vec::new();
        for whole in [
            "POST /bodies/read HTTP/1.1\r\nte: x\r\ncontent-length: 12\r\n\r\nabcdefghijkl",
            "POST /bodies/read HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n5;a=b\r\nabcde\r\nA\r\n0123456789\r\n0\r\nx-t: 1\r\n\r\n",
            "POST /bodies/slow/3 HTTP/1.1\r\nexpect: 100-continue\r\ncontent-length: 4\r\n\r\nabcd",
            "\r\nGET /bodies/slowly/3/3 HTTP/1.1\r\n\r\nGET /values/text HTTP/1.1\r\n\r\n",
        ] {
            for at in 0..=whole.len() {
                let first = whole.as_bytes()[..at].to_vec();
                let rest = whole.as_bytes()[at..].to_vec();
                cases.push(vec![Step::Send(first.clone()), Step::End]);
                cases.push(vec![Step::Send(first.clone()), Step::Wait(1), Step::End]);
                cases.push(vec![Step::Send(first.clone()), Step::Wait(100), Step::End]);
                cases.push(vec![Step::Send(first), Step::Wait(100), Step::Send(rest)]);
            }
        }
        compare_all("every early end", None, cases).await;
    });
}

/// What the client and the handler say of the connection, in every combination.
#[test]
fn every_connection_header() {
    with_paused_clock(async {
        let mut cases: Vec<Vec<Step>> = Vec::new();
        for lines in ["-", "x", "close", "CLOSE", "keep-alive", "x;close", "x;keep-alive", "close;keep-alive", "x,%20Keep-Alive", "upgrade,close"] {
            for is_old in [false, true] {
                for status in [200, 101, 204, 404] {
                    for version in ["1.1", "1.0"] {
                        for line in ["", "connection: close\r\n", "connection: keep-alive\r\n", "connection: x\r\nconnection: keep-alive\r\n"] {
                            let head = format!("GET /values/says/{lines}/{is_old}/{status} HTTP/{version}\r\n{line}\r\n");
                            cases.push(sent(&format!("{head}{NEXT}")));
                        }
                    }
                }
            }
        }
        let tally = compare_all("every connection header", None, cases).await;
        assert!(tally.ends.len() == 2);
    });
}

/// HTTP/2's preface and what looks like it, cut at every place and at every two places.
#[test]
fn every_cut_of_the_preface() {
    with_paused_clock(async {
        const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
        let settings = b"\0\0\0\x04\0\0\0\0\0";
        let mut texts: Vec<Vec<u8>> = Vec::new();
        for before in ["", "\n", "\r\n", "\r\n\r\n", "\n\r\n", "\r", " "] {
            for after in [&b""[..], settings, NEXT.as_bytes()] {
                texts.push([before.as_bytes(), PREFACE, after].concat());
            }
        }
        // One byte is another one, or is missing, or what follows is a request.
        for at in 0..PREFACE.len() {
            for other in [b'x', b'1', b' ', b'\r', b'\n'] {
                let mut text = PREFACE.to_vec();
                text[at] = other;
                texts.push(text);
            }
            let mut text = PREFACE.to_vec();
            text.remove(at);
            texts.push(text);
            texts.push([&PREFACE[..at], NEXT.as_bytes()].concat());
        }
        texts.push(b"PRI * HTTP/1.1\r\n\r\nSM\r\n\r\n".to_vec());
        texts.push(b"PRI /values/text HTTP/1.1\r\n\r\n".to_vec());
        let send = |bytes: &[u8]| Step::Send(bytes.to_vec());
        let mut cases: Vec<Vec<Step>> = Vec::new();
        for (number, text) in texts.iter().enumerate() {
            for at in 0..=text.len() {
                let (first, rest) = text.split_at(at);
                cases.push(vec![send(first), Step::Wait(1), send(rest)]);
                cases.push(vec![send(first), Step::Wait(1), Step::End]);
                // All pairs of cuts for the preface itself, with and without line breaks before it.
                if number % 3 == 0 && number < 21 {
                    for next in 0..=rest.len() {
                        let (second, third) = rest.split_at(next);
                        cases.push(vec![send(first), Step::Wait(1), send(second), Step::Wait(1), send(third)]);
                    }
                }
            }
            cases.push(text.iter().flat_map(|b| [Step::Send(vec![*b]), Step::Wait(1)]).collect());
        }
        let tally = compare_all("every cut of the preface", None, cases).await;
        // Some are closed without an answer, and some get one.
        assert!(tally.responses["400"] > 1000 && tally.responses.contains_key("200"));
    });
}

#[test]
fn sizes_at_the_limits() {
    with_paused_clock(async {
        let mut cases: Vec<Vec<Step>> = Vec::new();
        for count in [0, 98, 99, 100, 101, 150] {
            let lines: String = (0..count).map(|i| format!("x-{i}: {i}\r\n")).collect();
            cases.push(sent(&format!(
                "GET /params/head HTTP/1.1\r\n{lines}\r\n{NEXT}"
            )));
            let head = "POST /bodies/read HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n";
            cases.push(sent(&format!("{head}1\r\na\r\n0\r\n{lines}\r\n{NEXT}")));
        }
        for size in [
            100, 8_000, 8_192, 16_000, 65_534, 65_535, 65_536, 400_000, 417_000, 418_000,
        ] {
            let long = "x".repeat(size);
            for text in [
                format!("GET /{long} HTTP/1.1\r\n\r\n{NEXT}"),
                format!("GET /values/text?{long} HTTP/1.1\r\n\r\n{NEXT}"),
                format!("GET /values/text HTTP/1.1\r\nx: {long}\r\n\r\n{NEXT}"),
                format!("GET /values/text HTTP/1.1\r\n{long}: x\r\n\r\n{NEXT}"),
                format!("{long} /values/text HTTP/1.1\r\n\r\n{NEXT}"),
                format!(
                    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: {size}\r\n\r\n{long}{NEXT}"
                ),
                format!(
                    "POST /bodies/ignore HTTP/1.1\r\ncontent-length: {size}\r\n\r\n{long}{NEXT}"
                ),
                format!(
                    "POST /bodies/collect HTTP/1.1\r\ncontent-length: {size}\r\n\r\n{long}{NEXT}"
                ),
                format!(
                    "POST /bodies/read HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n{size:x}\r\n{long}\r\n0\r\n\r\n{NEXT}"
                ),
                format!(
                    "POST /bodies/read HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n1;{long}\r\na\r\n0\r\n\r\n{NEXT}"
                ),
                format!(
                    "POST /bodies/read HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n1\r\na\r\n0\r\nx: {long}\r\n\r\n{NEXT}"
                ),
            ] {
                cases.push(sent(&text));
            }
        }
        // Beyond the limit of the extractors.
        let size = 2 * 1024 * 1024;
        for size in [size, size + 1, 3 * size] {
            let long = "x".repeat(size);
            for path in ["bytes", "large", "read", "small"] {
                let head = format!("POST /bodies/{path} HTTP/1.1\r\n");
                cases.push(sent(&format!(
                    "{head}content-length: {size}\r\n\r\n{long}{NEXT}"
                )));
                let chunked = format!("{head}transfer-encoding: chunked\r\n\r\n{size:x}\r\n");
                cases.push(sent(&format!("{chunked}{long}\r\n0\r\n\r\n{NEXT}")));
            }
        }
        // Responses larger than what may wait to be sent.
        for (count, size) in [(1, 500_000), (100, 10_000), (3, 417_792), (2000, 1)] {
            for kind in ["stream", "slowly"] {
                let head = format!("GET /bodies/{kind}/{count}/{size} HTTP/1.1\r\n\r\n");
                cases.push(sent(&format!("{head}{NEXT}")));
            }
        }
        let tally = compare_all("sizes at the limits", None, cases).await;
        assert!(tally.responses.contains_key("431") && tally.responses.contains_key("414"));
    });
}

/// Cuts `bytes` into a few pieces that arrive one after the other.
fn in_pieces(random: &mut Random, bytes: &[u8]) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    let mut rest = bytes;
    let count = if random.one_in(3) {
        1
    } else {
        random.below(6) + 1
    };
    for _ in 1..count {
        let (piece, more) = rest.split_at(random.below(rest.len() + 1));
        steps.push(Step::Send(piece.to_vec()));
        if !random.one_in(4) {
            steps.push(Step::Wait(random.below(8) as u64));
        }
        rest = more;
    }
    steps.push(Step::Send(rest.to_vec()));
    match random.below(4) {
        0 => steps.push(Step::End),
        1 => steps.extend([Step::Wait(random.below(5) as u64), Step::End]),
        _ => {}
    }
    steps
}

#[test]
fn generated_pipelines() {
    with_paused_clock(async {
        let seed = seed(41);
        let mut random = Random::new(seed);
        let mut cases: Vec<Vec<Step>> = Vec::new();
        for _ in 0..scaled(30_000) {
            let count = random.below(5) + 1;
            let bytes: Vec<u8> = (0..count).flat_map(|_| request(&mut random)).collect();
            cases.push(in_pieces(&mut random, &bytes));
        }
        compare_all("generated pipelines", Some(seed), cases).await;
    });
}

#[test]
fn damaged_requests() {
    with_paused_clock(async {
        let seed = seed(42);
        let mut random = Random::new(seed);
        let mut cases: Vec<Vec<Step>> = Vec::new();
        for _ in 0..scaled(60_000) {
            let mut bytes = request(&mut random);
            random.damage(
                &mut bytes,
                b"\r\n\r\n :;,/?%#\"\0\x7f\xff\t0159aAfFxhHtTpP.-+=",
            );
            if random.one_in(2) {
                bytes.extend_from_slice(NEXT.as_bytes());
            }
            cases.push(in_pieces(&mut random, &bytes));
        }
        let tally = compare_all("damaged requests", Some(seed), cases).await;
        assert!(tally.responses["400"] > 1000);
    });
}

/// A client that is slow to read, so that the server has to wait with its writes.
#[test]
fn small_buffers() {
    with_paused_clock(async {
        let seed = seed(43);
        let mut random = Random::new(seed);
        let servers = Servers::start();
        let mut tally = Tally::default();
        let mut differences = Differences::default();
        let (mut stalls, mut losses) = (0, 0);
        for _ in 0..scaled(3_000) {
            let count = random.below(4) + 1;
            let mut bytes: Vec<u8> = (0..count).flat_map(|_| request(&mut random)).collect();
            bytes.extend_from_slice(
                b"GET /bodies/stream/20/50 HTTP/1.1\r\nconnection: close\r\n\r\n",
            );
            let steps = vec![Step::Send(bytes)];
            let buffer = random.pick(&[1, 7, 64, 500]);
            match servers.compare(&steps, buffer).await {
                // The only response that ends early on purpose.
                Ok(seen) if seen.is_whole || seen.text.ends_with("\\r\\n4\\r\\nsome\\r\\n") => {
                    tally.add(&seen);
                }
                Ok(seen) => differences.add(&steps, &seen, &seen),
                // hyper may miss a request that came while it handled another one, and may close
                // the connection before it sent all of a response.
                Err((expected, found))
                    if found.is_whole
                        && found.end == End::Closed
                        && found.text.starts_with(&expected.text) =>
                {
                    if expected.end == End::Open {
                        stalls += 1;
                    } else {
                        losses += 1;
                    }
                }
                Err((expected, found)) => differences.add(&steps, &expected, &found),
            }
        }
        println!("small buffers: axum stalled {stalls} times and lost output {losses} times");
        tally.print("small buffers", Some(seed));
        differences.check();
    });
}

/// Over sockets. Only what doesn't end with unread input, which would lose output on its way.
#[test]
fn loopback_sockets() {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    let runtime = runtime.worker_threads(4).enable_all().build().unwrap();
    runtime.block_on(async {
        let listen = || tokio::net::TcpListener::bind("127.0.0.1:0");
        let (one, two) = (listen().await.unwrap(), listen().await.unwrap());
        let expected_at = one.local_addr().unwrap();
        let found_at = two.local_addr().unwrap();
        tokio::spawn(axum::serve(one, real::app()).into_future());
        tokio::spawn(rattle_http::serve(two, port::app()).into_future());
        let seed = seed(44);
        let mut random = Random::new(seed);
        let mut tally = Tally::default();
        let mut differences = Differences::default();
        let count = scaled(3_000);
        for _ in 0..count / 50 {
            let mut running = Vec::new();
            for _ in 0..50 {
                let bytes = requests_until_close(&mut random);
                let steps = vec![Step::Send(bytes)];
                running.push(tokio::spawn(async move {
                    let connect = tokio::net::TcpStream::connect;
                    let patience = Duration::from_secs(5);
                    let expected = talk(connect(expected_at).await.unwrap(), &steps, patience);
                    let found = talk(connect(found_at).await.unwrap(), &steps, patience);
                    let (expected, found) = tokio::join!(expected, found);
                    (steps, expected, found)
                }));
            }
            for one in running {
                let (steps, expected, found) = one.await.unwrap();
                if expected == found {
                    assert_ne!(expected.end, End::Open);
                    tally.add(&expected);
                } else {
                    differences.add(&steps, &expected, &found);
                }
            }
        }
        tally.print("loopback sockets", Some(seed));
        differences.check();
    });
}
