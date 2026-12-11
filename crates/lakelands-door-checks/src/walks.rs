//! The slice walks: one behaviour of the contract followed from the store
//! to every door, as a ledger would meet it.
//!
//! Each walk is a door check, so it runs on the store over memory and
//! SQLite and, through the client, over the network door: `checks`
//! lists them in `door_checks!`.

use std::sync::Arc;

use lakelands_api::error::{Case, Error, Refusal};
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
