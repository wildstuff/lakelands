//! The erase of one record's, one field's or one quarantined row's values
//! (`docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`):
//! the host's act, under the writer's lock, one append. It is a removal
//! that names no source: [`Removal`] selects and takes for it, the fold
//! redacts by it, and the restate a removal owes restates it, so there is
//! no second walk and no second retirement path. It never retires.

use std::collections::{BTreeMap, BTreeSet};

use lakelands_api::error::{Case, Missing, Situation};
use lakelands_api::event::EventBody;
use lakelands_api::id::KeyId;
use lakelands_api::quarantine::ClosedWhy;
use lakelands_api::write::{Breach, EraseReport, RecordField, RemovedField, Selection};
use lakelands_api::{Error, FieldName, Position, Result, SourceId, TypeName};

use crate::forget::{count, counted, named_now};
use crate::lake::{Lake, Writer, owing_now};
use crate::log::Draft;
use crate::ontology::Ontology;
use crate::quarantine::{by_id, close_of};
use crate::remove::{Fixed, Removal, chain, keys_of, owner, takeable};

/// An apart key with its source: two sources' key ids may be the same.
type Apart = (SourceId, KeyId);

/// A field's erased versions, and the apart keys each value was sealed
/// under.
type Taken = (u64, Vec<Vec<Apart>>);

/// What the act takes, as the walk tallies it.
#[derive(Default)]
struct Tally {
    versions: Vec<u64>,
    fields: BTreeMap<(TypeName, FieldName), Taken>,
    sources: BTreeSet<SourceId>,
    inside: BTreeSet<Apart>,
    outside: BTreeSet<Apart>,
}

/// The erase of `selection` on `w`, or, on a `preflight`, its report with
/// nothing appended; and the positions whose backed fields settle after.
/// It finishes the earlier acts over `selection` first. One that cannot be
/// finished is the answer where this call has nothing left to take; where
/// it has, the act is made, and is unfinished for as long as that one is.
pub(crate) fn erase(
    lake: &Lake,
    w: &mut Writer,
    selection: &Selection,
    (shredded, id, preflight): (bool, Option<&str>, bool),
) -> Result<(EraseReport, BTreeSet<Position>)> {
    let (repeated, unfinished) = match preflight {
        true => (Vec::new(), None),
        false => match finish_repeat(lake, w, selection) {
            Ok(acts) => (acts, None),
            Err(e) => (Vec::new(), Some(e)),
        },
    };
    let view = lake.engine.view(None)?;
    let missing = |name: &TypeName| Error::NotFound {
        missing: Missing::Type { name: name.clone() },
    };
    let entry = match selection {
        // The lake's own bookkeeping is no host's to erase: a `sys.` type
        // is refused as an unreadable one is.
        Selection::Record { ty, .. } if ty.as_str().starts_with("sys.") => return Err(missing(ty)),
        Selection::Record { ty, .. } => w.ontology.ty(ty).map(|_| None)?,
        Selection::Quarantined(id) => Some(view.quarantined(&by_id(id))?.pop().ok_or_else(
            || Error::NotFound {
                missing: Missing::Quarantined { id: id.clone() },
            },
        )?),
        _ => return Err(Error::invalid(Case::EraseSelection)),
    };
    let at = crate::writes::position_after(w, 0);
    let renames = lake.renames(Some(view.as_ref()))?;
    let mut act = Removal {
        at,
        source: owner(selection),
        selection: selection.clone(),
        before: None,
        keys: Vec::new(),
        apart: Vec::new(),
        fixed: Fixed::of(&w.ontology, &renames, at),
        chain: None,
        owners: Vec::new(),
    };
    act.chain = chain(lake, view.as_ref(), &act)?;
    let earlier = crate::remove::earlier(lake, view.as_ref())?;
    let t = walk(lake, &w.ontology, &act, &renames, &earlier)?;
    let apart = apart_of(lake, &t)?;
    let report = report_of(w, view.as_ref(), selection, &t, &apart)?;
    let mut report = EraseReport {
        quarantined: entry
            .as_ref()
            .filter(|q| q.closed.is_none())
            .map(|q| q.id.clone()),
        ..report
    };
    if shredded && report.unshredded > 0 {
        let count = report.unshredded;
        return Err(Error::invalid(Case::EraseNotShredded { count }));
    }
    let token_of = |at: Position, versions: &[u64]| {
        let digest = serde_json::json!({"erase": selection, "versions": versions});
        crate::preflight::id(Position(at.0.saturating_sub(1)), &digest)
    };
    let token = token_of(at, &t.versions);
    let erased = report.fields.iter().any(|f| f.redacted > 0);
    let nothing = !erased && report.quarantined.is_none();
    let again = unfinished.is_some();
    if let Some(e) = unfinished.filter(|_| nothing) {
        return Err(e);
    }
    if let Some(id) = id.filter(|id| *id != token) {
        // The report id an act in the log was made under repeats it.
        let mut made = false;
        for act in repeated.iter().filter(|_| nothing) {
            let t = walk(lake, &w.ontology, act, &renames, &earlier)?;
            made |= token_of(act.at, &t.versions) == id;
        }
        if !made {
            return Err(Error::invalid(Case::EraseReportStale));
        }
    }
    if preflight || nothing {
        report.report_id = token;
        if !erased {
            report.quarantined = None;
        }
        return Ok((report, BTreeSet::new()));
    }
    let now = lake.clock(w);
    let mut drafts = vec![Draft::system(
        now,
        EventBody::ValuesErased {
            selection: selection.clone(),
            keys: Vec::new(),
            apart: ids(&apart),
        },
    )];
    // An open entry the act empties is closed `removed` in the same append.
    drafts.extend(
        entry
            .filter(|q| q.closed.is_none())
            .map(|q| Draft::system(now, close_of(&q, ClosedWhy::Removed))),
    );
    drop(view);
    // Its keys are doomed before the append, so a window from here on
    // takes a new one, and destroyed once it is durable: a crash between
    // leaves the act owed, whose finish destroys them (126).
    for (source, k) in &apart {
        lake.keys.doom(source, std::slice::from_ref(k));
    }
    // Once the act is in the log, whatever stops the rest of it says so.
    let mut logged = None;
    let (appended, last) = (|| {
        let appended = lake.append(w, drafts)?;
        let last = appended.last().map_or(at, |e| e.position);
        logged = Some(last);
        lake.destroy_apart_of(&apart, last)?;
        let view = lake.engine.view(None)?;
        let mut restate = lake.restate_for_act(view.as_ref(), &act)?;
        drop(view);
        while let crate::lake::scrub::Stepped::More = lake.step_act(w, &mut restate, at)? {}
        if again {
            finish_repeat(lake, w, selection)?;
        }
        Ok((appended, last))
    })()
    .map_err(|cause: Error| {
        // An append that landed unfolded is in the log through the tip, and
        // an earlier act's failure is the cause of this one's.
        let at = match cause.situation() {
            Some(Situation::ActUnfinished { at, .. }) if logged.is_none_or(|l| l == *at) => None,
            Some(Situation::NotFolded { .. }) => w.tip.as_ref().map(|t| t.0),
            _ => logged,
        };
        match at {
            Some(at) => {
                let cause = Box::new(cause);
                Error::unavailable(Situation::ActUnfinished { at, cause })
            }
            None => cause,
        }
    })?;
    report.position = last;
    report.log_events = last.0;
    report.report_id = token;
    let mut own: BTreeSet<Position> = appended.iter().map(|e| e.position).collect();
    own.extend(owing_now());
    Ok((report, own))
}

/// Finish the acts the log holds over `selection` as their repeat does:
/// destroy the keys they left and make the restate they owe, appending
/// nothing. Those acts.
pub(crate) fn finish_repeat(
    lake: &Lake,
    w: &mut Writer,
    selection: &Selection,
) -> Result<Vec<Removal>> {
    let view = lake.engine.view(None)?;
    let earlier = crate::remove::earlier(lake, view.as_ref())?;
    let acts: Vec<Removal> = (earlier.iter())
        .filter(|a| a.selection == *selection)
        .cloned()
        .collect();
    for act in &acts {
        let act = crate::remove::owned(lake, view.as_ref(), act.clone(), &earlier, None)?;
        lake.destroy_apart_of(&act.apart_keys(), act.at)?;
    }
    let listed = crate::remove::removed_list(view.as_ref(), &Default::default())?;
    let owed = |a: &&Removal| listed.get(&a.at).is_some_and(|s| s == "owed");
    if let Some(at) = acts.iter().rfind(owed).map(|a| a.at)
        && let Some(mut restate) = lake.restate_owed(view.as_ref())?
    {
        drop(view);
        while let crate::lake::scrub::Stepped::More = lake.step_act(w, &mut restate, at)? {}
    }
    Ok(acts)
}

/// What `act` takes of the log before it, as the walk tallies it.
fn walk(
    lake: &Lake,
    o: &Ontology,
    act: &Removal,
    renames: &[lakelands_api::principal::Renamed],
    earlier: &[Removal],
) -> Result<Tally> {
    let at = act.at;
    let earlier: Vec<&Removal> = earlier.iter().filter(|r| r.at < at).collect();
    let mut t = Tally::default();
    'walk: for page in lake.pages(Position::GENESIS) {
        for e in page? {
            if e.position >= at {
                break 'walk;
            }
            let sealed = match &e.body {
                EventBody::RecordQuarantined { sealed, .. } => sealed.as_ref(),
                _ => e.sealed.as_ref(),
            };
            let apart: Vec<Apart> = (e.source.iter())
                .flat_map(|s| sealed.into_iter().flat_map(keys_of).map(move |k| (s, k)))
                .filter(|(_, k)| k.0)
                .map(|(s, k)| (s.clone(), k.1))
                .collect();
            // A key any write outside the selection names stays (126).
            if !act.selects(&e) {
                t.outside.extend(apart);
                continue;
            }
            let under = |f: &FieldName| match sealed {
                Some(s) if s.fields.contains(f) => apart.clone(),
                _ => Vec::new(),
            };
            let before = earlier.iter().filter(|r| r.selects(&e));
            let (ty, written): (&TypeName, Vec<&FieldName>) = match &e.body {
                // Every cell of a quarantined version, sealed or not (085).
                EventBody::RecordQuarantined { ty, cells, .. } if before.count() == 0 => {
                    let boxed = sealed.map_or(&[][..], |s| &s.fields);
                    let mut all: Vec<&FieldName> = cells.keys().chain(boxed).collect();
                    all.sort();
                    all.dedup();
                    (ty, all)
                }
                EventBody::RecordIngested { ty, patch, .. }
                | EventBody::RecordUpserted { ty, patch, .. } => {
                    let boxed = sealed
                        .filter(|s| s.boxed.is_some())
                        .map_or(&[][..], |s| &s.fields);
                    let plain = patch.iter().filter(|(_, v)| !v.is_null()).map(|(f, _)| f);
                    let decl = o.ty(ty).ok();
                    let earlier: Vec<&Removal> =
                        earlier.iter().copied().filter(|r| r.selects(&e)).collect();
                    let by = |r: &&Removal, f: &FieldName| r.takes(e.position, ty, f);
                    let gone = |f: &FieldName| decl.is_some_and(|d| takeable(d, f));
                    let earlier = |f: &FieldName| earlier.iter().any(|r| by(r, f));
                    // A value it leaves standing keeps the key that seals it:
                    // a box's other member, or a field the erase does not take.
                    let sealed = sealed.map_or(&[][..], |s| &s.fields);
                    if sealed
                        .iter()
                        .any(|f| !gone(f) || !(by(&act, f) || earlier(f)))
                    {
                        t.outside.extend(apart.iter().cloned());
                    }
                    let taken = |f: &&FieldName| gone(f) && by(&act, f) && !earlier(f);
                    (ty, plain.chain(boxed).filter(taken).collect())
                }
                _ => continue,
            };
            t.inside.extend(apart.iter().cloned());
            t.versions.push(e.position.0);
            t.sources.extend(e.source.clone());
            for f in written {
                let (ty, f) = named_now(renames, e.position, ty, f);
                let tally = t.fields.entry((ty, f.clone())).or_default();
                tally.0 += 1;
                tally.1.push(under(&f));
            }
        }
    }
    Ok(t)
}

/// The apart keys the tally `t` lets an act take: each a selected write
/// names where it seals no value the act leaves standing (115, 126). The
/// one rule, as the act runs and as its keys' sources are read after it.
fn taken(t: &Tally) -> impl Iterator<Item = &Apart> {
    t.inside.difference(&t.outside)
}

/// The apart keys of [`taken`] the act destroys: those the key store holds.
fn apart_of(lake: &Lake, t: &Tally) -> Result<Vec<Apart>> {
    let mut apart = Vec::new();
    for (source, k) in taken(t) {
        if lake.keys.holds(source, k)? {
            apart.push((source.clone(), k.clone()));
        }
    }
    Ok(apart)
}

/// The key ids of `apart`, as the event and the report name them.
fn ids(apart: &[Apart]) -> Vec<KeyId> {
    let ids: BTreeSet<&KeyId> = apart.iter().map(|(_, k)| k).collect();
    ids.into_iter().cloned().collect()
}

/// The apart keys the erase of the closed entry `id` destroys, as the
/// act's own erase of it would (115).
pub(crate) fn apart_on_close(
    lake: &Lake,
    w: &Writer,
    id: &lakelands_api::quarantine::QuarantineId,
    at: Position,
) -> Result<Vec<KeyId>> {
    let view = lake.engine.view(None)?;
    let renames = lake.renames(Some(view.as_ref()))?;
    let selection = Selection::Quarantined(id.clone());
    let act = Removal {
        at,
        source: owner(&selection),
        selection,
        before: None,
        keys: Vec::new(),
        apart: Vec::new(),
        fixed: Fixed::of(&w.ontology, &renames, at),
        chain: None,
        owners: Vec::new(),
    };
    let earlier = crate::remove::earlier(lake, view.as_ref())?;
    let t = walk(lake, &w.ontology, &act, &renames, &earlier)?;
    Ok(ids(&apart_of(lake, &t)?))
}

/// The apart keys, each with its source, the erase `act` destroyed, as
/// its walk under `o`, the ontology at it, after the acts `earlier`, tells
/// them again: its event names their ids alone (126).
pub(crate) fn owners(
    lake: &Lake,
    o: &Ontology,
    act: &Removal,
    earlier: &[Removal],
) -> Result<Vec<Apart>> {
    let t = walk(lake, o, act, &[], earlier)?;
    Ok(taken(&t)
        .filter(|(_, k)| act.apart.contains(k))
        .cloned()
        .collect())
}

/// The report of the tally `t`: the record it touches, kept alive, the
/// fields and what is computed from them.
fn report_of(
    w: &Writer,
    view: &dyn lakelands_api::engine::ProjectionView,
    selection: &Selection,
    t: &Tally,
    apart: &[Apart],
) -> Result<EraseReport> {
    let mut unshredded = 0;
    let fields: Vec<RemovedField> = (t.fields.iter())
        .map(|((ty, field), (redacted, under))| {
            // A value sealed under a destroyed apart key is shredded: its
            // derived key can no longer be made.
            let shredded = (under.iter())
                .filter(|ks| ks.iter().any(|k| apart.contains(k)))
                .count() as u64;
            unshredded += redacted - shredded;
            let (ty, field, redacted) = (ty.clone(), field.clone(), *redacted);
            RemovedField {
                ty,
                field,
                redacted,
                shredded,
            }
        })
        .collect();
    let (mut types, mut kept, mut breaches) = (Vec::new(), Vec::new(), Vec::new());
    if let Selection::Record { ty, key, .. } = selection
        && let Some(r) = view.get(ty, key)?
    {
        // The record stays live, whatever the act leaves of it.
        let mut held = counted(ty);
        count(&mut held, &r);
        if !fields.is_empty() {
            types.push(held.clone());
        }
        kept.push(held);
        let decl = w.ontology.ty(ty)?;
        let emptied = |f: &&lakelands_api::ontology::FieldDecl| {
            f.required && r.fields.contains_key(&f.name) && fields.iter().any(|t| t.field == f.name)
        };
        breaches.extend(decl.fields.iter().filter(emptied).map(|f| Breach {
            ty: ty.clone(),
            constraint: "required".into(),
            records: 1,
            sample_keys: vec![key.clone()],
            groups: Vec::new(),
            field: Some(f.name.clone()),
        }));
        // An erased member stays in its set, its erased fields null: each
        // set rule that leaves breaking is listed with its parent (124).
        if !fields.is_empty() {
            let mut is = r.clone();
            is.fields
                .retain(|n, _| !fields.iter().any(|t| &t.ty == ty && &t.field == n));
            let left = [((ty.clone(), key.clone()), Some(is))].into();
            breaches.extend(crate::writes::left_breaking(w, view, &left)?);
        }
    }
    let (mut recomputed, mut views) = (Vec::new(), Vec::new());
    for (name, entry) in &w.ontology.types {
        let decl = &entry.decl;
        if (decl.view.as_ref()).is_some_and(|v| types.iter().any(|t| t.ty == v.source)) {
            views.push(name.clone());
        }
        let taken = |n: &FieldName| fields.iter().any(|f| &f.ty == name && &f.field == n);
        for f in &decl.fields {
            let computed = f.derived.is_some() || f.function.is_some() || f.embed.is_some();
            if computed && f.depends_on.iter().any(taken) {
                let (ty, field) = (name.clone(), f.name.clone());
                recomputed.push(RecordField { ty, field });
            }
        }
    }
    let log_events = view.position().map_or(0, |p| p.0);
    Ok(EraseReport {
        selection: selection.clone(),
        types,
        fields,
        versions: t.versions.len() as u64,
        keys: Vec::new(),
        apart: ids(apart),
        kept,
        // The act never takes a reference nor retires a record, so it
        // strands no reference.
        references: Vec::new(),
        unshredded,
        recomputed,
        views,
        breaches,
        log_events,
        position: view.position().unwrap_or(Position::GENESIS),
        report_id: String::new(),
        quarantined: None,
        sources: t.sources.iter().cloned().collect(),
    })
}
