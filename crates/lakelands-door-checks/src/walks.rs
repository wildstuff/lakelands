//! The slice walks: one behaviour of the contract followed from the store
//! to every door, as a ledger would meet it.
//!
//! Each walk is a door check, so it runs on the store over memory and
//! SQLite and, through the client, over the network door: `checks`
//! lists them in `door_checks!`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use lakelands_api::error::{Case, Error, Refusal, Said};
use lakelands_api::expr::Condition;
use lakelands_api::id::{SourceId, Version};
use lakelands_api::ontology::{
    AtIngest, Authority, ConstraintDecl, FieldDecl, FieldType, StorageKind, TypeDecl,
};
use lakelands_api::record::SourceRecord;
use lakelands_api::write::{Declaration, WriteOpts};
use lakelands_api::{IngestOpts, LakeStore};
use serde_json::json;

use crate::checks::{Fixture, get, key, patch, refusal, setup, text, ty};

/// The ledger: an `entry`, and its `leg`s, which sum to zero and are two
/// at least. The `entry` is written once by its source.
pub async fn ledger(store: Arc<dyn LakeStore>, with_legs: bool) -> Fixture {
    let f = setup(store).await;
    let entry = TypeDecl {
        name: "entry".into(),
        fields: vec![FieldDecl {
            authority: match with_legs {
                true => Authority::Authored,
                false => Authority::Source,
            },
            ..text("memo")
        }],
        insert_only: true,
        head_only: false,
        ..plain()
    };
    let leg = TypeDecl {
        name: "leg".into(),
        fields: vec![
            FieldDecl {
                ty: FieldType {
                    target: Some("entry".into()),
                    ..FieldType::kind(StorageKind::Reference)
                },
                ..text("entry")
            },
            FieldDecl {
                ty: FieldType::kind(StorageKind::Decimal),
                ..text("amount")
            },
        ],
        constraints: vec![ConstraintDecl {
            name: "balanced".into(),
            holds: Condition::from("sum(amount) = 0 and count() >= 2"),
            description: None,
            at_ingest: AtIngest::Refuse,
            over: Some("entry".into()),
            each: None,
        }],
        ..plain()
    };
    let declared = if with_legs {
        vec![entry, leg]
    } else {
        vec![entry]
    };
    for d in declared {
        f.catalog
            .declare(&f.cast.owner, Declaration::Type(d))
            .await
            .expect("the owner declares the ledger");
    }
    f
}

/// A type with nothing declared yet.
fn plain() -> TypeDecl {
    TypeDecl {
        constraints: Default::default(),
        annotations: Default::default(),
        insert_only: false,
        refusal_causes: Vec::new(),
        head_only: false,
        secret: false,
        retired_by: Default::default(),
        name: "plain".into(),
        key: Vec::new(),
        fields: Vec::new(),
        relations: Vec::new(),
        view: None,
        valid_from: None,
        valid_to: None,
        field_meta: true,
        language: None,
        description: None,
        label: None,
        unique: Vec::new(),
    }
}

fn source_record(ty_name: &str, k: &str, fields: &[(&str, serde_json::Value)]) -> SourceRecord {
    SourceRecord {
        source: None,
        upstream: None,
        ty: ty(ty_name),
        key: key(k),
        fields: patch(fields),
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: None,
        by: None,
    }
}

/// Legs that do not sum to zero are refused `set_rule_broken`, naming the
/// constraint, the type and the parent entry.
pub async fn legs_that_do_not_sum_to_zero_are_refused_naming_the_parent(store: Arc<dyn LakeStore>) {
    let f = ledger(store, true).await;
    let owner = &f.cast.owner;
    f.catalog
        .upsert(
            owner,
            &ty("entry"),
            &key("E-1"),
            patch(&[("memo", json!("rent"))]),
            WriteOpts::default(),
        )
        .await
        .unwrap();
    let e = f
        .catalog
        .upsert(
            owner,
            &ty("leg"),
            &key("L-1"),
            patch(&[("entry", json!("E-1")), ("amount", json!("5.00"))]),
            WriteOpts::default(),
        )
        .await
        .expect_err("one leg of five does not balance");
    let Refusal::Constraint(said) = refusal(&e).1 else {
        panic!("expected a constraint refusal, got {e:?}");
    };
    match &said.case {
        Case::SetRuleBroken {
            constraint,
            ty: of,
            parent,
            ..
        } => {
            assert_eq!(constraint.as_str(), "balanced");
            assert_eq!(of.as_str(), "leg");
            assert_eq!((parent.ty.as_str(), parent.key.as_str()), ("entry", "E-1"));
        }
        other => panic!("expected set_rule_broken, got {other:?}"),
    }
}

/// An ingest answers a stale `expected_version` as a conflict naming the
/// record, and a whole-record ingest of an insert-only type answers per
/// record appended or already held.
pub async fn an_ingest_answers_a_stale_version_and_what_it_held(store: Arc<dyn LakeStore>) {
    let f = ledger(store, false).await;
    let importer = &f.cast.importer;
    let bank = SourceId::from("bank");
    let amount = |v: &str| [("amount", json!(v))];
    lakelands_api::ingest_all(
        f.catalog.as_ref(),
        importer,
        &bank,
        vec![source_record("invoice", "INV-W1", &amount("1.00"))],
    )
    .await
    .unwrap();
    let stale = SourceRecord {
        expected_version: Some(Version(99)),
        ..source_record("invoice", "INV-W1", &amount("2.00"))
    };
    let e = lakelands_api::ingest_all(f.catalog.as_ref(), importer, &bank, vec![stale])
        .await
        .expect_err("a stale version is a conflict");
    match &e {
        Error::Ingested { record, error, .. } => {
            assert!(record.to_string().contains("INV-W1"), "{e:?}");
            assert!(
                matches!(
                    **error,
                    Error::Conflict {
                        expected: Version(99),
                        ..
                    }
                ),
                "{e:?}"
            );
        }
        other => panic!("expected the conflict of a record, got {other:?}"),
    }

    let opts = IngestOpts {
        whole_records: true,
        ..Default::default()
    };
    let entry = |k: &str| source_record("entry", k, &[("memo", json!("rent"))]);
    let first = lakelands_api::ingest_all_with(
        f.catalog.as_ref(),
        importer,
        &bank,
        opts.clone(),
        vec![entry("E-1")],
    )
    .await
    .unwrap();
    assert_eq!(first.iter().map(|w| w.records).sum::<u32>(), 1, "{first:?}");
    let again = lakelands_api::ingest_all_with(
        f.catalog.as_ref(),
        importer,
        &bank,
        opts,
        vec![entry("E-1"), entry("E-2")],
    )
    .await
    .unwrap();
    let held: Vec<u64> = again.iter().flat_map(|w| w.held.clone()).collect();
    let landed: u32 = again.iter().map(|w| w.records).sum();
    assert_eq!((held, landed), (vec![0], 1), "{again:?}");
}

/// An ingest with `all_or_nothing` whose last line is refused writes no
/// line of the call, read back from the lake. The call holds more good
/// lines than one commit window, so the same call without the flag lands
/// its first window: the flag is what kept it out.
pub async fn an_all_or_nothing_ingest_with_a_refused_line_writes_none_of_it(
    store: Arc<dyn LakeStore>,
) {
    let f = setup(store).await;
    let importer = &f.cast.importer;
    let bank = SourceId::from("bank");
    let call = |opts: IngestOpts, prefix: &str| {
        let events = lakelands_api::location::Limits::default().commit_window_events as usize;
        let mut lines: Vec<_> = (0..=events)
            .map(|i| {
                let key = format!("{prefix}-{i}");
                source_record("invoice", &key, &[("amount", json!("1.00"))])
            })
            .collect();
        lines.push(source_record(
            "invoice",
            "INV-BAD",
            &[("amount", json!("2.00")), ("status", json!("x"))],
        ));
        let lines = crate::stream::of(lines);
        let cat = f.catalog.clone();
        let (who, bank) = (importer.clone(), bank.clone());
        async move {
            let mut commits = cat.ingest_with(&who, &bank, opts, lines).await?;
            while let Some(window) = crate::stream::next(&mut commits).await {
                window?;
            }
            Ok::<(), Error>(())
        }
    };
    let held = |k: &'static str| {
        let (cat, who) = (f.catalog.clone(), f.cast.owner.clone());
        async move { cat.get(&who, &ty("invoice"), get(k)).await.is_ok() }
    };
    let head = f.store.head().await.unwrap();
    let whole = IngestOpts {
        all_or_nothing: true,
        ..Default::default()
    };
    call(whole, "AON")
        .await
        .expect_err("the refused line refuses the call");
    assert_eq!(f.store.head().await.unwrap(), head, "nothing was written");
    assert!(!held("AON-0").await, "the first line is not held");

    call(IngestOpts::default(), "PART")
        .await
        .expect_err("the refused line ends the call");
    assert!(
        held("PART-0").await,
        "without the flag the first window lands"
    );
}

/// A source that faults after two lines ends its call with an error, at
/// every door: a held window is abandoned, so a commit of it is refused
/// and nothing is written; an `all_or_nothing` call writes none of its
/// lines; any other call lands the two before the fault.
pub async fn a_source_that_faults_ends_its_call_and_a_whole_one_writes_nothing(
    store: Arc<dyn LakeStore>,
) {
    use lakelands_api::error::Situation;
    use lakelands_api::write::{IngestWindow, WindowEnd, WindowId};
    let f = setup(store).await;
    let (importer, bank) = (&f.cast.importer, SourceId::from("bank"));
    let line = |k: &str| source_record("invoice", k, &[("amount", json!("1.00"))]);
    let faulted = |opts: IngestOpts, prefix: &str| {
        let fault = Error::unavailable(Situation::Busy {
            lake: "faulty".into(),
        });
        let lines = vec![line(&format!("{prefix}-1")), line(&format!("{prefix}-2"))];
        let lines = crate::stream::faulting(lines, fault);
        let cat = f.catalog.clone();
        let (who, bank) = (importer.clone(), bank.clone());
        async move {
            let mut commits = cat.ingest_with(&who, &bank, opts, lines).await?;
            while let Some(window) = crate::stream::next(&mut commits).await {
                window?;
            }
            Ok::<(), Error>(())
        }
    };
    let window = |end: WindowEnd| IngestOpts {
        window: Some(IngestWindow {
            id: WindowId("w".into()),
            end,
        }),
        ..Default::default()
    };
    let held = |k: &'static str| {
        let (cat, who) = (f.catalog.clone(), f.cast.owner.clone());
        async move { cat.get(&who, &ty("invoice"), get(k)).await.is_ok() }
    };
    // A door's call may answer before the store has done with the cut.
    let grace = || tokio::time::sleep(std::time::Duration::from_millis(500));
    let head = f.store.head().await.unwrap();
    let commit = || {
        let (cat, who, bank) = (f.catalog.clone(), importer.clone(), bank.clone());
        let opts = window(WindowEnd::Commit);
        async move { lakelands_api::ingest_all_with(cat.as_ref(), &who, &bank, opts, vec![]).await }
    };

    faulted(window(WindowEnd::Open), "WO")
        .await
        .expect_err("the fault ends the open");
    grace().await;
    commit().await.expect_err("the window is gone");
    let opened = vec![line("WH-0")];
    let cat = f.catalog.as_ref();
    lakelands_api::ingest_all_with(cat, importer, &bank, window(WindowEnd::Open), opened)
        .await
        .unwrap();
    faulted(window(WindowEnd::Hold), "WH")
        .await
        .expect_err("the fault ends the hold");
    grace().await;
    commit().await.expect_err("the window is gone");
    let whole = IngestOpts {
        all_or_nothing: true,
        ..Default::default()
    };
    faulted(whole, "AON")
        .await
        .expect_err("the fault refuses the call");
    grace().await;
    assert_eq!(f.store.head().await.unwrap(), head, "nothing was written");
    for k in ["WO-1", "WH-0", "WH-1", "AON-1", "AON-2"] {
        assert!(!held(k).await, "{k} is not written");
    }

    faulted(IngestOpts::default(), "PART")
        .await
        .expect_err("the fault ends the call");
    grace().await;
    assert!(held("PART-1").await && held("PART-2").await, "the two land");
}

/// A held window lands whole on its commit: staged by an `open` and a
/// `hold`, none of its records is readable, and the `commit` writes them
/// all as one write, one head. A window that is abandoned leaves nothing.
pub async fn a_held_window_lands_whole_on_its_commit(store: Arc<dyn LakeStore>) {
    use lakelands_api::write::{IngestWindow, WindowEnd, WindowId};
    let f = setup(store).await;
    let importer = &f.cast.importer;
    let bank = SourceId::from("bank");
    let line = |k: &str| source_record("invoice", k, &[("amount", json!("1.00"))]);
    let call = |id: &str, end: WindowEnd, keys: &[&str]| {
        let opts = IngestOpts {
            window: Some(IngestWindow {
                id: WindowId(id.into()),
                end,
            }),
            ..Default::default()
        };
        let lines: Vec<_> = keys.iter().map(|k| line(k)).collect();
        let cat = f.catalog.clone();
        let (who, bank) = (importer.clone(), bank.clone());
        async move { lakelands_api::ingest_all_with(cat.as_ref(), &who, &bank, opts, lines).await }
    };
    let held = |k: &'static str| {
        let (cat, who) = (f.catalog.clone(), f.cast.owner.clone());
        async move { cat.get(&who, &ty("invoice"), get(k)).await.is_ok() }
    };
    let head = f.store.head().await.unwrap();

    let staged = call("w", WindowEnd::Open, &["WIN-1", "WIN-2"])
        .await
        .unwrap();
    assert!(staged.is_empty(), "an open answers no commit: {staged:?}");
    let staged = call("w", WindowEnd::Hold, &["WIN-3"]).await.unwrap();
    assert!(staged.is_empty(), "a hold answers no commit: {staged:?}");
    let staged = call("w", WindowEnd::Hold, &["WIN-4"]).await.unwrap();
    assert!(staged.is_empty(), "a hold answers no commit: {staged:?}");
    assert_eq!(f.store.head().await.unwrap(), head, "nothing is written");
    for k in ["WIN-1", "WIN-2", "WIN-3", "WIN-4", "WIN-5"] {
        assert!(!held(k).await, "{k} is readable before the commit");
    }

    let done = call("w", WindowEnd::Commit, &["WIN-5"]).await.unwrap();
    assert_eq!(done.iter().map(|w| w.records).sum::<u32>(), 5, "{done:?}");
    for k in ["WIN-1", "WIN-2", "WIN-3", "WIN-4", "WIN-5"] {
        assert!(held(k).await, "{k} is readable after the commit");
    }
    let landed = f.store.head().await.unwrap();
    assert_ne!(landed, head, "the commit wrote");

    call("v", WindowEnd::Open, &["ABN-1"]).await.unwrap();
    call("v", WindowEnd::Hold, &["ABN-2"]).await.unwrap();
    let none = call("v", WindowEnd::Abandon, &[]).await.unwrap();
    assert!(none.is_empty(), "an abandon answers nothing: {none:?}");
    assert_eq!(f.store.head().await.unwrap(), landed, "nothing is written");
    assert!(!held("ABN-1").await && !held("ABN-2").await);
    call("v", WindowEnd::Commit, &[])
        .await
        .expect_err("an abandoned window is gone");
}

/// An ingest with `quarantine_refused` and `conflicts_refuse_whole`, one
/// line of which carries a stale version among good ones, is refused
/// whole naming the conflict, and none of its lines is written or
/// quarantined. Without the flag the good lines land.
pub async fn a_conflict_refuses_a_quarantining_ingest_whole(store: Arc<dyn LakeStore>) {
    let f = setup(store).await;
    let importer = &f.cast.importer;
    let bank = SourceId::from("bank");
    let amount = [("amount", json!("1.00"))];
    lakelands_api::ingest_all(
        f.catalog.as_ref(),
        importer,
        &bank,
        vec![source_record("invoice", "CNF-0", &amount)],
    )
    .await
    .unwrap();
    let lines = |prefix: &str| {
        vec![
            source_record("invoice", &format!("{prefix}-1"), &amount),
            SourceRecord {
                expected_version: Some(Version(99)),
                ..source_record("invoice", "CNF-0", &[("amount", json!("2.00"))])
            },
            source_record("invoice", &format!("{prefix}-2"), &amount),
        ]
    };
    let held = |k: &'static str| {
        let (cat, who) = (f.catalog.clone(), f.cast.owner.clone());
        async move { cat.get(&who, &ty("invoice"), get(k)).await.is_ok() }
    };
    let head = f.store.head().await.unwrap();
    let whole = IngestOpts {
        quarantine_refused: true,
        conflicts_refuse_whole: true,
        ..Default::default()
    };
    let e =
        lakelands_api::ingest_all_with(f.catalog.as_ref(), importer, &bank, whole, lines("WHL"))
            .await
            .expect_err("the conflict refuses the call");
    match &e {
        Error::Ingested { record, error, .. } => {
            assert!(record.to_string().contains("CNF-0"), "{e:?}");
            assert!(
                matches!(
                    **error,
                    Error::Conflict {
                        expected: Version(99),
                        ..
                    }
                ),
                "{e:?}"
            );
        }
        other => panic!("expected the conflict of a record, got {other:?}"),
    }
    assert_eq!(f.store.head().await.unwrap(), head, "nothing was written");
    assert!(!held("WHL-1").await && !held("WHL-2").await);

    let quarantining = IngestOpts {
        quarantine_refused: true,
        ..Default::default()
    };
    lakelands_api::ingest_all_with(
        f.catalog.as_ref(),
        importer,
        &bank,
        quarantining,
        lines("QUA"),
    )
    .await
    .expect("without the flag the conflict is quarantined");
    assert!(
        held("QUA-1").await && held("QUA-2").await,
        "the good lines landed"
    );
}

/// The set-rule flag an older server does not know.
pub const SET_RULE_FLAG: &str = "all_or_nothing";

/// What a wrapper in front of a real server has seen of the ingest route.
#[derive(Debug, Default)]
pub struct Heard {
    /// Requests to the ingest route that reached the wrapper.
    pub ingests: AtomicUsize,
    /// Of those, the ones carrying [`SET_RULE_FLAG`], which it refused.
    pub flagged: AtomicUsize,
}

/// A lake reached through a wrapper that plays a server older than the
/// set-rule flags: the wrapper refuses [`SET_RULE_FLAG`] with
/// [`older_refusal`] and passes every other request to the real server
/// unchanged. A door's tests build one over each lake kind they run.
pub struct OlderServer {
    /// The lake as the door sees it, through the wrapper.
    pub lake: Arc<dyn LakeStore>,
    /// What the wrapper has seen.
    pub heard: Arc<Heard>,
}

/// Whether a request line is one an older server refuses: an ingest
/// carrying the set-rule flag.
pub fn older_refuses(request_line: &str) -> bool {
    let target = request_line.split_whitespace().nth(1).unwrap_or_default();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    path.contains("/ingest/")
        && query
            .split('&')
            .any(|p| p.split('=').next() == Some(SET_RULE_FLAG))
}

/// Whether a request line is a call of the ingest route.
pub fn is_ingest(request_line: &str) -> bool {
    let target = request_line.split_whitespace().nth(1).unwrap_or_default();
    target
        .split('?')
        .next()
        .is_some_and(|p| p.contains("/ingest/"))
}

/// The refusal an older server gives the flag: `no_parameter`, as the
/// error and as the body it answers with (status 400).
pub fn older_refusal() -> (Error, String) {
    let case = Case::NoParameter {
        route: "ingest".into(),
        parameter: SET_RULE_FLAG.into(),
        takes: None,
    };
    let refused = Error::invalid(Said::from(case));
    let mut body = serde_json::to_value(&refused).expect("an error is JSON");
    body["what"] = json!("a sentence");
    body["todo"] = json!("another");
    (refused, body.to_string())
}

/// A client whose server is older than the set-rule flags gives its
/// caller the server's `no_parameter` and sends the call once: it does
/// not ask again without the flag, which would write the call as the
/// caller did not ask. Everything the wrapper does not refuse reaches
/// the real server unchanged: the same call without the flag lands.
pub async fn an_older_server_refusing_a_set_rule_flag_is_not_asked_again_without_it(
    older: OlderServer,
) {
    let f = setup(older.lake).await;
    let importer = &f.cast.importer;
    let bank = SourceId::from("bank");
    let line = || source_record("invoice", "INV-OLD", &[("amount", json!("1.00"))]);
    let (refused, _) = older_refusal();
    let head = f.store.head().await.unwrap();

    let whole = IngestOpts {
        all_or_nothing: true,
        ..Default::default()
    };
    let got =
        lakelands_api::ingest_all_with(f.catalog.as_ref(), importer, &bank, whole, vec![line()])
            .await;
    assert_eq!(got.unwrap_err(), refused);
    // The call has returned, so a second request would be counted.
    assert_eq!(
        older.heard.flagged.load(Ordering::SeqCst),
        1,
        "the flag did not reach the wire once"
    );
    assert_eq!(
        older.heard.ingests.load(Ordering::SeqCst),
        1,
        "the call was sent again"
    );
    assert_eq!(f.store.head().await.unwrap(), head, "nothing was written");

    lakelands_api::ingest_all_with(
        f.catalog.as_ref(),
        importer,
        &bank,
        IngestOpts::default(),
        vec![line()],
    )
    .await
    .expect("a call without the flag passes through");
    assert!(
        f.catalog
            .get(&f.cast.owner, &ty("invoice"), get("INV-OLD"))
            .await
            .is_ok(),
        "the passed call landed"
    );
    assert_eq!(older.heard.flagged.load(Ordering::SeqCst), 1);
}
