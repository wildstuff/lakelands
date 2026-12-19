//! Reads: the time axes every read takes, the shapes of `find` and
//! `get`, and the reply every answer is wrapped in.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::error::Case;
use crate::expr::Condition;
use crate::id::{Cursor, FieldName, ParamName, Position, RecordKey, SourceId, TypeName};
use crate::record::{Record, Value};
use crate::time::Timestamp;

/// The header every HTTP transport puts the reply's position in.
pub const POSITION_HEADER: &str = "Lakelands-Position";

/// The header a host sends, over the link between hosts, the id of the
/// principal a forwarded call is made as (076).
pub const PRINCIPAL_HEADER: &str = "Lakelands-Principal";

/// The header a host sends, over the link between hosts, the write
/// context of a forwarded call in, as JSON (021, extended by 076).
pub const CONTEXT_HEADER: &str = "Lakelands-Context";

/// Every answer the store gives: the data and the position it reflects
/// (`docs/decisions/009-every-response-carries-its-position.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply<T> {
    /// The log coordinate the answer reflects.
    pub position: Position,
    /// The answer.
    pub data: T,
}

/// The two time axes of a read. Absent means the head of the log and
/// now; the two combine and neither stands in for the other. They also
/// give the read's clock, the one `now()` and `today()` read: the clock a
/// cursor carries where a read continues one, else the instant `valid_at`
/// names, else the host's `clock`, else the `known_at` of the event at
/// `as_of`, else the wall clock
/// (`docs/decisions/052-a-field-may-be-computed-at-the-read.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadAt {
    /// Transaction time: read the lake as it was at this position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<Position>,
    /// Business time: read what was true in the world at this instant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_at: Option<Timestamp>,
    /// The host's clock for the read, where it keeps one: an MCP session's
    /// pin of the head keeps the instant it was set at. No wire carries
    /// it, so no caller names it, and a remote catalog does not carry it
    /// either: it is an in-process host's. A listing judges under it, as
    /// under a cursor's clock.
    #[serde(skip)]
    pub clock: Option<Timestamp>,
}

/// The values a read binds to a view's parameters, by name. Empty for
/// every type that is not a view with parameters.
pub type Params = BTreeMap<ParamName, Value>;

/// Sort direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Smallest first.
    #[default]
    Asc,
    /// Largest first.
    Desc,
}

/// What a sort key orders by: a field's value, or when it was learned or
/// observed (`docs/decisions/010-provenance-per-field.md`), or, with no
/// field, the position of the event that made each record's state
/// (`docs/decisions/029-every-answer-has-one-order.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderBy {
    /// The field's value.
    #[default]
    Value,
    /// The field's `known_at`.
    KnownAt,
    /// The field's `seen_at`.
    SeenAt,
    /// The position of the record's latest change at the read's position;
    /// takes no field.
    Latest,
}

/// One sort key. Records without a value for it sort last in either
/// direction; the record key breaks ties.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    /// The field sorted on; empty, and absent on the wire, for `latest`.
    #[serde(default, skip_serializing_if = "is_no_field")]
    pub field: FieldName,
    /// What of the field orders: its value unless stated.
    #[serde(default, skip_serializing_if = "is_value")]
    pub by: OrderBy,
    /// The direction.
    #[serde(default)]
    pub dir: Direction,
}

fn is_value(by: &OrderBy) -> bool {
    *by == OrderBy::Value
}

fn is_no_field(field: &FieldName) -> bool {
    field.as_str().is_empty()
}

impl Order {
    /// Whether a key names its field as its `by` asks: `latest` none,
    /// every other a field. The fault, with the field it names if any.
    pub fn misfit(&self) -> Option<(Option<FieldName>, Case)> {
        match (self.by, self.field.as_str().is_empty()) {
            (OrderBy::Latest, false) => {
                let field = self.field.clone();
                Some((Some(field.clone()), Case::LatestTakesNoField { field }))
            }
            (OrderBy::Latest, true) | (_, false) => None,
            (_, true) => Some((None, Case::OrderNamesNoField)),
        }
    }
}

/// An aggregate function over a set of records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AggFunc {
    /// How many records.
    Count,
    /// The sum of a field; exact for decimals.
    Sum,
    /// The smallest value of a field.
    Min,
    /// The largest value of a field.
    Max,
    /// The mean of a field.
    Avg,
    /// The value of a field on the member whose `by` comes first in its
    /// order, ties by the least key.
    First,
    /// The value of a field on the member whose `by` comes last in its
    /// order, ties by the least key.
    Last,
}

/// One aggregate an answer carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AggMeasure {
    /// The name the result is reported under.
    pub name: FieldName,
    /// The function.
    pub func: AggFunc,
    /// The field it folds (none for `count`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<FieldName>,
    /// For `first` and `last`: the field whose order picks the member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<FieldName>,
}

/// An aggregation: measures, optionally per group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aggregate {
    /// The measures.
    pub measures: Vec<AggMeasure>,
    /// What forms one group each: fields' values, or named expressions';
    /// empty is one group.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_by: Vec<GroupKey>,
}

/// One key of an aggregate's grouping. A field name groups by that
/// field's value, as it is written: `"partner"`. A named expression
/// groups by its value per record, answered under `name` in the group's
/// `by`: `{"name": "month", "expr": "date_bucket(due_on, 'month')"}`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum GroupKey {
    /// A field's value.
    Field(FieldName),
    /// An expression's value, under a name of its own.
    Named {
        /// The name the group's value is answered under.
        name: FieldName,
        /// The expression, evaluated per record as a `where` is.
        expr: crate::expr::Condition,
    },
}

impl<'de> Deserialize<'de> for GroupKey {
    /// A text is a field; anything else is read as a named key, so that a
    /// member it does not take is named, which an untagged enum's error
    /// does not do. A named key is an object: a list is no key, though a
    /// struct reads from one.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<GroupKey, D::Error> {
        const EXPECTING: &str = "a field's name, or an object with `name` and `expr`";
        #[derive(Deserialize)]
        #[serde(
            deny_unknown_fields,
            expecting = "a field's name, or an object with `name` and `expr`"
        )]
        struct Named {
            name: FieldName,
            expr: Condition,
        }
        let named = match Value::deserialize(d)? {
            Value::String(field) => return Ok(GroupKey::Field(field.into())),
            Value::Array(_) => {
                let seq = serde::de::Unexpected::Seq;
                return Err(serde::de::Error::invalid_type(seq, &EXPECTING));
            }
            other => serde_json::from_value::<Named>(other),
        };
        let named = named.map_err(serde::de::Error::custom)?;
        let (name, expr) = (named.name, named.expr);
        Ok(GroupKey::Named { name, expr })
    }
}

impl GroupKey {
    /// The name the key's value is answered under.
    pub fn name(&self) -> &FieldName {
        match self {
            GroupKey::Field(f) => f,
            GroupKey::Named { name, .. } => name,
        }
    }

    /// The field its value comes from: the field, or the first one its
    /// expression reads. A term that does not parse, which a declaration
    /// refuses, answers its own name; a read parses its terms first.
    pub fn source(&self) -> FieldName {
        match self {
            GroupKey::Field(f) => f.clone(),
            GroupKey::Named { name, expr } => (expr.typed().ok())
                .and_then(|e| e.fields_read().into_iter().next().cloned())
                .unwrap_or_else(|| name.clone()),
        }
    }
}

impl From<&str> for GroupKey {
    fn from(field: &str) -> GroupKey {
        GroupKey::Field(FieldName::from(field))
    }
}

impl From<FieldName> for GroupKey {
    fn from(field: FieldName) -> GroupKey {
        GroupKey::Field(field)
    }
}

/// `find`: records of one type, filtered, ordered and paged, or
/// aggregated. It subsumes listing, counting, summing, ranges and
/// grouping; a view type is found like any other type.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Find {
    /// Which records, in the one expression grammar.
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    pub filter: Option<Condition>,
    /// Sort keys, most significant first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order_by: Vec<Order>,
    /// At most this many rows; the lake's default when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Continue after an earlier page. The cursor carries the position
    /// its first page was read at and the clock that page read; every
    /// page it continues is read at that position under that clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Cursor>,
    /// Continue strictly after a sort position the caller names: the
    /// position a cursor carries, said in the open. The read is pinned by
    /// `at` as any `find` is, so without `as_of` it reads the head, and
    /// it carries no clock: the page reads the clock its `at` gives. Given
    /// with `cursor` or `aggregate`, it is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<After>,
    /// Skip this many rows of the order before the page: the page a
    /// table jumps to. It reads and drops the rows it skips, so its cost
    /// grows with it; at most the lake's `max_offset`. Given with
    /// `cursor`, `after` or `aggregate`, it is refused
    /// (`docs/decisions/045-a-table-reads-a-page-and-its-total.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    /// Answer, beside the page, how many records match, at the answer's
    /// position: counted only when asked. Given with `aggregate`, it is
    /// refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub total: bool,
    /// Answer, beside the page, how many retired records match, at the
    /// answer's position: those its reader would be answered were they
    /// live, none of a view's. Counted only when asked; given with
    /// `aggregate`, it is refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
    /// Aggregate instead of listing records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aggregate: Option<Aggregate>,
    /// Return each field's provenance with its value.
    #[serde(default)]
    pub with_meta: bool,
    /// Count only the records this source brought: those of which the
    /// reader would be shown, with `with_meta`, a field the source wrote
    /// as it ingested. Given only with an `aggregate` of plain `count()`
    /// measures; beside a page, `total`, `retired` or another aggregate,
    /// it is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brought_by: Option<SourceId>,
    /// The values bound to the view's parameters.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: Params,
    /// The time axes.
    #[serde(default, flatten)]
    pub at: ReadAt,
}

/// `find`'s members: its own, and its time axes read as a [`ReadAt`]
/// beside them rather than flattened into a buffer.
impl<'de> Deserialize<'de> for Find {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Find, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(default, rename = "where")]
            filter: Option<Condition>,
            #[serde(default)]
            order_by: Vec<Order>,
            #[serde(default)]
            limit: Option<u32>,
            #[serde(default)]
            cursor: Option<Cursor>,
            #[serde(default)]
            after: Option<After>,
            #[serde(default)]
            offset: Option<u32>,
            #[serde(default)]
            total: bool,
            #[serde(default)]
            retired: bool,
            #[serde(default)]
            aggregate: Option<Aggregate>,
            #[serde(default)]
            with_meta: bool,
            #[serde(default)]
            brought_by: Option<SourceId>,
            #[serde(default)]
            params: Params,
        }
        crate::strict::struct_read(
            d,
            "Find",
            &[
                "where",
                "order_by",
                "limit",
                "cursor",
                "after",
                "offset",
                "total",
                "retired",
                "aggregate",
                "with_meta",
                "brought_by",
                "params",
                "as_of",
                "valid_at",
            ],
            |wire: Wire, at| Find {
                filter: wire.filter,
                order_by: wire.order_by,
                limit: wire.limit,
                cursor: wire.cursor,
                after: wire.after,
                offset: wire.offset,
                total: wire.total,
                retired: wire.retired,
                aggregate: wire.aggregate,
                with_meta: wire.with_meta,
                brought_by: wire.brought_by,
                params: wire.params,
                at,
            },
        )
    }
}

/// A sort position in `find`'s one order: the row that sorts at `values`
/// under `order_by`, with key `key`
/// (`docs/decisions/029-every-answer-has-one-order.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct After {
    /// The sort keys' values, in `order_by` order; `null` where the row
    /// has no value for a key.
    pub values: Vec<Value>,
    /// The row's key, which breaks ties.
    pub key: RecordKey,
}

/// One act that thinned a type past a horizon, as a read names what it
/// can no longer answer (`docs/decisions/102-a-thinned-series-keeps-its-roll-ups.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThinnedAct {
    /// The type the act took records of.
    #[serde(rename = "type")]
    pub ty: TypeName,
    /// The field of instants or dates the act judged.
    pub by: FieldName,
    /// The horizon: the act took the records whose field was certainly
    /// before it.
    pub before: Timestamp,
    /// The last position the act had got through.
    pub through: Position,
    /// How many records it had taken.
    pub gone: u64,
}

crate::tagged_enum! {
    tag = "shape", names = "snake_case", permit;
    /// The answer to `find`.
    #[derive(Clone, Debug, PartialEq, Serialize)]
    #[serde(tag = "shape", rename_all = "snake_case")]
    pub enum Found {
        /// A page of records.
        Records {
            /// The records.
            rows: Vec<Record>,
            /// Where the next page starts, if there is one.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            next_cursor: Option<Cursor>,
            /// How many records match, when `total` asked for it: at the
            /// answer's position, so every page of one walk says the same.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            total: Option<u64>,
            /// How many retired records match, when `retired` asked for it, at
            /// the same position.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            retired: Option<u64>,
            /// The acts that thinned the type this page answers, oldest first;
            /// for a view, those on its sources.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            thinned: Vec<ThinnedAct>,
            /// How many of the type's or the view's groups a read at an
            /// earlier position could not answer because they are stranded,
            /// and so answer at the head alone.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            stranded: Option<u64>,
        },
        /// Aggregated groups.
        Groups {
            /// One row per group.
            rows: Vec<Group>,
            /// The acts that thinned the type or the view's sources, oldest
            /// first.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            thinned: Vec<ThinnedAct>,
            /// How many groups the read could not answer because they are
            /// stranded, and so answer at the head alone.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            stranded: Option<u64>,
        },
    }
}

/// One group of an aggregation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    /// The grouping fields' values.
    pub by: BTreeMap<FieldName, Value>,
    /// The measures' results.
    pub values: BTreeMap<FieldName, Value>,
    /// Whether the group is stranded: it held a member the act thinned,
    /// so it answers its kept record and never a computation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stranded: bool,
}

/// `get`: one record by key.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Get {
    /// The record's key.
    pub key: RecordKey,
    /// Return each field's provenance with its value.
    #[serde(default)]
    pub with_meta: bool,
    /// The values bound to the view's parameters.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: Params,
    /// The time axes.
    #[serde(default, flatten)]
    pub at: ReadAt,
}

/// `get`'s members, read as [`Find`]'s are.
impl<'de> Deserialize<'de> for Get {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Get, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            key: RecordKey,
            #[serde(default)]
            with_meta: bool,
            #[serde(default)]
            params: Params,
        }
        crate::strict::struct_read(
            d,
            "Get",
            &["key", "with_meta", "params", "as_of", "valid_at"],
            |wire: Wire, at| Get {
                key: wire.key,
                with_meta: wire.with_meta,
                params: wire.params,
                at,
            },
        )
    }
}

/// How much of one embedding field is embedded, as
/// `LakeStore::vector_coverage` answers it at the head. A host waits on
/// `due` alone: `refused` never falls by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct VectorCoverage {
    /// The field.
    pub field: FieldName,
    /// Live records whose field holds a vector.
    pub embedded: u64,
    /// Live records whose field holds no vector although its `embed.from`
    /// fields hold text: never embedded, or failed and asked again by the
    /// lake; `failed` of them failed. A text refused for good is not due.
    pub due: u64,
    /// Of `due`, the live records whose recorded output for their current
    /// input is a failure that is not a refusal: the lake asks the backend
    /// for them again, at a writer's open, at `bind_embed` and on a timer
    /// while it is open and bound.
    #[serde(default)]
    pub failed: u64,
    /// Live records whose `embed.from` text the embedder refused for good
    /// (`Refusal::Invalid`, recorded as `{"error": …, "refused": true}` for
    /// the record's current input). The record gets no vector unless that
    /// text changes, and then it is due again.
    #[serde(default)]
    pub refused: u64,
}

impl VectorCoverage {
    /// No record counted yet for `field`.
    pub fn of(field: FieldName) -> Self {
        VectorCoverage {
            field,
            embedded: 0,
            due: 0,
            failed: 0,
            refused: 0,
        }
    }
}

#[cfg(test)]
mod tests;
