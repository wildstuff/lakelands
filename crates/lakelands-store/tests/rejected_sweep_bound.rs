//! A rejected `compute_sweep` over a type with TWO fields computed by the
//! same function records the rejection once per call and then stops
//! (lakelands#2219). The shape is the liquidity example's
//! `fx_valuation` (7 fields of `fx_exposure_valuation`) and
//! `settlement_estimate` (5 fields of `settlement_delay_forecast`).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use lakelands_api::engine::OpenMode;
use lakelands_api::event::EventBody;
use lakelands_api::seam::{FunctionBacking, FunctionCall, Seams};
use lakelands_api::write::{Declaration, ProposalFilter, ProposalState, ProposedWrite};
use lakelands_api::{LakeStore, Location, Result, Value, WriteContext};
use lakelands_engine_mem::MemoryOpener;
use serde_json::json;

/// Echoes `code`; the test never needs it to be reached after the sweep.
struct Echo;

#[async_trait]
impl FunctionBacking for Echo {
    fn kind(&self) -> &str {
        "echo"
    }

    async fn call(&self, call: &FunctionCall) -> Result<Value> {
        Ok(call.inputs["code"].clone())
    }
}

const RECORDS: usize = 3;
const FIELDS_OF_FIT: usize = 2;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rejected_sweep_of_a_two_field_function_records_a_bounded_number_of_outputs() {
    rejected_sweep(FIELDS_OF_FIT).await;
}

/// The control: the same sweep over a function computing ONE field
/// (Lakelands' own `SWEEP_PROPOSED` shape) passes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn control_a_rejected_sweep_of_a_one_field_function_is_bounded() {
    rejected_sweep(1).await;
}

async fn rejected_sweep(fields_of_fit: usize) {
    let seams = Seams {
        engines: vec![Arc::new(MemoryOpener::new())],
        backings: vec![Arc::new(Echo)],
        ..Seams::default()
    };
    let store: Arc<dyn LakeStore> =
        lakelands_store::open(Location::memory("sweep"), seams, OpenMode::Create)
            .await
            .unwrap();
    let owner = lakelands_conformance::fixture::owner_of("sweep");
    let rev = lakelands_conformance::fixture::reviewer(store.as_ref(), true);
    let cat = store.catalog(WriteContext::default());
    let declare = |v: Value| serde_json::from_value::<Declaration>(v).unwrap();
    let fit = |risk: &str, v: u32| {
        declare(
            json!({"declare": "function", "name": "fit", "backing": "echo", "risk": risk,
                       "inputs": [{"name": "code", "type": {"kind": "text"}}],
                       "config": {"v": v}}),
        )
    };
    cat.declare(&owner, fit("low", 1)).await.unwrap();
    let mut fields = vec![json!({"name": "code", "type": {"kind": "text"}})];
    for f in ["a", "b"].into_iter().take(fields_of_fit) {
        fields.push(
            json!({"name": f, "type": {"kind": "text"}, "authority": "derived",
                           "function": "fit", "depends_on": ["code"]}),
        );
    }
    cat.declare(
        &owner,
        declare(json!({"declare": "type", "name": "est", "fields": fields})),
    )
    .await
    .unwrap();
    for k in 0..RECORDS {
        let patch = serde_json::from_value(json!({ "code": format!("c{k}") })).unwrap();
        cat.upsert(
            &owner,
            &"est".into(),
            &format!("e{k}").as_str().into(),
            patch,
            Default::default(),
        )
        .await
        .unwrap();
    }
    // Declared again, above low, with another configuration: every
    // record's call is due again and is proposed as one sweep.
    cat.declare(&owner, fit("medium", 2)).await.unwrap();
    let pending = cat
        .proposals(
            &rev,
            ProposalFilter {
                state: Some(ProposalState::Pending),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .data;
    let sweep = pending
        .iter()
        .find(|p| matches!(p.write, Some(ProposedWrite::ComputeSweep { .. })))
        .expect("re-declaring `fit` medium proposes one compute_sweep");
    let before = store.head().await.unwrap();

    // The host's review rejects it, as Wild's compute review does when the
    // backing plugin is absent.
    let rejected = tokio::time::timeout(
        Duration::from_secs(5),
        cat.reject(&rev, &sweep.id, "plugin not installed".into()),
    )
    .await;

    let events = lakelands_conformance::fixture::events_after(store.as_ref(), before)
        .await
        .unwrap();
    let outputs = events
        .iter()
        .filter(|e| matches!(e.body, EventBody::OutputRecorded { .. }))
        .count();
    // The sweep ends: nothing more is recorded once it has.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let later = lakelands_conformance::fixture::events_after(store.as_ref(), before)
        .await
        .unwrap();
    assert_eq!(
        events.len(),
        later.len(),
        "the sweep went on after its reject returned"
    );
    assert!(
        rejected.is_ok() && outputs <= RECORDS * fields_of_fit,
        "rejecting a sweep over {RECORDS} records of a function computing {fields_of_fit} \
         field(s) records at most {} outputs and returns; the reject returned: {}, and \
         {outputs} output_recorded were appended after it",
        RECORDS * fields_of_fit,
        rejected.is_ok()
    );
}
