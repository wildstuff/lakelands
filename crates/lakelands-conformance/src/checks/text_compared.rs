//! A declaration that compares a text field with what is no text is
//! refused: since a text compares as text, the comparison never holds
//! (`docs/decisions/023-one-evaluator-decides-what-an-expression-means.md`,
//! lakelands#2335).

use std::fmt::Debug;

use lakelands_api::seam::AGING_RULE_TYPE;

use super::export::{Scratch, files, import_seams, lines_of, rehashed, rewrite};
use super::only::de;
use crate::fixture::{doors, owner};
use crate::prelude::*;
use lakelands_api::write::{Declaration, Migration};

check! { AGING = an_aging_rule_comparing_a_text_field_with_a_date_is_refused, "023 (lakelands#2335): an aging rule whose `when` compares a `text` field with a date, a number or a boolean is refused at registration, naming the field, its kind and the other side's; over a `date` field the same rule registers and moves records" }
check! { DECLARED = every_declaration_comparing_a_text_field_with_another_kind_is_refused, "023 (lakelands#2335): a type constraint, a set constraint, a value type's constraint, a verb's `requires`, precondition and set value, a derived field, a trigger's `when` and an object set's `where` that compare a `text` field, one behind a reference too, with what is no text are refused" }
check! { ACCEPTED = a_comparison_that_may_hold_is_still_declared, "023 (lakelands#2335): a text field against a text literal, a `date` field against a text literal, a `json` member against a date and `is null` are declared as before" }
check! { ELSEWHERE = a_view_a_derived_relation_and_a_function_comparing_a_text_field_are_refused, "023 (lakelands#2335): a view's `where` and measure, a merged source's `where`, a derived relation's `filter` and an expression-backed function that compare a `text` field with what is no text are refused" }
check! { MIGRATED = a_migration_adding_a_comparison_of_a_text_with_another_kind_is_refused, "023 and 027 (lakelands#2335): a migration that adds a constraint comparing a `text` field with a number, or declares a view doing so again, and a value type's migration to such a constraint are refused" }
check!(
    STORED = a_stored_comparison_of_a_text_with_a_date_still_opens_and_imports,
    "023 (lakelands#2335): a lake holding an aging rule, a type constraint and a trigger that compare a text field with a date, written before they were refused, imports, reads, ages, takes writes and migrates; each declared again as it is held is accepted, and changed but still comparing so is refused",
    given
);

fn text_compared<T: Debug>(a: lakelands_api::Result<T>, what: &str, on: &str, with: &str) -> Held {
    let fits = matches!(invalid_case(&a), Some(case @ Case::TextCompared { field, .. })
        if field == on && case.to_string().contains(with));
    ensure!(
        fits,
        "{what} must be refused as comparing `{on}` with {with}; it answered {a:?}"
    );
    Ok(())
}

fn task(name: &str, constraints: Value) -> Value {
    json!({"declare": "type", "name": name, "fields": [
        {"name": "status", "type": {"kind": "text"}},
        {"name": "due", "type": {"kind": "text"}},
        {"name": "day", "type": {"kind": "date"}},
        {"name": "meta", "type": {"kind": "json"}}],
        "constraints": constraints})
}

/// `base` with the members of `more` over its own.
fn with(mut base: Value, more: Value) -> Value {
    let members = base.as_object_mut().expect("an object");
    members.extend(more.as_object().expect("an object").clone());
    base
}

/// `declaration`, as a migration takes it.
fn bare<T: serde::de::DeserializeOwned>(mut declaration: Value) -> T {
    let members = declaration.as_object_mut().expect("an object");
    members.remove("declare");
    de(declaration)
}

/// A lake holding `task`.
async fn tasks(store: &dyn LakeStore) -> Result<Lake, Failure> {
    let l = Lake::of(store);
    l.declare_json(task("task", json!([]))).await?;
    Ok(l)
}

async fn rule(l: &Lake, when: &str) -> lakelands_api::Result<lakelands_api::write::Outcome> {
    let rule = json!({"on": "task", "field": "status", "from": "open", "to": "late", "when": when});
    try_upsert(l.cat.as_ref(), &l.own, AGING_RULE_TYPE, "late", rule).await
}

async fn an_aging_rule_comparing_a_text_field_with_a_date_is_refused(store: Store) -> Held {
    let l = tasks(store.as_ref()).await?;
    for (when, with) in [
        ("due < today()", "an instant"),
        ("today() >= due", "an instant"),
        ("due != 3", "a number"),
        ("status = 'open' and not (due = true)", "a boolean"),
        ("due in (1, 2)", "a number"),
    ] {
        text_compared(rule(&l, when).await, when, "due", with)?;
    }
    rule(&l, "day < today()").await.must("over a date")?;
    let past = json!({"status": "open", "day": "2026-01-01"});
    l.upsert("task", "t", past).await?;
    let today = Timestamp::from_date(2026, 2, 1).expect("a date of the calendar");
    store.age(today).await.must("aging")?;
    let status = l.read("task", "t").await?.fields.get("status").cloned();
    ensure!(status == Some(json!("late")), "the rule over `day` moves");
    Ok(())
}

async fn every_declaration_comparing_a_text_field_with_another_kind_is_refused(
    store: Store,
) -> Held {
    let l = tasks(store.as_ref()).await?;
    let holds = |h: &str| json!([{"name": "r", "holds": h}]);
    let verb = |more: Value| {
        let note = json!({"payload": [{"name": "note", "type": {"kind": "text"}}]});
        with(with(verb_on("task", "status", "true"), note), more)
    };
    let holder = |extra: Value| {
        let mut fields = vec![
            json!({"name": "task", "type": {"kind": "reference", "target": "task"}}),
            json!({"name": "memo", "type": {"kind": "text"}}),
        ];
        fields.extend(extra.as_array().cloned().unwrap_or_default());
        json!({"declare": "type", "name": "holder", "fields": fields})
    };
    let derived = |e: &str| {
        holder(json!([{"name": "late", "type": {"kind": "boolean"},
            "authority": "derived", "derived": e, "depends_on": ["memo"]}]))
    };
    let over = json!([{"name": "r", "over": "task", "holds": "count() > 0 and task.due < 3"}]);
    let set_rule = with(
        holder(json!([])),
        json!({"name": "ledger", "constraints": over}),
    );
    let doors = [
        ("a type constraint", task("other", holds("due < today()"))),
        ("a set constraint", set_rule),
        ("`requires`", verb(json!({"requires": "due < today()"}))),
        (
            "a set value",
            verb(json!({"set": [{"field": "status", "value": "if(due = 1, 'a', 'b')"}]})),
        ),
        (
            "a trigger",
            json!({"declare": "trigger", "name": "t", "on": "task", "when": "due < today()"}),
        ),
        (
            "an object set",
            json!({"declare": "object_set", "name": "s", "of": "task", "where": "due < 3"}),
        ),
        (
            "through a reference",
            verb_on("holder", "memo", "task.due < today()"),
        ),
    ];
    let code = json!({"declare": "value_type", "name": "code", "kind": "text",
        "constraint": "value != 1"});
    let note = json!([{"name": "p", "holds": "payload.note < today()"}]);
    let elsewhere = [
        ("a value type", "value", code),
        (
            "a precondition",
            "note",
            verb(json!({"preconditions": note})),
        ),
        ("a derived field", "memo", derived("memo < 3")),
    ];
    l.declare_json(holder(json!([]))).await?;
    let mut accepted = Vec::new();
    let doors = doors.map(|(what, decl)| (what, "due", decl));
    for (what, on, decl) in doors.into_iter().chain(elsewhere) {
        let a = l.cat.declare(&l.own, de(decl)).await;
        if let Err(e) = text_compared(a, what, on, " is not compared with ") {
            accepted.push(e.to_string());
        }
    }
    ensure!(accepted.is_empty(), "{}", accepted.join("\n"));
    Ok(())
}

async fn a_view_a_derived_relation_and_a_function_comparing_a_text_field_are_refused(
    store: Store,
) -> Held {
    let l = tasks(store.as_ref()).await?;
    let other = with(task("other", json!([])), json!({"key": ["status"]}));
    l.declare_json(other).await?;
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}});
    let count = json!([{"name": "n", "expr": "count()"}]);
    let view = |more: Value| {
        let view = json!({"source": "task", "group_by": ["status"], "measures": count});
        let view = with(view, more);
        json!({"declare": "type", "name": "by_status", "view": view, "fields": [
            text("status"), {"name": "n", "type": {"kind": "number"}}]})
    };
    let merged = json!([{"source": "other", "group_by": ["status"],
        "measures": [{"name": "m", "expr": "count()"}], "where": "due < 3"}]);
    let numbers = json!({"fields": [text("status"),
        {"name": "n", "type": {"kind": "number"}}, {"name": "m", "type": {"kind": "number"}}]});
    let merging = with(view(json!({"merge": merged})), numbers);
    let related = |name: &str, target: &str, on: &str| {
        json!({"declare": "type", "name": name, "fields": [text("status"), text("due")],
            "relations": [{"name": "same", "target": target, "derived": {
                "match": [{"from": "status", "to": "status"}], "where": on}}]})
    };
    let carried = json!({"declare": "type", "name": "tie", "fields": [], "relations": [{
        "name": "at", "target": "task", "fields": [text("memo"), {"name": "late",
            "type": {"kind": "boolean"}, "authority": "derived", "derived": "memo < 3",
            "depends_on": ["memo"]}]}]});
    l.declare_json(json!({"declare": "type", "name": "again", "fields": [text("status")]}))
        .await?;
    l.declare_json(related("via", "other", "from.status = 'x'"))
        .await?;
    let through = verb_on("via", "status", "same.due < 3");
    let function = json!({"declare": "function", "name": "low", "backing": "expr",
        "inputs": [text("due")], "expr": "due < 3"});
    let doors = [
        ("a view's `where`", view(json!({"where": "due < 3"}))),
        (
            "a view's measure",
            view(json!({"measures": [{"name": "n", "expr": "count(due < 3)"}]})),
        ),
        ("a merged source's `where`", merging),
        (
            "a filter's `from.`",
            related("stamp", "task", "from.due < 3"),
        ),
        ("a filter's `to.`", related("stamp", "task", "to.due < 3")),
        ("`to.` of a new type", related("own", "own", "to.due < 3")),
        ("`to.` added", related("again", "again", "to.due < 3")),
        ("a function", function),
        ("through a derived relation", through),
    ];
    let mut accepted = Vec::new();
    let link = ("a link's derived field", "memo", carried);
    let doors = doors.map(|(what, decl)| (what, "due", decl));
    for (what, on, decl) in doors.into_iter().chain([link]) {
        let a = l.cat.declare(&l.own, de(decl)).await;
        if let Err(e) = text_compared(a, what, on, "a number") {
            accepted.push(e.to_string());
        }
    }
    ensure!(accepted.is_empty(), "{}", accepted.join("\n"));
    Ok(())
}

async fn a_migration_adding_a_comparison_of_a_text_with_another_kind_is_refused(
    store: Store,
) -> Held {
    let l = tasks(store.as_ref()).await?;
    let number = json!({"name": "n", "type": {"kind": "number"}});
    let status = json!({"name": "status", "type": {"kind": "text"}});
    let view = |filter: Option<&str>| {
        let mut view = json!({"source": "task", "group_by": ["status"],
            "measures": [{"name": "n", "expr": "count()"}]});
        if let Some(f) = filter {
            view["where"] = json!(f);
        }
        de::<TypeDecl>(json!({"name": "by_status", "view": view,
            "fields": [status, number]}))
    };
    l.declare(view(None)).await?;
    let holds = json!([{"name": "r", "holds": "due < 3"}]);
    let constrained = Migration::to(bare(task("task", holds)));
    let a = l.cat.migrate(&l.own, constrained).await;
    text_compared(a, "a migration's constraint", "due", "a number")?;
    let again = Migration {
        views: vec![view(Some("status < 3"))],
        ..Migration::to(bare(task("task", json!([]))))
    };
    let a = l.cat.migrate(&l.own, again).await;
    text_compared(a, "a migration's view", "status", "a number")?;
    let code =
        |c: &str| json!({"declare": "value_type", "name": "code", "kind": "text", "constraint": c});
    l.declare_json(code("value != 'x'")).await?;
    let to: ValueTypeDecl = bare(code("value != 1"));
    let a = l.cat.migrate_value_type(&l.own, to.into()).await;
    text_compared(a, "a value type's migration", "value", "a number")
}

fn verb_on(on: &str, field: &str, requires: &str) -> Value {
    json!({"declare": "verb", "name": "d", "on": on, "risk": "low",
        "effect": "write", "requires": requires,
        "set": [{"field": field, "value": "'x'"}]})
}

async fn a_comparison_that_may_hold_is_still_declared(store: Store) -> Held {
    let l = tasks(store.as_ref()).await?;
    for (i, when) in [
        "due < '2026-01-01'",
        "day < '2026-01-01'",
        "meta.until < today()",
        "due is null",
    ]
    .into_iter()
    .enumerate()
    {
        rule(&l, when).await.must(when)?;
        // A constraint reads no `json` member.
        if !when.starts_with("meta.") {
            let constraint = json!([{"name": "r", "holds": when}]);
            l.declare_json(task(&format!("t{i}"), constraint)).await?;
        }
    }
    Ok(())
}

/// Every string `from` under `v`, made `to`.
fn replace(v: &mut Value, from: &str, to: &str) {
    match v {
        Value::String(s) if s == from => *s = to.to_owned(),
        Value::Array(a) => a.iter_mut().for_each(|v| replace(v, from, to)),
        Value::Object(o) => o.values_mut().for_each(|v| replace(v, from, to)),
        _ => {}
    }
}

async fn a_stored_comparison_of_a_text_with_a_date_still_opens_and_imports(
    store: Store,
    given: Given,
) -> Held {
    let (was, is) = ("due < '2026-01-01'", "due < today()");
    // A trigger reading `preceding` is one a migration of its type rechecks.
    let reading = "preceding(day, day, status) is null and ";
    let trigger = |w: &str| {
        json!({"declare": "trigger", "name": "t", "on": "task",
            "when": format!("{reading}{w}")})
    };
    // The constraint lets a record holding no `due` be written.
    let unset = "due is null or ";
    let held = |h: &str| json!([{"name": "r", "holds": format!("{unset}{h}")}]);
    let holds = |h: &str| task("task", held(h));
    let l = Lake::of(store.as_ref());
    let code = |c: &str, one_of: Value| {
        json!({"declare": "value_type", "name": "code", "kind": "text",
            "one_of": one_of, "constraint": c})
    };
    let (read, compares) = ("value != 'x'", "value != 1");
    l.declare_json(code(read, json!(["a"]))).await?;
    let others = |w: &str| {
        [
            holds(w),
            trigger(w),
            verb_on("task", "status", w),
            json!({"declare": "object_set", "name": "s", "of": "task",
                "where": w, "decided_at": "read"}),
            json!({"declare": "function", "name": "f", "backing": "expr", "expr": w,
                "inputs": [{"name": "due", "type": {"kind": "text"}}]}),
        ]
    };
    for decl in others(was) {
        l.declare_json(decl).await?;
    }
    rule(&l, was).await.must("a text against a text")?;

    // The lake as one written before the refusal holds it: the same seven
    // events comparing so, the hashes made right.
    let scratch = Scratch::new(given.scratch.clone());
    let from = scratch.dir("from");
    lakelands_core::export::write(store.as_ref(), &from)
        .await
        .must("exporting")?;
    let mut changed = 0;
    let mut prev: Option<Value> = None;
    for file in files(&from)? {
        let mut lines = lines_of(&from, &file)?;
        for line in &mut lines {
            let text = String::from_utf8_lossy(line).into_owned();
            let hit = text.contains(was) || text.contains(read);
            changed += usize::from(hit);
            let chained = prev.clone();
            *line = rehashed(line, |e| {
                if let Some(p) = chained {
                    e["prev"] = p;
                }
                for before in ["", unset, reading] {
                    replace(e, &format!("{before}{was}"), &format!("{before}{is}"));
                }
                replace(e, read, compares);
                let declaration = e["body"]["declaration"].clone();
                let kind = e["body"]["kind"] == "declared";
                if let Ok(Declaration::Type(t)) = serde_json::from_value(declaration)
                    && hit
                    && kind
                {
                    let hash = lakelands_api::shape::schema_hash(&t).expect("a schema hash");
                    e["body"]["schema_hash"] = json!(hash);
                }
            })?;
            let event: Value = serde_json::from_slice(line).doing("a line")?;
            prev = event.get("hash").cloned();
        }
        rewrite(&from, &file, &lines)?;
    }
    ensure!(changed == 7, "the seven events are found; {changed} were");
    let made = (given.import)(from, store.lake().clone(), None, import_seams())
        .await
        .doing("importing a lake holding such rules")?;
    let imported = (made.writer)(made.store, super::export::import_seams())
        .await
        .doing("opening the imported lake for writing")?;
    let l = Lake {
        cat: doors(imported.as_ref()),
        own: owner(imported.as_ref()),
    };
    l.upsert("task", "t", json!({"status": "open"})).await?;
    l.read("task", "t").await?;
    let today = Timestamp::from_date(2026, 2, 1).expect("a date of the calendar");
    imported.age(today).await.must("aging")?;

    l.declare_json(code(compares, json!(["a"]))).await?;
    let to: ValueTypeDecl = bare(code(compares, json!(["a", "b"])));
    let a = l.cat.migrate_value_type(&l.own, to.into()).await;
    a.must("a value type's constraint as it is held")?;
    for decl in others(is) {
        l.declare_json(decl).await?;
    }
    rule(&l, is).await.must("the rule as it is held")?;
    let changed = "due < today() or status = 'x'";
    text_compared(rule(&l, changed).await, "the rule", "due", "an instant")?;
    // A type's constraints change through a migration only.
    let to = Migration::to(bare(holds(changed)));
    let a = l.cat.migrate(&l.own, to).await;
    text_compared(a, "the type", "due", "an instant")?;
    let a = l.cat.declare(&l.own, de(trigger(changed))).await;
    text_compared(a, "the trigger", "due", "an instant")?;
    // The type gains a field: the constraint and the trigger stand as held.
    let mut to: TypeDecl = bare(holds(is));
    to.fields.push(field("note", StorageKind::Text));
    l.migrate(to).await?;
    Ok(())
}
