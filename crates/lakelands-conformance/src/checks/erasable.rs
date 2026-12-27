//! A source's values of an erasable field are sealed under its key
//! (`docs/decisions/058-a-source-may-be-forgotten.md`).
//!
//! The log holds them as ciphertext the source's key opens, and the
//! projection holds them in plaintext: reads, a rebuild and a redelivery
//! answer as for any other value. The checks bring their own key store,
//! [`Keys`], since a key store is the host's.

use std::sync::Mutex;

use lakelands_api::LakeId;
use lakelands_api::error::lock;
use lakelands_api::id::KeyId;
use lakelands_api::seam::DataKey;

use super::only::holder;
use crate::fixture::source_record;
use crate::prelude::*;

check!(
    SEALED_IN_THE_LOG = a_sources_value_of_an_erasable_field_is_sealed_in_the_log_and_read_plain,
    "058, 083: a source's value of an erasable field enters the log as `record_ingested` with `sealed` naming the key's version and the field, the patch leaving the value out and `sealed.box` holding it as base64 that is not the plaintext, while a field that is not erasable stays plaintext in the patch; a poll by a reader not shown the sealed field withholds the event; the record reads the plaintext, at the head and after a rebuild; the same value sent again against the same state appends nothing, the same value on another record seals to another box, and a value that returns after another (A, B, A) appends again; with no key store bound such a value is refused as unbound and nothing is appended",
    reopens
);

check!(
    ONE_BOX = a_records_sealed_members_are_sealed_in_one_box,
    "083, lakelands#1498: a source's ingest of a record with two erasable members seals both in one `sealed.box`, the patch leaving both out and `sealed.fields` naming both, and its id is made with the box (`lakelands:ingest:v2`); under the key of fixed bytes `docs/log-format/sealed-bytes.json` keeps, the type's schema hash (SHA-256 over canonical bytes), the ingest's id and box (AES-256-GCM-SIV), and the input digest (HMAC-SHA-256 under a key HKDF derives) and sealed output of a field computed outside the lake from `name` are the bytes that file keeps, as the store wrote them before the crypto crates' bump; the record reads back each value, after a rebuild too; the same values against the same state append nothing; the same values written again at a later version seal to another box; and once the source is forgotten, neither value reads",
    reopens
);

check!(
    ERASABLE_DECLARED = erasable_is_declared_on_a_sources_own_field_alone_and_stays,
    "058: `erasable` is refused on a key field, on a field that names a record, on a field only authors or the fold write, and on a relation's field; a field that was erasable is not declared without it; `describe` shows it",
    reopens
);

check!(
    KEY_COMPUTED = a_key_computed_from_an_erasable_field_is_refused,
    "058, extended: a type whose key, or one part of it, is computed from an erasable field, by an expression, one nested in another, a function or through another computed field, is refused as `erasable_key` on that part of the key: declared new, declared again with its key computed, with `erasable` on a field the key reads or with a field between them computed anew, and by a migration; a function its key calls is not declared again to compute one from it; nothing is appended; a key computed from fields that are not erasable is taken, beside an erasable field",
    reopens
);

check!(
    KEY_MOVED = a_change_of_a_type_keeps_what_its_erasable_fields_say_out_of_its_key,
    "058, extended: a migration is refused as `erasable_key` where its key reads a field that was erasable or computed from one before it, kept, renamed, made a source's or shared, or with the erasable field dropped, and as `erasable_dropped` where it renames an erasable field to one that is not; while the type holds records, a declaration or a migration that makes a source's field of one computed from an erasable field is refused as `erasable_dropped`, and while it holds a retired one, so is a declaration of the type or of its function that computes the field from others; none appends anything, and the same is taken over a field that is not erasable, a rename that keeps `erasable`, and a type with no record",
    reopens
);

check!(
    KEY_LEFT = a_key_computed_from_an_erasable_field_is_left_only_where_it_says_the_value,
    "058, extended: in a lake that declares a key computed from an erasable field, as an older version took it, the computed field comes to read no erasable field, by a declaration or a migration, renamed or not, only where each record that keeps its value has that value in its key, at the field's place, escaped as a key is; one live record updated under its key since, or a retired one where the field is computed from others, has it refused as `erasable_dropped`; a record that never had a value there, or whose value was erased, does not count, and an occurrence is no part of the value; every such lake is still cured by another key with the field computed as it was, or dropped; no event holds the later value in plaintext",
    given
);

check!(
    KEY_LEFT_UNREAD = a_key_whose_value_cannot_be_read_is_not_left,
    "058, 129, extended: where the host said a source's keys were left behind, a value that is there but cannot be read is not taken for none: a change by which a key's field comes to read no erasable field is refused as `erasable_dropped`, by a migration, renamed or not, or a declaration, of a live record or a retired one, with `field_meta` or without, and where the computation answers something in place of the value; another key with the field computed as it was, or dropped, is taken meanwhile, and so is a record whose value was erased; once the keys are back and the lake is rebuilt, a record whose value stands in its key is taken, one whose value does not is refused, and no event holds that value in plaintext",
    given
);

check!(
    KEPT_KEY = a_set_or_a_trigger_reads_no_kept_view_keyed_by_an_erasable_field,
    "058 and 066, extended: a set or a trigger on a kept view is refused as `erasable_key` where a group of the view is an erasable field or computed from one, through a merged source, a measure, a term or a view it reads too: declared new, or standing while its view, a field between, its function or a migration that declares its view again would leave it so; an author shown no such reader is told the type is no longer declarable; none appends anything; the view itself is kept, and the same is taken over fields that are not erasable, an erasable field a measure alone reads among them",
    reopens
);

check!(
    KEY_MISSING = a_key_the_key_store_does_not_give_fails_closed,
    "058: a lake whose log holds a source's sealed value, opened with a key store that does not give its key, takes no new key for that source: its next ingest is refused unavailable naming the source and the key, appending nothing, and the key store is asked for none; a rebuild answers the same, and a lost key is never read as an erasure; with the key store that holds it the rebuild answers the plaintext again",
    reopens
);

check!(
    SEALED_OUTPUT = an_output_computed_from_a_sources_erasable_values_is_sealed_under_its_key,
    "058: a function computed outside the lake that reads a source's erasable value records its output sealed under that source's key, `sealed` naming the key and the source, with an input digest that is not the SHA-256 of the call, and the field reads the plaintext answer; a call that reads erasable values of two sources is not made, and its field holds no value and says why; a write that moves a call back to an input already recorded plans the field, and the sets that read it, as the fold computes them; and after a newer version of the key is made, a rebuild answers the same and calls nothing again; a source's write after it seals its values and its output under the newer version, digested under it, and a rebuild answers that output too and calls nothing; a declaration that re-plans the first record after it finds that record's output again; a call over values two versions sealed is sealed under the older; one ingest whose second record re-plans a value its first sealed under a version first used there plans it as the fold computes it: an output is digested and sealed under the oldest version that sealed the values it reads; and a key store behind the lake, without the newest version the log sealed with, is refused at the source's next write, of a type with no computed field too, naming that version, and appends nothing",
    reopens
);

check!(
    FIRST_SEALED = a_sources_first_sealed_write_is_planned_as_the_fold_computes_it,
    "058 (lakelands#1042): a source's first sealed write is planned under the version of its key the write seals with, as the fold computes it: `c1`'s `name`, written before `name` was erasable, has its output recorded under a plain digest; `c2`, the source's first sealed write with the same `name`, finds no output under its key in its plan or its fold, so `shout` is called for it once, and `c2` joins the set over `loud` only where its output fills it, never before",
    reopens
);

/// A key store in memory, for the checks: one key a version, made from a
/// counter, so nothing of it is random, and every id once in the process,
/// so a store made anew never gives an id it gave before; and, beside the
/// versions, each key of a delivery sealed apart (065).
#[derive(Default)]
pub struct Keys(
    Mutex<BTreeMap<(LakeId, SourceId), Versions>>,
    Mutex<BTreeMap<(LakeId, SourceId), Versions>>,
);

/// A source's keys by version, none where destroyed.
type Versions = Vec<(KeyId, Option<[u8; 32]>)>;

/// A new key of `source` in `held`, its id `prefix` and a counter.
fn made(
    held: &Mutex<BTreeMap<(LakeId, SourceId), Versions>>,
    (lake, source): (&LakeId, &SourceId),
    prefix: &str,
) -> KeyId {
    let mut held = lock(held);
    let versions = held.entry((lake.clone(), source.clone())).or_default();
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = KeyId::from(format!("{prefix}{n}"));
    let bytes: [u8; 32] =
        <sha2::Sha256 as sha2::Digest>::digest(format!("{lake}/{source}/{id}")).into();
    versions.push((id.clone(), Some(bytes)));
    id
}

impl KeyStore for Keys {
    fn create(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<KeyId> {
        Ok(made(&self.0, (lake, source), "k"))
    }

    fn key(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<Option<DataKey>> {
        for held in [&self.0, &self.1] {
            let held = lock(held);
            let versions = held.get(&(lake.clone(), source.clone()));
            if let Some((_, k)) = versions.and_then(|v| v.iter().find(|(i, _)| i == id)) {
                return Ok(k.map(DataKey));
            }
        }
        Ok(None)
    }

    fn destroy(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<()> {
        for held in [&self.0, &self.1] {
            let mut held = lock(held);
            for (_, k) in held.entry((lake.clone(), source.clone())).or_default() {
                *k = None;
            }
        }
        Ok(())
    }

    fn create_apart(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<KeyId> {
        Ok(made(&self.1, (lake, source), "a"))
    }

    fn destroy_apart(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<()> {
        let mut held = lock(&self.1);
        let apart = held.entry((lake.clone(), source.clone())).or_default();
        for (_, k) in apart.iter_mut().filter(|(i, _)| i == id) {
            *k = None;
        }
        Ok(())
    }

    fn destroy_version(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<()> {
        let mut held = lock(&self.0);
        let versions = held.entry((lake.clone(), source.clone())).or_default();
        let Some(i) = versions.iter().position(|(i, k)| i == id && k.is_some()) else {
            let (source, key) = (source.clone(), id.clone());
            return Err(lakelands_api::Error::invalid(Case::KeyVersionNotHeld {
                source,
                key,
            }));
        };
        versions[..=i].iter_mut().for_each(|(_, k)| *k = None);
        Ok(())
    }

    fn destroys_versions(&self) -> bool {
        true
    }

    fn ids(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<Vec<KeyId>> {
        let held = lock(&self.0);
        let versions = held
            .get(&(lake.clone(), source.clone()))
            .into_iter()
            .flatten();
        Ok(versions
            .filter(|(_, k)| k.is_some())
            .map(|(i, _)| i.clone())
            .collect())
    }
}

impl Keys {
    /// The keys a file keyring's file holds for `lake` (`<lake>.keys.json`,
    /// 058): each source's versions as hex, a destroyed source's none.
    pub(super) fn from_file(path: &std::path::Path, lake: &LakeId) -> Result<Keys, Failure> {
        let text = std::fs::read(path).doing("reading the key file")?;
        let ring: Value = serde_json::from_slice(&text).doing("the key file is no JSON")?;
        let key = |k: &Value| {
            let (id, hex) = (k[0].as_str()?, k[1].as_str()?);
            let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
            let bytes: Option<Vec<u8>> = (0..hex.len()).step_by(2).map(byte).collect();
            Some((KeyId::from(id), Some(<[u8; 32]>::try_from(bytes?).ok()?)))
        };
        let (mut held, mut apart) = (BTreeMap::new(), BTreeMap::new());
        for (source, versions) in ring["sources"].as_object().into_iter().flatten() {
            let of = |list: &str| -> Versions {
                let all = versions[list].as_array().into_iter().flatten();
                all.filter_map(key).collect()
            };
            let at = (lake.clone(), SourceId::from(source.as_str()));
            held.insert(at.clone(), of("keys"));
            apart.insert(at, of("apart"));
        }
        Ok(Keys(Mutex::new(held), Mutex::new(apart)))
    }

    /// Whether no key was ever made.
    #[cfg(test)]
    pub(crate) fn is_new(&self) -> bool {
        lock(&self.0).is_empty() && lock(&self.1).is_empty()
    }

    /// A copy of every key, as a backup of the key store holds them.
    pub(super) fn backup(&self) -> Keys {
        let apart = Mutex::new(lock(&self.1).clone());
        Keys(Mutex::new(lock(&self.0).clone()), apart)
    }

    /// Gives `id` of `source`, a version or a key apart, as `bytes`, or
    /// as none, the way a key store restored from another backup does.
    pub(super) fn give(
        &self,
        (lake, source): (&LakeId, &SourceId),
        id: &KeyId,
        bytes: Option<[u8; 32]>,
    ) {
        for held in [&self.0, &self.1] {
            let mut held = lock(held);
            let versions = held.entry((lake.clone(), source.clone())).or_default();
            for (_, k) in versions.iter_mut().filter(|(i, _)| i == id) {
                *k = bytes;
            }
        }
    }

    /// Take from `from` the keys of `source` this store holds none of,
    /// versions and keys apart, as a backup the host restored would.
    pub(super) fn restore(&self, from: &Keys, (lake, source): (&LakeId, &SourceId)) {
        let of = (lake.clone(), source.clone());
        for (held, was) in [(&self.0, &from.0), (&self.1, &from.1)] {
            let was = lock(was).get(&of).cloned().unwrap_or_default();
            let mut held = lock(held);
            let versions = held.entry(of.clone()).or_default();
            for key in was {
                if versions.iter().all(|(i, _)| *i != key.0) {
                    versions.push(key);
                }
            }
        }
    }

    /// The keys of deliveries sealed apart of `source` it holds, none
    /// destroyed.
    pub(super) fn apart(&self, lake: &LakeId, source: &SourceId) -> Vec<KeyId> {
        let held = lock(&self.1);
        let apart = held.get(&(lake.clone(), source.clone())).into_iter();
        let live = apart.flatten().filter(|(_, k)| k.is_some());
        live.map(|(i, _)| i.clone()).collect()
    }
}

/// The first version of `source`'s key `keys` holds for the lake.
pub(super) fn first(keys: &Keys, store: &dyn LakeStore, source: &str) -> Result<KeyId, Failure> {
    let ids = keys
        .ids(store.lake(), &source.into())
        .ok()
        .unwrap_or_default();
    ids.into_iter()
        .next()
        .ok_or_else(|| Failure::new(format!("the key store holds no key of `{source}`")))
}

/// Seams with `keys` as the key store, and the suite's backing.
pub(crate) fn with(keys: &Arc<Keys>) -> Seams {
    Seams {
        keys: Some(keys.clone()),
        backings: crate::backing::backings(),
        ..Seams::default()
    }
}

/// `person`, keyed by `id`: `name` erasable and `city` not, each a
/// source's, and `note` an author's.
pub(super) fn person() -> lakelands_api::ontology::TypeDecl {
    let name = FieldDecl {
        erasable: true,
        ..sourced("name", StorageKind::Text)
    };
    let fields = vec![
        FieldDecl {
            required: true,
            ..sourced("id", StorageKind::Text)
        },
        name,
        sourced("city", StorageKind::Text),
        field("note", StorageKind::Text),
    ];
    lakelands_api::ontology::TypeDecl {
        key: vec!["id".into()],
        ..type_decl("person", fields)
    }
}

/// The `record_ingested` events after `after`.
async fn ingested(store: &dyn LakeStore, after: Position) -> Result<Vec<Event>, Failure> {
    let events = events_after(store, after).await?;
    let ingested = |e: &Event| matches!(e.body, EventBody::RecordIngested { .. });
    Ok(events.into_iter().filter(ingested).collect())
}

/// A member of an ingested event's patch.
fn stored(e: &Event, f: &str) -> Value {
    match &e.body {
        EventBody::RecordIngested { patch, .. } => patch.get(f).cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

/// The box an ingested event seals its members in, if it has one.
fn boxed(e: &Event) -> Option<&str> {
    e.sealed.as_ref()?.boxed.as_deref()
}

/// Whether `e` holds none of `needles` outside its box. The box is random
/// ciphertext, so a short word can occur in its text by chance; the
/// plaintext is looked for in everything else the event carries.
pub(crate) fn plain_outside_box(e: &Event, needles: &[&str]) -> bool {
    let mut bare = e.clone();
    if let Some(s) = bare.sealed.as_mut() {
        s.boxed = None;
    }
    let text = json!(bare).to_string();
    !needles.iter().any(|n| text.contains(n))
}

/// The value of `f` in `person` `key` at the head.
pub(super) async fn read(l: &Lake, key: &str, f: &str) -> Result<Value, Failure> {
    let r = l.read("person", key).await?;
    Ok(r.fields.get(f).cloned().unwrap_or(Value::Null))
}

/// Opens the lake again with `seams`, naming `what` if that fails.
pub(crate) async fn again(
    reopen: &Reopen,
    store: Store,
    seams: Seams,
    what: &str,
) -> Result<Store, Failure> {
    (reopen)(store, seams)
        .await
        .doing(format!("opening the lake again {what} failed"))
}

async fn a_sources_value_of_an_erasable_field_is_sealed_in_the_log_and_read_plain(
    store: Store,
    reopen: Reopen,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let ada = |k: &str| source_record("person", k, json!({"id": k, "name": "Ada", "city": "Oslo"}));
    let before = store.head().await.must("reading the head")?;
    let unbound = l.ingest("crm", vec![ada("p1")]).await;
    ensure!(
        matches!(&unbound, Err(Error::Unbound { seam }) if **seam == Seam::KeyStore),
        "an erasable value with no key store bound must be refused as unbound, the key store; it answered {unbound:?}"
    );
    let head = store.head().await.must("reading the head")?;
    ensure!(head == before, "the refused ingest appended up to {head}");
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.ingest("crm", vec![ada("p1")])
        .await
        .must("ingesting p1")?;
    let events = ingested(store.as_ref(), before).await?;
    let [e] = events.as_slice() else {
        fail!("one `record_ingested` was expected, the log holds {events:?}");
    };
    let k = first(&keys, store.as_ref(), "crm")?;
    let sealed = e.sealed.as_ref().map(|s| (&s.key, s.fields.clone()));
    ensure!(
        sealed == Some((&k, vec!["name".into()])),
        "the event's `sealed` names key `{k}` and the field `name`; it is {:?}",
        e.sealed
    );
    let grant = json!({"default": "read", "types": {"person": {"fields": {"name": "none"}}}});
    let who = super::only::holder(store.as_ref(), "nameless", grant);
    let (feed, all) = (store.feed(), Default::default());
    let batch = feed.poll(&who, before.next(), &all, u32::MAX).await;
    let told = batch.must("polling without `name`")?.events;
    ensure!(
        told.iter().all(|t| t.position != e.position),
        "a reader not shown `name` was told the event that seals it"
    );
    let base64 = boxed(e).is_some_and(|s| !s.is_empty() && s.len() % 4 == 0)
        && plain_outside_box(e, &["Ada"]);
    ensure!(
        base64 && stored(e, "name").is_null(),
        "the log holds `name` in `sealed.box` as base64 that is not the plaintext, and not in the patch; it holds {e:?}"
    );
    ensure!(
        stored(e, "city") == json!("Oslo"),
        "`city` is not erasable and stays plaintext in the log; it holds {}",
        stored(e, "city")
    );
    ensure!(
        read(&l, "p1", "name").await? == json!("Ada"),
        "`p1` reads the plaintext `name`"
    );
    let head = store.head().await.must("reading the head")?;
    l.ingest("crm", vec![ada("p1")])
        .await
        .must("ingesting p1 again")?;
    let again_head = store.head().await.must("reading the head")?;
    ensure!(
        again_head == head,
        "the same value against the same state appends nothing; the head moved from {head} to {again_head}"
    );
    l.ingest("crm", vec![ada("p2")])
        .await
        .must("ingesting p2")?;
    let bob = source_record("person", "p1", json!({"name": "Bob"}));
    l.ingest("crm", vec![bob])
        .await
        .must("ingesting Bob into p1")?;
    l.ingest("crm", vec![ada("p1")])
        .await
        .must("ingesting Ada into p1 again")?;
    let events = ingested(store.as_ref(), before).await?;
    let names: Vec<Option<&str>> = events.iter().map(boxed).collect();
    ensure!(
        names.len() == 4
            && names.iter().all(Option::is_some)
            && names[0] != names[1]
            && names[0] != names[3]
            && names[2] != names[3],
        "p1, p2, Bob into p1 and Ada into p1 again append four events whose boxes all differ; the log holds {names:?}"
    );
    store.rebuild().await.must("rebuilding the lake")?;
    for (key, want) in [("p1", "Ada"), ("p2", "Ada")] {
        let v = read(&l, key, "name").await?;
        ensure!(
            v == json!(want),
            "after a rebuild `{key}` reads `name` {want}; it reads {v}"
        );
    }
    Ok(())
}

async fn a_records_sealed_members_are_sealed_in_one_box(store: Store, reopen: Reopen) -> Held {
    let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/log-format/sealed-bytes.json");
    let keys = Arc::new(Keys::from_file(&file, store.lake())?);
    let store = again(&reopen, store, with(&keys), "with the kept key").await?;
    let l = Lake::of(store.as_ref());
    let before = store.head().await.must("reading the head")?;
    l.declare_json(json!({"declare": "function", "name": "shout",
        "backing": crate::backing::KIND,
        "inputs": [{"name": "name", "type": {"kind": "text"}}],
        "config": {"token": "one_box", "echo": "name"}}))
        .await?;
    let mut t = person();
    t.fields.push(FieldDecl {
        erasable: true,
        ..sourced("email", StorageKind::Text)
    });
    t.fields
        .push(computed_by("loud", StorageKind::Text, "shout", &["name"]));
    l.declare(t).await?;
    let ada = || {
        let ada = json!({"id": "p1", "name": "Ada", "email": "ada@example.org", "city": "Oslo"});
        source_record("person", "p1", ada)
    };
    l.ingest("crm", vec![ada()]).await.must("ingesting p1")?;
    let kept = std::fs::read(&file).doing(format!("reading {file:?}"))?;
    let kept: Value = serde_json::from_slice(&kept).doing(format!("{file:?}"))?;
    let wrote: Vec<Value> = (events_after(store.as_ref(), before).await?.iter())
        .filter_map(|e| match &e.body {
            EventBody::Declared { schema_hash, .. } => schema_hash.as_ref().map(|h| json!(h)),
            EventBody::RecordIngested { .. } => Some(json!([e.id, e.sealed])),
            EventBody::OutputRecorded { input, output, .. } => {
                Some(json!([input, output, e.sealed]))
            }
            _ => None,
        })
        .collect();
    ensure!(
        json!(wrote) == kept["wrote"],
        "the schema hash, the ingest's id and box and the output's digest and box are the bytes kept for them, {}; they are {}",
        kept["wrote"],
        json!(wrote)
    );
    let events = ingested(store.as_ref(), before).await?;
    let [e] = events.as_slice() else {
        fail!("one `record_ingested` was expected, the log holds {events:?}");
    };
    let mut fields = e
        .sealed
        .as_ref()
        .map(|s| s.fields.clone())
        .unwrap_or_default();
    fields.sort();
    ensure!(
        fields == ["email", "name"],
        "`sealed.fields` names `email` and `name`; it is {:?}",
        e.sealed
    );
    let one = boxed(e).is_some_and(|b| !b.is_empty()) && plain_outside_box(e, &["Ada", "ada@"]);
    let out = stored(e, "name").is_null() && stored(e, "email").is_null();
    ensure!(
        one && out && stored(e, "city") == json!("Oslo"),
        "one `sealed.box` holds `name` and `email`, which the patch leaves out, and `city` stays in the patch; the event is {e:?}"
    );
    let back = async || -> Held {
        for (f, want) in [
            ("name", "Ada"),
            ("email", "ada@example.org"),
            ("loud", "Ada"),
        ] {
            let v = read(&l, "p1", f).await?;
            ensure!(v == json!(want), "`p1` reads `{f}` {want}; it reads {v}");
        }
        Ok(())
    };
    back().await?;
    let head = store.head().await.must("reading the head")?;
    l.ingest("crm", vec![ada()])
        .await
        .must("ingesting p1 again")?;
    let again_head = store.head().await.must("reading the head")?;
    ensure!(
        again_head == head,
        "the same values against the same state append nothing; the head moved from {head} to {again_head}"
    );
    let bob = source_record("person", "p1", json!({"name": "Bob"}));
    l.ingest("crm", vec![bob])
        .await
        .must("ingesting Bob into p1")?;
    l.ingest("crm", vec![ada()])
        .await
        .must("ingesting Ada into p1 again")?;
    let events = ingested(store.as_ref(), before).await?;
    let boxes: Vec<Option<&str>> = events.iter().map(boxed).collect();
    ensure!(
        boxes.len() == 3 && boxes.iter().all(Option::is_some) && boxes[0] != boxes[2],
        "the same values at a later version seal to another box; the log holds {boxes:?}"
    );
    store.rebuild().await.must("rebuilding the lake")?;
    back().await?;
    // An author's note keeps `p1` when crm, which brought it, is forgotten.
    l.upsert("person", "p1", json!({"note": "kept"})).await?;
    let crm: SourceId = "crm".into();
    let report = store.forget_preflight(&crm).await.must("the preflight")?;
    store
        .forget_source(&crm, Some(&report.report_id))
        .await
        .must("forgetting crm")?;
    for f in ["name", "email"] {
        let v = read(&l, "p1", f).await?;
        ensure!(
            v.is_null(),
            "once crm is forgotten `p1` reads no `{f}`; it reads {v}"
        );
    }
    Ok(())
}

async fn erasable_is_declared_on_a_sources_own_field_alone_and_stays(
    store: Store,
    _: Reopen,
) -> Held {
    let l = Lake::of(store.as_ref());
    // The store answers before the declarations it refuses are sent.
    l.declare(person()).await?;
    let erasable = |f: FieldDecl| FieldDecl {
        erasable: true,
        ..f
    };
    let reference = FieldDecl {
        ty: FieldType {
            target: Some("person".into()),
            ..FieldType::kind(StorageKind::Reference)
        },
        authority: Authority::Source,
        ..field("friend", StorageKind::Reference)
    };
    let id = || FieldDecl {
        required: true,
        ..field("id", StorageKind::Text)
    };
    for (f, case) in [
        (
            erasable(FieldDecl {
                authority: Authority::Source,
                ..id()
            }),
            "erasable_key",
        ),
        (erasable(reference), "erasable_reference"),
        (
            erasable(field("note", StorageKind::Text)),
            "erasable_authored",
        ),
    ] {
        let name = f.name.clone();
        let mut t = person();
        t.fields.retain(|g| g.name != name);
        t.fields.push(f);
        let what = format!("declaring `{name}` erasable");
        refused_like(
            &what,
            l.try_declare(t).await,
            &json!({"code": case, "at": [{"code": "erasable"}]}),
        )?;
    }
    let mut dropped = person();
    dropped.fields.iter_mut().for_each(|f| f.erasable = false);
    let what = "declaring `name` without `erasable`";
    refused_like(
        what,
        l.try_declare(dropped).await,
        &json!({"code": "erasable_dropped"}),
    )?;
    let d = l.describe_type("person").await?;
    let shown: Vec<_> = d
        .fields
        .iter()
        .filter(|f| f.erasable)
        .map(|f| f.name.as_str())
        .collect();
    ensure!(
        shown == ["name"],
        "`describe` shows `name` alone as erasable; it shows {shown:?}"
    );
    Ok(())
}

/// The type `name`, `raw` and `plain` a source's, those of `erasable`
/// erasable, and each of `computed` computed as it says.
fn keyed(
    name: &str,
    key: &[&str],
    erasable: &[&str],
    computed: &[(&str, Value)],
) -> Result<lakelands_api::ontology::TypeDecl, Failure> {
    let own = ["raw", "plain"].map(|f| {
        json!({"name": f, "type": {"kind": "text"}, "authority": "source",
               "required": true, "erasable": erasable.contains(&f)})
    });
    let computed = computed.iter().map(|(f, how)| {
        let mut field = json!({"name": f, "type": {"kind": "text"}, "required": true});
        let source = how == "source";
        field["authority"] = json!(if source { "source" } else { "derived" });
        for (k, v) in how.as_object().into_iter().flatten() {
            field[k] = v.clone();
        }
        field
    });
    let fields: Vec<Value> = own.into_iter().chain(computed).collect();
    serde_json::from_value(json!({"name": name, "key": key, "fields": fields}))
        .map_err(|e| Failure::new(format!("the check's type does not read: {e}")))
}

async fn a_change_of_a_type_keeps_what_its_erasable_fields_say_out_of_its_key(
    store: Store,
    reopen: Reopen,
) -> Held {
    let keys = Arc::new(Keys::default());
    let store = again(&reopen, store, with(&keys), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    let id = || ("id", json!("source"));
    let by = |e: &str| json!({ "derived": e });
    let shared = || json!({"authority": "shared"});
    let k = || ("k", by("lower(plain)"));
    // Each type has `grp` computed from `of`, `k` from `plain`, and `raw`
    // alone is erasable.
    let before = |name: &str, of: &str| {
        let grp = ("grp", by(&format!("lower({of})")));
        keyed(name, &["id"], &["raw"], &[id(), grp, k()])
    };
    // What a type becomes: its key, the fields beside `id`, `raw` and
    // `plain`, the field dropped and what is renamed.
    type Row<'a> = (
        &'a str,
        Vec<(&'a str, Value)>,
        &'a str,
        &'a [(&'a str, &'a str)],
    );
    let source = || json!("source");
    let upper = || ("k", by("upper(grp)"));
    let key = "erasable_key";
    let seal = "erasable_dropped";
    let rows: Vec<(Row, &str)> = vec![
        (("grp", vec![("grp", source())], "", &[]), key),
        (("grp", vec![("grp", shared())], "", &[]), key),
        (("g", vec![("g", source())], "", &[("grp", "g")]), key),
        (("grp", vec![("grp", source())], "raw", &[]), key),
        (("k", vec![("grp", source()), upper()], "", &[]), key),
        (("id", vec![("grp", source()), k()], "", &[]), seal),
        (
            ("id", vec![("g", shared()), k()], "", &[("grp", "g")]),
            seal,
        ),
    ];
    let to = |name: &str, (key, fields, dropped, _): &Row| {
        let all: Vec<_> = [id()].into_iter().chain(fields.iter().cloned()).collect();
        let mut t = keyed(name, &[*key], &["raw"], &all)?;
        t.fields.retain(|f| f.name.as_str() != *dropped);
        Ok::<_, Failure>(t)
    };
    let migration = |t, renames: &[(&str, &str)]| lakelands_api::write::Migration {
        renames: (renames.iter().map(|(a, b)| ((*a).into(), (*b).into()))).collect(),
        ..crate::fixture::migration(t)
    };
    let sent = |ty: &str| {
        let fields = json!({"id": "1", "raw": "Ada", "plain": "Bob"});
        l.ingest("crm", vec![source_record(ty, "1", fields)])
    };
    let mut taken = Vec::new();
    for (i, (row, case)) in rows.iter().enumerate() {
        let (secret, open) = (format!("secret{i}"), format!("open{i}"));
        for (name, of) in [(&secret, "raw"), (&open, "plain")] {
            l.declare(before(name, of)?).await?;
            sent(name).await.must("a record")?;
        }
        let head = store.head().await.must("the head")?;
        let m = migration(to(&secret, row)?, row.3);
        let said = json!({ "code": case });
        let what = format!("migrating to {}", json!(m));
        taken.extend(refused_like(&what, l.cat.migrate(&l.own, m).await, &said).err());
        if *case == seal && row.3.is_empty() {
            let answer = l.try_declare(to(&secret, row)?).await;
            taken.extend(refused_like("declaring it", answer, &said).err());
        }
        ensure!(
            store.head().await.must("the head")? == head,
            "it appends nothing"
        );
        l.migrate_renaming(to(&open, row)?, row.3).await?;
        // With no record nothing computed is held, so its key alone is judged.
        if *case == seal {
            let none = format!("none{i}");
            l.declare(before(&none, "raw")?).await?;
            l.migrate_renaming(to(&none, row)?, row.3).await?;
        }
    }
    // `raw` renamed, with `erasable` and without, and a key that reads it.
    for (i, (key, kept)) in [("id", false), ("raw2", false), ("k", false), ("id", true)]
        .into_iter()
        .enumerate()
    {
        let name = format!("named{i}");
        let k = |of: &str| ("k", by(&format!("lower({of})")));
        l.declare(keyed(&name, &["id"], &["raw"], &[id(), k("raw")])?)
            .await?;
        sent(&name).await.must("a record")?;
        let raw2 = ("raw2", json!({"authority": "source", "erasable": kept}));
        let mut t = keyed(&name, &[key], &[], &[id(), raw2, k("raw2")])?;
        t.fields.retain(|f| f.name.as_str() != "raw");
        let renames = [("raw", "raw2")];
        if kept {
            l.migrate_renaming(t, &renames).await?;
            continue;
        }
        let planned = l.cat.migrate(&l.own, migration(t, &renames)).await;
        let said = json!({ "code": seal });
        taken.extend(refused_like(&format!("renaming, keyed by {key}"), planned, &said).err());
    }
    // Computed from `plain` instead, by the type or by its function: a live
    // record takes the new value, a retired one keeps what it has.
    for (i, (of, retired)) in [("raw", true), ("raw", false), ("plain", true)]
        .into_iter()
        .enumerate()
    {
        let (own, called) = (format!("own{i}"), format!("called{i}"));
        let small = format!("small{i}");
        let function = |of: &str| {
            json!({"declare": "function", "name": small, "backing": "expr",
                   "expr": format!("lower({of})"), "inputs": [{"name": of, "type": {"kind": "text"}}]})
        };
        let grp = |of: &str| ("grp", by(&format!("lower({of})")));
        let owned = |key: &str, of: &str| keyed(&own, &[key], &["raw"], &[id(), grp(of)]);
        l.declare_json(function(of)).await?;
        l.declare(owned("id", of)?).await?;
        let calls = ("grp", json!({ "function": small }));
        l.declare(keyed(&called, &["id"], &["raw"], &[id(), calls])?)
            .await?;
        for name in [&own, &called] {
            sent(name).await.must("a record")?;
            if retired {
                l.retire(name, "1").await?;
            }
        }
        let ways = [
            json!(Declaration::Type(owned("id", "plain")?)),
            function("plain"),
        ];
        for way in ways {
            let way = serde_json::from_value(way)
                .map_err(|e| Failure::new(format!("a declaration does not read: {e}")))?;
            let answer = l.cat.declare(&l.own, way).await;
            if of == "raw" && retired {
                let said = json!({ "code": seal });
                taken.extend(refused_like("computing it from `plain`", answer, &said).err());
            } else {
                answer.must("nothing kept is erasable")?;
            }
        }
        if !retired {
            l.migrate(owned("grp", "plain")?).await?;
        }
    }
    ensure!(taken.is_empty(), "each is refused; not so: {taken:#?}");
    Ok(())
}

async fn a_key_computed_from_an_erasable_field_is_refused(store: Store, _: Reopen) -> Held {
    let l = Lake::of(store.as_ref());
    let function = |of: &str| {
        json!({"declare": "function", "name": "small", "backing": "expr",
               "expr": format!("lower({of})"), "inputs": [{"name": of, "type": {"kind": "text"}}]})
    };
    l.declare_json(function("plain")).await?;
    let by = |e: &str| json!({ "derived": e });
    let small = || json!({"function": "small"});
    let source = || json!("source");
    let of_key = json!({"code": "erasable_key", "at": [{"code": "field", "name": "k"}]});

    // What stands before each is declared again: the key a source's, or
    // computed from `plain`, itself, through `mid` or by a function.
    let raw = &["raw"][..];
    let stand = [
        keyed("sent", &["k"], raw, &[("k", source())])?,
        keyed("pair", &["plain", "k"], raw, &[("k", source())])?,
        keyed(
            "open",
            &["k"],
            &[],
            &[("mid", by("lower(raw)")), ("k", by("upper(mid)"))],
        )?,
        keyed(
            "mid",
            &["k"],
            raw,
            &[("mid", by("lower(plain)")), ("k", by("upper(mid)"))],
        )?,
        keyed("called", &["k"], raw, &[("k", small())])?,
    ];
    for t in &stand {
        l.declare(t.clone()).await?;
    }
    let head = store.head().await.must("the head")?;

    let lower = || [("k", by("lower(raw)"))];
    let through = || [("mid", by("lower(raw)")), ("k", by("upper(mid)"))];
    let refused = [
        keyed("new", &["k"], raw, &lower())?,
        keyed(
            "new",
            &["k"],
            raw,
            &[("k", by("concat('m-', upper(trim(raw)))"))],
        )?,
        keyed(
            "new",
            &["k"],
            raw,
            &[("k", by("if(raw is null, 'a', 'b')"))],
        )?,
        keyed("new", &["k"], raw, &through())?,
        keyed("new", &["plain", "k"], raw, &lower())?,
        keyed("new", &["k", "plain"], raw, &through())?,
        keyed("sent", &["k"], raw, &lower())?,
        keyed("pair", &["plain", "k"], raw, &lower())?,
        keyed("open", &["k"], raw, &through())?,
        keyed("mid", &["k"], raw, &through())?,
        keyed("called", &["k"], &["raw", "plain"], &[("k", small())])?,
    ];
    let mut taken = Vec::new();
    for (i, mut t) in refused.into_iter().enumerate() {
        if t.name.as_str() == "new" {
            t.name = format!("new{i}").into();
        }
        let what = format!("declaring {}", json!(t));
        let answer = l.try_declare(t).await;
        taken.extend(refused_like(&what, answer, &of_key).err());
    }
    ensure!(taken.is_empty(), "each is refused; not so: {taken:#?}");
    let again = serde_json::from_value(function("raw"))
        .map_err(|e| Failure::new(format!("the check's function does not read: {e}")))?;
    refused_like(
        "declaring the function a key calls over an erasable field",
        l.cat.declare(&l.own, again).await,
        &json!({"code": "erasable_key"}),
    )?;
    // A key only a migration changes, to one computed from `raw`.
    let moved = keyed(
        "sent",
        &["m"],
        raw,
        &[("k", source()), ("m", by("lower(raw)"))],
    )?;
    let planned = l
        .cat
        .migrate(&l.own, crate::fixture::migration(moved))
        .await;
    let of_key = json!({"code": "erasable_key", "at": [{"code": "field", "name": "m"}]});
    refused_like("migrating a key", planned, &of_key)?;
    let after = store.head().await.must("the head")?;
    ensure!(after == head, "a refused declaration appends nothing");
    // The same types as they stand, and one keyed beside `raw`.
    for t in stand {
        l.declare(t).await?;
    }
    let beside = [("k", by("lower(plain)")), ("mid", by("lower(raw)"))];
    l.declare(keyed("beside", &["k"], raw, &beside)?).await?;
    Ok(())
}

async fn a_key_computed_from_an_erasable_field_is_left_only_where_it_says_the_value(
    store: Store,
    given: Given,
) -> Held {
    let by = |e: &str| json!({ "derived": e });
    let grp = |of: &str| ("grp", by(&format!("lower({of})")));
    let sent = || ("grp", json!("source"));
    let before = |name: &str, key: &[&str], grp| {
        let mut t = keyed(name, key, &["raw"], &[("id", json!("source")), grp])?;
        // Neither is required, so a record can lose its value.
        for f in t.fields.iter_mut() {
            f.required = !["raw", "grp"].contains(&f.name.as_str());
        }
        Ok::<_, Failure>(t)
    };
    let g = || ("g", json!("source"));
    let (whole, parts) = (&["grp"][..], &["plain", "grp"][..]);
    let seal = Some("erasable_dropped");
    // The key it has, whether its records are retired, what `grp` becomes,
    // the key it moves to (none: declared again with the one it has), and
    // how that is refused where a record's value is not its key's.
    type Row<'a> = (
        &'a [&'a str],
        bool,
        Option<(&'a str, Value)>,
        Option<&'a str>,
        Option<&'a str>,
    );
    let rows: Vec<Row> = vec![
        (whole, false, Some(sent()), Some("id"), seal),
        (whole, true, Some(grp("plain")), Some("id"), seal),
        (whole, false, Some(grp("plain")), Some("id"), None),
        (parts, false, Some(sent()), Some("id"), seal),
        (whole, false, Some(g()), Some("id"), seal),
        (whole, false, Some(sent()), None, seal),
        (whole, true, Some(grp("plain")), None, seal),
        (whole, false, Some(grp("raw")), Some("id"), None),
        (whole, false, None, Some("id"), None),
    ];
    // What the first record's `raw` becomes: nothing new, no value, the
    // key's other part, and another value.
    let news = [
        None,
        Some(Value::Null),
        Some(json!("bob")),
        Some(json!("ZSecret")),
    ];
    let name = |i: usize, n: usize| format!("t{i}x{n}");
    let keys = Arc::new(Keys::default());
    let store = again(&given.reopen, store, with(&keys), "with a key store").await?;
    // `:` is escaped in a key; the last is an occurrence.
    let held = [("Ad:a", "ad%3Aa"), ("Eve", "eve"), ("Eve", "eve:#2")];
    let at = |key: &[&str], k: &str| match key.len() {
        1 => k.to_owned(),
        _ => format!("bob:{k}"),
    };
    let mut older = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        for n in 0..news.len() {
            let (l, ty) = (Lake::of(store.as_ref()), name(i, n));
            l.declare(before(&ty, row.0, sent())?).await?;
            for (id, (raw, k)) in held.iter().enumerate() {
                let fields = json!({"id": id.to_string(), "raw": raw, "plain": "bob"});
                l.ingest("crm", vec![source_record(&ty, &at(row.0, k), fields)])
                    .await
                    .must("a record under its key")?;
            }
            older.push(Declaration::Type(before(&ty, row.0, grp("raw"))?));
        }
    }
    let store = crate::fixture::declared_below(store, &given, older).await?;
    let store = again(&given.reopen, store, with(&keys), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    let mut wrong = Vec::new();
    for (i, (key, retired, field, moved, refused)) in rows.iter().enumerate() {
        for (n, new) in news.iter().enumerate() {
            let ty = name(i, n);
            if let Some(raw) = new {
                let fields = json!({"id": "0", "raw": raw, "plain": "bob"});
                l.ingest("crm", vec![source_record(&ty, &at(key, held[0].1), fields)])
                    .await
                    .must("an update under the same key")?;
            }
            if *retired {
                for (_, k) in &held {
                    l.retire(&ty, &at(key, k)).await?;
                }
            }
            let fields: Vec<_> = [("id", json!("source"))]
                .into_iter()
                .chain(field.clone())
                .collect();
            let to = |key: &[&str]| lax(keyed(&ty, key, &["raw"], &fields)?);
            let what = format!("{ty}: {key:?} to {moved:?} with {field:?}, `raw` then {new:?}");
            let head = store.head().await.must("the head")?;
            let t = to(moved.as_ref().map_or(*key, std::slice::from_ref))?;
            let answer = changed(&l, t, moved.is_some()).await;
            if let (Some(code), 2..) = (refused, n) {
                wrong.extend(refused_like(&what, answer, &json!({ "code": code })).err());
                if store.head().await.must("the head")? != head {
                    wrong.push(Failure::new(format!("{what} appends")));
                }
                continue;
            }
            if let Err(e) = answer {
                wrong.push(Failure::new(format!("{what}: {e}")));
                continue;
            }
            // Cured, and `grp` computed from `raw` still makes no key.
            if field.as_ref() == Some(&grp("raw")) {
                let m = crate::fixture::migration(to(&["grp"])?);
                let said = json!({"code": "erasable_key"});
                wrong.extend(refused_like(&what, l.cat.migrate(&l.own, m).await, &said).err());
            }
        }
    }
    ensure!(
        wrong.is_empty(),
        "each answers as it must; not so: {wrong:#?}"
    );
    store.rebuild().await.must("a rebuild")?;
    for e in log_events(store.as_ref()).await? {
        let open = plain_outside_box(&e, &["ZSecret", "zsecret"]);
        ensure!(open, "the event at {} holds the later value", e.position);
    }
    Ok(())
}

/// `t` with no field required but `id` and `plain`, so a record can lose
/// its value.
fn lax(mut t: lakelands_api::ontology::TypeDecl) -> Result<TypeDecl, Failure> {
    for f in t.fields.iter_mut() {
        f.required = ["id", "plain"].contains(&f.name.as_str());
    }
    Ok(t)
}

/// Changes a type to `t`, by a migration that is applied where `moved`,
/// `grp` renamed to `g` where `t` has one, or else by a declaration.
async fn changed(l: &Lake, t: TypeDecl, moved: bool) -> Result<(), Error> {
    if !moved {
        return l.try_declare(t).await.map(drop);
    }
    let mut m = crate::fixture::migration(t);
    if m.to.fields.iter().any(|f| f.name.as_str() == "g") {
        m.renames = vec![("grp".into(), "g".into())];
    }
    let report = l.cat.migrate(&l.own, m.clone()).await?;
    let id = report.data.report_id;
    l.cat.migrate_apply(&l.own, m, &id).await.map(drop)
}

async fn a_key_whose_value_cannot_be_read_is_not_left(store: Store, given: Given) -> Held {
    let by = |e: &str| ("grp", json!({ "derived": e }));
    let low = || by("lower(raw)");
    let or = || by("if(raw is null, 'eve', lower(raw))");
    let sent = || ("grp", json!("source"));
    let g = || ("g", json!("source"));
    // How `grp`, the key, is computed, whether the record is retired, what
    // `grp` becomes, whether the key moves to `id`, whose value `raw` is,
    // and whether the change is refused while `crm`'s keys are left behind.
    let rows = [
        (low(), false, Some(sent()), true, "crm", true),
        (low(), true, Some(by("lower(plain)")), true, "crm", true),
        (low(), false, Some(sent()), false, "crm", true),
        (low(), true, Some(by("lower(plain)")), false, "crm", true),
        (low(), false, Some(g()), true, "crm", true),
        (or(), false, Some(sent()), true, "crm", true),
        (low(), false, Some(low()), true, "crm", false),
        (low(), false, None, true, "crm", false),
        (low(), false, Some(sent()), true, "erp", false),
    ];
    // Each with and without provenance, `raw` its key's value or a later.
    let each =
        || (0..rows.len() * 4).map(|n| (format!("t{n}"), &rows[n / 4], n & 1 > 0, n & 2 > 0));
    let typed = |ty: &str, key: &str, erp: bool, bare: bool, grp: Option<(&'static str, Value)>| {
        // Beside an erased `raw`, `plain` is what was left behind.
        let erasable = if erp { &["raw", "plain"][..] } else { &["raw"] };
        let fields: Vec<_> = [("id", json!("source"))].into_iter().chain(grp).collect();
        let mut t = lax(keyed(ty, &[key], erasable, &fields)?)?;
        t.field_meta = !bare;
        Ok::<_, Failure>(t)
    };
    let was = Arc::new(Keys::default());
    let store = again(&given.reopen, store, with(&was), "with a key store").await?;
    let mut older = Vec::new();
    for (ty, (grp, _, _, _, from, _), bare, _) in each() {
        let (l, erp) = (Lake::of(store.as_ref()), *from == "erp");
        l.declare(typed(&ty, "grp", erp, bare, Some(sent()))?)
            .await?;
        let first = source_record(&ty, "eve", json!({"id": "0", "plain": "bob"}));
        l.ingest("crm", vec![first]).await.must("a record")?;
        older.push(Declaration::Type(typed(
            &ty,
            "grp",
            erp,
            bare,
            Some(grp.clone()),
        )?));
    }
    let store = crate::fixture::declared_below(store, &given, older).await?;
    let store = again(&given.reopen, store, with(&was), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    for (ty, (_, retired, _, _, from, _), _, later) in each() {
        for raw in ["Eve", "ZSecret"].iter().take(1 + usize::from(later)) {
            let value = source_record(&ty, "eve", json!({ "raw": raw }));
            l.ingest(from, vec![value]).await.must("a value")?;
        }
        if *retired {
            l.retire(&ty, "eve").await?;
        }
    }
    let erp = SourceId::from("erp");
    let report = store.forget_preflight(&erp).await.must("a preflight")?;
    let forgot = store.forget_source(&erp, Some(&report.report_id)).await;
    forgot.must("forgetting `erp`")?;
    let Some(location) = given.location.clone() else {
        return Err(Failure::new("the harness names no location of the lake"));
    };
    let human = PrincipalKind::Human;
    let ask = crate::Leaving {
        source: None,
        by: principal(store.as_ref(), human, "ops", Grants::default()),
        preflight: false,
    };
    store.close().await.must("closing the lake")?;
    let now = Arc::new(Keys::default());
    match (given.leave)(location.clone(), with(&now), ask).await {
        Err(Error::Unbound { .. }) => return Ok(()),
        left => left.must("the act")?,
    };
    let store = again(&given.reopen, store, with(&now), "after the act").await?;
    let l = Lake::of(store.as_ref());
    let mut wrong = Vec::new();
    for back in [false, true] {
        if back {
            now.restore(&was, (store.lake(), &"crm".into()));
            store.rebuild().await.must("a rebuild")?;
        }
        for (ty, (_, _, grp, moved, from, left), bare, later) in each() {
            if back && !left {
                continue;
            }
            let what = format!("{ty}: {grp:?}, moved {moved}, bare {bare}, later {later}, {back}");
            let key = if *moved { "id" } else { "grp" };
            let t = typed(&ty, key, *from == "erp", bare, grp.clone())?;
            let answer = changed(&l, t, *moved).await;
            if *left && (later || !back) {
                let said = json!({"code": "erasable_dropped"});
                wrong.extend(refused_like(&what, answer, &said).err());
            } else if let Err(e) = answer {
                wrong.push(Failure::new(format!("{what}: {e}")));
            }
            if back && later && *moved {
                let mut t = typed(&ty, "grp", false, bare, Some(sent()))?;
                t.fields
                    .iter_mut()
                    .for_each(|f| f.required |= f.name.as_str() == "grp");
                if changed(&l, t, true).await.is_ok() {
                    wrong.push(Failure::new(format!("{what}: the later value makes a key")));
                }
            }
        }
    }
    for e in log_events(store.as_ref()).await? {
        if !plain_outside_box(&e, &["ZSecret", "zsecret"]) {
            wrong.push(Failure::new(format!(
                "{} holds the later value",
                e.position
            )));
        }
    }
    ensure!(
        wrong.is_empty(),
        "each answers as it must; not so: {wrong:#?}"
    );
    Ok(())
}

async fn a_key_the_key_store_does_not_give_fails_closed(store: Store, reopen: Reopen) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let ada = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    l.ingest("crm", vec![ada]).await.must("ingesting p1")?;
    let k = first(&keys, store.as_ref(), "crm")?;
    let other = Arc::new(Keys::default());
    let store = again(&reopen, store, with(&other), "with another key store").await?;
    let named = |s: &Situation| matches!(s, Situation::KeyMissing { source, key } if source == "crm" && key == &k);
    // A key store that lost the key is never asked for a new one: the
    // write is refused, and nothing is appended.
    let before = store.head().await.must("reading the head")?;
    let l = Lake::of(store.as_ref());
    let bob = source_record("person", "p2", json!({"id": "p2", "name": "Bob"}));
    let refused = l.ingest("crm", vec![bob]).await;
    ensure!(
        matches!(&refused, Err(Error::Unavailable { situation }) if named(situation)),
        "an ingest of `crm` into a lake that holds its sealed values, with a key store that lost its key `{k}`, must answer unavailable naming them; it answered {refused:?}"
    );
    let head = store.head().await.must("reading the head")?;
    ensure!(head == before, "the refused ingest appended up to {head}");
    let none = other
        .ids(store.lake(), &"crm".into())
        .ok()
        .unwrap_or_default();
    ensure!(
        none.is_empty(),
        "the key store was given no key of `crm`; it holds {none:?}"
    );
    let rebuilt = store.rebuild().await;
    ensure!(
        matches!(&rebuilt, Err(Error::Unavailable { situation }) if named(situation)),
        "a rebuild whose key store does not give `crm`'s key `{k}` must answer unavailable naming them; it answered {rebuilt:?}"
    );
    let store = again(&reopen, store, with(&keys), "with its key store").await?;
    store
        .rebuild()
        .await
        .must("rebuilding with the key store")?;
    let l = Lake::of(store.as_ref());
    let v = read(&l, "p1", "name").await?;
    ensure!(
        v == json!("Ada"),
        "rebuilt with its key store, `p1` reads `name` Ada; it reads {v}"
    );
    Ok(())
}

async fn an_output_computed_from_a_sources_erasable_values_is_sealed_under_its_key(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    let kind = crate::backing::KIND;
    let text = json!({"kind": "text"});
    let config = json!({"token": "sealed_output", "echo": "name"});
    l.declare_json(
        json!({"declare": "function", "name": "shout", "backing": kind,
        "inputs": [{"name": "name", "type": text}], "config": config}),
    )
    .await?;
    l.declare_json(
        json!({"declare": "function", "name": "pair", "backing": kind,
        "inputs": [{"name": "name", "type": text}, {"name": "nick", "type": text}],
        "config": json!({"token": "sealed_output_pair", "echo": "name"})}),
    )
    .await?;
    l.declare_json(
        json!({"declare": "function", "name": "tag", "backing": kind,
        "inputs": [{"name": "name", "type": text}, {"name": "note", "type": text}],
        "config": json!({"token": "sealed_output_tag", "echo": "note"})}),
    )
    .await?;
    let mut t = person();
    t.fields.push(FieldDecl {
        erasable: true,
        ..sourced("nick", StorageKind::Text)
    });
    t.fields.push(crate::fixture::computed_by(
        "tagged",
        StorageKind::Text,
        "tag",
        &["name", "note"],
    ));
    t.fields.push(crate::fixture::computed_by(
        "loud",
        StorageKind::Text,
        "shout",
        &["name"],
    ));
    t.fields.push(crate::fixture::computed_by(
        "both",
        StorageKind::Text,
        "pair",
        &["name", "nick"],
    ));
    l.declare(t.clone()).await?;
    let set = crate::fixture::object_set_on("tagged_x", "person", "tagged = 'x'");
    l.declare_as(set, "declaring the set `tagged_x`").await?;
    let before = store.head().await.must("reading the head")?;
    let ada = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    l.ingest("crm", vec![ada])
        .await
        .must("ingesting p1 from crm")?;
    let r = l.read("person", "p1").await?;
    ensure!(
        r.fields.get("loud") == Some(&json!("Ada")),
        "`loud` reads the plaintext answer Ada; it reads {:?}",
        r.fields.get("loud")
    );
    let events = events_after(store.as_ref(), before).await?;
    let outputs: Vec<&Event> = (events.iter())
        .filter(|e| matches!(&e.body, EventBody::OutputRecorded { seam, .. } if seam.ends_with(":shout")))
        .collect();
    let [e] = outputs.as_slice() else {
        fail!("one `output_recorded` of `shout` was expected; the log holds {events:?}");
    };
    let k = first(&keys, store.as_ref(), "crm")?;
    let sealed = (e.sealed.as_ref()).map(|s| {
        (
            &s.key,
            s.source.as_ref().map(|s| s.as_str()),
            s.fields.len(),
        )
    });
    ensure!(
        sealed == Some((&k, Some("crm"), 0)),
        "the output's `sealed` names key `{k}` and the source `crm`; it is {:?}",
        e.sealed
    );
    let EventBody::OutputRecorded { input, output, .. } = &e.body else {
        unreachable!("filtered to outputs")
    };
    let call = json!({"function": "shout", "inputs": {"name": "Ada"}, "config": config});
    ensure!(
        input.0 != lakelands_core::canonical::sha256_hex(&call),
        "the input digest is not the SHA-256 of the plaintext call"
    );
    let base64 = output
        .as_ref()
        .and_then(|o| o.as_str())
        .is_some_and(|s| !s.is_empty() && s.len() % 4 == 0 && s != "Ada");
    ensure!(
        base64,
        "the output is held sealed, as base64 that is not the plaintext; it is {output:?}"
    );
    let nick = source_record("person", "p1", json!({"nick": "A"}));
    l.ingest("erp", vec![nick])
        .await
        .must("ingesting p1's nick from erp")?;
    let r = l.read("person", "p1").await?;
    let why = r
        .meta
        .get("both")
        .and_then(|m| m.error.clone())
        .unwrap_or_default();
    ensure!(
        !r.fields.contains_key("both") && why.contains("two sources"),
        "`both` reads erasable values of crm and erp, so it holds no value and says why; it holds {:?}, its error {why:?}",
        r.fields.get("both")
    );
    // A write plans a field computed from a sealed value as the fold
    // computes it: `note` back at `x`, whose call is recorded, fills
    // `tagged` in the write's own plan, and `p1` joins `tagged_x` there.
    let at = store.head().await.must("reading the head")?;
    for note in ["x", "y", "x"] {
        l.upsert("person", "p1", json!({"note": note})).await?;
    }
    let mut member = None;
    for e in events_after(store.as_ref(), at).await? {
        if let EventBody::ObjectSetChanged {
            set, key, joined, ..
        } = &e.body
            && set == "tagged_x"
            && key == "p1"
        {
            member = Some(*joined);
        }
    }
    let r = l.read("person", "p1").await?;
    ensure!(
        r.fields.get("tagged") == Some(&json!("x")) && member == Some(true),
        "`note` set to x, y and x again leaves `tagged` x and `p1` in `tagged_x`; `tagged` reads {:?} and its last membership change is {member:?}",
        r.fields.get("tagged")
    );
    // A newer version of the key changes nothing the log holds: a rebuild
    // finds the recorded output again and calls nothing.
    let calls = crate::backing::made("sealed_output");
    keys.create(store.lake(), &"crm".into())
        .must("making a second version")?;
    let store = again(
        &reopen,
        store,
        with(&keys),
        "with a newer version of the key",
    )
    .await?;
    let l = Lake::of(store.as_ref());
    store.rebuild().await.must("rebuilding the lake")?;
    let r = l.read("person", "p1").await?;
    ensure!(
        r.fields.get("loud") == Some(&json!("Ada")),
        "after a rebuild under a newer version of the key, `loud` reads Ada; it reads {:?}",
        r.fields.get("loud")
    );
    let again_calls = crate::backing::made("sealed_output");
    ensure!(
        again_calls == calls,
        "the rebuild called `shout` again: {calls} calls before, {again_calls} after"
    );
    // A write after the newer version seals under it, its output too, so
    // destroying the older version would leave this output found.
    let newer = keys
        .ids(store.lake(), &"crm".into())
        .must("listing crm's keys")?;
    let newer = newer.last().cloned();
    let at = store.head().await.must("reading the head")?;
    let bea = source_record("person", "p2", json!({"id": "p2", "name": "Bea"}));
    l.ingest("crm", vec![bea]).await.must("ingesting p2")?;
    let events = events_after(store.as_ref(), at).await?;
    let keys_of = |shout: bool| {
        let of = |e: &&Event| match &e.body {
            EventBody::OutputRecorded { seam, .. } => shout && seam.ends_with(":shout"),
            EventBody::RecordIngested { .. } => !shout,
            _ => false,
        };
        let sealed = events
            .iter()
            .filter(of)
            .map(|e| e.sealed.as_ref().map(|s| s.key.clone()));
        sealed.collect::<Vec<_>>()
    };
    let (ingested, shouted) = (keys_of(false), keys_of(true));
    ensure!(
        newer.as_ref() != Some(&k) && ingested == [newer.clone()] && shouted == [newer.clone()],
        "p2's value and its output are sealed under the newer version {newer:?}, not {k}; the ingest names {ingested:?}, the output {shouted:?}"
    );
    let calls = crate::backing::made("sealed_output");
    store.rebuild().await.must("rebuilding the lake")?;
    let r = l.read("person", "p2").await?;
    let again_calls = crate::backing::made("sealed_output");
    ensure!(
        r.fields.get("loud") == Some(&json!("Bea")) && again_calls == calls,
        "after a rebuild `loud` of p2 reads Bea and `shout` is not called again; it reads {:?}, {calls} calls before, {again_calls} after",
        r.fields.get("loud")
    );
    // A declaration re-plans p1, whose name the older version sealed: its
    // output is digested under that version still, and found.
    let calls = crate::backing::made("sealed_output");
    t.fields.push(field("extra", StorageKind::Text));
    l.declare(t).await?;
    let r = l.read("person", "p1").await?;
    let again_calls = crate::backing::made("sealed_output");
    ensure!(
        r.fields.get("loud") == Some(&json!("Ada")) && again_calls == calls,
        "a declaration after the newer version re-plans `loud` under the version that sealed Ada, and finds its output; it reads {:?}, {calls} calls before, {again_calls} after",
        r.fields.get("loud")
    );
    // A call over values two versions sealed is sealed under the older:
    // p1's `name` under the first, its `nick` now crm's under the newer.
    let at = store.head().await.must("reading the head")?;
    let nick = source_record("person", "p1", json!({"nick": "A1"}));
    l.ingest("crm", vec![nick])
        .await
        .must("ingesting p1's nick from crm")?;
    let events = events_after(store.as_ref(), at).await?;
    let paired: Vec<_> = (events.iter())
        .filter(|e| matches!(&e.body, EventBody::OutputRecorded { seam, .. } if seam.ends_with(":pair")))
        .map(|e| e.sealed.as_ref().map(|s| s.key.clone()))
        .collect();
    ensure!(
        paired == [Some(k.clone())],
        "`both` reads p1's name, sealed under {k}, and its nick, sealed under {newer:?}: its output is sealed under {k}; the log holds {paired:?}"
    );
    // One call whose second record re-plans a value its first sealed under
    // a version first used there: the plan reads the version the fold
    // keeps, so it finds no output another version recorded, and a set
    // over the field moves only once the output is recorded.
    let set = crate::fixture::object_set_on("both_cy", "person", "both = 'Cy'");
    l.declare_as(set, "declaring the set `both_cy`").await?;
    let cy = |key: &str, fields: Value| source_record("person", key, fields);
    let p7 = cy("p7", json!({"id": "p7", "name": "Cy", "nick": "C"}));
    l.ingest("crm", vec![p7]).await.must("ingesting p7")?;
    keys.create(store.lake(), &"crm".into())
        .must("making a third version")?;
    let store = again(&reopen, store, with(&keys), "with a third version").await?;
    let l = Lake::of(store.as_ref());
    let at = store.head().await.must("reading the head")?;
    let p8 = [
        cy("p8", json!({"id": "p8", "name": "Cy"})),
        cy("p8", json!({"nick": "C"})),
    ];
    l.ingest("crm", p8.into())
        .await
        .must("ingesting p8 in one call")?;
    let (mut output, mut joined) = (None, None);
    for e in events_after(store.as_ref(), at).await? {
        match &e.body {
            EventBody::OutputRecorded { seam, .. } if seam.ends_with(":pair") => {
                output = output.or(Some(e.position));
            }
            EventBody::ObjectSetChanged { set, key, .. } if set == "both_cy" && key == "p8" => {
                joined = joined.or(Some(e.position));
            }
            _ => {}
        }
    }
    ensure!(
        output.is_some() && joined > output,
        "p8's `both` is called under the third version and its set moves after the output is recorded; the output is at {output:?}, the join at {joined:?}"
    );
    let newer = keys
        .ids(store.lake(), &"crm".into())
        .must("listing crm's keys")?;
    let newer = newer.last().cloned();
    // A key store behind the lake, as one restored from before the newest
    // version, is refused at the source's next write, naming that version:
    // a write with no computed field too, which would seal under the
    // older version and leave its values taken as the newer's.
    l.declare(lakelands_api::ontology::TypeDecl {
        name: "card".into(),
        ..person()
    })
    .await?;
    let behind = {
        let mut held = lock(&keys.0).clone();
        held.values_mut().for_each(|v| v.truncate(1));
        Arc::new(Keys(Mutex::new(held), Mutex::default()))
    };
    let store = again(&reopen, store, with(&behind), "with a key store behind it").await?;
    let before = store.head().await.must("reading the head")?;
    let cy = source_record("card", "c1", json!({"id": "c1", "name": "Cy"}));
    let refused = Lake::of(store.as_ref()).ingest("crm", vec![cy]).await;
    let named = |s: &Situation| matches!(s, Situation::KeyMissing { source, key } if source == "crm" && Some(key) == newer.as_ref());
    ensure!(
        matches!(&refused, Err(Error::Unavailable { situation }) if named(situation)),
        "a key store without the newest version the log sealed with is refused, naming {newer:?}; it answered {refused:?}"
    );
    head_unmoved(
        store.as_ref(),
        before,
        "the write a key store behind the lake refused",
    )
    .await?;
    Ok(())
}

async fn a_sources_first_sealed_write_is_planned_as_the_fold_computes_it(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (_, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    let token = "first_sealed";
    let kind = crate::backing::KIND;
    l.declare_json(
        json!({"declare": "function", "name": "yell", "backing": kind,
        "inputs": [{"name": "name", "type": {"kind": "text"}}],
        "config": {"token": token, "echo": "name"}}),
    )
    .await?;
    let card = |erasable: bool| {
        let mut t = person();
        t.name = "card".into();
        t.fields.iter_mut().for_each(|f| f.erasable = false);
        t.fields
            .iter_mut()
            .filter(|f| f.name == "name")
            .for_each(|f| f.erasable = erasable);
        t.fields.push(crate::fixture::computed_by(
            "loud",
            StorageKind::Text,
            "yell",
            &["name"],
        ));
        t
    };
    l.declare(card(false)).await?;
    let set = crate::fixture::object_set_on("loud_ada", "card", "loud = 'Ada'");
    l.declare_as(set, "declaring the set `loud_ada`").await?;
    let ada = |k: &str| source_record("card", k, json!({"id": k, "name": "Ada"}));
    l.ingest("crm", vec![ada("c1")])
        .await
        .must("ingesting c1 in plaintext")?;
    l.declare(card(true)).await?;
    let (at, calls) = (
        store.head().await.must("reading the head")?,
        crate::backing::made(token),
    );
    l.ingest("crm", vec![ada("c2")])
        .await
        .must("ingesting c2, sealed")?;
    let (mut filled, mut joined) = (None, None);
    for e in events_after(store.as_ref(), at).await? {
        match &e.body {
            EventBody::OutputRecorded {
                field: Some((_, key, _)),
                ..
            } if key == "c2" => {
                filled = filled.or(Some(e.position));
            }
            EventBody::ObjectSetChanged {
                set,
                key,
                joined: true,
                ..
            } if set == "loud_ada" && key == "c2" => {
                joined = joined.or(Some(e.position));
            }
            _ => {}
        }
    }
    let r = l.read("card", "c2").await?;
    let called = crate::backing::made(token) - calls;
    ensure!(
        r.fields.get("loud") == Some(&json!("Ada"))
            && called == 1
            && filled.is_some_and(|f| joined.is_some_and(|j| j > f)),
        "`c2`'s first sealed write calls `yell` once ({called}), fills `loud` ({:?}) by its output (at {filled:?}), and joins `loud_ada` after it (at {joined:?})",
        r.fields.get("loud")
    );
    Ok(())
}

async fn a_set_or_a_trigger_reads_no_kept_view_keyed_by_an_erasable_field(
    store: Store,
    reopen: Reopen,
) -> Held {
    let keys = Arc::new(Keys::default());
    let store = again(&reopen, store, with(&keys), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    let read = |v: Value| {
        serde_json::from_value::<Declaration>(v)
            .map_err(|e| Failure::new(format!("a declaration does not read: {e}")))
    };
    let small = |of: &str| {
        json!({"declare": "function", "name": "small", "backing": "expr",
               "expr": format!("lower({of})"), "inputs": [{"name": of, "type": {"kind": "text"}}]})
    };
    l.declare_json(small("plain")).await?;
    // `grp` computed from `of` through `mid`, `called` by the function; of
    // the source's own, `sealed` are erasable.
    let source = |name: &str, of: &str, sealed: &[&str]| {
        let by = |e: &str| json!({ "derived": e });
        let fields = [
            ("id", json!("source")),
            ("mid", by(&format!("lower({of})"))),
            ("grp", by("upper(mid)")),
            ("called", json!({"function": "small"})),
            (
                "day",
                json!({"authority": "source", "erasable": sealed.contains(&"day")}),
            ),
        ];
        let mut t = keyed(name, &["id"], sealed, &fields)?;
        for f in t.fields.iter_mut().filter(|f| f.name.as_str() == "day") {
            f.ty.kind = StorageKind::Date;
        }
        Ok::<_, Failure>(t)
    };
    // The view `name` of `of` by `group`, merging `merged` in by its field.
    let view = |name: &str, of: &str, group: Value, merged: Option<(&str, &str)>| {
        let named = group.get("name").unwrap_or(&group).clone();
        // Of a term, `top` is the group again, read inside a call.
        let (kind, top) = match group.as_str() {
            Some(_) => ("text", "max(day)".to_owned()),
            None => ("date", "coalesce(week, week)".to_owned()),
        };
        let merge = merged.map(|(of, by)| json!({"source": of, "group_by": [by], "measures": []}));
        json!({"declare": "type", "name": name, "key": [named],
            "fields": [{"name": named, "type": {"kind": kind}}, {"name": "top", "type": {"kind": "date"}},
                       {"name": "n", "type": {"kind": "number"}}],
            "view": {"source": of, "group_by": [group], "merge": Vec::from_iter(merge),
                "measures": [{"name": "top", "expr": top}, {"name": "n", "expr": "count()"}]}})
    };
    let over = |name: &str, of: &str| {
        json!({"declare": "type", "name": name, "key": ["top"],
            "fields": [{"name": "top", "type": {"kind": "date"}}, {"name": "n", "type": {"kind": "number"}}],
            "view": {"source": of, "group_by": ["top"], "measures": [{"name": "n", "expr": "count()"}]}})
    };
    let set = |of: &str| json!({"declare": "object_set", "name": format!("in_{of}"), "of": of, "where": "n >= 1"});
    let trigger = |of: &str| json!({"declare": "trigger", "name": format!("on_{of}"), "on": of, "when": "n >= 1"});
    let term = || json!({"name": "week", "expr": "date_bucket(day, 'week')"});
    l.declare(source("shut", "raw", &["raw", "day"])?).await?;
    l.declare(source("open", "plain", &["raw"])?).await?;
    l.declare(source("bare", "raw", &[])?).await?;
    for ty in ["shut", "open", "bare"] {
        let fields = json!({"id": "1", "raw": "Ada", "plain": "Bob", "day": "2026-01-05"});
        l.ingest("crm", vec![source_record(ty, "1", fields)])
            .await
            .must("a record")?;
    }
    let mut taken = Vec::new();
    let said = json!({"code": "erasable_key"});
    // Declared new: each view is kept, and read by neither where `shut`.
    let mut views = Vec::new();
    for (shut, group, of, merged) in [
        (true, json!("raw"), "shut", None),
        (true, json!("grp"), "shut", None),
        (true, term(), "shut", None),
        (true, json!("plain"), "open", Some(("shut", "grp"))),
        (false, json!("plain"), "shut", None),
        (false, json!("grp"), "open", None),
        (false, term(), "open", None),
        (false, json!("plain"), "open", Some(("bare", "raw"))),
    ] {
        let name = format!("v{}", views.len());
        l.declare_json(view(&name, of, group, merged)).await?;
        views.push((name, shut));
    }
    for (of, shut) in [("v2", true), ("v4", true), ("bare_v", false)] {
        if !shut {
            l.declare_json(view(of, "bare", json!("plain"), None))
                .await?;
        }
        let name = format!("over_{of}");
        l.declare_json(over(&name, of)).await?;
        l.set(&format!("view_kept.{of}"), json!(true)).await?;
        views.push((name, shut));
    }
    for (name, shut) in &views {
        l.set(&format!("view_kept.{name}"), json!(true)).await?;
        for reader in [set(name), trigger(name)] {
            let head = store.head().await.must("the head")?;
            let what = format!("declaring {reader}");
            let answer = l.cat.declare(&l.own, read(reader)?).await;
            if !shut {
                answer.must(&what)?;
                continue;
            }
            taken.extend(refused_like(&what, answer, &said).err());
            if store.head().await.must("the head")? != head {
                taken.push(Failure::new(format!("{what} appends")));
            }
        }
    }
    // The view between, declared by an author not shown the readers.
    let blind = json!({"default": "write", "schema": true, "restricted": true,
                       "types": {"over_bare_v": {"default": "none"}}});
    let blind = holder(store.as_ref(), "blind", blind);
    let way = view("bare_v", "shut", json!("plain"), None);
    let answer = l.cat.declare(&blind, read(way)?).await;
    let gone = json!({"code": "no_longer_declarable", "type": "bare_v"});
    taken.extend(refused_like("the view between", answer, &gone).err());
    // Standing over fields that are not erasable, and one of them made so.
    let ways = |ty: &str, v: &str| {
        let made = |of, sealed: &[&str]| {
            Ok::<_, Failure>(json!(Declaration::Type(source(ty, of, sealed)?)))
        };
        Ok::<_, Failure>([
            ("raw", made("raw", &["raw"])?),
            ("grp", made("raw", &["raw"])?),
            ("called", small("raw")),
            ("plain", view(v, ty, json!("raw"), None)),
            ("plain", view(v, ty, json!("grp"), None)),
        ])
    };
    for i in 0..5 {
        for (r, reader) in [set, trigger].into_iter().enumerate() {
            let (ty, v) = (format!("s{i}{r}"), format!("w{i}{r}"));
            let (group, way) = ways(&ty, &v)?[i].clone();
            // `raw` is erasable from the start where the way moves another.
            let sealed: &[&str] = if i < 2 { &[] } else { &["raw"] };
            let from = if i == 1 || i == 4 { "raw" } else { "plain" };
            l.declare(source(&ty, from, sealed)?).await?;
            l.declare_json(view(&v, &ty, json!(group), None)).await?;
            l.set(&format!("view_kept.{v}"), json!(true)).await?;
            l.declare_json(reader(&v)).await?;
            let head = store.head().await.must("the head")?;
            let what = format!("{way} under {}", reader(&v));
            let gone = json!({"code": "no_longer_declarable", "type": ty});
            let blind = json!({"default": "write", "schema": true, "restricted": true,
                               "types": {&v: {"default": "none"}}});
            let blind = holder(store.as_ref(), &format!("blind{i}{r}"), blind);
            for (who, said) in [(&l.own, &said), (&blind, &gone)] {
                // An author of the view is shown it, and a function is no type.
                if i > 1 && who.id == blind.id {
                    continue;
                }
                let answer = l.cat.declare(who, read(way.clone())?).await;
                let what = format!("{what}, by `{}`", who.id);
                taken.extend(refused_like(&what, answer, said).err());
            }
            // A migration that declares the view again.
            if i > 2 {
                let mut again = way;
                again.as_object_mut().map(|o| o.remove("declare"));
                let m = lakelands_api::write::Migration {
                    views: vec![serde_json::from_value(again).doing("a view")?],
                    ..crate::fixture::migration(source(&ty, from, sealed)?)
                };
                let what = format!("migrating to {}", json!(m));
                taken.extend(refused_like(&what, l.cat.migrate(&l.own, m).await, &said).err());
            }
            if store.head().await.must("the head")? != head {
                taken.push(Failure::new(format!("{what} appends")));
            }
            // The same again is accepted.
            l.declare_json(reader(&v)).await?;
        }
    }
    ensure!(taken.is_empty(), "each is refused; not so: {taken:#?}");
    Ok(())
}
