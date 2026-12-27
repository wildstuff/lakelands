//! A record's, a field's or a quarantined row's values erased from the
//! whole history in one act
//! (`docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`):
//! every hand's values of the selection read as erased at every
//! position, the record stays live, keys, references and `initial`
//! values stay, and the act is one `values_erased` event.

use lakelands_api::engine::OpenMode;
use lakelands_api::error::Flaw;
use lakelands_api::event::OLDEST_LOG_FORMAT;
use lakelands_api::location::EngineConfig;
use lakelands_api::quarantine::{ClosedWhy, QuarantineId};
use lakelands_api::seam::ERASE_ON_CLOSE_SETTING;
use lakelands_api::write::{EraseReport, Selection};
use lakelands_api::{IngestOpts, Origin};

use super::erasable::{Keys, again, person, with};
use super::forgotten::{Fails, failing};
use super::migrate::migrated;
use super::only::holder;
use super::quarantine::{closed_as, fed, inv, invoice, kept, qid, quarantine_at, resubmitting};
use super::removed::{Gate, Opens, at, erased, tracked, visits};
use crate::fixture::{derived, refused_as, source_record};
use crate::prelude::*;

check! { ERASE_RECORD = an_erase_by_record_erases_it_at_every_position, "115: an erase by record erases every value of the record, authored and sourced, and no read returns one at the head or at an earlier position" }
check! { ERASE_FIELD = an_erase_by_field_leaves_the_other_values, "115: an erase by field erases that field's values and leaves the record's other values standing" }
check! { ERASE_KEEPS = keys_and_references_are_never_taken, "115: the key field and a reference field are never taken, still read, and the type is counted in `kept`" }
check! { ERASE_EVERY_HAND = an_erase_takes_every_hands_values, "115: an erase takes an authored and a sourced value of the same record; `remove_values` still takes only its source's" }
check! { ERASE_STAYS_LIVE = an_erased_record_stays_live, "115: a record left holding no erasable value stays live and reads with its values erased and its provenance kept" }
check! { ERASE_NOTHING = an_erase_of_nothing_appends_nothing, "115: an erase that would take nothing appends nothing, leaves the head where it was and says so" }
check! { ERASE_QUARANTINED = an_erase_by_quarantine_id_closes_it_removed, "115: an erase by quarantine id appends one `values_erased` and closes the open entry `removed` in the same append" }
check! { ERASE_CLOSED_ENTRY = erasing_a_closed_entry_appends_no_close, "115: erasing a dismissed entry appends `values_erased` alone and the entry keeps its first close" }
check! { ERASE_SHREDDED = require_shredded_refuses_a_plaintext_value, "115: `require_shredded` refuses an erase while a value is plaintext, as `erase_not_shredded` naming the count the report lists in `unshredded`, and appends nothing" }
check! { ERASE_APART = an_apart_key_is_destroyed, "115, 126 (lakelands#1935): erasing a quarantined row its delivery sealed apart destroys that delivery's apart key, the report naming it and counting the sealed `name` shredded and the plain `id` redacted only; erasing the record `r`, sealed apart in a delivery of its own, does so too; and the export still imports", given }
check! { ERASE_NOT_REMOVE = remove_values_refuses_the_new_selections, "115: `remove_values` refuses a record and a quarantined selection as `remove_erases`, naming `erase_values`, and appends nothing" }
check! { ERASE_ON_DISMISS = a_dismiss_erases_with_the_setting_on, "115: with `erase_on_close` set, a dismiss appends `quarantine_closed` and then `values_erased` of the id" }
check! { ERASE_ON_LANDING = a_landing_erases_only_with_the_setting_on, "115: with `erase_on_close` set, a close by landing erases the quarantined copy in the same append; with it unset, the close erases nothing" }
check! { ERASE_CARRIED = export_import_and_reopen_answer_the_erased_values, "115: an export, its import and the lake opened again answer the same erased values as the lake", given }
check! { ERASE_REBUILT = every_rebuild_road_answers_the_erased_values, "115 and 071: a rebuild, an open to rebuild, a writer's open of a projection an older build laid out, the next open or a standby taking over after that one died at any of its writes, and one that finds no projection each answer the values erased and removed before it as erased from their first read, at the head and at the position before the acts, whether they were sealed or not", given }
check! { ERASE_MIGRATED = a_migration_converts_what_an_act_left_of_a_record, "065, 058 and 115: an erase of a record or a field, a removal and a forget after a migration that made the field required, retyped it or re-keyed its type by a computed field each finish, the value read at no position, with the type's provenance kept or not, the other records unchanged, and every rebuild road answers the same", given }
check! { ERASE_THEN_MIGRATED = a_key_moved_after_an_erase_brings_nothing_back, "115, 058 and 065: of two records one delivery of a source brought, sealed under one key, one is erased and then the type's key moves, away from a field of its own or from one an older declaration computed from the erased field: the erased value itself and its box appear in no event of the change, which writes once more the old key the log already held, in the second case one computed from that value; no read returns the value, at the head or before the erase, to the writer, to a reader before a writer opens to rebuild, to that writer or to a reader after it; the other record keeps its value. The check guards the rebuild, the fold of the log: it passes on the store of v0.44.0 too", given }
check! { ERASE_VERIFIES = an_export_with_values_erased_verifies, "115: a verifier of an export holding `values_erased` answers it whole", given }
check! { ERASE_SOURCES = the_report_names_the_sources, "115: the report names each source that wrote a value of the erased record, and no author" }
check! { ERASE_NOT_AS_REMOVED = a_values_removed_of_a_record_is_damage, "115: a `values_removed` whose selection is a record, its hash made right, is refused as damage by a verifier and by an import", given }
check! { ERASE_IN_OLDEST_FORMAT = a_values_erased_in_the_oldest_format_is_damage, "115 and 054: a lake of format 23 carrying a `values_erased`, a body format 23 has not, its hashes and `lake_created` made right, is refused by its verification and its import at the erase's position as damage, naming the body and the two formats", given }
check! { ERASE_FOLLOWS_REKEY = an_erase_follows_the_records_keys_back, "115: an erase by record follows the record backwards through a re-keying and erases the writes made at the key it held before" }
check! { ERASE_TAKEN_KEY = a_taken_key_ends_the_chain, "115: a key another record took after a re-keying ends the chain: that record's writes are not selected and still read" }
check! { ERASE_NOT_SYS = a_sys_type_is_not_erased, "115: a selection of a `sys.` type is refused as `not_found`, as an unknown type is, and the head does not move" }
check! { ERASE_PREFLIGHT = a_preflight_appends_nothing, "115: a preflight appends nothing, leaves the head where it was and answers the counts the act answers; the act under its report id runs" }
check! { ERASE_ON_RESUBMIT = a_resubmission_erases_as_the_system, "115: with `erase_on_close` set, a resubmission by a holder who may write and ingest and is not the erase's caller closes and erases in its append, the erase written by the system; with it unset, nothing is erased" }
check! { ERASE_NOT_ON_ACT = a_forget_and_a_purge_erase_no_second_time, "115: with `erase_on_close` set, a forget and a purge close their source's open entries `forgotten` and `purged` and append no `values_erased`: such a close already erases through its own event" }
check! { ERASE_ON_CLOSE_APART = a_close_destroys_the_apart_key, "115: with `erase_on_close` set, dismissing a row its delivery sealed apart erases it and destroys that delivery's apart key, as the act's erase of it does", given }

/// `visit` `v1` of `site` `s1`: `duration`, `place` and `site` from
/// `tracker`, then an authored `note`. The head after the ingest.
async fn one(store: &dyn LakeStore, l: &Lake) -> Result<Position, Failure> {
    visits(l).await?;
    l.upsert("site", "s1", json!({"name": "s1"})).await?;
    let v1 = json!({"id": "v1", "duration": 10, "place": "Pier", "site": "s1"});
    let records = vec![source_record("visit", "v1", v1)];
    l.ingest("tracker", records).await.must("ingesting v1")?;
    let mid = store.head().await.must("reading the head")?;
    l.upsert("visit", "v1", json!({"note": "hi"})).await?;
    Ok(mid)
}

pub(super) fn rec(ty: &str, key: &str, field: Option<&str>) -> Selection {
    Selection::Record {
        ty: ty.into(),
        key: key.into(),
        field: field.map(Into::into),
    }
}

/// Whether `r` holds no value of `f` and says it was erased.
fn gone(r: &lakelands_api::Record, f: &str) -> bool {
    !r.fields.contains_key(f) && r.meta.get(f).is_some_and(|m| m.erased)
}

async fn erase(store: &dyn LakeStore, s: &Selection) -> Result<EraseReport, Failure> {
    store
        .erase_values(s, false, None, false)
        .await
        .must("erasing")
}

async fn found(
    l: &Lake,
    ty: &str,
    key: &str,
    when: Option<Position>,
) -> Result<lakelands_api::Record, Failure> {
    at(l, ty, key, when)
        .await?
        .ok_or_else(|| Failure::new(format!("`{ty}` `{key}` is found as of {when:?}")))
}

/// The bodies after `after`, as their kinds.
async fn kinds(store: &dyn LakeStore, after: Position) -> Result<Vec<EventBody>, Failure> {
    Ok(events_after(store, after)
        .await?
        .into_iter()
        .map(|e| e.body)
        .collect())
}

fn is_erase(b: &EventBody) -> bool {
    matches!(b, EventBody::ValuesErased { .. })
}

fn closed(b: &EventBody, why: ClosedWhy) -> bool {
    matches!(b, EventBody::QuarantineClosed { why: w, .. } if *w == why)
}

async fn an_erase_by_record_erases_it_at_every_position(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let mid = one(store.as_ref(), &l).await?;
    erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    for when in [None, Some(mid)] {
        let r = found(&l, "visit", "v1", when).await?;
        for f in ["duration", "place"] {
            ensure!(
                gone(&r, f),
                "`{f}` of v1 reads erased as of {when:?}; it reads {r:?}"
            );
        }
    }
    let r = found(&l, "visit", "v1", None).await?;
    ensure!(
        gone(&r, "note"),
        "the authored `note` of v1 reads erased; it reads {r:?}"
    );
    Ok(())
}

async fn an_erase_by_field_leaves_the_other_values(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    erase(store.as_ref(), &rec("visit", "v1", Some("duration"))).await?;
    let r = found(&l, "visit", "v1", None).await?;
    ensure!(
        gone(&r, "duration")
            && r.fields.get("place") == Some(&json!("Pier"))
            && r.fields.get("note") == Some(&json!("hi")),
        "an erase of `duration` takes it alone; v1 reads {r:?}"
    );
    Ok(())
}

async fn keys_and_references_are_never_taken(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    let report = erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    ensure!(
        report.kept.iter().any(|k| k.ty.as_str() == "visit"),
        "the report counts `visit` in `kept`; it answered {report:?}"
    );
    let r = found(&l, "visit", "v1", None).await?;
    ensure!(
        r.fields.get("id") == Some(&json!("v1")) && r.fields.get("site") == Some(&json!("s1")),
        "the key `id` and the reference `site` still read; v1 reads {r:?}"
    );
    Ok(())
}

async fn an_erase_takes_every_hands_values(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    tracked(&l, &[("v2", 20)]).await?;
    l.upsert("visit", "v2", json!({"note": "kept"})).await?;
    erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    let r = found(&l, "visit", "v1", None).await?;
    ensure!(
        gone(&r, "note") && gone(&r, "duration"),
        "an authored and a sourced value of v1 both go; v1 reads {r:?}"
    );
    let all = Selection::WrittenBefore(Timestamp::from_date(9999, 1, 1).expect("a date"));
    let removed = store
        .remove_values(&"tracker".into(), &all, false, None)
        .await;
    removed.must("removing tracker's values")?;
    let r = found(&l, "visit", "v2", None).await?;
    ensure!(
        r.fields.get("note") == Some(&json!("kept")) && erased(&r, "duration", "tracker"),
        "`remove_values` takes tracker's `duration` of v2 and leaves its authored `note`; v2 reads {r:?}"
    );
    Ok(())
}

async fn an_erased_record_stays_live(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    let r = at(&l, "visit", "v1", None).await?;
    ensure!(
        r.as_ref().is_some_and(|r| erased(r, "duration", "tracker")),
        "v1 is still found, its `duration` erased with `tracker` its source; it reads {r:?}"
    );
    Ok(())
}

async fn an_erase_of_nothing_appends_nothing(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    let before = store.head().await.must("reading the head")?;
    let again = erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    head_unmoved(store.as_ref(), before, "an erase of what is already erased").await?;
    ensure!(
        again
            .said()
            .iter()
            .any(|s| s.contains("Nothing is left to erase")),
        "a repeated erase says nothing is left; it said {:?}",
        again.said()
    );
    Ok(())
}

async fn an_erase_by_quarantine_id_closes_it_removed(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let id = quarantine_at(&l, "erp", "r1", "k1").await?;
    let before = store.head().await.must("reading the head")?;
    let report = erase(store.as_ref(), &Selection::Quarantined(id.clone())).await?;
    let got = kinds(store.as_ref(), before).await?;
    ensure!(
        got.len() == 2 && is_erase(&got[0]) && closed(&got[1], ClosedWhy::Removed),
        "the erase appends `values_erased` and a `removed` close; it appended {got:?}"
    );
    ensure!(
        report.quarantined.as_ref() == Some(&id),
        "the report names the id it closed; it answered {report:?}"
    );
    let why = closed_as(&l, id).await?;
    ensure!(
        why == Some(ClosedWhy::Removed),
        "the entry closed `removed`; it reads {why:?}"
    );
    Ok(())
}

async fn erasing_a_closed_entry_appends_no_close(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let id = quarantine_at(&l, "erp", "r1", "k1").await?;
    l.cat
        .dismiss_quarantined(&l.own, &id)
        .await
        .must("dismissing")?;
    let before = store.head().await.must("reading the head")?;
    erase(store.as_ref(), &Selection::Quarantined(id.clone())).await?;
    let got = kinds(store.as_ref(), before).await?;
    ensure!(
        got.len() == 1 && is_erase(&got[0]),
        "erasing a dismissed entry appends `values_erased` alone; it appended {got:?}"
    );
    let why = closed_as(&l, id).await?;
    ensure!(
        why == Some(ClosedWhy::Dismissed),
        "the entry keeps its dismiss; it reads {why:?}"
    );
    Ok(())
}

async fn require_shredded_refuses_a_plaintext_value(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    let s = rec("visit", "v1", None);
    let pre = store
        .erase_values(&s, false, None, true)
        .await
        .must("a preflight")?;
    let n = pre.unshredded;
    ensure!(
        n > 0,
        "v1's plaintext values are listed in `unshredded`; it answered {pre:?}"
    );
    let before = store.head().await.must("reading the head")?;
    let answer = store.erase_values(&s, true, None, false).await;
    refused_as(
        "an erase requiring its values shredded",
        answer,
        "`erase_not_shredded`",
        |s: &Said| matches!(s.case, Case::EraseNotShredded { count } if count == n),
    )?;
    head_unmoved(store.as_ref(), before, "a refused erase").await
}

async fn an_apart_key_is_destroyed(store: Store, given: Given) -> Held {
    let (keys, store) = reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let q = source_record("person", "q", json!({"id": "q", "name": "Quin", "zz": 1}));
    let opts = IngestOpts {
        sealed_apart: true,
        ..kept("mon")
    };
    fed(&l, &l.own, "crm", opts, vec![q])
        .await
        .must("quarantining q apart")?;
    let (lake, crm) = (store.lake().clone(), SourceId::from("crm"));
    let apart = keys.apart(&lake, &crm);
    ensure!(
        !apart.is_empty(),
        "the delivery sealed q apart under its own key"
    );
    let report = erase(
        store.as_ref(),
        &Selection::Quarantined(qid("crm", "mon", 0)),
    )
    .await?;
    // Only a sealed cell goes with the key; a plain one is redacted only.
    let shredded = |f: &str| (report.fields.iter()).find(|t| t.field.as_str() == f);
    let shredded = (
        shredded("name").map(|t| t.shredded),
        shredded("id").map(|t| t.shredded),
    );
    ensure!(
        report.apart == apart && shredded == (Some(1), Some(0)),
        "the report names {apart:?} in `apart` and counts `name` shredded, `id` not; it \
         answered {report:?}"
    );
    let left = keys.apart(&lake, &crm);
    ensure!(
        left.is_empty(),
        "the apart key is destroyed; the key store still holds {left:?}"
    );
    // A record's delivery of its own goes with the record's erase (126).
    let r = source_record("person", "r", json!({"id": "r", "name": "Rae"}));
    let opts = IngestOpts {
        delivery: Some("own".into()),
        sealed_apart: true,
        ..IngestOpts::default()
    };
    fed(&l, &l.own, "crm", opts, vec![r])
        .await
        .must("ingesting r apart")?;
    let own = keys.apart(&lake, &crm);
    let report = erase(store.as_ref(), &rec("person", "r", None)).await?;
    let left = keys.apart(&lake, &crm);
    ensure!(
        own.len() == 1 && report.apart == own && left.is_empty(),
        "r's erase names and destroys {own:?}; it answered {report:?}, the key store holding {left:?}"
    );
    let base = given.scratch.clone();
    let _ = std::fs::remove_dir_all(&base);
    lakelands_core::export::write(store.as_ref(), &base.join("x"))
        .await
        .must("exporting")?;
    let imported = (given.import)(base.join("x"), lake, None, with(&keys)).await;
    ensure!(
        imported.is_ok(),
        "the export imports, its erased cells not read as lost keys; it answered {:?}",
        imported.err()
    );
    Ok(())
}

async fn remove_values_refuses_the_new_selections(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    let before = store.head().await.must("reading the head")?;
    let q = QuarantineId {
        source: "tracker".into(),
        delivery: "d".into(),
        index: 0,
    };
    for s in [rec("visit", "v1", None), Selection::Quarantined(q)] {
        let answer = store
            .remove_values(&"tracker".into(), &s, false, None)
            .await;
        refused_as(
            "`remove_values` of an erase's selection",
            answer,
            "`remove_erases`",
            |s: &Said| matches!(s.case, Case::RemoveErases),
        )?;
    }
    head_unmoved(store.as_ref(), before, "a refused removal").await
}

async fn a_dismiss_erases_with_the_setting_on(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    l.set(ERASE_ON_CLOSE_SETTING, json!(true)).await?;
    let id = quarantine_at(&l, "erp", "r1", "k1").await?;
    let before = store.head().await.must("reading the head")?;
    l.cat
        .dismiss_quarantined(&l.own, &id)
        .await
        .must("dismissing")?;
    let got = kinds(store.as_ref(), before).await?;
    ensure!(
        got.len() == 2 && closed(&got[0], ClosedWhy::Dismissed) && is_erase(&got[1]),
        "a dismiss appends its close and then `values_erased`; it appended {got:?}"
    );
    Ok(())
}

async fn a_landing_erases_only_with_the_setting_on(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    for (on, delivery, key) in [(true, "r1", "k1"), (false, "r2", "k2")] {
        l.set(ERASE_ON_CLOSE_SETTING, json!(on)).await?;
        quarantine_at(&l, "erp", delivery, key).await?;
        let before = store.head().await.must("reading the head")?;
        l.upsert("invoice", key, json!({"note": "seen"})).await?;
        let got = kinds(store.as_ref(), before).await?;
        let landed = got.iter().any(|b| closed(b, ClosedWhy::Landed));
        let erases = got.last().is_some_and(is_erase);
        ensure!(
            landed && erases == on && got.iter().filter(|b| is_erase(b)).count() == usize::from(on),
            "a landing with `erase_on_close` {on} closes `landed` and erases {}; it appended {got:?}",
            if on { "the copy last" } else { "nothing" }
        );
    }
    Ok(())
}

/// Each fixed field of v1 as `l` reads it at the head.
async fn read_v1(l: &Lake) -> Result<Value, Failure> {
    let r = found(l, "visit", "v1", None).await?;
    let of = |f: &str| json!([r.fields.get(f), r.meta.get(f).is_some_and(|m| m.erased)]);
    Ok(json!([
        of("id"),
        of("duration"),
        of("place"),
        of("note"),
        of("site")
    ]))
}

async fn export_import_and_reopen_answer_the_erased_values(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    let here = read_v1(&l).await?;
    let base = given.scratch.clone();
    let _ = std::fs::remove_dir_all(&base);
    lakelands_core::export::write(store.as_ref(), &base.join("x"))
        .await
        .must("exporting")?;
    let lake = store.lake().clone();
    let imported = (given.import)(base.join("x"), lake, None, Seams::default()).await;
    let imported = imported.map_err(|e| Failure::new(format!("importing the export: {e:?}")))?;
    let there = read_v1(&Lake::of(imported.store.as_ref())).await?;
    ensure!(
        there == here,
        "the import reads v1 as {there}; the lake reads {here}"
    );
    drop(imported);
    let store = again(&given.reopen, store, Seams::default(), "after the erase").await?;
    let reopened = read_v1(&Lake::of(store.as_ref())).await?;
    ensure!(
        reopened == here,
        "the lake opened again reads v1 as {reopened}; it read {here}"
    );
    Ok(())
}

/// The records a check of the rebuild roads reads, each at every position.
struct Reads<'a>(&'a [&'a str], &'a [&'a str], &'a [Option<Position>]);

/// What `reads` answer.
async fn answers(l: &Lake, reads: &Reads<'_>) -> Result<Vec<Value>, Failure> {
    let mut all = Vec::new();
    for ty in reads.0 {
        for key in reads.1 {
            for when in reads.2 {
                let r = at(l, ty, key, *when).await?;
                all.push(json!([ty, key, when, r.map(|r| r.fields)]));
            }
        }
    }
    Ok(all)
}

/// Holds that `store` answers `want` to `reads`, after `road`.
async fn judge(road: &str, store: &Store, reads: &Reads<'_>, want: &[Value]) -> Held {
    let got = answers(&Lake::of(store.as_ref()), reads).await?;
    let back: Vec<_> = got.iter().zip(want).filter(|(g, w)| g != w).collect();
    ensure!(
        back.is_empty(),
        "{road} answers otherwise than before it (now, before): {back:?}"
    );
    Ok(())
}

/// `keys` bound to a lake whose writer's turns, after the one its open
/// takes, wait until the second is dropped: no job of the open restates
/// what the open itself answers.
fn held(keys: &Arc<Keys>) -> (Seams, Opens) {
    let gate = Arc::new(Gate::default());
    gate.arm();
    gate.let_one_through();
    let seams = Seams {
        meter: Some(gate.clone()),
        ..with(keys)
    };
    (seams, Opens(gate))
}

/// A reader of `lake`, which no handle has open.
async fn reader(given: &Given, lake: &lakelands_api::LakeId) -> Result<Store, Failure> {
    let (none, seams): (crate::Lines, _) =
        (Box::new(|_, _| (Vec::new(), 0)), with(&Arc::default()));
    let open = (given.continued)(None, lake.clone(), none, OpenMode::Read, seams).await;
    open.doing("reading the log")?.opened.doing("opening")
}

/// `store` closed, its jobs let through, and a reader in its place once
/// nothing holds its lake: the next open finds no handle on the projection.
async fn alone(given: &Given, store: Store, opens: Opens) -> Result<Store, Failure> {
    let (lake, gate) = (store.lake().clone(), opens.0.clone());
    drop(opens);
    store.close().await.must("closing")?;
    drop(store);
    settles(30_000, Duration::from_millis(2), || async {
        let held = Arc::strong_count(&gate);
        ensure!(held == 1, "{held} hold the closed lake's meter");
        Ok(())
    })
    .await?;
    reader(given, &lake).await
}

async fn every_rebuild_road_answers_the_erased_values(store: Store, given: Given) -> Held {
    let keys = Arc::new(Keys::default());
    let store = again(&given.reopen, store, with(&keys), "with keys").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let mut plain = person();
    plain.name = "plain".into();
    plain.fields.iter_mut().for_each(|f| f.erasable = false);
    l.declare(plain).await?;
    for ty in ["person", "plain"] {
        for held in ["whole field kept", "lone", "noted"] {
            let of = |k| json!({"id": k, "name": "Ada", "city": "Ulm"});
            let rows = held.split(' ').map(|k| source_record(ty, k, of(k)));
            brought(&l, ty, held, rows.collect()).await?;
        }
        l.upsert(ty, "noted", json!({"note": "hi"})).await?;
        l.upsert(ty, "whole", json!({"note": "hi"})).await?;
    }
    filled(&l, "plain").await?;
    let then = store.head().await.must("reading the head")?;
    let keys_read = ["whole", "field", "kept", "lone", "noted"];
    let reads = Reads(&["person", "plain"], &keys_read, &[None, Some(then)]);
    let before = answers(&l, &reads).await?;
    for ty in ["person", "plain"] {
        erase(store.as_ref(), &rec(ty, "lone", None)).await?;
        taken(store.as_ref(), ty, ["whole", "field"], "noted").await?;
    }
    let want = answers(&l, &reads).await?;
    ensure!(want != before, "the acts erased nothing: {want:?}");
    drop(l);
    roads(store, given, &keys, &reads).await
}

/// `rows` from `source` in the delivery `delivery`.
async fn brought(l: &Lake, source: &str, delivery: &str, rows: Vec<SourceRecord>) -> Held {
    let opts = IngestOpts {
        delivery: Some(delivery.into()),
        ..IngestOpts::default()
    };
    let fed = fed(l, &l.own, source, opts, rows).await;
    fed.must("feeding").map(drop)
}

/// Takes the record `whole` of `ty`, the name of `field`, and what the
/// delivery `lot` brought.
async fn taken(store: &dyn LakeStore, ty: &str, [whole, field]: [&str; 2], lot: &str) -> Held {
    erase(store, &rec(ty, whole, None)).await?;
    erase(store, &rec(ty, field, Some("name"))).await?;
    let lot = Selection::Delivery(lot.into());
    let removed = store.remove_values(&ty.into(), &lot, false, None).await;
    removed.must("removing the delivery").map(drop)
}

/// More records of `ty` than a page of a fold holds: what follows comes on
/// a later page than what came before.
async fn filled(l: &Lake, ty: &str) -> Held {
    let of = |n| source_record(ty, &format!("f{n}"), json!({"id": format!("f{n}")}));
    let filler = l.ingest("filler", (0..1100).map(of).collect()).await;
    filler.must("filling a page").map(drop)
}

/// Holds that every road that rebuilds `store`'s projection answers
/// `reads` as `store` does.
async fn roads(store: Store, given: Given, keys: &Arc<Keys>, reads: &Reads<'_>) -> Held {
    let want = answers(&Lake::of(store.as_ref()), reads).await?;
    store.rebuild().await.must("rebuilding")?;
    judge("a rebuild", &store, reads, &want).await?;

    let lake = store.lake().clone();
    let (seams, opens) = held(keys);
    let none: crate::Lines = Box::new(|_, _| (Vec::new(), 0));
    let open = (given.continued)(Some(store), lake.clone(), none, OpenMode::Rebuild, seams).await;
    let mut store = open.doing("reading the log")?.opened.doing("opening")?;
    judge("an open to rebuild", &store, reads, &want).await?;
    store = alone(&given, store, opens).await?;

    // A writer over an older layout dies at its nth write, its swap
    // finding a reader, and the next one opens what it left (the older
    // layout still, where it died before that swap), or a standby takes it.
    for (nth, stands) in (1..).flat_map(|nth| [(nth, false), (nth, true)]) {
        let fails: Fails = Default::default();
        for (i, n) in [(3, 1), (20, 1), (21, nth)] {
            fails[i].store(n, Ordering::SeqCst);
        }
        let (seams, mut opens) = held(keys);
        let open = (given.fault)(store, seams, failing(&fails)).await;
        fails[21].store(0, Ordering::SeqCst);
        let whole = open.is_ok();
        store = match open {
            Ok(store) => store,
            Err(e) => {
                ensure!(nth < 40, "the open never ends: {e}");
                let left = reader(&given, &lake).await?;
                let (seams, next) = held(keys);
                opens = next;
                if stands {
                    let every = Duration::from_millis(5);
                    let by = (given.standby)(lake.clone(), seams, every, Arc::new(|e| e));
                    let (standby, standing) = by.await.doing("opening a standby")?;
                    standing.await.doing("taking over after a crash")?;
                    standby
                } else {
                    fails[3].store(fails[20].swap(0, Ordering::SeqCst), Ordering::SeqCst);
                    let open = (given.fault)(left, seams, failing(&fails)).await;
                    open.doing("opening after a crash")?
                }
            }
        };
        let road = format!("an open (or a standby: {stands}) after a crash at write {nth}");
        judge(&road, &store, reads, &want).await?;
        store = alone(&given, store, opens).await?;
        if whole {
            break;
        }
    }

    let Some(location) = &given.location else {
        return Ok(());
    };
    store.close().await.must("closing")?;
    if (given.lower)(location) {
        let (seams, opens) = held(keys);
        store = again(&given.reopen, store, seams, "over an older layout").await?;
        judge("an open over an older layout", &store, reads, &want).await?;
        store = alone(&given, store, opens).await?;
        store.close().await.must("closing")?;
    }
    if let EngineConfig::Sqlite { dir, .. } = &location.engine {
        for file in ["projection.db", "projection.db-wal", "projection.db-shm"] {
            let _ = std::fs::remove_file(dir.join(file));
        }
        let (seams, _opens) = held(keys);
        store = again(&given.reopen, store, seams, "with no projection").await?;
        judge("an open with no projection", &store, reads, &want).await?;
    }
    Ok(())
}

async fn a_migration_converts_what_an_act_left_of_a_record(store: Store, given: Given) -> Held {
    let keys = Arc::new(Keys::default());
    let store = again(&given.reopen, store, with(&keys), "with keys").await?;
    let l = Lake::of(store.as_ref());
    let types = ["tightened", "unmarked", "retyped", "rekeyed"];
    let held = ["whole", "field", "lone", "lost", "kept"];
    let mut decls = Vec::new();
    for ty in types {
        let mut decl = person();
        (decl.name, decl.field_meta) = (ty.into(), ty != "unmarked");
        if ty == "rekeyed" {
            decl.fields
                .push(derived("grp", StorageKind::Text, "lower(city)", &["city"]));
        }
        let mut code = field("code", StorageKind::Text);
        code.initial = Some(json!("unset"));
        decl.fields.push(code.clone());
        l.declare(decl.clone()).await?;
        for (n, key) in held.into_iter().enumerate() {
            let code = format!("c{n}");
            let fields = json!({"id": key, "name": n.to_string(), "city": n.to_string()});
            let from = if key == "lost" { key } else { ty };
            brought(&l, from, key, vec![source_record(ty, key, fields)]).await?;
            l.upsert(ty, key, json!({"note": "hi", "code": code}))
                .await?;
        }
        decls.push(decl);
    }
    let old = store.head().await.must("reading the head")?;
    for mut to in decls {
        let rekeyed = to.name.as_str() == "rekeyed";
        to.fields[if rekeyed { 4 } else { 1 }].required = true;
        if rekeyed {
            to.key = vec!["grp".into()];
        } else if to.name.as_str() == "retyped" {
            to.fields[1].ty = FieldType::kind(StorageKind::Number);
        }
        let mut migration = Migration::to(to);
        migration.fill = vec!["code".into()];
        let code = migration.to.fields.last_mut();
        code.expect("code was pushed").required = true;
        migrated(&l, migration).await.must("migrating")?;
    }
    l.declare(person()).await?;
    filled(&l, "person").await?;
    let then = store.head().await.must("reading the head")?;
    let named = [&held[..], &["0", "1", "2", "3", "4"]].concat();
    let reads = Reads(&types, &named, &[None, Some(then), Some(old)]);
    let before = answers(&l, &reads).await?;
    for ty in types {
        let i = if ty == "rekeyed" { 5 } else { 0 };
        taken(store.as_ref(), ty, [named[i], named[i + 1]], "lone").await?;
    }
    let act = store.forget_source(&"lost".into(), None).await;
    act.must("forgetting")?;
    // The name is gone wherever it read, an erased record's code is its
    // initial, none before the migration; nothing of a kept record is.
    for (was, is) in before.iter().zip(answers(&l, &reads).await?) {
        let kept = was[1] == "kept" || was[1] == "4";
        let code = match was[1].as_str().unwrap_or_default() {
            "whole" | "0" => json!((!is[3].is_null() && was[2] != json!(old)).then_some("unset")),
            "lone" | "2" if is[3].is_null() => Value::Null,
            _ => was[3]["code"].clone(),
        };
        let gone = is[3]["name"].is_null() && is[3]["code"] == code;
        ensure!(if kept { *was == is } else { gone }, "{was} reads {is}");
    }
    drop(l);
    roads(store, given, &keys, &reads).await
}

async fn a_key_moved_after_an_erase_brings_nothing_back(store: Store, given: Given) -> Held {
    let keys = Arc::new(Keys::default());
    let mut store = again(&given.reopen, store, with(&keys), "with keys").await?;
    let mut older = Vec::new();
    for (ty, part) in [("moved", "city"), ("cured", "grp")] {
        let l = Lake::of(store.as_ref());
        let mut decl = person();
        (decl.name, decl.key) = (ty.into(), vec!["id".into(), part.into()]);
        decl.fields.push(sourced("grp", StorageKind::Text));
        l.declare(decl.clone()).await?;
        let row = |id: &str, name: &str, part: &str| {
            let fields = json!({"id": id, "name": name, "city": "ulm"});
            source_record(ty, &format!("{id}:{part}"), fields)
        };
        let [ada, bob] = if ty == "moved" {
            ["ulm"; 2]
        } else {
            ["ada", "bob"]
        };
        let rows = vec![row("gone", "Ada", ada), row("kept", "Bob", bob)];
        brought(&l, "crm", ty, rows).await?;
        decl.fields[4] = derived("grp", StorageKind::Text, "lower(name)", &["name"]);
        older.push(decl);
    }
    let below = older.iter().cloned().map(Declaration::Type).collect();
    store = crate::fixture::declared_below(store, &given, below).await?;
    store = again(&given.reopen, store, with(&keys), "with keys").await?;
    let then = store.head().await.must("reading the head")?;
    let named = [
        "gone", "kept", "gone:ulm", "kept:ulm", "gone:ada", "kept:bob",
    ];
    let reads = Reads(&["moved", "cured"], &named, &[None, Some(then)]);
    let l = Lake::of(store.as_ref());
    let holds = |all: &[Value], name: &str| all.iter().filter(|r| r[3]["name"] == name).count();
    let before = answers(&l, &reads).await?;
    let held_by = [holds(&before, "Ada"), holds(&before, "Bob")];
    ensure!(held_by == [4, 4], "each record reads its name: {before:?}");
    erase(store.as_ref(), &rec("moved", "gone:ulm", None)).await?;
    erase(store.as_ref(), &rec("cured", "gone:ada", None)).await?;
    let erased = store.head().await.must("reading the head")?;
    for mut to in older {
        to.key = vec!["id".into()];
        migrated(&l, Migration::to(to)).await.must("migrating")?;
    }
    for e in events_after(store.as_ref(), erased).await? {
        let bare = e.sealed.is_none() && !json!(e).to_string().contains("Ada");
        ensure!(bare, "the change wrote the value or a box: {e:?}");
    }
    let want = answers(&l, &reads).await?;
    let held_by = [holds(&want, "Ada"), holds(&want, "Bob")];
    ensure!(held_by == [0, 4], "only the name kept reads: {want:?}");
    let stays = |ty: &str| {
        want.iter()
            .any(|r| r[0] == ty && r[1] == "gone" && !r[3].is_null())
    };
    ensure!(stays("moved") && stays("cured"), "it stays live: {want:?}");
    drop(l);

    let lake = store.lake().clone();
    let (seams, opens) = held(&keys);
    store = again(&given.reopen, store, seams, "after the change").await?;
    store = alone(&given, store, opens).await?;
    judge("a reader before the rebuild", &store, &reads, &want).await?;
    let (seams, opens) = held(&keys);
    let none: crate::Lines = Box::new(|_, _| (Vec::new(), 0));
    let open = (given.continued)(Some(store), lake, none, OpenMode::Rebuild, seams).await;
    store = open.doing("reading the log")?.opened.doing("opening")?;
    judge("a writer's open to rebuild", &store, &reads, &want).await?;
    store = alone(&given, store, opens).await?;
    judge("a reader after it", &store, &reads, &want).await
}

async fn an_export_with_values_erased_verifies(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    let dir = given.scratch.join("x");
    let _ = std::fs::remove_dir_all(&given.scratch);
    lakelands_core::export::write(store.as_ref(), &dir)
        .await
        .must("exporting")?;
    let verified = lakelands_core::export::verify(&dir);
    ensure!(
        verified.is_ok(),
        "the export verifies; it answered {:?}",
        verified.err()
    );
    Ok(())
}

async fn the_report_names_the_sources(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    let report = erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    ensure!(
        report.sources == vec![SourceId::from("tracker")],
        "the report names `tracker` alone; it answered {:?}",
        report.sources
    );
    Ok(())
}

/// Each object of `v` of the kind `values_erased`, made a removal by `tracker`.
fn as_removed(v: &mut Value) {
    match v {
        Value::Object(m) => {
            if m.get("kind") == Some(&json!("values_erased")) {
                m.insert("kind".into(), json!("values_removed"));
                m.insert("source".into(), json!("tracker"));
            }
            m.values_mut().for_each(as_removed);
        }
        Value::Array(a) => a.iter_mut().for_each(as_removed),
        _ => {}
    }
}

async fn a_values_removed_of_a_record_is_damage(store: Store, given: Given) -> Held {
    use super::export::{files, lines_of, rehashed, rewrite};
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    let dir = given.scratch.join("x");
    let _ = std::fs::remove_dir_all(&given.scratch);
    lakelands_core::export::write(store.as_ref(), &dir)
        .await
        .must("exporting")?;
    let file = files(&dir)?
        .pop()
        .ok_or_else(|| Failure::new("the export has a log file"))?;
    let mut lines = lines_of(&dir, &file)?;
    let last = lines.len() - 1;
    let text = String::from_utf8_lossy(&lines[last]).into_owned();
    ensure!(
        text.contains("values_erased"),
        "the export ends with the erase; it ends {text}"
    );
    lines[last] = rehashed(&lines[last], as_removed)?;
    rewrite(&dir, &file, &lines)?;
    let damaged = |e: Option<&Error>| {
        matches!(e.and_then(Error::situation),
            Some(Situation::Damaged { flaw: Flaw::RemovedSelection { selection }, .. }) if selection == "record")
    };
    let verified = lakelands_core::export::verify(&dir).err();
    ensure!(
        damaged(verified.as_ref()),
        "a verifier refuses it as damage; it answered {verified:?}"
    );
    let imported = (given.import)(dir, store.lake().clone(), None, Seams::default())
        .await
        .err();
    ensure!(
        damaged(imported.as_ref()),
        "an import refuses it as damage; it answered {imported:?}"
    );
    Ok(())
}

async fn a_values_erased_in_the_oldest_format_is_damage(store: Store, given: Given) -> Held {
    use super::export::{as_format, files};
    let (l, dir) = (Lake::of(store.as_ref()), given.scratch.join("x"));
    one(store.as_ref(), &l).await?;
    erase(store.as_ref(), &rec("visit", "v1", None)).await?;
    let head = store.head().await.must("reading the head")?;
    let _ = std::fs::remove_dir_all(&given.scratch);
    let write = lakelands_core::export::write(store.as_ref(), &dir);
    write.await.must("exporting")?;
    let file = files(&dir)?.pop();
    let file = file.ok_or_else(|| Failure::new("it has a log file"))?;
    let oldest = OLDEST_LOG_FORMAT;
    as_format(&dir, &file, oldest)?;
    let damaged = |e: Option<&Error>| {
        matches!(e.and_then(Error::situation),
            Some(Situation::Damaged { position: Some(p), flaw: Flaw::KindSince { kind, v, since }, .. })
                if *p == head && kind == "values_erased" && *v == oldest
                    && *since == lakelands_core::log::ERASURE_SINCE)
    };
    let e = lakelands_core::export::verify(&dir).err();
    ensure!(damaged(e.as_ref()), "a verifier refuses it as damage {e:?}");
    let import = (given.import)(dir, store.lake().clone(), None, Seams::default());
    let e = import.await.err();
    ensure!(damaged(e.as_ref()), "an import refuses it as damage: {e:?}");
    Ok(())
}

async fn an_erase_follows_the_records_keys_back(store: Store) -> Held {
    let l = super::rekey::lake(store.as_ref(), super::rekey::IBANS).await?;
    let before = store.head().await.must("reading the head")?;
    super::rekey::apply(store.as_ref()).await?;
    erase(store.as_ref(), &rec("account", "DE1", Some("holder"))).await?;
    let old = found(&l, "account", "1", Some(before)).await?;
    let now = found(&l, "account", "DE1", None).await?;
    ensure!(
        gone(&old, "holder") && gone(&now, "holder"),
        "`holder` reads erased at key 1 before the re-keying and at DE1 after; they read {old:?} and {now:?}"
    );
    Ok(())
}

async fn a_taken_key_ends_the_chain(store: Store) -> Held {
    let l = super::rekey::lake(store.as_ref(), super::rekey::IBANS).await?;
    super::rekey::apply(store.as_ref()).await?;
    let taker =
        json!({"iban": "1", "number": "9", "holder": "new", "kind": "giro", "meta": {"n": "9"}});
    l.upsert("account", "1", taker).await?;
    erase(store.as_ref(), &rec("account", "DE1", Some("holder"))).await?;
    let r = found(&l, "account", "1", None).await?;
    ensure!(
        r.fields.get("holder") == Some(&json!("new")),
        "the account that took key 1 still reads its `holder`; it reads {r:?}"
    );
    Ok(())
}

async fn a_sys_type_is_not_erased(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.set(ERASE_ON_CLOSE_SETTING, json!(true)).await?;
    let before = store.head().await.must("reading the head")?;
    for ty in ["sys.setting", "nowhere"] {
        let answer = store
            .erase_values(&rec(ty, ERASE_ON_CLOSE_SETTING, None), false, None, false)
            .await;
        ensure!(
            matches!(&answer, Err(Error::NotFound { .. })),
            "an erase of `{ty}` is refused as not found; it answered {answer:?}"
        );
    }
    head_unmoved(store.as_ref(), before, "a refused erase").await
}

/// What a report counts, for comparison.
fn counts(r: &EraseReport) -> String {
    format!(
        "{:?} {:?} {} {:?} {}",
        r.types, r.fields, r.versions, r.kept, r.unshredded
    )
}

async fn a_preflight_appends_nothing(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    one(store.as_ref(), &l).await?;
    let s = rec("visit", "v1", None);
    let before = store.head().await.must("reading the head")?;
    let pre = store
        .erase_values(&s, false, None, true)
        .await
        .must("a preflight")?;
    head_unmoved(store.as_ref(), before, "a preflight").await?;
    let act = store
        .erase_values(&s, false, Some(&pre.report_id), false)
        .await;
    let act = act.must("erasing under the preflight's report id")?;
    ensure!(
        counts(&pre) == counts(&act),
        "the preflight counts {} and the act {}",
        counts(&pre),
        counts(&act)
    );
    Ok(())
}

async fn a_resubmission_erases_as_the_system(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let who = holder(
        store.as_ref(),
        "fixer",
        json!({"default": "write", "ingest": true}),
    );
    for (on, delivery, key) in [(true, "r1", "k1"), (false, "r2", "k2")] {
        if on {
            l.set(ERASE_ON_CLOSE_SETTING, json!(true)).await?;
        } else {
            l.set(ERASE_ON_CLOSE_SETTING, json!(false)).await?;
        }
        let id = quarantine_at(&l, "erp", delivery, key).await?;
        let before = store.head().await.must("reading the head")?;
        let fix = vec![resubmitting(&id, inv(key, json!(1), None))];
        fed(&l, &who, "erp", kept(&format!("fix{key}")), fix)
            .await
            .must("resubmitting")?;
        let got = events_after(store.as_ref(), before).await?;
        let erases: Vec<_> = got.iter().filter(|e| is_erase(&e.body)).collect();
        let by_system = erases
            .iter()
            .all(|e| e.writer == "system:lakelands" && e.origin == Origin::System);
        ensure!(
            erases.len() == usize::from(on) && by_system,
            "a resubmission with `erase_on_close` {on} erases {} by the system; it appended {got:?}",
            if on { "once" } else { "nothing" }
        );
    }
    Ok(())
}

async fn a_forget_and_a_purge_erase_no_second_time(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    l.set(ERASE_ON_CLOSE_SETTING, json!(true)).await?;
    let web = quarantine_at(&l, "web", "w1", "k1").await?;
    let erp = quarantine_at(&l, "erp", "e1", "k2").await?;
    let before = store.head().await.must("reading the head")?;
    store
        .forget_source(&SourceId::from("web"), None)
        .await
        .must("forgetting `web`")?;
    store
        .purge_source(&SourceId::from("erp"), None, None)
        .await
        .must("purging `erp`")?;
    let got = kinds(store.as_ref(), before).await?;
    let (w, e) = (closed_as(&l, web).await?, closed_as(&l, erp).await?);
    ensure!(
        w == Some(ClosedWhy::Forgotten) && e == Some(ClosedWhy::Purged),
        "the forget closes `web`'s entry `forgotten` and the purge `erp`'s `purged`; \
         they are {w:?} and {e:?}"
    );
    ensure!(
        !got.iter().any(is_erase),
        "a forget and a purge append no `values_erased`; they appended {got:?}"
    );
    Ok(())
}

async fn a_close_destroys_the_apart_key(store: Store, given: Given) -> Held {
    let (keys, store) = reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    l.set(ERASE_ON_CLOSE_SETTING, json!(true)).await?;
    let q = source_record("person", "q", json!({"id": "q", "name": "Quin", "zz": 1}));
    let opts = IngestOpts {
        sealed_apart: true,
        ..kept("mon")
    };
    fed(&l, &l.own, "crm", opts, vec![q])
        .await
        .must("quarantining q apart")?;
    let (lake, crm) = (store.lake().clone(), SourceId::from("crm"));
    let apart = keys.apart(&lake, &crm);
    ensure!(
        !apart.is_empty(),
        "the delivery sealed q apart under its own key"
    );
    let before = store.head().await.must("reading the head")?;
    l.cat
        .dismiss_quarantined(&l.own, &qid("crm", "mon", 0))
        .await
        .must("dismissing q")?;
    let got = kinds(store.as_ref(), before).await?;
    let named = got
        .iter()
        .any(|b| matches!(b, EventBody::ValuesErased { apart: a, .. } if *a == apart));
    ensure!(
        named,
        "the close's `values_erased` names {apart:?} in `apart`; it appended {got:?}"
    );
    let left = keys.apart(&lake, &crm);
    ensure!(
        left.is_empty(),
        "the apart key is destroyed; the key store still holds {left:?}"
    );
    Ok(())
}
