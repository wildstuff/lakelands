//! A constraint reads the greatest or least value of its series
//! (lakelands#1995).
//!
//! `highest(f, match…)` and `lowest(f, match…)` read, among the type's live
//! records but this one that hold its `match` values, the greatest or least
//! `f`, null where there is none, with the unit's writes laid over.

use super::constraints::try_declare;
use super::guard_in_force::broke as broken;
use crate::conformance::fixture::{Answer, find_where, ingest, source_record, try_upsert};
use crate::conformance::prelude::*;

check!(
    HIGHEST_AND_LOWEST_READ_THE_SERIES = a_constraint_reads_the_highest_and_lowest_of_its_series,
    "lakelands#1995: `highest(f, match…)` and `lowest(f, match…)` read the greatest and the least `f` among the live records of the type, but the record itself, that hold its `match` values (the whole type where none is named), null where there is none, with the writes of the unit laid over, so `highest(n) is null or n > highest(n)` admits a first, a higher and a backdated-below-nothing record and refuses one that is not above the greatest, also within one delivery; a constraint and a trigger's `when` on a type that is no view admit them over a number, a text, a date and a date-time; one in a `find` or in a trigger on a view is refused `preceding_here` naming the function, `f` of a kind with no order `preceding_unordered` and a matched field that is no text nor reference `preceding_unlooked`"
);

/// A type `ty` keyed by `no`, its fields `name:kind` (text where none),
/// its constraints `c`.
fn typed(ty: &str, fields: &str, c: Value) -> Value {
    let field = |f: &str| {
        let (n, k) = f.split_once(':').unwrap_or((f, "text"));
        json!({"name": n, "type": {"kind": k}, "authority": "shared"})
    };
    let fields: Vec<Value> = fields.split(' ').map(field).collect();
    json!({"declare": "type", "name": ty, "key": ["no"], "fields": fields, "constraints": c})
}

async fn a_constraint_reads_the_highest_and_lowest_of_its_series(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let (cat, own) = (l.cat.as_ref(), &l.own);
    let rule = |name: &str, holds: &str| json!([{"name": name, "holds": holds}]);
    let rises = rule(
        "number_rises",
        "highest(number) is null or number > highest(number)",
    );
    l.declare_json(typed("entry", "no number:number", rises))
        .await?;
    let put = |no: &'static str, n: i64| try_upsert(cat, own, "entry", no, json!({"number": n}));
    put("E-1", 10)
        .await
        .must("a first entry, no other to read")?;
    let low = put("E-2", 5).await;
    put("E-2", 20).await.must("a higher entry")?;
    put("E-2", 21)
        .await
        .must("the greatest's own edit, which reads the others")?;
    let stale = put("E-1", 11).await;
    let at = |n: i64| source_record("entry", &format!("E-{n}"), json!({"number": n}));
    ingest(cat, own, "ledger", vec![at(30), at(40)])
        .await
        .must("a rising delivery")?;
    let fell = ingest(cat, own, "ledger", vec![at(60), at(50)]).await;
    ensure!(
        broken(&low).as_deref() == Some("number_rises")
            && broken(&stale).as_deref() == Some("number_rises")
            && broken(&fell).as_deref() == Some("number_rises"),
        "an entry not above the greatest is refused, also within one delivery: {low:?}, {stale:?}, {fell:?}"
    );
    // Matched: the least of a lot, a null `f` ignored.
    let ask = rule(
        "under",
        "n is null or lowest(n, lot) is null or n < lowest(n, lot)",
    );
    l.declare_json(typed("ask", "no lot n:number", ask)).await?;
    let ask = |no: &'static str, lot: &'static str, n: i64| {
        try_upsert(cat, own, "ask", no, json!({"lot": lot, "n": n}))
    };
    ask("A-1", "X", 10).await.must("the first of a lot")?;
    let over = ask("A-2", "X", 12).await;
    ask("A-3", "Y", 12).await.must("another lot's first")?;
    ask("A-4", "X", 8).await.must("a lower one")?;
    try_upsert(cat, own, "ask", "A-5", json!({"lot": "X"}))
        .await
        .must("one with no `n`")?;
    l.retire("ask", "A-4").await?;
    ask("A-6", "X", 9)
        .await
        .must("below the least live, the retired passed over")?;
    ensure!(
        broken(&over).as_deref() == Some("under"),
        "above the least of its lot: {over:?}"
    );
    // Placements and kinds admitted: a constraint and a trigger's `when`.
    for (kind, f) in [
        ("number", "n"),
        ("text", "t"),
        ("date", "d"),
        ("date_time", "at"),
    ] {
        let ty = format!("t_{kind}");
        let holds = format!("highest({f}, lot) is null or lowest({f}, lot) is not null");
        let c = rule("c", &holds);
        l.declare_json(typed(&ty, "no lot n:number t d:date at:date_time", c))
            .await?;
        let when = format!("highest({f}, lot) is null");
        let t =
            json!({"declare": "trigger", "name": format!("first_{kind}"), "on": ty, "when": when});
        l.declare_json(t).await?;
    }
    // Refused: in a find, in a trigger on a view, `f` of no order, a matched number.
    let found = cat
        .find(own, &"ask".into(), find_where("highest(n, lot) > 0"))
        .await;
    let view = json!({"declare": "type", "name": "lots", "key": ["lot"],
        "fields": [{"name": "lot", "type": {"kind": "text"}}, {"name": "n", "type": {"kind": "number"}}],
        "view": {"source": "ask", "group_by": ["lot"], "measures": [{"name": "n", "expr": "count()"}]}});
    l.declare_json(view).await?;
    l.set("view_kept.lots", json!(true)).await?;
    let on = |when: &str| json!({"declare": "trigger", "name": "v", "on": "lots", "when": when});
    let on_view = try_declare(&l, on("lowest(n, lot) is null")).await?;
    let odd = |holds: &str| {
        typed(
            "odd",
            "no flag:boolean body:json n:number",
            rule("c", holds),
        )
    };
    let flag = try_declare(&l, odd("highest(flag) is null")).await?;
    let body = try_declare(&l, odd("lowest(body) is null")).await?;
    let number = try_declare(&l, odd("highest(n, n) is null")).await?;
    fn named(a: &impl Answer, want: &str) -> bool {
        matches!(invalid_case(a), Some(Case::PrecedingHere { function }) if function.as_deref() == Some(want))
    }
    fn kind(a: &impl Answer, want: &str) -> bool {
        matches!(invalid_case(a), Some(Case::PrecedingUnordered { field }) if field.as_str() == want)
    }
    ensure!(
        named(&found, "highest")
            && named(&on_view, "lowest")
            && kind(&flag, "flag")
            && kind(&body, "body")
            && matches!(invalid_case(&number), Some(Case::PrecedingUnlooked { field }) if field.as_str() == "n"),
        "refusals: {found:?}, {on_view:?}, {flag:?}, {body:?}, {number:?}"
    );
    Ok(())
}
