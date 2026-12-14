//! What the SQLite and PostgreSQL engines' order-index tests share: the lake
//! they fold, the setting that asks for the index, and the walks a kept index
//! must answer as one sort of every state does.

use lakelands_api::engine::{After, LakeEngine, Scan};
use lakelands_api::id::{Position, TypeName, Version};
use lakelands_api::read::{Direction, Order, OrderBy};
use lakelands_api::record::{StoredRecord, Value};
use lakelands_api::write::Declaration;
use serde_json::json;

use crate::fixture::stored_record;
use lakelands_core::engines;

/// The records the lake holds: a declared `v` of every kind the rulebook
/// ranks, missing from every seventh, and a declared `w` of three values.
pub fn states() -> Vec<StoredRecord> {
    let values = [
        json!(3),
        json!("3.0"),
        json!(-2.5),
        json!("2026-01-01T00:00:00Z"),
        json!("apple"),
        json!("Apple"),
        json!(false),
        json!({"a": 1}),
    ];
    (0..200u64)
        .map(|i| {
            let mut fields = if i % 7 == 0 {
                json!({})
            } else {
                json!({"v": values[(i as usize * 5) % values.len()]})
            };
            fields["w"] = json!(format!("w{}", i % 3));
            stored_record(
                "t",
                format!("k{:03}", (i * 37) % 211),
                serde_json::from_value(fields).unwrap(),
                1,
            )
        })
        .collect()
}

/// The type `t` the order index is asked for, with the text fields `v`
/// and `w`.
pub fn declaration() -> Declaration {
    serde_json::from_value(json!({
        "declare": "type", "name": "t",
        "fields": [
            {"name": "v", "type": {"kind": "text"}},
            {"name": "w", "type": {"kind": "text"}}
        ]
    }))
    .unwrap()
}

/// Fold the records into a fresh lake, then the setting that asks for the
/// order index on `v` and `w`.
pub fn fill(engine: &dyn LakeEngine) {
    let p = engine.projection();
    p.begin().unwrap();
    p.put_declaration(&declaration(), 1, None, Position(0))
        .unwrap();
    for r in states() {
        p.put_record(&r).unwrap();
    }
    p.put_record(&setting(json!(["v", "w"]), 1)).unwrap();
    p.commit(Position(1)).unwrap();
}

/// Fold a view `w` of `t`, three records its fold keeps under its kept
/// name, and the setting `sort_index.w` on `v`; answers the kept name.
pub fn fill_view(engine: &dyn LakeEngine) -> TypeName {
    let view: Declaration = serde_json::from_value(json!({
        "declare": "type", "name": "w",
        "fields": [{"name": "v", "type": {"kind": "text"}}],
        "view": {"source": "t", "group_by": ["v"], "measures": []}
    }))
    .unwrap();
    let kept = lakelands_api::seam::kept_name(&TypeName::from("w"));
    let record = |ty: &TypeName, key: &str, fields: Value| {
        stored_record(ty.clone(), key, serde_json::from_value(fields).unwrap(), 1)
    };
    let p = engine.projection();
    p.begin().unwrap();
    p.put_declaration(&declaration(), 1, None, Position(0))
        .unwrap();
    p.put_declaration(&view, 1, None, Position(0)).unwrap();
    for i in 0..3 {
        p.put_record(&record(
            &kept,
            &format!("k{i}"),
            json!({"v": format!("v{i}")}),
        ))
        .unwrap();
    }
    let setting = TypeName::from(lakelands_api::seam::SETTING_TYPE);
    p.put_record(&record(
        &setting,
        "sort_index.w",
        json!({"key": "sort_index.w", "value": ["v"]}),
    ))
    .unwrap();
    p.commit(Position(1)).unwrap();
    kept
}

/// The state of the setting `sort_index.t` asking for `fields`, at `at`.
pub fn setting(fields: Value, at: u64) -> StoredRecord {
    StoredRecord {
        version: Version(at),
        ..stored_record(
            lakelands_api::seam::SETTING_TYPE,
            "sort_index.t",
            serde_json::from_value(json!({"key": "sort_index.t", "value": fields})).unwrap(),
            at,
        )
    }
}

/// Fold one write of the setting, at `at`.
pub fn ask(engine: &dyn LakeEngine, fields: Value, at: u64) {
    let p = engine.projection();
    p.begin().unwrap();
    p.put_record(&setting(fields, at)).unwrap();
    p.commit(Position(at)).unwrap();
}

/// How many records hold `field` with a value.
pub fn holding(field: &str) -> i64 {
    states()
        .iter()
        .filter(|r| r.fields.contains_key(field))
        .count() as i64
}

/// Every field-ordered walk of `v`, in pages of 7, against one sort of
/// every state.
pub fn walks_as_one_scan(engine: &dyn LakeEngine, when: &str) {
    let Declaration::Type(decl) = declaration() else {
        unreachable!()
    };
    let states = states();
    let view = engine.view(None).unwrap();
    for dir in [Direction::Asc, Direction::Desc] {
        let order_by = vec![Order {
            field: "v".into(),
            by: OrderBy::Value,
            dir,
        }];
        let whole: Vec<String> = engines::scan(
            Some(&decl),
            &states,
            &Scan {
                order_by: order_by.clone(),
                limit: u32::MAX,
                ..Scan::default()
            },
        )
        .iter()
        .map(|r| r.key.to_string())
        .collect();
        let mut page = Scan {
            order_by: order_by.clone(),
            limit: 7,
            ..Scan::default()
        };
        let mut walked = Vec::new();
        for _ in 0..=states.len() {
            let rows = view.scan(&TypeName::from("t"), &page).unwrap();
            let Some(last) = rows.last() else { break };
            page.after = Some(After {
                values: vec![last.fields.get("v").cloned().unwrap_or(Value::Null)],
                key: last.key.clone(),
            });
            walked.extend(rows.iter().map(|r| r.key.to_string()));
        }
        assert_eq!(walked, whole, "{when}: walking `v` {dir:?}");
    }
}

/// The key of the record a field-ordered walk of `v` reaches last in
/// either direction: the last in key order of those without `v`.
pub fn last_missing() -> String {
    states()
        .iter()
        .filter(|r| !r.fields.contains_key("v"))
        .map(|r| r.key.to_string())
        .max()
        .unwrap()
}

/// The first page of `v` in either direction answers as one sort of every
/// state does, without reading the record the walk reaches last.
pub fn first_pages_answer(engine: &dyn LakeEngine) {
    let Declaration::Type(decl) = declaration() else {
        unreachable!()
    };
    let view = engine.view(None).unwrap();
    for dir in [Direction::Asc, Direction::Desc] {
        let scan = Scan {
            order_by: vec![Order {
                field: "v".into(),
                by: OrderBy::Value,
                dir,
            }],
            limit: 7,
            ..Scan::default()
        };
        let expected: Vec<String> = engines::scan(Some(&decl), &states(), &scan)
            .iter()
            .map(|r| r.key.to_string())
            .collect();
        let page: Vec<String> = view
            .scan(&TypeName::from("t"), &scan)
            .unwrap_or_else(|e| panic!("a page of 7 by `v` {dir:?} read past its page: {e}"))
            .iter()
            .map(|r| r.key.to_string())
            .collect();
        assert_eq!(page, expected, "the first page of `v` {dir:?}");
    }
}
