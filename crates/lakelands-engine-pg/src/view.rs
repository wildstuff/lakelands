//! Reads of the projection at one position.
//!
//! A read of more than one statement, or one that asks whether the view
//! is at the head, runs in one `REPEATABLE READ READ ONLY` transaction on
//! one reader connection, so all of it sees one committed state
//! of the projection; a read of one statement runs alone, since one
//! statement already sees one. A read reads the history rows that hold at
//! the view's position. When that position is the one the projection
//! reflects (the head), a read may find its candidates through the head
//! indexes; otherwise it reads the states at the position directly. Either way
//! `lakelands_core::engines` decides what matches, where it sorts and what
//! it scores, exactly as on every other engine.
//!
//! A snapshot does not hold back DDL, and a rebuild's `clear` drops the
//! projection's tables and makes them again. So the feed's index, whose
//! `routes` must agree with the folded marker read beside it, takes
//! `routes` in `ACCESS SHARE` mode before its first `SELECT` takes the
//! snapshot: a lock takes none, and the `DROP` waits for the read. Taken
//! after the snapshot, the lock would find the table made again and empty
//! under a marker that still names the old fold.

use std::collections::{BTreeMap, BTreeSet};

use lakelands_api::engine::{
    Chosen, Declared, HolderBatch, KeyRange, Matched, ProjectionView, Rankings, Scan, SeriesState,
    WindowAt, WindowBatch, WindowSides,
};
use lakelands_api::error::{Flaw, Part, Result, damaged};
use lakelands_api::event::{Digest, EventId};
use lakelands_api::id::{FieldName, Position, RecordKey, RelationName, SourceId, TypeName};
use lakelands_api::ontology::TypeDecl;
use lakelands_api::quarantine::{QuarantineFilter, QuarantineState, Quarantined};
use lakelands_api::query::{Edge, Walk};
use lakelands_api::read::{Direction, Order, OrderBy, ThinnedAct};
use lakelands_api::record::{StoredRecord, Value};
use lakelands_api::seam::{FeedFilter, is_kept_name};
use lakelands_api::time::Timestamp;
use lakelands_api::write::{Declaration, Proposal, ProposalFilter};
use lakelands_core::engines::{self, decode};
use lakelands_core::feed::{self, Seek};
use lakelands_core::log::vector_blob_value;
use postgres::types::ToSql;

use crate::connect::Db;
use crate::handle::PgLake;
use crate::projection::{
    self, DECLARATIONS, MEMBERS, Names, PROPOSALS, QUARANTINED, RECORD, record_at,
};

/// A read view of one lake's projection at one position.
pub(crate) struct PgView<'a> {
    pub(crate) lake: &'a PgLake,
    pub(crate) at: Option<Position>,
    /// Read with the position it was opened at ([`folded_and_untold`]).
    pub(crate) untold: Option<Value>,
}

/// One read: a connection in a read transaction, the head in the state it
/// sees, and whether the view's position is that head.
struct Read<'c> {
    db: &'c mut Db,
    names: &'c Names,
    at: i64,
    folded: Option<i64>,
    head: bool,
}

/// The texts a key-ordered read looks up, and else the text it narrows by.
type Asked<'a> = (
    &'a Option<(FieldName, Vec<String>)>,
    &'a Option<(FieldName, String)>,
);

/// The field a window's walk narrows by, and the texts it must hold.
type WindowText = Option<(FieldName, Vec<String>)>;

/// The ids `names` gives those of `wanted` it holds, looked up in one
/// statement; a name no event has brought has none.
fn name_ids<'a>(r: &mut Read<'_>, wanted: impl IntoIterator<Item = &'a str>) -> Result<Vec<i32>> {
    let wanted: Vec<&str> = wanted.into_iter().collect();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let query = format!("SELECT id FROM {} WHERE name = ANY($1)", r.names.t("names"));
    r.db.column(&query, &[&wanted])
}

/// The records in force at the position `$at`, `r`, each beside its head
/// `h`, from the table `records` and its heads: read in key order, they
/// are a walk of the heads' primary key, each head's state sought by a
/// seek (`History::at_head` says why not by a join). At the head it is
/// the state the head is at; at an earlier position the key's latest state
/// at or before it, and a key first put after it has none. A put under a
/// kept name deletes the states its key held, so a kept key holds one
/// state and the seek meets only it; a stored type's keys often hold many,
/// and none of the others is read.
fn in_force_sql(records: &str, head: bool, at: usize) -> String {
    let at = match head {
        true => format!("x.since = h.since AND x.since <= ${at}"),
        false => format!("x.since <= ${at} ORDER BY x.since DESC"),
    };
    format!(
        "{records}_head h CROSS JOIN LATERAL (SELECT x.* FROM {records} x \
         WHERE x.ty = h.ty AND x.key = h.key AND {at} LIMIT 1) r"
    )
}

/// The statement of [`Read::records_after`]: the records of `$1` in force
/// at `$2`, in key order after the key `$4` when `after`. At most `$3`
/// records, and every one when that is null.
///
/// At the head every head has its state, so the heads are cut at the limit
/// before their states are sought: a walk of one table's primary key, which
/// the planner takes in its order whether it holds statistics of the table
/// or not.
fn records_after_sql(
    records: &str,
    head: bool,
    after: bool,
    narrow: bool,
    range: Option<&KeyRange>,
) -> String {
    let from = match (after, narrow) {
        (false, _) => "",
        (true, false) => "AND h.key > $4",
        (true, true) => "AND h.key > $6",
    };
    let text = if narrow {
        "AND r.state::jsonb -> 'fields' ->> $4 = $5"
    } else {
        ""
    };
    // The range's ends follow every parameter the statement binds.
    let range = key_range(
        "h.key",
        range,
        4 + 2 * usize::from(narrow) + usize::from(after),
    );
    if head && narrow {
        return format!(
            "SELECT {RECORD} FROM {records}_head h \
             CROSS JOIN LATERAL (SELECT x.* FROM {records} x \
             WHERE x.ty = h.ty AND x.key = h.key AND x.since = h.since LIMIT 1) r \
             WHERE h.ty = $1 AND h.since <= $2 {from} {text} {range} ORDER BY h.key LIMIT $3"
        );
    }
    if head {
        return format!(
            "SELECT {RECORD} FROM (SELECT * FROM {records}_head h \
             WHERE h.ty = $1 AND h.since <= $2 {from} {range} ORDER BY h.key LIMIT $3) h \
             CROSS JOIN LATERAL (SELECT x.* FROM {records} x \
             WHERE x.ty = h.ty AND x.key = h.key AND x.since = h.since LIMIT 1) r \
             ORDER BY h.key"
        );
    }
    format!(
        "SELECT {RECORD} FROM {} WHERE h.ty = $1 {from} {text} {range} ORDER BY h.key LIMIT $3",
        in_force_sql(records, false, 2)
    )
}

/// The predicates on the key `column` that the interval `range` makes,
/// each end bound from the parameter `at` up in the order `from`, `until`
/// (`docs/decisions/103-a-filter-on-a-kept-view-narrows-by-the-group-key.md`).
fn key_range(column: &str, range: Option<&KeyRange>, at: usize) -> String {
    let Some(range) = range else {
        return String::new();
    };
    let mut sql = String::new();
    let mut n = at;
    if range.from.is_some() {
        sql.push_str(&format!("AND {column} >= ${n} "));
        n += 1;
    }
    if range.until.is_some() {
        sql.push_str(&format!("AND {column} < ${n} "));
    }
    sql
}

/// The statement of [`Read::count_in_force`]: the records of `$1` in force
/// at `$2`, under the two flags `$3` and `$4`, read from the `flags`
/// column ([`projection::flags`]), inside the interval `range` whose ends
/// `$5` and `$6` bind. At the head a walk of the heads alone, which hold
/// their states' flags; earlier, of the states in force. Either way the
/// interval bounds the heads' key, which is the walk's, so the count seeks
/// the heads' primary key inside it and reads no state's flags outside it.
fn count_in_force_sql(records: &str, head: bool, range: Option<&KeyRange>) -> String {
    let (from, f) = match head {
        true => (format!("{records}_head h WHERE h.since <= $2 AND"), "h"),
        false => (format!("{} WHERE", in_force_sql(records, false, 2)), "r"),
    };
    format!(
        "SELECT COUNT(*) FROM {from} h.ty = $1 \
         AND ($3 OR {f}.flags & {retired} = 0) AND ($4 OR {f}.flags & {held} = 0) {}",
        key_range("h.key", range, 5),
        retired = projection::RETIRED,
        held = projection::HELD,
    )
}

/// The statement of [`ProjectionView::unvectored`] at the head, or at the
/// position `$5` where `head` is false: the keys of live records of `$1`
/// after `$2`, at most `$3`, with no vector row in force under at least one
/// of the fields `$4` names.
fn unvectored_sql(records: &str, vectors: &str, head: bool) -> String {
    // A vector is held at a position when a row of it began by then and has
    // not ended by it ($5); at the head, when none has ended.
    let held = if head {
        "v.until IS NULL"
    } else {
        "v.since <= $5 AND (v.until IS NULL OR v.until > $5)"
    };
    let (from, live) = if head {
        (
            format!("{records}_head h"),
            format!("h.flags & {} = 0", projection::RETIRED),
        )
    } else {
        (
            in_force_sql(records, false, 5),
            format!("r.flags & {} = 0", projection::RETIRED),
        )
    };
    format!(
        "SELECT h.key FROM {from} WHERE h.ty = $1 AND h.key > $2 \
         AND {live} AND EXISTS (SELECT 1 FROM unnest($4::text[]) f(name) \
         WHERE NOT EXISTS (SELECT 1 FROM {vectors} v WHERE v.ty = h.ty AND v.key = h.key \
         AND v.field = f.name AND {held})) ORDER BY h.key LIMIT $3",
    )
}

/// The position reflected and `UNTOLD`'s flag in one statement, its values
/// constants, so its plan (the primary key's, even on empty tables) is kept.
pub(crate) fn folded_and_untold(
    db: &mut Db,
    names: &Names,
) -> Result<(Option<Position>, Option<Value>)> {
    let (meta, outputs) = (names.t("meta"), names.t("outputs"));
    let (seam, zero, at) = (engines::UNTOLD, Digest::zero().0, Position::GENESIS.0);
    let sql = format!(
        "SELECT m.n, o.state FROM {meta} m LEFT JOIN {outputs} o ON o.seam = '{seam}' AND o.input = '{zero}' AND o.since = {at} WHERE m.k = 'folded'"
    );
    let row = db.query_opt(&sql, &[])?;
    let folded = row.as_ref().and_then(|r| r.get::<_, Option<i64>>(0));
    let text = row.and_then(|r| r.get::<_, Option<String>>(1));
    let untold = text.map(|s| decode(&s, "an output")).transpose()?;
    Ok((folded.map(|v| Position(v as u64)), untold))
}

/// The statement of a recorded output's read from the table `outputs`:
/// the latest state of the seam and input at or before the position. A
/// view's state is recorded again at every change of its counters; none
/// of its other states is read (lakelands#575).
fn output_sql(outputs: &str) -> String {
    format!(
        "SELECT since, state, data FROM {outputs} WHERE seam = $1 AND input = $2 AND since <= $3 \
         ORDER BY since DESC LIMIT 1"
    )
}

/// The statement of [`Read::records_by_key`]: for each key `$2` names,
/// the latest state at or before the position. No other state of a key is
/// read, where a range over the keys read every state of each up to the
/// position (lakelands#575).
fn records_by_key_sql(records: &str) -> String {
    format!(
        "SELECT {RECORD} FROM unnest($2::text[]) k(key) CROSS JOIN LATERAL (\
         SELECT h.* FROM {records} h WHERE h.ty = $1 AND h.key = k.key \
         AND h.since <= $3 ORDER BY h.since DESC LIMIT 1) r ORDER BY k.key COLLATE \"C\""
    )
}

/// The statement of [`Read::records_of_texts`]: [`records_by_key_sql`]'s
/// record of each key `$2` names, and the state at `$3` of each of its
/// occurrences ([`engines::occurrences`]), a seek of their interval.
fn records_of_texts_sql(records: &str) -> String {
    format!(
        "SELECT {RECORD} FROM unnest($2::text[]) k(key) CROSS JOIN LATERAL (\
         (SELECT h.* FROM {records} h WHERE h.ty = $1 AND h.key = k.key \
         AND h.since <= $3 ORDER BY h.since DESC LIMIT 1) UNION ALL \
         (SELECT DISTINCT ON (h.key) h.* FROM {records} h WHERE h.ty = $1 \
         AND h.key >= k.key || ':#' AND h.key < k.key || ':$' \
         AND h.since <= $3 ORDER BY h.key, h.since DESC)) r ORDER BY r.key"
    )
}

/// The head record of `$1` whose key is the column `key`, `r`, sought
/// through its head: a seek into each primary key.
fn head_of_sql(records: &str, key: &str) -> String {
    format!(
        "CROSS JOIN LATERAL (SELECT x.* FROM {records}_head h \
         JOIN {records} x ON x.ty = h.ty AND x.key = h.key AND x.since = h.since \
         WHERE h.ty = $1 AND h.key = {key} LIMIT 1) r"
    )
}

/// The cursor of a page under a text few records hold
/// ([`Read::few_after`]); at most one a page, in the page's transaction.
const FEW_CURSOR: &str = "few_holders";

/// A page under a text few records hold: the batches it has read by
/// statements of their own, and its cursor over the holders after them:
/// whether it is declared, whether it has answered its last row, and the
/// rows fetched past a batch.
#[derive(Default)]
struct Few {
    batches: u32,
    declared: bool,
    ended: bool,
    waiting: std::collections::VecDeque<(Vec<u8>, StoredRecord)>,
}

/// The bound a page in `dir` continues after, the sort key `$k` and the
/// key `$key`, as a condition on the order index's row `s`, and that
/// direction's order. A page down walks the ascending index backward, so
/// its bound holds `s.sort_key <= $k` beside the `OR`: the index's range
/// starts there, and only a tie is then sorted by key.
fn after_and_order(dir: Direction, k: u8, key: u8) -> (String, &'static str) {
    match dir {
        Direction::Asc => (
            format!("AND (s.sort_key, s.key COLLATE \"C\") > (${k}, ${key} COLLATE \"C\")"),
            "s.sort_key, s.key COLLATE \"C\"",
        ),
        Direction::Desc => (
            format!(
                "AND s.sort_key <= ${k} \
                 AND (s.sort_key < ${k} OR (s.sort_key = ${k} AND s.key COLLATE \"C\" > ${key}))"
            ),
            "s.sort_key DESC, s.key COLLATE \"C\"",
        ),
    }
}

/// The statement of [`Read::sorted_after`] over the tables `sorted`,
/// `text` and `records`: the order index's rows of `$2` for the records
/// `holders` names, `$4` and `$5` the field and text they hold, and then
/// the sort key and key bound to seek past when `from` is set. Many
/// holders are read in the index's order, each kept where the text index
/// holds its key; few are read as [`few_sql`] reads them. The index's rows are cut
/// at the limit before their records are joined: every row is a head
/// record's, so the join keeps them all.
fn sorted_after_sql(
    tables @ [sorted, text, records]: &[String; 3],
    dir: Direction,
    from: bool,
    holders: &engines::Holders<'_>,
    window: Option<&engines::Window>,
) -> String {
    use engines::Holders;
    let (k, key) = match holders {
        Holders::All => (4, 5),
        _ => (6, 7),
    };
    let (seek, by) = after_and_order(dir, k, key);
    let seek = if from { seek } else { String::new() };
    let at = match holders {
        Holders::All if from => 6,
        Holders::All => 4,
        _ if from => 8,
        _ => 6,
    };
    let bounded = window_sql(window, at);
    let rows = match holders {
        Holders::All => format!("{sorted} s WHERE"),
        Holders::Many(..) => format!(
            "{sorted} s WHERE EXISTS (SELECT 1 FROM {text} t \
             WHERE t.ty = $1 AND t.field = $4 AND md5(t.value) = md5($5) \
             AND t.key COLLATE \"C\" = s.key) AND"
        ),
        Holders::Few(..) => return few_sql(tables, dir, from, window),
    };
    format!(
        "SELECT s.sort_key, {RECORD} FROM \
         (SELECT s.sort_key, s.key FROM {rows} s.ty = $1 AND s.field = $2 {seek} {bounded} \
          ORDER BY {by} LIMIT $3) s \
         {} ORDER BY {by}",
        head_of_sql(records, "s.key")
    )
}

/// The bound a read narrowed by a filter's window puts on the order
/// index's rows: `s.sort_key` between the parameters `at` and `at + 1`.
/// Empty for a read with no window.
fn window_sql(window: Option<&engines::Window>, at: u8) -> String {
    match window {
        Some(_) => format!("AND s.sort_key >= ${at} AND s.sort_key <= ${}", at + 1),
        None => String::new(),
    }
}

/// The stop of a walk counted for [`engines::rows_walked`], the mirror of
/// [`after_and_order`]'s seek: rows up to the last one handed, `dir`
/// deciding which side of the last row the seek began on.
fn stop_and(dir: Direction, k: u8, key: u8) -> String {
    match dir {
        Direction::Asc => {
            format!("AND (s.sort_key, s.key COLLATE \"C\") <= (${k}, ${key} COLLATE \"C\")")
        }
        Direction::Desc => format!(
            "AND s.sort_key >= ${k} \
             AND (s.sort_key > ${k} OR (s.sort_key = ${k} AND s.key COLLATE \"C\" <= ${key}))"
        ),
    }
}

/// The statement counting the order rows a page under a text many records
/// hold walked, for [`engines::rows_walked`]: rows of `$2` whose keys the
/// text index holds for `$3` and `$4`, from the seek beginning at the
/// parameter `from`, to the stop beginning at `last` when the batch was
/// full, inside the window beginning at `window`.
fn walked_sql(
    [sorted, text, _]: &[String; 3],
    dir: Direction,
    from: Option<u8>,
    last: Option<u8>,
    window: Option<u8>,
) -> String {
    let seek = from.map_or_else(String::new, |k| after_and_order(dir, k, k + 1).0);
    let stop = last.map_or_else(String::new, |k| stop_and(dir, k, k + 1));
    let window = window.map_or_else(String::new, |k| {
        format!("AND s.sort_key >= ${k} AND s.sort_key <= ${}", k + 1)
    });
    format!(
        "SELECT COUNT(*) FROM {sorted} s WHERE s.ty = $1 AND s.field = $2 \
         AND EXISTS (SELECT 1 FROM {text} t \
         WHERE t.ty = $1 AND t.field = $3 AND md5(t.value) = md5($4) \
         AND t.key COLLATE \"C\" = s.key) {seek} {stop} {window}"
    )
}

/// The declaration of a page's cursor over its few holders
/// ([`Read::few_after`]), with [`sorted_after_sql`]'s parameters and after
/// a row, `$3` the most the cursor answers: the text's rows, materialized;
/// each holder's order row sought by its key, a seek into the order
/// index's primary key whatever the statistics say, so the read costs a
/// seek a holder and never the type's order rows; those sorted once; and
/// each record sought through its head as the cursor answers it.
fn few_cursor_sql(
    tables: &[String; 3],
    dir: Direction,
    window: Option<&engines::Window>,
) -> String {
    format!(
        "DECLARE {FEW_CURSOR} NO SCROLL CURSOR FOR {}",
        few_sql(tables, dir, true, window)
    )
}

/// The read of a page's few holders, a batch's statement and the cursor's
/// alike: the text's rows, materialized; each holder's order row sought
/// by its key, a seek into the order index's primary key whatever the
/// statistics say, so the read costs a seek a holder and never the type's
/// order rows; those sorted once and cut at the limit; and each record
/// sought through its head. `seek` is the condition to continue after a
/// row, or empty.
fn few_sql(
    [sorted, text, records]: &[String; 3],
    dir: Direction,
    from: bool,
    window: Option<&engines::Window>,
) -> String {
    let (seek, by) = after_and_order(dir, 6, 7);
    let seek = if from { seek } else { String::new() };
    let at = if from { 8 } else { 6 };
    let window = window_sql(window, at);
    format!(
        "WITH t AS MATERIALIZED \
         (SELECT key FROM {text} WHERE ty = $1 AND field = $4 AND md5(value) = md5($5)) \
         SELECT s.sort_key, {RECORD} FROM \
         (SELECT s.sort_key, s.key FROM t CROSS JOIN LATERAL \
          (SELECT s.sort_key, s.key FROM {sorted} s \
           WHERE s.ty = $1 AND s.key = t.key AND s.field = $2 {seek} {window} LIMIT 1) s \
          ORDER BY {by} LIMIT $3) s \
         {} ORDER BY {by}",
        head_of_sql(records, "s.key")
    )
}

/// The statement of [`Read::unsorted_after`] for the records holding the
/// text `$5` in `$4`: the text index's rows in key order, bytewise, those
/// with an order row for `$2` passed over, cut at the limit before their
/// records are joined. The order row is sought by a scalar subquery, one
/// seek per row: a `NOT EXISTS` is planned on analysed tables as an anti
/// join of both indexes whole, and sorted.
fn unsorted_holding_sql([sorted, text, records]: &[String; 3], after: bool) -> String {
    let from = if after {
        "AND t.key COLLATE \"C\" > $6"
    } else {
        ""
    };
    format!(
        "SELECT {RECORD} FROM \
         (SELECT t.key FROM {text} t \
          WHERE t.ty = $1 AND t.field = $4 AND md5(t.value) = md5($5) {from} \
          AND (SELECT 1 FROM {sorted} s \
          WHERE s.ty = $1 AND s.field = $2 AND s.key = t.key) IS NULL \
          ORDER BY t.key COLLATE \"C\" LIMIT $3) t \
         {} ORDER BY t.key COLLATE \"C\"",
        head_of_sql(records, "t.key")
    )
}

/// The statements a first page under an exact text that many records hold
/// is read by in the lake's `schema`, in a field's order either way and
/// among the records without the field, for the engine's own test of
/// their plans: none may sort (lakelands#587). Each takes the type, the
/// order field, the limit, the text's field and the text.
pub fn holding_statements(schema: &str) -> [String; 3] {
    let tables = ["sort_index", "text_index", "records"].map(|t| format!("{schema}.{t}"));
    let field = FieldName::from("f");
    let many = engines::Holders::Many(&field, "x");
    [
        sorted_after_sql(&tables, Direction::Asc, false, &many, None),
        sorted_after_sql(&tables, Direction::Desc, false, &many, None),
        unsorted_holding_sql(&tables, false),
    ]
}

/// The declarations of the cursor a page under an exact text that few
/// records hold reads its later batches from in the lake's `schema`, in a
/// field's order either way, for the engine's own test of their plans:
/// each starts at the text's rows, seeks each holder's order row and sorts
/// them, and seeks each record by its key (lakelands#695). Each takes what
/// [`holding_statements`]' take, the limit the most it answers, and the
/// sort key and the key of the row it continues after.
pub fn few_holders_statements(schema: &str) -> [String; 2] {
    let tables = ["sort_index", "text_index", "records"].map(|t| format!("{schema}.{t}"));
    [Direction::Asc, Direction::Desc].map(|dir| few_cursor_sql(&tables, dir, None))
}

/// The statements of a batch of a page under a text few records hold, in
/// a field's order either way and after a row, in the lake's `schema`,
/// for the engine's own test of their plans: the cursor's plan
/// (lakelands#840). Each takes what [`few_holders_statements`]' take.
pub fn few_batch_statements(schema: &str) -> [String; 2] {
    let tables = ["sort_index", "text_index", "records"].map(|t| format!("{schema}.{t}"));
    let field = FieldName::from("f");
    let few = engines::Holders::Few(&field, "x", 1);
    [Direction::Asc, Direction::Desc].map(|dir| sorted_after_sql(&tables, dir, true, &few, None))
}

/// The statements the view reads records by in the lake's `schema`, as it
/// runs them at the head (`head`) or at an earlier position: a first page
/// by key, a later page and the count under the flags alone; then the read
/// of records by their keys and of a recorded output. For the engine's own
/// test of their plans (lakelands#575). A page takes the name, the
/// position, the limit and the key it continues after; the count the name,
/// the position and the two flags; the read by keys the name, the keys and
/// the position; the output its seam, input and position.
pub fn read_statements(schema: &str, head: bool) -> [String; 5] {
    let records = format!("{schema}.records");
    [
        records_after_sql(&records, head, false, false, None),
        records_after_sql(&records, head, true, false, None),
        count_in_force_sql(&records, head, None),
        records_by_key_sql(&records),
        output_sql(&format!("{schema}.outputs")),
    ]
}

/// The statements of a kept name's read inside a key interval
/// (`docs/decisions/103-a-filter-on-a-kept-view-narrows-by-the-group-key.md`),
/// the page and the count, at the head (`head`) or at an earlier position.
/// For the engine's own test of their plans: the page binds the name, the
/// position, the limit and the interval's ends, the count the name, the
/// position, the two flags and the ends.
pub fn range_statements(schema: &str, head: bool) -> [String; 2] {
    let records = format!("{schema}.records");
    let range = KeyRange {
        from: Some(RecordKey::from("")),
        until: Some(RecordKey::from("")),
    };
    [
        records_after_sql(&records, head, false, false, Some(&range)),
        count_in_force_sql(&records, head, Some(&range)),
    ]
}

/// The full-text hits of `asked`'s text over `ty` as the rows hold them,
/// at the head (`docs/seams.md` §`ranked`), read through `db`.
pub(crate) fn lexical(
    db: &mut Db,
    names: &Names,
    ty: &TypeName,
    asked: &Rankings,
    k: u32,
) -> Result<Vec<(RecordKey, f64)>> {
    let decl = projection::type_at(db, names, ty, None)?;
    let (Some(decl), Some((text, _))) = (decl, &asked.text) else {
        return Ok(Vec::new());
    };
    let text = engines::Text {
        words: text,
        prefix_last: asked.prefix_last,
    };
    let terms = text.terms(decl.language.as_deref().unwrap_or(""));
    // The bounds, in byte order, of the tokens a prefix term begins; with
    // none, the range is empty.
    let from = engines::begun(&terms).map(str::to_owned);
    let below = from.as_ref().map(|p| format!("{p}{}", char::MAX));
    let query: Vec<String> = terms.into_iter().collect();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    // The candidates are the records holding any query token: the set the
    // shared scoring counts. The rows do not say which field a token came
    // from: limited to named fields, these are a superset, and the shared
    // scoring keeps the records whose named fields match before it cuts
    // at `k`.
    let sql = format!(
        "SELECT key FROM {t} WHERE ty = $1 AND token = ANY($2::text[]) UNION \
         SELECT key FROM {t} WHERE ty = $1 \
         AND token COLLATE \"C\" >= $3 AND token COLLATE \"C\" < $4",
        t = names.t("full_text")
    );
    let keys: Vec<String> = db.column(&sql, &[&ty.as_str(), &query, &from, &below])?;
    // A page of keys at a time, so that no candidate costs a statement of
    // its own; the ranking does not depend on the order they are read in.
    let mut head = Vec::with_capacity(keys.len());
    for page in keys.chunks(projection::PAGE) {
        head.extend(projection::head_records(db, names, ty, page)?);
    }
    let kept = |held| projection::text_counts(db, names, (ty, &decl), held);
    engines::ranked_text(&decl, &head, asked, k, kept)
}

impl PgView<'_> {
    /// Run `f` in one read transaction at the view's position; an empty
    /// projection answers `empty`.
    fn read<R>(&self, empty: R, f: impl FnMut(&mut Read<'_>) -> Result<R>) -> Result<R> {
        self.read_locked(None, empty, f)
    }

    /// [`Self::read`], holding the table `lock` in `ACCESS SHARE` mode
    /// from before the transaction's snapshot is taken.
    fn read_locked<R>(
        &self,
        lock: Option<&str>,
        empty: R,
        mut f: impl FnMut(&mut Read<'_>) -> Result<R>,
    ) -> Result<R> {
        let Some(at) = self.at else {
            return Ok(empty);
        };
        self.lake.reading(|db| {
            let names = &self.lake.names;
            let lock = lock.map_or_else(String::new, |t| {
                format!("LOCK TABLE {} IN ACCESS SHARE MODE; ", names.t(t))
            });
            // The transaction opens and reads the folded marker in one round
            // trip, so the head flag is of the state every query in it sees.
            let folded = db.simple(&format!(
                "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; {lock}\
             SELECT n FROM {} WHERE k = 'folded'",
                names.t("meta")
            ));
            let answer = folded.and_then(|folded| {
                let folded = folded.into_iter().flatten().next();
                f(&mut Read {
                    db,
                    names,
                    at: at.0 as i64,
                    folded: folded.as_deref().and_then(|f| f.parse().ok()),
                    head: folded == Some(at.0.to_string()),
                })
            });
            db.end(answer)
        })
    }

    /// Run `f`, which runs exactly one statement and never asks whether
    /// the view is at the head, outside a transaction: one statement reads
    /// one committed state, so it needs none, and costs one round trip.
    fn single<R>(&self, empty: R, mut f: impl FnMut(&mut Read<'_>) -> Result<R>) -> Result<R> {
        let Some(at) = self.at else {
            return Ok(empty);
        };
        self.lake.reading(|db| {
            f(&mut Read {
                db,
                names: &self.lake.names,
                at: at.0 as i64,
                folded: None,
                head: false,
            })
        })
    }
}

impl Read<'_> {
    fn type_decl(&mut self, ty: &TypeName) -> Result<Option<TypeDecl>> {
        projection::type_at(self.db, self.names, ty, Some(Position(self.at as u64)))
    }

    fn record(&mut self, ty: &TypeName, key: &RecordKey) -> Result<Option<StoredRecord>> {
        let row = self.db.query_opt(
            // The latest state at or before the position: no other
            // state of the key is read.
            &format!(
                "SELECT ty, key, since, state FROM {} WHERE ty = $1 AND key = $2 \
                     AND since <= $3 ORDER BY since DESC LIMIT 1",
                self.names.t("records")
            ),
            &[&ty.as_str(), &key.as_str(), &self.at],
        )?;
        let row = Vec::from_iter(row);
        Ok(projection::records_at(self.db, self.names, &row, 0)?.pop())
    }

    /// Every record of a type at the view's position, in key order.
    fn records(&mut self, ty: &TypeName) -> Result<Vec<StoredRecord>> {
        self.records_after(ty, None, None, None, None)
    }

    /// How many records of a type are in force at the view's position, the
    /// retired and the restricted ones only when asked, their flags read
    /// from the column beside the stored state, inside `range` where a read
    /// narrowed by the key.
    fn count_in_force(
        &mut self,
        ty: &TypeName,
        retired: bool,
        restricted: bool,
        range: Option<&KeyRange>,
    ) -> Result<u64> {
        let query = count_in_force_sql(&self.names.t("records"), self.head, range);
        let name = ty.as_str();
        let mut args: Vec<&(dyn ToSql + Sync)> = vec![&name, &self.at, &retired, &restricted];
        let from = range.and_then(|r| r.from.as_ref()).map(RecordKey::as_str);
        let until = range.and_then(|r| r.until.as_ref()).map(RecordKey::as_str);
        args.extend(from.as_ref().map(|k| k as &(dyn ToSql + Sync)));
        args.extend(until.as_ref().map(|k| k as &(dyn ToSql + Sync)));
        let counted: Vec<i64> = self.db.column(&query, &args)?;
        Ok(counted.first().map_or(0, |n| n.unsigned_abs()))
    }

    /// At most `n` records of a type at the view's position after the key
    /// `after` (from the first when `None`), in key order, bytewise: a walk
    /// of the heads' primary key. The first page and a later one are two
    /// statements, so that neither hides the index condition behind an
    /// `OR`. With no `n`, every record.
    fn records_after(
        &mut self,
        ty: &TypeName,
        narrow: Option<&(FieldName, String)>,
        after: Option<&str>,
        range: Option<&KeyRange>,
        n: Option<u32>,
    ) -> Result<Vec<StoredRecord>> {
        let limit = n.map(i64::from);
        let narrow = narrow.filter(|_| !is_kept_name(ty));
        let records = self.names.t("records");
        let query = records_after_sql(
            &records,
            self.head,
            after.is_some(),
            narrow.is_some(),
            range,
        );
        // Each argument is bound only where the statement names it.
        let name = ty.as_str();
        let mut args: Vec<&(dyn ToSql + Sync)> = vec![&name, &self.at, &limit];
        let field = narrow.map(|(f, _)| f.as_str());
        args.extend(field.as_ref().map(|f| f as &(dyn ToSql + Sync)));
        args.extend(narrow.map(|(_, t)| t as &(dyn ToSql + Sync)));
        args.extend(after.as_ref().map(|a| a as &(dyn ToSql + Sync)));
        let from = range.and_then(|r| r.from.as_ref()).map(RecordKey::as_str);
        let until = range.and_then(|r| r.until.as_ref()).map(RecordKey::as_str);
        args.extend(from.as_ref().map(|k| k as &(dyn ToSql + Sync)));
        args.extend(until.as_ref().map(|k| k as &(dyn ToSql + Sync)));
        self.db.records(self.names, &query, &args)
    }

    /// The fields of `ty` the exact-text index keeps; `None`, every field,
    /// for a kept name or off the head, where no read looks a text up.
    fn looked(
        &mut self,
        ty: &TypeName,
        decl: Option<&TypeDecl>,
    ) -> Result<Option<BTreeSet<FieldName>>> {
        if decl.is_none() || !self.head {
            return Ok(None);
        }
        let query = format!(
            "SELECT field FROM {} WHERE ty = $1",
            self.names.t("lookup_fields")
        );
        let fields: Vec<String> = self.db.column(&query, &[&ty.as_str()])?;
        Ok(Some(fields.into_iter().map(FieldName::from).collect()))
    }

    /// What a key-ordered scan or count reads from, at most `n` records
    /// in key order, bytewise, after `after`: with a `lookup`, the head
    /// records whose field holds exactly one of its texts; else the type's
    /// records. One text is a walk of the exact-text index's unique index
    /// `text_index_value`, `(ty, field, md5(value), key COLLATE "C")`, a batch.
    /// Several are looked up once for the whole scan (`held`), the keys in
    /// key order, and each batch reads its records by key: a batch never
    /// sorts what is left, so the read grows with the matches, not their
    /// square. The index names candidates; the rulebook admits each.
    fn in_key_order(
        &mut self,
        ty: &TypeName,
        (lookup, narrow): Asked<'_>,
        held: &mut Option<Vec<String>>,
        after: Option<&str>,
        range: Option<&KeyRange>,
        n: u32,
    ) -> Result<Vec<StoredRecord>> {
        let Some((field, texts)) = lookup else {
            return self.records_after(ty, narrow.as_ref(), after, range, Some(n));
        };
        if texts.len() > 1 {
            let keys = match held {
                Some(keys) => keys,
                None => {
                    // After the scan's first key where it starts after one.
                    let query = format!(
                        "SELECT t.key FROM unnest($3::text[]) v(value) JOIN {} t \
                         ON t.ty = $1 AND t.field = $2 AND md5(t.value) = md5(v.value) {} \
                         ORDER BY t.key COLLATE \"C\"",
                        self.names.t("text_index"),
                        after.map_or("", |_| "AND t.key COLLATE \"C\" > $4")
                    );
                    let args: [&(dyn ToSql + Sync); 4] =
                        [&ty.as_str(), &field.as_str(), texts, &after];
                    let args = &args[..3 + usize::from(after.is_some())];
                    let mut keys: Vec<String> = self.db.column(&query, args)?;
                    keys.dedup();
                    held.insert(keys)
                }
            };
            let from = after.map_or(0, |a| keys.partition_point(|k| k.as_str() <= a));
            let page: Vec<String> = keys[from..].iter().take(n as usize).cloned().collect();
            let query = format!(
                "SELECT {RECORD} FROM unnest($2::text[]) WITH ORDINALITY k(key, n) {} ORDER BY k.n",
                head_of_sql(&self.names.t("records"), "k.key")
            );
            return self.db.records(self.names, &query, &[&ty.as_str(), &page]);
        }
        let limit = i64::from(n);
        let from = after.map_or("", |_| "AND t.key COLLATE \"C\" > $5");
        // The index's rows first, in key order and cut at the limit, then
        // their records, as `sorted_after` reads its page. The cut before
        // the join leans on this: every index row is a head state's,
        // written in the same transaction as that state, so the join drops
        // none. It must drop none: a batch shorter than `n` ends the walk
        // (`engines::scan_in_key_order`), so this answers `n` records
        // whenever `n` holders of the text remain after `after`.
        let query = format!(
            "SELECT {RECORD} FROM \
             (SELECT t.key FROM {text} t \
              WHERE t.ty = $1 AND t.field = $2 AND md5(t.value) = md5($3) {from} \
              ORDER BY t.key COLLATE \"C\" LIMIT $4) t \
             {head} ORDER BY t.key COLLATE \"C\"",
            text = self.names.t("text_index"),
            head = head_of_sql(&self.names.t("records"), "t.key"),
        );
        let args: [&(dyn ToSql + Sync); 5] =
            [&ty.as_str(), &field.as_str(), &texts[0], &limit, &after];
        (self.db).records(
            self.names,
            &query,
            &args[..4 + usize::from(after.is_some())],
        )
    }

    /// The fields of `ty` whose order index answers this read, in one round
    /// trip: none unless the index is kept through the head. At an earlier
    /// position it is read with the keys changed since ([`Read::changed`]).
    fn sorted_fields(&mut self, ty: &TypeName, decl: Option<&TypeDecl>) -> Result<Vec<FieldName>> {
        if self.folded.is_none() {
            return Ok(Vec::new());
        }
        // A kept name is ordered as its view at the head declares it.
        let view = engines::kept_view(ty).map(|v| format!("type {v}"));
        let row = self.db.query_one(
            &format!(
                "SELECT (SELECT n FROM {m} WHERE k = $1), s.state, \
                 (SELECT r.state FROM {d} WHERE h.ident = $4), \
                 (SELECT t FROM {m} WHERE k = $5), {held}, s.since \
                 FROM (SELECT) AS one LEFT JOIN LATERAL \
                 (SELECT r.state, r.since FROM {r} WHERE h.ty = $2 AND h.key = $3) AS s ON true",
                m = self.names.t("meta"),
                held = projection::held(self.names, "$6"),
                r = projection::RECORDS.at_head(self.names),
                d = projection::DECLARATIONS.at_head(self.names),
            ),
            &[
                &engines::sorted_mark(ty),
                &lakelands_api::seam::SETTING_TYPE,
                &engines::sort_index_key(ty),
                &view,
                &engines::chosen_mark(ty),
                &engines::CHOSEN_THROUGH,
            ],
        )?;
        let view = projection::declared_type(row.get(2))?;
        let Some(decl) = view.as_ref().or(decl) else {
            return Ok(Vec::new());
        };
        if row.get::<_, Option<i64>>(0) != self.folded {
            return Ok(Vec::new());
        }
        let setting = projection::setting_at(&row, ty, [1, 5])?;
        // Chosen fields a writer that keeps none folded past are not read.
        let chosen = match row.get::<_, bool>(4) {
            true => projection::chosen_decoded(row.get(3)),
            false => Chosen::default(),
        };
        Ok(engines::order_fields(
            ty,
            decl,
            setting.as_ref(),
            &chosen,
            false,
        ))
    }

    /// At most `n` head records of a type with a row in the order index for
    /// `order`'s field, with their sort keys, in the index's order for its
    /// direction, strictly after `from`: a seek into `sort_index_asc`, read
    /// backward for a page down.
    fn sorted_after(
        &mut self,
        ty: &TypeName,
        order: &Order,
        holders: &engines::Holders<'_>,
        window: Option<&engines::Window>,
        from: Option<(&[u8], &str)>,
        n: u32,
    ) -> Result<Vec<(Vec<u8>, StoredRecord)>> {
        let limit = i64::from(n);
        let query = sorted_after_sql(&self.tables(), order.dir, from.is_some(), holders, window);
        let (ty, field) = (ty.as_str(), order.field.as_str());
        let mut args: Vec<&(dyn ToSql + Sync)> = vec![&ty, &field, &limit];
        let holding = holders.text();
        if let Some((f, t)) = &holding {
            args.extend([f as &(dyn ToSql + Sync), t]);
        }
        let (k, key) = from.unzip();
        if from.is_some() {
            args.extend([&k as &(dyn ToSql + Sync), &key]);
        }
        if let Some(w) = window {
            args.extend([&w.lo as &(dyn ToSql + Sync), &w.hi]);
        }
        let rows = self.db.query(&query, &args)?;
        let read = rows.iter().map(|r| Ok((r.get(0), record_at(r, 1)?)));
        let rows = read.collect::<Result<Vec<(Vec<u8>, (StoredRecord, engines::Apart))>>>()?;
        self.count_walked(ty, order, holders, window, from, n, &rows)?;
        projection::joined(self.db, self.names, rows)
    }

    /// Counts the index rows the statement [`Read::sorted_after`] just ran
    /// walked, for [`engines::rows_walked`]: a range of the order index
    /// walks what it hands; a text's few holders walk their own rows once
    /// a statement; a text's many holders run a `count(*)` of the same
    /// range, from the seek to the last row handed or, on a short batch,
    /// to the range's end, only while a check asked for walks.
    #[allow(clippy::too_many_arguments)]
    fn count_walked(
        &mut self,
        ty: &str,
        order: &Order,
        holders: &engines::Holders<'_>,
        window: Option<&engines::Window>,
        from: Option<(&[u8], &str)>,
        n: u32,
        rows: &[(Vec<u8>, (StoredRecord, engines::Apart))],
    ) -> Result<()> {
        match holders {
            engines::Holders::All => engines::count_walk(rows.len()),
            engines::Holders::Few(_, _, held) => engines::count_walk(*held as usize),
            engines::Holders::Many(..) if engines::counting_walks() => {
                let last = (rows.len() == n as usize)
                    .then(|| rows.last())
                    .flatten()
                    .map(|(k, (r, _))| (k.clone(), r.key.to_string()));
                let field = order.field.as_str();
                let (f, t) = holders.text().unwrap_or_default();
                let mut args: Vec<&(dyn ToSql + Sync)> = vec![&ty, &field, &f, &t];
                let mut next = 5u8;
                let (k, key) = from.unzip();
                if from.is_some() {
                    args.extend([&k as &(dyn ToSql + Sync), &key]);
                    next += 2;
                }
                let from_at = from.is_some().then_some(5);
                let (lk, lkey) = last.as_ref().map_or((None, None), |(k, key)| {
                    (Some(k.as_slice()), Some(key.as_str()))
                });
                let last_at = last.is_some().then_some(next);
                if last.is_some() {
                    args.extend([&lk as &(dyn ToSql + Sync), &lkey]);
                    next += 2;
                }
                let window_at = window.is_some().then_some(next);
                if let Some(w) = window {
                    args.extend([&w.lo as &(dyn ToSql + Sync), &w.hi]);
                }
                let query = walked_sql(&self.tables(), order.dir, from_at, last_at, window_at);
                let counted: Vec<i64> = self.db.column(&query, &args)?;
                engines::count_walk(counted.first().copied().unwrap_or(0).unsigned_abs() as usize);
            }
            engines::Holders::Many(..) => {}
        }
        Ok(())
    }

    /// The kept pair a scan of `field` seeks, with the series it names
    /// exactly ([`engines::series_seek`]); `None` without one, where the
    /// read takes the road without a pair.
    fn series_seek(
        &mut self,
        ty: &TypeName,
        decl: &TypeDecl,
        field: &FieldName,
        scan: &Scan,
    ) -> Result<Option<engines::SeriesSeek>> {
        Ok(engines::series_seek(
            decl,
            &projection::series_of(self.db, self.names, ty)?,
            field,
            scan,
        ))
    }

    /// At most `n` index rows of `field` inside `window` after `from`, in
    /// key order: the sides' count, and no record read.
    fn count_rows(
        &mut self,
        ty: &TypeName,
        field: &FieldName,
        window: &engines::Window,
        cap: u64,
    ) -> Result<u64> {
        let bound = i64::try_from(cap).unwrap_or(i64::MAX);
        let q = format!(
            "SELECT COUNT(*) FROM (SELECT 1 FROM {} \
             WHERE ty = $1 AND field = $2 AND sort_key >= $3 \
             AND sort_key <= $4 LIMIT $5) x",
            self.names.t("sort_index"),
        );
        let args: [&(dyn ToSql + Sync); 5] = [
            &ty.as_str(),
            &field.as_str(),
            &window.lo,
            &window.hi,
            &bound,
        ];
        self.counted(&q, &args)
    }

    /// A page of a pair's rows in the field's order: each named series'
    /// rows read under its prefix and merged, the records without an order
    /// value read after them in key order
    /// (`docs/decisions/097-a-read-in-a-window-walks-its-window.md` §The
    /// series index, §`in`).
    fn scan_series(
        &mut self,
        ty: &TypeName,
        decl: &TypeDecl,
        scan: &Scan,
        seek: &engines::SeriesSeek,
        first: &Order,
    ) -> Result<Vec<StoredRecord>> {
        let order = Order {
            field: seek.field.clone(),
            by: OrderBy::Value,
            dir: first.dir,
        };
        let window = engines::field_kind(decl, &first.field)
            .zip(scan.filter.as_ref())
            .and_then(|(kind, filter)| engines::window(filter, &first.field, kind));
        let me = std::cell::RefCell::new(self);
        let mut merged = engines::MergedRows::new(seek.series.len(), first.dir, false);
        let sorted = |from: Option<(&[u8], &str)>, n: u32| {
            merged.next(from, n, |i: usize, from: Option<(&[u8], &str)>, n: u32| {
                let at =
                    from.map(|(k, key)| (engines::prefixed(&seek.series[i], k), key.to_owned()));
                let at = at.as_ref().map(|(k, key)| (k.as_slice(), key.as_str()));
                let bounds = seek.bounds(i, window.as_ref());
                let rows = me.borrow_mut().sorted_after(
                    ty,
                    &order,
                    &engines::Holders::All,
                    Some(&bounds),
                    at,
                    n,
                )?;
                Ok::<Vec<(Vec<u8>, StoredRecord)>, lakelands_api::error::Error>(
                    rows.into_iter()
                        .map(|(k, r)| (k[8..].to_vec(), r))
                        .collect(),
                )
            })
        };
        let mut tails = engines::MergedRows::new(seek.series.len(), Direction::Asc, true);
        let missing = |after: Option<&str>, n: u32| match window {
            Some(_) => Ok::<_, lakelands_api::error::Error>(Vec::new()),
            None => {
                let rows = tails.next(
                    after.map(|a| (&[][..], a)),
                    n,
                    |i: usize, from: Option<(&[u8], &str)>, n: u32| {
                        let tail = seek.tail(i);
                        let bounds = engines::Window {
                            field: seek.field.clone(),
                            lo: tail.clone(),
                            hi: tail.clone(),
                        };
                        let at = from.map(|(_, key)| (tail.as_slice(), key));
                        let rows = me.borrow_mut().sorted_after(
                            ty,
                            &order,
                            &engines::Holders::All,
                            Some(&bounds),
                            at,
                            n,
                        )?;
                        Ok::<Vec<(Vec<u8>, StoredRecord)>, lakelands_api::error::Error>(
                            rows.into_iter().map(|(_, r)| (Vec::new(), r)).collect(),
                        )
                    },
                )?;
                Ok(rows.into_iter().map(|(_, r)| r).collect())
            }
        };
        engines::scan_in_field_order(Some(decl), scan, sorted, missing)
    }

    /// At most `n` of the head records holding the text `holders` names, in
    /// the order index's order for `order`, as [`Read::sorted_after`]
    /// answers them, and by it for a page's first
    /// [`engines::BATCHES_BEFORE_HELD`] batches. A page that asks for one more
    /// declares a cursor ([`few_cursor_sql`]) after `from`, the last row it
    /// read, so the holders left are read and sorted once, and every later
    /// batch fetches from it
    /// (`docs/decisions/041-a-sorted-page-reads-its-page.md`, extended). A
    /// fetch asks for a power of two, so a connection prepares a dozen
    /// fetches at most, and the rows past the batch wait in `few` for the
    /// next. The batches and the cursor read one snapshot: the page's
    /// transaction ([`PgView::read`]), with which the cursor ends.
    #[allow(clippy::too_many_arguments)]
    fn few_after(
        &mut self,
        ty: &TypeName,
        order: &Order,
        holders: &engines::Holders<'_>,
        window: Option<&engines::Window>,
        few: &mut Few,
        from: Option<(&[u8], &str)>,
        n: u32,
    ) -> Result<Vec<(Vec<u8>, StoredRecord)>> {
        // A batch with no row to continue after is a page's first.
        let (Some((k, key)), true) = (from, few.batches >= engines::BATCHES_BEFORE_HELD) else {
            few.batches += 1;
            return self.sorted_after(ty, order, holders, window, from, n);
        };
        if !few.declared {
            let declare = few_cursor_sql(&self.tables(), order.dir, window);
            let limit = (engines::FEW_HOLDERS + 1) as i64;
            let (ty, field) = (ty.as_str(), order.field.as_str());
            let (f, t) = holders.text().unwrap_or_default();
            let mut args: Vec<&(dyn ToSql + Sync)> = vec![&ty, &field, &limit, &f, &t, &k, &key];
            if let Some(w) = window {
                args.extend([&w.lo as &(dyn ToSql + Sync), &w.hi]);
            }
            self.db.execute(&declare, &args)?;
            if let engines::Holders::Few(_, _, held) = holders {
                engines::count_walk(*held as usize);
            }
            engines::count_holder_read();
            few.declared = true;
        }
        let n = n as usize;
        while few.waiting.len() < n && !few.ended {
            let ask = (n - few.waiting.len()).next_power_of_two();
            let rows = self
                .db
                .query(&format!("FETCH {ask} FROM {FEW_CURSOR}"), &[])?;
            few.ended = rows.len() < ask;
            let read = rows.iter().map(|r| Ok((r.get(0), record_at(r, 1)?)));
            let read = projection::joined(self.db, self.names, read.collect::<Result<_>>()?)?;
            few.waiting.extend(read);
        }
        let take = n.min(few.waiting.len());
        Ok(few.waiting.drain(..take).collect())
    }

    /// The order index's, the exact-text index's and the records' tables.
    fn tables(&self) -> [String; 3] {
        ["sort_index", "text_index", "records"].map(|t| self.names.t(t))
    }

    /// How many head records of a type hold `text` in `field`, counted up
    /// to `n`: a range of the exact-text index.
    fn holders(&mut self, ty: &TypeName, field: &FieldName, text: &str, n: u64) -> Result<u64> {
        let query = format!(
            "SELECT COUNT(*) FROM (SELECT 1 FROM {} \
             WHERE ty = $1 AND field = $2 AND md5(value) = md5($3) LIMIT $4) h",
            self.names.t("text_index")
        );
        let n = n as i64;
        let counted: Vec<i64> = self
            .db
            .column(&query, &[&ty.as_str(), &field.as_str(), &text, &n])?;
        Ok(counted.first().map_or(0, |n| n.unsigned_abs()))
    }

    /// The field and texts a window walk narrows by, as the scan asks for
    /// them and the exact-text index keeps them: `Some(None)` where the
    /// scan holds no text. `None` where it holds one the index keeps none
    /// of: no walk can answer it.
    fn window_text(
        &mut self,
        ty: &TypeName,
        decl: Option<&TypeDecl>,
        scan: &Scan,
    ) -> Result<Option<WindowText>> {
        let looked = self.looked(ty, decl)?;
        let kept = |f: &FieldName| looked.as_ref().is_none_or(|l| l.contains(f));
        let kind = |f: &FieldName| decl.and_then(|d| engines::field_kind(d, f)).copied();
        if engines::text_lookups(scan, &|_| true, &kind).is_some()
            && engines::text_lookups(scan, &kept, &kind).is_none()
        {
            return Ok(None);
        }
        Ok(Some(engines::text_lookups(scan, &kept, &kind)))
    }

    /// A statement's count, read as a number.
    fn counted(&mut self, statement: &str, args: &[&(dyn ToSql + Sync)]) -> Result<u64> {
        let n: Vec<i64> = self.db.column(statement, args)?;
        Ok(n.first().map_or(0, |n| n.unsigned_abs()))
    }

    /// Turn the planner's JIT off for the rest of this read. A window's
    /// statements count and walk index rows, and a plan whose estimate
    /// overshoots `jit_above_cost` pays more to compile than to run: a
    /// first batch of 1 024 rows under a text four records in a thousand
    /// hold took 177 ms compiled and 10 ms not, at 600 000 records.
    fn jit_off(&mut self) -> Result<()> {
        self.db.simple("SET LOCAL jit = off").map(drop)
    }

    /// At most `n` order rows of `window.field` inside the window after
    /// the index position `after`, with the keys among them holding the
    /// scan's exact text: a walk of `n` rows of `sort_index_asc`, each row
    /// kept where the text index holds its key. The walk is the batch: a
    /// short one was the whole window, and where it stopped is the last
    /// row it passed, whether that row holds the text or not.
    fn window_keys(
        &mut self,
        ty: &TypeName,
        window: &engines::Window,
        scan: &Scan,
        after: Option<&WindowAt>,
        n: u32,
    ) -> Result<Option<WindowBatch>> {
        self.jit_off()?;
        let Some(decl) = self.type_decl(ty)? else {
            return Ok(None);
        };
        if !self.head {
            return Ok(None);
        }
        // A series the scan names exactly seeks the pair's rows alone: each
        // series' window under its prefix, walked one after another. The
        // pair's own index is enough; the order field needs no index of its
        // own for the walk.
        if scan.range.is_none()
            && let Some(seek) = self.series_seek(ty, &decl, &window.field, scan)?
        {
            let order = Order {
                field: seek.field.clone(),
                by: OrderBy::Value,
                dir: Direction::Asc,
            };
            let batch = engines::series_window_keys(
                &seek,
                window,
                after,
                n,
                |_i: usize, bounds: &engines::Window, from: Option<(&[u8], &str)>, n: u32| {
                    let rows = self.sorted_after(
                        ty,
                        &order,
                        &engines::Holders::All,
                        Some(bounds),
                        from,
                        n,
                    )?;
                    Ok::<Vec<(Vec<u8>, RecordKey)>, lakelands_api::error::Error>(
                        rows.into_iter().map(|(k, r)| (k, r.key)).collect(),
                    )
                },
            )?;
            return Ok(Some(batch));
        }
        if !self.sorted_fields(ty, Some(&decl))?.contains(&window.field) {
            return Ok(None);
        }
        let Some(text) = self.window_text(ty, Some(&decl), scan)? else {
            return Ok(None);
        };
        let (ty_name, field) = (ty.as_str().to_string(), window.field.as_str().to_string());
        let text_field: Option<String> = text.as_ref().map(|(f, _)| f.to_string());
        let texts: Option<Vec<String>> = text.as_ref().map(|(_, t)| t.clone());
        let after_sort: Option<Vec<u8>> = after.map(|a| a.sort_key.clone());
        let after_key: Option<String> = after.map(|a| a.key.to_string());
        let limit = i64::from(n);
        let mut walk = format!(
            "SELECT s.sort_key, s.key FROM {sorts} s \
             WHERE s.ty = $1 AND s.field = $2 AND s.sort_key >= $3 AND s.sort_key <= $4",
            sorts = self.names.t("sort_index"),
        );
        let mut next = 5;
        if after.is_some() {
            walk.push_str(&format!(
                " AND (s.sort_key > ${next} OR (s.sort_key = ${next} \
                 AND s.key COLLATE \"C\" > ${}))",
                next + 1
            ));
            next += 2;
        }
        walk.push_str(&format!(
            " ORDER BY s.sort_key, s.key COLLATE \"C\" LIMIT ${next}"
        ));
        let mut args: Vec<&(dyn ToSql + Sync)> = vec![&ty_name, &field, &window.lo, &window.hi];
        if after.is_some() {
            args.extend([&after_sort as &(dyn ToSql + Sync), &after_key]);
        }
        args.push(&limit);
        // The walk is the batch: a short one was the whole window, and
        // where it stopped is the last row it passed, whether that row
        // holds the text or not. The text is applied to the rows walked.
        let query = if let Some(texts) = &texts {
            args.push(&text_field);
            let (field_at, value_at) = (next + 1, next + 2);
            if texts.len() == 1 {
                args.push(&texts[0]);
                format!(
                    "SELECT w.sort_key, w.key, EXISTS (SELECT 1 FROM {text} t WHERE t.ty = $1 \
                     AND t.field = ${field_at} AND md5(t.value) = md5(${value_at}) \
                     AND t.key COLLATE \"C\" = w.key) FROM ({walk}) w \
                     ORDER BY w.sort_key, w.key COLLATE \"C\"",
                    text = self.names.t("text_index"),
                )
            } else {
                args.push(texts);
                format!(
                    // Several texts are sought by their `md5`, the form the
                    // index holds: a value compared directly cannot be an
                    // index condition and would read every holder of the
                    // field for each row walked.
                    "SELECT w.sort_key, w.key, EXISTS (SELECT 1 FROM {text} t WHERE t.ty = $1 \
                     AND t.field = ${field_at} AND md5(t.value) IN \
                     (SELECT md5(x) FROM unnest(${value_at}::text[]) x) \
                     AND t.key COLLATE \"C\" = w.key) FROM ({walk}) w \
                     ORDER BY w.sort_key, w.key COLLATE \"C\"",
                    text = self.names.t("text_index"),
                )
            }
        } else {
            format!(
                "SELECT w.sort_key, w.key, true FROM ({walk}) w \
                 ORDER BY w.sort_key, w.key COLLATE \"C\""
            )
        };
        let rows = self.db.query(&query, &args)?;
        engines::count_walk(rows.len());
        let rows: Vec<(Vec<u8>, String, bool)> = rows
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect();
        Ok(Some(WindowBatch {
            done: rows.len() < n as usize,
            after: rows.last().map(|(sort_key, key, _)| WindowAt {
                sort_key: sort_key.clone(),
                key: key.as_str().into(),
            }),
            keys: rows
                .into_iter()
                .filter(|(_, _, holds)| *holds)
                .map(|(_, key, _)| key.as_str().into())
                .collect(),
        }))
    }

    /// One round of the choice: the window's index rows counted to `l + 1`,
    /// and the other side, the text's holders or the type's rows, to four
    /// times the window's count. Index-only.
    fn window_sides(
        &mut self,
        ty: &TypeName,
        window: &engines::Window,
        scan: &Scan,
        l: u64,
    ) -> Result<Option<WindowSides>> {
        self.jit_off()?;
        let Some(decl) = self.type_decl(ty)? else {
            return Ok(None);
        };
        if !self.head {
            return Ok(None);
        }
        // The pair's window, and the other side, are its series' rows
        // counted under their prefixes; the order field needs no index of
        // its own.
        if scan.range.is_none()
            && let Some(seek) = self.series_seek(ty, &decl, &window.field, scan)?
        {
            let sides = engines::series_window_sides(&seek, window, l, |_, bounds, cap| {
                self.count_rows(ty, &seek.field, bounds, cap)
            })?;
            return Ok(Some(sides));
        }
        if !self.sorted_fields(ty, Some(&decl))?.contains(&window.field) {
            return Ok(None);
        }
        let Some(text) = self.window_text(ty, Some(&decl), scan)? else {
            return Ok(None);
        };
        let (ty_name, field) = (ty.as_str().to_string(), window.field.as_str().to_string());
        let sorts = self.names.t("sort_index");
        let text_index = self.names.t("text_index");
        // The window's side is the rows its road walks, the index's rows in
        // the window, whether the scan holds a text or not: the walk pays
        // for each of them and the probe only says which to read. A count
        // of the text's holders inside would price the road by its answer,
        // and take it where it walks the whole type.
        let inside = self.count_rows(ty, &window.field, window, l.saturating_add(1))?;
        let whole = inside <= l;
        let cap = i64::try_from(inside.saturating_mul(engines::WINDOW_RATIO)).unwrap_or(i64::MAX);
        let other = match &text {
            None => {
                let q = format!(
                    "SELECT COUNT(*) FROM (SELECT 1 FROM {sorts} \
                     WHERE ty = $1 AND field = $2 LIMIT $3) x"
                );
                let args: [&(dyn ToSql + Sync); 3] = [&ty_name, &field, &cap];
                self.counted(&q, &args)?
            }
            Some((text_field, texts)) if texts.len() == 1 => {
                let q = format!(
                    "SELECT COUNT(*) FROM (SELECT 1 FROM {text_index} \
                     WHERE ty = $1 AND field = $2 AND md5(value) = md5($3) LIMIT $4) x"
                );
                let args: [&(dyn ToSql + Sync); 4] =
                    [&ty_name, &text_field.as_str(), &texts[0], &cap];
                self.counted(&q, &args)?
            }
            Some((text_field, texts)) => {
                // Several texts are sought by their `md5`, the form the
                // index holds, so the count reads the index alone.
                let q = format!(
                    "SELECT COUNT(*) FROM (SELECT 1 FROM {text_index} \
                     WHERE ty = $1 AND field = $2 AND md5(value) IN \
                     (SELECT md5(x) FROM unnest($3::text[]) x) LIMIT $4) x"
                );
                let args: [&(dyn ToSql + Sync); 4] = [&ty_name, &text_field.as_str(), texts, &cap];
                self.counted(&q, &args)?
            }
        };
        engines::count_walk(inside as usize + other as usize);
        Ok(Some(WindowSides {
            inside,
            whole,
            other,
        }))
    }

    /// At most `n` holders of the scan's exact text in key order after
    /// `after`, each with whether its order row for `window.field` lies
    /// inside the window: the text index's rows, each joined to its order
    /// row, a holder with none outside.
    fn holders_inside(
        &mut self,
        ty: &TypeName,
        window: &engines::Window,
        scan: &Scan,
        after: Option<&RecordKey>,
        n: u32,
    ) -> Result<Option<HolderBatch>> {
        self.jit_off()?;
        let Some(decl) = self.type_decl(ty)? else {
            return Ok(None);
        };
        let Some(text) = self.window_text(ty, Some(&decl), scan)? else {
            return Ok(None);
        };
        let Some((text_field, texts)) = text else {
            return Ok(None);
        };
        if !self.head {
            return Ok(None);
        }
        let (ty_name, field) = (ty.as_str().to_string(), window.field.as_str().to_string());
        let text_field = text_field.to_string();
        let after_key: Option<String> = after.map(|a| a.to_string());
        let limit = i64::from(n);
        let mut query = format!(
            "SELECT t.key, s.sort_key FROM (SELECT t.key FROM {text_index} t \
             WHERE t.ty = $1 AND t.field = $2 AND ",
            text_index = self.names.t("text_index"),
        );
        if texts.len() == 1 {
            query.push_str("md5(t.value) = md5($3)");
        } else {
            // The `md5` form the index holds, as the count and the walk
            // seek several texts.
            query.push_str("md5(t.value) IN (SELECT md5(x) FROM unnest($3::text[]) x)");
        }
        let mut next = 4;
        if after.is_some() {
            query.push_str(&format!(" AND t.key COLLATE \"C\" > ${next}"));
            next += 1;
        }
        query.push_str(&format!(
            " ORDER BY t.key COLLATE \"C\" LIMIT ${next}) t \
             LEFT JOIN {sorts} s ON s.ty = $1 AND s.field = ${} AND s.key = t.key \
             ORDER BY t.key COLLATE \"C\"",
            next + 1,
            sorts = self.names.t("sort_index"),
        ));
        let mut args: Vec<&(dyn ToSql + Sync)> = vec![&ty_name, &text_field];
        if texts.len() == 1 {
            args.push(&texts[0]);
        } else {
            args.push(&texts);
        }
        if after.is_some() {
            args.push(&after_key);
        }
        args.push(&limit);
        args.push(&field);
        let rows = self.db.query(&query, &args)?;
        engines::count_walk(rows.len());
        let rows: Vec<(String, Option<Vec<u8>>)> =
            rows.iter().map(|r| (r.get(0), r.get(1))).collect();
        Ok(Some(HolderBatch {
            done: rows.len() < n as usize,
            after: rows.last().map(|(key, _)| key.as_str().into()),
            holders: rows
                .into_iter()
                .map(|(key, sort_key)| {
                    let inside = sort_key.is_some_and(|k| window.holds(&k));
                    (key.as_str().into(), inside)
                })
                .collect(),
        }))
    }

    /// At most `n` head records of a type without a row in the order index
    /// for `field`, in key order after `after`: those `holders` names.
    fn unsorted_after(
        &mut self,
        ty: &TypeName,
        field: &FieldName,
        holders: &engines::Holders<'_>,
        after: Option<&str>,
        n: u32,
    ) -> Result<Vec<StoredRecord>> {
        let limit = i64::from(n);
        let rows = if let Some((f, t)) = holders.text() {
            let query = unsorted_holding_sql(&self.tables(), after.is_some());
            let (ty, field) = (ty.as_str(), field.as_str());
            let args: [&(dyn ToSql + Sync); 6] = [&ty, &field, &limit, &f, &t, &after];
            let args = &args[..5 + usize::from(after.is_some())];
            self.db.records(self.names, &query, args)?
        } else {
            let from = after.map_or("", |_| "AND h.key > $4");
            let query = format!(
                "SELECT {RECORD} FROM {records} WHERE h.ty = $1 {from} \
                 AND NOT EXISTS (SELECT 1 FROM {sorted} s \
                 WHERE s.ty = h.ty AND s.field = $2 AND s.key = h.key) \
                 ORDER BY h.key LIMIT $3",
                sorted = self.names.t("sort_index"),
                records = projection::RECORDS.at_head(self.names),
            );
            let args: [&(dyn ToSql + Sync); 4] = [&ty.as_str(), &field.as_str(), &limit, &after];
            self.db.records(
                self.names,
                &query,
                &args[..3 + usize::from(after.is_some())],
            )?
        };
        // A range of the key index walks what it hands.
        engines::count_walk(rows.len());
        Ok(rows)
    }

    /// The keys of `ty` with a state put after the view's position, and
    /// their states there; `None` past `ceiling` states put. One range read
    /// into `records_since`: a state that held at the position and ended
    /// since ended where its key's next state was put.
    fn changed(&mut self, ty: &TypeName, ceiling: usize) -> Result<Option<engines::Changed>> {
        let records = self.names.t("records");
        let args: [&(dyn ToSql + Sync); 3] = [&ty.as_str(), &self.at, &(ceiling as i64 + 1)];
        let put: Vec<String> = self.db.column(
            &format!(
                "SELECT key FROM {records} WHERE ty = $1 AND since > $2 ORDER BY since LIMIT $3"
            ),
            &args,
        )?;
        let keys: BTreeSet<String> = put.iter().cloned().collect();
        if put.len() > ceiling {
            return Ok(None);
        }
        Ok(Some(engines::Changed {
            states: self.records_by_key(ty, keys.clone())?,
            keys: keys.into_iter().map(RecordKey::from).collect(),
        }))
    }

    /// Records of a type by their keys, at the view's position, in key
    /// order: one statement, however many keys, a seek for each.
    fn records_by_key(
        &mut self,
        ty: &TypeName,
        keys: BTreeSet<String>,
    ) -> Result<Vec<StoredRecord>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let keys: Vec<String> = keys.into_iter().collect();
        self.db.records(
            self.names,
            &records_by_key_sql(&self.names.t("records")),
            &[&ty.as_str(), &keys, &self.at],
        )
    }

    /// The states at the view's position of the records at the `keys` a
    /// type's text key makes and at their occurrences, in one statement.
    fn records_of_texts(
        &mut self,
        ty: &TypeName,
        keys: BTreeSet<String>,
    ) -> Result<Vec<StoredRecord>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let keys: Vec<String> = keys.into_iter().collect();
        self.db.records(
            self.names,
            &records_of_texts_sql(&self.names.t("records")),
            &[&ty.as_str(), &keys, &self.at],
        )
    }

    /// The type each verb, trigger and set declared at the view's
    /// position stands on, by its declaration's identity.
    fn stands(&mut self) -> Result<BTreeMap<String, TypeName>> {
        let kinds =
            "AND (ident LIKE 'verb %' OR ident LIKE 'trigger %' OR ident LIKE 'object_set %')";
        let rows = self.db.query(
            &format!(
                "SELECT state FROM {}",
                DECLARATIONS.in_force(self.names, 1, kinds)
            ),
            &[&self.at],
        )?;
        let mut out = BTreeMap::new();
        for r in rows {
            let d = decode::<Declared>(&r.get::<_, String>(0), "a declaration")?.declaration;
            let on = match &d {
                Declaration::Verb(v) => v.on.clone(),
                Declaration::Trigger(t) => t.on.clone(),
                Declaration::ObjectSet(s) => s.of.clone(),
                _ => continue,
            };
            out.insert(lakelands_core::engines::declaration_key(&d), on);
        }
        Ok(out)
    }

    /// The rows of the head's `edges` table whose `end` (`src` or `dst`)
    /// is a record of `ty` among `keys`: one statement for all of them.
    fn edge_rows(&mut self, end: &str, ty: &TypeName, keys: &[String]) -> Result<Vec<Edge>> {
        let query = format!(
            "SELECT src_ty, src_key, relation, dst_ty, dst_key FROM {} \
             WHERE {end}_ty = $1 AND {end}_key = ANY($2::text[])",
            self.names.t("edges")
        );
        Ok(self
            .db
            .query(&query, &[&ty.as_str(), &keys])?
            .iter()
            .map(|r| Edge {
                from: (r.get::<_, String>(0).into(), r.get::<_, String>(1).into()),
                relation: r.get::<_, String>(2).into(),
                to: (r.get::<_, String>(3).into(), r.get::<_, String>(4).into()),
                fields: Default::default(),
            })
            .collect())
    }

    /// Every type declared at the view's position.
    fn types(&mut self) -> Result<Vec<TypeDecl>> {
        let rows = self.db.query(
            &format!(
                "SELECT state FROM {} ORDER BY ident COLLATE \"C\"",
                DECLARATIONS.in_force(self.names, 1, "AND ident LIKE 'type %'")
            ),
            &[&self.at],
        )?;
        let mut out = Vec::new();
        for r in rows {
            out.extend(projection::declared_type(Some(r.get(0)))?);
        }
        Ok(out)
    }
}

impl ProjectionView for PgView<'_> {
    fn position(&self) -> Option<Position> {
        self.at
    }

    fn chosen(&self, ty: &TypeName) -> Result<Chosen> {
        self.read(Chosen::default(), |r| {
            projection::chosen_kept(r.db, r.names, ty)
        })
    }

    fn series(&self, ty: &TypeName) -> Result<SeriesState> {
        self.read(SeriesState::default(), |r| {
            projection::series_of(r.db, r.names, ty)
        })
    }

    fn declarations(&self) -> Result<Vec<Declared>> {
        self.read(Vec::new(), |r| {
            r.db.query(
                &format!(
                    "SELECT state FROM {} ORDER BY ident COLLATE \"C\"",
                    DECLARATIONS.in_force(r.names, 1, "")
                ),
                &[&r.at],
            )?
            .iter()
            .map(|row| decode(&row.get::<_, String>(0), "a declaration"))
            .collect()
        })
    }

    fn replaced(&self, from: Position, to: Position) -> Result<Option<Vec<Declared>>> {
        self.read(Some(Vec::new()), |r| {
            // Each state declared again in `(from, to]`, by the one before
            // it under the same name.
            let (from, to) = (from.0 as i64, (to.0 as i64).min(r.at));
            r.db.query(
                &format!(
                    "SELECT p.state FROM {t} n CROSS JOIN LATERAL (SELECT state FROM {t} p \
                     WHERE p.ident = n.ident AND p.since < n.since ORDER BY p.since DESC LIMIT 1) p \
                     WHERE n.since > $1 AND n.since <= $2",
                    t = r.names.t("declarations")
                ),
                &[&from, &to],
            )?
            .iter()
            .map(|row| decode(&row.get::<_, String>(0), "a declaration"))
            .collect::<Result<_>>()
            .map(Some)
        })
    }

    fn get(&self, ty: &TypeName, key: &RecordKey) -> Result<Option<StoredRecord>> {
        self.single(None, |r| r.record(ty, key))
    }

    fn order(&self, name: &TypeName, key: &RecordKey) -> Result<Option<Vec<u8>>> {
        self.single(None, |r| {
            let row = r.db.query_opt(
                &format!(
                    "SELECT entry FROM {} WHERE name = $1 AND key = $2",
                    r.names.t("view_order")
                ),
                &[&name.as_str(), &key.as_str()],
            )?;
            Ok(row.map(|row| row.get::<_, Vec<u8>>(0)))
        })
    }

    fn order_page(
        &self,
        name: &TypeName,
        after: Option<&RecordKey>,
        n: u32,
    ) -> Result<Vec<(RecordKey, Vec<u8>)>> {
        self.single(Vec::new(), |r| {
            let after = after.map(RecordKey::as_str).unwrap_or("");
            let rows = r.db.query(
                &format!(
                    "SELECT key, entry FROM {} WHERE name = $1 AND key > $2 \
                     ORDER BY key LIMIT $3",
                    r.names.t("view_order")
                ),
                &[&name.as_str(), &after, &(n as i64)],
            )?;
            Ok(rows
                .iter()
                .map(|row| {
                    let key = row.get::<_, String>(0);
                    (RecordKey::from(key), row.get::<_, Vec<u8>>(1))
                })
                .collect())
        })
    }

    fn get_many(&self, ty: &TypeName, keys: &[RecordKey]) -> Result<Vec<StoredRecord>> {
        self.single(Vec::new(), |r| {
            r.records_by_key(ty, keys.iter().map(|k| k.to_string()).collect())
        })
    }

    fn unvectored(
        &self,
        ty: &TypeName,
        fields: &[FieldName],
        after: Option<&RecordKey>,
        n: u32,
    ) -> Result<Vec<RecordKey>> {
        if fields.is_empty() {
            return Ok(Vec::new());
        }
        if is_kept_name(ty) || engines::vectors_in_place(ty) {
            return lakelands_api::engine::unvectored_by_scan(self, ty, fields, after, n);
        }
        self.read(Vec::new(), |r| {
            let (name, after) = (ty.as_str(), after.map_or("", RecordKey::as_str));
            let fields: Vec<&str> = fields.iter().map(FieldName::as_str).collect();
            let limit = i64::from(n);
            let sql = unvectored_sql(&r.names.t("records"), &r.names.t("vectors"), r.head);
            let at = r.at;
            let mut args: Vec<&(dyn ToSql + Sync)> = vec![&name, &after, &limit, &fields];
            if !r.head {
                args.push(&at);
            }
            let keys: Vec<String> = r.db.column(&sql, &args)?;
            Ok(keys.into_iter().map(RecordKey::from).collect())
        })
    }

    fn count(&self, ty: &TypeName, scan: &Scan) -> Result<u64> {
        self.read(0, |r| {
            // At the head, and of a kept name at any position, a count that
            // selects by the flags alone is the projection's `COUNT(*)`; any
            // other is counted batch by batch.
            let counted = r.head || is_kept_name(ty);
            if counted
                && scan.filter.is_none()
                && scan.equal.is_empty()
                && scan.equal_any.is_empty()
                && scan.valid_at.is_none()
                && (scan.range.is_none() || is_kept_name(ty))
            {
                return r.count_in_force(ty, scan.retired, scan.restricted, scan.range.as_ref());
            }
            // A count that must hold a text in a text key reads the records
            // at the keys it makes; at the head, one that must hold another
            // text reads the records holding it, not the type. A kept name's
            // interval seeks the key-ordered road instead: a text lookup
            // would read the keys holding the text and walk past its bound.
            let decl = r.type_decl(ty)?;
            if scan.range.is_none()
                && let Some(keys) = engines::key_lookup(decl.as_ref(), scan)
            {
                let records = r.records_of_texts(ty, keys)?;
                return Ok(engines::count_of(decl.as_ref(), &records, scan));
            }
            let looked = r.looked(ty, decl.as_ref())?;
            let kept = |f: &FieldName| looked.as_ref().is_none_or(|l| l.contains(f));
            let kind = |f: &FieldName| {
                decl.as_ref()
                    .and_then(|d| engines::field_kind(d, f))
                    .copied()
            };
            // A text narrowing is the storage's own: a JSON number is not
            // the token the lookup keeps for it.
            let text = |f: &FieldName| engines::text_kind(kind(f));
            let lookup = engines::text_lookups(scan, &kept, &kind)
                .filter(|_| r.head && scan.range.is_none());
            let (narrow, mut held) = (engines::text_lookup(scan, &|_| true, &text), None);
            engines::count_in_key_order(decl.as_ref(), scan, |after, n| {
                r.in_key_order(
                    ty,
                    (&lookup, &narrow),
                    &mut held,
                    after,
                    scan.range.as_ref(),
                    n,
                )
            })
        })
    }

    fn window_keys(
        &self,
        ty: &TypeName,
        window: &engines::Window,
        scan: &Scan,
        after: Option<&WindowAt>,
        n: u32,
    ) -> Result<Option<WindowBatch>> {
        self.read(None, |r| r.window_keys(ty, window, scan, after, n))
    }

    fn window_sides(
        &self,
        ty: &TypeName,
        window: &engines::Window,
        scan: &Scan,
        l: u64,
    ) -> Result<Option<WindowSides>> {
        self.read(None, |r| r.window_sides(ty, window, scan, l))
    }

    fn holders_inside(
        &self,
        ty: &TypeName,
        window: &engines::Window,
        scan: &Scan,
        after: Option<&RecordKey>,
        n: u32,
    ) -> Result<Option<HolderBatch>> {
        self.read(None, |r| r.holders_inside(ty, window, scan, after, n))
    }

    fn scan(&self, ty: &TypeName, scan: &Scan) -> Result<Vec<StoredRecord>> {
        self.read(Vec::new(), |r| {
            let decl = r.type_decl(ty)?;
            // A kept name's interval seeks the key-ordered road; a text
            // lookup would read the keys holding the text and walk past its
            // bound.
            if scan.range.is_none()
                && let Some(keys) = engines::key_lookup(decl.as_ref(), scan)
            {
                let records = r.records_of_texts(ty, keys)?;
                return Ok(engines::scan(decl.as_ref(), &records, scan));
            }
            let looked = r.looked(ty, decl.as_ref())?;
            let kept = |f: &FieldName| looked.as_ref().is_none_or(|l| l.contains(f));
            let kind = |f: &FieldName| decl.as_ref().and_then(|d| engines::field_kind(d, f)).copied();
            let text = |f: &FieldName| engines::text_kind(kind(f));
            let lookup = engines::text_lookup(scan, &kept, &kind).filter(|_| r.head);
            // A kept name orders its rows by its view's kinds.
            let order = match engines::kept_view(ty) {
                Some(view) => r.type_decl(&view)?,
                None => None,
            };
            let order = order.as_ref().or(decl.as_ref());
            // Ordered by the key alone, the page is read from `after` in
            // key order and stops when it is full: at the head, with a text
            // the scan must hold, from the records holding it.
            if scan.order_by.is_empty() {
                let lookup = engines::text_lookups(scan, &kept, &kind)
                    .filter(|_| r.head && scan.range.is_none());
                let (narrow, mut held) = (engines::text_lookup(scan, &|_| true, &text), None);
                return engines::scan_in_key_order(decl.as_ref(), scan, |after, n| {
                    let range = scan.range.as_ref();
                    let rows = r.in_key_order(ty, (&lookup, &narrow), &mut held, after, range, n)?;
                    // A range of the key index walks what it hands.
                    engines::count_walk(rows.len());
                    Ok(rows)
                });
            }
            // A series the scan names exactly reads the pair's rows alone,
            // each series' window under its prefix: the pair's own index
            // answers the field's order, whether or not the order field has
            // an index of its own.
            if r.head
                && scan.range.is_none()
                && let Some(decl) = decl.as_ref()
                && let Some(first) = scan.order_by.first().filter(|o| o.by == OrderBy::Value)
                && let Some(seek) = r.series_seek(ty, decl, &first.field, scan)?
            {
                return r.scan_series(ty, decl, scan, &seek, first);
            }
            let sorted = r.sorted_fields(ty, decl.as_ref())?;
            let records = match engines::by_order_index(&sorted, scan) {
                // Ordered by a field the lake indexes, the page is read in
                // the order index's order and stops when it is full: at the
                // head, with a text the scan must hold, of the records
                // holding it; at an earlier position, the head's index with
                // the keys changed since, and past the ceiling the sort.
                Some(first) => {
                    let (changed, holders) = if r.head {
                        let holders = engines::Holders::of(lookup.as_ref(), |f, t, n| {
                            r.holders(ty, f, t, n)
                        })?;
                        (None, holders)
                    } else {
                        let ceiling = engines::changed_ceiling(scan.limit);
                        let Some(changed) = r.changed(ty, ceiling)? else {
                            let records = r.records(ty)?;
                            return Ok(engines::scan(order, &records, scan));
                        };
                        (Some(changed), engines::Holders::All)
                    };
                    // A filter that bounds the page's own order field
                    // narrows the index to its window; the rulebook still
                    // admits each row, and no record without a value can
                    // be admitted, so the walk past the index has no tail.
                    let window = order
                        .filter(|_| changed.is_none())
                        .and_then(|d| engines::field_kind(d, &first.field))
                        .zip(scan.filter.as_ref())
                        .and_then(|(kind, filter)| engines::window(filter, &first.field, kind));
                    let r = std::cell::RefCell::new(r);
                    // Under a text few hold, a page that asks for many
                    // batches reads the later ones from one cursor.
                    let mut few = Few::default();
                    let sorted = |from: Option<(&[u8], &str)>, n| match holders {
                        engines::Holders::Few(..) => r.borrow_mut().few_after(
                            ty,
                            first,
                            &holders,
                            window.as_ref(),
                            &mut few,
                            from,
                            n,
                        ),
                        _ => r.borrow_mut().sorted_after(
                            ty,
                            first,
                            &holders,
                            window.as_ref(),
                            from,
                            n,
                        ),
                    };
                    let missing = |after: Option<&str>, n| {
                        r.borrow_mut()
                            .unsorted_after(ty, &first.field, &holders, after, n)
                    };
                    return match &changed {
                        None if window.is_some() => engines::scan_in_field_order(
                            order,
                            scan,
                            sorted,
                            |_, _| Ok(Vec::new()),
                        ),
                        None => {
                            engines::scan_in_field_order(order, scan, sorted, missing)
                        }
                        Some(c) => {
                            engines::scan_in_field_order_at(order, scan, c, sorted, missing)
                        }
                    };
                }
                // In a field the lake does not index, every record holding
                // the text, or the type, is read and sorted.
                None => match &lookup {
                    Some((field, text)) => {
                        let query = format!(
                            "SELECT key FROM {} WHERE ty = $1 AND field = $2 AND md5(value) = md5($3)",
                            r.names.t("text_index")
                        );
                        let keys =
                            r.db.column(&query, &[&ty.as_str(), &field.as_str(), text])?;
                        r.records_by_key(ty, keys)?
                    }
                    None => r.records(ty)?,
                },
            };
            Ok(engines::scan(order, &records, scan))
        })
    }

    fn edges(
        &self,
        ty: &TypeName,
        keys: &[RecordKey],
        relation: Option<&RelationName>,
        walk: Walk,
    ) -> Result<Vec<Vec<Edge>>> {
        // One read transaction for all the keys, each of its reads one
        // statement for all of them (lakelands#227).
        self.read(vec![Vec::new(); keys.len()], |r| {
            let out = matches!(walk, Walk::Out | Walk::Both);
            let inn = matches!(walk, Walk::In | Walk::Both);
            let mut index: BTreeMap<&str, Vec<usize>> = Default::default();
            for (i, k) in keys.iter().enumerate() {
                index.entry(k.as_str()).or_default().push(i);
            }
            let names: Vec<String> = index.keys().map(|k| (*k).to_owned()).collect();
            let mut all = vec![Vec::new(); keys.len()];
            let give = |all: &mut Vec<Vec<Edge>>, at: &str, e: &Edge| {
                for &i in index.get(at).into_iter().flatten() {
                    all[i].push(e.clone());
                }
            };
            let types = r.types()?;
            if r.head {
                let wanted = |e: &Edge| relation.is_none_or(|want| *want == e.relation);
                if out {
                    for e in r.edge_rows("src", ty, &names)?.iter().filter(|e| wanted(e)) {
                        give(&mut all, e.from.1.as_str(), e);
                    }
                }
                if inn {
                    for e in r.edge_rows("dst", ty, &names)?.iter().filter(|e| wanted(e)) {
                        give(&mut all, e.to.1.as_str(), e);
                    }
                }
            } else {
                if out && let Some(decl) = r.type_decl(ty)? {
                    for record in r.records_by_key(ty, names.iter().cloned().collect())? {
                        for e in engines::links_of(&decl, &record, relation) {
                            give(&mut all, record.key.as_str(), &e);
                        }
                    }
                }
                if inn {
                    // The declaring types' records at the position, read
                    // once for the page, not once per key.
                    let mut read: BTreeMap<TypeName, Vec<StoredRecord>> = Default::default();
                    for key in index.keys() {
                        let key = RecordKey::from(*key);
                        let into = engines::in_links(ty, &key, relation, &types, |name| {
                            if !read.contains_key(name) {
                                read.insert(name.clone(), r.records(name)?);
                            }
                            Ok::<_, lakelands_api::Error>(read[name].clone())
                        })?;
                        for e in into {
                            give(&mut all, key.as_str(), &e);
                        }
                    }
                }
            }
            // Relations carried by link records: the link records whose end
            // is one of the records. At the head the exact-text index finds
            // them; at an earlier position the link type's records there are
            // read. The rulebook decides which count.
            let head = r.head;
            let text_index = r.names.t("text_index");
            let linked = lakelands_core::links::link_edges(
                ty,
                keys,
                relation,
                walk,
                &types,
                |lt, field, ks| {
                    if head {
                        let values: Vec<String> = ks.iter().map(|k| k.to_string()).collect();
                        let query = format!(
                            "SELECT key FROM {text_index} WHERE ty = $1 AND field = $2 \
                             AND value = ANY($3::text[])"
                        );
                        let found = r.db.column(&query, &[&lt.as_str(), &field, &values])?;
                        r.records_by_key(lt, found)
                    } else {
                        // The link type at the position, whole: the rulebook
                        // keeps the links whose end a record is.
                        r.records(lt)
                    }
                },
            )?;
            for (edges, linked) in all.iter_mut().zip(linked) {
                edges.extend(linked);
                engines::order_edges(edges);
            }
            Ok(all)
        })
    }

    fn proposals(&self, filter: &ProposalFilter) -> Result<Vec<Proposal>> {
        self.read(Vec::new(), |r| {
            let all: Vec<Proposal> =
                r.db.query(
                    &format!("SELECT state FROM {}", PROPOSALS.in_force(r.names, 1, "")),
                    &[&r.at],
                )?
                .iter()
                .map(|row| decode(&row.get::<_, String>(0), "a proposal"))
                .collect::<Result<_>>()?;
            let stands = r.stands()?;
            Ok(engines::proposals(&all, filter, |i| stands.get(i).cloned()))
        })
    }

    fn proposals_before(
        &self,
        filter: &ProposalFilter,
        before: Option<Position>,
    ) -> Result<Option<Vec<Proposal>>> {
        let (state, before, limit) = lakelands_core::engines::proposals_asked(filter, before);
        self.read(Some(Vec::new()), |r| {
            // Each proposal's state in force at the view: no later one by
            // its position. By the index on the state's position.
            r.db.query(
                &format!(
                    "SELECT p.state FROM {t} p WHERE p.since <= $1 \
                     AND NOT EXISTS (SELECT 1 FROM {t} q WHERE q.id = p.id AND q.since > p.since AND q.since <= $1) \
                     AND ($2::text IS NULL OR (p.state::jsonb ->> 'state') = $2) \
                     AND ((p.state::jsonb ->> 'position')::int8) < $3 \
                     ORDER BY ((p.state::jsonb ->> 'position')::int8) DESC LIMIT $4",
                    t = r.names.t(PROPOSALS.table)
                ),
                &[&r.at, &state, &before, &limit],
            )?
            .iter()
            .map(|row| decode(&row.get::<_, String>(0), "a proposal"))
            .collect::<Result<_>>()
            .map(Some)
        })
    }

    fn quarantined(&self, filter: &QuarantineFilter) -> Result<Vec<Quarantined>> {
        let open = filter.state.map(|s| s == QuarantineState::Open);
        let after = filter.after.as_ref();
        let limit = filter.limit.map(i64::from);
        let (source, delivery) = (
            filter.source.as_ref().map(|s| s.as_str()),
            filter.delivery.as_ref().map(|d| d.as_str()),
        );
        let ix = filter.index.map(|i| i.to_string());
        let (ty, key) = (
            filter.ty.as_ref().map(|t| t.as_str()),
            filter.key.as_ref().map(|k| k.as_str()),
        );
        let after = after.map(|a| (a.source.as_str(), a.delivery.as_str(), a.index as i64));
        let (a_source, a_delivery, a_ix) =
            (after.map(|a| a.0), after.map(|a| a.1), after.map(|a| a.2));
        self.read(Vec::new(), |r| {
            let rows: Vec<Quarantined> =
                r.db.query(
                    &format!(
                        "SELECT state FROM {} \
                         WHERE ($5::text IS NULL OR (state::jsonb ->> 'type') = $5) \
                         AND ($6::text IS NULL OR (state::jsonb ->> 'key') = $6) \
                         AND ($7::bool IS NULL OR ((state::jsonb -> 'closed') IS NULL) = $7) \
                         AND ($8::text IS NULL OR (source, delivery, ix::int8) > ($8, $9, $10)) \
                         ORDER BY source, delivery, ix::int8 LIMIT $11",
                        QUARANTINED.in_force(
                            r.names,
                            1,
                            "AND ($2::text IS NULL OR source = $2) \
                             AND ($3::text IS NULL OR delivery = $3) \
                             AND ($4::text IS NULL OR ix = $4)"
                        )
                    ),
                    &[
                        &r.at,
                        &source,
                        &delivery,
                        &ix,
                        &ty,
                        &key,
                        &open,
                        &a_source,
                        &a_delivery,
                        &a_ix,
                        &limit,
                    ],
                )?
                .iter()
                .map(|row| decode(&row.get::<_, String>(0), "a quarantined record"))
                .collect::<Result<_>>()?;
            Ok(filter.answer(rows))
        })
    }

    fn is_member(&self, set: &str, ty: &TypeName, key: &RecordKey) -> Result<bool> {
        self.single(false, |r| {
            Ok(r.db
                .query_opt(
                    &format!(
                        "SELECT state FROM {} WHERE object_set = $1 AND ty = $2 AND key = $3 \
                         AND since <= $4 ORDER BY since DESC LIMIT 1",
                        r.names.t("members"),
                    ),
                    &[&set, &ty.as_str(), &key.as_str(), &r.at],
                )?
                .is_some_and(|row| row.get::<_, bool>(0)))
        })
    }

    fn members(&self, set: &str, ty: &TypeName) -> Result<BTreeSet<RecordKey>> {
        self.single(BTreeSet::new(), |r| {
            let rows = r.db.query(
                &format!(
                    "SELECT key FROM {} WHERE state",
                    MEMBERS.in_force(r.names, 3, "AND object_set = $1 AND ty = $2")
                ),
                &[&set, &ty.as_str(), &r.at],
            )?;
            Ok(rows
                .iter()
                .map(|row| RecordKey::from(row.get::<_, String>(0)))
                .collect())
        })
    }

    fn matching(
        &self,
        filter: &FeedFilter,
        from: Position,
        through: Position,
        limit: u32,
    ) -> Result<Matched> {
        let to = feed::decides_through(filter, from, through);
        // `routes` and the folded marker are read in one transaction, under
        // the lock that holds a `clear` back (module doc).
        self.read_locked(Some("routes"), feed::undecided(), |r| {
            let folded = r.folded.map(|f| Position(f as u64));
            let Some(last) = feed::last_decided(from, to.min(Position(r.at as u64)), folded) else {
                return Ok(feed::undecided());
            };
            let kinds: Vec<i32> = (filter.kinds.iter())
                .filter_map(|k| engines::kind_code(k).map(|c| c as i32))
                .collect();
            let types = name_ids(r, filter.types.iter().map(TypeName::as_str))?;
            let keys: Vec<String> = filter.keys.iter().map(|k| k.as_str().to_owned()).collect();
            // A list none of whose names a route can hold matches nothing.
            if (kinds.is_empty() && !filter.kinds.is_empty())
                || (types.is_empty() && !filter.types.is_empty())
            {
                return Ok(feed::merged([vec![]], limit, last));
            }
            let (by, values): (_, &(dyn ToSql + Sync)) = match feed::seek(filter) {
                Some(Seek::Keys(_)) => (Some("key"), &keys),
                Some(Seek::Types(_)) => (Some("ty"), &types),
                Some(Seek::Kinds(_)) => (Some("kind"), &kinds),
                None => (None, &kinds),
            };
            let (from, last_at, n) = (from.0 as i64, last.0 as i64, i64::from(limit.max(1)));
            let query = projection::routes_sql(r.names, by);
            let rows = (r.db).query(
                &query,
                &[values, &from, &last_at, &n, &kinds, &types, &keys],
            )?;
            let positions = rows.iter().map(|row| Position(row.get::<_, i64>(0) as u64));
            Ok(feed::merged([positions.collect()], limit, last))
        })
    }

    fn of_source(
        &self,
        source: &SourceId,
        from: Position,
        through: Position,
        limit: u32,
    ) -> Result<Matched> {
        self.read_locked(Some("routes"), feed::undecided(), |r| {
            let folded = r.folded.map(|f| Position(f as u64));
            let to = through.min(Position(r.at as u64));
            let Some(last) = feed::last_decided(from, to, folded) else {
                return Ok(feed::undecided());
            };
            let values = name_ids(r, [source.as_str()])?;
            if values.is_empty() {
                return Ok(feed::merged([vec![]], limit, last));
            }
            let (none, no_keys) = (Vec::<i32>::new(), Vec::<String>::new());
            let (from, last_at, n) = (from.0 as i64, last.0 as i64, i64::from(limit.max(1)));
            let query = projection::routes_sql(r.names, Some("source"));
            let args: [&(dyn ToSql + Sync); 7] =
                [&values, &from, &last_at, &n, &none, &none, &no_keys];
            let rows = (r.db).query(&query, &args)?;
            let positions = rows.iter().map(|row| Position(row.get::<_, i64>(0) as u64));
            Ok(feed::merged([positions.collect()], limit, last))
        })
    }

    fn applied(&self, id: &EventId) -> Result<Option<Position>> {
        Ok(self.applied_many(std::slice::from_ref(id))?.remove(0))
    }

    fn applied_many(&self, ids: &[EventId]) -> Result<Vec<Option<Position>>> {
        // One statement for every id: a round trip an id is most of an
        // ingest window's time on a server. The `ids` table's key answers
        // it: the least position holding the id, at or before the
        // view's and no further than the projection had folded in the
        // same snapshot, so none after a `clear` until the refold reaches
        // it. An id not of its form is held by no log this build keeps.
        let all: Vec<&str> = ids
            .iter()
            .filter(|id| id.of_form())
            .map(|id| id.0.as_str())
            .collect();
        self.single(vec![None; ids.len()], |r| {
            let query = format!(
                "SELECT i, (SELECT min(at) FROM {ids} WHERE id = {id} AND at <= \
                 least($2, coalesce((SELECT n FROM {meta} WHERE k = 'folded'), -1))) \
                 FROM unnest($1::text[]) AS i",
                ids = r.names.t("ids"),
                id = Names::kept("i"),
                meta = r.names.t("meta"),
            );
            let rows = r.db.query(&query, &[&all, &r.at])?;
            let held: BTreeMap<String, i64> = (rows.iter())
                .filter_map(|row| Some((row.get(0), row.get::<_, Option<i64>>(1)?)))
                .collect();
            let at = |id: &EventId| held.get(&id.0).map(|p| Position(*p as u64));
            Ok(ids.iter().map(at).collect())
        })
    }

    fn output(&self, seam: &str, input: &Digest) -> Result<Option<(Position, Value)>> {
        if seam == engines::UNTOLD && *input == Digest::zero() {
            return Ok(self.untold.clone().map(|v| (Position::GENESIS, v)));
        }
        self.single(None, |r| {
            r.db.query_opt(
                &output_sql(&r.names.t("outputs")),
                &[&seam, &input.0, &r.at],
            )?
            .map(|row| {
                let since = Position(row.get::<_, i64>(0) as u64);
                let state = row.get::<_, String>(1);
                let value = match row.get::<_, Option<Vec<u8>>>(2) {
                    Some(bytes) => vector_blob_value(&bytes),
                    // A cold output: its value went, the log holds it.
                    None if state == lakelands_core::log::OUTPUT_IN_LOG => {
                        crate::log::output_at(r.db, r.names, since)?
                            .ok_or_else(|| damaged(Part::Log, Some(since), Flaw::Disagrees))?
                    }
                    None => decode(&state, "an output")?,
                };
                Ok((since, value))
            })
            .transpose()
        })
    }

    fn unused_bases(&self) -> Result<Vec<u64>> {
        self.single(Vec::new(), |r| {
            let sql = format!(
                "SELECT b.id FROM {} b WHERE NOT EXISTS (SELECT 1 FROM {} r \
                 WHERE r.state::jsonb -> 'base' = to_jsonb(b.id)) ORDER BY b.id",
                r.names.t("bases"),
                r.names.t("records")
            );
            let rows = r.db.query(&sql, &[])?;
            Ok(rows.iter().map(|row| row.get::<_, i64>(0) as u64).collect())
        })
    }

    fn thinned_acts(&self, ty: &TypeName) -> Result<Vec<ThinnedAct>> {
        // Read at the head in every read, oldest first by the position
        // each act began at.
        self.read(Vec::new(), |r| {
            let query = format!(
                "SELECT ty, \"by\", \"before\", through, gone FROM {} \
                 WHERE ty = $1 ORDER BY at, \"by\", \"before\"",
                r.names.t("thinned_types")
            );
            let rows = r.db.query(&query, &[&ty.as_str()])?;
            Ok(rows
                .iter()
                .map(|row| ThinnedAct {
                    ty: TypeName::from(row.get::<_, String>(0).as_str()),
                    by: FieldName::from(row.get::<_, String>(1).as_str()),
                    before: Timestamp(row.get::<_, i64>(2)),
                    through: Position(row.get::<_, i64>(3) as u64),
                    gone: row.get::<_, i64>(4) as u64,
                })
                .collect())
        })
    }

    fn thinned_at(&self, ty: &TypeName, key: &RecordKey) -> Result<Option<Timestamp>> {
        self.read(None, |r| {
            let query = format!(
                "SELECT \"before\" FROM {} WHERE ty = $1 AND key = $2",
                r.names.t("thinned")
            );
            Ok(r.db
                .query_opt(&query, &[&ty.as_str(), &key.as_str()])?
                .map(|row| Timestamp(row.get::<_, i64>(0))))
        })
    }
}
