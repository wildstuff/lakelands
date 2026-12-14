//! What the crate's unit tests build their declarations and records from.
//!
//! The conformance suite has helpers of the same name in its own crate;
//! a unit test here cannot take them (that crate depends on this one, and
//! a second copy of this crate's types would not match the first), so the
//! few it needs are kept here.

use std::collections::BTreeMap;

use lakelands_api::ontology::{Assignment, FieldDecl, Risk, TypeDecl, VerbDecl, VerbEffect};
use lakelands_api::read::{Direction, Order, OrderBy};
use lakelands_api::record::StoredRecord;
use lakelands_api::write::Declaration;
use lakelands_api::{FieldName, Position, RecordKey, TypeName, Value, Version};

/// A type whose records are keyed by the writer, with these fields.
pub(crate) fn type_decl(name: &str, fields: Vec<FieldDecl>) -> TypeDecl {
    TypeDecl {
        fields,
        field_meta: true,
        ..TypeDecl::named(name)
    }
}

/// One sort key: `field`'s `by`, in `dir`.
pub(crate) fn order(field: &str, by: OrderBy, dir: Direction) -> Order {
    Order {
        field: FieldName::from(field),
        by,
        dir,
    }
}

/// A low-risk verb `name` on the records of `on` that sets `field` to
/// the expression `value`, taking no payload.
pub(crate) fn write_verb(name: &str, on: &str, field: &str, value: &str) -> Declaration {
    let set = vec![Assignment {
        field: field.into(),
        value: value.into(),
    }];
    Declaration::Verb(VerbDecl {
        name: name.into(),
        on: on.into(),
        scope: Default::default(),
        payload: vec![],
        risk: Risk::Low,
        preconditions: Vec::new(),
        requires: None,
        effect: VerbEffect::Write { set },
        description: None,
        granted: false,
    })
}

/// A record as an engine holds it: its first version, made and last
/// written at `at`, with no meta, neither retired nor restricted.
pub(crate) fn stored_record(
    ty: impl Into<TypeName>,
    key: impl Into<RecordKey>,
    fields: BTreeMap<FieldName, Value>,
    at: u64,
) -> StoredRecord {
    StoredRecord {
        ty: ty.into(),
        key: key.into(),
        version: Version(1),
        fields,
        meta: Default::default(),
        position: Position(at),
        made: Position(at),
        retired: false,
        restricted: false,
    }
}
