//! What the SQLite and PostgreSQL engines' relook tests share: the steps of
//! declarations a commit's relook walks, and the exact text index the whole
//! decision keeps at each.

use lakelands_api::record::StoredRecord;
use lakelands_api::write::Declaration;
use serde_json::{Value, json};

use crate::fixture::stored_record;
use lakelands_core::engines;

/// The declaration this JSON states.
pub fn decl(v: Value) -> Declaration {
    serde_json::from_value(v).unwrap()
}

/// The type `name` with these text fields.
pub fn ty(name: &str, fields: &[&str]) -> Declaration {
    let fields: Vec<_> = (fields.iter())
        .map(|f| json!({"name": f, "type": {"kind": "text"}}))
        .collect();
    decl(json!({"declare": "type", "name": name, "fields": fields}))
}

/// The object set `s` of the records of `of` that `filter` holds for.
pub fn set(of: &str, filter: &str) -> Declaration {
    decl(json!({"declare": "object_set", "name": "s", "of": of, "where": filter}))
}

/// A record of `ty` as an engine holds it, its fields from this JSON.
pub fn record(ty: &str, key: &str, fields: Value, at: u64) -> StoredRecord {
    stored_record(ty, key, serde_json::from_value(fields).unwrap(), at)
}

/// The steps, each one transaction: its declarations, and the
/// `lookup_index.w` setting's value it puts, if any.
pub fn steps() -> Vec<(&'static str, Vec<Declaration>, Option<Value>)> {
    let derived = decl(json!({
        "declare": "type", "name": "p", "fields": [{"name": "k", "type": {"kind": "text"}}],
        "relations": [{"name": "hits", "target": "u", "cardinality": "many_to_many",
                       "derived": {"match": [{"from": "k", "to": "c"}]}}]}));
    let view = decl(json!({
        "declare": "type", "name": "v", "key": ["d"],
        "fields": [{"name": "d", "type": {"kind": "text"}}],
        "view": {"source": "u", "where": "d = 'y'", "group_by": ["d"], "measures": [],
                 "merge": [{"source": "t", "where": "b = 'z'", "group_by": ["b"],
                            "measures": []}]}}));
    let mut keyed = ty("t", &["a", "b", "g"]);
    if let Declaration::Type(t) = &mut keyed {
        t.key = vec!["g".into()];
    }
    vec![
        (
            "the lake",
            vec![
                ty("t", &["a", "b"]),
                ty("u", &["c", "d", "h"]),
                ty("w", &["e", "f"]),
            ],
            None,
        ),
        ("a set's type", vec![set("t", "a = 'x'")], None),
        ("records only", vec![], None),
        ("a view's source and its merge's", vec![view], None),
        ("a derived relation's target", vec![derived], None),
        (
            "a type another handle's set reads, declared again",
            vec![ty("u", &["c", "d", "h"])],
            None,
        ),
        ("a setting", vec![], Some(json!(["f"]))),
        ("the set over another type", vec![set("w", "e = 'x'")], None),
        ("a type declared again with a key", vec![keyed], None),
        ("the setting again", vec![], Some(json!([]))),
    ]
}

/// What the whole decision keeps over `decls`, the setting's value `asked`.
pub fn whole(decls: &[Declaration], asked: &Option<Value>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for d in decls {
        let Declaration::Type(t) = d else { continue };
        let value = asked.as_ref().filter(|_| t.name.as_str() == "w");
        let fields = engines::looked_up(&t.name, decls, value);
        out.extend(
            fields
                .into_iter()
                .flatten()
                .map(|f| (t.name.to_string(), f.to_string())),
        );
    }
    out.sort();
    out
}
