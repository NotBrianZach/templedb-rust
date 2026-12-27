//! Differential test of [`templedb_db::Clock`] against the thing it
//! reproduces: CPython running SQLite's `julianday`, then Python's own
//! `_age_hint` arithmetic on the result.
//!
//! # Why an oracle and not a table
//!
//! The unit tests in `clock.rs` pin the boundaries someone thought to
//! write down. What they cannot pin is the part that makes this module
//! hard — a Julian Day is 2.46 million, an `f64` resolves it to about
//! 47 microseconds, and `_age_hint` **truncates**. The two meet at
//! every boundary, and which side of it a given pair of timestamps
//! lands on is not predictable by reading the code:
//!
//! ```text
//! (julianday('2026-10-17 06:30:00') - julianday('2026-10-17 05:30:00')) * 24
//!   -> 1.0000000074505806      # above an hour
//! (julianday('2026-10-17 12:00:00') - julianday('2026-10-17 11:00:00')) * 24
//!   -> 0.9999999962747097      # below it, same gap
//! ```
//!
//! So an implementation that is *correct* to a microsecond still
//! prints a different string from Python's for some inputs. The only
//! way to know this one does not is to ask, over enough pairs that the
//! boundaries get hit, which is what this does: 2,000 of them, half
//! landing on an exact minute, hour or day boundary on purpose.
//!
//! # Why it is `#[ignore]`d
//!
//! It shells out to CPython, and `cargo test` must pass on a machine
//! without an interpreter. Same treatment as `difflib_parity.rs`:
//!
//! ```bash
//! cargo test -p templedb-db --test clock_parity -- --ignored
//! ```
//!
//! `just check` and `nix flake check` both run the ignored set.
//!
//! The SQLite on the reference side is the one the *reference's*
//! interpreter links, because the interpreter is read out of the
//! `templedb` launcher: 3.51.2 on 2026-12-26, against the 3.50.2 this
//! crate bundles. Until step 91 this ran `PATH`'s `python3` and named
//! its 3.53.3 as "the pairing that matters", which it was not: the
//! installed `templedb` never loads that library. A disagreement
//! traceable to the version gap would be a real finding, and this is
//! the only place in the tree where the two versions are compared.

use std::io::Write;
use std::process::{Command, Stdio};

use templedb_db::Clock;

/// The interpreter the installed `templedb` launcher `exec`s, or
/// `$TEMPLEDB_ORACLE_PYTHON` where there is no launcher to read.
///
/// Not `python3` from `PATH`: the launcher runs CPython 3.13.15 and the
/// dev shell's `python3` is 3.14.7, so `PATH` answers for a standard
/// library, and a linked SQLite, that the reference does not use.
///
/// The variable is for `nix flake check`, whose sandbox has no
/// `templedb`; flake.nix sets it. The launcher wins when both exist, so
/// an exported variable cannot move `just oracle` off the reference.
/// With neither, this panics: falling back to `python3` would pass
/// against the wrong interpreter and say nothing.
fn reference_python() -> String {
    let which = Command::new("sh")
        .arg("-c")
        .arg("command -v templedb")
        .output()
        .expect("sh must be available");
    if !which.status.success() {
        return std::env::var("TEMPLEDB_ORACLE_PYTHON").unwrap_or_else(|_| {
            panic!(
                "no `templedb` on PATH to read the reference interpreter from, and \
                 TEMPLEDB_ORACLE_PYTHON does not name one"
            )
        });
    }
    let launcher = String::from_utf8(which.stdout).unwrap().trim().to_string();
    let script = std::fs::read_to_string(&launcher)
        .unwrap_or_else(|e| panic!("cannot read the templedb launcher at {launcher}: {e}"));
    script
        .lines()
        .find_map(|line| line.strip_prefix("exec \"")?.split_once('"'))
        .map(|(path, _)| path.to_string())
        .unwrap_or_else(|| {
            panic!(
                "no `exec \"<interpreter>\"` line in {launcher}; the wrapper's shape has changed"
            )
        })
}

/// The oracle. `_age_hint`'s arithmetic, transcribed from
/// `src/cli/commands/summary.py`, over `julianday` from the same
/// `sqlite3` the Python implementation uses.
///
/// Returns one line per case: the hours as a `repr` (exact, unlike
/// `%.17g` through the `sqlite3` CLI — which misprints the last digit
/// and would make this harness lie), then the rendered age and its
/// freshness class.
const ORACLE: &str = r#"
import sys, sqlite3
db = sqlite3.connect(":memory:")

def age_hint(now, ts, threshold_hours):
    # summary.py:450, with julianday('now') replaced by an injected
    # instant so the comparison is deterministic. Everything else is
    # character for character.
    if not ts:
        return ('never', 'never')
    row = db.execute(
        "SELECT (julianday(?) - julianday(?)) * 24 AS hours", (now, ts)
    ).fetchone()
    hours = row[0] if row else None
    if hours is None:
        return ('unknown', 'stale')
    if hours < 1:
        return (f"{int(hours * 60)}min ago", 'ok')
    if hours < threshold_hours:
        return (f"{int(hours)}h ago", 'ok')
    if hours < threshold_hours * 24:
        return (f"{int(hours)}h ago", 'stale')
    return (f"{int(hours / 24)}d ago", 'ancient')

for line in sys.stdin:
    now, ts, threshold = line.rstrip("\n").split("\t")
    row = db.execute(
        "SELECT (julianday(?) - julianday(?)) * 24", (now, ts)
    ).fetchone()
    hours = row[0]
    text, freshness = age_hint(now, ts, float(threshold))
    print(f"{hours!r}\t{text}\t{freshness}")
"#;

/// Deterministic PRNG, same reasoning as `difflib_parity.rs`: a fixed
/// seed makes a failure reproducible, and `rand` would be a dependency
/// for sixteen bits of arithmetic.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Seconds since 1970 as `YYYY-MM-DD HH:MM:SS`, built with the module's
/// own conversion. Using it here rather than a second implementation
/// is deliberate: if it were wrong, the round-trip unit test would
/// fail first, and a second copy would only ever agree with itself.
fn stamp(unix_seconds: i64) -> String {
    templedb_db::timestamp_of_ms(210_866_760_000_000 + unix_seconds * 1000)
}

/// Pairs of `(now, then, threshold)`, half of them landing exactly on
/// a minute, hour or day boundary.
///
/// The exact ones are the point. Random timestamps are microseconds
/// away from a truncation boundary essentially never, so a harness
/// built only from them would pass on an implementation that computes
/// the age a slightly different way — which is the one failure mode
/// this module has.
fn cases() -> Vec<(String, String, f64)> {
    let mut rng = Lcg(0x5EED_C10C);
    // 2026-10-17 12:00:00 UTC, within the range the live data covers.
    const BASE: i64 = 1_792_756_800;
    let thresholds = [1.0, 24.0, 168.0];
    let mut out = Vec::new();

    for i in 0..2000u64 {
        let now = BASE + rng.below(400 * 86_400) as i64 - 200 * 86_400;
        let gap = match i % 4 {
            // Exactly n minutes, hours, days: the boundaries.
            0 => 60 * (1 + rng.below(240)) as i64,
            1 => 3_600 * (1 + rng.below(100)) as i64,
            2 => 86_400 * (1 + rng.below(400)) as i64,
            // And an arbitrary offset, including the occasional
            // future timestamp — the live database has those, because
            // ingest stamps UTC.
            _ => rng.below(400 * 86_400) as i64 - 10 * 86_400,
        };
        let threshold = thresholds[(rng.below(3)) as usize];
        out.push((stamp(now), stamp(now - gap), threshold));
    }
    out
}

fn freshness_name(f: templedb_db::Freshness) -> &'static str {
    match f {
        templedb_db::Freshness::Ok => "ok",
        templedb_db::Freshness::Stale => "stale",
        templedb_db::Freshness::Ancient => "ancient",
        templedb_db::Freshness::Never => "never",
    }
}

#[test]
#[ignore = "needs python3 as the reference oracle"]
fn age_strings_match_cpython_driving_sqlite() {
    let cases = cases();
    let mut input = String::new();
    for (now, then, threshold) in &cases {
        input.push_str(&format!("{now}\t{then}\t{threshold}\n"));
    }

    let mut child = Command::new(reference_python())
        .arg("-c")
        .arg(ORACLE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the reference interpreter must start");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "oracle failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected = String::from_utf8(output.stdout).unwrap();
    let expected: Vec<&str> = expected.lines().collect();
    assert_eq!(
        expected.len(),
        cases.len(),
        "oracle returned the wrong count"
    );

    let mut exact_hits = 0usize;
    for ((now, then, threshold), want) in cases.iter().zip(expected) {
        let (want_hours, want_text, want_fresh) = {
            let mut it = want.split('\t');
            (it.next().unwrap(), it.next().unwrap(), it.next().unwrap())
        };
        let clock = Clock::at(now).unwrap();
        let hours = clock.hours_since(then).unwrap();
        let age = clock.age_hint(Some(then), *threshold);

        // The float first, because if the arithmetic diverges the age
        // string will too and the hours say *why*. Compared through
        // Python's repr, which round-trips, so this is a bit-for-bit
        // comparison of the two doubles.
        let want_hours: f64 = want_hours.parse().unwrap();
        assert_eq!(
            hours.to_bits(),
            want_hours.to_bits(),
            "hours differ for {now} - {then}: {hours:.17} vs {want_hours:.17}"
        );
        assert_eq!(age.text, want_text, "age differs for {now} - {then}");
        assert_eq!(
            freshness_name(age.freshness),
            want_fresh,
            "freshness differs for {now} - {then}"
        );
        if hours.fract() == 0.0 || (hours * 60.0).fract() == 0.0 {
            exact_hits += 1;
        }
    }

    // A harness that never lands on a boundary would pass against a
    // wrong implementation, so assert it landed on some. This is the
    // mutation check built in: it fails if the generator is ever
    // changed in a way that stops producing exact gaps.
    assert!(
        exact_hits > 100,
        "only {exact_hits} cases landed on an exact boundary — the \
         generator is no longer testing what this file is for"
    );
}

/// The other direction: every timestamp in the five tables `summary`
/// reads must parse to the same instant SQLite gives it.
///
/// Formats rather than values, so it is cheap and needs no database:
/// the point is that the parser accepts what SQLite accepts and
/// rejects what it rejects, including the zone suffixes no column here
/// carries yet.
#[test]
#[ignore = "needs python3 as the reference oracle"]
fn julianday_agrees_on_every_format_sqlite_accepts() {
    const FORMATS: &[&str] = &[
        "2026-10-17 06:30:00",
        "2026-10-17T06:30:00",
        "2026-10-17 06:30:00.500",
        "2026-10-17 06:30:00.123",
        "2026-10-17 06:30:00Z",
        "2026-10-17 06:30:00+02:00",
        "2026-10-17 06:30:00-05:30",
        "1970-01-01 00:00:00",
        "2000-02-29 12:00:00",
        "1900-03-01 00:00:00",
        "2100-12-31 23:59:59",
        // Rejected by both, which is as much of the contract as the
        // accepted ones: these come back NULL and render `unknown`.
        "",
        "not a date",
        "2026-13-01 00:00:00",
        "20x6-10-17",
    ];

    let input = FORMATS.join("\n");
    let mut child = Command::new(reference_python())
        .arg("-c")
        .arg(
            r#"
import sys, sqlite3
db = sqlite3.connect(":memory:")
for line in sys.stdin.read().split("\n"):
    v = db.execute("SELECT julianday(?)", (line,)).fetchone()[0]
    print("NULL" if v is None else repr(v))
"#,
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the reference interpreter must start");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let expected = String::from_utf8(output.stdout).unwrap();

    for (format, want) in FORMATS.iter().zip(expected.lines()) {
        match templedb_db::julian_day(format) {
            None => assert_eq!(want, "NULL", "{format:?} should not parse"),
            Some(jd) => {
                let want: f64 = want
                    .parse()
                    .unwrap_or_else(|_| panic!("{format:?}: SQLite said {want}, port said {jd}"));
                assert_eq!(
                    jd.to_bits(),
                    want.to_bits(),
                    "{format:?}: {jd:.17} vs {want:.17}"
                );
            }
        }
    }
}

/// The other parser: CPython's `strptime`, which is what reads
/// `vcs_working_state.last_modified` back.
///
/// A third oracle in this file rather than a fourth file, because the
/// subject is the same column and the same question — what instant is
/// this text — asked by the other of the two programs that touch it.
/// SQLite's `datetime('now')` writes it and CPython's `strptime` reads
/// it, and [`julianday_agrees_on_every_format_sqlite_accepts`] above
/// already pins the writer's side; this pins the reader's.
///
/// Formats rather than values again, and the set is chosen so that
/// three groups are present: strings both parsers accept, strings
/// `strptime` accepts and `julianday` does not (`%d`'s space-padded
/// form, the one-digit directives), and strings `julianday` accepts and
/// `strptime` does not (`T`, `Z`, fractional seconds). The third group
/// is the reason the port carries two parsers.
///
/// # The one case this port is known to answer differently
///
/// `٢٠٢٦-01-02 03:04:05` — Arabic-Indic digits — parses upstream,
/// because Python's `\d` on a `str` pattern is Unicode `Nd` and `int()`
/// reads the same set. It returns `None` here, for the reason
/// [`templedb_db::strptime_utc_seconds`] records: there is no `std`
/// predicate for `Nd` and the column cannot hold one. The divergence is
/// **asserted** rather than skipped, so if CPython ever stopped
/// accepting it this test fails and the note comes down with it.
#[test]
#[ignore = "needs python3 as the reference oracle"]
fn strptime_agrees_on_every_format_cpython_accepts() {
    /// The one input the two sides are expected to disagree about.
    const UNICODE_DIGITS: &str = "\u{0662}\u{0660}\u{0662}\u{0666}-01-02 03:04:05";

    let formats: Vec<String> = [
        // The only form `datetime('now')` writes, at three instants.
        "1970-01-01 00:00:00",
        "2026-11-24 06:30:00",
        "2038-01-19 03:14:08",
        "1969-12-31 23:59:59",
        // The loose directives.
        "2026-1-2 3:4:5",
        "2026-01- 2 03:04:05",
        "2026-1- 2 3:4:5",
        "2026-01-02\t03:04:05",
        "2026-01-02   03:04:05",
        "2026-01-02\u{1f}03:04:05",
        "2026-01-02\u{0c}03:04:05",
        "2026-01-02\u{a0}03:04:05",
        // Calendar edges, where `_strptime` accepts and the
        // `datetime` constructor is what decides.
        "2024-02-29 00:00:00",
        "2026-02-29 00:00:00",
        "1900-02-29 00:00:00",
        "2000-02-29 00:00:00",
        "2026-02-30 00:00:00",
        "2026-04-31 00:00:00",
        "2026-01-31 00:00:00",
        // The field bounds, each one from both sides.
        "2026-01-02 23:59:59",
        "2026-01-02 24:00:00",
        "2026-01-02 03:04:59",
        "2026-01-02 03:04:60",
        "2026-01-02 03:04:61",
        "2026-01-02 03:04:62",
        "2026-01-02 03:60:00",
        "2026-13-01 00:00:00",
        "2026-00-01 00:00:00",
        "2026-01-00 00:00:00",
        "2026-01-32 00:00:00",
        // Shapes.
        "",
        "not a date",
        "202-01-02 03:04:05",
        "20267-01-02 03:04:05",
        " 2026-01-02 03:04:05",
        "2026-01-02 03:04:05 ",
        "2026-01-02 03:04",
        "2026-01-0203:04:05",
        "2026/01/02 03:04:05",
        "0001-01-01 00:00:00",
        "9999-12-31 23:59:59",
        // Accepted by `julianday`, refused by `strptime`.
        "2026-01-02T03:04:05",
        "2026-01-02 03:04:05Z",
        "2026-01-02 03:04:05.500",
        "2026-01-02 03:04:05+02:00",
        UNICODE_DIGITS,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();

    // Tab-separated transport would collide with the tab case, and a
    // newline-separated one with nothing here — but hex costs one line
    // and removes the question, which is the call `PY_RECORDS` makes in
    // `tree_parity.rs` for the same reason.
    let input = formats
        .iter()
        .map(|s| {
            s.as_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut child = Command::new(reference_python())
        .arg("-c")
        .arg(
            r#"
import sys
from datetime import datetime, timezone
for line in sys.stdin.read().split("\n"):
    s = bytes.fromhex(line).decode("utf-8")
    try:
        d = datetime.strptime(s, "%Y-%m-%d %H:%M:%S")
        print(repr(d.replace(tzinfo=timezone.utc).timestamp()))
    except ValueError:
        print("RAISE")
"#,
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the reference interpreter must start");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "the oracle failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = expected.lines().collect();
    assert_eq!(lines.len(), formats.len(), "one answer per format");

    let (mut accepted, mut rejected, mut known) = (0usize, 0usize, 0usize);
    for (format, want) in formats.iter().zip(lines) {
        let mine = templedb_db::strptime_utc_seconds(format);
        if format == UNICODE_DIGITS {
            assert_ne!(
                want, "RAISE",
                "CPython now rejects Unicode digits, so the documented divergence is gone \
                 and the note in clock.rs should come down with this assertion"
            );
            assert_eq!(
                mine, None,
                "the Unicode-digit divergence is documented as `None` here"
            );
            known += 1;
            continue;
        }
        match (mine, want) {
            (None, "RAISE") => rejected += 1,
            (Some(got), "RAISE") => {
                panic!("{format:?}: CPython raised and the port returned {got}")
            }
            (None, w) => panic!("{format:?}: CPython returned {w} and the port returned None"),
            (Some(got), w) => {
                let want: f64 = w.parse().unwrap_or_else(|_| {
                    panic!("{format:?}: CPython said {w:?}, which is not a float")
                });
                assert_eq!(
                    got.to_bits(),
                    want.to_bits(),
                    "{format:?}: {got:.17} vs {want:.17}"
                );
                accepted += 1;
            }
        }
    }

    eprintln!(
        "strptime: {accepted} formats parse identically, {rejected} are refused by both, \
         {known} documented divergence"
    );
    // A list that accidentally became all-rejections would pass every
    // assertion above and check nothing about the arithmetic.
    assert!(
        accepted > 15 && rejected > 15,
        "the format list has drifted to {accepted} accepted and {rejected} rejected"
    );
}
