//! At the head, a count and a page by key whose filter holds an exact
//! text are handed the records holding that text, not the type
//! (lakelands#574), and so is a page in the order of a field the lake
//! indexes, whether many records hold the text or few (lakelands#587).
//! The suite's check runs on the memory engine too, which keeps no index
//! of exact text and reads the type, so its bound cannot tell the index
//! from a walk of the type; this one can. Here the statements of a page
//! under a text many hold are planned, the tables analysed, without a sort,
//! and the cursor of a long page under a text few hold from the text's
//! rows, a seek for each holder.

mod common;
#[path = "../../lakelands-engine-sqlite/tests/texts/mod.rs"]
mod texts;

use lakelands_api::engine::{EngineOpener, OpenMode};
use lakelands_core::engines;
use lakelands_engine_pg::{
    PgOpener, few_batch_statements, few_holders_statements, holding_statements,
};
use postgres::types::ToSql;
use serde_json::json;

/// The plan of each statement of a page under a text many records hold,
/// the tables analysed first, so that the plan does not hang on whether
/// the server's own analysis has run (lakelands#674): the order index's
/// rows in its order, or the text index's in key order, and no sort. A
/// page down walks the ascending order index backward, and sorts only a
/// tie by key, incrementally: there is no descending index.
///
/// The cursor a long page under a text few records hold declares
/// (lakelands#695), and each batch before it (lakelands#840), have one plan, at five holders (`rare`) and at the
/// ceiling (`at`, read while exactly `FEW_HOLDERS` hold it), in either
/// direction: from the text's rows, each holder's order row sought by its
/// key, sorted once, and each record sought by its key. It never reads a
/// table whole, whatever the type's size, and every step of it ran.
fn planned_without_a_sort(url: &str, schema: &str) {
    let (url, schema) = (url.to_owned(), schema.to_owned());
    let plans: Vec<Vec<String>> = std::thread::spawn(move || {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        client
            .batch_execute(&format!(
                "ANALYZE {schema}.records; ANALYZE {schema}.text_index; \
                 ANALYZE {schema}.sort_index; SET plan_cache_mode = force_custom_plan"
            ))
            .unwrap();
        let few = engines::FEW_HOLDERS as i64 + 1;
        // A cursor continues after a row in the middle of `w`'s order.
        let (after, key) = (engines::order_key(&json!(20_000), None), "k");
        let many: Vec<&(dyn ToSql + Sync)> = vec![&"t", &"w", &10_i64, &"v", &"past"];
        let held =
            |text| -> Vec<&(dyn ToSql + Sync)> { vec![&"t", &"w", &few, &"v", text, &after, &key] };
        let holding = holding_statements(&schema).map(|s| (s, many.clone()));
        let [up, down] = few_holders_statements(&schema);
        let [batch_up, batch_down] = few_batch_statements(&schema);
        let cursors = [&"at", &"rare"].map(|t| {
            [
                up.clone(),
                down.clone(),
                batch_up.clone(),
                batch_down.clone(),
            ]
            .map(|s| (s, held(t)))
        });
        (holding.iter().chain(cursors.as_flattened()))
            .map(|(statement, args)| {
                let explain = format!(
                    "EXPLAIN (ANALYZE, BUFFERS OFF, COSTS OFF, TIMING OFF, SUMMARY OFF) {statement}"
                );
                let rows = client.query(&explain, args).unwrap();
                rows.iter().map(|row| row.get(0)).collect()
            })
            .collect()
    })
    .join()
    .unwrap();
    let (holding, cursors) = plans.split_at(3);
    let read = [
        "using sort_index_asc",
        "Backward using sort_index_asc",
        "text_index_value",
    ];
    for ((plan, index), down) in holding.iter().zip(read).zip([false, true, false]) {
        let has = |step: &str| plan.iter().any(|line| line.contains(step));
        let node = |line: &String| {
            line.trim_start()
                .trim_start_matches("->")
                .trim_start()
                .to_owned()
        };
        let sorted = plan
            .iter()
            .map(node)
            .any(|n| n.starts_with("Sort (") || n == "Sort");
        assert!(
            has(index) && !sorted && (down || !has("Sort")) && !has("Seq Scan"),
            "a page under a text many records hold is not read by `{index}` in its order, \
             with no sort but a tie's:\n{plan:#?}"
        );
    }
    for plan in cursors {
        let has = |step: &str| plan.iter().any(|line| line.contains(step));
        let sorts = plan.iter().filter(|line| line.contains("Sort Key")).count();
        assert!(
            ["text_index_value", "sort_index_pkey", "records_head_pkey"]
                .iter()
                .all(|index| has(index))
                && sorts == 1
                && !has("Seq Scan")
                && !has("never executed"),
            "the cursor or a batch of a page under a text few records hold is not read from \
             the text's rows, each holder's order row sought by its key, those sorted once, and each \
             record sought by its key:\n{plan:#?}"
        );
    }
}

#[test]
fn a_count_and_a_page_under_an_exact_text_are_handed_the_records_holding_it() {
    let Some(url) = common::url_or_skip("the pg text-lookup test") else {
        return;
    };
    let schema = common::fresh_schema();
    let engine = PgOpener
        .open(&common::location(&url, "texts", &schema), OpenMode::Create)
        .unwrap();
    texts::count_under_text(engine.as_ref());
    drop(engine);
    common::drop_schema(&url, &schema);
}

#[test]
fn a_page_in_a_fields_order_under_an_exact_text_is_handed_its_page() {
    let Some(url) = common::url_or_skip("the pg text-order test") else {
        return;
    };
    let schema = common::fresh_schema();
    let engine = PgOpener
        .open(&common::location(&url, "texts", &schema), OpenMode::Create)
        .unwrap();
    texts::walk_under_each_text(engine.as_ref(), 505, || {
        planned_without_a_sort(&url, &schema)
    });
    drop(engine);
    common::drop_schema(&url, &schema);
}

#[test]
fn a_find_and_a_count_by_a_text_key_read_its_record_by_key() {
    let Some(url) = common::url_or_skip("the pg text-key test") else {
        return;
    };
    let schema = common::fresh_schema();
    let engine = PgOpener
        .open(&common::location(&url, "texts", &schema), OpenMode::Create)
        .unwrap();
    texts::read_by_key(engine.as_ref());
    drop(engine);
    common::drop_schema(&url, &schema);
}
