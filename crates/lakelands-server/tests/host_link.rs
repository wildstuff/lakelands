//! The link between hosts over REST (lakelands#1394): a host's key acts
//! for the principal `Lakelands-Principal` names, within that
//! principal's grants and the hosts' configuration, and carries the
//! write context `Lakelands-Context` gives; a principal's key that sends
//! either header is refused, so no caller sets a context or acts as
//! another.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use common::Backend;
use lakelands_api::LakeStore;
use lakelands_api::location::Limits;
use lakelands_server::{HostEntry, HttpConfig, serve_http};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// A wait for an answer that should come: past it, a hang is a failure.
const WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The fixture lake served beside two hosts: `any`, for every principal,
/// and `narrow`, for the clerk alone.
async fn serve() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let store = common::lake_with(Backend::Memory, Limits::default()).await;
    let open = Arc::new(
        move |_: &lakelands_api::LakeId| -> lakelands_api::Result<Arc<dyn LakeStore>> {
            Ok(store.clone())
        },
    );
    let host = |id: &str, principals: Option<Vec<String>>| HostEntry {
        id: id.into(),
        keys: vec![format!("h-{id}")],
        lakes: vec!["finance".into()],
        principals,
    };
    let config = HttpConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: Vec::new(),
        session_idle_secs: 1800,
        feed_poll_millis: 20,
        feed_floor_millis: 25,
        workers: None,
        metrics: None,
        hosts: vec![
            host("any", None),
            host("narrow", Some(vec!["clerk".into()])),
        ],
        bounds: Default::default(),
    };
    let server = serve_http(config, common::resolver(), open).await.unwrap();
    let addr = server.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = server.run().await;
    });
    (addr, task)
}

/// `GET /lakes/finance/describe` with `key` and `headers`: the status
/// and the body.
async fn describe(addr: SocketAddr, key: &str, headers: &[&str]) -> (u16, String) {
    let mut head = format!(
        "GET /lakes/finance/describe HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         authorization: Bearer {key}\r\n"
    );
    for h in headers {
        head.push_str(h);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(WAIT, stream.read_to_end(&mut raw))
        .await
        .expect("an answer within the wait")
        .unwrap();
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let status = raw.split(' ').nth(1).unwrap().parse().unwrap();
    let body = raw.split_once("\r\n\r\n").unwrap().1.to_owned();
    (status, body)
}

#[tokio::test]
async fn a_host_acts_for_the_principal_it_names_and_no_caller_does() {
    let (addr, task) = serve().await;
    let context = r#"lakelands-context: {"origin":"direct","depth":0}"#;
    let cases: [(&str, &[&str], u16, &str); 9] = [
        ("h-any", &["lakelands-principal: clerk"], 200, ""),
        ("h-any", &["lakelands-principal: owner", context], 200, ""),
        ("h-narrow", &["lakelands-principal: clerk"], 200, ""),
        (
            "h-narrow",
            &["lakelands-principal: owner"],
            403,
            "not_granted",
        ),
        (
            "h-any",
            &["lakelands-principal: nobody"],
            403,
            "not_granted",
        ),
        ("h-any", &[], 400, "no_forwarded_principal"),
        (
            "h-any",
            &["lakelands-principal: clerk", "lakelands-context: {"],
            400,
            "forwarded_context_form",
        ),
        (
            "k-clerk",
            &["lakelands-principal: owner"],
            400,
            "host_header_from_caller",
        ),
        ("k-clerk", &[context], 400, "host_header_from_caller"),
    ];
    for (key, headers, status, reason) in cases {
        let (answered, body) = describe(addr, key, headers).await;
        assert!(
            answered == status && body.contains(reason),
            "{key} with {headers:?} answered {answered} {body}, not {status} {reason}"
        );
    }
    task.abort();
}

/// `GET /lakes/finance/feed?from=0` with `key` and `principal` named: the
/// status and, when it streams, the id of its first event.
async fn feed_opened(addr: SocketAddr, key: &str, principal: &str) -> (u16, Option<u64>) {
    let head = format!(
        "GET /lakes/finance/feed?from=0 HTTP/1.1\r\nhost: {addr}\r\n\
         authorization: Bearer {key}\r\nlakelands-principal: {principal}\r\n\r\n"
    );
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    let mut buf = [0; 4096];
    // A refusal ends with its head and body; a stream goes on.
    while !String::from_utf8_lossy(&raw).contains("\nid: ")
        && !(raw.starts_with(b"HTTP/1.1 4") && raw.windows(4).any(|w| w == b"\r\n\r\n"))
    {
        let n = tokio::time::timeout(WAIT, stream.read(&mut buf))
            .await
            .expect("an answer within the wait")
            .unwrap();
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let status = raw.split(' ').nth(1).unwrap().parse().unwrap();
    let id = raw
        .split_once("id: ")
        .and_then(|(_, r)| r.lines().next()?.trim().parse().ok());
    (status, id)
}

/// A host's feed read is judged as the principal it names: the clerk's
/// stream starts where the clerk's own feed does, the owner's at the log's
/// start, and a principal the host may not name is refused.
#[tokio::test]
async fn a_hosts_feed_is_read_as_the_principal_it_names() {
    let (addr, task) = serve().await;
    assert_eq!(feed_opened(addr, "h-any", "owner").await, (200, Some(0)));
    let (status, first) = feed_opened(addr, "h-any", "clerk").await;
    assert_eq!(status, 200);
    assert!(
        first.is_some_and(|id| id > 0),
        "judged: starts at {first:?}"
    );
    let (status, _) = feed_opened(addr, "h-narrow", "clerk").await;
    assert_eq!(status, 200);
    assert_eq!(feed_opened(addr, "h-narrow", "owner").await.0, 403);
    assert_eq!(feed_opened(addr, "h-any", "nobody").await.0, 403);
    task.abort();
}
