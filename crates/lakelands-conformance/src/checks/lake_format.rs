//! A host reads a lake's log format before it opens it
//! (`lakelands_store::lake_format`, lakelands#2029).
use crate::conformance::ImportedLake;
use crate::conformance::Lines;
use crate::conformance::prelude::*;
use lakelands_api::LakeId;
use lakelands_api::engine::OpenMode;
use lakelands_api::error::Situation;
use lakelands_api::event::{Event, EventId, LOG_FORMAT_VERSION, OLDEST_LOG_FORMAT};
use lakelands_api::seam::Seams;

check!(
    LAKE_FORMAT_READ = a_lakes_log_format_is_read_before_an_open_and_nothing_is_made,
    "054, lakelands#2029: the log format of a lake is read before an open, with no lease and nothing written: a lake written by this release answers the format of its last event; a kept lake of an older format this release reads answers that number, and the number of the format its writer's open carries it up to once that open has; a lake that is not there answers none, again after the answer; and a lake whose last event is in a format this release does not read is refused as `log_format` naming the number it is in and the formats this release reads",
    given
);

fn no<T: std::fmt::Display>(e: T) -> Failure {
    Failure::new(format!("reading the lake: {e}"))
}

async fn a_lakes_log_format_is_read_before_an_open_and_nothing_is_made(
    store: Store,
    given: Given,
) -> Held {
    let writes = u64::from(LOG_FORMAT_VERSION);
    let seams = Seams::default;
    let lake = store.lake().clone();
    Lake::of(store.as_ref())
        .declare(crate::conformance::fixture::type_of("note", &[]))
        .await?;
    let found = (given.format)(lake.clone(), None, seams());
    ensure!(
        found.as_ref().ok() == Some(&Some(writes)),
        "a lake this release wrote answers format {writes}; it answered {found:?}"
    );

    let absent = LakeId::from("no-such-lake");
    for _ in 0..2 {
        let found = (given.format)(absent.clone(), None, seams());
        ensure!(
            found.as_ref().ok() == Some(&None),
            "a lake that is not there answers none; it answered {found:?}"
        );
    }

    let kept = 27_u64;
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../docs/log-format/lakes/{kept}"));
    let name = LakeId::from(format!("kept{kept}"));
    let keys =
        super::erasable::Keys::from_file(&dir.join(format!("keys/{name}.keys.json")), &name)?;
    let with = super::erasable::with(&std::sync::Arc::new(keys));
    let imported = (given.import)(dir, name.clone(), None, with.clone()).await;
    let ImportedLake {
        store: old,
        writer,
        location,
    } = imported.map_err(no)?;
    let found = (given.format)(name.clone(), Some(location.clone()), with.clone());
    ensure!(
        found.as_ref().ok() == Some(&Some(kept)),
        "the kept lake of format {kept} answers {kept}; it answered {found:?}"
    );
    let carried = writer(old, with.clone()).await.map_err(no)?;
    let found = (given.format)(name, Some(location), with);
    ensure!(
        found.as_ref().ok() == Some(&Some(writes)),
        "the kept lake a writer's open carried up answers {writes}; it answered {found:?}"
    );
    drop(carried);

    // Another release's writer follows: its `lease_taken` after the tip, in
    // the format after this release's.
    let events = log_events(store.as_ref()).await?;
    let (Some(taken), Some(last)) = (
        events
            .iter()
            .find(|e| matches!(e.body, EventBody::LeaseTaken { .. })),
        events.last(),
    ) else {
        return Err(Failure::new("the lake's log holds its `lease_taken`"));
    };
    let (template, known_at, other) = (taken.clone(), last.known_at, LOG_FORMAT_VERSION + 1);
    let line: Lines = Box::new(move |(tip, prev), fence| {
        let (position, holder) = (tip.next(), "another release".into());
        let event = Event {
            v: other,
            position,
            id: EventId(format!("{:032x}", position.0)),
            prev,
            known_at,
            fence,
            body: EventBody::LeaseTaken { fence, holder },
            ..template.clone()
        };
        (vec![crate::conformance::fixture::canonical_line(event)], 0)
    });
    let c = (given.continued)(Some(store), lake.clone(), line, OpenMode::Read, seams());
    c.await.doing("continuing the lake below the store")?;
    let found = (given.format)(lake.clone(), None, seams());
    let want = Situation::LogFormat {
        lake: lake.as_str().to_owned(),
        found: other.into(),
        reads: writes,
        oldest: Some(OLDEST_LOG_FORMAT.into()),
    };
    ensure!(
        found.as_ref().err().and_then(Error::situation) == Some(&want),
        "a lake whose last event is in format {other} is refused as {want:?}; it answered {found:?}"
    );
    Ok(())
}
