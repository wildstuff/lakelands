//! What a call answers when an outage lands after part of it is in the
//! log: it never says nothing was written, and where it says how far the
//! act got, the log holds that (lakelands#2395). Every check fails the
//! lake through the one harness of faults, [`super::forgotten::failing`].

use std::sync::atomic::AtomicBool;

use lakelands_api::IngestOpts;
use lakelands_api::error::{SendAgain, Written};

use super::erasable::Keys;
use super::forgotten::{Fails, failing};
use super::removed::tracked;
use crate::fixture::source_record;
use crate::prelude::*;

/// The lake opened again through the harness of faults.
async fn faulty(store: Store, given: &Given, fails: &Fails) -> Result<Store, Failure> {
    let wrap = failing(fails);
    let keys = Arc::new(Keys::default());
    (given.fault)(store, super::erasable::with(&keys), wrap)
        .await
        .doing("the harness opened no lake")
}

async fn head(store: &dyn LakeStore) -> Result<Position, Failure> {
    store.head().await.must("reading the head")
}

/// `n` records of `person`.
fn people(n: u32) -> Vec<SourceRecord> {
    let person = |i| {
        let key = format!("p{i}");
        let fields = json!({"id": key, "name": "Ada", "city": "Oslo"});
        source_record("person", &key, fields)
    };
    (0..n).map(person).collect()
}

/// Fails unless `answer` is the act stopped at `head`.
pub(super) fn stopped<T: std::fmt::Debug>(answer: Result<T, Error>, head: Position) -> Held {
    let Err(e) = answer else {
        fail!("the act was to stop in a later turn; it answered {answer:?}");
    };
    ensure!(
        matches!(&e, Error::Unavailable { situation }
            if matches!(**situation, Situation::ActStopped { at, .. } if at == head))
            && e.written() == Written::Part
            && e.send_again() == SendAgain::AsIs,
        "the act must answer that it is in the log in part, through {head}: it answered {e:?}"
    );
    Ok(())
}

/// How many events after `after` are of the kind `kind`.
async fn count(store: &dyn LakeStore, after: Position, kind: &str) -> Result<usize, Failure> {
    let events = events_after(store, after).await?;
    Ok(events.iter().filter(|e| e.body.kind() == kind).count())
}

check! { OUTAGE_INGEST_LATER_WINDOW = an_ingest_failed_in_its_second_window_says_part_of_it_was_written, "016 (lakelands#2395): an ingest of five records in windows of two whose second window's append fails answers `Ingested` naming that window's first record, `Written::Part`; the log holds the first window alone, and the ingest sent again lands the rest", given }

async fn an_ingest_failed_in_its_second_window_says_part_of_it_was_written(
    store: Store,
    given: Given,
) -> Held {
    let fails: Fails = Arc::default();
    let store = faulty(store, &given, &fails).await?;
    let l = Lake::of(store.as_ref());
    l.declare(super::erasable::person()).await?;
    let records = people(5);
    let opts = IngestOpts {
        commit_window: Some(2),
        ..Default::default()
    };
    let crm: SourceId = "crm".into();
    let before = head(store.as_ref()).await?;
    let send = || {
        let cat = l.cat.as_ref();
        lakelands_api::ingest_all_with(cat, &l.own, &crm, opts.clone(), records.clone())
    };
    fails[12].store(2, Ordering::SeqCst);
    let answer = send().await;
    let landed = count(store.as_ref(), before, "record_ingested").await?;
    let Err(e) = answer else {
        fail!("the second window was to fail; the ingest answered {answer:?}");
    };
    ensure!(
        landed == 2
            && matches!(&e, Error::Ingested { index: 2, from: 2, error, .. }
                if matches!(**error, Error::Unavailable { .. }))
            && e.written() == Written::Part,
        "an ingest failed in its second window must say part of it was written, naming the \
         window; with {landed} records landed it answered {e:?}"
    );
    send().await.must("the ingest sent again")?;
    let landed = count(store.as_ref(), before, "record_ingested").await?;
    is!(landed, 5, "the ingest sent again must land the rest");
    Ok(())
}

check! { OUTAGE_REMOVAL_LATER_TURN = a_removal_failed_in_a_later_turn_says_it_is_in_the_log_in_part, "099 (lakelands#2395): a removal of more records than a turn's room whose second turn's append fails answers `ActStopped` through the head, `Written::Part`; repeated it appends the rest alone and one `act_whole`", given }

async fn a_removal_failed_in_a_later_turn_says_it_is_in_the_log_in_part(
    store: Store,
    given: Given,
) -> Held {
    let fails: Fails = Arc::default();
    let store = faulty(store, &given, &fails).await?;
    let l = Lake::of(store.as_ref());
    super::acts::visits(&l).await?;
    let n = 600u32;
    let records: Vec<(String, u32)> = (0..n).map(|i| (format!("v{i}"), i)).collect();
    let records: Vec<(&str, u32)> = records.iter().map(|(k, d)| (k.as_str(), *d)).collect();
    tracked(&l, &records).await?;
    let start = head(store.as_ref()).await?;
    let all = Selection::WrittenBefore(super::acts::far());
    let tracker: SourceId = "tracker".into();
    fails[12].store(2, Ordering::SeqCst);
    let answer = store.remove_values(&tracker, &all, false, None).await;
    stopped(answer, head(store.as_ref()).await?)?;
    let done = store
        .remove_values(&tracker, &all, false, None)
        .await
        .must("the removal repeated")?;
    let whole = count(store.as_ref(), start, "act_whole").await?;
    ensure!(
        whole == 1 && done.events == u64::from(n),
        "the removal repeated must finish the act it took up: {whole} `act_whole`, {done:?}"
    );
    Ok(())
}

check! { OUTAGE_PURGE_LATER_TURN = a_purge_failed_in_a_later_turn_says_it_is_in_the_log_in_part, "099 (lakelands#2395): a purge in parts of one whose second turn's append fails answers `ActStopped` through the head, `Written::Part`; repeated it retires the rest alone, each record once", given }

async fn a_purge_failed_in_a_later_turn_says_it_is_in_the_log_in_part(
    store: Store,
    given: Given,
) -> Held {
    retiring(store, given, "source_purged").await
}

check! { OUTAGE_FORGET_LATER_TURN = a_forgetting_failed_in_a_later_turn_says_it_is_in_the_log_in_part, "099 (lakelands#2395): a forgetting in parts of one whose second turn's append fails answers `ActStopped` through the head, `Written::Part`; repeated it retires the rest alone, each record once", given }

async fn a_forgetting_failed_in_a_later_turn_says_it_is_in_the_log_in_part(
    store: Store,
    given: Given,
) -> Held {
    retiring(store, given, "source_forgotten").await
}

/// The purge or the forgetting of a source, named by the event it opens
/// with, failed in its second turn and repeated.
async fn retiring(store: Store, given: Given, act: &str) -> Held {
    let (keys, store) = reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let fails: Fails = Arc::default();
    let mut few = limits();
    few.part_events = 1;
    let wrap = failing(&fails);
    let store = (given.refit)(store, super::erasable::with(&keys), few, wrap)
        .await
        .doing("the harness opened no lake")?;
    let l = Lake::of(store.as_ref());
    l.declare(super::erasable::person()).await?;
    l.ingest("crm", people(4))
        .await
        .must("ingesting crm's records")?;
    let start = head(store.as_ref()).await?;
    let crm: SourceId = "crm".into();
    let send = || async {
        match act {
            "source_purged" => store.purge_source(&crm, None, None).await.map(drop),
            _ => store.forget_source(&crm, None).await.map(drop),
        }
    };
    fails[12].store(2, Ordering::SeqCst);
    let answer = send().await;
    stopped(answer, head(store.as_ref()).await?)?;
    send().await.must("the act repeated")?;
    let opened = count(store.as_ref(), start, act).await?;
    let retired = count(store.as_ref(), start, "record_retired").await?;
    let whole = count(store.as_ref(), start, "act_whole").await?;
    ensure!(
        (opened, retired, whole) == (1, 4, 1),
        "the act repeated must append the rest alone: {opened} `{act}`, {retired} \
         `record_retired`, {whole} `act_whole`"
    );
    Ok(())
}

/// Sends a write with its `n`th view of the projection from here failing,
/// for each `n` in turn until the write makes no `n` of them, and holds
/// each failed answer to the log: one whose write is in it says `All`,
/// one whose write is not says `Nothing`. Answers how many said
/// `AnsweredNot`.
async fn each_view_fails<T: std::fmt::Debug, P, Ready, F, Fut>(
    l: &Lake,
    store: &dyn LakeStore,
    fails: &Fails,
    over: Option<&str>,
    mut ready: P,
    mut write: F,
) -> Result<u32, Failure>
where
    P: FnMut() -> Ready,
    Ready: Future<Output = Held>,
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = lakelands_api::Result<T>>,
{
    let mut unanswered = 0;
    for n in 0..200 {
        ready().await?;
        let before = head(store).await?;
        // Over no view, the views are counted from the act's append: the
        // ones before it grow with each act the log holds.
        if over.is_some() {
            fails[16].store(n, Ordering::SeqCst);
            fails[14].store(1, Ordering::SeqCst);
        } else {
            fails[22].store(n + 1, Ordering::SeqCst);
        }
        let answer = write(n).await;
        let reached =
            fails[22].swap(0, Ordering::SeqCst) == 0 && fails[14].load(Ordering::SeqCst) == 0;
        fails[14].store(0, Ordering::SeqCst);
        fails[16].store(0, Ordering::SeqCst);
        // A write of its own folds what the failed one left unfolded, so
        // the feed reaches it, and drops the description the lake keeps.
        if let Some(over) = over {
            let (name, id) = (format!("after{n}"), field("id", StorageKind::Text));
            l.declare(view_of(&name, over, &["id"], vec![id], &[]))
                .await?;
        } else {
            // A view per turn would give an act that restates each view
            // ever more of them: a record fed folds it as well.
            ready().await?;
        }
        if let Err(e) = answer {
            let mut events = events_after(store, before).await?;
            events.pop();
            let after = events.last().map_or(before, |e| e.position);
            let told = match after > before {
                true => Written::All,
                false => Written::Nothing,
            };
            ensure!(
                e.written() == told,
                "a write failed at its view {n}, the log moving {before} to {after}, must \
                 answer {told:?}: it answered {e:?}"
            );
            ensure!(
                over.is_some() || told == Written::Nothing || e.send_again() == SendAgain::AsIs,
                "an act in the log and not done is finished by repeating it: {e:?}"
            );
            if matches!(&e, Error::Unavailable { situation }
                if matches!(**situation, Situation::AnsweredNot { at, .. } if at > before && at <= after))
            {
                ensure!(
                    e.send_again() == SendAgain::UnderKey,
                    "a write that landed and was not answered goes again under its key: {e:?}"
                );
                unanswered += 1;
            }
        }
        // Over no view, the act's views after its append grow with the
        // log it restates, so the sweep stops at its first two dozen.
        if !reached || (over.is_none() && n == 23) {
            return Ok(unanswered);
        }
    }
    fail!("a write made two hundred views and more");
}

check! { OUTAGE_WRITE_DESCRIBED = a_write_whose_answer_fails_after_its_append_says_it_is_in_the_log, "016 (lakelands#2395): a write that fires a trigger, failed at each view of the projection it makes in turn, answers `Written::All` wherever its event is in the log, `AnsweredNot` where naming what it set off failed", given }

async fn a_write_whose_answer_fails_after_its_append_says_it_is_in_the_log(
    store: Store,
    given: Given,
) -> Held {
    let fails: Fails = Arc::default();
    let store = faulty(store, &given, &fails).await?;
    let l = Lake::of(store.as_ref());
    l.declare(super::erasable::person()).await?;
    let memo = vec![
        field("id", StorageKind::Text),
        field("note", StorageKind::Text),
    ];
    l.declare(lakelands_api::ontology::TypeDecl {
        key: vec!["id".into()],
        ..type_decl("memo", memo)
    })
    .await?;
    l.declare_as(
        trigger_on("seen", "memo", Some("note = 'Ada'")),
        "declaring a trigger",
    )
    .await?;
    let ready = || async { Ok(()) };
    let unanswered = each_view_fails(&l, store.as_ref(), &fails, Some("person"), ready, |n| {
        let (cat, who) = (l.cat.clone(), l.own.clone());
        async move {
            let key = format!("p{n}");
            let fields = json!({"note": "Ada"});
            try_upsert(cat.as_ref(), &who, "memo", &key, fields).await
        }
    })
    .await?;
    ensure!(unanswered > 0, "no view of the write's answer was reached");
    Ok(())
}

check! { OUTAGE_SETTING_BUILD = a_setting_whose_build_fails_says_it_is_in_the_log, "016 (lakelands#2395): a `view_kept.<view>` setting on a view with records, failed at each view of the projection it makes in turn, answers `Written::All` wherever its event is in the log, `AnsweredNot` where the build after it failed", given }

async fn a_setting_whose_build_fails_says_it_is_in_the_log(store: Store, given: Given) -> Held {
    let fails: Fails = Arc::default();
    let store = faulty(store, &given, &fails).await?;
    let l = Lake::of(store.as_ref());
    l.declare(super::erasable::person()).await?;
    let fields = vec![
        field("city", StorageKind::Text),
        field("c", StorageKind::Number),
    ];
    let measures = [("c", "count()")];
    let view = view_of("by_city", "person", &["city"], fields, &measures);
    l.declare(view).await?;
    let records = people(4);
    l.ingest("crm", records)
        .await
        .must("ingesting crm's records")?;
    let kept = "view_kept.by_city";
    let set = AtomicBool::new(false);
    let ready = || async {
        if set.swap(true, Ordering::SeqCst)
            && l.read(lakelands_api::seam::SETTING_TYPE, kept)
                .await
                .is_ok()
        {
            l.retire(lakelands_api::seam::SETTING_TYPE, kept).await?;
        }
        Ok(())
    };
    let unanswered = each_view_fails(&l, store.as_ref(), &fails, Some("person"), ready, |_| {
        let (cat, who) = (l.cat.clone(), l.own.clone());
        async move {
            let setting = json!({"key": kept, "value": true});
            let ty = lakelands_api::seam::SETTING_TYPE;
            try_upsert(cat.as_ref(), &who, ty, kept, setting).await
        }
    })
    .await?;
    ensure!(unanswered > 0, "no view of the build was reached");
    Ok(())
}

check! { OUTAGE_ERASE_VIEWS = an_erase_failed_after_its_append_says_it_is_in_the_log, "099 (lakelands#2395): an erase of a record, failed at each view of the projection it makes from its append on, answers `Written::All` and `SendAgain::AsIs`", given }

async fn an_erase_failed_after_its_append_says_it_is_in_the_log(
    store: Store,
    given: Given,
) -> Held {
    let fails: Fails = Arc::default();
    let store = faulty(store, &given, &fails).await?;
    let l = Lake::of(store.as_ref());
    l.declare(super::erasable::person()).await?;
    let (l, mut fed) = (&l, 0);
    let ready = move || {
        fed += 1;
        let record = people(fed).split_off(fed as usize - 1);
        async move {
            l.ingest("crm", record)
                .await
                .must("feeding a record")
                .map(drop)
        }
    };
    let store = store.as_ref();
    each_view_fails(l, store, &fails, None, ready, |n| async move {
        let one = Selection::Record {
            ty: "person".into(),
            key: format!("p{n}").into(),
            field: None,
        };
        store.erase_values(&one, false, None, false).await
    })
    .await
    .map(drop)
}

check! { OUTAGE_ERASE_UNFOLDED = an_erase_that_is_not_folded_names_the_last_position_it_appended, "115 (lakelands#2395): an erase of an open quarantined record, which appends its `values_erased` and the record's close, and whose fold fails answers `ActUnfinished` through the head, the second of the two", given }

async fn an_erase_that_is_not_folded_names_the_last_position_it_appended(
    store: Store,
    given: Given,
) -> Held {
    let fails: Fails = Arc::default();
    let store = faulty(store, &given, &fails).await?;
    let l = Lake::of(store.as_ref());
    l.declare(super::erasable::person()).await?;
    let row = json!({"id": "q", "name": "Quin", "zz": 1});
    let refused = vec![source_record("person", "q", row)];
    super::quarantine::fed(&l, &l.own, "crm", super::quarantine::kept("page"), refused)
        .await
        .must("ingesting a refused record")?;
    let before = head(store.as_ref()).await?;
    let selection = Selection::Quarantined(super::quarantine::qid("crm", "page", 0));
    fails[22].store(1, Ordering::SeqCst);
    let answer = store.erase_values(&selection, false, None, false).await;
    fails[14].store(0, Ordering::SeqCst);
    (store.erase_values(&selection, false, None, false).await).must("sending the erase again")?;
    let events = events_after(store.as_ref(), before).await?;
    let last = events.last().map_or(before, |e| e.position);
    ensure!(
        events.len() == 2
            && matches!(&answer, Err(Error::Unavailable { situation })
                if matches!(&**situation, Situation::ActUnfinished { at, cause } if *at == last
                    && matches!(cause.situation(), Some(Situation::NotFolded { .. })))),
        "the erase is in the log through {last}, in {} events, and not folded: {answer:?}",
        events.len()
    );
    Ok(())
}
