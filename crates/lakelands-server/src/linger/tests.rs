use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, BufStream, duplex};

use super::{Lingering, STALL};

const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1);

/// What is written and flushed through the wrapper reaches the other side,
/// past a stream that holds its bytes back until it is flushed.
#[tokio::test]
async fn writing_and_flushing_pass_through() {
    let (near, mut far) = duplex(64);
    let mut near = Lingering::new(BufStream::new(near), PEER);
    near.write_all(b"answer").await.unwrap();
    near.flush().await.unwrap();
    let mut got = [0; 6];
    tokio::time::timeout(Duration::from_secs(1), far.read_exact(&mut got))
        .await
        .expect("the bytes are sent")
        .unwrap();
    assert_eq!(&got, b"answer");
    let (near, _far) = duplex(64);
    assert!(tokio::io::AsyncWrite::is_write_vectored(&Lingering::new(
        near, PEER
    )));
    assert!(!tokio::io::AsyncWrite::is_write_vectored(&Lingering::new(
        Plain, PEER
    )));
}

/// A stream that writes one buffer at a time.
struct Plain;

impl tokio::io::AsyncRead for Plain {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl tokio::io::AsyncWrite for Plain {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// A shutdown ends as soon as the other side has ended its own: it does
/// not stay for the whole linger.
#[tokio::test]
async fn a_shutdown_ends_with_the_client() {
    let (near, mut far) = duplex(64);
    far.write_all(b"rest").await.unwrap();
    far.shutdown().await.unwrap();
    tokio::time::timeout(
        Duration::from_secs(1),
        Lingering::new(near, PEER).shutdown(),
    )
    .await
    .expect("closed at the client's end")
    .unwrap();
}

/// A write the client takes nothing of fails once [`STALL`] has passed,
/// and every write after it; one the client reads, however late inside
/// that time, goes on.
#[tokio::test(start_paused = true)]
async fn a_client_that_takes_nothing_is_let_go() {
    let (near, mut far) = duplex(8);
    let mut near = Lingering::new(near, PEER);
    near.write_all(b"12345678").await.unwrap();
    let late = tokio::spawn(async move {
        tokio::time::sleep(STALL - Duration::from_secs(1)).await;
        let mut got = [0; 8];
        far.read_exact(&mut got).await.unwrap();
        far
    });
    near.write_all(b"abcdefgh")
        .await
        .expect("taken inside the stall");
    let _far = late.await.unwrap();
    let started = tokio::time::Instant::now();
    let cut = near.write_all(b"ijklmnop").await.unwrap_err();
    assert_eq!(cut.kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(started.elapsed(), STALL);
    assert!(near.write_all(b"q").await.is_err(), "it stays let go");
}

/// A client the server still reads is not stalled while its answer waits.
#[tokio::test(start_paused = true)]
async fn a_client_that_sends_is_not_stalled() {
    let (near, mut far) = duplex(8);
    let (mut taken, mut near) = tokio::io::split(Lingering::new(near, PEER));
    near.write_all(b"12345678").await.unwrap();
    tokio::spawn(async move {
        let mut got = [0; 1];
        while taken.read(&mut got).await.is_ok_and(|n| n > 0) {}
    });
    let write = near.write_all(b"abcdefgh");
    let send = async {
        for _ in 0..3 {
            tokio::time::sleep(STALL - Duration::from_secs(1)).await;
            far.write_all(b"x").await.unwrap();
        }
        let mut got = [0; 16];
        far.read_exact(&mut got).await.unwrap();
        std::future::pending::<()>().await;
    };
    tokio::select! {
        written = write => written.expect("the answer goes on"),
        () = send => panic!("the answer was not written"),
    }
}

/// A flush the client takes nothing of fails once [`STALL`] has passed,
/// as a write does: an answer held in a buffer above the connection is
/// not a way around it.
#[tokio::test(start_paused = true)]
async fn a_flush_the_client_takes_nothing_of_is_let_go() {
    let (near, _far) = duplex(8);
    let mut near = Lingering::new(BufStream::new(near), PEER);
    near.write_all(b"more than the connection holds")
        .await
        .expect("the buffer takes it");
    let started = tokio::time::Instant::now();
    let cut = near.flush().await.unwrap_err();
    assert_eq!(cut.kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(started.elapsed(), STALL);
    assert!(near.flush().await.is_err(), "it stays let go");
}

/// A server that keeps asking a silent client for more does not keep it:
/// only bytes read reset the stall, not a read that finds nothing.
#[tokio::test(start_paused = true)]
async fn a_read_that_finds_nothing_does_not_hold_the_client() {
    let (near, _far) = duplex(8);
    let (mut taken, mut near) = tokio::io::split(Lingering::new(near, PEER));
    near.write_all(b"12345678").await.unwrap();
    tokio::spawn(async move {
        let mut got = [0; 1];
        loop {
            let _ = tokio::time::timeout(Duration::from_secs(1), taken.read(&mut got)).await;
        }
    });
    let started = tokio::time::Instant::now();
    tokio::select! {
        cut = near.write_all(b"abcdefgh") => {
            assert_eq!(cut.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        }
        () = tokio::time::sleep(STALL * 2) => panic!("the silent client was kept"),
    }
    assert_eq!(started.elapsed(), STALL);
}
