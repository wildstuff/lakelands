use super::*;
use lakelands_api::LakeId;

fn borrowed(key: &[(&str, StorageKind)]) -> BorrowDecl {
    let key = key.iter().map(|(n, kind)| BorrowedKeyField {
        name: (*n).into(),
        kind: *kind,
    });
    BorrowDecl {
        name: "partner".into(),
        lender: LakeId::new("north"),
        key: key.collect(),
    }
}

#[test]
fn a_key_of_one_field_is_read_by_in_with_literals_of_its_kind() {
    let b = borrowed(&[("id", StorageKind::Number)]);
    let (one, two) = (vec!["1".to_owned()], vec!["2.5".to_owned()]);
    let Condition::Expr(Expr::In { arg, list }) = filter(&b.key, &[&one, &two]) else {
        panic!("not an `in`");
    };
    assert_eq!(
        *arg,
        Expr::Path {
            path: vec!["id".into()]
        }
    );
    let number = |n: &str| Expr::Lit {
        value: Literal::Number(n.into()),
    };
    assert_eq!(list, vec![number("1"), number("2.5")]);
}

#[test]
fn a_key_of_several_fields_is_read_by_an_or_of_eq() {
    let b = borrowed(&[
        ("region", StorageKind::Text),
        ("open", StorageKind::Boolean),
    ]);
    let k = vec!["eu".to_owned(), "true".to_owned()];
    let Condition::Expr(Expr::Or { args }) = filter(&b.key, &[&k]) else {
        panic!("not an `or`");
    };
    let eq = |f: &str, value| Expr::Cmp {
        cmp: CmpOp::Eq,
        lhs: Box::new(Expr::Path {
            path: vec![f.into()],
        }),
        rhs: Box::new(Expr::Lit { value }),
    };
    let both = vec![
        eq("region", Literal::Text("eu".into())),
        eq("open", Literal::Bool(true)),
    ];
    assert_eq!(args, vec![Expr::And { args: both }]);
}

#[test]
fn a_key_that_cannot_be_the_borrowed_types_is_never_asked() {
    let b = borrowed(&[("id", StorageKind::Number)]);
    let of = |k: &str| components(&b, &RecordKey::new(k));
    assert_eq!(of("7"), Some(vec!["7".to_owned()]));
    assert_eq!(
        of("7.0"),
        of("7"),
        "a number is asked in its canonical form"
    );
    assert_eq!(of("seven"), None);
    assert_eq!(of("1:2"), None);
    let pair = borrowed(&[("a", StorageKind::Text), ("b", StorageKind::Boolean)]);
    let of = |k: &str| components(&pair, &RecordKey::new(k));
    assert_eq!(
        of("x%3Ay:false"),
        Some(vec!["x:y".to_owned(), "false".to_owned()])
    );
    assert_eq!(of("x:maybe"), None);
    assert_eq!(of(":true"), None);
}

#[test]
fn a_decimal_key_is_asked_as_written_and_matched_by_its_number() {
    let b = borrowed(&[("amt", StorageKind::Decimal)]);
    let of = |k: &str| components(&b, &RecordKey::new(k));
    assert_eq!(of("12450.00"), Some(vec!["12450.00".to_owned()]));
    assert_eq!(of("12450"), Some(vec!["12450".to_owned()]));
    assert_eq!(of("1e3"), None, "a decimal is digits, never an exponent");
    assert_eq!(of("7."), None);
    let written = vec!["12450.00".to_owned()];
    let Condition::Expr(Expr::In { list, .. }) = filter(&b.key, &[&written]) else {
        panic!("not an `in`");
    };
    let number = Literal::Number("12450".into());
    assert_eq!(list, vec![Expr::Lit { value: number }]);
    for (d, c) in [
        ("12450.00", "12450"),
        ("007.50", "7.5"),
        ("-0.000", "0"),
        ("-0.10", "-0.1"),
        ("0", "0"),
    ] {
        assert_eq!(canonical(d), c, "{d}");
    }
}

struct Nobody;

#[async_trait::async_trait]
impl PrincipalResolver for Nobody {
    async fn resolve(&self, _: &LakeId, _: &Credential) -> Result<Principal> {
        Err(Error::refused(None, Refusal::NotGranted))
    }
}

#[test]
fn a_lender_not_there_is_unreachable_naming_the_lake_and_the_type() {
    let b = borrowed(&[("id", StorageKind::Text)]);
    let credential = Credential::ApiKey("k".to_owned());
    let lender = Lender {
        store: None,
        principals: &Nobody,
        credential: &credential,
        borrow: &b,
    };
    let e = lender.unreachable().to_string();
    assert!(
        e.contains("the lake `north` that lends `partner` cannot answer now"),
        "{e}"
    );
    let e = lender.rekeyed().to_string();
    assert!(
        e.contains("the lake `north` no longer keys `partner` as this lake borrows it"),
        "{e}"
    );
}

#[test]
fn a_key_field_holds_only_values_of_its_kind_as_json_shows_them() {
    use serde_json::json;
    let fits = [
        (StorageKind::Number, json!(1), true),
        (StorageKind::Number, json!("1"), false),
        (StorageKind::Decimal, json!("1.5"), true),
        (StorageKind::Decimal, json!(1.5), false),
        (StorageKind::Decimal, json!(true), false),
        (StorageKind::Boolean, json!(false), true),
        (StorageKind::Boolean, json!("false"), false),
        (StorageKind::Text, json!("x"), true),
        (StorageKind::Text, json!(7), false),
        (StorageKind::Date, json!("2026-01-01"), true),
        (StorageKind::Reference, json!(7), false),
    ];
    for (kind, value, expected) in fits {
        assert_eq!(holds(kind, &value), expected, "{kind:?} {value}");
    }
}

#[test]
fn a_record_is_keyed_as_declared_where_its_key_fields_make_its_key() {
    use serde_json::json;
    let b = borrowed(&[("row", StorageKind::Text), ("n", StorageKind::Number)]);
    let lender = Lender {
        store: None,
        principals: &Nobody,
        credential: &Credential::ApiKey("k".to_owned()),
        borrow: &b,
    };
    for (key, fields, expected) in [
        ("a:1", json!({"row": "a", "n": 1}), true),
        ("a:1:#2", json!({"row": "a", "n": 1}), true),
        ("a%3Ab:1", json!({"row": "a:b", "n": 1}), true),
        ("a:2", json!({"row": "a", "n": 1}), false),
        ("c-1", json!({"row": "a", "n": 1}), false),
        ("a:1", json!({"row": "a", "n": "1"}), false),
        ("c-1", json!({"n": 1}), true),
    ] {
        let at = json!({"type": "partner", "key": key, "version": 1, "fields": fields.clone()});
        let at: Record = serde_json::from_value(at).expect("a record");
        assert_eq!(lender.keyed_as_declared(&at), expected, "{key} {fields}");
    }
}
