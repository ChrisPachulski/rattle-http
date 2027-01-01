//! Raw requests: chosen ones, right and wrong, and generated ones that are right.

use crate::random::Random;

pub const HEADS: &[&str] = &[
    "GET /values/text HTTP/1.1\r\nhost: h\r\n\r\n",
    "GET /values/text HTTP/1.1\r\n\r\n",
    "GET /values/text HTTP/1.0\r\n\r\n",
    "GET /values/text HTTP/1.0\r\nconnection: keep-alive\r\n\r\n",
    "GET /values/text HTTP/1.0\r\nconnection: Keep-Alive, x\r\n\r\n",
    "GET /values/text HTTP/1.1\r\nconnection: close\r\n\r\n",
    "GET /values/text HTTP/1.1\r\nconnection: x, CLOSE\r\n\r\n",
    "GET /values/text HTTP/1.1\r\nconnection: keep-alive\r\nconnection: close\r\n\r\n",
    "GET /values/text HTTP/1.1\nhost: h\n\n",
    "\r\n\r\nGET /values/text HTTP/1.1\r\n\r\n",
    "\n\nGET /values/text HTTP/1.1\r\n\r\n",
    " GET /values/text HTTP/1.1\r\n\r\n",
    "GET  /values/text HTTP/1.1\r\n\r\n",
    "GET /values/text  HTTP/1.1\r\n\r\n",
    "GET /values/text HTTP/1.1 \r\n\r\n",
    "GET /values/text HTTP/1.2\r\n\r\n",
    "GET /values/text HTTP/2.0\r\n\r\n",
    "GET /values/text HTTP/0.9\r\n\r\n",
    "GET /values/text\r\n\r\n",
    "GET /values/text http/1.1\r\n\r\n",
    "GET\r\n\r\n",
    "get /values/text HTTP/1.1\r\n\r\n",
    "G(T /values/text HTTP/1.1\r\n\r\n",
    "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n",
    "PRI * HTTP/2.0\r\n\r\nXX\r\n\r\n",
    "PRI",
    "GET values/text HTTP/1.1\r\n\r\n",
    "GET http://h/values/text HTTP/1.1\r\n\r\n",
    "GET /values/te\x7fxt HTTP/1.1\r\n\r\n",
    "GET /values/<> HTTP/1.1\r\n\r\n",
    "GET /values/é HTTP/1.1\r\n\r\n",
    "GET /values/text#x HTTP/1.1\r\n\r\n",
    "GET /params/head?a=\"b\" HTTP/1.1\r\n\r\n",
    "OPTIONS * HTTP/1.1\r\n\r\n",
    "CONNECT h:80 HTTP/1.1\r\n\r\n",
    "CONNECT /values/text HTTP/1.1\r\n\r\n",
    "HEAD /values/text HTTP/1.1\r\n\r\n",
    "HEAD /bodies/stream/3/4 HTTP/1.1\r\n\r\n",
    "HEAD /nothing HTTP/1.0\r\n\r\n",
    "GET /params/head HTTP/1.1\r\nA:b\r\nc:  d  \r\nE:\r\nf: é\r\n\r\n",
    "GET /params/head HTTP/1.1\r\na : b\r\n\r\n",
    "GET /params/head HTTP/1.1\r\n a: b\r\n\r\n",
    "GET /params/head HTTP/1.1\r\na: b\r\n c\r\n\r\n",
    "GET /params/head HTTP/1.1\r\na\r\n\r\n",
    "GET /params/head HTTP/1.1\r\n: b\r\n\r\n",
    "GET /params/head HTTP/1.1\r\na: b\rc\r\n\r\n",
    "GET /params/head HTTP/1.1\r\na: b\0c\r\n\r\n",
    "GET /params/head HTTP/1.1\r\na: b\tc\r\n\r\n",
    "GET /params/head HTTP/1.1\r\na: b\x01c\r\n\r\n",
    "GET /params/head HTTP/1.1\r\na(b: c\r\n\r\n",
    "GET /params/head HTTP/1.1\r\nhost: a\r\nhost: b\r\n\r\n",
    "GET /params/head HTTP/1.1\r\nupgrade: x\r\nconnection: upgrade\r\n\r\nmore",
    "GET /values/switch HTTP/1.1\r\nupgrade: x\r\nconnection: upgrade\r\n\r\nmore",
    "GET /values/switch HTTP/1.1\r\n\r\n",
    "GET /values/early HTTP/1.1\r\n\r\n",
    "GET /values/nocontent HTTP/1.1\r\n\r\n",
    "GET /values/notmodified HTTP/1.1\r\n\r\n",
    "GET /values/closes HTTP/1.1\r\n\r\n",
    "GET /values/upgrade HTTP/1.1\r\n\r\n",
    "GET /values/dated HTTP/1.1\r\n\r\n",
    "GET /values/setlength HTTP/1.1\r\n\r\n",
    "GET /values/headermap HTTP/1.1\r\n\r\n",
    "GET /values/built HTTP/1.1\r\n\r\n",
    "GET /bodies/stream/3/4 HTTP/1.1\r\n\r\n",
    "GET /bodies/stream/3/4 HTTP/1.0\r\n\r\n",
    "GET /bodies/stream/3/4 HTTP/1.0\r\nconnection: keep-alive\r\n\r\n",
    "GET /bodies/stream/3/0 HTTP/1.1\r\n\r\n",
    "GET /bodies/slowly/3/4 HTTP/1.1\r\n\r\n",
    "GET /bodies/sized HTTP/1.1\r\n\r\n",
    "GET /bodies/fails HTTP/1.1\r\n\r\n",
    "GET /bodies/trailers HTTP/1.1\r\n\r\n",
    "GET /bodies/trailers HTTP/1.1\r\nte: trailers\r\n\r\n",
    "GET /bodies/trailers HTTP/1.1\r\nte: trailers, deflate\r\n\r\n",
    "GET /bodies/trailers HTTP/1.1\r\nte: gzip\r\nte: Trailers ;q=1, x\r\n\r\n",
    "GET /bodies/trailers HTTP/1.1\r\nte: gzip\r\nte: x, TRAILERS\r\n\r\n",
    "GET /bodies/trailers HTTP/1.1\r\nte: trailers2\r\n\r\n",
    "GET /bodies/trailers HTTP/1.0\r\nte: trailers\r\n\r\n",
    "GET /bodies/slow/5 HTTP/1.1\r\n\r\n",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 3\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: +3\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: -3\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 03\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 3 \r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length:\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 3, 3\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 3\r\ncontent-length: 3\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 3\r\ncontent-length: 4\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 18446744073709551615\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 18446744073709551616\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 18446744073709551614\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 5\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.0\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    "POST /bodies/bytes HTTP/1.0\r\ntransfer-encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    "POST /bodies/bytes HTTP/1.1\r\ntransfer-encoding: Chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    "POST /bodies/bytes HTTP/1.1\r\ntransfer-encoding: gzip, chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    "POST /bodies/bytes HTTP/1.1\r\ntransfer-encoding: chunked, gzip\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    "POST /bodies/bytes HTTP/1.1\r\ntransfer-encoding: gzip\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    "POST /bodies/bytes HTTP/1.1\r\ntransfer-encoding: chunked\r\ncontent-length: 3\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    "POST /bodies/bytes HTTP/1.1\r\ncontent-length: 3\r\ntransfer-encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    "POST /bodies/bytes HTTP/1.1\r\ntransfer-encoding: gzip\r\ntransfer-encoding: chunked\r\n\r\n0\r\n\r\n",
    "POST /bodies/bytes HTTP/1.1\r\nexpect: 100-continue\r\ncontent-length: 3\r\n\r\nabc",
    "POST /bodies/ignore HTTP/1.1\r\nexpect: 100-continue\r\ncontent-length: 3\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\nexpect: 100-Continue\r\ncontent-length: 3\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\nexpect: other\r\ncontent-length: 3\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.0\r\nexpect: 100-continue\r\ncontent-length: 3\r\n\r\nabc",
    "POST /bodies/bytes HTTP/1.1\r\nexpect: 100-continue\r\ncontent-length: 0\r\n\r\n",
    "POST /bodies/ignore HTTP/1.1\r\ncontent-length: 3\r\n\r\nabc",
    "POST /bodies/ignore HTTP/1.1\r\ncontent-length: 9\r\n\r\nabc",
    "POST /bodies/first HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n3\r\nabc\r\n3\r\nabc\r\n0\r\n\r\n",
    "POST /bodies/json HTTP/1.1\r\ncontent-type: application/json\r\ncontent-length: 1\r\n\r\n{",
    "GET /bodies/bytes HTTP/1.1\r\ncontent-length: 3\r\n\r\nabc",
    "PUT /nothing HTTP/1.1\r\ncontent-length: 3\r\n\r\nabc",
];

fn chunked(random: &mut Random, body: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        let (piece, more) = rest.split_at(random.below(rest.len()) + 1);
        let extension = random.pick(&["", "", "", ";a", ";a=\"b\"", " ", "\t;x"]);
        let size = piece.len();
        let size = random
            .pick(
                &[
                    format!("{size:x}"),
                    format!("{size:X}"),
                    format!("0{size:x}"),
                ]
                .each_ref()
                .map(|text| text.as_str()),
            )
            .to_string();
        out.extend_from_slice(format!("{size}{extension}\r\n").as_bytes());
        out.extend_from_slice(piece);
        out.extend_from_slice(b"\r\n");
        rest = more;
    }
    out.extend_from_slice(
        random
            .pick(&["0\r\n", "0\r\n", "00;x\r\n", "0\r\nx-t: 1\r\n"])
            .as_bytes(),
    );
    out.extend_from_slice(b"\r\n");
    out
}

/// A request that is right, though its handler may not like it.
pub fn request(random: &mut Random) -> Vec<u8> {
    const PATHS: [&str; 26] = [
        "/values/text",
        "/values/json",
        "/values/nocontent",
        "/values/closes",
        "/values/tuple",
        "/values/to",
        "/bodies/stream/3/5",
        "/bodies/slowly/2/3",
        "/bodies/fails",
        "/bodies/trailers",
        "/bodies/bytes",
        "/bodies/bytes",
        "/bodies/string",
        "/bodies/read",
        "/bodies/read",
        "/bodies/first",
        "/bodies/ignore",
        "/bodies/ignore",
        "/bodies/collect",
        "/bodies/small",
        "/bodies/slow/3",
        "/bodies/slow/0",
        "/params/head",
        "/params/i64/7",
        "/nothing",
        "/bodies/stream/0/0",
    ];
    const LINES: [&str; 12] = [
        "host: h",
        "connection: close",
        "connection: keep-alive",
        "te: trailers",
        "accept: */*",
        "expect: 100-continue",
        "expect: 100-continue",
        "x-caller: me",
        "content-type: text/plain",
        "A:b",
        "x-long: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "origin: null",
    ];
    let method = random.pick(&[
        "GET", "GET", "POST", "POST", "POST", "HEAD", "PUT", "OPTIONS",
    ]);
    let version = if random.one_in(10) { "1.0" } else { "1.1" };
    let mut out = format!("{method} {} HTTP/{version}\r\n", random.pick(&PATHS));
    for _ in 0..random.below(3) {
        if random.one_in(2) {
            out.push_str(random.pick(&LINES));
            out.push_str("\r\n");
        }
    }
    let size = random.pick(&[0, 1, 5, 11, 101, 300]);
    let body: Vec<u8> = (0..size).map(|_| b'a' + random.below(26) as u8).collect();
    match random.below(if method == "POST" || method == "PUT" {
        3
    } else {
        9
    }) {
        0 => {
            out.push_str(&format!("content-length: {size}\r\n\r\n"));
            let mut out = out.into_bytes();
            out.extend_from_slice(&body);
            out
        }
        1 => {
            out.push_str("transfer-encoding: chunked\r\n\r\n");
            let mut out = out.into_bytes();
            out.extend_from_slice(&chunked(random, &body));
            out
        }
        _ => {
            out.push_str("\r\n");
            out.into_bytes()
        }
    }
}

/// A few requests on a connection that ends in order: the last one closes it, and none before does.
/// Otherwise a server could close with unread input, and what it sent before would get lost.
pub fn requests_until_close(random: &mut Random) -> Vec<u8> {
    let words = [
        "close", "1.0", "fails", "expect", "first", "ignore", "nothing",
    ];
    let mut all: Vec<u8> = Vec::new();
    for _ in 0..random.below(5) {
        let bytes = request(random);
        let text = String::from_utf8_lossy(&bytes);
        if !words.iter().any(|word| text.contains(word)) {
            all.extend_from_slice(&bytes);
        }
    }
    all.extend_from_slice(b"GET /values/closes HTTP/1.1\r\nconnection: close\r\n\r\n");
    all
}
