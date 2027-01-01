//! A writer's open declares each system type the lake does not hold yet
//! (`docs/seams.md`, `SystemVocabulary`): it appends its lease and the
//! declaration, and nothing else. So a lake gains a system type a later
//! build adds, the next time a writer opens it.
//!
//! The contract cannot make a lake that lacks one, since every lake the
//! store creates declares them all at once, so the test writes one
//! through the engine seam with `lake_created`, the lease and
//! `sys.setting` alone, and `sys.aging_rule` is the type it gains. It
//! runs on the memory engine, the store's one engine among its test
//! dependencies.

use std::sync::Arc;

use lakelands_api::engine::{EngineOpener, OpenMode};
use lakelands_api::event::{Digest, EventBody, LOG_FORMAT_VERSION};
use lakelands_api::ontology::{StorageKind, TypeDecl};
use lakelands_api::seam::{AGING_RULE_TYPE, SETTING_TYPE, Seams, aging_rule_type, setting_type};
use lakelands_api::write::Declaration;
use lakelands_api::{
    LakeStore, Location, Position, ReadAt, RecordKey, Timestamp, TypeName, Version, WriteContext,
};
use lakelands_conformance::fixture::{field, type_decl};
use lakelands_engine_mem::MemoryOpener;
use lakelands_store::log::{Draft, seal};

/// When the older writer wrote.
const THEN: Timestamp = Timestamp(1_790_000_000_000_000);

fn declared(t: TypeDecl) -> Draft {
    let hash = lakelands_core::shape::schema_hash(&t).expect("a schema hash");
    Draft::system(
        THEN,
        EventBody::Declared {
            declaration: Declaration::Type(t),
            schema_hash: Some(hash),
            version: 1,
            with_the_set: false,
        },
    )
}

fn upserted(ty: &str, key: &str, patch: serde_json::Value) -> Draft {
    let patch = serde_json::from_value(patch).expect("a patch");
    Draft::system(
        THEN,
        EventBody::RecordUpserted {
            ty: TypeName::from(ty),
            key: RecordKey::from(key),
            version: Version(1),
            patch,
            made: true,
        },
    )
}

/// Writes `lake` through the engine seam as an older writer left it, its
/// creation and that writer's lease followed by `held`, then opens it for
/// writing.
async fn opened_after_an_older_writer(lake: &str, held: Vec<Draft>) -> Arc<dyn LakeStore> {
    let opener = MemoryOpener::new();
    let location = Location::memory(lake);
    {
        let engine = opener
            .open(&location, OpenMode::Create)
            .expect("the engine creates the lake");
        let lease = engine.take_lease("an older writer").expect("the lease");
        let mut drafts = vec![
            Draft::system(
                THEN,
                EventBody::LakeCreated {
                    format: LOG_FORMAT_VERSION,
                },
            ),
            Draft::system(
                THEN,
                EventBody::LeaseTaken {
                    fence: lease.fence,
                    holder: lease.holder.clone(),
                },
            ),
        ];
        drafts.extend(held);
        let mut prev = Digest::zero();
        let mut stored = Vec::new();
        for (i, d) in drafts.into_iter().enumerate() {
            let fence = if i == 0 { 0 } else { lease.fence };
            let (event, canon) = seal(&location.lake, Position(i as u64), &prev, fence, d);
            prev = event.hash.clone();
            stored.push(canon);
        }
        engine
            .append(&lease, &stored)
            .expect("the older lake's log");
        engine
            .release_lease(&lease)
            .expect("the older writer lets go");
    }
    lakelands_store::open(
        location,
        Seams {
            engines: vec![Arc::new(opener)],
            ..Seams::default()
        },
        OpenMode::Write,
    )
    .await
    .expect("the store opens the older lake for writing")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lake_that_lacks_a_system_type_gains_it_on_its_next_open_for_writing() {
    let lake = "made-before-aging";
    // The lake as the store made it before `sys.aging_rule` existed.
    let store = opened_after_an_older_writer(lake, vec![declared(setting_type())]).await;
    let owner = lakelands_conformance::fixture::owner_of(lake);
    let described = store
        .catalog(WriteContext::default())
        .describe(&owner, ReadAt::default())
        .await
        .expect("describing the lake")
        .data;
    let names: Vec<&str> = described.types.iter().map(|t| t.name.as_str()).collect();
    assert!(
        names.contains(&AGING_RULE_TYPE) && names.contains(&SETTING_TYPE),
        "a writer's open declares `{AGING_RULE_TYPE}` in a lake made before it; the lake \
         holds {names:?}"
    );

    // One append after the older log: this writer's lease and the type.
    let log = store
        .feed()
        .poll(
            &lakelands_api::Principal::store(store.lake()),
            Position(3),
            &Default::default(),
            100,
        )
        .await
        .expect("reading the log after the older lake's three events")
        .events;
    let kinds: Vec<&str> = log.iter().map(|e| e.body.kind()).collect();
    assert_eq!(
        kinds,
        ["lease_taken", "declared"],
        "the open appends its lease and the type's declaration, and nothing else"
    );
    assert!(
        matches!(&log[1].body, EventBody::Declared { declaration: Declaration::Type(t), .. }
            if t.name.as_str() == AGING_RULE_TYPE),
        "the declaration is `{AGING_RULE_TYPE}`: {:?}",
        log[1].body
    );
}

/// A lake whose `sys.setting` was declared before it had a `group`: a
/// writer's open declares it again, one version on, and stamps the
/// settings the lake holds in the same append, `store` on a store's
/// setting and none on a host's key (063, extended).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_writer_s_open_gives_older_settings_their_group() {
    let mut setting = setting_type();
    setting.fields.retain(|f| f.name.as_str() != "group");
    let held = |key: &str, value: serde_json::Value| {
        upserted(
            SETTING_TYPE,
            key,
            serde_json::json!({"key": key, "value": value}),
        )
    };
    let store = opened_after_an_older_writer(
        "made-before-groups",
        vec![
            declared(setting),
            declared(aging_rule_type()),
            held("view_kept.v", serde_json::json!(true)),
            held("misc", serde_json::json!(1)),
        ],
    )
    .await;
    let log = store
        .feed()
        .poll(
            &lakelands_api::Principal::store(store.lake()),
            Position(6),
            &Default::default(),
            100,
        )
        .await
        .expect("reading the log after the older lake's six events")
        .events;
    let said: Vec<String> = (log.iter())
        .map(|e| match &e.body {
            EventBody::Declared {
                declaration: Declaration::Type(t),
                version,
                ..
            } => format!("declared {} {version}", t.name),
            EventBody::RecordUpserted {
                key,
                version,
                patch,
                ..
            } => format!("upserted {key} {} {:?}", version.0, patch.get("group")),
            other => other.kind().to_owned(),
        })
        .collect();
    assert_eq!(
        said,
        [
            "lease_taken".to_owned(),
            format!("declared {SETTING_TYPE} 2"),
            "upserted view_kept.v 2 Some(String(\"store\"))".to_owned(),
        ],
        "the open declares `{SETTING_TYPE}` again at version 2 and stamps the store's \
         setting `store`; the host's key holds no group"
    );
}

/// A lake holding an aging rule written before a rule's condition was
/// held to read no setting kept for a type or a source: its run skips
/// the rule, naming that reason in its report, and moves nothing (063,
/// extended). No door writes such a rule now, so the test writes it
/// through the engine seam.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_rule_reading_a_kept_setting_is_skipped_at_its_run() {
    let rule = serde_json::json!({"name": "r", "on": "bare", "field": "m", "from": "a",
        "to": "b", "when": "setting('sort_index.bare') is not null"});
    let store = opened_after_an_older_writer(
        "made-before-kept-settings",
        vec![
            declared(setting_type()),
            declared(aging_rule_type()),
            declared(type_decl("bare", vec![field("m", StorageKind::Text)])),
            upserted("bare", "o", serde_json::json!({"m": "a"})),
            upserted(AGING_RULE_TYPE, "r", rule),
        ],
    )
    .await;
    let today = Timestamp::from_date(2026, 3, 1).expect("a date");
    let report = store.age(today).await.expect("aging the lake");
    let skipped = report.rules.iter().find(|r| r.rule == "r");
    assert!(
        report.transitions == 0
            && skipped.is_some_and(|r| r.skipped.as_ref().is_some_and(|s| s
                .contains("the setting `sort_index.bare`, which is kept for one type or source"))),
        "the rule reading `sort_index.bare` is skipped with its reason: {report:?}"
    );
}
