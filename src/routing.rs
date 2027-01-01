//! `Router`, and which method goes to which handler.

use std::any::Any;
use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;
use std::task::{Context, Poll};

use rattle_httpcore::header::{self, HeaderValue};
use rattle_httpcore::{Bytes, Method, StatusCode};

use crate::body::{Body, HttpBody};
use crate::extract::Request;
use crate::handler::Handler;
use crate::response::{IntoResponse, Response};
use crate::tower::{Layer, Service};
use crate::{BoxError, BoxFuture};

mod matcher;
mod method_router;
mod path_router;
mod strip_prefix;

pub use method_router::{
    MethodRouter, any, connect, delete, get, head, on_service, options, patch, post, put, trace,
};
use path_router::PathRouter;

// --- services without their type -------------------------------------------------------------

/// Any service from a request to a response. A clone shares it.
pub struct Route(Arc<dyn AnyService>);

trait AnyService: Send + Sync {
    fn start(&self, request: Request) -> BoxFuture<Response>;
}

struct Erased<T>(T);

impl<T> AnyService for Erased<T>
where
    T: Service<Request> + Clone + Send + Sync + 'static,
    T::Response: IntoResponse,
    T::Error: Into<Infallible>,
    T::Future: Send + 'static,
{
    fn start(&self, request: Request) -> BoxFuture<Response> {
        let mut service = self.0.clone();
        Box::pin(async move {
            if let Err(e) = std::future::poll_fn(|cx| service.poll_ready(cx)).await {
                match e.into() {}
            }
            let answer = T::call(&mut service, request);
            match answer.await {
                Ok(response) => response.into_response(),
                Err(e) => match e.into() {},
            }
        })
    }
}

/// A handler with its state. It is always ready, so its own future will do.
struct Ready<H, T, S> {
    handler: H,
    state: S,
    arguments: std::marker::PhantomData<fn() -> T>,
}

impl<H, T, S> AnyService for Ready<H, T, S>
where
    H: Handler<T, S>,
    T: 'static,
    S: Clone + Send + Sync + 'static,
{
    fn start(&self, request: Request) -> BoxFuture<Response> {
        H::call_boxed(self.handler.clone(), request, self.state.clone())
    }
}

impl Route {
    pub(crate) fn new<T>(service: T) -> Route
    where
        T: Service<Request> + Clone + Send + Sync + 'static,
        T::Response: IntoResponse,
        T::Error: Into<Infallible>,
        T::Future: Send + 'static,
    {
        Route(Arc::new(Erased(service)))
    }

    pub(crate) fn start(&self, request: Request) -> BoxFuture<Response> {
        self.0.start(request)
    }

    pub(crate) fn wrap(self, layer: &RouteLayer) -> Route {
        (**layer)(self)
    }
}

impl Clone for Route {
    fn clone(&self) -> Route {
        Route(Arc::clone(&self.0))
    }
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Route").finish()
    }
}

impl Service<Request> for Route {
    type Response = Response;
    type Error = Infallible;
    type Future = BoxFuture<Result<Response, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request) -> Self::Future {
        let is_connect = *request.method() == Method::CONNECT;
        let answer = self.start(request);
        Box::pin(async move { Ok(finish(answer.await, is_connect, None)) })
    }
}

/// A layer without its type.
pub(crate) type RouteLayer = Arc<dyn Fn(Route) -> Route + Send + Sync>;

fn erase_layer<L>(layer: L) -> RouteLayer
where
    L: Layer<Route> + Send + Sync + 'static,
    L::Service: Service<Request> + Clone + Send + Sync + 'static,
    <L::Service as Service<Request>>::Response: IntoResponse,
    <L::Service as Service<Request>>::Error: Into<Infallible>,
    <L::Service as Service<Request>>::Future: Send + 'static,
{
    Arc::new(move |route: Route| Route::new(layer.layer(route)))
}

/// A handler that gets its state later. A clone shares it.
pub(crate) struct Waiting<S>(Arc<dyn AnyHandler<S>>);

trait AnyHandler<S>: Send + Sync {
    fn give_state(&self, state: S) -> Route;
}

struct ErasedHandler<H, T> {
    handler: H,
    arguments: std::marker::PhantomData<fn() -> T>,
}

impl<H, T, S> AnyHandler<S> for ErasedHandler<H, T>
where
    H: Handler<T, S>,
    T: 'static,
    S: Clone + Send + Sync + 'static,
{
    fn give_state(&self, state: S) -> Route {
        Route(Arc::new(Ready::<H, T, S> {
            handler: self.handler.clone(),
            state,
            arguments: std::marker::PhantomData,
        }))
    }
}

struct LayeredHandler<S> {
    inner: Waiting<S>,
    layer: RouteLayer,
}

impl<S: 'static> AnyHandler<S> for LayeredHandler<S> {
    fn give_state(&self, state: S) -> Route {
        self.inner.0.give_state(state).wrap(&self.layer)
    }
}

impl<S> Clone for Waiting<S> {
    fn clone(&self) -> Waiting<S> {
        Waiting(Arc::clone(&self.0))
    }
}

/// What a method or a fallback leads to.
pub(crate) enum Target<S> {
    Route(Route),
    Handler(Waiting<S>),
}

impl<S> Clone for Target<S> {
    fn clone(&self) -> Target<S> {
        match self {
            Target::Route(route) => Target::Route(route.clone()),
            Target::Handler(handler) => Target::Handler(handler.clone()),
        }
    }
}

impl<S: Clone + Send + Sync + 'static> Target<S> {
    fn from_handler<H: Handler<T, S>, T: 'static>(handler: H) -> Target<S> {
        let arguments = std::marker::PhantomData;
        Target::Handler(Waiting(Arc::new(ErasedHandler::<H, T> {
            handler,
            arguments,
        })))
    }

    fn wrap(self, layer: &RouteLayer) -> Target<S> {
        match self {
            Target::Route(route) => Target::Route(route.wrap(layer)),
            Target::Handler(inner) => {
                let layer = Arc::clone(layer);
                Target::Handler(Waiting(Arc::new(LayeredHandler { inner, layer })))
            }
        }
    }

    fn give_state<S2>(self, state: &S) -> Target<S2> {
        match self {
            Target::Route(route) => Target::Route(route),
            Target::Handler(handler) => Target::Route(handler.0.give_state(state.clone())),
        }
    }

    fn start(&self, request: Request, state: S) -> BoxFuture<Response> {
        match self {
            Target::Route(route) => route.start(request),
            Target::Handler(handler) => handler.0.give_state(state).start(request),
        }
    }
}

/// The answer to what matches no route.
#[derive(Clone, Copy)]
pub(crate) enum Fallback {
    NotFound,
    MethodNotAllowed,
}

impl Service<Request> for Fallback {
    type Response = Response;
    type Error = Infallible;
    type Future = std::future::Ready<Result<Response, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _request: Request) -> Self::Future {
        let status = match self {
            Fallback::NotFound => StatusCode::NOT_FOUND,
            Fallback::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
        };
        std::future::ready(Ok(status.into_response()))
    }
}

/// How the router completes a handler's response.
struct Finish {
    is_head: bool,
    /// The `allow` header of a path that has no such method.
    allow: Option<String>,
}

/// Applies what axum does to a response on its way out. There is a `Finish` if a handler made it.
fn finish(mut response: Response, is_connect: bool, finish: Option<Finish>) -> Response {
    if is_connect && response.status().is_success() {
        let has_length = response.headers().contains_key(header::CONTENT_LENGTH)
            || response.headers().contains_key(header::TRANSFER_ENCODING);
        if has_length || response.size_hint().lower() != 0 {
            return response.map(|_| Body::empty());
        }
        return response;
    }
    let Some(finish) = finish else {
        return response;
    };
    if let Some(allow) = finish.allow
        && !response.headers().contains_key(header::ALLOW)
    {
        let allow = HeaderValue::try_from(allow).expect("invalid `Allow` header");
        response.headers_mut().insert(header::ALLOW, allow);
    }
    if !response.headers().contains_key(header::CONTENT_LENGTH)
        && let Some(size) = response.size_hint().exact()
    {
        response
            .headers_mut()
            .insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    }
    if finish.is_head {
        *response.body_mut() = Body::empty();
    }
    response
}

/// A future of a response, before the router completes it.
pub(crate) struct Started {
    answer: BoxFuture<Response>,
    is_connect: bool,
    finish: Option<Finish>,
}

impl Started {
    fn new(request_method: &Method, answer: BoxFuture<Response>, allow: Option<String>) -> Started {
        Started {
            answer,
            is_connect: *request_method == Method::CONNECT,
            finish: Some(Finish {
                is_head: *request_method == Method::HEAD,
                allow,
            }),
        }
    }

    /// For a service, whose response stays as it is.
    fn service(request_method: &Method, answer: BoxFuture<Response>) -> Started {
        Started {
            answer,
            is_connect: *request_method == Method::CONNECT,
            finish: None,
        }
    }

    pub(crate) async fn complete(self) -> Response {
        finish(self.answer.await, self.is_connect, self.finish)
    }
}

// --- the router ------------------------------------------------------------------------------

/// Sends each request to the handler of its path and method. `S` is the state that is still missing.
#[must_use]
pub struct Router<S = ()> {
    inner: Arc<Inner<S>>,
}

struct Inner<S> {
    paths: PathRouter<S>,
    /// The fallbacks of nested routers, and this one's own.
    fallbacks: PathRouter<S>,
    has_fallback: bool,
    /// For what isn't even a path, such as `*`.
    catch_all: Target<S>,
}

impl<S> Clone for Router<S> {
    fn clone(&self) -> Router<S> {
        Router {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<S> Clone for Inner<S> {
    fn clone(&self) -> Inner<S> {
        Inner {
            paths: self.paths.clone(),
            fallbacks: self.fallbacks.clone(),
            has_fallback: self.has_fallback,
            catch_all: self.catch_all.clone(),
        }
    }
}

impl<S> fmt::Debug for Router<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Router")
            .field("paths", &self.inner.paths)
            .field("has_fallback", &self.inner.has_fallback)
            .finish()
    }
}

impl<S: Clone + Send + Sync + 'static> Default for Router<S> {
    fn default() -> Router<S> {
        Router::new()
    }
}

/// Panics with the message of an error that only a wrong program makes.
fn expect_route<T>(result: Result<T, String>) -> T {
    match result {
        Ok(value) => value,
        Err(message) => panic!("{}", message),
    }
}

const TWO_FALLBACKS: &str = "Cannot merge two `Router`s that both have a fallback";

impl<S: Clone + Send + Sync + 'static> Router<S> {
    pub fn new() -> Router<S> {
        let not_found = Route::new(Fallback::NotFound);
        let mut fallbacks = PathRouter::new(true);
        fallbacks.set_fallback(&path_router::Endpoint::Route(not_found.clone()));
        Router {
            inner: Arc::new(Inner {
                paths: PathRouter::new(false),
                fallbacks,
                has_fallback: false,
                catch_all: Target::Route(not_found),
            }),
        }
    }

    fn change<F: FnOnce(&mut Inner<S>)>(self, change: F) -> Router<S> {
        let mut inner = self.into_inner();
        change(&mut inner);
        Router {
            inner: Arc::new(inner),
        }
    }

    fn into_inner(self) -> Inner<S> {
        match Arc::try_unwrap(self.inner) {
            Ok(inner) => inner,
            Err(shared) => (*shared).clone(),
        }
    }

    /// Lets segments begin with `:` or `*`, which had a meaning before axum 0.8.
    pub fn without_v07_checks(self) -> Router<S> {
        self.change(|inner| inner.paths.checks_v07 = false)
    }

    /// Adds handlers for a path such as `/a/{id}` or `/files/{*path}`.
    pub fn route(self, path: &str, methods: MethodRouter<S>) -> Router<S> {
        self.change(|inner| expect_route(inner.paths.route(path, methods)))
    }

    /// Adds a service for a path.
    pub fn route_service<T>(self, path: &str, service: T) -> Router<S>
    where
        T: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
        T::Response: IntoResponse,
        T::Future: Send + 'static,
    {
        let endpoint = path_router::Endpoint::Route(Route::new(service));
        self.change(|inner| expect_route(inner.paths.route_endpoint(path, endpoint)))
    }

    /// Adds a router's routes below `path`. Their handlers see the URI without it.
    pub fn nest(self, path: &str, router: Router<S>) -> Router<S> {
        if path.is_empty() || path == "/" {
            panic!("Nesting at the root is no longer supported. Use merge instead.");
        }
        let router = router.into_inner();
        self.change(|inner| {
            expect_route(inner.paths.nest(path, router.paths));
            if router.has_fallback {
                expect_route(inner.fallbacks.nest(path, router.fallbacks));
            }
        })
    }

    /// Sends everything below `path` to a service.
    pub fn nest_service<T>(self, path: &str, service: T) -> Router<S>
    where
        T: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
        T::Response: IntoResponse,
        T::Future: Send + 'static,
    {
        if path.is_empty() || path == "/" {
            panic!("Nesting at the root is no longer supported. Use fallback_service instead.");
        }
        let route = Route::new(service);
        self.change(|inner| expect_route(inner.paths.nest_route(path, route)))
    }

    /// Adds another router's routes, and its fallback if this one has none.
    pub fn merge<R: Into<Router<S>>>(self, other: R) -> Router<S> {
        let other: Router<S> = other.into();
        let other = other.into_inner();
        self.change(|inner| {
            expect_route(inner.paths.merge(other.paths));
            if inner.has_fallback && other.has_fallback {
                panic!("{}", TWO_FALLBACKS);
            }
            if inner.has_fallback {
                let own = std::mem::replace(&mut inner.fallbacks, other.fallbacks);
                expect_route(inner.fallbacks.merge(own));
            } else {
                expect_route(inner.fallbacks.merge(other.fallbacks));
                inner.has_fallback = other.has_fallback;
                inner.catch_all = other.catch_all;
            }
        })
    }

    /// Wraps all routes so far and the fallback.
    pub fn layer<L>(self, layer: L) -> Router<S>
    where
        L: Layer<Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Error: Into<Infallible> + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        let layer = erase_layer(layer);
        self.change(|inner| {
            inner.paths.wrap(&layer);
            inner.fallbacks.wrap(&layer);
            inner.catch_all = inner.catch_all.clone().wrap(&layer);
        })
    }

    /// Wraps all routes so far, but not the fallback.
    pub fn route_layer<L>(self, layer: L) -> Router<S>
    where
        L: Layer<Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Error: Into<Infallible> + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        if !self.has_routes() {
            panic!("{}", method_router::NO_ROUTES);
        }
        let layer = erase_layer(layer);
        self.change(|inner| inner.paths.wrap(&layer))
    }

    pub fn has_routes(&self) -> bool {
        self.inner.paths.has_routes()
    }

    /// Handles what no route matches.
    pub fn fallback<H: Handler<T, S>, T: 'static>(self, handler: H) -> Router<S> {
        self.change(|inner| {
            inner.catch_all = Target::from_handler(handler.clone());
            let endpoint = path_router::Endpoint::Methods(any(handler));
            inner.fallbacks.set_fallback(&endpoint);
            inner.has_fallback = true;
        })
    }

    /// Sends what no route matches to a service.
    pub fn fallback_service<T>(self, service: T) -> Router<S>
    where
        T: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
        T::Response: IntoResponse,
        T::Future: Send + 'static,
    {
        let route = Route::new(service);
        self.change(|inner| {
            inner.catch_all = Target::Route(route.clone());
            inner
                .fallbacks
                .set_fallback(&path_router::Endpoint::Route(route));
            inner.has_fallback = true;
        })
    }

    /// Handles methods that a path of the routes so far doesn't have.
    pub fn method_not_allowed_fallback<H: Handler<T, S>, T: 'static>(
        self,
        handler: H,
    ) -> Router<S> {
        self.change(|inner| {
            inner
                .paths
                .set_method_fallback(&Target::from_handler(handler))
        })
    }

    /// Gives the handlers the state that they extract with `State`.
    pub fn with_state<S2>(self, state: S) -> Router<S2> {
        let inner = self.into_inner();
        Router {
            inner: Arc::new(Inner {
                paths: inner.paths.give_state(&state),
                fallbacks: inner.fallbacks.give_state(&state),
                has_fallback: inner.has_fallback,
                catch_all: inner.catch_all.give_state(&state),
            }),
        }
    }

    fn start(&self, request: Request, state: S) -> Started {
        let (request, state) = match self.inner.paths.start(request, state) {
            Ok(started) => return started,
            Err(unmatched) => unmatched,
        };
        let (request, state) = match self.inner.fallbacks.start(request, state) {
            Ok(started) => return started,
            Err(unmatched) => unmatched,
        };
        let method = request.method().clone();
        Started::new(&method, self.inner.catch_all.start(request, state), None)
    }
}

impl Router<()> {
    /// For `serve`, which takes a router as it is, too.
    pub fn into_make_service(self) -> Router<()> {
        self
    }
}

impl<B> Service<rattle_httpcore::Request<B>> for Router<()>
where
    B: HttpBody<Data = Bytes> + Send + Any,
    B::Error: Into<BoxError>,
{
    type Response = Response;
    type Error = Infallible;
    type Future = BoxFuture<Result<Response, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: rattle_httpcore::Request<B>) -> Self::Future {
        let started = self.start(request.map(Body::new), ());
        Box::pin(async move { Ok(started.complete().await) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::to_bytes;
    use crate::extract::{Path, State};
    use crate::middleware::{Next, from_fn};
    use crate::tower::ServiceExt;

    fn request(method: &str, uri: &str) -> Request {
        rattle_httpcore::Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap()
    }

    async fn answer(app: &Router, method: &str, uri: &str) -> (u16, String, String) {
        let response = app.clone().oneshot(request(method, uri)).await.unwrap();
        let allow = match response.headers().get("allow") {
            Some(allow) => allow.to_str().unwrap().to_string(),
            None => String::new(),
        };
        let status = response.status().as_u16();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, allow, String::from_utf8(Vec::from(body)).unwrap())
    }

    fn is(found: (u16, String, String), status: u16, allow: &str, body: &str) {
        assert_eq!(
            (found.0, found.1.as_str(), found.2.as_str()),
            (status, allow, body)
        );
    }

    fn run<F: std::future::Future<Output = ()>>(future: F) {
        rattle_rt::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future);
    }

    #[test]
    fn methods_state_and_parameters() {
        run(async {
            let app: Router = Router::new()
                .route("/a/{n}", get(|State(m): State<u32>, Path(n): Path<u32>| async move {
                    (m + n).to_string()
                }))
                .route("/a/{n}", post(|| async { StatusCode::CREATED }))
                .nest("/n/{x}", Router::new().route("/b/{y}", get(
                    |Path((x, y)): Path<(String, String)>, uri: rattle_httpcore::Uri| async move {
                        format!("{x} {y} {uri}")
                    },
                )))
                .with_state(40u32);
            is(answer(&app, "GET", "/a/2").await, 200, "", "42");
            is(answer(&app, "HEAD", "/a/2").await, 200, "", "");
            is(answer(&app, "POST", "/a/2").await, 201, "", "");
            is(answer(&app, "PUT", "/a/2").await, 405, "GET,HEAD,POST", "");
            is(
                answer(&app, "GET", "/n/1/b/2?q").await,
                200,
                "",
                "1 2 /b/2?q",
            );
            is(answer(&app, "GET", "/n/1").await, 404, "", "");
            let bad = answer(&app, "GET", "/a/x").await;
            is(bad, 400, "", "Invalid URL: Cannot parse `x` to a `u32`");
        });
    }

    #[test]
    fn layers_and_fallbacks() {
        run(async {
            async fn mark(request: Request, next: Next) -> Response {
                let mut response = next.run(request).await;
                response
                    .headers_mut()
                    .append("allow", HeaderValue::from_static("seen"));
                response
            }
            let app: Router = Router::new()
                .route("/a", get(|| async { "a" }))
                .route_layer(from_fn(mark))
                .route("/b", get(|| async { "b" }))
                .fallback(|| async { (StatusCode::IM_A_TEAPOT, "none") });
            is(answer(&app, "GET", "/a").await, 200, "seen", "a");
            is(answer(&app, "GET", "/b").await, 200, "", "b");
            is(answer(&app, "GET", "/c").await, 418, "", "none");
            is(
                answer(&app.layer(from_fn(mark)), "GET", "/c").await,
                418,
                "seen",
                "none",
            );
        });
    }

    /// A handler that isn't an async function: it works before it returns its future.
    #[derive(Clone)]
    struct Counting(Arc<std::sync::atomic::AtomicUsize>);

    struct Counts;

    impl<S: Send + Sync + 'static> Handler<Counts, S> for Counting {
        type Future = std::future::Ready<Response>;

        fn call(self, _request: Request, _state: S) -> Self::Future {
            let count = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            std::future::ready(count.to_string().into_response())
        }
    }

    #[test]
    fn a_handler_starts_when_its_answer_is_polled() {
        run(async {
            let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let mut app: Router = Router::new()
                .route("/a", get(Counting(Arc::clone(&calls))))
                .fallback(post(Counting(Arc::clone(&calls))))
                .with_state(());
            for (method, uri) in [("GET", "/a"), ("POST", "/b")] {
                let before = calls.load(std::sync::atomic::Ordering::SeqCst);
                drop(Service::call(&mut app, request(method, uri)));
                let waiting = Service::call(&mut app, request(method, uri));
                assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), before);
                assert_eq!(waiting.await.unwrap().status(), StatusCode::OK);
                assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), before + 1);
            }
        });
    }

    #[test]
    fn a_method_router_as_the_fallback() {
        run(async {
            let methods = get(|State(n): State<u32>| async move { n.to_string() });
            let app: Router = Router::new()
                .route("/a", get(|| async { "a" }))
                .fallback(methods)
                .with_state(7u32);
            is(answer(&app, "GET", "/a").await, 200, "", "a");
            is(answer(&app, "GET", "/b").await, 200, "", "7");
            is(answer(&app, "PUT", "/b").await, 405, "GET,HEAD", "");
        });
    }
}
