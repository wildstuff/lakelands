//! The closed set of ways a call can fail.
//!
//! Every error is an outcome phrased for a reader who is not an engineer,
//! and the set is closed: no string-typed errors, and no engine's own
//! codes reach a caller. A proposal is not an error; it is an
//! [`Outcome`](crate::write::Outcome).
//!
//! On the wire an error carries `message`, its sentence, beside its data;
//! an error of a kind this build does not know is read as
//! [`Error::Unknown`] and said by that sentence.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::id::{FieldName, Position, ProposalId, RecordKey, TypeName, VerbName, Version};
use crate::write::MigrationReport;

mod again;
mod case;
mod outage;

pub use again::{NeededMigration, SendAgain, Written};

pub use case::{
    Beyond, Case, Construct, Form, Group, JsonFault, Named, Names, Naming, Operand, Place, Printed,
    RecordName, Regexp, Revision, Said, Segment, Shape,
};
pub(crate) use case::{Param, catalog, render};
pub use outage::{
    Act, Aimless, Bound, Closed, Detail, Doing, Exchange, Flaw, Left, Part, Per, Remote, Requests,
    Resent, Retry, Seam, Situation, Tls, Unknown, closed,
};

/// What went wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", tag = "error", rename_all = "snake_case")]
pub enum Error {
    /// The store would not do it: a right is missing, a declaration
    /// forbids it, or the request does not fit the lake's map. Nothing
    /// was written.
    Refused {
        /// The field it concerns, if one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<FieldName>,
        /// The type it concerns, where the whole type is kept from the caller
        /// and the type is not secret (120).
        #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
        ty: Option<TypeName>,
        /// Why.
        #[serde(with = "closed")]
        reason: Refusal,
    },
    /// Something named does not exist at the position read.
    NotFound {
        /// What was looked for.
        #[serde(with = "closed")]
        missing: Missing,
    },
    /// The record moved: it is not at the version the write expected.
    Conflict {
        /// The version the write expected.
        expected: Version,
        /// The version found (0: no such record).
        actual: Version,
    },
    /// The call needs a seam the host has not bound (a verb's executor,
    /// an embedding backend, a function backing).
    Unbound {
        /// The seam.
        #[serde(with = "closed")]
        seam: Box<Seam>,
    },
    /// The lake cannot answer now: another process holds its writer
    /// lease, it is opened read-only, or its storage failed. Retrying
    /// may help; the situation says what the operator can do.
    Unavailable {
        /// What happened.
        #[serde(with = "closed")]
        situation: Box<Situation>,
    },
    /// A record of an ingest's stream was refused (lakelands#1043), or a
    /// later window of it met an outage, named by its first record: its
    /// place in the stream, counted from 0; the place of the first record
    /// of its window, from which nothing was written; the record, by the
    /// type and key its source sent; and the refusal. On the wire it is
    /// the refusal, its code and shape kept, with `index`, `from` and
    /// `record` beside it; [`Error::unwrapped`] answers the refusal.
    /// A refusal the call asked to quarantine past the source's bound
    /// carries `quarantine_full` too (085).
    #[serde(skip)]
    Ingested {
        /// The record's place in the stream.
        index: u64,
        /// The place of the first record of its window.
        from: u64,
        /// The record, as its source named it.
        record: RecordName,
        /// The refusal.
        error: Box<Error>,
        /// The bound that was full, where the record was not quarantined
        /// for it.
        quarantine_full: Option<crate::quarantine::QuarantineFull>,
    },
    /// A proposal of an `accept_many` was refused (lakelands#1802): its
    /// place in the list, counted from 0, its id, and the refusal; nothing
    /// of the list was accepted. On the wire it is the refusal with
    /// `index` and `proposal` beside it; [`Error::unwrapped`] answers it.
    #[serde(skip)]
    Accepting {
        /// The proposal's place in the list.
        index: u64,
        /// The proposal.
        proposal: ProposalId,
        /// The refusal.
        error: Box<Error>,
    },
    /// An error of a kind this build does not know: a newer lake's.
    #[serde(skip)]
    Unknown(Unknown),
}

/// Its derived serde form.
struct Plain(Error);

impl<'de> Deserialize<'de> for Plain {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Plain, D::Error> {
        Error::deserialize(d).map(Plain)
    }
}

impl Serialize for Plain {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        Error::serialize(&self.0, s)
    }
}

/// Its data, and `message`, its sentence; a refused record of an ingest
/// as its refusal, with where it stood in the stream beside it; a refused
/// proposal of a list likewise.
impl Serialize for Error {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let custom = <S::Error as serde::ser::Error>::custom::<String>;
        let inner = |error: &Error| match serde_json::to_value(error) {
            Ok(Value::Object(map)) => Ok(map),
            other => Err(custom(format!("{other:?} is no error"))),
        };
        if let Error::Accepting {
            index,
            proposal,
            error,
        } = self
        {
            let mut map = inner(error)?;
            map.insert("index".into(), Value::from(*index));
            map.insert("proposal".into(), Value::from(proposal.as_str()));
            return map.serialize(s);
        }
        let Error::Ingested {
            index,
            from,
            record,
            error,
            quarantine_full,
        } = self
        else {
            return closed::serialize(&Plain(self.clone()), s);
        };
        let mut map = inner(error)?;
        let record = closed::serialize(record, serde_json::value::Serializer);
        let record = record.map_err(|e| custom(e.to_string()))?;
        map.insert("index".into(), Value::from(*index));
        map.insert("from".into(), Value::from(*from));
        map.insert("record".into(), record);
        if let Some(full) = quarantine_full {
            map.insert(
                "quarantine_full".into(),
                serde_json::json!({"max": full.max}),
            );
        }
        map.serialize(s)
    }
}

/// An error of a kind this build does not know is [`Error::Unknown`].
/// A refusal or a missing thing of a kind this build does not know is
/// said by the error's `message`.
impl<'de> Deserialize<'de> for Error {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Error, D::Error> {
        let value = Value::deserialize(d)?;
        let mut map = crate::strict::object::<D::Error>(value, "error")?;
        // A refused record of an ingest: its refusal, with its place beside.
        if ["index", "from", "record"]
            .iter()
            .all(|k| map.contains_key(*k))
        {
            let custom = <D::Error as serde::de::Error>::custom::<String>;
            let place = |v: Option<Value>| {
                v.and_then(|v| v.as_u64())
                    .ok_or_else(|| custom("a place is a number".into()))
            };
            let (index, from) = (place(map.remove("index"))?, place(map.remove("from"))?);
            let record = closed::deserialize(map.remove("record").unwrap_or_default());
            let record = record.map_err(|e: serde_json::Error| custom(e.to_string()))?;
            let quarantine_full = match map.remove("quarantine_full") {
                None => None,
                Some(v) => Some(crate::strict::value::<
                    crate::quarantine::QuarantineFull,
                    D::Error,
                >(v)?),
            };
            let error = Error::deserialize(Value::Object(map));
            let error = Box::new(error.map_err(|e| custom(e.to_string()))?);
            return Ok(Error::Ingested {
                index,
                from,
                record,
                error,
                quarantine_full,
            });
        }
        // A refused proposal of a list: its refusal, with its place beside.
        if map.contains_key("proposal") && map.get("index").is_some_and(Value::is_u64) {
            let custom = <D::Error as serde::de::Error>::custom::<String>;
            let index = map
                .remove("index")
                .and_then(|v| v.as_u64())
                .unwrap_or_default();
            let proposal = crate::strict::value(map.remove("proposal").unwrap_or_default())?;
            let error = Error::deserialize(Value::Object(map));
            let error = Box::new(error.map_err(|e| custom(e.to_string()))?);
            return Ok(Error::Accepting {
                index,
                proposal,
                error,
            });
        }
        let message = match map.get("message") {
            Some(Value::String(message)) => message.clone(),
            _ => String::new(),
        };
        let mut e = closed::deserialize(Value::Object(map))
            .map(|Plain(e)| e)
            .map_err(serde::de::Error::custom)?;
        if let Error::Refused {
            reason: Refusal::Unknown(u),
            ..
        }
        | Error::NotFound {
            missing: Missing::Unknown(u),
        } = &mut e
        {
            u.says(message);
        }
        Ok(e)
    }
}

impl fmt::Display for Plain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Closed for Plain {
    const TAG: &'static str = "error";

    fn unknown(unknown: Unknown) -> Self {
        Plain(Error::Unknown(unknown))
    }

    fn as_unknown(&self) -> Option<&Unknown> {
        match &self.0 {
            Error::Unknown(u) => Some(u),
            _ => None,
        }
    }
}

impl Error {
    /// A refusal of what the caller asked for as not well-formed, naming
    /// no field.
    pub fn invalid(said: impl Into<Said>) -> Error {
        let reason = Refusal::Invalid(Box::new(said.into()));
        Error::refused(None, reason)
    }

    /// A refusal of `field`'s value as not well-formed.
    pub fn invalid_at(field: &FieldName, said: impl Into<Said>) -> Error {
        let reason = Refusal::Invalid(Box::new(said.into()));
        Error::refused(Some(field.clone()), reason)
    }

    /// A refusal of what a constraint does not allow, at `field` if one is
    /// named.
    pub fn constraint(field: Option<FieldName>, said: impl Into<Said>) -> Error {
        let reason = Refusal::Constraint(Box::new(said.into()));
        Error::refused(field, reason)
    }

    /// A refusal for want of a grant, naming no field.
    pub fn not_granted() -> Error {
        Error::refused(None, Refusal::NotGranted)
    }

    /// A refusal of a whole type kept from the caller, naming it as the
    /// caller sent it and nothing else (120).
    pub fn type_not_granted(ty: TypeName) -> Error {
        let (field, ty, reason) = (None, Some(ty), Refusal::NotGranted);
        Error::Refused { field, ty, reason }
    }

    /// A refusal for `reason`, at `field` if one is named.
    pub fn refused(field: Option<FieldName>, reason: Refusal) -> Error {
        let ty = None;
        Error::Refused { field, ty, reason }
    }

    /// The error itself; of a refused record of an ingest, its refusal
    /// (lakelands#1043).
    pub fn unwrapped(&self) -> &Error {
        match self {
            Error::Ingested { error, .. } | Error::Accepting { error, .. } => error.unwrapped(),
            e => e,
        }
    }

    /// Its kind alone: its `error` and, for a refusal, its `reason`
    /// code, with no field, case, place, parameter or record name, as a
    /// quarantined record's refusal is shown to a reader not shown every
    /// name it holds (085).
    pub fn kind_alone(&self) -> Error {
        let wire = serde_json::to_value(self.unwrapped()).unwrap_or_default();
        let code = |v: &Value, tag: &str| v[tag].as_str().unwrap_or_default().to_owned();
        let error = code(&wire, "error");
        let alone = match self.unwrapped() {
            Error::Refused { .. } => {
                let reason = code(&wire["reason"], "refusal");
                let said = format!("refused: {reason}, its names not shown");
                Error::refused(None, Refusal::Unknown(Unknown::bare(&reason, said)))
            }
            _ => Error::Unknown(Unknown::bare(
                &error,
                format!("{error}, its names not shown"),
            )),
        };
        // As the wire reads it back: a kind with no parameter as itself.
        let read = serde_json::to_value(&alone)
            .ok()
            .and_then(|v| crate::strict::from_value(v).ok());
        read.unwrap_or(alone)
    }

    /// What a refusal of `invalid`, `constraint`, `precondition`,
    /// `declined` or `unanswered` says, if this is one.
    pub fn case(&self) -> Option<&Said> {
        match self.unwrapped() {
            Error::Refused { reason, .. } => reason.said(),
            _ => None,
        }
    }

    /// The same error, its case said inside `place` unless it is said
    /// there already; another error as it is.
    pub fn within(mut self, place: Place) -> Error {
        if let Error::Refused { reason, .. } = &mut self
            && let Some(said) = reason.said_mut()
            && said.at.first() != Some(&place)
        {
            said.at.insert(0, place);
        }
        self
    }

    /// A verb's executor declines the call by the host's policy: it did
    /// not run, and a retry under the same idempotency key answers the
    /// same. It says no reason; [`Error::declined_because`] does.
    pub fn declined(verb: &VerbName) -> Error {
        Error::declined_for(verb, None)
    }

    /// A verb's executor declines the call by the host's policy, and
    /// says why: the host's own words, scrubbed as any [`Detail`] is,
    /// recorded in the call's answer beside the verb.
    pub fn declined_because(verb: &VerbName, reason: Detail) -> Error {
        Error::declined_for(verb, Some(reason))
    }

    fn declined_for(verb: &VerbName, reason: Option<Detail>) -> Error {
        let case = Case::CallDeclined {
            verb: verb.clone(),
            reason,
        };
        let said = Said::from(case).within(Place::Verb { name: verb.clone() });
        Error::refused(None, Refusal::Declined(Box::new(said)))
    }

    /// The lake cannot answer now, for this reason.
    pub fn unavailable(situation: Situation) -> Error {
        let situation = Box::new(situation);
        Error::Unavailable { situation }
    }

    /// Why the lake cannot answer now, if that is the error.
    pub fn situation(&self) -> Option<&Situation> {
        match self {
            Error::Unavailable { situation } => Some(situation),
            _ => None,
        }
    }

    /// The seam the call needs, if that is the error.
    pub fn seam(&self) -> Option<&Seam> {
        match self {
            Error::Unbound { seam } => Some(seam),
            _ => None,
        }
    }

    /// The call needs this seam, and the host has not bound it.
    pub fn unbound(seam: Seam) -> Error {
        let seam = Box::new(seam);
        Error::Unbound { seam }
    }

    /// Adds what it names to `n` (lakelands#780): a version or a bound
    /// names nothing, and what it does not judge leaves `n` unjudged.
    pub fn names(&self, n: &mut Named) {
        match self {
            Error::Refused { field, ty, reason } => {
                field.names(n);
                ty.names(n);
                match reason.said() {
                    Some(said) => said.names(n),
                    None => {
                        let unjudged =
                            matches!(reason, Refusal::Migration { .. } | Refusal::Unknown(_));
                        n.unjudged |= unjudged;
                    }
                }
            }
            Error::NotFound {
                missing: Missing::Record { ty, key },
            } => {
                ty.names(n);
                key.names(n);
            }
            Error::Conflict { .. } => {}
            _ => n.unjudged = true,
        }
    }

    /// The sentence of what went wrong, without the words that say which
    /// error it is: what a failure is said in when it is the cause of
    /// another, or a field's provenance.
    pub fn said(&self) -> String {
        match self {
            Error::Unavailable { situation } => situation.to_string(),
            Error::Refused {
                reason: Refusal::Invalid(said) | Refusal::Constraint(said),
                ..
            } => said.to_string(),
            other => other.to_string(),
        }
    }
}

crate::tagged_enum! {
    tag = "refusal", names = "snake_case", permit;
    /// Why a call was refused.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize)]
    #[serde(tag = "refusal", rename_all = "snake_case")]
    pub enum Refusal {
        /// The principal holds no grant for it.
        NotGranted,
        /// The call needs the grant it names, which the principal does not
        /// hold, whatever the lake holds: a change of the lake's types is made
        /// by a holder of `restricted` alone (062).
        GrantNeeded {
            /// The grant, as `Grants` names it.
            grant: String,
        },
        /// The field is written by another authority, through another door
        /// (a source field through `upsert`, a derived field by anyone, an
        /// authored field by a source it does not admit or over another
        /// hand's write), or `retire` is used where only its type's verbs
        /// retire the record.
        WrongDoor,
        /// Only its type's verbs write the field, or retire the record
        /// (lakelands#1148): these, which its writer may call; shown none, it
        /// is `wrong_door` (lakelands#1130).
        VerbsOnly {
            /// The verbs that write the field or retire the record, by name.
            verbs: Vec<crate::id::VerbName>,
        },
        /// The name is in a reserved namespace: `sys.` for a type,
        /// `sys.` and `lakelands.` for an annotation key; or a verb is
        /// declared on a system type that is not a relation's link type.
        Reserved,
        /// The request does not fit the lake's map: an unknown field, a
        /// relation the type does not declare, an expression that does not
        /// parse or does not type.
        Invalid(Box<Said>),
        /// A value breaks a declared constraint or a required field is
        /// missing.
        Constraint(Box<Said>),
        /// A verb's `requires` or one of its preconditions does not hold for
        /// the record.
        Precondition(Box<Said>),
        /// A chain of reactive writes went deeper than the lake allows.
        TooDeep {
            /// The lake's ceiling.
            max: u32,
        },
        /// A whole-graph measure would reach more records than the lake
        /// allows, a `find` would skip more rows than it allows (the refusal
        /// then names `offset`), a pattern's rows read whole for an order over
        /// a record a step reaches or for an aggregate would be more than it
        /// allows (`order_by`, `project`), or a set's declaration or a migration would
        /// change more memberships than it allows (the refusal names the set),
        /// or a change to records would select more records than it allows
        /// (`where`), or a judge would judge more records than it allows
        /// (`records`); nothing partial is answered or appended.
        TooLarge {
            /// The lake's `max_graph_nodes`, `max_offset`, `max_set_changes`,
            /// `max_change_records` or, for a judge's `records`, `max_limit`.
            max: u32,
        },
        /// A migration would lose information; the report says where.
        Migration {
            /// The preflight report.
            report: Box<MigrationReport>,
        },
        /// The proposal is already decided.
        Decided,
        /// A proposal of an `accept_many` list repeats an earlier entry of
        /// the same list (117): the earlier place, counted from 0, which the
        /// second copy repeats. The second copy was never decided by anyone,
        /// unlike [`Refusal::Decided`].
        Repeated {
            /// The place of the entry's first copy.
            index: u64,
        },
        /// A retry of a call of a verb that reaches outside the lake, or of
        /// its acceptance, found no answer of its executor recorded: the call
        /// is in the log, and a retry runs nothing. The case names its
        /// position.
        Unanswered(Box<Said>),
        /// The host declined the call by its own policy: its verb's executor
        /// did not run it, and a retry under the same idempotency key answers the same. The host keeps its
        /// reason in its own trail, under the call's dedup key.
        Declined(Box<Said>),
        /// The position asked for is not in the lake's log.
        OutOfRange {
            /// The head of the log.
            head: Position,
        },
        /// A refusal this build does not know, said by its error's sentence.
        #[serde(skip)]
        Unknown(Unknown),
    }
}

impl Refusal {
    /// The case it says, if it is a refusal that says one.
    pub fn said(&self) -> Option<&Said> {
        match self {
            Refusal::Invalid(said)
            | Refusal::Constraint(said)
            | Refusal::Precondition(said)
            | Refusal::Declined(said)
            | Refusal::Unanswered(said) => Some(said),
            _ => None,
        }
    }

    fn said_mut(&mut self) -> Option<&mut Said> {
        match self {
            Refusal::Invalid(said)
            | Refusal::Constraint(said)
            | Refusal::Precondition(said)
            | Refusal::Declined(said)
            | Refusal::Unanswered(said) => Some(said),
            _ => None,
        }
    }
}

impl Closed for Refusal {
    const TAG: &'static str = "refusal";
    const SAYS: bool = false;

    fn unknown(unknown: Unknown) -> Self {
        Refusal::Unknown(unknown)
    }

    fn as_unknown(&self) -> Option<&Unknown> {
        match self {
            Refusal::Unknown(u) => Some(u),
            _ => None,
        }
    }
}

/// Why, after "refused": a limit of rows or of memberships is said by the
/// error, which names its field.
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NotGranted => write!(f, "you hold no grant for this"),
            Refusal::GrantNeeded { grant } => write!(f, "this needs the `{grant}` grant"),
            Refusal::WrongDoor => write!(f, "another authority does this, through another door"),
            Refusal::VerbsOnly { verbs } => {
                let named: Vec<String> = verbs.iter().map(|v| format!("`{v}`")).collect();
                write!(f, "only the type's verbs do this: {}", named.join(", "))
            }
            Refusal::Reserved => write!(f, "the name is in a reserved namespace"),
            Refusal::Invalid(said)
            | Refusal::Constraint(said)
            | Refusal::Precondition(said)
            | Refusal::Declined(said)
            | Refusal::Unanswered(said) => write!(f, "{said}"),
            Refusal::TooDeep { max } => write!(f, "reactions may go {max} levels deep, no deeper"),
            Refusal::TooLarge { max } => {
                write!(f, "a graph measure may reach {max} records, no more")
            }
            // The type is not named to one who may not see it.
            Refusal::Migration { report } if report.ty.as_str().is_empty() => {
                write!(f, "the migration would lose information")
            }
            Refusal::Migration { report } => {
                write!(f, "the migration of `{}` would lose information", report.ty)
            }
            Refusal::Decided => write!(f, "the proposal is already decided"),
            Refusal::Repeated { index } => {
                write!(
                    f,
                    "the proposal is listed twice, repeating the one at place {index}"
                )
            }
            Refusal::OutOfRange { head } => write!(f, "the lake's log ends at position {head}"),
            Refusal::Unknown(u) => f.write_str(u.message()),
        }
    }
}

crate::tagged_enum! {
    tag = "kind", names = "snake_case", permit;
    /// What was not found.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum Missing {
        /// A type.
        Type {
            /// Its name.
            name: TypeName,
        },
        /// A record.
        Record {
            /// Its type.
            #[serde(rename = "type")]
            ty: TypeName,
            /// Its key.
            key: RecordKey,
        },
        /// A verb.
        Verb {
            /// Its name.
            name: VerbName,
        },
        /// A function.
        Function {
            /// Its name.
            name: String,
        },
        /// A proposal.
        Proposal {
            /// Its identifier.
            id: ProposalId,
        },
        /// A quarantined record (085).
        Quarantined {
            /// Its id.
            id: crate::quarantine::QuarantineId,
        },
        /// A constraint of the type, among those its caller is shown (113).
        Constraint {
            /// Its name, as the caller gave it.
            name: crate::id::ConstraintName,
        },
        /// A type this lake borrows: its records are the lender's, read by
        /// the borrowed read, never by the lake's own reads.
        Borrowed {
            /// The type's name.
            #[serde(rename = "type")]
            ty: TypeName,
            /// The lake that lends it.
            lender: Box<crate::id::LakeId>,
        },
        /// A thing of a kind this build does not know, said by its error's
        /// sentence.
        #[serde(skip)]
        Unknown(Unknown),
    }
}

impl Closed for Missing {
    const TAG: &'static str = "kind";
    const SAYS: bool = false;

    fn unknown(unknown: Unknown) -> Self {
        Missing::Unknown(unknown)
    }

    fn as_unknown(&self) -> Option<&Unknown> {
        match self {
            Missing::Unknown(u) => Some(u),
            _ => None,
        }
    }
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Missing::Type { name } => write!(f, "there is no type `{name}`"),
            Missing::Record { ty, key } => write!(f, "there is no `{ty}` with key `{key}`"),
            Missing::Verb { name } => write!(f, "there is no verb `{name}`"),
            Missing::Function { name } => write!(f, "there is no function `{name}`"),
            Missing::Proposal { id } => write!(f, "there is no proposal `{id}`"),
            Missing::Quarantined { id } => write!(f, "there is no quarantined record `{id}`"),
            Missing::Constraint { name } => write!(f, "there is no constraint `{name}`"),
            Missing::Borrowed { ty, lender } => write!(
                f,
                "`{ty}` is borrowed from the lake `{lender}`: this lake's own reads do not hold it; use the borrowed read of `{ty}`"
            ),
            Missing::Unknown(u) => f.write_str(u.message()),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Ingested {
                index,
                from,
                record,
                error,
                quarantine_full,
            } => {
                if matches!(**error, Error::Unavailable { .. }) {
                    let from = "the window from record";
                    return write!(
                        f,
                        "{from} {index} of the stream ({record}) on failed: {error}"
                    );
                }
                write!(f, "record {index} of the stream ({record}): {error}")?;
                if let Some(full) = quarantine_full {
                    let max = full.max;
                    write!(f, ", not quarantined: its source holds {max} open")?;
                }
                write!(f, "; nothing from record {from} on was written")
            }
            Error::Accepting {
                index,
                proposal,
                error,
            } => write!(
                f,
                "proposal {index} of the list ({proposal}): {error}; none was accepted"
            ),
            // A refusal of a kind this build does not know is its sentence.
            Error::Refused {
                reason: reason @ Refusal::Unknown(_),
                ..
            } => write!(f, "{reason}"),
            Error::Refused {
                ty: Some(ty),
                reason,
                ..
            } => write!(f, "refused on type `{ty}`: {reason}"),
            Error::Refused { field, reason, .. } => {
                write!(f, "refused")?;
                if let Some(field) = field {
                    write!(f, " on `{field}`")?;
                }
                match reason {
                    Refusal::TooLarge { max } if field.as_ref().is_some_and(|f| f == "offset") => {
                        write!(f, ": a page may skip {max} rows, no more")
                    }
                    Refusal::TooLarge { max }
                        if field.as_ref().is_some_and(|f| f == "order_by") =>
                    {
                        write!(
                            f,
                            ": rows ordered by a record a step reaches are read whole, and there may be {max}, no more; order by the start's own fields, or start from that record's type and walk back"
                        )
                    }
                    Refusal::TooLarge { max } if field.as_ref().is_some_and(|f| f == "project") => {
                        write!(
                            f,
                            ": an aggregate over rows reads them whole, and there may be {max}, no more; narrow the start, or start from a step's type and walk back"
                        )
                    }
                    Refusal::TooLarge { max } if field.as_ref().is_some_and(|f| f == "where") => {
                        write!(
                            f,
                            ": the condition selects more than {max} records, the lake's `limits.max_change_records`; a change is never cut, so narrow the condition"
                        )
                    }
                    Refusal::TooLarge { max } if field.as_ref().is_some_and(|f| f == "records") => {
                        write!(
                            f,
                            ": a judge judges {max} records, no more; it is never cut, so judge a page at a time"
                        )
                    }
                    Refusal::TooLarge { max } if field.is_some() => {
                        write!(f, ": more than {max} of the set's memberships would change")
                    }
                    reason => write!(f, ": {reason}"),
                }
            }
            Error::NotFound { missing } => write!(f, "{missing}"),
            Error::Conflict {
                expected: Version(0),
                ..
            } => {
                write!(f, "a record with this key already exists")
            }
            Error::Conflict { expected, actual } => write!(
                f,
                "the record changed: expected version {expected}, found {actual}"
            ),
            Error::Unbound { seam } => write!(f, "nothing is bound for {seam}"),
            // A bound on a caller is no state of the lake: its sentence
            // is the whole message.
            Error::Unavailable { situation }
                if matches!(
                    **situation,
                    Situation::RateBound { .. } | Situation::InFlightBound { .. }
                ) =>
            {
                write!(f, "{situation}")
            }
            Error::Unavailable { situation } => write!(f, "the lake is unavailable: {situation}"),
            Error::Unknown(u) => f.write_str(u.message()),
        }
    }
}

impl std::error::Error for Error {}

/// The result of every fallible call in the contract.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Stored or exported events, or the files that hold them, are damaged:
/// `part`, at `position` if one, by `flaw`.
#[doc(hidden)]
pub fn damaged(part: Part, position: Option<Position>, flaw: Flaw) -> Error {
    Error::unavailable(Situation::Damaged {
        part,
        position,
        flaw,
    })
}

/// The storage failed `doing` to `part`, in the operating system's words:
/// one with no room left is named as that, the operator's to mend.
#[doc(hidden)]
pub fn io_failed(doing: Doing, part: Part, e: &std::io::Error) -> Error {
    let detail = Detail::io(e);
    if no_room(e) {
        let part = Some(part);
        return Error::unavailable(Situation::NoRoom { part, detail });
    }
    Error::unavailable(Situation::Storage {
        doing,
        part,
        detail,
    })
}

/// Whether `e` says the disk or the volume had no room left, or the
/// writer's quota of it was spent.
#[doc(hidden)]
pub fn no_room(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{QuotaExceeded, StorageFull};
    matches!(e.kind(), StorageFull | QuotaExceeded)
}

/// Locks a mutex, carrying on past a panic in another holder: a caller
/// locks only state every holder changes whole or not at all.
#[doc(hidden)]
pub fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
