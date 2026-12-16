use lakelands_api::ConstraintName;
use lakelands_api::error::Case;
use lakelands_api::ontology::{
    Authority, ConstraintDecl, FieldDecl, StorageKind, TypeDecl, UniqueDecl,
};
use lakelands_api::write::{BorrowDecl, BorrowedKeyField, Declaration};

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

/// A type with a field of each kind a uniqueness tells apart, and `unique`.
fn uniquely(unique: &[(&str, &[&str])]) -> TypeDecl {
    let of = |n: &str, kind| FieldDecl::of(n, kind);
    let mut computed = of("twice", StorageKind::Text);
    computed.derived = Some("concat(a, a)".into());
    computed.authority = Authority::Derived;
    TypeDecl {
        fields: vec![
            of("a", StorageKind::Text),
            of("n", StorageKind::Number),
            of("flag", StorageKind::Boolean),
            of("day", StorageKind::Date),
            of("at", StorageKind::DateTime),
            of("list", StorageKind::Json),
            computed,
        ],
        unique: unique
            .iter()
            .map(|(name, fields)| UniqueDecl {
                name: (*name).into(),
                fields: fields.iter().map(|f| (*f).into()).collect(),
            })
            .collect(),
        ..TypeDecl::named("t")
    }
}

/// A constraint named `name` over the number field.
fn over_n(name: &str) -> ConstraintDecl {
    let c = serde_json::json!({"name": name, "holds": "n > 0"});
    serde_json::from_value(c).expect("a constraint")
}

/// The case the declaration of `t` is refused with, if it is.
fn refused(o: &Ontology, t: TypeDecl) -> Option<Case> {
    let e = check_declaration(o, &Declaration::Type(t), false).err()?;
    let said = e.case().unwrap_or_else(|| panic!("no case: {e}"));
    Some(said.case.clone())
}

fn refused_unique(unique: &[(&str, &[&str])]) -> Option<Case> {
    refused(&Ontology::default(), uniquely(unique))
}

#[test]
fn a_uniqueness_an_index_narrows_is_taken() {
    let taken = refused_unique(&[("by_a", &["a", "flag", "day"]), ("by_n", &["n", "at"])]);
    assert_eq!(taken, None);
}

#[test]
fn a_uniqueness_of_no_field_is_refused() {
    let unique = "u".into();
    assert_eq!(
        refused_unique(&[("u", &[])]),
        Some(Case::UniqueNoField { unique })
    );
}

#[test]
fn a_uniqueness_that_names_a_field_twice_is_refused() {
    let (unique, field) = ("u".into(), "a".into());
    assert_eq!(
        refused_unique(&[("u", &["a", "a"])]),
        Some(Case::UniqueFieldTwice { unique, field })
    );
}

#[test]
fn a_uniqueness_of_an_undeclared_field_is_refused() {
    let (unique, field) = ("u".into(), "gone".into());
    assert_eq!(
        refused_unique(&[("u", &["a", "gone"])]),
        Some(Case::UniqueFieldUndeclared { unique, field })
    );
}

#[test]
fn a_uniqueness_of_a_derived_field_is_refused() {
    let (unique, field) = ("u".into(), "twice".into());
    assert_eq!(
        refused_unique(&[("u", &["twice"])]),
        Some(Case::UniqueFieldNotStored { unique, field })
    );
}

#[test]
fn a_uniqueness_of_a_kind_that_makes_no_key_part_is_refused() {
    let (unique, field) = ("u".into(), "list".into());
    let kind = StorageKind::Json;
    assert_eq!(
        refused_unique(&[("u", &["a", "list"])]),
        Some(Case::UniqueFieldKind {
            unique,
            field,
            kind
        })
    );
}

#[test]
fn a_uniqueness_of_booleans_and_times_alone_is_refused() {
    let unique = "u".into();
    assert_eq!(
        refused_unique(&[("u", &["flag", "day", "at"])]),
        Some(Case::UniqueUnindexed { unique })
    );
}

#[test]
fn a_uniqueness_named_like_another_or_like_a_constraint_is_refused() {
    let unique = ConstraintName::from("u");
    assert_eq!(
        refused_unique(&[("u", &["a"]), ("u", &["n"])]),
        Some(Case::UniqueNameTaken {
            unique: unique.clone()
        })
    );
    let mut t = uniquely(&[("u", &["a"])]);
    t.constraints = vec![over_n("u")];
    assert_eq!(
        refused(&Ontology::default(), t),
        Some(Case::UniqueNameTaken { unique })
    );
}

#[test]
fn a_uniqueness_of_a_reference_to_a_borrowed_type_is_refused() {
    let mut o = Ontology::default();
    let lent = BorrowDecl {
        name: "far".into(),
        lender: "other".into(),
        key: vec![BorrowedKeyField {
            name: "id".into(),
            kind: StorageKind::Text,
        }],
    };
    o.put(Declaration::Borrow(lent), 1, None);
    let mut t = uniquely(&[("u", &["a", "there"])]);
    let mut there = FieldDecl::of("there", StorageKind::Reference);
    there.ty.target = Some("far".into());
    t.fields.push(there);
    let (field, ty) = ("there".into(), "far".into());
    assert_eq!(refused(&o, t), Some(Case::BorrowedReference { field, ty }));
}

#[test]
fn a_uniqueness_of_a_function_s_field_is_refused() {
    let function = serde_json::json!({"declare": "function", "name": "same",
        "backing": "expr", "expr": "a", "inputs": [{"name": "a", "type": {"kind": "text"}}]});
    let mut o = Ontology::default();
    o.put(
        serde_json::from_value(function).expect("a function"),
        1,
        None,
    );
    let mut t = uniquely(&[("u", &["same"])]);
    let same = serde_json::json!({"name": "same", "type": {"kind": "text"},
        "authority": "derived", "function": "same", "depends_on": ["a"]});
    t.fields
        .push(serde_json::from_value(same).expect("a field"));
    let (unique, field) = ("u".into(), "same".into());
    assert_eq!(
        refused(&o, t),
        Some(Case::UniqueFieldNotStored { unique, field })
    );
}

#[test]
fn a_view_declares_no_uniqueness() {
    let mut o = Ontology::default();
    o.put(Declaration::Type(uniquely(&[])), 1, None);
    let view = serde_json::json!({"name": "by_a", "key": ["a"],
        "fields": [{"name": "a", "type": {"kind": "text"}}],
        "view": {"source": "t", "group_by": ["a"],
                 "measures": []},
        "unique": [{"name": "u", "fields": ["a"]}]});
    let (unique, field) = ("u".into(), "a".into());
    assert_eq!(
        refused(&o, serde_json::from_value(view).expect("a type")),
        Some(Case::UniqueFieldNotStored { unique, field })
    );
}
