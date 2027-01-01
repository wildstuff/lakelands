//! One put of a kept group a transaction (`docs/decisions/049-a-view-the-fold-keeps.md`).

use std::sync::atomic::Ordering;

use lakelands_api::error::lock;
use lakelands_api::read::{Direction, OrderBy};
use lakelands_api::record::StoredRecord;

use super::forgotten::{Fails, Puts, telling};
use crate::fixture::{order, source_record};
use crate::prelude::*;

check!(
    KEPT_PUT_ONCE = a_kept_group_is_put_once_a_transaction_and_reads_as_if_put_at_every_event,
    "049, extended (lakelands#2417): one append of records on two groups of a kept view, and on the view kept over it, puts each group's row once, a group ending and coming back in it and the holder of its maximum leaving in it; the rows, their `since`, and the firings of a trigger on the view that a group crosses into and out of are those of the same records appended one by one; and a rebuild, over a page that sets a `sort_index` between writes, and writes after a put the engine refused, put the rows as the live fold did",
    given
);

/// Customer, invoice, amount, status: `c1` crosses 100 and back and loses its max; `c2` returns.
const FED: &str = "c1 i1 60 o,c1 i2 70 o,c1 i2 70 x,c2 i3 10 o,c2 i3 10 x,c2 i3 20 o,c1 i4 90 o,c1 i4 5 o,\
     c3 i5 1 o,c3 i5 1 x";

async fn lake(l: &Lake) -> Held {
    let of = |name, kind| json!({"name": name, "type": {"kind": kind}, "authority": "source"});
    let number = |name| json!({"name": name, "type": {"kind": "decimal"}});
    for declaration in [
        json!({"declare": "type", "name": "invoice",
            "fields": [of("customer", "text"), of("amount", "decimal"), of("status", "text")]}),
        json!({"declare": "type", "name": "spent", "key": ["customer"],
            "fields": [{"name": "customer", "type": {"kind": "text"}}, number("total"), number("top")],
            "view": {"source": "invoice", "where": "status = 'o'", "group_by": ["customer"], "measures":
                [{"name": "total", "expr": "sum(amount)"}, {"name": "top", "expr": "max(amount)"}]}}),
        json!({"declare": "type", "name": "book", "key": [], "fields": [number("total")], "view":
            {"source": "spent", "group_by": [], "measures": [{"name": "total", "expr": "sum(total)"}]}}),
    ] {
        l.declare_json(declaration).await?;
    }
    l.set("view_kept.spent", json!(true)).await?;
    l.set("view_kept.book", json!(true)).await?;
    let big = json!({"declare": "trigger", "name": "big", "on": "spent", "when": "total > 100"});
    l.declare_json(big).await?;
    Ok(())
}

fn records(run: &str) -> Vec<SourceRecord> {
    let record = |line: &str| {
        let f: Vec<&str> = line.split_whitespace().collect();
        let fields = json!({"customer": format!("{run}{}", f[0]), "amount": f[2], "status": f[3]});
        source_record("invoice", &format!("{run}{}", f[1]), fields)
    };
    FED.split(',').map(record).collect()
}

fn rows(puts: &Puts) -> BTreeMap<(String, String), StoredRecord> {
    let seen = lock(&puts.0);
    let kept = seen.iter().filter(|r| r.ty.as_str() != "invoice");
    kept.map(|r| ((r.ty.to_string(), r.key.to_string()), r.clone()))
        .collect()
}

/// The run's firings and groups from `from`, positions told as places among its writes.
async fn left(
    s: &dyn LakeStore,
    puts: &Puts,
    from: Position,
    run: &str,
) -> Result<Vec<String>, Failure> {
    let (mut writes, mut out) = (Vec::new(), Vec::new());
    for e in events_from(s, from).await? {
        let place = writes.len();
        match e.body {
            EventBody::TriggerFired { key, created, .. } => {
                out.push(format!("{place}: fired at {key}, {created:?}"))
            }
            _ => writes.push(e.position),
        }
    }
    for ((ty, key), r) in rows(puts) {
        if ty.ends_with(".book") || key.starts_with(run) {
            let since = writes.iter().position(|p| *p == r.position);
            out.push(format!("{ty} {key}: {:?} since {since:?}", r.fields));
        }
    }
    Ok(out.into_iter().map(|line| line.replace(run, "")).collect())
}

async fn a_kept_group_is_put_once_a_transaction_and_reads_as_if_put_at_every_event(
    store: Store,
    given: Given,
) -> Held {
    let (fails, puts): (Fails, Arc<Puts>) = Default::default();
    let open = (given.fault)(store, Seams::default(), telling(&fails, &puts)).await;
    let store = open.doing("opening the lake over a projection that tells its puts")?;
    let (s, l) = (store.as_ref(), Lake::of(store.as_ref()));
    lake(&l).await?;

    let from = s.head().await.must("the head")?.next();
    lock(&puts.0).clear();
    l.ingest("crm", records("qa")).await.must("one append")?;
    let told: Vec<String> = (lock(&puts.0).iter())
        .filter(|r| r.ty.as_str() != "invoice" && !r.is_ended())
        .map(|r| format!("{} {}", r.ty, r.key))
        .collect();
    ensure!(told.len() == 3, "one append put {told:?}");
    let together = left(s, &puts, from, "qa").await?;

    let mut closed = records("qa");
    (closed.iter_mut()).for_each(|r| drop(r.fields.insert("status".into(), json!("x"))));
    l.ingest("crm", closed).await.must("closing qa")?;
    let from = s.head().await.must("the head")?.next();
    for record in records("qb") {
        l.ingest("crm", vec![record]).await.must("one record")?;
    }
    let apart = left(s, &puts, from, "qb").await?;
    let fired = together.iter().any(|line| line.contains("fired"));
    ensure!(together == apart && fired, "{together:?} against {apart:?}");

    l.set("sort_index.spent", json!(["total"])).await?;
    puts.1.store(true, Ordering::SeqCst);
    // The log holds the append whether or not the call answers its fold.
    let _ = l.ingest("crm", records("qd")).await;
    l.ingest("crm", records("qe")).await.must("qe")?;
    let mut by_total = find_at(None);
    (by_total.order_by).push(order("total", OrderBy::Value, Direction::Asc));
    let live = (rows(&puts), l.all_found("spent", by_total.clone()).await?);
    lock(&puts.0).clear();
    s.rebuild().await.must("rebuilding the projection")?;
    let again = (rows(&puts), l.all_found("spent", by_total).await?);
    ensure!(again == live, "rebuilt {again:?}; live {live:?}");
    Ok(())
}
