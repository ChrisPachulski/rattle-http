use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use rattle_httpcore::{Request, Response, StatusCode};
use rattle_rt::time::{Sleep, sleep};

use crate::tower::{Layer, Service};

/// Answers with an empty response if there is no other after some time.
#[derive(Debug, Clone, Copy)]
pub struct TimeoutLayer {
    timeout: Duration,
    status: StatusCode,
}

impl TimeoutLayer {
    pub fn with_status_code(status: StatusCode, timeout: Duration) -> TimeoutLayer {
        TimeoutLayer { timeout, status }
    }
}

impl<S> Layer<S> for TimeoutLayer {
    type Service = Timeout<S>;

    fn layer(&self, inner: S) -> Timeout<S> {
        Timeout {
            inner,
            layer: *self,
        }
    }
}

/// See `TimeoutLayer`.
#[derive(Debug, Clone, Copy)]
pub struct Timeout<S> {
    inner: S,
    layer: TimeoutLayer,
}

impl<S, B, ResBody> Service<Request<B>> for Timeout<S>
where
    S: Service<Request<B>, Response = Response<ResBody>>,
    ResBody: Default,
{
    type Response = Response<ResBody>;
    type Error = S::Error;
    type Future = ResponseFuture<S::Future>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<B>) -> ResponseFuture<S::Future> {
        ResponseFuture {
            sleep: Box::pin(sleep(self.layer.timeout)),
            inner: Box::pin(self.inner.call(request)),
            status: self.layer.status,
        }
    }
}

pub struct ResponseFuture<F> {
    inner: Pin<Box<F>>,
    sleep: Pin<Box<Sleep>>,
    status: StatusCode,
}

impl<F, B, E> Future for ResponseFuture<F>
where
    F: Future<Output = Result<Response<B>, E>>,
    B: Default,
{
    type Output = Result<Response<B>, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if this.sleep.as_mut().poll(cx).is_ready() {
            let mut response = Response::new(B::default());
            *response.status_mut() = this.status;
            return Poll::Ready(Ok(response));
        }
        this.inner.as_mut().poll(cx)
    }
}
