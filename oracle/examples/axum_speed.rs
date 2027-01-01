//! The workloads of bench/ on axum, to compare the two servers under rustc.

use std::convert::Infallible;
use std::future::IntoFuture;

use axum::body::{Body, Bytes};
use axum::extract::{Path, Query};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream;
use serde::{Deserialize, Serialize};

#[path = "../../bench/src/load.rs"]
mod load;

#[derive(Serialize, Deserialize)]
struct Part {
    season: u32,
    episode: u32,
}

#[derive(Serialize, Deserialize)]
struct Show {
    id: u64,
    title: String,
    tags: Vec<String>,
    rating: f64,
    parts: Vec<Part>,
}

#[derive(Deserialize)]
struct Page {
    page: u32,
    sort: Option<String>,
    from: String,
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

async fn large() -> Body {
    let piece: Bytes = Bytes::from(vec![b'x'; 16 * 1024]);
    let pieces: Vec<Result<Bytes, Infallible>> = (0..64).map(|_| Ok(piece.clone())).collect();
    Body::from_stream(stream::iter(pieces))
}

fn main() {
    let app: Router = Router::new()
        .route("/text", get(|| async { "Hello, World!" }))
        .route("/echo", post(echo))
        .route("/shows/{show}/seasons/{season}", get(path_and_query))
        .route("/stream", get(large));
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    let runtime = runtime.worker_threads(4).enable_all().build().unwrap();
    let address = runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, app).into_future());
        address
    });
    for workload in load::workloads() {
        load::run(address, &workload);
    }
}
