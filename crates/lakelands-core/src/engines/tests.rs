use super::*;
use crate::tests::{order, stored_record, type_decl};
use lakelands_api::ontology::FieldDecl;
use serde_json::json;

#[test]
fn numbers_compare_numerically_even_as_text() {
    assert_eq!(cmp_values(&json!(9), &json!("10")), Ordering::Less);
    assert_eq!(cmp_values(&json!("1.0"), &json!(1)), Ordering::Equal);
    assert_eq!(cmp_values(&json!(2.5), &json!(-3)), Ordering::Greater);
}

/// Values of every kind the rulebook ranks, with equal values written
/// differently: scales, numbers as text, one instant in two offsets,
/// JSON a float and an integer print the same in.
fn sort_corpus() -> Vec<serde_json::Value> {
    let mut values = vec![
        json!(0),
        json!(0.0),
        json!("0"),
        json!("-0.00"),
        json!(1),
        json!(1.0),
        json!("1.00"),
        json!("1"),
        json!(-1),
        json!(-1.5),
        json!("-1.55"),
        json!(-10),
        json!(10),
        json!(100),
        json!("100.5"),
        json!(0.001),
        json!("0.0010"),
        json!(1e20),
        json!(-1e-20),
        json!(1e300),
        json!(2.5),
        json!("-3"),
        json!("79228162514264337593543950335"),
        json!("-0.0000000000000000000000000001"),
        json!("2026-01-01"),
        json!("2026-01-01T00:00:00Z"),
        json!("2026-01-01T01:00:00+01:00"),
        json!("2025-12-31T23:59:59.999999Z"),
        json!("1969-07-20T20:17:00Z"),
        json!("abc"),
        json!("Abc"),
        json!("ab"),
        json!("ä"),
        json!(""),
        json!(" "),
        json!("1e3"),
        json!(format!("{}b", "long prefix ".repeat(4))),
        json!(format!("{}a", "long prefix ".repeat(4))),
        json!(format!("{}c", "long prefix ".repeat(4))),
        json!("long prefix ".repeat(4)),
        json!(false),
        json!(true),
        json!({"a": 1}),
        json!({"a": 1.0}),
        json!([1, 2]),
        json!([]),
        json!(null),
    ];
    // Decimals of many scales and both signs, as numbers and as text.
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..300 {
        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let mantissa = (x >> 20) % 2_000_001;
        let scale = (x >> 8) % 7;
        let sign = if x & 1 == 0 { "" } else { "-" };
        let text = format!(
            "{sign}{}.{:0>width$}",
            mantissa / 10u64.pow(scale as u32),
            mantissa % 10u64.pow(scale as u32),
            width = scale as usize
        );
        let text = text.trim_end_matches('.').to_owned();
        values.push(json!(text));
        if let Ok(n) = text.parse::<f64>() {
            values.push(json!(n));
        }
    }
    values
}

#[test]
fn sort_keys_order_as_cmp_values_and_are_equal_where_it_is() {
    let values = sort_corpus();
    for a in &values {
        for b in &values {
            assert_eq!(
                sort_key(a).cmp(&sort_key(b)),
                cmp_values(a, b),
                "the sort keys of {a} and {b} order them otherwise than cmp_values"
            );
        }
    }
}

#[test]
fn a_scan_sorted_by_keys_answers_what_cmp_places_orders() {
    let records: Vec<StoredRecord> = sort_corpus()
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            stored_record(
                "t",
                format!("k{:04}", (i * 37) % 1000),
                [(FieldName::from("v"), v)].into_iter().collect(),
                1,
            )
        })
        .collect();
    for dir in [Direction::Asc, Direction::Desc] {
        let order_by = vec![order("v", OrderBy::Value, dir)];
        let mut expected: Vec<&StoredRecord> = records.iter().collect();
        expected.sort_by(|a, b| {
            cmp_places(
                &Place::of(a, &order_by, None),
                &Place::of(b, &order_by, None),
                &order_by,
            )
        });
        let got = scan(
            None,
            &records,
            &Scan {
                order_by: order_by.clone(),
                limit: u32::MAX,
                ..Default::default()
            },
        );
        let keys = |rows: Vec<&StoredRecord>| -> Vec<String> {
            rows.into_iter().map(|r| r.key.to_string()).collect()
        };
        assert_eq!(keys(got.iter().collect()), keys(expected), "{dir:?}");
    }
}

/// Walks `scan` page by page through [`scan_in_field_order`] over an
/// index of `records` kept in a vector, continuing after each page's last
/// row; with `changed`, through [`scan_in_field_order_at`], `records`
/// being the head.
fn walk_by_index(
    decl: &TypeDecl,
    records: &[StoredRecord],
    changed: Option<&Changed>,
    scan: &Scan,
) -> Vec<String> {
    let first = &scan.order_by[0];
    let mut index: Vec<(Vec<u8>, &StoredRecord)> = records
        .iter()
        .filter_map(|r| {
            order_rows(
                &sorted_fields(&decl.name, decl, Some(&json!(["v", "w"]))),
                Some(decl),
                r,
            )
            .into_iter()
            .find(|(f, _)| **f == first.field)
            .map(|(_, k)| (k, r))
        })
        .collect();
    index.sort_by(|a, b| match first.dir {
        Direction::Asc => (&a.0, &a.1.key).cmp(&(&b.0, &b.1.key)),
        Direction::Desc => b.0.cmp(&a.0).then(a.1.key.cmp(&b.1.key)),
    });
    let position = |k: &[u8], key: &str| -> (Vec<u8>, String) { (k.to_vec(), key.to_owned()) };
    let past = |row: &(Vec<u8>, &StoredRecord), from: &(Vec<u8>, String)| match first.dir {
        Direction::Asc => position(&row.0, row.1.key.as_str()) > *from,
        Direction::Desc => {
            row.0 < from.0 || (row.0 == from.0 && row.1.key.as_str() > from.1.as_str())
        }
    };
    let mut missing: Vec<&StoredRecord> = records
        .iter()
        .filter(|r| r.fields.get(&first.field).is_none_or(|v| v.is_null()))
        .collect();
    missing.sort_by(|a, b| a.key.cmp(&b.key));
    let mut keys = Vec::new();
    let mut page = scan.clone();
    loop {
        let sorted = |from: Option<(&[u8], &str)>, n: u32| {
            let from = from.map(|(k, r)| position(k, r));
            Ok(index
                .iter()
                .filter(|row| from.as_ref().is_none_or(|f| past(row, f)))
                .take(n as usize)
                .map(|(k, r)| (k.clone(), (*r).clone()))
                .collect())
        };
        let unsorted = |after: Option<&str>, n: u32| {
            Ok(missing
                .iter()
                .filter(|r| after.is_none_or(|a| r.key.as_str() > a))
                .take(n as usize)
                .map(|r| (*r).clone())
                .collect())
        };
        let rows: Vec<StoredRecord> = match changed {
            None => scan_in_field_order::<()>(Some(decl), &page, sorted, unsorted),
            Some(c) => scan_in_field_order_at::<()>(Some(decl), &page, c, sorted, unsorted),
        }
        .unwrap();
        let Some(last) = rows.last() else { break };
        page.after = Some(After {
            values: page
                .order_by
                .iter()
                .map(|o| sort_value(last, o).unwrap_or(Value::Null))
                .collect(),
            key: last.key.clone(),
        });
        keys.extend(rows.iter().map(|r| r.key.to_string()));
    }
    keys
}

#[test]
fn a_walk_in_index_order_answers_what_a_whole_sort_answers() {
    let decl: TypeDecl = serde_json::from_value(json!({
        "name": "t", "fields": [
            {"name": "v", "type": {"kind": "text"}},
            {"name": "w", "type": {"kind": "text"}}
        ]
    }))
    .unwrap();
    let corpus = sort_corpus();
    let records: Vec<StoredRecord> = (0..corpus.len() + 40)
        .map(|i| {
            let mut fields = BTreeMap::new();
            // Every fifth record misses `v`; `w` has few values, so
            // two fields make runs.
            if i % 5 != 0 {
                fields.insert(FieldName::from("v"), corpus[i % corpus.len()].clone());
            }
            if i % 7 != 0 {
                fields.insert(FieldName::from("w"), json!(format!("w{}", i % 3)));
            }
            StoredRecord {
                retired: i % 11 == 0,
                ..stored_record("t", format!("k{:04}", (i * 37) % 1009), fields, 1)
            }
        })
        .collect();
    let order = |field: &str, dir| order(field, OrderBy::Value, dir);
    for dir in [Direction::Asc, Direction::Desc] {
        for order_by in [
            vec![order("v", dir)],
            vec![order("w", dir), order("v", Direction::Asc)],
            vec![order("v", dir), order("w", Direction::Desc)],
        ] {
            for filter in [None, Some(crate::expr::parse("w != 'w1'").unwrap())] {
                let scan = Scan {
                    order_by: order_by.clone(),
                    filter: filter.clone(),
                    limit: 3,
                    ..Default::default()
                };
                let whole: Vec<String> = super::scan(
                    Some(&decl),
                    &records,
                    &Scan {
                        limit: u32::MAX,
                        ..scan.clone()
                    },
                )
                .into_iter()
                .map(|r| r.key.to_string())
                .collect();
                assert_eq!(
                    walk_by_index(&decl, &records, None, &scan),
                    whole,
                    "{order_by:?} with {filter:?}"
                );
            }
        }
    }
}

#[test]
fn a_walk_at_an_earlier_position_answers_what_a_whole_sort_there_answers() {
    let decl: TypeDecl = serde_json::from_value(json!({
        "name": "t", "fields": [
            {"name": "v", "type": {"kind": "text"}},
            {"name": "w", "type": {"kind": "text"}}
        ]
    }))
    .unwrap();
    let corpus = sort_corpus();
    let record = |i: usize, v: Option<serde_json::Value>, retired: bool| {
        let mut fields = BTreeMap::new();
        if let Some(v) = v {
            fields.insert(FieldName::from("v"), v);
        }
        fields.insert(FieldName::from("w"), json!(format!("w{}", i % 3)));
        StoredRecord {
            retired,
            ..stored_record("t", format!("k{:04}", (i * 37) % 1009), fields, 1)
        }
    };
    let n = corpus.len() + 40;
    let value = |i: usize| (!i.is_multiple_of(5)).then(|| corpus[i % corpus.len()].clone());
    // At the position: every record but the last ten.
    let at: Vec<StoredRecord> = (0..n - 10).map(|i| record(i, value(i), false)).collect();
    // At the head: every third changed its `v` (some lose it, some gain
    // one), every eleventh retired, and ten records written after.
    let head: Vec<StoredRecord> = (0..n)
        .map(|i| match i {
            _ if i >= n - 10 => record(i, value(i), false),
            _ if i.is_multiple_of(3) => record(i, value(i + 7), false),
            _ if i.is_multiple_of(11) => record(i, value(i), true),
            _ => record(i, value(i), false),
        })
        .collect();
    let keys: BTreeSet<RecordKey> = (0..n)
        .filter(|i| *i >= n - 10 || i.is_multiple_of(3) || i.is_multiple_of(11))
        .map(|i| record(i, None, false).key)
        .collect();
    let changed = Changed {
        states: at
            .iter()
            .filter(|r| keys.contains(&r.key))
            .cloned()
            .collect(),
        keys,
    };
    let order = |field: &str, dir| order(field, OrderBy::Value, dir);
    for dir in [Direction::Asc, Direction::Desc] {
        for order_by in [
            vec![order("v", dir)],
            vec![order("v", dir), order("w", Direction::Desc)],
        ] {
            for retired in [false, true] {
                let scan = Scan {
                    order_by: order_by.clone(),
                    retired,
                    limit: 3,
                    ..Default::default()
                };
                let whole: Vec<String> = super::scan(
                    Some(&decl),
                    &at,
                    &Scan {
                        limit: u32::MAX,
                        ..scan.clone()
                    },
                )
                .into_iter()
                .map(|r| r.key.to_string())
                .collect();
                assert_eq!(
                    walk_by_index(&decl, &head, Some(&changed), &scan),
                    whole,
                    "{order_by:?}, retired {retired}"
                );
            }
        }
    }
}

#[test]
fn only_text_that_compares_as_text_narrows() {
    let text = |_f: &FieldName| None;
    let term = |s: &str| {
        exact_text_terms(&crate::expr::parse(s).unwrap(), &text)
            .into_iter()
            .next()
    };
    assert_eq!(
        term("status = 'open'"),
        Some(("status".into(), "open".into()))
    );
    assert_eq!(
        term("n > 1 and 'open' = status"),
        Some(("status".into(), "open".into()))
    );
    assert_eq!(term("status = '10'"), None, "compares as a number");
    assert_eq!(
        term("at = '2026-01-01T00:00:00Z'"),
        None,
        "compares as an instant"
    );
    assert_eq!(term("status = 'a' or status = 'b'"), None);
}

/// `TopK` answers what `rank` answers over the whole stream, to the
/// bit: random corpora with few distinct scores (so ties straddle the
/// cut), both zeros, keys offered in any order, every `k` from none
/// to more than the corpus, and `u32::MAX`.
#[test]
fn top_k_answers_what_rank_answers() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        // splitmix64
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    for _ in 0..500 {
        let n = (next() % 60) as usize;
        let distinct = 1 + next() % 6;
        let scores = [-1.0, -0.0, 0.0, 0.25, 0.5, 1.0 / 3.0, 1.0];
        let corpus: Vec<(RecordKey, f64)> = (0..n)
            .map(|i| {
                let score = if next().is_multiple_of(4) {
                    f64::from_bits(next() >> 2)
                } else {
                    scores[(next() % distinct) as usize]
                };
                (RecordKey::from(format!("{:02x}-{i}", next() % 16)), score)
            })
            .collect();
        let ks = [0, 1, 2, (n / 2) as u32, n as u32, n as u32 + 3, u32::MAX];
        for k in ks.into_iter().chain([(next() % 64) as u32]) {
            let mut reference = corpus.clone();
            rank(&mut reference, k);
            let mut top = TopK::new(k);
            for (key, score) in &corpus {
                top.push(key, *score);
            }
            let got = top.into_ranked();
            let bits = |v: &[(RecordKey, f64)]| {
                v.iter()
                    .map(|(key, s)| (key.clone(), s.to_bits()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(bits(&got), bits(&reference), "k = {k} over {corpus:?}");
        }
    }
}

/// A record's state keeps one block for the fields that share it, and
/// reads back every field's: all one block, a tie, a block with no value,
/// a value with no block beside a base, an authored field among source
/// ones, fields derived in the event that wrote the others, more of them
/// than written, one a function derived and one derived alone, no meta
/// at all; a state of the form before it reads the same.
#[test]
fn a_state_keeps_shared_provenance_once_and_reads_every_fields_back() {
    let record = |fields: serde_json::Value, meta: serde_json::Value| -> StoredRecord {
        let r = json!({"type": "t", "key": "k", "version": 1, "fields": fields, "meta": meta, "position": 9, "made": 3});
        serde_json::from_value(r).unwrap()
    };
    let block = |at: u64, origin: &str| json!({"origin": origin, "known_at": format!("2026-01-01T00:00:0{at}Z"), "position": at, "writer": "w"});
    let (a, b) = (block(1, "source"), block(2, "authored"));
    let failed = json!({"error": "down", "origin": "derived", "known_at": "2026-01-01T00:00:03Z", "position": 3, "writer": "w"});
    let (xy, xyz) = (json!({"x": 1, "y": 1}), json!({"x": 1, "y": 1, "z": 1}));
    let mut d = a.clone();
    d["origin"] = json!("derived");
    let mut by = d.clone();
    by["procedure"] = json!("f");
    let cases = [
        record(xyz.clone(), json!({"x": a, "y": a, "z": a})),
        record(xy.clone(), json!({"x": a, "y": b})),
        record(xy.clone(), json!({"x": a, "y": a, "c": failed})),
        record(xy.clone(), json!({"x": a, "y": a, "c": a})),
        record(json!({"x": 1, "y": 1, "bare": 1}), json!({"x": a, "y": a})),
        record(xyz.clone(), json!({"x": a, "y": b, "z": a})),
        record(json!({"x": 1}), json!({})),
        record(xyz.clone(), json!({"x": a, "y": d, "z": by})),
        record(xyz.clone(), json!({"x": a, "y": d, "z": d})),
        record(xy.clone(), json!({"x": d, "y": d})),
        record(xyz.clone(), json!({"x": b, "y": d, "z": d})),
    ];
    let mut bases = Vec::new();
    for r in &cases {
        let state = kept(r, &mut bases);
        assert_eq!(
            &read_back("t", "k", r.position, &state, &bases),
            r,
            "{state}"
        );
        let alone = inline(r);
        assert_eq!(&read_back("t", "k", r.position, &alone, &[]), r, "{alone}");
        if let Some(base) = base_of(r) {
            let id = bases.iter().position(|b| *b == base).unwrap() as i64;
            let named = name_base(&alone, &base, id).unwrap();
            assert_eq!(named.as_deref(), Some(state.as_str()), "named as kept");
            let other = name_base(&alone, "{}", id).unwrap();
            assert_eq!(other, None, "another base is not named");
        }
        let whole = serde_json::to_string(r).unwrap();
        assert_eq!(&read_back("t", "k", r.position, &whole, &bases), r);
    }
    let shared = kept(&cases[0], &mut bases);
    assert!(
        !shared.contains("\"origin\""),
        "the block is the base's: {shared}"
    );
    let alone = inline(&cases[0]);
    assert_eq!(
        alone.matches("\"origin\"").count(),
        1,
        "one block inline: {alone}"
    );
    let derives = inline(&cases[8]);
    assert_eq!(
        derives.matches("\"origin\"").count(),
        1,
        "derived fields name the block: {derives}"
    );
    assert_eq!(bases.len(), 2, "a base a block, derived or not: {bases:?}");
    let missing = decode_record("t", "k", Position(9), &shared).unwrap();
    let (mut r, based) = (missing.0, missing.1.base.unwrap());
    assert!(rebase(&mut r, based, None).is_err(), "a base not held");
}

/// The state an engine keeps of `r`, its base kept once in `bases` at
/// the index that is its id.
fn kept(r: &StoredRecord, bases: &mut Vec<String>) -> String {
    let mut id = |b: &str| {
        let at = bases.iter().position(|h| h == b).unwrap_or_else(|| {
            bases.push(b.to_owned());
            bases.len() - 1
        });
        Ok(Some(at as i64))
    };
    record_state(r, &BTreeMap::new(), &mut id).unwrap()
}

/// The state an engine keeps of `r`, its base inline.
fn inline(r: &StoredRecord) -> String {
    record_state(r, &BTreeMap::new(), &mut |_| Ok(None)).unwrap()
}

/// The record a state [`kept`] reads back, its base from `bases`.
fn read_back(ty: &str, key: &str, at: Position, state: &str, bases: &[String]) -> StoredRecord {
    let (mut r, apart) = decode_record(ty, key, at, state).unwrap();
    if let Some(based) = apart.base {
        let block = bases.get(based.id as usize).map(String::as_str);
        rebase(&mut r, based, block).unwrap();
    }
    r
}

/// A base is shared from the [`SHARED`]th record of one write naming it,
/// whose states before it are named then, by their own positions, each
/// record once however often it is put; another write's base is another.
#[test]
fn a_write_shares_a_base_from_its_shared_th_record() {
    // The records of write `w` each have a position of their own and its time.
    let record = |key: &str, w: u64, at: u64| -> StoredRecord {
        let meta = json!({"origin": "source", "source": "crm",
            "known_at": format!("2026-01-0{w}T00:00:00Z"), "position": at, "writer": "w"});
        let r = json!({"type": "t", "key": key, "version": 1, "fields": {"x": 1},
            "meta": {"x": meta}, "position": at, "made": at});
        serde_json::from_value(r).unwrap()
    };
    let write = |w: u64, n: usize| -> Vec<StoredRecord> {
        let at = |i| w * 100 + i as u64;
        (0..n).map(|i| record(&format!("k{i}"), w, at(i))).collect()
    };
    let base = base_of(&record("k", 1, 1)).unwrap();
    assert_eq!(
        base_of(&record("k", 1, 2)),
        Some(base.clone()),
        "its position apart"
    );
    let shared = shared_bases(write(1, SHARED).iter().chain(&write(2, SHARED - 1)));
    assert_eq!(shared, HashSet::from([base.clone()]));
    let twice = write(3, SHARED - 1);
    assert!(
        shared_bases(twice.iter().chain(&twice)).is_empty(),
        "each record once"
    );
    let mut sharing = Sharing::default();
    let (mut kept, mut named) = (0, Vec::new());
    let mut id = |r: &StoredRecord| {
        let mut keep = |_: &str| {
            kept += 1;
            Ok(7)
        };
        let mut name = |_: &TypeName, key: &RecordKey, at: Position, id| {
            named.push((key.to_string(), at.0, id));
            Ok(())
        };
        sharing
            .id(r, &base_of(r).unwrap(), &mut keep, &mut name)
            .unwrap()
    };
    // A record put again counts once.
    let mut ids: Vec<_> = write(1, SHARED - 1).iter().map(&mut id).collect();
    ids.push(id(&record("k0", 1, 140)));
    ids.extend(write(1, SHARED + 1)[SHARED - 1..].iter().map(&mut id));
    ids.push(id(&record("k0", 1, 150)));
    ids.push(id(&record("k0", 2, 200)));
    let mut wanted = vec![None; SHARED];
    wanted.extend([Some(7), Some(7), Some(7), None]);
    assert_eq!(ids, wanted);
    assert_eq!(kept, 1, "kept once");
    let before = (1..SHARED - 1).map(|i| (format!("k{i}"), 100 + i as u64, 7));
    let before: Vec<_> = before.chain([("k0".to_owned(), 140, 7)]).collect();
    assert_eq!(named, before, "the states before it name it");
}

/// The state leaves out what its row holds and what is false, and reads
/// back every record whole from it and the row (lakelands#1318): over
/// records drawn from a seed, of keys with `:`, `%` and non-ASCII, fields
/// with and without provenance, blocks at the record's position and at
/// others, either flag, and a key ended. `base`'s position is left out
/// only where it is the row's.
#[test]
fn a_state_round_trips_through_its_row_whatever_the_record() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let keys = ["k", "a%3Ab", "50%25", "zürich:ü", "日本", ""];
    let mut bases = Vec::new();
    for _ in 0..2000 {
        let position = Position(1 + next(40));
        let block = |at: u64, source: bool| {
            let mut b = json!({"origin": if source {"source"} else {"authored"},
                "known_at": "2026-01-01T00:00:00Z", "position": at, "writer": "w"});
            if source {
                b["source"] = json!("crm");
            }
            b
        };
        let blocks = [
            block(position.0, true),
            block(position.0, false),
            block(1 + next(40), true),
        ];
        let (mut fields, mut meta) = (json!({}), json!({}));
        for f in ["a", "b", "c", "d"].iter().take(next(5) as usize) {
            match next(4) {
                0 => meta[f] = blocks[next(3) as usize].clone(),
                1 => fields[f] = json!(keys[next(6) as usize]),
                _ => {
                    fields[f] = json!(next(9));
                    meta[f] = blocks[next(3) as usize].clone();
                }
            }
        }
        let key = keys[next(6) as usize];
        let mut r: StoredRecord = serde_json::from_value(json!({"type": "t.ü", "key": key,
            "version": next(5), "fields": fields, "meta": meta, "position": position.0,
            "made": 1 + next(position.0), "retired": next(2) == 0, "restricted": next(2) == 0}))
        .unwrap();
        if next(10) == 0 {
            r = StoredRecord::ended(r.ty, r.key, r.position);
        }
        let state = kept(&r, &mut bases);
        let back = read_back("t.ü", key, position, &state, &bases);
        assert_eq!(back, r, "{state}");
        let alone = inline(&r);
        assert_eq!(read_back("t.ü", key, position, &alone, &[]), r, "{alone}");
        let inline: serde_json::Value = serde_json::from_str(&alone).unwrap();
        let at = inline.get("base").and_then(|b| b.get("position"));
        assert_ne!(at, Some(&json!(position.0)), "{alone}");
        let kept: serde_json::Value = serde_json::from_str(&state).unwrap();
        for member in ["type", "key", "position"] {
            assert!(kept.get(member).is_none(), "{member} kept in {state}");
        }
        for flag in ["retired", "restricted"] {
            assert_ne!(kept.get(flag), Some(&json!(false)), "{state}");
        }
        assert_ne!(kept.get("base_at"), Some(&json!(position.0)), "{state}");
    }
    assert!(
        bases.len() <= 2,
        "a block is kept once, its position apart: {bases:?}"
    );
    assert!(bases.iter().all(|b| !b.contains("position")), "{bases:?}");
}

#[test]
fn a_commit_decides_again_only_the_types_its_puts_move_and_as_the_whole_decides() {
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}});
    let decl = |v: serde_json::Value| -> Declaration { serde_json::from_value(v).unwrap() };
    let ty = |n: &str, fields: &[&str]| {
        let fields: Vec<_> = fields.iter().map(|f| text(f)).collect();
        decl(json!({"declare": "type", "name": n, "fields": fields}))
    };
    let lake = [
        ty("t", &["a", "b"]),
        ty("u", &["c", "d"]),
        ty("w", &["e", "f"]),
    ];
    let set = |of: &str, filter: &str| {
        decl(json!({"declare": "object_set", "name": "s", "of": of, "where": filter}))
    };
    let setting = stored_record(
        lakelands_api::seam::SETTING_TYPE,
        "lookup_index.w",
        serde_json::from_value(json!({"key": "lookup_index.w", "value": ["f"]})).unwrap(),
        1,
    );
    // Each moves the index of a type other than the one it declares, or,
    // declared again, of the one its last declaration named.
    let steps: Vec<(&str, Vec<Declaration>, bool)> = vec![
        ("a set's type", vec![set("t", "a = 'x'")], false),
        (
            "a trigger's `preceding`",
            vec![decl(json!({"declare": "trigger", "name": "g", "on": "u",
                             "when": "preceding(c, d, c) is null"}))],
            false,
        ),
        (
            "the set declared again over another type",
            vec![set("w", "e = 'x'")],
            false,
        ),
        (
            "a derived relation's target",
            vec![decl(json!({
            "declare": "type", "name": "p", "fields": [text("k")],
            "relations": [{"name": "hits", "target": "u", "cardinality": "many_to_many",
                           "derived": {"match": [{"from": "k", "to": "c"}]}}]}))],
            false,
        ),
        (
            "a view's source and its merge's",
            vec![decl(json!({
            "declare": "type", "name": "v", "key": ["d"], "fields": [text("d")],
            "view": {"source": "u", "where": "d = 'y'", "group_by": ["d"], "measures": [],
                     "merge": [{"source": "t", "where": "b = 'z'", "group_by": ["b"],
                                "measures": []}]}}))],
            false,
        ),
        ("a setting", vec![], true),
        (
            "a value type",
            vec![decl(
                json!({"declare": "value_type", "name": "x", "kind": "text"}),
            )],
            false,
        ),
    ];
    let mut decls: Vec<Declaration> = lake.to_vec();
    let mut heads: Heads = (decls.iter())
        .map(|d| (declaration_key(d), d.clone()))
        .collect();
    let looked = |decls: &[Declaration], asked: bool| -> BTreeSet<(String, String)> {
        let types = decls.iter().filter_map(|d| match d {
            Declaration::Type(t) => Some(t.name.clone()),
            _ => None,
        });
        let ours = |t: &TypeName| asked && t.as_str() == "w";
        let value = setting_value(&setting);
        (types.flat_map(|t| {
            let fields = looked_up(&t, decls, value.filter(|_| ours(&t)));
            fields
                .into_iter()
                .flatten()
                .map(move |f| (t.to_string(), f.to_string()))
        }))
        .collect()
    };
    let mut asked = false;
    for (what, put, ask) in steps {
        // What the engine keeps: the whole decision before this commit.
        let was = looked(&decls, asked);
        asked |= ask;
        let answers = |key: &str| {
            let ours = asked && key == "lookup_index.w";
            Ok(ours.then(|| setting.clone()))
        };
        let mut relook = Relook::default();
        put.iter().for_each(|d| relook.declared(d));
        if ask {
            relook.record(&setting);
        }
        for d in &put {
            decls.retain(|x| declaration_key(x) != declaration_key(d));
            decls.push(d.clone());
        }
        let (after, moved) = relook.heads(Some(heads), || unreachable!()).unwrap();
        // The engine reads what it keeps of the moved types alone.
        let of_moved = |(t, _): &&(String, String)| moved.iter().flatten().any(|m| m.as_str() == t);
        let kept = was.iter().filter(of_moved).cloned().collect();
        let narrow = relooked(&after, moved.as_ref(), &kept, answers).unwrap();
        let whole = relooked(&after, None, &was, answers).unwrap();
        assert_eq!(narrow, whole, "{what}: the moved types {moved:?}");
        // Each but the value type moves something, so a type left out of
        // what it moves would show here.
        let moves = put.iter().all(|d| !matches!(d, Declaration::ValueType(_)));
        assert_eq!(
            !whole.is_empty(),
            moves,
            "{what} moves the index: {whole:?}"
        );
        heads = after;
    }
}

/// A key of one text field is left out of the exact-text index and read by
/// key: a `where` that it equals a text, or a match asking for one of
/// texts, makes the keys the texts make, escaped as the key rule escapes
/// them. A key of two
/// fields, a number key and a reference key are none: they keep their rows
/// where they are texts, and no lookup by key is made for them.
#[test]
fn a_key_of_one_text_field_is_read_by_key_and_no_other_key_is() {
    let decl = |key: &[&str], fields: serde_json::Value| -> Declaration {
        serde_json::from_value(json!({"declare": "type", "name": key.join("_"), "key": key,
            "fields": fields}))
        .unwrap()
    };
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}});
    let lake = [
        decl(&["id"], json!([text("id"), text("note")])),
        decl(&["a", "b"], json!([text("a"), text("b")])),
        decl(&["n"], json!([{"name": "n", "type": {"kind": "number"}}])),
        decl(
            &["r"],
            json!([{"name": "r", "type": {"kind": "reference", "target": "id"}}]),
        ),
    ];
    let types: Vec<&TypeDecl> = (lake.iter())
        .map(|d| match d {
            Declaration::Type(t) => t,
            _ => unreachable!(),
        })
        .collect();
    let named = |f: &[&str]| -> BTreeSet<FieldName> { f.iter().map(|&f| f.into()).collect() };
    let looked = |t: &TypeDecl| looked_up(&t.name, &lake, None).unwrap();
    assert_eq!(text_key(types[0]), Some(&"id".into()));
    assert_eq!(looked(types[0]), named(&[]), "the text key keeps no rows");
    for (t, rows) in [
        (types[1], &["a", "b"][..]),
        (types[2], &[]),
        (types[3], &["r"]),
    ] {
        assert_eq!(text_key(t), None, "`{}` is no text key", t.name);
        assert_eq!(
            looked(t),
            named(rows),
            "`{}` keeps rows for its key",
            t.name
        );
    }
    let lookup = |t: &TypeDecl, filter: &str| {
        let scan = Scan {
            filter: Some(crate::expr::parse(filter).unwrap()),
            ..Scan::default()
        };
        key_lookup(Some(t), &scan).map(|k| k.into_iter().collect::<Vec<_>>())
    };
    let keys = |k: &[&str]| Some(k.iter().map(|&k| k.to_owned()).collect::<Vec<_>>());
    assert_eq!(lookup(types[0], "id = 'a:b'"), keys(&["a%3Ab"]));
    assert_eq!(lookup(types[0], "id = '50%'"), keys(&["50%25"]));
    assert_eq!(
        lookup(types[0], "note = 'x' and id = 'zürich'"),
        keys(&["zürich"])
    );
    let any = Scan {
        equal_any: ["日本", "a:b"]
            .map(|t| vec![("id".into(), json!(t))])
            .into(),
        ..Scan::default()
    };
    let made = key_lookup(Some(types[0]), &any).map(|k| k.into_iter().collect::<Vec<_>>());
    assert_eq!(made, keys(&["a%3Ab", "日本"]), "a match asks for several");
    assert_eq!(
        lookup(types[0], "id in ('a', 'b')"),
        None,
        "`in` is no lookup"
    );
    assert_eq!(lookup(types[0], "note = 'x'"), None, "not by its key");
    assert_eq!(lookup(types[0], "id = 'a' or note = 'x'"), None);
    assert_eq!(lookup(types[0], "id = '10'"), None, "compares as a number");
    assert_eq!(lookup(types[1], "a = 'x' and b = 'y'"), None);
    assert_eq!(lookup(types[2], "n = 1"), None);
    assert_eq!(lookup(types[3], "r = 'x'"), None);
    assert_eq!(key_lookup(None, &Scan::default()), None, "no declaration");
}

/// The fields of a uniqueness join the looked-up set, a number and a
/// decimal included; a single text key and a kind the index does not
/// carry stay out (133).
#[test]
fn the_fields_of_a_uniqueness_are_looked_up() {
    let decl: Declaration = serde_json::from_value(json!({"declare": "type", "name": "t",
        "key": ["id"], "fields": [
            {"name": "id", "type": {"kind": "text"}},
            {"name": "code", "type": {"kind": "text"}},
            {"name": "n", "type": {"kind": "number"}},
            {"name": "d", "type": {"kind": "decimal"}},
            {"name": "free", "type": {"kind": "decimal"}},
            {"name": "flag", "type": {"kind": "boolean"}}],
        "unique": [{"name": "u", "fields": ["id"]},
                   {"name": "v", "fields": ["code", "n", "d", "flag"]}]}))
    .unwrap();
    let got = looked_up(&"t".into(), &[decl], None).unwrap();
    let want: BTreeSet<FieldName> = ["code", "n", "d"].map(FieldName::from).into();
    assert_eq!(got, want);
}

#[test]
fn every_kind_has_the_code_the_projections_store() {
    let codes: Vec<_> = KIND_CODES.iter().map(|(k, c)| (*k, *c)).collect();
    let kinds = lakelands_api::event::KINDS.iter().copied();
    let listed: Vec<_> = kinds.zip((1..).filter(|code| *code != 2)).collect();
    assert_eq!(codes, listed, "the codes follow the format's order, from 1");
    assert_eq!(kind_code("checkpoint"), Some(22));
    assert_eq!(kind_code("lake_created"), Some(1));
    assert_eq!(kind_code("a_newer_kind"), None);
}

/// BM25F by hand: `body` held by two records, two tokens and one long,
/// so its mean length is 1.5 and N is 2. `b`, held by one, weighs
/// ln(6/3); `a`, held by both, ln(6/5), and scores the shorter record
/// higher. The store's count of the same heads scores alike to the bit.
#[test]
fn lexical_scores_bm25f_over_the_counts_it_is_handed() {
    let record = |key: &str, body: &str| -> StoredRecord {
        let r = json!({"type": "t", "key": key, "version": 1, "fields": {"body": body},
                       "position": 1, "made": 1});
        serde_json::from_value(r).unwrap()
    };
    let decl: TypeDecl = serde_json::from_value(json!({"name": "t", "fields": [
        {"name": "body", "type": {"kind": "text"}, "searchable": true}]}))
    .unwrap();
    let heads = [record("r1", "a b"), record("r2", "a")];
    let mut counts = TextCounts::default();
    text_stats(&decl, &heads, ("", None), &mut counts);
    let body = FieldName::from("body");
    assert_eq!(counts.fields[&body], (2, 3));
    let kept = |text| {
        let weights = BTreeMap::new();
        lexical(
            &decl,
            &heads,
            text,
            None,
            &weights,
            Counts::Kept(&counts.fields),
            10,
        )
    };
    let close = |got: f64, want: f64| (got - want).abs() < 1e-12;
    let b = kept("b");
    assert_eq!(b[0].0, RecordKey::from("r1"));
    assert!(close(b[0].1, std::f64::consts::LN_2 * 0.88), "{b:?}");
    let a = kept("a");
    let ln = libm::log(1.2);
    assert_eq!(
        a.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(),
        ["r2", "r1"]
    );
    assert!(
        close(a[0].1, ln * 22.0 / 19.0) && close(a[1].1, ln * 0.88),
        "{a:?}"
    );
    let mut counted = TextCounts::default();
    text_stats(&decl, &heads, ("a", None), &mut counted);
    let weights = BTreeMap::new();
    let by_store = lexical(
        &decl,
        &heads,
        "a",
        None,
        &weights,
        Counts::Counted(&counted),
        10,
    );
    assert_eq!(by_store, a);
}

/// The mutation lane runs this crate's tests alone, so the prefix term's
/// rules are held here as well as through the doors.
#[test]
fn a_last_word_of_two_characters_adds_one_term_for_what_it_begins() {
    let terms = |words, prefix_last, tag| Text { words, prefix_last }.terms(tag);
    let set = |of: &[&str]| of.iter().map(|t| t.to_string()).collect::<BTreeSet<_>>();
    assert_eq!(terms("Ab An", false, ""), set(&["ab", "an"]));
    assert_eq!(terms("Ab An", true, ""), set(&["ab", "an", "an*an"]));
    assert_eq!(terms("Ab A", true, ""), set(&["a", "ab"]));
    assert_eq!(terms(" . ", true, ""), set(&[]));
    assert_eq!(terms("Running", true, "en"), set(&["run", "running*run"]));
    // The begun word is spelled as the index spells letters; the two
    // characters are counted on what was typed.
    for (words, tag, begins) in [
        ("Groß", "de-CH", Some("gross")),
        ("ß", "de", None),
        ("Groß", "", Some("groß")),
        ("Οδος", "el", Some("οδοσ")),
        ("أح", "ar", Some("ءح")),
        ("ab ــ", "ar", None),
    ] {
        assert_eq!(begun(&terms(words, true, tag)), begins, "{words} {tag}");
    }
    let query = terms("Running", true, "en");
    assert_eq!(begun(&query), Some("running"));
    assert_eq!(begun(&terms("Running", false, "en")), None);
    for (token, want) in [
        ("run", &["run", "running*run"][..]),
        ("runnings", &["running*run"]),
        ("rung", &[]),
    ] {
        let got = counted(&query, prefix_term(&query), token);
        assert_eq!(got.collect::<Vec<_>>(), want, "{token}");
    }
    let mut asked = SearchMode::lexical("An");
    if let SearchMode::Lexical { prefix_last, .. } = &mut asked {
        *prefix_last = true;
    }
    assert!(Text::of(&asked).is_some_and(|t| t.words == "An" && t.prefix_last));
}

#[test]
fn a_value_holds_a_key_or_an_arrays_distinct_strings() {
    let keys = |v: serde_json::Value| {
        keys_of(&v, None)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let mixed = json!(["b", "a", "b", 7, null, true, ["c"], {"key": "c"}, ""]);
    assert_eq!(keys(json!("a")), ["a"]);
    assert_eq!(keys(json!("")), [""]);
    assert_eq!(keys(mixed), ["", "a", "b"]);
    assert!(keys(json!([])).is_empty());
    for other in [json!(7), json!(null), json!(true), json!({"key": "a"})] {
        assert!(keys(other.clone()).is_empty(), "{other} holds no key");
    }
}

#[test]
fn a_value_holds_under_a_member_the_strings_its_objects_hold_there() {
    let member = FieldName::new("name");
    let keys = |v: &serde_json::Value| {
        keys_of(v, Some(&member))
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let mixed = json!([
        {"name": "b"}, {"name": "a"}, {"name": "b"}, {"name": ""}, {"name": 7},
        {"other": "c"}, {"name": {"name": "c"}}, {"name": ["c"]}, [{"name": "c"}],
        "c", 7, true, null,
    ]);
    assert_eq!(keys(&mixed), ["", "a", "b"]);
    assert_eq!(keys(&json!({"name": "a", "other": "c"})), ["a"]);
    for other in [json!([]), json!("a"), json!(7), json!(true), json!(null)] {
        assert!(keys(&other).is_empty(), "{other} holds no key");
    }
}

/// A stored type with a series field, an order field and one of each kind
/// a series pair never names.
fn series_decl() -> TypeDecl {
    type_decl(
        "book",
        vec![
            FieldDecl::of("series", StorageKind::Text),
            FieldDecl::of("at", StorageKind::Number),
            FieldDecl::of("flag", StorageKind::Boolean),
            FieldDecl {
                computed_at: Some(ComputedAt::Read),
                ..FieldDecl::of("seen_at", StorageKind::Number)
            },
        ],
    )
}

#[test]
fn a_series_setting_names_each_pair_the_declaration_keeps_holds_once() {
    let decl = series_decl();
    let setting = json!([
        ["series", "at"],
        ["series", "at"],
        ["flag", "at"],
        ["series", "seen_at"],
        ["missing", "at"],
        ["series"],
        ["series", "at", "flag"],
        "series"
    ]);
    assert_eq!(
        series_pairs(&decl, [], Some(&setting)),
        vec![SeriesPair {
            series: FieldName::from("series"),
            order: FieldName::from("at"),
        }]
    );
    assert!(series_pairs(&decl, [], None).is_empty());
    assert!(series_pairs(&decl, [], Some(&json!("no pairs"))).is_empty());
}

#[test]
fn a_series_field_is_listed_from_both_its_kept_and_its_building_pairs() {
    let pair = |series: &str, order: &str| SeriesPair {
        series: FieldName::from(series),
        order: FieldName::from(order),
    };
    let state = SeriesState {
        kept: vec![pair("series", "at")],
        building: vec![pair("series", "flag")],
        started: 0,
    };
    assert_eq!(
        series_fields(&state),
        vec![
            FieldName::from(lakelands_api::seam::series_field("at", "series")),
            FieldName::from(lakelands_api::seam::series_field("flag", "series")),
        ]
    );
    assert!(series_fields(&SeriesState::default()).is_empty());
}

#[test]
fn a_series_row_is_its_series_hash_then_its_order_key_or_ff() {
    let decl = series_decl();
    let field = FieldName::from(lakelands_api::seam::series_field("at", "series"));
    let record = |key: &str, fields: serde_json::Value| {
        let fields: serde_json::Map<String, serde_json::Value> =
            fields.as_object().cloned().unwrap_or_default();
        stored_record(
            "book",
            key,
            fields
                .into_iter()
                .map(|(k, v)| (FieldName::from(k.as_str()), v))
                .collect(),
            1,
        )
    };
    let rows = |r: &StoredRecord| order_rows(std::slice::from_ref(&field), Some(&decl), r);
    let red = record("a", json!({"series": "red", "at": 2}));
    let red_later = record("b", json!({"series": "red", "at": 3}));
    let blue = record("c", json!({"series": "blue", "at": 2}));
    let at = rows(&red);
    assert_eq!(at.len(), 1);
    let mut expected = at[0].1[..8].to_vec();
    expected.extend(order_key(&json!(2), None));
    assert_eq!(at[0].1, expected);
    // A series keeps one hash over all its records, and another series
    // hashes elsewhere.
    assert_eq!(rows(&red_later)[0].1[..8], at[0].1[..8]);
    assert_ne!(rows(&blue)[0].1[..8], at[0].1[..8]);
    // A record with a series and no order value ranks above every one
    // that has one.
    let no_at = record("d", json!({"series": "red"}));
    assert_eq!(rows(&no_at)[0].1[8..], [0xFF]);
    // A record with no series value keeps no row.
    assert!(rows(&record("e", json!({"at": 2}))).is_empty());
}

#[test]
fn a_types_order_fields_never_name_a_series_pair() {
    let decl = series_decl();
    let pair = FieldName::from(lakelands_api::seam::series_field("at", "series"));
    let chosen = Chosen {
        kept: vec![pair.clone()],
        ..Chosen::default()
    };
    let setting = json!([pair.as_str()]);
    for building in [true, false] {
        let fields = order_fields(
            &TypeName::from("book"),
            &decl,
            Some(&setting),
            &chosen,
            building,
        );
        assert!(!fields.contains(&pair), "{fields:?}");
    }
    assert!(sorted_fields(&TypeName::from("book"), &decl, Some(&setting)).is_empty());
}

#[test]
fn the_key_before_a_key_is_the_greatest_below_it() {
    assert_eq!(key_before(&[], 4), None);
    assert_eq!(key_before(&[5, 0], 4), Some(vec![5]));
    assert_eq!(key_before(&[5, 3], 4), Some(vec![5, 2, 0xFF, 0xFF]));
    assert_eq!(key_before(&[5, 3, 1, 1, 1], 4), Some(vec![5, 3, 1, 1, 0]));
}

/// Over one series of `n` keys `[1, k]` (`k` in two bytes) and its tail, every
/// window `lo..=hi` is chosen as the exact counts choose it: the window's road
/// when four times its rows fit inside the series and it fits the ceiling, at,
/// below or past the glance's 768 rows outside, four times the window falling
/// on every residue of the series beside it, under a ceiling and above one.
#[test]
fn the_series_sides_choose_as_the_whole_counts_do() {
    let seek = SeriesSeek {
        field: FieldName::from("at\u{1F}meter"),
        series: vec![vec![7; 8]],
    };
    let key = |k: u16| [&[1][..], &k.to_be_bytes()].concat();
    let near = |n: u16| [n - 1, n, n + 1, n + 2];
    let ns = [[0u16, 3, 40, 200], near(1_000), near(2_000), near(20_000)];
    let runs = ns
        .concat()
        .into_iter()
        .flat_map(|n| [(n, 1 << 20), (n, 100)]);
    for (n, ceiling) in runs {
        let mut keys: Vec<Vec<u8>> = (0..n).map(|k| prefixed(&seek.series[0], &key(k))).collect();
        keys.push(seek.tail(0));
        let quarter = (n + 1) / 4;
        let los = [0, 0, 10, n / 2, n, 1, 100, 0, 500, 0, 1, 1, 1];
        let his = [0, u16::MAX, 19, n, u16::MAX, 2, 199, 299, 1_499, 4_999];
        let his = [&his[..], &[quarter.max(1), quarter + 1, 6_000]].concat();
        for (lo, hi) in los.into_iter().zip(his) {
            let window = Window {
                field: seek.field.clone(),
                lo: key(lo),
                hi: key(hi),
            };
            let held = keys
                .iter()
                .filter(|k| seek.bounds(0, Some(&window)).holds(k))
                .count() as u64;
            let wins = held * WINDOW_RATIO <= keys.len() as u64 && held <= ceiling;
            let chosen = takes_window(ceiling, |l| {
                series_window_sides(&seek, &window, l, |_, w: &Window, cap| {
                    Ok::<_, ()>(keys.iter().filter(|k| w.holds(k)).count().min(cap as usize) as u64)
                })
                .map(Some)
            });
            assert_eq!(
                chosen,
                Ok(Some(wins)),
                "{n} keys, {lo}..={hi} under {ceiling}"
            );
        }
    }
}

/// Deciding the exact-text index again for every type of a set costs the
/// set's size, not its square (lakelands#2081): the least of five runs of
/// `relooked` over K = 400 types, against K = 100, stays under 8 (linear:
/// 4, quadratic: 16), beside `declare_growth`'s guard of the apply.
#[test]
fn relooking_a_set_four_times_larger_costs_less_than_eight_times_as_much() {
    let least = |k: usize| {
        let heads: Heads = (0..k)
            .map(|t| {
                Declaration::Type(type_decl(
                    &format!("t{t}"),
                    vec![FieldDecl::of("f", StorageKind::Text)],
                ))
            })
            .chain((0..k).map(|t| {
                crate::tests::write_verb(&format!("mark{t}"), &format!("t{t}"), "f", "'x'")
            }))
            .map(|d| (declaration_key(&d), d))
            .collect();
        (0..5)
            .map(|_| {
                let at = std::time::Instant::now();
                relooked(&heads, None, &BTreeSet::new(), |_| Ok(None)).unwrap();
                at.elapsed()
            })
            .min()
            .unwrap()
    };
    let (small, large) = (least(100), least(400));
    let ratio = large.as_secs_f64() / small.as_secs_f64();
    assert!(
        ratio < 8.0,
        "400 types took {ratio:.1} times 100: {large:?} against {small:?}"
    );
}

/// A type with a field, a relation with a field of its own and a
/// constraint, each of the members `reindexes` reads, as `moved` names
/// the one whose shape member is changed, and every documentation member
/// worded as `words`.
fn declared(words: &str, moved: &str) -> TypeDecl {
    let ty = |kind: &str| if kind == moved { "number" } else { "text" };
    serde_json::from_value(json!({
        "name": "row", "description": words, "label": words, "annotations": {"a": words},
        "fields": [{"name": "s", "type": {"kind": ty("field")}, "description": words,
                    "label": words, "annotations": {"a": words}}],
        "relations": [{"name": "owner", "target": "person", "description": words,
                       "annotations": {"a": words}}],
        "constraints": [{"name": "c", "holds": if moved == "constraint" { "s = 'x'" } else { "s = 'y'" },
                         "description": words}]
    }))
    .expect("a declaration")
}

#[test]
fn a_declaration_differing_in_documentation_alone_reindexes_nothing() {
    let (old, new) = (declared("one", ""), declared("another", ""));
    assert_ne!(old, new);
    assert!(!reindexes(Some(&old), &new));
    assert!(!reindexes(Some(&old), &old));
}

#[test]
fn a_declaration_of_a_member_of_the_shape_reindexes() {
    let old = declared("one", "");
    for moved in ["field", "constraint"] {
        assert!(reindexes(Some(&old), &declared("one", moved)), "{moved}");
        assert!(
            reindexes(Some(&old), &declared("another", moved)),
            "{moved}"
        );
    }
    let mut renamed = old.clone();
    renamed.fields[0].required = true;
    assert!(reindexes(Some(&old), &renamed));
    assert!(reindexes(None, &old));
}
