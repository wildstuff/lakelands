//! A projection built ahead (071, lakelands#1322): the next release
//! builds the projection it lays out beside a lake an older release still
//! serves, from the log alone, and its writer's open of the layout before
//! goes on from that build and swaps it in.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use lakelands_api::Location;
use lakelands_api::engine::{CanonicalEvent, EngineOpener, LakeEngine, OpenMode};

use super::erasable::{Keys, person, with};
use super::standby::Planted;
use super::untold::reads;
use super::{Fails, failing};
use crate::fixture::{doors, owner, source_record};
use crate::prelude::*;

check!(
    BUILT_AHEAD = a_lake_built_ahead_then_written_answers_as_rebuilt,
    "071 (lakelands#1322): a lake's projection is built ahead beside the writer that holds it, through its head, while that writer, a release that keeps no scratch, goes on: it forgets a source and purges what another brought into a type after the build, and the writer's open of the layout before goes on from the build ahead and swaps it in, and the road beside it finishes the acts the build left owed (099), every read refused as rebuilding while they are owed (071), and every record then answering with its provenance as a full rebuild of the same log does, the forgotten source's values and the purged records gone; a build ahead resumed past a removal of a source's values folds the whole log again, told the act, and the open that swaps it in answers as a full rebuild, the removed values gone; a rebuild cut short before its mark leaves none of an earlier build ahead, the next one folding the whole log; with no act after the build ahead the open folds only the events after it, and says how many; a removal of a source's values after the build ahead is folded, the open going on from the build ahead without folding the whole log again, and the road beside it finishing the act; on an engine that keeps no scratch the build ahead is refused as unbound and nothing is written",
    given
);

/// The harness's engine opener as a release that keeps no scratch has it:
/// its writer rebuilds in place, and never meets a build ahead.
struct Older(Arc<dyn EngineOpener>);

impl EngineOpener for Older {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn log_ends(
        &self,
        at: &Location,
    ) -> lakelands_api::Result<Option<(CanonicalEvent, CanonicalEvent)>> {
        self.0.log_ends(at)
    }
    fn open(&self, at: &Location, mode: OpenMode) -> lakelands_api::Result<Box<dyn LakeEngine>> {
        self.0.open(at, mode)
    }
}

/// Every `person` and `item` the lake holds, with its provenance.
async fn answers(store: &dyn LakeStore) -> Result<Value, Failure> {
    let (own, cat) = (owner(store), doors(store));
    let mut out = serde_json::Map::new();
    for ty in ["person", "item"] {
        let records = all(cat.as_ref(), &own, ty).await?;
        let records: Vec<Value> = (records.iter())
            .map(|r| json!({"key": r.key, "fields": r.fields, "meta": r.meta}))
            .collect();
        out.insert(ty.to_owned(), json!(records));
    }
    Ok(Value::Object(out))
}

/// Each of `list`'s records by its key and fields, no provenance.
fn kept(list: &Value) -> Vec<Value> {
    (list.as_array().into_iter().flatten())
        .map(|r| json!([r["key"], r["fields"]]))
        .collect()
}

/// The lake answers `want` of its people and items, and the same after a
/// full rebuild of its log.
async fn as_rebuilt(store: &dyn LakeStore, want: Value, when: &str) -> Held {
    let swapped = answers(store).await?;
    store.rebuild().await.must("rebuilding the lake")?;
    let rebuilt = answers(store).await?;
    let (people, items) = (&swapped["person"], &swapped["item"]);
    ensure!(
        swapped == rebuilt && json!([kept(people), kept(items)]) == want,
        "{when}, the swapped projection answers {want} and as a full rebuild does: it answered \
         {swapped}, and rebuilt {rebuilt}"
    );
    Ok(())
}

/// Wait, bounded, for the road beside the writer to finish the acts the
/// open left owed (099): the lake answers `want` of its people and items,
/// and the same after a full rebuild.
async fn finished(store: &dyn LakeStore, want: &Value, when: &str) -> Held {
    settles(6_000, Duration::from_millis(10), || async {
        let got = answers(store).await?;
        ensure!(
            json!([kept(&got["person"]), kept(&got["item"])]) == *want,
            "{when}, the road beside the open has not finished the acts it left owed: the lake \
             answers {got}"
        );
        Ok(())
    })
    .await?;
    as_rebuilt(store, want.clone(), when).await
}

/// The writer's open of the lake marked one layout back: it goes on from
/// the build ahead marked at `built`, folds the events written after it,
/// and says so. Where `erased` is given, it says whether it folded the
/// whole log again: after an act that erased values it does not, the road
/// beside it finishing the act (099).
async fn upgraded(
    store: Store,
    given: &Given,
    built: Position,
    erased: Option<bool>,
    seams: Seams,
    wrap: Option<crate::Wrap>,
) -> Result<Store, Failure> {
    let Some(location) = given.location.as_ref() else {
        return Err(Failure::new("the harness names no location of the lake"));
    };
    let tail = store.head().await.must("reading the head")?.0 - built.0;
    ensure!(
        (given.lower)(location),
        "the harness marks the lake's projection one layout back"
    );
    let store = match wrap {
        Some(wrap) => (given.fault)(store, seams, wrap).await,
        None => (given.reopen)(store, seams).await,
    };
    let store = store.doing("the upgrade's open")?;
    let why = store.rebuilt_at_open().unwrap_or_default();
    let folded = format!(
        "a build ahead had folded it through position {}, and the open folded the {tail} events \
         after it",
        built.0
    );
    let again = "folded the whole log again";
    ensure!(
        why.contains(&folded) && erased.is_none_or(|e| why.contains(again) == e),
        "the writer's open of the layout before goes on from the build ahead, says {folded:?}, \
         and says {again:?} only after an act that erased values ({erased:?}): it said {why:?}"
    );
    Ok(store)
}

async fn a_lake_built_ahead_then_written_answers_as_rebuilt(store: Store, given: Given) -> Held {
    let keys = Arc::new(Keys::default());
    let seams = || with(&keys);
    let older: crate::Wrap = Arc::new(|inner| Arc::new(Older(inner)) as Arc<dyn EngineOpener>);
    let older = |store: Store| {
        let open = (given.fault)(store, seams(), older.clone());
        async move { open.await.doing("the older release's open") }
    };
    let store = older(store).await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    l.declare(type_decl("item", vec![sourced("label", StorageKind::Text)]))
        .await?;
    let p = |k: &str, name: &str| {
        source_record("person", k, json!({"id": k, "name": name, "city": "Oslo"}))
    };
    let item = |k: &str| source_record("item", k, json!({"label": k}));
    l.ingest("crm", vec![p("p1", "Ada"), p("p2", "Bob")])
        .await
        .must("ingesting from crm")?;
    l.upsert("person", "p2", json!({"note": "kept"})).await?;
    l.ingest("erp", vec![p("p3", "Cy")])
        .await
        .must("ingesting from erp")?;
    l.ingest("web", vec![item("i1"), item("i2")])
        .await
        .must("ingesting from web")?;
    let head = store.head().await.must("reading the head")?;
    let Some(location) = given.location.clone() else {
        return Err(Failure::new("the harness names no location of the lake"));
    };
    let ahead = || (given.ahead)(location.clone(), seams());
    let unmarked = || Failure::new("a build ahead marks the head");
    let built = ahead().await;
    if let Err(Error::Unbound { .. }) = &built {
        let after = store.head().await.must("reading the head")?;
        ensure!(
            after == head,
            "a build ahead refused as unbound writes nothing: the head moved from {head:?} to \
             {after:?}"
        );
        return Ok(());
    }
    let built = built.must("building the projection ahead beside the writer")?;
    ensure!(
        built.ahead.is_none() && built.through == Some(head) && built.events == head.0 + 1,
        "the first build ahead folds the whole log, through the head {head:?}: {built:?}"
    );
    // The older release forgets and purges after the build. The road
    // beside the open finishes both, the forget by its one append and the
    // purge through its parts (099), so which path each took is not asked.
    store
        .forget_source(&"crm".into(), None)
        .await
        .must("forgetting crm")?;
    let items = TypeName::from("item");
    (store.purge_source(&"web".into(), Some(&items), None).await).must("purging web's items")?;
    l.ingest("web", vec![item("i3")])
        .await
        .must("ingesting from web again")?;
    drop(l);
    // Every commit that drops key states fails, so the acts the open takes
    // up stay owed: the lake still holds what crm brought, and refuses to
    // be read (071).
    let fails = Fails::default();
    fails[5].store(1_000_000, Ordering::SeqCst);
    let held = Some(failing(&fails));
    let store = upgraded(store, &given, head, Some(false), seams(), held).await?;
    let read = reads(store.as_ref(), "p1", head).await;
    ensure!(
        read.iter().all(|r| matches!(
            r.as_ref().err().and_then(Error::situation),
            Some(Situation::Rebuilding { .. })
        )),
        "a lake upgraded from a build ahead that an act has outrun refuses every read while the \
         act is owed: {read:?}"
    );
    let store = (given.reopen)(store, seams()).await;
    let store = store.doing("the open that finishes the acts")?;
    let p2 = json!(["p2", {"id": "p2", "city": "Oslo", "note": "kept"}]);
    let p3 = json!(["p3", {"id": "p3", "name": "Cy", "city": "Oslo"}]);
    let i3 = json!(["i3", {"label": "i3"}]);
    let want = json!([[p2, p3], [i3.clone()]]);
    finished(store.as_ref(), &want, "with acts after the build ahead").await?;
    // Only writes after the build ahead: the open folds them and nothing
    // more.
    let store = older(store).await?;
    let built = ahead().await.must("building the projection ahead again")?;
    let at = built.through.ok_or_else(unmarked)?;
    Lake::of(store.as_ref())
        .upsert("person", "p3", json!({"note": "tail"}))
        .await?;
    let store = upgraded(store, &given, at, Some(false), seams(), None).await?;
    let p3 = json!(["p3", {"id": "p3", "name": "Cy", "city": "Oslo", "note": "tail"}]);
    let want = json!([[p2, p3.clone()], [i3]]);
    as_rebuilt(store.as_ref(), want, "with writes after the build ahead").await?;
    // A removal after the build ahead: the open goes on from the build
    // ahead and folds the events after it, not the whole log again; the
    // road beside it finishes the act before the lake answers `want`.
    let store = older(store).await?;
    let built = ahead().await.must("building ahead before a removal")?;
    let at = built.through.ok_or_else(unmarked)?;
    let all_of = Selection::WrittenBefore(Timestamp::from_date(9999, 1, 1).expect("a date"));
    let removed = store
        .remove_values(&"web".into(), &all_of, false, None)
        .await;
    removed.must("removing web's values")?;
    let store = upgraded(store, &given, at, Some(false), seams(), None).await?;
    let want = json!([[p2, p3], []]);
    finished(store.as_ref(), &want, "a removal after it").await?;
    // A removal before the build ahead resumes: it folds the whole log.
    let store = older(store).await?;
    ahead().await.must("building the projection ahead again")?;
    let removed = store
        .remove_values(&"erp".into(), &all_of, false, None)
        .await;
    removed.must("removing erp's values")?;
    let head = store.head().await.must("reading the head")?;
    let built = ahead().await.must("building ahead past the removal")?;
    ensure!(
        built.ahead.is_none() && built.through == Some(head) && built.events > head.0,
        "a build ahead resumed past a removal folds the whole log again, through the head \
         {head:?}: {built:?}"
    );
    Lake::of(store.as_ref())
        .upsert("person", "p2", json!({"note": "after"}))
        .await?;
    let store = upgraded(store, &given, head, Some(false), seams(), None).await?;
    let p2 = json!(["p2", {"id": "p2", "city": "Oslo", "note": "after"}]);
    let p3 = json!(["p3", {"id": "p3", "note": "tail"}]);
    let want = json!([[p2, p3], []]);
    finished(store.as_ref(), &want, "a removal before it").await?;
    // A rebuild cut short before its mark, over a build ahead at the same
    // event: the build ahead's mark went first, and does not pass for it.
    let store = (given.fault)(store, seams(), Planted::new(false).wrap()).await;
    let store = store.doing("the open that cannot mark")?;
    ahead().await.must("building ahead of the rebuild")?;
    ensure!(store.rebuild().await.is_err(), "an unmarked rebuild fails");
    let built = ahead().await.must("building ahead after the cut")?;
    ensure!(built.ahead.is_none(), "a mark is left: {built:?}");
    Ok(())
}
