//! The socket to the server, in both modes of a connection
//! ([`Mode`](crate::driver::mode::Mode)): a socket of the standard library
//! that blocks, or one of Tokio.
//!
//! Upstream: none

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// A stream to the server.
pub(super) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {
    /// Until when the reads and the writes of a blocking stream may wait
    /// (`None`: no limit). An async stream has no limit of its own: its
    /// caller stops to wait.
    fn set_deadline(&mut self, _deadline: Option<Instant>) -> io::Result<()> {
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

/// The time until `deadline`, or the error of a wait that is over.
pub(super) fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}

/// A socket type of the standard library.
pub(super) trait Socket {
    /// The longest a read or a write may wait.
    fn limit(&self, timeout: Option<Duration>) -> io::Result<()>;
}

/// A blocking socket of the standard library. Its reads and writes are
/// ready when they are first polled.
#[derive(Debug)]
pub(super) struct Blocking<S> {
    socket: S,
    polling: bool,
    deadline: Option<Instant>,
}

impl<S: Socket> Blocking<S> {
    pub fn new(socket: S) -> Self {
        Self {
            socket,
            polling: false,
            deadline: None,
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
            if let Some(deadline) = self.deadline
                && let Err(e) = remaining(deadline).and_then(|time| self.socket.limit(Some(time)))
            {
                return Poll::Ready(Err(e));
            }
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

impl<S: io::Read + Socket + Unpin> AsyncRead for Blocking<S> {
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

impl<S: io::Write + Socket + Unpin> AsyncWrite for Blocking<S> {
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
        impl Socket for $socket {
            fn limit(&self, timeout: Option<Duration>) -> io::Result<()> {
                self.set_read_timeout(timeout)?;
                self.set_write_timeout(timeout)
            }
        }

        impl Stream for Blocking<$socket> {
            fn set_deadline(&mut self, deadline: Option<Instant>) -> io::Result<()> {
                self.deadline = deadline;
                self.socket.limit(None)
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
