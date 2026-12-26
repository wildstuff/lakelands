//! Aggregates grouped into date buckets with `date_bucket(x, unit)`, a
//! read's function (`docs/decisions/017-one-expression-grammar.md`,
//! extended).
//!
//! The lake: one `entry` a day from 2027-12-25 to 2028-03-05, across a
//! year's end and the leap day 2028-02-29, each of `amount` 1.25, and one
//! entry without a date. The buckets are counted by hand in each check,
//! so every engine is held to the same groups, counts and exact sums. A
//! bucket starts at midnight UTC: the day, Monday of the ISO week, the
//! first of the month, of the quarter and of the year.
//!
//! `add_months` and `end_of`, the grammar's two other calendar functions,
//! are held here too, over lakes of their own.

use lakelands_api::Value;

use crate::fixture::{doors, owner, type_of};
use crate::prelude::*;

check!(
    GROUPS = find_groups_records_by_date_bucket_for_every_unit,
    "017, extended, and 029: find groups by a named date_bucket key for day, week (ISO, from Monday), month, quarter and year, across a year's end and a leap day, with the same groups, counts and exact sums on every engine, the bucket answered under the key's name as its starting instant, and the records without a date in the null group, last"
);

check!(
    WHERE = a_where_selects_the_records_of_one_date_bucket,
    "017, extended: a where comparing date_bucket(x, 'month') with an instant selects exactly that month's records; a unit outside the five is refused as invalid, naming it"
);

check!(
    DECLARED = a_declaration_may_call_date_bucket,
    "017, extended: a declaration may call date_bucket (a derived field, a view's where, an object set's filter), and a derived bucket answers finds by it"
);

check!(
    WINDOWS = find_groups_records_by_windows_of_a_width_from_an_origin,
    "017, extended (lakelands#559): date_bucket(x, width, origin) answers the start of the window of that width holding x, the windows counted from the origin in both directions, the same on every engine; a width without its origin, a width that is not above zero, a quoted width and a calendar unit with an origin are refused as invalid, each naming what to write; a declaration may call it by a width"
);

check!(
    ZONED = a_calendar_bucket_is_cut_at_local_midnight_in_a_named_zone,
    "017, extended (lakelands#1667): date_bucket(x, unit, zone) cuts a calendar unit at local midnight in an IANA zone: in Europe/Berlin the day of 2030-03-31 is 23 hours long and that of 2030-10-27 25, a week starts on the local Monday and a month, a quarter and a year on the local first, and in America/Havana the day of 2030-03-10, whose midnight the clocks skip, starts at its 01:00; the same groups, counts and sums on every engine; a derived field, a view's group term and a trigger's `when` may call it, the trigger firing where the local day holds; without a zone a bucket is cut in UTC as before; a zone the database does not name is refused `bucket_zone`, naming it, at a read, a derived field, a view's group term, a view's `where` and a trigger's `when`"
);

check!(
    ZONED_DATE = a_date_is_bucketed_as_the_same_date_in_a_zone,
    "017, extended (lakelands#1667): a `date` has no time of day, so date_bucket(d, unit, zone) reads it as that same date in the zone, never as the instant of its UTC midnight: in America/New_York the day of 2030-07-15 starts at 2030-07-15T04:00Z, its week (it is a Monday) as well, and the month of 2030-07-01 at 2030-07-01T04:00Z; in Pacific/Honolulu July starts at 2030-07-01T10:00Z, and in Europe/Berlin the day of 2030-07-15 at 2030-07-14T22:00Z; the same in a find's group, a `where`, a derived field and a view's group term, on every engine"
);

check!(
    MONTHS = add_months_moves_by_calendar_months_and_clamps_to_the_months_end,
    "017, extended (lakelands#2288): add_months(x, n) moves x by n calendar months in UTC, keeping the time of day; a day the target month lacks is that month's last day, forwards, backwards and across a year's end; n is any expression answering a whole number, zero and negative included, and the clamp of one step is not remembered by the next"
);

check!(
    END_OF = end_of_answers_the_start_of_the_last_day_of_every_unit,
    "017, extended (lakelands#2288): end_of(x, unit) answers the start of the last day of the day, ISO week, month, quarter or year holding x, so of February 2028 it is 2028-02-29, and of a unit's last day that day"
);

check!(
    MONTHS_ZONED = add_months_and_end_of_move_local_dates_in_a_named_zone,
    "017, extended (lakelands#2288): with a zone add_months moves the local date and keeps the local time of day across both changes of offset, a local time the clocks skip read after the gap and one they repeat read as the first; a `date` is that date, and its answer the instant the resulting date starts there; end_of answers the local start of the unit's last day; such an instant leaves a `date` field empty, as a zoned date_bucket's does, unless it is UTC midnight"
);

check!(
    MONTHS_DECLARED = a_declaration_may_call_add_months_and_end_of,
    "017, extended (lakelands#2288): a derived date field, a constraint, a view's where and an object set's filter may call add_months and end_of; end_of(add_months(d, 3), 'month') is the end of the month three months on; the view and the set hold what their where says; a replay answers the same"
);

check!(
    MONTHS_REFUSED = add_months_and_end_of_answer_null_or_are_refused_by_name,
    "017, extended (lakelands#2288): add_months and end_of are null where x is null or no instant, and add_months where n is null, so that a group by either is then the null group; a count of months past the calendar is too large; a fractional n written as a number, a unit or a zone not quoted are refused `calendar_arguments` and a fractional n met at evaluation `months_not_whole`; a unit outside the five is `bucket_unit`, a zone unknown `bucket_zone`, an n of a kind that is no number `kind_takes_number`"
);

/// Declares `term`, a date `d`, an instant `at` and a number `n` with one
/// derived instant for each of `exprs`, named `x0`, `x1` and so on.
async fn terms(l: &Lake, exprs: &[&str]) -> Held {
    let mut fields = vec![
        json!({"name": "d", "type": {"kind": "date"}}),
        json!({"name": "at", "type": {"kind": "date_time"}}),
        json!({"name": "n", "type": {"kind": "number"}}),
        json!({"name": "until", "type": {"kind": "date_time"}}),
    ];
    for (i, expr) in exprs.iter().enumerate() {
        fields.push(
            json!({"name": format!("x{i}"), "type": {"kind": "date_time"},
            "authority": "derived", "derived": expr, "depends_on": ["d", "at", "n"]}),
        );
    }
    l.declare_json(json!({"declare": "type", "name": "term", "fields": fields}))
        .await?;
    Ok(())
}

/// Writes one `term` and requires its derived fields to be `want`, each an
/// instant to the minute in UTC, or `""` for none.
async fn answers(l: &Lake, key: &str, record: serde_json::Value, want: &[&str]) -> Held {
    l.upsert("term", key, record.clone()).await?;
    let held = l.read("term", key).await?;
    for (i, want) in want.iter().enumerate() {
        let got = match crate::fixture::value(&held, &format!("x{i}")) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        };
        let want = match *want {
            "" => String::new(),
            day if day.len() == 10 => format!("{day}T00:00:00.000000Z"),
            minute => format!("{minute}:00.000000Z"),
        };
        ensure!(
            got == want,
            "of {record}, derived field x{i} must be {want:?}; it holds {got:?}"
        );
    }
    Ok(())
}

async fn add_months_moves_by_calendar_months_and_clamps_to_the_months_end(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let exprs = [
        "add_months(d, n)",
        "add_months(add_months(d, 1), 1)",
        "add_months(at, -1)",
    ];
    terms(&l, &exprs).await?;
    for (key, d, n, moved, twice) in [
        ("common", "2027-01-31", 1, "2027-02-28", "2027-03-28"),
        ("leap", "2028-01-31", 1, "2028-02-29", "2028-03-29"),
        ("back", "2027-03-31", -1, "2027-02-28", "2027-05-30"),
        ("over", "2027-12-31", 2, "2028-02-29", "2028-02-29"),
        ("none", "2027-01-31", 0, "2027-01-31", "2027-03-28"),
    ] {
        let record = json!({"d": d, "n": n, "at": "2028-03-31T17:45:00Z"});
        answers(&l, key, record, &[moved, twice, "2028-02-29T17:45"]).await?;
    }
    Ok(())
}

async fn end_of_answers_the_start_of_the_last_day_of_every_unit(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let exprs = [
        "end_of(d, 'day')",
        "end_of(d, 'week')",
        "end_of(d, 'month')",
        "end_of(d, 'quarter')",
        "end_of(d, 'year')",
        "end_of(at, 'month')",
    ];
    terms(&l, &exprs).await?;
    let thursday = json!({"d": "2028-02-10", "at": "2028-02-29T23:59:00Z"});
    let want = [
        "2028-02-10",
        "2028-02-13",
        "2028-02-29",
        "2028-03-31",
        "2028-12-31",
        "2028-02-29",
    ];
    answers(&l, "within", thursday, &want).await?;
    // 2028-12-31 is a Sunday: the last day of all five.
    let sunday = json!({"d": "2028-12-31", "at": "2028-12-31T00:00:00Z"});
    answers(&l, "last", sunday, &["2028-12-31"; 6]).await
}

async fn add_months_and_end_of_move_local_dates_in_a_named_zone(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let exprs = [
        "add_months(at, n, 'Europe/Berlin')",
        "add_months(at, n)",
        "add_months(d, n, 'Europe/Berlin')",
        "end_of(d, 'month', 'Europe/Berlin')",
        "end_of(at, 'month', 'Europe/Berlin')",
    ];
    terms(&l, &exprs).await?;
    // The clocks of Berlin go forward on 2030-03-31 and back on 2030-10-27.
    for (key, d, at, n, want) in [
        (
            "spring",
            "2030-03-15",
            "2030-03-15T12:00:00Z",
            1,
            [
                "2030-04-15T11:00",
                "2030-04-15T12:00",
                "2030-04-14T22:00",
                "2030-03-30T23:00",
                "2030-03-30T23:00",
            ],
        ),
        (
            "autumn",
            "2030-10-15",
            "2030-10-15T11:00:00Z",
            1,
            [
                "2030-11-15T12:00",
                "2030-11-15T11:00",
                "2030-11-14T23:00",
                "2030-10-30T23:00",
                "2030-10-30T23:00",
            ],
        ),
        (
            "skipped",
            "2030-01-31",
            "2030-01-31T01:30:00Z",
            2,
            [
                "2030-03-31T01:30",
                "2030-03-31T01:30",
                "2030-03-30T23:00",
                "2030-01-30T23:00",
                "2030-01-30T23:00",
            ],
        ),
        (
            "repeated",
            "2030-03-31",
            "2030-01-27T01:30:00Z",
            9,
            [
                "2030-10-27T00:30",
                "2030-10-27T01:30",
                "2030-12-30T23:00",
                "2030-03-30T23:00",
                "2030-01-30T23:00",
            ],
        ),
        (
            "april",
            "2030-09-30",
            "2030-03-31T22:30:00Z",
            0,
            [
                "2030-03-31T22:30",
                "2030-03-31T22:30",
                "2030-09-29T22:00",
                "2030-09-29T22:00",
                "2030-04-29T22:00",
            ],
        ),
    ] {
        answers(&l, key, json!({"d": d, "at": at, "n": n}), &want).await?;
    }
    // A zoned answer is an instant: a `date` field holds it only where it is
    // UTC midnight, and is otherwise left empty.
    let exprs = [
        "add_months(d, 1, 'Europe/Berlin')",
        "end_of(d, 'month', 'Europe/Berlin')",
        "end_of(d, 'month', 'America/New_York')",
        "date_bucket(d, 'month', 'Europe/Berlin')",
        "end_of(d, 'month', 'UTC')",
    ];
    let mut fields = vec![json!({"name": "d", "type": {"kind": "date"}})];
    for (i, expr) in exprs.iter().enumerate() {
        fields.push(json!({"name": format!("x{i}"), "type": {"kind": "date"},
            "authority": "derived", "derived": expr, "depends_on": ["d"]}));
    }
    l.declare_json(json!({"declare": "type", "name": "span", "fields": fields}))
        .await?;
    l.upsert("span", "march", json!({"d": "2030-03-15"}))
        .await?;
    let held = l.read("span", "march").await?;
    let got: Vec<_> = (0..exprs.len())
        .map(|i| crate::fixture::value(&held, &format!("x{i}")).cloned())
        .map(|v| v.filter(|v| !v.is_null()))
        .collect();
    let want = [None, None, None, None, Some(json!("2030-03-31"))];
    ensure!(
        got == want,
        "the `date` fields of {exprs:?} hold {got:?}, not {want:?}"
    );
    Ok(())
}

async fn a_declaration_may_call_add_months_and_end_of(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let Lake { cat, own } = &l;
    l.declare_json(json!({"declare": "type", "name": "contract",
    "fields": [
        {"name": "notice", "type": {"kind": "date"}},
        {"name": "paid", "type": {"kind": "date"}},
        {"name": "ends", "type": {"kind": "date"}, "authority": "derived",
         "derived": "end_of(add_months(notice, 3), 'month')", "depends_on": ["notice"]}
    ],
    "constraints": [
        {"name": "in_time", "holds": "paid <= add_months(notice, 2)"},
        {"name": "in_year", "holds": "paid <= end_of(notice, 'year')"}
    ]}))
    .await?;
    l.upsert(
        "contract",
        "c",
        json!({"notice": "2027-11-30", "paid": "2027-12-30"}),
    )
    .await?;
    for (paid, constraint) in [("2028-01-01", "in_year"), ("2028-01-31", "in_time")] {
        let before = store.head().await.must("reading the head")?;
        let write = json!({"notice": "2027-11-30", "paid": paid});
        let refused = l.upsert("contract", "c", write).await;
        ensure!(
            refused
                .as_ref()
                .is_err_and(|e| e.message.contains(constraint)),
            "paid {paid} breaks `{constraint}`; the write answered {refused:?}"
        );
        crate::fixture::head_unmoved(store.as_ref(), before, "a refused write").await?;
    }
    let ends = |held: &lakelands_api::Record| crate::fixture::value(held, "ends").cloned();
    let first = ends(&l.read("contract", "c").await?);
    ensure!(
        first == Some(json!("2028-02-29")),
        "three months from 2027-11-30 end with February 2028; `ends` holds {first:?}"
    );
    store.rebuild().await.must("rebuilding the projection")?;
    let again = ends(&l.read("contract", "c").await?);
    ensure!(
        again == first,
        "after a replay `ends` holds {again:?}, not {first:?}"
    );
    let more: Vec<Declaration> = serde_json::from_value(json!([
        {"declare": "type", "name": "quarterly", "key": ["paid"],
         "fields": [{"name": "paid", "type": {"kind": "date"}},
                    {"name": "n", "type": {"kind": "number"}}],
         "view": {"source": "contract", "group_by": ["paid"],
                  "where": "paid <= end_of(add_months(notice, -2), 'quarter')",
                  "measures": [{"name": "n", "expr": "count()"}]}},
        {"declare": "object_set", "name": "due", "of": "contract",
         "where": "paid <= end_of(add_months(notice, -2), 'month')"}
    ]))
    .expect("declarations");
    cat.apply(own, more)
        .await
        .must("applying a view and an object set calling the calendar functions")?;
    l.upsert(
        "contract",
        "early",
        json!({"notice": "2027-11-30", "paid": "2027-09-15"}),
    )
    .await?;
    let seen: Vec<_> = (l.all_found("quarterly", Find::default()).await?)
        .iter()
        .map(|r| r.fields.get("paid").cloned())
        .collect();
    ensure!(
        seen == [Some(json!("2027-09-15"))],
        "the view keeps the one contract paid by the quarter two months back; it holds {seen:?}"
    );
    let due: Vec<_> = (l.all_found("contract", find_where("in_set('due')")).await?)
        .iter()
        .map(|r| r.key.to_string())
        .collect();
    ensure!(
        due == ["early"],
        "the object set holds `early` alone; it holds {due:?}"
    );
    Ok(())
}

async fn add_months_and_end_of_answer_null_or_are_refused_by_name(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let Lake { cat, own } = &l;
    let exprs = [
        "add_months(d, n)",
        "end_of(d, 'month')",
        "add_months('soon', 1)",
        "end_of('soon', 'month')",
    ];
    terms(&l, &exprs).await?;
    answers(&l, "no_date", json!({"n": 1}), &["", "", "", ""]).await?;
    answers(
        &l,
        "no_n",
        json!({"d": "2028-01-15"}),
        &["", "2028-01-31", "", ""],
    )
    .await?;
    // A derived value that cannot be computed is left empty, as any is.
    answers(
        &l,
        "half",
        json!({"d": "2028-01-15", "n": 1.5}),
        &["", "2028-01-31", "", ""],
    )
    .await?;
    let term = TypeName::from("term");
    // A group whose key cannot be computed is the null group.
    let by_months = Find {
        aggregate: Some(Aggregate {
            measures: vec![agg("n", AggFunc::Count, None)],
            group_by: vec![GroupKey::Named {
                name: "bucket".into(),
                expr: Condition::Text("add_months(d, n)".to_owned()),
            }],
        }),
        ..Find::default()
    };
    let what = "grouping by add_months(d, n) with a fractional n";
    let reply = cat.find(own, &term, by_months).await.must(what)?;
    let Found::Groups { rows, .. } = reply.data else {
        fail!("{what} answered records, not groups");
    };
    ensure!(
        rows.len() == 1
            && rows[0]
                .by
                .get("bucket")
                .is_none_or(serde_json::Value::is_null)
            && decimal(rows[0].values.get("n")) == Some(3.into()),
        "{what} answers the null group of all three records; it answered {rows:?}"
    );
    for (expr, expected) in [
        (
            "add_months(d, 1.5)",
            json!({"code": "calendar_arguments", "name": "add_months"}),
        ),
        (
            "add_months(d, -0.5)",
            json!({"code": "calendar_arguments", "name": "add_months"}),
        ),
        (
            "add_months(d, 1, at)",
            json!({"code": "calendar_arguments", "name": "add_months"}),
        ),
        (
            "end_of(d, at)",
            json!({"code": "calendar_arguments", "name": "end_of"}),
        ),
        (
            "end_of(d, 'month', at)",
            json!({"code": "calendar_arguments", "name": "end_of"}),
        ),
        (
            "end_of(d, 'fortnight')",
            json!({"code": "bucket_unit", "unit": "fortnight"}),
        ),
        (
            "end_of(d, 'month', 'Mars/Olympus')",
            json!({"code": "bucket_zone"}),
        ),
        (
            "add_months(d, 1, 'Mars/Olympus')",
            json!({"code": "bucket_zone"}),
        ),
        ("add_months(d, true)", json!({"code": "kind_takes_number"})),
    ] {
        let found = find_where(&format!("{expr} is not null"));
        let refused = cat.find(own, &term, found).await;
        ensure!(
            crate::fixture::invalid_like(&refused, &expected),
            "`{expr}` must be refused {expected}; find answered {refused:?}"
        );
    }
    // A verb, which may not leave a value empty, names the part.
    l.declare_json(
        json!({"declare": "verb", "name": "extend", "on": "term", "risk": "low",
        "effect": "write", "set": [{"field": "until", "value": "add_months(d, n)"}]}),
    )
    .await?;
    let called = cat
        .call(
            own,
            &"extend".into(),
            Some(&"half".into()),
            Default::default(),
            WriteOpts::default(),
        )
        .await;
    ensure!(
        called
            .as_ref()
            .is_err_and(|e| e.to_string().contains("whole months, not by `1.5`")),
        "a verb adding 1.5 months is refused, naming it; it answered {called:?}"
    );
    // A count of months past the calendar is too large, however it is written.
    l.declare_json(
        json!({"declare": "verb", "name": "defer", "on": "term", "risk": "low",
        "effect": "write",
        "set": [{"field": "until", "value": "add_months(d, '999999999')"}]}),
    )
    .await?;
    let called = cat
        .call(
            own,
            &"defer".into(),
            Some(&"half".into()),
            Default::default(),
            WriteOpts::default(),
        )
        .await;
    ensure!(
        called
            .as_ref()
            .is_err_and(|e| e.to_string().contains("too large")),
        "a verb adding '999999999' months is refused as too large; it answered {called:?}"
    );
    Ok(())
}

/// The days of the lake, as `YYYY-MM-DD`.
fn days() -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |y: u32, m: u32, from: u32, to: u32| {
        for d in from..=to {
            out.push(format!("{y:04}-{m:02}-{d:02}"));
        }
    };
    add(2027, 12, 25, 31);
    add(2028, 1, 1, 31);
    add(2028, 2, 1, 29);
    add(2028, 3, 1, 5);
    out
}

async fn lake(store: &dyn LakeStore) -> Result<Lake, Failure> {
    let l = Lake::of(store);
    l.declare(type_of(
        "entry",
        &[
            ("on", StorageKind::DateTime),
            ("amount", StorageKind::Decimal),
        ],
    ))
    .await?;
    for (i, day) in days().iter().enumerate() {
        l.upsert(
            "entry",
            &format!("e{i:03}"),
            json!({"on": day, "amount": "1.25"}),
        )
        .await?;
    }
    l.upsert("entry", "undated", json!({"amount": "1.25"}))
        .await?;
    Ok(l)
}

fn by(unit: &str) -> Find {
    keyed(&format!("date_bucket(on, '{unit}')"))
}

/// A find grouping by `bucket`, counting the entries and summing them.
fn keyed(bucket: &str) -> Find {
    Find {
        aggregate: Some(Aggregate {
            measures: vec![
                agg("n", AggFunc::Count, None),
                agg("total", AggFunc::Sum, Some("amount")),
            ],
            group_by: vec![GroupKey::Named {
                name: "bucket".into(),
                expr: Condition::Text(bucket.to_owned()),
            }],
        }),
        ..Find::default()
    }
}

/// The groups `find` answers, as (bucket, count, sum): the bucket as the
/// text it is answered in, `None` for the null group.
async fn groups(
    store: &dyn LakeStore,
    find: Find,
    what: &str,
) -> Result<Vec<(Option<String>, u64, rust_decimal::Decimal)>, Failure> {
    let reply = doors(store)
        .find(&owner(store), &TypeName::from("entry"), find)
        .await
        .must(what)?;
    let Found::Groups { rows, .. } = reply.data else {
        fail!("{what} answered records, not groups");
    };
    rows.into_iter()
        .map(|g| {
            let bucket = match g.by.get("bucket") {
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Null) | None => None,
                Some(other) => {
                    fail!("{what}: a group's bucket is {other}, not an instant");
                }
            };
            let n = decimal(g.values.get("n"))
                .and_then(|d| u64::try_from(d).ok())
                .ok_or_else(|| Failure::new(format!("{what}: a group has no count")))?;
            let total = decimal(g.values.get("total"))
                .ok_or_else(|| Failure::new(format!("{what}: a group has no sum")))?;
            Ok((bucket, n, total))
        })
        .collect()
}

/// The expected groups from (bucket's first day, days in it): each day is
/// 1.25, and the undated entry is the null group, last.
fn expect(buckets: &[(&str, u64)]) -> Vec<(Option<String>, u64, rust_decimal::Decimal)> {
    let mut out: Vec<_> = buckets
        .iter()
        .map(|(start, n)| {
            (
                Some(format!("{start}T00:00:00.000000Z")),
                *n,
                dec("1.25") * rust_decimal::Decimal::from(*n),
            )
        })
        .collect();
    out.push((None, 1, dec("1.25")));
    out
}

async fn find_groups_records_by_date_bucket_for_every_unit(store: Store) -> Held {
    lake(store.as_ref()).await?;
    // 2027-12-25 is a Saturday: its ISO week starts on Monday 2027-12-20;
    // from Monday 2027-12-27 to Sunday 2028-03-05 are ten whole weeks.
    let mut weeks = vec![("2027-12-20", 2)];
    let week_starts = [
        "2027-12-27",
        "2028-01-03",
        "2028-01-10",
        "2028-01-17",
        "2028-01-24",
        "2028-01-31",
        "2028-02-07",
        "2028-02-14",
        "2028-02-21",
        "2028-02-28",
    ];
    weeks.extend(week_starts.iter().map(|w| (*w, 7)));
    let days = days();
    let each_day: Vec<(&str, u64)> = days.iter().map(|d| (d.as_str(), 1)).collect();
    for (unit, buckets) in [
        ("day", each_day),
        ("week", weeks),
        (
            "month",
            vec![
                ("2027-12-01", 7),
                ("2028-01-01", 31),
                ("2028-02-01", 29),
                ("2028-03-01", 5),
            ],
        ),
        ("quarter", vec![("2027-10-01", 7), ("2028-01-01", 65)]),
        ("year", vec![("2027-01-01", 7), ("2028-01-01", 65)]),
    ] {
        let got = groups(store.as_ref(), by(unit), &format!("grouping by {unit}")).await?;
        let want = expect(&buckets);
        ensure!(
            got == want,
            "grouped by date_bucket(on, '{unit}'), find answered {} groups:\n  {got:?}\nand \
             {} are expected:\n  {want:?}",
            got.len(),
            want.len()
        );
    }
    Ok(())
}

async fn a_where_selects_the_records_of_one_date_bucket(store: Store) -> Held {
    let l = lake(store.as_ref()).await?;
    let Lake { cat, own } = &l;
    let mut find = by("month");
    find.filter = Some(Condition::Text(
        "date_bucket(on, 'month') = '2028-02-01T00:00:00.000000Z'".into(),
    ));
    let got = groups(store.as_ref(), find, "finding February by its bucket").await?;
    let want = vec![(
        Some("2028-02-01T00:00:00.000000Z".to_owned()),
        29,
        dec("36.25"),
    )];
    ensure!(
        got == want,
        "a where selecting February 2028's bucket answered {got:?}; the 29 days of the leap \
         February are expected: {want:?}"
    );
    let fortnight = find_where("date_bucket(on, 'fortnight') is not null");
    let refused = cat.find(own, &TypeName::from("entry"), fortnight).await;
    ensure!(
        matches!(invalid_case(&refused), Some(Case::BucketUnit { unit }) if unit == "fortnight"),
        "a unit outside the five is refused as invalid, naming it; find answered {refused:?}"
    );
    Ok(())
}

async fn a_declaration_may_call_date_bucket(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let Lake { cat, own } = &l;
    let declared = l.declare_json(json!({
        "declare": "type", "name": "entry",
        "fields": [
            {"name": "on", "type": {"kind": "date_time"}},
            {"name": "month", "type": {"kind": "date_time"}, "authority": "derived",
             "derived": "date_bucket(on, 'month')", "depends_on": ["on"]}
        ]
    }));
    declared.await?;
    for (k, on) in [
        ("a", "2028-01-05T10:00:00Z"),
        ("b", "2028-01-30T23:59:59Z"),
        ("c", "2028-02-01T00:00:00Z"),
    ] {
        l.upsert("entry", k, json!({ "on": on })).await?;
    }
    let rows = l.all_found("entry", find_where("month = '2028-01-01T00:00:00Z'"));
    let rows = rows.await?;
    let mut keys: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
    keys.sort();
    ensure!(
        keys == ["a", "b"],
        "the entries whose derived month is January must be `a` and `b`; the find answered \
         {keys:?}"
    );
    // A view's where and an object set's filter may call it too.
    let more: Vec<Declaration> = serde_json::from_value(json!([
        {"declare": "type", "name": "january_totals", "key": ["month"],
         "fields": [{"name": "month", "type": {"kind": "date_time"}},
                    {"name": "n", "type": {"kind": "number"}}],
         "view": {"source": "entry", "group_by": ["month"],
                  "where": "date_bucket(on, 'year') = '2028-01-01T00:00:00Z'",
                  "measures": [{"name": "n", "expr": "count(on)"}]}},
        {"declare": "object_set", "name": "early", "of": "entry",
         "where": "date_bucket(on, 'day') < '2028-01-10T00:00:00Z'"}
    ]))
    .expect("declarations");
    cat.apply(own, more)
        .await
        .must("applying a view and an object set calling date_bucket")?;
    Ok(())
}

async fn find_groups_records_by_windows_of_a_width_from_an_origin(store: Store) -> Held {
    let l = lake(store.as_ref()).await?;
    let Lake { cat, own } = &l;
    // Thirty days from 2028-01-01: the seven days of December fall in the
    // window that starts thirty days before the origin, 2027-12-02; then
    // January 1 to 30, January 31 to the leap February's end, and March.
    let thirty = keyed("date_bucket(on, 30d, '2028-01-01T00:00:00Z')");
    let got = groups(store.as_ref(), thirty, "grouping by thirty days").await?;
    let starts = [
        ("2027-12-02", 7),
        ("2028-01-01", 30),
        ("2028-01-31", 30),
        ("2028-03-01", 5),
    ];
    let want = expect(&starts);
    ensure!(
        got == want,
        "grouped by windows of 30d from 2028-01-01, find answered\n  {got:?}\nand expected are\n  \
         {want:?}"
    );
    // Each case's sentence says how a call is written.
    let arguments = json!({"code": "bucket_arguments"});
    for (bucket, case) in [
        ("date_bucket(on, 30d)", &arguments),
        ("date_bucket(on, 0d, on)", &arguments),
        (
            "date_bucket(on, '30d', on)",
            &json!({"code": "bucket_unit", "unit": "30d"}),
        ),
        ("date_bucket(on, 'month', on)", &arguments),
    ] {
        let refused = cat.find(own, &TypeName::from("entry"), keyed(bucket)).await;
        ensure!(
            invalid_like(&refused, case),
            "`{bucket}` is refused as invalid, as {case}; find answered {refused:?}"
        );
    }
    // A declaration may call it.
    let declared = l.declare_json(json!({
        "declare": "type", "name": "shift",
        "fields": [
            {"name": "on", "type": {"kind": "date_time"}},
            {"name": "week", "type": {"kind": "date_time"}, "authority": "derived",
             "derived": "date_bucket(on, 7d, '2027-12-27T00:00:00Z')"}
        ]
    }));
    declared.await?;
    l.upsert("shift", "s", json!({"on": "2028-01-05T10:00:00Z"}))
        .await?;
    let week = l.read("shift", "s").await?;
    ensure!(
        crate::fixture::value(&week, "week") == Some(&json!("2028-01-03T00:00:00.000000Z")),
        "a derived window of seven days from Monday 2027-12-27 holds 2028-01-03 for 2028-01-05; \
         the record holds {:?}",
        week.fields
    );
    Ok(())
}

/// The entries around Europe/Berlin's changes of offset in 2030 and
/// America/Havana's in March, each of 1.25, and one undated.
const ZONED_ENTRIES: [(&str, &str); 9] = [
    ("a", "2030-03-30T22:30:00Z"),
    ("b", "2030-03-30T23:30:00Z"),
    ("c", "2030-03-31T21:30:00Z"),
    ("d", "2030-03-31T22:30:00Z"),
    ("e", "2030-10-26T22:30:00Z"),
    ("f", "2030-10-27T22:30:00Z"),
    ("g", "2030-10-27T23:30:00Z"),
    ("h", "2030-03-10T05:30:00Z"),
    ("i", "2030-03-10T04:30:00Z"),
];

async fn a_calendar_bucket_is_cut_at_local_midnight_in_a_named_zone(store: Store) -> Held {
    let (s, l) = (store.as_ref(), Lake::of(store.as_ref()));
    let Lake { cat, own } = &l;
    let field = |n: &str, k: &str| json!({"name": n, "type": {"kind": k}});
    let derived = |n: &str, e: &str| {
        json!({"name": n, "type": {"kind": "date_time"}, "authority": "derived",
               "derived": e, "depends_on": ["on"]})
    };
    l.declare_json(json!({"declare": "type", "name": "entry", "fields": [
        field("on", "date_time"), field("amount", "decimal"),
        derived("local", "date_bucket(on, 'day', 'Europe/Berlin')"),
        derived("utc", "date_bucket(on, 'day')")]}))
        .await?;
    for (k, on) in ZONED_ENTRIES {
        l.upsert("entry", k, json!({"on": on, "amount": "1.25"}))
            .await?;
    }
    l.upsert("entry", "undated", json!({"amount": "1.25"}))
        .await?;
    // (the bucket's start, the entries in it), the undated last.
    let want = |starts: &[(&str, u64)]| {
        let mut out: Vec<_> = starts
            .iter()
            .map(|(at, n)| {
                let total = dec("1.25") * rust_decimal::Decimal::from(*n);
                (Some(format!("{at}.000000Z")), *n, total)
            })
            .collect();
        out.push((None, 1, dec("1.25")));
        out
    };
    for (unit, starts) in [
        (
            "day",
            &[
                ("2030-03-09T23:00:00", 2),
                ("2030-03-29T23:00:00", 1),
                ("2030-03-30T23:00:00", 2),
                ("2030-03-31T22:00:00", 1),
                ("2030-10-26T22:00:00", 2),
                ("2030-10-27T23:00:00", 1),
            ][..],
        ),
        (
            "week",
            &[
                ("2030-03-03T23:00:00", 2),
                ("2030-03-24T23:00:00", 3),
                ("2030-03-31T22:00:00", 1),
                ("2030-10-20T22:00:00", 2),
                ("2030-10-27T23:00:00", 1),
            ][..],
        ),
        (
            "month",
            &[
                ("2030-02-28T23:00:00", 5),
                ("2030-03-31T22:00:00", 1),
                ("2030-09-30T22:00:00", 3),
            ][..],
        ),
        (
            "quarter",
            &[
                ("2029-12-31T23:00:00", 5),
                ("2030-03-31T22:00:00", 1),
                ("2030-09-30T22:00:00", 3),
            ][..],
        ),
        ("year", &[("2029-12-31T23:00:00", 9)][..]),
    ] {
        let bucket = format!("date_bucket(on, '{unit}', 'Europe/Berlin')");
        let got = groups(s, keyed(&bucket), &format!("grouping by `{bucket}`")).await?;
        let want = want(starts);
        ensure!(
            got == want,
            "grouped by `{bucket}`, find answered\n  {got:?}\nand expected are\n  {want:?}"
        );
    }
    // Havana's clocks skip the midnight of 2030-03-10: its day starts at
    // 01:00, 05:00 in UTC.
    let mut havana = keyed("date_bucket(on, 'day', 'America/Havana')");
    havana.filter = Some(Condition::Text("on < '2030-03-11T00:00:00Z'".into()));
    let got = groups(s, havana, "grouping by Havana's days").await?;
    let mut expected = want(&[("2030-03-09T05:00:00", 1), ("2030-03-10T05:00:00", 1)]);
    expected.pop();
    ensure!(
        got == expected,
        "grouped by Havana's days, find answered {got:?}; expected are {expected:?}"
    );
    // A derived field holds the local day; without a zone, the UTC day.
    let c = l.read("entry", "c").await?;
    let value = |f| crate::fixture::value(&c, f).cloned();
    ensure!(
        value("local") == Some(json!("2030-03-30T23:00:00.000000Z"))
            && value("utc") == Some(json!("2030-03-31T00:00:00.000000Z")),
        "`c`, at 2030-03-31T21:30Z, is in Berlin's day from 2030-03-30T23:00Z and in the UTC \
         day of 2030-03-31; it holds {:?}",
        c.fields
    );
    // A view's group term and a trigger's `when` may name a zone.
    let local = |zone: &str| {
        json!({"declare": "type", "name": "daily", "key": ["day"],
               "fields": [field("day", "date_time"), field("n", "number")],
               "view": {"source": "entry", "measures": [{"name": "n", "expr": "count()"}],
                        "group_by": [{"name": "day",
                                      "expr": format!("date_bucket(on, 'day', '{zone}')")}]}})
    };
    l.declare_json(local("Europe/Berlin")).await?;
    let key = lakelands_api::key::key_component(&json!("2030-03-30T23:00:00.000000Z"));
    let day = l.read("daily", &key.unwrap_or_default()).await?;
    ensure!(
        crate::fixture::value(&day, "n") == Some(&json!(2)),
        "the view grouped by Berlin's days holds two entries on 2030-03-31; it holds {:?}",
        day.fields
    );
    let trigger = |zone: &str| {
        json!({"declare": "trigger", "name": "sunday", "on": "entry",
               "when": format!("date_bucket(on, 'day', '{zone}') = '2030-03-30T23:00:00Z'")})
    };
    l.declare_json(trigger("Europe/Berlin")).await?;
    for (key, fires) in [("c", true), ("d", false)] {
        let at = l.upsert("entry", key, json!({"amount": "2"})).await?;
        let events = crate::fixture::events_from(s, at.position()).await?;
        let fired = events.iter().any(|e| {
            matches!(&e.body,
            EventBody::TriggerFired { trigger, .. } if trigger.as_str() == "sunday")
        });
        ensure!(
            fired == fires,
            "a trigger whose `when` is Berlin's day of 2030-03-31 fires at `{key}`: {fires}; \
             it fired: {fired}"
        );
    }
    // A zone the database does not name, wherever date_bucket is called.
    let unknown = "Mars/Olympus";
    let refusal = json!({"code": "bucket_zone", "zone": unknown});
    let bucket = format!("date_bucket(on, 'day', '{unknown}')");
    let read = cat
        .find(own, &TypeName::from("entry"), keyed(&bucket))
        .await;
    refused_like("a read grouped by an unknown zone", read, &refusal)?;
    let mut viewed = local("Europe/Berlin");
    viewed["name"] = json!("seen");
    viewed["view"]["where"] = json!(format!("{bucket} is not null"));
    for (what, declared) in [
        (
            "a derived field",
            json!({"declare": "type", "name": "far", "fields": [
                field("on", "date_time"), derived("day", &bucket)]}),
        ),
        ("a view's group term", local(unknown)),
        ("a view's `where`", viewed),
        ("a trigger's `when`", trigger(unknown)),
    ] {
        let before = s.head().await.must("the head")?;
        let declared = serde_json::from_value::<Declaration>(declared)
            .doing(format!("{what} does not read"))?;
        let answer = cat.declare(own, declared).await;
        refused_like(&format!("{what} in an unknown zone"), answer, &refusal)?;
        head_unmoved(s, before, &format!("{what} in an unknown zone")).await?;
    }
    Ok(())
}

/// Dates around a month's end and two Mondays, each of 1.25, and one
/// undated.
const DATED: [(&str, &str); 4] = [
    ("a", "2030-06-30"),
    ("b", "2030-07-01"),
    ("c", "2030-07-14"),
    ("d", "2030-07-15"),
];

async fn a_date_is_bucketed_as_the_same_date_in_a_zone(store: Store) -> Held {
    let (s, l) = (store.as_ref(), Lake::of(store.as_ref()));
    let field = |n: &str, k: &str| json!({"name": n, "type": {"kind": k}});
    l.declare_json(json!({"declare": "type", "name": "entry", "fields": [
        field("on", "date"), field("amount", "decimal"),
        {"name": "local", "type": {"kind": "date_time"}, "authority": "derived",
         "derived": "date_bucket(on, 'day', 'America/New_York')", "depends_on": ["on"]}]}))
        .await?;
    for (k, on) in DATED {
        l.upsert("entry", k, json!({"on": on, "amount": "1.25"}))
            .await?;
    }
    l.upsert("entry", "undated", json!({"amount": "1.25"}))
        .await?;
    // (the bucket's start, the entries in it), the undated last.
    let want = |starts: &[(&str, u64)]| {
        let mut out: Vec<_> = starts
            .iter()
            .map(|(at, n)| {
                let total = dec("1.25") * rust_decimal::Decimal::from(*n);
                (Some(format!("{at}:00:00.000000Z")), *n, total)
            })
            .collect();
        out.push((None, 1, dec("1.25")));
        out
    };
    for (unit, zone, starts) in [
        (
            "day",
            "America/New_York",
            &[
                ("2030-06-30T04", 1),
                ("2030-07-01T04", 1),
                ("2030-07-14T04", 1),
                ("2030-07-15T04", 1),
            ][..],
        ),
        (
            "week",
            "America/New_York",
            &[
                ("2030-06-24T04", 1),
                ("2030-07-01T04", 1),
                ("2030-07-08T04", 1),
                ("2030-07-15T04", 1),
            ][..],
        ),
        (
            "month",
            "America/New_York",
            &[("2030-06-01T04", 1), ("2030-07-01T04", 3)][..],
        ),
        (
            "month",
            "Pacific/Honolulu",
            &[("2030-06-01T10", 1), ("2030-07-01T10", 3)][..],
        ),
        (
            "day",
            "Europe/Berlin",
            &[
                ("2030-06-29T22", 1),
                ("2030-06-30T22", 1),
                ("2030-07-13T22", 1),
                ("2030-07-14T22", 1),
            ][..],
        ),
    ] {
        let bucket = format!("date_bucket(on, '{unit}', '{zone}')");
        let got = groups(s, keyed(&bucket), &format!("grouping by `{bucket}`")).await?;
        let want = want(starts);
        ensure!(
            got == want,
            "grouped by `{bucket}`, find answered\n  {got:?}\nand expected are\n  {want:?}"
        );
    }
    // A `where` selects New York's July: the three dates in it.
    let mut july = keyed("date_bucket(on, 'month')");
    july.filter = Some(Condition::Text(
        "date_bucket(on, 'month', 'America/New_York') = '2030-07-01T04:00:00Z'".into(),
    ));
    let got = groups(s, july, "selecting New York's July").await?;
    let expected = vec![(Some("2030-07-01T00:00:00.000000Z".into()), 3, dec("3.75"))];
    ensure!(
        got == expected,
        "a `where` on New York's July selected {got:?}; expected are {expected:?}"
    );
    // A derived field holds New York's day of the date.
    let d = l.read("entry", "d").await?;
    ensure!(
        crate::fixture::value(&d, "local") == Some(&json!("2030-07-15T04:00:00.000000Z")),
        "`d`, on 2030-07-15, is in New York's day from 2030-07-15T04:00Z; it holds {:?}",
        d.fields
    );
    // A view's group term keeps the same day.
    l.declare_json(json!({"declare": "type", "name": "daily", "key": ["day"],
        "fields": [field("day", "date_time"), field("n", "number")],
        "view": {"source": "entry", "measures": [{"name": "n", "expr": "count()"}],
                 "group_by": [{"name": "day",
                               "expr": "date_bucket(on, 'day', 'America/New_York')"}]}}))
        .await?;
    let key = lakelands_api::key::key_component(&json!("2030-07-15T04:00:00.000000Z"));
    let day = l.read("daily", &key.unwrap_or_default()).await?;
    ensure!(
        crate::fixture::value(&day, "n") == Some(&json!(1)),
        "the view grouped by New York's days holds one entry on 2030-07-15; it holds {:?}",
        day.fields
    );
    Ok(())
}
