//! The write headers `POST …/proposals` is given: `Admit-Breaches: true`
//! is refused, and `Idempotency-Key` makes a retried proposal the first
//! one, or is refused where the proposed write can carry no key.

mod common;

use common::wire::{rest, rest_saying, serve};
use common::{BACKENDS, empty, resolver};
use serde_json::{Value, json};

#[tokio::test]
async fn a_proposal_answers_for_each_write_header() {
    for backend in BACKENDS {
        let store = empty(backend).await;
        let addr = serve(store.clone(), resolver()).await;
        let bill = json!({"declare": "type", "name": "bill", "fields": [
            {"name": "paid", "type": {"kind": "number"}, "authority": "shared"},
        ]});
        let pay = json!({"declare": "verb", "name": "pay", "on": "bill", "risk": "low",
            "effect": "write", "set": [{"field": "paid", "value": "paid + 1"}]});
        for d in [bill, pay] {
            let d = json!({"declaration": d});
            let (s, b) = rest(addr, "k-owner", "POST", "schema/declare", Some(&d)).await;
            assert_eq!(s, 200, "{backend:?}: {b}");
        }
        let (put, paid) = ("types/bill/records/b0", json!({"paid": 1}));
        let (s, b) = rest(addr, "k-owner", "PUT", put, Some(&paid)).await;
        assert_eq!(s, 200, "{backend:?}: {b}");

        let propose = async |headers: &str, write: &Value| {
            let body = json!({"write": write, "why": "a look"});
            let body = Some(&body);
            rest_saying(addr, "k-owner", "POST", "proposals", headers, body).await
        };
        let upsert = json!({"write": "upsert", "type": "bill", "key": "b1",
            "patch": {"paid": 2}});
        let retire = json!({"write": "retire", "type": "bill", "key": "b0"});
        let call = json!({"write": "call", "verb": "pay", "key": "b0", "payload": {}});
        let declare = json!({"write": "declare", "declarations": [
            {"declare": "type", "name": "note", "fields": []},
        ]});

        // Asked by header, the breach is refused as the body's ask is, for
        // a write with options of its own or without.
        let mut asked = upsert.clone();
        asked["opts"] = json!({"admit_breaches": true});
        let as_body = propose("", &asked).await;
        assert_eq!(as_body.1["reason"]["code"], "admit_breaches_proposed");
        let head = store.head().await.unwrap();
        for write in [&upsert, &declare] {
            let got = propose("admit-breaches: true\r\n", write).await;
            assert_eq!(got.1["reason"], as_body.1["reason"], "{backend:?}: {got:?}");
            assert_eq!(got.0, as_body.0, "{backend:?}: {got:?}");
        }
        let (s, b) = propose("admit-breaches: yes\r\n", &upsert).await;
        assert_eq!(
            (s, &b["reason"]["code"]),
            (400, &json!("not_one_of")),
            "{b}"
        );
        assert_eq!(store.head().await.unwrap(), head, "{backend:?}");

        for (n, write) in [&upsert, &retire, &call].into_iter().enumerate() {
            let key = format!("admit-breaches: false\r\nidempotency-key: k{n}\r\n");
            let first = propose(&key, write).await;
            assert_eq!(first.0, 202, "{backend:?}: {first:?}");
            let head = store.head().await.unwrap();
            let (s, mut again) = propose(&key, write).await;
            assert_eq!(again["replayed"], true, "{backend:?}: {again}");
            again.as_object_mut().unwrap().remove("replayed");
            assert_eq!((s, again), first, "{backend:?}");
            assert_eq!(store.head().await.unwrap(), head, "{backend:?}");
        }

        // A change of the ontology has nowhere to carry a key, and a key
        // said twice is not chosen between.
        let head = store.head().await.unwrap();
        let (s, b) = propose("idempotency-key: d1\r\n", &declare).await;
        assert_eq!(
            (s, &b["reason"]["code"]),
            (400, &json!("no_argument")),
            "{b}"
        );
        assert!(
            b.to_string().contains("Idempotency-Key"),
            "{backend:?}: {b}"
        );
        let mut twice = upsert.clone();
        twice["opts"] = json!({"idempotency_key": "k9"});
        let (s, b) = propose("idempotency-key: k9\r\n", &twice).await;
        assert_eq!(
            (s, &b["reason"]["code"]),
            (400, &json!("path_names")),
            "{b}"
        );
        assert_eq!(store.head().await.unwrap(), head, "{backend:?}");
    }
}
