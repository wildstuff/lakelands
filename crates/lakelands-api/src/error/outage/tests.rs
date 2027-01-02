use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::*;
use crate::error::Error;

/// A case is written as its code, its parameters and its sentence, and
/// read back as it was; a nested case too.
#[test]
fn a_case_is_written_with_its_sentence_and_read_back() {
    let flaw = Flaw::Position {
        expected: Position(2),
        found: Some(Position(3)),
    };
    let e = Error::unavailable(Situation::Damaged {
        part: Part::Log,
        position: Some(Position(2)),
        flaw,
    });
    let wire = serde_json::to_value(&e).unwrap();
    assert_eq!(wire["situation"]["code"], "damaged");
    assert_eq!(wire["situation"]["flaw"]["code"], "position");
    assert_eq!(
        wire["situation"]["message"],
        "the log is damaged at position 2: position 3 stands where position 2 belongs"
    );
    assert_eq!(serde_json::from_value::<Error>(wire).unwrap(), e);
}

/// A bound on a caller says its own sentence, with no word of the lake in
/// front, and counts its requests in the number they are; it is still
/// `unavailable`, and its count is a number on the wire.
#[test]
fn a_bound_on_a_caller_says_only_its_own_sentence() {
    let rate = Error::unavailable(Situation::RateBound {
        per: Per::Connection,
        most: Requests(1),
        retry_after: 1,
    });
    assert_eq!(
        rate.to_string(),
        "this connection sent more than its bound of 1 request a second; nothing was done: wait 1 s and send it again"
    );
    let busy = Error::unavailable(Situation::InFlightBound { most: Requests(2) });
    assert_eq!(
        busy.to_string(),
        "the principal has its bound of 2 requests being answered at once; nothing was done: send it again once one is answered"
    );
    let wire = serde_json::to_value(&busy).unwrap();
    assert_eq!(
        (&wire["error"], &wire["situation"]["most"]),
        (&json!("unavailable"), &json!(2))
    );
    assert_eq!(wire["message"], json!(busy.to_string()));
    assert_eq!(serde_json::from_value::<Error>(wire).unwrap(), busy);
}

/// A code this build does not know is read as `Unknown`, keeping its
/// code, parameters and sentence, and written back as it came.
#[test]
fn a_code_from_a_newer_lake_is_kept_and_rendered_by_its_message() {
    let newer = json!({"error": "unavailable", "situation":
        {"code": "tide_out", "depth": 3, "message": "the tide is out"},
        "message": "the lake is unavailable: the tide is out"});
    let e: Error = serde_json::from_value(newer.clone()).unwrap();
    let Some(Situation::Unknown(u)) = e.situation() else {
        panic!("{e:?}");
    };
    assert_eq!(
        (u.code(), u.params()["depth"].as_u64()),
        ("tide_out", Some(3))
    );
    assert_eq!(e.to_string(), "the lake is unavailable: the tide is out");
    assert_eq!(serde_json::to_value(&e).unwrap(), newer);
}

/// Inside a known case, what this build does not know stays where it is
/// and nothing around it is lost: a plain name, a remote end, a tool
/// name's problem, and an error of a newer kind in a cause. A plain name
/// is said as itself in backticks and written back as it came.
#[test]
fn a_newer_part_inside_a_known_case_stays_inside_it() {
    let storage = json!({"error": "unavailable", "situation": {"code": "storage",
        "doing": "dredging", "part": "lake_bed", "detail": "d", "message": "m"}});
    let e: Error = serde_json::from_value(storage).unwrap();
    let Some(Situation::Storage { doing, part, .. }) = e.situation() else {
        panic!("{e:?}");
    };
    assert_eq!((doing.name(), part.name()), ("dredging", "lake_bed"));
    assert_eq!(
        e.to_string(),
        "the lake is unavailable: the storage failed while `dredging` `lake_bed`: d"
    );
    let back = serde_json::to_value(&e).unwrap();
    assert_eq!(
        (&back["situation"]["doing"], &back["situation"]["part"]),
        (&json!("dredging"), &json!("lake_bed"))
    );
    let remote = json!({"error": "unavailable", "situation": {"code": "remote",
        "remote": {"code": "ferry", "pier": 4, "message": "the ferry"},
        "exchange": {"code": "timed_out", "secs": 2}}});
    let e: Error = serde_json::from_value(remote).unwrap();
    let Some(Situation::Remote { remote, exchange }) = e.situation() else {
        panic!("{e:?}");
    };
    assert!(matches!(remote, Remote::Unknown(u) if u.params()["pier"] == 4));
    assert!(matches!(exchange, Exchange::TimedOut { secs: 2 }));
    let names = json!({"error": "unavailable", "situation": {"code": "tool_names",
        "problems": [{"problem": "too_wide", "message": "too wide"},
                     {"problem": "too_long", "name": "x"}]}});
    let e: Error = serde_json::from_value(names).unwrap();
    let Some(Situation::ToolNames { problems }) = e.situation() else {
        panic!("{e:?}");
    };
    assert!(matches!(&problems[0], NameProblem::Unknown(u) if u.message() == "too wide"));
    assert!(matches!(&problems[1], NameProblem::TooLong { .. }));
    let cause = json!({"error": "unavailable", "situation": {"code": "behind",
        "cause": {"error": "flooded", "depth": 3, "message": "the lake is flooded"}}});
    let e: Error = serde_json::from_value(cause.clone()).unwrap();
    let Some(Situation::Behind { cause: Some(c) }) = e.situation() else {
        panic!("{e:?}");
    };
    assert!(matches!(&**c, Error::Unknown(u) if u.code() == "flooded"));
    let back = serde_json::to_value(&e).unwrap();
    assert_eq!(back["situation"]["cause"], cause["situation"]["cause"]);
}

/// A name this build does not know is said as itself in backticks, which
/// no known name's sentence is, so it cannot be read as one.
#[test]
fn no_known_name_is_said_as_a_name_in_backticks() {
    fn backticked(said: String) -> bool {
        said.starts_with('`') && said.ends_with('`') && said.matches('`').count() == 2
    }
    let said = |v: Value| -> Vec<String> {
        let mut out = Vec::new();
        for name in v.as_array().unwrap() {
            let n = name.clone();
            out.push(
                serde_json::from_value::<Part>(n.clone())
                    .unwrap()
                    .to_string(),
            );
            out.push(
                serde_json::from_value::<Doing>(n.clone())
                    .unwrap()
                    .to_string(),
            );
            out.push(serde_json::from_value::<Tls>(n).unwrap().to_string());
        }
        out
    };
    let known = json!([
        "log",
        "log_index",
        "segment",
        "checkpoint",
        "lease_file",
        "projection",
        "name",
        "export",
        "feed",
        "file",
        "query",
        "create",
        "open",
        "read",
        "write",
        "sync",
        "rename",
        "truncate",
        "lock",
        "unlock",
        "measure",
        "compact",
        "ca_unreadable",
        "ca_empty",
        "no_bundle",
        "setup",
        "key_unreadable",
        "cert_unreadable",
        "cert_empty",
        "cert_unusable"
    ]);
    let mut knowns = 0;
    for s in said(known) {
        // Each name is known to one set and unknown to the others.
        if !backticked(s.clone()) {
            knowns += 1;
        }
    }
    assert_eq!(knowns, 30, "every name is known to exactly one set");
}

/// No two of these cases, nor one case with other parameters, say the
/// same sentence.
#[test]
fn every_seam_and_lease_says_its_own_sentence() {
    let ty = TypeName::from("doc");
    let embedding = |bound| Seam::Embedding {
        model: "m".into(),
        dimensions: 2,
        ty: ty.clone(),
        field: "v".into(),
        bound,
    };
    let seams = [
        Seam::Executor { name: "x".into() },
        embedding(None),
        embedding(Some(Bound {
            model: "n".into(),
            dimensions: 3,
        })),
        Seam::FunctionBacking { kind: "x".into() },
        Seam::VectorIndex,
        Seam::Engine { name: "x".into() },
        Seam::Operation { op: "x".into() },
    ];
    let stale = |holder: Option<&str>, current| Situation::LeaseStale {
        fence: 1,
        holder: holder.map(str::to_owned),
        current,
        undone: Some(Act::Appended),
    };
    let leases = [
        stale(Some("w"), Some(2)),
        stale(None, Some(2)),
        stale(None, None),
        Situation::LeaseHeld {
            holder: "w".into(),
            fence: 2,
        },
        Situation::LeaseNotHeld {
            fence: Some(1),
            undone: None,
        },
    ];
    let cause = || Box::new(Error::unavailable(Situation::Moved));
    let append = |left, cut: bool| Situation::AppendFailed {
        detail: Detail::scrubbed("d"),
        left,
        cut: cut.then(cause),
    };
    let answered = Value::Null;
    let calls = [
        append(Left::Nothing, false),
        append(Left::Nothing, true),
        append(Left::Unsure, false),
        append(Left::Unsure, true),
        append(Left::Unknown("unsure".into()), false),
        Situation::AnswerLost {
            answered: answered.clone(),
            cause: cause(),
        },
        Situation::AnswerHeld {
            answered,
            retry: Retry::OtherKey.resent(),
            cause: cause(),
        },
    ];
    // An unknown name with a backtick is not said as two names.
    let names = [Part::Unknown("a` `b".into()), Part::Unknown("a\\".into())];
    let said: Vec<String> = (seams.iter().map(ToString::to_string))
        .chain(leases.iter().map(ToString::to_string))
        .chain(calls.iter().map(ToString::to_string))
        .chain(names.iter().map(ToString::to_string))
        .collect();
    assert_eq!(said[said.len() - 2], "`a\\` \\`b`");
    let distinct: std::collections::BTreeSet<&String> = said.iter().collect();
    assert_eq!(distinct.len(), said.len(), "{said:#?}");
}

/// A lake its host closed for a while has a case of its own, apart from
/// one the server does not serve: its code and its sentence.
#[test]
fn a_lake_closed_for_now_is_not_one_not_served() {
    let closed = Error::unavailable(Situation::Closed { lake: "ops".into() });
    let wire = serde_json::to_value(&closed).unwrap();
    assert_eq!(wire["situation"]["code"], "closed");
    let said = "lake `ops` is closed for now; nothing was read or written";
    assert_eq!(wire["situation"]["message"], said);
    let not_served = Error::unavailable(Situation::NotServed { lake: "ops".into() });
    let other = serde_json::to_value(&not_served).unwrap();
    assert_ne!(other["situation"]["code"], "closed");
    assert_eq!(serde_json::from_value::<Error>(wire).unwrap(), closed);
}

use SendAgain as S;
use Written as W;

fn detail() -> Detail {
    Detail::scrubbed("why")
}

fn down(situation: Situation) -> Error {
    Error::unavailable(situation)
}

fn cause() -> Box<Error> {
    Box::new(down(Situation::Stopped { detail: detail() }))
}

fn behind() -> Box<Error> {
    Box::new(down(Situation::DecidedBehind))
}

/// Every situation of the catalog, with what it answers.
fn situations() -> Vec<(Situation, SendAgain, Written)> {
    use Situation as T;
    let lake = || "l".to_string();
    let ty = || "t".into();
    let source = || "s".into();
    let key = || "k".into();
    let at = Position(2);
    let stale = |undone| T::LeaseStale {
        fence: 1,
        holder: None,
        current: None,
        undone,
    };
    let not_held = |undone| T::LeaseNotHeld {
        fence: None,
        undone,
    };
    let failed = |left, cut| T::AppendFailed {
        detail: detail(),
        left,
        cut,
    };
    let run = |retry, cause| T::Executor { retry, cause };
    let held = |retry| T::AnswerHeld {
        answered: json!(1),
        retry,
        cause: cause(),
    };
    vec![
        (
            T::LeaseHeld {
                holder: lake(),
                fence: 1,
            },
            S::AfterChange,
            W::Nothing,
        ),
        (
            T::LeaseLocked {
                holder: None,
                fence: 1,
            },
            S::AfterChange,
            W::Nothing,
        ),
        (stale(None), S::AfterChange, W::Nothing),
        (stale(Some(Act::Appended)), S::AfterChange, W::Nothing),
        (not_held(Some(Act::Appended)), S::AfterChange, W::Nothing),
        (not_held(None), S::UnderKey, W::Unknown),
        (
            T::ReadOnly {
                lake: None,
                leased_elsewhere: false,
            },
            S::AfterChange,
            W::Nothing,
        ),
        (
            T::NoLake {
                lake: lake(),
                schema: None,
            },
            S::AfterChange,
            W::Nothing,
        ),
        (T::NotServed { lake: lake() }, S::AfterChange, W::Nothing),
        (T::Closed { lake: lake() }, S::AfterChange, W::Nothing),
        (
            T::LenderUnreachable {
                lake: lake(),
                ty: ty(),
            },
            S::AsIs,
            W::Nothing,
        ),
        (
            T::RateBound {
                per: Per::Principal,
                most: Requests(1),
                retry_after: 1,
            },
            S::AsIs,
            W::Nothing,
        ),
        (T::InFlightBound { most: Requests(1) }, S::AsIs, W::Nothing),
        (T::Unmade { part: Part::Log }, S::AfterChange, W::Nothing),
        (T::NoProjection { lake: lake() }, S::AfterChange, W::Nothing),
        (
            T::ProjectionLayout {
                lake: lake(),
                found: None,
                wanted: 1,
            },
            S::AfterChange,
            W::Nothing,
        ),
        (
            T::LogFormat {
                lake: lake(),
                found: 2,
                reads: 1,
                oldest: None,
            },
            S::AfterChange,
            W::Nothing,
        ),
        (
            T::VocabularyUpgradeOwed {
                lake: lake(),
                ty: ty(),
            },
            S::AfterChange,
            W::Nothing,
        ),
        (T::Busy { lake: lake() }, S::AsIs, W::Nothing),
        (T::Behind { cause: None }, S::Unknown, W::Nothing),
        (
            T::KeyMissing {
                source: source(),
                key: key(),
            },
            S::AfterChange,
            W::Unknown,
        ),
        (T::Unsealable { position: at }, S::AfterChange, W::Nothing),
        (
            T::KeyOther {
                source: source(),
                key: key(),
                position: at,
            },
            S::AfterChange,
            W::Unknown,
        ),
        (T::DecidedBehind, S::AsIs, W::Nothing),
        (
            T::NotFolded {
                from: at,
                cause: cause(),
            },
            S::UnderKey,
            W::All,
        ),
        (T::ActUnfinished { at, cause: cause() }, S::AsIs, W::All),
        (T::ActStopped { at, cause: cause() }, S::AsIs, W::Part),
        (
            T::ActStopped {
                at,
                cause: Box::new(down(T::Unsynced)),
            },
            S::AfterChange,
            W::Part,
        ),
        (T::AnsweredNot { at, cause: cause() }, S::UnderKey, W::All),
        (T::KeyKept { at, cause: cause() }, S::UnderKey, W::All),
        (T::Moved, S::AsIs, W::Nothing),
        (T::TypesMoved, S::AsIs, W::Nothing),
        (T::TailOverran { tries: 2, bound: 1 }, S::AsIs, W::Unknown),
        (run(Retry::Call, cause()), S::AsIs, W::All),
        (run(Retry::OtherKey, cause()), S::OtherKey, W::All),
        (run(Retry::Propose, cause()), S::Propose, W::All),
        (
            run(Retry::Unknown("later".into()), cause()),
            S::Unknown,
            W::All,
        ),
        (run(Retry::Call, behind()), S::AsIs, W::Nothing),
        (held(Some(Resent::OtherKey)), S::UnderKey, W::All),
        (held(Some(Resent::Propose)), S::Propose, W::All),
        (
            held(Some(Resent::Unknown("later".into()))),
            S::Unknown,
            W::All,
        ),
        (held(None), S::Unknown, W::All),
        (
            T::AnswerLost {
                answered: json!(1),
                cause: cause(),
            },
            S::Unknown,
            W::Part,
        ),
        (T::Stopped { detail: detail() }, S::Unknown, W::Unknown),
        (
            T::Damaged {
                part: Part::Log,
                position: None,
                flaw: Flaw::NotCanonical,
            },
            S::AfterChange,
            W::Unknown,
        ),
        (
            T::Storage {
                doing: Doing::Write,
                part: Part::Log,
                detail: detail(),
            },
            S::Unknown,
            W::Unknown,
        ),
        (
            T::NoRoom {
                part: None,
                detail: detail(),
            },
            S::AfterChange,
            W::Unknown,
        ),
        (failed(Left::Nothing, None), S::AsIs, W::Nothing),
        (
            failed(Left::Nothing, Some(Box::new(down(T::Unsynced)))),
            S::AfterChange,
            W::Nothing,
        ),
        (failed(Left::Uncut, None), S::UnderKey, W::Unknown),
        (failed(Left::Unsure, None), S::UnderKey, W::Unknown),
        (
            failed(Left::Unknown("later".into()), None),
            S::Unknown,
            W::Unknown,
        ),
        (
            failed(Left::Uncut, Some(Box::new(down(T::Unsynced)))),
            S::AfterChange,
            W::Unknown,
        ),
        (T::Unsynced, S::AfterChange, W::Nothing),
        (T::SealUnsure { detail: detail() }, S::Unknown, W::Unknown),
        (
            T::SealedNotRead {
                last: at,
                cause: cause(),
            },
            S::Unknown,
            W::All,
        ),
        (
            T::CompactFailed {
                lake: lake(),
                detail: detail(),
            },
            S::Unknown,
            W::Nothing,
        ),
        (T::Rebuilding { lake: lake() }, S::AsIs, W::Nothing),
        (T::NoScratch { lake: lake() }, S::AfterChange, W::Nothing),
        (
            T::ScratchBehind {
                lake: lake(),
                marked: None,
                tip: None,
            },
            S::AfterChange,
            W::Nothing,
        ),
        (T::SwapBusy { lake: lake() }, S::AfterChange, W::Nothing),
        (
            T::ImportNotFolded { cause: cause() },
            S::AfterChange,
            W::All,
        ),
        (
            T::ImportStopped {
                reached: at,
                lake: lake(),
                cause: cause(),
            },
            S::AfterChange,
            W::Part,
        ),
        (
            T::ServerTooOld { major: 1, minor: 0 },
            S::AfterChange,
            W::Nothing,
        ),
        (T::Pooler, S::AfterChange, W::Nothing),
        (
            T::Tls {
                problem: Tls::NoBundle,
                detail: None,
            },
            S::AfterChange,
            W::Nothing,
        ),
        (
            T::ToolNames { problems: vec![] },
            S::AfterChange,
            W::Nothing,
        ),
        (
            T::NotForwarded {
                lake: lake(),
                doors: 1,
                last: None,
            },
            S::Unknown,
            W::Nothing,
        ),
        (
            T::ForwardLost {
                lake: lake(),
                exchange: Exchange::NoBundle,
            },
            S::UnderKey,
            W::Unknown,
        ),
        (
            T::NotFoldedYet {
                at,
                folded: Position(1),
            },
            S::AsIs,
            W::Nothing,
        ),
        (
            T::Remote {
                remote: Remote::Door { lake: lake() },
                exchange: Exchange::NoBundle,
            },
            S::Unknown,
            W::Unknown,
        ),
    ]
}

/// Every situation answers whether to send again and what was written,
/// the same after the wire.
#[test]
fn every_situation_answers_both_questions() {
    let mut seen = BTreeSet::new();
    for (situation, send, written) in situations() {
        let e = down(situation);
        let wire = serde_json::to_value(&e).unwrap();
        seen.insert(wire["situation"]["code"].as_str().unwrap().to_string());
        let back: Error = serde_json::from_value(wire).unwrap();
        for e in [&e, &back] {
            assert_eq!((e.send_again(), e.written()), (send, written), "{e:?}");
        }
        assert_eq!(e.needs_migration(), vec![]);
    }
    let known: BTreeSet<String> = codes::<Situation>("code")
        .iter()
        .map(|c| c.to_string())
        .collect();
    assert_eq!(seen, known, "the table holds every situation");
}
