//! Parts of `tower-http`: CORS, timeouts and files.

mod cors_layer;
mod files;
mod mime_types;
mod range;
mod timeout_layer;

pub mod cors {
    pub use super::cors_layer::{
        AllowCredentials, AllowHeaders, AllowMethods, AllowOrigin, Any, Cors, CorsLayer,
        ExposeHeaders, MaxAge,
    };
}

pub mod services {
    pub use super::files::{ServeDir, ServeFile};
}

pub mod timeout {
    pub use super::timeout_layer::{Timeout, TimeoutLayer};
}
