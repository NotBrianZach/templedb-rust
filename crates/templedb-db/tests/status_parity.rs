//! `get_status`'s five lists against CPython's, on generated databases.
//!
//! Step 62's oracle. The reference is `VCSService.get_status` itself —
//! invoked, not reimplemented — plus the `vcs status --all` query, run
//! through upstream's own `VCSRepository`. Every database is generated,
//! which is step 44's technique: `TEMPLEDB_PATH` aims the reference
//! interpreter at any SQLite file.
//!
//! **Four lists until step 63, and that heading was the only honest
//! thing about the count.** Three arms reported byte-identity over
//! twelve databases while this port had no `conflicts` list at all,
//! because both renderings iterate [`PY_STATUS`]'s hand-written `KEYS`
//! and the tuple had nine of the dict's ten. The fix is a fourth arm,
//! [`the_rendered_keys_are_every_key_cpython_returns`], which asks the
//! reference for its key set instead of being told — and the lesson is
//! narrower than "oracles can be wrong": *the thing a byte-diff of two
//! renderings cannot check is the renderer's own field list.* See
//! `status.rs`'s *The list that was not here*.
//!
//! # Why generated and not the live file
//!
//! Three reasons, and only the first is the usual one.
//!
//! 1. **The live rows cannot reach the branches.** Recounted
//!    2026-12-05 for step 63: 4 of the live file's 2,237
//!    `vcs_working_state` rows are `modified`, 2,036 are `unmodified`,
//!    and **no project** holds a row that is both `added` and staged.
//!    **Five of the fifteen cases below are states the live file holds
//!    0 rows of**: an `unmodified` row somebody staged, a staged
//!    deletion, and all three of step 63's conflicts — and the
//!    conflicts are 0 twice over, because `SELECT DISTINCT state`
//!    returns four values and `conflict` is not among them, so the
//!    column has never held it. A harness over live data would be
//!    asking whichever questions today's rows happen to make askable,
//!    which is this README's *no safe window* rule.
//! 2. **The sharp rows evaporate, and both of these did.** Earlier the
//!    same day the counts above were 8 `modified`, 2,286 rows and two
//!    staged `added` rows in `woofs_projects`; by step 63 the two were
//!    **committed and gone**, and the 74 unstaged deletions were 13.
//!    Step 62's own entry called the pair "one day of survival and not
//!    evidence that they will survive a third", and they did not
//!    survive the day. Step 60 lost its evidence the same way. The
//!    findings are unchanged because they are properties of the
//!    filters; only the evidence for them was perishable, which is the
//!    whole argument for generating it.
//! 3. **The reference writes.** `get_status` resolves its session
//!    through `get_current_session`, which **creates a row** when
//!    nothing matches — and
//!    [`the_no_session_answer_is_a_fresh_sessions_answer`] needs that
//!    creation to happen, because the claim it checks is about it. A
//!    harness that let CPython do that to the live database would be
//!    inserting sessions into the authoritative store to measure a
//!    read. So every arm gets its own file, and the creating arm gets
//!    one it is welcome to write to.
//!
//! # Why the comparison is a text and not a struct
//!
//! Each side renders the answer as one canonical block of `key=value`
//! lines in Python `repr`, and the test diffs the two strings. The
//! alternative is parsing CPython's output into a Rust struct, which
//! moves the place a mismatch can hide: a parser that silently drops a
//! field it does not recognise makes the comparison agree about fewer
//! things than it appears to. A byte-diff of two renderings cannot
//! agree about a field one side did not print.
//!
//! **That last sentence is true and was used to conclude something
//! false.** It rules out one side dropping a field; it says nothing
//! about a field *neither* side prints, and `KEYS` decides what both
//! sides print. So the argument against a parser transfers to a hand
//! written key list only if something independently fixes the list —
//! which is why `the_rendered_keys_are_every_key_cpython_returns`
//! exists and why it reads the tuple out of [`PY_STATUS`] rather than
//! restating it. Recorded in place because the reasoning was the
//! defect, not a typo in it.
//!
//! This is the same shape as `message_parity.rs` with one side swapped.
//! There, both sides are shipping binaries; here the port's side is this
//! test, because the thing being checked **has no command above it
//! yet** — see `status.rs` for why the command is a separate step. That
//! is weaker in one specific way, named rather than left implicit: it
//! checks the library and not the wiring, so a command that later calls
//! `get_status` with the wrong project id would pass everything here.
//!
//! # Ten sabotages, and which arm caught each
//!
//! Step 62's five, run 2026-12-05, one at a time, each reverted before
//! the next. The column that matters is the third: two of the three
//! arms then existing are blind to sabotage 3, and that is the only
//! reason the third arm exists beyond the claim it is named for.
//!
//! ```text
//! sabotage                                      lists  view  fresh  keys  units
//! `ws.branch_id = ?2` -> `OR 1 = 1`               X     -      X      -     0
//! `untracked` given the tidy session filter       X     -      X      -     2
//! `(Some, Some)` -> plain `Option` equality       -     -      X      -     3
//! the view's `ORDER BY vs.id, pf.file_path`       -     X      -      -     1
//! the view made branch-scoped (asymmetry closed)  -     X      -      -     2
//! ```
//!
//! Sabotage 3 is the one worth that table. Every case in [`cases`] pins
//! a session, so both of the first two arms compare a `Some` against a
//! `Some` and a plain `==` is indistinguishable from the explicit pair;
//! only the arm that hands the port `None` reaches the state where
//! `None == None` would put every unstaged row in `staged`. The three
//! unit tests catch it as well, which is why it is a guard and not a
//! near-miss — but had the oracle been written with its first two arms
//! alone, it would have reported byte-identity over 24 comparisons
//! against a port that answered `staged` wrongly for every caller who
//! named no session.
//!
//! Step 63's five, run 2026-12-05 against the fifteen cases:
//!
//! ```text
//! sabotage                                      lists  view  fresh  keys  units
//! `conflicts` out of KEYS and both renderings     -     -      -      X     0
//! `clean`'s fifth conjunct removed                -     -      -      -     2
//! the loop's `state == "conflict"` never fires    X     -      X      -     4
//! `conflicts` given the tidy session filter       X     -      X      -     3
//! the no-branch arm nulls it instead of omitting  X     -      X      -     0
//! ```
//!
//! **Row one is step 62 reproduced, and it is the whole argument for
//! the fourth arm.** With `conflicts` removed from `KEYS` and from both
//! sides of the rendering — the exact state step 62 shipped — the three
//! original arms report byte-identity over all fifteen databases,
//! *including the three that hold conflict rows*, and every unit test
//! passes. One test fails, and it names the key and where to put it.
//! Nothing else in this tree can see a list that is missing from the
//! comparison rather than wrong inside it.
//!
//! **Row two is the inverse and is worth as much.** No oracle arm sees
//! `clean` at all, because there is nothing to diff: Python computes it
//! in `cli/commands/vcs.py`'s `data` dict, not in `get_status`, so the
//! reference has no `clean` for this harness to ask about. Hoisting it
//! into `status.rs` made it this port's own invention, and the two unit
//! tests are therefore its only guard — which is why
//! `clean_reads_every_one_of_the_five_lists` sabotages each conjunct
//! separately rather than testing one unclean state.
//!
//! # Step 69's four arms, and the one thing they do differently
//!
//! `_active_merges` and its `MERGE UNDERWAY` line, over a second case
//! table — [`merge_cases`] — because the subject is a different table.
//! Three of the four are the shapes above with the reference swapped:
//! the read invoked and byte-diffed, the key set asked for rather than
//! assumed, and the renderer compared.
//!
//! The fourth is the one worth reading the file for.
//! `ORDER BY datetime(started_at)` has **no tie-break**, so upstream's
//! order inside a tie group is whatever SQLite's sorter emitted and SQL
//! promises nothing about it. A byte-diff over a tied case would report
//! agreement or disagreement about luck, so the cases that tie are
//! excluded from the two byte-diffs by a declared `total_order` flag —
//! itself asserted against the rows, not trusted — and go instead to
//! [`the_tie_break_is_confined_to_the_rows_datetime_leaves_tied`], which
//! compares the three things upstream *does* promise. That is
//! `tree_parity.rs`'s shape for `find_retired_edit_checkouts`, reused
//! rather than reinvented.
//!
//! And the renderer's reference side is **upstream's own `print`
//! statement, sliced out of `cli/commands/vcs.py` and executed** — the
//! loop is a closure inside `VCSCommands.status` and cannot be called,
//! so the alternative was a Rust assertion written from a reading of
//! the f-string. This tree has paid for that alternative twice: `file
//! retype`'s three wrong *descriptions* of correctly transcribed
//! patterns, and this file's own nine-of-ten `KEYS`.
//!
//! # What this does not check
//!
//! * **The rendering**, except for one line of it. `_human`'s headings,
//!   blank lines and the `  staged    ` column are not ported, so
//!   nothing here compares them; the five lists are what those headings
//!   print *from*. The merge loop is the exception since step 69, and
//!   it is byte-diffed against upstream's own statement.
//! * **The checkout header.** `kind`, `owned_by_me`,
//!   `edit_session_started` and `_status_tree_mismatch` are three
//!   resolutions of two different `Purpose`s, and none of them is here.
//! * **The refresh.** `get_status` reads `vcs_working_state` and never
//!   writes it. The command refreshes first; that is step 57's plan and
//!   is still a plan.
//! * **Cross-backend agreement for `vcs_merges`.** Every arm here is
//!   SQLite on both sides. The table holds 0 live rows, so the state
//!   digest compares 0 against 0 and `sweep-pg` has no command to
//!   drive — see the README's step 69 for the by-hand `psql` comparison
//!   that stands in for it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// The scratch-root registry, so two arms cannot claim one directory and
// delete each other's database mid-`executescript` — step 57's race.
// `#[path]` rather than an import because `scratch` is `pub(crate)` test
// support in `templedb-db`; this target is in the same crate's `tests/`
// directory, so the trick reaches it where it would not reach the CLI
// crate. That is why this file needs no `scratch_check::EXEMPT` entry
// and `staged_parity.rs` and `message_parity.rs` do.
#[path = "../src/scratch.rs"]
mod scratch;

/// The reference interpreter and its `PYTHONPATH`, read out of the
/// `templedb` launcher.
///
/// Not `python3` from PATH, and the reason is step 39's measurement:
/// the launcher execs CPython 3.13.15 while the dev shell has 3.14.7.
/// Nothing in *this* oracle is known to differ between them, which is
/// exactly why the launcher is still the right source — the two reasons
/// to read it are that the version question has already cost this
/// project a day once, and that the package the script imports is the
/// one the launcher's `PYTHONPATH` names. Taking the interpreter from
/// PATH and the package from the launcher would be a combination
/// nothing ships.
fn reference_runtime() -> (String, String) {
    let which = Command::new("sh")
        .arg("-c")
        .arg("command -v templedb")
        .output()
        .expect("sh must be available");
    assert!(
        which.status.success(),
        "the Python `templedb` must be on PATH: it owns the `services.vcs_service` \
         this test diffs against"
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

/// The generated schema.
///
/// Ten tables since step 70: the five `get_status` and the `--all`
/// query read, plus `file_types` because `project_files.file_type_id`
/// references it and `projects.active_branch_id` needs a `vcs_branches`
/// to point at, plus `vcs_merges` for `_active_merges`, plus `checkouts`
/// and `edit_sessions` for the checkout header.
///
/// `checkouts` carries `UNIQUE(project_id, checkout_path)` because the
/// live table does, and the header cases lean on it: two rows naming one
/// directory is a state `create_or_update`'s `ON CONFLICT` makes
/// impossible, so a case that spelled it would be asking the reference
/// about a database upstream cannot hold. `edit_sessions` carries
/// `UNIQUE(project_id)` for the same reason and a sharper one — see the
/// subset DDL.
///
/// `vcs_merges` is the one table here whose live `CHECK` is reproduced,
/// and the reason is the direction this file's own warning points: the
/// live column constrains `status` to four values, so a laxer
/// declaration would let a case insert a fifth and the reference would
/// then be answering about a database upstream cannot have. The four
/// values are also the filter's whole subject — two in, two out — so a
/// case that could spell a fifth would be testing nothing real.
///
/// A subset of the live schema and checked as one — `schema_subset.rs`
/// walks every `CREATE TABLE` in this tree and compares its columns
/// against `~/.local/share/templedb/templedb.sqlite`. That check is the
/// reason `vcs_sessions.author` is `NOT NULL` here: it is `NOT NULL`
/// live, and a generated column that is laxer than the live one lets a
/// case insert a row upstream could not hold, which makes the reference
/// answer a question about a database that does not exist. The direction
/// that file's header warns about.
const STATUS_SCHEMA: &str = "
CREATE TABLE projects (
    id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT,
    -- Step 70, and the first column here that arrived because the
    -- reference *constructs* something rather than because a query
    -- selects it: `SyncManager.__init__` reads `SELECT id, slug,
    -- repo_url FROM projects`, so every header mode below would have
    -- died with `no such column` before reaching its subject. That is
    -- the cascade `tree_parity.rs`' header warns about — an
    -- `OperationalError` exits 1 with an empty stdout, and an oracle
    -- that checks the exit code first blames the port.
    repo_url TEXT,
    active_branch_id INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE checkouts (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    checkout_path TEXT NOT NULL, branch_name TEXT, checkout_at TEXT,
    last_sync_at TEXT, is_active INTEGER DEFAULT 1, kind TEXT,
    session_id INTEGER,
    UNIQUE(project_id, checkout_path));
CREATE TABLE edit_sessions (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    started_at TEXT NOT NULL DEFAULT (datetime('now')),
    hostname TEXT, pid INTEGER, reason TEXT,
    UNIQUE(project_id));
CREATE TABLE file_types (
    id INTEGER PRIMARY KEY, type_name TEXT NOT NULL UNIQUE,
    category TEXT NOT NULL, description TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE project_files (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    file_type_id INTEGER REFERENCES file_types(id),
    file_path TEXT NOT NULL, file_name TEXT, component_name TEXT,
    status TEXT DEFAULT 'active', lines_of_code INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')), edit_mode TEXT,
    UNIQUE(project_id, file_path));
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
CREATE TABLE vcs_working_state (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, branch_id INTEGER NOT NULL,
    file_id INTEGER NOT NULL, content_text TEXT, content_blob BLOB,
    content_hash TEXT, state TEXT NOT NULL DEFAULT 'unmodified',
    last_modified TEXT NOT NULL DEFAULT (datetime('now')),
    staged_by_session_id INTEGER, intent_id INTEGER,
    UNIQUE(project_id, branch_id, file_id));
CREATE TABLE vcs_merges (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    source_branch TEXT NOT NULL, target_branch TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'in_progress'
        CHECK (status IN ('in_progress', 'conflicted', 'completed', 'abandoned')),
    author TEXT, conflict_count INTEGER NOT NULL DEFAULT 0,
    auto_merged_count INTEGER NOT NULL DEFAULT 0,
    started_at TEXT NOT NULL DEFAULT (datetime('now')));
";

/// The reference script.
///
/// Two modes. `status <slug>` drives `VCSService.get_status` and prints
/// its dict; `view <project_id>` runs the `--all` query and groups it.
///
/// The grouping loop is **copied verbatim** from
/// `cli/commands/vcs.py`'s `status`, and that is the one place this
/// harness reproduces upstream rather than invoking it. It has to:
/// those five lines are inline in a CLI method that also refreshes the
/// working state, resolves a checkout and renders twenty lines of
/// output, so calling it would mean porting the command to test the
/// query under it. Named here because an uninvoked copy is weaker
/// evidence than an invoked function, and the copy is the SQL's
/// *consumer* rather than the SQL — the query text above it is
/// upstream's, which is the half that could be wrong.
const PY_STATUS: &str = r#"
import sys
from services.context import ServiceContext
from services.vcs_service import VCSService

mode = sys.argv[1]

# Key order is the comparison's order and is fixed here rather than by
# the dict's iteration, so a reordering upstream shows up as a diff in
# this harness instead of silently reshaping both sides.
#
# Fixing the *order* here is sound. Fixing the *membership* here was
# not, and step 63 is what that cost: this tuple had nine entries
# against a dict with ten, and because both sides print this tuple and
# nothing else, the byte-diff agreed about nine fields and was mute
# about `conflicts`. A port missing a whole list compared identical over
# twelve databases. The `keys` mode below is the fix — the reference is
# asked what its keys are rather than told.
KEYS = ('has_branch', 'branch', 'session_id', 'session_name', 'staged',
        'staged_by_others', 'modified', 'untracked', 'conflicts',
        'pending_session_commits')

if mode == 'status':
    svc = VCSService(ServiceContext())
    st = svc.get_status(sys.argv[2])
    for k in KEYS:
        # `<absent>` and not None: get_status's no-branch early return
        # omits six of these keys rather than nulling them, and the two
        # are different facts about the dict.
        v = st[k] if k in st else '<absent>'
        print("%s=%r" % (k, v))
elif mode == 'keys':
    # Every key the dict actually has, so `KEYS` can be checked against
    # the reference instead of being trusted. One line per key and
    # sorted, because the subject is membership and the order is already
    # pinned by the `status` mode's rendering.
    svc = VCSService(ServiceContext())
    st = svc.get_status(sys.argv[2])
    for k in sorted(st.keys()):
        print(k)
elif mode == 'identity':
    # The two fields the port cannot produce, printed on their own so
    # the no-session arm can compare the other seven and assert these
    # exist rather than diffing a hostname and a clock.
    svc = VCSService(ServiceContext())
    st = svc.get_status(sys.argv[2])
    print("session_id_is_set=%r" % (st.get('session_id') is not None,))
    print("session_name_is_set=%r" % (st.get('session_name') is not None,))
elif mode == 'view':
    from repositories import VCSRepository
    repo = VCSRepository()
    rows = repo.query_all("""
                    SELECT vs.id AS sid, vs.name AS sname, vs.author AS sauthor,
                           vs.ended_at AS sended,
                           pf.file_path
                    FROM vcs_working_state ws
                    JOIN project_files pf ON ws.file_id = pf.id
                    JOIN vcs_sessions vs ON ws.staged_by_session_id = vs.id
                    WHERE ws.project_id = ?
                    ORDER BY vs.id, pf.file_path
                """, (int(sys.argv[2]),))
    grouped = {}
    for r in rows:
        key = r['sid']
        if key not in grouped:
            grouped[key] = {
                'sid': key,
                'name': r['sname'],
                'author': r['sauthor'],
                'ended': r['sended'],
                'files': [],
            }
        grouped[key]['files'].append(r['file_path'])
    for g in list(grouped.values()):
        state = 'ended' if g['ended'] else 'active'
        print("session=%r name=%r author=%r state=%r"
              % (g['sid'], g['name'], g['author'], state))
        for f in g['files']:
            print("  file=%r" % (f,))
elif mode == 'merges':
    # `_active_merges` itself, invoked. It is a method on the CLI
    # command class rather than on the service, so this is the first
    # mode here that instantiates `VCSCommands` — which costs a
    # `ServiceContext`, a `VCSRepository` and nothing else, and reaches
    # the real query, the real `status IN (...)` and the real
    # `ORDER BY datetime(started_at)`.
    #
    # Printed field by field in a fixed order rather than as the dict,
    # for `KEYS`' reason inverted: the dict here is built by upstream's
    # own SELECT list, so its membership is not a hand-written list that
    # could go short. `merge_keys` below asks it for them anyway.
    from cli.commands.vcs import VCSCommands
    for mg in VCSCommands()._active_merges(int(sys.argv[2])):
        print("id=%r status=%r source=%r target=%r author=%r "
              "started=%r conflicts=%r auto=%r"
              % (mg['id'], mg['status'], mg['source_branch'],
                 mg['target_branch'], mg['author'], mg['started_at'],
                 mg['conflict_count'], mg['auto_merged_count']))
elif mode == 'merge_keys':
    # Every key `_active_merges` puts in a row, sorted. The `KEYS`
    # lesson applied to the new read before it can cost anything: the
    # `merges` rendering above names eight fields, and a ninth appearing
    # in upstream's SELECT list would otherwise be printed by neither
    # side.
    from cli.commands.vcs import VCSCommands
    rows = VCSCommands()._active_merges(int(sys.argv[2]))
    if not rows:
        raise SystemExit("this mode needs a case with at least one active merge")
    for k in sorted(rows[0].keys()):
        print(k)
elif mode == 'datetimes':
    # SQLite's own `datetime()`, asked rather than reproduced. This is
    # the only mode here that runs no upstream Python at all, and it is
    # the one that pins `clock::sqlite_datetime` — the function the sort
    # key is, and the one place this port replaces a SQL expression with
    # Rust rather than translating it.
    import sqlite3, os
    c = sqlite3.connect("file:%s?mode=ro" % os.environ['TEMPLEDB_PATH'], uri=True)
    for r in c.execute("SELECT id, started_at, datetime(started_at) "
                       "FROM vcs_merges WHERE project_id = ? ORDER BY id",
                       (int(sys.argv[2]),)):
        print("id=%r raw=%r datetime=%r" % (r[0], r[1], r[2]))
elif mode == 'render':
    # `_human`'s merge loop, **executed out of upstream's own source**.
    #
    # The loop is a closure inside `VCSCommands.status`, so it cannot be
    # called: reaching it means running the whole command, which
    # resolves a checkout, refreshes the working state and prints twenty
    # other lines. So the block is sliced out of `inspect.getsource` and
    # `exec`'d over a `d` holding the real `_active_merges` answer.
    #
    # That is a transcription of nothing. The alternative — asserting
    # the expected line in Rust from a reading of the f-string — is the
    # failure mode this tree has hit twice (`file retype`'s three wrong
    # descriptions, `status_parity`'s own nine-of-ten `KEYS`): a reading
    # can be wrong and a reading cannot tell you so. The slice fails
    # loudly if upstream's shape changes, which is the outcome that
    # should be loud.
    import inspect
    from cli.commands.vcs import VCSCommands
    src = inspect.getsource(VCSCommands.status).splitlines()
    head = None
    for i, line in enumerate(src):
        if line.strip().startswith("for mg in d.get('active_merges')"):
            head = i
            break
    if head is None:
        raise SystemExit(
            "no `for mg in d.get('active_merges')` loop in VCSCommands.status: "
            "upstream's renderer has moved and this mode cannot find it")
    indent = len(src[head]) - len(src[head].lstrip())
    block = [src[head]]
    for line in src[head + 1:]:
        if not line.strip():
            block.append(line)
            continue
        if len(line) - len(line.lstrip()) <= indent:
            break
        block.append(line)
    code = "\n".join(l[indent:] for l in block)
    if 'MERGE UNDERWAY' not in code:
        raise SystemExit("the extracted block is not the merge renderer:\n" + code)
    d = {'active_merges': VCSCommands()._active_merges(int(sys.argv[2]))}
    exec(compile(code, '<cli/commands/vcs.py: _human merge loop>', 'exec'), {'d': d})
elif mode in ('header', 'header_keys', 'header_render', 'human', 'human_all'):
    # The checkout header, step 70.
    #
    # Six of its facts are produced by invocable upstream code —
    # `get_checkout_row`, `get_checkout_path`, `get_edit_session`,
    # `is_writable`, `current_session_id` and `_status_tree_mismatch`
    # are all real methods — and the *glue* holding them together is a
    # dict literal inline in `VCSCommands.status`, exactly like step
    # 69's merge loop. So the glue is **sliced out of upstream's own
    # source and exec'd** rather than transcribed, for step 69's reason:
    # a reading of `bool(row and row.get('session_id') is not None and
    # ...)` can be wrong and cannot tell you so.
    import inspect
    from pathlib import Path
    from cli.commands.vcs import VCSCommands
    from repositories import VCSRepository
    from repositories.checkout_repository import CheckoutRepository
    from sync import SyncManager, is_writable

    def _slice(fn, head_pred, kind):
        """The block starting at `head_pred`, dedented.

        Two shapes: a dict literal, which ends at the closing brace in
        the head's own column, and a suite, which ends at the first
        non-blank line indented no further than the head.
        """
        src = inspect.getsource(fn).splitlines()
        head = None
        for i, line in enumerate(src):
            if head_pred(line.strip()):
                head = i
                break
        if head is None:
            raise SystemExit(
                "no %s block in VCSCommands.status: upstream has moved it "
                "and this mode cannot find it" % kind)
        indent = len(src[head]) - len(src[head].lstrip())
        block = [src[head]]
        for line in src[head + 1:]:
            if not line.strip():
                block.append(line)
                continue
            here = len(line) - len(line.lstrip())
            if kind == 'dict':
                block.append(line)
                if here == indent and line.strip() == '}':
                    break
            else:
                if here <= indent:
                    break
                block.append(line)
        return "\n".join(l[indent:] for l in block)

    pid = int(sys.argv[2])
    project = dict(VCSRepository().query_one(
        "SELECT id, slug FROM projects WHERE id = ?", (pid,)))

    # Upstream's own closure, copied because it is three lines and
    # because what it exists for is the thing it must not do: create a
    # session row. `CheckoutRepository.current_session_id` is the
    # method; `VCSService.get_current_session` is the one that inserts.
    def _current_session_id():
        return CheckoutRepository().current_session_id()

    sync_mgr = SyncManager(project['slug'])
    checkout_row = sync_mgr.get_checkout_row()
    try:
        checkout_path = (Path(checkout_row['checkout_path'])
                         if checkout_row else sync_mgr.get_checkout_path())
    except ValueError as e:
        # `get_checkout_path`'s raise, which `status()` turns into
        # `Failed to get status: <this>` and a non-zero exit. Printed
        # rather than re-raised so the message itself is diffed.
        print("error=%r" % (str(e),))
        raise SystemExit(0)
    edit_session = sync_mgr.get_edit_session()

    checkout_info = None
    if checkout_path.exists():
        writable = is_writable(checkout_path)
        ns = {
            'self': VCSCommands(), 'project': project,
            'checkout_row': checkout_row, 'checkout_path': checkout_path,
            'writable': writable, 'edit_session': edit_session,
            '_current_session_id': _current_session_id, 'Path': Path,
        }
        code = _slice(VCSCommands.status,
                      lambda s: s.startswith('checkout_info = {'),
                      'dict')
        if '"owned_by_me"' not in code or '"status_tree"' not in code:
            raise SystemExit("the extracted block is not the header dict:\n" + code)
        exec(compile(code, '<cli/commands/vcs.py: status checkout_info>', 'exec'), ns)
        checkout_info = ns['checkout_info']

    if mode == 'header':
        if checkout_info is None:
            print("checkout=None")
        else:
            # A fixed order, `KEYS`' reason: a reordering upstream shows
            # up as a diff here rather than silently reshaping both
            # sides. Membership is `header_keys`' job and not this
            # tuple's — step 63's lesson, applied before it can cost
            # anything rather than after.
            for k in ('path', 'writable', 'kind', 'owned_by_me',
                      'edit_session_started', 'status_tree'):
                print("%s=%r" % (k, checkout_info[k]))
    elif mode == 'header_keys':
        if checkout_info is None:
            raise SystemExit("this mode needs a case whose checkout exists")
        for k in sorted(checkout_info.keys()):
            print(k)
    elif mode in ('human', 'human_all'):
        # Step 71: **the whole command below the refresh**, assembled out
        # of three more blocks of upstream's own source.
        #
        # `_human` is not callable and neither is the dict it reads, so
        # both are sliced and `exec`'d — step 69's method, now over the
        # three blocks that remain: the `--all` grouping, the `data`
        # dict and the closure itself. The only things this mode
        # supplies are what `status()` computes above them:
        # `fuzzy_match_project`'s project dict, `get_status`'s answer,
        # the `checkout_info` built above, and the `--all` flag.
        #
        # What is deliberately NOT here is the refresh. Upstream runs
        # `_working_state_staleness` and, on a reason, prints
        # `Detecting changes (...)` and *writes* — so a mode that ran
        # the real command would mutate the generated database between
        # the two sides of the comparison and would print a line this
        # port cannot produce. The refresh is step 57's plan and is
        # still a plan; see `status.rs`' *Why this is not the command*.
        svc = VCSService(ServiceContext())
        status = svc.get_status(project['slug'])
        if not status['has_branch']:
            raise SystemExit(
                "this mode needs a case with a branch: the command refuses "
                "with NO_BRANCH before `_human` is reached, and that refusal "
                "is `the_five_lists_are_cpythons_over_generated_databases`'s "
                "subject rather than this one's")

        ns = {
            'self': VCSCommands(), 'project': project, 'status': status,
            'checkout_info': checkout_info, 'grouped': None,
            'show_all': mode == 'human_all',
        }
        code = _slice(VCSCommands.status,
                      lambda s: s.startswith('if show_all:'), 'suite')
        if 'staged_by_session_id' not in code:
            raise SystemExit("the extracted block is not the --all grouping:\n" + code)
        exec(compile(code, '<cli/commands/vcs.py: status --all grouping>', 'exec'), ns)

        code = _slice(VCSCommands.status,
                      lambda s: s.startswith('data = {'), 'dict')
        if '"all_sessions_view"' not in code or '"clean"' not in code:
            raise SystemExit("the extracted block is not the data dict:\n" + code)
        exec(compile(code, '<cli/commands/vcs.py: status data>', 'exec'), ns)

        code = _slice(VCSCommands.status,
                      lambda s: s.startswith('def _human(d):'), 'suite')
        if 'No changes' not in code:
            raise SystemExit("the extracted block is not _human:\n" + code)
        exec(compile(code, '<cli/commands/vcs.py: _human>', 'exec'), ns)
        ns['_human'](ns['data'])
    else:
        # `_human`'s checkout block, exec'd out of upstream's source for
        # the merge loop's reason. It reads `d['checkout']` and
        # `d['project']` and nothing else.
        if checkout_info is None:
            raise SystemExit("this mode needs a case whose checkout exists")
        code = _slice(VCSCommands.status,
                      lambda s: s.startswith("if d['checkout']:"),
                      'suite')
        if 'Checkout: ' not in code:
            raise SystemExit("the extracted block is not the header renderer:\n" + code)
        d = {'checkout': checkout_info, 'project': project['slug']}
        exec(compile(code, '<cli/commands/vcs.py: _human checkout block>', 'exec'),
             {'d': d})
else:
    raise SystemExit("unknown mode %r" % mode)
"#;

/// One generated case.
struct Case {
    /// Names the scratch root, so it must identify the case.
    name: &'static str,
    /// What the case is for, printed on failure.
    about: &'static str,
    /// SQL appended to [`STATUS_SCHEMA`].
    rows: &'static str,
    /// The project slug and id the case asks about.
    slug: &'static str,
    project_id: i64,
    /// The session to pin, or `None` to let CPython create one.
    session: Option<i64>,
}

/// The scratch root for one (arm, case) pair.
///
/// Keyed on the **arm** as well as the case, which is step 57's lesson
/// and step 58's assertion: `cargo test` threads share a pid, so two
/// arms walking the same case table under a case-keyed name would wipe
/// each other's database. Three arms walk [`cases`] here.
fn root(arm: &str, case: &str) -> PathBuf {
    scratch::claim(
        std::env::temp_dir().join(format!("tdb-status-{}-{arm}-{case}", std::process::id())),
    )
}

/// Materialise a SQL script into a file, using CPython's own `sqlite3`.
///
/// `tree_parity.rs`'s route, and for its reason:
/// [`templedb_db::SqliteStore`] has no create-a-file constructor and
/// should not grow one for a test. `open_ro` is `SQLITE_OPEN_READ_ONLY`
/// deliberately, and widening it so a fixture can be written would
/// spend the guarantee on the one caller that does not need it.
///
/// Plain `sqlite3` and not `db_utils`, so no cr-sqlite extension is
/// loaded and the file holds exactly the seven tables the script
/// creates. The reference opens it through `db_utils` afterwards, which
/// is where that extension's bookkeeping tables would land if it were
/// loaded at all.
const PY_MATERIALISE: &str = r#"
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
c.executescript(sys.stdin.read())
c.commit()
c.close()
"#;

/// Build the case's database and return its path.
fn build(arm: &str, case: &Case) -> PathBuf {
    build_sql(arm, case.name, &sql_for(case))
}

/// [`build`] without a [`Case`], so step 69's merge table can use the
/// same plumbing.
///
/// Extracted rather than copied: the CPython `executescript` route, the
/// scratch-root claim and the stdin-writer thread are the parts a second
/// copy would get subtly wrong, and the only thing the two builders
/// disagree about is which rows go in.
fn build_sql(arm: &str, name: &str, sql: &str) -> PathBuf {
    build_sql_in(&root(arm, name), sql)
}

/// [`build_sql`] into a root the caller has already claimed.
///
/// Step 70 split this out rather than copying it, for the reason the
/// comment above gives about the first split: the header cases need the
/// scratch root *before* they can write their SQL, because the
/// `checkouts` rows name directories inside it. Claiming the root twice
/// is what [`crate::scratch`] panics about, so the claim has to happen
/// once and the two steps have to be separable.
fn build_sql_in(dir: &Path, sql: &str) -> PathBuf {
    use std::io::Write as _;
    std::fs::create_dir_all(dir).expect("the scratch root");
    let db = dir.join("status.sqlite");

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
    let sql = sql.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(sql.as_bytes()));
    let out = child.wait_with_output().unwrap();
    let _ = writer.join().expect("the stdin writer thread panicked");
    assert!(
        out.status.success(),
        "building the case in {dir:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    db
}

/// Run [`PY_STATUS`] against a generated database.
fn run_reference(db: &Path, mode: &str, arg: &str, session: Option<i64>) -> String {
    let (interpreter, pythonpath) = reference_runtime();
    let mut cmd = Command::new(&interpreter);
    cmd.arg("-c")
        .arg(PY_STATUS)
        .arg(mode)
        .arg(arg)
        .env("PYTHONPATH", &pythonpath)
        .env("TEMPLEDB_PATH", db)
        // Both removed, not overwritten. This process inherits whatever
        // the developer's shell exports, and a stray TEMPLEDB_SESSION
        // naming a live session in the *live* database would send the
        // reference down its name branch — which creates a row here and
        // answers about a session this case never built.
        .env_remove("TEMPLEDB_SESSION_ID")
        .env_remove("TEMPLEDB_SESSION")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(id) = session {
        cmd.env("TEMPLEDB_SESSION_ID", id.to_string());
    }
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("cannot run {interpreter}: {e}"));
    assert!(
        out.status.success(),
        "the reference failed on {db:?} ({mode} {arg}):\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The port's `get_status`, in [`PY_STATUS`]'s `status` rendering.
///
/// Python `repr` by hand, because that is what is being diffed: a list
/// of strings is `['a', 'b']`, an empty one `[]`, `True` is capitalised
/// and `None` is `None`. Reproduced rather than approximated for the
/// reason the module doc gives — a normalisation applied to both sides
/// is a comparison that has stopped checking the thing normalised away.
fn port_status(db: &Path, case: &Case) -> String {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    let session = match case.session {
        // Through the real resolver, with the id passed as the explicit
        // pin rather than through the environment: `session::resolve`
        // reads `TEMPLEDB_SESSION_ID` and `cargo test` runs arms in
        // threads of one process, so an env var set here would be set
        // for every other arm at the same time. The pin argument is the
        // same code path from `lookup` down, liveness check included.
        Some(id) => templedb_db::resolve_session(&store, Some(&id.to_string()))
            .expect("the pinned session resolves"),
        None => None,
    };
    let got = templedb_db::get_status(&store, case.project_id, session)
        .expect("the port's own get_status");

    let list = |v: &[String]| {
        if v.is_empty() {
            "[]".to_string()
        } else {
            format!(
                "[{}]",
                v.iter()
                    .map(|s| format!("'{s}'"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    };
    let mut out = String::new();
    match got.lists() {
        None => {
            // Python's early return: `has_branch` False, three empty
            // lists, and six keys simply absent. `staged_by_others` and
            // `conflicts` are two of the absent ones, which is upstream
            // forgetting a list it added later and then doing it again
            // — reproduced because the dict is what the caller sees.
            out.push_str("has_branch=False\n");
            out.push_str("branch='<absent>'\n");
            out.push_str("session_id='<absent>'\n");
            out.push_str("session_name='<absent>'\n");
            out.push_str("staged=[]\n");
            out.push_str("staged_by_others='<absent>'\n");
            out.push_str("modified=[]\n");
            out.push_str("untracked=[]\n");
            out.push_str("conflicts='<absent>'\n");
            out.push_str("pending_session_commits='<absent>'\n");
        }
        Some(l) => {
            out.push_str("has_branch=True\n");
            out.push_str(&format!("branch='{}'\n", l.branch));
            out.push_str(&match l.session_id {
                Some(id) => format!("session_id={id}\n"),
                None => "session_id=None\n".to_string(),
            });
            out.push_str(&match &l.session_name {
                Some(n) => format!("session_name='{n}'\n"),
                None => "session_name=None\n".to_string(),
            });
            out.push_str(&format!("staged={}\n", list(&l.staged)));
            out.push_str(&format!("staged_by_others={}\n", list(&l.staged_by_others)));
            out.push_str(&format!("modified={}\n", list(&l.modified)));
            out.push_str(&format!("untracked={}\n", list(&l.untracked)));
            out.push_str(&format!("conflicts={}\n", list(&l.conflicts)));
            out.push_str(&format!(
                "pending_session_commits={}\n",
                l.pending_session_commits
            ));
        }
    }
    out
}

/// The port's `all_sessions_view`, in [`PY_STATUS`]'s `view` rendering.
fn port_view(db: &Path, project_id: i64) -> String {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    let groups = templedb_db::all_sessions_view(&store, project_id).expect("the port's own view");
    let opt = |v: &Option<String>| match v {
        Some(s) => format!("'{s}'"),
        None => "None".to_string(),
    };
    let mut out = String::new();
    for g in &groups {
        out.push_str(&format!(
            "session={} name={} author={} state='{}'\n",
            g.session_id,
            opt(&g.name),
            opt(&g.author),
            g.state()
        ));
        for f in &g.files {
            out.push_str(&format!("  file='{f}'\n"));
        }
    }
    out
}

/// Rows shared by most cases: one project, one active-and-default
/// branch, nine files and three sessions.
///
/// The ninth file is step 65's and exists for one row of one case —
/// [`cases`]' `every-filter` needed a path on the active branch that
/// nothing else had claimed, because `UNIQUE(project_id, branch_id,
/// file_id)` means a case cannot give one file two states on one
/// branch. It carries no `vcs_working_state` row in any other case, and
/// both queries behind the comparison start `FROM vcs_working_state` —
/// upstream's own `get_status` at `vcs_service.py:1667` and the `--all`
/// grouping copied into [`PY_STATUS`] — so a `project_files` row with
/// no working-state row is inert everywhere it is not used.
const COMMON: &str = "
INSERT INTO file_types (id, type_name, category) VALUES (1, 'rust', 'backend');
INSERT INTO projects (id, slug, name, active_branch_id) VALUES (1, 'gen', 'Gen', 1);
INSERT INTO vcs_branches (id, project_id, branch_name, is_default) VALUES
    (1, 1, 'main', 1), (2, 1, 'topic', 0);
INSERT INTO project_files (id, project_id, file_path, file_type_id, status) VALUES
    (1, 1, 'a-staged.rs', 1, 'active'),
    (2, 1, 'b-both.rs',   1, 'active'),
    (3, 1, 'c-others.rs', 1, 'active'),
    (4, 1, 'd-plain.rs',  1, 'active'),
    (5, 1, 'e-new.rs',    1, 'active'),
    (6, 1, 'f-gone.rs',   1, 'deleted'),
    (7, 1, 'g-quiet.rs',  1, 'active'),
    (8, 1, 'h-branch.rs', 1, 'active'),
    (9, 1, 'i-clash.rs',  1, 'active');
INSERT INTO vcs_sessions (id, name, author, started_at, ended_at) VALUES
    (5, 'mine',   'Zach Abel',    '2026-12-01 09:00:00', NULL),
    (6, 'theirs', 'Someone Else', '2026-12-02 09:00:00', '2026-12-03 10:00:00'),
    (7, NULL,     'Nameless',     '2026-12-03 09:00:00', NULL);
";

/// The case table.
///
/// One case per branch of the five filters, plus the shapes that fall
/// between them and the two the live data cannot be relied on to hold.
/// Fifteen cases, and each one states what would stop failing if it
/// were removed.
///
/// *This comment said "four filters" and "Twelve cases" until step 65
/// recounted it. Both were step 62's figures and both were wrong the
/// moment step 63 added `conflicts` and three cases. The instructive
/// half is the count: [`the_case_names_are_distinct`] **does** assert
/// it, with the message "the case count this file's prose describes",
/// and it was green over the three days this prose said twelve —
/// because the assertion holds a numeral of its own rather than
/// reading the prose, so the two are an unlinked pair and the test
/// pins the half that is already true by construction. The numeral is
/// kept here anyway, because the sentence it anchors is next to the
/// table it counts; what is not claimed is that the test protects it.*
fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "every-filter",
            about: "all five lists non-empty at once, which is the only \
                    arrangement in which a filter applied to the wrong \
                    list still looks plausible",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'modified',5), (2,1,1,2,'added',5), (3,1,1,3,'modified',6),
       (4,1,1,4,'modified',NULL), (5,1,1,5,'added',NULL), (6,1,1,6,'deleted',NULL),
       (7,1,1,7,'unmodified',NULL), (8,1,2,8,'modified',5),
       (9,1,1,9,'conflict',NULL);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "staged-added-is-in-two-lists",
            about: "finding one: `untracked` filters on state alone, so a \
                    staged `added` path is in `staged` and in `untracked`. \
                    Live exposure is 2 rows in one project",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,2,'added',5);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "unstaged-deletion-is-in-none",
            about: "finding two: an unstaged `deleted` row is in no list, so \
                    every list is empty and the command prints `No changes`. \
                    This is `bza` today, generated so it survives the next \
                    refresh",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,6,'deleted',NULL), (2,1,1,7,'unmodified',NULL);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "staged-deletion-is-staged",
            about: "the other half of the pair above: a deletion somebody \
                    staged *is* listed, through `staged` rather than through \
                    a state filter. Without this, a port that dropped \
                    `deleted` rows from the query entirely would pass. \
                    0 live rows on 2026-12-05, like the case below it: all \
                    74 live deletions are unstaged",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,6,'deleted',5);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "conflict-is-the-fifth-list",
            about: "step 63's list, beside the other four so a filter \
                    pointed at the wrong state is visible as a swap \
                    rather than only as an emptiness. 0 live rows hold \
                    `state = 'conflict'` and the column has never held \
                    the value at all — `SELECT DISTINCT state` returns \
                    four of its five on 2026-12-05 — so there is no \
                    sampling route to this case",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'conflict',NULL), (2,1,1,4,'modified',NULL), (3,1,1,5,'added',NULL);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "conflict-only",
            about: "the sharp one, and the reason step 63 is a defect \
                    rather than an omission: one conflict row and nothing \
                    else, so all four of step 62's lists are empty and its \
                    `clean` said `No changes` about a file \
                    `vcs commit-staged` refuses by name. This is the case \
                    a four-list port passes byte-identically",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'conflict',NULL), (2,1,1,7,'unmodified',NULL);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "staged-conflict-is-in-two-lists",
            about: "`conflicts` has no session filter either, so a staged \
                    conflict is in `staged` and in `conflicts` — upstream's \
                    first finding one list further on. Also the only new \
                    case here that produces an `--all` group, which is \
                    what keeps the view arm's non-empty count moving with \
                    the table",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'conflict',5);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "ended-session-still-stages",
            about: "`staged_by_others` includes a session that ended without \
                    committing, which upstream's comment names as the case \
                    the list exists for",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,3,'modified',6);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "unmodified-only",
            about: "2,039 of the live file's 2,252 rows are `unmodified` on \
                    2026-12-08, so this is the common case and it must \
                    produce five empty lists rather than five lists of \
                    everything",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'unmodified',NULL), (2,1,1,2,'unmodified',NULL);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "unmodified-but-staged",
            about: "`staged` has no state filter either, so an `unmodified` \
                    row somebody staged is listed. 0 live rows are in this \
                    state on 2026-12-05, which is why it is generated",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'unmodified',5);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "no-working-state-at-all",
            about: "a project with a branch and no rows: the empty result, \
                    which is 12 of the live file's 26 projects on \
                    2026-12-05 — 14 hold a `vcs_working_state` row",
            rows: "",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "branch-scoping",
            about: "every row on the branch that is *not* active, so the \
                    lists are empty while the table is not — the one case \
                    here whose whole expected answer is five empty lists \
                    over a non-empty table. This `about` read `a \
                    get_status missing its branch_id predicate passes \
                    every case above and fails this one` until it was \
                    sabotage-tested on 2026-12-05, and that was false: \
                    `every-filter` carries `h-branch.rs` on the inactive \
                    branch and fails first, so the missing predicate is \
                    caught twice over. Kept anyway, because the case it \
                    isolates is the one whose *only* subject is the \
                    predicate",
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,2,1,'modified',5), (2,1,2,2,'added',NULL);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "default-branch-fallback",
            about: "`active_branch_id` is NULL, so the branch comes from \
                    `is_default = 1`. 16 of the live file's 26 projects \
                    resolve this way on 2026-12-05, against 10 through \
                    `active_branch_id` — so the fallback is the majority \
                    route and not the exception its name suggests",
            rows: "
UPDATE projects SET active_branch_id = NULL WHERE id = 1;
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'modified',5);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "no-branch-at-all",
            about: "no `active_branch_id` and no default, which is \
                    `get_status`'s early return — the shape that omits six \
                    of its ten keys rather than nulling them. This string \
                    said five until step 63's own sabotage run printed it, \
                    which is the fourth count in this file that was \
                    counted off a dict missing a key",
            rows: "
UPDATE projects SET active_branch_id = NULL WHERE id = 1;
UPDATE vcs_branches SET is_default = 0 WHERE project_id = 1;
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
        Case {
            name: "pending-commits-are-branch-scoped",
            about: "three commits for the pinned session, one of them on the \
                    inactive branch, so the count is 2 and not 3",
            rows: "
INSERT INTO vcs_commits (id, project_id, branch_id, commit_hash, author,
                         commit_message, commit_timestamp, session_id) VALUES
    (1,1,1,'G000000000000001','Zach Abel','one','2026-12-01 10:00:00',5),
    (2,1,1,'G000000000000002','Zach Abel','two','2026-12-01 11:00:00',5),
    (3,1,2,'G000000000000003','Zach Abel','elsewhere','2026-12-01 12:00:00',5),
    (4,1,1,'G000000000000004','Zach Abel','published','2026-12-01 13:00:00',NULL);
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'modified',5);
",
            slug: "gen",
            project_id: 1,
            session: Some(5),
        },
    ]
}

/// The schema, then [`COMMON`], then the case's own rows.
fn sql_for(case: &Case) -> String {
    format!("{STATUS_SCHEMA}{COMMON}{}", case.rows)
}

// --- step 69: `_active_merges` ----------------------------------------

/// One `vcs_merges` row, declared rather than written as SQL.
///
/// Structured because two of the checks below are functions of the
/// corpus and not of the reference: `the_case_names_are_distinct` has to
/// know each case's `started_at` values to verify its `total_order`
/// claim, and the tie-confinement arm has to know which rows tie. Both
/// would otherwise be re-deriving that by parsing the INSERT this file
/// wrote, which is a parser standing between a test and its own
/// fixture.
struct MergeRow {
    id: i64,
    project_id: i64,
    /// One of the four the live `CHECK` allows. The generated schema
    /// reproduces that `CHECK`, so a typo here fails the build of the
    /// case rather than quietly creating a row upstream cannot hold.
    status: &'static str,
    /// `None` is SQL NULL, `Some("")` is the empty string. The renderer
    /// treats them alike — `or '?'` is truthiness — and the two are
    /// different rows, so both are in the corpus.
    author: Option<&'static str>,
    started_at: &'static str,
    conflicts: i64,
    auto: i64,
}

impl MergeRow {
    /// Does the filter keep this row?
    fn active(&self) -> bool {
        self.status == "in_progress" || self.status == "conflicted"
    }

    fn insert(&self) -> String {
        let author = match self.author {
            Some(a) => format!("'{a}'"),
            None => "NULL".to_string(),
        };
        // The branch names are derived from the id rather than varied by
        // hand. They are carried through the read verbatim and printed
        // verbatim, so the byte-diff covers them; what they have to be
        // is distinct from each other and from the target, so a port
        // that swapped the two columns fails.
        format!(
            "INSERT INTO vcs_merges (id, project_id, source_branch, target_branch, \
             status, author, conflict_count, auto_merged_count, started_at) VALUES \
             ({}, {}, 's{}', 'main', '{}', {author}, {}, {}, '{}');\n",
            self.id,
            self.project_id,
            self.id,
            self.status,
            self.conflicts,
            self.auto,
            self.started_at,
        )
    }
}

/// One generated merge case.
struct MergeCase {
    /// Names the scratch root, so it must identify the case.
    name: &'static str,
    /// What the case is for, printed on failure.
    about: &'static str,
    rows: &'static [MergeRow],
    /// The project the arms ask about.
    project_id: i64,
    /// Does `datetime(started_at)` totally order this case's active
    /// rows?
    ///
    /// **The flag that decides which arms may byte-diff it.** Upstream
    /// adds no second sort key, so inside a tie group its order is
    /// whatever its engine returned and SQL does not promise what that
    /// is. A byte-diff over a tied case would therefore be comparing
    /// this port's tie-break against a coincidence, and would report
    /// agreement or disagreement about luck either way. Cases that tie
    /// go to the confinement arm instead, which compares what upstream
    /// *does* promise.
    ///
    /// Asserted against the rows rather than trusted — see
    /// [`the_case_names_are_distinct`].
    total_order: bool,
}

impl MergeCase {
    /// The `started_at` of every row the filter keeps, in id order.
    fn started_ats(&self) -> Vec<&'static str> {
        self.rows
            .iter()
            .filter(|r| r.project_id == self.project_id && r.active())
            .map(|r| r.started_at)
            .collect()
    }

    /// The ids the filter keeps, in id order.
    fn active_ids(&self) -> Vec<i64> {
        self.rows
            .iter()
            .filter(|r| r.project_id == self.project_id && r.active())
            .map(|r| r.id)
            .collect()
    }

    fn sql(&self) -> String {
        let mut sql = format!("{STATUS_SCHEMA}{COMMON}{MERGE_PROJECTS}");
        for row in self.rows {
            sql.push_str(&row.insert());
        }
        sql
    }
}

/// A second project, so the `project_id` filter has something to
/// exclude.
///
/// Its own branch, because `projects.active_branch_id` is a real column
/// here and a project pointing at another project's branch is a state
/// the live database does not hold. Nothing in the merge arms reads the
/// branch; the row is there so the project row is not a lie.
const MERGE_PROJECTS: &str = "
INSERT INTO vcs_branches (id, project_id, branch_name, is_default) VALUES (3, 2, 'main', 1);
INSERT INTO projects (id, slug, name, active_branch_id) VALUES (2, 'gen2', 'Gen Two', 3);
";

/// The merge case table.
///
/// Seven cases. Four are totally ordered and so byte-diffable, three
/// hold ties and go to the confinement arm; the split is the
/// `total_order` field and is asserted rather than described.
fn merge_cases() -> Vec<MergeCase> {
    vec![
        MergeCase {
            name: "no-merges",
            about: "the live answer for all 26 projects, on three counts \
                    now — 0 `vcs_merges` rows of any status on 2026-12-05, \
                    2026-12-12 and 2026-12-13. Empty on both sides, which \
                    is the only case here a harness over live data could \
                    ask",
            rows: &[],
            project_id: 1,
            total_order: true,
        },
        MergeCase {
            name: "four-statuses",
            about: "one row of each value the live CHECK allows, so the \
                    filter has one positive and one negative example of \
                    each half. A predicate spelled `!= 'completed'` keeps \
                    the `abandoned` row and fails here; one spelled \
                    `= 'in_progress'` drops the `conflicted` row and also \
                    fails here",
            rows: &[
                MergeRow {
                    id: 1,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("Zach Abel"),
                    started_at: "2026-12-01 10:00:00",
                    conflicts: 0,
                    auto: 3,
                },
                MergeRow {
                    id: 2,
                    project_id: 1,
                    status: "conflicted",
                    author: Some("Someone Else"),
                    started_at: "2026-12-02 10:00:00",
                    conflicts: 4,
                    auto: 1,
                },
                MergeRow {
                    id: 3,
                    project_id: 1,
                    status: "completed",
                    author: Some("Zach Abel"),
                    started_at: "2026-11-01 10:00:00",
                    conflicts: 0,
                    auto: 9,
                },
                MergeRow {
                    id: 4,
                    project_id: 1,
                    status: "abandoned",
                    author: Some("Zach Abel"),
                    started_at: "2026-11-02 10:00:00",
                    conflicts: 2,
                    auto: 0,
                },
            ],
            project_id: 1,
            total_order: true,
        },
        MergeCase {
            name: "every-stamp-shape",
            about: "the case the ordering is a function of: a `T` \
                    separator, a `+05:00` offset, a bare space and one \
                    unparseable string, arranged so that id order, raw \
                    text order and `datetime()` order are three different \
                    permutations. One unparseable row and not two, so the \
                    NULL group is a single row and the whole order is \
                    total",
            rows: &[
                // Keys: 2026-12-03 10:00:00
                MergeRow {
                    id: 1,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("Zach Abel"),
                    started_at: "2026-12-03 10:00:00",
                    conflicts: 0,
                    auto: 3,
                },
                // 2026-12-01 09:30:00 — text sorts this above 23:00
                MergeRow {
                    id: 2,
                    project_id: 1,
                    status: "conflicted",
                    author: None,
                    started_at: "2026-12-01T09:30:00",
                    conflicts: 4,
                    auto: 1,
                },
                // 2026-12-01 23:00:00
                MergeRow {
                    id: 3,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("Someone"),
                    started_at: "2026-12-01 23:00:00",
                    conflicts: 1,
                    auto: 0,
                },
                // NULL — and the empty author beside it, so both
                // truthiness fallbacks fire on one row
                MergeRow {
                    id: 4,
                    project_id: 1,
                    status: "conflicted",
                    author: Some(""),
                    started_at: "",
                    conflicts: 7,
                    auto: 2,
                },
                // 2026-12-01 04:00:00 — text sorts this below 06:00
                MergeRow {
                    id: 5,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("Someone"),
                    started_at: "2026-12-01 09:00:00+05:00",
                    conflicts: 0,
                    auto: 0,
                },
                // 2026-12-01 06:00:00
                MergeRow {
                    id: 6,
                    project_id: 1,
                    status: "conflicted",
                    author: Some("Someone"),
                    started_at: "2026-12-01 06:00:00",
                    conflicts: 3,
                    auto: 1,
                },
            ],
            project_id: 1,
            total_order: true,
        },
        MergeCase {
            name: "other-projects-merges",
            about: "two projects with merges and the question asked about \
                    the second, so a read missing its `project_id` clause \
                    answers with six rows where three are right — and \
                    answers in an order the right three never produce",
            rows: &[
                MergeRow {
                    id: 1,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("One"),
                    started_at: "2026-12-01 01:00:00",
                    conflicts: 1,
                    auto: 0,
                },
                MergeRow {
                    id: 2,
                    project_id: 1,
                    status: "conflicted",
                    author: Some("One"),
                    started_at: "2026-12-01 02:00:00",
                    conflicts: 2,
                    auto: 0,
                },
                MergeRow {
                    id: 3,
                    project_id: 2,
                    status: "in_progress",
                    author: Some("Two"),
                    started_at: "2026-12-01 03:00:00",
                    conflicts: 3,
                    auto: 0,
                },
                MergeRow {
                    id: 4,
                    project_id: 2,
                    status: "completed",
                    author: Some("Two"),
                    started_at: "2026-12-01 04:00:00",
                    conflicts: 0,
                    auto: 0,
                },
                MergeRow {
                    id: 5,
                    project_id: 2,
                    status: "conflicted",
                    author: None,
                    started_at: "2026-11-30 23:00:00",
                    conflicts: 5,
                    auto: 2,
                },
            ],
            project_id: 2,
            total_order: true,
        },
        MergeCase {
            name: "one-second-three-spellings",
            about: "three rows whose stamps differ and whose keys do not: \
                    `datetime()` truncates, so `12:00:00.750`, \
                    `12:00:00` and `12:00:00Z` are one key. This is the \
                    case that separates the sort key from \
                    `julian_day_ms` — a port keyed on the instant orders \
                    these three and is imposing an order upstream never \
                    computes",
            rows: &[
                MergeRow {
                    id: 1,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("A"),
                    started_at: "2026-12-04 12:00:00",
                    conflicts: 0,
                    auto: 0,
                },
                MergeRow {
                    id: 2,
                    project_id: 1,
                    status: "conflicted",
                    author: Some("B"),
                    started_at: "2026-12-04 12:00:00.750",
                    conflicts: 1,
                    auto: 0,
                },
                MergeRow {
                    id: 3,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("C"),
                    started_at: "2026-12-04T12:00:00Z",
                    conflicts: 2,
                    auto: 0,
                },
            ],
            project_id: 1,
            total_order: false,
        },
        MergeCase {
            name: "two-unreadable-stamps",
            about: "`''` and `'whenever'` are both NULL under \
                    `datetime()`, so they tie *and* they sort ahead of \
                    every real time. Two claims in one case: the NULLs \
                    come first, which SQLite promises, and their order \
                    among themselves, which it does not",
            rows: &[
                MergeRow {
                    id: 1,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("A"),
                    started_at: "0001-01-01 00:00:00",
                    conflicts: 0,
                    auto: 0,
                },
                MergeRow {
                    id: 2,
                    project_id: 1,
                    status: "conflicted",
                    author: Some(""),
                    started_at: "",
                    conflicts: 1,
                    auto: 0,
                },
                MergeRow {
                    id: 3,
                    project_id: 1,
                    status: "in_progress",
                    author: None,
                    started_at: "whenever",
                    conflicts: 2,
                    auto: 0,
                },
            ],
            project_id: 1,
            total_order: false,
        },
        MergeCase {
            name: "three-member-tie-groups",
            about: "two groups of three sharing a key, interleaved by id \
                    with a singleton between them — a pair can come back \
                    in this port's order half the time by accident, which \
                    is `tree_parity`'s reason for three-member groups and \
                    holds here unchanged",
            rows: &[
                MergeRow {
                    id: 1,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("A"),
                    started_at: "2026-12-01 08:00:00",
                    conflicts: 0,
                    auto: 0,
                },
                MergeRow {
                    id: 2,
                    project_id: 1,
                    status: "conflicted",
                    author: Some("B"),
                    started_at: "2026-12-02 08:00:00",
                    conflicts: 1,
                    auto: 0,
                },
                MergeRow {
                    id: 3,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("C"),
                    started_at: "2026-12-01 08:00:00",
                    conflicts: 2,
                    auto: 0,
                },
                MergeRow {
                    id: 4,
                    project_id: 1,
                    status: "conflicted",
                    author: Some("D"),
                    started_at: "2026-12-03 08:00:00",
                    conflicts: 3,
                    auto: 0,
                },
                MergeRow {
                    id: 5,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("E"),
                    started_at: "2026-12-02 08:00:00",
                    conflicts: 4,
                    auto: 0,
                },
                MergeRow {
                    id: 6,
                    project_id: 1,
                    status: "conflicted",
                    author: Some("F"),
                    started_at: "2026-12-01 08:00:00",
                    conflicts: 5,
                    auto: 0,
                },
                MergeRow {
                    id: 7,
                    project_id: 1,
                    status: "in_progress",
                    author: Some("G"),
                    started_at: "2026-12-02 08:00:00",
                    conflicts: 6,
                    auto: 0,
                },
            ],
            project_id: 1,
            total_order: false,
        },
    ]
}

/// The port's `active_merges`, in [`PY_STATUS`]'s `merges` rendering.
///
/// Python `repr` by hand for the three field types that appear — an
/// `int`, a `str` and a `None` — which is `port_status`'s convention and
/// is reproduced for its reason.
fn port_merges(db: &Path, project_id: i64) -> String {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    let merges = templedb_db::active_merges(&store, project_id).expect("the port's own read");
    let opt = |v: &Option<String>| match v {
        Some(s) => format!("'{s}'"),
        None => "None".to_string(),
    };
    let mut out = String::new();
    for m in &merges {
        out.push_str(&format!(
            "id={} status='{}' source='{}' target='{}' author={} \
             started='{}' conflicts={} auto={}\n",
            m.id,
            m.status,
            m.source_branch,
            m.target_branch,
            opt(&m.author),
            m.started_at,
            m.conflict_count,
            m.auto_merged_count
        ));
    }
    out
}

/// The port's ids for a case, in the order it returns them.
fn port_merge_ids(db: &Path, project_id: i64) -> Vec<i64> {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    templedb_db::active_merges(&store, project_id)
        .expect("the port's own read")
        .iter()
        .map(|m| m.id)
        .collect()
}

/// CPython's `merges` output parsed back to `(id, started_at)`.
///
/// The one place this file parses the reference's output rather than
/// diffing it, and it is confined to the two arms whose subject is the
/// *order*: a set comparison and a group sequence cannot be expressed as
/// a byte-diff, because a byte-diff is what they are deliberately not.
/// The fields are read by prefix out of a line this file also wrote, so
/// a shape change fails loudly here rather than silently dropping rows.
fn reference_merge_order(text: &str) -> Vec<(i64, String)> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let id = line
                .strip_prefix("id=")
                .and_then(|r| r.split(' ').next())
                .and_then(|n| n.parse::<i64>().ok())
                .unwrap_or_else(|| panic!("no leading `id=` in {line:?}"));
            let started = line
                .split_once("started='")
                .and_then(|(_, r)| r.split_once('\''))
                .map(|(s, _)| s.to_string())
                .unwrap_or_else(|| panic!("no `started='...'` in {line:?}"));
            (id, started)
        })
        .collect()
}

/// `_active_merges` over the merge cases it totally orders.
///
/// The read step 62 deferred and steps 66, 67 and 68 each repeated the
/// deferral of, measured the way the five lists are: the reference
/// method invoked, both answers rendered as one canonical block, and the
/// two strings diffed.
///
/// **Confined to `total_order` cases on purpose.** Upstream's
/// `ORDER BY datetime(started_at)` has no tie-break, so a byte-diff over
/// a tied case compares this port's `id ASC` against an order SQL does
/// not specify — and would pass or fail on which rows SQLite's sorter
/// happened to emit first. The tied cases go to
/// [`the_tie_break_is_confined_to_the_rows_datetime_leaves_tied`], which
/// compares the part upstream does promise.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_active_merges_are_cpythons_over_generated_databases() {
    let mut checked = 0;
    let mut rows = 0;
    let mut nonempty = 0;
    for case in &merge_cases() {
        if !case.total_order {
            continue;
        }
        let db = build_sql("merges", case.name, &case.sql());
        let want = run_reference(&db, "merges", &case.project_id.to_string(), None);
        let got = port_merges(&db, case.project_id);
        assert_eq!(
            got.trim_end(),
            want.trim_end(),
            "merge case `{}` — {}\n  database: {db:?}",
            case.name,
            case.about
        );
        rows += case.active_ids().len();
        if !got.trim().is_empty() {
            nonempty += 1;
        }
        checked += 1;
    }
    assert!(
        nonempty >= 3,
        "only {nonempty} of {checked} ordered cases produced a merge, so this \
         is mostly comparing emptiness against emptiness"
    );

    // And the eight fields the rendering above names are every field
    // upstream's row has. **Step 63's lesson applied before it can cost
    // anything**: both sides of the diff print one hand-written field
    // list, so a ninth column appearing in upstream's SELECT would be
    // printed by neither and the comparison would stay silent about it —
    // which is exactly how `conflicts` survived twelve byte-identical
    // databases. The list is read out of [`PY_STATUS`]'s own `merges`
    // block rather than restated here, because a restatement is the
    // thing being guarded against.
    let named: Vec<&str> = PY_STATUS
        .split_once("elif mode == 'merges':")
        .expect("the script declares the merges mode")
        .1
        .split("mg['")
        .skip(1)
        .filter_map(|r| r.split_once('\'').map(|(k, _)| k))
        .collect();
    assert!(
        named.contains(&"id") && named.contains(&"auto_merged_count"),
        "the `mg['...']` parse found {named:?}, which does not look like the \
         rendering — the parser, not the dict"
    );
    let keyed = merge_cases()
        .into_iter()
        .find(|c| c.name == "four-statuses")
        .expect("a case with active merges to ask about");
    let db = build_sql("merge-keys", keyed.name, &keyed.sql());
    let keys = run_reference(&db, "merge_keys", &keyed.project_id.to_string(), None);
    let missing: Vec<&str> = keys
        .lines()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .filter(|k| !named.contains(k))
        .collect();
    assert!(
        missing.is_empty(),
        "CPython's `_active_merges` row carries {missing:?}, which the \
         rendering does not name — so neither side prints them and this \
         byte-diff cannot see them. Add them to the `merges` mode, to \
         `ActiveMerge` and to `port_merges`.\n  database: {db:?}"
    );

    println!(
        "{checked} merge cases, _active_merges byte-identical with CPython \
         ({rows} active rows, {nonempty} non-empty); all {} of its row's keys \
         are rendered",
        keys.lines().filter(|l| !l.trim().is_empty()).count()
    );
}

/// `_human`'s merge line, against upstream's own `print`.
///
/// The reference side is the `for mg in d.get('active_merges')` block
/// **sliced out of `cli/commands/vcs.py` and executed**, over the real
/// `_active_merges` answer — see [`PY_STATUS`]'s `render` mode for why
/// that is the available route and why it is better than the obvious
/// one. So this is the renderer diffed against the renderer, not against
/// a reading of it.
///
/// Composed rather than isolated: the port's side is
/// `render_active_merges(active_merges(..))`, which is the order the
/// command would call them in. A failure here after
/// [`the_active_merges_are_cpythons_over_generated_databases`] passes is
/// therefore the renderer, and that separation is the reason the two
/// arms are not one.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_merge_line_is_upstreams_own_print_statement() {
    let mut lines = 0;
    let mut checked = 0;
    for case in &merge_cases() {
        if !case.total_order {
            continue;
        }
        let db = build_sql("render", case.name, &case.sql());
        let want = run_reference(&db, "render", &case.project_id.to_string(), None);
        let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");
        let merges =
            templedb_db::active_merges(&store, case.project_id).expect("the port's own read");
        let got = templedb_db::render_active_merges(&merges).join("\n");
        assert_eq!(
            got.trim_end(),
            want.trim_end(),
            "merge case `{}` — {}\n  database: {db:?}",
            case.name,
            case.about
        );
        lines += merges.len();
        checked += 1;
    }
    assert!(
        lines >= 10,
        "only {lines} MERGE UNDERWAY lines were compared across {checked} cases"
    );
    println!(
        "{checked} merge cases, {lines} MERGE UNDERWAY lines byte-identical with \
         upstream's own print statement"
    );
}

/// The sort key is SQLite's own `datetime()`.
///
/// The claim everything above rests on, asked of SQLite rather than
/// reasoned about: `clock::sqlite_datetime` is this port's replacement
/// for a SQL expression Postgres cannot spell, so if it disagrees with
/// `datetime()` on any stamp then the ordering is wrong on both
/// backends at once and no cross-backend check could see it.
///
/// Over every merge case, tied ones included — the key is a function of
/// one string and has nothing to do with the order the rows come back
/// in. `clock_parity.rs` is the other place this could live and does
/// not, for one reason: the corpus is this file's `started_at` values,
/// and a second copy of them over there would be a corpus that can
/// drift from the cases it is about.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_sort_key_is_sqlites_own_datetime_over_every_generated_stamp() {
    let mut compared = 0;
    let mut null_keys = 0;
    for case in &merge_cases() {
        let db = build_sql("datetimes", case.name, &case.sql());
        let want = run_reference(&db, "datetimes", &case.project_id.to_string(), None);
        for line in want.lines().filter(|l| !l.trim().is_empty()) {
            let raw = line
                .split_once("raw='")
                .and_then(|(_, r)| r.split_once("' datetime="))
                .map(|(s, _)| s.to_string())
                .unwrap_or_else(|| panic!("no `raw='...'` in {line:?}"));
            let theirs = line
                .split_once("datetime=")
                .map(|(_, r)| r.trim().to_string())
                .unwrap_or_else(|| panic!("no `datetime=` in {line:?}"));
            // CPython's `%r` of the column: `None` or a quoted string.
            let mine = match templedb_db::sqlite_datetime(&raw) {
                Some(s) => format!("'{s}'"),
                None => "None".to_string(),
            };
            assert_eq!(
                mine, theirs,
                "`datetime({raw:?})` is {theirs} in SQLite and {mine} in \
                 `clock::sqlite_datetime` — merge case `{}`\n  database: {db:?}",
                case.name
            );
            if theirs == "None" {
                null_keys += 1;
            }
            compared += 1;
        }
    }
    assert!(
        compared >= 25,
        "only {compared} stamps were compared, which is fewer than the corpus holds"
    );
    assert!(
        null_keys >= 3,
        "only {null_keys} stamps were unreadable, so the NULL branch is \
         barely covered"
    );
    println!(
        "{compared} generated stamps through SQLite's own datetime(), \
         {null_keys} of them NULL, all identical with clock::sqlite_datetime"
    );
}

/// The tie-break is confined to the rows `datetime()` leaves tied.
///
/// `tree_parity.rs`'s shape for the same problem, and the same three
/// claims — the one place the two implementations are entitled to
/// disagree, and the claim worth pinning is that it is *only* that
/// place:
///
/// * the two answers hold the same rows, as sets, so the tie-break adds
///   and drops nothing;
/// * the sequence of `datetime(started_at)` **keys** is identical, so
///   the keys upstream does order are still ordered the same way —
///   including the NULL group, which has to be first on both sides;
/// * inside a group this port is `id ASC`, which upstream is not
///   entitled to be.
///
/// Run over **every** merge case rather than only the tied ones: the
/// three claims hold for a totally ordered case too, where they reduce
/// to the byte-diff two arms up. A case with no ties still has to pass
/// them, and a case that gains one later does not quietly leave this
/// arm's coverage.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_tie_break_is_confined_to_the_rows_datetime_leaves_tied() {
    let mut tied_groups = 0;
    let mut checked = 0;
    for case in &merge_cases() {
        let db = build_sql("ties", case.name, &case.sql());
        let theirs = reference_merge_order(&run_reference(
            &db,
            "merges",
            &case.project_id.to_string(),
            None,
        ));
        let mine = port_merge_ids(&db, case.project_id);

        // 1. Same rows.
        let as_set = |v: &[i64]| -> std::collections::BTreeSet<i64> { v.iter().copied().collect() };
        let their_ids: Vec<i64> = theirs.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            as_set(&mine),
            as_set(&their_ids),
            "merge case `{}`: the tie-break changed which merges come back, \
             which it must never do — {mine:?} against {their_ids:?}\n  {}",
            case.name,
            case.about
        );
        assert_eq!(
            mine.len(),
            their_ids.len(),
            "merge case `{}`: {} rows against {}, so one side has a duplicate",
            case.name,
            mine.len(),
            their_ids.len()
        );

        // 2. Same sequence of keys, NULL group included.
        let runs = |keys: Vec<Option<String>>| -> Vec<Option<String>> {
            let mut out: Vec<Option<String>> = Vec::new();
            for k in keys {
                if out.last() != Some(&k) {
                    out.push(k);
                }
            }
            out
        };
        let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");
        let my_keys = runs(
            templedb_db::active_merges(&store, case.project_id)
                .expect("the port's own read")
                .iter()
                .map(|m| templedb_db::sqlite_datetime(&m.started_at))
                .collect(),
        );
        let their_keys = runs(
            theirs
                .iter()
                .map(|(_, s)| templedb_db::sqlite_datetime(s))
                .collect(),
        );
        assert_eq!(
            my_keys, their_keys,
            "merge case `{}`: the keys upstream does order came back in a \
             different sequence, which is not a tie-break but a different \
             sort\n  {}",
            case.name, case.about
        );

        // 3. Inside a group, `id` ascending.
        let mut group: Vec<i64> = Vec::new();
        let mut key: Option<Option<String>> = None;
        let groups_of = templedb_db::active_merges(&store, case.project_id).expect("the read");
        let mut close = |group: &mut Vec<i64>| {
            if group.len() > 1 {
                let mut sorted = group.clone();
                sorted.sort_unstable();
                assert_eq!(
                    *group, sorted,
                    "merge case `{}`: a tie group came back out of id order",
                    case.name
                );
                tied_groups += 1;
            }
            group.clear();
        };
        for m in &groups_of {
            let k = templedb_db::sqlite_datetime(&m.started_at);
            if key.as_ref() != Some(&k) {
                close(&mut group);
                key = Some(k);
            }
            group.push(m.id);
        }
        close(&mut group);
        checked += 1;
    }
    assert!(
        tied_groups >= 4,
        "only {tied_groups} tie groups were found across {checked} cases, so \
         this arm is not exercising the thing it is named for"
    );
    println!(
        "{checked} merge cases: the tie-break touches {tied_groups} groups and \
         nothing else — same rows, same key sequence"
    );
}

/// Case names have to be distinct, or two of them share a scratch root.
///
/// `root` keys on the arm and the case, which stops two *arms* from
/// colliding; two cases with one name collide inside a single arm and
/// the registry's panic is the only thing that would say so. Asserted
/// here so the failure names the duplicate instead.
#[test]
fn the_case_names_are_distinct() {
    let all = cases();
    let mut names: Vec<&str> = all.iter().map(|c| c.name).collect();
    let before = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(before, names.len(), "two cases share a name: {names:?}");
    assert_eq!(before, 15, "the case count this file's prose describes");

    // Step 69's second table, checked here rather than in a test of its
    // own: the subject is the scratch-root namespace and both tables
    // share it. **No count**, and that is deliberate — the `15` above is
    // a numeral this guard holds about prose it does not read, which
    // this README's *An anchor with no claim* is about, and repeating
    // the pattern for a second table would add a second unlinked pair
    // rather than a second check. The arms print how many merge cases
    // they ran.
    let merges = merge_cases();
    let mut merge_names: Vec<&str> = merges.iter().map(|c| c.name).collect();
    let before_merges = merge_names.len();
    merge_names.sort_unstable();
    merge_names.dedup();
    assert_eq!(
        before_merges,
        merge_names.len(),
        "two merge cases share a name: {merge_names:?}"
    );
    // A case claiming a total order and holding a tie would be
    // byte-diffed against an order upstream never promised, which is
    // the one way the arms below could report agreement about luck.
    // Checked here because it is a property of the table and needs no
    // interpreter.
    for case in &merges {
        let mut keys: Vec<Option<String>> = case
            .started_ats()
            .iter()
            .map(|s| templedb_db::sqlite_datetime(s))
            .collect();
        let rows = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(
            case.total_order,
            keys.len() == rows,
            "merge case `{}` says total_order = {} and its {rows} active \
             stamps yield {} distinct `datetime()` keys",
            case.name,
            case.total_order,
            keys.len()
        );
    }
}

/// `KEYS` covers every key `get_status` returns.
///
/// **The check that was missing, and the only one in this file whose
/// subject is the harness.** Both renderings iterate [`PY_STATUS`]'s
/// `KEYS`, so a key absent from that tuple is printed by neither side
/// and the byte-diff is silent about it. Step 62 shipped a nine-entry
/// tuple against a ten-key dict and three arms reported byte-identity
/// over twelve databases while this port had no `conflicts` list at
/// all. Nothing in the comparison could have said so, because the
/// comparison is defined by the tuple.
///
/// So the reference is asked. `keys` prints `sorted(st.keys())` and
/// this fails if any of them is unnamed, which turns the next list
/// upstream adds into a red test instead of a quiet agreement. The
/// precedent is `classify_parity.rs`, which asks CPython for the type
/// table's own name set rather than listing it, and
/// `schema_subset.rs`, which walks the source rather than importing the
/// constants — both for this reason: a check wired to a list checks the
/// list.
///
/// One-directional on purpose. A key in `KEYS` that the dict lacks is
/// the no-branch early return's six, which are a *fact* about
/// `get_status` and are rendered `<absent>`; so the assertion is
/// coverage, not equality. It therefore runs over the branch cases,
/// where the dict is complete.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_rendered_keys_are_every_key_cpython_returns() {
    // `KEYS`, read out of the script rather than restated, so the two
    // cannot drift. Restating them here would make this test agree with
    // a copy of the tuple instead of with the tuple.
    let rendered: Vec<&str> = PY_STATUS
        .split_once("KEYS = (")
        .expect("the script declares KEYS")
        .1
        .split_once(')')
        .expect("the declaration closes")
        .0
        .split(',')
        .map(|s| s.trim().trim_matches('\'').trim())
        .filter(|s| !s.is_empty())
        .collect();
    // A sanity check on the *parser*, deliberately carrying no count.
    // The first draft asserted `rendered.len() == 10` and that was this
    // step's own mistake one level up: a hand-written number in the
    // guard whose purpose is to stop a hand-written list being
    // trusted. It also fired first, so the sabotage run reported a
    // parse length instead of the missing key by name. The predicate
    // is now "the parse found identifiers, including two the dict
    // certainly has" — enough to fail loudly if the tuple is
    // reformatted out from under it, and silent about how many there
    // should be.
    assert!(
        rendered.contains(&"has_branch") && rendered.contains(&"staged"),
        "KEYS parsed as {rendered:?}, which does not look like the tuple — \
         the parser, not the dict"
    );
    assert!(
        rendered
            .iter()
            .all(|k| k.chars().all(|c| c.is_ascii_lowercase() || c == '_')),
        "KEYS parsed as {rendered:?} — quotes or commas left in, so the \
         membership test below would compare decorated strings"
    );

    let mut checked = 0;
    for case in &cases() {
        // The early return has no complete dict to cover.
        if case.name == "no-branch-at-all" {
            continue;
        }
        let db = build("keys", case);
        let want = run_reference(&db, "keys", case.slug, case.session);
        let missing: Vec<&str> = want
            .lines()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .filter(|k| !rendered.contains(k))
            .collect();
        assert!(
            missing.is_empty(),
            "case `{}`: CPython's get_status returns {missing:?}, which \
             `KEYS` does not name — so neither side renders them and the \
             byte-diff cannot see them. Add them to `KEYS`, to \
             `templedb_db::status::Lists` and to `port_status`.\n  database: {db:?}",
            case.name
        );
        checked += 1;
    }
    assert_eq!(checked, 14, "every case with a branch ran");
    println!("{checked} cases: all 10 of CPython's keys are rendered");
}

/// Every case's five lists, against CPython's.
///
/// Four until step 63. This heading is where the shortfall was visible
/// and the arm below is where it was not: the comparison said twelve of
/// twelve byte-identical while one list was missing from both sides of
/// it. See `the_rendered_keys_are_every_key_cpython_returns`.
///
/// *The function was named `the_four_lists_…` until step 65, three days
/// after the doc comment above it was corrected to five — a stale count
/// in the one place `cargo test` prints on every run.*
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_five_lists_are_cpythons_over_generated_databases() {
    let mut checked = 0;
    for case in &cases() {
        let db = build("lists", case);
        let want = run_reference(&db, "status", case.slug, case.session);
        let got = port_status(&db, case);
        assert_eq!(
            got.trim_end(),
            want.trim_end(),
            "case `{}` — {}\n  database: {db:?}",
            case.name,
            case.about
        );
        checked += 1;
    }
    assert_eq!(checked, 15, "every case ran");
    println!("{checked} cases, get_status byte-identical with CPython");
}

/// Every case's `--all` grouping, against CPython's query.
///
/// Runs over the same fifteen cases rather than a table of its own: the
/// grouping is a function of the staged rows, and the cases already vary
/// those across one owner, two owners, an ended owner, none and a second
/// branch. **Six of the fifteen produce no groups at all**, which is
/// the result that would hide a view returning nothing — two of step
/// 63's three cases are among them, because a conflict nobody staged is
/// invisible to a view keyed on `staged_by_session_id`.
///
/// *This sentence said "two of the twelve" from step 62 until step 63
/// measured it, and the true figure at twelve cases was four: the four
/// are `unstaged-deletion-is-in-none`, `unmodified-only`,
/// `no-working-state-at-all` and `no-branch-at-all`, none of which
/// stages anything. The* assertion *below was right — it was already
/// `>= 8`, which is the count — so this is the fourth time in this
/// tree that a guard has been correct while the prose beside it was
/// not, after steps 58, 61 and 62. The number is now printed by the
/// arm on every run, which is the only version of it that cannot go
/// stale.*
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_all_sessions_view_is_cpythons_query() {
    let mut with_groups = 0;
    for case in &cases() {
        let db = build("view", case);
        let want = run_reference(&db, "view", &case.project_id.to_string(), None);
        let got = port_view(&db, case.project_id);
        assert_eq!(
            got.trim_end(),
            want.trim_end(),
            "case `{}` — {}\n  database: {db:?}",
            case.name,
            case.about
        );
        if !got.trim().is_empty() {
            with_groups += 1;
        }
    }
    assert!(
        with_groups >= 9,
        "only {with_groups} of 15 cases produced a group, so this is \
         mostly comparing emptiness against emptiness"
    );
    println!("15 cases, all_sessions_view byte-identical with CPython ({with_groups} non-empty)");
}

/// The claim `status.rs`'s module doc makes about the session it will
/// not create.
///
/// CPython is given **no** session, so it takes step 6 of its resolution
/// and inserts a row. The port is given `None`. The eight fields that
/// are not the identity must agree; the two that are must be *set* on
/// CPython's side and absent on the port's, which is the whole cost of
/// *resolve never, accept always* on this command.
///
/// Each arm gets its own database because this is the one test whose
/// reference writes. A shared file would leave a session row behind for
/// whichever case ran next, and the next case's `staged_by_others` would
/// be about a session nothing generated.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_no_session_answer_is_a_fresh_sessions_answer() {
    let identity = ["session_id", "session_name"];
    let mut compared = 0;
    for case in &cases() {
        let db = build("fresh", case);
        // No pin on either side.
        let want = run_reference(&db, "status", case.slug, None);
        let none = Case {
            session: None,
            name: case.name,
            about: case.about,
            rows: case.rows,
            slug: case.slug,
            project_id: case.project_id,
        };
        let got = port_status(&db, &none);

        let strip = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|l| !identity.iter().any(|k| l.starts_with(&format!("{k}="))))
                .map(str::to_string)
                .collect()
        };
        assert_eq!(
            strip(&got),
            strip(&want),
            "case `{}` — a session CPython just created answers as no session \
             does, in every field but the two identity ones.\n  {}\n  database: {db:?}",
            case.name,
            case.about
        );

        // And the two excluded fields are excluded for a reason, not
        // because they happen to agree: CPython has them and the port
        // does not. Without this the `strip` above would also pass if
        // the reference had printed `None` for both, which is the
        // outcome that would mean it had stopped creating.
        if case.name != "no-branch-at-all" {
            let set = run_reference(&db, "identity", case.slug, None);
            assert_eq!(
                set.trim(),
                "session_id_is_set=True\nsession_name_is_set=True",
                "case `{}`: the reference is expected to have created a session",
                case.name
            );
            assert!(
                got.contains("session_id=None"),
                "case `{}`: the port must not have one",
                case.name
            );
        }
        compared += 1;
    }
    assert_eq!(compared, 15, "every case ran");
    println!(
        "{compared} cases: the refusal to create a session costs the identity and nothing else"
    );
}

// --- step 70: the checkout header -------------------------------------

/// One `checkouts` row, with its path **relative to the case's tree**.
///
/// Relative because the absolute path is not knowable when the table is
/// declared: it holds the scratch root, which is per (arm, case) and
/// which `scratch::claim` hands out once. A row naming something outside
/// the tree would be a row naming a path the case does not control, and
/// the cases that need an absent directory name one inside it that was
/// simply never created.
struct CheckoutRow {
    id: i64,
    /// Joined to the case's tree root. Never absolute.
    path: &'static str,
    /// migration 113's three, or `None` for a NULL column — the row
    /// shape the renderer's `unclassified` arm names as "pre-migration
    /// 113".
    kind: Option<&'static str>,
    session_id: Option<i64>,
    /// `ORDER BY checkout_at DESC` decides which row resolution sees
    /// first, so every case states it rather than leaving two rows tied.
    checkout_at: &'static str,
}

/// One header case: a tree to build and the rows that point into it.
struct HeaderCase {
    /// Names the scratch root, so it must identify the case.
    name: &'static str,
    /// What the case is for, printed on failure.
    about: &'static str,
    /// Directories to create, relative to the tree root, with the mode
    /// to leave them at. Applied **after** everything else is created,
    /// because a read-only directory cannot be written into — so a case
    /// that needs one keeps it empty.
    dirs: &'static [(&'static str, u32)],
    /// `(link, target)`, both relative to the tree root. A target that
    /// no `dirs` entry creates is a dangling link.
    links: &'static [(&'static str, &'static str)],
    /// Regular files, relative to the tree root, with their mode.
    files: &'static [(&'static str, u32)],
    rows: &'static [CheckoutRow],
    /// `projects.repo_url`, relative to the tree root when it is a path.
    /// A value holding `://` is passed through literally, which is the
    /// one shape `checkout_root` refuses to treat as a directory.
    repo_url: Option<&'static str>,
    /// `edit_sessions.started_at`, when the case has a row at all.
    edit_started: Option<&'static str>,
    /// `TEMPLEDB_SESSION_ID` for both sides.
    session: Option<i64>,
    /// Does this case produce a header? `false` means either upstream's
    /// `ValueError` or a resolved path that is not there, and the arms
    /// that render take only the cases where it is `true`.
    has_header: bool,
}

impl HeaderCase {
    /// Build the case's tree under `dir` and return its root.
    fn tree(&self, dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let root = dir.join("tree");
        std::fs::create_dir_all(&root).expect("the tree root");
        for (rel, _) in self.dirs {
            std::fs::create_dir_all(root.join(rel)).expect("a case directory");
        }
        for (rel, mode) in self.files {
            let f = root.join(rel);
            if let Some(p) = f.parent() {
                std::fs::create_dir_all(p).expect("a file's parent");
            }
            std::fs::write(&f, b"x").expect("a case file");
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(*mode))
                .expect("the file's mode");
        }
        for (link, target) in self.links {
            let l = root.join(link);
            // The link's *parent*, which `dirs` does not list: the one
            // case that needs a link puts it where an edit workspace
            // would live, several levels down.
            if let Some(p) = l.parent() {
                std::fs::create_dir_all(p).expect("a symlink's parent");
            }
            std::os::unix::fs::symlink(root.join(target), &l).expect("a case symlink");
        }
        // Modes last, so a 0o555 directory is still writable while the
        // rest of the tree is going in.
        for (rel, mode) in self.dirs {
            std::fs::set_permissions(root.join(rel), std::fs::Permissions::from_mode(*mode))
                .expect("the directory's mode");
        }
        root
    }

    /// The absolute path a row or `repo_url` names.
    fn at(root: &Path, rel: &str) -> String {
        root.join(rel).to_str().expect("utf-8 paths").to_string()
    }

    fn sql(&self, root: &Path) -> String {
        let q = |s: &str| s.replace('\'', "''");
        let mut sql = format!("{STATUS_SCHEMA}{COMMON}");
        if let Some(url) = self.repo_url {
            let value = if url.contains("://") {
                url.to_string()
            } else {
                Self::at(root, url)
            };
            sql.push_str(&format!(
                "UPDATE projects SET repo_url = '{}' WHERE id = 1;\n",
                q(&value)
            ));
        }
        for r in self.rows {
            sql.push_str(&format!(
                "INSERT INTO checkouts (id, project_id, checkout_path, branch_name, \
                 checkout_at, is_active, kind, session_id) VALUES \
                 ({}, 1, '{}', 'main', '{}', 1, {}, {});\n",
                r.id,
                q(&Self::at(root, r.path)),
                r.checkout_at,
                match r.kind {
                    Some(k) => format!("'{k}'"),
                    None => "NULL".to_string(),
                },
                match r.session_id {
                    Some(s) => s.to_string(),
                    None => "NULL".to_string(),
                },
            ));
        }
        if let Some(started) = self.edit_started {
            sql.push_str(&format!(
                "INSERT INTO edit_sessions (id, project_id, started_at, hostname, pid, reason) \
                 VALUES (70, 1, '{started}', 'bza', 4242, NULL);\n"
            ));
        }
        sql
    }
}

/// The header case table.
///
/// Fourteen cases, twelve of which produce a header. Every role word
/// the renderer can print, both access words, both ways `owned_by_me`
/// can be false, the two outcomes that are not a header at all, and the
/// shapes `status_tree_mismatch`'s comparison turns on.
///
/// Project 1 and slug `gen` throughout, from [`COMMON`] — the subject
/// here is resolution over `checkouts`, and a second project would only
/// re-test the `WHERE`.
fn header_cases() -> Vec<HeaderCase> {
    const CANON: &str = ".config/templedb/checkouts/gen";
    const WORK: &str = ".config/templedb/edit-workspaces/gen/s";
    vec![
        HeaderCase {
            name: "canonical-writable",
            about: "the published tree at mode 755, which is what \
                    `publish` leaves and what 8 of the 21 active live \
                    rows are, counted 2026-12-13. Two lines: the header \
                    and the warning that the next materialise overwrites \
                    them",
            dirs: &[(CANON, 0o755)],
            links: &[],
            files: &[],
            rows: &[CheckoutRow {
                id: 1,
                path: CANON,
                kind: Some("canonical"),
                session_id: None,
                checkout_at: "2026-12-01 10:00:00",
            }],
            repo_url: None,
            edit_started: None,
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "canonical-read-only",
            about: "the same row with the owner write bit cleared, which \
                    is the only way to reach the `read-only` word through \
                    a directory. Upstream's own comment says the \
                    canonical tree is mode 755 in practice, so this is \
                    the word that live data cannot produce",
            dirs: &[(CANON, 0o555)],
            links: &[],
            files: &[],
            rows: &[CheckoutRow {
                id: 1,
                path: CANON,
                kind: Some("canonical"),
                session_id: None,
                checkout_at: "2026-12-01 10:00:00",
            }],
            repo_url: None,
            edit_started: None,
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "adopted-edit",
            about: "an edit workspace nobody owns, beside a canonical \
                    tree. EDIT adopts it and SCAN refuses it, so this is \
                    the mismatch — the shape upstream's comment \
                    attributes fourteen files reading as `No changes` to, \
                    and the reason `status_tree` exists",
            dirs: &[(CANON, 0o755), (WORK, 0o755)],
            links: &[],
            files: &[],
            rows: &[
                CheckoutRow {
                    id: 2,
                    path: WORK,
                    kind: Some("edit"),
                    session_id: None,
                    checkout_at: "2026-12-02 10:00:00",
                },
                CheckoutRow {
                    id: 1,
                    path: CANON,
                    kind: Some("canonical"),
                    session_id: None,
                    checkout_at: "2026-12-01 10:00:00",
                },
            ],
            repo_url: None,
            edit_started: None,
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "owned-edit",
            about: "the ordinary case: session 5 owns the workspace, so \
                    both purposes resolve to it and there is nothing to \
                    disclaim. One line, and the only case whose role word \
                    is `your edit workspace`",
            dirs: &[(CANON, 0o755), (WORK, 0o755)],
            links: &[],
            files: &[],
            rows: &[
                CheckoutRow {
                    id: 2,
                    path: WORK,
                    kind: Some("edit"),
                    session_id: Some(5),
                    checkout_at: "2026-12-02 10:00:00",
                },
                CheckoutRow {
                    id: 1,
                    path: CANON,
                    kind: Some("canonical"),
                    session_id: None,
                    checkout_at: "2026-12-01 10:00:00",
                },
            ],
            repo_url: None,
            edit_started: None,
            session: Some(5),
            has_header: true,
        },
        HeaderCase {
            name: "owned-by-someone-else",
            about: "session 6 owns the workspace and has ENDED, so EDIT \
                    adopts it while this caller is session 5. \
                    `owned_by_me` is false for the other reason — a \
                    non-NULL owner that is not mine — and a port \
                    comparing `Option` to `Option` without the \
                    `is not None` conjunct still gets this one right, \
                    which is why the case below exists too",
            dirs: &[(CANON, 0o755), (WORK, 0o755)],
            links: &[],
            files: &[],
            rows: &[
                CheckoutRow {
                    id: 2,
                    path: WORK,
                    kind: Some("edit"),
                    session_id: Some(6),
                    checkout_at: "2026-12-02 10:00:00",
                },
                CheckoutRow {
                    id: 1,
                    path: CANON,
                    kind: Some("canonical"),
                    session_id: None,
                    checkout_at: "2026-12-01 10:00:00",
                },
            ],
            repo_url: None,
            edit_started: None,
            session: Some(5),
            has_header: true,
        },
        HeaderCase {
            name: "null-owner-no-session",
            about: "a NULL owner and a caller with no session, which is \
                    the conjunct `session_id is not None` exists for: \
                    `None == None` is True in Python and \
                    `Option<i64> == Option<i64>` is true in Rust, so \
                    dropping it in either language calls every unowned \
                    workspace yours. It is also the live majority — \
                    `templedb edit` leaves the column NULL, and 12 of \
                    the 21 active rows carry no owner on 2026-12-13",
            dirs: &[(WORK, 0o755)],
            links: &[],
            files: &[],
            rows: &[CheckoutRow {
                id: 2,
                path: WORK,
                kind: Some("edit"),
                session_id: None,
                checkout_at: "2026-12-02 10:00:00",
            }],
            repo_url: None,
            edit_started: None,
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "scratch-last-resort",
            about: "a `scratch` row is never resolved TO by kind, and it \
                    still wins `(extant(rows) or rows)[0]` when it is the \
                    only extant row. The one route to the `scratch tree` \
                    role word",
            dirs: &[("throwaway", 0o755)],
            links: &[],
            files: &[],
            rows: &[CheckoutRow {
                id: 3,
                path: "throwaway",
                kind: Some("scratch"),
                session_id: None,
                checkout_at: "2026-12-03 10:00:00",
            }],
            repo_url: None,
            edit_started: None,
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "null-kind",
            about: "a row migration 113 never classified. Upstream \
                    compares `kind` with `==`, so NULL matches no bucket \
                    and falls through to `unclassified` — which is why \
                    `CheckoutInfo::kind` is an `Option<String>` and not \
                    the three-variant enum this crate already has",
            dirs: &[("unlabelled", 0o755)],
            links: &[],
            files: &[],
            rows: &[CheckoutRow {
                id: 4,
                path: "unlabelled",
                kind: None,
                session_id: None,
                checkout_at: "2026-12-04 10:00:00",
            }],
            repo_url: None,
            edit_started: None,
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "repo-url-fallback",
            about: "no active `checkouts` row at all, which is 16 of the \
                    25 live projects, counted 2026-12-13. The path comes \
                    from `repo_url`, so there is \
                    no row to read a `kind` from and the header says \
                    `unclassified` for a tree that certainly exists — the \
                    second half of upstream's comment on that arm, and \
                    the reachable half",
            dirs: &[("imported", 0o755)],
            links: &[],
            files: &[],
            rows: &[],
            repo_url: Some("imported"),
            edit_started: None,
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "a-file-and-not-a-tree",
            about: "a row whose path is a regular file. `isdir` keeps it \
                    out of every selective arm, the last-resort arm has \
                    no predicate, and `Path.exists()` passes it — so this \
                    is the only case that reaches `is_writable`'s \
                    `os.access` branch, where the owner-bit shortcut \
                    would answer differently",
            dirs: &[],
            links: &[],
            files: &[("not-a-tree", 0o444)],
            rows: &[CheckoutRow {
                id: 5,
                path: "not-a-tree",
                kind: Some("canonical"),
                session_id: None,
                checkout_at: "2026-12-05 10:00:00",
            }],
            repo_url: None,
            edit_started: None,
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "one-tree-two-names",
            about: "the edit row is a SYMLINK to the canonical tree, so \
                    EDIT and SCAN resolve two different strings naming \
                    one inode. `Path.resolve()` says they agree and raw \
                    string equality does not — a port comparing the \
                    columns prints the disclaimer on a project that has \
                    nothing to disclaim",
            dirs: &[(CANON, 0o755)],
            links: &[(WORK, CANON)],
            files: &[],
            rows: &[
                CheckoutRow {
                    id: 2,
                    path: WORK,
                    kind: Some("edit"),
                    session_id: None,
                    checkout_at: "2026-12-02 10:00:00",
                },
                CheckoutRow {
                    id: 1,
                    path: CANON,
                    kind: Some("canonical"),
                    session_id: None,
                    checkout_at: "2026-12-01 10:00:00",
                },
            ],
            repo_url: None,
            edit_started: None,
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "with-an-edit-session",
            about: "the only case carrying an `edit_sessions` row, and so \
                    the only one whose `edit_session_started` is not \
                    None. `_human` prints it nowhere — it reaches a user \
                    through `--json` alone — which is exactly why a \
                    byte-diff of the rendered lines could not have caught \
                    a port that dropped it",
            dirs: &[(CANON, 0o755)],
            links: &[],
            files: &[],
            rows: &[CheckoutRow {
                id: 1,
                path: CANON,
                kind: Some("canonical"),
                session_id: None,
                checkout_at: "2026-12-01 10:00:00",
            }],
            repo_url: None,
            edit_started: Some("2026-12-10 08:15:00"),
            session: None,
            has_header: true,
        },
        HeaderCase {
            name: "nothing-resolves",
            about: "no row and a `repo_url` carrying `://`, which is \
                    `neko-lan-host`'s live shape and 12 of the 25 \
                    projects' on 2026-12-13. Upstream RAISES here \
                    and `status()`'s `except Exception` makes it a \
                    non-zero exit — not the same outcome as the case \
                    below, which prints its lists with no header",
            dirs: &[],
            links: &[],
            files: &[],
            rows: &[],
            repo_url: Some("templedb://gen"),
            edit_started: None,
            session: None,
            has_header: false,
        },
        HeaderCase {
            name: "the-tree-is-gone",
            about: "a row whose directory was removed. The last-resort \
                    arm returns it anyway — `(extant(rows) or rows)[0]` \
                    — and `Path.exists()` then fails, so there is no \
                    header and no error either",
            dirs: &[],
            links: &[],
            files: &[],
            rows: &[CheckoutRow {
                id: 6,
                path: "removed",
                kind: Some("canonical"),
                session_id: None,
                checkout_at: "2026-12-06 10:00:00",
            }],
            repo_url: None,
            edit_started: None,
            session: None,
            has_header: false,
        },
    ]
}

/// Build one header case: claim a root, lay out the tree, write the
/// database.
///
/// One claim, which is why [`build_sql_in`] exists: the SQL names
/// directories inside the root, so the root has to be known before the
/// SQL can be written, and `scratch::claim` panics on a second claim of
/// the same path.
fn build_header(arm: &str, case: &HeaderCase) -> (PathBuf, PathBuf) {
    let dir = root(arm, case.name);
    std::fs::create_dir_all(&dir).expect("the scratch root");
    let tree = case.tree(&dir);
    let db = build_sql_in(&dir, &case.sql(&tree));
    (db, tree)
}

/// The port's checkout header, in the reference's `header` rendering.
///
/// The five reads a `templedb-rs vcs status` would do, in the order it
/// would do them. `current_session` is driven by an explicit env closure
/// rather than by the process environment, for [`port_status`]' reason:
/// `cargo test` runs arms as threads of one process, so a real
/// `set_var` would be set for every other arm at the same time.
fn port_header(db: &Path, case: &HeaderCase) -> String {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    let pinned = case.session.map(|id| id.to_string());
    let env = |name: &str| {
        if name == templedb_db::SESSION_ID_ENV {
            pinned.clone()
        } else {
            None
        }
    };
    let session =
        templedb_db::current_checkout_session(&store, &env).expect("the session resolves");
    let rows = templedb_db::active_checkouts(&store, 1).expect("the active rows");
    let repo = templedb_db::repo_url(&store, 1).expect("the project's repo_url");
    let owners: Vec<i64> = rows.iter().filter_map(|c| c.session_id).collect();
    let live = templedb_db::live_sessions(&store, &owners).expect("which owners are live");
    let edit = templedb_db::edit_session(&store, 1).expect("the edit session");

    match templedb_db::checkout_info(
        "gen",
        &rows,
        repo.as_deref(),
        session,
        edit.as_ref().map(|e| e.started_at.as_str()),
        &|s| live.contains(&s),
    ) {
        // Python `repr` by hand, which is what is being diffed.
        Err(e) => format!("error='{e}'\n"),
        Ok(None) => "checkout=None\n".to_string(),
        Ok(Some(c)) => {
            let opt = |v: &Option<String>| match v {
                Some(s) => format!("'{s}'"),
                None => "None".to_string(),
            };
            format!(
                "path='{}'\nwritable={}\nkind={}\nowned_by_me={}\n\
                 edit_session_started={}\nstatus_tree={}\n",
                c.path,
                if c.writable { "True" } else { "False" },
                opt(&c.kind),
                if c.owned_by_me { "True" } else { "False" },
                opt(&c.edit_session_started),
                opt(&c.status_tree),
            )
        }
    }
}

/// Six facts per case, byte-diffed against upstream's own dict literal.
///
/// The reference builds the dict by `exec`ing the block sliced out of
/// `VCSCommands.status`, so what is compared is upstream's expression
/// and not a reading of it — step 69's method, applied to the half of
/// the header that is arithmetic rather than formatting.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_checkout_header_is_cpythons_over_a_generated_tree() {
    let cases = header_cases();
    let (mut compared, mut headers, mut mismatches) = (0, 0, 0);
    for case in &cases {
        let (db, _tree) = build_header("header", case);
        let want = run_reference(&db, "header", "1", case.session);
        let got = port_header(&db, case);
        assert_eq!(
            want, got,
            "case `{}` ({}) disagrees\n--- cpython\n{want}--- port\n{got}",
            case.name, case.about
        );
        assert_eq!(
            case.has_header,
            !want.starts_with("checkout=None") && !want.starts_with("error="),
            "case `{}` declares has_header = {} and the reference says otherwise",
            case.name,
            case.has_header
        );
        if case.has_header {
            headers += 1;
        }
        if want.contains("status_tree='") {
            mismatches += 1;
        }
        compared += 1;
    }
    assert_eq!(compared, cases.len(), "every case ran");
    println!(
        "{compared} header cases byte-identical, {headers} with a header, \
         {mismatches} reporting a scan-tree mismatch"
    );
}

/// `_human`'s checkout block, run out of upstream's own source.
///
/// The second arm in this file to `exec` a sliced renderer, and for the
/// first one's reason: the block is inside the `_human` closure inside
/// `VCSCommands.status`, so calling it means running the whole command —
/// which resolves a checkout, refreshes the working state and prints
/// twenty other lines. A Rust assertion written from a reading of the
/// f-strings is the alternative this tree has paid for twice.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_header_lines_are_upstreams_own_print_statements() {
    let mut lines = 0;
    let mut rendered = 0;
    for case in header_cases().iter().filter(|c| c.has_header) {
        let (db, _tree) = build_header("render", case);
        let want = run_reference(&db, "header_render", "1", case.session);

        let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");
        let pinned = case.session.map(|id| id.to_string());
        let env = |name: &str| {
            if name == templedb_db::SESSION_ID_ENV {
                pinned.clone()
            } else {
                None
            }
        };
        let session =
            templedb_db::current_checkout_session(&store, &env).expect("the session resolves");
        let rows = templedb_db::active_checkouts(&store, 1).expect("the active rows");
        let repo = templedb_db::repo_url(&store, 1).expect("the project's repo_url");
        let owners: Vec<i64> = rows.iter().filter_map(|c| c.session_id).collect();
        let live = templedb_db::live_sessions(&store, &owners).expect("which owners are live");
        let edit = templedb_db::edit_session(&store, 1).expect("the edit session");
        let info = templedb_db::checkout_info(
            "gen",
            &rows,
            repo.as_deref(),
            session,
            edit.as_ref().map(|e| e.started_at.as_str()),
            &|s| live.contains(&s),
        )
        .expect("this case declares a header")
        .expect("this case declares a header");

        let mut got = String::new();
        for line in templedb_db::render_checkout_header(Some(&info), "gen") {
            got.push_str(&line);
            got.push('\n');
            lines += 1;
        }
        assert_eq!(
            want, got,
            "case `{}` renders differently\n--- cpython\n{want}--- port\n{got}",
            case.name
        );
        rendered += 1;
    }
    println!("{rendered} cases, {lines} rendered lines, byte-identical");
}

/// Every key upstream's dict has is a key both sides print.
///
/// The guard step 63 paid for, aimed at the new read before it can cost
/// anything — and the second table in this file to get one. Both
/// renderings above iterate a six-name tuple, so a seventh key appearing
/// in upstream's dict would be printed by neither side and the byte-diff
/// would be silent about it. That is not hypothetical here:
/// `edit_session_started` is a key `_human` never reads, so the
/// *rendering* arm cannot see it either, and this is the only check that
/// can.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_header_keys_are_every_key_cpython_returns() {
    // The tuple, read out of the script rather than restated, so the two
    // cannot drift. `locate`'s rule applied to a source file instead of
    // to prose: the needle has to name exactly one place, or the parse
    // is reading whichever came first.
    assert_eq!(
        PY_STATUS.matches("for k in (").count(),
        1,
        "the header key tuple is no longer the only `for k in (` in the script"
    );
    let mut rendered: Vec<&str> = PY_STATUS
        .split_once("for k in (")
        .expect("the script declares the header key order")
        .1
        .split_once(')')
        .expect("the tuple closes")
        .0
        .split(',')
        .map(|s| s.trim().trim_matches('\''))
        .filter(|s| !s.is_empty())
        .collect();
    rendered.sort_unstable();
    rendered.dedup();

    let case = header_cases()
        .into_iter()
        .find(|c| c.name == "with-an-edit-session")
        .expect("the case whose every field is populated");
    let (db, _tree) = build_header("header-keys", &case);
    let keys = run_reference(&db, "header_keys", "1", case.session);
    let mut cpython: Vec<&str> = keys
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    cpython.sort_unstable();

    assert_eq!(
        cpython, rendered,
        "the reference's dict and the harness's rendering disagree about \
         which keys exist. A key CPython has and this list lacks is \
         printed by neither side, which is how step 62 agreed about nine \
         of ten fields."
    );
    println!("{} header keys, every one of them rendered", cpython.len());
}

/// The header table's names are distinct, and its `has_header` flags
/// count.
///
/// `root` keys on the arm and the case, so two cases sharing a name
/// collide inside one arm and `scratch::claim`'s panic is the only thing
/// that would say so. No case **count** here, which is step 66's rule
/// and *An anchor with no claim*'s: the numeral in the table's prose is
/// not something a guard can read, and a second unlinked pair is worth
/// less than the arms printing what they ran.
#[test]
fn the_header_case_names_are_distinct() {
    let all = header_cases();
    let mut names: Vec<&str> = all.iter().map(|c| c.name).collect();
    let before = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        before,
        names.len(),
        "two header cases share a name: {names:?}"
    );

    // Both outcomes that are not a header must be represented, or the
    // distinction `checkout_info` draws between an error and an absence
    // is tested by nothing. Asserted as a property of the table rather
    // than as a count of it.
    assert!(
        all.iter().any(|c| !c.has_header),
        "no case reaches the no-header outcomes"
    );
    assert!(
        all.iter().filter(|c| !c.has_header).count() >= 2,
        "both no-header outcomes — the raise and the missing tree — \
         need a case each; they are one line apart upstream"
    );
    // A case declaring a relative path that no `dirs`, `files` or
    // `links` entry creates is how `the-tree-is-gone` works, and a
    // typo elsewhere would silently become the same case. So every row
    // either names something the tree builds or is one of the cases
    // that declares no header.
    for case in &all {
        if !case.has_header {
            continue;
        }
        for r in case.rows {
            let built = case.dirs.iter().any(|(d, _)| *d == r.path)
                || case.files.iter().any(|(f, _)| *f == r.path)
                || case.links.iter().any(|(l, _)| *l == r.path);
            assert!(
                built,
                "header case `{}` points row {} at `{}`, which it never creates — \
                 a case that means to is `the-tree-is-gone`",
                case.name, r.id, r.path
            );
        }
    }
}

// --- step 71: the whole of `_human` -----------------------------------

/// One render case: a tree, the rows that point into it, the working
/// state the lists come from, and whether `--all` is on.
///
/// A fourth case table rather than a fifth field on any of the three
/// above, which is [`merge_cases`]' and [`header_cases`]' own precedent:
/// the subject here is the **composition**, so a case has to be able to
/// declare a checkout, a merge and five lists at once, and none of the
/// three tables can do that. [`CheckoutRow`] is reused verbatim — it is
/// the same table being pointed at the same kind of directory.
struct RenderCase {
    /// Names the scratch root, so it must identify the case.
    name: &'static str,
    /// What the case is for, printed on failure.
    about: &'static str,
    /// Directories to create relative to the tree root, with their mode.
    dirs: &'static [(&'static str, u32)],
    /// `checkouts` rows, paths relative to the tree root. Empty means no
    /// header at all, which is `if d['checkout']:` false.
    checkouts: &'static [CheckoutRow],
    /// `edit_sessions.started_at`, when the case has a row.
    edit_started: Option<&'static str>,
    /// SQL appended after [`COMMON`]: working state, commits, merges.
    rows: &'static str,
    /// `TEMPLEDB_SESSION_ID` for both sides.
    ///
    /// **Never `None` here, and asserted so.** CPython's `get_status`
    /// *creates* a session when nothing matches, and the `Session:` line
    /// prints its id and name — so a case with no session would diff this
    /// port's `None` arm against a row invented at run time. That
    /// divergence has its own arm,
    /// [`the_no_session_answer_is_a_fresh_sessions_answer`], which
    /// compares the eight fields it does not touch; this table's subject
    /// is the rendering and it pins the identity out of the way.
    session: Option<i64>,
    /// `vcs status --all`, which is a different second half rather than
    /// an extra block.
    all: bool,
    /// Does this case print a `Checkout:` line?
    ///
    /// `false` means the row resolves to a directory that is not there,
    /// which is the **only** way `_human` is reached with no header: a
    /// case with no `checkouts` row at all makes `get_checkout_path`
    /// raise, and `status()` turns that into `Failed to get status: ...`
    /// and a non-zero exit before any rendering. The two outcomes are
    /// one line apart upstream and step 70's entry records them; this
    /// field is what stops a case meaning to test the first and quietly
    /// testing neither.
    has_header: bool,
}

impl RenderCase {
    fn tree(&self, dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let root = dir.join("tree");
        std::fs::create_dir_all(&root).expect("the tree root");
        for (rel, _) in self.dirs {
            std::fs::create_dir_all(root.join(rel)).expect("a case directory");
        }
        // Modes last, so a 0o555 directory is still writable while the
        // rest of the tree is going in — [`HeaderCase::tree`]'s reason.
        for (rel, mode) in self.dirs {
            std::fs::set_permissions(root.join(rel), std::fs::Permissions::from_mode(*mode))
                .expect("the directory's mode");
        }
        root
    }

    fn sql(&self, root: &Path) -> String {
        let q = |s: &str| s.replace('\'', "''");
        let mut sql = format!("{STATUS_SCHEMA}{COMMON}{}", self.rows);
        for r in self.checkouts {
            sql.push_str(&format!(
                "INSERT INTO checkouts (id, project_id, checkout_path, branch_name, \
                 checkout_at, is_active, kind, session_id) VALUES \
                 ({}, 1, '{}', 'main', '{}', 1, {}, {});\n",
                r.id,
                q(&HeaderCase::at(root, r.path)),
                r.checkout_at,
                match r.kind {
                    Some(k) => format!("'{k}'"),
                    None => "NULL".to_string(),
                },
                match r.session_id {
                    Some(s) => s.to_string(),
                    None => "NULL".to_string(),
                },
            ));
        }
        if let Some(started) = self.edit_started {
            sql.push_str(&format!(
                "INSERT INTO edit_sessions (id, project_id, started_at, hostname, pid, reason) \
                 VALUES (71, 1, '{started}', 'bza', 4242, NULL);\n"
            ));
        }
        sql
    }
}

/// Every working-state row [`COMMON`]'s files can carry at once, which
/// is [`cases`]' `every-filter` verbatim.
///
/// Shared by the two cases that differ only in `--all`, so the one thing
/// those two compare is the half of `_human` the flag chooses. Copied
/// from `every-filter` rather than invented, because that row set is
/// already known to make all five lists non-empty and a second
/// arrangement would only re-establish it.
const EVERY_LIST: &str = "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'modified',5), (2,1,1,2,'added',5), (3,1,1,3,'modified',6),
       (4,1,1,4,'modified',NULL), (5,1,1,5,'added',NULL), (6,1,1,6,'deleted',NULL),
       (7,1,1,7,'unmodified',NULL), (8,1,2,8,'modified',5),
       (9,1,1,9,'conflict',NULL);
";

/// The render case table.
///
/// One case per terminating path through `_human`, plus the three blocks
/// that compose in above them. Every case states what would stop failing
/// if it were removed, and no count is asserted anywhere — step 66's
/// rule and *An anchor with no claim*'s.
fn render_cases() -> Vec<RenderCase> {
    const CANON: &str = ".config/templedb/checkouts/gen";
    const WORK: &str = ".config/templedb/edit-workspaces/gen/s";
    // A `const` and not a closure, because `checkouts` is a `'static`
    // slice: `&[CANONICAL]` promotes and `&[f(1)]` is a temporary.
    const CANONICAL: CheckoutRow = CheckoutRow {
        id: 1,
        path: CANON,
        kind: Some("canonical"),
        session_id: None,
        checkout_at: "2026-12-01 10:00:00",
    };
    /// The owned edit workspace, beside the canonical tree so that
    /// `Purpose::Edit` has two rows to choose between.
    const OWNED_WORK: CheckoutRow = CheckoutRow {
        id: 2,
        path: WORK,
        kind: Some("edit"),
        session_id: Some(5),
        checkout_at: "2026-12-02 10:00:00",
    };
    /// The same workspace with no owner, which is what `Purpose::Scan`
    /// refuses and `Purpose::Edit` adopts.
    const ADOPTED_WORK: CheckoutRow = CheckoutRow {
        session_id: None,
        ..OWNED_WORK
    };
    vec![
        RenderCase {
            name: "clean-and-canonical",
            about: "the shortest complete output and the only terminating \
                    path with no trailing blank line: branch, a two-line \
                    canonical header, `No changes`. A renderer that \
                    appended the blank line unconditionally differs here \
                    by one byte and nowhere else",
            dirs: &[(CANON, 0o755)],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,7,'unmodified',NULL);
",
            session: Some(5),
            all: false,
            has_header: true,
        },
        RenderCase {
            name: "every-block-default-view",
            about: "all five lists, a pending count, a merge, an owned \
                    edit workspace and a named session at once — the only \
                    arrangement in which a block emitted in the wrong \
                    order still looks plausible line by line. This is the \
                    case the per-block arms of steps 69 and 70 cannot see \
                    at all",
            dirs: &[(CANON, 0o755), (WORK, 0o755)],
            checkouts: &[OWNED_WORK, CANONICAL],
            edit_started: Some("2026-12-02 09:59:00"),
            rows: "
INSERT INTO vcs_commits (id, project_id, branch_id, commit_hash, author,
                         commit_message, commit_timestamp, session_id) VALUES
    (1,1,1,'G000000000000001','Zach Abel','one','2026-12-01 10:00:00',5),
    (2,1,1,'G000000000000002','Zach Abel','two','2026-12-01 11:00:00',5);
INSERT INTO vcs_merges (id, project_id, source_branch, target_branch, status,
                        author, conflict_count, auto_merged_count, started_at) VALUES
    (1,1,'topic','main','conflicted','Zach Abel',2,3,'2026-12-01 09:30:00');
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'modified',5), (2,1,1,2,'added',5), (3,1,1,3,'modified',6),
       (4,1,1,4,'modified',NULL), (5,1,1,5,'added',NULL),
       (9,1,1,9,'conflict',NULL);
",
            session: Some(5),
            all: false,
            has_header: true,
        },
        RenderCase {
            name: "every-list-all-view",
            about: "the same rows as the case below with `--all` off: the \
                    pair is what shows that `--all` is a different second \
                    half and not an extra block. Three of the five lists, \
                    two groups, and `Changes to be committed:` absent \
                    while `staged` is non-empty",
            dirs: &[(CANON, 0o755)],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: EVERY_LIST,
            session: Some(5),
            all: true,
            has_header: true,
        },
        RenderCase {
            name: "every-list-default-view",
            about: "the other half of that pair. Same database, same \
                    session, same tree — only the flag differs, so any \
                    difference between the two outputs is the flag's",
            dirs: &[(CANON, 0o755)],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: EVERY_LIST,
            session: Some(5),
            all: false,
            has_header: true,
        },
        RenderCase {
            name: "all-view-with-nothing-staged",
            about: "`if d.get('all_sessions_view') is not None:` is an \
                    identity test and not a truthiness one, and this is \
                    the case that distinguishes them: nothing is staged \
                    anywhere, so the list is empty and the message is `No \
                    staged files in any session.` A port testing \
                    truthiness falls through and prints `No changes`",
            dirs: &[(CANON, 0o755)],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,4,'modified',NULL);
",
            session: Some(5),
            all: true,
            has_header: true,
        },
        RenderCase {
            name: "all-view-over-a-clean-project",
            about: "the case the first sabotage run proved was missing. \
                    `--all` over a project with **nothing pending at \
                    all**, so the view is empty and `clean` is *true* — \
                    which is the only input on which `if \
                    d.get('all_sessions_view') is not None:` and `if \
                    d['clean']:` disagree about which half runs. Every \
                    other `--all` case here is unclean, so a port \
                    checking `clean` first passed all of them: measured, \
                    0 of 11 `#[ignore]`d arms failed on that sabotage \
                    before this case existed",
            dirs: &[(CANON, 0o755)],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,7,'unmodified',NULL);
",
            session: Some(5),
            all: true,
            has_header: true,
        },
        RenderCase {
            name: "a-session-with-an-empty-name",
            about: "the second case that run proved was missing: `label = \
                    d.get('session_name') or 'unnamed'` is truthiness, so \
                    an empty name renders exactly as a NULL one does, and \
                    no other case here holds one — 0 of the 1,606 live \
                    `vcs_sessions` rows do either, so only a generated \
                    row reaches it. The `UPDATE` is the whole case",
            dirs: &[(CANON, 0o755)],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: "
UPDATE vcs_sessions SET name = '' WHERE id = 5;
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,4,'modified',NULL);
",
            session: Some(5),
            all: false,
            has_header: true,
        },
        RenderCase {
            name: "a-session-whose-id-is-zero",
            about: "the third, and the one that was worth trying rather \
                    than assuming impossible: `if d.get('session_id'):` is \
                    truthiness over an integer, so a session whose id is \
                    **0** prints no `Session:` line at all. \
                    `vcs_sessions.id` is `INTEGER PRIMARY KEY`, so SQLite \
                    assigns from 1 and only an explicit insert produces \
                    one — 0 of 1,606 live rows and `MIN(id)` is 1 — which \
                    is why the row is spelled here. A port testing \
                    `is_some()` prints a line upstream does not",
            dirs: &[(CANON, 0o755)],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: "
INSERT INTO vcs_sessions (id, name, author, started_at, ended_at)
VALUES (0, 'zero', 'Zach Abel', '2026-12-01 08:00:00', NULL);
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'modified',0);
",
            session: Some(0),
            all: false,
            has_header: true,
        },
        RenderCase {
            name: "conflicts-only",
            about: "the unclean project whose only pending state is a \
                    conflict — step 63's case, rendered. Two lines no \
                    other case prints: the `Settle them:` hint with its \
                    four spaces, and the parenthetical under it. Also the \
                    only case proving `clean` is false here, because a \
                    four-conjunct `clean` prints `No changes` and returns",
            dirs: &[(CANON, 0o755)],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,1,'conflict',NULL), (2,1,1,7,'unmodified',NULL);
",
            session: Some(5),
            all: false,
            has_header: true,
        },
        RenderCase {
            name: "staged-by-an-ended-session-only",
            about: "the block upstream's own comment says was unreachable \
                    until `staged_by_others` was added to `clean` — one \
                    file staged by a session that ended without \
                    committing, and nothing else. The last block of the \
                    default view, so a renderer that returned early \
                    anywhere above it prints nothing here",
            dirs: &[(CANON, 0o755)],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,3,'modified',6);
",
            session: Some(5),
            all: false,
            has_header: true,
        },
        RenderCase {
            name: "unnamed-session-adopted-workspace",
            about: "three things at once that no other case has: the \
                    session row whose `name` is NULL, so `or 'unnamed'` \
                    is exercised; an adopted edit workspace at mode 555, \
                    which is the `read-only` word and the three-line \
                    header with the scan-tree disclaimer; and a merge \
                    whose author and stamp are NULL, which is \
                    `render_active_merges`' two fallbacks inside a \
                    composed line",
            dirs: &[(CANON, 0o755), (WORK, 0o555)],
            checkouts: &[ADOPTED_WORK, CANONICAL],
            edit_started: None,
            rows: "
INSERT INTO vcs_merges (id, project_id, source_branch, target_branch, status,
                        author, conflict_count, auto_merged_count, started_at) VALUES
    (1,1,'topic','main','in_progress',NULL,0,0,'2026-12-05 08:00:00');
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,5,'added',NULL);
",
            session: Some(7),
            all: false,
            has_header: true,
        },
        RenderCase {
            name: "the-named-tree-is-gone",
            about: "`if d['checkout']:` false, which proves the rest of \
                    `_human` does not depend on the header: a renderer \
                    printing a blank line for an absent one differs on \
                    the second line. The row exists and its directory \
                    does not, and that shape is forced — a case with *no \
                    row* raises instead, and the command refuses with \
                    `Failed to get status: No active checkout found for \
                    project gen` before `_human` is reached. This `about` \
                    claimed the no-row shape until the arm printed \
                    CPython's refusal beside the port's eight rendered \
                    lines, which is step 70's `checkout_info returns Err \
                    where Ok(None) would be one character shorter` \
                    arriving from the other direction",
            dirs: &[],
            checkouts: &[CANONICAL],
            edit_started: None,
            rows: "
INSERT INTO vcs_working_state (id, project_id, branch_id, file_id, state, staged_by_session_id)
VALUES (1,1,1,4,'modified',NULL), (2,1,1,5,'added',NULL);
",
            session: Some(5),
            all: false,
            has_header: false,
        },
    ]
}

/// Build one render case: claim a root, lay out the tree, write the DB.
fn build_render(arm: &str, case: &RenderCase) -> (PathBuf, PathBuf) {
    let dir = root(arm, case.name);
    std::fs::create_dir_all(&dir).expect("the scratch root");
    let tree = case.tree(&dir);
    let db = build_sql_in(&dir, &case.sql(&tree));
    (db, tree)
}

/// The port's whole `_human`, as stdout bytes.
///
/// Every read a `templedb-rs vcs status` would do, in the order it would
/// do them, and then one call to [`templedb_db::render_status`]. The two
/// session resolutions are both here and they are not the same question
/// — `current_checkout_session` is the non-creating one the header's
/// ownership test uses and `resolve_session` is `get_status`' — which is
/// upstream's `_current_session_id` closure sitting beside
/// `get_current_session`, reproduced rather than collapsed.
fn port_human(db: &Path, case: &RenderCase) -> String {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    let pinned = case.session.map(|id| id.to_string());
    let env = |name: &str| {
        if name == templedb_db::SESSION_ID_ENV {
            pinned.clone()
        } else {
            None
        }
    };
    let checkout_session =
        templedb_db::current_checkout_session(&store, &env).expect("the session resolves");
    let session = templedb_db::resolve_session(&store, pinned.as_deref())
        .expect("the pinned session resolves");

    let status = templedb_db::get_status(&store, 1, session).expect("the port's own get_status");
    let lists = status
        .lists()
        .expect("every render case declares a branch; the no-branch refusal is another arm's");

    let rows = templedb_db::active_checkouts(&store, 1).expect("the active rows");
    let repo = templedb_db::repo_url(&store, 1).expect("the project's repo_url");
    let owners: Vec<i64> = rows.iter().filter_map(|c| c.session_id).collect();
    let live = templedb_db::live_sessions(&store, &owners).expect("which owners are live");
    let edit = templedb_db::edit_session(&store, 1).expect("the edit session");
    // `checkout_info`'s `Err` is upstream's raise, which `status()` turns
    // into `Failed to get status: ...` and a non-zero exit — so at the
    // command level it is a refusal rather than an absent header. The
    // reference's `human` mode never reaches `_human` on that path
    // either; here the two collapse to the same thing, because the one
    // case with no row has nothing for `Purpose::Edit` to resolve and
    // the header is simply not printed.
    let info = templedb_db::checkout_info(
        "gen",
        &rows,
        repo.as_deref(),
        checkout_session,
        edit.as_ref().map(|e| e.started_at.as_str()),
        &|s| live.contains(&s),
    )
    .unwrap_or(None);

    let merges = templedb_db::active_merges(&store, 1).expect("the active merges");
    let view = if case.all {
        Some(templedb_db::all_sessions_view(&store, 1).expect("the port's own view"))
    } else {
        None
    };

    templedb_db::render_status(lists, "gen", info.as_ref(), &merges, view.as_deref())
        .iter()
        .map(|l| format!("{l}\n"))
        .collect()
}

/// Every line `vcs status` prints, byte-diffed against upstream's own
/// `_human` running over upstream's own `data` dict.
///
/// The third arm in this file to `exec` a sliced renderer and the first
/// to slice the **whole** of one. Steps 69 and 70 each compared one
/// block in isolation; what only this can see is their order, the blank
/// lines between them, which of the five lists each half prints, and the
/// one terminating path that ends without a blank line.
///
/// The reference is three blocks of upstream's source — the `--all`
/// grouping, the `data` dict and `_human` — `exec`'d over
/// `VCSService.get_status`'s real answer and the `checkout_info` the
/// step-70 mode already built. So the only part of `VCSCommands.status`
/// this comparison does not contain is the refresh, which is a write.
#[test]
#[ignore = "needs the installed `templedb` as the reference implementation"]
fn the_whole_human_renderer_is_cpythons_over_a_generated_tree() {
    let cases = render_cases();
    let (mut compared, mut lines, mut headers) = (0, 0, 0);
    for case in &cases {
        let (db, _tree) = build_render("human", case);
        let mode = if case.all { "human_all" } else { "human" };
        let want = run_reference(&db, mode, "1", case.session);
        let got = port_human(&db, case);
        assert_eq!(
            want, got,
            "case `{}` ({}) renders differently\n--- cpython\n{want}--- port\n{got}",
            case.name, case.about
        );
        // A case whose reference output is empty would compare identical
        // against a port that rendered nothing at all. Every path through
        // `_human` prints at least the branch line, so this is a floor
        // rather than a guess.
        assert!(
            want.starts_with("On branch: main\n"),
            "case `{}` produced no branch line, so the comparison is vacuous:\n{want}",
            case.name
        );
        let printed = want.contains("\nCheckout: ") || want.starts_with("Checkout: ");
        assert_eq!(
            case.has_header, printed,
            "case `{}` declares has_header = {} and the reference says otherwise. \
             A case meaning to reach `if d['checkout']:` false with no `checkouts` \
             row reaches upstream's raise instead, and the command refuses before \
             rendering anything.",
            case.name, case.has_header
        );
        if printed {
            headers += 1;
        }
        lines += want.lines().count();
        compared += 1;
    }
    assert_eq!(compared, cases.len(), "every case ran");
    println!(
        "{compared} render cases byte-identical over {lines} lines of stdout, \
         {headers} of them with a checkout header"
    );
}

/// The table reaches every terminating path and every block, and its
/// names are distinct.
///
/// Four paths end `_human`: the `--all` return, the `clean` return, the
/// unclean fall-through, and `--all` with an empty view. A table missing
/// one of them would leave an arm of the renderer compared against
/// nothing while the arm above still reported byte-identity — which is
/// step 63's shape, one level up from a missing key.
///
/// Asserted as properties rather than as a count, for
/// [`the_header_case_names_are_distinct`]'s reason.
#[test]
fn the_render_cases_cover_every_terminating_path() {
    let all = render_cases();
    let mut names: Vec<&str> = all.iter().map(|c| c.name).collect();
    let before = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        before,
        names.len(),
        "two render cases share a name: {names:?}"
    );

    assert!(
        all.iter().all(|c| c.session.is_some()),
        "a case with no session diffs this port's `None` arm against a row \
         CPython invents at run time; that divergence is \
         `the_no_session_answer_is_a_fresh_sessions_answer`'s subject"
    );
    assert!(all.iter().any(|c| c.all), "no case turns `--all` on");
    assert!(all.iter().any(|c| !c.all), "no case leaves `--all` off");
    assert!(
        all.iter().any(|c| !c.has_header),
        "no case reaches `if d['checkout']:` false"
    );
    assert!(all.iter().any(|c| c.has_header), "no case prints a header");
    // And the one that does not still has a row, because the alternative
    // shape is a refusal rather than a missing header. Asserted so that
    // emptying `checkouts` to "simplify" the case silently turns the arm
    // into a comparison of two error strings.
    assert!(
        all.iter().all(|c| !c.checkouts.is_empty()),
        "a render case with no `checkouts` row makes `get_checkout_path` raise, \
         and `status()` refuses with `Failed to get status: ...` before `_human`"
    );
    assert!(
        all.iter().any(|c| c.rows.contains("vcs_merges")),
        "no case composes a MERGE UNDERWAY line into the output"
    );
    assert!(
        all.iter().any(|c| c.rows.contains("vcs_commits")),
        "no case prints the pending-publish line"
    );
    assert!(
        all.iter().any(|c| c.rows.contains("'conflict'")),
        "no case prints the two `Settle them:` lines"
    );

    // The pair that differs only in `--all`, which is the one comparison
    // that isolates the flag. Asserted rather than described, because
    // "same rows" is exactly the property an edit to one of them breaks.
    let pair: Vec<&RenderCase> = all.iter().filter(|c| c.rows == EVERY_LIST).collect();
    assert_eq!(
        pair.len(),
        2,
        "the two cases sharing EVERY_LIST are what shows `--all` is a \
         different second half rather than an extra block"
    );
    assert_ne!(
        pair[0].all, pair[1].all,
        "the EVERY_LIST pair must differ in `--all` and nothing else"
    );
    assert_eq!(pair[0].session, pair[1].session, "and not in the session");
    assert_eq!(
        pair[0].checkouts.len(),
        pair[1].checkouts.len(),
        "and not in the checkout rows"
    );

    // Every row points at a directory the case builds, except in the one
    // case whose whole subject is that it does not. Without the
    // exemption being explicit, a typo in any other case's path would
    // silently become that case.
    for case in all.iter().filter(|c| c.has_header) {
        for r in case.checkouts {
            assert!(
                case.dirs.iter().any(|(d, _)| *d == r.path),
                "render case `{}` points row {} at `{}`, which it never creates",
                case.name,
                r.id,
                r.path
            );
        }
    }
}
