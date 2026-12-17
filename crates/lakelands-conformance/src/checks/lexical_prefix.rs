//! A lexical search with `prefix_last` matches the last word of its text
//! as the beginning of a word too, for a caller searching as the operator
//! types (`docs/decisions/025-full-text-match-sets-are-the-same-on-every-engine.md`).

use super::only::{de, holder};
use crate::fixture::{doors, owner};
use crate::prelude::*;

check!(
    PREFIX_LAST = the_last_word_matches_as_a_prefix_where_asked,
    "025: with `prefix_last` the last word of a lexical search, two characters or more, also matches the words it begins, below a record holding the word itself, its span the whole word; without it, and before the last word, only whole words match"
);

check!(
    PREFIX_LAST_TOLD = a_prefix_search_reads_only_the_words_its_reader_is_told,
    "025 and 006: a search with `prefix_last` matches no word of a field its reader is not told, at the head and with `text_as_of`, and its spans lie in the text of the position"
);

/// `contact`: a `doc` and a searchable `name` and `note`, in no language
/// unless one is given.
fn contact(language: Option<&str>) -> TypeDecl {
    let fields = vec![
        field("doc", StorageKind::Text),
        searchable("name"),
        searchable("note"),
    ];
    TypeDecl {
        language: language.map(str::to_owned),
        ..type_decl("contact", fields)
    }
}

async fn contacts(l: &Lake, language: Option<&str>, rows: &[(&str, Value)]) -> Held {
    l.declare(contact(language)).await?;
    for (key, fields) in rows {
        l.upsert("contact", key, fields.clone()).await?;
    }
    Ok(())
}

/// `who`'s lexical search of `contact` for `text`, with `more` among the
/// request's members, read from JSON as a client sends it: each hit's key,
/// its score and its matched spans.
async fn asked(
    store: &dyn LakeStore,
    who: &Principal,
    text: &str,
    more: Value,
) -> Result<Vec<(String, f64, String)>, Failure> {
    let mut request = json!({"type": "contact", "mode": "lexical", "text": text, "matches": true});
    if let (Some(r), Value::Object(more)) = (request.as_object_mut(), more) {
        r.extend(more);
    }
    let what = format!("`{}` searching {request}", who.id);
    let asked: Search = de(request);
    let hits = doors(store).search(who, asked).await.must(&what)?.data;
    Ok((hits.hits.iter())
        .map(|h| {
            let spans = h.matches.iter().flat_map(|(f, m)| {
                let span =
                    move |s: &lakelands_api::query::Span| format!("{f}@{}-{}", s.start, s.end);
                m.spans.iter().map(span)
            });
            let spans: Vec<String> = spans.collect();
            (h.record.key.0.clone(), h.score, spans.join(" "))
        })
        .collect())
}

/// Each hit's key and spans, best first.
fn found(hits: &[(String, f64, String)]) -> String {
    let hit = |(k, _, s): &(String, f64, String)| format!("{k}:{s}");
    hits.iter().map(hit).collect::<Vec<_>>().join(" / ")
}

async fn the_last_word_matches_as_a_prefix_where_asked(store: Store) -> Held {
    let s = store.as_ref();
    let l = Lake::of(s);
    let rows = [
        ("anna", json!({"name": "Anna Becker"})),
        ("erika", json!({"name": "Erika Mustermann"})),
        ("longer", json!({"note": "Tobias"})),
        ("whole", json!({"note": "Tobi"})),
    ];
    contacts(&l, None, &rows).await?;
    let own = owner(s);
    let on = || json!({"prefix_last": true});
    let mut wrong = Vec::new();
    for (text, more, want) in [
        ("An", json!({}), ""),
        ("Muster", json!({}), ""),
        ("An", json!({"prefix_last": false}), ""),
        ("An", on(), "anna:name@0-4"),
        ("Muster", on(), "erika:name@6-16"),
        ("A", on(), ""),
        ("Muster Anna", on(), "anna:name@0-4"),
        ("Muster An", on(), "anna:name@0-4"),
        ("Tobi", on(), "whole:note@0-4 / longer:note@0-6"),
    ] {
        let got = found(&asked(s, &own, text, more.clone()).await?);
        if got != want {
            wrong.push(format!("{text:?} {more} found {got:?}, not {want:?}"));
        }
    }
    ensure!(wrong.is_empty(), "{wrong:?}");
    let tobi = asked(s, &own, "Tobi", on()).await?;
    ensure!(
        tobi.len() == 2 && tobi[0].1 > tobi[1].1,
        "the record holding the word ranks above the one it only begins, both in a note of one word: {tobi:?}"
    );
    // A stemmed match stays one, and the prefix is of the word as written.
    let l = Lake::of(s);
    let rows = [("ran", json!({"note": "running"}))];
    contacts(&l, Some("en"), &rows).await?;
    for (text, want) in [("runs", "ran:note@0-7"), ("ru", "ran:note@0-7")] {
        let got = found(&asked(s, &own, text, on()).await?);
        ensure!(
            got == want,
            "in English {text:?} found {got:?}, not {want:?}"
        );
    }
    // And spelled as the index spells letters: German indexes `ß` as `ss`.
    let l = Lake::of(s);
    let rows = [("g", json!({"name": "Großmann"}))];
    contacts(&l, Some("de"), &rows).await?;
    for (text, want) in [("Groß", "g:name@0-8"), ("Großman", "g:name@0-8"), ("ß", "")] {
        let got = found(&asked(s, &own, text, on()).await?);
        ensure!(
            got == want,
            "in German {text:?} found {got:?}, not {want:?}"
        );
    }
    Ok(())
}

async fn a_prefix_search_reads_only_the_words_its_reader_is_told(store: Store) -> Held {
    let s = store.as_ref();
    let l = Lake::of(s);
    let rows = [
        ("c1", json!({"doc": "secret", "name": "Anton"})),
        ("c2", json!({"doc": "open", "name": "Anna"})),
    ];
    contacts(&l, None, &rows).await?;
    let hide = json!([{"field": "doc", "values": ["secret"], "fields": {"name": "none"}}]);
    let grants = json!({"default": "read", "types": {"contact": {"hide_where": hide}}});
    let bea = holder(s, "bea", grants);
    let own = owner(s);
    let then = s.head().await.must("reading the head")?;
    l.upsert("contact", "c2", json!({"name": "Berta"})).await?;
    let on = || json!({"prefix_last": true});
    let dated = || json!({"prefix_last": true, "as_of": then.0, "text_as_of": true, "where": "doc = 'open'"});
    let mut wrong = Vec::new();
    for (who, text, more, want) in [
        (&bea, "An", on(), ""),
        (&bea, "Be", on(), "c2:name@0-5"),
        (&bea, "An", dated(), "c2:name@0-4"),
        (&own, "Ant", on(), "c1:name@0-5"),
        (&own, "Ann", dated(), "c2:name@0-4"),
    ] {
        let got = found(&asked(s, who, text, more.clone()).await?);
        if got != want {
            wrong.push(format!(
                "`{}` {text:?} {more} found {got:?}, not {want:?}",
                who.id
            ));
        }
    }
    ensure!(wrong.is_empty(), "{wrong:?}");
    Ok(())
}
