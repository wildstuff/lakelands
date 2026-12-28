//! Record writes queued as batches on the memory engine probed: a batch
//! whose fold fails, a job that panics while it is decided, a batch that
//! panics in its fold, one whose tell panics after its append, one whose
//! panic escapes the turn with an entry queued behind it, a lake let go
//! on its answer and opened again, or while a write whose caller left is
//! embedded, a write computed outside the store,
//! and a write a backing computes whose fold fails with writes queued
//! behind it (lakelands#1332, lakelands#1313); and a change judged by
//! records that cannot be read.

#[path = "batched/mod.rs"]
mod batched;
mod probed;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use lakelands_api::engine::OpenMode;
use lakelands_api::error::{Case, Situation};
use lakelands_api::event::{Event, EventBody};
use lakelands_api::read::{Get, ReadAt};
use lakelands_api::seam::{EmbedBackend, FunctionBacking, FunctionCall, Seams};
use lakelands_api::write::{Declaration, Outcome, ProposedWrite, Recompute};
use lakelands_api::{LakeStore, Location, Position, Result, WriteContext};
use lakelands_engine_mem::MemoryOpener;
use lakelands_store::batch::{Asked, Write};
use probed::{Probe, ProbedOpener};
use serde_json::{Value, json};

/// The lakes of the memory engine, probed by `probe`.
fn probed(probe: &Arc<Probe>) -> batched::Place {
    let opener = Arc::new(ProbedOpener(MemoryOpener::new(), probe.clone()));
    Arc::new(move |lake, _| {
        let seams = Seams {
            engines: vec![opener.clone()],
            ..Seams::default()
        };
        (Location::memory(lake), seams)
    })
}

/// The keys of the items upserted in `store`'s log after `from`.
async fn items(store: &dyn LakeStore, from: Position) -> Vec<String> {
    let key = |e: &Event| match &e.body {
        EventBody::RecordUpserted { ty, key, .. } if ty.as_str() == "item" && e.position > from => {
            Some(key.to_string())
        }
        _ => None,
    };
    batched::log(store).await.iter().filter_map(key).collect()
}

fn applied(answer: &Result<Outcome>) {
    assert!(matches!(answer, Ok(Outcome::Applied { .. })), "{answer:?}");
}

fn stopped(answer: &Result<Outcome>) {
    let s = batched::situation(answer);
    assert!(matches!(s, Some(Situation::Stopped { .. })), "{answer:?}");
}

/// Whether `key` reads as an item of the lake.
async fn reads(store: &dyn LakeStore, lake: &str, key: &str) -> bool {
    let get = Get {
        key: key.into(),
        with_meta: false,
        at: ReadAt::default(),
        params: Default::default(),
    };
    let who = batched::owner(lake, "owner");
    let cat = store.catalog(WriteContext::default());
    cat.get(&who, &"item".into(), get).await.is_ok()
}

/// A backing that counts its calls.
#[derive(Default)]
struct Counting(AtomicUsize);

#[async_trait]
impl FunctionBacking for Counting {
    fn kind(&self) -> &str {
        "counting"
    }

    async fn call(&self, _: &FunctionCall) -> lakelands_api::Result<Value> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(json!(7))
    }
}

/// Lakes on the probed memory engine, `counting` bound as their backing,
/// and what makes the next fold fail.
fn place(counting: Arc<Counting>) -> (batched::Place, impl Fn()) {
    let probe = Arc::new(Probe::default());
    let opener = Arc::new(ProbedOpener(MemoryOpener::new(), probe.clone()));
    let place: batched::Place = Arc::new(move |lake, _| {
        let seams = Seams {
            engines: vec![opener.clone()],
            backings: vec![counting.clone()],
            ..Seams::default()
        };
        (Location::memory(lake), seams)
    });
    (place, move || {
        *probe.refuse_commit.lock().unwrap() = Some(1)
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_whose_fold_fails_answers_each_job_at_its_own_position() {
    let (place, refuse) = place(Arc::default());
    batched::a_batch_whose_fold_fails_answers_each_job_at_its_own_position(
        &place, "folds", &refuse,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backed_write_whose_fold_failed_is_caught_up_alone() {
    let counting = Arc::new(Counting::default());
    let (place, refuse) = place(counting.clone());
    let handed = || counting.0.load(Ordering::SeqCst);
    batched::a_backed_write_whose_fold_failed_is_caught_up_alone(
        &place, "backed", &refuse, &handed,
    )
    .await;
}

/// A job that panics while it is decided is answered `Stopped` and leaves
/// nothing behind; the jobs decided before it are appended, and those
/// after it are decided again and written.
#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_panics_while_decided_is_stopped_and_the_rest_are_written() {
    let (probe, name) = (Arc::new(Probe::default()), "decide-panics");
    let batched::Opened { store, batches, .. } =
        batched::opened(&probed(&probe), name, 0, None).await;
    let head = store.head().await.expect("a head");
    *probe.panic_get.lock().unwrap() = Some(("item".into(), "boom".into()));
    let (a, boom, c) = (
        batched::upsert(name, "a", 1),
        batched::upsert(name, "boom", 2),
        batched::upsert(name, "c", 3),
    );
    let answers = batches.write(vec![a, boom, c]).await;
    applied(&answers[0]);
    stopped(&answers[1]);
    applied(&answers[2]);
    assert_eq!(items(store.as_ref(), head).await, ["a", "c"]);
    *probe.panic_get.lock().unwrap() = None;
    let again = batches.write(vec![batched::upsert(name, "boom", 2)]);
    applied(&again.await[0]);
    assert_eq!(items(store.as_ref(), head).await, ["a", "c", "boom"]);
    store.close().await.expect("the lake closes");
}

/// A batch whose fold panics, before the projection takes its commit or
/// after, answers every job `Stopped`, a refused one too; what landed is
/// folded by the next write and reads.
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_whose_fold_panics_answers_every_job_and_what_landed_is_folded() {
    for taken in [false, true] {
        let probe = Arc::new(Probe::default());
        let name = ["fold-panics", "fold-panics-taken"][taken as usize];
        let batched::Opened { store, batches, .. } =
            batched::opened(&probed(&probe), name, 0, None).await;
        let head = store.head().await.expect("a head");
        *probe.panic_commit.lock().unwrap() = Some((1, taken));
        let (a, b) = (batched::upsert(name, "a", 1), batched::upsert(name, "b", 2));
        let answers = batches.write(vec![a, batched::refused(name, "r"), b]).await;
        for answer in &answers {
            stopped(answer);
        }
        let after = batches.write(vec![batched::upsert(name, "c", 3)]);
        applied(&after.await[0]);
        assert_eq!(items(store.as_ref(), head).await, ["a", "b", "c"]);
        for key in ["a", "b", "c"] {
            assert!(reads(store.as_ref(), name, key).await, "{key} reads");
        }
        let more = batches.write(vec![batched::upsert(name, "d", 4)]);
        applied(&more.await[0]);
        store.close().await.expect("the lake closes");
    }
}

/// A panic that escapes the turn, a fold's and then the view's the
/// writer reloads from, answers its batch `Stopped`; the entry queued
/// behind it runs, and the lake writes on. A job that runs alone stands
/// between them, as record writes queued right behind are taken into the
/// batch and answered with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_panic_out_of_the_turn_hands_it_to_the_entry_behind() {
    let (probe, name) = (Arc::new(Probe::default()), "escapes");
    let batched::Opened { store, batches, .. } =
        batched::opened(&probed(&probe), name, 0, None).await;
    let head = store.head().await.expect("a head");
    let (entered, inside) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let mut once = Some((entered, wait));
    *probe.before_commit.lock().unwrap() = Some(Box::new(move |_| {
        if let Some((entered, wait)) = once.take() {
            entered.send(()).expect("the test waits");
            wait.recv().expect("the test releases");
        }
    }));
    let queue = |writes: Vec<Asked>| {
        let batches = batches.clone();
        tokio::spawn(async move { batches.write(writes).await })
    };
    let first = queue(vec![batched::upsert(name, "w", 0)]);
    tokio::task::spawn_blocking(move || inside.recv())
        .await
        .expect("the wait ends")
        .expect("the first write holds the turn");
    *probe.panic_commit.lock().unwrap() = Some((2, false));
    probe.then_view.store(true, Ordering::SeqCst);
    let queued = |n: usize| {
        let batches = batches.clone();
        async move {
            while batches.queued() < n {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    };
    let escapes = queue(vec![
        batched::upsert(name, "a", 1),
        batched::upsert(name, "b", 2),
    ]);
    queued(1).await;
    drop(batches.hold());
    queued(2).await;
    let behind = queue(vec![batched::upsert(name, "c", 3)]);
    queued(3).await;
    release.send(()).expect("the first write waits");
    applied(&first.await.expect("the first write ends")[0]);
    let escaped = escapes.await.expect("the batch ends");
    stopped(&escaped[0]);
    stopped(&escaped[1]);
    let behind = tokio::time::timeout(Duration::from_secs(60), behind).await;
    applied(&behind.expect("the entry behind runs").expect("it ends")[0]);
    assert_eq!(items(store.as_ref(), head).await, ["w", "a", "b", "c"]);
    let more = batches.write(vec![batched::upsert(name, "d", 4)]);
    applied(&more.await[0]);
    store.close().await.expect("the lake closes");
}

/// Record writes of two callers taken together, more events than a batch
/// holds, are written in two batches, and the first is answered before
/// the second is folded.
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_is_answered_before_the_next_is_folded() {
    let (probe, name) = (Arc::new(Probe::default()), "answered-first");
    let batched::Opened { store, batches, .. } =
        batched::opened(&probed(&probe), name, 0, Some(1)).await;
    let (entered, inside) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (mut commits, mut once) = (0, Some((entered, wait)));
    *probe.before_commit.lock().unwrap() = Some(Box::new(move |_| {
        commits += 1;
        if commits == 2
            && let Some((entered, wait)) = once.take()
        {
            entered.send(()).expect("the test waits");
            wait.recv().expect("the test releases");
        }
    }));
    let held = batches.hold();
    batched::until(|| batches.queued() == 0).await;
    let mut callers = Vec::new();
    for (n, key) in [(1, "a"), (2, "b")] {
        let (b, asked) = (batches.clone(), batched::upsert(name, key, n));
        callers.push(tokio::spawn(async move { b.write(vec![asked]).await }));
        batched::until(|| batches.queued() == n as usize).await;
    }
    let (second, first) = (callers.pop().expect("two"), callers.pop().expect("two"));
    drop(held);
    tokio::task::spawn_blocking(move || inside.recv())
        .await
        .expect("the wait ends")
        .expect("the second batch is folded");
    let first = tokio::time::timeout(Duration::from_secs(10), first).await;
    applied(
        &first
            .expect("the first is answered meanwhile")
            .expect("it ends")[0],
    );
    release.send(()).expect("the second batch waits");
    applied(&second.await.expect("the second ends")[0]);
    store.close().await.expect("the lake closes");
}

/// A lake its caller lets go as soon as a write is answered has let its
/// lease go: it opens again at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_lake_let_go_on_its_answer_opens_again() {
    let (opener, name) = (Arc::new(MemoryOpener::new()), "let-go");
    let seams = || Seams {
        engines: vec![opener.clone()],
        ..Seams::default()
    };
    let store = lakelands_store::open(Location::memory(name), seams(), OpenMode::Create);
    let store = store.await.expect("the lake opens");
    batched::declared(store.as_ref(), name).await;
    drop(store);
    for n in 0..50 {
        let store = lakelands_store::open(Location::memory(name), seams(), OpenMode::Write);
        let store = store.await.unwrap_or_else(|e| panic!("open {n}: {e:?}"));
        let (_, who, write, _) = batched::upsert(name, "a", n);
        let Write::Upsert(ty, key, patch) = write else {
            unreachable!("an upsert")
        };
        let cat = store.catalog(WriteContext::default());
        cat.upsert(&who, &ty, &key, patch, Default::default())
            .await
            .expect("the write applies");
        drop((cat, store));
    }
}

/// An embedder of the model `lengths` that tells it was asked and never
/// answers.
#[derive(Default)]
struct Hangs(tokio::sync::Notify);

#[async_trait]
impl EmbedBackend for Hangs {
    fn model(&self) -> &str {
        "lengths"
    }
    fn dimensions(&self) -> u32 {
        2
    }
    async fn embed(&self, _: &[String]) -> Result<Vec<Vec<f32>>> {
        self.0.notify_one();
        std::future::pending().await
    }
}

/// A write whose caller left while its embedding is made is no handle of
/// the caller's: a host that drops the store opens the lake again at once,
/// however long the backend takes, and that open makes the embedding
/// (lakelands#2367). Of each door that runs its write in a task.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_whose_caller_left_does_not_keep_the_lease() {
    let mut kept = Vec::new();
    for door in ["upsert", "alone", "accept", "accept_many"] {
        let place = probed(&Arc::default());
        let hangs = Arc::new(Hangs::default());
        let (location, mut seams) = place(door, 0);
        seams.embed = Some(hangs.clone());
        let opened = lakelands_store::batch::open(location, seams, OpenMode::Create);
        let (store, batches) = opened.await.expect("the lake opens");
        declare_doc(store.as_ref(), door).await;
        let cat = store.catalog(WriteContext::default());
        let (context, who, write, opts) = asked(door, "doc", "d", json!({"body": "text"}));
        let Write::Upsert(ty, key, patch) = write.clone() else {
            unreachable!("an upsert")
        };
        let mut proposals = Vec::new();
        if door.starts_with("accept") {
            let (ty, key, patch, opts) = (ty.clone(), key.clone(), patch.clone(), opts.clone());
            let upsert = ProposedWrite::Upsert {
                ty,
                key,
                patch,
                opts,
            };
            match cat.propose(&who, upsert, "why".into()).await {
                Ok(Outcome::Proposed { proposal, .. }) => proposals.push(proposal),
                other => panic!("{door}: not proposed: {other:?}"),
            }
        }
        let call = async {
            match door {
                "upsert" => drop(cat.upsert(&who, &ty, &key, patch, opts).await),
                "alone" => drop(batches.alone(context, (who.clone(), write, opts)).await),
                "accept" => drop(cat.accept(&who, &proposals[0]).await),
                _ => drop(cat.accept_many(&who, &proposals).await),
            }
        };
        tokio::select! {
            () = call => panic!("{door}: answered before its embedding was made"),
            () = hangs.0.notified() => (),
            () = tokio::time::sleep(Duration::from_secs(20)) => panic!("{door}: never embeds"),
        }
        drop((cat, batches, store));
        let (location, mut seams) = place(door, 0);
        seams.embed = Some(Arc::new(Lengths));
        match lakelands_store::open(location, seams, OpenMode::Write).await {
            Ok(store) => assert!(embedded(store.as_ref(), 1).await, "{door}: left unmade"),
            Err(e) => kept.push((door, e)),
        }
    }
    assert!(kept.is_empty(), "the lease is still held: {kept:?}");
}

/// An embedder whose vector is the text's length.
struct Lengths;

#[async_trait]
impl EmbedBackend for Lengths {
    fn model(&self) -> &str {
        "lengths"
    }
    fn dimensions(&self) -> u32 {
        2
    }
    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        Ok(texts.iter().map(|t| vec![t.len() as f32, 1.0]).collect())
    }
}

/// What `doc` has embedded and what it owes, per embedding field.
async fn due(store: &dyn LakeStore, ty: &lakelands_api::TypeName) -> Vec<(u64, u64)> {
    let covered = store.vector_coverage(ty).await.expect("coverage");
    covered.iter().map(|c| (c.embedded, c.due)).collect()
}

/// A writer's open reads no row of a type whose every record holds its
/// vector, and reads the one record that lacks its vector (lakelands#2232).
#[tokio::test(flavor = "multi_thread")]
async fn an_open_with_every_vector_held_reads_no_row_of_the_type() {
    let probe = Arc::new(Probe::default());
    let opener = Arc::new(ProbedOpener(MemoryOpener::new(), probe.clone()));
    let seams = |embed: Option<Arc<dyn EmbedBackend>>| Seams {
        engines: vec![opener.clone()],
        embed,
        ..Seams::default()
    };
    let (name, ty) = ("held", lakelands_api::TypeName::from("doc"));
    let who = batched::owner(name, "owner");
    let lengths: Option<Arc<dyn EmbedBackend>> = Some(Arc::new(Lengths));
    let open = |embed, mode| lakelands_store::open(Location::memory(name), seams(embed), mode);
    let store = open(lengths.clone(), OpenMode::Create)
        .await
        .expect("the lake opens");
    let doc = json!({"declare": "type", "name": "doc",
        "fields": [{"name": "body", "type": {"kind": "text"}},
                   {"name": "near", "type": {"kind": "vector", "dimensions": 2},
                    "authority": "derived", "embed": {"from": ["body"], "model": "lengths"}}]});
    let doc: Declaration = serde_json::from_value(doc).expect("a declaration");
    let cat = store.catalog(WriteContext::default());
    cat.declare(&who, doc).await.expect("`doc` is declared");
    for i in 0..100 {
        let patch = serde_json::from_value(json!({"body": format!("text {i}")})).expect("a patch");
        let key = format!("d{i:03}").into();
        cat.upsert(&who, &ty, &key, patch, Default::default())
            .await
            .expect("the write applies");
    }

    let mut seen = Vec::new();
    for _ in 0..200 {
        seen = due(store.as_ref(), &ty).await;
        if seen == [(100, 0)] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        seen,
        [(100, 0)],
        "every record is embedded before the reopen"
    );
    drop((cat, store));

    probe.asked.lock().unwrap().clear();
    probe.rows.lock().unwrap().clear();
    probe.gets.lock().unwrap().clear();
    let store = lakelands_store::open(
        Location::memory(name),
        seams(lengths.clone()),
        OpenMode::Write,
    );
    let store = store.await.expect("the lake opens again");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (rows, gets) = (
        probe.rows.lock().unwrap().clone(),
        probe.gets.lock().unwrap().clone(),
    );
    assert_eq!(
        (
            rows.get(&ty).copied().unwrap_or(0),
            gets.get(&ty).copied().unwrap_or(0)
        ),
        (0, 0),
        "a writer's open with every vector held reads no row of `doc`: scans {rows:?}, gets {gets:?}"
    );
    let scans = {
        let asked = probe.asked.lock().unwrap();
        let scanned = |a: &&probed::Asked| **a == probed::Asked::Scan(ty.clone());
        asked.iter().filter(scanned).count()
    };
    assert_eq!(
        scans, 0,
        "a writer's open with every vector held scans `doc` {scans} times"
    );
    drop(store);

    // The positive control: one record whose vector waits is found.
    let store = open(None, OpenMode::Write)
        .await
        .expect("the lake opens with no backend");
    let cat = store.catalog(WriteContext::default());
    let patch = serde_json::from_value(json!({"body": "the one owed"})).expect("a patch");
    cat.upsert(&who, &ty, &"owed".into(), patch, Default::default())
        .await
        .expect("the write applies");
    drop((cat, store));
    probe.rows.lock().unwrap().clear();
    probe.gets.lock().unwrap().clear();
    let store = open(lengths, OpenMode::Write)
        .await
        .expect("the lake opens with the backend");
    for _ in 0..200 {
        seen = due(store.as_ref(), &ty).await;
        if seen == [(101, 0)] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let gets = probe.gets.lock().unwrap().get(&ty).copied().unwrap_or(0);
    assert!(
        seen == [(101, 0)] && (1..=4).contains(&gets),
        "the open found the one record owed its vector and read only it, not the 101: \
         coverage {seen:?}, {gets} keys read"
    );
}

/// An open and a sweep that run past one page of records: 70 records with
/// no text come first and 70 owed ones after them, and every owed one is
/// embedded (lakelands#2232).
#[tokio::test(flavor = "multi_thread")]
async fn a_sweep_past_one_page_embeds_every_owed_record() {
    let opener = Arc::new(MemoryOpener::new());
    let seams = |embed: Option<Arc<dyn EmbedBackend>>| Seams {
        engines: vec![opener.clone()],
        embed,
        ..Seams::default()
    };
    let (name, ty) = ("pages", lakelands_api::TypeName::from("doc"));
    let who = batched::owner(name, "owner");
    let lengths: Option<Arc<dyn EmbedBackend>> = Some(Arc::new(Lengths));
    let open = |embed, mode| lakelands_store::open(Location::memory(name), seams(embed), mode);
    let store = open(lengths.clone(), OpenMode::Create)
        .await
        .expect("the lake opens");
    let doc = json!({"declare": "type", "name": "doc",
        "fields": [{"name": "body", "type": {"kind": "text"}},
                   {"name": "tag", "type": {"kind": "text"}},
                   {"name": "near", "type": {"kind": "vector", "dimensions": 2},
                    "authority": "derived", "embed": {"from": ["body"], "model": "lengths"}}]});
    let doc: Declaration = serde_json::from_value(doc).expect("a declaration");
    let cat = store.catalog(WriteContext::default());
    cat.declare(&who, doc).await.expect("`doc` is declared");
    drop((cat, store));
    let store = open(None, OpenMode::Write)
        .await
        .expect("the lake opens with no backend");
    let cat = store.catalog(WriteContext::default());
    for i in 0..70 {
        for (key, patch) in [
            (format!("a{i:03}"), json!({"tag": "no text"})),
            (format!("b{i:03}"), json!({"body": format!("text {i}")})),
        ] {
            let patch = serde_json::from_value(patch).expect("a patch");
            cat.upsert(&who, &ty, &key.into(), patch, Default::default())
                .await
                .expect("the write applies");
        }
    }
    drop((cat, store));
    let store = open(lengths, OpenMode::Write)
        .await
        .expect("the lake opens with the backend");
    let mut seen = Vec::new();
    for _ in 0..400 {
        seen = due(store.as_ref(), &ty).await;
        if seen == [(70, 0)] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(seen, [(70, 0)], "every owed record is embedded");
}

/// A lake of `probe` whose type `doc` embeds its `body`, with its batches.
async fn embedding(
    probe: &Arc<Probe>,
    name: &str,
) -> (Arc<dyn LakeStore>, lakelands_store::batch::Batches) {
    let (location, mut seams) = probed(probe)(name, 0);
    seams.embed = Some(Arc::new(Lengths));
    let (store, batches) = lakelands_store::batch::open(location, seams, OpenMode::Create)
        .await
        .expect("the lake opens");
    declare_doc(store.as_ref(), name).await;
    (store, batches)
}

/// Declare the type `doc` of the lake `name`, which embeds its `body`.
async fn declare_doc(store: &dyn LakeStore, name: &str) {
    let doc = json!({"declare": "type", "name": "doc",
        "fields": [{"name": "body", "type": {"kind": "text"}},
                   {"name": "near", "type": {"kind": "vector", "dimensions": 2},
                    "authority": "derived", "embed": {"from": ["body"], "model": "lengths"}}]});
    let doc: Declaration = serde_json::from_value(doc).expect("a declaration");
    let cat = store.catalog(WriteContext::default());
    let who = batched::owner(name, "owner");
    cat.declare(&who, doc).await.expect("`doc` is declared");
}

/// An upsert of `key` in `ty` by the owner of the lake `name`.
fn asked(name: &str, ty: &str, key: &str, fields: Value) -> Asked {
    let fields = serde_json::from_value(fields).expect("a patch");
    let write = Write::Upsert(ty.into(), key.into(), fields);
    let who = batched::owner(name, "owner");
    (WriteContext::default(), who, write, Default::default())
}

/// Whether all `n` records of `doc` are embedded within a while.
async fn embedded(store: &dyn LakeStore, n: u64) -> bool {
    for _ in 0..100 {
        if due(store, &"doc".into()).await == [(n, 0)] {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

/// Several records written in one call, and one decided alone, whose caller
/// goes away at each of the call's waits: every one is embedded with no
/// further write (lakelands#2367).
#[tokio::test(flavor = "multi_thread")]
async fn records_of_a_caller_who_left_are_embedded() {
    let mut unmade = Vec::new();
    for (name, n) in [("left_several", 3), ("left_alone", 1)] {
        let (mut left, mut answered) = (0, false);
        while !answered {
            left += 1;
            let lake = format!("{name}_{left}");
            let (store, batches) = embedding(&Arc::default(), &lake).await;
            let doc = |i| {
                asked(
                    &lake,
                    "doc",
                    &format!("d{i}"),
                    json!({"body": format!("t{i}")}),
                )
            };
            let mut call: std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> = if n == 1 {
                let (context, who, write, opts) = doc(0);
                let call = batches.alone(context, (who, write, opts));
                Box::pin(async move { applied(&call.await) })
            } else {
                let call = batches.write((0..n).map(doc).collect());
                Box::pin(async move { call.await.iter().for_each(applied) })
            };
            let mut waits = 0;
            answered = std::future::poll_fn(|cx| {
                let done = call.as_mut().poll(cx).is_ready();
                waits += 1;
                match done || waits == left {
                    true => std::task::Poll::Ready(done),
                    false => std::task::Poll::Pending,
                }
            })
            .await;
            drop(call);
            if !embedded(store.as_ref(), n).await {
                unmade.push((name, left));
            }
        }
        assert!(left > 1, "{name}: a caller left before its answer");
    }
    assert!(
        unmade.is_empty(),
        "not embedded, by wait left at: {unmade:?}"
    );
}

/// A setting whose index build fails, at each view it can fail at, still
/// hands over the call its turn found due: one of a record whose own fold
/// had failed (lakelands#2367).
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_build_still_hands_over_what_the_write_made_due() {
    let (mut failed, mut unmade) = (0, Vec::new());
    for nth in 1..=12 {
        let probe: Arc<Probe> = Arc::default();
        let name = format!("failed_build_{nth}");
        let (store, batches) = embedding(&probe, &name).await;
        *probe.refuse_commit.lock().unwrap() = Some(1);
        let doc = asked(&name, "doc", "d", json!({"body": "text"}));
        batches.write(vec![doc]).await;
        *probe.refuse_view.lock().unwrap() = Some(nth);
        let key = "sort_index.doc";
        let set = json!({"key": key, "value": ["body"]});
        let set = asked(&name, "sys.setting", key, set);
        let answers = batches.write(vec![set]).await;
        *probe.refuse_view.lock().unwrap() = None;
        let log = batched::log(store.as_ref()).await;
        let stored = log.iter().any(
            |e| matches!(&e.body, EventBody::RecordUpserted { key: k, .. } if k.as_str() == key),
        );
        println!("view {nth}: stored {stored}, {:?}", answers[0]);
        if stored && answers[0].is_err() {
            failed += 1;
            if !embedded(store.as_ref(), 1).await {
                unmade.push(nth);
            }
        }
    }
    assert!(failed > 0, "a build failed after its setting was stored");
    assert!(
        unmade.is_empty(),
        "not embedded, by view refused: {unmade:?}"
    );
}

/// Keys in memory, one a source, that refuse a source's key once told.
#[derive(Default)]
struct Keys {
    held: std::sync::Mutex<std::collections::BTreeSet<String>>,
    refuse: std::sync::Mutex<Option<(String, bool)>>,
}

impl lakelands_api::seam::KeyStore for Keys {
    fn create(
        &self,
        _: &lakelands_api::LakeId,
        source: &lakelands_api::SourceId,
    ) -> Result<lakelands_api::id::KeyId> {
        self.held.lock().unwrap().insert(source.to_string());
        Ok(lakelands_api::id::KeyId::from("k1".to_owned()))
    }
    fn key(
        &self,
        _: &lakelands_api::LakeId,
        source: &lakelands_api::SourceId,
        _: &lakelands_api::id::KeyId,
    ) -> Result<Option<lakelands_api::seam::DataKey>> {
        if let Some((who, missing)) = &*self.refuse.lock().unwrap()
            && who == source.as_str()
        {
            return match missing {
                true => Ok(None),
                false => Err(lakelands_api::Error::unavailable(Situation::Moved)),
            };
        }
        let held = self.held.lock().unwrap().contains(source.as_str());
        Ok(held.then(|| lakelands_api::seam::DataKey([source.as_str().len() as u8; 32])))
    }
    fn destroy(&self, _: &lakelands_api::LakeId, _: &lakelands_api::SourceId) -> Result<()> {
        Ok(())
    }
    fn ids(
        &self,
        _: &lakelands_api::LakeId,
        source: &lakelands_api::SourceId,
    ) -> Result<Vec<lakelands_api::id::KeyId>> {
        let held = self.held.lock().unwrap().contains(source.as_str());
        let id = lakelands_api::id::KeyId::from("k1".to_owned());
        Ok(held.then_some(id).into_iter().collect())
    }
}

/// An embedder that fails its first ask and has, at its second, the key
/// store refuse `crm`'s key: the batch's pages are read while it is fine, the
/// vectors recorded after.
struct Turns {
    keys: Arc<Keys>,
    missing: bool,
    armed: AtomicBool,
}

#[async_trait]
impl EmbedBackend for Turns {
    fn model(&self) -> &str {
        "lengths"
    }
    fn dimensions(&self) -> u32 {
        2
    }
    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if !self.armed.swap(true, Ordering::SeqCst) {
            *self.keys.refuse.lock().unwrap() = Some(("crm".to_owned(), self.missing));
        }
        Ok(texts.iter().map(|t| vec![t.len() as f32, 1.0]).collect())
    }
}

/// The backend is down while `crm`'s `p1` is written, so it is owed;
/// `web`'s `p2` is written after, and its turn takes the two entries in one
/// batch. The key store
/// refuses `crm`'s key once the batch's pages are read, as `missing` (a key it
/// does not give) or as a failure of its own. Returns what the lake holds
/// once that drain has run (embedded, owed), whether `p2` and `p1` have a
/// vector, and what it holds after the key is given back and a recompute runs.
async fn sealed_vectors_refused(missing: bool) -> (bool, (u64, u64), bool, bool, (u64, u64)) {
    use lakelands_api::ontology::StorageKind::Text;
    use lakelands_conformance::fixture::{
        Lake, embedding, field, source_record, sourced, type_decl,
    };
    let name = format!("sealed_{missing}");
    let keys = Arc::new(Keys::default());
    let opener = Arc::new(MemoryOpener::new());
    let turns = Arc::new(Turns {
        keys: keys.clone(),
        missing,
        armed: AtomicBool::new(false),
    });
    let seams = |embed: Arc<dyn EmbedBackend>| Seams {
        engines: vec![opener.clone()],
        keys: Some(keys.clone()),
        embed: Some(embed),
        ..Seams::default()
    };
    let open =
        |embed, mode| lakelands_store::open(Location::memory(name.as_str()), seams(embed), mode);
    let store = open(Arc::new(Lengths), OpenMode::Create)
        .await
        .expect("the lake opens");
    let l = Lake::of(store.as_ref());
    let who = lakelands_api::ontology::FieldDecl {
        erasable: true,
        ..sourced("name", Text)
    };
    let id = lakelands_api::ontology::FieldDecl {
        required: true,
        ..sourced("id", Text)
    };
    let mut ty = lakelands_api::ontology::TypeDecl {
        key: vec!["id".into()],
        ..type_decl("person", vec![id, who, field("note", Text)])
    };
    ty.fields.push(embedding("vec", 2, &["name"], "lengths"));
    l.declare(ty).await.expect("`person` is declared");
    drop((l, store));
    let store = open(turns.clone(), OpenMode::Write)
        .await
        .expect("the lake opens with the backend");
    let l = Lake::of(store.as_ref());
    let p = |k: &str| source_record("person", k, json!({"id": k, "name": format!("name {k}")}));
    let (a, b) = tokio::join!(
        l.ingest("crm", vec![p("p1")]),
        l.ingest("web", vec![p("p2")])
    );
    let crm_refused = a.is_err();
    b.expect("web feeds: its own vector is recorded, whatever crm's key does");
    let ty = lakelands_api::TypeName::from("person");
    let has = |r: lakelands_api::record::Record| r.fields.get("vec").is_some_and(Value::is_array);
    let want = (1, 1);
    let mut seen = (0, 0);
    for _ in 0..40 {
        seen = due(store.as_ref(), &ty).await[0];
        if seen == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let p2 = has(l.read("person", "p2").await.expect("p2 reads"));
    let p1 = has(l.read("person", "p1").await.expect("p1 reads"));
    *keys.refuse.lock().unwrap() = None;
    let said = (l.cat).recompute(&l.own, Recompute::Type("person".into()));
    said.await.expect("the recompute is applied");
    let mut after = (0, 0);
    for _ in 0..200 {
        after = due(store.as_ref(), &ty).await[0];
        if after == (2, 0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    (crm_refused, seen, p2, p1, after)
}

/// A key store that passes a batch's pages and refuses one source's key
/// when its vector is recorded stops that source's entry alone: the other
/// source's vector is recorded in the same job. The refused entry stays
/// owed and is made once the key is back, with its answer held, so only the
/// new write's text is asked of the backend (lakelands#2233).
#[tokio::test(flavor = "multi_thread")]
async fn a_key_refused_where_the_batch_records_stops_its_entry_alone() {
    let (crm_refused, seen, p2, p1, after) = sealed_vectors_refused(true).await;
    assert!(crm_refused, "the write whose key is refused says so");
    assert_eq!(seen, (1, 1), "`p2` is embedded, `p1` is owed");
    assert!(p2 && !p1, "`web`'s vector is recorded, `crm`'s is not");
    assert_eq!(
        after,
        (2, 0),
        "every vector is recorded once the key is back"
    );
}

/// A key store that fails as no key refusal does, where the batch records,
/// fails the job: `p1`'s vector is not recorded, and the lake still holds
/// every vector once the key store answers and a recompute runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_store_failing_where_the_batch_records_leaves_it_owed() {
    let (crm_refused, _, _, p1, after) = sealed_vectors_refused(false).await;
    assert!(!crm_refused, "a failing key store is not a refused key");
    assert!(!p1, "`crm`'s vector is not recorded while its key fails");
    assert_eq!(after, (2, 0), "every vector is recorded once it answers");
}

/// A write to a type computed outside the store is decided alone, as
/// before batches: it is answered, and the call it makes due is made.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_computed_outside_is_decided_alone() {
    let (opener, name) = (Arc::new(MemoryOpener::new()), "outside");
    let seams = Seams {
        engines: vec![opener],
        embed: Some(Arc::new(Lengths)),
        ..Seams::default()
    };
    let opened = lakelands_store::batch::open(Location::memory(name), seams, OpenMode::Create);
    let (store, batches) = opened.await.expect("the lake opens");
    let doc = json!({"declare": "type", "name": "doc",
        "fields": [{"name": "body", "type": {"kind": "text"}},
                   {"name": "near", "type": {"kind": "vector", "dimensions": 2},
                    "authority": "derived", "embed": {"from": ["body"], "model": "lengths"}}]});
    let doc: Declaration = serde_json::from_value(doc).expect("a declaration");
    let who = batched::owner(name, "owner");
    let cat = store.catalog(WriteContext::default());
    cat.declare(&who, doc).await.expect("`doc` is declared");
    let patch = serde_json::from_value(json!({"body": "some text"})).expect("a patch");
    let write = Write::Upsert("doc".into(), "d".into(), patch);
    let answers = batches
        .write(vec![(
            WriteContext::default(),
            who,
            write,
            Default::default(),
        )])
        .await;
    applied(&answers[0]);
    let output = |e: &Event| matches!(e.body, EventBody::OutputRecorded { .. });
    for _ in 0..600 {
        if batched::log(store.as_ref()).await.iter().any(output) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the call the write made due was never made");
}

/// The `rome` set's moves in `store`'s log after `from`: (key, joined).
async fn moves(store: &dyn LakeStore, from: Position) -> Vec<(String, bool)> {
    let moved = |e: &Event| match &e.body {
        EventBody::ObjectSetChanged {
            set, key, joined, ..
        } if set == "rome" && e.position > from => Some((key.to_string(), *joined)),
        _ => None,
    };
    batched::log(store).await.iter().filter_map(moved).collect()
}

/// A batch whose tell panics, its events appended and folded, answers
/// every job `Stopped`; what landed stays, once, and the lake folds and
/// writes on from it: a far write that set off a move is told as one at
/// the batch's tip, read as of a position, which panics here.
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_whose_tell_panics_after_its_append_answers_every_job_and_keeps_what_landed() {
    let (probe, name) = (Arc::new(Probe::default()), "tell-panics");
    let batched::Opened { store, batches, .. } =
        batched::opened(&probed(&probe), name, 0, None).await;
    let who = batched::owner(name, "owner");
    let cat = store.catalog(WriteContext::default());
    let declarations = [
        json!({"declare": "type", "name": "cust",
            "fields": [{"name": "city", "type": {"kind": "text"}}]}),
        json!({"declare": "type", "name": "order",
            "fields": [{"name": "customer", "type": {"kind": "reference", "target": "cust"}}]}),
        json!({"declare": "object_set", "name": "rome", "of": "order",
            "where": "customer.city = 'Rome'"}),
    ];
    for d in declarations {
        let d: Declaration = serde_json::from_value(d).expect("a declaration");
        cat.declare(&who, d).await.expect("it is declared");
    }
    let write = |ty: &str, key: &str, patch: serde_json::Value| {
        let patch = serde_json::from_value(patch).expect("a patch");
        let write = Write::Upsert(ty.into(), key.into(), patch);
        (
            WriteContext::default(),
            who.clone(),
            write,
            Default::default(),
        )
    };
    let setup = vec![
        write("cust", "c1", json!({"city": "Paris"})),
        write("order", "o1", json!({"customer": "c1"})),
    ];
    batches.write(setup).await.iter().for_each(applied);
    let head = store.head().await.expect("a head");
    probe.panic_as_of.store(true, Ordering::SeqCst);
    let rome = write("cust", "c1", json!({"city": "Rome"}));
    let answers = batches
        .write(vec![rome, batched::upsert(name, "a", 1)])
        .await;
    assert!(
        !probe.panic_as_of.load(Ordering::SeqCst),
        "the tell read as of a position"
    );
    answers.iter().for_each(stopped);
    assert_eq!(moves(store.as_ref(), head).await, [("o1".into(), true)]);
    assert_eq!(items(store.as_ref(), head).await, ["a"]);
    let after = batches.write(vec![batched::upsert(name, "b", 2)]);
    applied(&after.await[0]);
    let paris = write("cust", "c1", json!({"city": "Paris"}));
    let left = batches.write(vec![paris]).await;
    let Ok(Outcome::Applied { set_off, .. }) = &left[0] else {
        panic!("the far write applies: {left:?}")
    };
    assert_eq!(set_off.left, ["rome"], "the far write is told the move");
    let moved = [("o1".into(), true), ("o1".into(), false)];
    assert_eq!(moves(store.as_ref(), head).await, moved);
    assert_eq!(items(store.as_ref(), head).await, ["a", "b"]);
    assert!(reads(store.as_ref(), name, "a").await, "a reads");
    store.close().await.expect("the lake closes");
}

/// A field computed from an erasable one is computed from another only where
/// no retired record keeps its value: where the records cannot be read the
/// change is answered that failure, and is not taken as if there were none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_judged_by_records_that_cannot_be_read_is_not_taken() {
    let lake = "unread";
    let o = batched::opened(&probed(&Arc::default()), lake, 0, None).await;
    let (cat, who) = (
        o.store.catalog(WriteContext::default()),
        batched::owner(lake, "owner"),
    );
    let text = json!({"kind": "text"});
    let low = |of: &str| -> Declaration {
        let d = json!({"declare": "type", "name": "person", "fields": [
            {"name": "name", "type": text, "authority": "source", "erasable": true},
            {"name": "city", "type": text},
            {"name": "low", "type": text, "authority": "derived",
             "derived": format!("lower({of})"), "depends_on": [of]}]});
        serde_json::from_value(d).expect("a declaration reads")
    };
    cat.declare(&who, low("name")).await.expect("it declares");
    let (ty, key) = ("person".into(), "p".into());
    let city = serde_json::from_value(json!({"city": "Ulm"})).expect("a patch");
    let put = cat.upsert(&who, &ty, &key, city, Default::default()).await;
    applied(&put);
    applied(&cat.retire(&who, &ty, &key, Default::default()).await);
    o.faults.scans.store(1, Ordering::SeqCst);
    let unread = cat.declare(&who, low("city")).await;
    let busy = matches!(batched::situation(&unread), Some(Situation::Busy { .. }));
    assert!(busy, "answered the failure: {unread:?}");
    let judged = cat.declare(&who, low("city")).await;
    let judged = judged.map_err(|e| e.case().map(|s| s.case.clone()));
    assert!(
        matches!(judged, Err(Some(Case::ErasableDropped))),
        "{judged:?}"
    );
}
