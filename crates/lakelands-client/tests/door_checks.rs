//! The door checks, run unchanged on a lake reached over the REST door:
//! a fresh in-memory store per check, served by `serve_http` on
//! loopback, with a resolver whose entries are the checks' cast, each
//! principal with its grants and the key `k-<id>`, and a `RemoteLake`
//! keyed by those ids, and the statement checks through its `cypher`
//! over the route; the `cypher` tool's checks hold the MCP door's
//! session over the same store against that route. The checks that call a host operation, and those
//! that read where one in-process feed poll stops (`in_process_feed`),
//! are marked so in `door_checks!` and are ignored here, each saying why.

mod common;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use lakelands_api::id::Cursor;
use lakelands_api::location::Limits;
use lakelands_api::{Error, LakeStore, Params, Principal, ReadAt};
use lakelands_client::RemoteLake;
use lakelands_door_checks::statements::{Statements, Tools};
use lakelands_server::Session;
use serde_json::{Value, json};

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a runtime")
    })
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    runtime().block_on(f)
}

/// A fresh lake name: every check gets its own lake.
fn fresh() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "finance-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn served() -> Arc<RemoteLake> {
    let store = block_on(common::memory_lake(&fresh(), Limits::default()));
    let (addr, keys) = block_on(common::serve(store.clone()));
    Arc::new(common::remote(addr, store.lake(), keys))
}

fn remote() -> Arc<dyn LakeStore> {
    served()
}

/// The statement door over REST: the client's `cypher`, answered as JSON.
struct OverRest(Arc<RemoteLake>);

#[async_trait]
impl Statements for OverRest {
    async fn cypher(
        &self,
        who: &Principal,
        statement: &str,
        params: &Params,
        at: ReadAt,
        cursor: Option<&Cursor>,
    ) -> Result<Value, Error> {
        let answer = self.0.cypher(who, statement, params, at, cursor).await?;
        Ok(serde_json::to_value(answer).expect("an answer is JSON"))
    }

    async fn enact(
        &self,
        who: &Principal,
        statement: &str,
        params: &Params,
        plan_id: &str,
    ) -> Result<Value, Error> {
        let answer = self.0.cypher_enact(who, statement, params, plan_id).await?;
        Ok(serde_json::to_value(answer).expect("an answer is JSON"))
    }
}

fn remote_with_statements() -> (Arc<dyn LakeStore>, Arc<dyn Statements>) {
    let lake = served();
    (lake.clone(), Arc::new(OverRest(lake)))
}

/// The MCP door's tools: a fresh session of the principal over the
/// store the route serves, for every request.
struct OverMcp(Arc<dyn LakeStore>);

impl OverMcp {
    async fn result(&self, who: &Principal, method: &str, params: Value) -> Value {
        let mut session = Session::new(self.0.clone(), who.clone(), false);
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let answer = session.handle(request).await.remove(0);
        let result = answer.get("result").cloned();
        result.unwrap_or_else(|| panic!("`{method}` is answered: {answer}"))
    }
}

#[async_trait]
impl Tools for OverMcp {
    async fn list(&self, who: &Principal) -> Vec<Value> {
        let listed = self.result(who, "tools/list", json!({})).await;
        serde_json::from_value(listed["tools"].clone()).expect("the tools")
    }

    async fn call(&self, who: &Principal, name: &str, arguments: Value) -> Result<Value, Error> {
        let params = json!({"name": name, "arguments": arguments});
        let answer = self.result(who, "tools/call", params).await;
        if answer["isError"] != json!(true) {
            return Ok(answer["structuredContent"].clone());
        }
        let error = answer["content"][1]["text"].as_str().unwrap_or_default();
        let error = serde_json::from_str(error);
        Err(error.unwrap_or_else(|e| panic!("a refused call carries its error ({e}): {answer}")))
    }
}

fn remote_with_tools() -> (Arc<dyn LakeStore>, Arc<dyn Statements>, Arc<dyn Tools>) {
    let store = block_on(common::memory_lake(&fresh(), Limits::default()));
    let (addr, keys) = block_on(common::serve(store.clone()));
    let lake = Arc::new(common::remote(addr, store.lake(), keys));
    (
        lake.clone(),
        Arc::new(OverRest(lake)),
        Arc::new(OverMcp(store)),
    )
}

lakelands_door_checks::door_checks!(remote, block_on, remote);
lakelands_door_checks::statement_checks!(remote_with_statements, block_on);
lakelands_door_checks::cypher_tool_checks!(remote_with_tools, block_on);

fn remote_with_search_tool() -> (Arc<dyn LakeStore>, Arc<dyn Tools>) {
    let (lake, _, tools) = remote_with_tools();
    (lake, tools)
}

lakelands_door_checks::search_field_checks!(remote_with_search_tool, block_on);

/// The `borrowed` door through the client (lakelands#1932): `shelf`
/// borrows `part` (keyed by `sku`) and `bin` (keyed by a field `lend` no
/// longer keys it by) of `lend`, both memory lakes behind one opener.
mod borrowed {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use lakelands_api::catalog::Resolved;
    use lakelands_api::error::{Case, Said, Situation};
    use lakelands_api::location::Limits;
    use lakelands_api::principal::{Grants, PrincipalKind};
    use lakelands_api::query::Search;
    use lakelands_api::read::{Find, Get};
    use lakelands_api::write::{Declaration, WriteOpts};
    use lakelands_api::{Error, LakeId, LakeStore, Principal, WriteContext};
    use lakelands_client::{ApiKey, RemoteLake};
    use lakelands_door_checks::checks::patch;
    use lakelands_server::resolver::{Entry, StaticResolver};
    use lakelands_server::{HttpConfig, serve_http};
    use serde_json::{Value, json};

    use super::{block_on, common};

    fn who(id: &str) -> Principal {
        Principal {
            kind: PrincipalKind::Human,
            id: id.into(),
            lake: "shelf".into(),
            grants: Grants::owner(),
        }
    }

    async fn declare(store: &dyn LakeStore, json: Value) {
        let d: Declaration = serde_json::from_value(json).unwrap();
        let mut owner = who("owner");
        owner.lake = store.lake().clone();
        let c = store.catalog(WriteContext::default());
        c.declare(&owner, d).await.unwrap();
    }

    /// `lend` with parts `p-1` and `p-2`, `p-2` retired, and bin `b-1`; `shelf`
    /// borrowing `part` and `bin`.
    async fn lakes() -> (Arc<dyn LakeStore>, Arc<dyn LakeStore>) {
        let lend = common::memory_lake("lend", Limits::default()).await;
        let text = |n: &str| json!({"name": n, "type": {"kind": "text"}, "searchable": true});
        for (ty, a, b) in [("part", "sku", "name"), ("bin", "code", "id")] {
            declare(
                lend.as_ref(),
                json!({"declare": "type", "name": ty,
                "fields": [text(a), text(b)], "key": [a]}),
            )
            .await;
        }
        let mut owner = who("owner");
        owner.lake = lend.lake().clone();
        let c = lend.catalog(WriteContext::default());
        let rows = [
            ("part", "p-1", "sku", "bolt"),
            ("part", "p-2", "sku", "nut"),
        ];
        for (ty, key, by, value) in rows.into_iter().chain([("bin", "b-1", "code", "i-1")]) {
            let other = if ty == "part" { "name" } else { "id" };
            let fields = patch(&[(by, json!(key)), (other, json!(value))]);
            let (ty, key) = (&ty.into(), &key.into());
            c.upsert(&owner, ty, key, fields, WriteOpts::default())
                .await
                .unwrap();
        }
        c.retire(&owner, &"part".into(), &"p-2".into(), WriteOpts::default())
            .await
            .unwrap();
        let shelf = common::memory_lake("shelf", Limits::default()).await;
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

    /// A client of `shelf` for `owner` (in both lakes) and `shelver` (in
    /// `shelf` alone), served with `lend` among the lakes or not.
    async fn client(lend: Option<Arc<dyn LakeStore>>, shelf: Arc<dyn LakeStore>) -> RemoteLake {
        let entry = |name: &str, lakes: &[&str]| Entry {
            name: name.into(),
            kind: PrincipalKind::Human,
            id: name.into(),
            lakes: lakes.iter().map(|l| (*l).into()).collect(),
            grants: Grants::owner(),
            api_keys: vec![format!("k-{name}")],
        };
        let resolver = StaticResolver::new(vec![
            entry("owner", &["lend", "shelf"]),
            entry("shelver", &["shelf"]),
        ]);
        let lakes: BTreeMap<LakeId, Arc<dyn LakeStore>> = (lend.into_iter())
            .chain([shelf])
            .map(|s| (s.lake().clone(), s))
            .collect();
        let open = Arc::new(
            move |lake: &LakeId| -> lakelands_api::Result<Arc<dyn LakeStore>> {
                (lakes.get(lake).cloned()).ok_or_else(|| {
                    Error::unavailable(Situation::NotServed {
                        lake: lake.to_string(),
                    })
                })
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
            hosts: Vec::new(),
            bounds: Default::default(),
        };
        let server = serve_http(config, Arc::new(resolver), open).await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = server.run().await;
        });
        let keys = ["owner", "shelver"]
            .map(|id| (id.to_string(), ApiKey::from(format!("k-{id}"))))
            .into();
        common::remote(addr, &"shelf".into(), keys)
    }

    fn code(r: &Resolved) -> Option<&Case> {
        match r {
            Resolved::Unresolved(Said { case, .. }) => Some(case),
            Resolved::Record(_) => None,
        }
    }

    #[test]
    fn a_borrowed_type_round_trips_through_the_client() {
        block_on(async {
            let (lend, shelf) = lakes().await;
            let c = client(Some(lend.clone()), shelf).await;
            let (owner, part) = (who("owner"), "part".into());
            let head = lend.head().await.unwrap();
            let get = Get {
                key: "p-1".into(),
                with_meta: false,
                params: Default::default(),
                at: Default::default(),
            };
            let got = c.borrowed_get(&owner, &part, get).await.unwrap();
            assert_eq!(got.data.key.as_str(), "p-1");
            assert_eq!(got.position, head, "the position is the lender's");
            let found = c.borrowed_find(&owner, &part, Find::default()).await;
            let rows = serde_json::to_value(found.unwrap().data).unwrap();
            assert_eq!(rows["rows"].as_array().map(Vec::len), Some(1), "{rows}");
            let search: Search =
                serde_json::from_value(json!({"type": "part", "mode": "lexical", "text": "bolt"}))
                    .unwrap();
            let hits = c.borrowed_search(&owner, &part, search).await.unwrap();
            assert_eq!(hits.data.hits.len(), 1);
            let keys = ["p-1".into(), "p-2".into()];
            let resolved = c.borrowed_resolve(&owner, &part, &keys, None).await;
            let resolved = resolved.unwrap().data;
            assert!(matches!(&resolved[0], Resolved::Record(r) if r.key.as_str() == "p-1"));
            assert!(
                matches!(code(&resolved[1]), Some(Case::BorrowedGone { key, .. }) if key.as_str() == "p-2"),
                "{resolved:?}"
            );
            let as_of = c
                .borrowed_resolve(&owner, &part, &keys[..1], Some(head))
                .await;
            assert_eq!(as_of.unwrap().data.len(), 1);
        });
    }

    #[test]
    fn the_lenders_answers_decode_as_the_closed_catalog_says_them() {
        block_on(async {
            let (lend, shelf) = lakes().await;
            let c = client(Some(lend), shelf.clone()).await;
            let keys = ["p-1".into()];
            let (owner, shelver, part, bin) =
                (who("owner"), who("shelver"), "part".into(), "bin".into());
            let shelver = c
                .borrowed_resolve(&shelver, &part, &keys, None)
                .await
                .unwrap()
                .data;
            assert!(
                matches!(code(&shelver[0]), Some(Case::BorrowedNotShown { .. })),
                "{shelver:?}"
            );
            let rekeyed = c
                .borrowed_resolve(&owner, &bin, &["i-1".into()], None)
                .await
                .unwrap_err();
            assert!(
                matches!(
                    rekeyed.case(),
                    Some(Said {
                        case: Case::BorrowedRekeyed { .. },
                        ..
                    })
                ),
                "{rekeyed:?}"
            );
            let alone = client(None, shelf).await;
            let unreachable = alone
                .borrowed_resolve(&owner, &part, &keys, None)
                .await
                .unwrap_err();
            assert!(
                matches!(
                    unreachable.situation(),
                    Some(Situation::LenderUnreachable { lake, .. }) if lake == "lend"
                ),
                "{unreachable:?}"
            );
        });
    }
}

/// A server older than the set-rule flags: a wrapper in front of the
/// real server refuses the flag `no_parameter` and passes the rest, on
/// each lake kind the road runs.
mod older_server {
    use std::sync::Arc;

    use lakelands_api::LakeStore;
    use lakelands_api::location::Limits;
    use lakelands_door_checks::walks::{
        OlderServer,
        an_older_server_refusing_a_set_rule_flag_is_not_asked_again_without_it as check,
    };

    use super::{block_on, common, fresh};

    async fn through_the_wrapper(store: Arc<dyn LakeStore>) -> OlderServer {
        let (upstream, keys) = common::serve(store.clone()).await;
        let (addr, heard) = common::older_in_front(upstream).await;
        let lake = Arc::new(common::remote(addr, store.lake(), keys));
        OlderServer { lake, heard }
    }

    #[test]
    fn on_memory() {
        block_on(async {
            let store = common::memory_lake(&fresh(), Limits::default()).await;
            check(through_the_wrapper(store).await).await;
        });
    }

    #[test]
    fn on_sqlite() {
        block_on(async {
            let store = common::sqlite_lake(&fresh()).await;
            check(through_the_wrapper(store).await).await;
        });
    }
}
