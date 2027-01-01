//! Clients that only need std: 64 connections that are kept open, on a few threads. Each thread sends
//! a request on all of its connections and then reads the answers.

use std::io::{Read, Write};
use std::marker::PhantomData;
use std::net::{SocketAddr, TcpStream};
use std::thread::JoinHandle;
use std::time::Instant;

pub const CONNECTIONS: usize = 64;
const THREADS: usize = 4;

pub struct Workload {
    pub name: &'static str,
    /// Requests in all, a multiple of `CONNECTIONS`.
    pub count: usize,
    pub request: Vec<u8>,
    /// The client sums the answers up in a way that costs the same under every compiler, so that
    /// the row measures the server.
    is_for_server: bool,
}

/// The same for a server on rattle_http and one on axum.
pub fn workloads() -> Vec<Workload> {
    let json = "{\"id\":4711,\"title\":\"The quiet station\",\"tags\":[\"night\",\"drama\"],\
                \"rating\":7.25,\"parts\":[{\"season\":1,\"episode\":2},{\"season\":1,\"episode\":3}]}";
    let head = "host: localhost\r\naccept: */*\r\nuser-agent: bench\r\n";
    let echo = format!(
        "POST /echo HTTP/1.1\r\n{}content-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
        head,
        json.len(),
        json
    );
    let query = "/shows/4711/seasons/3?page=2&sort=rating+desc&from=caf%C3%A9";
    vec![
        workload(
            "text",
            256_000,
            format!("GET /text HTTP/1.1\r\n{}\r\n", head),
        ),
        workload("json_echo", 128_000, echo),
        workload(
            "path_and_query",
            128_000,
            format!("GET {} HTTP/1.1\r\n{}\r\n", query, head),
        ),
        workload(
            "stream_1_mib",
            1_920,
            format!("GET /stream HTTP/1.1\r\n{}\r\n", head),
        ),
        Workload {
            is_for_server: true,
            ..workload(
                "stream_1_mib_server",
                1_920,
                format!("GET /stream HTTP/1.1\r\n{}\r\n", head),
            )
        },
    ]
}

fn workload(name: &'static str, count: usize, request: String) -> Workload {
    Workload {
        name,
        count,
        request: request.into_bytes(),
        is_for_server: false,
    }
}

/// How a client sums up what it reads. Both ways give the same sum.
trait Mix: Send + 'static {
    fn mix(sum: u64, bytes: &[u8]) -> u64;
}

/// Puts each word together from its bytes. Rattle keeps an exit test per byte here, because the last
/// of the `chunks` could be shorter.
struct ByBytes;

impl Mix for ByBytes {
    fn mix(sum: u64, bytes: &[u8]) -> u64 {
        mix(sum, bytes)
    }
}

/// Loads each word at once.
struct ByWords;

impl Mix for ByWords {
    fn mix(sum: u64, bytes: &[u8]) -> u64 {
        let mut sum: u64 = sum;
        let words = bytes.chunks_exact(8);
        let rest = words.remainder();
        for word in words {
            let word: [u8; 8] = word.try_into().expect("a chunk has eight bytes");
            sum = (sum ^ u64::from_be_bytes(word))
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .rotate_left(23);
        }
        for byte in rest {
            sum = (sum ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        sum
    }
}

fn mix(sum: u64, bytes: &[u8]) -> u64 {
    let mut sum: u64 = sum;
    let (words, rest) = bytes.split_at(bytes.len() / 8 * 8);
    for word in words.chunks(8) {
        let mut value: u64 = 0;
        for byte in word {
            value = value << 8 | u64::from(*byte);
        }
        sum = (sum ^ value)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(23);
    }
    for byte in rest {
        sum = (sum ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    sum
}

struct Client<M> {
    stream: TcpStream,
    buffer: Vec<u8>,
    /// What of `buffer` is read, but not used yet.
    start: usize,
    end: usize,
    sum: u64,
    mix: PhantomData<M>,
}

impl<M: Mix> Client<M> {
    fn connect(address: SocketAddr) -> Client<M> {
        let stream = TcpStream::connect(address).expect("the server listens");
        stream.set_nodelay(true).expect("this is a socket");
        Client {
            stream,
            buffer: vec![0u8; 1 << 17],
            start: 0,
            end: 0,
            sum: 1,
            mix: PhantomData,
        }
    }

    fn fill(&mut self) {
        if self.start == self.end {
            self.start = 0;
            self.end = 0;
        } else if self.end == self.buffer.len() {
            self.buffer.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
        }
        let count = self
            .stream
            .read(&mut self.buffer[self.end..])
            .expect("the server answers");
        assert!(count > 0, "the server closed a connection");
        self.end += count;
    }

    /// The next line without its line break.
    fn line(&mut self) -> String {
        loop {
            let unused = &self.buffer[self.start..self.end];
            if let Some(at) = unused.iter().position(|b| *b == b'\n') {
                let line = String::from_utf8_lossy(&unused[..at])
                    .trim_end()
                    .to_string();
                self.start += at + 1;
                return line;
            }
            self.fill();
        }
    }

    fn body(&mut self, size: usize) {
        let mut left = size;
        while left > 0 {
            if self.start == self.end {
                self.fill();
            }
            let count = left.min(self.end - self.start);
            self.sum = M::mix(self.sum, &self.buffer[self.start..self.start + count]);
            self.start += count;
            left -= count;
        }
    }

    /// Reads a response. Everything but the date counts.
    fn response(&mut self) {
        let status = self.line();
        assert!(
            status.as_str() == "HTTP/1.1 200 OK",
            "the server answered {}",
            status
        );
        let mut length: Option<usize> = None;
        loop {
            let line = self.line();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("content-length: ") {
                length = value.parse::<usize>().ok();
            }
            if !line.starts_with("date: ") {
                self.sum = M::mix(self.sum, line.as_bytes());
            }
        }
        if let Some(length) = length {
            // The pieces that arrive differ, so the sum is over the whole.
            self.whole_body(length);
            return;
        }
        loop {
            let size = usize::from_str_radix(self.line().as_str(), 16).expect("a chunk's size");
            self.whole_body(size);
            self.line();
            if size == 0 {
                return;
            }
        }
    }

    fn whole_body(&mut self, size: usize) {
        if size > self.buffer.len() {
            self.body(size);
            return;
        }
        while self.end - self.start < size {
            if self.start + size > self.buffer.len() {
                self.buffer.copy_within(self.start..self.end, 0);
                self.end -= self.start;
                self.start = 0;
            }
            self.fill();
        }
        self.sum = M::mix(self.sum, &self.buffer[self.start..self.start + size]);
        self.start += size;
    }
}

/// Runs a workload and prints `<name> <iterations> <total_nanos> <checksum>`.
pub fn run(address: SocketAddr, workload: &Workload) {
    if workload.is_for_server {
        run_with::<ByWords>(address, workload);
    } else {
        run_with::<ByBytes>(address, workload);
    }
}

fn run_with<M: Mix>(address: SocketAddr, workload: &Workload) {
    let rounds = workload.count / CONNECTIONS;
    // Connecting isn't timed.
    let mut threads: Vec<Vec<Client<M>>> = Vec::new();
    for _ in 0..THREADS {
        threads.push(
            (0..CONNECTIONS / THREADS)
                .map(|_| Client::connect(address))
                .collect(),
        );
    }
    let start = Instant::now();
    let mut running: Vec<JoinHandle<Vec<u64>>> = Vec::new();
    for clients in threads {
        let request = workload.request.clone();
        running.push(std::thread::spawn(move || {
            let mut clients: Vec<Client<M>> = clients;
            for _ in 0..rounds {
                for client in clients.iter_mut() {
                    client
                        .stream
                        .write_all(request.as_slice())
                        .expect("the server reads");
                }
                for client in clients.iter_mut() {
                    client.response();
                }
            }
            clients
                .iter()
                .map(|client| client.sum)
                .collect::<Vec<u64>>()
        }));
    }
    let mut sum: u64 = 0;
    for thread in running {
        for value in thread.join().expect("the clients don't fail") {
            sum = mix(sum, &value.to_le_bytes());
        }
    }
    let spent = start.elapsed().as_nanos();
    println!(
        "{} {} {} {:016x}",
        workload.name,
        rounds * CONNECTIONS,
        spent,
        sum
    );
}
