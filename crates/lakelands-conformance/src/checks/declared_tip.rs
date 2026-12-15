//! The type declarations at the log's tip (lakelands#2163): a host that
//! opens a writer after an unclean stop reads them before the open through
//! a read-only door that folds only the log's tail over the projection's
//! declarations, as the writer's own open folds that tail.

use lakelands_api::engine::{Declared, EngineOpener, OpenMode};
use lakelands_api::event::EventBody;
use lakelands_api::write::{Declaration, Migration};

use super::stranded::{tick, tick_at};
use crate::fixture::{appended_below, field, type_decl, value_type};
use crate::prelude::*;
use crate::{DeclaredAtTip, Given};

check!(
    DECLARED_AT_TIP = the_declarations_at_the_tip_fold_only_the_tail,
    "lakelands#2163: after an unclean stop that left the projection behind the log by two `declared` events, the read-only door for the declarations at the log's tip answers those a full fold of the log gives, folding the two events of the tail and not the log; it writes nothing, and its answer begins at the projection's position and ends at the log's tip",
    given
);

check!(
    DECLARED_AT_TIP_MIGRATED = the_declarations_at_the_tip_fold_a_migrated_tail,
    "lakelands#2163: with a `migrated` event in the tail, after a `declared` one, the declarations at the log's tip are those a full fold gives, the migrated type in its new shape and at its new version, and only the two events of the tail are folded",
    given
);

check!(
    DECLARED_AT_TIP_VALUE_TYPE = the_declarations_at_the_tip_fold_a_value_type_migrated_tail,
    "lakelands#2163: with a `value_type_migrated` event in the tail, after the `declared` one of the value type, the declarations at the log's tip are those a full fold gives, the value type at its new version, and only the two events of the tail are folded",
    given
);

check!(
    DECLARED_AT_TIP_BESIDE_WRITER = the_declarations_at_the_tip_are_read_beside_a_writer,
    "lakelands#2163: while a writer holds the lake's lease the door answers the declarations at the log's tip, as the writer has them, folding no event once the writer has folded the tail; before the writer's open it folds the tail alone",
    given
);

/// How many `tick` records the lake holds before the tail: the log is
/// longer than the tail by far.
const BEFORE: u64 = 30;

/// A lake that declared `tick` and holds `BEFORE` records of it, closed
/// for the tail to be appended below it in `OpenMode::Read`.
async fn base(store: &Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(tick(&[])).await?;
    for n in 0..BEFORE {
        tick_at(&l, &format!("k{n}"), "m", n, 1 + (n % 27) as u32).await?;
    }
    Ok(())
}

fn declares(name: &str) -> EventBody {
    EventBody::Declared {
        declaration: Declaration::Type(type_decl(name, vec![field("a", StorageKind::Text)])),
        schema_hash: None,
        version: 1,
        with_the_set: false,
    }
}

fn migrates() -> EventBody {
    let to = tick(&[field("extra", StorageKind::Text)]);
    EventBody::Migrated {
        migration: Migration::to(to),
        schema_hash: "tip".to_owned(),
        version: 2,
        report_id: "tip".to_owned(),
        rekeyed: Vec::new(),
    }
}

fn declares_value_type() -> EventBody {
    EventBody::Declared {
        declaration: Declaration::ValueType(value_type("grade", StorageKind::Text)),
        schema_hash: None,
        version: 1,
        with_the_set: false,
    }
}

fn migrates_value_type() -> EventBody {
    EventBody::ValueTypeMigrated {
        declaration: value_type("grade", StorageKind::Text),
        version: 2,
        renames: Vec::new(),
        report_id: "tip".to_owned(),
        types: Vec::new(),
    }
}

/// Whether `d` declares the type `name`.
fn is_type(d: &Declared, name: &str) -> bool {
    matches!(&d.declaration, Declaration::Type(t) if t.name.as_str() == name)
}

/// The declarations, in one order, as text.
fn sorted(declared: &[Declared]) -> Vec<String> {
    let mut out: Vec<String> = (declared.iter())
        .map(|d| serde_json::to_string(d).unwrap_or_default())
        .collect();
    out.sort();
    out
}

/// The declarations the lake holds, read through `opener` as a full fold
/// of the log leaves them.
fn held(opener: &dyn EngineOpener, at: &lakelands_api::Location) -> Result<Vec<Declared>, Failure> {
    let engine = opener.open(at, OpenMode::Read);
    let engine = engine.doing("opening the lake to read")?;
    let view = engine.view(None).doing("reading the projection")?;
    view.declarations().doing("reading the declarations")
}

/// Appends `tail` below `store` with the projection left behind it, and
/// asks the door; the lake is closed again for the door to be asked.
async fn tipped(
    store: Store,
    given: &Given,
    tail: Vec<EventBody>,
) -> Result<(Store, DeclaredAtTip, u64), Failure> {
    base(&store).await?;
    let before = store.head().await.must("reading the head")?;
    let n = tail.len() as u64;
    let store = appended_below(store, given, tail, OpenMode::Read).await?;
    let location = given.location.clone();
    let location = location.ok_or_else(|| Failure::new("the harness names the lake's location"))?;
    let tip = (given.tip)(location, Seams::default()).await;
    let tip = tip.doing("asking for the declarations at the tip")?;
    ensure!(
        tip.events == n && tip.through.map(|p| p.0) == Some(before.0 + n),
        "the door folded {} events through {:?} where the tail holds {n}, through {}, \
         the log being {} events long",
        tip.events,
        tip.through,
        before.0 + n,
        before.0 + 1 + n
    );
    ensure!(
        tip.from.is_some_and(|p| p.0 <= before.0),
        "the door began from {:?}, at or before the log's end before the tail, {before}",
        tip.from
    );
    Ok((store, tip, n))
}

/// The door's declarations are those a full fold gives: the writer's
/// open folds the tail, and its projection is read beside it.
async fn agrees(store: Store, tip: &DeclaredAtTip, given: &Given) -> Result<Store, Failure> {
    let (store, opener, location) = super::stored_form::below(store, given).await?;
    let full = held(opener.as_ref(), &location)?;
    ensure!(
        sorted(&full) == sorted(&tip.declared),
        "the declarations at the tip are {:?}, and a full fold of the log gives {:?}",
        sorted(&tip.declared),
        sorted(&full)
    );
    Ok(store)
}

async fn the_declarations_at_the_tip_fold_only_the_tail(store: Store, given: Given) -> Held {
    let tail = vec![declares("note"), declares("memo")];
    let (store, tip, _) = tipped(store, &given, tail).await?;
    ensure!(
        tip.declared.iter().any(|d| is_type(d, "memo")),
        "the door's declarations hold the tail's `memo`"
    );
    agrees(store, &tip, &given).await?;
    Ok(())
}

async fn the_declarations_at_the_tip_fold_a_migrated_tail(store: Store, given: Given) -> Held {
    let tail = vec![declares("note"), migrates()];
    let (store, tip, _) = tipped(store, &given, tail).await?;
    let ticks = tip.declared.iter().filter(|d| is_type(d, "tick"));
    ensure!(
        ticks.clone().any(|d| d.version == 2),
        "the door's `tick` is at the migration's version 2, as the tail has it"
    );
    agrees(store, &tip, &given).await?;
    Ok(())
}

async fn the_declarations_at_the_tip_fold_a_value_type_migrated_tail(
    store: Store,
    given: Given,
) -> Held {
    let tail = vec![declares_value_type(), migrates_value_type()];
    let (store, tip, _) = tipped(store, &given, tail).await?;
    let grade =
        |d: &&Declared| matches!(&d.declaration, Declaration::ValueType(v) if v.name == "grade");
    ensure!(
        tip.declared.iter().filter(grade).any(|d| d.version == 2),
        "the door's `grade` is at the migration's version 2, as the tail has it"
    );
    agrees(store, &tip, &given).await?;
    Ok(())
}

async fn the_declarations_at_the_tip_are_read_beside_a_writer(store: Store, given: Given) -> Held {
    let (store, tip, _) = tipped(store, &given, vec![declares("note"), declares("memo")]).await?;
    // The writer's open folds the tail and holds the lease from here on.
    let store = agrees(store, &tip, &given).await?;
    let location = given
        .location
        .clone()
        .ok_or_else(|| Failure::new("a location"))?;
    let again = (given.tip)(location, Seams::default()).await;
    let again = again.doing("asking beside the writer")?;
    ensure!(
        again.events == 0 && sorted(&again.declared) == sorted(&tip.declared),
        "beside the writer that folded the tail the door folded {} events and answered {:?}, \
         where it answered {:?} before",
        again.events,
        sorted(&again.declared),
        sorted(&tip.declared)
    );
    drop(store);
    Ok(())
}
