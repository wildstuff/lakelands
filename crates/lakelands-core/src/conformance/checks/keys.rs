//! A record's key and its key fields say the same thing
//! (`docs/log-format.md` §2.3).
//!
//! A type that declares key fields keys its records by their values:
//! each value's JSON string form, `%` and `:` percent-encoded, joined by
//! `:`. A writer may give the key, the key fields, or both; a key that
//! disagrees with its key fields is refused, and a record created by its
//! key alone gets its key fields from it. One more component, `#<n>`, keys
//! the n-th record with the same key field values apart.

use crate::conformance::fixture::{order, source_record, sourced};
use crate::conformance::prelude::*;

check!(
    KEY_AND_KEY_FIELDS_AGREE = a_key_that_disagrees_with_its_key_fields_is_refused,
    "the log format: a record's key is its key fields' values joined by `:`; a write that says otherwise is refused and appends nothing"
);

check!(
    KEY_FIELDS_FROM_THE_KEY = a_record_created_by_its_key_alone_gets_its_key_fields,
    "the log format: a writer may give only the key; the key fields are read from its components"
);

check!(
    AN_OCCURRENCE_KEYS_A_REPEAT_APART = an_occurrence_keys_a_repeat_of_the_same_key_fields_apart,
    "the log format: a key may end in one more component `#<n>`, n at least 2; the records it keys apart hold the same key field values, each its own"
);

check!(
    AN_OCCURRENCE_IS_FOUND_BY_ITS_TEXT = a_where_on_a_text_key_answers_every_occurrence_of_the_text,
    "057 and the log format: of a type keyed by one text field, a `where` on the field answers every occurrence of the text, ordered, counted as listed, and as of an earlier position"
);

check!(
    A_MIGRATION_KEEPS_AN_OCCURRENCE =
        a_migration_that_keeps_the_key_leaves_every_occurrence_at_its_key,
    "027 and the log format: a migration that leaves the key as declared moves no occurrence and finds no collision between a record and its repeats"
);

fn keyed() -> lakelands_api::ontology::TypeDecl {
    let mut t = type_decl(
        "line",
        vec![
            field("invoice", StorageKind::Text),
            field("n", StorageKind::Number),
            field("note", StorageKind::Text),
        ],
    );
    t.key = vec![FieldName::from("invoice"), FieldName::from("n")];
    t
}

async fn a_key_that_disagrees_with_its_key_fields_is_refused(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(keyed()).await?;
    l.upsert(
        "line",
        "INV%3A7%251:2",
        json!({"invoice": "INV:7%1", "n": 2, "note": "a"}),
    )
    .await?;
    // An occurrence is accepted, so what follows is refused for its shape.
    l.upsert(
        "line",
        "INV%3A7%251:2:#10",
        json!({"invoice": "INV:7%1", "n": 2}),
    )
    .await?;

    let mut keys = vec!["INV%3A7%251:3".to_owned(), "INV%3A7%251:3:#2".to_owned()];
    for suffix in [
        "#1", "#0", "#02", "#x", "#", "#-2", "#+2", "#2.0", "2", "#2:#3",
    ] {
        keys.push(format!("INV%3A7%251:2:{suffix}"));
    }
    for key in &keys {
        // With the key fields beside it, and by the key alone.
        for fields in [json!({"invoice": "INV:7%1", "n": 2}), json!({"note": "b"})] {
            let alone = fields.get("n").is_none();
            // By the key alone, `…:3` and `…:3:#2` make their own fields.
            if alone && key.starts_with("INV%3A7%251:3") {
                continue;
            }
            refused_as_invalid(store.as_ref(), &l, key, fields).await?;
        }
    }
    Ok(())
}

async fn refused_as_invalid(store: &dyn LakeStore, l: &Lake, key: &str, fields: Value) -> Held {
    let what = format!("writing `line` `{key}` with {fields}");
    let before = store.head().await.must("reading the head")?;
    let err = l
        .cat
        .upsert(
            &l.own,
            &TypeName::from("line"),
            &key.into(),
            patch(fields),
            Default::default(),
        )
        .await
        .must_fail(&what)?;
    ensure!(
        matches!(reason(&err), Some(Refusal::Invalid(..))),
        "{what} must be refused as invalid; it failed with {err:?}"
    );
    head_unmoved(store, before, &what).await
}

async fn a_record_created_by_its_key_alone_gets_its_key_fields(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(keyed()).await?;
    l.upsert("line", "INV%3A9:4", json!({"note": "from the key"}))
        .await?;
    let r = l.read("line", "INV%3A9:4").await?;
    ensure!(
        value(&r, "invoice") == Some(&json!("INV:9")) && value(&r, "n") == Some(&json!(4)),
        "a record created by the key `INV%3A9:4` must hold invoice = \"INV:9\" and n = 4; it holds {:?}",
        r.fields
    );
    l.upsert("line", "INV%3A9:4:#3", json!({"note": "the third"}))
        .await?;
    let third = l.read("line", "INV%3A9:4:#3").await?;
    ensure!(
        value(&third, "invoice") == Some(&json!("INV:9")) && value(&third, "n") == Some(&json!(4)),
        "a record created by the key `INV%3A9:4:#3` must hold invoice = \"INV:9\" and n = 4; it holds {:?}",
        third.fields
    );
    Ok(())
}

/// The key and `note` of each of `keys`, as read, where it holds the key
/// fields `INV` and 7.
async fn notes(l: &Lake, keys: &[&str]) -> Result<Vec<Value>, Failure> {
    let mut out = Vec::new();
    for key in keys {
        let r = l.read("line", key).await?;
        ensure!(
            value(&r, "invoice") == Some(&json!("INV")) && value(&r, "n") == Some(&json!(7)),
            "`{key}` must hold invoice = \"INV\" and n = 7; it holds {:?}",
            r.fields
        );
        out.push(value(&r, "note").cloned().unwrap_or_default());
    }
    Ok(out)
}

const REPEATS: [&str; 3] = ["INV:7", "INV:7:#2", "INV:7:#100000000000000000000"];

async fn repeated(l: &Lake) -> Held {
    l.declare(keyed()).await?;
    for (key, note) in REPEATS.iter().zip(["first", "second", "last"]) {
        let fields = json!({"invoice": "INV", "n": 7, "note": note});
        l.upsert("line", key, fields).await?;
    }
    Ok(())
}

async fn an_occurrence_keys_a_repeat_of_the_same_key_fields_apart(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    repeated(&l).await?;
    l.upsert("line", "INV:7:#2", json!({"note": "second, again"}))
        .await?;
    let got = notes(&l, &REPEATS).await?;
    ensure!(
        got == ["first", "second, again", "last"],
        "each occurrence is its own record; the notes read {got:?}"
    );
    Ok(())
}

async fn a_where_on_a_text_key_answers_every_occurrence_of_the_text(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let fields = vec![
        sourced("id", StorageKind::Text),
        sourced("n", StorageKind::Number),
    ];
    let code = TypeDecl {
        key: vec!["id".into()],
        ..type_decl("code", fields)
    };
    l.declare(code).await?;
    // `#2` is a text like any other; `a#` and `a:#2` as a text are not `a`.
    let records = [
        ("a", "a", 1),
        ("a:#2", "a", 2),
        ("a:#30", "a", 3),
        ("a#", "a#", 4),
        ("a%3A#2", "a:#2", 5),
        ("#2", "#2", 6),
        ("#2:#2", "#2", 7),
    ];
    let put =
        |(key, id, n): (&str, &str, u64)| source_record("code", key, json!({"id": id, "n": n}));
    l.ingest("crm", records.into_iter().map(put).collect())
        .await
        .must("ingesting the codes")?;
    let before = store.head().await.must("reading the head")?;
    l.retire("code", "a:#2").await?;
    for (filter, as_of, want) in [
        ("id = 'a'", None, vec![1, 3]),
        ("id = 'a'", Some(before), vec![1, 2, 3]),
        ("id = 'a:#2'", None, vec![5]),
        ("id = '#2'", None, vec![6, 7]),
        ("id in ('a', '#2', 'absent')", None, vec![1, 3, 6, 7]),
        ("id = 'a' and n > 1", Some(before), vec![2, 3]),
    ] {
        let find = Find {
            total: true,
            at: read_at(as_of),
            order_by: vec![order("n", OrderBy::Value, Direction::Asc)],
            ..find_where(filter)
        };
        let found = l.cat.find(&l.own, &TypeName::from("code"), find).await;
        let Found::Records { rows, total, .. } = found.must(filter)?.data else {
            return Err(Failure::new(format!("`{filter}` answered groups")));
        };
        let got: Vec<u64> = rows
            .iter()
            .map(|r| r.fields["n"].as_u64().unwrap_or(0))
            .collect();
        ensure!(
            got == want && total == Some(want.len() as u64),
            "`{filter}` as of {as_of:?} answered {got:?}, counted {total:?}; wanted {want:?}"
        );
    }
    Ok(())
}

async fn a_migration_that_keeps_the_key_leaves_every_occurrence_at_its_key(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    repeated(&l).await?;
    let mut to = keyed();
    to.fields.push(field("more", StorageKind::Text));
    l.migrate(to).await?;
    let got = notes(&l, &REPEATS).await?;
    ensure!(
        got == ["first", "second", "last"],
        "the migration leaves each occurrence; the notes read {got:?}"
    );
    Ok(())
}
