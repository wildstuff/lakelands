//! What a door says when something goes wrong: a sentence on what
//! happened, and one on what to do. The CLI prints it; the MCP server
//! returns it as a tool error's text, REST beside the error's JSON. One
//! mapping, so the doors never say different things about the same
//! error: the advice goes by the kind of error, and by its case where the
//! case has advice of its own ([`advice`]).

use std::fmt;

use lakelands_api::error::{Case, Error, Flaw, Refusal, Said, Situation};
use lakelands_api::id::{RecordKey, Version};
use lakelands_api::write::Plan;

/// A failure, for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// What went wrong.
    pub what: String,
    /// What to do about it.
    pub todo: String,
}

impl Failure {
    /// A failure and the advice that goes with it.
    pub fn new(what: impl Into<String>, todo: impl Into<String>) -> Failure {
        Failure {
            what: what.into(),
            todo: todo.into(),
        }
    }

    /// A refusal's case, said as it is, with its advice.
    pub fn of(said: &Said) -> Failure {
        let todo = advice(&said.case).unwrap_or_else(|| CORRECT.to_owned());
        Failure::new(said.to_string(), todo)
    }

    /// The same failure, said to be about something in particular.
    pub fn about(mut self, context: impl fmt::Display) -> Failure {
        self.what = format!("{context}: {}", self.what);
        self
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "error: {}", self.what)?;
        writeln!(f, "  what to do: {}", self.todo)
    }
}

/// What to do about an input that does not fit.
const CORRECT: &str = "correct the input and run the command again; nothing was written";

/// What to do about a case that has advice of its own: a door's request
/// that does not fit it, or an export into a directory that holds
/// something.
fn advice(case: &Case) -> Option<String> {
    let preflight =
        "run the preflight at …/schema/migrate, then send its report to …/schema/migrate/apply";
    let line = "correct that line and send the body again; what came before it is committed, and sending it again appends nothing";
    let todo = match case {
        Case::NoArgument { .. } => {
            "use only the arguments the tool's input schema lists, then call it again"
        }
        Case::NoMember { .. } => {
            "remove the member or correct its name, then call again; nothing was declared or written"
        }
        Case::MemberMissing { .. } | Case::ModeNeedsMember { .. } | Case::ArgumentsUnfit { .. } => {
            "correct them against the tool's input schema (over REST, the route's in docs/rest.md) and call it again"
        }
        Case::NoSessionToPin { .. } => "name `as_of` on each read instead",
        Case::NoSession { .. } => "read the change feed instead",
        Case::QueryNotEncoded => "encode the query's parameters and send the request again",
        Case::NoParameter { .. } => "use only the parameters the route takes",
        Case::ParameterForm { .. } => "give the parameter in the form it takes",
        Case::ParameterTwice { .. } => "give each parameter once",
        Case::RouteMethod { .. } => "send it with a method the route takes",
        Case::NoRoute => "see the routes in docs/rest.md; MCP is served at /lakes/<id>/mcp",
        Case::IfMatchBoth => {
            "give `If-Match: <version>`, or `If-None-Match: *` for a record that must not exist yet"
        }
        Case::IfMatchNoVersion { .. } => {
            "give the record's version as its `ETag` answered it; a weak `W/` one is not taken"
        }
        Case::IfNoneMatchNotPut => "give `If-Match: <version>` instead",
        Case::IfNoneMatchValue { .. } => {
            "give `If-None-Match: *` for a record that must not exist yet"
        }
        Case::VerbTypeHeader { .. } => "send it without the header",
        Case::NoBody { .. } => "send it without one",
        Case::BodyObjectOf { argument, .. } => {
            return Some(format!("send the {argument} as one JSON object"));
        }
        Case::BodyNotObject { .. } => "send the arguments as one JSON object",
        Case::PathNames { argument } => return Some(format!("leave `{argument}` out of the body")),
        Case::PreflightReportId | Case::ApplyNeedsReportId => preflight,
        Case::IngestMediaType => "send one record per line as NDJSON",
        Case::LineTooLong { .. }
        | Case::LineNotRecord { .. }
        | Case::LineNotRecordForm { .. }
        | Case::BodyCutOff { .. } => line,
        Case::BodyMediaType | Case::BodyNotJson { .. } => "send the body as JSON",
        Case::BodyTooLarge => "send a smaller body; many records go through ingest",
        Case::ExportNotEmpty => "export into an empty or new directory",
        Case::BackupOtherLog { .. } => "back up into a new directory, or this lake's own backup",
        Case::KeyOrListingOnly { .. } => {
            "read the records you are admitted by key or list them without a filter, or ask the lake's owner for a grant that admits every record of the type or does not hold `key_or_listing_only`"
        }
        Case::WholeSetNeeded { .. } => {
            "read the records you are admitted one by one, or ask the lake's owner for a grant that admits every record of the type or does not hold `whole_sets_only`"
        }
        _ => return None,
    };
    Some(todo.to_owned())
}

impl From<Error> for Failure {
    fn from(e: Error) -> Failure {
        // A refused record of an ingest: what to do about its refusal, and
        // where to send the stream again from (lakelands#1043).
        if let Error::Ingested { from, error, .. } = &e {
            let inner = Failure::from((**error).clone());
            let todo = format!(
                "{}; then send the stream again from record {from}",
                inner.todo
            );
            return Failure {
                what: e.to_string(),
                todo,
            };
        }
        // A refused proposal of an `accept_many`: the list was not written,
        // and a proposal of a kind the list does not take is accepted alone.
        if let Error::Accepting { index, error, .. } = &e {
            let todo = match &**error {
                Error::Refused {
                    reason: Refusal::WrongDoor,
                    ..
                } => format!("accept proposal {index} alone, then the others together"),
                inner => format!(
                    "{}; then send the list again, or the list without proposal {index}",
                    Failure::from(inner.clone()).todo
                ),
            };
            return Failure {
                what: e.to_string(),
                todo,
            };
        }
        if let Some(todo) = e.case().and_then(|said| advice(&said.case)) {
            return Failure {
                what: e.to_string(),
                todo,
            };
        }
        let todo = match &e {
            Error::Refused { field, reason, .. } => match reason {
                Refusal::NotGranted => {
                    "act as a principal whose grants allow it, or ask the lake's owner for a grant"
                        .to_owned()
                }
                Refusal::GrantNeeded { grant } => format!(
                    "act as a principal holding `{grant}`, or propose the change for one to accept"
                ),
                Refusal::WrongDoor if field.is_none() => {
                    "another door does it: a relation's authored links through `link` and `unlink`, \
                     a source's links through `lakelands ingest`, a derived relation's by the lake \
                     alone, and a record only its type's verbs retire through one of those verbs"
                        .to_owned()
                }
                Refusal::WrongDoor => {
                    "source fields arrive through `lakelands ingest`; authored fields through writes and verbs, or from a source they admit; \
                     derived fields and those holding the writer that made the record are filled by the lake alone"
                        .to_owned()
                }
                Refusal::VerbsOnly { .. } => {
                    "call one of the verbs it names, which does it under its own condition"
                        .to_owned()
                }
                Refusal::Reserved => "choose a name that does not begin with `sys.`; a verb names no \
                                      `sys.` type but a relation's link type"
                    .to_owned(),
                Refusal::Invalid(_) | Refusal::Constraint(_) => CORRECT.to_owned(),
                Refusal::Precondition(_) => {
                    "change the record so the verb applies, then call it again".to_owned()
                }
                Refusal::TooDeep { .. } => {
                    "break the chain of reactions, or raise the lake's limit in its location".to_owned()
                }
                Refusal::TooLarge { .. } if field.as_ref().is_some_and(|f| f == "offset") => {
                    "page on with the cursor from a nearer page, or raise the lake's `max_offset` \
                     in its location"
                        .to_owned()
                }
                Refusal::TooLarge { .. } if field.is_some() => {
                    "declare the set with a narrower filter and widen it in steps, after the \
                     migration if one was refused (`find` with the filter and `total` counts a \
                     step); or raise the lake's `max_set_changes` in its location"
                        .to_owned()
                }
                Refusal::TooLarge { .. } => {
                    "start from fewer records, or raise the lake's `max_graph_nodes` in its location"
                        .to_owned()
                }
                Refusal::Migration { .. } => {
                    "fix the records the report names, then run the migration again".to_owned()
                }
                Refusal::Decided => "list the proposals to see how it was decided".to_owned(),
                Refusal::Repeated { .. } => {
                    "drop the repeated proposal from the list and ask again".to_owned()
                }
                // A retry answers the same: the reason is the host's.
                Refusal::Declined(_) => {
                    "the host declined this call and a retry under the same idempotency key answers the same; ask the host's \
                     operator for its reason, or change the call"
                        .to_owned()
                }
                // Waiting helps only a call whose executor still runs.
                Refusal::Unanswered(_) => {
                    "a retry under this key runs nothing: if the call's executor is still \
                     running, retry once it has answered; if the first answer said its executor \
                     was not handed the call, call the verb again under another key or with \
                     none, or propose the call again"
                        .to_owned()
                }
                Refusal::OutOfRange { head } => format!("ask for a position at or before {head}"),
                Refusal::Unknown(_) => "do what the message says".to_owned(),
            },
            Error::NotFound { .. } => {
                "check the name, or apply the declaration that introduces it first".to_owned()
            }
            Error::Conflict {
                expected: Version(0),
                ..
            } => "write with `If-Match: <version>` to change it, or under another key to create one"
                .to_owned(),
            Error::Conflict { .. } => {
                "read the record again and retry against its current version".to_owned()
            }
            // The caller may not be the operator: say that nothing was
            // written, and who can make it run.
            Error::Unbound { .. } => {
                "nothing was written; this cannot run until the lake's operator binds it in the host's configuration"
                    .to_owned()
            }
            // A call of an external verb that failed around its hand-out:
            // sent again as it was, it could run twice, or run nothing.
            Error::Unavailable { situation }
                if matches!(
                    **situation,
                    Situation::Executor { .. }
                        | Situation::AnswerHeld { .. }
                        | Situation::AnswerLost { .. }
                ) =>
            {
                "the call is in the log: do what the message says, and call the verb again only \
                 where it says the executor was not handed the call"
                    .to_owned()
            }
            // An act of erasure that is in the log: sent again as it was,
            // it appends nothing and finishes what is left.
            Error::Unavailable { situation }
                if matches!(**situation, Situation::ActUnfinished { .. }) =>
            {
                "the act is done in the log: repeat it as it was, or open the lake for writing, \
                 to finish it"
                    .to_owned()
            }
            // The message says what stands and how to go on.
            Error::Unavailable { situation }
                if matches!(
                    **situation,
                    Situation::ActStopped { .. }
                        | Situation::AnsweredNot { .. }
                        | Situation::KeyKept { .. }
                ) =>
            {
                "do what the message says".to_owned()
            }
            // A line no writer writes came in by an edited export; the
            // log holds it, so a rebuild meets it again.
            Error::Unavailable { situation }
                if matches!(
                    **situation,
                    Situation::Damaged { flaw: Flaw::SealsAnother { .. }, .. }
                ) =>
            {
                "the line came from an edited export, and `lakelands rebuild` meets it again: \
                 import the export as its writer wrote it, or restore the lake from a backup \
                 taken before that import"
                    .to_owned()
            }
            // Waiting mends no damage. A projection is made anew from
            // the log; what the log lost comes back only from a backup.
            Error::Unavailable { situation }
                if matches!(**situation, Situation::Damaged { .. }) =>
            {
                "restore the lake from a backup; where the projection alone is damaged, \
                 `lakelands rebuild` makes it anew from the log"
                    .to_owned()
            }
            // A writer's open carries up an older layout, and an older
            // form of the host's vocabulary.
            Error::Unavailable { situation }
                if matches!(
                    **situation,
                    Situation::ProjectionLayout { found: Some(found), wanted, .. } if found < wanted
                ) || matches!(**situation, Situation::VocabularyUpgradeOwed { .. }) =>
            {
                "open it once for writing, e.g. `lakelands query --cypher <STATEMENT>`, while no \
                 other process holds the lease, then run this again"
                    .to_owned()
            }
            // Nor does waiting change any other layout.
            Error::Unavailable { situation }
                if matches!(**situation, Situation::ProjectionLayout { .. }) =>
            {
                "`lakelands rebuild` makes the projection anew from the log".to_owned()
            }
            // Waiting does not change a format: it takes a release that reads it.
            Error::Unavailable { situation } if matches!(**situation, Situation::LogFormat { .. }) => {
                let Situation::LogFormat { found, .. } = &**situation else {
                    unreachable!("matched as a log format")
                };
                format!(
                    "open it with a release that reads log format {found}; restoring it would not help, it is not damaged"
                )
            }
            // A bound of the door's: the lake is as it was.
            Error::Unavailable { situation }
                if matches!(
                    **situation,
                    Situation::RateBound { .. } | Situation::InFlightBound { .. }
                ) =>
            {
                "nothing was read or written: wait the seconds `Retry-After` says, then send the request again"
                    .to_owned()
            }
            Error::Unavailable { situation } if matches!(**situation, Situation::ServerTooOld { .. }) => {
                "run the lake on PostgreSQL 18 or newer; nothing was created, so the lake is as it was"
                    .to_owned()
            }
            Error::Unavailable { .. } => {
                "wait and retry, or check that no other process holds the lake".to_owned()
            }
            Error::Unknown(_) => "do what the message says".to_owned(),
            Error::Ingested { .. } | Error::Accepting { .. } => {
                unreachable!("a refused record or proposal of a list is said above")
            }
        };
        Failure {
            what: e.to_string(),
            todo,
        }
    }
}

/// What a change's plan says, for a person who decides on it: a sentence
/// per finding, each standing alone, its count first and then the first
/// keys its reader is answered
/// (`docs/decisions/062-a-change-plans-before-it-acts.md`). The CLI prints
/// them, and MCP and REST send them beside the plan as `said`; they are no
/// part of the plan or its id.
pub fn plan(plan: &Plan) -> Vec<String> {
    let mut said = Vec::new();
    for t in &plan.types {
        let ty = &t.ty;
        match t.recomputed {
            Some(0) => {}
            Some(n) => said.push(format!("{} of `{ty}` would be computed again.", records(n))),
            None => said.push(format!("It computes every record of `{ty}` again.")),
        }
        for u in &t.unlive {
            said.push(format!(
                "{} of `{ty}` would be left with `{}` naming no live record{}",
                records(u.records),
                u.field,
                first(&u.sample_keys, u.records)
            ));
        }
        for b in &t.breaches {
            said.push(format!(
                "{} of `{}` would break the constraint `{}`{}",
                records(b.records),
                b.ty,
                b.constraint,
                first(&b.sample_keys, b.records)
            ));
        }
        for c in t.fields.iter().filter(|c| c.not_convertible > 0) {
            said.push(format!(
                "{} of `{ty}`.`{}` would not convert to its new type{}",
                values(c.not_convertible),
                c.field,
                first(&c.sample_keys, c.not_convertible)
            ));
        }
        for (field, n) in t.dropped.iter().filter(|(_, n)| *n > 0) {
            said.push(format!(
                "{} of `{ty}`.`{field}` would be dropped.",
                values(*n)
            ));
        }
        for f in t.filled.iter().filter(|f| f.records > 0) {
            said.push(format!(
                "{} of `{ty}` would take `{}`'s initial value{}",
                records(f.records),
                f.field,
                first(&f.sample_keys, f.records)
            ));
        }
        for r in t.rekeyed.iter().filter(|r| r.records > 0) {
            said.push(format!(
                "{} of `{}` would take a new key.",
                records(r.records),
                r.ty
            ));
            if r.collisions > 0 {
                let n = records(r.collisions);
                said.push(format!("{n} of `{}` would take a key another holds.", r.ty));
            }
        }
    }
    for v in plan.value_types.iter().filter(|v| v.misfits > 0) {
        let keys: Vec<RecordKey> = v.first.iter().map(|m| m.key.clone()).collect();
        said.push(format!(
            "{} of the value type `{}` would no longer fit{}",
            values(v.misfits),
            v.value_type,
            first(&keys, v.misfits)
        ));
    }
    if let Some(r) = plan.records.as_deref() {
        let ty = &r.ty;
        said.push(match r.selected {
            0 => format!("The condition selects no record of `{ty}`."),
            n => format!(
                "The condition selects {} of `{ty}`{}",
                records(n),
                first(&r.sample_keys, n)
            ),
        });
        for f in &r.fields {
            let (field, n) = (&f.field, records(f.records));
            said.push(format!("`{field}` would change on {n}."));
        }
        for g in &r.refused {
            let n = records(g.records);
            said.push(format!(
                "{n} would be refused, {}{}",
                g.refusal,
                first(&g.sample_keys, g.records)
            ));
        }
        if !plan.lossless {
            said.push("It cannot be enacted: a selected record would be refused.".to_owned());
        }
        return said;
    }
    if said.is_empty() {
        said.push("The change would leave every stored record as it is.".to_owned());
    }
    if !plan.lossless {
        said.push(
            "It cannot be made as planned: it would lose values or break a constraint that refuses."
                .to_owned(),
        );
    }
    said
}

/// `n` records, said.
fn records(n: u64) -> String {
    match n {
        1 => "1 record".to_owned(),
        n => format!("{n} records"),
    }
}

/// `n` values, said.
fn values(n: u64) -> String {
    match n {
        1 => "1 value".to_owned(),
        n => format!("{n} values"),
    }
}

/// The end of a sentence that counts `n`: the first keys, and whether
/// there are more.
fn first(keys: &[RecordKey], n: u64) -> String {
    if keys.is_empty() {
        return ".".to_owned();
    }
    let named: Vec<String> = keys.iter().map(|k| format!("`{k}`")).collect();
    let more = if n > keys.len() as u64 {
        " and more"
    } else {
        ""
    };
    format!(": {}{more}.", named.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call of an external verb that failed around its hand-out
    /// (`writes::not_handed`, the recording's failure) is not advised to
    /// retry; another `unavailable` is.
    #[test]
    fn a_call_that_failed_around_its_hand_out_is_not_advised_to_retry() {
        use lakelands_api::error::Retry;
        let cause = || Box::new(Error::unavailable(Situation::Moved));
        let (answered, retry) = (serde_json::Value::Null, Retry::Call);
        for situation in [
            Situation::Executor {
                retry: retry.clone(),
                cause: cause(),
            },
            Situation::AnswerHeld {
                answered: answered.clone(),
                retry: retry.resent(),
                cause: cause(),
            },
            Situation::AnswerLost {
                answered,
                cause: cause(),
            },
        ] {
            let todo = Failure::from(Error::unavailable(situation)).todo;
            assert!(!todo.contains("retry"), "{todo}");
        }
        let other = Failure::from(Error::unavailable(Situation::Moved));
        assert!(other.todo.starts_with("wait and retry"), "{}", other.todo);
    }

    /// Another log format, another layout and an old server are not mended by
    /// waiting either.
    #[test]
    fn a_lake_in_another_log_format_is_advised_a_release() {
        let format = Situation::LogFormat {
            lake: "x".into(),
            found: 21,
            reads: 20,
            oldest: Some(20),
        };
        let todo = Failure::from(Error::unavailable(format)).todo;
        assert!(
            todo.contains("reads log format 21") && !todo.contains("retry"),
            "{todo}"
        );
        for (found, advised) in [
            (Some(12), "`lakelands query --cypher <STATEMENT>`"),
            (Some(14), "`lakelands rebuild`"),
            (None, "`lakelands rebuild`"),
        ] {
            let layout = Situation::ProjectionLayout {
                lake: "x".into(),
                found,
                wanted: 13,
            };
            let todo = Failure::from(Error::unavailable(layout)).todo;
            assert!(
                todo.contains(advised) && !todo.contains("retry"),
                "{found:?}: {todo}"
            );
        }
        let owed = Situation::VocabularyUpgradeOwed {
            lake: "x".into(),
            ty: "t".into(),
        };
        let todo = Failure::from(Error::unavailable(owed)).todo;
        assert!(todo.starts_with("open it once for writing"), "{todo}");
        let old = Situation::ServerTooOld {
            major: 16,
            minor: 15,
        };
        let todo = Failure::from(Error::unavailable(old)).todo;
        assert!(
            todo.contains("PostgreSQL 18") && !todo.contains("retry"),
            "{todo}"
        );
    }

    /// A damaged lake is not mended by waiting: the hint names a restore.
    #[test]
    fn a_damaged_lake_is_advised_a_restore_not_a_retry() {
        use lakelands_api::error::{Flaw, Part};
        let (part, position, flaw) = (Part::Log, None, Flaw::NoSegmentFile);
        let damaged = Situation::Damaged {
            part,
            position,
            flaw,
        };
        let todo = Failure::from(Error::unavailable(damaged)).todo;
        assert!(
            todo.starts_with("restore") && !todo.contains("retry"),
            "{todo}"
        );
    }

    /// A line no writer writes is met again by a rebuild: the hint names
    /// the export as its writer wrote it, or a backup from before the import.
    #[test]
    fn a_seal_naming_another_source_is_advised_the_export_as_written() {
        use lakelands_api::error::{Flaw, Part};
        let sealed = "web".into();
        let damaged = Situation::Damaged {
            part: Part::Log,
            position: None,
            flaw: Flaw::SealsAnother { sealed },
        };
        let todo = Failure::from(Error::unavailable(damaged)).todo;
        assert!(
            todo.contains("as its writer wrote it") && todo.contains("before that import"),
            "{todo}"
        );
    }
}
