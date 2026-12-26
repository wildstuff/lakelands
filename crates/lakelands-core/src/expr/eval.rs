//! What an expression means: the one evaluator every filter, guard,
//! derived field, constraint and view measure goes through.
//!
//! An expression computes a [`Val`]: null, a boolean, an exact decimal,
//! text, an instant, a duration, or an opaque JSON value. Record values
//! enter by their JSON form (`docs/log-format.md` §5): a JSON number and a
//! decimal string are both numbers where one is needed, and timestamp text
//! is an instant when compared with an instant.
//!
//! - **Absent never matches.** A field with no value is null. A comparison
//!   with a null operand is false, `!=` included, so a filter never selects
//!   a record for what it does not hold; `is null` asks. Arithmetic and
//!   functions on null give null; `coalesce` picks the first non-null.
//! - **The declared type orders.** A path to a text, reference or bytes
//!   field is [`Val::Str`] (the scope's `kind` says so): it compares as
//!   text with text, never as a number or an instant, and has no order
//!   with a number or `now()`. A number-like literal or function result
//!   stays loose text: `1 = 1.0`, `'10' > 9`, `n > '9'` read as decimals,
//!   else instants as instants, else text; so does `previous`, `preceding`,
//!   a series' `highest`/`lowest` and a paired value (record 023). A boolean equals only a
//!   boolean and has no order.
//! - **Arithmetic is exact and checked.** Never through a binary float;
//!   overflow and division by zero are errors. Instant ± duration is an
//!   instant; instant − instant a duration; duration ÷ duration a number;
//!   duration × or ÷ number a duration, to the microsecond.
//! - **`and`, `or` and `if` are lazy.** Only the deciding operands are
//!   evaluated, so `if(b != 0, a / b, 0)` never divides by zero. A
//!   non-boolean operand counts as false.
//! - **Text functions count characters,** not bytes. `replace` with an
//!   empty pattern changes nothing. `matches` takes an I-Regexp (RFC 9485)
//!   and matches the whole text.
//! - **`round` rounds half away from zero;** `floor` is the greatest whole
//!   number not above its operand.
//! - **Time is the caller's.** `now()` and `today()` read the scope's
//!   clock: the fold binds it to the `known_at` of the event it folds, so a
//!   replay computes the same value; a read binds it to the read's time.
//!
//! An expression that cannot be evaluated is a [`Case`]. What it means is
//! the caller's posture: a failed filter does not match, a failed group key
//! is null, a guard does not fire, a derived field is cleared. One record's
//! value never fails a read of the others. What can never be evaluated is
//! refused before any record runs (`lakelands_api::expr::kind`).

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::str::FromStr;

use lakelands_api::error::{Case, Operand};
use lakelands_api::expr::{ArithOp, CmpOp, Expr, Func, Literal, func_name, zone};
pub use lakelands_api::expr::{Place, check};
use lakelands_api::ontology::{StorageKind, TypeDecl};
use lakelands_api::{FieldMeta, FieldName, Timestamp};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::Value;

/// One value an expression computes.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    /// Absent, or cleared.
    Null,
    /// A boolean.
    Bool(bool),
    /// An exact decimal number.
    Num(Decimal),
    /// Text.
    Text(String),
    /// Text a field declared `text`, `reference` or `bytes` holds: it
    /// compares and sorts as its bytes and never reads as a number or an
    /// instant.
    Str(String),
    /// A UTC instant.
    Time(Timestamp),
    /// A span of time, in microseconds.
    Duration(i64),
    /// A JSON array or object, compared whole and never looked into.
    Json(Value),
}

/// The result of an evaluation: a value, or the case of why it has none.
pub type Result<T> = std::result::Result<T, Case>;

pub(crate) fn err<T>(case: Case) -> Result<T> {
    Err(case)
}

/// What an expression can see.
pub trait Scope {
    /// The value at a path: a field, or `<name>.<field>` of a record a
    /// pattern's row binds. `None` when absent.
    fn value(&self, path: &[FieldName]) -> Option<Value>;

    /// In a guard: the field's value before the write. `None` outside a
    /// write, for a record the write creates, or for an absent field.
    fn previous(&self, _field: &FieldName) -> Option<Value> {
        None
    }

    /// In a constraint: `field` of the record before this one in the
    /// series `series` names, its `by` and then its matched fields. `None`
    /// where none is or the field is absent.
    fn preceding(&self, _series: &[FieldName], _field: &FieldName) -> Option<Value> {
        None
    }

    /// In a field computed at the read or a guard: `field` of the record
    /// of another type in force in the pairing `series` names
    /// ([`Pairing::series`](lakelands_api::expr::Pairing::series)). `None`
    /// where none is or the field is absent.
    fn paired(&self, _series: &[FieldName], _field: &FieldName) -> Option<Value> {
        None
    }

    /// Whether this is a guard over a write (`changed`, `previous`).
    fn in_write(&self) -> bool {
        false
    }

    /// In a guard: whether the write retires the record.
    fn retiring(&self) -> bool {
        false
    }

    /// Whether every operand is read even after one decides: a strict
    /// guard's (lakelands#1215).
    fn eager(&self) -> bool {
        false
    }

    /// In a guard: whether the write found no live record under its key.
    fn creating(&self) -> bool {
        false
    }

    /// The declared kind of the top-level field a path starts at. `None`
    /// where the scope does not know it: its text then stays loose.
    fn kind(&self, _path: &[FieldName]) -> Option<StorageKind> {
        None
    }

    /// The provenance of a field, when the scope carries it.
    fn meta(&self, _field: &FieldName) -> Option<FieldMeta> {
        None
    }

    /// The value of the lake's `sys.setting` record with this key.
    fn setting(&self, _key: &str) -> Option<Value> {
        None
    }

    /// The value a read binds to the view parameter of this name. `None`
    /// outside a view's `where` and `measures`.
    fn param(&self, _name: &str) -> Option<Value> {
        None
    }

    /// The clock `now()` and `today()` read.
    fn now(&self) -> Timestamp;

    /// What `today()` reads: the day of the lake's calendar holding the
    /// clock, cut in the zone its `zone` setting names (101).
    fn today(&self) -> Timestamp {
        let zone = self.setting(lakelands_api::seam::ZONE_SETTING);
        let zone = lakelands_api::seam::zone(zone.as_ref());
        Timestamp(zone::day(self.now().0, zone))
    }

    /// In a verb: whether the path that begins at `relation` reaches a
    /// record. `None` outside a verb.
    fn exists(&self, _relation: &FieldName) -> Option<bool> {
        None
    }

    /// In a read: whether the record is a member of the set `set` as it
    /// is kept, where its `where` reads across an edge. `None` elsewhere.
    fn in_set(&self, _set: &str) -> Option<bool> {
        None
    }

    /// An aggregate function over the set of records in scope. `None` where
    /// no set is in scope: over one record an aggregate has no meaning.
    fn aggregate(&self, _func: Func, _args: &[Expr]) -> Option<Result<Val>> {
        None
    }
}

/// The plainest scope: one record's fields and their provenance, the
/// lake's settings as of the position read, and a clock.
#[derive(Clone, Copy, Debug)]
pub struct RecordScope<'a> {
    /// The record's fields.
    pub fields: &'a BTreeMap<FieldName, Value>,
    /// Per-field provenance; none where no record stands.
    pub meta: Option<&'a BTreeMap<FieldName, FieldMeta>>,
    /// The lake's settings by key, as of the position read.
    pub settings: Option<&'a BTreeMap<String, Value>>,
    /// The clock.
    pub now: Timestamp,
    /// The type's declaration, which says what a field's text is.
    pub decl: Option<&'a TypeDecl>,
}

impl Scope for RecordScope<'_> {
    fn value(&self, path: &[FieldName]) -> Option<Value> {
        lookup(self.fields, path)
    }

    fn kind(&self, path: &[FieldName]) -> Option<StorageKind> {
        decl_kind(self.decl, path)
    }

    fn meta(&self, field: &FieldName) -> Option<FieldMeta> {
        self.meta.and_then(|m| m.get(field)).cloned()
    }

    fn setting(&self, key: &str) -> Option<Value> {
        self.settings.and_then(|s| s.get(key)).cloned()
    }

    fn now(&self) -> Timestamp {
        self.now
    }
}

/// A guard over a write: the record after and before it, with provenance,
/// settings and the event's time.
pub struct WriteScope<'a> {
    /// The record's fields after the write.
    pub after: &'a BTreeMap<FieldName, Value>,
    /// The record's fields before the write; `None` for a create.
    pub before: Option<&'a BTreeMap<FieldName, Value>>,
    /// Whether the write retires the record (live before, retired after);
    /// the fields are kept, so only this tells it from an update.
    pub retiring: bool,
    /// Per-field provenance after the write, if kept.
    pub meta: Option<&'a BTreeMap<FieldName, FieldMeta>>,
    /// The lake's settings, by key.
    pub settings: Option<&'a BTreeMap<String, Value>>,
    /// In a constraint or a guard, the record before this one in each
    /// series it reads, as the write resolved it; none where it found none.
    pub preceding: Option<&'a Preceding>,
    /// In a field computed at the read or a guard, the record in force in
    /// each series it pairs by, as the read or the write resolved it; kept
    /// apart from `preceding`, whose series can be spelled alike.
    pub paired: Option<&'a Preceding>,
    /// The `known_at` of the event being folded.
    pub now: Timestamp,
    /// The type's declaration, which says what a field's text is.
    pub decl: Option<&'a TypeDecl>,
}

/// The kind of the field a path starts at, read from a declaration.
pub fn decl_kind(decl: Option<&TypeDecl>, path: &[FieldName]) -> Option<StorageKind> {
    Some(*crate::engines::field_kind(decl?, path.first()?)?)
}

/// The records before a written one, by series: its `by` and then its
/// matched fields, as `preceding` names them; or those in force at one,
/// by [`Pairing::series`](lakelands_api::expr::Pairing::series).
pub type Preceding = BTreeMap<Vec<FieldName>, BTreeMap<FieldName, Value>>;

impl Scope for WriteScope<'_> {
    fn value(&self, path: &[FieldName]) -> Option<Value> {
        lookup(self.after, path)
    }

    fn kind(&self, path: &[FieldName]) -> Option<StorageKind> {
        decl_kind(self.decl, path)
    }

    fn previous(&self, field: &FieldName) -> Option<Value> {
        self.before.and_then(|b| b.get(field)).cloned()
    }

    fn preceding(&self, series: &[FieldName], field: &FieldName) -> Option<Value> {
        let record = self.preceding?.get(series)?;
        record.get(field).filter(|v| !v.is_null()).cloned()
    }

    fn paired(&self, series: &[FieldName], field: &FieldName) -> Option<Value> {
        let record = self.paired?.get(series)?;
        record.get(field).filter(|v| !v.is_null()).cloned()
    }

    fn in_write(&self) -> bool {
        true
    }

    fn retiring(&self) -> bool {
        self.retiring
    }

    fn creating(&self) -> bool {
        self.before.is_none()
    }

    fn meta(&self, field: &FieldName) -> Option<FieldMeta> {
        self.meta.and_then(|m| m.get(field)).cloned()
    }

    fn setting(&self, key: &str) -> Option<Value> {
        self.settings.and_then(|s| s.get(key)).cloned()
    }

    fn now(&self) -> Timestamp {
        self.now
    }
}

/// A one-segment path reads a field; a longer path reads into a JSON
/// object stored in that field.
pub fn lookup(fields: &BTreeMap<FieldName, Value>, path: &[FieldName]) -> Option<Value> {
    let (first, rest) = path.split_first()?;
    let mut v = fields.get(first)?;
    for seg in rest {
        v = v.get(seg.as_str())?;
    }
    (!v.is_null()).then(|| v.clone())
}

/// A record value as a [`Val`].
pub fn from_json(v: &Value) -> Val {
    match v {
        Value::Null => Val::Null,
        Value::Bool(b) => Val::Bool(*b),
        Value::Number(n) => decimal_of_number(n).map_or(Val::Json(v.clone()), Val::Num),
        Value::String(s) => Val::Text(s.clone()),
        Value::Array(_) | Value::Object(_) => Val::Json(v.clone()),
    }
}

fn decimal_of_number(n: &serde_json::Number) -> Option<Decimal> {
    if let Some(i) = n.as_i64() {
        return Some(Decimal::from(i));
    }
    if let Some(u) = n.as_u64() {
        return Some(Decimal::from(u));
    }
    // A float enters by its shortest decimal form, never by its binary
    // expansion: 0.1 is 0.1.
    let shortest = crate::canonical::number(n.as_f64()?);
    // `1e+21`: a decimal reads no sign on the exponent.
    Decimal::from_str(&shortest)
        .or_else(|_| Decimal::from_scientific(&shortest.replace("e+", "e")))
        .ok()
}

/// Evaluate an expression in a scope.
pub fn eval(e: &Expr, scope: &dyn Scope) -> Result<Val> {
    match e {
        Expr::Lit { value } => Ok(literal(value)?),
        Expr::Path { path } => Ok(scope.value(path).as_ref().map_or(Val::Null, |v| {
            match (from_json(v), scope.kind(path)) {
                (
                    Val::Text(s),
                    Some(StorageKind::Text | StorageKind::Reference | StorageKind::Bytes),
                ) => Val::Str(s),
                (v, _) => v,
            }
        })),
        Expr::Cmp { cmp, lhs, rhs } => {
            let (l, r) = (eval(lhs, scope)?, eval(rhs, scope)?);
            Ok(Val::Bool(compare(*cmp, &l, &r)?))
        }
        Expr::Arith { arith, lhs, rhs } => arith_op(*arith, eval(lhs, scope)?, eval(rhs, scope)?),
        Expr::Neg { arg } => match eval(arg, scope)? {
            Val::Null => Ok(Val::Null),
            Val::Duration(d) => Ok(Val::Duration(d.checked_neg().ok_or_else(overflow)?)),
            v => Ok(Val::Num(-number(&v)?)),
        },
        // The first operand that decides stops the evaluation.
        Expr::And { args } | Expr::Or { args } => {
            let or = matches!(e, Expr::Or { .. });
            let mut decided = false;
            for a in args {
                decided |= truthy(&eval(a, scope)?) == or;
                if decided && !scope.eager() {
                    break;
                }
            }
            Ok(Val::Bool(decided == or))
        }
        Expr::Not { arg } => Ok(Val::Bool(!truthy(&eval(arg, scope)?))),
        Expr::In { arg, list } => {
            let v = eval(arg, scope)?;
            let mut found = false;
            for item in list {
                found |= compare(CmpOp::Eq, &v, &eval(item, scope)?)?;
                if found && !scope.eager() {
                    break;
                }
            }
            Ok(Val::Bool(found))
        }
        Expr::IsNull { arg } => Ok(Val::Bool(eval(arg, scope)? == Val::Null)),
        Expr::Call { func, args } => call(*func, args, scope),
    }
}

/// The instant, in UTC, at which the bucket of `unit` holding `t` starts:
/// midnight of the day, Monday 00:00 of the ISO week, or the first of the
/// month, of the quarter's first month, or of January.
fn bucket_start(t: Timestamp, unit: &str) -> Result<Timestamp> {
    const DAY: i64 = 86_400_000_000;
    let days = t.0.div_euclid(DAY);
    let (y, m, _) = t.date();
    let first = |month: u32| Timestamp::from_date(y, month, 1).ok_or_else(overflow);
    match unit {
        "day" => Ok(Timestamp(days * DAY)),
        // 1970-01-01 was a Thursday: Monday is three days before it.
        "week" => Ok(Timestamp((days - (days + 3).rem_euclid(7)) * DAY)),
        "month" => first(m),
        "quarter" => first((m - 1) / 3 * 3 + 1),
        "year" => first(1),
        other => err(Case::BucketUnit { unit: other.into() }),
    }
}

/// `e` with every `param('name')` replaced by the literal `values` holds
/// for that name; a name it does not hold is left as the call, which reads
/// null.
pub fn bind_params(e: &Expr, values: &BTreeMap<String, Literal>) -> Expr {
    lakelands_api::expr::rewrite(e, &|x| match x {
        Expr::Call {
            func: Func::Param,
            args,
        } => {
            let value = quoted(args.first()).and_then(|name| values.get(name));
            value.map(|v| Expr::Lit { value: v.clone() })
        }
        _ => None,
    })
}

/// The names every `param('name')` in `e` reads, added to `out`.
pub fn params_read(e: &Expr, out: &mut std::collections::BTreeSet<String>) {
    if let Expr::Call {
        func: Func::Param,
        args,
    } = e
    {
        if let Some(name) = quoted(args.first()) {
            out.insert(name.clone());
        }
    } else {
        super::children(e).for_each(|c| params_read(c, out));
    }
}

/// The text of a quoted literal.
fn quoted(e: Option<&Expr>) -> Option<&String> {
    match e {
        Some(Expr::Lit {
            value: Literal::Text(t),
        }) => Some(t),
        _ => None,
    }
}

/// Whether a condition holds: true only when it evaluates to `true`. A
/// null or a non-boolean does not hold.
pub fn holds(e: &Expr, scope: &dyn Scope) -> Result<bool> {
    Ok(truthy(&eval(e, scope)?))
}

/// Whether a condition holds where every field it reads, and every
/// `previous(f)`, has a value: a read of one absent or null fails it as a
/// whole, whatever `not`, `and`, `or` or `changed` around it would make of
/// a null. A trigger's `when_strict` (lakelands#1215).
pub fn holds_strict(e: &Expr, scope: &dyn Scope) -> Result<bool> {
    let strict = Strict {
        inner: scope,
        absent: std::cell::Cell::new(false),
    };
    let held = holds(e, &strict)?;
    Ok(held && !strict.absent.get())
}

/// A scope that notes a read of a field, or of its value before the
/// write, that has none.
struct Strict<'a> {
    inner: &'a dyn Scope,
    absent: std::cell::Cell<bool>,
}

impl Strict<'_> {
    fn noted(&self, v: Option<Value>) -> Option<Value> {
        let v = v.filter(|v| !v.is_null());
        self.absent.set(self.absent.get() || v.is_none());
        v
    }
}

impl Scope for Strict<'_> {
    fn kind(&self, path: &[FieldName]) -> Option<lakelands_api::ontology::StorageKind> {
        self.inner.kind(path)
    }

    fn value(&self, path: &[FieldName]) -> Option<Value> {
        self.noted(self.inner.value(path))
    }
    fn previous(&self, field: &FieldName) -> Option<Value> {
        self.noted(self.inner.previous(field))
    }
    fn preceding(&self, series: &[FieldName], field: &FieldName) -> Option<Value> {
        self.noted(self.inner.preceding(series, field))
    }
    fn paired(&self, series: &[FieldName], field: &FieldName) -> Option<Value> {
        self.noted(self.inner.paired(series, field))
    }
    fn in_write(&self) -> bool {
        self.inner.in_write()
    }
    fn retiring(&self) -> bool {
        self.inner.retiring()
    }
    fn eager(&self) -> bool {
        true
    }
    fn creating(&self) -> bool {
        self.inner.creating()
    }
    fn meta(&self, field: &FieldName) -> Option<FieldMeta> {
        self.inner.meta(field)
    }
    fn setting(&self, key: &str) -> Option<Value> {
        self.inner.setting(key)
    }
    fn param(&self, name: &str) -> Option<Value> {
        self.inner.param(name)
    }
    fn now(&self) -> Timestamp {
        self.inner.now()
    }
    fn today(&self) -> Timestamp {
        self.inner.today()
    }
    fn exists(&self, relation: &FieldName) -> Option<bool> {
        self.inner.exists(relation)
    }
    fn in_set(&self, set: &str) -> Option<bool> {
        self.inner.in_set(set)
    }
    fn aggregate(&self, func: Func, args: &[Expr]) -> Option<Result<Val>> {
        self.inner.aggregate(func, args)
    }
}

fn truthy(v: &Val) -> bool {
    *v == Val::Bool(true)
}

/// `add_months` and `end_of`: the calendar arithmetic is [`zone::moved`]'s;
/// here the values are read and its `None` is told apart.
fn calendar(func: Func, vals: &[Val]) -> Result<Val> {
    let form = || Case::CalendarArguments {
        name: func_name(func).to_owned(),
    };
    let zone = match vals.get(2) {
        None => None,
        Some(Val::Text(zone)) => Some(zone.as_str()),
        Some(_) => return err(form()),
    };
    let (Some(t), false) = (as_time(&vals[0]), matches!(vals[1], Val::Null)) else {
        return Ok(Val::Null);
    };
    let step = match (func, &vals[1]) {
        (Func::EndOf, Val::Text(unit)) => zone::Step::End(unit),
        (Func::EndOf, _) => return err(form()),
        (_, n) => {
            let n = number(n)?;
            if !n.fract().is_zero() {
                return err(Case::MonthsNotWhole {
                    number: n.to_string(),
                });
            }
            zone::Step::Months(n.to_i64().ok_or_else(overflow)?)
        }
    };
    let date = is_date(&vals[0]);
    match zone::moved(t.0, date, step, zone) {
        Some(at) => Ok(Val::Time(Timestamp(at))),
        None => match (zone, step) {
            (Some(z), _) if !zone::known(z) => err(Case::BucketZone { zone: z.to_owned() }),
            // A unit it does not know, else an instant past the calendar.
            (_, zone::Step::End(unit)) => bucket_start(t, unit).and(Err(overflow())),
            _ => Err(overflow()),
        },
    }
}

/// Whether `v` is a `date`'s value, a day and no instant.
fn is_date(v: &Val) -> bool {
    matches!(v, Val::Text(day) if day.len() == 10)
}

fn overflow() -> Case {
    Case::Overflow
}

fn literal(l: &Literal) -> Result<Val> {
    Ok(match l {
        Literal::Null => Val::Null,
        Literal::Bool(b) => Val::Bool(*b),
        Literal::Number(n) => {
            Val::Num(Decimal::from_str(n).or_else(|_| err(Case::NotExact { number: n.clone() }))?)
        }
        Literal::Text(t) => Val::Text(t.clone()),
        Literal::Duration(d) => Val::Duration(*d),
    })
}

/// A value as an exact number, if it reads as one.
pub(crate) fn as_number(v: &Val) -> Option<Decimal> {
    match v {
        Val::Num(d) => Some(*d),
        Val::Text(s) | Val::Str(s) => Decimal::from_str(s).ok(),
        _ => None,
    }
}

fn number(v: &Val) -> Result<Decimal> {
    as_number(v).ok_or_else(|| Case::NotANumber { value: operand(v) })
}

/// A value as the instant it denotes, if it reads as one. A text is read
/// without the bound of the years 0000 to 9999: `'9999-12-31T23:30:00-01:00'`
/// is after every instant a field holds, not a text to compare letter by
/// letter. What is written is judged where it lands.
pub(crate) fn as_time(v: &Val) -> Option<Timestamp> {
    match v {
        Val::Time(t) => Some(*t),
        Val::Text(s) => Timestamp::denoted(s).ok(),
        _ => None,
    }
}

/// A value as a case names it.
pub(crate) fn operand(v: &Val) -> Box<Operand> {
    Box::new(match v {
        Val::Null => Operand::Null,
        Val::Bool(value) => Operand::Boolean { value: *value },
        Val::Num(d) => Operand::Number {
            value: d.to_string(),
        },
        Val::Text(value) | Val::Str(value) => Operand::Text {
            value: value.clone(),
        },
        Val::Time(value) => Operand::Instant { value: *value },
        Val::Duration(micros) => Operand::Duration { micros: *micros },
        Val::Json(_) => Operand::Json,
    })
}

/// The order of two non-null values, when they have one: a [`Val::Str`]
/// as text with text and none with anything else; else numbers (and
/// number-like loose text) numerically, instants, durations, other text as
/// text. A number against other text, a boolean against a non-boolean and
/// JSON have none.
fn order(l: &Val, r: &Val) -> Option<Ordering> {
    match (l, r) {
        (Val::Str(a), Val::Str(b) | Val::Text(b)) | (Val::Text(a), Val::Str(b)) => {
            return Some(a.cmp(b));
        }
        (Val::Str(_), _) | (_, Val::Str(_)) => return None,
        _ => {}
    }
    if let (Some(a), Some(b)) = (as_number(l), as_number(r)) {
        return Some(a.cmp(&b));
    }
    match (l, r) {
        (Val::Duration(a), Val::Duration(b)) => Some(a.cmp(b)),
        (Val::Time(_), _) | (_, Val::Time(_)) => Some(as_time(l)?.cmp(&as_time(r)?)),
        (Val::Text(a), Val::Text(b)) => Some(match (as_time(l), as_time(r)) {
            (Some(x), Some(y)) => x.cmp(&y),
            _ => a.cmp(b),
        }),
        _ => None,
    }
}

/// A comparison. It never fails: null on either side, or kinds that do not
/// compare, make every operator false, `!=` included, so a filter over
/// mixed data skips what does not match rather than failing the read.
pub fn compare(op: CmpOp, l: &Val, r: &Val) -> Result<bool> {
    if *l == Val::Null || *r == Val::Null {
        return Ok(false);
    }
    let same = match (l, r) {
        (Val::Bool(a), Val::Bool(b)) => Some(a == b),
        (Val::Json(a), Val::Json(b)) => Some(a == b),
        (Val::Bool(_) | Val::Json(_), _) | (_, Val::Bool(_) | Val::Json(_)) => None,
        _ => order(l, r).map(Ordering::is_eq),
    };
    Ok(match op {
        CmpOp::Eq => same == Some(true),
        CmpOp::Ne => same == Some(false),
        CmpOp::Lt => order(l, r).is_some_and(Ordering::is_lt),
        CmpOp::Le => order(l, r).is_some_and(Ordering::is_le),
        CmpOp::Gt => order(l, r).is_some_and(Ordering::is_gt),
        CmpOp::Ge => order(l, r).is_some_and(Ordering::is_ge),
    })
}

fn arith_op(op: ArithOp, l: Val, r: Val) -> Result<Val> {
    if l == Val::Null || r == Val::Null {
        return Ok(Val::Null);
    }
    let time_or_duration = |v: &Val| matches!(v, Val::Time(_) | Val::Duration(_));
    let two_instants_as_text = op == ArithOp::Sub
        && as_number(&l).is_none()
        && as_number(&r).is_none()
        && as_time(&l).is_some()
        && as_time(&r).is_some();
    if time_or_duration(&l) || time_or_duration(&r) || two_instants_as_text {
        return time_arith(op, &l, &r);
    }
    let (a, b) = (number(&l)?, number(&r)?);
    let out = match op {
        ArithOp::Add => a.checked_add(b),
        ArithOp::Sub => a.checked_sub(b),
        ArithOp::Mul => a.checked_mul(b),
        ArithOp::Div => {
            if b.is_zero() {
                return err(Case::DivisionByZero);
            }
            a.checked_div(b)
        }
    };
    out.map(Val::Num).ok_or_else(overflow)
}

fn time_arith(op: ArithOp, l: &Val, r: &Val) -> Result<Val> {
    let shift = |t: Timestamp, d: i64, sign: i64| {
        d.checked_mul(sign)
            .and_then(|d| t.0.checked_add(d))
            .map(|m| Val::Time(Timestamp(m)))
            .ok_or_else(overflow)
    };
    match (op, l, r) {
        (ArithOp::Add, Val::Duration(a), Val::Duration(b)) => {
            a.checked_add(*b).map(Val::Duration).ok_or_else(overflow)
        }
        (ArithOp::Sub, Val::Duration(a), Val::Duration(b)) => {
            a.checked_sub(*b).map(Val::Duration).ok_or_else(overflow)
        }
        (ArithOp::Add, t, Val::Duration(d))
        | (ArithOp::Add, Val::Duration(d), t)
        | (ArithOp::Sub, t, Val::Duration(d)) => match as_time(t) {
            Some(t) => shift(t, *d, if op == ArithOp::Sub { -1 } else { 1 }),
            None => err(Case::NotShiftable { value: operand(t) }),
        },
        (ArithOp::Sub, a, b) => match (as_time(a), as_time(b)) {
            (Some(x), Some(y)) => x.0.checked_sub(y.0).map(Val::Duration).ok_or_else(overflow),
            _ => err(Case::MinusNoMeaning {
                left: operand(a),
                right: operand(b),
            }),
        },
        // A duration by a duration is how many of the one the other holds;
        // a duration by or times a number is a duration, to the microsecond.
        (ArithOp::Div, Val::Duration(a), Val::Duration(b)) if *b != 0 => {
            let n = Decimal::from(*a).checked_div(Decimal::from(*b));
            n.map(Val::Num).ok_or_else(overflow)
        }
        (ArithOp::Div, Val::Duration(_), Val::Duration(_)) => err(Case::DivisionByZero),
        (ArithOp::Mul | ArithOp::Div, Val::Duration(d), n)
        | (ArithOp::Mul, n, Val::Duration(d))
            if as_number(n).is_some() =>
        {
            let n = number(n)?;
            let scaled = match op {
                ArithOp::Div if n.is_zero() => return err(Case::DivisionByZero),
                ArithOp::Div => Decimal::from(*d).checked_div(n),
                _ => Decimal::from(*d).checked_mul(n),
            };
            let micros = scaled.and_then(|m| m.trunc().to_i64());
            micros.map(Val::Duration).ok_or_else(overflow)
        }
        (_, a, b) => err(Case::NotMultiplied {
            left: operand(a),
            right: operand(b),
        }),
    }
}

/// A field's text as a function reads it: what a function computes stays
/// loose text, and a name or a zone it is given is a name.
fn loose(v: Val) -> Val {
    match v {
        Val::Str(s) => Val::Text(s),
        v => v,
    }
}

/// A value as text, for text functions: numbers in their exact form,
/// booleans as `true` / `false`, instants in the canonical form.
fn text(v: &Val) -> Option<String> {
    Some(match v {
        Val::Null => return None,
        Val::Bool(b) => b.to_string(),
        Val::Num(d) => d.normalize().to_string(),
        Val::Text(s) | Val::Str(s) => s.clone(),
        Val::Time(t) => t.to_string(),
        Val::Duration(d) => format!("{d}"),
        Val::Json(j) => j.to_string(),
    })
}

fn usize_of(v: &Val) -> Result<usize> {
    let d = number(v)?;
    if d.is_sign_negative() || !d.fract().is_zero() {
        return err(Case::NotPosition {
            number: d.to_string(),
        });
    }
    d.to_usize().ok_or_else(overflow)
}

fn field_arg<'a>(name: &str, args: &'a [Expr]) -> Result<&'a FieldName> {
    match args.first() {
        Some(Expr::Path { path }) if path.len() == 1 => Ok(&path[0]),
        _ => err(Case::CallTakesField { name: name.into() }),
    }
}

fn call(func: Func, args: &[Expr], scope: &dyn Scope) -> Result<Val> {
    // A typed expression reaches here without the parser's checks; the
    // argument count is checked again so no malformed call can panic.
    let (min, max) = super::arity(func);
    let name = super::func_name(func);
    if args.len() < min || max.is_some_and(|m| args.len() > m) {
        let (name, given) = (name.into(), args.len());
        return err(Case::CallArity { name, given });
    }
    // The functions that decide which arguments to evaluate, or read a
    // field's name rather than its value.
    match func {
        Func::If => {
            let (then, other) = (&args[1], &args[2]);
            if scope.eager() {
                let (then, other) = (eval(then, scope)?, eval(other, scope)?);
                return Ok(if holds(&args[0], scope)? { then } else { other });
            }
            return if holds(&args[0], scope)? {
                eval(then, scope)
            } else {
                eval(other, scope)
            };
        }
        Func::Coalesce => {
            let mut first = None;
            for a in args {
                let v = eval(a, scope)?;
                if v != Val::Null {
                    first.get_or_insert(v);
                    if !scope.eager() {
                        break;
                    }
                }
            }
            return Ok(first.unwrap_or(Val::Null));
        }
        Func::KnownAt | Func::SeenAt => {
            let meta = scope.meta(field_arg(name, args)?);
            return Ok(match (func, meta) {
                (Func::KnownAt, Some(m)) => Val::Time(m.known_at),
                (Func::SeenAt, Some(m)) => m.seen_at.map_or(Val::Null, Val::Time),
                _ => Val::Null,
            });
        }
        Func::Previous | Func::Changed => {
            if !scope.in_write() {
                return err(Case::OnlyInWrite { name: name.into() });
            }
            let field = field_arg(name, args)?;
            let before = scope.previous(field).map_or(Val::Null, |v| from_json(&v));
            if func == Func::Previous {
                return Ok(before);
            }
            let after = scope
                .value(std::slice::from_ref(field))
                .map_or(Val::Null, |v| from_json(&v));
            let same = match (&before, &after) {
                (Val::Null, Val::Null) => true,
                (Val::Null, _) | (_, Val::Null) => false,
                (a, b) => compare(CmpOp::Eq, a, b)?,
            };
            return Ok(Val::Bool(!same));
        }
        Func::Preceding | Func::Highest | Func::Lowest => {
            let named = |a: &Expr| match a {
                Expr::Path { path } if path.len() == 1 => Some(path[0].clone()),
                _ => None,
            };
            let named: Option<Vec<FieldName>> = args.iter().map(named).collect();
            let Some((field, series)) = named.as_deref().and_then(<[_]>::split_first) else {
                return err(Case::CallTakesField { name: name.into() });
            };
            let found = match func {
                Func::Preceding => scope.preceding(series, field),
                f => {
                    let key = lakelands_api::expr::extreme_key(
                        f == Func::Highest,
                        named.as_deref().unwrap_or_default(),
                    );
                    scope.preceding(&key, field)
                }
            };
            return Ok(found.map_or(Val::Null, |v| from_json(&v)));
        }
        Func::InForce => {
            let Some(p) = lakelands_api::expr::Pairing::of(args) else {
                return err(Case::InForceHere);
            };
            let found = scope.paired(&p.series(), p.read);
            return Ok(found.map_or(Val::Null, |v| from_json(&v)));
        }
        Func::Retired => {
            if !scope.in_write() {
                return err(Case::RetiredOnlyInGuard);
            }
            return Ok(Val::Bool(scope.retiring()));
        }
        Func::Created => {
            if !scope.in_write() {
                return err(Case::CreatedOnlyInGuard);
            }
            return Ok(Val::Bool(scope.creating()));
        }
        Func::Exists => {
            let relation = field_arg(name, args)?;
            return scope
                .exists(relation)
                .map_or(err(Case::ExistsHere), |b| Ok(Val::Bool(b)));
        }
        Func::InSet => {
            let Some(set) = quoted(args.first()) else {
                return err(Case::CallTakesQuoted { name: name.into() });
            };
            return (scope.in_set(set)).map_or(err(Case::InSetHere), |b| Ok(Val::Bool(b)));
        }
        f if f.is_aggregate() => {
            if let Some(v) = scope.aggregate(func, args) {
                return v;
            }
            return err(Case::AggregateHere { name: name.into() });
        }
        _ => {}
    }
    let vals = args
        .iter()
        .map(|a| eval(a, scope).map(loose))
        .collect::<Result<Vec<_>>>()?;
    if vals.contains(&Val::Null) && func != Func::Concat {
        return Ok(Val::Null);
    }
    let s = |i: usize| text(&vals[i]).unwrap_or_default();
    Ok(match func {
        Func::Now => Val::Time(scope.now()),
        Func::Today => Val::Time(scope.today()),
        // The value in force on the day of `at`, else of the clock (090).
        Func::Setting => match &vals[0] {
            Val::Text(key) => {
                let at = match vals.get(1) {
                    Some(v) => {
                        as_time(v).ok_or_else(|| Case::SettingTakesDate { value: operand(v) })?
                    }
                    None => scope.now(),
                };
                let periods = scope.setting(&lakelands_api::settings::periods_key(key));
                let value = scope.setting(key);
                value.map_or(Val::Null, |v| {
                    from_json(&lakelands_api::settings::in_force(v, periods.as_ref(), at))
                })
            }
            other => {
                return err(Case::SettingTakesKey {
                    value: operand(other),
                });
            }
        },
        // Answered above, from the scope ([`expand`]).
        Func::InSet => return err(Case::InSetHere),
        Func::Exists => return err(Case::ExistsHere),
        Func::Param => match &vals[0] {
            Val::Text(name) => scope.param(name).map_or(Val::Null, |v| from_json(&v)),
            other => {
                return err(Case::ParamTakesName {
                    value: operand(other),
                });
            }
        },
        Func::Lower => Val::Text(s(0).to_lowercase()),
        Func::Upper => Val::Text(s(0).to_uppercase()),
        Func::Trim => Val::Text(s(0).trim().to_owned()),
        Func::Len => Val::Num(Decimal::from(s(0).chars().count())),
        Func::Concat => Val::Text(vals.iter().filter_map(text).collect()),
        Func::Substr => {
            let chars: Vec<char> = s(0).chars().collect();
            let start = usize_of(&vals[1])?.min(chars.len());
            let end = match vals.get(2) {
                Some(len) => start.saturating_add(usize_of(len)?).min(chars.len()),
                None => chars.len(),
            };
            Val::Text(chars[start..end].iter().collect())
        }
        Func::Contains => Val::Bool(s(0).contains(&s(1))),
        Func::StartsWith => Val::Bool(s(0).starts_with(&s(1))),
        Func::Replace => {
            let from = s(1);
            Val::Text(if from.is_empty() {
                s(0)
            } else {
                s(0).replace(&from, &s(2))
            })
        }
        Func::Matches => Val::Bool(i_regexp(&s(1))?.is_match(&s(0))),
        Func::Extract => match i_regexp_search(&s(1))?.find(&s(0)) {
            Some(m) => Val::Text(m.as_str().to_owned()),
            None => Val::Null,
        },
        Func::Abs => Val::Num(number(&vals[0])?.abs()),
        Func::Floor => Val::Num(number(&vals[0])?.floor()),
        Func::DateBucket => match (as_time(&vals[0]), &vals[1]) {
            (Some(t), Val::Text(unit)) => match vals.get(2) {
                // Cut in a zone's local calendar; the declaration has
                // refused a zone the database does not name. A date, which
                // has no time of day, is that same date in the zone.
                Some(Val::Text(zone)) => match match is_date(&vals[0]) {
                    true => zone::date_start(t.0, unit, zone),
                    false => zone::local_start(t.0, unit, zone),
                } {
                    Some(start) => Val::Time(Timestamp(start)),
                    None if !zone::known(zone) => {
                        return err(Case::BucketZone { zone: zone.clone() });
                    }
                    // A unit it does not know, else an instant past the
                    // calendar.
                    None => return bucket_start(t, unit).and(Err(overflow())),
                },
                _ => Val::Time(bucket_start(t, unit)?),
            },
            // The window of that width `t` falls in, counted from the origin
            // in both directions: an instant before it is in a window too.
            (Some(t), Val::Duration(w)) if *w > 0 => match vals.get(2).and_then(as_time) {
                Some(o) => {
                    let windows = t.0.checked_sub(o.0).map(|d| d.div_euclid(*w));
                    let start = windows.and_then(|n| n.checked_mul(*w));
                    let start = start.and_then(|d| o.0.checked_add(d));
                    Val::Time(Timestamp(start.ok_or_else(overflow)?))
                }
                None => Val::Null,
            },
            (None, _) => Val::Null,
            (_, other) => {
                return err(Case::BucketUnitText {
                    value: operand(other),
                });
            }
        },
        Func::AddMonths | Func::EndOf => calendar(func, &vals)?,
        Func::Round => {
            let digits = match vals.get(1) {
                Some(d) => u32::try_from(usize_of(d)?).map_err(|_| overflow())?,
                None => 0,
            };
            Val::Num(
                number(&vals[0])?
                    .round_dp_with_strategy(digits, RoundingStrategy::MidpointAwayFromZero),
            )
        }
        Func::If
        | Func::Coalesce
        | Func::KnownAt
        | Func::SeenAt
        | Func::Previous
        | Func::Preceding
        | Func::Highest
        | Func::Lowest
        | Func::InForce
        | Func::Changed
        | Func::Retired
        | Func::Created
        | Func::Count
        | Func::Sum
        | Func::Min
        | Func::Max
        | Func::Avg
        | Func::First
        | Func::Last => unreachable!("handled above"),
    })
}

/// An I-Regexp pattern (RFC 9485), matched against the whole text; see
/// `iregexp` for what is refused and how it is translated.
fn i_regexp(pattern: &str) -> Result<regex::Regex> {
    compiled(pattern, super::iregexp::translate)
}

/// An I-Regexp pattern (RFC 9485), searched for wherever it lies in the
/// text; see `iregexp` for what is refused and how it is translated.
fn i_regexp_search(pattern: &str) -> Result<regex::Regex> {
    compiled(pattern, super::iregexp::translate_search)
}

/// The pattern translated by `translate`, compiled. The translation is
/// built either for the whole text or for a search, so the caller's
/// choice decides what the pattern matches; a pattern that is no
/// I-Regexp is refused by name, and one whose compiled form is too
/// large by its limit.
fn compiled(
    pattern: &str,
    translate: fn(&str) -> std::result::Result<String, lakelands_api::error::Regexp>,
) -> Result<regex::Regex> {
    let p = || pattern.to_owned();
    let not = |why| Case::NotIRegexp {
        pattern: p(),
        why: Box::new(why),
    };
    let translated = translate(pattern).map_err(not)?;
    regex::Regex::new(&translated).map_err(|e| {
        let limit = match e {
            regex::Error::CompiledTooBig(limit) => Some(limit),
            _ => None,
        };
        Case::RegexUnmatchable {
            pattern: p(),
            limit,
        }
    })
}

/// Land a computed value in a field's JSON form (`docs/log-format.md` §5):
/// a decimal as its exact digits, a number as a JSON number, an instant in
/// the canonical form. `scale` rounds a decimal half away from zero first.
/// `None` when the value does not fit the kind; the caller clears the field.
pub fn to_json(
    v: &Val,
    kind: lakelands_api::ontology::StorageKind,
    scale: Option<u32>,
) -> Option<Value> {
    use lakelands_api::ontology::StorageKind as K;
    // Rounded half away from zero, then written with exactly `scale` digits.
    let rounded = |d: Decimal| scale.map_or(d, |s| crate::value::at_scale(d, s));
    match (v, kind) {
        (Val::Null, _) => Some(Value::Null),
        (v, K::Decimal) => as_number(v).map(|d| Value::String(rounded(d).to_string())),
        (v, K::Number) => as_number(v).and_then(|d| {
            let d = rounded(d);
            // A whole number past 64 bits lands as its double, for the
            // judgement of what is written to refuse by its size.
            let whole = d.fract().is_zero().then(|| d.to_i64()).flatten();
            let double = || d.to_f64().and_then(serde_json::Number::from_f64);
            whole
                .map(Value::from)
                .or_else(|| double().map(Value::Number))
        }),
        (Val::Bool(b), K::Boolean) => Some(Value::Bool(*b)),
        (v, K::DateTime) => as_time(v).map(|t| Value::String(t.to_string())),
        (v, K::Date) => as_time(v).and_then(Timestamp::day).map(Value::String),
        (v, K::Text | K::Reference) => text(v).map(Value::String),
        (Val::Json(j), K::Json | K::Geo | K::Vector) => Some(j.clone()),
        (v, K::Json) => text(v).map(Value::String),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
