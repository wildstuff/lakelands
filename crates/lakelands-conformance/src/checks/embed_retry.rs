//! An embedding that failed for an outage is asked again by the lake
//! itself, a refusal never
//! (`docs/decisions/136-the-lake-finishes-the-fields-a-declaration-makes-due-by-itself.md`).
//!
//! The suite's backend fails an unplugged text as unavailable and refuses
//! an `UNREACHABLE` one for good. A retry runs at `bind_embed`, at a
//! writer's open with a backend and on a timer while the lake is open and
//! bound; the timer check shortens it through the lake's `Limits`.
//! `vector_coverage` counts the failed texts as
//! `failed`, a part of `due`, throughout.

use lakelands_api::location::Limits;
use lakelands_api::read::VectorCoverage;

use super::embeddings::{notes_by, reopen_failed, with_embedder};
use crate::backing::{EMBED_MODEL, UNREACHABLE, embedded, plug_text, unplug_text};
use crate::prelude::*;

check! { EMBED_RETRIED_AT_BIND = a_bind_asks_again_for_an_embedding_that_failed_for_an_outage, "136 (lakelands#2238, lakelands#2266): an embedding that failed as unavailable is asked again at `bind_embed`, all of them once the backend serves; a retry that fails again appends nothing; a text refused for good is never asked again; `vector_coverage` counts the failed ones as `failed`, never more than `due`, and none once the backend serves", embedding }
check! { EMBED_RETRIED_ON_TIMER = an_open_lake_asks_again_on_its_timer_and_a_writers_open_asks_too, "136 (lakelands#2238): a writer's open with a backend asks again for an embedding that failed for an outage, and an open lake bound to a backend asks again on its timer, with no bind and no open, until `failed` and `due` are 0", given }

/// The coverage of `note.vec`, held to `failed <= due`.
async fn vec_cov(store: &dyn LakeStore) -> Result<VectorCoverage, Failure> {
    let c = store.vector_coverage(&"note".into()).await;
    let c = c.must("asking vector_coverage of `note`")?;
    let vec = c.into_iter().find(|c| c.field.as_str() == "vec");
    let vec = vec.ok_or_else(|| Failure::new("`vec` in the coverage of `note`"))?;
    ensure!(
        vec.failed <= vec.due,
        "`failed` is a part of `due`: coverage {vec:?}"
    );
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
        "three notes failed for an outage and one was refused for good: (embedded, due, failed, \
         refused) is (0, 3, 3, 1), and coverage answered {c:?}"
    );
    // Bound again while the backend is still away: it is asked, it fails,
    // and the failure recorded stands, with nothing appended.
    let head = s.head().await.must("reading the head")?;
    s.bind_embed(backing::embedder())
        .must("binding the suite's backend")?;
    for _ in 0..600 {
        if out.iter().all(|t| embedded(t) >= 2) {
            break;
        }
        crate::fixture::pause(Duration::from_millis(50)).await;
    }
    crate::fixture::pause(Duration::from_millis(300)).await;
    let after = s.head().await.must("reading the head")?;
    let sent: Vec<usize> = out.iter().map(|t| embedded(t)).collect();
    let c = vec_cov(s).await?;
    ensure!(
        sent == [2, 2, 2] && after == head && c.failed == 3,
        "a bind asks again once for each text that failed, and a retry that fails again appends \
         nothing: the texts were sent {sent:?} times, the head moved from {head} to {after}, and \
         coverage answered {c:?}"
    );
    for t in out {
        plug_text(t);
    }
    s.bind_embed(backing::embedder())
        .must("binding the suite's backend again")?;
    let c = until(s, |c| c.due == 0).await?;
    let sent: Vec<usize> = out.iter().map(|t| embedded(t)).collect();
    ensure!(
        (c.embedded, c.due, c.failed, c.refused) == (3, 0, 0, 1) && sent == [3, 3, 3],
        "once the backend serves, a bind makes every failed text: (embedded, due, failed, \
         refused) is (3, 0, 0, 1), and coverage answered {c:?}; the texts were sent {sent:?} \
         times"
    );
    ensure!(
        embedded(&refused) == asked_refused,
        "a text refused for good is never asked again: it was sent {asked_refused} times at its \
         write and {} times after two binds",
        embedded(&refused)
    );
    Ok(())
}

async fn an_open_lake_asks_again_on_its_timer_and_a_writers_open_asks_too(
    store: Store,
    given: Given,
) -> Held {
    let reopen = given.reopen;
    let bound = || with_embedder(Some(backing::embedder()));
    let store = reopen(store, bound())
        .await
        .map_err(|e| reopen_failed("with the suite's embedding backend", e))?;
    Lake::of(store.as_ref())
        .declare(notes_by(&["title"], EMBED_MODEL, 2))
        .await?;
    let first = "Timer quay at open";
    unplug_text(first);
    Lake::of(store.as_ref())
        .upsert("note", "a", json!({"title": first}))
        .await?;
    let c = vec_cov(store.as_ref()).await?;
    ensure!(
        c.failed == 1 && embedded(first) == 1,
        "a write whose text fails for an outage records the failure: coverage {c:?}"
    );
    plug_text(first);
    let store = reopen(store, bound())
        .await
        .map_err(|e| reopen_failed("with the backend serving", e))?;
    let c = until(store.as_ref(), |c| c.due == 0).await?;
    ensure!(
        c.failed == 0 && c.embedded == 1 && embedded(first) == 2,
        "a writer's open with a backend asks again for the text that failed, once: coverage \
         {c:?}, the text sent {} times",
        embedded(first)
    );
    let short = Limits {
        embed_retry_first_ms: 100,
        embed_retry_max_ms: 5_000,
        ..limits()
    };
    let store = (given.relimit)(store, bound(), short)
        .await
        .map_err(|e| reopen_failed("with a short retry timer", e))?;
    let later = ["Timer quay later one", "Timer quay later two"];
    for (i, t) in later.iter().enumerate() {
        unplug_text(t);
        Lake::of(store.as_ref())
            .upsert("note", &format!("t{i}"), json!({"title": t}))
            .await?;
    }
    let c = vec_cov(store.as_ref()).await?;
    ensure!(
        c.failed == 2,
        "two writes whose texts fail for an outage leave two failed: coverage {c:?}"
    );
    for t in later {
        plug_text(t);
    }
    let c = until(store.as_ref(), |c| c.due == 0).await?;
    let sent: Vec<usize> = later.iter().map(|t| embedded(t)).collect();
    ensure!(
        (c.embedded, c.due, c.failed) == (3, 0, 0) && sent.iter().all(|n| *n >= 2),
        "with no bind and no open, the lake's timer asks again for the texts that failed once \
         the backend serves: (embedded, due, failed) is (3, 0, 0), and coverage answered {c:?}; \
         the texts were sent {sent:?} times"
    );
    Ok(())
}
