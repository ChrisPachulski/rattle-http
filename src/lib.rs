//! An HTTP server library with the names and the behaviour of axum 0.8. The README lists what is missing.
//!
//! ```
//! use rattle_http::extract::{Path, State};
//! use rattle_http::routing::get;
//! use rattle_http::{Router, tower::ServiceExt};
//!
//! async fn add(State(base): State<u32>, Path(n): Path<u32>) -> String {
//!     (base + n).to_string()
//! }
//!
//! let app: Router = Router::new().route("/add/{n}", get(add)).with_state(40);
//! let request = rattle_http::http::Request::get("/add/2").body(rattle_http::body::Body::empty());
//! let _response = app.oneshot(request.unwrap());
//! ```
//!
//! Types that JSON, queries, forms and paths are read into implement rattle_json's `FromJson` in place of
//! `Deserialize`. [`tower`] and [`tower_http`] hold parts of those crates.

pub use rattle_httpcore as http;
pub use rattle_httpcore::BoxError;
/// Parts of `http-body-util`.
pub use rattle_httpcore::body as http_body_util;

pub mod body;
mod error;
pub mod extract;
pub mod handler;
pub mod middleware;
mod mime;
pub mod response;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "../rules/src/lib.rs"]
mod rules;
pub mod routing;
pub mod serve;
mod text;
pub mod tower;
pub mod tower_http;

pub use error::Error;
pub use extract::{Extension, Form, Json};
pub use routing::Router;
#[doc(inline)]
pub use serve::serve;

#[cfg(all(target_os = "linux", target_env = ""))]
use rattle_http_rules as rules;

use std::future::Future;
use std::pin::Pin;

/// A future whose type is hidden.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
