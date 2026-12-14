//! A set rule: a constraint read over the records that name a parent
//! (record 124), declared and added by a migration.
//!
//! A constraint whose `over` names a reference field of its type holds
//! once per parent, over the set of the type's records naming it. The
//! members are read only in an aggregate (`count`, `sum`, `min`, `max`,
//! `avg`, `first`, `last`); outside one the rule reads literals and the
//! parent's stored fields, one step through `over`. Adding a set rule to
//! a type that holds records is a migration whose walk judges every
//! parent that has members. Judging at the write is in `set_rules_units`.

use lakelands_api::error::Beyond;
use lakelands_api::write::{Migration, MigrationReport};

use super::constraints::{case_of, try_declare, type_of};
use crate::conformance::fixture::{Answer, head_unmoved, reason};
use crate::conformance::prelude::*;

check! { SET_RULE_READS_MEMBERS_IN_AN_AGGREGATE = a_set_rule_reads_its_members_only_in_an_aggregate, "124: a member's field read outside an aggregate in a set rule is refused at the declaration `constraint_reads_beyond`, naming the field (`member_outside_aggregate`)" }
check! { SET_RULE_OVER_NOT_A_REFERENCE = a_set_rule_over_what_is_no_reference_is_refused, "124: a set rule whose `over` names a field that is no reference of its type, or none at all, is refused `constraint_reads_beyond`, naming the field (`over_not_reference`)" }
check! { SET_RULE_OVER_BORROWED = a_set_rule_over_a_borrowed_type_is_refused, "124 and 123: a set rule over a reference to a borrowed type is refused `constraint_reads_beyond`, naming the field (`over_borrowed`): the parent's fields are another lake's" }
check! { SET_RULE_ONE_STEP = a_set_rule_reads_the_parent_one_step_only, "124: a set rule that reads a field of the parent's parent is refused `constraint_reads_beyond` (`beyond_one_step`)" }
check! { SET_RULE_NOT_COMPUTED_AT_READ = a_set_rule_does_not_read_a_field_computed_at_the_read, "124: a set rule that reads a parent's field computed at the read is refused `constraint_reads_beyond`, naming the field (`computed_at_read`)" }
check! { SET_RULE_NOT_ONE_RECORDS_WRITE = a_set_rule_does_not_read_one_records_write, "124: a set rule that reads what one record's write changed (`changed`, `previous`) or the clock is refused `constraint_reads_beyond` (`one_records_write`)" }
check! { SET_RULE_NO_SET_PASSES = a_set_rule_no_set_can_pass_is_refused, "124: a set rule no set can pass, `count() < 0` or `0 > count()`, is refused `constraint_reads_beyond` (`no_set_passes`)" }
check! { SET_RULE_COUNT_AT_LEAST_TWO = count_at_least_two_is_declared, "124: `count() >= 2`, a sum equal to the parent's field and a bound with a count are declared as set rules: a rule that only some sets can pass is a rule" }
check! { SET_RULE_AGGREGATE_STAYS_HERE = an_aggregate_without_over_stays_aggregate_here, "124: an aggregate in a constraint with no `over` is refused `aggregate_here`: a record has no set to aggregate" }
check! { SET_RULE_NEEDS_MIGRATE = a_set_rule_needs_migrate, "124: a set rule added by `declare` to a type that holds records is refused `constraint_needs_migrate`, and the same rule on a type with none is declared; declared again as it is, it is no change" }
check! { SET_RULE_MIGRATION_NAMES_PARENT = a_migration_leaving_a_set_broken_names_its_parent, "124: the preflight of a migration adding a set rule lists it under `breaches` with the keys of the parents whose sets break it, not the members' and not a value, and is not lossless; its apply is refused as a migration, appending nothing" }
check! { SET_RULE_MIGRATION_APPLIES = a_migration_whose_sets_hold_applies, "124: a migration adding a set rule judges every parent that has members and no other: one whose sets hold is lossless and applies, a parent with no member is not judged, and the rule judges the writes after it" }
check! { SET_RULE_OVER_CHANGED_IS_NEW = changing_over_declares_a_new_rule, "124: a rule of the same name over another field is a new rule: refused `constraint_needs_migrate` by `declare` on a type that holds records, and walked by the migration over the new sets" }
check! { SET_RULE_PARENT_IN_AGGREGATE = a_set_rule_reads_the_parent_inside_an_aggregate, "124: inside an aggregate of a set rule a path one step through `over` reads the parent's stored field, as outside one: a rule comparing each member with it accepts the set that keeps it and refuses the one that breaks it (lakelands#2032)" }
check! { SET_RULE_PARENT_IN_AGGREGATE_RIGHTS = a_parent_field_read_inside_an_aggregate_needs_the_right_to_read_it, "124: a writer kept from a parent's field that a set rule reads inside an aggregate is not granted a unit it judges, whether the set holds or not (lakelands#2032)" }
check! { SET_RULE_EACH_REFUSED = the_each_of_a_set_rule_is_refused_where_it_cannot_group, "127: `each` without `over`, naming no field or a computed one, of a kind with no string form (json), equal to `over`, and a rule no group can pass (`count() < 1`) are each refused `constraint_reads_beyond`; `count() >= 2` is declared" }
check! { SET_RULE_EACH_MIGRATION = a_migration_changing_each_walks_every_group, "127: adding `each` to a set rule on a type that holds records is a migration whose walk judges every group: one that breaks lists the parent under `breaches` and the apply is refused, and the rule that holds applies; `declare` alone refuses it `constraint_needs_migrate`" }

/// `entry`: a `total`, a field computed at the read and a reference to
/// another `entry`.
pub(super) fn entry() -> Value {
    json!({"declare": "type", "name": "entry", "fields": [
        {"name": "total", "type": {"kind": "number"}},
        {"name": "late", "type": {"kind": "number"}, "authority": "derived",
         "derived": "total", "depends_on": ["total"], "computed_at": "read"},
        {"name": "up", "type": {"kind": "reference", "target": "entry"}}]})
}

/// `line`: two references to `entry`, an `amount` and a `memo`, with
/// `constraints`.
pub(super) fn line(constraints: Value) -> Value {
    json!({"declare": "type", "name": "line", "fields": [
        {"name": "entry", "type": {"kind": "reference", "target": "entry"}},
        {"name": "other", "type": {"kind": "reference", "target": "entry"}},
        {"name": "amount", "type": {"kind": "number"}},
        {"name": "memo", "type": {"kind": "text"}}],
        "constraints": constraints})
}

/// The rule `lines_sum`: a parent's lines sum to its `total`.
pub(super) fn lines_sum() -> Value {
    json!([{"name": "lines_sum", "over": "entry", "holds": "sum(amount) = entry.total"}])
}

/// A lake holding `entry`.
async fn with_entry(store: &Store) -> Result<Lake, Failure> {
    let l = Lake::of(store.as_ref());
    l.declare_json(entry()).await?;
    Ok(l)
}

/// Each of `rules` (`over`, `holds`) declared on `line` is refused
/// `constraint_reads_beyond` for the `Beyond` beside it.
async fn refused_beyond(l: &Lake, rules: Vec<(&str, &str, Beyond)>) -> Held {
    for (over, holds, beyond) in rules {
        let rule = json!([{"name": "r", "over": over, "holds": holds}]);
        let a = try_declare(l, line(rule)).await?;
        ensure!(
            matches!(invalid_case(&a), Some(Case::ConstraintReadsBeyond { reads, .. })
                if **reads == beyond),
            "`{holds}` over `{over}` must be refused as reading {beyond:?}; it answered {a:?}"
        );
    }
    Ok(())
}

/// `json`, a type declaration, under another `name`.
fn named(mut json: Value, name: &str) -> Value {
    json["name"] = json!(name);
    json
}

/// Whether `a` is refused `constraint_needs_migrate`.
pub(super) fn needs_migrate(a: &impl Answer) -> bool {
    matches!(invalid_case(a), Some(Case::ConstraintNeedsMigrate { .. }))
}

/// The report of a migration of `line` to `json`.
async fn preview(l: &Lake, json: Value) -> Result<MigrationReport, Failure> {
    Ok(l.cat
        .migrate(&l.own, to(json)?)
        .await
        .doing("previewing")?
        .data)
}

/// The apply of `m`, as `report` says.
async fn applied(l: &Lake, m: Migration, report: &MigrationReport) -> lakelands_api::Result<()> {
    let applied = l.cat.migrate_apply(&l.own, m, &report.report_id);
    applied.await.map(drop)
}

fn field_of(name: &str) -> lakelands_api::FieldName {
    name.into()
}

async fn a_set_rule_reads_its_members_only_in_an_aggregate(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let beyond = Beyond::MemberOutsideAggregate {
        field: field_of("amount"),
    };
    refused_beyond(&l, vec![("entry", "amount > 0", beyond)]).await
}

async fn a_set_rule_over_what_is_no_reference_is_refused(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let not = |f: &str| Beyond::OverNotReference { field: field_of(f) };
    let rules = vec![
        ("nope", "count() > 0", not("nope")),
        ("memo", "count() > 0", not("memo")),
    ];
    refused_beyond(&l, rules).await
}

async fn a_set_rule_over_a_borrowed_type_is_refused(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let borrow = json!({"declare": "borrow", "name": "partner", "lender": "north",
        "key": [{"name": "id", "kind": "text"}]});
    l.declare_json(borrow).await?;
    let rule = json!([{"name": "r", "over": "partner", "holds": "count() > 0"}]);
    let d = json!({"declare": "type", "name": "invoice", "fields": [
        {"name": "partner", "type": {"kind": "reference", "target": "partner"}}],
        "constraints": rule});
    let a = try_declare(&l, d).await?;
    let want = Beyond::OverBorrowed {
        field: field_of("partner"),
    };
    ensure!(
        matches!(invalid_case(&a), Some(Case::ConstraintReadsBeyond { reads, .. }) if **reads == want),
        "a set rule over a reference to a borrowed type must be refused as {want:?}; it answered {a:?}"
    );
    Ok(())
}

async fn a_set_rule_reads_the_parent_one_step_only(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let rules = vec![(
        "entry",
        "sum(amount) = entry.up.total",
        Beyond::BeyondOneStep,
    )];
    refused_beyond(&l, rules).await
}

async fn a_set_rule_does_not_read_a_field_computed_at_the_read(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let late = Beyond::ComputedAtRead {
        field: field_of("late"),
    };
    refused_beyond(&l, vec![("entry", "sum(amount) = entry.late", late)]).await
}

async fn a_set_rule_does_not_read_one_records_write(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let one = || Beyond::OneRecordsWrite;
    let rules = vec![
        ("entry", "sum(amount) = changed(amount)", one()),
        ("entry", "sum(previous(amount)) = 0", one()),
        ("entry", "count() > 0 and now() > now()", one()),
    ];
    refused_beyond(&l, rules).await
}

async fn a_set_rule_no_set_can_pass_is_refused(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let none = || Beyond::NoSetPasses;
    let rules = vec![
        ("entry", "count() < 0", none()),
        ("entry", "0 > count()", none()),
    ];
    refused_beyond(&l, rules).await
}

async fn count_at_least_two_is_declared(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let rule = |holds: &str| json!([{"name": "r", "over": "entry", "holds": holds}]);
    let rules = [
        "count() >= 2",
        "sum(amount) = entry.total",
        "max(amount) <= 100 and count() > 0",
    ];
    for (i, holds) in rules.into_iter().enumerate() {
        let d = named(line(rule(holds)), &format!("line{i}"));
        let a = try_declare(&l, d).await?;
        ensure!(
            a.is_ok(),
            "the set rule `{holds}` is declared; it answered {a:?}"
        );
    }
    Ok(())
}

async fn an_aggregate_without_over_stays_aggregate_here(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let d = line(json!([{"name": "r", "holds": "count() > 0"}]));
    let a = try_declare(&l, d).await?;
    ensure!(
        matches!(invalid_case(&a), Some(Case::AggregateHere { .. })),
        "an aggregate with no `over` is refused `aggregate_here`; it answered {a:?}"
    );
    Ok(())
}

/// Two entries and `line` under no rule: `E-1` of `total` 10 and `E-2` of
/// 5, a line of `amount` 10 on `E-1` and one of `amount` `second` on
/// `E-2`.
async fn bare_lines(store: &Store, second: u32) -> Result<Lake, Failure> {
    let l = with_entry(store).await?;
    l.declare_json(line(json!([]))).await?;
    l.upsert("entry", "E-1", json!({"total": 10})).await?;
    l.upsert("entry", "E-2", json!({"total": 5})).await?;
    l.upsert("line", "L-1", json!({"entry": "E-1", "amount": 10}))
        .await?;
    l.upsert("line", "L-2", json!({"entry": "E-2", "amount": second}))
        .await?;
    Ok(l)
}

async fn a_set_rule_needs_migrate(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let fresh = || named(line(lines_sum()), "audit");
    let a = try_declare(&l, fresh()).await?;
    ensure!(
        a.is_ok(),
        "the rule on a type with no record is declared; it answered {a:?}"
    );
    let again = try_declare(&l, fresh()).await?;
    ensure!(
        again.is_ok(),
        "the rule declared again as it is is no change; it answered {again:?}"
    );
    l.declare_json(line(json!([]))).await?;
    l.upsert("entry", "E-1", json!({"total": 0})).await?;
    l.upsert("line", "L-1", json!({"entry": "E-1", "amount": 1}))
        .await?;
    let added = try_declare(&l, line(lines_sum())).await?;
    ensure!(
        needs_migrate(&added),
        "a set rule added by `declare` to a type that holds records is refused \
         `constraint_needs_migrate`; it answered {added:?}"
    );
    Ok(())
}

fn to(json: Value) -> Result<Migration, Failure> {
    type_of(json).map(Migration::to)
}

async fn a_migration_leaving_a_set_broken_names_its_parent(store: Store) -> Held {
    let l = bare_lines(&store, 30).await?;
    let report = preview(&l, line(lines_sum())).await?;
    let rows: Vec<_> = report
        .breaches
        .iter()
        .map(|b| (b.constraint.to_string(), b.records, b.sample_keys.clone()))
        .collect();
    ensure!(
        rows == vec![("lines_sum".to_string(), 1, vec![RecordKey::from("E-2")])],
        "the preflight lists `lines_sum` with the one parent E-2; it listed {rows:?}"
    );
    ensure!(
        !report.lossless,
        "a migration leaving a set broken is not lossless"
    );
    let head = store.head().await.must("reading the head")?;
    let a = applied(&l, to(line(lines_sum()))?, &report).await;
    a.must_fail("applying a migration that leaves a set broken")?;
    head_unmoved(store.as_ref(), head, "a refused apply").await?;
    Ok(())
}

async fn a_migration_whose_sets_hold_applies(store: Store) -> Held {
    let l = bare_lines(&store, 5).await?;
    l.upsert("entry", "E-3", json!({"total": 99})).await?;
    let report = preview(&l, line(lines_sum())).await?;
    ensure!(
        report.breaches.is_empty(),
        "no set breaks the rule; it listed {:?}",
        report.breaches
    );
    ensure!(report.lossless, "a migration whose sets hold is lossless");
    let a = applied(&l, to(line(lines_sum()))?, &report).await;
    ensure!(a.is_ok(), "the apply is accepted; it answered {a:?}");
    let fields = json!({"entry": "E-1", "amount": 1});
    let w = try_upsert(l.cat.as_ref(), &l.own, "line", "L-3", fields).await;
    ensure!(
        matches!(case_of(&w), Some(Case::SetRuleBroken { .. })),
        "the rule judges the writes after the migration; it answered {w:?}"
    );
    Ok(())
}

async fn changing_over_declares_a_new_rule(store: Store) -> Held {
    let l = bare_lines(&store, 5).await?;
    let by = |over: &str| json!([{"name": "same", "over": over, "holds": "count() >= 0"}]);
    let r = preview(&l, line(by("entry"))).await?;
    applied(&l, to(line(by("entry")))?, &r)
        .await
        .doing("applying")?;
    let same = try_declare(&l, line(by("entry"))).await?;
    ensure!(
        same.is_ok(),
        "the rule declared again as it is is no change; it answered {same:?}"
    );
    let moved = try_declare(&l, line(by("other"))).await?;
    ensure!(
        needs_migrate(&moved),
        "the same name over another field is a new rule, refused `constraint_needs_migrate`; it answered {moved:?}"
    );
    Ok(())
}

/// A `party` of a `provider` and a `counter`, and a `leg` of a party under
/// `holds`, a `provider` and an `amount`; `n` suffixes both type names, so
/// one store takes several rules.
async fn parties(store: &Store, holds: &str, n: usize) -> Result<Lake, Failure> {
    let l = Lake::of(store.as_ref());
    l.declare_json(
        json!({"declare": "type", "name": format!("party{n}"), "fields": [
        {"name": "provider", "type": {"kind": "text"}},
        {"name": "counter", "type": {"kind": "text"}}]}),
    )
    .await?;
    l.declare_json(
        json!({"declare": "type", "name": format!("leg{n}"), "fields": [
        {"name": "party", "type": {"kind": "reference", "target": format!("party{n}")}},
        {"name": "provider", "type": {"kind": "text"}},
        {"name": "amount", "type": {"kind": "number"}}],
        "constraints": [{"name": "within", "over": "party", "holds": holds}]}),
    )
    .await?;
    l.upsert(
        &format!("party{n}"),
        "P-1",
        json!({"provider": "a", "counter": "b"}),
    )
    .await?;
    Ok(l)
}

async fn leg(l: &Lake, n: usize, key: &str, provider: &str) -> lakelands_api::Result<Outcome> {
    let fields = json!({"party": "P-1", "provider": provider, "amount": 1});
    try_upsert(l.cat.as_ref(), &l.own, &format!("leg{n}"), key, fields).await
}

const PARENT_IN_AGGREGATE: [&str; 2] = [
    "sum(if(provider = party.provider or provider = party.counter, 0, 1)) = 0",
    "count(party.provider) = count()",
];

async fn a_set_rule_reads_the_parent_inside_an_aggregate(store: Store) -> Held {
    for (n, holds) in PARENT_IN_AGGREGATE.into_iter().enumerate() {
        let l = parties(&store, holds, n).await?;
        let kept = leg(&l, n, "G-1", "a").await;
        ensure!(
            kept.is_ok(),
            "`{holds}`: a leg on the parent's provider keeps the rule; it answered {kept:?}"
        );
        let kept = leg(&l, n, "G-2", "b").await;
        ensure!(
            kept.is_ok(),
            "`{holds}`: a leg on the parent's counter keeps the rule; it answered {kept:?}"
        );
        // What breaks it: a third provider, or a parent with no provider.
        l.upsert(&format!("party{n}"), "P-2", json!({"counter": "b"}))
            .await?;
        let (party, provider) = if holds.starts_with("sum") {
            ("P-1", "c")
        } else {
            ("P-2", "a")
        };
        let fields = json!({"party": party, "provider": provider, "amount": 1});
        let broken = try_upsert(l.cat.as_ref(), &l.own, &format!("leg{n}"), "G-3", fields).await;
        ensure!(
            matches!(case_of(&broken), Some(Case::SetRuleBroken { .. })),
            "`{holds}`: a leg of `{party}` on `{provider}` breaks the rule; it answered {broken:?}"
        );
    }
    Ok(())
}

async fn a_parent_field_read_inside_an_aggregate_needs_the_right_to_read_it(store: Store) -> Held {
    let l = parties(&store, PARENT_IN_AGGREGATE[0], 0).await?;
    let who = super::only::holder(
        store.as_ref(),
        "clerk",
        json!({"default": "write", "types": {"party0": {"fields": {"provider": "none"}}}}),
    );
    for (key, provider) in [("G-1", "a"), ("G-2", "c")] {
        let fields = json!({"party": "P-1", "provider": provider, "amount": 1});
        let a = try_upsert(l.cat.as_ref(), &who, "leg0", key, fields).await;
        ensure!(
            matches!(reason(&a), Some(Refusal::NotGranted)),
            "a clerk kept from `party.provider` is not granted a leg on `{provider}`, which the rule reads it for; it answered {a:?}"
        );
    }
    let a = leg(&l, 0, "G-3", "a").await;
    ensure!(
        a.is_ok(),
        "the owner reads it, so the set is judged; it answered {a:?}"
    );
    Ok(())
}

/// `posting`: a reference to `entry`, a `unit`, an `amount`, a field
/// computed at the read and a json `blob`, with `constraints`.
pub(super) fn posting(constraints: Value) -> Value {
    json!({"declare": "type", "name": "posting", "fields": [
        {"name": "entry", "type": {"kind": "reference", "target": "entry"}},
        {"name": "unit", "type": {"kind": "text"}},
        {"name": "amount", "type": {"kind": "number"}},
        {"name": "blob", "type": {"kind": "json"}},
        {"name": "late", "type": {"kind": "number"}, "authority": "derived",
         "derived": "amount", "depends_on": ["amount"], "computed_at": "read"}],
        "constraints": constraints})
}

pub(super) fn per_unit(over: Option<&str>, each: &str, holds: &str) -> Value {
    let mut rule = json!({"name": "r", "each": each, "holds": holds});
    if let Some(over) = over {
        rule["over"] = json!(over);
    }
    json!([rule])
}

async fn the_each_of_a_set_rule_is_refused_where_it_cannot_group(store: Store) -> Held {
    let l = with_entry(&store).await?;
    let sum = "sum(amount) = 0";
    let cases = [
        (None, "unit", sum, Beyond::EachWithoutOver),
        (
            Some("entry"),
            "nope",
            sum,
            Beyond::EachNotField {
                field: field_of("nope"),
            },
        ),
        (
            Some("entry"),
            "late",
            sum,
            Beyond::ComputedAtRead {
                field: field_of("late"),
            },
        ),
        (
            Some("entry"),
            "blob",
            sum,
            Beyond::EachNoStringForm {
                field: field_of("blob"),
            },
        ),
        (
            Some("entry"),
            "entry",
            sum,
            Beyond::EachIsOver {
                field: field_of("entry"),
            },
        ),
        (Some("entry"), "unit", "count() < 1", Beyond::NoSetPasses),
    ];
    for (over, each, holds, beyond) in cases {
        let a = try_declare(&l, posting(per_unit(over, each, holds))).await?;
        ensure!(
            matches!(invalid_case(&a), Some(Case::ConstraintReadsBeyond { reads, .. })
                if **reads == beyond),
            "`{holds}` over {over:?} each `{each}` must be refused as {beyond:?}; it answered {a:?}"
        );
    }
    let ok = per_unit(Some("entry"), "unit", "count() >= 2");
    let a = try_declare(&l, posting(ok)).await?;
    ensure!(
        a.is_ok(),
        "`count() >= 2` under `each` is declared; it answered {a:?}"
    );
    Ok(())
}

async fn a_migration_changing_each_walks_every_group(store: Store) -> Held {
    let l = with_entry(&store).await?;
    l.declare_json(posting(per_unit(Some("entry"), "unit", "count() >= 0")))
        .await?;
    for e in ["E-1", "E-2"] {
        l.upsert("entry", e, json!({"total": 0})).await?;
    }
    for (k, e, u, n) in [
        ("P-1", "E-1", "u1", 5),
        ("P-2", "E-1", "u2", -5),
        ("P-3", "E-2", "u1", 1),
        ("P-4", "E-2", "u1", -1),
    ] {
        l.upsert("posting", k, json!({"entry": e, "unit": u, "amount": n}))
            .await?;
    }
    let whole = |each: Option<&str>| {
        let mut r = json!([{"name": "zero", "over": "entry", "holds": "sum(amount) = 0"}]);
        if let Some(each) = each {
            r[0]["each"] = json!(each);
        }
        posting(r)
    };
    let a = try_declare(&l, whole(None)).await?;
    ensure!(
        needs_migrate(&a),
        "a set rule added by `declare` to a type that holds records needs a migration; it answered {a:?}"
    );
    let r = preview(&l, whole(None)).await?;
    ensure!(
        r.breaches.is_empty(),
        "each entry sums to zero over all units; it listed {:?}",
        r.breaches
    );
    applied(&l, to(whole(None))?, &r)
        .await
        .doing("applying the rule without `each`")?;
    // `each` added: E-1 breaks in `u1` and in `u2`, E-2 holds.
    let a = try_declare(&l, whole(Some("unit"))).await?;
    ensure!(
        needs_migrate(&a),
        "`each` added by `declare` needs a migration; it answered {a:?}"
    );
    let r = preview(&l, whole(Some("unit"))).await?;
    let rows: Vec<_> = r
        .breaches
        .iter()
        .map(|b| (b.constraint.to_string(), b.records, b.sample_keys.clone()))
        .collect();
    ensure!(
        rows == vec![("zero".to_string(), 1, vec![RecordKey::from("E-1")])],
        "the walk lists `zero` with the one parent E-1; it listed {rows:?}"
    );
    ensure!(
        r.breaches[0].groups == vec![json!("u1")],
        "the walk names the first broken group of E-1, `u1`; it listed {:?}",
        r.breaches[0].groups
    );
    let head = store.head().await.must("reading the head")?;
    let a = applied(&l, to(whole(Some("unit")))?, &r).await;
    ensure!(
        matches!(reason(&a), Some(Refusal::Migration { report: m }) if m.breaches.len() == 1),
        "applying `each` over a broken group is refused; it answered {a:?}"
    );
    head_unmoved(store.as_ref(), head, "a refused apply").await?;
    // The group that holds: move P-2 to `u1`, and the same migration applies.
    l.upsert("posting", "P-2", json!({"unit": "u1"})).await?;
    let r = preview(&l, whole(Some("unit"))).await?;
    ensure!(
        r.breaches.is_empty(),
        "every group holds now; it listed {:?}",
        r.breaches
    );
    applied(&l, to(whole(Some("unit")))?, &r)
        .await
        .doing("applying `each` over groups that hold")?;
    Ok(())
}
