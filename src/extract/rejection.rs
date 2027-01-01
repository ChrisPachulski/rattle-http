//! Why an extractor refused a request, and the response to it.

use std::fmt;

use rattle_httpcore::{BoxError, StatusCode, body};

pub use super::path::{ErrorKind, FailedToDeserializePathParams};
use crate::Error;
use crate::response::{IntoResponse, Response};

/// An error of rattle_json, printed as `serde_path_to_error` does.
#[derive(Debug)]
pub(crate) struct WithPath(pub(crate) rattle_json::Error);

impl fmt::Display for WithPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A path without a single known name is not printed either.
        let path = self.0.path();
        if path != "." && !path.split('.').all(|name| name == "?") {
            write!(f, "{}: ", path)?;
        }
        fmt::Display::fmt(&self.0, f)
    }
}

impl std::error::Error for WithPath {}

macro_rules! rejections {
    ($($name:ident $status:ident $body:literal;)*) => {
        $(
            #[derive(Debug)]
            pub struct $name(Error);

            impl $name {
                pub(crate) fn from_err<E: Into<BoxError>>(error: E) -> $name {
                    $name(Error::new(error))
                }

                pub fn body_text(&self) -> String {
                    self.to_string()
                }

                pub fn status(&self) -> StatusCode {
                    StatusCode::$status
                }
            }

            impl IntoResponse for $name {
                fn into_response(self) -> Response {
                    (self.status(), self.body_text()).into_response()
                }
            }

            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str($body)?;
                    f.write_str(": ")?;
                    fmt::Display::fmt(&self.0, f)
                }
            }

            impl std::error::Error for $name {
                fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                    Some(&self.0)
                }
            }
        )*
    };
}

rejections! {
    JsonDataError UNPROCESSABLE_ENTITY
        "Failed to deserialize the JSON body into the target type";
    JsonSyntaxError BAD_REQUEST "Failed to parse the request body as JSON";
    MissingExtension INTERNAL_SERVER_ERROR "Missing request extension";
    FailedToDeserializeForm BAD_REQUEST "Failed to deserialize form";
    FailedToDeserializeFormBody UNPROCESSABLE_ENTITY "Failed to deserialize form body";
    FailedToDeserializeQueryString BAD_REQUEST "Failed to deserialize query string";
    LengthLimitError PAYLOAD_TOO_LARGE "Failed to buffer the request body";
    UnknownBodyError BAD_REQUEST "Failed to buffer the request body";
    InvalidUtf8 BAD_REQUEST "Request body didn't contain valid UTF-8";
}

macro_rules! plain_rejections {
    ($($name:ident $status:ident $body:literal;)*) => {
        $(
            #[derive(Debug, Default)]
            pub struct $name;

            impl $name {
                pub fn body_text(&self) -> String {
                    String::from($body)
                }

                pub fn status(&self) -> StatusCode {
                    StatusCode::$status
                }
            }

            impl IntoResponse for $name {
                fn into_response(self) -> Response {
                    (self.status(), $body).into_response()
                }
            }

            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str($body)
                }
            }

            impl std::error::Error for $name {}
        )*
    };
}

plain_rejections! {
    MissingJsonContentType UNSUPPORTED_MEDIA_TYPE
        "Expected request with `Content-Type: application/json`";
    MissingPathParams INTERNAL_SERVER_ERROR "No paths parameters found for matched route";
    InvalidFormContentType UNSUPPORTED_MEDIA_TYPE
        "Form requests must have `Content-Type: application/x-www-form-urlencoded`";
}

macro_rules! composite_rejections {
    ($($name:ident { $($variant:ident)* })*) => {
        $(
            #[derive(Debug)]
            pub enum $name {
                $($variant($variant),)*
            }

            impl $name {
                pub fn body_text(&self) -> String {
                    match self {
                        $($name::$variant(inner) => inner.body_text(),)*
                    }
                }

                pub fn status(&self) -> StatusCode {
                    match self {
                        $($name::$variant(inner) => inner.status(),)*
                    }
                }
            }

            impl IntoResponse for $name {
                fn into_response(self) -> Response {
                    match self {
                        $($name::$variant(inner) => inner.into_response(),)*
                    }
                }
            }

            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    match self {
                        $($name::$variant(inner) => fmt::Display::fmt(inner, f),)*
                    }
                }
            }

            impl std::error::Error for $name {
                fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                    match self {
                        $($name::$variant(inner) => std::error::Error::source(inner),)*
                    }
                }
            }
        )*
    };
}

composite_rejections! {
    FailedToBufferBody { LengthLimitError UnknownBodyError }
    BytesRejection { FailedToBufferBody }
    StringRejection { FailedToBufferBody InvalidUtf8 }
    JsonRejection { JsonDataError JsonSyntaxError MissingJsonContentType BytesRejection }
    QueryRejection { FailedToDeserializeQueryString }
    RawFormRejection { InvalidFormContentType BytesRejection }
    FormRejection {
        InvalidFormContentType FailedToDeserializeForm FailedToDeserializeFormBody BytesRejection
    }
    ExtensionRejection { MissingExtension }
    PathRejection { FailedToDeserializePathParams MissingPathParams }
}

/// Takes up to two wrappings off.
fn unwrapped(mut error: BoxError) -> BoxError {
    for _ in 0..2 {
        error = match error.downcast::<Error>() {
            Ok(wrapped) => wrapped.into_inner(),
            Err(other) => return other,
        };
    }
    error
}

impl FailedToBufferBody {
    pub(crate) fn from_box(error: BoxError) -> FailedToBufferBody {
        let error = unwrapped(error);
        if error.downcast_ref::<body::LengthLimitError>().is_some() {
            FailedToBufferBody::LengthLimitError(LengthLimitError::from_err(error))
        } else {
            FailedToBufferBody::UnknownBodyError(UnknownBodyError::from_err(error))
        }
    }
}
