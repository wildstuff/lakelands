//! A write that asks to admit its breaches, at the JSON doors
//! (`docs/decisions/059-*`): REST takes the header, MCP offers no such
//! argument.

mod common;

use common::wire::{Mcp, rest, rest_saying, serve};
use common::{BACKENDS, empty, owner, resolver};
use lakelands_api::WriteContext;
use serde_json::{Value, json};

fn declarations() -> [Value; 2] {
    let bill = json!({"declare": "type", "name": "bill", "fields": [
        {"name": "paid", "type": {"kind": "number"}, "authority": "shared"},
    ], "constraints": [{"name": "small", "holds": "paid <= 10", "at_ingest": "admit"}]});
    let pay = json!({"declare": "verb", "name": "pay", "on": "bill", "risk": "low",
        "effect": "write", "set": [{"field": "paid", "value": "paid + 1"}]});
    [bill, pay]
}

#[tokio::test]
async fn a_write_asks_to_admit_its_breaches_over_rest() {
    for backend in BACKENDS {
        let addr = serve(empty(backend).await, resolver()).await;
        for d in declarations() {
            let d = json!({"declaration": d});
            let (s, b) = rest(addr, "k-owner", "POST", "schema/declare", Some(&d)).await;
            assert_eq!(s, 200, "{backend:?}: {b}");
        }
        let go = async |method: &str, route: &str, asks: &str, body: Value| {
            rest_saying(addr, "k-owner", method, route, asks, Some(&body)).await
        };
        let ask = "admit-breaches: true\r\n";
        let (put, paid) = ("types/bill/records/b1", json!({"paid": 11}));
        for unasked in ["", "admit-breaches: false\r\n"] {
            let (s, b) = go("PUT", put, unasked, paid.clone()).await;
            assert_eq!(s, 422, "{backend:?}: {b}");
            assert_eq!(b["reason"]["code"], "constraint_broken", "{b}");
        }
        let (s, b) = go("PUT", put, "admit-breaches: yes\r\n", paid.clone()).await;
        assert_eq!(
            (s, &b["reason"]["code"]),
            (400, &json!("not_one_of")),
            "{b}"
        );
        assert!(b.to_string().contains("Admit-Breaches"), "{backend:?}: {b}");
        let (s, b) = go("PUT", put, ask, paid).await;
        assert_eq!((s, &b["breaches"]), (200, &json!(["small"])), "{b}");
        let (s, b) = go("POST", "verbs/pay/b1", ask, json!({})).await;
        assert_eq!((s, &b["breaches"]), (200, &json!(["small"])), "{b}");
        let (s, b) = go("PUT", put, ask, json!({"paid": 9})).await;
        assert_eq!((s, b.get("breaches")), (200, None), "{b}");
    }
}

#[tokio::test]
async fn no_tool_takes_the_ask_over_mcp() {
    for backend in BACKENDS {
        let store = empty(backend).await;
        let catalog = store.catalog(WriteContext::default());
        for d in declarations() {
            let d = serde_json::from_value(d).expect("a declaration");
            catalog.declare(&owner(), d).await.unwrap();
        }
        let mut mcp = Mcp::open(store, owner()).await;
        for (tool, args) in [
            ("bill_upsert", json!({"key": "b1", "fields": {"paid": 11}})),
            ("pay", json!({"key": "b1"})),
        ] {
            let mut asked = args;
            asked["admit_breaches"] = json!(true);
            let got = mcp.call(tool, asked).await;
            assert_eq!(got["isError"], json!(true), "{backend:?} {tool}: {got}");
            assert!(got.to_string().contains("admit_breaches"), "{tool}: {got}");
        }
    }
}
