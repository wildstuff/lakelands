//! A source's contribution is retracted as one
//! (`docs/decisions/039-a-source-is-retracted-as-one.md`).
//!
//! `purge_source` retires every live record a source brought in, across
//! every type it reached, in one append, as `retire` would retire each; a
//! record another hand made or also wrote refuses the whole purge.

use lakelands_api::error::RecordName;
use lakelands_api::seam::AGING_RULE_TYPE;
use lakelands_api::write::{ObjectSetDecl, PurgeReference, PurgeReport};
use lakelands_api::{DeliveryId, IngestOpts, WriteOrigin, ingest_all_with};

use super::erasable::{again, person, with};
use super::stranded::strands;
use crate::fixture::{derived, get_at, ingest, mandate, member_via};
use crate::fixture::{refused_like, source_record, step, type_of};
use crate::prelude::*;

check! { RETIRES_WHAT_IT_BROUGHT = a_purge_retires_every_record_the_source_brought_in_and_no_other, "039: a purge retires, in one append, every live record the source brought in across every type it reached, and leaves other sources' and authored records; the report counts per type" }
check! { KEEPS_HISTORY = a_purged_record_is_still_read_as_of_before_the_purge, "039 and 007: a purge retires, it does not erase: a read as of before it sees the records, and each retirement continues the record's version" }
check! { CO_OWNED_REFUSES = a_record_another_hand_also_wrote_refuses_the_whole_purge, "039 and 058: a record the source brought in that another hand made, a principal or another source, though the source wrote over every value of it, or that one also wrote, refuses the whole purge and its preflight as invalid, naming it, and nothing is appended; forgetting the source keeps it, its preflight naming it co-owned, and retires the records the source made and alone brought" }
check! { LAKES_OWN_VALUES = derived_and_system_values_make_no_owner, "039: a derived value and a value the lake itself wrote (an aging move) make no owner; a cleared authored field co-owns nothing" }
check! { RESTRICTED_PURGED = a_restricted_record_is_purged_too, "039: a purge is the host's act over its lake, so a record under a retention hold is retired with the rest" }
check! { UNSEARCHED = a_type_that_keeps_no_provenance_is_named_and_not_searched, "039 and 010: a type declared without per-field provenance cannot say who brought its records in; the purge names it as unsearched and leaves its records" }
check! { SECOND_PURGE = a_second_purge_appends_nothing_and_the_feed_can_come_back, "039 and log-format §3: a second purge of the same source retires nothing and appends nothing; the same content ingested after a purge is a new ingest" }
check! { REACTS_AS_RETIRE = each_purged_record_reacts_as_a_retire_does_in_the_same_append, "039 and 004: each retirement of a purge is written by `system:lakelands`, origin `system`, context `direct`, and fires the triggers and leaves the object sets a `retire` would, in the same append, caused by that retirement" }
check! { LINKS_STAY = another_sources_links_to_a_purged_record_stay_and_the_walk_skips_it, "039, 035 and 032: the purged source's own link records are retired with it; link records another source brought in, pointing at purged records, stay, and a walk skips the retired end" }
check! { CLEARED_STAYS = a_record_whose_values_from_the_source_were_all_cleared_stays, "039: whose a record is, is read over the fields that hold a value: a record whose values from the source were all cleared holds nothing of it and stays, whether the source brought it in or set and cleared a value on another source's record, while a record still holding one is purged" }

/// The key a record named by a refusal has.
fn key_of(r: &RecordName) -> &str {
    match r {
        RecordName::Of { key, .. } | RecordName::FieldOf { key, .. } => key.as_str(),
        _ => "",
    }
}

/// What a purge refused whole as shared with another hand names: how
/// many records, and the keys of the first.
fn shared(e: &Error) -> Option<(usize, Vec<&str>)> {
    match invalid_case(e) {
        Some(Case::PurgeShared { count, first, .. }) => {
            Some((*count, first.iter().map(key_of).collect()))
        }
        _ => None,
    }
}

/// `partner` (a sourced `name`, an authored `note`) and `invoice` (a
/// sourced `amount`, a shared `status`, a derived `gross`, and the source
/// relation `approved_by` to `partner`); `crm` brings in partners p1 and p2
/// and the invoice c1, `erp` the invoice i1.
async fn lake(store: &dyn LakeStore) -> Held {
    let l = Lake::of(store);
    l.declare(type_decl(
        "partner",
        vec![
            sourced("name", StorageKind::Text),
            field("note", StorageKind::Text),
        ],
    ))
    .await?;
    let mut status = field("status", StorageKind::Text);
    status.authority = Authority::Shared;
    let gross = derived("gross", StorageKind::Number, "amount * 2", &["amount"]);
    let mut invoice = type_decl(
        "invoice",
        vec![sourced("amount", StorageKind::Number), status, gross],
    );
    invoice.relations = vec![RelationDecl {
        name: "approved_by".into(),
        target: "partner".into(),
        cardinality: Cardinality::ManyToOne,
        authority: Authority::Source,
        ..Default::default()
    }];
    l.declare(invoice).await?;
    feed(
        &l,
        "crm",
        vec![
            source_record("partner", "p1", json!({"name": "Harbor"})),
            source_record("partner", "p2", json!({"name": "Cedar"})),
            source_record("invoice", "c1", json!({"amount": 1, "status": "open"})),
        ],
    )
    .await?;
    feed_one(
        &l,
        "erp",
        "invoice",
        "i1",
        json!({"amount": 5, "status": "open"}),
    )
    .await
}

async fn feed(l: &Lake, source: &str, records: Vec<lakelands_api::SourceRecord>) -> Held {
    let (cat, who) = (l.cat.as_ref(), &l.own);
    let fut = ingest(cat, who, source, records);
    fut.await.must(&format!("ingesting from `{source}`"))?;
    Ok(())
}

/// One record of `ty` at `key` brought in from `source`.
async fn feed_one(l: &Lake, source: &str, ty: &str, key: &str, fields: Value) -> Held {
    feed(l, source, vec![source_record(ty, key, fields)]).await
}

/// A purge of `source` from `ty` alone.
async fn purge_from(
    store: &dyn LakeStore,
    source: &str,
    ty: &str,
) -> lakelands_api::Result<PurgeReport> {
    let (source, ty) = (SourceId::from(source), TypeName::from(ty));
    store.purge_source(&source, Some(&ty), None).await
}

/// A report's `references` as plain values: the type, the relation, how
/// many records, and the first of them as `<type> <key>`.
fn referring(report: &PurgeReport) -> Vec<(&str, &str, u64, Vec<String>)> {
    let of = |r: &PurgeReference| (r.first.iter().map(|f| format!("{} {}", f.ty, f.key))).collect();
    let all = report.references.iter();
    all.map(|r| (r.ty.as_str(), r.relation.as_str(), r.records, of(r)))
        .collect()
}

/// A report's `types` as plain values, in the report's order.
fn per(report: &PurgeReport) -> Vec<(&str, u32)> {
    let all = report.types.iter();
    all.map(|t| (t.ty.as_str(), t.retired)).collect()
}

async fn purge(store: &dyn LakeStore, source: &str) -> Result<PurgeReport, Failure> {
    store
        .purge_source(&SourceId::from(source), None, None)
        .await
        .must(&format!("purging `{source}`"))
}

/// Whether `ty` `key` is live at the head.
async fn live(l: &Lake, ty: &str, key: &str) -> Result<bool, Failure> {
    let (cat, who) = (l.cat.as_ref(), &l.own);
    match cat.get(who, &TypeName::from(ty), get_at(key, None)).await {
        Ok(_) => Ok(true),
        Err(Error::NotFound { .. }) => Ok(false),
        Err(e) => Err(Failure::new(format!("reading `{ty}` `{key}`: {e}"))),
    }
}

async fn a_purge_retires_every_record_the_source_brought_in_and_no_other(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    l.upsert("partner", "p3", json!({"note": "ours"})).await?;
    let before = store.head().await.must("reading the head")?;
    let report = purge(store.as_ref(), "crm").await?;
    for (ty, key, want) in [
        ("partner", "p1", false),
        ("partner", "p2", false),
        ("invoice", "c1", false),
        ("invoice", "i1", true),
        ("partner", "p3", true),
    ] {
        let is = live(&l, ty, key).await?;
        ensure!(
            is == want,
            "after purging `crm`, `{ty}` `{key}` is {}, and {} was expected",
            if is { "live" } else { "retired" },
            if want { "live" } else { "retired" }
        );
    }
    let per: Vec<(String, u32)> = report
        .types
        .iter()
        .map(|t| (t.ty.to_string(), t.retired))
        .collect();
    ensure!(
        report.retired == 3 && per == [("invoice".to_owned(), 1), ("partner".to_owned(), 2)],
        "the report says {report:?}; three retired, one invoice and two partners, was expected"
    );
    let head = store.head().await.must("reading the head")?;
    let appended = events_after(store.as_ref(), before).await?;
    let retirements: Vec<Position> = appended
        .iter()
        .filter(|e| matches!(e.body, EventBody::RecordRetired { .. }))
        .map(|e| e.position)
        .collect();
    ensure!(
        retirements.len() == 3 && report.position == head,
        "the purge appended {} retirement(s), and its report names position {} with the head \
         at {head}",
        retirements.len(),
        report.position
    );
    // One act: everything after the purge began is the act's opening, a
    // retirement, the act's close, or caused by one.
    let stray: Vec<&str> = appended
        .iter()
        .filter(|e| e.position <= report.position)
        .filter(|e| {
            !matches!(
                e.body,
                EventBody::RecordRetired { .. }
                    | EventBody::SourcePurged { .. }
                    | EventBody::ActWhole { .. }
            ) && !e.cause.is_some_and(|c| retirements.contains(&c))
        })
        .map(|e| e.body.kind())
        .collect();
    ensure!(
        stray.is_empty(),
        "the purge's append holds events that are neither a retirement nor caused by one: \
         {stray:?}"
    );
    Ok(())
}

async fn a_purged_record_is_still_read_as_of_before_the_purge(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let Lake { cat, own } = &l;
    let before = store.head().await.must("reading the head")?;
    let then = cat
        .get(own, &"partner".into(), get_at("p1", Some(before)))
        .await
        .must("reading `p1` before the purge")?
        .data;
    purge(store.as_ref(), "crm").await?;
    let still = cat
        .get(own, &"partner".into(), get_at("p1", Some(before)))
        .await
        .must("reading `p1` as of before the purge, after it")?
        .data;
    is!(still.fields, then.fields, "as of before the purge, `p1`");
    let retired = events_after(store.as_ref(), before)
        .await?
        .into_iter()
        .find_map(|e| match e.body {
            EventBody::RecordRetired { key, version, .. } if key.as_str() == "p1" => Some(version),
            _ => None,
        })
        .ok_or_else(|| Failure::new("the purge wrote no retirement of `p1`"))?;
    ensure!(
        retired.0 == then.version.0 + 1,
        "`p1` was at version {}, and its retirement is version {}",
        then.version.0,
        retired.0
    );
    Ok(())
}

async fn a_record_another_hand_also_wrote_refuses_the_whole_purge(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    l.upsert("partner", "p1", json!({"note": "called"})).await?;
    // Another source's shared value on `crm`'s invoice.
    feed_one(&l, "erp", "invoice", "c1", json!({"status": "paid"})).await?;
    // Records another hand made, every value of which `crm` wrote over:
    // the author's `c9` and `erp`'s `i1`.
    l.upsert("invoice", "c9", json!({"status": "draft"}))
        .await?;
    for (key, amount) in [("c9", 9), ("i1", 6)] {
        let fields = json!({"amount": amount, "status": "sent"});
        feed_one(&l, "crm", "invoice", key, fields).await?;
    }
    let crm = SourceId::from("crm");
    let before = store.head().await.must("reading the head")?;
    let preflight = store.purge_preflight(&crm, None).await;
    let e = store
        .purge_source(&crm, None, None)
        .await
        .must_fail("purging `crm` while four of its records are co-owned")?;
    let named = |e: &Error| {
        shared(e).is_some_and(|(count, first)| count == 4 && first == ["c1", "c9", "i1", "p1"])
    };
    ensure!(
        matches!(&e, Error::Refused { field: None, .. })
            && named(&e)
            && preflight.as_ref().err().is_some_and(named),
        "the purge and its preflight were refused as {e:?} and {preflight:?}; invalid, naming \
         `c1`, `c9`, `i1` and `p1` and not `p2`, was expected"
    );
    head_unmoved(store.as_ref(), before, "a purge of a co-owned source").await?;
    ensure!(
        live(&l, "partner", "p2").await?,
        "the refused purge retired `p2`"
    );
    // Forgetting `crm` keeps the same four and retires `p2`.
    let pre = store
        .forget_preflight(&crm)
        .await
        .must("the forget preflight")?;
    let co: Vec<&str> = (pre.co_owned.iter())
        .flat_map(|t| t.first.iter().map(|k| k.as_str()))
        .collect();
    store
        .forget_source(&crm, None)
        .await
        .must("forgetting `crm`")?;
    let mut kept = Vec::new();
    let these = [
        ("invoice", "c1"),
        ("invoice", "c9"),
        ("invoice", "i1"),
        ("partner", "p1"),
    ];
    for (ty, key) in these.into_iter().chain([("partner", "p2")]) {
        kept.push(live(&l, ty, key).await?);
    }
    ensure!(
        co == ["c1", "c9", "i1", "p1"] && kept == [true, true, true, true, false],
        "forgetting `crm` names `c1`, `c9`, `i1` and `p1` co-owned, keeps them and retires \
         `p2`; the preflight named {co:?}, and they and `p2` live: {kept:?}"
    );
    Ok(())
}

async fn derived_and_system_values_make_no_owner(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    // The lake moves `i1`'s shared status itself.
    l.upsert(
        AGING_RULE_TYPE,
        "overdue",
        json!({"on": "invoice", "field": "status", "from": "open", "to": "overdue",
               "when": "true"}),
    )
    .await?;
    let fut = store.age(Timestamp::from_date(2026, 3, 1).expect("a date"));
    fut.await.must("aging")?;
    // A person wrote a note on `p2`, then cleared it.
    l.upsert("partner", "p2", json!({"note": "x"})).await?;
    l.upsert("partner", "p2", json!({"note": null})).await?;
    let erp = purge(store.as_ref(), "erp").await?;
    ensure!(
        erp.retired == 1 && !live(&l, "invoice", "i1").await?,
        "`i1` holds a derived `gross` and an aged `status`, which make no owner, and the \
         purge of `erp` answered {erp:?}"
    );
    let crm = purge(store.as_ref(), "crm").await?;
    ensure!(
        crm.retired == 3 && !live(&l, "partner", "p2").await?,
        "`p2`'s authored note was cleared, so it co-owns nothing, and the purge of `crm` \
         answered {crm:?}"
    );
    Ok(())
}

async fn a_restricted_record_is_purged_too(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    store
        .restrict(&"partner".into(), &"p1".into(), "a retention hold".into())
        .await
        .must("restricting `p1`")?;
    let report = purge(store.as_ref(), "crm").await?;
    ensure!(
        report.retired == 3 && !live(&l, "partner", "p1").await?,
        "`p1` is under a hold and was not purged; the report says {report:?}"
    );
    Ok(())
}

async fn a_type_that_keeps_no_provenance_is_named_and_not_searched(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let line = sourced("text", StorageKind::Text);
    let mut lines = type_decl("log_line", vec![line]);
    lines.field_meta = false;
    l.declare(lines).await?;
    feed_one(&l, "crm", "log_line", "l1", json!({"text": "hello"})).await?;
    let report = purge(store.as_ref(), "crm").await?;
    ensure!(
        report.unsearched.iter().any(|t| t.as_str() == "log_line")
            && live(&l, "log_line", "l1").await?,
        "`log_line` keeps no provenance: it is named unsearched and `l1` stays; the report \
         says {report:?}"
    );
    Ok(())
}

async fn a_second_purge_appends_nothing_and_the_feed_can_come_back(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    purge(store.as_ref(), "crm").await?;
    let before = store.head().await.must("reading the head")?;
    let again = purge(store.as_ref(), "crm").await?;
    ensure!(
        again.retired == 0 && again.position == before,
        "a second purge of `crm` answered {again:?}; nothing retired at the head {before} was \
         expected"
    );
    head_unmoved(store.as_ref(), before, "a second purge").await?;
    feed_one(&l, "crm", "partner", "p1", json!({"name": "Harbor"})).await?;
    ensure!(
        live(&l, "partner", "p1").await?,
        "the same content ingested after the purge did not bring `p1` back"
    );
    Ok(())
}

async fn each_purged_record_reacts_as_a_retire_does_in_the_same_append(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let Lake { cat, own } = &l;
    let fut = cat.declare(own, trigger_on("partner_changed", "partner", None));
    fut.await.must("declaring the trigger")?;
    let fut = cat.declare(
        own,
        Declaration::ObjectSet(ObjectSetDecl {
            name: "named".into(),
            of: "partner".into(),
            filter: Condition::from("name is not null"),
            description: None,
            decided_at: Default::default(),
        }),
    );
    fut.await.must("declaring the object set")?;
    // Written again after the set exists, so `p1` is in it.
    feed_one(&l, "crm", "partner", "p1", json!({"name": "Harbor Ltd"})).await?;
    let before = store.head().await.must("reading the head")?;
    purge(store.as_ref(), "crm").await?;
    let events = events_after(store.as_ref(), before).await?;
    let retired = events
        .iter()
        .find(|e| matches!(&e.body, EventBody::RecordRetired { key, .. } if key.as_str() == "p1"))
        .ok_or_else(|| Failure::new("the purge wrote no retirement of `p1`"))?;
    ensure!(
        retired.writer == "system:lakelands"
            && retired.origin == Origin::System
            && retired.context.origin == WriteOrigin::Direct,
        "`p1`'s retirement was written by {} with origin {:?} and context {:?}; \
         `system:lakelands`, origin `system`, context `direct` was expected",
        retired.writer,
        retired.origin,
        retired.context
    );
    let caused = |f: &dyn Fn(&EventBody) -> bool| {
        events
            .iter()
            .any(|e| e.cause == Some(retired.position) && f(&e.body))
    };
    ensure!(
        caused(
            &|b| matches!(b, EventBody::TriggerFired { trigger, .. } if trigger.as_str() == "partner_changed")
        ) && caused(
            &|b| matches!(b, EventBody::ObjectSetChanged { set, joined: false, .. } if set == "named")
        ),
        "`p1`'s retirement did not fire `partner_changed` and leave `named`, caused by it, in \
         the purge's append: {:?}",
        events.iter().map(|e| e.body.kind()).collect::<Vec<_>>()
    );
    Ok(())
}

async fn another_sources_links_to_a_purged_record_stay_and_the_walk_skips_it(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let Lake { cat, own } = &l;
    let lt = link_type_name(&"invoice".into(), &"approved_by".into());
    let key = link_key(&"i1".into(), &"p1".into());
    feed_one(
        &l,
        "registry",
        lt.as_str(),
        key.as_str(),
        json!({"from": "i1", "to": "p1"}),
    )
    .await?;
    // A link `crm` brought in itself goes with its records.
    let own_link = link_key(&"c1".into(), &"p2".into());
    feed_one(
        &l,
        "crm",
        lt.as_str(),
        own_link.as_str(),
        json!({"from": "c1", "to": "p2"}),
    )
    .await?;
    let report = purge(store.as_ref(), "crm").await?;
    ensure!(
        live(&l, lt.as_str(), key.as_str()).await?,
        "the link `registry` brought in from `i1` to `p1` was retired with `crm`'s records: \
         {report:?}"
    );
    ensure!(
        !live(&l, lt.as_str(), own_link.as_str()).await?
            && report.types.iter().any(|t| t.ty == lt && t.retired == 1),
        "the link `crm` brought in from `c1` to `p2` stayed: a purge takes the source's link \
         records with it; {report:?}"
    );
    let p = pattern(
        "invoice",
        Some("i1"),
        vec![step("approved_by", Walk::Out)],
        Projection::Graph,
    );
    let reply = cat.query(own, p).await.must("walking from `i1`")?;
    let QueryResult::Graph { nodes, .. } = reply.data else {
        return Err(Failure::new("a graph projection answered something else"));
    };
    let keys: Vec<&str> = nodes.iter().map(|n| n.key.as_str()).collect();
    ensure!(
        keys == ["i1"],
        "`p1` is purged, so the walk from `i1` reaches no partner; it reached {keys:?}"
    );
    Ok(())
}

async fn a_record_whose_values_from_the_source_were_all_cleared_stays(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    // `crm` clears the one value it gave `p1`; `p2` keeps its name. On
    // `erp`'s `i1`, `crm` sets `status` and clears it again: `i1` holds
    // nothing of `crm`'s, only `erp`'s `amount`.
    feed_one(&l, "crm", "partner", "p1", json!({"name": null})).await?;
    for status in [json!("disputed"), json!(null)] {
        feed_one(&l, "crm", "invoice", "i1", json!({"status": status})).await?;
    }
    let report = purge(store.as_ref(), "crm").await?;
    ensure!(
        live(&l, "partner", "p1").await?,
        "`p1` holds no value from `crm` any more, and the purge retired it: {report:?}"
    );
    ensure!(
        !live(&l, "partner", "p2").await?,
        "`p2` still holds `crm`'s name, and the purge left it: {report:?}"
    );
    let i1 = l.read("invoice", "i1").await?;
    ensure!(
        i1.fields.get("amount") == Some(&json!(5)),
        "`i1` is `erp`'s, with nothing of `crm`'s left, and the purge took it or its amount: \
         {:?}",
        i1.fields
    );
    Ok(())
}

check! { CO_OWNED_COUNTED = a_co_owned_purge_names_the_count_and_the_first_ten, "039 and seams: a purge refused because records are co-owned names how many there are, and the first ten, never more" }

async fn a_co_owned_purge_names_the_count_and_the_first_ten(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let keys: Vec<String> = (0..12).map(|n| format!("b{n:02}")).collect();
    feed(
        &l,
        "bulk",
        keys.iter()
            .map(|k| source_record("partner", k, json!({"name": k})))
            .collect(),
    )
    .await?;
    for k in &keys {
        l.upsert("partner", k, json!({"note": "kept"})).await?;
    }
    let e = store
        .purge_source(&SourceId::from("bulk"), None, None)
        .await
        .must_fail("purging `bulk`, all twelve of whose records a person also wrote")?;
    let Some((count, named)) = shared(&e) else {
        fail!("the purge was refused as {e:?}; invalid, the purge shared, was expected");
    };
    // The store finds them in key order, so the first ten are b00 to b09.
    let first_ten: Vec<&str> = keys.iter().take(10).map(String::as_str).collect();
    ensure!(
        count == 12 && named == first_ten,
        "twelve records are co-owned: the refusal names the count, 12, and the first ten \
         in the store's order, b00 to b09; it names {count} and {named:?}: {e:?}"
    );
    Ok(())
}

check! { BACKED_NO_OWNER = a_value_a_backing_filled_makes_no_owner, "039: a backed output is the lake's own computation, like a derived value; it makes no owner, so the source's purge retires the record" }

async fn a_value_a_backing_filled_makes_no_owner(store: Store) -> Held {
    use crate::backing::KIND;
    let l = Lake::of(store.as_ref());
    let Lake { cat, own } = &l;
    let function: lakelands_api::write::Declaration = serde_json::from_value(json!({
        "declare": "function", "name": "lookup", "backing": KIND,
        "inputs": [{"name": "code", "type": {"kind": "text"}}],
        "config": {"token": "purge_backed", "echo": "code"}
    }))
    .doing("the check's function does not read")?;
    let fut = cat.declare(own, function);
    fut.await.must("declaring `lookup`")?;
    let code = sourced("code", StorageKind::Text);
    let name = computed_by("name", StorageKind::Text, "lookup", &["code"]);
    l.declare(type_decl("place", vec![code, name])).await?;
    feed_one(&l, "geo", "place", "at", json!({"code": "AT"})).await?;
    let filled = crate::fixture::read(cat.as_ref(), own, "place", "at").await?;
    ensure!(
        filled.fields.get("name") == Some(&json!("AT")),
        "the backing fills `at`'s `name` before the purge; it reads {filled:?}"
    );
    let report = purge(store.as_ref(), "geo").await?;
    ensure!(
        report.retired == 1 && !live(&l, "place", "at").await?,
        "`at`'s `name` was filled by a backing, which makes no owner: the purge of `geo` \
         retires it, and it answered {report:?}"
    );
    Ok(())
}

check! { INITIAL_NO_OWNER = a_field_that_declares_initial_makes_no_owner, "039, extended, and 050 (lakelands#551): a field that declares `initial` makes no owner, whoever wrote it last: a record whose such field an author moved goes with its source's purge, whole or of one type, and the preflight and the purge name in `moved`, per type and field, how many such records they take and their first keys; another authored field still refuses the purge whole" }

async fn a_field_that_declares_initial_makes_no_owner(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(json!({"declare": "type", "name": "order", "fields": [
        {"name": "total", "type": {"kind": "number"}, "authority": "source"},
        {"name": "state", "type": {"kind": "text"}, "initial": "new"},
        {"name": "note", "type": {"kind": "text"}}]}))
        .await?;
    let orders = ["o1", "o2", "o3"].map(|k| source_record("order", k, json!({"total": 1})));
    feed(&l, "erp", orders.into()).await?;
    let others = ["o4", "o5"].map(|k| source_record("order", k, json!({"total": 2})));
    feed(&l, "crm", others.into()).await?;
    for key in ["o1", "o4"] {
        l.upsert("order", key, json!({"state": "paid"})).await?;
    }
    let kept = json!({"state": "paid", "note": "kept"});
    l.upsert("order", "o3", kept).await?;
    let typed = purge_from(store.as_ref(), "crm", "order").await;
    let typed = typed.must("the purge of `crm` from `order`")?;
    let erp = SourceId::from("erp");
    let refused = store.purge_source(&erp, None, None).await;
    let whole = refused.as_ref().err().and_then(shared) == Some((1, vec!["o3"]));
    l.upsert("order", "o3", json!({"note": null})).await?;
    let before = store.purge_preflight(&erp, None).await;
    let before = before.must("the preflight")?;
    let report = purge(store.as_ref(), "erp").await?;
    let moved =
        |n, first| json!([{"type": "order", "field": "state", "records": n, "first": first}]);
    ensure!(
        typed.retired == 2 && json!(typed.moved) == moved(1, json!(["o4"])),
        "a typed purge asks what a whole one asks: `crm`'s purge from `order` takes `o4`, \
         whose state an author moved, and names it in `moved`; it answered {typed:?}"
    );
    ensure!(
        whole
            && report.retired == 3
            && json!(report.moved) == moved(2, json!(["o1", "o3"]))
            && before.moved == report.moved,
        "a field that declares `initial` makes no owner: `o3`'s note alone refuses the purge \
         ({whole}: {refused:?}), and without it the purge takes all three and names the two an \
         author moved, as its preflight does; it answered {report:?} after {before:?}"
    );
    Ok(())
}

check! { STATE_MOVE_DECLARED = state_move_is_declared_on_an_authored_field_of_a_types_own, "114: `state_move` is refused as invalid, naming the field and the place `state_move`, on a function's input (`state_move_not_of_type`), a view's field (`state_move_in_view`), a key's field (`state_move_key`) and a field a source writes (`state_move_not_authored`); it stands beside `initial`, on a field only verbs write and on a field that names a record; `describe` answers it, and adding or dropping it leaves the schema hash as it was and steps the declaration's version" }
check! { STATE_MOVE_PURGED = a_value_a_state_move_wrote_makes_no_owner, "114: a source's invoice that a verb marked paid, writing `status` and `paid_date`, which declare `state_move`, goes with the source's purge; the purge names nothing in `moved`, and its preflight named the same records" }
check! { STATE_MOVE_HAND_EDIT = a_state_move_field_an_author_wrote_co_owns, "114: a `state_move` field an author wrote after the move, through `upsert` or an accepted proposal, co-owns as an authored value does: the purge and its preflight are refused as invalid naming both records, and a later move puts the record back with its source" }
check! { STATE_MOVE_SHARED = a_verbs_move_on_a_shared_field_goes_with_the_purge_and_a_redelivery_writes_over_it, "114: `state_move` stands on a `shared` field, which a source feeds and a verb writes: the verb's mark makes no owner, so the source's purge takes the record and names nothing in `moved`, and a redelivery of the source writes over the mark" }
check! { STATE_MOVE_OTHER_VERB_WRITE = any_verbs_write_of_a_state_move_field_makes_no_owner, "114: the marker is the write's procedure, not the move: a second verb that sets a `state_move` field outside the state change makes no owner either, so the record goes with its source's purge, which names nothing, as its preflight does" }
check! { STAMP_DECLARED = a_stamp_is_declared_on_a_field_of_a_types_own, "121: `stamp` is refused as invalid, naming the field and the place `stamp`, on a function's input (`stamp_not_of_type`), a view's field (`stamp_in_view`), a key's field (`stamp_key`) and a derived field (`stamp_derived`); it stands on an authored field; `describe` answers it, and adding or dropping it leaves the schema hash as it was and steps the declaration's version" }
check! { STAMP_PURGED = a_stamp_makes_no_owner, "121: a source's invoice a verb marked paid and stamped, and whose stamp an author wrote again, goes with the source's purge: the stamp is no owner, whoever wrote it, and the purge names nothing in `moved`, as its preflight does" }
check! { STAMP_HAND_EDIT = a_value_an_author_wrote_beside_a_stamp_co_owns, "121: an author's write of a value field beside a stamp co-owns as before: the purge and its preflight are refused as invalid naming that record alone, and the record whose only foreign write is the stamp is not named" }

/// The invoice of decision 114: a sourced `amount`, `status` with an
/// `initial` value and `paid_date`, both declaring `state_move` where
/// `moves`; the verb `pay` moves both, the verb `date` sets `paid_date`
/// alone.
pub(super) fn invoice(moves: bool) -> Value {
    json!({"declare": "type", "name": "invoice", "fields": [
        {"name": "amount", "type": {"kind": "number"}, "authority": "source"},
        {"name": "status", "type": {"kind": "text"}, "initial": "open", "state_move": moves},
        {"name": "paid_date", "type": {"kind": "text"}, "state_move": moves}]})
}

/// The invoice and its two verbs declared, and `keys` brought in by
/// `billing`, under the delivery `bills`.
pub(super) async fn invoices(l: &Lake, keys: &[&str]) -> Held {
    l.declare_json(invoice(true)).await?;
    let pay = json!([{"field": "status", "value": "'paid'"},
                     {"field": "paid_date", "value": "'2026-11-10'"}]);
    let date = json!([{"field": "paid_date", "value": "'2026-11-11'"}]);
    for (name, set) in [("pay", pay), ("date", date)] {
        l.declare_json(json!({"declare": "verb", "name": name, "on": "invoice",
            "risk": "low", "effect": "write", "set": set}))
            .await?;
    }
    bill(l, keys).await
}

/// The invoice with a `note` an author writes and a `composed_by` that
/// declares `stamp`, the verbs `pay`, which moves the state and stamps the
/// record, and `date`; `keys` brought in by `billing`.
pub(super) async fn stamped(l: &Lake, keys: &[&str]) -> Held {
    let mut d = invoice(true);
    d["fields"].as_array_mut().unwrap().extend([
        json!({"name": "note", "type": {"kind": "text"}}),
        json!({"name": "composed_by", "type": {"kind": "text"}, "stamp": true}),
    ]);
    l.declare_json(d).await?;
    let pay = json!([{"field": "status", "value": "'paid'"},
                     {"field": "paid_date", "value": "'2026-11-10'"},
                     {"field": "composed_by", "value": "'pay'"}]);
    l.declare_json(json!({"declare": "verb", "name": "pay", "on": "invoice",
        "risk": "low", "effect": "write", "set": pay}))
        .await?;
    bill(l, keys).await
}

/// `keys` of the invoice brought in by `billing`, under the delivery `bills`.
async fn bill(l: &Lake, keys: &[&str]) -> Held {
    let records = keys
        .iter()
        .map(|k| source_record("invoice", k, json!({"amount": 1})));
    let opts = IngestOpts {
        delivery: Some(DeliveryId::from("bills")),
        ..IngestOpts::default()
    };
    let billing = SourceId::from("billing");
    let fut = ingest_all_with(l.cat.as_ref(), &l.own, &billing, opts, records.collect());
    fut.await.must("ingesting from `billing`")?;
    Ok(())
}

/// Calls the invoice's verb `verb` on `key`.
pub(super) async fn call(l: &Lake, verb: &str, key: &str) -> Held {
    let (verb, key) = (verb.into(), key.into());
    let called = l.cat.call(
        &l.own,
        &verb,
        Some(&key),
        patch(json!({})),
        WriteOpts::default(),
    );
    called.await.must(&format!("calling `{verb}` on `{key}`"))?;
    Ok(())
}

async fn state_move_is_declared_on_an_authored_field_of_a_types_own(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let text = json!({"kind": "text"});
    l.declare_json(json!({"declare": "type", "name": "partner",
        "fields": [{"name": "name", "type": text}]}))
        .await?;
    let f = json!({"name": "f", "type": text, "state_move": true});
    let input = json!({"declare": "function", "name": "loud", "backing": "expr",
        "inputs": [f], "expr": "upper(f)"});
    let view = json!({"declare": "type", "name": "t", "key": ["name"],
        "fields": [{"name": "name", "type": text},
                   {"name": "f", "type": {"kind": "number"}, "state_move": true}],
        "view": {"source": "partner", "group_by": ["name"],
                 "measures": [{"name": "f", "expr": "count()"}]}});
    let key = json!({"declare": "type", "name": "t", "key": ["f"],
        "fields": [{"name": "f", "type": text, "required": true, "state_move": true}]});
    let sourced = json!({"declare": "type", "name": "t",
        "fields": [{"name": "f", "type": text, "authority": "source", "state_move": true}]});
    for (what, d, case) in [
        ("on a function's input", input, "state_move_not_of_type"),
        ("on a view's field", view, "state_move_in_view"),
        ("on a key's field", key, "state_move_key"),
        (
            "on a field a source writes",
            sourced,
            "state_move_not_authored",
        ),
    ] {
        let d: Declaration =
            serde_json::from_value(d).doing(format!("the declaration {what} does not read"))?;
        let what = format!("declaring `state_move` {what}");
        let want =
            json!({"code": case, "at": [{"code": "field", "name": "f"}, {"code": "state_move"}]});
        refused_like(&what, l.cat.declare(&l.own, d).await, &want)?;
    }
    // Beside `initial`, on a field only verbs write, and on a reference.
    l.declare_json(json!({"declare": "type", "name": "t", "fields": [
        {"name": "g", "type": text, "initial": "x", "state_move": true},
        {"name": "v", "type": text, "authority": "verb", "state_move": true},
        {"name": "s", "type": text, "authority": "shared", "state_move": true},
        {"name": "p", "type": {"kind": "reference", "target": "partner"}, "state_move": true}]}))
        .await?;
    let mut seen = Vec::new();
    for moves in [true, false, true] {
        l.declare_json(invoice(moves)).await?;
        let d = l.describe_type("invoice").await?;
        let shown: Vec<_> = (d.fields.iter().filter(|f| f.state_move))
            .map(|f| f.name.to_string())
            .collect();
        seen.push((d.lifecycle.version, d.lifecycle.schema_hash, shown));
    }
    let both = ["status", "paid_date"].map(String::from);
    ensure!(
        seen.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 == w[1].1)
            && seen[0].2 == both
            && seen[1].2.is_empty()
            && seen[2].2 == both,
        "`describe` answers `state_move`, and adding or dropping it steps the version and \
         leaves the schema hash; declared, dropped and declared again: {seen:?}"
    );
    Ok(())
}

async fn a_verbs_move_on_a_shared_field_goes_with_the_purge_and_a_redelivery_writes_over_it(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(json!({"declare": "type", "name": "bill", "fields": [
        {"name": "amount", "type": {"kind": "number"}, "authority": "source"},
        {"name": "status", "type": {"kind": "text"}, "authority": "shared",
         "state_move": true}]}))
        .await?;
    l.declare_json(json!({"declare": "verb", "name": "settle", "on": "bill",
        "risk": "low", "effect": "write",
        "set": [{"field": "status", "value": "'paid'"}]}))
        .await?;
    feed_one(
        &l,
        "billing",
        "bill",
        "b1",
        json!({"amount": 1, "status": "open"}),
    )
    .await?;
    call(&l, "settle", "b1").await?;
    let marked = l.read("bill", "b1").await?;
    feed_one(&l, "billing", "bill", "b1", json!({"status": "open"})).await?;
    let again = l.read("bill", "b1").await?;
    ensure!(
        marked.fields.get("status") == Some(&json!("paid"))
            && again.fields.get("status") == Some(&json!("open")),
        "the verb marks `b1` paid and the source's redelivery writes over it (later wins on \
         `shared`); it read {:?} and then {:?}",
        marked.fields,
        again.fields
    );
    call(&l, "settle", "b1").await?;
    let billing = SourceId::from("billing");
    let before = store.purge_preflight(&billing, None).await;
    let before = before.must("the preflight")?;
    let report = purge(store.as_ref(), "billing").await?;
    let live = live(&l, "bill", "b1").await?;
    ensure!(
        report.retired == 1 && report.moved.is_empty() && before.moved.is_empty() && !live,
        "the bill a verb marked on a `shared` field goes with `billing`, and neither the purge \
         nor its preflight names a move: {report:?} after {before:?}; `b1` live {live}"
    );
    Ok(())
}

async fn a_value_a_state_move_wrote_makes_no_owner(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    invoices(&l, &["i1", "i2"]).await?;
    call(&l, "pay", "i1").await?;
    let billing = SourceId::from("billing");
    let before = store.purge_preflight(&billing, None).await;
    let before = before.must("the preflight")?;
    let report = purge(store.as_ref(), "billing").await?;
    let (i1, i2) = (
        live(&l, "invoice", "i1").await?,
        live(&l, "invoice", "i2").await?,
    );
    ensure!(
        report.retired == 2
            && report.moved.is_empty()
            && before.retired == report.retired
            && before.types == report.types
            && before.moved.is_empty()
            && !i1
            && !i2,
        "the invoice a verb marked paid goes with `billing`, and neither the purge nor its \
         preflight names a move: {report:?} after {before:?}; `i1` live {i1}, `i2` live {i2}"
    );
    Ok(())
}

async fn a_state_move_field_an_author_wrote_co_owns(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    invoices(&l, &["i1", "i2", "i3"]).await?;
    for key in ["i1", "i2"] {
        call(&l, "pay", key).await?;
    }
    l.upsert("invoice", "i1", json!({"paid_date": "2026-11-12"}))
        .await?;
    let write = ProposedWrite::Upsert {
        ty: "invoice".into(),
        key: "i2".into(),
        patch: patch(json!({"paid_date": "2026-11-12"})),
        opts: WriteOpts::default(),
    };
    let proposed = l.cat.propose(&l.own, write, "by hand".into()).await;
    let Outcome::Proposed { proposal, .. } = proposed.must("a proposal")? else {
        return Err(Failure::new("the upsert is proposed"));
    };
    l.cat.accept(&l.own, &proposal).await.must("accepting")?;
    let billing = SourceId::from("billing");
    let before = store.purge_preflight(&billing, None).await;
    let refused = store.purge_source(&billing, None, None).await;
    let both = Some((2, vec!["i1", "i2"]));
    let (named, said) = (
        before.as_ref().err().and_then(shared),
        refused.as_ref().err().and_then(shared),
    );
    ensure!(
        named == both && said == both,
        "`paid_date` written by `upsert` on `i1` and by an accepted proposal on `i2` co-owns: \
         the preflight and the purge are refused naming both; they answered {before:?} and \
         {refused:?}"
    );
    // The move again: the last write decides.
    for key in ["i1", "i2"] {
        call(&l, "pay", key).await?;
    }
    let report = purge(store.as_ref(), "billing").await?;
    ensure!(
        report.retired == 3 && report.moved.is_empty(),
        "a move after the author's write puts the records back with `billing`: {report:?}"
    );
    Ok(())
}

async fn any_verbs_write_of_a_state_move_field_makes_no_owner(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    invoices(&l, &["i1"]).await?;
    call(&l, "date", "i1").await?;
    let billing = SourceId::from("billing");
    let before = store.purge_preflight(&billing, None).await;
    let before = before.must("the preflight")?;
    let report = purge(store.as_ref(), "billing").await?;
    ensure!(
        report.retired == 1
            && report.moved.is_empty()
            && before.retired == 1
            && before.moved.is_empty(),
        "`date` sets `paid_date` outside the move, and the record goes with `billing` all the \
         same, naming nothing: {report:?} after {before:?}"
    );
    Ok(())
}

async fn a_stamp_is_declared_on_a_field_of_a_types_own(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let text = json!({"kind": "text"});
    l.declare_json(json!({"declare": "type", "name": "partner",
        "fields": [{"name": "name", "type": text}]}))
        .await?;
    let f = json!({"name": "f", "type": text, "stamp": true});
    let input = json!({"declare": "function", "name": "loud", "backing": "expr",
        "inputs": [f], "expr": "upper(f)"});
    let view = json!({"declare": "type", "name": "t", "key": ["name"],
        "fields": [{"name": "name", "type": text},
                   {"name": "f", "type": {"kind": "number"}, "stamp": true}],
        "view": {"source": "partner", "group_by": ["name"],
                 "measures": [{"name": "f", "expr": "count()"}]}});
    let key = json!({"declare": "type", "name": "t", "key": ["f"],
        "fields": [{"name": "f", "type": text, "required": true, "stamp": true}]});
    let derived = json!({"declare": "type", "name": "t", "fields": [
        {"name": "a", "type": {"kind": "number"}},
        {"name": "f", "type": {"kind": "number"}, "authority": "derived",
         "derived": "a + 1", "stamp": true}]});
    for (what, d, case) in [
        ("on a function's input", input, "stamp_not_of_type"),
        ("on a view's field", view, "stamp_in_view"),
        ("on a key's field", key, "stamp_key"),
        ("on a derived field", derived, "stamp_derived"),
    ] {
        let d: Declaration =
            serde_json::from_value(d).doing(format!("the declaration {what} does not read"))?;
        let what = format!("declaring `stamp` {what}");
        let want = json!({"code": case, "at": [{"code": "field", "name": "f"}, {"code": "stamp"}]});
        refused_like(&what, l.cat.declare(&l.own, d).await, &want)?;
    }
    let mut seen = Vec::new();
    for stamped in [true, false, true] {
        let mut d = invoice(true);
        d["fields"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "composed_by", "type": text, "stamp": stamped}));
        l.declare_json(d).await?;
        let d = l.describe_type("invoice").await?;
        let shown: Vec<_> = (d.fields.iter().filter(|f| f.stamp))
            .map(|f| f.name.to_string())
            .collect();
        seen.push((d.lifecycle.version, d.lifecycle.schema_hash, shown));
    }
    let one = ["composed_by".to_string()];
    ensure!(
        seen.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 == w[1].1)
            && seen[0].2 == one
            && seen[1].2.is_empty()
            && seen[2].2 == one,
        "`describe` answers `stamp`, and adding or dropping it steps the version and leaves \
         the schema hash; declared, dropped and declared again: {seen:?}"
    );
    Ok(())
}

async fn a_stamp_makes_no_owner(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    stamped(&l, &["i1", "i2"]).await?;
    call(&l, "pay", "i1").await?;
    // An author stamps the second invoice, and the first once more.
    l.upsert("invoice", "i2", json!({"composed_by": "the app"}))
        .await?;
    l.upsert("invoice", "i1", json!({"composed_by": "the app"}))
        .await?;
    let billing = SourceId::from("billing");
    let before = store.purge_preflight(&billing, None).await;
    let before = before.must("the preflight")?;
    let report = purge(store.as_ref(), "billing").await?;
    let (i1, i2) = (
        live(&l, "invoice", "i1").await?,
        live(&l, "invoice", "i2").await?,
    );
    ensure!(
        report.retired == 2
            && report.moved.is_empty()
            && before.retired == report.retired
            && before.types == report.types
            && before.moved.is_empty()
            && !i1
            && !i2,
        "the invoices whose only foreign writes are a state move and a stamp go with \
         `billing`, and neither the purge nor its preflight names a move: {report:?} after \
         {before:?}; `i1` live {i1}, `i2` live {i2}"
    );
    Ok(())
}

async fn a_value_an_author_wrote_beside_a_stamp_co_owns(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    stamped(&l, &["i1", "i2"]).await?;
    call(&l, "pay", "i1").await?;
    l.upsert(
        "invoice",
        "i1",
        json!({"note": "by hand", "composed_by": "the app"}),
    )
    .await?;
    l.upsert("invoice", "i2", json!({"composed_by": "the app"}))
        .await?;
    let billing = SourceId::from("billing");
    let before = store.purge_preflight(&billing, None).await;
    let refused = store.purge_source(&billing, None, None).await;
    let one = Some((1, vec!["i1"]));
    let (named, said) = (
        before.as_ref().err().and_then(shared),
        refused.as_ref().err().and_then(shared),
    );
    ensure!(
        named == one && said == one,
        "`note` written beside the stamp co-owns `i1`, and `i2`, stamped alone, is not named: \
         the preflight and the purge are refused naming `i1`; they answered {before:?} and \
         {refused:?}"
    );
    Ok(())
}

check! { SHARED_SINCE = a_field_declared_shared_since_is_ingested_and_purged_with_its_source, "039 and 016 (lakelands#611): an authored field declared again as `shared`, with no migration, takes an ingest under a source, and that source's purge takes the record it brought in and leaves the records an author wrote before" }

async fn a_field_declared_shared_since_is_ingested_and_purged_with_its_source(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(type_decl("sample", vec![field("title", StorageKind::Text)]))
        .await?;
    l.upsert("sample", "s1", json!({"title": "by hand"}))
        .await?;
    let seeded = || vec![source_record("sample", "s2", json!({"title": "seeded"}))];
    let refused = ingest(l.cat.as_ref(), &l.own, "samples", seeded()).await;
    let authored = matches!(refused_on(&refused), Some(("title", Refusal::WrongDoor)));
    let mut title = field("title", StorageKind::Text);
    title.authority = Authority::Shared;
    l.declare(type_decl("sample", vec![title])).await?;
    feed(&l, "samples", seeded()).await?;
    let report = purge(store.as_ref(), "samples").await?;
    let (by_hand, seeded) = (
        live(&l, "sample", "s1").await?,
        live(&l, "sample", "s2").await?,
    );
    ensure!(
        authored && per(&report) == [("sample", 1)] && by_hand && !seeded,
        "an authored `title` refuses an ingest ({authored}: {refused:?}); declared `shared`, it \
         takes one under `samples`, whose purge retires `s2` alone and leaves `s1`, written by \
         an author before; the purge answered {report:?}, `s1` live {by_hand}, `s2` live {seeded}"
    );
    Ok(())
}

check! { PREFLIGHT = a_preflight_appends_nothing_and_a_purge_that_repeats_its_id_is_stale_once_the_lake_moved, "039, extended, and 099: `purge_preflight` appends nothing and answers the report the purge then answers, under an id that names the position the report was read at and the selection it read there; a purge under a string that is no report's, another source's, or whose position is past the head is refused as invalid, appending nothing; a write elsewhere since the report leaves its id good, and the purge under it takes the source's records and answers what the preflight said; a purge that repeats an id whose act is done is refused as invalid, appending nothing; a co-owned record refuses the preflight as it refuses the purge" }
check! { REPORT_HEAD = a_preflights_id_holds_across_an_open_and_not_across_a_write, "039, 058, 065 and 099, extended (lakelands#1469): the lake opened again between `forget_preflight`, `remove_values_preflight` or `purge_preflight` and its act appends a lease, and at most a checkpoint, and the act goes through under the id; a forgetting's and a removal's id name the position each read and what it selected there, so a write elsewhere since, after such an open, leaves the id good and the act goes through; a purge's id names the selection its report read, so a write elsewhere since leaves it good too, and a write that reaches a record its selection took is refused as invalid, appending nothing", given }
check! { REFERENCES_NAMED = a_purge_names_the_records_outside_it_that_refer_into_it, "039, extended, 026 and 035: the preflight and the purge name, per relation, the live records the purge does not take that refer to a record it takes, by a `via` field or as a link record with an end inside, restricted ones included, by type and key only: how many, and the first ten in key order; a retired record, one the purge takes itself and a relation derived from matching values are not named, and the purge is not refused" }

async fn a_preflight_appends_nothing_and_a_purge_that_repeats_its_id_is_stale_once_the_lake_moved(
    store: Store,
) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let (crm, erp) = (SourceId::from("crm"), SourceId::from("erp"));
    let before = store.head().await.must("reading the head")?;
    let seen = store.purge_preflight(&crm, None).await;
    let seen = seen.must("the preflight")?;
    head_unmoved(store.as_ref(), before, "a preflight").await?;
    let other = store.purge_preflight(&erp, None).await;
    let other = other.must("the preflight")?;
    ensure!(
        seen.retired == 3 && seen.position == before && seen.report_id != other.report_id,
        "the preflight of `crm` must say the three records it would retire, at the head it \
         read, under an id of its own; it answered {seen:?}, and `erp`'s {other:?}"
    );
    // A string that is no report's, and another source's id, are stale.
    for (id, why) in [
        ("not-a-report", "a string that is no report's"),
        (other.report_id.as_str(), "another source's"),
    ] {
        let e = store.purge_source(&crm, None, Some(id)).await;
        let e = e.must_fail(&format!("a purge under {why} id"))?;
        ensure!(
            matches!(invalid_case(&e), Some(Case::PurgeReportStale)),
            "a purge under {why} id must be refused as invalid, saying the report is not of \
             this purge; it was refused as {e:?}"
        );
        head_unmoved(store.as_ref(), before, "a purge under a stale id").await?;
    }
    // An id whose position the log has not reached is no report this
    // lake can read: stale, not the engine's out-of-range.
    let digest = seen
        .report_id
        .split_once('-')
        .expect("a position and a digest")
        .1;
    let past = format!("{}-{digest}", before.0 + 1);
    let e = store.purge_source(&crm, None, Some(&past)).await;
    let e = e.must_fail("a purge under an id past the head")?;
    ensure!(
        matches!(invalid_case(&e), Some(Case::PurgeReportStale)),
        "a purge under an id whose position is past the head must be refused as invalid, \
         saying the report is not of this purge; it was refused as {e:?}"
    );
    head_unmoved(store.as_ref(), before, "a purge under an id past the head").await?;
    // A write elsewhere does not move the selection the report read: the
    // purge under its id goes through and answers what the preflight said.
    l.upsert("partner", "p9", json!({"note": "new"})).await?;
    let done = store.purge_source(&crm, None, Some(seen.report_id.as_str()));
    let done = done
        .await
        .must("a purge under its preflight's id after a write elsewhere")?;
    ensure!(
        (done.retired, &done.types, &done.references) == (3, &seen.types, &seen.references)
            && done.report_id.is_empty(),
        "the purge must answer what its preflight said, without an id; the preflight said \
         {seen:?}, the purge {done:?}"
    );
    // Its selection is gone, so the id it names is stale now.
    let moved = store.head().await.must("reading the head")?;
    let e = store
        .purge_source(&crm, None, Some(seen.report_id.as_str()))
        .await;
    let e = e.must_fail("a purge repeating the id of an act that is done")?;
    ensure!(
        matches!(invalid_case(&e), Some(Case::PurgeReportStale)),
        "a purge repeating the id of an act that is done must be refused as invalid, say the \
         report is not of this purge; it was refused as {e:?}"
    );
    head_unmoved(store.as_ref(), moved, "a purge under a used id").await?;
    // A co-owned record refuses the preflight as it refuses the purge.
    l.upsert("invoice", "i1", json!({"status": "paid"})).await?;
    let e = store.purge_preflight(&erp, None).await;
    let e = e.must_fail("a preflight of `erp`, whose invoice a principal also wrote,")?;
    ensure!(
        shared(&e).is_some_and(|(_, first)| first.contains(&"i1")),
        "the preflight of a co-owned source must be refused as invalid, naming `i1`; it was \
         refused as {e:?}"
    );
    Ok(())
}

/// The acts a preflight's id is for, the purge last: forgetting `crm`,
/// taking back what `web` wrote and purging `erp`.
const ACTS: [&str; 3] = ["forget", "remove", "purge"];

/// Everything `web` wrote.
pub(super) fn everything() -> Selection {
    Selection::WrittenBefore(Timestamp::from_date(9999, 1, 1).expect("a date"))
}

/// The id `act`'s preflight answers.
async fn preflight_of(store: &dyn LakeStore, act: &str) -> Result<String, Failure> {
    let id = match act {
        "forget" => store
            .forget_preflight(&"crm".into())
            .await
            .map(|r| r.report_id),
        "remove" => (store
            .remove_values_preflight(&"web".into(), &everything())
            .await)
            .map(|r| r.report_id),
        _ => (store.purge_preflight(&"erp".into(), None).await).map(|r| r.report_id),
    };
    id.must(&format!("the {act} preflight"))
}

/// `act` under the id `id`.
async fn act_under(store: &dyn LakeStore, act: &str, id: &str) -> lakelands_api::Result<()> {
    match act {
        "forget" => store.forget_source(&"crm".into(), Some(id)).await.map(drop),
        "remove" => (store
            .remove_values(&"web".into(), &everything(), false, Some(id))
            .await)
            .map(drop),
        _ => (store.purge_source(&"erp".into(), None, Some(id)).await).map(drop),
    }
}

async fn a_preflights_id_holds_across_an_open_and_not_across_a_write(
    store: Store,
    given: Given,
) -> Held {
    let (keys, store) = reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    l.declare(type_of("note", &[("text", StorageKind::Text)]))
        .await?;
    // Four notes of 300 KiB, past the 1 MiB floor of a seal's bound.
    for i in 0..4 {
        let text = format!("{i}").repeat(300 << 10);
        l.upsert("note", &format!("n{i}"), json!({ "text": text }))
            .await?;
    }
    for (source, k) in [("crm", "p1"), ("web", "p2"), ("erp", "p3")] {
        let ada = source_record("person", k, json!({"id": k, "name": "Ada", "city": "Oslo"}));
        l.ingest(source, vec![ada]).await.must("an ingest")?;
    }
    let mut store = store;
    for act in ["forget", "remove"] {
        let id = preflight_of(store.as_ref(), act).await?;
        store = again(&given.reopen, store, with(&keys), "after a preflight").await?;
        let l = Lake::of(store.as_ref());
        l.upsert("note", "moved", json!({ "text": act })).await?;
        let moved = store.head().await.must("reading the head")?;
        // A removal's and a forgetting's ids name the position its report
        // read and the records it selected: a write elsewhere since, after
        // an open, leaves each good (099).
        act_under(store.as_ref(), act, &id).await.must(&format!(
            "a {act} under its preflight's id after an open and a write elsewhere"
        ))?;
        let after = store.head().await.must("reading the head")?;
        ensure!(
            after >= moved,
            "the {act} under its preflight's id appends: the head {moved} to {after}"
        );
    }
    // A purge's id names the selection its report read, so a write
    // elsewhere since, after an open, leaves it good.
    let id = preflight_of(store.as_ref(), "purge").await?;
    store = again(&given.reopen, store, with(&keys), "after a preflight").await?;
    Lake::of(store.as_ref())
        .upsert("note", "elsewhere", json!({ "text": "purge" }))
        .await?;
    act_under(store.as_ref(), "purge", &id)
        .await
        .must("a purge under its preflight's id after an open and a write elsewhere")?;
    // One that reaches a record the report named is stale.
    let grain = "grain";
    let s1 = source_record(
        "person",
        "s1",
        json!({"id": "s1", "name": "Ada", "city": "Oslo"}),
    );
    Lake::of(store.as_ref())
        .ingest(grain, vec![s1])
        .await
        .must("an ingest")?;
    let id = store
        .purge_preflight(&grain.into(), None)
        .await
        .must("the preflight of `grain`")?
        .report_id;
    store = again(&given.reopen, store, with(&keys), "after a preflight").await?;
    let l = Lake::of(store.as_ref());
    l.upsert("person", "s1", json!({ "note": "Grace" })).await?;
    let moved = store.head().await.must("reading the head")?;
    refused_like(
        "a purge under the id of a preflight whose record another write reached",
        act_under(store.as_ref(), "purge", &id).await,
        &json!({ "code": "purge_report_stale" }),
    )?;
    head_unmoved(store.as_ref(), moved, "a purge under a stale id").await?;
    for act in ACTS {
        let id = preflight_of(store.as_ref(), act).await?;
        let read = store.head().await.must("reading the head")?;
        store = if act == "purge" {
            let low = Limits {
                seal_after_bytes: 1,
                ..limits()
            };
            let opened = (given.relimit)(store, with(&keys), low).await;
            opened.doing("opening the lake at 1 MiB failed")?
        } else {
            again(&given.reopen, store, with(&keys), "after a preflight").await?
        };
        let between = events_after(store.as_ref(), read).await?;
        let kinds: Vec<&str> = between.iter().map(|e| e.body.kind()).collect();
        ensure!(
            kinds.contains(&"lease_taken")
                && (kinds.iter()).all(|k| ["lease_taken", "checkpoint"].contains(k)),
            "opening the lake again appends a lease, and at most a checkpoint beside it; it \
             appended {kinds:?}"
        );
        let done = act_under(store.as_ref(), act, &id).await;
        done.must(&format!(
            "a {act} under its preflight's id, the lake opened between"
        ))?;
    }
    Ok(())
}

async fn a_purge_names_the_records_outside_it_that_refer_into_it(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    // A `bill` names its partner in the text field `partner_id`, and is
    // matched to partners by name over a derived relation.
    let mut bill = type_decl(
        "bill",
        vec![
            field("partner_id", StorageKind::Text),
            field("name", StorageKind::Text),
        ],
    );
    let by_name = lakelands_api::ontology::Derived {
        pairs: vec![lakelands_api::ontology::MatchPair {
            member: None,
            from: "name".into(),
            to: "name".into(),
        }],
        filter: None,
    };
    bill.relations = vec![
        RelationDecl {
            via: Some("partner_id".into()),
            ..RelationDecl::to("billed_to", "partner")
        },
        RelationDecl {
            derived: Some(by_name),
            ..RelationDecl::to("same_name", "partner")
        },
    ];
    l.declare(bill).await?;
    // b1 and b3 name `crm`'s `p1`, b3 under a hold; b2 names it and is
    // retired; b4 names no partner and only shares `p2`'s name.
    for (key, fields) in [
        ("b1", json!({"partner_id": "p1"})),
        ("b2", json!({"partner_id": "p1"})),
        ("b3", json!({"partner_id": "p1"})),
        ("b4", json!({"name": "Cedar"})),
    ] {
        l.upsert("bill", key, fields).await?;
    }
    l.retire("bill", "b2").await?;
    crate::fixture::restrict(store.as_ref(), "bill", "b3", "hold").await?;
    // Another source's link at `p1` stays behind; `crm`'s own goes.
    let lt = link_type_name(&"invoice".into(), &"approved_by".into());
    let (theirs, own) = (
        link_key(&"i1".into(), &"p1".into()),
        link_key(&"c1".into(), &"p2".into()),
    );
    let ends = |from: &str, to: &str| json!({"from": from, "to": to});
    feed_one(
        &l,
        "registry",
        lt.as_str(),
        theirs.as_str(),
        ends("i1", "p1"),
    )
    .await?;
    feed_one(&l, "crm", lt.as_str(), own.as_str(), ends("c1", "p2")).await?;
    let want = vec![
        (
            "bill",
            "billed_to",
            2,
            vec!["bill b1".to_owned(), "bill b3".to_owned()],
        ),
        ("invoice", "approved_by", 1, vec![format!("{lt} {theirs}")]),
    ];
    let crm = SourceId::from("crm");
    let seen = store.purge_preflight(&crm, None);
    let seen = seen.await.must("the preflight of `crm`")?;
    let done = purge(store.as_ref(), "crm").await?;
    for (what, report) in [("preflight", &seen), ("purge", &done)] {
        let got = referring(report);
        ensure!(
            got == want && report.retired == 4,
            "the {what} of `crm` must take its four records and name, per relation, the \
             live records outside it that refer into it: {want:?}; it took {} and named \
             {got:?}",
            report.retired
        );
    }
    Ok(())
}

check! { PREFLIGHT_ASKED = a_principal_asks_a_purges_report_as_a_write_is_judged, "039 and 116 (lakelands#1594): a principal asks `purge_preflight` at the door, under the door's write context; one that may retire every record the purge would take is answered the host's report narrowed to what it is shown: references by a relation or link type it is not shown, from a record it is not answered or through a field it does not read, moved values of a field it does not read, and unsearched types and quarantined rows of a type it is not shown are left out, and the report says the purge may reach a type it is not shown (`beyond_sight`, lakelands#1892) exactly when the source may bring a value into one; one that is not answered a record, may not write it as it stands, cannot have its writes_only applied, or asks of a type only verbs retire, is refused not granted, and a purge from a type it is not shown, declared `secret` (120), is not found; asking appends nothing" }
check! { PREFLIGHT_RIGHT_FIRST = a_principals_preflight_answers_where_its_write_would_land, "116, extended (lakelands#1844, lakelands#1846): a principal asks `remove_values_preflight` at the door as it asks `purge_preflight`, and both are judged as its write: answered where it may retire what the act would retire and write what it would keep, refused not granted otherwise; the right to the type is judged before the rows, so a selection that matches nothing is refused one that may not write the type, and answered one that may; a value take-back that keeps a record of a type only verbs retire is answered a writer, and refused one that may not write the record as it stands; its report names no field the principal does not read and no reference from a type it is not shown, declared `secret` (120) or not; a purge naming no type is judged on its write right by its rows alone; the value form's report id, every row shown, is the host's" }
check! { PREFLIGHT_READS = a_value_preflight_answers_only_one_that_reads_what_it_reaches, "092 and 116 (lakelands#1856): a principal's `remove_values_preflight` that reaches a type it may write but not read, declared `secret` (120), is refused not found, as its `find` of the type is, and counts and names none of its records; one that reads the type is answered; asking appends nothing" }
check! { PREFLIGHT_WRITE_ONLY = a_purge_preflight_answers_only_one_that_reads_what_it_takes, "092 and 116 (lakelands#1856): a principal's `purge_preflight` naming a type it may write but not read, whether or not the source brought a record of it, or naming no type where a field of it admits the source, whether or not the source brought a record of it (lakelands#1859), declared `secret` (120), is refused not found, as its `find` of the type is, and counts none of its records; one that reads the type is answered; asking appends nothing" }
check! { PREFLIGHT_WHOLE_SETS = a_purge_preflight_of_a_whole_set_type_is_refused_a_part_holder, "116 (lakelands#1857): a principal whose grant admits only some records of a type and holds `whole_sets_only` on it is refused `purge_preflight` of that type, and one naming no type of a source a field of it admits, as needing every record of it, whatever the source brought in: the report counts the type whole; without the setting the same preflight is answered; one not shown the type, naming no type, is answered the same report of every source a field of it admits, whether the source brought a record of it, one another hand wrote too, or none, the report but its id alike, leaving the type out, with what retiring it sets off, and saying the purge may reach a type it is not shown (lakelands#1892); asking appends nothing" }
check! { PREFLIGHT_LISTING_BY_DECLARATION = a_preflight_judges_a_narrowing_on_what_the_source_may_bring, "116, extended (lakelands#1890): a principal whose grant narrows a type and holds `key_or_listing_only` on it is answered `purge_preflight` naming no type and `remove_values_preflight` of a source no field of that type admits as one unnarrowed is answered, the same report; of a source a field of the type admits, both are refused `key_or_listing_only` on it, whether or not the source brought a record of it; asking appends nothing" }
check! { VALUE_PREFLIGHT_WHOLE_SETS = a_value_preflight_of_a_whole_set_type_is_refused_a_part_holder, "116 (lakelands#1857): a principal whose grant admits only some records of a type and holds `whole_sets_only` on it is refused `remove_values_preflight` as needing every record of it, as a purge preflight naming no type is, whoever holds the records the selection reaches; without the setting the same preflight is answered; one not shown the type is answered the same report whether or not the selection reached a record of it, counted as if it held no record of the type, and saying the act may reach a type it is not shown (lakelands#1892); asking appends nothing" }
check! { PREFLIGHT_ID_OF_SHOWN = a_principals_purge_id_is_of_the_rows_it_is_shown, "116, extended (lakelands#1903): two lakes at one head whose `crm` brought the same `partner` in and a different record of `vault`, a type kept from `writer`: `writer`'s preflight of `crm` answers one id in both, the host's two; a purge under `writer`'s id is refused as invalid, saying the report is not of this purge, and the hidden record stays: an id never takes a row its principal was not shown", given }
check! { ONE_TYPE = a_purge_that_names_a_type_retires_what_the_source_brought_into_it_alone, "039, extended: a purge that names a type retires, in one append, the live records the source brought into that type, and leaves the source's records of its other types and other sources' records of that type; the report names the type, counts it alone and names no type unsearched" }
check! { CO_OWNED_IN_TYPE = a_co_owned_record_refuses_a_typed_purge_only_in_the_named_type, "039, extended: a record of another type of the source that another hand also wrote does not refuse a purge that names a type; one in the named type refuses it whole as invalid, naming it and the type, and nothing is appended" }
check! { OWN_REFERENCES = a_typed_purge_names_the_sources_own_records_that_still_refer_into_it, "039, extended: a typed purge leaves the source's records of its other types, and its report names those that refer to a record it takes, by a `via` field, as it names any other record outside the purge" }
check! { TYPED_LINKS = a_typed_purge_takes_the_links_of_the_named_types_relations_and_no_other, "039, extended, and 035: a typed purge takes the source's link records of the relations the named type declares with its records; the source's link records of another type's relation that end at a purged record stay and are named in the report" }
check! { TYPED_ID = a_preflight_of_a_type_and_one_of_the_source_whole_answer_ids_of_their_own, "039, extended: at one head the preflight of a source whole and the preflight of the source from one type answer different ids; each is refused as invalid by the other's purge, appending nothing, and taken by its own" }
check! { TYPE_REFUSED = a_purge_from_a_type_it_cannot_take_from_is_refused, "039, extended, and 010: a purge and a preflight that name a type that is not declared are not found; ones that name a view, or a type that keeps no per-field provenance, are refused as invalid saying why; nothing is appended" }

async fn a_purge_that_names_a_type_retires_what_the_source_brought_into_it_alone(
    store: Store,
) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let before = store.head().await.must("reading the head")?;
    let report = purge_from(store.as_ref(), "crm", "invoice").await;
    let report = report.must("purging `crm` from `invoice`")?;
    for (ty, key, want) in [
        ("invoice", "c1", false),
        ("invoice", "i1", true),
        ("partner", "p1", true),
        ("partner", "p2", true),
    ] {
        ensure!(
            live(&l, ty, key).await? == want,
            "after purging `crm` from `invoice`, `{ty}` `{key}` is not {}: {report:?}",
            if want { "live" } else { "retired" }
        );
    }
    let retired = events_after(store.as_ref(), before).await?;
    let retired = (retired.iter()).filter(|e| matches!(e.body, EventBody::RecordRetired { .. }));
    ensure!(
        report.ty.as_ref().map(TypeName::as_str) == Some("invoice")
            && (report.retired, per(&report)) == (1, vec![("invoice", 1)])
            && report.unsearched.is_empty()
            && retired.count() == 1,
        "the report of `crm` from `invoice` says {report:?}; it must name the type, one \
         invoice retired by one event, and no type unsearched"
    );
    Ok(())
}

async fn a_co_owned_record_refuses_a_typed_purge_only_in_the_named_type(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    l.upsert("partner", "p1", json!({"note": "kept"})).await?;
    let before = store.head().await.must("reading the head")?;
    refused_as!(
        "a purge of `crm` from `partner`, whose `p1` a person also wrote,",
        purge_from(store.as_ref(), "crm", "partner").await,
        Case::PurgeShared { ty: Some(ty), first, .. }
            if ty == "partner" && first.iter().any(|r| key_of(r) == "p1")
    )?;
    head_unmoved(store.as_ref(), before, "a purge from the co-owned type").await?;
    let report = purge_from(store.as_ref(), "crm", "invoice").await;
    let report = report.must("purging `crm` from `invoice` while its partner `p1` is co-owned")?;
    ensure!(
        report.retired == 1
            && !live(&l, "invoice", "c1").await?
            && live(&l, "partner", "p1").await?,
        "a co-owned partner must not hold a purge of `crm` from `invoice`: {report:?}"
    );
    Ok(())
}

async fn a_typed_purge_names_the_sources_own_records_that_still_refer_into_it(
    store: Store,
) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    // `crm` also feeds a `bill` that names its partner `p1` in a field.
    let mut bill = type_decl("bill", vec![sourced("partner_id", StorageKind::Text)]);
    bill.relations = vec![RelationDecl {
        via: Some("partner_id".into()),
        ..RelationDecl::to("billed_to", "partner")
    }];
    l.declare(bill).await?;
    feed_one(&l, "crm", "bill", "b1", json!({"partner_id": "p1"})).await?;
    let report = purge_from(store.as_ref(), "crm", "partner").await;
    let report = report.must("purging `crm` from `partner`")?;
    let want = vec![("bill", "billed_to", 1, vec!["bill b1".to_owned()])];
    ensure!(
        report.retired == 2 && referring(&report) == want && live(&l, "bill", "b1").await?,
        "a purge of `crm` from `partner` takes its two partners, leaves its bill `b1` and \
         names it as referring into the purge: {want:?}; the report says {report:?}"
    );
    Ok(())
}

async fn a_typed_purge_takes_the_links_of_the_named_types_relations_and_no_other(
    store: Store,
) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    // `crm` brought in the link from its invoice `c1` to its partner `p2`:
    // a record of the link type of `invoice`'s relation.
    let lt = link_type_name(&"invoice".into(), &"approved_by".into());
    let link = link_key(&"c1".into(), &"p2".into());
    let ends = json!({"from": "c1", "to": "p2"});
    feed_one(&l, "crm", lt.as_str(), link.as_str(), ends).await?;
    let report = purge_from(store.as_ref(), "crm", "partner").await;
    let report = report.must("purging `crm` from `partner`")?;
    let want = vec![("invoice", "approved_by", 1, vec![format!("{lt} {link}")])];
    ensure!(
        live(&l, lt.as_str(), link.as_str()).await? && referring(&report) == want,
        "a purge of `crm` from `partner` leaves the link of `invoice`'s relation that ends \
         at `p2` and names it: {want:?}; the report says {report:?}"
    );
    let report = purge_from(store.as_ref(), "crm", "invoice").await;
    let report = report.must("purging `crm` from `invoice`")?;
    let both = vec![("invoice", 1), (lt.as_str(), 1)];
    ensure!(
        !live(&l, lt.as_str(), link.as_str()).await? && per(&report) == both,
        "a purge of `crm` from `invoice` takes `c1` and the link its relation carries: \
         {both:?}; the report says {report:?}"
    );
    Ok(())
}

async fn a_preflight_of_a_type_and_one_of_the_source_whole_answer_ids_of_their_own(
    store: Store,
) -> Held {
    lake(store.as_ref()).await?;
    let (crm, invoice) = (SourceId::from("crm"), TypeName::from("invoice"));
    let before = store.head().await.must("reading the head")?;
    let whole = store.purge_preflight(&crm, None).await;
    let whole = whole.must("the preflight of `crm`")?;
    let typed = store.purge_preflight(&crm, Some(&invoice)).await;
    let typed = typed.must("the preflight of `crm` from `invoice`")?;
    ensure!(
        whole.report_id != typed.report_id && (whole.retired, typed.retired) == (3, 1),
        "at one head the preflight of `crm` and the one from `invoice` must answer ids of \
         their own, for three records and for one: {whole:?} and {typed:?}"
    );
    for (ty, id) in [(None, &typed), (Some(&invoice), &whole)] {
        let what = format!("a purge of `crm` from {ty:?} under the other preflight's id");
        let id = Some(id.report_id.as_str());
        let answer = store.purge_source(&crm, ty, id).await;
        refused_as!(&what, answer, Case::PurgeReportStale)?;
        head_unmoved(store.as_ref(), before, &what).await?;
    }
    let done = store.purge_source(&crm, Some(&invoice), Some(typed.report_id.as_str()));
    let done = done.await;
    let done = done.must("the purge from `invoice` under its own preflight's id")?;
    ensure!(
        done.retired == 1 && done.ty.as_ref() == Some(&invoice),
        "the purge from `invoice` under its preflight's id answered {done:?}"
    );
    Ok(())
}

async fn a_purge_from_a_type_it_cannot_take_from_is_refused(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let mut lines = type_decl("log_line", vec![sourced("text", StorageKind::Text)]);
    lines.field_meta = false;
    l.declare(lines).await?;
    feed_one(&l, "crm", "log_line", "l1", json!({"text": "hello"})).await?;
    l.declare(count_view("by_name", "partner", "name")).await?;
    let before = store.head().await.must("reading the head")?;
    let crm = SourceId::from("crm");
    for (ty, why) in [("log_line", "no_provenance"), ("by_name", "is_a_view")] {
        let name = TypeName::from(ty);
        let what = format!("a purge of `crm` from `{ty}`");
        let case = json!({"code": why, "type": ty});
        let done = purge_from(store.as_ref(), "crm", ty).await;
        refused_like(&what, done, &case)?;
        let seen = store.purge_preflight(&crm, Some(&name)).await;
        refused_like(&format!("the preflight of {what}"), seen, &case)?;
    }
    let none = purge_from(store.as_ref(), "crm", "nothing").await;
    ensure!(
        matches!(none, Err(Error::NotFound { .. })),
        "a purge from a type that is not declared must be not found; it answered {none:?}"
    );
    let what = "a purge from a type it cannot take from";
    head_unmoved(store.as_ref(), before, what).await
}

check! { CARRIED_LINKS_NAMED = a_purge_from_a_type_names_the_link_types_its_relations_carry, "039, 044 and 035: a purge of a source from one type reads that type and the link types of the relations of it that link records carry; the migration that removes such a relation retires its links itself, so the preflight and the purge of the type take none after it, and none once the relation is declared again as derived, which has no link type" }

async fn a_purge_from_a_type_names_the_link_types_its_relations_carry(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    // `route` r1 and r2, each linked to a partner over `calls_at`; the
    // links alone come from `bridge`.
    let route = |relations| {
        let mut route = type_decl("route", vec![sourced("name", StorageKind::Text)]);
        route.relations = relations;
        route
    };
    let mut carried = RelationDecl::to("calls_at", "partner");
    carried.authority = Authority::Source;
    l.declare(route(vec![carried])).await?;
    let lt = link_type_name(&"route".into(), &"calls_at".into());
    for (from, to) in [("r1", "p1"), ("r2", "p2")] {
        feed_one(&l, "tt", "route", from, json!({"name": "Harbor"})).await?;
        let key = link_key(&from.into(), &to.into());
        let ends = json!({"from": from, "to": to});
        feed_one(&l, "bridge", lt.as_str(), key.as_str(), ends).await?;
    }
    let (bridge, ty) = (SourceId::from("bridge"), TypeName::from("route"));
    let mut taken = Vec::new();
    // The relation carried by links, removed, and declared again as one
    // derived from matching names.
    let by_name = lakelands_api::ontology::Derived {
        pairs: vec![lakelands_api::ontology::MatchPair {
            member: None,
            from: "name".into(),
            to: "name".into(),
        }],
        filter: None,
    };
    let derived = RelationDecl {
        derived: Some(by_name),
        ..RelationDecl::to("calls_at", "partner")
    };
    for relations in [None, Some(vec![]), Some(vec![derived])] {
        if let Some(relations) = relations {
            l.migrate(route(relations)).await?;
        }
        let seen = store.purge_preflight(&bridge, Some(&ty)).await;
        taken.push(seen.must("the preflight of `bridge` from `route`")?.retired);
    }
    let done = purge_from(store.as_ref(), "bridge", "route").await;
    taken.push(done.must("the purge of `bridge` from `route`")?.retired);
    let stand = live(&l, lt.as_str(), "r1:p1").await? || live(&l, lt.as_str(), "r2:p2").await?;
    ensure!(
        taken == [2, 0, 0, 0] && !stand,
        "a purge of `bridge` from `route` must take its two links while `calls_at` is carried \
         by links, and none once the migration that removes the relation has retired them, \
         once it is declared again as derived, and at the purge; it took {taken:?}, and a \
         link is live: {stand}"
    );
    Ok(())
}

check! { REFERENCES_IN_AN_ARRAY = a_purge_names_a_record_whose_array_names_what_it_takes_once, "039, extended by 091: the preflight and the purge name a live record outside the purge whose `via` field holds an array that names records it takes, once under its relation however many of them it names, and no record whose array names none of them" }

async fn a_purge_names_a_record_whose_array_names_what_it_takes_once(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let fields = vec![
        sourced("text", StorageKind::Text),
        field("cites", StorageKind::Json),
    ];
    let mut learning = type_decl("learning", fields);
    learning.relations = vec![RelationDecl {
        cardinality: Cardinality::ManyToMany,
        via: Some("cites".into()),
        ..RelationDecl::to("cites", "learning")
    }];
    l.declare(learning).await?;
    let brought = ["a", "b"].map(|k| source_record("learning", k, json!({"text": k})));
    feed(&l, "crm", brought.into()).await?;
    // x names both of crm's, w only records the purge leaves.
    for (key, cites) in [
        ("c", json!([])),
        ("x", json!(["a", 7, "b", "a"])),
        ("w", json!(["c", "zzz"])),
    ] {
        l.upsert("learning", key, json!({"cites": cites})).await?;
    }
    let want = vec![("learning", "cites", 1, vec!["learning x".to_owned()])];
    let crm = SourceId::from("crm");
    let seen = store.purge_preflight(&crm, None);
    let seen = seen.await.must("the preflight of `crm`")?;
    let done = purge(store.as_ref(), "crm").await?;
    for (what, report) in [("preflight", &seen), ("purge", &done)] {
        let got = referring(report);
        ensure!(
            got == want && report.retired == 2,
            "the {what} of `crm` must take a and b and name x once under `cites`, and not w: \
             {want:?}; it took {} and named {got:?}",
            report.retired
        );
    }
    Ok(())
}

check! { REFERENCES_IN_AN_ARRAY_OF_OBJECTS = a_purge_reads_the_keys_an_arrays_objects_hold, "134 and 131: a purge that takes the records a member of an array's objects names reports the record holding it once under the relation; with the relation declared `holds` the same purge is refused as stranding it, and a purge of a record it does not name is not" }

async fn a_purge_reads_the_keys_an_arrays_objects_hold(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let mut pot = type_decl("pot", vec![sourced("name", StorageKind::Text)]);
    pot.key = vec!["name".into()];
    l.declare(pot).await?;
    let mut relation = member_via(Some("pots"), "name");
    l.declare(mandate(relation.clone())).await?;
    for (source, key) in [("crm", "core"), ("crm", "growth"), ("erp", "cash")] {
        feed_one(&l, source, "pot", key, json!({"name": key})).await?;
    }
    let held = json!({"pots": [{"name": "core"}, {"name": "growth"}, {"name": "core"}]});
    l.upsert("mandate", "m", held).await?;
    let crm = SourceId::from("crm");
    let seen = store.purge_preflight(&crm, None);
    let seen = seen.await.must("the preflight of `crm`")?;
    let want = vec![("mandate", "pots", 1, vec!["mandate m".to_owned()])];
    let got = referring(&seen);
    ensure!(
        got == want && seen.retired == 2,
        "the preflight must take core and growth and name m once: {got:?}"
    );
    relation.holds = true;
    l.declare(mandate(relation)).await?;
    let head = store.head().await.must("reading the head")?;
    let over = "1 over `pots` of `mandate`";
    for refused in [
        store.purge_preflight(&crm, None).await,
        store.purge_source(&crm, None, None).await,
    ] {
        match refused {
            Err(e) => strands("a purge of `crm`", e, over, false)?,
            Ok(r) => ensure!(false, "a held pot was taken: {r:?}"),
        }
    }
    head_unmoved(store.as_ref(), head, "the refused purge").await?;
    purge(store.as_ref(), "erp").await?;
    Ok(())
}

check! { ACT_WHOLE_ENDS_THE_ACT = a_purge_ends_with_its_whole_and_leaves_nothing_after_it, "039 and 099: a purge is one act in the log: its first event is its `source_purged`, its last its `act_whole`, and nothing of it follows the whole; the retirements lie between, whole and typed alike, and the report's position is the whole's" }
check! { PURGE_TAKES_A_WRITE_SINCE_ITS_REPORT = a_purge_takes_what_the_source_wrote_since_its_report, "039 and 099: a report names the selection its position held; a record the source brought in since, or a record it made again since, is taken in all the same, and the purge under the report's id retires it beside the records the report named, answering the selection the act found rather than the one the report read" }
check! { PURGE_STALE_ON_A_SHARED_KEY = a_shared_write_since_its_report_stales_a_purge, "039 and 099: a record the report named that another hand comes to share since, by a walk the report did not read, makes the report stale: the purge under its id is refused as invalid, appending nothing and leaving every record live; the preflight that follows says the record shared and refuses the purge whole" }
check! { ACT_RESUMES_AT_OPEN = an_act_a_stopped_writer_left_is_resumed_at_the_next_open, "099: a log holding a purge's `source_purged` and none of its `act_whole`, as a writer stopped between its parts leaves it, is resumed by the next writer's open: the act takes the records the source brought in as they stand, retires them, ends with its `act_whole`, and leaves one `source_purged` and one whole in the log", given }
check! { ACT_APPENDS_IN_PARTS = a_purge_appends_in_parts_of_at_most_part_events, "099: a purge appends its act in parts, every append holding at most `limits.part_events` events, `act_whole` among them, but for one record's retirements, which are never split: the first append holds `source_purged`, more than one append retires records, and the last ends with `act_whole`", given }
check! { PURGE_MADE_SINCE_SHARED = a_shared_write_on_a_record_made_since_the_report_answers_shared, "039 and 099: a record the source made after the report's position that another hand has come to hold is not the report's selection, so it does not stale the report; the act refuses the purge shared, naming it and appending nothing, as a purge without an id does" }
check! { ACT_REPEAT_FINISHES_AND_APPENDS_NOTHING = a_repeat_of_a_finished_act_answers_and_appends_nothing, "099: a purge that is done is answered again by the same verb, which appends nothing; a purge after it answers a selection of nothing and appends nothing" }
check! { ACT_REBUILD_SAME_LAKE = a_rebuild_after_a_purge_answers_the_same_lake, "039 and 099: a rebuild after the act answers the lake the act left, at the head and as of before the act, the purged records retired and the kept ones as they stood" }

async fn a_purge_ends_with_its_whole_and_leaves_nothing_after_it(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let before = store.head().await.must("reading the head")?;
    let done = purge(store.as_ref(), "crm").await?;
    let act = events_after(store.as_ref(), before).await?;
    let kinds: Vec<&str> = act.iter().map(|e| e.body.kind()).collect();
    let last = act.last().map(|e| e.position);
    ensure!(
        kinds.first() == Some(&"source_purged")
            && kinds.last() == Some(&"act_whole")
            && kinds.iter().filter(|k| **k == "source_purged").count() == 1
            && kinds.iter().filter(|k| **k == "act_whole").count() == 1
            && kinds.iter().filter(|k| **k == "record_retired").count() == 3
            && done.position == last.unwrap_or(Position::GENESIS),
        "a purge is one act: `source_purged` first, three retirements, `act_whole` last and the \
         report's position there; it appended {kinds:?}, the report naming {}",
        done.position
    );
    // A typed purge is the same frame.
    let before = store.head().await.must("reading the head")?;
    let done = purge_from(store.as_ref(), "erp", "invoice").await;
    let done = done.must("a typed purge")?;
    let act = events_after(store.as_ref(), before).await?;
    let kinds: Vec<&str> = act.iter().map(|e| e.body.kind()).collect();
    ensure!(
        kinds == ["source_purged", "record_retired", "act_whole"]
            && done.position == act.last().map(|e| e.position).unwrap_or(Position::GENESIS),
        "a typed purge ends with its whole too; it appended {kinds:?}, the report naming {}",
        done.position
    );
    Ok(())
}

async fn a_purge_takes_what_the_source_wrote_since_its_report(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let crm = SourceId::from("crm");
    let seen = store.purge_preflight(&crm, None);
    let seen = seen.await.must("the preflight of `crm`")?;
    // A record the source brought in since the report, and one it made
    // again since.
    feed_one(&l, "crm", "invoice", "i9", json!({"amount": 9})).await?;
    feed_one(&l, "crm", "partner", "p1", json!({"name": "Harbor City"})).await?;
    let p1 = l.read("partner", "p1").await?;
    let done = store.purge_source(&crm, None, Some(seen.report_id.as_str()));
    let done = done
        .await
        .must("a purge under the id of a report a write grew past")?;
    let per: Vec<(String, u32)> = done
        .types
        .iter()
        .map(|t| (t.ty.to_string(), t.retired))
        .collect();
    ensure!(
        seen.retired == 3
            && done.retired == 4
            && per == [("invoice".to_owned(), 2), ("partner".to_owned(), 2)],
        "the report named three records, and the purge must take the four the source's selection \
         had grown to: one more of `crm`'s records and the one made again; the report said \
         {seen:?}, the act {done:?}"
    );
    let retired = events_after(store.as_ref(), seen.position).await?;
    let p1_retired = retired.into_iter().find_map(|e| match e.body {
        EventBody::RecordRetired { key, version, .. } if key.as_str() == "p1" => Some(version),
        _ => None,
    });
    ensure!(
        p1_retired == Some(Version(p1.version.0 + 1))
            && !live(&l, "partner", "p1").await?
            && !live(&l, "invoice", "i9").await?
            && live(&l, "invoice", "i1").await?,
        "the record made again is retired as its latest version, the record brought in since \
         joins it, and `erp`'s stays: retired {p1_retired:?}, `p1` at version {}",
        p1.version.0
    );
    Ok(())
}

async fn a_shared_write_since_its_report_stales_a_purge(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let crm = SourceId::from("crm");
    let seen = store.purge_preflight(&crm, None);
    let seen = seen.await.must("the preflight of `crm`")?;
    // Another source writes the shared `status` on a record the report
    // named.
    feed_one(&l, "erp", "invoice", "c1", json!({"status": "paid"})).await?;
    let before = store.head().await.must("reading the head")?;
    let e = store
        .purge_source(&crm, None, Some(seen.report_id.as_str()))
        .await;
    let e = e.must_fail("a purge under a report whose record another hand came to share")?;
    ensure!(
        matches!(invalid_case(&e), Some(Case::PurgeReportStale)),
        "a purge whose report named a record another hand has come to share must be refused as \
         invalid, saying the report is not of this purge; it was refused as {e:?}"
    );
    head_unmoved(store.as_ref(), before, "a purge under a shared report").await?;
    ensure!(
        live(&l, "invoice", "c1").await? && live(&l, "partner", "p2").await?,
        "the refused purge retires nothing"
    );
    // The next preflight says the record shared and refuses the purge
    // whole.
    let seen = store.purge_preflight(&crm, None).await;
    let seen = seen.must_fail("the preflight of `crm` after the shared write")?;
    let e = store
        .purge_source(&crm, None, None)
        .await
        .must_fail("purging `crm` whole after the shared write")?;
    ensure!(
        shared(&seen).is_some_and(|(_, first)| first == ["c1"])
            && shared(&e).is_some_and(|(_, first)| first == ["c1"]),
        "the preflight and the purge say `c1` shared; they answered {seen:?} and {e:?}"
    );
    head_unmoved(store.as_ref(), before, "a refused preflight and purge").await
}

/// The line that leaves `crm`'s purge owed: a `source_purged` and
/// nothing after it, as a writer stopped between the act and its parts
/// leaves the lake.
fn stopped(store: &dyn LakeStore, known_at: Timestamp) -> (crate::Lines, lakelands_api::LakeId) {
    use lakelands_api::event::LOG_FORMAT_VERSION;
    use lakelands_api::principal::WriteContext;
    let lake = store.lake().clone();
    let id = lake.clone();
    let line: crate::Lines = Box::new(move |(tip, prev), fence| {
        let position = tip.next();
        let event = Event {
            v: LOG_FORMAT_VERSION,
            lake: id.clone(),
            position,
            id: lakelands_core::log::positional_id(&id, position),
            prev,
            known_at,
            writer: "system:lakelands".into(),
            on_behalf_of: None,
            origin: Origin::System,
            source: None,
            seen_at: None,
            upstream: None,
            procedure: None,
            context: WriteContext::default(),
            cause: None,
            fence,
            idempotency_key: None,
            delivery: None,
            sealed: None,
            body: EventBody::SourcePurged {
                source: SourceId::from("crm"),
                ty: None,
            },
            hash: lakelands_api::event::Digest::zero(),
        };
        (vec![crate::fixture::canonical_line(event)], 0)
    });
    (line, lake)
}

async fn an_act_a_stopped_writer_left_is_resumed_at_the_next_open(
    store: Store,
    given: Given,
) -> Held {
    use lakelands_api::engine::OpenMode;
    lake(store.as_ref()).await?;
    let known_at = log_events(store.as_ref())
        .await?
        .last()
        .map_or(Timestamp(0), |e| e.known_at);
    let (line, lake) = stopped(store.as_ref(), known_at);
    let c = (given.continued)(Some(store), lake, line, OpenMode::Write, Seams::default());
    let c = c.await.doing("continuing the lake below the store")?;
    let at = c
        .before
        .tip
        .as_ref()
        .map(|(p, _)| *p)
        .ok_or_else(|| Failure::new("the owed act's `source_purged` is at the log's tip"))?;
    let store = c.opened.doing("opening the lake again")?;
    let l = Lake::of(store.as_ref());
    // The open resumes the act beside the writer: poll the log, bounded,
    // for its `act_whole` before any verb is called, so that the resume is
    // what finished it.
    let start = Position(at.0 - 1);
    let mut whole = false;
    for _ in 0..6_000 {
        let holds = (events_after(store.as_ref(), start).await?)
            .iter()
            .any(|e| matches!(e.body, EventBody::ActWhole { .. }));
        if holds {
            whole = true;
            break;
        }
        pause(Duration::from_millis(10)).await;
    }
    ensure!(
        whole,
        "the writer's open must resume the owed act and end it with `act_whole` without any \
         caller's verb; the log holds {:?}",
        (events_after(store.as_ref(), start).await?)
            .iter()
            .map(|e| e.body.kind())
            .collect::<Vec<_>>()
    );
    // The act is whole before this purge is sent: it appends nothing.
    let head = store.head().await.must("reading the head")?;
    let repeat = purge(store.as_ref(), "crm").await?;
    head_unmoved(
        store.as_ref(),
        head,
        "a purge after the open's act is whole",
    )
    .await?;
    is!(
        repeat.retired,
        0,
        "once the open's act is whole, the purge after it answers a selection of nothing"
    );
    let act = events_after(store.as_ref(), start).await?;
    let kinds: Vec<&str> = act.iter().map(|e| e.body.kind()).collect();
    ensure!(
        kinds.first() == Some(&"source_purged")
            && kinds.last() == Some(&"act_whole")
            && kinds.iter().filter(|k| **k == "source_purged").count() == 1
            && kinds.iter().filter(|k| **k == "act_whole").count() == 1
            && kinds.iter().filter(|k| **k == "record_retired").count() == 3,
        "the act must be resumed and finished once: one `source_purged`, three retirements \
         and one `act_whole`; the log holds {kinds:?}"
    );
    for (ty, key, live_now) in [
        ("partner", "p1", false),
        ("partner", "p2", false),
        ("invoice", "c1", false),
        ("invoice", "i1", true),
    ] {
        ensure!(
            live(&l, ty, key).await? == live_now,
            "the resumed act must leave `{ty}` `{key}` as a purge does"
        );
    }
    Ok(())
}

async fn a_purge_appends_in_parts_of_at_most_part_events(store: Store, given: Given) -> Held {
    lake(store.as_ref()).await?;
    let mut few = limits();
    few.part_events = 2;
    let store = (given.relimit)(store, Seams::default(), few)
        .await
        .doing("the harness opened no lake")?;
    let before = store.head().await.must("reading the head")?;
    purge(store.as_ref(), "crm").await?;
    let ends = super::export::append_ends(store.as_ref()).await?;
    let act = events_after(store.as_ref(), before).await?;
    // The append each event belongs to, by its last position, in log
    // order: a single-event append's end is the event's own position.
    let mut appends: Vec<(Position, Vec<&str>)> = Vec::new();
    for e in &act {
        let end = ends.get(&e.position).copied().unwrap_or(e.position);
        match appends.last_mut() {
            Some((at, kinds)) if *at == end => kinds.push(e.body.kind()),
            _ => appends.push((end, vec![e.body.kind()])),
        }
    }
    let retiring = appends
        .iter()
        .filter(|(_, kinds)| kinds.contains(&"record_retired"))
        .count();
    ensure!(
        appends.len() > 2
            && retiring > 1
            && appends.iter().all(|(_, kinds)| kinds.len() <= 2)
            && appends
                .first()
                .is_some_and(|(_, kinds)| kinds.as_slice() == ["source_purged"])
            && appends
                .last()
                .is_some_and(|(_, kinds)| kinds.last() == Some(&"act_whole"))
            && (act.iter())
                .filter(|e| e.body.kind() == "record_retired")
                .count()
                == 3,
        "with `part_events` 2, a purge must append `source_purged`, then more than one part of \
         retirements, then its `act_whole`, no append holding more than two events and the \
         `act_whole` in the append that ends it; it appended {appends:?}"
    );
    Ok(())
}

async fn a_shared_write_on_a_record_made_since_the_report_answers_shared(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    let crm = SourceId::from("crm");
    let seen = store.purge_preflight(&crm, None);
    let seen = seen.await.must("the preflight of `crm`")?;
    // The source makes a record after the report named its selection, and
    // another source writes its shared field since.
    feed_one(&l, "crm", "invoice", "i9", json!({"amount": 9})).await?;
    feed_one(&l, "erp", "invoice", "i9", json!({"status": "open"})).await?;
    let before = store.head().await.must("reading the head")?;
    let e = store
        .purge_source(&crm, None, Some(seen.report_id.as_str()))
        .await
        .must_fail("a purge whose act's selection another hand holds too")?;
    ensure!(
        shared(&e).is_some_and(|(count, first)| count == 1 && first == ["i9"]),
        "the record the source made since the report is not of the report, so the id is not \
         stale: the act refuses the purge shared, naming `i9`; it answered {e:?}"
    );
    head_unmoved(store.as_ref(), before, "a purge whose selection is shared").await?;
    ensure!(
        live(&l, "invoice", "i9").await? && live(&l, "partner", "p1").await?,
        "the refused purge retires nothing"
    );
    // Without an id the same selection answers the same refusal.
    let e = store
        .purge_source(&crm, None, None)
        .await
        .must_fail("a purge without an id over a shared selection")?;
    ensure!(
        shared(&e).is_some_and(|(_, first)| first == ["i9"]),
        "a purge without an id answers the record shared too; it answered {e:?}"
    );
    head_unmoved(store.as_ref(), before, "a refused purge").await
}

async fn a_repeat_of_a_finished_act_answers_and_appends_nothing(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let done = purge(store.as_ref(), "crm").await?;
    let before = store.head().await.must("reading the head")?;
    // The act's repeat answers, appending nothing: its selection is gone.
    let repeat = purge(store.as_ref(), "crm").await?;
    let head = store.head().await.must("reading the head")?;
    head_unmoved(store.as_ref(), before, "a purge's repeat").await?;
    ensure!(
        repeat.retired == 0 && repeat.position == head && done.position == before,
        "a repeat of a finished purge answers a selection of nothing at the head it read and \
         appends nothing; the act answered {done:?}, the repeat {repeat:?}"
    );
    Ok(())
}

async fn a_rebuild_after_a_purge_answers_the_same_lake(store: Store) -> Held {
    lake(store.as_ref()).await?;
    let before = store.head().await.must("reading the head")?;
    purge(store.as_ref(), "crm").await?;
    let mut seen = Vec::new();
    for at in [None, Some(before)] {
        let l = Lake::of(store.as_ref());
        let mut out = Vec::new();
        for ty in ["partner", "invoice"] {
            let found = all_found(l.cat.as_ref(), &l.own, ty, find_at(at)).await?;
            let keys: Vec<String> = found.iter().map(|r| r.key.to_string()).collect();
            out.push((ty, keys));
        }
        seen.push(out);
    }
    store.rebuild().await.must("rebuilding")?;
    let mut again = Vec::new();
    for at in [None, Some(before)] {
        let l = Lake::of(store.as_ref());
        let mut out = Vec::new();
        for ty in ["partner", "invoice"] {
            let found = all_found(l.cat.as_ref(), &l.own, ty, find_at(at)).await?;
            let keys: Vec<String> = found.iter().map(|r| r.key.to_string()).collect();
            out.push((ty, keys));
        }
        again.push(out);
    }
    ensure!(
        seen == again,
        "a rebuild answers the lake the act left, at the head and as of before the act: {seen:?} \
         then {again:?}"
    );
    Ok(())
}

/// A report's retired count and its types, unsearched types, references,
/// moved values and quarantined types, each as words.
type Shape = (u32, [Vec<String>; 5]);

fn shape(r: &PurgeReport) -> Shape {
    let (moved, refs) = (r.moved.iter(), r.references.iter());
    let ours = [
        per(r)
            .into_iter()
            .map(|(t, n)| format!("{t} {n}"))
            .collect(),
        r.unsearched.iter().map(ToString::to_string).collect(),
        refs.map(|f| format!("{} {}", f.ty, f.relation)).collect(),
        moved.map(|m| format!("{} {}", m.ty, m.field)).collect(),
        r.quarantined.iter().map(|q| q.ty.to_string()).collect(),
    ];
    (r.retired, ours)
}

async fn a_principal_asks_a_purges_report_as_a_write_is_judged(store: Store) -> Held {
    use super::only::{holder, not_found, not_granted};
    use super::quarantine::{fed, kept};
    lake(store.as_ref()).await?;
    let l = Lake::of(store.as_ref());
    // `partner` declared `secret` again: one not shown it is answered as if
    // it were not there.
    let note = field("note", StorageKind::Text);
    let partner = type_decl("partner", vec![sourced("name", StorageKind::Text), note]);
    l.declare(TypeDecl {
        secret: true,
        ..partner
    })
    .await?;
    let mut lines = type_decl("log_line", vec![sourced("text", StorageKind::Text)]);
    lines.field_meta = false;
    l.declare(lines).await?;
    // What a report names beside the records: a link and a `via` field
    // into `p1`, an author's value in a field with an `initial`, and a
    // quarantined row; `badge` is retired by its verbs alone.
    let src = |name: &str, ty: Value| json!({"name": name, "type": ty, "authority": "source"});
    let about = json!({"name": "about", "target": "partner", "via": "who"});
    let stage = json!({"name": "stage", "type": {"kind": "text"}, "initial": "new"});
    for (name, fields, relations, by) in [
        (
            "ticket",
            json!([src(
                "who",
                json!({"kind": "reference", "target": "partner"})
            )]),
            json!([about]),
            "authors",
        ),
        (
            "lead",
            json!([src("name", json!({"kind": "text"})), stage]),
            json!([]),
            "authors",
        ),
        (
            "badge",
            json!([src("name", json!({"kind": "text"}))]),
            json!([]),
            "verbs",
        ),
    ] {
        let decl = json!({"declare": "type", "name": name, "fields": fields, "relations": relations, "retired_by": by});
        l.declare_json(decl).await?;
    }
    let lt = link_type_name(&"invoice".into(), &"approved_by".into());
    let link = json!({"from": "i1", "to": "p1"});
    let key = link_key(&"i1".into(), &"p1".into());
    feed_one(&l, "registry", lt.as_str(), key.as_str(), link).await?;
    feed_one(&l, "erp", "ticket", "t1", json!({"who": "p1"})).await?;
    feed_one(&l, "crm", "lead", "l1", json!({"name": "Ada"})).await?;
    l.upsert("lead", "l1", json!({"stage": "won"})).await?;
    feed_one(&l, "hr", "badge", "b1", json!({"name": "Ada"})).await?;
    let row = source_record("log_line", "q1", json!({"nope": "x"}));
    let kept = fed(&l, &l.own, "crm", kept("q"), vec![row]).await;
    kept.map_err(|e| Failure::new(format!("quarantining `q1`: {e:?}")))?;
    let host = store.purge_preflight(&"crm".into(), None).await;
    let host = shape(&host.must("the host's preflight of `crm`")?);
    ensure!(
        host.1[2..].iter().map(Vec::len).eq([2, 1, 1]),
        "the host's preflight of `crm` names two references, a moved value and a quarantined \
         type: {host:?}"
    );
    let before = store.head().await.must("reading the head")?;
    let s = store.as_ref();
    let narrow = json!({"default": "write", "types": {"log_line": {"default": "none"},
        "lead": {"fields": {"stage": "write_only"}}, "ticket": {"fields": {"who": "none"}},
        lt.as_str(): {"default": "none"}}});
    let scoped = json!({"default": "write", "types": {"ticket": {"only": {"who": "p2"}}}});
    let narrowed = (host.0, [host.1[0].clone(), vec![], vec![], vec![], vec![]]);
    let mut unscoped = host.clone();
    unscoped.1[2].retain(|f| f != "ticket about");
    for (who, want) in [
        (holder(s, "writer", json!({"default": "write"})), host),
        (holder(s, "narrow", narrow), narrowed),
        (holder(s, "scoped", scoped), unscoped),
    ] {
        let beyond = who.id.as_str() == "narrow";
        let got = l.cat.purge_preflight(&who, &"crm".into(), None).await;
        let got = got.must(&format!("`{}` asking the preflight of `crm`", who.id))?;
        ensure!(
            got.beyond_sight == beyond,
            "`{}` is told the purge of `crm` may reach a type it is not shown exactly when it \
             is not shown one `crm` may bring a value into ({beyond}): {got:?}",
            who.id
        );
        let got = shape(&got);
        ensure!(
            got == want,
            "`{}` may retire all `crm` brought in and asked its preflight: (retired, types, \
             unsearched, references, moved, quarantined) {want:?} was expected, the host's \
             narrowed to what it is shown, and it was answered {got:?}",
            who.id
        );
    }
    let ty = |ty: &str, grant: Value| json!({"default": "write", "types": {ty: grant}});
    let (harbor, one) = (json!({"name": "Harbor"}), json!({"amount": "1"}));
    for (id, grant, source) in [
        ("reader", json!({"default": "read"}), "crm"),
        ("unanswered", ty("partner", json!({"only": harbor})), "crm"),
        (
            "unwritable",
            ty("partner", json!({"writes_only": harbor})),
            "crm",
        ),
        (
            "unappliable",
            ty("invoice", json!({"writes_only": one})),
            "crm",
        ),
        ("writer", json!({"default": "write"}), "hr"),
    ] {
        let got = l
            .cat
            .purge_preflight(&holder(s, id, grant), &source.into(), None)
            .await;
        not_granted(&format!("`{source}`'s preflight asked by `{id}`"), got)?;
    }
    let blind = holder(s, "blind", ty("partner", json!({"default": "none"})));
    // Not refused over a `partner` record it is not shown (lakelands#1892):
    // answered without the type, and told the purge may reach one.
    let got = l.cat.purge_preflight(&blind, &"crm".into(), None).await;
    let got = got.must("`blind` asking the preflight of `crm`, naming no type")?;
    ensure!(
        got.beyond_sight && got.types.iter().all(|t| t.ty.as_str() != "partner"),
        "`blind`, not shown `partner`, is answered the preflight of `crm` without the type \
         and told the purge may reach a type it is not shown: {got:?}"
    );
    not_found(
        "the preflight of `crm` from `partner` asked by one not shown `partner`",
        l.cat
            .purge_preflight(&blind, &"crm".into(), Some(&"partner".into()))
            .await,
    )?;
    head_unmoved(store.as_ref(), before, "a principal's preflight").await
}

async fn a_principals_preflight_answers_where_its_write_would_land(store: Store) -> Held {
    use super::only::{holder, not_granted};
    use StorageKind::{Number, Text};
    use lakelands_api::ontology::RetiredBy;
    use lakelands_api::write::Selection;
    let l = Lake::of(store.as_ref());
    let fields = vec![sourced("owner", Text), sourced("n", Number)];
    l.declare(type_decl("memo", fields)).await?;
    // `note` names a `memo` by `on`: the host's `n1` still refers to `m1`.
    let on = json!({"name": "on", "type": {"kind": "reference", "target": "memo"}});
    let about = json!({"name": "about", "target": "memo", "via": "on"});
    let note = json!({"declare": "type", "name": "note", "fields": [on], "relations": [about]});
    l.declare_json(note).await?;
    // `badge` is retired only by its verbs, so a take-back that would
    // retire a record of it is refused everyone; one that keeps the
    // record asks only to write it.
    let fields = vec![sourced("owner", Text), sourced("tag", Text)];
    let badge = type_decl("badge", fields);
    l.declare(TypeDecl {
        retired_by: RetiredBy::Verbs,
        ..badge
    })
    .await?;
    // `live` brought `m1` and holds it; `gone` brought `m2`, which the
    // host has since retired: its selection reaches `memo` and takes
    // nothing of it.
    let delivered = |source: &'static str, id: &'static str, (ty, key, fields): Row| {
        let opts = IngestOpts {
            delivery: Some(DeliveryId::from(id)),
            ..IngestOpts::default()
        };
        let row = source_record(ty, key, fields);
        let source = SourceId::from(source);
        let (cat, own) = (l.cat.clone(), l.own.clone());
        async move { ingest_all_with(cat.as_ref(), &own, &source, opts, vec![row]).await }
    };
    type Row = (&'static str, &'static str, Value);
    let memo_row = |key| ("memo", key, json!({"owner": "ada", "n": 1}));
    // `other` brought `b1`, and `kin` wrote its `tag` after: `kin`'s
    // take-back keeps `b1`, which `other` still holds, and takes the tag.
    let badge_row = |tag| ("badge", "b1", json!({"owner": "ada", "tag": tag}));
    for (source, id, row) in [
        ("live", "live-1", memo_row("m1")),
        ("gone", "gone-1", memo_row("m2")),
        ("other", "other-1", badge_row("red")),
        ("kin", "kin-1", badge_row("blue")),
    ] {
        let got = delivered(source, id, row).await;
        got.must(&format!("delivering `{id}`"))?;
    }
    l.retire("memo", "m2").await?;
    l.upsert("note", "n1", json!({"on": "m1"})).await?;
    let before = store.head().await.must("reading the head")?;
    let s = store.as_ref();
    let memo = |grant: Value| json!({"default": "write", "types": {"memo": grant}});
    // Each principal, and whether its write lands where the act takes a
    // row and where it takes none. One not joined to the type's writers
    // holds a `writes_only` that cannot be applied, and so may write no
    // record of it; one scoped to another owner may write `memo`, but not
    // `m1`, so it is refused only where `m1` is taken.
    let only = |to: Value| memo(json!({"writes_only": to}));
    let table = [
        ("writer", json!({"default": "write"}), [true, true]),
        ("reader", json!({"default": "read"}), [false, false]),
        ("unjoined", only(json!({"n": "1"})), [false; 2]),
        ("another", only(json!({"owner": "bob"})), [false, true]),
    ];
    let asks = [
        ("live", "live-1", "a selection that takes `m1`"),
        ("gone", "gone-1", "one that takes nothing"),
    ];
    let memo_ty = TypeName::from("memo");
    for (id, grant, lands) in table {
        let who = holder(s, id, grant);
        for ((source, delivery, what), lands) in asks.into_iter().zip(lands) {
            let source = SourceId::from(source);
            let values = Selection::Delivery(DeliveryId::from(delivery));
            let got = l.cat.remove_values_preflight(&who, &source, &values).await;
            let purge = l.cat.purge_preflight(&who, &source, Some(&memo_ty));
            let purge = purge.await;
            let asked = |form: &str| format!("`{id}` asking the {form} preflight of {what}");
            if lands {
                let got = got.must(&asked("value"))?;
                purge.must(&asked("purge"))?;
                let host = store.remove_values_preflight(&source, &values).await;
                let host = host.must(&format!("the host asking the value preflight of {what}"))?;
                let same = got.report_id == host.report_id;
                ensure!(
                    same,
                    "`{id}`'s value preflight of {what} is the host's: {got:?}"
                );
            } else {
                not_granted(&asked("value"), got)?;
                not_granted(&asked("purge"), purge)?;
            }
        }
    }
    untyped(&l, s).await?;
    unseen_references(&l, s, false).await?;
    kept_and_narrowed(&l, s).await?;
    head_unmoved(store.as_ref(), before, "a principal's preflights").await?;
    unseen_references(&l, s, true).await
}

/// A purge that names no type names none before its rows: one that takes
/// nothing is answered a reader an empty report, one that takes a record
/// it may not retire is refused (116).
async fn untyped(l: &Lake, s: &dyn LakeStore) -> Held {
    use super::only::{holder, not_granted};
    let reader = holder(s, "reader", json!({"default": "read"}));
    let got = l.cat.purge_preflight(&reader, &"gone".into(), None).await;
    let got = got.must("`reader` asking the untyped purge preflight of one that takes nothing")?;
    ensure!(got.retired == 0, "it retires nothing: {got:?}");
    let got = l.cat.purge_preflight(&reader, &"live".into(), None).await;
    let what = "`reader` asking the untyped purge preflight of one that takes `m1`";
    not_granted(what, got)
}

/// A take-back that retires `m1`: the host's report names `n1`'s reference
/// into it; one not shown `note` is answered a value or purge report that
/// names none (116); declared `secret` first, `note` is named none still
/// (120).
async fn unseen_references(l: &Lake, s: &dyn LakeStore, secret: bool) -> Held {
    use super::only::holder;
    use lakelands_api::write::{PurgeReference, Selection};
    let (live, memo) = (SourceId::from("live"), TypeName::from("memo"));
    let values = Selection::Delivery(DeliveryId::from("live-1"));
    let refs = |r: &[PurgeReference]| {
        (r.iter())
            .map(|f| format!("{} {}", f.ty, f.relation))
            .collect::<Vec<_>>()
    };
    let host = s.remove_values_preflight(&live, &values).await;
    let host = refs(
        &host
            .must("the host asking the value preflight of `live-1`")?
            .references,
    );
    let purged = s.purge_preflight(&live, Some(&memo)).await;
    let purged = refs(
        &purged
            .must("the host asking the purge preflight of `live`'s `memo`")?
            .references,
    );
    ensure!(
        host == ["note about"] && purged == host,
        "the host names `n1`: value {host:?}, purge {purged:?}"
    );
    let grant = json!({"default": "write", "types": {"note": {"default": "none"}}});
    let unseen = holder(s, "unseen", grant);
    if secret {
        let on = json!({"name": "on", "type": {"kind": "reference", "target": "memo"}});
        let about = json!({"name": "about", "target": "memo", "via": "on"});
        let note = json!({"declare": "type", "name": "note", "fields": [on],
            "relations": [about], "secret": true});
        l.declare_json(note).await?;
    }
    let before = s.head().await.must("reading the head")?;
    let got = l.cat.remove_values_preflight(&unseen, &live, &values).await;
    let got = got.must("`unseen` asking the value preflight of `live-1`")?;
    let purged = l.cat.purge_preflight(&unseen, &live, Some(&memo)).await;
    let purged = purged.must("`unseen` asking the purge preflight of `live`'s `memo`")?;
    let (got, purged) = (refs(&got.references), refs(&purged.references));
    ensure!(
        got.is_empty() && purged.is_empty(),
        "`unseen` is named `note`, secret {secret}: value {got:?}, purge {purged:?}"
    );
    head_unmoved(s, before, "`unseen`'s preflights").await
}

/// A take-back that keeps `b1` and takes its `tag`: a writer is answered
/// though only verbs retire `badge`; one that may not write `b1` as it
/// stands is refused; one that writes `tag` but may not read it is answered
/// a report that does not name it (116).
async fn kept_and_narrowed(l: &Lake, s: &dyn LakeStore) -> Held {
    use super::only::{holder, not_granted};
    use lakelands_api::write::Selection;
    let kin = SourceId::from("kin");
    let values = Selection::Delivery(DeliveryId::from("kin-1"));
    let named = |r: &lakelands_api::write::RemoveReport| {
        r.fields
            .iter()
            .any(|f| f.ty.as_str() == "badge" && f.field.as_str() == "tag")
    };
    let host = s.remove_values_preflight(&kin, &values).await;
    let host = host.must("the host asking the value preflight of `kin-1`")?;
    ensure!(named(&host), "the host takes `badge.tag`: {host:?}");
    let badge = |grant: Value| json!({"default": "write", "types": {"badge": grant}});
    let writer = holder(s, "writer", json!({"default": "write"}));
    let got = l.cat.remove_values_preflight(&writer, &kin, &values).await;
    let got = got.must("`writer` asking the value preflight of one that keeps `b1`")?;
    ensure!(
        named(&got) && got.report_id == host.report_id,
        "`writer`'s value preflight of `kin-1` is the host's: it answered {got:?}"
    );
    let grant = badge(json!({"writes_only": {"owner": "bob"}}));
    let another = holder(s, "another", grant);
    let got = l.cat.remove_values_preflight(&another, &kin, &values).await;
    not_granted("`another` asking the value preflight of `kin-1`", got)?;
    let blind = holder(s, "blind", badge(json!({"fields": {"tag": "write_only"}})));
    let got = l.cat.remove_values_preflight(&blind, &kin, &values).await;
    let got = got.must("`blind` asking the value preflight of one that keeps `b1`")?;
    ensure!(
        !named(&got) && got.report_id == host.report_id,
        "`blind`'s value preflight of `kin-1` names no field it does not read: it answered {got:?}"
    );
    Ok(())
}

/// A lake with `m1` of `memo` brought in from `s`, and `g1` of `gone`,
/// since retired and its type withdrawn, so that `s`'s selection reaches a
/// type no sight judges; `blind` who may write `memo` but not read it,
/// `writer` who reads and writes it, and its head.
async fn write_only_memo(store: &Store) -> Result<(Lake, [Principal; 2], Position), Failure> {
    let l = Lake::of(store.as_ref());
    // `memo` is declared `secret`, so `blind`, who may only write it, is
    // answered at a read door as if it were not there.
    for (ty, key) in [("gone", "g1"), ("memo", "m1")] {
        let n = vec![sourced("n", StorageKind::Number)];
        let secret = ty == "memo";
        l.declare(TypeDecl {
            secret,
            ..type_decl(ty, n)
        })
        .await?;
        feed_one(&l, "s", ty, key, json!({"n": 1})).await?;
    }
    l.retire("gone", "g1").await?;
    let withdraw = json!({"declare": "withdraw", "kind": "type", "name": "gone"});
    l.declare_json(withdraw).await?;
    let grant = json!({"default": "write", "types": {"memo": {"default": "write_only"}}});
    let blind = super::only::holder(store.as_ref(), "blind", grant);
    let writer = super::only::holder(store.as_ref(), "writer", json!({"default": "write"}));
    let head = store.head().await.must("reading the head")?;
    Ok((l, [blind, writer], head))
}

async fn a_value_preflight_answers_only_one_that_reads_what_it_reaches(store: Store) -> Held {
    let (l, [blind, writer], before) = write_only_memo(&store).await?;
    let (s, all) = (SourceId::from("s"), everything());
    let got = l.cat.find(&blind, &"memo".into(), Default::default()).await;
    super::only::not_found("`blind`'s `find` of a `memo`", got)?;
    let got = l.cat.remove_values_preflight(&blind, &s, &all).await;
    super::only::not_found("`blind`'s value preflight of `s`", got)?;
    let got = l.cat.remove_values_preflight(&writer, &s, &all).await;
    let got = got.must("`writer` asking the value preflight of `s`")?;
    let n = got.retired.iter().map(|r| r.retired).sum::<u32>();
    is!(n, 1, "`writer`'s value preflight retires `m1`");
    head_unmoved(store.as_ref(), before, "a principal's value preflight").await
}

/// A holder of the `claim` records `u` holds, with `whole_sets_only` where
/// `whole`.
fn part(s: &dyn LakeStore, id: &str, whole: bool) -> Principal {
    let grant = json!({"only": {"holder": "u"}, "whole_sets_only": whole});
    let grant = json!({"default": "write", "types": {"claim": grant}});
    super::only::holder(s, id, grant)
}

/// A lake of `claim`, where `s1` brought `c1`, held by `v`, `s3` brought
/// `c3`, held by `u`, and `s2` brought nothing; and its head.
async fn claims(store: &Store) -> Result<(Lake, Position), Failure> {
    let l = Lake::of(store.as_ref());
    let fields = vec![
        sourced("holder", StorageKind::Text),
        sourced("note", StorageKind::Text),
    ];
    l.declare(type_decl("claim", fields)).await?;
    feed_one(&l, "s1", "claim", "c1", json!({"holder": "v"})).await?;
    feed_one(&l, "s3", "claim", "c3", json!({"holder": "u"})).await?;
    Ok((l, store.head().await.must("reading the head")?))
}

async fn a_purge_preflight_of_a_whole_set_type_is_refused_a_part_holder(store: Store) -> Held {
    let (l, _) = claims(&store).await?;
    // `s4` brings `c4` of `claim`, whose `note` `s5` writes.
    feed_one(&l, "s4", "claim", "c4", json!({"holder": "v"})).await?;
    feed_one(&l, "s5", "claim", "c4", json!({"note": "x"})).await?;
    let (s, claim) = (store.as_ref(), TypeName::from("claim"));
    let before = s.head().await.must("reading the head")?;
    let host = s.purge_preflight(&"s4".into(), None).await;
    let host = host.as_ref().err().and_then(shared);
    ensure!(
        host.as_ref().is_some_and(|(_, k)| *k == ["c4"]),
        "the host's preflight of `s4` is refused naming `c4`: {host:?}"
    );
    let u = part(s, "u", true);
    for (source, ty, what) in [
        ("s2", Some(&claim), "of `s2` from `claim`, taking nothing"),
        ("s1", Some(&claim), "of `s1` from `claim`, which takes `c1`"),
        ("s2", None, "of `s2`, naming no type"),
    ] {
        let got = l.cat.purge_preflight(&u, &source.into(), ty).await;
        let what = format!("`u`'s purge preflight {what}");
        refused_as!(&what, got, Case::WholeSetNeeded { ty } if *ty == claim)?;
    }
    let (w, s2) = (part(s, "w", false), "s2".into());
    let got = l.cat.purge_preflight(&w, &s2, Some(&claim)).await;
    let got = got.must("`w` asking the purge preflight of `s2` from `claim`")?;
    ensure!(got.retired == 0, "it retires nothing: {got:?}");
    // One not shown `claim` is not told of it, by a refusal or by an
    // answer that differs with what the source brought in (lakelands#1892).
    let hidden = hidden_claim(s);
    let mut answers = Vec::new();
    for source in ["s1", "s4", "s2"].map(SourceId::from) {
        let got = l.cat.purge_preflight(&hidden, &source, None).await;
        let what = format!("`hidden` asking the purge preflight of `{source}`, naming no type");
        let got = got.must(&what)?;
        // All but the source asked and the id that binds the act.
        let (source, report_id) = (SourceId::from(""), String::new());
        answers.push(PurgeReport {
            source,
            report_id,
            ..got
        });
    }
    ensure!(
        answers.iter().all(|a| *a == answers[2])
            && answers[2].retired == 0
            && answers[2].beyond_sight,
        "`hidden` is answered the same of `s1`, which brought `c1` of `claim`, of `s4`, whose \
         `c4` another source wrote too, and of `s2`, which brought nothing, but the source and \
         the id, `claim` left out and the act said to reach a type it is not shown: {answers:?}"
    );
    head_unmoved(s, before, "a principal's purge preflight").await
}

/// A principal not shown `claim`: its grant names a part of it, under
/// `whole_sets_only`, but answers no record of it.
fn hidden_claim(s: &dyn LakeStore) -> Principal {
    let grant = json!({"default": "none", "only": {"holder": "u"}, "whole_sets_only": true});
    let grant = json!({"default": "write", "types": {"claim": grant}});
    super::only::holder(s, "hidden", grant)
}

async fn a_value_preflight_of_a_whole_set_type_is_refused_a_part_holder(store: Store) -> Held {
    let (l, before) = claims(&store).await?;
    let (s, all) = (store.as_ref(), everything());
    let u = part(s, "u", true);
    for source in ["s1", "s3"].map(SourceId::from) {
        let got = l.cat.remove_values_preflight(&u, &source, &all).await;
        let what = format!("`u`'s value preflight of `{source}`");
        refused_as!(&what, got, Case::WholeSetNeeded { ty } if ty.as_str() == "claim")?;
    }
    let (w, s3) = (part(s, "w", false), "s3".into());
    let got = l.cat.remove_values_preflight(&w, &s3, &all).await;
    let got = got.must("`w` asking the value preflight of `s3`")?;
    let n = got.retired.iter().map(|r| r.retired).sum::<u32>();
    is!(n, 1, "`w`'s value preflight retires `c3`");
    let hidden = hidden_claim(s);
    let mut answers = Vec::new();
    for source in ["s1", "s2"].map(SourceId::from) {
        let got = l.cat.remove_values_preflight(&hidden, &source, &all).await;
        let what = format!("`hidden` asking the value preflight of `{source}`");
        let got = got.must(&what)?;
        ensure!(
            got.beyond_sight && got.types.is_empty() && got.retired.is_empty(),
            "{what} is told the act may reach a type it is not shown, and names none: {got:?}"
        );
        // All but the source asked, the id that binds the act, and the time.
        let (source, report_id, expected_ms) = (SourceId::from(""), String::new(), 0);
        answers.push(lakelands_api::write::RemoveReport {
            source,
            report_id,
            expected_ms,
            ..got
        });
    }
    ensure!(
        answers[0] == answers[1],
        "`hidden` is answered the same of `s1`, which brought `c1` of `claim`, and of `s2`, \
         which brought nothing, but the source, the id and the time: {answers:?}"
    );
    head_unmoved(s, before, "a principal's value preflight").await
}

/// A lake of `memo`, whose `n` is a source's, and `card`, whose authored
/// `holder` admits `sb` and `sc`: `sa` brought `m1` of `memo`, `sb` brought
/// `c1` of `card`, `sc` brought nothing; and its head.
async fn cards(store: &Store) -> Result<(Lake, Position), Failure> {
    let l = Lake::of(store.as_ref());
    l.declare(type_decl("memo", vec![sourced("n", StorageKind::Number)]))
        .await?;
    let holder = json!({"name": "holder", "type": {"kind": "text"}, "admits": ["sb", "sc"]});
    let card = json!({"declare": "type", "name": "card", "field_meta": true, "fields": [holder]});
    l.declare_json(card).await?;
    feed_one(&l, "sa", "memo", "m1", json!({"n": 1})).await?;
    feed_one(&l, "sb", "card", "c1", json!({"holder": "v"})).await?;
    Ok((l, store.head().await.must("reading the head")?))
}

async fn a_preflight_judges_a_narrowing_on_what_the_source_may_bring(store: Store) -> Held {
    let (l, before) = cards(&store).await?;
    let (s, all, card) = (store.as_ref(), everything(), TypeName::from("card"));
    let grant = json!({"only": {"holder": "u"}, "key_or_listing_only": true});
    let grant = json!({"default": "write", "types": {"card": grant}});
    let part = super::only::holder(s, "part", grant);
    let whole = super::only::holder(s, "whole", json!({"default": "write"}));
    let sa = SourceId::from("sa");
    let [p, w] = [&part, &whole].map(|who| l.cat.purge_preflight(who, &sa, None));
    let (p, w) = (p.await, w.await);
    let p = p.must("`part`'s purge preflight of `sa`, naming no type")?;
    let w = w.must("`whole`'s purge preflight of `sa`, naming no type")?;
    ensure!(
        (shape(&p), &p.report_id) == (shape(&w), &w.report_id),
        "`part` is answered `whole`'s report: {p:?} against {w:?}"
    );
    let p = l.cat.remove_values_preflight(&part, &sa, &all).await;
    let p = p.must("`part`'s value preflight of `sa`")?;
    let w = l.cat.remove_values_preflight(&whole, &sa, &all).await;
    let w = w.must("`whole`'s value preflight of `sa`")?;
    ensure!(
        (&p.report_id, &p.retired) == (&w.report_id, &w.retired),
        "`part` is answered `whole`'s value report: {p:?} against {w:?}"
    );
    for source in ["sb", "sc"].map(SourceId::from) {
        let got = l.cat.purge_preflight(&part, &source, None).await;
        let what = format!("`part`'s purge preflight of `{source}`, naming no type");
        refused_as!(&what, got, Case::KeyOrListingOnly { ty } if *ty == card)?;
        let got = l.cat.remove_values_preflight(&part, &source, &all).await;
        let what = format!("`part`'s value preflight of `{source}`");
        refused_as!(&what, got, Case::KeyOrListingOnly { ty } if *ty == card)?;
    }
    head_unmoved(s, before, "a principal's preflight").await
}

async fn a_purge_preflight_answers_only_one_that_reads_what_it_takes(store: Store) -> Held {
    let (l, [blind, writer], before) = write_only_memo(&store).await?;
    let (memo, s) = (TypeName::from("memo"), SourceId::from("s"));
    for (source, ty, what) in [
        ("s", Some(&memo), "of `s` from `memo`"),
        ("s", None, "of `s`, naming no type"),
        (
            "t",
            Some(&memo),
            "of `t`, which brought nothing, from `memo`",
        ),
        ("t", None, "of `t`, which brought nothing, naming no type"),
    ] {
        let got = l.cat.purge_preflight(&blind, &source.into(), ty).await;
        super::only::not_found(&format!("`blind`'s purge preflight {what}"), got)?;
    }
    let got = l.cat.purge_preflight(&writer, &s, Some(&memo)).await;
    let got = got.must("`writer`'s purge preflight of `s` from `memo`")?;
    ensure!(got.retired == 1, "`writer`'s purge retires `m1`: {got:?}");
    head_unmoved(store.as_ref(), before, "a principal's purge preflight").await
}

/// `partner` (a sourced `name`) and `vault` (a sourced `code`, declared
/// `secret`); `crm` brings in `p1`, then `hidden[0]` brings `h1` into
/// `vault` and `hidden[1]` `h2`. Answers the head.
pub(super) async fn shown_and_hidden(
    store: &dyn LakeStore,
    hidden: [&str; 2],
) -> Result<Position, Failure> {
    let l = Lake::of(store);
    l.declare(type_decl(
        "partner",
        vec![sourced("name", StorageKind::Text)],
    ))
    .await?;
    let vault = type_decl("vault", vec![sourced("code", StorageKind::Text)]);
    l.declare(TypeDecl {
        secret: true,
        ..vault
    })
    .await?;
    feed_one(&l, "crm", "partner", "p1", json!({"name": "Harbor"})).await?;
    for (source, key) in hidden.into_iter().zip(["h1", "h2"]) {
        feed_one(&l, source, "vault", key, json!({"code": key})).await?;
    }
    store.head().await.must("reading the head")
}

/// A principal not shown `vault`.
pub(super) fn not_shown_vault(store: &dyn LakeStore) -> Principal {
    let grants = json!({"default": "write", "types": {"vault": {"default": "none"}}});
    super::only::holder(store, "writer", grants)
}

async fn a_principals_purge_id_is_of_the_rows_it_is_shown(store: Store, given: Given) -> Held {
    let one = shown_and_hidden(store.as_ref(), ["crm", "erp"]).await?;
    let twin = (given.twin)(store.lake().clone(), Default::default()).await;
    let twin = twin.doing("the harness opened no twin")?;
    let other = shown_and_hidden(twin.as_ref(), ["erp", "crm"]).await?;
    ensure!(
        one == other,
        "the twins stand at one head: {one:?}, {other:?}"
    );
    let crm = SourceId::from("crm");
    let mut ids = vec![];
    for s in [&store, &twin] {
        let who = not_shown_vault(s.as_ref());
        let l = Lake::of(s.as_ref());
        let got = l.cat.purge_preflight(&who, &crm, None).await;
        let got = got.must("`writer` asking the preflight of `crm`")?;
        let host = s.purge_preflight(&crm, None).await;
        let host = host.must("the host's preflight of `crm`")?;
        ids.push((got.report_id, host.report_id));
    }
    ensure!(
        ids[0].0 == ids[1].0 && ids[0].1 != ids[1].1,
        "two lakes at one head where `crm` brought the same rows `writer` is shown and \
         different ones it is not answer `writer` one id and the host two: {ids:?}"
    );
    let e = store
        .purge_source(&crm, None, Some(ids[0].0.as_str()))
        .await;
    let e = e.must_fail("a purge under the id of a principal not shown all it takes")?;
    ensure!(
        matches!(invalid_case(&e), Some(Case::PurgeReportStale)),
        "a purge under the id of a principal not shown `h1` must be refused as invalid, \
         saying the report is not of this purge; it was refused as {e:?}"
    );
    Lake::of(store.as_ref()).read("vault", "h1").await?;
    Ok(())
}
