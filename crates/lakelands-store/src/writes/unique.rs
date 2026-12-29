//! The uniquenesses a type declares, judged at the end of the unit (133).
//!
//! A write is judged only when it brings a record into force (creates or
//! revives it) or moves a field of one of the type's uniquenesses on a
//! record in force. A uniqueness is held by a record in force that has a
//! value in every field of it; a field absent, null or erased holds no
//! claim. The records in force at the unit's position are the head with
//! the unit's own pending writes laid over it, so the unit's final state
//! is what is judged: a swap passes, two claims on one value are refused.
//!
//! Values compare in one form per field: text, reference, boolean, date
//! and date_time as they are stored, a decimal by its canonical form, a
//! number by its normalised token. The scan asks the engine for the fields
//! held as stored by `equal` and for those held in a canonical form by an
//! `=` of the filter, both of which the engines' exact lookup answers
//! (`lakelands_core::engines::looked_up` keeps a uniqueness's fields), so
//! no write reads the type; the rest is compared here.
//!
//! The holder is named where every sight the unit is judged in answers it
//! and reads the fields; otherwise the refusal says only that there is
//! one. The values are never named.

use std::collections::BTreeMap;

use lakelands_api::engine::Scan;
use lakelands_api::expr::{CmpOp, Expr, Literal};
use lakelands_api::ontology::StorageKind;

use super::*;

/// One field's value in the form uniqueness compares it in.
fn claim(kind: StorageKind, v: &Value) -> Option<String> {
    if v.is_null() {
        return None;
    }
    match kind {
        StorageKind::Decimal => {
            let text = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
            Some(lakelands_api::canonical::decimal(&text))
        }
        StorageKind::Number => lakelands_core::engines::lookup_token(v, Some(kind)),
        _ => Some(v.to_string()),
    }
}

/// Whether two values of a field of `kind` are one value, as a
/// uniqueness compares them: absent and `null` alike. A value that does
/// not read as its kind makes no claim there, and is compared here by its
/// canonical bytes.
pub(crate) fn equal(kind: StorageKind, a: Option<&Value>, b: Option<&Value>) -> bool {
    let form = |v: &Value| {
        (!v.is_null()).then(|| claim(kind, v).ok_or_else(|| lakelands_api::canonical::to_vec(v)))
    };
    a.and_then(form) == b.and_then(form)
}

/// The claim `r` holds under `fields`, `None` where one is without a value.
pub(super) fn claims(
    decl: &TypeDecl,
    fields: &[FieldName],
    r: &StoredRecord,
) -> Option<Vec<String>> {
    fields
        .iter()
        .map(|f| claim(decl.field(f)?.ty.kind, r.fields.get(f)?))
        .collect()
}

impl Decide<'_> {
    /// The first record the unit leaves holding the values of a uniqueness
    /// a record in force already holds, with the step of its write.
    pub(crate) fn uniques_broken(
        &self,
        changed: &BTreeMap<(TypeName, RecordKey), (Option<StoredRecord>, usize)>,
    ) -> Result<Option<(usize, Error)>> {
        let view = self.at.view();
        for ((ty, key), (prior, step)) in changed {
            let Some(e) = self.ontology.types.get(ty.as_str()) else {
                continue;
            };
            if e.decl.unique.is_empty() {
                continue;
            }
            let Some(now) = self.pending.record(view, ty, key)? else {
                continue;
            };
            let before = match prior {
                Some(p) => Some(p.clone()),
                None => self.pending.head(view, ty, key)?,
            };
            if let Some(e) = self.unique_broken(&e.decl, &now, before, &|_| false)? {
                return Ok(Some((*step, e)));
            }
        }
        Ok(None)
    }

    /// The refusal of `now`, a record the unit leaves at its key over
    /// `before`, where it holds the values of a uniqueness a record in
    /// force holds, unless `later` says the holder is written again later
    /// in the unit (a swap passes). An ingest judges each record so, as it
    /// is planned, so that the one that brings the duplicate is refused.
    pub(crate) fn unique_broken(
        &self,
        decl: &TypeDecl,
        now: &StoredRecord,
        before: Option<StoredRecord>,
        later: &dyn Fn(&StoredRecord) -> bool,
    ) -> Result<Option<Error>> {
        if decl.unique.is_empty() || now.retired {
            return Ok(None);
        }
        let before = before.filter(|b| !b.retired);
        for u in &decl.unique {
            let Some(mine) = claims(decl, &u.fields, now) else {
                continue;
            };
            let moved = match &before {
                None => true,
                Some(b) => claims(decl, &u.fields, b).as_ref() != Some(&mine),
            };
            if !moved {
                continue;
            }
            if let Some(holder) =
                self.holder_of(decl, &u.fields, (Some(&now.key), &now.fields), &mine)?
                && !later(&holder)
            {
                let shown = self.shown(decl, &u.fields, &holder);
                let case = Case::UniqueHeld {
                    unique: u.name.clone(),
                    ty: Box::new(decl.name.clone()),
                    key: Box::new(now.key.clone()),
                    holder: shown.then(|| Box::new(holder.key.clone())),
                    unshown: !shown,
                };
                return Ok(Some(Error::constraint(None, case)));
            }
        }
        Ok(None)
    }

    /// A record in force other than `now` that holds `mine` under
    /// `fields`: the unit's own records first, then the head's that the
    /// unit has not written.
    fn holder_of(
        &self,
        decl: &TypeDecl,
        fields: &[FieldName],
        (except, have): (Option<&RecordKey>, &BTreeMap<FieldName, Value>),
        mine: &[String],
    ) -> Result<Option<StoredRecord>> {
        let p = &self.pending;
        let ty = &decl.name;
        let holds = |r: &StoredRecord| {
            except != Some(&r.key) && !r.retired && claims(decl, fields, r).as_deref() == Some(mine)
        };
        if let Some(r) = p.of_type(ty).find(|r| holds(r)) {
            return Ok(Some(r.clone()));
        }
        // A text, reference, boolean or date is held exactly (`equal`); a number or decimal by
        // its canonical form, which the engines' exact lookup keys it by, so each is an `=` of
        // the filter and no write reads the type (the evaluator's `=` is the one the claim is).
        let (mut equal, mut same) = (Vec::new(), Vec::new());
        for (f, claimed) in fields.iter().zip(mine) {
            let numeric = decl
                .field(f)
                .is_some_and(|d| matches!(d.ty.kind, StorageKind::Decimal | StorageKind::Number));
            match (numeric, have.get(f)) {
                (true, _) => same.push(Expr::Cmp {
                    cmp: CmpOp::Eq,
                    lhs: Box::new(Expr::Path {
                        path: vec![f.clone()],
                    }),
                    rhs: Box::new(Expr::Lit {
                        value: Literal::Number(claimed.clone()),
                    }),
                }),
                (false, Some(v)) => equal.push((f.clone(), v.clone())),
                (false, None) => {}
            }
        }
        let filter = match same.len() {
            0 => None,
            1 => same.pop(),
            _ => Some(Expr::And { args: same }),
        };
        let scan = Scan {
            equal,
            filter,
            ..crate::lake::every(false)
        };
        let head = self.at.view().scan(ty, &scan)?;
        Ok(head
            .into_iter()
            .find(|r| !p.holds(ty, &r.key) && !p.left_earlier(ty, &r.key) && holds(r)))
    }

    /// The key a write addressed by `by` goes under (133): the key of the
    /// record in force that holds the patch's values of the uniqueness, else
    /// the candidate. A candidate another record in force holds is refused.
    pub(crate) fn address(
        &self,
        ty: &TypeName,
        candidate: &RecordKey,
        patch: &Patch,
        by: &ConstraintName,
    ) -> Result<RecordKey> {
        let decl = self.at.sight.ty(ty)?;
        let u = uniqueness(decl, by)?;
        let patch = self.checked(decl, candidate, patch)?;
        self.resolve(decl, u, candidate, &patch)
    }

    /// The key [`Self::address`] resolves to, read from the fields of the
    /// uniqueness alone, so that a refusal of any other value, or of the
    /// door, leaves it what it is; none where they resolve to none.
    pub(crate) fn addressed_at(
        &self,
        ty: &TypeName,
        candidate: &RecordKey,
        patch: &Patch,
        by: &ConstraintName,
    ) -> Option<RecordKey> {
        let decl = self.at.sight.ty(ty).ok()?;
        let u = uniqueness(decl, by).ok()?;
        let held = patch.iter().filter(|(f, _)| u.fields.contains(f));
        let held: Patch = held.map(|(f, v)| (f.clone(), v.clone())).collect();
        let held = check_values(self.ontology, decl, &held, &decl.fields).ok()?;
        self.resolve(decl, u, candidate, &held).ok()
    }

    /// The holder's key of `patch`'s values of `u`, else the candidate.
    fn resolve(
        &self,
        decl: &TypeDecl,
        u: &UniqueDecl,
        candidate: &RecordKey,
        patch: &Patch,
    ) -> Result<RecordKey> {
        let (ty, by) = (&decl.name, &u.name);
        let mut mine = Vec::new();
        for f in &u.fields {
            let kind = decl.field(f).map(|d| d.ty.kind);
            let claimed = kind.zip(patch.get(f)).and_then(|(k, v)| claim(k, v));
            let Some(c) = claimed else {
                let case = Case::AddressIncomplete {
                    unique: by.clone(),
                    ty: ty.clone(),
                    field: f.clone(),
                };
                return Err(Error::invalid_at(f, case));
            };
            mine.push(c);
        }
        if let Some(h) = self.holder_of(decl, &u.fields, (None, patch), &mine)?
            && self.shown(decl, &u.fields, &h)
        {
            return Ok(h.key);
        }
        let held = self.pending.record(self.at.view(), ty, candidate)?;
        if held.is_some_and(|r| !r.retired) {
            let case = Case::CandidateHeld {
                unique: by.clone(),
                ty: ty.clone(),
                key: candidate.clone(),
            };
            return Err(Error::constraint(None, case));
        }
        Ok(candidate.clone())
    }

    /// Whether every sight the unit is judged in answers `holder` and
    /// reads the fields of the uniqueness.
    fn shown(&self, decl: &TypeDecl, fields: &[FieldName], holder: &StoredRecord) -> bool {
        self.at.sights().all(|s| {
            s.answers(&decl.name, holder)
                && fields.iter().all(|f| {
                    decl.fields
                        .iter()
                        .any(|x| &x.name == f && s.field_access(decl, x).reads())
                })
        })
    }
}

/// The uniqueness `decl` declares under `by`.
fn uniqueness<'d>(decl: &'d TypeDecl, by: &ConstraintName) -> Result<&'d UniqueDecl> {
    let found = decl.unique.iter().find(|u| &u.name == by);
    found.ok_or_else(|| Error::invalid(Case::UniqueNoField { unique: by.clone() }))
}

#[cfg(test)]
mod tests;
