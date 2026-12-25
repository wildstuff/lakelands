//! What a log keeps of a refusal beside the sealed cells it is about
//! (085): never a value of theirs.

use std::collections::BTreeSet;

use lakelands_api::error::{Case, Named, Refusal, Said, Shape};
use lakelands_api::ontology::{StorageKind, TypeDecl};
use lakelands_api::{Error, Patch, Value};

#[cfg(test)]
mod tests;

/// The refusal `e` of a record of `decl` with `cells`, as the log keeps it
/// beside them (085): whole where the type has no erasable field, or
/// where each word it says is a name of the declaration or of the record
/// written. A case that says anything else, which may be a sealed value
/// or made of one, keeps its code, its field and the places it is said
/// at, without its parameters; another refusal keeps its kind alone. So
/// a case is kept whole for what it holds, not for being listed here.
pub(crate) fn withheld(e: &Error, decl: &TypeDecl, cells: &Patch) -> Error {
    let erasable = || decl.fields.iter().filter(|f| f.erasable);
    if erasable().next().is_none() {
        return e.clone();
    }
    let sealed = || erasable().filter_map(|f| cells.get(&f.name));
    let said = e.case();
    if let Some(Case::RefusedByHost { cause, reason }) = said.map(|s| &s.case) {
        // The host's own words, which name no value by its contract.
        if !sealed().any(|v| told(v, reason)) {
            return e.clone();
        }
        let (cause, reason) = (cause.clone(), "the host's reason is not kept".to_owned());
        let said = Said::from(Case::RefusedByHost { cause, reason });
        return Error::refused(None, Refusal::Declined(Box::new(said)));
    }
    let mut named = Named::default();
    e.names(&mut named);
    let mut names = BTreeSet::new();
    leaves(&serde_json::to_value(decl).unwrap_or_default(), &mut |v| {
        names.extend(v.as_str().map(str::to_owned));
    });
    // A name the case is typed to say, unless it is made of a sealed cell.
    let said_names = (named.types.iter().map(ToString::to_string))
        .chain(named.fields.iter().map(ToString::to_string))
        .chain(named.keys.iter().map(ToString::to_string));
    names.extend(said_names.filter(|n| !sealed().any(|v| told(v, n))));
    let known = |v: &Value| {
        let mut known = true;
        leaves(v, &mut |leaf| {
            let word = leaf.as_str().is_some_and(|w| names.contains(w));
            known &= word || leaf.is_null() || a_kind(leaf);
        });
        known
    };
    let mut wire = serde_json::to_value(e).unwrap_or_default();
    let mut rest = wire.clone();
    if let Some(rest) = rest.as_object_mut() {
        rest.remove("error");
        // The sentence says the case's own parameters, judged below.
        rest.remove("message");
        if let Some(reason) = rest.get_mut("reason").and_then(Value::as_object_mut) {
            reason.remove("refusal");
            reason.remove("code");
            reason.remove("message");
            for place in (reason.get_mut("at").and_then(Value::as_array_mut))
                .into_iter()
                .flatten()
            {
                place.as_object_mut().map(|p| p.remove("code"));
            }
        }
    }
    if named.values.is_empty() && !named.unjudged && known(&rest) {
        return e.clone();
    }
    let kept = said.and_then(|_| {
        let reason = wire.get_mut("reason")?.as_object_mut()?;
        let message = without_value(reason.get("code")?.as_str()?);
        reason.retain(|k, _| matches!(k.as_str(), "refusal" | "code" | "at"));
        if let Some(at) = reason.get_mut("at").and_then(Value::as_array_mut) {
            at.retain(|place| {
                let mut place = place.clone();
                place.as_object_mut().map(|p| p.remove("code"));
                known(&place)
            });
        }
        reason.insert("message".into(), message.into());
        lakelands_api::strict::from_value(wire).ok()
    });
    kept.unwrap_or_else(|| e.kind_alone())
}

/// What a case of `code` kept without its parameters says.
fn without_value(code: &str) -> String {
    format!("refused as `{code}`, for a value the refusal does not repeat")
}

/// What `e` names, for its reader's sight: what is left of a case
/// [`withheld`] is its field, its type and its places, beside a
/// declaration's rule.
pub(crate) fn names(e: &Error) -> Named {
    let mut named = Named::default();
    let bare = |c: &Case| {
        matches!(c, Case::Unknown(u)
            if u.params().is_empty() && u.message() == without_value(u.code()))
    };
    if let Error::Refused { field, ty, .. } = e
        && let Some(said) = e.case().filter(|said| bare(&said.case))
    {
        let (at, case) = (said.at.clone(), Case::HostLineMissing);
        let said = Refusal::Invalid(Box::new(Said { at, case }));
        Error::refused(field.clone(), said).names(&mut named);
        named.types.extend(ty.clone());
        named.declared = true;
    } else {
        e.names(&mut named);
    }
    named
}

/// Whether `text` holds a text or a number of `v`.
fn told(v: &Value, text: &str) -> bool {
    let mut told = false;
    leaves(v, &mut |leaf| {
        told |= match leaf {
            Value::String(s) => !s.is_empty() && text.contains(s.as_str()),
            Value::Number(n) => text.contains(&n.to_string()),
            _ => false,
        };
    });
    told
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
