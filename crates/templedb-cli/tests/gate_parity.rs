//! `templedb commit`'s conflict gate, through **both shipping
//! binaries** rather than through the port's library.
//!
//! # Why this target exists
//!
//! Step 64 added the gate and opened a *Known gaps* entry in the same
//! breath: `tree_parity.rs`'s six `conf_check` arms compare CPython's
//! real `templedb commit` against `conf_render`, which is the port's
//! **library** assembled into `commit()`'s control flow *by the test*.
//! So every arm verifies the blocks and the order the test claims for
//! them, and no arm verifies that `main.rs`'s `commit_tree` calls them
//! in that order. For the other five refusals that is cheap to live
//! with: the sweep's `commit p d` row runs both binaries over live
//! data. For the gate it is not — live exposure is **0 rows** and
//! `vcs_working_state.state` has never held `'conflict'`, so no sweep
//! row can reach it on either side.
//!
//! The lint is not enough, and the measurement is one line apart from
//! step 64's. It measured this: with the gate deleted from
//! `commit_tree`, `cargo clippy --all-targets -- -D warnings` fails
//! with *field `allow_conflicts` is never read*. True of the deletion
//! it tried. Write the same deletion as `let _ = flags.allow_conflicts;`
//! — the field read and discarded, one token's difference — and clippy
//! is **clean**, which is sabotage 1 of the table below. What the lint
//! checks is that the field is used, a fact about the struct; what
//! nothing checked is that the gate is wired, which is the fact a
//! caller cares about. That is not hypothetical: the half-finished
//! state the gap describes is what step 64 found in the edit workspace,
//! and `-D dead-code` is what reported it.
//!
//! # The gap's own recipe does not work, and that is this step's first
//! finding
//!
//! *Known gaps* said: "a both-binaries target of `staged_parity.rs`'s
//! shape — generated SQLite, two shipping executables, byte-diff".
//! **The port's `commit` binary cannot read SQLite at all.** Measured
//! 2026-12-09 through the shipping executable:
//!
//! ```text
//! TEMPLEDB_PATH=<a generated file> templedb-rs commit oracle <dir> -m x
//!   -> exit 1, "writes are opt-in: set TEMPLEDB_RS_ALLOW_WRITES=1"
//! TEMPLEDB_RS_ALLOW_WRITES=1 TEMPLEDB_PATH=<same> templedb-rs commit …
//!   -> exit 1, "no write target: set TEMPLEDB_WRITE_URL to a Postgres URL"
//! ```
//!
//! `commit_tree` resolves `write_target()` and connects a `PgStore` to
//! it **before** the workspace path is resolved and before any row is
//! read, for the reason `writer.rs` states: the ids the scan hands to
//! the per-file writers have to come from the database the writers
//! address. So the two sides cannot share one file, and no amount of
//! `TEMPLEDB_PATH` makes them. `staged_parity.rs`'s shape is available
//! to a *read*; the write path has a different substrate on each side
//! and always will, which is the write-path design document's own
//! conclusion arriving at the CLI layer.
//!
//! What is shared instead is **one declaration**. The [`Arm`] table is
//! the fixture, and [`py_sql`] and [`pg_sql`] render it into the two
//! engines. That is weaker than one file in exactly one way and it is
//! named rather than argued around: a bug in one renderer and not the
//! other is a difference between the two inputs that this target would
//! report as a parity difference. `the_two_renderings_agree_about_the_fixture`
//! is what holds that down — it reads the fixture back out of both
//! databases through the one trait both backends implement and compares
//! the rows, so "the two sides saw the same input" is checked rather
//! than claimed. The comparing test asserts the same equality again
//! before either binary starts, so an arm whose two inputs had drifted
//! fails as a fixture bug and not as a parity result.
//!
//! # What is compared, and why stderr is the discriminator here
//!
//! stdout, byte for byte, plus the exit code — and then **stderr**,
//! which makes this the second place in this tree to compare a
//! refusal's text. `message_parity.rs` was the first and its module doc
//! said *only*; corrected there, and so is the README's Status
//! paragraph, which said the same thing.
//!
//! `conf_render`'s comment makes the stdout case for the gate's
//! position: upstream prints the change report with `print`, so a gate
//! that refused after the report would differ from a gate above it by
//! 604 bytes of CPython stdout. **At the binary level that argument is
//! gone**, and it is this port's own doing: `commit_tree` moves all six
//! of upstream's `print`s to stderr — *stdout carries the outcome,
//! stderr carries the narration* — so the port's stdout is empty on
//! every refusal whatever order the blocks are in. Measured 2026-12-09,
//! with the gate moved below `change_report` and nothing else touched:
//! stdout empty on both sides, exit 1 on both sides, no row written on
//! either side, and the whole of the difference is **four extra lines on
//! the port's stderr** — a blank one, `📊 Changes detected:`, the
//! `Modified: 1 files` tally and the `~ src/a.rs` entry.
//!
//! So the comparison has to read stderr or it reads nothing. One rule,
//! and its two normalisations are both named — `message_parity.rs`'s
//! method, which is the only defensible one here: a normalisation that
//! is not named is a hole in the comparison.
//!
//!  1. Every CPython stderr line carries `'%(levelname)-8s '` — the
//!     level padded to eight columns and a space. It is stripped, and a
//!     line that does not carry one is a failure rather than a line
//!     passed through, because the logger's framing changing silently
//!     is how this comparison would stop comparing.
//!  2. Upstream narrates and this port does not: three `logger.info`
//!     lines have no counterpart here. They are dropped **by name, per
//!     arm**, through [`Arm::drops`], and each declared drop must match
//!     exactly one CPython line. A narration line upstream renames is a
//!     failure; a fourth one it adds is a failure; an arm that stops
//!     reaching the scan is a failure. No count anywhere.
//!
//! What is left is compared as an **ordered equality**: CPython's
//! messages, less the declared drops, are the port's stderr lines. Not
//! a subset test — `tree_parity.rs`'s `conf_check_stderr` is a subset
//! test because it compares a library rendering that never had the
//! narration, and a subset test here would be blind to exactly the
//! sabotage this file exists for. The four extra report lines are a
//! superset, not a subset, and only equality sees them.
//!
//! # Five arms, and the sabotage run that sized each one
//!
//! Every arm in the table below is the **sole** catcher of at least one
//! sabotage, which is a measurement and not a design claim: seven
//! sabotages were applied one at a time on 2026-12-09, each to the
//! committed tree with nothing else touched, and this is what failed.
//!
//! | sabotage, one line each | in | arms that fail |
//! |---|---|---|
//! | 1. the gate deleted, `let _ = flags.allow_conflicts;` | `cli` | `refuses`, `refuses-twelve` |
//! | 2. the gate moved below `change_report` | `cli` | `refuses`, `refuses-twelve` |
//! | 3. `if flags.allow_conflicts` — the flag inverted | `cli` | + `allowed` |
//! | 4. `unresolved_conflicts(…, branch_id + 1)` | `cli` | `refuses`, `refuses-twelve` |
//! | 5. the `is_empty` check dropped — refuses whenever a branch resolves | `cli` | `no-conflicts` |
//! | 6. `if let Some` → `let … else`, so an unresolvable branch refuses | `cli` | `no-branch` |
//! | 7. `paths.iter().take(10)` → `take(100)` | `db` | `refuses-twelve` |
//!
//! **There is no clippy column, and its absence is the finding.** The
//! *Known gaps* entry recorded that `-D warnings` catches the gate's
//! deletion through *field `allow_conflicts` is never read* — true of
//! the deletion it tried. Sabotage 1 is that deletion with the field
//! read and discarded, one token's difference, and `cargo clippy -p
//! templedb-cli --all-targets -- -D warnings` under it is **clean**.
//! So the lint checks that the field is used, which is a fact about the
//! struct, and not that the gate is wired, which is the fact a caller
//! cares about.
//!
//! Clippy was **not** run under 2 through 7, and a column saying
//! "clean" six more times would have been a derivation dressed as six
//! observations. Each of them reads the field and binds nothing it does
//! not use, so there is nothing for the lint to say — but that is
//! reasoning, not a reading. The same line divides the library suite:
//! sabotages 1–6 are in `templedb-cli/src/main.rs`, which
//! `templedb-db`'s 690 tests do not link and cannot see; only sabotage
//! 7 was measured against them.
//!
//! Sabotage 7 is the one honest qualification, and it is recorded
//! because the first draft of this comment overclaimed it:
//! `conflict::tests::more_than_ten_conflicts_name_ten_and_count_the_rest`
//! **also** fails under it, so `refuses-twelve` is not the only check in
//! the tree that reaches `paths[:10]`. What it is the only thing to do
//! is compare that truncation against **CPython** rather than against
//! this port's own expectation of it — which is a weaker claim, and the
//! true one.
//!
//! The three accepting arms are **no-change** arms, deliberately: an
//! arm that let a real change through `--allow-conflicts` would commit,
//! and an oracle whose accepting case writes to the database it is
//! measuring is not an oracle. So their tree matches the database
//! exactly and both sides stop at `No changes to commit` with exit 0 —
//! which is still the whole of the flag's direction, because a gate
//! that refused would exit 1 and say so. [`state`] is captured before
//! and after each side runs on both engines, so "nothing was written"
//! is an assertion and not the arrangement's reputation.
//!
//! `no-branch` is the one arm that is not about the flag: upstream
//! writes `if branch:`, so a project with no branch row has **no gate**
//! rather than a refusal, and it holds conflicted rows so that the
//! difference between "no branch" and "no conflicts" is observable.
//! Sabotage 6 is what it is for, and sabotage 5 is what it is *not*
//! for: a gate that refuses whenever a branch resolves leaves this arm
//! green, because this arm has no branch to resolve. The two arms are
//! not redundant in either direction, which is why both are here.
//!
//! # `#[ignore]`d, and run by `just gate-oracle`
//!
//! It needs the installed `templedb` on PATH *and* a running Postgres,
//! which is a pair no other target in this tree needs, and it is the
//! reason this recipe is in `check-all` and not in `check`. That is a
//! real cost and it is the second thing the gap was wrong about: `check`
//! cannot run this, because the port's half of it is a write-path
//! command and `check` is the no-Postgres gate. Stated here rather than
//! left for a reader to infer from a recipe list — and the hermetic
//! half of this file ([`the_arm_names_are_distinct`]) runs in plain
//! `cargo test` for `staged_parity.rs`'s reason: a case table whose
//! rows have started colliding should fail in the gate that needs
//! nothing.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use templedb_db::{content_hash, PgStore, PgWriter, SqliteStore, Store};

/// The port's binary, as cargo just built it. Never a path into
/// `target/release`, which can be a build from before the edit.
const RS: &str = env!("CARGO_BIN_EXE_templedb-rs");

/// The project both sides resolve.
///
/// One slug for every arm, not one per arm, and the reason is the bytes:
/// `conflict_refusal_lines` interpolates it into
/// `templedb vcs reset <slug> --all`, so a per-arm slug would make each
/// arm compare a different string and the comparison would stop being
/// uniform across the table. Each arm drops and recreates the project,
/// so a run that died halfway leaves nothing the next one trips over.
const SLUG: &str = "gate-oracle";

/// Ids well above anything the mirror copies.
///
/// `projects.id` is not an identity column on either backend, so this
/// one has to be chosen; the rest are `GENERATED BY DEFAULT` in the
/// Postgres subset and are supplied anyway, because a fixture whose two
/// renderings disagree about `project_files.id` is a fixture whose two
/// renderings disagree about which file a working-state row names.
const PROJECT_ID: i64 = 990_001;
const BRANCH_ID: i64 = 990_001;
const FILE_TYPE_ID: i64 = 990_001;
const CHECKOUT_ID: i64 = 990_001;
/// `project_files.id` for the arm's first file; the rest follow.
const FILE_ID_BASE: i64 = 990_001;

/// Pinned so the fixture is a function of the table and nothing else.
const SEEDED_AT: &str = "2026-01-01 00:00:00";
/// Pinned, and after [`SEEDED_AT`]: the blob-age discriminator in
/// `_scan_changes` compares `content_blobs.created_at` against
/// `checkouts.checkout_at` as strings, so their order is part of the
/// fixture rather than incidental to it.
const CHECKED_OUT_AT: &str = "2026-02-01 00:00:00";

/// The message both binaries are given. Single-line, so
/// `resolve_message` accepts it on both sides — step 61's guard is a
/// different subject and must not fire here.
const MESSAGE: &str = "gate oracle message";

// --- the fixture, declared once --------------------------------------

/// One generated case: one project, one tree, one invocation per side.
struct Arm {
    /// Names the scratch root, so it must be unique across the table.
    /// `cargo test` runs the arms of one test on one pid, and two arms
    /// sharing a root would delete each other's tree mid-build — step
    /// 57's race, which `scratch.rs`'s registry answers inside
    /// `templedb-db` and cannot answer from here. Checked instead, by
    /// [`the_arm_names_are_distinct`].
    name: &'static str,
    /// Tracked files, in id order. The database and the tree both hold
    /// [`quiet_text`] of the path unless the path is in
    /// [`Arm::edited`].
    files: &'static [&'static str],
    /// Paths whose on-disk content is [`edited_text`] instead, so
    /// `_scan_changes` sees a modification and the change report has
    /// something to report.
    edited: &'static [&'static str],
    /// Paths given a `vcs_working_state` row with `state = 'conflict'`.
    ///
    /// Must all be in [`Arm::files`]: the gate's query joins
    /// `project_files`, and a refusal naming a path the project does
    /// not have would be a test of the fixture.
    conflicted: &'static [&'static str],
    /// `false` to give the project no `vcs_branches` row at all, which
    /// is upstream's `if branch:` arm.
    branch: bool,
    /// Flags after `commit <slug> <dir> -m <msg>`.
    extra: &'static [&'static str],
    /// The exit code **both** sides must return.
    ///
    /// Declared per arm rather than merely compared, because two sides
    /// agreeing on the wrong answer is this project's named failure
    /// mode: an arm whose refusal stopped happening would otherwise
    /// report agreement about having done nothing.
    exit: i32,
    /// A string both sides' stderr must contain, for the same reason.
    /// The arm's premise, inline, rather than a separate premise test.
    must_say: &'static str,
    /// The `logger.info` lines upstream prints on this arm and this
    /// port does not, as prefixes. Each must match exactly one CPython
    /// stderr line; see the module doc's rule 2.
    drops: &'static [&'static str],
    /// Printed by the runner so a failure names the branch.
    about: &'static str,
}

/// What the database holds for a file, and what a quiet tree holds.
fn quiet_text(path: &str) -> String {
    format!("// {path}\nfn main() {{}}\n")
}

/// What an edited tree holds instead: a modification `_scan_changes`
/// finds, differing from [`quiet_text`] on its second line so a
/// renderer reading the wrong side produces a diff of the same shape.
fn edited_text(path: &str) -> String {
    format!("// {path}\nfn main() {{ edited(); }}\n")
}

/// Upstream's three narration lines, by prefix.
///
/// Named as constants so an arm's [`Arm::drops`] is a list of these
/// rather than a list of strings a reader has to match up by eye.
const SAYS_COMMITTING: &str = "Committing changes for project: ";
const SAYS_WORKSPACE: &str = "Workspace directory: ";
const SAYS_SCANNING: &str = "Scanning workspace for changes...";

/// The two upstream prints before the gate, which every arm drops.
const BEFORE_THE_GATE: &[&str] = &[SAYS_COMMITTING, SAYS_WORKSPACE];
/// Those two plus the scan's, which only an arm that reaches the scan
/// drops. An arm that stopped reaching it fails on the unmatched drop,
/// which is the point of declaring them per arm.
const REACHED_THE_SCAN: &[&str] = &[SAYS_COMMITTING, SAYS_WORKSPACE, SAYS_SCANNING];

/// Fourteen paths, for the arm that needs more than ten conflicts.
const MANY: &[&str] = &[
    "src/f00.rs",
    "src/f01.rs",
    "src/f02.rs",
    "src/f03.rs",
    "src/f04.rs",
    "src/f05.rs",
    "src/f06.rs",
    "src/f07.rs",
    "src/f08.rs",
    "src/f09.rs",
    "src/f10.rs",
    "src/f11.rs",
    "src/f12.rs",
    "src/f13.rs",
];

/// The twelve of [`MANY`] that are in conflict: more than ten, so
/// `paths[:10]` truncates and `... and 2 more` renders.
const TWELVE: &[&str] = &[
    "src/f00.rs",
    "src/f01.rs",
    "src/f02.rs",
    "src/f03.rs",
    "src/f04.rs",
    "src/f05.rs",
    "src/f06.rs",
    "src/f07.rs",
    "src/f08.rs",
    "src/f09.rs",
    "src/f10.rs",
    "src/f11.rs",
];

const TWO: &[&str] = &["src/a.rs", "src/b.rs"];

/// The arm table.
const ARMS: &[Arm] = &[
    // The wiring itself. The conflicted file is `b.rs` and the edited
    // one is `a.rs`, which is not an accident: the gate is branch-wide
    // and fires on a conflicted file that is not among this tree's
    // changes at all. A gate that only looked at the scan's own lists
    // would find nothing here.
    Arm {
        name: "refuses",
        files: TWO,
        edited: &["src/a.rs"],
        conflicted: &["src/b.rs"],
        branch: true,
        extra: &[],
        exit: 1,
        must_say: "Refusing to commit:",
        drops: BEFORE_THE_GATE,
        about: "the gate refuses, above the change report, on a file the tree did not change",
    },
    // `paths[:10]` and `... and N more`, which `conflict_refusal_lines`
    // applies and no other arm reaches. Twelve conflicts over fourteen
    // files, so the mass-deletion fraction below has a denominator and
    // the truncation has two names to swallow.
    Arm {
        name: "refuses-twelve",
        files: MANY,
        edited: &["src/f13.rs"],
        conflicted: TWELVE,
        branch: true,
        extra: &[],
        exit: 1,
        must_say: "... and 2 more",
        drops: BEFORE_THE_GATE,
        about: "twelve conflicts, so the first ten are named and two are counted",
    },
    // The flag's direction. Same conflicted row, same branch, and the
    // tree matches the database — so the gate is the only thing that
    // could refuse, and it must not.
    Arm {
        name: "allowed",
        files: TWO,
        edited: &[],
        conflicted: &["src/b.rs"],
        branch: true,
        extra: &["--allow-conflicts"],
        exit: 0,
        must_say: "No changes to commit",
        drops: REACHED_THE_SCAN,
        about: "`--allow-conflicts` bypasses the gate and the command reaches the scan",
    },
    // The gate's query runs on this arm and finds nothing. Without it a
    // gate that refused whenever it could resolve a branch would be
    // green on every other arm in this table.
    Arm {
        name: "no-conflicts",
        files: TWO,
        edited: &[],
        conflicted: &[],
        branch: true,
        extra: &[],
        exit: 0,
        must_say: "No changes to commit",
        drops: REACHED_THE_SCAN,
        about: "a resolvable branch with no conflicted row is not a refusal",
    },
    // `if branch:` — no branch means no gate, not a refusal, and the
    // conflicted row is here to make that a measurement.
    Arm {
        name: "no-branch",
        files: TWO,
        edited: &[],
        conflicted: &["src/b.rs"],
        branch: false,
        extra: &[],
        exit: 0,
        must_say: "No changes to commit",
        drops: REACHED_THE_SCAN,
        about: "no branch row means no working set to be in conflict, so no gate",
    },
];

// --- the SQLite side -------------------------------------------------

/// The generated database CPython reads, as a `CREATE TABLE` per table
/// upstream's commit path touches.
///
/// Walked by `schema_subset.rs`, which is a **fifth** guard the *Known
/// gaps* entry did not name and the most useful of the five: every
/// column here is checked against the live SQLite file's, so a column
/// invented by this file fails `just schema-check` rather than failing
/// as a CPython `OperationalError` that `conf_check`-style comparison
/// would blame on the port.
///
/// It is a second copy of `tree_parity.rs`'s `CONF_SCHEMA` and it has
/// to be: that one is a test-local `const` in `templedb-db`'s `tests/`
/// and the `#[path]` trick does not cross a crate boundary. The
/// duplication is bounded by the walk above — two hand-written schemas
/// checked column-for-column against one live file cannot drift apart
/// without one of them failing.
///
/// `is_protected` on `vcs_branches` and `active_branch_id` on
/// `projects` are read here and written nowhere: upstream's
/// `get_active_branch` selects both, and step 63 recorded what their
/// absence does — CPython dies with `no such column`, exits 1, prints
/// nothing, and the oracle blames the port's correct output. The same
/// reason `vcs_working_state` carries every column rather than the ones
/// the gate reads.
///
/// **`vcs_branches.created_at` is the same cascade, found here, and it
/// is why this schema is not simply `CONF_SCHEMA` with a different
/// name.** `get_current_branch` calls `get_active_branch` first, whose
/// two queries select neither it nor anything else this schema lacked;
/// only when *both* of those return nothing does it fall through to
/// `get_default_branch` → `get_branches`, which selects
/// `vb.created_at`. So the column is unreachable from every arm that
/// has a branch row and mandatory for the one that does not — which
/// makes `tree_parity.rs`'s `CONF_SCHEMA` unable to express a project
/// with no branch at all, and is the measured reason step 64's six arms
/// could not hold a `no-branch` case. Live, column 7 of 9, `TEXT NOT
/// NULL DEFAULT (datetime('now'))`; supplied explicitly by [`py_sql`]
/// rather than defaulted, so the fixture is not a function of the
/// clock. The Postgres subset carries no such column and needs none —
/// this port has no `get_branches`.
const PY_SCHEMA: &str = "
CREATE TABLE projects (
    id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT,
    project_type TEXT, project_category TEXT, repo_url TEXT,
    active_branch_id INTEGER, created_at TEXT, updated_at TEXT);
CREATE TABLE file_types (
    id INTEGER PRIMARY KEY, type_name TEXT, category TEXT, description TEXT);
CREATE TABLE project_files (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, file_path TEXT NOT NULL,
    file_name TEXT, file_type_id INTEGER, lines_of_code INTEGER, edit_mode TEXT,
    status TEXT DEFAULT 'active', UNIQUE(project_id, file_path));
CREATE TABLE content_blobs (
    hash_sha256 TEXT PRIMARY KEY, content_text TEXT, content_blob BLOB,
    content_type TEXT NOT NULL, encoding TEXT, file_size_bytes INTEGER NOT NULL,
    storage_location TEXT, external_path TEXT, compression TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE file_contents (
    id INTEGER PRIMARY KEY, file_id INTEGER NOT NULL, content_hash TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL, line_count INTEGER, is_current BOOLEAN DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')), version INTEGER DEFAULT 1,
    UNIQUE(file_id, is_current));
CREATE TABLE vcs_branches (
    id INTEGER PRIMARY KEY, project_id INTEGER, branch_name TEXT,
    is_default INTEGER DEFAULT 0, head_commit_id INTEGER,
    is_protected INTEGER DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE vcs_sessions (
    id INTEGER PRIMARY KEY, name TEXT, started_at TEXT, ended_at TEXT);
CREATE TABLE vcs_working_state (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, branch_id INTEGER NOT NULL,
    file_id INTEGER NOT NULL, content_text TEXT, content_blob BLOB,
    content_hash TEXT, state TEXT NOT NULL DEFAULT 'unmodified',
    last_modified TEXT NOT NULL DEFAULT (datetime('now')),
    staged_by_session_id INTEGER, intent_id INTEGER,
    UNIQUE(project_id, branch_id, file_id));
CREATE TABLE checkouts (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, checkout_path TEXT NOT NULL,
    branch_name TEXT DEFAULT 'main', checkout_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_sync_at TEXT, is_active BOOLEAN DEFAULT 1,
    kind TEXT NOT NULL DEFAULT 'scratch', session_id INTEGER,
    UNIQUE(project_id, checkout_path));
CREATE TABLE checkout_snapshots (
    id INTEGER PRIMARY KEY, checkout_id INTEGER NOT NULL, file_id INTEGER NOT NULL,
    content_hash TEXT NOT NULL, version INTEGER NOT NULL,
    checked_out_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(checkout_id, file_id));
CREATE TABLE vcs_commits (
    id INTEGER PRIMARY KEY, project_id INTEGER, branch_id INTEGER, commit_hash TEXT,
    author TEXT, commit_message TEXT, commit_timestamp TEXT, session_id INTEGER);
CREATE TABLE vcs_file_states (
    id INTEGER PRIMARY KEY, commit_id INTEGER, file_id INTEGER, file_path TEXT,
    change_type TEXT, content_hash TEXT, old_content_hash TEXT,
    file_size INTEGER, line_count INTEGER, UNIQUE(commit_id, file_id));
CREATE TABLE edit_intents (
    id INTEGER PRIMARY KEY, session_id INTEGER, project_id INTEGER NOT NULL,
    file_path TEXT NOT NULL, base_revision TEXT NOT NULL DEFAULT 'current',
    new_content_hash TEXT NOT NULL, patch_summary TEXT, author TEXT, description TEXT,
    status TEXT NOT NULL DEFAULT 'proposed',
    created_at TEXT NOT NULL DEFAULT (datetime('now')), applied_at TEXT,
    cancelled_at TEXT, applied_commit_id INTEGER);
CREATE VIEW commit_files AS
SELECT v.id AS id, v.commit_id AS commit_id, v.file_id AS file_id,
       v.change_type AS change_type, v.old_content_hash AS old_content_hash,
       CASE WHEN v.change_type = 'deleted' THEN NULL
            ELSE v.content_hash END AS new_content_hash,
       CASE WHEN v.change_type = 'deleted' THEN v.file_path
            ELSE NULL END AS old_file_path,
       CASE WHEN v.change_type = 'deleted' THEN NULL
            ELSE v.file_path END AS new_file_path,
       0 AS lines_added, 0 AS lines_removed, c.commit_timestamp AS created_at
  FROM vcs_file_states v JOIN vcs_commits c ON c.id = v.commit_id;
";

/// A SQL string literal: the one escape either renderer needs.
fn lit(s: &str) -> String {
    s.replace('\'', "''")
}

/// The arm's rows, as SQLite `INSERT`s, with `tree` as the checkout.
fn py_sql(arm: &Arm, tree: &Path) -> String {
    let mut sql = PY_SCHEMA.to_string();
    sql.push_str(&format!(
        "INSERT INTO projects (id, slug, name) VALUES ({PROJECT_ID}, '{SLUG}', '{SLUG}');\n\
         INSERT INTO file_types (id, type_name, category) \
           VALUES ({FILE_TYPE_ID}, 'gate-oracle-rust', 'source');\n\
         INSERT INTO checkouts \
           (id, project_id, checkout_path, checkout_at, is_active, kind) \
           VALUES ({CHECKOUT_ID}, {PROJECT_ID}, '{}', '{CHECKED_OUT_AT}', 1, 'edit');\n",
        lit(&tree.display().to_string())
    ));
    if arm.branch {
        sql.push_str(&format!(
            "INSERT INTO vcs_branches \
               (id, project_id, branch_name, is_default, created_at) \
             VALUES ({BRANCH_ID}, {PROJECT_ID}, 'main', 1, '{SEEDED_AT}');\n"
        ));
    }
    for (i, path) in arm.files.iter().enumerate() {
        let id = FILE_ID_BASE + i as i64;
        let text = quiet_text(path);
        let hash = content_hash(&text);
        sql.push_str(&format!(
            "INSERT OR IGNORE INTO content_blobs \
               (hash_sha256, content_text, content_type, encoding, file_size_bytes, created_at) \
               VALUES ('{hash}', '{}', 'text', 'utf-8', {}, '{SEEDED_AT}');\n\
             INSERT INTO project_files \
               (id, project_id, file_path, file_name, file_type_id, status) \
               VALUES ({id}, {PROJECT_ID}, '{path}', '{}', {FILE_TYPE_ID}, 'active');\n\
             INSERT INTO file_contents \
               (file_id, content_hash, file_size_bytes, line_count, is_current, version) \
               VALUES ({id}, '{hash}', {}, 2, 1, 1);\n\
             INSERT INTO checkout_snapshots \
               (checkout_id, file_id, content_hash, version) \
               VALUES ({CHECKOUT_ID}, {id}, '{hash}', 1);\n\
             INSERT INTO vcs_commits \
               (id, project_id, branch_id, commit_hash, author, commit_message, \
                commit_timestamp) \
               VALUES ({id}, {PROJECT_ID}, {BRANCH_ID}, 'GATEHASH{id}', 'bob', 'c{id}', \
                '2026-02-02 03:04:05');\n\
             INSERT INTO vcs_file_states \
               (commit_id, file_id, file_path, change_type, content_hash) \
               VALUES ({id}, {id}, '{path}', 'modified', '{hash}');\n",
            lit(&text),
            text.len(),
            path.rsplit('/').next().unwrap(),
            text.len(),
        ));
    }
    sql.push_str(&conflict_rows(arm, Sql::Sqlite));
    sql
}

// --- the Postgres side -----------------------------------------------

/// Which engine [`conflict_rows`] is spelling for.
///
/// The one place the two renderings differ in anything but column
/// lists, and it is one word: the `vcs_sessions` insert is identical,
/// and `ON CONFLICT DO NOTHING` has no SQLite spelling. Kept as an enum
/// rather than two near-copies of the function, because this is the row
/// set the subject of the whole file is a function of.
#[derive(Clone, Copy)]
enum Sql {
    Sqlite,
    Postgres,
}

/// The `state = 'conflict'` rows, plus the session that owns the first.
///
/// **The first row is staged and the rest are not**, which is step 64's
/// measurement rather than decoration: upstream's query filters on
/// `state` alone, and the tidy-looking repair — `AND
/// staged_by_session_id IS NULL` — is what `get_status`'s `modified`
/// list does one function over. With every row unstaged that sabotage
/// passed `tree_parity`'s two arms.
fn conflict_rows(arm: &Arm, dialect: Sql) -> String {
    if arm.conflicted.is_empty() {
        return String::new();
    }
    let ignore = match dialect {
        Sql::Sqlite => "INSERT OR IGNORE INTO",
        Sql::Postgres => "INSERT INTO",
    };
    let suffix = match dialect {
        Sql::Sqlite => "",
        Sql::Postgres => " ON CONFLICT DO NOTHING",
    };
    let mut sql = format!(
        "{ignore} vcs_sessions (id, name, started_at, ended_at) \
         VALUES (990009, 'merger', '2026-12-01 08:00:00', NULL){suffix};\n"
    );
    for (i, path) in arm.conflicted.iter().enumerate() {
        let file_id = arm
            .files
            .iter()
            .position(|f| f == path)
            .map(|p| FILE_ID_BASE + p as i64)
            .unwrap_or_else(|| panic!("{}: `{path}` is not one of this arm's files", arm.name));
        let staged = if i == 0 { "990009" } else { "NULL" };
        sql.push_str(&format!(
            "INSERT INTO vcs_working_state \
               (project_id, branch_id, file_id, content_hash, state, last_modified, \
                staged_by_session_id) \
               VALUES ({PROJECT_ID}, {BRANCH_ID}, {file_id}, 'h-conflict', 'conflict', \
                '2026-12-01 00:00:00', {staged});\n"
        ));
    }
    sql
}

/// Delete everything an arm creates, in FK order.
///
/// `DELETE FROM projects` cascades `project_files`, `file_contents`,
/// `vcs_branches`, `checkouts`, `vcs_commits`, `vcs_file_states` and
/// `vcs_working_state`. `checkout_snapshots` has **no** foreign key in
/// the subset — `checkouts.id` is not referenced — so it is deleted by
/// hand, and so are the two rows scoped to nothing: the session and the
/// file type. A leaked `file_types` row is write_parity's named hazard,
/// and a leaked `vcs_sessions` row would make the next run's `ON
/// CONFLICT DO NOTHING` silently keep an older one.
/// Scoped by **name** rather than by id wherever a name exists, so the
/// statements need no `format!` and the ids above stay declared in one
/// place. `checkout_snapshots` is the exception and reaches its rows
/// through two subqueries rather than through [`CHECKOUT_ID`], for the
/// same reason: a teardown that spelled an id a second time would be a
/// second declaration of it.
const PG_TEARDOWN: &str = "
DELETE FROM checkout_snapshots WHERE checkout_id IN
  (SELECT id FROM checkouts WHERE project_id IN
    (SELECT id FROM projects WHERE slug = 'gate-oracle'));
DELETE FROM projects WHERE slug = 'gate-oracle';
DELETE FROM vcs_sessions WHERE name = 'merger';
DELETE FROM file_types WHERE type_name = 'gate-oracle-rust';
";

/// The arm's rows, as Postgres `INSERT`s, with `tree` as the checkout.
///
/// Column-for-column the same facts as [`py_sql`] and a different
/// column *list*, because the Postgres subset is a subset: no
/// `encoding`, no `storage_location`, no `created_at` on
/// `file_contents`, a NOT NULL `created_at` on `file_types` and no
/// `is_protected` on `vcs_branches`. The schema is not declared here —
/// `schema/postgres/001_read_subset.sql` already owns it and
/// `just pg-scratch-schema` applies it — which is the one asymmetry
/// between the two sides that is an advantage: only one of the two
/// renderings can invent a column.
fn pg_sql(arm: &Arm, tree: &Path) -> String {
    let mut sql = String::from(PG_TEARDOWN);
    sql.push_str(&format!(
        "INSERT INTO projects (id, slug, name) VALUES ({PROJECT_ID}, '{SLUG}', '{SLUG}');\n\
         INSERT INTO file_types (id, type_name, category, created_at) \
           VALUES ({FILE_TYPE_ID}, 'gate-oracle-rust', 'source', '{SEEDED_AT}') \
           ON CONFLICT DO NOTHING;\n\
         INSERT INTO checkouts \
           (id, project_id, checkout_path, checkout_at, is_active, kind) \
           VALUES ({CHECKOUT_ID}, {PROJECT_ID}, '{}', '{CHECKED_OUT_AT}', 1, 'edit');\n",
        lit(&tree.display().to_string())
    ));
    if arm.branch {
        sql.push_str(&format!(
            "INSERT INTO vcs_branches (id, project_id, branch_name, is_default) \
             VALUES ({BRANCH_ID}, {PROJECT_ID}, 'main', 1);\n"
        ));
    }
    for (i, path) in arm.files.iter().enumerate() {
        let id = FILE_ID_BASE + i as i64;
        let text = quiet_text(path);
        let hash = content_hash(&text);
        sql.push_str(&format!(
            "INSERT INTO content_blobs \
               (hash_sha256, content_text, content_type, file_size_bytes, created_at) \
               VALUES ('{hash}', '{}', 'text', {}, '{SEEDED_AT}') ON CONFLICT DO NOTHING;\n\
             INSERT INTO project_files \
               (id, project_id, file_path, file_name, file_type_id, status) \
               VALUES ({id}, {PROJECT_ID}, '{path}', '{}', {FILE_TYPE_ID}, 'active');\n\
             INSERT INTO file_contents \
               (file_id, content_hash, file_size_bytes, line_count, is_current, version, \
                updated_at) \
               VALUES ({id}, '{hash}', {}, 2, 1, 1, '{SEEDED_AT}');\n\
             INSERT INTO checkout_snapshots \
               (checkout_id, file_id, content_hash, version, checked_out_at) \
               VALUES ({CHECKOUT_ID}, {id}, '{hash}', 1, '{CHECKED_OUT_AT}');\n\
             INSERT INTO vcs_commits \
               (id, project_id, branch_id, commit_hash, author, commit_message, \
                commit_timestamp) \
               VALUES ({id}, {PROJECT_ID}, {BRANCH_ID}, 'GATEHASH{id}', 'bob', 'c{id}', \
                '2026-02-02 03:04:05');\n\
             INSERT INTO vcs_file_states \
               (commit_id, file_id, file_path, change_type, content_hash) \
               VALUES ({id}, {id}, '{path}', 'modified', '{hash}');\n",
            lit(&text),
            text.len(),
            path.rsplit('/').next().unwrap(),
            text.len(),
        ));
    }
    sql.push_str(&conflict_rows(arm, Sql::Postgres));
    sql
}

// --- the shared read, which is what makes the two inputs comparable --

/// The arm's rows as both backends report them, through the one trait
/// they share.
///
/// Also the no-write assertion, taken before and after each side runs.
/// Counts alone miss an update in place — `statediff.rs`'s whole
/// subject — so the two columns a commit would move are listed
/// outright, exactly as `tree_parity.rs`'s `conf_state` does.
///
/// Scoped to [`PROJECT_ID`] and not to the whole database, because the
/// Postgres side is the scratch database and may hold a mirror of
/// 190,000 rows this arm has nothing to do with.
fn state(store: &dyn Store) -> String {
    let mut out = String::new();
    for (table, scope) in [
        ("projects", format!("id = {PROJECT_ID}")),
        ("project_files", format!("project_id = {PROJECT_ID}")),
        ("vcs_branches", format!("project_id = {PROJECT_ID}")),
        ("vcs_commits", format!("project_id = {PROJECT_ID}")),
        ("vcs_working_state", format!("project_id = {PROJECT_ID}")),
        ("checkouts", format!("project_id = {PROJECT_ID}")),
        (
            "file_contents",
            format!(
                "file_id >= {FILE_ID_BASE} AND file_id < {}",
                FILE_ID_BASE + 1000
            ),
        ),
        ("checkout_snapshots", format!("checkout_id = {CHECKOUT_ID}")),
        (
            "vcs_file_states",
            format!(
                "file_id >= {FILE_ID_BASE} AND file_id < {}",
                FILE_ID_BASE + 1000
            ),
        ),
    ] {
        let n = store
            .query(&format!("SELECT COUNT(*) FROM {table} WHERE {scope}"), &[])
            .unwrap_or_else(|e| panic!("counting {table}: {e}"))[0]
            .get_i64(0)
            .expect("a count");
        out.push_str(&format!("{table}\t{n}\n"));
    }
    for r in store
        .query(
            &format!(
                "SELECT pf.file_path, fc.content_hash, fc.version, ws.state \
                   FROM project_files pf \
                   LEFT JOIN file_contents fc ON fc.file_id = pf.id AND fc.is_current = 1 \
                   LEFT JOIN vcs_working_state ws ON ws.file_id = pf.id \
                  WHERE pf.project_id = {PROJECT_ID} \
                  ORDER BY pf.file_path"
            ),
            &[],
        )
        .expect("the per-file rows")
    {
        out.push_str(&format!(
            "file\t{}\t{}\t{}\t{}\n",
            r.get_string(0).unwrap_or_default(),
            r.get_opt_string(1).ok().flatten().unwrap_or_default(),
            r.get_opt_i64(2).ok().flatten().unwrap_or(-1),
            r.get_opt_string(3).ok().flatten().unwrap_or_default(),
        ));
    }
    out
}

// --- building the two databases --------------------------------------

/// The reference implementation's interpreter and `PYTHONPATH`, read
/// out of the `templedb` launcher.
///
/// Not `PATH`'s `python3`: the launcher execs a pinned CPython and the
/// dev shell has a different one, and `pathlib` is not the same between
/// them. `staged_parity.rs` and `tree_parity.rs` do this for the same
/// reason; it is three functions in this tree now and each is in a
/// crate or a target the others cannot import from.
fn reference_runtime() -> (String, String) {
    let which = Command::new("sh")
        .arg("-c")
        .arg("command -v templedb")
        .output()
        .expect("sh must be available");
    assert!(
        which.status.success(),
        "the Python `templedb` must be on PATH: it is the reference implementation here"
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
            panic!("no `exec \"<interpreter>\"` line in {launcher}; the wrapper's shape changed")
        }),
        pythonpath.unwrap_or_else(|| {
            panic!("no `export PYTHONPATH=` line in {launcher}; the wrapper's shape changed")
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
        "building the generated SQLite database failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The scratch Postgres, or `None`.
///
/// Read directly rather than through `PgWriter::open`, which consults
/// the opt-in: that gate is CLI-facing and this is the fixture builder.
/// The **binary** under test gets the opt-in set, which is the whole
/// point of it being a binary.
fn scratch_url() -> Option<String> {
    match std::env::var(templedb_db::WRITE_URL_ENV) {
        Ok(v) if !v.trim().is_empty() => Some(v.trim().to_string()),
        _ => None,
    }
}

/// Two trees and two databases for one arm.
///
/// The two trees hold identical bytes and are separate files, for
/// `staged_parity.rs`'s reason one layer out: Python's connect loads
/// cr-sqlite and writes three bookkeeping tables into whatever
/// `TEMPLEDB_PATH` names, and more to the point here, the two sides
/// read the tree through two different implementations of `realpath`.
/// Separate roots make "neither side perturbed the other's input" a
/// fact rather than an argument — and they make the `checkouts` row on
/// each side name the tree that side actually walks, which is what the
/// blob-age discriminator compares.
struct Built {
    py_db: PathBuf,
    py_tree: PathBuf,
    rs_tree: PathBuf,
    root: PathBuf,
}

fn build(arm: &Arm) -> Built {
    let root = std::env::temp_dir().join(format!("tdb-gate-{}-{}", std::process::id(), arm.name));
    let _ = std::fs::remove_dir_all(&root);
    let py_tree = root.join("py");
    let rs_tree = root.join("rs");
    for tree in [&py_tree, &rs_tree] {
        std::fs::create_dir_all(tree).expect("the scratch tree");
        for path in arm.files {
            let text = if arm.edited.contains(path) {
                edited_text(path)
            } else {
                quiet_text(path)
            };
            let full = tree.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(&full, text).unwrap();
        }
    }
    let py_db = root.join("py.sqlite");
    materialise(&py_db, &py_sql(arm, &py_tree));

    let url = scratch_url().expect("the scratch URL, checked by the caller");
    let mut writer = PgWriter::connect(&url).expect("connect to the scratch database");
    {
        let mut tx = writer.transaction().expect("a transaction");
        tx.batch_execute(&pg_sql(arm, &rs_tree))
            .unwrap_or_else(|e| {
                panic!("{}: building the Postgres fixture failed: {e:?}", arm.name)
            });
        tx.commit().expect("commit the fixture");
    }
    Built {
        py_db,
        py_tree,
        rs_tree,
        root,
    }
}

/// Drop the arm's project. Called whether the arm passed or not, so a
/// failure does not poison the next run.
fn teardown(url: &str) {
    let mut writer = PgWriter::connect(url).expect("connect to the scratch database");
    let mut tx = writer.transaction().expect("a transaction");
    tx.batch_execute(PG_TEARDOWN).expect("the teardown");
    tx.commit().expect("commit the teardown");
}

// --- running the two binaries ----------------------------------------

/// `(exit code, stdout, stderr)` from CPython's real `templedb commit`.
///
/// **stdin is `/dev/null`**, which is what makes this runnable at all:
/// `_prompt_resolution_strategy` tests `sys.stdin.isatty()` and
/// auto-aborts without one. No arm here reaches that prompt, and the
/// redirection stays because an arm that started reaching it would hang
/// rather than fail.
///
/// `TEMPLEDB_SESSION` and `TEMPLEDB_SESSION_ID` are **removed**: an
/// ambient id naming a session absent from the generated database is a
/// difference between the two runs that has nothing to do with the
/// subject. `USER` is pinned for the same reason — `commit()` reads it
/// for `vcs_commits.author`, which no arm here writes, and a fixture
/// that depends on the invoking account is a fixture that answers
/// differently in CI.
fn run_python(db: &Path, tree: &Path, extra: &[&str]) -> (Option<i32>, String, String) {
    let (interpreter, pythonpath) = reference_runtime();
    let launcher = PathBuf::from(&pythonpath).join("_launcher.py");
    let output = Command::new(&interpreter)
        .arg(&launcher)
        .arg("commit")
        .arg(SLUG)
        .arg(tree)
        .arg("-m")
        .arg(MESSAGE)
        .args(extra)
        .env("PYTHONPATH", &pythonpath)
        .env("TEMPLEDB_PATH", db)
        .env("USER", "gate-oracle-user")
        .env_remove("TEMPLEDB_URL")
        .env_remove("TEMPLEDB_SESSION")
        .env_remove("TEMPLEDB_SESSION_ID")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", launcher.display()));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// `(exit code, stdout, stderr)` from the port's `commit` binary.
///
/// `TEMPLEDB_RS_ALLOW_WRITES=1` and `TEMPLEDB_WRITE_URL` are what the
/// command needs to get past its own two refusals, and setting them is
/// the reason this target needs a server. `TEMPLEDB_PATH` names a file
/// inside the arm's root and `TEMPLEDB_URL` is removed: the read target
/// is not consulted on this path, and pointing it at a throwaway rather
/// than leaving it is what stops a developer's exported mirror from
/// being opened by the binary's startup.
fn run_port(url: &str, root: &Path, tree: &Path, extra: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(RS)
        .arg("commit")
        .arg(SLUG)
        .arg(tree)
        .arg("-m")
        .arg(MESSAGE)
        .args(extra)
        .env("TEMPLEDB_RS_ALLOW_WRITES", "1")
        .env("TEMPLEDB_WRITE_URL", url)
        .env("TEMPLEDB_PATH", root.join("unused.sqlite"))
        .env("USER", "gate-oracle-user")
        .env_remove("TEMPLEDB_URL")
        .env_remove("TEMPLEDB_SESSION")
        .env_remove("TEMPLEDB_SESSION_ID")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {RS}: {e}"));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Python's `logging` levels, each as `'%(levelname)-8s '` spells it.
///
/// Spelled out rather than matched loosely, for `message_parity.rs`'s
/// reason: `trim_start` would also eat the indentation that
/// `conflict_refusal_lines` puts on six of its seven lines, and that
/// indentation is part of what is being compared.
const LEVELS: &[&str] = &["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"];

/// CPython's stderr as a list of messages, prefixes stripped.
///
/// A line carrying no known level prefix is a failure and not a line
/// passed through. Upstream logs each of the refusal's seven lines
/// separately today; if that became one multi-line message the
/// continuation lines would arrive unprefixed, and this comparison
/// would quietly start comparing a different thing.
fn messages(name: &str, stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .map(|line| {
            for level in LEVELS {
                let prefix = format!("{level:<8} ");
                if let Some(rest) = line.strip_prefix(&prefix) {
                    return rest.to_string();
                }
            }
            panic!(
                "{name}: a CPython stderr line carries no `%(levelname)-8s ` prefix, so \
                 either the logger's format changed or this is a continuation line of a \
                 multi-line message — either way this comparison is no longer comparing \
                 what it says it is:\n  {line}\nwhole stderr:\n{stderr}"
            )
        })
        .collect()
}

/// [`messages`] less the arm's declared narration, each of which must
/// match exactly one line.
fn without_narration(arm: &Arm, said: &[String]) -> Vec<String> {
    let mut left: Vec<String> = Vec::new();
    let mut matched = vec![0usize; arm.drops.len()];
    for message in said {
        match arm.drops.iter().position(|drop| message.starts_with(drop)) {
            Some(i) => matched[i] += 1,
            None => left.push(message.clone()),
        }
    }
    for (i, count) in matched.iter().enumerate() {
        assert_eq!(
            *count,
            1,
            "{}: the declared narration `{}` matched {count} CPython stderr lines, not one. \
             Upstream renamed it, stopped printing it, or this arm no longer reaches the \
             point that does. CPython said:\n  {}",
            arm.name,
            arm.drops[i],
            said.join("\n  ")
        );
    }
    left
}

// --- the comparison ---------------------------------------------------

/// Every arm, through both binaries, stdout and stderr and the status.
#[test]
#[ignore = "needs the installed templedb on PATH and a Postgres (`just gate-oracle`)"]
fn the_conflict_gate_is_identical_through_both_binaries() {
    let Some(url) = scratch_url() else {
        panic!(
            "set {} to the scratch Postgres: this target runs the port's `commit` \
             BINARY, which cannot read SQLite at all — see the module doc",
            templedb_db::WRITE_URL_ENV
        );
    };

    let mut failures = Vec::new();
    let mut compared = 0usize;
    for arm in ARMS {
        let built = build(arm);
        let py_store = SqliteStore::open_ro(&built.py_db).expect("the generated SQLite database");
        let pg_store = PgStore::connect(&url).expect("the scratch database");

        let py_before = state(&py_store);
        let pg_before = state(&pg_store);
        assert_eq!(
            py_before, pg_before,
            "{}: the two renderings of the fixture disagree before either binary ran, so \
             anything below would be a difference between the INPUTS\n--- sqlite ---\n\
             {py_before}--- postgres ---\n{pg_before}",
            arm.name
        );

        let (py_code, py_out, py_err) = run_python(&built.py_db, &built.py_tree, arm.extra);
        let (rs_code, rs_out, rs_err) = run_port(&url, &built.root, &built.rs_tree, arm.extra);
        compared += 1;

        // A reference implementation that failed to start is not a
        // divergence and must not be reported as one. A generated
        // schema missing a column upstream reads raises
        // `OperationalError`, exits 1 and prints nothing — and exit 1
        // is what four of this table's arms expect, so without this the
        // oracle blames the port's correct refusal.
        assert!(
            !py_err.contains("no such column") && !py_err.contains("no such table"),
            "{}: the generated schema is missing something the reference implementation \
             reads, so this is a fixture bug and not a parity result:\n{py_err}",
            arm.name
        );

        let said = messages(arm.name, &py_err);
        let expected = without_narration(arm, &said);
        let got: Vec<String> = rs_err.lines().map(str::to_string).collect();

        let mut problems = Vec::new();
        if py_code != Some(arm.exit) {
            problems.push(format!(
                "the reference implementation exited {py_code:?}, not {} — this arm's \
                 premise is gone, so it would agree with a port that did nothing",
                arm.exit
            ));
        }
        if rs_code != Some(arm.exit) {
            problems.push(format!("the port exited {rs_code:?}, not {}", arm.exit));
        }
        if !said.iter().any(|m| m.contains(arm.must_say)) {
            problems.push(format!(
                "the reference implementation never said `{}`, so this arm is no longer \
                 measuring what it names",
                arm.must_say
            ));
        }
        if !got.iter().any(|m| m.contains(arm.must_say)) {
            problems.push(format!("the port never said `{}`", arm.must_say));
        }
        if py_out != rs_out {
            problems.push("stdout differs".to_string());
        }
        if expected != got {
            problems.push("stderr differs after the declared narration".to_string());
        }

        let py_after = state(&py_store);
        let pg_after = state(&pg_store);
        if py_after != py_before {
            problems.push("the reference implementation WROTE to its database".to_string());
        }
        if pg_after != pg_before {
            problems.push("the port WROTE to its database".to_string());
        }

        if !problems.is_empty() {
            failures.push(format!(
                "arm {} ({})\n  flags: commit {SLUG} <dir> -m … {}\n  {}\n\
                 --- cpython stdout\n{py_out}--- port stdout\n{rs_out}\
                 --- cpython stderr, prefixes stripped and narration dropped\n{}\
                 --- port stderr\n{}",
                arm.name,
                arm.about,
                arm.extra.join(" "),
                problems.join("\n  "),
                expected
                    .iter()
                    .map(|l| format!("{l}\n"))
                    .collect::<String>(),
                got.iter().map(|l| format!("{l}\n")).collect::<String>(),
            ));
        } else {
            eprintln!(
                "{}: exit {} both sides, {} stdout bytes identical, {} stderr line(s) identical",
                arm.name,
                arm.exit,
                py_out.len(),
                got.len()
            );
        }

        drop(py_store);
        teardown(&url);
        let _ = std::fs::remove_dir_all(&built.root);
    }

    assert_eq!(compared, ARMS.len(), "not every arm ran");
    assert!(
        failures.is_empty(),
        "{} of {} gate arms differ between the two binaries:\n\n{}",
        failures.len(),
        ARMS.len(),
        failures.join("\n\n")
    );
    eprintln!(
        "gate: {} arms, {} generated databases, both binaries, stdout + stderr + status identical",
        ARMS.len(),
        ARMS.len() * 2
    );
}

/// The two renderings of the fixture are the same fixture.
///
/// Separate from the comparison above because it is a different claim
/// and it fails differently: that one asserts the premise per arm and
/// stops, and this one reports **every** arm whose two inputs disagree,
/// which is the diagnosis a renderer bug actually needs. It is the
/// weakness the module doc names, held down rather than argued about —
/// a fixture rendered twice is two fixtures until something checks.
#[test]
#[ignore = "needs the installed templedb on PATH and a Postgres (`just gate-oracle`)"]
fn the_two_renderings_agree_about_the_fixture() {
    let Some(url) = scratch_url() else {
        panic!("set {} to the scratch Postgres", templedb_db::WRITE_URL_ENV);
    };
    let mut differ = Vec::new();
    for arm in ARMS {
        let built = build(arm);
        let py = state(&SqliteStore::open_ro(&built.py_db).expect("the generated database"));
        let pg = state(&PgStore::connect(&url).expect("the scratch database"));
        if py != pg {
            differ.push(format!(
                "arm {}\n--- sqlite ---\n{py}--- postgres ---\n{pg}",
                arm.name
            ));
        }
        teardown(&url);
        let _ = std::fs::remove_dir_all(&built.root);
    }
    assert!(
        differ.is_empty(),
        "{} of {} arms render into two different fixtures, so any parity result from them \
         is a statement about the renderers:\n\n{}",
        differ.len(),
        ARMS.len(),
        differ.join("\n\n")
    );
    eprintln!(
        "fixture: {} arms render identically into SQLite and Postgres",
        ARMS.len()
    );
}

/// No two arms share a scratch root, and every conflicted path is a
/// path the arm has.
///
/// `cargo test`'s threads share a pid, so two arms named the same would
/// build into one directory and each would delete the other's tree
/// mid-write. The registry step 58 added for that race is `pub(crate)`
/// in `templedb-db` and out of reach here, so the premise is checked
/// directly — `scratch_check.rs`'s `EXEMPT` entry for this file is what
/// records the exchange.
///
/// Needs neither interpreter, Postgres nor a database, so it runs in
/// plain `cargo test`: a case table whose rows have started colliding
/// should fail in the gate that needs nothing.
#[test]
fn the_arm_names_are_distinct() {
    let mut names: Vec<&str> = ARMS.iter().map(|a| a.name).collect();
    let before = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names.len(),
        before,
        "two arms share a name and so would share a scratch root: {names:?}"
    );
    for arm in ARMS {
        for path in arm.conflicted {
            assert!(
                arm.files.contains(path),
                "{}: `{path}` is in `conflicted` and not in `files`, so the gate would \
                 refuse on a path the project does not have — a test of the fixture",
                arm.name
            );
        }
        for path in arm.edited {
            assert!(
                arm.files.contains(path),
                "{}: `{path}` is in `edited` and not in `files`, so the tree would hold \
                 an untracked file rather than a modification",
                arm.name
            );
        }
        assert!(
            !arm.drops.is_empty(),
            "{}: no narration declared, so `without_narration` would compare upstream's \
             `logger.info` header against the port's silence",
            arm.name
        );
    }
    // The truncation arm is the only one whose subject is a count, and
    // the count is upstream's `[:10]` rather than this file's. Asserted
    // as the inequality that makes `... and N more` render, not as a
    // numeral: a table edited down to ten conflicts would otherwise
    // leave `refuses-twelve` green over a branch it no longer reaches.
    let truncating = ARMS
        .iter()
        .find(|a| a.name == "refuses-twelve")
        .expect("the truncation arm");
    assert!(
        truncating.conflicted.len() > 10,
        "`refuses-twelve` holds {} conflicts, which is not more than ten, so \
         `conflict_refusal_lines` names them all and `... and N more` never renders",
        truncating.conflicted.len()
    );
}
