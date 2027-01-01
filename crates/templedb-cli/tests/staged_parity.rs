//! `vcs diff --staged`, byte-diffed against the shipping `templedb` on
//! databases the live one cannot supply.
//!
//! # Why this target exists rather than two more sweep rows
//!
//! The parity sweep already diffs `vcs diff <proj> --staged` against
//! Python on the live database, and that is the right place for it.
//! What the sweep cannot do is choose its input. Step 60's subject is
//! upstream's fix to the `modified` branch — the new side resolves
//! `vcs_working_state.content_hash` and not `file_contents`' current
//! row — and whether that fix is *visible* is a property of the data:
//!
//! * 2026-10-31: three staged rows live, one of them with a staged hash
//!   genuinely different from the current one. That row is what the
//!   README's step-31 measurement was taken on, and it pinned the bug.
//! * 2026-12-04, counted for this step: **two staged rows live, one
//!   project, one owner, both `modified`, and both with a NULL
//!   `content_hash`.** A NULL staged hash falls through
//!   `staged_hash or current_hash` to exactly the hash the unfixed code
//!   used, so the fix and the regression are *both* invisible. The
//!   sharp row was committed and is gone.
//!
//! So the live database can no longer tell the fixed renderer from the
//! broken one, and the sweep rows that used to carry the argument now
//! agree for the wrong reason. This is the README's *no safe window*
//! rule arriving from the other direction: not a sampled output that
//! drifted, but a row chosen *because* it was sharp that stopped
//! existing. A harness whose evidence can evaporate is a harness that
//! reports agreement when the subject is gone.
//!
//! Three more branches have the same problem and always did. Nothing
//! live reaches them at all:
//!
//! * **more than one owner** — the blend warning needs two sessions
//!   staging in one project and branch, which has 0 live instances;
//! * **a named owner** — the one live staging session is `legacy-
//!   backfill`, id 1, ended 2026-08-20, so `--session` cannot scope to
//!   it and the `Staged by:` line it produces is the only thing live
//!   data checks;
//! * **an owner id with no session row**, which `Staged by:` must print
//!   as the bare id.
//!
//! # What is compared, and what makes it a fence
//!
//! Both sides are **binaries**, not functions: the installed `templedb`
//! from PATH and the `templedb-rs` cargo just built, each handed the
//! same generated SQLite file through `TEMPLEDB_PATH`. The comparison
//! is stdout, byte for byte, plus the exit code. That is step 44's
//! technique — `TEMPLEDB_PATH` aims the reference implementation at any
//! SQLite file — applied one layer out, at the command rather than at a
//! module, because `--session`'s refusal and the owner line are *CLI*
//! behaviour and have no function to import.
//!
//! No fence is needed and that is a claim, not an omission. The
//! README's rule is that a fence must be a function of everything the
//! answer is; here the answer is a function of one generated file and
//! nothing else — no tree is read, no clock is consulted, `--no-color`
//! removes the terminal, and the live database is never opened. Each
//! side gets its **own copy** of the generated file, for the caution
//! `tree_parity` measured: Python's connect loads cr-sqlite, which
//! writes three bookkeeping tables into whatever `TEMPLEDB_PATH` names.
//! Two copies cost a few kilobytes and make the input provably
//! unperturbed rather than argued to be.
//!
//! # `#[ignore]`d, and run by `just staged-oracle`
//!
//! It needs the installed `templedb` on PATH, which `cargo test` cannot
//! promise and `nix flake check` does not have. The recipe is reachable
//! from `just check`, which `gate_counts.rs`'s
//! `every_ignored_test_target_is_run_by_a_gate_recipe` is what enforces
//! — step 51 shipped an `#[ignore]`d assertion no recipe named and the
//! gate stayed green over it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The port's binary, as cargo just built it. Never a path into
/// `target/release`, which can be a build from before the edit.
const RS: &str = env!("CARGO_BIN_EXE_templedb-rs");

/// The generated database's schema.
///
/// The tables `vcs diff --staged` reads, with **`projects` copied from
/// the live `sqlite_master` rather than trimmed to what this command
/// needs**. That is not thoroughness for its own sake: `fuzzy_match_
/// project` selects `p.repo_url` and six more columns before the
/// command's own code runs, so a minimal `projects` makes the reference
/// implementation die with `no such column: p.repo_url` — measured, and
/// the first thing this oracle did.
///
/// No triggers, unlike `tree_parity`'s `WS_SCHEMA`, and the reason is
/// that nothing here writes: every trigger on these tables fires on
/// INSERT, UPDATE or DELETE and this command issues none. The README's
/// *triggers are the gate's one blind spot* rule is about a write whose
/// effect a trigger changes; a read cannot have one.
///
/// `active_branch_id` is set on the project **and** `is_default` on the
/// branch, so `get_active_branch` resolves through its first query and
/// its fallback alike — the two are a `JOIN` and a `WHERE is_default =
/// 1`, and a generated row that only satisfies the fallback would leave
/// the ported lookup's primary path untested.
const SCHEMA: &str = "
CREATE TABLE projects (
    id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT,
    repo_url TEXT, git_branch TEXT, git_ref TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    deployment_config TEXT,
    project_type TEXT DEFAULT 'regular'
      CHECK(project_type IN ('regular','nixos-config','service','library')),
    is_nix_project BOOLEAN DEFAULT 0 NOT NULL,
    project_category TEXT DEFAULT 'package'
      CHECK(project_category IN ('package','service','desktop-app','nixos-module','home-module')),
    flake_validated_at TEXT,
    flake_check_status TEXT CHECK(flake_check_status IN ('valid','invalid','unknown',NULL)),
    nix_build_status TEXT CHECK(nix_build_status IN ('builds','fails','untested',NULL)),
    service_type TEXT
      CHECK(service_type IN ('oneshot','simple','forking','dbus','notify',NULL)),
    active_branch_id INTEGER REFERENCES vcs_branches(id));
CREATE TABLE file_types (
    id INTEGER PRIMARY KEY, type_name TEXT NOT NULL UNIQUE,
    category TEXT NOT NULL, description TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE project_files (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    file_type_id INTEGER NOT NULL REFERENCES file_types(id),
    file_path TEXT NOT NULL, file_name TEXT NOT NULL, component_name TEXT,
    description TEXT, purpose TEXT, owner TEXT, status TEXT DEFAULT 'active',
    last_modified TEXT, last_commit_hash TEXT, documentation_url TEXT,
    inline_documentation TEXT, lines_of_code INTEGER, complexity_score REAL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')), edit_mode TEXT,
    UNIQUE(project_id, file_path));
CREATE TABLE content_blobs (
    hash_sha256 TEXT PRIMARY KEY, content_text TEXT, content_blob BLOB,
    content_type TEXT NOT NULL, encoding TEXT DEFAULT 'utf-8',
    file_size_bytes INTEGER NOT NULL, reference_count INTEGER DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    first_seen_at TEXT NOT NULL DEFAULT (datetime('now')),
    storage_location TEXT DEFAULT 'inline', external_path TEXT,
    chunk_count INTEGER DEFAULT 1, compression TEXT, remote_url TEXT,
    fetch_count INTEGER DEFAULT 0, last_fetched_at TEXT);
CREATE TABLE file_contents (
    id INTEGER PRIMARY KEY,
    file_id INTEGER NOT NULL REFERENCES project_files(id) ON DELETE CASCADE,
    content_hash TEXT NOT NULL REFERENCES content_blobs(hash_sha256) ON DELETE RESTRICT,
    file_size_bytes INTEGER NOT NULL, line_count INTEGER,
    is_current BOOLEAN DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')), version INTEGER DEFAULT 1,
    UNIQUE(file_id, is_current));
CREATE TABLE vcs_branches (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    branch_name TEXT NOT NULL, parent_branch_id INTEGER,
    is_default BOOLEAN DEFAULT 0, is_protected BOOLEAN DEFAULT 0,
    head_commit_id INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now')), created_by TEXT,
    UNIQUE(project_id, branch_name));
CREATE TABLE vcs_sessions (
    id INTEGER PRIMARY KEY, name TEXT, author TEXT NOT NULL, host TEXT,
    pid INTEGER, started_at TEXT NOT NULL DEFAULT (datetime('now')),
    ended_at TEXT, ended_reason TEXT);
CREATE TABLE vcs_commits (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, branch_id INTEGER NOT NULL,
    commit_hash TEXT NOT NULL UNIQUE, parent_commit_id INTEGER,
    merge_parent_commit_id INTEGER, author TEXT NOT NULL, author_email TEXT,
    committer TEXT, committer_email TEXT, commit_message TEXT NOT NULL,
    commit_timestamp TEXT NOT NULL DEFAULT (datetime('now')),
    files_changed INTEGER DEFAULT 0, lines_added INTEGER DEFAULT 0,
    lines_removed INTEGER DEFAULT 0, git_commit_hash TEXT, git_branch TEXT,
    session_id INTEGER, UNIQUE(project_id, commit_hash));
CREATE TABLE commit_files (
    id INTEGER PRIMARY KEY, commit_id INTEGER NOT NULL, file_id INTEGER NOT NULL);
CREATE TABLE vcs_file_states (
    id INTEGER PRIMARY KEY,
    commit_id INTEGER NOT NULL REFERENCES vcs_commits(id) ON DELETE CASCADE,
    file_id INTEGER NOT NULL, file_path TEXT,
    change_type TEXT NOT NULL
      CHECK(change_type IN ('added','modified','deleted','renamed','unmodified')),
    content_hash TEXT, old_content_hash TEXT, previous_path TEXT,
    file_size INTEGER, line_count INTEGER, UNIQUE(commit_id, file_id));
CREATE TABLE vcs_working_state (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, branch_id INTEGER NOT NULL,
    file_id INTEGER NOT NULL, content_text TEXT, content_blob BLOB,
    content_hash TEXT, state TEXT NOT NULL DEFAULT 'unmodified',
    last_modified TEXT NOT NULL DEFAULT (datetime('now')),
    staged_by_session_id INTEGER, intent_id INTEGER,
    UNIQUE(project_id, branch_id, file_id));
INSERT INTO file_types (id, type_name, category) VALUES (1, 'rust', 'code');
INSERT INTO projects (id, slug, name, active_branch_id)
    VALUES (1, 'oracle', 'oracle', 1);
INSERT INTO vcs_branches (id, project_id, branch_name, is_default)
    VALUES (1, 1, 'main', 1);
-- Four sessions, covering every shape `Staged by:` and `--session`
-- have to tell apart:
--   7   live and named      -> resolvable by id and by name, labels by name
--   8   live and NULL-named -> resolvable by id only, labels by id
--   9   live and empty-named-> the truthiness case: Python's
--                              `session_name or staged_by_session_id`
--                              falls back on '' as well as on NULL
--   11  ENDED and named     -> `--session 11` and `--session gone` must
--                              both refuse, which is the whole of
--                              `ended_at IS NULL`
-- Session 12 is deliberately ABSENT, so a staged row owned by 12 is an
-- owner with no row and `Staged by:` has only the id to print.
INSERT INTO vcs_sessions (id, name, author, started_at, ended_at) VALUES
    (7,  'alpha',  'zach', '2026-11-01 09:00:00', NULL),
    (8,  NULL,     'zach', '2026-11-02 09:00:00', NULL),
    (9,  '',       'zach', '2026-11-03 09:00:00', NULL),
    (11, 'gone',   'zach', '2026-11-04 09:00:00', '2026-11-20 00:00:00');
";

/// The three texts every case draws on, and the point of all three.
///
/// `COMMITTED` is the old side, `STAGED` is what the session staged and
/// `CURRENT` is what `file_contents.is_current` holds. All three
/// differ, and they differ **on the same line** so that a renderer
/// reading the wrong one produces a diff of the same shape with one
/// word changed — which is the failure a line-count comparison would
/// miss and a byte diff will not.
const COMMITTED: &str = "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n";
const STAGED: &str = "fn main() {\n    let x = 2;\n    println!(\"{x}\");\n}\n";
const CURRENT: &str = "fn main() {\n    let x = 3;\n    println!(\"{x}\");\n}\n";

/// One generated database and one invocation of both binaries.
struct Case {
    /// Names the scratch directory, so it must be unique across the
    /// table. `cargo test` runs these on one pid, so two cases sharing
    /// a root would delete each other's database mid-build — the race
    /// step 58 reproduced 5 times out of 5 and answered with a
    /// registry this crate cannot reach. Checked instead, by
    /// [`the_case_names_are_distinct`].
    name: &'static str,
    /// SQL appended to [`SCHEMA`].
    rows: fn() -> String,
    /// Arguments after `vcs diff`, which includes the project slug.
    args: &'static [&'static str],
    /// What this case is for, printed by the runner so a failure names
    /// the branch rather than only the bytes.
    about: &'static str,
}

/// All three blobs, once per database.
///
/// Every case starts with this rather than each helper inserting the
/// blob it needs, and the first draft did it the other way round. Two
/// failures came of that and both were worth the restructure: the
/// staged blob was never inserted at all — so `content_by_hash` missed
/// on both sides, the `modified` branch printed a header and nothing
/// else, and the two implementations *agreed* about an empty diff —
/// and the four-owner case then inserted the committed blob four times
/// and died on `content_blobs`' primary key. A fixture whose seeding is
/// a function of which rows happen to be wanted is a fixture that can
/// agree by having nothing to compare. `the_oracle_resolves_the_staged_
/// content_and_not_the_current_row` is what caught the first one, which
/// is the job that test exists for.
fn blobs() -> String {
    [COMMITTED, STAGED, CURRENT]
        .iter()
        .map(|text| {
            format!(
                "INSERT INTO content_blobs \
                 (hash_sha256, content_text, content_type, encoding, file_size_bytes) \
                 VALUES ('{}', '{}', 'text', 'utf-8', {});\n",
                templedb_db::content_hash(text),
                text,
                text.len()
            )
        })
        .collect()
}

/// One tracked file and one commit that touched it, with `COMMITTED` as
/// the committed content — the `(committed)` half every `modified` and
/// `deleted` case needs.
///
/// The commit id is the file id, which is only safe because no case
/// gives one file two commits. `last_committed_content` orders by
/// `(commit_timestamp DESC, id DESC)` and every row here shares a
/// timestamp, so a second commit per file would be resolved by this
/// port's own tie-break and compared against a planner's choice on the
/// Python side — a divergence this target is not for.
fn tracked(file_id: i64, path: &str) -> String {
    format!(
        "INSERT INTO project_files \
          (id, project_id, file_type_id, file_path, file_name, status) \
          VALUES ({file_id}, 1, 1, '{path}', '{path}', 'active');\n\
         INSERT INTO vcs_commits \
          (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp) \
          VALUES ({file_id}, 1, 1, 'H{file_id}', 'zach', 'm{file_id}', '2026-11-01 00:00:00');\n\
         INSERT INTO vcs_file_states \
          (commit_id, file_id, file_path, change_type, content_hash) \
          VALUES ({file_id}, {file_id}, '{path}', 'modified', '{}');\n",
        templedb_db::content_hash(COMMITTED),
    )
}

/// An untracked file: a `project_files` row and no commit, which is
/// what the `added` state means.
fn untracked(file_id: i64, path: &str) -> String {
    format!(
        "INSERT INTO project_files \
          (id, project_id, file_type_id, file_path, file_name, status) \
          VALUES ({file_id}, 1, 1, '{path}', '{path}', 'active');\n"
    )
}

/// The `file_contents` current row for a file, holding `text`.
fn current(file_id: i64, text: &str) -> String {
    format!(
        "INSERT INTO file_contents \
          (file_id, content_hash, file_size_bytes, line_count, is_current) \
          VALUES ({file_id}, '{}', {}, 4, 1);\n",
        templedb_db::content_hash(text),
        text.len(),
    )
}

/// A `vcs_working_state` row. `hash` is the SQL expression, so a case
/// can pass `NULL`.
fn staged(file_id: i64, state: &str, hash: &str, owner: i64) -> String {
    format!(
        "INSERT INTO vcs_working_state \
          (project_id, branch_id, file_id, content_hash, state, \
           last_modified, staged_by_session_id) \
          VALUES (1, 1, {file_id}, {hash}, '{state}', '2026-11-05 00:00:00', {owner});\n"
    )
}

/// A quoted hash, for [`staged`]'s `hash` argument.
fn q(text: &str) -> String {
    format!("'{}'", templedb_db::content_hash(text))
}

/// The case table.
///
/// Every row is a branch the live database cannot reach, or reaches
/// only by accident. The `--no-color` forms are the ones that pin
/// content; the two coloured ones exist because colour is the default
/// and ANSI is part of the bytes.
fn cases() -> Vec<Case> {
    vec![
        // --- the fix itself ------------------------------------------
        //
        // Three distinct texts and a `modified` row. The unfixed
        // renderer diffs COMMITTED against CURRENT and the fixed one
        // diffs COMMITTED against STAGED, so a single byte diff
        // separates them. This case is the reason the target exists.
        Case {
            name: "modified-staged-differs",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7)
                )
            },
            args: &["oracle", "--staged", "--no-color"],
            about: "the modified branch's new side is the STAGED hash, not the current row",
        },
        // The same shape through the context renderer, because `-s`
        // selects a different difflib function and reads the same two
        // texts. A fix applied to one renderer and not the other would
        // pass the row above.
        Case {
            name: "modified-staged-differs-sbs",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7)
                )
            },
            args: &["oracle", "--staged", "-s", "--no-color"],
            about: "and through `-s`, which is difflib's context_diff rather than unified",
        },
        // Colour on, which is the default and the shape a human sees:
        // the ANSI codes are around the +/- lines of the *staged*
        // content.
        Case {
            name: "modified-staged-differs-colour",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7)
                )
            },
            args: &["oracle", "--staged"],
            about: "with colour, the default form",
        },
        // A NULL staged hash, which is `staged_hash or current_hash`'s
        // fallback and the shape BOTH live rows have. The old code and
        // the new one agree here, and that is the point: this case is
        // what makes the one above evidence about the hash rather than
        // about the renderer in general.
        Case {
            name: "modified-staged-null",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", "NULL", 7)
                )
            },
            args: &["oracle", "--staged", "--no-color"],
            about: "a NULL staged hash falls back to the current row — both live rows' shape",
        },
        // A staged hash naming no blob, which is neither NULL nor
        // resolvable. `or` does not fire — the hash is truthy — so the
        // lookup misses and the branch prints its header and a blank
        // line and no diff at all.
        Case {
            name: "modified-staged-dangling",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(
                        1,
                        "modified",
                        "'0000000000000000000000000000000000000000000000000000000000000000'",
                        7
                    )
                )
            },
            args: &["oracle", "--staged", "--no-color"],
            about: "a staged hash naming no blob is truthy, so `or` does not reach the current row",
        },
        // --- the owner line -----------------------------------------
        //
        // Four files, four owners, one branch: a named session, a
        // NULL-named one, an empty-named one, and an id with no session
        // row. This is both the `Staged by:` fallback chain and the
        // blend warning, which needs more than one owner and has zero
        // live instances.
        Case {
            name: "four-owners",
            rows: || {
                format!(
                    "{}{}{}{}{}{}{}{}{}{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7),
                    tracked(2, "b.rs"),
                    current(2, CURRENT),
                    staged(2, "modified", &q(STAGED), 8),
                    tracked(3, "c.rs"),
                    current(3, CURRENT),
                    staged(3, "modified", &q(STAGED), 9),
                    tracked(4, "d.rs"),
                    current(4, CURRENT),
                    staged(4, "modified", &q(STAGED), 12)
                )
            },
            args: &["oracle", "--staged", "--no-color"],
            about: "`Staged by:` for a named, a NULL-named, an empty-named and an \
                    absent session, plus the four-owner blend warning",
        },
        // --- `--session` --------------------------------------------
        //
        // Scoped by id over the four-owner database: one file, the
        // scoped header echoing what was typed, and NO owner line.
        Case {
            name: "scope-by-id",
            rows: || {
                format!(
                    "{}{}{}{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7),
                    tracked(2, "b.rs"),
                    current(2, CURRENT),
                    staged(2, "modified", &q(STAGED), 8)
                )
            },
            args: &["oracle", "--staged", "--no-color", "--session", "7"],
            about: "`--session <id>` scopes to one owner, drops the owner line, \
                    and names the scope in the header",
        },
        // Scoped by name over the same rows, which has to resolve to
        // the same id and echo the NAME in the header — that is how
        // `--session <name>` tells you which row it picked.
        Case {
            name: "scope-by-name",
            rows: || {
                format!(
                    "{}{}{}{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7),
                    tracked(2, "b.rs"),
                    current(2, CURRENT),
                    staged(2, "modified", &q(STAGED), 8)
                )
            },
            args: &["oracle", "--staged", "--no-color", "--session", "alpha"],
            about: "`--session <name>` resolves to the same id and echoes the name",
        },
        // A live session that owns nothing here: the two-line empty
        // branch, on stdout, exit 0, pointing at the unscoped form.
        Case {
            name: "scope-owns-nothing",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7)
                )
            },
            args: &["oracle", "--staged", "--no-color", "--session", "8"],
            about: "a live session owning nothing: `No staged changes for session` and exit 0",
        },
        // An ENDED session, by id and by name. Both must refuse rather
        // than resolve, which is `ended_at IS NULL` on both branches,
        // and both leave stdout empty — so the comparison is of the
        // exit code and of the absence.
        Case {
            name: "refuse-ended-id",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7)
                )
            },
            args: &["oracle", "--staged", "--no-color", "--session", "11"],
            about: "an ended session is refused by id: empty stdout, exit 1",
        },
        Case {
            name: "refuse-ended-name",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7)
                )
            },
            args: &["oracle", "--staged", "--no-color", "--session", "gone"],
            about: "and by name, which is the same predicate on the other branch",
        },
        Case {
            name: "refuse-unknown-name",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7)
                )
            },
            args: &[
                "oracle",
                "--staged",
                "--no-color",
                "--session",
                "no-such-session",
            ],
            about: "a name matching nothing refuses rather than opening a session",
        },
        // An EMPTY `--session`, which Python's `if session_filter`
        // makes *absent* rather than a name that matches nothing. The
        // owner line is back and the header is unscoped.
        Case {
            name: "empty-session-is-absent",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7)
                )
            },
            args: &["oracle", "--staged", "--no-color", "--session", ""],
            about: "`--session ''` is absent, not a name: the unscoped output, exit 0",
        },
        // `--session` with no `--staged`, in the shape that makes the
        // check's *position* matter: no file is named either, so a
        // check placed after the working-set dispatch would print a
        // whole working diff and ignore the flag.
        Case {
            name: "session-without-staged",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "modified", &q(STAGED), 7)
                )
            },
            args: &["oracle", "--no-color", "--session", "7"],
            about: "`--session` without `--staged` is refused before the working-set form",
        },
        // --- the other two states ------------------------------------
        //
        // `added` already preferred the staged hash on both sides, so
        // this is a regression guard rather than a new branch: the
        // expression moved into a shared position and this is what
        // says it still reads the same column.
        Case {
            name: "added-staged",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    untracked(1, "new.rs"),
                    current(1, CURRENT),
                    staged(1, "added", &q(STAGED), 7)
                )
            },
            args: &["oracle", "--staged", "--no-color"],
            about: "`added` prefers the staged hash, as it always did",
        },
        // `deleted` reads neither hash: its old side is the last
        // committed content and it prints no new side at all. Here to
        // show the fix did not leak into a branch that has no new side.
        Case {
            name: "deleted",
            rows: || {
                format!(
                    "{}{}{}{}",
                    blobs(),
                    tracked(1, "a.rs"),
                    current(1, CURRENT),
                    staged(1, "deleted", "NULL", 7)
                )
            },
            args: &["oracle", "--staged", "--no-color"],
            about: "`deleted` reads the committed side only, and no hash preference applies",
        },
        // Nothing staged: the one-line empty branch, which is the
        // live `No staged changes` and is swept — repeated here only
        // because it is the other side of `scope-owns-nothing` and the
        // two messages must not be swapped.
        Case {
            name: "nothing-staged",
            rows: || format!("{}{}{}", blobs(), tracked(1, "a.rs"), current(1, CURRENT)),
            args: &["oracle", "--staged", "--no-color"],
            about: "nothing staged at all: `No staged changes`, which is not the scoped message",
        },
    ]
}

// ---------------------------------------------------------------------
// The harness
// ---------------------------------------------------------------------

/// The interpreter and `PYTHONPATH` the installed `templedb` launcher
/// uses, read out of the launcher itself.
///
/// Only the interpreter is used here, and only to run `sqlite3` as a
/// fixture builder — the reference *implementation* is invoked as the
/// `templedb` binary, so its own launcher picks its own interpreter.
/// Read out of the launcher anyway rather than taking `python3` from
/// PATH, for step 39's measured reason: the dev shell's `python3` is a
/// different version, and a fixture written by one SQLite build and
/// read by another is a variable this comparison does not need.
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
/// Two files rather than one, as the module doc argues: Python's
/// connect loads cr-sqlite and writes `crsql_master`, `crsql_site_id`
/// and `crsql_tracked_peers` into whatever `TEMPLEDB_PATH` names. One
/// shared file would still produce the right answer — the extension
/// touches no row this command reads — but it would make "the two sides
/// saw the same input" an argument instead of a fact.
///
/// # `arm`, which is not decoration
///
/// The root is named for the *test* as well as the case, and it got
/// that parameter by reproducing the failure it prevents. Both tests
/// below build `modified-staged-differs`; with the root keyed on the
/// case alone they shared it, and `cargo test`'s threads made one
/// `remove_dir_all` land inside the other's `executescript` — which
/// failed with `table projects already exists`, one of the two faces
/// step 57 recorded for exactly this race. So the lesson the README
/// filed under *shared scratch roots* reproduced here on the first run
/// of a new target that quoted it, which is the argument for passing
/// the arm rather than trusting the case names to be enough.
fn build(arm: &str, case: &Case) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "tdb-staged-{}-{arm}-{}",
        std::process::id(),
        case.name
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("the scratch root");
    let sql = format!("{SCHEMA}{}", (case.rows)());
    let py = root.join("py.sqlite");
    let rs = root.join("rs.sqlite");
    materialise(&py, &sql);
    materialise(&rs, &sql);
    (py, rs)
}

/// `(exit code, stdout, stderr)` from one binary over one database.
///
/// `TEMPLEDB_URL` is cleared as well as `TEMPLEDB_PATH` being set: the
/// port prefers the URL when both are present, so a developer with a
/// mirror exported would otherwise have this target silently compare
/// Python-on-the-fixture against Rust-on-Postgres.
///
/// `TEMPLEDB_SESSION_ID` and `TEMPLEDB_SESSION` are cleared too. Not
/// because this command reads them — it does not — but because
/// `templedb`'s startup does, and an ambient id naming a session absent
/// from the generated database is a difference between the two runs
/// that has nothing to do with the subject.
fn run(bin: &str, db: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    run_vcs(bin, db, "diff", args, &[])
}

fn run_vcs(
    bin: &str,
    db: &Path,
    command: &str,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Option<i32>, String, String) {
    let output = Command::new(bin)
        .arg("vcs")
        .arg(command)
        .args(args)
        .env("TEMPLEDB_PATH", db)
        .env_remove("TEMPLEDB_URL")
        .env_remove("TEMPLEDB_SESSION_ID")
        .env_remove("TEMPLEDB_SESSION")
        .env_remove("TEMPLEDB_AUTHOR")
        .envs(env.iter().copied())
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

/// Every case's stdout and exit code, byte for byte.
///
/// One test over the whole table rather than one per case, because the
/// useful failure message is "which of the eighteen branches moved" and
/// a per-case test gives that at the cost of eighteen fixture builds
/// times two interpreters. It reports every mismatch before failing, so
/// a renderer change that moves several branches is diagnosed in one
/// run.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn every_staged_form_is_byte_identical_with_pythons() {
    let cases = cases();
    let mut failures = Vec::new();
    let mut compared = 0usize;
    for case in &cases {
        let (py_db, rs_db) = build("bytes", case);
        let (py_code, py_out, py_err) = run("templedb", &py_db, case.args);
        let (rs_code, rs_out, rs_err) = run(RS, &rs_db, case.args);
        compared += 1;

        // A reference implementation that failed to start is not a
        // divergence and must not be reported as one. `no such column`
        // and `unable to open database file` both arrive this way, and
        // both mean the fixture is wrong rather than the port.
        assert!(
            !py_err.contains("no such column") && !py_err.contains("no such table"),
            "case {}: the generated schema is missing something the reference \
             implementation reads, so this is a fixture bug and not a parity \
             result:\n{py_err}",
            case.name
        );

        if py_out != rs_out || py_code != rs_code {
            failures.push(format!(
                "case {} ({})\n  args: vcs diff {}\n  exit: python {py_code:?}, port {rs_code:?}\n\
                 --- python stdout\n{py_out}--- port stdout\n{rs_out}\
                 --- python stderr\n{py_err}--- port stderr\n{rs_err}",
                case.name,
                case.about,
                case.args.join(" "),
            ));
        }
    }
    assert_eq!(compared, cases.len(), "not every case ran");
    assert!(
        failures.is_empty(),
        "{} of {} staged forms differ from the reference implementation:\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );
    eprintln!(
        "staged: {} generated databases, {} invocations, stdout and exit code identical",
        cases.len() * 2,
        cases.len()
    );
}

/// The oracle is actually asking something.
///
/// The failure this guards against is the one `sqlite3.connect`
/// invites: it **creates** a missing file, so a typo in the path gives
/// an empty database, an empty answer on both sides, and eighteen
/// agreeing comparisons of nothing. Asserted on content rather than on
/// a row count because that is what the comparison above reads — the
/// three texts are chosen to differ on one line, so `let x = 2;`
/// appearing is the staged content having been resolved and not merely
/// a diff having been printed.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn the_oracle_resolves_the_staged_content_and_not_the_current_row() {
    let case = &cases()[0];
    assert_eq!(case.name, "modified-staged-differs");
    let (py_db, _) = build("premise", case);
    let (code, out, err) = run("templedb", &py_db, case.args);
    assert_eq!(code, Some(0), "the reference implementation failed: {err}");
    assert!(
        out.contains("+    let x = 2;"),
        "the reference implementation did not resolve the STAGED content, so this \
         target is no longer measuring upstream's fix — it would agree with a port \
         reading either column. stdout was:\n{out}"
    );
    assert!(
        !out.contains("let x = 3;"),
        "the reference implementation resolved the CURRENT row, which is the bug \
         commit C5810C28B8903AC4 fixed. Either PATH has an older `templedb` or the \
         fix was reverted upstream; this target's premise is gone either way. \
         stdout was:\n{out}"
    );
    assert!(
        out.contains("Staged by: alpha"),
        "the reference implementation printed no owner line, so the `Staged by:` \
         half of this target is unmeasured. stdout was:\n{out}"
    );
}

/// One commit of nobody's and one of each of these sessions, for `vcs
/// log` to choose between. Both binaries are this process's children, so
/// its session leader and its own pid are what they look for.
fn sessions() -> String {
    let mut sql = String::new();
    // SAFETY: takes no pointer, and 0 means this process.
    let leader = unsafe { libc::getsid(0) };
    let own = std::process::id();
    let host = String::from_utf8(Command::new("uname").arg("-n").output().unwrap().stdout).unwrap();
    let host = host.trim();
    let old = "datetime('now', '-25 hours')";
    let ended = "datetime('now')";
    // id, name, author, host, pid, started, ended
    for (id, name, author, host, pid, started, ended) in [
        (20, "'mine'", "ann", host, 1, ended, "NULL"),
        (21, "'mine'", "ann", host, 1, old, "NULL"),
        (22, "'mine'", "ann", host, 1, ended, ended),
        (23, "'mine'", "bob", host, 1, ended, "NULL"),
        (24, "'mine'", "ann", "elsewhere", 1, ended, "NULL"),
        (25, "NULL", "leader", host, leader, ended, "NULL"),
        (26, "NULL", "leader", host, own as i32, ended, "NULL"),
        (27, "NULL", "parent", host, leader, old, "NULL"),
        (28, "NULL", "parent", host, own as i32, ended, "NULL"),
        (29, "'7'", "ann", host, 1, ended, "NULL"),
    ] {
        sql.push_str(&format!(
            "INSERT INTO vcs_sessions (id, name, author, host, pid, started_at, ended_at)
             VALUES ({id}, {name}, '{author}', '{host}', {pid}, {started}, {ended});\n"
        ));
    }
    for owner in std::iter::once(0).chain(7..12).chain(20..30) {
        let session = if owner == 0 {
            "NULL".to_string()
        } else {
            owner.to_string()
        };
        sql.push_str(&format!(
            "INSERT INTO vcs_commits
                 (project_id, branch_id, commit_hash, author, commit_message,
                  commit_timestamp, session_id)
             VALUES (1, 1, 'C{owner}', 'zach', 'of session {owner}',
                  '2026-12-01 00:00:{owner:02}', {session});\n"
        ));
    }
    sql
}

/// `vcs log` for every way of saying, or not saying, who is asking.
///
/// The last column is the session whose commit has to be there, so that
/// two implementations showing nobody's do not pass.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn vcs_log_finds_the_callers_session_as_python_does() {
    const ID: &str = "TEMPLEDB_SESSION_ID";
    const NAME: &str = "TEMPLEDB_SESSION";
    const AUTHOR: &str = "TEMPLEDB_AUTHOR";
    type Env = &'static [(&'static str, &'static str)];
    let envs: &[(Env, Option<i64>)] = &[
        (&[(NAME, "mine"), (AUTHOR, "ann")], Some(21)),
        (&[(NAME, " mine "), (AUTHOR, " ann ")], Some(21)),
        (&[(NAME, "mine"), (AUTHOR, "bob")], Some(23)),
        (&[(NAME, "mine"), (AUTHOR, "carol")], None),
        (&[(NAME, "nobody"), (AUTHOR, "leader")], None),
        (&[(NAME, "gone"), (AUTHOR, "zach")], None),
        // A name of digits is a name here and an id to `--session`.
        (&[(NAME, "7"), (AUTHOR, "ann")], Some(29)),
        (&[(ID, "7"), (NAME, "mine"), (AUTHOR, "ann")], Some(7)),
        (&[(ID, " "), (NAME, "mine"), (AUTHOR, "ann")], Some(21)),
        // An id that cannot be used is an error, name or no name.
        (&[(ID, "11"), (NAME, "mine"), (AUTHOR, "ann")], None),
        (&[(ID, "x"), (NAME, "mine"), (AUTHOR, "ann")], None),
        // Nothing named: the leader's session before the parent's, and
        // the parent's when the leader's is over a day old.
        (&[(AUTHOR, "leader")], Some(25)),
        (&[(NAME, ""), (AUTHOR, "leader")], Some(25)),
        (&[(AUTHOR, "parent")], Some(28)),
        (&[(AUTHOR, "nobody")], None),
        // The author is git's.
        (&[], None),
        (&[(NAME, "mine")], None),
    ];
    let views: &[&[&str]] = &[
        &["oracle", "-n", "50"],
        &["oracle", "-n", "50", "--session"],
        &["oracle", "-n", "50", "--published"],
        &["oracle", "-n", "50", "--all-sessions"],
    ];
    let case = Case {
        name: "vcs-log",
        about: "",
        args: &[],
        rows: sessions,
    };
    // Python opens a session when it finds none, and a later command
    // would find that one. So each run has a copy of its own.
    let (blank, _) = build("log", &case);
    let run_one = |i: usize| -> Option<String> {
        let ((env, owner), view) = (&envs[i / views.len()], views[i % views.len()]);
        let copy = |who: &str| {
            let path = blank.with_file_name(format!("{who}-{i}.sqlite"));
            std::fs::copy(&blank, &path).expect("a copy of the database");
            path
        };
        let (py_code, py_out, py_err) = run_vcs("templedb", &copy("py"), "log", view, env);
        let (rs_code, rs_out, rs_err) = run_vcs(RS, &copy("rs"), "log", view, env);
        assert!(
            !py_err.contains("no such") && py_code.is_some_and(|c| c < 2),
            "{env:?} {view:?}: Python did not get to answer:\n{py_err}"
        );
        if view.len() == 3 {
            let seen: Vec<i64> = py_out
                .lines()
                .filter_map(|l| l.trim().strip_prefix("of session "))
                .map(|n| n.parse().unwrap())
                .filter(|n| *n != 0)
                .collect();
            let want: Vec<i64> = owner.iter().copied().collect();
            assert_eq!(seen, want, "{env:?}: this case does not ask what it says");
        }
        ((py_code, &py_out) != (rs_code, &rs_out)).then(|| {
            format!(
                "{env:?} {view:?}\n--- python {py_code:?}\n{py_out}{py_err}\
                 --- port {rs_code:?}\n{rs_out}{rs_err}"
            )
        })
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let total = envs.len() * views.len();
    let failures: Vec<String> = std::thread::scope(|scope| {
        let worker = || {
            std::iter::from_fn(|| {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                (i < total).then(|| run_one(i))
            })
            .flatten()
            .collect::<Vec<_>>()
        };
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(worker)).collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a run failed, see above"))
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    eprintln!(
        "vcs log: {} environments in {} views, stdout and exit code identical",
        envs.len(),
        views.len()
    );
}

/// No two cases share a scratch root.
///
/// `cargo test`'s threads share a pid, so two cases named the same
/// would build into one directory and each would delete the other's
/// database mid-`executescript`. That race reproduced 5 times out of 5
/// in step 57 and showed two unrelated faces — `table projects already
/// exists` and SQLite's `disk I/O error` — neither of which names the
/// cause. The crate-internal registry step 58 added for it is
/// `pub(crate)` and out of reach here, so the premise is checked
/// directly instead.
///
/// Needs no interpreter and no database, so it runs in `cargo test`
/// rather than behind the `#[ignore]` the other two carry: a duplicate
/// name should fail in the cheap gate, not only in the one that needs
/// `templedb` on PATH.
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
    assert!(before >= 15, "the case table shrank to {before} rows");
}
