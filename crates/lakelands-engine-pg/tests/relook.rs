//! A commit decides the exact-text index again only for the types its
//! declarations and `lookup_index.<type>` settings move, from the head's
//! declarations the handle kept at its last commit (lakelands#1098): after
//! every commit `lookup_fields` holds what `engines::looked_up` decides
//! over every declaration at the head, the whole decision, whether the
//! handle kept them, rolled a transaction back, was opened again or
//! another handle committed meanwhile.

mod common;

use lakelands_api::engine::{EngineOpener, LakeEngine, OpenMode};
use lakelands_api::id::Position;
use lakelands_api::write::Declaration;
use lakelands_core::conformance::engine::relook::*;
use lakelands_core::engines;
use lakelands_engine_pg::PgOpener;
use serde_json::json;

fn open(url: &str, schema: &str, mode: OpenMode) -> Box<dyn LakeEngine> {
    let at = common::location(url, "relook", schema);
    PgOpener.open(&at, mode).unwrap()
}

/// The rows of `lookup_fields`, sorted.
fn kept(url: &str, schema: &str) -> Vec<(String, String)> {
    let (url, sql) = (
        url.to_owned(),
        format!("SELECT ty, field FROM {schema}.lookup_fields"),
    );
    std::thread::spawn(move || {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        let rows = client.query(&sql, &[]).unwrap();
        let mut rows: Vec<_> = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
        rows.sort();
        rows
    })
    .join()
    .unwrap()
}

#[test]
fn a_commit_keeps_the_exact_text_index_the_whole_decision_keeps() {
    let Some(url) = common::url_or_skip("the pg test of a commit's relook") else {
        return;
    };
    let schema = common::fresh_schema();
    let mut engine = open(&url, &schema, OpenMode::Create);
    let (mut decls, mut asked, mut at) = (Vec::<Declaration>::new(), None, 0);
    for (i, (what, put, setting)) in steps().into_iter().enumerate() {
        // A transaction rolled back first: what it put moves nothing.
        let p = engine.projection();
        p.begin().unwrap();
        p.put_declaration(&set("u", "c = 'x'"), 9, None, Position(at + 1))
            .unwrap();
        p.rollback();
        // Another handle commits between two of this one's: what this
        // one kept no longer holds.
        if i == 5 {
            let other = open(&url, &schema, OpenMode::Write);
            let p = other.projection();
            let d =
                decl(json!({"declare": "object_set", "name": "s2", "of": "u", "where": "h = 'q'"}));
            p.begin().unwrap();
            at += 1;
            p.put_declaration(&d, 1, None, Position(at)).unwrap();
            p.commit(Position(at)).unwrap();
            decls.push(d);
        }
        // And the handle opened again before the last.
        if i == 9 {
            drop(engine);
            engine = open(&url, &schema, OpenMode::Write);
        }
        let p = engine.projection();
        p.begin().unwrap();
        for d in &put {
            at += 1;
            p.put_declaration(d, 1, None, Position(at)).unwrap();
            let key = engines::declaration_key(d);
            decls.retain(|x| engines::declaration_key(x) != key);
            decls.push(d.clone());
        }
        at += 1;
        p.put_record(&record("t", "k", json!({"a": "x", "b": "z"}), at))
            .unwrap();
        if let Some(value) = &setting {
            let key = "lookup_index.w";
            let fields = json!({"key": key, "value": value});
            let setting = record(lakelands_api::seam::SETTING_TYPE, key, fields, at);
            p.put_record(&setting).unwrap();
            asked = Some(value.clone());
        }
        p.commit(Position(at)).unwrap();
        assert_eq!(kept(&url, &schema), whole(&decls, &asked), "after {what}");
    }
    drop(engine);
    common::drop_schemas(&url);
}
