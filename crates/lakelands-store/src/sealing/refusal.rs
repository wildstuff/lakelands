//! What a log keeps of a refusal beside sealed cells (085): no value of theirs.

use std::collections::BTreeSet;

use lakelands_api::error::{Case, Named, Place, Refusal, Said, Shape};
use lakelands_api::ontology::{FieldDecl, StorageKind, TypeDecl};
use lakelands_api::{Error, FieldName, RecordKey, Value};

use crate::writes::computed_from;

#[cfg(test)]
mod tests;

/// The sentence a kept host's refusal says where the host's is not kept.
const SENTENCE_NOT_KEPT: &str = "the host's sentence is not kept beside an erasable field";

/// The refusal `e` of the record `key` of `decl`, as the log keeps it (085):
/// whole where the type has no erasable field, or where all it says is a name
/// of the declaration, or the key [`safe_key`] answers. A case that says
/// anything else, as one no rule here knows, or a host's words, of any origin,
/// keeps its code, field and places alone; another refusal keeps its kind.
/// A host's refusal under a cause the type declares (`refusal_causes`) keeps
/// that code, with [`SENTENCE_NOT_KEPT`] for the host's sentence.
pub(crate) fn withheld(e: &Error, decl: &TypeDecl, key: &RecordKey) -> Error {
    let sealed = |f: &FieldDecl| f.erasable.then(|| f.name.clone());
    let sealed: Vec<_> = decl.fields.iter().filter_map(sealed).collect();
    if sealed.is_empty() {
        return e.clone();
    }
    // Asked of the member alone, never of `names`, which holds every string
    // of the declaration, its descriptions too.
    if let Some(Case::RefusedByHost { cause, .. }) = e.case().map(|s| &s.case)
        && decl.refusal_causes.contains(cause)
    {
        let (cause, reason) = (cause.clone(), SENTENCE_NOT_KEPT.to_owned());
        let said = Said::from(Case::RefusedByHost { cause, reason });
        return Error::refused(None, Refusal::Declined(Box::new(said)));
    }
    let mut names = BTreeSet::new();
    leaves(&serde_json::to_value(decl).unwrap_or_default(), &mut |v| {
        names.extend(v.as_str().map(str::to_owned));
    });
    let said = e.case();
    let safe = said.and_then(|s| safe_key(&s.case, decl, key, &sealed));
    let judged = |n: &Named| {
        !n.unjudged
            && n.values.is_empty()
            && n.keys.iter().all(|k| Some(k) == safe)
            && n.types.iter().all(|t| names.contains(t.as_str()))
            && n.fields.iter().all(|f| names.contains(f.as_str()))
    };
    let mut wire = serde_json::to_value(e).unwrap_or_default();
    // A word a parameter says beside the names judged by their type.
    let mut known = true;
    if let Some(reason) = wire.get("reason").and_then(Value::as_object) {
        let beside = |k: &str| matches!(k, "refusal" | "code" | "message" | "at" | "key");
        for (_, v) in reason.iter().filter(|(k, _)| !beside(k)) {
            leaves(v, &mut |leaf| {
                let word = leaf.as_str().is_some_and(|w| names.contains(w));
                known &= word || leaf.is_null() || a_kind(leaf);
            });
        }
    }
    let mut named = Named::default();
    e.names(&mut named);
    if known && judged(&named) {
        return e.clone();
    }
    let kept = said.and_then(|said| {
        let mut places = said.at.iter().map(|place| {
            let mut named = Named::default();
            nothing_at(vec![place.clone()]).names(&mut named);
            judged(&named)
        });
        let outer = wire.as_object_mut()?;
        outer.retain(|k, v| {
            !matches!(k.as_str(), "field" | "type") || v.as_str().is_some_and(|n| names.contains(n))
        });
        let reason = outer.get_mut("reason")?.as_object_mut()?;
        let message = without_value(reason.get("code")?.as_str()?);
        reason.retain(|k, _| matches!(k.as_str(), "refusal" | "code" | "at"));
        if let Some(at) = reason.get_mut("at").and_then(Value::as_array_mut) {
            at.retain(|_| places.next() == Some(true));
        }
        reason.insert("message".into(), message.into());
        lakelands_api::strict::from_value(wire).ok()
    });
    kept.unwrap_or_else(|| e.kind_alone())
}

/// The key `case` says, where no field `sealed` can have made it: what a
/// reference of `decl` names, or the record's own, `key`. Another case's
/// key, and another record's, is of no origin known here.
fn safe_key<'c>(
    case: &'c Case,
    decl: &TypeDecl,
    key: &RecordKey,
    sealed: &[FieldName],
) -> Option<&'c RecordKey> {
    let made = |f| computed_from(decl, f, sealed, &mut Vec::new());
    let safe = |f: &FieldName| decl.field(f).is_some_and(|f| !f.erasable && !made(f));
    match case {
        Case::NotLive { field, ty, key } => {
            let to = decl.field(field).and_then(|f| f.ty.target.as_ref());
            (to == Some(ty) && safe(field)).then_some(key)
        }
        Case::ConstraintBroken { ty, key: of, .. } => {
            (*ty == decl.name && of == key && decl.key.iter().all(safe)).then_some(of)
        }
        _ => None,
    }
}

/// What a case of `code` kept without its parameters says.
fn without_value(code: &str) -> String {
    format!("refused as `{code}`, for a value the refusal does not repeat")
}

/// A case that names nothing, said at `at`: what its places name.
fn nothing_at(at: Vec<Place>) -> Said {
    Said {
        at,
        case: Case::HostLineMissing,
    }
}

/// What `e` names, for its reader's sight: what is left of a case
/// [`withheld`] is its field, type and places, and is a declared rule's
/// unless the host refused.
pub(crate) fn names(e: &Error) -> Named {
    let mut named = Named::default();
    if let Error::Refused { field, ty, .. } = e
        && let Some(said) = e.case()
        && let Case::Unknown(u) = &said.case
        && u.params().is_empty()
        && u.message() == without_value(u.code())
    {
        nothing_at(said.at.clone()).names(&mut named);
        named.fields.extend(field.clone());
        named.types.extend(ty.clone());
        named.declared = u.code() != "refused_by_host";
    } else {
        e.names(&mut named);
    }
    named
}

/// Whether `v` is a word of the contract for a value's kind or its form.
fn a_kind(v: &Value) -> bool {
    let shape = serde_json::from_value::<Shape>(v.clone());
    serde_json::from_value::<StorageKind>(v.clone()).is_ok()
        || shape.is_ok_and(|s| !matches!(s, Shape::Unknown(_)))
}

/// `see` each value in `v` that holds no other.
fn leaves(v: &Value, see: &mut dyn FnMut(&Value)) {
    match v {
        Value::Array(items) => items.iter().for_each(|v| leaves(v, see)),
        Value::Object(members) => members.values().for_each(|v| leaves(v, see)),
        leaf => see(leaf),
    }
}
