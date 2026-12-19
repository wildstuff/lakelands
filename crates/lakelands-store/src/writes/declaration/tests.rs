//! The set check against one probe judges as the probe of its own each
//! declaration had before (lakelands#2040): the same `Result`, its case,
//! places and the order of its problems.

use lakelands_api::ontology::{
    Cardinality, FieldDecl, FunctionInput, RelationDecl, StorageKind, TypeDecl,
};
use lakelands_api::write::{Declaration, DeclarationKind, FunctionDecl, Withdrawal};
use lakelands_conformance::fixture::{
    computed_by, object_set_on, trigger_on, value_type, write_verb,
};
use lakelands_core::links::link_types_of;

use super::*;

/// The set check as it was: each declaration judged against `ontology`
/// with every other declaration of the set put, a probe of its own.
fn one_probe_each(
    (ontology, held): (&Ontology, &Ontology),
    declarations: &[Declaration],
    bound: impl Fn(&Declaration) -> Result<()>,
) -> Result<()> {
    if declarations.is_empty() {
        return Err(Error::invalid(Case::SetEmpty));
    }
    let identities: Vec<String> = declarations
        .iter()
        .map(lakelands_core::engines::declaration_key)
        .collect();
    let own = types_withdrawn(declarations);
    let mut problems: Vec<(Place, Error)> = Vec::new();
    for (i, id) in identities.iter().enumerate() {
        if identities[..i].contains(id) {
            problems.push((
                declarations[i].place(),
                Error::invalid(Case::SetDeclaresTwice),
            ));
        }
    }
    for (i, d) in declarations.iter().enumerate() {
        let mut probe = ontology.clone();
        for (j, other) in declarations.iter().enumerate() {
            if identities[j] != identities[i] {
                let shown = |mut t: TypeDecl| {
                    let Some(h) = held.types.get(&t.name) else {
                        return Some(t);
                    };
                    let seen = &ontology.types.get(&t.name)?.decl;
                    let has = |d: &TypeDecl, f: &FieldDecl| d.has_field(&f.name);
                    t.fields.retain(|f| has(seen, f) || !has(&h.decl, f));
                    Some(t)
                };
                put_leaving(&mut probe, other, shown, &own);
            }
        }
        let checked = declare::check_declaration(&probe, d, false).and_then(|()| bound(d));
        if let Err(e) = checked {
            problems.push((d.place(), e));
        }
    }
    match problems.len() {
        0 => Ok(()),
        1 => {
            let (at, e) = problems.remove(0);
            Err(e.within(at))
        }
        count => {
            let problems = problems.into_iter().map(|(at, e)| e.within(at)).collect();
            Err(Error::invalid(Case::SetRefused { count, problems }))
        }
    }
}

/// The two judge `set` alike, against `(ontology, held)`, each
/// declaration then checked by `bound`; the judgement, for the case to
/// say what it expects of it.
fn alike_with(
    (ontology, held): (&Ontology, &Ontology),
    set: &[Declaration],
    bound: impl Fn(&Declaration) -> Result<()> + Copy,
) -> Result<()> {
    let one = judged_set((ontology, held), set, bound);
    let each = one_probe_each((ontology, held), set, bound);
    assert_eq!(format!("{one:?}"), format!("{each:?}"), "set {set:?}");
    one
}

fn alike(o: &Ontology, set: &[Declaration]) -> Result<()> {
    alike_with((o, o), set, |_| Ok(()))
}

fn ty(name: &str, fields: &[(&str, StorageKind)]) -> TypeDecl {
    let fields = fields.iter().map(|(f, k)| FieldDecl::of(*f, *k));
    TypeDecl {
        fields: fields.collect(),
        ..TypeDecl::named(name)
    }
}

fn text(name: &str, fields: &[&str]) -> Declaration {
    let fields: Vec<_> = fields.iter().map(|f| (*f, StorageKind::Text)).collect();
    Declaration::Type(ty(name, &fields))
}

/// `order`, whose `lines` to `item` carry a `qty` and `note` on each link.
fn order() -> TypeDecl {
    let lines = RelationDecl {
        cardinality: Cardinality::ManyToMany,
        fields: vec![
            FieldDecl::of("qty", StorageKind::Number),
            FieldDecl::of("note", StorageKind::Text),
        ],
        ..RelationDecl::to("lines", "item")
    };
    TypeDecl {
        relations: vec![lines],
        ..ty("order", &[("code", StorageKind::Text)])
    }
}

fn withdraw(kind: DeclarationKind, name: &str) -> Declaration {
    Declaration::Withdraw(Withdrawal {
        kind,
        name: name.into(),
    })
}

fn double() -> FunctionDecl {
    FunctionDecl {
        name: "double".into(),
        backing: "expr".into(),
        inputs: vec![FunctionInput::typed(FieldDecl::of(
            "n",
            StorageKind::Number,
        ))],
        expr: Some("n * 2".into()),
        config: serde_json::Value::Null,
        description: None,
        risk: Default::default(),
    }
}

/// A lake that holds `set`, each at version 1.
fn holding(set: &[Declaration]) -> Ontology {
    let mut o = Ontology::default().named();
    for d in set {
        if let Declaration::Type(t) = d {
            let links = link_types_of(t).into_iter().map(Declaration::Type);
            links.for_each(|l| o.put(l, 1, None));
        }
        o.put(d.clone(), 1, None);
    }
    o
}

fn fresh_set() -> Vec<Declaration> {
    vec![
        text("person", &["name", "email"]),
        Declaration::ValueType(value_type("money", StorageKind::Number)),
        Declaration::Type(ty(
            "invoice",
            &[("total", StorageKind::Number), ("state", StorageKind::Text)],
        )),
        write_verb("settle", "invoice", "state", "'paid'"),
        text("note", &["body"]),
    ]
}

#[test]
fn a_fresh_lake_and_the_same_set_in_force_are_judged_alike() {
    let set = fresh_set();
    assert!(alike(&Ontology::default().named(), &set).is_ok());
    assert!(
        alike(&holding(&set), &set).is_ok(),
        "the set again, in force"
    );
    // A new field may not begin with an underscore, one the type holds may.
    let mut grown = set.clone();
    grown.push(text("fresh", &["_kept"]));
    assert!(alike(&holding(&set), &grown).is_err(), "a new type is new");
    grown[0] = text("person", &["name", "email", "_more"]);
    assert!(alike(&holding(&set), &grown).is_err());
}

#[test]
fn a_changed_declaration_that_needs_a_migration_is_judged_alike() {
    let o = holding(&fresh_set());
    let changed = text("invoice", &["total", "state"]);
    let set = [
        text("person", &["name", "email"]),
        changed,
        text("extra", &["x"]),
    ];
    assert!(
        alike(&o, &set).is_err(),
        "a field changing kind needs a migration"
    );
    let dropped = [text("person", &["name"]), text("extra", &["x"])];
    let _ = alike(&o, &dropped);
}

#[test]
fn an_identity_declared_twice_is_judged_alike() {
    let set = [text("a", &["x"]), text("b", &["y"]), text("a", &["z"])];
    let e = alike(&Ontology::default().named(), &set).unwrap_err();
    assert!(format!("{e:?}").contains("SetDeclaresTwice"), "{e:?}");
}

#[test]
fn link_types_brought_and_declared_are_judged_alike() {
    let (order, item) = (order(), text("item", &["sku"]));
    let links: Vec<_> = link_types_of(&order)
        .into_iter()
        .map(Declaration::Type)
        .collect();
    assert!(!links.is_empty(), "the relation is carried by links");
    let brought = [Declaration::Type(order.clone()), item.clone()];
    let declared: Vec<_> = brought.iter().cloned().chain(links.clone()).collect();
    let fresh = Ontology::default().named();
    for set in [&brought[..], &declared[..]] {
        let _ = alike(&fresh, set);
        let _ = alike(&holding(&brought), set);
    }
    let held = holding(&brought);
    let _ = alike(
        &held,
        &[Declaration::Type(order.clone()), text("other", &["o"])],
    );
    let _ = alike(&held, &[item, links[0].clone()]);
    // A verb on the link type sees it as the set's last word on it.
    let mut wider = link_types_of(&order).remove(0);
    wider.fields.push(FieldDecl::of("extra", StorageKind::Text));
    let on = wider.name.as_str().to_owned();
    let verb = write_verb("mark", &on, "extra", "'x'");
    for d in [&fresh, &held] {
        let set = [
            Declaration::Type(order.clone()),
            verb.clone(),
            Declaration::Type(wider.clone()),
        ];
        let _ = alike(d, &set);
        let set = [
            Declaration::Type(wider.clone()),
            Declaration::Type(order.clone()),
            verb.clone(),
        ];
        let _ = alike(d, &set);
    }
}

#[test]
fn the_withdrawal_of_a_type_with_link_types_is_judged_alike() {
    let (order, item) = (order(), text("item", &["sku"]));
    let o = holding(&[Declaration::Type(order.clone()), item.clone()]);
    let link = link_types_of(&order).remove(0);
    let gone = withdraw(DeclarationKind::Type, "order");
    let _ = alike(&o, std::slice::from_ref(&gone));
    let _ = alike(&o, &[gone.clone(), item, text("other", &["o"])]);
    let _ = alike(&o, &[gone.clone(), Declaration::Type(link.clone())]);
    let _ = alike(
        &o,
        &[gone, withdraw(DeclarationKind::Type, link.name.as_str())],
    );
}

#[test]
fn a_function_and_the_types_computed_from_it_are_judged_alike() {
    let total = computed_by("total", StorageKind::Number, "double", &["n"]);
    let sheet = Declaration::Type(TypeDecl {
        fields: vec![FieldDecl::of("n", StorageKind::Number), total],
        ..TypeDecl::named("sheet")
    });
    let set = [
        sheet.clone(),
        Declaration::Function(double()),
        text("other", &["o"]),
    ];
    assert!(alike(&Ontology::default().named(), &set).is_ok());
    let o = holding(&[Declaration::Function(double())]);
    assert!(alike(&o, &[sheet.clone(), text("other", &["o"])]).is_ok());
    let _ = alike(&holding(&set), &set);
    let gone = withdraw(DeclarationKind::Function, "double");
    let _ = alike(&holding(&set), &[gone.clone(), text("third", &["t"])]);
    // A type re-put at the end of the shared probe outlives its function.
    let verb = write_verb("bump", "sheet", "total", "1");
    for o in [holding(&set), holding(&[Declaration::Function(double())])] {
        let _ = alike(&o, &[sheet.clone(), verb.clone(), gone.clone()]);
        let _ = alike(&o, &[gone.clone(), sheet.clone(), verb.clone()]);
        let _ = alike(&o, &[sheet.clone(), gone.clone(), verb.clone()]);
    }
}

#[test]
fn a_set_with_several_problems_is_refused_alike() {
    let set = [
        text("a", &["_hidden"]),
        text("b", &["y"]),
        text("a", &["x"]),
        write_verb("settle", "missing", "state", "'paid'"),
        text("c", &["z"]),
        text("solo", &["_new"]),
    ];
    let e = alike(&Ontology::default().named(), &set).unwrap_err();
    assert!(format!("{e:?}").contains("SetRefused"), "{e:?}");
    let no_c = |d: &Declaration| match d {
        Declaration::Type(t) if t.name.as_str() == "c" => Err(Error::invalid(Case::SetEmpty)),
        _ => Ok(()),
    };
    let o = Ontology::default().named();
    assert!(
        alike_with((&o, &o), &set, no_c).is_err(),
        "the bound check counts too"
    );
}

#[test]
fn an_author_shown_some_fields_of_a_held_link_type_is_judged_alike() {
    let (order, item) = (order(), text("item", &["sku"]));
    let held = holding(&[Declaration::Type(order.clone()), item.clone()]);
    let mut link = link_types_of(&order).remove(0);
    let before = link.fields.len();
    link.fields.retain(|f| f.name.as_str() != "note");
    assert!(link.fields.len() < before, "the author is not shown `note`");
    let mut author = held.clone();
    author.put(Declaration::Type(link), 1, None);
    let none = |_: &Declaration| Ok(());
    for set in [
        vec![Declaration::Type(order.clone()), item.clone()],
        vec![Declaration::Type(order.clone()), text("other", &["o"])],
        vec![item, withdraw(DeclarationKind::Type, "order")],
    ] {
        let _ = alike_with((&author, &held), &set, none);
    }
}

#[test]
fn a_type_in_force_whose_held_link_type_is_wider_is_judged_alike() {
    // The lake holds `order`'s link type declared wider than `order`
    // brings it. `order` declared again as held is in force, yet the set's
    // lake puts its link type back as brought, so that lake does not hold
    // it as the lake does: judged there, the narrowing would go untold.
    let (order, item) = (order(), text("item", &["sku"]));
    let mut held = holding(&[Declaration::Type(order.clone()), item.clone()]);
    let mut wider = link_types_of(&order).remove(0);
    wider.fields.push(FieldDecl::of("extra", StorageKind::Text));
    held.put(Declaration::Type(wider.clone()), 2, None);
    let set = [Declaration::Type(order.clone()), text("other", &["o"])];
    let e = alike(&held, &set).unwrap_err();
    assert!(format!("{e:?}").contains("ReshapesLinks"), "{e:?}");
    // And as an author not shown `note` of it reads it, `shown` brings the
    // link type with fewer fields than either lake holds.
    let mut seen = wider;
    seen.fields.retain(|f| f.name.as_str() != "note");
    let mut author = held.clone();
    author.put(Declaration::Type(seen), 2, None);
    let none = |_: &Declaration| Ok(());
    assert!(alike_with((&author, &held), &set, none).is_err());
}

#[test]
fn a_set_the_lake_holds_wholly_as_put_is_judged_alike() {
    // Every declaration held as putting it would leave it: judged against
    // the lake itself, the verdict, refusal and message alike, is the one a
    // probe of its own gives each.
    let mut set = fresh_set();
    set.extend([Declaration::Type(order()), text("item", &["sku"])]);
    set.push(object_set_on("open", "invoice", "total > 1"));
    let held = holding(&set);
    assert!(alike(&held, &set).is_ok());
    // Refused by its bound, as server configuration may since have changed.
    let bound = |d: &Declaration| match d.named().1 {
        "note" => Err(Error::invalid(Case::SetEmpty)),
        _ => Ok(()),
    };
    assert!(alike_with((&held, &held), &set, bound).is_err());
    // Refused by a check the lake was never put through.
    let mut stale = ty("stale", &[("v", StorageKind::Number)]);
    stale.fields[0].ty.value_type = Some("gone".into());
    let mut refused = set.clone();
    refused.push(Declaration::Type(stale));
    let e = alike(&holding(&refused), &refused).unwrap_err();
    assert!(format!("{e:?}").contains("gone"), "{e:?}");
    // Declared twice, held or not.
    let mut twice = set.clone();
    twice.push(set[0].clone());
    assert!(alike(&held, &twice).is_err());
}

#[test]
fn object_sets_and_triggers_are_judged_alike() {
    let invoice = Declaration::Type(ty(
        "invoice",
        &[("total", StorageKind::Number), ("state", StorageKind::Text)],
    ));
    let open = object_set_on("open", "invoice", "total > 1");
    let paid = trigger_on("paid", "invoice", Some("state = 'paid'"));
    let set = vec![
        invoice.clone(),
        open.clone(),
        paid.clone(),
        text("n", &["b"]),
    ];
    let fresh = Ontology::default().named();
    let r = alike(&fresh, &set);
    assert!(r.is_ok(), "a fresh lake: {r:?}");
    assert!(
        alike(&holding(&set), &set).is_ok(),
        "the set again, in force"
    );
    // Changed against the lake that holds them, or on a type the set
    // changes, takes out or never declares.
    let held = holding(&set);
    let narrower = Declaration::Type(ty("invoice", &[("state", StorageKind::Text)]));
    let gone = withdraw(DeclarationKind::Type, "invoice");
    for (i, d) in [
        object_set_on("open", "invoice", "missing > 1"),
        object_set_on("open", "nowhere", "total > 1"),
        trigger_on("paid", "invoice", Some("missing = 1")),
        trigger_on("paid", "nowhere", None),
        narrower.clone(),
        gone,
    ]
    .into_iter()
    .enumerate()
    {
        let mut changed = set.clone();
        match i {
            0 | 1 => changed[1] = d,
            2 | 3 => changed[2] = d,
            _ => changed[0] = d,
        }
        for o in [&fresh, &held] {
            let _ = alike(o, &changed);
        }
    }
    // Declared twice, or alone against a lake without their type.
    let twice = [open.clone(), paid.clone(), open.clone()];
    let e = alike(&held, &twice).unwrap_err();
    assert!(format!("{e:?}").contains("SetDeclaresTwice"), "{e:?}");
    let _ = alike(&fresh, &[open, paid]);
}

#[test]
fn an_empty_set_is_refused_alike() {
    let o = Ontology::default().named();
    assert!(alike(&o, &[]).is_err());
}

/// A principal who reads the lake but the type `memo` and the field `note.y`.
fn shown_most() -> lakelands_api::principal::Principal {
    use lakelands_api::principal::{Access, Principal, TypeGrants};
    let mut who = Principal::store(&"lake".into());
    who.grants.default = Access::Read;
    who.grants.types.insert(
        "memo".into(),
        TypeGrants {
            default: Some(Access::None),
            ..Default::default()
        },
    );
    who.grants.types.insert(
        "note".into(),
        TypeGrants {
            fields: [("y".into(), Access::None)].into(),
            ..Default::default()
        },
    );
    who
}

// The carry of a verdict (lakelands#2069) is granted only when the second
// step leaves the set as the first pass judged it; each of these is a
// change it must see, and a set it leaves be.

#[test]
fn an_initial_in_another_form_is_a_change_the_verdict_is_not_carried_over() {
    let mut vt = value_type("money", StorageKind::Decimal);
    vt.scale = Some(2);
    let mut o = Ontology::default().named();
    o.put(Declaration::ValueType(vt), 0, None);
    let field = |initial: &str| {
        let mut f = FieldDecl::of("fee", StorageKind::Decimal);
        f.ty.value_type = Some("money".into());
        f.initial = Some(serde_json::json!(initial));
        f
    };
    let mut t = TypeDecl {
        fields: vec![field("1.5")],
        ..TypeDecl::named("order")
    };
    assert!(initials(&o, &mut t), "1.5 is kept as 1.50");
    assert!(!initials(&o, &mut t), "1.50 is kept as it is");
    let mut none = ty("order", &[("fee", StorageKind::Text)]);
    assert!(!initials(&o, &mut none), "no initial, no change");
}

#[test]
fn a_view_that_puts_back_what_its_author_is_not_shown_changes_the_set() {
    use lakelands_api::principal::Principal;
    let held = ty(
        "note",
        &[("x", StorageKind::Text), ("y", StorageKind::Text)],
    );
    let mut o = Ontology::default().named();
    o.put(Declaration::Type(held.clone()), 0, None);
    let who = shown_most();
    let sees = Sight::held(&who, &o);
    let mut sent = ty("note", &[("x", StorageKind::Text)]);
    assert_eq!(as_author(&sees, &held, &mut sent, &[]).ok(), Some(true));
    assert_eq!(
        sent.fields.len(),
        2,
        "the field it is not shown is put back"
    );
    // One shown the whole type is left as it sent it.
    let all = Principal::store(&"lake".into());
    let sees = Sight::held(&all, &o);
    let mut sent = held.clone();
    assert_eq!(as_author(&sees, &held, &mut sent, &[]).ok(), Some(false));
    assert_eq!(sent, held);
}

#[test]
fn a_withdrawal_its_author_is_not_listed_for_is_a_lake_that_is_not_the_one_held() {
    let mut o = Ontology::default().named();
    o.put(text("note", &["x"]), 0, None);
    o.put(text("memo", &["x"]), 0, None);
    let who = shown_most();
    let sees = Sight::held(&who, &o);
    let unlisted = [withdraw(DeclarationKind::Type, "memo")];
    assert!(matches!(
        unlisted_withdrawn(&o, &sees, &unlisted),
        std::borrow::Cow::Owned(_)
    ));
    let listed = [withdraw(DeclarationKind::Type, "note")];
    assert!(matches!(
        unlisted_withdrawn(&o, &sees, &listed),
        std::borrow::Cow::Borrowed(_)
    ));
}

/// The skip at its call site: `check_bundle` judges the set again unless
/// the first pass judged it whole, and the set it refuses is refused only
/// the first way (an empty set is one `check_set` alone refuses).
#[test]
fn the_bundle_is_judged_again_unless_the_first_pass_judged_it_whole() {
    use lakelands_api::engine::OpenMode;
    use lakelands_api::seam::Seams;
    use lakelands_api::{Location, principal::Principal, principal::WriteContext};
    use lakelands_engine_mem::MemoryOpener;

    let seams = Seams {
        engines: vec![std::sync::Arc::new(MemoryOpener::new())],
        ..Seams::default()
    };
    let mut lake = crate::lake::Lake::open(&Location::memory("bundle"), seams, OpenMode::Create)
        .expect("the lake opens");
    let turn = lake.turn();
    let who = Principal::store(&"lake".into());
    let call = Call {
        lake: &turn,
        who: &who,
        context: WriteContext::default(),
        followed: None,
        shown: None,
    };
    let o = Ontology::default().named();
    let refused = call.check_bundle(&o, &[], Judged::Not);
    assert!(
        matches!(&refused, Err(e) if e.to_string().contains(&Error::invalid(Case::SetEmpty).to_string())),
        "a set not judged whole is judged by `check_set`: {refused:?}"
    );
    let carried = call.check_bundle(&o, &[], Judged::Whole);
    assert!(
        carried.is_ok(),
        "a set judged whole is not judged by `check_set` again: {carried:?}"
    );
}

/// A type is held as put only when the lake holds its completed form and
/// gives back its lists as declared: a list written out that the lake
/// completed is not the declaration in force, nor is a field more.
#[test]
fn a_type_is_held_as_put_only_as_it_was_declared() {
    let t: TypeDecl = serde_json::from_value(serde_json::json!({"name": "t", "fields": [
        {"name": "a", "type": {"kind": "text"}}, {"name": "b", "type": {"kind": "text"}},
        {"name": "x", "type": {"kind": "text"}, "derived": "sum(b)"}]}))
    .unwrap();
    let mut o = Ontology::default();
    o.put(Declaration::Type(t.clone()), 0, None);
    assert!(o.holds_as_put(&t));
    let mut listed = t.clone();
    o.complete(&mut listed);
    assert_ne!(listed, t, "the lake completes the derived field's reads");
    assert!(!o.holds_as_put(&listed));
    let mut more = t.clone();
    more.fields.push(more.fields[0].clone());
    more.fields[3].name = "c".into();
    assert!(!o.holds_as_put(&more));
    let mut other = t;
    other.name = "u".into();
    assert!(!o.holds_as_put(&other));
}

/// A group whose first record, in key order, its author is not shown is
/// counted and gives no pair, though its later records are shown; a group
/// whose later record is not shown gives the pairs of the first with the
/// records shown. An author holds no `only` when it declares, so the
/// walk is read here, as a plan that tells walks it.
#[test]
fn a_group_whose_first_record_is_not_shown_names_no_pair_with_it() {
    use lakelands_api::principal::{Access, Principal, TypeGrants};
    let to: TypeDecl = serde_json::from_value(serde_json::json!({"name": "acct", "key": ["no"],
        "fields": [{"name": "no", "type": {"kind": "text"}},
            {"name": "code", "type": {"kind": "text"}},
            {"name": "region", "type": {"kind": "text"}}],
        "unique": [{"name": "by_code", "fields": ["code"]}]}))
    .unwrap();
    let was = TypeDecl {
        unique: vec![],
        ..to.clone()
    };
    let mut who = Principal::store(&"lake".into());
    who.grants.default = Access::Read;
    who.grants.types.insert(
        "acct".into(),
        TypeGrants {
            only: [("region".into(), serde_json::json!("mine"))].into(),
            ..Default::default()
        },
    );
    let mut o = Ontology::default().named();
    o.put(Declaration::Type(was.clone()), 0, None);
    let sees = Sight::held(&who, &o);
    let mut shared = Shared::new(&was, &to, &[], &sees);
    assert!(shared.walks());
    let rows = [
        ("a", "x", "other"),
        ("b", "x", "mine"),
        ("c", "x", "mine"),
        ("d", "y", "mine"),
        ("e", "y", "other"),
        ("f", "y", "mine"),
    ];
    for (key, code, region) in rows {
        let mut r = StoredRecord::ended("acct".into(), key.into(), Position(1));
        r.retired = false;
        r.fields = [
            ("no".into(), serde_json::json!(key)),
            ("code".into(), serde_json::json!(code)),
            ("region".into(), serde_json::json!(region)),
        ]
        .into();
        shared.note(&r);
    }
    let e = shared.refused().unwrap_err();
    let Some(said) = e.case() else {
        unreachable!("a case: {e:?}")
    };
    let Case::UniqueLeftBroken {
        records,
        pairs,
        unshown,
        ..
    } = &said.case
    else {
        unreachable!("unique_left_broken: {said:?}")
    };
    assert_eq!((records, unshown), (&6, &true));
    let keys: Vec<_> = pairs
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(
        keys,
        [("d", "f")],
        "the group of `a` names none, `d` only `f`"
    );
}
