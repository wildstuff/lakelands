//! A `series_index.<type>` setting keeps an order index within each series
//! (`docs/decisions/097-a-read-in-a-window-walks-its-window.md` §The
//! series index), with its state in `meta` and its rows under a derived
//! field, as the SQLite test walks it.

mod common;

use lakelands_api::engine::{EngineOpener, OpenMode};
use lakelands_api::id::Position;
use lakelands_api::record::Value;
use lakelands_conformance::checks::series_guard::upgraded_lake;
use lakelands_conformance::fixture::{
    build_series_pair, drop_series_pair, fold_series_setting_first, fold_series_setting_last,
    series_book, series_book_reshaped, series_field, setting_record,
};
use lakelands_engine_pg::PgOpener;
use serde_json::json;

/// Run `statement` against the lake's schema and answer its rows.
fn exec(url: &str, statement: String) -> Vec<postgres::Row> {
    let url = url.to_owned();
    std::thread::spawn(move || {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        client.query(&statement, &[]).unwrap()
    })
    .join()
    .unwrap()
}

#[test]
fn a_series_pair_is_filled_whole_kept_and_put_back_to_start() {
    let Some(url) = common::url_or_skip("the pg series-index test") else {
        return;
    };
    let schema = common::fresh_schema();
    let location = common::location(&url, "series", &schema);
    let engine = PgOpener.open(&location, OpenMode::Create).unwrap();
    let field = series_field();
    let rows = || -> i64 {
        let row = exec(
            &url,
            format!(
                "SELECT count(*) FROM \"{schema}\".sort_index \
                 WHERE ty = 'book' AND field = $q${}$q$",
                field.as_str()
            ),
        );
        row[0].get(0)
    };
    let state = || -> Option<serde_json::Value> {
        let row = exec(
            &url,
            format!("SELECT t FROM \"{schema}\".meta WHERE k = 'series.book'"),
        );
        row.first()
            .and_then(|r| r.get::<_, Option<String>>(0))
            .map(|t| serde_json::from_str(&t).unwrap())
    };
    let kept = json!([{"series": "series", "order": "at"}]);
    let pairs = |key: &str| state().map(|s| s[key].clone()).unwrap_or(Value::Null);

    let p = engine.projection();
    fold_series_setting_last(p);
    assert_eq!(rows(), 4, "a row a book, the one with no order value too");
    assert_eq!(pairs("kept"), kept, "the pair is whole at the setting");
    assert_eq!(pairs("building"), json!([]));

    let key_of = |key: &str| -> Vec<u8> {
        let row = exec(
            &url,
            format!(
                "SELECT sort_key FROM \"{schema}\".sort_index \
                 WHERE ty = 'book' AND field = $q${}$q$ AND key = '{key}'",
                field.as_str()
            ),
        );
        row[0].get(0)
    };
    assert_eq!(key_of("k1")[..8], key_of("k2")[..8], "one series, one hash");
    assert_ne!(key_of("k1")[..8], key_of("k3")[..8], "another, elsewhere");
    assert_eq!(key_of("k4")[8..], [0xFF], "no order value ranks above one");

    // Taken back a chunk a call, the pair leaves with its last chunk.
    drop_series_pair(p);
    assert_eq!(rows(), 0);
    assert!(state().is_none(), "no pair, no row");

    // Folded from the log again, it is whole again; a `sort_index` rebuild
    // leaves its rows.
    p.begin().unwrap();
    p.put_record(&setting_record(
        "series_index.book",
        json!([["series", "at"]]),
        2,
    ))
    .unwrap();
    p.commit(Position(2)).unwrap();
    assert_eq!(rows(), 4);
    p.begin().unwrap();
    p.put_record(&setting_record("sort_index.book", json!(["title"]), 3))
        .unwrap();
    p.commit(Position(3)).unwrap();
    assert_eq!(rows(), 4, "an order index of the lake's leaves the pair's");

    // Declared again in the same shape, the type keeps its pair.
    p.begin().unwrap();
    p.put_declaration(&series_book(), 2, None, Position(4))
        .unwrap();
    p.commit(Position(4)).unwrap();
    assert_eq!(pairs("kept"), kept);

    // A redeclaration that moves the shape puts the pair back to `Start`:
    // no reader takes it until its `Keep`, and a build fills it again.
    p.begin().unwrap();
    p.put_declaration(&series_book_reshaped(), 3, None, Position(5))
        .unwrap();
    p.commit(Position(5)).unwrap();
    assert_eq!(pairs("kept"), json!([]));
    assert_eq!(pairs("building"), kept);
    build_series_pair(p);
    assert_eq!(rows(), 4);
    assert_eq!(pairs("kept"), kept);
    assert_eq!(pairs("building"), json!([]));

    // A setting put beside the writer takes its pair back in that write,
    // and the pair's rows go with it.
    p.begin().unwrap();
    p.put_record_for(&setting_record("series_index.book", Value::Null, 6), false)
        .unwrap();
    p.commit(Position(6)).unwrap();
    assert_eq!(rows(), 0, "a pair taken back leaves no row");
    assert!(state().is_none(), "no pair, no row");
    common::drop_schema(&url, &schema);
}

/// A setting folded before the declaration it names starts its pair at the
/// declaration that first declares the fields, and fills its rows there.
#[test]
fn a_setting_put_before_the_declaration_starts_its_pair() {
    let Some(url) = common::url_or_skip("the pg early series test") else {
        return;
    };
    let schema = common::fresh_schema();
    let location = common::location(&url, "series", &schema);
    let engine = PgOpener.open(&location, OpenMode::Create).unwrap();
    let field = series_field();
    fold_series_setting_first(engine.projection());
    let row = exec(
        &url,
        format!(
            "SELECT count(*) FROM \"{schema}\".sort_index \
             WHERE ty = 'book' AND field = $q${}$q$",
            field.as_str()
        ),
    );
    assert_eq!(
        row[0].get::<_, i64>(0),
        4,
        "the declaration starts the pair"
    );
    let state = exec(
        &url,
        format!("SELECT t FROM \"{schema}\".meta WHERE k = 'series.book'"),
    );
    let state: Value =
        serde_json::from_str(&state[0].get::<_, String>(0)).expect("the pair's state");
    assert_eq!(state["kept"], json!([]));
    assert_eq!(
        state["building"],
        json!([{"series": "series", "order": "at"}]),
        "the pair waits on its build"
    );
    common::drop_schema(&url, &schema);
}

#[tokio::test]
async fn an_upgraded_lake_builds_a_triggers_pair_beside_the_writer() {
    let Some(url) = common::url_or_skip("the pg upgraded series test") else {
        return;
    };
    let schema = common::fresh_schema();
    let mut location = common::location(&url, "upgraded", &schema);
    location.limits.order_chunk = 1;
    let open = async |mode| {
        let opened = lakelands_store::open(location.clone(), common::seams(), mode);
        opened.await.unwrap()
    };
    upgraded_lake(open, || {
        let rows = "sort_index WHERE ty = 'tick' AND position(chr(31) in field) > 0";
        exec(&url, format!("DELETE FROM \"{schema}\".{rows}"));
        let mark = format!("DELETE FROM \"{schema}\".meta WHERE k = 'series.tick' RETURNING k");
        assert_eq!(exec(&url, mark).len(), 1, "the pair's mark");
    })
    .await
    .unwrap();
    common::drop_schema(&url, &schema);
}
