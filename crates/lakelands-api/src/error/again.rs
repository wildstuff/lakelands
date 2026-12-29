//! What a failed call's error tells a host to do next: whether to send
//! the call again, what it left in the lake, and whether a migration is
//! asked for. Each is read from the error itself, so it is the same
//! embedded and through a client, and none of it is on the wire.

use super::{Case, Error, Situation};
use crate::id::{TypeName, ValueTypeName};

/// Whether, and how, the same call may be sent again.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendAgain {
    /// The same call, now or shortly.
    AsIs,
    /// Only under its idempotency key: it may have landed.
    UnderKey,
    /// Under another key or with none.
    OtherKey,
    /// Propose the call again.
    Propose,
    /// Not before the caller, the host or the operator changed something.
    /// Where [`Error::written`] is not `Nothing`, the call may have landed:
    /// send it under its idempotency key after the change.
    AfterChange,
    /// This build does not know the error, or the error does not say.
    Unknown,
}

/// What the failed call left in the lake.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// Nothing.
    Nothing,
    /// All the call writes; what is left undone is not its writing.
    All,
    /// A part of what the call writes.
    Part,
    /// This build does not know the error, or the error does not say.
    Unknown,
}

/// A migration a refusal asks for.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NeededMigration {
    /// A migration of this type.
    Type(TypeName),
    /// A migration of each type with a field of this value type.
    FieldsOf(ValueTypeName),
    /// This value type's change through `migrate`, or a value type's own
    /// migration.
    ValueType(ValueTypeName),
}

impl Error {
    /// Whether, and how, the same call may be sent again.
    pub fn send_again(&self) -> SendAgain {
        self.answers().0
    }

    /// What the failed call left in the lake. It speaks of the step that
    /// raised the error. Of a call made of several writes, an ingest of
    /// more than one window or an erasure of more than one turn, an outage
    /// in a later one may answer `Nothing` after earlier ones were written,
    /// or `All` while what was to follow is not. An outage met after the
    /// append, while the answer is made, may answer `Nothing` too. For a
    /// `Refusal::Unanswered`, `Nothing` speaks of this retry only: the first
    /// call is in the log.
    pub fn written(&self) -> Written {
        self.answers().1
    }

    fn answers(&self) -> (SendAgain, Written) {
        match self {
            Error::Refused { .. }
            | Error::NotFound { .. }
            | Error::Conflict { .. }
            | Error::Unbound { .. } => (SendAgain::AfterChange, Written::Nothing),
            Error::Unavailable { situation } => Situation::answers(situation),
            Error::Accepting { error, .. } => error.answers(),
            // The windows before this one were written.
            Error::Ingested { from, error, .. } => match error.answers() {
                (send, Written::Nothing) if *from > 0 => (send, Written::Part),
                answers => answers,
            },
            Error::Unknown(_) => (SendAgain::Unknown, Written::Unknown),
        }
    }

    /// The migrations this refusal asks for; empty where it asks for none.
    /// A refused set asks for those of the problems it holds, each once, in
    /// their order; it may hold other problems too, which no migration
    /// lifts.
    pub fn needs_migration(&self) -> Vec<NeededMigration> {
        let mut needed = Vec::new();
        self.collect_migrations(&mut needed);
        needed
    }

    fn collect_migrations(&self, needed: &mut Vec<NeededMigration>) {
        match self.case().map(|said| &said.case) {
            Some(Case::SetRefused { problems, .. }) => {
                for problem in problems {
                    problem.collect_migrations(needed);
                }
            }
            case => {
                if let Some(one) = case.and_then(Case::migration)
                    && !needed.contains(&one)
                {
                    needed.push(one);
                }
            }
        }
    }
}

impl Case {
    /// The migration this case asks for. A refused set answers none of its
    /// own: [`Error::needs_migration`] reads the problems it holds.
    pub fn migration(&self) -> Option<NeededMigration> {
        match self {
            Case::ConstraintNeedsMigrate { ty, .. }
            | Case::Reshapes { ty, .. }
            | Case::ReshapesLinks { ty, .. } => Some(NeededMigration::Type(ty.clone())),
            Case::ValueTypeReshapes { value_type } => {
                Some(NeededMigration::FieldsOf(value_type.clone()))
            }
            Case::ValueTypeTightens { value_type } => {
                Some(NeededMigration::ValueType(value_type.clone()))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
