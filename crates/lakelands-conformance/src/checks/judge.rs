//! `judge` (lakelands#1670,
//! `docs/decisions/113-a-judge-answers-what-rules-say-of-records.md`):
//! what a type's rules say of records, stored or not yet sent, answered
//! with the refusal a write gives and nothing appended.

use lakelands_api::judge::{
    Judge, JudgeReport, ProposedDeclaration, Rules, Subject, Unjudged, UnjudgedWhy,
};

use crate::fixture::source_record;
use crate::prelude::*;

check! { JUDGE_WRITES_NOTHING = a_judge_appends_nothing, "113: a judge of stored keys, of candidates, and of a record that breaks a refusing rule appends nothing: the head, the log's length and every field.s meta are what they were, and a write of the same record is still refused" }
check! { JUDGE_SAYS_WHAT_THE_WRITE_SAYS = a_judge_refuses_as_the_write_does, "113: for a record and a declared rule that refuses, the judge's refusal is the write's, word for word, naming the constraint, the type and the key; where the rule is not judged whole, the breaker it reports for the part it judged is that refusal, the unjudged part named beside it; an admitting rule the record breaks is reported too" }
check! { JUDGE_NAMES_WHAT_ONLY_A_WRITE_DECIDES = a_judge_names_what_only_a_write_decides, "113: over stored records a rule reading `previous()` or `changed()` is answered `unjudged` `TheWriteAlone` once for the rule, never a pass, its other conjuncts still judged; a candidate is judged as the ingest window judges it, so none is `TheWriteAlone` for it" }
check! { JUDGE_JUDGES_WHAT_THE_WRITE_JUDGES = a_judge_judges_what_the_write_judges, "113: a candidate for a stored record is judged by the rules its write would judge: a rule over `secret`, which a feed of `n` does not send, breaks the stored record and is not judged for the candidate; a candidate leaving the record as it stands is refused by none, though the stored record breaks the rule" }
check! { JUDGE_READS_AT_THE_READS_CLOCK = a_judge_reads_at_the_reads_clock, "113, 052: a declared rule and a proposed rule reading `today()` over stored keys each break, at each of the read's clocks, exactly the keys a `find` of `not(<rule>)` answers there: one clock rule for both forms" }
check! { JUDGE_NAMES_WHAT_NO_SCOPE_ANSWERS = a_judge_names_what_no_scope_answers, "113: a proposed rule calling `in_set()` is refused whole `invalid` with `InSetHere`; one calling `exists()` over a stored key and over a candidate alike answers `unjudged` `Unevaluable` with `ExistsHere`, named with each record and never a pass" }
check! { JUDGE_ANSWERS_NO_FIELD = a_judge_answers_no_field, "113, 105: a declared rule the caller is not shown is neither judged nor named, and naming it is refused `not_found`; a proposed rule reading a masked field is refused `not_granted` naming the field; no stored value appears in an answer" }
check! { JUDGE_IS_BOUNDED = a_judge_is_bounded, "113: more keys, or more candidates, than `limits.max_limit` is refused `too_large` on `records`, never cut; `max_limit` of them is judged whole" }
check! { JUDGE_JUDGES_ONE_TYPE = a_judge_judges_one_type, "113: a key the named type does not hold is refused `not_found`; a rule the type does not declare is refused `not_found`; a candidate of another type is refused whole `invalid` with `CandidateOfAnotherType`, nothing judged" }
check! { JUDGE_UNDER_A_PROPOSAL = a_judge_judges_under_a_proposal, "113, extended (lakelands#1834): candidates judged with `declared_as` are judged as if the proposal were in force and nothing is declared: a field it makes required is refused `Required` under it and not under the type in force, a constraint it adds is named on the candidate that breaks it, also when asked by name, a field it adds is taken; the head does not move" }
check! { JUDGE_REFUSES_A_PROPOSAL_AS_ITS_CHANGE = a_judge_refuses_a_proposal_as_its_change, "113, extended (lakelands#1834): a proposed declaration `apply_dry_run` refuses is refused by the judge with the same error, nothing judged and nothing appended" }
check! { JUDGE_TAKES_A_PROPOSAL_OF_ITS_TYPE = a_judge_takes_a_proposal_of_candidates_of_its_type, "113, extended (lakelands#1834): `declared_as` with stored keys is refused `invalid` with `ProposalOverKeys`; a proposal of another type than the call's is refused `invalid` with `ProposalOfAnotherType`, naming both" }
check! { JUDGE_UNDER_PROPOSED_VALUE_TYPES = a_judge_judges_under_proposed_value_types, "113, extended (lakelands#1834): a proposal's value types are judged with it: where `tone` admits `a` and the proposal widens it to `b` and binds a field to it, a candidate of `b` is taken and one of `z` refused `NotOneOf`; a value type `apply_dry_run` refuses is refused by the judge with the same error; nothing is declared" }
check! { JUDGE_GATES_A_RESHAPE_AS_A_MIGRATION = a_judge_gates_a_reshaping_proposal_as_a_migration, "113, extended (lakelands#1834): a proposal `declare` refuses as a reshape is judged as its migration's `to` where the migration gate takes it, a retyped field read as the proposal types it; where the gate refuses it, as for an author not shown a field the proposal names, the judge refuses with the gate's error; the head does not move" }
check! { JUDGE_IS_NO_TOOL = a_judge_is_no_tool, "113: the catalog a principal receives names no tool that judges" }
check! { JUDGE_READS_EARLIER_CANDIDATES = a_judge_reads_the_earlier_candidates_as_the_window_does, "113, 059, extended (lakelands#1849): a candidate is judged against the earlier candidates of its own call as the ingest window judges a delivery's second record against its first: of two readings of one meter, the second lower, the judge breaks the second by `never_lower` as the ingest refuses it, and not the first; the first alone, or the two sent the other way round, break nothing; a candidate that breaks a rule is not read, so a third above the second and below the first breaks too" }
check! { JUDGE_READS_WHAT_THE_WINDOW_ADMITS = a_judge_reads_an_earlier_candidate_the_window_admits, "113, 059, extended (lakelands#1849): an earlier candidate that breaks only a rule admitted at ingest stays in the series a later candidate is judged against, as the ingest window stores it: under `never_lower` with `at_ingest: admit`, readings 400, 300 and 350 are all stored by the ingest, and the judge breaks the second alone, the third read against the second" }
check! { JUDGE_READS_PAST_A_RULE_NOT_ASKED = a_judge_reads_past_what_a_rule_not_asked_refuses, "113, 059, extended (lakelands#1849): whether an earlier candidate stays in the series is judged by every rule that refuses at ingest, not only those asked: a reading above the meter's cap, which the ingest refuses, is not read by the one after it, though only `never_lower` is asked" }
check! { JUDGE_READS_THE_HEAD_PAST_AN_EARLIER_CANDIDATE = a_judge_reads_the_head_past_what_an_earlier_candidate_moves, "113, 059, extended (lakelands#1849): where an earlier candidate rewrites a record the head holds, a later candidate reads it as the candidate left it, not as the head holds it: a reading moved back to before a later one, higher, breaks the later as the ingest refuses it" }

/// `slip`, under `constraints`: `id` and `n` its source's, `secret`
/// authored, `next` a link to another slip.
fn slip(constraints: Value) -> Value {
    json!({"declare": "type", "name": "slip", "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}, "authority": "source"},
        {"name": "n", "type": {"kind": "number"}, "authority": "source"},
        {"name": "secret", "type": {"kind": "number"}}],
        "relations": [{"name": "next", "target": "slip"}],
        "constraints": constraints})
}

/// Slips `s1` (`n` 1) and `s2` (`n` 7), fed, each with an authored
/// `secret`; `n` must be positive at a write.
async fn slips(l: &Lake) -> Held {
    slips_under(l, json!([{"name": "positive", "holds": "n > 0"}])).await
}

/// [`slips`], `slip` under `constraints`.
async fn slips_under(l: &Lake, constraints: Value) -> Held {
    l.declare_json(slip(constraints)).await?;
    let fed =
        [("s1", 1), ("s2", 7)].map(|(k, n)| source_record("slip", k, json!({"id": k, "n": n})));
    l.ingest("ledger", fed.into())
        .await
        .must("feeding the slips")?;
    for k in ["s1", "s2"] {
        l.upsert("slip", k, json!({"secret": 4242})).await?;
    }
    Ok(())
}

/// A feed of slip `key` with `n`, as the owner.
async fn feed(
    l: &Lake,
    key: &str,
    n: i64,
) -> lakelands_api::Result<Vec<lakelands_api::write::Committed>> {
    let r = source_record("slip", key, json!({"id": key, "n": n}));
    l.ingest("ledger", vec![r]).await
}

fn keys(ks: &[&str]) -> Subject {
    Subject::Keys(ks.iter().map(|k| RecordKey::from(*k)).collect())
}

fn candidates(ty: &str, rs: &[(&str, i64)]) -> Subject {
    let rs = rs
        .iter()
        .map(|(k, n)| source_record(ty, k, json!({"id": k, "n": n})));
    Subject::Candidates(rs.collect())
}

fn declared() -> Rules {
    Rules::Declared { names: None }
}

fn proposed(name: &str, holds: &str) -> Rules {
    Rules::Proposed {
        name: name.into(),
        holds: holds.into(),
    }
}

async fn judged(
    l: &Lake,
    who: &Principal,
    subject: Subject,
    rules: Rules,
    at: ReadAt,
) -> lakelands_api::Result<JudgeReport> {
    let judge = Judge {
        subject,
        rules,
        at,
        declared_as: None,
    };
    let said = l.cat.judge(who, &"slip".into(), judge).await;
    said.map(|r| r.data)
}

async fn judge(l: &Lake, subject: Subject, rules: Rules) -> Result<JudgeReport, Failure> {
    judged(l, &l.own, subject, rules, ReadAt::default())
        .await
        .must("a judge")
}

/// The keys a report says break a rule, and the constraints they break.
fn broken(r: &JudgeReport) -> BTreeSet<(String, String)> {
    let named = |x: &Refusal| match x {
        Refusal::Constraint(s) => match &s.case {
            Case::ConstraintBroken { constraint, .. } => Some(constraint.to_string()),
            _ => None,
        },
        _ => None,
    };
    let each = r.records.iter().flat_map(|j| {
        let key = j.key.to_string();
        j.refusals
            .iter()
            .filter_map(named)
            .map(move |c| (key.clone(), c))
    });
    each.collect()
}

fn pairs(p: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    p.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

async fn a_judge_appends_nothing(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let head = store.head().await.must("the head")?;
    let log = log_events(store.as_ref()).await?.len();
    let known = [l.read("slip", "s1").await?, l.read("slip", "s2").await?];
    let s1 = judge(&l, keys(&["s1", "s2"]), proposed("big", "n > 5")).await?;
    let s2 = judge(&l, keys(&["s1"]), declared()).await?;
    let s3 = judge(&l, candidates("slip", &[("s3", -1)]), declared()).await?;
    ensure!(
        broken(&s1) == pairs(&[("s1", "big")]) && broken(&s3) == pairs(&[("s3", "positive")]),
        "the judges answer: {s1:?}, {s2:?}, {s3:?}"
    );
    head_unmoved(store.as_ref(), head, "a judge").await?;
    let after = log_events(store.as_ref()).await?.len();
    let again = [l.read("slip", "s1").await?, l.read("slip", "s2").await?];
    let same = |a: &Record, b: &Record| a.meta == b.meta;
    ensure!(
        after == log && same(&known[0], &again[0]) && same(&known[1], &again[1]),
        "a judge appends nothing: the log held {log} events and holds {after}"
    );
    let write = feed(&l, "s3", -1).await;
    ensure!(
        write.is_err(),
        "a write of a record a judge broke is still refused: {write:?}"
    );
    Ok(())
}

async fn a_judge_refuses_as_the_write_does(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let write = feed(&l, "s3", -1).await;
    let write = reason(&write).cloned();
    let said = judge(&l, candidates("slip", &[("s3", -1)]), declared()).await?;
    let first = said.records.first().map(|r| r.refusals.clone());
    ensure!(
        write.is_some() && first == Some(write.clone().into_iter().collect()),
        "the judge's refusal of `s3` is the write's, {write:?}: it answers {said:?}"
    );
    // A rule judged in part: `n > 5` breaks `s1`, `previous(n)` is the
    // write's alone, named beside it.
    let part = judge(
        &l,
        keys(&["s1"]),
        proposed("grows", "n > 5 and previous(n) < n"),
    )
    .await?;
    let alone = Unjudged {
        constraint: "grows".into(),
        why: UnjudgedWhy::TheWriteAlone,
    };
    ensure!(
        broken(&part) == pairs(&[("s1", "grows")]) && part.unjudged == [alone],
        "the part judged breaks `s1` and the part only a write decides is named: {part:?}"
    );
    // An admitting rule a record breaks is reported, as a walk reports it.
    let admit = json!([{"name": "positive", "holds": "n > 0", "at_ingest": "admit"}]);
    l.declare_json(slip(admit)).await?;
    feed(&l, "s4", -2).await.must("an admitted feed")?;
    let admitted = judge(&l, candidates("slip", &[("s4", -3)]), declared()).await?;
    ensure!(
        broken(&admitted) == pairs(&[("s4", "positive")]),
        "an admitting rule `s4` breaks is reported: {admitted:?}"
    );
    Ok(())
}

async fn a_judge_names_what_only_a_write_decides(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let rule = || proposed("steady", "n > 2 and changed(n)");
    let stored = judge(&l, keys(&["s1", "s2"]), rule()).await?;
    let alone = Unjudged {
        constraint: "steady".into(),
        why: UnjudgedWhy::TheWriteAlone,
    };
    ensure!(
        stored.unjudged == [alone] && broken(&stored) == pairs(&[("s1", "steady")]),
        "over stored keys `changed(n)` is named once, `n > 2` still judged: {stored:?}"
    );
    let sent = judge(&l, candidates("slip", &[("s1", 0), ("s2", 8)]), rule()).await?;
    ensure!(
        sent.unjudged.is_empty() && broken(&sent) == pairs(&[("s1", "steady")]),
        "a candidate is judged as the window judges it, every part: `s1` falls to 0, \
         `s2` changes to 8; nothing is the write's alone: {sent:?}"
    );
    Ok(())
}

async fn a_judge_judges_what_the_write_judges(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let small = || proposed("small", "secret < 100");
    let stored = judge(&l, keys(&["s1"]), small()).await?;
    let sent = judge(&l, candidates("slip", &[("s1", 3)]), small()).await?;
    let quiet = |r: &JudgeReport| r.records.iter().all(|j| j.refusals.is_empty());
    ensure!(
        broken(&stored) == pairs(&[("s1", "small")]) && quiet(&sent) && sent.records.len() == 1,
        "`small` breaks the stored `s1`; a feed of `n` sends no `secret`, so the write \
         judges no `small`: {stored:?}, {sent:?}"
    );
    let big = || proposed("big", "n > 9");
    let stored = judge(&l, keys(&["s2"]), big()).await?;
    let same = judge(&l, candidates("slip", &[("s2", 7)]), big()).await?;
    ensure!(
        broken(&stored) == pairs(&[("s2", "big")]) && quiet(&same) && same.records.len() == 1,
        "`big` breaks the stored `s2`; a candidate leaving it as it stands is refused by \
         none: {stored:?}, {same:?}"
    );
    Ok(())
}

async fn a_judge_reads_at_the_reads_clock(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(
        json!({"declare": "type", "name": "slip", "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}, "authority": "source"},
        {"name": "due", "type": {"kind": "date"}, "authority": "source"}],
        "constraints": [{"name": "current", "holds": "due >= today()", "at_ingest": "admit"}]}),
    )
    .await?;
    let due = |k: &str, d: &str| source_record("slip", k, json!({"id": k, "due": d}));
    let first = vec![
        due("s1", "2000-01-01"),
        due("s2", "2400-01-01"),
        due("s3", "2999-01-01"),
    ];
    let fed = l.ingest("ledger", first).await.must("feeding the slips")?;
    let at = fed.last().map(|c| c.position);
    l.ingest("ledger", vec![due("s4", "2000-01-01")])
        .await
        .must("feeding `s4`")?;
    let instant = |s: &str| {
        s.parse::<Timestamp>()
            .map_err(|_| Failure::new("an instant"))
    };
    let (valid, host) = (
        instant("2500-01-01T00:00:00Z")?,
        instant("2450-01-01T00:00:00Z")?,
    );
    let asked = [
        (None, None, None),
        (at, None, None),
        (None, Some(valid), None),
        (at, Some(valid), None),
        (None, None, Some(host)),
    ];
    for (as_of, valid_at, clock) in asked {
        let read = ReadAt {
            as_of,
            valid_at,
            clock,
        };
        let held: &[&str] = match as_of {
            Some(_) => &["s1", "s2", "s3"],
            None => &["s1", "s2", "s3", "s4"],
        };
        let find = Find {
            filter: Some("not(due >= today())".into()),
            at: read,
            ..Find::default()
        };
        let out = l.all_found("slip", find).await?;
        let out: BTreeSet<String> = out.iter().map(|r| r.key.to_string()).collect();
        for (form, rules, name) in [
            ("declared", declared(), "current"),
            ("proposed", proposed("due", "due >= today()"), "due"),
        ] {
            let said = judged(&l, &l.own, keys(held), rules, read).await;
            let said = said.must("a judge at a clock")?;
            let want = (out.iter()).map(|k| (k.clone(), name.to_owned())).collect();
            ensure!(
                broken(&said) == want,
                "at {read:?}, the {form} rule breaks exactly the keys the read rules out, \
                 {out:?}: {said:?}"
            );
        }
    }
    Ok(())
}

async fn a_judge_names_what_no_scope_answers(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let set = judged(
        &l,
        &l.own,
        keys(&["s1"]),
        proposed("x", "in_set('s')"),
        ReadAt::default(),
    );
    let set = set.await;
    ensure!(
        matches!(invalid_case(&set), Some(Case::InSetHere)),
        "`in_set()` in a proposed rule is refused whole `invalid`: {set:?}"
    );
    let rule = || proposed("x", "exists(next)");
    for (what, subject) in [
        ("a stored key", keys(&["s1"])),
        ("a candidate", candidates("slip", &[("s5", 1)])),
    ] {
        let said = judged(&l, &l.own, subject, rule(), ReadAt::default()).await;
        let named = said.as_ref().is_ok_and(|r| {
            r.unjudged.iter().any(|u| {
                matches!(
                    &u.why,
                    UnjudgedWhy::Unevaluable {
                        index: 0,
                        case: Case::ExistsHere
                    }
                )
            }) && broken(r).is_empty()
        });
        let refused = matches!(invalid_case(&said), Some(Case::ExistsHere));
        ensure!(
            named || refused,
            "`exists()` over {what} is named `Unevaluable`, never a pass: {said:?}"
        );
    }
    Ok(())
}

async fn a_judge_answers_no_field(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let both = json!([{"name": "positive", "holds": "n > 0"},
                      {"name": "kept", "holds": "secret > 0", "at_ingest": "admit"}]);
    slips_under(&l, both).await?;
    let fields = [
        ("id", Access::Read),
        ("n", Access::Read),
        ("secret", Access::Masked),
    ];
    let who = field_access(store.as_ref(), "masked", "slip", &fields);
    let all = judged(&l, &who, keys(&["s1"]), declared(), ReadAt::default()).await;
    let all = all.must("a judge of every rule shown")?;
    let text = serde_json::to_string(&all).unwrap_or_default();
    ensure!(
        !text.contains("kept") && !text.contains("4242"),
        "a rule over a masked field is neither judged nor named, and no stored value \
         appears: {text}"
    );
    let names = Rules::Declared {
        names: Some(vec!["kept".into()]),
    };
    let named = judged(&l, &who, keys(&["s1"]), names, ReadAt::default()).await;
    ensure!(
        matches!(named, Err(Error::NotFound { .. })),
        "naming a rule not shown is refused `not_found`: {named:?}"
    );
    let probe = judged(
        &l,
        &who,
        keys(&["s1"]),
        proposed("p", "secret > 0"),
        ReadAt::default(),
    );
    let probe = probe.await;
    ensure!(
        matches!(refused_on(&probe), Some(("secret", Refusal::NotGranted))),
        "a proposed rule reading a masked field is refused `not_granted` on it: {probe:?}"
    );
    Ok(())
}

async fn a_judge_is_bounded(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let max = limits().max_limit as usize;
    let many: Vec<RecordKey> = (0..=max).map(|_| RecordKey::from("s1")).collect();
    let sent: Vec<SourceRecord> = (0..=max)
        .map(|i| {
            source_record(
                "slip",
                &format!("c{i}"),
                json!({"id": format!("c{i}"), "n": 1}),
            )
        })
        .collect();
    for (what, subject) in [
        ("keys", Subject::Keys(many.clone())),
        ("candidates", Subject::Candidates(sent)),
    ] {
        let said = judged(&l, &l.own, subject, declared(), ReadAt::default()).await;
        ensure!(
            matches!(refused_on(&said), Some(("records", Refusal::TooLarge { max: m })) if *m as usize == max),
            "{} {what} is refused `too_large` on `records`: {:?}",
            max + 1,
            said.as_ref().map(|r| r.records.len())
        );
    }
    let whole = judge(&l, Subject::Keys(many[..max].to_vec()), declared()).await?;
    ensure!(
        whole.records.len() == max,
        "{max} keys are judged whole: {} answered",
        whole.records.len()
    );
    Ok(())
}

async fn a_judge_judges_one_type(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    l.declare_json(json!({"declare": "type", "name": "memo", "fields": [
        {"name": "n", "type": {"kind": "number"}}]}))
        .await?;
    let absent = judged(
        &l,
        &l.own,
        keys(&["s1", "zz"]),
        declared(),
        ReadAt::default(),
    )
    .await;
    let names = Rules::Declared {
        names: Some(vec!["nope".into()]),
    };
    let rule = judged(&l, &l.own, keys(&["s1"]), names, ReadAt::default()).await;
    ensure!(
        matches!(absent, Err(Error::NotFound { .. }))
            && matches!(
                rule,
                Err(Error::NotFound {
                    missing: Missing::Constraint { .. }
                })
            ),
        "a key the type does not hold and a rule it does not declare are refused \
         `not_found`: {absent:?}, {rule:?}"
    );
    let Subject::Candidates(mut mixed) = candidates("slip", &[("s5", 1)]) else {
        return Err(Failure::new("candidates"));
    };
    mixed.push(source_record("memo", "m1", json!({"n": 1})));
    let said = judged(
        &l,
        &l.own,
        Subject::Candidates(mixed),
        declared(),
        ReadAt::default(),
    );
    let said = said.await;
    let want = Case::CandidateOfAnotherType {
        named: "slip".into(),
        carried: "memo".into(),
    };
    ensure!(
        invalid_case(&said) == Some(&want),
        "a candidate of another type is refused whole as {want:?}: {said:?}"
    );
    Ok(())
}

async fn a_judge_is_no_tool(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let lake = l.describe().await?;
    let named = tools(&lake).map_err(|p| Failure::new(format!("no tools: {p:?}")))?;
    let judging: Vec<_> = (named.iter())
        .filter(|t| t.name.contains("judge"))
        .map(|t| t.name.clone())
        .collect();
    ensure!(judging.is_empty(), "no tool judges: {judging:?}");
    Ok(())
}

async fn a_judge_reads_the_earlier_candidates_as_the_window_does(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let rule =
        "preceding(stand, datum, zaehler) is null or stand >= preceding(stand, datum, zaehler)";
    l.declare_json(
        json!({"declare": "type", "name": "reading", "key": ["zaehler", "datum"],
        "fields": [{"name": "zaehler", "type": {"kind": "text"}, "authority": "source"},
                   {"name": "datum", "type": {"kind": "date"}, "authority": "source"},
                   {"name": "stand", "type": {"kind": "number"}, "authority": "source"}],
        "constraints": [{"name": "never_lower", "holds": rule}]}),
    )
    .await?;
    let reading = |datum: &str, stand: i64| {
        let fields = json!({"zaehler": "WZ-1", "datum": datum, "stand": stand});
        source_record("reading", &format!("WZ-1:{datum}"), fields)
    };
    let (first, second) = (reading("2026-01-01", 400), reading("2026-01-11", 300));
    let judge = |rs: Vec<SourceRecord>| {
        let subject = Subject::Candidates(rs);
        let j = Judge {
            subject,
            rules: declared(),
            at: ReadAt::default(),
            declared_as: None,
        };
        async { (l.cat.judge(&l.own, &"reading".into(), j).await).map(|r| r.data) }
    };
    let two = judge(vec![first.clone(), second.clone()])
        .await
        .must("a judge of two")?;
    let alone = judge(vec![first.clone()])
        .await
        .must("a judge of the first")?;
    let back = judge(vec![second.clone(), first.clone()])
        .await
        .must("a judge the other way")?;
    // A broken one is not read: the third is judged against the first.
    let third = reading("2026-01-21", 350);
    let past = (vec![first.clone(), second.clone(), third]).into_iter();
    let past = judge(past.collect()).await.must("a judge of three")?;
    let fed = l.ingest("meter", vec![first, second]).await;
    let refused = matches!(reason(&fed), Some(Refusal::Constraint(c))
        if matches!(&c.case, Case::ConstraintBroken { constraint, .. } if constraint.as_str() == "never_lower"));
    let index = |r: &JudgeReport| {
        let broke = r.records.iter().filter(|j| !j.refusals.is_empty());
        broke.map(|j| j.index).collect::<Vec<_>>()
    };
    let second_broke = two
        .records
        .get(1)
        .is_some_and(|j| j.refusals == reason(&fed).cloned().into_iter().collect::<Vec<_>>());
    ensure!(
        refused && index(&two) == [1] && second_broke,
        "the second reading, lower, is refused `never_lower` by the ingest and broken by the judge, the first not: {fed:?}, {two:?}"
    );
    ensure!(
        index(&alone).is_empty() && index(&back).is_empty(),
        "the first alone, and the two the other way round, break nothing: {alone:?}, {back:?}"
    );
    ensure!(
        index(&past) == [1, 2],
        "a third reading above the broken second and below the first is judged against the first: {past:?}"
    );
    Ok(())
}

/// The rule of the series checks: a meter's reading never falls below the
/// one before it by date.
const NEVER_LOWER: &str =
    "preceding(stand, datum, zaehler) is null or stand >= preceding(stand, datum, zaehler)";

/// Which of `rs`, candidates of `ty`, a judge of `rules` breaks.
async fn breakers(
    l: &Lake,
    ty: &str,
    rs: Vec<SourceRecord>,
    rules: Rules,
) -> Result<Vec<u32>, Failure> {
    let j = Judge {
        subject: Subject::Candidates(rs),
        rules,
        at: ReadAt::default(),
        declared_as: None,
    };
    let r = (l.cat.judge(&l.own, &ty.into(), j).await).must("a judge of candidates")?;
    let broke = r.data.records.iter().filter(|j| !j.refusals.is_empty());
    Ok(broke.map(|j| j.index).collect())
}

async fn a_judge_reads_an_earlier_candidate_the_window_admits(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(
        json!({"declare": "type", "name": "reading", "key": ["zaehler", "datum"],
        "fields": [{"name": "zaehler", "type": {"kind": "text"}, "authority": "source"},
                   {"name": "datum", "type": {"kind": "date"}, "authority": "source"},
                   {"name": "stand", "type": {"kind": "number"}, "authority": "source"}],
        "constraints": [{"name": "never_lower", "holds": NEVER_LOWER, "at_ingest": "admit"}]}),
    )
    .await?;
    let reading = |datum: &str, stand: i64| {
        let fields = json!({"zaehler": "WZ-1", "datum": datum, "stand": stand});
        source_record("reading", &format!("WZ-1:{datum}"), fields)
    };
    let three = vec![
        reading("2026-01-01", 400),
        reading("2026-01-11", 300),
        reading("2026-01-21", 350),
    ];
    let judged = breakers(&l, "reading", three.clone(), declared()).await?;
    l.ingest("meter", three)
        .await
        .must("the ingest admits all three")?;
    let mut stored = Vec::new();
    for datum in ["2026-01-01", "2026-01-11", "2026-01-21"] {
        let key = format!("WZ-1:{datum}");
        let r = l.read("reading", &key).await?;
        stored.push(r.fields.get("stand").cloned());
    }
    ensure!(
        stored == [Some(json!(400)), Some(json!(300)), Some(json!(350))],
        "the ingest stores all three readings under a rule it admits: {stored:?}"
    );
    ensure!(
        judged == [1],
        "the second reading breaks `never_lower` and the third, above the stored second, does not: {judged:?}"
    );
    Ok(())
}

async fn a_judge_reads_the_head_past_what_an_earlier_candidate_moves(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    // Keyed apart from the series, so a record can move within it.
    l.declare_json(json!({"declare": "type", "name": "reading", "key": ["id"],
        "fields": [{"name": "id", "type": {"kind": "text"}, "authority": "source"},
                   {"name": "zaehler", "type": {"kind": "text"}, "authority": "source"},
                   {"name": "datum", "type": {"kind": "date"}, "authority": "source"},
                   {"name": "stand", "type": {"kind": "number"}, "authority": "source"}],
        "constraints": [{"name": "never_lower", "holds": NEVER_LOWER}]}))
        .await?;
    let reading = |id: &str, datum: &str, stand: i64| {
        let fields = json!({"id": id, "zaehler": "WZ-1", "datum": datum, "stand": stand});
        source_record("reading", id, fields)
    };
    l.ingest("meter", vec![reading("a", "2026-01-11", 100)])
        .await
        .must("the head's reading")?;
    // `a` moved back to the first, higher; `b` after it, below it.
    let two = vec![
        reading("a", "2026-01-01", 400),
        reading("b", "2026-01-21", 300),
    ];
    let judged = breakers(&l, "reading", two.clone(), declared()).await?;
    let fed = l.ingest("meter", two).await;
    let refused = matches!(reason(&fed), Some(Refusal::Constraint(c))
        if matches!(&c.case, Case::ConstraintBroken { constraint, key, .. }
            if constraint.as_str() == "never_lower" && key.as_str() == "b"));
    ensure!(
        refused && judged == [1],
        "`b` reads `a` as the earlier candidate moved it, so it breaks `never_lower` as the ingest refuses it, not the head's `a`: {fed:?}, {judged:?}"
    );
    // `a` moved twice: the second reads only itself, not the first's `a`.
    let twice = vec![
        reading("a", "2026-01-01", 400),
        reading("a", "2026-01-21", 300),
    ];
    let judged = breakers(&l, "reading", twice.clone(), declared()).await?;
    let fed = l.ingest("meter", twice).await;
    ensure!(
        fed.is_ok() && judged.is_empty(),
        "a candidate rewriting an earlier one's key replaces it in the series, as the ingest admits it: {fed:?}, {judged:?}"
    );
    Ok(())
}

async fn a_judge_reads_past_what_a_rule_not_asked_refuses(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(
        json!({"declare": "type", "name": "reading", "key": ["zaehler", "datum"],
        "fields": [{"name": "zaehler", "type": {"kind": "text"}, "authority": "source"},
                   {"name": "datum", "type": {"kind": "date"}, "authority": "source"},
                   {"name": "stand", "type": {"kind": "number"}, "authority": "source"}],
        "constraints": [{"name": "never_lower", "holds": NEVER_LOWER},
                        {"name": "capped", "holds": "stand <= 1000"}]}),
    )
    .await?;
    let reading = |datum: &str, stand: i64| {
        let fields = json!({"zaehler": "WZ-1", "datum": datum, "stand": stand});
        source_record("reading", &format!("WZ-1:{datum}"), fields)
    };
    let two = || vec![reading("2026-01-01", 2000), reading("2026-01-11", 300)];
    let names = Some(vec!["never_lower".into()]);
    let asked = breakers(&l, "reading", two(), Rules::Declared { names }).await?;
    let all = breakers(&l, "reading", two(), declared()).await?;
    ensure!(
        asked.is_empty() && all == [0],
        "the capped first reading, which the ingest refuses, is not read by the second, asked `never_lower` alone or every rule: {asked:?}, {all:?}"
    );
    Ok(())
}

/// `slip` as `constraints` and `extra` fields propose it, not declared.
fn proposal(extra: Value, constraints: Value) -> Result<ProposedDeclaration, Failure> {
    let mut decl = slip(constraints);
    if let (Some(fields), Some(extra)) = (decl["fields"].as_array_mut(), extra.as_array()) {
        fields.retain(|f| !extra.iter().any(|e| e["name"] == f["name"]));
        fields.extend(extra.iter().cloned());
    }
    let Declaration::Type(ty) = serde_json::from_value(decl).doing("reading the proposal")? else {
        return Err(Failure::new("a proposal of a type"));
    };
    Ok(ProposedDeclaration {
        ty,
        value_types: vec![],
    })
}

/// A judge of slips under `declared_as`, as the owner.
async fn judged_as(
    l: &Lake,
    subject: Subject,
    rules: Rules,
    declared_as: Option<ProposedDeclaration>,
) -> lakelands_api::Result<JudgeReport> {
    judged_by(l, &l.own, (subject, rules), declared_as).await
}

/// A judge of slips under `declared_as`, as `who`.
async fn judged_by(
    l: &Lake,
    who: &Principal,
    (subject, rules): (Subject, Rules),
    declared_as: Option<ProposedDeclaration>,
) -> lakelands_api::Result<JudgeReport> {
    let judge = Judge {
        subject,
        rules,
        at: ReadAt::default(),
        declared_as,
    };
    (l.cat.judge(who, &"slip".into(), judge).await).map(|r| r.data)
}

/// The cases of each record's refusals, by key.
fn cases(r: &JudgeReport) -> BTreeMap<String, Vec<Case>> {
    let case = |x: &Refusal| match x {
        Refusal::Constraint(s) | Refusal::Invalid(s) => Some(s.case.clone()),
        _ => None,
    };
    let each = (r.records.iter()).map(|j| {
        (
            j.key.to_string(),
            j.refusals.iter().filter_map(case).collect(),
        )
    });
    each.collect()
}

async fn a_judge_judges_under_a_proposal(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips_under(&l, json!([])).await?;
    let head = store.head().await.must("the head")?;
    let required =
        json!([{"name": "n", "type": {"kind": "number"}, "authority": "source", "required": true}]);
    let big = json!([{"name": "big", "holds": "n > 5"}]);
    let proposed = proposal(required, big)?;
    let three = || {
        let none = source_record("slip", "s3", json!({"id": "s3"}));
        let Subject::Candidates(mut rs) = candidates("slip", &[("s4", 3), ("s5", 9)]) else {
            unreachable!("candidates")
        };
        rs.insert(0, none);
        Subject::Candidates(rs)
    };
    let in_force = judged_as(&l, three(), declared(), None)
        .await
        .must("a judge in force")?;
    let under = judged_as(&l, three(), declared(), Some(proposed.clone()))
        .await
        .must("a judge under the proposal")?;
    let named = Rules::Declared {
        names: Some(vec!["big".into()]),
    };
    let by_name = judged_as(&l, three(), named, Some(proposed))
        .await
        .must("a judge of `big` under the proposal")?;
    let breaks = |r: &JudgeReport| r.records.iter().any(|j| !j.refusals.is_empty());
    ensure!(
        !breaks(&in_force),
        "under the type in force no candidate breaks a rule: {in_force:?}"
    );
    let under_cases = cases(&under);
    let required = Case::Required {
        ty: "slip".into(),
        field: "n".into(),
    };
    let s3 = under_cases.get("s3").is_some_and(|c| c.contains(&required));
    let s5 = under_cases.get("s5").is_some_and(|c| c.is_empty());
    ensure!(
        s3 && broken(&under) == pairs(&[("s4", "big")]) && s5,
        "under the proposal `s3` is refused {required:?}, `s4` breaks `big`, `s5` nothing: {under:?}"
    );
    ensure!(
        broken(&by_name) == pairs(&[("s4", "big")]),
        "`big`, asked by name, is the proposal's and breaks `s4`: {by_name:?}"
    );
    // A field the proposal adds, which the type in force does not hold.
    let note = json!([{"name": "note", "type": {"kind": "text"}, "authority": "source"}]);
    let noted = proposal(note, json!([]))?;
    let sent = || {
        let r = source_record("slip", "s6", json!({"id": "s6", "n": 1, "note": "x"}));
        Subject::Candidates(vec![r])
    };
    let unknown = judged_as(&l, sent(), declared(), None)
        .await
        .must("a judge of a note in force")?;
    let taken = judged_as(&l, sent(), declared(), Some(noted))
        .await
        .must("a judge of a note proposed")?;
    ensure!(
        breaks(&unknown) && !breaks(&taken),
        "a `note` the type in force does not hold is refused, and taken under the proposal: {unknown:?}, {taken:?}"
    );
    head_unmoved(store.as_ref(), head, "a judge under a proposal").await?;
    let declared_now = format!("{:?}", l.describe().await?);
    ensure!(
        !declared_now.contains("\"big\"") && !declared_now.contains("\"note\""),
        "nothing of a proposal is declared"
    );
    Ok(())
}

async fn a_judge_refuses_a_proposal_as_its_change(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let head = store.head().await.must("the head")?;
    let ghost = json!([{"name": "n", "type": {"kind": "number"}, "authority": "source"},
        {"name": "who", "type": {"kind": "reference", "target": "ghost"}, "authority": "source"}]);
    let bad = proposal(ghost, json!([{"name": "positive", "holds": "n > 0"}]))?;
    let dry = l
        .cat
        .apply_dry_run(&l.own, vec![Declaration::Type(bad.ty.clone())])
        .await;
    let said = judged_as(&l, candidates("slip", &[("s3", 1)]), declared(), Some(bad)).await;
    let (Err(dry), Err(said)) = (dry.map(|_| ()), said) else {
        return Err(Failure::new(
            "the dry run and the judge both refuse the proposal",
        ));
    };
    ensure!(
        dry == said,
        "the judge refuses the proposal as `apply_dry_run` does: {dry:?}, {said:?}"
    );
    head_unmoved(store.as_ref(), head, "a judge of a refused proposal").await
}

async fn a_judge_takes_a_proposal_of_candidates_of_its_type(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let same = proposal(json!([]), json!([]))?;
    let over_keys = judged_as(&l, keys(&["s1"]), declared(), Some(same)).await;
    ensure!(
        invalid_case(&over_keys) == Some(&Case::ProposalOverKeys),
        "stored keys under a proposal are refused `ProposalOverKeys`: {over_keys:?}"
    );
    let mut memo = proposal(json!([]), json!([]))?;
    memo.ty.name = "memo".into();
    let other = judged_as(&l, candidates("slip", &[("s3", 1)]), declared(), Some(memo)).await;
    let want = Case::ProposalOfAnotherType {
        named: "slip".into(),
        carried: "memo".into(),
    };
    ensure!(
        invalid_case(&other) == Some(&want),
        "a proposal of another type is refused {want:?}: {other:?}"
    );
    Ok(())
}

fn sent(rs: &[(&str, Value)]) -> Subject {
    let rs = rs.iter().map(|(k, v)| {
        let mut fields = json!({"id": k, "n": 1});
        if let (Some(f), Some(v)) = (fields.as_object_mut(), v.as_object()) {
            f.extend(v.clone());
        }
        source_record("slip", k, fields)
    });
    Subject::Candidates(rs.collect())
}

fn value_type(decl: Value) -> Result<ValueTypeDecl, Failure> {
    match serde_json::from_value(decl).doing("reading the value type")? {
        Declaration::ValueType(v) => Ok(v),
        _ => Err(Failure::new("a value type")),
    }
}

async fn a_judge_judges_under_proposed_value_types(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let tone = |one_of: Value| json!({"declare": "value_type", "name": "tone", "kind": "text", "one_of": one_of});
    l.declare_json(tone(json!(["a"]))).await?;
    slips(&l).await?;
    let head = store.head().await.must("the head")?;
    let bound = json!([{"name": "t", "type": {"kind": "text", "value_type": "tone"}, "authority": "source"}]);
    let mut wider = proposal(bound, json!([{"name": "positive", "holds": "n > 0"}]))?;
    wider.value_types = vec![value_type(tone(json!(["a", "b"])))?];
    let two = || sent(&[("s3", json!({"t": "b"})), ("s4", json!({"t": "z"}))]);
    let under = judged_as(&l, two(), declared(), Some(wider.clone()))
        .await
        .must("a judge under the wider tone")?;
    let got = cases(&under);
    let s3 = got.get("s3").is_some_and(|c| c.is_empty());
    let s4 = (got.get("s4").into_iter().flatten()).any(|c| matches!(c, Case::NotOneOf { .. }));
    ensure!(
        s3 && s4,
        "under the proposal `b` is a tone and `z` is refused `NotOneOf`: {under:?}"
    );
    let mut bad = wider;
    bad.value_types = vec![value_type(json!({"declare": "value_type", "name": "tone",
        "kind": "number", "one_of": ["a"]}))?];
    let set = (bad.value_types.iter().cloned().map(Declaration::ValueType))
        .chain([Declaration::Type(bad.ty.clone())]);
    let dry = l.cat.apply_dry_run(&l.own, set.collect()).await;
    let said = judged_as(&l, two(), declared(), Some(bad)).await;
    let (Err(dry), Err(said)) = (dry.map(|_| ()), said) else {
        return Err(Failure::new(
            "the dry run and the judge both refuse the value type",
        ));
    };
    ensure!(
        dry == said,
        "the judge refuses the value type as `apply_dry_run` does: {dry:?}, {said:?}"
    );
    head_unmoved(store.as_ref(), head, "a judge under proposed value types").await?;
    let now = format!("{:?}", l.describe().await?);
    ensure!(!now.contains("\"b\""), "the wider tone is not declared");
    Ok(())
}

async fn a_judge_gates_a_reshaping_proposal_as_a_migration(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    slips(&l).await?;
    let head = store.head().await.must("the head")?;
    let text_n = json!([{"name": "n", "type": {"kind": "text"}, "authority": "source"}]);
    let retyped = proposal(text_n, json!([]))?;
    let dry = l
        .cat
        .apply_dry_run(&l.own, vec![Declaration::Type(retyped.ty.clone())])
        .await;
    ensure!(
        matches!(invalid_case(&dry), Some(Case::Reshapes { .. })),
        "`declare` refuses the retype as a reshape: {dry:?}"
    );
    let two = || sent(&[("s3", json!({"n": "x"})), ("s4", json!({"n": 3}))]);
    let under = judged_as(&l, two(), declared(), Some(retyped.clone()))
        .await
        .must("a judge under the retype")?;
    let got = cases(&under);
    let s3 = got.get("s3").is_some_and(|c| c.is_empty());
    let s4 = got.get("s4").is_some_and(|c| !c.is_empty());
    ensure!(
        s3 && s4,
        "under the retype a text `n` is taken and a number refused: {under:?}"
    );
    let mut who = field_access(
        store.as_ref(),
        "architect",
        "slip",
        &[("secret", Access::None)],
    );
    who.grants.schema = true;
    who.grants.restricted = true;
    let gate = l.cat.migrate(&who, Migration::to(retyped.ty.clone())).await;
    let said = judged_by(&l, &who, (two(), declared()), Some(retyped)).await;
    let (Err(gate), Err(said)) = (gate.map(|_| ()), said) else {
        return Err(Failure::new(
            "the migration gate and the judge both refuse the hidden field's author",
        ));
    };
    ensure!(
        gate == said,
        "the judge refuses the reshape with the migration gate's error: {gate:?}, {said:?}"
    );
    head_unmoved(store.as_ref(), head, "a judge of a reshaping proposal").await
}
