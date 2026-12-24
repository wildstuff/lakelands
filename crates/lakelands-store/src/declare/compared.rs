//! A comparison of a `text` field with a number, an instant, a duration or a
//! yes/no is false whatever the record holds, so a rule that holds one does
//! nothing. It is refused where it is new or changed; one the lake already
//! holds stands, so that a host declaring its ontology again is not stopped
//! by it (`docs/decisions/023-one-evaluator-decides-what-an-expression-means.md`).

use lakelands_api::error::{Case, Place};
use lakelands_api::expr::{Condition, Expr, kind};
use lakelands_api::ontology::{FieldDecl, Measure, TypeDecl};
use lakelands_api::write::Declaration;
use lakelands_api::{Error, FieldName, Result, TypeName};
use lakelands_core::links;

use super::{at, of_field, of_type};
use crate::ontology::Ontology;

/// What a declaration holds that can never be true, and where.
type Found = Vec<(Vec<Place>, Case)>;

/// Refuse the first such comparison `d` holds, read over `within`, that the
/// declaration of its name `stored` holds does not.
pub(crate) fn text_compared(stored: &Ontology, within: &Ontology, d: &Declaration) -> Result<()> {
    let new = found(within, d);
    if new.is_empty() {
        return Ok(());
    }
    let old = held(stored, d).map_or_else(Vec::new, |h| found(stored, &h));
    match new.into_iter().find(|n| !old.contains(n)) {
        Some((on, why)) => Err(Error::invalid(at(&on, why))),
        None => Ok(()),
    }
}

/// The comparisons of `c` over `ty`'s records that can never hold, each path
/// read through the references `o` holds.
pub(crate) fn over_records(o: &Ontology, ty: &TypeDecl, c: &Condition) -> Vec<Case> {
    over(c, &|p| stepped(o, ty, p))
}

fn over(c: &Condition, field: kind::Reads<'_>) -> Vec<Case> {
    // One that does not parse is refused by the check of its own place.
    (c.typed().ok()).map_or_else(Vec::new, |e: Expr| kind::text_compared(&e, field))
}

/// What `path` reads of a record of `ty`, as [`kind::Reads`] answers.
fn stepped(
    o: &Ontology,
    ty: &TypeDecl,
    path: &[FieldName],
) -> Option<(lakelands_api::ontology::StorageKind, usize)> {
    let lookup = |n: &TypeName| reached(o, ty, n);
    let derived = ty.derived_step(&path[0]).and_then(|r| lookup(&r.target));
    let read = match derived {
        Some(t) => t.stepped(&path[1..], &lookup),
        None => ty.stepped(path, &lookup),
    };
    let steps = read.len() + usize::from(derived.is_some());
    read.last().map(|(_, f)| (f.ty.kind, steps))
}

/// The type `n` names, read from `ty`: itself first, the newer declaration.
pub(super) fn reached<'a>(o: &'a Ontology, ty: &'a TypeDecl, n: &TypeName) -> Option<&'a TypeDecl> {
    (n == &ty.name).then_some(ty).or_else(|| o.ty(n).ok())
}

/// What `name`, the last of `steps` segments, reads among `fields`.
fn among<'f>(
    mut fields: impl Iterator<Item = &'f FieldDecl>,
    name: &FieldName,
    steps: usize,
) -> Option<(lakelands_api::ontology::StorageKind, usize)> {
    fields.find(|f| &f.name == name).map(|f| (f.ty.kind, steps))
}

/// The declaration `o` holds under the name of `d`.
fn held(o: &Ontology, d: &Declaration) -> Option<Declaration> {
    use Declaration as D;
    Some(match d {
        D::Type(t) => D::Type(o.types.get(t.name.as_str())?.decl.clone()),
        D::ValueType(v) => D::ValueType(o.value_types.get(v.name.as_str())?.decl.clone()),
        D::Verb(v) => D::Verb(o.verbs.get(v.name.as_str())?.decl.clone()),
        D::Trigger(t) => D::Trigger(o.triggers.get(t.name.as_str())?.decl.clone()),
        D::ObjectSet(s) => D::ObjectSet(o.object_sets.get(s.name.as_str())?.decl.clone()),
        D::Function(f) => D::Function(o.functions.get(f.name.as_str())?.decl.clone()),
        _ => return None,
    })
}

fn found(o: &Ontology, d: &Declaration) -> Found {
    let mut found = Found::new();
    let mut put = |on: &[Place], cases: Vec<Case>| {
        found.extend(cases.into_iter().map(|c| (on.to_vec(), c)));
    };
    match d {
        Declaration::Type(t) => {
            of_record_type(o, t, &mut put);
            for lt in links::link_types_of(t) {
                of_record_type(o, &lt, &mut put);
            }
        }
        Declaration::ValueType(v) => {
            if let Some(c) = &v.constraint {
                let name = v.name.clone();
                let value = |p: &[FieldName]| (p[0].as_str() == "value").then_some((v.kind, 1));
                put(&[Place::ValueType { name }], over(c, &value));
            }
        }
        Declaration::Verb(v) => {
            let name = v.name.clone();
            let verb = Place::Verb { name };
            let ty = o.ty(&v.on).ok();
            let field = |p: &[FieldName]| match p {
                [first, member] if first.as_str() == "payload" => {
                    among(v.payload.iter(), member, 2)
                }
                _ => stepped(o, ty?, p),
            };
            if let Some(r) = &v.requires {
                put(&[verb.clone(), Place::Requires], over(r, &field));
            }
            for p in &v.preconditions {
                let name = p.name.clone();
                let on = [verb.clone(), Place::Precondition { name }];
                put(&on, over(&p.holds, &field));
            }
            if let lakelands_api::ontology::VerbEffect::Write { set } = &v.effect {
                for a in set {
                    put(&[verb.clone(), of_field(&a.field)], over(&a.value, &field));
                }
            }
        }
        Declaration::Trigger(t) => {
            if let (Some(w), Ok(ty)) = (&t.when, o.ty(&t.on)) {
                let name = t.name.clone();
                put(&[Place::Trigger { name }], over_records(o, ty, w));
            }
        }
        Declaration::ObjectSet(s) => {
            if let Ok(ty) = o.ty(&s.of) {
                let name = s.name.clone();
                put(&[Place::ObjectSet { name }], over_records(o, ty, &s.filter));
            }
        }
        Declaration::Function(f) => {
            if let Some(e) = &f.expr {
                let name = f.name.clone();
                let typed = f.inputs.iter().filter(|i| !i.any_kind).map(|i| &i.field);
                let input = |p: &[FieldName]| among(typed.clone(), &p[0], 1);
                put(&[Place::Function { name }], over(e, &input));
            }
        }
        _ => {}
    }
    found
}

/// The expressions a type holds: its constraints, its derived fields, the
/// conditions of its derived relations and those of its view.
fn of_record_type(o: &Ontology, t: &TypeDecl, put: &mut dyn FnMut(&[Place], Vec<Case>)) {
    for c in &t.constraints {
        let name = c.name.clone();
        let on = [of_type(&t.name), Place::TypeConstraint { name }];
        put(&on, over_records(o, t, &c.holds));
    }
    for f in &t.fields {
        if let Some(c) = &f.derived {
            put(
                &[of_type(&t.name), of_field(&f.name)],
                over_records(o, t, c),
            );
        }
    }
    for r in &t.relations {
        let Some(c) = r.derived.as_ref().and_then(|d| d.filter.as_ref()) else {
            continue;
        };
        // `from.<field>` is the owner's record, `to.<field>` the target's.
        let side = |p: &[FieldName]| match (p, reached(o, t, &r.target)) {
            ([side, f], _) if side.as_str() == links::FROM => among(t.fields.iter(), f, 2),
            ([side, f], Some(to)) if side.as_str() == links::TO => among(to.fields.iter(), f, 2),
            _ => None,
        };
        let name = r.name.clone();
        put(
            &[of_type(&t.name), Place::Relation { name }],
            over(c, &side),
        );
    }
    let Some(v) = &t.view else { return };
    let mut source = |on: &[Place], from, filter: Option<&Condition>, measures: &[Measure]| {
        let Ok(s) = o.ty(from) else { return };
        if let Some(w) = filter {
            put(&[on, &[Place::Where]].concat(), over_records(o, s, w));
        }
        for m in measures {
            let name = m.name.clone();
            let on = [on, &[Place::Measure { name }]].concat();
            put(&on, over_records(o, s, &m.expr));
        }
    };
    let own = [of_type(&t.name)];
    source(&own, &v.source, v.r#where.as_ref(), &v.measures);
    for m in &v.merge {
        let name = m.source.clone();
        let on = [of_type(&t.name), Place::MergedSource { name }];
        source(&on, &m.source, m.r#where.as_ref(), &m.measures);
    }
}
