//! The routes on rattle_http.

use rattle_futures as fu;
use rattle_http::{self as web, tower as tw, tower_http as th};
use rattle_httpcore::body as hb;

pub type AnyJson = rattle_json::Value;

rattle_json::json_type! {
    #[derive(Serialize)]
    struct Why {
        error: String,
    }
}

rattle_json::json_type! {
    #[derive(Serialize, Deserialize)]
    struct Thing {
        id: u32,
        name: String,
        #[serde(default)]
        tags: Vec<String>,
        ratio: Option<f64>,
    }
}

rattle_json::json_type! {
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
}

rattle_json::json_type! {
    #[derive(Debug, Deserialize)]
    #[allow(dead_code)]
    struct Params {
        id: u16,
        kind: Kind,
    }
}

rattle_json::json_type! {
    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum Kind {
        Movie,
        Show,
        Song,
    }
}

#[path = "app.rs"]
mod table;
pub use table::{app, other_app};
