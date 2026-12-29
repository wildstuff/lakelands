//! A verb or an `upsert` admits a breach (lakelands#2355): where the rule
//! admits at ingest, the call asks and its principal is granted it.

use lakelands_api::write::{Outcome, ProposedWrite};

use super::constraints::case_of;
use super::guard_in_force::broke as broken;
use crate::prelude::*;

check! { ADMITTED = a_breach_is_admitted_named_and_listed_until_repaired,
"059 (lakelands#2355): an `upsert` and a verb's write that ask to `admit_breaches`, by a principal granted it, are written where they break a constraint over the record's own fields declared `at_ingest: admit`; the answer names each such constraint once, in the order of declaration, a replay names none, and an object set over the rule's negation lists the record, after a rebuild and in an import too, until a write repairs it; between, a write that leaves what the rule reads takes, and one that moves it still broken is refused", given }

check! { ADMITTED_ON_THREE = a_breach_is_refused_where_one_of_the_three_conditions_is_missing,
"059 (lakelands#2355): a write that breaks a constraint is refused and appends nothing where its rule refuses at ingest, where the call does not ask, though the rule admits at ingest and the principal is granted it, and where the principal is not granted it, `not_granted` whether or not a rule breaks; a writer who does not read every field the rule reads is not granted the write; a proposal and a verb above `low` risk that ask are refused `admit_breaches_proposed`" }

check! { NEVER_ADMITTED = a_rule_beyond_the_record_as_it_stands_is_never_admitted,
"059 (lakelands#2355): a write that asks and is granted it is still refused, appending nothing, by a constraint that refuses at ingest, one over a transition, one that reads the clock, one through a reference, at the record and at the one it refers to, and one over a set, whatever `at_ingest` says; a write that breaks an admitted rule and a refused one is refused" }

/// Invoices under two rules over their own fields, `never_overpaid` and
/// `ample`, each `at_ingest`.
fn invoice(name: &str, at_ingest: &str) -> Value {
    json!({"declare": "type", "name": name, "key": ["no"],
        "fields": [{"name": "no", "type": {"kind": "text"}},
                   {"name": "amount", "type": {"kind": "number"}},
                   {"name": "paid", "type": {"kind": "number"}},
                   {"name": "note", "type": {"kind": "text"}}],
        "constraints": [
            {"name": "never_overpaid", "holds": "paid <= amount", "at_ingest": at_ingest},
            {"name": "ample", "holds": "amount >= 10", "at_ingest": at_ingest}]})
}

fn asking() -> WriteOpts {
    WriteOpts {
        admit_breaches: true,
        ..WriteOpts::default()
    }
}

/// `invoice`, admitting, with `pay` (low) and `pay_reviewed` (medium),
/// and `I-1` within its rules.
async fn invoices(store: &Store) -> Result<Lake, Failure> {
    let l = Lake::of(store.as_ref());
    l.declare_json(invoice("invoice", "admit")).await?;
    for (name, risk) in [("pay", "low"), ("pay_reviewed", "medium")] {
        l.declare_json(
            json!({"declare": "verb", "name": name, "on": "invoice", "risk": risk,
            "effect": "write", "set": [{"field": "paid", "value": "paid + 100"}]}),
        )
        .await?;
    }
    l.upsert("invoice", "I-1", json!({"amount": 100, "paid": 50}))
        .await?;
    Ok(l)
}

type Answer = lakelands_api::Result<Outcome>;

async fn put(
    l: &Lake,
    who: &Principal,
    (ty, key): (&str, &str),
    fields: Value,
    opts: WriteOpts,
) -> Answer {
    let (ty, key) = (ty.into(), key.into());
    l.cat.upsert(who, &ty, &key, patch(fields), opts).await
}

async fn call(l: &Lake, who: &Principal, verb: &str, opts: WriteOpts) -> Answer {
    let key = "I-1".into();
    let none = patch(json!({}));
    l.cat.call(who, &verb.into(), Some(&key), none, opts).await
}

/// The constraints a landed write was admitted with, and whether it is a
/// replay's answer.
fn named(a: Answer) -> Result<(Vec<String>, bool), Failure> {
    match a.must("a write that asks to admit its breaches")? {
        Outcome::Applied {
            breaches, replayed, ..
        } => Ok((breaches.iter().map(ToString::to_string).collect(), replayed)),
        other => Err(Failure::new(format!("applied is due: {other:?}"))),
    }
}

async fn listed(l: &Lake, want: &[&str], when: &str) -> Held {
    let find = find_where("in_set('overpaid')");
    let found = l.all_found("invoice", find).await?;
    let keys: BTreeSet<_> = found.iter().map(|r| r.key.as_str()).collect();
    ensure!(
        keys == want.iter().copied().collect(),
        "{when}, the set over the rule's negation lists {want:?}: {keys:?}"
    );
    Ok(())
}

async fn a_breach_is_admitted_named_and_listed_until_repaired(store: Store, given: Given) -> Held {
    let l = invoices(&store).await?;
    let set = object_set_on("overpaid", "invoice", "not (paid <= amount)");
    l.declare_as(set, "the breaches' set").await?;
    let keyed = || WriteOpts {
        idempotency_key: Some("once".into()),
        ..asking()
    };
    let both = json!({"amount": 5, "paid": 9});
    let own = &l.own;
    let first = named(put(&l, own, ("invoice", "I-2"), both.clone(), keyed()).await)?;
    let again = named(put(&l, own, ("invoice", "I-2"), both, keyed()).await)?;
    let paid = named(call(&l, own, "pay", asking()).await)?;
    let sound = json!({"amount": 20, "paid": 9});
    let sound = named(put(&l, own, ("invoice", "I-3"), sound, asking()).await)?;
    let names = |n: &[&str], r| (n.iter().map(ToString::to_string).collect::<Vec<_>>(), r);
    ensure!(
        first == names(&["never_overpaid", "ample"], false)
            && again == names(&[], true)
            && paid == names(&["never_overpaid"], false)
            && sound == names(&[], false),
        "an upsert that breaks two, its replay, a verb that breaks one and an upsert that breaks \
         none name them: {first:?}, {again:?}, {paid:?}, {sound:?}"
    );
    listed(&l, &["I-1", "I-2"], "once written").await?;
    let read = async |l: &Lake| l.all_found("invoice", Find::default()).await;
    let before = read(&l).await?;
    store.rebuild().await.must("rebuilding the projection")?;
    listed(&l, &["I-1", "I-2"], "rebuilt").await?;
    let base = given.scratch.clone();
    let _ = std::fs::remove_dir_all(&base);
    let wrote = lakelands_core::export::write(store.as_ref(), &base).await;
    wrote.must("exporting")?;
    let lake = store.lake().clone();
    let made = (given.import)(base.clone(), lake, None, Default::default()).await;
    let made = made.doing("importing")?;
    let theirs = Lake::of(made.store.as_ref());
    listed(&theirs, &["I-1", "I-2"], "imported").await?;
    let (rebuilt, imported) = (read(&l).await?, read(&theirs).await?);
    ensure!(
        rebuilt == before && imported == before,
        "a rebuild and an import hold the records as written, {before:?}: {rebuilt:?}, {imported:?}"
    );
    let _ = std::fs::remove_dir_all(&base);
    // The breach stands: other writes take, and of what the rule reads,
    // only a fix.
    l.upsert("invoice", "I-1", json!({"note": "seen"})).await?;
    let still = try_upsert(l.cat.as_ref(), own, "invoice", "I-1", json!({"paid": 140})).await;
    ensure!(
        broken(&still).as_deref() == Some("never_overpaid"),
        "moved and still broken without asking is refused: {still:?}"
    );
    l.upsert("invoice", "I-1", json!({"paid": 100})).await?;
    listed(&l, &["I-2"], "`I-1` repaired").await
}

async fn a_breach_is_refused_where_one_of_the_three_conditions_is_missing(store: Store) -> Held {
    let l = invoices(&store).await?;
    l.declare_json(invoice("strict", "refuse")).await?;
    let mut person = l.own.clone();
    person.grants.admit_breaches = false;
    let hidden = [("amount", Access::None), ("paid", Access::Write)];
    let mut kept = field_access(store.as_ref(), "kept", "invoice", &hidden);
    kept.grants.admit_breaches = true;
    let head = store.head().await.must("reading the head")?;
    let (own, i1, over) = (&l.own, ("invoice", "I-1"), json!({"paid": 150}));
    let strict = json!({"amount": 100, "paid": 150});
    let unasked = WriteOpts::default;
    let rule = put(&l, own, ("strict", "S-1"), strict, asking()).await;
    let silent = put(&l, own, i1, over.clone(), unasked()).await;
    let silent_verb = call(&l, own, "pay", unasked()).await;
    let theirs = put(&l, &person, i1, over.clone(), unasked()).await;
    for a in [&rule, &silent, &silent_verb, &theirs] {
        ensure!(
            broken(a).as_deref() == Some("never_overpaid"),
            "a rule that refuses, and calls that do not ask, are refused as broken: {rule:?}, \
             {silent:?}, {silent_verb:?}, {theirs:?}"
        );
    }
    let write = |fields: Value| ProposedWrite::Upsert {
        ty: "invoice".into(),
        key: "I-1".into(),
        patch: patch(fields),
        opts: asking(),
    };
    let why = || "review".to_owned();
    let ungranted = [
        put(&l, &person, i1, over.clone(), asking()).await,
        put(&l, &person, i1, json!({"note": "n"}), asking()).await,
        call(&l, &person, "pay", asking()).await,
        call(&l, &person, "pay_reviewed", asking()).await,
        l.cat.propose(&person, write(over.clone()), why()).await,
        put(&l, &kept, i1, over.clone(), asking()).await,
    ];
    for (i, a) in ungranted.iter().enumerate() {
        ensure!(
            matches!(reason(a), Some(Refusal::NotGranted)),
            "asking without the right, or kept from what the rule reads, is not granted ({i}): {a:?}"
        );
    }
    let as_call = ProposedWrite::Call {
        verb: "pay".into(),
        key: Some("I-1".into()),
        payload: patch(json!({})),
        opts: asking(),
    };
    let waiting = [
        l.cat.propose(own, write(over), why()).await,
        l.cat.propose(own, as_call, why()).await,
        call(&l, own, "pay_reviewed", asking()).await,
    ];
    for (i, a) in waiting.iter().enumerate() {
        ensure!(
            matches!(case_of(a), Some(Case::AdmitBreachesProposed)),
            "a write that would wait for review takes no `admit_breaches` ({i}): {a:?}"
        );
    }
    head_unmoved(store.as_ref(), head, "a breach short of a condition").await
}

async fn a_rule_beyond_the_record_as_it_stands_is_never_admitted(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let field = |n: &str, kind: &str| json!({"name": n, "type": {"kind": kind}});
    let id = field("id", "text");
    l.declare_json(json!({"declare": "type", "name": "account", "key": ["id"],
        "insert_only": true, "fields": [{"name": "id", "type": {"kind": "text"},
        "authority": "shared"}, field("unit", "text")]}))
        .await?;
    l.declare_json(json!({"declare": "type", "name": "entry", "key": ["id"],
        "fields": [id, field("total", "number")]}))
        .await?;
    let rule = |n: &str, holds: &str| json!({"name": n, "holds": holds, "at_ingest": "admit"});
    l.declare_json(
        json!({"declare": "type", "name": "line", "key": ["id"], "fields": [
        id, field("unit", "text"), field("state", "text"), field("due", "date"), field("amount", "number"),
        {"name": "entry", "type": {"kind": "reference", "target": "entry"}},
        {"name": "account", "type": {"kind": "reference", "target": "account"}}],
        "constraints": [
            rule("small", "amount <= 10"),
            {"name": "firm", "holds": "amount <= 1000"},
            rule("closed_stays", "not (previous(state) = 'closed') or state = 'closed'"),
            rule("not_ahead", "due <= today()"),
            rule("same_unit", "unit = account.unit"),
            {"name": "within", "over": "entry", "holds": "sum(amount) <= entry.total",
             "at_ingest": "admit"}]}),
    )
    .await?;
    l.upsert("entry", "E-1", json!({"total": 500})).await?;
    l.upsert("account", "A-1", json!({"unit": "EUR"})).await?;
    let line = json!({"unit": "EUR", "state": "closed", "due": "2020-01-01", "amount": 5,
        "entry": "E-1", "account": "A-1"});
    l.upsert("line", "L-1", line).await?;
    let head = store.head().await.must("reading the head")?;
    let breaches = [
        ("firm", "line", "L-1", json!({"amount": 2000})),
        ("closed_stays", "line", "L-1", json!({"state": "open"})),
        ("not_ahead", "line", "L-1", json!({"due": "2999-01-01"})),
        ("same_unit", "line", "L-1", json!({"unit": "USD"})),
        ("same_unit", "account", "A-1", json!({"unit": "USD"})),
        ("within", "line", "L-1", json!({"amount": 600})),
        ("within", "entry", "E-1", json!({"total": 1})),
    ];
    for (name, ty, key, fields) in breaches {
        let a = put(&l, &l.own, (ty, key), fields, asking()).await;
        ensure!(
            broken(&a).as_deref() == Some(name)
                || matches!(case_of(&a), Some(Case::SetRuleBroken { constraint, .. })
                    if constraint.as_str() == name),
            "`{name}` broken at a write of `{ty}` is never admitted: {a:?}"
        );
    }
    head_unmoved(store.as_ref(), head, "a breach never admitted").await?;
    let small = put(&l, &l.own, ("line", "L-1"), json!({"amount": 20}), asking()).await;
    ensure!(
        named(small)?.0 == ["small"],
        "`small` alone, over the line's own fields, is admitted"
    );
    Ok(())
}
