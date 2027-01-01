use std::fmt;

use rattle_httpcore::request::Parts;
use rattle_httpcore::{Extensions, StatusCode};
use rattle_json::{De, FromJson, TextError, TextPair, Texts, Value};

use super::rejection::{MissingPathParams, PathRejection};
use super::{FromRequestParts, OptionalFromRequestParts};
use crate::response::{IntoResponse, Response};
use crate::text::percent_decode_text;

/// The parameters of a path as one value, a tuple, a struct, a map or a list of pairs.
#[derive(Debug, Clone, Copy, Default)]
pub struct Path<T>(pub T);

/// The parameters of all routers that the request passed, in the request's extensions.
#[derive(Clone)]
pub(crate) enum UrlParams {
    Params(Vec<TextPair>),
    /// This one isn't UTF-8.
    Invalid(String),
}

pub(crate) fn add_url_params(extensions: &mut Extensions, found: &[(&str, &str)]) {
    let mut all: Vec<TextPair> = match extensions.get_mut::<UrlParams>() {
        Some(UrlParams::Invalid(_)) => return,
        Some(UrlParams::Params(params)) => std::mem::take(params),
        None => Vec::new(),
    };
    for (name, value) in found {
        match percent_decode_text(value) {
            Some(value) => all.push((Value::from(*name), Value::String(value))),
            None => {
                extensions.insert(UrlParams::Invalid(String::from(*name)));
                return;
            }
        }
    }
    extensions.insert(UrlParams::Params(all));
}

impl<T: FromJson, S: Send + Sync> FromRequestParts<S> for Path<T> {
    type Rejection = PathRejection;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Path<T>, PathRejection> {
        let kind = match parts.extensions.get::<UrlParams>() {
            None => return Err(PathRejection::MissingPathParams(MissingPathParams)),
            Some(UrlParams::Invalid(key)) => ErrorKind::InvalidUtf8InPathParam { key: key.clone() },
            Some(UrlParams::Params(params)) => {
                match T::read_json(&mut De::from_texts(params.as_slice(), Texts::Path)) {
                    Ok(value) => return Ok(Path(value)),
                    Err(e) => ErrorKind::of(&e, params.as_slice()),
                }
            }
        };
        Err(PathRejection::FailedToDeserializePathParams(
            FailedToDeserializePathParams(kind),
        ))
    }
}

/// None if the route has no parameters.
impl<T: FromJson, S: Send + Sync> OptionalFromRequestParts<S> for Path<T> {
    type Rejection = PathRejection;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> Result<Option<Path<T>>, PathRejection> {
        match <Path<T> as FromRequestParts<S>>::from_request_parts(parts, state).await {
            Ok(path) => Ok(Some(path)),
            Err(PathRejection::FailedToDeserializePathParams(FailedToDeserializePathParams(
                ErrorKind::WrongNumberOfParameters { got: 0, .. },
            ))) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// Why the parameters don't fit a type.
#[derive(Debug, PartialEq, Eq)]
pub enum ErrorKind {
    WrongNumberOfParameters {
        got: usize,
        expected: usize,
    },
    ParseErrorAtKey {
        key: String,
        value: String,
        expected_type: &'static str,
    },
    ParseErrorAtIndex {
        index: usize,
        value: String,
        expected_type: &'static str,
    },
    ParseError {
        value: String,
        expected_type: &'static str,
    },
    InvalidUtf8InPathParam {
        key: String,
    },
    DeserializeError {
        key: String,
        value: String,
        message: String,
    },
    Message(String),
}

impl ErrorKind {
    fn of(e: &rattle_json::Error, params: &[TextPair]) -> ErrorKind {
        let expected_type = match e.text_error() {
            Some(TextError::Count { found, expected }) => {
                return ErrorKind::WrongNumberOfParameters {
                    got: found,
                    expected,
                };
            }
            // serde reads these as numbers of a fixed size.
            Some(TextError::Unparsed("usize")) => Some("u64"),
            Some(TextError::Unparsed("isize")) => Some("i64"),
            Some(TextError::Unparsed(name)) => Some(name),
            None => None,
        };
        // The error's path is that of one parameter: its key, its index, or nothing.
        let path = e.path();
        let index = path
            .strip_prefix('[')
            .and_then(|rest| rest.split(']').next());
        let index: Option<usize> = index.and_then(|digits| digits.parse::<usize>().ok());
        let at = match index {
            Some(index) => Some(index),
            None if path == "." && params.len() == 1 => Some(0),
            None => params
                .iter()
                .rposition(|(key, _)| key.as_str() == Some(path)),
        };
        let Some(at) = at.filter(|at| *at < params.len()) else {
            return ErrorKind::Message(e.to_string());
        };
        let key = String::from(params[at].0.as_str().unwrap_or(""));
        let value = String::from(params[at].1.as_str().unwrap_or(""));
        match expected_type {
            Some(expected_type) if path == "." => ErrorKind::ParseError {
                value,
                expected_type,
            },
            Some(expected_type) => match index {
                Some(index) => ErrorKind::ParseErrorAtIndex {
                    index,
                    value,
                    expected_type,
                },
                None => ErrorKind::ParseErrorAtKey {
                    key,
                    value,
                    expected_type,
                },
            },
            None => {
                let message = e.to_string();
                // Those about the names of fields and variants are not about a value.
                let is_about_name = message.starts_with("unknown variant `")
                    || message.starts_with("missing field `")
                    || message.starts_with("duplicate field `");
                if is_about_name {
                    ErrorKind::Message(message)
                } else {
                    ErrorKind::DeserializeError {
                        key,
                        value,
                        message,
                    }
                }
            }
        }
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorKind::Message(message) => f.write_str(message.as_str()),
            ErrorKind::InvalidUtf8InPathParam { key } => write!(f, "Invalid UTF-8 in `{}`", key),
            ErrorKind::WrongNumberOfParameters { got, expected } => {
                write!(
                    f,
                    "Wrong number of path arguments for `Path`. Expected {} but got {}",
                    expected, got
                )?;
                if *expected == 1 {
                    f.write_str(
                        ". Note that multiple parameters must be extracted with a tuple \
                         `Path<(_, _)>` or a struct `Path<YourParams>`",
                    )?;
                }
                Ok(())
            }
            ErrorKind::ParseErrorAtKey {
                key,
                value,
                expected_type,
            } => {
                write!(
                    f,
                    "Cannot parse `{}` with value `{}` to a `{}`",
                    key, value, expected_type
                )
            }
            ErrorKind::ParseErrorAtIndex {
                index,
                value,
                expected_type,
            } => write!(
                f,
                "Cannot parse value at index {} with value `{}` to a `{}`",
                index, value, expected_type
            ),
            ErrorKind::ParseError {
                value,
                expected_type,
            } => {
                write!(f, "Cannot parse `{}` to a `{}`", value, expected_type)
            }
            ErrorKind::DeserializeError {
                key,
                value,
                message,
            } => {
                write!(
                    f,
                    "Cannot parse `{}` with value `{}`: {}",
                    key, value, message
                )
            }
        }
    }
}

/// The parameters don't fit the type.
#[derive(Debug)]
pub struct FailedToDeserializePathParams(ErrorKind);

impl FailedToDeserializePathParams {
    pub fn kind(&self) -> &ErrorKind {
        &self.0
    }

    pub fn into_kind(self) -> ErrorKind {
        self.0
    }

    pub fn body_text(&self) -> String {
        match &self.0 {
            ErrorKind::WrongNumberOfParameters { .. } => self.0.to_string(),
            kind => format!("Invalid URL: {}", kind),
        }
    }

    /// A wrong number is the server's fault.
    pub fn status(&self) -> StatusCode {
        match &self.0 {
            ErrorKind::WrongNumberOfParameters { .. } => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_REQUEST,
        }
    }
}

impl IntoResponse for FailedToDeserializePathParams {
    fn into_response(self) -> Response {
        (self.status(), self.body_text()).into_response()
    }
}

impl fmt::Display for FailedToDeserializePathParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl std::error::Error for FailedToDeserializePathParams {}
