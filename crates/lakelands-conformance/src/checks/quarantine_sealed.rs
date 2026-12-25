//! What a quarantined record's refusal says of a field its box seals
//! (`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`):
//! the refusal is kept without the value, which the row's cell answers.

use std::path::Path;

use lakelands_api::quarantine::QuarantineId;
use lakelands_api::write::IngestOpts;

use super::erasable::{plain_outside_box, with};
use super::only::holder;
use super::quarantine::{closed_as, fed, kept, of, qid, row_of};
use crate::fixture::source_record;
use crate::prelude::*;

check!(
    QUARANTINED_REFUSAL_SEALED = a_quarantined_refusal_holds_no_value_of_an_erasable_field,
    "085, extended: a record refused for the value of an erasable field, each kind of value and a constraint that reads one, is quarantined with a refusal that names the field and the rule and not the value: neither the log, an export nor a backup holds it outside its box, while the record is held, after a dismiss and after its source is forgotten; a write that quarantines nothing is answered the value, one who reads the field is listed the rule beside the cell, one who does not is listed neither; the record sent again under its delivery is a duplicate; a rebuild and an import answer the same rows",
    given
);

/// Each erasable field of `member`, a value it refuses, and the code of
/// the case it is refused for.
const REFUSED: [(&str, &str, &str); 7] = [
    ("born", "Sealed-born", "not_date"),
    ("met", "Sealed-met", "not_date_time"),
    ("owed", "Sealed-owed", "not_decimal"),
    ("state", "Sealed-state", "not_one_of"),
    ("place", "Sealed-place", "geo_unknown_type"),
    ("score", "Sealed-score", "constraint_broken"),
    ("until", "Sealed-until", "constraint_broken"),
];

async fn declare_member(l: &Lake) -> Held {
    let state = json!({"declare": "value_type", "name": "state", "kind": "text",
        "one_of": ["open", "paid"]});
    l.declare_json(state).await?;
    let field = |name: &str, ty: Value| json!({"name": name, "type": ty, "authority": "source", "erasable": true});
    let member = json!({"declare": "type", "name": "member", "key": ["id"],
        "fields": [
            {"name": "id", "type": {"kind": "text"}, "authority": "source"},
            field("born", json!({"kind": "date"})),
            field("met", json!({"kind": "date_time"})),
            field("owed", json!({"kind": "decimal"})),
            field("state", json!({"kind": "text", "value_type": "state"})),
            field("place", json!({"kind": "geo"})),
            field("score", json!({"kind": "text"})),
            field("until", json!({"kind": "text"}))],
        "constraints": [
            {"name": "scored", "holds": "score * 1d >= 0d"},
            {"name": "ended", "holds": "until + 1d > until"}]});
    l.declare_json(member).await?;
    Ok(())
}

fn member(field: &str, value: &str) -> SourceRecord {
    let written = match field {
        "place" => json!({"type": value, "coordinates": [1.5, 2.5]}),
        _ => json!(value),
    };
    source_record("member", field, json!({"id": field, field: written}))
}

/// `bytes`, then what each zlib stream in them inflates to: an append of
/// two or more events is a compressed block (`docs/log-format.md` §1.5).
fn inflated(mut bytes: Vec<u8>) -> Vec<u8> {
    let starts = |w: &[u8]| w == [0x78, 0x9c];
    let mut lines = Vec::new();
    for at in (0..bytes.len()).filter(|&at| bytes.get(at..at + 2).is_some_and(starts)) {
        // Bytes that only look like a stream's first inflate to nothing.
        let mut z = flate2::read::ZlibDecoder::new(&bytes[at..]);
        let _ = std::io::Read::read_to_end(&mut z, &mut lines);
    }
    bytes.append(&mut lines);
    bytes
}

/// The files under `dir`, at any depth, that hold a value of [`REFUSED`].
fn holding(dir: &Path, hits: &mut Vec<String>) -> Held {
    for entry in std::fs::read_dir(dir).doing("listing a directory")? {
        let path = entry.doing("listing a directory")?.path();
        if path.is_dir() {
            holding(&path, hits)?;
            continue;
        }
        let bytes = inflated(std::fs::read(&path).doing("reading a file")?);
        for (_, value, _) in REFUSED {
            if bytes.windows(value.len()).any(|w| w == value.as_bytes()) {
                hits.push(format!("{} holds {value}", path.display()));
            }
        }
    }
    Ok(())
}

/// Every place outside its box a value of [`REFUSED`] stands in: the
/// events, an export and a backup, each named after `when`.
async fn found(store: &Store, scratch: &Path, when: &str) -> Result<Vec<String>, Failure> {
    let mut hits = Vec::new();
    for e in events_after(store.as_ref(), Position(0)).await? {
        for (_, value, _) in REFUSED {
            if !plain_outside_box(&e, &[value]) {
                hits.push(format!("event {:?} holds {value}", e.position));
            }
        }
    }
    for what in ["export", "backup"] {
        let dir = scratch.join(format!("refusal-{when}-{what}"));
        let _ = std::fs::remove_dir_all(&dir);
        if what == "export" {
            let wrote = lakelands_core::export::write(store.as_ref(), &dir).await;
            wrote.must("exporting")?;
        } else {
            let feed = store.feed();
            let wrote = lakelands_core::export::backup(store.as_ref(), &*feed, &dir).await;
            wrote.must("backing up")?;
        }
        holding(&dir, &mut hits)?;
    }
    Ok(hits.into_iter().map(|h| format!("{when}: {h}")).collect())
}

/// The id of the record of `REFUSED[index]` from `source`.
fn at(source: &str, index: usize) -> QuarantineId {
    qid(source, "mon", index as u64)
}

async fn a_quarantined_refusal_holds_no_value_of_an_erasable_field(
    store: Store,
    given: Given,
) -> Held {
    let (keys, store) = reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    declare_member(&l).await?;
    let records = || REFUSED.map(|(f, v, _)| member(f, v)).to_vec();
    for source in ["crm", "web"] {
        let windows = fed(&l, &l.own, source, kept("mon"), records()).await;
        windows.must("quarantining the members")?;
    }
    let one = |i: usize| vec![member(REFUSED[i].0, REFUSED[i].1)];
    let whole = fed(&l, &l.own, "all", IngestOpts::default(), one(0)).await;
    let whole = whole.err().map(|e| e.to_string()).unwrap_or_default();
    ensure!(
        whole.contains(REFUSED[0].1),
        "a writer must be answered the value its own record is refused for; it read `{whole}`"
    );
    let fields = |born: &str| {
        json!({"default": "read", "ingest": true, "types": {"member": {"default": "read",
            "fields": {"born": born}}}})
    };
    let reads = holder(store.as_ref(), "reads", fields("read"));
    let masks = holder(store.as_ref(), "masks", fields("none"));
    for (i, (field, value, code)) in REFUSED.into_iter().enumerate() {
        let row = row_of(&l, &reads, at("crm", i)).await?;
        let row = row.ok_or_else(|| Failure::new(format!("`{field}` is not listed")))?;
        let said = serde_json::to_string(&row.refusal).doing("writing a refusal")?;
        ensure!(
            said.contains(code) && !said.contains(value) && row.cells.contains_key(field),
            "one who reads `{field}` must be listed `{code}` beside its cell, without the \
             value; the refusal reads {said}"
        );
    }
    let row = row_of(&l, &masks, at("crm", 0)).await?;
    let row = row.ok_or_else(|| Failure::new("`born` is not listed"))?;
    let said = serde_json::to_string(&row).doing("writing a row")?;
    let told = [REFUSED[0].1, REFUSED[0].2]
        .iter()
        .any(|w| said.contains(w));
    ensure!(
        !told && row.more,
        "one who does not read `born` must be listed neither its value nor its rule: {said}"
    );
    let again = fed(&l, &l.own, "crm", kept("mon"), records()).await;
    let again = again.must("sending the members again")?;
    let held: u32 = again.iter().map(|w| w.duplicates).sum();
    ensure!(
        held as usize == REFUSED.len(),
        "each member sent again under its delivery must be a duplicate; they read {again:?}"
    );
    let rows = of(&l, "crm", "member").await?;
    store.rebuild().await.must("rebuilding")?;
    ensure!(
        of(&l, "crm", "member").await? == rows,
        "a rebuild must answer the same rows"
    );
    let mut hits = found(&store, &given.scratch, "held").await?;
    let dir = given.scratch.join("refusal-held-export");
    let copy = (given.import)(dir, store.lake().clone(), None, with(&keys)).await;
    let copy = copy.doing("importing")?;
    let copied = of(&Lake::of(copy.store.as_ref()), "crm", "member").await?;
    ensure!(
        copied == rows,
        "an import must answer the same rows; it answers {copied:?}"
    );
    for i in 0..REFUSED.len() {
        let id = at("crm", i);
        let gone = l.cat.dismiss_quarantined(&l.own, &id).await;
        gone.must("dismissing a member")?;
        closed_as(&l, id).await?;
    }
    hits.extend(found(&store, &given.scratch, "dismissed").await?);
    let forgot = store.forget_source(&"web".into(), None).await;
    forgot.must("forgetting `web`")?;
    hits.extend(found(&store, &given.scratch, "forgotten").await?);
    ensure!(
        hits.is_empty(),
        "a value of an erasable field stands outside its box:\n{}",
        hits.join("\n")
    );
    Ok(())
}
