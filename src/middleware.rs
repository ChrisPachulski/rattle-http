//! Middleware as async functions.

use std::any::Any;
use std::convert::Infallible;
use std::future::Future;
use std::marker::PhantomData;
use std::task::{Context, Poll};

use crate::BoxFuture;
use crate::extract::{FromRequest, FromRequestParts, Request};
use crate::response::{IntoResponse, Response};
use crate::routing::Route;
use crate::tower::{Layer, Service};

/// A layer that calls `f` with the extractors it takes, and [`Next`] at the end.
pub fn from_fn<F, T>(f: F) -> FromFnLayer<F, (), T> {
    from_fn_with_state((), f)
}

/// The same with a state for the extractors.
pub fn from_fn_with_state<F, S, T>(state: S, f: F) -> FromFnLayer<F, S, T> {
    FromFnLayer {
        f,
        state,
        arguments: PhantomData,
    }
}

/// See `from_fn`.
#[must_use]
pub struct FromFnLayer<F, S, T> {
    f: F,
    state: S,
    arguments: PhantomData<fn() -> T>,
}

impl<F: Clone, S: Clone, T> Clone for FromFnLayer<F, S, T> {
    fn clone(&self) -> FromFnLayer<F, S, T> {
        FromFnLayer {
            f: self.f.clone(),
            state: self.state.clone(),
            arguments: PhantomData,
        }
    }
}

impl<F: Clone, S: Clone, I, T> Layer<I> for FromFnLayer<F, S, T> {
    type Service = FromFn<F, S, I, T>;

    fn layer(&self, inner: I) -> FromFn<F, S, I, T> {
        FromFn {
            f: self.f.clone(),
            state: self.state.clone(),
            inner,
            arguments: PhantomData,
        }
    }
}

/// The service that `FromFnLayer` makes.
pub struct FromFn<F, S, I, T> {
    f: F,
    state: S,
    inner: I,
    arguments: PhantomData<fn() -> T>,
}

impl<F: Clone, S: Clone, I: Clone, T> Clone for FromFn<F, S, I, T> {
    fn clone(&self) -> FromFn<F, S, I, T> {
        FromFn {
            f: self.f.clone(),
            state: self.state.clone(),
            inner: self.inner.clone(),
            arguments: PhantomData,
        }
    }
}

macro_rules! functions {
    ($([$($part:ident)*] $last:ident;)*) => {
        $(
            #[allow(non_snake_case)]
            impl<F, Fut, Out, S, I, $($part,)* $last> Service<Request>
                for FromFn<F, S, I, ($($part,)* $last,)>
            where
                F: FnMut($($part,)* $last, Next) -> Fut + Clone + Send + 'static,
                Fut: Future<Output = Out> + Send + 'static,
                Out: IntoResponse + 'static,
                S: Clone + Send + Sync + 'static,
                I: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
                I::Response: IntoResponse,
                I::Future: Send + 'static,
                $($part: FromRequestParts<S> + Send,)*
                $last: FromRequest<S> + Send,
            {
                type Response = Response;
                type Error = Infallible;
                type Future = BoxFuture<Result<Response, Infallible>>;

                fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
                    self.inner.poll_ready(cx)
                }

                #[allow(unused_mut)]
                fn call(&mut self, request: Request) -> Self::Future {
                    let next = Next { route: Route::new(self.inner.clone()) };
                    let mut f = self.f.clone();
                    let state = self.state.clone();
                    let (mut parts, body) = request.into_parts();
                    Box::pin(async move {
                        $(
                            let $part = match $part::from_request_parts(&mut parts, &state).await {
                                Ok(value) => value,
                                Err(e) => return Ok(e.into_response()),
                            };
                        )*
                        let request = Request::from_parts(parts, body);
                        let $last = match $last::from_request(request, &state).await {
                            Ok(value) => value,
                            Err(e) => return Ok(e.into_response()),
                        };
                        Ok(f($($part,)* $last, next).await.into_response())
                    })
                }
            }
        )*
    };
}

functions! {
    [] T1;
    [T1] T2;
    [T1 T2] T3;
    [T1 T2 T3] T4;
    [T1 T2 T3 T4] T5;
    [T1 T2 T3 T4 T5] T6;
}

/// The rest of the way to the handler.
#[derive(Debug, Clone)]
pub struct Next {
    route: Route,
}

impl Next {
    pub async fn run(self, request: Request) -> Response {
        self.route.start(request).await
    }
}

/// Adds a value to the extensions of each request. `Extension` as a layer makes it.
#[derive(Clone, Copy, Debug)]
pub struct AddExtension<S, T> {
    pub(crate) inner: S,
    pub(crate) value: T,
}

impl<B, S, T> Service<rattle_httpcore::Request<B>> for AddExtension<S, T>
where
    S: Service<rattle_httpcore::Request<B>>,
    T: Clone + Send + Sync + Any,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut request: rattle_httpcore::Request<B>) -> S::Future {
        request.extensions_mut().insert(self.value.clone());
        self.inner.call(request)
    }
}
