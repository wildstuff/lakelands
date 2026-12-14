//! A lake served over the REST door on loopback, and a client for it.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::location::Limits;
use lakelands_api::seam::Seams;
use lakelands_api::{LakeId, LakeStore, Location, Principal};
use lakelands_client::{ApiKey, RemoteConfig, RemoteLake};
use lakelands_door_checks::checks::Cast;
use lakelands_server::resolver::{Entry, StaticResolver};
use lakelands_server::{HostEntry, HttpConfig, serve_http};

/// A fresh, empty in-memory store.
pub async fn memory_lake(lake: &str, limits: Limits) -> Arc<dyn LakeStore> {
    let seams = Seams {
        engines: vec![Arc::new(lakelands_engine_mem::MemoryOpener::new())],
        ..Seams::default()
    };
    let location = Location {
        limits,
        ..Location::memory(lake)
    };
    lakelands_store::open(location, seams, OpenMode::Create)
        .await
        .expect("the lake opens")
}

/// The checks' cast, as a list.
pub fn cast(lake: &LakeId) -> Vec<Principal> {
    let c = Cast::of(lake);
    vec![
        c.owner,
        c.clerk,
        c.architect,
        c.author,
        c.auditor,
        c.reviewer,
        c.importer,
        c.stranger,
        c.keeper,
        c.tuner,
    ]
}

/// Serve `store` on loopback, resolving the cast by the keys `k-<id>`;
/// answer the address and the keys by principal id.
pub async fn serve(store: Arc<dyn LakeStore>) -> (SocketAddr, BTreeMap<String, ApiKey>) {
    serve_pausing(store, 20).await
}

/// [`serve`], a caught-up feed waiting at most `feed_poll_millis`.
pub async fn serve_pausing(
    store: Arc<dyn LakeStore>,
    feed_poll_millis: u64,
) -> (SocketAddr, BTreeMap<String, ApiKey>) {
    let (addr, keys, _) = serve_hosting(store, feed_poll_millis, Vec::new()).await;
    (addr, keys)
}

/// [`serve_pausing`], letting `hosts` forward to it; answer the server's
/// task too, which a test may end.
pub async fn serve_hosting(
    store: Arc<dyn LakeStore>,
    feed_poll_millis: u64,
    hosts: Vec<HostEntry>,
) -> (
    SocketAddr,
    BTreeMap<String, ApiKey>,
    tokio::task::JoinHandle<()>,
) {
    let cast = cast(store.lake());
    let entries = cast
        .iter()
        .map(|p| Entry {
            name: p.id.clone(),
            kind: p.kind,
            id: p.id.clone(),
            lakes: Vec::new(),
            grants: p.grants.clone(),
            api_keys: vec![format!("k-{}", p.id)],
        })
        .collect();
    let keys = cast
        .iter()
        .map(|p| (p.id.clone(), ApiKey::from(format!("k-{}", p.id))))
        .collect();
    let open = Arc::new(
        move |_: &LakeId| -> lakelands_api::Result<Arc<dyn LakeStore>> { Ok(store.clone()) },
    );
    let config = HttpConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: Vec::new(),
        session_idle_secs: 1800,
        feed_poll_millis,
        feed_floor_millis: 25,
        workers: None,
        metrics: None,
        hosts,
        bounds: Default::default(),
    };
    let server = serve_http(config, Arc::new(StaticResolver::new(entries)), open)
        .await
        .expect("the door serves");
    let addr = server.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = server.run().await;
    });
    (addr, keys, task)
}

/// The configuration of a client for a lake at `addr`.
pub fn config(addr: SocketAddr, lake: &LakeId, keys: BTreeMap<String, ApiKey>) -> RemoteConfig {
    RemoteConfig {
        url: format!("http://{addr}/"),
        lake: lake.clone(),
        keys,
        feed_key: Some("owner".into()),
        ca_file: None,
        timeout_secs: 30,
        max_answer_bytes: lakelands_client::DEFAULT_MAX_ANSWER_BYTES,
        limits: Limits::default(),
    }
}

/// A client for a lake at `addr`, reading the feed as its owner.
pub fn remote(addr: SocketAddr, lake: &LakeId, keys: BTreeMap<String, ApiKey>) -> RemoteLake {
    RemoteLake::connect(config(addr, lake, keys)).expect("the client is configured")
}

/// A fresh SQLite lake under the test target directory.
pub async fn sqlite_lake(lake: &str) -> Arc<dyn LakeStore> {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("door-checks-client")
        .join(lake);
    let _ = std::fs::remove_dir_all(&dir);
    let seams = Seams {
        engines: vec![Arc::new(lakelands_engine_sqlite::SqliteOpener)],
        ..Seams::default()
    };
    lakelands_store::open(Location::sqlite(lake, dir), seams, OpenMode::Create)
        .await
        .expect("the lake opens")
}

/// A wrapper on loopback in front of the server at `upstream` that plays
/// a server older than the set-rule flags: an ingest carrying the flag
/// is answered `no_parameter` and never reaches the server; every other
/// request is passed on with its bytes unchanged, but for
/// `connection: close`, which makes each connection one request, so each
/// request's line is read here.
pub async fn older_in_front(
    upstream: SocketAddr,
) -> (SocketAddr, Arc<lakelands_door_checks::walks::Heard>) {
    use lakelands_door_checks::walks::{Heard, is_ingest, older_refusal, older_refuses};
    use std::sync::atomic::Ordering;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let heard = Arc::new(Heard::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = heard.clone();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let heard = seen.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut b = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if client.read(&mut b).await.unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(b[0]);
                }
                let text = String::from_utf8_lossy(&head).into_owned();
                let line = text.lines().next().unwrap_or_default();
                if is_ingest(line) {
                    heard.ingests.fetch_add(1, Ordering::SeqCst);
                }
                if older_refuses(line) {
                    heard.flagged.fetch_add(1, Ordering::SeqCst);
                    let (_, body) = older_refusal();
                    let reply = format!(
                        "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = client.write_all(reply.as_bytes()).await;
                    let _ = client.shutdown().await;
                    // Let the caller finish sending its body.
                    let _ = tokio::io::copy(&mut client, &mut tokio::io::sink()).await;
                    return;
                }
                let Ok(mut server) = tokio::net::TcpStream::connect(upstream).await else {
                    return;
                };
                head.truncate(head.len() - 2);
                head.extend_from_slice(b"connection: close\r\n\r\n");
                if server.write_all(&head).await.is_err() {
                    return;
                }
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            });
        }
    });
    (addr, heard)
}
