//! A type that keeps its current state alone: the projection holds one
//! state of each key, a read behind the type's last change is refused,
//! and the shrink of a type declared so drops what it held before
//! (`docs/decisions/137-a-type-may-keep-its-current-state-alone.md`).

use std::sync::Mutex;

use lakelands_api::Location;
use lakelands_api::engine::{CanonicalEvent, EngineOpener, LakeEngine, OpenMode};

use lakelands_api::query::Edge;
use lakelands_api::write::Thin;

use super::forgotten::{Fails, failing};
use super::stranded::HORIZON;
use crate::fixture::{
    computed_by, field, get_at, recorded_outputs, source_record, sourced, step, type_decl, type_of,
};
use crate::prelude::*;

check! { HEAD_ONLY_KEEPS_ONE_STATE = a_key_written_five_times_keeps_one_state, "137 (lakelands#2292): a key of a type declared `head_only` written five times keeps one state below the store, and reads the last write at the head", given }
check! { HEAD_ONLY_PAST_REFUSED = a_read_behind_the_last_change_is_refused, "137 (lakelands#2292): a `find` and a `get` of a `head_only` type as of a position before its last change are refused `head_only_past`, naming the type and the position asked; as of its last change, and after it once another type moved the head, they are answered", given }
check! { HEAD_ONLY_NEXT_PAGE_REFUSED = a_next_page_over_a_change_is_refused, "137 (lakelands#2292): a `find` of a `head_only` type paged a record at a time reads its next page when only another type moved the head between the pages, and is refused `head_only_past` at the cursor's position when the type itself changed between them", given }
check! { HEAD_ONLY_BESIDE_HISTORY = a_type_with_its_history_beside_one_alone_keeps_it, "137 (lakelands#2292): beside a `head_only` type, a type that keeps its history keeps a state per write below the store, and answers as of each write what it held there, while the type alone is refused there", given }
check! { HEAD_ONLY_REBUILD_KEEPS_THE_RULE = a_rebuild_keeps_one_state_of_a_type_alone, "137 (lakelands#2292): after a rebuild, the `head_only` type keeps one state of its key and the type beside it one per write, a read behind the last change is refused `head_only_past` again, and the head reads as before", given }
check! { HEAD_ONLY_SHRINK_ONCE = a_type_declared_alone_drops_its_past_once, "137 (lakelands#2292): a type with five states of one key and two of another, declared again `head_only`, keeps one state of each, and its heads read as before; declared so again, written again and rebuilt, it still keeps one state of each, and the heads read the last writes", given }
check! { HEAD_ONLY_NOT_TAKEN_OFF = taking_head_only_off_is_refused, "137 (lakelands#2292): a declaration that takes `head_only` off a type is refused `head_only_kept`, naming the type, appends nothing, and `describe` still says the type keeps its current state alone", given }
check! { HEAD_ONLY_FILL_IS_A_CHANGE = a_fill_is_a_change_of_the_type, "137 (lakelands#2292): a backed field filled after a write of a `head_only` type is a change of it: a `get` and a `find` as of the write are refused `head_only_past`, never answered without the record", given }
check! { HEAD_ONLY_ACCEPT_BY_KEY = an_accept_is_judged_by_its_key, "137 (lakelands#2292): a proposal on a key of a `head_only` type is accepted after a write to another key of it, and refused `Conflict` after a write to its own key", given }
check! { HEAD_ONLY_REKEY_IS_A_CHANGE = a_rekey_changes_each_type_it_reaches, "137 (lakelands#2292): a re-key of a type changes each `head_only` type that refers to it, by a reference field or by its key: a `get` and a `find` of either as of a position before the re-key are refused `head_only_past`, never answered without the record", given }
check! { HEAD_ONLY_THIN_TAKES_THE_REFILLED = an_owed_thinning_takes_what_a_recompute_rewrote, "137 and 102 (lakelands#2292): a thinning of 600 records of a `head_only` type stopped after its first part, and a function its records compute with computed again, so that no record the act has not reached keeps its state at the act's first position: an ingest at such a key is refused `thinned`, naming the type, the key and the horizon, and the writer's open finishes the act, taking each of the 600 once, `find` answering none and a `get` of the last refused `thinned`", given }
check! { HEAD_ONLY_REACTION_STANDS = a_reaction_on_a_type_alone_stands_after_an_erase, "137 (lakelands#2292): an act that takes back the value a trigger's `when` read overrules the firing on a type that keeps its history, and leaves the firing on a `head_only` type standing as it was decided: its states as of the firing are gone, so it is not judged again", given }
check! { HEAD_ONLY_PREFLIGHT_STALE = a_preflight_behind_a_change_is_stale, "137 and 116 (lakelands#2292): a removal under the id of a preflight read before a `head_only` type changed, by another source at another key, is refused `remove_report_stale`, as its past is not held; under the id of a preflight read after, it takes what it said", given }
check! { HEAD_ONLY_PAST_WALK_REFUSED = a_past_walk_over_a_type_alone_is_refused, "137 (lakelands#2292): a walk as of a position before a `head_only` type's last change, out of it over a relation its field carries or one derived from its values, or into its target over the field's relation, is refused `head_only_past`, naming the type and the position; the same walks over a type that keeps its history answer the edges it held then", given }
check! { HEAD_ONLY_CALL_SINCE_CONFLICT = a_call_on_a_key_written_since_is_a_conflict, "137 and 064 (lakelands#2292): a proposed call of a `head_only` type's record, whose key was written again since with the same inputs, is refused `Conflict` on accept, and the backing is not called", given }

/// A type of one number field, alone when `alone`.
fn ty(name: &str, alone: bool) -> TypeDecl {
    TypeDecl {
        head_only: alone,
        ..type_of(name, &[("n", StorageKind::Number)])
    }
}

/// Writes `n` = 1 to `times` at `key`, answering each write's position.
async fn writes(l: &Lake, ty: &str, key: &str, times: u32) -> Result<Vec<Position>, Failure> {
    let mut at = Vec::new();
    for n in 1..=times {
        at.push(l.upsert(ty, key, json!({ "n": n })).await?.position());
    }
    Ok(at)
}

/// `ty` `key`'s `n` at the head.
async fn n_of(l: &Lake, ty: &str, key: &str) -> Result<Option<f64>, Failure> {
    let r = l.read(ty, key).await?;
    Ok(r.fields.get("n").and_then(Value::as_f64))
}

/// What a `find` of `ty` answers as of `at`: each record's `n`, or the
/// refusal.
async fn found_at(l: &Lake, ty: &str, at: Position) -> lakelands_api::Result<Vec<f64>> {
    let ty = TypeName::from(ty);
    let reply = l.cat.find(&l.own, &ty, find_at(Some(at)));
    let records = match reply.await?.data {
        Found::Records { rows, .. } => rows,
        Found::Groups { .. } => Vec::new(),
    };
    Ok(records
        .iter()
        .filter_map(|r| r.fields.get("n").and_then(Value::as_f64))
        .collect())
}

/// Whether `answer` is the refusal `head_only_past` of `ty` as of `at`.
fn past<T>(answer: &lakelands_api::Result<T>, ty: &str, at: Position) -> bool {
    let case = answer.as_ref().err().and_then(invalid_case);
    matches!(case, Some(Case::HeadOnlyPast { ty: t, position }) if t.as_str() == ty && *position == at)
}

/// A page of one record of `ty` at the head, or after `cursor`: the
/// keys read and where the next page starts.
async fn page(
    l: &Lake,
    ty: &str,
    cursor: Option<Cursor>,
) -> lakelands_api::Result<(Vec<String>, Option<Cursor>)> {
    let asked = Find {
        limit: Some(1),
        cursor,
        ..find_at(None)
    };
    match l.cat.find(&l.own, &TypeName::from(ty), asked).await?.data {
        Found::Records {
            rows, next_cursor, ..
        } => Ok((
            rows.iter().map(|r| r.key.to_string()).collect(),
            next_cursor,
        )),
        Found::Groups { .. } => Ok((Vec::new(), None)),
    }
}

/// The states the engine keeps of each key asked, counted as the writer
/// opens the lake through [`Counted`].
async fn kept(
    store: Store,
    given: &Given,
    keys: &[(&str, &str)],
) -> Result<(Store, Vec<usize>), Failure> {
    let asked: Vec<_> = keys
        .iter()
        .map(|(t, k)| (TypeName::from(*t), RecordKey::from(*k)))
        .collect();
    let counts = Arc::new(Mutex::new(Vec::new()));
    let wrap: crate::Wrap = {
        let (asked, counts) = (asked.clone(), counts.clone());
        Arc::new(move |inner| {
            Arc::new(Counted(inner, asked.clone(), counts.clone())) as Arc<dyn EngineOpener>
        })
    };
    let store = (given.fault)(store, Seams::default(), wrap)
        .await
        .doing("the writer's open")?;
    let counts = counts.lock().unwrap_or_else(|p| p.into_inner()).clone();
    if counts.len() != asked.len() {
        return Err(Failure::new("the writer's open counted no states"));
    }
    Ok((store, counts))
}

/// The harness's engine opener whose writer's open counts the states the
/// projection keeps of each key asked, through its head.
struct Counted(
    Arc<dyn EngineOpener>,
    Vec<(TypeName, RecordKey)>,
    Arc<Mutex<Vec<usize>>>,
);

impl EngineOpener for Counted {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn log_ends(
        &self,
        at: &Location,
    ) -> lakelands_api::Result<Option<(CanonicalEvent, CanonicalEvent)>> {
        self.0.log_ends(at)
    }
    fn open_scratch(&self, at: &Location) -> lakelands_api::Result<Box<dyn LakeEngine>> {
        self.0.open_scratch(at)
    }
    fn open(&self, at: &Location, mode: OpenMode) -> lakelands_api::Result<Box<dyn LakeEngine>> {
        let engine = self.0.open(at, mode)?;
        if mode != OpenMode::Write {
            return Ok(engine);
        }
        let p = engine.projection();
        let through = p
            .folded_through()?
            .expect("the check's lake holds its writes");
        let mut counts = Vec::new();
        for (ty, key) in &self.1 {
            counts.push(p.states(ty, key, None, through, 100)?.len());
        }
        *self.2.lock().unwrap_or_else(|p| p.into_inner()) = counts;
        Ok(engine)
    }
}

async fn a_key_written_five_times_keeps_one_state(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(ty("alone", true)).await?;
    writes(&l, "alone", "k", 5).await?;
    let (store, counts) = kept(store, &given, &[("alone", "k")]).await?;
    ensure!(
        counts == [1],
        "`alone` `k`, written five times, keeps {counts:?} states, not one"
    );
    let n = n_of(&Lake::of(store.as_ref()), "alone", "k").await?;
    ensure!(
        n == Some(5.0),
        "`alone` `k` reads {n:?} at the head, not its last write 5"
    );
    Ok(())
}

async fn a_read_behind_the_last_change_is_refused(store: Store, _given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(ty("alone", true)).await?;
    l.declare(ty("other", false)).await?;
    let at = writes(&l, "alone", "k", 5).await?;
    let (before, last) = (at[3], at[4]);
    let found = found_at(&l, "alone", before).await;
    ensure!(
        past(&found, "alone", before),
        "a find as of {before}, before the last change {last}, answered {found:?}, not `head_only_past`"
    );
    let got = l
        .cat
        .get(&l.own, &TypeName::from("alone"), get_at("k", Some(at[1])))
        .await;
    ensure!(
        past(&got, "alone", at[1]),
        "a get as of {}, before the last change, answered {got:?}, not `head_only_past`",
        at[1]
    );
    let found = found_at(&l, "alone", last)
        .await
        .must("a find as of the last change")?;
    ensure!(
        found == [5.0],
        "a find as of the last change {last} answered {found:?}, not `k` at 5"
    );
    let moved = l.upsert("other", "o", json!({ "n": 1 })).await?.position();
    for p in [last, moved] {
        let found = found_at(&l, "alone", p)
            .await
            .must("a find at or after the last change")?;
        ensure!(
            found == [5.0],
            "a find as of {p}, at or after the last change {last}, answered {found:?}"
        );
        let got = l
            .cat
            .get(&l.own, &TypeName::from("alone"), get_at("k", Some(p)))
            .await;
        ensure!(
            got.is_ok(),
            "a get as of {p}, at or after the last change {last}, answered {got:?}"
        );
    }
    Ok(())
}

async fn a_next_page_over_a_change_is_refused(store: Store, _given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(ty("alone", true)).await?;
    l.declare(ty("other", false)).await?;
    writes(&l, "alone", "a", 1).await?;
    writes(&l, "alone", "b", 1).await?;
    let (first, next) = page(&l, "alone", None).await.must("a first page")?;
    l.upsert("other", "o", json!({ "n": 1 })).await?;
    let (second, _) = page(&l, "alone", next)
        .await
        .must("a next page after another type moved")?;
    let read: Vec<_> = first.iter().chain(&second).collect();
    ensure!(
        read == ["a", "b"],
        "paged across a write of another type, `alone` read {read:?}, not `a` then `b`"
    );
    let at = writes(&l, "alone", "c", 1).await?[0];
    let (_, next) = page(&l, "alone", None).await.must("a first page")?;
    writes(&l, "alone", "a", 2).await?;
    let refused = page(&l, "alone", next).await;
    ensure!(
        past(&refused, "alone", at),
        "a next page as of {at}, before `alone` changed again, answered {refused:?}, not `head_only_past`"
    );
    Ok(())
}

async fn a_type_with_its_history_beside_one_alone_keeps_it(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(ty("alone", true)).await?;
    l.declare(ty("kept", false)).await?;
    let mut at = Vec::new();
    for n in 1..=5 {
        l.upsert("alone", "k", json!({ "n": n })).await?;
        at.push(l.upsert("kept", "k", json!({ "n": n })).await?.position());
    }
    for (i, p) in at.iter().enumerate() {
        let found = found_at(&l, "kept", *p)
            .await
            .must("a find of `kept` behind its head")?;
        ensure!(
            found == [(i + 1) as f64],
            "`kept` as of {p} answered {found:?}, not {}",
            i + 1
        );
    }
    let found = found_at(&l, "alone", at[2]).await;
    ensure!(
        past(&found, "alone", at[2]),
        "`alone` as of {} answered {found:?}, not `head_only_past`",
        at[2]
    );
    let (_, counts) = kept(store, &given, &[("alone", "k"), ("kept", "k")]).await?;
    ensure!(
        counts == [1, 5],
        "`alone` and `kept`, each written five times, keep {counts:?} states, not 1 and 5"
    );
    Ok(())
}

async fn a_rebuild_keeps_one_state_of_a_type_alone(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(ty("alone", true)).await?;
    l.declare(ty("kept", false)).await?;
    writes(&l, "kept", "k", 5).await?;
    let at = writes(&l, "alone", "k", 5).await?;
    store.rebuild().await.must("rebuilding the lake")?;
    let (store, counts) = kept(store, &given, &[("alone", "k"), ("kept", "k")]).await?;
    ensure!(
        counts == [1, 5],
        "after a rebuild, `alone` and `kept` keep {counts:?} states, not 1 and 5"
    );
    let l = Lake::of(store.as_ref());
    let found = found_at(&l, "alone", at[3]).await;
    ensure!(
        past(&found, "alone", at[3]),
        "after a rebuild, `alone` as of {} answered {found:?}, not `head_only_past`",
        at[3]
    );
    let n = n_of(&l, "alone", "k").await?;
    ensure!(
        n == Some(5.0),
        "after a rebuild, `alone` `k` reads {n:?}, not 5"
    );
    Ok(())
}

async fn a_type_declared_alone_drops_its_past_once(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(ty("u", false)).await?;
    writes(&l, "u", "k", 5).await?;
    writes(&l, "u", "j", 2).await?;
    let keys = [("u", "k"), ("u", "j")];
    let (store, counts) = kept(store, &given, &keys).await?;
    ensure!(
        counts == [5, 2],
        "before the shrink, `u` keeps {counts:?} states, not 5 and 2"
    );
    let l = Lake::of(store.as_ref());
    l.declare(ty("u", true)).await?;
    let (store, counts) = kept(store, &given, &keys).await?;
    ensure!(
        counts == [1, 1],
        "declared `head_only`, `u` keeps {counts:?} states, not one of each"
    );
    let l = Lake::of(store.as_ref());
    let heads = (n_of(&l, "u", "k").await?, n_of(&l, "u", "j").await?);
    ensure!(
        heads == (Some(5.0), Some(2.0)),
        "after the shrink `u` reads {heads:?}, not 5 and 2"
    );
    l.declare(ty("u", true)).await?;
    l.upsert("u", "k", json!({ "n": 6 })).await?;
    store.rebuild().await.must("rebuilding the lake")?;
    let (store, counts) = kept(store, &given, &keys).await?;
    ensure!(
        counts == [1, 1],
        "declared so again, written and rebuilt, `u` keeps {counts:?} states, not one of each"
    );
    let l = Lake::of(store.as_ref());
    let heads = (n_of(&l, "u", "k").await?, n_of(&l, "u", "j").await?);
    ensure!(
        heads == (Some(6.0), Some(2.0)),
        "at the end `u` reads {heads:?}, not 6 and 2"
    );
    Ok(())
}

async fn taking_head_only_off_is_refused(store: Store, _given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(ty("alone", true)).await?;
    writes(&l, "alone", "k", 2).await?;
    let head = store.head().await.must("reading the head")?;
    let what = "a declaration taking `head_only` off `alone`";
    let err = refused_unmoved(
        store.as_ref(),
        head,
        what,
        l.try_declare(ty("alone", false)).await,
    )
    .await?;
    let case = invalid_case(&err);
    ensure!(
        matches!(case, Some(Case::HeadOnlyKept { ty }) if ty.as_str() == "alone"),
        "{what} was refused {err:?}, not `head_only_kept` naming `alone`"
    );
    let told = l.describe_type("alone").await?;
    ensure!(
        told.lineage.head_only,
        "after the refusal `describe` says `alone` keeps its history"
    );
    Ok(())
}

async fn a_fill_is_a_change_of_the_type(store: Store, _given: Given) -> Held {
    let token = "head_only_fill";
    let config = json!({"token": token, "echo": "code"});
    let l = super::backings::echoing(store.as_ref(), "lookup", "code", config).await?;
    let fields = vec![
        field("code", StorageKind::Text),
        computed_by("name", StorageKind::Text, "lookup", &["code"]),
    ];
    l.declare(TypeDecl {
        head_only: true,
        ..type_decl("filled", fields)
    })
    .await?;
    // The write answers where its field reads filled, the recorded
    // output's position; the write itself is the output's cause.
    l.upsert("filled", "k", json!({"code": "AT"})).await?;
    let recorded = recorded_outputs(store.as_ref()).await?;
    let [fill] = recorded.as_slice() else {
        fail!(
            "one call fills `name`; the log holds {} outputs",
            recorded.len()
        );
    };
    let Some(at) = fill.cause.filter(|c| *c < fill.position) else {
        fail!("the output at {:?} names no write before it", fill.position);
    };
    let ty = TypeName::from("filled");
    let got = l.cat.get(&l.own, &ty, get_at("k", Some(at))).await;
    ensure!(
        past(&got, "filled", at),
        "the fill changed `filled` after {at:?}: a `get` as of it must be refused \
         `head_only_past`, not {got:?}"
    );
    let found = found_at(&l, "filled", at).await;
    ensure!(
        past(&found, "filled", at),
        "the fill changed `filled` after {at:?}: a `find` as of it must be refused \
         `head_only_past`, not {found:?}"
    );
    Ok(())
}

async fn an_accept_is_judged_by_its_key(store: Store, _given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(ty("alone", true)).await?;
    writes(&l, "alone", "a", 1).await?;
    let propose = async |n: u32| {
        let write = json!({"write": "upsert", "type": "alone", "key": "a", "patch": {"n": n}});
        let proposed = l
            .cat
            .propose(&l.own, super::only::de(write), "a write".into());
        match proposed.await.must("a proposal")? {
            Outcome::Proposed { proposal, .. } => Ok(proposal),
            other => Err(Failure::new(format!("a proposal answered {other:?}"))),
        }
    };
    let other = propose(7).await?;
    writes(&l, "alone", "other", 1).await?;
    let accepted = l.cat.accept(&l.own, &other).await;
    ensure!(
        accepted.is_ok(),
        "a write to `other` leaves `a` as the proposal saw it: its accept must apply, \
         not answer {accepted:?}"
    );
    let n = n_of(&l, "alone", "a").await?;
    ensure!(
        n == Some(7.0),
        "the accepted proposal set `a` to 7; it reads {n:?}"
    );
    let own = propose(8).await?;
    writes(&l, "alone", "a", 1).await?;
    let accepted = l.cat.accept(&l.own, &own).await;
    ensure!(
        matches!(accepted, Err(Error::Conflict { .. })),
        "a write to `a` after the proposal on it: its accept must be refused `Conflict`, \
         not answer {accepted:?}"
    );
    Ok(())
}

async fn a_rekey_changes_each_type_it_reaches(store: Store, _given: Given) -> Held {
    let l = super::rekey::lake(store.as_ref(), super::rekey::IBANS).await?;
    // `payment` refers to an account by a field, `entry` by its key too.
    let account = json!({"name": "account", "type": {"kind": "reference", "target": "account"}});
    let mut keyed = account.clone();
    keyed["required"] = json!(true);
    for d in [
        json!({"declare": "type", "name": "payment", "head_only": true,
               "fields": [account, {"name": "amount", "type": {"kind": "number"}}],
               "relations": [{"name": "pays", "target": "account", "via": "account"}]}),
        json!({"declare": "type", "name": "entry", "key": ["account", "seq"], "head_only": true,
               "fields": [keyed, {"name": "seq", "type": {"kind": "number"}, "required": true},
                          {"name": "memo", "type": {"kind": "text"}}]}),
    ] {
        l.declare_json(d).await?;
    }
    let at = l
        .upsert("person", "y", json!({"name": "y"}))
        .await?
        .position();
    super::rekey::apply(store.as_ref()).await?;
    for (ty, key) in [("payment", "p1"), ("entry", "1:1")] {
        let name = TypeName::from(ty);
        let got = l.cat.get(&l.own, &name, get_at(key, Some(at))).await;
        ensure!(
            past(&got, ty, at),
            "the re-key of `account` rewrote `{ty}` after {at:?}: a `get` of `{key}` as of it \
             must be refused `head_only_past`, not {got:?}"
        );
        let found = l.cat.find(&l.own, &name, find_at(Some(at))).await.map(drop);
        ensure!(
            past(&found, ty, at),
            "the re-key of `account` rewrote `{ty}` after {at:?}: a `find` as of it must be \
             refused `head_only_past`, not {found:?}"
        );
    }
    Ok(())
}

async fn an_owed_thinning_takes_what_a_recompute_rewrote(store: Store, given: Given) -> Held {
    let fails: Fails = Arc::default();
    let store = (given.fault)(store, Seams::default(), failing(&fails))
        .await
        .doing("the harness opened no lake")?;
    let l = Lake::of(store.as_ref());
    let rated = json!({"declare": "function", "name": "rated", "backing": "expr",
        "inputs": [{"name": "net", "type": {"kind": "decimal"}}],
        "expr": "net * setting('rate')"});
    l.set("rate", json!("2")).await?;
    l.declare_json(rated).await?;
    let fields = vec![
        sourced("at", StorageKind::DateTime),
        sourced("net", StorageKind::Decimal),
        computed_by("gross", StorageKind::Decimal, "rated", &[]),
    ];
    l.declare(TypeDecl {
        head_only: true,
        ..type_decl("metered", fields)
    })
    .await?;
    let jan = |i: u32| json!({"at": "2026-01-01T00:00:00Z", "net": i.to_string()});
    let records = (0..600)
        .map(|i| source_record("metered", &format!("r{i:03}"), jan(i)))
        .collect();
    l.ingest("meter", records)
        .await
        .must("feeding 600 records")?;
    let start = store.head().await.must("reading the head")?;
    let (ty, horizon) = (TypeName::from("metered"), Timestamp::parse(HORIZON));
    let horizon = horizon.expect("an instant");
    let thin = Thin {
        by: "at".into(),
        before: horizon,
    };
    // The act stops after its first part, the rest of its keys owed.
    fails[12].store(2, Ordering::SeqCst);
    let stopped = store.thin_values(&ty, &thin, false).await;
    let after = events_after(store.as_ref(), start).await?;
    let kinds: Vec<_> = after.iter().map(|e| e.body.kind()).collect();
    ensure!(
        stopped.is_err() && kinds == ["values_thinned"],
        "the act stops after its first part: {stopped:?}, the log {kinds:?}"
    );
    // Computed again, each record the act has not reached is rewritten by
    // an event that names no key, and its state at the act's first
    // position is gone.
    l.set("rate", json!("5")).await?;
    let again = l.cat.recompute(&l.own, Recompute::Function("rated".into()));
    again.await.must("computing `rated` again")?;
    let fed = l.ingest("meter", vec![source_record("metered", "r599", jan(1))]);
    let fed = fed.await;
    let named = |said: Option<&Case>| {
        matches!(said, Some(Case::Thinned { ty, key, before })
            if ty.as_str() == "metered" && key.as_str() == "r599" && before == &horizon)
    };
    ensure!(
        named(invalid_case(&fed)),
        "the owed act takes `r599`, rewritten since its first position: an ingest at it must be \
         refused `thinned`, not {fed:?}"
    );
    let store = (given.reopen)(store, Seams::default())
        .await
        .doing("the writer's open")?;
    let l = Lake::of(store.as_ref());
    settles(6_000, Duration::from_millis(5), || async {
        let after = events_after(store.as_ref(), start).await?;
        let mut taken = Vec::new();
        for e in &after {
            if let EventBody::ValuesThinned { keys, .. } = &e.body {
                taken.extend(keys.iter().map(|k| k.to_string()));
            }
        }
        let once: BTreeSet<_> = taken.iter().cloned().collect();
        let wholes = (after.iter()).filter(|e| e.body.kind() == "act_whole");
        let wholes = wholes.count();
        let found = l.all_found("metered", find_at(None)).await?;
        ensure!(
            wholes == 1 && taken.len() == 600 && once.len() == 600 && found.is_empty(),
            "the open finishes the act: {wholes} wholes, {} keys taken, {} of them once, \
             `metered` finds {}",
            taken.len(),
            once.len(),
            found.len()
        );
        Ok(())
    })
    .await?;
    let got = l.cat.get(&l.own, &ty, get_at("r599", None)).await;
    ensure!(
        named(invalid_case(&got)),
        "the act took `r599`: a `get` of it must be refused `thinned`, not {got:?}"
    );
    Ok(())
}

async fn a_reaction_on_a_type_alone_stands_after_an_erase(store: Store, _given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    let s = store.as_ref();
    for (name, alone) in [("fee", true), ("kept", false)] {
        let fields = vec![
            field("owner", StorageKind::Text),
            sourced("amount", StorageKind::Number),
        ];
        l.declare(TypeDecl {
            head_only: alone,
            ..type_decl(name, fields)
        })
        .await?;
        let trigger = json!({"declare": "trigger", "name": format!("spent_{name}"), "on": name,
            "when": "amount > 0"});
        l.declare_json(trigger).await?;
        l.upsert(name, "c1", json!({"owner": "alice"})).await?;
    }
    let from = s.head().await.must("reading the head")?;
    let fed = ["fee", "kept"].map(|ty| source_record(ty, "c1", json!({"amount": 3})));
    l.ingest("s1", fed.to_vec()).await.must("feeding s1")?;
    let far = Selection::WrittenBefore(Timestamp::from_date(9999, 1, 1).expect("a date"));
    (s.remove_values(&"s1".into(), &far, false, None).await).must("removing s1")?;
    let polled = s
        .feed()
        .poll(
            &Principal::store(s.lake()),
            from,
            &FeedFilter::default(),
            u32::MAX,
        )
        .await;
    let polled = polled.must("polling past the act")?;
    let fired = |t: &str| {
        (polled.events.iter())
            .find(|e| matches!(&e.body, EventBody::TriggerFired { ty, .. } if ty.as_str() == t))
            .map(|e| e.position)
    };
    let (fee, kept) = (fired("fee"), fired("kept"));
    ensure!(
        fee.is_some_and(|p| !polled.overruled.contains(&p))
            && kept.is_some_and(|p| polled.overruled.contains(&p)),
        "the act takes back `amount`: the firing on `kept` is overruled and the one on `fee`, \
         whose states then are gone, stands; `fee` fired at {fee:?}, `kept` at {kept:?}, \
         overruled {:?}",
        polled.overruled
    );
    Ok(())
}

async fn a_preflight_behind_a_change_is_stale(store: Store, _given: Given) -> Held {
    let (l, s) = (Lake::of(store.as_ref()), store.as_ref());
    let dues = vec![sourced("amount", StorageKind::Number)];
    (l.declare(TypeDecl {
        head_only: true,
        ..type_decl("dues", dues)
    }))
    .await?;
    let fed = |key: &str| vec![source_record("dues", key, json!({"amount": 1}))];
    l.ingest("s1", fed("a")).await.must("feeding s1")?;
    let (s1, far) = (
        SourceId::from("s1"),
        Selection::WrittenBefore(Timestamp::from_date(9999, 1, 1).expect("a date")),
    );
    let report = s
        .remove_values_preflight(&s1, &far)
        .await
        .must("the preflight")?;
    l.ingest("s2", fed("b")).await.must("feeding s2")?;
    let e = s
        .remove_values(&s1, &far, false, Some(&report.report_id))
        .await;
    let e = e.must_fail("a removal under an id read before `dues` changed")?;
    ensure!(
        matches!(invalid_case(&e), Some(Case::RemoveReportStale)),
        "`s2` wrote `dues` after the preflight: the removal under its id must be refused \
         `remove_report_stale`, not {e:?}"
    );
    let report = s
        .remove_values_preflight(&s1, &far)
        .await
        .must("the preflight again")?;
    let done = s
        .remove_values(&s1, &far, false, Some(&report.report_id))
        .await;
    done.must("the removal under an id read at the head")?;
    let left = l.all_found("dues", Find::default()).await?;
    let left: Vec<_> = (left.iter())
        .filter(|r| r.fields.get("amount").is_some_and(|v| !v.is_null()))
        .map(|r| r.key.as_str())
        .collect();
    ensure!(
        left == ["b"],
        "the removal of `s1` takes `a`'s amount and leaves `b`'s: {left:?}"
    );
    Ok(())
}

/// The edges (from key, to key) a walk over `relation` answers as of `at`.
async fn walked(
    l: &Lake,
    (ty, key): (&str, &str),
    relation: &str,
    walk: Walk,
    at: Position,
) -> lakelands_api::Result<Vec<(String, String)>> {
    let mut p = pattern(ty, Some(key), vec![step(relation, walk)], Projection::Graph);
    p.at.as_of = Some(at);
    let edges = match l.cat.query(&l.own, p).await?.data {
        QueryResult::Graph { edges, .. } => edges,
        _ => Vec::new(),
    };
    let ends = |e: &Edge| (e.from.1.as_str().to_owned(), e.to.1.as_str().to_owned());
    Ok(edges.iter().map(ends).collect())
}

async fn a_past_walk_over_a_type_alone_is_refused(store: Store, _given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    let name = json!([{"name": "name", "type": {"kind": "text"}}]);
    l.declare_json(json!({"declare": "type", "name": "account", "fields": name}))
        .await?;
    let fields = json!([{"name": "account", "type": {"kind": "reference", "target": "account"}},
                        {"name": "region", "type": {"kind": "text"}}]);
    let near = json!({"match": [{"from": "region", "to": "name"}]});
    for (ty, alone, via, by) in [
        ("payment", true, "pays", "near"),
        ("invoice", false, "bills", "close"),
    ] {
        l.declare_json(
            json!({"declare": "type", "name": ty, "head_only": alone, "fields": fields,
            "relations": [{"name": via, "target": "account", "via": "account"},
                          {"name": by, "target": "account", "derived": near}]}),
        )
        .await?;
    }
    for (key, region) in [("a1", "north"), ("a2", "south")] {
        l.upsert("account", key, json!({"name": region})).await?;
    }
    let to = |a: &str, r: &str| json!({"account": a, "region": r});
    for ty in ["payment", "invoice"] {
        l.upsert(ty, "p", to("a1", "north")).await?;
    }
    let at = store.head().await.must("reading the head")?;
    for ty in ["payment", "invoice"] {
        l.upsert(ty, "p", to("a2", "south")).await?;
    }
    let walks = |ty: &'static str, via: &'static str, by: &'static str| {
        [
            ((ty, "p"), via, Walk::Out),
            (("account", "a1"), via, Walk::In),
            ((ty, "p"), by, Walk::Out),
        ]
    };
    for (from, relation, walk) in walks("payment", "pays", "near") {
        let got = walked(&l, from, relation, walk, at).await;
        ensure!(
            past(&got, "payment", at),
            "`payment` changed after {at:?}: a walk from {from:?} over `{relation}` as of it \
             must be refused `head_only_past`, not {got:?}"
        );
    }
    let held = [("p", "a1")].map(|(a, b)| (a.to_owned(), b.to_owned()));
    for (from, relation, walk) in walks("invoice", "bills", "close") {
        let got = walked(&l, from, relation, walk, at).await;
        ensure!(
            got.as_ref().is_ok_and(|e| *e == held),
            "`invoice` keeps its history: a walk from {from:?} over `{relation}` as of {at:?} \
             answers the edge it held then, p to a1, not {got:?}"
        );
    }
    Ok(())
}

async fn a_call_on_a_key_written_since_is_a_conflict(store: Store, _given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(json!({
        "declare": "function", "name": "notify", "backing": crate::backing::KIND,
        "risk": "high", "inputs": [{"name": "subject", "type": {"kind": "text"}}],
        "config": {"token": "head_only_call", "echo": "subject"}
    }))
    .await?;
    let text = |n| field(n, StorageKind::Text);
    let notice = computed_by("notice", StorageKind::Text, "notify", &["subject"]);
    let mut ticket = type_decl("ticket", vec![text("subject"), text("note"), notice]);
    ticket.head_only = true;
    l.declare(ticket).await?;
    l.upsert("ticket", "t", json!({"subject": "a"})).await?;
    let listed = l.cat.proposals(&l.own, ProposalFilter::default()).await;
    let listed = listed.must("listing proposals")?.data;
    let [call] = listed.as_slice() else {
        return Err(Failure::new(format!("one call proposed, not {listed:?}")));
    };
    l.upsert("ticket", "t", json!({"note": "n"})).await?;
    let accepted = l.cat.accept(&l.own, &call.id).await;
    ensure!(
        matches!(accepted, Err(Error::Conflict { .. })),
        "`t` was written after its call was proposed, its state then not held: the accept \
         must be refused `Conflict`, not answer {accepted:?}"
    );
    let made = crate::backing::made("head_only_call");
    ensure!(made == 0, "a refused accept made {made} calls");
    Ok(())
}
