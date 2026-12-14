//! A declaration that looks a type up decides its exact-text index again
//! (`docs/decisions/057-an-exact-text-index-is-kept-where-it-is-looked-up.md`).
//!
//! The engines that keep the index decide it again, at a commit, for the
//! types a declaration concerns alone, and name those with
//! `engines::looked_up_by`; `engines::looked_up` decides what each is
//! looked up by. The two must name the same types, and no engine's own
//! test sees one drift from the other: this check declares each kind of
//! declaration that names a type, over records written before it, asks
//! the declarations `DeclaredFor` hands `looked_up` for the type what the
//! whole of them decide, and reads the type by the field the declaration
//! looks up, as a scan finds it. An engine that decides the index from
//! what `looked_up_by` names answers a read from the index it kept, so
//! a type the mirror leaves out is looked up by less than it should be.

use crate::conformance::engine::relook::decl;
use crate::conformance::prelude::*;
use crate::engines::{self, DeclaredFor};

check!(
    EACH_DECLARATION_LOOKS_ITS_TYPE_UP =
        a_declaration_that_names_a_type_looks_its_records_up_as_a_scan_finds_them,
    "057: the declarations `looked_up_by` names for a type look it up as all of them do, and of records written before it, a set over a type, a view over it, a view merging it, a derived relation to it, a trigger's series over it, a guard's `in_force` over it and a field's paired at the read, each declared after them, leave `where <field> = 'x'` on the type answering the records a scan finds, written before the declaration and after it, where the declaration looks the field up"
);

/// A type `ty` keyed by the writer, of the text field `a`.
fn typed(ty: &str, field_a: &str) -> Value {
    json!({"declare": "type", "name": ty, "fields": [{"name": field_a, "type": {"kind": "text"}}]})
}

/// What one kind of declaration is: the types it needs first, the type it
/// looks up and the field, and the declarations that look it up.
struct Kind {
    what: &'static str,
    ty: &'static str,
    field: &'static str,
    before: Vec<Value>,
    declares: Vec<Value>,
}

fn kinds() -> Vec<Kind> {
    let view = |name: &str, source: &str, merge: Value| {
        json!({"declare": "type", "name": name, "key": ["a"],
               "fields": [{"name": "a", "type": {"kind": "text"}}],
               "view": {"source": source, "where": "a = 'x'", "group_by": ["a"],
                        "measures": [], "merge": merge}})
    };
    let at = json!({"name": "at", "type": {"kind": "date_time"}});
    let field = |n: &str, k: &str| json!({"name": n, "type": {"kind": k}});
    let bound = json!({"declare": "type", "name": "box", "key": ["no"],
        "fields": [field("no", "text"), field("symbol", "text"), field("from", "date_time"),
                   field("hi", "number")]});
    let tick = |constraints: Value| {
        json!({"declare": "type", "name": "tick", "key": ["no"], "constraints": constraints,
               "fields": [field("no", "text"), field("symbol", "text"), at.clone(),
                          field("price", "number")]})
    };
    let paired = "in_force(box.hi, box.from <= at, box.symbol = symbol)";
    let mut paired_tick = tick(json!([]));
    paired_tick["fields"]
        .as_array_mut()
        .expect("fields")
        .push(json!({
        "name": "ceil", "type": {"kind": "number"}, "authority": "derived",
        "derived": paired, "computed_at": "read"}));
    vec![
        Kind {
            what: "a set",
            ty: "ts",
            field: "a",
            before: vec![typed("ts", "a")],
            declares: vec![
                json!({"declare": "object_set", "name": "marked", "of": "ts",
                                  "where": "a = 'x'"}),
            ],
        },
        Kind {
            what: "a view's source",
            ty: "tv",
            field: "a",
            before: vec![typed("tv", "a")],
            declares: vec![view("seen", "tv", json!([]))],
        },
        Kind {
            what: "a view's merged source",
            ty: "tm",
            field: "a",
            before: vec![typed("tm", "a"), typed("base", "a")],
            declares: vec![view(
                "joined",
                "base",
                json!([{"source": "tm", "where": "a = 'x'", "group_by": ["a"], "measures": []}]),
            )],
        },
        Kind {
            what: "a derived relation's target",
            ty: "tr",
            field: "a",
            before: vec![typed("tr", "a")],
            declares: vec![json!({"declare": "type", "name": "pr",
                "fields": [{"name": "k", "type": {"kind": "text"}}],
                "relations": [{"name": "hits", "target": "tr", "cardinality": "many_to_many",
                               "derived": {"match": [{"from": "k", "to": "a"}]}}]})],
        },
        Kind {
            what: "a trigger's series",
            ty: "rd",
            field: "meter",
            before: vec![json!({"declare": "type", "name": "rd",
                "fields": [field("meter", "text"), at.clone()]})],
            declares: vec![json!({"declare": "trigger", "name": "first", "on": "rd",
                                  "when": "preceding(at, at, meter) is null"})],
        },
        Kind {
            what: "a guard's in_force",
            ty: "box",
            field: "symbol",
            before: vec![bound.clone(), tick(json!([]))],
            declares: vec![json!({"declare": "trigger", "name": "above", "on": "tick",
                                  "when": format!("price > {paired}")})],
        },
        Kind {
            what: "a field paired at the read",
            ty: "box",
            field: "symbol",
            before: vec![bound, tick(json!([]))],
            declares: vec![paired_tick],
        },
    ]
}

async fn a_declaration_that_names_a_type_looks_its_records_up_as_a_scan_finds_them(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    let mut red = Vec::new();
    for k in kinds() {
        let mut heads: Vec<Declaration> = Vec::new();
        for d in k.before {
            heads.push(decl(d.clone()));
            l.declare_json(d).await?;
        }
        let record = |x: &str| match k.ty {
            "rd" => json!({"meter": x, "at": "2026-01-01T00:00:00Z"}),
            "box" => json!({"symbol": x, "from": "2026-01-01T00:00:00Z", "hi": 5}),
            _ => json!({"a": x}),
        };
        let (field, ty) = (k.field, k.ty);
        let filter = format!("{field} = 'x'");
        for (key, text) in [("b1", "x"), ("b2", "y"), ("b3", "x")] {
            l.upsert(ty, key, record(text)).await?;
        }
        for d in k.declares {
            heads.push(decl(d.clone()));
            l.declare_json(d).await?;
        }
        // The pair itself: the declarations the engines read for the type
        // decide what the whole set of them decides, and the kind looks
        // its field up.
        let name = TypeName::from(ty);
        let whole = engines::looked_up(&name, &heads, None);
        let named = DeclaredFor::of(&heads);
        let read = engines::looked_up(&name, named.read(&name), None);
        if read != whole || !whole.as_ref().is_some_and(|w| w.contains(field)) {
            red.push(format!(
                "after {}, the declarations `looked_up_by` names for `{ty}` look {read:?} up, the whole look {whole:?}, and the kind looks `{field}` up",
                k.what
            ));
        }
        l.upsert(ty, "a1", record("x")).await?;
        l.upsert(ty, "a2", record("z")).await?;
        let rows = l.all_found(ty, find_where(&filter)).await?;
        let mut got: Vec<String> = rows.into_iter().map(|r| r.key.0).collect();
        got.sort();
        if got != ["a1", "b1", "b3"] {
            red.push(format!(
                "after {}, `{ty}` where {filter} answered {got:?}, not [\"a1\", \"b1\", \"b3\"]",
                k.what
            ));
        }
    }
    ensure!(red.is_empty(), "{}", red.join("; "));
    Ok(())
}
