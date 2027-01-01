//! Responses, and everything that a handler can return.

use std::any::Any;
use std::borrow::Cow;
use std::convert::Infallible;

use rattle_httpcore::header::{self, HeaderMap, HeaderName, HeaderValue};
use rattle_httpcore::{Bytes, Extensions, IntoPart, StatusCode, response};

use crate::BoxError;
use crate::body::{Body, HttpBody};
use crate::extract::Extension;
pub use crate::extract::{Form, Json};

pub type Response<T = Body> = rattle_httpcore::Response<T>;

/// For handlers with several types of error: `?` makes a response of any of them.
pub type Result<T, E = ErrorResponse> = std::result::Result<T, E>;

/// The response that an error became.
#[derive(Debug)]
#[must_use]
pub struct ErrorResponse(Response);

impl<T: IntoResponse> From<T> for ErrorResponse {
    fn from(value: T) -> ErrorResponse {
        ErrorResponse(value.into_response())
    }
}

/// What a handler can return.
pub trait IntoResponse {
    #[must_use]
    fn into_response(self) -> Response;
}

/// What can stand before the body in a tuple that a handler returns: it changes the response.
pub trait IntoResponseParts {
    type Error: IntoResponse;

    fn into_response_parts(
        self,
        parts: ResponseParts,
    ) -> std::result::Result<ResponseParts, Self::Error>;
}

/// The response that `IntoResponseParts` changes.
#[derive(Debug)]
pub struct ResponseParts {
    response: Response,
}

impl ResponseParts {
    pub fn headers(&self) -> &HeaderMap {
        self.response.headers()
    }

    pub fn headers_mut(&mut self) -> &mut HeaderMap {
        self.response.headers_mut()
    }

    pub fn extensions(&self) -> &Extensions {
        self.response.extensions()
    }

    pub fn extensions_mut(&mut self) -> &mut Extensions {
        self.response.extensions_mut()
    }
}

// --- single values ---------------------------------------------------------------------------

fn with_type(body: Body, content_type: &'static str) -> Response {
    let mut response = Response::new(body);
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
}

const TEXT: &str = "text/plain; charset=utf-8";
const BYTES: &str = "application/octet-stream";

macro_rules! with_content_type {
    ($($type:ty: $content_type:ident;)*) => {
        $(
            impl IntoResponse for $type {
                fn into_response(self) -> Response {
                    with_type(Body::from(self), $content_type)
                }
            }
        )*
    };
}

with_content_type! {
    &'static str: TEXT;
    String: TEXT;
    Cow<'static, str>: TEXT;
    &'static [u8]: BYTES;
    Vec<u8>: BYTES;
    Cow<'static, [u8]>: BYTES;
    Bytes: BYTES;
}

impl<const N: usize> IntoResponse for &'static [u8; N] {
    fn into_response(self) -> Response {
        self.as_slice().into_response()
    }
}

impl<const N: usize> IntoResponse for [u8; N] {
    fn into_response(self) -> Response {
        self.to_vec().into_response()
    }
}

impl IntoResponse for () {
    fn into_response(self) -> Response {
        Response::new(Body::empty())
    }
}

impl IntoResponse for Infallible {
    fn into_response(self) -> Response {
        match self {}
    }
}

impl IntoResponse for Body {
    fn into_response(self) -> Response {
        Response::new(self)
    }
}

impl IntoResponse for StatusCode {
    fn into_response(self) -> Response {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = self;
        response
    }
}

impl IntoResponse for HeaderMap {
    fn into_response(self) -> Response {
        let mut response = Response::new(Body::empty());
        *response.headers_mut() = self;
        response
    }
}

impl IntoResponse for Extensions {
    fn into_response(self) -> Response {
        let mut response = Response::new(Body::empty());
        *response.extensions_mut() = self;
        response
    }
}

impl IntoResponse for response::Parts {
    fn into_response(self) -> Response {
        Response::from_parts(self, Body::empty())
    }
}

impl<B> IntoResponse for Response<B>
where
    B: HttpBody<Data = Bytes> + Send + Any,
    B::Error: Into<BoxError>,
{
    fn into_response(self) -> Response {
        self.map(Body::new)
    }
}

impl<T: IntoResponse, E: IntoResponse> IntoResponse for std::result::Result<T, E> {
    fn into_response(self) -> Response {
        match self {
            Ok(value) => value.into_response(),
            Err(e) => e.into_response(),
        }
    }
}

impl<T: IntoResponse> IntoResponse for std::result::Result<T, ErrorResponse> {
    fn into_response(self) -> Response {
        match self {
            Ok(value) => value.into_response(),
            Err(e) => e.0,
        }
    }
}

impl<K: IntoPart<HeaderName>, V: IntoPart<HeaderValue>, const N: usize> IntoResponse
    for [(K, V); N]
{
    fn into_response(self) -> Response {
        (self, ()).into_response()
    }
}

/// HTML text.
#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct Html<T>(pub T);

impl<T: Into<Body>> IntoResponse for Html<T> {
    fn into_response(self) -> Response {
        with_type(self.0.into(), "text/html; charset=utf-8")
    }
}

/// Sends the client to another URI.
#[derive(Debug, Clone)]
#[must_use = "needs to be returned from a handler or otherwise turned into a Response to be useful"]
pub struct Redirect {
    status: StatusCode,
    location: String,
}

impl Redirect {
    fn new(status: StatusCode, uri: &str) -> Redirect {
        Redirect {
            status,
            location: String::from(uri),
        }
    }

    /// `303`: the client gets the URI whatever it had sent.
    pub fn to(uri: &str) -> Redirect {
        Redirect::new(StatusCode::SEE_OTHER, uri)
    }

    /// `307`: the client sends the same request again.
    pub fn temporary(uri: &str) -> Redirect {
        Redirect::new(StatusCode::TEMPORARY_REDIRECT, uri)
    }

    /// `308`: the same from now on.
    pub fn permanent(uri: &str) -> Redirect {
        Redirect::new(StatusCode::PERMANENT_REDIRECT, uri)
    }

    pub fn status_code(&self) -> StatusCode {
        self.status
    }

    pub fn location(&self) -> &str {
        self.location.as_str()
    }
}

impl IntoResponse for Redirect {
    fn into_response(self) -> Response {
        match HeaderValue::from_bytes(self.location.as_bytes()) {
            Ok(location) => (self.status, [(header::LOCATION, location)]).into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
        }
    }
}

// --- parts -----------------------------------------------------------------------------------

type Changed<E> = std::result::Result<ResponseParts, E>;

impl IntoResponseParts for () {
    type Error = Infallible;

    fn into_response_parts(self, parts: ResponseParts) -> Changed<Infallible> {
        Ok(parts)
    }
}

impl<T: IntoResponseParts> IntoResponseParts for Option<T> {
    type Error = T::Error;

    fn into_response_parts(self, parts: ResponseParts) -> Changed<T::Error> {
        match self {
            Some(change) => change.into_response_parts(parts),
            None => Ok(parts),
        }
    }
}

/// Replaces the headers of the same names.
impl IntoResponseParts for HeaderMap {
    type Error = Infallible;

    fn into_response_parts(self, mut parts: ResponseParts) -> Changed<Infallible> {
        parts.headers_mut().extend(self);
        Ok(parts)
    }
}

impl IntoResponseParts for Extensions {
    type Error = Infallible;

    fn into_response_parts(self, mut parts: ResponseParts) -> Changed<Infallible> {
        parts.extensions_mut().extend(self);
        Ok(parts)
    }
}

impl<T: Clone + Send + Sync + Any> IntoResponseParts for Extension<T> {
    type Error = Infallible;

    fn into_response_parts(self, mut parts: ResponseParts) -> Changed<Infallible> {
        parts.extensions_mut().insert(self.0);
        Ok(parts)
    }
}

impl<T: Clone + Send + Sync + Any> IntoResponse for Extension<T> {
    fn into_response(self) -> Response {
        (self, ()).into_response()
    }
}

/// A name or a value that can't stand in a header.
#[derive(Debug)]
pub struct TryIntoHeaderError(rattle_httpcore::Error);

impl IntoResponse for TryIntoHeaderError {
    fn into_response(self) -> Response {
        (StatusCode::INTERNAL_SERVER_ERROR, self.0.to_string()).into_response()
    }
}

/// Replaces the headers of the same names.
impl<K: IntoPart<HeaderName>, V: IntoPart<HeaderValue>, const N: usize> IntoResponseParts
    for [(K, V); N]
{
    type Error = TryIntoHeaderError;

    fn into_response_parts(self, mut parts: ResponseParts) -> Changed<TryIntoHeaderError> {
        for (name, value) in self {
            let name: HeaderName = name.into_part().map_err(TryIntoHeaderError)?;
            let value: HeaderValue = value.into_part().map_err(TryIntoHeaderError)?;
            parts.headers_mut().insert(name, value);
        }
        Ok(parts)
    }
}

/// Adds headers beside those of the same names.
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct AppendHeaders<I>(pub I);

impl<I, K, V> IntoResponseParts for AppendHeaders<I>
where
    I: IntoIterator<Item = (K, V)>,
    K: IntoPart<HeaderName>,
    V: IntoPart<HeaderValue>,
{
    type Error = TryIntoHeaderError;

    fn into_response_parts(self, mut parts: ResponseParts) -> Changed<TryIntoHeaderError> {
        for (name, value) in self.0 {
            let name: HeaderName = name.into_part().map_err(TryIntoHeaderError)?;
            let value: HeaderValue = value.into_part().map_err(TryIntoHeaderError)?;
            parts.headers_mut().append(name, value);
        }
        Ok(parts)
    }
}

impl<I, K, V> IntoResponse for AppendHeaders<I>
where
    I: IntoIterator<Item = (K, V)>,
    K: IntoPart<HeaderName>,
    V: IntoPart<HeaderValue>,
{
    fn into_response(self) -> Response {
        (self, ()).into_response()
    }
}

// --- tuples ----------------------------------------------------------------------------------

impl<R: IntoResponse> IntoResponse for (R,) {
    fn into_response(self) -> Response {
        self.0.into_response()
    }
}

impl<R: IntoResponse> IntoResponse for (StatusCode, R) {
    fn into_response(self) -> Response {
        let mut response = self.1.into_response();
        *response.status_mut() = self.0;
        response
    }
}

impl<R: IntoResponse> IntoResponse for (response::Parts, R) {
    fn into_response(self) -> Response {
        let (head, response) = self;
        (head.status, head.headers, head.extensions, response).into_response()
    }
}

impl<R: IntoResponse> IntoResponse for (Response<()>, R) {
    fn into_response(self) -> Response {
        let (template, response) = self;
        (template.into_parts().0, response).into_response()
    }
}

macro_rules! tuples {
    ($(($($part:ident)+))*) => {
        $(
            #[allow(non_snake_case)]
            impl<R: IntoResponse, $($part: IntoResponseParts,)+> IntoResponse for ($($part,)+ R) {
                fn into_response(self) -> Response {
                    let ($($part,)+ response) = self;
                    let parts = ResponseParts { response: response.into_response() };
                    $(
                        let parts = match $part.into_response_parts(parts) {
                            Ok(parts) => parts,
                            Err(e) => return e.into_response(),
                        };
                    )+
                    parts.response
                }
            }

            #[allow(non_snake_case)]
            impl<R: IntoResponse, $($part: IntoResponseParts,)+> IntoResponse
                for (StatusCode, $($part,)+ R)
            {
                fn into_response(self) -> Response {
                    let (status, $($part,)+ response) = self;
                    let parts = ResponseParts { response: response.into_response() };
                    $(
                        let parts = match $part.into_response_parts(parts) {
                            Ok(parts) => parts,
                            Err(e) => return e.into_response(),
                        };
                    )+
                    (status, parts.response).into_response()
                }
            }

            #[allow(non_snake_case)]
            impl<$($part: IntoResponseParts,)+> IntoResponseParts for ($($part,)+) {
                type Error = Response;

                fn into_response_parts(self, parts: ResponseParts) -> Changed<Response> {
                    let ($($part,)+) = self;
                    $(
                        let parts = match $part.into_response_parts(parts) {
                            Ok(parts) => parts,
                            Err(e) => return Err(e.into_response()),
                        };
                    )+
                    Ok(parts)
                }
            }
        )*
    };
}

tuples! {
    (T1)
    (T1 T2)
    (T1 T2 T3)
    (T1 T2 T3 T4)
    (T1 T2 T3 T4 T5)
    (T1 T2 T3 T4 T5 T6)
}
