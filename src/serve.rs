//! The server: accepts connections and answers their requests.

use std::convert::Infallible;
use std::future::{Future, IntoFuture};
use std::io;
use std::pin::Pin;
use std::task::Poll;

use rattle_rt::sync::watch;

use crate::BoxFuture;
use crate::extract::Request;
use crate::response::Response;
use crate::routing::Route;
use crate::tower::Service;

mod connection;
mod incoming;
mod listener;

use connection::Connection;
pub use listener::Listener;

/// Serves a router, or another service, to all that connect. Runs when it is awaited, and then
/// for ever unless it has a `with_graceful_shutdown`.
pub fn serve<L, S>(listener: L, service: S) -> Serve<L>
where
    L: Listener,
    S: Service<Request, Response = Response, Error = Infallible> + Clone + Send + Sync + 'static,
    S::Future: Send + 'static,
{
    Serve {
        listener,
        route: Route::new(service),
    }
}

/// See `serve`.
#[must_use = "futures must be awaited or polled"]
pub struct Serve<L> {
    listener: L,
    route: Route,
}

impl<L: Listener> Serve<L> {
    /// Once `signal` is ready, no connection is accepted any more, and the server ends when the
    /// requests under way are answered.
    pub fn with_graceful_shutdown<F>(self, signal: F) -> WithGracefulShutdown<L, F>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        WithGracefulShutdown {
            server: self,
            signal,
        }
    }

    pub fn local_addr(&self) -> io::Result<L::Addr> {
        self.listener.local_addr()
    }
}

impl<L: Listener> IntoFuture for Serve<L> {
    type Output = io::Result<()>;
    type IntoFuture = BoxFuture<io::Result<()>>;

    fn into_future(self) -> BoxFuture<io::Result<()>> {
        Box::pin(run(self, std::future::pending::<()>()))
    }
}

/// See `Serve::with_graceful_shutdown`.
#[must_use = "futures must be awaited or polled"]
pub struct WithGracefulShutdown<L, F> {
    server: Serve<L>,
    signal: F,
}

impl<L: Listener, F> WithGracefulShutdown<L, F> {
    pub fn local_addr(&self) -> io::Result<L::Addr> {
        self.server.local_addr()
    }
}

impl<L: Listener, F: Future<Output = ()> + Send + 'static> IntoFuture
    for WithGracefulShutdown<L, F>
{
    type Output = io::Result<()>;
    type IntoFuture = BoxFuture<io::Result<()>>;

    fn into_future(self) -> BoxFuture<io::Result<()>> {
        Box::pin(run(self.server, self.signal))
    }
}

async fn run<L: Listener, F>(server: Serve<L>, signal: F) -> io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    let Serve {
        mut listener,
        route,
    } = server;
    // Each connection has a receiver of both. The first changes when they shall end. The second
    // is closed when the last of them did.
    let (shutdown, is_shut_down) = watch::channel(false);
    let (all_ended, is_running) = watch::channel(());
    let mut signal = Box::pin(signal);
    loop {
        let accepted = {
            let mut accept = Box::pin(listener.accept());
            std::future::poll_fn(|cx| {
                if signal.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(None);
                }
                accept.as_mut().poll(cx).map(Some)
            })
            .await
        };
        let Some((io, _)) = accepted else {
            break;
        };
        let connection = Connection::new(io, route.clone());
        let is_running = is_running.clone();
        let is_shut_down = is_shut_down.clone();
        rattle_rt::spawn(async move {
            run_connection(connection, is_shut_down).await;
            drop(is_running);
        });
    }
    let _ = shutdown.send(true);
    drop(is_running);
    drop(listener);
    all_ended.closed().await;
    Ok(())
}

async fn run_connection<Io>(mut connection: Connection<Io>, mut is_shut_down: watch::Receiver<bool>)
where
    Io: rattle_rt::io::AsyncRead + rattle_rt::io::AsyncWrite + Unpin,
{
    let mut signal = Box::pin(async move {
        // An error means that the server was dropped. Its connections go on.
        if is_shut_down.wait_for(|is_set| *is_set).await.is_err() {
            std::future::pending::<()>().await;
        }
    });
    let mut is_told = false;
    std::future::poll_fn(|cx| {
        // What came before the signal still counts.
        if Pin::new(&mut connection).poll(cx).is_ready() {
            return Poll::Ready(());
        }
        if is_told || signal.as_mut().poll(cx).is_pending() {
            return Poll::Pending;
        }
        is_told = true;
        connection.shut_down();
        Pin::new(&mut connection).poll(cx)
    })
    .await;
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;
    use crate::Router;
    use crate::routing::{get, post};

    /// Two requests on one connection, and an end that waits for the second.
    #[test]
    fn serves_until_it_is_told_to_stop() {
        let runtime = rattle_rt::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let app = Router::new()
            .route("/hello", get(|| async { "hello" }))
            .route("/echo", post(|body: String| async move { body }));
        let (stop, mut is_stopped) = watch::channel(false);
        let signal = async move {
            let _ = is_stopped.wait_for(|is_set| *is_set).await;
        };
        let (address, server) = runtime.block_on(async move {
            let listener = rattle_rt::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let server = serve(listener, app).with_graceful_shutdown(signal);
            let address = server.local_addr().unwrap();
            (address, rattle_rt::spawn(server.into_future()))
        });
        let mut client = std::net::TcpStream::connect(address).unwrap();
        client.write_all(b"GET /hello HTTP/1.1\r\n\r\n").unwrap();
        let mut start = [0u8; 15];
        client.read_exact(&mut start).unwrap();
        assert_eq!(start.as_slice(), b"HTTP/1.1 200 OK");

        client
            .write_all(b"POST /echo HTTP/1.1\r\ncontent-length: 4\r\n\r\n")
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        stop.send(true).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!server.is_finished());
        client.write_all(b"last").unwrap();
        let mut rest = String::new();
        client.read_to_string(&mut rest).unwrap();
        assert!(rest.contains("\r\n\r\nhelloHTTP/1.1 200 OK\r\n"), "{rest}");
        assert!(
            rest.contains("connection: close\r\n") && rest.ends_with("\r\n\r\nlast"),
            "{rest}"
        );
        runtime.block_on(server).unwrap().unwrap();
    }
}
