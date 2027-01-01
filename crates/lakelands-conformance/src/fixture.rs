//! What every check needs: principals, a small ontology, and reading
//! back.
//!
//! Stated in contract types only, so that a check reads as the rule it
//! checks and an engine is never measured by anything but its doors.
//! The helpers that can fail answer a [`Failure`] naming what was being
//! done; [`Must`] does the same for any call a check makes itself.

use std::fmt::{Debug, Display};
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::task::{Context, Poll};

use futures_core::Stream;
use lakelands_api::engine::{Choose, ProjectionStore};
use lakelands_api::error::{Case, Printed, Said};
use lakelands_api::ontology::{
    Authority, Cardinality, Derived, EmbedDecl, FieldDecl, MatchPair, Measure, RelationDecl,
    StorageKind, TypeDecl, ViewDecl, ViewParam,
};
use lakelands_api::principal::TypeGrants;
use lakelands_api::query::{Depth, Pattern, Projection, Search, SearchMode, Start, Step, Walk};
use lakelands_api::read::{AggFunc, AggMeasure, Direction, Order, OrderBy, VectorCoverage};
use lakelands_api::record::StoredRecord;
use lakelands_api::write::Declaration;
use lakelands_api::{
    Access, Catalog, Committed, Error, FieldName, Find, Found, Get, Grants, LakeStore, Outcome,
    Params, Patch, Position, Principal, PrincipalKind, ReadAt, Record, RecordKey, Refusal,
    SourceId, SourceRecord, SourceStream, TypeName, Value, Version, WriteContext, WriteOpts,
};
use peak_alloc::PeakAlloc;
use rust_decimal::Decimal;

use super::checks::erasable::{Keys, again, with};
use super::{Failure, Given, Held, Reopen, Store};

/// An answer a refusal may be in: an error, or a result that may hold one.
pub trait Answer {
    /// The error the answer holds, if any.
    fn error(&self) -> Option<&Error>;
}

impl Answer for Error {
    fn error(&self) -> Option<&Error> {
        Some(self)
    }
}

impl<T> Answer for lakelands_api::Result<T> {
    fn error(&self) -> Option<&Error> {
        self.as_ref().err()
    }
}

impl<A: Answer + ?Sized> Answer for &A {
    fn error(&self) -> Option<&Error> {
        (**self).error()
    }
}

/// Whether an outcome says it is a replay (lakelands#2377).
pub fn marked(o: &Outcome) -> bool {
    matches!(
        o,
        Outcome::Applied { replayed: true, .. } | Outcome::Proposed { replayed: true, .. }
    )
}

/// `o` as a replay of it answers: the same outcome, marked.
pub fn replay_of(o: &Outcome) -> Outcome {
    let mut o = o.clone();
    let (Outcome::Applied { replayed, .. } | Outcome::Proposed { replayed, .. }) = &mut o;
    *replayed = true;
    o
}

/// Why an answer is a refusal, if it is one.
pub fn reason(a: &impl Answer) -> Option<&Refusal> {
    match a.error() {
        Some(Error::Refused { reason, .. }) => Some(reason),
        _ => None,
    }
}

/// The field an answer's refusal names, and why, if it is a refusal that
/// names one.
pub fn refused_on(a: &impl Answer) -> Option<(&str, &Refusal)> {
    match a.error() {
        Some(Error::Refused {
            field: Some(f),
            reason,
            ..
        }) => Some((f.as_str(), reason)),
        _ => None,
    }
}

/// Whether an answer is the one for a field the type does not declare,
/// naming `name`: also the answer for a field the principal may not know
/// of (`docs/decisions/006-grants-not-roles.md`).
pub fn no_such_field(a: &impl Answer, name: &str) -> bool {
    matches!(refused_on(a), Some((f, Refusal::Invalid(said)))
        if f == name && matches!(&said.case, Case::UnknownField { field, .. } if field == name))
}

/// Whether an answer is a refusal as invalid.
pub fn is_invalid(a: &impl Answer) -> bool {
    matches!(reason(a), Some(Refusal::Invalid(..)))
}

/// What an answer's refusal as invalid says, if it is one.
pub fn invalid_said(a: &impl Answer) -> Option<&Said> {
    match reason(a) {
        Some(Refusal::Invalid(said)) => Some(said),
        _ => None,
    }
}

/// The case of an answer's refusal as invalid, if it is one.
pub fn invalid_case(a: &impl Answer) -> Option<&Case> {
    invalid_said(a).map(|said| &said.case)
}

/// `answer`, to `what`, must be a refusal as invalid that `fits` holds for,
/// `expected` saying which: what the suite's `refused_as!` writes.
#[track_caller]
pub fn refused_as<T: Debug>(
    what: &str,
    answer: lakelands_api::Result<T>,
    expected: &str,
    fits: impl FnOnce(&Said) -> bool,
) -> Held {
    super::tally();
    match invalid_said(&answer) {
        Some(said) if fits(said) => Ok(()),
        Some(said) => Err(Failure::new(format!(
            "{what} must be refused as {expected}; it said {said:?} (\"{said}\")"
        ))),
        None => Err(Failure::new(format!(
            "{what} must be refused as invalid ({expected}); it answered {answer:?}"
        ))),
    }
}

/// `answer`, to `what`, must be a refusal as invalid whose case and places,
/// on the wire, hold every member `expected` holds: `{"code": …}` and the
/// parameters a row names, `"at": [{"code": "field", …}]` for places it
/// is said at, in their order (the others are not compared).
#[track_caller]
pub fn refused_like<T: Debug>(
    what: &str,
    answer: lakelands_api::Result<T>,
    expected: &Value,
) -> Held {
    let shown = expected.to_string();
    refused_as(what, answer, &shown, |said| said_like(said, expected))
}

/// Whether `said`, on the wire, holds `expected` as [`refused_like`] reads it.
pub fn said_like(said: &Said, expected: &Value) -> bool {
    serde_json::to_value(said).is_ok_and(|wire| holds(&wire, expected))
}

/// Whether an answer is refused as invalid as [`refused_like`] reads `expected`.
pub fn invalid_like(a: &impl Answer, expected: &Value) -> bool {
    invalid_said(a).is_some_and(|said| said_like(said, expected))
}

/// Whether `got` holds `expected`: every member of an object, each item
/// of a list in its order among others, any other value as it is.
fn holds(got: &Value, expected: &Value) -> bool {
    match (got, expected) {
        (Value::Object(g), Value::Object(e)) => {
            e.iter().all(|(k, v)| g.get(k).is_some_and(|g| holds(g, v)))
        }
        (Value::Array(g), Value::Array(e)) => {
            let mut g = g.iter();
            e.iter().all(|e| g.any(|g| holds(g, e)))
        }
        _ => got == expected,
    }
}

/// `hidden`, to `what`, must be refused as `absent` is once its name
/// `from` is `to`, as [`alike_renamed`] reads them; `absent` must be refused.
pub fn refused_alike<T: Debug, U: Debug>(
    what: &str,
    hidden: &lakelands_api::Result<T>,
    absent: lakelands_api::Result<U>,
    names: (&str, &str),
) -> Held {
    let absent = absent.must_fail(&format!("{what}, as `{}`", names.0))?;
    match hidden {
        Err(e) => alike_renamed(what, e, &absent, names),
        Ok(v) => Err(Failure::new(format!("{what} must be refused: {v:?}"))),
    }
}

/// Whether each of `hidden` is refused as `absent`'s beside it ([`alike_renamed`]).
pub fn alike_each(hidden: &[Option<Error>], absent: &[Option<Error>], names: (&str, &str)) -> bool {
    let alike = |(h, a): (&Option<Error>, &Option<Error>)| {
        (h.iter().zip(a)).any(|(h, a)| alike_renamed("", h, a, names).is_ok())
    };
    hidden.len() == absent.len() && hidden.iter().zip(absent).all(alike)
}

/// `hidden`, to `what`, must be the very error `absent` is (its code, places
/// and parameters, and its wire form, `message` among them) once the name
/// `from` that `absent` was asked by is `to` in each text of it: a hidden
/// thing is answered as an absent one of its name. `from` is used nowhere
/// else; `("", "")` renames nothing.
pub fn alike_renamed(what: &str, hidden: &Error, absent: &Error, (from, to): (&str, &str)) -> Held {
    let wire = |e: &Error| serde_json::to_string(e).map_err(|e| Failure::new(e.to_string()));
    let (h, a) = (wire(hidden)?, wire(absent)?);
    // `from` and `to` are names, so no escape in the wire text holds them.
    let a = if from.is_empty() {
        a
    } else {
        a.replace(from, to)
    };
    let read = serde_json::from_str::<Error>(&a);
    if h == a && read.as_ref().is_ok_and(|a| a == hidden) {
        return Ok(());
    }
    Err(Failure::new(format!(
        "{what} must be answered as the absent one is, alike in every member: it answered \
         {h}, and the absent one {a}"
    )))
}

/// Turns the result of a contract call into the check's own result.
pub trait Must<T> {
    /// The value, or a failure saying that `what` failed and why.
    fn must(self, what: &str) -> Result<T, Failure>;

    /// The error, or a failure saying that `what` should have been
    /// refused and was not.
    fn must_fail(self, what: &str) -> Result<Error, Failure>;
}

impl<T: Debug> Must<T> for lakelands_api::Result<T> {
    #[track_caller]
    fn must(self, what: &str) -> Result<T, Failure> {
        super::tally();
        self.map_err(|e| Failure::new(format!("{what} failed: {e} ({e:?})")))
    }

    #[track_caller]
    fn must_fail(self, what: &str) -> Result<Error, Failure> {
        super::tally();
        match self {
            Ok(v) => Err(Failure::new(format!(
                "{what} should have been refused, but it answered {v:?}"
            ))),
            Err(e) => Ok(e),
        }
    }
}

/// Turns the result of the suite's own work, a file read or written or a
/// line parsed, into the check's own result.
pub trait Doing<T> {
    /// The value, or a failure saying `what` the check was doing and why
    /// it failed.
    fn doing(self, what: impl Display) -> Result<T, Failure>;
}

impl<T, E: Display> Doing<T> for Result<T, E> {
    fn doing(self, what: impl Display) -> Result<T, Failure> {
        self.map_err(|e| Failure::new(format!("{what}: {e}")))
    }
}

/// The refusal of `verb` on the `ty` `key` whose `requires` is unmet at
/// `part`, which a reader not shown it is not told.
pub fn requires_unmet<T>(verb: &str, ty: &str, key: &str, part: Option<&str>) -> Result<T, Error> {
    let case = Case::RequiresUnmet {
        verb: verb.into(),
        ty: ty.into(),
        key: key.into(),
        part: part.map(|p| Box::new(Printed(p.into()))),
    };
    Err(Error::refused(
        None,
        Refusal::Precondition(Box::new(case.into())),
    ))
}

/// The limits every lake of the suite is opened with: the defaults, as
/// [`Harness`](super::Harness) requires. A check that meets one reads it
/// here; [`default_limits`] holds every lake to it before any check runs.
pub fn limits() -> lakelands_api::location::Limits {
    lakelands_api::location::Limits::default()
}

/// The lake opened again with a ceiling of one membership change per
/// write, naming `what` if that fails.
pub async fn at_one_set_change(given: &Given, store: Store, what: &str) -> Result<Store, Failure> {
    let lower = lakelands_api::location::Limits {
        max_set_changes: 1,
        ..limits()
    };
    (given.relimit)(store, lakelands_api::seam::Seams::default(), lower)
        .await
        .map_err(|e| Failure::new(format!("{what}: {e}")))
}

/// The lake opened again with a new, empty key store, which is answered
/// beside it; `what` is named if that fails.
pub async fn reopen_with_keys(
    reopen: &Reopen,
    store: Store,
    what: &str,
) -> Result<(Arc<Keys>, Store), Failure> {
    let keys = Arc::new(Keys::default());
    let store = again(reopen, store, with(&keys), what).await?;
    Ok((keys, store))
}

/// Fail unless `store` was opened with the default limits, so a harness
/// that opens lakes otherwise fails here, naming the limits, and never
/// in a check that happens to meet one.
pub fn default_limits(store: &dyn LakeStore) -> Held {
    let got = store.limits();
    if got == limits() {
        Ok(())
    } else {
        Err(Failure::new(format!(
            "the harness opened the lake with limits {got:?}; the suite runs on the \
             defaults, {:?}",
            limits()
        )))
    }
}

/// The doors of `store` for a direct caller.
pub fn doors(store: &dyn LakeStore) -> Arc<dyn Catalog> {
    store.catalog(WriteContext::default())
}

/// The lake's owner: a person holding every grant.
pub fn owner(store: &dyn LakeStore) -> Principal {
    principal(store, PrincipalKind::Human, "owner", Grants::owner())
}

/// The owner of the lake named `lake`, with no store at hand.
pub fn owner_of(lake: impl Into<lakelands_api::LakeId>) -> Principal {
    Principal {
        kind: PrincipalKind::Human,
        id: "owner".into(),
        lake: lake.into(),
        grants: Grants::owner(),
    }
}

/// A check's lake: its doors, and its owner, who writes most of what a
/// check sets up. A write as someone else goes through the free helpers
/// with the lake's `cat` and that principal.
pub struct Lake {
    /// The lake's doors.
    pub cat: Arc<dyn Catalog>,
    /// Its owner.
    pub own: Principal,
}

impl Lake {
    /// The doors of `store` and its owner.
    pub fn of(store: &dyn LakeStore) -> Lake {
        Lake {
            cat: doors(store),
            own: owner(store),
        }
    }

    /// Writes the setting `key` as the owner.
    pub async fn set(&self, key: &str, value: Value) -> Result<Outcome, Failure> {
        let setting = serde_json::json!({"key": key, "value": value});
        self.upsert(lakelands_api::seam::SETTING_TYPE, key, setting)
            .await
    }

    /// Declares a type as the owner.
    pub async fn declare(&self, ty: TypeDecl) -> Result<Outcome, Failure> {
        declare(self.cat.as_ref(), &self.own, ty).await
    }

    /// Upserts `fields` into one record as the owner, with no options.
    pub async fn upsert(&self, ty: &str, key: &str, fields: Value) -> Result<Outcome, Failure> {
        upsert(self.cat.as_ref(), &self.own, ty, key, fields).await
    }

    /// The lake as `describe` answers it to the owner at the head.
    pub async fn describe(&self) -> Result<lakelands_api::describe::LakeDescription, Failure> {
        let d = self.cat.describe(&self.own, ReadAt::default()).await;
        Ok(d.must("describing the lake as the owner")?.data)
    }

    /// The executor `describe` names for `verb` to the owner, and whether
    /// it says it is bound.
    pub async fn executor_of(&self, verb: &str) -> Result<Option<(String, bool)>, Failure> {
        let d = self.describe().await?;
        let v = d.verbs.into_iter().find(|v| v.name.as_str() == verb);
        Ok(v.and_then(|v| v.executor).map(|e| (e.name, e.bound)))
    }

    /// The type `ty` as `describe` answers it to the owner at the head.
    pub async fn describe_type(
        &self,
        ty: &str,
    ) -> Result<lakelands_api::describe::TypeDescription, Failure> {
        describe_type(self.cat.as_ref(), &self.own, ty).await
    }

    /// Declares `d` as the owner; `what` names it if that fails.
    pub async fn declare_as(&self, d: Declaration, what: &str) -> Result<Outcome, Failure> {
        self.cat.declare(&self.own, d).await.must(what)
    }

    /// Declares, as the owner, the declaration `json` describes.
    pub async fn declare_json(&self, json: Value) -> Result<Outcome, Failure> {
        let what = format!("declaring {json}");
        let d: Declaration = serde_json::from_value(json)
            .map_err(|e| Failure::new(format!("the check's declaration does not read: {e}")))?;
        self.cat.declare(&self.own, d).await.must(&what)
    }

    /// Declares a type as the owner, answering the store's raw result.
    pub async fn try_declare(&self, ty: TypeDecl) -> lakelands_api::Result<Outcome> {
        self.cat.declare(&self.own, Declaration::Type(ty)).await
    }

    /// Migrates a type to `to` as the owner: the preflight, then the apply
    /// of the report it answered.
    pub async fn migrate(&self, to: TypeDecl) -> Result<Outcome, Failure> {
        self.migrate_renaming(to, &[]).await
    }

    /// [`Self::migrate`], each field of `renames` renamed to its new name.
    pub async fn migrate_renaming(
        &self,
        to: TypeDecl,
        renames: &[(&str, &str)],
    ) -> Result<Outcome, Failure> {
        let what = format!("migrating `{}`", to.name);
        let m = lakelands_api::write::Migration {
            renames: renames
                .iter()
                .map(|(o, n)| ((*o).into(), (*n).into()))
                .collect(),
            ..migration(to)
        };
        let report = self.cat.migrate(&self.own, m.clone());
        let id = report.await.must(&what)?.data.report_id;
        self.cat.migrate_apply(&self.own, m, &id).await.must(&what)
    }

    /// Links `from` of `ty` over `rel` to `to` as the owner, with no fields.
    pub async fn link(
        &self,
        ty: &str,
        from: &str,
        rel: &str,
        to: &str,
    ) -> Result<Outcome, Failure> {
        let (ty, rel, at, to) = (&ty.into(), &rel.into(), &from.into(), &to.into());
        let fields = patch(serde_json::json!({}));
        let linked = (self.cat).link(&self.own, ty, at, rel, to, fields, WriteOpts::default());
        linked.await.must(&format!("linking {from} to {to}"))
    }

    /// Retires one record as the owner.
    pub async fn retire(&self, ty: &str, key: &str) -> Result<Outcome, Failure> {
        let (t, k) = (TypeName::from(ty), RecordKey::from(key));
        let retired = self.cat.retire(&self.own, &t, &k, WriteOpts::default());
        retired.await.must(&format!("retiring `{ty}` `{key}`"))
    }

    /// Reads one record at the head as the owner, with provenance.
    pub async fn read(&self, ty: &str, key: &str) -> Result<Record, Failure> {
        read(self.cat.as_ref(), &self.own, ty, key).await
    }

    /// Every record of `ty` the owner finds with this request.
    pub async fn all_found(&self, ty: &str, find: Find) -> Result<Vec<Record>, Failure> {
        all_found(self.cat.as_ref(), &self.own, ty, find).await
    }

    /// Feeds `records` from `source` as the owner, as [`ingest`] does.
    pub async fn ingest(
        &self,
        source: &str,
        records: Vec<SourceRecord>,
    ) -> lakelands_api::Result<Vec<Committed>> {
        ingest(self.cat.as_ref(), &self.own, source, records).await
    }
}

/// Two records of `mark`, each made under its own declaration of `flag`'s
/// `initial`, `false` then `true`: a fold of many events at once, a
/// rebuild's or an import's, answers each as made (050).
pub async fn two_makes(l: &Lake) -> Held {
    for (initial, key) in [(false, "m1"), (true, "m2")] {
        l.declare_json(
            serde_json::json!({"declare": "type", "name": "mark", "fields": [
            {"name": "n", "type": {"kind": "text"}},
            {"name": "flag", "type": {"kind": "boolean"}, "initial": initial}]}),
        )
        .await?;
        l.upsert("mark", key, serde_json::json!({"n": key})).await?;
    }
    Ok(())
}

/// A principal of the lake with the given grants.
pub fn principal(
    store: &dyn LakeStore,
    kind: PrincipalKind,
    id: &str,
    grants: Grants,
) -> Principal {
    Principal {
        kind,
        id: id.to_owned(),
        lake: store.lake().clone(),
        grants,
    }
}

/// A reviewer holding `review`, and `schema` with `restricted` when asked.
pub fn reviewer(store: &dyn LakeStore, schema: bool) -> Principal {
    principal(
        store,
        PrincipalKind::Human,
        if schema { "architect" } else { "reviewer" },
        Grants {
            default: Access::Read,
            review: true,
            schema,
            restricted: schema,
            ..Grants::default()
        },
    )
}

/// An agent `id` that reads everything but holds `fields` of `ty`, each
/// with its own access.
pub fn field_access(
    store: &dyn LakeStore,
    id: &str,
    ty: &str,
    fields: &[(&str, Access)],
) -> Principal {
    let mut grants = Grants {
        default: Access::Read,
        ..Grants::default()
    };
    let fields = fields.iter().map(|(f, a)| (FieldName::from(*f), *a));
    grants.types.insert(
        TypeName::from(ty),
        TypeGrants {
            default: None,
            fields: fields.collect(),
            ..Default::default()
        },
    );
    principal(store, PrincipalKind::Agent, id, grants)
}

/// An agent that reads everything and may write only `fields` of `ty`.
pub fn field_writer(store: &dyn LakeStore, id: &str, ty: &str, fields: &[&str]) -> Principal {
    let fields: Vec<_> = fields.iter().map(|f| (*f, Access::Write)).collect();
    field_access(store, id, ty, &fields)
}

/// The type `ty` as `describe` answers it to `who` at the head.
pub async fn describe_type(
    cat: &dyn Catalog,
    who: &Principal,
    ty: &str,
) -> Result<lakelands_api::describe::TypeDescription, Failure> {
    let (t, what) = (
        TypeName::from(ty),
        format!("describing `{ty}` as `{}`", who.writer()),
    );
    let d = cat.describe_type(who, &t, ReadAt::default());
    Ok(d.await.must(&what)?.data)
}

/// A field of a bare storage kind, authored, optional, with every other
/// member at its default.
pub fn field(name: &str, kind: StorageKind) -> FieldDecl {
    FieldDecl::of(name, kind)
}

/// A field only a source writes.
pub fn sourced(name: &str, kind: StorageKind) -> FieldDecl {
    FieldDecl {
        authority: Authority::Source,
        ..field(name, kind)
    }
}

/// A field derived by `expr` from the fields `deps`.
pub fn derived(name: &str, kind: StorageKind, expr: &str, deps: &[&str]) -> FieldDecl {
    FieldDecl {
        authority: Authority::Derived,
        derived: Some(expr.into()),
        depends_on: deps.iter().map(|d| FieldName::from(*d)).collect(),
        ..field(name, kind)
    }
}

/// A field computed by the function `function` from the fields `deps`.
pub fn computed_by(name: &str, kind: StorageKind, function: &str, deps: &[&str]) -> FieldDecl {
    FieldDecl {
        authority: Authority::Derived,
        function: Some(function.into()),
        depends_on: deps.iter().map(|d| FieldName::from(*d)).collect(),
        ..field(name, kind)
    }
}

/// A vector field of `dims` dimensions.
pub fn vector(name: &str, dims: u32) -> FieldDecl {
    let mut f = field(name, StorageKind::Vector);
    f.ty.dimensions = Some(dims);
    f
}

/// A vector field of `dims` dimensions, the embedding by `model` of the
/// fields `from`.
pub fn embedding(name: &str, dims: u32, from: &[&str], model: &str) -> FieldDecl {
    let from = from.iter().map(|f| FieldName::from(*f)).collect();
    FieldDecl {
        authority: Authority::Derived,
        embed: Some(EmbedDecl {
            from,
            model: model.into(),
        }),
        ..vector(name, dims)
    }
}

/// A type whose records are keyed by the writer, of plain fields, each a
/// name and its kind.
pub fn type_of(name: &str, fields: &[(&str, StorageKind)]) -> TypeDecl {
    type_decl(name, fields.iter().map(|(n, k)| field(n, *k)).collect())
}

/// A field that refers to a record of `target`.
pub fn reference(name: &str, target: &str) -> FieldDecl {
    FieldDecl {
        ty: lakelands_api::ontology::FieldType {
            target: Some(target.into()),
            ..lakelands_api::ontology::FieldType::kind(StorageKind::Reference)
        },
        ..field(name, StorageKind::Text)
    }
}

/// A searchable text field.
pub fn searchable(name: &str) -> FieldDecl {
    FieldDecl {
        searchable: true,
        ..field(name, StorageKind::Text)
    }
}

/// The one function's ranking of `text` (`docs/seams.md` §`ranked`) over
/// `heads` under `decl`, each a key and its fields, for a reader counted
/// over every one of them: keys and scores, best first, ties by key. The
/// search reads the fields `fields` names when it names any, weighed by
/// `weights`.
pub fn bm25f(
    decl: &TypeDecl,
    heads: &[(&str, Value)],
    (text, fields): (&str, Option<&[&str]>),
    weights: &[(&str, f64)],
) -> Vec<(String, f64)> {
    let head = |(key, fields): &(&str, Value)| lakelands_api::record::StoredRecord {
        ty: decl.name.clone(),
        key: RecordKey::from(*key),
        version: lakelands_api::Version(1),
        fields: serde_json::from_value(fields.clone()).unwrap_or_default(),
        meta: Default::default(),
        position: Position(1),
        made: Position(1),
        retired: false,
        restricted: false,
    };
    let heads: Vec<_> = heads.iter().map(head).collect();
    let fields: Option<Vec<FieldName>> = fields.map(|f| f.iter().map(|&f| f.into()).collect());
    let weights = weights.iter().map(|&(f, w)| (f.into(), w)).collect();
    let mut counts = lakelands_api::engine::TextCounts::default();
    lakelands_core::engines::text_stats(decl, &heads, ("", None), &mut counts);
    let counts = lakelands_core::engines::Counts::Kept(&counts.fields);
    let ranked = lakelands_core::engines::lexical(
        decl,
        &heads,
        text,
        fields.as_deref(),
        &weights,
        counts,
        u32::MAX,
    );
    ranked.into_iter().map(|(k, s)| (k.0, s)).collect()
}

/// A type whose records are keyed by the writer, with these fields.
pub fn type_decl(name: &str, fields: Vec<FieldDecl>) -> TypeDecl {
    TypeDecl {
        fields,
        field_meta: true,
        ..TypeDecl::named(name)
    }
}

/// A view's measure: `name`, computed as `expr`.
pub fn measure(name: &str, expr: &str) -> Measure {
    Measure {
        name: FieldName::from(name),
        expr: expr.into(),
    }
}

/// A view `name` over `source`, keyed and grouped by `by`, declaring
/// `fields` and computing `measures`, each a name and its expression.
pub fn view_of(
    name: &str,
    source: &str,
    by: &[&str],
    fields: Vec<FieldDecl>,
    measures: &[(&str, &str)],
) -> TypeDecl {
    let by: Vec<FieldName> = by.iter().map(|f| FieldName::from(*f)).collect();
    TypeDecl {
        key: by.clone(),
        view: Some(Box::new(ViewDecl {
            source: TypeName::from(source),
            params: Vec::new(),
            r#where: None,
            group_by: by.into_iter().map(Into::into).collect(),
            measures: measures.iter().map(|(n, e)| measure(n, e)).collect(),
            merge: Vec::new(),
        })),
        ..type_decl(name, fields)
    }
}

/// A view `name` counting the records of `source` by the text field `by`,
/// into `n`.
pub fn count_view(name: &str, source: &str, by: &str) -> TypeDecl {
    let fields = vec![
        field(by, StorageKind::Text),
        field("n", StorageKind::Number),
    ];
    view_of(name, source, &[by], fields, &[("n", "count()")])
}

/// A find of every record, binding `params`.
pub fn bound(params: Params) -> Find {
    Find {
        params,
        ..Find::default()
    }
}

/// A view's parameter `name`, of `kind`.
pub fn param(name: &str, kind: StorageKind) -> ViewParam {
    ViewParam {
        name: name.into(),
        kind,
    }
}

/// A find of the records `filter` holds for.
pub fn find_where(filter: &str) -> Find {
    Find {
        filter: Some(filter.into()),
        ..Find::default()
    }
}

/// One sort key: `field`'s `by`, in `dir`.
pub fn order(field: &str, by: OrderBy, dir: Direction) -> Order {
    Order {
        field: FieldName::from(field),
        by,
        dir,
    }
}

/// An aggregate's measure `name`: `func` over `field`, or over the records.
pub fn agg(name: &str, func: AggFunc, field: Option<&str>) -> AggMeasure {
    AggMeasure {
        name: FieldName::from(name),
        func,
        field: field.map(FieldName::from),
        by: None,
    }
}

/// A find of `measures` over every record, with no `group_by`.
pub fn aggregate(measures: Vec<AggMeasure>) -> Find {
    Find {
        aggregate: Some(lakelands_api::read::Aggregate {
            measures,
            group_by: Vec::new(),
        }),
        ..Find::default()
    }
}

/// The trigger `name` on `on`, firing when `when` holds (on every change
/// without one), with no ceiling and no description.
pub fn trigger_on(name: &str, on: &str, when: Option<&str>) -> Declaration {
    Declaration::Trigger(lakelands_api::ontology::TriggerDecl {
        max_depth: None,
        when_strict: false,
        on_changes: None,
        name: name.into(),
        on: on.into(),
        when: when.map(Into::into),
        description: None,
    })
}

/// A low-risk verb `name` on the records of `on` that sets `field` to
/// the expression `value`, taking no payload.
pub fn write_verb(name: &str, on: &str, field: &str, value: &str) -> Declaration {
    use lakelands_api::ontology::{Assignment, Risk, VerbDecl, VerbEffect};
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

/// The object set `name` of the records of `of` that `filter` holds for.
pub fn object_set_on(name: &str, of: &str, filter: &str) -> Declaration {
    Declaration::ObjectSet(lakelands_api::write::ObjectSetDecl {
        name: name.into(),
        of: of.into(),
        filter: filter.into(),
        description: None,
        decided_at: Default::default(),
    })
}

/// One hop over `relation`, in the direction `walk`.
pub fn step(relation: &str, walk: Walk) -> Step {
    Step {
        relation: relation.into(),
        walk,
        ty: None,
        filter: None,
        depth: Depth::default(),
        named: None,
        from: None,
        join: None,
        optional: false,
        absent: false,
    }
}

/// A search of `ty` by `mode` for `k` hits at the head, nothing else asked.
pub fn searched(ty: impl Into<TypeName>, mode: SearchMode, k: u32) -> Search {
    Search {
        ty: ty.into(),
        mode,
        k,
        cursor: None,
        filter: None,
        with_meta: false,
        matches: false,
        at: ReadAt::default(),
        rerank: None,
        text_as_of: false,
    }
}

/// A pattern from the records of `ty`, or the one at `key`, over `steps`,
/// answering `project`; no filter, order, limit or time axis.
pub fn pattern(ty: &str, key: Option<&str>, steps: Vec<Step>, project: Projection) -> Pattern {
    Pattern {
        start: Start {
            ty: Some(ty.into()),
            key: key.map(Into::into),
            filter: None,
            search: None,
            params: Default::default(),
            named: None,
            rerank: None,
        },
        steps,
        to: None,
        project,
        order_by: Vec::new(),
        limit: None,
        cursor: None,
        at: ReadAt::default(),
    }
}

/// Declares a type as `who`.
pub async fn declare(cat: &dyn Catalog, who: &Principal, ty: TypeDecl) -> Result<Outcome, Failure> {
    let what = format!("declaring type `{}`", ty.name);
    cat.declare(who, Declaration::Type(ty)).await.must(&what)
}

/// Declares `declared` below the store, as a log another writer made
/// holds them, each a `declared` event after the last, and opens the
/// lake again through the store for writing.
pub async fn declared_below(
    store: super::Store,
    given: &super::Given,
    declared: Vec<Declaration>,
) -> Result<super::Store, Failure> {
    use lakelands_api::engine::OpenMode;
    use lakelands_api::event::EventBody;
    let bodies = declared.into_iter().map(|declaration| EventBody::Declared {
        declaration,
        schema_hash: None,
        version: 1,
        with_the_set: false,
    });
    appended_below(store, given, bodies.collect(), OpenMode::Write).await
}

/// Appends `bodies` below the store, each an event after the last as
/// another writer's log holds it, and opens the lake again through the
/// store in `mode`: in `Read` the projection stays where it was, behind
/// the log.
pub async fn appended_below(
    store: super::Store,
    given: &super::Given,
    bodies: Vec<lakelands_api::event::EventBody>,
    mode: lakelands_api::engine::OpenMode,
) -> Result<super::Store, Failure> {
    use lakelands_api::event::{Event, EventId};
    let template = log_events(store.as_ref()).await?.pop();
    let template = template.ok_or_else(|| Failure::new("the lake holds a log"))?;
    let lines: super::Lines = Box::new(move |(mut tip, mut prev), fence| {
        let mut lines = Vec::new();
        for body in bodies {
            let position = tip.next();
            let line = canonical_line(Event {
                position,
                id: EventId(format!("{:032x}", position.0)),
                prev: prev.clone(),
                fence,
                body,
                delivery: None,
                sealed: None,
                ..template.clone()
            });
            (tip, prev) = (position, line.hash.clone());
            lines.push(line);
        }
        (lines, 0)
    });
    let lake = store.lake().clone();
    let seams = lakelands_api::seam::Seams::default();
    let c = (given.continued)(Some(store), lake, lines, mode, seams);
    let c = c
        .await
        .map_err(|e| Failure::new(format!("continuing the lake below the store: {e}")))?;
    c.opened
        .map_err(|e| Failure::new(format!("opening the lake again: {e}")))
}

/// `event` as a line of its log, its hash made over the rest.
pub fn canonical_line(event: lakelands_api::event::Event) -> lakelands_api::engine::CanonicalEvent {
    let mut value = serde_json::json!(event);
    value.as_object_mut().map(|m| m.remove("hash"));
    let hash = lakelands_api::event::Digest(lakelands_core::canonical::sha256_hex(&value));
    value["hash"] = serde_json::json!(hash);
    let bytes = lakelands_core::canonical::to_vec(&value);
    let (position, id, prev, fence) = (event.position, event.id, event.prev, event.fence);
    lakelands_api::engine::CanonicalEvent {
        position,
        id,
        prev,
        hash,
        fence,
        bytes,
        frame: None,
    }
}

/// The lake's log, oldest first: up to 10 000 events.
pub async fn log_events(
    store: &dyn LakeStore,
) -> Result<Vec<lakelands_api::event::Event>, Failure> {
    events_from(store, Position::GENESIS).await
}

/// The lake's events from `from` on, oldest first.
pub async fn events_from(
    store: &dyn LakeStore,
    from: Position,
) -> Result<Vec<lakelands_api::event::Event>, Failure> {
    followed(store, from, &lakelands_api::seam::FeedFilter::default()).await
}

/// The events `filter` admits from `from` to the head, oldest first: the
/// feed followed by `next`, since a poll examines a bounded part of it.
pub async fn followed(
    store: &dyn LakeStore,
    from: Position,
    filter: &lakelands_api::seam::FeedFilter,
) -> Result<Vec<lakelands_api::event::Event>, Failure> {
    let who = lakelands_api::Principal::store(store.lake());
    followed_as(store, &who, from, filter).await
}

/// The events `filter` admits from `from` to the head that `who` may
/// follow, oldest first.
pub async fn followed_as(
    store: &dyn LakeStore,
    who: &Principal,
    mut from: Position,
    filter: &lakelands_api::seam::FeedFilter,
) -> Result<Vec<lakelands_api::event::Event>, Failure> {
    let mut events = Vec::new();
    loop {
        let polled = store.feed().poll(who, from, filter, u32::MAX).await;
        let batch = polled.must(&format!("reading the feed from {from} with {filter:?}"))?;
        events.extend(batch.events);
        if batch.next > batch.head || batch.next == from {
            return Ok(events);
        }
        from = batch.next;
    }
}

/// The lake's events after `after`, oldest first.
pub async fn events_after(
    store: &dyn LakeStore,
    after: Position,
) -> Result<Vec<lakelands_api::event::Event>, Failure> {
    events_from(store, after.next()).await
}

/// A host's reactive context `depth` deep, naming `cause`.
pub fn reactive(depth: u32, cause: Option<Position>) -> WriteContext {
    WriteContext {
        origin: lakelands_api::principal::WriteOrigin::Reactive,
        depth,
        cause,
        on_behalf_of: None,
        occasion: None,
        asked_through: None,
    }
}

/// A migration of a type to `to`, with no field renamed.
pub fn migration(to: TypeDecl) -> lakelands_api::write::Migration {
    lakelands_api::write::Migration::to(to)
}

/// A value type `name` of `kind`, with no constraint, choices, format or
/// scale.
pub fn value_type(name: &str, kind: StorageKind) -> lakelands_api::ontology::ValueTypeDecl {
    lakelands_api::ontology::ValueTypeDecl {
        name: name.into(),
        kind,
        ..Default::default()
    }
}

/// An agent of the lake that holds no grant at all.
pub fn nobody(store: &dyn LakeStore) -> Principal {
    principal(store, PrincipalKind::Agent, "nobody", Grants::default())
}

/// An agent `id` that reads every field and writes none.
pub fn reads_all(store: &dyn LakeStore, id: &str) -> Principal {
    let grants = Grants {
        default: Access::Read,
        ..Grants::default()
    };
    principal(store, PrincipalKind::Agent, id, grants)
}

/// Restricts one record of `ty` for `why`, at the store's own door.
pub async fn restrict(
    store: &dyn LakeStore,
    ty: &str,
    key: impl Into<RecordKey>,
    why: &str,
) -> Result<Position, Failure> {
    let (t, k) = (TypeName::from(ty), key.into());
    let what = format!("restricting `{ty}` `{}`", k.as_str());
    store.restrict(&t, &k, why.into()).await.must(&what)
}

/// The `output_recorded` events of the lake's log, oldest first.
pub async fn recorded_outputs(
    store: &dyn LakeStore,
) -> Result<Vec<lakelands_api::event::Event>, Failure> {
    outputs_from(store, Position::GENESIS).await
}

/// The `output_recorded` events of the lake's log from `from` on, oldest
/// first.
pub async fn outputs_from(
    store: &dyn LakeStore,
    from: Position,
) -> Result<Vec<lakelands_api::event::Event>, Failure> {
    let outputs = lakelands_api::seam::FeedFilter {
        kinds: vec!["output_recorded".into()],
        ..Default::default()
    };
    followed(store, from, &outputs).await
}

/// A view `name` over `invoice`, keyed by `partner`: `total` the sum of
/// the partner's `amount`s, as a field of kind `total`, and `invoices`
/// their count.
pub fn partner_totals(name: &str, total: StorageKind) -> TypeDecl {
    let fields = vec![
        field("partner", StorageKind::Text),
        field("total", total),
        field("invoices", StorageKind::Number),
    ];
    let measures = [("total", "sum(amount)"), ("invoices", "count()")];
    view_of(name, "invoice", &["partner"], fields, &measures)
}

/// A patch from a JSON object; anything but an object is an empty patch.
pub fn patch(fields: Value) -> Patch {
    match fields {
        Value::Object(map) => map.into_iter().map(|(k, v)| (FieldName(k), v)).collect(),
        _ => Patch::new(),
    }
}

/// Upserts `fields` into one record as `who`, with no options.
pub async fn upsert(
    cat: &dyn Catalog,
    who: &Principal,
    ty: &str,
    key: &str,
    fields: Value,
) -> Result<Outcome, Failure> {
    let what = format!("upserting `{ty}` `{key}` as `{}`", who.writer());
    cat.upsert(
        who,
        &TypeName::from(ty),
        &RecordKey::from(key),
        patch(fields),
        WriteOpts::default(),
    )
    .await
    .must(&what)
}

/// An upsert of `fields` into one record with no options, its answer as
/// it came: for a check that expects a refusal.
pub async fn try_upsert(
    cat: &dyn Catalog,
    who: &Principal,
    ty: &str,
    key: &str,
    fields: Value,
) -> lakelands_api::Result<Outcome> {
    let (t, k) = (TypeName::from(ty), RecordKey::from(key));
    cat.upsert(who, &t, &k, patch(fields), WriteOpts::default())
        .await
}

/// A `get` of one record, with provenance, at `as_of` (the head when
/// `None`).
pub fn get_at(key: &str, as_of: Option<Position>) -> Get {
    Get {
        key: RecordKey::from(key),
        with_meta: true,
        at: read_at(as_of),
        params: Default::default(),
    }
}

/// A read at `as_of` (the head when `None`), with no valid time.
pub fn read_at(as_of: Option<Position>) -> ReadAt {
    ReadAt {
        as_of,
        valid_at: None,
        clock: None,
    }
}

/// A `find` of every record, with provenance, at `as_of`.
pub fn find_at(as_of: Option<Position>) -> Find {
    Find {
        with_meta: true,
        at: read_at(as_of),
        ..Find::default()
    }
}

/// Reads one record at the head, with provenance.
pub async fn read(
    cat: &dyn Catalog,
    who: &Principal,
    ty: &str,
    key: &str,
) -> Result<Record, Failure> {
    let what = format!("reading `{ty}` `{key}`");
    let reply = cat
        .get(who, &TypeName::from(ty), get_at(key, None))
        .await
        .must(&what)?;
    Ok(reply.data)
}

/// Every record `find` answers for `ty` at the head, following cursors
/// until the last page.
pub async fn all(cat: &dyn Catalog, who: &Principal, ty: &str) -> Result<Vec<Record>, Failure> {
    all_found(cat, who, ty, Find::default()).await
}

/// Every record `find` answers for `ty` with this request, following
/// cursors until the last page (at most a thousand pages).
pub async fn all_found(
    cat: &dyn Catalog,
    who: &Principal,
    ty: &str,
    mut find: Find,
) -> Result<Vec<Record>, Failure> {
    let mut out = Vec::new();
    for _ in 0..1000 {
        let reply = cat
            .find(who, &TypeName::from(ty), find.clone())
            .await
            .must(&format!("finding `{ty}` records"))?;
        match reply.data {
            Found::Records {
                rows, next_cursor, ..
            } => {
                out.extend(rows);
                match next_cursor {
                    Some(cursor) => find.cursor = Some(cursor),
                    None => return Ok(out),
                }
            }
            Found::Groups { .. } => {
                return Err(Failure::new(format!(
                    "finding `{ty}` records without an aggregate answered groups"
                )));
            }
        }
    }
    Err(Failure::new(format!(
        "finding `{ty}` records never reached a last page"
    )))
}

/// The value of `field` in `record`, if it holds one.
pub fn value<'r>(record: &'r Record, field: &str) -> Option<&'r Value> {
    record.fields.get(field)
}

/// A decimal value (a string of digits) as an exact number; `None` for
/// anything else.
pub fn decimal(v: Option<&Value>) -> Option<Decimal> {
    v.and_then(Value::as_str)
        .and_then(|s| Decimal::from_str(s).ok())
}

/// An exact decimal from a literal the check itself writes.
pub fn dec(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap_or_default()
}

/// A record as an engine holds it: its first version, made and last
/// written at `at`, with no meta, neither retired nor restricted.
pub fn stored_record(
    ty: impl Into<TypeName>,
    key: impl Into<RecordKey>,
    fields: std::collections::BTreeMap<FieldName, Value>,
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

/// One record from a source.
pub fn source_record(ty: &str, key: &str, fields: Value) -> SourceRecord {
    SourceRecord {
        source: None,
        upstream: None,
        ty: TypeName::from(ty),
        key: RecordKey::from(key),
        fields: patch(fields),
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: None,
        by: None,
    }
}

/// A source stream over records already in hand.
pub fn stream(records: Vec<SourceRecord>) -> SourceStream {
    items(records.into_iter().map(Ok))
}

/// A source stream over `records` that then faults.
pub fn faulting(records: Vec<SourceRecord>, fault: lakelands_api::Error) -> SourceStream {
    items(records.into_iter().map(Ok).chain([Err(fault)]))
}

fn items(of: impl Iterator<Item = lakelands_api::Result<SourceRecord>>) -> SourceStream {
    Box::pin(Records(of.collect::<Vec<_>>().into_iter()))
}

struct Records(std::vec::IntoIter<lakelands_api::Result<SourceRecord>>);

impl Stream for Records {
    type Item = lakelands_api::Result<SourceRecord>;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.0.next())
    }
}

/// Feeds `records` from `source` as `who`: as one ready stream, or with
/// those from `cut` on held back until the first window has answered, so
/// the store cuts there on a signal, not a clock (lakelands#886). Answers
/// the windows committed and the error that ended the stream, as is.
pub async fn fed(
    cat: &dyn Catalog,
    who: &Principal,
    source: &str,
    records: Vec<SourceRecord>,
    cut: Option<usize>,
) -> (Vec<Committed>, Option<lakelands_api::Error>) {
    let held = Arc::new(std::sync::Mutex::new((records.into_iter(), cut, None)));
    let stream = Box::pin(Cut(held.clone()));
    let mut commits = match cat.ingest(who, &SourceId::from(source), stream).await {
        Ok(c) => c,
        Err(e) => return (Vec::new(), Some(e)),
    };
    let mut out = Vec::new();
    while let Some(window) = std::future::poll_fn(|cx| commits.as_mut().poll_next(cx)).await {
        match window {
            Ok(c) => out.push(c),
            Err(e) => return (out, Some(e)),
        }
        let (_, cut, waker) = &mut *held.lock().expect("the cut");
        cut.take();
        if let Some(waker) = waker.take() {
            waker.wake();
        }
    }
    (out, None)
}

type Holding = (
    std::vec::IntoIter<SourceRecord>,
    Option<usize>,
    Option<std::task::Waker>,
);

/// Records in hand, all but the first `cut` held until it is released.
struct Cut(Arc<std::sync::Mutex<Holding>>);

impl Stream for Cut {
    type Item = lakelands_api::Result<SourceRecord>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let (records, cut, waker) = &mut *self.0.lock().expect("the cut");
        if *cut == Some(0) {
            *waker = Some(cx.waker().clone());
            return Poll::Pending;
        }
        *cut = cut.map(|n| n - 1);
        Poll::Ready(records.next().map(Ok))
    }
}

/// Feeds `records` from `source` and drains the answer: every window's
/// acknowledgement, or the first error, whether `ingest` refused the
/// call or a window failed; a refused record's refusal, which the checks
/// judge, as [`lakelands_api::Error::unwrapped`] answers it (lakelands#1043).
pub async fn ingest(
    cat: &dyn Catalog,
    who: &Principal,
    source: &str,
    records: Vec<SourceRecord>,
) -> lakelands_api::Result<Vec<Committed>> {
    let fed = lakelands_api::ingest_all(cat, who, &SourceId::from(source), records).await;
    fed.map_err(|e| e.unwrapped().clone())
}

/// Fail unless the lake's head is still `before`: a refused write must
/// append nothing at all.
pub async fn head_unmoved(store: &dyn LakeStore, before: Position, what: &str) -> Held {
    let after = store.head().await.must("reading the head")?;
    if after == before {
        Ok(())
    } else {
        Err(Failure::new(format!(
            "{what} was refused, yet the head moved from {before} to {after}: \
             a refused write must append nothing"
        )))
    }
}

/// Feeds `records` from `source` as `l`'s owner and checks that the
/// windows it answers reach the head; `what` names the delivery.
pub async fn delivered(
    store: &dyn LakeStore,
    l: &Lake,
    source: &str,
    records: Vec<SourceRecord>,
    what: &str,
) -> Result<Vec<Committed>, Failure> {
    let windows = l.ingest(source, records).await.must(what)?;
    windows_reach_head(store, &windows, what).await?;
    Ok(windows)
}

/// The error a refused `answer` holds, once the head is still `before`;
/// `what` names the attempt in either failure.
pub async fn refused_unmoved<T: Debug>(
    store: &dyn LakeStore,
    before: Position,
    what: &str,
    answer: lakelands_api::Result<T>,
) -> Result<Error, Failure> {
    let err = answer.must_fail(what)?;
    head_unmoved(store, before, what).await?;
    Ok(err)
}

/// Fail unless an ingest's windows answer positions in log order and the
/// last of them is the lake's head: everything the delivery committed is
/// visible from the position its last window names.
pub async fn windows_reach_head(store: &dyn LakeStore, windows: &[Committed], what: &str) -> Held {
    let head = store.head().await.must("reading the head")?;
    let Some(last) = windows.last() else {
        return Err(Failure::new(format!(
            "{what} answered no commit window at all"
        )));
    };
    if windows.windows(2).any(|w| w[1].position < w[0].position) {
        return Err(Failure::new(format!(
            "{what} answered windows out of log order: {windows:?}"
        )));
    }
    if last.position != head {
        return Err(Failure::new(format!(
            "{what} answered its last window at position {}, but the head is {head}",
            last.position
        )));
    }
    Ok(())
}

/// The records and duplicates a run of windows committed, summed.
pub fn committed(windows: &[Committed]) -> (u32, u32) {
    windows
        .iter()
        .fold((0, 0), |(r, d), w| (r + w.records, d + w.duplicates))
}

/// The position an outcome was recorded at, minus one: the last position
/// before the write.
pub fn before(outcome: &Outcome) -> Position {
    Position(outcome.position().0.saturating_sub(1))
}

/// One future of a check's concurrent callers.
pub type Caller<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Drive every caller to its end together, in the check's one task, and
/// answer their outputs in the callers' order. Each caller is polled
/// whenever the task wakes, so while one waits on the lake (a write
/// waits its turn at the writer, then runs on the blocking pool) the
/// others go on: the calls overlap at the store as the calls of many
/// clients do. No runtime is needed beyond the one the engine's test
/// brings.
pub async fn join_all<T>(callers: Vec<Caller<'_, T>>) -> Vec<T> {
    let mut pending: Vec<Option<Caller<'_, T>>> = callers.into_iter().map(Some).collect();
    let mut done: Vec<Option<T>> = pending.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut all = true;
        for (slot, out) in pending.iter_mut().zip(done.iter_mut()) {
            if let Some(f) = slot {
                match f.as_mut().poll(cx) {
                    Poll::Ready(v) => {
                        *out = Some(v);
                        *slot = None;
                    }
                    Poll::Pending => all = false,
                }
            }
        }
        if all { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
    done.into_iter()
        .map(|v| v.expect("every caller ended"))
        .collect()
}

/// Wait `d` without a runtime: a thread sleeps and wakes the task. For a
/// check that must let the lake run on its own for a while, as a slow
/// consumer does.
pub async fn pause(d: std::time::Duration) {
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut started = false;
    std::future::poll_fn(|cx| {
        if done.load(std::sync::atomic::Ordering::Acquire) {
            return Poll::Ready(());
        }
        if !started {
            started = true;
            let (done, waker) = (done.clone(), cx.waker().clone());
            std::thread::spawn(move || {
                std::thread::sleep(d);
                done.store(true, std::sync::atomic::Ordering::Release);
                waker.wake();
            });
        }
        Poll::Pending
    })
    .await
}

/// Try `check` up to `tries` times, `every` apart, until it holds: what a
/// check waits for where the road beside a writer's open, not the open
/// itself, settles an owed act (099). Answers the last failure where it
/// never holds, so the row says what it saw.
pub async fn settles<F, Fut>(tries: u32, every: std::time::Duration, mut check: F) -> Held
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Held>,
{
    let mut last = Failure::new("the road's settle was never tried");
    for n in 0..tries {
        match check().await {
            Ok(()) => return Ok(()),
            Err(failure) => last = failure,
        }
        if n + 1 < tries {
            pause(every).await;
        }
    }
    Err(last)
}

/// `learning`, a text `kind` and `cites`, a `json` field carrying the
/// relation `cites` to `learning`, many to many (091), and a `note` to
/// move the head by; then each learning, `kind` open, citing what it is
/// given.
pub async fn learnings(l: &Lake, cited: &[(&str, Value)]) -> Held {
    let fields = vec![
        field("kind", StorageKind::Text),
        field("cites", StorageKind::Json),
    ];
    let mut ty = type_decl("learning", fields);
    ty.relations = vec![lakelands_api::ontology::RelationDecl {
        cardinality: lakelands_api::ontology::Cardinality::ManyToMany,
        via: Some("cites".into()),
        ..lakelands_api::ontology::RelationDecl::to("cites", "learning")
    }];
    l.declare(ty).await?;
    l.declare(type_decl("note", vec![field("text", StorageKind::Text)]))
        .await?;
    for (key, cites) in cited {
        let fields = serde_json::json!({"kind": "open", "cites": cites});
        l.upsert("learning", key, fields).await?;
    }
    Ok(())
}

/// A walk over `cites` from the learning `key`, at `at` or the head.
pub fn cites(key: &str, walk: Walk, at: Option<Position>) -> Pattern {
    let mut p = pattern(
        "learning",
        Some(key),
        vec![step("cites", walk)],
        Projection::Graph,
    );
    p.at.as_of = at;
    p
}

/// What `p` answers `who`: its edges as `x>a`, then its nodes' keys, and
/// its edges as the wire carries them.
pub async fn walked(l: &Lake, who: &Principal, p: Pattern) -> Result<(String, String), Failure> {
    let what = format!("{}'s walk {p:?}", who.id);
    let answer = l.cat.query(who, p).await.must(&what)?.data;
    let lakelands_api::query::QueryResult::Graph { nodes, edges, .. } = answer else {
        return Err(Failure::new(format!("{what} answered no graph")));
    };
    let ends: Vec<String> = (edges.iter())
        .map(|e| format!("{}>{}", e.from.1, e.to.1))
        .collect();
    let keys: Vec<&str> = nodes.iter().map(|n| n.key.as_str()).collect();
    let told = format!("{} / {}", ends.join(" "), keys.join(" "));
    Ok((told, serde_json::to_string(&edges).unwrap_or_default()))
}

/// What the walks over `cites` out of `x` and into `a` and `b` answer, at
/// `at` or the head, with the edges as the wire carries them (091).
pub async fn array_walks(store: &dyn LakeStore, at: Option<Position>) -> Vec<String> {
    let l = Lake::of(store);
    let mut told = Vec::new();
    for (key, walk) in [("x", Walk::Out), ("a", Walk::In), ("b", Walk::In)] {
        let walk = walked(&l, &l.own, cites(key, walk, at)).await;
        let (got, wire) = walk.unwrap_or_else(|e| (e.message, String::new()));
        told.push(format!("{got} {wire}"));
    }
    told
}

/// The median time of five declarations of a type over `n` records, each
/// another description and nothing else (lakelands#2229).
pub async fn redescribed(l: &Lake, n: u64) -> Result<std::time::Duration, Failure> {
    let fields = [
        sourced("n", StorageKind::Number),
        sourced("memo", StorageKind::Text),
    ];
    let mut bill = type_decl("bill", fields.to_vec());
    l.declare(bill.clone()).await?;
    let records = (0..n).map(|i| {
        let fields = serde_json::json!({"n": i, "memo": "a memo of some length"});
        source_record("bill", &format!("b{i:06}"), fields)
    });
    l.ingest("load", records.collect()).await.must("load")?;
    let mut times = Vec::new();
    for i in 0..5 {
        bill.description = Some(format!("described {i}"));
        let started = std::time::Instant::now();
        l.declare(bill.clone()).await?;
        times.push(started.elapsed());
    }
    times.sort();
    Ok(times[2])
}

/// A recomputation measured: the engine its printed line names and the
/// live records its lake loads. The test binary that runs one installs
/// [`PeakAlloc`] as its global allocator, which the peak memory is read
/// from.
#[derive(Clone, Copy)]
pub struct Recompute {
    /// The engine's name, as the line prints it.
    pub engine: &'static str,
    /// How many records a lake loads.
    pub records: u64,
}

/// A recomputation every engine measures: one declaration, or several at
/// once.
#[derive(Clone, Copy)]
pub enum Recomputation {
    /// `(by_function, unchanged, plain)`: one declaration again.
    One((bool, bool, bool)),
    /// One bundle that declares this many functions of one type again,
    /// each with a change.
    Functions(usize),
    /// One bundle that declares a function and the type that uses it
    /// again, both with a change.
    FunctionAndType,
    /// Ten appends, each the function declared again with a change, and
    /// then a rebuild, which is what is measured.
    Rebuilt,
}

/// Every [`Recomputation`], in the order an engine's test numbers them.
pub const RECOMPUTATIONS: [Recomputation; 8] = [
    Recomputation::One((true, false, false)),
    Recomputation::One((false, false, false)),
    Recomputation::One((false, true, false)),
    Recomputation::One((false, true, true)),
    Recomputation::Functions(50),
    Recomputation::Functions(2),
    Recomputation::FunctionAndType,
    Recomputation::Rebuilt,
];

/// The function `name`, computing `expr` from `net`.
fn computing(name: &str, expr: &str) -> Declaration {
    serde_json::from_value(serde_json::json!({
        "declare": "function", "name": name, "backing": "expr",
        "inputs": [{"name": "net", "type": {"kind": "decimal"}}],
        "expr": expr
    }))
    .unwrap()
}

/// `k` functions `f0` and so on, each computing `expr` from `net`.
fn functions(k: usize, expr: &str) -> Vec<Declaration> {
    (0..k).map(|i| computing(&format!("f{i}"), expr)).collect()
}

/// The sourced fields of `bill`.
fn billed() -> [FieldDecl; 3] {
    [
        sourced("n", StorageKind::Number),
        sourced("net", StorageKind::Decimal),
        sourced("memo", StorageKind::Text),
    ]
}

/// `bill` with a field for each of `k` functions, `d0` by `f0` and so on,
/// and `e`, derived by the type's own expression.
fn billed_by(k: usize, e: &str) -> TypeDecl {
    let by = (0..k).map(|i| {
        let (d, f) = (format!("d{i}"), format!("f{i}"));
        computed_by(&d, StorageKind::Decimal, &f, &["net"])
    });
    let e = derived("e", StorageKind::Decimal, e, &["net"]);
    type_decl("bill", billed().into_iter().chain(by).chain([e]).collect())
}

/// Asserts what `b000007` of `bill` reads as `d{k-1}` and `e`.
pub async fn read_billed(l: &Lake, k: usize, (d, e): (&str, &str)) {
    let read = l.read("bill", "b000007").await.unwrap();
    let last = format!("d{}", k - 1);
    assert_eq!(
        (read.fields.get(last.as_str()), read.fields.get("e")),
        (Some(&serde_json::json!(d)), Some(&serde_json::json!(e)))
    );
}

impl Recompute {
    /// Runs `call` and prints how long it held and its peak memory.
    pub async fn measured<T>(self, what: &str, call: impl Future<Output = T>) -> T {
        let live = PeakAlloc.current_usage();
        PeakAlloc.reset_peak_usage();
        let t = std::time::Instant::now();
        let answer = call.await;
        let held = t.elapsed();
        let peak = PeakAlloc.peak_usage().saturating_sub(live);
        println!(
            "{}: {} records, {what}: writer held {held:?}, peak memory {} MB",
            self.engine,
            self.records,
            peak / 1_000_000
        );
        answer
    }

    /// Loads the records of `bill`.
    async fn load(self, l: &Lake) {
        let records = (0..self.records).map(|i| {
            let fields = serde_json::json!({"n": i, "net": "3", "memo": "a memo of some length"});
            source_record("bill", &format!("b{i:06}"), fields)
        });
        l.ingest("load", records.collect()).await.unwrap();
    }

    /// Declares `k` functions and the `bill` that uses them, all at
    /// `net * 2`, loads its records and answers the declaration.
    pub async fn loaded(self, l: &Lake, k: usize) -> TypeDecl {
        for f in functions(k, "net * 2") {
            l.declare_as(f, "a function").await.unwrap();
        }
        let bill = billed_by(k, "net * 2");
        l.declare(bill.clone()).await.unwrap();
        self.load(l).await;
        bill
    }

    /// Runs `which` on a fresh lake and prints the cost of it.
    pub async fn run(self, store: &dyn LakeStore, which: Recomputation) {
        let l = Lake::of(store);
        let k = match which {
            Recomputation::One(one) => return self.one(&l, one).await,
            Recomputation::Functions(k) => k,
            _ => 1,
        };
        self.loaded(&l, k).await;
        let expected = match which {
            Recomputation::One(_) => unreachable!(),
            Recomputation::Functions(_) => {
                let bundle = l.cat.apply(&l.own, functions(k, "net * 3"));
                let what = format!("a bundle of {k} changed functions of one type");
                self.measured(&what, bundle).await.unwrap();
                ("9", "6")
            }
            Recomputation::FunctionAndType => {
                let mut both = functions(k, "net * 3");
                both.push(Declaration::Type(billed_by(k, "net * 3")));
                let bundle = l.cat.apply(&l.own, both);
                self.measured("a bundle of a function and its type, both changed", bundle)
                    .await
                    .unwrap();
                ("9", "9")
            }
            Recomputation::Rebuilt => {
                for by in 3..=12 {
                    let again = computing("f0", &format!("net * {by}"));
                    l.declare_as(again, "the function again").await.unwrap();
                }
                let rebuilt = store.rebuild();
                self.measured("a rebuild of ten appends, each a changed function", rebuilt)
                    .await
                    .unwrap();
                ("36", "6")
            }
        };
        read_billed(&l, k, expected).await;
    }

    /// One cell, on a fresh lake: loads the records of a type with one derived
    /// field, then declares again what computes it, a function the field reads
    /// (`by_function`) or the type's own expression, or (`unchanged`) the type
    /// with an expression that computes every record again and changes none;
    /// `plain` leaves the derived field out and declares the type again with a
    /// description only, so that the store computes nothing and the cost is
    /// the engine's alone. Prints the cost of that declaration.
    async fn one(self, l: &Lake, (by_function, unchanged, plain): (bool, bool, bool)) {
        let bill = |expr: &str, more: bool| {
            let d = match by_function {
                true => computed_by("d", StorageKind::Decimal, "scaled", &["net"]),
                false => derived("d", StorageKind::Decimal, expr, &["net"]),
            };
            // A description alone, on a type with no derived field, computes
            // nothing.
            let rest = (!plain).then_some(d).into_iter().collect();
            let mut ty = type_decl("bill", [billed().to_vec(), rest].concat());
            ty.description = (more && plain).then(|| "declared again".into());
            ty
        };
        l.declare_as(computing("scaled", "net * 2"), "the function")
            .await
            .unwrap();
        l.declare(bill("net * 2", false)).await.unwrap();
        self.load(l).await;
        if unchanged {
            // Another expression of the same value: every record is computed
            // again and none is put.
            let again = l.declare(bill("net + net", true));
            let what = match plain {
                true => "a type with no derived field declared again",
                false => "the type declared again, no record changes",
            };
            self.measured(what, again).await.unwrap();
        } else if by_function {
            let again = l.declare_as(computing("scaled", "net * 3"), "the function again");
            self.measured("a function declared again", again)
                .await
                .unwrap();
        } else {
            let again = l.declare(bill("net * 3", false));
            self.measured("a derived expression declared again", again)
                .await
                .unwrap();
        }
        let read = l.read("bill", "b000007").await.unwrap();
        let d = match (plain, unchanged) {
            (true, _) => None,
            (false, true) => Some(serde_json::json!("6")),
            (false, false) => Some(serde_json::json!("9")),
        };
        assert_eq!(read.fields.get("d"), d.as_ref());
    }
}

/// A view `ends` over `line`, kept, whose extremes `low` and `high` give
/// the fold an order of its own to keep, and two lines of one group.
pub async fn kept_extremes(store: &dyn LakeStore) {
    let l = Lake::of(store);
    let (g, n) = (
        field("g", StorageKind::Text),
        field("n", StorageKind::Number),
    );
    l.declare(type_decl("line", vec![g, n])).await.unwrap();
    let fields = vec![
        field("g", StorageKind::Text),
        field("low", StorageKind::Number),
        field("high", StorageKind::Number),
    ];
    l.declare(view_of(
        "ends",
        "line",
        &["g"],
        fields,
        &[("low", "min(n)"), ("high", "max(n)")],
    ))
    .await
    .unwrap();
    let kept = format!("{}ends", lakelands_api::seam::VIEW_KEPT_SETTING);
    l.set(&kept, serde_json::json!(true)).await.unwrap();
    for (key, n) in [("a", 9), ("b", 5)] {
        let fields = serde_json::json!({"g": "x", "n": n});
        l.upsert("line", key, fields).await.unwrap();
    }
}

/// `book`: a series, an order value and a title, as the series index's
/// tests declare it.
pub fn series_book() -> Declaration {
    serde_json::from_value(serde_json::json!({
        "declare": "type", "name": "book",
        "fields": [
            {"name": "series", "type": {"kind": "text"}},
            {"name": "at", "type": {"kind": "number"}},
            {"name": "title", "type": {"kind": "text"}}
        ]
    }))
    .unwrap()
}

/// [`series_book`] with a field more.
pub fn series_book_reshaped() -> Declaration {
    let mut shape = serde_json::to_value(series_book()).unwrap();
    let fields = shape["fields"].as_array_mut().unwrap();
    fields.push(serde_json::json!({"name": "pages", "type": {"kind": "number"}}));
    serde_json::from_value(shape).unwrap()
}

/// The derived field the pair (`series`, `at`) keeps its rows under.
pub fn series_field() -> FieldName {
    FieldName::from(lakelands_api::seam::series_field("at", "series"))
}

/// The state of a setting `key` of `sys.setting` holding `value`, at `at`.
pub fn setting_record(key: &str, value: Value, at: u64) -> StoredRecord {
    let fields = serde_json::json!({"key": key, "value": value});
    StoredRecord {
        version: Version(at),
        ..stored_record(
            lakelands_api::seam::SETTING_TYPE,
            key,
            serde_json::from_value(fields).unwrap(),
            at,
        )
    }
}

/// Four books: two in one series and one in another, and one of the first
/// series with no order value.
fn series_books() -> Vec<StoredRecord> {
    [
        (
            "k1",
            serde_json::json!({"series": "red", "at": 2, "title": "a"}),
        ),
        (
            "k2",
            serde_json::json!({"series": "red", "at": 1, "title": "b"}),
        ),
        (
            "k3",
            serde_json::json!({"series": "blue", "at": 3, "title": "c"}),
        ),
        ("k4", serde_json::json!({"series": "red", "title": "d"})),
    ]
    .into_iter()
    .map(|(key, fields)| stored_record("book", key, serde_json::from_value(fields).unwrap(), 1))
    .collect()
}

fn series_index_setting() -> StoredRecord {
    let pairs = serde_json::json!([["series", "at"]]);
    setting_record("series_index.book", pairs, 1)
}

/// Folds [`series_book`], four books and then the setting of the pair,
/// which fills it whole, through position 1.
pub fn fold_series_setting_last(p: &dyn ProjectionStore) {
    p.begin().unwrap();
    p.put_declaration(&series_book(), 1, None, Position(0))
        .unwrap();
    for r in series_books() {
        p.put_record(&r).unwrap();
    }
    p.put_record(&series_index_setting()).unwrap();
    p.commit(Position(1)).unwrap();
}

/// Folds the setting of the pair at position 1, then [`series_book`] and
/// its four books at position 2.
pub fn fold_series_setting_first(p: &dyn ProjectionStore) {
    p.begin().unwrap();
    p.put_record(&series_index_setting()).unwrap();
    p.commit(Position(1)).unwrap();
    p.begin().unwrap();
    p.put_declaration(&series_book(), 1, None, Position(2))
        .unwrap();
    for r in series_books() {
        p.put_record(&r).unwrap();
    }
    p.commit(Position(2)).unwrap();
}

/// Asks `step` of `book` after the key each chunk ended at, until one
/// answers none.
fn series_chunks(p: &dyn ProjectionStore, step: impl Fn(Option<RecordKey>) -> Choose) {
    let ty = TypeName::from("book");
    let mut after = None;
    while let Some(last) = p.choose_order(&ty, &step(after)).unwrap() {
        after = Some(last);
    }
}

/// Takes the pair back beside the writer, two rows a chunk.
pub fn drop_series_pair(p: &dyn ProjectionStore) {
    series_chunks(p, |after| Choose::DropChunk {
        field: series_field(),
        after,
        limit: 2,
    });
}

/// Builds the pair beside the writer: `Start`, three records a `Fill`, and
/// `Keep`.
pub fn build_series_pair(p: &dyn ProjectionStore) {
    let ty = TypeName::from("book");
    p.choose_order(&ty, &Choose::Start(series_field())).unwrap();
    series_chunks(p, |after| Choose::Fill {
        field: series_field(),
        after,
        limit: 3,
    });
    p.choose_order(&ty, &Choose::Keep(series_field())).unwrap();
}

/// Asks `look` until it answers `Some`, every 50 ms for half a minute at
/// most, and answers that, or `None` once the time is up. A declaration
/// answers once it is in force, and its sweep is the lake's own task
/// (136): a check that reads what the sweep makes waits here, asking what
/// it reads — [`covered`] for an embedding, the field for a function's
/// output until it holds a value or an error, the proposals for a sweep
/// proposed.
pub async fn swept<T, F: Future<Output = Result<Option<T>, Failure>>>(
    mut look: impl FnMut() -> F,
) -> Result<Option<T>, Failure> {
    for _ in 0..600 {
        if let Some(t) = look().await? {
            return Ok(Some(t));
        }
        pause(std::time::Duration::from_millis(50)).await;
    }
    Ok(None)
}

/// [`swept`] over the owner's read of `ty`'s `key` until `field` holds a value
/// or an error other than the one it held when asked, as the reader of a
/// deferred write waits (022); answers the last read.
pub async fn filled(l: &Lake, ty: &str, key: &str, field: &str) -> Result<Record, Failure> {
    let at = |r: &Record| {
        r.meta
            .get(field)
            .filter(|m| m.error.is_some())
            .map(|m| m.position)
    };
    let stale = at(&l.read(ty, key).await?);
    let done = || async move {
        let r = l.read(ty, key).await?;
        let error = at(&r).is_some_and(|p| Some(p) != stale);
        Ok((value(&r, field).is_some() || error).then_some(r))
    };
    match swept(done).await? {
        Some(r) => Ok(r),
        None => l.read(ty, key).await,
    }
}

/// [`swept`] over `vector_coverage` of `ty` until every text due was asked and
/// failed; fails once the time is up.
pub async fn covered(l: &Lake, ty: &str) -> Held {
    coverage_until(l, ty, |c| c.due == c.failed).await
}

/// [`covered`] for a retry meant to embed every failed text: until none is due.
pub async fn recovered(l: &Lake, ty: &str) -> Held {
    coverage_until(l, ty, |c| c.due == 0).await
}

async fn coverage_until(l: &Lake, ty: &str, done: fn(&VectorCoverage) -> bool) -> Held {
    let done = || async move {
        let c = l.cat.vector_coverage(&l.own, &TypeName::from(ty)).await;
        let c = c.must(&format!("asking vector_coverage of `{ty}`"))?.data;
        Ok(c.iter().all(done).then_some(()))
    };
    let late = || Failure::new(format!("`{ty}`'s embeddings were not all asked in time"));
    swept(done).await?.ok_or_else(late)
}

/// `pot` keyed by `name`, and `mandate`, whose `json` field `pots` carries
/// `relation` (134); then the pots `core`, `growth` and `cash`.
pub async fn mandates(l: &Lake, relation: RelationDecl) -> Held {
    let fields = vec![
        field("name", StorageKind::Text),
        field("weight", StorageKind::Number),
    ];
    let mut pot = type_decl("pot", fields);
    pot.key = vec!["name".into()];
    l.declare(pot).await?;
    l.declare(mandate(relation)).await?;
    for key in ["core", "growth", "cash"] {
        l.upsert("pot", key, serde_json::json!({"name": key}))
            .await?;
    }
    Ok(())
}

/// `mandate` with `relation`, over its `pots` or a text `status`.
pub fn mandate(relation: RelationDecl) -> TypeDecl {
    let fields = vec![
        field("pots", StorageKind::Json),
        field("status", StorageKind::Text),
    ];
    let mut ty = type_decl("mandate", fields);
    ty.relations = vec![relation];
    ty
}

/// The relation `pots` carried by the member `member` of `via`'s objects.
pub fn member_via(via: Option<&str>, member: &str) -> RelationDecl {
    RelationDecl {
        cardinality: Cardinality::ManyToMany,
        via: via.map(Into::into),
        member: Some(member.into()),
        ..RelationDecl::to("pots", "pot")
    }
}

/// The derived relation `name`, matching the names `pots` holds to `to`.
pub fn member_pair(name: &str, to: &str) -> RelationDecl {
    let pair = MatchPair {
        from: "pots".into(),
        member: Some("name".into()),
        to: to.into(),
    };
    RelationDecl {
        cardinality: Cardinality::ManyToMany,
        derived: Some(Derived {
            pairs: vec![pair],
            filter: None,
        }),
        ..RelationDecl::to(name, "pot")
    }
}

/// A walk over `pots` from the `ty` record `key`, at `at` or the head, as
/// [`walked`] tells it.
pub async fn pots(
    l: &Lake,
    ty: &str,
    key: &str,
    walk: Walk,
    at: Option<Position>,
) -> Result<String, Failure> {
    let mut p = pattern(ty, Some(key), vec![step("pots", walk)], Projection::Graph);
    p.at.as_of = at;
    Ok(walked(l, &l.own, p).await?.0)
}
