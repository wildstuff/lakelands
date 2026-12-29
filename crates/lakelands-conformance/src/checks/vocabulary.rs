//! A host's own `sys.` types reach a lake through its system vocabulary
//! (`docs/decisions/003-reservation-by-namespace.md`, `docs/seams.md`,
//! `SystemVocabulary`). The store consults the vocabulary each time a
//! writer opens the lake and declares the types it allows and the lake
//! does not hold yet, so a type the host adds later reaches a lake that
//! already exists, and a lake the host withholds a type from never holds
//! it. A vocabulary naming a type under `sys.link.`, or one of the four
//! names the store keeps for its own readers, is refused at the writer's
//! open, naming the type, and nothing is appended. A type the lake holds
//! without fields the vocabulary has since added is declared again by a
//! writer's open, and refused to a reader's until one has; a vocabulary
//! that changes a held type in any other way is refused at the open.
//! An open writer lays the marks of the store's own types again from a
//! fresh vocabulary without a reopen, under the open's rule: a change
//! lands at a position, and an unchanged one appends nothing.

use lakelands_api::ontology::{ConstraintDecl, UniqueDecl};

use crate::fixture::{doors, owner};
use crate::prelude::*;

check!(
    HOST_TYPES_AT_OPEN = a_host_type_is_declared_when_a_writer_opens_the_lake,
    "003 and seams, SystemVocabulary: each writer open declares the host's sys. types the lake may hold and does not hold yet; a type added later reaches the existing lake, and a withheld one never does",
    reopens
);

check!(
    RESERVED_NAME_REFUSES_OPEN = a_vocabulary_naming_a_reserved_type_refuses_the_writers_open,
    "003, 035 and seams, SystemVocabulary: a host vocabulary naming a type under sys.link. or one of the store's own four (sys.source, sys.provenance, sys.setting, sys.aging_rule) is refused at the writer's open as invalid, naming the type as reserved, before the marks it lays on the store's own types are judged; nothing is appended, and the lake never holds it",
    reopens
);

check!(
    HOST_TYPE_CHECKED_AT_OPEN = a_host_type_a_declaration_would_refuse_refuses_the_writers_open,
    "003 and 006, extended (lakelands#835), and seams, SystemVocabulary: a host's type the lake does not hold passes the checks a declaration passes, beside the types before it: a vocabulary with a type whose `key` names no field it declares, with a view keyed by other fields than its `group_by`, with a relation to an undeclared type, and with a view that nothing fills, is refused at the writer's open as invalid, naming the type; nothing is appended, the lake holds none of the vocabulary's types, and the same open without the type succeeds",
    reopens
);

check!(
    TOOL_NAME_REFUSES_OPEN =
        a_vocabulary_whose_tools_would_bear_anothers_names_refuses_the_writers_open,
    "027, extended (lakelands#893), and seams, SystemVocabulary: no door leaves a lake with a problem among its tools' names, a writer's open among them: a host vocabulary with a type whose tools would bear the names of a declared type's, with one whose tool a verb is named as, and with two of its own that would share their tools' names, is refused at the writer's open as `tool_names`, naming both sides; nothing is appended and the lake holds no type of that vocabulary; it then takes a plain type from its owner and from one kept from the declared type, its tools are generated, and it opens with the same vocabulary once the type is withheld from it",
    reopens
);

check!(
    HOST_TYPE_GAINS_A_FIELD = a_host_type_that_gains_a_field_is_declared_again_at_a_writers_open,
    "003, extended (lakelands#1293), and seams, SystemVocabulary: a lake that holds a host's type without an optional field the host's vocabulary has since added between two it holds, its description changed beside it, is refused to a reader as `vocabulary_upgrade_owed`, naming the lake and the type; a writer's open declares the type again with the field, in its version after the one held: the record written before reads the same, a write of the new field is applied, a reader then opens the lake, and the next writer's open declares nothing again; a vocabulary that only reorders the type's fields and annotates it is read by a reader as held and declared again by a writer's open, and one whose annotation key no door takes is refused at the writer's open as a door refuses it",
    given
);

check!(
    HOST_TYPE_RESHAPED_REFUSES_OPEN =
        a_vocabulary_that_reshapes_a_held_type_refuses_the_writers_open,
    "003, extended (lakelands#1293), and seams, SystemVocabulary: a host vocabulary that removes a field of a type the lake holds, retypes one, adds a required one, changes its key, or adds a constraint to it, alone or beside an optional field added, is refused at the writer's open as invalid, `vocabulary_changed`, naming the type and the change; nothing is appended, and the lake holds the type and its record as before",
    reopens
);

check!(
    OWN_TYPE_MARKED = a_vocabulary_marks_the_settings_type_and_describe_hands_the_mark_back,
    "003, extended (lakelands#1854), and seams, SystemVocabulary: a host vocabulary may annotate the store's own `sys.setting` without declaring it: a writer's open declares the type again with the annotation, the settings it holds read the same, and `describe_type` hands the annotation back after the lake is opened again; the next writer's open with the same vocabulary declares nothing again, one that marks nothing takes the annotation off, and one whose annotation key no door takes is refused at the writer's open as a door refuses it",
    reopens
);

check!(
    OWN_FIELD_MARKED = a_vocabulary_marks_a_field_of_the_settings_type_and_describe_hands_it_back,
    "003, extended (lakelands#1863), and seams, SystemVocabulary: a host vocabulary may annotate a field of the store's own `sys.setting` without declaring it: a writer's open declares the type again, in its version after the one held, with the annotation on that field alone, the settings it holds read the same, and `describe_type` hands the annotation back on the field; the next writer's open with the same vocabulary declares nothing again, one whose field annotation key no door takes is refused at the writer's open as a door refuses it, and one that marks nothing takes the annotation off",
    reopens
);

check!(
    OWN_FIELD_UNDECLARED = a_vocabulary_marking_a_field_the_settings_type_lacks_is_refused_at_open,
    "003, extended (lakelands#1863), and seams, SystemVocabulary: a host vocabulary that annotates a field `sys.setting` does not declare, `unit`, is refused at the writer's open as invalid, `unknown_field`, naming the type and the field; nothing is appended, and the lake holds the type as before",
    reopens
);

check!(
    OWN_MARKS_LAID_AGAIN = a_writer_lays_the_settings_types_marks_again_without_a_reopen,
    "003, extended (lakelands#1868), and seams, SystemVocabulary: an open writer lays the marks of a fresh vocabulary on the store's own `sys.setting` without a reopen, by the rule its open lays them: the type is declared again at a position after the head, `describe_type` hands back the new field mark at once and the old one as of before; the same marks again append nothing, a mark on a field the type lacks or with a key no door takes is refused as the open refuses it, appending nothing, and a `declare` of `sys.setting` stays refused `reserved`",
    reopens
);

/// The suite's backings beside a host's vocabulary.
fn with(vocabulary: Arc<dyn lakelands_api::seam::SystemVocabulary>) -> Seams {
    let vocabulary = Some(vocabulary);
    Seams {
        backings: backing::backings(),
        vocabulary,
        ..Seams::default()
    }
}

fn reopened(vocabulary: &str, e: lakelands_api::Error) -> Failure {
    Failure::new(format!(
        "opening the lake again with a vocabulary {vocabulary} failed: {e} ({e:?})"
    ))
}

async fn holds(store: &dyn LakeStore, ty: &str) -> bool {
    doors(store)
        .describe_type(&owner(store), &TypeName::from(ty), ReadAt::default())
        .await
        .is_ok()
}

async fn a_host_type_is_declared_when_a_writer_opens_the_lake(
    store: Store,
    reopen: Reopen,
) -> Held {
    let note = || type_decl("sys.host_note", vec![field("text", StorageKind::Text)]);
    let tag = || type_decl("sys.host_tag", vec![field("label", StorageKind::Text)]);
    let hidden = || type_decl("sys.host_hidden", vec![field("x", StorageKind::Text)]);
    ensure!(
        !holds(store.as_ref(), "sys.host_note").await,
        "a lake opened with no host vocabulary already holds `sys.host_note`"
    );

    let store = reopen(
        store,
        with(backing::vocabulary(
            vec![note(), hidden()],
            &["sys.host_hidden"],
        )),
    )
    .await
    .map_err(|e| reopened("adding `sys.host_note`", e))?;
    ensure!(
        holds(store.as_ref(), "sys.host_note").await,
        "a writer opened the lake with a vocabulary adding `sys.host_note`; the lake does \
         not hold it"
    );
    ensure!(
        !holds(store.as_ref(), "sys.host_hidden").await,
        "the vocabulary withholds `sys.host_hidden` from this lake; the lake holds it all \
         the same"
    );
    Lake::of(store.as_ref())
        .upsert("sys.host_note", "n", json!({"text": "kept"}))
        .await?;

    let store = reopen(
        store,
        with(backing::vocabulary(
            vec![note(), tag(), hidden()],
            &["sys.host_hidden"],
        )),
    )
    .await
    .map_err(|e| reopened("that grew by `sys.host_tag`", e))?;
    ensure!(
        holds(store.as_ref(), "sys.host_tag").await,
        "the host added `sys.host_tag` after the lake existed; the next writer's open did \
         not declare it"
    );
    let kept = Lake::of(store.as_ref()).read("sys.host_note", "n").await?;
    ensure!(
        kept.fields.get("text") == Some(&json!("kept")),
        "`sys.host_note` `n` was written before the vocabulary grew; after the next open \
         it reads {kept:?}"
    );
    ensure!(
        !holds(store.as_ref(), "sys.host_hidden").await,
        "the vocabulary still withholds `sys.host_hidden`; the lake holds it after the \
         second open"
    );
    Ok(())
}

/// The seams of a host whose vocabulary is `types`.
fn hosting(types: Vec<lakelands_api::ontology::TypeDecl>) -> Seams {
    Seams {
        backings: backing::backings(),
        vocabulary: Some(backing::vocabulary(types, &[])),
        ..Seams::default()
    }
}

async fn a_host_type_that_gains_a_field_is_declared_again_at_a_writers_open(
    store: Store,
    given: Given,
) -> Held {
    use lakelands_api::engine::OpenMode;
    use lakelands_api::error::Situation;
    const NOTE: &str = "sys.host_note";
    let text = || field("text", StorageKind::Text);
    let tone = || field("tone", StorageKind::Text);
    let size = || field("size", StorageKind::Text);
    let before = hosting(vec![type_decl(NOTE, vec![text(), size()])]);
    let worded = Some("A note the host keeps.".to_string());
    let after = TypeDecl {
        description: worded,
        ..type_decl(NOTE, vec![text(), tone(), size()])
    };
    let after = hosting(vec![after]);
    let store = (given.reopen)(store, before)
        .await
        .map_err(|e| reopened("of `sys.host_note`", e))?;
    let l = Lake::of(store.as_ref());
    l.upsert(NOTE, "n", json!({"text": "kept"})).await?;
    let held = l.describe_type(NOTE).await?.lifecycle.version;
    let lake = store.lake().clone();
    let none = || -> crate::Lines { Box::new(|_, _| (Vec::new(), 0)) };
    let read = (given.continued)(
        Some(store),
        lake.clone(),
        none(),
        OpenMode::Read,
        after.clone(),
    );
    let read = read.await.doing("opening the lake read-only")?;
    let refused = read.opened.err();
    ensure!(
        matches!(refused.as_ref().and_then(|e| e.situation()),
            Some(Situation::VocabularyUpgradeOwed { lake: l, ty })
            if *l == lake.to_string() && ty.as_str() == NOTE),
        "a reader whose vocabulary adds `tone` to `{NOTE}`, which the lake holds without it, is \
         refused as `vocabulary_upgrade_owed`, naming the lake and the type; it answered \
         {refused:?}"
    );
    let write = (given.continued)(None, lake.clone(), none(), OpenMode::Write, after.clone());
    let write = write.await.doing("opening the lake for writing")?;
    let store = write
        .opened
        .map_err(|e| reopened("that adds `tone` to `sys.host_note`", e))?;
    let l = Lake::of(store.as_ref());
    let told = l.describe_type(NOTE).await?;
    let fields: Vec<_> = told.fields.iter().map(|f| f.name.as_str()).collect();
    ensure!(
        fields.contains(&"tone") && told.lifecycle.version == held + 1,
        "a writer's open whose vocabulary adds `tone` to `{NOTE}` declares it again, in the \
         version after {held}; it is described with {fields:?}, at version {}",
        told.lifecycle.version
    );
    let kept = l.read(NOTE, "n").await?;
    ensure!(
        kept.fields.get("text") == Some(&json!("kept")) && !kept.fields.contains_key("tone"),
        "`{NOTE}` `n`, written before the field was added, reads the same; it reads {kept:?}"
    );
    l.upsert(NOTE, "n", json!({"tone": "dry"})).await?;
    let toned = l.read(NOTE, "n").await?;
    ensure!(
        toned.fields.get("tone") == Some(&json!("dry"))
            && toned.fields.get("text") == Some(&json!("kept")),
        "a write of the new field `tone` is applied; `n` reads {toned:?}"
    );
    let head = store.head().await.must("reading the head")?;
    let read = (given.continued)(
        Some(store),
        lake.clone(),
        none(),
        OpenMode::Read,
        after.clone(),
    );
    let read = read.await.doing("opening the lake read-only")?;
    read.opened.doing("a reader's open after the upgrade")?;
    let write = (given.continued)(None, lake.clone(), none(), OpenMode::Write, after);
    let write = write.await.doing("opening the lake for writing")?;
    let store = write
        .opened
        .map_err(|e| reopened("once more with `tone`", e))?;
    let again = store.head().await.must("reading the head")?;
    ensure!(
        again == head.next(),
        "a type the lake holds as the vocabulary declares it is not declared again: the head \
         was {head}, and after the next writer's open, which takes the lease (one event), it \
         is {again}"
    );
    let marked = |key: &str| TypeDecl {
        annotations: [(key.to_string(), json!("note"))].into(),
        ..type_decl(NOTE, vec![size(), text(), tone()])
    };
    let read = (given.continued)(
        Some(store),
        lake.clone(),
        none(),
        OpenMode::Read,
        hosting(vec![marked("acme.icon")]),
    );
    let read = read.await.doing("opening the lake read-only")?;
    read.opened.map_err(|e| {
        Failure::new(format!(
            "a reader whose vocabulary reorders `{NOTE}`'s fields and annotates it reads it as \
             held; it was refused: {e}"
        ))
    })?;
    let opened =
        |vocabulary| (given.continued)(None, lake.clone(), none(), OpenMode::Write, vocabulary);
    let wrong = opened(hosting(vec![marked("icon")])).await;
    let wrong = wrong.doing("opening the lake for writing")?.opened.err();
    ensure!(
        matches!(
            wrong.as_ref().and_then(invalid_case),
            Some(Case::AnnotationKeyForm)
        ),
        "a writer's open whose vocabulary annotates `{NOTE}` with a key no door takes, `icon`, \
         is refused as a door refuses it, `annotation_key_form`; it answered {wrong:?}"
    );
    let write = opened(hosting(vec![marked("acme.icon")]))
        .await
        .doing("opening the lake for writing")?;
    let store = write
        .opened
        .map_err(|e| reopened("that reorders and annotates `sys.host_note`", e))?;
    let told = Lake::of(store.as_ref()).describe_type(NOTE).await?;
    ensure!(
        told.annotations.get("acme.icon") == Some(&json!("note"))
            && told.lifecycle.version == held + 2,
        "a writer's open whose vocabulary only reorders `{NOTE}`'s fields and annotates it \
         declares it again, not refused, in the version after {}; it is described at version \
         {} with {:?}",
        held + 1,
        told.lifecycle.version,
        told.annotations
    );
    Ok(())
}

async fn a_vocabulary_that_reshapes_a_held_type_refuses_the_writers_open(
    store: Store,
    reopen: Reopen,
) -> Held {
    use lakelands_api::error::Revision;
    const NOTE: &str = "sys.host_note";
    let text = |kind| field("text", kind);
    let tone = || field("tone", StorageKind::Text);
    let held = hosting(vec![type_decl(NOTE, vec![text(StorageKind::Text), tone()])]);
    let mut store = reopen(store, held.clone())
        .await
        .map_err(|e| reopened("of `sys.host_note`", e))?;
    Lake::of(store.as_ref())
        .upsert(NOTE, "n", json!({"text": "kept", "tone": "dry"}))
        .await?;
    let note = |fields| type_decl(NOTE, fields);
    let mood = |required| FieldDecl {
        required,
        ..field("mood", StorageKind::Text)
    };
    let plain = || ConstraintDecl {
        name: "plain".into(),
        holds: "text = 'other'".into(),
        description: None,
        at_ingest: Default::default(),
        over: None,
        each: None,
    };
    let constrained = |fields| TypeDecl {
        constraints: vec![plain()],
        ..note(fields)
    };
    let keyed = TypeDecl {
        key: vec!["text".into()],
        ..note(vec![text(StorageKind::Text), tone()])
    };
    let removes: fn(&Revision) -> bool =
        |r| matches!(r, Revision::FieldRemoved { field, .. } if field == "text");
    let retypes: fn(&Revision) -> bool =
        |r| matches!(r, Revision::FieldRetyped { field, .. } if field == "text");
    let requires: fn(&Revision) -> bool =
        |r| matches!(r, Revision::FieldAdded { field, required: true, .. } if field == "mood");
    let rekeys: fn(&Revision) -> bool = |r| matches!(r, Revision::KeyChanged { .. });
    let constrains: fn(&Revision) -> bool =
        |r| matches!(r, Revision::Otherwise { part } if part == "`constraints`");
    let claims: fn(&Revision) -> bool =
        |r| matches!(r, Revision::Otherwise { part } if part == "`unique`");
    let mut claimed = note(vec![text(StorageKind::Text), tone()]);
    claimed.unique = vec![UniqueDecl {
        name: "once".into(),
        fields: vec!["text".into()],
    }];
    let causes: fn(&Revision) -> bool =
        |r| matches!(r, Revision::Otherwise { part } if part == "`refusal_causes`");
    let mut caused = note(vec![text(StorageKind::Text), tone()]);
    caused.refusal_causes = vec!["mapping".into()];
    for (changed, decl, reason, names) in [
        (
            "removes `text`",
            note(vec![tone()]),
            "field_removed",
            removes,
        ),
        (
            "retypes `text`",
            note(vec![text(StorageKind::Boolean), tone()]),
            "field_retyped",
            retypes,
        ),
        (
            "adds a required `mood`",
            note(vec![text(StorageKind::Text), tone(), mood(true)]),
            "field_added",
            requires,
        ),
        ("keys by `text`", keyed, "key_changed", rekeys),
        (
            "adds a constraint beside an optional `mood`",
            constrained(vec![text(StorageKind::Text), tone(), mood(false)]),
            "otherwise",
            constrains,
        ),
        (
            "adds a constraint",
            constrained(vec![text(StorageKind::Text), tone()]),
            "otherwise",
            constrains,
        ),
        ("adds a uniqueness", claimed, "otherwise", claims),
        ("names a refusal cause", caused, "otherwise", causes),
    ] {
        let before = store.head().await.must("reading the head")?;
        let answer = reopen(store.clone(), hosting(vec![decl])).await;
        let told = answer.as_ref().err().map(|e| format!("{e:?}"));
        ensure!(
            matches!(answer.as_ref().err().and_then(invalid_case),
                Some(Case::VocabularyChanged { ty, reasons })
                if ty.as_str() == NOTE && matches!(reasons.as_slice(), [r] if names(r))),
            "a vocabulary that changes `{NOTE}`, which the lake holds, as it {changed} is \
             refused at the writer's open as `vocabulary_changed`, naming the type and `{reason}`; it \
             answered {told:?}"
        );
        store = reopen(store.clone(), held.clone())
            .await
            .map_err(|e| reopened("as the lake holds it", e))?;
        let after = store.head().await.must("reading the head")?;
        let kept = Lake::of(store.as_ref()).read(NOTE, "n").await?;
        ensure!(
            after == before.next()
                && kept.fields.get("text") == Some(&json!("kept"))
                && kept.fields.get("tone") == Some(&json!("dry")),
            "a refused open appends nothing and leaves the type as it was: the head was \
             {before} before it and is {after} after the next open, which takes the lease (one \
             event), and `n` reads {kept:?}"
        );
    }
    Ok(())
}

async fn a_vocabulary_naming_a_reserved_type_refuses_the_writers_open(
    store: Store,
    reopen: Reopen,
) -> Held {
    let with = |vocabulary| Seams {
        backings: backing::backings(),
        vocabulary,
        ..Seams::default()
    };
    use lakelands_api::seam::SETTING_TYPE;
    let mut store = store;
    for name in ["sys.source", "sys.link.invoice.approver"] {
        let before = store.head().await.must("reading the head")?;
        let taken = || type_decl(name, vec![field("x", StorageKind::Text)]);
        // A key no door takes on `sys.setting` beside it: the collision
        // is the refusal, whatever else the host got wrong.
        let marks = [("access".into(), json!("x"))].into();
        let vocabulary = backing::marking_beside(vec![taken()], SETTING_TYPE, marks);
        let answer = reopen(store.clone(), with(Some(vocabulary))).await;
        match answer {
            Err(e)
                if matches!(invalid_case(&e), Some(Case::VocabularyReserved { ty, .. })
                if ty == name) => {}
            Err(e) => {
                fail!(
                    "a vocabulary naming `{name}`, and marking `{SETTING_TYPE}` with a key no \
                     door takes, is refused at the writer's open as invalid, naming the type as \
                     reserved; it answered {e} ({e:?})"
                );
            }
            Ok(_) => {
                fail!(
                    "a vocabulary naming `{name}` is refused at the writer's open; the lake \
                     opened"
                );
            }
        }
        store = reopen(store.clone(), with(None))
            .await
            .map_err(|e| reopened("without the reserved name", e))?;
        let after = store.head().await.must("reading the head")?;
        ensure!(
            after == before.next(),
            "a refused open appends nothing: the head was {before} before it, and after the \
             next open (which takes the lease, one event) it is {after}"
        );
        ensure!(
            !holds(store.as_ref(), name).await,
            "a vocabulary naming `{name}` was refused; the lake holds `{name}` all the same"
        );
    }
    Ok(())
}

async fn a_host_type_a_declaration_would_refuse_refuses_the_writers_open(
    store: Store,
    reopen: Reopen,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(type_decl("item", vec![field("name", StorageKind::Text)]))
        .await?;
    let view = |name: &str, key: &[&str]| -> lakelands_api::ontology::TypeDecl {
        let n = json!([{"name": "n", "expr": "count()"}]);
        let view = json!({"source": "item", "group_by": ["name"], "measures": n});
        let fields = json!([{"name": "name", "type": {"kind": "text"}},
                            {"name": "n", "type": {"kind": "decimal"}}]);
        let v = json!({"name": name, "key": key, "fields": fields, "view": view});
        serde_json::from_value(v).expect("a type reads")
    };
    let mut keyed = type_decl("sys.keyed", vec![field("x", StorageKind::Text)]);
    keyed.key = vec!["missing".into()];
    let mut related = type_decl("sys.related", vec![field("x", StorageKind::Text)]);
    related.relations = serde_json::from_value(json!([{"name": "to", "target": "sys.nowhere"}]))
        .expect("a relation reads");
    let bad = [
        keyed,
        view("sys.apart", &["n"]),
        related,
        // Nothing fills `m`.
        serde_json::from_value(json!({"name": "sys.unfilled", "key": ["name"],
            "fields": [{"name": "name", "type": {"kind": "text"}},
                       {"name": "m", "type": {"kind": "decimal"}}],
            "view": {"source": "item", "group_by": ["name"],
                     "measures": [{"name": "n", "expr": "count()"}]}}))
        .expect("a type reads"),
    ];
    let with = |vocabulary| Seams {
        backings: backing::backings(),
        vocabulary,
        ..Seams::default()
    };
    let mut store = store;
    for t in bad {
        let name = t.name.to_string();
        let before = store.head().await.must("reading the head")?;
        let sound = type_decl("sys.sound", vec![field("x", StorageKind::Text)]);
        let vocabulary = backing::vocabulary(vec![sound, t], &[]);
        match reopen(store.clone(), with(Some(vocabulary))).await {
            Err(e) if invalid_case(&e).is_some() && format!("{e}").contains(&name) => {}
            Err(e) => {
                fail!(
                    "a vocabulary with `{name}`, which a declaration refuses, is refused at \
                     the writer's open as invalid, naming the type; it answered {e} ({e:?})"
                );
            }
            Ok(_) => {
                fail!(
                    "a vocabulary with `{name}`, which a declaration refuses, is refused at \
                     the writer's open; the lake opened"
                );
            }
        }
        store = reopen(store.clone(), with(None))
            .await
            .map_err(|e| reopened("without the refused type", e))?;
        let after = store.head().await.must("reading the head")?;
        ensure!(
            after == before.next(),
            "a refused open appends nothing: the head was {before} before it, and after the \
             next open (which takes the lease, one event) it is {after}"
        );
        for ty in ["sys.sound", name.as_str()] {
            ensure!(
                !holds(store.as_ref(), ty).await,
                "a vocabulary with `{name}` was refused; the lake holds `{ty}` all the same"
            );
        }
    }
    let sound = type_decl("sys.sound", vec![field("x", StorageKind::Text)]);
    reopen(store, with(Some(backing::vocabulary(vec![sound], &[]))))
        .await
        .map_err(|e| reopened("of a sound type", e))?;
    Ok(())
}

async fn a_vocabulary_whose_tools_would_bear_anothers_names_refuses_the_writers_open(
    store: Store,
    reopen: Reopen,
) -> Held {
    use lakelands_api::tools::{tool_base, tools};
    let with = |vocabulary| Seams {
        backings: backing::backings(),
        vocabulary,
        ..Seams::default()
    };
    let plain = |name: &str| type_decl(name, vec![field("x", StorageKind::Text)]);
    let l = Lake::of(store.as_ref());
    // `sys_audit` names its tools as `sys.audit` would, and a verb on
    // `vault` is named as a tool of `sys.memo` would be.
    for name in ["vault", &tool_base("sys.audit")] {
        l.declare(plain(name)).await?;
    }
    let made = tools(&l.describe().await?).unwrap_or_default();
    let mut doors = made.iter().map(|t| t.name.as_str());
    let door = doors.find(|n| n.starts_with("vault_")).unwrap_or_default();
    let verb = door.replacen("vault", &tool_base("sys.memo"), 1);
    l.declare_as(write_verb(&verb, "vault", "x", "'x'"), "a verb")
        .await?;
    let mut store = store;
    for (types, sides) in [
        (["sys.host_note", "sys.audit"], ["sys.audit", "sys_audit"]),
        (["sys.host_note", "sys.memo"], ["sys.memo", verb.as_str()]),
        (["sys.a.b", "sys.a_b"], ["sys.a.b", "sys.a_b"]),
    ] {
        let before = store.head().await.must("reading the head")?;
        let vocabulary = backing::vocabulary(types.map(plain).to_vec(), &[]);
        let answer = reopen(store.clone(), with(Some(vocabulary))).await.err();
        let told = format!("{answer:?}");
        let named = sides
            .iter()
            .all(|side| told.contains(&format!("\"{side}\"")));
        ensure!(
            answer
                .as_ref()
                .is_some_and(|e| invalid_like(e, &json!({"code": "tool_names"})))
                && named,
            "a vocabulary of {types:?} is refused at the writer's open as `tool_names`, naming \
             {sides:?}; it answered {told}"
        );
        store = reopen(store.clone(), with(None))
            .await
            .map_err(|e| reopened("left out", e))?;
        let after = store.head().await.must("reading the head")?;
        let mut held = Vec::new();
        for ty in types {
            held.push(holds(store.as_ref(), ty).await);
        }
        ensure!(
            after == before.next() && held == [false, false],
            "a refused open appends nothing and declares no type of its vocabulary: the head \
             was {before} and is {after} after the next open, which takes the lease, and of \
             {types:?} the lake holds {held:?}"
        );
    }
    // The lake has no problem among its names: it takes a declaration,
    // naming nothing, and opens once the host withholds the type.
    let (l, twin) = (Lake::of(store.as_ref()), tool_base("sys.audit"));
    let grants = json!({"default": "read", "schema": true, "restricted": true, "types": {twin: {"default": "none"}}});
    let kept = super::only::holder(store.as_ref(), "author", grants);
    let free = [
        declare(l.cat.as_ref(), &l.own, plain("crate")).await.err(),
        declare(l.cat.as_ref(), &kept, plain("box")).await.err(),
    ];
    let made = tools(&l.describe().await?);
    ensure!(
        free == [None, None] && made.is_ok(),
        "after the refused opens a plain type is declared by the owner and by one kept from \
         `sys_audit` ({free:?}), and the lake's tools are generated ({:?})",
        made.as_ref().err()
    );
    let withheld = backing::vocabulary(
        ["sys.host_note", "sys.audit"].map(plain).to_vec(),
        &["sys.audit"],
    );
    let store = reopen(store, with(Some(withheld)))
        .await
        .map_err(|e| reopened("that withholds `sys.audit`", e))?;
    ensure!(
        holds(store.as_ref(), "sys.host_note").await && !holds(store.as_ref(), "sys.audit").await,
        "opened with `sys.audit` withheld, the lake holds `sys.host_note` and not `sys.audit`"
    );
    Ok(())
}

check!(
    HOST_EXTERNAL_VERB = a_host_external_verb_on_its_own_system_type_is_admitted,
    "003 and seams, SystemVocabulary, extended (lakelands#966): on a type the host's vocabulary declares, a verb whose effect is `external` and which sets nothing is admitted alike by `declare`, `apply` and `propose`, of scope record and of scope type; at risk low its call is run by its executor and answers its output, at risk high it is proposed and its accept runs it; the same verb with `effect: write` is refused as reserved by the three doors, and so is an external verb on `sys.setting` and on `sys.aging_rule`; one named as a tool of its type is refused as `tool_names`; the head stays unmoved",
    reopens
);

async fn a_host_external_verb_on_its_own_system_type_is_admitted(
    store: Store,
    reopen: Reopen,
) -> Held {
    use lakelands_api::write::{Declaration, Outcome, ProposedWrite};
    use lakelands_api::{Refusal, VerbName};
    const ON: &str = "sys.host_job";
    let job = || type_decl(ON, vec![field("text", StorageKind::Text)]);
    let seams = Seams {
        backings: backing::backings(),
        executors: backing::executors(),
        vocabulary: Some(backing::vocabulary(vec![job()], &[])),
        ..Seams::default()
    };
    let store = reopen(store, seams)
        .await
        .map_err(|e| reopened("with `sys.host_job`", e))?;
    let l = Lake::of(store.as_ref());
    let Lake { cat, own } = &l;
    let verb = |name: &str, on: &str, extra: serde_json::Value| {
        let mut v = json!({"declare": "verb", "name": name, "on": on, "risk": "low",
                           "effect": "external", "executor": backing::EXECUTOR});
        for (k, x) in extra.as_object().into_iter().flatten() {
            v[k] = x.clone();
        }
        if v["effect"] == "write" {
            v.as_object_mut().map(|v| v.remove("executor"));
        }
        serde_json::from_value::<Declaration>(v).expect("a verb reads")
    };
    // Each door answers alike; `propose` answers a proposal where `declare`
    // and `apply` apply.
    let doors = |d: Declaration| {
        let (cat, own) = (cat.clone(), own.clone());
        async move {
            let declarations = vec![d.clone()];
            let proposed = cat.propose(
                &own,
                ProposedWrite::Declare {
                    declarations,
                    plan: None,
                },
                "w".into(),
            );
            let proposed = proposed
                .await
                .map(|o| matches!(o, Outcome::Proposed { .. }));
            let applied = cat.apply(&own, vec![d.clone()]).await.map(drop);
            let declared = cat.declare(&own, d).await.map(drop);
            (declared, applied, proposed)
        }
    };
    let mut red = Vec::new();
    for d in [
        verb("deploy", ON, json!({})),
        verb("archive", ON, json!({"risk": "high"})),
        verb("tally", ON, json!({"scope": "type"})),
    ] {
        let name = d.place();
        match doors(d).await {
            (Ok(()), Ok(()), Ok(true)) => {}
            other => red.push(format!(
                "{name:?} must be admitted by the three doors: {other:?}"
            )),
        }
    }
    let reserved = |a: &lakelands_api::Result<()>| {
        matches!(crate::fixture::reason(a), Some(Refusal::Reserved))
    };
    let before = store.head().await.must("reading the head")?;
    for d in [
        verb(
            "stamp",
            ON,
            json!({"effect": "write", "set": [{"field": "text", "value": "'x'"}]}),
        ),
        verb("tune", "sys.setting", json!({})),
        verb("expire", "sys.aging_rule", json!({})),
    ] {
        let name = d.place();
        let (declared, applied, proposed) = doors(d).await;
        let proposed = proposed.map(drop);
        if !(reserved(&declared) && reserved(&applied) && reserved(&proposed)) {
            red.push(format!(
                "{name:?} must be refused as reserved by the three doors: {declared:?}, \
                 {applied:?}, {proposed:?}"
            ));
        }
    }
    // Its name is judged as any verb's: one named as a tool of its type is
    // refused as `tool_names`.
    let made = lakelands_api::tools::tools(&l.describe().await?).unwrap_or_default();
    let base = lakelands_api::tools::tool_base(ON);
    let taken = made
        .iter()
        .map(|t| t.name.as_str())
        .find(|n| n.starts_with(&base));
    let clash = cat
        .declare(own, verb(taken.unwrap_or_default(), ON, json!({})))
        .await;
    if !invalid_like(&clash, &json!({"code": "tool_names"})) {
        red.push(format!(
            "a verb named as {taken:?}, a tool of `{ON}`: {clash:?}"
        ));
    }
    crate::fixture::head_unmoved(store.as_ref(), before, "a reserved verb").await?;
    ensure!(red.is_empty(), "{}", red.join("; "));
    // Called: at risk low the executor runs and the output is answered; at
    // risk high the call is proposed and its accept runs it.
    l.upsert(ON, "job-966", json!({"text": "t"})).await?;
    let key = lakelands_api::RecordKey::from("job-966");
    let call = |verb: &'static str, key: Option<lakelands_api::RecordKey>| {
        let (cat, own) = (cat.clone(), own.clone());
        async move {
            let (verb, opts) = (VerbName::from(verb), Default::default());
            cat.call(&own, &verb, key.as_ref(), Default::default(), opts)
                .await
        }
    };
    let low = call("deploy", Some(key.clone()))
        .await
        .must("calling `deploy`")?;
    let tally = call("tally", None)
        .await
        .must("calling `tally` on its type")?;
    let high = call("archive", Some(key.clone()))
        .await
        .must("calling `archive`")?;
    let Outcome::Proposed { proposal, .. } = &high else {
        fail!("`archive` is high: it is proposed; it answered {high:?}");
    };
    let ran = backing::executed("job-966");
    let accepted = cat
        .accept(own, proposal)
        .await
        .must("accepting `archive`")?;
    let output = |o: &Outcome| {
        matches!(
            o,
            Outcome::Applied {
                output: Some(_),
                ..
            }
        )
    };
    ensure!(
        output(&low)
            && output(&tally)
            && ran == 1
            && backing::executed("job-966") == 2
            && backing::executed("tally") == 1
            && output(&accepted),
        "an external verb on `{ON}` runs its executor and answers its output: `deploy` \
         {low:?}, `tally` {tally:?}; `archive` ran {ran} time(s) before its accept and \
         answered {accepted:?} after it"
    );
    Ok(())
}

async fn a_vocabulary_marks_the_settings_type_and_describe_hands_the_mark_back(
    store: Store,
    reopen: Reopen,
) -> Held {
    use lakelands_api::seam::SETTING_TYPE;
    let mark =
        |key: &str| backing::marking(SETTING_TYPE, [(key.into(), json!("restricted"))].into());
    let marks = |store: Store| async move {
        let told = Lake::of(store.as_ref()).describe_type(SETTING_TYPE).await;
        (store, told.map(|t| (t.annotations, t.lifecycle.version)))
    };
    Lake::of(store.as_ref())
        .upsert(SETTING_TYPE, "acme.limit", json!({"value": 3}))
        .await?;
    let (store, before) = marks(store).await;
    let (_, held) = before?;
    let store = reopen(store, with(mark("acme.access")))
        .await
        .map_err(|e| reopened("marking `sys.setting`", e))?;
    let store = reopen(store, with(mark("acme.access")))
        .await
        .map_err(|e| reopened("marking `sys.setting` again", e))?;
    let head = store.head().await.must("reading the head")?;
    let (store, told) = marks(store).await;
    let (annotations, version) = told?;
    ensure!(
        annotations.get("acme.access") == Some(&json!("restricted")) && version == held + 1,
        "a host vocabulary marks `{SETTING_TYPE}` with `acme.access`; after two writer's opens \
         `describe_type` hands back {annotations:?} at version {version}, not the mark at version \
         {}",
        held + 1
    );
    let kept = Lake::of(store.as_ref())
        .read(SETTING_TYPE, "acme.limit")
        .await?;
    ensure!(
        kept.fields.get("value") == Some(&json!(3)),
        "the setting `acme.limit` was written before the mark; it reads {kept:?}"
    );
    let store = reopen(store, with(mark("acme.access")))
        .await
        .map_err(|e| reopened("marking `sys.setting` once more", e))?;
    let again = store.head().await.must("reading the head")?;
    ensure!(
        again == head.next(),
        "a lake that holds `{SETTING_TYPE}` as the vocabulary marks it is not declared again: \
         the head was {head}, and after the next writer's open, which takes the lease (one \
         event), it is {again}"
    );
    let wrong = reopen(store.clone(), with(mark("access"))).await.err();
    ensure!(
        matches!(
            wrong.as_ref().and_then(invalid_case),
            Some(Case::AnnotationKeyForm)
        ),
        "a writer's open whose vocabulary marks `{SETTING_TYPE}` with a key no door takes, \
         `access`, is refused as a door refuses it, `annotation_key_form`; it answered {wrong:?}"
    );
    let store = reopen(store, with(backing::vocabulary(Vec::new(), &[])))
        .await
        .map_err(|e| reopened("that marks nothing", e))?;
    let (_, told) = marks(store).await;
    let (annotations, _) = told?;
    ensure!(
        annotations.is_empty(),
        "a writer's open whose vocabulary no longer marks `{SETTING_TYPE}` takes the mark off; \
         `describe_type` hands back {annotations:?}"
    );
    Ok(())
}

async fn a_vocabulary_marks_a_field_of_the_settings_type_and_describe_hands_it_back(
    store: Store,
    reopen: Reopen,
) -> Held {
    use lakelands_api::seam::SETTING_TYPE;
    let mark = |key: &str| {
        let marks = [(key.into(), json!("on_prem_only"))].into();
        backing::field_marking(SETTING_TYPE, "value", marks)
    };
    let fields = |store: Store| async move {
        let told = Lake::of(store.as_ref()).describe_type(SETTING_TYPE).await;
        let told = told.map(|t| {
            let marks: Vec<_> = t
                .fields
                .into_iter()
                .filter(|f| !f.annotations.is_empty())
                .map(|f| (f.name.to_string(), f.annotations))
                .collect();
            (marks, t.lifecycle.version)
        });
        (store, told)
    };
    Lake::of(store.as_ref())
        .upsert(SETTING_TYPE, "acme.limit", json!({"value": 3}))
        .await?;
    let (store, before) = fields(store).await;
    let (_, held) = before?;
    let store = reopen(store, with(mark("acme.llm_scope")))
        .await
        .map_err(|e| reopened("marking `sys.setting`.`value`", e))?;
    let head = store.head().await.must("reading the head")?;
    let (store, told) = fields(store).await;
    let (marks, version) = told?;
    let expected = vec![(
        "value".to_owned(),
        [("acme.llm_scope".into(), json!("on_prem_only"))].into(),
    )];
    ensure!(
        marks == expected && version == held + 1,
        "a host vocabulary marks `{SETTING_TYPE}`.`value` with `acme.llm_scope`; after the \
         writer's open `describe_type` hands back the marked fields {marks:?} at version \
         {version}, not {expected:?} at version {}",
        held + 1
    );
    let kept = Lake::of(store.as_ref())
        .read(SETTING_TYPE, "acme.limit")
        .await?;
    ensure!(
        kept.fields.get("value") == Some(&json!(3)),
        "the setting `acme.limit` was written before the field mark; it reads {kept:?}"
    );
    let store = reopen(store, with(mark("acme.llm_scope")))
        .await
        .map_err(|e| reopened("marking `sys.setting`.`value` again", e))?;
    let again = store.head().await.must("reading the head")?;
    ensure!(
        again == head.next(),
        "a lake that holds `{SETTING_TYPE}` with the field marked as the vocabulary marks it is \
         not declared again: the head was {head}, and after the next writer's open, which takes \
         the lease (one event), it is {again}"
    );
    let wrong = reopen(store.clone(), with(mark("bad key"))).await.err();
    ensure!(
        matches!(
            wrong.as_ref().and_then(invalid_case),
            Some(Case::AnnotationKeyForm)
        ),
        "a writer's open whose vocabulary marks `{SETTING_TYPE}`.`value` with a key no door \
         takes, `bad key`, is refused as a door refuses it, `annotation_key_form`; it answered \
         {wrong:?}"
    );
    let store = reopen(store, with(backing::vocabulary(Vec::new(), &[])))
        .await
        .map_err(|e| reopened("that marks nothing", e))?;
    let (_, told) = fields(store).await;
    let (marks, _) = told?;
    ensure!(
        marks.is_empty(),
        "a writer's open whose vocabulary no longer marks `{SETTING_TYPE}`.`value` takes the \
         mark off; `describe_type` hands back the marked fields {marks:?}"
    );
    Ok(())
}

async fn a_vocabulary_marking_a_field_the_settings_type_lacks_is_refused_at_open(
    store: Store,
    reopen: Reopen,
) -> Held {
    use lakelands_api::seam::SETTING_TYPE;
    let told = |store: Store| async move {
        let t = Lake::of(store.as_ref()).describe_type(SETTING_TYPE).await;
        (store, t)
    };
    Lake::of(store.as_ref())
        .upsert(SETTING_TYPE, "acme.limit", json!({"value": 3}))
        .await?;
    let head = store.head().await.must("reading the head")?;
    let (store, before) = told(store).await;
    let before = before?;
    let marks = [("acme.unit".into(), json!("ms"))].into();
    let wrong = reopen(
        store.clone(),
        with(backing::field_marking(SETTING_TYPE, "unit", marks)),
    )
    .await
    .err();
    ensure!(
        matches!(
            wrong.as_ref().and_then(invalid_case),
            Some(Case::UnknownField { ty, field })
                if ty.as_str() == SETTING_TYPE && field.as_str() == "unit"
        ),
        "a writer's open whose vocabulary marks `{SETTING_TYPE}`.`unit`, a field the type does \
         not declare, is refused as invalid, `unknown_field`, naming the type and the field; it \
         answered {wrong:?}"
    );
    let store = reopen(store, with(backing::vocabulary(Vec::new(), &[])))
        .await
        .map_err(|e| reopened("that marks nothing", e))?;
    let after = store.head().await.must("reading the head")?;
    ensure!(
        after == head.next(),
        "a refused writer's open appends nothing: the head was {head}, and after the next \
         writer's open, which takes the lease (one event), it is {after}"
    );
    let (_, now) = told(store).await;
    let now = now?;
    ensure!(
        now == before,
        "a refused writer's open leaves `{SETTING_TYPE}` as the lake held it: `describe_type` \
         handed back {before:?} and now {now:?}"
    );
    Ok(())
}

async fn a_writer_lays_the_settings_types_marks_again_without_a_reopen(
    store: Store,
    reopen: Reopen,
) -> Held {
    use lakelands_api::seam::SETTING_TYPE;
    let mark = |key: &str, field: &str, to: &str| {
        let marks = [(key.into(), json!(to))].into();
        backing::field_marking(SETTING_TYPE, field, marks)
    };
    let marked = |t: lakelands_api::describe::TypeDescription| {
        let version = t.lifecycle.version;
        let marks: Vec<_> = (t.fields.into_iter())
            .filter(|f| !f.annotations.is_empty())
            .map(|f| (f.name.to_string(), f.annotations))
            .collect();
        (marks, version)
    };
    let field = |to: &str| {
        let marks = [("acme.llm_scope".into(), json!(to))].into();
        vec![("value".to_owned(), marks)]
    };
    let store = reopen(store, with(mark("acme.llm_scope", "value", "on_prem_only")))
        .await
        .map_err(|e| reopened("marking `sys.setting`.`value` on premises only", e))?;
    let l = Lake::of(store.as_ref());
    l.upsert(SETTING_TYPE, "acme.limit", json!({"value": 3}))
        .await?;
    let (a, held) = marked(l.describe_type(SETTING_TYPE).await?);
    let then = store.head().await.must("reading the head")?;
    let laid_again = store
        .lay_own_marks_again(mark("acme.llm_scope", "value", "cloud"))
        .await
        .must("laying the cloud mark on `sys.setting`.`value` again")?;
    let now = store.head().await.must("reading the head")?;
    ensure!(
        a == field("on_prem_only") && laid_again == Some(now) && now > then,
        "an open writer lays a changed mark at a position past the head {then}: it answered \
         {laid_again:?}, the head is {now}, and the open had laid {a:?}"
    );
    let (b, version) = marked(l.describe_type(SETTING_TYPE).await?);
    ensure!(
        b == field("cloud") && version == held + 1,
        "after the writer lays `acme.llm_scope: cloud` on `{SETTING_TYPE}`.`value` with no \
         reopen, `describe_type` hands back {b:?} at version {version}, not the cloud mark at \
         version {}",
        held + 1
    );
    let ty = TypeName::from(SETTING_TYPE);
    let before = l.cat.describe_type(&l.own, &ty, read_at(Some(then)));
    let (before, _) = marked(
        before
            .await
            .must("describing `sys.setting` as of before")?
            .data,
    );
    ensure!(
        before == a,
        "`describe_type` as of {then}, before the writer laid the cloud mark, hands back the \
         mark the open laid, {a:?}; it handed back {before:?}"
    );
    let same = store
        .lay_own_marks_again(mark("acme.llm_scope", "value", "cloud"))
        .await
        .must("laying the same mark again")?;
    head_unmoved(store.as_ref(), now, "laying the same mark again").await?;
    ensure!(
        same.is_none(),
        "laying the marks the lake holds appends nothing and answers no position; it answered \
         {same:?}"
    );
    let what = "marking `sys.setting`.`unit`, a field the type lacks";
    let laid_again = store
        .lay_own_marks_again(mark("acme.unit", "unit", "ms"))
        .await;
    let wrong = refused_unmoved(store.as_ref(), now, what, laid_again).await?;
    ensure!(
        matches!(
            invalid_case(&wrong),
            Some(Case::UnknownField { ty, field })
                if ty.as_str() == SETTING_TYPE && field.as_str() == "unit"
        ),
        "{what} is refused as the open refuses it, `unknown_field`; it answered {wrong:?}"
    );
    let what = "marking `sys.setting`.`value` with a key no door takes";
    let laid_again = store
        .lay_own_marks_again(mark("bad key", "value", "x"))
        .await;
    let wrong = refused_unmoved(store.as_ref(), now, what, laid_again).await?;
    ensure!(
        matches!(invalid_case(&wrong), Some(Case::AnnotationKeyForm)),
        "{what} is refused as a door refuses it, `annotation_key_form`; it answered {wrong:?}"
    );
    let mut own = lakelands_api::seam::setting_type();
    own.annotations = [("acme.llm_scope".into(), json!("cloud"))].into();
    let what = "declaring `sys.setting` as its owner";
    let declared = l.cat.declare(&l.own, Declaration::Type(own)).await;
    let wrong = refused_unmoved(store.as_ref(), now, what, declared).await?;
    ensure!(
        reason(&wrong) == Some(&Refusal::Reserved),
        "{what} stays refused `reserved` beside the writer's laying again; it answered {wrong:?}"
    );
    Ok(())
}
