use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use rattle_rt::io::{AsyncRead, AsyncWrite};
use rattle_rt::net::{TcpListener, TcpStream};

/// Where connections come from.
pub trait Listener: Send + 'static {
    type Io: AsyncRead + AsyncWrite + Unpin + Send + 'static;
    type Addr: Send;

    /// The next connection. Errors are not for the server to handle, so this goes on after them.
    fn accept(&mut self) -> impl Future<Output = (Self::Io, Self::Addr)> + Send;

    fn local_addr(&self) -> io::Result<Self::Addr>;
}

impl Listener for TcpListener {
    type Io = TcpStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (TcpStream, SocketAddr) {
        loop {
            match TcpListener::accept(self).await {
                Ok(connection) => return connection,
                Err(e) => after_error(&e).await,
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        TcpListener::local_addr(self)
    }
}

/// A connection that ended before it was accepted is no reason to wait. Others, such as too many
/// open files, may pass.
async fn after_error(e: &io::Error) {
    let is_of_connection = matches!(
        e.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    );
    if !is_of_connection {
        rattle_rt::time::sleep(Duration::from_secs(1)).await;
    }
}
