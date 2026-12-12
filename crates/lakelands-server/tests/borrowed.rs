//! The `borrowed` door (lakelands#1932): a type a lake borrows, read over
//! REST and MCP-HTTP in the lake that lends it, as the caller's own
//! credential resolves there. Two memory lakes stand behind one opener:
//! `lend` keeps `part` (keyed by `sku`) and `bin` (keyed by `code`);
//! `shelf` borrows `part` keyed as the lender keys it, and `bin` keyed by
//! a field the lender no longer keys it by.

mod common;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use lakelands_api::error::Situation;
use lakelands_api::location::Limits;
use lakelands_api::principal::{Grants, PrincipalKind};
use lakelands_api::write::{Declaration, WriteOpts};
use lakelands_api::{Error, LakeId, LakeStore, Location, Principal, WriteContext};
use lakelands_door_checks::checks::patch;
use lakelands_server::resolver::{Entry, StaticResolver};
use lakelands_server::{HostEntry, HttpConfig, serve_http};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// A wait for an answer that should come: past it, a hang is a failure.
const WAIT: Duration = Duration::from_secs(60);

/// What the opener says when it cannot open the lender; the caller never
/// reads it.
const CAUSE: &str = "lend is held by another daemon";

/// The lender's `max_limit`: a `resolve` of more keys is too large.
const MAX: u32 = 3;

fn owner(lake: &str) -> Principal {
    Principal {
        kind: PrincipalKind::Human,
        id: "owner".into(),
        lake: lake.into(),
        grants: Grants::owner(),
    }
}

async fn open(lake: &str, limits: Limits) -> Arc<dyn LakeStore> {
    let seams = lakelands_api::seam::Seams {
        engines: vec![Arc::new(lakelands_engine_mem::MemoryOpener::new())],
        ..Default::default()
    };
    let location = Location {
        limits,
        ..Location::memory(lake)
    };
    let create = lakelands_api::engine::OpenMode::Create;
    lakelands_store::open(location, seams, create)
        .await
        .expect("the memory lake opens")
}

async fn declare(store: &dyn LakeStore, json: Value) {
    let d: Declaration = serde_json::from_value(json).unwrap();
    let who = owner(store.lake().as_str());
    let c = store.catalog(WriteContext::default());
    c.declare(&who, d).await.unwrap();
}

async fn upsert(store: &dyn LakeStore, ty: &str, key: &str, fields: &[(&str, Value)]) {
    let who = owner(store.lake().as_str());
    let c = store.catalog(WriteContext::default());
    let (ty, key) = (&ty.into(), &key.into());
    c.upsert(&who, ty, key, patch(fields), WriteOpts::default())
        .await
        .unwrap();
}

/// `lend` with three parts, `p-3` retired, and one bin; `shelf`
/// borrowing both types.
async fn lakes() -> (Arc<dyn LakeStore>, Arc<dyn LakeStore>) {
    let lend = open(
        "lend",
        Limits {
            max_limit: MAX,
            ..Limits::default()
        },
    )
    .await;
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}, "searchable": true});
    declare(
        lend.as_ref(),
        json!({"declare": "type", "name": "part",
        "fields": [text("sku"), text("name")], "key": ["sku"]}),
    )
    .await;
    declare(
        lend.as_ref(),
        json!({"declare": "type", "name": "bin",
        "fields": [text("code"), text("id")], "key": ["code"]}),
    )
    .await;
    for (sku, name) in [("p-1", "bolt"), ("p-2", "nut"), ("p-3", "washer")] {
        upsert(
            lend.as_ref(),
            "part",
            sku,
            &[("sku", json!(sku)), ("name", json!(name))],
        )
        .await;
    }
    upsert(
        lend.as_ref(),
        "bin",
        "b-1",
        &[("code", json!("b-1")), ("id", json!("i-1"))],
    )
    .await;
    let (who, c) = (owner("lend"), lend.catalog(WriteContext::default()));
    c.retire(&who, &"part".into(), &"p-3".into(), WriteOpts::default())
        .await
        .unwrap();
    let shelf = open("shelf", Limits::default()).await;
    for (ty, by) in [("part", "sku"), ("bin", "id")] {
        declare(
            shelf.as_ref(),
            json!({"declare": "borrow", "name": ty, "lender": "lend",
            "key": [{"name": by, "kind": "text"}]}),
        )
        .await;
    }
    (lend, shelf)
}

/// `owner` (key `k-owner`) in both lakes; `shelver` (key `k-shelf`) in
/// `shelf` alone.
fn resolver() -> Arc<StaticResolver> {
    let entry = |name: &str, lakes: &[&str], key: &str| Entry {
        name: name.into(),
        kind: PrincipalKind::Human,
        id: name.into(),
        lakes: lakes.iter().map(|l| (*l).into()).collect(),
        grants: Grants::owner(),
        api_keys: vec![key.into()],
    };
    Arc::new(StaticResolver::new(vec![
        entry("owner", &["lend", "shelf"], "k-owner"),
        entry("shelver", &["shelf"], "k-shelf"),
    ]))
}

/// Serve `lakes`, a lake not among them failing to open with [`CAUSE`];
/// host `h` (key `h-shelf`) holds `shelf` alone.
async fn serve(lakes: &[&Arc<dyn LakeStore>]) -> SocketAddr {
    let lakes: BTreeMap<LakeId, Arc<dyn LakeStore>> = lakes
        .iter()
        .map(|s| (s.lake().clone(), Arc::clone(s)))
        .collect();
    let open = Arc::new(
        move |lake: &LakeId| -> lakelands_api::Result<Arc<dyn LakeStore>> {
            lakes
                .get(lake)
                .cloned()
                .ok_or_else(|| Error::unavailable(Situation::NotServed { lake: CAUSE.into() }))
        },
    );
    let config = HttpConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: Vec::new(),
        session_idle_secs: 1800,
        feed_poll_millis: 20,
        feed_floor_millis: 25,
        workers: None,
        metrics: None,
        hosts: vec![HostEntry {
            id: "h".into(),
            keys: vec!["h-shelf".into()],
            lakes: vec!["shelf".into()],
            principals: None,
        }],
        bounds: Default::default(),
    };
    let server = serve_http(config, resolver(), open).await.unwrap();
    let addr = server.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = server.run().await;
    });
    addr
}

/// One answer: its status, its head and its body.
struct Answer {
    status: u16,
    head: String,
    body: Value,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|l| {
            let (n, v) = l.split_once(':')?;
            n.eq_ignore_ascii_case(name).then(|| v.trim())
        })
    }

    /// The codes said anywhere in the body, in order.
    fn codes(&self) -> Vec<String> {
        fn walk(v: &Value, out: &mut Vec<String>) {
            match v {
                Value::Object(m) => {
                    if let Some(Value::String(c)) = m.get("code") {
                        out.push(c.clone());
                    }
                    m.values().for_each(|v| walk(v, out));
                }
                Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        walk(&self.body, &mut out);
        out
    }
}

/// `method` on `shelf`'s `route` with `headers`, and a JSON body when
/// given.
async fn http(
    addr: SocketAddr,
    method: &str,
    route: &str,
    headers: &[&str],
    body: Option<&Value>,
) -> Answer {
    let body = body.map(Value::to_string).unwrap_or_default();
    let mut request = format!(
        "{method} /lakes/shelf/{route} HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         content-type: application/json\r\naccept: application/json\r\n\
         content-length: {}\r\n",
        body.len()
    );
    for h in headers {
        request.push_str(h);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    request.push_str(&body);
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(WAIT, stream.read_to_end(&mut raw))
        .await
        .expect("an answer within the wait")
        .unwrap();
    let raw = String::from_utf8(raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    Answer {
        status: head.split(' ').nth(1).unwrap().parse().unwrap(),
        head: head.to_owned(),
        body: serde_json::from_str(body).unwrap_or(Value::Null),
    }
}

/// `method` on a borrowed route with `key`.
async fn rest(
    addr: SocketAddr,
    key: &str,
    method: &str,
    route: &str,
    body: Option<Value>,
) -> Answer {
    let auth = format!("authorization: Bearer {key}");
    http(addr, method, route, &[&auth], body.as_ref()).await
}

/// A `resolve` of `keys` with `key`.
async fn resolve(addr: SocketAddr, key: &str, keys: &[&str]) -> Answer {
    let body = json!({"keys": keys});
    rest(addr, key, "POST", "borrowed/part/resolve", Some(body)).await
}

/// What each entry of a resolve's answer is: the record's key, or the
/// code said.
fn entries(data: &Value) -> Vec<String> {
    let entry = |e: &Value| match (&e["record"], &e["unresolved"]) {
        (Value::Object(r), _) => r["key"].as_str().unwrap_or_default().to_owned(),
        (_, Value::Object(s)) => s["code"].as_str().unwrap_or_default().to_owned(),
        _ => format!("{e}"),
    };
    data.as_array()
        .expect("an array of entries")
        .iter()
        .map(entry)
        .collect()
}

/// An MCP-HTTP session of `key`'s on `shelf`.
struct Mcp {
    addr: SocketAddr,
    key: String,
    sid: String,
    id: u64,
}

impl Mcp {
    async fn open(addr: SocketAddr, key: &str) -> Mcp {
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "borrowed", "version": "0"}}});
        let auth = format!("authorization: Bearer {key}");
        let a = http(addr, "POST", "mcp", &[&auth], Some(&init)).await;
        assert_eq!(a.status, 200, "{}", a.body);
        let sid = a.header("mcp-session-id").expect("a session").to_owned();
        Mcp {
            addr,
            key: key.into(),
            sid,
            id: 1,
        }
    }

    /// Call a tool: its `result`.
    async fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": self.id, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments}});
        let auth = format!("authorization: Bearer {}", self.key);
        let sid = format!("mcp-session-id: {}", self.sid);
        let version = "mcp-protocol-version: 2025-06-18";
        let a = http(
            self.addr,
            "POST",
            "mcp",
            &[&auth, &sid, version],
            Some(&msg),
        )
        .await;
        assert_eq!(a.status, 200, "{}", a.body);
        a.body["result"].clone()
    }
}

#[tokio::test]
async fn a_borrowed_type_is_read_in_its_lender_over_rest() {
    let (lend, shelf) = lakes().await;
    let addr = serve(&[&lend, &shelf]).await;
    let lend_head = lend.head().await.unwrap().0;
    let shelf_head = shelf.head().await.unwrap().0;
    assert_ne!(lend_head, shelf_head, "the two heads apart");

    let a = rest(addr, "k-owner", "GET", "borrowed/part/records/p-1", None).await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.body["data"]["key"], json!("p-1"), "{}", a.body);
    assert_eq!(a.body["position"], json!(lend_head), "{}", a.body);
    assert!(a.header("etag").is_none(), "a borrowed get sends no ETag");
    // The header names the lake addressed; the body the lender's position.
    assert_eq!(
        a.header("lakelands-position"),
        Some(&*shelf_head.to_string())
    );

    let a = rest(
        addr,
        "k-owner",
        "GET",
        "borrowed/part/records?limit=1",
        None,
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.body["position"], json!(lend_head), "{}", a.body);
    assert_eq!(
        a.body["data"]["rows"].as_array().map(Vec::len),
        Some(1),
        "{}",
        a.body
    );

    let search = json!({"mode": "lexical", "text": "bolt"});
    let a = rest(
        addr,
        "k-owner",
        "POST",
        "borrowed/part/search",
        Some(search),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert!(a.body.to_string().contains("p-1"), "{}", a.body);

    let a = resolve(addr, "k-owner", &["p-1", "p-3", "p-9"]).await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.body["position"], json!(lend_head), "{}", a.body);
    let found = entries(&a.body["data"]);
    assert_eq!(
        found,
        ["p-1", "borrowed_gone", "borrowed_gone"],
        "{}",
        a.body
    );
}

#[tokio::test]
async fn what_the_lender_does_not_show_or_cannot_answer_is_said_as_it_answers() {
    let (lend, shelf) = lakes().await;
    let addr = serve(&[&lend, &shelf]).await;

    // A caller the lender does not know is not shown the type.
    let a = resolve(addr, "k-shelf", &["p-1", "p-2"]).await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(
        entries(&a.body["data"]),
        ["borrowed_not_shown"; 2],
        "{}",
        a.body
    );

    // A host that does not hold the lender: as if the caller were unknown
    // there.
    let forwarded = [
        "authorization: Bearer h-shelf",
        "lakelands-principal: owner",
    ];
    let body = json!({"keys": ["p-1"]});
    let a = http(
        addr,
        "POST",
        "borrowed/part/resolve",
        &forwarded,
        Some(&body),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(
        entries(&a.body["data"]),
        ["borrowed_not_shown"],
        "{}",
        a.body
    );

    // The lender keys `bin` otherwise: the whole call is refused, `invalid`
    // as REST answers every refusal of that kind.
    let a = rest(
        addr,
        "k-owner",
        "POST",
        "borrowed/bin/resolve",
        Some(json!({"keys": ["i-1"]})),
    )
    .await;
    assert_eq!(a.status, 422, "{}", a.body);
    assert_eq!(
        a.codes().first().map(String::as_str),
        Some("borrowed_rekeyed"),
        "{}",
        a.body
    );

    // More keys than the lender's page holds.
    let a = resolve(addr, "k-owner", &["p-1"; MAX as usize + 1]).await;
    assert_eq!(a.status, 422, "{}", a.body);
    assert!(a.body.to_string().contains("too_large"), "{}", a.body);

    // An argument no read takes.
    let a = rest(
        addr,
        "k-owner",
        "GET",
        "borrowed/part/records?bogus=1",
        None,
    )
    .await;
    assert_eq!(a.status, 400, "{}", a.body);
    let a = rest(
        addr,
        "k-owner",
        "POST",
        "borrowed/part/resolve",
        Some(json!({"keys": [], "bogus": 1})),
    )
    .await;
    assert_eq!(a.status, 400, "{}", a.body);

    // A type the lake does not borrow.
    let a = rest(addr, "k-owner", "GET", "borrowed/nope/records/p-1", None).await;
    assert_eq!(a.status, 404, "{}", a.body);

    // The lender cannot be opened: unreachable, the cause kept from the
    // caller (borrowed.rs writes it to the log).
    let alone = serve(&[&shelf]).await;
    let a = resolve(alone, "k-owner", &["p-1"]).await;
    assert_eq!(a.status, 503, "{}", a.body);
    assert_eq!(
        a.codes().first().map(String::as_str),
        Some("lender_unreachable"),
        "{}",
        a.body
    );
    assert!(!a.body.to_string().contains(CAUSE), "{}", a.body);
    let a = rest(alone, "k-owner", "GET", "borrowed/part/records/p-1", None).await;
    assert_eq!(a.status, 503, "{}", a.body);
}

#[tokio::test]
async fn a_borrowed_type_is_read_over_mcp_unpinned() {
    let (lend, shelf) = lakes().await;
    let addr = serve(&[&lend, &shelf]).await;
    let mut s = Mcp::open(addr, "k-owner").await;
    let pinned = s.call("pin", json!({})).await;
    assert!(pinned["isError"] != json!(true), "{pinned}");

    // The lender moves past the pin; the borrowed read sees its head.
    upsert(
        lend.as_ref(),
        "part",
        "p-1",
        &[("name", json!("long bolt"))],
    )
    .await;
    let head = lend.head().await.unwrap().0;
    let r = s
        .call(
            "borrowed",
            json!({"type": "part", "read": "get", "key": "p-1"}),
        )
        .await;
    assert!(r["isError"] != json!(true), "{r}");
    assert!(r.to_string().contains("long bolt"), "no pin applies: {r}");
    assert!(
        r.to_string().contains(&format!("\"position\":{head}")),
        "{r}"
    );

    let r = s
        .call(
            "borrowed",
            json!({"type": "part", "read": "resolve", "keys": ["p-2", "p-3"]}),
        )
        .await;
    let shown = r.to_string();
    assert!(
        shown.contains("p-2") && shown.contains("borrowed_gone"),
        "{r}"
    );

    let r = s
        .call(
            "borrowed",
            json!({"type": "part", "read": "find", "limit": 2}),
        )
        .await;
    assert!(r["isError"] != json!(true), "{r}");
    let r = s
        .call(
            "borrowed",
            json!({"type": "part", "read": "search", "mode": "lexical", "text": "nut"}),
        )
        .await;
    assert!(
        r["isError"] != json!(true) && r.to_string().contains("p-2"),
        "{r}"
    );

    let r = s
        .call(
            "borrowed",
            json!({"type": "part", "read": "get", "key": "p-1", "bogus": 1}),
        )
        .await;
    assert_eq!(r["isError"], json!(true), "{r}");

    let r = s
        .call(
            "borrowed",
            json!({"type": "bin", "read": "resolve", "keys": ["i-1"]}),
        )
        .await;
    assert!(
        r["isError"] == json!(true) && r.to_string().contains("borrowed_rekeyed"),
        "{r}"
    );

    let mut n = Mcp::open(addr, "k-shelf").await;
    let r = n
        .call(
            "borrowed",
            json!({"type": "part", "read": "resolve", "keys": ["p-1"]}),
        )
        .await;
    assert!(r.to_string().contains("borrowed_not_shown"), "{r}");

    let alone = serve(&[&shelf]).await;
    let mut u = Mcp::open(alone, "k-owner").await;
    let r = u
        .call(
            "borrowed",
            json!({"type": "part", "read": "get", "key": "p-1"}),
        )
        .await;
    let said = r.to_string();
    assert!(
        r["isError"] == json!(true) && said.contains("lender_unreachable"),
        "{r}"
    );
    assert!(!said.contains(CAUSE), "{r}");
}
