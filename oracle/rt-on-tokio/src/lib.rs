//! tokio under the name of rattle_rt, with what rattle_rt has of tokio_util.

pub use tokio::*;

pub mod tokio_util {
    pub use tokio_util::sync;

    pub mod io {
        use std::io;
        use std::pin::Pin;
        use std::task::{Context, Poll};

        use rattle_futures::Stream;
        use tokio::io::AsyncRead;

        /// Gives `Vec<u8>`, as rattle_rt's does.
        pub struct ReaderStream<R>(Pin<Box<tokio_util::io::ReaderStream<R>>>);

        impl<R: AsyncRead> ReaderStream<R> {
            pub fn new(reader: R) -> ReaderStream<R> {
                ReaderStream(Box::pin(tokio_util::io::ReaderStream::new(reader)))
            }

            pub fn with_capacity(reader: R, capacity: usize) -> ReaderStream<R> {
                ReaderStream(Box::pin(tokio_util::io::ReaderStream::with_capacity(
                    reader, capacity,
                )))
            }
        }

        impl<R: AsyncRead> Stream for ReaderStream<R> {
            type Item = io::Result<Vec<u8>>;

            fn poll_next(
                mut self: Pin<&mut Self>,
                cx: &mut Context<'_>,
            ) -> Poll<Option<io::Result<Vec<u8>>>> {
                futures_util::Stream::poll_next(self.0.as_mut(), cx)
                    .map(|item| item.map(|piece| piece.map(Vec::from)))
            }
        }
    }
}
