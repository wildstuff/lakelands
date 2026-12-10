//! A set rule judged at the end of a unit (record 124): the writes of one
//! call accepted whole, rights, the dry runs and the acts that take values
//! away. Its declaration and migration are in `set_rules`.

use lakelands_api::judge::{Judge, Rules, Subject};
use lakelands_api::write::{Declaration, ProposedWrite};
use lakelands_api::{DeliveryId, IngestOpts};

use super::constraints::case_of;
use super::only::holder;
use super::set_rules::{entry, line};
use lakelands_api::principal::WriteContext;

use crate::conformance::fixture::{head_unmoved, source_record};
use crate::conformance::prelude::*;

check!(
    SET_BROKEN_NAMES_RULE_AND_PARENT =
        a_write_leaving_a_set_broken_is_refused_naming_rule_and_parent,
    "124: a write leaving a set broken is refused `set_rule_broken`, naming the rule, the member type and the parent, and no value; nothing is appended"
);

check!(
    SET_BROKEN_FIRST_IN_KEY_ORDER = the_first_parent_in_key_order_is_named,
    "124: of several parents a unit leaves broken, the first in key order is named"
);

check!(
    SET_JUDGED_AFTER_THE_UNIT = a_set_is_judged_after_the_last_write_of_its_unit,
    "124: a set is judged once, after the last write of its unit: two lines that together make a sum hold are accepted by `accept_many`, and each alone is refused"
);

check!(
    SET_ACCEPT_MANY_NAMES_LAST = accept_many_names_the_last_proposal_touching_the_set,
    "124: `accept_many` refusing a set names the place of the last proposal of the list that touches it"
);

check!(
    SET_PARENT_WRITE_TOUCHES = writing_the_parent_touches_its_set,
    "124: a write of the parent touches its set where the rule reads a parent field: lowering the total under the sum is refused"
);

check!(
    SET_RETIRED_PARENT_NOT_JUDGED = a_retired_parent_is_not_judged,
    "124: a retired parent is not judged: its set may break once it is retired"
);

check!(
    SET_MEMBERS_LEAVE = retired_moved_and_taken_back_members_leave_the_set,
    "124: a member retired, moved to another parent or taken back (065) is no longer in the set; a move touches both parents and names the one it left broken"
);

check!(
    SET_ERASED_STAY = erased_members_stay_with_null_fields,
    "124 and 115: an erased member stays in the set, counted, with its erased fields null, which an aggregate skips"
);

check!(
    SET_INGEST_NEEDS_WHOLE_CALL = an_ingest_not_whole_is_refused_set_rule_needs_whole_call,
    "124: an ingest of a type with a set rule that refuses at ingest, and not all or nothing, is refused `set_rule_needs_whole_call`, naming the rule"
);

check!(
    SET_INGEST_WHOLE = an_all_or_nothing_ingest_is_judged_whole,
    "124: an all-or-nothing ingest is one unit: records that together hold the rule are accepted, and one that leaves a set broken is refused whole"
);

check!(
    SET_ADMIT_NOT_AT_INGEST = at_ingest_admit_is_not_judged_at_ingest,
    "124: a set rule declared `at_ingest: admit` is not judged at ingest"
);

check!(
    SET_MEMBER_NOT_ANSWERED = a_member_not_answered_under_only_is_not_granted,
    "124: a writer not answered one member of the set by an `only` grant is refused `not_granted`: it may not judge what it cannot read"
);

check!(
    SET_PARENT_FIELD_UNREADABLE = an_unreadable_parent_field_is_not_granted,
    "124: a writer kept from a parent field the rule reads is refused `not_granted`"
);

check!(
    SET_DRY_RUNS = dry_runs_judge_the_set_rule,
    "124: `upsert_preflight` answers what `upsert` answers for a write judged by a set rule and appends nothing, `judge` judges a candidate as the write would, and `apply_dry_run` refuses a set rule added to a type that holds records as `apply` does"
);

check!(
    SET_ACTS_REPORT = take_back_and_erase_report_set_rules_left_breaking,
    "124, 065 and 115: taking values back and erasing them are not refused for leaving a set broken; their reports list the rule under `breaches` with the keys of the parents"
);

/// Whether `e` is `set_rule_broken` for `rule` of `ty` at `parent` (an
/// `entry`); `accept_many`'s wrapper is looked through.
fn broken(e: Option<&Error>, rule: &str, ty: &str, parent: &str) -> bool {
    let e = match e {
        Some(Error::Accepting { error, .. }) => Some(&**error),
        e => e,
    };
    matches!(e.and_then(Error::case).map(|s| &s.case),
        Some(Case::SetRuleBroken { constraint, ty: t, parent: p })
            if constraint.as_str() == rule && t.as_str() == ty
                && p.ty.as_str() == "entry" && p.key.as_str() == parent)
}

fn is_broken<T>(a: &lakelands_api::Result<T>, rule: &str, parent: &str) -> bool {
    broken(a.as_ref().err(), rule, "line", parent)
}

/// `E-1` of `total` 100 and `E-2` of 10, and `line` under `within`.
async fn ledger(store: &Store, holds: &str) -> Result<Lake, Failure> {
    let l = Lake::of(store.as_ref());
    l.declare_json(entry()).await?;
    let rule = json!([{"name": "within", "over": "entry", "holds": holds}]);
    l.declare_json(line(rule)).await?;
    l.upsert("entry", "E-1", json!({"total": 100})).await?;
    l.upsert("entry", "E-2", json!({"total": 10})).await?;
    Ok(l)
}

async fn put(l: &Lake, key: &str, parent: &str, amount: u32) -> lakelands_api::Result<Outcome> {
    let fields = json!({"entry": parent, "amount": amount});
    try_upsert(l.cat.as_ref(), &l.own, "line", key, fields).await
}

/// The id of a proposal to write line `key`.
async fn proposed(l: &Lake, key: &str, parent: &str, amount: u32) -> Result<ProposalId, Failure> {
    let write = ProposedWrite::Upsert {
        ty: "line".into(),
        key: key.into(),
        patch: patch(json!({"entry": parent, "amount": amount})),
        opts: WriteOpts::default(),
    };
    match l.cat.propose(&l.own, write, "review".into()).await {
        Ok(Outcome::Proposed { proposal, .. }) => Ok(proposal),
        other => Err(Failure::new(format!("a proposal is due: {other:?}"))),
    }
}

async fn a_write_leaving_a_set_broken_is_refused_naming_rule_and_parent(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    put(&l, "L-1", "E-1", 60)
        .await
        .must("a line within the total")?;
    let head = store.head().await.must("reading the head")?;
    let a = put(&l, "L-2", "E-1", 50).await;
    ensure!(
        is_broken(&a, "within", "E-1"),
        "60 and 50 over a total of 100 must be refused `set_rule_broken` for `within` at E-1; it answered {a:?}"
    );
    if let Some(Case::SetRuleBroken { .. }) = case_of(&a) {
        let said = serde_json::to_value(case_of(&a))
            .unwrap_or_default()
            .to_string();
        ensure!(
            !said.contains("110") && !said.contains("50"),
            "the refusal names no value: {said}"
        );
    }
    ensure!(
        store.head().await.must("reading the head")? == head,
        "a refused write appends nothing"
    );
    Ok(())
}

async fn the_first_parent_in_key_order_is_named(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    let ids = [
        proposed(&l, "L-1", "E-2", 50).await?,
        proposed(&l, "L-2", "E-1", 500).await?,
    ];
    let a = l.cat.accept_many(&l.own, &ids).await;
    ensure!(
        broken(a.as_ref().err(), "within", "line", "E-1"),
        "both parents break; the first in key order, E-1, is named; it answered {a:?}"
    );
    Ok(())
}

async fn a_set_is_judged_after_the_last_write_of_its_unit(store: Store) -> Held {
    let l = ledger(&store, "count() = 0 or count() >= 2").await?;
    l.upsert("entry", "E-3", json!({"total": 10})).await?;
    for (key, amount) in [("L-1", 4), ("L-2", 6)] {
        let a = put(&l, key, "E-3", amount).await;
        ensure!(
            is_broken(&a, "within", "E-3"),
            "{amount} alone is not the total 10; it answered {a:?}"
        );
    }
    let ids = [
        proposed(&l, "L-1", "E-3", 4).await?,
        proposed(&l, "L-2", "E-3", 6).await?,
    ];
    let a = l.cat.accept_many(&l.own, &ids).await;
    ensure!(
        a.is_ok(),
        "the two together make 10 and are accepted; it answered {a:?}"
    );
    Ok(())
}

async fn accept_many_names_the_last_proposal_touching_the_set(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    let ids = [
        proposed(&l, "L-1", "E-1", 60).await?,
        proposed(&l, "L-2", "E-2", 5).await?,
        proposed(&l, "L-3", "E-1", 50).await?,
        proposed(&l, "L-4", "E-2", 5).await?,
    ];
    let a = l.cat.accept_many(&l.own, &ids).await;
    ensure!(
        matches!(&a, Err(Error::Accepting { index: 2, .. })) && is_broken(&a, "within", "E-1"),
        "E-1 breaks at the third proposal, the last to touch it; it answered {a:?}"
    );
    Ok(())
}

async fn writing_the_parent_touches_its_set(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    put(&l, "L-1", "E-1", 80).await.must("a line")?;
    let a = try_upsert(l.cat.as_ref(), &l.own, "entry", "E-1", json!({"total": 50})).await;
    ensure!(
        broken(a.as_ref().err(), "within", "line", "E-1"),
        "a total of 50 under lines of 80 must be refused at E-1; it answered {a:?}"
    );
    let ok = try_upsert(l.cat.as_ref(), &l.own, "entry", "E-1", json!({"total": 90})).await;
    ensure!(ok.is_ok(), "a total of 90 holds; it answered {ok:?}");
    Ok(())
}

async fn a_retired_parent_is_not_judged(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    put(&l, "L-1", "E-2", 5).await.must("a line")?;
    l.retire("line", "L-1").await?;
    l.retire("entry", "E-2").await?;
    let a = try_upsert(
        l.cat.as_ref(),
        &l.own,
        "line",
        "L-1",
        json!({"amount": 500}),
    )
    .await;
    ensure!(
        !is_broken(&a, "within", "E-2"),
        "a retired parent is not judged; it answered {a:?}"
    );
    Ok(())
}

/// `fed`: lines a source feeds, under `floor` over `entry`.
fn fed(at_ingest: &str) -> Value {
    json!({"declare": "type", "name": "fed", "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}, "authority": "source"},
        {"name": "entry", "type": {"kind": "reference", "target": "entry"}, "authority": "source"},
        {"name": "amount", "type": {"kind": "number"}, "authority": "source"}],
        "constraints": [{"name": "floor", "over": "entry",
            "holds": "sum(amount) >= entry.total", "at_ingest": at_ingest}]})
}

/// Feeds one `fed` record as delivery `key`, all or nothing.
async fn feed(
    l: &Lake,
    ty: &str,
    key: &str,
    parent: &str,
    amount: u32,
) -> lakelands_api::Result<()> {
    let mut r = source_record(
        ty,
        key,
        json!({"id": key, "entry": parent, "amount": amount}),
    );
    r.delivery = Some(key.into());
    feed_all(l, vec![r]).await
}

async fn feed_all(l: &Lake, records: Vec<SourceRecord>) -> lakelands_api::Result<()> {
    let opts = IngestOpts {
        all_or_nothing: true,
        ..IngestOpts::default()
    };
    let source = SourceId::from("wire");
    let fed = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &source, opts, records);
    fed.await.map(drop).map_err(|e| e.unwrapped().clone())
}

/// `entry` `parent` of total 0, `fed` lines `a` of 60 and `b` of 40 fed
/// each as its own delivery, then the total 100.
async fn funded(l: &Lake, parent: &str, a: &str, b: &str) -> Held {
    l.upsert("entry", parent, json!({"total": 0})).await?;
    feed(l, "fed", a, parent, 60)
        .await
        .must("feeding the first line")?;
    feed(l, "fed", b, parent, 40)
        .await
        .must("feeding the second line")?;
    l.upsert("entry", parent, json!({"total": 100})).await?;
    Ok(())
}

fn record(ty: &str, key: &str, field: Option<&str>) -> Selection {
    Selection::Record {
        ty: ty.into(),
        key: key.into(),
        field: field.map(Into::into),
    }
}

async fn retired_moved_and_taken_back_members_leave_the_set(store: Store) -> Held {
    let l = ledger(&store, "count() = 0 or count() >= 2").await?;
    l.upsert("entry", "E-3", json!({"total": 10})).await?;
    l.upsert("entry", "E-4", json!({"total": 4})).await?;
    let ids = [
        proposed(&l, "L-1", "E-3", 4).await?,
        proposed(&l, "L-2", "E-3", 6).await?,
        proposed(&l, "L-3", "E-4", 4).await?,
        proposed(&l, "L-5", "E-4", 4).await?,
    ];
    l.cat
        .accept_many(&l.own, &ids)
        .await
        .must("lines that hold")?;
    let a = l
        .cat
        .retire(&l.own, &"line".into(), &"L-2".into(), WriteOpts::default())
        .await;
    ensure!(
        is_broken(&a, "within", "E-3"),
        "a retired member leaves the set: one member is not two; it answered {a:?}"
    );
    let a = put(&l, "L-2", "E-4", 6).await;
    ensure!(
        is_broken(&a, "within", "E-3"),
        "a move to E-4 leaves E-3 broken and names it, the parent it left; it answered {a:?}"
    );
    // Taken back under 065: the fed lines leave the set.
    l.declare_json(fed("refuse")).await?;
    funded(&l, "E-1", "F-1", "F-2").await?;
    let src: SourceId = "wire".into();
    store
        .remove_values(
            &src,
            &Selection::Delivery(DeliveryId::from("F-2")),
            false,
            None,
        )
        .await
        .must("taking the second delivery back")?;
    let ok = try_upsert(l.cat.as_ref(), &l.own, "entry", "E-1", json!({"total": 60})).await;
    ensure!(
        ok.is_ok(),
        "the set holds 60 once F-2 is taken back; it answered {ok:?}"
    );
    let a = try_upsert(l.cat.as_ref(), &l.own, "entry", "E-1", json!({"total": 61})).await;
    ensure!(
        broken(a.as_ref().err(), "floor", "fed", "E-1"),
        "a total of 61 over the 60 left is refused; it answered {a:?}"
    );
    Ok(())
}

async fn erased_members_stay_with_null_fields(store: Store) -> Held {
    let rules = json!([
        {"name": "within", "over": "entry", "holds": "sum(amount) <= entry.total"},
        {"name": "cap", "over": "entry", "holds": "count() <= 3"}]);
    let l = Lake::of(store.as_ref());
    l.declare_json(entry()).await?;
    l.declare_json(line(rules)).await?;
    l.upsert("entry", "E-1", json!({"total": 100})).await?;
    for (key, amount) in [("L-1", 60), ("L-2", 0), ("L-3", 40)] {
        put(&l, key, "E-1", amount)
            .await
            .must("a line that holds")?;
    }
    store
        .erase_values(&record("line", "L-2", Some("amount")), false, None, false)
        .await
        .must("erasing a member's amount")?;
    let r = l.read("line", "L-2").await?;
    ensure!(
        !r.fields.contains_key("amount") && r.meta.get("amount").is_some_and(|m| m.erased),
        "the amount reads erased: {r:?}"
    );
    let a = put(&l, "L-4", "E-1", 0).await;
    ensure!(
        broken(a.as_ref().err(), "cap", "line", "E-1"),
        "the erased member stays counted, so a fourth is refused by `cap`; it answered {a:?}"
    );
    Ok(())
}

async fn an_ingest_not_whole_is_refused_set_rule_needs_whole_call(store: Store) -> Held {
    let l = ledger(&store, "count() >= 0").await?;
    l.declare_json(fed("refuse")).await?;
    let r = source_record(
        "fed",
        "F-1",
        json!({"id": "F-1", "entry": "E-2", "amount": 60}),
    );
    let a = l.ingest("wire", vec![r]).await;
    ensure!(
        matches!(case_of(&a), Some(Case::SetRuleNeedsWholeCall { constraint }) if constraint.as_str() == "floor"),
        "an ingest that is not all or nothing is refused `set_rule_needs_whole_call`; it answered {a:?}"
    );
    Ok(())
}

async fn an_all_or_nothing_ingest_is_judged_whole(store: Store) -> Held {
    let l = ledger(&store, "count() >= 0").await?;
    l.declare_json(fed("refuse")).await?;
    let one = |key: &str, amount: u32| {
        source_record(
            "fed",
            key,
            json!({"id": key, "entry": "E-2", "amount": amount}),
        )
    };
    let head = store.head().await.must("reading the head")?;
    let a = feed_all(&l, vec![one("F-1", 6)]).await;
    ensure!(
        broken(a.as_ref().err(), "floor", "fed", "E-2"),
        "6 under a total of 10 is refused whole; it answered {a:?}"
    );
    head_unmoved(store.as_ref(), head, "a refused all-or-nothing ingest").await?;
    let a = feed_all(&l, vec![one("F-1", 6), one("F-2", 4)]).await;
    ensure!(a.is_ok(), "6 and 4 together reach 10; it answered {a:?}");
    Ok(())
}

async fn at_ingest_admit_is_not_judged_at_ingest(store: Store) -> Held {
    let l = ledger(&store, "count() >= 0").await?;
    l.declare_json(fed("admit")).await?;
    let a = feed(&l, "fed", "F-1", "E-1", 1).await;
    ensure!(
        a.is_ok(),
        "an `admit` rule is not judged at ingest: 1 under 100 is accepted; it answered {a:?}"
    );
    let a = l
        .ingest(
            "wire",
            vec![source_record(
                "fed",
                "F-2",
                json!({"id": "F-2", "entry": "E-1", "amount": 1}),
            )],
        )
        .await;
    ensure!(
        a.is_ok(),
        "nor does it need the whole call; it answered {a:?}"
    );
    Ok(())
}

async fn a_member_not_answered_under_only_is_not_granted(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    put(&l, "L-1", "E-1", 10)
        .await
        .must("a member of another memo")?;
    let who = holder(
        store.as_ref(),
        "clerk",
        json!({"default": "write", "types": {"line": {"only": {"memo": "mine"}}}}),
    );
    let fields = json!({"entry": "E-1", "amount": 1, "memo": "mine"});
    let a = try_upsert(l.cat.as_ref(), &who, "line", "L-2", fields.clone()).await;
    ensure!(
        matches!(reason(&a), Some(Refusal::NotGranted)),
        "L-1 is not answered the clerk, so the set cannot be judged for them: not granted; it answered {a:?}"
    );
    let a = try_upsert(l.cat.as_ref(), &l.own, "line", "L-2", fields).await;
    ensure!(
        a.is_ok(),
        "the owner is answered every member; it answered {a:?}"
    );
    Ok(())
}

async fn an_unreadable_parent_field_is_not_granted(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    let who = holder(
        store.as_ref(),
        "clerk",
        json!({"default": "write", "types": {"entry": {"fields": {"total": "none"}}}}),
    );
    let fields = json!({"entry": "E-1", "amount": 1});
    let a = try_upsert(l.cat.as_ref(), &who, "line", "L-1", fields.clone()).await;
    ensure!(
        matches!(reason(&a), Some(Refusal::NotGranted)),
        "a clerk kept from `entry.total` is not granted a write the rule reads it for; it answered {a:?}"
    );
    Ok(())
}

async fn dry_runs_judge_the_set_rule(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    put(&l, "L-1", "E-1", 60).await.must("a line")?;
    for amount in [30, 90] {
        let (t, k) = (TypeName::from("line"), RecordKey::from("L-2"));
        let sent = patch(json!({"entry": "E-1", "amount": amount}));
        let head = store.head().await.must("reading the head")?;
        let seen = l.all_found("line", Find::default()).await?;
        let judged = store
            .upsert_preflight(&l.own, WriteContext::default(), &t, &k, sent.clone(), None)
            .await;
        ensure!(
            store.head().await.must("reading the head")? == head
                && l.all_found("line", Find::default()).await? == seen,
            "a preflight appends nothing and changes no record"
        );
        let written = l
            .cat
            .upsert(&l.own, &t, &k, sent, WriteOpts::default())
            .await
            .map(drop);
        ensure!(
            judged == written,
            "an amount of {amount} is judged {judged:?} and written {written:?}"
        );
        if amount == 90 {
            ensure!(
                broken(judged.as_ref().err(), "within", "line", "E-1"),
                "the preflight names the broken set; it answered {judged:?}"
            );
        }
    }
    // The judge: a candidate over the head, as the write would be judged.
    l.declare_json(fed("refuse")).await?;
    feed(&l, "fed", "F-1", "E-2", 10)
        .await
        .must("feeding F-1")?;
    for (amount, breaks) in [(5, true), (10, false)] {
        let head = store.head().await.must("reading the head")?;
        let r = source_record(
            "fed",
            "F-1",
            json!({"id": "F-1", "entry": "E-2", "amount": amount}),
        );
        let judge = Judge {
            subject: Subject::Candidates(vec![r]),
            rules: Rules::Declared { names: None },
            at: Default::default(),
        };
        let said = l.cat.judge(&l.own, &"fed".into(), judge).await;
        // As the write would answer: `set_rule_broken`, or a clean report.
        let broke = match &said {
            Err(e) => format!("{e:?}").contains("SetRuleBroken"),
            Ok(r) => r.data.records.iter().any(|x| {
                x.refusals
                    .iter()
                    .any(|r| format!("{r:?}").contains("SetRuleBroken"))
            }),
        };
        ensure!(
            broke == breaks && (breaks || said.is_ok()),
            "a candidate of {amount} under a total of 10 is judged broken: {breaks}; it answered {said:?}"
        );
        ensure!(
            store.head().await.must("reading the head")? == head,
            "a judge appends nothing"
        );
    }
    // A set rule added to a type that holds records: the dry run says as the apply does.
    let rule = json!([{"name": "cap", "over": "entry", "holds": "count() <= 9"}]);
    let d: Declaration = serde_json::from_value(line(rule))
        .map_err(|e| Failure::new(format!("reading the declaration: {e}")))?;
    let dry = l.cat.apply_dry_run(&l.own, vec![d.clone()]).await;
    let real = l.cat.apply(&l.own, vec![d]).await;
    ensure!(
        matches!(
            invalid_case(&dry),
            Some(Case::ConstraintNeedsMigrate { .. })
        ) && matches!(
            invalid_case(&real),
            Some(Case::ConstraintNeedsMigrate { .. })
        ),
        "the dry run and the apply both refuse `constraint_needs_migrate`; they answered {dry:?} and {real:?}"
    );
    Ok(())
}

async fn take_back_and_erase_report_set_rules_left_breaking(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(entry()).await?;
    l.declare_json(fed("refuse")).await?;
    funded(&l, "E-1", "F-1", "F-2").await?;
    funded(&l, "E-2", "F-3", "F-4").await?;
    let src: SourceId = "wire".into();
    let listed = |breaches: &[lakelands_api::write::Breach], parent: &str| {
        breaches.iter().any(|b| {
            b.constraint.as_str() == "floor"
                && b.ty.as_str() == "fed"
                && b.records == 1
                && b.sample_keys == vec![RecordKey::from(parent)]
        })
    };
    let erased = store
        .erase_values(&record("fed", "F-2", Some("amount")), false, None, false)
        .await
        .must("erasing a value, which is not refused for the set it leaves broken")?;
    ensure!(
        listed(&erased.breaches, "E-1"),
        "the erase report lists `floor` at E-1; it listed {:?}",
        erased.breaches
    );
    let taken = store
        .remove_values(
            &src,
            &Selection::Delivery(DeliveryId::from("F-4")),
            false,
            None,
        )
        .await
        .must("taking a delivery back, which is not refused for the set it leaves broken")?;
    ensure!(
        listed(&taken.breaches, "E-2"),
        "the take-back report lists `floor` at E-2; it listed {:?}",
        taken.breaches
    );
    Ok(())
}
