//! Which directory a command reads, against CPython's own answer.
//!
//! # The gap this closes, and who set its terms
//!
//! Step 87 added `NULLS LAST` to [`templedb_db::active_checkouts`] and
//! closed a measurement that had been open since 2026-11-24. It also
//! said, in so many words, what it could not close:
//!
//! > What no standing check holds is that `CheckoutRepository.resolve`
//! > returns that row, because that needs an oracle driving the
//! > interpreter over a generated `checkouts` corpus with real
//! > directories on disk — a target rather than a case table, and a
//! > second item.
//!
//! This is that target. `backend_parity.rs`'s seventh half compares two
//! *engines* over the port's own rule; it computes the expected order in
//! Rust from the fixture and holds both arms to it. Nothing in it asks
//! upstream. So the half can be green over a rule that is wrong — the
//! *hand-written key list blinds both sides* shape, with the port's own
//! `active_order` playing the key list — and step 87's evidence that it
//! is not wrong was a CPython run performed by hand on 2026-12-24 and
//! then thrown away.
//!
//! # What is compared, and why it is three things rather than one
//!
//! Per case, one interpreter process answers three different questions
//! and the arms below diff them separately:
//!
//!   * **the sequence**, as `checkouts.id`. `resolve` takes `[0]` of
//!     whichever bucket it filtered into, so a listing and an answer are
//!     not the same claim: a case whose `kind` filter picks the same row
//!     out of either end of a reversed list agrees about the answer and
//!     disagrees about the order. `backend_parity.rs` learned that from
//!     `the-kind-filter-decides` and this target inherits the lesson.
//!   * **the resolved row**, per purpose, as `id path`.
//!   * **the directory**, per purpose — [`templedb_db::checkout_root`]
//!     against `SyncManager.get_checkout_path`, which is the function
//!     `file where` actually calls and the only one of the three whose
//!     `repo_url` fallback exists at all.
//!
//! Step 90 added a fourth: **the writer's tree, or its refusal**, from
//! [`templedb_db::resolve_for_write`] against `resolve(PURPOSE_WRITE)`,
//! with the refusal's message compared as well as the fact of it.
//!
//! The row is identified by its path rather than by an exported
//! `resolve`: `checkouts::resolve` is `pub` in its module and
//! deliberately not re-exported, and the live table declares
//! `UNIQUE(project_id, checkout_path)`, so a path names at most one row.
//! Widening the library's surface for a test would be the wrong trade in
//! the one direction this port does not make.
//!
//! # The reference is driven as it ships
//!
//! `resolve(project_id, purpose)` with **no** `session_id` argument and
//! `quiet` left at its default, because that is how
//! `SyncManager.get_checkout_row` — the only caller behind thirteen call
//! sites — invokes it. So the session comes from the environment on both
//! sides, through `current_session_id()` upstream and
//! [`templedb_db::current_checkout_session`] here, and three cases below
//! carry the three shapes that variable can take. The name branch is one
//! of them, which the port's own comment says "no byte diff reaches" —
//! until this target.
//!
//! One consequence is worth stating rather than discovering:
//! `_warn_if_behind` runs, and its query reads `project_files`,
//! `file_contents` and `content_blobs`, which [`CHECKOUT_SCHEMA`] does
//! not declare. Upstream wraps that query in `except Exception` and
//! returns, so the branch degrades to a log line and the return value is
//! unaffected — but the log it emits is a full `OperationalError`
//! traceback on stderr of an exit-0 run. *A degrading pane fakes a
//! crashed reference* is the entry for this, and the remedy it names is
//! the one used here: guard on the exit code and on a sentinel the
//! script prints last, never on stderr being empty.
//!
//! # What this target does not compare
//!
//! **A tie on `checkout_at`.** The port adds `id DESC` and upstream has
//! no tie-break at all, so for two rows sharing a key the reference's
//! answer is whatever order SQLite happens to return. An arm over that
//! would pin an unspecified behaviour, and `no-null-sort-key-at-all`'s
//! neighbour in `backend_parity.rs` already measures the clause by
//! sabotage. [`the_case_table_reaches_every_input_the_decision_reads`]
//! therefore asserts that **no** case holds a tie, so the omission is a
//! property of the table rather than of nobody having looked.
//!
//! # A path `pathlib` would respell
//!
//! Step 88 declined to compare these and recorded the divergence
//! instead. Step 89 closed it, so they are in the table now: four cases
//! carry a spelling `str(Path(...))` changes, or an empty `repo_url`,
//! and [`every_spelling_is_rooted_as_pathlib_spells_it`] asks the same
//! question of every short string rather than of the shapes somebody
//! thought of.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// The scratch-root registry, so two arms cannot claim one directory and
// delete each other's database mid-`executescript` — step 57's race.
// `#[path]` rather than an import because `scratch` is `pub(crate)` test
// support in `templedb-db`; this target is in the same crate's `tests/`
// directory, so the trick reaches it and no `scratch_check::EXEMPT`
// entry is needed, exactly as `status_parity.rs` records.
#[path = "../src/scratch.rs"]
mod scratch;

/// The project every case asks about.
///
/// One id and one slug across the whole table, because each case builds
/// its own database file — the separation is the file, not the row.
const PROJECT_ID: i64 = 1;
const PROJECT_SLUG: &str = "oracle";

/// A project whose slug is the empty string, and an id with no row: the
/// two ways upstream's refusal falls back to naming the id.
const UNNAMED_ID: i64 = 2;
const ABSENT_ID: i64 = 3;

/// The reference interpreter and its `PYTHONPATH`, read out of the
/// `templedb` launcher.
///
/// Not `python3` from PATH: the launcher execs CPython 3.13.15 and the
/// dev shell has 3.14.7. Step 87 walked into that twice in one day and
/// *the oracle's interpreter is not `PATH`'s `python3`* is the entry for
/// it. The second reason is the stronger one here — the package this
/// script imports is the one the launcher's `PYTHONPATH` names, and
/// taking the interpreter from PATH and the package from the launcher
/// would be a combination nothing ships.
fn reference_runtime() -> (String, String) {
    let which = Command::new("sh")
        .arg("-c")
        .arg("command -v templedb")
        .output()
        .expect("sh must be available");
    assert!(
        which.status.success(),
        "the Python `templedb` must be on PATH: it owns the \
         `repositories.checkout_repository` this target diffs against"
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

/// The generated schema: three tables, all columns a subset of the live
/// ones.
///
/// Nine columns on `checkouts` because upstream's `resolve` selects nine
/// and a missing one is an `OperationalError` that exits 1 with an empty
/// stdout — *a crashed reference looks like a refusal*, which blames the
/// port for the reference's death. `schema_subset.rs` walks this
/// constant and compares it against the live DDL column for column.
///
/// # The two partial indexes, declared on purpose
///
/// `checkouts_one_canonical` and `checkouts_one_edit_per_session` are
/// the live table's, and they are here so the case table **cannot spell
/// a database upstream is unable to hold**. The second is also an
/// argument this target leans on: it is `UNIQUE(project_id, session_id)`
/// over active `edit` rows, so `resolve`'s step 1 — a tree this session
/// owns — matches at most one row and has no `[0]` to take. SQLite
/// treats NULLs in a unique index as distinct, which is how the live
/// table holds several unowned edit rows at once and why
/// `canonical-and-an-unowned-edit` is expressible.
///
/// # `checkout_at` is nullable here and `NOT NULL` live
///
/// The subset's own declaration, which is what the mirror carries:
/// `checkout_at` is a sort key there and needs no constraint. It is this
/// target's input in exactly one case and the live column cannot hold
/// it — `TEXT NOT NULL DEFAULT (datetime('now'))`, 0 of 119 rows NULL or
/// blank, re-measured 2026-12-25. `kind` is the second column the subset
/// relaxes and `the-kind-column-is-null` carries that one.
const CHECKOUT_SCHEMA: &str = "
CREATE TABLE projects (
    id INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT,
    repo_url TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE vcs_sessions (
    id INTEGER PRIMARY KEY,
    name TEXT,
    -- `NOT NULL` live, so it is `NOT NULL` here: a generated column
    -- laxer than the live one lets a case insert a row upstream could
    -- not hold, which makes the reference answer about a database that
    -- does not exist. `schema_subset.rs`' header warns in that
    -- direction.
    author TEXT NOT NULL,
    started_at TEXT NOT NULL DEFAULT (datetime('now')),
    ended_at TEXT);
CREATE TABLE checkouts (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    checkout_path TEXT NOT NULL,
    branch_name TEXT,
    checkout_at TEXT,
    last_sync_at TEXT,
    is_active INTEGER DEFAULT 1,
    kind TEXT,
    session_id INTEGER REFERENCES vcs_sessions(id),
    UNIQUE(project_id, checkout_path));
CREATE UNIQUE INDEX checkouts_one_canonical
    ON checkouts(project_id)
 WHERE kind = 'canonical' AND is_active = 1;
CREATE UNIQUE INDEX checkouts_one_edit_per_session
    ON checkouts(project_id, session_id)
 WHERE kind = 'edit' AND is_active = 1;
";

/// Materialise a SQL script into a file, using CPython's own `sqlite3`.
///
/// `status_parity.rs`'s route and for its reason:
/// [`templedb_db::SqliteStore`] has no create-a-file constructor and
/// should not grow one for a test — `open_ro` is `SQLITE_OPEN_READ_ONLY`
/// deliberately. Plain `sqlite3` and not `db_utils`, so no cr-sqlite
/// extension is loaded and the file holds exactly the three tables the
/// script creates.
const PY_MATERIALISE: &str = r#"
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
c.executescript(sys.stdin.read())
c.commit()
c.close()
"#;

/// The reference: upstream's `resolve`, upstream's query, and
/// `SyncManager.get_checkout_path`, over one generated database.
///
/// # Why the sequence is read through upstream's own SQL
///
/// The `order` line needs the row order resolution hides, and upstream
/// exposes no function returning it — so the query has to come from
/// somewhere. Restating it here would be *a hand-written key list blinds
/// both sides* with an `ORDER BY` as the key list: upstream could change
/// its clause and this file's copy would go on agreeing with the port's.
/// So the SQL is **sliced out of `resolve`'s own source** and the slice
/// asserts its own shape, which is the same call `status_parity.rs`
/// makes about `_human` and `tree_parity.rs` about the renderer.
///
/// # `get_checkout_path` is called once per purpose
///
/// Three calls means `resolve` runs three more times and prints its
/// adopted-a-stale-tree warning again, which upstream's own comment
/// tells callers to avoid. It is deliberate here: the warning is stderr,
/// this target compares stdout, and resolving per purpose is what
/// `file where` does — it asks for `PURPOSE_BUILD` and `PURPOSE_EDIT`
/// separately.
const PY_RESOLVE: &str = r#"
import inspect, re, sys
from repositories.checkout_repository import CheckoutRepository, NoEditCheckout
from sync.manager import SyncManager

project_id = int(sys.argv[1])
slug = sys.argv[2]
repo = CheckoutRepository()

# Upstream's own SELECT, out of upstream's own source.
src = inspect.getsource(CheckoutRepository.resolve)
m = re.search(r'self\.query_all\("""(.*?)"""', src, re.S)
if not m:
    raise SystemExit("no triple-quoted query_all in CheckoutRepository.resolve")
sql = m.group(1)
for required in ('FROM checkouts', 'ORDER BY', 'is_active'):
    if required not in sql:
        raise SystemExit("the extracted query is not the resolution query:\n" + sql)
rows = repo.query_all(sql, (project_id,))
print("order " + " ".join(str(r['id']) for r in rows))

for purpose in (CheckoutRepository.PURPOSE_BUILD,
                CheckoutRepository.PURPOSE_EDIT,
                CheckoutRepository.PURPOSE_SCAN):
    row = repo.resolve(project_id, purpose)
    where = "%d %s" % (row['id'], row['checkout_path']) if row else "<none>"
    print("resolve %s %s" % (purpose, where))

mgr = SyncManager(slug)
for purpose in (CheckoutRepository.PURPOSE_BUILD,
                CheckoutRepository.PURPOSE_EDIT,
                CheckoutRepository.PURPOSE_SCAN):
    try:
        print("root %s %s" % (purpose, mgr.get_checkout_path(purpose)))
    except ValueError:
        print("root %s <none>" % purpose)

# `quiet=True` as `_has_write_tree`, the one caller, passes it. The two
# further ids are a project with an empty slug and no project at all.
for pid in (project_id, int(sys.argv[3]), int(sys.argv[4])):
    try:
        row = repo.resolve(pid, CheckoutRepository.PURPOSE_WRITE, quiet=True)
        said = "ok %d %s" % (row['id'], row['checkout_path'])
    except NoEditCheckout as e:
        said = "refused " + str(e).replace("\n", "\\n")
    print("write %d %s" % (pid, said))

sid = repo.current_session_id()
print("session %s" % ("<none>" if sid is None else sid))
# Last, and asserted by the caller: `_warn_if_behind` logs an
# OperationalError traceback on a healthy exit-0 run, so stderr says
# nothing about whether this script finished.
print("-- ok")
"#;

/// One `checkouts` row a case declares.
#[derive(Clone, Copy)]
struct Row {
    id: i64,
    /// The directory's name under the case's scratch root, joined
    /// verbatim — so `tree/` is stored with its slash. A leaf
    /// the case's `dirs` omits is the absent directory — declared by
    /// omission rather than by a naming convention, so a typo in a leaf
    /// name cannot silently turn a tree absent.
    leaf: &'static str,
    at: Option<&'static str>,
    kind: Option<&'static str>,
    is_active: i64,
    session: Option<i64>,
}

/// One `vcs_sessions` row a case declares.
#[derive(Clone, Copy)]
struct Session {
    id: i64,
    name: Option<&'static str>,
    /// `None` is a live session; `Some` is an ended one, which is the
    /// state that makes an edit tree *adoptable*.
    ended: Option<&'static str>,
}

/// `projects.repo_url`, which only [`templedb_db::checkout_root`] reads.
#[derive(Clone, Copy)]
enum RepoUrl {
    /// A directory under the case's own root, created with the rest.
    Leaf(&'static str),
    /// Stored verbatim. The `://` test is `'://' not in str(repo_url)`,
    /// so this is how a URL gets refused.
    Literal(&'static str),
}

/// One generated case.
struct Case {
    /// Names the scratch root, so it must identify the case.
    name: &'static str,
    /// What the case is for, printed on failure.
    about: &'static str,
    rows: &'static [Row],
    sessions: &'static [Session],
    /// The leaves that exist on disk.
    dirs: &'static [&'static str],
    repo_url: Option<RepoUrl>,
    /// `TEMPLEDB_SESSION_ID`, verbatim — a string because one case
    /// carries something that is not a number.
    session_id_env: Option<&'static str>,
    /// `TEMPLEDB_SESSION`.
    session_name_env: Option<&'static str>,
}

/// A live session that owns a tree, and the two ids the table reuses.
const OWNER: i64 = 7001;
const ENDED: i64 = 7002;
const STRANGER: i64 = 7003;

/// `#[rustfmt::skip]` for `backend_parity.rs`'s reason, which is the
/// table's legibility rather than a preference: a `Row` is six fields
/// and rustfmt puts each on its own line, so the table becomes several
/// hundred lines longer and a reader can no longer see which column differs
/// between two rows of one case. The trade is that edits inside this
/// constant are not formatted either, and it is the same trade the other
/// case table in this port already makes.
#[rustfmt::skip]
const CASES: &[Case] = &[
    Case {
        name: "no-checkout-rows-at-all",
        about: "`resolve` returns None before it looks at anything, and with no \
                `repo_url` the root is the `ValueError` `file where` swallows. 14 of \
                the 26 live projects are in this state",
        rows: &[],
        sessions: &[],
        dirs: &[],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "no-rows-and-a-repo-url-that-is-a-path",
        about: "the `repo_url` fallback, for projects whose working directory IS the \
                repo. `resolve` still answers None, so this case separates the two \
                functions rather than the three purposes",
        rows: &[],
        sessions: &[],
        dirs: &["repo"],
        repo_url: Some(RepoUrl::Leaf("repo")),
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "no-rows-and-a-repo-url-that-is-a-url",
        about: "`templedb://oracle` is the shape 13 of the 26 live projects carry. \
                Upstream's guard is `'://' not in str(repo_url)`, which refuses a \
                path with a `://` anywhere in it and not only a scheme prefix",
        rows: &[],
        sessions: &[],
        dirs: &[],
        repo_url: Some(RepoUrl::Literal("templedb://oracle")),
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "canonical-and-an-unowned-edit",
        about: "the ordinary split: `build` takes the canonical tree and `edit` \
                adopts the unowned one, so the two purposes answer differently over \
                one list. `scan` declines to adopt and lands back on `build`'s answer",
        rows: &[
            Row { id: 100, leaf: "canonical", at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 101, leaf: "edit",      at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: None },
        ],
        sessions: &[],
        dirs: &["canonical", "edit"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "the-session-owns-an-edit-tree",
        about: "step 1 of five, reached through the environment on both sides: \
                `TEMPLEDB_SESSION_ID` names a live session that owns an edit row, so \
                `edit` and `scan` both return it and `build` does not",
        rows: &[
            Row { id: 110, leaf: "canonical", at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 111, leaf: "mine",      at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: Some(OWNER) },
        ],
        sessions: &[Session { id: OWNER, name: Some("agent-oracle"), ended: None }],
        dirs: &["canonical", "mine"],
        repo_url: None,
        session_id_env: Some("7001"),
        session_name_env: None,
    },
    Case {
        name: "the-edit-tree-belongs-to-a-dead-session",
        about: "the adoption `Purpose::Scan` exists to refuse. An ended session's \
                workspace is adoptable for a reader — stranding the work in it is \
                worse than reading a stale tree — and a whole-tree scanner takes the \
                canonical tree instead, which is the 63 manufactured deletions of \
                2026-10-16",
        rows: &[
            Row { id: 120, leaf: "canonical", at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 121, leaf: "abandoned", at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: Some(ENDED) },
        ],
        sessions: &[Session { id: ENDED, name: Some("agent-gone"), ended: Some("2026-10-03 00:00:00") }],
        dirs: &["canonical", "abandoned"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "the-edit-tree-belongs-to-another-live-session",
        about: "the one state in which `edit` and `scan` agree *because* neither may \
                have the edit tree: it is neither mine nor abandoned, so both fall \
                back to the canonical tree",
        rows: &[
            Row { id: 130, leaf: "canonical", at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 131, leaf: "theirs",    at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: Some(STRANGER) },
        ],
        sessions: &[Session { id: STRANGER, name: Some("agent-other"), ended: None }],
        dirs: &["canonical", "theirs"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "the-canonical-directory-is-gone",
        about: "`extant` is applied to the canonical bucket, so a canonical row whose \
                tree has been deleted is passed over and `build` falls through to the \
                newest extant row — which is an `edit` tree, the kind `build` exists \
                to avoid",
        rows: &[
            Row { id: 140, leaf: "canonical-gone", at: Some("2026-10-03 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 141, leaf: "edit",           at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: None },
        ],
        sessions: &[],
        dirs: &["edit"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "no-directory-exists-at-all",
        about: "`(extant(rows) or rows)[0]` — the one bucket `extant` is not applied \
                to. All three purposes name a directory that is not there, which the \
                port reproduces because `file where` skips an absent mirror and the \
                two then agree on an absent line",
        rows: &[
            Row { id: 150, leaf: "canonical-gone", at: Some("2026-10-02 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 151, leaf: "edit-gone",      at: Some("2026-10-01 00:00:00"), kind: Some("edit"),      is_active: 1, session: None },
        ],
        sessions: &[],
        dirs: &[],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "only-a-scratch-tree",
        about: "the branch a `scratch` row can win, which is why `checkouts.rs` does \
                not filter it out of `rows` on the way in. Upstream calls such a tree \
                \"throwaway; NEVER resolved to, only usable when named explicitly\" \
                and then resolves to it, for all three purposes",
        rows: &[
            Row { id: 160, leaf: "scratch", at: Some("2026-10-01 00:00:00"), kind: Some("scratch"), is_active: 1, session: None },
        ],
        sessions: &[],
        dirs: &["scratch"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "the-kind-column-is-null",
        about: "a NULL `kind` matches no bucket — upstream compares with `==` — so \
                the row is reachable only by the last resort, and here it is the \
                newest so the last resort reaches it. The second column the mirrored \
                subset relaxes, and live it is `TEXT NOT NULL DEFAULT 'scratch'`",
        rows: &[
            Row { id: 170, leaf: "unkinded", at: Some("2026-10-02 00:00:00"), kind: None,         is_active: 1, session: None },
            Row { id: 171, leaf: "edit",     at: Some("2026-10-01 00:00:00"), kind: Some("edit"), is_active: 1, session: None },
        ],
        sessions: &[],
        dirs: &["unkinded", "edit"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "an-owned-edit-tree-whose-directory-is-gone",
        about: "the order of two filters, which is the thing a reading gets wrong: \
                `extant` runs *before* the session test, so the tree this session \
                owns is discarded for being absent and the answer is the canonical \
                one. A port that tested ownership first would return a directory \
                that is not there",
        rows: &[
            Row { id: 180, leaf: "canonical",      at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 181, leaf: "mine-gone",      at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: Some(OWNER) },
        ],
        sessions: &[Session { id: OWNER, name: Some("agent-oracle"), ended: None }],
        dirs: &["canonical"],
        repo_url: None,
        session_id_env: Some("7001"),
        session_name_env: None,
    },
    Case {
        name: "a-retired-row-is-not-a-candidate",
        about: "`is_active = 0` on the newest row. 26 of the 119 live rows are \
                active, so this is the ordinary state of the table and not an \
                exotic one; `admin checkout-gc` is what puts rows in it",
        rows: &[
            Row { id: 190, leaf: "retired",   at: Some("2026-10-03 00:00:00"), kind: Some("edit"),      is_active: 0, session: None },
            Row { id: 191, leaf: "canonical", at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
        ],
        sessions: &[],
        dirs: &["retired", "canonical"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "the-newest-row-has-no-checkout-at",
        about: "step 87's input, asked of the reference for real. SQLite puts a NULL \
                last on a `DESC` sort, so the dated row leads and is the answer; \
                Postgres puts it first, which is the divergence `NULLS LAST` closed \
                and which no sweep can see because 0 of the 119 live rows are NULL",
        rows: &[
            Row { id: 200, leaf: "dated",  at: Some("2026-10-01 00:00:00"), kind: Some("edit"), is_active: 1, session: None },
            Row { id: 201, leaf: "nulled", at: None,                        kind: Some("edit"), is_active: 1, session: None },
        ],
        sessions: &[],
        dirs: &["dated", "nulled"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "the-session-is-named-rather-than-numbered",
        about: "`TEMPLEDB_SESSION` instead of `TEMPLEDB_SESSION_ID`. `checkouts.rs` \
                says of this branch that it is \"the branch no byte diff reaches\", \
                and the agent wrapper this port is usually run under exports exactly \
                this variable",
        rows: &[
            Row { id: 210, leaf: "canonical", at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 211, leaf: "mine",      at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: Some(OWNER) },
        ],
        sessions: &[Session { id: OWNER, name: Some("agent-oracle"), ended: None }],
        dirs: &["canonical", "mine"],
        repo_url: None,
        session_id_env: None,
        session_name_env: Some("agent-oracle"),
    },
    Case {
        name: "a-malformed-session-id-falls-through-to-the-name",
        about: "upstream wraps `int(sid)` in the same `try` as the query, so a \
                `TEMPLEDB_SESSION_ID` that is not a number is not an error — it \
                falls through to the name. Both variables are set here and only the \
                second can answer",
        rows: &[
            Row { id: 220, leaf: "canonical", at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 221, leaf: "mine",      at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: Some(OWNER) },
        ],
        sessions: &[Session { id: OWNER, name: Some("agent-oracle"), ended: None }],
        dirs: &["canonical", "mine"],
        repo_url: None,
        session_id_env: Some("not-a-number"),
        session_name_env: Some("agent-oracle"),
    },
    Case {
        name: "the-session-id-names-an-ended-session",
        about: "the other half of `current_session_id`'s validation: the id exists \
                and the session has ended, so the `ended_at IS NULL` filter rejects \
                it and resolution proceeds with no session at all. `vcs session \
                prune` deletes such rows while `checkouts.session_id` still names \
                them, so this is reachable in two ways",
        rows: &[
            Row { id: 230, leaf: "canonical", at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 231, leaf: "abandoned", at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: Some(ENDED) },
        ],
        sessions: &[Session { id: ENDED, name: Some("agent-gone"), ended: Some("2026-10-03 00:00:00") }],
        dirs: &["canonical", "abandoned"],
        repo_url: None,
        session_id_env: Some("7002"),
        session_name_env: None,
    },
    Case {
        name: "one-tree-spelled-two-ways",
        about: "two rows, one directory. `UNIQUE(project_id, checkout_path)` compares \
                strings, so `tree` and `tree/` are both storable, and `file where` \
                dedupes its two purposes on `str(root)` — so the spelling decides \
                whether one tree is reported once or twice",
        rows: &[
            Row { id: 240, leaf: "tree",  at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 241, leaf: "tree/", at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: None },
        ],
        sessions: &[],
        dirs: &["tree", "tree/"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "a-stored-path-pathlib-would-respell",
        about: "a doubled separator and a `.` component go, and a `..` stays, because \
                it may cross a symlink. `resolve` returns the row's own spelling and \
                `get_checkout_path` does not, so the two arms expect different strings",
        rows: &[
            Row { id: 250, leaf: ".//canonical/.", at: Some("2026-10-01 00:00:00"), kind: Some("canonical"), is_active: 1, session: None },
            Row { id: 251, leaf: "edit/../edit",   at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1, session: None },
        ],
        sessions: &[],
        dirs: &["canonical", ".//canonical/.", "edit", "edit/../edit"],
        repo_url: None,
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "a-repo-url-pathlib-would-respell",
        about: "the same respelling in the other branch, which has its own `Path(...)` \
                upstream and its own call here",
        rows: &[],
        sessions: &[],
        dirs: &["repo", "repo//"],
        repo_url: Some(RepoUrl::Leaf("repo//")),
        session_id_env: None,
        session_name_env: None,
    },
    Case {
        name: "an-empty-repo-url",
        about: "`if self.repo_url:` is falsy for the empty string, so this is the \
                `ValueError` a NULL gets and not a path relative to the working \
                directory",
        rows: &[],
        sessions: &[],
        dirs: &[],
        repo_url: Some(RepoUrl::Literal("")),
        session_id_env: None,
        session_name_env: None,
    },
];

/// The scratch root for one (arm, case) pair.
///
/// Keyed on the **arm** as well as the case, which is step 57's lesson
/// and step 58's assertion: `cargo test` runs the arms as threads of one
/// process, so two arms walking this table under a case-keyed name would
/// wipe each other's database mid-`executescript`.
fn root(arm: &str, case: &str) -> PathBuf {
    scratch::claim(
        std::env::temp_dir().join(format!("tdb-checkout-{}-{arm}-{case}", std::process::id())),
    )
}

/// The absolute path a leaf names inside a case's root.
fn leaf_path(dir: &Path, leaf: &str) -> String {
    dir.join(leaf).to_string_lossy().into_owned()
}

/// The case's `repo_url`, resolved against its root.
fn repo_url_of(case: &Case, dir: &Path) -> Option<String> {
    match case.repo_url {
        None => None,
        Some(RepoUrl::Leaf(l)) => Some(leaf_path(dir, l)),
        Some(RepoUrl::Literal(s)) => Some(s.to_string()),
    }
}

/// `'` doubled, for a SQL string literal.
///
/// No case needs it today and every case goes through it anyway: a
/// fixture that grows a path with an apostrophe would otherwise build a
/// database whose rows are not the rows the case declares, and the
/// failure would read as a parity difference.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// A nullable column, as SQL.
fn nullable(v: Option<&str>) -> String {
    match v {
        Some(x) => quoted(x),
        None => "NULL".to_string(),
    }
}

/// The case's rows as a script appended to [`CHECKOUT_SCHEMA`].
fn sql_for(case: &Case, dir: &Path) -> String {
    let mut sql = String::from(CHECKOUT_SCHEMA);
    sql.push_str(&format!(
        "INSERT INTO projects (id, slug, name, repo_url) VALUES ({PROJECT_ID}, {}, 'Oracle', {});\n",
        quoted(PROJECT_SLUG),
        match repo_url_of(case, dir) {
            Some(u) => quoted(&u),
            None => "NULL".to_string(),
        }
    ));
    sql.push_str(&format!(
        "INSERT INTO projects (id, slug, name) VALUES ({UNNAMED_ID}, '', 'Unnamed');\n"
    ));
    for s in case.sessions {
        sql.push_str(&format!(
            "INSERT INTO vcs_sessions (id, name, author, started_at, ended_at) \
             VALUES ({}, {}, 'oracle', '2026-10-01 00:00:00', {});\n",
            s.id,
            nullable(s.name),
            nullable(s.ended),
        ));
    }
    for r in case.rows {
        sql.push_str(&format!(
            "INSERT INTO checkouts (id, project_id, checkout_path, branch_name, checkout_at, \
             last_sync_at, is_active, kind, session_id) \
             VALUES ({}, {PROJECT_ID}, {}, 'main', {}, NULL, {}, {}, {});\n",
            r.id,
            quoted(&leaf_path(dir, r.leaf)),
            nullable(r.at),
            r.is_active,
            nullable(r.kind),
            match r.session {
                Some(s) => s.to_string(),
                None => "NULL".to_string(),
            },
        ));
    }
    sql
}

/// Build the case's database and its directories, and return both.
fn build(arm: &str, case: &Case) -> (PathBuf, PathBuf) {
    use std::io::Write as _;
    let dir = root(arm, case.name);
    for leaf in case.dirs {
        std::fs::create_dir_all(dir.join(leaf)).expect("a case directory");
    }
    let db = dir.join("checkouts.sqlite");

    let (interpreter, pythonpath) = reference_runtime();
    let mut child = Command::new(&interpreter)
        .arg("-c")
        .arg(PY_MATERIALISE)
        .arg(&db)
        .env("PYTHONPATH", pythonpath)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {interpreter} to build a case: {e}"));
    let mut stdin = child.stdin.take().unwrap();
    let sql = sql_for(case, &dir);
    let writer = std::thread::spawn(move || stdin.write_all(sql.as_bytes()));
    let out = child.wait_with_output().unwrap();
    let _ = writer.join().expect("the stdin writer thread panicked");
    assert!(
        out.status.success(),
        "building `{}` in {dir:?} failed: {}",
        case.name,
        String::from_utf8_lossy(&out.stderr)
    );
    (dir, db)
}

/// Run [`PY_RESOLVE`] against a generated database.
///
/// The two session variables are *set or removed* per case, never
/// inherited: this process carries whatever the developer's shell
/// exports, and a stray `TEMPLEDB_SESSION` naming a live session in the
/// *live* database would send the reference down its name branch and
/// have it answer about a session this case never built.
fn run_reference(case: &Case, db: &Path) -> Vec<String> {
    let (interpreter, pythonpath) = reference_runtime();
    let mut cmd = Command::new(&interpreter);
    cmd.arg("-c")
        .arg(PY_RESOLVE)
        .arg(PROJECT_ID.to_string())
        .arg(PROJECT_SLUG)
        .arg(UNNAMED_ID.to_string())
        .arg(ABSENT_ID.to_string())
        .env("PYTHONPATH", &pythonpath)
        .env("TEMPLEDB_PATH", db)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match case.session_id_env {
        Some(v) => cmd.env("TEMPLEDB_SESSION_ID", v),
        None => cmd.env_remove("TEMPLEDB_SESSION_ID"),
    };
    match case.session_name_env {
        Some(v) => cmd.env("TEMPLEDB_SESSION", v),
        None => cmd.env_remove("TEMPLEDB_SESSION"),
    };
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("cannot run {interpreter}: {e}"));
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    // Exit code and sentinel, not stderr: `_warn_if_behind` prints an
    // `OperationalError` traceback through the logger on a healthy run,
    // because `project_files` is outside this schema. *A degrading pane
    // fakes a crashed reference* — guard on the signal the command
    // really carries.
    assert!(
        out.status.success(),
        "the reference exited {:?} for `{}`.\nstdout:\n{stdout}\nstderr:\n{}",
        out.status.code(),
        case.name,
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.lines().next_back() == Some("-- ok"),
        "the reference did not finish for `{}`; it exited 0 without its sentinel, \
         which is what a `raise SystemExit` inside the slice looks like.\nstdout:\n{stdout}\n\
         stderr:\n{}",
        case.name,
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
        .lines()
        .filter(|l| *l != "-- ok")
        .map(str::to_string)
        .collect()
}

/// The port's answer for one case, in the reference's own line format.
///
/// Every input that upstream reads from inside the decision is read from
/// outside it here, which is what makes `resolve` pure: `is_dir` really
/// stats the directory, `is_live` really queries `vcs_sessions`, and the
/// session really comes from the environment the reference was given.
///
/// The port runs against the **same** directories the reference saw,
/// which is why this takes a root rather than claiming its own: two
/// roots built from one `dirs` list would compare two filesystems that
/// agree by construction, and `is_dir` is one of the three inputs under
/// test.
fn port_lines(case: &Case, dir: &Path) -> Vec<String> {
    let db = dir.join("checkouts.sqlite");
    let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");
    let rows = templedb_db::active_checkouts(&store, PROJECT_ID).expect("the active rows");
    let env = |k: &str| match k {
        "TEMPLEDB_SESSION_ID" => case.session_id_env.map(str::to_string),
        "TEMPLEDB_SESSION" => case.session_name_env.map(str::to_string),
        other => panic!("the reference reads two session variables, not {other}"),
    };
    let session = templedb_db::current_checkout_session(&store, &env).expect("the session");
    let repo = templedb_db::repo_url(&store, PROJECT_ID).expect("the repo_url");
    let is_dir = |p: &str| Path::new(p).is_dir();
    let is_live = |s: i64| {
        templedb_db::live_sessions(&store, &[s])
            .expect("the session liveness")
            .contains(&s)
    };

    let mut out = Vec::new();
    out.push(format!(
        "order {}",
        rows.iter()
            .map(|c| c.id.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    ));
    // Which *row*, through a function that returns a directory. Each row
    // is handed over under a token naming its id, so the answer says
    // which one was taken whatever its path is — matching on the path
    // stopped working when `checkout_root` began respelling it, and two
    // rows may respell alike.
    let token = |c: &templedb_db::Checkout| format!("/row-{}", c.id);
    let by_token = |p: &str| rows.iter().find(|c| token(c) == p);
    let tokens: Vec<templedb_db::Checkout> = rows
        .iter()
        .map(|c| templedb_db::Checkout {
            path: token(c),
            ..c.clone()
        })
        .collect();
    let token_is_dir = |p: &str| by_token(p).is_some_and(|c| is_dir(&c.path));
    for (label, purpose) in PURPOSES {
        // No `repo_url`: the fallback is the *root*'s answer and not a
        // row, and the `root` lines below are where it is compared.
        let got =
            templedb_db::checkout_root(&tokens, None, *purpose, session, &token_is_dir, &is_live);
        let where_ = match got.as_deref().and_then(by_token) {
            Some(c) => format!("{} {}", c.id, c.path),
            None => "<none>".to_string(),
        };
        out.push(format!("resolve {label} {where_}"));
    }
    for (label, purpose) in PURPOSES {
        let got = templedb_db::checkout_root(
            &rows,
            repo.as_deref(),
            *purpose,
            session,
            &is_dir,
            &is_live,
        );
        out.push(format!(
            "root {label} {}",
            got.as_deref().unwrap_or("<none>")
        ));
    }
    for id in [PROJECT_ID, UNNAMED_ID, ABSENT_ID] {
        let rows = templedb_db::active_checkouts(&store, id).expect("the active rows");
        let name = templedb_db::refusal_name(&store, id).expect("the refusal's name");
        out.push(
            match templedb_db::resolve_for_write(&rows, &name, session, &is_dir, &is_live) {
                Ok(c) => format!("write {id} ok {} {}", c.id, c.path),
                Err(e) => format!("write {id} refused {}", e.to_string().replace('\n', "\\n")),
            },
        );
    }
    out.push(format!(
        "session {}",
        session.map_or("<none>".to_string(), |s| s.get().to_string())
    ));
    out
}

/// The three purposes, spelled as upstream spells them.
const PURPOSES: &[(&str, templedb_db::Purpose)] = &[
    ("build", templedb_db::Purpose::Build),
    ("edit", templedb_db::Purpose::Edit),
    ("scan", templedb_db::Purpose::Scan),
];

/// Only the lines one arm is about.
fn section<'a>(lines: &'a [String], prefixes: &[&str]) -> Vec<&'a str> {
    lines
        .iter()
        .map(String::as_str)
        .filter(|l| prefixes.iter().any(|p| l.starts_with(p)))
        .collect()
}

/// One arm, over every case: build the fixture once, ask both sides, and
/// diff the lines the arm names.
fn compare(arm: &str, prefixes: &[&str]) {
    let mut differed: Vec<String> = Vec::new();
    for case in CASES {
        let (dir, db) = build(arm, case);
        let theirs = run_reference(case, &db);
        let ours = port_lines(case, &dir);
        let a = section(&theirs, prefixes);
        let b = section(&ours, prefixes);
        assert!(
            !a.is_empty(),
            "the reference printed none of {prefixes:?} for `{}`",
            case.name
        );
        if a != b {
            differed.push(format!(
                "{}\n  {}\n  cpython: {}\n  port:    {}",
                case.name,
                case.about,
                a.join(" | "),
                b.join(" | ")
            ));
        }
    }
    assert!(
        differed.is_empty(),
        "{} of {} cases disagree with CPython about {prefixes:?}.\n\n{}",
        differed.len(),
        CASES.len(),
        differed.join("\n\n")
    );
}

/// The row each purpose resolves to, and the sequence it was taken from.
///
/// The sequence is in this arm rather than in one of its own because the
/// two are one claim about one query: a reversed list that still
/// resolves the same row is a difference this comparison reports and a
/// per-purpose arm would hide, which is the `the-kind-filter-decides`
/// lesson from `backend_parity.rs` arriving one target over.
///
/// `session` is here too, and it is the input rather than the output:
/// the whole arm is void if the two sides disagree about which session
/// this process is in, so the disagreement has to be visible in the same
/// failure.
#[test]
#[ignore = "needs the installed `templedb` package and its interpreter"]
fn every_case_resolves_the_row_cpython_resolves() {
    compare("resolve", &["order ", "resolve ", "session "]);
}

/// The directory `file where` would probe — `checkout_root` against
/// `SyncManager.get_checkout_path`.
///
/// A separate arm and not a fourth line in the one above, because it is
/// the only comparison here that reaches the `repo_url` fallback, and
/// that fallback is a branch `resolve` does not have: 14 of the 26 live
/// projects have no active checkout row at all, so for more than half
/// the live corpus this is the *entire* answer and the arm above sees
/// `<none>`.
#[test]
#[ignore = "needs the installed `templedb` package and its interpreter"]
fn every_case_roots_the_directory_cpython_roots() {
    compare("root", &["root "]);
}

/// The tree a writer may have, or the refusal it gets instead.
///
/// The refusal's text is compared as well as the fact of it: it names
/// the project and both remedies, and is all a refused caller sees.
#[test]
#[ignore = "needs the installed `templedb` package and its interpreter"]
fn every_case_refuses_the_writer_cpython_refuses() {
    compare("write", &["write "]);
}

/// `SyncManager.get_checkout_path` over many strings, in both branches.
///
/// Upstream's own method, not a restatement of it: the instance skips
/// `__init__` (which would want a database) and is given the two inputs
/// the method reads. So the `if self.repo_url:` guard and the `://` test
/// are the reference's too, and a respelling added upstream anywhere in
/// the method would show.
const PY_SPELL: &str = r#"
import sys
from sync.manager import SyncManager
mgr = SyncManager.__new__(SyncManager)
mgr.project_slug = "oracle"
row = None
mgr.get_checkout_row = lambda purpose=None: row
for s in sys.stdin.buffer.read().decode("utf-8").split("\n")[:-1]:
    row, mgr.repo_url = {"checkout_path": s}, None
    resolved = str(mgr.get_checkout_path())
    row, mgr.repo_url = None, s
    try:
        fallback = str(mgr.get_checkout_path())
    except ValueError:
        fallback = "<none>"
    sys.stdout.buffer.write(("%s\t%s\n" % (resolved, fallback)).encode("utf-8"))
"#;

/// Every string of up to seven characters from `/`, `.` and `a`, plus
/// the shapes that alphabet cannot spell.
///
/// Exhaustive because the rules interact — a `.` between two slashes at
/// the front of a path with two leading slashes — and a list of examples
/// holds the interactions its author thought of.
fn spellings() -> Vec<String> {
    let mut all = vec![String::new()];
    let mut from = 0;
    for _ in 0..7 {
        let to = all.len();
        for i in from..to {
            for c in ['/', '.', 'a'] {
                all.push(format!("{}{c}", all[i]));
            }
        }
        from = to;
    }
    all.extend(
        [
            "templedb://oracle",
            "://",
            "/a://b",
            "a:/b/",
            " /",
            "/é//x/",
            "a\\b//",
            "~/x/",
        ]
        .map(str::to_string),
    );
    all
}

/// Both branches of [`templedb_db::checkout_root`] spell a path as
/// upstream's `Path(...)` does, for every string in [`spellings`].
#[test]
#[ignore = "needs the installed `templedb` package and its interpreter"]
fn every_spelling_is_rooted_as_pathlib_spells_it() {
    use std::io::Write as _;
    let corpus = spellings();
    let (interpreter, pythonpath) = reference_runtime();
    let mut child = Command::new(&interpreter)
        .arg("-c")
        .arg(PY_SPELL)
        .env("PYTHONPATH", &pythonpath)
        .env("TEMPLEDB_PATH", "/nonexistent/checkout-parity.sqlite")
        .env_remove("TEMPLEDB_URL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {interpreter}: {e}"));
    let mut stdin = child.stdin.take().unwrap();
    let input: String = corpus.iter().map(|s| format!("{s}\n")).collect();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let out = child.wait_with_output().unwrap();
    let _ = writer.join().expect("the stdin writer thread panicked");
    assert!(
        out.status.success(),
        "the reference failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("utf-8 from the reference");
    let theirs: Vec<&str> = stdout.lines().collect();
    assert_eq!(theirs.len(), corpus.len(), "one answer per string");

    let mut respelled = 0;
    let mut wrong = Vec::new();
    for (s, theirs) in corpus.iter().zip(&theirs) {
        let row = [templedb_db::Checkout {
            id: 1,
            path: s.clone(),
            kind: Some("canonical".to_string()),
            session_id: None,
        }];
        let root = |rows: &[templedb_db::Checkout], url: Option<&str>| {
            templedb_db::checkout_root(
                rows,
                url,
                templedb_db::Purpose::Build,
                None,
                &|_| true,
                &|_| false,
            )
            .unwrap_or_else(|| "<none>".to_string())
        };
        let ours = format!("{}\t{}", root(&row, None), root(&[], Some(s)));
        if theirs.split('\t').next() != Some(s) {
            respelled += 1;
        }
        if ours != *theirs {
            wrong.push(format!("{s:?}: cpython {theirs:?}, port {ours:?}"));
        }
    }
    println!(
        "{} strings, {respelled} of them respelled by pathlib",
        corpus.len()
    );
    // The premise: a corpus pathlib leaves alone would agree with a port
    // that did nothing.
    assert!(respelled > 0 && respelled < corpus.len());
    assert!(
        wrong.is_empty(),
        "{} of {} strings are rooted differently; the first few:\n{}",
        wrong.len(),
        corpus.len(),
        wrong[..wrong.len().min(10)].join("\n")
    );
}

/// Upstream's resolution query is still the query this port ports.
///
/// The early warning, and the cheapest arm here: one interpreter start,
/// no database. *A red gate stage is usually upstream moving, not you* —
/// `roster-oracle` predicts a red `sweep` six stages later and this
/// predicts a red `every_case_resolves_the_row_cpython_resolves` in the
/// same target, with the name of what moved instead of a byte diff.
///
/// It asserts the port's clause is upstream's **plus exactly the two
/// documented additions**. Both are deliberate and both are recorded:
/// `NULLS LAST` is a no-op on SQLite and the fix on Postgres (step 87),
/// and `id DESC` is a tie-break upstream does not have, measured at 0 of
/// 26 live active rows. Normalising whitespace and not text, so a
/// reindentation upstream does not fail this and a changed column does.
#[test]
#[ignore = "needs the installed `templedb` package and its interpreter"]
fn upstreams_resolution_query_is_the_one_this_port_ports() {
    let (interpreter, pythonpath) = reference_runtime();
    let out = Command::new(&interpreter)
        .arg("-c")
        .arg(PY_QUERY)
        .env("PYTHONPATH", &pythonpath)
        // No database: a reference that reached for a store must fail
        // here rather than open the live one.
        .env("TEMPLEDB_PATH", "/nonexistent/checkout-parity.sqlite")
        .env_remove("TEMPLEDB_URL")
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {interpreter}: {e}"));
    assert!(
        out.status.success(),
        "extracting upstream's query failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let theirs = String::from_utf8_lossy(&out.stdout).trim().to_string();

    // The port's clause, read out of the port's own source rather than
    // restated: a copy here would be the second half of the key list
    // this target's header refuses to keep.
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/checkouts.rs"))
        .expect("checkouts.rs");
    let start = src
        .find("SELECT id, checkout_path, kind, session_id")
        .expect("`active`'s query, by its projection");
    let end = src[start..]
        .find("\",")
        .expect("the end of the query literal")
        + start;
    let ours = squeeze(&src[start..end]);

    let theirs = squeeze(&theirs);
    let expected = theirs
        .replace(
            "ORDER BY checkout_at DESC",
            "ORDER BY checkout_at DESC NULLS LAST, id DESC",
        )
        // Upstream selects nine columns and `active` reads four; the
        // projection is a documented narrowing and not the subject here.
        .replace(
            "SELECT id, project_id, checkout_path, branch_name, checkout_at, last_sync_at, \
             is_active, kind, session_id",
            "SELECT id, checkout_path, kind, session_id",
        )
        .replace(
            "WHERE project_id = ? AND is_active = 1",
            "WHERE project_id = ?1 AND is_active = 1",
        );
    assert_eq!(
        ours, expected,
        "`checkouts::active`'s query is no longer upstream's plus `NULLS LAST, id DESC`.\n\
         upstream: {theirs}\n\
         port:     {ours}\n\n\
         A red here is upstream moving before it is this port regressing. Read \
         `repositories/checkout_repository.py`'s `resolve` first; if its clause really \
         changed, the remedy is to follow it in `checkouts.rs` and to say in the README \
         what the order now is."
    );
}

/// Upstream's `resolve` query, out of upstream's own source.
const PY_QUERY: &str = r#"
import inspect, re
from repositories.checkout_repository import CheckoutRepository
src = inspect.getsource(CheckoutRepository.resolve)
m = re.search(r'self\.query_all\("""(.*?)"""', src, re.S)
if not m:
    raise SystemExit("no triple-quoted query_all in CheckoutRepository.resolve")
print(m.group(1))
"#;

/// Whitespace collapsed to single spaces, so indentation is not the
/// subject.
fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every input the decision reads is reached by some case, and the two
/// it must *not* reach are reached by none.
///
/// Hermetic: arithmetic over [`CASES`], no database and no interpreter.
/// It exists because the arms above cannot say what they covered — they
/// report agreement, and a table that had quietly stopped exercising the
/// `scratch` bucket or the absent directory would agree just as loudly.
/// Step 87 found a two-row gone-case that resolved the same under both
/// orders this way, "caught by a check rather than by a reading, for the
/// third step running".
///
/// The properties are derived from the declared fields, never from a
/// per-case flag: a flag is a second copy of the fixture and would go on
/// claiming coverage a rewritten case no longer has.
#[test]
fn the_case_table_reaches_every_input_the_decision_reads() {
    let names: BTreeSet<&str> = CASES.iter().map(|c| c.name).collect();
    assert_eq!(
        names.len(),
        CASES.len(),
        "two cases share a name, so they would share a scratch root"
    );

    // Typed as a slice of trait objects rather than inferred, so every
    // entry below is one predicate over one `Case` and the list can be
    // read as the enumeration it is.
    type Holds = &'static dyn Fn(&Case) -> bool;
    let checks: &[(&str, Holds)] = &[
        ("no rows at all", &|c: &Case| {
            c.rows.is_empty() && c.repo_url.is_none()
        }),
        ("a `repo_url` that is a path", &|c: &Case| {
            matches!(c.repo_url, Some(RepoUrl::Leaf(_)))
        }),
        (
            "a `repo_url` that is a URL",
            &|c: &Case| matches!(c.repo_url, Some(RepoUrl::Literal(u)) if u.contains("://")),
        ),
        ("an empty `repo_url`", &|c: &Case| {
            matches!(c.repo_url, Some(RepoUrl::Literal("")))
        }),
        (
            "a `repo_url` pathlib respells",
            &|c: &Case| matches!(c.repo_url, Some(RepoUrl::Leaf(l)) if respelled(l)),
        ),
        ("a stored path pathlib respells", &|c: &Case| {
            c.rows.iter().any(|r| respelled(r.leaf))
        }),
        ("a `..` pathlib keeps", &|c: &Case| {
            c.rows.iter().any(|r| r.leaf.split('/').any(|s| s == ".."))
        }),
        // Both rows extant and in different buckets, or the two purposes
        // take one row and the case has stopped being about spelling.
        ("one directory under two spellings", &|c: &Case| {
            c.rows.iter().any(|a| {
                c.rows.iter().any(|b| {
                    a.kind == Some("canonical")
                        && b.kind == Some("edit")
                        && a.leaf != b.leaf
                        && a.leaf.trim_end_matches('/') == b.leaf.trim_end_matches('/')
                        && c.dirs.contains(&a.leaf)
                        && c.dirs.contains(&b.leaf)
                })
            })
        }),
        ("a directory that is absent", &|c: &Case| {
            c.rows.iter().any(|r| !c.dirs.contains(&r.leaf))
        }),
        ("no extant directory at all", &|c: &Case| {
            !c.rows.is_empty() && c.rows.iter().all(|r| !c.dirs.contains(&r.leaf))
        }),
        // The order of two filters, which is the one property here that
        // the sabotage table found missing rather than a reading. Give
        // `an-owned-edit-tree-whose-directory-is-gone` its directory and
        // every arm in this target stays green — the owned tree becomes
        // extant, both sides return it, and the case has silently
        // stopped asking whether `extant` runs before the session test.
        // This is what says so.
        (
            "an owned edit tree whose directory is absent",
            &|c: &Case| {
                (c.session_id_env.is_some() || c.session_name_env.is_some())
                    && c.rows.iter().any(|r| {
                        r.kind == Some("edit")
                            && !c.dirs.contains(&r.leaf)
                            && c.sessions
                                .iter()
                                .any(|s| Some(s.id) == r.session && s.ended.is_none())
                    })
            },
        ),
        // What separates a writer from an editor: with an edit tree on
        // disk and free the two agree, so a table of only such cases
        // would pass a `resolve_for_write` that never refused.
        ("rows and no edit tree a writer may have", &|c: &Case| {
            !c.rows.is_empty() && !c.rows.iter().any(|r| writable(c, r))
        }),
        ("an edit tree a writer may have", &|c: &Case| {
            c.rows.iter().any(|r| writable(c, r))
        }),
        ("a NULL `kind`", &|c: &Case| {
            c.rows.iter().any(|r| r.kind.is_none())
        }),
        ("a NULL `checkout_at`", &|c: &Case| {
            c.rows.iter().any(|r| r.at.is_none())
        }),
        ("a retired row", &|c: &Case| {
            c.rows.iter().any(|r| r.is_active == 0)
        }),
        ("a tree this session owns", &|c: &Case| {
            c.rows.iter().any(|r| {
                r.session.is_some()
                    && c.sessions
                        .iter()
                        .any(|s| Some(s.id) == r.session && s.ended.is_none())
            }) && (c.session_id_env.is_some() || c.session_name_env.is_some())
        }),
        ("a tree an ended session owns", &|c: &Case| {
            c.rows.iter().any(|r| {
                r.session.is_some()
                    && c.sessions
                        .iter()
                        .any(|s| Some(s.id) == r.session && s.ended.is_some())
            })
        }),
        ("`TEMPLEDB_SESSION_ID`", &|c: &Case| {
            c.session_id_env.is_some_and(|v| v.parse::<i64>().is_ok())
        }),
        (
            "a `TEMPLEDB_SESSION_ID` that is not a number",
            &|c: &Case| c.session_id_env.is_some_and(|v| v.parse::<i64>().is_err()),
        ),
        ("`TEMPLEDB_SESSION`", &|c: &Case| {
            c.session_name_env.is_some()
        }),
        // The three buckets `kind` sorts rows into, each named
        // separately: upstream compares with `==`, so a bucket no case
        // carries is a `match` arm nothing reaches, and `scratch` is the
        // one that is supposed to be unreachable and is not.
        ("a `canonical` row", &|c: &Case| {
            c.rows.iter().any(|r| r.kind == Some("canonical"))
        }),
        ("an `edit` row", &|c: &Case| {
            c.rows.iter().any(|r| r.kind == Some("edit"))
        }),
        ("a `scratch` row", &|c: &Case| {
            c.rows.iter().any(|r| r.kind == Some("scratch"))
        }),
    ];
    for (what, holds) in checks {
        assert!(
            CASES.iter().any(holds),
            "no case in the table carries {what}, so the branch it reaches is unmeasured"
        );
    }

    // The two shapes the table must NOT hold, and both are the header's
    // *What this target does not compare*: an arm over either would be
    // comparing against something the reference does not promise.
    for case in CASES {
        let mut keys: Vec<&str> = case
            .rows
            .iter()
            .filter(|r| r.is_active == 1)
            .filter_map(|r| r.at)
            .collect();
        let before = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(
            before,
            keys.len(),
            "`{}` ties two active rows on `checkout_at`. Upstream has no tie-break, so \
             its answer there is whatever order SQLite happens to return and this target \
             would be pinning an unspecified behaviour. The clause is measured by \
             sabotage in `backend_parity.rs` instead",
            case.name
        );
        // Two NULL keys are also a tie, and the loop above cannot see
        // them: `filter_map` drops them before the dedup.
        assert!(
            case.rows
                .iter()
                .filter(|r| r.is_active == 1 && r.at.is_none())
                .count()
                <= 1,
            "`{}` carries two active rows with a NULL `checkout_at`, which is the same \
             tie one column over",
            case.name
        );
        // Joined verbatim, so an absolute leaf would *replace* the root
        // and the case would create and stat a directory outside it.
        let repo = match case.repo_url {
            Some(RepoUrl::Leaf(l)) => Some(l),
            _ => None,
        };
        for leaf in case
            .dirs
            .iter()
            .copied()
            .chain(case.rows.iter().map(|r| r.leaf))
            .chain(repo)
        {
            assert!(
                Path::new("/root").join(leaf).starts_with("/root"),
                "`{}`'s leaf {leaf:?} escapes the case's scratch root",
                case.name
            );
        }
    }
}

/// An active edit tree, on disk, that no other live session holds.
fn writable(c: &Case, r: &Row) -> bool {
    let live = |id| c.sessions.iter().any(|s| s.id == id && s.ended.is_none());
    let in_a_session = c.session_id_env.is_some() || c.session_name_env.is_some();
    r.kind == Some("edit")
        && r.is_active == 1
        && c.dirs.contains(&r.leaf)
        && r.session.is_none_or(|id| !live(id) || in_a_session)
}

/// Whether `pathlib` drops a component of this leaf. An empty one or a
/// `.`, spelled out here and not asked of the function under test.
fn respelled(leaf: &str) -> bool {
    leaf.split('/').any(|s| s.is_empty() || s == ".")
}

/// A leaf the table omits is really absent from the disk.
///
/// The premise under `is_dir`, measured rather than assumed. `resolve`
/// is pure and upstream's `os.path.isdir` is a call inside the decision,
/// so the port's version takes the predicate as a parameter — and the
/// arms above pass the real `Path::is_dir`. If a declared-absent leaf
/// were present anyway (a leftover from an earlier run, which is exactly
/// what `scratch::claim` wipes for), `extant` would filter nothing and
/// three cases would quietly stop testing their subject.
///
/// Hermetic: it builds the directories and stats them, with no database
/// and no interpreter. This is the one premise in the file the fixture
/// is entitled to own — *a test cannot own the input that distinguishes*
/// is about predicates like ownership and permission, and an absent
/// directory is this target's own input in the same way step 87's NULL
/// was its own.
#[test]
fn a_leaf_the_table_omits_is_really_absent_from_the_disk() {
    let mut cases_with_an_absent_leaf = 0;
    for case in CASES {
        let dir = root("disk", case.name);
        for leaf in case.dirs {
            std::fs::create_dir_all(dir.join(leaf)).expect("a case directory");
        }
        for r in case.rows {
            let declared = case.dirs.contains(&r.leaf);
            let on_disk = dir.join(r.leaf).is_dir();
            assert_eq!(
                declared, on_disk,
                "`{}`'s leaf {:?}: the table says {}, the filesystem says {}",
                case.name, r.leaf, declared, on_disk
            );
        }
        if case.rows.iter().any(|r| !case.dirs.contains(&r.leaf)) {
            cases_with_an_absent_leaf += 1;
        }
        if let Some(RepoUrl::Leaf(l)) = case.repo_url {
            assert!(
                dir.join(l).is_dir(),
                "`{}`'s `repo_url` names {l:?}, which is not on disk",
                case.name
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    // Counted per **case** and not per leaf, which is the difference
    // this guard's own sabotage found. The three cases that need an
    // absent directory are the canonical tree that is gone, the owned
    // tree that is gone and the case where nothing is extant — and the
    // last of those carries two absent leaves, so a leaf count of three
    // was satisfied by two cases and passed while one of the three had
    // quietly been given its directory back.
    assert!(
        cases_with_an_absent_leaf >= 3,
        "{cases_with_an_absent_leaf} of {} cases name an absent directory, too few for \
         the three that need one: the canonical tree that is gone, the owned tree that is \
         gone, and the case where nothing is extant",
        CASES.len()
    );
}
