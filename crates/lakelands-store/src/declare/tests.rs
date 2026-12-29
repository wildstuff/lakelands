use lakelands_api::error::Case;
use lakelands_api::ontology::{Derived, FieldDecl, MatchPair, RelationDecl, StorageKind, TypeDecl};
use lakelands_api::write::Declaration;

use super::*;

/// A type of `fields`, all text.
fn ty(fields: &[&str]) -> TypeDecl {
    let fields = fields.iter().map(|f| FieldDecl::of(*f, StorageKind::Text));
    TypeDecl {
        fields: fields.collect(),
        ..TypeDecl::named("t")
    }
}

fn kept(o: &Ontology, fields: &[&str]) -> bool {
    let d = Declaration::Type(ty(fields));
    let e = check_declaration(o, &d, false).err();
    matches!(
        e.as_ref().and_then(Error::case).map(|s| &s.case),
        Some(Case::FieldNameKept { .. })
    )
}

#[test]
fn a_new_field_that_begins_with_an_underscore_is_refused_and_one_the_type_holds_is_kept() {
    // A lake written before the rule, whose type holds `_old`.
    let mut o = Ontology::default();
    o.put(Declaration::Type(ty(&["a", "_old"])), 1, None);
    assert!(
        !kept(&o, &["a", "_old", "b"]),
        "a field the type holds keeps its name"
    );
    assert!(kept(&o, &["a", "_old", "_new"]), "a new one is refused");
    assert!(
        kept(&Ontology::default(), &["_x"]),
        "on a type that is new too"
    );
}

/// A type of one field and `relations`, each carried by link records.
fn linked(name: &str, relations: &[(&str, &str)]) -> Declaration {
    let rs = relations
        .iter()
        .map(|(r, to)| lakelands_api::ontology::RelationDecl::to(*r, *to));
    Declaration::Type(TypeDecl {
        fields: vec![FieldDecl::of("a", StorageKind::Text)],
        relations: rs.collect(),
        ..TypeDecl::named(name)
    })
}

#[test]
fn a_declarations_tool_names_are_judged_against_the_lakes_alone_as_the_whole_judges_them() {
    let mut lake = Ontology::default().named();
    for d in [
        linked("a", &[("b-c", "x")]),
        linked("x", &[]),
        linked("a_b", &[]),
    ] {
        crate::writes::put_as_appended(&mut lake, &d, Some);
    }
    // Clear where, and only where, the whole lake with it has no problem.
    let judged = |o: &Ontology, d: &Declaration, problem: bool, what: &str| {
        let clear = o.tool_names().is_some_and(|n| n.clear(o, d));
        let whole = tool_problems(o, d);
        assert_eq!(
            (clear, !whole.is_empty()),
            (!problem, problem),
            "{what}: {whole:?}"
        );
    };
    judged(
        &lake,
        &linked("invoice", &[("to", "x")]),
        false,
        "a new type",
    );
    judged(
        &lake,
        &linked("A-b", &[]),
        true,
        "a name that folds onto a type's",
    );
    judged(
        &lake,
        &linked("a", &[("b_c", "x")]),
        true,
        "a link type that folds onto the one kept",
    );
    judged(
        &lake,
        &linked("x", &[("door", "x")]),
        false,
        "a relation named like a door",
    );
    judged(
        &lake,
        &linked(&"l".repeat(70), &[]),
        true,
        "a name too long",
    );
    judged(
        &lake,
        &linked("a_b", &[("c", "x")]),
        true,
        "a link that folds onto another's",
    );
    // A type its author is not shown is no name to it.
    let mut seen = lake.clone();
    seen.types.remove(&TypeName::from("a_b"));
    judged(&seen, &linked("A-b", &[]), false, "a type not shown");
    // In a set of three, two put before the third is judged.
    let mut set = lake.clone();
    for d in [linked("m", &[]), linked("n_o", &[("to", "x")])] {
        crate::writes::put_as_appended(&mut set, &d, Some);
    }
    judged(
        &set,
        &linked("p", &[("to", "m")]),
        false,
        "the third of a set of three",
    );
    judged(
        &set,
        &linked("N-o", &[]),
        true,
        "the third folding onto the second",
    );
    // A lake that holds a problem tells it to every declaration.
    let mut held = lake.clone();
    held.put(linked("A_B", &[]), 1, None);
    judged(
        &held,
        &linked("invoice", &[]),
        true,
        "a problem the lake holds",
    );
    // What a type made gives way to what it makes, as a lake made whole.
    let mut moved = lake.clone();
    crate::writes::put_as_appended(&mut moved, &linked("a", &[("d", "x")]), Some);
    judged(
        &moved,
        &linked("a_b", &[("c", "x")]),
        true,
        "a link type kept after its relation goes",
    );
    let whole = Ontology::from_declared(&moved.declared()).named();
    assert_eq!(
        moved.tool_names(),
        whole.tool_names(),
        "the names kept are the lake's"
    );
    // A verb withdrawn gives way too (lakelands#1219).
    let verb: Declaration = serde_json::from_value(serde_json::json!({"declare": "verb",
        "name": "stamp", "on": "x", "risk": "low", "effect": "write", "set": [{"field": "a", "value": "'v'"}]}))
    .expect("a verb");
    let mut withdrawn = moved.clone();
    crate::writes::put_as_appended(&mut withdrawn, &verb, Some);
    assert_ne!(
        withdrawn.tool_names(),
        moved.tool_names(),
        "the verb makes a name"
    );
    withdrawn.take_out(lakelands_api::write::DeclarationKind::Verb, "stamp");
    let whole = Ontology::from_declared(&withdrawn.declared()).named();
    assert_eq!(
        withdrawn.tool_names(),
        whole.tool_names(),
        "the names kept are the lake's once a verb is withdrawn"
    );
}

/// The integer fault told without writing a declaration out is the one
/// its written form tells, wherever the number stands and in whatever
/// form: a typed expression's literal, a function's config, an
/// annotation, a field's initial value, a negative one, a float; or none.
#[test]
fn an_integer_fault_is_told_as_the_written_declaration_tells_it() {
    use serde_json::json;
    let duration =
        |micros: i64| json!({"op": "lit", "value": {"type": "duration", "value": micros}});
    let set = |filter: serde_json::Value| json!({"declare": "object_set", "name": "s", "of": "t", "where": filter});
    let function = |config: serde_json::Value| json!({"declare": "function", "name": "f", "backing": "http", "config": config});
    let annotated = |n: serde_json::Value| {
        json!({"declare": "type", "name": "t", "fields": [
            {"name": "a", "type": {"kind": "text"}, "annotations": {"acme.n": n}}]})
    };
    let initial = |n: serde_json::Value| {
        json!({"declare": "type", "name": "t", "fields": [
            {"name": "a", "type": {"kind": "number"}, "initial": n}]})
    };
    let beyond = [
        initial(json!(9_007_199_254_740_992_u64)),
        set(duration(9_007_199_254_740_992)),
        set(duration(-9_007_199_254_740_992)),
        function(json!({"a": [{"b": 9_007_199_254_740_993_u64}]})),
        function(json!(1e16)),
        function(json!(-1e16)),
        annotated(json!(9_007_199_254_740_992_u64)),
        annotated(json!(-9_007_199_254_740_993_i64)),
        set(json!("now() > 104250d")),
    ];
    let within = [
        initial(json!(9_007_199_254_740_991_u64)),
        set(duration(9_007_199_254_740_991)),
        set(duration(-9_007_199_254_740_991)),
        function(json!({"a": 9_007_199_254_740_991_u64, "b": 1e21})),
        function(json!(null)),
        annotated(json!(-9_007_199_254_740_991_i64)),
        set(json!("now() > 104249d")),
        json!({"declare": "type", "name": "t", "fields": [{"name": "a", "type": {"kind": "text"}}]}),
    ];
    for (d, told) in (beyond.iter().map(|d| (d, true))).chain(within.iter().map(|d| (d, false))) {
        let d: Declaration =
            serde_json::from_value(d.clone()).unwrap_or_else(|e| panic!("{d}: {e}"));
        let written = d.integer_fault();
        assert_eq!(written.is_some(), told, "{d:?}");
        assert_eq!(
            format!("{:?}", integer_fault(&d)),
            format!("{written:?}"),
            "{d:?}"
        );
    }
}

/// The store's judgement of a number stands on canonical's bound: both
/// keep 2^53 − 1 and both refuse the integer after it, so what a
/// declaration may carry is the same in either.
#[test]
fn within_agrees_with_canonicals_bound_at_its_edge() {
    use lakelands_api::canonical::{MAX_EXACT_INTEGER as MAX, integer_too_large};
    use serde::Serialize;
    for (n, held) in [(MAX, true), (MAX + 1, false)] {
        assert_eq!(serde_json::json!([n]).serialize(Within).is_ok(), held);
        assert_eq!(integer_too_large(&serde_json::json!([n])).is_none(), held);
        let neg = -(n as i64);
        assert_eq!(neg.serialize(Within).is_ok(), held);
    }
}

#[test]
fn a_member_is_read_from_a_json_field_only_and_a_member_pair_stands_alone() {
    let fields = |fields: &[(&str, StorageKind)]| {
        let fields = fields.iter().map(|(f, k)| FieldDecl::of(*f, *k));
        fields.collect()
    };
    let mut pot = TypeDecl {
        fields: fields(&[("name", StorageKind::Text), ("n", StorageKind::Number)]),
        ..TypeDecl::named("pot")
    };
    pot.key = vec!["name".into()];
    let mut o = Ontology::default();
    o.put(Declaration::Type(pot), 1, None);
    let judged = |r: RelationDecl| {
        let d = TypeDecl {
            fields: fields(&[("pots", StorageKind::Json), ("status", StorageKind::Text)]),
            relations: vec![r],
            ..TypeDecl::named("mandate")
        };
        let e = check_declaration(&o, &Declaration::Type(d), false).err()?;
        Some(e.case().expect("a case").case.clone())
    };
    let via = |via: Option<&str>, member: &str| RelationDecl {
        via: via.map(Into::into),
        member: Some(member.into()),
        ..RelationDecl::to("r", "pot")
    };
    let pairs = |pairs: &[(&str, &str)]| RelationDecl {
        derived: Some(Derived {
            pairs: (pairs.iter())
                .map(|(from, to)| MatchPair {
                    from: (*from).into(),
                    member: Some("name".into()),
                    to: (*to).into(),
                })
                .collect(),
            filter: None,
        }),
        ..RelationDecl::to("r", "pot")
    };

    assert_eq!(judged(via(Some("pots"), "name")), None);
    assert_eq!(judged(pairs(&[("pots", "name")])), None);
    for r in [
        via(None, "name"),
        via(Some("status"), "name"),
        via(Some("pots"), ""),
        pairs(&[("status", "name")]),
    ] {
        let case = judged(r);
        assert!(
            matches!(case, Some(Case::MemberMisplaced { .. })),
            "{case:?}"
        );
    }
    let case = judged(pairs(&[("pots", "name"), ("status", "name")]));
    assert!(
        matches!(case, Some(Case::MemberPairNotAlone { .. })),
        "{case:?}"
    );
    let case = judged(pairs(&[("pots", "n")]));
    assert!(matches!(case, Some(Case::PairKinds { .. })), "{case:?}");
}

/// The type `t` keyed by `k`, with `raw` erasable and `how` for the rest.
fn keyed(how: serde_json::Value) -> TypeDecl {
    let raw = serde_json::json!({"name": "raw", "type": {"kind": "text"},
                                 "authority": "source", "erasable": true});
    let mut fields = vec![raw];
    fields.extend(how.as_array().expect("fields").iter().cloned());
    let t = serde_json::json!({"name": "t", "key": ["k"], "fields": fields});
    serde_json::from_value(t).expect("a type")
}

#[test]
fn a_key_whose_origin_cannot_be_told_is_computed_from_an_erasable_field() {
    let k = |derived: &str| {
        keyed(serde_json::json!([{"name": "k", "type": {"kind": "text"},
            "authority": "derived", "derived": derived}]))
    };
    let o = Ontology::default();
    let judged = |t: TypeDecl| {
        let e = key_not_erasable(&o, &o, &t).err();
        e.as_ref().and_then(Error::case).map(|s| s.case.clone())
    };
    let unread = judged(k("lower(("));
    assert!(matches!(unread, Some(Case::ErasableKey)), "{unread:?}");
    assert_eq!(judged(k("'one'")), None);
}

#[test]
fn a_function_is_not_changed_to_compute_a_key_from_an_erasable_field() {
    let f = |by: &str, of: &str| -> Declaration {
        let f = serde_json::json!({"declare": "function", "name": "small", "backing": "expr",
            "expr": format!("{by}({of})"), "inputs": [{"name": of, "type": {"kind": "text"}}]});
        serde_json::from_value(f).expect("a function")
    };
    let by = |name: &str| {
        serde_json::json!({"name": name, "type": {"kind": "text"},
                                             "authority": "derived", "function": "small"})
    };
    let through = serde_json::json!({"name": "k", "type": {"kind": "text"},
                                     "authority": "derived", "derived": "upper(mid)"});
    let plain = serde_json::json!({"name": "plain", "type": {"kind": "text"},
                                   "authority": "source"});
    // The key itself, one through a field between, and a field no key reads,
    // beside a key its source sends or an older lake computes without it;
    // and a key the function computes from another field after as before.
    let own = serde_json::json!({"name": "k", "type": {"kind": "text"}, "authority": "source"});
    let older = serde_json::json!({"name": "k", "type": {"kind": "text"},
                                   "authority": "derived", "derived": "lower(raw)"});
    for (rest, of, refused) in [
        (serde_json::json!([plain, by("k")]), "raw", true),
        (serde_json::json!([plain, by("mid"), through]), "raw", true),
        (serde_json::json!([plain, by("mid"), own]), "raw", false),
        (serde_json::json!([plain, by("mid"), older]), "raw", false),
        (serde_json::json!([plain, by("k")]), "plain", false),
    ] {
        let mut o = Ontology::default();
        o.put(f("lower", "plain"), 1, None);
        o.put(Declaration::Type(keyed(rest.clone())), 1, None);
        let e = check_declaration(&o, &f("upper", of), false).err();
        let case = e.as_ref().and_then(Error::case).map(|s| &s.case);
        assert_eq!(
            matches!(case, Some(Case::ErasableKey)),
            refused,
            "{rest}: {e:?}"
        );
        // As an older lake may hold it, it is taken again as it stands.
        o.put(f("upper", of), 2, None);
        let again = check_declaration(&o, &f("upper", of), false).err();
        assert!(again.is_none(), "{rest}: {again:?}");
    }
}

#[test]
fn only_a_refusal_that_asks_for_a_types_migration_is_passed_by() {
    let (ty, reasons) = ("t".into(), Vec::new());
    let reshapes = Error::invalid(Case::Reshapes { ty, reasons });
    assert!(unless_a_migration(reshapes).is_ok());
    assert!(unless_a_migration(Error::not_granted()).is_err());
    let value_type = || "v".into();
    for case in [
        Case::ValueTypeReshapes {
            value_type: value_type(),
        },
        Case::ValueTypeTightens {
            value_type: value_type(),
        },
    ] {
        assert!(unless_a_migration(Error::invalid(case)).is_err());
    }
}
