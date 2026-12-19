//! A declaration of documentation alone walks no record
//! (`engines::reindexes`); one that moves the shape still does.

use crate::fixture::order;
use crate::prelude::*;
use lakelands_api::read::After;

check!(
    A_DESCRIPTION_MOVES_NO_READ = a_type_declared_again_with_another_description_reads_as_before,
    "a type declared again with another description answers an ordered page after a position, a looked-up field, a search and a write judged against its series predecessor as before, and one declared again with a field made searchable finds the records written before it by that field"
);

/// The type `row`, described by `description`, its `note` searchable or not.
fn row(description: &str, note_searchable: bool) -> Value {
    json!({"declare": "type", "name": "row", "description": description,
        "fields": [
            {"name": "meter", "type": {"kind": "text"}},
            {"name": "at", "type": {"kind": "date_time"}},
            {"name": "n", "type": {"kind": "number"}},
            {"name": "s", "type": {"kind": "text"}},
            {"name": "title", "type": {"kind": "text"}, "searchable": true},
            {"name": "note", "type": {"kind": "text"}, "searchable": note_searchable}],
        "constraints": [{"name": "never_lower",
            "holds": "preceding(n, at, meter) is null or n >= preceding(n, at, meter)"}]})
}

fn record(hour: u32, n: u32, s: &str) -> Value {
    json!({"meter": "m", "at": format!("2026-01-01T{hour:02}:00:00Z"), "n": n, "s": s,
           "title": "quayside", "note": "harbour"})
}

fn keys(records: impl IntoIterator<Item = Record>) -> Vec<String> {
    records.into_iter().map(|r| r.key.0).collect()
}

/// The keys a search for `text` answers, in its order.
async fn hits(l: &Lake, text: &str) -> Result<Vec<String>, Failure> {
    let mode = SearchMode::Lexical {
        text: text.into(),
        fields: None,
        text_fields: None,
        prefix_last: false,
    };
    let found = l.cat.search(&l.own, searched("row", mode, 10)).await;
    Ok(keys(
        found
            .must("search")?
            .data
            .hits
            .into_iter()
            .map(|h| h.record),
    ))
}

/// What the order, the lookup and the search answer.
async fn reads(l: &Lake) -> Result<[Vec<String>; 3], Failure> {
    let after = Find {
        order_by: vec![order("n", OrderBy::Value, Direction::Asc)],
        after: Some(After {
            values: vec![json!(2)],
            key: "b".into(),
        }),
        ..Find::default()
    };
    Ok([
        keys(l.all_found("row", after).await?),
        keys(l.all_found("row", find_where("s = 'x'")).await?),
        hits(l, "quayside").await?,
    ])
}

async fn a_type_declared_again_with_another_description_reads_as_before(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(row("first", false)).await?;
    l.set("sort_index.row", json!(["n"])).await?;
    l.set("lookup_index.row", json!(["s"])).await?;
    l.set("series_index.row", json!([["meter", "at"]])).await?;
    for (key, n, s) in [("a", 1, "x"), ("b", 2, "y"), ("c", 3, "x"), ("d", 4, "x")] {
        l.upsert("row", key, record(n, n, s)).await?;
    }
    let before = reads(&l).await?;
    ensure!(
        before[0] == ["c", "d"] && before[1].len() == 3 && before[2].len() == 4,
        "before the second declaration the reads answered {before:?}"
    );
    l.declare_json(row("second", false)).await?;
    let again = reads(&l).await?;
    ensure!(
        again == before,
        "a description moved the reads: {before:?}, then {again:?}"
    );
    let low = try_upsert(l.cat.as_ref(), &l.own, "row", "low", record(5, 3, "z")).await;
    ensure!(
        low.is_err(),
        "a value under its predecessor's was accepted after a description changed: {low:?}"
    );
    l.upsert("row", "e", record(5, 4, "z")).await?;

    l.declare_json(row("second", true)).await?;
    let mut found = hits(&l, "harbour").await?;
    found.sort(); // a search ranks, and the five tie
    ensure!(
        found == ["a", "b", "c", "d", "e"],
        "`note`, made searchable, found {found:?} of the records written before it"
    );
    Ok(())
}
