//! The clock seam: one injectable source of "now", and the age
//! arithmetic Python does in SQL.
//!
//! # Why this exists before the command that needs it
//!
//! The write-path design document (*The write path: what porting it
//! actually requires*, 2026-10-15) names this as the first of three
//! pieces of work, ahead of any write. Two separate things need it:
//!
//! - **`summary` cannot be verified without it.** Its output carries
//!   relative ages computed from the clock, so two runs a minute apart
//!   disagree with each other and a byte diff against Python is
//!   meaningless. The README has deferred the command for exactly that
//!   reason since the porting order was written.
//! - **A state-diff harness cannot verify a write without it.**
//!   `commit_hash` is `sha256(f"{id}-{message}-{time.time()}")`, and
//!   every write stamps `datetime('now')`. With a real clock on both
//!   sides, the columns most likely to be wrong are the ones a diff has
//!   to exclude.
//!
//! The document's advice is to build the seam against a *read* command,
//! where being wrong is free, which is what pins it here rather than in
//! the first writer.
//!
//! # Why the arithmetic is reimplemented rather than delegated
//!
//! Python asks the database:
//!
//! ```sql
//! SELECT (julianday('now') - julianday(?)) * 24 AS hours
//! ```
//!
//! That is a SQLite function. Postgres has no `julianday`, so keeping
//! the computation in SQL would mean two expressions that have to agree
//! about leap years and about what an unparseable timestamp does — the
//! same shape as the `search content` problem, where two engines'
//! answers to one question differed and the fix was to stop asking
//! them. The arithmetic is 20 lines and has no dialect.
//!
//! It is also the one piece here that *must* be exact rather than
//! merely reasonable, because every age string in `summary` is derived
//! from it. So it is checked against CPython driving SQLite, as an
//! `#[ignore]`d oracle test in the same style as the `difflib` one —
//! see `tests/clock_parity.rs`.
//!
//! # What a timestamp is in this database
//!
//! Every column this reads is written by SQLite's `CURRENT_TIMESTAMP`
//! or `datetime('now')`, both of which produce `YYYY-MM-DD HH:MM:SS`
//! in **UTC**. Measured across the five tables `summary` reads: 19
//! characters, no exceptions, no offsets. The parser accepts the `T`
//! separator, fractional seconds, a trailing `Z` and a `±HH:MM` offset
//! as well, because SQLite does and because a column this code does
//! not read yet may carry one. The offset is applied rather than
//! ignored — `06:30:00+02:00` is 04:30 UTC to SQLite, a *different
//! instant* and not a decoration — which is the only reading that
//! keeps a future caller from getting a two-hour error silently.
//!
//! An unparseable timestamp yields `None`, which is what SQLite's
//! `julianday` returns for one it cannot read. Python turns that NULL
//! into `('unknown', 'stale')` and so does [`Clock::age_hint`].
//!
//! # The float error is part of the answer
//!
//! A Julian Day is about 2.46 million, so an `f64` resolves it to
//! roughly 47 microseconds — and `_age_hint` truncates. The two meet
//! at every exact boundary, and the result is visible in the output:
//!
//! ```text
//! sqlite> SELECT CAST((julianday('2026-10-17 12:00:00')
//!                    - julianday('2026-10-17 11:59:00')) * 24 * 60 AS INTEGER);
//! 0
//! sqlite> SELECT CAST((julianday('2026-10-17 12:00:00')
//!                    - julianday('2026-10-17 11:00:00')) * 24 AS INTEGER);
//! 0
//! ```
//!
//! So a row stamped exactly one minute ago renders `0min ago`, and one
//! stamped exactly an hour ago does not reach the `hours < 1` test's
//! other side — it renders `59min ago`, classified fresh. Both are
//! what `templedb summary` prints today.
//!
//! That is why this module holds the instant as **integer
//! milliseconds** and divides by 86,400,000 to get a Julian Day, which
//! is what SQLite does internally (`sqlite3_int64 iJD`). Computing the
//! same quantity a more natural way — add the day fraction to the
//! epoch constant — lands a few ulp off, which is invisible everywhere
//! except at exactly the boundaries where truncation makes it a
//! different string. Reproducing the arithmetic is the only way to
//! reproduce the output.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

/// Override "now" with a fixed `YYYY-MM-DD HH:MM:SS` UTC timestamp.
///
/// `TEMPLEDB_RS_`-prefixed rather than `TEMPLEDB_`, because it must not
/// be mistaken for something the Python implementation reads: a
/// variable that silently pins one binary's clock and not the other's
/// would make a parity run look like agreement.
pub const NOW_ENV: &str = "TEMPLEDB_RS_NOW";

/// Milliseconds from the start of the Julian era to the Unix epoch:
/// `2440587.5 * 86_400_000`, exactly, and well inside an `i64`.
const JD_EPOCH_MS: i64 = 210_866_760_000_000;

const MS_PER_DAY: i64 = 86_400_000;

/// How fresh something is, as Python's `_age_hint` classifies it.
///
/// The thresholds are a caller's argument rather than a constant here,
/// because the two callers disagree by two orders of magnitude: the
/// doctor pane considers an hour stale and the reconcile pane allows a
/// week.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Ok,
    Stale,
    Ancient,
    Never,
}

/// A rendered age and its classification: `("3h ago", Stale)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Age {
    pub text: String,
    pub freshness: Freshness,
}

/// One instant, injectable.
///
/// Held as integer milliseconds since the start of the Julian era,
/// which is SQLite's own representation — see the note on float error
/// above. Converting to a Julian Day happens at the subtraction, once,
/// so the rounding is in one place and is the same rounding SQLite
/// performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    ms: i64,
}

impl Clock {
    /// The wall clock, as `julianday('now')` would read it.
    pub fn system() -> Clock {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            // Before 1970 the only honest answer is a negative offset,
            // and `duration_since` cannot express one. A clock set that
            // far back is not a case worth a branch at every call site.
            .map_or(0, |d| d.as_millis() as i64);
        Clock {
            ms: JD_EPOCH_MS + ms,
        }
    }

    /// A fixed instant, from a `YYYY-MM-DD HH:MM:SS` UTC timestamp.
    pub fn at(timestamp: &str) -> Result<Clock> {
        let ms =
            julian_day_ms(timestamp).with_context(|| format!("not a timestamp: {timestamp:?}"))?;
        Ok(Clock { ms })
    }

    /// This instant as a Julian Day, the way `julianday()` returns it.
    fn jd(&self) -> f64 {
        self.ms as f64 / MS_PER_DAY as f64
    }

    /// [`Clock::at`] the value of `TEMPLEDB_RS_NOW`, or
    /// [`Clock::system`] when it is unset.
    ///
    /// An empty value falls back rather than erroring, matching how
    /// `conn.rs` treats an empty `TEMPLEDB_PATH`: an exported-but-empty
    /// variable is how a shell says "unset", and reading it as a
    /// malformed timestamp would fail every command in a directory
    /// whose `.envrc` mentions it.
    pub fn from_env() -> Result<Clock> {
        match std::env::var(NOW_ENV) {
            Ok(v) if !v.trim().is_empty() => Clock::at(v.trim()),
            _ => Ok(Clock::system()),
        }
    }

    /// This instant as `YYYY-MM-DD HH:MM:SS`, the format every
    /// timestamp column in the database is written in.
    ///
    /// Seconds are truncated, not rounded, because `datetime('now')`
    /// truncates.
    pub fn now_timestamp(&self) -> String {
        timestamp_of_ms(self.ms)
    }

    /// This instant as `time.time()` would return it: seconds since the
    /// Unix epoch, fractional.
    ///
    /// The one place a Python *float* rather than a SQLite timestamp is
    /// the thing being reproduced. `vcs commit`'s id is
    /// `sha256(f"{slug}:{branch}:{message}:{time.time()}")[:16].upper()`,
    /// so the float's decimal rendering is an input to a hash and a
    /// digit's difference changes every character of the answer.
    ///
    /// Resolution is milliseconds, not microseconds, because that is
    /// what this type holds — see the note at the top of the module on
    /// why the representation is SQLite's and not a more natural one.
    /// `time.time()` is finer, so the two implementations cannot produce
    /// the same id for the same *wall clock* instant; they produce the
    /// same id for the same *stated* instant, which is what
    /// [`NOW_ENV`] pins and what a test can assert.
    pub fn unix_seconds(&self) -> f64 {
        (self.ms - JD_EPOCH_MS) as f64 / 1000.0
    }

    /// `(julianday('now') - julianday(ts)) * 24`, to the bit.
    ///
    /// Both operands are rounded to `f64` *before* the subtraction,
    /// because that is the order the SQL does it in and the order is
    /// what decides the last digit.
    ///
    /// `None` for a timestamp SQLite could not parse either.
    pub fn hours_since(&self, timestamp: &str) -> Option<f64> {
        julian_day(timestamp).map(|then| (self.jd() - then) * 24.0)
    }

    /// `CAST(julianday('now') - julianday(ts) AS INT)`, which is what
    /// `reconciliation_service.listing` computes for its idle column.
    ///
    /// Not `hours_since(..) / 24.0`. The SQL subtracts Julian Days and
    /// truncates; multiplying by 24 and dividing again is two more
    /// roundings, and on a boundary those decide the digit. The same
    /// reasoning as [`Clock::hours_since`] — see the note on float
    /// error at the top of this module.
    pub fn days_since(&self, timestamp: &str) -> Option<i64> {
        julian_day(timestamp).map(|then| (self.jd() - then) as i64)
    }

    /// This instant as `date('now')` renders it: `YYYY-MM-DD`, UTC.
    ///
    /// Compared as a string against `review_after`, which is how the
    /// SQL does it (`review_after <= date('now')`) — so the comparison
    /// is lexicographic and this must be zero-padded, which
    /// [`timestamp_of_ms`] guarantees.
    pub fn today(&self) -> String {
        self.now_timestamp()[..10].to_string()
    }

    /// Python's `_age_hint`, reproduced branch for branch.
    ///
    /// Two details are load-bearing and neither is obvious from the
    /// output:
    ///
    /// - **`int()` truncates toward zero**, so a timestamp in the
    ///   future — which this database does contain, since ingest rows
    ///   are stamped in UTC and can be ahead of a local reading — gives
    ///   `-4min ago` rather than `-5min ago`. Rust's `as i64` truncates
    ///   the same way, which is why there is no `floor` here.
    /// - **The `ancient` cutoff is `threshold * 24`, not 24.** With the
    ///   reconcile pane's threshold of 168 hours that is 4,032 hours —
    ///   168 *days* — so a machine unreconciled for five months still
    ///   renders in hours rather than days. It reads like a bug and it
    ///   is on stdout, so it is reproduced rather than fixed.
    pub fn age_hint(&self, timestamp: Option<&str>, threshold_hours: f64) -> Age {
        let Some(timestamp) = timestamp.filter(|t| !t.is_empty()) else {
            return Age {
                text: "never".to_string(),
                freshness: Freshness::Never,
            };
        };
        let Some(hours) = self.hours_since(timestamp) else {
            return Age {
                text: "unknown".to_string(),
                freshness: Freshness::Stale,
            };
        };
        if hours < 1.0 {
            Age {
                text: format!("{}min ago", (hours * 60.0) as i64),
                freshness: Freshness::Ok,
            }
        } else if hours < threshold_hours {
            Age {
                text: format!("{}h ago", hours as i64),
                freshness: Freshness::Ok,
            }
        } else if hours < threshold_hours * 24.0 {
            Age {
                text: format!("{}h ago", hours as i64),
                freshness: Freshness::Stale,
            }
        } else {
            Age {
                text: format!("{}d ago", (hours / 24.0) as i64),
                freshness: Freshness::Ancient,
            }
        }
    }
}

/// SQLite's `julianday()`, as an exact count of milliseconds since the
/// start of the Julian era — SQLite's own `iJD`.
///
/// `YYYY-MM-DD` with an optional ` HH:MM[:SS[.fff]]`, the separator
/// being a space or `T`, and an optional `Z` or `±HH:MM` suffix.
/// Anything else is `None`, which is what SQLite returns rather than
/// raising.
///
/// The suffixes are here because SQLite reads them as a *different
/// instant*, not as decoration: `julianday('… 06:30:00+02:00')` is
/// 04:30 UTC. Rejecting them would have been defensible — no column
/// this port reads carries one — but a parser that silently differs
/// from the one it is reproducing is the kind of gap that surfaces
/// years later through a column nobody checked.
pub fn julian_day_ms(timestamp: &str) -> Option<i64> {
    let s = timestamp.trim();
    let bytes = s.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    let year: i64 = field(s.get(0..4)?)?;
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let month: i64 = field(s.get(5..7)?)?;
    let day: i64 = field(s.get(8..10)?)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let (mut hour, mut minute, mut ms_of_second) = (0i64, 0i64, 0i64);
    let mut offset_minutes = 0i64;
    if bytes.len() > 10 {
        if bytes[10] != b' ' && bytes[10] != b'T' {
            return None;
        }
        let mut time = s.get(11..)?;

        // Trailing zone, stripped before the time is read so the
        // seconds field does not have to know about it.
        if let Some(rest) = time.strip_suffix('Z').or_else(|| time.strip_suffix('z')) {
            time = rest;
        } else if let Some(at) = time.rfind(['+', '-']) {
            let (rest, zone) = time.split_at(at);
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let zone = &zone[1..];
            let (zh, zm) = zone.split_once(':')?;
            offset_minutes = sign * (field(zh)? * 60 + field(zm)?);
            time = rest;
        }

        let tb = time.as_bytes();
        if tb.len() < 5 || tb[2] != b':' {
            return None;
        }
        hour = field(time.get(0..2)?)?;
        minute = field(time.get(3..5)?)?;
        if tb.len() > 5 {
            if tb[5] != b':' {
                return None;
            }
            // Fractional seconds included: SQLite accepts them, keeps
            // milliseconds, and the subtraction is in days — dropping
            // them would shift an age by up to a second.
            let seconds: f64 = time.get(6..)?.parse().ok()?;
            if !(0.0..60.0).contains(&seconds) {
                return None;
            }
            ms_of_second = (seconds * 1000.0).round() as i64;
        }
        if hour > 24 || minute > 59 {
            return None;
        }
    }

    let days = days_from_civil(year, month, day);
    Some(
        JD_EPOCH_MS
            + days * MS_PER_DAY
            + (hour * 60 + minute - offset_minutes) * 60_000
            + ms_of_second,
    )
}

/// [`julian_day_ms`] as the `f64` `julianday()` hands back.
pub fn julian_day(timestamp: &str) -> Option<f64> {
    julian_day_ms(timestamp).map(|ms| ms as f64 / MS_PER_DAY as f64)
}

/// SQLite's one-argument `datetime(X)`: the time string normalised to
/// `YYYY-MM-DD HH:MM:SS`, or `None` for one it cannot read.
///
/// [`julian_day_ms`] then [`timestamp_of_ms`], which is what SQLite
/// itself does — both functions run the same time-string parser into the
/// same `iJD`, and `datetime` is the one that formats it back. So
/// `datetime(X) IS NULL` and `julianday(X) IS NULL` agree on every
/// input by construction here, as they do there.
///
/// # Why this exists, which is a sort and not a display
///
/// `cli/commands/vcs.py`'s `_active_merges` ends
/// `ORDER BY datetime(started_at)`, and that is a SQLite function with
/// no Postgres equivalent — the same shape as the `julianday` arithmetic
/// this module's header is about, one query over. A port that spelled
/// the ordering in SQL would need two dialects and would be comparing
/// two different normalisations; a port that dropped the call and sorted
/// on the raw column would be a **different order**, not a laxer one.
/// Measured 2026-12-13 over seven generated rows: SQLite answers
/// `ORDER BY datetime(started_at)` as `9, 6, 8, 7, 3, 4, 5` and
/// `ORDER BY started_at` as `6, 9, 7, 8, 5, 4, 3`, which share no
/// position. A `T` separator sorts above a space (0x54 > 0x20) and a
/// `+05:00` suffix moves the instant by five hours while leaving the
/// text where it was.
///
/// So [`crate::active_merges`] sorts in Rust on this, which makes the
/// two backends agree by construction rather than by two SQL strings
/// that have to be kept in step.
///
/// # Why the key is this string and not the millisecond count
///
/// Because `datetime` **truncates**, and the sort is over its output.
/// `2026-12-05 12:00:00.750` and `2026-12-05 12:00:00` are 750 ms apart
/// and are the *same* key — SQLite returns `2026-12-05 12:00:00` for
/// both, so they tie. Sorting on [`julian_day_ms`] would order them and
/// would be wrong about a comparison upstream does not make. Comparing
/// the rendered strings is also exactly order-equivalent to comparing
/// the instants within the range SQLite accepts, because the format is
/// fixed-width, zero-padded and four-digit-year: `julian_day_ms` refuses
/// anything that is not `YYYY-` at byte 4, so no five-digit year can
/// reach `timestamp_of_ms`'s `{year:04}` and break the lexicographic
/// order.
pub fn sqlite_datetime(timestamp: &str) -> Option<String> {
    julian_day_ms(timestamp).map(timestamp_of_ms)
}

/// Milliseconds since the Julian epoch back to `YYYY-MM-DD HH:MM:SS`,
/// truncating sub-second precision the way `datetime('now')` does.
pub fn timestamp_of_ms(ms: i64) -> String {
    let unix_ms = ms - JD_EPOCH_MS;
    let days = unix_ms.div_euclid(MS_PER_DAY);
    let rem = unix_ms.rem_euclid(MS_PER_DAY) / 1000;
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// CPython's
/// `datetime.strptime(s, "%Y-%m-%d %H:%M:%S").replace(tzinfo=utc).timestamp()`.
///
/// `None` where Python raises `ValueError`, which is what its one
/// caller does with it: [`crate::working_state_staleness`] turns the
/// exception into the reason string "cached scan timestamp is
/// unreadable" and rescans.
///
/// # Why this is not [`julian_day`]
///
/// Both parse `YYYY-MM-DD HH:MM:SS` and they are not the same parser,
/// because they are reproductions of two different programs.
/// [`julian_day`] is SQLite's, which is what *writes* this column —
/// `datetime('now')` — and it accepts a `T` separator, fractional
/// seconds and a zone offset. `strptime` is what *reads* it back in
/// `vcs status`, and it accepts none of those: a trailing `Z` is
/// "unconverted data remains" and raises. Using the permissive parser
/// here would make the port call a timestamp readable that upstream
/// rejects, and the two answers are different *commands* — a silent
/// rescan versus a printed reason.
///
/// # The format string is five literals and six fields, and three of
/// them are looser than they look
///
/// `_strptime` builds a regex from the format and the pieces are not
/// fixed-width. `%m`, `%d`, `%H`, `%M` and `%S` each accept **one or
/// two digits**, so `2026-1-2 3:4:5` parses; only `%Y` is exactly four.
/// The literal space becomes `\s+` — `_strptime` substitutes
/// `re.compile(r'\s+')` over the whole format first — so a tab, or
/// three spaces, parses too. And the match is `re.match`, anchored at
/// the start only, with an explicit length check afterwards for the
/// end; so leading whitespace fails on `%Y` and trailing whitespace
/// fails on the length check, by two different mechanisms that happen
/// to agree.
///
/// `%d` has a fifth alternative that is not a digit at all —
/// `3[01]|[12]\d|0[1-9]|[1-9]| [1-9]` — so a **space-padded** day
/// parses: `2026-01- 2 03:04:05` is the 2nd. Reproduced, for four
/// lines, because the alternative is a parser that rejects a string the
/// reference accepts and nothing would ever have found out.
///
/// Two upper bounds are the regex's rather than the calendar's. `%S`
/// matches `60` and `61` for leap seconds, and `%d` matches `31` for
/// every month — in both cases `_strptime` succeeds and the
/// `datetime(...)` constructor underneath `strptime` is what raises.
/// Reproduced as one `None` because the caller cannot tell them apart:
/// `datetime.strptime` is `_strptime_datetime`, which lets both come
/// out as the same `ValueError`.
///
/// # One divergence, named rather than discovered later
///
/// Python's `\d` on a `str` pattern is **Unicode `Nd`**, and `int()`
/// accepts the same set, so `٢٠٢٦-01-02 03:04:05` parses upstream and
/// returns `None` here. Not reproduced, and the reason is that the
/// reproduction costs a Unicode category table: `char::is_numeric` is
/// `N*` rather than `Nd` — it would accept `Ⅻ` and `½`, which Python's
/// `\d` rejects — and `char::to_digit` is ASCII-only, so there is no
/// `std` predicate for the right set and no `str::parse` that reads
/// one. `classify.rs` carries two Python character classes already and
/// pays for them in an oracle over every code point; a third, for a
/// column SQLite's `datetime('now')` writes, would be paying that
/// again for an input no row can hold.
///
/// Exposure is **0**: `vcs_working_state.last_modified` is written only
/// by `datetime('now')`, and measured 2026-11-24 all **1,995 live rows,
/// 75 distinct values**, are ASCII `YYYY-MM-DD HH:MM:SS` — no NULL, no
/// blank, nothing else. The divergence is *pinned* by the
/// oracle rather than merely admitted — if CPython ever stopped
/// accepting it, the test that asserts this one case differs would
/// fail and the note would come down.
pub fn strptime_utc_seconds(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    // `%Y`: exactly four digits, and the anchor. A leading space, a
    // sign or a five-digit year all fail here.
    if b.len() < 4 || !b[..4].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let year: i64 = field(&s[..4])?;
    let mut at = 4;

    // `-%m-%d`, each one to two digits.
    let (month, day) = {
        let next = |at: &mut usize, lo: i64, hi: i64| -> Option<i64> {
            if b.get(*at) != Some(&b'-') {
                return None;
            }
            *at += 1;
            let (v, used) = digits(b, *at, 2)?;
            *at += used;
            if !(lo..=hi).contains(&v) {
                return None;
            }
            Some(v)
        };
        // `%m` is `1[0-2]|0[1-9]|[1-9]`. The range is that
        // alternation's extent.
        let month = next(&mut at, 1, 12)?;
        // `%d` is `3[01]|[12]\d|0[1-9]|[1-9]| [1-9]`, whose last
        // alternative is a space and a digit. Tried after the digit
        // forms, which is the regex's own order.
        let day = match next(&mut at, 1, 31) {
            Some(d) => d,
            None => space_padded_day(b, &mut at)?,
        };
        (month, day)
    };

    // The format's literal space, which `_strptime` turned into `\s+`
    // by substituting over the whole format before compiling it. So at
    // least one, and any number.
    let rest = s.get(at..)?;
    let trimmed = rest.trim_start_matches(python_space);
    if trimmed.len() == rest.len() {
        return None;
    }
    let t = trimmed.as_bytes();
    let mut at = 0usize;

    // `%H:%M:%S`, each one to two digits, the first without a leading
    // separator.
    let (hour, used) = digits(t, at, 2)?;
    at += used;
    let colon = |at: &mut usize, lo: i64, hi: i64| -> Option<i64> {
        if t.get(*at) != Some(&b':') {
            return None;
        }
        *at += 1;
        let (v, used) = digits(t, *at, 2)?;
        *at += used;
        if !(lo..=hi).contains(&v) {
            return None;
        }
        Some(v)
    };
    let minute = colon(&mut at, 0, 59)?;
    // `6[0-1]|[0-5]\d|\d`: the regex's bound, not the calendar's.
    let second = colon(&mut at, 0, 61)?;
    // Python's "unconverted data remains".
    if at != t.len() || hour > 23 {
        return None;
    }
    // What `datetime(...)` refuses after `_strptime` has accepted it.
    if second > 59 || day > days_in_month(year, month) {
        return None;
    }

    let days = days_from_civil(year, month, day);
    // `.timestamp()` on an aware datetime is exact to the microsecond
    // and this has none, so the result is a whole number of seconds —
    // integer arithmetic first and one conversion at the end, rather
    // than accumulating in `f64`.
    Some((days * 86_400 + hour * 3_600 + minute * 60 + second) as f64)
}

/// `%d`'s ` [1-9]` alternative: a space and one digit, 1 through 9.
///
/// Advances `at` past both on success and leaves it alone otherwise,
/// which is the regex engine's backtrack — the digit forms were tried
/// first and failed.
fn space_padded_day(b: &[u8], at: &mut usize) -> Option<i64> {
    // A literal `' '`, not Python's `\s`: the alternative is written
    // with a space in `_strptime`'s table and a space is what it
    // matches. A tab here fails upstream too.
    if b.get(*at) != Some(&b' ') {
        return None;
    }
    let d = *b.get(*at + 1)?;
    if !(b'1'..=b'9').contains(&d) {
        return None;
    }
    *at += 2;
    Some((d - b'0') as i64)
}

/// `Py_UNICODE_ISSPACE`, which is what Python's `\s` means for a `str`
/// pattern.
///
/// `char::is_whitespace` is the Unicode `White_Space` property and the
/// two agree on every code point **except four**: CPython also treats
/// `U+001C`–`U+001F` — the file, group, record and unit separators — as
/// space, and Unicode does not. Spelled out rather than approximated
/// because `trim_start` would have been a one-token answer that is
/// wrong on exactly the four inputs nobody would think to test.
///
/// `pub(crate)` since step 50, which is the second borrower and the
/// first outside this module: `str.strip()` uses the same predicate, so
/// `treecommit::python_tags` splitting `--tags` has to strip the four
/// separators too. Shared rather than re-spelled for `python_float`'s
/// reason — one declarer per fact about CPython — and the code-point
/// sweep in `tests/tree_parity.rs` already pins it.
pub(crate) fn python_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// One to `max` ASCII digits at `at`, with how many were consumed.
///
/// `_strptime`'s field widths: every numeric directive but `%Y` is
/// `one or two digits`, greedy, so `2026-1-23` reads the month as 1 and
/// not as 12.
fn digits(b: &[u8], at: usize, max: usize) -> Option<(i64, usize)> {
    let mut used = 0;
    while used < max && b.get(at + used).is_some_and(u8::is_ascii_digit) {
        used += 1;
    }
    if used == 0 {
        return None;
    }
    let text = std::str::from_utf8(&b[at..at + used]).ok()?;
    Some((text.parse().ok()?, used))
}

/// Days in a proleptic Gregorian month, for the check `datetime`'s
/// constructor makes and `_strptime`'s regex cannot.
fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
///
/// Howard Hinnant's `days_from_civil`, which is the algorithm SQLite's
/// own date code is equivalent to over this range. Written out rather
/// than pulled in: `chrono` would be the port's first dependency beyond
/// `anyhow`, the two drivers and `clap`, for twenty lines that have an
/// exact test oracle.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The inverse of [`days_from_civil`].
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// A fixed-width numeric field: digits only, so `julian_day` rejects
/// `20x6-01-01` rather than reading it as 20.
fn field(s: &str) -> Option<i64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Anchored against values SQLite prints, so this test fails if the
    /// epoch constant or the noon offset is ever "simplified".
    #[test]
    fn julian_day_matches_known_values() {
        assert_eq!(julian_day("1970-01-01 00:00:00"), Some(2_440_587.5));
        assert_eq!(julian_day("2000-01-01 12:00:00"), Some(2_451_545.0));
        assert_eq!(julian_day("2026-10-17 00:00:00"), Some(2_461_330.5));
        // Leap day, and the century rule either side of it.
        assert_eq!(julian_day("2000-02-29 00:00:00"), Some(2_451_603.5));
        assert_eq!(julian_day("1900-03-01 00:00:00"), Some(2_415_079.5));
    }

    #[test]
    fn the_separator_may_be_a_t_and_seconds_may_be_fractional() {
        assert_eq!(
            julian_day("2026-10-17T06:30:00"),
            julian_day("2026-10-17 06:30:00")
        );
        let half = julian_day_ms("2026-10-17 06:30:00.500").unwrap();
        let whole = julian_day_ms("2026-10-17 06:30:00").unwrap();
        assert_eq!(half - whole, 500);
    }

    /// SQLite reads a zone suffix as a different instant, so this is
    /// not cosmetic: `+02:00` is two hours *earlier* in UTC.
    #[test]
    fn a_zone_suffix_moves_the_instant() {
        let utc = julian_day_ms("2026-10-17 06:30:00").unwrap();
        assert_eq!(julian_day_ms("2026-10-17 06:30:00Z"), Some(utc));
        assert_eq!(
            julian_day_ms("2026-10-17 06:30:00+02:00"),
            Some(utc - 2 * 3_600_000)
        );
        assert_eq!(
            julian_day_ms("2026-10-17 06:30:00-05:30"),
            Some(utc + 5 * 3_600_000 + 1_800_000)
        );
    }

    /// Returning `None` rather than erroring is the contract: SQLite's
    /// `julianday` yields NULL for these and Python renders that as
    /// `unknown`.
    #[test]
    fn unparseable_timestamps_are_none_not_errors() {
        for bad in [
            "",
            "not a date",
            "2026-13-01 00:00:00",
            "2026-10-32 00:00:00",
            "20x6-10-17",
            "2026-10-17X06:30:00",
            "2026-10-17 06:30:99",
        ] {
            assert_eq!(julian_day(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_timestamp_survives_the_round_trip() {
        for ts in [
            "1970-01-01 00:00:00",
            "1999-12-31 23:59:59",
            "2000-02-29 12:00:00",
            "2026-10-17 06:30:00",
            "2100-03-01 00:00:01",
        ] {
            assert_eq!(timestamp_of_ms(julian_day_ms(ts).unwrap()), ts);
        }
    }

    #[test]
    fn a_fixed_clock_reads_back_as_itself() {
        let c = Clock::at("2026-10-17 06:30:00").unwrap();
        assert_eq!(c.now_timestamp(), "2026-10-17 06:30:00");
        assert_eq!(c.hours_since("nonsense"), None);
        // Not `== 1.0`, and the sign of the error is not a constant
        // either — which is why this is pinned to the literal double
        // rather than to a tolerance. Through CPython's sqlite3, whose
        // `repr` round-trips exactly:
        //
        //   (julianday('2026-10-17 06:30:00')
        //  - julianday('2026-10-17 05:30:00')) * 24  ->  1.0000000074505806
        //   (julianday('2026-10-17 12:00:00')
        //  - julianday('2026-10-17 11:00:00')) * 24  ->  0.9999999962747097
        //
        // One is above an hour and the other below it, for the same
        // gap — so a tolerance assertion would pass on an
        // implementation that rounds differently and renders a
        // different string at the boundary.
        //
        // Read through the `sqlite3` CLI instead, the first of those
        // prints as `1.000000007450581` under `printf('%.17g')`: its
        // float formatter is not exact at the last digit. The oracle
        // goes through Python for that reason.
        assert_eq!(
            c.hours_since("2026-10-17 05:30:00"),
            Some(1.0000000074505806)
        );
    }

    /// Every branch of `_age_hint`, at the boundaries, with the values
    /// SQLite actually produces.
    ///
    /// The two surprises are both float truncation and both are on
    /// stdout today: **exactly one minute ago renders `0min`**, and
    /// **exactly one hour ago renders `59min` and is classified
    /// fresh** — because `(julianday(a) - julianday(b)) * 24` for a
    /// one-hour gap is `0.99999999…`, which fails `hours < 1` on the
    /// low side. Verified against `sqlite3` directly, and against
    /// CPython in `tests/clock_parity.rs`.
    #[test]
    fn age_hint_reproduces_pythons_branches() {
        let c = Clock::at("2026-10-17 12:00:00").unwrap();
        let hint = |ts: &str| c.age_hint(Some(ts), 1.0);

        assert_eq!(hint("2026-10-17 11:59:00").text, "0min ago");
        assert_eq!(hint("2026-10-17 11:59:00").freshness, Freshness::Ok);
        assert_eq!(hint("2026-10-17 11:00:30").text, "59min ago");
        assert_eq!(hint("2026-10-17 11:00:00").text, "59min ago");
        assert_eq!(hint("2026-10-17 11:00:00").freshness, Freshness::Ok);
        // A hair over the hour does reach the second branch, and at
        // threshold 1 that is `stale` rather than `ok`.
        assert_eq!(hint("2026-10-17 10:59:59").text, "1h ago");
        assert_eq!(hint("2026-10-17 10:59:59").freshness, Freshness::Stale);
        assert_eq!(hint("2026-10-16 12:59:59").text, "23h ago");
        assert_eq!(hint("2026-10-16 12:59:59").freshness, Freshness::Stale);
        assert_eq!(hint("2026-10-16 11:59:59").text, "1d ago");
        assert_eq!(hint("2026-10-16 11:59:59").freshness, Freshness::Ancient);

        // Threshold 168 (the reconcile pane). `ok` for a week, and the
        // `ancient` cutoff is 168 *days* rather than 168 hours,
        // because the branch multiplies the threshold by 24. So a
        // machine unreconciled for three months still renders in
        // hours — 2,184 of them — and only passes 4,032 hours in April
        // of the following year.
        let week = c.age_hint(Some("2026-10-11 12:00:01"), 168.0);
        assert_eq!(
            (week.text.as_str(), week.freshness),
            ("143h ago", Freshness::Ok)
        );
        let months = c.age_hint(Some("2026-07-18 12:00:00"), 168.0);
        assert_eq!(
            (months.text.as_str(), months.freshness),
            ("2184h ago", Freshness::Stale)
        );
        let year = c.age_hint(Some("2026-04-01 12:00:00"), 168.0);
        assert_eq!(
            (year.text.as_str(), year.freshness),
            ("199d ago", Freshness::Ancient)
        );
    }

    #[test]
    fn a_missing_timestamp_is_never_and_a_bad_one_is_unknown() {
        let c = Clock::at("2026-10-17 12:00:00").unwrap();
        assert_eq!(c.age_hint(None, 1.0).freshness, Freshness::Never);
        assert_eq!(c.age_hint(None, 1.0).text, "never");
        assert_eq!(c.age_hint(Some(""), 1.0).freshness, Freshness::Never);
        assert_eq!(c.age_hint(Some("nope"), 1.0).text, "unknown");
        assert_eq!(c.age_hint(Some("nope"), 1.0).freshness, Freshness::Stale);
    }

    /// The live database holds timestamps ahead of a local reading,
    /// because ingest stamps UTC. Python's `int()` truncates toward
    /// zero and so must this: `-4min`, never `-5min`.
    #[test]
    fn a_future_timestamp_truncates_toward_zero() {
        let c = Clock::at("2026-10-17 12:00:00").unwrap();
        assert_eq!(
            c.age_hint(Some("2026-10-17 12:04:30"), 1.0).text,
            "-4min ago"
        );
        assert_eq!(
            c.age_hint(Some("2026-10-17 12:04:30"), 1.0).freshness,
            Freshness::Ok
        );
    }

    #[test]
    fn the_env_override_wins_and_an_empty_one_does_not() {
        // Serialised by construction: one test owns the variable.
        std::env::set_var(NOW_ENV, "2026-01-02 03:04:05");
        assert_eq!(
            Clock::from_env().unwrap().now_timestamp(),
            "2026-01-02 03:04:05"
        );
        std::env::set_var(NOW_ENV, "  ");
        assert!(Clock::from_env().is_ok());
        std::env::set_var(NOW_ENV, "halfway through tuesday");
        let err = Clock::from_env().unwrap_err().to_string();
        assert!(err.contains("not a timestamp"), "{err}");
        std::env::remove_var(NOW_ENV);
    }

    /// The system clock is not asserted against a value — it is
    /// asserted to be a clock: it parses back, and it moves forward.
    #[test]
    fn the_system_clock_produces_a_parseable_timestamp() {
        let ts = Clock::system().now_timestamp();
        assert_eq!(ts.len(), 19, "{ts}");
        let round_tripped = Clock::at(&ts).unwrap();
        assert!(round_tripped.hours_since(&ts).unwrap().abs() < 1e-9);
    }

    /// `strptime` accepts the format the column holds, and the three
    /// looser forms the directives also accept.
    ///
    /// Hermetic, so these are transcription checks;
    /// `clock_parity.rs` compares the same strings against CPython.
    #[test]
    fn strptime_reads_what_the_directives_accept() {
        // The only form `datetime('now')` writes.
        assert_eq!(
            strptime_utc_seconds("1970-01-01 00:00:00"),
            Some(0.0),
            "the epoch itself"
        );
        assert_eq!(
            strptime_utc_seconds("2026-11-24 06:30:00"),
            Some(1_795_501_800.0)
        );
        // One-digit months, days, hours, minutes and seconds: every
        // numeric directive but `%Y` is one-or-two.
        assert_eq!(
            strptime_utc_seconds("2026-1-2 3:4:5"),
            strptime_utc_seconds("2026-01-02 03:04:05")
        );
        // `%d`'s fifth alternative, which is a space and a digit.
        assert_eq!(
            strptime_utc_seconds("2026-01- 2 03:04:05"),
            strptime_utc_seconds("2026-01-02 03:04:05")
        );
        // The literal space is `\s+`.
        assert_eq!(
            strptime_utc_seconds("2026-01-02\t03:04:05"),
            strptime_utc_seconds("2026-01-02 03:04:05")
        );
        assert_eq!(
            strptime_utc_seconds("2026-01-02   03:04:05"),
            strptime_utc_seconds("2026-01-02 03:04:05")
        );
        // `U+001F`, which Python's `\s` matches and Unicode's
        // `White_Space` does not.
        assert_eq!(
            strptime_utc_seconds("2026-01-02\u{1f}03:04:05"),
            strptime_utc_seconds("2026-01-02 03:04:05")
        );
        // A leap year, so the day check is not a fixed table.
        assert!(strptime_utc_seconds("2024-02-29 00:00:00").is_some());
    }

    /// And rejects everything else, including three things SQLite's own
    /// parser accepts.
    ///
    /// The last group is the reason this is not [`julian_day_ms`]: the
    /// parser that writes this column reads all three, and the parser
    /// that reads it back raises on all three — which decides between
    /// two different reasons `vcs status` prints.
    #[test]
    fn strptime_rejects_what_strptime_rejects() {
        for bad in [
            "",
            "not a date",
            "2026-13-01 00:00:00",  // month 13
            "2026-02-30 00:00:00",  // the constructor's calendar check
            "2026-00-01 00:00:00",  // month 0
            "2026-01-00 00:00:00",  // day 0
            "2026-01-02 24:00:00",  // `%H` stops at 23
            "2026-01-02 03:60:00",  // `%M` stops at 59
            "2026-01-02 03:04:60",  // `%S` matches it, `datetime` raises
            "2026-01-02 03:04:62",  // `%S` does not even match it
            "202-01-02 03:04:05",   // `%Y` is exactly four digits
            "20267-01-02 03:04:05", // and not five
            " 2026-01-02 03:04:05", // the match is anchored
            "2026-01-02 03:04:05 ", // "unconverted data remains"
            "2026-01-02 03:04",     // `%S` is not optional
            "2026-01-0203:04:05",   // `\s+` needs one
            "2026/01/02 03:04:05",  // the literals are literal
            // Accepted by SQLite's `julianday`, rejected here.
            "2026-01-02T03:04:05",
            "2026-01-02 03:04:05Z",
            "2026-01-02 03:04:05.500",
        ] {
            assert_eq!(
                strptime_utc_seconds(bad),
                None,
                "{bad:?} should not parse as strptime's format"
            );
        }
        // The three SQLite-only forms really are the ones that differ,
        // which is the half of the claim a rejection list cannot make.
        for sqlite_only in [
            "2026-01-02T03:04:05",
            "2026-01-02 03:04:05Z",
            "2026-01-02 03:04:05.500",
        ] {
            assert!(
                julian_day_ms(sqlite_only).is_some(),
                "{sqlite_only:?} is supposed to be a form SQLite accepts"
            );
        }
    }
}
