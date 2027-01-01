//! Names of axum, tower, tower-http, http-body and http-body-util, under the crate that replaces
//! them. That this compiles is the test.

#![allow(unused_imports)]

use rattle_http::http::{HeaderName, Method, StatusCode, header};

use rattle_http::Error as _;
use rattle_http::Extension as _;
use rattle_http::Json as _;
use rattle_http::Router as _;
use rattle_http::body::Body as _;
use rattle_http::body::BodyDataStream as _;
use rattle_http::body::Bytes as _;
use rattle_http::body::to_bytes as _;
use rattle_http::extract::DefaultBodyLimit as _;
use rattle_http::extract::FromRef as _;
use rattle_http::extract::FromRequestParts as _;
use rattle_http::extract::Path as _;
use rattle_http::extract::Query as _;
use rattle_http::extract::RawQuery as _;
use rattle_http::extract::Request as _;
use rattle_http::extract::State as _;
use rattle_http::http::HeaderMap as _;
use rattle_http::http::HeaderName as _;
use rattle_http::http::HeaderValue as _;
use rattle_http::http::Method as _;
use rattle_http::http::Request as _;
use rattle_http::http::StatusCode as _;
use rattle_http::http::Uri as _;
use rattle_http::http::header as _;
use rattle_http::http::header::ACCEPT as _;
use rattle_http::http::header::AUTHORIZATION as _;
use rattle_http::http::header::CACHE_CONTROL as _;
use rattle_http::http::header::CONTENT_TYPE as _;
use rattle_http::http::header::HeaderName as _;
use rattle_http::http::header::LOCATION as _;
use rattle_http::http::header::RETRY_AFTER as _;
use rattle_http::http::header::SET_COOKIE as _;
use rattle_http::http::header::USER_AGENT as _;
use rattle_http::http::request::Parts as _;
use rattle_http::http_body_util::BodyExt as _;
use rattle_http::http_body_util::Limited as _;
use rattle_http::middleware as _;
use rattle_http::middleware::Next as _;
use rattle_http::middleware::from_fn_with_state as _;
use rattle_http::response::IntoResponse as _;
use rattle_http::response::Redirect as _;
use rattle_http::response::Response as _;
use rattle_http::routing::any as _;
use rattle_http::routing::delete as _;
use rattle_http::routing::get as _;
use rattle_http::routing::patch as _;
use rattle_http::routing::post as _;
use rattle_http::routing::put as _;
use rattle_http::serve as _;
use rattle_http::serve::Listener as _;
use rattle_http::tower::ServiceBuilder as _;
use rattle_http::tower::ServiceExt as _;
use rattle_http::tower::util::option_layer as _;
use rattle_http::tower_http::cors::AllowOrigin as _;
use rattle_http::tower_http::cors::CorsLayer as _;
use rattle_http::tower_http::services::ServeDir as _;
use rattle_http::tower_http::services::ServeFile as _;
use rattle_http::tower_http::timeout::TimeoutLayer as _;
use rattle_httpcore::body::Body as _;
use rattle_httpcore::body::Frame as _;
use rattle_httpcore::body::SizeHint as _;

#[test]
fn constants() {
    let statuses: Vec<StatusCode> = vec![
        StatusCode::ACCEPTED,
        StatusCode::BAD_GATEWAY,
        StatusCode::BAD_REQUEST,
        StatusCode::CONFLICT,
        StatusCode::CREATED,
        StatusCode::FAILED_DEPENDENCY,
        StatusCode::FORBIDDEN,
        StatusCode::FOUND,
        StatusCode::GATEWAY_TIMEOUT,
        StatusCode::GONE,
        StatusCode::IM_A_TEAPOT,
        StatusCode::INSUFFICIENT_STORAGE,
        StatusCode::INTERNAL_SERVER_ERROR,
        StatusCode::METHOD_NOT_ALLOWED,
        StatusCode::NOT_FOUND,
        StatusCode::NO_CONTENT,
        StatusCode::OK,
        StatusCode::PARTIAL_CONTENT,
        StatusCode::PAYLOAD_TOO_LARGE,
        StatusCode::PAYMENT_REQUIRED,
        StatusCode::RANGE_NOT_SATISFIABLE,
        StatusCode::REQUEST_TIMEOUT,
        StatusCode::SERVICE_UNAVAILABLE,
        StatusCode::TEMPORARY_REDIRECT,
        StatusCode::TOO_MANY_REQUESTS,
        StatusCode::UNAUTHORIZED,
        StatusCode::UNPROCESSABLE_ENTITY,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
    ];
    let headers: Vec<HeaderName> = vec![
        header::ACCEPT,
        header::ACCEPT_ENCODING,
        header::ACCEPT_RANGES,
        header::AUTHORIZATION,
        header::CACHE_CONTROL,
        header::CONTENT_DISPOSITION,
        header::CONTENT_ENCODING,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::CONTENT_SECURITY_POLICY,
        header::CONTENT_TYPE,
        header::COOKIE,
        header::HOST,
        header::LOCATION,
        header::ORIGIN,
        header::RANGE,
        header::RETRY_AFTER,
        header::SET_COOKIE,
        header::USER_AGENT,
        header::VARY,
        header::X_FRAME_OPTIONS,
    ];
    let methods: Vec<Method> = vec![
        Method::DELETE,
        Method::GET,
        Method::HEAD,
        Method::OPTIONS,
        Method::PATCH,
        Method::POST,
        Method::PUT,
    ];
    let count = statuses.len() + headers.len() + methods.len();
    println!("names: 61 imports and {count} constants");
}
