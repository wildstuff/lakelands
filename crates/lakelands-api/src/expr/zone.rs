//! The local calendar a `date_bucket` unit is cut in when it names a time
//! zone, as in `date_bucket(t, 'day', 'Europe/Berlin')`, and the lake's
//! calendar day, which `today()` and aging read in the lake's `zone`
//! (`docs/decisions/101-a-lake-keeps-its-calendar-in-one-named-zone.md`).
//!
//! A zone is named as the IANA time-zone database names it, and only that
//! database's copy built into Lakelands is read: never the host's, nor a
//! zone the environment names, so a bucket starts at the same instant on
//! every engine and on every host. A local day starts at its local
//! midnight, or where a change of offset first leaves one, so it is 23 or
//! 25 hours long on the days the offset changes.
//!
//! The arithmetic of `add_months` and `end_of` is here too ([`moved`]), on
//! the same calendar.

use std::sync::OnceLock;

use jiff::SignedDuration;
use jiff::civil::{Date, DateTime, datetime};
use jiff::tz::{TimeZone, TimeZoneDatabase};

/// The name the IANA gives the release of the database built in, such as
/// `2026e`: what a lake records of the copy that cut a kept view's local
/// buckets, so that a writer under another folds the view again (098).
pub fn copy() -> &'static str {
    jiff_tzdb::VERSION.unwrap_or("unnamed")
}

/// Whether the build names the release of its database, the name [`copy`]
/// answers: a build that names none cannot be shown to hold the copy a
/// lake records, so a writer under it folds every kept zoned view again.
pub fn named() -> bool {
    jiff_tzdb::VERSION.is_some()
}

/// The built-in database; it keeps every zone it has read.
fn database() -> &'static TimeZoneDatabase {
    static DATABASE: OnceLock<TimeZoneDatabase> = OnceLock::new();
    DATABASE.get_or_init(TimeZoneDatabase::bundled)
}

/// The zone of that name, if the database names it.
fn zone(name: &str) -> Option<TimeZone> {
    database().get(name).ok()
}

/// Whether the database names a zone `name`.
pub fn known(name: &str) -> bool {
    zone(name).is_some()
}

/// The instant, in microseconds since 1970 in UTC, at which the local
/// `unit` of `zone` holding the instant `t` starts: the local day's start,
/// the local Monday's, or the local first of the month, of the quarter's
/// first month, or of January. `None` for a zone or unit it does not know,
/// and for an instant outside the calendar.
pub fn local_start(t: i64, unit: &str, zone_name: &str) -> Option<i64> {
    let tz = zone(zone_name)?;
    let local = jiff::Timestamp::from_microsecond(t)
        .ok()?
        .to_zoned(tz.clone());
    start_of(local.date(), unit, tz)
}

/// The zone a lake reads its calendar day in where it names none.
pub const UTC: &str = "UTC";

/// The day of `zone`'s calendar holding the instant `t`, as a date is
/// read: that date's UTC midnight, in microseconds since 1970. The day
/// starts at local midnight, so it is 23 or 25 hours long where the offset
/// changes. A zone the database does not name, which only a log written
/// under another copy of the database can hold, and an instant outside
/// the calendar are cut in UTC.
pub fn day(t: i64, zone_name: &str) -> i64 {
    const DAY: i64 = 86_400_000_000;
    local_date(t, zone_name).unwrap_or_else(|| t.div_euclid(DAY) * DAY)
}

/// [`day`], where the zone and the instant are known.
fn local_date(t: i64, zone_name: &str) -> Option<i64> {
    let local = jiff::Timestamp::from_microsecond(t)
        .ok()?
        .to_zoned(zone(zone_name)?);
    let midnight = local.date().to_zoned(TimeZone::UTC).ok()?;
    Some(midnight.timestamp().as_microsecond())
}

/// As [`local_start`], for a `date` rather than an instant: the date is
/// that same date in the zone's calendar, not the instant its UTC midnight
/// names, so `2030-07-15` is a day of July 15th in every zone. `t` is the
/// date's UTC midnight, as a date is read.
pub fn date_start(t: i64, unit: &str, zone_name: &str) -> Option<i64> {
    let tz = zone(zone_name)?;
    let utc = jiff::Timestamp::from_microsecond(t)
        .ok()?
        .to_zoned(TimeZone::UTC);
    start_of(utc.date(), unit, tz)
}

/// What [`moved`] does to the local date of an instant.
#[derive(Debug, Clone, Copy)]
pub enum Step<'a> {
    /// `add_months`: this many calendar months on, or back.
    Months(i64),
    /// `end_of`: the start of the last day of this calendar unit.
    End(&'a str),
}

/// `t` moved by `step` in the calendar of `zone_name`, or of UTC with none;
/// `date` says `t` is a `date`'s UTC midnight, which is that same date in
/// every zone. Months keep the local time of day, a day the target month
/// lacks becoming its last; a local time the clocks skip or repeat is read
/// by jiff's `compatible` rule. `None` for a zone or a unit not known, and
/// outside the calendar.
pub fn moved(t: i64, date: bool, step: Step<'_>, zone_name: Option<&str>) -> Option<i64> {
    const EPOCH: DateTime = datetime(1970, 1, 1, 0, 0, 0, 0);
    let tz = match zone_name {
        Some(name) => Some(zone(name)?),
        None => None,
    };
    // UTC is plain civil arithmetic: `jiff::Timestamp` ends a day short of
    // the calendar, and a `date` may hold its last.
    let local = match &tz {
        Some(tz) if !date => {
            let at = jiff::Timestamp::from_microsecond(t).ok()?;
            at.to_zoned(tz.clone()).datetime()
        }
        _ => EPOCH.checked_add(SignedDuration::from_micros(t)).ok()?,
    };
    let to = match step {
        Step::Months(n) => local.checked_add(jiff::Span::new().try_months(n).ok()?),
        Step::End(unit) => Ok(last_day(local.date(), unit)?.at(0, 0, 0, 0)),
    }
    .ok()?;
    match tz {
        Some(tz) => Some(to.to_zoned(tz).ok()?.timestamp().as_microsecond()),
        None => i64::try_from(to.duration_since(EPOCH).as_micros()).ok(),
    }
}

/// The last day of the `unit` holding `day`; a week ends on Sunday.
fn last_day(day: Date, unit: &str) -> Option<Date> {
    let last = |month: i8| Some(Date::new(day.year(), month, 1).ok()?.last_of_month());
    match unit {
        "day" => Some(day),
        "week" => {
            let left = 6 - day.weekday().to_monday_zero_offset();
            day.checked_add(jiff::Span::new().days(left)).ok()
        }
        "month" => Some(day.last_of_month()),
        "quarter" => last((day.month() - 1) / 3 * 3 + 3),
        "year" => last(12),
        _ => None,
    }
}

/// The instant the local `unit` holding the local `day` starts in `tz`.
fn start_of(day: Date, unit: &str, tz: TimeZone) -> Option<i64> {
    let first = |month: i8| Date::new(day.year(), month, 1).ok();
    let starts: Date = match unit {
        "day" => day,
        "week" => day
            .checked_sub(jiff::Span::new().days(day.weekday().to_monday_zero_offset()))
            .ok()?,
        "month" => day.first_of_month(),
        "quarter" => first((day.month() - 1) / 3 * 3 + 1)?,
        "year" => first(1)?,
        _ => return None,
    };
    let start = starts.to_zoned(tz).ok()?.start_of_day().ok()?;
    Some(start.timestamp().as_microsecond())
}
