//! A window an ingest holds across calls
//! (`docs/decisions/135-an-ingest-may-refuse-whole-on-a-conflict-hold-a-window-across-calls-and-answer-before-its-embeds.md`):
//! staged where nobody reads it, judged whole at its commit and appended
//! once, and gone after any refusal, an abandon or a reopen.

use lakelands_api::{IngestOpts, IngestWindow, WindowEnd, WindowId, ingest_all_with};

use super::ingest_condition::{broken, conflicts, declared, doc, fed, held, refusal, refusing};
use crate::fixture::{committed, refused_unmoved};
use crate::prelude::*;
use WindowEnd::{Abandon, Commit, Hold, Open};

check! { WINDOW_LANDS_ONCE = a_held_window_lands_at_one_position_on_its_commit, "135: the records of a window's calls are answered nothing until its `commit`, which writes them all in one window at the head, `records`, `duplicates` and `held` counted over the window from 0; the window is then gone" }
check! { WINDOW_UNSEEN = a_held_window_is_read_by_nobody_before_its_commit, "135: staged records move no head and are found by no read until their window is committed" }
check! { WINDOW_REFUSED_WHOLE = a_refusal_at_a_windows_commit_writes_none_of_it_and_names_its_index_across_calls, "135: a record is judged at the `commit` alone; the first one refused is named by its index across the window's calls, with `from` 0, nothing is written and the window is gone" }
check! { WINDOW_CONFLICT = a_conflict_at_commit_refuses_a_quarantining_window_whole, "135: under `quarantine_refused` and `conflicts_refuse_whole` a conflict refuses the window whole, nothing written and nothing quarantined; without one its content refusals are quarantined and the rest lands once" }
check! { WINDOW_ABANDONED = an_abandoned_window_writes_nothing_and_abandoning_again_answers_empty, "135: an `abandon` answers nothing and writes nothing, whether or not the window is held, and of one not held whatever its options; one that carries a record is refused `ingest_window_mismatch` naming `records`, and its window is dropped" }
check! { WINDOW_SOURCE_FAULTS = a_source_that_faults_in_a_held_window_abandons_it_and_writes_nothing, "135: a source that yields a fault after two records, in the call that opens a window or in one that holds it, ends the call with that fault; the window is dropped, nothing is written and a later `commit` of it is refused `ingest_window_unknown`" }
check! { WINDOW_UNKNOWN = a_call_naming_a_window_never_opened_is_refused_unknown, "135: a `hold` or a `commit` of a window never opened is refused `ingest_window_unknown` and writes nothing" }
check! { WINDOW_OPEN_TWICE = opening_a_held_window_again_is_refused_and_keeps_it, "135: an `open` of a window already held is refused `ingest_window_open`; nothing of the call is staged and the held window still commits" }
check! { WINDOW_MISMATCH = a_call_whose_options_differ_from_its_windows_opening_is_refused_and_drops_it, "135: a call whose source or options are not those its window was opened with, or that sets `commit_window` or `run`, is refused `ingest_window_mismatch` naming the first that differs, and the window is dropped" }
check! { WINDOW_OVER = a_window_past_the_lakes_held_records_is_refused_and_dropped, "135: the call that would stage past `limits.held_window_records` over all the lake's windows, its own records counted as it stages them, is refused `ingest_window_over` naming it; its window is dropped, the others are kept, and at 0 no window is held", given }
check! { WINDOW_OPENINGS_COUNTED = empty_windows_fill_the_lakes_held_records, "135: an open window costs `limits.held_window_records` one unit before it stages anything: the opening past it is refused `ingest_window_over`, whose message counts open windows, and holds nothing, and one opens again once another is abandoned", given }
check! { WINDOW_OPEN_GRANTED = a_caller_that_may_not_ingest_opens_no_window, "135: an `open` by a caller without the ingest grant is refused as not granted, as its commit would be, and holds nothing" }
check! { WINDOW_STAGE_GRANTED = a_call_whose_caller_may_no_longer_ingest_drops_its_window, "135: a `hold` or a `commit` by a caller its ingest grant was taken from since its window opened is refused as not granted, writes nothing and drops the window; its `abandon` needs no grant, answers empty and drops it too" }
check! { WINDOW_STAGE_TYPE_GRANTED = a_record_of_a_type_its_caller_may_write_none_of_drops_its_window, "135: a record its `open` or a `hold` stages of a type its caller's grant lets it write no record of, by a pair it cannot apply or admitting none, or keeps from it by a type grant or the lake's default, is refused as it is staged as a windowless ingest under that grant is, `writes_only_unappliable` for the pair, writes nothing and drops the window" }
check! { WINDOW_OTHER_PRINCIPAL = a_window_is_unknown_to_another_principal, "135: a window is its principal's: another that names it is refused `ingest_window_unknown`, and may hold one of the same name beside it" }
check! { WINDOW_REOPENED = a_window_held_when_its_lake_is_reopened_is_unknown, "135: a lake opened again holds no window, so its next call is refused `ingest_window_unknown` and nothing staged before is written", reopens }

/// `opts` in a call that does `end` with the window `w`.
fn at(end: WindowEnd, opts: IngestOpts) -> IngestOpts {
    let id = WindowId("w".into());
    IngestOpts {
        window: Some(IngestWindow { id, end }),
        ..opts
    }
}

/// `docs` staged by calls that do `end` under `opts`, answered nothing.
async fn staged(l: &Lake, end: WindowEnd, opts: &IngestOpts, docs: Vec<SourceRecord>) -> Held {
    let w = fed(l, &l.own, at(end, opts.clone()), docs).await;
    ensure!(
        matches!(&w, Ok(w) if w.is_empty()),
        "{end:?} answers nothing: {w:?}"
    );
    Ok(())
}

/// Fail unless the owner's call is refused `case` and writes nothing.
async fn refuses(
    (store, l): (&Store, &Lake),
    opts: IngestOpts,
    docs: Vec<SourceRecord>,
    case: Case,
) -> Held {
    let before = store.head().await.must("the head")?;
    let said = fed(l, &l.own, opts, docs).await;
    let e = refused_unmoved(store.as_ref(), before, "a window's call", said).await?;
    ensure!(
        e.unwrapped().case().map(|s| &s.case) == Some(&case),
        "refused {case:?}: {e:?}"
    );
    Ok(())
}

/// Fail unless the owner holds no window `w`.
async fn gone(store: &Store, l: &Lake) -> Held {
    let commit = at(Commit, IngestOpts::default());
    refuses((store, l), commit, vec![], Case::IngestWindowUnknown).await
}

/// The owner's call that does `end` with a source of `docs` that then
/// faults: the fault it answers.
async fn faulted(l: &Lake, end: WindowEnd, docs: Vec<SourceRecord>) -> lakelands_api::Result<()> {
    let lake = "faulty".into();
    let fault = lakelands_api::Error::unavailable(lakelands_api::error::Situation::Busy { lake });
    let source = crate::fixture::faulting(docs, fault);
    let opts = at(end, IngestOpts::default());
    let mut commits = l
        .cat
        .ingest_with(&l.own, &"wire".into(), opts, source)
        .await?;
    while let Some(window) = std::future::poll_fn(|cx| commits.as_mut().poll_next(cx)).await {
        window?;
    }
    Ok(())
}

async fn a_source_that_faults_in_a_held_window_abandons_it_and_writes_nothing(
    store: Store,
) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    let before = store.head().await.must("the head")?;
    let two = || vec![doc("a", "1", None), doc("b", "1", None)];
    let said = faulted(&l, Open, two()).await;
    ensure!(said.is_err(), "the open ends with the fault: {said:?}");
    gone(&store, &l).await?;
    staged(&l, Open, &opts, vec![doc("c", "1", None)]).await?;
    let said = faulted(&l, Hold, two()).await;
    ensure!(said.is_err(), "the hold ends with the fault: {said:?}");
    gone(&store, &l).await?;
    head_unmoved(store.as_ref(), before, "the faults").await?;
    let found = l.all_found("doc", Find::default()).await?;
    ensure!(found.is_empty(), "nothing is found: {found:?}");
    Ok(())
}

async fn a_held_window_lands_at_one_position_on_its_commit(store: Store) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    let one = vec![doc("b", "1", None)];
    fed(&l, &l.own, opts.clone(), one.clone()).await.must("b")?;
    staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
    staged(&l, Hold, &opts, one).await?;
    let last = vec![doc("a", "2", Some(1)), doc("c", "1", Some(0))];
    let w = fed(&l, &l.own, at(Commit, opts), last).await.must("all")?;
    ensure!(
        w.len() == 1 && committed(&w) == (3, 1) && held(&w) == [1],
        "four records of three calls in one window, the second held: {w:?}"
    );
    windows_reach_head(store.as_ref(), &w, "the commit").await?;
    ensure!(
        l.read("doc", "a").await?.version.0 == 2 && l.read("doc", "c").await?.version.0 == 1,
        "the records are judged in the order staged"
    );
    gone(&store, &l).await
}

async fn a_held_window_is_read_by_nobody_before_its_commit(store: Store) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    let before = store.head().await.must("the head")?;
    staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
    staged(&l, Hold, &opts, vec![doc("b", "1", None)]).await?;
    head_unmoved(store.as_ref(), before, "staging").await?;
    let found = l.all_found("doc", Find::default()).await?;
    ensure!(found.is_empty(), "nothing staged is found: {found:?}");
    let w = fed(&l, &l.own, at(Commit, opts), vec![]).await.must("it")?;
    let found = l.all_found("doc", Find::default()).await?;
    ensure!(
        committed(&w) == (2, 0) && found.len() == 2,
        "both are found after the commit: {w:?}, {found:?}"
    );
    Ok(())
}

async fn a_refusal_at_a_windows_commit_writes_none_of_it_and_names_its_index_across_calls(
    store: Store,
) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    let before = store.head().await.must("the head")?;
    staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
    staged(
        &l,
        Hold,
        &opts,
        vec![doc("b", "1", None), broken("c", None)],
    )
    .await?;
    let last = vec![doc("d", "1", None)];
    let said = fed(&l, &l.own, at(Commit, opts.clone()), last).await;
    let e = refused_unmoved(store.as_ref(), before, "the commit", said).await?;
    ensure!(
        refusal(&e).0 == Some((2, 0, "c".into())),
        "the third record of the window is named, from 0: {e:?}"
    );
    gone(&store, &l).await
}

async fn a_conflict_at_commit_refuses_a_quarantining_window_whole(store: Store) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), refusing(None, true));
    declared(&l).await?;
    let before = store.head().await.must("the head")?;
    staged(
        &l,
        Open,
        &opts,
        vec![doc("a", "1", None), broken("b", None)],
    )
    .await?;
    staged(&l, Hold, &opts, vec![doc("c", "1", Some(3))]).await?;
    let said = fed(&l, &l.own, at(Commit, opts.clone()), vec![]).await;
    let e = refused_unmoved(store.as_ref(), before, "the commit", said).await?;
    ensure!(conflicts(&e, (2, 0, "c"), 3, 0), "the conflict: {e:?}");
    staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
    let last = vec![broken("b", None), doc("c", "1", Some(0))];
    let w = fed(&l, &l.own, at(Commit, opts), last).await.must("it")?;
    ensure!(
        w.len() == 1 && w[0].records == 2 && w[0].quarantined == [1],
        "one window, its refusal quarantined by its index across the calls: {w:?}"
    );
    Ok(())
}

async fn an_abandoned_window_writes_nothing_and_abandoning_again_answers_empty(
    store: Store,
) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    let before = store.head().await.must("the head")?;
    let one = || vec![doc("a", "1", None)];
    staged(&l, Open, &opts, one()).await?;
    staged(&l, Abandon, &opts, vec![]).await?;
    staged(&l, Abandon, &opts, vec![]).await?;
    head_unmoved(store.as_ref(), before, "abandoning").await?;
    gone(&store, &l).await?;
    let unfit = IngestOpts {
        commit_window: Some(1),
        ..opts.clone()
    };
    staged(&l, Abandon, &unfit, vec![]).await?;
    let out_of_range = IngestOpts {
        commit_window: Some(0),
        ..opts.clone()
    };
    staged(&l, Abandon, &out_of_range, vec![]).await?;
    staged(&l, Open, &opts, one()).await?;
    let option = "records".into();
    let case = Case::IngestWindowMismatch { option };
    refuses((&store, &l), at(Abandon, opts), one(), case).await?;
    gone(&store, &l).await
}

async fn a_call_naming_a_window_never_opened_is_refused_unknown(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let hold = at(Hold, IngestOpts::default());
    let one = vec![doc("a", "1", None)];
    refuses((&store, &l), hold, one, Case::IngestWindowUnknown).await?;
    gone(&store, &l).await
}

async fn opening_a_held_window_again_is_refused_and_keeps_it(store: Store) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
    let (again, two) = (at(Open, opts.clone()), vec![doc("b", "1", None)]);
    refuses((&store, &l), again, two, Case::IngestWindowOpen).await?;
    let w = fed(&l, &l.own, at(Commit, opts), vec![]).await.must("it")?;
    ensure!(
        committed(&w) == (1, 0) && l.read("doc", "a").await?.version.0 == 1,
        "the first call's record alone lands: {w:?}"
    );
    Ok(())
}

async fn a_call_whose_options_differ_from_its_windows_opening_is_refused_and_drops_it(
    store: Store,
) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    for (option, set) in [
        ("delivery", json!("batch")),
        ("sealed_apart", json!(true)),
        ("quarantine_refused", json!(true)),
        ("whole_records", json!(true)),
        ("all_or_nothing", json!(true)),
        ("conflicts_refuse_whole", json!(true)),
        ("defer_computed_fields", json!(true)),
        ("commit_window", json!(2)),
        ("run", json!("run")),
    ] {
        staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
        let other = serde_json::from_value(json!({option: set})).doing(option)?;
        let case = Case::IngestWindowMismatch {
            option: option.into(),
        };
        refuses((&store, &l), at(Hold, other), vec![], case).await?;
        gone(&store, &l).await?;
    }
    staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
    let (src, commit) = ("else".into(), at(Commit, opts));
    let said = ingest_all_with(l.cat.as_ref(), &l.own, &src, commit, vec![]).await;
    let option = "source".into();
    ensure!(
        matches!(&said, Err(e) if e.unwrapped().case().map(|s| &s.case)
            == Some(&Case::IngestWindowMismatch { option })),
        "another source is named: {said:?}"
    );
    gone(&store, &l).await
}

async fn a_window_past_the_lakes_held_records_is_refused_and_dropped(
    store: Store,
    given: Given,
) -> Held {
    let opts = IngestOpts::default();
    let docs = |n: u64| (0..n).map(|i| doc(&format!("k{i}"), "1", None)).collect();
    declared(&Lake::of(store.as_ref())).await?;
    let low = |held_window_records| Limits {
        held_window_records,
        ..limits()
    };
    let store = (given.relimit)(store, Seams::default(), low(4))
        .await
        .map_err(|e| Failure::new(format!("a lake that holds 4: {e}")))?;
    let l = Lake::of(store.as_ref());
    let over = Case::IngestWindowOver { max: 4 };
    refuses((&store, &l), at(Open, opts.clone()), docs(5), over.clone()).await?;
    let mut beside = at(Open, opts.clone());
    beside.window.as_mut().expect("a window").id = WindowId("beside".into());
    let open = fed(&l, &l.own, beside.clone(), docs(2)).await;
    ensure!(open.is_ok(), "two are held: {open:?}");
    staged(&l, Open, &opts, docs(2)).await?;
    refuses((&store, &l), at(Hold, opts.clone()), docs(1), over).await?;
    gone(&store, &l).await?;
    beside.window.as_mut().expect("a window").end = Commit;
    let w = fed(&l, &l.own, beside, vec![]).await.must("the other")?;
    ensure!(committed(&w) == (2, 0), "the other window is kept: {w:?}");
    let store = (given.relimit)(store, Seams::default(), low(0))
        .await
        .map_err(|e| Failure::new(format!("a lake that holds none: {e}")))?;
    let l = Lake::of(store.as_ref());
    let over = Case::IngestWindowOver { max: 0 };
    refuses((&store, &l), at(Open, opts), vec![], over).await
}

async fn empty_windows_fill_the_lakes_held_records(store: Store, given: Given) -> Held {
    declared(&Lake::of(store.as_ref())).await?;
    let low = Limits {
        held_window_records: 2,
        ..limits()
    };
    let store = (given.relimit)(store, Seams::default(), low)
        .await
        .map_err(|e| Failure::new(format!("a lake that holds 2: {e}")))?;
    let l = Lake::of(store.as_ref());
    let named = |name: &str, end| {
        let mut o = at(end, IngestOpts::default());
        o.window.as_mut().expect("a window").id = WindowId(name.into());
        o
    };
    for name in ["w", "beside"] {
        let w = fed(&l, &l.own, named(name, Open), vec![])
            .await
            .must(name)?;
        ensure!(w.is_empty(), "{name} opens: {w:?}");
    }
    let over = Case::IngestWindowOver { max: 2 };
    let said = over.to_string();
    ensure!(
        said.contains("for each open window"),
        "an empty open: {said}"
    );
    refuses((&store, &l), named("third", Open), vec![], over).await?;
    let unknown = Case::IngestWindowUnknown;
    refuses((&store, &l), named("third", Commit), vec![], unknown).await?;
    let w = fed(&l, &l.own, named("w", Abandon), vec![])
        .await
        .must("w")?;
    ensure!(w.is_empty(), "abandoned: {w:?}");
    let open = fed(&l, &l.own, named("third", Open), vec![]).await;
    ensure!(open.is_ok(), "an abandon frees its unit: {open:?}");
    Ok(())
}

async fn a_caller_that_may_not_ingest_opens_no_window(store: Store) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    let before = store.head().await.must("the head")?;
    let kind = PrincipalKind::Human;
    let none = principal(store.as_ref(), kind, "none", Grants::default());
    let open = fed(&l, &none, at(Open, opts.clone()), vec![doc("a", "1", None)]).await;
    let e = refused_unmoved(store.as_ref(), before, "the open", open).await?;
    super::only::not_granted("the open", Err::<(), _>(e.unwrapped().clone()))?;
    let granted = principal(store.as_ref(), kind, "none", l.own.grants.clone());
    let said = fed(&l, &granted, at(Commit, opts), vec![]).await;
    let e = refused_unmoved(store.as_ref(), before, "its commit", said).await?;
    ensure!(
        e.unwrapped().case().map(|s| &s.case) == Some(&Case::IngestWindowUnknown),
        "the refused open holds nothing: {e:?}"
    );
    Ok(())
}

async fn a_call_whose_caller_may_no_longer_ingest_drops_its_window(store: Store) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    let mut taken = l.own.clone();
    taken.grants.ingest = false;
    for end in [Hold, Commit] {
        staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
        let before = store.head().await.must("the head")?;
        let said = fed(&l, &taken, at(end, opts.clone()), vec![]).await;
        let e = refused_unmoved(store.as_ref(), before, "without the right", said).await?;
        super::only::not_granted("its call", Err::<(), _>(e.unwrapped().clone()))?;
        gone(&store, &l).await?;
    }
    staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
    let lake = Lake {
        cat: l.cat.clone(),
        own: taken,
    };
    staged(&lake, Abandon, &opts, vec![]).await?;
    gone(&store, &l).await
}

async fn a_record_of_a_type_its_caller_may_write_none_of_drops_its_window(store: Store) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    // Each grant, refused at a stage as a windowless ingest under it is: a
    // pair on a field `doc` lacks, a `none` for `doc` or the lake's default.
    let grants = [
        (json!({"doc": {"writes_only": {"n": "1"}}}), Access::Write),
        (json!({"doc": {"default": "none"}}), Access::Write),
        (json!({}), Access::None),
    ];
    for (types, default) in grants {
        let mut none = l.own.clone();
        let types = serde_json::from_value(types).map_err(|e| Failure::new(e.to_string()))?;
        (none.grants.types, none.grants.default) = (types, default);
        let before = store.head().await.must("the head")?;
        let said = fed(&l, &none, opts.clone(), vec![doc("b", "1", None)]).await;
        let what = format!("an ingest of a type {:?} writes none of", none.grants);
        let refused = refused_unmoved(store.as_ref(), before, &what, said).await?;
        let refused = refused.unwrapped().clone();
        let mut paired = none.grants.types.values();
        let paired = paired.any(|t| !t.writes_only.is_empty());
        let unapplied = Case::WritesOnlyUnappliable { ty: "doc".into() };
        let case = refused.case().map(|s| &s.case);
        ensure!((case == Some(&unapplied)) == paired, "{what}: {refused:?}");
        for end in [Open, Hold] {
            if end == Hold {
                staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
            }
            let before = store.head().await.must("the head")?;
            let said = fed(&l, &none, at(end, opts.clone()), vec![doc("b", "1", None)]).await;
            let what = format!("{end:?} of a type {:?} writes none of", none.grants);
            let e = refused_unmoved(store.as_ref(), before, &what, said).await?;
            ensure!(e.unwrapped() == &refused, "{what}: {refused:?}? {e:?}");
            gone(&store, &l).await?;
        }
    }
    Ok(())
}

async fn a_window_is_unknown_to_another_principal(store: Store) -> Held {
    let (l, opts) = (Lake::of(store.as_ref()), IngestOpts::default());
    declared(&l).await?;
    let grants = l.own.grants.clone();
    let cat = l.cat.clone();
    let own = principal(store.as_ref(), l.own.kind, "other", grants);
    let other = Lake { cat, own };
    staged(&l, Open, &opts, vec![doc("a", "1", None)]).await?;
    gone(&store, &other).await?;
    staged(&other, Open, &opts, vec![doc("b", "1", None)]).await?;
    for l in [&l, &other] {
        let w = fed(l, &l.own, at(Commit, opts.clone()), vec![]).await;
        ensure!(
            matches!(&w, Ok(w) if committed(w) == (1, 0)),
            "each commits its own record: {w:?}"
        );
    }
    Ok(())
}

async fn a_window_held_when_its_lake_is_reopened_is_unknown(store: Store, reopen: Reopen) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let one = vec![doc("a", "1", None)];
    staged(&l, Open, &IngestOpts::default(), one).await?;
    let store = reopen(store, Seams::default())
        .await
        .doing("opening the lake again")?;
    let l = Lake::of(store.as_ref());
    gone(&store, &l).await?;
    let found = l.all_found("doc", Find::default()).await?;
    ensure!(found.is_empty(), "nothing staged is written: {found:?}");
    Ok(())
}
