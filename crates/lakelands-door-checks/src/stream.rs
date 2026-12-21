//! The two stream helpers a caller of `ingest` needs, without an async
//! runtime or a stream library: a stream over a list, and the next item
//! of a stream.

use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;
use lakelands_api::{Error, Result, SourceRecord, SourceStream};

/// A source stream that yields the records of a list, in order, and is
/// always ready.
pub fn of(records: Vec<SourceRecord>) -> SourceStream {
    Box::pin(Items(records.into_iter()))
}

/// A source stream that yields `records`, then says its source faulted.
pub fn faulting(records: Vec<SourceRecord>, fault: Error) -> SourceStream {
    let items = records.into_iter().map(Ok).chain([Err(fault)]);
    Box::pin(Items(items.collect::<Vec<_>>().into_iter()))
}

struct Items<T>(std::vec::IntoIter<T>);

impl<T> Unpin for Items<T> {}

impl Stream for Items<SourceRecord> {
    type Item = Result<SourceRecord>;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.0.next().map(Ok))
    }
}

impl Stream for Items<Result<SourceRecord>> {
    type Item = Result<SourceRecord>;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.0.next())
    }
}

/// The next item of a stream, or `None` at its end.
pub async fn next<S: Stream + Unpin + ?Sized>(s: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| Pin::new(&mut *s).poll_next(cx)).await
}

/// Every remaining item of a stream.
pub async fn collect<S: Stream + Unpin + ?Sized>(s: &mut S) -> Vec<S::Item> {
    let mut out = Vec::new();
    while let Some(item) = next(s).await {
        out.push(item);
    }
    out
}
