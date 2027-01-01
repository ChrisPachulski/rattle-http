//! Handlers: async functions of extractors that return a response.

use std::convert::Infallible;
use std::future::Future;
use std::marker::PhantomData;
use std::task::{Context, Poll};

use crate::BoxFuture;
use crate::extract::{FromRequest, FromRequestParts, Request};
use crate::response::{IntoResponse, Response};
use crate::tower::Service;

/// An async function whose arguments are extractors. `T` tells the numbers of arguments apart.
pub trait Handler<T, S>: Clone + Send + Sync + Sized + 'static {
    type Future: Future<Output = Response> + Send + 'static;

    fn call(self, request: Request, state: S) -> Self::Future;

    /// `call` in a box, which nothing of the handler runs before its first poll. The handlers of this
    /// crate give such a box already, so for them there is no second.
    #[doc(hidden)]
    fn call_boxed(self, request: Request, state: S) -> BoxFuture<Response>
    where
        T: 'static,
        S: Send + 'static,
    {
        Box::pin(async move { self.call(request, state).await })
    }

    /// A service that calls this with this state.
    fn with_state(self, state: S) -> HandlerService<Self, T, S> {
        HandlerService {
            handler: self,
            state,
            arguments: PhantomData,
        }
    }
}

impl<F, Fut, Out, S> Handler<((),), S> for F
where
    F: FnOnce() -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Out> + Send,
    Out: IntoResponse,
{
    type Future = BoxFuture<Response>;

    fn call(self, _request: Request, _state: S) -> BoxFuture<Response> {
        Box::pin(async move { self().await.into_response() })
    }

    fn call_boxed(self, request: Request, state: S) -> BoxFuture<Response> {
        Handler::<((),), S>::call(self, request, state)
    }
}

macro_rules! handlers {
    ($([$($part:ident)*] $last:ident;)*) => {
        $(
            #[allow(non_snake_case)]
            impl<F, Fut, S, Out, M, $($part,)* $last> Handler<(M, $($part,)* $last,), S> for F
            where
                F: FnOnce($($part,)* $last,) -> Fut + Clone + Send + Sync + 'static,
                Fut: Future<Output = Out> + Send,
                S: Send + Sync + 'static,
                Out: IntoResponse,
                $($part: FromRequestParts<S> + Send,)*
                $last: FromRequest<S, M> + Send,
            {
                type Future = BoxFuture<Response>;

                #[allow(unused_mut)]
                fn call(self, request: Request, state: S) -> BoxFuture<Response> {
                    let (mut parts, body) = request.into_parts();
                    Box::pin(async move {
                        $(
                            let $part = match $part::from_request_parts(&mut parts, &state).await {
                                Ok(value) => value,
                                Err(e) => return e.into_response(),
                            };
                        )*
                        let request = Request::from_parts(parts, body);
                        let $last = match $last::from_request(request, &state).await {
                            Ok(value) => value,
                            Err(e) => return e.into_response(),
                        };
                        self($($part,)* $last,).await.into_response()
                    })
                }

                fn call_boxed(self, request: Request, state: S) -> BoxFuture<Response> {
                    Handler::<(M, $($part,)* $last,), S>::call(self, request, state)
                }
            }
        )*
    };
}

handlers! {
    [] T1;
    [T1] T2;
    [T1 T2] T3;
    [T1 T2 T3] T4;
    [T1 T2 T3 T4] T5;
    [T1 T2 T3 T4 T5] T6;
    [T1 T2 T3 T4 T5 T6] T7;
    [T1 T2 T3 T4 T5 T6 T7] T8;
    [T1 T2 T3 T4 T5 T6 T7 T8] T9;
    [T1 T2 T3 T4 T5 T6 T7 T8 T9] T10;
    [T1 T2 T3 T4 T5 T6 T7 T8 T9 T10] T11;
    [T1 T2 T3 T4 T5 T6 T7 T8 T9 T10 T11] T12;
}

/// See `Handler::with_state`.
pub struct HandlerService<H, T, S> {
    handler: H,
    state: S,
    arguments: PhantomData<fn() -> T>,
}

impl<H: Clone, T, S: Clone> Clone for HandlerService<H, T, S> {
    fn clone(&self) -> HandlerService<H, T, S> {
        HandlerService {
            handler: self.handler.clone(),
            state: self.state.clone(),
            arguments: PhantomData,
        }
    }
}

impl<H: Handler<T, S>, T: 'static, S: Clone + Send + Sync + 'static> Service<Request>
    for HandlerService<H, T, S>
{
    type Response = Response;
    type Error = Infallible;
    type Future = BoxFuture<Result<Response, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request) -> BoxFuture<Result<Response, Infallible>> {
        let answer = H::call(self.handler.clone(), request, self.state.clone());
        Box::pin(async move { Ok(answer.await) })
    }
}
