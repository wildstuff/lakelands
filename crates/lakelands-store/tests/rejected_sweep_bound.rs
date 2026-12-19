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
/// The calls one batch holds (the store's own bound).
const EMBED_BATCH: usize = 64;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rejected_sweep_of_a_two_field_function_records_a_bounded_number_of_outputs() {
    rejected_sweep(&[("a", &["code"]), ("b", &["code"])], true).await;
}

/// A record with more fields of one function than a batch holds: its
/// calls never all fit one batch, so the cursor cannot pass the record
/// whatever `Batch::fits` admits. Only the rejected call's own accounting,
/// retried once and then known, ends the sweep (lakelands#2219).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rejected_sweep_the_cursor_cannot_pass_records_each_call_once() {
    let names: Vec<String> = (0..EMBED_BATCH + 1).map(|i| format!("f{i}")).collect();
    let shape: Vec<(&str, &[&str])> = names.iter().map(|n| (n.as_str(), &["code"][..])).collect();
    rejected_sweep(&shape, false).await;
}

/// The control: the same sweep over a function computing ONE field
/// (Lakelands' own `SWEEP_PROPOSED` shape) passes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn control_a_rejected_sweep_of_a_one_field_function_is_bounded() {
    rejected_sweep(&[("a", &["code"])], true).await;
}

/// `ends`: the sweep can pass every record, so the reject returns. Where it
/// cannot, the reject may wait on, and each call is still recorded once.
async fn rejected_sweep(shape: &[(&str, &[&str])], ends: bool) {
    let fields_of_fit = shape.len();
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
    let fit = |name: &str, risk: &str, v: u32| {
        declare(
            json!({"declare": "function", "name": name, "backing": "echo", "risk": risk,
                       "inputs": [{"name": "code", "type": {"kind": "text"}},
                                  {"name": "alt", "type": {"kind": "text"}, "required": false}],
                       "config": {"v": v}}),
        )
    };
    cat.declare(&owner, fit("fit", "low", 1)).await.unwrap();
    let mut fields = vec![
        json!({"name": "code", "type": {"kind": "text"}}),
        json!({"name": "alt", "type": {"kind": "text"}}),
    ];
    for (f, from) in shape {
        fields.push(
            json!({"name": f, "type": {"kind": "text"}, "authority": "derived",
                           "function": "fit", "depends_on": from}),
        );
    }
    cat.declare(
        &owner,
        declare(json!({"declare": "type", "name": "est", "fields": fields})),
    )
    .await
    .unwrap();
    for k in 0..RECORDS {
        let patch =
            serde_json::from_value(json!({ "code": format!("c{k}"), "alt": format!("t{k}") }))
                .unwrap();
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
    // It answers in force (record 136): the proposal is waited for.
    cat.declare(&owner, fit("fit", "medium", 2)).await.unwrap();
    let pending = ProposalFilter {
        state: Some(ProposalState::Pending),
        ..Default::default()
    };
    let mut sweeps = Vec::new();
    for _ in 0..600 {
        let all = cat.proposals(&rev, pending.clone()).await.unwrap().data;
        sweeps = (all.into_iter())
            .filter(|p| matches!(p.write, Some(ProposedWrite::ComputeSweep { .. })))
            .collect();
        if !sweeps.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        !sweeps.is_empty(),
        "re-declaring above low proposes a compute_sweep"
    );
    let before = store.head().await.unwrap();

    // The host's review rejects it, as a host does when the
    // backing plugin is absent.
    let rejected = tokio::time::timeout(Duration::from_secs(if ends { 5 } else { 1 }), async {
        for sweep in &sweeps {
            cat.reject(&rev, &sweep.id, "plugin not installed".into())
                .await?;
        }
        Ok::<_, lakelands_api::Error>(())
    })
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
    // A sweep held at a record records each call once: the calls of one
    // record are one answer, so one output a record, and no more.
    let bound = if ends {
        RECORDS * fields_of_fit
    } else {
        RECORDS
    };
    assert!(
        (rejected.is_ok() || !ends) && outputs <= bound,
        "rejecting a sweep over {RECORDS} records of a function computing {fields_of_fit} \
         field(s) records at most {bound} outputs and returns (where it ends); the reject \
         returned: {}, and {outputs} output_recorded were appended after it",
        rejected.is_ok()
    );
}
