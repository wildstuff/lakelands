use lakelands_api::Version;
use lakelands_api::engine::EngineOpener;
use lakelands_api::error::{Case, lock};
use lakelands_api::write::{Committed, IngestOpts, IngestWindow, Rekey, WindowEnd, WindowId};
use serde_json::json;

use super::fold::Values;
use super::*;
use std::sync::{OnceLock, Weak};

fn ty(v: serde_json::Value) -> TypeDecl {
    serde_json::from_value(v).unwrap()
}

/// `doc`, its first field named `first` and its `n` of `kind`.
fn doc(first: &str, kind: &str) -> TypeDecl {
    ty(
        json!({"name": "doc", "fields": [{"name": first, "type": {"kind": "text"}},
                                         {"name": "n", "type": {"kind": kind}}]}),
    )
}

/// A record of `ty` at `key` at `at`, with `fields`.
pub(super) fn record(ty: &str, key: &str, fields: serde_json::Value, at: u64) -> StoredRecord {
    let fields = serde_json::from_value(fields).unwrap();
    StoredRecord {
        fields,
        version: Version(3),
        position: Position(at),
        retired: false,
        ..StoredRecord::ended(ty.into(), key.into(), Position(at))
    }
}

/// A step at `at` that migrates `doc` from `before` to `to`, renaming a
/// `title` to `name`, and moves `moves` of its keys, in a lake that also
/// holds `note`, which refers to a `doc`.
fn step(at: u64, before: TypeDecl, to: TypeDecl, moves: &[(&str, &str)]) -> Migrated {
    let note = ty(json!({"name": "note", "fields": [
        {"name": "about", "type": {"kind": "reference", "target": "doc"}}]}));
    let mut ontology = Ontology::default();
    for t in [to.clone(), note] {
        ontology.put(Declaration::Type(t), 1, None);
    }
    let titled = before.fields.iter().any(|f| f.name.as_str() == "title");
    let migration = Migration {
        renames: (titled.then(|| ("title".into(), "name".into())).into_iter()).collect(),
        ..Migration::to(to)
    };
    let rekeyed: Vec<Rekey> = (moves.iter())
        .map(|(from, to)| Rekey {
            ty: "doc".into(),
            from: (*from).into(),
            to: (*to).into(),
        })
        .collect();
    Migrated::new(&ontology, Position(at), before, &migration, &rekeyed)
}

#[test]
fn a_step_converts_moves_and_rewrites_and_leaves_the_rest() {
    let s = step(
        7,
        doc("title", "text"),
        doc("name", "number"),
        &[("a", "b")],
    );
    let mut a = record("doc", "a", json!({"title": "T", "n": "12"}), 2);
    a.restricted = true;
    let after = s.apply(a).unwrap();
    assert_eq!(
        (after.key.as_str(), json!(after.fields), after.position),
        ("b", json!({"name": "T", "n": 12}), Position(7)),
        "a record of the migrated type is converted and moved, at the step's position"
    );
    assert_eq!(
        (after.version, after.retired, after.restricted),
        (Version(3), false, true),
        "its version and its flags are not touched"
    );
    let about = |key: &str| record("note", "n", json!({"about": key}), 2);
    assert_eq!(
        s.apply(about("a")).unwrap(),
        StoredRecord {
            position: Position(7),
            ..about("b")
        },
        "a reference to a moved key names the new one, at the step's position"
    );
    assert_eq!(
        s.apply(about("u")).unwrap(),
        about("u"),
        "another is as it was"
    );
    let refused = s.apply(record("doc", "x", json!({"n": "abc"}), 2));
    let why = refused.unwrap_err().to_string();
    assert!(why.contains("`doc` `x`") || why.contains("abc"), "{why}");
}

#[test]
fn a_key_is_traced_back_through_the_steps() {
    let same = || doc("name", "text");
    let chain = step(2, same(), same(), &[("a", "b"), ("b", "c")]);
    let (doc, k) = (TypeName::from("doc"), |key: &str| RecordKey::from(key));
    let source = |key: &str| chain.source(&doc, &k(key)).map(|(_, k)| k.to_string());
    assert_eq!(
        [source("c"), source("b"), source("a"), source("u")],
        [Some("b".into()), Some("a".into()), None, Some("u".into())],
        "a new key comes from its old one; an old key no record arrives at is ended"
    );
    assert_eq!(
        (chain.moved(&doc, &k("a")), chain.moved(&doc, &k("u"))),
        (&k("b"), &k("u"))
    );
    assert_eq!(chain.moved(&"note".into(), &k("a")), &k("a"));

    // Two steps over a view that holds `a` and `v`: `a` moves to `b`, then
    // `b` to `c` while `v` arrives at `b`.
    let engine = lakelands_engine_mem::MemoryOpener::new()
        .open(&Location::memory("steps"), OpenMode::Create)
        .unwrap();
    let p = engine.projection();
    p.begin().unwrap();
    for key in ["a", "v"] {
        p.put_record(&record("doc", key, json!({"name": key}), 1))
            .unwrap();
    }
    p.commit(Position(1)).unwrap();
    let view = engine.view(None).unwrap();
    let staged = Staged {
        steps: vec![
            Step::Migrated(Box::new(step(2, same(), same(), &[("a", "b")]))),
            Step::Migrated(Box::new(step(3, same(), same(), &[("b", "c"), ("v", "b")]))),
        ],
        ..Staged::default()
    };
    let read = |key: &str| {
        let r = staged.record(view.as_ref(), &doc, &k(key)).unwrap()?;
        Some((r.fields.get("name").cloned(), r.position.0))
    };
    assert_eq!(read("c"), Some((Some(json!("a")), 3)), "from `a`, by both");
    assert_eq!(
        read("b"),
        Some((Some(json!("v")), 3)),
        "from `v`, by the second"
    );
    assert_eq!(read("a"), Some((None, 2)), "ended at the first step");
    assert_eq!(read("v"), Some((None, 3)), "ended at the second");
    assert_eq!(read("u"), None, "never written");
}

#[test]
fn a_walk_reads_page_by_page_and_passes_over_ended_keys() {
    // `n` records, the sixth an ended key and every seventh retired.
    let walked = |n: usize, retired: bool| {
        let engine = lakelands_engine_mem::MemoryOpener::new()
            .open(&Location::memory("walk"), OpenMode::Create)
            .unwrap();
        let p = engine.projection();
        p.begin().unwrap();
        for i in 0..n {
            let mut r = record("t", &format!("k{i:04}"), json!({}), 1);
            r.retired = i % 7 == 0;
            let ended = StoredRecord::ended(r.ty.clone(), r.key.clone(), Position(1));
            p.put_record(if i == 5 { &ended } else { &r }).unwrap();
        }
        p.commit(Position(1)).unwrap();
        let view = engine.view(None).unwrap();
        let ty = TypeName::from("t");
        let mut walk = Walk::new(view.as_ref(), &ty, retired);
        let keys: Vec<RecordKey> = walk.by_ref().map(|r| r.key).collect();
        walk.failed().unwrap();
        assert!(
            keys.is_sorted() && !keys.contains(&"k0005".into()),
            "{keys:?}"
        );
        keys.len()
    };
    let live = |n: usize| n - n.div_ceil(7) - 1;
    for n in [1_024, 1_025, 2_500] {
        assert_eq!(
            walked(n, true),
            n - 1,
            "{n} records, the retired ones included"
        );
        assert_eq!(walked(n, false), live(n), "{n} records, the live ones");
    }
}

pub(super) fn declaration(d: serde_json::Value) -> Declaration {
    serde_json::from_value(d).unwrap()
}

/// An ontology that holds `doc`, whose `twice` is computed by `f` and
/// rounded as `money`, whose `ghost` names a function that is not declared
/// and whose `odd` a value type that is not; and a type, a function and a
/// value type that `doc` does not name.
fn computing_doc() -> Ontology {
    let f = |name: &str, expr: &str| {
        json!({"declare": "function", "name": name, "backing": "expr", "expr": expr,
               "inputs": [{"name": "n", "type": {"kind": "decimal"}}]})
    };
    let by = |name: &str, function: &str, value_type: &str| {
        json!({"name": name, "type": {"kind": "decimal", "value_type": value_type},
               "authority": "derived", "function": function})
    };
    let money =
        |name: &str| json!({"declare": "value_type", "name": name, "kind": "decimal", "scale": 1});
    let doc = json!({"declare": "type", "name": "doc", "field_meta": true, "fields": [
        {"name": "n", "type": {"kind": "decimal"}},
        by("twice", "f", "money"), by("ghost", "g", "money"), by("odd", "f", "absent")]});
    let memo = json!({"declare": "type", "name": "memo", "fields": [by("m", "h", "other")]});
    let mut o = Ontology::default();
    let all = [
        f("f", "n * 2"),
        f("h", "n"),
        money("money"),
        money("other"),
        doc,
        memo,
    ];
    for d in all {
        o.put(declaration(d), 1, None);
    }
    o
}

/// A `declared` event at `at`, as the store seals one.
fn declared_at(at: u64) -> Event {
    let body = EventBody::Declared {
        declaration: declaration(json!({"declare": "function", "name": "f", "backing": "expr"})),
        schema_hash: None,
        version: 2,
        with_the_set: false,
    };
    let draft = Draft::system(Timestamp(5), body);
    log::seal(&"l".into(), Position(at), &Digest::zero(), 1, draft).0
}

#[test]
fn the_entries_of_a_recomputation_mirror_the_writers_ontology() {
    let mut o = computing_doc();
    let entries = o.computing(&["doc".into(), "gone".into()]);
    let names = |e: &Ontology| {
        let types: Vec<_> = e.types.keys().map(TypeName::to_string).collect();
        let functions: Vec<_> = e.functions.keys().cloned().collect();
        (
            types,
            functions,
            e.value_types.keys().cloned().collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        names(&entries),
        (
            vec!["doc".to_owned()],
            vec!["f".to_owned()],
            vec!["money".to_owned()]
        ),
        "what `doc`'s fields name and the ontology holds, and no name it does not hold"
    );
    // A field whose function is not declared is not computed, under the
    // entries as under the ontology they were taken from.
    let engine = lakelands_engine_mem::MemoryOpener::new()
        .open(&Location::memory("entries"), OpenMode::Create)
        .unwrap();
    let view = engine.view(None).unwrap();
    let event = declared_at(7);
    let r = record("doc", "a", json!({"n": "1.26"}), 2);
    let under = |o: &Ontology| {
        let mut outputs = Outputs {
            view: view.as_ref(),
            staged: None,
            before: None,
            due: None,
            waiting: false,
            plans: &record::Plans::default(),
            keys: None,
            apart: None,
            gone: (&[], &[]),
        };
        record::rederive(o, &r, &event, &BTreeMap::new(), &mut outputs).unwrap()
    };
    let computed = under(&entries).expect("the record changes");
    assert_eq!(Some(&computed), under(&o).as_ref());
    assert_eq!(
        (json!(computed.fields), computed.position),
        (
            json!({"n": "1.26", "twice": "2.5", "odd": "2.52"}),
            Position(7)
        ),
        "`twice` at its value type's scale, `odd` at none, `ghost` not computed"
    );
    // Each entry is the ontology's own, not a copy; a function declared
    // again leaves the step its version, and a type it does not change its
    // entry.
    let shared = |o: &Ontology| {
        let f = Arc::ptr_eq(&o.functions["f"], &entries.functions["f"]);
        let doc = Arc::ptr_eq(
            &o.types[&TypeName::from("doc")],
            &entries.types[&TypeName::from("doc")],
        );
        (
            f,
            doc,
            Arc::ptr_eq(&o.value_types["money"], &entries.value_types["money"]),
        )
    };
    assert_eq!(shared(&o), (true, true, true));
    let again = json!({"declare": "function", "name": "f", "backing": "expr", "expr": "n * 3",
                       "inputs": [{"name": "n", "type": {"kind": "decimal"}}]});
    o.put(declaration(again), 2, None);
    assert_eq!(shared(&o), (false, true, true));
    assert_eq!(
        (entries.functions["f"].version, o.functions["f"].version),
        (1, 2)
    );
}

/// A plan stands while the ontology holds the entries it was made from,
/// and a step's entries are the same; it is made again when a function, a
/// value type or the type it reads is declared again, and only then. It
/// holds what it read: an ontology dropped and made again with another
/// body for `f` computes by that body, wherever its entries are allocated.
#[test]
fn a_plan_stands_until_what_it_was_made_from_is_declared_again() {
    let plans = record::Plans::default();
    let doc = |o: &Ontology| o.types[&TypeName::from("doc")].decl.clone();
    let kept = |a: &Ontology, b: &Ontology| {
        let first = plans.get(a, &doc(a));
        Arc::ptr_eq(&first, &plans.get(b, &doc(b)))
    };
    let o = computing_doc();
    assert!(kept(&o, &o) && kept(&o, &o.computing(&["doc".into()])));
    let again = [
        json!({"declare": "function", "name": "f", "backing": "expr", "expr": "n * 3",
               "inputs": [{"name": "n", "type": {"kind": "decimal"}}]}),
        json!({"declare": "value_type", "name": "money", "kind": "decimal", "scale": 2}),
        json!({"declare": "type", "name": "doc", "fields": [{"name": "n", "type": {"kind": "decimal"}}]}),
        json!({"declare": "value_type", "name": "other", "kind": "decimal", "scale": 2}),
        json!({"declare": "function", "name": "h", "backing": "expr", "expr": "n * 3"}),
    ];
    let made_again = again.map(|d| {
        let mut changed = o.clone();
        changed.put(declaration(d), 2, None);
        !kept(&o, &changed)
    });
    assert_eq!(made_again, [true, true, true, false, false]);

    let engine = lakelands_engine_mem::MemoryOpener::new()
        .open(&Location::memory("plans"), OpenMode::Create)
        .unwrap();
    let view = engine.view(None).unwrap();
    let (event, r) = (declared_at(7), record("doc", "a", json!({"n": "1.26"}), 2));
    let twice = |o: &Ontology| {
        let mut outputs = Outputs {
            view: view.as_ref(),
            staged: None,
            before: None,
            due: None,
            waiting: false,
            plans: &plans,
            keys: None,
            apart: None,
            gone: (&[], &[]),
        };
        let r = record::rederive(o, &r, &event, &BTreeMap::new(), &mut outputs).unwrap();
        r.unwrap().fields["twice"].clone()
    };
    let lone = |twice: &str| {
        let mut o = Ontology::default();
        let f = json!({"declare": "function", "name": "f", "backing": "expr", "expr": twice,
                       "inputs": [{"name": "n", "type": {"kind": "decimal"}}]});
        let doc = json!({"declare": "type", "name": "doc", "fields": [
            {"name": "n", "type": {"kind": "decimal"}},
            {"name": "twice", "type": {"kind": "decimal"}, "authority": "derived", "function": "f"}]});
        o.put(declaration(f), 1, None);
        o.put(declaration(doc), 1, None);
        o
    };
    assert_eq!(twice(&lone("n * 2")), json!("2.52"));
    assert_eq!(twice(&lone("n * 3")), json!("3.78"));
}

/// A type whose fields cannot be ordered (the declaration that makes one
/// is refused, so only a log can hold it) fails when a live record of it
/// is computed, and only then: a retired one is left as it is.
#[test]
fn a_type_that_cannot_be_ordered_fails_only_at_a_live_record() {
    let mut o = Ontology::default();
    let d = |n: &str, more: serde_json::Value| {
        let mut f = json!({"name": n, "type": {"kind": "decimal"}, "authority": "derived"});
        f.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        f
    };
    for t in [
        json!({"declare": "function", "name": "g", "backing": "remote",
               "inputs": [{"name": "y", "type": {"kind": "decimal"}}]}),
        json!({"declare": "type", "name": "backed", "fields": [
            d("x", json!({"function": "g"})), d("y", json!({"derived": "x + 1"}))]}),
        json!({"declare": "type", "name": "derived", "fields": [
            d("a", json!({"derived": "b + 1"})), d("b", json!({"derived": "a + 1"}))]}),
    ] {
        o.put(declaration(t), 1, None);
    }
    let engine = lakelands_engine_mem::MemoryOpener::new()
        .open(&Location::memory("unordered"), OpenMode::Create)
        .unwrap();
    let view = engine.view(None).unwrap();
    let event = declared_at(7);
    let flaw = |ty: &str, retired: bool| {
        let mut outputs = Outputs {
            view: view.as_ref(),
            staged: None,
            before: None,
            due: None,
            waiting: false,
            plans: &record::Plans::default(),
            keys: None,
            apart: None,
            gone: (&[], &[]),
        };
        let r = StoredRecord {
            retired,
            ..record(ty, "k", json!({}), 2)
        };
        let answer = record::rederive(&o, &r, &event, &BTreeMap::new(), &mut outputs);
        let named =
            |e: Error| ["CannotOrder", "CannotDerive"].map(|f| format!("{e:?}").contains(f));
        answer.map(|r| r.is_some()).map_err(named)
    };
    assert_eq!(flaw("backed", true), Ok(false));
    assert_eq!(flaw("derived", true), Ok(false));
    assert_eq!(flaw("backed", false), Err([true, false]));
    assert_eq!(flaw("derived", false), Err([false, true]));
}

/// A value type's step renames an old value in every field of the value
/// type but one a backed function computes, at its position, and leaves
/// the version, the flags, the provenance and every other value as they
/// were; a record that holds no old value is untouched.
#[test]
fn a_value_step_renames_every_field_but_a_backed_one_and_nothing_else() {
    let mut o = Ontology::default();
    for d in [
        json!({"declare": "value_type", "name": "s", "kind": "text", "one_of": ["b", "c"]}),
        json!({"declare": "function", "name": "far", "backing": "remote",
               "inputs": [{"name": "x", "type": {"kind": "text"}}]}),
        json!({"declare": "type", "name": "t", "fields": [
            {"name": "x", "type": {"kind": "text", "value_type": "s"}},
            {"name": "y", "type": {"kind": "text", "value_type": "s"}, "authority": "derived",
             "derived": "x", "depends_on": ["x"]},
            {"name": "z", "type": {"kind": "text", "value_type": "s"}, "authority": "derived",
             "function": "far", "depends_on": ["x"]},
            {"name": "w", "type": {"kind": "text"}}]}),
    ] {
        o.put(declaration(d), 1, None);
    }
    let renames = [("a", "b"), ("b", "c")].map(|(o, n)| (o.to_owned(), n.to_owned()));
    let step = Values::new(&o, Position(9), &"s".into(), &renames);
    let mut r = record("t", "k", json!({"x": "a", "y": "b", "z": "a", "w": "a"}), 3);
    r.retired = true;
    let meta = json!({"origin": "authored", "known_at": "2026-10-07T00:00:00Z", "position": 3,
                      "writer": "agent:a"});
    r.meta
        .insert("x".into(), serde_json::from_value(meta).unwrap());
    let after = step.apply(r.clone());
    let fields = serde_json::to_value(&after.fields).unwrap();
    assert_eq!(fields, json!({"x": "b", "y": "c", "z": "a", "w": "a"}));
    assert_eq!(
        (after.position, after.version, after.retired, &after.meta),
        (Position(9), r.version, true, &r.meta)
    );
    let none = record("t", "n", json!({"x": "c", "w": "a"}), 4);
    assert_eq!(step.apply(none.clone()), none);
    let other = record("u", "k", json!({"x": "a"}), 4);
    assert_eq!(step.apply(other.clone()), other);
}

/// A lake, its catalog and its owner.
pub(super) type Owned = (Arc<Lake>, Arc<dyn lakelands_api::Catalog>, Principal);

/// The seams of a memory lake.
fn memory() -> Seams {
    Seams {
        engines: vec![Arc::new(lakelands_engine_mem::MemoryOpener::new())],
        ..Seams::default()
    }
}

/// A memory lake.
pub(super) fn owned(name: &str) -> Owned {
    opened(name, &Location::memory(name), memory())
}

/// The lake `name` created at `location`.
fn opened(name: &str, location: &Location, seams: Seams) -> Owned {
    use lakelands_api::LakeStore;
    let lake = Lake::open(location, seams, OpenMode::Create);
    let lake = Arc::new(lake.expect("the lake opens"));
    let cat = crate::doors::Store {
        lake: lake.clone(),
        owns: false,
    }
    .catalog(Default::default());
    let owner = Principal {
        kind: lakelands_api::principal::PrincipalKind::Human,
        id: "owner".into(),
        lake: name.into(),
        grants: lakelands_api::principal::Grants::owner(),
    };
    (lake, cat, owner)
}

/// A type of text fields.
pub(super) fn text_type(name: &str, fields: &[&str]) -> serde_json::Value {
    let fields: Vec<_> = (fields.iter())
        .map(|f| json!({"name": f, "type": {"kind": "text"}}))
        .collect();
    json!({"declare": "type", "name": name, "fields": fields})
}

/// The shape a chain of declaring appends leaves, built at the first read
/// of its position, is the one the projection makes there in every member:
/// each declaration in force since its own position, put in the log's
/// order, with the settings and renames of the shape before it
/// (lakelands#1056).
#[tokio::test]
async fn a_left_shape_is_the_one_the_projection_makes() {
    let (lake, cat, owner) = owned("left");
    let declare = async |d: serde_json::Value| cat.declare(&owner, declaration(d)).await.unwrap();
    declare(text_type("t", &["a"])).await;
    let f = |expr: &str| {
        json!({"declare": "function", "name": "f", "backing": "expr", "expr": expr,
               "inputs": [{"name": "n", "type": {"kind": "decimal"}}]})
    };
    declare(f("n * 2")).await;
    declare(json!({"declare": "type", "name": "w", "fields": [
        {"name": "n", "type": {"kind": "decimal"}},
        {"name": "twice", "type": {"kind": "decimal"}, "authority": "derived", "function": "f"}]}))
    .await;
    let floor = serde_json::from_value(json!({"key": "floor", "value": 3})).unwrap();
    let setting = (TypeName::from("sys.setting"), "floor".into());
    let set = cat.upsert(&owner, &setting.0, &setting.1, floor, Default::default());
    set.await.unwrap();
    let head = || lake.engine.view(None).unwrap();
    lake.shape(head().as_ref()).unwrap();
    for fields in [&["a"][..], &["a", "b"]] {
        declare(text_type("u", fields)).await;
    }
    declare(f("n * 3")).await;
    declare(text_type("t", &["a", "c"])).await;
    let at = lake.head().0;
    let left = lock(&lake.shapes)
        .held
        .iter()
        .any(|(range, held)| range.contains(&at) && matches!(held, HeldShape::Left(_)));
    assert!(left, "the last append left the shape");
    let (view, left) = {
        let view = head();
        let left = lake.shape(view.as_ref()).unwrap();
        (view, left)
    };
    let o = Ontology::from_declared(&view.declarations().unwrap());
    assert_eq!(left.ontology, o);
    assert_eq!(left.declared, o.declared(), "each since its own position");
    let settings = settings_in(view.as_ref(), &o).unwrap();
    assert_eq!(
        (&left.settings, &left.renames),
        (&settings, &lake.renames(None).unwrap())
    );
    assert_eq!(left.settings.get("floor"), Some(&json!(3)));
}

/// A catch-up gives the writer the ontology and settings of the shape held
/// for the head; a take-over drops what was held before it (lakelands#2091).
#[tokio::test]
async fn a_catch_up_takes_the_shape_held_and_a_take_over_drops_it() {
    let (lake, cat, owner) = owned("caught");
    let d = declaration(text_type("t", &["a"]));
    cat.declare(&owner, d).await.unwrap();
    let mark = BTreeMap::from([("marked".to_owned(), json!(1))]);
    let t = TypeName::from("t");
    {
        let marked = Arc::new(Shape {
            declared: Vec::new(),
            settings: mark.clone(),
            renames: Vec::new(),
            ontology: Ontology::default(),
        });
        lake.drop_shapes();
        lock(&lake.shapes).keep(lake.head().0, None, HeldShape::Built(marked));
        let mut w = lock(&lake.writer);
        lake.catch_up_in(&mut w).unwrap();
        assert_eq!(w.settings, mark, "the shape held, not one read again");
        assert!(!w.ontology.types.contains_key(&t));
        let lease = w.lease.take().unwrap();
        lake.engine.release_lease(&lease).unwrap();
    }
    assert!(crate::exec::write(&lake, |t| t.take_over()).await.unwrap());
    let w = lock(&lake.writer);
    assert!(w.settings.is_empty() && w.ontology.types.contains_key(&t));
}

/// A read during a rebuild builds from the projection not yet replaced; the
/// writer takes none of it once the scratch is swapped in (lakelands#2091).
#[tokio::test]
async fn a_read_during_a_rebuild_leaves_the_writer_nothing_stale() {
    use lakelands_api::seam::{Count, Level, Meter, Metered, Spread};
    struct Reads(OnceLock<Weak<Lake>>);
    impl Meter for Reads {
        fn count(&self, _: Metered<'_>, _: Count, _: u64) {}
        fn level(&self, _: Metered<'_>, n: Level, value: u64) {
            let lake = self.0.get().and_then(Weak::upgrade);
            if let (Level::Rebuilding, 1, Some(lake)) = (n, value, lake) {
                let view = lake.engine.view(None).unwrap();
                lake.shape(view.as_ref()).unwrap();
            }
        }
        fn observe(&self, _: Metered<'_>, _: Spread, _: u64) {}
    }
    let name = format!("reread-{}", std::process::id());
    let dir = std::env::temp_dir().join(format!("lakelands-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let reads = Arc::new(Reads(OnceLock::new()));
    let seams = Seams {
        engines: vec![Arc::new(lakelands_engine_sqlite::SqliteOpener)],
        meter: Some(reads.clone()),
        ..Seams::default()
    };
    let location = Location::sqlite(name.as_str(), &dir);
    let (lake, cat, owner) = opened(&name, &location, seams);
    reads.0.set(Arc::downgrade(&lake)).unwrap();
    let (ty, key) = ("sys.setting".into(), "floor".into());
    let floor = |n: u64| json!({"key": "floor", "value": n});
    let row = serde_json::from_value(floor(3)).unwrap();
    let write = cat.upsert(&owner, &ty, &key, row, Default::default());
    write.await.unwrap();
    let head = lake.head();
    let projection = lake.engine.projection();
    projection.begin().unwrap();
    let drifted = &record("sys.setting", "floor", floor(9), head.0);
    projection.put_record(drifted).unwrap();
    projection.commit(head).unwrap();
    let mut w = lock(&lake.writer);
    lake.rebuild_held(&mut w).unwrap();
    assert_eq!(w.settings.get("floor"), Some(&json!(3)));
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A chain of left shapes holds `LEFT_LINKS` appends at most: the append
/// past them leaves nothing, and the next read builds from the engine. A
/// whole chain is read and dropped on a thread of 64 KiB, unlinked in a
/// loop; dropped by each link's own drop in turn, it overflows that stack
/// (lakelands#1056).
#[tokio::test]
async fn a_chain_of_left_shapes_is_bounded_and_unlinked_in_a_loop() {
    let (lake, cat, owner) = owned("chain");
    let declare = async |d: serde_json::Value| cat.declare(&owner, declaration(d)).await.unwrap();
    declare(text_type("t", &["a"])).await;
    let types = lake.shape(lake.engine.view(None).unwrap().as_ref());
    let types = types.unwrap().ontology.types.len();
    for i in 0..=LEFT_LINKS {
        declare(text_type(&format!("u{i}"), &["a"])).await;
    }
    let held = |at: u64| {
        let held = lock(&lake.shapes);
        let left = |(range, held): &(RangeInclusive<u64>, HeldShape)| match held {
            HeldShape::Left(left) if range.contains(&at) => Some(left.links),
            _ => None,
        };
        held.held.iter().find_map(left)
    };
    let head = lake.head().0;
    assert_eq!((held(head - 1), held(head)), (Some(LEFT_LINKS), None));
    drop(cat);
    let read_and_drop = move || {
        let then = lake.engine.view(Some(Position(head - 1))).unwrap();
        assert_eq!(
            lake.shape(then.as_ref()).unwrap().ontology.types.len(),
            types + LEFT_LINKS
        );
        let now = lake.engine.view(None).unwrap();
        assert_eq!(
            lake.shape(now.as_ref()).unwrap().ontology.types.len(),
            types + LEFT_LINKS + 1
        );
        drop((then, now));
        drop(lake);
    };
    let small = std::thread::Builder::new().stack_size(64 * 1024);
    small
        .spawn(read_and_drop)
        .unwrap()
        .join()
        .expect("read and dropped in 64 KiB");
}

/// Upsert a `t` of text `a` keyed `key`, and answer the head after it.
async fn upserted(
    lake: &Lake,
    cat: &dyn lakelands_api::Catalog,
    owner: &Principal,
    key: &str,
) -> u64 {
    let fields = serde_json::from_value(json!({"a": key})).unwrap();
    let (ty, key) = (TypeName::from("t"), key.into());
    let up = cat.upsert(owner, &ty, &key, fields, Default::default());
    up.await.unwrap();
    lake.head().0
}

/// The shape at `at`.
fn shape_at(lake: &Lake, at: u64) -> Arc<Shape> {
    let view = lake.engine.view(Some(Position(at))).unwrap();
    lake.shape(view.as_ref()).unwrap()
}

/// A read before a redeclaration is answered with the shape of its own
/// position, not the head's; where the last event that ends a range
/// stands is learnt from the projection at a build: a withdrawal, then a
/// retired setting, each held at its own position (lakelands#1501).
#[tokio::test]
async fn a_read_before_a_range_ends_keeps_its_own_shape_and_the_ending_is_learnt() {
    let (lake, cat, owner) = owned("ending");
    let declare = async |d: serde_json::Value| cat.declare(&owner, declaration(d)).await.unwrap();
    declare(text_type("t", &["a"])).await;
    let old = upserted(&lake, cat.as_ref(), &owner, "k0").await;
    let fields = |at: u64| {
        let t = &shape_at(&lake, at).ontology.types[&TypeName::from("t")];
        let names = t.decl.fields.iter().map(|f| f.name.to_string());
        names.collect::<Vec<_>>()
    };
    declare(text_type("t", &["a", "b"])).await;
    assert_eq!(
        [fields(lake.head().0), fields(old)],
        [&["a", "b"][..], &["a"]]
    );
    declare(text_type("u", &["a"])).await;
    declare(json!({"declare": "withdraw", "kind": "type", "name": "u"})).await;
    let withdrawn = lake.head().0;
    let learnt = async |key: &str| {
        let head = upserted(&lake, cat.as_ref(), &owner, key).await;
        let mut shapes = lock(&lake.shapes);
        shapes.clear();
        assert_eq!(shapes.ended, None, "a clear drops where the ending stands");
        drop(shapes);
        shape_at(&lake, head);
        lock(&lake.shapes).ended
    };
    assert_eq!(learnt("k1").await, Some((withdrawn, withdrawn + 1)));
    let floor = serde_json::from_value(json!({"key": "floor", "value": 3})).unwrap();
    let setting = (TypeName::from("sys.setting"), "floor".into());
    let set = cat.upsert(&owner, &setting.0, &setting.1, floor, Default::default());
    set.await.unwrap();
    let retire = cat.retire(&owner, &setting.0, &setting.1, Default::default());
    retire.await.unwrap();
    let retired = lake.head().0;
    assert_eq!(learnt("k2").await, Some((retired, retired + 1)));
}

/// Between an append's fold and its publish the head stands behind what a
/// read finds and the writer keeps, which is not told at it (lakelands#1632).
#[tokio::test]
async fn a_description_kept_past_the_published_head_is_not_told_at_it() {
    let (lake, cat, owner) = owned("unpublished");
    let (head, before) = (lakelands_api::ReadAt::default(), lake.head());
    let t = declaration(text_type("t", &["a"]));
    cat.declare(&owner, t).await.unwrap();
    let kept = cat.describe(&owner, head).await.unwrap();
    lake.set_head(before.0);
    let told = cat.describe(&owner, head).await.unwrap();
    assert_eq!(told.position, kept.position);
}

/// A `declared` event of the type `t`, at `at`.
fn declared_type(t: serde_json::Value, at: u64) -> Event {
    let body = EventBody::Declared {
        declaration: Declaration::Type(ty(t)),
        schema_hash: None,
        version: 1,
        with_the_set: false,
    };
    let draft = Draft::system(Timestamp(5), body);
    log::seal(&"l".into(), Position(at), &Digest::zero(), 1, draft).0
}

#[test]
fn a_scoped_refold_walks_only_what_its_records_read() {
    let to = |name: &str, target: &str| json!({"name": name, "type": {"kind": "reference", "target": target}});
    let wide = [
        declared_type(json!({"name": "country", "fields": []}), 1),
        declared_type(json!({"name": "town", "fields": [to("in", "country")]}), 2),
        declared_type(json!({"name": "person", "fields": [to("home", "town")]}), 3),
        declared_type(json!({"name": "visit", "fields": [to("who", "person")]}), 4),
        declared_type(json!({"name": "order", "fields": []}), 5),
    ];
    let types = BTreeSet::from([TypeName::from("person")]);
    let names = |n: &[&str]| {
        n.iter()
            .map(|&t| TypeName::from(t))
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(
        scrub::near(&types, &wide),
        names(&["country", "person", "town"])
    );
}

/// A removal's restate is the scoped pass where nothing else reads the
/// records it takes: its way names the scoped refold, with no reason
/// beside it, so the keys its walk gathered are all its pages fold (099).
#[tokio::test]
async fn a_removals_restate_is_scoped() {
    use lakelands_api::LakeStore;
    use lakelands_api::write::Selection;

    let (lake, cat, owner) = owned("scoped-removal");
    let t = declaration(
        json!({"declare": "type", "name": "t", "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}, "authority": "source"},
        {"name": "a", "type": {"kind": "text"}, "authority": "source"}]}),
    );
    cat.declare(&owner, t).await.unwrap();
    let crm = SourceId::from("crm");
    let record = |key: &str| lakelands_api::SourceRecord {
        source: None,
        upstream: None,
        ty: "t".into(),
        key: key.into(),
        fields: serde_json::from_value(json!({"id": key, "a": "x"})).unwrap(),
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: None,
        by: None,
    };
    let records = (0..20).map(|i| record(&format!("k{i}"))).collect();
    let fed = lakelands_api::ingest_all(cat.as_ref(), &owner, &crm, records);
    fed.await.expect("the records are written");
    let all = Selection::WrittenBefore(Timestamp::from_date(9999, 1, 1).expect("a date"));
    let door = crate::doors::Store {
        lake: lake.clone(),
        owns: false,
    };
    let done = door.remove_values(&crm, &all, false, None).await;
    assert_eq!(done.expect("the removal runs").events, 20);
    let way = lake
        .forget_way()
        .expect("the removal restated the projection");
    assert!(
        way.scoped && way.why.is_empty() && way.records == 20,
        "the removal restated its twenty records by the scoped refold, with no reason for the \
         rebuild: {way:?}"
    );
}

/// The levels a meter was told, in order.
#[derive(Default)]
struct Told(std::sync::Mutex<Vec<(lakelands_api::seam::Level, u64)>>);

impl lakelands_api::seam::Meter for Told {
    fn count(&self, _: lakelands_api::seam::Metered<'_>, _: lakelands_api::seam::Count, _: u64) {}
    fn level(&self, _: lakelands_api::seam::Metered<'_>, n: lakelands_api::seam::Level, v: u64) {
        lock(&self.0).push((n, v));
    }
    fn observe(&self, _: lakelands_api::seam::Metered<'_>, _: lakelands_api::seam::Spread, _: u64) {
    }
}

/// An open that folds tells the log's end before its first
/// `FoldedThrough`, and tells `FoldedThrough` at each page it commits, in
/// every mode that folds (lakelands#2193); and before it where the fold
/// begins: the projection's position, 0 for a rebuild, the tip where
/// nothing is left to fold (lakelands#2337).
#[test]
fn an_open_that_folds_tells_the_tip_before_it_folds() {
    use lakelands_api::seam::Level;
    let events = 3 * PAGE as u64 + 100;
    for mode in [OpenMode::Write, OpenMode::Rebuild] {
        let name = format!("tip-first-{mode:?}").to_lowercase();
        let opener = lakelands_engine_mem::MemoryOpener::new();
        let seams = |meter: Option<Arc<Told>>| Seams {
            engines: vec![Arc::new(opener.clone())],
            meter: meter.map(|m| m as Arc<dyn lakelands_api::seam::Meter>),
            ..Seams::default()
        };
        let location = Location::memory(name.as_str());
        let (lake, cat, owner) = opened(&name, &location, seams(None));
        let ty = serde_json::from_value(text_type("note", &["body"])).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            cat.declare(&owner, ty).await.unwrap();
            for n in 0..events {
                let row = serde_json::from_value(json!({"body": "x"})).unwrap();
                let (t, k) = ("note".into(), format!("k{n}").into());
                let put = cat.upsert(&owner, &t, &k, row, Default::default());
                put.await.unwrap();
            }
        });
        let end = lake.head().0;
        // A stop that left the projection a page into the log.
        lake.engine.projection().clear().unwrap();
        let page = lake.pages(Position::GENESIS).next().unwrap().unwrap();
        let mut w = lock(&lake.writer);
        lake.fold_all(&mut w, &page, Default::default(), true)
            .unwrap();
        drop(w);
        let stopped = lake.engine.projection().folded_through().unwrap();
        drop((lake, cat));
        let meter = Arc::new(Told::default());
        let reopened = Lake::open(&location, seams(Some(meter.clone())), mode).unwrap();
        let told = lock(&meter.0).clone();
        let first = |l| told.iter().position(|(n, _)| *n == l);
        let (tip, folded) = (first(Level::Tip), first(Level::FoldedThrough));
        assert!(tip < folded, "{mode:?}: Tip first, told {told:?}");
        assert_eq!(told[tip.unwrap()].1, end, "{mode:?}: the log's end");
        let through = told.iter().filter(|(n, _)| *n == Level::FoldedThrough);
        assert!(through.count() >= 3, "{mode:?}: a commit for each page");
        let from = first(Level::FoldFrom).unwrap();
        assert!(Some(from) < folded, "{mode:?}: FoldFrom first, {told:?}");
        let resumed = if mode == OpenMode::Write {
            stopped.unwrap().0
        } else {
            0
        };
        assert_eq!(told[from].1, resumed, "{mode:?}: where the fold began");
        drop(reopened);
        for mode in [OpenMode::Write, OpenMode::Read] {
            let meter = Arc::new(Told::default());
            Lake::open(&location, seams(Some(meter.clone())), mode).unwrap();
            let told = lock(&meter.0);
            let of = |l| told.iter().find(|(n, _)| *n == l).map(|t| t.1);
            assert_eq!(of(Level::FoldFrom), of(Level::Tip), "{mode:?}: {told:?}");
        }
    }
}

/// A function field's inputs are part of what it computes: a changed list,
/// or the same inputs in another order, is a change; a description is not
/// (lakelands#2196).
#[test]
fn computing_changed_reads_the_inputs_of_a_function_field() {
    let by = |inputs: &[&str], note: &str| {
        ty(json!({"name": "doc", "fields": [
            {"name": "a", "type": {"kind": "text"}},
            {"name": "b", "type": {"kind": "text"}, "description": note},
            {"name": "c", "type": {"kind": "text"}, "authority": "derived",
             "function": "look", "depends_on": inputs}]}))
    };
    let base = by(&["a", "b"], "x");
    assert!(!fold::computing_changed(&base, &by(&["a", "b"], "y")));
    assert!(fold::computing_changed(&base, &by(&["b", "a"], "x")));
    assert!(fold::computing_changed(&base, &by(&["a"], "x")));
}

/// The options of a call that does `end` with the window `id`.
fn window(id: &str, end: WindowEnd) -> IngestOpts {
    let id = WindowId(id.to_owned());
    IngestOpts {
        window: Some(IngestWindow { id, end }),
        ..IngestOpts::default()
    }
}

/// A record of `t` at `key`, as a source sends it.
fn sent(key: &str) -> lakelands_api::SourceRecord {
    serde_json::from_value(json!({"type": "t", "key": key, "fields": {"a": "1"}})).unwrap()
}

/// A call of the window `id`, with a record of `t` per key: its answers.
async fn windowed(
    (_, cat, owner): &Owned,
    (id, end): (&str, WindowEnd),
    keys: &[&str],
) -> Result<Vec<Committed>> {
    let (opts, records) = (window(id, end), keys.iter().map(|key| sent(key)).collect());
    lakelands_api::catalog::ingest_all_with(&**cat, owner, &"bank".into(), opts, records).await
}

/// A body still being sent.
struct Sending(tokio::sync::mpsc::UnboundedReceiver<lakelands_api::SourceRecord>);

impl futures_core::Stream for Sending {
    type Item = lakelands_api::Result<lakelands_api::SourceRecord>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.0.poll_recv(cx).map(|r| r.map(Ok))
    }
}

/// Two calls are still sending when a window is abandoned: the one of that
/// window stages nothing in the next of its name, and the one beside it has
/// the room the abandoned records took.
#[tokio::test]
async fn an_abandoned_window_leaves_the_calls_still_sending_nothing_of_it() {
    let mut location = Location::memory("window-sending");
    location.limits.held_window_records = 2;
    let o = opened("window-sending", &location, memory());
    let sending = async |id, end| {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let (source, body) = ("bank".into(), Box::pin(Sending(rx)));
        let call = o.1.ingest_with(&o.2, &source, window(id, end), body);
        (tx, call.await.expect("the call is taken"))
    };
    let open = windowed(&o, ("w", WindowEnd::Open), &["1"]).await;
    assert!(open.expect("staged").is_empty());
    let (late, mut refused) = sending("w", WindowEnd::Hold).await;
    let (beside, mut staged) = sending("beside", WindowEnd::Open).await;
    let gone = windowed(&o, ("w", WindowEnd::Abandon), &[]).await;
    assert!(gone.expect("abandoned").is_empty());
    for key in ["2", "3"] {
        beside.send(sent(key)).expect("the call reads on");
    }
    drop(beside);
    let said = std::future::poll_fn(|cx| staged.as_mut().poll_next(cx)).await;
    assert!(said.is_none(), "both fit: {said:?}");
    let left = windowed(&o, ("beside", WindowEnd::Abandon), &[]).await;
    assert!(
        left.expect("abandoned").is_empty(),
        "an open window costs the bound"
    );
    let open = windowed(&o, ("w", WindowEnd::Open), &[]).await;
    assert!(open.expect("its name is free").is_empty());
    late.send(sent("4")).expect("the call reads on");
    let said = std::future::poll_fn(|cx| refused.as_mut().poll_next(cx)).await;
    let Some(Err(e)) = said else {
        panic!("its window is gone: {said:?}")
    };
    let case = e.case().map(|said| &said.case);
    assert!(matches!(case, Some(Case::IngestWindowUnknown)), "{e:?}");
}

/// What a lake staged under a lease it lost is gone: the window is unknown
/// to its caller, who may open one of its name.
#[tokio::test]
async fn a_lost_lease_drops_the_lakes_held_windows() {
    let o = owned("window-lease");
    let open = windowed(&o, ("w", WindowEnd::Open), &["1"]).await;
    assert!(open.expect("staged").is_empty());
    lock(&o.0.writer).lost = true;
    o.0.unleased();
    let hold = windowed(&o, ("w", WindowEnd::Hold), &["2"]).await;
    let hold = hold.expect_err("the window is gone");
    let case = hold.case().map(|said| &said.case);
    assert!(matches!(case, Some(Case::IngestWindowUnknown)), "{hold:?}");
    let open = windowed(&o, ("w", WindowEnd::Open), &["3"]).await;
    assert!(open.expect("its name is free").is_empty());
}

/// A handle with no lease, and no lost one to take again, refuses an
/// ingest before any line; the lost writer above is let through.
#[tokio::test]
async fn a_handle_without_the_lease_refuses_an_ingest_whole() {
    let o = owned("ingest-standby");
    o.0.unleased();
    let refused = windowed(&o, ("w", WindowEnd::Open), &[]).await;
    let situation = refused.expect_err("refused").situation().cloned();
    assert!(matches!(
        situation,
        Some(Situation::ReadOnly {
            leased_elsewhere: true,
            ..
        })
    ));
}

/// A window no call named for `held_window_secs` is dropped at the next
/// call that names any, before that call's records are counted.
#[tokio::test]
async fn an_idle_window_expires() {
    for (secs, wait, expired) in [(0, 5, true), (1, 1_100, true), (600, 5, false)] {
        let name = format!("window-idle-{secs}");
        let mut location = Location::memory(&*name);
        location.limits.held_window_secs = secs;
        location.limits.held_window_records = 1;
        let o = opened(&name, &location, memory());
        let open = windowed(&o, ("w", WindowEnd::Open), &["1"]).await;
        assert!(open.expect("staged").is_empty());
        tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
        let beside = windowed(&o, ("beside", WindowEnd::Open), &["2"]).await;
        assert_eq!(beside.is_ok(), expired, "{beside:?}");
        let hold = windowed(&o, ("w", WindowEnd::Hold), &[]).await;
        assert_eq!(hold.is_err(), expired, "{hold:?}");
    }
}

/// A purge report's view of a type that keeps its current state alone,
/// changed since the report was read, is the report's stale refusal (137,
/// lakelands#2292); the suite holds the plain past read and the removal.
#[tokio::test]
async fn a_purge_report_behind_a_type_alone_is_stale() {
    let (lake, cat, owner) = owned("alone");
    let mut t = text_type("t", &["a"]);
    t["head_only"] = json!(true);
    cat.declare(&owner, declaration(t)).await.unwrap();
    let (ty, key) = (TypeName::from("t"), RecordKey::from("k"));
    let mut at = Vec::new();
    for a in ["one", "two"] {
        let fields = serde_json::from_value(json!({ "a": a })).unwrap();
        (cat.upsert(&owner, &ty, &key, fields, Default::default()))
            .await
            .unwrap();
        at.push(lake.head());
    }
    let view = lake.engine.view(Some(at[0])).unwrap();
    let report = crate::reads::reported(&lake, view, crate::preflight::Act::Purge).unwrap();
    let stale = report.get(&ty, &key).unwrap_err();
    assert_eq!(
        stale.case().map(|said| &said.case),
        Some(&Case::PurgeReportStale)
    );
}
