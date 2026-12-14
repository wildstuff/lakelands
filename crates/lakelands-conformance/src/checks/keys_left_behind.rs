//! A host's act that a source's keys were left behind
//! (`docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`):
//! a lake opened with a key store that does not give a version its log
//! sealed under fails closed until the host says, in the log, that the
//! version was left behind; then its values read as no value, not as
//! erased, and the source seals on under a new version.

use crate::Leaving;
use crate::checks::erasable::{Keys, again, first, person, read, with};
use crate::checks::quarantine::fed;
use crate::fixture::source_record;
use crate::prelude::*;
use lakelands_api::IngestOpts;

check!(
    KEYS_LEFT_BEHIND = a_sources_keys_left_behind_read_as_no_value_and_it_seals_on,
    "129: a lake whose key store does not give the version `crm` sealed under refuses `crm`'s next ingest as unavailable naming it; the act, made by an agent or by the store itself, is refused as invalid; made where every key is given, or naming a source that sealed nothing, it is refused as invalid; none of these, nor a preflight, which lists the version, takes the lease or appends anything, and after the preflight `crm`'s ingest is still refused; the act lists it and appends, after its open's `lease_taken`, one `keys_left_behind` naming the source, the version, the key apart of `r`'s delivery and the human who made it; opened again, `p1` and `r` hold no `name`, its provenance saying left behind and not erased, while its other fields read; `crm`'s next ingest seals under a new version the key store made and reads back, and a later window of `r`'s delivery under a new key apart; a rebuild answers the same, and so does an import of its export with that key store; and the act made again lists nothing and is refused",
    given
);

async fn a_sources_keys_left_behind_read_as_no_value_and_it_seals_on(
    store: Store,
    given: Given,
) -> Held {
    let reopen = &given.reopen;
    let (keys, store) = reopen_with_keys(reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let Some(location) = given.location.clone() else {
        return Err(Failure::new("the harness names no location of the lake"));
    };
    let ada = source_record(
        "person",
        "p1",
        json!({"id": "p1", "name": "Ada", "city": "Oslo"}),
    );
    l.ingest("crm", vec![ada]).await.must("ingesting p1")?;
    let k = first(&keys, store.as_ref(), "crm")?;
    let rae = source_record("person", "r", json!({"id": "r", "name": "Rae"}));
    let own = || IngestOpts {
        delivery: Some("own".into()),
        sealed_apart: true,
        ..IngestOpts::default()
    };
    (fed(&l, &l.own, "crm", own(), vec![rae]).await).must("ingesting r apart")?;
    let a = keys.apart(store.lake(), &"crm".into());
    ensure!(
        a.len() == 1,
        "r's delivery sealed apart under one key; the key store holds {a:?}"
    );
    let human = principal(
        store.as_ref(),
        PrincipalKind::Human,
        "ops",
        Grants::default(),
    );
    let agent = principal(
        store.as_ref(),
        PrincipalKind::Agent,
        "a1",
        Grants::default(),
    );
    let system = principal(
        store.as_ref(),
        PrincipalKind::System,
        "lakelands",
        Grants::default(),
    );
    let leave = |seams: Seams, source: Option<&str>, by: &Principal, preflight: bool| {
        let ask = Leaving {
            source: source.map(SourceId::from),
            by: by.clone(),
            preflight,
        };
        (given.leave)(location.clone(), seams, ask)
    };
    // Every key given: nothing is left behind.
    store.close().await.must("closing the lake")?;
    let given_all = leave(with(&keys), None, &human, false).await;
    if let Err(Error::Unbound { .. }) = &given_all {
        return Ok(());
    }
    ensure!(
        matches!(
            invalid_case(&given_all),
            Some(Case::NothingLeftBehind { source: None })
        ),
        "the act where the key store gives every key must be refused as nothing left behind; it answered {given_all:?}"
    );
    // Copied without its keys: the lost key fails closed.
    let other = Arc::new(Keys::default());
    let store = again(
        reopen,
        store,
        with(&other),
        "with a key store that lost crm's key",
    )
    .await?;
    let before = store.head().await.must("reading the head")?;
    let l = Lake::of(store.as_ref());
    let bob = source_record("person", "p2", json!({"id": "p2", "name": "Bob"}));
    let refused = l.ingest("crm", vec![bob.clone()]).await;
    let named = |s: &Situation| matches!(s, Situation::KeyMissing { source, key } if source == "crm" && key == &k);
    ensure!(
        matches!(&refused, Err(Error::Unavailable { situation }) if named(situation)),
        "an ingest of `crm` with a key store that lost `{k}`, before the act, must answer unavailable naming them; it answered {refused:?}"
    );
    drop(l);
    store.close().await.must("closing the lake")?;
    let by_agent = leave(with(&other), Some("crm"), &agent, false).await;
    ensure!(
        matches!(invalid_case(&by_agent), Some(Case::LeftBehindBy { .. })),
        "the act made by an agent must be refused as invalid; it answered {by_agent:?}"
    );
    let by_system = leave(with(&other), Some("crm"), &system, false).await;
    ensure!(
        matches!(invalid_case(&by_system), Some(Case::LeftBehindBy { .. })),
        "the act made by the store itself must be refused as invalid; it answered {by_system:?}"
    );
    let erp = leave(with(&other), Some("erp"), &human, false).await;
    ensure!(
        matches!(invalid_case(&erp), Some(Case::SealedNothing { source }) if source == "erp"),
        "the act naming `erp`, which sealed nothing, must be refused as invalid; it answered {erp:?}"
    );
    let want = vec![(SourceId::from("crm"), vec![k.clone()], a.clone())];
    let preflight = leave(with(&other), Some("crm"), &human, true).await;
    let preflight = preflight.must("the act's preflight")?;
    ensure!(
        preflight == want,
        "the preflight lists `crm`'s version `{k}` and key apart: {want:?}; it listed {preflight:?}"
    );
    // The preflight leaves nothing behind: `crm` still fails closed.
    let store = again(reopen, store, with(&other), "after the preflight").await?;
    let l = Lake::of(store.as_ref());
    let still = l.ingest("crm", vec![bob.clone()]).await;
    ensure!(
        matches!(&still, Err(Error::Unavailable { situation }) if named(situation)),
        "an ingest of `crm` after the preflight must still answer unavailable naming `crm` and `{k}`: a preflight leaves no key behind; it answered {still:?}"
    );
    drop(l);
    store.close().await.must("closing the lake")?;
    let made = leave(with(&other), None, &human, false)
        .await
        .must("the act")?;
    ensure!(made == want, "the act lists {want:?}; it listed {made:?}");
    let store = again(reopen, store, with(&other), "after the act").await?;
    let events = events_after(store.as_ref(), before).await?;
    let lease = |e: &&Event| !matches!(e.body, EventBody::LeaseTaken { .. });
    let bodies: Vec<_> = events.iter().filter(lease).map(|e| &e.body).collect();
    let leases = events.len() - bodies.len();
    ensure!(
        leases == 3,
        "only the open after the preflight, the act's open and the open after it take the lease, the refusals and the preflight none; {leases} `lease_taken` follow {before:?}"
    );
    ensure!(
        matches!(bodies.as_slice(), [EventBody::KeysLeftBehind { source, keys, apart, by }]
            if source == "crm" && keys == std::slice::from_ref(&k) && apart == &a && by == &human.writer()),
        "beside the leases, the act appends one `keys_left_behind` naming `crm`, `{k}`, {a:?} and {}; the log holds after {before:?}: {bodies:?}",
        human.writer()
    );
    let l = Lake::of(store.as_ref());
    let gone = |r: &Record| {
        let meta = r.meta.get("name");
        !r.fields.contains_key("name") && meta.is_some_and(|m| m.left_behind && !m.erased)
    };
    let left = |r: &Record| gone(r) && r.fields.get("city") == Some(&json!("Oslo"));
    let (p1, r) = (l.read("person", "p1").await?, l.read("person", "r").await?);
    ensure!(
        left(&p1) && gone(&r),
        "after the act `p1` and `r` hold no `name`, its provenance left behind and not erased, and `p1` reads `city` Oslo; they read {p1:?} and {r:?}"
    );
    l.ingest("crm", vec![bob])
        .await
        .must("ingesting p2 after the act")?;
    let made = other
        .ids(store.lake(), &"crm".into())
        .must("listing crm's keys")?;
    let name = read(&l, "p2", "name").await?;
    let sealed: Vec<_> = (events_after(
        store.as_ref(),
        events.last().map(|e| e.position).unwrap_or(before),
    )
    .await?)
        .into_iter()
        .filter(|e| matches!(e.body, EventBody::RecordIngested { .. }))
        .map(|e| e.sealed.map(|s| s.key))
        .collect();
    ensure!(
        made.len() == 1
            && !made.contains(&k)
            && sealed == [Some(made[0].clone())]
            && name == json!("Bob"),
        "`crm`'s next ingest seals under a new version the key store made and reads `name` Bob; the key store holds {made:?}, the ingest sealed under {sealed:?} and `p2` reads {name}"
    );
    let sue = source_record("person", "s", json!({"id": "s", "name": "Sue"}));
    (fed(&l, &l.own, "crm", own(), vec![sue]).await).must("ingesting s apart after the act")?;
    let (apart, name) = (
        other.apart(store.lake(), &"crm".into()),
        read(&l, "s", "name").await?,
    );
    ensure!(
        apart.len() == 1 && !a.contains(&apart[0]) && name == json!("Sue"),
        "a later window of `r`'s delivery seals apart under a new key and reads `name` Sue; the key store holds {apart:?} beside {a:?} and `s` reads {name}"
    );
    store.rebuild().await.must("rebuilding after the act")?;
    let l = Lake::of(store.as_ref());
    let (p1, name) = (l.read("person", "p1").await?, read(&l, "p2", "name").await?);
    let r = l.read("person", "r").await?;
    ensure!(
        left(&p1) && gone(&r) && name == json!("Bob"),
        "rebuilt, `p1` and `r` read as left behind and `p2` reads Bob; they read {p1:?}, {r:?} and {name}"
    );
    let dir = given.scratch.join("left");
    let _ = std::fs::remove_dir_all(&dir);
    (lakelands_core::export::write(store.as_ref(), &dir).await).must("exporting after the act")?;
    let imported = (given.import_through)(
        dir,
        store.lake().clone(),
        None,
        with(&other),
        Default::default(),
    );
    let imported = imported
        .await
        .doing("importing after the act, the key not given")?;
    let i = Lake::of(imported.store.as_ref());
    let (p1, r) = (i.read("person", "p1").await?, i.read("person", "r").await?);
    ensure!(
        left(&p1) && gone(&r),
        "imported with the key store that gives neither `{k}` nor {a:?}, `p1` and `r` read as left behind; they read {p1:?} and {r:?}"
    );
    drop(l);
    store.close().await.must("closing the lake")?;
    let again_made = leave(with(&other), Some("crm"), &human, false).await;
    ensure!(
        matches!(
            invalid_case(&again_made),
            Some(Case::NothingLeftBehind { .. })
        ),
        "the act made again lists nothing and is refused as invalid; it answered {again_made:?}"
    );
    Ok(())
}

check!(
    KEYS_LEFT_BEHIND_TWO = an_act_on_one_source_is_refused_while_anothers_keys_are_missing_too,
    "129: with `crm` and `erp` sealed and a key store that gives neither's key, the act without a key store is refused as unbound; the act on `crm`, and its preflight, is refused as invalid naming `erp`, whose keys are missing too and which the rebuild after it reads, and appends nothing; the act on `web`, whose key is given, lists nothing and is refused as such; the act on the lake lists both and appends one `keys_left_behind` each; opened again, `p1` and `p2` hold no `name`, its provenance left behind; and rebuilt with the key store that gives both keys back, they read Ada and Bob again",
    given
);

async fn an_act_on_one_source_is_refused_while_anothers_keys_are_missing_too(
    store: Store,
    given: Given,
) -> Held {
    let reopen = &given.reopen;
    let (keys, store) = reopen_with_keys(reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let Some(location) = given.location.clone() else {
        return Err(Failure::new("the harness names no location of the lake"));
    };
    let ada = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    l.ingest("crm", vec![ada]).await.must("ingesting p1")?;
    let bob = source_record("person", "p2", json!({"id": "p2", "name": "Bob"}));
    l.ingest("erp", vec![bob]).await.must("ingesting p2")?;
    let cy = source_record("person", "p3", json!({"id": "p3", "name": "Cy"}));
    l.ingest("web", vec![cy]).await.must("ingesting p3")?;
    let lake = store.lake().clone();
    let (k, e) = (
        first(&keys, store.as_ref(), "crm")?,
        first(&keys, store.as_ref(), "erp")?,
    );
    let human = principal(
        store.as_ref(),
        PrincipalKind::Human,
        "ops",
        Grants::default(),
    );
    let before = store.head().await.must("reading the head")?;
    drop(l);
    store.close().await.must("closing the lake")?;
    let leave = |seams: Seams, source: Option<&str>, preflight: bool| {
        let ask = Leaving {
            source: source.map(SourceId::from),
            by: human.clone(),
            preflight,
        };
        (given.leave)(location.clone(), seams, ask)
    };
    // A backup that gives `web`'s key and neither `crm`'s nor `erp`'s.
    let other = Arc::new(keys.backup());
    other.give((&lake, &SourceId::from("crm")), &k, None);
    other.give((&lake, &SourceId::from("erp")), &e, None);
    let unbound = leave(
        Seams {
            keys: None,
            ..with(&other)
        },
        Some("crm"),
        false,
    )
    .await;
    match &unbound {
        Err(Error::Unbound { seam }) if matches!(**seam, Seam::Operation { .. }) => return Ok(()),
        Err(Error::Unbound { seam }) if matches!(**seam, Seam::KeyStore) => {}
        _ => {
            return Err(Failure::new(format!(
                "the act without a key store must be refused as unbound naming it; it answered {unbound:?}"
            )));
        }
    }
    for preflight in [true, false] {
        let crm = leave(with(&other), Some("crm"), preflight).await;
        let too = |c: Option<&Case>| matches!(c, Some(Case::LeftBehindToo { source, also }) if source == "crm" && also == "erp");
        ensure!(
            too(invalid_case(&crm)),
            "the act on `crm` (preflight: {preflight}), `erp`'s keys missing too, must be refused as invalid naming `erp`; it answered {crm:?}"
        );
    }
    for preflight in [true, false] {
        let web = leave(with(&other), Some("web"), preflight).await;
        let nothing = |c: Option<&Case>| matches!(c, Some(Case::NothingLeftBehind { source: Some(s) }) if s == "web");
        ensure!(
            nothing(invalid_case(&web)),
            "the act on `web` (preflight: {preflight}), whose keys are all given while `crm`'s and `erp`'s are missing, must be refused as invalid for listing nothing; it answered {web:?}"
        );
    }
    let made = leave(with(&other), None, false)
        .await
        .must("the act on the lake")?;
    let want = vec![
        (SourceId::from("crm"), vec![k.clone()], vec![]),
        (SourceId::from("erp"), vec![e.clone()], vec![]),
    ];
    ensure!(
        made == want,
        "the act on the lake lists {want:?}; it listed {made:?}"
    );
    let store = again(reopen, store, with(&other), "after the act").await?;
    let events = events_after(store.as_ref(), before).await?;
    let said: Vec<_> = (events.iter())
        .filter_map(|e| match &e.body {
            EventBody::KeysLeftBehind { source, .. } => Some(source.clone()),
            EventBody::LeaseTaken { .. } => None,
            other => Some(SourceId::from(format!("{other:?}"))),
        })
        .collect();
    ensure!(
        said == [SourceId::from("crm"), SourceId::from("erp")],
        "beside the leases, the refusals append nothing and the act one `keys_left_behind` for `crm` and one for `erp`; the log holds after {before:?}: {said:?}"
    );
    let l = Lake::of(store.as_ref());
    let gone = |r: &Record| {
        let meta = r.meta.get("name");
        !r.fields.contains_key("name") && meta.is_some_and(|m| m.left_behind && !m.erased)
    };
    let (p1, p2) = (l.read("person", "p1").await?, l.read("person", "p2").await?);
    ensure!(
        gone(&p1) && gone(&p2),
        "after the act `p1` and `p2` hold no `name`, its provenance left behind; they read {p1:?} and {p2:?}"
    );
    drop(l);
    let store = again(reopen, store, with(&keys), "with the keys given back").await?;
    store
        .rebuild()
        .await
        .must("rebuilding with the keys given back")?;
    let l = Lake::of(store.as_ref());
    let (ada, bob) = (read(&l, "p1", "name").await?, read(&l, "p2", "name").await?);
    ensure!(
        ada == json!("Ada") && bob == json!("Bob"),
        "rebuilt with the key store that gives the keys back, `p1` reads Ada and `p2` Bob again; they read {ada} and {bob}"
    );
    Ok(())
}

check!(
    KEYS_LEFT_BEHIND_IMPORT = an_import_that_says_the_keys_were_left_behind_appends_one_block,
    "129: an export of a lake where `crm` sealed `p1` under a version and `r` apart, and `erp` sealed `p2`, imported with a key store that gives none of their keys: without the option it is refused unavailable naming a missing key, and with the option said by an agent or by the store itself refused as invalid; said by a human it succeeds and appends, after the export's head, one `lease_taken` whose fence is above every fence in the export, held by the import, then one `keys_left_behind` for `crm` naming its version and key apart and one for `erp`, each naming the human, so the head is the export's plus three; `p1`, `r` and `p2` hold no `name`, its provenance left behind; opened for writing, `crm` seals on and reads back; restored through `crm`'s last ingest, the block follows that position and names `crm` alone; and with the option and every key given, it appends nothing",
    given
);

async fn an_import_that_says_the_keys_were_left_behind_appends_one_block(
    store: Store,
    given: Given,
) -> Held {
    let reopen = &given.reopen;
    let (keys, store) = reopen_with_keys(reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let ada = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    l.ingest("crm", vec![ada]).await.must("ingesting p1")?;
    let rae = source_record("person", "r", json!({"id": "r", "name": "Rae"}));
    let own = IngestOpts {
        delivery: Some("own".into()),
        sealed_apart: true,
        ..IngestOpts::default()
    };
    (fed(&l, &l.own, "crm", own, vec![rae]).await).must("ingesting r apart")?;
    let crm_last = store.head().await.must("reading the head")?;
    let bob = source_record("person", "p2", json!({"id": "p2", "name": "Bob"}));
    l.ingest("erp", vec![bob]).await.must("ingesting p2")?;
    let (k, e) = (
        first(&keys, store.as_ref(), "crm")?,
        first(&keys, store.as_ref(), "erp")?,
    );
    let a = keys.apart(store.lake(), &"crm".into());
    let human = principal(
        store.as_ref(),
        PrincipalKind::Human,
        "ops",
        Grants::default(),
    );
    let agent = principal(
        store.as_ref(),
        PrincipalKind::Agent,
        "a1",
        Grants::default(),
    );
    let system = principal(
        store.as_ref(),
        PrincipalKind::System,
        "lakelands",
        Grants::default(),
    );
    let head = store.head().await.must("reading the head")?;
    let fence = (events_after(store.as_ref(), Position(0)).await?.iter())
        .map(|e| e.fence)
        .max()
        .unwrap_or(0);
    let dir = given.scratch.join("left-import");
    let _ = std::fs::remove_dir_all(&dir);
    (lakelands_core::export::write(store.as_ref(), &dir).await).must("exporting")?;
    drop(l);
    let lake = store.lake().clone();
    let other = Arc::new(Keys::default());
    let import = |seams: Seams, through: Option<Position>, by: Option<&Principal>| {
        let options = crate::Importing {
            through,
            by: by.cloned(),
        };
        (given.import_through)(dir.clone(), lake.clone(), None, seams, options)
    };
    let refused = import(with(&other), None, None).await.map(|_| ());
    let missing = |s: &Situation| matches!(s, Situation::KeyMissing { source, .. } if source == "crm" || source == "erp");
    match &refused {
        Err(Error::Unbound { .. }) => return Ok(()),
        Err(Error::Unavailable { situation }) if missing(situation) => {}
        _ => {
            return Err(Failure::new(format!(
                "the import without the option, the keys not given, must be refused unavailable naming a missing key; it answered {refused:?}"
            )));
        }
    }
    let by_agent = import(with(&other), None, Some(&agent)).await.map(|_| ());
    ensure!(
        matches!(invalid_case(&by_agent), Some(Case::LeftBehindBy { .. })),
        "the import with the option said by an agent must be refused as invalid; it answered {by_agent:?}"
    );
    let by_system = import(with(&other), None, Some(&system)).await.map(|_| ());
    ensure!(
        matches!(invalid_case(&by_system), Some(Case::LeftBehindBy { .. })),
        "the import with the option said by the store itself must be refused as invalid; it answered {by_system:?}"
    );
    let imported = (import(with(&other), None, Some(&human)).await)
        .doing("importing with the option, the keys not given")?;
    let events = events_after(imported.store.as_ref(), head).await?;
    let block = |events: &[Event]| -> Vec<(
        SourceId,
        Vec<lakelands_api::id::KeyId>,
        Vec<lakelands_api::id::KeyId>,
    )> {
        (events.iter().skip(1))
            .filter_map(|e| match &e.body {
                EventBody::KeysLeftBehind {
                    source,
                    keys,
                    apart,
                    by,
                } if by == &human.writer() && e.fence == events[0].fence => {
                    Some((source.clone(), keys.clone(), apart.clone()))
                }
                _ => None,
            })
            .collect()
    };
    // The import runs in this process, and its lease names it.
    let importer = format!("lakelands import {}", std::process::id());
    let leased = |events: &[Event]| {
        matches!(events.first(), Some(Event { body: EventBody::LeaseTaken { fence: f, holder }, fence: g, .. })
            if *f > fence && g == f && *holder == importer)
    };
    let want = vec![
        (SourceId::from("crm"), vec![k.clone()], a.clone()),
        (SourceId::from("erp"), vec![e.clone()], vec![]),
    ];
    let to = imported
        .store
        .head()
        .await
        .must("reading the import's head")?;
    ensure!(
        leased(&events) && block(&events) == want && events.len() == 3 && to.0 == head.0 + 3,
        "the import with the option appends after {head:?}, the export's head, one `lease_taken` above fence {fence} naming `{importer}` and one `keys_left_behind` each naming {want:?} and {}; its head is {to:?} and it appended {events:?}",
        human.writer()
    );
    let i = Lake::of(imported.store.as_ref());
    let gone = |r: &Record| {
        let meta = r.meta.get("name");
        !r.fields.contains_key("name") && meta.is_some_and(|m| m.left_behind && !m.erased)
    };
    let (p1, r, p2) = (
        i.read("person", "p1").await?,
        i.read("person", "r").await?,
        i.read("person", "p2").await?,
    );
    ensure!(
        gone(&p1) && gone(&r) && gone(&p2),
        "imported with the option, `p1`, `r` and `p2` hold no `name`, its provenance left behind; they read {p1:?}, {r:?} and {p2:?}"
    );
    drop(i);
    let writer = (imported.writer)(imported.store, with(&other)).await;
    let writer = writer.doing("opening the imported lake for writing")?;
    let w = Lake::of(writer.as_ref());
    let cy = source_record("person", "p3", json!({"id": "p3", "name": "Cy"}));
    w.ingest("crm", vec![cy])
        .await
        .must("ingesting p3 after the import")?;
    let name = read(&w, "p3", "name").await?;
    ensure!(
        name == json!("Cy"),
        "after the import `crm` seals on under a new version; `p3` reads {name}"
    );
    drop(w);
    writer.close().await.must("closing the imported lake")?;
    let restored = (import(with(&other), Some(crm_last), Some(&human)).await)
        .doing("restoring through `crm`'s last ingest with the option")?;
    let events = events_after(restored.store.as_ref(), crm_last).await?;
    let crm = want[..1].to_vec();
    ensure!(
        leased(&events) && block(&events) == crm && events.len() == 2,
        "restored through {crm_last:?} with the option, the block follows it and names {crm:?} alone; it appended {events:?}"
    );
    restored
        .store
        .close()
        .await
        .must("closing the restored lake")?;
    let all = (import(with(&keys), None, Some(&human)).await)
        .doing("importing with the option, every key given")?;
    let to = all.store.head().await.must("reading the import's head")?;
    ensure!(
        to == head,
        "with the option and every key given, the import appends nothing: its head is {to:?}, the export's {head:?}"
    );
    all.store.close().await.must("closing the imported lake")?;
    Ok(())
}

check!(
    KEYS_LEFT_BEHIND_REBUILT = the_act_lists_from_the_log_where_the_projection_must_rebuild,
    "129: with `crm`, `erp` and `web` sealed, the act on `web`, whose key alone is lost, clears the projection, and the harness marks it one layout back where it can; with every key lost a writer's open must fold again and is refused as unavailable naming a lost key, as before; the preflight, of `crm` or of the lake, is refused where the layout is one before, as a reader's open of it is, and leaves the layout as it found it, and on `crm` where it is current as invalid naming `erp`; the act on `crm` is still refused as invalid naming `erp`, whose key is missing too and listed nowhere; the act on the lake lists `crm`'s and `erp`'s keys from the log, the lake opens again, beside the leases the log holds only the acts' `keys_left_behind`, for `web`, `crm` and `erp`, and `p1`, `p2` and `p3` hold no `name`, its provenance left behind",
    given
);

async fn the_act_lists_from_the_log_where_the_projection_must_rebuild(
    store: Store,
    given: Given,
) -> Held {
    let reopen = &given.reopen;
    let (keys, store) = reopen_with_keys(reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let Some(location) = given.location.clone() else {
        return Err(Failure::new("the harness names no location of the lake"));
    };
    for (source, id, name) in [
        ("crm", "p1", "Ada"),
        ("erp", "p2", "Bob"),
        ("web", "p3", "Cy"),
        ("old", "p4", "Di"),
    ] {
        let r = source_record("person", id, json!({"id": id, "name": name}));
        l.ingest(source, vec![r]).await.must("ingesting a person")?;
    }
    // A forgotten source's key is destroyed, not left: the act lists it
    // nowhere, and it stands in no other source's way.
    (store.forget_source(&"old".into(), None).await).must("forgetting `old`")?;
    let lake = store.lake().clone();
    let key = |s| first(&keys, store.as_ref(), s);
    let (k, e, w) = (key("crm")?, key("erp")?, key("web")?);
    let human = principal(
        store.as_ref(),
        PrincipalKind::Human,
        "ops",
        Grants::default(),
    );
    drop(l);
    let head = store.head().await.must("reading the head")?;
    store.close().await.must("closing the lake")?;
    let leave = |seams: Seams, source: Option<&str>, preflight: bool| {
        let ask = Leaving {
            source: source.map(SourceId::from),
            by: human.clone(),
            preflight,
        };
        (given.leave)(location.clone(), seams, ask)
    };
    let lost = |of: &[(&str, &lakelands_api::id::KeyId)]| {
        let other = Arc::new(keys.backup());
        for (source, id) in of {
            other.give((&lake, &SourceId::from(*source)), id, None);
        }
        other
    };
    let web = lost(&[("web", &w)]);
    match leave(with(&web), Some("web"), false).await {
        Err(Error::Unbound { seam }) if matches!(*seam, Seam::Operation { .. }) => return Ok(()),
        made => {
            made.must("the act on `web`, its projection current")?;
        }
    }
    // Where the harness can, the next open meets a layout before, too.
    (given.lower)(&location);
    let every = lost(&[("crm", &k), ("erp", &e), ("web", &w)]);
    let opened = (reopen)(store.clone(), with(&every)).await;
    let named = |s: &Situation| matches!(s, Situation::KeyMissing { .. });
    ensure!(
        matches!(&opened, Err(Error::Unavailable { situation }) if named(situation)),
        "a writer's open that must fold again with every key lost is refused as unavailable naming a lost key; it answered {:?}",
        opened.as_ref().map(|_| "a lake")
    );
    // That open laid the projection out anew before its fold failed; the
    // act meets a layout before as well.
    let lowered = (given.lower)(&location);
    // A preflight reads as any reader does: a layout before is refused
    // (004), and the refusal makes nothing of the projection, so the next
    // one meets the same layout.
    let back = |e: &Error| match e.situation() {
        Some(Situation::ProjectionLayout {
            found: Some(found),
            wanted,
            ..
        }) if found < wanted => Some(*found),
        _ => None,
    };
    let mut refused = Vec::new();
    for source in [Some("crm"), None] {
        let crm = leave(with(&every), source, true).await;
        let too = |c: Option<&Case>| matches!(c, Some(Case::LeftBehindToo { source, also }) if source == "crm" && also == "erp");
        let laid = crm.as_ref().err().and_then(back);
        refused.push(laid);
        ensure!(
            if lowered {
                laid.is_some()
            } else {
                source.is_none() || too(invalid_case(&crm))
            },
            "the preflight of the act on {source:?} where the projection must rebuild (laid out a layout before: {lowered}) must be refused as a reader's open of a layout before is, or, its layout current, on `crm` as invalid naming `erp`; it answered {crm:?}"
        );
    }
    ensure!(
        refused[0] == refused[1],
        "a refused preflight leaves the projection's layout as it found it: the next one meets {:?}, the first {:?}",
        refused[1],
        refused[0]
    );
    let crm = leave(with(&every), Some("crm"), false).await;
    let too = |c: Option<&Case>| matches!(c, Some(Case::LeftBehindToo { source, also }) if source == "crm" && also == "erp");
    ensure!(
        too(invalid_case(&crm)),
        "the act on `crm` where the projection must rebuild, `erp`'s key missing too, must be refused as invalid naming `erp`; it answered {crm:?}"
    );
    let made = leave(with(&every), None, false)
        .await
        .must("the act on the lake where the projection must rebuild")?;
    let want = vec![
        (SourceId::from("crm"), vec![k.clone()], vec![]),
        (SourceId::from("erp"), vec![e.clone()], vec![]),
    ];
    ensure!(
        made == want,
        "the act on the lake where the projection must rebuild lists {want:?}; it listed {made:?}"
    );
    let store = again(reopen, store, with(&every), "after the act").await?;
    let events = events_after(store.as_ref(), head).await?;
    let said: Vec<_> = (events.iter())
        .filter_map(|e| match &e.body {
            EventBody::KeysLeftBehind { source, .. } => Some(source.clone()),
            EventBody::LeaseTaken { .. } => None,
            other => Some(SourceId::from(format!("{other:?}"))),
        })
        .collect();
    let want = ["web", "crm", "erp"].map(SourceId::from);
    ensure!(
        said == want,
        "beside the leases, the refused open, the preflights and the refused act append nothing, and the acts one `keys_left_behind` for `web`, then `crm` and `erp`; the log holds after {head:?}: {said:?}"
    );
    let l = Lake::of(store.as_ref());
    let gone = |r: &Record| {
        let meta = r.meta.get("name");
        !r.fields.contains_key("name") && meta.is_some_and(|m| m.left_behind && !m.erased)
    };
    for id in ["p1", "p2", "p3"] {
        let r = l.read("person", id).await?;
        ensure!(
            gone(&r),
            "after the acts `{id}` holds no `name`, its provenance left behind; it reads {r:?}"
        );
    }
    Ok(())
}

check!(
    KEYS_LEFT_BEHIND_AHEAD = a_build_ahead_holds_nothing_the_act_left_behind,
    "129 (lakelands#2121): a projection built ahead while `crm`'s and `erp`'s keys were there, which holds their values, is retired by the act: after the act on `crm` the writer's open of the layout before has no build ahead to swap in and `p1` holds no `name`, its provenance left behind; built ahead again, the act on `erp` retires it as well, the build ahead resumed after it folds the whole log, not on from where it stopped, and the open that swaps it in reads `p2` with no `name` either; on an engine that keeps no scratch the build ahead is refused as unbound",
    given
);

async fn a_build_ahead_holds_nothing_the_act_left_behind(store: Store, given: Given) -> Held {
    let reopen = &given.reopen;
    let (keys, store) = reopen_with_keys(reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let Some(location) = given.location.clone() else {
        return Err(Failure::new("the harness names no location of the lake"));
    };
    for (source, id, name) in [("crm", "p1", "Ada"), ("erp", "p2", "Bob")] {
        let r = source_record("person", id, json!({"id": id, "name": name}));
        l.ingest(source, vec![r]).await.must("ingesting a person")?;
    }
    drop(l);
    let ahead = || (given.ahead)(location.clone(), with(&keys));
    if let Err(Error::Unbound { .. }) = ahead().await {
        return Ok(());
    }
    let lake = store.lake().clone();
    let (k, e) = (
        first(&keys, store.as_ref(), "crm")?,
        first(&keys, store.as_ref(), "erp")?,
    );
    let human = principal(
        store.as_ref(),
        PrincipalKind::Human,
        "ops",
        Grants::default(),
    );
    let mut store = store;
    for (source, lost) in [
        ("crm", vec![("crm", &k)]),
        ("erp", vec![("crm", &k), ("erp", &e)]),
    ] {
        let left = Arc::new(keys.backup());
        for (s, id) in &lost {
            left.give((&lake, &SourceId::from(*s)), id, None);
        }
        store.close().await.must("closing the lake")?;
        let ask = Leaving {
            source: Some(source.into()),
            by: human.clone(),
            preflight: false,
        };
        let made = (given.leave)(location.clone(), with(&left), ask).await;
        made.must(&format!("the act on `{source}` after a build ahead"))?;
        if source == "erp" {
            let built = (given.ahead)(location.clone(), with(&left)).await;
            let built = built.must("the build ahead resumed after the act")?;
            ensure!(
                built.ahead.is_none(),
                "a build ahead resumed after the act folds the whole log, not on from where it stopped: {built:?}"
            );
        }
        (given.lower)(&location);
        store = again(reopen, store, with(&left), "after the act").await?;
        let r = Lake::of(store.as_ref())
            .read("person", if source == "crm" { "p1" } else { "p2" })
            .await?;
        let meta = r.meta.get("name");
        ensure!(
            !r.fields.contains_key("name") && meta.is_some_and(|m| m.left_behind),
            "after a build ahead and the act on `{source}`, its person holds no `name`, its provenance left behind; it reads {r:?}"
        );
        if source == "crm" {
            let built = (given.ahead)(location.clone(), with(&left)).await;
            built.must("building ahead again")?;
        }
    }
    Ok(())
}
