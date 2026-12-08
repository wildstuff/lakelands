//! The end of a connection of the HTTP door: the server says it has sent
//! all it will, then reads what the client still sends and drops it,
//! until the client ends its side or [`LINGER`] has passed, and only then
//! closes.
//!
//! A request is often answered before all of it is read: over its size,
//! for a key or a path the door refuses, at a line an ingest cannot take.
//! A socket closed with request bytes unread answers them with a reset.
//! A client that writes its whole request before it reads then fails at
//! the write and never sees the answer.
//!
//! The same wrapper ends a connection whose client stopped: a write that
//! has waited [`STALL`] for the client to take something, with nothing
//! read from it meanwhile, fails, the connection closes, and the server
//! says so in one line naming the peer. A client that reads, however
//! slowly, or whose request the server still reads, is not stopped; one
//! that still sends while the server reads nothing of it is.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::Sleep;

use crate::rest::KEEP_ALIVE;

/// How long a connection the server has finished with is still read,
/// before it is closed anyway.
const LINGER: Duration = KEEP_ALIVE;

/// How long a write waits for a client that takes nothing, with nothing
/// read from it, before the connection is closed: the keep-alive, the
/// longest an answer is silent, so a client that holds its answer to a
/// silence bound has already given up.
const STALL: Duration = KEEP_ALIVE;

/// A connection's stream, whose shutdown lingers.
pub(crate) struct Lingering<S> {
    stream: S,
    peer: SocketAddr,
    /// Set once the sending side is shut down: when the reading ends.
    until: Option<Pin<Box<Sleep>>>,
    /// Set while a write waits on the client: when it fails.
    stall: Option<Pin<Box<Sleep>>>,
    /// The client stalled and was let go.
    gone: bool,
}

impl<S> Lingering<S> {
    pub(crate) fn new(stream: S, peer: SocketAddr) -> Self {
        Lingering {
            stream,
            peer,
            until: None,
            stall: None,
            gone: false,
        }
    }

    /// What a write that could not go on answers: wait, until the client
    /// has taken nothing for [`STALL`], then the error that ends the
    /// connection.
    fn stalled<T>(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<T>> {
        if !self.gone {
            let stall = (self.stall).get_or_insert_with(|| Box::pin(tokio::time::sleep(STALL)));
            ready!(stall.as_mut().poll(cx));
            self.gone = true;
            eprintln!(
                "lakelands: closed the connection from {}: it took nothing for {} s",
                self.peer,
                STALL.as_secs()
            );
        }
        Poll::Ready(Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "the client took nothing",
        )))
    }

    /// What a write answers: what it did, the client taking it, or what
    /// waiting on the client comes to.
    fn went<T>(&mut self, cx: &mut Context<'_>, done: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        match done {
            Poll::Pending => self.stalled(cx),
            done => {
                self.stall = None;
                done
            }
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Lingering<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let done = Pin::new(&mut self.stream).poll_read(cx, buf);
        // A client the server still reads is not stalled, whatever it takes.
        if buf.filled().len() > before {
            self.stall = None;
        }
        done
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Lingering<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.gone {
            return this.stalled(cx);
        }
        let done = Pin::new(&mut this.stream).poll_write(cx, buf);
        this.went(cx, done)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.gone {
            return this.stalled(cx);
        }
        let done = Pin::new(&mut this.stream).poll_write_vectored(cx, bufs);
        this.went(cx, done)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.gone {
            return this.stalled(cx);
        }
        // A flush that is done took nothing of the client's: it leaves the
        // stall as it was.
        match Pin::new(&mut this.stream).poll_flush(cx) {
            Poll::Pending => this.stalled(cx),
            done => done,
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.until.is_none() {
            ready!(Pin::new(&mut this.stream).poll_shutdown(cx))?;
        }
        let until = (this.until).get_or_insert_with(|| Box::pin(tokio::time::sleep(LINGER)));
        let mut scratch = [0; 8 << 10];
        loop {
            if until.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Ok(()));
            }
            let mut buf = ReadBuf::new(&mut scratch);
            match ready!(Pin::new(&mut this.stream).poll_read(cx, &mut buf)) {
                Ok(()) if !buf.filled().is_empty() => {}
                // The client ended its side, or the connection broke:
                // there is nothing left to answer with a reset.
                _ => return Poll::Ready(Ok(())),
            }
        }
    }
}

#[cfg(test)]
mod tests;
