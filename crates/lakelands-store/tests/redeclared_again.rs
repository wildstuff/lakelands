//! What the fold of a `declared` event derives again (lakelands#2196): a
//! type whose fields are computed outside the lake is derived again by a
//! declaration only when the declaration changes what is computed. An edit
//! that touches none of its computing fields leaves every record as it
//! was, at the position it stood; a changed input moves them.
//!
//! The events are appended by hand over the memory engine, and the fold of
//! each is the one a reopen runs over a tail it has not folded.

mod probed;

use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::event::EventBody;
use lakelands_api::ontology::StorageKind::Text;
use lakelands_api::ontology::TypeDecl;
use lakelands_api::seam::Seams;
use lakelands_api::write::Declaration;
use lakelands_api::{Location, Position};
use lakelands_conformance::fixture::{embedding, field, type_decl};
use lakelands_engine_mem::MemoryOpener;
use lakelands_store::lake::Lake;
use lakelands_store::log::Draft;
use probed::{Probe, ProbedOpener, calls, wrote};
use serde_json::json;

fn lake(name: &str) -> Lake {
    let opener = MemoryOpener::new();
    let seams = Seams {
        engines: vec![Arc::new(ProbedOpener(opener, Arc::new(Probe::default())))],
        ..Seams::default()
    };
    Lake::open(&Location::memory(name), seams, OpenMode::Create).expect("a lake")
}

fn append(lake: &mut Lake, bodies: Vec<EventBody>) -> Vec<Position> {
    let turn = lake.turn();
    let now = turn.clock(&mut turn.writer());
    let drafts = bodies.into_iter().map(|b| Draft::system(now, b)).collect();
    let mut w = turn.for_write().expect("a writer");
    let events = turn.append(&mut w, drafts).expect("the append folds");
    events.iter().map(|e| e.position).collect()
}

fn declared(decl: TypeDecl, version: u32) -> EventBody {
    EventBody::Declared {
        schema_hash: Some(lakelands_core::shape::schema_hash(&decl).expect("a hash")),
        declaration: Declaration::Type(decl),
        version,
        with_the_set: false,
    }
}

/// `doc` with a title and a vector made from `from`, and the plain fields.
fn doc(from: &[&str], plain: &[&str]) -> TypeDecl {
    let mut fields = vec![field("title", Text), field("body", Text)];
    fields.extend(plain.iter().map(|p| field(p, Text)));
    fields.push(embedding("vec", 2, from, "m"));
    type_decl("doc", fields)
}

/// The calls that are due, taken: the work a fold left to do.
fn due(l: &mut Lake) -> usize {
    calls(&l.turn()).len()
}

#[test]
fn a_declaration_that_computes_nothing_differently_derives_no_record_again() {
    let mut l = lake("redeclared-again");
    append(
        &mut l,
        vec![
            declared(doc(&["title"], &[]), 1),
            wrote("doc", "a", 1, json!({"title": "x", "body": "y"})),
            wrote("doc", "b", 1, json!({"title": "z", "body": "y"})),
        ],
    );
    assert_eq!(due(&mut l), 2, "each record owes its vector once written");
    append(&mut l, vec![declared(doc(&["title"], &["shelf"]), 2)]);
    assert_eq!(
        due(&mut l),
        0,
        "a plain field added computes nothing differently: no record is derived again"
    );
    append(&mut l, vec![declared(doc(&["body"], &["shelf"]), 3)]);
    assert_eq!(
        due(&mut l),
        2,
        "`vec` made from `body` is a changed input: every record is derived again"
    );
}
