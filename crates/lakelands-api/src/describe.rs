//! `describe`: the only metadata read. `describe(lake)` lists what is
//! there; each type is described on six axes — structure, access,
//! rights, actions, lineage and lifecycle — as one principal may see it.
//! The tool catalog is generated from this answer and nothing else.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::expr::Condition;
use crate::id::{FieldName, LakeId, RelationName, TypeName, ValueTypeName, VerbName};
use crate::ontology::{
    Annotations, Authority, ComputedAt, EmbedDecl, FieldDecl, FieldType, OnInputChange,
    RelationDecl, RetiredBy, Risk, TriggerDecl, ValueTypeDecl, VerbScope, ViewDecl,
};
use crate::principal::Access;
use crate::write::{BorrowDecl, FunctionDecl, ObjectSetDecl};

/// What a lake holds, as one principal may see it. Types, fields and
/// verbs the principal holds no grant for are absent, not listed as
/// forbidden. Functions, triggers and object sets are answered as
/// declared, each listed only to a principal who reads every field its
/// declaration names or holds the `schema` grant: a condition or an
/// input list says what the fields it names are compared with, which is
/// no business of a principal who may not read them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LakeDescription {
    /// The lake.
    pub lake: LakeId,
    /// The types.
    pub types: Vec<TypeDescription>,
    /// The verbs the principal may call.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verbs: Vec<VerbDescription>,
    /// The value types in use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub value_types: Vec<ValueTypeDecl>,
    /// Each of `value_types` by its version: one more for every
    /// declaration or migration of it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub value_type_versions: BTreeMap<ValueTypeName, u32>,
    /// The functions in force.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<FunctionDecl>,
    /// The triggers in force, on types the principal sees.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerDecl>,
    /// The object sets in force, of types the principal sees.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub object_sets: Vec<ObjectSetDecl>,
    /// The listed lake settings (`crate::settings`), told to a holder of
    /// `schema`: each one for the lake, and each one the lake holds for a
    /// type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<SettingValue>,
    /// The types this lake borrows from a lender, each with the lake that
    /// lends it and the key its records are referred to by: listed to
    /// every principal of the lake, as the `borrowed` door reads them.
    /// The declaration as declared stays a `schema` holder's to list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub borrows: Vec<BorrowDecl>,
    /// What the principal may do beyond the per-type doors.
    pub may: LakeRights,
}

/// A lake setting: its key, the value the lake holds, and the value it
/// has where none is held.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingValue {
    /// The key, `<setting>` or `<setting>.<type>`.
    pub key: String,
    /// What the lake holds; `None` where it holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<crate::Value>,
    /// Its value where none is held.
    pub default: crate::Value,
    /// A host's setting's declaration: its kind, unit, meaning and group,
    /// told to a holder of `schema` and to one who may write it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared: Option<crate::write::SettingDecl>,
    /// Each value a host's setting holds and the day it holds from, in
    /// order, the first from the start; none for a setting that holds no
    /// value from a date. `value` is then the one in force on the clock's
    /// day (`docs/decisions/090-a-setting-value-may-hold-from-a-date.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub periods: Vec<SettingPeriod>,
}

/// One value of a setting and the day it holds from, until the next one's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingPeriod {
    /// The date it holds from; `None` for the first, which holds from the
    /// start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Its value.
    pub value: crate::Value,
}

/// Rights of the principal beyond any one type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LakeRights {
    /// Review proposals (`accept`, `reject`).
    pub review: bool,
    /// Change the ontology (`declare_type`, `add_field`, `migrate`).
    pub schema: bool,
    /// Feed the lake through `ingest`.
    pub ingest: bool,
    /// Ask a write to admit the constraints it breaks
    /// (`WriteOpts::admit_breaches`). Left out where false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub admit_breaches: bool,
}

/// One type, on six axes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TypeDescription {
    /// The type's name.
    pub name: TypeName,
    /// What it means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A short label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The host's own marks on the type.
    #[serde(default, skip_serializing_if = "Annotations::is_empty")]
    pub annotations: Annotations,
    /// The language of its searchable text, as a BCP-47 tag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// For a view type: the view as declared, to a principal who reads
    /// every source field it names or holds the `schema` grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewDecl>,
    /// Structure: the fields this principal may see, and the relations.
    pub fields: Vec<FieldDescription>,
    /// Structure: relations to other types, those this principal is
    /// shown: both their ends and, of a derived one, every matched field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<RelationDecl>,
    /// Access: how records are addressed and read.
    pub access: TypeAccess,
    /// Rights: which doors the principal may use on this type.
    pub may: TypeRights,
    /// Actions: the verbs callable on records of this type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verbs: Vec<VerbName>,
    /// Lineage: the authority records of this type are written by, and
    /// for a view the type it is computed from.
    pub lineage: TypeLineage,
    /// Lifecycle: version and shape.
    pub lifecycle: TypeLifecycle,
    /// The series pairs its `series_index.<type>` setting, or without one
    /// its triggers, ask for, and whether each pair's rows are whole: told to a holder of `schema`
    /// who reads both fields, at the head only, as `chosen` is
    /// (`docs/decisions/097-a-read-in-a-window-walks-its-window.md` §How a
    /// lake with records gets it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<SeriesTold>,
    /// The constraints every record of the type holds, those whose
    /// fields its reader reads (lakelands#1119).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<crate::ontology::ConstraintDecl>,
    /// The unique sets of the type, those whose fields its reader reads
    /// all: a write may be addressed by one (lakelands#2207). A set with
    /// a field its reader may not read is left out whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unique: Vec<crate::ontology::UniqueDecl>,
    /// From `describe_type`: the declaration of each value type the
    /// lifecycle's `value_types` names, in name order. `describe` answers
    /// them once, in the lake's `value_types`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub value_types: Vec<ValueTypeDecl>,
    /// The acts that thinned the type past a horizon, oldest first; for a
    /// view, those on its sources
    /// (`docs/decisions/102-a-thinned-series-keeps-its-roll-ups.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thinned: Vec<crate::read::ThinnedAct>,
    /// How many of the type's or the view's groups are stranded: they
    /// answer at the head alone.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stranded: u64,
    /// The copies of the time-zone database that cut a stranded group
    /// a make carried, for a zoned kept view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cut: Vec<String>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// One field, as the principal may see it: the declaration whole for a
/// field it reads, the shape only for a masked one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FieldDescription {
    /// The field's name.
    pub name: FieldName,
    /// Its type.
    #[serde(rename = "type")]
    pub ty: FieldType,
    /// Whether it is required.
    pub required: bool,
    /// Which authority writes it.
    pub authority: Authority,
    /// The sources an `ingest` may write it under, as declared
    /// (`docs/decisions/069-an-authored-field-may-admit-a-named-source.md`):
    /// shown wherever its authority is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub admits: Vec<crate::id::SourceId>,
    /// This principal's access to it.
    pub access: Access,
    /// For a derived field: its expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived: Option<Condition>,
    /// For a derived field: the declared function that computes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    /// For a computed field: when it is computed, as declared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computed_at: Option<ComputedAt>,
    /// The fields it depends on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<FieldName>,
    /// What happens to it when an input changes.
    pub on_input_change: OnInputChange,
    /// The value it takes when its record comes to exist without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial: Option<serde_json::Value>,
    /// Whether a create needs a value of it: it feeds, itself or through
    /// derived fields, a constraint the record a create leaves without it
    /// (`initial` or null) breaks (lakelands#1169). An authored field is
    /// one a create must send; one only verbs write, with no `initial`, is
    /// one no create can give, and a create is then closed. Told only to a
    /// reader shown the constraint.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required_at_create: bool,
    /// Whether `where` and `order_by` may use it.
    pub filterable: bool,
    /// Whether full-text search covers it.
    pub searchable: bool,
    /// Whether its value is masked, not dropped, for a principal who may
    /// not read it.
    pub sensitive: bool,
    /// Whether a source's values of it are sealed under that source's key
    /// (`docs/decisions/058-a-source-may-be-forgotten.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub erasable: bool,
    /// Whether a value a type's verb wrote last is the state move's
    /// (`docs/decisions/114-a-field-may-belong-to-a-state-move.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub state_move: bool,
    /// Whether it says which hand or plane wrote a record, and so no write
    /// of it makes an owner
    /// (`docs/decisions/121-a-stamp-makes-no-owner.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stamp: bool,
    /// What it means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A short label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// For an embedding: the text fields it is made from, and the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embed: Option<EmbedDecl>,
    /// The host's own marks on the field, to a principal who reads it.
    #[serde(default, skip_serializing_if = "Annotations::is_empty")]
    pub annotations: Annotations,
    /// Where its holder's grant lowers it below `access`: on the records
    /// whose field holds one of the values
    /// (`006 § A field may be hidden on only the records a condition selects`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_where: Vec<(FieldName, BTreeSet<String>)>,
}

impl FieldDescription {
    /// The description of a declared field for a principal with `access`.
    /// A masked field answers its shape only — name, type, whether it is
    /// required and sensitive, its authority and the sources it admits,
    /// and what an input change does to it — never what it is computed
    /// from, what it starts as, what it means or how the host marked it
    /// (`docs/decisions/024-probing-a-field-needs-the-right-to-read-it.md`).
    pub fn of(decl: &FieldDecl, access: Access) -> FieldDescription {
        use crate::ontology::StorageKind::{Bytes, Json, Vector};
        let mut decl = decl.clone();
        if !access.reads() {
            decl.shape_alone();
        }
        FieldDescription {
            required_at_create: false,
            filterable: access.reads() && !matches!(decl.ty.kind, Bytes | Json | Vector),
            name: decl.name,
            ty: decl.ty,
            required: decl.required,
            authority: decl.authority,
            admits: decl.admits,
            access,
            derived: decl.derived,
            function: decl.function,
            computed_at: decl.computed_at,
            depends_on: decl.depends_on,
            on_input_change: decl.on_input_change,
            initial: decl.initial,
            searchable: decl.searchable,
            sensitive: decl.sensitive,
            erasable: decl.erasable,
            state_move: decl.state_move,
            stamp: decl.stamp,
            description: decl.description,
            label: decl.label,
            embed: decl.embed,
            annotations: decl.annotations,
            hidden_where: Vec::new(),
        }
    }

    /// Whether the principal may write the field through an authored
    /// door (`upsert`, `link`): not one only the type's verbs write.
    pub fn authored_writable(&self) -> bool {
        self.access.writes() && matches!(self.authority, Authority::Authored | Authority::Shared)
    }
}

/// How records of a type are addressed and read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TypeAccess {
    /// The fields that form the key its records carry, a view's
    /// `group_by`; empty when the writer gives it, and of a view that
    /// groups by nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key: Vec<FieldName>,
    /// The `date_time` or `date` field holding business start time, if
    /// valid-timed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<FieldName>,
    /// The `date_time` or `date` field holding business end time, if
    /// declared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_to: Option<FieldName>,
    /// Whether `search` covers the type lexically for this principal: a
    /// searchable field among those it reads.
    pub searchable: bool,
    /// Whether per-field provenance is kept (`with: meta`).
    pub field_meta: bool,
}

/// The doors one principal may use on one type.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeRights {
    /// `find` and `search`: true of every type described.
    pub find: bool,
    /// `get`: as `find`.
    pub get: bool,
    /// `upsert`: at least one authored field is writable.
    pub upsert: bool,
    /// `upsert` of a record that does not exist yet: false where the
    /// declaration shows that no create the principal can send is taken,
    /// for a value it may not send or a field it may not read
    /// (lakelands#1188). `upsert` keeps its meaning, updates included.
    /// Absent from an older server's answer, it reads as true: what that
    /// server said of a create, it said by `upsert`.
    #[serde(default = "crate::describe::yes")]
    pub create: bool,
    /// Why `create` is false, naming nothing hidden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_why: Option<String>,
    /// `retire`: every field of the type is writable, whatever its
    /// authority, as the principal's grants resolve it. A principal who
    /// may write only some fields of a record may not remove all of them.
    /// Never on a type only its verbs retire (lakelands#1148).
    pub retire: bool,
    /// `link` and `unlink`: the relations carried by link records whose
    /// links the principal may write through those doors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub link: Vec<RelationName>,
    /// The principal's grant admits only the records whose fields hold
    /// these values; every other record of the type is, to it, a record
    /// that does not exist, and it writes nothing that reaches the type.
    /// Left out where it admits every record.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub only: BTreeMap<FieldName, crate::Value>,
    /// The principal's grant admits, beside `only`, only the records whose
    /// field holds one of these values, for each field named. Left out
    /// where it names no set.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub only_any: BTreeMap<FieldName, BTreeSet<String>>,
    /// The principal's grant admits to write only the records whose
    /// fields hold these values; it reads what `only` admits, and is
    /// offered no write of a record that would not hold them. Left out
    /// where it may write every record it reads.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub writes_only: BTreeMap<FieldName, crate::Value>,
}

/// Where a type's records come from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TypeLineage {
    /// Whether any field this principal is described is fed by a source.
    pub sourced: bool,
    /// Whether a source writes each of its records once (lakelands#1044).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub insert_only: bool,
    /// The cause codes a host's refusal keeps although a field is erasable
    /// (085).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refusal_causes: Vec<String>,
    /// Whether the projection keeps each record's current state alone
    /// (137).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub head_only: bool,
    /// Who retires its records: only its verbs, or its authors too
    /// (lakelands#1148).
    #[serde(default, skip_serializing_if = "RetiredBy::is_authors")]
    pub retired_by: RetiredBy,
    /// For a view type: the type it is computed from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_of: Option<TypeName>,
    /// As of a position: the names the type bore from it on, each entry of
    /// the lake's list of renames that gave it one, oldest first, so that
    /// the last `to` is its name at the head (lakelands#1291). Told only to
    /// a reader shown the type there too; empty at the head.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renamed: Vec<crate::principal::Renamed>,
}

/// A type's version and shape.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TypeLifecycle {
    /// The declaration's version: one more for every change to it.
    pub version: u32,
    /// Identifies the shape (`docs/decisions/007-schema-hash-covers-shape.md`)
    /// as its reader is shown it: a reader kept from a field is answered
    /// the hash without it, so a hash compares only between readers shown
    /// the same shape.
    pub schema_hash: String,
    /// The fields the lake keeps an order index for, by its
    /// `sort_index.<type>` setting: a `find` ordered first by one of them
    /// reads its page, not the type
    /// (`docs/decisions/041-a-sorted-page-reads-its-page.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sorted: Vec<FieldName>,
    /// The fields the lake chose an order index for itself, from the pages
    /// it had to sort whole, beside `sorted` and never in it: kept by the
    /// lake and not in its log, so a feed, a mirror and an export carry
    /// none. Told to a holder of `schema` who reads the field, as
    /// `sorted_whole` is, and only at the head
    /// (`docs/decisions/041-a-sorted-page-reads-its-page.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chosen: Vec<FieldName>,
    /// The fields an index build is filling in parts, which no read looks
    /// at until its `Keep`: a `sort_index.<type>` or `lookup_index.<type>`
    /// setting's, or the lake's own. Told like `chosen`, to a holder of
    /// `schema` who reads the field, and only at the head
    /// (`docs/decisions/099-work-beside-the-writer-runs-in-parts.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub building: Vec<FieldName>,
    /// The fields a `find` ordered first by and the lake answered by
    /// sorting the type, since it was opened in the process that answers:
    /// the pages and the time they cost. Each is one `sort_index.<type>`
    /// would name, told to a holder of `schema` who reads the field, to
    /// weigh (lakelands#1029).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sorted_whole: Vec<SortedWhole>,
    /// The vector fields the lake asks an index for, by its
    /// `vector_index.<type>` setting: a search over one of them answers
    /// the index's set and says `ranked_by: index`; on an engine that keeps
    /// no such index that set is the exact ranking.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indexed: Vec<FieldName>,
    /// For a view: whether its records are kept, by its `view_kept.<type>`
    /// setting, or computed at each read, and why. Like `sorted` and
    /// `indexed` it describes the projection, not the log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<Kept>,
    /// The version of each value type a field its reader is shown uses.
    /// A value type decides the values its fields accept, yet changing it
    /// moves neither `version` nor `schema_hash`: what a type accepts is
    /// keyed by the three together.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub value_types: BTreeMap<ValueTypeName, u32>,
}

/// A field ordered by sorting the whole type, and what it cost.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortedWhole {
    /// The field a `find` ordered first by.
    pub field: FieldName,
    /// The pages so answered.
    pub pages: u64,
    /// The time those reads took, in milliseconds.
    pub millis: u64,
}

/// One series pair the lake keeps or is filling for a type, and whether
/// its rows are whole
/// (`docs/decisions/097-a-read-in-a-window-walks-its-window.md` §The
/// series index).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesTold {
    /// The field naming the series.
    pub series: FieldName,
    /// The order field within the series.
    pub order: FieldName,
    /// Whether the pair's rows are whole.
    pub state: SeriesToldState,
    /// Whether the lake keeps the pair for a trigger, no setting naming
    /// it; said to a reader who is told the setting.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_lake: bool,
}

/// Whether a series pair's rows are whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeriesToldState {
    /// A build is filling the pair's rows: no read takes the pair.
    Building,
    /// The pair's rows are whole: a read may take the pair.
    Kept,
}

crate::tagged_enum! {
    tag = "state", names = "snake_case", permit;
    /// Whether a view's records are kept as its sources are written, or
    /// computed at each read.
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[serde(tag = "state", rename_all = "snake_case")]
    pub enum Kept {
        /// The view's records are kept and answer its reads.
        Kept,
        /// The view is computed at each read.
        Computed {
            /// Why it is not kept.
            why: NotKept,
        },
    }
}

crate::tagged_enum! {
    tag = "because", names = "snake_case", permit;
    /// Why a view is computed at each read.
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[serde(tag = "because", rename_all = "snake_case")]
    pub enum NotKept {
        /// No `view_kept.<type>` setting holds.
        NotAsked,
        /// The view cannot be kept.
        CannotBeKept {
            /// Which measure, which call and why: the case the setting's
            /// refusal says. It names what the view reads, so it is given to
            /// a principal who is shown the view as declared, and to no other.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            reason: Option<Box<crate::error::Said>>,
        },
        /// Its records are not whole.
        NotWhole {
            /// The groups whose kept record is not exact, for this reader: a
            /// measure fails over the group, or a member's argument does not
            /// fold, which mends when its cause leaves.
            not_exact: u64,
        },
        /// Its records are being built: a `view_kept.<view>` setting is in
        /// force, and the build has not reached its `Keep`, so reads compute
        /// it. A build a runner left owed goes on at the next open.
        Building,
        /// Its records are not kept at this position, or by this lake.
        NotKeptHere,
        /// Its reader is admitted only some records of the view, or of a type
        /// it reads: its records are computed from those alone. A read may
        /// still be served from kept records where the groups carry the
        /// grant's fields; that is a speed, not something this promises.
        OnlySome,
    }
}

impl Kept {
    /// Whether a view so described names its order index
    /// (`sort_index.<view>`): where its records are kept, or asked to be
    /// and can be, as told to its reader. One that computes for want of the
    /// setting, or that cannot be kept, has no records to index, and to a
    /// holder of `only` an index would say what is kept from it (051).
    pub fn names_its_index(&self) -> bool {
        !matches!(
            self,
            Kept::Computed {
                why: NotKept::NotAsked | NotKept::CannotBeKept { .. } | NotKept::OnlySome
            }
        )
    }

    /// What a view's lifecycle says by its declaration and its
    /// `view_kept.<type>` setting alone, where nothing keeps it: not asked
    /// for, unable to be kept and why, or not kept here. `shown` is
    /// whether the principal is shown the view as declared; `declared`
    /// answers a type's declaration.
    pub fn by_declaration<'a>(
        view: &ViewDecl,
        setting: Option<&serde_json::Value>,
        shown: bool,
        declared: impl Fn(&TypeName) -> Option<&'a crate::ontology::TypeDecl>,
    ) -> Kept {
        let why = match crate::expr::keepable(view, declared) {
            _ if !crate::seam::view_kept(setting) => NotKept::NotAsked,
            Err(reason) => NotKept::CannotBeKept {
                reason: shown.then(|| Box::new(reason)),
            },
            Ok(()) => NotKept::NotKeptHere,
        };
        Kept::Computed { why }
    }
}

/// One verb, as a caller sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VerbDescription {
    /// The verb.
    pub name: VerbName,
    /// The type of record it is called on, or the type it is called on.
    pub on: TypeName,
    /// Whether it is called on a record of `on`, with its key, or on
    /// `on` itself, with none. Left out for a record.
    #[serde(default, skip_serializing_if = "VerbScope::is_record")]
    pub scope: VerbScope,
    /// Its payload's fields.
    pub payload: Vec<FieldDescription>,
    /// Its declared risk: `low` runs, anything else is proposed.
    pub risk: Risk,
    /// Whether it reaches outside the lake: exactly when `executor` is
    /// there.
    pub external: bool,
    /// For a verb that reaches outside the lake: its executor, and whether
    /// this lake's host binds it. Absent for a verb that sets fields or
    /// retires its record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executor: Option<ExecutorDescription>,
    /// Whether it retires the record it is called on (lakelands#1148).
    /// Left out where it does not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retires: bool,
    /// What it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// The executor a verb that reaches outside the lake runs through.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutorDescription {
    /// The name the verb declares.
    pub name: String,
    /// Whether the host binds an executor of that name when the answer is
    /// made, whatever position it is read at: the binding is the host's
    /// configuration, not a fact of the log
    /// (`docs/decisions/013-verbs-run-by-declared-risk.md`, extended).
    /// Without one, calling or proposing the verb is refused as `unbound`.
    pub bound: bool,
}

/// `true`, a member's default where an older answer leaves it out.
fn yes() -> bool {
    true
}
