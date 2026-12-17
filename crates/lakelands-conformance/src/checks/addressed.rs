//! A write that addresses a record by a uniqueness
//! (`docs/decisions/133-a-type-may-declare-fields-no-two-records-in-force-share-and-a-write-may-address-a-record-by-them.md`,
//! part D): the values of the patch find the record in force that holds
//! them, and the write goes under its key.

use lakelands_api::ontology::UniqueDecl;
use lakelands_api::quarantine::QuarantineFilter;
use lakelands_api::write::ProposedWrite;
use lakelands_api::{IngestOpts, IngestWindow, WindowEnd, WindowId};

use super::quarantine::{fed as fed_from, kept, listed, qid, resubmitting};
use crate::fixture::{committed, patch, source_record};
use crate::prelude::*;

check! { ADDRESS_RESOLVES = a_write_by_a_uniqueness_goes_under_the_key_of_its_holder_or_creates_its_candidate, "133: a write that names a uniqueness `by` and carries its fields is applied under the key of the record in force that holds those values, its version moved and its candidate not created, and answers that key; with no holder it creates its candidate and answers it" }
check! { ADDRESS_REFUSED = an_addressed_write_is_refused_incomplete_or_for_a_held_candidate, "133: an addressed write whose patch lacks or nulls a field of the uniqueness is refused `address_incomplete` naming the first; one with no holder whose candidate key is held by a record in force is refused `candidate_held`; a retired record under the candidate is revived, as an upsert does" }
check! { ADDRESS_INGEST_ID = an_addressed_redelivery_with_a_fresh_candidate_is_a_duplicate, "133: a record ingested with `by` seals under the key it resolved to: the same values redelivered under a fresh candidate are a duplicate, and the window names the line and the holder's key in `addressed`" }
check! { ADDRESS_PROPOSED = a_proposed_addressed_write_resolves_when_it_is_accepted, "133: a proposed addressed write keeps its address and resolves at its accept, against the records in force then" }
check! { ADDRESS_QUARANTINED = a_refused_addressed_record_is_quarantined_under_its_candidate, "133: an addressed record refused at ingest is quarantined under its candidate key and keeps its `by`: run again after a holder lands under another key, it writes the holder, not its candidate" }
check! { ADDRESS_ONLY_RECORDS = by_on_a_write_that_takes_no_address_is_refused, "133: `by` on a retire, a link, an unlink or a verb call is refused `invalid`: it addresses a record write only, and nothing is written" }
check! { ADDRESS_HELD_WINDOW = a_held_window_resolves_an_addressed_record_at_its_commit, "133 and 135: an addressed record staged in a held window resolves at the window's commit, against what is in force then, not what was when it was staged" }

const BY: &str = "by_code";

fn unique() -> Vec<UniqueDecl> {
    vec![UniqueDecl {
        name: BY.into(),
        fields: vec!["code".into()],
    }]
}

/// `acct`, authored, and `feed`, sourced, each unique by its `code`.
async fn declared(l: &Lake) -> Held {
    let acct = vec![
        field("code", StorageKind::Text),
        field("team", StorageKind::Text),
    ];
    let feed = vec![
        sourced("code", StorageKind::Text),
        sourced("n", StorageKind::Number),
    ];
    for decl in [type_decl("acct", acct), type_decl("feed", feed)] {
        l.declare(TypeDecl {
            unique: unique(),
            ..decl
        })
        .await?;
    }
    Ok(())
}

fn by() -> WriteOpts {
    WriteOpts {
        by: Some(BY.into()),
        ..WriteOpts::default()
    }
}

async fn addressed(l: &Lake, key: &str, fields: Value) -> lakelands_api::Result<Outcome> {
    let (ty, key) = (TypeName::from("acct"), RecordKey::from(key));
    l.cat.upsert(&l.own, &ty, &key, patch(fields), by()).await
}

fn keyed(o: &Outcome) -> (Option<RecordKey>, Option<Version>) {
    match o {
        Outcome::Applied { key, version, .. } => (key.clone(), *version),
        _ => (None, None),
    }
}

fn refused(e: &Error, case: Case) -> bool {
    e.unwrapped().case().map(|s| &s.case) == Some(&case)
}

async fn a_write_by_a_uniqueness_goes_under_the_key_of_its_holder_or_creates_its_candidate(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.upsert("acct", "h1", json!({"code": "A", "team": "x"}))
        .await?;
    let moved = addressed(&l, "c1", json!({"code": "A", "team": "y"}))
        .await
        .must("an addressed write that finds its holder")?;
    ensure!(
        keyed(&moved) == (Some("h1".into()), Some(Version(2))),
        "the holder's key and its second version: {moved:?}"
    );
    ensure!(
        l.read("acct", "h1").await?.fields.get("team") == Some(&json!("y")),
        "the holder carries the patch"
    );
    let all = l.all_found("acct", Find::default()).await?;
    ensure!(all.len() == 1, "the candidate is not created: {all:?}");
    let made = addressed(&l, "c2", json!({"code": "B", "team": "z"}))
        .await
        .must("an addressed write with no holder")?;
    ensure!(
        keyed(&made) == (Some("c2".into()), Some(Version(1))),
        "the candidate is created: {made:?}"
    );
    Ok(())
}

async fn an_addressed_write_is_refused_incomplete_or_for_a_held_candidate(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.upsert("acct", "h1", json!({"code": "A"})).await?;
    l.upsert("acct", "h2", json!({"code": "B"})).await?;
    let incomplete = Case::AddressIncomplete {
        unique: BY.into(),
        ty: "acct".into(),
        field: "code".into(),
    };
    for fields in [json!({"team": "x"}), json!({"code": null})] {
        let said = addressed(&l, "c1", fields.clone()).await;
        ensure!(
            matches!(&said, Err(e) if refused(e, incomplete.clone())),
            "{fields} is refused `address_incomplete`: {said:?}"
        );
    }
    let held = Case::CandidateHeld {
        unique: BY.into(),
        ty: "acct".into(),
        key: "h2".into(),
    };
    let said = addressed(&l, "h2", json!({"code": "C"})).await;
    ensure!(
        matches!(&said, Err(e) if refused(e, held)),
        "a held candidate is refused `candidate_held`: {said:?}"
    );
    l.retire("acct", "h2").await?;
    let said = addressed(&l, "h2", json!({"code": "C"}))
        .await
        .must("a retired candidate")?;
    ensure!(
        keyed(&said).0 == Some("h2".into()),
        "a retired record under the candidate is revived: {said:?}"
    );
    Ok(())
}

fn feed_record(key: &str, fields: Value) -> SourceRecord {
    SourceRecord {
        by: Some(BY.into()),
        ..source_record("feed", key, fields)
    }
}

async fn an_addressed_redelivery_with_a_fresh_candidate_is_a_duplicate(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let first = l
        .ingest(
            "wire",
            vec![feed_record("c1", json!({"code": "A", "n": 1}))],
        )
        .await
        .must("the first delivery")?;
    ensure!(committed(&first) == (1, 0), "the first lands: {first:?}");
    let again = l
        .ingest(
            "wire",
            vec![feed_record("c2", json!({"code": "A", "n": 1}))],
        )
        .await
        .must("a redelivery under a fresh candidate")?;
    ensure!(
        committed(&again) == (0, 1),
        "the same values under another candidate are a duplicate: {again:?}"
    );
    let moved = l
        .ingest(
            "wire",
            vec![feed_record("c3", json!({"code": "A", "n": 2}))],
        )
        .await
        .must("a changed delivery")?;
    let seen: Vec<_> = (moved.iter().flat_map(|w| w.addressed.iter()))
        .map(|(_, k)| k.clone())
        .collect();
    ensure!(
        committed(&moved) == (1, 0) && seen == [RecordKey::from("c1")],
        "it lands under the holder, named in `addressed`: {moved:?}"
    );
    let all = l.all_found("feed", Find::default()).await?;
    ensure!(all.len() == 1, "one record in force: {all:?}");
    Ok(())
}

async fn a_proposed_addressed_write_resolves_when_it_is_accepted(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let write = ProposedWrite::Upsert {
        ty: "acct".into(),
        key: "c1".into(),
        patch: patch(json!({"code": "A", "team": "p"})),
        opts: by(),
    };
    let proposed = l
        .cat
        .propose(&l.own, write, "address".into())
        .await
        .must("proposing")?;
    let Outcome::Proposed { proposal, .. } = &proposed else {
        fail!("an addressed upsert is proposed on request: {proposed:?}");
    };
    l.upsert("acct", "h1", json!({"code": "A", "team": "x"}))
        .await?;
    l.cat.accept(&l.own, proposal).await.must("accepting")?;
    let held = l.read("acct", "h1").await?;
    ensure!(
        held.fields.get("team") == Some(&json!("p")),
        "the accept resolved to the holder created after the proposal: {held:?}"
    );
    ensure!(
        l.all_found("acct", Find::default()).await?.len() == 1,
        "the candidate is not created"
    );
    Ok(())
}

async fn a_refused_addressed_record_is_quarantined_under_its_candidate(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let bad = feed_record("c1", json!({"code": "A", "n": "many"}));
    fed_from(&l, &l.own, "wire", kept("page"), vec![bad])
        .await
        .must("a delivery that quarantines")?;
    let open = listed(&l, &l.own, QuarantineFilter::default()).await?;
    ensure!(
        open.len() == 1 && open[0].key == "c1" && open[0].by == Some(BY.into()),
        "quarantined under its candidate key, keeping its `by`: {open:?}"
    );
    seeded(&l).await?;
    let again = SourceRecord {
        by: None,
        ..feed_record("c1", json!({"code": "A", "n": 2}))
    };
    let run = resubmitting(&qid("wire", "page", 0), again);
    let done = fed_from(&l, &l.own, "wire", IngestOpts::default(), vec![run])
        .await
        .must("running the entry again")?;
    let seen: Vec<_> = (done.iter().flat_map(|w| w.addressed.iter()))
        .map(|(_, k)| k.clone())
        .collect();
    ensure!(
        committed(&done) == (1, 0) && seen == [RecordKey::from("h1")],
        "it resolves to the holder: {done:?}"
    );
    let holder = l.read("feed", "h1").await?;
    ensure!(
        holder.version == Version(2) && holder.fields.get("n") == Some(&json!(2)),
        "the holder is written: {holder:?}"
    );
    ensure!(
        l.all_found("feed", Find::default()).await?.len() == 1,
        "the candidate is not created"
    );
    Ok(())
}

/// The `feed` `h1`, which holds the code `A`.
async fn seeded(l: &Lake) -> Held {
    let one = feed_record("h1", json!({"code": "A", "n": 1}));
    l.ingest("wire", vec![one]).await.must("the holder")?;
    Ok(())
}

fn at(end: WindowEnd, opts: IngestOpts) -> IngestOpts {
    let id = WindowId("w".into());
    IngestOpts {
        window: Some(IngestWindow { id, end }),
        ..opts
    }
}

async fn a_held_window_resolves_an_addressed_record_at_its_commit(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let opts = IngestOpts::default();
    let staged = lakelands_api::ingest_all_with(
        l.cat.as_ref(),
        &l.own,
        &"wire".into(),
        at(WindowEnd::Open, opts.clone()),
        vec![feed_record("c1", json!({"code": "A", "n": 2}))],
    )
    .await
    .must("staging")?;
    ensure!(staged.is_empty(), "staging answers nothing: {staged:?}");
    seeded(&l).await?;
    let done = lakelands_api::ingest_all_with(
        l.cat.as_ref(),
        &l.own,
        &"wire".into(),
        at(WindowEnd::Commit, opts),
        vec![],
    )
    .await
    .must("the commit")?;
    ensure!(committed(&done) == (1, 0), "it lands: {done:?}");
    let all = l.all_found("feed", Find::default()).await?;
    ensure!(
        all.len() == 1 && all[0].key == "h1",
        "it landed under the holder that arrived after it was staged: {all:?}"
    );
    Ok(())
}

async fn by_on_a_write_that_takes_no_address_is_refused(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.upsert("acct", "h1", json!({"code": "A"})).await?;
    let (ty, key) = (TypeName::from("acct"), RecordKey::from("h1"));
    let said = l.cat.retire(&l.own, &ty, &key, by()).await;
    ensure!(
        matches!(&said, Err(e) if refused(e, Case::ByOnUnaddressed)),
        "a retire with `by` is refused: {said:?}"
    );
    let said = l.cat.retire(&l.own, &ty, &key, WriteOpts::default()).await;
    ensure!(
        said.is_ok(),
        "the record was not retired by the refusal: {said:?}"
    );
    Ok(())
}
