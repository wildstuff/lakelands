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
fn a_lender_not_there_is_unreachable_naming_the_lake_and_the_type() {
    let b = borrowed(&[("id", StorageKind::Text)]);
    let e = unreachable(&b).to_string();
    assert!(
        e.contains("the lake `north` that lends `partner` cannot answer now"),
        "{e}"
    );
    let e = rekeyed(&b).to_string();
    assert!(
        e.contains("the lake `north` no longer keys `partner` as this lake borrows it"),
        "{e}"
    );
}
