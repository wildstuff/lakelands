use lakelands_api::id::{Position, TypeName};
use lakelands_api::seam::{SETTING_TYPE, kept_name};
use lakelands_conformance::fixture::{stored_record, type_of};
use lakelands_core::engines;
use rusqlite::{Connection, StatementStatus, params};

use super::{
    DECLARATIONS, Kept, SCHEMA, decoded, drop_bases, put_declaration, put_record, unmarked,
};
use super::{Declaration, Declared, StorageKind, TypeDecl, type_at, unused_bases};

/// A source's record and its view's kept record are put in turn at every
/// event: each type's declaration, a kept name's its view's, is read once
/// in the transaction, not again at every turn (lakelands#575). The read is counted where SQLite
/// counts it: the times its cached statement ran.
#[test]
fn two_types_put_in_turn_are_each_read_once() {
    let conn = Connection::open_in_memory().unwrap();
    conn.set_prepared_statement_cache_capacity(64);
    conn.execute_batch(SCHEMA).unwrap();
    let types = [TypeName::from("t"), kept_name(&TypeName::from("v"))];
    let (mut kept, mut sharing) = (Kept::new(), lakelands_core::engines::Sharing::default());
    for at in 1..=100 {
        let (ty, key) = (types[at as usize % 2].clone(), format!("k{}", at % 7));
        let record = stored_record(ty, key, Default::default(), at);
        put_record(&conn, (&mut kept, &mut sharing), &record, true).unwrap();
    }
    // The statement of `type_at` at the head, as it prepares it.
    let read = conn
        .prepare_cached("SELECT state FROM declarations WHERE ident = ?1 AND until IS NULL")
        .unwrap();
    // The times a type's declaration was read at the head while a hundred
    // records of two types were put in turn.
    assert_eq!(read.get_status(StatementStatus::Run), 2);
}

/// A sweep's chunk deletes the bases it was listed with but one a state put
/// after the listing names: the write that names it keeps it, and a base
/// no state names, listed or not, is all the list holds (099, R6).
#[test]
fn a_base_named_after_its_listing_stays_through_the_chunk() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let sql = "INSERT INTO records (ty, id, since, flags, state) VALUES (?1, ?2, ?3, 0, ?4)";
    let state = |id: i64, ty: &str, since: i64, base: i64| {
        let state = format!("{{\"base\":{base}}}");
        conn.execute(sql, params![ty, id, since, state]).unwrap();
    };
    let sql = "INSERT INTO bases (id, block) VALUES (?1, ?2)";
    for (id, block) in [(1, "a"), (2, "b"), (3, "c")] {
        conn.execute(sql, params![id, block]).unwrap();
    }
    state(1, "t", 5, 1);
    let listed = unused_bases(&conn).unwrap();
    assert_eq!(listed, [2, 3], "the bases no state names, at 10");
    // A write past the listing names base 2, in a type the listing never met.
    state(2, "u", 20, 2);
    drop_bases(&conn, &listed, lakelands_api::id::Position(10)).unwrap();
    let sql = "SELECT group_concat(id) FROM (SELECT id FROM bases ORDER BY id)";
    let left: String = conn.query_row(sql, [], |r| r.get(0)).unwrap();
    // The base named before the list and the one named after stay.
    assert_eq!(left, "1,2");
    assert_eq!(unused_bases(&conn).unwrap(), Vec::<u64>::new());
}

/// A thing put for the first time holds no state to replace, to end or to
/// end at: its put runs none of the statements that look for them, and a
/// later put of it still ends the state before it.
#[test]
fn a_first_state_runs_no_search_for_its_neighbours() {
    let conn = Connection::open_in_memory().unwrap();
    conn.set_prepared_statement_cache_capacity(64);
    conn.execute_batch(SCHEMA).unwrap();
    let put = |i: &str, at| DECLARATIONS.put(&conn, &[&i], Position(at), &"a").unwrap();
    (0..10).for_each(|i| assert!(!put(&format!("t{i}"), 5)));
    let next = conn
        .prepare_cached("SELECT min(since) FROM declarations WHERE ident = ?1 AND since > ?2")
        .unwrap();
    // The times the next state was searched for while ten things were put once.
    assert_eq!(next.get_status(StatementStatus::Run), 0);
    drop(next);
    assert!(put("t0", 7));
    let sql = "SELECT group_concat(since || '-' || ifnull(until, '')) FROM \
               (SELECT since, until FROM declarations WHERE ident = 't0' ORDER BY since)";
    let ended: String = conn.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(ended, "5-7,7-", "the first ends where the second begins");
}

/// A type is bare only while nothing asks for an index of it: a mark of
/// its own, or a setting of either index, makes it not.
#[test]
fn a_type_with_an_index_asked_for_is_not_bare() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let t = type_of("t", &[]);
    assert!(unmarked(&conn, Some(&t.name)).unwrap());
    let sql = "INSERT INTO meta (k, v) VALUES (?1, 1)";
    conn.execute(sql, [engines::series_mark(&t.name)]).unwrap();
    assert!(!unmarked(&conn, Some(&t.name)).unwrap(), "a series mark");
    conn.execute("DELETE FROM meta", []).unwrap();
    for key in [
        engines::sort_index_key(&t.name),
        engines::series_index_key(&t.name),
    ] {
        let sql = "INSERT INTO keys (ty, key, id) VALUES (?1, ?2, 1)";
        conn.execute(sql, [SETTING_TYPE, &key]).unwrap();
        assert!(!unmarked(&conn, Some(&t.name)).unwrap(), "a setting {key}");
        conn.execute("DELETE FROM keys", []).unwrap();
    }
    assert!(unmarked(&conn, Some(&t.name)).unwrap());
}

/// A type's declaration is decoded once a thread for the same bytes, of the
/// last 256; one put again under its name is read as put, and one put before
/// the head is not the head (lakelands#2092).
#[test]
fn a_type_declared_again_is_read_as_declared() {
    let (t, u) = (type_of("t", &[]), type_of("t", &[("a", StorageKind::Text)]));
    (0..256).for_each(|n| drop(decoded(n.to_string(), Some(&t))));
    let kept = |state: &str| decoded(state.to_owned(), None);
    assert_eq!(kept("0"), Some(t.clone()), "the bytes decoded before");
    decoded("256".into(), Some(&t));
    assert_eq!((kept("0"), kept("256")), (None, Some(t.clone())));
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let at = |t: &TypeDecl, since| Declared {
        declaration: Declaration::Type(t.clone()),
        version: 1,
        schema_hash: None,
        since: Position(since),
    };
    let put = |t, since| {
        put_declaration(&conn, &at(t, since), &mut None)
            .unwrap()
            .is_some()
    };
    let head = |at| type_at(&conn, &TypeName::from("t"), at).unwrap();
    assert!(put(&t, 5) && put(&u, 7));
    assert_eq!(head(None), Some(u.clone()));
    assert_eq!(head(Some(Position(6))), Some(t.clone()));
    // A head whose bytes no thread decoded yet, and a type put before it.
    let (s, p) = (serde_json::to_string(&at(&u, 9)).unwrap(), Position(9));
    DECLARATIONS.put(&conn, &[&"type t"], p, &s).unwrap();
    assert!(!put(&t, 8));
}
