use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, BufStream, duplex};

use super::Lingering;

/// What is written and flushed through the wrapper reaches the other side,
/// past a stream that holds its bytes back until it is flushed.
#[tokio::test]
async fn writing_and_flushing_pass_through() {
    let (near, mut far) = duplex(64);
    let mut near = Lingering::new(BufStream::new(near));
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
        near
    )));
}

/// A shutdown ends as soon as the other side has ended its own: it does
/// not stay for the whole linger.
#[tokio::test]
async fn a_shutdown_ends_with_the_client() {
    let (near, mut far) = duplex(64);
    far.write_all(b"rest").await.unwrap();
    far.shutdown().await.unwrap();
    tokio::time::timeout(Duration::from_secs(1), Lingering::new(near).shutdown())
        .await
        .expect("closed at the client's end")
        .unwrap();
}
