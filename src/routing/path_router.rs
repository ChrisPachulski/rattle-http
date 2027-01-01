use std::fmt;
use std::sync::Arc;

use super::matcher::Matcher;
use super::method_router::MethodRouter;
use super::strip_prefix::strip_prefix;
use super::{Route, RouteLayer, Started, Target};
use crate::extract::{Request, add_url_params};

/// What the names of the parameters begin with that handlers don't see.
const PRIVATE: &str = "__private__axum_";
const NEST_TAIL: &str = "{*__private__axum_nest_tail_param}";
const FALLBACK: &str = "/{*__private__axum_fallback}";

/// What a path leads to.
pub(super) enum Endpoint<S> {
    Methods(MethodRouter<S>),
    Route(Route),
}

impl<S> Clone for Endpoint<S> {
    fn clone(&self) -> Endpoint<S> {
        match self {
            Endpoint::Methods(methods) => Endpoint::Methods(methods.clone()),
            Endpoint::Route(route) => Endpoint::Route(route.clone()),
        }
    }
}

impl<S: Clone + Send + Sync + 'static> Endpoint<S> {
    fn wrap(&mut self, layer: &RouteLayer) {
        match self {
            Endpoint::Methods(methods) => methods.wrap(layer),
            Endpoint::Route(route) => *route = route.clone().wrap(layer),
        }
    }
}

struct Entry<S> {
    path: Arc<str>,
    endpoint: Endpoint<S>,
}

pub(super) struct PathRouter<S> {
    entries: Vec<Entry<S>>,
    /// Gives indices of `entries`.
    matcher: Arc<Matcher<usize>>,
    is_fallback: bool,
    pub(super) checks_v07: bool,
}

impl<S> Clone for PathRouter<S> {
    fn clone(&self) -> PathRouter<S> {
        let entries = self.entries.iter();
        PathRouter {
            entries: entries
                .map(|e| Entry {
                    path: Arc::clone(&e.path),
                    endpoint: e.endpoint.clone(),
                })
                .collect(),
            matcher: Arc::clone(&self.matcher),
            is_fallback: self.is_fallback,
            checks_v07: self.checks_v07,
        }
    }
}

impl<S> fmt::Debug for PathRouter<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.entries.iter().map(|entry| &entry.path))
            .finish()
    }
}

fn check_v07(path: &str) -> Result<(), String> {
    for segment in path.split('/') {
        if segment.starts_with(':') {
            return Err(String::from(
                "Path segments must not start with `:`. For capture groups, use `{capture}`. \
                 If you meant to literally match a segment starting with a colon, call \
                 `without_v07_checks` on the router.",
            ));
        }
        if segment.starts_with('*') {
            return Err(String::from(
                "Path segments must not start with `*`. For wildcard capture, use `{*wildcard}`. \
                 If you meant to literally match a segment starting with an asterisk, call \
                 `without_v07_checks` on the router.",
            ));
        }
    }
    Ok(())
}

impl<S: Clone + Send + Sync + 'static> PathRouter<S> {
    pub(super) fn new(is_fallback: bool) -> PathRouter<S> {
        PathRouter {
            entries: Vec::new(),
            matcher: Arc::new(Matcher::new()),
            is_fallback,
            checks_v07: true,
        }
    }

    pub(super) fn has_routes(&self) -> bool {
        !self.entries.is_empty()
    }

    pub(super) fn set_fallback(&mut self, endpoint: &Endpoint<S>) {
        self.replace("/", endpoint.clone());
        self.replace(FALLBACK, endpoint.clone());
    }

    fn replace(&mut self, path: &str, endpoint: Endpoint<S>) {
        let found = self.matcher.at(path).map(|(at, _)| *at);
        match found {
            Some(at) => self.entries[at].endpoint = endpoint,
            None => super::expect_route(self.route_endpoint(path, endpoint)),
        }
    }

    fn check_path(&self, path: &str) -> Result<(), String> {
        if path.is_empty() {
            return Err(String::from(
                "Paths must start with a `/`. Use \"/\" for root routes",
            ));
        }
        if !path.starts_with('/') {
            return Err(String::from("Paths must start with a `/`"));
        }
        if self.checks_v07 {
            check_v07(path)
        } else {
            Ok(())
        }
    }

    /// Adds methods to the path's others.
    pub(super) fn route(&mut self, path: &str, methods: MethodRouter<S>) -> Result<(), String> {
        self.check_path(path)?;
        for entry in &mut self.entries {
            if &*entry.path == path
                && let Endpoint::Methods(known) = &entry.endpoint
            {
                let all = known.clone().merge_for_path(Some(path), methods)?;
                entry.endpoint = Endpoint::Methods(all);
                return Ok(());
            }
        }
        self.route_endpoint(path, Endpoint::Methods(methods))
    }

    pub(super) fn route_endpoint(
        &mut self,
        path: &str,
        endpoint: Endpoint<S>,
    ) -> Result<(), String> {
        self.check_path(path)?;
        let mut matcher = (*self.matcher).clone();
        if let Err(e) = matcher.insert(path, self.entries.len()) {
            return Err(format!("Invalid route {:?}: {}", path, e));
        }
        self.matcher = Arc::new(matcher);
        self.entries.push(Entry {
            path: Arc::from(path),
            endpoint,
        });
        Ok(())
    }

    fn add(&mut self, path: &str, endpoint: Endpoint<S>) -> Result<(), String> {
        match endpoint {
            Endpoint::Methods(methods) => self.route(path, methods),
            other => self.route_endpoint(path, other),
        }
    }

    pub(super) fn merge(&mut self, other: PathRouter<S>) -> Result<(), String> {
        self.checks_v07 = self.checks_v07 || other.checks_v07;
        for entry in other.entries {
            let path: &str = &entry.path;
            if self.is_fallback && (path == "/" || path == FALLBACK) {
                self.replace(path, entry.endpoint);
            } else {
                self.add(path, entry.endpoint)?;
            }
        }
        Ok(())
    }

    fn check_nest_path(&self, path: &str) {
        assert!(path.starts_with('/'));
        assert!(path.len() > 1);
        let is_wildcard = |segment: &str| {
            segment.starts_with("{*") && segment.ends_with('}') && !segment.ends_with("}}")
        };
        if path.split('/').any(is_wildcard) {
            panic!("Invalid route: nested routes cannot contain wildcards (*)");
        }
        if self.checks_v07 {
            check_v07(path).unwrap();
        }
    }

    pub(super) fn nest(&mut self, prefix: &str, other: PathRouter<S>) -> Result<(), String> {
        self.check_nest_path(prefix);
        let strip = strip_layer(prefix);
        for entry in other.entries {
            let inner: &str = &entry.path;
            let path = if prefix.ends_with('/') {
                format!("{}{}", prefix, inner.trim_start_matches('/'))
            } else if inner == "/" {
                String::from(prefix)
            } else {
                format!("{}{}", prefix, inner)
            };
            let mut endpoint = entry.endpoint;
            endpoint.wrap(&strip);
            self.add(path.as_str(), endpoint)?;
        }
        Ok(())
    }

    pub(super) fn nest_route(&mut self, prefix: &str, route: Route) -> Result<(), String> {
        self.check_nest_path(prefix);
        let route = route.wrap(&strip_layer(prefix));
        let slash = if prefix.ends_with('/') { "" } else { "/" };
        let tail = format!("{}{}{}", prefix, slash, NEST_TAIL);
        self.route_endpoint(tail.as_str(), Endpoint::Route(route.clone()))?;
        self.route_endpoint(prefix, Endpoint::Route(route.clone()))?;
        if !slash.is_empty() {
            self.route_endpoint(format!("{}/", prefix).as_str(), Endpoint::Route(route))?;
        }
        Ok(())
    }

    pub(super) fn wrap(&mut self, layer: &RouteLayer) {
        for entry in &mut self.entries {
            entry.endpoint.wrap(layer);
        }
    }

    pub(super) fn set_method_fallback(&mut self, target: &Target<S>) {
        for entry in &mut self.entries {
            if let Endpoint::Methods(methods) = &mut entry.endpoint {
                methods.set_default_fallback(target);
            }
        }
    }

    pub(super) fn give_state<S2>(self, state: &S) -> PathRouter<S2> {
        let mut entries: Vec<Entry<S2>> = Vec::with_capacity(self.entries.len());
        for entry in self.entries {
            let endpoint = match entry.endpoint {
                Endpoint::Methods(methods) => Endpoint::Methods(methods.give_state(state)),
                Endpoint::Route(route) => Endpoint::Route(route),
            };
            entries.push(Entry {
                path: entry.path,
                endpoint,
            });
        }
        PathRouter {
            entries,
            matcher: self.matcher,
            is_fallback: self.is_fallback,
            checks_v07: self.checks_v07,
        }
    }

    /// Calls the path's endpoint. If there is none, gives the request and the state back.
    #[allow(clippy::result_large_err)]
    pub(super) fn start(&self, request: Request, state: S) -> Result<Started, (Request, S)> {
        let (mut parts, body) = request.into_parts();
        let uri = parts.uri.clone();
        let Some((at, mut params)) = self.matcher.at(uri.path()) else {
            return Err((Request::from_parts(parts, body), state));
        };
        params.retain(|(name, _)| !name.starts_with(PRIVATE));
        add_url_params(&mut parts.extensions, params.as_slice());
        let request = Request::from_parts(parts, body);
        Ok(match &self.entries[*at].endpoint {
            Endpoint::Methods(methods) => methods.start(request, state),
            Endpoint::Route(route) => {
                let method = request.method().clone();
                Started::service(&method, route.start(request))
            }
        })
    }
}

/// Takes the path of a nested router off the URI that its handlers see.
fn strip_layer(prefix: &str) -> RouteLayer {
    let prefix: Arc<str> = Arc::from(prefix);
    Arc::new(move |route: Route| {
        Route::new(StripPrefix {
            route,
            prefix: Arc::clone(&prefix),
        })
    })
}

#[derive(Clone)]
struct StripPrefix {
    route: Route,
    prefix: Arc<str>,
}

impl crate::tower::Service<Request> for StripPrefix {
    type Response = crate::response::Response;
    type Error = std::convert::Infallible;
    type Future = <Route as crate::tower::Service<Request>>::Future;

    fn poll_ready(
        &mut self,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::convert::Infallible>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(&mut self, mut request: Request) -> Self::Future {
        if let Some(uri) = strip_prefix(request.uri(), &self.prefix) {
            *request.uri_mut() = uri;
        }
        self.route.call(request)
    }
}
