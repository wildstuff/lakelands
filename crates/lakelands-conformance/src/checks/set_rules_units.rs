//! A set rule judged at the end of a unit (record 124): the writes of one
//! call accepted whole, rights, the dry runs and the acts that take values
//! away. Its declaration and migration are in `set_rules`.

use lakelands_api::judge::{Judge, Rules, Subject};
use lakelands_api::write::{Declaration, ProposedWrite, RemoveReport};
use lakelands_api::{IngestOpts, IngestWindow, WindowEnd, WindowId, ingest_all_with};

use super::constraints::case_of;
use super::only::holder;
use super::set_rules::{entry, line, needs_migrate, posting};
use lakelands_api::principal::WriteContext;

use super::erase::rec as record;
use crate::fixture::{head_unmoved, source_record};
use crate::prelude::*;

check! { SET_BROKEN_NAMES_RULE_AND_PARENT = a_write_leaving_a_set_broken_is_refused_naming_rule_and_parent, "124: a write leaving a set broken is refused `set_rule_broken`, naming the rule, the member type and the parent, and no value; nothing is appended" }
check! { SET_BROKEN_FIRST_IN_KEY_ORDER = the_first_parent_in_key_order_is_named, "124: of several parents a unit leaves broken, the first in key order is named" }
check! { SET_JUDGED_AFTER_THE_UNIT = a_set_is_judged_after_the_last_write_of_its_unit, "124: a set is judged once, after the last write of its unit: two lines that together make a sum hold are accepted by `accept_many`, and each alone is refused" }
check! { SET_ACCEPT_MANY_NAMES_LAST = accept_many_names_the_last_proposal_touching_the_set, "124: `accept_many` refusing a set names the place of the last proposal of the list that touches it" }
check! { SET_PARENT_WRITE_TOUCHES = writing_the_parent_touches_its_set, "124: a write of the parent touches its set where the rule reads a parent field: lowering the total under the sum is refused" }
check! { SET_RETIRED_PARENT_NOT_JUDGED = a_retired_parent_is_not_judged, "124: a retired parent is not judged: its set may break once it is retired" }
check! { SET_MEMBERS_LEAVE = retired_moved_and_taken_back_members_leave_the_set, "124: a member retired, moved to another parent or taken back (065) is no longer in the set; a move touches both parents and names the one it left broken" }
check! { SET_ERASED_STAY = erased_members_stay_with_null_fields, "124 and 115: an erased member stays in the set, counted, with its erased fields null, which an aggregate skips" }
check! { SET_INGEST_NEEDS_WHOLE_CALL = an_ingest_not_whole_is_refused_set_rule_needs_whole_call, "124: an ingest of a type with a set rule that refuses at ingest, and not all or nothing, is refused `set_rule_needs_whole_call`, naming the rule" }
check! { SET_INGEST_WHOLE = an_all_or_nothing_ingest_is_judged_whole, "124: an all-or-nothing ingest is one unit: records that together hold the rule are accepted, and one that leaves a set broken is refused whole; a window held across calls (135) is one too" }
check! { SET_ADMIT_NOT_AT_INGEST = at_ingest_admit_is_not_judged_at_ingest, "124: a set rule declared `at_ingest: admit` is not judged at ingest" }
check! { SET_MEMBER_NOT_ANSWERED = a_member_not_answered_under_only_is_not_granted, "124: a writer not answered one member of the set by an `only` grant is refused `not_granted`: it may not judge what it cannot read" }
check! { SET_PARENT_FIELD_UNREADABLE = an_unreadable_parent_field_is_not_granted, "124: a writer kept from a parent field the rule reads is refused `not_granted`" }
check! { SET_DRY_RUNS = dry_runs_judge_the_set_rule, "124: `upsert_preflight` answers what `upsert` answers for a write judged by a set rule and appends nothing, `judge` judges a candidate as the write would, and `apply_dry_run` refuses a set rule added to a type that holds records as `apply` does" }
check! { SET_ACTS_REPORT = take_back_and_erase_report_set_rules_left_breaking, "124, 065 and 115: taking values back and erasing them are not refused for leaving a set broken; their reports list the rule under `breaches` with the keys of the parents" }
check! { EACH_PER_GROUP = a_set_rule_with_each_is_read_once_per_group, "127: a set rule with `each` reads `holds` once per group of the parent's set: `+5` and `-5` in one unit hold, in two units they are refused `set_rule_broken` naming the parent, `each` and the group; a write moving a member's `each` is a write of it, and `upsert_preflight` answers what `upsert` does" }
check! { EACH_NULL_GROUP = a_null_each_is_a_group_of_its_own, "127: members whose `each` is null are one group, apart from every other: the refusal names it with `group` null" }
check! { EACH_ORDER = parents_go_in_key_order_and_groups_in_canonical_order, "127: a unit breaking several groups is refused at the first parent in key order and, in it, the first group in the canonical order of its bytes" }
check! { EACH_EVERY_GROUP = every_group_of_a_touched_parent_is_judged, "127: every group of a touched parent is judged, a group the unit did not write too: a write into one group is refused for another that an erase left broken, and the erase report names the groups under `breaches`" }
check! { EACH_DRY_RUNS = the_dry_runs_judge_each_group, "127: `upsert_preflight` answers what `upsert` does for a write breaking a group, naming it, `judge` judges a candidate by group, and `apply_dry_run` refuses a set rule with `each` added to a type that holds records as `apply` does" }
check! { EACH_TAKE_BACK = a_take_back_reports_the_groups_it_leaves_broken, "127: taking a delivery back is not refused for a group it leaves broken; its report names the rule, the parent and the group under `breaches`" }
check! { EACH_ERASED_NULL = an_erased_each_moves_its_member_to_the_null_group, "127: a member whose `each` is erased is counted in the null group, which its erase report names and a later write is refused for" }
check! { EACH_NOT_GRANTED = an_unreadable_each_is_not_granted, "127: a writer kept from the field `each` names is refused `not_granted` before the set is judged" }
check! { SET_TEXT_AS_TEXT = a_set_rule_orders_a_text_field_as_text, "2062: a set rule compares a text member field as text: `max(memo) = '9'` holds over the memos `10` and `9`" }
check! { EACH_ABSENT_WITHOUT = a_rule_without_each_names_no_group, "127: the refusal of a set rule without `each` carries no `each` and no `group`" }

/// Whether `e` is `set_rule_broken` for `rule` of `ty` at `parent` (an
/// `entry`); `accept_many`'s wrapper is looked through.
fn broken(e: Option<&Error>, rule: &str, ty: &str, parent: &str) -> bool {
    let e = match e {
        Some(Error::Accepting { error, .. }) => Some(&**error),
        e => e,
    };
    matches!(e.and_then(Error::case).map(|s| &s.case),
        Some(Case::SetRuleBroken { constraint, ty: t, parent: p, .. })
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

async fn set(l: &Lake, ty: &str, key: &str, fields: Value) -> lakelands_api::Result<Outcome> {
    try_upsert(l.cat.as_ref(), &l.own, ty, key, fields).await
}

async fn put(l: &Lake, key: &str, parent: &str, amount: u32) -> lakelands_api::Result<Outcome> {
    set(l, "line", key, json!({"entry": parent, "amount": amount})).await
}

async fn total(l: &Lake, n: u32) -> lakelands_api::Result<Outcome> {
    set(l, "entry", "E-1", json!({"total": n})).await
}

/// A `fed` record `key` of `amount` under `parent`.
fn fed_record(key: &str, parent: &str, amount: u32) -> SourceRecord {
    let fields = json!({"id": key, "entry": parent, "amount": amount});
    source_record("fed", key, fields)
}

/// Takes delivery `key` of the `wire` source back.
async fn take_back(store: &Store, key: &str, what: &str) -> Result<RemoveReport, Failure> {
    let (src, by) = (SourceId::from("wire"), Selection::Delivery(key.into()));
    store
        .remove_values(&src, &by, false, None)
        .await
        .doing(what)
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
    lands(&l, "L-1", "E-1", 60, "a line within the total").await?;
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
    head_unmoved(store.as_ref(), head, "a refused write").await?;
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
    let a = total(&l, 50).await;
    ensure!(
        broken(a.as_ref().err(), "within", "line", "E-1"),
        "a total of 50 under lines of 80 must be refused at E-1; it answered {a:?}"
    );
    let ok = total(&l, 90).await;
    ensure!(ok.is_ok(), "a total of 90 holds; it answered {ok:?}");
    Ok(())
}

async fn a_retired_parent_is_not_judged(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    put(&l, "L-1", "E-2", 5).await.must("a line")?;
    l.retire("line", "L-1").await?;
    l.retire("entry", "E-2").await?;
    let a = set(&l, "line", "L-1", json!({"amount": 500})).await;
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

/// Line `key` of `amount` under `parent`, landed.
async fn lands(l: &Lake, key: &str, parent: &str, amount: u32, what: &str) -> Held {
    put(l, key, parent, amount).await.doing(what).map(drop)
}

/// Feeds one `fed` record as delivery `key`, all or nothing.
async fn feed(
    l: &Lake,
    ty: &str,
    key: &str,
    parent: &str,
    amount: u32,
) -> lakelands_api::Result<()> {
    let mut r = fed_record(key, parent, amount);
    r.ty = ty.into();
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
        .doing("feeding the first line")?;
    feed(l, "fed", b, parent, 40)
        .await
        .doing("feeding the second line")?;
    l.upsert("entry", parent, json!({"total": 100})).await?;
    Ok(())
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
    take_back(&store, "F-2", "taking the second delivery back").await?;
    let ok = total(&l, 60).await;
    ensure!(
        ok.is_ok(),
        "the set holds 60 once F-2 is taken back; it answered {ok:?}"
    );
    let a = total(&l, 61).await;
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
        lands(&l, key, "E-1", amount, "a line that holds").await?;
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
    let a = l.ingest("wire", vec![fed_record("F-1", "E-2", 60)]).await;
    ensure!(
        matches!(case_of(&a), Some(Case::SetRuleNeedsWholeCall { constraint }) if constraint.as_str() == "floor"),
        "an ingest that is not all or nothing is refused `set_rule_needs_whole_call`; it answered {a:?}"
    );
    Ok(())
}

async fn an_all_or_nothing_ingest_is_judged_whole(store: Store) -> Held {
    let l = ledger(&store, "count() >= 0").await?;
    l.declare_json(fed("refuse")).await?;
    let one = |key: &str, amount: u32| fed_record(key, "E-2", amount);
    let head = store.head().await.must("reading the head")?;
    let a = feed_all(&l, vec![one("F-1", 6)]).await;
    ensure!(
        broken(a.as_ref().err(), "floor", "fed", "E-2"),
        "6 under a total of 10 is refused whole; it answered {a:?}"
    );
    head_unmoved(store.as_ref(), head, "a refused all-or-nothing ingest").await?;
    let a = feed_all(&l, vec![one("F-1", 6), one("F-2", 4)]).await;
    ensure!(a.is_ok(), "6 and 4 together reach 10; it answered {a:?}");
    let call = async |end, key, amount| {
        let id = WindowId("w".into());
        let opts = IngestOpts {
            window: Some(IngestWindow { id, end }),
            ..IngestOpts::default()
        };
        let one = vec![fed_record(key, "E-1", amount)];
        ingest_all_with(l.cat.as_ref(), &l.own, &"wire".into(), opts, one).await
    };
    let head = store.head().await.must("reading the head")?;
    for (amount, holds) in [(30, false), (40, true)] {
        call(WindowEnd::Open, "F-3", 60).await.must("staging 60")?;
        let a = call(WindowEnd::Commit, "F-4", amount).await;
        let e = a.as_ref().err().map(|e| e.unwrapped());
        ensure!(
            a.is_ok() == holds && (holds || broken(e, "floor", "fed", "E-1")),
            "60 and {amount} held under a total of 100: {a:?}"
        );
        if !holds {
            head_unmoved(store.as_ref(), head, "a refused window").await?;
        }
    }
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
    let a = l.ingest("wire", vec![fed_record("F-2", "E-1", 1)]).await;
    ensure!(
        a.is_ok(),
        "nor does it need the whole call; it answered {a:?}"
    );
    Ok(())
}

async fn a_member_not_answered_under_only_is_not_granted(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    lands(&l, "L-1", "E-1", 10, "a member of another memo").await?;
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
        .doing("feeding F-1")?;
    for (amount, breaks) in [(5, true), (10, false)] {
        let head = store.head().await.must("reading the head")?;
        let judge = Judge {
            subject: Subject::Candidates(vec![fed_record("F-1", "E-2", amount)]),
            rules: Rules::Declared { names: None },
            at: Default::default(),
            declared_as: None,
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
        head_unmoved(store.as_ref(), head, "a judge").await?;
    }
    // A set rule added to a type that holds records: the dry run says as the apply does.
    let rule = json!([{"name": "cap", "over": "entry", "holds": "count() <= 9"}]);
    let d: Declaration = serde_json::from_value(line(rule)).doing("reading the declaration")?;
    let dry = l.cat.apply_dry_run(&l.own, vec![d.clone()]).await;
    let real = l.cat.apply(&l.own, vec![d]).await;
    ensure!(
        needs_migrate(&dry) && needs_migrate(&real),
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
    let what = "taking a delivery back, which is not refused for the set it leaves broken";
    let taken = take_back(&store, "F-4", what).await?;
    ensure!(
        listed(&taken.breaches, "E-2"),
        "the take-back report lists `floor` at E-2; it listed {:?}",
        taken.breaches
    );
    Ok(())
}

/// `entry` and `posting` under `legs`: each unit's amounts hold `holds`.
async fn per_unit_lake(store: &Store, holds: &str) -> Result<Lake, Failure> {
    let l = Lake::of(store.as_ref());
    l.declare_json(entry()).await?;
    let rule = json!([{"name": "legs", "over": "entry", "each": "unit", "holds": holds}]);
    l.declare_json(posting(rule)).await?;
    for e in ["E-1", "E-2"] {
        l.upsert("entry", e, json!({"total": 0})).await?;
    }
    Ok(l)
}

fn legs(unit: Value, amount: i32) -> Value {
    json!({"entry": "E-1", "unit": unit, "amount": amount})
}

async fn post(l: &Lake, key: &str, fields: Value) -> lakelands_api::Result<Outcome> {
    set(l, "posting", key, fields).await
}

async fn proposed_posting(l: &Lake, key: &str, fields: Value) -> Result<ProposalId, Failure> {
    let write = ProposedWrite::Upsert {
        ty: "posting".into(),
        key: key.into(),
        patch: patch(fields),
        opts: WriteOpts::default(),
    };
    match l.cat.propose(&l.own, write, "review".into()).await {
        Ok(Outcome::Proposed { proposal, .. }) => Ok(proposal),
        other => Err(Failure::new(format!("a proposal is due: {other:?}"))),
    }
}

/// Whether `e` is `set_rule_broken` of `legs` at `E-1`, for group `group`
/// (`Some(Null)` the null group).
fn broken_group(e: Option<&Error>, parent: &str, group: Option<Value>) -> bool {
    let e = match e {
        Some(Error::Accepting { error, .. }) => Some(&**error),
        e => e,
    };
    matches!(e.and_then(Error::case).map(|s| &s.case),
        Some(Case::SetRuleBroken { constraint, parent: p, each, group: g, .. })
            if constraint.as_str() == "legs" && p.key.as_str() == parent
                && each.as_ref().is_some_and(|f| f.as_str() == "unit")
                && g.as_ref().map(|g| &*g.0) == group.as_ref())
}

async fn pair(
    l: &Lake,
    a: Value,
    b: Value,
) -> Result<lakelands_api::Result<Vec<Outcome>>, Failure> {
    let ids = [
        proposed_posting(l, "P-1", a).await?,
        proposed_posting(l, "P-2", b).await?,
    ];
    Ok(l.cat.accept_many(&l.own, &ids).await)
}

async fn a_set_rule_with_each_is_read_once_per_group(store: Store) -> Held {
    let l = per_unit_lake(&store, "sum(amount) = 0").await?;
    let a = pair(&l, legs(json!("u1"), 5), legs(json!("u1"), -5)).await?;
    ensure!(a.is_ok(), "+5 and -5 of one unit hold; it answered {a:?}");
    let (a, b) = (legs(json!("u1"), 5), legs(json!("u2"), -5));
    let (mut a, mut b) = (a, b);
    a["entry"] = json!("E-2");
    b["entry"] = json!("E-2");
    let r = pair(&l, a, b).await?;
    ensure!(
        broken_group(r.as_ref().err(), "E-2", Some(json!("u1"))),
        "+5 of u1 and -5 of u2 break each group; the first, u1 of E-2, is named; it answered {r:?}"
    );
    let said = serde_json::to_value(case_of(&r))
        .unwrap_or_default()
        .to_string();
    ensure!(!said.contains('5'), "the refusal names no value: {said}");
    // A member moved to another unit is a written member: its old group is
    // left with -5 alone, which is refused at once.
    let moved = post(&l, "P-2", json!({"unit": "u9"})).await;
    ensure!(
        broken_group(moved.as_ref().err(), "E-1", Some(json!("u1"))),
        "moving P-2 of u1 to u9 leaves u1 at +5 and u9 at -5; it answered {moved:?}"
    );
    Ok(())
}

async fn a_null_each_is_a_group_of_its_own(store: Store) -> Held {
    let l = per_unit_lake(&store, "sum(amount) >= 0").await?;
    post(&l, "P-1", legs(json!("u1"), 5))
        .await
        .must("a group that holds")?;
    let a = post(&l, "P-2", json!({"entry": "E-1", "amount": -1})).await;
    ensure!(
        broken_group(a.as_ref().err(), "E-1", Some(Value::Null)),
        "a null unit is a group of its own, at -1 here, and is named with a null group; it answered {a:?}"
    );
    let said = serde_json::to_value(case_of(&a)).unwrap_or_default();
    ensure!(
        said.get("group") == Some(&Value::Null),
        "the group is spelled null, not left out: {said}"
    );
    post(&l, "P-3", json!({"entry": "E-1", "amount": 3}))
        .await
        .must("a null group at +3")?;
    Ok(())
}

async fn parents_go_in_key_order_and_groups_in_canonical_order(store: Store) -> Held {
    let l = per_unit_lake(&store, "sum(amount) >= 0").await?;
    let at = |e: &str, u: &str, n: i32| json!({"entry": e, "unit": u, "amount": n});
    let ids = [
        proposed_posting(&l, "P-1", at("E-2", "a", -1)).await?,
        proposed_posting(&l, "P-2", at("E-1", "b", -1)).await?,
        proposed_posting(&l, "P-3", at("E-1", "a", -1)).await?,
    ];
    let r = l.cat.accept_many(&l.own, &ids).await;
    ensure!(
        broken_group(r.as_ref().err(), "E-1", Some(json!("a"))),
        "E-1 comes before E-2 and `a` before `b`; it answered {r:?}"
    );
    Ok(())
}

async fn every_group_of_a_touched_parent_is_judged(store: Store) -> Held {
    let l = per_unit_lake(&store, "sum(amount) >= 5").await?;
    post(&l, "P-1", legs(json!("u1"), 5)).await.must("u1")?;
    post(&l, "P-2", legs(json!("u2"), 5)).await.must("u2")?;
    let erased = store
        .erase_values(
            &record("posting", "P-2", Some("amount")),
            false,
            None,
            false,
        )
        .await
        .must("erasing an amount, which is not refused for the group it leaves broken")?;
    let named: Vec<_> = erased
        .breaches
        .iter()
        .filter(|b| b.constraint.as_str() == "legs")
        .flat_map(|b| b.groups.clone())
        .collect();
    ensure!(
        named == vec![json!("u2")],
        "the erase report lists `legs` with the group u2; it listed {:?}",
        erased.breaches
    );
    let a = post(&l, "P-3", legs(json!("u1"), 1)).await;
    ensure!(
        broken_group(a.as_ref().err(), "E-1", Some(json!("u2"))),
        "a write into u1 touches E-1, whose group u2 stays broken: it is named; it answered {a:?}"
    );
    Ok(())
}

async fn an_unreadable_each_is_not_granted(store: Store) -> Held {
    let l = per_unit_lake(&store, "sum(amount) >= 0").await?;
    let clerk = holder(
        store.as_ref(),
        "clerk",
        json!({"default": "write", "types": {"posting": {"fields": {"unit": "none"}}}}),
    );
    let a = try_upsert(
        l.cat.as_ref(),
        &clerk,
        "posting",
        "P-1",
        json!({"entry": "E-1", "amount": 1}),
    )
    .await;
    ensure!(
        matches!(reason(&a), Some(Refusal::NotGranted)),
        "a writer that cannot read `unit` is refused `not_granted`; it answered {a:?}"
    );
    Ok(())
}

async fn a_rule_without_each_names_no_group(store: Store) -> Held {
    let l = ledger(&store, "sum(amount) <= entry.total").await?;
    let a = put(&l, "L-1", "E-2", 50).await;
    ensure!(
        is_broken(&a, "within", "E-2"),
        "50 over a total of 10 is refused; it answered {a:?}"
    );
    let said = serde_json::to_value(case_of(&a)).unwrap_or_default();
    ensure!(
        said.get("group").is_none() && said.get("each").is_none(),
        "a rule without `each` names no group: {said}"
    );
    Ok(())
}

async fn the_dry_runs_judge_each_group(store: Store) -> Held {
    let l = per_unit_lake(&store, "sum(amount) >= 0").await?;
    post(&l, "P-1", legs(json!("u1"), 5))
        .await
        .must("a group that holds")?;
    for (unit, amount, group) in [("u1", -9, "u1"), ("u2", -1, "u2"), ("u1", 1, "")] {
        let (t, k) = (TypeName::from("posting"), RecordKey::from("P-2"));
        let sent = patch(legs(json!(unit), amount));
        let head = store.head().await.must("reading the head")?;
        let judged = store
            .upsert_preflight(&l.own, WriteContext::default(), &t, &k, sent.clone(), None)
            .await;
        ensure!(
            store.head().await.must("reading the head")? == head,
            "a preflight appends nothing"
        );
        let written = l
            .cat
            .upsert(&l.own, &t, &k, sent, WriteOpts::default())
            .await
            .map(drop);
        ensure!(
            judged == written,
            "{amount} of {unit} is judged {judged:?} and written {written:?}"
        );
        ensure!(
            group.is_empty() == judged.is_ok()
                && (group.is_empty()
                    || broken_group(judged.as_ref().err(), "E-1", Some(json!(group)))),
            "the preflight names the broken group `{group}`; it answered {judged:?}"
        );
    }
    // The judge reads a candidate by group: -1 of u2 breaks u2, +9 of u1 holds.
    l.declare_json(fedu()).await?;
    for (unit, amount, breaks) in [("u2", -1, true), ("u1", 9, false)] {
        let head = store.head().await.must("reading the head")?;
        let fields = json!({"id": "F-9", "entry": "E-1", "unit": unit, "amount": amount});
        let judge = Judge {
            subject: Subject::Candidates(vec![source_record("fedu", "F-9", fields)]),
            rules: Rules::Declared { names: None },
            at: Default::default(),
            declared_as: None,
        };
        let said = format!("{:?}", l.cat.judge(&l.own, &"fedu".into(), judge).await);
        ensure!(
            said.contains("SetRuleBroken") == breaks,
            "{amount} of {unit} is judged broken: {breaks}; it answered {said}"
        );
        ensure!(
            !breaks || said.contains(unit),
            "the judge names the group {unit}: {said}"
        );
        head_unmoved(store.as_ref(), head, "a judge").await?;
    }
    // A set rule with `each` added to a type that holds records.
    let rules = json!([
        {"name": "legs", "over": "entry", "each": "unit", "holds": "sum(amount) >= 0"},
        {"name": "cap", "over": "entry", "each": "unit", "holds": "count() <= 9"}]);
    let d: Declaration = serde_json::from_value(posting(rules)).doing("reading the declaration")?;
    let dry = l.cat.apply_dry_run(&l.own, vec![d.clone()]).await;
    let real = l.cat.apply(&l.own, vec![d]).await;
    ensure!(
        needs_migrate(&dry) && needs_migrate(&real),
        "the dry run and the apply both refuse `constraint_needs_migrate`; they answered {dry:?} and {real:?}"
    );
    Ok(())
}

fn fedu() -> Value {
    json!({"declare": "type", "name": "fedu", "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}, "authority": "source"},
        {"name": "entry", "type": {"kind": "reference", "target": "entry"}, "authority": "source"},
        {"name": "unit", "type": {"kind": "text"}, "authority": "source"},
        {"name": "amount", "type": {"kind": "number"}, "authority": "source"}],
        "constraints": [{"name": "legs", "over": "entry", "each": "unit",
            "holds": "sum(amount) >= 5", "at_ingest": "refuse"}]})
}

async fn a_take_back_reports_the_groups_it_leaves_broken(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(entry()).await?;
    l.declare_json(fedu()).await?;
    l.upsert("entry", "E-1", json!({"total": 0})).await?;
    let line = |key: &str, unit: &str, amount: i32| {
        let fields = json!({"id": key, "entry": "E-1", "unit": unit, "amount": amount});
        let mut r = source_record("fedu", key, fields);
        r.delivery = Some(key.into());
        r
    };
    // Together the two lines of u2 reach 5; the one of u1 holds alone.
    feed_all(&l, vec![line("F-1", "u1", 5)])
        .await
        .doing("feeding u1")?;
    feed_all(&l, vec![line("F-2", "u2", 3), line("F-3", "u2", 2)])
        .await
        .doing("feeding u2")?;
    let what = "taking a delivery back, which is not refused for the group it leaves broken";
    let taken = take_back(&store, "F-3", what).await?;
    let named: Vec<_> = taken
        .breaches
        .iter()
        .filter(|b| {
            b.constraint.as_str() == "legs" && b.sample_keys == vec![RecordKey::from("E-1")]
        })
        .flat_map(|b| b.groups.clone())
        .collect();
    ensure!(
        named == vec![json!("u2")],
        "the take-back report lists `legs` at E-1 with the group u2; it listed {:?}",
        taken.breaches
    );
    Ok(())
}

async fn an_erased_each_moves_its_member_to_the_null_group(store: Store) -> Held {
    let l = per_unit_lake(&store, "sum(amount) >= 0").await?;
    post(&l, "P-1", legs(json!("u1"), 5)).await.must("+5")?;
    post(&l, "P-2", legs(json!("u1"), -3)).await.must("-3")?;
    let erased = store
        .erase_values(&record("posting", "P-2", Some("unit")), false, None, false)
        .await
        .must("erasing a unit, which is not refused for the group it leaves broken")?;
    let named: Vec<_> = erased
        .breaches
        .iter()
        .filter(|b| b.constraint.as_str() == "legs")
        .flat_map(|b| b.groups.clone())
        .collect();
    ensure!(
        named == vec![Value::Null],
        "P-2 is in the null group at -3, which the erase report names; it listed {:?}",
        erased.breaches
    );
    let a = post(&l, "P-3", legs(json!("u1"), 1)).await;
    ensure!(
        broken_group(a.as_ref().err(), "E-1", Some(Value::Null)),
        "a later write into E-1 is refused for the null group; it answered {a:?}"
    );
    Ok(())
}

async fn a_set_rule_orders_a_text_field_as_text(store: Store) -> Held {
    let l = ledger(&store, "max(memo) = '9'").await?;
    for (k, m) in [("L-1", "9"), ("L-2", "10")] {
        let a = set(
            &l,
            "line",
            k,
            json!({"entry": "E-1", "amount": 1, "memo": m}),
        )
        .await;
        ensure!(
            a.is_ok(),
            "the greatest of the texts `10`, `9` is `9`: {a:?}"
        );
    }
    Ok(())
}
