//! A read that meets an unfinished rebuild is refused
//! (`docs/decisions/071-a-rebuild-builds-beside-the-projection.md`).

use lakelands_api::LakeId;
use lakelands_api::engine::{CanonicalEvent, EngineOpener, LakeEngine, OpenMode};
use lakelands_api::location::Location;

use super::{Fails, failing};
use crate::fixture::{
    doors, find_at, get_at, join_all, owner, pattern, pause, read_at, source_record, sourced,
};
use crate::prelude::*;

check!(
    UNTOLD = a_read_that_meets_an_unfinished_rebuild_is_refused,
    "071 (lakelands#2374): a fold of the whole log in place, while it runs and where it stopped before it was told the acts of removal, refuses get, find, query and a read as of an earlier position as rebuilding, on a standby too, while describe and health answer, until the next writer has folded it again; a forgetting on a whole lake refuses no read",
    given
);

/// The harness's engine with a projection that every open for writing
/// finds empty.
struct Emptied(Arc<dyn EngineOpener>);

impl EngineOpener for Emptied {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn log_ends(
        &self,
        at: &Location,
    ) -> lakelands_api::Result<Option<(CanonicalEvent, CanonicalEvent)>> {
        self.0.log_ends(at)
    }
    fn open(&self, at: &Location, mode: OpenMode) -> lakelands_api::Result<Box<dyn LakeEngine>> {
        let engine = self.0.open(at, mode)?;
        if mode == OpenMode::Write {
            engine.projection().clear()?;
        }
        Ok(engine)
    }
    fn open_scratch(&self, at: &Location) -> lakelands_api::Result<Box<dyn LakeEngine>> {
        self.0.open_scratch(at)
    }
}

/// What `store` answers for `key` by `get`, `find`, `query` and a `get`
/// as of `then`: each `Ok` or the refusal.
pub(super) async fn reads(
    store: &dyn LakeStore,
    key: &str,
    then: Position,
) -> [lakelands_api::Result<()>; 4] {
    let (cat, who) = (doors(store), owner(store));
    let ty = TypeName::from("person");
    let query = pattern("person", Some(key), Vec::new(), Projection::Graph);
    [
        cat.get(&who, &ty, get_at(key, None)).await.map(drop),
        cat.find(&who, &ty, find_at(None)).await.map(drop),
        cat.query(&who, query).await.map(drop),
        cat.get(&who, &ty, get_at(key, Some(then))).await.map(drop),
    ]
}

/// Every read of `p1`, forgotten, is refused as rebuilding.
async fn refused(store: &dyn LakeStore, then: Position, when: &str) -> Held {
    let read = reads(store, "p1", then).await;
    ensure!(
        read.iter().all(|r| matches!(
            r.as_ref().err().and_then(Error::situation),
            Some(Situation::Rebuilding { .. })
        )),
        "{when}, a fold not told the forgetting is read as rebuilding, not as it stands: \
         {read:?}"
    );
    Ok(())
}

/// Forget `source`, and `p3` is still read, at the head and as of `then`.
async fn forgotten(store: &dyn LakeStore, source: &str, then: Position) -> Held {
    let act = store.forget_source(&source.into(), None).await;
    act.must("forgetting a source")?;
    let read = reads(store, "p3", then).await;
    ensure!(
        read.iter().all(Result::is_ok),
        "a forgetting on a whole lake refuses no read: {read:?}"
    );
    Ok(())
}

async fn a_read_that_meets_an_unfinished_rebuild_is_refused(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(type_decl(
        "person",
        vec![sourced("name", StorageKind::Text)],
    ))
    .await?;
    for (source, key) in [("crm", "p1"), ("erp", "p3"), ("web", "p4")] {
        let row = source_record("person", key, json!({"name": "Ada"}));
        l.ingest(source, vec![row])
            .await
            .must("ingesting a person")?;
    }
    drop(l);
    let then = store.head().await.must("reading the head")?;
    forgotten(store.as_ref(), "crm", then).await?;

    // The standby tries the lease again only after the writer below has
    // failed its open and the reads are made.
    let as_is: crate::Wrap = Arc::new(|inner| inner);
    let (id, every): (LakeId, _) = (store.lake().clone(), Duration::from_secs(3));
    let (standby, standing) = (given.standby)(id, Seams::default(), every, as_is)
        .await
        .doing("opening a standby beside the writer")?;
    // Its first try is made, and refused, while the writer holds the lease.
    pause(Duration::from_millis(500)).await;
    // The writer opens onto an empty projection, folds the whole log in
    // place, and stops before the fold that is told the forgetting.
    let fails = Fails::default();
    fails[1].store(1, Ordering::SeqCst);
    let faulty = failing(&fails);
    let emptied: crate::Wrap =
        Arc::new(move |inner| faulty(Arc::new(Emptied(inner)) as Arc<dyn EngineOpener>));
    // Held between the two folds, and then stopped there.
    fails[22].store(1, Ordering::SeqCst);
    let opening: crate::fixture::Caller<'_, Held> = Box::pin(async {
        let open = (given.fault)(store, Seams::default(), emptied).await;
        ensure!(
            open.is_err() && fails[1].load(Ordering::SeqCst) == 0,
            "the open whose told fold fails is refused, and it was not: {:?}",
            open.err()
        );
        Ok(())
    });
    let meanwhile: crate::fixture::Caller<'_, Held> = Box::pin(async {
        settles(3_000, Duration::from_millis(10), || async {
            ensure!(fails[22].load(Ordering::SeqCst) == 2, "no fold is held");
            Ok(())
        })
        .await?;
        let read = refused(standby.as_ref(), then, "while it runs").await;
        fails[22].store(0, Ordering::SeqCst);
        read
    });
    for held in join_all(vec![opening, meanwhile]).await {
        held?;
    }

    refused(standby.as_ref(), then, "once it stopped").await?;
    let (cat, who) = (doors(standby.as_ref()), owner(standby.as_ref()));
    let described = cat.describe(&who, read_at(None)).await.map(drop);
    // A server's readiness asks the head.
    let health = standby.head().await.map(drop);
    ensure!(
        described.is_ok() && health.is_ok(),
        "describe and health answer an unfinished rebuild: {described:?}, {health:?}"
    );

    standing.await.must("the standby taking the lease")?;
    settles(3_000, Duration::from_millis(10), || async {
        let read = reads(standby.as_ref(), "p1", then).await;
        let found = cat.find(&who, &"person".into(), find_at(None)).await;
        let found = match found.must("finding every person")?.data {
            Found::Records { rows, .. } => rows.len(),
            Found::Groups { .. } => 0,
        };
        ensure!(
            matches!(read[1], Ok(())) && matches!(read[2], Ok(())) && found == 2,
            "the next writer folds the lake again and p1 is gone: {read:?}, {found} found"
        );
        Ok(())
    })
    .await?;
    forgotten(standby.as_ref(), "web", then).await
}
