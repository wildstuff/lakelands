//! What the door checks do not reach: every error decoded as the one the
//! server answered, an ingest's windows and a refused record over the
//! wire, `poll` read as the store's own feed reads, an export over the
//! wire as the store's own, the host operations, and the keys: refused
//! before sending, never shown.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use lakelands_api::error::{Case, Error, Missing, Place, Refusal, Said};
use lakelands_api::id::{Position, RecordKey, SourceId, TypeName, Version};
use lakelands_api::location::Limits;
use lakelands_api::read::Get;
use lakelands_api::record::SourceRecord;
use lakelands_api::seam::{FEED_EXAMINED, FeedFilter};
use lakelands_api::write::{
    Committed, IngestOpts, IngestWindow, MigrationReport, Outcome, WindowEnd, WindowId, WriteOpts,
};
use lakelands_api::{LakeId, LakeStore, Principal, Timestamp, WriteContext};
use lakelands_client::{ApiKey, RemoteConfig, RemoteLake};
use lakelands_door_checks::checks::{Cast, patch, setup};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A server that answers each request with the next canned answer, and
/// counts the connections it took.
async fn fake(
    answers: Vec<(u16, &'static str, String)>,
) -> (std::net::SocketAddr, Arc<AtomicUsize>) {
    let (addr, taken, _) = fake_heard(answers).await;
    (addr, taken)
}

/// `fake`, and the request lines it was sent, in order.
async fn fake_heard(
    answers: Vec<(u16, &'static str, String)>,
) -> (
    std::net::SocketAddr,
    Arc<AtomicUsize>,
    Arc<std::sync::Mutex<Vec<String>>>,
) {
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let said = heard.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let taken = Arc::new(AtomicUsize::new(0));
    let count = taken.clone();
    tokio::spawn(async move {
        for (status, media, body) in answers {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            count.fetch_add(1, Ordering::SeqCst);
            let mut head = Vec::new();
            let mut b = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") {
                if s.read(&mut b).await.unwrap_or(0) == 0 {
                    break;
                }
                head.push(b[0]);
            }
            let line = String::from_utf8_lossy(&head);
            said.lock()
                .unwrap()
                .push(line.lines().next().unwrap_or_default().to_owned());
            let reply = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: {media}\r\ncontent-length: {}\r\nlakelands-position: 7\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(reply.as_bytes()).await;
            let _ = s.shutdown().await;
        }
        // Take and count whatever else comes, answering nothing.
        while let Ok((_, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    (addr, taken, heard)
}

fn owner(lake: &LakeId) -> Principal {
    Cast::of(lake).owner
}

fn keys(ids: &[&str]) -> BTreeMap<String, ApiKey> {
    ids.iter()
        .map(|id| (id.to_string(), ApiKey::from(format!("k-{id}"))))
        .collect()
}

fn get(k: &str) -> Get {
    Get {
        key: RecordKey::from(k),
        with_meta: false,
        at: Default::default(),
        params: Default::default(),
    }
}

/// Every error of the contract, answered at the status the REST door
/// gives it, comes back as that error: its kind, its field and what it
/// carries.
#[tokio::test(flavor = "multi_thread")]
async fn every_error_comes_back_as_the_error_the_server_answered() {
    let refused = |field: Option<&str>, reason| Error::Refused {
        field: field.map(Into::into),
        ty: None,
        reason,
    };
    let (ty, field) = (TypeName::from("invoice"), "status".into());
    let case = Case::UnknownField { ty, field };
    let place = Place::Type {
        name: "invoice".into(),
    };
    let said = || Box::new(Said::from(case.clone()).within(place.clone()));
    let report = MigrationReport {
        breaches: Default::default(),
        ty: "invoice".into(),
        from_schema_hash: "a".into(),
        to_schema_hash: "b".into(),
        records_scanned: 3,
        fields: Vec::new(),
        dropped: Vec::new(),
        rekeyed: Vec::new(),
        references: Vec::new(),
        sample_collisions: Vec::new(),
        restated: Vec::new(),
        filled: Vec::new(),
        lossless: false,
        report_id: "r".into(),
        more: true,
        relations: Vec::new(),
        added: Vec::new(),
        carried: Vec::new(),
        recomputed: None,
        unlive: Vec::new(),
    };
    let errors = [
        (401, refused(None, Refusal::NotGranted)),
        (403, refused(Some("amount"), Refusal::NotGranted)),
        (403, refused(Some("amount"), Refusal::WrongDoor)),
        (403, refused(None, Refusal::Reserved)),
        (422, refused(Some("status"), Refusal::Invalid(said()))),
        (422, refused(Some("partner"), Refusal::Constraint(said()))),
        (422, refused(None, Refusal::Precondition(said()))),
        (422, refused(None, Refusal::TooDeep { max: 4 })),
        (422, refused(None, Refusal::TooLarge { max: 5 })),
        (
            422,
            refused(
                None,
                Refusal::Migration {
                    report: Box::new(report),
                },
            ),
        ),
        (409, refused(None, Refusal::Decided)),
        (409, refused(None, Refusal::Unanswered(said()))),
        (
            422,
            refused(None, Refusal::OutOfRange { head: Position(7) }),
        ),
        (
            404,
            Error::NotFound {
                missing: Missing::Record {
                    ty: "invoice".into(),
                    key: "INV-9".into(),
                },
            },
        ),
        (
            404,
            Error::NotFound {
                missing: Missing::Type {
                    name: "nowhere".into(),
                },
            },
        ),
        (
            412,
            Error::Conflict {
                expected: Version(1),
                actual: Version(2),
            },
        ),
        (
            501,
            Error::unbound(lakelands_api::error::Seam::Executor {
                name: "mailer".into(),
            }),
        ),
        (
            503,
            Error::unavailable(lakelands_api::error::Situation::Moved),
        ),
    ];
    let answers = errors
        .iter()
        .map(|(status, e)| {
            let mut v = serde_json::to_value(e).unwrap();
            v["what"] = json!("a sentence");
            v["todo"] = json!("another");
            (*status, "application/json", v.to_string())
        })
        .collect();
    let (addr, _) = fake(answers).await;
    let lake = LakeId::from("finance");
    let remote = common::remote(addr, &lake, keys(&["owner"]));
    let c = remote.catalog(WriteContext::default());
    for (_, e) in errors {
        let got = c.get(&owner(&lake), &"invoice".into(), get("INV-1")).await;
        assert_eq!(got.unwrap_err(), e);
    }
}

/// An answer that is not the contract's is `Unavailable`, naming the
/// lake, and never its address, the path or the key.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_is_not_the_contracts_is_unavailable_naming_where() {
    let (addr, _) = fake(vec![
        (502, "text/html", "<h1>bad gateway</h1>".into()),
        (200, "application/json", "not json".into()),
    ])
    .await;
    let lake = LakeId::from("finance");
    let remote = common::remote(addr, &lake, keys(&["owner"]));
    let c = remote.catalog(WriteContext::default());
    for status in ["502", "200"] {
        let e = c
            .get(&owner(&lake), &"invoice".into(), get("INV 1"))
            .await
            .unwrap_err();
        let Error::Unavailable { situation } = &e else {
            panic!("expected unavailable, got {e:?}");
        };
        let message = situation.to_string();
        assert!(
            message.contains("the REST door of lake `finance`"),
            "{message}"
        );
        assert!(
            !message.contains(&addr.to_string()) && !message.contains("INV"),
            "{message}"
        );
        assert!(message.contains(status), "{message}");
        assert!(!message.contains("k-owner"), "{message}");
    }
}

/// Ingest over the wire: one answer per window as it commits, and a
/// record the lake refuses ends the stream with the contract's error,
/// what came before it committed.
///
/// The server commits in windows of one record. The wire shows one
/// `Committed` line per window whatever the window holds, and how a window
/// fills is the store's, held in process by the suite. A window of one
/// closes at its record, so no answer here depends on how fast the next
/// record arrives: a larger window closes after 2 ms too, and a window is
/// all or nothing, so on a loaded machine a record could share the refused
/// record's window and not be committed (lakelands#807).
#[tokio::test(flavor = "multi_thread")]
async fn ingest_answers_each_window_and_ends_on_a_refused_record() {
    let limits = Limits {
        commit_window_events: 1,
        ..Limits::default()
    };
    let store = common::memory_lake("finance", limits).await;
    let (addr, keys) = common::serve(store.clone()).await;
    let remote: Arc<dyn LakeStore> = Arc::new(common::remote(addr, store.lake(), keys));
    // The client's limits are the ones it was configured with, not the
    // server's: here the server commits in windows of one.
    assert_eq!(remote.limits(), Limits::default());
    assert_ne!(remote.limits(), store.limits());
    let f = setup(remote.clone()).await;
    let record = |ty: &str, k: &str, amount: &str| SourceRecord {
        source: None,
        upstream: None,
        ty: ty.into(),
        key: k.into(),
        fields: patch(&[("amount", json!(amount))]),
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: None,
        by: None,
    };
    let collect = |records: Vec<SourceRecord>| {
        let (c, who) = (f.catalog.clone(), f.cast.importer.clone());
        async move {
            let stream = lakelands_door_checks::stream::of(records);
            let mut commits = c
                .ingest(&who, &SourceId::from("bank"), stream)
                .await
                .expect("the ingest starts");
            lakelands_door_checks::stream::collect(&mut commits).await
        }
    };
    let out = collect(vec![
        record("invoice", "INV-1", "10"),
        record("invoice", "INV-2", "20"),
        record("invoice", "INV-3", "30"),
    ])
    .await;
    let windows: Vec<(u32, u32)> = out
        .iter()
        .map(|c| {
            let c = c.as_ref().expect("each window commits");
            (c.records, c.duplicates)
        })
        .collect();
    assert_eq!(windows, [(1, 0), (1, 0), (1, 0)]);

    let out = collect(vec![
        record("invoice", "INV-4", "40"),
        record("invoice", "INV-5", "50"),
        record("nowhere", "N-1", "60"),
    ])
    .await;
    assert_eq!(out.len(), 3, "{out:?}");
    for window in &out[..2] {
        assert_eq!(window.as_ref().map(|c| c.records), Ok(1));
    }
    // The lake's own answer, not a failure of the wire: the refusal,
    // naming the record and where its window began (lakelands#1043).
    assert_eq!(
        out[2],
        Err(Error::Ingested {
            index: 2,
            from: 2,
            record: lakelands_api::error::RecordName::Of {
                ty: "nowhere".into(),
                key: "N-1".into(),
            },
            error: Box::new(Error::NotFound {
                missing: Missing::Type {
                    name: "nowhere".into()
                }
            }),
            quarantine_full: None,
        }),
        "the lake's own answer, not a failure of the wire"
    );
    let local = store.catalog(WriteContext::default());
    let read = local
        .get(&f.cast.owner, &"invoice".into(), get("INV-5"))
        .await
        .expect("what came before the refused record is committed");
    assert_eq!(
        read.data.fields[&lakelands_api::id::FieldName::from("amount")],
        json!("50")
    );
}

/// `poll` over the wire reads what the store's own feed reads, for any
/// start, filter and limit, and follows the head as it moves.
#[tokio::test(flavor = "multi_thread")]
async fn poll_reads_what_the_stores_own_feed_reads() {
    let store = common::memory_lake("finance", Limits::default()).await;
    let (addr, keys) = common::serve(store.clone()).await;
    let remote: Arc<dyn LakeStore> = Arc::new(common::remote(addr, store.lake(), keys));
    let f = setup(remote.clone()).await;
    let write = |k: &'static str, status: &'static str| {
        let (c, who) = (f.catalog.clone(), f.cast.owner.clone());
        async move {
            c.upsert(
                &who,
                &"invoice".into(),
                &k.into(),
                patch(&[("status", json!(status))]),
                WriteOpts::default(),
            )
            .await
            .expect("the write applies")
        }
    };
    for (k, s) in [("INV-1", "open"), ("INV-2", "open"), ("INV-1", "paid")] {
        write(k, s).await;
    }
    let filters = [
        FeedFilter::default(),
        FeedFilter {
            kinds: vec!["record_upserted".into()],
            types: Vec::new(),
            keys: Vec::new(),
        },
        FeedFilter {
            kinds: Vec::new(),
            types: vec![TypeName::from("invoice")],
            keys: Vec::new(),
        },
        FeedFilter {
            kinds: Vec::new(),
            types: vec![TypeName::from("nowhere")],
            keys: Vec::new(),
        },
    ];
    let head = store.head().await.unwrap();
    let (theirs, ours) = (store.feed(), remote.feed());
    for filter in &filters {
        for from in [0, 1, head.0, head.0 + 1] {
            for limit in [1, 2, 256] {
                let want = theirs
                    .poll(
                        &Principal::store(store.lake()),
                        Position(from),
                        filter,
                        limit,
                    )
                    .await
                    .unwrap();
                let got = ours
                    .poll(
                        &Principal::store(store.lake()),
                        Position(from),
                        filter,
                        limit,
                    )
                    .await
                    .unwrap();
                assert_eq!(got, want, "from {from}, limit {limit}, filter {filter:?}");
            }
        }
    }
    // Caught up, a poll answers nothing and names where to go on; what
    // is written next is there.
    let caught_up = ours
        .poll(
            &Principal::store(store.lake()),
            Position(head.0 + 1),
            &filters[0],
            256,
        )
        .await
        .unwrap();
    assert!(caught_up.events.is_empty());
    assert_eq!(caught_up.next, Position(head.0 + 1));
    let written = write("INV-3", "open").await;
    let next = ours
        .poll(
            &Principal::store(store.lake()),
            caught_up.next,
            &filters[0],
            256,
        )
        .await
        .unwrap();
    let positions: Vec<Position> = next.events.iter().map(|e| e.position).collect();
    assert_eq!(positions.last(), Some(&written.position()));
    assert_eq!(next.next, Position(written.position().0 + 1));
    assert_eq!(remote.head().await.unwrap(), written.position());
}

/// A poll over the wire under a narrowed principal answers what the
/// store's own feed answers for it, a refusal included: the server judges
/// the stream as its reader (lakelands#1957).
#[tokio::test(flavor = "multi_thread")]
async fn a_narrowed_poll_reads_what_the_stores_own_feed_reads_for_it() {
    let store = common::memory_lake("finance", Limits::default()).await;
    let (addr, keys) = common::serve(store.clone()).await;
    let remote = common::remote(addr, store.lake(), keys);
    let f = setup(store.clone()).await;
    for (k, field, v) in [
        ("INV-1", "status", "open"),
        ("INV-1", "secret", "s"),
        ("INV-2", "note", "n"),
        ("INV-2", "status", "paid"),
    ] {
        let (ty, key, patch) = ("invoice".into(), k.into(), patch(&[(field, json!(v))]));
        f.catalog
            .upsert(&f.cast.owner, &ty, &key, patch, WriteOpts::default())
            .await
            .expect("the write applies");
    }
    let of = |types: &[&str]| FeedFilter {
        types: types.iter().map(|t| TypeName::from(*t)).collect(),
        ..FeedFilter::default()
    };
    let filters = [of(&[]), of(&["invoice"]), of(&["nowhere"])];
    let head = store.head().await.unwrap();
    let (theirs, ours) = (store.feed(), remote.feed());
    let all = theirs
        .poll(&f.cast.owner, Position(0), &filters[0], 256)
        .await
        .unwrap();
    for who in [&f.cast.clerk, &f.cast.stranger] {
        for filter in &filters {
            for from in [0, 1, head.0, head.0 + 1] {
                let want = theirs.poll(who, Position(from), filter, 256).await;
                let got = ours.poll(who, Position(from), filter, 256).await;
                let at = format!("{}, from {from}, filter {filter:?}", who.id);
                match (got, want) {
                    (Ok(got), Ok(want)) => assert_eq!(got, want, "{at}"),
                    (Err(got), Err(want)) => assert_eq!(got.to_string(), want.to_string(), "{at}"),
                    (got, want) => panic!("{at}: got {got:?}, want {want:?}"),
                }
            }
        }
        // One event at a time, the same events are followed to the head.
        let want = theirs
            .poll(who, Position(0), &filters[0], 256)
            .await
            .unwrap();
        assert!(want.events.len() < all.events.len(), "{}", who.id);
        let (mut got, mut from) = (Vec::new(), Position(0));
        while from <= head {
            let batch = ours.poll(who, from, &filters[0], 1).await.unwrap();
            assert!(batch.next > from, "{}: no progress at {from}", who.id);
            got.extend(batch.events);
            from = batch.next;
        }
        assert_eq!(got, want.events, "{}", who.id);
        let waited = ours.wait(who, Position(0), std::time::Duration::from_secs(5));
        assert!(waited.await.unwrap() <= head);
    }
}

/// A wait over the wire holds the feed's stream until the lake's next
/// append, which the server's tail waits for: it ends at the append,
/// whatever the server's pause, and one that nothing moves ends at its
/// bound, answering the head (lakelands#1061).
#[tokio::test(flavor = "multi_thread")]
async fn a_wait_over_the_wire_ends_at_the_next_append() {
    use std::time::{Duration, Instant};
    let store = common::memory_lake("finance", Limits::default()).await;
    let (addr, keys) = common::serve_pausing(store.clone(), 10_000).await;
    let remote = common::remote(addr, store.lake(), keys);
    let f = setup(store.clone()).await;
    let (head, feed) = (store.head().await.unwrap(), remote.feed());
    let who = Principal::store(remote.lake());
    let (t, bound) = (Instant::now(), Duration::from_millis(300));
    let idle = feed.wait(&who, head, bound).await.unwrap();
    let idled = t.elapsed();
    assert!(idle == head && idled >= bound, "{idle} after {idled:?}");
    let t = Instant::now();
    let write = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let status = patch(&[("status", json!("open"))]);
        let at = (&f.cast.owner, &"invoice".into(), &"INV-9".into());
        f.catalog
            .upsert(at.0, at.1, at.2, status, WriteOpts::default())
            .await
    };
    let (woke, written) = tokio::join!(feed.wait(&who, head, Duration::from_secs(30)), write);
    let (woke, written, after) = (woke.unwrap(), written.unwrap().position(), t.elapsed());
    assert!(
        woke == written && after < Duration::from_secs(2),
        "the append at {written} ended the wait at {woke} after {after:?}, the pause 10 s"
    );
}

/// A poll over the wire whose filter matches nothing reaches the head and
/// ends: the server reads the log a bounded poll at a time
/// (lakelands#558). No `limit` answers more than the bound, as on the
/// store's own feed.
#[tokio::test(flavor = "multi_thread")]
async fn a_poll_over_the_wire_that_matches_nothing_reaches_the_head() {
    let store = common::memory_lake("finance", Limits::default()).await;
    let (addr, keys) = common::serve(store.clone()).await;
    let remote: Arc<dyn LakeStore> = Arc::new(common::remote(addr, store.lake(), keys));
    let f = setup(store.clone()).await;
    let records = (0..4200).map(|i| SourceRecord {
        source: None,
        upstream: None,
        ty: "invoice".into(),
        key: RecordKey::from(format!("B-{i}").as_str()),
        fields: patch(&[("amount", json!(format!("{i}.00")))]),
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: None,
        by: None,
    });
    let records = lakelands_door_checks::stream::of(records.collect());
    let bank = SourceId::from("bank");
    let mut acks = f
        .catalog
        .ingest(&f.cast.importer, &bank, records)
        .await
        .unwrap();
    let acks = lakelands_door_checks::stream::collect(&mut acks).await;
    assert!(acks.iter().all(Result::is_ok), "{acks:?}");
    let head = store.head().await.unwrap();
    assert!(head.0 > u64::from(FEED_EXAMINED));
    let none = FeedFilter {
        kinds: vec!["trigger_fired".into()],
        ..FeedFilter::default()
    };
    let polled = remote
        .feed()
        .poll(&Principal::store(remote.lake()), Position(0), &none, 10)
        .await
        .unwrap();
    assert!(polled.events.is_empty());
    assert_eq!((polled.next, polled.head), (head.next(), head));
    let all = FeedFilter::default();
    let ours = remote
        .feed()
        .poll(
            &Principal::store(remote.lake()),
            Position(0),
            &all,
            u32::MAX,
        )
        .await
        .unwrap();
    let theirs = store
        .feed()
        .poll(
            &Principal::store(remote.lake()),
            Position(0),
            &all,
            u32::MAX,
        )
        .await
        .unwrap();
    assert_eq!(ours.events.len() as u32, FEED_EXAMINED);
    assert_eq!(ours, theirs);
}

/// An export through a client is the served store's own, byte for byte:
/// every event crosses the wire and re-serialises to its stored bytes,
/// the host's checkpoint and a restricted record's hold included.
#[tokio::test(flavor = "multi_thread")]
async fn an_export_over_the_wire_is_the_served_stores_own() {
    let store = common::memory_lake("finance", Limits::default()).await;
    let (addr, keys) = common::serve(store.clone()).await;
    let remote: Arc<dyn LakeStore> = Arc::new(common::remote(addr, store.lake(), keys));
    let f = setup(remote.clone()).await;
    let write = |k: &'static str, status: &'static str| {
        let (c, who) = (f.catalog.clone(), f.cast.owner.clone());
        async move {
            c.upsert(
                &who,
                &"invoice".into(),
                &k.into(),
                patch(&[("status", json!(status))]),
                WriteOpts::default(),
            )
            .await
            .expect("the write applies")
        }
    };
    write("INV-1", "open").await;
    write("INV-2", "open").await;
    store.checkpoint().await.unwrap();
    store
        .restrict(&"invoice".into(), &"INV-2".into(), "a hold".into())
        .await
        .unwrap();
    write("INV-1", "paid").await;

    let base = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("client-export-{}", std::process::id()));
    let (ours, theirs) = (base.join("remote"), base.join("store"));
    let _ = std::fs::remove_dir_all(&base);
    let got = lakelands_core::export::write(remote.as_ref(), &ours)
        .await
        .unwrap();
    let want = lakelands_core::export::write(store.as_ref(), &theirs)
        .await
        .unwrap();
    assert_eq!(got, want, "the same manifest");
    assert_eq!(got.segments.len(), 2, "{got:?}");
    for s in &want.segments {
        assert_eq!(
            std::fs::read(ours.join(&s.file)).unwrap(),
            std::fs::read(theirs.join(&s.file)).unwrap(),
            "{}: byte for byte",
            s.file
        );
    }
    let files = lakelands_core::export::verify(&ours).unwrap();
    let lake = store.verify(None, None).await.unwrap();
    assert_eq!((files.through, files.hash), (lake.through, lake.hash));
    let _ = std::fs::remove_dir_all(&base);
}

/// A typed condition has no query form (lakelands#2295).
#[tokio::test(flavor = "multi_thread")]
async fn coverage_over_a_typed_condition_is_refused_before_it_is_sent() {
    use lakelands_api::expr::{Condition, Expr, Literal};
    let (addr, taken) = fake(Vec::new()).await;
    let lake = LakeId::from("finance");
    let remote = common::remote(addr, &lake, keys(&["owner"]));
    let c = remote.catalog(WriteContext::default());
    let value = Literal::Bool(true);
    let typed = Condition::Expr(Expr::Lit { value });
    let ty = TypeName::from("invoice");
    let who = owner(&lake);
    let asked = c.vector_coverage_where(&who, &ty, &typed);
    let e = asked.await.unwrap_err().to_string();
    let want = lakelands_api::Error::invalid(lakelands_api::error::Case::FindWhereText);
    assert_eq!(e, want.to_string());
    assert_eq!(taken.load(Ordering::SeqCst), 0);
}

/// The host's operations are no network door's: each is `Unbound`,
/// naming it, and nothing is sent.
#[tokio::test(flavor = "multi_thread")]
async fn every_host_operation_is_unbound_naming_it() {
    let (addr, taken) = fake(Vec::new()).await;
    let lake = LakeId::from("finance");
    let remote = common::remote(addr, &lake, keys(&["owner"]));
    let (ty, key) = (TypeName::from("invoice"), RecordKey::from("INV-1"));
    let midnight: Timestamp = serde_json::from_value(json!("2026-09-25T00:00:00Z")).unwrap();
    let answers = [
        ("verify", remote.verify(None, None).await.map(|_| ())),
        ("rebuild", remote.rebuild().await.map(|_| ())),
        (
            "restrict",
            remote.restrict(&ty, &key, "hold".into()).await.map(|_| ()),
        ),
        ("unrestrict", remote.unrestrict(&ty, &key).await.map(|_| ())),
        ("checkpoint", remote.checkpoint().await.map(|_| ())),
        ("age", remote.age(midnight).await.map(|_| ())),
        (
            "purge_source",
            remote
                .purge_source(&SourceId::from("bank"), None, None)
                .await
                .map(|_| ()),
        ),
        (
            "forget_source",
            remote
                .forget_source(&SourceId::from("bank"), None)
                .await
                .map(|_| ()),
        ),
        (
            "forget_preflight",
            remote
                .forget_preflight(&SourceId::from("bank"))
                .await
                .map(|_| ()),
        ),
        (
            "forget_sources",
            remote
                .forget_sources(&[SourceId::from("bank")], None)
                .await
                .map(|_| ()),
        ),
        (
            "upsert_preflight",
            remote
                .upsert_preflight(
                    &owner(&lake),
                    lakelands_api::WriteContext::default(),
                    &ty,
                    &key,
                    lakelands_api::record::Patch::default(),
                    None,
                )
                .await,
        ),
        (
            "forget_sources_preflight",
            remote
                .forget_sources_preflight(&[SourceId::from("bank")])
                .await
                .map(|_| ()),
        ),
        ("compact", remote.compact().await.map(|_| ())),
        (
            "bind_embed",
            remote.bind_embed(lakelands_conformance::backing::embedder()),
        ),
        (
            "position_at",
            remote.position_at(midnight).await.map(|_| ()),
        ),
        (
            "vector_coverage",
            remote.vector_coverage(&ty).await.map(|_| ()),
        ),
        (
            "lay_own_marks_again",
            remote
                .lay_own_marks_again(lakelands_conformance::backing::marking(
                    "sys.setting",
                    [("acme.llm_scope".into(), serde_json::json!("cloud"))].into(),
                ))
                .await
                .map(|_| ()),
        ),
    ];
    for (op, answer) in answers {
        match answer {
            Err(e) if e.seam().is_some() => {
                let Some(lakelands_api::error::Seam::Operation { op: named }) = e.seam() else {
                    panic!("{op}: {e:?}");
                };
                assert_eq!(named, op, "{op}");
            }
            other => panic!("{op}: expected unbound, got {other:?}"),
        }
    }
    assert_eq!(taken.load(Ordering::SeqCst), 0);
}

/// A feed filter with an empty key is refused before anything is sent,
/// naming `keys`: the door takes each key as a `key` parameter, and an
/// empty one is refused there. A filter with keys is sent (the door
/// checks answer it); only an empty key stops here (lakelands#146).
#[tokio::test(flavor = "multi_thread")]
async fn a_feed_filter_with_an_empty_key_is_refused_before_anything_is_sent() {
    let (addr, taken) = fake(Vec::new()).await;
    let lake = LakeId::from("finance");
    let remote = common::remote(addr, &lake, keys(&["owner"]));
    let filter = FeedFilter {
        keys: vec![RecordKey::from("INV-1"), RecordKey::from("")],
        ..FeedFilter::default()
    };
    match remote
        .feed()
        .poll(&Principal::store(remote.lake()), Position(0), &filter, 10)
        .await
    {
        Err(Error::Refused {
            field: Some(field),
            reason: lakelands_api::Refusal::Invalid { .. },
            ..
        }) => assert_eq!(field.as_str(), "keys"),
        other => panic!("an empty key is refused as invalid, naming `keys`: {other:?}"),
    }
    assert_eq!(taken.load(Ordering::SeqCst), 0);
}

/// A principal the client holds no key for, or of another lake, is
/// refused before anything is sent; so is the feed without a `feed_key`.
#[tokio::test(flavor = "multi_thread")]
async fn a_who_without_a_key_is_refused_before_anything_is_sent() {
    let (addr, taken) = fake(Vec::new()).await;
    let lake = LakeId::from("finance");
    let cast = Cast::of(&lake);
    let mut config = common::config(addr, &lake, keys(&["owner"]));
    config.feed_key = None;
    let remote = RemoteLake::connect(config).unwrap();
    let c = remote.catalog(WriteContext::default());
    let mut elsewhere = cast.owner.clone();
    elsewhere.lake = LakeId::from("hr");
    for who in [&cast.clerk, &elsewhere] {
        let e = c
            .get(who, &"invoice".into(), get("INV-1"))
            .await
            .unwrap_err();
        assert!(
            matches!(
                e,
                Error::Refused {
                    field: None,
                    reason: Refusal::NotGranted,
                    ..
                }
            ),
            "{e:?}"
        );
    }
    let e = remote
        .feed()
        .poll(
            &Principal::store(remote.lake()),
            Position(0),
            &FeedFilter::default(),
            10,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(
            e,
            Error::Refused {
                reason: Refusal::NotGranted,
                ..
            }
        ),
        "{e:?}"
    );
    assert!(matches!(remote.head().await, Err(Error::Refused { .. })));
    assert_eq!(taken.load(Ordering::SeqCst), 0, "nothing was sent");
}

/// A key is in no `Debug` and in no failure: the connection refused
/// names the lake, and not its address, the path or the key.
#[tokio::test(flavor = "multi_thread")]
async fn no_key_shows_in_debug_or_in_a_failure() {
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap()
    };
    let lake = LakeId::from("finance");
    let config = common::config(closed, &lake, keys(&["owner"]));
    let shown = format!("{config:?}");
    let remote = RemoteLake::connect(config).unwrap();
    let shown = format!("{shown} {remote:?}");
    let e = remote
        .catalog(WriteContext::default())
        .get(&owner(&lake), &"invoice".into(), get("INV-1"))
        .await
        .unwrap_err();
    let Error::Unavailable { situation } = &e else {
        panic!("expected unavailable, got {e:?}");
    };
    let message = situation.to_string();
    assert!(
        message.contains("the REST door of lake `finance`"),
        "{message}"
    );
    assert!(
        !message.contains(&closed.to_string()) && !message.contains("INV-1"),
        "{message}"
    );
    for text in [&shown, &message] {
        assert!(!text.contains("k-owner"), "{text}");
    }
}

/// The URL is `http` or `https`, without user-info, a query or a
/// fragment; `feed_key` names a principal with a key; `https` needs a
/// bundle it can read. A refusal never repeats a secret the URL held.
#[test]
fn only_a_plain_http_or_https_url_is_taken() {
    let lake = LakeId::from("finance");
    let base = |url: &str| RemoteConfig {
        url: url.into(),
        ..common::config("127.0.0.1:1".parse().unwrap(), &lake, keys(&["owner"]))
    };
    for url in [
        "ftp://lakes.example/",
        "lakes.example",
        "http://someone:s3cret@lakes.example/",
        "http://lakes.example/?key=s3cret",
        "http://lakes.example/#s3cret",
    ] {
        let e = RemoteLake::connect(base(url)).unwrap_err();
        assert!(!e.0.contains("s3cret"), "{url}: {e}");
    }
    let mut c = base("http://lakes.example/");
    c.feed_key = Some("clerk".into());
    assert!(RemoteLake::connect(c).is_err(), "`feed_key` names no key");
    let mut c = base("https://lakes.example/");
    c.ca_file = Some("/nonexistent/ca.pem".into());
    assert!(RemoteLake::connect(c).is_err(), "no bundle to trust");
    assert!(RemoteLake::connect(base("http://lakes.example:8080/under/")).is_ok());
}

/// A server that answers every request with `head` and then `chunk`
/// over and over, as a chunked body that never ends.
async fn endless(head: &'static str, chunk: &'static [u8]) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut b = [0u8; 1];
                while !req.ends_with(b"\r\n\r\n") && s.read(&mut b).await.unwrap_or(0) > 0 {
                    req.push(b[0]);
                }
                let reply = format!(
                    "HTTP/1.1 {head}\r\nlakelands-position: 7\r\ntransfer-encoding: chunked\r\n\r\n"
                );
                if s.write_all(reply.as_bytes()).await.is_err() {
                    return;
                }
                let framed = [format!("{:x}\r\n", chunk.len()).as_bytes(), chunk, b"\r\n"].concat();
                // Until the client hangs up.
                while s.write_all(&framed).await.is_ok() {}
            });
        }
    });
    addr
}

/// A client whose answers may hold 64 KiB, and the failure that says so.
fn capped(addr: std::net::SocketAddr) -> RemoteLake {
    let lake = LakeId::from("finance");
    let mut config = common::config(addr, &lake, keys(&["owner", "importer"]));
    config.max_answer_bytes = 64 << 10;
    RemoteLake::connect(config).unwrap()
}

fn too_long(e: Error, what: &str) {
    match e {
        Error::Unavailable { situation } => {
            let message = situation.to_string();
            assert!(
                message.contains("more than 65536 bytes"),
                "{what}: {message}"
            )
        }
        other => panic!("{what}: expected unavailable, got {other:?}"),
    }
}

/// No whole answer is held past `max_answer_bytes`, a success's or a
/// failure's: an endless body is `Unavailable`, saying so, and the
/// client stops reading.
#[tokio::test(flavor = "multi_thread")]
async fn no_whole_answer_grows_past_its_cap() {
    let lake = LakeId::from("finance");
    for head in [
        "200 OK\r\ncontent-type: application/json",
        "500 X\r\ncontent-type: application/json",
    ] {
        let remote = capped(endless(head, &[b' '; 1024]).await);
        let e = remote
            .catalog(WriteContext::default())
            .get(&owner(&lake), &"invoice".into(), get("INV-1"))
            .await
            .unwrap_err();
        too_long(e, head);
    }
}

/// A feed block that never ends is not held past the cap, though its
/// bytes keep the stream from ever being silent.
#[tokio::test(flavor = "multi_thread")]
async fn no_feed_block_grows_past_its_cap() {
    let remote = capped(endless("200 OK\r\ncontent-type: text/event-stream", &[b'x'; 1024]).await);
    let e = remote
        .feed()
        .poll(
            &Principal::store(remote.lake()),
            Position(0),
            &FeedFilter::default(),
            10,
        )
        .await
        .unwrap_err();
    too_long(e, "a feed block without its end");
}

/// An ingest answer's line that never ends is not held past the cap.
#[tokio::test(flavor = "multi_thread")]
async fn no_ingest_line_grows_past_its_cap() {
    let remote = capped(
        endless(
            "200 OK\r\ncontent-type: application/x-ndjson",
            &[b'x'; 1024],
        )
        .await,
    );
    let importer = Cast::of(&LakeId::from("finance")).importer;
    let mut commits = remote
        .catalog(WriteContext::default())
        .ingest(
            &importer,
            &SourceId::from("bank"),
            lakelands_door_checks::stream::of(Vec::new()),
        )
        .await
        .expect("the ingest starts");
    let out = lakelands_door_checks::stream::collect(&mut commits).await;
    assert_eq!(out.len(), 1, "{out:?}");
    too_long(
        out.into_iter().next().unwrap().unwrap_err(),
        "an ingest line without its end",
    );
}

/// An empty id would name another route, since the server drops empty
/// path segments (`get` would become `find`, `retire` a `DELETE` on the
/// collection): it is refused as invalid before anything is sent. So is
/// an idempotency key a header cannot carry.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_path_or_a_header_cannot_carry_is_refused_before_sending() {
    let (addr, taken) = fake(Vec::new()).await;
    let lake = LakeId::from("finance");
    let remote = common::remote(addr, &lake, keys(&["owner"]));
    let c = remote.catalog(WriteContext::default());
    let who = owner(&lake);
    let (ty, empty) = (TypeName::from("invoice"), RecordKey::from(""));
    let crlf = WriteOpts {
        idempotency_key: Some("retry-1\r\nx-evil: 1".into()),
        ..WriteOpts::default()
    };
    let answers = [
        c.get(&who, &ty, get("")).await.map(|_| ()),
        c.get(&who, &TypeName::from(""), get("INV-1"))
            .await
            .map(|_| ()),
        c.retire(&who, &ty, &empty, WriteOpts::default())
            .await
            .map(|_| ()),
        c.upsert(&who, &ty, &empty, patch(&[]), WriteOpts::default())
            .await
            .map(|_| ()),
        c.unlink(
            &who,
            &ty,
            &"INV-1".into(),
            &"partner".into(),
            &empty,
            WriteOpts::default(),
        )
        .await
        .map(|_| ()),
        c.accept(&who, &"".into()).await.map(|_| ()),
        c.upsert(&who, &ty, &"INV-1".into(), patch(&[]), crlf.clone())
            .await
            .map(|_| ()),
        c.retire(&who, &ty, &"INV-1".into(), crlf).await.map(|_| ()),
    ];
    for (i, a) in answers.into_iter().enumerate() {
        assert!(
            matches!(
                a,
                Err(Error::Refused {
                    field: None,
                    reason: Refusal::Invalid { .. },
                    ..
                })
            ),
            "case {i}: {a:?}"
        );
    }
    assert_eq!(taken.load(Ordering::SeqCst), 0, "nothing was sent");
}

/// An executor that answers `null`, holding its first call until it is
/// let go.
#[derive(Default)]
struct Null {
    ran: AtomicUsize,
    go: std::sync::atomic::AtomicBool,
}

#[async_trait::async_trait]
impl lakelands_api::seam::VerbExecutor for Null {
    fn name(&self) -> &str {
        "null"
    }

    async fn execute(
        &self,
        _: &lakelands_api::seam::VerbInvocation,
    ) -> lakelands_api::Result<serde_json::Value> {
        self.ran.fetch_add(1, Ordering::SeqCst);
        while !self.go.load(Ordering::SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        Ok(serde_json::Value::Null)
    }
}

/// An executor's answer of `null` comes back over the wire as an answer:
/// the call and its retry under its key are `applied` with `"output":
/// null`. Sent again while the executor still runs, the call is 409
/// `unanswered`, with the door's advice.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_of_null_comes_back_and_a_call_still_running_is_409() {
    let null = Arc::new(Null::default());
    let seams = lakelands_api::seam::Seams {
        engines: vec![Arc::new(lakelands_engine_mem::MemoryOpener::new())],
        executors: vec![null.clone()],
        ..Default::default()
    };
    let location = lakelands_api::Location::memory("nulls");
    let create = lakelands_api::engine::OpenMode::Create;
    let store = lakelands_store::open(location, seams, create)
        .await
        .unwrap();
    let lake = store.lake().clone();
    let cat = store.catalog(WriteContext::default());
    for d in [
        json!({"declare": "type", "name": "job", "fields": [{"name": "n", "type": {"kind": "text"}}]}),
        json!({"declare": "verb", "name": "dispatch", "on": "job", "risk": "low",
               "effect": "external", "executor": "null"}),
    ] {
        cat.declare(&owner(&lake), serde_json::from_value(d).unwrap())
            .await
            .unwrap();
    }
    let (job, a) = (TypeName::from("job"), RecordKey::from("a"));
    let opts = WriteOpts::default();
    cat.upsert(&owner(&lake), &job, &a, patch(&[("n", json!("x"))]), opts)
        .await
        .unwrap();
    let (addr, keys) = common::serve(store).await;
    let remote = Arc::new(common::remote(addr, &lake, keys));
    let call = || {
        let remote = remote.clone();
        let lake = lake.clone();
        async move {
            let opts = WriteOpts {
                idempotency_key: Some("once".into()),
                ..WriteOpts::default()
            };
            let c = remote.catalog(WriteContext::default());
            let (verb, a) = ("dispatch".into(), RecordKey::from("a"));
            c.call(&owner(&lake), &verb, Some(&a), patch(&[]), opts)
                .await
        }
    };
    let first = tokio::spawn(call());
    while null.ran.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let request = format!(
        "POST /lakes/{lake}/verbs/dispatch/a HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\
         authorization: Bearer k-owner\r\nidempotency-key: once\r\n\
         content-type: application/json\r\ncontent-length: 2\r\n\r\n{{}}"
    );
    s.write_all(request.as_bytes()).await.unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).await.unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert!(head.starts_with("HTTP/1.1 409"), "{head}");
    assert_eq!(body["reason"]["refusal"], "unanswered", "{body}");
    let todo = "a retry under this key runs nothing: if the call's executor is still running";
    assert!(body["todo"].as_str().unwrap().starts_with(todo), "{body}");
    null.go.store(true, Ordering::SeqCst);
    let first = first.await.unwrap().unwrap();
    assert!(
        matches!(&first, lakelands_api::Outcome::Applied { output: Some(o), .. } if o.is_null()),
        "{first:?}"
    );
    let mut replay = first.clone();
    if let lakelands_api::Outcome::Applied { replayed, .. } = &mut replay {
        *replayed = true;
    }
    assert_eq!(call().await.unwrap(), replay, "the retry answers the first");
    assert_eq!(null.ran.load(Ordering::SeqCst), 1, "run once");
}

/// An ingest's delivery id goes over the wire and comes back in each
/// window's answer; an empty one is refused as the store refuses it
/// (lakelands#1153).
#[tokio::test(flavor = "multi_thread")]
async fn an_ingests_delivery_id_goes_over_the_wire() {
    use lakelands_api::write::IngestOpts;
    let store = common::memory_lake("finance", Limits::default()).await;
    let (addr, keys) = common::serve(store.clone()).await;
    let remote: Arc<dyn LakeStore> = Arc::new(common::remote(addr, store.lake(), keys));
    let f = setup(store.clone()).await;
    let record = |key: &str| SourceRecord {
        source: None,
        upstream: None,
        ty: "invoice".into(),
        key: RecordKey::from(key),
        fields: patch(&[("amount", json!("1.00"))]),
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: None,
        by: None,
    };
    let (bank, who) = (SourceId::from("bank"), &f.cast.importer);
    let remote = remote.catalog(WriteContext::default());
    let opts = |d: &str| IngestOpts {
        delivery: Some(d.into()),
        ..IngestOpts::default()
    };
    let said = lakelands_api::ingest_all_with(
        remote.as_ref(),
        who,
        &bank,
        opts("batch-7"),
        vec![record("D-1")],
    );
    let windows = said.await.unwrap();
    assert!(
        windows
            .iter()
            .all(|w| w.delivery.as_ref().map(|d| d.as_str()) == Some("batch-7")),
        "{windows:?}"
    );
    let said =
        lakelands_api::ingest_all_with(remote.as_ref(), who, &bank, opts(""), vec![record("D-2")]);
    let refused = said.await.unwrap_err();
    assert!(refused.to_string().contains("delivery id"), "{refused}");
}

/// A key store in memory, each key its id's bytes repeated.
#[derive(Default)]
struct Held(std::sync::Mutex<Vec<(SourceId, lakelands_api::id::KeyId, bool)>>);

impl Held {
    fn made(&self, source: &SourceId, apart: bool) -> lakelands_api::id::KeyId {
        let mut held = self.0.lock().unwrap();
        let id = lakelands_api::id::KeyId::from(format!("k{}", held.len()));
        held.push((source.clone(), id.clone(), apart));
        id
    }
}

impl lakelands_api::seam::KeyStore for Held {
    fn create(
        &self,
        _: &LakeId,
        source: &SourceId,
    ) -> lakelands_api::Result<lakelands_api::id::KeyId> {
        Ok(self.made(source, false))
    }
    fn key(
        &self,
        _: &LakeId,
        source: &SourceId,
        id: &lakelands_api::id::KeyId,
    ) -> lakelands_api::Result<Option<lakelands_api::seam::DataKey>> {
        let held = self.0.lock().unwrap();
        let found = held.iter().any(|(s, i, _)| s == source && i == id);
        Ok(found.then(|| lakelands_api::seam::DataKey([id.as_str().len() as u8; 32])))
    }
    fn destroy(&self, _: &LakeId, source: &SourceId) -> lakelands_api::Result<()> {
        self.0.lock().unwrap().retain(|(s, _, _)| s != source);
        Ok(())
    }
    fn ids(
        &self,
        _: &LakeId,
        source: &SourceId,
    ) -> lakelands_api::Result<Vec<lakelands_api::id::KeyId>> {
        let held = self.0.lock().unwrap();
        let versions = held.iter().filter(|(s, _, apart)| s == source && !apart);
        Ok(versions.map(|(_, i, _)| i.clone()).collect())
    }
    fn create_apart(
        &self,
        _: &LakeId,
        source: &SourceId,
    ) -> lakelands_api::Result<lakelands_api::id::KeyId> {
        Ok(self.made(source, true))
    }
}

/// An ingest's `sealed_apart` goes over the wire: the events of an ingest
/// through the remote catalog that asks it name a key apart in `sealed`
/// (lakelands#1214).
#[tokio::test(flavor = "multi_thread")]
async fn an_ingests_sealed_apart_goes_over_the_wire() {
    use lakelands_api::engine::OpenMode;
    use lakelands_api::event::EventBody;
    use lakelands_api::ontology::{FieldDecl, StorageKind};
    use lakelands_api::seam::Seams;
    use lakelands_api::write::IngestOpts;
    use lakelands_conformance::fixture::{self as fx, Lake};
    let keys = Arc::new(Held::default());
    let seams = Seams {
        engines: vec![Arc::new(lakelands_engine_mem::MemoryOpener::new())],
        keys: Some(keys.clone()),
        ..Seams::default()
    };
    let location = lakelands_api::Location::memory("apart");
    let store = lakelands_store::open(location, seams, OpenMode::Create)
        .await
        .expect("the lake opens");
    let name = FieldDecl {
        erasable: true,
        ..fx::sourced("name", StorageKind::Text)
    };
    let id = FieldDecl {
        required: true,
        ..fx::sourced("id", StorageKind::Text)
    };
    let person = lakelands_api::ontology::TypeDecl {
        key: vec!["id".into()],
        ..fx::type_decl("person", vec![id, name])
    };
    Lake::of(store.as_ref()).declare(person).await.unwrap();
    let (addr, api_keys) = common::serve(store.clone()).await;
    let remote = common::remote(addr, store.lake(), api_keys);
    let remote = remote.catalog(WriteContext::default());
    let crm = SourceId::from("crm");
    let p = |k: &str| fx::source_record("person", k, json!({"id": k, "name": "Ada"}));
    let head = store.head().await.unwrap();
    let ingest = async |apart: bool, k: &str| {
        let opts = IngestOpts {
            sealed_apart: apart,
            ..IngestOpts::default()
        };
        let own = owner(store.lake());
        lakelands_api::ingest_all_with(remote.as_ref(), &own, &crm, opts, vec![p(k)])
            .await
            .unwrap();
    };
    ingest(false, "p1").await;
    ingest(true, "p2").await;
    let events = fx::events_after(store.as_ref(), head).await.unwrap();
    let apart: Vec<_> = (events.iter())
        .filter(|e| matches!(e.body, EventBody::RecordIngested { .. }))
        .map(|e| e.sealed.as_ref().map(|s| s.apart.len()))
        .collect();
    assert_eq!(apart, [Some(0), Some(1)], "{events:?}");
}

/// An ingest's `commit_window` goes over the wire: four records asked in
/// windows of 2 answer two windows, and a window of 0 is refused on the
/// option, naming the lake's ceiling (lakelands#1496).
#[tokio::test(flavor = "multi_thread")]
async fn an_ingests_commit_window_goes_over_the_wire() {
    use lakelands_api::ontology::StorageKind;
    use lakelands_conformance::fixture::{self as fx, Lake};
    let store = common::memory_lake("window", Limits::default()).await;
    let feed = fx::type_decl("feed", vec![fx::sourced("body", StorageKind::Text)]);
    Lake::of(store.as_ref()).declare(feed).await.unwrap();
    let (addr, keys) = common::serve(store.clone()).await;
    let remote = common::remote(addr, store.lake(), keys);
    let remote = remote.catalog(WriteContext::default());
    let own = owner(store.lake());
    let ingest = async |window: u32| {
        let opts = IngestOpts {
            commit_window: Some(window),
            ..IngestOpts::default()
        };
        let records = (0..4)
            .map(|i| fx::source_record("feed", &format!("k{i}"), json!({"body": "x"})))
            .collect();
        lakelands_api::ingest_all_with(remote.as_ref(), &own, &"wire".into(), opts, records).await
    };
    let windows = ingest(2).await.expect("the ingest is committed");
    assert_eq!(windows.len(), 2, "{windows:?}");
    let max = Limits::default().commit_window_max;
    let err = ingest(0).await.expect_err("a window of 0 is refused");
    assert!(
        matches!(&err, Error::Refused { field: Some(f), .. } if f == "commit_window")
            && matches!(err.case(), Some(Said { case: Case::LimitRange { max: m }, .. }) if *m == max),
        "{err:?}"
    );
}

/// A served lake that takes the type `feed`, and the client of it.
async fn held_windows(lake: &str) -> (Arc<dyn LakeStore>, RemoteLake) {
    use lakelands_api::ontology::StorageKind;
    use lakelands_conformance::fixture::{self as fx, Lake};
    let store = common::memory_lake(lake, Limits::default()).await;
    let feed = fx::type_decl("feed", vec![fx::sourced("body", StorageKind::Text)]);
    Lake::of(store.as_ref()).declare(feed).await.unwrap();
    let (addr, keys) = common::serve(store.clone()).await;
    let remote = common::remote(addr, store.lake(), keys);
    (store, remote)
}

/// The options of a call of the held window `w` that ends in `end`.
fn window(end: WindowEnd) -> IngestOpts {
    let id = WindowId("w".into());
    IngestOpts {
        window: Some(IngestWindow { id, end }),
        ..IngestOpts::default()
    }
}

/// `records`, sent into the window `w` from the source `wire`, and what the
/// call answered.
async fn held(
    store: &dyn LakeStore,
    end: WindowEnd,
    keys: &[&str],
) -> lakelands_api::Result<Vec<Committed>> {
    use lakelands_conformance::fixture as fx;
    let records = (keys.iter())
        .map(|k| fx::source_record("feed", k, json!({"body": "x"})))
        .collect();
    let (catalog, own) = (store.catalog(WriteContext::default()), owner(store.lake()));
    let source = SourceId::from("wire");
    lakelands_api::ingest_all_with(catalog.as_ref(), &own, &source, window(end), records).await
}

/// Whether a call was refused as one of a window that is not held.
fn unheld(said: &lakelands_api::Result<Vec<Committed>>) -> bool {
    let case = said.as_ref().err().and_then(Error::case);
    matches!(case, Some(said) if said.case == Case::IngestWindowUnknown)
}

/// A held window goes over the wire, its id and its end each in its own
/// parameter: an `open` and a `hold` answer nothing and move no head, the
/// `commit` answers one window of all their records, and an `abandon`
/// leaves nothing to commit (lakelands#2201).
#[tokio::test(flavor = "multi_thread")]
async fn a_held_window_goes_over_the_wire() {
    let (store, remote) = held_windows("held").await;
    let head = store.head().await.unwrap();
    for (end, keys) in [
        (WindowEnd::Open, ["k0", "k1"]),
        (WindowEnd::Hold, ["k2", "k3"]),
    ] {
        let said = held(&remote, end, &keys).await.expect("staged");
        assert!(said.is_empty(), "{end:?}: {said:?}");
    }
    assert_eq!(store.head().await.unwrap(), head, "staged alone");
    let said = held(&remote, WindowEnd::Commit, &["k4"]).await;
    let said = said.expect("committed");
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].records, 5, "{said:?}");

    let head = store.head().await.unwrap();
    for (end, keys) in [(WindowEnd::Open, &["k5"][..]), (WindowEnd::Abandon, &[])] {
        let said = held(&remote, end, keys)
            .await
            .expect("staged, then dropped");
        assert!(said.is_empty(), "{end:?}: {said:?}");
    }
    let said = held(&remote, WindowEnd::Commit, &[]).await;
    assert!(unheld(&said), "it was abandoned: {said:?}");
    assert_eq!(store.head().await.unwrap(), head, "nothing landed");
}

/// The records a test sends one by one.
struct Sent(tokio::sync::mpsc::Receiver<SourceRecord>);

impl futures_core::Stream for Sent {
    type Item = lakelands_api::Result<SourceRecord>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.0.poll_recv(cx).map(|r| r.map(Ok))
    }
}

/// A caller that drops the answer to a window's `commit` while it still
/// sends has sent no whole window: the body is cut off, not ended, so the
/// server drops what was staged and appends nothing (lakelands#2201).
#[tokio::test(flavor = "multi_thread")]
async fn a_commit_whose_answer_is_dropped_midway_lands_nothing() {
    use lakelands_conformance::fixture as fx;
    let (store, remote) = held_windows("dropped").await;
    let said = held(&remote, WindowEnd::Open, &["k0"]).await;
    assert!(said.expect("staged").is_empty());
    let head = store.head().await.unwrap();

    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let (catalog, own) = (remote.catalog(WriteContext::default()), owner(store.lake()));
    let records = Box::pin(Sent(rx));
    let answer = catalog
        .ingest_with(&own, &"wire".into(), window(WindowEnd::Commit), records)
        .await
        .expect("the call is taken");
    let k1 = fx::source_record("feed", "k1", json!({"body": "x"}));
    tx.send(k1).await.unwrap();
    drop(answer);
    tx.closed().await;

    let ended = async {
        while !unheld(&held(store.as_ref(), WindowEnd::Hold, &[]).await) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    let wait = std::time::Duration::from_secs(30);
    tokio::time::timeout(wait, ended)
        .await
        .expect("the window is dropped");
    // A commit takes its window before it appends: give one the time to.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(store.head().await.unwrap(), head, "nothing landed");
}

/// A change to records goes over `schema/plan`, `schema/enact`, `proposals`
/// and `proposals/{id}/accept_planned` as the server reads it: the plan the
/// client returns is the plan the served store makes, the change enacted
/// against its id is made, a stale id is refused `plan_stale`, and a
/// proposal of the change comes back whole (081).
#[tokio::test(flavor = "multi_thread")]
async fn a_change_to_records_is_planned_enacted_and_accepted_over_the_wire() {
    use lakelands_api::expr::Condition;
    use lakelands_api::write::{Change, ChangeTo, Outcome, ProposalFilter, ProposedWrite};
    let store = common::memory_lake("finance", Limits::default()).await;
    let (addr, keys) = common::serve(store.clone()).await;
    let remote: Arc<dyn LakeStore> = Arc::new(common::remote(addr, store.lake(), keys));
    let f = setup(store.clone()).await;
    let (clerk, reviewer) = (&f.cast.clerk, &f.cast.owner);
    let (near, far) = (remote.catalog(WriteContext::default()), &f.catalog);
    let write = |k: &'static str, status: &'static str| {
        let (far, who) = (far.clone(), clerk.clone());
        async move {
            let at = (&TypeName::from("invoice"), &RecordKey::from(k));
            let put = far.upsert(
                &who,
                at.0,
                at.1,
                patch(&[("status", json!(status))]),
                Default::default(),
            );
            put.await.unwrap();
        }
    };
    for k in ["INV-1", "INV-2"] {
        write(k, "open").await;
    }
    let change = Change::Records {
        ty: "invoice".into(),
        filter: Box::new(Condition::from("status = 'open'")),
        to: ChangeTo::Set(patch(&[("status", json!("late"))])),
        only: BTreeMap::new(),
        skip_restricted: false,
    };

    let planned = near.plan(clerk, change.clone()).await.unwrap().data;
    let served = far.plan(clerk, change.clone()).await.unwrap().data;
    assert_eq!(planned, served);
    let records = planned.records.as_deref().expect("a plan of records");
    assert_eq!(records.selected, 2);

    // A proposal of the change comes back whole, and lists as kind records.
    let proposed = ProposedWrite::Records {
        ty: "invoice".into(),
        filter: Condition::from("status = 'open'"),
        to: ChangeTo::Set(patch(&[("status", json!("late"))])),
        only: BTreeMap::new(),
        skip_restricted: false,
        plan: Box::default(),
    };
    let Outcome::Proposed { proposal, .. } = near
        .propose(clerk, proposed, "mark them late".into())
        .await
        .unwrap()
    else {
        panic!("a change to records is proposed whole");
    };
    let listed = near.proposals(reviewer, ProposalFilter::default()).await;
    let held = listed.unwrap().data.into_iter().find(|p| p.id == proposal);
    // The store answers `skip_restricted` for the proposer, as it holds it.
    let mut held = held.and_then(|p| p.write).and_then(|w| w.change());
    if let Some(Change::Records {
        skip_restricted, ..
    }) = &mut held
    {
        *skip_restricted = false;
    }
    assert_eq!(held, Some(change.clone()));

    // A selected record changed after the plan: stale, appended nothing.
    write("INV-2", "paid").await;
    let head = store.head().await.unwrap();
    let stale = near
        .accept_planned(reviewer, &proposal, &planned.report_id)
        .await;
    assert!(matches!(stale, Err(Error::Refused { .. })), "{stale:?}");
    assert_eq!(store.head().await.unwrap(), head);

    let planned = near.plan(clerk, change.clone()).await.unwrap().data;
    near.accept_planned(reviewer, &proposal, &planned.report_id)
        .await
        .unwrap();
    let again = near.plan(clerk, change.clone()).await.unwrap().data;
    assert_eq!(again.records.as_deref().map(|r| r.selected), Some(0));

    // And enacted directly against a plan's id.
    write("INV-3", "open").await;
    let planned = near.plan(clerk, change.clone()).await.unwrap().data;
    near.enact(clerk, change.clone(), &planned.report_id)
        .await
        .unwrap();
    let after = far
        .get(clerk, &"invoice".into(), get("INV-3"))
        .await
        .unwrap()
        .data;
    assert_eq!(after.fields["status"], json!("late"));
    let stale = near.enact(clerk, change, &planned.report_id).await;
    assert!(matches!(stale, Err(Error::Refused { .. })), "{stale:?}");
}

/// A struct written as a sequence, where an answer is read, is not the
/// contract's: `Unavailable`, naming the lake, and never the address or
/// the key (record 110).
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_whose_struct_is_a_sequence_is_not_the_contracts() {
    let (addr, _) = fake(vec![(200, "application/json", "[]".into())]).await;
    let lake = LakeId::from("finance");
    let remote = common::remote(addr, &lake, keys(&["owner"]));
    let c = remote.catalog(WriteContext::default());
    let e = c
        .get(&owner(&lake), &"invoice".into(), get("INV-1"))
        .await
        .unwrap_err();
    let Error::Unavailable { situation } = &e else {
        panic!("expected unavailable, got {e:?}");
    };
    let message = situation.to_string();
    assert!(
        message.contains("the REST door of lake `finance`"),
        "{message}"
    );
    assert!(
        !message.contains(&addr.to_string()) && !message.contains("INV"),
        "{message}"
    );
    assert!(!message.contains("k-owner"), "{message}");
}

/// A write's `by` crosses the wire (133): the server is sent it and
/// answers the key it wrote under, on the first send and on a replay.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_by_a_uniqueness_crosses_the_wire() {
    let store = common::memory_lake("addressed", Limits::default()).await;
    let lake = store.lake().clone();
    let decl = json!({"declare": "type", "name": "acct",
        "fields": [{"name": "code", "type": {"kind": "text"}, "authority": "shared"}],
        "unique": [{"name": "by_code", "fields": ["code"]}]});
    let cat = store.catalog(WriteContext::default());
    cat.declare(&owner(&lake), serde_json::from_value(decl).unwrap())
        .await
        .unwrap();
    let (addr, keys) = common::serve(store).await;
    let remote = common::remote(addr, &lake, keys);
    let cat = remote.catalog(WriteContext::default());
    let (ty, who) = (TypeName::from("acct"), owner(&lake));
    let code = patch(&[("code", json!("A"))]);
    let by = WriteOpts {
        by: Some("by_code".into()),
        ..WriteOpts::default()
    };
    let held = RecordKey::from("h1");
    cat.upsert(&who, &ty, &held, code.clone(), WriteOpts::default())
        .await
        .unwrap();
    let again = WriteOpts {
        idempotency_key: Some("once".into()),
        ..by
    };
    let other = RecordKey::from("h2");
    for _ in 0..2 {
        let answer = cat
            .upsert(&who, &ty, &other, code.clone(), again.clone())
            .await
            .unwrap();
        let Outcome::Applied { key, .. } = answer else {
            panic!("applied: {answer:?}");
        };
        assert_eq!(key, Some(held.clone()));
    }
    // An ingest line's `by` crosses too: it writes the record that holds
    // the values, and makes none under its own key.
    let line = SourceRecord {
        source: None,
        upstream: None,
        ty: ty.clone(),
        key: "h3".into(),
        fields: code,
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: None,
        by: Some("by_code".into()),
    };
    let stream = lakelands_door_checks::stream::of(vec![line]);
    let mut commits = cat
        .ingest(&who, &SourceId::from("bank"), stream)
        .await
        .expect("the ingest starts");
    for commit in lakelands_door_checks::stream::collect(&mut commits).await {
        commit.expect("the line is committed");
    }
    let made = cat.get(&who, &ty, get("h3")).await;
    assert!(made.is_err(), "{made:?}");
}

/// Each refusal of an address reaches the client as the case the server's
/// store answers (133).
#[tokio::test(flavor = "multi_thread")]
async fn each_refusal_of_an_address_crosses_the_wire() {
    let store = common::memory_lake("unaddressed", Limits::default()).await;
    let lake = store.lake().clone();
    let (addr, keys) = common::serve(store.clone()).await;
    let remote = common::remote(addr, &lake, keys);
    let cat = remote.catalog(WriteContext::default());
    let near = store.catalog(WriteContext::default());
    let (ty, who) = (TypeName::from("acct"), owner(&lake));
    let declare = |unique: serde_json::Value| {
        serde_json::from_value::<lakelands_api::write::Declaration>(
            json!({"declare": "type", "name": "acct",
            "fields": [{"name": "code", "type": {"kind": "text"}},
                       {"name": "mail", "type": {"kind": "text"}}],
            "unique": unique}),
        )
        .unwrap()
    };
    let unique = json!([{"name": "by_code", "fields": ["code"]},
                        {"name": "by_mail", "fields": ["mail"]}]);
    let said = |e: Error| serde_json::to_value(&e).unwrap().to_string();
    let plain = WriteOpts::default;
    cat.declare(&who, declare(json!([]))).await.unwrap();
    for key in ["h1", "h2"] {
        let code = patch(&[("code", json!("A"))]);
        cat.upsert(&who, &ty, &key.into(), code, plain())
            .await
            .unwrap();
    }
    let there = cat
        .declare(&who, declare(unique.clone()))
        .await
        .unwrap_err();
    let here = near
        .declare(&who, declare(unique.clone()))
        .await
        .unwrap_err();
    assert!(said(there.clone()).contains("unique_left_broken"));
    assert_eq!(said(there), said(here));
    cat.retire(&who, &ty, &"h2".into(), plain()).await.unwrap();
    cat.declare(&who, declare(unique)).await.unwrap();
    let mail = patch(&[("mail", json!("b@x"))]);
    cat.upsert(&who, &ty, &"h4".into(), mail, plain())
        .await
        .unwrap();

    let by = || WriteOpts {
        by: Some("by_code".into()),
        ..plain()
    };
    let refused = [
        ("h3", patch(&[("mail", json!("c@x"))]), "address_incomplete"),
        ("h1", patch(&[("code", json!("Z"))]), "candidate_held"),
        (
            "h9",
            patch(&[("code", json!("A")), ("mail", json!("b@x"))]),
            "unique_held",
        ),
    ];
    for (key, fields, code) in refused {
        let key = RecordKey::from(key);
        let there = cat.upsert(&who, &ty, &key, fields.clone(), by()).await;
        let here = near.upsert(&who, &ty, &key, fields, by()).await;
        let there = said(there.unwrap_err());
        assert!(there.contains(code), "{there}");
        assert_eq!(there, said(here.unwrap_err()));
    }
    let there = cat.retire(&who, &ty, &"h1".into(), by()).await;
    let here = near.retire(&who, &ty, &"h1".into(), by()).await;
    let there = said(there.unwrap_err());
    assert!(there.contains("by_on_unaddressed"), "{there}");
    assert_eq!(there, said(here.unwrap_err()));
}

/// The ask to admit breaches crosses the wire, and so do the names (059).
#[tokio::test(flavor = "multi_thread")]
async fn an_admitted_breach_is_asked_and_named_over_the_wire() {
    let store = common::memory_lake("breaches", Limits::default()).await;
    let lake = store.lake().clone();
    let (addr, keys) = common::serve(store.clone()).await;
    let remote = common::remote(addr, &lake, keys);
    let cat = remote.catalog(WriteContext::default());
    let (ty, who) = (TypeName::from("bill"), owner(&lake));
    let declared = json!({"declare": "type", "name": "bill",
        "fields": [{"name": "paid", "type": {"kind": "number"}}],
        "constraints": [{"name": "small", "holds": "paid <= 10", "at_ingest": "admit"}]});
    let declared = serde_json::from_value(declared).unwrap();
    cat.declare(&who, declared).await.unwrap();
    let paid = || patch(&[("paid", json!(11))]);
    let plain = WriteOpts::default();
    let refused = cat.upsert(&who, &ty, &"b1".into(), paid(), plain).await;
    let refused = serde_json::to_value(refused.unwrap_err()).unwrap();
    assert!(refused.to_string().contains("constraint_broken"));
    let ask = WriteOpts {
        admit_breaches: true,
        ..WriteOpts::default()
    };
    let landed = cat.upsert(&who, &ty, &"b1".into(), paid(), ask).await;
    let landed = serde_json::to_value(landed.unwrap()).unwrap();
    assert_eq!(landed["breaches"], json!(["small"]), "{landed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preflights_value_types_cross_the_wire() {
    use lakelands_api::ontology::{StorageKind, ValueTypeDecl};
    use lakelands_conformance::fixture::{self as fx, Lake};
    let store = common::memory_lake("finance", Limits::default()).await;
    let state = fx::field("state", StorageKind::Text);
    let bill = fx::type_decl("bill", vec![state.clone()]);
    Lake::of(store.as_ref()).declare(bill).await.unwrap();
    let (addr, keys) = common::serve(store.clone()).await;
    let remote = common::remote(addr, store.lake(), keys).catalog(WriteContext::default());
    // A fill only a value type new to the lake accepts.
    let status = ValueTypeDecl {
        one_of: vec!["paid".into()],
        ..fx::value_type("status", StorageKind::Text)
    };
    let mut due = fx::field("due", StorageKind::Text);
    due.ty.value_type = Some("status".into());
    due.initial = Some(json!("paid"));
    let mut to = fx::migration(fx::type_decl("bill", vec![state, due]));
    to.fill = vec!["due".into()];
    let who = owner(store.lake());
    let with = remote.migrate_with(&who, vec![status], to.clone()).await;
    with.expect("the value type reaches the store");
    let without = remote.migrate(&who, to).await;
    without.expect_err("no value type named `status`");
}
