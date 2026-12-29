//! A record the host refused, quarantined
//! (`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`,
//! extended): the host's door keeps it as an ingest keeps one the lake
//! refused, with no ingest of it, and a caller's `(run, line)` keys
//! either kind, so a re-send is the same quarantined record.

use std::path::Path;

use lakelands_api::error::Case;
use lakelands_api::quarantine::{
    ClosedWhy, HostRefused, QuarantineFilter, QuarantineId, Quarantined, Resubmits,
};
use lakelands_api::{IngestOpts, engine::OpenMode};

use super::erasable::{Keys, person, plain_outside_box, with};
use super::only::holder;
use super::quarantine::{
    closed_as, contact, fed, indexes, inv, invoice, kept, kind, listed, of, qid, row_of, told,
};
use super::quarantine_sealed::inflated;
use super::vocabulary::hosting;
use crate::fixture::{committed, get_at, refused_like, source_record};
use crate::prelude::*;

check!(
    QUARANTINED_BY_HOST = a_record_the_host_refused_is_quarantined,
    "085, extended: `quarantine` keeps a record the host refused, though its cells would land, under `(erp, run-1, 4)` with the host's cause and reason as `refused_by_host`, and lands nothing; without a pair under the store's delivery at index 0; a type not declared and a cause not of its form are refused, appending nothing"
);

check!(
    QUARANTINED_BY_RUN_AND_LINE = a_run_and_line_key_either_kind,
    "085, extended: a record the lake refused under run `run-1` at line 11 is quarantined as `(erp, run-1, 11)`; the call sent again appends nothing; refused otherwise it is version 2; the host's refusal at the same pair is version 3 of the same record, and sent again is a duplicate"
);

check!(
    QUARANTINED_ACROSS_CALLS = one_delivery_in_two_calls_keys_by_line,
    "085, extended: one delivery sent in two calls of two records, each naming its line and the second of each refused, lists two quarantined records, `(erp, file, 1)` and `(erp, file, 3)`, each at version 1; either call sent again appends nothing"
);

check!(
    QUARANTINED_BY_HOST_NAMES_ITS_LINE = a_record_the_host_refused_under_a_run_names_its_line,
    "085, extended: a record the host refused with no line under run `r`, under a named delivery, or naming its own delivery, is refused `invalid` (`host_line_missing`) at member `line` and appends nothing, so two rows never share `(erp, r, 0)`"
);

check!(
    QUARANTINED_DELIVERY_NAMES_ITS_LINE = a_quarantining_delivery_names_the_line_of_each_record,
    "085, extended: an ingest asking `quarantine_refused` under a delivery, the call's or a record's own, whose record names no line is refused `invalid` (`quarantine_line_missing`) at member `line`, in the second call of a delivery as in a first, and appends nothing from that call; without `quarantine_refused`, or with the lines, the same records land"
);

check!(
    QUARANTINED_UNNAMED_NEEDS_NO_LINE = an_unnamed_quarantining_call_needs_no_line_in_any_window,
    "085, extended: an ingest asking `quarantine_refused` under no delivery, at a `commit_window` of 1, of three records with no line and the second refused, lands two and quarantines the second, window after window, as the store names the delivery after the first"
);

check!(
    QUARANTINED_BY_RUN_PLACES = a_run_counts_the_places_of_its_rows,
    "085, extended: one call under run `r` of two records with no line, of two deliveries and both refused, lists `(erp, r, 0)` and `(erp, r, 1)`, each at version 1 and its own key"
);

check!(
    QUARANTINED_BY_HOST_CLOSES = a_record_the_host_refused_lives_as_one_the_lake_refused,
    "085, extended: of three records the host refused, one dismissed closes `dismissed` and sent again is a duplicate, one whose key a re-run lands closes `landed`, and one a resubmission names closes `resubmitted`"
);

check!(
    QUARANTINED_BY_HOST_PROTECTED = a_record_the_host_refused_keeps_its_cells_protected,
    "085, extended: an erasable cell of a record the host refused is sealed in the log and the export, and read back by the owner; a sensitive cell is masked to a reader without its field's right and shown with it; neither a refusal of the door nor the request's debug form holds a cell's value",
    given
);

check!(
    QUARANTINED_BY_HOST_GRANTED = only_a_holder_of_ingest_quarantines,
    "085, extended: a principal without `ingest` is refused `not_granted` by `quarantine`, one with it is answered `not_found` for a type it is not shown, and neither appends"
);

check!(
    QUARANTINED_BY_HOST_CAUSE_SHOWN = a_host_cause_is_listed_to_every_reader,
    "085, extended: the cause code of a record the host refused is listed as `cause` to the owner and to a reader shown its refusal's kind alone, with `more`, though not the host's sentence; a record the lake refused lists no `cause`"
);

check!(
    QUARANTINED_HOST_TYPE_CAUSES = a_host_type_that_names_other_causes_is_declared_again,
    "085, extended (lakelands#2404): a host vocabulary that adds a cause to a type the lake holds opens for a reader, before any writer, and for a writer, after which a refusal keeps the cause; one that withdraws a cause, a field added beside it, opens, the row already kept lists its cause and a new refusal under it lists none; one whose cause is not of a cause's form is refused the writer's open",
    given
);

check!(
    QUARANTINED_BY_HOST_CAUSE_DECLARED = a_declared_cause_is_kept_beside_an_erasable_field,
    "085, extended: of a record its host refused that holds an erasable cell, a cause the type names in `refusal_causes` is listed and the host's sentence is not kept; one it does not name reaches neither log, export nor backup, though the type's description says it; two refusals under one id that differ in a named cause are two versions, in unnamed ones one; a cause named later is one new version, once; a cause taken off stays on the rows kept under it and is kept of no new refusal",
    given
);

check!(
    REFUSAL_CAUSES_DECLARED = a_type_names_each_refusal_cause_once_and_of_its_form,
    "085, extended: a type naming a cause not of a refusal's form in `refusal_causes`, or one cause twice, is refused `invalid` (`refusal_cause_form`, `declared_twice`) and declares nothing"
);

/// The host's refusal of `record`, at `line` where given.
fn refused(record: SourceRecord, line: Option<u64>) -> HostRefused {
    HostRefused {
        record: SourceRecord { line, ..record },
        cause: "mapping".into(),
        reason: "column 3 maps to no field".into(),
    }
}

/// Options keyed by `run`, quarantining.
fn run(run: &str) -> IngestOpts {
    IngestOpts {
        run: Some(run.into()),
        quarantine_refused: true,
        ..IngestOpts::default()
    }
}

/// `refused` quarantined by `who` from `erp` under `opts`.
async fn host(
    l: &Lake,
    who: &Principal,
    opts: IngestOpts,
    refused: HostRefused,
) -> Result<lakelands_api::quarantine::Quarantining, Error> {
    l.cat.quarantine(who, &"erp".into(), opts, refused).await
}

/// Whether `q` holds the host's refusal of `refused`.
fn by_host(q: &Quarantined) -> bool {
    matches!(&q.refusal, Error::Refused { reason: Refusal::Declined(said), .. }
    if said.case == Case::RefusedByHost {
        cause: "mapping".into(),
        reason: "column 3 maps to no field".into(),
    })
}

async fn a_record_the_host_refused_is_quarantined(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let got = host(
        &l,
        &l.own,
        run("run-1"),
        refused(inv("h1", json!(5), None), Some(4)),
    )
    .await
    .must("quarantining `h1` the host refused")?;
    ensure!(
        got.id == qid("erp", "run-1", 4) && !got.duplicate,
        "`h1` answered {got:?}"
    );
    let q = row_of(&l, &l.own, got.id).await?;
    ensure!(
        q.as_ref().is_some_and(|q| by_host(q)
            && q.version == 1
            && q.closed.is_none()
            && q.cells.get("amount") == Some(&json!(5))),
        "`h1` lists {q:?}"
    );
    let read = l
        .cat
        .get(&l.own, &"invoice".into(), get_at("h1", None))
        .await;
    ensure!(read.is_err(), "`h1` is not ingested, yet reads {read:?}");
    let plain = host(
        &l,
        &l.own,
        IngestOpts::default(),
        refused(inv("h2", json!(6), None), None),
    )
    .await
    .must("quarantining `h2` with no pair")?;
    let own = plain.id.delivery.as_str();
    ensure!(
        own.starts_with('d') && plain.id.index == 0,
        "`h2` with no pair is keyed {}",
        plain.id
    );
    let head = store.head().await.must("reading the head")?;
    let nobody = source_record("nobody", "n1", json!({"a": 1}));
    let none = host(&l, &l.own, run("run-1"), refused(nobody, Some(5))).await;
    let mut badly = refused(inv("h3", json!(7), None), Some(6));
    badly.cause = "Bad Cause".into();
    let form = host(&l, &l.own, run("run-1"), badly).await;
    let said = |e: &Error| e.case().map(|s| s.case.clone());
    ensure!(
        none.as_ref()
            .is_err_and(|e| matches!(e, Error::Ingested { error, .. }
            if matches!(**error, Error::NotFound { .. })))
            && form
                .as_ref()
                .is_err_and(|e| matches!(said(e), Some(Case::HostRefusalForm { .. }))),
        "a type not declared answered {none:?}, a cause not of its form {form:?}"
    );
    let after = events_after(store.as_ref(), head).await?;
    ensure!(after.is_empty(), "the refused calls appended {after:?}");
    Ok(())
}

async fn a_record_the_host_refused_under_a_run_names_its_line(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let head = store.head().await.must("reading the head")?;
    let delivered = IngestOpts {
        delivery: Some("file".into()),
        ..IngestOpts::default()
    };
    let own = SourceRecord {
        delivery: Some("file".into()),
        ..inv("pc", json!(3), None)
    };
    let asked = [
        ("under a run", run("r"), inv("pa", json!(1), None)),
        ("under a delivery", delivered, inv("pb", json!(2), None)),
        ("naming its delivery", IngestOpts::default(), own),
    ];
    for (what, opts, record) in asked {
        let got = host(&l, &l.own, opts, refused(record, None)).await;
        let at = got.as_ref().err().and_then(|e| {
            let said = e.case()?;
            Some((said.case.clone(), said.at.clone()))
        });
        let line = Place::Member {
            path: "line".into(),
        };
        ensure!(
            at == Some((Case::HostLineMissing, vec![line])),
            "a record with no line {what} answered {got:?}"
        );
    }
    let after = events_after(store.as_ref(), head).await?;
    ensure!(after.is_empty(), "the refused calls appended {after:?}");
    Ok(())
}

async fn a_run_counts_the_places_of_its_rows(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let of_delivery = |key: &str, delivery: &str| SourceRecord {
        delivery: Some(delivery.into()),
        ..inv(key, json!(1), Some("nope"))
    };
    let two = vec![of_delivery("qa", "x"), of_delivery("qb", "y")];
    let got = fed(&l, &l.own, "erp", run("r"), two)
        .await
        .must("the call under run `r`")?;
    ensure!(indexes(&got) == [0, 1], "the call answered {got:?}");
    let want = vec![
        (qid("erp", "r", 0), "qa".to_owned(), 1),
        (qid("erp", "r", 1), "qb".to_owned(), 1),
    ];
    let rows = ids(&l).await?;
    ensure!(rows == want, "the call lists {rows:?}");
    Ok(())
}

/// The version of `id` and whether the host refused it.
async fn version(l: &Lake, id: &QuarantineId) -> Result<Option<(u32, bool)>, Failure> {
    Ok(row_of(l, &l.own, id.clone())
        .await?
        .map(|q| (q.version, by_host(&q))))
}

/// The id, key and version of each invoice `erp` quarantined.
async fn ids(l: &Lake) -> Result<Vec<(QuarantineId, String, u32)>, Failure> {
    let rows = of(l, "erp", "invoice").await?;
    Ok(rows
        .into_iter()
        .map(|q| (q.id, q.key.0, q.version))
        .collect())
}

async fn a_run_and_line_key_either_kind(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let two = |extra: &str| {
        vec![
            SourceRecord {
                line: Some(10),
                ..inv("a0", json!(1), None)
            },
            SourceRecord {
                line: Some(11),
                ..inv("a1", json!(2), Some(extra))
            },
        ]
    };
    let id = qid("erp", "run-1", 11);
    let first = fed(&l, &l.own, "erp", run("run-1"), two("nope"))
        .await
        .must("run-1")?;
    ensure!(indexes(&first) == [1], "run-1 answered {first:?}");
    ensure!(
        version(&l, &id).await? == Some((1, false)),
        "`a1` is not `{id}` at version 1"
    );
    let again = fed(&l, &l.own, "erp", run("run-1"), two("nope"))
        .await
        .must("run-1 again")?;
    ensure!(
        committed(&again) == (0, 2) && indexes(&again).is_empty(),
        "run-1 sent again answered {again:?}"
    );
    let other = fed(&l, &l.own, "erp", run("run-1"), two("zz"))
        .await
        .must("run-1 refused otherwise")?;
    ensure!(
        indexes(&other) == [1],
        "run-1 refused otherwise answered {other:?}"
    );
    ensure!(
        version(&l, &id).await? == Some((2, false)),
        "`{id}` is not at version 2"
    );
    let by = host(
        &l,
        &l.own,
        run("run-1"),
        refused(inv("a1", json!(2), None), Some(11)),
    )
    .await
    .must("the host refusing `a1` at line 11")?;
    ensure!(
        by.id == id && !by.duplicate,
        "the host's refusal answered {by:?}"
    );
    ensure!(
        version(&l, &id).await? == Some((3, true)),
        "`{id}` is not at version 3 by the host"
    );
    let dup = host(
        &l,
        &l.own,
        run("run-1"),
        refused(inv("a1", json!(2), None), Some(11)),
    )
    .await
    .must("the host refusing `a1` again")?;
    ensure!(
        dup.id == id && dup.duplicate,
        "the host's refusal again answered {dup:?}"
    );
    let rows = of(&l, "erp", "invoice").await?;
    ensure!(rows.len() == 1, "one record is quarantined, yet {rows:?}");
    Ok(())
}

async fn one_delivery_in_two_calls_keys_by_line(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let call = |n: u64| {
        let at = |line: u64, extra| SourceRecord {
            line: Some(line),
            ..inv(&format!("c{line}"), json!(line), extra)
        };
        vec![at(2 * n, None), at(2 * n + 1, Some("nope"))]
    };
    for (n, what) in [(0, "the first call"), (1, "the second call")] {
        let got = fed(&l, &l.own, "erp", kept("file"), call(n))
            .await
            .must(what)?;
        ensure!(indexes(&got) == [1], "{what} answered {got:?}");
    }
    let want = vec![
        (qid("erp", "file", 1), "c1".to_owned(), 1),
        (qid("erp", "file", 3), "c3".to_owned(), 1),
    ];
    let rows = ids(&l).await?;
    ensure!(rows == want, "the two calls list {rows:?}");
    let head = store.head().await.must("reading the head")?;
    for (n, what) in [(1, "the second call again"), (0, "the first call again")] {
        let got = fed(&l, &l.own, "erp", kept("file"), call(n))
            .await
            .must(what)?;
        ensure!(committed(&got) == (0, 2), "{what} answered {got:?}");
    }
    let after = events_after(store.as_ref(), head).await?;
    let rows = ids(&l).await?;
    ensure!(
        after.is_empty() && rows == want,
        "sent again, the calls appended {after:?} and list {rows:?}"
    );
    Ok(())
}

async fn a_quarantining_delivery_names_the_line_of_each_record(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let plain = |key: &str| inv(key, json!(1), None);
    let own = SourceRecord {
        delivery: Some("other".into()),
        ..plain("o")
    };
    let asked = [
        ("the call of a delivery", kept("file"), plain("a")),
        ("the second call of a delivery", kept("file"), plain("b")),
        (
            "a record naming its delivery",
            IngestOpts {
                quarantine_refused: true,
                ..IngestOpts::default()
            },
            own,
        ),
    ];
    let first = SourceRecord {
        line: Some(1),
        ..plain("first")
    };
    fed(&l, &l.own, "erp", kept("file"), vec![first])
        .await
        .must("the first call, with its line")?;
    let head = store.head().await.must("reading the head")?;
    for (what, opts, record) in asked {
        let source = SourceId::from("erp");
        let got =
            lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &source, opts, vec![record])
                .await;
        let at = got.as_ref().err().and_then(|e| {
            let said = e.case()?;
            Some((said.case.clone(), said.at.clone()))
        });
        let line = Place::Member {
            path: "line".into(),
        };
        ensure!(
            at == Some((Case::QuarantineLineMissing, vec![line])),
            "a record with no line in {what} answered {got:?}"
        );
    }
    let after = events_after(store.as_ref(), head).await?;
    ensure!(after.is_empty(), "the refused calls appended {after:?}");
    // Without the option the same record lands, as before.
    let unasked = IngestOpts {
        delivery: Some("file".into()),
        ..IngestOpts::default()
    };
    let source = SourceId::from("erp");
    lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &source, unasked, vec![plain("c")])
        .await
        .must("ingesting without the option")?;
    Ok(())
}

async fn an_unnamed_quarantining_call_needs_no_line_in_any_window(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let opts = IngestOpts {
        quarantine_refused: true,
        commit_window: Some(1),
        ..IngestOpts::default()
    };
    let three = vec![
        inv("u1", json!(1), None),
        inv("u2", json!(2), Some("nope")),
        inv("u3", json!(3), None),
    ];
    let source = SourceId::from("erp");
    let got = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &source, opts, three)
        .await
        .must("the unnamed call at a window of 1")?;
    let landed: u32 = got.iter().map(|w| w.records).sum();
    ensure!(
        indexes(&got) == [1] && landed == 2,
        "the unnamed call answered {got:?}"
    );
    Ok(())
}

async fn a_record_the_host_refused_lives_as_one_the_lake_refused(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    for (key, line) in [("k1", 1), ("k2", 2), ("k3", 3)] {
        host(
            &l,
            &l.own,
            run("r"),
            refused(inv(key, json!(line), None), Some(line)),
        )
        .await
        .must(&format!("quarantining `{key}`"))?;
    }
    let (k1, k2, k3) = (qid("erp", "r", 1), qid("erp", "r", 2), qid("erp", "r", 3));
    l.cat
        .dismiss_quarantined(&l.own, &k1)
        .await
        .must("dismissing `k1`")?;
    let dup = host(
        &l,
        &l.own,
        run("r"),
        refused(inv("k1", json!(1), None), Some(1)),
    )
    .await
    .must("the host refusing `k1` again")?;
    let rerun = vec![inv("k2", json!(2), None)];
    fed(&l, &l.own, "erp", IngestOpts::default(), rerun)
        .await
        .must("a re-run landing `k2`")?;
    let resubmits = Some(Resubmits {
        delivery: "r".into(),
        index: 3,
    });
    let mended = vec![SourceRecord {
        resubmits,
        ..inv("k3", json!(3), None)
    }];
    fed(&l, &l.own, "erp", IngestOpts::default(), mended)
        .await
        .must("resubmitting `k3`")?;
    let closes = (
        closed_as(&l, k1).await?,
        closed_as(&l, k2).await?,
        closed_as(&l, k3).await?,
    );
    ensure!(
        dup.duplicate
            && closes
                == (
                    Some(ClosedWhy::Dismissed),
                    Some(ClosedWhy::Landed),
                    Some(ClosedWhy::Resubmitted)
                ),
        "`k1` again answered {dup:?}; the three closed {closes:?}"
    );
    Ok(())
}

async fn a_record_the_host_refused_keeps_its_cells_protected(store: Store, given: Given) -> Held {
    use super::erasable::person;
    let (_keys, store) = reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    l.declare(contact()).await?;
    let head = store.head().await.must("reading the head")?;
    let ada = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    let request = refused(ada, Some(1));
    ensure!(
        !format!("{request:?}").contains("Ada"),
        "the request debugs as {request:?}"
    );
    let apart = IngestOpts {
        sealed_apart: true,
        ..run("r")
    };
    host(&l, &l.own, apart, request)
        .await
        .must("quarantining `p1`")?;
    let events = events_after(store.as_ref(), head).await?;
    let sealed = events.iter().any(|e| {
        matches!(
            &e.body,
            EventBody::RecordQuarantined {
                sealed: Some(_),
                ..
            }
        )
    });
    let plain = events.iter().any(|e| json!(e).to_string().contains("Ada"));
    ensure!(
        sealed && !plain,
        "`p1`'s name must be sealed in the log: {events:?}"
    );
    let dir = given.scratch.join("host-sealed");
    let _ = std::fs::remove_dir_all(&dir);
    lakelands_core::export::write(store.as_ref(), &dir)
        .await
        .must("exporting")?;
    let files = std::fs::read_dir(&dir).doing("the export")?;
    for path in files.flatten().map(|e| e.path()) {
        let bytes = std::fs::read(&path).unwrap_or_default();
        let held = bytes.windows(3).any(|w| w == b"Ada");
        ensure!(!held, "the export's `{}` holds `p1`'s name", path.display());
    }
    let p1 = row_of(&l, &l.own, qid("erp", "r", 1)).await?;
    ensure!(
        p1.as_ref()
            .is_some_and(|q| q.cells.get("name") == Some(&json!("Ada"))),
        "the owner must read `p1`'s name back for a re-run; it lists {p1:?}"
    );
    let cells = json!({"name": "Bo", "email": "b@x", "region": "eu"});
    let c1 = refused(source_record("contact", "c1", cells), Some(2));
    host(&l, &l.own, run("r"), c1)
        .await
        .must("quarantining `c1`")?;
    let reader = |id: &str, fields: Value| {
        let grants = json!({"default": "read", "ingest": true,
            "types": {"contact": {"default": "none", "fields": fields}}});
        holder(store.as_ref(), id, grants)
    };
    let c1 = qid("erp", "r", 2);
    let masked = row_of(
        &l,
        &reader("masks", json!({"name": "read", "region": "read"})),
        c1.clone(),
    )
    .await?
    .map(|q| told(&q));
    let shown = row_of(
        &l,
        &reader(
            "shows",
            json!({"name": "read", "region": "read", "email": "read"}),
        ),
        c1,
    )
    .await?
    .map(|q| told(&q));
    ensure!(
        masked.as_deref() == Some("name region masked=email")
            && shown.as_deref() == Some("email name region masked="),
        "`c1`'s email is listed {masked:?} without the right, {shown:?} with it"
    );
    let nobody = source_record("nobody", "n1", json!({"name": "Ada"}));
    let refusal = host(&l, &l.own, run("r"), refused(nobody, Some(3))).await;
    let said = format!("{refusal:?} {}", json!(refusal.as_ref().err()));
    ensure!(
        refusal.is_err() && !said.contains("Ada"),
        "a refusal of the door holds a cell's value: {said}"
    );
    Ok(())
}

async fn only_a_holder_of_ingest_quarantines(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    // Declared `secret`, so one kept from it is answered as if it were not.
    l.declare(TypeDecl {
        secret: true,
        ..invoice()
    })
    .await?;
    let head = store.head().await.must("reading the head")?;
    let reader = holder(store.as_ref(), "reader", json!({"default": "read"}));
    let blind = holder(
        store.as_ref(),
        "blind",
        json!({"default": "read", "ingest": true, "types": {"invoice": {"default": "none"}}}),
    );
    let none = host(
        &l,
        &reader,
        run("r"),
        refused(inv("x1", json!(1), None), Some(1)),
    )
    .await;
    let hidden = host(
        &l,
        &blind,
        run("r"),
        refused(inv("x2", json!(1), None), Some(2)),
    )
    .await;
    let not_found = |e: &Error| match e {
        Error::Ingested { error, .. } => matches!(**error, Error::NotFound { .. }),
        e => matches!(e, Error::NotFound { .. }),
    };
    ensure!(
        none.as_ref().is_err_and(|e| kind(e) == "not_granted")
            && hidden.as_ref().is_err_and(not_found),
        "without `ingest` the door answered {none:?}; for a type not shown {hidden:?}"
    );
    let listing = listed(&l, &reader, QuarantineFilter::default()).await;
    ensure!(
        listing.is_err(),
        "without `ingest` the listing answered {listing:?}"
    );
    let after = events_after(store.as_ref(), head).await?;
    ensure!(after.is_empty(), "the refused calls appended {after:?}");
    Ok(())
}

async fn a_host_cause_is_listed_to_every_reader(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(invoice()).await?;
    let h1 = refused(inv("h1", json!(5), None), Some(1));
    host(&l, &l.own, run("r"), h1)
        .await
        .must("quarantining `h1` the host refused")?;
    fed(
        &l,
        &l.own,
        "erp",
        kept("d"),
        vec![inv("x1", json!(1), Some("nope"))],
    )
    .await
    .must("quarantining `x1` the lake refused")?;
    let narrowed = holder(
        store.as_ref(),
        "narrowed",
        json!({"default": "read", "ingest": true,
            "types": {"invoice": {"default": "read", "fields": {"note": "none"}}}}),
    );
    let cause = |q: &Option<Quarantined>| q.as_ref().map(|q| q.cause.clone());
    let owned = row_of(&l, &l.own, qid("erp", "r", 1)).await?;
    let shown = row_of(&l, &narrowed, qid("erp", "r", 1)).await?;
    let sentence = shown.as_ref().map(|q| json!(q).to_string());
    ensure!(
        owned.as_ref().is_some_and(by_host)
            && cause(&owned) == Some(Some("mapping".into()))
            && shown.as_ref().is_some_and(|q| q.more && !by_host(q))
            && cause(&shown) == Some(Some("mapping".into()))
            && sentence.is_some_and(|s| !s.contains("column 3")),
        "`h1`'s cause must be listed to the owner, {owned:?}, and, its sentence withheld, \
         to a reader shown its refusal's kind alone, {shown:?}"
    );
    for who in [&l.own, &narrowed] {
        let x1 = row_of(&l, who, qid("erp", "d", 0)).await?;
        ensure!(
            x1.is_some() && cause(&x1) == Some(None),
            "a record the lake refused must list no cause; it lists {x1:?}"
        );
    }
    Ok(())
}

/// `person`, naming `causes`, its description saying [`UNNAMED`].
fn caused(causes: &[&str]) -> TypeDecl {
    TypeDecl {
        refusal_causes: causes.iter().map(|c| (*c).to_owned()).collect(),
        description: Some(UNNAMED.into()),
        ..person()
    }
}

async fn a_host_type_that_names_other_causes_is_declared_again(store: Store, given: Given) -> Held {
    const PERSON: &str = "sys.host_person";
    let keys = Arc::new(Keys::default());
    let seams = |causes: &[&str], more: Option<FieldDecl>| {
        let mut ty = TypeDecl {
            name: PERSON.into(),
            ..caused(causes)
        };
        ty.fields.extend(more);
        Seams {
            vocabulary: hosting(vec![ty]).vocabulary,
            ..with(&keys)
        }
    };
    let send = async |store: &Store, line: u64, cause: &str| {
        let l = Lake::of(store.as_ref());
        let record = source_record(PERSON, "p", json!({"id": "p", "name": "Ada"}));
        let (cause, refused) = (cause.into(), refused(record, Some(line)));
        let sent = host(&l, &l.own, run("r"), HostRefused { cause, ..refused }).await;
        sent.must("quarantining")
    };
    let store = (given.reopen)(store, seams(&["mapping"], None))
        .await
        .doing("opening with the vocabulary's `sys.host_person`")?;
    send(&store, 1, "mapping").await?;
    let lake = store.lake().clone();
    let none: crate::Lines = Box::new(|_, _| (Vec::new(), 0));
    let added = seams(&["mapping", "range"], None);
    let read = (given.continued)(Some(store), lake, none, OpenMode::Read, added.clone()).await;
    let read = read.doing("opening the lake read-only")?.opened;
    let read = read.doing("a reader's open before the writer's, one cause more")?;
    let store = (given.reopen)(read, added).await;
    let store = store.doing("a writer's open whose vocabulary adds `range`")?;
    send(&store, 2, "range").await?;
    let mood = Some(field("mood", StorageKind::Text));
    let store = (given.reopen)(store, seams(&["range"], mood.clone()))
        .await
        .doing("a writer's open that withdraws `mapping` and adds `mood`")?;
    send(&store, 3, "mapping").await?;
    let l = Lake::of(store.as_ref());
    let rows = listed(&l, &l.own, QuarantineFilter::default()).await?;
    let got: Vec<_> = rows.iter().map(|q| q.cause.as_deref()).collect();
    ensure!(got == [Some("mapping"), Some("range"), None], "{got:?}");
    let bad = (given.reopen)(store, seams(&["Range"], mood)).await;
    let want = json!({"code": "refusal_cause_form"});
    refused_like("a cause `Range`", bad.map(drop), &want)
}

/// A cause no type names, which the description of [`caused`] says.
const UNNAMED: &str = "unknown_klaus_4711";

/// How often [`UNNAMED`] stands in the files under `dir`, at any depth.
fn occurrences(dir: &Path) -> Result<usize, Failure> {
    let mut found = 0;
    for entry in std::fs::read_dir(dir).doing("listing a directory")? {
        let path = entry.doing("listing a directory")?.path();
        found += if path.is_dir() {
            occurrences(&path)?
        } else {
            let bytes = inflated(std::fs::read(&path).doing("reading a file")?);
            let word = UNNAMED.as_bytes();
            bytes.windows(word.len()).filter(|w| *w == word).count()
        };
    }
    Ok(found)
}

/// How often [`UNNAMED`] stands in an export and in a backup of `store`.
async fn said_in_copies(store: &Store, scratch: &Path, when: &str) -> Result<[usize; 2], Failure> {
    let mut said = [0; 2];
    for (at, what) in ["export", "backup"].into_iter().enumerate() {
        let dir = scratch.join(format!("causes-{when}-{what}"));
        let _ = std::fs::remove_dir_all(&dir);
        if what == "export" {
            let wrote = lakelands_core::export::write(store.as_ref(), &dir).await;
            wrote.must("exporting")?;
        } else {
            let feed = store.feed();
            let wrote = lakelands_core::export::backup(store.as_ref(), &*feed, &dir).await;
            wrote.must("backing up")?;
        }
        said[at] = occurrences(&dir)?;
    }
    Ok(said)
}

async fn a_declared_cause_is_kept_beside_an_erasable_field(store: Store, given: Given) -> Held {
    let (_keys, store) = reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(caused(&["mapping", "range"])).await?;
    let described = l.describe().await?;
    let shown = described.types.iter().map(|t| &t.lineage.refusal_causes);
    ensure!(
        shown.flatten().eq(["mapping", "range"]),
        "`describe` does not show the causes `person` names"
    );
    let head = store.head().await.must("reading the head")?;
    let before = said_in_copies(&store, &given.scratch, "before").await?;
    let send = async |line: u64, cause: &str| {
        let record = source_record(
            "person",
            &format!("p{line}"),
            json!({"id": "p", "name": "Ada"}),
        );
        let mut refused = refused(record, Some(line));
        refused.cause = cause.into();
        host(&l, &l.own, run("r"), refused)
            .await
            .must(&format!("quarantining `p{line}` under {cause}"))
    };
    // The cause listed, the version, and whether the sentence is shown.
    let row = async |line: u64| {
        let q = row_of(&l, &l.own, qid("erp", "r", line)).await?;
        let q = q.ok_or_else(|| Failure::new(format!("line {line} is not listed")))?;
        let sentence = json!(q.refusal).to_string().contains("column 3");
        Ok::<_, Failure>((q.cause, q.version, sentence))
    };
    let named = |cause: &str, version| (Some(cause.to_owned()), version, false);

    ensure!(
        !send(1, "mapping").await?.duplicate,
        "the first was a duplicate"
    );
    let first = row(1).await?;
    ensure!(
        first == named("mapping", 1),
        "a named cause lists {first:?}"
    );
    ensure!(
        send(1, "mapping").await?.duplicate,
        "sent again it appended"
    );
    ensure!(!send(1, "range").await?.duplicate, "another named cause");
    let second = row(1).await?;
    ensure!(
        second == named("range", 2),
        "another named cause lists {second:?}"
    );

    send(2, UNNAMED).await?;
    let other = send(2, "unknown_other").await?;
    let unnamed = row(2).await?;
    ensure!(
        other.duplicate && unnamed == (None, 1, false),
        "two causes no type names are one version with no cause: {other:?}, {unnamed:?}"
    );
    for e in events_after(store.as_ref(), head).await? {
        ensure!(
            plain_outside_box(&e, &[UNNAMED, "unknown_other", "column 3"]),
            "the log holds a cause not named or the sentence: {e:?}"
        );
    }
    let after = said_in_copies(&store, &given.scratch, "after").await?;
    ensure!(
        after == before && before.iter().all(|n| *n > 0),
        "the export and backup said the unnamed cause {before:?} times, then {after:?}"
    );

    l.declare(caused(&["mapping", UNNAMED])).await?;
    let once = send(2, UNNAMED).await?;
    let again = send(2, UNNAMED).await?;
    let learned = row(2).await?;
    ensure!(
        !once.duplicate && again.duplicate && learned == named(UNNAMED, 2),
        "a cause named later is one new version: {once:?}, {again:?}, {learned:?}"
    );

    let kept = row(1).await?;
    ensure!(
        kept == named("range", 2),
        "a cause taken off stays on its row; it lists {kept:?}"
    );
    send(3, "range").await?;
    let new = row(3).await?;
    ensure!(
        new == (None, 1, false),
        "a cause taken off is kept of {new:?}"
    );
    Ok(())
}

async fn a_type_names_each_refusal_cause_once_and_of_its_form(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let head = store.head().await.must("reading the head")?;
    let long = "a".repeat(65);
    for (causes, code) in [
        (vec!["Mapping"], "refusal_cause_form"),
        (vec!["a b"], "refusal_cause_form"),
        (vec![""], "refusal_cause_form"),
        (vec![long.as_str()], "refusal_cause_form"),
        (vec!["range", "range"], "declared_twice"),
    ] {
        let got = l.try_declare(caused(&causes)).await;
        ensure!(
            got.as_ref().is_err_and(|e| {
                let said = json!(e).to_string();
                kind(e) == "invalid" && said.contains(code) && said.contains("refusal_cause")
            }),
            "naming {causes:?} must be refused `invalid` ({code}); it answered {got:?}"
        );
    }
    let after = events_after(store.as_ref(), head).await?;
    ensure!(
        after.is_empty(),
        "the refused declarations appended {after:?}"
    );
    l.declare(caused(&[&long[1..], "a_1"])).await?;
    Ok(())
}
