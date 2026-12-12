//! The key rule (`docs/log-format.md` §2.3): how a record's key is made
//! from its key fields' values, and read back into them.
//!
//! A key is its components joined by `:`, each component a key field's
//! value in its JSON string form with `%` written `%25` and `:` written
//! `%3A`. The rule is a pure function of the values, so the store, every
//! engine and a host that mirrors records between lakes compute
//! the same key from the same values; this module is the one definition
//! they all call.
//!
//! A link record's key is the rule over its two ends, `from` and `to`,
//! each end's own key taken as one text component ([`link_key`]); a
//! retired link's ends are read back with [`key_components`].
//!
//! After its key fields' components a record's key may hold one more,
//! `#<n>`, which keys apart the n-th record with the same key field
//! values ([`occurrence`]).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::canonical;
use crate::id::{FieldName, RecordKey, RelationName, TypeName};
use crate::ontology::{StorageKind, TypeDecl};

/// The link records' own key fields.
pub const FROM: &str = "from";
/// See [`FROM`].
pub const TO: &str = "to";

/// The prefix of every link type's name.
pub const LINK_PREFIX: &str = "sys.link.";

/// The name of the link type of relation `r` on type `t`.
pub fn link_type_name(t: &TypeName, r: &RelationName) -> TypeName {
    TypeName::from(format!("{LINK_PREFIX}{t}.{r}"))
}

/// The key of the one record a view without `group_by` holds. The rule
/// over no key fields would make the empty string, which is no key, so
/// this one is reserved: a view without key fields is never written, and
/// this is its only record (`docs/decisions/018-one-pattern-query.md`).
pub const UNGROUPED: &str = "all";

/// One key field's value as a component of a record's key: its JSON
/// string form — text as it is, a number in its canonical form, `true` or
/// `false` — with `%` written `%25` and `:` written `%3A`. `None` for a
/// value that cannot be part of a key (null, an array, an object).
pub fn key_component(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(_) => {
            String::from_utf8(canonical::to_vec(value)).expect("canonical JSON is UTF-8")
        }
        _ => return None,
    };
    Some(text.replace('%', "%25").replace(':', "%3A"))
}

/// The key a record of `ty` has, from its key fields' values: the
/// components joined by `:`. `None` when the type declares no key fields
/// or one of them has no value.
pub fn record_key(ty: &TypeDecl, fields: &BTreeMap<FieldName, Value>) -> Option<RecordKey> {
    if ty.key.is_empty() {
        return None;
    }
    let parts: Option<Vec<String>> = ty
        .key
        .iter()
        .map(|k| fields.get(k).and_then(key_component))
        .collect();
    parts.map(|p| RecordKey::from(p.join(":")))
}

/// A key of `ty` that ends in an occurrence, as the key before it and the
/// occurrence component with its `:`. An occurrence is `#<n>`, one
/// component more than `ty` has key fields, `n` a decimal integer of at
/// least 2 with no leading zero, of any length. `None` for every other
/// key, and for every key of a type that declares no key fields or of a
/// link type, of which one pair has one link.
pub fn occurrence<'k>(ty: &TypeDecl, key: &'k RecordKey) -> Option<(&'k str, &'k str)> {
    if ty.key.is_empty() || ty.name.as_str().starts_with(LINK_PREFIX) {
        return None;
    }
    let at = key.as_str().rfind(':')?;
    let (stem, suffix) = key.as_str().split_at(at);
    let n = suffix.strip_prefix(":#")?;
    let counted = n.bytes().all(|b| b.is_ascii_digit()) && !n.starts_with('0');
    let repeat = counted && !n.is_empty() && n != "1";
    (repeat && stem.split(':').count() == ty.key.len()).then_some((stem, suffix))
}

/// Whether `key` agrees with `made`, the key the key fields of `ty` make
/// ([`record_key`]): it is `made`, or `made` and an [`occurrence`].
pub fn agrees(ty: &TypeDecl, key: &RecordKey, made: &RecordKey) -> bool {
    key == made || occurrence(ty, key).is_some_and(|(stem, _)| stem == made.as_str())
}

/// `made` ending in the occurrence `held`, a key of `ty`, ends in, if it
/// ends in one: the key a record keeps its place among its repeats under
/// when its key fields' components are made anew.
pub fn carried(ty: &TypeDecl, held: &RecordKey, made: RecordKey) -> RecordKey {
    match occurrence(ty, held) {
        Some((_, suffix)) => RecordKey::from(format!("{made}{suffix}")),
        None => made,
    }
}

/// A key string's components, decoded: split on `:`, then `%3A` and `%25`
/// read back. Only those two upper-case escapes are the key's encoding; any
/// other `%` sequence is kept as it stands.
pub fn key_components(key: &RecordKey) -> Vec<String> {
    key.as_str()
        .split(':')
        .map(|c| c.replace("%3A", ":").replace("%25", "%"))
        .collect()
}

/// The key of the link from `from` to `to`: the key rule over the pair,
/// each end's key one text component.
pub fn link_key(from: &RecordKey, to: &RecordKey) -> RecordKey {
    let end = |k: &RecordKey| {
        key_component(&Value::String(k.to_string())).expect("a text value is a component")
    };
    RecordKey::from(format!("{}:{}", end(from), end(to)))
}

/// Whether a field of this kind can be part of a record's key: the kinds
/// whose values have a JSON string form (`docs/log-format.md` §2.3).
pub fn keyable(kind: StorageKind) -> bool {
    use StorageKind as K;
    matches!(
        kind,
        K::Text | K::Reference | K::Decimal | K::Number | K::Boolean | K::DateTime | K::Date
    )
}

#[cfg(test)]
mod tests;
