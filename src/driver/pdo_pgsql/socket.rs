//! The socket to the server, in both modes of a connection
//! ([`Mode`](crate::driver::mode::Mode)): a socket of the standard library
//! that blocks, or one of Tokio.
//!
//! Upstream: none

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// A stream to the server.
pub(super) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {
    /// The longest a read or a write of a blocking stream may wait
    /// (`None`: no limit). An async stream has no limit of its own: its
    /// caller stops to wait.
    fn set_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }

    /// Whether the reads of a blocking stream work as `poll()` does: they
    /// are pending when nothing arrives within the time, and a signal ends
    /// them. `None` goes back to reads that wait with no limit. The reads
    /// of an async stream are pending while nothing has arrived.
    fn set_polling(&mut self, _wait: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

impl Stream for tokio::net::TcpStream {}
#[cfg(unix)]
impl Stream for tokio::net::UnixStream {}

/// A blocking socket of the standard library. Its reads and writes are
/// ready when they are first polled.
#[derive(Debug)]
pub(super) struct Blocking<S> {
    socket: S,
    polling: bool,
}

impl<S> Blocking<S> {
    pub fn new(socket: S) -> Self {
        Self {
            socket,
            polling: false,
        }
    }

    /// What `operation` on the socket gives. A socket whose timeout has
    /// passed reports `WouldBlock` on Unix, which TLS would take for a
    /// stream that wakes its reader later.
    fn perform<T>(
        &mut self,
        mut operation: impl FnMut(&mut S) -> io::Result<T>,
    ) -> Poll<io::Result<T>> {
        loop {
            return match operation(&mut self.socket) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted && !self.polling => continue,
                Err(e) if timed_out(&e) => {
                    if self.polling {
                        Poll::Pending
                    } else {
                        Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
                    }
                }
                outcome => Poll::Ready(outcome),
            };
        }
    }
}

/// A read or a write that waited past its timeout.
pub(super) fn timed_out(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

impl<S: io::Read + Unpin> AsyncRead for Blocking<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.perform(|socket| {
            let read = socket.read(buffer.initialize_unfilled())?;
            buffer.advance(read);
            Ok(())
        })
    }
}

impl<S: io::Write + Unpin> AsyncWrite for Blocking<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.perform(|socket| socket.write(bytes))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.perform(io::Write::flush)
    }

    /// The socket closes when it is dropped.
    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(context)
    }
}

/// [`Stream`] for a blocking socket type of the standard library.
macro_rules! impl_stream {
    ($socket:ty) => {
        impl Stream for Blocking<$socket> {
            fn set_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
                self.socket.set_read_timeout(timeout)?;
                self.socket.set_write_timeout(timeout)
            }

            fn set_polling(&mut self, wait: Option<Duration>) -> io::Result<()> {
                // A read timeout of zero is refused.
                self.socket.set_nonblocking(wait == Some(Duration::ZERO))?;
                self.socket
                    .set_read_timeout(wait.filter(|wait| !wait.is_zero()))?;
                self.polling = wait.is_some();
                Ok(())
            }
        }
    };
}

impl_stream!(std::net::TcpStream);
#[cfg(unix)]
impl_stream!(std::os::unix::net::UnixStream);
