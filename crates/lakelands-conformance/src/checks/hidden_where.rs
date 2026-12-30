//! A field may be hidden on only the records a condition selects
//! (`docs/decisions/006-grants-not-roles.md`).
//!
//! A grant's `hide_where` lowers fields on the records whose field `G`
//! holds one of its values. Every read is evaluated over the record as
//! its reader is told it: on a selected record a lowered field, and what
//! is built from it, is absent or masked, at every door.

use lakelands_api::ontology::StorageKind::{Number, Text};
use lakelands_api::write::{Change, ChangeTo, Outcome, ProposedWrite, ValueTypeMigration};

use super::only::{de, finds, get, hit_keys, holder};
use super::quarantine::{fed, kept};
use crate::fixture::{derived, reference, source_record, sourced, step};
use crate::prelude::*;

check! { HIDDEN_NOT_ANSWERED = a_field_hidden_where_a_condition_holds_is_not_answered_on_those_records, "006: a field a grant's `hide_where` lowers to `none` is not answered on a record whose condition field holds one of its values, nor is a derived field built from it; one lowered to `masked` is named masked there; on any other record the type's access stands" }
check! { HIDDEN_NOT_TOLD = a_field_hidden_where_a_condition_holds_tells_nothing_through_a_filter_order_or_aggregate, "006: a `where`, an order, a total and a measure over a field hidden on the selected records read it there as null, and a filter over a field no hiding lowers still answers those records" }
check! { HIDDEN_NO_LEXICAL = a_field_hidden_where_a_condition_holds_brings_no_lexical_match_or_rank, "006 and 025: a lexical search, over every searchable field or over the hidden one named, matches a selected record through no hidden field, and the records it is told rank as they would without it: a selected record matched through another field scores as a twin that holds no hidden field" }
check! { HIDDEN_NO_VECTOR = a_vector_built_from_a_field_hidden_where_a_condition_holds_brings_no_hit, "006 and 078: a vector hidden on the selected records brings none of them as a candidate of a vector search, and a hybrid search fuses the axes as told, so a record ranks among the vectors its reader is told" }
check! { HIDDEN_VIEW = a_view_reading_a_field_hidden_where_a_condition_holds_is_computed_from_what_is_told, "006 and 049: a view whose measure reads a field hidden on the selected records answers their holder, kept or not, the measure over the records as told, and the owner as kept" }
check! { HIDDEN_NOT_WRITTEN = a_field_hidden_where_a_condition_holds_is_not_written_on_those_records, "006 and 012: a write of a field hidden on the record it writes, selected before the write or after it, is refused whole as not granted, naming the field, to a writer that writes it on every other record, appending nothing; a write of other fields of the record is made" }
check! { HIDING_UNAPPLIED = a_hiding_on_a_field_its_holder_may_not_read_is_not_applied, "006: a hiding whose condition field its holder may not read, or that lowers its own condition field, a key field or one its `only` names, or that is held on a view, refuses `get`, `find` and `search` of the type as invalid, naming the type and never the field; a view that reads such a type is computed with every field the hiding names hidden on every record" }
check! { HIDDEN_DESCRIBED = describe_tells_the_holder_where_a_field_is_hidden, "006: `describe_type` tells the holder of a hiding each field it lowers, and what is built from it, with the condition field and its values, the field's access kept as the type gives it, and a schema hash of its own; a reader without the hiding is told none" }
check! { HIDDEN_AS_OF = a_read_as_of_a_position_judges_a_hiding_by_the_condition_then, "006: a read as of a position selects a record by its condition field then, so a record selected since is answered its field as of before and not at the head; the hiding follows a rename of its condition field" }
check! { HIDDEN_VALUE_RENAMED = a_hiding_follows_its_values_through_a_value_types_renames, "006, 085 and 109: a hiding that names a value of its condition field selects the records that hold it under the name a value type's migration gave it, before the rename and after, whichever of the two names it gives, a record written since included: `get`, `find`, a pattern query and a lexical search as of before the rename and at the head, and the listing of a write proposed before it, answer its holder no hidden field there, and every other record whole; a quarantined row and a proposed new record, whose values stay as they were sent, are selected by the values the hiding stands for where they were sent and at the head, a field renamed before or after included" }
check! { HIDDEN_NAME_REUSED = a_hiding_holds_the_field_that_bears_a_name_it_gives_again, "006: a hiding by a name that a field has borne and another bears now, as its condition field or as one it lowers, holds both, at the head and in `describe_type`; as of a position before the second is declared it holds the first alone; a record neither selects is answered whole" }
check! { HIDDEN_SEARCH_AS_OF = a_search_as_of_a_position_matches_no_field_hidden_on_a_record_selected_then, "006 and 025: a search as of a position, lexical or by vector, reaches no field on a record its condition field selects there or at the head: it is neither matched nor ranked by one, named in its matches or answered it, before the record was selected and after, its fields and its link type renamed since; every other record is found and answered as at any position" }
check! { HIDDEN_RERANKED = a_reranked_window_neither_ranks_nor_reranks_by_a_field_hidden_where_a_condition_holds, "006 and 067: a hybrid search with `rerank` ranks a selected record in its first stage and its second by its fields as told: it scores as a twin that holds no hidden field, is answered and named in its matches without it, and is handed the reranker without its text; its other fields still rank it" }
check! { HIDDEN_NO_EDGE = an_edge_built_from_a_field_hidden_where_a_condition_holds_is_not_walked_there, "006 and 044: a walk over a relation derived from a field hidden on the selected records, or carried by a reference field hidden there, crosses no edge of a selected record, out or in; on any other record the edge stands" }
check! { HIDDEN_PROPOSED = a_proposal_over_a_field_hidden_where_a_condition_holds_is_decided_as_told, "006 and 013: a reviewer holding a hiding is listed a proposed write of a selected record without the hidden fields in its patch, and its accept is refused not granted, appending nothing, the proposal pending; one on any other record is listed whole and accepted" }
check! { HIDDEN_CALL_THEN = a_call_proposed_while_an_input_was_hidden_is_listed_in_part, "006 and 064: a call proposed while a hiding lowered an input of it on its record is listed in part to the hiding's holder, pending and decided, though the record is selected no longer; one proposed since is listed it whole, and a reviewer without the hiding is listed both whole; of a `head_only` type, which keeps no past, any call whose record was written since is listed the holder in part (137)" }
check! { CALL_AS_DECLARED = a_call_is_judged_by_its_declarations_when_it_was_proposed, "064: a call made of an input its reviewer is not told is listed them in part, pending and decided, refused their accept and open to their reject, also once its function and its field are declared without that input, and where they are so declared between the read it was made of and its proposal; so is one made of a reference to a type the reviewer is shown nothing of, or whose key it is not told, where the reference is removed in between, or its record rewritten and the type opened", embedding }
check! { CALL_UNRELATED = a_call_is_whole_to_a_reviewer_not_told_a_field_it_does_not_read, "064: a reviewer not told a field of the type that a call neither reads nor computes is listed the call whole and may accept it, one over erasable values too", reopens }
check! { HIDDEN_CHANGED = a_change_to_records_over_a_field_hidden_where_a_condition_holds_tells_nothing_of_it, "006 and 081: a change to records whose condition reads a field hidden on the selected records reads it there as null, so their value of it neither selects them nor moves the plan's id; one that sets a field hidden on a record it selects is told refused not granted for that record and refuses its `enact` whole, appending nothing" }
check! { HIDDEN_QUERY_ORDER = a_query_orders_records_by_a_field_hidden_where_a_condition_holds_as_told, "006: a pattern query ordered by a field hidden or masked on the selected records orders them by it as told, as `find` orders them, and never by the value they hold" }
check! { HIDDEN_NOT_REACTED = a_write_or_call_on_a_selected_record_tells_nothing_of_a_field_hidden_there, "006 and 024: a write's answer to the holder of a hiding names no trigger fired, nor object set joined or left, whose condition reads a field the hiding lowers; and a verb that reads such a field is refused not granted where it reads it on a selected record, its own or one across a reference, its `requires` holding or not, appending nothing, and at an accept the reviewer's hidings are asked too, also of the fields a constraint judging the write reads" }

/// `chunk` with the condition field `doc`, the text `body`, the derived
/// `echo` of it, a number `n` and a vector `v`: k1 (open, taxi rome, 1),
/// k2 (secret, taxi paris, 2), k3 (open, hotel, 3). Answers the head.
async fn chunks(l: &Lake) -> Result<Position, Failure> {
    l.declare(chunk("doc")).await?;
    let mut head = Position::GENESIS;
    for (key, doc, body, n, v) in [
        ("k1", "open", "taxi rome", 1, [1.0, 0.0]),
        ("k2", "secret", "taxi paris", 2, [1.0, 0.1]),
        ("k3", "open", "hotel", 3, [0.0, 1.0]),
    ] {
        let fields = json!({"doc": doc, "body": body, "n": n, "v": v});
        head = l.upsert("chunk", key, fields).await?.position();
    }
    Ok(head)
}

/// `chunk` as [`chunks`] declares it, its condition field named `doc`.
fn chunk(doc: &str) -> lakelands_api::ontology::TypeDecl {
    let fields = vec![
        field(doc, Text),
        searchable("body"),
        derived("echo", Text, "body", &["body"]),
        field("n", Number),
        vector("v", 2),
    ];
    type_decl("chunk", fields)
}

/// `ann` reads every record, with `access` on `chunk`, and on a `secret`
/// chunk reads neither `body` nor `v`, and `n` masked; `hiding` adds to
/// the hiding.
fn ann(store: &dyn LakeStore, access: &str, hiding: Value) -> Principal {
    let mut hide = json!({"field": "doc", "values": ["secret"],
                          "fields": {"body": "none", "v": "none", "n": "masked"}});
    if let (Some(h), Value::Object(more)) = (hide.as_object_mut(), hiding) {
        h.extend(more);
    }
    let chunk = json!({"default": access, "hide_where": [hide]});
    let grants = json!({"default": "read", "restricted": true, "types": {"chunk": chunk}});
    holder(store, "ann", grants)
}

/// The fields a record is answered, and those named masked.
fn told(r: &lakelands_api::Record) -> String {
    let fields: Vec<&str> = r.fields.keys().map(|f| f.as_str()).collect();
    let masked: Vec<&str> = r.masked.iter().map(|f| f.as_str()).collect();
    format!("{} masked={}", fields.join(" "), masked.join(" "))
}

async fn a_field_hidden_where_a_condition_holds_is_not_answered_on_those_records(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let ann = ann(store.as_ref(), "read", json!({}));
    let mut wrong = Vec::new();
    for (key, want) in [("k1", "body doc echo n v masked="), ("k2", "doc masked=n")] {
        let r = get(&l, &ann, "chunk", key, None).await;
        let said = told(&r.must(&format!("ann's `get` of `{key}`"))?.data);
        if said != want {
            wrong.push(format!("`{key}`: `{said}`, not `{want}`"));
        }
    }
    let ty = TypeName::from("chunk");
    let found = l
        .cat
        .find(&ann, &ty, de(json!({})))
        .await
        .must("ann's `find` of `chunk`")?
        .data;
    let lakelands_api::read::Found::Records { rows, .. } = &found else {
        fail!("a find of records answered {found:?}");
    };
    let rows: Vec<String> = rows
        .iter()
        .map(|r| format!("{}: {}", r.key, told(r)))
        .collect();
    let want = [
        "k1: body doc echo n v masked=",
        "k2: doc masked=n",
        "k3: body doc echo n v masked=",
    ];
    if rows != want {
        wrong.push(format!("the find: {rows:?}, not {want:?}"));
    }
    ensure!(
        wrong.is_empty(),
        "ann must not be answered what is hidden on a secret chunk: {wrong:?}"
    );
    Ok(())
}

const TOLD: &str = r#"
    chunk | a filter on the hidden field | {"where": "body = 'taxi paris'", "aggregate": {"measures": [{"name": "c", "func": "count"}]}} | c=0
    chunk | a filter on what is built from it | {"where": "echo = 'taxi paris'", "aggregate": {"measures": [{"name": "c", "func": "count"}]}} | c=0
    chunk | a filter on a masked field | {"where": "n = 2", "aggregate": {"measures": [{"name": "c", "func": "count"}]}} | c=0
    chunk | a filter on the condition | {"where": "doc = 'secret'"} | k2
    chunk | a filter on another field | {"where": "n > 1 or doc = 'secret'"} | k2 k3
    chunk | an order | {"order_by": [{"field": "body", "dir": "desc"}], "where": "body != ''"} | k1 k3
    chunk | a total | {"where": "body != ''", "total": true} | k1 k3 total=2
    chunk | a sum | {"aggregate": {"measures": [{"name": "s", "func": "sum", "field": "n"}]}} | s=4
    chunk | a count of the field | {"aggregate": {"measures": [{"name": "c", "func": "count", "field": "body"}]}} | c=2
"#;

async fn a_field_hidden_where_a_condition_holds_tells_nothing_through_a_filter_order_or_aggregate(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let ann = ann(store.as_ref(), "read", json!({}));
    finds(&l, &ann, TOLD, Position::GENESIS).await
}

/// `who`'s search of `chunk`, `asked` its JSON.
async fn search(l: &Lake, who: &Principal, asked: Value) -> Result<Hits, Failure> {
    let mut s = asked;
    s["type"] = json!("chunk");
    let what = format!("{}'s search {s}", who.id);
    Ok(l.cat.search(who, de(s)).await.must(&what)?.data)
}

/// The keys of each search of `rows`, one a line `what | search | keys`,
/// that `who` is not answered as its line says.
async fn searches(l: &Lake, who: &Principal, rows: &str) -> Result<Vec<String>, Failure> {
    let mut wrong = Vec::new();
    for row in rows.lines().map(str::trim).filter(|r| !r.is_empty()) {
        let [what, asked, want] = row.split('|').map(str::trim).collect::<Vec<_>>()[..] else {
            panic!("a row is three cells: {row}");
        };
        let hits = search(l, who, serde_json::from_str(asked).expect("a search reads")).await?;
        if hit_keys(&hits) != want.trim() {
            wrong.push(format!("{what}: `{}`, not `{want}`", hit_keys(&hits)));
        }
    }
    Ok(wrong)
}

const LEXICAL: &str = r#"
    every field | {"mode": "lexical", "text": "taxi"} | k1
    the hidden field | {"mode": "lexical", "text": "taxi", "fields": ["body"]} | k1
    a word only it holds | {"mode": "lexical", "text": "paris"} |
    the condition | {"mode": "lexical", "text": "secret"} |
"#;

async fn a_field_hidden_where_a_condition_holds_brings_no_lexical_match_or_rank(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let ann = ann(store.as_ref(), "read", json!({}));
    let mut wrong = searches(&l, &ann, LEXICAL).await?;
    // The owner is told k2 and finds it; k1 scores to each as the one
    // function does over the chunks as told, to ann k2 holding no body.
    let asked = json!({"mode": "lexical", "text": "taxi"});
    let (mine, theirs) = (
        search(&l, &l.own, asked.clone()).await?,
        search(&l, &ann, asked).await?,
    );
    if hit_keys(&mine) != "k1 k2" {
        wrong.push(format!("the owner's: `{}`", hit_keys(&mine)));
    }
    let score = |h: &Hits| {
        h.hits
            .iter()
            .find(|h| h.record.key.as_str() == "k1")
            .map(|h| h.score)
    };
    let k1 = |k2: Value| {
        let heads = [
            ("k1", json!({"body": "taxi rome"})),
            ("k2", k2),
            ("k3", json!({"body": "hotel"})),
        ];
        let ranked = bm25f(&chunk("doc"), &heads, ("taxi", None), &[]);
        ranked.into_iter().find(|(k, _)| k == "k1").map(|(_, s)| s)
    };
    let (told, whole) = (k1(json!({})), k1(json!({"body": "taxi paris"})));
    if score(&theirs) != told || score(&mine) != whole {
        wrong.push(format!(
            "k1 scores {:?} to ann, {:?} to the owner, not {told:?} and {whole:?}",
            score(&theirs),
            score(&mine)
        ));
    }
    // A secret note matched through its title scores as its open twin,
    // which holds no body: the hidden body moves no rank.
    let fields = vec![field("doc", Text), searchable("title"), searchable("body")];
    l.declare(type_decl("note", fields)).await?;
    for (key, doc, body) in [("n1", "secret", Some("rome")), ("n2", "open", None)] {
        let fields = json!({"doc": doc, "title": "taxi", "body": body});
        l.upsert("note", key, fields).await?;
    }
    let hide = json!([{"field": "doc", "values": ["secret"], "fields": {"body": "none"}}]);
    let grants = json!({"default": "read", "types": {"note": {"hide_where": hide}}});
    let bea = holder(store.as_ref(), "bea", grants);
    let asked: lakelands_api::query::Search =
        de(json!({"type": "note", "mode": "lexical", "text": "taxi rome"}));
    let scores = async |who: &Principal| -> Result<Vec<f64>, Failure> {
        let hits = l.cat.search(who, asked.clone()).await;
        let hits = hits.must(&format!("{}'s search of notes", who.id))?.data;
        let score = |k: &str| hits.hits.iter().find(|h| h.record.key.as_str() == k);
        Ok(["n1", "n2"]
            .map(|k| score(k).map_or(-1.0, |h| h.score))
            .to_vec())
    };
    let (told, whole) = (scores(&bea).await?, scores(&l.own).await?);
    if told[0] != told[1] || whole[0] == whole[1] {
        wrong.push(format!(
            "n1 and n2 score {told:?} to bea, {whole:?} to the owner"
        ));
    }
    ensure!(
        wrong.is_empty(),
        "a secret chunk's body must bring ann no match: {wrong:?}"
    );
    Ok(())
}

const VECTORS: &str = r#"
    vector | {"mode": "vector", "field": "v", "vector": [1.0, 0.0]} | k1 k3
    hybrid | {"mode": "hybrid", "text": "taxi", "field": "v", "vector": [1.0, 0.0]} | k1 k3
"#;

async fn a_vector_built_from_a_field_hidden_where_a_condition_holds_brings_no_hit(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let ann = ann(store.as_ref(), "read", json!({}));
    let mut wrong = searches(&l, &ann, VECTORS).await?;
    // k2's vector moves no rank: k3 is second of ann's vectors.
    let asked = json!({"mode": "hybrid", "text": "taxi", "field": "v", "vector": [1.0, 0.0]});
    let hits = search(&l, &ann, asked).await?;
    let k3 = hits.hits.iter().find(|h| h.record.key.as_str() == "k3");
    if k3.is_none_or(|h| h.score != 1.0 / 61.0) {
        wrong.push(format!("hybrid: `k3` scores {k3:?}, not 1/61"));
    }
    ensure!(
        wrong.is_empty(),
        "a secret chunk's vector must bring ann no hit: {wrong:?}"
    );
    Ok(())
}

async fn a_view_reading_a_field_hidden_where_a_condition_holds_is_computed_from_what_is_told(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let fields = vec![field("total", Number)];
    l.declare(view_of(
        "sums",
        "chunk",
        &[],
        fields,
        &[("total", "sum(n)")],
    ))
    .await?;
    let ann = ann(store.as_ref(), "read", json!({}));
    let mut wrong = Vec::new();
    for kept in [false, true] {
        if kept {
            l.set("view_kept.sums", json!(true)).await?;
        }
        for (who, want) in [(&ann, "t=4"), (&l.own, "t=6")] {
            let sum =
                r#"{"aggregate": {"measures": [{"name": "t", "func": "sum", "field": "total"}]}}"#;
            let rows = format!("sums | the sum, kept {kept} | {sum} | {want}");
            if let Err(e) = finds(&l, who, &rows, Position::GENESIS).await {
                wrong.push(e.to_string());
            }
        }
    }
    ensure!(
        wrong.is_empty(),
        "a view must sum for ann what ann is told: {wrong:?}"
    );
    Ok(())
}

async fn a_field_hidden_where_a_condition_holds_is_not_written_on_those_records(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    let head = chunks(&l).await?;
    let ann = ann(store.as_ref(), "write", json!({}));
    let write = |key: &str, fields: Value| {
        let (ty, key) = (TypeName::from("chunk"), RecordKey::from(key));
        let cat = Arc::clone(&l.cat);
        let ann = ann.clone();
        async move {
            cat.upsert(&ann, &ty, &key, de(fields), Default::default())
                .await
        }
    };
    let refused = Error::refused(Some("body".into()), Refusal::NotGranted);
    for (what, key, fields) in [
        (
            "a write of `body` on a secret chunk",
            "k2",
            json!({"body": "x"}),
        ),
        (
            "a write making k1 secret with its `body`",
            "k1",
            json!({"doc": "secret", "body": "x"}),
        ),
        (
            "a write making k2 open with its `body`",
            "k2",
            json!({"doc": "open", "body": "x"}),
        ),
    ] {
        let said = write(key, fields).await.must_fail(what)?;
        ensure!(
            said == refused,
            "{what} must be refused not granted naming `body`: {said:?}"
        );
    }
    let n = store.head().await.must("reading the head")?;
    ensure!(
        n == head,
        "a refused write must append nothing: the head moved from {head:?} to {n:?}"
    );
    write("k1", json!({"body": "tram rome"}))
        .await
        .must("ann's write of k1's `body`")?;
    write("k2", json!({"doc": "secret"}))
        .await
        .must("ann's write of k2's `doc`")?;
    Ok(())
}

/// Whether `e` says that the grant's `hide_where` on `on` cannot be applied.
fn unappliable(e: &Error, on: &str) -> bool {
    matches!(e.case(), Some(Said { case: Case::HidingUnappliable { ty }, .. }) if ty == on)
}

async fn a_hiding_on_a_field_its_holder_may_not_read_is_not_applied(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let mut tome = type_decl("tome", vec![field("code", Text), field("doc", Text)]);
    tome.key = vec!["code".into()];
    l.declare(tome).await?;
    let fields = vec![field("doc", Text), field("total", Number)];
    let per_kind = view_of(
        "per_kind",
        "chunk",
        &["doc"],
        fields,
        &[("total", "sum(n)")],
    );
    l.declare(per_kind).await?;
    let on = |ty: &str, grant: Value, hidden: &str| {
        let mut grant = grant;
        let hide = json!([{"field": "doc", "values": ["secret"], "fields": {hidden: "none"}}]);
        grant["hide_where"] = hide;
        let grants = json!({"default": "read", "types": {ty: grant}});
        holder(store.as_ref(), "ann", grants)
    };
    let unread = |fields: Value| on("chunk", json!({"fields": fields}), "body");
    let bad = [
        (
            "its condition field unread",
            "chunk",
            unread(json!({"doc": "none"})),
        ),
        (
            "its condition field masked",
            "chunk",
            unread(json!({"doc": "masked"})),
        ),
        (
            "its own condition field lowered",
            "chunk",
            ann(store.as_ref(), "read", json!({"fields": {"doc": "none"}})),
        ),
        (
            "a value it does not hold",
            "chunk",
            ann(store.as_ref(), "read", json!({"values": []})),
        ),
        (
            "a field the type does not declare",
            "chunk",
            ann(store.as_ref(), "read", json!({"field": "nowhere"})),
        ),
        (
            "a field its `only` names",
            "chunk",
            on("chunk", json!({"only": {"body": "hotel"}}), "body"),
        ),
        ("a key field", "tome", on("tome", json!({}), "code")),
        ("a view", "per_kind", on("per_kind", json!({}), "total")),
    ];
    for (what, on, who) in &bad {
        let (cat, ty) = (&l.cat, TypeName::from(*on));
        let got = get(&l, who, on, "k1", None)
            .await
            .must_fail(&format!("a `get` under {what}"))?;
        let found = cat
            .find(who, &ty, de(json!({})))
            .await
            .must_fail(&format!("a `find` under {what}"))?;
        let asked = de(json!({"type": on, "mode": "lexical", "text": "taxi"}));
        let sought = cat
            .search(who, asked)
            .await
            .must_fail(&format!("a search under {what}"))?;
        for e in [got, found, sought] {
            ensure!(
                unappliable(&e, on),
                "under {what} the type must be refused unappliable: {e:?}"
            );
            ensure!(
                !e.to_string().contains("doc"),
                "the refusal must name no field: {e}"
            );
        }
    }
    // A view over the type reads every `n` as hidden: no total.
    let sum = r#"{"aggregate": {"measures": [{"name": "t", "func": "sum", "field": "total"}]}}"#;
    let (failed, rows) = (&bad[3].2, format!("per_kind | the sum | {sum} | t=0"));
    finds(&l, failed, &rows, Position::GENESIS).await
}

async fn describe_tells_the_holder_where_a_field_is_hidden(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let ann = ann(store.as_ref(), "read", json!({}));
    let bob = holder(
        store.as_ref(),
        "bob",
        json!({"default": "read", "restricted": true}),
    );
    let describe = |who: &Principal| {
        let (cat, who) = (Arc::clone(&l.cat), who.clone());
        async move {
            cat.describe_type(&who, &"chunk".into(), Default::default())
                .await
        }
    };
    let mine = describe(&ann)
        .await
        .must("ann's `describe_type` of `chunk`")?
        .data;
    let theirs = describe(&bob)
        .await
        .must("bob's `describe_type` of `chunk`")?
        .data;
    let hidden = |d: &lakelands_api::describe::TypeDescription| {
        let each = d.fields.iter().filter(|f| !f.hidden_where.is_empty());
        let each = each.map(|f| {
            let at = f.hidden_where.iter().map(|(g, v)| format!("{g}={v:?}"));
            format!(
                "{}:{:?}:{}",
                f.name,
                f.access,
                at.collect::<Vec<_>>().join(",")
            )
        });
        each.collect::<Vec<_>>().join(" ")
    };
    let want = ["body", "echo", "n", "v"].map(|f| format!(r#"{f}:Read:doc={{"secret"}}"#));
    let want = want.join(" ");
    ensure!(
        hidden(&mine) == want,
        "ann must be told `{want}`: `{}`",
        hidden(&mine)
    );
    ensure!(
        hidden(&theirs).is_empty(),
        "bob holds no hiding: `{}`",
        hidden(&theirs)
    );
    let (a, b) = (&mine.lifecycle.schema_hash, &theirs.lifecycle.schema_hash);
    ensure!(
        a != b,
        "ann is described another shape than bob, and a hash of its own: {a}"
    );
    Ok(())
}

async fn a_read_as_of_a_position_judges_a_hiding_by_the_condition_then(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let ann = ann(store.as_ref(), "read", json!({}));
    let made = l.upsert("chunk", "k1", json!({"doc": "secret"})).await?;
    let before = Position(made.position().0 - 1);
    let body = |at: Option<Position>| {
        let ann = ann.clone();
        let l = &l;
        async move {
            let r = get(l, &ann, "chunk", "k1", at)
                .await
                .must("ann's `get` of `k1`")?;
            Ok::<_, Failure>(r.data.fields.contains_key("body"))
        }
    };
    ensure!(
        body(Some(before)).await?,
        "k1 was open before: ann must be answered its body"
    );
    ensure!(
        !body(None).await?,
        "k1 is secret at the head: ann must not be answered its body"
    );
    let mut m = crate::fixture::migration(chunk("kind"));
    m.renames = vec![("doc".into(), "kind".into())];
    let report = l
        .cat
        .migrate(&l.own, m.clone())
        .await
        .must("previewing the rename")?;
    let id = report.data.report_id;
    l.cat
        .migrate_apply(&l.own, m, &id)
        .await
        .must("renaming `doc` to `kind`")?;
    ensure!(
        body(Some(before)).await?,
        "after the rename ann must still be answered k1's body as of before"
    );
    ensure!(
        !body(None).await?,
        "after the rename the hiding must follow `doc` to `kind`"
    );
    Ok(())
}

/// `note` with the condition field `doc`, the searchable `title` and
/// `body` and a vector `v`, each of `rows` written by its key; and
/// `bea`, who reads no `body` of a secret note.
async fn notes(
    l: &Lake,
    store: &dyn LakeStore,
    rows: &[(&str, Value)],
) -> Result<Principal, Failure> {
    let fields = vec![
        field("doc", Text),
        searchable("title"),
        searchable("body"),
        vector("v", 2),
    ];
    l.declare(type_decl("note", fields)).await?;
    for (key, fields) in rows {
        l.upsert("note", key, fields.clone()).await?;
    }
    let hide = json!([{"field": "doc", "values": ["secret"], "fields": {"body": "none"}}]);
    let grants = json!({"default": "read", "types": {"note": {"hide_where": hide}}});
    Ok(holder(store, "bea", grants))
}

/// `who`'s search, `asked` its JSON, of `note` where it names no type,
/// matches asked for where it has text: each hit by key,
/// `key:fields/matched fields`, and its score.
async fn noted(l: &Lake, who: &Principal, asked: Value) -> Result<Vec<(String, f64)>, Failure> {
    let mut s = asked;
    s["matches"] = json!(s.get("text").is_some());
    if s.get("type").is_none() {
        s["type"] = json!("note");
    }
    let what = format!("{}'s search {s}", who.id);
    let hits = l.cat.search(who, de(s)).await.must(&what)?.data.hits;
    let mut said: Vec<(String, f64)> = (hits.iter())
        .map(|h| {
            let fields: Vec<&str> = h.record.fields.keys().map(|f| f.as_str()).collect();
            let matched: Vec<&str> = h.matches.keys().map(|f| f.as_str()).collect();
            let (key, fields, matched) = (&h.record.key, fields.join(" "), matched.join(" "));
            (format!("{key}:{fields}/{matched}"), h.score)
        })
        .collect();
    said.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(said)
}

/// What `said` tells of its hits, without their scores.
fn told_hits(said: &[(String, f64)]) -> String {
    let told: Vec<&str> = said.iter().map(|h| h.0.as_str()).collect();
    told.join(" ")
}

/// The keys of the chunks whose `body` `who` is told as of `at`: by `get`,
/// `find`, a pattern query and a lexical search, and in the proposals listed.
async fn bodies(l: &Lake, who: &Principal, at: Option<Position>) -> Result<String, Failure> {
    let keys = ["k1", "k2", "k3"];
    let told = |v: Value| {
        let mut held = Vec::from(keys);
        held.retain(|k| v.to_string().contains(&format!("taxi {k}")));
        held.concat()
    };
    let mut got = Vec::new();
    for key in keys {
        // k3 is written after the rename.
        got.push(get(l, who, "chunk", key, at).await.ok().map(|r| r.data));
    }
    let ty = TypeName::from("chunk");
    let found = l.cat.find(who, &ty, de(json!({"as_of": at}))).await;
    let found = found.must("a find")?.data;
    let p = json!({"start": {"type": "chunk"}, "as_of": at,
                   "project": {"as": "rows", "fields": ["chunk.body"]}});
    let queried = l.cat.query(who, de(p)).await.must("a query")?.data;
    let asked = json!({"mode": "lexical", "text": "taxi", "as_of": at});
    let hits = hit_keys(&search(l, who, asked).await?).replace('k', "taxi k");
    let listed = l.cat.proposals(who, Default::default()).await;
    let listed = json!(listed.must("a listing")?.data);
    let all = [
        json!(got),
        json!(found),
        json!(queried),
        json!(hits),
        listed,
    ];
    Ok(all.map(told).join(" "))
}

const KEPT: [&str; 3] = ["chunk", "early", "late"];

async fn a_hiding_follows_its_values_through_a_value_types_renames(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let mut level = json!({"name": "level", "kind": "text", "one_of": ["closed", "open"]});
    let m: ValueTypeMigration = de(json!({"to": level, "renames": [["secret", "closed"]]}));
    level["declare"] = json!("value_type");
    level["one_of"] = json!(["secret", "open"]);
    l.declare_json(level).await?;
    let decl = |ty: &str, doc: &str| {
        let mut doc = field(doc, Text);
        doc.ty.value_type = Some("level".into());
        type_decl(ty, vec![doc, searchable("body")])
    };
    // Kept as sent, no record at their keys: `early` renames `doc` before
    // the value's rename, `late` after it.
    for ty in KEPT {
        l.declare(decl(ty, "doc")).await?;
        for (key, doc) in [("1", "secret"), ("2", "open")] {
            let sent = json!({"doc": doc, "body": format!("{ty} q{key}"), "zz": 1});
            let sent = vec![source_record(ty, &format!("q{key}"), sent)];
            let id = format!("{ty}{key}");
            let row = fed(&l, &l.own, "feed", kept(&id), sent).await;
            row.must("a row")?;
            let patch = json!({"doc": doc, "body": format!("{ty} p{key}")});
            let key = format!("p{key}");
            let write = json!({"write": "upsert", "type": ty, "key": key, "patch": patch});
            let proposed = l.cat.propose(&l.own, de(write), "ours".into()).await;
            proposed.must("the proposal of a new record")?;
        }
    }
    for (key, doc) in [("k1", "secret"), ("k2", "open")] {
        let fields = json!({"doc": doc, "body": format!("taxi {key}")});
        l.upsert("chunk", key, fields).await?;
        let patch = json!({"body": format!("taxi {key} again")});
        let write = de(json!({"write": "upsert", "type": "chunk", "key": key, "patch": patch}));
        let proposed = l.cat.propose(&l.own, write, "ours".into()).await;
        proposed.must("the proposal")?;
    }
    let tag = [("doc", "tag")];
    l.migrate_renaming(decl("early", "tag"), &tag).await?;
    let before = store.head().await.must("the head")?;
    let report = l.cat.migrate_value_type(&l.own, m.clone()).await;
    let id = report.must("the rename's preflight")?.data.report_id;
    let applied = l.cat.migrate_value_type_apply(&l.own, m, &id).await;
    applied.must("the rename")?;
    l.migrate_renaming(decl("late", "tag"), &tag).await?;
    let since = json!({"doc": "closed", "body": "taxi k3"});
    l.upsert("chunk", "k3", since).await?;
    let mut said = Vec::new();
    for value in ["closed", "secret"] {
        let hide = json!([{"field": "doc", "values": [value], "fields": {"body": "none"}}]);
        let hides = json!({"default": "write", "hide_where": hide});
        let types = json!({"chunk": hides, "early": hides, "late": hides});
        let grants = json!({"default": "read", "review": true, "ingest": true, "types": types});
        let who = holder(store.as_ref(), value, grants);
        let then = bodies(&l, &who, Some(before)).await?;
        let told = [then, bodies(&l, &who, None).await?];
        if told != ["k2 k2 k2 k2 k2"; 2] {
            said.push(format!("`{value}`: {told:?}"));
        }
        let rows = l.cat.quarantined(&who, Default::default()).await;
        let listed = l.cat.proposals(&who, Default::default()).await;
        let all = json!([rows.must("the rows")?.data, listed.must("a listing")?.data]).to_string();
        for ty in KEPT {
            for kept in ["q1", "q2", "p1", "p2"] {
                if all.contains(&format!("{ty} {kept}")) != kept.ends_with('2') {
                    said.push(format!("`{value}`: {ty} {kept}"));
                }
            }
        }
    }
    ensure!(
        said.is_empty(),
        "`body` must be told of the open alone: {said:?}"
    );
    // Names taken later still, asked of listings as of a position: `body` is
    // told as sent while a field bears that name.
    let between = store.head().await.must("the head")?;
    let level = json!({"name": "level", "kind": "text", "one_of": ["shut", "open"]});
    let m: ValueTypeMigration = de(json!({"to": level, "renames": [["closed", "shut"]]}));
    let report = l.cat.migrate_value_type(&l.own, m.clone()).await;
    let id = report.must("the later preflight")?.data.report_id;
    let applied = l.cat.migrate_value_type_apply(&l.own, m, &id).await;
    applied.must("the later rename")?;
    let since = store.head().await.must("the head")?;
    let as_of = async |value: &str, body: &str| {
        let hide = json!([{"field": "doc", "values": [value], "fields": {body: "none"}}]);
        let hides = json!({"default": "write", "hide_where": hide});
        let types = json!({"chunk": hides, "early": hides, "late": hides});
        let grants = json!({"default": "read", "review": true, "types": types});
        let who = holder(store.as_ref(), &format!("{value} {body}"), grants);
        let mut said = Vec::new();
        for at in [before, between, since, store.head().await.must("the head")?] {
            let listed = l.cat.proposals(&who, de(json!({"as_of": at}))).await;
            let listed = json!(listed.must("a listing")?.data).to_string();
            for ty in KEPT {
                let told = ["p1", "p2"].map(|p| listed.contains(&format!("{ty} {p}")));
                if told != [false, at <= since] {
                    said.push(format!("`{value}`, `{body}` as of {at:?}: {ty} {told:?}"));
                }
            }
        }
        Ok::<_, Failure>(said)
    };
    let mut said = as_of("shut", "body").await?;
    for (ty, doc) in [("chunk", "doc"), ("early", "tag"), ("late", "tag")] {
        let mut to = decl(ty, doc);
        to.fields[1].name = "text".into();
        l.migrate_renaming(to, &[("body", "text")]).await?;
    }
    for (value, body) in [("closed", "text"), ("shut", "text"), ("secret", "body")] {
        said.extend(as_of(value, body).await?);
    }
    ensure!(
        said.is_empty(),
        "a listing as of a position must tell the open alone: {said:#?}"
    );
    Ok(())
}

async fn a_hiding_holds_the_field_that_bears_a_name_it_gives_again(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let memo = |names: &[&str]| type_decl("memo", names.iter().map(|n| field(n, Text)).collect());
    l.declare(memo(&["a", "x"])).await?;
    l.migrate_renaming(memo(&["b", "y"]), &[("a", "b"), ("x", "y")])
        .await?;
    let mut between = Position::GENESIS;
    for (key, b) in [("k1", "open"), ("k2", "secret"), ("k3", "open")] {
        let made = l.upsert("memo", key, json!({"b": b, "y": "old"})).await?;
        between = made.position();
    }
    l.declare(memo(&["b", "y", "a", "x"])).await?;
    for (key, a) in [("k1", "secret"), ("k2", "open"), ("k3", "open")] {
        l.upsert("memo", key, json!({"a": a, "x": "new"})).await?;
    }
    let hide = json!([{"field": "a", "values": ["secret"], "fields": {"x": "none"}}]);
    let grants = json!({"default": "read", "types": {"memo": {"hide_where": hide}}});
    let (ann, mut got) = (holder(store.as_ref(), "ann", grants), Vec::new());
    for at in [None, Some(between)] {
        for key in ["k1", "k2", "k3"] {
            let r = get(&l, &ann, "memo", key, at).await;
            got.push(told(&r.must("a `get`")?.data));
        }
    }
    let want = ["a b", "a b", "a b x y", "b y", "b", "b y"].map(|w| format!("{w} masked="));
    ensure!(got == want, "at the head, then before: {got:?}");
    let ty = "memo".into();
    let d = l.cat.describe_type(&ann, &ty, Default::default()).await;
    for f in d.must("`describe_type`")?.data.fields {
        let on: Vec<_> = f.hidden_where.iter().map(|h| h.0.as_str()).collect();
        let lowered = ["x", "y"].contains(&f.name.as_str());
        let want: &[&str] = if lowered { &["b", "a"] } else { &[] };
        ensure!(on == want, "`{}` described hidden on {on:?}", f.name);
    }
    Ok(())
}

async fn a_search_as_of_a_position_matches_no_field_hidden_on_a_record_selected_then(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    let v = || json!([1.0, 0.0]);
    let rows = [
        (
            "n1",
            json!({"doc": "open", "title": "taxi", "body": "rome", "v": v()}),
        ),
        ("n2", json!({"doc": "open", "title": "taxi", "v": v()})),
        (
            "n3",
            json!({"doc": "secret", "title": "bus", "body": "rome", "v": v()}),
        ),
    ];
    notes(&l, store.as_ref(), &rows).await?;
    // The same notes as links of `seen`, whose link type is renamed.
    l.declare(type_decl("partner", vec![field("name", Text)]))
        .await?;
    let seen = |name: &str| {
        let mut r = super::links::dated();
        (r.name, r.inverse) = (name.into(), None);
        r.fields = vec![field("doc", Text), searchable("body"), vector("v", 2)];
        super::links::invoice(vec![r])
    };
    l.declare(seen("seen")).await?;
    l.upsert("partner", "p1", json!({"name": "p1"})).await?;
    let link = |from: &'static str, fields: Value| {
        let (ty, rel, to) = ("invoice".into(), "seen".into(), "p1".into());
        let (cat, own, from) = (l.cat.clone(), l.own.clone(), from.into());
        async move {
            let opts = Default::default();
            let linked = cat.link(&own, &ty, &from, &rel, &to, patch(fields), opts);
            linked.await.must("linking").map(drop)
        }
    };
    for (key, doc) in [("i1", "open"), ("i2", "open"), ("i3", "secret")] {
        l.upsert("invoice", key, json!({"amount": "1"})).await?;
        link(key, json!({"doc": doc, "body": "rome", "v": v()})).await?;
    }
    let hidden = json!({"body": "none", "v": "none"});
    let hide = json!({"hide_where": [{"field": "doc", "values": ["secret"], "fields": hidden}]});
    let types = json!({"note": hide, "sys.link.invoice.seen": hide});
    let bea = holder(
        store.as_ref(),
        "bea",
        json!({"default": "read", "types": types}),
    );
    let before = store.head().await.must("reading the head")?;
    let after = l.upsert("note", "n1", json!({"doc": "secret"})).await?;
    l.upsert("note", "n3", json!({"doc": "open"})).await?;
    link("i1", json!({"doc": "secret"})).await?;
    link("i3", json!({"doc": "open"})).await?;
    // `body` is `text` at the head, and the hiding follows it there.
    let text = vec![
        field("doc", Text),
        searchable("title"),
        searchable("text"),
        vector("v", 2),
    ];
    let mut m = crate::fixture::migration(type_decl("note", text));
    m.renames = vec![("body".into(), "text".into())];
    let mut seen_saw = crate::fixture::migration(seen("saw"));
    seen_saw.relation_renames = vec![("seen".into(), "saw".into())];
    // And `seen` is `saw`, its link type with it.
    for m in [m, seen_saw] {
        let id = l.cat.migrate(&l.own, m.clone()).await.must("previewing")?;
        let id = id.data.report_id;
        let applied = l.cat.migrate_apply(&l.own, m, &id).await;
        applied.must("renaming")?;
    }
    // n3 and i3 are secret before, n1 and i1 at the head, n1 and n3 both
    // at `after`; i2 is never.
    let lexical = json!({"mode": "lexical", "text": "taxi rome"});
    let vector = json!({"mode": "vector", "field": "v", "vector": v()});
    let ty = |asked: &Value, ty: &str| {
        let mut asked = asked.clone();
        asked["type"] = json!(format!("sys.link.invoice.{ty}"));
        asked
    };
    let (at, now) = (Some(before), Some(after.position()));
    let mut wrong = Vec::new();
    for (at, asked, want) in [
        (
            at,
            lexical.clone(),
            "n1:body doc title v/body title n2:doc title v/title",
        ),
        (at, vector.clone(), "n2:doc title v/"),
        (
            now,
            lexical.clone(),
            "n1:doc title/title n2:doc title v/title",
        ),
        (now, vector.clone(), "n2:doc title v/"),
        (
            None,
            lexical.clone(),
            "n1:doc title/title n2:doc title v/title n3:doc text title v/text",
        ),
        (None, vector.clone(), "n2:doc title v/ n3:doc text title v/"),
        (at, ty(&lexical, "seen"), "i2:p1:body doc from to v/body"),
        (at, ty(&vector, "seen"), "i2:p1:body doc from to v/"),
        (
            None,
            ty(&lexical, "saw"),
            "i2:p1:body doc from to v/body i3:p1:body doc from to v/body",
        ),
        (
            None,
            ty(&vector, "saw"),
            "i2:p1:body doc from to v/ i3:p1:body doc from to v/",
        ),
    ] {
        let mut asked = asked;
        if let Some(at) = at {
            asked["as_of"] = json!(at.0);
        }
        let said = told_hits(&noted(&l, &bea, asked.clone()).await?);
        if said != want {
            wrong.push(format!("{asked}: `{said}`, not `{want}`"));
        }
    }
    ensure!(
        wrong.is_empty(),
        "a body and a vector must bring bea no hit where they are secret: {wrong:?}"
    );
    Ok(())
}

async fn a_reranked_window_neither_ranks_nor_reranks_by_a_field_hidden_where_a_condition_holds(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    // m1 is m2 but for its secret body, which the reranker scores.
    let rows = [
        (
            "m1",
            json!({"doc": "secret", "title": "reminder", "body": "overdue overdue"}),
        ),
        ("m2", json!({"doc": "open", "title": "reminder"})),
        (
            "m3",
            json!({"doc": "open", "title": "memo", "body": "overdue"}),
        ),
    ];
    let bea = notes(&l, store.as_ref(), &rows).await?;
    for (key, v) in [("m1", [1.0, 0.0]), ("m2", [1.0, 0.0]), ("m3", [0.0, 1.0])] {
        l.upsert("note", key, json!({"v": v})).await?;
    }
    let bound = store.bind_rerank(backing::reranker());
    bound.must("binding the reranker")?;
    // The first stage's text ranks m1 as m2 for bea, as its stage does.
    let text = json!({"mode": "lexical", "text": "overdue reminder"});
    let mut reranked = json!({"mode": "hybrid", "field": "v", "vector": [1.0, 0.0]});
    (reranked["text"], reranked["rerank"]) = (text["text"].clone(), json!({"top": 10}));
    let (mut wrong, since) = (Vec::new(), backing::rerank_calls().len());
    for (who, asked, want) in [
        (&bea, &text, None),
        (&l.own, &text, None),
        (&bea, &reranked, Some([1.0, 1.0, 2.0])),
        (&l.own, &reranked, Some([5.0, 1.0, 2.0])),
    ] {
        let said = noted(&l, who, asked.clone()).await?;
        let s: Vec<f64> = said.iter().map(|h| h.1).collect();
        let (bea, body) = (who.id == bea.id, "m3:body doc title v/body");
        if want.is_some_and(|w| s != w) || (s[0] == s[1]) != bea {
            wrong.push(format!("{asked}: {} scores {s:?}, not {want:?}", who.id));
        }
        let want = match bea {
            true => format!("m1:doc title v/title m2:doc title v/title {body}"),
            false => format!("m1:body doc title v/body title m2:doc title v/title {body}"),
        };
        if told_hits(&said) != want {
            wrong.push(format!("{}: `{}`, not `{want}`", who.id, told_hits(&said)));
        }
    }
    let handed = backing::rerank_calls().split_off(since).into_iter();
    let m1 = handed.map(|c| {
        (c.candidates.into_iter()).find_map(|c| (c.key.as_str() == "m1").then_some(c.text))
    });
    let m1: Vec<Option<String>> = m1.collect();
    if m1
        != [
            Some("reminder".into()),
            Some("reminder\n\noverdue overdue".into()),
        ]
    {
        wrong.push(format!("m1 handed the reranker {m1:?}"));
    }
    ensure!(
        wrong.is_empty(),
        "a secret note's body must neither rank nor rerank it for bea: {wrong:?}"
    );
    Ok(())
}

/// `paper` with the condition field `kind`, citing a `source` by its `no`
/// in the derived `cited` and filed under one by the reference `src` in
/// `filed`: p1 open and p2 secret, both of s1.
async fn papers(l: &Lake) -> Held {
    let mut source = type_decl("source", vec![field("no", Text)]);
    source.key = vec!["no".into()];
    l.declare(source).await?;
    let fields = vec![
        field("kind", Text),
        field("cites", Text),
        reference("src", "source"),
    ];
    let mut paper = type_decl("paper", fields);
    let cites = MatchPair {
        member: None,
        from: "cites".into(),
        to: "no".into(),
    };
    paper.relations = vec![
        RelationDecl {
            derived: Some(Derived {
                pairs: vec![cites],
                filter: None,
            }),
            ..RelationDecl::to("cited", "source")
        },
        RelationDecl {
            via: Some("src".into()),
            ..RelationDecl::to("filed", "source")
        },
    ];
    l.declare(paper).await?;
    l.upsert("source", "s1", json!({"no": "s1"})).await?;
    for (key, kind) in [("p1", "open"), ("p2", "secret")] {
        let fields = json!({"kind": kind, "cites": "s1", "src": "s1"});
        l.upsert("paper", key, fields).await?;
    }
    Ok(())
}

async fn an_edge_built_from_a_field_hidden_where_a_condition_holds_is_not_walked_there(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    papers(&l).await?;
    let hide =
        json!({"field": "kind", "values": ["secret"], "fields": {"cites": "none", "src": "none"}});
    let paper = json!({"hide_where": [hide]});
    let ann = holder(
        store.as_ref(),
        "ann",
        json!({"default": "read", "types": {"paper": paper}}),
    );
    let mut wrong = Vec::new();
    for relation in ["cited", "filed"] {
        for (who, ty, key, walk, want) in [
            (&ann, "paper", "p2", Walk::Out, ""),
            (&ann, "paper", "p1", Walk::Out, "p1>s1"),
            (&ann, "source", "s1", Walk::In, "p1>s1"),
            (&l.own, "source", "s1", Walk::In, "p1>s1 p2>s1"),
        ] {
            let p = pattern(ty, Some(key), vec![step(relation, walk)], Projection::Graph);
            let what = format!("{}'s walk over `{relation}` from {key}", who.id);
            let QueryResult::Graph { edges, .. } = l.cat.query(who, p).await.must(&what)?.data
            else {
                fail!("{what} answered no graph");
            };
            let mut got: Vec<String> = (edges.iter())
                .map(|e| format!("{}>{}", e.from.1, e.to.1))
                .collect();
            got.sort();
            if got.join(" ") != want {
                wrong.push(format!("{what}: `{}`, not `{want}`", got.join(" ")));
            }
        }
    }
    ensure!(
        wrong.is_empty(),
        "a secret paper's edges must not be walked by ann: {wrong:?}"
    );
    Ok(())
}

async fn a_proposal_over_a_field_hidden_where_a_condition_holds_is_decided_as_told(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    let cat = l.cat.as_ref();
    chunks(&l).await?;
    let bob = holder(store.as_ref(), "bob", json!({"default": "write"}));
    let mut ids = Vec::new();
    for (key, patch) in [
        ("k2", json!({"doc": "secret", "body": "x"})),
        ("k1", json!({"body": "y"})),
    ] {
        let write = json!({"write": "upsert", "type": "chunk", "key": key, "patch": patch});
        match cat.propose(&bob, de(write), "mine".into()).await {
            Ok(Outcome::Proposed { proposal, .. }) => ids.push(proposal),
            other => fail!("bob's proposal on {key}: {other:?}"),
        }
    }
    let hide = json!([{"field": "doc", "values": ["secret"], "fields": {"body": "none"}}]);
    let chunk = json!({"default": "write", "hide_where": hide});
    let grants = json!({"default": "read", "review": true, "types": {"chunk": chunk}});
    let ann = holder(store.as_ref(), "ann", grants);
    let listed = cat.proposals(&ann, Default::default()).await;
    let listed = listed.must("ann's listing")?.data;
    let patch = |id: &ProposalId| {
        let p = listed.iter().find(|p| &p.id == id);
        match p.and_then(|p| p.write.as_ref()) {
            Some(ProposedWrite::Upsert { patch, .. }) => {
                let fields: Vec<&str> = patch.keys().map(|f| f.as_str()).collect();
                fields.join(" ")
            }
            other => format!("{other:?}"),
        }
    };
    let said = [patch(&ids[0]), patch(&ids[1])];
    ensure!(
        said == ["doc", "body"],
        "ann must be listed k2's patch without `body` and k1's with it: {said:?}"
    );
    let head = store.head().await.must("reading the head")?;
    let refused = cat.accept(&ann, &ids[0]).await;
    ensure!(
        matches!(
            &refused,
            Err(Error::Refused {
                reason: Refusal::NotGranted,
                ..
            })
        ),
        "ann's accept of a write of k2's `body` must be refused not granted: {refused:?}"
    );
    head_unmoved(store.as_ref(), head, "a refused accept").await?;
    cat.accept(&ann, &ids[1])
        .await
        .must("ann's accept of a write of k1's `body`")?;
    Ok(())
}

/// How a reviewer under `grant` on the new type `ty`, by its name and whether
/// it is `head_only`, is listed two calls over its `state`, one proposed while
/// `k` was of the doc `secret` and one since it is `open`: while both are
/// pending, and once both are rejected.
pub(super) async fn listed_calls(store: &Store, ty: (&str, bool), grant: Value) -> Told {
    let l = Lake::of(store.as_ref());
    let cat = l.cat.as_ref();
    noticed(&l, ty, &["state"], false).await?;
    let ann = reviewer(store, ty.0, grant);
    let mut calls = Vec::new();
    for (doc, state) in [("secret", "rejected"), ("open", "open")] {
        let fed = source_record(ty.0, "k", json!({"doc": doc, "state": state}));
        calls.push(call_of(&l, vec![fed]).await?);
    }
    let listed = async || {
        let first = listed_as(cat, &ann, &calls[0]).await?;
        Ok::<_, Failure>([first, listed_as(cat, &ann, &calls[1]).await?])
    };
    let pending = listed().await?;
    for id in &calls {
        let rejected = cat.reject(&l.own, id, "no".into()).await;
        rejected.must("the owner's reject")?;
    }
    Ok([pending, listed().await?])
}

type Listed = Result<&'static str, Failure>;

/// How `who` is listed the call `id`.
async fn listed_as(cat: &dyn Catalog, who: &Principal, id: &ProposalId) -> Listed {
    let all = cat.proposals(who, Default::default()).await;
    let all = all.must("a reviewer's listing")?.data;
    Ok(match all.iter().find(|p| &p.id == id) {
        Some(p) if p.write.is_some() && !p.more => "whole",
        Some(p) if p.write.is_none() && p.more => "in part",
        Some(_) => "otherwise",
        None => "not there",
    })
}

/// What [`listed_calls`] answers.
pub(super) type Told = Result<[[&'static str; 2]; 2], Failure>;

async fn a_call_proposed_while_an_input_was_hidden_is_listed_in_part(store: Store) -> Held {
    let hide = json!([{"field": "doc", "values": ["secret"],
        "fields": {"state": "none", "notice": "none"}}]);
    let hiding = json!({"default": "read", "hide_where": hide});
    let read = json!({"default": "read"});
    // The later call's rejection is recorded into its record: a write since,
    // after which a `head_only` type keeps no past to judge the call over.
    for (ty, grant, head_only, first, decided) in [
        ("ticket", &hiding, false, "in part", "whole"),
        ("latest", &hiding, true, "in part", "in part"),
        ("shown", &read, false, "whole", "whole"),
    ] {
        let told = listed_calls(&store, (ty, head_only), grant.clone()).await?;
        ensure!(
            told == [[first, "whole"], [first, decided]],
            "the calls of `{ty}`, under {grant}, are listed {told:?}"
        );
    }
    Ok(())
}

/// A reviewer who holds `restricted` and `grant` on the type `ty`.
fn reviewer(store: &Store, ty: &str, grant: Value) -> Principal {
    let grants = json!({"default": "read", "review": true, "restricted": true,
        "types": {ty: grant}});
    holder(store.as_ref(), ty, grants)
}

/// Declares the function `ty` over `inputs` and answers the type `ty`, its
/// `notice` computed by it from them; a source writes the others. An input
/// `who` refers to the type `{ty}_who`.
async fn notice(l: &Lake, ty: &str, inputs: &[&str]) -> Result<Value, Failure> {
    let text = json!({"kind": "text"});
    let who = json!({"kind": "reference", "target": format!("{ty}_who")});
    let kind = |f: &str| if f == "who" { &who } else { &text };
    let takes = inputs.iter().map(|f| json!({"name": f, "type": kind(f)}));
    let takes: Vec<_> = takes.collect();
    let function = json!({"declare": "function", "name": ty, "backing": crate::backing::KIND,
        "risk": "high", "config": {"echo": inputs[0]}, "inputs": takes});
    l.declare_json(function).await?;
    let mut fields = vec![
        json!({"name": "notice", "type": text, "authority": "derived",
        "depends_on": inputs, "function": ty}),
    ];
    let of = ["doc", "other", "state", "who"].into_iter();
    for f in of.filter(|f| *f != "who" || inputs.contains(f)) {
        fields.push(json!({"name": f, "type": kind(f), "authority": "source"}));
    }
    Ok(json!({"declare": "type", "name": ty, "fields": fields}))
}

/// Declares what [`notice`] answers, its `state` `erasable`.
async fn noticed(l: &Lake, (ty, head_only): (&str, bool), inputs: &[&str], erasable: bool) -> Held {
    let mut ty = notice(l, ty, inputs).await?;
    ty["head_only"] = json!(head_only);
    ty["fields"][3]["erasable"] = json!(erasable);
    l.declare_json(ty).await.map(|_| ())
}

/// Ingests `fed` and answers the call over a record it proposed, the newest.
async fn call_of(l: &Lake, fed: Vec<SourceRecord>) -> Result<ProposalId, Failure> {
    l.ingest("feed", fed).await.must("the feed")?;
    let all = l.cat.proposals(&l.own, Default::default()).await;
    let mut all = all.must("the owner's listing")?.data.into_iter();
    let one = |w: &Option<_>| matches!(w, Some(ProposedWrite::Compute { .. }));
    let new = all.find(|p| one(&p.write));
    Ok(new.ok_or_else(|| Failure::new("no call was proposed"))?.id)
}

async fn a_call_is_judged_by_its_declarations_when_it_was_proposed(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let cat = l.cat.as_ref();
    let fields = json!({"doc": "secret", "state": "rejected"});
    let lowered = json!({"default": "read", "fields": {"state": "none"}});
    let ann = reviewer(&store, "tick", lowered);
    noticed(&l, ("tick", false), &["doc", "state"], false).await?;
    let fed = source_record("tick", "k", fields.clone());
    let id = call_of(&l, vec![fed]).await?;
    let mut told = vec![listed_as(cat, &ann, &id).await?];
    noticed(&l, ("tick", false), &["doc"], false).await?;
    told.push(listed_as(cat, &ann, &id).await?);
    told.push(match cat.accept(&ann, &id).await {
        Ok(_) => "accepted",
        Err(Error::Refused {
            reason: Refusal::NotGranted,
            ..
        }) => "not granted",
        Err(_) => "refused otherwise",
    });
    let rejected = cat.reject(&ann, &id, "no".into()).await;
    told.push(if rejected.is_ok() { "rejected" } else { "kept" });
    told.push(listed_as(cat, &ann, &id).await?);

    // The call is made of `state` and proposed once neither takes it.
    let hide = json!([{"field": "doc", "values": ["secret"], "fields": {"state": "none"}}]);
    let hiding = json!({"default": "read", "hide_where": hide});
    let bea = reviewer(&store, "raced", hiding);
    noticed(&l, ("raced", false), &["doc", "state"], false).await?;
    let vec = embedding("vec", 2, &["body"], crate::backing::EMBED_MODEL);
    let note = type_decl("note", vec![sourced("body", Text), vec]);
    l.declare(note).await?;
    let change = async { noticed(&l, ("raced", false), &["doc"], false).await };
    let id = raced(&l, ("raced", fields), change).await?;
    told.push(listed_as(cat, &bea, &id).await?);
    let told = told.join(", ");
    ensure!(
        told == "in part, in part, not granted, rejected, in part, in part",
        "a call made of `state` is, to a reviewer not told `state`: {told}"
    );

    // Each call is made of `who`, a reference the reviewer is not told.
    let name = json!({"name": "name", "type": {"kind": "text"}});
    let note = json!({"name": "note", "type": {"kind": "text"}});
    for (ty, grant) in [
        ("closed", json!({"default": "none"})),
        (
            "keyless",
            json!({"default": "read", "fields": {"name": "none"}}),
        ),
        (
            "opened",
            json!({"default": "none", "fields": {"name": "read"}}),
        ),
    ] {
        let of = format!("{ty}_who");
        let key: &[&str] = if ty == "opened" { &[] } else { &["name"] };
        let target = |fields: &[&Value]| json!({"declare": "type", "name": of, "key": key, "fields": fields});
        let opens = ty == "opened";
        let first = if opens {
            vec![&note]
        } else {
            vec![&name, &note]
        };
        l.declare_json(target(&first)).await?;
        let field = if opens { "note" } else { "name" };
        for key in ["ada", "bob"] {
            l.upsert(&of, key, json!({field: key})).await?;
        }
        let grants =
            json!({"default": "read", "review": true, "restricted": true, "types": {&of: grant}});
        let who = holder(store.as_ref(), ty, grants);
        l.declare_json(notice(&l, ty, &["doc", "who"]).await?)
            .await?;
        let change = async {
            if opens {
                let bob = source_record(ty, "k", json!({"doc": "d", "who": "bob"}));
                let opts = lakelands_api::IngestOpts {
                    defer_computed_fields: true,
                    ..Default::default()
                };
                let feed = SourceId::from("feed");
                let fed = lakelands_api::ingest_all_with(cat, &l.own, &feed, opts, vec![bob]);
                fed.await.must("the later feed")?;
                return l.declare_json(target(&[&name, &note])).await.map(|_| ());
            }
            let mut to = notice(&l, ty, &["doc"]).await?;
            to.as_object_mut().unwrap().remove("declare");
            l.migrate(de(to)).await.map(|_| ())
        };
        let id = raced(&l, (ty, json!({"doc": "d", "who": "ada"})), change).await?;
        let told = listed_as(cat, &who, &id).await?;
        ensure!(told == "in part", "the call over `{ty}` is listed {told}");
    }
    Ok(())
}

async fn a_call_is_whole_to_a_reviewer_not_told_a_field_it_does_not_read(
    store: Store,
    reopen: Reopen,
) -> Held {
    use super::erasable::{Keys, again, with};
    let keys = std::sync::Arc::new(Keys::default());
    let store = again(&reopen, store, with(&keys), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    for (ty, erasable) in [("plain", false), ("sealed", true)] {
        noticed(&l, (ty, false), &["state"], erasable).await?;
        let grant = json!({"default": "write", "fields": {"other": "none"}});
        let ann = reviewer(&store, ty, grant);
        let fed = source_record(ty, "k", json!({"doc": "open", "state": "rejected"}));
        let id = call_of(&l, vec![fed]).await?;
        let told = listed_as(l.cat.as_ref(), &ann, &id).await?;
        ensure!(told == "whole", "the call over `{ty}` is listed {told}");
        let accepted = l.cat.accept(&ann, &id).await;
        accepted.must(&format!("ann's accept of the call over `{ty}`"))?;
    }
    Ok(())
}

/// The call over a record of `ty`, `fields`, that is proposed after `change`,
/// made once the drain has read the record.
async fn raced(
    l: &Lake,
    (ty, fields): (&str, Value),
    change: impl Future<Output = Held> + Send,
) -> Result<ProposalId, Failure> {
    use crate::backing::{embedded, release};
    let held = format!("held-{ty}");
    let note = source_record("note", ty, json!({"body": held}));
    let fed = vec![note, source_record(ty, "k", fields)];
    let feeds: Caller<'_, Held> =
        Box::pin(async { l.ingest("feed", fed).await.must("the feed").map(|_| ()) });
    let changes: Caller<'_, Held> = Box::pin(async {
        let came = swept(|| async { Ok((embedded(&held) > 0).then_some(())) }).await?;
        let changed = change.await;
        release(&held);
        changed?;
        came.ok_or_else(|| Failure::new("the held text never reached the backend"))
    });
    for one in join_all(vec![changes, feeds]).await {
        one?;
    }
    let all = l.cat.proposals(&l.own, Default::default()).await;
    let mut all = all.must("the owner's listing")?.data.into_iter().rev();
    let of =
        |w: &Option<_>| matches!(w, Some(ProposedWrite::Compute { ty: t, .. }) if t.as_str() == ty);
    let old = all.find(|p| of(&p.write));
    Ok(old.ok_or_else(|| Failure::new("no call was proposed"))?.id)
}

async fn a_change_to_records_over_a_field_hidden_where_a_condition_holds_tells_nothing_of_it(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    let (c, s) = (l.cat.as_ref(), store.as_ref());
    chunks(&l).await?;
    let ann = ann(s, "write", json!({}));
    let change = |filter: &str, set: Value| Change::Records {
        ty: "chunk".into(),
        filter: Box::new(filter.into()),
        to: ChangeTo::Set(de(set)),
        only: BTreeMap::new(),
        skip_restricted: false,
    };
    let plan = async |who: &Principal, change: &Change| {
        let p = c.plan(who, change.clone()).await;
        p.must(&format!("{}'s plan of {change:?}", who.id))
            .map(|p| p.data)
    };
    // `n` is masked on k2: its value selects nothing and moves no id.
    let over = change("n > 0", json!({"doc": "open"}));
    let (mine, before) = (plan(&l.own, &over).await?, plan(&ann, &over).await?);
    l.upsert(
        "chunk",
        "k2",
        json!({"doc": "secret", "body": "taxi paris", "n": 9}),
    )
    .await?;
    let after = plan(&ann, &over).await?;
    let said = [&mine, &before, &after].map(super::change::line);
    ensure!(
        said[1..] == ["2 [k1,k3] doc 0", "2 [k1,k3] doc 0"] && said[0].starts_with("3 "),
        "a condition over k2's masked `n` must not select it for ann: {said:?}"
    );
    ensure!(
        before.report_id == after.report_id,
        "k2's `n` must not move ann's plan id"
    );
    // A change setting `body` on a secret chunk is refused for it, whole.
    let body = change("n > 0 or doc = 'secret'", json!({"body": "x"}));
    let planned = plan(&ann, &body).await?;
    let told = super::change::line(&planned);
    ensure!(
        told.ends_with("refused NotGranted 1 [k2]"),
        "a change of k2's `body` must be told refused not granted for k2: {told}"
    );
    let head = s.head().await.must("reading the head")?;
    let enacted = c.enact(&ann, body, &planned.report_id).await;
    ensure!(
        enacted.is_err(),
        "the change must be refused whole: {enacted:?}"
    );
    head_unmoved(s, head, "a refused change").await
}

/// `who`'s pattern query of `chunk` ordered by `order`, its keys in order.
async fn query_keys(l: &Lake, who: &Principal, order: Value) -> Result<String, Failure> {
    let p = de(json!({"start": {"type": "chunk"}, "order_by": [order],
                      "project": {"as": "rows", "fields": ["chunk.key"]}}));
    let what = format!("{}'s query ordered by {order}", who.id);
    let QueryResult::Rows { rows, .. } = l.cat.query(who, p).await.must(&what)?.data else {
        fail!("{what} answers rows");
    };
    let key = |r: &BTreeMap<String, Value>| r["chunk.key"].as_str().unwrap_or("?").to_owned();
    Ok(rows.iter().map(key).collect::<Vec<_>>().join(" "))
}

async fn a_query_orders_records_by_a_field_hidden_where_a_condition_holds_as_told(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let ann = ann(store.as_ref(), "read", json!({}));
    let mut wrong = Vec::new();
    // k2's body sorts between k3's and k1's, and its `n` between theirs:
    // an order by what it holds would put it in the middle.
    for (field, dir) in [("body", "asc"), ("echo", "asc"), ("n", "desc")] {
        let order = json!({"field": format!("chunk.{field}"), "dir": dir});
        let queried = query_keys(&l, &ann, order).await?;
        let find = de(json!({"order_by": [{"field": field, "dir": dir}]}));
        let found = l.cat.find(&ann, &"chunk".into(), find).await;
        let found = found.must(&format!("ann's find ordered by {field}"))?.data;
        let Found::Records { rows, .. } = found else {
            fail!("a find by {field} answers records");
        };
        let found: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
        if queried != found.join(" ") || found[1] == "k2" {
            wrong.push(format!(
                "by {field} {dir}: queried `{queried}`, found `{found:?}`"
            ));
        }
    }
    ensure!(
        wrong.is_empty(),
        "ann's query must order a secret chunk by its fields as told: {wrong:?}"
    );
    Ok(())
}

async fn a_write_or_call_on_a_selected_record_tells_nothing_of_a_field_hidden_there(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    chunks(&l).await?;
    let mut verb = write_verb("seal", "chunk", "doc", "'secret'");
    if let Declaration::Verb(v) = &mut verb {
        v.requires = Some("body = 'taxi paris'".into());
    }
    for d in [
        trigger_on("paris", "chunk", Some("body = 'taxi paris'")),
        object_set_on(
            "secret_paris",
            "chunk",
            "doc = 'secret' and body = 'taxi paris'",
        ),
        object_set_on("secret", "chunk", "doc = 'secret'"),
        verb,
    ] {
        l.declare_as(d, "a reaction").await?;
    }
    l.upsert("chunk", "k4", json!({"doc": "open", "body": "taxi paris"}))
        .await?;
    let ann = ann(store.as_ref(), "write", json!({}));
    let (ty, k4) = (TypeName::from("chunk"), RecordKey::from("k4"));
    let wrote = l.cat.upsert(
        &ann,
        &ty,
        &k4,
        de(json!({"doc": "secret"})),
        Default::default(),
    );
    let Outcome::Applied { set_off, .. } = wrote.await.must("ann's write of k4's `doc`")? else {
        return Err(Failure::new(
            "ann's write of k4's `doc` is applied".to_owned(),
        ));
    };
    let named = (set_off.fired.len(), set_off.joined);
    ensure!(
        named == (0, vec!["secret".to_owned()]),
        "ann's write making k4 secret must name only the set over `doc`, (fired, joined): {named:?}"
    );
    // k2 holds what `seal` requires; once its body is another, it does not.
    let seal = lakelands_api::VerbName::from("seal");
    for (what, body) in [("held", None), ("unmet", Some("hotel"))] {
        if let Some(body) = body {
            l.upsert("chunk", "k2", json!({"body": body})).await?;
        }
        let head = store.head().await.must("reading the head")?;
        let k2 = RecordKey::from("k2");
        let called = l.cat.call(
            &ann,
            &seal,
            Some(&k2),
            Default::default(),
            Default::default(),
        );
        let said = called
            .await
            .must_fail(&format!("ann's call of `seal` on k2, {what}"))?;
        ensure!(
            said == Error::refused(None, Refusal::NotGranted),
            "ann's call of `seal` on k2, its `requires` {what}, must be refused not granted: {said:?}"
        );
        head_unmoved(store.as_ref(), head, "a refused call").await?;
    }
    // Across a reference: k4 holds what `mark` requires and k2 no longer
    // does, both secret; k1 is open and does not.
    l.declare(type_decl(
        "note",
        vec![field("tag", Text), reference("of", "chunk")],
    ))
    .await?;
    let mut mark = write_verb("mark", "note", "tag", "'seen'");
    if let Declaration::Verb(v) = &mut mark {
        v.requires = Some("of.body = 'taxi paris'".into());
    }
    l.declare_as(mark, "a verb across").await?;
    for (n, of) in [("n1", "k1"), ("n2", "k2"), ("n4", "k4")] {
        l.upsert("note", n, json!({"tag": "new", "of": of})).await?;
    }
    let hide = json!({"field": "doc", "values": ["secret"], "fields": {"body": "none"}});
    let types =
        json!({"chunk": {"default": "read", "hide_where": [hide]}, "note": {"default": "write"}});
    let grants = json!({"default": "read", "restricted": true, "types": types});
    let ann = holder(store.as_ref(), "ann", grants);
    let mark = lakelands_api::VerbName::from("mark");
    for (n, held) in [("n1", false), ("n2", true), ("n4", true)] {
        let head = store.head().await.must("reading the head")?;
        let key = RecordKey::from(n);
        let called = l.cat.call(
            &ann,
            &mark,
            Some(&key),
            Default::default(),
            Default::default(),
        );
        let said = called
            .await
            .must_fail(&format!("ann's call of `mark` on {n}"))?;
        ensure!(
            (said == Error::refused(None, Refusal::NotGranted)) == held,
            "ann's call of `mark` on {n}, reading `of.body`, must be refused not granted only where `of` is secret: {said:?}"
        );
        head_unmoved(store.as_ref(), head, "a refused call").await?;
    }
    l.declare_as(write_verb("copy", "chunk", "doc", "body"), "copy")
        .await?;
    l.declare_json(json!({"declare": "type", "name": "paper", "fields": [
        {"name": "doc", "type": {"kind": "text"}},
        {"name": "body", "type": {"kind": "text"}},
        {"name": "tag", "type": {"kind": "text"}}],
        "constraints": [{"name": "fits", "holds": "not (tag = 'x') or body = 'paris'"}]}))
        .await?;
    l.declare_as(write_verb("tag", "paper", "tag", "'x'"), "tag")
        .await?;
    l.upsert("paper", "p1", json!({"doc": "secret", "body": "paris"}))
        .await?;
    let may = json!({"default": "write", "review": true, "restricted": true});
    let other = holder(store.as_ref(), "other", may.clone());
    let mut grants = may;
    let hides = json!({"default": "write", "hide_where": [hide]});
    grants["types"] = json!({"chunk": hides, "paper": hides});
    let rita = holder(store.as_ref(), "rita", grants);
    let proposed = async |verb: &str, key: &str| {
        let call = json!({"write": "call", "verb": verb, "key": key, "payload": {}});
        match l.cat.propose(&l.own, de(call), "mine".into()).await {
            Ok(Outcome::Proposed { proposal, .. }) => Ok(proposal),
            said => Err(Failure::new(format!("`{verb}` on {key}: {said:?}"))),
        }
    };
    let seal = proposed("seal", "k4").await?;
    let copy = proposed("copy", "k4").await?;
    let mark = proposed("mark", "n4").await?;
    let fits = proposed("tag", "p1").await?;
    for (what, id, body) in [
        ("`seal`, held", &seal, None),
        ("`copy`", &copy, None),
        ("`mark`, across", &mark, None),
        ("`tag`, its constraint reading `body`", &fits, None),
        ("`seal`, unmet", &seal, Some("hotel")),
    ] {
        if let Some(body) = body {
            l.upsert("chunk", "k4", json!({"body": body})).await?;
        }
        let head = store.head().await.must("reading the head")?;
        let one = l.cat.accept(&rita, id).await.map(|o| vec![o]);
        let many = l.cat.accept_many(&rita, std::slice::from_ref(id));
        for said in [one, many.await] {
            let said = said.map_err(|e| match e {
                Error::Accepting { error, .. } => *error,
                e => e,
            });
            ensure!(
                matches!(&said, Err(e) if *e == Error::refused(None, Refusal::NotGranted)),
                "rita's accept of {what} must be refused not granted: {said:?}"
            );
            head_unmoved(store.as_ref(), head, "a refused accept").await?;
        }
    }
    let said = l.cat.reject(&rita, &seal, "no".into()).await;
    said.must("rita's reject")?;
    let open = proposed("copy", "k1").await?;
    for (who, id) in [(&other, &copy), (&rita, &open)] {
        let said = l.cat.accept(who, id).await;
        said.must("an accept no hiding holds: another's, or of the open k1")?;
    }
    Ok(())
}
