use std::convert::Infallible;
use std::fmt;
use std::task::{Context, Poll};

use rattle_httpcore::Method;

use super::{Fallback, Route, RouteLayer, Started, Target, erase_layer};
use crate::BoxFuture;
use crate::extract::Request;
use crate::handler::Handler;
use crate::response::{IntoResponse, Response};
use crate::rules;
use crate::tower::{Layer, Service};

pub(super) const NO_ROUTES: &str = "Adding a route_layer before any routes is a no-op. \
                                    Add the routes you want the layer to apply to first.";

/// The methods in the order in which overlaps are looked for.
const METHODS: [Method; 9] = [
    Method::GET,
    Method::HEAD,
    Method::DELETE,
    Method::OPTIONS,
    Method::PATCH,
    Method::POST,
    Method::PUT,
    Method::TRACE,
    Method::CONNECT,
];

/// The places of `GET` and `HEAD` in it.
const GET: usize = 0;
const HEAD: usize = 1;

fn index_of(method: &Method) -> Option<usize> {
    METHODS.iter().position(|known| known == method)
}

/// Sends each request to the handler of its method.
#[must_use]
pub struct MethodRouter<S = ()> {
    /// One place for each of `METHODS`.
    targets: Vec<Option<Target<S>>>,
    fallback: Target<S>,
    is_default_fallback: bool,
    /// The methods for the `allow` header. None if there is to be none.
    allow: Option<String>,
}

impl<S> Clone for MethodRouter<S> {
    fn clone(&self) -> MethodRouter<S> {
        MethodRouter {
            targets: self.targets.clone(),
            fallback: self.fallback.clone(),
            is_default_fallback: self.is_default_fallback,
            allow: self.allow.clone(),
        }
    }
}

impl<S> fmt::Debug for MethodRouter<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MethodRouter")
            .field("allow", &self.allow)
            .finish()
    }
}

impl<S: Clone + Send + Sync + 'static> Default for MethodRouter<S> {
    fn default() -> MethodRouter<S> {
        MethodRouter::new()
    }
}

fn add_allowed(allow: &mut String, method: &str) {
    if !allow.contains(method) {
        if !allow.is_empty() {
            allow.push(',');
        }
        allow.push_str(method);
    }
}

macro_rules! methods {
    ($($name:ident $method:ident;)*) => {
        $(
            /// Sends requests of this method to a handler, and others to none yet.
            pub fn $name<H, T, S>(handler: H) -> MethodRouter<S>
            where
                H: Handler<T, S>,
                T: 'static,
                S: Clone + Send + Sync + 'static,
            {
                MethodRouter::new().on(Method::$method, Target::from_handler(handler))
            }
        )*

        impl<S: Clone + Send + Sync + 'static> MethodRouter<S> {
            $(
                pub fn $name<H: Handler<T, S>, T: 'static>(self, handler: H) -> MethodRouter<S> {
                    self.on(Method::$method, Target::from_handler(handler))
                }
            )*
        }
    };
}

methods! {
    connect CONNECT;
    delete DELETE;
    get GET;
    head HEAD;
    options OPTIONS;
    patch PATCH;
    post POST;
    put PUT;
    trace TRACE;
}

/// Sends requests of any method to a handler. Other handlers can be added for some methods.
pub fn any<H, T, S>(handler: H) -> MethodRouter<S>
where
    H: Handler<T, S>,
    T: 'static,
    S: Clone + Send + Sync + 'static,
{
    let mut router = MethodRouter::new().fallback(handler);
    router.allow = None;
    router
}

/// Sends requests of one method to a service. axum has a function for each method.
pub fn on_service<T, S>(method: Method, service: T) -> MethodRouter<S>
where
    T: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
    T::Response: IntoResponse,
    T::Future: Send + 'static,
    S: Clone + Send + Sync + 'static,
{
    MethodRouter::new().on(method, Target::Route(Route::new(service)))
}

impl<S: Clone + Send + Sync + 'static> MethodRouter<S> {
    pub fn new() -> MethodRouter<S> {
        MethodRouter {
            targets: METHODS.iter().map(|_| None).collect(),
            fallback: Target::Route(Route::new(Fallback::MethodNotAllowed)),
            is_default_fallback: true,
            allow: Some(String::new()),
        }
    }

    fn on(mut self, method: Method, target: Target<S>) -> MethodRouter<S> {
        let at = index_of(&method).expect("no handlers for unusual methods");
        if self.targets[at].is_some() {
            panic!(
                "Overlapping method route. Cannot add two method routes that both handle `{}`",
                method
            );
        }
        self.targets[at] = Some(target);
        if let Some(allow) = &mut self.allow {
            add_allowed(allow, method.as_str());
            if method == Method::GET {
                add_allowed(allow, "HEAD");
            }
        }
        self
    }

    /// Handles the other methods.
    pub fn fallback<H: Handler<T, S>, T: 'static>(self, handler: H) -> MethodRouter<S> {
        self.with_fallback(Target::from_handler(handler))
    }

    fn with_fallback(mut self, target: Target<S>) -> MethodRouter<S> {
        self.fallback = target;
        self.is_default_fallback = false;
        self
    }

    /// Replaces only the fallback that nobody chose.
    pub(super) fn set_default_fallback(&mut self, target: &Target<S>) {
        if self.is_default_fallback {
            self.fallback = target.clone();
            self.is_default_fallback = false;
        }
    }

    pub(super) fn wrap(&mut self, layer: &RouteLayer) {
        self.wrap_targets(layer);
        self.fallback = self.fallback.clone().wrap(layer);
    }

    fn wrap_targets(&mut self, layer: &RouteLayer) {
        for target in &mut self.targets {
            if let Some(inner) = target.take() {
                *target = Some(inner.wrap(layer));
            }
        }
    }

    /// Wraps all handlers so far and the fallback.
    pub fn layer<L>(mut self, layer: L) -> MethodRouter<S>
    where
        L: Layer<Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Error: Into<Infallible> + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        self.wrap(&erase_layer(layer));
        self
    }

    /// Wraps all handlers so far, but not the fallback.
    pub fn route_layer<L>(mut self, layer: L) -> MethodRouter<S>
    where
        L: Layer<Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        if self.targets.iter().all(|target| target.is_none()) {
            panic!("{}", NO_ROUTES);
        }
        self.wrap_targets(&erase_layer(layer));
        self
    }

    /// Adds another's handlers. `path` is for the message if both have one for a method.
    pub(super) fn merge_for_path(
        mut self,
        path: Option<&str>,
        other: MethodRouter<S>,
    ) -> Result<MethodRouter<S>, String> {
        for (at, target) in other.targets.into_iter().enumerate() {
            if target.is_none() {
                continue;
            }
            if self.targets[at].is_none() {
                self.targets[at] = target;
                continue;
            }
            let method = METHODS[at].clone();
            return Err(match path {
                Some(path) => format!(
                    "Overlapping method route. Handler for `{} {}` already exists",
                    method, path
                ),
                None => format!(
                    "Overlapping method route. Cannot merge two method routes that both define `{}`",
                    method
                ),
            });
        }
        if !self.is_default_fallback && !other.is_default_fallback {
            return Err(String::from(
                "Cannot merge two `MethodRouter`s that both have a fallback",
            ));
        }
        if self.is_default_fallback {
            self.fallback = other.fallback;
            self.is_default_fallback = other.is_default_fallback;
        }
        self.allow = match (self.allow, other.allow) {
            (Some(first), Some(second)) if first.is_empty() || second.is_empty() => {
                Some(first + second.as_str())
            }
            (Some(first), Some(second)) => Some(format!("{},{}", first, second)),
            _ => None,
        };
        Ok(self)
    }

    pub fn merge(self, other: MethodRouter<S>) -> MethodRouter<S> {
        super::expect_route(self.merge_for_path(None, other))
    }

    pub fn with_state<S2>(self, state: S) -> MethodRouter<S2> {
        self.give_state(&state)
    }

    pub(super) fn give_state<S2>(self, state: &S) -> MethodRouter<S2> {
        let targets = self.targets.into_iter();
        MethodRouter {
            targets: targets
                .map(|target| target.map(|target| target.give_state(state)))
                .collect(),
            fallback: self.fallback.give_state(state),
            is_default_fallback: self.is_default_fallback,
            allow: self.allow,
        }
    }

    pub(super) fn start(&self, request: Request, state: S) -> Started {
        let method = request.method().clone();
        let mut has = [false; METHODS.len()];
        for (has, target) in has.iter_mut().zip(self.targets.iter()) {
            *has = target.is_some();
        }
        let chosen = rules::choose(has.as_slice(), index_of(&method), GET, HEAD);
        match chosen.and_then(|at| self.targets[at].as_ref()) {
            Some(target) => Started::new(&method, target.start(request, state), None),
            None => Started::new(
                &method,
                self.fallback.start(request, state),
                self.allow.clone(),
            ),
        }
    }
}

/// So that a router can fall back to one.
impl<S: Clone + Send + Sync + 'static> Handler<(), S> for MethodRouter<S> {
    type Future = BoxFuture<Response>;

    fn call(self, request: Request, state: S) -> BoxFuture<Response> {
        let started = self.start(request, state);
        Box::pin(started.complete())
    }

    fn call_boxed(self, request: Request, state: S) -> BoxFuture<Response> {
        self.call(request, state)
    }
}

impl Service<Request> for MethodRouter<()> {
    type Response = Response;
    type Error = Infallible;
    type Future = BoxFuture<Result<Response, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request) -> Self::Future {
        let started = self.start(request, ());
        Box::pin(async move { Ok(started.complete().await) })
    }
}
