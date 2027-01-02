//! Fields declared as the embedding of text fields of their record
//! (`docs/decisions/022-functions-are-declarations.md`, extended;
//! `docs/log-format.md` §2.5; `docs/seams.md` §EmbedBackend).
//!
//! The store embeds a record's text through the bound backend after the write,
//! records each vector as `output_recorded` under `embed:<model>`, and fills
//! the field from the record, never from a second call. The checks use the
//! suite's embedding backend ([`crate::backing::embedder`]), bound in the lakes
//! of the checks that ask for it. It makes every text `(1, 0)` and counts how
//! often each text was sent; each check uses texts of its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

use lakelands_api::VerbName;

use super::backings::echoing;
use super::migrate::migrated;
use super::search::doc_search;
use crate::backing::{
    EMBED_MODEL, EXECUTOR, KIND, LONG, LONG_SAID, TWICE, UNREACHABLE, embedded, executed,
    plug_text, release, unplug_text,
};
use crate::fixture::{
    computed_by, derived, doors, get_at, owner, read, recorded_outputs, source_record, sourced,
};
use crate::prelude::*;

check! { VECTOR_COVERAGE = vector_coverage_counts_embedded_and_due_records_at_the_head, "022, extended, and lakelands#147: vector_coverage answers, per embedding field at the head, the live records holding a vector and those whose text is not embedded (never embedded, failed or waiting for a retry), not counting a record without text; a redeclaration's retry and a retire move the counts; an unknown type is not found and a type without embeddings answers none", embedding }
check! { VECTOR_COVERAGE_ASKED = a_principals_coverage_counts_what_it_is_answered, "022, extended, and 116 (lakelands#1595): a principal asks vector_coverage at the door and is answered the counts of the records it is answered, over the embedding fields it reads: a reader of everything is answered the host's counts, a holder of `only` its own records', one with a record's vector hidden that record as due, one that may not read the field no field, and a type it is not shown, declared `secret` (120), is not found", embedding }
check! { EMBED_WRITE = a_write_embeds_its_text_and_records_the_vector, "022, extended, and the log format: the store embeds the joined `from` text after the write, records the vector as `output_recorded` under `embed:<model>` naming the field, and the field holds it, its metadata naming the model as its procedure", embedding }
check! { EMBED_ONCE = the_same_text_is_embedded_once_whichever_record_asks, "002 and 022, extended: a vector recorded for a text under a model is read back for every later record with that text, and after a record's text changed and came back; the log holds one output per distinct text", embedding }
check! { EMBED_REBUILD = a_rebuild_reads_the_vectors_back_without_embedding, "001 and 002: a rebuild folds the recorded vectors; the fields read as before and nothing is embedded", embedding }
check! { EMBED_OTHER_MODEL = an_embedding_of_another_model_or_dimensions_is_declared_and_waits, "022, extended (lakelands#2267): an embedding of another model, or of other dimensions, than the bound backend makes is declared, and a migration proposed where the backend makes it is accepted where it does not; no vector is stored and `vector_coverage` counts the records due", embedding }
check! { EMBED_NO_BACKEND = an_embedding_declared_without_a_backend_waits_for_its_bind, "022, extended (lakelands#2267): with no embedding backend bound an embedding is declared; the field has no value and no error, `vector_coverage` counting the records with text due, through a writer's open with none, with another model or with other dimensions, until a backend of its model and dimensions is bound; a vector of another length than that backend declares, or two for one text, is no value but the call's failure, asked again at the next open", reopens }
check! { EMBED_DIMENSIONS_CHANGED = a_vector_of_other_dimensions_is_not_the_calls_output, "022, extended (lakelands#2267): a vector recorded for the same text and model in other dimensions is no output of the call, and one answered after its field was migrated to other dimensions is not recorded, so a record of a field of the text's recorded dimensions is still filled without a call; the field waits for a new one, takes no error from it, and is filled when the backend of its dimensions is bound", reopens }
check! { EMBED_SOURCES_CHANGED = an_embedding_redeclared_over_other_fields_waits_and_fills, "022 and 136, extended (lakelands#2267): redeclared over other fields with no backend bound, an embedding loses the vectors of the declaration before at once, is in no vector search until it is filled again, and is filled from the new fields at the bind", reopens }
check! { EMBED_REDECLARED = a_changed_embedding_is_due_on_every_live_record_and_an_unchanged_one_embeds_nothing_new, "022, extended: a change of `from` or `model` is a redeclaration that makes the field due on every live record, one call per distinct text; declaring it again unchanged reads the recorded vectors back", embedding }
check! { EMBED_REDECLARED_PLAIN = a_redeclaration_that_computes_nothing_differently_derives_no_record_again, "022, extended (lakelands#2196): declaring an embedding-carrying type again with a change that touches none of what its fields compute (a plain field added) derives no record again, on a live declare and in the fold of the log after a rebuild; a change of `from` still does", embedding }
check! { EMBED_RECOMPUTE_DERIVED = a_recompute_of_a_type_with_a_derived_field_retries_its_failed_embedding, "022, extended (lakelands#2196): `recompute` of a type appends it as declared, a derived field listing no input where the lake completes it; the fold compares it with the type in force in the completed form, so it is identical and retries a failed embedding", embedding }
check! { EDIT_UNLISTED_INPUTS = a_description_edit_of_a_function_backed_type_with_unlisted_inputs_derives_nothing, "022, extended (lakelands#2196): a type whose function field lists no input, declared again with only a description changed, is compared in the completed form and derives no record again" }
check! { CHANGED_BACKED_DERIVES = a_changed_function_declaration_derives_the_live_records_again, "022, extended (lakelands#2196): a function field whose list of inputs changes is declared again as a computing change, and the failed output of a live record is retried" }
check! { EMBED_NO_TEXT = a_record_with_nothing_to_embed_holds_no_vector_and_embeds_nothing, "022, extended: with no `from` field holding text, the field holds no value and keeps metadata without an error, and nothing is called; the text written later makes it due", embedding }
check! { EMBED_FAILURE_RETRIED = a_failed_embedding_clears_the_field_and_a_redeclaration_retries_it, "022, extended: a failure is recorded, clears the field and puts its reason in the metadata, which names the model; `recompute` calls again for that text once, the later output holds and the vector fills every record holding it", embedding }
check! { EMBED_NAMED = a_vector_the_log_holds_is_named_by_its_position_not_carried_again, "053 and log-format §2.5: an embedding declared over ten records sharing two texts leaves two `output_recorded` that carry a vector and eight that name their call's by `output_at`, which the feed answers at that position, carrying the vector, for the same seam and input; every record holds the vector, after a rebuild, a reopen without a backend and an export's import too, and nothing is embedded again", given, embedding }
check! { EMBED_REBUILD_LAYOUT = a_rebuilt_projection_reads_a_vector_output_as_the_replay_does, "130 (lakelands#2137): a vector output kept as its bytes reads, after a rebuild, as it did before and as a replay of the log answers: a record written with a recorded text takes the same vector with no call, and the record as of an earlier position reads as before", embedding }
check! { EMBED_COLD = an_output_no_head_vector_came_from_leaves_the_projection_and_is_read_from_the_log, "130 and 040 (lakelands#2138): once no head vector came from an embedding's output, a compact may drop its value from the projection; every read answers as before, a record written with that text takes the same vector with no call, an earlier position reads as before and so does a rebuild", embedding }
check! { EMBED_ERROR_KEPT = a_failed_embedding_is_kept_through_a_compact, "130 and 040 (lakelands#2138): the recorded failure of a text is never dropped by a compact; a record written with that text after it reads the failure and calls no backend", embedding }
check! { EMBED_NAMES_LATEST = a_fill_after_a_retry_names_the_new_output_and_a_failure_is_carried, "053, and 022, extended: a failure is carried, and so is the answer of the retry `recompute` makes; a second record's fill of the same call then names the new answer, not the failure, and holds its vector", embedding }

/// The `output_recorded` events from `from` on: those that carry their
/// output, and those that name one by `output_at`.
async fn carried_and_named(
    store: &dyn LakeStore,
    from: Position,
) -> Result<(Vec<Event>, Vec<Event>), Failure> {
    let outputs = outputs_from(store, from).await?;
    let named = |e: &Event| {
        matches!(
            e.body,
            EventBody::OutputRecorded {
                output_at: Some(_),
                ..
            }
        )
    };
    Ok(outputs.into_iter().partition(|e| !named(e)))
}

/// The seam, input and `output_at` of an `output_recorded`.
fn call_of(e: &Event) -> Option<(&str, &str, Option<Position>)> {
    match &e.body {
        EventBody::OutputRecorded {
            seam,
            input,
            output_at,
            ..
        } => Some((seam, &input.0, *output_at)),
        _ => None,
    }
}

async fn a_vector_the_log_holds_is_named_by_its_position_not_carried_again(
    store: Store,
    given: Given,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(notes_by(&["title"], EMBED_MODEL, 2)).await?;
    let texts = ["Named harbour", "Named crane"];
    let keys: Vec<String> = (0..10).map(|i| format!("n{i}")).collect();
    for (i, key) in keys.iter().enumerate() {
        l.upsert("note", key, json!({"body": texts[i % 2]})).await?;
    }
    let from = store.head().await.must("reading the head")?;
    l.declare(notes_by(&["body"], EMBED_MODEL, 2)).await?;
    covered(&l, "note").await?;
    let (carried, named) = carried_and_named(store.as_ref(), from).await?;
    ensure!(
        carried.len() == 2 && named.len() == 8,
        "ten records share two texts: the log must hold two `output_recorded` carrying a \
         vector and eight naming one by `output_at`; it holds {} and {}",
        carried.len(),
        named.len()
    );
    for e in &named {
        let (seam, input, Some(at)) = call_of(e).expect("an output") else {
            unreachable!("a named output")
        };
        let held = outputs_from(store.as_ref(), at).await?;
        let first = held.first();
        ensure!(
            first.is_some_and(|h| h.position == at
                && call_of(h) == Some((seam, input, None))
                && matches!(&h.body, EventBody::OutputRecorded { output: Some(v), .. }
                    if v.as_str() == Some(EAST_WRITTEN))),
            "the fill at {} names the output at {at}; the feed from there must answer first \
             the event carrying that vector for the same seam and input; it answers {first:?}",
            e.position
        );
    }
    let all_east = async |store: &dyn LakeStore, what: &str| {
        for key in &keys {
            let r = read(doors(store).as_ref(), &owner(store), "note", key).await?;
            let v = value(&r, "vec").cloned();
            ensure!(
                is_east(&v),
                "{what}, `{key}` must hold (1, 0); it holds {v:?}"
            );
        }
        Ok::<_, Failure>(())
    };
    let calls = texts.map(embedded);
    all_east(store.as_ref(), "after the declaration").await?;
    store.rebuild().await.must("rebuilding the lake")?;
    all_east(store.as_ref(), "after a rebuild").await?;
    let store = opened(&given.reopen, store, None).await?;
    all_east(store.as_ref(), "opened again without a backend").await?;
    let scratch = super::export::Scratch::new(given.scratch.clone());
    let dir = scratch.dir("named");
    lakelands_core::export::write(store.as_ref(), &dir)
        .await
        .must("exporting the lake")?;
    let lake = store.lake().clone();
    let imported = (given.import)(dir, lake, None, with_embedder(None))
        .await
        .doing("importing the export into a fresh lake")?;
    all_east(imported.store.as_ref(), "imported from an export").await?;
    ensure!(
        texts.map(embedded) == calls && calls == [1, 1],
        "each text is embedded once and never again by a rebuild, a reopen or an import; \
         they were embedded {:?} times",
        texts.map(embedded)
    );
    Ok(())
}

async fn a_fill_after_a_retry_names_the_new_output_and_a_failure_is_carried(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(notes_by(&["title"], EMBED_MODEL, 2)).await?;
    let text = "Named retry";
    unplug_text(text);
    for key in ["n1", "n2"] {
        l.upsert("note", key, json!({"body": text})).await?;
    }
    let from = store.head().await.must("reading the head")?;
    l.declare(notes_by(&["body"], EMBED_MODEL, 2)).await?;
    covered(&l, "note").await?;
    let (failed, named) = carried_and_named(store.as_ref(), from).await?;
    ensure!(
        failed.len() == 2 && named.is_empty(),
        "the backend failed on {text:?} for both records: each failure is carried, so the \
         log holds two carried outputs and none named; it holds {} and {}",
        failed.len(),
        named.len()
    );
    let head = store.head().await.must("reading the head")?;
    let retried = Position(head.0 + 1);
    plug_text(text);
    recomputed(&l).await?;
    let (answered, named) = carried_and_named(store.as_ref(), retried).await?;
    let new = answered.first().map(|e| e.position);
    let names = named.first().and_then(call_of).and_then(|(_, _, at)| at);
    let (n1, n2) = (
        vec_of(store.as_ref(), "n1").await?,
        vec_of(store.as_ref(), "n2").await?,
    );
    ensure!(
        answered.len() == 1 && named.len() == 1 && names.is_some() && names == new,
        "`recompute` retries the failure once: the new answer is carried and the second \
         fill names it, the call's latest, not a failure; the log holds the carried \
         {answered:?} and the named {named:?}"
    );
    ensure!(
        is_east(&n1) && is_east(&n2),
        "both records hold the new answer's vector; they hold {n1:?} and {n2:?}"
    );
    Ok(())
}

check! { EMBED_FILL_REACTS = an_embedded_vector_recomputes_the_derived_fields_that_read_it, "012 and 022, extended: the field a vector fills is changed through the fold's ordinary path, so a derived field reading it is recomputed", embedding }

fn notes_with(vec: FieldDecl, extra: Vec<FieldDecl>) -> TypeDecl {
    let mut fields = vec![
        field("title", StorageKind::Text),
        field("body", StorageKind::Text),
        vec,
    ];
    fields.extend(extra);
    type_decl("note", fields)
}

/// `note` whose `vec` of `dimensions` embeds `from` with `model`.
pub(super) fn notes_by(from: &[&str], model: &str, dimensions: u32) -> TypeDecl {
    notes_with(embedding("vec", dimensions, from, model), vec![])
}

/// `note` computed again by the door: declared again it would settle nothing.
async fn recomputed(l: &Lake) -> Held {
    let what = Recompute::Type("note".into());
    let done = l.cat.recompute(&l.own, what).await;
    done.must("computing `note` again")?;
    crate::fixture::recovered(l, "note").await
}

/// Declare `note`, whose `vec` embeds `title` and `body`.
async fn notes(store: &dyn LakeStore) -> Result<Lake, Failure> {
    let l = Lake::of(store);
    l.declare(notes_by(&["title", "body"], EMBED_MODEL, 2))
        .await?;
    Ok(l)
}

async fn vec_of(store: &dyn LakeStore, key: &str) -> Result<Option<Value>, Failure> {
    let r = read(doors(store).as_ref(), &owner(store), "note", key).await?;
    Ok(value(&r, "vec").cloned())
}

/// Binds the suite's backend on the open lake.
fn bind_suites(store: &Store) -> Held {
    let bound = store.bind_embed(backing::embedder());
    bound.must("binding the suite's backend")
}

/// Whether `r` reads with the title `text` and a `vec` holding no value
/// and no error, and what it reads.
fn waiting_with(r: &Record, text: &str) -> (bool, String) {
    let (title, vec) = (value(r, "title"), value(r, "vec"));
    let error = r.meta.get("vec").and_then(|m| m.error.as_ref());
    let waits = title == Some(&json!(text)) && vec.is_none_or(Value::is_null) && error.is_none();
    let held = format!("{title:?}, `vec` {vec:?}, error {error:?}");
    (waits, held)
}

/// The vector (1, 0) as `output_recorded` carries it: the base64 of its
/// little-endian `f32`s.
const EAST_WRITTEN: &str = "AACAPwAAAAA=";

/// Whether a value is the vector (1, 0), however its numbers are written.
fn is_east(v: &Option<Value>) -> bool {
    v.as_ref()
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().map(Value::as_f64).collect::<Vec<_>>() == [Some(1.0), Some(0.0)])
}

async fn a_write_embeds_its_text_and_records_the_vector(store: Store) -> Held {
    let l = notes(store.as_ref()).await?;
    l.upsert(
        "note",
        "n1",
        json!({"title": "Write harbour", "body": "A write crane."}),
    )
    .await?;
    let text = "Write harbour\n\nA write crane.";
    let got = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        is_east(&got) && embedded(text) == 1,
        "`vec` embeds `title` and `body` joined with one blank line; after writing `n1` \
         the text {text:?} must have been embedded once ({} times) and `vec` read (1, 0), \
         but it reads {got:?}",
        embedded(text)
    );
    let recorded = recorded_outputs(store.as_ref()).await?;
    let [event] = recorded.as_slice() else {
        fail!(
            "one text was embedded, so the log holds one `output_recorded`; it holds {}",
            recorded.len()
        );
    };
    let EventBody::OutputRecorded {
        seam,
        field: named,
        output,
        ..
    } = &event.body
    else {
        return Err(Failure::new(
            "the feed answered another kind for `output_recorded`",
        ));
    };
    let want = format!("embed:{EMBED_MODEL}");
    ensure!(
        seam == &want
            && named.as_ref().is_some_and(|(t, k, f)| t.as_str() == "note"
                && k.as_str() == "n1"
                && f.as_str() == "vec")
            && event.procedure.as_ref().map(|p| p.name.as_str()) == Some(EMBED_MODEL),
        "the vector is recorded under the seam {want:?}, naming the field `note` `n1` `vec`, \
         with the model as its procedure; the log holds seam {seam:?}, field {named:?}, \
         procedure {:?}",
        event.procedure
    );
    ensure!(
        output.as_ref().and_then(Value::as_str) == Some(EAST_WRITTEN),
        "the vector (1, 0) is written into the log as the base64 of its little-endian \
         `f32`s, \"AACAPwAAAAA=\", and read as an array on the record; the event carries \
         {output:?}"
    );
    let r = l.read("note", "n1").await?;
    let meta = r.meta.get("vec");
    ensure!(
        meta.is_some_and(|m| m.procedure.as_deref() == Some(EMBED_MODEL)),
        "`vec`'s metadata names the model that made it, {EMBED_MODEL:?}, as its procedure; \
         it reads {meta:?}"
    );
    Ok(())
}

async fn the_same_text_is_embedded_once_whichever_record_asks(store: Store) -> Held {
    let l = notes(store.as_ref()).await?;
    let text = "Once harbour";
    for key in ["n1", "n2"] {
        l.upsert("note", key, json!({"title": text})).await?;
    }
    l.upsert("note", "n1", json!({"title": "Once elsewhere"}))
        .await?;
    l.upsert("note", "n1", json!({"title": text})).await?;
    let (n1, n2) = (
        vec_of(store.as_ref(), "n1").await?,
        vec_of(store.as_ref(), "n2").await?,
    );
    ensure!(
        embedded(text) == 1 && is_east(&n1) && is_east(&n2),
        "{text:?} was written to `n1`, to `n2`, and to `n1` again after another text: it \
         must have been embedded once, not {} times, and both records hold its vector \
         (they hold {n1:?} and {n2:?})",
        embedded(text)
    );
    let recorded = recorded_outputs(store.as_ref()).await?.len();
    ensure!(
        recorded == 2,
        "two distinct texts were embedded, so the log holds two `output_recorded`; a \
         record written with a text whose vector is recorded is filled in its own write. \
         It holds {recorded}"
    );
    Ok(())
}

async fn a_rebuild_reads_the_vectors_back_without_embedding(store: Store) -> Held {
    let l = notes(store.as_ref()).await?;
    let text = "Rebuilt harbour";
    l.upsert("note", "n1", json!({"title": text})).await?;
    let calls = embedded(text);
    store.rebuild().await.must("rebuilding the lake")?;
    let got = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        is_east(&got) && embedded(text) == calls,
        "after a rebuild `vec` must read the recorded (1, 0) with no new call; it reads \
         {got:?}, and the text was sent {} more times",
        embedded(text) - calls
    );
    Ok(())
}

fn is_unbound<T>(r: &lakelands_api::Result<T>) -> bool {
    matches!(r, Err(Error::Unbound { .. }))
}

/// What a declaration answered, for a failure message.
fn answered<T>(r: &lakelands_api::Result<T>) -> String {
    match r {
        Ok(_) => "it was accepted".into(),
        Err(e) => format!("\"{e}\""),
    }
}

/// [`notes_by`] `title` under [`EMBED_MODEL`], as the type `name`.
fn titled(name: &str, dimensions: u32) -> TypeDecl {
    let mut declared = notes_by(&["title"], EMBED_MODEL, dimensions);
    declared.name = name.into();
    declared
}

/// [`backing::embedder_as`], to open a lake with.
fn of(model: &str, dimensions: u32) -> Option<Arc<dyn lakelands_api::seam::EmbedBackend>> {
    Some(backing::embedder_as(model, dimensions))
}

/// `vec`'s coverage in `ty` as (embedded, due, failed), and `key`'s vector.
async fn waiting(
    store: &dyn LakeStore,
    ty: &str,
    key: &str,
) -> Result<((u64, u64, u64), Option<Value>), Failure> {
    let l = Lake::of(store);
    let c = l.cat.vector_coverage(&l.own, &ty.into()).await;
    let c = c.must("reading the coverage")?.data;
    let read = l.read(ty, key).await?;
    let [one] = &c[..] else {
        return Err(Failure::new(format!("`{ty}` has one embedding: {c:?}")));
    };
    let counts = (one.embedded, one.due, one.failed);
    Ok((counts, value(&read, "vec").cloned()))
}

async fn an_embedding_of_another_model_or_dimensions_is_declared_and_waits(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    for (ty, model, dimensions) in [("note", "another-model", 2), ("memo", EMBED_MODEL, 3)] {
        let mut declared = notes_by(&["title"], model, dimensions);
        declared.name = ty.into();
        l.declare(declared).await?;
        // A text of its own: a vector made for `memo` is no output `note` reads back.
        let title = format!("Other shape {ty}");
        l.upsert(ty, "n", json!({"title": title})).await?;
        let got = waiting(store.as_ref(), ty, "n").await?;
        ensure!(
            got == ((0, 1, 0), None),
            "`vec` of `{model}` in {dimensions} dimensions is taken and waits: {got:?}"
        );
    }
    // Bound first: a vector made in 2 dimensions would refuse the proposal of 3.
    let bind = |model| store.bind_embed(backing::embedder_as(model, 3));
    bind(EMBED_MODEL).must("binding a backend of 3 dimensions")?;
    l.migrate(notes_by(&["title"], EMBED_MODEL, 2)).await?;
    let (to, report) = (notes_by(&["title"], EMBED_MODEL, 3), Default::default());
    let migration = Box::new(migration(to));
    let write = ProposedWrite::Migrate { migration, report };
    let Ok(Outcome::Proposed { proposal, .. }) = l.cat.propose(&l.own, write, "v".into()).await
    else {
        return Err(Failure::new("proposing 3 dimensions"));
    };
    bind("another-model").must("binding a backend of another model")?;
    let accepted = l.cat.accept(&l.own, &proposal).await;
    accepted.must("accepting it under a backend of another model")?;
    let got = waiting(store.as_ref(), "note", "n").await?;
    ensure!(
        got == ((0, 1, 0), None),
        "the accepted `vec` of 3 dimensions waits: {got:?}"
    );
    Ok(())
}

async fn an_embedding_declared_without_a_backend_waits_for_its_bind(
    store: Store,
    reopen: Reopen,
) -> Held {
    let mut store = opened(&reopen, store, None).await?;
    let l = Lake::of(store.as_ref());
    l.declare(notes_by(&["title"], EMBED_MODEL, 2)).await?;
    l.upsert("note", "n", json!({"title": "Unbound quay"}))
        .await?;
    for embed in [None, of("another-model", 2), of(EMBED_MODEL, 3)] {
        store = opened(&reopen, store, embed).await?;
        let got = waiting(store.as_ref(), "note", "n").await?;
        ensure!(got == ((0, 1, 0), None), "`vec` waits: {got:?}");
    }
    bind_suites(&store)?;
    settled(store.as_ref()).await?;
    let got = waiting(store.as_ref(), "note", "n").await?;
    ensure!(
        got.0 == (1, 0, 0) && is_east(&got.1),
        "the bind fills what waits: {got:?}"
    );
    let (long, twice) = (format!("{LONG} quay"), format!("{TWICE} quay"));
    let two = "answered 2 vectors for 1 texts";
    for (text, asked, kept, said) in [
        (&long, 1, 2, LONG_SAID),
        (&long, 2, 2, LONG_SAID),
        (&twice, 1, 3, two),
    ] {
        let l = Lake::of(store.as_ref());
        if asked == 1 {
            l.upsert("note", "n", json!({"title": text})).await?;
        }
        let sent = came(|| async { embedded(text) >= asked }).await;
        let got = waiting(store.as_ref(), "note", "n").await?;
        let error = format!("{:?}", l.read("note", "n").await?.meta.get("vec"));
        let outputs = recorded_outputs(store.as_ref()).await?.len();
        ensure!(
            sent && got == ((0, 1, 1), None) && error.contains(said) && outputs == kept,
            "3 numbers for 2, or 2 vectors for a text, fail the call, asked again at the next \
             open: {got:?}, error {error}, sent {sent}, {outputs} outputs"
        );
        store = opened(&reopen, store, of(EMBED_MODEL, 2)).await?;
    }
    Ok(())
}

async fn a_vector_of_other_dimensions_is_not_the_calls_output(
    store: Store,
    reopen: Reopen,
) -> Held {
    let store = opened(&reopen, store, of(EMBED_MODEL, 3)).await?;
    let l = Lake::of(store.as_ref());
    let (text, shared) = ("held-widened pier", json!({"title": "Shared quay"}));
    l.declare(titled("memo", 3)).await?;
    l.upsert("memo", "asked", shared.clone()).await?;
    l.declare(titled("pier", 2)).await?;
    l.upsert("pier", "s", shared.clone()).await?;
    l.declare(titled("berth", 2)).await?;
    l.upsert("berth", "s", shared.clone()).await?;
    l.upsert("pier", "p", json!({"title": text})).await?;
    bind_suites(&store)?;
    let sent = came(|| async { embedded(text) == 1 }).await;
    l.migrate(titled("pier", 3)).await?;
    l.migrate(type_decl("berth", vec![searchable("title")]))
        .await?;
    l.upsert("memo", "before", shared.clone()).await?;
    let before = waiting(store.as_ref(), "memo", "before").await?;
    release(text);
    // A write that owes a call answers after the one in flight is recorded.
    l.declare(notes_by(&["title"], EMBED_MODEL, 2)).await?;
    l.upsert("note", "n", json!({"title": "Widened quay"}))
        .await?;
    let got = waiting(store.as_ref(), "note", "n").await?;
    ensure!(got.0 == (1, 0, 0), "`vec` is filled first: {got:?}");
    let got = waiting(store.as_ref(), "pier", "p").await?;
    ensure!(
        sent && got == ((0, 2, 0), None),
        "an answer of 2 dimensions, come after `vec` became 3, leaves it waiting \
         without an error: {got:?}, sent {sent}"
    );
    l.upsert("memo", "after", shared).await?;
    let after = waiting(store.as_ref(), "memo", "after").await?;
    let asked = embedded("Shared quay");
    ensure!(
        before.0 == (2, 0, 0) && after == ((3, 0, 0), before.1.clone()) && asked == 2,
        "a text's vector of 3 numbers fills a new record before and after the late answer \
         of 2, unasked: {before:?}, {after:?}, asked {asked}"
    );
    let store = opened(&reopen, store, None).await?;
    let l = Lake::of(store.as_ref());
    l.upsert("memo", "m", json!({"title": "Widened quay"}))
        .await?;
    let got = waiting(store.as_ref(), "memo", "m").await?;
    ensure!(
        got == ((3, 1, 0), None),
        "the same text over 3 dimensions waits without an error: {got:?}"
    );
    let wider = store.bind_embed(backing::embedder_as(EMBED_MODEL, 3));
    wider.must("binding a backend of 3 dimensions")?;
    settled_of(store.as_ref(), "memo").await?;
    let got = waiting(store.as_ref(), "memo", "m").await?.1;
    let width = got.as_ref().and_then(Value::as_array).map(Vec::len);
    ensure!(
        width == Some(3),
        "the bind makes a vector of 3 numbers: {got:?}"
    );
    Ok(())
}

async fn an_embedding_redeclared_over_other_fields_waits_and_fills(
    store: Store,
    reopen: Reopen,
) -> Held {
    let store = opened(&reopen, store, Some(backing::embedder())).await?;
    let quays_of = |from: &[&str]| {
        let vec = embedding("vec", 2, from, EMBED_MODEL);
        let body = field("body", StorageKind::Text);
        type_decl("note", vec![searchable("title"), body, vec])
    };
    let l = Lake::of(store.as_ref());
    l.declare(quays_of(&["title", "body"])).await?;
    let narrowed = json!({"title": "Narrowed quay", "body": "Narrowed body"});
    l.upsert("note", "n", narrowed).await?;
    let store = opened(&reopen, store, None).await?;
    let l = Lake::of(store.as_ref());
    l.declare(quays_of(&["title"])).await?;
    let got = waiting(store.as_ref(), "note", "n").await?;
    let hybrid = quay(store.as_ref(), None).await;
    let words = Search {
        ty: "note".into(),
        ..doc_search(SearchMode::lexical("narrowed"))
    };
    let words = l.cat.search(&l.own, words).await;
    let words = words.must("a word search while `vec` waits")?.data;
    let unranked = hybrid.as_ref().ok().and_then(|h| h.unranked.as_ref());
    let unbound = matches!(unranked.map(|u| &u.why), Some(Error::Unbound { .. }));
    ensure!(
        got == ((0, 1, 0), None) && unbound && words.hits.len() == 1,
        "redeclared over `title` alone, the old vector is gone, a hybrid search leaves it \
         unranked as unbound and words are still found: {got:?}, {}, {words:?}",
        answered(&hybrid)
    );
    bind_suites(&store)?;
    settled(store.as_ref()).await?;
    let got = waiting(store.as_ref(), "note", "n").await?;
    ensure!(
        got.0 == (1, 0, 0) && embedded("Narrowed quay") == 1,
        "the bind makes `vec` of `title` alone: {got:?}"
    );
    Ok(())
}

async fn a_changed_embedding_is_due_on_every_live_record_and_an_unchanged_one_embeds_nothing_new(
    store: Store,
) -> Held {
    let l = notes(store.as_ref()).await?;
    let records = [
        ("n1", "Redeclared north", "Redeclared shared body"),
        ("n2", "Redeclared south", "Redeclared shared body"),
        ("n3", "Redeclared west", "Redeclared own body"),
    ];
    for (key, title, body) in records {
        l.upsert("note", key, json!({"title": title, "body": body}))
            .await?;
    }
    // Now made from `body` alone: two distinct texts for three records.
    l.declare(notes_by(&["body"], EMBED_MODEL, 2)).await?;
    covered(&l, "note").await?;
    let (shared, own_body) = (
        embedded("Redeclared shared body"),
        embedded("Redeclared own body"),
    );
    let mut filled = Vec::new();
    for (key, _, _) in records {
        filled.push(vec_of(store.as_ref(), key).await?);
    }
    ensure!(
        shared == 1 && own_body == 1 && filled.iter().all(is_east),
        "after `vec` was declared again from `body` alone, every live record is due: the \
         two distinct bodies must each be embedded once (they were {shared} and \
         {own_body} times) and every record hold a vector ({filled:?})"
    );
    l.declare(notes_by(&["body"], EMBED_MODEL, 2)).await?;
    ensure!(
        embedded("Redeclared shared body") == 1 && embedded("Redeclared own body") == 1,
        "declaring `vec` again unchanged reads the recorded vectors back; the bodies were \
         embedded {} and {} times",
        embedded("Redeclared shared body"),
        embedded("Redeclared own body")
    );
    Ok(())
}

async fn a_redeclaration_that_computes_nothing_differently_derives_no_record_again(
    store: Store,
) -> Held {
    let l = notes(store.as_ref()).await?;
    // A text the backend failed on is retried by whatever derives the record
    // again, so the retry shows whether anything did.
    let text = "Plain harbour";
    unplug_text(text);
    l.upsert("note", "n1", json!({"title": text})).await?;
    ensure!(
        vec_of(store.as_ref(), "n1").await?.is_none(),
        "the backend failed on {text:?}: `vec` holds no value"
    );
    plug_text(text);
    // A plain field added: the declaration differs, what `vec` computes does not.
    let plain = notes_with(
        embedding("vec", 2, &["title", "body"], EMBED_MODEL),
        vec![field("shelf", StorageKind::Text)],
    );
    l.declare(plain).await?;
    let live = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        live.is_none(),
        "adding a plain field to `note` computes nothing differently: no record is derived \
         again, so the failed `vec` is not retried; it reads {live:?}"
    );
    store.rebuild().await.must("rebuilding the lake")?;
    let rebuilt = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        rebuilt.is_none(),
        "the fold of the log, which holds that declaration, derives no record again: the \
         failed `vec` is not retried; after a rebuild it reads {rebuilt:?}"
    );
    // A changed computing input is computed again.
    l.declare(notes_with(
        embedding("vec", 2, &["title"], EMBED_MODEL),
        vec![field("shelf", StorageKind::Text)],
    ))
    .await?;
    crate::fixture::recovered(&l, "note").await?;
    let again = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        is_east(&again),
        "`vec` made from `title` alone is computed again for every live record, which \
         retries the failure; it reads {again:?}"
    );
    Ok(())
}

async fn a_recompute_of_a_type_with_a_derived_field_retries_its_failed_embedding(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    // `embedded` lists no input: the lake completes it, the door does not.
    let flag = derived("embedded", StorageKind::Boolean, "vec is not null", &[]);
    l.declare(notes_with(
        embedding("vec", 2, &["title"], EMBED_MODEL),
        vec![flag],
    ))
    .await?;
    let text = "Recompute derived harbour";
    unplug_text(text);
    l.upsert("note", "n1", json!({"title": text})).await?;
    ensure!(
        vec_of(store.as_ref(), "n1").await?.is_none() && embedded(text) == 1,
        "the backend failed on {text:?}: `vec` holds no value after one call"
    );
    plug_text(text);
    recomputed(&l).await?;
    let got = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        embedded(text) == 2 && is_east(&got),
        "`recompute` of `note` calls once more for the failed text, though `embedded` was \
         declared with no input; it was sent {} times in all and `vec` reads {got:?}",
        embedded(text)
    );
    Ok(())
}

/// A lake of `spot`s whose `name` is looked up from `code` by the backing
/// under `token`, with `s1` written while the backing failed and the
/// backing back; the calls made so far.
async fn spot_failed(
    store: &dyn LakeStore,
    token: &str,
    spot: &TypeDecl,
) -> Result<(Lake, usize), Failure> {
    use crate::backing::{made, plug, unplug};
    let l = super::backings::places(store, json!({"token": token, "echo": "code"})).await?;
    l.declare(spot.clone()).await?;
    unplug(token);
    l.upsert("spot", "s1", json!({"code": "AT"})).await?;
    plug(token);
    Ok((l, made(token)))
}

async fn a_description_edit_of_a_function_backed_type_with_unlisted_inputs_derives_nothing(
    store: Store,
) -> Held {
    use crate::backing::made;
    let token = "edit_unlisted";
    let bare = computed_by("name", StorageKind::Text, "lookup", &[]);
    let spot = |code: FieldDecl| type_decl("spot", vec![code, bare.clone()]);
    let (l, calls) = spot_failed(
        store.as_ref(),
        token,
        &spot(field("code", StorageKind::Text)),
    )
    .await?;
    let before = store.head().await.must("reading the head")?;
    let mut edited = field("code", StorageKind::Text);
    edited.description = Some("the code of the spot".into());
    l.declare(spot(edited)).await?;
    let appended = events_from(store.as_ref(), before.next()).await?;
    let records = appended
        .iter()
        .filter(|e| !matches!(&e.body, EventBody::Declared { .. }))
        .count();
    let r = l.read("spot", "s1").await?;
    ensure!(
        made(token) == calls && records == 0 && value(&r, "name").is_none(),
        "a description edit of `spot`, whose `name` lists no input, computes nothing \
         differently: no call (made {} more), no event but the declaration ({records}), and \
         the failed `name` is not retried; it reads {:?}",
        made(token) - calls,
        value(&r, "name")
    );
    Ok(())
}

async fn a_changed_function_declaration_derives_the_live_records_again(store: Store) -> Held {
    use crate::backing::made;
    let token = "edit_inputs";
    let spot = |inputs: &[&str]| {
        let name = computed_by("name", StorageKind::Text, "lookup", inputs);
        let fields = vec![
            field("code", StorageKind::Text),
            field("alt", StorageKind::Text),
        ];
        type_decl("spot", [fields, vec![name]].concat())
    };
    let (l, calls) = spot_failed(store.as_ref(), token, &spot(&["code"])).await?;
    l.declare(spot(&["code", "alt"])).await?;
    let r = filled(&l, "spot", "s1", "name").await?;
    ensure!(
        made(token) > calls && value(&r, "name").is_some(),
        "`name` listing another input is a changed computing declaration: the live record is \
         derived again, so the failed call is made again (made {} more) and `name` fills; it \
         reads {:?}",
        made(token) - calls,
        value(&r, "name")
    );
    Ok(())
}

async fn a_record_with_nothing_to_embed_holds_no_vector_and_embeds_nothing(store: Store) -> Held {
    let l = notes(store.as_ref()).await?;
    l.upsert("note", "n1", json!({"title": ""})).await?;
    let r = l.read("note", "n1").await?;
    let meta = r.meta.get("vec");
    ensure!(
        value(&r, "vec").is_none()
            && meta.is_some_and(|m| m.error.is_none())
            && recorded_outputs(store.as_ref()).await?.is_empty(),
        "`n1` has no text to embed: `vec` holds no value, keeps metadata without an error, \
         and nothing is recorded; it reads {:?} with metadata {meta:?}",
        value(&r, "vec")
    );
    let text = "Later harbour";
    l.upsert("note", "n1", json!({"title": text})).await?;
    let got = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        is_east(&got) && embedded(text) == 1,
        "writing a title later makes `vec` due: {text:?} must be embedded once ({} times) \
         and `vec` read (1, 0); it reads {got:?}",
        embedded(text)
    );
    Ok(())
}

async fn a_failed_embedding_clears_the_field_and_a_redeclaration_retries_it(store: Store) -> Held {
    let l = notes(store.as_ref()).await?;
    let text = "Retried harbour";
    unplug_text(text);
    l.upsert("note", "n1", json!({"title": text})).await?;
    // A second record with the same text reads the recorded failure.
    l.upsert("note", "n2", json!({"title": text})).await?;
    let r = l.read("note", "n1").await?;
    let meta = r.meta.get("vec");
    ensure!(
        value(&r, "vec").is_none()
            && meta
                .is_some_and(|m| m.error.is_some() && m.procedure.as_deref() == Some(EMBED_MODEL))
            && embedded(text) == 1,
        "the backend failed on {text:?}: `vec` holds no value and its metadata carries the \
         reason and the model; it reads {:?} with metadata {meta:?}, after {} calls",
        value(&r, "vec"),
        embedded(text)
    );
    // A later write of another field does not retry it.
    l.upsert("note", "n1", json!({"body": ""})).await?;
    let before = embedded(text);
    plug_text(text);
    recomputed(&l).await?;
    let (n1, n2) = (
        vec_of(store.as_ref(), "n1").await?,
        vec_of(store.as_ref(), "n2").await?,
    );
    ensure!(
        before == 1 && embedded(text) == 2 && is_east(&n1) && is_east(&n2),
        "`recompute` of `note` retries the recorded failure: {text:?} must be sent once \
         more for both records that hold it (twice in all, not {}), and the later output \
         holds, so `vec` reads (1, 0) on both; they read {n1:?} and {n2:?}",
        embedded(text)
    );
    Ok(())
}

/// Write `title` as `key`, then overwrite it, so no head vector comes from the
/// output recorded for `title`; the position the first write is visible from.
async fn superseded(
    store: &dyn LakeStore,
    l: &Lake,
    key: &str,
    title: &str,
) -> Result<Position, Failure> {
    l.upsert("note", key, json!({"title": title})).await?;
    let at = store.head().await.must("reading the head")?;
    l.upsert("note", key, json!({"title": format!("{title}, changed")}))
        .await?;
    Ok(at)
}

async fn vec_at(l: &Lake, key: &str, at: Position) -> Result<Option<Value>, Failure> {
    let got = l
        .cat
        .get(&l.own, &TypeName::from("note"), get_at(key, Some(at)))
        .await
        .must("reading a note as of an earlier position")?;
    Ok(value(&got.data, "vec").cloned())
}

async fn a_rebuilt_projection_reads_a_vector_output_as_the_replay_does(store: Store) -> Held {
    let l = notes(store.as_ref()).await?;
    let text = "Layout harbour";
    let at = superseded(store.as_ref(), &l, "n1", text).await?;
    let calls = embedded(text);
    store.rebuild().await.must("rebuilding the lake")?;
    l.upsert("note", "n2", json!({"title": text})).await?;
    let (n2, then) = (
        vec_of(store.as_ref(), "n2").await?,
        vec_at(&l, "n1", at).await?,
    );
    ensure!(
        is_east(&n2) && is_east(&then) && embedded(text) == calls,
        "after a rebuild a record written with {text:?} must take the recorded (1, 0) with no \
         call, and `n1` as of {at} read it too; they read {n2:?} and {then:?}, with {} new calls",
        embedded(text) - calls
    );
    Ok(())
}

async fn an_output_no_head_vector_came_from_leaves_the_projection_and_is_read_from_the_log(
    store: Store,
) -> Held {
    let l = notes(store.as_ref()).await?;
    let text = "Cold harbour";
    let at = superseded(store.as_ref(), &l, "n1", text).await?;
    let calls = embedded(text);
    let head = store.head().await.must("reading the head")?;
    let report = store.compact().await.must("compacting the lake")?;
    ensure!(
        report.head == head,
        "a compact moved the head to {}",
        report.head
    );
    l.upsert("note", "n2", json!({"title": text})).await?;
    let (n2, then) = (
        vec_of(store.as_ref(), "n2").await?,
        vec_at(&l, "n1", at).await?,
    );
    ensure!(
        is_east(&n2) && is_east(&then) && embedded(text) == calls,
        "after a compact a record written with {text:?} must take the recorded (1, 0) from the \
         log with no call, and `n1` as of {at} read it too; they read {n2:?} and {then:?}, with \
         {} new calls",
        embedded(text) - calls
    );
    store.rebuild().await.must("rebuilding the lake")?;
    l.upsert("note", "n3", json!({"title": text})).await?;
    let n3 = vec_of(store.as_ref(), "n3").await?;
    ensure!(
        is_east(&n3) && embedded(text) == calls,
        "after a compact and a rebuild a write of {text:?} reads (1, 0), not {n3:?}, and calls \
         no backend ({} new calls)",
        embedded(text) - calls
    );
    Ok(())
}

async fn a_failed_embedding_is_kept_through_a_compact(store: Store) -> Held {
    let l = notes(store.as_ref()).await?;
    let text = "Kept failing harbour";
    unplug_text(text);
    l.upsert("note", "n1", json!({"title": text})).await?;
    let calls = embedded(text);
    store.compact().await.must("compacting the lake")?;
    l.upsert("note", "n2", json!({"title": text})).await?;
    let r = l.read("note", "n2").await?;
    let failed = r.meta.get("vec").is_some_and(|m| m.error.is_some());
    ensure!(
        value(&r, "vec").is_none() && failed && embedded(text) == calls,
        "after a compact a record written with the failed {text:?} reads the recorded failure \
         and calls no backend; `vec` reads {:?}, its metadata {:?}, with {} new calls",
        value(&r, "vec"),
        r.meta.get("vec"),
        embedded(text) - calls
    );
    Ok(())
}

async fn an_embedded_vector_recomputes_the_derived_fields_that_read_it(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let has = derived(
        "embedded",
        StorageKind::Boolean,
        "vec is not null",
        &["vec"],
    );
    l.declare(notes_with(
        embedding("vec", 2, &["title"], EMBED_MODEL),
        vec![has],
    ))
    .await?;
    l.upsert("note", "n1", json!({"title": "Reacting harbour"}))
        .await?;
    let r = l.read("note", "n1").await?;
    ensure!(
        value(&r, "embedded") == Some(&json!(true)),
        "`embedded` is `vec is not null`; the vector's fill is a change of `vec`, so it \
         must read true, but reads {:?}",
        value(&r, "embedded")
    );
    Ok(())
}

check! { EMBED_BESIDE_BACKLOG = a_write_beside_a_backlog_waits_for_the_batch_in_flight_and_its_own, "022, extended, and 008: while the embeddings a declaration made due over a type are being made, a write that owes nothing answers at once, and one that owes a call answers after the batch in flight and its own, its field visible from its answer, while the rest is still being made; the declaration answers once in force (136), and the lake makes the rest, each text once", embedding }
check! { EMBED_ORPHAN_SWEEP = a_sweep_whose_caller_went_away_is_finished_by_the_lake, "022, extended, and 136: the embeddings a declaration whose caller went away made due wait for no one; the lake makes every one of them by itself, each text once, and a later write that owes a call answers at its own output, no batch of theirs after it", embedding }
check! { EMBED_CALLER_LEFT = a_declaration_in_force_is_swept_wherever_its_caller_left, "136 (lakelands#2351): a declaration whose caller goes away at any of its waits, declared, added as a field or migrated to, is swept by the lake once it is in force, with no later write", embedding }
check! { RECORD_CALLER_LEFT = a_stored_record_is_embedded_wherever_its_caller_left, "136 (lakelands#2367): a caller of a record write who goes away at any of its waits leaves no work undone: a record that is stored gets its embedding with no further write", embedding }
check! { SETTING_CALLER_LEFT = a_stored_setting_has_its_index_built_wherever_its_caller_left, "136 (lakelands#2367): a caller who sets `sort_index.<type>` and goes away at any of its waits leaves no build undone: once the setting is stored the index is built, and `describe` names no field of the type `building`, with no further write" }
check! { DECLARED_IN_FORCE = a_declaration_answers_in_force_before_the_embeddings_it_made_due, "136 (lakelands#2265): a declaration that makes embeddings due answers once it is in force, before they are made: as of its answer `vector_coverage` counts its records due and the record whose text the backend holds holds no vector; the lake then makes every one by itself, each text once", embedding }
check! { EMBED_SWEEP_REKEYED = a_rekey_while_a_type_is_embedded_leaves_every_record_embedded_once, "022, extended, and 027: a re-key that lands while the embeddings a declaration made due over its type are being made answers at once, and every record is then embedded under its new key, each text once", embedding }

/// `doc`, keyed by the writer, with `code` and `body`, holding `N` records
/// fed before it has an embedding: `m000` on, `code` `a000` on. Answers
/// their texts; the text of each record in `held` starts `held-`, and the
/// suite's backend holds the request carrying it until it is released.
async fn backlog(l: &Lake, tag: &str, held: &[usize]) -> Result<Vec<String>, Failure> {
    l.declare(coded()).await?;
    let text = |i: usize| match held.contains(&i) {
        true => format!("held-{tag}-{i}"),
        false => format!("{tag} {i}"),
    };
    let texts: Vec<String> = (0..N).map(text).collect();
    let record = |(i, t): (usize, &String)| {
        source_record(
            "doc",
            &format!("m{i:03}"),
            json!({"code": format!("a{i:03}"), "body": t}),
        )
    };
    let fut = l.ingest("feed", texts.iter().enumerate().map(record).collect());
    fut.await.must("feeding the records")?;
    Ok(texts)
}

/// `doc` with `code`, which every record holds, and `body`.
fn coded() -> TypeDecl {
    let code = FieldDecl {
        required: true,
        ..sourced("code", StorageKind::Text)
    };
    type_decl("doc", vec![code, sourced("body", StorageKind::Text)])
}

/// Records [`backlog`] holds: four batches of the store's.
const N: usize = 200;

/// Whether `done` comes to hold within five seconds.
async fn came<F: std::future::Future<Output = bool>>(done: impl Fn() -> F) -> bool {
    for _ in 0..1_000 {
        if done().await {
            return true;
        }
        crate::fixture::pause(std::time::Duration::from_millis(5)).await;
    }
    false
}

/// The embedding of `body` added to `doc`.
fn embedded_over(l: &Lake) -> Caller<'_, Held> {
    Box::pin(async move {
        let vec = embedding("vec", 2, &["body"], EMBED_MODEL);
        let added = l.cat.add_field(&l.own, &"doc".into(), vec).await;
        added.must("adding `vec` over `doc`").map(drop)
    })
}

/// Whether the first request of `doc`'s backlog reached the backend.
async fn first_held(texts: &[String]) -> Held {
    ensure!(
        came(|| async { embedded(&texts[0]) == 1 }).await,
        "the first request of `vec`'s backlog never reached the backend"
    );
    Ok(())
}

/// Every record of `doc` holds a vector, and each text was sent once.
async fn each_once(store: &dyn LakeStore, texts: &[String]) -> Held {
    let c = store.vector_coverage(&"doc".into()).await;
    let c = c.must("asking vector_coverage of `doc`")?;
    let twice: Vec<&String> = texts.iter().filter(|t| embedded(t) != 1).collect();
    ensure!(
        matches!(c.as_slice(), [one] if one.embedded == N as u64 && one.due == 0)
            && twice.is_empty(),
        "every one of the {N} records holds its vector and each text was sent once; \
         vector_coverage answered {c:?}, and these texts were not sent once: {twice:?}"
    );
    Ok(())
}

async fn a_write_beside_a_backlog_waits_for_the_batch_in_flight_and_its_own(store: Store) -> Held {
    let token = "beside_a_backlog";
    let l =
        super::backings::places(store.as_ref(), json!({"token": token, "echo": "code"})).await?;
    l.declare(type_decl("memo", vec![field("text", StorageKind::Text)]))
        .await?;
    let texts = backlog(&l, "beside", &[0, 150]).await?;
    // The declaration answers once in force, its sweep the lake's (136).
    embedded_over(&l).await?;
    first_held(&texts).await?;
    l.upsert("memo", "m", json!({"text": "aside"})).await?;
    let last = || embedded(&texts[N - 1]);
    ensure!(
        last() == 0,
        "a write that owes nothing answers while the backlog's first request is held: \
         the backlog's last text must not be sent yet, and was sent {} times",
        last()
    );
    let before = store.head().await.must("reading the head")?;
    let own: Caller<'_, Result<Option<Outcome>, Failure>> = Box::pin(async {
        l.upsert("place", "p1", json!({"code": "AT"}))
            .await
            .map(Some)
    });
    let freed: Caller<'_, Result<Option<Outcome>, Failure>> = Box::pin(async {
        let moved = || async { store.head().await.is_ok_and(|h| h > before) };
        ensure!(came(moved).await, "the write of `p1` was never appended");
        release(&texts[0]);
        Ok(None)
    });
    let [own, released] = <[_; 2]>::try_from(join_all(vec![own, freed]).await)
        .map_err(|_| Failure::new("two callers answer two outcomes"))?;
    let (at, _) = (own?.map(|o| o.position()), released?);
    let got = l.cat.get(&l.own, &"place".into(), get_at("p1", at)).await;
    let got = got.must("reading `p1` at its answer")?.data.fields;
    let name = got.get("name").cloned();
    ensure!(
        name == Some(json!("AT")) && last() == 0,
        "a write whose own call is due answers after the batch in flight and its own, \
         while the backlog waits at its held request: as of its answer {at:?} `name` \
         reads {name:?}, and the backlog's last text was sent {} times",
        last()
    );
    release(&texts[150]);
    covered(&l, "doc").await?;
    each_once(store.as_ref(), &texts).await
}

async fn a_sweep_whose_caller_went_away_is_finished_by_the_lake(store: Store) -> Held {
    let token = "abandoned_sweep";
    let config = json!({"token": token, "echo": "code"});
    let l = super::backings::places(store.as_ref(), config).await?;
    let texts = backlog(&l, "abandoned", &[0]).await?;
    // The declaration's caller goes away, at its answer or before it, while
    // the first request of its sweep is held.
    let mut declared = embedded_over(&l);
    std::future::poll_fn(|cx| match declared.as_mut().poll(cx) {
        _ if embedded(&texts[0]) == 1 => std::task::Poll::Ready(()),
        std::task::Poll::Ready(_) => std::task::Poll::Ready(()),
        std::task::Poll::Pending => std::task::Poll::Pending,
    })
    .await;
    drop(declared);
    first_held(&texts).await?;
    release(&texts[0]);
    covered(&l, "doc").await?;
    each_once(store.as_ref(), &texts).await?;
    let mut last = Vec::new();
    for code in ["AT", "BE"] {
        let answered = l.upsert("place", code, json!({"code": code})).await?;
        last.push(answered.position() == store.head().await.must("reading the head")?);
    }
    ensure!(
        last == [true, true],
        "the sweep was the lake's, finished without a later write: each write that owes a \
         call answers the head at its own output, with no batch of the sweep after it; \
         {last:?}"
    );
    Ok(())
}

async fn a_declaration_in_force_is_swept_wherever_its_caller_left(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    for door in ["declare", "add_field", "migrate"] {
        let (mut left, mut in_force, mut answered) = (0, 0, false);
        while !answered {
            left += 1;
            let ty = format!("{door}_{left}");
            let text = format!("held-{ty}");
            let to = titled(&ty, 2);
            let mut plain = to.clone();
            plain.fields.retain(|f| f.name.as_str() != "vec");
            l.declare(plain).await?;
            l.upsert(&ty, "n", json!({"title": text})).await?;
            let m = lakelands_api::write::Migration::to(to.clone());
            let report = l.cat.migrate(&l.own, m.clone()).await;
            let report = report.must("the preflight")?.data.report_id;
            let declared: Caller<'_, Held> = match door {
                "declare" => Box::pin(async { l.declare(to).await.map(drop) }),
                "migrate" => Box::pin(async {
                    let applied = l.cat.migrate_apply(&l.own, m, &report).await;
                    applied.must("applying the migration").map(drop)
                }),
                _ => Box::pin(async {
                    let vec = embedding("vec", 2, &["title"], EMBED_MODEL);
                    let added = l.cat.add_field(&l.own, &ty.as_str().into(), vec).await;
                    added.must("adding `vec`").map(drop)
                }),
            };
            answered = left_at(left, declared).await?;
            let of_ty = ty.as_str().into();
            let covers = || store.vector_coverage(&of_ty);
            let stands = || async { covers().await.is_ok_and(|c| !c.is_empty()) };
            let stands = came(stands).await;
            release(&text);
            // One that never came in force owes no sweep.
            if !stands {
                continue;
            }
            in_force += u32::from(!answered);
            let vec = settled_of(store.as_ref(), &ty).await?;
            ensure!(
                (vec.embedded, vec.due) == (1, 0),
                "`{door}` in force, its caller gone at wait {left}, is swept with no later \
                 write; vector_coverage answered {vec:?}"
            );
        }
        ensure!(in_force > 0, "`{door}` came in force after its caller left");
    }
    Ok(())
}

/// Poll `call` until its caller goes away at its wait number `left`, or is
/// answered: whether it was.
async fn left_at(left: u32, mut call: Caller<'_, Held>) -> Result<bool, Failure> {
    let mut waits = 0;
    std::future::poll_fn(|cx| {
        let polled = call.as_mut().poll(cx);
        waits += 1;
        match polled {
            Poll::Ready(held) => Poll::Ready(held.map(|()| true)),
            Poll::Pending if waits == left => Poll::Ready(Ok(false)),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

async fn a_stored_record_is_embedded_wherever_its_caller_left(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(titled("noted", 2)).await?;
    let (mut left, mut stored, mut answered) = (0, 0, false);
    while !answered {
        left += 1;
        let key = format!("n{left}");
        let title = json!({"title": format!("left at wait {left}")});
        let wrote = Box::pin(async { l.upsert("noted", &key, title).await.map(drop) });
        answered = left_at(left, wrote).await?;
        // One that was never stored owes no vector.
        if !came(|| async { l.read("noted", &key).await.is_ok() }).await {
            continue;
        }
        stored += u32::from(!answered);
        let vec = settled_of(store.as_ref(), "noted").await?;
        ensure!(
            vec.due == 0,
            "a record stored, its caller gone at wait {left}, is embedded with no later \
             write; vector_coverage answered {vec:?}"
        );
    }
    ensure!(stored > 0, "a record was stored after its caller left");
    Ok(())
}

async fn a_stored_setting_has_its_index_built_wherever_its_caller_left(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let (mut left, mut stored, mut answered) = (0, 0, false);
    while !answered {
        left += 1;
        let ty = format!("row_{left}");
        l.declare(crate::fixture::type_of(&ty, &[("n", StorageKind::Number)]))
            .await?;
        l.upsert(&ty, "r", json!({"n": 1})).await?;
        let key = format!("sort_index.{ty}");
        let set = Box::pin(async { l.set(&key, json!(["n"])).await.map(drop) });
        answered = left_at(left, set).await?;
        if !came(|| async { l.read("sys.setting", &key).await.is_ok() }).await {
            continue;
        }
        stored += u32::from(!answered);
        let whole = || async {
            let d = l.describe_type(&ty).await;
            d.is_ok_and(|d| d.lifecycle.building.is_empty())
        };
        ensure!(
            came(whole).await,
            "a setting stored, its caller gone at wait {left}, has its index built with no \
             later write; `describe` still names a field `building`"
        );
    }
    ensure!(stored > 0, "a setting was stored after its caller left");
    Ok(())
}

async fn a_declaration_answers_in_force_before_the_embeddings_it_made_due(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let texts = backlog(&l, "in_force", &[0]).await?;
    let mut doc = coded();
    doc.fields.push(embedding("vec", 2, &["body"], EMBED_MODEL));
    l.declare(doc).await?;
    let c = l.cat.vector_coverage(&l.own, &"doc".into()).await;
    let c = c.must("asking vector_coverage of `doc`")?.data;
    let first = value(&l.read("doc", "m000").await?, "vec").cloned();
    let due = matches!(c.as_slice(), [one] if one.due > 0);
    release(&texts[0]);
    ensure!(
        due && first.is_none(),
        "declaring `vec` over {N} records, the first text held by the backend, answers \
         once in force, before its sweep: as of the answer some record is due and `m000` \
         holds no vector; vector_coverage answered {c:?} and `m000` holds {first:?}"
    );
    covered(&l, "doc").await?;
    each_once(store.as_ref(), &texts).await
}

async fn a_rekey_while_a_type_is_embedded_leaves_every_record_embedded_once(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let texts = backlog(&l, "rekeyed", &[0]).await?;
    embedded_over(&l).await?;
    first_held(&texts).await?;
    let mut to = coded();
    to.fields.push(embedding("vec", 2, &["body"], EMBED_MODEL));
    to.key = vec!["code".into()];
    l.migrate(to).await?;
    ensure!(
        embedded(&texts[N - 1]) == 0,
        "the re-key answers while the backlog's first request is held"
    );
    release(&texts[0]);
    covered(&l, "doc").await?;
    each_once(store.as_ref(), &texts).await
}

pub(super) fn with_embedder(embed: Option<Arc<dyn lakelands_api::seam::EmbedBackend>>) -> Seams {
    Seams {
        backings: backing::backings(),
        embed,
        ..Seams::default()
    }
}

/// The lake opened again for writing with `embed` bound.
pub(super) async fn opened(
    reopen: &Reopen,
    store: Store,
    embed: Option<Arc<dyn lakelands_api::seam::EmbedBackend>>,
) -> Result<Store, Failure> {
    let bound = embed
        .as_ref()
        .map(|e| (e.model().to_string(), e.dimensions()));
    let opened = reopen(store, with_embedder(embed)).await;
    opened.map_err(|e| reopen_failed(&format!("with the embedding backend {bound:?}"), e))
}

pub(super) fn reopen_failed(what: &str, e: Error) -> Failure {
    Failure::new(format!("opening the lake again {what} failed: {e} ({e:?})"))
}

check! { EMBED_SEARCH_OTHER_BACKEND = a_hybrid_search_over_an_embedding_the_bound_backend_does_not_make_is_unbound, "seams, EmbedBackend: a hybrid search over an embed field whose model or dimensions are not the bound backend's is refused as unbound when it is made, not ranked with vectors of another space; a search as of an earlier position is held to the head's declaration and its fields' names, whose vectors the engines index", reopens }

async fn a_hybrid_search_over_an_embedding_the_bound_backend_does_not_make_is_unbound(
    store: Store,
    reopen: Reopen,
) -> Held {
    let mut store = opened(&reopen, store, Some(backing::embedder())).await?;
    let l = notes(store.as_ref()).await?;
    l.upsert("note", "n1", json!({"title": "Quayside crane"}))
        .await?;
    let before = store.head().await.must("reading the head")?;
    for (model, dimensions) in [("another-model", 2), (EMBED_MODEL, 3)] {
        store = opened(&reopen, store, of(model, dimensions)).await?;
        let got = quay(store.as_ref(), None).await;
        // The refusal names both: what the field was declared with, and
        // what is bound.
        let names_both = |seam: &Seam| {
            let model = model.to_owned();
            let bound = Some(lakelands_api::error::Bound { model, dimensions });
            matches!(seam, Seam::Embedding { model: m, dimensions: 2, bound: b, .. }
                if m == EMBED_MODEL && *b == bound)
        };
        ensure!(
            matches!(&got, Err(Error::Unbound { seam }) if names_both(seam)),
            "`vec` holds `{EMBED_MODEL}` vectors of 2 dimensions; with a backend of \
             `{model}` and {dimensions} dimensions bound, a hybrid search over it must be \
             refused as unbound, naming both; it answered {}",
            answered(&got)
        );
    }
    // The engines index the head's vectors only: `vec` declared again with
    // `another-model`, a search as of before is embedded by the head's
    // declaration, not by the one it reads.
    store = opened(&reopen, store, of("another-model", 2)).await?;
    let l = Lake::of(store.as_ref());
    l.declare(notes_by(&["title", "body"], "another-model", 2))
        .await?;
    recomputed(&l).await?;
    let ranked = quay(store.as_ref(), Some(before)).await;
    store = opened(&reopen, store, Some(backing::embedder())).await?;
    let old = quay(store.as_ref(), Some(before)).await;
    ensure!(
        ranked.as_ref().is_ok_and(|h| h.ranked_by == "hybrid")
            && matches!(&old, Err(Error::Unbound { seam })
                if matches!(&**seam, Seam::Embedding { model, dimensions: 2, .. } if model == "another-model")),
        "`vec`, declared again with `another-model`, holds its vectors at the head: a search \
         as of before ranks `hybrid` with that backend bound and is unbound, naming it, with \
         `{EMBED_MODEL}` bound; they answered {} and {}",
        format!("{:?}", ranked.map(|h| h.ranked_by)),
        answered(&old)
    );
    Ok(())
}

check! { EMBED_SEARCH_JUDGED_FIRST = a_hybrid_search_is_judged_for_its_caller_before_its_model_or_its_text, "024 and seams, EmbedBackend: a hybrid search without a vector is judged for its caller before its field's model is compared with the bound backend's and before its text is embedded: whatever backend is bound, a type not shown answers as one not declared, a field the caller may not know of, or one its vector is embedded from, as one not declared, and a masked one as not granted; a refused search calls nothing, the owner's over a type or field not declared or with a `where` on one included", reopens }

/// A hybrid search for `text` over `ty.field` by `who`, with `filter` as
/// its `where`: how it ranked, or its error's words, and how often `text`
/// was embedded.
async fn judged(
    store: &dyn LakeStore,
    who: &Principal,
    (ty, field, filter): (&str, &str, Option<&str>),
    text: &str,
) -> (Result<String, String>, usize) {
    let mode = SearchMode::hybrid(text, field);
    let search = Search {
        ty: ty.into(),
        filter: filter.map(Into::into),
        ..doc_search(mode)
    };
    let got = doors(store).search(who, search).await;
    let got = got.map(|r| r.data.ranked_by).map_err(|e| format!("{e:?}"));
    (got, embedded(text))
}

async fn a_hybrid_search_is_judged_for_its_caller_before_its_model_or_its_text(
    store: Store,
    reopen: Reopen,
) -> Held {
    let mut store = opened(&reopen, store, Some(backing::embedder())).await?;
    // `note` is declared `secret`: one not shown it is answered as if it
    // were not there.
    let l = Lake::of(store.as_ref());
    let note = notes_by(&["title", "body"], EMBED_MODEL, 2);
    l.declare(TypeDecl {
        secret: true,
        ..note
    })
    .await?;
    l.upsert("note", "n1", json!({"title": "Judged quay"}))
        .await?;
    let (s, own) = (store.as_ref(), l.own.clone());
    let mut grants = Grants {
        default: Access::Read,
        ..Grants::default()
    };
    let none = TypeGrants {
        default: Some(Access::None),
        ..TypeGrants::default()
    };
    grants.types.insert("note".into(), none);
    let held = |id: &str, f: &str, a| field_access(s, id, "note", &[(f, a)]);
    // Each caller, and what its answer names: the type, or the field.
    let cast = [
        (
            principal(s, PrincipalKind::Agent, "unshown", grants),
            "note",
        ),
        (held("vec-none", "vec", Access::None), "vec"),
        (held("body-none", "body", Access::None), "body"),
        (held("vec-masked", "vec", Access::Masked), "masked"),
    ];
    let masked = Error::refused(Some("vec".into()), Refusal::NotGranted);
    let backends = [None, Some(("another-model", 2)), Some((EMBED_MODEL, 3))];
    for (round, backend) in backends.into_iter().enumerate() {
        if let Some((model, dimensions)) = backend {
            let embed = backing::embedder_as(model, dimensions);
            store = opened(&reopen, store, Some(embed)).await?;
        }
        let (s, text) = (store.as_ref(), |of: &str| format!("Judged {round} {of}"));
        let (ghost, ghost_calls) = judged(s, &own, ("zz", "vec", None), &text("zz")).await;
        let (nope, nope_calls) = judged(s, &own, ("note", "zz", None), &text("note.zz")).await;
        let filter = Some("zz = 1");
        let (bad, bad_calls) = judged(s, &own, ("note", "vec", filter), &text("where")).await;
        for (who, named) in &cast {
            let (got, calls) = judged(s, who, ("note", "vec", None), &text(&who.id)).await;
            let want = match *named {
                "masked" => Err(format!("{masked:?}")),
                "note" => ghost.clone().map_err(|e| e.replace("zz", "note")),
                field => nope.clone().map_err(|e| e.replace("zz", field)),
            };
            ensure!(
                got == want && calls == 0,
                "with {backend:?} bound, `{}`'s search over `note.vec` answers {want:?} \
                 and calls nothing; it answered {got:?} after {calls} calls",
                who.id
            );
        }
        ensure!(
            ghost.is_err()
                && nope.is_err()
                && bad.is_err()
                && ghost_calls + nope_calls + bad_calls == 0,
            "with {backend:?} bound, the owner's search over `zz`, over `note.zz` and \
             `where zz = 1` is refused and calls nothing; they answered {ghost:?}, {nope:?} \
             and {bad:?} after {ghost_calls}, {nope_calls} and {bad_calls} calls"
        );
        let (got, calls) = judged(s, &own, ("note", "vec", None), &text("quay")).await;
        let fits = match backend {
            None => got.as_deref() == Ok("hybrid") && calls == 1,
            Some(_) => got.as_ref().is_err_and(|e| e.starts_with("Unbound")) && calls == 0,
        };
        ensure!(
            fits,
            "the owner's hybrid search over `note.vec` ranks `hybrid` after one call with \
             the suite's backend bound and is unbound, calling nothing, with another; with \
             {backend:?} it answered {got:?} after {calls} calls"
        );
    }
    Ok(())
}

check! { EMBED_WAITS = a_due_embedding_waits_while_no_backend_makes_it, "seams, EmbedBackend and 022, extended: a due embedding whose backend is gone or makes another model or other dimensions is not made; the field waits, with neither a value nor metadata, `vector_coverage` counting it due, and a writer's open with such a backend sends its text nowhere; a writer's open with the backend bound makes every waiting embedding of its model, each text sent once, and `vector_coverage` counts none due after", reopens }

async fn a_due_embedding_waits_while_no_backend_makes_it(store: Store, reopen: Reopen) -> Held {
    let mut store = opened(&reopen, store, Some(backing::embedder())).await?;
    notes(store.as_ref()).await?;
    let (other, wider) = (of("another-model", 2), of(EMBED_MODEL, 3));
    for (key, embed) in [("gone", None), ("other", other), ("wider", wider)] {
        store = opened(&reopen, store, embed).await?;
        let text = format!("Waiting {key} bollard");
        let l = Lake::of(store.as_ref());
        l.upsert("note", key, json!({"title": text})).await?;
        let r = l.read("note", key).await?;
        ensure!(
            value(&r, "vec").is_none() && !r.meta.contains_key("vec") && embedded(&text) == 0,
            "`{key}` was written with no backend of its model bound: its `vec` must wait, with neither a value \
             nor metadata, and its text sent nowhere; it reads {:?} with metadata {:?}, \
             and the text was sent {} times",
            value(&r, "vec"),
            r.meta.get("vec"),
            embedded(&text)
        );
    }
    let keys = ["gone", "other", "wider"];
    let texts = keys.map(|k| format!("Waiting {k} bollard"));
    let gone = vec_of(store.as_ref(), "gone").await?;
    let owed = store.vector_coverage(&"note".into()).await;
    let owed = owed.must("asking vector_coverage of `note`")?;
    let owed: Vec<u64> = owed.iter().map(|c| c.due).collect();
    ensure!(
        gone.is_none() && embedded(&texts[0]) == 0 && owed == [3],
        "the opens with a backend of another model and of other dimensions make nothing \
         of `gone`'s waiting `vec`, and `note` owes the three: it reads {gone:?}, its text \
         sent {} times, `vector_coverage` due {owed:?}",
        embedded(&texts[0])
    );
    // The backend is back: the writer's open makes what waits.
    store = opened(&reopen, store, Some(backing::embedder())).await?;
    let coverage = settled(store.as_ref()).await?;
    let mut made = Vec::new();
    for k in keys {
        made.push(vec_of(store.as_ref(), k).await?);
    }
    let sent = texts.each_ref().map(|t| embedded(t));
    ensure!(
        coverage.due == 0 && made.iter().all(is_east) && sent == [1, 1, 1],
        "the writer's open with the backend bound makes every waiting `vec` once: \
         coverage {coverage:?}, `gone`, `other` and `wider` read {made:?}, their texts \
         sent {sent:?} times"
    );
    Ok(())
}

/// The coverage of `note.vec` once nothing of it is due, or as it stands
/// after asking for half a minute.
async fn settled(store: &dyn LakeStore) -> Result<lakelands_api::read::VectorCoverage, Failure> {
    settled_of(store, "note").await
}

/// [`settled`], for the `vec` of `ty`.
async fn settled_of(
    store: &dyn LakeStore,
    ty: &str,
) -> Result<lakelands_api::read::VectorCoverage, Failure> {
    let mut asked = 0;
    loop {
        let c = store.vector_coverage(&ty.into()).await;
        let c = c.must("asking vector_coverage")?;
        let vec = c.into_iter().find(|c| c.field.as_str() == "vec");
        let vec = vec.ok_or_else(|| Failure::new("`vec` in the coverage"))?;
        asked += 1;
        if vec.due == 0 || asked == 600 {
            return Ok(vec);
        }
        crate::fixture::pause(std::time::Duration::from_millis(50)).await;
    }
}

check! { EMBED_BOUND_LATE = a_backend_bound_after_open_is_read_from_then_on, "lakelands#641, lakelands#1296 and seams, EmbedBackend: `bind_embed` on an open lake appends nothing where nothing of its model waits, and from then on what waits is made, a write's embedding is made and a hybrid search embeds its text; a vector that fell due while none was bound is made once, in a task of the bind's own, `vector_coverage` counting none due after; a later bind replaces the backend, whatever its model", reopens }
check! { EMBED_UNBOUND_KEPT = a_declaration_that_keeps_an_embedding_needs_no_backend, "022, extended, and lakelands#641: with no backend bound, a declaration that keeps a type's embedding as in force (restated, alone or in a set, with a relation whose link type embeds; a field added beside it; a migration, one renaming the relation or the embedding and a field it is made from, or swapping two fields it is made from in its order) carries the vectors, while `recompute` of the type, or of one whose link type embeds, is refused as unbound, naming the field; a name a rename frees and declares again is carried none; a relation rename that changes its link embedding, or one onto a name whose links are stored beside an embedding added, is told so, not unbound", reopens }

/// A hybrid search over `note.vec` for "quay", as the owner, as of `as_of`.
async fn quay(store: &dyn LakeStore, as_of: Option<Position>) -> lakelands_api::Result<Hits> {
    let mode = SearchMode::hybrid("quay", "vec");
    let search = Search {
        ty: "note".into(),
        at: ReadAt {
            as_of,
            ..Default::default()
        },
        ..doc_search(mode)
    };
    doors(store)
        .search(&owner(store), search)
        .await
        .map(|r| r.data)
}

/// `berth`, whose `moors` to `note` carries `near`, the embedding of its
/// link's `memo`.
fn berths() -> TypeDecl {
    let mut ty = type_decl("berth", vec![field("name", StorageKind::Text)]);
    let fields = vec![
        field("memo", StorageKind::Text),
        embedding("near", 2, &["memo"], EMBED_MODEL),
    ];
    ty.relations = vec![RelationDecl {
        fields,
        ..RelationDecl::to("moors", "note")
    }];
    ty
}

/// `note` and `berths` declared with the suite's backend, with the note `kept`
/// moored by the berth `b`, and the lake opened again with none bound.
async fn unbound_notes(store: Store, reopen: &Reopen) -> Result<Store, Failure> {
    let store = opened(reopen, store, Some(backing::embedder())).await?;
    let l = notes(store.as_ref()).await?;
    l.declare(berths()).await?;
    l.upsert("note", "kept", json!({"title": "Kept quay"}))
        .await?;
    l.upsert("berth", "b", json!({"name": "b"})).await?;
    let (ty, rel, b, kept) = ("berth".into(), "moors".into(), "b".into(), "kept".into());
    let memo = patch(json!({"memo": "Kept quay"}));
    let moored = l
        .cat
        .link(&l.own, &ty, &b, &rel, &kept, memo, Default::default());
    moored.await.must("mooring `b` to `kept`")?;
    opened(reopen, store, None).await
}

async fn a_backend_bound_after_open_is_read_from_then_on(store: Store, reopen: Reopen) -> Held {
    let store = unbound_notes(store, &reopen).await?;
    let l = Lake::of(store.as_ref());
    let early = "Bound late early quay";
    l.upsert("note", "early", json!({"title": early})).await?;
    let before = quay(store.as_ref(), None);
    let before = before.await.must("a hybrid search with none bound")?;
    bind_suites(&store)?;
    let coverage = settled(store.as_ref()).await?;
    let made = vec_of(store.as_ref(), "early").await?;
    ensure!(
        coverage.due == 0 && is_east(&made) && embedded(early) == 1,
        "the bind makes `early`'s `vec`, due before it, once: coverage {coverage:?}, \
         `early` reads {made:?}, its text sent {} times",
        embedded(early)
    );
    l.upsert("note", "late", json!({"title": "Bound late later quay"}))
        .await?;
    let searched = quay(store.as_ref(), None);
    let searched = searched.await.must("a hybrid search once bound")?;
    let late = vec_of(store.as_ref(), "late").await?;
    ensure!(
        before.ranked_by.starts_with("lexical")
            && searched.ranked_by.starts_with("hybrid")
            && is_east(&late),
        "a hybrid search ranks lexically with none bound and embeds its text once bound \
         (they said {:?} and {:?}), and a write's `vec` is made then: `late` reads {late:?}",
        before.ranked_by,
        searched.ranked_by
    );
    let head = store.head().await.must("reading the head")?;
    store
        .bind_embed(backing::embedder_as("another-model", 2))
        .must("binding a backend of another model")?;
    let after = store.head().await.must("reading the head")?;
    ensure!(
        after == head,
        "a bind of a model nothing waits on appends nothing; the head moved from {head} \
         to {after}"
    );
    let search = quay(store.as_ref(), None).await;
    ensure!(
        is_unbound(&search),
        "a second bind replaces the first: a search over `note.vec`, of `{EMBED_MODEL}`, is \
         unbound; it answered {}",
        answered(&search)
    );
    Ok(())
}

async fn a_declaration_that_keeps_an_embedding_needs_no_backend(
    store: Store,
    reopen: Reopen,
) -> Held {
    let store = unbound_notes(store, &reopen).await?;
    let l = Lake::of(store.as_ref());
    let kept = notes_by(&["title", "body"], EMBED_MODEL, 2);
    l.declare(kept.clone()).await?;
    l.declare(berths()).await?;
    let set = vec![Declaration::Type(kept.clone())];
    let fut = l.cat.apply(&l.own, set);
    fut.await.must("applying `note` as in force")?;
    let config = json!({"token": "unbound_recompute", "echo": "name"});
    super::backings::echoing(store.as_ref(), "echo", "name", config).await?;
    let mut slip = berths();
    slip.name = "slip".into();
    slip.fields
        .push(computed_by("said", StorageKind::Text, "echo", &["name"]));
    l.declare(slip).await?;
    let link = "sys.link.slip.moors";
    for (of, ty_named, named) in [("note", "note", "vec"), ("slip", link, "near")] {
        let recompute = Recompute::Type(of.into());
        let got = l.cat.recompute(&l.own, recompute).await;
        ensure!(
            matches!(got.as_ref().err().and_then(Error::seam), Some(Seam::Embedding { ty, field, .. })
                if ty.as_str() == ty_named && field == named),
            "with none bound, `recompute` of `{of}` must be refused as unbound, naming \
             `{ty_named}.{named}`; it answered {}",
            answered(&got)
        );
    }
    let tagged = notes_with(
        kept.fields[2].clone(),
        vec![field("tag", StorageKind::Text)],
    );
    l.declare(tagged).await?;
    l.migrate(kept).await?;
    // A migration carries the vectors of what it renames, so nothing is
    // due: a relation, and a field with one its embedding is made from.
    let mut docked = berths();
    docked.relations[0].name = "docks".into();
    let docked = Migration {
        relation_renames: vec![("moors".into(), "docks".into())],
        ..migration(docked)
    };
    migrated(&l, docked).await.must("renaming `moors`")?;
    // `note` with its fields under these names, `vec2` made from `from`.
    let note = |names: [&str; 2], from: [&str; 2], more: Vec<FieldDecl>| {
        let fields = names.map(|n| field(n, StorageKind::Text)).to_vec();
        let vec2 = embedding("vec2", 2, &from, EMBED_MODEL);
        type_decl("note", [fields, vec![vec2], more].concat())
    };
    let renamed = note(["title", "text"], ["title", "text"], vec![]);
    l.migrate_renaming(renamed, &[("body", "text"), ("vec", "vec2")])
        .await?;
    // A swap that keeps the text keeps the vector.
    l.migrate_renaming(
        note(["text", "title"], ["text", "title"], vec![]),
        &[("title", "text"), ("text", "title")],
    )
    .await?;
    // A malformed rename is told so whatever is bound: its relation's
    // link fields change.
    let mut piers = berths();
    piers.relations[0].name = "piers".into();
    piers.relations[0].fields[1] = embedding("near", 3, &["memo"], EMBED_MODEL);
    let piers = Migration {
        relation_renames: vec![("docks".into(), "piers".into())],
        ..migration(piers)
    };
    let piers = l.cat.migrate(&l.own, piers).await;
    // So is a rename onto a name whose links are stored, beside an
    // embedding added: `old1`'s link outlives the relation.
    let mut held = berths();
    held.relations[0].name = "docks".into();
    held.relations.push(RelationDecl::to("old1", "note"));
    l.declare(held.clone()).await?;
    let (ty, rel, b, kept) = ("berth".into(), "old1".into(), "b".into(), "kept".into());
    let nothing = patch(json!({}));
    let linked = l
        .cat
        .link(&l.own, &ty, &b, &rel, &kept, nothing, Default::default());
    linked.await.must("linking `b` over `old1`")?;
    held.relations.pop();
    l.migrate(held).await?;
    let mut onto = berths();
    onto.relations[0].name = "old1".into();
    onto.fields
        .push(embedding("vnew", 2, &["name"], EMBED_MODEL));
    let onto = Migration {
        relation_renames: vec![("docks".into(), "old1".into())],
        ..migration(onto)
    };
    let onto = l.cat.migrate(&l.own, onto).await;
    let mut fresh = field("text", StorageKind::Text);
    fresh.initial = Some(json!("fresh"));
    let reused = Migration {
        renames: vec![("text".into(), "words".into())],
        fill: vec!["text".into()],
        ..migration(note(["words", "title"], ["text", "title"], vec![fresh]))
    };
    let (link, note) = (
        l.all_found("sys.link.berth.docks", Default::default())
            .await?,
        l.read("note", "kept").await?,
    );
    let near = link.first().and_then(|r| value(r, "near")).cloned();
    ensure!(
        is_east(&near) && is_east(&value(&note, "vec2").cloned()),
        "with none bound, `moors` renamed `docks`, `vec` renamed `vec2` with its `body`, and \
         `title` and `text` swapped are taken and carry their vectors; the link reads \
         {near:?}, `kept` {:?}",
        value(&note, "vec2")
    );
    ensure!(
        matches!(invalid_case(&piers), Some(Case::RelationRenameChanges))
            && matches!(invalid_case(&onto), Some(Case::RenameNameHeld)),
        "with none bound, a rename that changes `near` is told so, and so is one onto \
         `old1`, whose link is stored; they answered {piers:?} and {onto:?}"
    );
    migrated(&l, reused).await.must("freeing `text`")?;
    ensure!(
        value(&l.read("note", "kept").await?, "vec2").is_none(),
        "a name a rename frees and declares again is a field anew, carried no vector"
    );
    Ok(())
}

check! { EMBED_SOURCE_FREED = a_renamed_source_declared_again_computes_from_the_new_field, "022, extended (lakelands#2349): a migration that renames a field an embedding or a derivation reads and declares its name again computes the record from the new field, which holds nothing, with a backend bound and with none; a rename that the embedding follows keeps its vector and asks nothing", reopens }

async fn a_renamed_source_declared_again_computes_from_the_new_field(
    store: Store,
    reopen: Reopen,
) -> Held {
    let store = opened(&reopen, store, Some(backing::embedder())).await?;
    let note = |names: &[&str], from: &str| {
        let mut fields: Vec<_> = names.iter().map(|n| field(n, StorageKind::Text)).collect();
        fields.push(derived("echo", StorageKind::Text, from, &[from]));
        fields.push(embedding("vec", 2, &[from], EMBED_MODEL));
        type_decl("note", fields)
    };
    let l = Lake::of(store.as_ref());
    l.declare(note(&["text"], "text")).await?;
    l.upsert("note", "a", json!({"text": "Freed quay"})).await?;
    l.migrate_renaming(note(&["words"], "words"), &[("text", "words")])
        .await?;
    let got = waiting(store.as_ref(), "note", "a").await?;
    ensure!(
        got.0 == (1, 0, 0) && got.1.is_some() && embedded("Freed quay") == 1,
        "a rename `vec` follows keeps the vector and asks nothing: {got:?}"
    );
    l.migrate_renaming(note(&["body", "words"], "words"), &[("words", "body")])
        .await?;
    let got = waiting(store.as_ref(), "note", "a").await?;
    let echo = value(&l.read("note", "a").await?, "echo").cloned();
    ensure!(
        got == ((0, 0, 0), None) && echo.is_none(),
        "`words`, freed and declared again, holds nothing: {got:?}, `echo` {echo:?}"
    );
    l.upsert("note", "b", json!({"words": "Freed mole"}))
        .await?;
    let store = opened(&reopen, store, None).await?;
    let l = Lake::of(store.as_ref());
    let again = note(&["body", "old", "words"], "words");
    l.migrate_renaming(again, &[("words", "old")]).await?;
    let got = waiting(store.as_ref(), "note", "b").await?;
    ensure!(
        got == ((0, 0, 0), None),
        "with none bound, `b` keeps no vector: {got:?}"
    );
    Ok(())
}

check! { EMBED_RULES = an_embedding_that_is_not_a_derived_vector_of_its_own_text_fields_is_refused, "seams, EmbedBackend, and TypeDecl::embedding_problem: an embed field is a derived vector with dimensions, made from distinct text fields of its type other than itself, sensitive where a source is; anything else is refused as invalid, whatever backend is bound", embedding }

async fn an_embedding_that_is_not_a_derived_vector_of_its_own_text_fields_is_refused(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    let good = || embedding("vec", 2, &["title"], EMBED_MODEL);
    let number = field("pages", StorageKind::Number);
    let cases: Vec<(&str, FieldDecl, Vec<FieldDecl>)> = vec![
        (
            "a text field",
            FieldDecl {
                ty: FieldType::kind(StorageKind::Text),
                ..good()
            },
            vec![],
        ),
        (
            "a vector without dimensions",
            FieldDecl {
                ty: FieldType::kind(StorageKind::Vector),
                ..good()
            },
            vec![],
        ),
        (
            "an authored field",
            FieldDecl {
                authority: Authority::Authored,
                ..good()
            },
            vec![],
        ),
        (
            "an embedding with a derivation too",
            FieldDecl {
                derived: Some("title".into()),
                ..good()
            },
            vec![],
        ),
        (
            "an embedding with its own depends_on",
            FieldDecl {
                depends_on: vec!["title".into()],
                ..good()
            },
            vec![],
        ),
        (
            "made from nothing",
            embedding("vec", 2, &[], EMBED_MODEL),
            vec![],
        ),
        (
            "made from itself",
            embedding("vec", 2, &["title", "vec"], EMBED_MODEL),
            vec![],
        ),
        (
            "made from a field twice",
            embedding("vec", 2, &["title", "title"], EMBED_MODEL),
            vec![],
        ),
        (
            "made from a field it lacks",
            embedding("vec", 2, &["summary"], EMBED_MODEL),
            vec![],
        ),
        (
            "made from a number",
            embedding("vec", 2, &["pages"], EMBED_MODEL),
            vec![number.clone()],
        ),
        (
            "made from a sensitive field and not sensitive itself",
            embedding("vec", 2, &["secret"], EMBED_MODEL),
            vec![FieldDecl {
                sensitive: true,
                ..field("secret", StorageKind::Text)
            }],
        ),
    ];
    let before = store.head().await.must("reading the head")?;
    for (what, vec, extra) in cases {
        let got = l.try_declare(notes_with(vec, extra)).await;
        ensure!(
            matches!(refused_on(&got), Some(("vec", Refusal::Invalid(..)))),
            "declaring `vec` as {what} must be refused as invalid, naming `vec`; it answered {}",
            answered(&got)
        );
    }
    head_unmoved(store.as_ref(), before, "every refused declaration").await?;
    // The same field, sensitive like its source, is an embedding.
    l.declare(notes_with(
        FieldDecl {
            sensitive: true,
            ..embedding("vec", 2, &["secret"], EMBED_MODEL)
        },
        vec![FieldDecl {
            sensitive: true,
            ..field("secret", StorageKind::Text)
        }],
    ))
    .await?;
    Ok(())
}

check! { EMBED_BATCH = no_request_carries_more_than_sixty_four_texts, "seams, EmbedBackend: the store sends the due texts of one model in batches of at most 64, however many records one declaration makes due, so its memory per drain stays bounded", reopens }

async fn no_request_carries_more_than_sixty_four_texts(store: Store, reopen: Reopen) -> Held {
    // A model of its own, so the sizes counted are this check's alone.
    let model = "conformance-batch";
    let store = opened(&reopen, store, Some(backing::embedder_as(model, 2))).await?;
    let l = Lake::of(store.as_ref());
    // Ingest writes source fields: the text comes from a source here. The
    // records come first and the embedding after, so that one declaration
    // makes all 150 due at once; an ingest commits in smaller windows.
    let title = || sourced("title", StorageKind::Text);
    l.declare(type_decl("batch", vec![title()])).await?;
    let records: Vec<_> = (0..150)
        .map(|n| {
            source_record(
                "batch",
                &format!("b{n}"),
                json!({"title": format!("Batch {n}")}),
            )
        })
        .collect();
    let fut = l.ingest("batches", records);
    fut.await.must("ingesting 150 batches")?;
    l.declare(type_decl(
        "batch",
        vec![title(), embedding("vec", 2, &["title"], model)],
    ))
    .await?;
    covered(&l, "batch").await?;
    let sizes = backing::embed_call_sizes(model);
    ensure!(
        sizes.iter().all(|n| *n <= 64) && sizes.iter().sum::<usize>() == 150,
        "declaring the embedding made 150 distinct texts due at once; every request carries at most 64 of them and \
         all 150 are sent once; the requests carried {sizes:?}"
    );
    Ok(())
}

check! { EMBED_DRAIN_JOBS = a_batch_of_embeddings_costs_the_writer_the_same_jobs_as_one, "lakelands#2233: the drain takes a batch's pages and records its answers in a constant number of writer jobs, however many calls the batch holds: the jobs a late bind costs to make one embedding and to make sixty-three are the same, and the vectors are recorded", reopens }

/// A meter that counts the entries the writer is handed.
#[derive(Default)]
struct Jobs(std::sync::atomic::AtomicU64);

impl lakelands_api::seam::Meter for Jobs {
    fn count(&self, _: lakelands_api::seam::Metered<'_>, _: lakelands_api::seam::Count, _: u64) {}
    fn observe(&self, _: lakelands_api::seam::Metered<'_>, _: lakelands_api::seam::Spread, _: u64) {
    }
    fn level(&self, _: lakelands_api::seam::Metered<'_>, n: lakelands_api::seam::Level, _: u64) {
        if n == lakelands_api::seam::Level::Queued {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }
}

async fn a_batch_of_embeddings_costs_the_writer_the_same_jobs_as_one(
    store: Store,
    reopen: Reopen,
) -> Held {
    // The declaration is made with a backend; the lake is then opened with
    // none, so what is written waits and the bind makes it as one batch.
    let store = opened(&reopen, store, Some(backing::embedder())).await?;
    notes(store.as_ref()).await?;
    let mut store = store;
    let mut costs = Vec::new();
    for n in [1_usize, 63] {
        let jobs = Arc::new(Jobs::default());
        let seams = Seams {
            meter: Some(jobs.clone()),
            ..with_embedder(None)
        };
        store = reopen(store, seams)
            .await
            .map_err(|e| reopen_failed("with no embedding backend and a meter", e))?;
        let l = Lake::of(store.as_ref());
        for i in 0..n {
            let title = format!("Drain jobs {n} note {i}");
            l.upsert("note", &format!("j{n}-{i}"), json!({"title": title}))
                .await?;
        }
        crate::fixture::pause(std::time::Duration::from_millis(200)).await;
        let from = store.head().await.must("reading the head")?;
        jobs.0.store(0, Ordering::Release);
        bind_suites(&store)?;
        let got = settled(store.as_ref()).await?;
        crate::fixture::pause(std::time::Duration::from_millis(200)).await;
        costs.push(jobs.0.load(Ordering::Acquire));
        let recorded = crate::fixture::outputs_from(store.as_ref(), from).await?;
        let (embedded, due) = coverage(store.as_ref(), "after the drain").await?;
        let total = if n == 1 { 1 } else { 64 };
        ensure!(
            got.due == 0 && due == 0 && embedded == total && recorded.len() == n,
            "the bind makes {n} due vectors: every one is recorded, one `output_recorded` each; \
             coverage ({embedded}, {due}) of {total}, {} outputs",
            recorded.len()
        );
    }
    ensure!(
        costs[0] == costs[1],
        "the writer's jobs for one batch do not depend on its size: a bind making 1 vector \
         queued {} entries and one making 63 queued {}",
        costs[0],
        costs[1]
    );
    Ok(())
}

check! { EMBED_OPEN_ASKS_OWED = an_open_asks_the_backend_only_for_the_text_whose_vector_is_owed, "lakelands#2232 and lakelands#2280: a writer's open with the backend bound asks it for no text whose vector a record holds, and for exactly the text of the one record that lacks its vector, `vector_coverage` counting none due after; what the open reads to find that record is the store's, pinned beside it, not here", reopens }

async fn an_open_asks_the_backend_only_for_the_text_whose_vector_is_owed(
    store: Store,
    reopen: Reopen,
) -> Held {
    let mut store = opened(&reopen, store, Some(backing::embedder())).await?;
    notes(store.as_ref()).await?;
    let texts: Vec<String> = (0..5).map(|i| format!("Open owes harbour {i}")).collect();
    let l = Lake::of(store.as_ref());
    for (i, t) in texts.iter().enumerate() {
        l.upsert("note", &format!("o{i}"), json!({"title": t}))
            .await?;
    }
    settled(store.as_ref()).await?;
    let asked = |texts: &[String]| texts.iter().map(|t| embedded(t)).collect::<Vec<_>>();
    let before = asked(&texts);
    store = opened(&reopen, store, Some(backing::embedder())).await?;
    let got = settled(store.as_ref()).await?;
    crate::fixture::pause(std::time::Duration::from_millis(200)).await;
    let after = asked(&texts);
    ensure!(
        before == [1; 5] && after == before && got.due == 0,
        "a writer's open with every vector held asks the backend for nothing: the five texts \
         were sent {before:?} times before the open and {after:?} after, coverage {got:?}"
    );
    store = opened(&reopen, store, None).await?;
    let owed = "Open owes the one lacking its vector";
    Lake::of(store.as_ref())
        .upsert("note", "owed", json!({"title": owed}))
        .await?;
    store = opened(&reopen, store, Some(backing::embedder())).await?;
    let got = settled(store.as_ref()).await?;
    crate::fixture::pause(std::time::Duration::from_millis(200)).await;
    let (made, now) = (embedded(owed), asked(&texts));
    let (held, due) = coverage(store.as_ref(), "after the open").await?;
    ensure!(
        made == 1 && now == before && got.due == 0 && (held, due) == (6, 0),
        "a writer's open with one vector owed asks for exactly its text: it was sent {made} \
         times, the five held ones {now:?}; coverage ({held}, {due}) of 6"
    );
    Ok(())
}

check! { EMBED_REFUSED_ALONE = a_text_the_backend_refuses_fails_alone_in_its_batch, "lakelands#658 and seams, EmbedBackend: a request the backend refuses for what it carries is asked again in halves, so only the text refused alone records the refusal and the others in its batch are embedded; a later record with one of their texts reads its vector, and `recompute` does not send the refused text again, for the refusal is recorded for good (lakelands#2144)", embedding }
check! { EMBED_WEATHER = weather_fails_every_text_its_request_had_not_answered, "lakelands#658 and seams, EmbedBackend: a failure that is not a refusal ends the asking and is recorded for every text not answered yet, while the texts answered before it keep their vectors and a text refused alone its refusal", embedding }

/// Declare `pier` with records of `titles` (`p0`, `p1`, …), then its
/// embedding, which makes every title due in one batch: the requests made.
async fn piers(l: &Lake, titles: &[String]) -> Result<usize, Failure> {
    let title = || sourced("title", StorageKind::Text);
    l.declare(type_decl("pier", vec![title()])).await?;
    let records = titles.iter().enumerate();
    let records =
        records.map(|(n, t)| source_record("pier", &format!("p{n}"), json!({"title": t})));
    let fut = l.ingest("piers", records.collect());
    fut.await.must("ingesting piers")?;
    let before = backing::embed_calls();
    let vec = embedding("vec", 2, &["title"], EMBED_MODEL);
    l.declare(type_decl("pier", vec![title(), vec])).await?;
    covered(l, "pier").await?;
    Ok(backing::embed_calls() - before)
}

/// What each pier's `vec` reads: `east`, or the error its metadata carries.
async fn pier_vecs(store: &dyn LakeStore, n: usize) -> Result<Vec<String>, Failure> {
    let mut out = Vec::new();
    for key in (0..n).map(|n| format!("p{n}")) {
        let r = read(doors(store).as_ref(), &owner(store), "pier", &key).await?;
        let east = is_east(&value(&r, "vec").cloned()).then(|| "east".to_owned());
        out.push(
            r.meta
                .get("vec")
                .and_then(|m| m.error.clone())
                .or(east)
                .unwrap_or_default(),
        );
    }
    Ok(out)
}

async fn a_text_the_backend_refuses_fails_alone_in_its_batch(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let mut titles: Vec<String> = (0..8).map(|n| format!("Refusal pier {n}")).collect();
    titles[5] = format!("{UNREACHABLE} pier");
    let calls = piers(&l, &titles).await?;
    let got = pier_vecs(store.as_ref(), 8).await?;
    let failed: Vec<_> = got.iter().map(|g| g != "east").collect();
    ensure!(
        calls == 7 && failed == [false, false, false, false, false, true, false, false],
        "of eight texts in one batch the backend refuses `p5`'s: halving takes 1 + 2 × 3 = 7 \
         requests, `p5` holds the refusal and the other seven a vector; {calls} requests, \
         and the piers read {got:?}"
    );
    let before = backing::embed_calls();
    let again = source_record("pier", "p8", json!({"title": titles[0]}));
    let fut = l.ingest("piers", vec![again]);
    fut.await.must("ingesting `p8`")?;
    let p8 = pier_vecs(store.as_ref(), 9).await?.pop();
    let sent = embedded(&titles[5]);
    let what = Recompute::Type("pier".into());
    let fut = l.cat.recompute(&l.own, what);
    fut.await.must("computing `pier` again")?;
    covered(&l, "pier").await?;
    let calls = backing::embed_calls() - before;
    ensure!(
        p8.as_deref() == Some("east") && calls == 0 && embedded(&titles[5]) == sent,
        "a later record with `p0`'s text reads its vector without a call, and `recompute` \
         does not send the refused text again, for it is recorded as refused for good: no request, not {calls}; `p8` reads {p8:?}"
    );
    Ok(())
}

async fn weather_fails_every_text_its_request_had_not_answered(store: Store) -> Held {
    use crate::backing::WEATHER;
    let l = Lake::of(store.as_ref());
    let titles = ["Weather pier 0", UNREACHABLE, WEATHER, "Weather pier 3"];
    let titles = titles.map(|t| format!("{t} quay"));
    let calls = piers(&l, &titles).await?;
    let got = pier_vecs(store.as_ref(), 4).await?;
    // The weather as its case says it: the backend answered 503.
    let remote = lakelands_api::error::Remote::Embedding {
        model: EMBED_MODEL.to_owned(),
    };
    let exchange = lakelands_api::error::Exchange::Status { status: 503 };
    let down = Situation::Remote { remote, exchange }.to_string();
    ensure!(
        calls == 5
            && got[0] == "east"
            && got[1].contains("refused the texts")
            && got[2..].iter().all(|g| *g == down),
        "`p1`'s text is refused and `p2`'s meets weather: the halves are asked, `p0` is \
         embedded, `p1` holds its refusal, and the weather of `p2`'s request is recorded for \
         `p2` and `p3` without narrowing it, in 5 requests; {calls} requests, and the piers \
         read {got:?}"
    );
    Ok(())
}

async fn coverage(store: &dyn LakeStore, what: &str) -> Result<(u64, u64), Failure> {
    let c = store
        .vector_coverage(&TypeName::from("note"))
        .await
        .must(&format!("asking vector_coverage of `note` {what}"))?;
    match c.as_slice() {
        [one] if one.field.as_str() == "vec" => Ok((one.embedded, one.due)),
        other => Err(Failure::new(format!(
            "`note` has one embedding field, `vec`; vector_coverage {what} answered {other:?}"
        ))),
    }
}

async fn vector_coverage_counts_embedded_and_due_records_at_the_head(store: Store) -> Held {
    let l = notes(store.as_ref()).await?;
    for (key, title) in [
        ("n1", "Coverage harbour one"),
        ("n2", "Coverage harbour two"),
        ("n3", "Coverage harbour three"),
        ("n0", ""),
    ] {
        l.upsert("note", key, json!({"title": title})).await?;
    }
    let got = coverage(store.as_ref(), "once the backend settled").await?;
    ensure!(
        got == (3, 0),
        "three notes with text are embedded and one has none: (embedded, due) is (3, 0), and \
         vector_coverage answered {got:?}"
    );

    let failing = ["Coverage harbour four", "Coverage harbour five"];
    for (key, title) in [("n4", failing[0]), ("n5", failing[1])] {
        unplug_text(title);
        l.upsert("note", key, json!({"title": title})).await?;
    }
    let got = coverage(store.as_ref(), "with two embeddings failed").await?;
    ensure!(
        got == (3, 2),
        "two notes whose embedding failed are due: (3, 2) is expected, and vector_coverage \
         answered {got:?}"
    );

    for title in failing {
        plug_text(title);
    }
    recomputed(&l).await?;
    let got = coverage(store.as_ref(), "after the redeclaration's retry").await?;
    ensure!(
        got == (5, 0),
        "`recompute` of `note` retries the two failures: (5, 0) is expected, and \
         vector_coverage answered {got:?}"
    );

    l.retire("note", "n1").await?;
    let got = coverage(store.as_ref(), "after a retire").await?;
    ensure!(
        got == (4, 0),
        "a retired note holds no vector the head counts: (4, 0) is expected, and \
         vector_coverage answered {got:?}"
    );

    let missing = store.vector_coverage(&TypeName::from("nowhere")).await;
    ensure!(
        matches!(missing, Err(Error::NotFound { .. })),
        "vector_coverage of a type the lake does not hold is not found; it answered {missing:?}"
    );
    l.declare(type_decl("plain", vec![field("text", StorageKind::Text)]))
        .await?;
    let none = store
        .vector_coverage(&TypeName::from("plain"))
        .await
        .must("asking vector_coverage of a type without embeddings")?;
    ensure!(
        none.is_empty(),
        "a type without embedding fields covers none; vector_coverage answered {none:?}"
    );
    Ok(())
}

check! { VECTOR_COVERAGE_REFUSED = vector_coverage_counts_a_text_refused_for_good_apart_from_due, "022, extended, lakelands#2189 and 116: vector_coverage answers, per embedding field, the records whose text the embedder refused for good (`refused`) apart from those still due: a text that fails transiently stays due, a refused one is not due, and a refused record whose text changes is due again, or embedded once the backend takes the new text; a principal whose sight narrows the type is answered the same counts over the records it is answered", embedding }
/// `(embedded, due, refused)` of `vec` in a coverage answer.
fn triple(c: &[lakelands_api::read::VectorCoverage]) -> Result<(u64, u64, u64), String> {
    match c {
        [one] if one.field.as_str() == "vec" => Ok((one.embedded, one.due, one.refused)),
        other => Err(format!("{other:?}")),
    }
}

async fn vector_coverage_counts_a_text_refused_for_good_apart_from_due(store: Store) -> Held {
    use super::only::holder;
    let l = Lake::of(store.as_ref());
    l.declare(notes_by(&["title"], EMBED_MODEL, 2)).await?;
    let (refused, failing) = (format!("{UNREACHABLE} coverage"), "Refused harbour failing");
    unplug_text(failing);
    for (key, title) in [
        ("n1", "Refused harbour one"),
        ("n2", "Refused harbour two"),
        ("n3", failing),
        ("n4", refused.as_str()),
        ("n0", ""),
    ] {
        l.upsert("note", key, json!({"title": title})).await?;
    }
    let note = TypeName::from("note");
    let asked = l.cat.vector_coverage(&l.own, &note).await;
    let got = triple(&asked.must("asking vector_coverage of `note`")?.data);
    ensure!(
        got == Ok((2, 1, 1)),
        "two notes are embedded, one fails with weather and one holds a refusal for good:          (embedded, due, refused) is (2, 1, 1), and vector_coverage answered {got:?}"
    );
    // The record says it too: a refusal for good carries `error` and
    // `refused`; weather carries `error` alone; a vector carries neither.
    let marks = |key: &str, r: &Record| {
        let m = r.meta.get("vec");
        (
            key.to_owned(),
            m.is_some_and(|m| m.error.is_some()),
            m.is_some_and(|m| m.refused),
        )
    };
    let mut got = Vec::new();
    for key in ["n4", "n3", "n1"] {
        got.push(marks(key, &l.read("note", key).await?));
    }
    ensure!(
        got == [
            ("n4".to_owned(), true, true),
            ("n3".to_owned(), true, false),
            ("n1".to_owned(), false, false)
        ],
        "read with provenance, the refused note's `vec` meta holds `error` and `refused`, the note \
         that failed with weather `error` alone, and the embedded one neither; (key, error, \
         refused) read {got:?}"
    );
    let s = store.as_ref();
    for (who, only, key, want) in [
        ("sees_refused", refused.as_str(), "n4", (0, 0, 1)),
        ("sees_failing", failing, "n3", (0, 1, 0)),
        ("sees_one", "Refused harbour one", "n1", (1, 0, 0)),
    ] {
        let sight = json!({"default": "read", "types": {"note": {"only": {"title": only}}}});
        let who = holder(s, who, sight);
        let seen = crate::fixture::read(l.cat.as_ref(), &who, "note", key).await?;
        let seen = marks(key, &seen);
        let marked = (seen.1, seen.2) == (want.1 + want.2 == 1 && key != "n1", want.2 == 1);
        ensure!(
            marked,
            "`{}`, answered `note` `{key}`, reads its `vec` meta as (error, refused) {:?}; it \
             is the record's marker, as the owner reads it",
            who.id,
            (seen.1, seen.2)
        );
        let asked = l.cat.vector_coverage(&who, &note).await;
        let asked = asked.must("a narrowed principal asking vector_coverage")?;
        let got = triple(&asked.data);
        ensure!(
            got == Ok(want),
            "`{}`, answered the one note titled {only:?}, asked vector_coverage: (embedded, due, \
             refused) is {want:?}, and it was answered {got:?}",
            who.id
        );
    }
    // New content is a new input: the refused note is due again, and the
    // backend takes this text.
    let better = "Refused harbour shortened";
    l.upsert("note", "n4", json!({"title": better})).await?;
    plug_text(failing);
    recomputed(&l).await?;
    let now = l.read("note", "n4").await?;
    ensure!(
        now.meta
            .get("vec")
            .is_some_and(|m| !m.refused && m.error.is_none()),
        "a refused note whose text changed holds the new output and no `refused`; its `vec` meta \
         reads {:?}",
        now.meta.get("vec")
    );
    let asked = l.cat.vector_coverage(&l.own, &note).await;
    let asked = asked.must("asking vector_coverage after the new text")?;
    let got = triple(&asked.data);
    ensure!(
        got == Ok((4, 0, 0)),
        "a refused note whose text changed is embedded once the backend takes it, and the \
         retry makes the failing one: (4, 0, 0) is expected, and vector_coverage answered {got:?}"
    );
    // A new text that is refused again is refused, not due.
    let again = format!("{UNREACHABLE} coverage again");
    l.upsert("note", "n4", json!({"title": again})).await?;
    let asked = l.cat.vector_coverage(&l.own, &note).await;
    let asked = asked.must("asking vector_coverage after a second refusal")?;
    let got = triple(&asked.data);
    ensure!(
        got == Ok((3, 0, 1)),
        "a note whose new text is refused again is refused, and no longer embedded: (3, 0, 1) \
         is expected, and vector_coverage answered {got:?}"
    );
    let again = l.read("note", "n4").await?;
    ensure!(
        again
            .meta
            .get("vec")
            .is_some_and(|m| m.refused && m.error.is_some()),
        "a note whose new text is refused again is marked `refused`; its `vec` meta reads {:?}",
        again.meta.get("vec")
    );
    Ok(())
}

check! { EMBED_DEFERRED = a_write_that_defers_its_computed_fields_answers_before_them, "022, extended: a write made with `defer_computed_fields` answers at its own position while its embedding is being made: there its record reads with its text and a `vec` holding no value and no error, a lexical search finds it at once and a vector search leaves it out without failing; a task of the lake's own then makes the embedding, no later write asked, and the vector search finds it; a write without the option answers with its vector filled", embedding }
check! { EMBED_DEFERRED_UPDATE = a_record_written_again_while_its_deferred_embedding_is_made_ends_with_its_latest_text, "022, extended: a record written again with `defer_computed_fields` holds no vector of its earlier text while its new text's embedding is made, and one written again while that embedding is in flight ends with the vector of its latest text, though that vector was recorded before the earlier text's answer, or its latest text's call waited behind the one in flight", embedding }
check! { EMBED_DEFERRED_VERB = a_deferred_verb_call_answers_before_its_embedding_and_an_external_one_waits, "022, extended: a call of a verb that writes made with `defer_computed_fields` answers at its own position, the embedding of the text it wrote holding no value and no error there, and a task of the lake's own makes it; a call that hands an external verb to its executor waits for the executor as without the option and answers with its output", embedding }
check! { VECTOR_COVERAGE_WHERE = vector_coverage_over_a_filter_counts_the_records_it_selects, "116: vector_coverage_where answers vector_coverage's counts, embedded, due and refused, over the records the filter selects", embedding }
type Covered = lakelands_api::Result<Vec<lakelands_api::read::VectorCoverage>>;

/// `note` A embedded in batch `a`, B due and C refused in batch `bc`.
async fn batches(l: &Lake, failing: &str) -> Held {
    let vec = embedding("vec", 2, &["title"], EMBED_MODEL);
    let fields = vec![searchable("title"), field("batch", StorageKind::Text), vec];
    l.declare(type_decl("note", fields)).await?;
    unplug_text(failing);
    let refused = format!("{UNREACHABLE} {failing}");
    for (key, title, batch) in [
        ("a", "Batch quay one", "a"),
        ("b", failing, "bc"),
        ("c", refused.as_str(), "bc"),
    ] {
        let fields = json!({"title": title, "batch": batch});
        l.upsert("note", key, fields).await?;
    }
    Ok(())
}

async fn covered_where(l: &Lake, who: &Principal, filter: &str) -> Covered {
    let (note, filter) = (TypeName::from("note"), Condition::from(filter));
    let asked = l.cat.vector_coverage_where(who, &note, &filter);
    asked.await.map(|r| r.data)
}

async fn vector_coverage_over_a_filter_counts_the_records_it_selects(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    batches(&l, "Batch quay failing").await?;
    for (filter, want) in [
        ("batch = 'bc'", (0, 1, 1)),
        ("batch = 'a'", (1, 0, 0)),
        ("batch = 'nobody'", (0, 0, 0)),
    ] {
        let asked = covered_where(&l, &l.own, filter).await;
        let got = triple(&asked.must("asking over a filter")?);
        ensure!(got == Ok(want), "over `{filter}`: {want:?}; got {got:?}");
    }
    Ok(())
}

check! { VECTOR_COVERAGE_WHERE_ASKED = vector_coverage_over_a_filter_tells_no_more_than_a_find, "116 and lakelands#1595: vector_coverage_where refuses what a find with its filter refuses, counts the records that find counts, and names no embedding field its principal cannot read", embedding }
async fn vector_coverage_over_a_filter_tells_no_more_than_a_find(store: Store) -> Held {
    use {super::only::holder, crate::fixture::field_access};
    let (l, failing) = (Lake::of(store.as_ref()), "Told quay failing");
    batches(&l, failing).await?;
    let (s, own) = (store.as_ref(), json!({"title": failing}));
    let rows = json!({"default": "read", "types": {"note": {"only": own}}});
    let whole = json!({"default": "read",
        "types": {"note": {"only": own, "whole_sets_only": true}}});
    let (note, filter) = (TypeName::from("note"), "batch = 'bc'");
    for (who, want) in [
        (holder(s, "told_rows", rows), Some((0, 1, 0))),
        (holder(s, "told_whole", whole), None),
        (holder(s, "told_hidden", json!({"default": "none"})), None),
        (
            field_access(s, "told_blind", "note", &[("batch", Access::None)]),
            None,
        ),
    ] {
        let find = Find {
            filter: Some(filter.into()),
            total: true,
            ..Find::default()
        };
        let found = l.cat.find(&who, &note, find).await;
        let asked = covered_where(&l, &who, filter).await;
        let agreed = match (&found, &asked, want) {
            (Ok(found), Ok(counts), Some(want)) => {
                let counted = want.0 + want.1 + want.2;
                matches!(&found.data, Found::Records { total, .. } if *total == Some(counted))
                    && triple(counts) == Ok(want)
            }
            (Err(found), Err(asked), None) => found.to_string() == asked.to_string(),
            _ => false,
        };
        ensure!(agreed, "`{}`: find {found:?}, coverage {asked:?}", who.id);
    }
    let unread = field_access(s, "told_no_vec", "note", &[("vec", Access::None)]);
    let asked = covered_where(&l, &unread, filter).await;
    let got = asked.must("asking without `vec`")?;
    ensure!(got.is_empty(), "an unreadable field: {got:?}");
    Ok(())
}

check! { INGEST_DEFERRED = an_ingest_that_defers_its_computed_fields_answers_before_them, "022/135: an ingest made with `defer_computed_fields` answers at its append: there its record reads with its text and a `vec` holding no value and no error, and the lake then makes the embedding with no later write; an ingest without the option answers with its vector filled", embedding }

check! { EMBED_ONLY_DEFERRED = a_write_that_defers_its_embeddings_answers_after_its_functions, "022, extended: a write or an ingest made with `defer_embeddings` answers once every backed field that reads no embedding is filled, before its embedding is made; a function that reads the embedding is filled after it, and with `defer_computed_fields` also set that alone applies", embedding }
check! { EMBED_ONLY_DEFERRED_OTHERS = a_write_that_defers_its_embeddings_waits_for_no_other_writes_embedding, "022, extended: a write made with `defer_embeddings` does not embed what an earlier write still owes before it answers", embedding }
check! { EMBED_ONLY_DEFERRED_KEPT = an_embedding_a_write_deferred_alone_is_made_after_a_restart, "022, extended: an embedding deferred with `defer_embeddings` stays owed across a restart and is made after it", reopens }

/// A type embedding its searchable `title` into `vec`, with `name`, the
/// title as the suite's backing answers it, and `late`, the same from a
/// function that reads `vec` too: `note`, whose title is written, and
/// `feed`, whose title a source ingests.
async fn named_quays(store: &dyn LakeStore, token: &str) -> Result<Lake, Failure> {
    let config = json!({"token": token, "echo": "title"});
    let l = echoing(store, "lookup", "title", config.clone()).await?;
    // A function waits for what its inputs name: this one for `vec`.
    l.declare_json(json!({
        "declare": "function", "name": "after", "backing": KIND,
        "inputs": [{"name": "title", "type": {"kind": "text"}}, {"name": "vec"}],
        "config": config
    }))
    .await?;
    let fed = FieldDecl {
        searchable: true,
        ..sourced("title", StorageKind::Text)
    };
    for (ty, title) in [("note", searchable("title")), ("feed", fed)] {
        let mut declared = quays();
        declared.name = ty.into();
        declared.fields[0] = title;
        for (name, function, reads) in [
            ("name", "lookup", &["title"][..]),
            ("late", "after", &["title", "vec"]),
        ] {
            let by = computed_by(name, StorageKind::Text, function, reads);
            declared.fields.push(by);
        }
        l.declare(declared).await?;
    }
    Ok(l)
}

/// Upsert the `note` `key` with `opts`, answering the write's position.
async fn note_titled(
    l: &Lake,
    key: &str,
    title: &str,
    opts: WriteOpts,
) -> Result<Position, Failure> {
    let (note, key) = (TypeName::from("note"), RecordKey::from(key));
    let fields = patch(json!({"title": title}));
    let written = l.cat.upsert(&l.own, &note, &key, fields, opts).await;
    Ok(written.must("upserting a `note`")?.position())
}

fn embeddings_deferred() -> WriteOpts {
    WriteOpts {
        defer_embeddings: true,
        ..WriteOpts::default()
    }
}

async fn a_write_that_defers_its_embeddings_answers_after_its_functions(store: Store) -> Held {
    let l = named_quays(store.as_ref(), "embed_only_deferred").await?;
    for (key, ingested, both) in [
        ("w", false, false),
        ("i", true, false),
        ("wb", false, true),
        ("ib", true, true),
    ] {
        let text = format!("held-only-{key}");
        let ty = if ingested { "feed" } else { "note" };
        let at = if ingested {
            let wire = SourceId::from("wire");
            let opts = lakelands_api::IngestOpts {
                defer_computed_fields: both,
                defer_embeddings: true,
                ..lakelands_api::IngestOpts::default()
            };
            let one = vec![source_record(ty, key, json!({"title": text}))];
            let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &wire, opts, one);
            let said = said.await.must("ingesting, embeddings deferred")?;
            said.last().map(|w| w.position)
        } else {
            let opts = WriteOpts {
                defer_computed_fields: both,
                ..embeddings_deferred()
            };
            Some(note_titled(&l, key, &text, opts).await?)
        };
        let ty_name = TypeName::from(ty);
        let got = l.cat.get(&l.own, &ty_name, get_at(key, at));
        let r = got.await.must("reading the record at its answer")?.data;
        let (waits, held) = waiting_with(&r, &text);
        let named = value(&r, "name") == Some(&json!(text));
        let late = value(&r, "late").is_some_and(|v| !v.is_null());
        ensure!(
            waits && named != both && !late,
            "`{key}` (ingested: {ingested}, both options: {both}) reads at its answer with \
             no `vec`, no `late`, and `name` filled exactly without both; it reads {held}, \
             `name` {:?}, `late` {:?}",
            value(&r, "name"),
            value(&r, "late")
        );
        release(&text);
        let filled = came(|| async {
            let r = l.read(ty, key).await;
            r.is_ok_and(|r| {
                is_east(&value(&r, "vec").cloned())
                    && value(&r, "name") == Some(&json!(text))
                    && value(&r, "late") == Some(&json!(text))
            })
        });
        ensure!(filled.await, "`{key}` is filled whole with no later write");
    }
    Ok(())
}

async fn a_write_that_defers_its_embeddings_waits_for_no_other_writes_embedding(
    store: Store,
) -> Held {
    let l = named_quays(store.as_ref(), "embed_only_others").await?;
    // One write owing more than one batch holds, 64: its drain asks for the
    // first batch, and the last record waits for the next.
    let (first, last) = ("held-first of many", "held-last of many");
    let text = |n: usize| match n {
        0 => first.to_owned(),
        64 => last.to_owned(),
        n => format!("Quay {n} of many"),
    };
    let records = (0..=64)
        .map(|n| source_record("feed", &format!("m{n:02}"), json!({"title": text(n)})))
        .collect();
    let wire = SourceId::from("wire");
    let opts = lakelands_api::IngestOpts {
        defer_computed_fields: true,
        ..lakelands_api::IngestOpts::default()
    };
    let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &wire, opts, records);
    said.await.must("ingesting, computed fields deferred")?;
    let asked = came(|| async { embedded(first) == 1 }).await;
    ensure!(asked, "the earlier write's embeddings were never asked for");
    // It queues behind the batch in flight, which is held five seconds at
    // most.
    let mine = "held-only-beside";
    note_titled(&l, "b", mine, embeddings_deferred()).await?;
    let (b, m) = (l.read("note", "b").await?, l.read("feed", "m64").await?);
    ensure!(
        value(&b, "name") == Some(&json!(mine))
            && waiting_with(&b, mine).0
            && waiting_with(&m, last).0,
        "`b` answers with its `name`, before its own embedding and the earlier write's next \
         batch; `b` reads {b:?}, `m64` reads {m:?}"
    );
    for held in [first, last, mine] {
        release(held);
    }
    let all = came(|| async {
        let (b, m) = (l.read("note", "b").await, l.read("feed", "m64").await);
        b.is_ok_and(|r| is_east(&value(&r, "vec").cloned()))
            && m.is_ok_and(|r| is_east(&value(&r, "vec").cloned()))
    });
    ensure!(all.await, "both writes' embeddings are made");
    Ok(())
}

async fn an_embedding_a_write_deferred_alone_is_made_after_a_restart(
    store: Store,
    reopen: Reopen,
) -> Held {
    let mut store = opened(&reopen, store, Some(backing::embedder())).await?;
    let l = Lake::of(store.as_ref());
    l.declare(quays()).await?;
    // Held, then failed: the answer does not wait for either.
    let text = "held-kept quay";
    unplug_text(text);
    note_titled(&l, "n", text, embeddings_deferred()).await?;
    let got = waiting(store.as_ref(), "note", "n").await?;
    ensure!(
        got == ((0, 1, 0), None),
        "the write answers while `vec` is owed and untried: {got:?}"
    );
    release(text);
    let failed = came(|| async {
        let got = waiting(store.as_ref(), "note", "n").await;
        got.is_ok_and(|g| g.0.2 == 1)
    });
    ensure!(
        failed.await,
        "the held call was never answered with its failure"
    );
    store = opened(&reopen, store, None).await?;
    let got = waiting(store.as_ref(), "note", "n").await?;
    ensure!(
        got.0.0 == 0 && got.1.is_none(),
        "`vec` is still owed: {got:?}"
    );
    plug_text(text);
    bind_suites(&store)?;
    settled(store.as_ref()).await?;
    let got = waiting(store.as_ref(), "note", "n").await?;
    ensure!(
        got.0 == (1, 0, 0) && is_east(&got.1),
        "the owed embedding is made after the restart: {got:?}"
    );
    Ok(())
}

/// `note`, whose searchable `title` its `vec` embeds.
fn quays() -> TypeDecl {
    let vec = embedding("vec", 2, &["title"], EMBED_MODEL);
    type_decl("note", vec![searchable("title"), vec])
}

/// Upsert `fields` into the `ty` record `key` as the owner, its computed
/// fields deferred.
pub(super) async fn deferred(
    l: &Lake,
    ty: &str,
    key: &str,
    fields: Value,
) -> Result<Outcome, Failure> {
    let opts = WriteOpts {
        defer_computed_fields: true,
        ..WriteOpts::default()
    };
    let (ty, key) = (TypeName::from(ty), RecordKey::from(key));
    let fut = l.cat.upsert(&l.own, &ty, &key, patch(fields), opts);
    fut.await
        .must(&format!("upserting `{ty}` `{key}` deferred"))
}

/// The keys a search of `note` by `mode` ranks for the owner.
async fn ranked(l: &Lake, mode: SearchMode) -> Result<Vec<String>, Failure> {
    let search = Search {
        ty: "note".into(),
        ..doc_search(mode)
    };
    let got = l
        .cat
        .search(&l.own, search)
        .await
        .must("searching `note`")?;
    Ok((got.data.hits.iter())
        .map(|h| h.record.key.as_str().to_owned())
        .collect())
}

/// A lexical search of `note` for "quay", and a vector search along (1, 0).
fn quay_searches() -> [SearchMode; 2] {
    let lexical = SearchMode::lexical("quay");
    [lexical, SearchMode::vector("vec", vec![1.0, 0.0])]
}

async fn a_write_that_defers_its_computed_fields_answers_before_them(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(quays()).await?;
    let plain = l
        .upsert("note", "n0", json!({"title": "Plain quay"}))
        .await?;
    let note = TypeName::from("note");
    let got = l
        .cat
        .get(&l.own, &note, get_at("n0", Some(plain.position())));
    let vec = value(&got.await.must("reading `n0` at its answer")?.data, "vec").cloned();
    ensure!(
        is_east(&vec),
        "a write without `defer_computed_fields` answers once its embedding is recorded: \
         as of its answer `n0`'s `vec` reads (1, 0); it reads {vec:?}"
    );
    let text = "held-deferred quay";
    let at = deferred(&l, "note", "n1", json!({"title": text}))
        .await?
        .position();
    let got = l.cat.get(&l.own, &note, get_at("n1", Some(at)));
    let r = got.await.must("reading `n1` at its answer")?.data;
    let (waits, held) = waiting_with(&r, text);
    ensure!(
        waits,
        "as of its answer, a deferred write's record reads with its title and a `vec` \
         holding no value and no error, its embedding held at the backend; it reads {held}"
    );
    let [lexical, along] = quay_searches();
    let (found, near) = (ranked(&l, lexical).await?, ranked(&l, along.clone()).await?);
    ensure!(
        found.contains(&"n1".to_owned()) && near == ["n0"],
        "while its embedding is made, a lexical search finds `n1` and a vector search ranks \
         `n0` alone; they ranked {found:?} and {near:?}"
    );
    let filter = format!("title = '{text}'");
    let rows = l.all_found("note", find_where(&filter)).await?;
    let c = store.vector_coverage(&note).await;
    let due: Vec<u64> = c
        .must("asking vector_coverage of `note`")?
        .iter()
        .map(|c| c.due)
        .collect();
    ensure!(
        matches!(rows.as_slice(), [r] if r.key.as_str() == "n1") && due == [1],
        "while its embedding is made, a find by its title answers `n1` alone and \
         `vector_coverage` counts it due; they answered {:?} and due {due:?}",
        rows.iter().map(|r| r.key.as_str()).collect::<Vec<_>>()
    );
    release(text);
    let c = settled(store.as_ref()).await?;
    let near = ranked(&l, along).await?;
    ensure!(
        c.due == 0
            && near.contains(&"n1".to_owned())
            && is_east(&vec_of(store.as_ref(), "n1").await?),
        "the lake makes a deferred embedding with no later write: `vec` of `n1` reads \
         (1, 0) and the vector search finds it; {} records wait, it ranked {near:?}",
        c.due
    );
    Ok(())
}

async fn a_record_written_again_while_its_deferred_embedding_is_made_ends_with_its_latest_text(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(quays()).await?;
    let (stale, latest) = ("held-stale pier", "north pier");
    // The latest text's vector is recorded first, by another note.
    l.upsert("note", "n0", json!({"title": latest})).await?;
    l.upsert("note", "n1", json!({"title": "Plain pier"}))
        .await?;
    deferred(&l, "note", "n1", json!({"title": stale})).await?;
    let earlier = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        earlier.as_ref().is_none_or(Value::is_null),
        "`n1` written again with its embedding deferred holds no vector of its earlier text \
         meanwhile; it reads {earlier:?}"
    );
    ensure!(
        came(|| async { embedded(stale) == 1 }).await,
        "the deferred embedding of `n1` never reached the backend"
    );
    let at = deferred(&l, "note", "n1", json!({"title": latest}))
        .await?
        .position();
    release(stale);
    let recorded = || async { store.head().await.is_ok_and(|h| h > at) };
    ensure!(
        came(recorded).await,
        "the answer for {stale:?} was never recorded"
    );
    let got = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        is_north(&got),
        "`n1` ends with the vector of its latest text {latest:?}, (0, 1), not that of \
         {stale:?}, whose answer was recorded after; it reads {got:?}"
    );
    // The latest text is new, so its own call waits behind the one in flight.
    let (stale, latest) = ("held-queued pier", "north pier, new");
    deferred(&l, "note", "n2", json!({"title": stale})).await?;
    ensure!(
        came(|| async { embedded(stale) == 1 }).await,
        "the deferred embedding of `n2` never reached the backend"
    );
    deferred(&l, "note", "n2", json!({"title": latest})).await?;
    release(stale);
    let c = settled(store.as_ref()).await?;
    let got = vec_of(store.as_ref(), "n2").await?;
    ensure!(
        c.due == 0 && is_north(&got) && embedded(latest) == 1,
        "`n2`, written again with a text never embedded while its earlier text's call was \
         in flight, ends with the vector of {latest:?}, (0, 1), made once; it reads {got:?}, \
         {} records wait and the text was sent {} times",
        c.due,
        embedded(latest)
    );
    Ok(())
}

/// The vector (0, 1), the suite's embedding of a text beginning `north`.
fn is_north(v: &Option<Value>) -> bool {
    v.as_ref()
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().map(Value::as_f64).collect::<Vec<_>>() == [Some(0.0), Some(1.0)])
}

async fn a_deferred_verb_call_answers_before_its_embedding_and_an_external_one_waits(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(quays()).await?;
    let text = "held-verb quay";
    l.cat
        .declare(
            &l.own,
            write_verb("retitle", "note", "title", &format!("'{text}'")),
        )
        .await
        .must("declaring `retitle`")?;
    l.declare_json(
        json!({"declare": "verb", "name": "ring", "on": "note", "risk": "low",
                          "effect": "external", "executor": EXECUTOR}),
    )
    .await?;
    l.upsert("note", "n1", json!({"title": "Plain quay"}))
        .await?;
    let opts = WriteOpts {
        defer_computed_fields: true,
        ..WriteOpts::default()
    };
    let (n1, note) = (RecordKey::from("n1"), TypeName::from("note"));
    let (retitle, ring) = (VerbName::from("retitle"), VerbName::from("ring"));
    let called = l
        .cat
        .call(&l.own, &retitle, Some(&n1), patch(json!({})), opts.clone());
    let at = called
        .await
        .must("calling `retitle` on `n1` deferred")?
        .position();
    let got = l.cat.get(&l.own, &note, get_at("n1", Some(at)));
    let r = got.await.must("reading `n1` at the call's answer")?.data;
    let (waits, held) = waiting_with(&r, text);
    ensure!(
        waits,
        "as of its answer, a deferred call of a verb that writes the embedded text reads \
         with that text and a `vec` holding no value and no error; it reads {held}"
    );
    release(text);
    let c = settled(store.as_ref()).await?;
    let vec = vec_of(store.as_ref(), "n1").await?;
    ensure!(
        c.due == 0 && is_east(&vec),
        "the lake makes the deferred call's embedding with no later write: `vec` of `n1` \
         reads (1, 0); it reads {vec:?}, {} records wait",
        c.due
    );
    let bell = "held-bell";
    l.upsert("note", bell, json!({"title": "Bell quay"}))
        .await?;
    let answered = AtomicBool::new(false);
    let ring: Caller<'_, Result<Option<Outcome>, Failure>> = Box::pin(async {
        let key = RecordKey::from(bell);
        let called = l
            .cat
            .call(&l.own, &ring, Some(&key), patch(json!({})), opts);
        let outcome = called.await.must("calling `ring` deferred");
        answered.store(true, Ordering::Release);
        outcome.map(Some)
    });
    let held: Caller<'_, Result<Option<Outcome>, Failure>> = Box::pin(async {
        ensure!(
            came(|| async { executed(bell) == 1 }).await,
            "the deferred call of the external `ring` never reached its executor"
        );
        let early = answered.load(Ordering::Acquire);
        release(bell);
        ensure!(
            !early,
            "a deferred call of an external verb waits for its executor as without the \
             option; it answered while the executor held the call"
        );
        Ok(None)
    });
    let [rung, held] = <[_; 2]>::try_from(join_all(vec![ring, held]).await)
        .map_err(|_| Failure::new("two callers answer two outcomes"))?;
    held?;
    let output = match rung? {
        Some(Outcome::Applied { output, .. }) => output,
        other => fail!("`ring` answered {other:?}"),
    };
    let want = json!({"done": "ring", "record": bell});
    ensure!(
        output.as_ref() == Some(&want),
        "a deferred call of an external verb answers with its executor's output {want}; it \
         answered {output:?}"
    );
    Ok(())
}

/// `(embedded, due, failed)` of `vec` in a coverage answer, or what it answered.
fn of_vec(c: &[lakelands_api::read::VectorCoverage]) -> Result<(u64, u64, u64), String> {
    match c {
        [one] if one.field.as_str() == "vec" => Ok((one.embedded, one.due, one.failed)),
        other => Err(format!("{other:?}")),
    }
}

async fn a_principals_coverage_counts_what_it_is_answered(store: Store) -> Held {
    use super::only::{holder, not_found};
    // `note` is declared `secret`: one not shown it is answered as if it
    // were not there.
    let l = Lake::of(store.as_ref());
    let note = notes_by(&["title", "body"], EMBED_MODEL, 2);
    l.declare(TypeDecl {
        secret: true,
        ..note
    })
    .await?;
    let failing = "Asked harbour failing";
    unplug_text(failing);
    for (key, title) in [
        ("n1", "Asked harbour mine"),
        ("n2", "Asked harbour theirs"),
        ("n3", failing),
        ("n0", ""),
    ] {
        l.upsert("note", key, json!({"title": title})).await?;
    }
    plug_text(failing);
    let note = TypeName::from("note");
    let host = of_vec(
        &store
            .vector_coverage(&note)
            .await
            .must("the host's coverage")?,
    );
    let s = store.as_ref();
    let mine =
        json!({"default": "read", "types": {"note": {"only": {"title": "Asked harbour mine"}}}});
    let hidden = json!({"default": "read", "types": {"note": {"default": "none"}}});
    let theirs =
        json!({"field": "title", "values": ["Asked harbour theirs"], "fields": {"vec": "none"}});
    let lowered =
        json!({"default": "read", "restricted": true, "types": {"note": {"hide_where": [theirs]}}});
    for (who, want) in [
        (
            holder(s, "reader", json!({"default": "read"})),
            host.clone(),
        ),
        (holder(s, "mine", mine), Ok((1, 0, 0))),
        (holder(s, "lowered", lowered), Ok((1, 2, 1))),
        (
            crate::fixture::field_access(s, "blind", "note", &[("vec", Access::None)]),
            Err("[]".to_owned()),
        ),
    ] {
        let asked = l.cat.vector_coverage(&who, &note).await;
        let got = asked.must(&format!("`{}` asking vector_coverage of `note`", who.id))?;
        let got = of_vec(&got.data);
        ensure!(
            got == want,
            "`{}` asked vector_coverage of `note`, whose (embedded, due, failed) is \
             {host:?} to the host, and was answered {got:?}; {want:?} was expected",
            who.id
        );
    }
    let blind = holder(s, "hidden", hidden);
    not_found(
        "vector_coverage of `note` asked by one it is not shown to",
        l.cat.vector_coverage(&blind, &note).await,
    )
}

async fn an_ingest_that_defers_its_computed_fields_answers_before_them(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let vec = embedding("vec", 2, &["title"], EMBED_MODEL);
    let title = FieldDecl {
        searchable: true,
        ..sourced("title", StorageKind::Text)
    };
    l.declare(type_decl("note", vec![title, vec])).await?;
    let note = TypeName::from("note");
    let wire = SourceId::from("wire");
    let ingest = |key: &str, text: &str, defer: bool| {
        let opts = lakelands_api::IngestOpts {
            defer_computed_fields: defer,
            ..lakelands_api::IngestOpts::default()
        };
        let one = vec![source_record("note", key, json!({"title": text}))];
        lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &wire, opts, one)
    };
    let plain = ingest("n0", "Plain quay", false)
        .await
        .must("an ingest without the option")?;
    let at = plain.last().map(|w| w.position);
    let got = l.cat.get(&l.own, &note, get_at("n0", at));
    let vec = value(&got.await.must("reading `n0` at its answer")?.data, "vec").cloned();
    ensure!(
        is_east(&vec),
        "an ingest without `defer_computed_fields` answers once its embedding is recorded: \
         `n0`'s `vec` reads (1, 0); it reads {vec:?}"
    );
    let text = "held-ingest quay";
    let said = ingest("n1", text, true)
        .await
        .must("an ingest deferring its computed fields")?;
    let at = said.last().map(|w| w.position);
    let got = l.cat.get(&l.own, &note, get_at("n1", at));
    let r = got.await.must("reading `n1` at its answer")?.data;
    let (waits, held) = waiting_with(&r, text);
    ensure!(
        waits,
        "as of its answer, a deferring ingest's record reads with its title and a `vec` \
         holding no value and no error; it reads {held}"
    );
    release(text);
    let c = settled(store.as_ref()).await?;
    ensure!(
        c.due == 0 && is_east(&vec_of(store.as_ref(), "n1").await?),
        "the lake makes the embedding with no later write: `vec` of `n1` reads (1, 0); \
         {} records wait",
        c.due
    );
    Ok(())
}
