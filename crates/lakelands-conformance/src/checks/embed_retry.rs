//! An embedding that failed for an outage is asked again by the lake
//! itself, a refusal never
//! (`docs/decisions/136-the-lake-finishes-the-fields-a-declaration-makes-due-by-itself.md`).
//!
//! The suite's backend fails an unplugged text as unavailable and refuses
//! an `UNREACHABLE` one for good. A retry runs at `bind_embed`, at a
//! writer's open with a backend and on a timer while the lake is open and
//! bound, for as long as a text stays failed; the timer checks shorten it
//! through the lake's `Limits`.
//! `vector_coverage` counts the failed texts as
//! `failed`, a part of `due`, throughout.

use lakelands_api::location::Limits;
use lakelands_api::read::VectorCoverage;
use lakelands_api::write::Migration;

use super::embeddings::{notes_by, opened, reopen_failed, with_embedder};
use crate::backing::{EMBED_MODEL, UNREACHABLE, embedded, plug_text, unplug_text};
use crate::prelude::*;

check! { EMBED_RETRIED_AT_BIND = a_bind_asks_again_for_an_embedding_that_failed_for_an_outage, "136 (lakelands#2238, lakelands#2266): an embedding that failed as unavailable is asked again at `bind_embed`, all of them once the backend serves; a retry that fails again appends nothing; a text refused for good is never asked again; `vector_coverage` counts the failed ones as `failed`, never more than `due`, and none once the backend serves", embedding }
check! { EMBED_RETRIED_ON_TIMER = an_open_lake_asks_again_on_its_timer_and_a_writers_open_asks_too, "136 (lakelands#2238): a writer's open with a backend asks again for an embedding that failed for an outage, and an open lake bound to a backend asks again on its timer, with no bind and no open, until `failed` and `due` are 0", given }
check! { EMBED_RETRIED_FROM_FAILURE = the_timer_counts_from_the_failure_and_starts_again_at_the_next, "136 (lakelands#2343): an outage that begins long after the open is asked again on the timer until `due` and `failed` are 0, and a second one in the same open as the first, from the first wait; a text refused for good is never asked again, and a lake with nothing failed asks nothing", given }
check! { EMBED_RETRY_UNBOUNDED = the_timer_asks_for_as_long_as_the_outage_lasts, "136 (lakelands#2347): an outage is asked again well past the eighth round, for as long as it lasts; a bind while the timer runs leaves one timer; once the backend serves the text is made with no write, open or bind", given }
check! { EMBED_RETRY_ENDS_WITH_ITS_TEXTS = a_text_on_a_retired_record_keeps_no_timer, "136 (lakelands#2347): a failed text on a retired record, re-keyed before or never, keeps no timer going: the next failure is asked after the first wait", given }
check! { EMBED_RETRY_OUTLIVES_LEASE = the_timer_outlives_a_lost_lease, "136 (lakelands#2343): a retry timer whose writer has lost the lease for more than eight rounds asks nothing and runs on: once a write took the lease again, the text that failed is made with no other write, open or bind; a good answer then not recorded, round after round, appends nothing", given }

/// The coverage of `note.vec`, held to `failed <= due`.
async fn vec_cov(store: &dyn LakeStore) -> Result<VectorCoverage, Failure> {
    let c = store.vector_coverage(&"note".into()).await;
    let c = c.must("asking vector_coverage of `note`")?;
    let vec = c.into_iter().find(|c| c.field.as_str() == "vec");
    let vec = vec.ok_or_else(|| Failure::new("`vec` in the coverage of `note`"))?;
    ensure!(vec.failed <= vec.due, "`failed` over `due`: {vec:?}");
    Ok(vec)
}

/// Asks for the coverage until `done` holds of it, for half a minute at
/// most; answers the last coverage read.
async fn until(
    store: &dyn LakeStore,
    done: impl Fn(&VectorCoverage) -> bool,
) -> Result<VectorCoverage, Failure> {
    for _ in 0..600 {
        let c = vec_cov(store).await?;
        if done(&c) {
            return Ok(c);
        }
        crate::fixture::pause(Duration::from_millis(50)).await;
    }
    vec_cov(store).await
}

async fn a_bind_asks_again_for_an_embedding_that_failed_for_an_outage(store: Store) -> Held {
    let s = store.as_ref();
    let l = Lake::of(s);
    l.declare(notes_by(&["title"], EMBED_MODEL, 2)).await?;
    let out = ["Outage quay one", "Outage quay two", "Outage quay three"];
    let refused = format!("{UNREACHABLE} outage quay");
    for (i, t) in out.iter().enumerate() {
        unplug_text(t);
        l.upsert("note", &format!("o{i}"), json!({"title": t}))
            .await?;
    }
    l.upsert("note", "r", json!({"title": refused})).await?;
    let asked_refused = embedded(&refused);
    let c = vec_cov(s).await?;
    ensure!(
        (c.embedded, c.due, c.failed, c.refused) == (0, 3, 3, 1),
        "three failed for an outage, one refused for good: {c:?}"
    );
    // Bound again while the backend is still away: it is asked, it fails,
    // and the failure recorded stands, with nothing appended.
    let head = s.head().await.must("reading the head")?;
    s.bind_embed(backing::embedder())
        .must("binding the suite's backend")?;
    for t in out {
        sent(t, 2).await;
    }
    crate::fixture::pause(Duration::from_millis(300)).await;
    let after = s.head().await.must("reading the head")?;
    let sent = out.map(embedded);
    let c = vec_cov(s).await?;
    ensure!(
        sent == [2, 2, 2] && after == head && c.failed == 3,
        "once more each, nothing appended: sent {sent:?}, head {head} to {after}, {c:?}"
    );
    for t in out {
        plug_text(t);
    }
    s.bind_embed(backing::embedder())
        .must("binding the suite's backend again")?;
    let c = until(s, |c| c.due == 0).await?;
    let sent = out.map(embedded);
    ensure!(
        (c.embedded, c.due, c.failed, c.refused) == (3, 0, 0, 1) && sent == [3, 3, 3],
        "a bind makes every failed text once the backend serves: {c:?}, sent {sent:?}"
    );
    ensure!(
        embedded(&refused) == asked_refused,
        "a refused text is never asked again: {asked_refused} sends at its write, then {}",
        embedded(&refused)
    );
    Ok(())
}

async fn an_open_lake_asks_again_on_its_timer_and_a_writers_open_asks_too(
    store: Store,
    given: Given,
) -> Held {
    let reopen = given.reopen.clone();
    let store = opened(&reopen, store, Some(backing::embedder())).await?;
    let l = Lake::of(store.as_ref());
    l.declare(notes_by(&["title"], EMBED_MODEL, 2)).await?;
    let first = "Timer quay at open";
    let c = fails(store.as_ref(), first).await?;
    ensure!(
        c.failed == 1 && embedded(first) == 1,
        "the failure is recorded: {c:?}"
    );
    plug_text(first);
    let store = opened(&reopen, store, Some(backing::embedder())).await?;
    let c = until(store.as_ref(), |c| c.due == 0).await?;
    ensure!(
        c.failed == 0 && c.embedded == 1 && embedded(first) == 2,
        "a writer's open asks once more: {c:?}, sent {} times",
        embedded(first)
    );
    let store = waiting(store, given, 100, 5_000).await?;
    let later = ["Timer quay later one", "Timer quay later two"];
    for t in later {
        fails(store.as_ref(), t).await?;
    }
    let c = vec_cov(store.as_ref()).await?;
    ensure!(c.failed == 2, "two failed: {c:?}");
    for t in later {
        plug_text(t);
    }
    let c = until(store.as_ref(), |c| c.due == 0).await?;
    let sent = later.map(embedded);
    ensure!(
        (c.embedded, c.due, c.failed) == (3, 0, 0) && sent.iter().all(|n| *n >= 2),
        "the timer alone makes the texts: {c:?}, sent {sent:?}"
    );
    Ok(())
}

/// The store bound to the suite's backend with these waits, `note` declared.
async fn waiting(store: Store, given: Given, first: u32, most: u32) -> Result<Store, Failure> {
    let short = Limits {
        embed_retry_first_ms: first,
        embed_retry_max_ms: most,
        ..limits()
    };
    let bound = with_embedder(Some(backing::embedder()));
    let store = (given.relimit)(store, bound, short).await;
    let store = store.map_err(|e| reopen_failed("with a short retry timer", e))?;
    let l = Lake::of(store.as_ref());
    l.declare(notes_by(&["title"], EMBED_MODEL, 2)).await?;
    Ok(store)
}

/// Writes a note of `text`, which the backend does not serve.
async fn fails(store: &dyn LakeStore, text: &str) -> Result<VectorCoverage, Failure> {
    unplug_text(text);
    let l = Lake::of(store);
    l.upsert("note", text, json!({"title": text})).await?;
    let c = vec_cov(store).await?;
    ensure!(c.failed >= 1, "`{text}` failed for an outage: {c:?}");
    Ok(c)
}

/// Waits until `text` was sent `n` times, for half a minute at most.
async fn sent(text: &str, n: usize) -> usize {
    let asked = std::time::Instant::now();
    while embedded(text) < n && asked.elapsed() < Duration::from_secs(30) {
        crate::fixture::pause(Duration::from_millis(10)).await;
    }
    embedded(text)
}

async fn the_timer_counts_from_the_failure_and_starts_again_at_the_next(
    store: Store,
    given: Given,
) -> Held {
    let store = waiting(store, given, 20, 60_000).await?;
    let s = store.as_ref();
    let refused = format!("{UNREACHABLE} late quay");
    let l = Lake::of(s);
    l.upsert("note", "r", json!({"title": refused})).await?;
    let calls = backing::embed_calls();
    // A timer counting from the open would wait 5120 ms by now.
    crate::fixture::pause(Duration::from_millis(5_600)).await;
    let idle = backing::embed_calls() == calls && embedded(&refused) == 1;
    ensure!(idle, "with only a refused text the timer asks nothing");
    for text in ["Late quay one", "Late quay two"] {
        fails(s, text).await?;
        let failed = std::time::Instant::now();
        let again = sent(text, 2).await;
        // Seven sends are 1260 ms of waits: the first outage left the wait
        // at 2560 ms, and the second starts at 20 ms.
        ensure!(
            again >= 2 && failed.elapsed() < Duration::from_millis(2_000),
            "`{text}` is asked again soon after it failed: sent {again} times in {:?}",
            failed.elapsed()
        );
        sent(text, 8).await;
        plug_text(text);
        let c = until(s, |c| c.due == 0).await?;
        ensure!(
            (c.due, c.failed, c.refused) == (0, 0, 1) && embedded(&refused) == 1,
            "once the backend serves, `{text}` is made with no write, open or bind: {c:?}"
        );
    }
    Ok(())
}

async fn the_timer_asks_for_as_long_as_the_outage_lasts(store: Store, given: Given) -> Held {
    let store = waiting(store, given, 50, 400).await?;
    let (s, text) = (store.as_ref(), "Unbounded quay");
    fails(s, text).await?;
    // Its write, then rounds well past the eighth.
    ensure!(sent(text, 14).await >= 14, "asked again and again");
    // Out of step, so no two timers share a round.
    for _ in 0..2 {
        s.bind_embed(backing::embedder()).must("binding")?;
        crate::fixture::pause(Duration::from_millis(170)).await;
    }
    crate::fixture::pause(Duration::from_millis(1_500)).await;
    let (from, before) = (std::time::Instant::now(), embedded(text));
    crate::fixture::pause(Duration::from_millis(2_000)).await;
    let (sends, took) = (embedded(text) - before, from.elapsed());
    let most = took.as_millis() as usize / 400 + 1;
    ensure!(sends <= most, "{sends} sends in {took:?}");
    plug_text(text);
    let c = until(s, |c| c.due == 0).await?;
    ensure!(c.due == 0, "made with no write, open or bind: {c:?}");
    Ok(())
}

async fn a_text_on_a_retired_record_keeps_no_timer(store: Store, given: Given) -> Held {
    let store = waiting(store, given, 20, 60_000).await?;
    let (s, l) = (store.as_ref(), Lake::of(store.as_ref()));
    let (text, next) = ("Retired quay", "Quay after it");
    unplug_text(text);
    l.upsert("note", "old", json!({"title": text})).await?;
    // Keyed by its title from here: `old` is an ended key.
    let mut to = notes_by(&["title"], EMBED_MODEL, 2);
    (to.key, to.fields[0].required) = (vec!["title".into()], true);
    let plan = l.cat.migrate(&l.own, Migration::to(to.clone())).await;
    let id = plan.must("planning the re-key")?.data.report_id;
    let done = l.cat.migrate_apply(&l.own, Migration::to(to), &id).await;
    done.must("applying the re-key")?;
    // And one never re-keyed.
    let plain = "Plain retired quay";
    fails(s, plain).await?;
    // The next round is then 2560 ms away or more, and finds nothing.
    sent(text, 8).await;
    l.retire("note", text).await?;
    l.retire("note", plain).await?;
    crate::fixture::pause(Duration::from_millis(3_000)).await;
    fails(s, next).await?;
    let failed = std::time::Instant::now();
    sent(next, 2).await;
    let took = failed.elapsed();
    let first = Duration::from_millis(1_000);
    ensure!(took < first, "`{next}` waits the first wait: {took:?}");
    plug_text(next);
    until(s, |c| c.due == 0).await?;
    Ok(())
}

async fn the_timer_outlives_a_lost_lease(store: Store, given: Given) -> Held {
    let losing: super::forgotten::Fails = Arc::default();
    let wrap = super::forgotten::failing(&losing);
    let refit = given.refit.clone();
    let relimit = Arc::new(move |s, seams, limits| refit(s, seams, limits, wrap.clone()));
    let store = waiting(store, Given { relimit, ..given }, 200, 200).await?;
    let (s, text) = (store.as_ref(), "Leaseless quay");
    fails(s, text).await?;
    losing[18].store(1, Ordering::SeqCst);
    let l = Lake::of(s);
    let write = || l.upsert("note", "other", json!({"title": "Leased quay"}));
    let lost = write().await;
    plug_text(text);
    // Far past an eighth round, however slow the rounds run.
    crate::fixture::pause(Duration::from_millis(5_000)).await;
    ensure!(
        lost.is_err() && embedded(text) == 1,
        "without the lease the timer asks nothing: {lost:?}, sent {} times",
        embedded(text)
    );
    write().await?;
    let c = until(s, |c| c.due == 0).await?;
    ensure!(
        (c.embedded, c.due, c.failed) == (2, 0, 0) && embedded(text) == 2,
        "with the lease taken again the timer makes the text: {c:?}"
    );
    let late = "Unrecorded quay";
    fails(s, late).await?;
    let head = s.head().await.must("reading the head")?;
    plug_text(late);
    // Index 12 at 1, armed again and again: every round's record fails.
    for _ in 0..100 {
        losing[12].store(1, Ordering::SeqCst);
        crate::fixture::pause(Duration::from_millis(10)).await;
    }
    let after = s.head().await.must("reading the head")?;
    losing[12].store(0, Ordering::SeqCst);
    let c = until(s, |c| c.due == 0).await?;
    let kept = after == head && c.due == 0 && embedded(late) == 2;
    ensure!(kept, "head {head} to {after}: {c:?}");
    Ok(())
}
