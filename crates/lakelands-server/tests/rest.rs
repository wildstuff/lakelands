//! REST over the same catalog, as recorded transcripts on the store
//! over both engines, and the change feed as server-sent events.
//!
//! `tests/transcripts/rest.txt` holds requests (`>`: the request line,
//! then headers, then body lines) and the answers expected (`<`: the
//! status, the pinned headers, then the body, one line per NDJSON line).
//! Proposal ids and schema hashes are the log format's own values, and
//! are compared as they are. A migration
//! report's id and a page cursor are opaque and minted differently, so
//! the last ones answered are shown as `{report_id}` and `{cursor}`, and
//! a request may name them so; the last proposal answered may be named
//! as `{proposal}` in a request. A request without a `content-type`
//! line is sent as `application/json`; `content-type: (none)` sends its
//! body with no `Content-Type` at all.
//!
//! The lake here commits ingests in windows of one record, so window
//! boundaries are in the transcript, and declares one verb whose executor
//! no host binds. The wire shows one `Committed` line per window whatever
//! it holds; how a window fills is the store's, held in process by the
//! suite. A window of one closes at its record, so the transcript does not
//! depend on how fast a body's next line arrives (lakelands#807).

mod common;

use common::{BACKENDS, Backend, check, path};

use std::fmt::Write as _;
use std::net::SocketAddr;
use std::sync::Arc;

use lakelands_api::event::EventBody;
use lakelands_api::id::Position;
use lakelands_api::location::Limits;
use lakelands_api::ontology::{Risk, VerbDecl, VerbEffect};
use lakelands_api::seam::FeedFilter;
use lakelands_api::write::{Declaration, WriteOpts};
use lakelands_api::{LakeStore, WriteContext};
use lakelands_server::{Bounds, HttpConfig, Limit, serve_http};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

/// A wait for an answer that should come: past it, a hang is a failure.
/// It orders nothing, and a loaded machine may take seconds to schedule
/// the server, so it is the load driver's WAIT (lakelands#158).
const WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The headers a transcript pins.
const PINNED: [&str; 5] = [
    "allow:",
    "content-type:",
    "etag:",
    "lakelands-position:",
    "cache-control:",
];

/// The fixture lake as REST serves it here: ingest windows of one
/// record, and an external verb `notify` with no executor bound.
async fn rest_lake(backend: Backend) -> Arc<dyn LakeStore> {
    let limits = Limits {
        commit_window_events: 1,
        ..Limits::default()
    };
    let store = common::lake_with(backend, limits).await;
    store
        .catalog(WriteContext::default())
        .declare(
            &common::owner(),
            Declaration::Verb(VerbDecl {
                name: "notify".into(),
                on: "invoice".into(),
                scope: Default::default(),
                payload: Vec::new(),
                risk: Risk::Low,
                preconditions: Vec::new(),
                requires: None,
                effect: VerbEffect::External {
                    executor: "mailer".into(),
                },
                description: None,
                granted: false,
            }),
        )
        .await
        .expect("the owner declares the verb");
    store
}

async fn serve(store: Arc<dyn LakeStore>) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    serve_pausing(store, (20, 25)).await
}

/// [`serve`], a caught-up feed waiting at most `feed_poll_millis`.
async fn serve_pausing(
    store: Arc<dyn LakeStore>,
    feed: (u64, u64),
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    serve_bounded(store, feed, Bounds::default()).await
}

/// [`serve_pausing`] with these bounds.
async fn serve_bounded(
    store: Arc<dyn LakeStore>,
    (feed_poll_millis, feed_floor_millis): (u64, u64),
    bounds: Bounds,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let open = Arc::new(
        move |_: &lakelands_api::LakeId| -> lakelands_api::Result<Arc<dyn LakeStore>> {
            Ok(store.clone())
        },
    );
    let config = HttpConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: vec!["http://localhost:3000".into()],
        session_idle_secs: 1800,
        feed_poll_millis,
        feed_floor_millis,
        workers: None,
        metrics: None,
        hosts: Vec::new(),
        bounds,
    };
    let server = serve_http(config, common::resolver(), open).await.unwrap();
    let addr = server.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = server.run().await;
    });
    (addr, task)
}

/// The request a transcript block states, as bytes.
fn request(addr: SocketAddr, block: &[&str]) -> Vec<u8> {
    let (start, rest) = block.split_first().unwrap();
    let mut head = format!("{start} HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n");
    let mut body = Vec::new();
    let mut typed = false;
    for l in rest {
        match l.split_once(": ") {
            Some((name, _))
                if body.is_empty()
                    && !name.is_empty()
                    && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') =>
            {
                typed |= name == "content-type";
                // `content-type: (none)` sends a body with no media type.
                if *l != "content-type: (none)" {
                    write!(head, "{l}\r\n").unwrap();
                }
            }
            _ => body.push(*l),
        }
    }
    let body = match body.len() {
        0 => String::new(),
        1 => body[0].to_owned(),
        _ => body.join("\n") + "\n",
    };
    if !body.is_empty() && !typed {
        head.push_str("content-type: application/json\r\n");
    }
    if !body.is_empty() {
        write!(head, "content-length: {}\r\n", body.len()).unwrap();
    }
    format!("{head}\r\n{body}").into_bytes()
}

/// A chunked body, joined, as far as it has arrived.
fn dechunk(mut raw: &str) -> String {
    let mut out = String::new();
    while let Some((size, rest)) = raw.split_once("\r\n") {
        let n = usize::from_str_radix(size.trim(), 16).unwrap();
        if n == 0 || rest.len() < n + 2 {
            break;
        }
        out.push_str(&rest[..n]);
        raw = &rest[n + 2..];
    }
    out
}

/// Send one request; answer the status, the pinned headers and the body.
/// An event stream never ends by itself: it is read until the comment
/// that says it caught up.
async fn exchange(addr: SocketAddr, block: &[&str]) -> (String, Vec<String>, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(&request(addr, block)).await.unwrap();
    let mut bytes = Vec::new();
    let mut buf = [0u8; 4096];
    let raw = loop {
        let n = tokio::time::timeout(WAIT, stream.read(&mut buf))
            .await
            .expect("an answer within the wait")
            .unwrap();
        let raw = String::from_utf8_lossy(&bytes).into_owned();
        if n == 0 {
            break raw;
        }
        bytes.extend_from_slice(&buf[..n]);
        let raw = String::from_utf8_lossy(&bytes).into_owned();
        if let Some((head, body)) = raw.split_once("\r\n\r\n")
            && head
                .to_ascii_lowercase()
                .contains("content-type: text/event-stream")
            && dechunk(body)
                .split("\n\n")
                .any(|e| e.starts_with(": next "))
        {
            break raw;
        }
    };
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    let mut lines = head.lines();
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().to_owned();
    let headers: Vec<String> = lines
        .map(|h| match h.split_once(':') {
            Some((name, value)) => format!("{}:{value}", name.to_ascii_lowercase()),
            None => h.to_owned(),
        })
        .collect();
    let body = if headers.iter().any(|h| h == "transfer-encoding: chunked") {
        dechunk(body)
    } else {
        body.to_owned()
    };
    let mut pinned: Vec<String> = headers
        .into_iter()
        .filter(|h| PINNED.iter().any(|p| h.starts_with(p)))
        .collect();
    pinned.sort();
    (status, pinned, body)
}

#[tokio::test]
async fn rest_answers_byte_for_byte() {
    for backend in BACKENDS {
        rest_answers_byte_for_byte_on(backend).await;
    }
}

/// The string value of the first `"member":"…"` in a text.
fn member<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("\"{name}\":\""))? + name.len() + 4;
    let len = text[start..].find('"')?;
    Some(&text[start..start + len])
}

async fn rest_answers_byte_for_byte_on(backend: Backend) {
    let file = std::fs::read_to_string(path("rest.txt")).unwrap();
    let requests_only = !file.lines().any(|l| l.starts_with("< "));
    let (addr, task) = serve(rest_lake(backend).await).await;
    let mut recorded = String::new();
    let mut block: Vec<String> = Vec::new();
    // Opaque values answered so far, newest last: (member, shown as,
    // values). A request names the newest; an answer shows every one.
    let mut proposal = String::new();
    let mut opaque: Vec<(&str, &str, Vec<String>)> = vec![
        ("report_id", "{report_id}", Vec::new()),
        ("next_cursor", "{cursor}", Vec::new()),
    ];
    let mut lines = file.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(req) = line.strip_prefix("> ") {
            let mut req = req.replace("{proposal}", &proposal);
            for (_, shown, values) in &opaque {
                if let Some(v) = values.last() {
                    req = req.replace(shown, v);
                }
            }
            block.push(req);
            writeln!(recorded, "{line}").unwrap();
            if lines.peek().is_some_and(|n| n.starts_with("> ")) {
                continue;
            }
            let block_: Vec<&str> = block.iter().map(String::as_str).collect();
            let (status, headers, body) = exchange(addr, &block_).await;
            block.clear();
            if let Some(p) = member(&body, "proposal") {
                proposal = p.to_owned();
            }
            for (name, _, values) in &mut opaque {
                if let Some(v) = member(&body, name) {
                    values.push(v.to_owned());
                }
            }
            writeln!(recorded, "< {status}").unwrap();
            for h in headers {
                writeln!(recorded, "< {h}").unwrap();
            }
            let mut body = body;
            for (_, shown, values) in &opaque {
                for v in values {
                    body = body.replace(v.as_str(), shown);
                }
            }
            for l in body.lines() {
                writeln!(recorded, "< {l}").unwrap();
            }
        } else if !line.starts_with("< ") {
            writeln!(recorded, "{line}").unwrap();
        }
    }
    task.abort();
    check(backend, "rest.txt", requests_only, recorded, file);
}

/// One server-sent event: its id, its kind, its data, and its bytes.
type Sse = (u64, String, serde_json::Value, String);

/// A reader of one open event stream.
struct Events {
    reader: BufReader<TcpStream>,
    pending: String,
}

impl Events {
    /// Open the feed; answer the status, the head of the reply, and the
    /// stream when it opened.
    async fn open(addr: SocketAddr, block: &[&str]) -> (String, String, Option<Events>) {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(&request(addr, block)).await.unwrap();
        let mut reader = BufReader::new(stream);
        let mut head = String::new();
        loop {
            let mut l = String::new();
            reader.read_line(&mut l).await.unwrap();
            if l == "\r\n" {
                break;
            }
            head.push_str(&l.to_ascii_lowercase());
        }
        let status = head.split(' ').nth(1).unwrap().to_owned();
        let events = (status == "200").then(|| Events {
            reader,
            pending: String::new(),
        });
        (status, head, events)
    }

    /// The next frame as sent, an event or a comment.
    async fn frame(&mut self) -> String {
        loop {
            if let Some(i) = self.pending.find("\n\n") {
                return self.pending.drain(..i + 2).collect();
            }
            let mut size = String::new();
            self.reader.read_line(&mut size).await.unwrap();
            let n = usize::from_str_radix(size.trim(), 16).unwrap();
            assert!(n > 0, "the feed ended");
            let mut chunk = vec![0; n + 2];
            self.reader.read_exact(&mut chunk).await.unwrap();
            self.pending
                .push_str(std::str::from_utf8(&chunk[..n]).unwrap());
        }
    }

    /// The next event, skipping comments.
    async fn next(&mut self) -> Sse {
        loop {
            if let Some(i) = self.pending.find("\n\n") {
                let event: String = self.pending.drain(..i + 2).collect();
                let (mut id, mut kind, mut data) = (None, String::new(), None);
                for l in event.lines() {
                    if let Some(v) = l.strip_prefix("id: ") {
                        id = v.parse().ok();
                    } else if let Some(v) = l.strip_prefix("event: ") {
                        kind = v.to_owned();
                    } else if let Some(v) = l.strip_prefix("data: ") {
                        data = serde_json::from_str(v).ok();
                    }
                }
                if let (Some(id), Some(data)) = (id, data) {
                    return (id, kind, data, event);
                }
                continue;
            }
            // One chunk: its size, its bytes, its line end.
            let mut size = String::new();
            self.reader.read_line(&mut size).await.unwrap();
            let n = usize::from_str_radix(size.trim(), 16).unwrap();
            assert!(n > 0, "the feed ended");
            let mut chunk = vec![0; n + 2];
            self.reader.read_exact(&mut chunk).await.unwrap();
            self.pending
                .push_str(std::str::from_utf8(&chunk[..n]).unwrap());
        }
    }
}

/// The feed sends the log from a position, waits at the head for what is
/// written next, and resumes after `Last-Event-ID`. It is judged as the
/// principal that opens it.
#[tokio::test]
async fn the_feed_streams_the_log_and_resumes() {
    for backend in BACKENDS {
        the_feed_streams_the_log_and_resumes_on(backend).await;
    }
}

async fn the_feed_streams_the_log_and_resumes_on(backend: Backend) {
    let store = common::lake_on(backend).await;
    let head = store.head().await.unwrap().0;
    let (addr, task) = serve(store.clone()).await;

    // The clerk's stream sends what the lake's own feed answers it, and
    // passes over the rest.
    let clerk = lakelands_door_checks::checks::Cast::of(store.lake()).clerk;
    let theirs = store
        .feed()
        .poll(&clerk, Position(0), &FeedFilter::default(), 1000)
        .await
        .unwrap();
    assert!(
        (theirs.events.len() as u64) < head + 1,
        "{backend:?}: the clerk is narrowed"
    );
    let (status, _, events) = Events::open(
        addr,
        &[
            "GET /lakes/finance/feed?from=0",
            "authorization: Bearer k-clerk",
        ],
    )
    .await;
    assert_eq!(status, "200", "{backend:?}");
    let mut events = events.unwrap();
    for e in &theirs.events {
        let (id, _, data, _) = events.next().await;
        assert_eq!((id, data), (e.position.0, serde_json::to_value(e).unwrap()));
    }

    let (status, reply, events) = Events::open(
        addr,
        &[
            "GET /lakes/finance/feed?from=0",
            "authorization: Bearer k-owner",
        ],
    )
    .await;
    assert_eq!(status, "200", "{backend:?}");
    assert!(reply.contains("content-type: text/event-stream"), "{reply}");
    assert!(
        reply.contains(&format!("lakelands-position: {head}")),
        "{reply}"
    );
    let mut events = events.unwrap();
    // Each event's bytes: its position, the end of its append, its kind,
    // and the event as the lake's own feed holds it, as JSON.
    let log = store
        .feed()
        .poll(
            &lakelands_api::Principal::store(store.lake()),
            Position(0),
            &FeedFilter::default(),
            1000,
        )
        .await
        .unwrap();
    let mut seen = Vec::new();
    while seen.last() != Some(&head) {
        let (id, _, _, raw) = events.next().await;
        let e = &log.events[id as usize];
        let expected = format!(
            "id: {id}\n: append {}\nevent: {}\ndata: {}\n\n",
            log.append_of(e.position).unwrap().0,
            e.body.kind(),
            serde_json::to_value(e).unwrap()
        );
        assert_eq!(raw, expected, "{backend:?}: event {id}, byte for byte");
        seen.push(id);
    }
    assert_eq!(
        seen,
        (0..=head).collect::<Vec<_>>(),
        "{backend:?}: in order, none missed"
    );

    // At the head, the stream waits for the next write.
    let c = store.catalog(WriteContext::default());
    c.upsert(
        &common::owner(),
        &"invoice".into(),
        &"INV-1".into(),
        lakelands_door_checks::checks::patch(&[("status", json!("held"))]),
        WriteOpts::default(),
    )
    .await
    .unwrap();
    let (id, kind, data, _) = events.next().await;
    assert!(id > head, "{backend:?}");
    assert_eq!(
        data["body"]["kind"],
        json!(kind),
        "{backend:?}: the event is its kind"
    );
    assert_eq!(data["body"]["key"], json!("INV-1"), "{backend:?}: {data}");
    drop(events);

    // A reconnecting client names the last id it received.
    let (status, _, events) = Events::open(
        addr,
        &[
            "GET /lakes/finance/feed?from=0",
            "authorization: Bearer k-owner",
            &format!("last-event-id: {head}"),
        ],
    )
    .await;
    assert_eq!(status, "200");
    let (next, _, _, _) = events.unwrap().next().await;
    assert_eq!(
        next,
        head + 1,
        "{backend:?}: resumed after the last id, not from `from`"
    );

    task.abort();
}

/// A narrowed reader's open stream waits at the head as that reader: the
/// write it may read reaches it at once (the poll pause is a minute, so
/// only the wait can wake it), the write it may not read is passed over,
/// and the ids it sends are the positions its own feed reads.
#[tokio::test]
async fn a_narrowed_stream_follows_the_head_as_its_reader() {
    let store = common::lake_on(Backend::Memory).await;
    let (addr, task) = serve_pausing(store.clone(), (60_000, 0)).await;
    let head = store.head().await.unwrap();
    let (status, _, events) = Events::open(
        addr,
        &[
            "GET /lakes/finance/feed?from=0",
            "authorization: Bearer k-clerk",
        ],
    )
    .await;
    assert_eq!(status, "200");
    let mut events = events.unwrap();
    let c = store.catalog(WriteContext::default());
    let upsert = |field: &'static str, value: &'static str| {
        let c = &c;
        async move {
            c.upsert(
                &common::owner(),
                &"invoice".into(),
                &"INV-1".into(),
                lakelands_door_checks::checks::patch(&[(field, json!(value))]),
                WriteOpts::default(),
            )
            .await
            .unwrap();
        }
    };
    // The history first, to the head; then the head is waited at.
    let wait = std::time::Duration::from_secs(20);
    let mut last = 0;
    while last < head.0 {
        match tokio::time::timeout(wait, events.next()).await {
            Ok((id, ..)) => last = id,
            Err(_) => break,
        }
    }
    upsert("status", "held").await;
    let (readable, ..) = tokio::time::timeout(wait, events.next())
        .await
        .expect("the write it may read wakes the stream");
    // A verb nobody granted is not the clerk's to see.
    let verb = VerbDecl {
        name: "settle".into(),
        on: "invoice".into(),
        scope: Default::default(),
        payload: Vec::new(),
        risk: Risk::Low,
        preconditions: Vec::new(),
        requires: None,
        effect: VerbEffect::External {
            executor: "mailer".into(),
        },
        description: None,
        granted: false,
    };
    c.declare(&common::owner(), Declaration::Verb(verb))
        .await
        .unwrap();
    // Nor is a write of a field the clerk is not shown.
    upsert("secret", "MARK").await;
    let hidden = store.head().await.unwrap().0;
    upsert("status", "paid").await;
    let (after, _, data, _) = tokio::time::timeout(wait, events.next())
        .await
        .expect("the write after the one passed over is sent");
    assert!(readable > last.min(head.0), "the first is past the history");
    assert!(
        after > hidden,
        "the write it may not read is passed over: {after} after {hidden}"
    );
    assert_eq!(data["body"]["key"], json!("INV-1"));
    let clerk = lakelands_door_checks::checks::Cast::of(store.lake()).clerk;
    let theirs = store
        .feed()
        .poll(&clerk, Position(readable), &FeedFilter::default(), 1000)
        .await
        .unwrap();
    let ids: Vec<u64> = theirs.events.iter().map(|e| e.position.0).collect();
    assert_eq!(ids, vec![readable, after], "what its own feed reads for it");
    task.abort();
}

/// The frames a solo read of `filter` from `at` would send, and the
/// `next` it would tell at the head (lakelands#1113).
async fn solo_frames(
    store: &dyn LakeStore,
    filter: &FeedFilter,
    mut at: Position,
) -> (Vec<String>, u64) {
    let (feed, mut frames) = (store.feed(), Vec::new());
    loop {
        let b = feed
            .poll(
                &lakelands_api::Principal::store(store.lake()),
                at,
                filter,
                256,
            )
            .await
            .unwrap();
        for e in &b.events {
            let data = serde_json::to_value(e).unwrap();
            frames.push(format!(
                "id: {}\n: append {}\nevent: {}\ndata: {data}\n\n",
                e.position.0,
                b.append_of(e.position).unwrap().0,
                e.body.kind()
            ));
        }
        let caught_up = b.next > b.head || b.next == at;
        at = b.next;
        if caught_up {
            return (frames, at.0);
        }
    }
}

/// The event frames a stream sends until it tells `: next {next}`.
async fn stream_frames(events: &mut Events, next: u64) -> Vec<String> {
    let mut frames = Vec::new();
    loop {
        let f = tokio::time::timeout(std::time::Duration::from_secs(20), events.frame())
            .await
            .expect("the stream reaches the head");
        if f == format!(": next {next}\n\n") {
            return frames;
        }
        if !f.starts_with(':') {
            frames.push(f);
        }
    }
}

#[tokio::test]
async fn a_feed_stream_sends_what_a_solo_read_of_its_filter_sends() {
    let store = common::lake_on(Backend::Sqlite).await;
    let (addr, task) = serve(store.clone()).await;
    let c = store.catalog(WriteContext::default());
    let write = async |ty: &str, key: &str, i: usize| {
        let patch = match ty {
            "invoice" => {
                lakelands_door_checks::checks::patch(&[("status", json!(format!("s{i}")))])
            }
            _ => lakelands_door_checks::checks::patch(&[("name", json!(format!("n{i}")))]),
        };
        c.upsert(
            &common::owner(),
            &ty.into(),
            &key.into(),
            patch,
            WriteOpts::default(),
        )
        .await
        .unwrap();
    };
    for i in 0..12 {
        write(
            ["invoice", "partner"][i % 2],
            ["INV-1", "INV-2", "P-1"][i % 3],
            i,
        )
        .await;
    }
    for (query, filter) in [
        ("", FeedFilter::default()),
        (
            "&kinds=record_upserted",
            FeedFilter {
                kinds: vec!["record_upserted".into()],
                ..Default::default()
            },
        ),
        (
            "&types=invoice",
            FeedFilter {
                types: vec!["invoice".into()],
                ..Default::default()
            },
        ),
        (
            "&key=INV-1",
            FeedFilter {
                keys: vec!["INV-1".into()],
                ..Default::default()
            },
        ),
        (
            "&types=partner&key=P-1",
            FeedFilter {
                types: vec!["partner".into()],
                keys: vec!["P-1".into()],
                ..Default::default()
            },
        ),
    ] {
        let get = format!("GET /lakes/finance/feed?from=0{query}");
        let (_, _, events) = Events::open(addr, &[&get, "authorization: Bearer k-owner"]).await;
        let mut events = events.unwrap();
        // The backlog, read alone.
        let (solo, next) = solo_frames(store.as_ref(), &filter, Position(0)).await;
        assert_eq!(
            stream_frames(&mut events, next).await,
            solo,
            "{query}: the backlog"
        );
        // What is written once it follows the hub.
        for i in 12..24 {
            write(
                ["invoice", "partner"][i % 2],
                ["INV-1", "INV-2", "P-1"][i % 3],
                i,
            )
            .await;
        }
        let (solo, last) = solo_frames(store.as_ref(), &filter, Position(next)).await;
        assert_eq!(
            stream_frames(&mut events, last).await,
            solo,
            "{query}: through the hub"
        );
    }
    task.abort();
}

/// `aggregate` reaches find as the JSON its tool takes, and the store
/// aggregates, on both engines.
#[tokio::test]
async fn find_aggregates_on_the_store() {
    for backend in BACKENDS {
        let (addr, task) = serve(rest_lake(backend).await).await;
        let (status, _, body) = exchange(
            addr,
            &[
                "GET /lakes/finance/types/invoice/records?aggregate=%7B%22measures%22%3A%5B%7B%22name%22%3A%22n%22%2C%22func%22%3A%22count%22%7D%5D%7D",
                "authorization: Bearer k-clerk",
            ],
        )
        .await;
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(status, "200", "{backend:?}: {body}");
        assert_eq!(v["data"]["shape"], "groups", "{body}");
        assert_eq!(v["data"]["rows"][0]["values"]["n"], json!("1"), "{body}");
        task.abort();
    }
}

/// A JSON body over the server's limit of 4 MiB is refused as too large
/// (413) before any of it reaches a door, and the lake is unchanged.
#[tokio::test]
async fn a_body_over_four_mebibytes_is_413() {
    let store = rest_lake(Backend::Memory).await;
    let head = store.head().await.unwrap();
    let (addr, task) = serve(store.clone()).await;
    let note = "x".repeat(4 << 20);
    let body = format!("{{\"note\":\"{note}\"}}");
    let (status, pinned, answer) = exchange(
        addr,
        &[
            "PUT /lakes/finance/types/invoice/records/INV-1",
            "authorization: Bearer k-owner",
            "content-type: application/json",
            &body,
        ],
    )
    .await;
    task.abort();
    assert_eq!(status, "413", "{answer}");
    let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(
        (&answer["error"], &answer["reason"]["refusal"]),
        (&json!("refused"), &json!("invalid")),
        "{answer}"
    );
    assert!(
        pinned.contains(&format!("lakelands-position: {}", head.0)),
        "{pinned:?}"
    );
    assert_eq!(store.head().await.unwrap(), head, "nothing was written");
}

/// POST one NDJSON line of `len` bytes (a record padded with spaces)
/// and its line feed as an ingest, in chunks of `chunk` bytes, each
/// written on its own, so the line feed comes in the last one; answer
/// the lines of the answer.
async fn ingest_one_line(addr: SocketAddr, len: usize, chunk: usize) -> Vec<serde_json::Value> {
    let record = r#"{"type":"invoice","key":"INV-L","fields":{"amount":"1.00"}}"#;
    let mut body = format!("{record}{}", " ".repeat(len - record.len())).into_bytes();
    body.push(b'\n');
    let (mut reader, mut stream) = TcpStream::connect(addr).await.unwrap().into_split();
    // The answer is read as it comes, while the body is still being sent:
    // a server that refuses and closes with request bytes unread may be
    // answered by a reset (macOS does), and the reset ends the reading.
    // A reset after the answer's last chunk is its end; before it, a
    // failure.
    let answer = tokio::spawn(async move {
        let mut raw = Vec::new();
        let mut buf = [0u8; 64 << 10];
        let complete = |raw: &[u8]| {
            String::from_utf8_lossy(raw)
                .split_once("\r\n\r\n")
                .is_some_and(|(_, body)| body.ends_with("0\r\n\r\n"))
        };
        loop {
            match reader.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    if complete(&raw) {
                        break;
                    }
                }
                Err(_) if complete(&raw) => break,
                Err(e) => panic!(
                    "the answer broke off: {e}: {:?}",
                    String::from_utf8_lossy(&raw)
                ),
            }
        }
        raw
    });
    let head = format!(
        "POST /lakes/finance/ingest/bank HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         authorization: Bearer k-owner\r\ncontent-type: application/x-ndjson\r\n\
         transfer-encoding: chunked\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    for part in body.chunks(chunk) {
        let mut framed = format!("{:x}\r\n", part.len()).into_bytes();
        framed.extend_from_slice(part);
        framed.extend_from_slice(b"\r\n");
        // The server may stop reading once it refuses; the answer says so.
        if answer.is_finished() || stream.write_all(&framed).await.is_err() {
            break;
        }
        if stream.flush().await.is_err() {
            break;
        }
    }
    let _ = stream.write_all(b"0\r\n\r\n").await;
    let raw = tokio::time::timeout(std::time::Duration::from_secs(30), answer)
        .await
        .expect("an answer within thirty seconds")
        .unwrap();
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    dechunk(body)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// An ingest whose body breaks off is refused at the line it broke off
/// in, the one after the last it read whole.
#[tokio::test]
async fn an_ingest_body_that_breaks_off_names_its_line() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let line = "{\"type\":\"invoice\",\"key\":\"INV-C\",\"fields\":{\"amount\":\"1.00\"}}\n";
    let request = format!(
        "POST /lakes/finance/ingest/bank HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         authorization: Bearer k-owner\r\ncontent-type: application/x-ndjson\r\n\
         transfer-encoding: chunked\r\n\r\n{:x}\r\n{line}\r\nno chunk size\r\n",
        line.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        stream.read_to_end(&mut raw),
    )
    .await
    .expect("an answer within thirty seconds")
    .unwrap();
    task.abort();
    let raw = String::from_utf8_lossy(&raw);
    assert!(raw.contains("body_cut_off"), "{raw}");
    assert!(raw.contains("line 2"), "{raw}");
}

/// A record an ingest refuses with a case is named, and its remedy says
/// where to resume the stream.
#[tokio::test]
async fn an_ingest_refused_at_a_record_says_where_to_resume() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let line = "{\"type\":\"invoice\",\"key\":\"INV-C\",\"fields\":{\"no_such\":\"1.00\"}}\n";
    let request = format!(
        "POST /lakes/finance/ingest/bank HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         authorization: Bearer k-owner\r\ncontent-type: application/x-ndjson\r\n\
         content-length: {}\r\n\r\n{line}",
        line.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        stream.read_to_end(&mut raw),
    )
    .await
    .expect("an answer within thirty seconds")
    .unwrap();
    task.abort();
    let raw = String::from_utf8_lossy(&raw);
    assert!(raw.contains("INV-C"), "{raw}");
    assert!(
        raw.contains("then send the stream again from record 0"),
        "{raw}"
    );
}

/// An ingest line is at most 4 MiB, to the byte, however the body is cut:
/// a line one byte over, whose line feed arrives in the same read as its
/// last byte, is refused as a line twice the cap is, and nothing of it
/// is committed (lakelands#135).
#[tokio::test]
async fn an_ingest_line_over_four_mebibytes_is_refused_to_the_byte() {
    const CAP: usize = 4 << 20;
    const CHUNK: usize = 64 << 10;
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;

    let taken = ingest_one_line(addr, CAP, CHUNK).await;
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0]["records"], json!(1), "a line of 4 MiB is taken");

    let head = store.head().await.unwrap();
    let over = ingest_one_line(addr, CAP + 1, CHUNK).await;
    let twice = ingest_one_line(addr, 2 * CAP, CHUNK).await;
    task.abort();
    assert_eq!(twice.len(), 1, "{twice:?}");
    assert_eq!(
        (&twice[0]["error"], &twice[0]["reason"]["refusal"]),
        (&json!("refused"), &json!("invalid")),
        "{twice:?}"
    );
    assert_eq!(over, twice, "one byte over is refused as twice the cap is");
    assert_eq!(store.head().await.unwrap(), head, "nothing was committed");
}

/// A refused ingest is answered while the body is still arriving: after
/// the refusing line the server reads the rest of the body and drops it,
/// so a client that keeps sending, many times the line cap, finishes
/// sending and reads the whole answer, where a close with the body unread
/// would answer it with a reset (lakelands#156).
#[tokio::test]
async fn a_refused_ingest_is_answered_while_the_body_keeps_arriving() {
    const REST: usize = 32 << 20;
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let head = store.head().await.unwrap();

    let refusing = b"not a record\n";
    let filler = [b' '; 64 << 10];
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!(
        "POST /lakes/finance/ingest/bank HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         authorization: Bearer k-owner\r\ncontent-type: application/x-ndjson\r\n\
         content-length: {}\r\n\r\n",
        refusing.len() + REST
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    stream.write_all(refusing).await.unwrap();
    // No pause for the answer: the whole body goes out, then the answer
    // is read to its end.
    for _ in 0..REST / filler.len() {
        stream
            .write_all(&filler)
            .await
            .expect("the server reads the body to its end");
    }
    let mut raw = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        stream.read_to_end(&mut raw),
    )
    .await
    .expect("an answer within thirty seconds")
    .expect("the answer is read to its end, without a reset");
    task.abort();
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let (status, body) = raw.split_once("\r\n\r\n").unwrap();
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    let answer: Vec<serde_json::Value> = dechunk(body)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(answer.len(), 1, "{answer:?}");
    assert_eq!(
        (&answer[0]["error"], &answer[0]["reason"]["refusal"]),
        (&json!("refused"), &json!("invalid")),
        "{answer:?}"
    );
    assert_eq!(store.head().await.unwrap(), head, "nothing was committed");
}

/// An ingest that ends before its body does, with more of its answer than
/// the socket holds still to write, takes the rest of the body beside the
/// answer: a client that writes everything first is not left writing while
/// the server writes (lakelands#1897). The answer is made that large by a
/// commit refused for a type whose 4 MB name the refusal repeats.
#[tokio::test]
async fn an_ingest_ended_early_takes_the_body_beside_its_answer() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store).await;
    let name = "x".repeat(4_000_000);
    let mut body = format!("{{\"type\":\"{name}\",\"key\":\"K\",\"fields\":{{}}}}\n").into_bytes();
    body.resize(body.len() + (32 << 20), b' ');
    let mut sent = format!(
        "POST /lakes/finance/ingest/bank HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         authorization: Bearer k-owner\r\ncontent-type: application/x-ndjson\r\n\
         content-length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    sent.append(&mut body);

    let mut stream = TcpStream::connect(addr).await.unwrap();
    tokio::time::timeout(WAIT, stream.write_all(&sent))
        .await
        .expect("the body is taken while the answer waits to be read")
        .expect("the body is written");
    let mut raw = Vec::new();
    tokio::time::timeout(WAIT, stream.read_to_end(&mut raw))
        .await
        .expect("an answer within the wait")
        .expect("the answer is read");
    task.abort();
    assert!(raw.len() > name.len(), "the answer repeats the name");
    let raw = String::from_utf8_lossy(&raw);
    assert!(raw.contains("there is no type"), "no refusal");
}

/// A client that writes its whole ingest body before it reads anything
/// takes the whole answer, however many windows it has: the ingest goes
/// on reading the body while the answer waits to be read, where it would
/// stop once the answer's lines filled the connection and leave both sides
/// writing (lakelands#1916).
///
/// How many windows fill the connection is set by the server's own send
/// buffer, which the test cannot reach (the server binds its own listener
/// and has no setting for it), plus the client's, which `narrow` pins at
/// 4 KiB. With the fix withdrawn the ingest stalled at 24 000–26 000
/// windows of one record on macOS, at 45 000–52 000 on a Linux host whose
/// `tcp_wmem` maximum is 4 MiB, and at about 8 300 on a host with small
/// buffers (an earlier measurement). macOS writes 30 000, past its stall.
/// Linux writes 20 000, which keeps the test under fifteen seconds alone
/// (about 12 s there) and is below that stall: INTERIM, the Linux count
/// proves nothing about the fix, and the proof that does not depend on the
/// host is lakelands#2306.
#[tokio::test]
async fn a_client_that_writes_everything_first_takes_the_answer_to_every_window() {
    // INTERIM: lakelands#2306 — the Linux count does not tell the fix apart;
    // it goes when a proof that does not depend on the host's buffers lands.
    const WINDOWS: usize = if cfg!(target_os = "macos") {
        30_000
    } else {
        20_000
    };
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let request = ingest_of(addr, WINDOWS);
    let mut stream = narrow(addr).await;
    tokio::time::timeout(WAIT, stream.write_all(&request))
        .await
        .expect("the body is taken while the answer waits to be read")
        .expect("the body is written");
    let mut raw = Vec::new();
    tokio::time::timeout(WAIT, stream.read_to_end(&mut raw))
        .await
        .expect("an answer within the wait")
        .expect("the answer is read");
    task.abort();
    let lines = answer_lines(&raw);
    assert_eq!(
        lines.len(),
        WINDOWS,
        "one line a window: {:?}",
        lines.last()
    );
    assert!(
        lines.iter().all(|l| l["records"] == json!(1)),
        "{:?}",
        lines.last()
    );
}

/// An ingest of `windows` one-record windows, as bytes.
fn ingest_of(addr: SocketAddr, windows: usize) -> Vec<u8> {
    let mut body = String::new();
    for i in 0..windows {
        writeln!(
            body,
            "{{\"type\":\"invoice\",\"key\":\"INV-W{i}\",\"fields\":{{\"amount\":\"1.00\"}}}}"
        )
        .unwrap();
    }
    format!(
        "POST /lakes/finance/ingest/bank HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         authorization: Bearer k-owner\r\ncontent-type: application/x-ndjson\r\n\
         content-length: {}\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// A connection whose client buffers a few KiB, so an answer outgrows it
/// on any system, well short of its end.
async fn narrow(addr: SocketAddr) -> TcpStream {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(4 << 10).unwrap();
    socket.set_send_buffer_size(4 << 10).unwrap();
    socket.connect(addr).await.unwrap()
}

/// The lines of an ingest's answer, as far as `raw` holds them whole.
fn answer_lines(raw: &[u8]) -> Vec<serde_json::Value> {
    let raw = String::from_utf8_lossy(raw);
    let Some((status, body)) = raw.split_once("\r\n\r\n") else {
        return Vec::new();
    };
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    dechunk(body)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// An answer longer than the body bound needs a client that reads while
/// it writes. One that reads nothing until it has written everything
/// stops the ingest once the server holds that much of the answer, and
/// fifteen seconds after the server last read from it the connection is
/// closed: its write fails, what it can still read is a part of the
/// answer, every window it names is committed, and sending the body
/// again, read as it goes, takes the ingest to its end (lakelands#1916).
#[tokio::test]
async fn an_answer_past_the_body_bound_needs_a_client_that_reads() {
    // A body larger than a socket buffer grows to on any system, so the
    // client's write cannot end in the kernel. 50 000 windows stall the
    // ingest on one Linux host (40 000 do not) and are taken whole on the CI
    // runner, whose buffers are larger, so no smaller count holds on every
    // host: INTERIM, and lakelands#2306 is the proof that does not depend
    // on the host.
    // INTERIM: lakelands#2306 — the count is the one every host stalls at;
    // it goes when a proof that does not depend on the host's buffers lands.
    const WINDOWS: usize = 100_000;
    const STALL: std::time::Duration = std::time::Duration::from_secs(15);
    let store = rest_lake(Backend::Memory).await;
    let bounds = Bounds {
        body_bytes: Limit::At((16 << 10).try_into().unwrap()),
        ..Bounds::default()
    };
    let (addr, task) = serve_bounded(store.clone(), (20, 25), bounds).await;
    let request = ingest_of(addr, WINDOWS);
    let before = store.head().await.unwrap().0;
    let mut stream = narrow(addr).await;
    let began = std::time::Instant::now();
    let written = tokio::time::timeout(WAIT, stream.write_all(&request))
        .await
        .expect("the connection is closed within the wait");
    let waited = began.elapsed();
    assert!(written.is_err(), "the whole body was taken");
    assert!(waited >= STALL, "closed after {waited:?}");
    // The close may cut this read too: what came before it is the part.
    let mut raw = Vec::new();
    let _ = tokio::time::timeout(WAIT, stream.read_to_end(&mut raw))
        .await
        .expect("the connection is closed");
    let part = answer_lines(&raw);
    let committed = store.head().await.unwrap().0 - before;
    assert!(part.len() as u64 <= committed, "{} lines", part.len());
    assert!(
        committed < WINDOWS as u64,
        "the ingest stopped at the close"
    );
    assert!(part.iter().all(|l| l["records"] == json!(1)), "{part:?}");

    // The same body again, from a client that reads while it writes. A
    // hundred thousand windows on a busy runner take longer than `WAIT`;
    // the bound only keeps a hang from holding the run.
    let (mut read, mut write) = TcpStream::connect(addr).await.unwrap().into_split();
    let mut raw = Vec::new();
    let (written, answered) = tokio::time::timeout(5 * WAIT, async {
        tokio::join!(write.write_all(&request), read.read_to_end(&mut raw))
    })
    .await
    .expect("the ingest ends within the wait");
    written.expect("the body is taken");
    answered.expect("the answer is read");
    task.abort();
    let whole = answer_lines(&raw);
    assert_eq!(
        whole.len(),
        WINDOWS,
        "one line a window: {:?}",
        whole.last()
    );
    // A window committed before the close is a duplicate now, and only the
    // rest is written.
    let (done, new) = whole.split_at(committed as usize);
    assert!(done.iter().all(|l| l["duplicates"] == json!(1)), "{done:?}");
    assert!(new.iter().all(|l| l["records"] == json!(1)), "{new:?}");
    assert_eq!(store.head().await.unwrap().0 - before, WINDOWS as u64);
}

/// A line with a member a source record does not have is refused at that
/// line, never read without it: a misspelled `source` would file the
/// record under the path's source (lakelands#1081).
#[tokio::test]
async fn an_ingest_line_with_an_unknown_member_is_refused() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let head = store.head().await.unwrap();
    let lines = [
        r#"{"type":"invoice","key":"INV-S","fields":{"amount":"1.00"},"Source":"dev-a"}"#,
        r#"{"type":"invoice","key":"INV-S","fields":{"amount":"1.00"},"upstream":{"lake":"l","position":1,"at":2}}"#,
    ];
    for line in lines {
        let block = [
            "POST /lakes/finance/ingest/bank",
            "authorization: Bearer k-owner",
            "content-type: application/x-ndjson",
            line,
        ];
        let (status, _, body) = exchange(addr, &block).await;
        let answer: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
        assert_eq!(status, "200", "{body}");
        assert_eq!(
            (&answer["reason"]["refusal"], &answer["reason"]["code"]),
            (&json!("invalid"), &json!("line_not_record")),
            "{body}"
        );
        // The second read names the member the fault is at: the column is
        // serde's own, in the line, and the sentence says the one the
        // payload names.
        let column = answer["reason"]["column"].as_u64().unwrap();
        let message = answer["reason"]["message"].as_str().unwrap();
        assert!(column > 1, "a member fault names its column: {body}");
        assert!(
            message.ends_with(&format!(", at column {column}")),
            "the sentence says the column the payload names: {body}"
        );
    }
    task.abort();
    assert_eq!(store.head().await.unwrap(), head, "nothing was committed");
}

/// A line written as a sequence where `ingest` takes a record is refused
/// with the form's sentence and no column: serde reads a struct from a
/// sequence, so the line has no member a column would name
/// (`docs/decisions/110-a-struct-is-read-from-an-object.md`).
#[tokio::test]
async fn an_ingest_line_written_as_a_sequence_is_refused_with_no_column() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let head = store.head().await.unwrap();
    let block = [
        "POST /lakes/finance/ingest/bank",
        "authorization: Bearer k-owner",
        "content-type: application/x-ndjson",
        "",
        r#"["invoice","INV-S",{"amount":"1.00"}]"#,
    ];
    let (status, _, body) = exchange(addr, &block).await;
    let answer: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
    task.abort();
    assert_eq!(status, "200", "{body}");
    assert_eq!(
        (&answer["reason"]["refusal"], &answer["reason"]["code"]),
        (&json!("invalid"), &json!("line_not_record_form")),
        "{body}"
    );
    assert_eq!(
        &answer["reason"]["fault"]["code"],
        &json!("positional"),
        "{body}"
    );
    assert_eq!(&answer["reason"]["line"], &json!(2), "{body}");
    assert!(
        answer["reason"].get("column").is_none(),
        "a sequence names no column: {body}"
    );
    let message = answer["reason"]["message"].as_str().unwrap();
    assert!(
        message.contains(
            "its members are named, not given by position: write it as an object that takes"
        ),
        "{body}"
    );
    assert!(!message.contains("at column"), "{body}");
    assert_eq!(store.head().await.unwrap(), head, "nothing was committed");
}

/// `?whole_records` and `?all_or_nothing` are flags of the ingest, and a
/// line takes `expected_version`; a parameter or a member this server does
/// not know is refused `no_parameter` or `invalid`, as an older server
/// refuses these (`docs/decisions/125-*`).
#[tokio::test]
async fn ingest_takes_the_set_rule_flags_and_an_older_server_refuses_them_closed() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let line =
        r#"{"type":"invoice","key":"INV-S1","fields":{"amount":"1.00"},"expected_version":0}"#;
    let post = |query: &str| {
        let start = format!("POST /lakes/finance/ingest/bank{query}");
        let line = line.to_owned();
        async move {
            let block = [
                start.as_str(),
                "authorization: Bearer k-owner",
                "content-type: application/x-ndjson",
                line.as_str(),
            ];
            exchange(addr, &block).await
        }
    };
    let (status, _, body) = post("?whole_records&all_or_nothing").await;
    assert_eq!(status, "200", "{body}");
    let (status, _, body) = post("?no_such_flag").await;
    assert_eq!(status, "400", "{body}");
    assert!(body.contains("no_parameter"), "{body}");
    task.abort();
}

/// `?all_or_nothing` is carried to the store: a call whose second record is
/// refused lands nothing, where without it the first record lands in its own
/// window.
#[tokio::test]
async fn all_or_nothing_over_rest_lands_the_call_whole_or_not_at_all() {
    for backend in BACKENDS {
        let store = rest_lake(backend).await;
        let (addr, task) = serve(store.clone()).await;
        let post = |query: &'static str, key: &'static str| async move {
            let start = format!("POST /lakes/finance/ingest/bank{query}");
            let good =
                format!(r#"{{"type":"invoice","key":"{key}","fields":{{"amount":"1.00"}}}}"#);
            let bad =
                r#"{"type":"invoice","key":"INV-BAD","fields":{"amount":"2.00","status":"x"}}"#;
            let block = [
                start.as_str(),
                "authorization: Bearer k-owner",
                "content-type: application/x-ndjson",
                good.as_str(),
                bad,
            ];
            exchange(addr, &block).await
        };
        let head = store.head().await.unwrap();
        let (_, _, body) = post("?all_or_nothing", "INV-AON").await;
        assert_eq!(store.head().await.unwrap(), head, "{backend:?}: {body}");
        let (_, _, body) = post("", "INV-PART").await;
        assert_ne!(store.head().await.unwrap(), head, "{backend:?}: {body}");
        task.abort();
    }
}

/// `?conflicts_refuse_whole` is carried to the store: a stale
/// `expected_version` on the second line refuses the call whole where the
/// first record would otherwise land in its own window.
#[tokio::test]
async fn conflicts_refuse_whole_over_rest_refuses_the_call_on_a_conflict() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let post = |query: &'static str, key: &'static str| async move {
        let start = format!("POST /lakes/finance/ingest/bank{query}");
        let good = format!(r#"{{"type":"invoice","key":"{key}","fields":{{"amount":"1.00"}}}}"#);
        let stale = r#"{"type":"invoice","key":"INV-STALE","fields":{"amount":"2.00"},"expected_version":3}"#;
        let block = [
            start.as_str(),
            "authorization: Bearer k-owner",
            "content-type: application/x-ndjson",
            good.as_str(),
            stale,
        ];
        exchange(addr, &block).await
    };
    let head = store.head().await.unwrap();
    let (_, _, body) = post("?conflicts_refuse_whole", "INV-CRW").await;
    assert_eq!(store.head().await.unwrap(), head, "{body}");
    let (_, _, body) = post("", "INV-CRW2").await;
    assert_ne!(store.head().await.unwrap(), head, "{body}");
    task.abort();
}

/// `?window` and `?window_end` are carried to the store: the lines of an
/// `open` and of a `hold`, which is what a call that names no end does, are
/// answered nothing and land in the `commit`'s one window.
#[tokio::test]
async fn a_window_held_over_rest_lands_on_its_commit() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let post = |query: &'static str, key: &'static str| async move {
        let start = format!("POST /lakes/finance/ingest/bank{query}");
        let line = format!(r#"{{"type":"invoice","key":"{key}","fields":{{"amount":"1.00"}}}}"#);
        let block = [
            start.as_str(),
            "authorization: Bearer k-owner",
            "content-type: application/x-ndjson",
            line.as_str(),
        ];
        let (status, _, body) = exchange(addr, &block).await;
        (status, body.trim().to_owned())
    };
    let head = store.head().await.unwrap();
    for (query, key) in [
        ("?window=w&window_end=open", "INV-W1"),
        ("?window=w", "INV-W2"),
    ] {
        assert_eq!(
            post(query, key).await,
            ("200".to_owned(), String::new()),
            "{query}"
        );
    }
    for query in ["?window=w&window_end=close", "?window_end=commit"] {
        let (status, body) = post(query, "INV-W3").await;
        assert_eq!(status, "400", "{query}: {body}");
    }
    assert_eq!(store.head().await.unwrap(), head, "staged alone");
    let (_, body) = post("?window=w&window_end=commit", "INV-W4").await;
    let c: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(c["records"], 3, "{c}");
    assert_ne!(store.head().await.unwrap(), head, "{c}");
    let (_, body) = post("?window=w&window_end=commit", "INV-W5").await;
    assert!(body.contains("ingest_window_unknown"), "{body}");
    task.abort();
}

/// A body that ends in a fault is not a window's call: a malformed line, a
/// line past the cap and a body cut off are each answered as themselves,
/// once, and drop the window with what the body brought before them, so a
/// `commit` appends nothing and an `open` or a `hold` leaves nothing for
/// the next one (lakelands#2201).
#[tokio::test]
async fn a_faulted_body_drops_the_window_it_was_sent_to() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let post = async |end: &str, framing: &str, body: &str| {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let request = format!(
            "POST /lakes/finance/ingest/bank?window=w&window_end={end} HTTP/1.1\r\n\
             host: {addr}\r\nconnection: close\r\nauthorization: Bearer k-owner\r\n\
             content-type: application/x-ndjson\r\n{framing}\r\n\r\n{body}"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        let read = tokio::time::timeout(WAIT, stream.read_to_end(&mut raw)).await;
        read.expect("an answer within the wait").unwrap();
        let raw = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        // A window that is not held is refused before the body is read.
        let body = match head.starts_with("HTTP/1.1 200") {
            true => dechunk(body),
            false => body.to_string(),
        };
        let said = body.lines().filter(|l| !l.is_empty());
        said.map(str::to_string).collect::<Vec<_>>()
    };
    let whole = async |end: &str, body: &str| {
        post(end, &format!("content-length: {}", body.len()), body).await
    };
    let line = |key: &str| {
        format!(r#"{{"type":"invoice","key":"{key}","fields":{{"amount":"1.00"}}}}"#) + "\n"
    };
    let head = store.head().await.unwrap();
    let two = line("INV-F2");
    let malformed = format!("{two}not a record\n{}", line("INV-F3"));
    let long = format!("{two}{}\n", " ".repeat((4 << 20) + 1));
    let cut = format!("{:x}\r\n{two}\r\nno chunk size\r\n", two.len());
    for end in ["open", "hold", "commit"] {
        for (fault, body) in [
            ("line_not_record", &malformed),
            ("line_too_long", &long),
            ("body_cut_off", &cut),
        ] {
            if end != "open" {
                let said = whole("open", &line("INV-F1")).await;
                assert!(said.is_empty(), "{end}, {fault}: {said:?}");
            }
            let said = match fault {
                "body_cut_off" => post(end, "transfer-encoding: chunked", body).await,
                _ => whole(end, body).await,
            };
            assert_eq!(said.len(), 1, "{end}, {fault}: {said:?}");
            assert!(said[0].contains(fault), "{end}, {fault}: {said:?}");
            assert_eq!(store.head().await.unwrap(), head, "{end}, {fault}");
            let said = whole("commit", &line("INV-F4")).await;
            let unknown = said.len() == 1 && said[0].contains("ingest_window_unknown");
            assert!(unknown, "{end}, {fault}: {said:?}");
            assert_eq!(store.head().await.unwrap(), head, "{end}, {fault}");
        }
    }
    task.abort();
}

/// `?quarantine_refused` carries the option to the store: the refused
/// record is quarantined and the stream goes on, a line's own `delivery`
/// naming the record's where the query names the call's; `GET …/quarantined`
/// lists it by its filter and `POST …/quarantined/dismiss` closes it
/// (`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`).
#[tokio::test]
async fn a_refused_record_is_quarantined_listed_and_dismissed_over_rest() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let lines = |body: &str| -> Vec<serde_json::Value> {
        let lines = body.lines().filter(|l| !l.is_empty());
        lines.map(|l| serde_json::from_str(l).unwrap()).collect()
    };
    let block = [
        "POST /lakes/finance/ingest/bank?quarantine_refused&delivery=q1",
        "authorization: Bearer k-owner",
        "content-type: application/x-ndjson",
        r#"{"type":"invoice","key":"INV-Q1","fields":{"amount":"1.00"},"line":0}"#,
        r#"{"type":"invoice","key":"INV-Q2","fields":{"amount":"2.00","status":"x"},"line":1}"#,
        r#"{"type":"invoice","key":"INV-Q3","fields":{"amount":"3.00"},"delivery":"item-3","line":2}"#,
    ];
    let (status, _, body) = exchange(addr, &block).await;
    assert_eq!(status, "200", "{body}");
    let windows = lines(&body);
    let quarantined: Vec<_> = windows
        .iter()
        .flat_map(|w| w["quarantined"].as_array().cloned().unwrap_or_default())
        .collect();
    let records: u64 = windows.iter().filter_map(|w| w["records"].as_u64()).sum();
    assert_eq!((quarantined, records), (vec![json!(1)], 2), "{body}");
    let (feed, all) = (store.feed(), FeedFilter::default());
    let log = feed
        .poll(
            &lakelands_api::Principal::store(store.lake()),
            Position(0),
            &all,
            1000,
        )
        .await
        .unwrap();
    let delivered: Vec<_> = (log.events.into_iter())
        .filter_map(|e| match e.body {
            EventBody::RecordIngested { key, .. } if key.0.starts_with("INV-Q") => {
                Some((key.0, e.delivery?.to_string()))
            }
            _ => None,
        })
        .collect();
    let named = |k: &str, d: &str| (k.to_owned(), d.to_owned());
    assert_eq!(
        delivered,
        [named("INV-Q1", "q1"), named("INV-Q3", "item-3")]
    );
    let id = json!({"source": "bank", "delivery": "q1", "index": 1});
    let list = |query: &'static str| {
        let start = format!("GET /lakes/finance/quarantined{query}");
        async move {
            let block = [start.as_str(), "authorization: Bearer k-owner"];
            let (status, _, body) = exchange(addr, &block).await;
            assert_eq!(status, "200", "{body}");
            let answer: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
            answer["data"].as_array().cloned().unwrap()
        }
    };
    let open = list("?source=bank&type=invoice&state=open").await;
    let [q] = open.as_slice() else {
        panic!("one record is listed: {open:?}");
    };
    assert_eq!(
        (&q["id"], &q["key"], &q["refusal"]["reason"]["refusal"]),
        (&id, &json!("INV-Q2"), &json!("wrong_door")),
        "{q}"
    );
    assert!(list("?source=web").await.is_empty());
    let body = id.to_string();
    let block = [
        "POST /lakes/finance/quarantined/dismiss",
        "authorization: Bearer k-owner",
        body.as_str(),
    ];
    let (status, _, body) = exchange(addr, &block).await;
    assert_eq!(status, "200", "{body}");
    let closed: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
    assert_eq!(closed["why"], json!("dismissed"), "{body}");
    assert!(list("?state=open").await.is_empty());
    assert_eq!(list("?state=closed").await.len(), 1);
    let block = [
        "GET /lakes/finance/quarantined",
        "authorization: Bearer k-clerk",
    ];
    let (status, _, body) = exchange(addr, &block).await;
    assert_eq!(status, "403", "a clerk holds no `ingest`: {body}");
    task.abort();
}

/// A window that takes longer than the keep-alive to commit is answered
/// with an empty line meanwhile, so a client holding the answer to a
/// silence bound hears the server works; then its line comes, and the
/// ingest ends as it would have (lakelands#166).
#[tokio::test]
async fn a_window_slower_than_the_keep_alive_is_answered_with_an_empty_line() {
    use std::sync::atomic::Ordering;
    let faults = Arc::new(common::flaky::Faults::default());
    // Past one keep-alive of fifteen seconds, short of two.
    faults.first_window_millis.store(17_000, Ordering::SeqCst);
    let store: Arc<dyn LakeStore> = Arc::new(common::flaky::Store {
        inner: rest_lake(Backend::Memory).await,
        faults,
    });
    let (addr, task) = serve(store.clone()).await;

    let body = "{\"type\":\"invoice\",\"key\":\"INV-K\",\"fields\":{\"amount\":\"1.00\"}}\n";
    let request = format!(
        "POST /lakes/finance/ingest/bank HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         authorization: Bearer k-owner\r\ncontent-type: application/x-ndjson\r\n\
         content-length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(WAIT, stream.read_to_end(&mut raw))
        .await
        .expect("an answer within the wait")
        .unwrap();
    task.abort();
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let (status, body) = raw.split_once("\r\n\r\n").unwrap();
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    let answer = dechunk(body);
    let (quiet, lines) = answer.split_at(answer.len() - answer.trim_start().len());
    assert_eq!(
        quiet, "\n",
        "one empty line while the window commits: {answer:?}"
    );
    let lines: Vec<serde_json::Value> = lines
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 1, "{answer:?}");
    assert_eq!(lines[0]["records"], json!(1), "{answer:?}");
}

/// A lake the server cannot open answers `unavailable` (503), whatever
/// the route, and carries no position: there is no log it was read at.
#[tokio::test]
async fn a_lake_that_cannot_be_opened_is_503() {
    let open = Arc::new(
        |lake: &lakelands_api::LakeId| -> lakelands_api::Result<Arc<dyn LakeStore>> {
            let (lake, schema) = (lake.to_string(), None);
            Err(lakelands_api::Error::unavailable(
                lakelands_api::error::Situation::NoLake { lake, schema },
            ))
        },
    );
    let config = HttpConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: vec![],
        session_idle_secs: 1800,
        feed_poll_millis: 20,
        feed_floor_millis: 25,
        workers: None,
        metrics: None,
        hosts: Vec::new(),
        bounds: Default::default(),
    };
    let server = serve_http(config, common::resolver(), open).await.unwrap();
    let addr = server.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = server.run().await;
    });
    let (status, pinned, answer) = exchange(
        addr,
        &[
            "GET /lakes/finance/describe",
            "authorization: Bearer k-owner",
        ],
    )
    .await;
    task.abort();
    assert_eq!(status, "503", "{answer}");
    let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["error"], json!("unavailable"), "{answer}");
    assert!(
        !pinned.iter().any(|h| h.starts_with("lakelands-position:")),
        "{pinned:?}"
    );
}

/// A caught-up feed says where it caught up once, then sends a comment
/// every fifteen seconds, so a proxy
/// keeps it open, and nothing before that. Slow by nature: it waits for
/// one keep-alive.
#[tokio::test]
async fn a_quiet_feed_sends_a_keep_alive_every_fifteen_seconds() {
    let store = common::lake_on(Backend::Memory).await;
    let next = store.head().await.unwrap().0 + 1;
    let (addr, task) = serve(store).await;
    let from = format!("GET /lakes/finance/feed?from={next}");
    let (status, _, events) = Events::open(addr, &[&from, "authorization: Bearer k-owner"]).await;
    assert_eq!(status, "200");
    let mut events = events.unwrap();
    let opened = std::time::Instant::now();
    let mut seen = String::new();
    let mut buf = [0u8; 256];
    while !seen.contains(": keep-alive") {
        let n = tokio::time::timeout(
            std::time::Duration::from_secs(25),
            events.reader.read(&mut buf),
        )
        .await
        .expect("a keep-alive within 25 seconds")
        .unwrap();
        assert!(n > 0, "the stream ended: {seen:?}");
        seen.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    let waited = opened.elapsed().as_secs_f64();
    task.abort();
    assert!(
        (14.0..20.0).contains(&waited),
        "the first keep-alive came after {waited:.1} seconds; a quiet feed sends one every \
         fifteen"
    );
    assert!(
        !seen.contains("id: "),
        "nothing was written, so the feed sent no event: {seen:?}"
    );
    // It said where it caught up once, at the start, and not again while
    // the position stood still.
    assert_eq!(
        seen.matches(": next ").collect::<Vec<_>>(),
        [": next "],
        "{seen:?}"
    );
}

/// A caught-up feed waits for the lake's next append, and the pause only
/// bounds the wait: a write reaches the stream at once, whatever
/// `feed_poll_millis` says (lakelands#1061).
#[tokio::test]
async fn a_caught_up_feed_sends_the_next_append_at_once() {
    for backend in BACKENDS {
        let store = common::lake_on(backend).await;
        let head = store.head().await.unwrap().0;
        let (addr, task) = serve_pausing(store.clone(), (10_000, 25)).await;
        let from = format!("GET /lakes/finance/feed?from={}", head + 1);
        let (status, _, events) =
            Events::open(addr, &[&from, "authorization: Bearer k-owner"]).await;
        assert_eq!(status, "200", "{backend:?}");
        let mut events = events.unwrap();
        // Caught up: the tail now waits, its pause ten seconds.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let t = std::time::Instant::now();
        let c = store.catalog(WriteContext::default());
        let patch = lakelands_door_checks::checks::patch(&[("status", json!("held"))]);
        c.upsert(
            &common::owner(),
            &"invoice".into(),
            &"INV-9".into(),
            patch,
            WriteOpts::default(),
        )
        .await
        .unwrap();
        let (id, _, _, _) = events.next().await;
        let after = t.elapsed();
        assert!(
            id > head && after < std::time::Duration::from_secs(2),
            "{backend:?}: the append at {id} reached the stream after {after:?}, with a pause of 10 s"
        );
        task.abort();
    }
}

/// A read of the log that fails ends a caught-up stream with `event: error`,
/// as its own read did before streams shared one (lakelands#1113).
#[tokio::test]
async fn a_failed_read_ends_a_caught_up_stream_with_an_error() {
    use std::sync::atomic::Ordering;
    let faults = Arc::new(common::flaky::Faults::default());
    let store: Arc<dyn LakeStore> = Arc::new(common::flaky::Store {
        inner: rest_lake(Backend::Memory).await,
        faults: faults.clone(),
    });
    let head = store.head().await.unwrap().0;
    let (addr, task) = serve(store).await;
    let from = format!("GET /lakes/finance/feed?from={}", head + 1);
    let (status, _, events) = Events::open(addr, &[&from, "authorization: Bearer k-owner"]).await;
    assert_eq!(status, "200");
    let mut events = events.unwrap();
    // Caught up, it takes the shared reads; then every read fails.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    faults.poll.store(usize::MAX, Ordering::SeqCst);
    let error = tokio::time::timeout(WAIT, async {
        loop {
            let f = events.frame().await;
            if f.starts_with("event: error") {
                return f;
            }
        }
    })
    .await
    .expect("the failed read reached the stream");
    task.abort();
    assert!(error.contains("\"unavailable\""), "{error}");
}

/// The server's configuration: a caught-up feed polls the lake every 250
/// milliseconds, and reads it at most every 10 (lakelands#1113), unless
/// the configuration says otherwise.
#[test]
fn the_feed_polls_every_250_milliseconds_unless_configured() {
    let config: HttpConfig = serde_json::from_value(json!({"bind": "127.0.0.1:7700"})).unwrap();
    assert_eq!(config.feed_poll_millis, 250);
    assert_eq!(config.feed_floor_millis, 10);
}

/// A stream's idle re-reads start no floor: after a quiet spell an append
/// reaches it at once, however long the floor (lakelands#1061).
#[tokio::test]
async fn an_append_after_a_quiet_spell_is_read_at_once_whatever_the_floor() {
    let store = common::lake_on(Backend::Memory).await;
    let head = store.head().await.unwrap().0;
    let (addr, task) = serve_pausing(store.clone(), (200, 1_000)).await;
    let from = format!("GET /lakes/finance/feed?from={}", head + 1);
    let (status, _, events) = Events::open(addr, &[&from, "authorization: Bearer k-owner"]).await;
    assert_eq!(status, "200");
    let mut events = events.unwrap();
    // Quiet: the stream reads again every 200 ms, its pause.
    tokio::time::sleep(std::time::Duration::from_millis(1_300)).await;
    let c = store.catalog(WriteContext::default());
    let patch = lakelands_door_checks::checks::patch(&[("status", json!("held"))]);
    let t = std::time::Instant::now();
    c.upsert(
        &common::owner(),
        &"invoice".into(),
        &"INV-Q".into(),
        patch,
        WriteOpts::default(),
    )
    .await
    .unwrap();
    let (id, _, _, _) = events.next().await;
    let after = t.elapsed();
    assert!(
        id > head && after < std::time::Duration::from_millis(500),
        "after a quiet spell the append reached the stream after {after:?}, with a floor of 1 s"
    );
    task.abort();
}

/// A stream reads the log at most once a floor: woken by an append long
/// after its last read it reads at once, and an append that follows at
/// once waits for the floor (lakelands#1061).
#[tokio::test]
async fn a_feed_stream_reads_the_log_at_most_once_a_floor() {
    let store = common::lake_on(Backend::Memory).await;
    let head = store.head().await.unwrap().0;
    let (addr, task) = serve_pausing(store.clone(), (10_000, 1_000)).await;
    let from = format!("GET /lakes/finance/feed?from={}", head + 1);
    let (status, _, events) = Events::open(addr, &[&from, "authorization: Bearer k-owner"]).await;
    assert_eq!(status, "200");
    let mut events = events.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1_200)).await;
    let c = store.catalog(WriteContext::default());
    let write = |key: &'static str| {
        let (c, patch) = (
            c.clone(),
            lakelands_door_checks::checks::patch(&[("status", json!("held"))]),
        );
        async move {
            c.upsert(
                &common::owner(),
                &"invoice".into(),
                &key.into(),
                patch,
                WriteOpts::default(),
            )
            .await
            .unwrap()
        }
    };
    let t = std::time::Instant::now();
    write("INV-A").await;
    let (a, _, _, _) = events.next().await;
    let first = t.elapsed();
    write("INV-B").await;
    let (b, _, _, _) = events.next().await;
    let second = t.elapsed();
    assert!(
        b > a
            && first < std::time::Duration::from_millis(500)
            && second >= std::time::Duration::from_millis(900),
        "the first append reached the stream after {first:?}, the second after {second:?}, with a floor of 1 s"
    );
    task.abort();
}

/// The operator's case (lakelands#1141): an agent proposes a change to the
/// ontology and is told its plan; the lake is written meanwhile; the
/// person who reviews reads the plan the proposal keeps beside the plan of
/// its change at the head, then accepts against the plan at the head. What
/// each says, `said`, is pinned.
#[tokio::test]
async fn an_operator_reads_a_proposals_plan_beside_the_plan_at_the_head_and_accepts() {
    let store = rest_lake(Backend::Memory).await;
    let (c, owner) = (store.catalog(WriteContext::default()), common::owner());
    let f = |expr: &str| {
        json!({"declare": "function", "name": "f", "backing": "expr", "expr": expr,
            "inputs": [{"name": "s", "type": {"kind": "text"}}]})
    };
    for d in [
        json!({"declare": "type", "name": "p", "fields": [{"name": "n", "type": {"kind": "text"}}]}),
        f("s"),
        json!({"declare": "type", "name": "t", "fields": [{"name": "s", "type": {"kind": "text"}},
            {"name": "r", "type": {"kind": "reference", "target": "p"}, "authority": "derived",
             "function": "f", "depends_on": ["s"]}]}),
    ] {
        c.declare(&owner, serde_json::from_value(d).unwrap())
            .await
            .unwrap();
    }
    let put = |ty: &str, key: &str, fields: serde_json::Value| {
        let (c, owner, ty, key) = (c.clone(), owner.clone(), ty.to_owned(), key.to_owned());
        async move {
            let patch = serde_json::from_value(fields).unwrap();
            c.upsert(
                &owner,
                &ty.as_str().into(),
                &key.as_str().into(),
                patch,
                WriteOpts::default(),
            )
            .await
            .unwrap();
        }
    };
    for k in ["a0", "a1", "a2"] {
        put("p", k, json!({"n": "x"})).await;
    }
    for (k, s) in [("k1", "a0"), ("k2", "a1"), ("k3", "a2")] {
        put("t", k, json!({ "s": s })).await;
    }
    c.retire(&owner, &"p".into(), &"a2".into(), WriteOpts::default())
        .await
        .unwrap();
    let (addr, task) = serve(store.clone()).await;
    let call = |key: &str, start: String, body: serde_json::Value| {
        let auth = format!("authorization: Bearer {key}");
        async move {
            let body = body.to_string();
            let mut block = vec![start.as_str(), auth.as_str()];
            if body != "null" {
                block.push(&body);
            }
            let (status, _, body) = exchange(addr, &block).await;
            assert!(status.starts_with('2'), "{start}: {status} {body}");
            serde_json::from_str::<serde_json::Value>(&body).unwrap()
        }
    };
    let declarations = json!([f("if(s = 'a0', 'none', s)")]);
    let proposed = call(
        "k-clerk",
        "POST /lakes/finance/proposals".into(),
        json!({"write": {"write": "declare", "declarations": declarations}, "why": "a new rule"}),
    )
    .await;
    let id = proposed["proposal"].as_str().unwrap().to_owned();
    put("t", "k4", json!({"s": "a0"})).await;
    let listed = call(
        "k-owner",
        "GET /lakes/finance/proposals".into(),
        json!(null),
    )
    .await;
    let stored = listed["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id.as_str());
    let change = json!({"change": "declare", "declarations": declarations});
    let now = call("k-owner", "POST /lakes/finance/schema/plan".into(), change).await;
    let plan_id = now["data"]["report_id"].as_str().unwrap().to_owned();
    // The route takes no accept without a plan.
    let route = format!("POST /lakes/finance/proposals/{id}/accept_planned");
    let (status, _, _) = exchange(addr, &[&route, "authorization: Bearer k-owner", "{}"]).await;
    assert!(
        status.starts_with('4'),
        "an accept_planned without `plan_id`: {status}"
    );
    let accepted = call(
        "k-owner",
        format!("POST /lakes/finance/proposals/{id}/accept_planned"),
        json!({ "plan_id": plan_id }),
    )
    .await;
    task.abort();
    let said = |v: &serde_json::Value| v["said"].clone();
    assert_eq!(
        [
            said(&proposed),
            said(stored.unwrap()),
            said(&now),
            said(&accepted)
        ],
        [
            json!([
                "3 records of `t` would be computed again.",
                "2 records of `t` would be left with `r` naming no live record: `k1`, `k3`."
            ]),
            json!([
                "3 records of `t` would be computed again.",
                "2 records of `t` would be left with `r` naming no live record: `k1`, `k3`."
            ]),
            json!([
                "4 records of `t` would be computed again.",
                "3 records of `t` would be left with `r` naming no live record: `k1`, `k3`, `k4`."
            ]),
            json!([
                "4 records of `t` would be computed again.",
                "3 records of `t` would be left with `r` naming no live record: `k1`, `k3`, `k4`."
            ]),
        ]
    );
}

/// A change to records over `schema/plan` and `schema/enact` (081): the
/// plan is worded as `said` and appends nothing, its `report_id` enacts it,
/// and a selection that moved since is refused `plan_stale`, appending
/// nothing.
#[tokio::test]
async fn a_change_to_records_is_planned_enacted_and_refused_stale_over_rest() {
    let store = rest_lake(Backend::Memory).await;
    let (c, owner) = (store.catalog(WriteContext::default()), common::owner());
    let put = |key: &'static str, status: &'static str| {
        let (c, owner) = (c.clone(), owner.clone());
        let patch = lakelands_door_checks::checks::patch(&[("status", json!(status))]);
        async move {
            let at = (&"invoice".into(), &key.into());
            c.upsert(&owner, at.0, at.1, patch, WriteOpts::default())
                .await
                .unwrap();
        }
    };
    put("INV-1", "open").await;
    put("INV-2", "open").await;
    let (addr, task) = serve(store.clone()).await;
    let post = |route: &'static str, body: serde_json::Value| async move {
        let start = format!("POST /lakes/finance/schema/{route}");
        let body = body.to_string();
        exchange(addr, &[&start, "authorization: Bearer k-owner", &body]).await
    };
    let change = json!({"change": "records", "type": "invoice", "where": "status = 'open'",
                        "to": {"set": {"status": "late"}}});
    let head = store.head().await.unwrap();
    let (status, _, body) = post("plan", change.clone()).await;
    assert!(status.starts_with('2'), "{status} {body}");
    let plan: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(store.head().await.unwrap(), head, "a plan appended");
    assert_eq!(plan["data"]["records"]["selected"], json!(2));
    assert_eq!(
        plan["said"],
        json!([
            "The condition selects 2 records of `invoice`: `INV-1`, `INV-2`.",
            "`status` would change on 2 records."
        ])
    );
    let plan_id = plan["data"]["report_id"].as_str().unwrap().to_owned();

    // The selection moved since the plan: refused, nothing appended.
    put("INV-2", "paid").await;
    let head = store.head().await.unwrap();
    let mut enact = change.clone();
    enact["plan_id"] = json!(plan_id);
    let (status, _, body) = post("enact", enact.clone()).await;
    assert!(
        status.starts_with('4') && body.contains("plan_stale"),
        "{status} {body}"
    );
    assert_eq!(store.head().await.unwrap(), head, "a stale enact appended");

    let (_, _, body) = post("plan", change).await;
    let plan: serde_json::Value = serde_json::from_str(&body).unwrap();
    enact["plan_id"] = plan["data"]["report_id"].clone();
    let (status, _, body) = post("enact", enact).await;
    task.abort();
    assert!(status.starts_with('2'), "{status} {body}");
    let outcome: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(outcome["outcome"], json!("applied"));
    let got = lakelands_door_checks::checks::get("INV-1");
    let record = c.get(&owner, &"invoice".into(), got).await;
    let record = record.unwrap().data;
    assert_eq!(record.fields["status"], json!("late"));
}

/// A change to records proposed over `POST …/proposals` lists as kind
/// `records` with its wording, is refused a plain `accept`, refused
/// `accept_planned` with a stale plan id, and made by `accept_planned` with
/// the id of a current plan.
#[tokio::test]
async fn a_proposed_change_to_records_is_accepted_over_rest_only_against_its_plan() {
    let store = rest_lake(Backend::Memory).await;
    let (c, owner) = (store.catalog(WriteContext::default()), common::owner());
    let put = |key: &'static str, status: &'static str| {
        let (c, owner) = (c.clone(), owner.clone());
        let patch = lakelands_door_checks::checks::patch(&[("status", json!(status))]);
        async move {
            let at = (&"invoice".into(), &key.into());
            c.upsert(&owner, at.0, at.1, patch, WriteOpts::default())
                .await
                .unwrap();
        }
    };
    put("INV-1", "open").await;
    put("INV-2", "open").await;
    let (addr, task) = serve(store.clone()).await;
    let post = |path: String, body: serde_json::Value| async move {
        let start = format!("POST /lakes/finance/{path}");
        let body = body.to_string();
        exchange(addr, &[&start, "authorization: Bearer k-owner", &body]).await
    };
    let change = json!({"change": "records", "type": "invoice", "where": "status = 'open'",
                        "to": {"set": {"status": "late"}}});
    let write = json!({"write": "records", "type": "invoice", "where": "status = 'open'",
                       "to": {"set": {"status": "late"}}});
    let (status, _, body) = post(
        "proposals".into(),
        json!({"write": write, "why": "mark them late"}),
    )
    .await;
    assert!(status.starts_with('2'), "{status} {body}");
    let filed: serde_json::Value = serde_json::from_str(&body).unwrap();
    let id = filed["proposal"].as_str().unwrap().to_owned();

    let listed = exchange(
        addr,
        &[
            "GET /lakes/finance/proposals?kind=records",
            "authorization: Bearer k-owner",
        ],
    )
    .await;
    let listed: serde_json::Value = serde_json::from_str(&listed.2).unwrap();
    let held = listed["data"].as_array().unwrap();
    assert!(
        held.iter().any(|p| p["id"] == json!(id)
            && p["write"]["write"] == json!("records")
            && p["said"].as_array().is_some_and(|s| !s.is_empty())),
        "{listed}"
    );

    let head = store.head().await.unwrap();
    let start = format!("POST /lakes/finance/proposals/{id}/accept");
    let (status, _, body) = exchange(addr, &[&start, "authorization: Bearer k-owner"]).await;
    assert!(
        status.starts_with('4') && body.contains("plan_stale"),
        "{status} {body}"
    );
    let (_, _, shown) = post("schema/plan".into(), change.clone()).await;
    let shown: serde_json::Value = serde_json::from_str(&shown).unwrap();
    let stale_id = shown["data"]["report_id"].clone();
    put("INV-2", "paid").await;
    let head = head.max(store.head().await.unwrap());
    let (status, _, body) = post(
        format!("proposals/{id}/accept_planned"),
        json!({"plan_id": stale_id}),
    )
    .await;
    assert!(
        status.starts_with('4') && body.contains("plan_stale"),
        "{status} {body}"
    );
    assert_eq!(store.head().await.unwrap(), head, "a refusal appended");

    let (_, _, shown) = post("schema/plan".into(), change).await;
    let shown: serde_json::Value = serde_json::from_str(&shown).unwrap();
    let (status, _, body) = post(
        format!("proposals/{id}/accept_planned"),
        json!({"plan_id": shown["data"]["report_id"]}),
    )
    .await;
    task.abort();
    assert!(status.starts_with('2'), "{status} {body}");
    let got = lakelands_door_checks::checks::get("INV-1");
    let record = c.get(&owner, &"invoice".into(), got).await;
    assert_eq!(record.unwrap().data.fields["status"], json!("late"));
}

/// Proposals accepted together answer at the position of the last
/// outcome, the head they left; an empty list, written nothing, at the
/// head (lakelands#1802).
#[tokio::test]
async fn proposals_accepted_together_answer_at_the_head_they_left() {
    let store = rest_lake(Backend::Memory).await;
    let (addr, task) = serve(store.clone()).await;
    let post = |key: &'static str, path: &'static str, body: serde_json::Value| async move {
        let (start, auth) = (
            format!("POST /lakes/finance/{path}"),
            format!("authorization: Bearer {key}"),
        );
        exchange(addr, &[&start, &auth, &body.to_string()]).await
    };
    let mut ids = Vec::new();
    for k in ["INV-7", "INV-8"] {
        let write = json!({"write": "upsert", "type": "invoice", "key": k,
                           "patch": {"status": "open"}});
        let (status, _, body) =
            post("k-clerk", "proposals", json!({"write": write, "why": k})).await;
        assert!(status.starts_with('2'), "{status} {body}");
        let filed: serde_json::Value = serde_json::from_str(&body).unwrap();
        ids.push(filed["proposal"].clone());
    }
    let mut pinned_at = Vec::new();
    for list in [json!(ids), json!([])] {
        let body = json!({ "proposals": list });
        let (status, pinned, body) = post("k-owner", "proposals/accept_many", body).await;
        assert!(status.starts_with('2'), "{status} {body}");
        let head = store.head().await.unwrap();
        pinned_at.push(pinned.contains(&format!("lakelands-position: {}", head.0)));
    }
    task.abort();
    assert_eq!(pinned_at, [true, true]);
}
