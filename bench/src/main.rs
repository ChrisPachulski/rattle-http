//! Fixed workloads over rattle_http's server, each over loopback on 64 connections that are kept open.
//! Each prints a line: `<name> <iterations> <total_nanos> <checksum>`. The checksum depends on every
//! response, so two compilers that built this correctly print the same ones.
//!
//! `stream_1_mib` is slower under Rattle because of the client, not of the server: its checksum goes over
//! `chunks(8)` with a loop over the bytes of each, where Rattle keeps an exit test per byte.
//! `stream_1_mib_server` sends the same requests and gets the same sum by loading whole words, which both
//! compilers do equally fast, and so compares the servers.

use std::convert::Infallible;

use rattle_futures::stream;
use rattle_http::body::{Body, Bytes};
use rattle_http::extract::{Path, Query};
use rattle_http::routing::{get, post};
use rattle_http::{Json, Router};
use rattle_json::json_type;
use rattle_rt::net::TcpListener;
use rattle_rt::runtime::Builder;

mod load;

/// The same on every machine, so that results can be compared.
const WORKERS: usize = 4;

json_type! {
    #[derive(Serialize, Deserialize)]
    struct Part {
        season: u32,
        episode: u32,
    }
}

json_type! {
    #[derive(Serialize, Deserialize)]
    struct Show {
        id: u64,
        title: String,
        tags: Vec<String>,
        rating: f64,
        parts: Vec<Part>,
    }
}

json_type! {
    #[derive(Deserialize)]
    struct Page {
        page: u32,
        sort: Option<String>,
        from: String,
    }
}

async fn text() -> &'static str {
    "Hello, World!"
}

async fn echo(Json(show): Json<Show>) -> Json<Show> {
    Json(show)
}

async fn path_and_query(
    Path((show, season)): Path<(u64, u32)>,
    Query(page): Query<Page>,
) -> String {
    let sort = page.sort.unwrap_or_default();
    format!("{} {} {} {} {}", show, season, page.page, sort, page.from)
}

/// 1 MiB in pieces of 16 KiB.
async fn large() -> Body {
    let piece: Bytes = Bytes::from(vec![b'x'; 16 * 1024]);
    let pieces: Vec<Result<Bytes, Infallible>> = (0..64).map(|_| Ok(piece.clone())).collect();
    Body::from_stream(stream::iter(pieces))
}

fn main() {
    let app: Router = Router::new()
        .route("/text", get(text))
        .route("/echo", post(echo))
        .route("/shows/{show}/seasons/{season}", get(path_and_query))
        .route("/stream", get(large));
    let runtime = Builder::new_multi_thread()
        .worker_threads(WORKERS)
        .enable_all()
        .build()
        .expect("threads can be started");
    let address = runtime.block_on(async move {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port is free");
        let address = listener.local_addr().expect("the listener is bound");
        rattle_rt::spawn(async move { rattle_http::serve(listener, app).await });
        address
    });
    for workload in load::workloads() {
        load::run(address, &workload);
    }
}
