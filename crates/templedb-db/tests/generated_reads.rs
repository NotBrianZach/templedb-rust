//! Reads over generated rows that the live database does not hold: ties,
//! NULLs, control characters, wide walks. So the sweep cannot check them.
//!
//! Each case is a few rows in an in-memory SQLite and the answer expected,
//! which is written in the case or worked out in Rust from the rule, never
//! from the query.
//!
//! Until step 106 these ran on SQLite and Postgres and needed a server.

use templedb_db::{
    active_checkouts, bucket_for, corpus_stats, fleet_reconciles, hygiene, invariant_results,
    search_content, search_entities, trace, Direction, InvariantResult, MachineReconcile,
    SqliteStore, Traced,
};

/// Every case's answer against the expected one, with all failures shown.
fn agree<C>(
    cases: &[C],
    name: fn(&C) -> &'static str,
    got: impl Fn(&C) -> String,
    want: impl Fn(&C) -> String,
) {
    let wrong: Vec<String> = cases
        .iter()
        .map(|c| (name(c), want(c), got(c)))
        .filter(|(_, want, got)| want != got)
        .map(|(name, want, got)| format!("{name}\n--- want ---\n{want}--- got ---\n{got}"))
        .collect();
    assert!(!cases.is_empty());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// --- The newest result of each check ---

/// The live `invariant_checks`, cut to the columns the query reads.
const SCHEMA: &str = "\
CREATE TABLE invariant_checks (
    id INTEGER PRIMARY KEY, check_name TEXT NOT NULL,
    ran_at TEXT NOT NULL DEFAULT (datetime('now')),
    status TEXT NOT NULL DEFAULT 'ok'
      CHECK (status IN ('ok','violated','error')),
    issue_count INTEGER NOT NULL DEFAULT 0);";

/// The first id used. Any number would do.
const ID_BAND: i64 = 900_000;

/// One generated `invariant_checks` row.
struct Check {
    id: i64,
    name: &'static str,
    ran_at: &'static str,
    status: &'static str,
    issues: i64,
}

/// One comparison: rows in, expected answer out.
struct Case {
    /// What the case is for, as the failure message prints it.
    name: &'static str,
    /// **In insert order**, which [`WINNER_INSERTED_FIRST`] depends on
    /// and nothing else does.
    rows: &'static [Check],
    /// `(check_name, status, ran_at, issue_count)`, in the order
    /// [`invariant_results`] must return them.
    expect: &'static [(&'static str, &'static str, &'static str, i64)],
}

/// Five rows at one instant, the winner inserted **last**.
#[rustfmt::skip]
const TIE_AT_THE_NEWEST_RUN: &[Check] = &[
    // The row underneath: older, and must lose on `ran_at` alone.
    Check { id: ID_BAND + 1, name: "bp1_tied", ran_at: "2026-10-16 12:00:00", status: "violated", issues: 99 },
    // Five at one instant. The right answer is the highest id.
    Check { id: ID_BAND + 2, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "violated", issues:  7 },
    Check { id: ID_BAND + 3, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "violated", issues: 14 },
    Check { id: ID_BAND + 4, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "violated", issues: 21 },
    Check { id: ID_BAND + 5, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "error",    issues: 28 },
    Check { id: ID_BAND + 6, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "ok",       issues:  0 },
];

/// The same tie, with the winner inserted first.
#[rustfmt::skip]
const WINNER_INSERTED_FIRST: &[Check] = &[
    // The right answer, stored first rather than last.
    Check { id: ID_BAND + 16, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "ok",       issues:  0 },
    Check { id: ID_BAND + 15, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "error",    issues: 28 },
    Check { id: ID_BAND + 14, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "violated", issues: 21 },
    Check { id: ID_BAND + 13, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "violated", issues: 14 },
    Check { id: ID_BAND + 12, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "violated", issues:  7 },
    Check { id: ID_BAND + 11, name: "bp2_first", ran_at: "2026-10-16 12:00:00", status: "violated", issues: 99 },
];

/// Five checks tied at one `ran_at`: the second sort key, `check_name`,
/// which Python does not have.
#[rustfmt::skip]
const TIED_ACROSS_CHECKS: &[Check] = &[
    // Ascending id, descending in byte order: 'a' > '_' > 'A' > '0' > '-'.
    Check { id: ID_BAND + 21, name: "bp3ab", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 5 },
    Check { id: ID_BAND + 22, name: "bp3_b", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 4 },
    Check { id: ID_BAND + 23, name: "bp3Ab", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 3 },
    Check { id: ID_BAND + 24, name: "bp30b", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 2 },
    Check { id: ID_BAND + 25, name: "bp3-b", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 1 },
    // A different check at an older instant, so `ran_at DESC` still works.
    Check { id: ID_BAND + 26, name: "bp3zz", ran_at: "2026-10-17 09:00:00", status: "violated", issues: 6 },
];

/// One row per check and no tie.
#[rustfmt::skip]
const NO_TIE_AT_ALL: &[Check] = &[
    Check { id: ID_BAND + 31, name: "bp4_alpha", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 0 },
    Check { id: ID_BAND + 32, name: "bp4_beta",  ran_at: "2026-10-17 09:00:00", status: "violated", issues: 2 },
    Check { id: ID_BAND + 33, name: "bp4_gamma", ran_at: "2026-10-16 09:00:00", status: "error",    issues: 0 },
];

const CASES: &[Case] = &[
    Case {
        name: "tie-at-the-newest-run",
        rows: TIE_AT_THE_NEWEST_RUN,
        expect: &[("bp1_tied", "ok", "2026-10-18 09:00:00", 0)],
    },
    Case {
        name: "the-winner-inserted-first",
        rows: WINNER_INSERTED_FIRST,
        expect: &[("bp2_first", "ok", "2026-10-18 09:00:00", 0)],
    },
    Case {
        name: "five-checks-tied-at-one-instant",
        rows: TIED_ACROSS_CHECKS,
        expect: &[
            ("bp3-b", "ok", "2026-10-18 09:00:00", 1),
            ("bp30b", "ok", "2026-10-18 09:00:00", 2),
            ("bp3Ab", "ok", "2026-10-18 09:00:00", 3),
            ("bp3_b", "ok", "2026-10-18 09:00:00", 4),
            ("bp3ab", "ok", "2026-10-18 09:00:00", 5),
            ("bp3zz", "violated", "2026-10-17 09:00:00", 6),
        ],
    },
    Case {
        name: "no-tie-at-all",
        rows: NO_TIE_AT_ALL,
        expect: &[
            ("bp4_alpha", "ok", "2026-10-18 09:00:00", 0),
            ("bp4_beta", "violated", "2026-10-17 09:00:00", 2),
            ("bp4_gamma", "error", "2026-10-16 09:00:00", 0),
        ],
    },
];

/// One case's rows in an in-memory SQLite database.
fn check_store(case: &Case) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store.execute_batch(SCHEMA).expect("the generated schema");
    for row in case.rows {
        for field in [row.name, row.ran_at, row.status] {
            assert!(!field.contains('\''), "{}: {field}", case.name);
        }
        store
            .execute_batch(&format!(
                "INSERT INTO invariant_checks (id, check_name, ran_at, status, issue_count) \
                 VALUES ({}, '{}', '{}', '{}', {});",
                row.id, row.name, row.ran_at, row.status, row.issues
            ))
            .unwrap_or_else(|e| panic!("{}: inserting id {}: {e:?}", case.name, row.id));
    }
    store
}

/// `(check_name, status, ran_at, issue_count)` per line, in order.
fn rendered(rows: &[InvariantResult]) -> String {
    rows.iter()
        .map(|r| {
            format!(
                "{} | {} | {} | {}\n",
                r.check_name,
                r.status,
                r.ran_at.as_deref().unwrap_or("<null>"),
                r.issue_count
            )
        })
        .collect()
}

/// The same rendering, from a case's hand-written expectation.
fn rendered_expectation(case: &Case) -> String {
    case.expect
        .iter()
        .map(|(name, status, ran_at, issues)| format!("{name} | {status} | {ran_at} | {issues}\n"))
        .collect()
}

#[test]
fn the_newest_result_of_each_check() {
    let got = |c: &Case| rendered(&invariant_results(&check_store(c)).unwrap());
    agree(CASES, |c| c.name, got, rendered_expectation);
}

// --- The newest reconcile of each machine ---

/// The live `fleet_machines` and `reconcile_runs`, cut the same way.
const FLEET_SCHEMA: &str = "\
CREATE TABLE fleet_machines (
    id INTEGER PRIMARY KEY AUTOINCREMENT, machine_name TEXT NOT NULL,
    last_deployed_at TIMESTAMP);
CREATE TABLE reconcile_runs (
    id INTEGER PRIMARY KEY, machine_name TEXT NOT NULL,
    ran_at TEXT NOT NULL DEFAULT (datetime('now')),
    status TEXT NOT NULL DEFAULT 'ok'
      CHECK (status IN ('ok', 'drift', 'unreachable', 'error')));";

/// One generated `fleet_machines` row.
struct Machine {
    id: i64,
    name: &'static str,
    deployed: Option<&'static str>,
}

/// One generated `reconcile_runs` row.
struct Run {
    id: i64,
    machine: &'static str,
    ran_at: &'static str,
    status: &'static str,
}

/// One `fleet_reconciles` comparison: two tables in, one answer out.
struct FleetCase {
    /// What the case is for, as the failure message prints it.
    name: &'static str,
    machines: &'static [Machine],
    /// **In insert order**, which [`THE_WINNER_STORED_FIRST_M`] depends on
    /// and nothing else does.
    runs: &'static [Run],
    /// `(machine_name, last_deployed_at, last_run, last_status)` in the
    /// order [`fleet_reconciles`] must return them, `<null>` spelled as
    /// [`rendered_fleet`] spells it.
    expect: &'static [(&'static str, &'static str, &'static str, &'static str)],
}

/// Four runs at one instant, the winner inserted **last**.
#[rustfmt::skip]
const TIE_AT_THE_NEWEST_RECONCILE_M: &[Machine] = &[
    Machine { id: ID_BAND + 41, name: "fr1_tied", deployed: Some("2026-09-30 11:00:00") },
];

#[rustfmt::skip]
const TIE_AT_THE_NEWEST_RECONCILE_R: &[Run] = &[
    // Older than the tie, so MAX(rr.ran_at) has two values to choose from.
    Run { id: ID_BAND + 41, machine: "fr1_tied", ran_at: "2026-10-16 12:00:00", status: "unreachable" },
    // Four at one instant. The right answer is the highest id.
    Run { id: ID_BAND + 42, machine: "fr1_tied", ran_at: "2026-10-18 09:00:00", status: "error"       },
    Run { id: ID_BAND + 43, machine: "fr1_tied", ran_at: "2026-10-18 09:00:00", status: "unreachable" },
    Run { id: ID_BAND + 44, machine: "fr1_tied", ran_at: "2026-10-18 09:00:00", status: "drift"       },
    Run { id: ID_BAND + 45, machine: "fr1_tied", ran_at: "2026-10-18 09:00:00", status: "ok"          },
];

/// The same tie, with the winner inserted first.
#[rustfmt::skip]
const THE_WINNER_STORED_FIRST_M: &[Machine] = &[
    Machine { id: ID_BAND + 51, name: "fr2_first", deployed: Some("2026-09-30 11:00:00") },
];

#[rustfmt::skip]
const THE_WINNER_STORED_FIRST_R: &[Run] = &[
    // The right answer, stored first rather than last. Status-by-rank is
    // the case above's exactly, so the only difference between the two
    // inputs is the order they are written in.
    Run { id: ID_BAND + 56, machine: "fr2_first", ran_at: "2026-10-18 09:00:00", status: "ok"          },
    Run { id: ID_BAND + 55, machine: "fr2_first", ran_at: "2026-10-18 09:00:00", status: "drift"       },
    Run { id: ID_BAND + 54, machine: "fr2_first", ran_at: "2026-10-18 09:00:00", status: "unreachable" },
    Run { id: ID_BAND + 53, machine: "fr2_first", ran_at: "2026-10-18 09:00:00", status: "error"       },
    Run { id: ID_BAND + 52, machine: "fr2_first", ran_at: "2026-10-16 12:00:00", status: "unreachable" },
];

/// Two machines that have never been reconciled, one of them never
/// deployed either.
#[rustfmt::skip]
const NEVER_RECONCILED_M: &[Machine] = &[
    Machine { id: ID_BAND + 61, name: "fr3_deployed", deployed: Some("2026-09-28 11:00:00") },
    Machine { id: ID_BAND + 62, name: "fr3_never",    deployed: None                        },
];

const NEVER_RECONCILED_R: &[Run] = &[];

/// One machine name under two ids, with the same `last_deployed_at`.
/// With two different ones SQLite does not say which it returns.
#[rustfmt::skip]
const ONE_NAME_IN_TWO_NETWORKS_M: &[Machine] = &[
    Machine { id: ID_BAND + 71, name: "fr4_shared", deployed: Some("2026-09-27 11:00:00") },
    Machine { id: ID_BAND + 72, name: "fr4_shared", deployed: Some("2026-09-27 11:00:00") },
];

#[rustfmt::skip]
const ONE_NAME_IN_TWO_NETWORKS_R: &[Run] = &[
    // The newer run at the LOWER id, which is the only place in this
    // table where those two orders disagree. See the doc comment's last
    // paragraph: with them agreeing everywhere, the subquery's
    // `rr2.ran_at DESC` was caught by nothing.
    Run { id: ID_BAND + 71, machine: "fr4_shared", ran_at: "2026-10-12 09:00:00", status: "ok"    },
    Run { id: ID_BAND + 72, machine: "fr4_shared", ran_at: "2026-10-11 09:00:00", status: "drift" },
];

/// Five machines with one run each, no tie anywhere, and a run whose
/// machine does not exist.
#[rustfmt::skip]
const NO_TIE_AND_AN_ORPHAN_M: &[Machine] = &[
    // Ascending id, descending in byte order: 'a' > '_' > 'A' > '0' > '-'.
    Machine { id: ID_BAND + 81, name: "fr5ab", deployed: Some("2026-09-21 11:00:00") },
    Machine { id: ID_BAND + 82, name: "fr5_b", deployed: Some("2026-09-22 11:00:00") },
    Machine { id: ID_BAND + 83, name: "fr5Ab", deployed: Some("2026-09-23 11:00:00") },
    Machine { id: ID_BAND + 84, name: "fr50b", deployed: Some("2026-09-24 11:00:00") },
    Machine { id: ID_BAND + 85, name: "fr5-b", deployed: Some("2026-09-25 11:00:00") },
];

#[rustfmt::skip]
const NO_TIE_AND_AN_ORPHAN_R: &[Run] = &[
    Run { id: ID_BAND + 81, machine: "fr5ab",      ran_at: "2026-10-01 09:00:00", status: "ok"          },
    Run { id: ID_BAND + 82, machine: "fr5_b",      ran_at: "2026-10-02 09:00:00", status: "drift"       },
    Run { id: ID_BAND + 83, machine: "fr5Ab",      ran_at: "2026-10-03 09:00:00", status: "unreachable" },
    Run { id: ID_BAND + 84, machine: "fr50b",      ran_at: "2026-10-04 09:00:00", status: "error"       },
    Run { id: ID_BAND + 85, machine: "fr5-b",      ran_at: "2026-10-05 09:00:00", status: "ok"          },
    // No fleet_machines row: must not appear in the answer.
    Run { id: ID_BAND + 89, machine: "fr5_orphan", ran_at: "2026-10-09 09:00:00", status: "drift"       },
];

const FLEET_CASES: &[FleetCase] = &[
    FleetCase {
        name: "tie-at-the-newest-reconcile",
        machines: TIE_AT_THE_NEWEST_RECONCILE_M,
        runs: TIE_AT_THE_NEWEST_RECONCILE_R,
        expect: &[(
            "fr1_tied",
            "2026-09-30 11:00:00",
            "2026-10-18 09:00:00",
            "ok",
        )],
    },
    FleetCase {
        name: "the-winner-stored-first",
        machines: THE_WINNER_STORED_FIRST_M,
        runs: THE_WINNER_STORED_FIRST_R,
        expect: &[(
            "fr2_first",
            "2026-09-30 11:00:00",
            "2026-10-18 09:00:00",
            "ok",
        )],
    },
    FleetCase {
        name: "never-reconciled",
        machines: NEVER_RECONCILED_M,
        runs: NEVER_RECONCILED_R,
        expect: &[
            ("fr3_deployed", "2026-09-28 11:00:00", "<null>", "<null>"),
            ("fr3_never", "<null>", "<null>", "<null>"),
        ],
    },
    FleetCase {
        name: "one-name-in-two-networks",
        machines: ONE_NAME_IN_TWO_NETWORKS_M,
        runs: ONE_NAME_IN_TWO_NETWORKS_R,
        expect: &[(
            "fr4_shared",
            "2026-09-27 11:00:00",
            "2026-10-12 09:00:00",
            "ok",
        )],
    },
    FleetCase {
        name: "no-tie-and-an-orphan-run",
        machines: NO_TIE_AND_AN_ORPHAN_M,
        runs: NO_TIE_AND_AN_ORPHAN_R,
        expect: &[
            ("fr5-b", "2026-09-25 11:00:00", "2026-10-05 09:00:00", "ok"),
            (
                "fr50b",
                "2026-09-24 11:00:00",
                "2026-10-04 09:00:00",
                "error",
            ),
            (
                "fr5Ab",
                "2026-09-23 11:00:00",
                "2026-10-03 09:00:00",
                "unreachable",
            ),
            (
                "fr5_b",
                "2026-09-22 11:00:00",
                "2026-10-02 09:00:00",
                "drift",
            ),
            ("fr5ab", "2026-09-21 11:00:00", "2026-10-01 09:00:00", "ok"),
        ],
    },
];

/// A fixture string as a SQL literal, or `NULL`.
fn literal(value: Option<&str>) -> String {
    match value {
        Some(v) => format!("'{v}'"),
        None => "NULL".to_string(),
    }
}

/// One fleet case's rows in an in-memory SQLite database.
fn fleet_store(case: &FleetCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(FLEET_SCHEMA)
        .expect("the generated fleet schema");
    // [`check_store`]'s assertion, over this case's fields: an
    // interpolated quote is a malformed statement rather than an error.
    for field in case
        .machines
        .iter()
        .flat_map(|m| [Some(m.name), m.deployed])
        .flatten()
        .chain(
            case.runs
                .iter()
                .flat_map(|r| [r.machine, r.ran_at, r.status]),
        )
    {
        assert!(!field.contains('\''), "{}: {field}", case.name);
    }
    for m in case.machines {
        store
            .execute_batch(&format!(
                "INSERT INTO fleet_machines (id, machine_name, last_deployed_at) \
                 VALUES ({}, '{}', {});",
                m.id,
                m.name,
                literal(m.deployed)
            ))
            .unwrap_or_else(|e| panic!("{}: inserting machine {}: {e:?}", case.name, m.id));
    }
    for r in case.runs {
        store
            .execute_batch(&format!(
                "INSERT INTO reconcile_runs (id, machine_name, ran_at, status) \
                 VALUES ({}, '{}', '{}', '{}');",
                r.id, r.machine, r.ran_at, r.status
            ))
            .unwrap_or_else(|e| panic!("{}: inserting run {}: {e:?}", case.name, r.id));
    }
    store
}

/// `(machine_name, last_deployed_at, last_run, last_status)` per line.
fn rendered_fleet(rows: &[MachineReconcile]) -> String {
    rows.iter()
        .map(|r| {
            format!(
                "{} | {} | {} | {}\n",
                r.machine_name,
                r.last_deployed_at.as_deref().unwrap_or("<null>"),
                r.last_run.as_deref().unwrap_or("<null>"),
                r.last_status.as_deref().unwrap_or("<null>")
            )
        })
        .collect()
}

/// The same rendering, from a fleet case's hand-written expectation.
fn rendered_fleet_expectation(case: &FleetCase) -> String {
    case.expect
        .iter()
        .map(|(name, deployed, run, status)| format!("{name} | {deployed} | {run} | {status}\n"))
        .collect()
}

#[test]
fn the_newest_reconcile_of_each_machine() {
    let got = |c: &FleetCase| rendered_fleet(&fleet_reconciles(&fleet_store(c)).unwrap());
    agree(FLEET_CASES, |c| c.name, got, rendered_fleet_expectation);
}

// --- Walking the graph ---

/// The live `entities` and `relations`, cut the same way.
const GRAPH_SCHEMA: &str = "\
CREATE TABLE entities (
    id               INTEGER PRIMARY KEY,
    kind             TEXT NOT NULL,
    external_ref     TEXT,
    source_authority TEXT NOT NULL,
    label            TEXT,
    observed_at      TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(kind, external_ref));
CREATE TABLE relations (
    id               INTEGER PRIMARY KEY,
    from_entity_id   INTEGER NOT NULL REFERENCES entities(id)
                       ON DELETE CASCADE,
    kind             TEXT NOT NULL,
    to_entity_id     INTEGER NOT NULL REFERENCES entities(id)
                       ON DELETE CASCADE,
    source_authority TEXT NOT NULL,
    observed_at      TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(from_entity_id, kind, to_entity_id));";

/// The relation kind every root-to-child edge carries.
const TRUNK_KIND: &str = "ran";

/// The kinds a child's one outbound edge takes, cycled by child index.
const BRANCH_KINDS: [&str; 3] = ["installs", "ran", "wants"];

/// A relation kind that exists in no generated row.
const ABSENT_KIND: &str = "no-such-relation-kind";

/// A generated star, a walk over it, and the width `membership` pads the
/// second level to.
struct GraphCase {
    /// What the case is for, as the failure message prints it.
    name: &'static str,
    /// Prefix for every `external_ref` this case writes, so a failure
    /// names the case without a lookup.
    slug: &'static str,
    /// Children of the root, which is the size of the level-2 frontier
    /// and therefore the thing that picks the bucket.
    fanout: usize,
    /// The bucket `fanout` selects, and the claim this field makes is
    /// checked by [`every_case_selects_the_bucket_it_claims`].
    bucket: usize,
    /// `--via`, verbatim. Empty means every kind.
    via: &'static [&'static str],
    /// How deep the walk goes. 2 for every case whose subject is the
    /// level-2 bucket, which is all of them but the control.
    depth: usize,
}

/// One anchor, no `via`: the control, and the only case that reads no
/// placeholder arithmetic at all.
const ONE_ANCHOR_NO_VIA: GraphCase = GraphCase {
    name: "one-anchor-and-no-via",
    slug: "mp1",
    fanout: 1,
    bucket: 1,
    via: &[],
    depth: 2,
};

/// Four anchors into the bucket of four: no padding, two `via` kinds.
const BUCKET_4_EXACT: GraphCase = GraphCase {
    name: "bucket-4-exactly-and-two-via-kinds",
    slug: "mp2",
    fanout: 4,
    bucket: 4,
    via: &[TRUNK_KIND, "installs"],
    depth: 2,
};

/// Five anchors padded to sixteen, two `via` kinds.
const BUCKET_16_PADDED: GraphCase = GraphCase {
    name: "bucket-16-padded-and-two-via-kinds",
    slug: "mp3",
    fanout: 5,
    bucket: 16,
    via: &[TRUNK_KIND, "installs"],
    depth: 2,
};

/// Seventeen anchors padded to sixty-four, and a `via` of **one** kind.
const BUCKET_64_ONE_VIA_KIND: GraphCase = GraphCase {
    name: "bucket-64-padded-and-one-via-kind",
    slug: "mp4",
    fanout: 17,
    bucket: 64,
    via: &[TRUNK_KIND],
    depth: 2,
};

/// Sixty-five anchors padded to two hundred and fifty-six, and a `via`
/// of **three** kinds.
const BUCKET_256_THREE_VIA_KINDS: GraphCase = GraphCase {
    name: "bucket-256-padded-and-three-via-kinds",
    slug: "mp5",
    fanout: 65,
    bucket: 256,
    via: &[TRUNK_KIND, "installs", "wants"],
    depth: 2,
};

/// A `via` whose second kind matches nothing.
const VIA_MATCHING_NOTHING: GraphCase = GraphCase {
    name: "a-via-kind-no-edge-carries",
    slug: "mp6",
    fanout: 5,
    bucket: 16,
    via: &[TRUNK_KIND, ABSENT_KIND],
    depth: 2,
};

const GRAPH_CASES: &[GraphCase] = &[
    ONE_ANCHOR_NO_VIA,
    BUCKET_4_EXACT,
    BUCKET_16_PADDED,
    BUCKET_64_ONE_VIA_KIND,
    BUCKET_256_THREE_VIA_KINDS,
    VIA_MATCHING_NOTHING,
];

/// Far above any case's fan-out, so the per-anchor cap never cuts.
const NO_CAP: i64 = 10_000;

/// `(id, kind, external_ref, label)` for every entity one case writes.
fn graph_nodes(case: &GraphCase) -> Vec<(i64, &'static str, String)> {
    let mut rows = vec![(ID_BAND + 1, "Machine", format!("{}-root", case.slug))];
    for i in 0..case.fanout {
        rows.push((
            ID_BAND + 100 + i as i64,
            "Deployment",
            format!("{}-c{i:04}", case.slug),
        ));
    }
    for i in 0..case.fanout {
        rows.push((
            ID_BAND + 1000 + i as i64,
            "StorePath",
            format!("{}-g{i:04}", case.slug),
        ));
    }
    rows
}

/// `(id, from, kind, to)` for every relation one case writes.
fn graph_rels(case: &GraphCase) -> Vec<(i64, i64, &'static str, i64)> {
    let mut rows = Vec::new();
    for i in 0..case.fanout {
        rows.push((
            ID_BAND + 100 + i as i64,
            ID_BAND + 1,
            TRUNK_KIND,
            ID_BAND + 100 + i as i64,
        ));
    }
    for i in 0..case.fanout {
        rows.push((
            ID_BAND + 1000 + i as i64,
            ID_BAND + 100 + i as i64,
            BRANCH_KINDS[i % BRANCH_KINDS.len()],
            ID_BAND + 1000 + i as i64,
        ));
    }
    rows
}

/// One case's graph in an in-memory SQLite database.
fn graph_store(case: &GraphCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(GRAPH_SCHEMA)
        .expect("the generated schema");
    let mut batch = String::new();
    for (id, kind, ext) in graph_nodes(case) {
        assert!(!ext.contains('\''), "{}: {ext}", case.name);
        batch.push_str(&format!(
            "INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) \
             VALUES ({id}, '{kind}', '{ext}', 'templedb', NULL, '2026-10-01 00:00:00');\n"
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting entities: {e:?}", case.name));
    let mut batch = String::new();
    for (id, from, kind, to) in graph_rels(case) {
        batch.push_str(&format!(
            "INSERT INTO relations (id, from_entity_id, kind, to_entity_id, source_authority, \
             observed_at) VALUES ({id}, {from}, '{kind}', {to}, 'templedb', \
             '2026-10-01 00:00:00');\n"
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting relations: {e:?}", case.name));
    store
}

/// `depth | relation kind | peer address` per hit, then the truncation
/// flag.
fn rendered_graph(walk: &Traced) -> String {
    let mut out: String = walk
        .hits
        .iter()
        .map(|h| {
            format!(
                "{} | {} | {}\n",
                h.depth,
                h.edge.relkind,
                h.edge.peer_address()
            )
        })
        .collect();
    out.push_str(if walk.truncated {
        "truncated\n"
    } else {
        "complete\n"
    });
    out
}

/// The same rendering, from the case and not from the query.
fn rendered_graph_expectation(case: &GraphCase) -> String {
    let passes = |kind: &str| case.via.is_empty() || case.via.contains(&kind);
    let mut out = String::new();
    if passes(TRUNK_KIND) {
        for i in 0..case.fanout {
            out.push_str(&format!(
                "1 | {TRUNK_KIND} | Deployment/{}-c{i:04}\n",
                case.slug
            ));
        }
        if case.depth >= 2 {
            for i in 0..case.fanout {
                let kind = BRANCH_KINDS[i % BRANCH_KINDS.len()];
                if passes(kind) {
                    out.push_str(&format!("2 | {kind} | StorePath/{}-g{i:04}\n", case.slug));
                }
            }
        }
    }
    out.push_str("complete\n");
    out
}

/// The widths in the table are the ones the walk really uses.
#[test]
fn every_case_selects_the_bucket_it_claims() {
    for case in GRAPH_CASES {
        assert_eq!(
            bucket_for(case.fanout),
            case.bucket,
            "{}: a fan-out of {} selects the bucket of {}, not the {} this table claims",
            case.name,
            case.fanout,
            bucket_for(case.fanout),
            case.bucket
        );
    }
    let mut buckets: Vec<usize> = GRAPH_CASES.iter().map(|c| c.bucket).collect();
    buckets.sort_unstable();
    buckets.dedup();
    assert_eq!(
        buckets,
        vec![1, 4, 16, 64, 256],
        "the case table no longer covers the buckets its section comment claims"
    );
    // And that the padding is really padding in the cases that say so:
    // `fanout == bucket` is the unpadded control and everything above
    // it must exceed its own fan-out.
    assert_eq!(
        GRAPH_CASES.iter().filter(|c| c.bucket == c.fanout).count(),
        2,
        "the unpadded cases are `one-anchor-and-no-via` and \
         `bucket-4-exactly-and-two-via-kinds`, and nothing else"
    );
}

#[test]
fn a_walk_reaches_the_neighbours_of_every_anchor() {
    let got = |c: &GraphCase| {
        let via: Vec<String> = c.via.iter().map(|k| k.to_string()).collect();
        let root = format!("{}-root", c.slug);
        let store = graph_store(c);
        rendered_graph(
            &trace(
                &store,
                "Machine",
                &root,
                c.depth,
                Direction::Out,
                &via,
                NO_CAP,
            )
            .unwrap(),
        )
    };
    agree(GRAPH_CASES, |c| c.name, got, rendered_graph_expectation);
}

// --- Searching content ---

/// The four tables `search_content` joins, cut to the columns it reads.
const SEARCH_SCHEMA: &str = "\
CREATE TABLE projects (
    id   INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT);
CREATE TABLE project_files (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    file_path  TEXT NOT NULL,
    status     TEXT);
CREATE TABLE content_blobs (
    hash_sha256     TEXT PRIMARY KEY,
    content_text    TEXT,
    content_type    TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL,
    created_at      TEXT NOT NULL);
CREATE TABLE file_contents (
    id              INTEGER PRIMARY KEY,
    file_id         INTEGER NOT NULL REFERENCES project_files(id),
    content_hash    TEXT NOT NULL REFERENCES content_blobs(hash_sha256),
    file_size_bytes INTEGER NOT NULL,
    is_current      INTEGER,
    updated_at      TEXT NOT NULL);";

/// The project slug every generated document sits under.
const SEARCH_SLUG: &str = "escapes";

/// One generated document.
struct Doc {
    path: &'static str,
    text: &'static str,
}

/// One `search_content` comparison.
struct SearchCase {
    /// What the case is for, as the failure message prints it.
    name: &'static str,
    /// The corpus, in insert order.
    docs: &'static [Doc],
    /// The query, exactly as it reaches `Query::parse`.
    pattern: &'static str,
    /// The paths that must come back, **in ranked order**.
    expect: &'static [&'static str],
}

/// A plain term, with control characters elsewhere in the corpus.
const PLAIN_TERM_BESIDE_ESCAPES: SearchCase = SearchCase {
    name: "a-plain-term-beside-escaping-documents",
    docs: &[
        Doc {
            path: "dup.rs",
            text: "alpha and alpha again, padded ok",
        },
        Doc {
            path: "once.rs",
            text: "alpha once, and padding to match",
        },
        Doc {
            path: "ctrl.rs",
            text: "no match here \u{1} at all",
        },
    ],
    pattern: "alpha",
    expect: &["dup.rs", "once.rs"],
};

/// A term that is one U+0001.
const A_TERM_OF_ONE_INTRODUCER: SearchCase = SearchCase {
    name: "a-term-of-one-introducer",
    docs: &[
        Doc {
            path: "has.rs",
            text: "before \u{1} after",
        },
        Doc {
            path: "plain.rs",
            text: "before after",
        },
    ],
    pattern: "\u{1}",
    expect: &["has.rs"],
};

/// A term that is one U+0000. `LIKE` stops at it and selects every row, so
/// the narrowing in Rust is what answers.
const A_TERM_OF_ONE_NUL: SearchCase = SearchCase {
    name: "a-term-of-one-nul",
    docs: &[
        Doc {
            path: "has.rs",
            text: "before \u{0} after",
        },
        Doc {
            path: "plain.rs",
            text: "before after",
        },
    ],
    pattern: "\u{0}",
    expect: &["has.rs"],
};

/// U+0001 then `'1'`, which a NUL must not match.
const A_TERM_RESEMBLING_A_STORED_ESCAPE: SearchCase = SearchCase {
    name: "a-term-resembling-a-stored-escape",
    docs: &[
        Doc {
            path: "soh1.rs",
            text: "x \u{1}1 y",
        },
        Doc {
            path: "nul.rs",
            text: "x \u{0} y",
        },
    ],
    pattern: "\u{1}1",
    expect: &["soh1.rs"],
};

/// A NUL term must not match a literal U+0001 `'0'`.
const A_NUL_TERM_IS_NOT_A_STORED_ESCAPE: SearchCase = SearchCase {
    name: "a-nul-term-is-not-a-stored-escape",
    docs: &[Doc {
        path: "lit.rs",
        text: "x \u{1}0 y",
    }],
    pattern: "\u{0}",
    expect: &[],
};

/// A document that matches the term only once ASCII case is folded.
const A_DOCUMENT_IN_UPPERCASE: SearchCase = SearchCase {
    name: "a-document-the-term-matches-only-after-ascii-folding",
    docs: &[
        Doc {
            path: "caps.rs",
            text: "ALPHA and AlPhA, twice over",
        },
        Doc {
            path: "plain.rs",
            text: "nothing of the sort here",
        },
    ],
    pattern: "alpha",
    expect: &["caps.rs"],
};

/// A document that would match only if something folded **non**-ASCII.
const A_DOCUMENT_IN_UNICODE_UPPERCASE: SearchCase = SearchCase {
    name: "a-document-only-a-unicode-fold-would-match",
    docs: &[
        Doc {
            path: "upper.rs",
            text: "ÉCOLE normale",
        },
        Doc {
            path: "lower.rs",
            text: "école normale",
        },
    ],
    pattern: "école",
    expect: &["lower.rs"],
};

/// Two terms, and one document that holds only the first.
const A_DOCUMENT_WHOSE_ESCAPE_ADDS_THE_TERM: SearchCase = SearchCase {
    name: "a-document-whose-escape-adds-the-term",
    docs: &[
        Doc {
            path: "a.rs",
            text: "alpha alpha alpha 0 pqrs",
        },
        Doc {
            path: "b.rs",
            text: "alpha 0 0 0 pqrstuvwxyza",
        },
        Doc {
            path: "ghost.rs",
            text: "alpha \u{0} and no digit",
        },
    ],
    pattern: "alpha 0",
    expect: &["a.rs", "b.rs"],
};

/// Two terms, one a NUL. `LIKE` selects both documents, and the one without
/// the NUL has to go in Rust.
const ONE_TERM_OF_TWO: SearchCase = SearchCase {
    name: "one-term-of-two",
    docs: &[
        Doc {
            path: "both.rs",
            text: "alpha \u{0} after",
        },
        Doc {
            path: "one.rs",
            text: "alpha after",
        },
    ],
    pattern: "alpha \u{0}",
    expect: &["both.rs"],
};

const SEARCH_CASES: &[SearchCase] = &[
    ONE_TERM_OF_TWO,
    PLAIN_TERM_BESIDE_ESCAPES,
    A_TERM_OF_ONE_INTRODUCER,
    A_TERM_OF_ONE_NUL,
    A_TERM_RESEMBLING_A_STORED_ESCAPE,
    A_NUL_TERM_IS_NOT_A_STORED_ESCAPE,
    A_DOCUMENT_IN_UPPERCASE,
    A_DOCUMENT_IN_UNICODE_UPPERCASE,
    A_DOCUMENT_WHOSE_ESCAPE_ADDS_THE_TERM,
];

/// No practical limit, so `--limit` never decides the comparison.
const SEARCH_NO_LIMIT: i64 = 10_000;

/// Every document's `hash_sha256`, which is its index and not a digest.
fn search_hash(i: usize) -> String {
    format!("escapes-{i:04}")
}

/// One case's corpus. The text goes in as hex: a NUL inside a SQL literal
/// would cut the statement short.
fn search_store(case: &SearchCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(SEARCH_SCHEMA)
        .expect("the generated schema");
    let mut batch = format!(
        "INSERT INTO projects (id, slug, name) VALUES ({ID_BAND}, '{SEARCH_SLUG}', 'escapes');\n"
    );
    for (i, doc) in case.docs.iter().enumerate() {
        let id = ID_BAND + i as i64;
        let hex: String = doc
            .text
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let bytes = doc.text.len();
        batch.push_str(&format!(
            "INSERT INTO project_files (id, project_id, file_path, status) \
             VALUES ({id}, {ID_BAND}, '{}', 'active');\n\
             INSERT INTO content_blobs (hash_sha256, content_text, content_type, \
             file_size_bytes, created_at) VALUES ('{}', CAST(x'{hex}' AS TEXT), 'text/plain', \
             {bytes}, '2026-10-01 00:00:00');\n\
             INSERT INTO file_contents (id, file_id, content_hash, file_size_bytes, \
             is_current, updated_at) VALUES ({id}, {id}, '{}', {bytes}, 1, \
             '2026-10-01 00:00:00');\n",
            doc.path,
            search_hash(i),
            search_hash(i),
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: building the corpus: {e:?}", case.name));
    store
}

/// The paths, in ranked order. Where two are expected they are equally long,
/// so the order is decided by how often the terms occur.
#[test]
fn a_content_search_finds_the_documents_holding_every_term() {
    let got = |c: &SearchCase| {
        let (hits, dropped) =
            search_content(&search_store(c), c.pattern, None, SEARCH_NO_LIMIT).unwrap();
        assert_eq!(dropped, 0, "{}", c.name);
        hits.iter().map(|h| format!("{}\n", h.path)).collect()
    };
    let want = |c: &SearchCase| c.expect.iter().map(|p| format!("{p}\n")).collect();
    agree(SEARCH_CASES, |c| c.name, got, want);
}

/// Bytes: 15. There are 14 characters, and `LENGTH` of the text stops at the
/// NUL and says 6. The score depends on it and is never printed.
#[test]
fn the_corpus_is_measured_in_bytes() {
    let case = SearchCase {
        name: "corpus-length",
        docs: &[Doc {
            path: "nul.rs",
            text: "before\u{0}after\u{1}é",
        }],
        pattern: "before",
        expect: &["nul.rs"],
    };
    let stats = corpus_stats(&search_store(&case)).unwrap();
    assert_eq!((stats.docs, stats.total_bytes), (1, 15));
}

// --- Import counts per project ---

/// One generated `hygiene` fixture, as its `imports` edges.
struct HygieneCase {
    name: &'static str,
    /// Edges with no bridge chain, so `bridge_count` is 0 and each one
    /// is a dead candidate.
    dead: &'static [(&'static str, &'static str)],
    /// Edges given a full `defines`/`calls`/`defines` chain, so
    /// `bridge_count` is 1 and each one counts in `total_imports`
    /// without counting in `dead_candidates`.
    bridged: &'static [(&'static str, &'static str)],
}

/// The shape the live data has.
const THE_ORDINARY_SHAPE: HygieneCase = HygieneCase {
    name: "the-ordinary-shape",
    dead: &[("proj/a.rs", "proj/b.rs")],
    bridged: &[],
};

/// A ref with no `/` beside an ordinary one. `instr` gives 0, the length is
/// -1, and SQLite answers the empty string, as Python gets it.
const A_REF_WITH_NO_SEPARATOR: HygieneCase = HygieneCase {
    name: "a-ref-with-no-separator",
    dead: &[("a.rs", "proj/b.rs"), ("proj/a.rs", "proj/c.rs")],
    bridged: &[],
};

/// The separator first: a length of exactly 0.
const A_REF_THAT_BEGINS_WITH_THE_SEPARATOR: HygieneCase = HygieneCase {
    name: "a-ref-that-begins-with-the-separator",
    dead: &[("/a.rs", "proj/b.rs")],
    bridged: &[],
};

/// An empty ref, which reaches the same length of -1.
const AN_EMPTY_REF: HygieneCase = HygieneCase {
    name: "an-empty-ref",
    dead: &[("", "proj/b.rs")],
    bridged: &[],
};

/// A NUL before the separator, where `substr` stops and `instr` does not.
const A_SEPARATOR_AFTER_AN_ESCAPE: HygieneCase = HygieneCase {
    name: "a-separator-after-an-escape",
    dead: &[("pr\u{0}oj/a.rs", "pr\u{0}oj/b.rs")],
    bridged: &[],
};

/// Two slugs tied on both counts, so only the last sort key separates them.
const TWO_SLUGS_THAT_DIFFER_AT_AN_ESCAPE: HygieneCase = HygieneCase {
    name: "two-slugs-that-differ-at-an-escape",
    dead: &[("a\u{0}b/x.rs", "z/x.rs"), ("a0b/x.rs", "z/y.rs")],
    bridged: &[],
};

/// The one case whose two counts differ.
const A_BRIDGED_IMPORT_BESIDE_A_DEAD_ONE: HygieneCase = HygieneCase {
    name: "a-bridged-import-beside-a-dead-one",
    dead: &[("proj/c.rs", "proj/d.rs")],
    bridged: &[("proj/a.rs", "proj/b.rs")],
};

const HYGIENE_CASES: &[HygieneCase] = &[
    THE_ORDINARY_SHAPE,
    A_REF_WITH_NO_SEPARATOR,
    A_REF_THAT_BEGINS_WITH_THE_SEPARATOR,
    AN_EMPTY_REF,
    A_SEPARATOR_AFTER_AN_ESCAPE,
    TWO_SLUGS_THAT_DIFFER_AT_AN_ESCAPE,
    A_BRIDGED_IMPORT_BESIDE_A_DEAD_ONE,
];

/// Every `File` entity one case needs, as `(id, external_ref)`.
fn hygiene_files(case: &HygieneCase) -> Vec<(i64, &'static str)> {
    let mut seen: Vec<&'static str> = Vec::new();
    for (from, to) in case.dead.iter().chain(case.bridged) {
        for r in [from, to] {
            if !seen.contains(r) {
                seen.push(r);
            }
        }
    }
    seen.into_iter()
        .enumerate()
        .map(|(i, r)| (ID_BAND + i as i64, r))
        .collect()
}

/// The `Symbol` entities the bridged edges need, two per edge.
fn hygiene_symbols(case: &HygieneCase) -> Vec<(i64, String)> {
    (0..case.bridged.len() * 2)
        .map(|i| {
            (
                ID_BAND + HYGIENE_SYMBOL_OFFSET + i as i64,
                format!("sym-{i}"),
            )
        })
        .collect()
}

/// Where the `Symbol` ids start, counted from [`ID_BAND`].
const HYGIENE_SYMBOL_OFFSET: i64 = 1_000;

/// Every relation one case needs, as `(id, from_id, kind, to_id)`.
fn hygiene_relations(case: &HygieneCase) -> Vec<(i64, i64, &'static str, i64)> {
    let files = hygiene_files(case);
    let symbols = hygiene_symbols(case);
    assert!(
        files.len() < HYGIENE_SYMBOL_OFFSET as usize,
        "{}: {} files would overlap the symbol band at +{HYGIENE_SYMBOL_OFFSET}",
        case.name,
        files.len()
    );
    let id_of = |r: &str| -> i64 {
        files
            .iter()
            .find(|(_, f)| *f == r)
            .unwrap_or_else(|| {
                panic!(
                    "{}: `{}` is not in the file list",
                    case.name,
                    r.escape_debug()
                )
            })
            .0
    };
    let mut out = Vec::new();
    let mut next = ID_BAND;
    let mut push = |from: i64, kind: &'static str, to: i64, next: &mut i64| {
        out.push((*next, from, kind, to));
        *next += 1;
    };
    for (from, to) in case.dead.iter().chain(case.bridged) {
        push(id_of(from), "imports", id_of(to), &mut next);
    }
    for (i, (from, to)) in case.bridged.iter().enumerate() {
        let (from_sym, to_sym) = (symbols[i * 2].0, symbols[i * 2 + 1].0);
        push(id_of(from), "defines", from_sym, &mut next);
        push(from_sym, "calls", to_sym, &mut next);
        push(id_of(to), "defines", to_sym, &mut next);
    }
    out
}

/// The slug SQLite's `substr(ref, 1, instr(ref, '/') - 1)` gives. It is not
/// always the prefix before the first `/`: `substr` stops at a NUL and `instr`
/// reads past it.
fn upstream_slug(external_ref: &str) -> String {
    // 0 when there is no separator, which is not a default standing in
    // for "missing": `instr` returns 0 for absent, so the length is -1
    // and SQLite's `substr` returns the empty string. The two happen to
    // be the same number and the reason is arithmetic, not absence.
    let before_separator = external_ref
        .chars()
        .position(|c| c == '/')
        .unwrap_or_default();
    let before_nul = external_ref
        .chars()
        .position(|c| c == '\u{0}')
        .unwrap_or(usize::MAX);
    external_ref
        .chars()
        .take(before_separator.min(before_nul))
        .collect()
}

/// The pane's rows from that rule: `dead_candidates DESC, total_imports DESC,
/// slug`, the first five.
fn rendered_hygiene_expectation(case: &HygieneCase) -> String {
    let mut groups: Vec<(String, i64, i64)> = Vec::new();
    for (edges, is_dead) in [(case.dead, true), (case.bridged, false)] {
        for (from, _) in edges {
            let slug = upstream_slug(from);
            match groups.iter_mut().find(|(s, _, _)| *s == slug) {
                Some(g) => {
                    g.1 += 1;
                    g.2 += i64::from(is_dead);
                }
                None => groups.push((slug, 1, i64::from(is_dead))),
            }
        }
    }
    groups.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then(b.1.cmp(&a.1))
            .then_with(|| a.0.as_bytes().cmp(b.0.as_bytes()))
    });
    groups
        .iter()
        .take(5)
        .map(|(slug, total, dead)| format!("{} | {total} | {dead}\n", slug.escape_debug()))
        .collect()
}

/// One case's graph. The refs go in as hex, as in [`search_store`].
fn hygiene_store(case: &HygieneCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(GRAPH_SCHEMA)
        .expect("the generated schema");
    let hex = |s: &str| -> String { s.as_bytes().iter().map(|b| format!("{b:02x}")).collect() };
    let mut batch = String::new();
    for (id, ext) in hygiene_files(case) {
        batch.push_str(&format!(
            "INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) \
             VALUES ({id}, 'File', CAST(x'{}' AS TEXT), 'templedb', NULL, \
             '2026-10-01 00:00:00');\n",
            hex(ext)
        ));
    }
    for (id, name) in hygiene_symbols(case) {
        batch.push_str(&format!(
            "INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) \
             VALUES ({id}, 'Symbol', '{name}', 'templedb', NULL, '2026-10-01 00:00:00');\n"
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting entities: {e:?}", case.name));
    let mut batch = String::new();
    for (id, from, kind, to) in hygiene_relations(case) {
        batch.push_str(&format!(
            "INSERT INTO relations (id, from_entity_id, kind, to_entity_id, source_authority, \
             observed_at) VALUES ({id}, {from}, '{kind}', {to}, 'templedb', \
             '2026-10-01 00:00:00');\n"
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting relations: {e:?}", case.name));
    store
}

/// `slug | total_imports | dead_candidates` per row, in the order the
/// query returned them.
fn rendered_hygiene(rows: &[templedb_db::HygieneRow]) -> String {
    rows.iter()
        .map(|r| {
            format!(
                "{} | {} | {}\n",
                r.slug.escape_debug(),
                r.total_imports,
                r.dead_candidates
            )
        })
        .collect()
}

#[test]
fn imports_are_counted_under_the_slug_sqlite_cuts() {
    let got = |c: &HygieneCase| rendered_hygiene(&hygiene(&hygiene_store(c)).unwrap());
    agree(HYGIENE_CASES, |c| c.name, got, rendered_hygiene_expectation);
}

// --- Searching entities ---

/// Which of the two searched columns a case puts its payload in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TermColumn {
    Label,
    ExternalRef,
}

/// One `entity search` comparison: some entities, and a query.
struct SearchTermCase {
    name: &'static str,
    column: TermColumn,
    /// The column values.
    values: &'static [&'static str],
    /// What `entity search` is given, verbatim and unlowered.
    term: &'static str,
}

/// The kind every generated row carries, and no other row anywhere does.
const TERM_KIND: &str = "Step82Term";

/// The `external_ref` a [`TermColumn::Label`] case gives its rows.
fn filler_ref(i: usize) -> String {
    format!("zz/f{i}")
}

/// The ordinary shape, and the one a reader should be able to predict.
const AN_ORDINARY_ASCII_TERM: SearchTermCase = SearchTermCase {
    name: "an-ordinary-ascii-term",
    column: TermColumn::Label,
    values: &[
        "DeployCommands.deploy",
        "SafeDeploymentQueries",
        "unrelated",
    ],
    term: "deploy",
};

/// `_` is a character here and not a wildcard.
const A_TERM_WITH_A_LIKE_METACHARACTER: SearchTermCase = SearchTermCase {
    name: "a-term-with-a-like-metacharacter",
    column: TermColumn::Label,
    values: &["deploy_run", "deploymrun"],
    term: "deploy_",
};

/// The payload in the other column, so the second disjunct is reached.
const THE_REF_COLUMN_IS_SEARCHED_TOO: SearchTermCase = SearchTermCase {
    name: "the-ref-column-is-searched-too",
    column: TermColumn::ExternalRef,
    values: &["mach/zMothership2", "mach/other"],
    term: "mothership",
};

/// `LOWER` folds ASCII only.
const A_NON_ASCII_TERM: SearchTermCase = SearchTermCase {
    name: "a-non-ascii-term",
    column: TermColumn::Label,
    values: &["Ä", "ä"],
    term: "Ä",
};

/// A term that is one U+0001.
const A_TERM_HOLDING_THE_INTRODUCER: SearchTermCase = SearchTermCase {
    name: "a-term-holding-the-introducer",
    column: TermColumn::Label,
    values: &["a\u{1}b", "a\u{0}b", "a1b"],
    term: "\u{1}",
};

/// A term holding a U+0000, which `argv` cannot carry and a library
/// caller can.
const A_TERM_HOLDING_A_NUL: SearchTermCase = SearchTermCase {
    name: "a-term-holding-a-nul",
    column: TermColumn::Label,
    values: &["a\u{0}b", "a\u{1}b", "a0b"],
    term: "\u{0}",
};

/// Tells "the pattern stops at the NUL" from "a NUL matches everything".
const A_TERM_WITH_A_NUL_IN_THE_MIDDLE: SearchTermCase = SearchTermCase {
    name: "a-term-with-a-nul-in-the-middle",
    column: TermColumn::Label,
    values: &["xa", "ax", "zz"],
    term: "a\u{0}zzz",
};

/// `0b` is not in `a<NUL>b`.
const A_TERM_THE_ESCAPE_CREATES: SearchTermCase = SearchTermCase {
    name: "a-term-the-escape-creates",
    column: TermColumn::Label,
    values: &["a\u{0}b", "plain"],
    term: "0b",
};

/// `1b` is not in `a<U+0001>b`.
const A_TERM_THE_ESCAPE_CREATES_FROM_AN_INTRODUCER: SearchTermCase = SearchTermCase {
    name: "a-term-the-escape-creates-from-an-introducer",
    column: TermColumn::ExternalRef,
    values: &["a\u{1}b", "plain"],
    term: "1b",
};

const SEARCH_TERM_CASES: &[SearchTermCase] = &[
    AN_ORDINARY_ASCII_TERM,
    A_TERM_WITH_A_LIKE_METACHARACTER,
    THE_REF_COLUMN_IS_SEARCHED_TOO,
    A_NON_ASCII_TERM,
    A_TERM_HOLDING_THE_INTRODUCER,
    A_TERM_HOLDING_A_NUL,
    A_TERM_WITH_A_NUL_IN_THE_MIDDLE,
    A_TERM_THE_ESCAPE_CREATES,
    A_TERM_THE_ESCAPE_CREATES_FROM_AN_INTRODUCER,
];

/// One case's rows as `(id, external_ref, label)`, logical values.
fn search_term_rows(case: &SearchTermCase) -> Vec<(i64, String, Option<String>)> {
    case.values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let id = ID_BAND + i as i64;
            match case.column {
                TermColumn::Label => (id, filler_ref(i), Some((*v).to_string())),
                TermColumn::ExternalRef => (id, (*v).to_string(), None),
            }
        })
        .collect()
}

/// SQL's `LOWER()`: ASCII and nothing else.
fn sql_lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

/// Everything before the first U+0000, which is as much of a `text`
/// value as SQLite's `LIKE` reads.
fn nul_truncated(s: &str) -> &str {
    match s.find('\u{0}') {
        Some(i) => &s[..i],
        None => s,
    }
}

/// The rows SQLite selects. `LIKE` cuts both of its arguments at the first
/// NUL, so `%ab<NUL>c%` becomes `%ab`: ends with `ab`.
fn upstream_selects(value: &str, term: &str) -> bool {
    let lowered = term.to_lowercase();
    let folded = sql_lower(nul_truncated(value));
    match lowered.find('\u{0}') {
        Some(i) => folded.ends_with(&lowered[..i]),
        None => folded.contains(&lowered),
    }
}

/// One match as a line, by content, since `EntityMatch` has no id.
fn rendered_match_line(external_ref: Option<&str>, label: Option<&str>) -> String {
    format!(
        "{} | {}\n",
        external_ref.unwrap_or("(null)").escape_debug(),
        label.unwrap_or("(null)").escape_debug()
    )
}

/// What a rule says the case should select, sorted and rendered.
fn search_term_expectation(case: &SearchTermCase) -> String {
    let mut lines: Vec<String> = search_term_rows(case)
        .into_iter()
        .filter(|(_, ext, label)| {
            upstream_selects(ext, case.term)
                || label
                    .as_deref()
                    .is_some_and(|l| upstream_selects(l, case.term))
        })
        .map(|(_, ext, label)| rendered_match_line(Some(&ext), label.as_deref()))
        .collect();
    lines.sort();
    lines.concat()
}

/// What the query returned, in the same shape.
fn rendered_matches(rows: &[templedb_db::EntityMatch]) -> String {
    let mut lines: Vec<String> = rows
        .iter()
        .map(|r| rendered_match_line(r.external_ref.as_deref(), r.label.as_deref()))
        .collect();
    lines.sort();
    lines.concat()
}

/// One case's entities in a fresh in-memory SQLite.
fn search_term_store(case: &SearchTermCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(GRAPH_SCHEMA)
        .expect("the generated schema");
    let hex = |s: &str| -> String { s.as_bytes().iter().map(|b| format!("{b:02x}")).collect() };
    let mut batch = String::new();
    for (id, ext, label) in search_term_rows(case) {
        let label_sql = match &label {
            Some(l) => format!("CAST(x'{}' AS TEXT)", hex(l)),
            None => "NULL".to_string(),
        };
        batch.push_str(&format!(
            "INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) \
             VALUES ({id}, '{TERM_KIND}', CAST(x'{}' AS TEXT), 'templedb', {label_sql}, \
             '2026-10-01 00:00:00');\n",
            hex(&ext)
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting entities: {e:?}", case.name));
    store
}

/// A limit no case can reach, so `LIMIT` never decides an answer here.
const TERM_LIMIT: i64 = 100;

#[test]
fn an_entity_search_selects_what_sqlites_like_does() {
    let got = |c: &SearchTermCase| {
        let store = search_term_store(c);
        rendered_matches(&search_entities(&store, c.term, Some(TERM_KIND), TERM_LIMIT).unwrap())
    };
    agree(SEARCH_TERM_CASES, |c| c.name, got, search_term_expectation);
}

// --- The checkout a command reads ---

/// The live `checkouts`, cut the same way.
const CHECKOUT_SCHEMA: &str = "\
CREATE TABLE checkouts (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL,
    checkout_path TEXT NOT NULL, branch_name TEXT DEFAULT 'main',
    checkout_at TEXT, last_sync_at TEXT,
    is_active INTEGER, kind TEXT, session_id INTEGER);";

/// The project every row below belongs to.
const CHECKOUT_PROJECT: i64 = ID_BAND + 700;

/// The leaf suffix that means "this directory is not there".
const GONE: &str = "-gone";

/// One generated `checkouts` row, at the columns the query names.
#[derive(Debug, Clone, Copy)]
struct Tree {
    id: i64,
    /// The last component of `checkout_path`. The full path is
    /// [`tree_path`]'s, and a leaf ending in [`GONE`] is absent.
    leaf: &'static str,
    at: Option<&'static str>,
    kind: Option<&'static str>,
    is_active: i32,
}

/// One resolution comparison: some rows, and the three purposes.
struct CheckoutCase {
    name: &'static str,
    /// **In insert order**, which no assertion depends on and which is
    /// written newest-first anyway so a reader can see the sort invert
    /// it.
    rows: &'static [Tree],
}

/// The full `checkout_path` for a leaf.
fn tree_path(leaf: &str) -> String {
    format!("/bp7/{leaf}")
}

/// `os.path.isdir`, as this half declares it.
fn extant_leaf(path: &str) -> bool {
    !path.ends_with(GONE)
}

/// `is_live`, which must never be called: every row below is unowned.
fn never_live(session: i64) -> bool {
    panic!(
        "`is_live` was called for session {session}, so some case carries an owner. \
         This half's cases are all unowned on purpose — see its section comment on why \
         an owned tree cannot be chosen by an order."
    )
}

/// Two unowned edit trees, one with no date.
#[rustfmt::skip]
const TWO_UNOWNED_EDIT_TREES: &[Tree] = &[
    Tree { id: ID_BAND + 701, leaf: "a-retired", at: Some("2026-12-01 00:00:00"), kind: Some("edit"), is_active: 0 },
    Tree { id: ID_BAND + 702, leaf: "a-dated",   at: Some("2026-10-01 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 703, leaf: "a-nulled",  at: None,                       kind: Some("edit"), is_active: 1 },
];

/// The row with no date is the `canonical` one.
#[rustfmt::skip]
const THE_KIND_FILTER_DECIDES: &[Tree] = &[
    Tree { id: ID_BAND + 711, leaf: "b-canonical", at: None,                       kind: Some("canonical"), is_active: 1 },
    Tree { id: ID_BAND + 712, leaf: "b-edit",      at: Some("2026-10-01 00:00:00"), kind: Some("edit"),      is_active: 1 },
];

/// Two rows with no date at all, which tie on the sort key.
#[rustfmt::skip]
const TWO_NULLS_TIE_AND_ID_BREAKS_IT: &[Tree] = &[
    Tree { id: ID_BAND + 721, leaf: "c-dated-lo", at: Some("2026-10-02 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 722, leaf: "c-dated-hi", at: Some("2026-10-02 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 723, leaf: "c-null-lo",  at: None,                        kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 724, leaf: "c-null-hi",  at: None,                        kind: Some("edit"), is_active: 1 },
];

/// The newest tree is gone, so `extant` filters the head off the list
/// and the NULL's placement decides which of the survivors is first.
#[rustfmt::skip]
const THE_NEWEST_TREE_IS_GONE: &[Tree] = &[
    Tree { id: ID_BAND + 731, leaf: "d-newest-gone", at: Some("2026-10-02 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 732, leaf: "d-older",       at: Some("2026-10-01 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 733, leaf: "d-nulled",      at: None,                        kind: Some("edit"), is_active: 1 },
];

/// A `scratch` tree and a dated one, with no better kind to choose.
#[rustfmt::skip]
const A_SCRATCH_TREE_WINS_THE_LAST_RESORT: &[Tree] = &[
    Tree { id: ID_BAND + 741, leaf: "e-scratch", at: None,                        kind: Some("scratch"), is_active: 1 },
    Tree { id: ID_BAND + 742, leaf: "e-edit",    at: Some("2026-10-01 00:00:00"), kind: Some("edit"),    is_active: 1 },
];

/// No NULL anywhere, and a `kind` that *is* NULL.
#[rustfmt::skip]
const NO_NULL_SORT_KEY_AT_ALL: &[Tree] = &[
    Tree { id: ID_BAND + 751, leaf: "f-canonical", at: Some("2026-10-03 00:00:00"), kind: Some("canonical"), is_active: 1 },
    Tree { id: ID_BAND + 752, leaf: "f-edit",      at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1 },
    Tree { id: ID_BAND + 753, leaf: "f-unkinded",  at: Some("2026-10-01 00:00:00"), kind: None,              is_active: 1 },
];

const CHECKOUT_CASES: &[CheckoutCase] = &[
    CheckoutCase {
        name: "two-unowned-edit-trees",
        rows: TWO_UNOWNED_EDIT_TREES,
    },
    CheckoutCase {
        name: "the-kind-filter-decides",
        rows: THE_KIND_FILTER_DECIDES,
    },
    CheckoutCase {
        name: "two-nulls-tie-and-id-breaks-it",
        rows: TWO_NULLS_TIE_AND_ID_BREAKS_IT,
    },
    CheckoutCase {
        name: "the-newest-tree-is-gone",
        rows: THE_NEWEST_TREE_IS_GONE,
    },
    CheckoutCase {
        name: "a-scratch-tree-wins-the-last-resort",
        rows: A_SCRATCH_TREE_WINS_THE_LAST_RESORT,
    },
    CheckoutCase {
        name: "no-null-sort-key-at-all",
        rows: NO_NULL_SORT_KEY_AT_ALL,
    },
];

/// `ORDER BY checkout_at DESC, id DESC` with NULLs last. `None` sorts below
/// every `Some`, so descending puts it last.
fn active_order(rows: &[Tree]) -> Vec<Tree> {
    let mut out: Vec<Tree> = rows.iter().copied().filter(|t| t.is_active == 1).collect();
    out.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
    out
}

/// A `Tree` list as the rows `active` would have returned.
fn as_checkouts(rows: &[Tree]) -> Vec<templedb_db::Checkout> {
    rows.iter()
        .map(|t| templedb_db::Checkout {
            id: t.id,
            path: tree_path(t.leaf),
            kind: t.kind.map(str::to_string),
            session_id: None,
        })
        .collect()
}

/// The order, and the directory each purpose resolves to.
fn rendered_resolution(rows: &[templedb_db::Checkout]) -> String {
    format!("{}{}", rendered_order(rows), rendered_purposes(rows))
}

/// The sequence `active` returned, as ids.
fn rendered_order(rows: &[templedb_db::Checkout]) -> String {
    let ids: Vec<String> = rows.iter().map(|c| c.id.to_string()).collect();
    format!("order {}\n", ids.join(" "))
}

/// The directory each purpose resolves to.
fn rendered_purposes(rows: &[templedb_db::Checkout]) -> String {
    let mut out = String::new();
    for (label, purpose) in [
        ("build", templedb_db::Purpose::Build),
        ("edit", templedb_db::Purpose::Edit),
        ("scan", templedb_db::Purpose::Scan),
    ] {
        let got = templedb_db::checkout_root(
            rows,
            None,
            purpose,
            None,
            &|p: &str| extant_leaf(p),
            &|s: i64| never_live(s),
        );
        out.push_str(&format!("{label} {}\n", got.as_deref().unwrap_or("<none>")));
    }
    out
}

/// What the rule says a case resolves to.
fn checkout_expectation(case: &CheckoutCase) -> String {
    rendered_resolution(&as_checkouts(&active_order(case.rows)))
}

/// One case's rows in a fresh in-memory SQLite.
fn checkout_store(case: &CheckoutCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(CHECKOUT_SCHEMA)
        .expect("the generated schema");
    let mut batch = String::new();
    for t in case.rows {
        let at = match t.at {
            Some(v) => format!("'{v}'"),
            None => "NULL".to_string(),
        };
        let kind = match t.kind {
            Some(v) => format!("'{v}'"),
            None => "NULL".to_string(),
        };
        batch.push_str(&format!(
            "INSERT INTO checkouts (id, project_id, checkout_path, branch_name, checkout_at, \
             last_sync_at, is_active, kind, session_id) VALUES ({}, {CHECKOUT_PROJECT}, '{}', \
             'main', {at}, NULL, {}, {kind}, NULL);\n",
            t.id,
            tree_path(t.leaf),
            t.is_active
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting checkouts: {e:?}", case.name));
    store
}

#[test]
fn a_checkout_with_no_date_is_the_last_choice() {
    let got = |c: &CheckoutCase| {
        rendered_resolution(&active_checkouts(&checkout_store(c), CHECKOUT_PROJECT).unwrap())
    };
    agree(CHECKOUT_CASES, |c| c.name, got, checkout_expectation);
}
