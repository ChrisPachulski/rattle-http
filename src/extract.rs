//! Extractors: what a handler can take from a request.

use std::any::Any;
use std::convert::Infallible;
use std::future::Future;
use std::ops::{Deref, DerefMut};

use rattle_httpcore::body::{BodyExt, Limited};
use rattle_httpcore::header::{self, HeaderMap, HeaderValue};
pub use rattle_httpcore::request::Parts;
use rattle_httpcore::{Bytes, Extensions, Method, StatusCode, Uri, Version};
use rattle_json::{De, FromJson, Texts, ToJson};

use crate::body::Body;
use crate::response::{IntoResponse, Response};
use crate::text::{parse_form, write_form};
use crate::tower::Layer;

mod path;
pub mod rejection;

pub use path::Path;
pub(crate) use path::add_url_params;
use rejection::*;

pub type Request<T = Body> = rattle_httpcore::Request<T>;

/// Marks the two ways to extract, so that a type can have both.
mod via {
    pub enum ViaParts {}
    pub enum ViaRequest {}
}

/// An extractor that needs no body, so that any number of them can be used.
pub trait FromRequestParts<S>: Sized {
    type Rejection: IntoResponse;

    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send;
}

/// An extractor that takes the whole request, and so must be the last one.
pub trait FromRequest<S, M = via::ViaRequest>: Sized {
    type Rejection: IntoResponse;

    fn from_request(
        request: Request,
        state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send;
}

impl<S: Send + Sync, T: FromRequestParts<S>> FromRequest<S, via::ViaParts> for T {
    type Rejection = T::Rejection;

    async fn from_request(request: Request, state: &S) -> Result<T, T::Rejection> {
        let (mut parts, _) = request.into_parts();
        T::from_request_parts(&mut parts, state).await
    }
}

/// How `Option<Self>` is extracted.
pub trait OptionalFromRequestParts<S>: Sized {
    type Rejection: IntoResponse;

    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Option<Self>, Self::Rejection>> + Send;
}

/// How `Option<Self>` is extracted if `Self` needs the body.
pub trait OptionalFromRequest<S, M = via::ViaRequest>: Sized {
    type Rejection: IntoResponse;

    fn from_request(
        request: Request,
        state: &S,
    ) -> impl Future<Output = Result<Option<Self>, Self::Rejection>> + Send;
}

impl<S: Send + Sync, T: OptionalFromRequestParts<S>> FromRequestParts<S> for Option<T> {
    type Rejection = T::Rejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Option<T>, T::Rejection> {
        T::from_request_parts(parts, state).await
    }
}

impl<S: Send + Sync, T: OptionalFromRequest<S>> FromRequest<S> for Option<T> {
    type Rejection = T::Rejection;

    async fn from_request(request: Request, state: &S) -> Result<Option<T>, T::Rejection> {
        T::from_request(request, state).await
    }
}

impl<S: Send + Sync, T: FromRequestParts<S>> FromRequestParts<S> for Result<T, T::Rejection> {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> Result<Result<T, T::Rejection>, Infallible> {
        Ok(T::from_request_parts(parts, state).await)
    }
}

impl<S: Send + Sync, T: FromRequest<S>> FromRequest<S> for Result<T, T::Rejection> {
    type Rejection = Infallible;

    async fn from_request(
        request: Request,
        state: &S,
    ) -> Result<Result<T, T::Rejection>, Infallible> {
        Ok(T::from_request(request, state).await)
    }
}

/// Gets a part of the router's state.
pub trait FromRef<T> {
    fn from_ref(input: &T) -> Self;
}

impl<T: Clone> FromRef<T> for T {
    fn from_ref(input: &T) -> T {
        input.clone()
    }
}

macro_rules! wrappers {
    ($($name:ident)*) => {
        $(
            impl<T> Deref for $name<T> {
                type Target = T;

                fn deref(&self) -> &T {
                    &self.0
                }
            }

            impl<T> DerefMut for $name<T> {
                fn deref_mut(&mut self) -> &mut T {
                    &mut self.0
                }
            }
        )*
    };
}

wrappers!(State Extension Path Query Form Json);

// --- parts of the request --------------------------------------------------------------------

macro_rules! copied_parts {
    ($($type:ty: $parts:ident => $value:expr;)*) => {
        $(
            impl<S: Send + Sync> FromRequestParts<S> for $type {
                type Rejection = Infallible;

                async fn from_request_parts(
                    $parts: &mut Parts,
                    _state: &S,
                ) -> Result<$type, Infallible> {
                    Ok($value)
                }
            }
        )*
    };
}

copied_parts! {
    Method: parts => parts.method.clone();
    Uri: parts => parts.uri.clone();
    Version: parts => parts.version;
    HeaderMap: parts => parts.headers.clone();
    Extensions: parts => parts.extensions.clone();
    Parts: parts => parts.clone();
    RawQuery: parts => RawQuery(parts.uri.query().map(String::from));
    (): parts => { let _ = parts; };
}

/// The query as it is.
#[derive(Debug)]
pub struct RawQuery(pub Option<String>);

/// The router's state, or a part of it.
#[derive(Debug, Default, Clone, Copy)]
pub struct State<T>(pub T);

impl<Outer: Send + Sync, T: FromRef<Outer>> FromRequestParts<Outer> for State<T> {
    type Rejection = Infallible;

    async fn from_request_parts(_: &mut Parts, state: &Outer) -> Result<State<T>, Infallible> {
        Ok(State(T::from_ref(state)))
    }
}

/// A value that a layer or a middleware added to the request. As a layer it adds one.
#[derive(Debug, Clone, Copy, Default)]
#[must_use]
pub struct Extension<T>(pub T);

impl<T, S> FromRequestParts<S> for Extension<T>
where
    T: Clone + Send + Sync + Any,
    S: Send + Sync,
{
    type Rejection = ExtensionRejection;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> Result<Extension<T>, ExtensionRejection> {
        match parts.extensions.get::<T>() {
            Some(value) => Ok(Extension(value.clone())),
            None => Err(ExtensionRejection::MissingExtension(
                MissingExtension::from_err(format!(
                    "Extension of type `{}` was not found. Perhaps you forgot to add it? See `axum::Extension`.",
                    std::any::type_name::<T>()
                )),
            )),
        }
    }
}

impl<T, S> OptionalFromRequestParts<S> for Extension<T>
where
    T: Clone + Send + Sync + Any,
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> Result<Option<Extension<T>>, Infallible> {
        Ok(parts
            .extensions
            .get::<T>()
            .map(|value| Extension(value.clone())))
    }
}

impl<T: Clone, S> Layer<S> for Extension<T> {
    type Service = crate::middleware::AddExtension<S, T>;

    fn layer(&self, inner: S) -> Self::Service {
        crate::middleware::AddExtension {
            inner,
            value: self.0.clone(),
        }
    }
}

/// The query as a struct, a map or a list of pairs.
#[derive(Debug, Clone, Copy, Default)]
pub struct Query<T>(pub T);

fn read_form<T: FromJson>(text: &[u8]) -> Result<T, WithPath> {
    let pairs = parse_form(text);
    T::read_json(&mut De::from_texts(pairs.as_slice(), Texts::Query)).map_err(WithPath)
}

impl<T: FromJson> Query<T> {
    pub fn try_from_uri(uri: &Uri) -> Result<Query<T>, QueryRejection> {
        match read_form(uri.query().unwrap_or("").as_bytes()) {
            Ok(value) => Ok(Query(value)),
            Err(e) => Err(QueryRejection::FailedToDeserializeQueryString(
                FailedToDeserializeQueryString::from_err(e),
            )),
        }
    }
}

impl<T: FromJson, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = QueryRejection;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Query<T>, QueryRejection> {
        Query::try_from_uri(&parts.uri)
    }
}

// --- the body --------------------------------------------------------------------------------

/// How long a body the extractors take. 2 MiB if no layer says otherwise.
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct DefaultBodyLimit {
    kind: BodyLimit,
}

#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum BodyLimit {
    Disabled,
    Max(usize),
}

impl DefaultBodyLimit {
    pub fn disable() -> DefaultBodyLimit {
        DefaultBodyLimit {
            kind: BodyLimit::Disabled,
        }
    }

    pub fn max(limit: usize) -> DefaultBodyLimit {
        DefaultBodyLimit {
            kind: BodyLimit::Max(limit),
        }
    }
}

impl<S> Layer<S> for DefaultBodyLimit {
    type Service = crate::middleware::AddExtension<S, BodyLimit>;

    fn layer(&self, inner: S) -> Self::Service {
        crate::middleware::AddExtension {
            inner,
            value: self.kind,
        }
    }
}

async fn read_body(request: Request) -> Result<Bytes, FailedToBufferBody> {
    let limit = match request.extensions().get::<BodyLimit>() {
        Some(BodyLimit::Disabled) => usize::MAX,
        Some(BodyLimit::Max(limit)) => *limit,
        None => 2 * 1024 * 1024,
    };
    match Limited::new(request.into_body(), limit).collect().await {
        Ok(all) => Ok(all.to_bytes()),
        Err(e) => Err(FailedToBufferBody::from_box(e)),
    }
}

impl<S: Send + Sync> FromRequest<S> for Request {
    type Rejection = Infallible;

    async fn from_request(request: Request, _state: &S) -> Result<Request, Infallible> {
        Ok(request)
    }
}

impl<S: Send + Sync> FromRequest<S> for Body {
    type Rejection = Infallible;

    async fn from_request(request: Request, _state: &S) -> Result<Body, Infallible> {
        Ok(request.into_body())
    }
}

impl<S: Send + Sync> FromRequest<S> for Bytes {
    type Rejection = BytesRejection;

    async fn from_request(request: Request, _state: &S) -> Result<Bytes, BytesRejection> {
        read_body(request)
            .await
            .map_err(BytesRejection::FailedToBufferBody)
    }
}

impl<S: Send + Sync> FromRequest<S> for String {
    type Rejection = StringRejection;

    async fn from_request(request: Request, _state: &S) -> Result<String, StringRejection> {
        let bytes = read_body(request)
            .await
            .map_err(StringRejection::FailedToBufferBody)?;
        String::from_utf8(Vec::from(bytes))
            .map_err(|e| StringRejection::InvalidUtf8(InvalidUtf8::from_err(e)))
    }
}

/// A JSON body.
#[derive(Debug, Clone, Copy, Default)]
#[must_use]
pub struct Json<T>(pub T);

fn is_json(headers: &HeaderMap) -> bool {
    match headers
        .get(header::CONTENT_TYPE)
        .map(|value| value.to_str())
    {
        Some(Ok(text)) => crate::mime::is_json(text),
        _ => false,
    }
}

impl<T: FromJson> Json<T> {
    pub fn from_bytes(bytes: &[u8]) -> Result<Json<T>, JsonRejection> {
        let mut source = De::from_slice(bytes);
        let value = match T::read_json(&mut source) {
            Ok(value) => value,
            Err(e) if e.is_data() => {
                return Err(JsonRejection::JsonDataError(JsonDataError::from_err(
                    WithPath(e),
                )));
            }
            Err(e) => {
                return Err(JsonRejection::JsonSyntaxError(JsonSyntaxError::from_err(
                    WithPath(e),
                )));
            }
        };
        match source.end() {
            Ok(()) => Ok(Json(value)),
            Err(e) => Err(JsonRejection::JsonSyntaxError(JsonSyntaxError::from_err(e))),
        }
    }
}

impl<T: FromJson, S: Send + Sync> FromRequest<S> for Json<T> {
    type Rejection = JsonRejection;

    async fn from_request(request: Request, _state: &S) -> Result<Json<T>, JsonRejection> {
        if !is_json(request.headers()) {
            return Err(JsonRejection::MissingJsonContentType(
                MissingJsonContentType,
            ));
        }
        match read_body(request).await {
            Ok(bytes) => Json::from_bytes(bytes.as_slice()),
            Err(e) => Err(JsonRejection::BytesRejection(
                BytesRejection::FailedToBufferBody(e),
            )),
        }
    }
}

/// None if there is no content type.
impl<T: FromJson, S: Send + Sync> OptionalFromRequest<S> for Json<T> {
    type Rejection = JsonRejection;

    async fn from_request(request: Request, state: &S) -> Result<Option<Json<T>>, JsonRejection> {
        if !request.headers().contains_key(header::CONTENT_TYPE) {
            return Ok(None);
        }
        let json = <Json<T> as FromRequest<S>>::from_request(request, state).await?;
        Ok(Some(json))
    }
}

impl<T> From<T> for Json<T> {
    fn from(value: T) -> Json<T> {
        Json(value)
    }
}

impl<T: ToJson> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        match rattle_json::to_vec(&self.0) {
            Ok(text) => {
                let json = HeaderValue::from_static("application/json");
                ([(header::CONTENT_TYPE, json)], text).into_response()
            }
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
        }
    }
}

/// The bytes of a form: the query of a `GET`, or else the body.
#[derive(Debug)]
pub struct RawForm(pub Bytes);

impl<S: Send + Sync> FromRequest<S> for RawForm {
    type Rejection = RawFormRejection;

    async fn from_request(request: Request, _state: &S) -> Result<RawForm, RawFormRejection> {
        if *request.method() == Method::GET {
            let query = request.uri().query().unwrap_or("");
            return Ok(RawForm(Bytes::copy_from_slice(query.as_bytes())));
        }
        let is_form = match request
            .headers()
            .get(header::CONTENT_TYPE)
            .map(|v| v.to_str())
        {
            Some(Ok(text)) => text.starts_with("application/x-www-form-urlencoded"),
            _ => false,
        };
        if !is_form {
            return Err(RawFormRejection::InvalidFormContentType(
                InvalidFormContentType,
            ));
        }
        match read_body(request).await {
            Ok(bytes) => Ok(RawForm(bytes)),
            Err(e) => Err(RawFormRejection::BytesRejection(
                BytesRejection::FailedToBufferBody(e),
            )),
        }
    }
}

/// A form as a struct, a map or a list of pairs.
#[derive(Debug, Clone, Copy, Default)]
#[must_use]
pub struct Form<T>(pub T);

impl<T: FromJson, S: Send + Sync> FromRequest<S> for Form<T> {
    type Rejection = FormRejection;

    async fn from_request(request: Request, state: &S) -> Result<Form<T>, FormRejection> {
        let is_read = matches!(*request.method(), Method::GET | Method::HEAD);
        let RawForm(bytes) = match <RawForm as FromRequest<S>>::from_request(request, state).await {
            Ok(form) => form,
            Err(RawFormRejection::InvalidFormContentType(e)) => {
                return Err(FormRejection::InvalidFormContentType(e));
            }
            Err(RawFormRejection::BytesRejection(e)) => {
                return Err(FormRejection::BytesRejection(e));
            }
        };
        match read_form(bytes.as_slice()) {
            Ok(value) => Ok(Form(value)),
            Err(e) if is_read => Err(FormRejection::FailedToDeserializeForm(
                FailedToDeserializeForm::from_err(e),
            )),
            Err(e) => Err(FormRejection::FailedToDeserializeFormBody(
                FailedToDeserializeFormBody::from_err(e),
            )),
        }
    }
}

impl<T: ToJson> IntoResponse for Form<T> {
    fn into_response(self) -> Response {
        let text = match self.0.to_json() {
            Ok(value) => write_form(&value).map_err(String::from),
            Err(e) => Err(e.to_string()),
        };
        match text {
            Ok(text) => {
                let form = HeaderValue::from_static("application/x-www-form-urlencoded");
                ([(header::CONTENT_TYPE, form)], text).into_response()
            }
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        }
    }
}

// --- tuples ----------------------------------------------------------------------------------

macro_rules! tuples {
    ($([$($part:ident)*] $last:ident;)*) => {
        $(
            #[allow(non_snake_case)]
            impl<S, $($part,)* $last> FromRequestParts<S> for ($($part,)* $last,)
            where
                S: Send + Sync,
                $($part: FromRequestParts<S> + Send,)*
                $last: FromRequestParts<S> + Send,
            {
                type Rejection = Response;

                async fn from_request_parts(
                    parts: &mut Parts,
                    state: &S,
                ) -> Result<($($part,)* $last,), Response> {
                    $(
                        let $part = match $part::from_request_parts(parts, state).await {
                            Ok(value) => value,
                            Err(e) => return Err(e.into_response()),
                        };
                    )*
                    let $last = match $last::from_request_parts(parts, state).await {
                        Ok(value) => value,
                        Err(e) => return Err(e.into_response()),
                    };
                    Ok(($($part,)* $last,))
                }
            }
        )*
    };
}

tuples! {
    [] T1;
    [T1] T2;
    [T1 T2] T3;
    [T1 T2 T3] T4;
    [T1 T2 T3 T4] T5;
    [T1 T2 T3 T4 T5] T6;
}
