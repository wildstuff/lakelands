//! A type declaration that names types not declared (lakelands#1862): the
//! refusal names every one of them, so the author declares them in one
//! round.

use crate::conformance::prelude::*;

check!(
    UNDECLARED_TARGETS = a_declaration_naming_undeclared_types_is_refused_once_with_all_of_them,
    "lakelands#1862: a type whose reference field and whose relation name two types that are not declared is refused once as `undeclared_types`, naming both in the order fields then relations, each once, and declares nothing; a type that names one undeclared type is refused as `undeclared`, naming it, whether by a field or by a relation; a type that names itself, or types declared, is taken"
);

/// A type `ty` with a reference field to each of `fields` and a relation to
/// each of `relations`.
fn naming(ty: &str, fields: &[&str], relations: &[&str]) -> Declaration {
    let fields: Vec<_> = (fields.iter().enumerate())
        .map(|(i, t)| json!({"name": format!("f{i}"), "type": {"kind": "reference", "target": t}}))
        .collect();
    let relations: Vec<_> = (relations.iter().enumerate())
        .map(|(i, t)| json!({"name": format!("r{i}"), "target": t, "cardinality": "many_to_one"}))
        .collect();
    let d = json!({"declare": "type", "name": ty, "fields": fields, "relations": relations});
    serde_json::from_value(d).expect("a type naming others reads")
}

async fn a_declaration_naming_undeclared_types_is_refused_once_with_all_of_them(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    // A type declared is a target taken, so naming it is no refusal.
    l.declare_as(naming("kept", &[], &[]), "declaring `kept`")
        .await?;
    let refused = |d| async { l.cat.declare(&l.own, d).await };
    let both = refused(naming("a", &["gone_b"], &["gone_c"])).await;
    refused_as!("a field and a relation naming undeclared types", both,
        Case::UndeclaredTypes { names } if names.0 == ["gone_b", "gone_c"])?;
    let twice = refused(naming(
        "a",
        &["gone_b", "gone_c", "gone_b"],
        &["gone_c", "gone_d"],
    ))
    .await;
    refused_as!("undeclared types named more than once", twice,
        Case::UndeclaredTypes { names } if names.0 == ["gone_b", "gone_c", "gone_d"])?;
    let field = refused(naming("a", &["gone_b", "a"], &[])).await;
    refused_as!("one undeclared type, by a field", field,
        Case::Undeclared { ty } if ty.as_str() == "gone_b")?;
    let relation = refused(naming("a", &[], &["gone_c", "a"])).await;
    refused_as!("one undeclared type, by a relation", relation,
        Case::Undeclared { ty } if ty.as_str() == "gone_c")?;
    // Nothing was declared by the refusals: `a` is free to be declared.
    l.declare_as(naming("a", &["a", "kept"], &["a", "kept"]), "declaring `a`")
        .await?;
    Ok(())
}
