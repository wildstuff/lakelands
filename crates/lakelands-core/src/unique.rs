//! A type's uniquenesses, judged where the index could not carry them.
//!
//! One copy, called by the declare door and by the bundle format.

use std::collections::BTreeSet;

use lakelands_api::error::{Case, Naming, Place, Said};
use lakelands_api::ontology::{StorageKind, TypeDecl};
use lakelands_api::{Error, Result};

fn at(at: &[Place], said: impl Into<Said>) -> Said {
    let mut said = said.into();
    said.at.splice(0..0, at.iter().cloned());
    said
}

/// A type's uniquenesses, each one the index can carry: named apart from
/// the others and from the constraints, over fields the type stores whose
/// values make a key part, one of which the exact-text index narrows by.
/// A borrowed reference among them is the store's to judge. The declare
/// door and the bundle format both call this one copy.
pub fn check(t: &TypeDecl) -> Result<()> {
    use StorageKind as K;
    let mut named: BTreeSet<_> = t.constraints.iter().map(|c| &c.name).collect();
    for u in &t.unique {
        let on = [Place::Type {
            name: t.name.clone(),
        }];
        let unique = u.name.clone();
        if let Some(c) = crate::names::fault(Naming::Constraint, unique.as_str()) {
            return Err(Error::invalid(c).within(on[0].clone()));
        }
        let wrong = |case| Err(Error::invalid(at(&on, case)));
        if !named.insert(&u.name) {
            return wrong(Case::UniqueNameTaken { unique });
        }
        if u.fields.is_empty() {
            return wrong(Case::UniqueNoField { unique });
        }
        let mut seen = BTreeSet::new();
        let mut narrowed = false;
        for n in &u.fields {
            let (unique, field) = (unique.clone(), n.clone());
            if !seen.insert(n) {
                return wrong(Case::UniqueFieldTwice { unique, field });
            }
            let Some(f) = t.field(n) else {
                return wrong(Case::UniqueFieldUndeclared { unique, field });
            };
            let computed = f.function.is_some() || f.derived.is_some() || f.computed_at.is_some();
            let kind = f.ty.kind;
            let case = if computed || t.view.is_some() {
                Case::UniqueFieldNotStored { unique, field }
            } else if !lakelands_api::key::keyable(kind) {
                Case::UniqueFieldKind {
                    unique,
                    field,
                    kind,
                }
            } else {
                narrowed |= matches!(kind, K::Text | K::Reference | K::Number | K::Decimal);
                continue;
            };
            let on = [
                Place::Type {
                    name: t.name.clone(),
                },
                Place::Field { name: n.clone() },
            ];
            return Err(Error::invalid_at(n, at(&on, case)));
        }
        if !narrowed {
            return wrong(Case::UniqueUnindexed { unique });
        }
    }
    Ok(())
}
