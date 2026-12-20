//! A write by `by` at the JSON doors (`docs/decisions/133-*`): it lands on
//! the record that holds the values, and each of its refusals is answered
//! over REST with its status and case, over MCP as a tool error.

mod common;

use common::wire::{Mcp, rest, serve};
use common::{BACKENDS, empty, owner, resolver};

use serde_json::{Value, json};

fn acct(unique: bool) -> Value {
    let mut d = json!({"declare": "type", "name": "acct", "fields": [
        {"name": "code", "type": {"kind": "text"}},
        {"name": "mail", "type": {"kind": "text"}},
    ]});
    if unique {
        d["unique"] = json!([
            {"name": "by_code", "fields": ["code"]},
            {"name": "by_mail", "fields": ["mail"]},
        ]);
    }
    d
}

/// Each refused write by `by`: the key sent, the patch, and its case.
fn refused() -> [(&'static str, Value, &'static str); 3] {
    [
        ("h3", json!({"mail": "c@x"}), "address_incomplete"),
        ("h1", json!({"code": "Z"}), "candidate_held"),
        ("h9", json!({"code": "A", "mail": "b@x"}), "unique_held"),
    ]
}

#[tokio::test]
async fn a_write_by_a_uniqueness_over_rest() {
    for backend in BACKENDS {
        let addr = serve(empty(backend).await, resolver()).await;
        let go = async |method: &str, route: &str, body: Option<Value>| {
            rest(addr, "k-owner", method, route, body.as_ref()).await
        };
        let declare = |unique| Some(json!({"declaration": acct(unique)}));
        let (s, b) = go("POST", "schema/declare", declare(false)).await;
        assert_eq!(s, 200, "{backend:?}: {b}");
        for key in ["h1", "h2"] {
            let route = format!("types/acct/records/{key}");
            let (s, b) = go("PUT", &route, Some(json!({"code": "A"}))).await;
            assert_eq!(s, 200, "{backend:?}: {b}");
        }
        let (s, b) = go("POST", "schema/declare", declare(true)).await;
        assert_eq!(s, 422, "{backend:?}: {b}");
        assert_eq!(b["reason"]["code"], "unique_left_broken", "{b}");
        let (s, b) = go("DELETE", "types/acct/records/h2", None).await;
        assert_eq!(s, 200, "{backend:?}: {b}");
        let (s, b) = go("POST", "schema/declare", declare(true)).await;
        assert_eq!(s, 200, "{backend:?}: {b}");
        let other = Some(json!({"mail": "b@x"}));
        let (s, b) = go("PUT", "types/acct/records/h4", other).await;
        assert_eq!(s, 200, "{backend:?}: {b}");

        let patch = json!({"code": "A", "mail": "a@x"});
        let (s, b) = go("PUT", "types/acct/records/h5?by=by_code", Some(patch)).await;
        assert_eq!(s, 200, "{backend:?}: {b}");
        assert_eq!(b["key"], "h1", "{b}");

        for (key, patch, code) in refused() {
            let route = format!("types/acct/records/{key}?by=by_code");
            let (s, b) = go("PUT", &route, Some(patch)).await;
            assert_eq!(s, 422, "{backend:?}: {b}");
            assert_eq!(b["reason"]["code"], code, "{b}");
        }
        let (s, b) = go("DELETE", "types/acct/records/h1?by=by_code", None).await;
        assert!(b.to_string().contains("by_on_unaddressed"), "{s}: {b}");
        assert_eq!(s, 422, "{backend:?}: {b}");
    }
}

/// The body of a tool error.
fn error(got: &Value) -> Value {
    assert_eq!(got["isError"], json!(true), "{got}");
    let text = got["content"][1]["text"].as_str().expect("the refusal");
    serde_json::from_str(text).unwrap()
}

#[tokio::test]
async fn a_write_by_a_uniqueness_over_mcp() {
    for backend in BACKENDS {
        let mut mcp = Mcp::open(empty(backend).await, owner()).await;
        let declare = |unique| {
            let mut ty = acct(unique);
            ty.as_object_mut().unwrap().remove("declare");
            json!({ "type": ty })
        };
        let ok = |got: Value| {
            assert_eq!(got["isError"], json!(false), "{backend:?}: {got}");
            got["structuredContent"].clone()
        };
        ok(mcp.call("declare_type", declare(false)).await);
        for key in ["h1", "h2"] {
            let write = json!({"key": key, "fields": {"code": "A"}});
            ok(mcp.call("acct_upsert", write).await);
        }
        let got = error(&mcp.call("declare_type", declare(true)).await);
        assert_eq!(got["reason"]["code"], "unique_left_broken", "{got}");
        ok(mcp.call("acct_retire", json!({"key": "h2"})).await);
        ok(mcp.call("declare_type", declare(true)).await);
        let other = json!({"key": "h4", "fields": {"mail": "b@x"}});
        ok(mcp.call("acct_upsert", other).await);

        let write = json!({"key": "h5", "by": "by_code", "fields": {"code": "A", "mail": "a@x"}});
        let landed = ok(mcp.call("acct_upsert", write).await);
        assert_eq!(landed["key"], "h1", "{landed}");

        for (key, patch, code) in refused() {
            let write = json!({"key": key, "by": "by_code", "fields": patch});
            let got = error(&mcp.call("acct_upsert", write).await);
            assert_eq!(got["reason"]["code"], code, "{got}");
        }
        let retire = json!({"key": "h1", "by": "by_code"});
        let got = error(&mcp.call("acct_retire", retire).await);
        assert!(got.to_string().contains("by_on_unaddressed"), "{got}");
    }
}
