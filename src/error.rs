use std::fmt;

use crate::BoxError;

/// An error of a body or of an extractor.
#[derive(Debug)]
pub struct Error {
    inner: BoxError,
}

impl Error {
    pub fn new<E: Into<BoxError>>(error: E) -> Error {
        Error {
            inner: error.into(),
        }
    }

    pub fn into_inner(self) -> BoxError {
        self.inner
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.inner, f)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&*self.inner)
    }
}
