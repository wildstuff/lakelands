use super::*;

#[test]
fn a_field_grant_beats_the_type_default_which_beats_the_lake_default() {
    let invoice = TypeName::from("invoice");
    let mut g = Grants {
        default: Access::Read,
        ..Grants::default()
    };
    g.types.insert(
        invoice.clone(),
        TypeGrants {
            default: Some(Access::Masked),
            fields: [(FieldName::from("verdict"), Access::Write)].into(),
            ..TypeGrants::default()
        },
    );
    assert_eq!(g.access(&invoice, &"verdict".into()), Access::Write);
    assert_eq!(g.access(&invoice, &"amount".into()), Access::Masked);
    assert_eq!(g.access(&"partner".into(), &"name".into()), Access::Read);
}

#[test]
fn reading_everything_needs_every_grant_to_read_and_restricted() {
    assert!(Grants::owner().reads_everything());
    let reader = Grants {
        default: Access::Read,
        restricted: true,
        ..Grants::default()
    };
    assert!(
        reader.reads_everything(),
        "read is enough; write is not needed"
    );
    let narrowed = |default: Option<Access>, field: Option<Access>| {
        let mut g = reader.clone();
        g.types.insert(
            "invoice".into(),
            TypeGrants {
                default,
                fields: field.map(|a| ("amount".into(), a)).into_iter().collect(),
                ..TypeGrants::default()
            },
        );
        g
    };
    assert!(narrowed(Some(Access::Write), Some(Access::Read)).reads_everything());
    assert!(!narrowed(Some(Access::Masked), None).reads_everything());
    assert!(!narrowed(None, Some(Access::Masked)).reads_everything());
    assert!(!narrowed(None, Some(Access::None)).reads_everything());
    assert!(
        !Grants {
            restricted: false,
            ..reader.clone()
        }
        .reads_everything(),
        "withheld records are part of the log"
    );
    assert!(
        !Grants {
            default: Access::Masked,
            ..reader.clone()
        }
        .reads_everything()
    );
    assert!(!Grants::default().reads_everything());
    let mut only = reader.clone();
    let owner = TypeGrants {
        only: [("owner".into(), "alice".into())].into(),
        ..TypeGrants::default()
    };
    only.types.insert("claim".into(), owner);
    assert!(
        !only.reads_everything(),
        "the feed is every owner's records"
    );
    let mut set = reader.clone();
    let owners = TypeGrants {
        only_any: [("owner".into(), ["alice".to_owned()].into())].into(),
        ..TypeGrants::default()
    };
    set.types.insert("claim".into(), owners);
    assert!(
        !set.reads_everything(),
        "the feed is every owner's records, outside a set too"
    );
    let mut hiding = reader.clone();
    let hidden = HiddenWhere {
        field: "doc".into(),
        values: ["secret".to_owned()].into(),
        fields: [("body".into(), Access::None)].into(),
    };
    let chunk = TypeGrants {
        hide_where: vec![hidden],
        ..TypeGrants::default()
    };
    hiding.types.insert("chunk".into(), chunk);
    assert!(
        !hiding.reads_everything(),
        "the feed is every record's every field"
    );
}

#[test]
fn only_follows_renames_and_two_names_that_differ_admit_nothing() {
    let entry = |at, ty: &str, renames: &[(&str, &str)], to: Option<&str>| Renamed {
        at: Position(at),
        ty: ty.into(),
        renames: renames
            .iter()
            .map(|(a, b)| ((*a).into(), (*b).into()))
            .collect(),
        to: to.map(Into::into),
        ..Renamed::default()
    };
    let only = |pairs: &[(&str, &str)]| TypeGrants {
        only: pairs
            .iter()
            .map(|(f, v)| ((*f).into(), (*v).into()))
            .collect(),
        ..TypeGrants::default()
    };
    let mut g = Grants::default();
    g.types.insert("claim".into(), only(&[("holder", "alice")]));
    g.types.insert("expense".into(), only(&[("owner", "bob")]));
    let list = [
        entry(3, "claim", &[("owner", "holder")], None),
        entry(5, "expense", &[], Some("claim")),
    ];
    let at = |p| {
        let mut g = g.clone();
        g.follow(&list, p);
        g.types
            .get(&TypeName::from("claim"))
            .map(|t| t.only.clone())
    };
    let said = |pairs: &[(&str, crate::Value)]| {
        Some(
            pairs
                .iter()
                .map(|(f, v)| ((*f).into(), v.clone()))
                .collect(),
        )
    };
    assert_eq!(at(Some(Position(2))), said(&[("owner", "alice".into())]));
    assert_eq!(at(Some(Position(4))), said(&[("holder", "alice".into())]));
    // The expense type became `claim`: its grant and claim's unite, and
    // `owner` is still a name of the same field, so two values meet on it.
    let mut both = at(None).expect("claim");
    assert_eq!(
        both.remove(&FieldName::from("holder")),
        Some(crate::Value::Null)
    );
}

#[test]
fn nothing_is_granted_by_default() {
    let g = Grants::default();
    assert_eq!(g.access(&"invoice".into(), &"amount".into()), Access::None);
    assert!(!g.review && !g.schema && !g.ingest && !g.restricted);
}

#[test]
fn a_verb_grant_stays_with_the_type_name_it_is_given_under() {
    let renamed = Renamed {
        at: Position(4),
        ty: "invoice".into(),
        to: Some("bill".into()),
        ..Renamed::default()
    };
    let verbs = |names: &[&str]| TypeGrants {
        verbs: names.iter().map(|n| (*n).into()).collect(),
        ..TypeGrants::default()
    };
    let mut g = Grants::default();
    g.types.insert("invoice".into(), verbs(&["pay"]));
    g.types.insert("bill".into(), verbs(&["send"]));
    let at = |p, ty: &str| {
        let mut g = g.clone();
        g.follow(std::slice::from_ref(&renamed), p);
        let held = g.types.get(&TypeName::from(ty)).map(|t| t.verbs.clone());
        held.unwrap_or_default()
            .into_iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
    };
    // Before the rename the type is `invoice`, after it `bill`: each name's
    // verbs are its own, never the other's.
    assert_eq!(at(Some(Position(3)), "invoice"), ["pay"]);
    assert_eq!(at(None, "bill"), ["send"]);
}

#[test]
fn a_set_follows_renames_and_two_names_admit_only_what_both_sets_hold() {
    let list = [
        Renamed {
            at: Position(3),
            ty: "claim".into(),
            renames: vec![("owner".into(), "holder".into())],
            ..Renamed::default()
        },
        Renamed {
            at: Position(5),
            ty: "expense".into(),
            to: Some("claim".into()),
            ..Renamed::default()
        },
    ];
    let set = |f: &str, values: &[&str], whole| TypeGrants {
        only_any: [(f.into(), values.iter().map(|v| (*v).to_owned()).collect())].into(),
        whole_sets_only: whole,
        key_or_listing_only: whole,
        ..TypeGrants::default()
    };
    let mut g = Grants::default();
    g.types
        .insert("claim".into(), set("holder", &["alice", "bob"], false));
    g.types
        .insert("expense".into(), set("owner", &["bob", "carol"], true));
    let at = |p| {
        let mut g = g.clone();
        g.follow(&list, p);
        let t = g
            .types
            .get(&TypeName::from("claim"))
            .cloned()
            .unwrap_or_default();
        // `key_or_listing_only` is held through renames as `whole_sets_only` is.
        assert_eq!(t.key_or_listing_only, t.whole_sets_only);
        let any = t.only_any.into_iter();
        let any: Vec<(String, Vec<String>)> = any
            .map(|(f, v)| (f.to_string(), v.into_iter().collect()))
            .collect();
        (any, t.whole_sets_only)
    };
    let said = |f: &str, v: &[&str], whole| {
        let v = v.iter().map(|v| (*v).to_owned()).collect();
        (vec![(f.to_owned(), v)], whole)
    };
    assert_eq!(
        at(Some(Position(2))),
        said("owner", &["alice", "bob"], false)
    );
    assert_eq!(
        at(Some(Position(4))),
        said("holder", &["alice", "bob"], false)
    );
    // The expense type became `claim`: a record is admitted only where
    // both grants admit it, and either name asking for whole sets holds.
    assert_eq!(at(None), said("holder", &["bob"], true));
}

#[test]
fn dating_by_a_hidden_valid_time_holds_only_where_every_name_of_the_type_says_it() {
    let (to, at) = (Some("offer".into()), Position(4));
    let renamed = [Renamed {
        at,
        ty: "quote".into(),
        to,
        ..Renamed::default()
    }];
    let at = |quote: Option<bool>, offer: bool| {
        let mut g = Grants::default();
        let dated = |yes| TypeGrants {
            dates_by_hidden_valid_time: yes,
            ..TypeGrants::default()
        };
        (quote.map(dated)).map(|q| g.types.insert("quote".into(), q));
        g.types.insert("offer".into(), dated(offer));
        g.follow(&renamed, None);
        g.types[&TypeName::from("offer")].dates_by_hidden_valid_time
    };
    // A grant under another name the type bore only takes away.
    assert!(at(None, true) && at(Some(true), true));
    assert!(!at(Some(false), true) && !at(Some(true), false));
}

#[test]
fn key_or_listing_only_holds_where_any_name_of_the_type_says_it() {
    let renamed = [Renamed {
        at: Position(4),
        ty: "quote".into(),
        to: Some("offer".into()),
        ..Renamed::default()
    }];
    let at = |quote: bool, offer: bool| {
        let held = |yes| TypeGrants {
            key_or_listing_only: yes,
            ..TypeGrants::default()
        };
        let mut g = Grants::default();
        g.types.insert("quote".into(), held(quote));
        g.types.insert("offer".into(), held(offer));
        g.follow(&renamed, None);
        g.types[&TypeName::from("offer")].key_or_listing_only
    };
    // A grant under another name the type bore only narrows further.
    assert!(at(true, false) && at(false, true) && at(true, true));
    assert!(!at(false, false));
}

#[test]
fn a_grant_refuses_a_key_it_does_not_know_at_every_level() {
    let refused = |grants: serde_json::Value, key: &str| {
        let said = serde_json::from_value::<Grants>(grants).unwrap_err();
        assert!(said.to_string().contains(key), "{said}");
    };
    let hiding = serde_json::json!({"field": "a", "values": ["x"], "fields": {"b": "none"}});
    let mut extra = hiding.clone();
    extra["notes"] = "no".into();
    refused(serde_json::json!({"typez": {}}), "typez");
    refused(serde_json::json!({"types": {"t": {"onyl": {}}}}), "onyl");
    refused(
        serde_json::json!({"types": {"t": {"hide_where": [extra]}}}),
        "notes",
    );
    // What every key of the three types spells stays readable.
    let whole = serde_json::json!({"default": "read", "review": true, "schema": true,
        "ingest": true, "restricted": true, "types": {"t": {"default": "read",
        "fields": {"a": "read"}, "only": {"a": "x"}, "only_any": {"b": ["x"]},
        "writes_only": {"a": "x"}, "verbs": ["v"], "hide_where": [hiding],
        "dates_by_hidden_valid_time": true, "whole_sets_only": true,
        "key_or_listing_only": true}}});
    let read: Grants = serde_json::from_value(whole.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), whole);
}

/// A type's values renamed at `at`, in field `f`.
fn values(at: u64, ty: &str, f: &str, pairs: &[(&str, &str)]) -> Renamed {
    let pairs = pairs.iter().map(|(a, b)| ((*a).into(), (*b).into()));
    Renamed {
        at: Position(at),
        ty: ty.into(),
        values: [(f.into(), pairs.collect())].into(),
        ..Renamed::default()
    }
}

/// What a hiding of `ty` on `field`, naming `given`, selects at `at`.
fn hides(list: &[Renamed], ty: &str, (field, given): (&str, &str), at: Option<u64>) -> String {
    let hide = serde_json::json!({"field": field, "values": [given], "fields": {"body": "none"}});
    let g = serde_json::json!({"types": {ty: {"hide_where": [hide]}}});
    let mut g: Grants = serde_json::from_value(g).unwrap();
    g.follow(list, at.map(Position));
    let held = g.types.values().flat_map(|t| &t.hide_where);
    let said =
        held.map(|h| format!("{} {:?}", h.field, h.values).replace(['"', '{', '}', ','], ""));
    Vec::from_iter(said).join(", ")
}

#[test]
fn a_hiding_follows_its_values_through_their_renames() {
    let step = |at, pairs: &[_]| values(at, "note", "doc", pairs);
    let doc = |list: &[Renamed], given, at| hides(list, "note", ("doc", given), at);
    let chain = [step(3, &[("a", "b")]), step(5, &[("b", "c")])];
    assert_eq!(doc(&chain, "c", Some(2)), "doc a b c");
    assert_eq!(doc(&chain, "a", Some(4)), "doc a b");
    assert_eq!(doc(&chain, "a", None), "doc a c");
    // Every pair of a step at once: a swap ends where it began.
    let swap = [step(3, &[("a", "b"), ("b", "a")]), step(5, &[("b", "z")])];
    assert_eq!(doc(&swap[..1], "a", None), "doc a b");
    assert_eq!(doc(&swap, "z", Some(2)), "doc a z");
    // Merged onto a value in use, it stands for both before the step.
    let merge = [step(3, &[("a", "c")])];
    assert_eq!(doc(&merge, "c", Some(2)), "doc a c");
    assert_eq!(doc(&merge, "c", None), "doc c");
    // A value used again after its rename away is another value.
    assert_eq!(doc(&chain[..1], "b", None), "doc b");
    // Another field's, and another type's, are not its own.
    assert_eq!(hides(&chain, "note", ("tag", "a"), None), "tag a");
    assert_eq!(hides(&chain, "memo", ("doc", "a"), None), "doc a");
}

#[test]
fn a_hiding_follows_its_values_under_the_names_its_field_and_type_bore() {
    let step = |at, ty, f, a, b| values(at, ty, f, &[(a, b)]);
    let first = step(3, "x", "doc", "a", "b");
    let then = step(5, "x", "level", "b", "c");
    let mut list = [first.clone(), values(4, "x", "doc", &[]), then];
    list[1].renames = vec![("doc".into(), "level".into())];
    assert_eq!(hides(&list, "x", ("doc", "a"), None), "level a c");
    assert_eq!(hides(&list, "x", ("level", "c"), Some(2)), "doc a b c");
    let (then, other) = (step(5, "y", "doc", "b", "c"), step(6, "x", "doc", "c", "n"));
    let mut list = [first, values(4, "x", "doc", &[]), then, other];
    list[1].to = Some("y".into());
    // Under the type's name then; a later type of its old name is another.
    assert_eq!(hides(&list, "x", ("doc", "a"), None), "doc a, doc a c");
    assert_eq!(hides(&list, "y", ("doc", "c"), Some(2)), "doc a b c, doc c");
}

#[test]
fn what_admits_records_keeps_the_values_it_is_given() {
    let held = serde_json::json!({"types": {"note": {
        "only": {"doc": "a"}, "only_any": {"doc": ["a"]}, "writes_only": {"doc": "a"}}}});
    let g: Grants = serde_json::from_value(held).unwrap();
    for at in [None, Some(Position(2))] {
        let mut followed = g.clone();
        followed.follow(&[values(3, "note", "doc", &[("a", "b"), ("c", "a")])], at);
        assert_eq!(followed, g);
    }
}
