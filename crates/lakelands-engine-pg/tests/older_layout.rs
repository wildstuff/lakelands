//! A projection an older build laid out (lakelands#1151): its `routes` naming
//! kinds, types and sources in text, its states without the `procedure` a
//! computed field's metadata names (lakelands#1191), its states holding their
//! rows' type, key and position and their false flags (lakelands#1318), no
//! table `bases` (lakelands#1432), and its mark one layout back. A reader's
//! open is refused naming the layouts; the writer's open rebuilds it from the
//! log under its lease, saying why, and the next writer's open rebuilds
//! nothing. A projection layout 6 kept under a vector index (unit vectors in
//! `vectors`, a partial HNSW index per field there, the field's mark in `meta`,
//! no graph) is rebuilt with its graphs, and its pages are what they were. A
//! projection whose edges table holds no edge of an array of keys answers them
//! after the first writer's open, which rebuilds (lakelands#1551). A log an
//! older release left, its `id`, `prev` and `hash` as text, is refused by its
//! format, not by a statement that cannot read it, and so is one 0.22.0 left,
//! without the column `last` this release's has.

mod common;

use common::{Keys, seams};

use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::error::Situation;
use lakelands_api::event::{LOG_FORMAT_VERSION, OLDEST_LOG_FORMAT};
use lakelands_api::id::TypeName;
use lakelands_api::ontology::{
    Authority, FieldDecl,
    StorageKind::{Decimal, Text},
};
use lakelands_api::principal::Principal;
use lakelands_api::query::{Search, SearchMode};
use lakelands_api::read::ReadAt;
use lakelands_api::{LakeStore, Location};
use lakelands_backings::keyring::FileKeyring;
use lakelands_conformance::fixture::{
    Lake, array_walks, computed_by, learnings, reads_all, restrict, source_record, sourced,
    type_decl, vector,
};
use lakelands_core::engines::Elements;
use serde_json::json;

async fn open(location: &Location, mode: OpenMode) -> lakelands_api::Result<Arc<dyn LakeStore>> {
    lakelands_store::open(location.clone(), seams(), mode).await
}

/// Runs `statements` from outside the store, off the runtime's workers.
fn alter(url: &str, statements: &str) {
    tokio::task::block_in_place(|| {
        let mut client = postgres::Client::connect(url, postgres::NoTls).unwrap();
        client.batch_execute(statements).unwrap();
    });
}

/// The first column of the first row `statement` answers.
fn one(url: &str, statement: &str) -> i64 {
    let mut client = postgres::Client::connect(url, postgres::NoTls).unwrap();
    client.query_one(statement, &[]).unwrap().get(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_writers_open_rebuilds_a_projection_an_older_build_laid_out() {
    let Some(url) = common::url_or_skip("older layout") else {
        return;
    };
    let schema = common::fresh_schema();
    let location = common::location(&url, "older", &schema);
    let store = open(&location, OpenMode::Create).await.unwrap();
    let l = Lake::of(store.as_ref());
    let twice = json!({"declare": "function", "name": "twice", "backing": "expr",
        "inputs": [{"name": "n", "type": {"kind": "decimal"}}], "expr": "n * 2"});
    let twice = serde_json::from_value(twice).unwrap();
    l.declare_as(twice, "declaring `twice`").await.unwrap();
    let fields = vec![
        sourced("text", Text),
        sourced("n", Decimal),
        computed_by("double", Decimal, "twice", &["n"]),
    ];
    l.declare(type_decl("note", fields)).await.unwrap();
    let a = source_record("note", "a", json!({"text": "kept", "n": "2"}));
    l.ingest("crm", vec![a]).await.unwrap();
    store.close().await.unwrap();
    let layout = format!("SELECT n FROM \"{schema}\".meta WHERE k = 'layout'");
    let wanted = tokio::task::block_in_place(|| one(&url, &layout));
    let older = format!(
        "DROP TABLE \"{schema}\".routes; DROP TABLE \"{schema}\".names; \
         DROP TABLE \"{schema}\".bases; \
         CREATE TABLE \"{schema}\".routes (at BIGINT NOT NULL, kind TEXT NOT NULL, ty TEXT, \
         key TEXT, source TEXT); \
         CREATE INDEX routes_source ON \"{schema}\".routes (source, at); \
         UPDATE \"{schema}\".meta SET n = {} WHERE k = 'layout'",
        wanted - 1
    );
    let unnamed = format!(
        "UPDATE \"{schema}\".records SET state = (jsonb_build_object('type', ty, 'key', key, \
         'position', since, 'retired', false, 'restricted', false) \
         || replace(state, '\"procedure\":\"twice\",', '')::jsonb)::text"
    );
    tokio::task::block_in_place(|| {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        let n = client.execute(&unnamed, &[]).unwrap();
        assert!(n > 0, "a state names `twice` as its procedure");
        client.batch_execute(&older).unwrap();
    });
    let refused = open(&location, OpenMode::Read).await.err().unwrap();
    assert!(
        matches!(refused.situation(), Some(Situation::ProjectionLayout { found, .. }) if *found == Some(wanted as u64 - 1)),
        "a reader's open of the older layout is refused: {refused:?}"
    );
    let store = open(&location, OpenMode::Write).await.unwrap();
    let why = store.rebuilt_at_open();
    assert!(
        why.as_ref()
            .is_some_and(|w| w.contains(&format!("layout {}", wanted - 1))),
        "the writer's open says why it rebuilt: {why:?}"
    );
    let note = Lake::of(store.as_ref()).read("note", "a").await.unwrap();
    assert_eq!(note.fields["text"], "kept");
    let procedure = note.meta["double"].procedure.as_deref();
    assert_eq!(procedure, Some("twice"), "the rebuild names the function");
    let sourced = format!(
        "SELECT count(*) FROM \"{schema}\".routes r JOIN \"{schema}\".names n ON n.id = r.source \
         WHERE n.name = 'crm' AND pg_typeof(r.kind) = 'integer'::regtype"
    );
    let (sourced, now) = tokio::task::block_in_place(|| (one(&url, &sourced), one(&url, &layout)));
    assert!(
        sourced > 0 && now == wanted,
        "the rebuild indexed crm's events at layout {wanted}"
    );
    let held = format!(
        "SELECT count(*) FROM \"{schema}\".records WHERE state::jsonb ?| \
         array['type', 'key', 'position'] OR state::jsonb @> '{{\"retired\": false}}' \
         OR state::jsonb @> '{{\"restricted\": false}}'"
    );
    let held = tokio::task::block_in_place(|| one(&url, &held));
    assert_eq!(
        held, 0,
        "no state holds what its row holds, or a false flag"
    );
    let tables = format!(
        "SELECT count(*) FROM pg_tables WHERE schemaname = '{schema}' AND tablename = 'bases'"
    );
    let bases = tokio::task::block_in_place(|| one(&url, &tables));
    assert_eq!(bases, 1, "the rebuild lays out `bases`");
    store.close().await.unwrap();
    let store = open(&location, OpenMode::Write).await.unwrap();
    assert_eq!(
        store.rebuilt_at_open(),
        None,
        "the next writer's open rebuilds nothing"
    );
    store.close().await.unwrap();
    common::drop_schema(&url, &schema);
}

/// A projection without `outputs.data`, under a lake holding an erasable
/// value: the writer's open and a rebuild prove its key over the tables they
/// build, not the older (lakelands#2324). A column lost later reads as damage.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_layout_with_an_erasable_value_is_rebuilt() {
    let Some(url) = common::url_or_skip("older layout, sealed") else {
        return;
    };
    let schema = common::fresh_schema();
    let location = common::location(&url, "older", &schema);
    let mut seams = seams();
    seams.keys = Some(Arc::new(Keys::default()));
    let opened = |mode| lakelands_store::open(location.clone(), seams.clone(), mode);
    let store = opened(OpenMode::Create).await.unwrap();
    let l = Lake::of(store.as_ref());
    let title = FieldDecl {
        erasable: true,
        ..sourced("title", Text)
    };
    l.declare(type_decl("note", vec![title])).await.unwrap();
    let a = source_record("note", "a", json!({"title": "kept"}));
    l.ingest("crm", vec![a]).await.unwrap();
    store.close().await.unwrap();
    drop((l, store));
    let back = format!(
        "ALTER TABLE \"{schema}\".outputs DROP COLUMN data; \
         UPDATE \"{schema}\".meta SET n = n - 1 WHERE k = 'layout'"
    );
    alter(&url, &back);
    let store = opened(OpenMode::Write).await.unwrap();
    store.rebuild().await.unwrap();
    let note = Lake::of(store.as_ref()).read("note", "a").await.unwrap();
    assert_eq!(note.fields["title"], "kept");
    let lose = format!("ALTER TABLE \"{schema}\".records DROP COLUMN state");
    alter(&url, &lose);
    let lost = Lake::of(store.as_ref()).read("note", "a").await;
    let lost = lost.unwrap_err().to_string();
    assert!(lost.contains("tables of another layout"), "{lost}");
    store.close().await.unwrap();
    common::drop_schema(&url, &schema);
}

/// A format-30 lake of layout 14 (SQLite's 12) holding an erasable value,
/// as 0.41.0 left it (`fixtures/sealed-30`: its schema dumped as SQL and
/// its file keyring), is carried up by the writer's open with its value in
/// clear (lakelands#2331).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_format_30_lake_with_an_erasable_value_is_carried_up() {
    let Some(url) = common::url_or_skip("format 30, sealed") else {
        return;
    };
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sealed-30");
    let schema = common::fresh_schema();
    let dump = std::fs::read_to_string(from.join("lake.sql")).unwrap();
    alter(&url, &dump.replace("sealed30", &schema));
    // The keyring is opened on a copy, which its reads may write beside.
    let keys = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(&schema);
    std::fs::create_dir_all(&keys).unwrap();
    std::fs::copy(from.join("older.keys.db"), keys.join("older.keys.db")).unwrap();
    let layout = format!("SELECT n FROM \"{schema}\".meta WHERE k = 'layout'");
    let written = |format: u32| {
        let events = format!(
            "SELECT count(*) FROM \"{schema}\".log \
             WHERE strpos(convert_from(bytes, 'UTF8'), '\"v\":{format}') > 0"
        );
        tokio::task::block_in_place(|| one(&url, &events))
    };
    let was = tokio::task::block_in_place(|| one(&url, &layout));
    assert!(was == 14 && written(30) > 0 && written(LOG_FORMAT_VERSION) == 0);
    let mut seams = seams();
    seams.keys = Some(Arc::new(FileKeyring::new(&keys)));
    let location = common::location(&url, "older", &schema);
    let store = lakelands_store::open(location, seams, OpenMode::Write)
        .await
        .unwrap();
    let why = store.rebuilt_at_open();
    assert!(
        why.as_ref().is_some_and(|w| w.contains("layout 14")),
        "{why:?}"
    );
    let note = Lake::of(store.as_ref()).read("note", "a").await.unwrap();
    assert_eq!(note.fields["title"], "kept");
    store.verify(None, None).await.unwrap();
    let now = tokio::task::block_in_place(|| one(&url, &layout));
    assert!(now > was && written(LOG_FORMAT_VERSION) > 0);
    store.close().await.unwrap();
    common::drop_schema(&url, &schema);
    let _ = std::fs::remove_dir_all(&keys);
}

/// The tables of a lake 0.19.0 made, which opens no schema holding others.
/// The log taken back to 0.20.0's: its formats in `v`, text columns,
/// `applied`, no `ids`.
fn as_text(s: &str) -> String {
    format!(
        "DROP TABLE {s}.ids; \
         ALTER TABLE {s}.log ALTER COLUMN prev TYPE text USING encode(prev, 'hex'), \
         ALTER COLUMN hash TYPE text USING encode(hash, 'hex'); \
         CREATE TABLE {s}.applied (id TEXT PRIMARY KEY, at BIGINT NOT NULL); \
         UPDATE {s}.log SET bytes = convert_to(replace(replace(convert_from(bytes, 'UTF8'), \
         '\"v\":{now}', '\"v\":20'), '\"format\":{now}', '\"format\":20'), 'UTF8')",
        now = LOG_FORMAT_VERSION,
    )
}

/// A lake made holds the `ids` table whose key answers an applied id. A lake as
/// 0.20.0 left it, on text columns and without that table, is refused in every
/// mode by its format, where its ends are read: no statement fails on the
/// columns' type, and nothing of the schema changes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_log_on_text_columns_is_refused_by_its_format() {
    let Some(url) = common::url_or_skip("log of 0.20.0") else {
        return;
    };
    let schema = common::fresh_schema();
    let s = format!("\"{schema}\"");
    let location = common::location(&url, "older", &schema);
    let store = open(&location, OpenMode::Create).await.unwrap();
    store.close().await.unwrap();
    drop(store);
    let indexed = format!(
        "SELECT count(*) FROM pg_indexes WHERE schemaname = '{schema}' AND indexname = 'ids_pkey'"
    );
    let indexed = tokio::task::block_in_place(|| one(&url, &indexed));
    assert_eq!(
        indexed, 1,
        "a lake made answers an applied id from the key of `ids`"
    );
    alter(&url, &as_text(&s));
    for mode in [OpenMode::Read, OpenMode::Write, OpenMode::Rebuild] {
        let refused = open(&location, mode).await.err().unwrap();
        assert!(
            matches!(
                refused.situation(),
                Some(Situation::LogFormat { found: 20, .. })
            ),
            "{mode:?}: {refused:?}"
        );
    }
    common::drop_schema(&url, &schema);
}

/// The log taken back to 0.22.0's: `segment`, `fence` and `id` on each
/// row, no `last`, `kept`, `running` or `ids`, `frames` beside it, its
/// lines in a format before the oldest this release reads.
fn as_22(s: &str) -> String {
    format!(
        "DROP TABLE {s}.ids; ALTER TABLE {s}.segments DROP COLUMN running; \
         CREATE TABLE {s}.frames (first BIGINT PRIMARY KEY, events INT, bytes BYTEA); \
         ALTER TABLE {s}.log DROP COLUMN last, DROP COLUMN kept, \
         ADD COLUMN segment BIGINT NOT NULL DEFAULT 0, ADD COLUMN fence BIGINT NOT NULL \
         DEFAULT 1, ADD COLUMN id BYTEA NOT NULL DEFAULT ''; \
         CREATE INDEX log_segment ON {s}.log (segment, position); \
         UPDATE {s}.log SET bytes = convert_to(replace(replace(convert_from(bytes, 'UTF8'), \
         '\"v\":{now}', '\"v\":{then}'), '\"format\":{now}', '\"format\":{then}'), 'UTF8')",
        now = LOG_FORMAT_VERSION,
        then = OLDEST_LOG_FORMAT - 1,
    )
}

/// A lake 0.22.0 left, its log without the column `last`, is refused in
/// every mode by its format, read from `position` and `bytes` alone before
/// any statement names a column only this release's log has; nothing is
/// appended to it (lakelands#1774).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_log_of_the_layout_before_is_refused_by_its_format() {
    let Some(url) = common::url_or_skip("log of 0.22.0") else {
        return;
    };
    let schema = common::fresh_schema();
    let location = common::location(&url, "older", &schema);
    let store = open(&location, OpenMode::Create).await.unwrap();
    store.close().await.unwrap();
    drop(store);
    let rows = format!("SELECT count(*) FROM \"{schema}\".log");
    alter(&url, &as_22(&format!("\"{schema}\"")));
    let before = tokio::task::block_in_place(|| one(&url, &rows));
    let then = u64::from(OLDEST_LOG_FORMAT - 1);
    for mode in [OpenMode::Read, OpenMode::Write, OpenMode::Rebuild] {
        let refused = open(&location, mode).await.err().unwrap();
        let found = match refused.situation() {
            Some(Situation::LogFormat { found, .. }) => Some(*found),
            _ => None,
        };
        assert_eq!(found, Some(then), "{mode:?}: {refused:?}");
    }
    let after = tokio::task::block_in_place(|| one(&url, &rows));
    assert_eq!(after, before, "nothing is appended to a lake refused");
    common::drop_schema(&url, &schema);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_projection_without_an_array_s_edges_answers_them_after_the_first_writers_open() {
    let Some(url) = common::url_or_skip("array edges of an older layout") else {
        return;
    };
    let schema = common::fresh_schema();
    let s = format!("\"{schema}\"");
    let location = common::location(&url, "older", &schema);
    let store = open(&location, OpenMode::Create).await.unwrap();
    let l = Lake::of(store.as_ref());
    let cited = [
        ("a", json!(null)),
        ("b", json!(null)),
        ("x", json!(["a", "b"])),
        ("y", json!("a")),
    ];
    learnings(&l, &cited).await.unwrap();
    let before = store.head().await.unwrap();
    store.close().await.unwrap();
    drop((l, store));
    // An older build read no array: its edges table holds y's edge and
    // none of x's.
    let layout = format!("SELECT n FROM {s}.meta WHERE k = 'layout'");
    let wanted = tokio::task::block_in_place(|| one(&url, &layout));
    let back = format!(
        "DELETE FROM {s}.edges WHERE src_key = 'x'; UPDATE {s}.meta SET n = {} WHERE k = 'layout'",
        wanted - 1
    );
    alter(&url, &back);
    let count = format!("SELECT count(*) FROM {s}.edges");
    let edges = tokio::task::block_in_place(|| one(&url, &count));
    assert_eq!(edges, 1, "y's edge kept");
    let refused = open(&location, OpenMode::Read).await.err().unwrap();
    assert!(
        matches!(refused.situation(), Some(Situation::ProjectionLayout { found, wanted: w, .. })
            if *found == Some(wanted as u64 - 1) && *w == wanted as u64),
        "a reader's open is refused naming both layouts: {refused:?}"
    );
    let store = open(&location, OpenMode::Write).await.unwrap();
    let why = store.rebuilt_at_open();
    assert!(
        why.as_ref()
            .is_some_and(|w| w.contains(&format!("layout {}", wanted - 1))),
        "the writer's open says why it rebuilt: {why:?}"
    );
    let head = array_walks(store.as_ref(), None).await;
    assert!(
        head[0].starts_with("x>a x>b / x a b "),
        "x's edges at the head: {head:?}"
    );
    assert!(
        head[1].starts_with("x>a y>a / a x y ") && head[2].starts_with("x>b / b x "),
        "{head:?}"
    );
    assert_eq!(
        array_walks(store.as_ref(), Some(before)).await,
        head,
        "as of before the open"
    );
    store.rebuild().await.unwrap();
    assert_eq!(
        array_walks(store.as_ref(), None).await,
        head,
        "after a rebuild"
    );
    store.close().await.unwrap();
    drop(store);
    let store = open(&location, OpenMode::Write).await.unwrap();
    assert_eq!(
        store.rebuilt_at_open(),
        None,
        "the next writer's open rebuilds nothing"
    );
    store.close().await.unwrap();
    common::drop_schema(&url, &schema);
}

/// The points of the vector lake, and their dimensions.
const POINTS: u64 = 400;
const DIMENSIONS: usize = 8;

/// The `i`th point's vector: small whole numbers, never all zeros.
fn point(i: u64) -> Vec<i64> {
    let mut z = i.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..DIMENSIONS)
        .map(|_| {
            z = (z ^ (z >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            ((z >> 40) % 17) as i64 - 8
        })
        .map(|x| if x == 0 { 1 } else { x })
        .collect()
}

/// Twelve pages of ten of `point.v` nearest `q` for `who`: each hit's
/// key and score bits, and whether every page said `index`.
async fn pages(l: &Lake, who: &Principal, q: &[f32]) -> (Vec<(String, u64)>, bool) {
    let (mut got, mut cursor, mut indexed) = (Vec::new(), None, true);
    for _ in 0..12 {
        let asked = Search {
            ty: TypeName::from("point"),
            mode: SearchMode::vector("v", q.to_vec()),
            k: 10,
            cursor,
            filter: None,
            rerank: None,
            with_meta: false,
            matches: false,
            text_as_of: false,
            at: ReadAt::default(),
        };
        let page = l.cat.search(who, asked).await.unwrap().data;
        indexed &= page.ranked_by == "index";
        got.extend(
            page.hits
                .iter()
                .map(|h| (h.record.key.0.clone(), h.score.to_bits())),
        );
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    (got, indexed)
}

/// Wait until the builder has built A and B of `point.v`, none stale.
fn settled(url: &str, schema: &str) {
    let done = format!(
        "SELECT count(*) FROM \"{schema}\".graphs \
         WHERE gen IS NOT NULL AND next IS NULL AND stale IS NULL"
    );
    let asked = std::time::Instant::now();
    while one(url, &done) != 2 {
        assert!(
            asked.elapsed() < std::time::Duration::from_secs(60),
            "A and B are built within a minute"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_writers_open_rebuilds_a_layout_6_vector_index_with_its_pages_kept() {
    let Some(url) = common::url_or_skip("older vector layout") else {
        return;
    };
    let ext = tokio::task::block_in_place(|| {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        let _ = client.batch_execute("CREATE EXTENSION IF NOT EXISTS vector");
        let found =
            "SELECT extnamespace::regnamespace::text FROM pg_extension WHERE extname = 'vector'";
        client
            .query_opt(found, &[])
            .unwrap()
            .map(|r| r.get::<_, String>(0))
    });
    let Some(ext) = ext else {
        eprintln!("older vector layout: the server has no pgvector");
        return;
    };
    let schema = common::fresh_schema();
    let location = common::location(&url, "older", &schema);
    let store = open(&location, OpenMode::Create).await.unwrap();
    let l = Lake::of(store.as_ref());
    let v = FieldDecl {
        authority: Authority::Source,
        ..vector("v", DIMENSIONS as u32)
    };
    l.declare(type_decl("point", vec![v])).await.unwrap();
    let key = |i: u64| format!("p{i:04}");
    let points = (0..POINTS).map(|i| source_record("point", &key(i), json!({"v": point(i)})));
    l.ingest("points", points.collect()).await.unwrap();
    l.set("vector_index.point", json!(["v"])).await.unwrap();
    let held: Vec<u64> = (0..POINTS).filter(|i| i % 40 == 7).collect();
    for i in &held {
        restrict(store.as_ref(), "point", key(*i), "held")
            .await
            .unwrap();
    }
    tokio::task::block_in_place(|| settled(&url, &schema));
    let reader = reads_all(store.as_ref(), "reader");
    let queries: Vec<Vec<f32>> = (0..3)
        .map(|q| point(POINTS + q).iter().map(|x| *x as f32).collect())
        .collect();
    let mut before = Vec::new();
    for q in &queries {
        for who in [&l.own, &reader] {
            before.push(pages(&l, who, q).await);
        }
    }
    store.close().await.unwrap();

    // Layout 6's shape, as its build left it: the unit vectors of the
    // field's rows in force, its partial index and mark, and no graph.
    let s = format!("\"{schema}\"");
    tokio::task::block_in_place(|| {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        let graphs = format!(
            "SELECT string_agg(format('{s}.%I', relname), ', ') FROM pg_class \
             WHERE relnamespace = '{s}'::regnamespace AND relkind = 'r' AND relname LIKE 'vgraph%'"
        );
        let graphs: String = client.query_one(&graphs, &[]).unwrap().get(0);
        client
            .batch_execute(&format!(
                "DROP TABLE {s}.graphs, {s}.graph_keys, {graphs}; \
                 ALTER TABLE {s}.vectors ADD COLUMN unit {ext}.vector"
            ))
            .unwrap();
        let rows = format!(
            "SELECT key, single, data FROM {s}.vectors \
             WHERE ty = 'point' AND field = 'v' AND until IS NULL"
        );
        let (keys, units): (Vec<String>, Vec<String>) = (client.query(&rows, &[]).unwrap())
            .iter()
            .map(|r| {
                let e = Elements::new(r.get(1), r.get(2)).ranked();
                let norm = e.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
                let unit: Vec<String> = (e.iter())
                    .map(|x| ((f64::from(*x) / norm) as f32).to_string())
                    .collect();
                (r.get(0), format!("[{}]", unit.join(",")))
            })
            .unzip();
        assert_eq!(
            keys.len() as u64,
            POINTS,
            "every point keeps its vector in force"
        );
        let fill = format!(
            "UPDATE {s}.vectors AS t SET unit = CAST(u.unit AS {ext}.vector) \
             FROM unnest($1::text[], $2::text[]) AS u (key, unit) \
             WHERE t.ty = 'point' AND t.field = 'v' AND t.key = u.key AND t.until IS NULL"
        );
        client.execute(&fill, &[&keys, &units]).unwrap();
        use sha2::{Digest as _, Sha256};
        let index = lakelands_core::canonical::hex(&Sha256::digest(b"point\0v")[..8]);
        client
            .batch_execute(&format!(
                "CREATE INDEX vindex_{index} ON {s}.vectors \
                 USING hnsw ((unit::{ext}.vector({DIMENSIONS})) {ext}.vector_l2_ops) \
                 WITH (m = 16, ef_construction = 64) \
                 WHERE ty = 'point' AND field = 'v' AND until IS NULL; \
                 INSERT INTO {s}.meta (k, n, t) \
                 SELECT 'vindex.point.v', n, '{DIMENSIONS}' FROM {s}.meta WHERE k = 'folded'; \
                 UPDATE {s}.meta SET n = 6 WHERE k = 'layout'"
            ))
            .unwrap();
    });

    let store = open(&location, OpenMode::Write).await.unwrap();
    let why = store.rebuilt_at_open();
    assert!(
        why.as_ref().is_some_and(|w| w.contains("layout 6")),
        "the writer's open rebuilds layout 6, saying so: {why:?}"
    );
    tokio::task::block_in_place(|| settled(&url, &schema));
    let left = format!(
        "SELECT (SELECT count(*) FROM pg_indexes WHERE schemaname = '{schema}' \
         AND indexname LIKE 'vindex%') + (SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = '{schema}' AND table_name = 'vectors' AND column_name = 'unit') \
         + (SELECT count(*) FROM {s}.meta WHERE k LIKE 'vindex.%')"
    );
    assert_eq!(
        tokio::task::block_in_place(|| one(&url, &left)),
        0,
        "no index, unit vector or mark of layout 6 is left"
    );
    let l = Lake::of(store.as_ref());
    let reader = reads_all(store.as_ref(), "reader");
    let mut after = Vec::new();
    for q in &queries {
        for who in [&l.own, &reader] {
            after.push(pages(&l, who, q).await);
        }
    }
    assert!(
        before
            .iter()
            .all(|(hits, indexed)| *indexed && hits.len() == 120),
        "every page says `index` and holds its ten hits"
    );
    let seen =
        |hits: &[(String, u64)]| hits.iter().any(|(k, _)| held.iter().any(|i| *k == key(*i)));
    assert!(
        seen(&before[0].0) && !before.iter().skip(1).step_by(2).any(|(h, _)| seen(h)),
        "the owner's pages hold a held point and the reader's none"
    );
    assert_eq!(
        after, before,
        "the owner's and the reader's pages are what they were"
    );
    store.close().await.unwrap();
    common::drop_schema(&url, &schema);
}
