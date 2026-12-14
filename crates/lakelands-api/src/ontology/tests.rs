use super::*;
use serde_json::json;

fn ty(name: &str, fields: serde_json::Value) -> TypeDecl {
    serde_json::from_value(json!({ "name": name, "fields": fields })).unwrap()
}

fn lake() -> Vec<TypeDecl> {
    let reference = |name: &str, to: &str| json!({ "name": name, "type": { "kind": "reference", "target": to } });
    let text = |name: &str| json!({ "name": name, "type": { "kind": "text" } });
    let mut invoice = ty(
        "invoice",
        json!([
            text("number"),
            reference("customer", "customer"),
            text("note")
        ]),
    );
    invoice.relations = serde_json::from_value(json!([
        { "name": "with", "target": "customer" },
        { "name": "by", "target": "customer", "via": "customer" }
    ]))
    .unwrap();
    let link = json!([
        reference("from", "invoice"),
        reference("to", "customer"),
        text("note")
    ]);
    vec![
        invoice,
        ty("sys.link.invoice.with", link),
        ty(
            "customer",
            json!([
                text("name"),
                reference("term", "term"),
                reference("lost", "gone")
            ]),
        ),
        ty("term", json!([text("days")])),
    ]
}

/// The path's fields as `type.field`, in the order it reads them.
fn read(path: &str) -> Vec<String> {
    let types = lake();
    let by_name = |n: &TypeName| types.iter().find(|t| &t.name == n);
    let path: Vec<FieldName> = path.split('.').map(FieldName::from).collect();
    let steps = types[0].stepped(&path, &by_name);
    steps
        .iter()
        .map(|(t, f)| format!("{}.{}", t.name, f.name))
        .collect()
}

#[test]
fn a_path_steps_through_each_reference_to_the_field_it_names() {
    assert_eq!(read("note"), ["invoice.note"]);
    assert_eq!(read("customer"), ["invoice.customer"]);
    assert_eq!(read("customer.name"), ["invoice.customer", "customer.name"]);
    let two = ["invoice.customer", "customer.term", "term.days"];
    assert_eq!(read("customer.term.days"), two);
}

#[test]
fn a_path_stops_where_there_is_no_record_to_step_to() {
    // Past a field that is not a reference, what is left digs into its value.
    assert_eq!(read("note.lines.first"), ["invoice.note"]);
    // A field the type does not have reads nothing, here or further on.
    assert_eq!(read("total"), Vec::<String>::new());
    assert_eq!(read("customer.total"), ["invoice.customer"]);
    // A reference to a type the lake does not hold steps nowhere.
    assert_eq!(
        read("customer.lost.name"),
        ["invoice.customer", "customer.lost"]
    );
}

#[test]
fn a_path_steps_from_a_relation_carried_by_links_to_its_link() {
    let (from, note) = ("sys.link.invoice.with.from", "sys.link.invoice.with.note");
    assert_eq!(read("with.note"), [from, note]);
    let far = [from, "sys.link.invoice.with.to", "customer.name"];
    assert_eq!(read("with.to.name"), far);
    // Its name alone, and a relation carried by a field, step nowhere.
    assert_eq!(read("with"), Vec::<String>::new());
    assert_eq!(read("by.name"), Vec::<String>::new());
}

/// `Authority::ALL` holds every authority in its place: a new one stops
/// this compiling until it is placed, since the type is `#[non_exhaustive]`
/// only outside this crate.
#[test]
fn every_authority_is_listed() {
    let place = |a: Authority| match a {
        Authority::Authored => 0,
        Authority::Source => 1,
        Authority::Shared => 2,
        Authority::Derived => 3,
        Authority::Verb => 4,
        Authority::Writer => 5,
    };
    let places: Vec<usize> = Authority::ALL.into_iter().map(place).collect();
    assert_eq!(places, (0..6).collect::<Vec<_>>());
}

#[test]
fn a_constraint_reads_its_record_alone_as_declare_judges_it() {
    let text = |name: &str| json!({ "name": name, "type": { "kind": "text" } });
    let number = |name: &str| json!({ "name": name, "type": { "kind": "number" } });
    let mut t = ty(
        "t",
        json!([
            text("no"),
            number("n"),
            {"name": "late", "type": {"kind": "boolean"}, "authority": "derived",
             "derived": "n > 1", "depends_on": ["n"], "computed_at": "read"},
            {"name": "v", "type": {"kind": "vector", "dimensions": 2},
             "embed": {"from": ["no"], "model": "m"}},
            {"name": "scored", "type": {"kind": "number"}, "authority": "derived",
             "function": "score"},
            {"name": "doubled", "type": {"kind": "number"}, "authority": "derived",
             "function": "double"}
        ]),
    );
    t.relations = serde_json::from_value(json!([{ "name": "next", "target": "t" }])).unwrap();
    let functions: Vec<crate::write::FunctionDecl> = serde_json::from_value(json!([
        {"name": "score", "backing": "http"},
        {"name": "double", "backing": "expr", "expr": "n * 2"}
    ]))
    .unwrap();
    let function = |n: &str| functions.iter().find(|f| f.name == n);
    let reach = |holds: &str| {
        let c = ConstraintDecl {
            name: "c".into(),
            holds: holds.into(),
            description: None,
            at_ingest: AtIngest::Refuse,
            over: None,
            each: None,
        };
        t.constraint_reach(&c, |n| (n == &t.name).then_some(&t), function)
            .map(|_| ())
    };
    let beyond = |holds: &str| match reach(holds) {
        Err(Case::ConstraintReadsBeyond { reads, .. }) => Some(*reads),
        _ => None,
    };
    let field = |name: &str| FieldName::from(name);
    for (holds, reads) in [
        ("next.n > 1", Beyond::Path),
        ("in_set('s')", Beyond::InSet),
        ("setting('cap') = 'x'", Beyond::Setting),
        ("exists(next)", Beyond::Exists),
        (
            "late",
            Beyond::ComputedAtRead {
                field: field("late"),
            },
        ),
        ("v is null", Beyond::ComputedOutside { field: field("v") }),
        (
            "scored > 0",
            Beyond::ComputedOutside {
                field: field("scored"),
            },
        ),
        // The first that holds, in declare's order.
        ("next.n > 1 and in_set('s')", Beyond::Path),
        ("in_set('s') and setting('cap') = 'x'", Beyond::InSet),
        ("setting('cap') = 'x' and now() > now()", Beyond::Setting),
        ("now() > now() and exists(next)", Beyond::Exists),
        ("exists(next) and late", Beyond::Exists),
        (
            "late and nope",
            Beyond::ComputedAtRead {
                field: field("late"),
            },
        ),
    ] {
        assert_eq!(beyond(holds), Some(reads), "{holds}");
    }
    for holds in [
        "n > 0",
        "doubled > 0",
        "known_at(n) > seen_at(n)",
        "changed(n) or previous(n) < n",
        "n <= now() + 1d",
        "today() - 2d < n + 1d",
    ] {
        assert_eq!(reach(holds), Ok(()), "{holds}");
    }
    for holds in [
        "now() > now()",
        "today() = today()",
        "n > 0 or now() > '2027-01-01'",
        "today() > n - n + '2027-01-01'",
        "known_at(n) <= now() + 1d",
        "now() > now() - 1d",
    ] {
        let told = matches!(reach(holds), Err(Case::ClockNotCompared { .. }));
        assert!(told, "{holds}");
    }
    assert!(
        matches!(reach("nope > 0"), Err(Case::UnknownField { ty, field })
            if ty.as_str() == "t" && field.as_str() == "nope")
    );
    assert!(matches!(reach("n >"), Err(Case::NotParsed { .. })));
    // Checked in a guard's place before what it reads is asked.
    assert!(matches!(
        reach("count(n) > now()"),
        Err(Case::AggregateHere { .. })
    ));
    assert!(matches!(
        reach("param('p') = 1"),
        Err(Case::ParamOutsideView)
    ));
}

#[test]
fn a_verb_without_preconditions_reads_and_writes_as_before() {
    let verb = json!({"name": "pay", "on": "invoice", "risk": "low", "effect": "write",
        "payload": [], "requires": "status = 'open'", "set": [{"field": "paid", "value": "1"}]});
    let v: VerbDecl = serde_json::from_value(verb.clone()).unwrap();
    assert!(v.preconditions.is_empty());
    let back = serde_json::to_value(&v).unwrap();
    assert!(back.get("preconditions").is_none(), "{back}");
    let mut named = verb;
    named["preconditions"] = json!([{"name": "open", "holds": "status = 'open'"}]);
    let v: VerbDecl = serde_json::from_value(named).unwrap();
    assert_eq!(v.conditions().count(), 2);
    assert_eq!(
        serde_json::to_value(&v).unwrap()["preconditions"][0]["name"],
        "open"
    );
}

#[test]
fn a_stamp_is_written_only_where_declared_and_kept_with_the_shape() {
    let field = json!({"name": "composed_by", "type": {"kind": "text"}});
    let plain: FieldDecl = serde_json::from_value(field.clone()).unwrap();
    assert!(!plain.stamp);
    let back = serde_json::to_value(&plain).unwrap();
    assert!(back.get("stamp").is_none(), "{back}");
    let mut stamped = field;
    stamped["stamp"] = json!(true);
    let mut f: FieldDecl = serde_json::from_value(stamped).unwrap();
    assert_eq!(serde_json::to_value(&f).unwrap()["stamp"], true);
    f.shape_alone();
    assert!(f.stamp, "a reader who may not read the field still sees it");
    assert!(!FieldDecl::UNREAD.contains(&"stamp"));
}

#[test]
fn a_state_move_is_written_only_where_declared_and_kept_with_the_shape() {
    let field = json!({"name": "status", "type": {"kind": "text"}});
    let plain: FieldDecl = serde_json::from_value(field.clone()).unwrap();
    assert!(!plain.state_move);
    let back = serde_json::to_value(&plain).unwrap();
    assert!(back.get("state_move").is_none(), "{back}");
    let mut moved = field;
    moved["state_move"] = json!(true);
    let mut f: FieldDecl = serde_json::from_value(moved).unwrap();
    assert_eq!(serde_json::to_value(&f).unwrap()["state_move"], true);
    f.shape_alone();
    assert!(
        f.state_move,
        "a reader who may not read the field still sees the move"
    );
    assert!(!FieldDecl::UNREAD.contains(&"state_move"));
}

#[test]
fn a_set_rule_is_declared_over_a_reference_and_reads_only_what_a_set_can_judge() {
    let entry = ty(
        "entry",
        json!([
            {"name": "total", "type": {"kind": "number"}},
            {"name": "late", "type": {"kind": "number"}, "authority": "derived",
             "derived": "total", "depends_on": ["total"], "computed_at": "read"},
            {"name": "up", "type": {"kind": "reference", "target": "entry"}},
            {"name": "v", "type": {"kind": "vector", "dimensions": 2}, "embed": {"from": ["total"], "model": "m"}},
            {"name": "fx", "type": {"kind": "number"}, "authority": "derived", "function": "fx"}
        ]),
    );
    let line = ty(
        "line",
        json!([
            {"name": "amount", "type": {"kind": "number"}},
            {"name": "entry", "type": {"kind": "reference", "target": "entry"}},
            {"name": "memo", "type": {"kind": "text"}}
        ]),
    );
    let fx = serde_json::from_value(json!({"name": "fx", "backing": "http"})).unwrap();
    let rule = |over: &str, holds: &str, parent: Option<&TypeDecl>| {
        let c = ConstraintDecl {
            name: "c".into(),
            holds: holds.into(),
            description: None,
            at_ingest: AtIngest::Refuse,
            over: Some(over.into()),
            each: None,
        };
        line.set_rule_reach(&c, &over.into(), parent, |n| (n == "fx").then_some(&fx))
            .map(|_| ())
    };
    let beyond =
        |over: &str, holds: &str, parent: Option<&TypeDecl>| match rule(over, holds, parent) {
            Err(Case::ConstraintReadsBeyond { reads, .. }) => Some(*reads),
            _ => None,
        };
    let not_ref = |f: &str| Beyond::OverNotReference { field: f.into() };
    let member = |f: &str| Beyond::MemberOutsideAggregate { field: f.into() };
    let outside = |f: &str| Beyond::ComputedOutside { field: f.into() };
    let one = || Beyond::OneRecordsWrite;
    let p = Some(&entry);
    for holds in [
        "sum(amount) = entry.total",
        "count() >= 2",
        "count() = 0",
        "count() <= 0",
        "max(amount) <= 100 and count() > 0",
        "count() < 0 or count() > 0",
    ] {
        assert_eq!(rule("entry", holds, p), Ok(()), "{holds}");
    }
    for (over, holds, parent, reads) in [
        ("nope", "count() > 0", p, not_ref("nope")),
        ("memo", "count() > 0", p, not_ref("memo")),
        (
            "entry",
            "count() > 0",
            None,
            Beyond::OverBorrowed {
                field: "entry".into(),
            },
        ),
        ("entry", "amount > 0", p, member("amount")),
        ("entry", "abs(amount) > 0", p, member("amount")),
        (
            "entry",
            "sum(amount) = entry.up.total",
            p,
            Beyond::BeyondOneStep,
        ),
        (
            "entry",
            "sum(amount) = entry.late",
            p,
            Beyond::ComputedAtRead {
                field: "late".into(),
            },
        ),
        ("entry", "sum(amount) = changed(amount)", p, one()),
        ("entry", "sum(previous(amount)) = 0", p, one()),
        ("entry", "count() > 0 and now() > now()", p, one()),
        ("entry", "sum(amount) = entry.v", p, outside("v")),
        ("entry", "sum(amount) = entry.fx", p, outside("fx")),
        ("entry", "count() > 0 and today() > today()", p, one()),
        (
            "entry",
            "sum(preceding(amount, amount, memo)) > 0",
            p,
            one(),
        ),
        ("entry", "count() = 1.5", p, Beyond::NoSetPasses),
        ("entry", "count() < 0", p, Beyond::NoSetPasses),
        ("entry", "0 > count()", p, Beyond::NoSetPasses),
        ("entry", "count() <= -1", p, Beyond::NoSetPasses),
    ] {
        assert_eq!(
            beyond(over, holds, parent),
            Some(reads),
            "{holds}: {:?}",
            rule(over, holds, parent)
        );
    }
    let typo = rule("entry", "sum(amout) = entry.total", p);
    assert!(matches!(typo, Err(Case::UnknownField { .. })), "{typo:?}");
    // An aggregate in a constraint without `over` is still `aggregate_here`.
    let plain = ConstraintDecl {
        name: "c".into(),
        holds: "count() > 0".into(),
        description: None,
        at_ingest: AtIngest::Refuse,
        over: None,
        each: None,
    };
    assert!(matches!(
        line.constraint_reach(&plain, |_| None, |_| None),
        Err(Case::AggregateHere { .. })
    ));
}

#[test]
fn a_constraint_over_round_trips_and_is_absent_without_it() {
    let with = json!({"name": "c", "holds": "count() > 0", "over": "entry"});
    let c: ConstraintDecl = serde_json::from_value(with.clone()).unwrap();
    assert_eq!(c.over, Some(FieldName::from("entry")));
    assert_eq!(serde_json::to_value(&c).unwrap(), with);
    let without = json!({"name": "c", "holds": "n > 0"});
    let c: ConstraintDecl = serde_json::from_value(without.clone()).unwrap();
    assert_eq!(c.over, None);
    assert_eq!(serde_json::to_value(&c).unwrap(), without);
}

fn value_type(v: serde_json::Value) -> ValueTypeDecl {
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_value_type_differing_only_in_words_and_marks_accepts_the_same() {
    let base = value_type(json!({"name": "code", "kind": "text", "one_of": ["a", "b"],
        "format": "email"}));
    let worded = value_type(json!({"name": "code", "kind": "text", "one_of": ["a", "b"],
        "format": "email", "description": "a code", "annotations": {"acme.unit": "EUR"}}));
    assert!(base.accepts_the_same_as(&worded));
    assert!(worded.accepts_the_same_as(&base));
}

#[test]
fn a_value_type_differing_in_what_it_accepts_is_not_the_same() {
    let base = value_type(json!({"name": "code", "kind": "decimal", "scale": 2,
        "one_of": ["a"], "format": "email", "constraint": {"op": "path", "path": ["value"]}}));
    let differs = [
        json!({"kind": "text"}),
        json!({"scale": 3}),
        json!({"one_of": ["a", "b"]}),
        json!({"constraint": {"op": "path", "path": ["other"]}}),
        json!({"format": "iban"}),
    ];
    for change in differs {
        let mut v = serde_json::to_value(&base).unwrap();
        v.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let other = value_type(v);
        assert!(!base.accepts_the_same_as(&other), "{change}");
    }
}
