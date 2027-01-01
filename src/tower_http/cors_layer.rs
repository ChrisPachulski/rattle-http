use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use rattle_httpcore::header::{self, HeaderMap, HeaderName, HeaderValue};
use rattle_httpcore::request::Parts;
use rattle_httpcore::{Method, Request, Response};

use crate::tower::{Layer, Service};

const WILDCARD: HeaderValue = HeaderValue::from_static("*");

/// Stands for `*`.
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct Any;

fn joined<'a, I: Iterator<Item = &'a str>>(values: I) -> Option<HeaderValue> {
    let values: Vec<&str> = values.collect();
    if values.is_empty() {
        return None;
    }
    Some(HeaderValue::try_from(values.join(",")).expect("names and methods are valid"))
}

/// The value of a header that lists what is allowed.
#[derive(Clone, Debug, Default)]
enum Allowed {
    #[default]
    Nothing,
    These(HeaderValue),
    /// Whatever the request asks for.
    AsRequested,
}

impl Allowed {
    fn list<'a, I: Iterator<Item = &'a str>>(values: I) -> Allowed {
        match joined(values) {
            Some(value) => Allowed::These(value),
            None => Allowed::Nothing,
        }
    }

    fn is_wildcard(&self) -> bool {
        matches!(self, Allowed::These(value) if *value == WILDCARD)
    }

    /// Adds the header `name`. `asked` is the name of the request's header.
    fn add(&self, name: HeaderName, asked: HeaderName, parts: &Parts, headers: &mut HeaderMap) {
        let value = match self {
            Allowed::Nothing => return,
            Allowed::These(value) => value.clone(),
            Allowed::AsRequested => match parts.headers.get(asked) {
                Some(value) => value.clone(),
                None => return,
            },
        };
        headers.insert(name, value);
    }
}

macro_rules! lists {
    ($($(#[$doc:meta])* $name:ident of $item:ident;)*) => {
        $(
            $(#[$doc])*
            #[derive(Clone, Debug, Default)]
            #[must_use]
            pub struct $name(Allowed);

            impl $name {
                pub fn any() -> $name {
                    $name(Allowed::These(WILDCARD))
                }

                pub fn list<I: IntoIterator<Item = $item>>(items: I) -> $name {
                    let items: Vec<$item> = items.into_iter().collect();
                    $name(Allowed::list(items.iter().map(|item| item.as_str())))
                }
            }

            impl From<Any> for $name {
                fn from(_: Any) -> $name {
                    $name::any()
                }
            }

            impl From<Vec<$item>> for $name {
                fn from(items: Vec<$item>) -> $name {
                    $name::list(items)
                }
            }

            impl<const N: usize> From<[$item; N]> for $name {
                fn from(items: [$item; N]) -> $name {
                    $name::list(items)
                }
            }
        )*
    };
}

lists! {
    /// The headers that a client may send.
    AllowHeaders of HeaderName;
    /// The methods that a client may use.
    AllowMethods of Method;
    /// The headers that a script may read.
    ExposeHeaders of HeaderName;
}

impl AllowHeaders {
    pub fn mirror_request() -> AllowHeaders {
        AllowHeaders(Allowed::AsRequested)
    }
}

impl AllowMethods {
    pub fn exact(method: Method) -> AllowMethods {
        AllowMethods::list([method])
    }

    pub fn mirror_request() -> AllowMethods {
        AllowMethods(Allowed::AsRequested)
    }
}

impl From<Method> for AllowMethods {
    fn from(method: Method) -> AllowMethods {
        AllowMethods::exact(method)
    }
}

/// The origins whose scripts may see the responses.
#[derive(Clone)]
#[must_use]
pub struct AllowOrigin(Origins);

type Predicate = Arc<dyn Fn(&HeaderValue, &Parts) -> bool + Send + Sync>;

#[derive(Clone)]
enum Origins {
    Always(HeaderValue),
    List(Vec<HeaderValue>),
    Predicate(Predicate),
}

impl Default for AllowOrigin {
    fn default() -> AllowOrigin {
        AllowOrigin(Origins::List(Vec::new()))
    }
}

impl fmt::Debug for AllowOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Origins::Always(origin) => f.debug_tuple("Const").field(origin).finish(),
            Origins::List(origins) => f.debug_tuple("List").field(origins).finish(),
            Origins::Predicate(_) => f.write_str("Predicate"),
        }
    }
}

impl AllowOrigin {
    pub fn any() -> AllowOrigin {
        AllowOrigin(Origins::Always(WILDCARD))
    }

    pub fn exact(origin: HeaderValue) -> AllowOrigin {
        AllowOrigin(Origins::Always(origin))
    }

    pub fn list<I: IntoIterator<Item = HeaderValue>>(origins: I) -> AllowOrigin {
        let origins: Vec<HeaderValue> = origins.into_iter().collect();
        if origins.contains(&WILDCARD) {
            panic!(
                "Wildcard origin (`*`) cannot be passed to `AllowOrigin::list`. \
                 Use `AllowOrigin::any()` instead"
            );
        }
        AllowOrigin(Origins::List(origins))
    }

    pub fn predicate<F>(is_allowed: F) -> AllowOrigin
    where
        F: Fn(&HeaderValue, &Parts) -> bool + Send + Sync + 'static,
    {
        AllowOrigin(Origins::Predicate(Arc::new(is_allowed)))
    }

    pub fn mirror_request() -> AllowOrigin {
        AllowOrigin::predicate(|_: &HeaderValue, _: &Parts| true)
    }

    fn answer(&self, origin: Option<&HeaderValue>, parts: &Parts) -> Option<HeaderValue> {
        let is_allowed = match &self.0 {
            Origins::Always(value) => return Some(value.clone()),
            Origins::List(known) => known.contains(origin?),
            Origins::Predicate(is_allowed) => (**is_allowed)(origin?, parts),
        };
        if is_allowed { origin.cloned() } else { None }
    }
}

impl From<Any> for AllowOrigin {
    fn from(_: Any) -> AllowOrigin {
        AllowOrigin::any()
    }
}

impl From<HeaderValue> for AllowOrigin {
    fn from(origin: HeaderValue) -> AllowOrigin {
        AllowOrigin::exact(origin)
    }
}

impl From<Vec<HeaderValue>> for AllowOrigin {
    fn from(origins: Vec<HeaderValue>) -> AllowOrigin {
        AllowOrigin::list(origins)
    }
}

impl<const N: usize> From<[HeaderValue; N]> for AllowOrigin {
    fn from(origins: [HeaderValue; N]) -> AllowOrigin {
        AllowOrigin::list(origins)
    }
}

/// Whether a client may send cookies.
#[derive(Clone, Copy, Debug, Default)]
#[must_use]
pub struct AllowCredentials(bool);

impl AllowCredentials {
    pub fn yes() -> AllowCredentials {
        AllowCredentials(true)
    }
}

impl From<bool> for AllowCredentials {
    fn from(is_allowed: bool) -> AllowCredentials {
        AllowCredentials(is_allowed)
    }
}

/// How long a client may remember the answer to a preflight request.
#[derive(Clone, Copy, Debug, Default)]
#[must_use]
pub struct MaxAge(Option<Duration>);

impl MaxAge {
    pub fn exact(age: Duration) -> MaxAge {
        MaxAge(Some(age))
    }
}

impl From<Duration> for MaxAge {
    fn from(age: Duration) -> MaxAge {
        MaxAge::exact(age)
    }
}

/// Adds the headers of CORS, and answers all `OPTIONS` requests.
#[derive(Clone, Debug, Default)]
#[must_use]
pub struct CorsLayer {
    credentials: AllowCredentials,
    headers: AllowHeaders,
    methods: AllowMethods,
    origin: AllowOrigin,
    expose: ExposeHeaders,
    max_age: MaxAge,
}

impl CorsLayer {
    /// Allows nothing.
    pub fn new() -> CorsLayer {
        CorsLayer::default()
    }

    pub fn permissive() -> CorsLayer {
        CorsLayer::new()
            .allow_headers(Any)
            .allow_methods(Any)
            .allow_origin(Any)
            .expose_headers(Any)
    }

    pub fn allow_credentials<T: Into<AllowCredentials>>(mut self, credentials: T) -> CorsLayer {
        self.credentials = credentials.into();
        self
    }

    pub fn allow_headers<T: Into<AllowHeaders>>(mut self, headers: T) -> CorsLayer {
        self.headers = headers.into();
        self
    }

    pub fn allow_methods<T: Into<AllowMethods>>(mut self, methods: T) -> CorsLayer {
        self.methods = methods.into();
        self
    }

    pub fn allow_origin<T: Into<AllowOrigin>>(mut self, origin: T) -> CorsLayer {
        self.origin = origin.into();
        self
    }

    pub fn expose_headers<T: Into<ExposeHeaders>>(mut self, headers: T) -> CorsLayer {
        self.expose = headers.into();
        self
    }

    pub fn max_age<T: Into<MaxAge>>(mut self, age: T) -> CorsLayer {
        self.max_age = age.into();
        self
    }

    fn check(&self) {
        if !self.credentials.0 {
            return;
        }
        let is_any_origin = matches!(&self.origin.0, Origins::Always(v) if *v == WILDCARD);
        for (is_wildcard, name) in [
            (self.headers.0.is_wildcard(), "Access-Control-Allow-Headers"),
            (self.methods.0.is_wildcard(), "Access-Control-Allow-Methods"),
            (is_any_origin, "Access-Control-Allow-Origin"),
            (self.expose.0.is_wildcard(), "Access-Control-Expose-Headers"),
        ] {
            assert!(
                !is_wildcard,
                "Invalid CORS configuration: Cannot combine `Access-Control-Allow-Credentials: \
                 true` with `{}: *`",
                name
            );
        }
    }

    /// The request's headers that change the response.
    fn vary(&self) -> Option<HeaderValue> {
        let mut names: Vec<&str> = Vec::new();
        if !matches!(self.origin.0, Origins::Always(_)) {
            names.push("origin");
        }
        if matches!(self.methods.0, Allowed::AsRequested) {
            names.push("access-control-request-method");
        }
        if matches!(self.headers.0, Allowed::AsRequested) {
            names.push("access-control-request-headers");
        }
        if names.is_empty() {
            return None;
        }
        Some(HeaderValue::try_from(names.join(", ")).expect("names are valid"))
    }

    fn answer(&self, parts: &Parts) -> HeaderMap {
        let mut headers = HeaderMap::new();
        let origin = parts.headers.get(header::ORIGIN);
        if self.credentials.0 {
            let yes = HeaderValue::from_static("true");
            headers.insert(header::ACCESS_CONTROL_ALLOW_CREDENTIALS, yes);
        }
        if let Some(vary) = self.vary() {
            headers.insert(header::VARY, vary);
        }
        const METHOD: HeaderName = header::ACCESS_CONTROL_REQUEST_METHOD;
        const HEADERS: HeaderName = header::ACCESS_CONTROL_REQUEST_HEADERS;
        if parts.method == Method::OPTIONS {
            let name = header::ACCESS_CONTROL_ALLOW_METHODS;
            self.methods.0.add(name, METHOD, parts, &mut headers);
            let name = header::ACCESS_CONTROL_ALLOW_HEADERS;
            self.headers.0.add(name, HEADERS, parts, &mut headers);
            if let Some(age) = self.max_age.0 {
                let age = HeaderValue::from(age.as_secs());
                headers.insert(header::ACCESS_CONTROL_MAX_AGE, age);
            }
        } else {
            let name = header::ACCESS_CONTROL_EXPOSE_HEADERS;
            self.expose.0.add(name, HEADERS, parts, &mut headers);
        }
        if let Some(origin) = self.origin.answer(origin, parts) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        }
        headers
    }
}

impl<S> Layer<S> for CorsLayer {
    type Service = Cors<S>;

    fn layer(&self, inner: S) -> Cors<S> {
        self.check();
        Cors {
            inner,
            layer: self.clone(),
        }
    }
}

/// See `CorsLayer`.
#[derive(Clone, Debug)]
#[must_use]
pub struct Cors<S> {
    inner: S,
    layer: CorsLayer,
}

impl<S, B, ResBody> Service<Request<B>> for Cors<S>
where
    S: Service<Request<B>, Response = Response<ResBody>>,
    ResBody: Default,
{
    type Response = Response<ResBody>;
    type Error = S::Error;
    type Future = ResponseFuture<S::Future>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<B>) -> ResponseFuture<S::Future> {
        let (parts, body) = request.into_parts();
        let headers = self.layer.answer(&parts);
        let inner = if parts.method == Method::OPTIONS {
            None
        } else {
            Some(Box::pin(self.inner.call(Request::from_parts(parts, body))))
        };
        ResponseFuture { inner, headers }
    }
}

pub struct ResponseFuture<F> {
    /// None for a preflight request.
    inner: Option<Pin<Box<F>>>,
    headers: HeaderMap,
}

impl<F, B, E> Future for ResponseFuture<F>
where
    F: Future<Output = Result<Response<B>, E>>,
    B: Default,
{
    type Output = Result<Response<B>, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let Some(inner) = &mut this.inner else {
            let mut response = Response::new(B::default());
            *response.headers_mut() = std::mem::take(&mut this.headers);
            return Poll::Ready(Ok(response));
        };
        let mut response = match inner.as_mut().poll(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
            Poll::Ready(Ok(response)) => response,
        };
        let mut headers = std::mem::take(&mut this.headers);
        if let Some(vary) = headers.remove(header::VARY) {
            response.headers_mut().append(header::VARY, vary);
        }
        response.headers_mut().extend(headers);
        Poll::Ready(Ok(response))
    }
}
