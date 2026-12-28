use serde_json::json;

use super::*;
use crate::error::{Case, Detail, Error, Missing, RecordName, Refusal, Situation};
use crate::id::Version;

use SendAgain as S;
use Written as W;

fn detail() -> Detail {
    Detail::scrubbed("why")
}

fn down(situation: Situation) -> Error {
    Error::unavailable(situation)
}

/// An error read from the wire with what a newer lake says in it.
fn read(wire: serde_json::Value) -> Error {
    serde_json::from_value(wire).expect("the wire is read")
}

/// The error answers as given, itself and read back from the wire, as a
/// client of a lake's server reads it.
#[track_caller]
fn answers(e: &Error, send: SendAgain, written: Written) {
    let wire = serde_json::to_value(e).unwrap();
    let back = read(wire);
    for e in [e, &back] {
        assert_eq!((e.send_again(), e.written()), (send, written), "{e:?}");
    }
}

fn ingested(from: u64, error: Error) -> Error {
    Error::Ingested {
        index: from,
        from,
        record: RecordName::Of {
            ty: "t".into(),
            key: "k".into(),
        },
        error: Box::new(error),
        quarantine_full: None,
    }
}

fn accepting(error: Error) -> Error {
    Error::Accepting {
        index: 1,
        proposal: crate::id::ProposalId::from("p"),
        error: Box::new(error),
    }
}

/// A refusal of any kind wrote nothing and waits for a change; a wrapped
/// one answers as what it holds, and an ingest's also says that earlier
/// windows were written.
#[test]
fn the_other_kinds_wrote_nothing_and_wait_for_a_change() {
    let kinds = [
        Error::invalid(Case::ValueTypeReshapes {
            value_type: "v".into(),
        }),
        Error::NotFound {
            missing: Missing::Type { name: "t".into() },
        },
        Error::Conflict {
            expected: Version(1),
            actual: Version(2),
        },
        read(json!({"error": "unbound", "seam": {"code": "tide"}, "message": "m"})),
        Error::refused(None, Refusal::NotGranted),
    ];
    for e in &kinds {
        answers(e, S::AfterChange, W::Nothing);
        answers(&accepting(e.clone()), S::AfterChange, W::Nothing);
        answers(&ingested(0, e.clone()), S::AfterChange, W::Nothing);
        answers(&ingested(3, e.clone()), S::AfterChange, W::Part);
    }
    let unsure = down(Situation::Stopped { detail: detail() });
    answers(&ingested(3, unsure), S::Unknown, W::Unknown);
    let held = down(Situation::DecidedBehind);
    answers(&accepting(held), S::AsIs, W::Nothing);
}

/// What a newer lake says, and this build does not know, is not guessed.
#[test]
fn what_a_newer_lake_says_is_unknown() {
    for wire in [
        json!({"error": "unavailable", "situation": {"code": "tide_out", "message": "m"}}),
        json!({"error": "tide", "message": "m"}),
    ] {
        let e = read(wire);
        answers(&e, S::Unknown, W::Unknown);
        assert_eq!(e.needs_migration(), vec![]);
    }
}

fn reshapes(ty: &str) -> Error {
    Error::invalid(Case::Reshapes {
        ty: ty.into(),
        reasons: vec![],
    })
}

#[track_caller]
fn asks(e: &Error, needed: &[NeededMigration]) {
    let back = read(serde_json::to_value(e).unwrap());
    for e in [e, &back] {
        assert_eq!(e.needs_migration(), needed, "{e:?}");
    }
}

/// Each refusal a migration lifts says of what.
#[test]
fn a_refusal_says_which_migration_it_asks_for() {
    use NeededMigration as N;
    let of_type = || N::Type("t".into());
    let cases = [
        (
            Case::ConstraintNeedsMigrate {
                ty: "t".into(),
                constraint: "c".into(),
            },
            of_type(),
        ),
        (
            Case::Reshapes {
                ty: "t".into(),
                reasons: vec![],
            },
            of_type(),
        ),
        (
            Case::ReshapesLinks {
                ty: "t".into(),
                links: "u".into(),
                reasons: vec![],
            },
            of_type(),
        ),
        (
            Case::ValueTypeReshapes {
                value_type: "v".into(),
            },
            N::FieldsOf("v".into()),
        ),
        (
            Case::ValueTypeTightens {
                value_type: "v".into(),
            },
            N::ValueType("v".into()),
        ),
    ];
    for (case, needed) in cases {
        assert_eq!(case.migration(), Some(needed.clone()), "{case:?}");
        let e = Error::invalid(case);
        asks(&e, std::slice::from_ref(&needed));
        asks(&accepting(e), &[needed]);
    }
    asks(&Error::not_granted(), &[]);
    asks(&Error::not_granted(), &[]);
}

/// A refused set asks for the migrations of the problems it holds, each
/// once, in their order; the set itself names none.
#[test]
fn a_refused_set_asks_for_what_its_problems_ask_for() {
    let problems = vec![
        reshapes("b"),
        Error::not_granted(),
        reshapes("a"),
        reshapes("b"),
    ];
    let case = Case::SetRefused { count: 4, problems };
    assert_eq!(case.migration(), None);
    asks(
        &Error::invalid(case),
        &[
            NeededMigration::Type("b".into()),
            NeededMigration::Type("a".into()),
        ],
    );
}
