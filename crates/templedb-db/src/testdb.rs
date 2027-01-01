//! An in-memory fixture database for the crate's tests.
//!
//! The real schema is 163 tables; this reproduces only the columns the
//! queries in this crate actually touch, plus `source_snapshots` copied
//! verbatim from the live database so the `UNION ALL` and the
//! `LEFT JOIN content_blobs` behave identically. Foreign keys and
//! `CHECK` constraints are dropped on purpose — the point is to exercise
//! our SQL, not to re-certify the schema.
//!
//! Every row here exists to pin one behaviour, and the comments say
//! which. Adding a row changes test expectations in several modules, so
//! prefer adding a new row to editing an existing one.

use crate::backend::sqlite::SqliteStore;

/// The fixture is a [`SqliteStore`] rather than a `&dyn Store` because
/// two tests need to write to it — `entities.rs` builds 150 edges on one
/// node to pin the behaviour past Python's hardcoded fan-out cap — and
/// writes are deliberately not on the [`Store`](crate::Store) trait.
/// Call sites pass `&c` and the coercion to `&dyn Store` happens there.
pub fn fixture() -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store.execute_batch(SCHEMA).expect("fixture schema");
    store.execute_batch(DATA).expect("fixture data");
    store
}

/// [`fixture`] plus the import graph `entity dead-imports` needs.
///
/// A second fixture rather than more rows in [`DATA`], because that
/// command wants nine `File` and `Symbol` entities and adding them to
/// the shared set would move the expectations of a dozen unrelated
/// tests — `entity stats` counts every row, and `entity search o`
/// matches anything containing the letter, which every `proj_a/...`
/// reference does. The module note above says to prefer adding rows
/// over editing them; this keeps that cheap by adding them somewhere
/// nothing else reads.
pub fn fixture_with_imports() -> SqliteStore {
    let store = fixture();
    store.execute_batch(IMPORT_GRAPH).expect("import fixture");
    store
}

/// [`fixture`] plus the four `File` entities
/// [`orphaned_file_entities`](crate::orphaned_file_entities) needs.
///
/// A third fixture for [`fixture_with_imports`]' reason exactly: `entity
/// stats` counts every `entities` row and `entity search` matches on
/// substrings, so four more rows in [`DATA`] would move a dozen
/// unrelated expectations. It cannot reuse the import graph either —
/// those six `File` refs are all under `proj_a` / `projxa`, which are
/// not project slugs, so every one of them is an orphan and the fixture
/// could not distinguish "counted" from "not counted" at all.
///
/// The four rows are the predicate's four arms, one each. See
/// `checkouts_gc_counts_only_file_entities_with_no_active_source_row`.
/// [`fixture`] plus the fourth project [`crate::get_status`]'s lists
/// need.
///
/// A fourth fixture for the same reason as the two above, and the
/// reason bites harder here: the rows add a *project*, and `project
/// list` prints every one of them, `project list --type` filters them,
/// `entity stats` counts rows per project and `summary`'s panes count
/// projects. Four `projects` rows in [`DATA`] would move all of those at
/// once. See [`STATUS_ROWS`] for the ten working-state rows and what
/// each is for.
pub fn fixture_with_status_rows() -> SqliteStore {
    let store = fixture();
    store.execute_batch(STATUS_ROWS).expect("status fixture");
    store
}

pub fn fixture_with_orphan_files() -> SqliteStore {
    let store = fixture();
    store.execute_batch(ORPHAN_FILES).expect("orphan fixture");
    store
}

/// [`fixture`] plus five rows tied at one check's newest `ran_at`.
///
/// A fifth fixture for the four above's reason, and here the reason is
/// sharper than "a dozen unrelated expectations": the rows this adds
/// are the thing two tests in `summary.rs` assert the *absence* of.
/// `invariants_are_ordered_newest_first_then_by_name` pins the exact
/// list `["needs_python", "no_cycles", "no_orphans"]` and
/// `observe_collects_every_pane` pins `invariants.len() == 3`, so a
/// tied pair added to [`DATA`] would fail both with the fixture as the
/// suspect rather than the query.
///
/// Five rows and not two, which is the point of the helper. SQLite
/// promises only that a bare column under a single `max()` comes from
/// *one of* the rows holding the maximum, so a two-row tie is a coin
/// flip and a test built on one would have passed about half the time
/// whatever the query said. With five distinct `issue_count`s behind
/// one `ran_at` there is exactly one right answer and four wrong ones.
///
/// `id DESC` is what picks it: the newest row is the highest id, which
/// is upstream's tie-break and — since step 74 — this port's on both
/// arms. The `check_name` is new rather than reused so that the rows
/// are invisible to every other test that reads this table.
pub fn fixture_with_tied_invariant_rows() -> SqliteStore {
    let store = fixture();
    store.execute_batch(TIED_INVARIANTS).expect("tie fixture");
    store
}

const SCHEMA: &str = r#"
CREATE TABLE projects (
    id               INTEGER PRIMARY KEY,
    slug             TEXT NOT NULL UNIQUE,
    name             TEXT,
    repo_url         TEXT,
    git_branch       TEXT,
    active_branch_id INTEGER,
    -- `project list`'s three filters. Nullable and 0/1, as the live
    -- column is: most rows are NULL rather than 0.
    is_nix_project   INTEGER,
    project_category TEXT,
    -- Not the same column as `project_category`, and the fixture rows
    -- below are chosen so that a port filtering the wrong one fails.
    project_type     TEXT
);

CREATE TABLE project_files (
    id            INTEGER PRIMARY KEY,
    project_id    INTEGER NOT NULL,
    file_path     TEXT NOT NULL,
    status        TEXT DEFAULT 'active',
    file_type_id  INTEGER,
    lines_of_code INTEGER,
    -- The two denormalised columns `templedb commit <slug> <dir>`
    -- computes for an added file. Added here 2026-11-28, because step
    -- 52 put them in the mirrored subset and `statediff` digests every
    -- carried column — a fixture missing one makes the digest's SELECT
    -- fail to prepare, which is what four red `statediff` tests were.
    -- No reader on either side; see `mirror.rs` for why these two are
    -- carried and `updated_at` is not.
    file_name      TEXT,
    component_name TEXT,
    -- migration 106. NULL on every live row, so the fixture is the only
    -- place a non-NULL value exists and therefore the only thing that
    -- can test `--edit-mode`.
    edit_mode     TEXT,
    UNIQUE(project_id, file_path)
);

-- Two of five live columns, the same two the Postgres subset carries:
-- `search files` prints `type_name` and the view's join needs `id`.
-- `category` is in the live view as `file_category`, in no reader here,
-- and so in neither of these.
--
-- No FK from `project_files.file_type_id` to here, in the fixture or in
-- the Postgres subset, and that is deliberate: the view INNER joins, so
-- a dangling `file_type_id` makes a file invisible to `search files`
-- rather than invalid. Reproducing the dangling row is how the two
-- backends are made to agree about it; rejecting it at the mirror would
-- make the copy fail on data the port does not control.
-- All five live columns since 2026-11-19, when `file retype --apply`
-- needed the three it inserts. `category` is NOT NULL live and here,
-- because that constraint is the whole reason the subset had to grow
-- before the write could land: it is what rules out an insert naming
-- `type_name` alone.
CREATE TABLE file_types (
    id          INTEGER PRIMARY KEY,
    type_name   TEXT NOT NULL UNIQUE,
    category    TEXT NOT NULL,
    description TEXT,
    created_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE content_blobs (
    hash_sha256     TEXT PRIMARY KEY,
    content_text    TEXT,
    content_blob    BLOB,
    content_type    TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL,
    -- The blob-age discriminator's input. The live column is
    -- `DEFAULT (datetime('now'))`; here every row names a value,
    -- because the whole point of the column in this fixture is that
    -- some rows predate a `checkouts.checkout_at` and some postdate
    -- it. A default of "now" would put every row on the same side.
    created_at      TEXT NOT NULL
);

CREATE TABLE file_contents (
    id              INTEGER PRIMARY KEY,
    file_id         INTEGER NOT NULL,
    content_hash    TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL,
    line_count      INTEGER,
    is_current      BOOLEAN DEFAULT 1,
    updated_at      TEXT NOT NULL,
    version         INTEGER DEFAULT 1,
    -- The live constraint, reproduced including its flaw: with
    -- `is_current` as 1/0 this permits one current row and one
    -- non-current row, so it caps a file at two revisions rather than
    -- constraining how many are current. See the Postgres DDL.
    UNIQUE(file_id, is_current)
);

CREATE TABLE vcs_branches (
    id             INTEGER PRIMARY KEY,
    project_id     INTEGER NOT NULL,
    branch_name    TEXT NOT NULL,
    is_default     BOOLEAN DEFAULT 0,
    head_commit_id INTEGER,
    UNIQUE(project_id, branch_name)
);

-- Only the columns the port reads. The live table has ten; the
-- others belong to `vcs session list`, which is not ported, and
-- including them here would make the fixture and the Postgres subset
-- describe different shapes.
--
-- `name` and `started_at` arrived with checkout-role resolution:
-- `CheckoutRepository.current_session_id` resolves TEMPLEDB_SESSION by
-- name, `ORDER BY started_at DESC LIMIT 1` — see `checkouts.rs`.
CREATE TABLE vcs_sessions (
    id         INTEGER PRIMARY KEY,
    name       TEXT,
    started_at TEXT,
    ended_at   TEXT,
    -- The fifth of ten columns, arriving 2026-12-04 with
    -- `status::all_sessions_view` — the `vcs status --all` grouping,
    -- which interpolates it into every group's header line. NOT NULL
    -- live; nullable here because the rows above predate the column and
    -- the subset contract is a subset rather than an equality. A group
    -- whose author is NULL is also the one shape `vcs status --all`
    -- renders as the literal `None`, which is why `SessionGroup.author`
    -- is an `Option` rather than a `String`.
    author     TEXT,
    -- What `session.rs` finds the caller's own session by.
    host       TEXT,
    pid        INTEGER
);

-- migration 113's `kind`. Resolution reads five of nine columns; the
-- other four are here because they are in the mirrored subset, and two
-- of those four are in the subset for a *writer* — see below.
CREATE TABLE checkouts (
    id            INTEGER PRIMARY KEY,
    project_id    INTEGER NOT NULL,
    checkout_path TEXT NOT NULL,
    -- No reader here either; `create_or_update` writes it. Added
    -- 2026-11-29 with step 55, for the same mechanical reason
    -- `last_sync_at` was added below two steps earlier.
    branch_name   TEXT,
    checkout_at   TEXT,
    -- No reader here; `update_sync_time` writes it. Added 2026-11-29
    -- with step 53, for the reason step 52's three columns were added
    -- one table over: `statediff` digests every column the mirrored
    -- subset carries, so a fixture narrower than the subset makes the
    -- digest's SELECT fail to prepare. That failure is loud and is the
    -- mechanism working.
    last_sync_at  TEXT,
    is_active     INTEGER DEFAULT 1,
    kind          TEXT,
    session_id    INTEGER
);

-- `vcs status`'s checkout header, step 70. Six of the live seven
-- columns, matching the subset's DDL.
--
-- `UNIQUE(project_id)` is carried, unlike the `CHECK`s this module drops
-- elsewhere, and the difference is which direction the constraint cuts:
-- dropping a `CHECK` lets a fixture reach a branch the live data cannot
-- supply, which is the point of dropping it, while dropping this would
-- let a fixture hold two rows for one project — a shape upstream's
-- `fetchone()` with no `ORDER BY` answers arbitrarily and the live table
-- forbids. A test over that shape would be measuring the engine.
CREATE TABLE edit_sessions (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL,
    started_at TEXT NOT NULL,
    hostname   TEXT,
    pid        INTEGER,
    reason     TEXT,
    UNIQUE(project_id)
);

-- What the database held for one file when one tree was cut, which is
-- the baseline `_detect_conflicts` compares against. `checked_out_at`
-- is selected by `get_snapshot` and read by nobody, so it was here for
-- the projection's sake alone until step 53 — `record_snapshot` writes
-- it, so it is in the mirrored subset now and this fixture was already
-- wide enough.
--
-- `UNIQUE(checkout_id, file_id)` is the live constraint and is the
-- reason `snapshot_of` needs no tie-break.
CREATE TABLE checkout_snapshots (
    id             INTEGER PRIMARY KEY,
    checkout_id    INTEGER NOT NULL,
    file_id        INTEGER NOT NULL,
    content_hash   TEXT NOT NULL,
    version        INTEGER NOT NULL,
    checked_out_at TEXT NOT NULL,
    UNIQUE(checkout_id, file_id)
);

CREATE TABLE vcs_commits (
    id               INTEGER PRIMARY KEY,
    project_id       INTEGER NOT NULL,
    branch_id        INTEGER NOT NULL,
    commit_hash      TEXT NOT NULL UNIQUE,
    author           TEXT NOT NULL,
    commit_message   TEXT NOT NULL,
    commit_timestamp TEXT NOT NULL,
    -- NULL means published; a value means the commit belongs to one
    -- staging session and only that session's view shows it.
    session_id       INTEGER
);

CREATE TABLE vcs_file_states (
    id           INTEGER PRIMARY KEY,
    commit_id    INTEGER NOT NULL,
    file_id      INTEGER NOT NULL,
    -- Migration 118's denormalised path. Nullable here as it is live,
    -- and both cases appear in the data below: the mirror carries it so
    -- a committed deletion survives the hard-delete of its
    -- `project_files` row, and nothing reads it in either
    -- implementation.
    file_path    TEXT,
    change_type  TEXT NOT NULL,
    content_hash TEXT,
    -- Migration 118's other denormalised column, added here 2026-11-28
    -- for the same reason as `project_files.file_name`: step 52 carries
    -- it in the mirrored subset, so `statediff` selects it. It is the
    -- one output of `record_file_change` that its caller's upsert does
    -- not overwrite, and unread on both sides.
    old_content_hash TEXT,
    file_size    INTEGER,
    line_count   INTEGER,
    UNIQUE(commit_id, file_id)
);

CREATE TABLE vcs_commit_parents (
    commit_id        INTEGER NOT NULL,
    parent_commit_id INTEGER NOT NULL,
    parent_order     INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (commit_id, parent_commit_id)
);

-- A session's private branch tip. All six columns, because this table
-- has no reader outside the block that writes it and so nothing to trim
-- to. Carried here so the mirror and the digest have the same shape on
-- both sides; the writer is Postgres-only, like `vcs_working_state`'s.
CREATE TABLE vcs_session_heads (
    id             INTEGER PRIMARY KEY,
    session_id     INTEGER NOT NULL,
    branch_id      INTEGER NOT NULL,
    head_commit_id INTEGER NOT NULL,
    base_commit_id INTEGER,
    updated_at     TEXT NOT NULL,
    UNIQUE(session_id, branch_id)
);

-- Twelve of twenty-eight columns, matching the Postgres subset: the
-- nine `collect_commit_metadata` can write plus the two keys and
-- `created_at`. It was three until step 50, on the grounds that only
-- `impact_level` is ever populated — which was measured over 436 live
-- rows and stopped being true at 655. See the Postgres subset for the
-- measurement and for why the width is now derived from the writer.
--
-- This fixture is the **third** hand-written schema the port keeps in
-- step with the live one by hand, after the subset DDL and
-- `tree_parity.rs`'s two generated schemas, and it is the one that
-- failed loudly: widening the subset without widening this gave
-- `no such column: intent` in four `statediff` tests, naming the
-- column. That is the good failure mode, and it is not guaranteed —
-- see *Known gaps* on generated schemas that drift.
CREATE TABLE vcs_commit_metadata (
    id               INTEGER PRIMARY KEY,
    commit_id        INTEGER NOT NULL UNIQUE,
    intent           TEXT,
    change_type      TEXT,
    scope            TEXT,
    is_breaking      INTEGER,
    impact_level     TEXT,
    ai_assisted      INTEGER,
    ai_tool          TEXT,
    confidence_level TEXT,
    tags             TEXT,
    created_at       TEXT NOT NULL
);

-- Staging. Carried so the mirror and the digest have the same shape on
-- both sides. Nothing in *this* fixture touches it: `file set`'s
-- auto-stage writes it and `vcs commit-staged` reads it, and both are
-- Postgres-only, so their tests live in `tests/write_parity.rs` behind
-- a server.
CREATE TABLE vcs_working_state (
    id                   INTEGER PRIMARY KEY,
    project_id           INTEGER NOT NULL,
    branch_id            INTEGER NOT NULL,
    file_id              INTEGER NOT NULL,
    content_hash         TEXT,
    state                TEXT NOT NULL DEFAULT 'unmodified',
    last_modified        TEXT NOT NULL,
    staged_by_session_id INTEGER,
    intent_id            INTEGER,
    UNIQUE(project_id, branch_id, file_id)
);

-- `vcs status`'s merge warning, step 69. Nine of the live
-- twenty-three columns, matching the subset's DDL exactly, and the
-- live CHECK on `status` is dropped here by this module's standing
-- rule — `MERGE_ROWS` needs a `completed` row and an `abandoned` one
-- to prove the filter excludes them, and both are inside the live
-- CHECK anyway.
CREATE TABLE vcs_merges (
    id                INTEGER PRIMARY KEY,
    project_id        INTEGER NOT NULL,
    source_branch     TEXT NOT NULL,
    target_branch     TEXT NOT NULL,
    status            TEXT NOT NULL DEFAULT 'in_progress',
    author            TEXT,
    conflict_count    INTEGER NOT NULL DEFAULT 0,
    auto_merged_count INTEGER NOT NULL DEFAULT 0,
    started_at        TEXT NOT NULL
);

-- `file set`'s provenance record, and since 2026-10-30 also what
-- `intent list` and `intent show` read. It was carried for the writer
-- alone for two weeks — "never read here" is what this comment used to
-- say — and the two columns the reads needed arrived with them.
-- Fourteen columns now, matching the Postgres subset.
--
-- `status` carries no CHECK here even though the live schema declares
-- one, which is deliberate and matches the Postgres subset: the `?`
-- marker fallback in `intent.rs` is reachable only through a store
-- that permits a fourth status, and a fixture that forbade it could
-- not test the fallback at all.
CREATE TABLE edit_intents (
    id                INTEGER PRIMARY KEY,
    session_id        INTEGER,
    project_id        INTEGER NOT NULL,
    file_path         TEXT NOT NULL,
    base_revision     TEXT NOT NULL DEFAULT 'current',
    new_content_hash  TEXT NOT NULL,
    patch_summary     TEXT,
    author            TEXT,
    description       TEXT,
    status            TEXT NOT NULL DEFAULT 'proposed',
    created_at        TEXT NOT NULL,
    applied_at        TEXT,
    cancelled_at      TEXT,
    applied_commit_id INTEGER
);

CREATE TABLE entities (
    id               INTEGER PRIMARY KEY,
    kind             TEXT NOT NULL,
    external_ref     TEXT,
    source_authority TEXT NOT NULL,
    label            TEXT,
    observed_at      TEXT NOT NULL,
    UNIQUE(kind, external_ref)
);

CREATE TABLE relations (
    id               INTEGER PRIMARY KEY,
    from_entity_id   INTEGER NOT NULL,
    to_entity_id     INTEGER NOT NULL,
    kind             TEXT NOT NULL,
    source_authority TEXT NOT NULL,
    observed_at      TEXT NOT NULL DEFAULT '2026-10-01 00:00:00',
    UNIQUE(from_entity_id, kind, to_entity_id)
);

CREATE TABLE observations_archive (
    id                     INTEGER PRIMARY KEY,
    entity_kind            TEXT NOT NULL,
    entity_ref             TEXT NOT NULL,
    label                  TEXT,
    source_authority       TEXT,
    observed_at            TEXT NOT NULL,
    entity_id              INTEGER,
    prior_label            TEXT,
    prior_source_authority TEXT
);

-- The six tables `summary` reads. Only the mirrored columns, so the
-- fixture and the Postgres subset describe the same shape and a query
-- that works here cannot quietly depend on a column the mirror drops.
CREATE TABLE ingestion_runs (
    id         INTEGER PRIMARY KEY,
    adapter    TEXT NOT NULL,
    started_at TEXT NOT NULL,
    status     TEXT NOT NULL
);

CREATE TABLE invariant_checks (
    id          INTEGER PRIMARY KEY,
    check_name  TEXT NOT NULL,
    ran_at      TEXT NOT NULL,
    status      TEXT NOT NULL,
    issue_count INTEGER NOT NULL
);

CREATE TABLE reconcile_runs (
    id           INTEGER PRIMARY KEY,
    machine_name TEXT NOT NULL,
    ran_at       TEXT NOT NULL,
    status       TEXT NOT NULL
);

CREATE TABLE fleet_machines (
    id               INTEGER PRIMARY KEY,
    machine_name     TEXT NOT NULL,
    last_deployed_at TEXT
);

CREATE TABLE handoff_notes (
    id         INTEGER PRIMARY KEY,
    to_session TEXT,
    to_topic   TEXT,
    acked_at   TEXT
);

CREATE TABLE reconciliations (
    id                INTEGER PRIMARY KEY,
    kind              TEXT NOT NULL,
    subject_ref       TEXT NOT NULL,
    status            TEXT NOT NULL,
    item_count        INTEGER NOT NULL,
    owner             TEXT,
    first_detected_at TEXT,
    last_observed_at  TEXT,
    review_after      TEXT
);

CREATE VIRTUAL TABLE file_contents_fts USING fts5(
    file_path UNINDEXED,
    content_text,
    tokenize='porter unicode61 remove_diacritics 1'
);

-- Verbatim from the live database. The two halves differ in more than
-- the revision label: the historical one LEFT JOINs content_blobs, so a
-- row can name a blob that is gone.
CREATE VIEW source_snapshots AS
    SELECT
        p.slug             AS project_slug,
        pf.file_path       AS file_path,
        'current'          AS revision,
        fc.content_hash    AS content_hash,
        cb.content_text    AS content_text,
        cb.content_blob    AS content_blob,
        cb.content_type    AS content_type,
        fc.file_size_bytes AS file_size_bytes,
        fc.line_count      AS line_count,
        fc.updated_at      AS observed_at,
        'git'              AS source_authority
    FROM file_contents fc
    JOIN project_files pf ON pf.id = fc.file_id
    JOIN projects p       ON p.id = pf.project_id
    JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
    WHERE fc.is_current = 1
      AND pf.status = 'active'

    UNION ALL

    SELECT
        p.slug               AS project_slug,
        pf.file_path         AS file_path,
        c.commit_hash        AS revision,
        vfs.content_hash     AS content_hash,
        cb.content_text      AS content_text,
        cb.content_blob      AS content_blob,
        cb.content_type      AS content_type,
        vfs.file_size        AS file_size_bytes,
        vfs.line_count       AS line_count,
        c.commit_timestamp   AS observed_at,
        'git'                AS source_authority
    FROM vcs_file_states vfs
    JOIN vcs_commits c    ON c.id = vfs.commit_id
    JOIN project_files pf ON pf.id = vfs.file_id
    JOIN projects p       ON p.id = pf.project_id
    LEFT JOIN content_blobs cb ON cb.hash_sha256 = vfs.content_hash;

-- The live view's joins and predicates exactly, projected to the five
-- of its seventeen columns `search files` names. The other twelve are
-- `project_files` columns this fixture does not carry — the subset
-- follows the readers here as everywhere else, and a verbatim copy
-- would drag ten unread columns in behind it.
--
-- Two things about it are load-bearing and both are reproduced rather
-- than tidied:
--
--   * `file_types` is INNER joined, so a file whose type is unresolved
--     is invisible here. Every one of the 2,780 live rows resolves, so
--     this fixture is the only place the branch can be observed —
--     beta's files all have a NULL `file_type_id`.
--   * There is NO `status` filter, unlike `file ls` and
--     `search content`. A deleted file is still listed. `gone.txt`
--     below is the fixture's instance.
CREATE VIEW files_with_types_view AS
    SELECT
        pf.id            AS id,
        p.slug           AS project_slug,
        pf.file_path     AS file_path,
        ft.type_name     AS type_name,
        pf.lines_of_code AS lines_of_code
    FROM project_files pf
    JOIN file_types ft ON pf.file_type_id = ft.id
    JOIN projects p    ON pf.project_id = p.id;

-- `commit_files` is already a view upstream, over `vcs_file_states`
-- joined to `vcs_commits` — and both of those have been mirrored since
-- steps 5 and 19, so `_detect_conflicts`'s join costs the subset one
-- translation and no copied rows.
--
-- The live view's joins and predicates exactly, projected to four of
-- its eleven columns — the ones the conflict query names. The seven
-- left out are `change_type`, `old_content_hash`, `old_file_path`,
-- `new_file_path`, `lines_added`, `lines_removed` and `created_at`, and
-- one of them would cost the subset a column it does not carry:
-- `old_content_hash` is not in `vcs_file_states`'s projection, because
-- nothing in either implementation selects it.
--
-- The `CASE` on `change_type` is kept and is the load-bearing part for
-- this reader. A deletion's `new_content_hash` is NULL, so the join
-- `ON cf.new_content_hash = fc.content_hash` never matches one — a
-- deletion row cannot be the commit a conflict names, however recent it
-- is.
CREATE VIEW commit_files AS
    SELECT v.id        AS id,
           v.commit_id AS commit_id,
           v.file_id   AS file_id,
           CASE WHEN v.change_type = 'deleted' THEN NULL
                ELSE v.content_hash END AS new_content_hash
      FROM vcs_file_states v
      JOIN vcs_commits c ON c.id = v.commit_id;
"#;

const DATA: &str = r#"
-- 'alpha' has a name that differs from its slug, which is the shape
-- that trips the Python fuzzy matcher. 'empty' has a NULL name, the
-- shape that makes the literal string "None" searchable there.
-- `alpha` carries the repo/branch metadata `project show` prints, and
-- pins its active branch explicitly. `beta` leaves `active_branch_id`
-- NULL so the default-branch fallback is exercised. `empty` has
-- neither, and no files at all — which is the shape that makes Python's
-- `SUM(lines_of_code)` NULL and crashes `project show` on a third of
-- the live projects.
-- One row per combination `project list`'s filters have to tell apart:
-- a Nix project with a category, a non-Nix project sharing that
-- category (so `--category` alone is not `--nix-only` by accident), and
-- a row where both columns are NULL — which is what most live rows look
-- like, and which `is_nix_project = 1` must exclude without an
-- `IS NOT NULL` dodge.
-- `project_type` is deliberately CROSSED with `project_category`
-- here: all three rows that have a category share it, and their types
-- differ — so `--category package` and `--type regular` select
-- different sets, and a filter reading the wrong column cannot
-- accidentally pass. `beta` carries the one value the two columns
-- share, `service`, which is the single input that would make the
-- confusion invisible if the fixture avoided it.
INSERT INTO projects (id, slug, name, repo_url, git_branch, active_branch_id,
                      is_nix_project, project_category, project_type) VALUES
    (1, 'alpha', 'Alpha Project', 'git@example:alpha.git', 'main', 2,
        1,    'package', 'regular'),
    (2, 'beta',  'beta',          NULL,                    NULL,   NULL,
        0,    'package', 'service'),
    (3, 'empty', NULL,            NULL,                    NULL,   NULL,
        NULL, NULL,      NULL);

-- The two ids alpha's files already point at, plus one nothing
-- references. The unreferenced row is what makes `search files`'s join
-- direction testable: it must never widen the result, and a query that
-- accidentally drove off `file_types` instead of `project_files` would
-- show up as an extra row rather than as a missing one.
--
-- `type_name` is what `search files` prints, so the two values differ in
-- length — the table renderer pads to the widest, and two equal-length
-- names would let a width bug pass.
--
-- `category` and `description` are seeded with values that are *not*
-- `file retype --apply`'s two literals, so a test asserting a row this
-- port minted cannot pass against a row the fixture seeded. One NULL
-- description, because the column is nullable live even though all 188
-- live rows fill it. `created_at` is left to its DEFAULT here: these
-- three rows stand in for migration 138's seeding, which is where the
-- live values come from too.
INSERT INTO file_types (id, type_name, category, description) VALUES
    (1, 'rust',         'backend',        'Rust source'),
    (2, 'markdown',     'documentation',  NULL),
    (3, 'unreferenced', 'infrastructure', 'Nothing points at this');

-- `file_type_id` and `lines_of_code` are read by `project show` and by
-- `search files` — the latter through `files_with_types_view`, which
-- INNER joins `file_types`, so beta's NULLs make every beta file
-- invisible there. That is the live view's behaviour and the only place
-- it can be observed: all 2,780 live rows resolve a type.
-- alpha gets two distinct types and two of its four rows carry a line
-- count, so `SUM` is non-NULL and `COUNT(DISTINCT file_type_id)` is
-- more than one. beta's are all NULL, which is the shape that makes
-- Python's `f"{None:,}"` raise.
-- `edit_mode` is NULL unless named. Three of alpha's files carry a
-- value so `--edit-mode` has something to select and something to
-- reject: `hot-reload` is a genuine opt-out, the explicit `'immutable'`
-- is the case `non-immutable` must exclude *and* that
-- `--edit-mode immutable` must match where a NULL row does not, and the
-- rest are NULL like every live row.
INSERT INTO project_files
    (id, project_id, file_path, status, file_type_id, lines_of_code, edit_mode)
VALUES
    (13, 1, 'src/hot.rs',  'active', 1, 7, 'hot-reload'),
    (14, 1, 'src/live.rs', 'active', 1, 8, 'live-symlink'),
    (15, 1, 'src/pin.rs',  'active', 1, 9, 'immutable');

INSERT INTO project_files
    (id, project_id, file_path, status, file_type_id, lines_of_code)
VALUES
    (1,  1, 'src/main.rs', 'active', 1, 30),
    -- active but with no current content row: must list at 0 lines,
    -- not disappear.
    (2,  1, 'notes.md',    'active', 2, 12),
    -- has content, but deleted: must not list and must not be readable.
    (3,  1, 'gone.txt',    'deleted', 1, NULL),
    (4,  1, 'README.md',   'active', 2, NULL),
    -- a_b.txt / axb.txt: the pair that distinguishes a literal '_'
    -- from a LIKE wildcard.
    (5,  2, 'a_b.txt',     'active', NULL, NULL),
    (6,  2, 'axb.txt',     'active', NULL, NULL),
    (7,  2, 'logo.png',    'active', NULL, NULL),
    (8,  2, 'README.md',   'active', NULL, NULL),
    -- history only, and its blob is missing.
    (9,  2, 'orphan.txt',  'active', NULL, NULL),
    -- history only, recorded as a deletion with a NULL content_hash.
    (10, 2, 'removed.txt', 'active', NULL, NULL),
    -- Its blob holds real text under a content_type that is not the
    -- literal 'text'. 14 live blobs are like this and an exact
    -- `content_type = 'text'` test calls every one of them binary,
    -- which is the bug both implementations had and Python fixed first.
    (11, 2, 'script.sh',   'active', NULL, NULL),
    -- Its blob row exists with neither content column populated: a hash
    -- that names nothing. Distinct from a missing row and from binary,
    -- and `vcs show` prints a different line for each.
    (12, 2, 'hollow.txt',  'active', NULL, NULL);

-- `created_at` straddles the `checkouts.checkout_at` values below on
-- purpose, and that is the only reason the column is in this fixture.
-- Project 1's canonical tree was cut 2026-01-01 and its retired edit
-- tree 2026-04-01; `h-main` is dated after both and every other blob
-- before them. So `src/main.rs` missing from either tree is a file
-- whose content postdates the tree — suppressed — and `README.md`
-- missing from the same tree is a deletion. Both arms of the blob-age
-- discriminator are reachable with no server and no live data, which
-- matters because 0 of the live database's 2,446 active files are
-- path-only today and the live fleet cannot reach the other arm it
-- guards.
INSERT INTO content_blobs
    (hash_sha256, content_text, content_blob, content_type, file_size_bytes,
     created_at)
VALUES
    ('h-main',     'fn main() {}' || char(10) || 'second' || char(10) || 'third' || char(10),
                   NULL, 'text', 26, '2026-06-01 00:00:00'),
    ('h-main-old', 'fn main() {}' || char(10), NULL, 'text', 13, '2026-05-01 00:00:00'),
    ('h-readme-a', 'distinctiveword shared' || char(10), NULL, 'text', 23, '2025-12-01 00:00:00'),
    ('h-readme-b', 'shared' || char(10), NULL, 'text', 7, '2025-12-02 00:00:00'),
    ('h-ab',       'ab' || char(10),  NULL, 'text', 3, '2025-12-03 00:00:00'),
    ('h-axb',      'axb' || char(10), NULL, 'text', 4, '2025-12-04 00:00:00'),
    -- binary: content_text is NULL, which must read as an error rather
    -- than an empty file.
    ('h-png',      NULL, X'89504E47', 'binary', 4, '2025-12-05 00:00:00'),
    -- Text under a content_type that is not the literal 'text'.
    -- `content_type` says what the file *is*, not which column holds
    -- it, so this must read as text. The live database has 9
    -- 'text/plain' and 5 'text/x-shellscript' rows shaped exactly like
    -- this; there is no way to reach the behaviour from a fixture that
    -- only labels its text 'text'.
    ('h-shell',    '#!/bin/sh' || char(10) || 'exit 0' || char(10),
                   NULL, 'text/x-shellscript', 17, '2025-12-06 00:00:00'),
    -- Neither column populated. Not binary and not text: the row exists
    -- and carries nothing, which is a third answer.
    ('h-hollow',   NULL, NULL, 'text', 0, '2025-12-07 00:00:00');
-- 'h-missing' is deliberately absent from content_blobs.

-- File 1 is the one file given a *prior* revision, so the
-- `vcs diff <proj> <file>` path has two rows to compare. The live
-- database cannot exercise that path at all — all 2,095 of its files
-- have exactly one row, every row is is_current = 1, and `version`
-- increments in place rather than keeping the old row — so this fixture
-- is the only thing that reaches the code. Exactly one non-current row
-- is possible here, because UNIQUE(file_id, is_current) permits one of
-- each; a third revision could not be inserted.
INSERT INTO file_contents
    (file_id, content_hash, file_size_bytes, line_count, is_current, updated_at, version)
VALUES
    (1, 'h-main-old', 13, 1,    0, '2026-10-04 00:00:00', 1);

INSERT INTO file_contents
    (file_id, content_hash, file_size_bytes, line_count, is_current, updated_at)
VALUES
    (1, 'h-main',     26, 3,    1, '2026-10-05 00:00:00'),
    (3, 'h-main',     26, 3,    1, '2026-10-05 00:00:00'),
    (4, 'h-readme-a', 23, 1,    1, '2026-10-05 00:00:00'),
    (5, 'h-ab',        3, 1,    1, '2026-10-05 00:00:00'),
    (6, 'h-axb',       4, 1,    1, '2026-10-05 00:00:00'),
    (7, 'h-png',       4, NULL, 1, '2026-10-05 00:00:00'),
    (8, 'h-readme-b',  7, 1,    1, '2026-10-05 00:00:00');

-- `version` defaults to 1, so file 1's current row has to be moved past
-- the prior revision inserted above or the two would tie and the
-- `ORDER BY version DESC` would be decided by the id tie-break instead
-- of by the thing it names.
UPDATE file_contents SET version = 2 WHERE file_id = 1 AND is_current = 1;

-- rowid = project_files.id, which is what migration 110 established and
-- what the Python query failed to use. Two projects own a 'README.md';
-- only alpha's contains 'distinctiveword'.
INSERT INTO file_contents_fts (rowid, file_path, content_text) VALUES
    (4, 'README.md', 'distinctiveword shared'),
    (8, 'README.md', 'shared');

-- Hashes are stored uppercase here on purpose: the live data is bimodal
-- (older 16-char uppercase, newer 40-char lowercase) and lookup has to
-- be case-insensitive in both directions.
-- `alpha`'s active branch is `feature` (id 2) via `active_branch_id`,
-- while `main` (id 1) is the default — so the listing's `*` and
-- `(default)` markers land on different rows and cannot be confused.
-- `beta` has no `active_branch_id`, so its active branch comes from the
-- `is_default` fallback. `main` has a head commit; `feature` does not,
-- which is the NULL `last_message` case.
INSERT INTO vcs_branches (id, project_id, branch_name, is_default, head_commit_id) VALUES
    (1, 1, 'main',    1,    14),
    (2, 1, 'feature', 0,    NULL),
    (3, 2, 'main',    1,    20);

-- Session 7 is live and owns commit C3, so the default view has
-- something to include that the published view hides. Session 8 is
-- ended: `session.rs` must refuse a pin naming it, which is the
-- behaviour Python's lookup lacked until 2026-10-07. Session 9 is live
-- and owns nothing, so "pinned but no unpublished commits" — the state
-- just after a publish — is reachable too.
--
-- The three names are for `checkouts::current_session`, which resolves
-- TEMPLEDB_SESSION by name alone. `alpha-work` is live,
-- `finished` has ended, and sessions 7-9 are deliberately left nameless
-- so that a resolver reading the wrong column finds nothing rather than
-- finding row 7 by accident.
INSERT INTO vcs_sessions (id, name, started_at, ended_at, author, host, pid) VALUES
    (7,  NULL,         '2026-10-01 09:00:00', NULL,                  NULL,  NULL,   NULL),
    (8,  NULL,         '2026-10-02 09:00:00', '2026-10-07 12:00:00', NULL,  NULL,   NULL),
    (9,  NULL,         '2026-10-03 09:00:00', NULL,                  'ann', 'here', 900),
    (10, 'alpha-work', '2026-10-04 09:00:00', NULL,                  'ann', 'here', 1000),
    (11, 'finished',   '2026-10-05 09:00:00', '2026-11-01 00:00:00', 'ann', 'here', 1100);

-- Checkout rows for alpha only. beta has none, which is the state 14 of
-- the 26 live projects are in and the one that reaches the `repo_url`
-- fallback.
--
-- Newest first after the `is_active` filter: owned (Mar), free (Feb),
-- canonical (Jan). Row 4 is the newest of all and inactive, so a
-- resolver that forgot `is_active = 1` picks it and every ordering
-- assertion fails rather than one.
INSERT INTO checkouts
    (id, project_id, checkout_path, checkout_at, is_active, kind, session_id)
VALUES
    (1, 1, '/home/t/.config/templedb/checkouts/alpha',
        '2026-01-01 00:00:00', 1, 'canonical', NULL),
    -- Owned by session 8, which has ended: adoptable.
    (2, 1, '/home/t/.config/templedb/edit-workspaces/alpha/free',
        '2026-02-01 00:00:00', 1, 'edit', 8),
    -- Owned by session 7, which is live: returned to 7 and invisible to
    -- everyone else.
    (3, 1, '/home/t/.config/templedb/edit-workspaces/alpha/owned',
        '2026-03-01 00:00:00', 1, 'edit', 7),
    (4, 1, '/home/t/.config/templedb/edit-workspaces/alpha/retired',
        '2026-04-01 00:00:00', 0, 'edit', NULL);

-- `_detect_conflicts`'s baseline. Three rows across two of the four
-- checkouts, and the pair on file 1 is the whole point of the set:
--
--   checkout 1 saw `h-main` at version 2, which is exactly what is
--     current — so the canonical tree is up to date, and a
--     modification there conflicts with nothing.
--   checkout 3 saw `h-main-old` at version 1, so the `owned` edit
--     tree is one version behind AND never saw the current content.
--     It is the only tree here either check can fire on.
--
-- File 4's row matches current, so a modification to README.md in the
-- canonical tree is a plain edit. Checkout 3 has **no** row for file 4,
-- which is the `if not snapshot: continue` case — a baseline that does
-- not exist is not a baseline that differs.
INSERT INTO checkout_snapshots
    (id, checkout_id, file_id, content_hash, version, checked_out_at)
VALUES
    (1, 1, 1, 'h-main',     2, '2026-10-05 00:00:00'),
    (2, 1, 4, 'h-readme-a', 1, '2026-10-05 00:00:00'),
    (3, 3, 1, 'h-main-old', 1, '2026-03-01 00:00:00');

INSERT INTO vcs_commits
    (id, project_id, branch_id, commit_hash, author, commit_message,
     commit_timestamp, session_id)
VALUES
    (1, 1, 1, 'ABCD1234EFFF', 'zach', 'first',  '2026-01-01 00:00:00', NULL),
    (2, 2, 3, 'CAFE0001',     'zach', 'beta 1', '2026-01-02 00:00:00', NULL),
    (3, 2, 3, 'DEAD0002',     'zach', 'beta 2', '2026-01-03 00:00:00', NULL);

-- `vcs log` fixtures. C2 and C3 share a timestamp, which is the tie
-- Python's `ORDER BY commit_timestamp DESC` alone leaves to the
-- planner; C3 is session-owned so the published view must hide it; C9
-- names a branch id that does not exist, which Python's inner join
-- drops.
INSERT INTO vcs_commits
    (id, project_id, branch_id, commit_hash, author, commit_message,
     commit_timestamp, session_id)
VALUES
    (11, 1, 1, 'C1', 'zach',  'one',         '2026-02-01 00:00:00', NULL),
    (12, 1, 1, 'C2', 'zach',  'two',         '2026-02-02 00:00:00', NULL),
    (13, 1, 2, 'C3', 'agent', 'three',       '2026-02-02 00:00:00', 7),
    (14, 1, 1, 'C4', 'zach',  'four',        '2026-02-03 00:00:00', NULL),
    (19, 1, 99, 'C9', 'zach', 'dangling',    '2026-02-04 00:00:00', NULL),
    (20, 2, 3, 'B1', 'zach',  'beta commit', '2026-02-01 00:00:00', NULL);

-- `file_path` repeats what `project_files` holds, which is the point of
-- the column: it is the only copy that survives a committed deletion,
-- because `vcs commit-staged` hard-deletes the `project_files` row. The
-- deletion row below leaves it NULL on purpose — 14 of the 7,197 live
-- rows predate the column and the mirror has to carry those too.
INSERT INTO vcs_file_states
    (commit_id, file_id, file_path, change_type, content_hash, file_size, line_count)
VALUES
    (1, 1,  'src/main.rs', 'modified', 'h-main-old', 13, 1),
    (2, 9,  'orphan.txt',  'modified', 'h-missing',  10, 2),
    (3, 10, NULL,          'deleted',  NULL,         NULL, NULL),
    -- `vcs show`'s diff fixtures. C1 and C2 both touch src/main.rs, so
    -- C2-against-its-parent is a real one-line-to-three-lines diff
    -- rather than a whole-file addition.
    (11, 1, 'src/main.rs', 'modified', 'h-main-old', 13, 1),
    (12, 1, 'src/main.rs', 'modified', 'h-main',     26, 3),
    -- A binary file in a commit: `vcs show` names it as binary rather
    -- than diffing two empty sides and calling it "No differences".
    (20, 7, 'logo.png',    'modified', 'h-png',      4,  NULL),
    -- The two blobs that distinguish "binary" from "text under an
    -- unexpected content_type" from "the row carries nothing".
    (20, 11, 'script.sh',  'modified', 'h-shell',    17, 2),
    (20, 12, 'hollow.txt', 'modified', 'h-hollow',   0,  NULL);

-- Parent edges. C1 is a root commit (absent here), C2's parent is C1,
-- C4's is C2.
--
-- C9 is given **two** parents, which the live database has no example
-- of: all 718 rows there have `parent_order = 0` because no merge has
-- ever been committed. Two things are untestable against live data
-- without it — that `ORDER BY parent_order` picks the first parent
-- rather than whichever the planner returns, and that the mirror's
-- keyset pagination over this table's composite primary key does not
-- drop the second row of a pair.
INSERT INTO vcs_commit_parents (commit_id, parent_commit_id, parent_order) VALUES
    (12, 11, 0),
    (14, 12, 0),
    (19, 12, 1),
    (19, 11, 0);

-- Two session heads, so the digest has rows and both shapes the live
-- table holds are present: row 1 has `base = head`, which is what a
-- session that committed once left behind before upstream's
-- 2026-12-14 fix, and row 2 has `base < head`, which is what a session
-- that committed twice leaves behind — 87 and 29 of the 116 live rows
-- respectively, remeasured 2026-12-14 by step 72. Neither is NULL,
-- which is still the whole live distribution; a NULL base is reachable
-- from the fixed seed arm and no row here or in the live table holds
-- one yet. See the README's *The base that was never the fork point*.
--
-- The fix narrows what row 2's shape means rather than changing it:
-- `base < head` used to imply two commits, because one commit seeded
-- `base = head`. Since 2026-12-14 a single commit on a non-empty
-- branch leaves `base < head` too, and exactly one live row is that —
-- the 29th, and the only one of the 87 single-commit sessions whose
-- base is not its own commit.
INSERT INTO vcs_session_heads
    (id, session_id, branch_id, head_commit_id, base_commit_id, updated_at) VALUES
    (1, 7, 1, 12, 12, '2026-02-02 00:00:00'),
    (2, 8, 1, 14, 12, '2026-02-03 00:00:00');

-- One metadata row per commit for two of the commits, so the digest has
-- rows and the UNIQUE(commit_id) is exercised. `low` and `medium` so
-- both ends of the bucketing are present.
-- The two shapes the live table actually holds, rather than two rows of
-- the same shape. Row 1 is what `templedb commit` writes and what 654
-- of the 655 live rows are: the three columns every INSERT names,
-- everything else NULL. Row 2 is live row 448's shape — the only one
-- that carries more — so the nine columns step 50 added are digested
-- with content in them and not only with NULLs. A widened subset whose
-- fixture left the new columns empty would compare nothing.
INSERT INTO vcs_commit_metadata
    (id, commit_id, intent, change_type, scope, is_breaking, impact_level,
     ai_assisted, ai_tool, confidence_level, tags, created_at) VALUES
    (1, 11, NULL, NULL, NULL, 0, 'low', 0, NULL, NULL, NULL,
     '2026-02-01 00:00:00'),
    (2, 12, 'why this landed', 'feature', 'api', 0, 'medium', 1,
     'claude-code', 'high', '["a", "b"]', '2026-02-02 00:00:00');

-- Staged and unstaged rows on one branch, which is the distinction
-- every reader of this table makes. Row 1 is staged by session 7; row 2
-- is `modified` with a NULL owner, which means NOT STAGED and is the
-- state `vcs session reconcile`'s default `orphan_stages` policy
-- produces; row 3 is `unmodified`, the resting state of 1,764 of the
-- 1,886 live rows.
--
-- Rows 4 and 5 arrived 2026-10-31 with `vcs diff --staged` and the
-- bare working-set form, which are the first readers that branch on
-- `state` rather than only on the staging owner. Between them the five
-- rows reach every branch of both renderers:
--
--   1  modified, STAGED    -- the diff path in both forms
--   2  modified, unstaged  -- in `--staged`'s output? no. In the bare
--                             form's? yes. The one row that separates
--                             the two commands.
--   3  unmodified          -- in neither, and the `state !=
--                             'unmodified'` filter is the only thing
--                             keeping it out of the bare form.
--   4  added, STAGED       -- the `+++ New file` path.
--   5  deleted, STAGED     -- the `-` path, and a NULL content_hash,
--                             which is what a deletion carries. In the
--                             bare form it must take the `deleted`
--                             branch BEFORE the unreadable-content
--                             check, which a NULL hash would otherwise
--                             trip.
INSERT INTO vcs_working_state
    (id, project_id, branch_id, file_id, content_hash, state,
     last_modified, staged_by_session_id, intent_id)
VALUES
    (1, 1, 1, 1, 'h-main',     'modified',   '2026-10-05 00:00:00', 7,    2),
    (2, 1, 1, 4, 'h-readme-a', 'modified',   '2026-10-05 00:00:00', NULL, NULL),
    (3, 1, 1, 2, NULL,         'unmodified', '2026-10-05 00:00:00', NULL, NULL),
    (4, 1, 1, 13, 'h-readme-b', 'added',      '2026-10-06 00:00:00', 7,    NULL),
    (5, 1, 1, 14, NULL,         'deleted',    '2026-10-06 00:00:00', 7,    NULL);

-- Five intents, shaped for `intent list` / `intent show` rather than for
-- the digest alone. What each row is for:
--
--   1  applied, with a session, a commit link, a patch summary and a
--      description — the row that exercises all four conditional lines
--      in `intent show`, and the only one that can check their order.
--   2  proposed, NULL session, and NULL in every optional column. The
--      nine-line minimum, and the row that proves a NULL `session_id`
--      prints the literal `None` the way Python's f-string does.
--   3  applied, same session as 1, tied on `created_at` with 5.
--   4  proposed, NULL session — so the default `status = 'proposed'`
--      view has two rows and an order to get wrong.
--   5  cancelled, and the only row on project 2. Two jobs: it is the
--      sole `cancelled` status, so the `✗` marker and the
--      `cancelled_at` fallback in `when()` are both reachable; and
--      being on another project makes `--project` and `--session`
--      select different sets, which is what lets the AND test prove
--      neither clause is a no-op.
--
-- Rows 3 and 5 share `2026-10-18 09:00:00` with non-contiguous ids, so
-- an implementation that returned ties in insertion order rather than
-- by `id DESC` would look plausible and be wrong. That tie is the
-- fixture standing in for the 32 tie groups measured on the live
-- database — see `intent.rs`.
--
-- Sessions are 7 and NULL, matching the live shape: 976 of 1,220 rows
-- have no session.
INSERT INTO edit_intents
    (id, session_id, project_id, file_path, base_revision, new_content_hash,
     patch_summary, author, description, status, created_at, applied_at,
     cancelled_at, applied_commit_id)
VALUES
    (1, 7,    1, 'src/main.rs', 'new-file',   'h-main-old', '13 bytes', 'zach',
        'file set', 'applied',   '2026-10-04 00:00:00', '2026-10-04 00:00:00',
        NULL, 1),
    (2, NULL, 1, 'src/main.rs', 'h-main-old', 'h-main',     NULL,       'zach',
        NULL,       'proposed',  '2026-10-05 00:00:00', NULL,
        NULL, NULL),
    (3, 7,    1, 'src/lib.rs',  'h-main',     'h-lib',      '41 bytes', 'zach',
        'file set', 'applied',   '2026-10-18 09:00:00', '2026-10-18 09:00:00',
        NULL, 2),
    (4, NULL, 1, 'README.md',   'current',    'h-readme-a', '8 bytes',  'zach',
        'docs',     'proposed',  '2026-10-06 00:00:00', NULL,
        NULL, NULL),
    (5, 7,    2, 'beta.txt',    'current',    'h-beta',     '5 bytes',  'zach',
        'file set', 'cancelled', '2026-10-18 09:00:00', NULL,
        '2026-10-18 09:30:00', NULL);

INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) VALUES
    (1, 'Machine',    'box1',            'nix', 'box one',   '2026-10-01 00:00:00'),
    (2, 'Generation', 'gen-1',           'nix', 'gen one',   '2026-10-01 00:00:00'),
    -- NULL label: must stay absent rather than printing as "None".
    (3, 'Generation', 'gen-2',           'nix', NULL,        '2026-10-01 00:00:00'),
    (4, 'Generation', 'gen-3',           'nix', 'gen three', '2026-10-01 00:00:00'),
    (5, 'StorePath',  '/nix/store/sp1',  'nix', 'sp1',       '2026-10-01 00:00:00'),
    -- mod_a / modxa: the `entity search` counterpart of a_b.txt /
    -- axb.txt — a literal '_' in the query must not match the 'x'. Both
    -- carry a newer observed_at than the rows above so `ORDER BY
    -- observed_at DESC` is also exercised, and both are unconnected, so
    -- the relation tests are untouched.
    (6, 'Symbol',     'mod_a',           'ast', 'module mod_a', '2026-10-02 00:00:00'),
    (7, 'Symbol',     'modxa',           'ast', 'module modxa', '2026-10-02 00:00:00');

-- box1 fans out to three Generations; gen-1 installs a StorePath, which
-- points back at gen-1. That last edge is the cycle a depth-20 walk has
-- to survive.
INSERT INTO relations (from_entity_id, to_entity_id, kind, source_authority) VALUES
    (1, 2, 'ran',      'nix'),
    (1, 3, 'ran',      'nix'),
    (1, 4, 'ran',      'nix'),
    (2, 5, 'installs', 'nix'),
    (5, 2, 'used-by',  'nix');

-- Three rows for one entity sharing an `observed_at`, which is the tie
-- Python's `ORDER BY observed_at DESC` alone leaves to the planner —
-- and with a `--limit` a tie straddling the cutoff decides which rows
-- are shown at all. Also one row where only the authority moved and
-- one where only the label did, so the caller's two conditionals are
-- each exercised alone.
INSERT INTO observations_archive
    (id, entity_kind, entity_ref, label, source_authority, observed_at,
     entity_id, prior_label, prior_source_authority)
VALUES
    (1, 'Machine', 'box1', 'box one',  'nix', '2026-10-01 00:00:00', 1, 'box 1',   'nix'),
    (2, 'Machine', 'box1', 'box one',  'nix', '2026-10-02 00:00:00', 1, 'box one', 'manual'),
    (3, 'Machine', 'box1', 'box one',  'nix', '2026-10-03 00:00:00', 1, 'box one', 'nix'),
    (4, 'Machine', 'box1', 'box one',  'nix', '2026-10-03 00:00:00', 1, 'box 1',   'nix'),
    (5, 'Machine', 'box1', NULL,       'nix', '2026-10-03 00:00:00', 1, 'box one', 'nix');

-- `summary`'s six tables. Every row here exists for a branch that is
-- otherwise unreachable on a fixture small enough to read.

-- Two adapters, three runs each counted: `git` has an error among its
-- successes and a later run than `nix`, so the ordering and the two
-- tallies are both exercised. One row per *run*, so a query that
-- forgets to group returns five rows instead of two.
INSERT INTO ingestion_runs (id, adapter, started_at, status) VALUES
    (1, 'git', '2026-10-17 10:00:00', 'ok'),
    (2, 'git', '2026-10-17 11:00:00', 'error'),
    (3, 'git', '2026-10-17 12:00:00', 'ok'),
    (4, 'nix', '2026-10-16 09:00:00', 'ok'),
    (5, 'nix', '2026-10-17 09:00:00', 'running');

-- `no_orphans` is the row that matters: an older `violated` run with 9
-- issues and a newer `ok` run with 0. SQLite's bare-column GROUP BY
-- must report it as `ok`; the portable-looking repair of wrapping the
-- columns in MAX() reports `violated` with 9 issues, because
-- 'violated' > 'ok' and 9 > 0. Nothing else in the fixture can catch
-- that substitution.
--
-- All three checks share `2026-10-17 12:00:00` for their latest run,
-- which is the normal case — one `doctor entities` stamps every check
-- in the same second — and is what makes the tie-break necessary.
INSERT INTO invariant_checks
    (id, check_name, ran_at, status, issue_count)
VALUES
    (1, 'no_orphans',   '2026-10-16 12:00:00', 'violated', 9),
    (2, 'no_orphans',   '2026-10-17 12:00:00', 'ok',       0),
    (3, 'no_cycles',    '2026-10-17 12:00:00', 'violated', 3),
    -- A check that could not run. Its issue_count is whatever the last
    -- good run left and must not be counted as a violation.
    (4, 'needs_python', '2026-10-15 12:00:00', 'ok',       0),
    (5, 'needs_python', '2026-10-17 12:00:00', 'error',    7);

-- `box1` is deployed and reconciled, with a later `ok` after an
-- earlier `drift`: the correlated subquery must report the newer one.
-- `unreconciled` is deployed with no runs at all, which is the
-- LEFT JOIN case. `neverdeployed` has a NULL last_deployed_at and is
-- listed separately by the pane.
INSERT INTO fleet_machines (id, machine_name, last_deployed_at) VALUES
    (1, 'box1',          '2026-10-01 00:00:00'),
    (2, 'unreconciled',  '2026-10-02 00:00:00'),
    (3, 'neverdeployed', NULL);

INSERT INTO reconcile_runs (id, machine_name, ran_at, status) VALUES
    (1, 'box1', '2026-10-17 10:00:00', 'drift'),
    (2, 'box1', '2026-10-17 11:00:00', 'ok');

-- One note for this session, one broadcast, one for a topic and one
-- already acked. Only the first two are counted, and the inbox differs
-- per session id -- which is the point of passing it in.
INSERT INTO handoff_notes (id, to_session, to_topic, acked_at) VALUES
    (1, 'box1-123', NULL,       NULL),
    (2, NULL,       NULL,       NULL),
    (3, NULL,       'templedb', NULL),
    (4, 'box1-123', NULL,       '2026-10-17 09:00:00'),
    (5, NULL,       NULL,       '2026-10-17 09:00:00');

-- Four live rows across the three live statuses plus one `settled`,
-- which is counted by the histogram and shown nowhere. The accepted
-- row's `review_after` is in the future relative to the fixture's
-- usual instant, so `review_due` is 0 until a test passes a later
-- date -- the whole argument for the date being an argument.
INSERT INTO reconciliations
    (id, kind, subject_ref, status, item_count, owner,
     first_detected_at, last_observed_at, review_after)
VALUES
    (1, 'invariant',     'no_cycles',  'open',        3, 'zach',
        '2026-10-01 09:00:00', '2026-10-10 09:00:00', NULL),
    (2, 'machine_drift', 'box1',       'open',        1, NULL,
        '2026-10-05 09:00:00', '2026-10-16 09:00:00', NULL),
    (3, 'invariant',     'no_orphans', 'in_progress', 9, 'zach',
        '2026-10-02 09:00:00', '2026-10-15 09:00:00', NULL),
    (4, 'dormant_table', 'old_table',  'accepted',    0, NULL,
        '2026-09-01 09:00:00', '2026-09-01 09:00:00', '2026-11-01'),
    (5, 'invariant',     'fixed_one',  'settled',     0, NULL,
        '2026-08-01 09:00:00', '2026-08-02 09:00:00', NULL);
"#;

/// The `File -imports-> File` graph `entity dead-imports` reads, loaded
/// only by [`fixture_with_imports`].
///
/// Four files in two projects, arranged so all three shapes the query
/// distinguishes are present: an import bridged by a symbol call, an
/// import with symbols on both ends but no call between them, and an
/// import whose source file defines no symbols at all — which is the
/// case the chain of `LEFT JOIN`s exists for and the one an `INNER
/// JOIN` would silently drop.
///
/// `proj_a` / `projxa` is this command's version of the
/// `mod_a`/`modxa` pair in [`DATA`]: `--slug proj_a` must not reach
/// `projxa` through an unescaped LIKE wildcard. Python's filter does.
const IMPORT_GRAPH: &str = r#"
INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) VALUES
    (10, 'File',   'proj_a/app.py',         'ast', NULL, '2026-10-01 00:00:00'),
    (11, 'File',   'proj_a/used.py',        'ast', NULL, '2026-10-01 00:00:00'),
    (12, 'File',   'proj_a/dead.py',        'ast', NULL, '2026-10-01 00:00:00'),
    (13, 'File',   'proj_a/bare.py',        'ast', NULL, '2026-10-01 00:00:00'),
    (14, 'File',   'projxa/app.py',         'ast', NULL, '2026-10-01 00:00:00'),
    (15, 'File',   'projxa/dead.py',        'ast', NULL, '2026-10-01 00:00:00'),
    (16, 'Symbol', 'proj_a/app.py:caller',  'ast', NULL, '2026-10-01 00:00:00'),
    (17, 'Symbol', 'proj_a/used.py:callee', 'ast', NULL, '2026-10-01 00:00:00'),
    (18, 'Symbol', 'proj_a/dead.py:unused', 'ast', NULL, '2026-10-01 00:00:00');

INSERT INTO relations (from_entity_id, to_entity_id, kind, source_authority) VALUES
    -- app.py imports used.py and dead.py; bare.py imports used.py.
    (10, 11, 'imports', 'ast'),
    (10, 12, 'imports', 'ast'),
    (13, 11, 'imports', 'ast'),
    (14, 15, 'imports', 'ast'),
    -- app.py defines caller, used.py defines callee, dead.py defines
    -- unused. bare.py defines nothing: the LEFT JOIN case.
    (10, 16, 'defines', 'ast'),
    (11, 17, 'defines', 'ast'),
    (12, 18, 'defines', 'ast'),
    -- caller calls callee, so app.py -> used.py is bridged. Nothing
    -- calls `unused`, so app.py -> dead.py is a candidate.
    (16, 17, 'calls',   'ast');
"#;

/// `_report_cascade_orphans`' four arms, one row each.
///
/// Ids start at 20 so this and [`IMPORT_GRAPH`] can never be loaded
/// into one database by accident and collide — they are deliberately
/// not composable, because the import graph's `File` rows are all
/// orphans and would swamp the count this fixture exists to pin.
const ORPHAN_FILES: &str = r#"
INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) VALUES
    -- Matched: project 1 is 'alpha' and project_files 1 is
    -- 'src/main.rs', status 'active'. NOT an orphan.
    (20, 'File', 'alpha/src/main.rs', 'ast', NULL, '2026-10-01 00:00:00'),
    -- The `status = 'active'` arm. project_files 3 is 'gone.txt' with
    -- status 'deleted', so the row exists and does not count as a
    -- source: an orphan. A port that dropped the status predicate
    -- would miss exactly this one.
    (21, 'File', 'alpha/gone.txt',    'ast', NULL, '2026-10-01 00:00:00'),
    -- The concatenation arm: right slug, no such file. An orphan, and
    -- the row that fails if the join is built on the wrong separator.
    (22, 'File', 'alpha/never.rs',    'ast', NULL, '2026-10-01 00:00:00'),
    -- NULL external_ref: `e.external_ref = ...` is NULL for every
    -- candidate, so NOT EXISTS holds and this counts. 0 of the 2,552
    -- live `File` rows are in this state.
    (23, 'File', NULL,                'ast', NULL, '2026-10-01 00:00:00'),
    -- Not a `File`, and its ref matches nothing: must stay out of the
    -- count. A port that dropped `kind = 'File'` would include it.
    (24, 'Dir',  'alpha/src',         'ast', NULL, '2026-10-01 00:00:00');
"#;

/// A fourth project, shaped for [`crate::get_status`]'s five lists.
///
/// A new project rather than rows on `alpha`, for
/// [`fixture_with_imports`]' reason and one more: `alpha`'s active branch
/// is `feature` while all five of its working-state rows are on `main`,
/// which is deliberate — it is what makes the branch *resolution*
/// testable — and so `get_status('alpha')` correctly sees no rows at
/// all. Every list in this fixture would have been empty.
///
/// So project 4's active branch is the branch its rows are on, and the
/// rows are one per branch of Python's five filters plus the three
/// states that fall between them:
///
/// ```text
/// path            state       staged by   lands in
/// ---------------------------------------------------------------------
/// a-staged.rs     modified    12 (mine)   staged
/// b-both.rs       added       12 (mine)   staged AND untracked  <- bug 1
/// c-others.rs     modified    13 (ended)  staged_by_others
/// d-plain.rs      modified    --          modified
/// e-new.rs        added       --          untracked
/// f-gone.rs       deleted     --          nothing               <- bug 2
/// g-quiet.rs      unmodified  --          nothing
/// h-branch.rs     modified    12 (mine)   nothing here; --all sees it
/// i-clash.rs      conflict    --          conflicts
/// j-clash-held.rs conflict    12 (mine)   staged AND conflicts  <- bug 1
/// ```
///
/// `b-both.rs` and `f-gone.rs` are the two upstream findings
/// [`crate::status`] documents, as fixture rows rather than as prose:
/// one path in two lists, and one path in none. `h-branch.rs` is on
/// branch 5, which project 4 does not have active, and it is the row
/// that separates the branch-scoped [`crate::get_status`] from the
/// unscoped [`crate::all_sessions_view`].
///
/// **The last two rows are step 63's**, and they are the only rows in
/// any fixture here whose state the live database has never held:
/// `SELECT DISTINCT state FROM vcs_working_state` returns four values
/// on 2026-12-05 and `conflict` is not one of them, because the writer
/// is `vcs.py`'s merge path and `vcs_merges` holds 0 rows. `i-clash.rs`
/// is the plain case the fifth list exists for; `j-clash-held.rs` is
/// bug 1 a second time, because `conflicts` has no session filter
/// either, so a staged conflict is in `staged` and in `conflicts`.
/// Adding them moved three assertions below that enumerate `staged`,
/// `staged_by_others` and `--all`'s files, which is the fixture working:
/// a row is in this table because something counts it.
///
/// Session 13 has **ended** and still owns a staged row, which is the
/// state upstream's own comment calls the case `staged_by_others`
/// exists for — a file staged by a session that ended without
/// committing — and the one its `clean` omission used to hide.
const STATUS_ROWS: &str = r#"
INSERT INTO projects (id, slug, name, repo_url, git_branch, active_branch_id,
                      is_nix_project, project_category, project_type) VALUES
    (4, 'status-fix', 'Status Fixture', NULL, NULL, 4, 0, 'package', 'regular');

-- Branch 4 is active AND default; branch 5 is neither, so a resolver
-- reading `is_default` and a resolver reading `active_branch_id` agree
-- here. That is on purpose: `alpha` already separates the two, and a
-- second fixture disagreeing about it as well would make a failure here
-- ambiguous between the resolver and the lists.
INSERT INTO vcs_branches (id, project_id, branch_name, is_default, head_commit_id) VALUES
    (4, 4, 'main',  1, NULL),
    (5, 4, 'topic', 0, NULL);

INSERT INTO project_files (id, project_id, file_path, status, file_type_id) VALUES
    (40, 4, 'a-staged.rs', 'active',  1),
    (41, 4, 'b-both.rs',   'active',  1),
    (42, 4, 'c-others.rs', 'active',  1),
    (43, 4, 'd-plain.rs',  'active',  1),
    (44, 4, 'e-new.rs',    'active',  1),
    (45, 4, 'f-gone.rs',   'deleted', 1),
    (46, 4, 'g-quiet.rs',  'active',  1),
    (47, 4, 'h-branch.rs', 'active',  1),
    (48, 4, 'i-clash.rs',  'active',  1),
    (49, 4, 'j-clash-held.rs', 'active', 1);

-- 12 is live and named, so `session_name` has a value to print. 13 is
-- ended and named, which is `--all`'s `[ended]` label. 14 is live,
-- nameless and stages nothing: the `unnamed` label, and the session a
-- caller can pin to get "staged nothing, everything is somebody
-- else's" — Python's answer for a session it has just created.
INSERT INTO vcs_sessions (id, name, started_at, ended_at, author) VALUES
    (12, 'mine',  '2026-12-01 09:00:00', NULL,                  'Zach Abel'),
    (13, 'theirs','2026-12-02 09:00:00', '2026-12-03 10:00:00', 'Someone Else'),
    (14, NULL,    '2026-12-03 09:00:00', NULL,                  NULL);

INSERT INTO vcs_working_state
    (id, project_id, branch_id, file_id, content_hash, state,
     last_modified, staged_by_session_id, intent_id)
VALUES
    (40, 4, 4, 40, 'h-a', 'modified',   '2026-12-01 00:00:00', 12,   NULL),
    (41, 4, 4, 41, 'h-b', 'added',      '2026-12-01 00:00:00', 12,   NULL),
    (42, 4, 4, 42, 'h-c', 'modified',   '2026-12-01 00:00:00', 13,   NULL),
    (43, 4, 4, 43, 'h-d', 'modified',   '2026-12-01 00:00:00', NULL, NULL),
    (44, 4, 4, 44, 'h-e', 'added',      '2026-12-01 00:00:00', NULL, NULL),
    (45, 4, 4, 45, NULL,  'deleted',    '2026-12-01 00:00:00', NULL, NULL),
    (46, 4, 4, 46, NULL,  'unmodified', '2026-12-01 00:00:00', NULL, NULL),
    (47, 4, 5, 47, 'h-h', 'modified',   '2026-12-01 00:00:00', 12,   NULL),
    (48, 4, 4, 48, 'h-i', 'conflict',   '2026-12-01 00:00:00', NULL, NULL),
    (49, 4, 4, 49, 'h-j', 'conflict',   '2026-12-01 00:00:00', 12,   NULL);

-- Two commits for session 12 on branch 4, one for it on branch 5, and
-- one published. So `pending_session_commits` is 2 and not 3: Python
-- scopes the count to the active branch, which `pending_in_session`
-- already reproduces and which a fixture with a single branch could not
-- have shown.
INSERT INTO vcs_commits
    (id, project_id, branch_id, commit_hash, author, commit_message,
     commit_timestamp, session_id) VALUES
    (40, 4, 4, 'S0000000000000A1', 'Zach Abel', 'pending one', '2026-12-01 10:00:00', 12),
    (41, 4, 4, 'S0000000000000A2', 'Zach Abel', 'pending two', '2026-12-01 11:00:00', 12),
    (42, 4, 5, 'S0000000000000A3', 'Zach Abel', 'other branch','2026-12-01 12:00:00', 12),
    (43, 4, 4, 'S0000000000000A4', 'Zach Abel', 'published',   '2026-12-01 13:00:00', NULL);

-- Step 69's rows, for `active_merges`'s two filters, its ordering and
-- its tie-break. The live table holds 0 rows of any status, so every
-- one of these is generated by definition.
--
-- The seven that survive `status IN ('in_progress', 'conflicted')` are
-- arranged so that **three orderings of them all differ**, which is
-- what makes a single fixture able to tell a correct sort from the two
-- plausible wrong ones:
--
--   id                            40 41 44 45 46 47 48
--   raw `ORDER BY started_at`     45 47 46 44 41 40 48
--   `ORDER BY datetime(...)`      45 48 46 47 41 44 40   <- the answer
--
-- The pieces doing that work: 41 carries a `T` separator, which sorts
-- above a space as text and below 23:00 as a time; 46 carries a
-- `+05:00` offset, which is 04:00 UTC and so earlier than 47's 06:00
-- while its text is later; 45 is the empty string and 48 is unparseable,
-- so `datetime()` is NULL for both and they come first — in id order,
-- which is this port's tie-break and not upstream's.
--
-- 42 is `completed` and 43 is `abandoned`: the two statuses the filter
-- drops, one each, because a filter tested against one excluded value
-- cannot distinguish `NOT IN ('completed')` from the real predicate.
-- 49 is on project 1, which is the `project_id` filter's only evidence.
INSERT INTO vcs_merges
    (id, project_id, source_branch, target_branch, status, author,
     conflict_count, auto_merged_count, started_at)
VALUES
    (40, 4, 'topic', 'main', 'in_progress', 'Zach Abel', 0, 3, '2026-12-03 10:00:00'),
    (41, 4, 'topic', 'main', 'conflicted',  NULL,        4, 1, '2026-12-01T09:30:00'),
    (42, 4, 'topic', 'main', 'completed',   'Zach Abel', 0, 9, '2026-11-01 10:00:00'),
    (43, 4, 'topic', 'main', 'abandoned',   'Zach Abel', 2, 0, '2026-11-02 10:00:00'),
    (44, 4, 'late',  'main', 'in_progress', 'Someone',   1, 0, '2026-12-01 23:00:00'),
    (45, 4, 'blank', 'main', 'conflicted',  '',          7, 2, ''),
    (46, 4, 'zoned', 'main', 'in_progress', 'Someone',   0, 0, '2026-12-01 09:00:00+05:00'),
    (47, 4, 'plain', 'main', 'conflicted',  'Someone',   3, 1, '2026-12-01 06:00:00'),
    (48, 4, 'junk',  'main', 'in_progress', 'Someone',   0, 0, 'whenever'),
    (49, 1, 'other', 'main', 'in_progress', 'Elsewhere', 5, 5, '2026-12-01 08:00:00');

-- Step 70. One row, on project 4, because `UNIQUE(project_id)` means a
-- project can have no more — so the two cases this table has are "a row"
-- and "no row", and projects 1 and 3 supply the second.
--
-- `hostname` and `pid` are populated and `reason` is NULL, which is the
-- shape `templedb edit <slug>` with no `--reason` writes. None of the
-- three is printed by `_human`; they are here because upstream's SELECT
-- names them and `--json` emits them.
INSERT INTO edit_sessions (id, project_id, started_at, hostname, pid, reason) VALUES
    (70, 4, '2026-12-10 08:15:00', 'bza', 4242, NULL);
"#;

/// Five `invariant_checks` rows sharing one `check_name` and one
/// `ran_at`, with a sixth older row underneath them.
///
/// See [`fixture_with_tied_invariant_rows`] for why this is a separate
/// batch and why it is five rather than two. The older row is there so
/// that the query is still choosing a *maximum* and not merely
/// returning the only timestamp present — a tie at the top of a
/// one-timestamp table would pass for a query with no `ORDER BY
/// ran_at` at all.
const TIED_INVARIANTS: &str = r#"
INSERT INTO invariant_checks (id, check_name, ran_at, status, issue_count) VALUES
    -- The row underneath: older, and must lose on `ran_at` alone.
    (10, 'tied_check', '2026-10-16 12:00:00', 'ok',       0),
    -- Five at one instant. Upstream takes the highest id, so the right
    -- answer is id 15 — `ok`, 0 issues — and each of the four wrong
    -- answers renders a different `N issue(s)` in the pane.
    (11, 'tied_check', '2026-10-18 09:00:00', 'violated', 7),
    (12, 'tied_check', '2026-10-18 09:00:00', 'violated', 14),
    (13, 'tied_check', '2026-10-18 09:00:00', 'violated', 21),
    (14, 'tied_check', '2026-10-18 09:00:00', 'error',    28),
    (15, 'tied_check', '2026-10-18 09:00:00', 'ok',       0);
"#;
