//! Records as a caller reads them, with the provenance of every field.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::id::{FieldName, Position, RecordKey, SourceId, TypeName, Version};
use crate::time::Timestamp;

/// A field's value. Every storage kind has one JSON form: text, numbers,
/// booleans and JSON as themselves; decimals, date-times, dates, bytes
/// (base64) and references as strings; vectors as arrays of numbers; geo as a
/// GeoJSON object.
pub type Value = serde_json::Value;

/// Which authority wrote a value: the `origin` of its provenance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// A source feed, through `ingest`.
    Source,
    /// An author, through `upsert`, a verb or an accepted proposal.
    Authored,
    /// The fold, from other fields.
    Derived,
    /// The store itself: declarations, leases, checkpoints, triggers.
    System,
    /// The field's declared `initial` value, filled when the record came
    /// to exist or by a migration's `fill`: no writer chose it.
    Initial,
}

/// The provenance of one field of one record
/// (`docs/decisions/010-provenance-per-field.md`). The fold materialises
/// it from the event that last wrote the field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldMeta {
    /// Which authority wrote the value.
    pub origin: Origin,
    /// When the lake learned it: the writing event's wall time.
    pub known_at: Timestamp,
    /// When its source observed it, for a value from a source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<Timestamp>,
    /// The writing event's exact coordinate.
    pub position: Position,
    /// The principal that wrote it, as `<kind>:<id>`.
    pub writer: String,
    /// The principal `writer` acted for, where its event names one
    /// (`docs/decisions/088-an-event-records-the-principal-a-write-was-made-for.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_behalf_of: Option<String>,
    /// The source it came from, for a value from a source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceId>,
    /// For a value a procedure produced: its name, as the log's
    /// procedure gives it (a verb's, a function's, an embedding's model).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub procedure: Option<String>,
    /// For a value a procedure produced: which version of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub procedure_version: Option<String>,
    /// For a value read from another lake's log (a mirror's): that lake
    /// and the position of the state it reflects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<Upstream>,
    /// For a field a function computes that holds no value because its
    /// backing failed: why (`docs/decisions/010-provenance-per-field.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// For a computed field that holds no value because its backend refused
    /// its input for good (`Refusal::Invalid`): set beside `error`. The field
    /// is not computed again until that input changes, and then the flag
    /// goes with the output it belonged to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refused: bool,
    /// For a value its source wrote that holds none, because the source
    /// was forgotten: it was written, and is erased for every reader
    /// (`docs/decisions/058-a-source-may-be-forgotten.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub erased: bool,
    /// For a value its source wrote that holds none, because the host
    /// said the key that sealed it was left behind: it was written, is not
    /// erased, and reads again where the key store gives the key again
    /// (`docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left_behind: bool,
}

/// One record, as one principal may see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The record's type.
    #[serde(rename = "type")]
    pub ty: TypeName,
    /// The record's key.
    pub key: RecordKey,
    /// Its compare-and-set token.
    pub version: Version,
    /// The values this principal may read. A field with no value is
    /// absent.
    pub fields: BTreeMap<FieldName, Value>,
    /// Fields that hold a value this principal may not read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masked: Vec<FieldName>,
    /// Whether this is a kept view's record for a group that a thinning
    /// stranded: the group answers its kept record, and at the head alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stranded: bool,
    /// For a stranded group a make carried under another copy of the
    /// time-zone database: the copy that cut it, whose members are gone
    /// to cut again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<String>,
    /// Per-field provenance, filled when the read asked `with: meta`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<FieldName, FieldMeta>,
}

/// A record as an engine stores it: every field, every flag, no masking.
/// Only the store and the engines see this form.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredRecord {
    /// The record's type.
    #[serde(rename = "type")]
    pub ty: TypeName,
    /// The record's key.
    pub key: RecordKey,
    /// Its compare-and-set token.
    pub version: Version,
    /// Every value.
    pub fields: BTreeMap<FieldName, Value>,
    /// Every field's provenance (empty if the type opted out).
    #[serde(default)]
    pub meta: BTreeMap<FieldName, FieldMeta>,
    /// The position of the last event that changed the record.
    pub position: Position,
    /// The position of the write that made the record: its first, or its
    /// first after a retirement. A call that waits for a decision is
    /// digested on it, so a record made again at a key reads none of the
    /// decisions of the one retired there.
    pub made: Position,
    /// Retired: invisible to reads at or after `position`.
    #[serde(default)]
    pub retired: bool,
    /// Withheld from principals without the `restricted` grant.
    #[serde(default)]
    pub restricted: bool,
}

impl StoredRecord {
    /// The state of a key a re-key moved away from: retired, at version 0,
    /// with no field (`docs/log-format.md` §2.3). It ends the key's
    /// history, so a later record at the key starts at version 1; it is
    /// no record, and every scan of stored history skips it.
    pub fn ended(ty: TypeName, key: RecordKey, position: Position) -> StoredRecord {
        StoredRecord {
            ty,
            key,
            version: Version(0),
            fields: BTreeMap::new(),
            meta: BTreeMap::new(),
            position,
            made: position,
            retired: true,
            restricted: false,
        }
    }

    /// Whether this is an ended key rather than a record.
    pub fn is_ended(&self) -> bool {
        self.version.0 == 0
    }
}

/// A sparse patch: the fields a write carries. A field absent from the
/// patch is unchanged; a field set to `null` is cleared
/// (`docs/decisions/012-writes-touch-only-their-fields.md`).
pub type Patch = BTreeMap<FieldName, Value>;

/// One record from a source, as `ingest` receives it. A member it does
/// not know is refused, never taken as absent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRecord {
    /// The record's type.
    #[serde(rename = "type")]
    pub ty: TypeName,
    /// The record's key.
    pub key: RecordKey,
    /// The source's fields, as a sparse patch.
    pub fields: Patch,
    /// When the source observed these values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<Timestamp>,
    /// When the values were read from another lake's log (a mirror's):
    /// that lake and the position of the state they reflect. Provenance
    /// the ingesting principal states, as `seen_at` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<Upstream>,
    /// The source this record comes from, where it is not the call's: one
    /// ingest may carry many sources, each record stamped with its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceId>,
    /// The delivery this record is in, where it is not the call's: one
    /// ingest may carry many deliveries, each taken back alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<crate::id::DeliveryId>,
    /// The quarantined record of the same source this one runs again,
    /// which it closes once written or counted as a duplicate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resubmits: Option<crate::quarantine::Resubmits>,
    /// The record's ordinal in its delivery, as the host counts it, which
    /// keys it when quarantined in place of its place among the call's
    /// records: the same `(run, line)` again is the same quarantined record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    /// The version this record expects the key to be at: `Version(0)` for
    /// no record. A different current version refuses the record as
    /// `conflict` (`docs/decisions/125-*`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_version: Option<Version>,
    /// Address the record by this uniqueness's values in its fields: a
    /// record in force that holds them is written; if none does, the
    /// record is created under `key` (133).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<crate::id::ConstraintName>,
}

impl SourceRecord {
    /// The record at `key` of `ty` carrying `fields`, every other member
    /// as the JSON that leaves it out; a host sets the ones it has.
    pub fn new(ty: TypeName, key: RecordKey, fields: Patch) -> SourceRecord {
        SourceRecord {
            ty,
            key,
            fields,
            seen_at: None,
            upstream: None,
            source: None,
            delivery: None,
            resubmits: None,
            line: None,
            expected_version: None,
            by: None,
        }
    }
}

/// Where values read from another lake's log came from: that lake, and
/// the position of the event there whose state they are.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upstream {
    /// The lake the values were read from.
    pub lake: crate::id::LakeId,
    /// The position of the event there whose state they are.
    pub position: crate::id::Position,
}

#[cfg(test)]
mod tests;
