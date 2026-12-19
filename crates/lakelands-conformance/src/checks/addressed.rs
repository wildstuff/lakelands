//! A write that addresses a record by a uniqueness
//! (`docs/decisions/133-a-type-may-declare-fields-no-two-records-in-force-share-and-a-write-may-address-a-record-by-them.md`,
//! part D): the values of the patch find the record in force that holds
//! them, and the write goes under its key.

use lakelands_api::ontology::UniqueDecl;
use lakelands_api::quarantine::QuarantineFilter;
use lakelands_api::write::ProposedWrite;
use lakelands_api::{Committed, IngestOpts, IngestWindow, WindowEnd, WindowId};
use lakelands_api::{Patch, RelationName, VerbName};

use super::quarantine::{fed as fed_from, kept, listed, qid, resubmitting};
use crate::fixture::{committed, head_unmoved, patch, source_record};
use crate::prelude::*;

check! { ADDRESS_RESOLVES = a_write_by_a_uniqueness_goes_under_the_key_of_its_holder_or_creates_its_candidate, "133: a write that names a uniqueness `by` and carries its fields is applied under the key of the record in force that holds those values, its version moved and its candidate not created, and answers that key, again when it is replayed under its idempotency key; with no holder it creates its candidate and answers it" }
check! { ADDRESS_REFUSED = an_addressed_write_is_refused_incomplete_or_for_a_held_candidate, "133: an addressed write whose patch lacks or nulls a field of the uniqueness is refused `address_incomplete` naming the first; one with no holder whose candidate key is held by a record in force is refused `candidate_held`; a retired record under the candidate is revived, as an upsert does" }
check! { ADDRESS_INGEST_ID = an_addressed_redelivery_with_a_fresh_candidate_is_a_duplicate, "133: a record ingested with `by` seals under the key it resolved to: the same values redelivered under a fresh candidate are a duplicate, and the window names the line and the holder's key in `addressed`, and no line it refused" }
check! { ADDRESS_PROPOSED = a_proposed_addressed_write_resolves_when_it_is_accepted, "133: a proposed addressed write keeps its address and resolves at its accept, against the records in force then" }
check! { ADDRESS_QUARANTINED = a_refused_addressed_record_is_quarantined_under_its_candidate, "133: an addressed record refused at ingest is quarantined under its candidate key and keeps its `by`: run again after a holder lands under another key, it writes the holder, not its candidate" }
check! { ADDRESS_ONLY_RECORDS = by_on_a_write_that_takes_no_address_is_refused, "133: `by` on a retire, a link, an unlink or a verb call, run or proposed, is refused `invalid`: it addresses a record write only, and nothing is written" }
check! { ADDRESS_HELD_WINDOW = a_held_window_resolves_an_addressed_record_at_its_commit, "133 and 135: an addressed record staged in a held window resolves at the window's commit, against what is in force then, not what was when it was staged" }
check! { ADDRESS_STALE = an_addressed_records_version_is_compared_with_its_holders, "133 and 135: under `conflicts_refuse_whole` the expected version of an addressed record refused for its content is compared with the version of the record it resolves to, not of its candidate key; without it the record is quarantined for its content" }
check! { ADDRESS_ADMITTED = an_addressed_record_is_admitted_under_its_own_source, "133 and 069: an addressed record that carries an authored field admitting its source is judged under that source, the first of its window included" }

const BY: &str = "by_code";

fn unique() -> Vec<UniqueDecl> {
    vec![UniqueDecl {
        name: BY.into(),
        fields: vec!["code".into()],
    }]
}

/// `acct`, authored and related to its kind, and `feed`, sourced, each
/// unique by its `code`.
async fn declared(l: &Lake) -> Held {
    let text = |name| field(name, StorageKind::Text);
    let peer = RelationDecl {
        name: "peer".into(),
        target: "acct".into(),
        ..Default::default()
    };
    let acct = TypeDecl {
        relations: vec![peer],
        ..type_decl("acct", vec![text("code"), text("team")])
    };
    let n = sourced("n", StorageKind::Number);
    let note = FieldDecl {
        admits: vec!["wire".into()],
        ..text("note")
    };
    let feed = type_decl("feed", vec![sourced("code", StorageKind::Text), n, note]);
    for decl in [acct, feed] {
        let unique = unique();
        l.declare(TypeDecl { unique, ..decl }).await?;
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

async fn applied(l: &Lake, key: &str, fields: Value) -> Result<Outcome, crate::Failure> {
    addressed(l, key, fields).await.must("an addressed write")
}

fn refused<T>(said: &lakelands_api::Result<T>, case: &Case) -> bool {
    matches!(said, Err(e) if e.unwrapped().case().map(|s| &s.case) == Some(case))
}

/// The holders' keys a call's windows name in `addressed`.
fn named(done: &[Committed]) -> Vec<RecordKey> {
    let all = done.iter().flat_map(|w| w.addressed.iter());
    all.map(|(_, k)| k.clone()).collect()
}

async fn count(l: &Lake, ty: &str) -> Result<usize, crate::Failure> {
    Ok(l.all_found(ty, Find::default()).await?.len())
}

async fn a_write_by_a_uniqueness_goes_under_the_key_of_its_holder_or_creates_its_candidate(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let x = json!({"code": "A", "team": "x"});
    l.upsert("acct", "h1", x).await?;
    let (ty, key) = (TypeName::from("acct"), RecordKey::from("c1"));
    let sent = patch(json!({"code": "A", "team": "y"}));
    let mut opts = by();
    opts.idempotency_key = Some("once".into());
    let want = (Some("h1".into()), Some(Version(2)));
    for _ in 0..2 {
        let (sent, opts) = (sent.clone(), opts.clone());
        let said = l.cat.upsert(&l.own, &ty, &key, sent, opts).await;
        let said = said.must("an addressed write under an idempotency key")?;
        ensure!(keyed(&said) == want, "the holder, moved: {said:?}");
    }
    let held = l.read("acct", "h1").await?;
    ensure!(held.fields.get("team") == Some(&json!("y")), "{held:?}");
    ensure!(count(&l, "acct").await? == 1, "no candidate is created");
    let made = applied(&l, "c2", json!({"code": "B", "team": "z"})).await?;
    let want = (Some("c2".into()), Some(Version(1)));
    ensure!(keyed(&made) == want, "the candidate is created: {made:?}");
    Ok(())
}

async fn an_addressed_write_is_refused_incomplete_or_for_a_held_candidate(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.upsert("acct", "h1", json!({"code": "A"})).await?;
    l.upsert("acct", "h2", json!({"code": "B"})).await?;
    let (unique, ty) = (BY.into(), "acct".into());
    let field = "code".into();
    let incomplete = Case::AddressIncomplete { unique, ty, field };
    for fields in [json!({"team": "x"}), json!({"code": null})] {
        let said = addressed(&l, "c1", fields).await;
        ensure!(refused(&said, &incomplete), "incomplete: {said:?}");
    }
    let (unique, ty, key) = (BY.into(), "acct".into(), "h2".into());
    let held = Case::CandidateHeld { unique, ty, key };
    let said = addressed(&l, "h2", json!({"code": "C"})).await;
    ensure!(refused(&said, &held), "a held candidate: {said:?}");
    l.retire("acct", "h2").await?;
    let said = applied(&l, "h2", json!({"code": "C"})).await?;
    ensure!(keyed(&said).0 == Some("h2".into()), "revived: {said:?}");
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
    let first = delivered(&l, "c1", json!({"code": "A", "n": 1})).await?;
    ensure!(committed(&first) == (1, 0), "the first lands: {first:?}");
    let again = delivered(&l, "c2", json!({"code": "A", "n": 1})).await?;
    ensure!(committed(&again) == (0, 1), "a duplicate: {again:?}");
    let moved = delivered(&l, "c3", json!({"code": "A", "n": 2})).await?;
    ensure!(
        committed(&moved) == (1, 0) && named(&moved) == [RecordKey::from("c1")],
        "it lands under the holder, named in `addressed`: {moved:?}"
    );
    ensure!(count(&l, "feed").await? == 1, "one record in force");
    delivered(&l, "h2", json!({"code": "B", "n": 1})).await?;
    let mut mixed = vec![
        feed_record("c4", json!({"code": "A", "n": 3})),
        feed_record("c5", json!({"code": "B", "n": 2})),
    ];
    mixed[1].expected_version = Some(Version(9)); // stale: refused past the resolve
    let done = fed(&l, kept("page"), mixed).await?;
    ensure!(
        named(&done) == [RecordKey::from("c1")],
        "`addressed` names no refused line: {done:?}"
    );
    Ok(())
}

async fn delivered(l: &Lake, key: &str, fields: Value) -> Result<Vec<Committed>, crate::Failure> {
    fed(l, IngestOpts::default(), vec![feed_record(key, fields)]).await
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
    let proposed = l.cat.propose(&l.own, write, "address".into()).await;
    let proposed = proposed.must("proposing")?;
    let Outcome::Proposed { proposal, .. } = &proposed else {
        fail!("an addressed upsert is proposed on request: {proposed:?}");
    };
    let x = json!({"code": "A", "team": "x"});
    l.upsert("acct", "h1", x).await?;
    l.cat.accept(&l.own, proposal).await.must("accepting")?;
    let held = l.read("acct", "h1").await?;
    ensure!(
        held.fields.get("team") == Some(&json!("p")),
        "the accept resolved to the holder created after the proposal: {held:?}"
    );
    ensure!(count(&l, "acct").await? == 1, "no candidate is created");
    Ok(())
}

async fn a_refused_addressed_record_is_quarantined_under_its_candidate(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let bad = feed_record("c1", json!({"code": "A", "n": "many"}));
    fed(&l, kept("page"), vec![bad]).await?;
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
    let done = fed(&l, IngestOpts::default(), vec![run]).await?;
    ensure!(
        committed(&done) == (1, 0) && named(&done) == [RecordKey::from("h1")],
        "it resolves to the holder: {done:?}"
    );
    let holder = l.read("feed", "h1").await?;
    ensure!(
        holder.version == Version(2) && holder.fields.get("n") == Some(&json!(2)),
        "the holder is written: {holder:?}"
    );
    ensure!(count(&l, "feed").await? == 1, "no candidate is created");
    Ok(())
}

async fn fed(
    l: &Lake,
    opts: IngestOpts,
    records: Vec<SourceRecord>,
) -> Result<Vec<Committed>, crate::Failure> {
    let done = fed_from(l, &l.own, "wire", opts, records).await;
    done.must("a delivery")
}

/// The `feed` `h1`, which holds the code `A`.
async fn seeded(l: &Lake) -> Held {
    delivered(l, "h1", json!({"code": "A", "n": 1})).await?;
    Ok(())
}

fn at(end: WindowEnd) -> IngestOpts {
    let id = WindowId("w".into());
    IngestOpts {
        window: Some(IngestWindow { id, end }),
        ..IngestOpts::default()
    }
}

async fn a_held_window_resolves_an_addressed_record_at_its_commit(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let (open, commit) = (WindowEnd::Open, WindowEnd::Commit);
    let one = vec![feed_record("c1", json!({"code": "A", "n": 2}))];
    let staged = fed(&l, at(open), one).await?;
    ensure!(staged.is_empty(), "staging answers nothing: {staged:?}");
    seeded(&l).await?;
    let done = fed(&l, at(commit), vec![]).await?;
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
    let (cat, own, ty, key) = (&l.cat, &l.own, &ty, &key);
    let (rel, verb) = (RelationName::from("peer"), VerbName::from("close"));
    let before = store.head().await.must("reading the head")?;
    let retire = ProposedWrite::Retire {
        ty: ty.clone(),
        key: key.clone(),
        opts: by(),
    };
    let call = ProposedWrite::Call {
        verb: verb.clone(),
        key: Some(key.clone()),
        payload: Patch::default(),
        opts: by(),
    };
    let none = Patch::default;
    let (c, r) = ("c".into(), "r".into());
    let said = [
        ("a retire", cat.retire(own, ty, key, by()).await),
        (
            "a link",
            cat.link(own, ty, key, &rel, key, none(), by()).await,
        ),
        ("an unlink", cat.unlink(own, ty, key, &rel, key, by()).await),
        (
            "a verb call",
            cat.call(own, &verb, Some(key), none(), by()).await,
        ),
        ("a proposed retire", cat.propose(own, retire, r).await),
        ("a proposed call", cat.propose(own, call, c).await),
    ];
    for (what, said) in said {
        ensure!(
            refused(&said, &Case::ByOnUnaddressed),
            "{what} with `by` is refused: {said:?}"
        );
    }
    head_unmoved(store.as_ref(), before, "a write with `by` it takes none").await
}

async fn an_addressed_records_version_is_compared_with_its_holders(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    seeded(&l).await?;
    let opts = IngestOpts {
        conflicts_refuse_whole: true,
        ..kept("page")
    };
    let bad = |v| SourceRecord {
        expected_version: Some(Version(v)),
        ..feed_record("c1", json!({"code": "A", "n": "many"}))
    };
    let done = fed(&l, opts.clone(), vec![bad(1)]).await?;
    ensure!(committed(&done) == (0, 0), "quarantined: {done:?}");
    let said = fed_from(&l, &l.own, "wire", opts, vec![bad(9)]).await;
    ensure!(
        matches!(&said, Err(e) if matches!(e.unwrapped(), Error::Conflict { actual, .. } if *actual == Version(1))),
        "a stale version is named against the holder: {said:?}"
    );
    fed(&l, kept("later"), vec![bad(9)]).await?;
    let open = listed(&l, &l.own, QuarantineFilter::default()).await?;
    let conflicted = |e: &Error| matches!(e, Error::Conflict { .. });
    ensure!(
        !open.is_empty() && !open.iter().any(|q| conflicted(q.refusal.unwrapped())),
        "quarantined for its content, its version not compared: {open:?}"
    );
    Ok(())
}

async fn an_addressed_record_is_admitted_under_its_own_source(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let one = feed_record("c1", json!({"code": "A", "note": "n"}));
    let done = l.ingest("wire", vec![one]).await.must("a delivery")?;
    ensure!(committed(&done) == (1, 0), "it lands: {done:?}");
    Ok(())
}
