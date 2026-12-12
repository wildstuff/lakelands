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

/// Every variant's `declare` value, by an exhaustive match: a variant
/// added without an arm here does not compile.
fn declare_of(d: &Declaration) -> &'static str {
    match d {
        Declaration::Type(_) => "type",
        Declaration::ValueType(_) => "value_type",
        Declaration::Verb(_) => "verb",
        Declaration::Trigger(_) => "trigger",
        Declaration::ObjectSet(_) => "object_set",
        Declaration::Function(_) => "function",
        Declaration::Setting(_) => "setting",
        Declaration::Borrow(_) => "borrow",
        Declaration::Withdraw(_) => "withdraw",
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
    let samples = [
        Declaration::ValueType(Default::default()),
        Declaration::Withdraw(Withdrawal {
            kind: DeclarationKind::Type,
            name: "t".into(),
        }),
    ];
    for d in &samples {
        assert_eq!(serde_json::to_value(d).unwrap()["declare"], declare_of(d));
    }
    let listed: Vec<&str> = DECLARATION_KINDS.to_vec();
    let matched = [
        "type",
        "value_type",
        "verb",
        "trigger",
        "object_set",
        "function",
        "setting",
        "borrow",
        "withdraw",
    ];
    assert_eq!(listed, matched);
}
