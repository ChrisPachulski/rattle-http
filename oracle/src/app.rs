//! The routes of the comparison. This file is a module in several places, once with `web` being axum
//! and otherwise with it being rattle_http. The module around it says so, and has the types.

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use fu::{Stream, StreamExt, stream};

use super::*;
use crate::wait::wait;
use web::Router;
use web::body::{Body, Bytes, to_bytes};
use web::extract::rejection::JsonRejection;
use web::extract::{
    DefaultBodyLimit, Extension, Form, FromRef, FromRequestParts, Json, Path, Query, RawForm,
    RawQuery, Request, State,
};
use web::http::request::Parts;
use web::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, Version, header};
use web::middleware::{self, Next};
use web::response::{AppendHeaders, Html, IntoResponse, Redirect, Response};
use web::routing::{any, delete, get, post};

#[derive(Clone)]
pub struct AppState {
    name: Name,
    number: u32,
}

#[derive(Clone)]
pub struct Name(String);

impl FromRef<AppState> for Name {
    fn from_ref(state: &AppState) -> Name {
        state.name.clone()
    }
}

/// A caller, as an authentication layer would extract it.
struct Caller(String);

impl<S: Send + Sync> FromRequestParts<S> for Caller
where
    Name: FromRef<S>,
{
    type Rejection = (StatusCode, Json<Why>);

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Caller, Self::Rejection> {
        let Name(name) = Name::from_ref(state);
        match parts
            .headers
            .get("x-caller")
            .and_then(|value| value.to_str().ok())
        {
            Some(caller) => Ok(Caller(format!("{name}/{caller}"))),
            None => Err((
                StatusCode::UNAUTHORIZED,
                Json(Why {
                    error: "no caller".to_string(),
                }),
            )),
        }
    }
}

async fn echo_head(method: Method, uri: Uri, version: Version, headers: HeaderMap) -> String {
    let mut out = format!(
        "{method} {uri} {version:?} path={} query={:?}\n",
        uri.path(),
        uri.query()
    );
    for (name, value) in &headers {
        out.push_str(&format!("{}={:?}\n", name.as_str(), value.as_bytes()));
    }
    out
}

fn sizes(count: usize, size: usize) -> impl Iterator<Item = Vec<u8>> {
    (0..count).map(move |i| vec![b'a' + (i % 26) as u8; size])
}

async fn stream_chunks(Path((count, size)): Path<(usize, usize)>) -> Body {
    Body::from_stream(stream::iter(
        sizes(count, size).map(Ok::<Vec<u8>, io::Error>),
    ))
}

/// Takes its time before each chunk.
fn slowly<T: Send + 'static>(chunks: Vec<T>, ms: u64) -> impl Stream<Item = T> + Send + 'static {
    stream::unfold(chunks.into_iter(), move |mut chunks| async move {
        wait(ms).await;
        chunks.next().map(|chunk| (chunk, chunks))
    })
}

async fn stream_slowly(Path((count, size)): Path<(usize, usize)>) -> Body {
    let chunks: Vec<io::Result<Vec<u8>>> = sizes(count, size).map(Ok).collect();
    Body::from_stream(slowly(chunks, 1))
}

async fn stream_fails() -> Body {
    let chunks: Vec<io::Result<String>> = vec![
        Ok("some".to_string()),
        Err(io::Error::other("no more")),
        Ok("x".to_string()),
    ];
    Body::from_stream(slowly(chunks, 5))
}

/// Gives data and then trailers.
struct WithTrailers(u8);

impl hb::Body for WithTrailers {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hb::Frame<Bytes>, Infallible>>> {
        self.0 += 1;
        Poll::Ready(match self.0 {
            1 => Some(Ok(hb::Frame::data(Bytes::from("data")))),
            2 => {
                let mut trailers = HeaderMap::new();
                trailers.insert("x-sum", HeaderValue::from_static("5"));
                trailers.insert("x-other", HeaderValue::from_static("6"));
                Some(Ok(hb::Frame::trailers(trailers)))
            }
            _ => None,
        })
    }
}

async fn read_stream(request: Request) -> String {
    let mut stream = request.into_body().into_data_stream();
    let mut size = 0;
    let mut sum = 0u64;
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(chunk) => {
                size += chunk.len();
                sum = chunk
                    .iter()
                    .fold(sum, |sum, b| sum.wrapping_mul(31).wrapping_add(*b as u64));
            }
            Err(e) => return format!("{size} {sum} {e}"),
        }
    }
    format!("{size} {sum}")
}

async fn first_chunk_only(request: Request) -> String {
    let mut stream = request.into_body().into_data_stream();
    match stream.next().await {
        Some(chunk) => format!("{}", chunk.is_ok()),
        None => "none".to_string(),
    }
}

async fn json_or_why(json: Result<Json<Thing>, JsonRejection>) -> Response {
    match json {
        Ok(Json(thing)) => Json(thing).into_response(),
        Err(e) => (e.status(), format!("{} | {}", e.body_text(), e)).into_response(),
    }
}

async fn mark_order(State(mark): State<&'static str>, request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .append("x-order", HeaderValue::from_static(mark));
    response
}

async fn add_number(mut request: Request, next: Next) -> Response {
    if request.headers().contains_key("x-refuse") {
        return (StatusCode::FORBIDDEN, "refused").into_response();
    }
    let number = request.uri().path().len() as u64;
    request.extensions_mut().insert(Number(number));
    next.run(request).await
}

#[derive(Clone)]
struct Number(u64);

async fn needs_caller(
    State(state): State<AppState>,
    Caller(caller): Caller,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if state.number == 0 || caller.ends_with("/bad") {
        return Err(StatusCode::PAYMENT_REQUIRED);
    }
    Ok(next.run(request).await)
}

fn a_thing() -> Thing {
    let tags = vec!["x".to_string()];
    Thing {
        id: 7,
        name: "a\"é".to_string(),
        tags,
        ratio: Some(0.5),
    }
}

/// A response with these `connection` lines, which have a `;` between them, and maybe of HTTP/1.0.
async fn says(Path((lines, is_old, status)): Path<(String, bool, u16)>) -> Response {
    let mut response = "says".into_response();
    for line in lines.split(';').filter(|line| *line != "-") {
        let value = line.parse().unwrap();
        response.headers_mut().append(header::CONNECTION, value);
    }
    if is_old {
        *response.version_mut() = Version::HTTP_10;
    }
    *response.status_mut() = StatusCode::from_u16(status).unwrap();
    response
}

fn values() -> Router<AppState> {
    let with_two_lists = || async {
        let own = [(HeaderName::from_static("x-b"), "3".to_string())];
        ([(header::CACHE_CONTROL, "no-store")], own, "b")
    };
    let with_map = || async {
        let mut headers = HeaderMap::new();
        headers.append(header::VARY, HeaderValue::from_static("a"));
        headers.append(header::VARY, HeaderValue::from_static("b"));
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("c/d"));
        (headers, "text")
    };
    let with_some = |Query(q): Query<HashMap<String, String>>| async move {
        (q.get("a").map(|a| [("x-a", a.clone())]), "x")
    };
    let of_result = |RawQuery(q): RawQuery| async move {
        if q.is_some() {
            Ok("fine")
        } else {
            Err((StatusCode::BAD_GATEWAY, "bad"))
        }
    };
    let cookies = || async {
        (
            AppendHeaders([(header::SET_COOKIE, "a=1"), (header::SET_COOKIE, "b=2")]),
            "c",
        )
    };
    let of_tuple = || async {
        (
            StatusCode::CREATED,
            [("x-a", "1"), ("x-a", "2"), ("content-type", "x/y")],
            "body",
        )
    };
    Router::new()
        .route("/text", get(|| async { "plain" }))
        .route("/string", get(|| async { "é".to_string() }))
        .route("/bytes", get(|| async { Bytes::from_static(b"\x00\xff") }))
        .route("/vec", get(|| async { vec![1u8, 2] }))
        .route("/unit", get(|| async {}))
        .route("/status", get(|| async { StatusCode::ACCEPTED }))
        .route("/nocontent", get(|| async { StatusCode::NO_CONTENT }))
        .route(
            "/notmodified",
            get(|| async { (StatusCode::NOT_MODIFIED, "body") }),
        )
        .route("/html", get(|| async { Html("<p>") }))
        .route("/json", get(|| async { Json(a_thing()) }))
        .route("/jsonlist", get(|| async { Json(vec![1u8, 2, 3]) }))
        .route("/tuple", get(of_tuple))
        .route("/names", get(with_two_lists))
        .route("/append", get(cookies))
        .route("/headermap", get(with_map))
        .route("/badheader", get(|| async { ([("x-a", "a\nb")], "body") }))
        .route("/badname", get(|| async { [("x a", "b")] }))
        .route("/optheader", get(with_some))
        .route("/result", get(of_result))
        .route("/to", get(|| async { Redirect::to("/text") }))
        .route(
            "/temporary",
            get(|| async { Redirect::temporary("/a?b=c") }),
        )
        .route("/permanent", get(|| async { Redirect::permanent("/é") }))
        .route(
            "/built",
            get(|| async {
                let built = Response::builder().status(299).header("x-c", "4");
                built.body(Body::from("built")).unwrap()
            }),
        )
        .route(
            "/setlength",
            get(|| async { ([(header::CONTENT_LENGTH, "4")], "four") }),
        )
        .route(
            "/closes",
            get(|| async { ([(header::CONNECTION, "close")], "last") }),
        )
        .route(
            "/upgrade",
            get(|| async { ([(header::CONNECTION, "upgrade, x")], "u") }),
        )
        .route("/dated", get(|| async { ([(header::DATE, "then")], "d") }))
        .route("/early", get(|| async { StatusCode::EARLY_HINTS }))
        .route("/switch", get(|| async { StatusCode::SWITCHING_PROTOCOLS }))
        .route("/says/{lines}/{is_old}/{status}", get(says))
}

async fn collect_some(body: Body) -> String {
    match to_bytes(body, 100).await {
        Ok(bytes) => format!("{} bytes", bytes.len()),
        Err(e) => e.to_string(),
    }
}

async fn show_page(Form(page): Form<Page>) -> String {
    format!("{page:?}")
}

fn bodies() -> Router<AppState> {
    let sized = || async {
        let chunks = sizes(3, 4).map(Ok::<Vec<u8>, io::Error>);
        (
            [(header::CONTENT_LENGTH, "12")],
            Body::from_stream(stream::iter(chunks)),
        )
    };
    let with_trailers = || async { ([(header::TRAILER, "x-sum")], Body::new(WithTrailers(0))) };
    let after_a_while = |Path(ms): Path<u64>, body: Bytes| async move {
        wait(ms).await;
        format!("after {ms} with {}", body.len())
    };
    let count = |body: Bytes| async move { body.len().to_string() };
    Router::new()
        .route("/stream/{count}/{size}", get(stream_chunks))
        .route("/slowly/{count}/{size}", get(stream_slowly))
        .route("/fails", get(stream_fails))
        .route("/sized", get(sized))
        .route("/trailers", get(with_trailers))
        .route("/bytes", post(|body: Bytes| async move { body }))
        .route("/string", post(|body: String| async move { body }))
        .route("/body", post(|body: Body| async move { body }))
        .route("/read", any(read_stream))
        .route("/first", any(first_chunk_only))
        .route("/ignore", any(|| async { "ignored" }))
        .route("/collect", post(collect_some))
        .route(
            "/small",
            post(|body: Bytes| async move { body }).layer(DefaultBodyLimit::max(10)),
        )
        .route("/large", post(count).layer(DefaultBodyLimit::disable()))
        .route(
            "/json",
            post(|Json(thing): Json<Thing>| async move { Json(thing) }),
        )
        .route("/jsonwhy", post(json_or_why))
        .route(
            "/jsonopt",
            post(|json: Option<Json<Thing>>| async move { json.is_some().to_string() }),
        )
        .route(
            "/jsonvalue",
            post(|Json(value): Json<AnyJson>| async move { Json(value) }),
        )
        .route("/form", get(show_page).post(show_page))
        .route(
            "/rawform",
            any(|RawForm(form): RawForm| async move { form }),
        )
        .route("/slow/{ms}", any(after_a_while))
}

macro_rules! show {
    ($extractor:ident<$type:ty>) => {
        |$extractor(value): $extractor<$type>| async move { format!("{value:?}") }
    };
}

fn parameters() -> Router<AppState> {
    let of_states = |State(state): State<AppState>, State(Name(name)): State<Name>| async move {
        format!("{} {name}", state.number)
    };
    let maybe_number = |n: Option<Extension<Number>>| async move {
        n.map(|Extension(Number(n))| n).unwrap_or(0).to_string()
    };
    Router::new()
        .route("/i64/{n}", get(show!(Path<i64>)))
        .route("/u8/{n}", get(show!(Path<u8>)))
        .route("/f64/{n}", get(show!(Path<f64>)))
        .route("/bool/{b}", get(show!(Path<bool>)))
        .route("/char/{c}", get(show!(Path<char>)))
        .route("/string/{s}", get(show!(Path<String>)))
        .route("/pair/{a}/{b}", get(show!(Path<(String, i64)>)))
        .route(
            "/three/{a}/x/{b}/{c}",
            get(show!(Path<(String, u32, String)>)),
        )
        .route("/toofew/{a}", get(show!(Path<(String, String)>)))
        .route("/toomany/{a}/{b}", get(show!(Path<String>)))
        .route("/none", get(show!(Path<String>)))
        .route(
            "/maybe/{a}",
            get(|a: Option<Path<u8>>| async move { a.is_some().to_string() }),
        )
        .route(
            "/maybe",
            get(|a: Option<Path<u8>>| async move { a.is_some().to_string() }),
        )
        .route("/struct/{id}/{kind}", get(show!(Path<Params>)))
        .route("/missing/{id}", get(show!(Path<Params>)))
        .route("/map/{a}/{b}", get(show!(Path<BTreeMap<String, String>>)))
        .route("/list/{a}/{b}", get(show!(Path<Vec<String>>)))
        .route("/named/{a}/{b}", get(show!(Path<Vec<(String, String)>>)))
        .route("/numbers/{a}/{b}", get(show!(Path<Vec<u8>>)))
        .route("/kind/{k}", get(show!(Path<Kind>)))
        .route("/rest/{*rest}", get(show!(Path<String>)))
        .route("/query", get(show!(Query<Page>)))
        .route("/pairs", get(show!(Query<Vec<(String, String)>>)))
        .route("/querymap", get(show!(Query<BTreeMap<String, u8>>)))
        .route(
            "/rawquery",
            get(|RawQuery(q): RawQuery| async move { format!("{q:?}") }),
        )
        .route("/head", any(echo_head))
        .route(
            "/caller",
            get(|Caller(caller): Caller| async move { caller }),
        )
        .route("/state", get(of_states))
        .route(
            "/number",
            get(|Extension(Number(n)): Extension<Number>| async move { n.to_string() }),
        )
        .route("/maybenumber", get(maybe_number))
}

/// Routers in routers, with fallbacks and layers at every level.
fn nested() -> Router<AppState> {
    let inner = Router::new()
        .route("/", get(echo_head))
        .route("/a", get(echo_head).post(echo_head))
        .route("/a/{b}", delete(echo_head))
        .route_layer(middleware::from_fn_with_state("inner-route", mark_order))
        .route("/late", get(|| async { "late" }));
    let with_fallback = Router::new()
        .route("/x", get(|| async { "x" }))
        .fallback(|uri: Uri| async move { (StatusCode::GONE, format!("inner fallback {uri}")) })
        .layer(middleware::from_fn_with_state("inner", mark_order));
    let of_both = |Path((a, b)): Path<(String, String)>, uri: Uri| async move {
        format!("{a:?} {b:?} {uri}")
    };
    let by_parameter = Router::new().route("/{b}", get(of_both));
    let alone: Router = Router::new().route("/in", get(echo_head));
    Router::new()
        .nest("/plain", inner.clone())
        .nest("/slash/", inner)
        .nest("/fallback", with_fallback)
        .nest("/by/{a}", by_parameter)
        .nest_service("/service", alone.clone())
        .route_service("/routeservice", alone.fallback(|| async { "service" }))
        .merge(Router::new().route("/merged", get(|| async { "merged" })))
        .route("/merged", post(|| async { "merged by post" }))
}

pub fn app() -> Router {
    let state = AppState {
        name: Name("test".to_string()),
        number: 5,
    };
    let guard = middleware::from_fn_with_state(state.clone(), needs_caller);
    Router::new()
        .nest("/values", values())
        .nest("/bodies", bodies())
        .nest("/params", parameters())
        .nest("/nested", nested())
        .nest(
            "/numbered",
            parameters().layer(middleware::from_fn(add_number)),
        )
        .nest("/guarded", values().route_layer(guard))
        .layer(middleware::from_fn_with_state("second", mark_order))
        .layer(middleware::from_fn_with_state("first", mark_order))
        .with_state(state)
}

/// Another top level: fallbacks for paths and methods, and the layers of tower-http.
pub fn other_app(files: &std::path::Path) -> Router {
    use th::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};
    use th::services::{ServeDir, ServeFile};

    let origins = [
        HeaderValue::from_static("https://a.example"),
        HeaderValue::from_static("http://localhost:1"),
    ];
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_credentials(true)
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION])
        .expose_headers([header::ETAG, header::CONTENT_RANGE]);
    let open = CorsLayer::permissive().max_age(Duration::from_secs(60));
    let mirror = CorsLayer::new()
        .allow_headers(AllowHeaders::mirror_request())
        .allow_methods(AllowMethods::mirror_request())
        .allow_origin(AllowOrigin::predicate(|origin: &HeaderValue, _: &Parts| {
            origin.as_bytes().starts_with(b"https")
        }));
    let gone = StatusCode::GATEWAY_TIMEOUT;
    let timeout = th::timeout::TimeoutLayer::with_status_code(gone, Duration::from_millis(40));
    let index = ServeFile::new(files.join("index.html"));
    let marked = |mark: &'static str| middleware::from_fn_with_state(mark, mark_order);
    let several = tw::ServiceBuilder::new()
        .layer(marked("built-outer"))
        .layer(tw::util::option_layer(Some(marked("some"))))
        .layer(tw::util::option_layer(None::<DefaultBodyLimit>))
        .layer(marked("built-inner"));
    let takes_too_long = || async {
        wait(5000).await;
        "slow"
    };
    Router::new()
        .route(
            "/cors",
            get(|| async { ([(header::VARY, "accept")], "c") })
                .post(|| async { "p" })
                .layer(cors),
        )
        .route("/open", get(|| async { "o" }).layer(open))
        .route("/mirror", any(|| async { "m" }).layer(mirror))
        .route("/fast", get(|| async { "fast" }).layer(timeout))
        .route("/slow", get(takes_too_long).layer(timeout))
        .route("/several", get(|| async { "x" }).layer(several))
        .route("/get", get(|| async { "g" }))
        .route(
            "/post",
            post(|| async { "p" }).fallback(|| async { (StatusCode::IM_A_TEAPOT, "own") }),
        )
        .nest_service("/dir", ServeDir::new(files))
        .nest_service("/spa", ServeDir::new(files).fallback(index.clone()))
        .route_service("/one", index)
        .method_not_allowed_fallback(|method: Method| async move {
            (StatusCode::METHOD_NOT_ALLOWED, format!("not {method}"))
        })
        .fallback(|uri: Uri| async move { (StatusCode::NOT_FOUND, format!("nothing at {uri}")) })
}
