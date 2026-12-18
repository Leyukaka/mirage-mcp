//! Connection cap and idle timeout in front of `axum::serve`.
//!
//! `axum::serve` accepts every connection the kernel hands it. The semaphore
//! is taken before the connection is served and released when the socket is
//! dropped. A connection that arrives with no permit is closed without an
//! HTTP response. The idle wrapper closes a socket that sends or receives
//! nothing for the configured duration.

use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::connect_info::Connected;
use axum::serve::{IncomingStream, Listener};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, Sleep};

use crate::config::Limits;

pub(crate) struct LimitedListener {
    inner: TcpListener,
    permits: Arc<Semaphore>,
    max_connections: usize,
    idle: Duration,
}

/// Peer address observed by the limited listener. A local type so the
/// `Connected` impl is allowed. The MCP adapter reads [`mirage_adapter_mcp::ObservedPeer`],
/// which the composition root copies from this value.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PeerAddr(pub SocketAddr);

impl Connected<IncomingStream<'_, LimitedListener>> for PeerAddr {
    fn connect_info(stream: IncomingStream<'_, LimitedListener>) -> Self {
        Self(*stream.remote_addr())
    }
}

impl LimitedListener {
    pub(crate) fn new(inner: TcpListener, limits: &Limits) -> Self {
        Self {
            inner,
            permits: Arc::new(Semaphore::new(limits.max_connections)),
            max_connections: limits.max_connections,
            idle: limits.idle_timeout,
        }
    }
}

impl Listener for LimitedListener {
    type Io = LimitedIo<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let (stream, addr) = match self.inner.accept().await {
                Ok(pair) => pair,
                Err(err) => {
                    if !is_connection_error(&err) {
                        tracing::error!(error = %err, "accept error");
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                    continue;
                }
            };
            match self.permits.clone().try_acquire_owned() {
                Ok(permit) => {
                    return (LimitedIo::new(stream, self.idle, permit), addr);
                }
                Err(_) => {
                    tracing::warn!(
                        max_connections = self.max_connections,
                        "connection limit reached; connection closed without a response"
                    );
                    drop(stream);
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

fn is_connection_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::ConnectionRefused | ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset
    )
}

pub(crate) struct LimitedIo<T> {
    inner: T,
    idle: Duration,
    deadline: Instant,
    sleep: Pin<Box<Sleep>>,
    _permit: OwnedSemaphorePermit,
}

impl<T: Unpin> LimitedIo<T> {
    fn new(inner: T, idle: Duration, permit: OwnedSemaphorePermit) -> Self {
        let deadline = Instant::now() + idle;
        Self {
            inner,
            idle,
            deadline,
            sleep: Box::pin(tokio::time::sleep(idle)),
            _permit: permit,
        }
    }

    fn note_activity(self: Pin<&mut Self>) {
        let this = self.get_mut();
        this.deadline = Instant::now() + this.idle;
        this.sleep.as_mut().reset(this.deadline);
    }

    fn poll_idle(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Option<io::Error> {
        let this = self.get_mut();
        if Instant::now() >= this.deadline || this.sleep.as_mut().poll(cx).is_ready() {
            Some(io::Error::new(ErrorKind::TimedOut, "idle timeout"))
        } else {
            None
        }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for LimitedIo<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if let Some(err) = self.as_mut().poll_idle(cx) {
            return Poll::Ready(Err(err));
        }
        match Pin::new(&mut self.as_mut().get_mut().inner).poll_read(cx, buf) {
            Poll::Ready(result) => {
                self.note_activity();
                Poll::Ready(result)
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for LimitedIo<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if let Some(err) = self.as_mut().poll_idle(cx) {
            return Poll::Ready(Err(err));
        }
        match Pin::new(&mut self.as_mut().get_mut().inner).poll_write(cx, buf) {
            Poll::Ready(result) => {
                self.note_activity();
                Poll::Ready(result)
            }
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some(err) = self.as_mut().poll_idle(cx) {
            return Poll::Ready(Err(err));
        }
        match Pin::new(&mut self.as_mut().get_mut().inner).poll_flush(cx) {
            Poll::Ready(result) => {
                self.note_activity();
                Poll::Ready(result)
            }
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.as_mut().get_mut().inner).poll_shutdown(cx)
    }
}
