//! A borrowed type (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`,
//! lakelands#1930): a type of another lake, declared by its name, its lender
//! and the shape of its key, and nothing else.
//!
//! A reference to it is judged by the shape of its key and never by whether
//! the record exists; it is compared for equality and membership only, and
//! no declaration steps through it.

use lakelands_api::principal::TypeGrants;
use lakelands_api::query::{Projection, Walk};
use lakelands_api::write::{DeclarationKind, Withdrawal};

use crate::conformance::fixture::{
    all_found, derived, field, find_where, get_at, object_set_on, order, pattern, principal,
    reference, searched, step, trigger_on, try_upsert, type_decl, view_of,
};
use crate::conformance::prelude::*;

check!(
    DECLARED = a_borrowed_type_is_declared_and_a_reference_to_it_is_judged_by_the_shape_of_its_key,
    "123, lakelands#1930: a `borrow` declares another lake's type by name, lender and key shape; a reference to it is accepted whatever it names, and refused naming the field where its key does not fit the shape; a name an own type holds cannot be borrowed, nor a borrowed name declared as an own type"
);

check!(
    QUERIED_BY_EQUALITY = a_reference_across_lakes_is_found_by_equality_and_membership_only,
    "123, lakelands#1930: a `find` over a reference to a borrowed type answers `=` and `in`, and refuses an order, a range and a text function, naming the field"
);

check!(
    NOT_STEPPED_THROUGH =
        a_declaration_that_steps_through_a_reference_across_lakes_is_refused_naming_the_field,
    "123, lakelands#1930: a computed field, a path, a set, a trigger condition, a kept view, a derived relation and a key that steps through or rests on a reference to a borrowed type are refused at the declaration, naming the field; a set, a trigger condition and a view filter that order it are refused likewise"
);

check!(
    NOT_WALKED =
        a_pattern_and_a_walk_that_order_a_reference_across_lakes_are_refused_naming_the_field,
    "123, lakelands#1930: a pattern whose start filter, and a walk whose step filter, orders or ranges a reference to a borrowed type is refused at the catalog door, naming the field; equality answers"
);

check!(
    WITHDRAWN = a_borrow_is_withdrawn_once_no_field_refers_to_it,
    "123, lakelands#1930: withdrawing a borrow a field of the lake still refers to is refused `withdrawn_in_use`, appending nothing; once the field's type is withdrawn the borrow is withdrawn, and its name is free"
);

check!(
    NOT_GRANTED = a_grant_that_names_a_borrowed_type_is_refused_naming_the_type,
    "123, lakelands#1930: a grant in the borrowing lake that names a borrowed type is refused at the grant, naming the type"
);

check!(
    LISTED = describe_lists_borrows_to_every_reader,
    "123, lakelands#1932: `describe` lists the lake's borrows to every reader, one without the `schema` grant too, so a reader knows which lake answers a reference; a proposed `borrow` declaration is told only to a reviewer who holds `schema`, to another its entry is listed without its write"
);

check!(
    OWN_READ_REFUSED = an_own_read_of_a_borrowed_type_names_the_lender,
    "lakelands#1976: a lake's own `get`, `find`, `search` and `query` of a type it borrows is refused `not_found` of kind `borrowed`, naming the type and its lender, so a caller reads it by the borrowed read; a name no lake declares stays `type`"
);

fn borrow(name: &str, lender: &str) -> Value {
    json!({"declare": "borrow", "name": name, "lender": lender,
           "key": [{"name": "id", "kind": "text"}]})
}

async fn lake_with_invoice(l: &Lake) -> Held {
    l.declare_json(borrow("partner", "north")).await?;
    l.declare(type_decl("invoice", vec![reference("partner", "partner")]))
        .await?;
    Ok(())
}

async fn a_borrowed_type_is_declared_and_a_reference_to_it_is_judged_by_the_shape_of_its_key(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    lake_with_invoice(&l).await?;
    // No record of `partner` exists here, and none is looked for.
    l.upsert("invoice", "i-1", json!({"partner": "p-404"}))
        .await?;
    // A composite key is not the one component the lender states.
    let head = store.head().await.must("reading the head")?;
    let said = try_upsert(
        l.cat.as_ref(),
        &l.own,
        "invoice",
        "i-2",
        json!({"partner": "a:b"}),
    )
    .await;
    refused_like(
        "a key of two components for a key of one",
        said,
        &json!({"code": "borrowed_key_shape", "field": "partner"}),
    )?;
    head_unmoved(store.as_ref(), head, "a reference of the wrong shape").await?;
    // The refusal names the declared shape, and a number is a finite one.
    l.declare_json(
        json!({"declare": "borrow", "name": "quote", "lender": "north",
        "key": [{"name": "n", "kind": "number"}, {"name": "id", "kind": "text"}]}),
    )
    .await?;
    l.declare(type_decl("order", vec![reference("quote", "quote")]))
        .await?;
    for (what, key, shape) in [
        ("a key of one component for two", "7", true),
        ("a key whose number is NaN", "NaN:q", false),
        ("a key whose number is infinite", "inf:q", false),
    ] {
        let said = try_upsert(
            l.cat.as_ref(),
            &l.own,
            "order",
            "o-1",
            json!({"quote": key}),
        )
        .await;
        let mut want = json!({"code": "borrowed_key_shape", "field": "quote"});
        if shape {
            want["shape"] = json!("(number, text)");
        }
        refused_like(what, said, &want)?;
    }
    l.upsert("order", "o-2", json!({"quote": "7.5:q"})).await?;
    refused_like(
        "a borrow of a name an own type holds",
        l.cat
            .declare(
                &l.own,
                serde_json::from_value(borrow("invoice", "north"))
                    .doing("the declaration does not read")?,
            )
            .await,
        &json!({"code": "borrow_name_taken", "type": "invoice"}),
    )?;
    refused_like(
        "an own type under a borrowed name",
        l.try_declare(type_decl("partner", vec![field("n", StorageKind::Text)]))
            .await,
        &json!({"code": "borrow_name_taken", "type": "partner"}),
    )
}

async fn a_reference_across_lakes_is_found_by_equality_and_membership_only(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    lake_with_invoice(&l).await?;
    for (k, p) in [("i-1", "p-1"), ("i-2", "p-2"), ("i-3", "p-3")] {
        l.upsert("invoice", k, json!({"partner": p})).await?;
    }
    for (filter, want) in [("partner = 'p-2'", 1), ("partner in ('p-1', 'p-3')", 2)] {
        let got = all_found(l.cat.as_ref(), &l.own, "invoice", find_where(filter)).await?;
        ensure!(
            got.len() == want,
            "`{filter}` found {} records; it must find {want}",
            got.len()
        );
    }
    let refused = json!({"code": "borrowed_order", "field": "partner"});
    for filter in ["partner > 'p-1'", "starts_with(partner, 'p')"] {
        refused_like(
            filter,
            l.cat
                .find(&l.own, &"invoice".into(), find_where(filter))
                .await,
            &refused,
        )?;
    }
    let ordered = Find {
        order_by: vec![order("partner", OrderBy::Value, Direction::Asc)],
        ..Find::default()
    };
    refused_like(
        "an order by the reference",
        l.cat.find(&l.own, &"invoice".into(), ordered).await,
        &refused,
    )
}

async fn a_declaration_that_steps_through_a_reference_across_lakes_is_refused_naming_the_field(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    lake_with_invoice(&l).await?;
    let head = store.head().await.must("reading the head")?;
    let through = json!({"code": "steps_into_reference", "field": "partner"});
    let on_field = json!({"code": "borrowed_reference", "field": "partner", "type": "partner"});

    let mut keyed = type_decl("keyed", vec![reference("partner", "partner")]);
    keyed.key = vec!["partner".into()];
    let mut computed = type_decl("computed", vec![reference("partner", "partner")]);
    computed.fields.push(derived(
        "far",
        StorageKind::Text,
        "partner.name",
        &["partner"],
    ));
    let on_relation = json!({"code": "borrowed_reference", "field": "partner", "type": "partner"});
    let mut relation = type_decl("related", vec![reference("partner", "partner")]);
    relation.relations = vec![RelationDecl {
        name: "of_partner".into(),
        target: "partner".into(),
        via: Some("partner".into()),
        ..RelationDecl::default()
    }];
    for (what, t, case) in [
        ("a key of the reference", keyed, &on_field),
        (
            "a field computed from a path through it",
            computed,
            &through,
        ),
        ("a relation to a borrowed type", relation, &on_relation),
        (
            "a kept view grouped by it",
            view_of(
                "by_partner",
                "invoice",
                &["partner"],
                vec![reference("partner", "partner")],
                &[],
            ),
            &on_field,
        ),
    ] {
        refused_like(what, l.try_declare(t).await, case)?;
        head_unmoved(store.as_ref(), head, what).await?;
    }
    for (what, d) in [
        (
            "a set filtered by a path through it",
            object_set_on("far", "invoice", "partner.name = 'x'"),
        ),
        (
            "a trigger conditioned on a path through it",
            trigger_on("far", "invoice", Some("partner.name = 'x'")),
        ),
    ] {
        refused_like(what, l.cat.declare(&l.own, d).await, &through)?;
        head_unmoved(store.as_ref(), head, what).await?;
    }
    let ordered = json!({"code": "borrowed_order", "field": "partner"});
    let mut kept = view_of(
        "by_kind",
        "bill",
        &["kind"],
        vec![field("kind", StorageKind::Text)],
        &[],
    );
    if let Some(v) = kept.view.as_mut() {
        v.r#where = Some("partner > 'x'".into());
    }
    l.declare(type_decl(
        "bill",
        vec![
            reference("partner", "partner"),
            field("kind", StorageKind::Text),
        ],
    ))
    .await?;
    let head = store.head().await.must("reading the head")?;
    for (what, d) in [
        (
            "a set filtered by an order over it",
            object_set_on("ordered", "invoice", "partner > 'x'"),
        ),
        (
            "a trigger conditioned on an order over it",
            trigger_on("ordered", "invoice", Some("partner > 'x'")),
        ),
        (
            "a kept view filtered by an order over it",
            Declaration::Type(kept),
        ),
    ] {
        refused_like(what, l.cat.declare(&l.own, d).await, &ordered)?;
        head_unmoved(store.as_ref(), head, what).await?;
    }
    Ok(())
}

async fn a_pattern_and_a_walk_that_order_a_reference_across_lakes_are_refused_naming_the_field(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    lake_with_invoice(&l).await?;
    let mut ledger = type_decl("ledger", vec![field("n", StorageKind::Text)]);
    ledger.relations = vec![RelationDecl {
        name: "bills".into(),
        target: "invoice".into(),
        ..RelationDecl::default()
    }];
    l.declare(ledger).await?;
    l.upsert("ledger", "l-1", json!({"n": "a"})).await?;
    l.upsert("invoice", "i-1", json!({"partner": "p-1"}))
        .await?;
    let refused = json!({"code": "borrowed_order", "field": "partner"});
    for filter in ["partner > 'p-0'", "starts_with(partner, 'p')"] {
        let mut start = pattern("invoice", None, Vec::new(), Projection::default());
        start.start.filter = Some(filter.into());
        refused_like(
            &format!("a pattern starting where {filter}"),
            l.cat.query(&l.own, start).await,
            &refused,
        )?;
        let mut hop = step("bills", Walk::Out);
        hop.filter = Some(filter.into());
        let walk = pattern("ledger", Some("l-1"), vec![hop], Projection::default());
        refused_like(
            &format!("a walk keeping where {filter}"),
            l.cat.query(&l.own, walk).await,
            &refused,
        )?;
    }
    for dir in [Direction::Asc, Direction::Desc] {
        let mut by = pattern("invoice", None, Vec::new(), Projection::default());
        by.order_by = vec![order("invoice.partner", OrderBy::Value, dir)];
        refused_like("a pattern ordered", l.cat.query(&l.own, by).await, &refused)?;
    }
    let mut equal = pattern("invoice", None, Vec::new(), Projection::default());
    equal.start.filter = Some("partner = 'p-1'".into());
    l.cat
        .query(&l.own, equal)
        .await
        .must("a pattern by equality")?;
    Ok(())
}

async fn a_borrow_is_withdrawn_once_no_field_refers_to_it(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    lake_with_invoice(&l).await?;
    let head = store.head().await.must("reading the head")?;
    let withdraw = |kind: DeclarationKind, name: &str| {
        Declaration::Withdraw(Withdrawal {
            kind,
            name: name.into(),
        })
    };
    refused_like(
        "a borrow a field refers to",
        l.cat
            .declare(&l.own, withdraw(DeclarationKind::Borrow, "partner"))
            .await,
        &json!({"code": "withdrawn_in_use", "name": "partner"}),
    )?;
    head_unmoved(store.as_ref(), head, "a borrow in use").await?;
    l.cat
        .declare(&l.own, withdraw(DeclarationKind::Type, "invoice"))
        .await
        .must("withdrawing the type that refers to it")?;
    l.cat
        .declare(&l.own, withdraw(DeclarationKind::Borrow, "partner"))
        .await
        .must("withdrawing the borrow")?;
    l.declare(type_decl("partner", vec![field("n", StorageKind::Text)]))
        .await?;
    Ok(())
}

async fn a_grant_that_names_a_borrowed_type_is_refused_naming_the_type(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    lake_with_invoice(&l).await?;
    let mut grants = Grants {
        default: Access::Read,
        ..Grants::default()
    };
    grants.types.insert("partner".into(), TypeGrants::default());
    let who = principal(store.as_ref(), PrincipalKind::Agent, "grantee", grants);
    refused_like(
        "a grant that names the borrowed `partner`",
        l.cat.find(&who, &"invoice".into(), Find::default()).await,
        &json!({"code": "borrowed_grant", "type": "partner"}),
    )
}

async fn describe_lists_borrows_to_every_reader(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    lake_with_invoice(&l).await?;
    let who = |id, schema| {
        let grants = json!({"default": "read", "review": true, "schema": schema});
        super::only::holder(store.as_ref(), id, grants)
    };
    let (plain, schema) = (who("plain", false), who("designer", true));
    for p in [&plain, &schema] {
        let d = l.cat.describe(p, Default::default()).await;
        let borrows = d.must("describing")?.data.borrows;
        let names: Vec<_> = borrows.iter().map(|b| b.name.to_string()).collect();
        ensure!(
            names == ["partner"],
            "`describe` lists the borrow to `{}`: it listed {names:?}",
            p.id
        );
    }
    let stock: Declaration = serde_json::from_value(borrow("stock", "south"))
        .doing("the check's declaration does not read")?;
    let write = ProposedWrite::Declare {
        declarations: vec![stock],
        plan: None,
    };
    let proposed = l.cat.propose(&l.own, write, "later".into()).await;
    proposed.must("proposing a borrow")?;
    for (p, shown) in [(&plain, false), (&schema, true)] {
        let all = l.cat.proposals(p, ProposalFilter::default()).await;
        let all = all.must("listing proposals")?.data;
        let [entry] = all.as_slice() else {
            fail!(
                "the proposal is listed once to `{}`: it was {} times",
                p.id,
                all.len()
            );
        };
        let told = matches!(
            &entry.write,
            Some(ProposedWrite::Declare { declarations, .. })
                if matches!(declarations.as_slice(), [Declaration::Borrow(b)] if b.name.as_str() == "stock")
        );
        ensure!(
            told == shown && entry.more != shown,
            "the proposed borrow is told to `{}` only where it holds `schema`: told {told}, more {}",
            p.id,
            entry.more
        );
    }
    Ok(())
}

async fn an_own_read_of_a_borrowed_type_names_the_lender(store: Store) -> Held {
    use lakelands_api::error::Missing;
    let l = Lake::of(store.as_ref());
    lake_with_invoice(&l).await?;
    let partner = TypeName::from("partner");
    let borrowed = |what: &str, ty: &Result<(), lakelands_api::Error>| match ty {
        Err(lakelands_api::Error::NotFound {
            missing: Missing::Borrowed { ty, lender },
        }) if ty == "partner" && lender.as_str() == "north" => Ok(()),
        other => Err(Failure {
            message: format!(
                "{what} of a borrowed type: want `borrowed` naming `north`, got {other:?}"
            ),
        }),
    };
    let got = l.cat.get(&l.own, &partner, get_at("p-1", None)).await;
    borrowed("a get", &got.map(|_| ()))?;
    let got = l.cat.find(&l.own, &partner, Find::default()).await;
    borrowed("a find", &got.map(|_| ()))?;
    let got = l
        .cat
        .search(&l.own, searched("partner", SearchMode::lexical("x"), 5))
        .await;
    borrowed("a search", &got.map(|_| ()))?;
    let got = l
        .cat
        .query(
            &l.own,
            pattern("partner", None, vec![], Projection::default()),
        )
        .await;
    borrowed("a query", &got.map(|_| ()))?;
    // A name nobody declares is still no type.
    let got = l
        .cat
        .get(&l.own, &"nobody".into(), get_at("p-1", None))
        .await;
    ensure!(
        matches!(
            got,
            Err(lakelands_api::Error::NotFound {
                missing: Missing::Type { .. }
            })
        ),
        "an undeclared type: want `type`, got {got:?}"
    );
    Ok(())
}
