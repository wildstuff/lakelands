//! The series pair the lake keeps by itself for a trigger's guard
//! (`docs/decisions/097-a-read-in-a-window-walks-its-window.md` §The pairs a
//! trigger keeps): what a write walks, and what keeps and takes the pair.

use lakelands_api::describe::SeriesToldState::Kept;
use lakelands_api::engine::OpenMode;
use lakelands_api::seam::SETTING_TYPE;

use super::constraints_extremes::typed;
use crate::prelude::*;

check!(
    SERIES_GUARD_SEEKS = a_guard_reading_preceding_walks_a_pair_the_lake_keeps,
    "097: a trigger reading `preceding` or `highest`, declared over records with no setting, has its pair built and told `by_lake`, and a write then walks 1 to 4 index rows of a series of 40, not so without it; an empty list leaves no pair and the same firing, a list that pair alone, and the setting retired brings the trigger's back; of two triggers on one pair the first withdrawn leaves it, the type redeclared and the projection rebuilt keep it, and it goes with the second"
);

const PRECEDING: &str = "price > preceding(price, at, symbol)";
const PAIR: &str = "series_index.tick";
const BY_LAKE: [&str; 1] = ["symbol at true"];

async fn tick_type(l: &Lake, more: &str) -> Held {
    let fields = format!("no symbol at:date_time price:number{more}");
    l.declare_json(typed("tick", &fields, json!([]))).await?;
    Ok(())
}

async fn trigger(l: &Lake, name: &str, when: &str) -> Held {
    let t = json!({"declare": "trigger", "name": name, "on": "tick", "when": when});
    l.declare_json(t).await?;
    Ok(())
}

/// `tick` with 40 ticks of one symbol at 10.
async fn ticks(l: &Lake) -> Held {
    tick_type(l, "").await?;
    for i in 0..40 {
        let at = format!("2026-01-01T01:{i:02}:00Z");
        let fields = json!({"symbol": "A", "at": at, "price": 10});
        l.upsert("tick", &format!("t{i:02}"), fields).await?;
    }
    Ok(())
}

/// The index rows a later tick `key` (a lower-case word) at a rising price walks, and whether it fired.
async fn write(l: &Lake, key: &str) -> Result<(u64, bool), Failure> {
    // Its own instant (a tie costs the seek a second batch) and a higher price.
    let n = key.as_bytes()[0] - b'a';
    let at = format!("2026-01-01T12:00:{n:02}Z");
    let fields = json!({"symbol": "A", "at": at, "price": 15 + n});
    let before = lakelands_core::engines::rows_walked_in_process();
    let wrote = try_upsert(l.cat.as_ref(), &l.own, "tick", key, fields).await;
    let walked = lakelands_core::engines::rows_walked_in_process() - before;
    let fired = matches!(wrote.must("a tick")?, Outcome::Applied { set_off, .. } if !set_off.fired.is_empty());
    Ok((walked, fired))
}

/// Waits, up to a minute, for `describe` to tell exactly the pairs `want` of
/// `tick` kept, each `series order by_lake`.
async fn kept(l: &Lake, want: &[&str], after: &str) -> Held {
    let want: Vec<String> = want.iter().map(|p| format!("{p} Kept")).collect();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let told: Vec<String> = (l.describe_type("tick").await?.series.iter())
            .map(|p| format!("{} {} {} {:?}", p.series, p.order, p.by_lake, p.state))
            .collect();
        if told == want {
            return Ok(());
        }
        let late = std::time::Instant::now() > deadline;
        let building = told.iter().any(|p| p.ends_with("Building"));
        ensure!(
            !late && (building || told.len() != want.len()),
            "{after}: `describe` is to tell {want:?}, and tells {told:?}"
        );
        pause(Duration::from_millis(5)).await;
    }
}

async fn a_guard_reading_preceding_walks_a_pair_the_lake_keeps(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    ticks(&l).await?;
    trigger(&l, "up", PRECEDING).await?;
    kept(&l, &BY_LAKE, "the trigger declared over 40 records").await?;
    let sought = write(&l, "a").await?;
    l.set(PAIR, json!([])).await?;
    kept(&l, &[], "an empty list").await?;
    let sorted = write(&l, "b").await?;
    let seeks = 1..=4;
    ensure!(
        seeks.contains(&sought.0) && !seeks.contains(&sorted.0) && sought.1 && sorted.1,
        "a tick walks 1 to 4 rows with the pair alone, and fires both times: {sought:?}, {sorted:?}"
    );
    l.set(PAIR, json!([["symbol", "price"]])).await?;
    kept(&l, &["symbol price false"], "a host's list").await?;
    l.retire(SETTING_TYPE, PAIR).await?;
    kept(&l, &BY_LAKE, "the setting retired").await?;
    trigger(&l, "up", "price > highest(price, symbol)").await?;
    kept(&l, &["symbol price true"], "the guard reading `highest`").await?;
    let sought = write(&l, "c").await?;
    ensure!(seeks.contains(&sought.0), "`highest` seeks: {sought:?}");

    trigger(&l, "up", PRECEDING).await?;
    trigger(&l, "other", PRECEDING).await?;
    l.declare_json(json!({"declare": "withdraw", "kind": "trigger", "name": "up"}))
        .await?;
    kept(&l, &BY_LAKE, "the first of two triggers withdrawn").await?;
    tick_type(&l, " note").await?;
    kept(&l, &BY_LAKE, "the type redeclared").await?;
    store.rebuild().await.must("a rebuild")?;
    kept(&l, &BY_LAKE, "the projection rebuilt").await?;
    let rebuilt = write(&l, "e").await?;
    ensure!(seeks.contains(&rebuilt.0) && rebuilt.1, "{rebuilt:?}");
    trigger(&l, "other", "price > 1").await?;
    kept(&l, &[], "no guard reading the series").await
}

/// A writer's open builds the pair an upgraded lake holds no mark of. `open`
/// opens one durable lake of `order_chunk` 1; `unmark` takes mark and rows.
pub async fn upgraded_lake<O: Future<Output = Store>>(
    open: impl Fn(OpenMode) -> O,
    unmark: impl Fn(),
) -> Held {
    let store = open(OpenMode::Create).await;
    let l = Lake::of(store.as_ref());
    ticks(&l).await?;
    trigger(&l, "up", PRECEDING).await?;
    kept(&l, &BY_LAKE, "the trigger declared").await?;
    store.close().await.must("a close")?;
    unmark();
    let store = open(OpenMode::Write).await;
    let l = Lake::of(store.as_ref());
    let told = l.describe_type("tick").await?.series;
    ensure!(told.iter().all(|p| p.state != Kept), "it waited");
    let during = write(&l, "during").await?.1;
    kept(&l, &BY_LAKE, "the writer's open").await?;
    let after = write(&l, "after").await?.1;
    ensure!(during && after, "the firings are the same");
    store.close().await.must("a close")?;
    unmark();
    let store = open(OpenMode::Write).await;
    let l = Lake::of(store.as_ref());
    l.set(PAIR, json!([])).await?;
    pause(Duration::from_millis(500)).await;
    kept(&l, &[], "an empty list put first").await
}
