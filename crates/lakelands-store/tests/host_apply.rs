//! What the first `apply` of a host-shaped bundle costs, absolutely
//! (lakelands#2082), beside `declare_growth`, which holds how the cost
//! grows with the set. The bundle is the shape a host declares on its
//! first start: 20 value types, 87 types of 13 or 14 fields (1 166 in
//! all), each after the first referring to the one before and every
//! third carrying a many-to-many relation by link, then 105 verbs — 212
//! declarations. It is applied to a fresh memory lake, the least of
//! three runs, then again, wholly in force, the least of three.
//!
//! Measured in a debug build (`cargo nextest run -p lakelands-store
//! --test host_apply`):
//!
//! | build                              | first   | again   |
//! |------------------------------------|---------|---------|
//! | judged anew, each event read again |  88 ms  |  32 ms  |
//! | names once, each value framed      |  77 ms  |  21 ms  |
//! | written without copies             |  60 ms  |  19 ms  |
//!
//! The first two rows were measured on one machine under a load of about
//! 11, the second build on another run taking 102 ms first; in a release
//! build the same bundle took 24.8 ms and 9.6 ms before, 18.9 ms and 4.0
//! ms after. Run with the whole of the core crates' tests at a load of
//! about 25, the second build took up to 145 ms first and 74 ms again;
//! with two such runs at once, up to 380 ms and 159 ms. The third row
//! was measured on another machine, where the second build took 78 ms
//! first, and the third 111 to 128 ms first and 36 to 37 ms again with
//! two runs of the core crates' tests at once; in a release build it
//! applies the bundle first in about 9 ms (lakelands#2082). The first
//! apply's ceiling went down with that cut by the same proportion: 750
//! ms is two and a half times the 380 ms worst scaled by 60/77, and almost six
//! times the worst the third build was measured at. The ceiling again,
//! 400 ms, is two and a half times the 159 ms worst. A loaded CI runner
//! does not trip them, while a build that judges or frames the bundle
//! with its square, or reads it again per declaration, does: each time is
//! the least of three, so one stall of the runner does not count.

use std::sync::Arc;
use std::time::{Duration, Instant};

use lakelands_api::LakeStore;
use lakelands_api::Location;
use lakelands_api::engine::OpenMode;
use lakelands_api::ontology::{Cardinality, FieldDecl, RelationDecl, StorageKind};
use lakelands_api::seam::Seams;
use lakelands_api::write::Declaration;
use lakelands_core::conformance::fixture::{Lake, reference, type_decl, value_type, write_verb};
use lakelands_engine_mem::MemoryOpener;

/// The ceiling of the first apply.
const FIRST: Duration = Duration::from_millis(750);
/// The ceiling of the bundle applied again, wholly in force.
const AGAIN: Duration = Duration::from_millis(400);

const TYPES: usize = 87;
const VALUE_TYPES: usize = 20;

/// The host-shaped bundle of the module doc.
fn bundle() -> Vec<Declaration> {
    let kinds = [
        StorageKind::Text,
        StorageKind::Number,
        StorageKind::Decimal,
        StorageKind::Boolean,
    ];
    let mut set = Vec::new();
    for v in 0..VALUE_TYPES {
        let mut vt = value_type(&format!("vt{v}"), kinds[v % 4]);
        if v % 8 == 0 {
            vt.one_of = vec!["a".into(), "b".into(), "c".into()];
        }
        if v % 4 == 2 {
            vt.scale = Some(2);
        }
        set.push(Declaration::ValueType(vt));
    }
    let mut fields_total = 0;
    for t in 0..TYPES {
        let n = if t < 35 { 14 } else { 13 };
        let mut fields = vec![FieldDecl::of("name", StorageKind::Text)];
        if t > 0 {
            fields.push(reference("parent", &format!("t{}", t - 1)));
        }
        let mut j = 0;
        while fields.len() < n {
            let v = (t + j) % VALUE_TYPES;
            let mut fd = FieldDecl::of(
                format!("f{j}").as_str(),
                kinds[if j % 2 == 0 { v } else { j } % 4],
            );
            if j % 2 == 0 {
                fd.ty.value_type = Some(format!("vt{v}").into());
            }
            fields.push(fd);
            j += 1;
        }
        fields_total += fields.len();
        let mut ty = type_decl(&format!("t{t}"), fields);
        if t > 0 {
            ty.relations.push(RelationDecl {
                via: Some("parent".into()),
                ..RelationDecl::to("up", format!("t{}", t - 1))
            });
        }
        if t % 3 == 0 {
            ty.relations.push(RelationDecl {
                cardinality: Cardinality::ManyToMany,
                ..RelationDecl::to("tags", format!("t{}", (t + 7) % TYPES))
            });
        }
        set.push(Declaration::Type(ty));
    }
    assert_eq!(fields_total, 1166);
    for t in 0..TYPES {
        set.push(write_verb(
            &format!("mark{t}"),
            &format!("t{t}"),
            "name",
            "'x'",
        ));
    }
    for t in 0..18 {
        set.push(write_verb(
            &format!("touch{t}"),
            &format!("t{t}"),
            "f1",
            "true",
        ));
    }
    assert_eq!(set.len(), 212);
    set
}

/// A fresh memory lake.
async fn fresh(name: &str) -> (Arc<dyn LakeStore>, Lake) {
    let seams = Seams {
        engines: vec![Arc::new(MemoryOpener::new())],
        ..Seams::default()
    };
    let store = lakelands_store::open(Location::memory(name), seams, OpenMode::Create)
        .await
        .expect("a fresh memory lake");
    let lake = Lake::of(store.as_ref());
    (store, lake)
}

/// The time `set` takes to apply to `l`, which must take it.
async fn timed(l: &Lake, set: &[Declaration]) -> Duration {
    let set = set.to_vec();
    let at = Instant::now();
    l.cat
        .apply(&l.own, set)
        .await
        .expect("the bundle is applied");
    at.elapsed()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_bundle_is_applied_first_and_again_within_its_ceilings() {
    let set = bundle();
    let (mut first, mut again) = (Duration::MAX, Duration::MAX);
    for run in 0..3 {
        let (_store, l) = fresh(&format!("host-{run}")).await;
        first = first.min(timed(&l, &set).await);
        if run == 2 {
            for _ in 0..3 {
                again = again.min(timed(&l, &set).await);
            }
        }
    }
    eprintln!("host bundle first {first:?}, again {again:?}");
    assert!(
        first < FIRST,
        "the first apply of the host bundle took {first:?}, over {FIRST:?}"
    );
    assert!(
        again < AGAIN,
        "the host bundle in force took {again:?}, over {AGAIN:?}"
    );
}
