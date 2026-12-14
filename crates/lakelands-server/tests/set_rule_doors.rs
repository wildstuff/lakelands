//! A set rule broken at the end of a unit is refused at the JSON doors as
//! a `constraint_broken` is: over REST with the same status and a body
//! that adds the `parent`, over MCP as a tool error whose JSON names the
//! `constraint`, the `type` and the `parent` (`docs/decisions/124-*`).

mod common;

use common::wire::{Mcp, rest, serve};
use common::{BACKENDS, empty, owner, resolver};
use lakelands_door_checks::walks::ledger;

use serde_json::{Value, json};

#[tokio::test]
async fn a_broken_set_rule_is_refused_over_mcp_naming_constraint_type_and_parent() {
    for backend in BACKENDS {
        let f = ledger(empty(backend).await, true).await;
        let mut mcp = Mcp::open(f.store.clone(), owner()).await;
        let made = mcp
            .call(
                "entry_upsert",
                json!({"key": "E-1", "fields": {"memo": "m"}}),
            )
            .await;
        assert_eq!(made["isError"], json!(false), "{backend:?}: {made}");
        let got = mcp
            .call(
                "leg_upsert",
                json!({"key": "L-1", "fields": {"entry": "E-1", "amount": "5.00"}}),
            )
            .await;
        assert_eq!(got["isError"], json!(true), "{backend:?}: {got}");
        let text = got["content"][1]["text"].as_str().expect("the refusal");
        let body: Value = serde_json::from_str(text).unwrap();
        let refusal = &body["reason"];
        assert_eq!(
            refusal["code"],
            json!("set_rule_broken"),
            "{backend:?}: {got}"
        );
        assert_eq!(refusal["constraint"], json!("balanced"), "{got}");
        assert_eq!(refusal["type"], json!("leg"), "{got}");
        assert_eq!(
            refusal["parent"],
            json!({"type": "entry", "key": "E-1"}),
            "{got}"
        );
    }
}

#[tokio::test]
async fn a_broken_set_rule_answers_the_status_of_a_broken_constraint_over_rest() {
    for backend in BACKENDS {
        let f = ledger(empty(backend).await, true).await;
        let addr = serve(f.store.clone(), resolver()).await;
        let declared = json!({"declaration": {
            "declare": "type", "name": "cap",
            "fields": [{"name": "amount", "type": {"kind": "decimal"}}],
            "constraints": [{"name": "small", "holds": "amount < 10"}],
        }});
        let (s, b) = rest(addr, "k-owner", "POST", "schema/declare", Some(&declared)).await;
        assert_eq!(s, 200, "{backend:?}: {b}");
        let (s, b) = rest(
            addr,
            "k-owner",
            "PUT",
            "types/entry/records/E-1",
            Some(&json!({"memo": "m"})),
        )
        .await;
        assert_eq!(s, 200, "{backend:?}: {b}");

        let (plain_status, plain) = rest(
            addr,
            "k-owner",
            "PUT",
            "types/cap/records/C-1",
            Some(&json!({"amount": "50.00"})),
        )
        .await;
        let (set_status, set) = rest(
            addr,
            "k-owner",
            "PUT",
            "types/leg/records/L-1",
            Some(&json!({"entry": "E-1", "amount": "5.00"})),
        )
        .await;
        assert_eq!(
            plain["reason"]["code"],
            json!("constraint_broken"),
            "{backend:?}: {plain}"
        );
        assert_eq!(
            set["reason"]["code"],
            json!("set_rule_broken"),
            "{backend:?}: {set}"
        );
        assert_eq!(set_status, plain_status, "{plain} / {set}");
        assert_eq!(set_status, 422, "{set}");
        assert_eq!(set["reason"]["constraint"], json!("balanced"), "{set}");
        assert_eq!(set["reason"]["type"], json!("leg"), "{set}");
        assert_eq!(
            set["reason"]["parent"],
            json!({"type": "entry", "key": "E-1"}),
            "{set}"
        );
    }
}

/// A set rule read `each` group names the group in the REST body (127).
#[tokio::test]
async fn a_broken_set_rule_per_group_names_the_group_over_rest() {
    for backend in BACKENDS {
        let f = ledger(empty(backend).await, true).await;
        let addr = serve(f.store.clone(), resolver()).await;
        let declared = json!({"declaration": {
            "declare": "type", "name": "posting",
            "fields": [
                {"name": "entry", "type": {"kind": "reference", "target": "entry"}},
                {"name": "unit", "type": {"kind": "text"}},
                {"name": "amount", "type": {"kind": "decimal"}},
            ],
            "constraints": [{
                "name": "legs_balance_per_unit", "over": "entry", "each": "unit",
                "holds": "sum(amount) = 0",
            }],
        }});
        let (s, b) = rest(addr, "k-owner", "POST", "schema/declare", Some(&declared)).await;
        assert_eq!(s, 200, "{backend:?}: {b}");
        let (s, b) = rest(
            addr,
            "k-owner",
            "PUT",
            "types/entry/records/e-17",
            Some(&json!({"memo": "m"})),
        )
        .await;
        assert_eq!(s, 200, "{backend:?}: {b}");
        let (s, b) = rest(
            addr,
            "k-owner",
            "PUT",
            "types/posting/records/p-1",
            Some(&json!({"entry": "e-17", "unit": "u-2", "amount": "5.00"})),
        )
        .await;
        assert_eq!(s, 422, "{backend:?}: {b}");
        assert_eq!(b["reason"]["code"], json!("set_rule_broken"), "{b}");
        assert_eq!(b["reason"]["each"], json!("unit"), "{b}");
        assert_eq!(b["reason"]["group"], json!("u-2"), "{b}");
    }
}
