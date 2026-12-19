use super::*;
use lakelands_api::id::KeyId;
use lakelands_api::ontology::FunctionInput;
use lakelands_api::seam::DataKey;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

fn text(name: &str) -> FieldDecl {
    serde_json::from_value(json!({"name": name, "type": {"kind": "text"}})).unwrap()
}

/// The vector `docs/log-format.md` §2.5 pins.
#[test]
fn a_calls_digest_is_the_one_the_log_format_pins() {
    let geocode = FunctionDecl {
        name: "geocode".into(),
        backing: "http".into(),
        inputs: vec![
            FunctionInput::typed(text("address")),
            FunctionInput::typed(text("country")),
        ],
        expr: None,
        config: json!({"url": "https://geo.example/lookup"}),
        description: None,
        risk: Default::default(),
    };
    let fields: BTreeMap<FieldName, Value> = [
        ("address".into(), json!("Hauptstraße 1")),
        ("unrelated".into(), json!("not an input")),
    ]
    .into();
    let call = call_of(&geocode, &fields);
    assert_eq!(
        call,
        json!({"function": "geocode",
                   "inputs": {"address": "Hauptstraße 1", "country": null},
                   "config": {"url": "https://geo.example/lookup"}})
    );
    assert_eq!(
        digest(&call).0,
        "a4702edebf8e4f34b65be7b55b963f930ac4e6f13d0b9a8773ca942814bc77aa"
    );
    assert_eq!(seam(&geocode), "function:http:geocode");
}

/// The embedding vector `docs/log-format.md` §2.5 pins: the text the
/// `from` fields join to, empty ones left out, and its call's digest.
#[test]
fn an_embeddings_text_and_digest_are_the_ones_the_log_format_pins() {
    let e = EmbedDecl {
        from: vec!["title".into(), "subtitle".into(), "summary".into()],
        model: "text-embedding-3-small".into(),
    };
    let fields: BTreeMap<FieldName, Value> = [
        ("title".into(), json!("Harbour crane")),
        ("subtitle".into(), json!("")),
        ("summary".into(), json!("A crane on the quay.")),
    ]
    .into();
    let text = embed_text(&e, &fields).unwrap();
    assert_eq!(text, "Harbour crane\n\nA crane on the quay.");
    let call = embed_call(&text);
    assert_eq!(
        String::from_utf8(lakelands_core::canonical::to_vec(&call)).unwrap(),
        r#"{"texts":["Harbour crane\n\nA crane on the quay."]}"#
    );
    assert_eq!(
        digest(&call).0,
        "6ff3bba9eed9f7899ca52fb42794fb32c315850b3bc9470dab44481773826ed0"
    );
    assert_eq!(embed_seam(&e.model), "embed:text-embedding-3-small");
    assert_eq!(embed_text(&e, &BTreeMap::new()), None);
}

/// A derived field reads what its declaration is checked to read:
/// `previous` and `changed` read their field like any other function
/// (lakelands#652).
#[test]
fn a_derived_field_reads_the_field_previous_or_changed_names() {
    for (expr, reads) in [
        ("previous(b)", &["b"][..]),
        ("if(changed(a), b, c)", &["a", "b", "c"]),
    ] {
        let f: FieldDecl =
            serde_json::from_value(json!({"name": "x", "type": {"kind": "text"}, "derived": expr}))
                .unwrap();
        let reads = reads.iter().map(|r| FieldName::from(*r)).collect();
        let told = computed_reads(&Ontology::default(), &f);
        assert_eq!(told, Some(reads), "{expr}");
    }
}

/// A derived field whose reads cannot be told is completed as reading
/// every other field beside it, of its type or of its relation: closed,
/// never open.
#[test]
fn a_derived_field_whose_reads_cannot_be_told_reads_every_field_beside_it() {
    let x = |n: &str| json!({"name": n, "type": {"kind": "text"}, "derived": "sum(b)"});
    let mut t: TypeDecl = serde_json::from_value(json!({"name": "t",
        "fields": [{"name": "a", "type": {"kind": "text"}}, {"name": "b", "type": {"kind": "text"}}, x("x")],
        "relations": [{"name": "r", "target": "t",
                       "fields": [{"name": "n", "type": {"kind": "text"}}, x("e")]}]}))
    .unwrap();
    Ontology::default().complete(&mut t);
    let fields = t.fields.iter().chain(&t.relations[0].fields);
    let lists: Vec<_> = fields
        .map(|f| format!("{} {}", f.name, json!(f.depends_on)))
        .collect();
    assert_eq!(
        lists,
        ["a []", "b []", r#"x ["a","b"]"#, "n []", r#"e ["n"]"#]
    );
}

/// A failure is the one-member object, or the two-member one that says it
/// is refused for good; no other object is, whatever it holds.
#[test]
fn a_failure_is_one_of_two_forms() {
    assert_eq!(failure_of(&json!({"error": "x"})), Some("x"));
    assert_eq!(
        failure_of(&json!({"error": "x", "refused": true})),
        Some("x")
    );
    for no in [
        json!({"error": "x", "refused": false}),
        json!({"error": "x", "other": true}),
        json!({"error": "x", "refused": true, "other": 1}),
        json!({"error": 3, "refused": true}),
        json!({"refused": true}),
        json!({}),
        json!("x"),
        json!(null),
    ] {
        assert_eq!(failure_of(&no), None, "{no}");
        assert!(!is_failure(&no) && !is_refused(&no), "{no}");
    }
    assert!(is_refused(&json!({"error": "x", "refused": true})));
    assert!(!is_refused(&json!({"error": "x"})));
}

/// Only a backend's refusal of the input is recorded as refused for good.
#[test]
fn only_an_invalid_refusal_is_recorded_as_refused() {
    use lakelands_api::error::Case;
    let invalid = lakelands_api::Error::invalid(Case::EmbeddingRefused {
        model: "m".into(),
        status: None,
    });
    let out = failed(&invalid);
    assert_eq!(out["refused"], json!(true));
    assert_eq!(out["error"], json!(invalid.said()));
    let down = lakelands_api::Error::unavailable(lakelands_api::error::Situation::Remote {
        remote: lakelands_api::error::Remote::Embedding { model: "m".into() },
        exchange: lakelands_api::error::Exchange::Status { status: 503 },
    });
    assert_eq!(failed(&down), json!({"error": down.said()}));
}

/// A forced re-declare asks again for a transient failure, and for no
/// failure for good, no output, no value, and none at all when it renames
/// or is not forced.
#[test]
fn a_forced_redeclare_asks_again_only_for_a_transient_failure() {
    let weather = json!({ "error": "503" });
    let refused = json!({ "error": "too long", "refused": true });
    let value = json!([0.5]);
    assert!(retries(true, false, Some(&weather)));
    assert!(!retries(true, false, Some(&refused)));
    assert!(!retries(true, false, Some(&value)));
    assert!(!retries(true, false, None));
    assert!(!retries(false, false, Some(&weather)));
    assert!(!retries(true, true, Some(&weather)));
}

#[test]
fn only_a_vector_fields_output_is_read_from_base64_and_only_since_format_31() {
    let mut ontology = Ontology::default();
    let doc = json!({"declare": "type", "name": "doc", "fields": [
        {"name": "v", "type": {"kind": "vector", "dimensions": 2}},
        {"name": "j", "type": {"kind": "json"}}]});
    ontology.put(serde_json::from_value(doc).unwrap(), 1, None);
    let (ty, output) = (TypeName::from("doc"), json!("AACAPwAAAAA="));
    let read = |v: u32, name: &str| {
        let name = FieldName::from(name);
        recorded_vector(&ontology, v, Some((&ty, &name)), &output)
    };
    assert_eq!(read(VECTOR_SINCE, "v"), Some(json!([1, 0])));
    assert_eq!(read(VECTOR_SINCE - 1, "v"), None);
    assert_eq!(read(VECTOR_SINCE, "j"), None);
    assert_eq!(
        recorded_vector(&ontology, VECTOR_SINCE, None, &output),
        None
    );
}

/// A key store failing its `n`th lookup once armed: unreachable, not refusing.
#[derive(Default)]
struct FailsAt(std::sync::Mutex<Option<usize>>);

impl lakelands_api::seam::KeyStore for FailsAt {
    fn create(&self, _: &LakeId, _: &SourceId) -> Result<KeyId> {
        Ok(KeyId::from("k1".to_owned()))
    }
    fn key(&self, _: &LakeId, _: &SourceId, _: &KeyId) -> Result<Option<DataKey>> {
        let mut armed = self.0.lock().unwrap();
        if *armed == Some(1) {
            *armed = None;
            return Err(Error::unavailable(Situation::Moved));
        }
        *armed = armed.map(|n| n - 1);
        Ok(Some(DataKey([7; 32])))
    }
    fn destroy(&self, _: &LakeId, _: &SourceId) -> Result<()> {
        Ok(())
    }
    fn ids(&self, _: &LakeId, _: &SourceId) -> Result<Vec<KeyId>> {
        Ok(vec![KeyId::from("k1".to_owned())])
    }
}

/// An embedder whose every ask, while armed, has the key store fail the
/// next lookup: the one that records the batch's vectors.
struct Arming(Arc<FailsAt>, AtomicBool);

#[async_trait::async_trait]
impl EmbedBackend for Arming {
    fn model(&self) -> &str {
        "lengths"
    }
    fn dimensions(&self) -> u32 {
        2
    }
    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if self.1.load(SeqCst) {
            *self.0.0.lock().unwrap() = Some(1);
        }
        Ok(texts.iter().map(|t| vec![t.len() as f32, 1.0]).collect())
    }
}

/// The drain's entries owed, by their cause.
async fn owed(lake: &Arc<Lake>) -> BTreeSet<Position> {
    let causes = |l: &Turn<'_>| Ok(l.writer().owed.iter().map(|o| o.cause).collect());
    exec::write(lake, causes).await.unwrap()
}

/// A key store failing, not refusing, where the drain records a batch's
/// vectors fails the drain, and the entry stays owed (lakelands#2280).
#[tokio::test(flavor = "multi_thread")]
async fn a_key_store_failing_where_the_drain_records_surfaces_it_and_leaves_the_entry_owed() {
    use lakelands_api::ontology::StorageKind::Text;
    use lakelands_api::{LakeStore, Location, WriteContext, engine::OpenMode, seam::Seams};
    use lakelands_conformance::fixture::{embedding, ingest, owner_of, source_record, sourced};
    let keys = Arc::new(FailsAt::default());
    let embed = Arc::new(Arming(keys.clone(), true.into()));
    let seams = Seams {
        engines: vec![Arc::new(lakelands_engine_mem::MemoryOpener::new())],
        keys: Some(keys),
        embed: Some(embed.clone()),
        ..Seams::default()
    };
    let lake = Lake::open(&Location::memory("fails_at"), seams, OpenMode::Create);
    let lake = Arc::new(lake.expect("the lake opens"));
    let doors = crate::doors::Store {
        lake: lake.clone(),
        owns: false,
    };
    let (cat, own) = (doors.catalog(WriteContext::default()), owner_of("fails_at"));
    let name = FieldDecl {
        erasable: true,
        ..sourced("name", Text)
    };
    let mut ty = TypeDecl {
        key: vec!["id".into()],
        ..lakelands_conformance::fixture::type_decl("person", vec![sourced("id", Text), name])
    };
    ty.fields.push(embedding("vec", 2, &["name"], "lengths"));
    let declared = cat.declare(&own, lakelands_api::write::Declaration::Type(ty));
    declared.await.expect("`person` is declared");
    let p1 = source_record("person", "p1", json!({"id": "p1", "name": "name p1"}));
    let ingested = ingest(cat.as_ref(), &own, "crm", vec![p1]).await;
    ingested.expect("the write is applied: its vector is the drain's");
    let causes = owed(&lake).await;
    assert_eq!(causes.len(), 1, "`p1`'s vector is owed");
    // The ingest's own wait swallows it. Held answers live in memory alone:
    // dropped, as a reopen drops them, the next batch asks again.
    let clear = |l: &Turn<'_>| Ok(std::mem::take(&mut l.writer().held));
    exec::write(&lake, clear).await.unwrap();
    let e = settle(&lake, &causes).await.expect_err("surfaced");
    assert!(!refused_key(&e), "not a refused key: {e:?}");
    assert_eq!(owed(&lake).await, causes, "the entry stays owed");
    embed.1.store(false, SeqCst);
    settle(&lake, &causes).await.expect("the key store answers");
    assert!(owed(&lake).await.is_empty(), "the vector is recorded");
}
