use serde_json::json;

use super::*;

/// `person`, whose `f` is erasable.
fn person(erasable: bool) -> TypeDecl {
    let decl = json!({"name": "person", "key": ["id"], "fields": [
        {"name": "id", "type": {"kind": "text"}, "authority": "source"},
        {"name": "f", "type": {"kind": "text"}, "authority": "source", "erasable": erasable}]});
    serde_json::from_value(decl).expect("a type")
}

fn cells(value: Value) -> Patch {
    serde_json::from_value(json!({"id": "p", "f": value})).expect("cells")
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
        if case["code"] == "refused_by_host" {
            continue;
        }
        let kept = withheld(&e, &person(true), &cells(json!(SEALED)));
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
        let of = cells(json!("Sealed value"));
        assert_eq!(withheld(&e, &person(false), &of), e, "{wire}");
        let kept = withheld(&e, &person(true), &of);
        assert_eq!(withheld(&kept, &person(true), &of), kept, "{wire}");
        let back = serde_json::to_value(&kept).expect("written");
        assert_eq!(back["reason"]["code"], wire["reason"]["code"], "{back}");
        let read: Error = serde_json::from_value(back).expect("read back");
        assert_eq!(read, kept, "{wire}");
        assert!(names(&kept).fields.contains(&"f".into()), "{wire}");
    }
}

/// A case that says names alone, of the declaration or of the record's
/// key, is kept whole, though it says them in a sentence.
#[test]
fn a_case_that_names_no_value_is_kept_whole() {
    let broken = Case::ConstraintBroken {
        constraint: "scored".into(),
        ty: "person".into(),
        key: "p".into(),
    };
    let mut decl = person(true);
    let scored = json!([{"name": "scored", "holds": "f != id"}]);
    decl.constraints = serde_json::from_value(scored).expect("a constraint");
    let broken = Error::constraint(None, broken);
    assert_eq!(withheld(&broken, &decl, &cells(json!("Ada"))), broken);
}

/// A host's reason is kept, as its contract has it name no value, unless
/// it holds one.
#[test]
fn a_hosts_reason_is_kept_unless_it_holds_a_sealed_value() {
    let said = |reason: &str| {
        let (cause, reason) = ("policy".into(), reason.to_owned());
        let said = Said::from(Case::RefusedByHost { cause, reason });
        Error::refused(None, Refusal::Declined(Box::new(said)))
    };
    let of = |v: Value| withheld(&said("no 4711 here"), &person(true), &cells(v));
    assert_eq!(of(json!("Ada")), said("no 4711 here"));
    assert_eq!(of(json!(true)), said("no 4711 here"));
    for held in [json!(4711), json!("4711"), json!({"a": ["4711"]})] {
        assert_eq!(of(held), said("the host's reason is not kept"));
    }
}
