//! The branches of a key's life the key checks left unreached
//! (`docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`,
//! `docs/decisions/058-a-source-may-be-forgotten.md`): a key store that
//! gives a version the host said was left behind back, one that makes a
//! version under an id the log names, and one that refuses a key from
//! its Nth call on or fails as no key refusal does. Each check enters at
//! the lake's door; [`Fault`] is the key store's side of it, off until
//! a check arms it.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use lakelands_api::IngestOpts;
use lakelands_api::LakeId;
use lakelands_api::error::{Flaw, lock};
use lakelands_api::id::KeyId;
use lakelands_api::seam::DataKey;

use crate::Leaving;
use crate::backing::{EMBED_MODEL, KIND, made, plug, unplug};
use crate::checks::erasable::{Keys, again, first, person, read, with};
use crate::checks::forgotten;
use crate::checks::quarantine::fed;
use crate::fixture::{computed_by, embedding, field, source_record};
use crate::prelude::*;

/// What a [`Fault`] does once armed.
#[derive(Clone, Debug)]
pub(crate) enum Refusal {
    /// Answers no key: the key store does not give it.
    Missing,
    /// Fails as no key refusal does: the store's own error.
    Broken,
}

/// A key store over another, the faults off: it may be told to make its
/// next version under an id it names, and to refuse every key from its
/// `n`th call on (counted from the call that told it), or only the one
/// after its `n`th.
pub(crate) struct Fault {
    inner: Arc<Keys>,
    rename: Mutex<Option<KeyId>>,
    refuse: Mutex<Option<(usize, Refusal)>>,
    /// Whether the refusal is of one call only.
    once: Mutex<bool>,
    asked: Mutex<usize>,
}

impl Fault {
    pub(crate) fn over(inner: &Arc<Keys>) -> Arc<Fault> {
        Arc::new(Fault {
            inner: inner.clone(),
            rename: Mutex::new(None),
            refuse: Mutex::new(None),
            once: Mutex::new(false),
            asked: Mutex::new(0),
        })
    }

    /// The next version it makes is `id`, an id it gave before.
    pub(crate) fn name_next(&self, id: &KeyId) {
        *lock(&self.rename) = Some(id.clone());
    }

    /// From the `n`th call to `key` on, from now, every one is refused as
    /// `how` says; `None` disarms it.
    pub(crate) fn refuse_from(&self, n: usize, how: Refusal) {
        *lock(&self.asked) = 0;
        *lock(&self.once) = false;
        *lock(&self.refuse) = Some((n, how));
    }

    /// Refuses the one call to `key` after the next `n`, and no other.
    pub(crate) fn refuse_once(&self, n: usize, how: Refusal) {
        self.refuse_from(n, how);
        *lock(&self.once) = true;
    }

    /// Whether a call was refused since it was last told to refuse.
    pub(crate) fn met(&self) -> bool {
        lock(&self.refuse)
            .as_ref()
            .is_some_and(|(n, _)| *lock(&self.asked) > *n)
    }

    pub(crate) fn mend(&self) {
        *lock(&self.refuse) = None;
    }
}

impl KeyStore for Fault {
    fn create(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<KeyId> {
        match lock(&self.rename).take() {
            Some(id) => Ok(id),
            None => self.inner.create(lake, source),
        }
    }

    fn key(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<Option<DataKey>> {
        let n = {
            let mut asked = lock(&self.asked);
            *asked += 1;
            *asked
        };
        if let Some((from, how)) = lock(&self.refuse).clone()
            && n > from
            && (!*lock(&self.once) || n == from + 1)
        {
            return match how {
                Refusal::Missing => Ok(None),
                Refusal::Broken => Err(lakelands_api::Error::unavailable(Situation::Moved)),
            };
        }
        self.inner.key(lake, source, id)
    }

    fn destroy(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<()> {
        self.inner.destroy(lake, source)
    }

    fn destroy_version(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<()> {
        self.inner.destroy_version(lake, source, id)
    }

    fn destroys_versions(&self) -> bool {
        self.inner.destroys_versions()
    }

    fn ids(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<Vec<KeyId>> {
        self.inner.ids(lake, source)
    }

    fn create_apart(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<KeyId> {
        self.inner.create_apart(lake, source)
    }

    fn destroy_apart(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<()> {
        self.inner.destroy_apart(lake, source, id)
    }
}

/// A lake whose source `crm` sealed `p1` and, apart, `r`, and whose
/// keys the host then said were left behind, opened again with a key
/// store that holds none of them.
struct Left {
    store: Store,
    /// The key store the lake sealed under, with every key.
    was: Arc<Keys>,
    /// The key store it was opened with after the act.
    now: Arc<Keys>,
    /// The version `crm` sealed under, and the keys apart of `r`'s.
    version: KeyId,
    apart: Vec<KeyId>,
}

/// The type is `person` with `loud`, computed outside the lake from
/// `name`, so a backed output is sealed under `crm`'s key too, keeping
/// per-field provenance where `field_meta` says.
async fn left_behind(
    store: Store,
    given: &Given,
    token: &'static str,
    field_meta: bool,
) -> Result<Option<Left>, Failure> {
    let reopen = &given.reopen;
    let (was, store) = crate::fixture::reopen_with_keys(reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare_json(
        json!({"declare": "function", "name": "shout", "backing": KIND,
        "inputs": [{"name": "name", "type": {"kind": "text"}}],
        "config": {"token": token, "echo": "name"}}),
    )
    .await?;
    let mut t = person();
    t.field_meta = field_meta;
    t.fields
        .push(computed_by("loud", StorageKind::Text, "shout", &["name"]));
    l.declare(t).await?;
    let Some(location) = given.location.clone() else {
        return Err(Failure::new("the harness names no location of the lake"));
    };
    let ada = source_record(
        "person",
        "p1",
        json!({"id": "p1", "name": "Ada", "city": "Oslo"}),
    );
    l.ingest("crm", vec![ada]).await.must("ingesting p1")?;
    let version = first(&was, store.as_ref(), "crm")?;
    let rae = source_record("person", "r", json!({"id": "r", "name": "Rae"}));
    (fed(&l, &l.own, "crm", own(), vec![rae]).await).must("ingesting r apart")?;
    l.cat
        .recompute(&l.own, Recompute::Function("shout".into()))
        .await
        .must("recomputing before the act")?;
    let before = l.read("person", "p1").await?;
    ensure!(
        before.fields.get("loud") == Some(&json!("Ada")),
        "before the act, `p1`'s computed `loud` reads Ada; it reads {:?}",
        before.fields
    );
    let apart = was.apart(store.lake(), &"crm".into());
    let human = principal(
        store.as_ref(),
        PrincipalKind::Human,
        "ops",
        Grants::default(),
    );
    store.close().await.must("closing the lake")?;
    let now = Arc::new(Keys::default());
    let ask = Leaving {
        source: None,
        by: human,
        preflight: false,
    };
    let seams = with(&now);
    match (given.leave)(location, seams, ask).await {
        Err(Error::Unbound { .. }) => return Ok(None),
        left => left.must("the act")?,
    };
    let store = again(reopen, store, with(&now), "after the act").await?;
    Ok(Some(Left {
        store,
        was,
        now,
        version,
        apart,
    }))
}

/// The delivery `r` and `s` are sealed apart in.
fn own() -> IngestOpts {
    IngestOpts {
        delivery: Some("own".into()),
        sealed_apart: true,
        ..IngestOpts::default()
    }
}

impl Left {
    /// The key store gives the left-behind keys back, as a backup the
    /// host restored would.
    fn restored(&self) {
        let crm = SourceId::from("crm");
        self.now.restore(&self.was, (self.store.lake(), &crm));
    }
}

check!(
    KEYS_GIVEN_BACK = a_key_the_host_said_was_left_behind_is_never_sealed_under_again,
    "129: after the host said `crm`'s keys were left behind, a key store that gives them back again is not sealed under: `crm`'s next ingest seals under a new version and reads `name` Bob, a later window of `r`'s delivery seals apart under a new key and reads Sue, `p1`'s `name` and its computed `loud` read as no value, left behind and not erased, while its `city` reads Oslo, until a rebuild reads both Ada again",
    given
);

async fn a_key_the_host_said_was_left_behind_is_never_sealed_under_again(
    store: Store,
    given: Given,
) -> Held {
    let Some(left) = left_behind(store, &given, "unreached_given_back", true).await? else {
        return Ok(());
    };
    left.restored();
    let store = &left.store;
    let l = Lake::of(store.as_ref());
    let bob = source_record("person", "p2", json!({"id": "p2", "name": "Bob"}));
    l.ingest("crm", vec![bob]).await.must("ingesting p2")?;
    let ids = left.now.ids(store.lake(), &"crm".into()).must("ids")?;
    let named = ids.iter().filter(|i| **i != left.version).count();
    let name = read(&l, "p2", "name").await?;
    ensure!(
        named == 1 && name == json!("Bob"),
        "with `{}` given back, `crm`'s next ingest seals under a new version beside it, which the key store holds as {ids:?}, and reads `name` Bob; it reads {name}",
        left.version
    );
    let sue = source_record("person", "s", json!({"id": "s", "name": "Sue"}));
    (fed(&l, &l.own, "crm", own(), vec![sue]).await).must("ingesting s apart")?;
    let apart = left.now.apart(store.lake(), &"crm".into());
    let fresh: Vec<_> = apart.iter().filter(|a| !left.apart.contains(a)).collect();
    let name = read(&l, "s", "name").await?;
    ensure!(
        fresh.len() == 1 && name == json!("Sue"),
        "with `r`'s key apart {:?} given back, a later window of `r`'s delivery seals apart under a new key and reads `name` Sue; the key store holds {apart:?} and `s` reads {name}",
        left.apart
    );
    let gone = |r: &Record, field: &str| {
        let meta = r.meta.get(field);
        !r.fields.contains_key(field) && meta.is_some_and(|m| m.left_behind && !m.erased)
    };
    let p1 = l.read("person", "p1").await?;
    ensure!(
        gone(&p1, "name") && gone(&p1, "loud") && p1.fields.get("city") == Some(&json!("Oslo")),
        "after the act, with the keys given back, `p1` holds no `name` and no computed `loud`, each left behind and not erased, and reads `city` Oslo; it reads {p1:?}"
    );
    store.rebuild().await.must("rebuilding")?;
    let l = Lake::of(store.as_ref());
    let p1 = l.read("person", "p1").await?;
    let back = |field: &str| {
        let meta = p1.meta.get(field);
        p1.fields.get(field) == Some(&json!("Ada")) && meta.is_none_or(|m| !m.left_behind)
    };
    ensure!(
        back("name") && back("loud"),
        "rebuilt with the keys given back, `p1` reads `name` and `loud` Ada again, neither marked left behind; it reads {p1:?}"
    );
    Ok(())
}

check!(
    KEY_NAMED_AGAIN = a_key_store_that_makes_a_version_under_an_id_the_log_names_is_damaged,
    "129: after the host said `crm`'s version was left behind, a key store that makes `crm`'s new version under that same id is refused as damaged naming the key store, `key_named_again`, `crm` and the id, and `crm`'s ingest appends nothing",
    given
);

async fn a_key_store_that_makes_a_version_under_an_id_the_log_names_is_damaged(
    store: Store,
    given: Given,
) -> Held {
    let Some(left) = left_behind(store, &given, "unreached_named_again", true).await? else {
        return Ok(());
    };
    let store = &left.store;
    store.close().await.must("closing the lake")?;
    let fault = Fault::over(&left.now);
    let seams = Seams {
        keys: Some(fault.clone()),
        ..with(&left.now)
    };
    let store = again(
        &given.reopen,
        left.store.clone(),
        seams,
        "with a key store that names a version again",
    )
    .await?;
    fault.name_next(&left.version);
    let l = Lake::of(store.as_ref());
    let head = store.head().await.must("reading the head")?;
    let bob = source_record("person", "p2", json!({"id": "p2", "name": "Bob"}));
    let refused = l.ingest("crm", vec![bob]).await;
    let named = |s: &Situation| {
        matches!(s, Situation::Damaged { flaw: Flaw::KeyNamedAgain { source, key }, .. }
            if source == "crm" && key == &left.version)
    };
    ensure!(
        matches!(&refused, Err(Error::Unavailable { situation }) if named(situation)),
        "an ingest of `crm` where the key store makes its new version under `{}`, which the log names for a key left behind, must answer damaged as `key_named_again`; it answered {refused:?}",
        left.version
    );
    let after = store.head().await.must("reading the head")?;
    ensure!(
        after == head,
        "the refused ingest appends nothing; the head moved {head:?} to {after:?}"
    );
    Ok(())
}

check!(
    KEY_REFUSED_FROM = a_key_refused_from_any_call_on_answers_the_write_it_stopped_and_none_other,
    "058: whichever call to the key store first meets the refusal, `crm`'s key not given from the Nth call on, an upsert of `p1`'s `note`, an input of `shout`, is answered unavailable as `key_missing` naming `crm` and its version, or, where the call met none, records `p1`'s output; the key store failing as no key refusal does answers that failure and never `key_missing`; and once the key is given back the call is made, once in all, and `p1` reads `loud` Ada",
    given
);

async fn a_key_refused_from_any_call_on_answers_the_write_it_stopped_and_none_other(
    store: Store,
    given: Given,
) -> Held {
    let (keys, store) =
        crate::fixture::reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let fault = Fault::over(&keys);
    store.close().await.must("closing the lake")?;
    let seams = Seams {
        keys: Some(fault.clone()),
        ..with(&keys)
    };
    let store = again(
        &given.reopen,
        store,
        seams,
        "with a key store that may refuse",
    )
    .await?;
    let l = Lake::of(store.as_ref());
    let token = "unreached_refused_from";
    l.declare_json(
        json!({"declare": "function", "name": "shout", "backing": KIND,
        "inputs": [{"name": "name", "type": {"kind": "text"}},
            {"name": "note", "type": {"kind": "text"}}],
        "config": {"token": token, "echo": "name"}}),
    )
    .await?;
    let mut t = person();
    let loud = computed_by("loud", StorageKind::Text, "shout", &["name", "note"]);
    t.fields.push(loud);
    l.declare(t).await?;
    let mut stopped = 0;
    for how in [Refusal::Missing, Refusal::Broken] {
        for n in 0..6 {
            let key = format!(
                "{}{n}",
                if matches!(how, Refusal::Missing) {
                    "m"
                } else {
                    "b"
                }
            );
            unplug(token);
            let ada = source_record("person", &key, json!({"id": key, "name": "Ada"}));
            let ingested = l.ingest("crm", vec![ada]).await;
            plug(token);
            ingested.must("ingesting a record, its call refused")?;
            fault.refuse_from(n, how.clone());
            let note = json!({"note": format!("{n}")});
            let said = try_upsert(l.cat.as_ref(), &l.own, "person", &key, note).await;
            fault.mend();
            let key_refusal = matches!(
                said.as_ref().err().and_then(Error::situation),
                Some(Situation::KeyMissing { .. } | Situation::KeyOther { .. })
            );
            match (&how, &said) {
                (Refusal::Missing, Err(_)) => {
                    stopped += 1;
                    ensure!(
                        matches!(
                            said.as_ref().err().and_then(Error::situation),
                            Some(Situation::KeyMissing { .. })
                        ),
                        "with `crm`'s key not given from call {n} on, the upsert is refused as `key_missing`; it answered {said:?}"
                    );
                }
                (Refusal::Broken, Err(_)) => ensure!(
                    !key_refusal,
                    "a key store failing as no key refusal does is never answered as a key's refusal; from call {n} on the upsert answered {said:?}"
                ),
                (_, Ok(_)) => {}
            }
            let held = read(&l, &key, "loud").await?;
            ensure!(
                said.is_ok() == (held == json!("Ada")),
                "the upsert answered {said:?} with the key store refusing from call {n} on, and `{key}` reads `loud` {held}: its output is recorded exactly when the call is answered"
            );
            l.cat
                .recompute(&l.own, Recompute::Function("shout".into()))
                .await
                .must("recomputing with the key store mended")?;
            let held = value(&filled(&l, "person", &key, "loud").await?, "loud").cloned();
            let held = held.unwrap_or(Value::Null);
            ensure!(
                held == json!("Ada"),
                "once the key store answers again, the call still owed is made and `{key}` reads `loud` Ada; it reads {held}"
            );
        }
    }
    ensure!(
        stopped > 0,
        "a key store not giving `crm`'s key stopped no upsert: the check reaches no refusal"
    );
    Ok(())
}

check!(
    KEY_REFUSED_ONCE = one_lookup_refused_answers_the_write_whose_call_it_stopped,
    "058: whichever one call to the key store is refused while an ingest computes a backed field, an ingest that applied and whose own call that stopped is answered `key_missing`, one the key store failed as no key refusal does is answered as itself",
    given
);

async fn one_lookup_refused_answers_the_write_whose_call_it_stopped(
    store: Store,
    given: Given,
) -> Held {
    let (keys, store) =
        crate::fixture::reopen_with_keys(&given.reopen, store, "with a key store").await?;
    // A handle's late work asks its own wrapper, so it takes none of the
    // calls the next attempt counts.
    let over = |fault: &Arc<Fault>| Seams {
        keys: Some(fault.clone()),
        ..with(&keys)
    };
    let token = "unreached_refused_once";
    let l = Lake::of(store.as_ref());
    l.declare_json(
        json!({"declare": "function", "name": "shout", "backing": KIND,
        "inputs": [{"name": "name", "type": {"kind": "text"}}],
        "config": {"token": token, "echo": "name"}}),
    )
    .await?;
    let mut t = person();
    t.fields
        .push(computed_by("loud", StorageKind::Text, "shout", &["name"]));
    l.declare(t).await?;
    let mut store = store;
    let ada = |key: &str| source_record("person", key, json!({"id": key, "name": "Ada"}));
    // Sealed apart: a key apart is asked of the key store each time.
    let apart = |key: &str| IngestOpts {
        delivery: Some(key.into()),
        ..own()
    };
    // The applied ingests whose own call a refusal stopped.
    let mut stopped = 0;
    for how in [Refusal::Missing, Refusal::Broken] {
        for n in 0..8 {
            let key = format!("p{n}{}", matches!(how, Refusal::Broken));
            store.close().await.must("closing the lake")?;
            let what = "with a key store that may refuse";
            let fault = Fault::over(&keys);
            store = again(&given.reopen, store, over(&fault), what).await?;
            let l = Lake::of(store.as_ref());
            let head = store.head().await.must("reading the head")?;
            fault.refuse_once(n, how.clone());
            let said = fed(&l, &l.own, "crm", apart(&key), vec![ada(&key)]).await;
            let met = fault.met();
            fault.mend();
            if met && store.head().await.must("reading the head")? != head {
                let refused = matches!(
                    said.as_ref().err().and_then(Error::situation),
                    Some(Situation::KeyMissing { .. })
                );
                match how {
                    Refusal::Missing => {
                        stopped += usize::from(refused);
                        ensure!(
                            refused || said.is_ok(),
                            "with the call after {n} refused, the ingest is answered `key_missing` or as itself; it answered {said:?}"
                        );
                    }
                    Refusal::Broken => ensure!(
                        said.is_ok(),
                        "with the key store failing at the call after {n}, the ingest that applied is answered as itself; it answered {said:?}"
                    ),
                }
            }
            l.cat
                .recompute(&l.own, Recompute::Function("shout".into()))
                .await
                .must("recomputing with the key store mended")?;
        }
    }
    // The drain's page, its call's record and the two lookups of the
    // append of what it gave.
    ensure!(
        stopped >= 4,
        "a refusal of the drain's page, of its record and of what the record appends each stops the ingest's own call; {stopped} ingests that applied answered `key_missing`"
    );
    // A window's outage names its window only where the stream holds more,
    // and a first window's says it landed and was not answered (lakelands#2395).
    let mut named = 0;
    for more in [false, true] {
        for n in 0..8 {
            let key = format!("w{n}{more}");
            store.close().await.must("closing the lake")?;
            let fault = Fault::over(&keys);
            store = again(&given.reopen, store, over(&fault), "with a key store").await?;
            let l = Lake::of(store.as_ref());
            let head = store.head().await.must("reading the head")?;
            let mut records = vec![ada(&key)];
            records.extend(more.then(|| ada(&format!("{key}next"))));
            let opts = IngestOpts {
                commit_window: Some(1),
                ..apart(&key)
            };
            fault.refuse_once(n, Refusal::Missing);
            let said = fed(&l, &l.own, "crm", opts, records).await;
            fault.mend();
            let moved = store.head().await.must("reading the head")? != head;
            let told = match &said {
                Err(Error::Ingested { from: 0, error, .. }) => {
                    named += 1;
                    more && matches!(error.situation(), Some(Situation::AnsweredNot { cause, .. })
                        if matches!(cause.situation(), Some(Situation::KeyMissing { .. })))
                }
                Err(Error::Ingested { .. }) => more,
                Err(_) => !more || !moved,
                Ok(_) => true,
            };
            ensure!(
                told,
                "refused at the call after {n}, with more behind {more}: {said:?}"
            );
            l.cat
                .recompute(&l.own, Recompute::Function("shout".into()))
                .await
                .must("recomputing with the key store mended")?;
        }
    }
    ensure!(named > 0, "no first window failed after its append");
    Ok(())
}

check!(
    KEYS_LEFT_BEHIND_MIGRATED = a_migration_keeps_what_a_key_left_behind_sealed_as_left_behind,
    "129: a type migrated after the host said `crm`'s keys were left behind, with a field added, keeps `p1`'s `name` and its computed `loud` as no value, left behind and not erased, whether the key store gives the key back or not, and keeps `city` Oslo",
    given
);

async fn a_migration_keeps_what_a_key_left_behind_sealed_as_left_behind(
    store: Store,
    given: Given,
) -> Held {
    let Some(left) = left_behind(store, &given, "unreached_migrated", true).await? else {
        return Ok(());
    };
    left.restored();
    let l = Lake::of(left.store.as_ref());
    let mut t = person();
    t.fields
        .push(computed_by("loud", StorageKind::Text, "shout", &["name"]));
    t.fields.push(field("nick", StorageKind::Text));
    l.migrate(t).await?;
    let p1 = l.read("person", "p1").await?;
    let kept = |f: &str| {
        let m = p1.meta.get(f);
        !p1.fields.contains_key(f) && m.is_some_and(|m| m.left_behind && !m.erased)
    };
    ensure!(
        kept("name") && kept("loud") && p1.fields.get("city") == Some(&json!("Oslo")),
        "after the migration `p1`'s `name` and computed `loud` are still left behind, not erased, with no value, and `city` reads Oslo; it reads {p1:?}"
    );
    Ok(())
}

check!(
    KEY_WINDOW_OWED = an_ingest_window_answered_key_missing_leaves_its_call_owed_to_the_next_drain,
    "058: an ingest window that applied and was answered `key_missing` leaves its embedding call owed: sent again it is a duplicate and `vec` is still absent; with the key given back the next drain, an unrelated write's, makes the call and `p1` reads its vector",
    given,
    embedding
);

async fn an_ingest_window_answered_key_missing_leaves_its_call_owed_to_the_next_drain(
    store: Store,
    given: Given,
) -> Held {
    let keys = Arc::new(Keys::default());
    let seams = Seams {
        embed: Some(crate::backing::embedder()),
        ..with(&keys)
    };
    let store = again(&given.reopen, store, seams, "with keys and an embedder").await?;
    let (lake, crm) = (store.lake().clone(), SourceId::from("crm"));
    let l = Lake::of(store.as_ref());
    let mut t = person();
    t.fields
        .push(embedding("vec", 2, &["name", "city"], EMBED_MODEL));
    l.declare(t).await?;
    let p1 = source_record("person", "p1", json!({"id": "p1", "name": "Keyed Ada"}));
    l.ingest("crm", vec![p1]).await.must("ingesting p1")?;
    let k = first(&keys, store.as_ref(), "crm")?;
    let right = (keys.key(&lake, &crm, &k).ok().flatten())
        .ok_or_else(|| Failure::new("the key store gives no bytes for `crm`'s key"))?
        .0;
    keys.give((&lake, &crm), &k, None);
    let city = || {
        vec![source_record(
            "person",
            "p1",
            json!({"id": "p1", "city": "Oslo"}),
        )]
    };
    let fed = || crate::fixture::fed(l.cat.as_ref(), &l.own, "erp", city(), None);
    let (_, said) = fed().await;
    ensure!(
        matches!(
            said.as_ref().and_then(Error::situation),
            Some(Situation::KeyMissing { .. })
        ),
        "with `crm`'s key deleted, the window is answered `key_missing`; it answered {said:?}"
    );
    keys.give((&lake, &crm), &k, Some(right));
    let (_, again) = fed().await;
    let owed = read(&l, "p1", "vec").await?;
    ensure!(
        again.is_none() && owed.as_array().is_none(),
        "the window sent again is a duplicate and its call stays owed, `vec` absent; it answered {again:?}, `vec` reads {owed}"
    );
    let other = source_record("person", "p2", json!({"id": "p2", "city": "Rome"}));
    l.ingest("erp", vec![other])
        .await
        .must("ingesting p2, whose write drains the owed call")?;
    let made = read(&l, "p1", "vec").await?;
    ensure!(
        made.as_array().is_some_and(|a| a.len() == 2),
        "with the key given back, the next write's drain makes the owed call; `vec` reads {made}"
    );
    Ok(())
}

check!(
    LEFT_BEHIND_UNCALLED_BARE =
        a_backed_field_of_a_type_with_no_provenance_is_not_called_for_an_input_left_behind,
    "129: on a type with `field_meta` off, after the host said `crm`'s keys were left behind, a later write, `recompute` and rebuild make no call of the backed `loud` over the left-behind `name`, and `p1` reads no `loud`",
    given
);

async fn a_backed_field_of_a_type_with_no_provenance_is_not_called_for_an_input_left_behind(
    store: Store,
    given: Given,
) -> Held {
    let token = "unreached_bare";
    let Some(left) = left_behind(store, &given, token, false).await? else {
        return Ok(());
    };
    let store = &left.store;
    let l = Lake::of(store.as_ref());
    let calls = made(token);
    l.upsert("person", "p1", json!({"note": "later"})).await?;
    let shout = Recompute::Function("shout".into());
    (l.cat.recompute(&l.own, shout).await).must("recomputing")?;
    store.rebuild().await.must("rebuilding")?;
    let l = Lake::of(store.as_ref());
    l.upsert("person", "p1", json!({"note": "rebuilt"})).await?;
    let p1 = l.read("person", "p1").await?;
    ensure!(
        made(token) == calls && !p1.fields.contains_key("loud"),
        "`shout` is called {calls} times, all before the act, and `p1` reads no `loud`; it is called {} times and `p1` reads {p1:?}",
        made(token)
    );
    Ok(())
}

check!(
    ERASED_INPUT_MARKS = a_backed_field_whose_input_was_erased_reads_as_no_value_marked_erased,
    "058: forgetting `crm` leaves the backed `loud`, computed from the `name` it erases, as no value marked erased and not left behind, and a later write and a rebuild leave it so and make no call",
    given
);

async fn a_backed_field_whose_input_was_erased_reads_as_no_value_marked_erased(
    store: Store,
    given: Given,
) -> Held {
    erased_input(store, given, "unreached_erased_input", true).await
}

check!(
    ERASED_INPUT_MARKS_BARE =
        a_backed_field_of_a_type_with_no_provenance_keeps_the_mark_of_an_erased_input,
    "058: on a type with `field_meta` off, forgetting `crm` leaves the backed `loud` as no value marked erased, and a later write and a rebuild leave it so and make no call",
    given
);

async fn a_backed_field_of_a_type_with_no_provenance_keeps_the_mark_of_an_erased_input(
    store: Store,
    given: Given,
) -> Held {
    erased_input(store, given, "unreached_erased_input_bare", false).await
}

async fn erased_input(store: Store, given: Given, token: &str, field_meta: bool) -> Held {
    let (_, store) =
        crate::fixture::reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare_json(
        json!({"declare": "function", "name": "shout", "backing": KIND,
        "inputs": [{"name": "name", "type": {"kind": "text"}}],
        "config": {"token": token, "echo": "name", "fail_on": "Bo"}}),
    )
    .await?;
    let mut t = person();
    t.field_meta = field_meta;
    t.fields
        .push(computed_by("loud", StorageKind::Text, "shout", &["name"]));
    l.declare(t).await?;
    let ada = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    // `p2`'s call fails, so its `loud` holds no value to take away.
    let bo = source_record("person", "p2", json!({"id": "p2", "name": "Bo"}));
    l.ingest("crm", vec![ada, bo]).await.must("ingesting")?;
    l.upsert("person", "p2", json!({"note": "kept"})).await?;
    // The note keeps `p1` when its source is forgotten.
    l.upsert("person", "p1", json!({"note": "kept"})).await?;
    let loud = read(&l, "p1", "loud").await?;
    ensure!(loud == json!("Ada"), "`loud` reads Ada; it reads {loud}");
    let calls = made(token);
    let crm: SourceId = "crm".into();
    let report = store.forget_preflight(&crm).await.must("the preflight")?;
    store
        .forget_source(&crm, Some(&report.report_id))
        .await
        .must("forgetting crm")?;
    let p2 = l.read("person", "p2").await?;
    ensure!(
        p2.meta.get("loud").is_some_and(|m| m.erased),
        "`p2`'s `loud`, which held no value, is marked erased; `p2` reads {p2:?}"
    );
    let gone = async |l: &Lake, when: &str| -> Held {
        let p1 = l.read("person", "p1").await?;
        let marked = (p1.meta.get("loud")).is_some_and(|m| m.erased && !m.left_behind);
        ensure!(
            made(token) == calls && !p1.fields.contains_key("loud") && marked,
            "{when} `p1` reads no `loud`, marked erased, and `shout` is called {calls} times; it is called {} times and `p1` reads {p1:?}",
            made(token)
        );
        Ok(())
    };
    gone(&l, "after the forget").await?;
    let marked = l.read("person", "p1").await?.meta.get("loud").cloned();
    l.upsert("person", "p1", json!({"note": "later"})).await?;
    gone(&l, "after a later write").await?;
    let later = l.read("person", "p1").await?.meta.get("loud").cloned();
    ensure!(
        later == marked,
        "the mark stays as the forget set it, {marked:?}; after a later write it is {later:?}"
    );
    store.rebuild().await.must("rebuilding")?;
    gone(&Lake::of(store.as_ref()), "after a rebuild").await
}

check!(
    LEFT_BEHIND_OUTPUT_UNPUT = a_rebuild_puts_no_output_recorded_under_a_key_left_behind,
    "129: after the host said `crm`'s keys were left behind, a rebuild puts no row of the backed outputs recorded under them into the projection",
    given
);

async fn a_rebuild_puts_no_output_recorded_under_a_key_left_behind(
    store: Store,
    given: Given,
) -> Held {
    let token = "unreached_output_unput";
    let Some(left) = left_behind(store, &given, token, true).await? else {
        return Ok(());
    };
    // No door reads an output row: its digest is keyed with the key left.
    let fails = forgotten::Fails::default();
    let wrap = forgotten::failing(&fails);
    let store = (given.fault)(left.store.clone(), with(&left.now), wrap)
        .await
        .doing("opening the lake through a counting engine")?;
    store.rebuild().await.must("rebuilding")?;
    let put = fails[19].load(Ordering::SeqCst);
    ensure!(
        put == 0,
        "every output of the lake was recorded under a key left behind, and the rebuild puts no row of one; it put {put}"
    );
    Ok(())
}
