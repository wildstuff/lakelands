//! The report a preflight answers and the act takes up again, one for
//! purge, removal and forgetting (099, 116): its id, the window it names,
//! the staleness that refuses it, and what a principal is told of the types
//! it is not shown. A principal's id is the digest of the rows it is shown;
//! the act digests its whole selection, so a hidden row in it makes the id
//! stale: an id never lets the act take a row its principal was not shown.

use std::collections::BTreeSet;

use lakelands_api::engine::ProjectionView;
use lakelands_api::error::Case;
use lakelands_api::record::StoredRecord;
use lakelands_api::write::{Declaration, Selection};
use lakelands_api::{Error, FieldName, Position, RecordKey, Result, SourceId, Timestamp, TypeName};
use lakelands_core::canonical::sha256_hex;
use lakelands_core::sight::Sight;

use crate::forget::named_now;
use crate::lake::Lake;
use crate::ontology::Ontology;

/// The act a report is of, which names the refusal of a stale one.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Act {
    Purge,
    Remove,
    Forget,
}

impl Act {
    /// The refusal of an id that is not of this act at its position.
    pub(crate) fn stale(self) -> Error {
        Error::invalid(match self {
            Act::Purge => Case::PurgeReportStale,
            Act::Remove => Case::RemoveReportStale,
            Act::Forget => Case::ForgetReportStale,
        })
    }
}

/// The view of `lake` at `through`, a report's position, as the report
/// read it: a type the head keeps the current state of alone is read
/// where it is unchanged since, and a read of one changed since makes the
/// report `act`'s stale one, as any move under it does (137).
pub(crate) fn then(
    lake: &Lake,
    through: Position,
    act: Act,
) -> Result<Box<dyn ProjectionView + '_>> {
    crate::reads::reported(lake, lake.engine.view(Some(through))?, act)
}

/// The stretch of the log an act takes.
#[derive(Clone, Debug)]
pub(crate) enum Window {
    /// No report: everything the selection takes.
    Whole,
    /// A report read at `through`, and the digest of what it selected.
    Report { through: Position, digest: String },
    /// An act the log began at `at`, taken up again.
    Act { at: Position },
}

/// A report's id: the position it was read at, then the digest of `of`.
pub(crate) fn id(through: Position, of: &serde_json::Value) -> String {
    crate::writes::report_named(Some(through), of.clone())
}

/// The window an id names; a string that is not one is stale.
pub(crate) fn window_of(id: &str, act: Act) -> Result<Window> {
    let (through, digest) = crate::writes::named(id).ok_or_else(|| act.stale())?;
    let digest = digest.to_owned();
    Ok(Window::Report { through, digest })
}

/// The position a report's window was read at, refused stale where the
/// log has not reached it at `head`: no report this lake can read, not the
/// engine's out-of-range.
pub(crate) fn through(
    window: &Window,
    head: Option<Position>,
    act: Act,
) -> Result<Option<Position>> {
    match window {
        Window::Report { through, .. } if *through > head.unwrap_or(Position::GENESIS) => {
            Err(act.stale())
        }
        Window::Report { through, .. } => Ok(Some(*through)),
        Window::Whole | Window::Act { .. } => Ok(None),
    }
}

/// Refuse a report's window stale where what the act selects at its
/// position, `of`, is not what the report digested.
pub(crate) fn same(window: &Window, of: &serde_json::Value, act: Act) -> Result<()> {
    match window {
        Window::Report { digest: d, .. } if sha256_hex(of) != *d => Err(act.stale()),
        _ => Ok(()),
    }
}

/// The rows a report selected, each by its type, key and the position that
/// made it, and whether the act retires it, in one order whatever order
/// they were read in. A row is named, not only its position: one write
/// makes rows of several types, and a digest of positions alone would let
/// a row it is not shown pass as one it is.
pub(crate) fn rows<'a>(
    rows: impl IntoIterator<Item = (&'a StoredRecord, bool)>,
) -> Vec<(&'a TypeName, &'a RecordKey, u64, bool)> {
    let set: BTreeSet<_> = (rows.into_iter())
        .map(|(r, retires)| (&r.ty, &r.key, r.made.0, retires))
        .collect();
    set.into_iter().collect()
}

/// Whether the act on `source` naming no type may reach a type the
/// principal of `s` is not shown, by the grant and the declaration alone,
/// never by rows (116). A selection of what was written before a time
/// reaches only the types declared before it, under their names now; one
/// of no delivery, or of what was seen before the first instant a
/// `seen_at` may state, reaches none. No declaration bounds a delivery's
/// windows or a stated `seen_at`, so any other is judged as a purge is.
pub(crate) fn beyond_sight(
    lake: &Lake,
    (s, ontology, view): (&Sight<'_>, &Ontology, &dyn ProjectionView),
    source: &SourceId,
    selection: Option<&Selection>,
) -> Result<bool> {
    let hidden: Vec<TypeName> = (crate::purge::may_bring(ontology, source)?.into_iter())
        .filter(|t| s.ty(t).is_err())
        .collect();
    let t = match selection {
        Some(Selection::Deliveries(ds)) if ds.is_empty() => return Ok(false),
        Some(Selection::SeenBefore(t)) if !Timestamp(t.0 - 1).in_years() => return Ok(false),
        Some(Selection::WrittenBefore(t)) if !hidden.is_empty() => t,
        _ => return Ok(!hidden.is_empty()),
    };
    let Some(at) = lake.position_through(Timestamp(t.0 - 1), view.position())? else {
        return Ok(false);
    };
    let then = Ontology::at(lake.engine.view(Some(at))?.as_ref())?;
    let renames = lake.renames(Some(view))?;
    let no_field = FieldName::from("");
    let reached: BTreeSet<TypeName> = (then.declared_and_withdrawn().into_iter())
        .filter_map(|d| match d.declaration {
            Declaration::Type(decl) => Some(named_now(&renames, at, &decl.name, &no_field).0),
            _ => None,
        })
        .collect();
    Ok(hidden.iter().any(|t| reached.contains(t)))
}
