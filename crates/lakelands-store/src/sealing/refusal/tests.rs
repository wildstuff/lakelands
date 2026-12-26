use serde_json::json;

use lakelands_api::error::Refusal;

use super::*;

/// `person`, whose `f` is erasable.
fn person(erasable: bool) -> TypeDecl {
    let decl = json!({"name": "person", "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}, "authority": "source"},
        {"name": "f", "type": {"kind": "text"}, "authority": "source", "erasable": erasable}]});
    serde_json::from_value(decl).expect("a type")
}

/// `e` as the log keeps it of the record `p` of `decl`.
fn kept(e: &Error, decl: &TypeDecl) -> Error {
    withheld(e, decl, &"p".into())
}

fn samples() -> Vec<Value> {
    let all = include_str!("../../../../lakelands-api/src/error/case/samples.json");
    let all: Value = serde_json::from_str(all).expect("the samples are JSON");
    all["Case"].as_array().expect("a list of cases").clone()
}

fn refused(mut case: Value) -> (Value, Error) {
    let said = case.as_object_mut().expect("a case is an object");
    said.insert("refusal".into(), "invalid".into());
    said.insert("at".into(), json!([{"code": "field", "name": "f"}]));
    let wire = json!({"error": "refused", "field": "f", "type": "person", "reason": case});
    let e = serde_json::from_value(wire.clone()).expect("an error");
    (wire, e)
}

/// Each text of `v`, wherever it stands, replaced by `with`.
fn spoken(v: &mut Value, with: &str) {
    match v {
        Value::Array(items) => items.iter_mut().for_each(|v| spoken(v, with)),
        Value::Object(members) => {
            for (_, v) in members.iter_mut().filter(|(k, _)| *k != "code") {
                spoken(v, with);
            }
        }
        Value::String(s) => with.clone_into(s),
        _ => {}
    }
}

/// Every case of the catalog, each of its texts the value sealed, is kept
/// without it: a case added tomorrow is one of the samples, and is held to
/// this with no line here.
#[test]
fn no_case_of_the_catalog_keeps_a_sealed_value() {
    const SEALED: &str = "Sealed value";
    let mut asked = 0;
    for mut case in samples() {
        spoken(&mut case, SEALED);
        let mut wire = case.clone();
        wire["refusal"] = "invalid".into();
        // A text that cannot be the value sealed is one the case does not read.
        let wire = json!({"error": "refused", "field": "f", "type": "person", "reason": wire});
        let Ok(e) = serde_json::from_value::<Error>(wire) else {
            continue;
        };
        let kept = kept(&e, &person(true));
        let said = format!("{} {kept}", serde_json::to_value(&kept).expect("written"));
        assert!(!said.contains(SEALED), "{case} is kept as {said}");
        asked += 1;
    }
    assert!(asked > 600, "the samples were read: {asked}");
}

/// What is kept is read back as it was written, is kept as it is when
/// kept again, and says the case's code; no erasable field, and the
/// refusal is kept whole.
#[test]
fn a_case_keeps_its_code_and_is_kept_once() {
    for case in samples() {
        let (wire, e) = refused(case);
        assert_eq!(kept(&e, &person(false)), e, "{wire}");
        let once = kept(&e, &person(true));
        assert_eq!(kept(&once, &person(true)), once, "{wire}");
        let back = serde_json::to_value(&once).expect("written");
        assert_eq!(back["reason"]["code"], wire["reason"]["code"], "{back}");
        let read: Error = serde_json::from_value(back).expect("read back");
        assert_eq!(read, once, "{wire}");
        assert!(names(&once).fields.contains(&"f".into()), "{wire}");
    }
}

/// `person`, constrained, with the fields `more` beside its own.
fn also(more: Value) -> TypeDecl {
    let mut decl = serde_json::to_value(person(true)).expect("written");
    let fields = decl["fields"].as_array_mut().expect("its fields");
    fields.extend(more.as_array().expect("fields").clone());
    decl["constraints"] = json!([{"name": "scored", "holds": "f != id"}]);
    serde_json::from_value(decl).expect("a type")
}

fn broken(ty: &str, key: &str) -> Error {
    let (constraint, ty, key) = ("scored".into(), ty.into(), key.into());
    Error::constraint(
        None,
        Case::ConstraintBroken {
            constraint,
            ty,
            key,
        },
    )
}

/// A field `name`, computed by `derived` from `from`, as a type in force
/// lists it.
fn computed(name: &str, derived: &str, from: &str) -> Value {
    let to = json!({"kind": "reference", "target": "person"});
    json!({"name": name, "type": to, "authority": "derived",
        "derived": derived, "depends_on": [from]})
}

/// A case that says names alone, of the declaration or of the record's
/// key, is kept whole, though it says them in a sentence: another
/// record's key is not, nor the record's own once a field it is made of
/// is computed from an erasable one.
#[test]
fn a_records_own_key_is_kept_unless_it_is_computed_from_an_erasable_field() {
    let decl = also(json!([]));
    assert_eq!(kept(&broken("person", "p"), &decl), broken("person", "p"));
    for other in [broken("person", "q"), broken("text", "p")] {
        assert_ne!(kept(&other, &decl), other);
    }
    let mut decl = also(json!([computed("k", "lower(f)", "f")]));
    assert_eq!(kept(&broken("person", "p"), &decl), broken("person", "p"));
    decl.key = vec!["id".into(), "k".into()];
    assert_ne!(kept(&broken("person", "p"), &decl), broken("person", "p"));
}

/// A reference's key is kept only where the reference is computed from no
/// erasable field, whatever the key reads as: the record's own key, a
/// declared word, a kind.
#[test]
fn a_references_key_is_kept_only_when_no_erasable_field_makes_it() {
    let decl = also(json!([
        computed("plain", "f", "f"),
        computed("low", "lower(f)", "f"),
        computed("again", "upper(low)", "low"),
        computed("own", "lower(id)", "id"),
        {"name": "sent", "type": {"kind": "reference", "target": "person"}, "authority": "source"}
    ]));
    let gone = |field: &str, key: &str| {
        let on = Some(field.into());
        let (field, ty, key) = (field.into(), "person".into(), key.into());
        Error::constraint(on, Case::NotLive { field, ty, key })
    };
    for key in ["ada", "p", "person", "date"] {
        for field in ["plain", "low", "again", "undeclared"] {
            let said = json!(kept(&gone(field, key), &decl));
            assert_eq!(said["reason"]["code"], "not_live", "{said}");
            assert_eq!(said["reason"].get("key"), None, "{said}");
        }
        for field in ["own", "sent"] {
            assert_eq!(kept(&gone(field, key), &decl), gone(field, key));
        }
        // No reference to a `person`: of what is `key`?
        assert_ne!(kept(&gone("id", key), &decl), gone("id", key));
        // No declaration makes a reference erasable; one that did is judged.
        let mut decl = decl.clone();
        decl.fields
            .iter_mut()
            .for_each(|f| f.erasable |= f.name == "sent");
        assert_ne!(kept(&gone("sent", key), &decl), gone("sent", key));
    }
}

/// A place that says more than a declared name is left out, as is a name
/// no declaration holds; the places beside it stay.
#[test]
fn a_place_that_says_more_than_a_declared_name_is_left_out() {
    let at = json!([{"code": "field", "name": "f"}, {"code": "field", "name": "ada"},
        {"code": "type", "name": "ada"}, {"code": "relation", "name": "ada"},
        {"code": "setting", "key": "date"}]);
    let wire = json!({"error": "refused", "field": "ada", "type": "person",
        "reason": {"refusal": "constraint", "code": "constraint_broken", "at": at,
            "constraint": "scored", "type": "person", "key": "p"}});
    let e: Error = serde_json::from_value(wire).expect("an error");
    let said = json!(kept(&e, &also(json!([]))));
    let left = json!([{"code": "field", "message": "field `f`", "name": "f"}]);
    assert_eq!(said["reason"]["at"], left, "{said}");
    assert_eq!((said.get("field"), &said["type"]), (None, &json!("person")));
}

/// Of a type with an erasable field only that the host refused is kept,
/// whatever its words are; of another, its words are.
#[test]
fn a_hosts_words_are_kept_only_where_no_field_is_erasable() {
    let said = |cause: &str, reason: &str| {
        let (cause, reason) = (cause.into(), reason.to_owned());
        let said = Said::from(Case::RefusedByHost { cause, reason });
        Error::refused(None, Refusal::Declined(Box::new(said)))
    };
    for (cause, reason) in [
        ("unknown_id_4711", "no such person"),
        ("policy", "no ada lovelace"),
        ("policy", "no Lovelace, Ada"),
        ("policy", "no O\\\"Hara"),
        ("policy", "born 01.05.1990"),
        ("person", "text"),
    ] {
        let e = said(cause, reason);
        let left = kept(&e, &person(true));
        let wire = json!({"refusal": "declined", "code": "refused_by_host",
            "message": without_value("refused_by_host")});
        assert_eq!(json!(left)["reason"], wire);
        assert!(!left.to_string().contains(reason) && !left.to_string().contains(cause));
        assert!(!names(&left).declared, "it is shown to every reader");
        assert_eq!(kept(&e, &person(false)), e);
    }
}
