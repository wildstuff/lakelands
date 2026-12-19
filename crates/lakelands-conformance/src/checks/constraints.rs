//! A type's constraints hold at every write door (lakelands#1119).
//!
//! A constraint is a condition over a record's own fields that every write
//! moving a field it reads must leave true: an `upsert`, a verb's write,
//! and `ingest`, which may admit what its source sends instead. One who
//! does not read every field a constraint reads is not granted a write the
//! constraint judges, whatever the values. A constraint is put on a type
//! that holds records by a migration, whose preflight lists the records
//! that would break it.

use lakelands_api::describe::TypeDescription;
use lakelands_api::error::Beyond;
use lakelands_api::ontology::AtIngest;
use lakelands_api::principal::WriteContext;
use lakelands_api::write::{Declaration, Outcome, ProposedWrite};

use super::guard_in_force::broke as broken;
use super::only::holder;
use crate::fixture::{ingest, restrict, reviewer, source_record};
use crate::prelude::*;

check!(
    CONSTRAINT_HELD_AT_EVERY_DOOR = a_constraint_holds_at_every_write_door,
    "lakelands#1119: a type's constraint is judged at `upsert`, at a verb's write, at a reaction's write and at `ingest` on the record as written, with `previous` as it was before; a write that would break it is refused `constraint_broken`, naming the constraint, the type and the key and no value, and appends nothing; a write that leaves the fields it reads as they were is not judged, so a record that breaks a constraint `ingest` admitted takes other writes and only a fix of its own; a constraint that refuses at ingest refuses the record there"
);

check!(
    CONSTRAINT_JUDGED_THROUGH_WHAT_MOVES = a_write_is_judged_by_the_fields_it_moves,
    "lakelands#1119: a write is judged by a constraint when it moves a field the constraint reads through a derived field, a field an `expr` function computes at the write, or a field the fold clears when its inputs change, as when it sends the field itself"
);

check!(
    CONSTRAINT_TOLD_AT_ACCEPT = a_reviewer_who_reads_a_constraint_is_told_it_at_accept,
    "lakelands#1119 and 013: a proposal that held when it was proposed and breaks a constraint when it is accepted is refused `constraint_broken` to a reviewer who reads every field the constraint reads, and `write_changed_since_proposed` to one who does not"
);

check!(
    CONSTRAINT_HELD_ON_EVERY_WALK = a_walk_of_the_lake_leaves_no_record_breaking_a_constraint,
    "lakelands#1119: a declaration that computes a type's records again, a value type's migration that renames what they hold, and a re-key that rewrites what other types' records hold of a moved key each judge the records as they would leave them, against each constraint that refuses, where a field it reads moved; one that would leave a record breaking it is refused `constraint_left_broken`, naming the constraint, the type and the count, appending nothing, and to an author who does not read every field it reads `not_granted`, naming nothing, or `field_read_elsewhere` on a field it computes again that the constraint reads (lakelands#1124); a migration's preflight lists in `breaches` the records as it computes them again and as its re-key rewrites their references"
);

check!(
    CONSTRAINT_WALK_GRANTED_BY_FIELDS = a_walk_is_granted_by_the_fields_it_may_move,
    "lakelands#1119: an author who does not read every field a constraint that refuses reads is not granted a walk that may move one of them, a function declared again that computes it or a value type's renames in a field that feeds it, decided before any record is read: the answer is the same whether a record would break it or not"
);

check!(
    CONSTRAINT_NAME_UNTOLD = a_constraint_named_like_one_its_author_is_not_told_is_not_granted,
    "lakelands#1119 and 027: a declaration or a migration whose constraint bears the name of one its author is not told is not granted, naming nothing, as a name a hidden field holds; under a free name it is answered as to any author"
);

check!(
    UNIQUE_UNTOLD = a_uniqueness_over_a_field_its_author_may_not_read_is_not_told_to_it,
    "lakelands#2204 and 133: a uniqueness over a field its author may not read is treated as a constraint over one is: a migration that leaves it out leaves it standing, one under its name is not granted, the field it names stands as it is, and the preview's report does not name it"
);

check!(
    UNIQUE_DESCRIBED = a_description_tells_the_unique_sets_its_reader_reads_whole,
    "lakelands#2240 and 133: `describe_type` tells a type's unique sets to one who reads every field a set names; a set with a field its reader may not read is left out whole, never cut"
);

check!(
    UNIQUE_BY_CANONICAL_FORM = a_numeric_uniqueness_is_held_by_canonical_form_without_a_scan,
    "lakelands#2254 and 133: a uniqueness over a decimal or a number refuses a value that is the same number written otherwise (`1.0` when `1` is held, `1.00` when `1.0` is held, `1e0` for a number), and a bulk ingest into one reads rows by the index and never scans the type per write"
);

check!(
    CONSTRAINT_NOT_GRANTED_UNREAD =
        a_writer_kept_from_what_a_constraint_reads_is_not_granted_what_it_judges,
    "lakelands#1119 and 006: a writer that does not read every field a constraint reads is refused `not_granted` for a write the constraint judges, one that creates the record or sends a field it reads, whether it would hold or not, so the answer tells nothing of the field it may not read; its writes to other fields are judged as before"
);

check!(
    CONSTRAINT_READS_ITS_RECORD_ALONE =
        a_constraint_reads_its_record_alone_and_is_added_by_a_migration,
    "lakelands#1119: a constraint names itself once and reads its record alone, its own fields as stored or computed at the write, `previous` and `changed`; a path, `exists`, a setting or a field computed at the read is refused at the declaration, naming the constraint; a type that holds a constraint is declared again with it removed, restated in other words, described otherwise or moved to admit at ingest, and one added, changed or moved to refuse is refused naming `migrate`; `describe_type` tells a constraint to one who reads every field it reads"
);

check!(
    CONSTRAINT_BROKEN_IN_THE_PREFLIGHT =
        a_migration_lists_the_records_its_constraints_would_find_broken,
    "lakelands#1119: a migration whose `to` declares a constraint lists in its preflight, per constraint, the live records it would leave breaking it, as converted, with the first keys its reader is answered; one that refuses makes the migration lossy and its apply is refused, one that admits is listed and applies; one who does not read every field a constraint reads, kept from one or masked, is not told its entry nor the constraint in `restated`, and no record is counted against it for them; a migration that may move a field such a constraint that refuses reads, converted, filled, renamed, added or computed again, is not granted to them, or refused `field_read_elsewhere` on a field it fills or computes again (lakelands#1124), decided before any record is read, so the answer is the same whatever the records hold; the constraint, which its declaration or migration leaves out, stands as declared"
);

/// A type of invoices: `paid` never beyond `amount`, and a closed one
/// stays closed. `authority` is its fields' but `note`'s, which is
/// authored.
fn invoice(name: &str, authority: &str, at_ingest: &str) -> Value {
    let field =
        |n: &str, kind: &str| json!({"name": n, "type": {"kind": kind}, "authority": authority});
    json!({"declare": "type", "name": name, "key": ["no"],
        "fields": [field("no", "text"), field("amount", "number"), field("paid", "number"),
                   field("status", "text"), {"name": "note", "type": {"kind": "text"}}],
        "constraints": [
            {"name": "never_overpaid", "holds": "paid <= amount", "at_ingest": at_ingest},
            {"name": "closed_stays",
             "holds": "not (previous(status) = 'closed') or status = 'closed'"}]})
}

/// The type a declaration's JSON describes, its `declare` tag dropped.
pub(super) fn type_of(mut json: Value) -> Result<TypeDecl, Failure> {
    json.as_object_mut().map(|o| o.remove("declare"));
    serde_json::from_value(json).doing("the check's type does not read")
}

/// The declaration `json` describes, its answer as it came if it is an
/// outcome or a refusal.
pub(super) async fn try_declare(
    l: &Lake,
    json: Value,
) -> Result<lakelands_api::Result<Outcome>, Failure> {
    let d: Declaration =
        serde_json::from_value(json).doing("the check's declaration does not read")?;
    let a = l.cat.declare(&l.own, d).await;
    match &a {
        Err(e) if reason(&a).is_none() => Err(Failure::new(format!("declaring failed: {e}"))),
        _ => Ok(a),
    }
}

async fn a_constraint_holds_at_every_write_door(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(invoice("invoice", "authored", "refuse"))
        .await?;
    l.declare_as(
        write_verb("pay", "invoice", "paid", "paid + 100"),
        "declaring `pay`",
    )
    .await?;
    l.upsert(
        "invoice",
        "I-1",
        json!({"no": "I-1", "amount": 100, "paid": 50}),
    )
    .await?;
    let head = store.head().await.must("reading the head")?;
    let cat = l.cat.as_ref();
    let over = try_upsert(
        cat,
        &l.own,
        "invoice",
        "I-2",
        json!({"no": "I-2", "amount": 100, "paid": 150}),
    )
    .await;
    let raised = try_upsert(cat, &l.own, "invoice", "I-1", json!({"paid": 150})).await;
    let key = "I-1".into();
    let paid = cat
        .call(
            &l.own,
            &"pay".into(),
            Some(&key),
            patch(json!({})),
            Default::default(),
        )
        .await;
    let reacting = store.catalog(reactive(1, None));
    let reaction = try_upsert(
        reacting.as_ref(),
        &l.own,
        "invoice",
        "I-1",
        json!({"paid": 150}),
    )
    .await;
    let said: Vec<_> = [&over, &raised, &paid, &reaction]
        .iter()
        .map(|a| broken(*a))
        .collect();
    ensure!(
        said.iter().all(|c| c.as_deref() == Some("never_overpaid")),
        "a create, an upsert, a verb and a reaction that leave `paid` beyond `amount` are \
         refused `never_overpaid`: {over:?}, {raised:?}, {paid:?}, {reaction:?}"
    );
    let told = format!("{:?}", over.as_ref().err());
    ensure!(!told.contains("150"), "the refusal names no value: {told}");
    head_unmoved(store.as_ref(), head, "a write that breaks a constraint").await?;
    // A write that moves nothing a constraint reads is not judged by it,
    // and `previous` reads the record before the write.
    l.upsert("invoice", "I-1", json!({"note": "n", "status": "closed"}))
        .await?;
    let reopened = try_upsert(cat, &l.own, "invoice", "I-1", json!({"status": "open"})).await;
    ensure!(
        broken(&reopened).as_deref() == Some("closed_stays"),
        "a closed invoice reopened is refused `closed_stays`: {reopened:?}"
    );
    // At ingest: one type refuses, its twin admits.
    for at_ingest in ["refuse", "admit"] {
        let ty = format!("fed_{at_ingest}");
        l.declare_json(invoice(&ty, "shared", at_ingest)).await?;
        let r = source_record(&ty, "F-1", json!({"no": "F-1", "amount": 10, "paid": 99}));
        let fed = ingest(cat, &l.own, "feed", vec![r]).await;
        let refused = broken(&fed).as_deref() == Some("never_overpaid");
        ensure!(
            refused == (at_ingest == "refuse") && (refused || fed.is_ok()),
            "`{ty}` at ingest: a record over its amount is answered {fed:?}"
        );
    }
    // An admitted breach takes a write that moves nothing the constraint
    // reads, and of what it reads, only a fix.
    l.upsert("fed_admit", "F-1", json!({"note": "seen", "paid": 99}))
        .await?;
    let still = try_upsert(cat, &l.own, "fed_admit", "F-1", json!({"paid": 50})).await;
    ensure!(
        broken(&still).as_deref() == Some("never_overpaid"),
        "an admitted breach moved and still broken is refused: {still:?}"
    );
    l.upsert("fed_admit", "F-1", json!({"paid": 10})).await?;
    Ok(())
}

async fn a_write_is_judged_by_the_fields_it_moves(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let owe = json!({"declare": "function", "name": "owe", "backing": "expr", "expr": "amount - paid",
                     "inputs": [{"name": "amount", "type": {"kind": "number"}},
                                {"name": "paid", "type": {"kind": "number"}}]});
    l.declare_json(owe).await?;
    let number = |n: &str| json!({"name": n, "type": {"kind": "number"}});
    let computed = |how: Value| {
        let mut f = json!({"name": "rest", "type": {"kind": "number"}, "authority": "derived",
                           "depends_on": ["amount", "paid"]});
        if let (Some(o), Some(how)) = (f.as_object_mut(), how.as_object()) {
            o.extend(how.clone());
        }
        f
    };
    for (ty, how) in [
        ("by_derived", json!({"derived": "amount - paid"})),
        ("by_function", json!({"function": "owe"})),
    ] {
        l.declare_json(json!({"declare": "type", "name": ty, "key": ["no"],
            "fields": [{"name": "no", "type": {"kind": "text"}}, number("amount"), number("paid"), computed(how)],
            "constraints": [{"name": "covered", "holds": "rest >= 0"}]}))
            .await?;
        l.upsert(ty, "L-1", json!({"no": "L-1", "amount": 100, "paid": 50}))
            .await?;
        let over = try_upsert(l.cat.as_ref(), &l.own, ty, "L-1", json!({"paid": 150})).await;
        ensure!(
            broken(&over).as_deref() == Some("covered"),
            "`{ty}`: a write of `paid` that leaves `rest` below zero is refused `covered`: {over:?}"
        );
    }
    l.declare_json(json!({"declare": "type", "name": "approval", "key": ["no"],
        "fields": [{"name": "no", "type": {"kind": "text"}}, number("amount"),
                   {"name": "status", "type": {"kind": "text"}},
                   {"name": "approved_by", "type": {"kind": "text"}, "depends_on": ["amount"],
                    "on_input_change": "clear"}],
        "constraints": [{"name": "approved_has_approver",
                         "holds": "not (status = 'approved') or approved_by is not null"}]}))
        .await?;
    let fields = json!({"no": "A-1", "amount": 10, "status": "approved", "approved_by": "ana"});
    l.upsert("approval", "A-1", fields).await?;
    let moved = try_upsert(
        l.cat.as_ref(),
        &l.own,
        "approval",
        "A-1",
        json!({"amount": 20}),
    )
    .await;
    ensure!(
        broken(&moved).as_deref() == Some("approved_has_approver"),
        "a write of `amount` that clears `approved_by` on an approved record is refused: {moved:?}"
    );
    Ok(())
}

async fn a_reviewer_who_reads_a_constraint_is_told_it_at_accept(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(invoice("invoice", "authored", "refuse"))
        .await?;
    l.upsert(
        "invoice",
        "I-1",
        json!({"no": "I-1", "amount": 100, "paid": 50}),
    )
    .await?;
    let write = json!({"write": "upsert", "type": "invoice", "key": "I-1", "patch": {"paid": 90}});
    let mut proposals = Vec::new();
    for _ in 0..2 {
        let w = serde_json::from_value(write.clone()).map_err(|e| Failure::new(e.to_string()))?;
        let proposed = l.cat.propose(&l.own, w, "pay most".into()).await;
        let Outcome::Proposed { proposal, .. } = proposed.must("proposing a payment")? else {
            return Err(Failure::new("a proposal must be proposed"));
        };
        proposals.push(proposal);
    }
    // `amount` drops under what the proposals pay.
    l.upsert("invoice", "I-1", json!({"amount": 80})).await?;
    let all = reviewer(store.as_ref(), false);
    let mut kept = field_access(
        store.as_ref(),
        "kept",
        "invoice",
        &[("amount", Access::None)],
    );
    kept.grants.review = true;
    let told = l.cat.accept(&all, &proposals[0]).await;
    let untold = l.cat.accept(&kept, &proposals[1]).await;
    let changed = matches!(
        untold.as_ref().err().and_then(Error::case).map(|s| &s.case),
        Some(Case::WriteChangedSinceProposed { .. })
    );
    ensure!(
        broken(&told).as_deref() == Some("never_overpaid") && changed,
        "at accept, a reviewer who reads `amount` is told `never_overpaid` and one kept from it \
         that the write changed: {told:?}, {untold:?}"
    );
    Ok(())
}

/// The case a refusal is, if it is one with a case.
pub(super) fn case_of<T>(a: &lakelands_api::Result<T>) -> Option<&Case> {
    a.as_ref().err().and_then(Error::case).map(|s| &s.case)
}

/// Whether `a` is refused `constraint_left_broken` for `constraint` of `ty`
/// with `records`.
pub(super) fn left_broken<T>(
    a: &lakelands_api::Result<T>,
    (constraint, ty, n): (&str, &str, u64),
) -> bool {
    matches!(case_of(a), Some(Case::ConstraintLeftBroken { constraint: c, ty: t, records })
        if c.as_str() == constraint && t.as_str() == ty && *records == n)
}

async fn a_walk_of_the_lake_leaves_no_record_breaking_a_constraint(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let number = |n: &str| json!({"name": n, "type": {"kind": "number"}});
    // A declaration that computes `rest` again.
    let bill = |rest: &str| {
        json!({"declare": "type", "name": "bill", "key": ["no"],
            "fields": [{"name": "no", "type": {"kind": "text"}}, number("amount"), number("paid"),
                       {"name": "rest", "type": {"kind": "number"}, "authority": "derived",
                        "derived": rest, "depends_on": ["amount", "paid"]}],
            "constraints": [{"name": "covered", "holds": "rest >= 0 and amount > 0"}]})
    };
    l.declare_json(bill("amount - paid")).await?;
    l.upsert(
        "bill",
        "B-1",
        json!({"no": "B-1", "amount": 100, "paid": 50}),
    )
    .await?;
    let head = store.head().await.must("reading the head")?;
    let under = try_declare(&l, bill("amount - paid - 60")).await?;
    let mut masked = field_access(
        store.as_ref(),
        "masked",
        "bill",
        &[("amount", Access::Masked)],
    );
    (masked.grants.schema, masked.grants.restricted) = (true, true);
    // As it knows the type: without the constraint it is not told.
    let mut known = bill("0 - paid");
    known["constraints"] = json!([]);
    known["fields"][3]["depends_on"] = json!(["paid"]);
    let d: Declaration = serde_json::from_value(known).map_err(|e| Failure::new(e.to_string()))?;
    let untold = l.cat.declare(&masked, d).await;
    let elsewhere = matches!(case_of(&untold),
        Some(Case::FieldReadElsewhere { field, .. }) if field.as_str() == "rest");
    ensure!(
        left_broken(&under, ("covered", "bill", 1)) && elsewhere,
        "a declaration whose computing again leaves `B-1` breaking `covered` is refused \
         `constraint_left_broken` to the owner and `field_read_elsewhere` on `rest` to one \
         masked from `amount`: {under:?}, {untold:?}"
    );
    head_unmoved(store.as_ref(), head, "a walk that breaks a constraint").await?;
    try_declare(&l, bill("amount - paid - 10"))
        .await?
        .must("a declaration that leaves it held")?;
    // A migration's preflight counts the records as it computes them again.
    let mut to = bill("amount - paid - 60");
    to.as_object_mut().map(|o| o.remove("declare"));
    let to = Migration::to(type_of(to)?);
    let preview = l
        .cat
        .migrate(&l.own, to)
        .await
        .must("previewing a migration that computes again")?
        .data;
    ensure!(
        preview
            .breaches
            .iter()
            .any(|b| b.constraint.as_str() == "covered" && b.records == 1)
            && !preview.lossless,
        "a migration's preflight lists `B-1` breaking `covered` as it computes it again: {preview:?}"
    );
    // A value type's migration that renames what a record holds.
    l.declare_json(json!({"declare": "value_type", "name": "state", "kind": "text", "one_of": ["draft", "open"]}))
        .await?;
    l.declare_json(json!({"declare": "type", "name": "ticket", "key": ["no"],
        "fields": [{"name": "no", "type": {"kind": "text"}}, number("amount"),
                   {"name": "state", "type": {"kind": "text", "value_type": "state"}}],
        "constraints": [{"name": "closed_is_free", "holds": "not (state = 'closed') or amount = 0"}]}))
        .await?;
    l.upsert(
        "ticket",
        "T-1",
        json!({"no": "T-1", "amount": 5, "state": "open"}),
    )
    .await?;
    // Its twin admits at ingest: the report names what it admits.
    l.declare_json(json!({"declare": "type", "name": "ticket_a", "key": ["no"],
        "fields": [{"name": "no", "type": {"kind": "text"}}, number("amount"),
                   {"name": "state", "type": {"kind": "text", "value_type": "state"}}],
        "constraints": [{"name": "closed_is_free", "holds": "not (state = 'closed') or amount = 0",
                         "at_ingest": "admit"}]}))
        .await?;
    l.upsert(
        "ticket_a",
        "A-1",
        json!({"no": "A-1", "amount": 5, "state": "open"}),
    )
    .await?;
    let renamed = || {
        let to = serde_json::from_value(
            json!({"name": "state", "kind": "text", "one_of": ["draft", "closed"]}),
        );
        let to: lakelands_api::ontology::ValueTypeDecl =
            to.map_err(|e| Failure::new(e.to_string()))?;
        Ok::<_, Failure>(lakelands_api::write::ValueTypeMigration {
            to,
            renames: vec![("open".into(), "closed".into())],
        })
    };
    let refused = l.cat.migrate_value_type(&l.own, renamed()?).await;
    let left = left_broken(&refused, ("closed_is_free", "ticket", 1));
    l.upsert("ticket", "T-1", json!({"amount": 0})).await?;
    let fits = l.cat.migrate_value_type(&l.own, renamed()?).await;
    let admitted = fits.as_ref().map(|r| {
        let b = r.data.breaches.iter();
        b.map(|b| (b.ty.to_string(), b.records, b.sample_keys.len()))
            .collect::<Vec<_>>()
    });
    ensure!(
        left && admitted
            .as_ref()
            .is_ok_and(|a| a == &[("ticket_a".to_owned(), 1, 1)]),
        "a value type's renames that leave `T-1` breaking `closed_is_free` are refused, and \
         once it holds them, previewed, naming what `ticket_a` admits: {refused:?}, {fits:?}"
    );
    // A re-key that rewrites another type's reference to a moved key.
    l.declare_json(json!({"declare": "type", "name": "owner", "key": ["code"],
        "fields": [{"name": "code", "type": {"kind": "text"}, "required": true},
                   {"name": "alias", "type": {"kind": "text"}, "required": true}]}))
        .await?;
    l.declare_json(json!({"declare": "type", "name": "pet", "key": ["no"],
        "fields": [{"name": "no", "type": {"kind": "text"}},
                   {"name": "owner", "type": {"kind": "reference", "target": "owner"}}],
        "constraints": [{"name": "not_x", "holds": "not (owner = 'X')"}]}))
        .await?;
    l.upsert("owner", "a", json!({"code": "a", "alias": "X"}))
        .await?;
    l.upsert("pet", "P-1", json!({"no": "P-1", "owner": "a"}))
        .await?;
    let rekeyed = json!({"name": "owner", "key": ["alias"],
        "fields": [{"name": "code", "type": {"kind": "text"}, "required": true},
                   {"name": "alias", "type": {"kind": "text"}, "required": true}]});
    let rekey = l
        .cat
        .migrate(&l.own, Migration::to(type_of(rekeyed)?))
        .await;
    ensure!(
        left_broken(&rekey, ("not_x", "pet", 1)),
        "a re-key that rewrites `P-1`'s reference to `X` is refused `constraint_left_broken` \
         on `pet`: {rekey:?}"
    );
    // One that admits is named in the migration's report, with its type.
    l.retire("pet", "P-1").await?;
    l.declare_json(json!({"declare": "type", "name": "pet_a", "key": ["no"],
        "fields": [{"name": "no", "type": {"kind": "text"}},
                   {"name": "owner", "type": {"kind": "reference", "target": "owner"}}],
        "constraints": [{"name": "not_x", "holds": "not (owner = 'X')", "at_ingest": "admit"}]}))
        .await?;
    l.upsert("pet_a", "Q-1", json!({"no": "Q-1", "owner": "a"}))
        .await?;
    let rekeyed = json!({"name": "owner", "key": ["alias"],
        "fields": [{"name": "code", "type": {"kind": "text"}, "required": true},
                   {"name": "alias", "type": {"kind": "text"}, "required": true}]});
    let admits = l
        .cat
        .migrate(&l.own, Migration::to(type_of(rekeyed)?))
        .await;
    let admits = admits
        .must("previewing the re-key over an admitting constraint")?
        .data;
    let named = admits
        .breaches
        .iter()
        .map(|b| (b.ty.to_string(), b.records))
        .collect::<Vec<_>>();
    ensure!(
        named == [("pet_a".to_owned(), 1)] && admits.lossless,
        "a re-key whose rewrite `pet_a` admits names it in the report, lossless: {admits:?}"
    );
    // And one that rewrites the migrated type's own references: listed.
    let node = |key: &str| {
        json!({"name": "node", "key": [key],
            "fields": [{"name": "code", "type": {"kind": "text"}, "required": true},
                       {"name": "alias", "type": {"kind": "text"}, "required": true},
                       {"name": "boss", "type": {"kind": "reference", "target": "node"}}],
            "constraints": [{"name": "not_y", "holds": "not (boss = 'Y')"}]})
    };
    let mut declared = node("code");
    declared["declare"] = json!("type");
    l.declare_json(declared).await?;
    l.upsert("node", "c", json!({"code": "c", "alias": "Y", "boss": "c"}))
        .await?;
    let own = l
        .cat
        .migrate(&l.own, Migration::to(type_of(node("alias"))?))
        .await;
    let own = own.must("previewing a re-key of `node`")?.data;
    ensure!(
        own.breaches
            .iter()
            .any(|b| b.constraint.as_str() == "not_y" && b.records == 1)
            && !own.lossless,
        "a re-key that rewrites `c`'s own reference to `Y` lists it breaking `not_y`: {own:?}"
    );
    Ok(())
}

async fn a_walk_is_granted_by_the_fields_it_may_move(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let number = |n: &str| json!({"name": n, "type": {"kind": "number"}});
    let due = |by: &str| {
        json!({"declare": "function", "name": "due_of", "backing": "expr", "expr": format!("paid * {by}"),
               "inputs": [{"name": "paid", "type": {"kind": "number"}}]})
    };
    l.declare_json(due("1")).await?;
    l.declare_json(json!({"declare": "value_type", "name": "phase", "kind": "text", "one_of": ["open", "done"]}))
        .await?;
    l.declare_json(json!({"declare": "type", "name": "loan", "key": ["no"],
        "fields": [{"name": "no", "type": {"kind": "text"}}, number("amount"), number("paid"),
                   {"name": "due", "type": {"kind": "number"}, "authority": "derived",
                    "function": "due_of", "depends_on": ["paid"]},
                   {"name": "phase", "type": {"kind": "text", "value_type": "phase"}}],
        "constraints": [{"name": "within", "holds": "due <= amount"},
                        {"name": "settled_free", "holds": "not (phase = 'settled') or amount = 0"}]}))
        .await?;
    l.upsert(
        "loan",
        "L-1",
        json!({"no": "L-1", "amount": 100, "paid": 10, "phase": "open"}),
    )
    .await?;
    let mut masked = field_access(
        store.as_ref(),
        "masked",
        "loan",
        &[("amount", Access::Masked)],
    );
    (masked.grants.schema, masked.grants.restricted) = (true, true);
    let not_granted =
        |a: &lakelands_api::Result<Outcome>| matches!(reason(a), Some(Refusal::NotGranted));
    // A function declared again: one that leaves `L-1` within, one that does not.
    let (holds, breaks) = (due("2"), due("50"));
    let mut said = Vec::new();
    for d in [holds.clone(), breaks.clone()] {
        let d: Declaration = serde_json::from_value(d).map_err(|e| Failure::new(e.to_string()))?;
        said.push(l.cat.declare(&masked, d).await);
    }
    let owner = try_declare(&l, breaks).await?;
    ensure!(
        said.iter().all(not_granted) && left_broken(&owner, ("within", "loan", 1)),
        "a function declared again is not granted to one masked from `amount`, whether \
         `L-1` would break `within` or not, and refused `constraint_left_broken` to the owner: \
         {said:?}, {owner:?}"
    );
    // A value type's renames: one that leaves `L-1` free, one that does not.
    let renamed = |to: &str| {
        let decl = json!({"name": "phase", "kind": "text", "one_of": [to, "done"]});
        let to_decl = serde_json::from_value(decl).map_err(|e| Failure::new(e.to_string()))?;
        Ok::<_, Failure>(lakelands_api::write::ValueTypeMigration {
            to: to_decl,
            renames: vec![("open".into(), to.into())],
        })
    };
    let st_1 = l.cat.migrate_value_type(&masked, renamed("pending")?).await;
    let st_2 = l.cat.migrate_value_type(&masked, renamed("settled")?).await;
    let not = |a: &lakelands_api::Result<_>| matches!(reason(a), Some(Refusal::NotGranted));
    ensure!(
        not(&st_1) && not(&st_2),
        "a value type's renames into a field `settled_free` reads are not granted to one masked \
         from `amount`, whether `L-1` would break it or not: {st_1:?}, {st_2:?}"
    );
    Ok(())
}

async fn a_constraint_named_like_one_its_author_is_not_told_is_not_granted(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(invoice("invoice", "authored", "refuse"))
        .await?;
    let mut masked = field_access(
        store.as_ref(),
        "masked",
        "invoice",
        &[("amount", Access::Masked)],
    );
    (masked.grants.schema, masked.grants.restricted) = (true, true);
    let theirs = |name: &str| {
        let mut t = invoice("invoice", "authored", "refuse");
        if let Some(cs) = t["constraints"].as_array_mut() {
            cs.retain(|c| c["name"] != "never_overpaid");
            cs.push(json!({"name": name, "holds": "paid >= 0"}));
        }
        t
    };
    let mut said = Vec::new();
    for name in ["never_overpaid", "fresh"] {
        let m = Migration::to(type_of(theirs(name))?);
        let migrated = l.cat.migrate(&masked, m).await.map(|r| r.data.lossless);
        let d: Declaration =
            serde_json::from_value(theirs(name)).map_err(|e| Failure::new(e.to_string()))?;
        let declared = l.cat.declare(&masked, d).await;
        said.push((name, format!("{migrated:?}"), declared));
    }
    let [(_, hidden_m, hidden_d), (_, free_m, free_d)] = &said[..] else {
        return Err(Failure::new("two names"));
    };
    let not_granted =
        |a: &lakelands_api::Result<Outcome>| matches!(reason(a), Some(Refusal::NotGranted));
    ensure!(
        hidden_m.contains("NotGranted")
            && not_granted(hidden_d)
            && free_m.starts_with("Ok(")
            && matches!(case_of(free_d), Some(Case::ConstraintNeedsMigrate { .. })),
        "a constraint named like one its author is not told is not granted, by `migrate` and \
         by `declare`; under a free name it is previewed, and `declare` names `migrate`: {said:?}"
    );
    Ok(())
}

async fn a_uniqueness_over_a_field_its_author_may_not_read_is_not_told_to_it(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let shaped = |unique: Value| {
        let mut t = invoice("invoice", "authored", "refuse");
        (t["constraints"], t["unique"]) = (json!([]), unique);
        t
    };
    let [once, kept] = [("once", "amount"), ("kept", "status")]
        .map(|(name, field)| json!({"name": name, "fields": [field]}));
    l.declare_json(shaped(json!([once, kept]))).await?;
    let mut masked = field_access(
        store.as_ref(),
        "masked",
        "invoice",
        &[("amount", Access::Masked)],
    );
    (masked.grants.schema, masked.grants.restricted) = (true, true);
    let to = |unique: Value| type_of(shaped(unique)).map(Migration::to);
    let not_granted = |e: &lakelands_api::Result<_>| matches!(reason(e), Some(Refusal::NotGranted));
    let taken = json!([{"name": "once", "fields": ["paid"]}]);
    let named = l.cat.migrate(&masked, to(taken)?).await;
    ensure!(
        not_granted(&named),
        "a uniqueness under the name of one its author is not told is not granted: {named:?}"
    );
    let fresh = json!({"name": "fresh", "fields": ["paid"]});
    let free = json!([kept, fresh]);
    let shown = (l.cat.migrate(&masked, to(free)?).await)
        .must("previewing a uniqueness under a free name")?
        .data;
    let said: Vec<_> = (shown.restated.iter())
        .filter(|r| r.member == "unique")
        .map(|r| (r.was.clone(), r.to.clone()))
        .collect();
    ensure!(
        said == [(json!([kept]), json!([kept, fresh]))],
        "the report names what its author added and not the uniqueness it is not told: {said:?}"
    );
    let mut retyped = to(json!([]))?;
    for f in retyped
        .to
        .fields
        .iter_mut()
        .filter(|f| f.name.as_str() == "amount")
    {
        f.ty.kind = StorageKind::Text;
    }
    let retyped = l.cat.migrate(&masked, retyped).await;
    ensure!(
        matches!(case_of(&retyped), Some(Case::FieldReadElsewhere { .. })),
        "a field a uniqueness it is not told names stands as it is: {retyped:?}"
    );
    // One it adds over a field it does not read is no change it is told.
    let mine = json!({"name": "mine", "fields": ["amount"]});
    let shown = (l.cat.migrate(&masked, to(json!([kept, mine]))?).await)
        .must("previewing a uniqueness over a field its author may not read")?
        .data;
    ensure!(
        shown.restated.iter().all(|r| r.member != "unique"),
        "a change of untold uniquenesses alone is not told: {:?}",
        shown.restated
    );
    // Left out, it stands: declared again as it was, nothing is changed.
    let left = to(json!([kept]))?;
    let report = (l.cat.migrate(&masked, left.clone()).await)
        .must("previewing a migration that leaves the uniqueness out")?
        .data;
    (l.cat.migrate_apply(&masked, left, &report.report_id).await)
        .must("applying a migration that leaves the uniqueness out")?;
    let held = (l.cat.migrate(&l.own, to(json!([]))?).await)
        .must("previewing, as one who reads it, a migration that leaves the uniqueness out")?
        .data;
    let was: Vec<_> = (held.restated.iter())
        .filter(|r| r.member == "unique")
        .map(|r| r.was.clone())
        .collect();
    ensure!(
        was == [json!([once, kept])],
        "a uniqueness a migration's author is not told stands as declared: {was:?}"
    );
    Ok(())
}

async fn a_writer_kept_from_what_a_constraint_reads_is_not_granted_what_it_judges(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(invoice("invoice", "authored", "refuse"))
        .await?;
    l.upsert(
        "invoice",
        "I-1",
        json!({"no": "I-1", "amount": 100, "paid": 50}),
    )
    .await?;
    let access = [
        ("amount", Access::None),
        ("paid", Access::Write),
        ("note", Access::Write),
    ];
    let kept = field_access(store.as_ref(), "kept", "invoice", &access);
    let cat = l.cat.as_ref();
    // Twins that differ only in what `amount` holds against them.
    let holds = try_upsert(cat, &kept, "invoice", "I-1", json!({"paid": 60})).await;
    let breaks = try_upsert(cat, &kept, "invoice", "I-1", json!({"paid": 500})).await;
    let grant = |a: &lakelands_api::Result<Outcome>| matches!(reason(a), Some(Refusal::NotGranted));
    ensure!(
        grant(&holds) && grant(&breaks),
        "kept from `amount`, a write of `paid` is not granted whether it holds or not: \
         {holds:?}, {breaks:?}"
    );
    let note = try_upsert(cat, &kept, "invoice", "I-1", json!({"note": "n"})).await;
    note.must("kept from `amount`, a write of `note`, which no constraint judges")?;
    Ok(())
}

async fn a_constraint_reads_its_record_alone_and_is_added_by_a_migration(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let with = |constraints: Value| {
        json!({"declare": "type", "name": "t", "key": ["no"],
            "fields": [{"name": "no", "type": {"kind": "text"}},
                       {"name": "n", "type": {"kind": "number"}},
                       {"name": "late", "type": {"kind": "boolean"}, "authority": "derived",
                        "derived": "n > 1", "depends_on": ["n"], "computed_at": "read"}],
            "relations": [{"name": "next", "target": "t"}],
            "constraints": constraints})
    };
    let one = |holds: &str| json!([{"name": "c", "holds": holds}]);
    let mut said = Vec::new();
    for (holds, beyond) in [
        ("setting('cap') = 'x'", Beyond::Setting),
        ("exists(next)", Beyond::Exists),
        ("next.n > 1", Beyond::Path),
        (
            "late",
            Beyond::ComputedAtRead {
                field: "late".into(),
            },
        ),
    ] {
        let a = try_declare(&l, with(one(holds))).await?;
        let right = matches!(invalid_case(&a),
            Some(Case::ConstraintReadsBeyond { reads, .. }) if **reads == beyond);
        said.push((holds, right, a));
    }
    let twice = json!([{"name": "c", "holds": "n > 0"}, {"name": "c", "holds": "n < 9"}]);
    let twice = try_declare(&l, with(twice)).await?;
    ensure!(
        said.iter().all(|s| s.1)
            && matches!(
                invalid_case(&twice),
                Some(Case::ConstraintNamedTwice { .. })
            ),
        "a constraint reading a setting, a path or a field computed at the read, and \
         one named twice, are refused at the declaration: {said:?}, {twice:?}"
    );
    // Added by `declare` to a type in force: refused, naming `migrate`;
    // taken away: declared.
    l.declare_json(with(one("n > 0"))).await?;
    let both = json!([{"name": "c", "holds": "n > 0"}, {"name": "d", "holds": "n < 9"}]);
    let added = try_declare(&l, with(both)).await?;
    // Restated in other words, described and admitting: no record breaks
    // it that did not before.
    let looser =
        json!([{"name": "c", "holds": "n>0", "description": "positive", "at_ingest": "admit"}]);
    let loosened = try_declare(&l, with(looser)).await?;
    let tighter = try_declare(&l, with(json!([{"name": "c", "holds": "n>0"}]))).await?;
    let removed = try_declare(&l, with(json!([]))).await?;
    let migrate = |a: &lakelands_api::Result<Outcome>| {
        matches!(invalid_case(a), Some(Case::ConstraintNeedsMigrate { .. }))
    };
    ensure!(
        migrate(&added) && loosened.is_ok() && migrate(&tighter) && removed.is_ok(),
        "by `declare`, a constraint added or moved to refuse at ingest is refused naming \
         `migrate`, one loosened or taken away is declared: {added:?}, {loosened:?}, \
         {tighter:?}, {removed:?}"
    );
    // Told to one who reads what it reads.
    l.declare_json(invoice("invoice", "authored", "refuse"))
        .await?;
    let kept = field_access(
        store.as_ref(),
        "kept",
        "invoice",
        &[("amount", Access::None)],
    );
    let told = |d: TypeDescription| {
        let names = d.constraints.iter().map(|c| c.name.to_string());
        names.collect::<Vec<_>>()
    };
    let owner = told(l.describe_type("invoice").await?);
    let theirs = told(describe_type(l.cat.as_ref(), &kept, "invoice").await?);
    ensure!(
        owner == ["never_overpaid", "closed_stays"] && theirs == ["closed_stays"],
        "`describe_type` tells the owner both constraints and one kept from `amount` the \
         other: {owner:?}, {theirs:?}"
    );
    Ok(())
}

async fn a_description_tells_the_unique_sets_its_reader_reads_whole(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let mut t = invoice("invoice", "authored", "refuse");
    t["unique"] = json!([{"name": "once", "fields": ["no"]},
                         {"name": "pair", "fields": ["no", "amount"]}]);
    l.declare_json(t).await?;
    let kept = field_access(
        store.as_ref(),
        "kept",
        "invoice",
        &[("amount", Access::None)],
    );
    let told = |d: TypeDescription| {
        d.unique
            .iter()
            .map(|u| u.name.to_string())
            .collect::<Vec<_>>()
    };
    let owner = told(l.describe_type("invoice").await?);
    let theirs = told(describe_type(l.cat.as_ref(), &kept, "invoice").await?);
    ensure!(
        owner == ["once", "pair"] && theirs == ["once"],
        "`describe_type` tells the owner both unique sets and one kept from `amount` the set \
         that names no hidden field: {owner:?}, {theirs:?}"
    );
    Ok(())
}

async fn a_numeric_uniqueness_is_held_by_canonical_form_without_a_scan(store: Store) -> Held {
    use lakelands_api::error::Case;
    let l = Lake::of(store.as_ref());
    l.declare_json(json!({"declare": "type", "name": "price", "key": ["id"],
        "fields": [{"name": "id", "type": {"kind": "text"}},
                   {"name": "d", "type": {"kind": "decimal"}},
                   {"name": "n", "type": {"kind": "number"}}],
        "unique": [{"name": "d_once", "fields": ["d"]}, {"name": "n_once", "fields": ["n"]}]}))
        .await?;
    l.upsert("price", "p1", json!({"id": "p1", "d": "1", "n": 1}))
        .await?;
    let held = |r: &lakelands_api::Result<Outcome>| {
        matches!(reason(r), Some(Refusal::Constraint(said))
            if matches!(said.case, Case::UniqueHeld { .. }))
    };
    for (k, d, n) in [
        ("p2", "1.0", json!(2)),
        ("p3", "1.00", json!(3)),
        ("p4", "2", json!(1.0)),
        ("p5", "3", json!(1e0)),
    ] {
        let got = try_upsert(
            l.cat.as_ref(),
            &l.own,
            "price",
            k,
            json!({"id": k, "d": d, "n": n}),
        )
        .await;
        ensure!(
            held(&got),
            "`{k}` (d {d}, n {n}) holds what `p1` holds in another form and is refused as held: {got:?}"
        );
    }
    let fresh = try_upsert(
        l.cat.as_ref(),
        &l.own,
        "price",
        "p6",
        json!({"id": "p6", "d": "2", "n": 2}),
    )
    .await;
    ensure!(fresh.is_ok(), "a value no record holds is taken: {fresh:?}");
    const N: usize = 100;
    let before = lakelands_core::engines::rows_read_in_process();
    for i in 0..N {
        let k = format!("b{i}");
        l.upsert(
            "price",
            &k,
            json!({"id": k, "d": format!("{}.5", 100 + i), "n": 100 + i}),
        )
        .await?;
    }
    let read = lakelands_core::engines::rows_read_in_process() - before;
    ensure!(
        read < 10 * N as u64,
        "{N} writes under a numeric uniqueness read {read} rows: each is answered by the index, not a scan of the type"
    );
    Ok(())
}

async fn a_migration_lists_the_records_its_constraints_would_find_broken(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let mut bill = invoice("bill", "authored", "refuse");
    bill["constraints"] = json!([]);
    l.declare_json(bill).await?;
    for (k, paid) in [("b1", 50), ("b2", 150), ("b3", 170)] {
        l.upsert("bill", k, json!({"no": k, "amount": 100, "paid": paid}))
            .await?;
    }
    let to = |at_ingest: &str| type_of(invoice("bill", "authored", at_ingest)).map(Migration::to);
    let refusing = l.cat.migrate(&l.own, to("refuse")?).await;
    let report = refusing.must("previewing a refusing constraint")?.data;
    let entry = report
        .breaches
        .iter()
        .find(|b| b.constraint.as_str() == "never_overpaid");
    let entry = entry.map(|b| {
        let keys = b.sample_keys.iter().map(|k| k.to_string());
        (b.records, keys.collect::<Vec<_>>())
    });
    ensure!(
        entry == Some((2, vec!["b2".to_owned(), "b3".to_owned()]))
            && report.breaches.len() == 1
            && !report.lossless,
        "the preflight lists `b2` and `b3` breaking `never_overpaid`, and is not lossless: \
         {report:?}"
    );
    let applied = l
        .cat
        .migrate_apply(&l.own, to("refuse")?, &report.report_id)
        .await;
    applied.must_fail("applying a migration that leaves a refusing constraint broken")?;
    // One that admits at ingest is listed, and applies.
    let admitting = l.cat.migrate(&l.own, to("admit")?).await;
    let admit = admitting.must("previewing an admitting constraint")?.data;
    ensure!(
        admit.lossless && admit.breaches.iter().any(|b| b.records == 2),
        "an admitting constraint is listed, and the migration is lossless: {admit:?}"
    );
    let applied = l
        .cat
        .migrate_apply(&l.own, to("admit")?, &admit.report_id)
        .await;
    applied.must("applying an admitting constraint")?;
    // To one kept from `amount`, its migration leaves the constraint over
    // it as declared, and is not told the entry but `more`.
    let mut kept = field_access(store.as_ref(), "kept", "bill", &[("amount", Access::None)]);
    (kept.grants.schema, kept.grants.restricted) = (true, true);
    let mut theirs = invoice("bill", "authored", "admit");
    let unread = |v: &Value| v.to_string().contains("amount");
    for list in ["fields", "constraints"] {
        if let Some(l) = theirs[list].as_array_mut() {
            l.retain(|v| !unread(v));
        }
    }
    if let Some(f) = theirs["fields"].as_array_mut() {
        f.push(json!({"name": "memo", "type": {"kind": "text"}}));
    }
    let m = Migration::to(type_of(theirs)?);
    let shown = l.cat.migrate(&kept, m.clone()).await;
    let shown = shown.must("previewing as one kept from `amount`")?.data;
    ensure!(
        shown.breaches.is_empty() && shown.lossless && !shown.more,
        "one kept from `amount` is not told the entry, nor that there is more: {shown:?}"
    );
    let applied = l.cat.migrate_apply(&kept, m, &shown.report_id).await;
    applied.must("applying as one kept from `amount`")?;
    // A masked author is not told it either: its migration that describes
    // the other constraint names only that one, and its declaration
    // leaves it standing.
    let mut masked = field_access(
        store.as_ref(),
        "masked",
        "bill",
        &[("amount", Access::Masked)],
    );
    (masked.grants.schema, masked.grants.restricted) = (true, true);
    let mut theirs = invoice("bill", "authored", "admit");
    if let Some(cs) = theirs["constraints"].as_array_mut() {
        cs.retain(|c| c["name"] != "never_overpaid");
        cs[0]["description"] = json!("closed stays closed");
    }
    let m = Migration::to(type_of(theirs.clone())?);
    let shown = l.cat.migrate(&masked, m.clone()).await;
    let shown = shown.must("previewing as one masked from `amount`")?.data;
    let told = format!("{shown:?}");
    ensure!(
        !told.contains("never_overpaid") && told.contains("closed stays closed") && shown.more,
        "one masked from `amount` is told the constraint it reads and not the other: {shown:?}"
    );
    let applied = l.cat.migrate_apply(&masked, m, &shown.report_id).await;
    applied.must("applying as one masked from `amount`")?;
    let d: Declaration = serde_json::from_value(theirs).map_err(|e| Failure::new(e.to_string()))?;
    let declared = l.cat.declare(&masked, d).await;
    declared.must("declaring as one masked from `amount`")?;
    let held = l.describe_type("bill").await?.constraints;
    ensure!(
        held.iter()
            .any(|c| c.name.as_str() == "never_overpaid" && c.at_ingest == AtIngest::Admit),
        "the constraint its author may not read stands: {held:?}"
    );
    // Twins that differ only in a hidden value: filling `paid` under a
    // constraint that reads `amount` is refused on `paid` to one kept from
    // it, whether a record would break it or not.
    let hold = |name: &str, with_amount: bool| {
        let mut fields = vec![
            json!({"name": "no", "type": {"kind": "text"}}),
            json!({"name": "paid", "type": {"kind": "number"}, "initial": 60}),
        ];
        if with_amount {
            fields.insert(1, json!({"name": "amount", "type": {"kind": "number"}}));
        }
        let constraints = match with_amount {
            true => json!([{"name": "fits", "holds": "paid is null or paid <= amount"}]),
            false => json!([]),
        };
        json!({"name": name, "key": ["no"], "fields": fields, "constraints": constraints})
    };
    for (name, amount) in [("hold_a", 100), ("hold_b", 50)] {
        let mut d = hold(name, true);
        d["declare"] = json!("type");
        d["fields"][2].as_object_mut().map(|f| f.remove("initial"));
        l.declare_json(d).await?;
        l.upsert(name, "h", json!({"no": "h", "amount": amount}))
            .await?;
    }
    let mut hidden = field_access(
        store.as_ref(),
        "hidden",
        "hold_a",
        &[("amount", Access::None)],
    );
    let held_b = hidden
        .grants
        .types
        .get("hold_a")
        .cloned()
        .unwrap_or_default();
    hidden.grants.types.insert("hold_b".into(), held_b);
    hidden.grants.schema = true;
    let mut answers = Vec::new();
    for name in ["hold_a", "hold_b"] {
        let filling = |who_knows: bool| {
            type_of(hold(name, who_knows)).map(|to| Migration {
                fill: vec!["paid".into()],
                ..Migration::to(to)
            })
        };
        let theirs = l.cat.migrate(&hidden, filling(false)?).await;
        let owner = l
            .cat
            .migrate(&l.own, filling(true)?)
            .await
            .map(|r| r.data.lossless);
        answers.push((
            name,
            matches!(case_of(&theirs),
                Some(Case::FieldReadElsewhere { field, .. }) if field.as_str() == "paid"),
            owner,
        ));
    }
    ensure!(
        answers.iter().all(|a| a.1) && matches!(answers[..], [(_, _, Ok(true)), (_, _, Ok(false))]),
        "filling `paid` under `fits` is refused `field_read_elsewhere` on `paid` to one kept \
         from `amount`, `h` at 100 or at 50, and to the owner lossless at 100, lossy at 50: \
         {answers:?}"
    );
    Ok(())
}

check! { STEP_WALK = a_leg_reads_the_unit_of_its_insert_only_account, "128: a constraint may read a stored field of the insert-only record its reference names: a leg in its account's unit is taken, one in another unit is refused `constraint_broken` naming the constraint, the leg's type and key and no value, and appends nothing; moving the account's unit while a leg stands in it is refused, and with no leg it is taken" }
check! { STEP_MIGRATION = a_migration_judges_a_leg_with_its_account_read_at_the_head, "128: a migration of the referring type judges each live record with the field its reference names read at the head: adding a step constraint to a type holding sound legs lists no breach and applies, adding another constraint to a type already holding it lists no breach" }
check! { STEP_MIGRATION_LISTS = a_migration_lists_the_leg_its_account_does_not_agree_with, "128: a leg written before the constraint in another unit than its account's is the one a migration's preflight lists under `breaches`, and the migration is not lossless" }
check! { STEP_MIGRATION_LOWERED = a_migration_under_a_refusing_step_is_not_granted_where_its_account_is_lowered, "128: a migration adding a refusing constraint that reads a field through a reference, previewed by a holder of `schema` and `restricted` to whom the account's field is lowered, counts and samples none of its legs and is lossless; applied, it is `not_granted`, whatever the legs hold; the owner's preview still lists the breaking leg and is not lossless" }
check! { STEP_WALK_RECOMPUTED = a_declaration_computing_a_leg_again_reads_its_account_at_the_head, "128: a declaration that computes the records of a type again judges a constraint reading a field of the record its reference names with that field read at the head: legs in their account's unit are not left broken by it, and it is taken" }
check! { STEP_OVER_STORED = a_step_reads_a_source_an_authored_an_admitted_and_a_shared_field, "128: the field a step reads may be the referred type's source field, an authored one, one admitting a source, or a shared one, each judged as written" }
check! { STEP_REFUSED_AT_DECLARATION = a_step_beyond_a_stored_field_is_refused_at_its_declaration, "128: a constraint reading past one step, through a reference to a type not insert-only, to a borrowed type, onto a field a verb moves or the store fills, or through a reference inside one write's reading, is refused `constraint_reads_beyond` naming the part; a field the referred type does not declare is `unknown_field`, and an author not reading it is `not_granted`" }
check! { STEP_REFERRED_DECLARATIONS = a_change_of_the_referred_type_keeps_what_a_step_reads, "128: a change of the referred type that keeps what a step reads is taken; one that turns it off insert-only, fills the field a step reads, retypes it or drops it is refused `constraint_reads_beyond` with `step_moved`, and `not_granted` to an author not told the constraint" }
check! { STEP_REFERRING_WRITE = the_referring_write_reads_the_record_at_head_with_its_unit_laid_over, "128: a write of the referring record reads the referred one at the head with its own unit laid over: a moved reference is judged, a null reference compares false and a missing one is refused by its reference first, a retired account is read as stored, a leg's accept reads the account at the head, and `upsert_preflight` answers what `upsert` does and appends nothing" }
check! { STEP_REFERRED_WRITE = a_write_of_the_referred_record_steps_back_to_its_legs, "128: a write moving a field a step reads judges every live record that refers to it, by upsert, a verb, a proposal and its accept: the first leg it breaks is named, the account and its legs moved in one append are taken, a move every leg holds is taken, a retired leg is not judged, a field no step reads moves freely, and the legs judged count against `max_set_changes`, past it refused `too_large` on the constraint and at it judged", given }
check! { STEP_RIGHTS = a_step_is_granted_on_both_sides, "128: a writer of the leg not reading the reference or the account's field, withheld the account or kept from its field where hidden is `not_granted`, whatever the value, and one outside the account's `only` cannot name it, `not_live`; a writer of the account is granted the step back only holding `restricted`, with no `only` on the leg's type, and reading every field the constraint reads, else `not_granted`, naming nothing; a proposal of that write, by an upsert or a verb, is granted so at its propose" }
check! { STEP_ACTS = acts_leave_the_leg_standing_and_report_it, "128, 065, 115 and 039: erasing, taking back and purging the field a leg reads, an authored one among them, are not refused; the leg stands, the act's report lists it under `breaches`, and the next write judged against it, or a move of another record it reads, is refused" }
check! { STEP_VALUE_TYPE_TOLD = a_value_type_migration_tells_a_step_to_a_reader_of_its_far_field, "128: a value type's migration tells a constraint reading a field through a reference only to a principal who reads that field on the type it names: one kept or masked from the account's unit is listed no breach of it and no key, while the owner is listed the leg the renames would leave breaking it" }
check! { STEP_VALUE_TYPE_REFUSED = a_value_type_migration_under_a_refusing_step_is_not_granted_unread, "128: where such a constraint refuses, a value type's migration that may move a field it reads is `not_granted` to a principal kept or masked from the account's unit, whatever the account holds, and, where it moves a leg, to a holder of `schema` and `restricted` to whom that unit is lowered on the account, and never `constraint_left_broken` nor taken" }
check! { STEP_VALUE_TYPE_ROWS = a_value_type_migration_counts_a_leg_only_where_its_account_is_answered, "128: a leg whose account its principal is not answered, a restricted one to a principal without `restricted`, or whose account's field is lowered to it, is neither counted nor sampled under `breaches` of a value type's migration; a leg whose account it is answered, field and all, is" }

/// The insert-only `book_account` (or `name`), `unit` of `authority`,
/// admitting `wire` where `admits`.
fn account_type(name: &str, authority: &str, admits: bool) -> Value {
    let id = if authority == "source" {
        "source"
    } else {
        "shared"
    };
    let mut unit = json!({"name": "unit", "type": {"kind": "text"}, "authority": authority});
    if admits {
        unit["admits"] = json!(["wire"]);
    }
    json!({"declare": "type", "name": name, "key": ["id"], "insert_only": true, "fields": [
        {"name": "id", "type": {"kind": "text"}, "authority": id},
        unit,
        {"name": "note", "type": {"kind": "text"}}]})
}

/// `leg` (or `name`) referring to `target` under `same_unit`, `holds`.
fn leg_type(name: &str, target: &str, holds: &str) -> Value {
    json!({"declare": "type", "name": name, "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}},
        {"name": "account", "type": {"kind": "reference", "target": target}},
        {"name": "unit", "type": {"kind": "text"}},
        {"name": "amount", "type": {"kind": "number"}},
        {"name": "memo", "type": {"kind": "text"}}],
        "constraints": [{"name": "same_unit", "holds": holds}]})
}

/// `book_account` of authored `unit`, `A-1` in EUR and `A-2` in USD, and
/// `leg` under `unit = account.unit`.
async fn books(store: &Store) -> Result<Lake, Failure> {
    let l = Lake::of(store.as_ref());
    l.declare_json(account_type("book_account", "authored", false))
        .await?;
    l.declare_json(leg_type("leg", "book_account", "unit = account.unit"))
        .await?;
    for (a, unit) in [("A-1", "EUR"), ("A-2", "USD")] {
        l.upsert("book_account", a, json!({"unit": unit})).await?;
    }
    Ok(l)
}

async fn put_leg(
    l: &Lake,
    key: &str,
    account: Value,
    unit: &str,
) -> lakelands_api::Result<Outcome> {
    let fields = json!({"account": account, "unit": unit, "amount": 5});
    try_upsert(l.cat.as_ref(), &l.own, "leg", key, fields).await
}

async fn unit_of(
    l: &Lake,
    who: &Principal,
    account: &str,
    unit: &str,
) -> lakelands_api::Result<Outcome> {
    try_upsert(
        l.cat.as_ref(),
        who,
        "book_account",
        account,
        json!({"unit": unit}),
    )
    .await
}

/// Whether `e` is `constraint_broken` of `same_unit` at `leg` `key`;
/// `accept_many`'s wrapper is looked through.
fn step_broke(e: Option<&Error>, ty: &str, key: &str) -> bool {
    let e = match e {
        Some(Error::Accepting { error, .. }) => Some(&**error),
        e => e,
    };
    matches!(e.and_then(Error::case).map(|s| &s.case),
        Some(Case::ConstraintBroken { constraint, ty: t, key: k })
            if constraint.as_str() == "same_unit" && t.as_str() == ty && k.as_str() == key)
}

fn leg_broke<T>(a: &lakelands_api::Result<T>, key: &str) -> bool {
    step_broke(a.as_ref().err(), "leg", key)
}

/// Feeds `records` from `wire`, all or nothing.
async fn fed_whole(l: &Lake, records: Vec<SourceRecord>) -> lakelands_api::Result<()> {
    let opts = lakelands_api::IngestOpts {
        all_or_nothing: true,
        ..lakelands_api::IngestOpts::default()
    };
    let source = SourceId::from("wire");
    let fed = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &source, opts, records);
    fed.await.map(drop).map_err(|e| e.unwrapped().clone())
}

/// An account `key` of `ty` in `unit`, fed as delivery `key`.
fn account_record(ty: &str, key: &str, unit: &str) -> SourceRecord {
    let mut r = source_record(ty, key, json!({"id": key, "unit": unit}));
    r.delivery = Some(key.into());
    r
}

async fn a_leg_reads_the_unit_of_its_insert_only_account(store: Store) -> Held {
    let l = books(&store).await?;
    put_leg(&l, "L-1", json!("A-1"), "EUR")
        .await
        .must("a leg in its account's unit")?;
    let head = store.head().await.must("reading the head")?;
    let a = put_leg(&l, "L-2", json!("A-1"), "USD").await;
    ensure!(
        leg_broke(&a, "L-2"),
        "a USD leg of the EUR account must be refused `constraint_broken` at L-2; it answered {a:?}"
    );
    let said = serde_json::to_value(case_of(&a))
        .unwrap_or_default()
        .to_string();
    ensure!(
        !["EUR", "USD", "A-1"].iter().any(|v| said.contains(v)),
        "the refusal names no value: {said}"
    );
    head_unmoved(store.as_ref(), head, "a refused leg").await?;
    let a = unit_of(&l, &l.own, "A-1", "USD").await;
    ensure!(
        leg_broke(&a, "L-1"),
        "moving A-1 to USD while L-1 stands in EUR must be refused naming L-1; it answered {a:?}"
    );
    head_unmoved(store.as_ref(), head, "a refused move of the account").await?;
    let a = unit_of(&l, &l.own, "A-2", "GBP").await;
    ensure!(
        a.is_ok(),
        "A-2 has no leg, so its unit moves; it answered {a:?}"
    );
    Ok(())
}

/// `leg` as `books` declares it, with `extra` constraints beside
/// `same_unit` and `same_unit` itself only where `stepped`.
fn leg_with(stepped: bool, extra: &[(&str, &str)]) -> Result<Migration, Failure> {
    let mut leg = leg_type("leg", "book_account", "unit = account.unit");
    let mut cs = Vec::new();
    if stepped {
        cs.push(json!({"name": "same_unit", "holds": "unit = account.unit"}));
    }
    cs.extend(extra.iter().map(|(n, h)| json!({"name": n, "holds": h})));
    leg["constraints"] = json!(cs);
    type_of(leg).map(Migration::to)
}

/// A lake of `book_account` `A-1` in EUR and a bare `leg` (no
/// constraint) holding `legs` on it, each with its unit.
async fn bare_legs(store: &dyn LakeStore, legs: &[(&str, &str)]) -> Result<Lake, Failure> {
    let l = Lake::of(store);
    l.declare_json(account_type("book_account", "authored", false))
        .await?;
    let mut bare = leg_with(false, &[])?.to;
    bare.constraints.clear();
    l.cat
        .declare(&l.own, Declaration::Type(bare))
        .await
        .must("declaring the leg bare")?;
    l.upsert("book_account", "A-1", json!({"unit": "EUR"}))
        .await?;
    for (k, unit) in legs {
        put_leg(&l, k, json!("A-1"), unit).await.must("a leg")?;
    }
    Ok(l)
}

async fn a_migration_judges_a_leg_with_its_account_read_at_the_head(store: Store) -> Held {
    let l = bare_legs(store.as_ref(), &[("L-1", "EUR"), ("L-2", "EUR")]).await?;
    // Adding the step constraint to a type that holds sound legs.
    let m = leg_with(true, &[])?;
    let shown = l.cat.migrate(&l.own, m.clone()).await;
    let shown = shown.must("previewing `same_unit`")?.data;
    ensure!(
        shown.breaches.is_empty() && shown.lossless,
        "the preflight of `same_unit` over sound legs lists no breach: {shown:?}"
    );
    let applied = l.cat.migrate_apply(&l.own, m, &shown.report_id).await;
    applied.must("applying `same_unit` over sound legs")?;
    // With it in force, another constraint's migration judges it again.
    let m = leg_with(true, &[("from_one", "amount >= 1")])?;
    let shown = l.cat.migrate(&l.own, m.clone()).await;
    let shown = shown.must("previewing `from_one`")?.data;
    ensure!(
        shown.breaches.is_empty() && shown.lossless,
        "the preflight of `from_one` beside `same_unit` lists no breach: {shown:?}"
    );
    let applied = l.cat.migrate_apply(&l.own, m, &shown.report_id).await;
    applied.must("applying `from_one`")?;
    Ok(())
}

async fn a_migration_lists_the_leg_its_account_does_not_agree_with(store: Store) -> Held {
    let legs = [("L-1", "EUR"), ("L-2", "USD"), ("L-3", "EUR")];
    let l = bare_legs(store.as_ref(), &legs).await?;
    let shown = l.cat.migrate(&l.own, leg_with(true, &[])?).await;
    let shown = shown.must("previewing `same_unit`")?.data;
    let entry = shown.breaches.iter().map(|b| {
        let keys = b.sample_keys.iter().map(|k| k.to_string());
        (
            b.constraint.to_string(),
            b.records,
            keys.collect::<Vec<_>>(),
        )
    });
    ensure!(
        entry.collect::<Vec<_>>() == [("same_unit".to_owned(), 1, vec!["L-2".to_owned()])]
            && !shown.lossless,
        "the preflight lists `L-2` alone breaking `same_unit`: {shown:?}"
    );
    Ok(())
}

async fn a_migration_under_a_refusing_step_is_not_granted_where_its_account_is_lowered(
    store: Store,
) -> Held {
    let l = bare_legs(store.as_ref(), &[("L-1", "EUR"), ("L-2", "USD")]).await?;
    // `A-1`'s unit is lowered to one who reads it elsewhere.
    let g = json!({"default": "read", "schema": true, "restricted": true,
        "types": {"book_account": {"hide_where": [
        {"field": "id", "values": ["A-1"], "fields": {"unit": "none"}}]}}});
    let who = holder(store.as_ref(), "lowered", g);
    let m = leg_with(true, &[])?;
    let shown = l.cat.migrate(&who, m.clone()).await;
    let shown = shown.must("previewing `same_unit` lowered")?.data;
    ensure!(
        shown.breaches.is_empty() && shown.lossless,
        "one told `A-1` without its unit is listed no leg of `same_unit`: {shown:?}"
    );
    let head = store.head().await.must("reading the head")?;
    let a = l.cat.migrate_apply(&who, m.clone(), &shown.report_id).await;
    ensure!(
        matches!(reason(&a), Some(Refusal::NotGranted)),
        "applying `same_unit` over `A-1` lowered is `not_granted`; it answered {a:?}"
    );
    head_unmoved(store.as_ref(), head, "a migration not granted").await?;
    let shown = l.cat.migrate(&l.own, m).await;
    let shown = shown.must("previewing `same_unit`")?.data;
    let listed = (shown.breaches.iter()).map(|b| {
        (
            b.records,
            b.sample_keys.iter().map(|k| k.to_string()).collect(),
        )
    });
    ensure!(
        listed.collect::<Vec<(u64, Vec<String>)>>() == [(1, vec!["L-2".to_owned()])]
            && !shown.lossless,
        "the owner is listed `L-2` breaking `same_unit`: {shown:?}"
    );
    Ok(())
}

async fn a_declaration_computing_a_leg_again_reads_its_account_at_the_head(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(account_type("book_account", "authored", false))
        .await?;
    let leg = |twice: &str| {
        let mut leg = leg_type("leg", "book_account", "rest >= 0 and unit = account.unit");
        leg["fields"].as_array_mut().unwrap().push(json!({
            "name": "rest", "type": {"kind": "number"}, "authority": "derived",
            "derived": twice, "depends_on": ["amount"]}));
        leg
    };
    l.declare_json(leg("amount * 2")).await?;
    l.upsert("book_account", "A-1", json!({"unit": "EUR"}))
        .await?;
    for k in ["L-1", "L-2"] {
        put_leg(&l, k, json!("A-1"), "EUR")
            .await
            .must("a sound leg")?;
    }
    let again = l.declare_json(leg("amount * 3")).await;
    ensure!(
        again.is_ok(),
        "computing sound legs again is taken, as no leg leaves breaking `same_unit`: {again:?}"
    );
    Ok(())
}

async fn a_step_reads_a_source_an_authored_an_admitted_and_a_shared_field(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    for (tag, authority, admits) in [
        ("source", "source", false),
        ("authored", "authored", false),
        ("admitted", "authored", true),
        ("shared", "shared", false),
    ] {
        let (acct, leg) = (format!("acct_{tag}"), format!("leg_{tag}"));
        l.declare_json(account_type(&acct, authority, admits))
            .await?;
        l.declare_json(leg_type(&leg, &acct, "unit = account.unit"))
            .await?;
        if authority == "authored" && !admits {
            l.upsert(&acct, "A-1", json!({"unit": "EUR"})).await?;
        } else {
            let fed = fed_whole(&l, vec![account_record(&acct, "A-1", "EUR")]).await;
            fed.doing(format!("feeding the {tag} account"))?;
        }
        let fields = |unit: &str| json!({"account": "A-1", "unit": unit});
        let held = try_upsert(l.cat.as_ref(), &l.own, &leg, "L-1", fields("EUR")).await;
        let broke = try_upsert(l.cat.as_ref(), &l.own, &leg, "L-2", fields("USD")).await;
        ensure!(
            held.is_ok() && step_broke(broke.as_ref().err(), &leg, "L-2"),
            "over a {tag} unit, a leg in EUR is taken and one in USD refused: {held:?}, {broke:?}"
        );
    }
    Ok(())
}

async fn a_step_beyond_a_stored_field_is_refused_at_its_declaration(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(
        json!({"declare": "type", "name": "wide", "key": ["id"], "insert_only": true,
        "fields": [
            {"name": "id", "type": {"kind": "text"}},
            {"name": "unit", "type": {"kind": "text"}},
            {"name": "state", "type": {"kind": "text"}, "authority": "verb", "initial": "open"},
            {"name": "label", "type": {"kind": "text"}, "authority": "derived",
             "derived": "unit", "depends_on": ["unit"]},
            {"name": "parent", "type": {"kind": "reference", "target": "wide"}}]}),
    )
    .await?;
    l.declare_json(
        json!({"declare": "type", "name": "plain", "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}}, {"name": "unit", "type": {"kind": "text"}}]}),
    )
    .await?;
    let borrow = json!({"declare": "borrow", "name": "partner", "lender": "north",
        "key": [{"name": "id", "kind": "text"}]});
    l.declare_json(borrow).await?;
    let referring = |holds: &str| {
        json!({"declare": "type", "name": "leg", "key": ["id"], "fields": [
            {"name": "id", "type": {"kind": "text"}},
            {"name": "unit", "type": {"kind": "text"}},
            {"name": "account", "type": {"kind": "reference", "target": "wide"}},
            {"name": "plain", "type": {"kind": "reference", "target": "plain"}},
            {"name": "partner", "type": {"kind": "reference", "target": "partner"}}],
            "constraints": [{"name": "same_unit", "holds": holds}]})
    };
    let f = |n: &str| FieldName::from(n);
    let cases = [
        ("unit = account.parent.unit", Beyond::PastOneStep),
        (
            "unit = plain.unit",
            Beyond::StepNotInsertOnly { field: f("plain") },
        ),
        (
            "unit = partner.id",
            Beyond::StepBorrowed {
                field: f("partner"),
            },
        ),
        (
            "unit = account.state",
            Beyond::StepOntoVerb { field: f("state") },
        ),
        (
            "unit = account.label",
            Beyond::StepOntoFilled { field: f("label") },
        ),
        ("not changed(account.unit)", Beyond::StepInOneWrite),
    ];
    let mut wrong = Vec::new();
    for (holds, want) in cases {
        let a = try_declare(&l, referring(holds)).await?;
        let right = matches!(invalid_case(&a),
            Some(Case::ConstraintReadsBeyond { constraint, reads })
                if constraint.as_str() == "same_unit" && **reads == want);
        if !right {
            wrong.push(format!("`{holds}` is due {want:?}; it answered {a:?}"));
        }
    }
    let a = try_declare(&l, referring("unit = account.nothing")).await?;
    if !matches!(invalid_case(&a), Some(Case::UnknownField { .. })) {
        wrong.push(format!(
            "`account.nothing` is due `unknown_field`; it answered {a:?}"
        ));
    }
    let mut author = holder(
        store.as_ref(),
        "author",
        json!({"default": "write", "types": {"wide": {"fields": {"unit": "none"}}}}),
    );
    (author.grants.schema, author.grants.restricted) = (true, true);
    let d: Declaration = serde_json::from_value(referring("unit = account.unit"))
        .doing("the check's declaration does not read")?;
    let a = l.cat.declare(&author, d).await;
    if !matches!(reason(&a), Some(Refusal::NotGranted)) {
        wrong.push(format!(
            "an author kept from `wide.unit` is due `not_granted`; it answered {a:?}"
        ));
    }
    let a = try_declare(&l, referring("unit = account.unit or unit = account.id")).await?;
    if a.is_err() {
        wrong.push(format!(
            "a step onto a stored and a key field is taken; it answered {a:?}"
        ));
    }
    ensure!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

async fn a_change_of_the_referred_type_keeps_what_a_step_reads(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(account_type("book_account", "authored", false))
        .await?;
    l.declare_json(leg_type("leg", "book_account", "unit = account.unit"))
        .await?;
    let mut wider = account_type("book_account", "authored", false);
    if let Some(f) = wider["fields"].as_array_mut() {
        f.push(json!({"name": "branch", "type": {"kind": "text"}}));
    }
    let a = try_declare(&l, wider.clone()).await?;
    ensure!(
        a.is_ok(),
        "adding a field the step does not read is taken; it answered {a:?}"
    );
    let mut off = wider.clone();
    off["insert_only"] = json!(false);
    let mut filled = wider.clone();
    filled["fields"][1] = json!({"name": "unit", "type": {"kind": "text"},
        "authority": "derived", "derived": "note", "depends_on": ["note"]});
    let mut retyped = wider.clone();
    retyped["fields"][1] = json!({"name": "unit", "type": {"kind": "number"}});
    let want = Beyond::StepMoved {
        ty: "book_account".into(),
        field: "unit".into(),
    };
    let mut wrong = Vec::new();
    for (what, d) in [("off insert-only", &off), ("filled", &filled)] {
        let a = try_declare(&l, d.clone()).await?;
        let right = matches!(invalid_case(&a),
            Some(Case::ConstraintReadsBeyond { reads, .. }) if **reads == want);
        if !right {
            wrong.push(format!("`unit` {what} is due {want:?}; it answered {a:?}"));
        }
    }
    l.upsert("book_account", "A-1", json!({"unit": "EUR"}))
        .await?;
    // A declaration that retypes a field is refused `reshapes` whatever
    // reads it; a migration retypes it, and one that drops it as well.
    let mut dropped = wider.clone();
    dropped["fields"].as_array_mut().map(|f| f.remove(1));
    for (what, to) in [("retyping", retyped), ("dropping", dropped)] {
        let a = l.cat.migrate(&l.own, Migration::to(type_of(to)?)).await;
        let right = matches!(case_of(&a),
            Some(Case::ConstraintReadsBeyond { reads, .. }) if **reads == want);
        if !right {
            wrong.push(format!(
                "a migration {what} `unit` is due {want:?}; it answered {a:?}"
            ));
        }
    }
    let mut untold = holder(
        store.as_ref(),
        "author",
        json!({"default": "write", "types": {"leg": {"default": "none"}}}),
    );
    (untold.grants.schema, untold.grants.restricted) = (true, true);
    let d: Declaration =
        serde_json::from_value(off).doing("the check's declaration does not read")?;
    let a = l.cat.declare(&untold, d).await;
    if !matches!(reason(&a), Some(Refusal::NotGranted)) {
        wrong.push(format!(
            "an author not told `same_unit` is due `not_granted`; it answered {a:?}"
        ));
    }
    ensure!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

async fn the_referring_write_reads_the_record_at_head_with_its_unit_laid_over(
    store: Store,
) -> Held {
    let l = books(&store).await?;
    put_leg(&l, "L-1", json!("A-1"), "EUR")
        .await
        .must("a leg in EUR")?;
    let moved = try_upsert(
        l.cat.as_ref(),
        &l.own,
        "leg",
        "L-1",
        json!({"account": "A-2"}),
    )
    .await;
    ensure!(
        leg_broke(&moved, "L-1"),
        "moving L-1 onto the USD account is judged and refused; it answered {moved:?}"
    );
    let none = put_leg(&l, "L-2", Value::Null, "EUR").await;
    let missing = put_leg(&l, "L-3", json!("A-9"), "EUR").await;
    ensure!(
        leg_broke(&none, "L-2"),
        "a null account compares false: {none:?}"
    );
    // A key no record holds is refused by the reference itself, before
    // the constraint reads anything through it.
    ensure!(
        missing.is_err() && !leg_broke(&missing, "L-3"),
        "a missing account is refused by its reference, not by `same_unit`: {missing:?}"
    );
    put_leg(&l, "L-4", json!("A-2"), "USD")
        .await
        .must("a leg in USD")?;
    l.retire("book_account", "A-2").await?;
    // The reference is neither sent nor moved, so it is not judged again
    // (032), and the retired account's stored `unit` is read.
    let kept = try_upsert(l.cat.as_ref(), &l.own, "leg", "L-4", json!({"amount": 6})).await;
    let moved = try_upsert(l.cat.as_ref(), &l.own, "leg", "L-4", json!({"unit": "EUR"})).await;
    ensure!(
        kept.is_ok() && leg_broke(&moved, "L-4"),
        "a retired account is read as stored: {kept:?}, {moved:?}"
    );
    let proposal = |ty: &str, key: &str, fields: Value| ProposedWrite::Upsert {
        ty: ty.into(),
        key: key.into(),
        patch: patch(fields),
        opts: WriteOpts::default(),
    };
    // A leg proposed holding is judged again at its accept, against the
    // account as it stands then (128).
    l.upsert("book_account", "A-5", json!({"unit": "EUR"}))
        .await?;
    let w = proposal("leg", "L-5", json!({"account": "A-5", "unit": "EUR"}));
    let id = match l.cat.propose(&l.own, w, "review".into()).await {
        Ok(Outcome::Proposed { proposal, .. }) => proposal,
        other => return Err(Failure::new(format!("a proposal is due: {other:?}"))),
    };
    unit_of(&l, &l.own, "A-5", "GBP")
        .await
        .must("an account with no leg moves")?;
    let a = l.cat.accept(&l.own, &id).await;
    ensure!(
        leg_broke(&a, "L-5"),
        "a leg's accept reads the account at the head; it answered {a:?}"
    );
    for unit in ["USD", "EUR"] {
        let (t, k) = (TypeName::from("leg"), RecordKey::from("L-6"));
        let sent = patch(json!({"account": "A-1", "unit": unit}));
        let head = store.head().await.must("reading the head")?;
        let judged = store
            .upsert_preflight(&l.own, WriteContext::default(), &t, &k, sent, None)
            .await;
        head_unmoved(store.as_ref(), head, "a preflight").await?;
        let written = put_leg(&l, "L-6", json!("A-1"), unit).await;
        ensure!(
            judged.is_err() == written.is_err()
                && leg_broke(&judged, "L-6") == leg_broke(&written, "L-6"),
            "the preflight of an {unit} leg answers what the write does: {judged:?}, {written:?}"
        );
    }
    Ok(())
}

async fn a_write_of_the_referred_record_steps_back_to_its_legs(store: Store, given: Given) -> Held {
    let l = books(&store).await?;
    for (leg, unit, account) in [
        ("L-1", "EUR", "A-1"),
        ("L-2", "EUR", "A-1"),
        ("L-3", "USD", "A-2"),
    ] {
        put_leg(&l, leg, json!(account), unit).await.must("a leg")?;
    }
    let a = unit_of(&l, &l.own, "A-1", "USD").await;
    ensure!(
        leg_broke(&a, "L-1"),
        "the first leg in key order is named; it answered {a:?}"
    );
    let a = try_upsert(
        l.cat.as_ref(),
        &l.own,
        "book_account",
        "A-1",
        json!({"note": "n"}),
    )
    .await;
    ensure!(
        a.is_ok(),
        "a field no step reads moves freely; it answered {a:?}"
    );
    let proposal = |ty: &str, key: &str, unit: &str| ProposedWrite::Upsert {
        ty: ty.into(),
        key: key.into(),
        patch: patch(json!({"unit": unit})),
        opts: WriteOpts::default(),
    };
    let propose = async |w| match l.cat.propose(&l.own, w, "review".into()).await {
        Ok(Outcome::Proposed { proposal, .. }) => Ok(proposal),
        other => Err(Failure::new(format!("a proposal is due: {other:?}"))),
    };
    l.declare_as(
        write_verb("to_gbp", "book_account", "unit", "'GBP'"),
        "a verb moving the unit",
    )
    .await?;
    let called = (l.cat)
        .call(
            &l.own,
            &"to_gbp".into(),
            Some(&"A-1".into()),
            patch(json!({})),
            Default::default(),
        )
        .await;
    ensure!(
        leg_broke(&called, "L-1"),
        "a verb's move is stepped back; it answered {called:?}"
    );
    // A proposal is granted the step back at its propose and filed; its
    // accept judges the legs.
    let filed = propose(proposal("book_account", "A-1", "CHF")).await?;
    let a = l.cat.accept(&l.own, &filed).await;
    ensure!(
        leg_broke(&a, "L-1"),
        "an accept moving `unit` is stepped back; it answered {a:?}"
    );
    // One proposed while no leg referred is stepped back at its accept: its
    // propose granted the step back, so its proposer held `restricted`.
    l.upsert("book_account", "A-3", json!({"unit": "EUR"}))
        .await?;
    let lone = propose(proposal("book_account", "A-3", "CHF")).await?;
    put_leg(&l, "L-9", json!("A-3"), "EUR")
        .await
        .must("a leg")?;
    let a = l.cat.accept(&l.own, &lone).await;
    ensure!(
        leg_broke(&a, "L-9"),
        "an accept moving `unit` is stepped back; it answered {a:?}"
    );
    l.retire("leg", "L-3").await?;
    let a = unit_of(&l, &l.own, "A-2", "JPY").await;
    ensure!(a.is_ok(), "a retired leg is not judged; it answered {a:?}");
    // A move every leg holds walks them all, reading the moved value.
    l.declare_json(account_type("wide_account", "authored", false))
        .await?;
    let holds = "unit = account.unit or account.unit = 'ANY'";
    l.declare_json(leg_type("wide_leg", "wide_account", holds))
        .await?;
    l.upsert("wide_account", "W-1", json!({"unit": "EUR"}))
        .await?;
    for k in ["W-L1", "W-L2"] {
        let fields = json!({"account": "W-1", "unit": "EUR", "amount": 5});
        l.upsert("wide_leg", k, fields).await?;
    }
    let a = try_upsert(
        l.cat.as_ref(),
        &l.own,
        "wide_account",
        "W-1",
        json!({"unit": "ANY"}),
    )
    .await;
    ensure!(
        a.is_ok(),
        "a move every leg holds is taken; it answered {a:?}"
    );
    // The account and every leg on it moved in one append hold: each leg
    // holds at its propose, and the append is judged as it leaves them.
    let mut together = Vec::new();
    for (ty, key) in [
        ("wide_account", "W-1"),
        ("wide_leg", "W-L1"),
        ("wide_leg", "W-L2"),
    ] {
        together.push(propose(proposal(ty, key, "USD")).await?);
    }
    let a = l.cat.accept_many(&l.own, &together).await;
    ensure!(
        a.is_ok(),
        "the account and its legs moved in one append are taken; it answered {a:?}"
    );
    let store = at_one_set_change(&given, store, "a lake of one set change").await?;
    let l = Lake::of(store.as_ref());
    let a = unit_of(&l, &l.own, "A-1", "SEK").await;
    ensure!(
        matches!(refused_on(&a), Some((f, Refusal::TooLarge { max: 1 })) if f == "same_unit"),
        "two legs to judge past one set change is `too_large` on `same_unit`; it answered {a:?}"
    );
    let a = unit_of(&l, &l.own, "A-3", "SEK").await;
    ensure!(
        leg_broke(&a, "L-9"),
        "one leg to judge at one set change is judged; it answered {a:?}"
    );
    Ok(())
}

async fn a_step_is_granted_on_both_sides(store: Store) -> Held {
    let l = books(&store).await?;
    put_leg(&l, "L-1", json!("A-1"), "EUR")
        .await
        .must("a leg")?;
    let clerk = holder(
        store.as_ref(),
        "clerk",
        json!({"default": "write", "types": {"book_account": {"fields": {"unit": "none"}}}}),
    );
    let fields = json!({"account": "A-1", "unit": "EUR"});
    let a = try_upsert(l.cat.as_ref(), &clerk, "leg", "L-2", fields).await;
    ensure!(
        matches!(reason(&a), Some(Refusal::NotGranted)),
        "a writer of a leg kept from the account's unit is not granted; it answered {a:?}"
    );
    // A write of the leg that would hold is refused all the same.
    l.upsert("book_account", "A-1", json!({"note": "secret"}))
        .await?;
    let leg_side = [
        (
            "not reading the leg's reference",
            json!({"types": {"leg": {"fields": {"account": "none"}}}}),
        ),
        (
            "withheld the account",
            json!({"types": {"book_account": {"default": "none"}}}),
        ),
        (
            "outside `only` on the account",
            json!({"types": {"book_account": {"only": {"note": "mine"}}}}),
        ),
        (
            "kept from the account's unit where it is hidden",
            json!({"types": {"book_account": {"hide_where": [
            {"field": "note", "values": ["secret"], "fields": {"unit": "none"}}]}}}),
        ),
    ];
    for (i, (what, mut g)) in leg_side.into_iter().enumerate() {
        g["default"] = json!("write");
        let who = holder(store.as_ref(), &format!("clerk{i}"), g);
        // A new leg names its account where its writer sees the reference.
        let fields = if i < 2 {
            json!({"unit": "EUR"})
        } else {
            json!({"account": "A-1", "unit": "EUR"})
        };
        let a = try_upsert(l.cat.as_ref(), &who, "leg", &format!("L-1{i}"), fields).await;
        // Outside `only`, the account is not there for the writer to name.
        let refused = if i == 2 {
            matches!(case_of(&a), Some(Case::NotLive { key, .. }) if key.as_str() == "A-1")
        } else {
            matches!(reason(&a), Some(Refusal::NotGranted))
        };
        ensure!(
            refused,
            "a writer of a leg {what} is refused; it answered {a:?}"
        );
    }
    l.declare_as(
        write_verb("to_gbp", "book_account", "unit", "'GBP'"),
        "a verb moving the unit",
    )
    .await?;
    let grants = [
        ("without `restricted`", json!({"default": "write"}), false),
        (
            "with `restricted`",
            json!({"default": "write", "restricted": true}),
            true,
        ),
        (
            "under `only` on the leg",
            json!({"default": "write", "restricted": true,
            "types": {"leg": {"only": {"memo": "mine"}}}}),
            false,
        ),
        (
            "kept from the leg's unit",
            json!({"default": "write", "restricted": true,
            "types": {"leg": {"fields": {"unit": "none"}}}}),
            false,
        ),
    ];
    for (i, (what, g, granted)) in grants.into_iter().enumerate() {
        let who = holder(store.as_ref(), &format!("keeper{i}"), g);
        let a = unit_of(&l, &who, "A-2", &format!("U{i}")).await;
        let broke = unit_of(&l, &who, "A-1", "USD").await;
        // A proposal is granted at its propose as the write would be.
        let w = ProposedWrite::Upsert {
            ty: "book_account".into(),
            key: "A-1".into(),
            patch: patch(json!({"unit": "USD"})),
            opts: WriteOpts::default(),
        };
        let p = l.cat.propose(&who, w, "review".into()).await;
        // And a proposal of a verb's move of it.
        let call = ProposedWrite::Call {
            verb: "to_gbp".into(),
            key: Some("A-1".into()),
            payload: patch(json!({})),
            opts: WriteOpts::default(),
        };
        let v = l.cat.propose(&who, call, "review".into()).await;
        let right = match granted {
            true => a.is_ok() && leg_broke(&broke, "L-1") && p.is_ok() && v.is_ok(),
            false => {
                [&a, &broke]
                    .iter()
                    .all(|a| matches!(reason(a), Some(Refusal::NotGranted)))
                    && [&p, &v]
                        .iter()
                        .all(|p| matches!(reason(p), Some(Refusal::NotGranted)))
            }
        };
        ensure!(
            right,
            "a writer of the account {what} is {}: {a:?}, {broke:?}, {p:?}, {v:?}",
            if granted {
                "granted the step back"
            } else {
                "not granted, naming nothing"
            }
        );
    }
    Ok(())
}

async fn acts_leave_the_leg_standing_and_report_it(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(account_type("book_account", "source", false))
        .await?;
    l.declare_json(leg_type("leg", "book_account", "unit = account.unit"))
        .await?;
    for (a, leg) in [("A-1", "L-1"), ("A-2", "L-2")] {
        fed_whole(&l, vec![account_record("book_account", a, "EUR")])
            .await
            .doing("feeding an account")?;
        put_leg(&l, leg, json!(a), "EUR").await.must("a leg")?;
    }
    let listed_on = |breaches: &[lakelands_api::write::Breach], ty: &str, leg: &str| {
        breaches.iter().any(|b| {
            b.constraint.as_str() == "same_unit"
                && b.ty.as_str() == ty
                && b.sample_keys.contains(&RecordKey::from(leg))
        })
    };
    let listed =
        |breaches: &[lakelands_api::write::Breach], leg: &str| listed_on(breaches, "leg", leg);
    let erased = store
        .erase_values(
            &Selection::Record {
                ty: "book_account".into(),
                key: "A-1".into(),
                field: Some("unit".into()),
            },
            false,
            None,
            false,
        )
        .await
        .must("erasing the unit a leg reads, which is not refused")?;
    ensure!(
        listed(&erased.breaches, "L-1"),
        "the erase report lists L-1 under `same_unit`; it listed {:?}",
        erased.breaches
    );
    let next = put_leg(&l, "L-3", json!("A-1"), "EUR").await;
    ensure!(
        leg_broke(&next, "L-3"),
        "the next leg on the erased unit is refused; it answered {next:?}"
    );
    let taken = store
        .remove_values(
            &SourceId::from("wire"),
            &Selection::Delivery("A-2".into()),
            false,
            None,
        )
        .await
        .must("taking the account back, which is not refused")?;
    ensure!(
        listed(&taken.breaches, "L-2"),
        "the take-back report lists L-2 under `same_unit`; it listed {:?}",
        taken.breaches
    );
    let stands = l.read("leg", "L-2").await?;
    ensure!(
        stands.key.as_str() == "L-2",
        "the leg stands after the take-back"
    );
    fed_whole(&l, vec![account_record("book_account", "A-3", "EUR")])
        .await
        .doing("feeding a third account")?;
    put_leg(&l, "L-4", json!("A-3"), "EUR")
        .await
        .must("a leg")?;
    let purged = store
        .purge_source(
            &SourceId::from("wire"),
            Some(&TypeName::from("book_account")),
            None,
        )
        .await
        .must("purging the accounts, which is not refused")?;
    ensure!(
        listed(&purged.breaches, "L-4"),
        "the purge report lists L-4 under `same_unit`; it listed {:?}",
        purged.breaches
    );
    let next = try_upsert(l.cat.as_ref(), &l.own, "leg", "L-4", json!({"unit": "USD"})).await;
    ensure!(
        leg_broke(&next, "L-4"),
        "the next write of L-4 is judged and refused; it answered {next:?}"
    );
    // An authored field is erased as a source's is.
    l.declare_json(account_type("own_account", "authored", false))
        .await?;
    l.declare_json(leg_type("own_leg", "own_account", "unit = account.unit"))
        .await?;
    l.upsert("own_account", "O-1", json!({"unit": "EUR"}))
        .await?;
    let fields = json!({"account": "O-1", "unit": "EUR", "amount": 5});
    l.upsert("own_leg", "OL-1", fields.clone()).await?;
    let erased = store
        .erase_values(
            &Selection::Record {
                ty: "own_account".into(),
                key: "O-1".into(),
                field: Some("unit".into()),
            },
            false,
            None,
            false,
        )
        .await
        .must("erasing an authored unit a leg reads, which is not refused")?;
    ensure!(
        listed_on(&erased.breaches, "own_leg", "OL-1"),
        "the erase of an authored unit lists OL-1; it listed {:?}",
        erased.breaches
    );
    let next = try_upsert(l.cat.as_ref(), &l.own, "own_leg", "OL-2", fields).await;
    ensure!(
        step_broke(next.as_ref().err(), "own_leg", "OL-2"),
        "the next leg on the erased authored unit is refused; it answered {next:?}"
    );
    // A move of the account steps back to a leg whose other step a purge
    // took, and reads that one as not there.
    l.declare_json(account_type("contra", "source", false))
        .await?;
    l.declare_json(
        json!({"declare": "type", "name": "pair_leg", "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}},
        {"name": "account", "type": {"kind": "reference", "target": "own_account"}},
        {"name": "contra", "type": {"kind": "reference", "target": "contra"}}],
        "constraints": [{"name": "same_unit", "holds": "account.unit != contra.unit"}]}),
    )
    .await?;
    l.upsert("own_account", "O-2", json!({"unit": "USD"}))
        .await?;
    fed_whole(&l, vec![account_record("contra", "C-1", "EUR")])
        .await
        .doing("feeding a contra account")?;
    l.upsert(
        "pair_leg",
        "P-1",
        json!({"account": "O-2", "contra": "C-1"}),
    )
    .await?;
    store
        .purge_source(
            &SourceId::from("wire"),
            Some(&TypeName::from("contra")),
            None,
        )
        .await
        .must("purging the contra accounts, which is not refused")?;
    let moved = try_upsert(
        l.cat.as_ref(),
        &l.own,
        "own_account",
        "O-2",
        json!({"unit": "GBP"}),
    )
    .await;
    ensure!(
        step_broke(moved.as_ref().err(), "pair_leg", "P-1"),
        "a move stepping back to a leg whose contra was purged is refused; it answered {moved:?}"
    );
    Ok(())
}

/// `book_account` (and `n`) `A-7` in EUR, `A-8` in USD and `A-9` in
/// `nine`, each with `note` `mine` but `A-9`; the value type `cur` (and
/// `n`) of EUR and USD; and `leg_w` (and `n`) holding `legs`, each a key,
/// its account and its unit, to which the owner adds `same_unit: unit =
/// account.unit`, `at_ingest`, by a migration.
async fn wire_books(
    store: &Store,
    n: &str,
    (at_ingest, nine): (&str, &str),
    legs: &[(&str, &str, &str)],
) -> Result<Lake, Failure> {
    let l = Lake::of(store.as_ref());
    let (account, cur) = (format!("book_account{n}"), format!("cur{n}"));
    l.declare_json(account_type(&account, "authored", false))
        .await?;
    l.declare_json(
        json!({"declare": "value_type", "name": cur, "kind": "text", "one_of": ["EUR", "USD"]}),
    )
    .await?;
    let mut leg = json!({"declare": "type", "name": format!("leg_w{n}"), "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}},
        {"name": "account", "type": {"kind": "reference", "target": account}},
        {"name": "unit", "type": {"kind": "text", "value_type": cur}}]});
    l.declare_json(leg.clone()).await?;
    let accounts = [
        ("A-7", "EUR", "mine"),
        ("A-8", "USD", "mine"),
        ("A-9", nine, "theirs"),
    ];
    for (a, unit, note) in accounts {
        l.upsert(&account, a, json!({"unit": unit, "note": note}))
            .await?;
    }
    for (w, a, unit) in legs {
        l.upsert(&format!("leg_w{n}"), w, json!({"account": a, "unit": unit}))
            .await?;
    }
    leg["constraints"] =
        json!([{"name": "same_unit", "holds": "unit = account.unit", "at_ingest": at_ingest}]);
    let m = Migration::to(type_of(leg)?);
    let shown = l.cat.migrate(&l.own, m.clone()).await;
    let shown = shown.must("previewing `same_unit` on `leg_w`")?.data;
    let applied = l.cat.migrate_apply(&l.own, m, &shown.report_id).await;
    applied.must("applying `same_unit` on `leg_w`")?;
    Ok(l)
}

/// `cur` (and `n`) of USD alone, EUR renamed USD.
fn to_usd(n: &str) -> Result<lakelands_api::write::ValueTypeMigration, Failure> {
    let to = json!({"name": format!("cur{n}"), "kind": "text", "one_of": ["USD"]});
    Ok(lakelands_api::write::ValueTypeMigration {
        to: serde_json::from_value(to).map_err(|e| Failure::new(e.to_string()))?,
        renames: vec![("EUR".into(), "USD".into())],
    })
}

/// What `who` is listed of `same_unit` by `to_usd`: its count and keys.
async fn same_unit_listed(l: &Lake, who: &Principal) -> Result<Vec<(u64, Vec<String>)>, Failure> {
    let shown = l.cat.migrate_value_type(who, to_usd("")?).await;
    let shown = shown.must("previewing `cur` of USD alone")?.data;
    let b = shown.breaches.iter();
    let b = b.filter(|b| b.constraint.as_str() == "same_unit");
    let keys = |b: &[RecordKey]| b.iter().map(|k| k.to_string()).collect();
    Ok(b.map(|b| (b.records, keys(&b.sample_keys))).collect())
}

/// `who`, reading every field, with `schema` and `restricted`, and
/// `book_account{n}.unit` of `unit`.
fn wire_reader(store: &Store, who: &str, n: &str, unit: Access) -> Principal {
    let account = format!("book_account{n}");
    let mut p = field_access(store.as_ref(), who, &account, &[("unit", unit)]);
    (p.grants.schema, p.grants.restricted) = (true, true);
    p
}

async fn a_value_type_migration_tells_a_step_to_a_reader_of_its_far_field(store: Store) -> Held {
    let legs = [("W-8", "A-8", "USD"), ("W-9", "A-9", "EUR")];
    let l = wire_books(&store, "", ("admit", "EUR"), &legs).await?;
    let owner = same_unit_listed(&l, &l.own).await?;
    ensure!(
        owner == [(1, vec!["W-9".to_owned()])],
        "the owner is listed `W-9` breaking `same_unit` once EUR is USD: {owner:?}"
    );
    for (what, a) in [("kept", Access::None), ("masked", Access::Masked)] {
        let listed = same_unit_listed(&l, &wire_reader(&store, what, "", a)).await?;
        ensure!(
            listed.is_empty(),
            "one {what} from the account's unit is listed nothing of `same_unit`: {listed:?}"
        );
    }
    Ok(())
}

async fn a_value_type_migration_under_a_refusing_step_is_not_granted_unread(store: Store) -> Held {
    // Once EUR is USD, `W-9` breaks `same_unit` where `A-9` and it are in
    // EUR, and holds where both are in USD.
    for (n, nine) in [("", "EUR"), ("_held", "USD")] {
        let legs = [("W-8", "A-8", "USD"), ("W-9", "A-9", nine)];
        let l = wire_books(&store, n, ("refuse", nine), &legs).await?;
        let owner = l.cat.migrate_value_type(&l.own, to_usd(n)?).await;
        let judged = if nine == "EUR" {
            left_broken(&owner, ("same_unit", &format!("leg_w{n}"), 1))
        } else {
            owner.is_ok()
        };
        ensure!(
            judged,
            "the owner's renames over `A-9` in {nine} are judged; it answered {owner:?}"
        );
        // `A-9`'s unit is lowered to one who reads it elsewhere; in EUR,
        // `W-9` is moved.
        let g = json!({"default": "read", "schema": true, "restricted": true,
            "types": {format!("book_account{n}"): {"hide_where": [
            {"field": "note", "values": ["theirs"], "fields": {"unit": "none"}}]}}});
        let lowered = holder(store.as_ref(), &format!("lowered{n}"), g);
        let kept = [("kept", Access::None), ("masked", Access::Masked)];
        let kept = kept.map(|(what, a)| (what, wire_reader(&store, &format!("{what}{n}"), n, a)));
        let lowered = (nine == "EUR").then_some(("lowered", lowered));
        for (what, who) in kept.into_iter().chain(lowered) {
            let a = l.cat.migrate_value_type(&who, to_usd(n)?).await;
            ensure!(
                matches!(reason(&a), Some(Refusal::NotGranted)),
                "one {what} from the account's unit, `A-9` in {nine}, is `not_granted`; it answered {a:?}"
            );
        }
    }
    Ok(())
}

async fn a_value_type_migration_counts_a_leg_only_where_its_account_is_answered(
    store: Store,
) -> Held {
    let legs = [
        ("W-7", "A-7", "EUR"),
        ("W-8", "A-8", "USD"),
        ("W-9", "A-9", "EUR"),
    ];
    let l = wire_books(&store, "", ("admit", "EUR"), &legs).await?;
    let owner = same_unit_listed(&l, &l.own).await?;
    ensure!(
        owner == [(2, vec!["W-7".to_owned(), "W-9".to_owned()])],
        "the owner is listed `W-7` and `W-9` breaking `same_unit`: {owner:?}"
    );
    // `A-9`'s unit is lowered to one who reads it elsewhere.
    let g = json!({"default": "read", "schema": true, "restricted": true,
        "types": {"book_account": {"hide_where": [
        {"field": "note", "values": ["theirs"], "fields": {"unit": "none"}}]}}});
    let listed = same_unit_listed(&l, &holder(store.as_ref(), "lowered", g)).await?;
    ensure!(
        listed == [(1, vec!["W-7".to_owned()])],
        "one told `A-9` without its unit is listed `W-7` alone: {listed:?}"
    );
    // Restricted, `A-9` is not answered to one without `restricted`.
    restrict(store.as_ref(), "book_account", "A-9", "a hold").await?;
    let g = json!({"default": "read", "schema": true});
    let listed = same_unit_listed(&l, &holder(store.as_ref(), "unheld", g)).await?;
    ensure!(
        listed == [(1, vec!["W-7".to_owned()])],
        "one not answered `A-9` is listed `W-7` alone: {listed:?}"
    );
    Ok(())
}
