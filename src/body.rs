//! The body of requests and responses.

use std::any::Any;
use std::borrow::Cow;
use std::fmt;
use std::pin::Pin;
use std::task::{Context, Poll};

use rattle_futures::Stream;

pub use rattle_httpcore::Bytes;
pub use rattle_httpcore::body::Body as HttpBody;
use rattle_httpcore::body::{BodyExt, Frame, Limited, SizeHint};

use crate::{BoxError, Error};

/// Any body of bytes.
#[derive(Default)]
#[must_use]
pub struct Body(Kind);

#[derive(Default)]
enum Kind {
    #[default]
    Empty,
    /// Not empty.
    Full(Bytes),
    Other(Box<dyn AnyBody + Send>),
}

type PolledFrame = Poll<Option<Result<Frame<Bytes>, Error>>>;

/// `HttpBody` with the types taken out.
trait AnyBody {
    fn poll_any(&mut self, cx: &mut Context<'_>) -> PolledFrame;
    fn is_at_end(&self) -> bool;
    fn size(&self) -> SizeHint;
}

struct Erased<B> {
    body: Pin<Box<B>>,
}

impl<B> AnyBody for Erased<B>
where
    B: HttpBody<Data = Bytes>,
    B::Error: Into<BoxError>,
{
    fn poll_any(&mut self, cx: &mut Context<'_>) -> PolledFrame {
        let frame = self.body.as_mut().poll_frame(cx);
        frame.map(|frame| frame.map(|frame| frame.map_err(Error::new)))
    }

    fn is_at_end(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size(&self) -> SizeHint {
        self.body.size_hint()
    }
}

impl Body {
    pub fn new<B>(body: B) -> Body
    where
        B: HttpBody<Data = Bytes> + Send + Any,
        B::Error: Into<BoxError>,
    {
        let mut body = Some(body);
        if let Some(body) = (&mut body as &mut dyn Any).downcast_mut::<Option<Body>>() {
            return body.take().unwrap_or_default();
        }
        match body {
            Some(body) => Body::erased(body),
            None => Body::empty(),
        }
    }

    fn erased<B>(body: B) -> Body
    where
        B: HttpBody<Data = Bytes> + Send + 'static,
        B::Error: Into<BoxError>,
    {
        Body(Kind::Other(Box::new(Erased {
            body: Box::pin(body),
        })))
    }

    pub fn empty() -> Body {
        Body(Kind::Empty)
    }

    fn full(data: Bytes) -> Body {
        Body(if data.is_empty() {
            Kind::Empty
        } else {
            Kind::Full(data)
        })
    }

    /// Sends each item as it comes. An error cuts the body short.
    pub fn from_stream<S, T, E>(stream: S) -> Body
    where
        S: Stream<Item = Result<T, E>> + Send + 'static,
        T: Into<Bytes> + 'static,
        E: Into<BoxError> + 'static,
    {
        Body::erased(StreamBody {
            stream: Box::pin(stream),
        })
    }

    pub fn into_data_stream(self) -> BodyDataStream {
        BodyDataStream { inner: self }
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Body(UnsyncBoxBody)")
    }
}

impl HttpBody for Body {
    type Data = Bytes;
    type Error = Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> PolledFrame {
        let this = self.get_mut();
        if let Kind::Other(body) = &mut this.0 {
            return body.poll_any(cx);
        }
        match std::mem::take(&mut this.0) {
            Kind::Full(data) => Poll::Ready(Some(Ok(Frame::data(data)))),
            _ => Poll::Ready(None),
        }
    }

    fn is_end_stream(&self) -> bool {
        match &self.0 {
            Kind::Empty => true,
            Kind::Full(_) => false,
            Kind::Other(body) => body.is_at_end(),
        }
    }

    fn size_hint(&self) -> SizeHint {
        match &self.0 {
            Kind::Empty => SizeHint::with_exact(0),
            Kind::Full(data) => SizeHint::with_exact(data.len() as u64),
            Kind::Other(body) => body.size(),
        }
    }
}

impl From<()> for Body {
    fn from(_: ()) -> Body {
        Body::empty()
    }
}

impl From<Bytes> for Body {
    fn from(data: Bytes) -> Body {
        Body::full(data)
    }
}

impl From<&'static [u8]> for Body {
    fn from(data: &'static [u8]) -> Body {
        Body::full(Bytes::from_static(data))
    }
}

impl From<&'static str> for Body {
    fn from(data: &'static str) -> Body {
        Body::full(Bytes::from_static(data.as_bytes()))
    }
}

impl From<Vec<u8>> for Body {
    fn from(data: Vec<u8>) -> Body {
        Body::full(Bytes::from(data))
    }
}

impl From<String> for Body {
    fn from(data: String) -> Body {
        Body::full(Bytes::from(data))
    }
}

impl From<Cow<'static, str>> for Body {
    fn from(data: Cow<'static, str>) -> Body {
        match data {
            Cow::Borrowed(data) => Body::from(data),
            Cow::Owned(data) => Body::from(data),
        }
    }
}

impl From<Cow<'static, [u8]>> for Body {
    fn from(data: Cow<'static, [u8]>) -> Body {
        match data {
            Cow::Borrowed(data) => Body::from(data),
            Cow::Owned(data) => Body::from(data),
        }
    }
}

struct StreamBody<S> {
    stream: Pin<Box<S>>,
}

impl<S, T, E> HttpBody for StreamBody<S>
where
    S: Stream<Item = Result<T, E>>,
    T: Into<Bytes>,
    E: Into<BoxError>,
{
    type Data = Bytes;
    type Error = Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> PolledFrame {
        match self.get_mut().stream.as_mut().poll_next(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Ready(Some(Ok(data))) => Poll::Ready(Some(Ok(Frame::data(data.into())))),
            Poll::Ready(Some(Err(e))) => Poll::Ready(Some(Err(Error::new(e)))),
        }
    }
}

/// A body's data without its trailers.
#[derive(Debug)]
#[must_use]
pub struct BodyDataStream {
    inner: Body,
}

impl Stream for BodyDataStream {
    type Item = Result<Bytes, Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            match Pin::new(&mut this.inner).poll_frame(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Ready(Some(Err(e))) => return Poll::Ready(Some(Err(e))),
                Poll::Ready(Some(Ok(frame))) => {
                    if let Ok(data) = frame.into_data() {
                        return Poll::Ready(Some(Ok(data)));
                    }
                }
            }
        }
    }
}

/// The whole body, or an error if it is longer than `limit` bytes.
pub async fn to_bytes(body: Body, limit: usize) -> Result<Bytes, Error> {
    match Limited::new(body, limit).collect().await {
        Ok(all) => Ok(all.to_bytes()),
        Err(e) => Err(Error::new(e)),
    }
}
