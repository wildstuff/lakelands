use super::*;
use serde_json::json;

#[test]
fn a_key_is_its_fields_joined_and_encoded() {
    let ty: TypeDecl =
        serde_json::from_value(json!({"name": "t", "key": ["a", "b", "c"]})).unwrap();
    let f = |v: Value| serde_json::from_value(v).unwrap();
    assert_eq!(
        record_key(&ty, &f(json!({"a": "x:y%z", "b": 12, "c": true})))
            .unwrap()
            .as_str(),
        "x%3Ay%25z:12:true"
    );
    assert!(record_key(&ty, &f(json!({"a": "x", "b": 1}))).is_none());
    assert_eq!(
        key_components(&"x%3Ay%25z:12:true".into()),
        ["x:y%z", "12", "true"]
    );
    assert_eq!(
        key_components(&"a%3ab".into()),
        ["a%3ab"],
        "only `%3A` is `:`"
    );
}

#[test]
fn a_link_key_is_the_rule_over_its_two_ends() {
    assert_eq!(
        link_key(&"INV:1".into(), &"P-1".into()).as_str(),
        "INV%3A1:P-1"
    );
    assert_eq!(
        key_components(&link_key(&"INV:1".into(), &"P-1".into())),
        ["INV:1", "P-1"]
    );
}

#[test]
fn an_occurrence_is_one_more_component_counting_from_two() {
    let ty = |name: &str, key: &[&str]| -> TypeDecl {
        serde_json::from_value(json!({"name": name, "key": key})).unwrap()
    };
    let two = ty("t", &["a", "b"]);
    for (key, want) in [
        ("x:1:#2", Some(("x:1", ":#2"))),
        ("x:1:#10", Some(("x:1", ":#10"))),
        (
            "x:1:#99999999999999999999999",
            Some(("x:1", ":#99999999999999999999999")),
        ),
        ("x:#2:#3", Some(("x:#2", ":#3"))),
        ("x:1", None),
        ("x:#2", None),
        ("x:1:#1", None),
        ("x:1:#0", None),
        ("x:1:#02", None),
        ("x:1:#x", None),
        ("x:1:#2x", None),
        ("x:1:#", None),
        ("x:1:2", None),
        ("x:1:#+2", None),
        ("x:1:#2:#3", None),
    ] {
        assert_eq!(
            occurrence(&ty("t", &["a", "b"]), &key.into()),
            want,
            "{key}"
        );
    }
    assert_eq!(occurrence(&ty("t", &[]), &"x:#2".into()), None);
    assert_eq!(
        occurrence(&ty("sys.link.t.r", &["from", "to"]), &"x:y:#2".into()),
        None
    );
    assert!(agrees(&two, &"x:1".into(), &"x:1".into()));
    assert!(agrees(&two, &"x:1:#2".into(), &"x:1".into()));
    assert!(!agrees(&two, &"x:1:#2".into(), &"x:2".into()));
    assert!(!agrees(&two, &"x:1:#1".into(), &"x:1".into()));
    assert_eq!(
        carried(&two, &"x:1:#2".into(), "y:1".into()).as_str(),
        "y:1:#2"
    );
    assert_eq!(carried(&two, &"x:1".into(), "y:1".into()).as_str(), "y:1");
    // A type that gains key fields held writer's keys, which end in nothing.
    assert_eq!(
        carried(&ty("t", &[]), &"x:#2".into(), "y".into()).as_str(),
        "y"
    );
}
