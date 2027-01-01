//! One connection: reads requests, runs their handlers and writes the responses, in the order and
//! with the decisions of hyper's HTTP/1 server.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{SystemTime, UNIX_EPOCH};

use rattle_httpcore::body::{Body as _, Frame};
use rattle_httpcore::h1::{
    BodySize, CONTINUE, Decoded, Decoder, Encoder, Framing, H2_PREFACE, HeadReader, MAX_HEAD_SIZE,
    ReadBuffer, RequestHead, encode_response, has_option,
};
use rattle_httpcore::header::{self, HeaderValue};
use rattle_httpcore::{Bytes, Method, Version, date, response};
use rattle_rt::io::{AsyncRead, AsyncWrite, ReadBuf};

use super::incoming::{BodySender, channel};
use crate::BoxFuture;
use crate::body::Body;
use crate::extract::Request;
use crate::response::Response;
use crate::routing::Route;

/// The connection can't go on, and what wasn't sent yet is lost.
struct Broken;

/// Whether it is done, or has to wait.
type Step = Result<bool, Broken>;

enum Reading {
    /// The next request.
    Head,
    Body {
        decoder: Decoder,
        /// The client waits for `100 Continue`.
        waits: bool,
    },
    /// The request is complete.
    Done,
    Closed,
}

enum Writing {
    /// Nothing yet.
    Head,
    Body(Encoder),
    /// The response is complete.
    Done,
    Closed,
}

#[derive(Clone, Copy, PartialEq)]
enum KeepAlive {
    /// Between two requests.
    Idle,
    Busy,
    /// The connection ends with this response.
    Disabled,
}

/// What a read gave.
enum Read {
    Frame(Frame<Bytes>),
    End,
    Failed,
    Pending,
}

const FIRST_READ_SIZE: usize = 8192;
/// As much as this may wait to be sent before the handler has to wait. hyper lets it be 417 KB, but
/// the buffers of many connections are then too large for the processor's cache, and copying a body
/// into them takes twice as long.
const MAX_UNSENT: usize = 64 * 1024;

pub(super) struct Connection<Io> {
    io: Io,
    route: Route,
    input: ReadBuffer,
    /// How much to read at once. It grows while reads are full.
    read_size: usize,
    last_was_small: bool,
    /// The last read had to wait, so this will be polled when there is more.
    is_read_blocked: bool,
    reads_again: bool,
    heads: HeadReader,
    /// Not enough came yet to tell that this isn't HTTP/2.
    is_first: bool,
    output: Vec<u8>,
    /// How much of it is sent.
    sent: usize,
    reading: Reading,
    writing: Writing,
    keep_alive: KeepAlive,
    method: Option<Method>,
    is_http_10: bool,
    sends_trailers: bool,
    handler: Option<BoxFuture<Response>>,
    request_body: Option<BodySender>,
    response_body: Option<Body>,
    is_closing: bool,
    date: (u64, String),
}

impl<Io: AsyncRead + AsyncWrite + Unpin> Connection<Io> {
    pub(super) fn new(io: Io, route: Route) -> Connection<Io> {
        Connection {
            io,
            route,
            input: ReadBuffer::new(),
            read_size: FIRST_READ_SIZE,
            last_was_small: false,
            is_read_blocked: false,
            reads_again: false,
            heads: HeadReader::new(),
            is_first: true,
            output: Vec::new(),
            sent: 0,
            reading: Reading::Head,
            writing: Writing::Head,
            keep_alive: KeepAlive::Busy,
            method: None,
            is_http_10: false,
            sends_trailers: false,
            handler: None,
            request_body: None,
            response_body: None,
            is_closing: false,
            date: (0, String::new()),
        }
    }

    /// Ends the connection after the request that is under way, or now if there is none.
    pub(super) fn shut_down(&mut self) {
        if self.keep_alive == KeepAlive::Idle {
            self.close_both();
        }
        self.keep_alive = KeepAlive::Disabled;
        let is_new = matches!(self.reading, Reading::Head)
            && matches!(self.writing, Writing::Head)
            && self.input.is_empty();
        if is_new || matches!(self.writing, Writing::Closed) {
            self.close();
        }
    }

    fn poll_all(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Broken>> {
        for _ in 0..16 {
            self.poll_read(cx)?;
            let has_written = self.poll_write(cx)?;
            let has_flushed = self.poll_flush(cx)?;
            let writes_again = !self.is_closing
                && self.response_body.is_some()
                && matches!(self.writing, Writing::Body(_))
                && (has_written || has_flushed);
            let reads_again = std::mem::replace(&mut self.reads_again, false);
            if !writes_again && !reads_again {
                return Poll::Ready(Ok(()));
            }
            if !reads_again && !self.poll_write(cx)? {
                return Poll::Ready(Ok(()));
            }
        }
        // Others get a turn.
        cx.waker().wake_by_ref();
        Poll::Pending
    }

    fn is_done(&self) -> bool {
        let is_written = matches!(self.writing, Writing::Closed)
            || (self.handler.is_none() && self.response_body.is_none());
        self.is_closing || (matches!(self.reading, Reading::Closed) && is_written)
    }

    // --- state -------------------------------------------------------------------------------

    fn close_read(&mut self) {
        self.reading = Reading::Closed;
        self.keep_alive = KeepAlive::Disabled;
    }

    fn close_both(&mut self) {
        self.close_read();
        self.writing = Writing::Closed;
    }

    fn close(&mut self) {
        self.is_closing = true;
        self.close_both();
    }

    /// Goes on to the next request if this one is over on both sides.
    fn try_keep_alive(&mut self, cx: &mut Context<'_>) {
        let mut is_next = false;
        match (&self.reading, &self.writing) {
            (Reading::Done, Writing::Done) if self.keep_alive == KeepAlive::Busy => {
                self.method = None;
                self.keep_alive = KeepAlive::Idle;
                self.reading = Reading::Head;
                self.writing = Writing::Head;
                is_next = true;
            }
            (Reading::Done, Writing::Done | Writing::Closed) | (Reading::Closed, Writing::Done) => {
                self.close_both();
            }
            _ => {}
        }
        if !matches!(self.reading, Reading::Head)
            || matches!(self.writing, Writing::Body(_))
            // What was read or announced while the handler ran wasn't looked at. (hyper doesn't
            // look here either, and then waits for more although the next request is complete.)
            || (self.is_read_blocked && !is_next)
        {
            return;
        }
        if self.input.is_empty() {
            match self.poll_input(cx) {
                Poll::Pending => return,
                Poll::Ready(Ok(0)) => {
                    if self.keep_alive == KeepAlive::Idle {
                        self.close_both();
                    } else {
                        self.close_read();
                    }
                    return;
                }
                Poll::Ready(Ok(_)) => {}
                Poll::Ready(Err(Broken)) => self.close_both(),
            }
        }
        self.reads_again = true;
    }

    // --- reading -----------------------------------------------------------------------------

    /// Reads once from the socket. Zero is the end.
    fn poll_input(&mut self, cx: &mut Context<'_>) -> Poll<Result<usize, Broken>> {
        let size = if self.is_first {
            H2_PREFACE.len() - self.input.len()
        } else {
            self.read_size
        };
        let mut space = ReadBuf::new(self.input.space(size));
        let result = Pin::new(&mut self.io).poll_read(cx, &mut space);
        let count = space.filled().len();
        self.input.keep(size, count);
        self.is_read_blocked = result.is_pending();
        match result {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(_)) => return Poll::Ready(Err(Broken)),
            Poll::Ready(Ok(())) => {}
        }
        if self.is_first {
            return Poll::Ready(Ok(count));
        }
        if count >= size {
            self.read_size = (size * 2).min(MAX_HEAD_SIZE);
            self.last_was_small = false;
        } else if count < size / 2 && size > FIRST_READ_SIZE {
            if self.last_was_small {
                self.read_size = (size / 2).max(FIRST_READ_SIZE);
            }
            self.last_was_small = !self.last_was_small;
        } else {
            self.last_was_small = false;
        }
        Poll::Ready(Ok(count))
    }

    fn poll_read(&mut self, cx: &mut Context<'_>) -> Result<(), Broken> {
        loop {
            if self.is_closing {
                return Ok(());
            }
            if matches!(self.reading, Reading::Head) {
                if self.handler.is_some() || !self.poll_head(cx)? {
                    return Ok(());
                }
                continue;
            }
            let Some(mut sender) = self.request_body.take() else {
                return self.poll_end(cx);
            };
            if !matches!(self.reading, Reading::Body { .. }) {
                sender.finish();
                continue;
            }
            match sender.poll_ready(cx) {
                Poll::Pending => {
                    self.request_body = Some(sender);
                    return Ok(());
                }
                Poll::Ready(false) => {
                    self.drain_or_close(cx);
                    continue;
                }
                Poll::Ready(true) => {}
            }
            match self.poll_body(cx) {
                Read::Pending => {
                    self.request_body = Some(sender);
                    return Ok(());
                }
                Read::Frame(frame) => {
                    if sender.send(frame) {
                        self.request_body = Some(sender);
                    } else if matches!(self.reading, Reading::Body { .. }) {
                        self.close_read();
                    }
                }
                Read::End => sender.finish(),
                Read::Failed => sender.fail(),
            }
        }
    }

    /// Reads the next request and starts its handler. Gives false if it has to wait, or if the
    /// request was refused.
    fn poll_head(&mut self, cx: &mut Context<'_>) -> Step {
        loop {
            if self.is_first {
                if self.input.as_slice().starts_with(H2_PREFACE) {
                    return Err(Broken);
                }
                if H2_PREFACE.starts_with(self.input.as_slice()) {
                    match self.poll_input(cx) {
                        Poll::Pending => return Ok(false),
                        Poll::Ready(Ok(count)) if count > 0 => continue,
                        Poll::Ready(Ok(_)) => {}
                        Poll::Ready(Err(Broken)) => return Err(Broken),
                    }
                }
                self.is_first = false;
            }
            match self.heads.request(&mut self.input) {
                Ok(Some(head)) => {
                    self.start(head);
                    return Ok(true);
                }
                Ok(None) => {}
                Err(e) => {
                    self.close_read();
                    let status = e.status().ok_or(Broken)?;
                    if !matches!(self.writing, Writing::Head) {
                        return Err(Broken);
                    }
                    let mut parts = response::Parts::default();
                    parts.status = status;
                    self.write_head(parts, BodySize::Empty);
                    return Ok(false);
                }
            }
            match self.poll_input(cx) {
                Poll::Pending => return Ok(false),
                Poll::Ready(Ok(count)) if count > 0 => {}
                Poll::Ready(_) => {
                    self.close_read();
                    self.input.skip_line_breaks();
                    if !self.input.is_empty() {
                        return Err(Broken);
                    }
                    self.close();
                    return Ok(true);
                }
            }
        }
    }

    fn start(&mut self, head: RequestHead) {
        self.keep_alive = if head.keep_alive && self.keep_alive != KeepAlive::Disabled {
            KeepAlive::Busy
        } else {
            KeepAlive::Disabled
        };
        self.method = Some(head.parts.method.clone());
        self.is_http_10 = head.parts.version == Version::HTTP_10;
        self.sends_trailers = head
            .parts
            .headers
            .get(header::TE)
            .is_some_and(|value| value.as_bytes() == b"trailers");
        let body = match head.framing {
            Framing::Length(0) => {
                self.reading = Reading::Done;
                Body::empty()
            }
            framing => {
                let waits = head.expects_continue && !self.is_http_10;
                self.reading = Reading::Body {
                    decoder: Decoder::new(framing),
                    waits,
                };
                let length = match framing {
                    Framing::Length(length) => Some(length),
                    _ => None,
                };
                let (sender, body) = channel(length, waits);
                self.request_body = Some(sender);
                Body::new(body)
            }
        };
        self.handler = Some(self.route.start(Request::from_parts(head.parts, body)));
    }

    fn poll_body(&mut self, cx: &mut Context<'_>) -> Read {
        if let Reading::Body { waits, .. } = &mut self.reading
            && std::mem::replace(waits, false)
            && matches!(self.writing, Writing::Head)
        {
            self.output.extend_from_slice(CONTINUE);
        }
        let mut is_closed = false;
        let (next, read) = loop {
            let Reading::Body { decoder, .. } = &mut self.reading else {
                return Read::End;
            };
            match decoder.decode(&mut self.input, is_closed) {
                Ok(Decoded::Data(data)) => {
                    let read = Read::Frame(Frame::data(data));
                    if !decoder.is_end() {
                        return read;
                    }
                    break (Reading::Done, read);
                }
                Ok(Decoded::Trailers(trailers)) => {
                    break (Reading::Done, Read::Frame(Frame::trailers(trailers)));
                }
                Ok(Decoded::End) => break (Reading::Done, Read::End),
                Ok(Decoded::NeedsMore) => match self.poll_input(cx) {
                    Poll::Pending => return Read::Pending,
                    Poll::Ready(Ok(count)) => is_closed = count == 0,
                    Poll::Ready(Err(Broken)) => break (Reading::Closed, Read::Failed),
                },
                Err(_) => break (Reading::Closed, Read::Failed),
            }
        };
        self.reading = next;
        self.try_keep_alive(cx);
        read
    }

    /// The handler doesn't want the rest of the body. If it is here already, the connection can
    /// go on.
    fn drain_or_close(&mut self, cx: &mut Context<'_>) {
        if let Reading::Body { waits, .. } = &mut self.reading {
            *waits = false;
        }
        self.poll_body(cx);
        if !matches!(self.reading, Reading::Head | Reading::Done) {
            self.close_read();
        }
    }

    /// Notices that the client went away while its request is handled, which cancels that.
    fn poll_end(&mut self, cx: &mut Context<'_>) -> Result<(), Broken> {
        if matches!(self.reading, Reading::Closed) || !self.input.is_empty() {
            return Ok(());
        }
        match self.poll_input(cx) {
            Poll::Pending => Ok(()),
            Poll::Ready(Ok(count)) if count > 0 => Ok(()),
            Poll::Ready(_) => Err(Broken),
        }
    }

    // --- writing -----------------------------------------------------------------------------

    fn can_buffer(&self) -> bool {
        self.output.len() - self.sent < MAX_UNSENT
    }

    fn poll_write(&mut self, cx: &mut Context<'_>) -> Step {
        loop {
            if self.is_closing {
                return Ok(true);
            }
            if !self.can_buffer() {
                if !self.poll_flush(cx)? {
                    return Ok(false);
                }
                continue;
            }
            if self.response_body.is_none()
                && matches!(self.writing, Writing::Head)
                && let Some(handler) = &mut self.handler
            {
                match handler.as_mut().poll(cx) {
                    Poll::Pending => return Ok(false),
                    Poll::Ready(response) => {
                        self.handler = None;
                        self.write_response(response);
                    }
                }
                continue;
            }
            let Some(body) = &mut self.response_body else {
                if !matches!(self.writing, Writing::Body(_)) {
                    return Ok(false);
                }
                self.end_body()?;
                continue;
            };
            if !matches!(self.writing, Writing::Body(_)) {
                self.response_body = None;
                continue;
            }
            let frame = match Pin::new(&mut *body).poll_frame(cx) {
                Poll::Pending => return Ok(false),
                Poll::Ready(None) => {
                    self.response_body = None;
                    self.end_body()?;
                    continue;
                }
                Poll::Ready(Some(Err(_))) => {
                    self.response_body = None;
                    return Err(Broken);
                }
                Poll::Ready(Some(Ok(frame))) => frame,
            };
            let is_last = body.is_end_stream();
            match frame.into_data() {
                Ok(data) => {
                    if is_last {
                        self.response_body = None;
                    }
                    if !data.is_empty() {
                        self.write_data(&data, is_last);
                    } else if is_last {
                        self.end_body()?;
                    }
                }
                Err(frame) => {
                    self.response_body = None;
                    if let Ok(trailers) = frame.into_trailers()
                        && self.sends_trailers
                        && let Writing::Body(encoder) = &self.writing
                        && encoder.end_with_trailers(trailers, &mut self.output)
                    {
                        self.writing = if encoder.is_last() {
                            Writing::Closed
                        } else {
                            Writing::Done
                        };
                    }
                }
            }
        }
    }

    fn write_response(&mut self, response: Response) {
        let (parts, body) = response.into_parts();
        if body.is_end_stream() {
            self.write_head(parts, BodySize::Empty);
            return;
        }
        let size = match body.size_hint().exact() {
            Some(size) => BodySize::Known(size),
            None => BodySize::Unknown,
        };
        self.response_body = Some(body);
        self.write_head(parts, size);
    }

    fn write_head(&mut self, mut parts: response::Parts, size: BodySize) {
        let is_disabled = self.keep_alive == KeepAlive::Disabled;
        if self.is_http_10 {
            let connection = parts.headers.get(header::CONNECTION);
            if !connection.is_some_and(|value| has_option(value, "keep-alive")) {
                if parts.version == Version::HTTP_10 {
                    self.keep_alive = KeepAlive::Disabled;
                } else if !is_disabled {
                    let value = HeaderValue::from_static("keep-alive");
                    parts.headers.insert(header::CONNECTION, value);
                }
            }
            parts.version = Version::HTTP_10;
        } else if is_disabled {
            parts
                .headers
                .insert(header::CONNECTION, HeaderValue::from_static("close"));
        }
        self.update_date();
        let written = encode_response(
            parts,
            size,
            self.keep_alive != KeepAlive::Disabled,
            self.method.as_ref(),
            Some(self.date.1.as_str()),
            &mut self.output,
        );
        self.writing = match written {
            Ok(encoder) if !encoder.is_end() => Writing::Body(encoder),
            Ok(encoder) if !encoder.is_last() => Writing::Done,
            _ => Writing::Closed,
        };
    }

    fn update_date(&mut self) {
        let now = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(since) => since.as_secs(),
            Err(_) => 0,
        };
        if now != self.date.0 || self.date.1.is_empty() {
            self.date = (now, date::format_seconds(now));
        }
    }

    fn write_data(&mut self, data: &[u8], is_last: bool) {
        let Writing::Body(encoder) = &mut self.writing else {
            return;
        };
        encoder.encode(data, &mut self.output);
        let is_complete = if is_last {
            // Too short a body can't be repaired, but what there is of it is sent.
            encoder.end(&mut self.output).is_ok()
        } else if encoder.is_end() {
            true
        } else {
            return;
        };
        self.writing = if is_complete && !encoder.is_last() {
            Writing::Done
        } else {
            Writing::Closed
        };
    }

    fn end_body(&mut self) -> Result<(), Broken> {
        let Writing::Body(encoder) = &self.writing else {
            return Ok(());
        };
        let result = encoder.end(&mut self.output);
        self.writing = if result.is_ok() && !encoder.is_last() {
            Writing::Done
        } else {
            Writing::Closed
        };
        result.map_err(|_| Broken)
    }

    fn poll_flush(&mut self, cx: &mut Context<'_>) -> Step {
        if !self.poll_send(cx)? {
            return Ok(false);
        }
        self.try_keep_alive(cx);
        Ok(true)
    }

    /// Makes room at the start of `output`, which otherwise would grow as long as the client is slower
    /// than the handler. Moves no more bytes than were sent since the last time.
    fn forget_sent(&mut self) {
        let left = self.output.len() - self.sent;
        if self.sent > 0 && self.sent >= left {
            self.output.copy_within(self.sent.., 0);
            self.output.truncate(left);
            self.sent = 0;
        }
    }

    /// Sends all that is written.
    fn poll_send(&mut self, cx: &mut Context<'_>) -> Step {
        while self.sent < self.output.len() {
            match Pin::new(&mut self.io).poll_write(cx, &self.output[self.sent..]) {
                Poll::Pending => {
                    self.forget_sent();
                    return Ok(false);
                }
                Poll::Ready(Ok(count)) if count > 0 => self.sent += count,
                Poll::Ready(_) => return Err(Broken),
            }
        }
        self.output.clear();
        self.sent = 0;
        match Pin::new(&mut self.io).poll_flush(cx) {
            Poll::Pending => Ok(false),
            Poll::Ready(Ok(())) => Ok(true),
            Poll::Ready(Err(_)) => Err(Broken),
        }
    }
}

impl<Io: AsyncRead + AsyncWrite + Unpin> Future for Connection<Io> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let this = self.get_mut();
        match this.poll_all(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(Broken)) => {
                if let Some(sender) = this.request_body.take() {
                    sender.fail();
                }
                return Poll::Ready(());
            }
            Poll::Ready(Ok(())) => {}
        }
        if !this.is_done() {
            return Poll::Pending;
        }
        // hyper doesn't wait for this, and loses the end of a response if the client is slow and
        // the handler didn't want the request's body.
        if let Ok(false) = this.poll_send(cx) {
            return Poll::Pending;
        }
        Pin::new(&mut this.io).poll_shutdown(cx).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::io;
    use std::task::Waker;

    use super::*;
    use crate::Router;
    use crate::routing::get;

    /// A client that asks once, and always has less room than the server has to send.
    struct SlowClient {
        request: &'static [u8],
        received: usize,
        has_room: bool,
    }

    impl AsyncRead for SlowClient {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buffer: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let count = buffer.remaining().min(self.request.len());
            if count == 0 {
                return Poll::Pending;
            }
            buffer.put_slice(&self.request[..count]);
            self.request = &self.request[count..];
            Poll::Ready(Ok(()))
        }
    }

    impl AsyncWrite for SlowClient {
        fn poll_write(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            data: &[u8],
        ) -> Poll<io::Result<usize>> {
            self.has_room = !self.has_room;
            if self.has_room {
                return Poll::Pending;
            }
            let count = data.len().min(100_000);
            self.received += count;
            Poll::Ready(Ok(count))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    #[test]
    fn a_slow_client_does_not_make_the_buffer_grow() {
        const SIZE: usize = 4000 * 16 * 1024;
        let app: Router = Router::new().route(
            "/",
            get(|| async {
                let piece = Bytes::from(vec![b'x'; 16 * 1024]);
                let pieces = (0..4000).map(move |_| Ok::<Bytes, Infallible>(piece.clone()));
                Body::from_stream(rattle_futures::stream::iter(pieces))
            }),
        );
        let client = SlowClient {
            request: b"GET / HTTP/1.1\r\nconnection: close\r\n\r\n",
            received: 0,
            has_room: false,
        };
        let mut connection = Connection::new(client, Route::new(app));
        let mut cx = Context::from_waker(Waker::noop());
        let mut most = 0;
        while Pin::new(&mut connection).poll(&mut cx).is_pending() {
            most = most.max(connection.output.capacity());
        }
        assert!(connection.io.received > SIZE);
        assert!(most < 4 * MAX_UNSENT, "{most}");
    }
}
