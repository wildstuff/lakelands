//! The fold of a thinning on the kept views of its type: every group a
//! taken record's versions held is stranded and keeps the folds it had, a
//! later erasure folds again from the log, and a view made again carries
//! its stranded groups
//! (`docs/decisions/102-a-thinned-series-keeps-its-roll-ups.md`). Each row
//! appends the act's part below the store, as the walk would.
//!
//! And the records a purge would strand: a live record the purge does not
//! take that names one it would retire, over a relation that holds its
//! target, refuses the purge, its preflights and a take-back of values
//! that retires the record, whoever asks, each asker counted only what it
//! is shown
//! (`docs/decisions/131-a-relation-may-hold-its-target-and-a-purge-that-would-strand-it-is-refused-whoever-asks.md`).

use super::erasable::{Keys, again, with};
use super::only::holder;
use crate::Lines;
use crate::fixture::{canonical_line, source_record, try_upsert};
use crate::prelude::*;
use lakelands_api::ontology::FieldType;
use lakelands_api::seam::{SETTING_TYPE, VIEW_KEPT_SETTING};
use lakelands_api::write::{DeclarationKind, PurgeReference, Withdrawal};

check!(
    THIN_GROUP_STRANDED = a_group_a_taken_record_held_is_stranded_and_answers_as_before,
    "102 (lakelands#1639): a thinning takes `t1`; `t4`, which moved from `b` to `c`; `t5`, retired; `t6` to `t9`, each of whose states stood in groups under a `where` of `daily`, or a value of the `floor` it names, in force from the state up to the next; and `t10`, whose first state was put while `daily` stood withdrawn. The kept `daily` then answers every group it answered before as before, and `describe_type` counts twelve stranded groups, one for each group a taken state stood in. `find` of the type omits the taken keys, and a rebuild answers the same",
    given
);

check!(
    THIN_ERASURE_RESTATES_STRANDED_FOLDS = an_erasure_folds_a_stranded_group_again,
    "102 (lakelands#1639): a kept view's group stranded by the thinning of `crm`'s `a` folds again when `crm`'s values are removed — its sum drops `a`'s 9 and its maximum falls to the next holder's 5 — and when `erp` is forgotten its sum drops `erp`'s values, the group stranded after each",
    given
);

check!(
    THIN_STRANDED_MAKE_CARRIES = a_view_made_again_carries_its_stranded_groups,
    "102 (lakelands#1639): a declaration of the source that makes the kept `daily` again carries its stranded group `a`, whose taken `t1` held its maximum, and counts none of its members twice. A later member folds in, and when it retires the maximum falls back to `t1`'s carried 9. Redeclaring `daily` with another measure, migrating a field it reads, and setting `floor`, which its `where` names, are each refused `stranded_make` naming `daily`",
    given
);

/// The horizon every row's act cuts at.
pub(super) const HORIZON: &str = "2026-06-01T00:00:00Z";

/// Appends below `store` a thinning of `ty` by `at` in one part taking
/// `keys`, as the act's walk would, and opens the lake again with `seams`.
async fn thin(
    (store, seams): (Store, Seams),
    given: &Given,
    ty: &str,
    keys: &[&str],
) -> Result<Store, Failure> {
    use lakelands_api::engine::OpenMode;
    use lakelands_api::event::EventId;
    let lake = store.lake().clone();
    let events = log_events(store.as_ref()).await?;
    let taken = |e: &&Event| matches!(e.body, EventBody::LeaseTaken { .. });
    let (Some(template), Some(last)) = (events.iter().find(taken).cloned(), events.last()) else {
        return Err(Failure::new(
            "the lake's log holds its writer's `lease_taken`",
        ));
    };
    let body = EventBody::ValuesThinned {
        ty: ty.into(),
        by: "at".into(),
        before: Timestamp::parse(HORIZON).expect("an instant"),
        keys: keys.iter().map(|k| RecordKey::from(*k)).collect(),
    };
    let known_at = last.known_at;
    let line: Lines = Box::new(move |(tip, prev), fence| {
        // The act is whole: its `act_whole` follows it, as the act's own
        // last part writes it.
        let act = tip.next();
        let event = |position: Position, prev, body| Event {
            position,
            id: EventId(format!("{:032x}", position.0)),
            prev,
            known_at,
            fence,
            body,
            ..template.clone()
        };
        let first = canonical_line(event(act, prev, body));
        let whole = EventBody::ActWhole { act };
        let last = canonical_line(event(act.next(), first.hash.clone(), whole));
        (vec![first, last], 0)
    });
    let c = (given.continued)(Some(store), lake, line, OpenMode::Write, seams);
    let c = c
        .await
        .doing(format!("appending the thinning of {keys:?}"))?;
    c.opened.doing("opening the lake after the thinning")
}

/// `tick`, its instants `at`, its group `m` and its value `n`, with
/// `more` fields beside them.
pub(super) fn tick(more: &[FieldDecl]) -> TypeDecl {
    let mut fields = vec![
        field("at", StorageKind::DateTime),
        field("m", StorageKind::Text),
        field("n", StorageKind::Number),
    ];
    fields.extend_from_slice(more);
    type_decl("tick", fields)
}

/// `daily` over `tick` by `m`: `c` its count, `t` the measure `sum`.
pub(super) fn daily(r#where: Option<&str>, sum: &str) -> TypeDecl {
    let fields = vec![
        field("m", StorageKind::Text),
        field("c", StorageKind::Number),
        field("t", StorageKind::Number),
    ];
    let mut d = view_of(
        "daily",
        "tick",
        &["m"],
        fields,
        &[("c", "count()"), ("t", sum)],
    );
    if let Some(view) = d.view.as_mut() {
        view.r#where = r#where.map(Into::into);
    }
    d
}

/// Writes `tick` `key` in group `m` holding `n`, on day `day` of January.
pub(super) async fn tick_at(l: &Lake, key: &str, m: &str, n: u64, day: u32) -> Held {
    let at = format!("2026-01-{day:02}T00:00:00Z");
    l.upsert("tick", key, json!({"at": at, "m": m, "n": n}))
        .await?;
    Ok(())
}

/// Each group `view` answers, with its fields `fields`.
pub(super) async fn answers(l: &Lake, view: &str, fields: &[&str]) -> Result<Vec<String>, Failure> {
    let rs = l.all_found(view, find_at(None)).await?;
    Ok(rs
        .iter()
        .map(|r| {
            let f = fields
                .iter()
                .map(|f| r.fields.get(*f).cloned().unwrap_or(Value::Null));
            let f: Vec<String> = f.map(|v| v.to_string()).collect();
            format!("{} {}", r.key, f.join("/"))
        })
        .collect())
}

/// How many of `view`'s groups `describe_type` counts stranded.
pub(super) async fn stranded(l: &Lake, view: &str) -> Result<u64, Failure> {
    Ok(l.describe_type(view).await?.stranded)
}

/// `view` answers `want` of its `fields` and counts `strands` stranded
/// groups, or `red` says otherwise, `when` naming the step.
async fn held(
    l: &Lake,
    (view, fields): (&str, &[&str]),
    (want, strands): (&[&str], u64),
    when: &str,
    red: &mut Vec<String>,
) -> Held {
    let now = answers(l, view, fields).await?;
    if now != want {
        red.push(format!("{when} `{view}` answers {now:?}, not {want:?}"));
    }
    let n = stranded(l, view).await?;
    if n != strands {
        red.push(format!(
            "{when} `describe_type` counts {n} stranded groups, not {strands}"
        ));
    }
    Ok(())
}

async fn a_group_a_taken_record_held_is_stranded_and_answers_as_before(
    store: Store,
    given: Given,
) -> Held {
    let l = Lake::of(store.as_ref());
    // Each of `t6` to `t9` stood in a group only under a rule in force
    // after its state was put: `daily` made again with another `where`,
    // or `floor` set to another value; `t8`'s `i` and `t9`'s `k` until its
    // next state only. `t10`'s first state stood in none.
    l.declare(tick(&[])).await?;
    l.set("floor", json!(0)).await?;
    l.declare(daily(Some("n > 9"), "sum(n)")).await?;
    l.set(&format!("{VIEW_KEPT_SETTING}daily"), json!(true))
        .await?;
    for (key, m, n) in [
        ("t6", "e", 1),
        ("t7", "h", 20),
        ("t7", "g", 1),
        ("t8", "i", 1),
    ] {
        tick_at(&l, key, m, n, 6).await?;
    }
    l.declare(daily(Some("n > setting('floor')"), "sum(n)"))
        .await?;
    tick_at(&l, "t8", "j", 50, 8).await?;
    tick_at(&l, "t9", "k", 0, 9).await?;
    l.set("floor", json!(-1)).await?;
    tick_at(&l, "t9", "l", 7, 9).await?;
    l.set("floor", json!(0)).await?;
    // `t10`'s `x` stood in no group: `daily` was withdrawn while it was
    // `t10`'s state.
    let withdrawn = Declaration::Withdraw(Withdrawal {
        kind: DeclarationKind::Type,
        name: "daily".into(),
    });
    l.declare_as(withdrawn, "withdrawing `daily`").await?;
    tick_at(&l, "t10", "x", 30, 10).await?;
    tick_at(&l, "t10", "y", 30, 10).await?;
    l.declare(daily(Some("n > setting('floor')"), "sum(n)"))
        .await?;
    for (key, m, n, day) in [("t1", "a", 1, 1), ("t2", "a", 2, 2), ("t3", "c", 5, 3)] {
        tick_at(&l, key, m, n, day).await?;
    }
    tick_at(&l, "t4", "b", 3, 4).await?;
    tick_at(&l, "t4", "c", 3, 4).await?;
    tick_at(&l, "t5", "d", 4, 5).await?;
    l.retire("tick", "t5").await?;
    // A source declared again makes `daily` once more, after them all.
    l.declare(tick(&[field("note", StorageKind::Text)])).await?;
    let was = answers(&l, "daily", &["c", "t"]).await?;
    let store = thin(
        (store, Seams::default()),
        &given,
        "tick",
        &["t1", "t4", "t5", "t6", "t7", "t8", "t9", "t10"],
    )
    .await?;
    let l = Lake::of(store.as_ref());
    let mut red = Vec::new();
    for when in ["after the act", "after a rebuild"] {
        if when == "after a rebuild" {
            store.rebuild().await.must("rebuilding the projection")?;
        }
        let now = answers(&l, "daily", &["c", "t"]).await?;
        if now != was {
            red.push(format!("{when} `daily` answers {now:?}, before it {was:?}"));
        }
        let n = stranded(&l, "daily").await?;
        if n != 12 {
            red.push(format!(
                "{when} `describe_type` counts {n} stranded groups, not 12"
            ));
        }
        let found = l.all_found("tick", find_at(None)).await?;
        let keys: Vec<&str> = found.iter().map(|r| r.key.as_str()).collect();
        if keys != ["t2", "t3"] {
            red.push(format!("{when} `tick` finds {keys:?}, not `t2` and `t3`"));
        }
    }
    ensure!(
        red.is_empty(),
        "a group a taken record held is stranded and answers as before: {}",
        red.join("; ")
    );
    Ok(())
}

async fn an_erasure_folds_a_stranded_group_again(store: Store, given: Given) -> Held {
    // `n` is sealed under its source's key, which forgetting destroys.
    let keys = Arc::new(Keys::default());
    let store = again(&given.reopen, store, with(&keys), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    let n = FieldDecl {
        erasable: true,
        ..sourced("n", StorageKind::Number)
    };
    let at = field("at", StorageKind::DateTime);
    l.declare(type_decl(
        "line",
        vec![at, field("g", StorageKind::Text), n],
    ))
    .await?;
    let fields = vec![
        field("g", StorageKind::Text),
        field("c", StorageKind::Number),
        field("t", StorageKind::Number),
        field("high", StorageKind::Number),
    ];
    let measures = [("c", "count()"), ("t", "sum(n)"), ("high", "max(n)")];
    l.declare(view_of("sums", "line", &["g"], fields, &measures))
        .await?;
    l.set(&format!("{VIEW_KEPT_SETTING}sums"), json!(true))
        .await?;
    l.ingest("crm", vec![source_record("line", "a", json!({"n": 9}))])
        .await
        .must("feeding `crm`'s `a`")?;
    let erp = vec![
        source_record("line", "b", json!({"n": 5})),
        source_record("line", "c", json!({"n": 1})),
    ];
    l.ingest("erp", erp).await.must("feeding `erp`'s two")?;
    for key in ["a", "b", "c"] {
        let at = "2026-01-01T00:00:00Z";
        l.upsert("line", key, json!({"at": at, "g": "x"})).await?;
    }
    let store = thin((store, with(&keys)), &given, "line", &["a"]).await?;
    let l = Lake::of(store.as_ref());
    let mut red = Vec::new();
    let sums = ("sums", &["c", "t", "high"][..]);
    held(&l, sums, (&["x 3/15/9"], 1), "after the act", &mut red).await?;
    let all = Selection::WrittenBefore(Timestamp::from_date(9999, 1, 1).expect("a date"));
    let (crm, erp) = (SourceId::from("crm"), SourceId::from("erp"));
    let removed = store.remove_values(&crm, &all, false, None);
    removed.await.must("removing what `crm` wrote")?;
    held(
        &l,
        sums,
        (&["x 3/6/5"], 1),
        "after `crm`'s values are removed",
        &mut red,
    )
    .await?;
    let forgot = store.forget_source(&erp, None);
    forgot.await.must("forgetting `erp`")?;
    held(
        &l,
        sums,
        (&["x 3/0/null"], 1),
        "after `erp` is forgotten",
        &mut red,
    )
    .await?;
    ensure!(
        red.is_empty(),
        "an erasure folds a stranded group again from the log: {}",
        red.join("; ")
    );
    Ok(())
}

async fn a_view_made_again_carries_its_stranded_groups(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(tick(&[])).await?;
    l.set("floor", json!(0)).await?;
    l.declare(daily(Some("n > setting('floor')"), "max(n)"))
        .await?;
    l.set(&format!("{VIEW_KEPT_SETTING}daily"), json!(true))
        .await?;
    for (key, m, n, day) in [("t1", "a", 9, 1), ("t2", "a", 2, 2), ("t3", "b", 4, 3)] {
        tick_at(&l, key, m, n, day).await?;
    }
    let store = thin((store, Seams::default()), &given, "tick", &["t1"]).await?;
    let l = Lake::of(store.as_ref());
    let mut red = Vec::new();
    let kept = ("daily", &["c", "t"][..]);
    held(
        &l,
        kept,
        (&["a 2/9", "b 1/4"], 1),
        "after the act",
        &mut red,
    )
    .await?;
    // A field the view reads nothing of: the make carries `a`'s record.
    l.declare(tick(&[field("note", StorageKind::Text)])).await?;
    held(&l, kept, (&["a 2/9", "b 1/4"], 1), "made again", &mut red).await?;
    tick_at(&l, "t6", "a", 20, 6).await?;
    let after = (&["a 3/20", "b 1/4"][..], 1);
    held(&l, kept, after, "a later member folded in", &mut red).await?;
    // Its maximum falls back to the taken holder's entry, carried.
    l.retire("tick", "t6").await?;
    let back = (&["a 2/9", "b 1/4"][..], 1);
    held(&l, kept, back, "the later member retired", &mut red).await?;
    let measure = daily(Some("n > setting('floor')"), "sum(n)");
    let measure = l.cat.declare(&l.own, Declaration::Type(measure)).await;
    let mut moved = tick(&[field("note", StorageKind::Text)]);
    if let Some(f) = moved.fields.iter_mut().find(|f| f.name.as_str() == "n") {
        f.ty = FieldType::kind(StorageKind::Decimal);
    }
    let floor = json!({"key": "floor", "value": 1});
    let refused = [
        ("redeclaring `daily` with `sum(n)`", measure.map(|_| ())),
        (
            "migrating `tick`'s `n` to decimals",
            migrated(&l, moved).await,
        ),
        (
            "setting `floor`",
            try_upsert(l.cat.as_ref(), &l.own, SETTING_TYPE, "floor", floor)
                .await
                .map(|_| ()),
        ),
    ];
    for (what, done) in refused {
        let ok = matches!(
            invalid_case(&done),
            Some(Case::StrandedMake { view, .. }) if view.as_str() == "daily"
        );
        if !ok {
            red.push(format!(
                "{what} answered {done:?}, not `stranded_make` naming `daily`"
            ));
        }
    }
    held(
        &l,
        kept,
        (&["a 2/9", "b 1/4"], 1),
        "after the refusals",
        &mut red,
    )
    .await?;
    ensure!(
        red.is_empty(),
        "a view made again carries its stranded groups: {}",
        red.join("; ")
    );
    Ok(())
}

/// Migrates the lake to `to`, its preflight and its apply, as the owner.
async fn migrated(l: &Lake, to: TypeDecl) -> lakelands_api::Result<()> {
    let m = migration(to);
    let report = l.cat.migrate(&l.own, m.clone()).await?.data.report_id;
    l.cat.migrate_apply(&l.own, m, &report).await.map(|_| ())
}

check!(
    PURGE_REFUSED_WHERE_IT_STRANDS = a_purge_that_would_strand_a_held_record_is_refused,
    "131 (lakelands#1851): a purge of `crm` while an author's bill names its partner `p1` over `billed_to`, which holds its target, is refused `purge_strands`, naming the relation and the one bill, and the head does not move; so is the take-back of `crm`'s values that would retire `p1`. Once the bill is retired the purge runs, and its report lists a memo naming `p1` over `noted`, which does not hold (039)"
);

check!(
    PURGE_STRANDS_WHOEVER_ASKS = a_bill_the_asker_is_not_answered_still_refuses_its_purge,
    "131 (lakelands#1851): a bill naming `p1` over a holding relation that the asking principal is not answered, its rows narrowed or its type unshown, still refuses that principal's preflight of `crm` and its preflight of taking back `crm`'s values: each refusal sets `unshown`, holds nothing in `held`, and says no key of the bill. The host's two preflights and the purge are refused with the bill counted"
);

check!(
    PURGE_STRANDS_COUNTS_ONLY_SHOWN = a_principals_refusal_counts_only_the_bills_it_is_answered,
    "131 (lakelands#1907): with one bill naming `p1` over a holding relation that the principal is answered and one it is not, its preflight's refusal, and its preflight's of taking back `crm`'s values, counts one, names only the first, and sets `unshown`, its message saying the rest as records it is not shown; the host's two count two"
);

check!(
    PURGE_STRANDS_AFTER_ITS_REPORT = a_reference_written_after_the_report_refuses_the_purge,
    "131: a clean preflight's id, repeated after a bill comes to name `p1` over a holding relation, is refused `purge_strands`, not `purge_report_stale`, and the head does not move, and so is a clean preflight's id of taking back `crm`'s values, not refused stale; repeated after the bill is retired, the purge runs"
);

check!(
    PURGE_TAKES_WHAT_IT_HOLDS = what_the_purge_takes_itself_strands_nothing,
    "131: a reference from a bill `crm` brought in, from a retired bill, over a derived relation, and a link `crm` brought in strand nothing, and the purge of `crm` runs, naming no reference; a purge of `crm` from `partner` alone is refused for its own bill and link that name a partner over a holding relation"
);

check!(
    RELATION_HOLDS_A_STORED_CARRIER = only_a_relation_with_a_stored_carrier_holds,
    "131: `holds` on a derived relation, and on a relation to a borrowed type, is refused `relation_cannot_hold` naming the type and the relation, and the head does not move; on a `via` relation and on a relation carried by links it is declared, and the type's schema hash does not move"
);

/// `partner`, of which `crm` brings in `p1` (`Harbor`) and `p2`
/// (`Cedar`), and `bill`: an `owner`, a `name` matched to a partner's over
/// the derived `same_name`, a `partner_id`, which sources and authors both
/// write, naming one over `billed_to`, and links to one over
/// `approved_by`. `billed_to` and `approved_by` hold their target.
async fn billed(store: &dyn LakeStore) -> Result<Lake, Failure> {
    let l = Lake::of(store);
    l.declare(type_decl(
        "partner",
        vec![sourced("name", StorageKind::Text)],
    ))
    .await?;
    l.declare(bill("bill", true)).await?;
    let partners = [("p1", "Harbor"), ("p2", "Cedar")];
    let partners = partners.map(|(k, n)| source_record("partner", k, json!({"name": n})));
    l.ingest("crm", partners.into())
        .await
        .must("feeding `crm`'s partners")?;
    Ok(l)
}

/// The type `name` [`billed`] declares as `bill`, its relations holding
/// where `holds`.
fn bill(name: &str, holds: bool) -> TypeDecl {
    let mut partner_id = field("partner_id", StorageKind::Text);
    partner_id.authority = Authority::Shared;
    let fields = ["owner", "name"].map(|f| field(f, StorageKind::Text));
    let mut bill = type_decl(name, [vec![partner_id], fields.into()].concat());
    let by_name = Derived {
        pairs: vec![MatchPair {
            from: "name".into(),
            to: "name".into(),
        }],
        filter: None,
    };
    bill.relations = vec![
        RelationDecl {
            via: Some("partner_id".into()),
            holds,
            ..RelationDecl::to("billed_to", "partner")
        },
        RelationDecl {
            derived: Some(by_name),
            ..RelationDecl::to("same_name", "partner")
        },
        RelationDecl {
            authority: Authority::Source,
            holds,
            ..RelationDecl::to("approved_by", "partner")
        },
    ];
    bill
}

/// What a refusal as `purge_strands` holds, each reference as
/// `<type>.<relation> <count>: <first>, ...`, and whether it says some
/// are not shown.
fn strands(e: &Error) -> Option<(Vec<String>, bool)> {
    let Some(Case::PurgeStrands { held, unshown, .. }) = invalid_case(e) else {
        return None;
    };
    let one = |r: &PurgeReference| {
        let first: Vec<String> = r
            .first
            .iter()
            .map(|f| format!("{} {}", f.ty, f.key))
            .collect();
        format!(
            "{}.{} {}: {}",
            r.ty,
            r.relation,
            r.records,
            first.join(", ")
        )
    };
    Some((held.iter().map(one).collect(), *unshown))
}

/// `e` must be a refusal as `purge_strands` holding `held`, `unshown` set
/// where asked.
fn strands_as(what: &str, e: &Error, held: &[&str], unshown: bool) -> Held {
    let want = Some((held.iter().map(|h| (*h).to_owned()).collect(), unshown));
    let got = strands(e);
    ensure!(
        got == want,
        "{what} must be refused `purge_strands` holding {held:?}, `unshown` {unshown}; it \
         answered {e:?}"
    );
    Ok(())
}

/// Every value `source` wrote.
fn everything() -> Selection {
    Selection::WrittenBefore(Timestamp::from_date(9999, 1, 1).expect("a date"))
}

async fn a_purge_that_would_strand_a_held_record_is_refused(store: Store) -> Held {
    let s = store.as_ref();
    let l = billed(s).await?;
    let mut memo = type_decl("memo", vec![field("partner_id", StorageKind::Text)]);
    memo.relations = vec![RelationDecl {
        via: Some("partner_id".into()),
        ..RelationDecl::to("noted", "partner")
    }];
    l.declare(memo).await?;
    l.upsert("bill", "b1", json!({"partner_id": "p1"})).await?;
    l.upsert("memo", "m1", json!({"partner_id": "p1"})).await?;
    let (crm, before) = (
        SourceId::from("crm"),
        s.head().await.must("reading the head")?,
    );
    let what = "a purge of `crm` while an author's bill names `p1` over `billed_to`, which holds";
    let e = refused_unmoved(s, before, what, s.purge_source(&crm, None, None).await).await?;
    strands_as(what, &e, &["bill.billed_to 1: bill b1"], false)?;
    let what = "taking back `crm`'s values, which would retire `p1`";
    let taken = s.remove_values(&crm, &everything(), false, None).await;
    let e = refused_unmoved(s, before, what, taken).await?;
    strands_as(what, &e, &["bill.billed_to 1: bill b1"], false)?;
    l.retire("bill", "b1").await?;
    let done = s.purge_source(&crm, None, None).await;
    let done = done.must("the purge of `crm` once its bill is retired")?;
    let named: Vec<(&str, &str, u64)> = (done.references.iter())
        .map(|r| (r.ty.as_str(), r.relation.as_str(), r.records))
        .collect();
    ensure!(
        done.retired == 2 && named == [("memo", "noted", 1)],
        "the purge of `crm` once its bill is retired must take both partners and list the memo \
         naming `p1` over `noted`, which does not hold; it took {} and listed {named:?}",
        done.retired
    );
    Ok(())
}

/// A principal whose `bill`s are those it owns.
fn narrowed(store: &dyn LakeStore) -> Principal {
    let only = json!({"default": "write", "types": {"bill": {"only": {"owner": "me"}}}});
    holder(store, "narrowed", only)
}

async fn a_bill_the_asker_is_not_answered_still_refuses_its_purge(store: Store) -> Held {
    let s = store.as_ref();
    let l = billed(s).await?;
    let fields = json!({"partner_id": "p1", "owner": "other"});
    l.upsert("bill", "b1", fields).await?;
    let crm = SourceId::from("crm");
    let unshown = json!({"default": "write", "types": {"bill": {"default": "none"}}});
    let unshown = holder(s, "unshown", unshown);
    for (who, how) in [
        (narrowed(s), "is not answered"),
        (unshown, "is not shown the type of"),
    ] {
        let what = format!(
            "`{}`'s preflight of `crm` while a bill it {how} names `p1`",
            who.id
        );
        let purge = l.cat.purge_preflight(&who, &crm, None).await;
        let values = l
            .cat
            .remove_values_preflight(&who, &crm, &everything())
            .await;
        for (e, of) in [(purge.map(|_| ()), ""), (values.map(|_| ()), " values")] {
            let what = format!("{what}{of}");
            let e = e.must_fail(&what)?;
            strands_as(&what, &e, &[], true)?;
            let said = e.to_string();
            ensure!(
                !said.contains("b1"),
                "{what} must say no key of the bill; it said {said:?}"
            );
        }
    }
    let what = "the host's preflight of `crm`";
    let e = s.purge_preflight(&crm, None).await.must_fail(what)?;
    strands_as(what, &e, &["bill.billed_to 1: bill b1"], false)?;
    let what = "the host's preflight of taking back `crm`'s values";
    let e = s.remove_values_preflight(&crm, &everything()).await;
    strands_as(
        what,
        &e.must_fail(what)?,
        &["bill.billed_to 1: bill b1"],
        false,
    )?;
    let before = s.head().await.must("reading the head")?;
    let what = "the purge of `crm`";
    let e = refused_unmoved(s, before, what, s.purge_source(&crm, None, None).await).await?;
    strands_as(what, &e, &["bill.billed_to 1: bill b1"], false)
}

async fn a_principals_refusal_counts_only_the_bills_it_is_answered(store: Store) -> Held {
    let s = store.as_ref();
    let l = billed(s).await?;
    for (key, owner) in [("b1", "other"), ("b2", "me")] {
        let fields = json!({"partner_id": "p1", "owner": owner});
        l.upsert("bill", key, fields).await?;
    }
    let crm = SourceId::from("crm");
    let who = narrowed(s);
    let purge = l.cat.purge_preflight(&who, &crm, None).await;
    let values = l
        .cat
        .remove_values_preflight(&who, &crm, &everything())
        .await;
    for (e, of) in [(purge.map(|_| ()), ""), (values.map(|_| ()), " values")] {
        let what = format!("`narrowed`'s preflight of `crm`{of}, answered one of two bills");
        let e = e.must_fail(&what)?;
        strands_as(&what, &e, &["bill.billed_to 1: bill b2"], true)?;
        let said = e.to_string();
        ensure!(
            said.contains("and records you are not shown") && !said.contains("b1"),
            "{what} must say the bill it is not answered only as records it is not shown; it \
             said {said:?}"
        );
    }
    let what = "the host's preflight of `crm`";
    let e = s.purge_preflight(&crm, None).await.must_fail(what)?;
    strands_as(what, &e, &["bill.billed_to 2: bill b1, bill b2"], false)?;
    let what = "the host's preflight of taking back `crm`'s values";
    let e = s.remove_values_preflight(&crm, &everything()).await;
    strands_as(
        what,
        &e.must_fail(what)?,
        &["bill.billed_to 2: bill b1, bill b2"],
        false,
    )
}

async fn a_reference_written_after_the_report_refuses_the_purge(store: Store) -> Held {
    let s = store.as_ref();
    let l = billed(s).await?;
    let crm = SourceId::from("crm");
    let clean = s.purge_preflight(&crm, None).await;
    let id = clean.must("the preflight of `crm`")?.report_id;
    let clean = s.remove_values_preflight(&crm, &everything()).await;
    let values = clean
        .must("the preflight of taking back `crm`'s values")?
        .report_id;
    l.upsert("bill", "b1", json!({"partner_id": "p1"})).await?;
    let before = s.head().await.must("reading the head")?;
    let what = "the purge of `crm` under its clean preflight's id, once a bill names `p1`";
    let again = s.purge_source(&crm, None, Some(&id)).await;
    let e = refused_unmoved(s, before, what, again).await?;
    strands_as(what, &e, &["bill.billed_to 1: bill b1"], false)?;
    let what = "taking back `crm`'s values under its clean preflight's id, once a bill names `p1`";
    let again = s
        .remove_values(&crm, &everything(), false, Some(&values))
        .await;
    let e = refused_unmoved(s, before, what, again).await?;
    strands_as(what, &e, &["bill.billed_to 1: bill b1"], false)?;
    l.retire("bill", "b1").await?;
    let done = s.purge_source(&crm, None, Some(&id)).await;
    let done = done.must("the purge of `crm` under that id once the bill is retired")?;
    ensure!(
        done.retired == 2,
        "the purge of `crm` once the bill is retired must take both partners; it took {}",
        done.retired
    );
    Ok(())
}

async fn what_the_purge_takes_itself_strands_nothing(store: Store) -> Held {
    let s = store.as_ref();
    let l = billed(s).await?;
    // `crm`'s own bill names `p1`, and its own link `p2`; a retired bill
    // names `p1`, and another only shares `p2`'s name.
    let lt = link_type_name(&"bill".into(), &"approved_by".into());
    let link = link_key(&"b0".into(), &"p2".into());
    let own = vec![
        source_record("bill", "b0", json!({"partner_id": "p1"})),
        source_record(
            lt.as_str(),
            link.as_str(),
            json!({"from": "b0", "to": "p2"}),
        ),
    ];
    l.ingest("crm", own)
        .await
        .must("feeding `crm`'s bill and link")?;
    l.upsert("bill", "b2", json!({"partner_id": "p1"})).await?;
    l.retire("bill", "b2").await?;
    l.upsert("bill", "b4", json!({"name": "Cedar"})).await?;
    let (crm, partner) = (SourceId::from("crm"), TypeName::from("partner"));
    let before = s.head().await.must("reading the head")?;
    let what = "a purge of `crm` from `partner` alone";
    let one = s.purge_source(&crm, Some(&partner), None).await;
    let e = refused_unmoved(s, before, what, one).await?;
    let link_held = format!("bill.approved_by 1: {lt} {link}");
    strands_as(what, &e, &[&link_held, "bill.billed_to 1: bill b0"], false)?;
    let done = s.purge_source(&crm, None, None).await;
    let done = done.must("the purge of `crm`")?;
    ensure!(
        done.retired == 4 && done.references.is_empty(),
        "the purge of `crm` must take its two partners, its bill and its link and name no \
         reference; it took {} and named {:?}",
        done.retired,
        done.references
    );
    Ok(())
}

async fn only_a_relation_with_a_stored_carrier_holds(store: Store) -> Held {
    let s = store.as_ref();
    let l = billed(s).await?;
    let borrow = json!({"declare": "borrow", "name": "stock", "lender": "north",
        "key": [{"name": "id", "kind": "text"}]});
    l.declare_json(borrow).await?;
    let mut derived = bill("slip", false);
    derived.relations[1].holds = true;
    let mut borrowed = type_decl("slip", vec![field("stock_id", StorageKind::Text)]);
    borrowed.relations = vec![RelationDecl {
        via: Some("stock_id".into()),
        holds: true,
        ..RelationDecl::to("drawn_from", "stock")
    }];
    for (decl, relation, how) in [
        (derived, "same_name", "a derived relation"),
        (borrowed, "drawn_from", "a relation to a borrowed type"),
    ] {
        let before = s.head().await.must("reading the head")?;
        let what = format!("`holds` on {how}");
        let e = refused_unmoved(s, before, &what, l.try_declare(decl).await).await?;
        let refused = matches!(invalid_case(&e),
            Some(Case::RelationCannotHold { ty, relation: r }) if ty.as_str() == "slip" && r.as_str() == relation);
        ensure!(
            refused,
            "{what} must be refused `relation_cannot_hold` naming `slip` and `{relation}`; it \
             answered {e:?}"
        );
    }
    l.declare(bill("slip", false)).await?;
    let hash = |d: lakelands_api::describe::TypeDescription| d.lifecycle.schema_hash;
    let unheld = hash(l.describe_type("slip").await?);
    l.declare(bill("slip", true)).await?;
    let held = hash(l.describe_type("slip").await?);
    ensure!(
        held == unheld,
        "`holds` declared on `slip`'s `via` and link relations must leave its schema hash \
         {unheld:?}; it moved to {held:?}"
    );
    Ok(())
}
