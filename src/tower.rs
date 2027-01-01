//! Parts of `tower`, `tower-service` and `tower-layer`.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

/// An async function from a request to a response, or to an error.
pub trait Service<Request> {
    type Response;
    type Error;
    type Future: Future<Output = Result<Self::Response, Self::Error>>;

    /// Waits until `call` may be used.
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>>;

    fn call(&mut self, request: Request) -> Self::Future;
}

/// Wraps a service in another.
pub trait Layer<S> {
    type Service;

    fn layer(&self, inner: S) -> Self::Service;
}

impl<S, L: Layer<S>> Layer<S> for &L {
    type Service = L::Service;

    fn layer(&self, inner: S) -> L::Service {
        L::layer(self, inner)
    }
}

/// What can be done with any service.
pub trait ServiceExt<Request>: Service<Request> {
    /// Calls the service once, when it is ready.
    fn oneshot(self, request: Request) -> Oneshot<Self, Request>
    where
        Self: Sized,
    {
        Oneshot {
            state: State::NotReady(self, Some(request)),
        }
    }

    fn ready(&mut self) -> Ready<'_, Self, Request>
    where
        Self: Sized,
    {
        Ready {
            service: Some(self),
            request: std::marker::PhantomData,
        }
    }
}

impl<T: Service<Request>, Request> ServiceExt<Request> for T {}

/// See `ServiceExt::oneshot`.
pub struct Oneshot<S: Service<Request>, Request> {
    state: State<S, Request>,
}

enum State<S: Service<Request>, Request> {
    NotReady(S, Option<Request>),
    Called(Pin<Box<S::Future>>),
}

/// Nothing in it is pinned but the boxed future.
impl<S: Service<Request>, Request> Unpin for Oneshot<S, Request> {}

impl<S: Service<Request>, Request> Future for Oneshot<S, Request> {
    type Output = Result<S::Response, S::Error>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        loop {
            let future = match &mut this.state {
                State::Called(future) => return future.as_mut().poll(cx),
                State::NotReady(service, request) => {
                    match service.poll_ready(cx) {
                        Poll::Pending => return Poll::Pending,
                        Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                        Poll::Ready(Ok(())) => {}
                    }
                    let request = request.take().expect("polled after complete");
                    service.call(request)
                }
            };
            this.state = State::Called(Box::pin(future));
        }
    }
}

/// See `ServiceExt::ready`.
pub struct Ready<'a, S, Request> {
    service: Option<&'a mut S>,
    request: std::marker::PhantomData<fn(Request)>,
}

impl<'a, S: Service<Request>, Request> Future for Ready<'a, S, Request> {
    type Output = Result<&'a mut S, S::Error>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let service = this.service.take().expect("polled after complete");
        match service.poll_ready(cx) {
            Poll::Pending => {
                this.service = Some(service);
                Poll::Pending
            }
            Poll::Ready(Ok(())) => Poll::Ready(Ok(service)),
            Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
        }
    }
}

/// A service that calls an async function.
pub fn service_fn<F>(function: F) -> ServiceFn<F> {
    ServiceFn { function }
}

#[derive(Clone, Copy, Debug)]
pub struct ServiceFn<F> {
    function: F,
}

impl<F, Fut, Request, Response, Error> Service<Request> for ServiceFn<F>
where
    F: FnMut(Request) -> Fut,
    Fut: Future<Output = Result<Response, Error>>,
{
    type Response = Response;
    type Error = Error;
    type Future = Fut;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request) -> Fut {
        (self.function)(request)
    }
}

/// Collects layers. The first one added is the outermost.
#[derive(Clone, Debug)]
pub struct ServiceBuilder<L> {
    layers: L,
}

impl ServiceBuilder<layer::Identity> {
    pub fn new() -> ServiceBuilder<layer::Identity> {
        ServiceBuilder {
            layers: layer::Identity,
        }
    }
}

impl Default for ServiceBuilder<layer::Identity> {
    fn default() -> ServiceBuilder<layer::Identity> {
        ServiceBuilder::new()
    }
}

impl<L> ServiceBuilder<L> {
    pub fn layer<T>(self, layer: T) -> ServiceBuilder<layer::Stack<T, L>> {
        ServiceBuilder {
            layers: layer::Stack::new(layer, self.layers),
        }
    }

    pub fn option_layer<T>(
        self,
        layer: Option<T>,
    ) -> ServiceBuilder<layer::Stack<util::Either<T, layer::Identity>, L>> {
        self.layer(util::option_layer(layer))
    }

    pub fn into_inner(self) -> L {
        self.layers
    }

    /// Wraps a service in all layers.
    pub fn service<S>(&self, service: S) -> L::Service
    where
        L: Layer<S>,
    {
        self.layers.layer(service)
    }
}

impl<S, L: Layer<S>> Layer<S> for ServiceBuilder<L> {
    type Service = L::Service;

    fn layer(&self, inner: S) -> L::Service {
        self.layers.layer(inner)
    }
}

pub mod layer {
    use super::Layer;

    /// Leaves a service as it is.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct Identity;

    impl<S> Layer<S> for Identity {
        type Service = S;

        fn layer(&self, inner: S) -> S {
            inner
        }
    }

    /// Two layers.
    #[derive(Clone, Copy, Debug)]
    pub struct Stack<Inner, Outer> {
        inner: Inner,
        outer: Outer,
    }

    impl<Inner, Outer> Stack<Inner, Outer> {
        pub fn new(inner: Inner, outer: Outer) -> Stack<Inner, Outer> {
            Stack { inner, outer }
        }
    }

    impl<S, Inner: Layer<S>, Outer: Layer<Inner::Service>> Layer<S> for Stack<Inner, Outer> {
        type Service = Outer::Service;

        fn layer(&self, service: S) -> Outer::Service {
            self.outer.layer(self.inner.layer(service))
        }
    }

    /// A layer that calls a function.
    pub fn layer_fn<F>(function: F) -> LayerFn<F> {
        LayerFn { function }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct LayerFn<F> {
        function: F,
    }

    impl<F: Fn(S) -> Out, S, Out> Layer<S> for LayerFn<F> {
        type Service = Out;

        fn layer(&self, inner: S) -> Out {
            (self.function)(inner)
        }
    }
}

pub mod util {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use super::layer::Identity;
    use super::{Layer, Service};

    pub use super::{Oneshot, ServiceExt, service_fn};

    /// The layer, or one that does nothing.
    pub fn option_layer<L>(layer: Option<L>) -> Either<L, Identity> {
        match layer {
            Some(layer) => Either::Left(layer),
            None => Either::Right(Identity),
        }
    }

    /// One of two layers or services.
    #[derive(Clone, Copy, Debug)]
    pub enum Either<A, B> {
        Left(A),
        Right(B),
    }

    impl<S, A: Layer<S>, B: Layer<S>> Layer<S> for Either<A, B> {
        type Service = Either<A::Service, B::Service>;

        fn layer(&self, inner: S) -> Self::Service {
            match self {
                Either::Left(layer) => Either::Left(layer.layer(inner)),
                Either::Right(layer) => Either::Right(layer.layer(inner)),
            }
        }
    }

    impl<Request, A, B> Service<Request> for Either<A, B>
    where
        A: Service<Request>,
        B: Service<Request, Response = A::Response, Error = A::Error>,
    {
        type Response = A::Response;
        type Error = A::Error;
        type Future = EitherFuture<A::Future, B::Future>;

        fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), A::Error>> {
            match self {
                Either::Left(service) => service.poll_ready(cx),
                Either::Right(service) => service.poll_ready(cx),
            }
        }

        fn call(&mut self, request: Request) -> Self::Future {
            match self {
                Either::Left(service) => EitherFuture::Left(Box::pin(service.call(request))),
                Either::Right(service) => EitherFuture::Right(Box::pin(service.call(request))),
            }
        }
    }

    pub enum EitherFuture<A, B> {
        Left(Pin<Box<A>>),
        Right(Pin<Box<B>>),
    }

    impl<A: Future, B: Future<Output = A::Output>> Future for EitherFuture<A, B> {
        type Output = A::Output;

        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<A::Output> {
            match self.get_mut() {
                EitherFuture::Left(future) => future.as_mut().poll(cx),
                EitherFuture::Right(future) => future.as_mut().poll(cx),
            }
        }
    }
}
