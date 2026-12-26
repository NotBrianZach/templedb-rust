//! `summary`'s *Doctor invariants* pane, byte-diffed against the
//! shipping `templedb` on databases the live one cannot supply.
//!
//! # Why this target exists rather than trusting the sweep's row
//!
//! The parity sweep already diffs this pane against Python on the live
//! database, one pane at a time, and that is the right place for it.
//! What the sweep cannot do is choose its input, and step 73 measured
//! exactly how much that costs. Seven sabotages were applied to the
//! pane's renderer one at a time; **three came back identical**, which
//! that entry split into two blind spots and one branch its input
//! cannot enter. The split is kept here because it says which are the
//! sweep's fault, and all three are what this target is for:
//!
//! * `len(live)` -> `len(checks)` prints the same number on live data,
//!   because `len(recorded ∩ live) == len(live)` exactly when
//!   `never_run` is empty — and on 2026-12-15 every one of the 55
//!   roster checks had been recorded, so it was. A blind spot, and the
//!   number the pane leads with.
//! * the never-run line is absent on live data for the same reason, so
//!   deleting it changes nothing the sweep can read. The other.
//! * the emptiness test is on `checks` and not on the rows, and on live
//!   data both lists are non-empty, so the `(no doctor runs …)` branch
//!   is unreachable from there by construction. Not the sweep's fault,
//!   and untested all the same until something builds the input.
//!
//! So the sweep row that *caught* step 73's divergence cannot tell the
//! fix from one that counts the filtered rows, and cannot see the
//! never-run line at all. Step 73 covered those three with unit tests
//! over hand-built `SummaryFacts`, and said in its own entry that this
//! is weaker than a byte-diff against the reference "in exactly the way
//! this README keeps saying it is — the expectation is a reading of
//! `summary.py`, and a reading is wrong in the direction of what the
//! source looks like it says". This target is that entry's named next
//! step, taken: the expectation is now CPython's own stdout.
//!
//! # What is compared, and why a pane rather than the whole stdout
//!
//! Both sides are **binaries**: the installed `templedb` from PATH and
//! the `templedb-rs` cargo just built, each handed its own copy of the
//! same generated SQLite file through `TEMPLEDB_PATH`. The comparison
//! is the *Doctor invariants* pane, byte for byte, plus the exit code.
//!
//! Slicing one pane out of `summary` rather than diffing the whole
//! command is the sweep's rule and not a weakening of it. Two of
//! Python's nine panes are not ported — `── Systemd units ──` reads
//! systemd and `── Agent fleet (per project) ──` reads tables outside
//! the mirrored subset — so the whole stdout can never match and a
//! whole-stdout comparison would report one permanent difference and
//! take every pane with it. The extraction rule here is the sweep's
//! `summary_pane` transliterated: everything after the header line, up
//! to the next line containing the `──` rule.
//!
//! This is *not* the case step 71's rule warns about. That rule — slice
//! the whole renderer, not a block of it — is about an oracle that
//! `exec`s a Python function, where per-block slicing makes the two
//! sides agree about block order by construction. Here both sides are
//! whole processes rendering the whole command, and the slice is taken
//! from stdout afterwards: block order *within* the pane is in the
//! comparison, and block order *between* panes is the sweep's business
//! and already checked there.
//!
//! # The fence, which is the fixture's timestamps
//!
//! The pane renders ages, so the two processes read a clock seconds
//! apart and a boundary crossed between them is a false difference. The
//! README records being bitten by exactly that during step 73's own
//! sabotage table — a hand-rolled one-shot diff reported `DIFFERS` for
//! a sabotage that provably cannot change the output, and re-measuring
//! showed it was an hour boundary.
//!
//! So no fixture here spells a timestamp. Every recorded row is stamped
//! `datetime('now', '-N days', '-12 hours')`, which puts its age at
//! `N` days and twelve hours. Python's `_age_hint` prints
//! `int(hours / 24)` once an age passes `threshold_hours * 24`, so the
//! rendered figure is `N` and **the nearest boundary is twelve hours
//! away in either direction** — a run would have to take half a day to
//! churn. Fresh rows use `-10 minutes`, which is the other end of the
//! same argument: under an hour the freshness class is `ok`, and an
//! `ok` age is printed *nowhere* — not in the header's stale note and
//! not beside the check — so a fresh row cannot churn at all.
//!
//! That is a fence in this README's sense rather than a retry: it makes
//! the answer independent of when the two processes run, instead of
//! measuring twice and keeping whichever agreed.
//!
//! # `#[ignore]`d, and run by `just doctor-oracle`
//!
//! It needs the installed `templedb` on PATH, which `cargo test` cannot
//! promise and `nix flake check` does not have. The recipe is reachable
//! from `just check`, which `gate_counts.rs`'s
//! `every_ignored_test_target_is_run_by_a_gate_recipe` enforces.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use templedb_db::CHECK_NAMES;

/// The port's binary, as cargo just built it.
const RS: &str = env!("CARGO_BIN_EXE_templedb-rs");

/// The pane this target is about, as both implementations print its
/// header.
const PANE: &str = "── Doctor invariants (latest results) ──";

/// The generated database's schema: the eight tables `summary` reads.
///
/// Eight and not one, which is the thing step 73 probed and handed on
/// as a step of its own. `TEMPLEDB_PATH` aimed at a file holding only
/// `invariant_checks` makes upstream's `summary` exit 1 with
/// `no such table: entities` after printing its title — the doctor pane
/// is the fifth thing it prints, and every table read before it has to
/// exist before either side renders a line. Measured by building the
/// file up one table at a time: `entities`, `relations`,
/// `ingestion_runs` and `invariant_checks` get Python as far as the
/// pane, and `fleet_machines`, `reconcile_runs` and `handoff_notes` get
/// it to the end with exit 0.
///
/// `reconciliations` is the eighth and is here for the *port* rather
/// than for the reference, which is a divergence in what the two need
/// and worth naming. `SummaryFacts::observe` collects every pane's
/// facts in one pass before anything is rendered, deliberately — so
/// that a database moving mid-command cannot make two panes describe
/// two instants — and that pass reads `reconciliations`
/// unconditionally. Python reads it inside
/// `_print_reconciliations`'s `try`, which swallows a missing table and
/// prints no pane at all. Omit the table and the reference exits 0
/// while the port exits 1, which would be a fixture bug reported as a
/// parity failure.
///
/// Columns are the live ones, in the live order, because a *missing*
/// column is the README's *a crashed reference looks like a refusal*:
/// the reference dies with `no such column`, exits 1, prints nothing,
/// and the oracle blames the port's correct output. Two `REFERENCES`
/// clauses are dropped — `fleet_machines.network_id` named
/// `fleet_networks` and `handoff_notes.project_id` named `projects` —
/// because no case inserts into either table and creating two more
/// tables to satisfy a constraint nothing exercises is schema this
/// fixture would then have to keep current for no reader.
///
/// No triggers, and here that is a fact rather than a judgement call.
/// The README's rule is to dump a table's triggers before porting a
/// write, and a missing trigger in a generated oracle database makes
/// the reference accuse the port's faithful reproduction. Dumped on
/// 2026-12-16: of these eight tables only `fleet_machines` carries any
/// — three, all on INSERT or UPDATE — and every case here inserts into
/// `invariant_checks` alone, which carries none. So no trigger of any
/// kind can fire, rather than none being thought to matter.
const DOCTOR_SCHEMA: &str = "
CREATE TABLE entities (
    id INTEGER PRIMARY KEY, kind TEXT NOT NULL, external_ref TEXT,
    source_authority TEXT NOT NULL, label TEXT,
    observed_at TEXT NOT NULL DEFAULT (datetime('now')),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    attributes_json TEXT, sync_scope TEXT,
    UNIQUE(kind, external_ref));
CREATE TABLE relations (
    id INTEGER PRIMARY KEY, from_entity_id INTEGER NOT NULL, kind TEXT NOT NULL,
    to_entity_id INTEGER NOT NULL, source_authority TEXT NOT NULL,
    observed_at TEXT NOT NULL DEFAULT (datetime('now')),
    attributes_json TEXT, sync_scope TEXT,
    UNIQUE(from_entity_id, kind, to_entity_id));
CREATE TABLE ingestion_runs (
    id INTEGER PRIMARY KEY, adapter TEXT NOT NULL,
    started_at TEXT NOT NULL DEFAULT (datetime('now')), finished_at TEXT,
    status TEXT NOT NULL DEFAULT 'running'
      CHECK (status IN ('running','ok','partial','error')),
    entities_added INTEGER DEFAULT 0, entities_refreshed INTEGER DEFAULT 0,
    relations_added INTEGER DEFAULT 0, extra_added INTEGER DEFAULT 0,
    notes TEXT, adapter_version TEXT);
CREATE TABLE invariant_checks (
    id INTEGER PRIMARY KEY, check_name TEXT NOT NULL,
    ran_at TEXT NOT NULL DEFAULT (datetime('now')), duration_ms INTEGER,
    status TEXT NOT NULL DEFAULT 'ok'
      CHECK (status IN ('ok','violated','error')),
    issue_count INTEGER NOT NULL DEFAULT 0, sample_issues_json TEXT,
    ingestion_run_id INTEGER REFERENCES ingestion_runs(id));
CREATE TABLE reconciliations (
    id INTEGER PRIMARY KEY, kind TEXT NOT NULL, subject_ref TEXT NOT NULL,
    title TEXT, project_id INTEGER, authority_a TEXT, authority_b TEXT,
    observed_json TEXT, item_count INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'open'
      CHECK (status IN ('open','in_progress','settled','accepted','superseded')),
    plan_md TEXT, owner TEXT, session_id INTEGER, source_kind TEXT,
    source_id INTEGER, accepted_reason TEXT, accepted_fingerprint TEXT,
    accepted_at TEXT, review_after TEXT,
    first_detected_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_observed_at TEXT NOT NULL DEFAULT (datetime('now')),
    observation_count INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    closed_at TEXT, outcome_note TEXT);
CREATE TABLE fleet_machines (
    id INTEGER PRIMARY KEY AUTOINCREMENT, network_id INTEGER NOT NULL,
    machine_name TEXT NOT NULL, machine_uuid TEXT NOT NULL UNIQUE,
    target_host TEXT, target_user TEXT DEFAULT 'root',
    target_port INTEGER DEFAULT 22, system_type TEXT, target_env TEXT,
    machine_config TEXT, nixos_version TEXT, system_profile TEXT, boot_id TEXT,
    deployment_status TEXT DEFAULT 'new', last_deployed_at TIMESTAMP,
    last_health_check_at TIMESTAMP, health_status TEXT,
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    is_local BOOLEAN DEFAULT FALSE, local_port_base INTEGER,
    local_fhs_env TEXT, local_working_dir TEXT,
    UNIQUE(network_id, machine_name));
CREATE TABLE reconcile_runs (
    id INTEGER PRIMARY KEY, machine_name TEXT NOT NULL,
    ran_at TEXT NOT NULL DEFAULT (datetime('now')), duration_ms INTEGER,
    status TEXT NOT NULL DEFAULT 'ok'
      CHECK (status IN ('ok','drift','unreachable','error')),
    ssh_exit_code INTEGER, drift_details_json TEXT, ran_by TEXT);
CREATE TABLE handoff_notes (
    id INTEGER PRIMARY KEY, from_session TEXT NOT NULL, from_actor TEXT,
    to_session TEXT, to_topic TEXT, subject TEXT NOT NULL, body TEXT NOT NULL,
    tags TEXT, ref_report TEXT, ref_commit TEXT, ref_file TEXT,
    project_id INTEGER, created_at TEXT NOT NULL DEFAULT (datetime('now')),
    read_at TEXT, acked_at TEXT, expires_at TEXT);
";

/// Names that are **not** invariants, for the `retired` side of the
/// partition.
///
/// Synthetic rather than historical, and that is the decision this
/// table exists to record. The obvious choice is the real ghost —
/// `symbol_refs_are_authority_disjoint`, the check whose `HAVING`
/// clause was unsatisfiable and which step 73's filter was written for
/// — but a name upstream has retired is a name upstream can un-retire,
/// and a case whose premise is "this is not an invariant" must not be a
/// bet on somebody else's edit. These five are not in the roster for
/// the reason no roster will ever hold them.
///
/// [`every_retired_name_is_absent_from_the_roster`] asserts the premise
/// rather than trusting the adjectives in this sentence.
const RETIRED: &[&str] = &[
    "ghost_one_that_no_roster_will_hold",
    "ghost_two_that_no_roster_will_hold",
    "ghost_three_that_no_roster_will_hold",
    "ghost_four_that_no_roster_will_hold",
    "ghost_five_that_no_roster_will_hold",
];

/// One `invariant_checks` row, aged in whole days plus twelve hours.
///
/// The `-12 hours` is the fence the module doc argues for and not
/// padding: it puts the rendered `{days}d ago` twelve hours from either
/// boundary, so the two processes cannot read different figures.
fn aged(id: i64, name: &str, status: &str, issues: i64, days: i64) -> String {
    format!(
        "INSERT INTO invariant_checks (id, check_name, ran_at, status, issue_count) \
         VALUES ({id}, '{name}', datetime('now', '-{days} days', '-12 hours'), \
         '{status}', {issues});\n"
    )
}

/// One row young enough that its freshness class is `ok`.
///
/// An `ok` age is rendered nowhere — the header prints a stale note only
/// when the class is not `ok`, and so does the per-check suffix — so
/// this row contributes no figure that could move between the two
/// invocations.
fn fresh(id: i64, name: &str, status: &str, issues: i64) -> String {
    format!(
        "INSERT INTO invariant_checks (id, check_name, ran_at, status, issue_count) \
         VALUES ({id}, '{name}', datetime('now', '-10 minutes'), '{status}', {issues});\n"
    )
}

/// The first `n` roster names, each with a distinct age.
///
/// Distinct ages on purpose. Python orders the recorded rows by
/// `ran_at DESC` and nothing else; this port orders by
/// `ran_at DESC, check_name`, which is a tie-break Python does not have
/// and a divergence the README has documented since `summary` landed.
/// Giving every row its own `ran_at` makes the order total on both
/// sides, so what this target measures is the *partition* rather than
/// the port's own documented ordering divergence sneaking in as a
/// difference.
fn roster_rows(n: usize, status: &str, issues: i64) -> String {
    CHECK_NAMES
        .iter()
        .take(n)
        .enumerate()
        .map(|(i, name)| aged(i as i64 + 1, name, status, issues, i as i64 + 1))
        .collect()
}

/// One generated database and one `summary` invocation of both
/// binaries.
struct Case {
    /// Names the scratch directory, so it must be unique across the
    /// table — see [`the_case_names_are_distinct`] for the race.
    name: &'static str,
    /// SQL appended to [`DOCTOR_SCHEMA`].
    rows: fn() -> String,
    /// What this case is for, printed by the runner so a failure names
    /// the branch rather than only the bytes.
    about: &'static str,
}

/// The case table.
///
/// Every row is a configuration of `invariant_checks` the live database
/// does not have, and most of them it cannot have: on 2026-12-15 every
/// one of the 55 roster checks had been recorded and exactly one ghost
/// sat beside them, which is one point in a space with three
/// independent axes.
fn cases() -> Vec<Case> {
    vec![
        // --- all three lines at once ---------------------------------
        //
        // The shape the live database is one row away from and will
        // never be again: live checks, ghosts, and the rest of the
        // roster never run. Every line the pane can print appears here
        // except the "... and N more" tail.
        //
        // The name said `fifty-two` until 2026-12-23 and the fixture
        // built fifty-three that day, because the never-run count is
        // `CHECK_NAMES.len() - 3` and upstream added a check. Renamed to
        // carry no numeral rather than to carry a current one: the rows
        // were always derived and only the name was a claim, and nothing
        // in this tree reads a case name for its arithmetic. See step 83.
        Case {
            name: "three-live-two-retired-rest-never-run",
            rows: || {
                format!(
                    "{}{}{}",
                    aged(1, CHECK_NAMES[0], "ok", 0, 3),
                    aged(2, CHECK_NAMES[1], "violated", 7, 4)
                        + &aged(3, CHECK_NAMES[2], "error", 389, 5),
                    aged(4, RETIRED[0], "ok", 0, 9) + &aged(5, RETIRED[1], "violated", 2, 10),
                )
            },
            about: "the header's len(live), the never-run line and the retired line together",
        },
        // --- the emptiness test is on `checks`, not on the rows -------
        //
        // Step 73's seventh sabotage and the third the sweep cannot
        // see. A database of ghosts only: `recorded` is non-empty and
        // `checks` is empty, so Python takes the `if not checks`
        // branch and prints neither the retired line nor the never-run
        // one, both of which live inside the `else`. A renderer testing
        // the rows prints a header claiming the whole roster tracked
        // and 0 violated.
        Case {
            name: "only-retired-rows",
            rows: || {
                RETIRED
                    .iter()
                    .enumerate()
                    .map(|(i, name)| aged(i as i64 + 1, name, "violated", 3, i as i64 + 2))
                    .collect()
            },
            about: "rows for retired checks only: `(no doctor runs …)`, and neither extra line",
        },
        // The floor of the same branch, reached the other way. An empty
        // table makes `recorded` and `checks` both empty, so this and
        // the case above must print the same line for different
        // reasons — which is the distinction the sabotage is about.
        Case {
            name: "no-rows-at-all",
            rows: || String::new(),
            about: "an empty invariant_checks: the same message as above, from the other branch",
        },
        // --- len(live) against len(checks) ---------------------------
        //
        // The headline number and step 73's first sabotage, which the
        // sweep reads as identical because `never_run` is empty on live
        // data. Here `never_run` is `CHECK_NAMES.len() - 3`, so a
        // renderer counting the filtered rows prints 3 where the
        // reference prints the whole roster's length.
        //
        // Paired with `all-roster-recorded` below: that one is the
        // live configuration, where the two counts coincide. One case
        // each, because a target holding only the second would agree
        // with the wrong renderer and a target holding only the first
        // would not pin the shape the sweep actually sees.
        Case {
            name: "all-roster-recorded",
            rows: || roster_rows(CHECK_NAMES.len(), "ok", 0),
            about: "every roster check recorded: no never-run line, no retired line",
        },
        // --- the never-run line's conditional ellipsis ---------------
        //
        // `never_run[:3]` is elided with ` …` only when there are more
        // than three, and the boundary is pinned from both sides. The
        // `retired[:3]` slice has no such ellipsis, which is an
        // asymmetry this port reproduces rather than tidies; the case
        // below is where it shows.
        Case {
            name: "exactly-three-never-run",
            rows: || roster_rows(CHECK_NAMES.len() - 3, "ok", 0),
            about: "three never run: the line prints all three and no ellipsis",
        },
        Case {
            name: "exactly-four-never-run",
            rows: || roster_rows(CHECK_NAMES.len() - 4, "ok", 0),
            about: "four never run: the same line gains the ` …`",
        },
        // Four ghosts and one live check, which is where the asymmetry
        // is on stdout: the retired line truncates to three names and
        // says nothing about the fourth, while the never-run line above
        // it elides. Both halves of the comparison are in one pane.
        Case {
            name: "four-retired-one-live",
            rows: || {
                let mut sql = aged(1, CHECK_NAMES[0], "ok", 0, 2);
                for (i, name) in RETIRED.iter().take(4).enumerate() {
                    sql += &aged(i as i64 + 2, name, "ok", 0, i as i64 + 11);
                }
                sql
            },
            about: "the retired line truncates at three with no ellipsis, unlike the never-run one",
        },
        // --- `min(ran_at)` over `checks`, not over the rows ----------
        //
        // Step 73's second sabotage, and the one the live data *can*
        // see — which is why the port's pane was pinned at
        // `stalest 67d ago` by a check that no longer existed. Inverted
        // here so the difference is louder than a figure: the only live
        // check ran ten minutes ago, so a pane dated by `checks` prints
        // no stale note at all, and a pane dated by the rows prints one
        // naming a 40-day-old ghost.
        Case {
            name: "fresh-live-check-beside-an-ancient-ghost",
            rows: || {
                format!(
                    "{}{}",
                    fresh(1, CHECK_NAMES[0], "ok", 0),
                    aged(2, RETIRED[0], "ok", 0, 40),
                )
            },
            about: "the pane is dated by the oldest LIVE check, so a fresh pane stays unmarked",
        },
        // --- the spotlight, and the tail it cuts ---------------------
        //
        // Problems before passes, errored before violated, three shown
        // and the rest counted. Six problems against three slots, with
        // two passing checks that must not appear and two ghosts whose
        // `violated` status must not be counted.
        Case {
            name: "six-problems-three-slots",
            rows: || {
                let mut sql = String::new();
                for (i, name) in CHECK_NAMES.iter().take(8).enumerate() {
                    let (status, issues) = match i {
                        0 | 1 => ("error", 389),
                        2..=5 => ("violated", i as i64 * 3),
                        _ => ("ok", 0),
                    };
                    sql += &aged(i as i64 + 1, name, status, issues, i as i64 + 1);
                }
                sql += &aged(20, RETIRED[0], "violated", 99, 30);
                sql += &aged(21, RETIRED[1], "error", 99, 31);
                sql
            },
            about: "errored before violated, three in the spotlight and `... and 3 more`",
        },
        // --- the tie-break, which is a query and not a renderer ------
        //
        // Two rows for one check at the same `ran_at`. Upstream resolves
        // it with `ROW_NUMBER() OVER (PARTITION BY check_name ORDER BY
        // ran_at DESC, id DESC)`; this port's SQLite form had bare
        // columns under a single `MAX(ran_at)`, which SQLite does not
        // promise to resolve any particular way when the maximum is
        // tied. Step 73 named this as a known gap with live exposure
        // zero, and this case is the first thing that reproduced it —
        // see the README's step 74 for the measurement and the fix.
        //
        // Five tied rows rather than two, and that is the point. A
        // two-row tie is a coin flip: a port picking the wrong row
        // agrees with the reference half the time, so a case built on
        // one would have reported parity on roughly every other run.
        Case {
            name: "five-rows-tied-at-the-newest-ran-at",
            rows: || {
                let mut sql = String::new();
                for id in 1..=5i64 {
                    // One `ran_at`, five ids, five distinct answers: the
                    // row the reference must choose is id 5, and each of
                    // the other four renders a different line.
                    sql += &format!(
                        "INSERT INTO invariant_checks \
                           (id, check_name, ran_at, status, issue_count) \
                         VALUES ({id}, '{}', datetime('now', '-3 days', '-12 hours'), \
                                 '{}', {});\n",
                        CHECK_NAMES[0],
                        if id == 5 { "ok" } else { "violated" },
                        id * 7,
                    );
                }
                sql
            },
            about:
                "five rows tied at one check's newest ran_at: the reference takes the highest id",
        },
    ]
}

// ---------------------------------------------------------------------
// The harness
// ---------------------------------------------------------------------

/// The interpreter and `PYTHONPATH` the installed `templedb` launcher
/// uses, read out of the launcher itself.
///
/// Only the interpreter is used, and only to build fixtures: the
/// reference *implementation* is invoked as the `templedb` binary, so
/// it picks its own. Read out of the launcher anyway rather than taking
/// `python3` from PATH, for step 39's measured reason — the dev shell's
/// `python3` is a different version, and a fixture written by one
/// SQLite build and read by another is a variable this comparison does
/// not need.
fn reference_runtime() -> (String, String) {
    let which = Command::new("sh")
        .arg("-c")
        .arg("command -v templedb")
        .output()
        .expect("sh must be available");
    assert!(
        which.status.success(),
        "the Python `templedb` must be on PATH: it is the reference implementation \
         this target diffs against"
    );
    let launcher = String::from_utf8(which.stdout).unwrap().trim().to_string();
    let script = std::fs::read_to_string(&launcher)
        .unwrap_or_else(|e| panic!("cannot read the templedb launcher at {launcher}: {e}"));
    let mut pythonpath = None;
    let mut interpreter = None;
    for line in script.lines() {
        if let Some(rest) = line.strip_prefix("export PYTHONPATH=") {
            pythonpath = Some(rest.trim_matches('\'').trim_matches('"').to_string());
        }
        if let Some(rest) = line.strip_prefix("exec \"") {
            if let Some((path, _)) = rest.split_once('"') {
                interpreter = Some(path.to_string());
            }
        }
    }
    (
        interpreter.unwrap_or_else(|| {
            panic!(
                "no `exec \"<interpreter>\"` line in {launcher}; the wrapper's shape has changed"
            )
        }),
        pythonpath.unwrap_or_else(|| {
            panic!("no `export PYTHONPATH=` line in {launcher}; the wrapper's shape has changed")
        }),
    )
}

/// Plain `sqlite3`, so no cr-sqlite extension is loaded and the
/// generated file holds exactly the tables the script creates.
const PY_MATERIALISE: &str = r#"
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
c.executescript(sys.stdin.read())
c.commit()
c.close()
"#;

fn materialise(path: &Path, sql: &str) {
    let (interpreter, pythonpath) = reference_runtime();
    let mut child = Command::new(&interpreter)
        .arg("-c")
        .arg(PY_MATERIALISE)
        .arg(path)
        .env("PYTHONPATH", pythonpath)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {interpreter} to build the fixture: {e}"));
    let mut stdin = child.stdin.take().unwrap();
    let owned = sql.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(owned.as_bytes()));
    let output = child.wait_with_output().unwrap();
    let _ = writer.join().expect("the stdin writer thread panicked");
    assert!(
        output.status.success(),
        "building the generated database failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Build one case's database, twice, and return the two paths.
///
/// Two files rather than one, for `staged_parity.rs`'s measured reason:
/// Python's connect loads cr-sqlite, which writes `crsql_master`,
/// `crsql_site_id` and `crsql_tracked_peers` into whatever
/// `TEMPLEDB_PATH` names. One shared file would still give the right
/// answer — the extension touches no row this pane reads — but it would
/// make "the two sides saw the same input" an argument instead of a
/// fact.
///
/// The root is keyed on the test arm as well as the case, which is the
/// race step 57 reproduced and step 58 answered with a registry this
/// crate cannot reach: `scratch` is `pub(crate)` in `templedb-db`. Two
/// arms here build the same case, so without the arm in the name one
/// `remove_dir_all` would land inside the other's `executescript`.
fn build(arm: &str, case: &Case) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "tdb-doctor-{}-{arm}-{}",
        std::process::id(),
        case.name
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("the scratch root");
    let sql = format!("{DOCTOR_SCHEMA}{}", (case.rows)());
    let py = root.join("py.sqlite");
    let rs = root.join("rs.sqlite");
    materialise(&py, &sql);
    materialise(&rs, &sql);
    (py, rs)
}

/// `(exit code, stdout, stderr)` from one binary's `summary` over one
/// database.
///
/// `TEMPLEDB_URL` is cleared as well as `TEMPLEDB_PATH` being set: the
/// port prefers the URL when both are present, so a developer with a
/// mirror exported would otherwise have this target compare
/// Python-on-the-fixture against Rust-on-Postgres.
///
/// `TEMPLEDB_SESSION_ID` and `TEMPLEDB_SESSION` are *removed*, not
/// overwritten. The doctor pane reads neither, but `templedb`'s startup
/// does and the handoff pane keys on the session id, so an ambient
/// value naming a session the generated database has never heard of is
/// a difference between the two runs with nothing to do with the
/// subject.
///
/// No flags: `summary` is invoked bare on both sides, exactly as the
/// sweep invokes it. Both implementations colour unconditionally rather
/// than on a terminal check, so the ANSI escapes are part of the bytes
/// being compared — and `--no-color` is this port's flag alone, so
/// passing it would leave nothing to diff against.
fn run(bin: &str, db: &Path) -> (Option<i32>, String, String) {
    let output = Command::new(bin)
        .arg("summary")
        .env("TEMPLEDB_PATH", db)
        .env_remove("TEMPLEDB_URL")
        .env_remove("TEMPLEDB_SESSION_ID")
        .env_remove("TEMPLEDB_SESSION")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {bin}: {e}"));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// One pane's body: every line after its header, up to the next rule.
///
/// The sweep's `summary_pane` awk transliterated, and deliberately the
/// same rule rather than a tidier one. The `──` run is U+2500 twice and
/// the muted prose in the unported panes uses an em dash, so matching
/// the rule cannot stop early on a `(not ported — …)` line.
fn pane(stdout: &str, header: &str) -> String {
    let mut body = String::new();
    let mut inside = false;
    for line in stdout.lines() {
        if !inside {
            if line.contains(header) {
                inside = true;
            }
            continue;
        }
        if line.contains("──") {
            break;
        }
        body.push_str(line);
        body.push('\n');
    }
    body
}

/// Every case's doctor pane and exit code, byte for byte.
///
/// One test over the whole table rather than one per case, for
/// `staged_parity.rs`'s reason: the useful failure message is "which of
/// the ten configurations moved", and a per-case test buys that at the
/// cost of ten fixture builds times two interpreters. Every mismatch is
/// reported before it fails, so a renderer change that moves several
/// branches is diagnosed in one run.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn every_doctor_pane_is_byte_identical_with_pythons() {
    let cases = cases();
    let mut failures = Vec::new();
    let mut compared = 0usize;
    for case in &cases {
        let (py_db, rs_db) = build("bytes", case);
        let (py_code, py_out, py_err) = run("templedb", &py_db);
        let (rs_code, rs_out, rs_err) = run(RS, &rs_db);
        compared += 1;

        // A reference implementation that failed to start is not a
        // divergence and must not be reported as one. This is the
        // README's *a crashed reference looks like a refusal*: a
        // generated schema missing one column upstream reads raises
        // `OperationalError`, exits 1 and prints nothing, and the
        // oracle then blames the port's correct output.
        //
        // **The exit code and not a grep of stderr**, which is the first
        // thing this target got wrong. The obvious guard is
        // `staged_parity.rs`'s — reject any stderr holding
        // `no such table` — and here it rejects every case, because
        // upstream logs that phrase twice on a run that succeeds. Two of
        // `summary`'s panes wrap their query in `try: … except
        // Exception: return`, so the absent `agent_sessions` and
        // `projects` tables are reported to stderr, swallowed, and the
        // command exits 0 with those two panes missing. A phrase that a
        // *healthy* run prints cannot be the signal for an unhealthy
        // one; the exit code can, because every case here is a read of a
        // valid database and 0 is the only correct answer.
        assert_eq!(
            py_code,
            Some(0),
            "case {}: the reference implementation exited {py_code:?} rather than 0, \
             so the generated schema is missing something it reads and this is a \
             fixture bug and not a parity result:\n{py_err}",
            case.name
        );

        let py_pane = pane(&py_out, PANE);
        let rs_pane = pane(&rs_out, PANE);

        // An absent pane is two empty strings and would compare equal,
        // which is this repository's *a green gate may not have run the
        // check* in its quietest form: a typo in `PANE` would make every
        // case agree about nothing.
        assert!(
            !py_pane.is_empty(),
            "case {}: the reference printed no `{PANE}` pane at all. Either the \
             header's text has changed upstream or `summary` died before reaching \
             it — stdout was:\n{py_out}\nstderr:\n{py_err}",
            case.name
        );

        if py_pane != rs_pane || py_code != rs_code {
            failures.push(format!(
                "case {} ({})\n  exit: python {py_code:?}, port {rs_code:?}\n\
                 --- python pane\n{py_pane}--- port pane\n{rs_pane}\
                 --- port stderr\n{rs_err}",
                case.name, case.about,
            ));
        }
    }
    assert_eq!(compared, cases.len(), "not every case ran");
    assert!(
        failures.is_empty(),
        "{} of {} doctor panes differ from the reference implementation:\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );
    eprintln!(
        "doctor: {} generated databases, {} panes, stdout and exit code identical",
        cases.len() * 2,
        cases.len()
    );
}

/// The oracle is actually asking the three questions the sweep cannot.
///
/// Every assertion here is about the **reference**, not about the port,
/// and that is the point: the comparison above would pass if upstream
/// stopped printing the never-run line and this port stopped too. Each
/// of these three lines is one of step 73's sweep-invisible sabotages,
/// so a premise that quietly stopped holding would turn this target
/// from a check into a pair of agreeing blanks.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn the_reference_prints_the_three_lines_the_sweep_cannot_see() {
    let cases = cases();

    let all_three = &cases[0];
    assert_eq!(all_three.name, "three-live-two-retired-rest-never-run");
    let (db, _) = build("premise", all_three);
    let (code, out, err) = run("templedb", &db);
    assert_eq!(code, Some(0), "the reference implementation failed: {err}");
    let body = pane(&out, PANE);
    assert!(
        body.contains(&format!("{} invariants tracked", CHECK_NAMES.len())),
        "the reference did not count its own roster in the header, so the headline \
         number this target exists to pin is not being rendered. Either upstream's \
         roster lookup fell back to the recorded names — its `except Exception` \
         branch, which this port has no equivalent of — or `CHECK_NAMES` here has \
         drifted from upstream's, which `just roster-oracle` is the check for. \
         pane was:\n{body}"
    );
    assert!(
        body.contains("never run:"),
        "the reference printed no never-run line over a fixture holding three of \
         the roster's checks, so the second sweep-invisible branch is \
         unmeasured. pane was:\n{body}"
    );
    assert!(
        body.contains("retired check(s) still in invariant_checks:"),
        "the reference printed no retired line, so the filter step 73 ported is \
         not in this comparison. pane was:\n{body}"
    );

    // And the third sabotage: the emptiness test reads `checks`, so a
    // database of ghosts only takes the `(no doctor runs …)` branch
    // even though `invariant_checks` has rows in it.
    let ghosts = cases
        .iter()
        .find(|c| c.name == "only-retired-rows")
        .expect("the only-retired case");
    let (db, _) = build("premise", ghosts);
    let (code, out, err) = run("templedb", &db);
    assert_eq!(code, Some(0), "the reference implementation failed: {err}");
    let body = pane(&out, PANE);
    assert!(
        body.contains("(no doctor runs"),
        "the reference did not take the empty-`checks` branch over a database whose \
         every row names a retired check, so the third sweep-invisible branch is \
         unmeasured. pane was:\n{body}"
    );
    assert!(
        !body.contains("retired check(s)"),
        "the reference printed the retired line from inside the `if not checks` \
         branch, which it cannot do — upstream puts both extra lines in the `else`. \
         pane was:\n{body}"
    );
}

/// No two cases share a scratch root.
///
/// `cargo test`'s threads share a pid, so two cases named the same
/// would build into one directory and each would delete the other's
/// database mid-`executescript`. That race reproduced 5 times out of 5
/// in step 57 and showed two unrelated faces — `table projects already
/// exists` and SQLite's `disk I/O error` — neither of which names the
/// cause. The registry step 58 added for it is `pub(crate)` in
/// `templedb-db` and out of reach here, so the premise is checked
/// directly instead.
///
/// Needs no interpreter and no database, so it runs in `cargo test`
/// rather than behind an `#[ignore]`: a duplicate name should fail in
/// the cheap gate, not only in the one needing `templedb` on PATH.
#[test]
fn the_case_names_are_distinct() {
    let cases = cases();
    let mut names: Vec<&str> = cases.iter().map(|c| c.name).collect();
    let before = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names.len(),
        before,
        "two cases share a name and so would share a scratch root: {names:?}"
    );
    assert!(before >= 10, "the case table shrank to {before} rows");
}

/// Every name in [`RETIRED`] really is absent from the roster.
///
/// The premise the whole partition half of this target rests on, and
/// asserted rather than read off the adjectives in [`RETIRED`]'s doc.
/// A name that crept into `CHECK_NAMES` would land in `checks` on both
/// sides, the retired line would vanish from both, and the comparison
/// would agree about a pane with nothing in it — the README's *a test
/// cannot own the input that distinguishes*, with this target owning
/// both the input and the predicate.
///
/// The reverse direction needs no test: the live names every case uses
/// are indices into `CHECK_NAMES` itself, so roster membership is true
/// by construction there. Whether `CHECK_NAMES` is upstream's list is
/// `tests/roster_parity.rs`'s question and not this one's — and if it
/// were wrong, these cases would misclassify a name and the byte-diff
/// above would go red rather than quietly agree.
#[test]
fn every_retired_name_is_absent_from_the_roster() {
    let intruders: Vec<&str> = RETIRED
        .iter()
        .copied()
        .filter(|n| CHECK_NAMES.contains(n))
        .collect();
    assert!(
        intruders.is_empty(),
        "these `RETIRED` names are in `doctor::CHECK_NAMES`, so the cases built \
         from them no longer exercise the partition at all: {intruders:?}"
    );
}
