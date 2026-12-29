//! What one `apply` of a large declaration set costs as the set grows
//! (lakelands#2040): the set check judges every declaration against one
//! probe of the lake as the set would leave it, so the time grows with
//! the set, not with its square. A set of K independent types of 20
//! fields each, with a few value types and one verb per type, is applied
//! to a fresh memory lake at K = 100 and K = 400, then the K = 400 set
//! again, wholly in force. Each time is the least of three runs.
//!
//! Measured in a debug build on an Apple M4 (`cargo nextest run -p
//! lakelands-store --test declare_growth`):
//!
//! | build                     | 100 first | 400 first | 400 again | 400/100 |
//! |---------------------------|-----------|-----------|-----------|---------|
//! | one probe per declaration |    1.13 s |   18.50 s |   29.89 s |    16.3 |
//! | one probe per set         |    187 ms |    1.24 s |    1.07 s |     6.6 |
//! | declared list per judgement |  280 ms |    2.0 s  |    0.55 s |     7.3 |
//! | verdict carried             |  146 ms |   1.03 s |   167 ms |     7.0 |
//! | judged on the shared lake   |  383 ms |   2.84 s |   391 ms |     7.4 |
//! | head lookup borrows         |    135 ms |    600 ms |    305 ms |     4.4 |
//! | held as put, judged in place |   266 ms |    1.17 s |    334 ms |     4.4 |
//! | names once, each value framed |     87 ms |    353 ms |    109 ms |     4.0 |
//! | fields kept, not walked     |     66 ms |    266 ms |     64 ms |     4.0 |
//!
//! (The declared-list row was measured on a loaded machine, so its first applies
//! are slower than the rows above it; the one before it, there, took
//! 1.5 s to apply again.) The ceiling of the first apply, 6 s, sits
//! between the first two builds, clear of each; that of the apply again,
//! now 500 ms, clear of every row from "verdict carried" on.
//!
//! The row "verdict carried" was measured on this machine, a debug build,
//! under load: the set is judged once when the first pass judged it whole,
//! lakelands#2069. The row "judged on the shared lake" was measured on
//! another, a debug build under heavier load, where "verdict carried" took
//! 440 ms to apply again: an object set or trigger is judged on the lake
//! with the whole set put, a declaration held alike is compared in place,
//! and a declaration with no number beyond 2^53 is not written out to find
//! one, lakelands#2075.
//!
//! The last row (lakelands#2070): the memory engine's commit decided
//! each re-indexed type's looked-up fields over a copy of every
//! declaration in force, a copy per type, so the commit of a set grew
//! with its square; it reads them in place now. In a release build the
//! ratio fell from 8.3 to about 4, and the ratio's ceiling, 6.5, sits
//! between the two (it was 8.0, a fraction under the quadratic
//! commit's 8.3).
//!
//! The row "held as put, judged in place" (lakelands#2075) was measured
//! on the loaded machine of "judged on the shared lake", a debug build,
//! where the build before it took 391 ms to apply again: a set whose
//! every declaration the lake holds as putting it would leave it is
//! judged against the lake itself, with no copy of it made, and a field
//! that names a value type finds that one, not a copy of every one. The
//! ceiling of the apply again came down from 750 ms to 600 ms.
//!
//! The row "names once, each value framed" (lakelands#2075,
//! lakelands#2082) was measured on a fleet machine under a load of
//! about 11, where the build before it took 93 ms, 377 ms and 111 ms:
//! a lake's kept tool names are cleared with the names a declaration
//! makes, not every generic one rebuilt, and an event's value built to
//! seal it is framed without its bytes read again. The apply again came
//! to 109–144 ms over two runs, and up to 217 ms with two runs of the
//! core crates' tests at once; its ceiling came down from 600 ms to
//! 500 ms, half as much again as the 334 ms measured under heavier load.
//!
//! The row "fields kept, not walked" (lakelands#2082) was measured on an
//! idle fleet machine, where the build before it took 88 ms, 361 ms and
//! 114 ms: a type declared again with its fields' names and kinds as
//! they stand changes none another type pairs by, so the lake's other
//! types are not walked to find them, and their relations are walked
//! only for a relation the type does not hold. A CI run without it, under
//! load, took 556 ms to apply again, over the ceiling; the ceiling stays.

//!
//! What a write that fires a trigger costs over one that does not, as
//! the declarations in force grow (lakelands#2290): a firing only looks
//! at the description of the lake the writer keeps, to leave out what its
//! reader may not be told of. One type and one trigger, alone and then
//! after `set_of(100, 80)` (204 declarations more, the types wide so that
//! a copy of their description shows); each time the least of 200 writes.
//! The firing write's extra time, debug build on an Apple M4:
//!
//! The last column is the second lake with a count view of the type that
//! it is asked to keep, whose state at a read tells whether it is kept.
//!
//! | build                      |   alone | after 204 | kept view |
//! |----------------------------|---------|-----------|-----------|
//! | description copied         | 0.18 ms |   1.57 ms |         - |
//! | shared, not with a view    | 0.18 ms |   0.18 ms |   22.6 ms |
//! | shared, with a view too    | 0.18 ms |   0.18 ms |   0.17 ms |
//!
//! The ceiling, 0.7 ms, is on what the declarations add to the lake alone:
//! a loaded CI runner took 0.57 ms alone, 0.55 after 204 and 0.82 kept.

use std::sync::Arc;
use std::time::{Duration, Instant};

use lakelands_api::LakeStore;
use lakelands_api::Location;
use lakelands_api::describe::{Kept, NotKept};
use lakelands_api::engine::OpenMode;
use lakelands_api::ontology::{FieldDecl, StorageKind};
use lakelands_api::seam::{Seams, VIEW_KEPT_SETTING};
use lakelands_api::write::{Declaration, Outcome};
use lakelands_conformance::fixture::{
    Lake, count_view, trigger_on, type_decl, value_type, view_of, write_verb,
};
use lakelands_engine_mem::MemoryOpener;
use serde_json::json;

/// The ceiling of the first apply of the K = 400 set.
const FIRST: Duration = Duration::from_secs(6);
/// The ceiling of the K = 400 set applied again, wholly in force.
const AGAIN: Duration = Duration::from_millis(500);
/// The ceiling of the 400/100 ratio of the first applies.
const GROWTH: f64 = 6.5;
/// The ceiling of what about 200 declarations add to a firing write's
/// extra time.
const FIRING: Duration = Duration::from_micros(700);

/// Four value types, then `k` types of 20 fields, five of each value
/// type, then a verb on each type.
fn set(k: usize) -> Vec<Declaration> {
    set_of(k, 20)
}

/// [`set`] with `width` fields to a type.
fn set_of(k: usize, width: usize) -> Vec<Declaration> {
    let kinds = [
        StorageKind::Text,
        StorageKind::Number,
        StorageKind::Decimal,
        StorageKind::Boolean,
    ];
    let named = |i: usize| format!("vt{i}");
    let mut set: Vec<Declaration> = (0..kinds.len())
        .map(|i| Declaration::ValueType(value_type(&named(i), kinds[i])))
        .collect();
    for t in 0..k {
        let fields = (0..width).map(|f| {
            let mut fd = FieldDecl::of(format!("f{f}").as_str(), kinds[f % kinds.len()]);
            fd.ty.value_type = Some(named(f % kinds.len()).into());
            fd
        });
        set.push(Declaration::Type(type_decl(
            &format!("t{t}"),
            fields.collect(),
        )));
    }
    set.extend((0..k).map(|t| write_verb(&format!("mark{t}"), &format!("t{t}"), "f0", "'x'")));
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
    let at = Instant::now();
    l.cat
        .apply(&l.own, set.to_vec())
        .await
        .expect("the set is applied");
    at.elapsed()
}

/// The least of three first applies of `set(k)`, each on a fresh lake,
/// and of three applies of it again on the last lake.
async fn least(k: usize) -> (Duration, Duration) {
    let set = set(k);
    let (mut first, mut again) = (Duration::MAX, Duration::MAX);
    for run in 0..3 {
        let (_store, l) = fresh(&format!("growth-{k}-{run}")).await;
        first = first.min(timed(&l, &set).await);
        if run == 2 {
            for _ in 0..3 {
                again = again.min(timed(&l, &set).await);
            }
        }
    }
    (first, again)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_set_four_times_larger_costs_less_than_six_and_a_half_times_as_much() {
    let (small, _) = least(100).await;
    let (large, again) = least(400).await;
    eprintln!("100 first {small:?}, 400 first {large:?}, 400 again {again:?}");
    let ratio = large.as_secs_f64() / small.as_secs_f64();
    assert!(
        ratio < GROWTH,
        "400 types took {ratio:.1} times 100, over {GROWTH}: {large:?} against {small:?}"
    );
    assert!(
        large < FIRST,
        "the first apply of 400 types took {large:?}, over {FIRST:?}"
    );
    assert!(
        again < AGAIN,
        "400 types in force took {again:?}, over {AGAIN:?}"
    );
}

/// The least time of 200 writes that fire the trigger, over that of 200
/// that do not, on a lake holding `before`, the type and the trigger, and
/// with `kept` a count view of the type that the lake is asked to keep.
async fn firing(name: &str, mut before: Vec<Declaration>, kept: bool) -> Duration {
    let (_store, l) = fresh(name).await;
    let text = FieldDecl::of("text", StorageKind::Text);
    before.push(Declaration::Type(type_decl("note", vec![text])));
    before.push(trigger_on("filled", "note", Some("text = 'fill'")));
    timed(&l, &before).await;
    if kept {
        let view = count_view("by_text", "note", "text");
        timed(&l, &[Declaration::Type(view)]).await;
        let key = format!("{VIEW_KEPT_SETTING}by_text");
        l.set(&key, json!(true)).await.expect("the view is asked");
    }
    let (mut quiet, mut fired) = (Duration::MAX, Duration::MAX);
    for i in 0..400 {
        let fires = i % 2 == 1;
        let fields = json!({"text": if fires { "fill" } else { "none" }});
        let at = Instant::now();
        let wrote = l.upsert("note", &format!("n{i}"), fields).await;
        let took = at.elapsed();
        let Ok(Outcome::Applied { set_off, .. }) = wrote else {
            panic!("the note is written");
        };
        assert_eq!(set_off.fired.len(), usize::from(fires));
        let least = if fires { &mut fired } else { &mut quiet };
        *least = (*least).min(took);
    }
    fired.saturating_sub(quiet)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_firing_costs_little_more_however_much_is_declared() {
    let alone = firing("firing-alone", Vec::new(), false).await;
    let after = firing("firing-after", set_of(100, 80), false).await;
    let kept = firing("firing-kept", set_of(100, 80), true).await;
    eprintln!("a firing's extra: alone {alone:?}, after 204 {after:?}, with a kept view {kept:?}");
    for more in [after, kept].map(|took| took.saturating_sub(alone)) {
        assert!(
            more < FIRING,
            "the declarations added {more:?} to a firing, over {FIRING:?}"
        );
    }
}

/// The description a firing looks at is kept though a view's state told of
/// it, and a describe still answers the state at its own read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_describe_after_a_write_tells_the_view_state_of_now() {
    let (_store, l) = fresh("described-state").await;
    let field = |name: &str, kind| FieldDecl::of(name, kind);
    let fields = vec![
        field("text", StorageKind::Text),
        field("amount", StorageKind::Decimal),
    ];
    timed(&l, &[Declaration::Type(type_decl("note", fields))]).await;
    let total = view_of(
        "total",
        "note",
        &["text"],
        vec![
            field("text", StorageKind::Text),
            field("sum", StorageKind::Decimal),
        ],
        &[("sum", "sum(amount)")],
    );
    timed(&l, &[Declaration::Type(total)]).await;
    let key = format!("{VIEW_KEPT_SETTING}total");
    l.set(&key, json!(true)).await.expect("the view is asked");
    let kept = async || {
        let lake = l.describe().await.expect("described");
        let view = lake.types.into_iter().find(|t| t.name.as_str() == "total");
        view.expect("the view").lifecycle.kept
    };
    assert_eq!(kept().await, Some(Kept::Kept));
    // A sum the fold cannot keep exactly.
    for (key, amount) in [
        ("a", "70000000000000000000000000000"),
        ("b", "-69999999999999999999999999890"),
    ] {
        let fields = json!({"text": "big", "amount": amount});
        l.upsert("note", key, fields).await.expect("a write");
    }
    let why = NotKept::NotWhole { not_exact: 1 };
    assert_eq!(kept().await, Some(Kept::Computed { why }));
}
