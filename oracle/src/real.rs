//! The routes on axum.

use {axum as web, futures_util as fu, http_body as hb, tower as tw, tower_http as th};

use serde::{Deserialize, Serialize};

pub type AnyJson = serde_json::Value;

#[derive(Serialize)]
struct Why {
    error: String,
}

#[derive(Serialize, Deserialize)]
struct Thing {
    id: u32,
    name: String,
    #[serde(default)]
    tags: Vec<String>,
    ratio: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct Page {
    page: u32,
    all: Option<bool>,
    #[serde(default)]
    sort: String,
    ratio: Option<f64>,
    kind: Option<Kind>,
    #[serde(rename = "from-x")]
    from: Option<i8>,
    initial: Option<char>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct Params {
    id: u16,
    kind: Kind,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Movie,
    Show,
    Song,
}

#[path = "app.rs"]
mod table;
pub use table::{app, other_app};
