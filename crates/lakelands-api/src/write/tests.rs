use super::*;
use serde_json::json;

/// An answer that set nothing off reads, and is read, byte for byte as
/// before; one that did carries the members flat beside `position`.
#[test]
fn an_outcome_carries_what_it_set_off_flat_and_only_when_there_is_some() {
    let plain = Outcome::Applied {
        position: Position(21),
        version: Some(Version(3)),
        output: None,
        set_off: SetOff::default(),
        renamed: Vec::new(),
        declared: Vec::new(),
        plan: None,
        key: None,
        replayed: false,
        breaches: Vec::new(),
    };
    let today = r#"{"outcome":"applied","position":21,"version":3}"#;
    assert_eq!(serde_json::to_string(&plain).unwrap(), today);
    assert_eq!(serde_json::from_str::<Outcome>(today).unwrap(), plain);
    let fired = Outcome::Applied {
        position: Position(21),
        version: Some(Version(3)),
        output: None,
        set_off: SetOff {
            through: Some(Position(23)),
            fired: vec!["order_settled".into()],
            joined: vec!["paid".into()],
            left: vec!["open".into()],
        },
        renamed: vec![("holder".into(), "keeper".into())],
        declared: vec![InForce {
            kind: DeclarationKind::ValueType,
            name: "status".into(),
            version: 2,
            since: Position(19),
            appended: false,
        }],
        plan: None,
        key: None,
        replayed: false,
        breaches: Vec::new(),
    };
    let wire = json!({"outcome": "applied", "position": 21, "version": 3, "through": 23,
                      "fired": ["order_settled"], "joined": ["paid"], "left": ["open"],
                      "renamed": [["holder", "keeper"]],
                      "declared": [{"kind": "value_type", "name": "status", "version": 2,
                                    "since": 19, "appended": false}]});
    assert_eq!(serde_json::to_value(&fired).unwrap(), wire);
    assert_eq!(serde_json::from_value::<Outcome>(wire).unwrap(), fired);
}

/// The ingest options and the acknowledgement of 125 are written only
/// where set.
#[test]
fn ingest_options_and_an_acknowledgement_carry_the_new_members_only_when_set() {
    let opts: IngestOpts =
        serde_json::from_value(json!({"whole_records": true, "all_or_nothing": true})).unwrap();
    assert!(opts.whole_records && opts.all_or_nothing);
    assert_eq!(
        serde_json::to_value(&opts).unwrap(),
        json!({"whole_records": true, "all_or_nothing": true})
    );
    assert_eq!(
        serde_json::to_value(IngestOpts::default()).unwrap(),
        json!({})
    );
    let held = json!({"position": 4, "records": 1, "duplicates": 2, "held": [0, 3]});
    let c: Committed = serde_json::from_value(held.clone()).unwrap();
    assert_eq!(c.held, vec![0, 3]);
    assert_eq!(serde_json::to_value(&c).unwrap(), held);
    let none = json!({"position": 4, "records": 1, "duplicates": 0});
    let c: Committed = serde_json::from_value(none.clone()).unwrap();
    assert!(c.held.is_empty());
    assert_eq!(serde_json::to_value(&c).unwrap(), none);
}

/// A variant's place among the kinds and its `declare` value, by an
/// exhaustive match: a variant added without an arm here does not compile,
/// and its place must follow the last.
fn declare_of(d: &Declaration) -> (usize, &'static str) {
    match d {
        Declaration::Type(_) => (0, "type"),
        Declaration::ValueType(_) => (1, "value_type"),
        Declaration::Verb(_) => (2, "verb"),
        Declaration::Trigger(_) => (3, "trigger"),
        Declaration::ObjectSet(_) => (4, "object_set"),
        Declaration::Function(_) => (5, "function"),
        Declaration::Setting(_) => (6, "setting"),
        Declaration::Borrow(_) => (7, "borrow"),
        Declaration::Withdraw(_) => (8, "withdraw"),
    }
}

#[test]
fn a_declaration_without_a_kind_names_declare_and_the_kinds() {
    let list = "`type`, `value_type`, `verb`, `trigger`, `object_set`, `function`, \
                `setting`, `borrow`, `withdraw`";
    let say = |v: serde_json::Value| {
        serde_json::from_value::<Declaration>(v)
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        say(json!({"name": "x"})),
        format!("`declare` is missing: a declaration names its kind in `declare`, one of: {list}")
    );
    assert_eq!(
        say(json!({"declare": "typo", "name": "x"})),
        format!(
            "`declare` names `typo`, which is not a kind: a declaration names its kind in \
             `declare`, one of: {list}"
        )
    );
}

#[test]
fn the_kinds_a_declaration_names_hold_every_variant() {
    // One minimal declaration of each variant; each is read through the
    // parse and must come back as the variant its `declare` names.
    let samples = [
        json!({"declare": "type", "name": "t"}),
        json!({"declare": "value_type", "name": "v", "kind": "text"}),
        json!({"declare": "verb", "name": "pay", "on": "t", "risk": "low", "effect": "write",
               "set": []}),
        json!({"declare": "trigger", "name": "late", "on": "t"}),
        json!({"declare": "object_set", "name": "open", "of": "t", "where": "true"}),
        json!({"declare": "function", "name": "f", "backing": "http"}),
        json!({"declare": "setting", "key": "batch.size", "type": {"kind": "number"}}),
        json!({"declare": "borrow", "name": "t", "lender": "lend",
               "key": [{"name": "k", "kind": "text"}]}),
        json!({"declare": "withdraw", "kind": "type", "name": "t"}),
    ];
    assert_eq!(
        samples.len(),
        DECLARATION_KINDS.len(),
        "one sample per kind"
    );
    let mut places = Vec::new();
    for sample in samples {
        let said = sample["declare"].as_str().unwrap().to_owned();
        let d: Declaration =
            serde_json::from_value(sample).unwrap_or_else(|e| panic!("{said}: {e}"));
        let (place, name) = declare_of(&d);
        assert_eq!(name, said);
        assert_eq!(DECLARATION_KINDS[place], said);
        places.push(place);
    }
    // Every place of the list is reached once.
    places.sort_unstable();
    assert_eq!(places, (0..DECLARATION_KINDS.len()).collect::<Vec<_>>());
}

#[test]
fn a_ways_time_is_that_of_the_way_it_takes() {
    let way = |scoped| ForgetWay {
        scoped,
        scoped_ms: 2,
        rebuild_ms: 3,
        ..ForgetWay::default()
    };
    assert_eq!((way(true).expected_ms(), way(false).expected_ms()), (2, 3));
}
