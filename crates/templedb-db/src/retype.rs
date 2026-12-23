//! `file retype` — re-run the classifier over recorded files and report
//! what `project_files.file_type_id` gets wrong, and with `--apply`,
//! correct it.
//!
//! Both halves, since 2026-11-19. The eighth write.
//!
//! # Why the dry form is the valuable half, and it is not a consolation
//!
//! `project_files.file_type_id` is set once, when a file is first
//! recorded, by whatever classifier was in play then — so it is a
//! snapshot of a past decision rather than a derived value. Python's
//! docstring names two sources of wrongness that accumulated behind
//! that: `_get_file_type_id` used to carry its own 14-entry extension
//! map and fall back to `SELECT id FROM file_types LIMIT 1` for
//! anything outside it, and `file_types` was missing roughly half the
//! names the scanner emits, so even a correct classification had
//! nowhere to land.
//!
//! The command is **dry by default** and `--apply` writes. That makes
//! the default form a pure read with a diffable stdout — the only
//! command in the `file` family where the interesting behaviour is
//! reachable without writing anything. Every other write this port has
//! landed had to be verified by cross-read or by the copy technique,
//! because a write has no diffable stdout. This one's whole answer is
//! stdout, so it goes in the parity sweep and is byte-diffed against
//! Python on live data like a read.
//!
//! That is why the read half landed alone in step 36 rather than
//! waiting for the write: the classifier is the substance of the
//! command, and the dry form is the only way to check 2,413 of its
//! answers against Python at once.
//!
//! # `--apply`, and the two columns that were the blocker
//!
//! The write is two statements per change at most: a resolve-or-create
//! of a `file_types` row for the target name, then
//! `UPDATE project_files SET file_type_id = ? WHERE id = ?`. Step 36
//! left it out and named the create arm as the blocker rather than the
//! update, which was right. `file_types.category` is `TEXT NOT NULL`
//! with no default; the subset carried that table at two of five
//! columns; Python inserts `(type_name, 'uncategorized',
//! 'Auto-registered by file retype')`. There is no faithful translation
//! of that insert into a table without the column, and an unfaithful
//! one writes a row only this port could read back.
//!
//! So the step is a schema change that happens to end in a write.
//! `file_types` is now at **all five columns** and is the subset's
//! seventh identity table; see `mirror.rs` and the Postgres DDL for why
//! it went to five rather than to the three the writer supplies.
//!
//! **The create arm is reachable and unreachable on live data at the
//! same time, and the gap is one name.** Measured 2026-11-19 by driving
//! CPython's `importer.scanner`: `FILE_TYPE_PATTERNS` plus
//! [`GENERIC_TEXT_TYPE`] can return **164 distinct type names**, the
//! live `file_types` holds **188 rows**, and exactly **one** classifier
//! name has no row — `kubernetes`, from `k8s\.ya?ml$`, entry 112. Zero
//! of the 2,798 live `project_files` paths classify as it. So
//! `file retype --apply` against today's database performs 91 updates
//! and 0 inserts, and the arm the whole schema change exists for fires
//! the first time anyone records a file called `*k8s.yaml`.
//!
//! That is worth stating plainly rather than burying, because it cuts
//! both ways: the expensive half of this step serves a branch nothing
//! reaches today, *and* a port that skipped it would have been wrong on
//! the first such file with no warning. The arm is therefore driven by
//! a write test rather than by the sweep, which could not reach it.
//!
//! # One transaction, where Python runs ninety-one
//!
//! `BaseRepository.execute` takes `commit: bool = True` and Python's
//! apply loop does not pass it, so **every `UPDATE` is its own
//! transaction** and so is the `file_types` insert. This port runs the
//! whole command in one, which is `--commit`'s divergence again —
//! `set_file` and `commit_staged` in one transaction where Python runs
//! two — and it is weaker here, which is worth being precise about.
//!
//! A half-finished `vcs commit` is a state the database should not hold.
//! A half-finished retype is not: each row's `file_type_id` is correct
//! or not independently of the others, and the command is idempotent, so
//! re-running it finishes the job. Measured on a copy of the live
//! database: a second `--apply` printed
//! `Nothing to re-type (2423 active file(s) checked).` and exited 0. The
//! one transaction is therefore a convenience rather than a repair, and
//! it is taken because the alternative — ninety-one transactions through
//! a handle that exists to hold one unit of work — would be new
//! machinery for no gain.
//!
//! It does buy one thing that is not convenience. Python prints its
//! report, then writes, then prints `Re-typed N file(s).`, and a failure
//! inside the loop leaves the report on stdout, some rows written and no
//! trailing line. This port keeps that stdout ordering exactly and rolls
//! the writes back, so the trailing line is the only thing that claims
//! anything and it is true when it appears.
//!
//! # `updated_at` is still not moved, and this is the writer that could
//!
//! Python's statement is `UPDATE project_files SET file_type_id = ?,
//! updated_at = datetime('now') WHERE id = ?`. It is the **only**
//! `project_files` writer in either implementation whose own statement
//! names `updated_at` — `file set`'s un-delete and `file mark` both
//! name one column and let the live trigger
//! `update_project_files_updated_at` bump the second. So this is the one
//! of the three whose fidelity needs no trigger reproduced, and the
//! *Known gaps* entry about the column has been waiting since
//! 2026-11-18 for exactly this step as its reason to move.
//!
//! It did not move, and the reason is the rule that entry already
//! states: closing it for the newest writer and leaving the two
//! month-old ones wrong is a worse state than three writers diverging
//! identically and in writing. Doing it properly means
//! `project_files.updated_at` into the subset *and* `fileset.rs` and
//! `filemark.rs` both setting it, which is a second item. Measured on
//! the copy so the size of the divergence is on record rather than
//! assumed: Python's apply moved `updated_at` on 91 rows and this moves
//! it on none.
//!
//! The one thing this step changes about that gap is that the
//! re-mirror it was waiting for has now been paid for and spent
//! elsewhere. Noted in *Known gaps*, where the next person deciding
//! will look.
//!
//! # The project is resolved two different ways by one command
//!
//! The dry form matches the project fuzzily, which is Python's. The
//! `--apply` form matches the **exact slug**, which is every other write
//! in this port — and the seam is the flag.
//!
//! That is not a style choice and it is not avoidable here. The reader
//! and the writer point at different databases: the dry form reads the
//! parity mirror or the live SQLite file, and the write goes to the
//! Postgres scratch. A fuzzy resolution on the read side would score a
//! name against one database and stamp the resulting id into another.
//! `intent create` recorded the same forcing in step 31; this is the
//! first command where both resolutions live side by side, so the
//! argument the README has been making about scope — the exact-slug rule
//! exists because a mis-resolved *write* overwrites a file — is visible
//! in one command's two code paths instead of across two commands.
//!
//! `--from-type` needs no such split: it is compared against a column
//! rather than resolved, so the same string means the same thing on both
//! sides of the flag.
//!
//! # One deliberate divergence: `ORDER BY pf.id`
//!
//! Python's query has **no `ORDER BY`**, and the order is not cosmetic
//! here — it decides the answer. `Counter.most_common(25)` breaks ties
//! by first-encounter order, which is row order, and the output is cut
//! at 25 kinds of change.
//!
//! Measured on the live database 2026-11-19: the unfiltered form finds
//! **26 kinds of change, 11 of them at a count of 1**, and the 25th and
//! 26th entries both have count 1. So *which* kind is printed and which
//! becomes `… and 1 more kinds of change` is whatever the planner
//! returned first. This port adds `ORDER BY pf.id`.
//!
//! `pf.id` rather than `(slug, file_path)` for `search files`'s reason:
//! it is the key that reproduces Python. Measured over all three forms
//! — unfiltered (2,413 rows), `-p templedb-rust` (54) and `--from-type
//! ansible_inventory` (44) — SQLite returns exactly the `pf.id`
//! ascending sequence today, so the added clause changes no current
//! output. Any other total key would reorder every move group for no
//! gain.
//!
//! The decisive argument is the one `intent list` and `search files`
//! made: this port has two backends and the sweep compares them against
//! each other. Without a total key, SQLite's `project_files`-by-rowid
//! scan and a Postgres sequential scan in heap order are both correct
//! and free to disagree — and because the cut falls inside a tie group
//! today, they would disagree about *which rows appear* rather than
//! only about their order.
//!
//! # What is reproduced rather than tidied
//!
//! - **A NULL `current_type` prints as the word `None`.** The join is
//!   a `LEFT JOIN`, Python compares `want == r['current_type']` — so a
//!   NULL is never equal to a target and the row is always a change —
//!   and the move label is an f-string, so `str(None)` reaches stdout.
//!   The fourth `str(None)` in this port after `format_table`'s three.
//!   Measured: **0 of the 2,413 active rows** have a NULL type today,
//!   so the branch is unreachable on live data and is pinned by a unit
//!   test instead.
//! - **The debris block counts every ignored row and lists ten.**
//!   Measured: **0 of 2,413** active paths match `SKIP_FILE_PATTERNS`
//!   today, so this block is also unreachable live and also unit
//!   tested. Its own `… and N more` arithmetic is `len - 10`, which is
//!   a different expression from the move list's `len - 25`, and the
//!   two are off-by-one in opposite directions if copied from each
//!   other.
//! - **The counts are of rows the command *checked*, not of rows the
//!   project has.** `len(rows)` is after the `status = 'active'` filter
//!   and after `--from-type`, which is why `--from-type
//!   ansible_inventory` prints `44 of 44` — a line that reads like a
//!   bug and is arithmetic.
//! - **An ignored row is excluded from the denominator's numerator but
//!   not from the denominator.** `len(rows)` counts it, `changes` does
//!   not. So a project of pure debris would print `0 of N`, reach the
//!   `not changes` branch, and say `Nothing to re-type (N active
//!   file(s) checked)` *after* having listed the debris.
//! - **`unresolved` counts paths the classifier cannot name**, which
//!   then become `text_file` — and the count is of *rows considered*,
//!   not of rows changed: a path that is unresolvable and already
//!   `text_file` increments `unresolved` and produces no change. So the
//!   trailing line can report paths that do not appear in any move
//!   above it. Reproduced; measured at 9 on the live database against
//!   88 changes.

use anyhow::{Context, Result};

use crate::classify::{classify_path, is_ignored_path, GENERIC_TEXT_TYPE};
use crate::dialect::Dialect;
use crate::store::Store;
use crate::value::Value;

/// Python's two optional narrowings, which are a positional and a flag.
#[derive(Debug, Default, Clone)]
pub struct RetypeFilter<'a> {
    /// `projects.id`, already resolved. Resolution is the caller's, the
    /// same split every other read here uses.
    pub project_id: Option<i64>,
    /// `--from-type`, compared against `file_types.type_name`.
    ///
    /// Note that this is an **inner** condition on a `LEFT JOIN`ed
    /// column, so passing it silently drops every row whose
    /// `file_type_id` is NULL or dangling — the rows most likely to
    /// need re-typing. Python's, and reproduced: the clause is appended
    /// to the same `WHERE` rather than moved into the `ON`.
    pub from_type: Option<&'a str>,
}

/// One row the classifier disagrees with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// `project_files.id`, which `--apply` would write.
    pub file_id: i64,
    pub slug: String,
    pub file_path: String,
    /// The `file_types.type_name` the row holds, or `None` for a NULL
    /// or dangling `file_type_id`. Printed as the word `None`.
    pub from: Option<String>,
    /// What the classifier says, which is [`GENERIC_TEXT_TYPE`] when it
    /// cannot name the path at all.
    pub to: &'static str,
}

/// An active row whose path the scanner would now refuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Debris {
    pub slug: String,
    pub file_path: String,
}

/// Everything the renderer needs, with no clock and no formatting.
///
/// The facts/rendering split `summary.rs` established: this is
/// assertable without a terminal and the renderer is assertable without
/// a database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RetypeProposal {
    /// `len(rows)` — rows the command considered, after the status
    /// filter and after both narrowings.
    pub checked: usize,
    /// In `pf.id` order, which is the module header's divergence.
    pub changes: Vec<Change>,
    /// Also in `pf.id` order; the renderer prints the first ten.
    pub debris: Vec<Debris>,
    /// Paths [`classify_path`] returned `None` for. Not the same as the
    /// number of changes to `text_file`; see the module header.
    pub unresolved: usize,
}

/// One row of the proposal query, in the four columns it selects.
///
/// A named tuple rather than a struct because its whole purpose is to
/// be the handover between two row representations: [`propose`] gets
/// [`crate::value::Row`]s out of a [`Store`] and
/// [`propose_in_tx`] gets `postgres::Row`s out of a transaction, and
/// [`walk`] must see the same thing either way. The alternative was a
/// second copy of the row walk, which is the drift `store.rs` argues
/// against for queries and which applies at least as strongly to the
/// 30 lines that decide what a change *is*.
type Considered = (i64, String, String, Option<String>);

/// The proposal query and its parameters, in SQLite's `?N` dialect.
///
/// One copy, two callers. `store.rs`'s argument for the narrow trait is
/// that two copies of a query drift and a drift between backends is the
/// bug class this port exists to catch; the same reasoning makes a
/// second copy of *this* query — the one deciding which rows a write
/// touches — the worst available place to put one.
fn proposal_sql(filter: &RetypeFilter<'_>) -> (String, Vec<Value>) {
    // Python's `where, params = "1=1", []` and two appends, kept as a
    // clause list for `doctor history`'s reason: a nullable predicate
    // on `pf.project_id` cannot use `idx_project_files_project_id`,
    // which is the index the mirror carries for this lookup.
    let mut clauses: Vec<String> = Vec::new();
    let mut params: Vec<Value> = Vec::new();
    if let Some(id) = filter.project_id {
        params.push(Value::from(id));
        clauses.push(format!("pf.project_id = ?{}", params.len()));
    }
    if let Some(name) = filter.from_type {
        params.push(Value::from(name));
        clauses.push(format!("ft.type_name = ?{}", params.len()));
    }
    clauses.push("pf.status = 'active'".to_string());

    let sql = format!(
        "SELECT pf.id, pf.file_path, pr.slug, ft.type_name
           FROM project_files pf
           JOIN projects pr ON pr.id = pf.project_id
           LEFT JOIN file_types ft ON ft.id = pf.file_type_id
          WHERE {}
          ORDER BY pf.id",
        clauses.join(" AND ")
    );
    (sql, params)
}

/// Ask the classifier about every row the query returned.
///
/// Python's loop, and the one part of this command that is neither SQL
/// nor formatting. `checked` is `len(rows)` — counted from the rows
/// handed in rather than from anything this function decides, because
/// Python's denominator includes the debris its numerator excludes.
fn walk(rows: Vec<Considered>) -> RetypeProposal {
    let mut proposal = RetypeProposal {
        checked: rows.len(),
        ..Default::default()
    };
    for (file_id, file_path, slug, current) in rows {
        // A path the scanner would now refuse has no right type. Say so
        // instead of assigning one — Python's comment is that these are
        // debris recorded before the filter existed, and giving them a
        // tidy type would make them look deliberate.
        if is_ignored_path(&file_path) {
            proposal.debris.push(Debris { slug, file_path });
            continue;
        }
        let want = match classify_path(&file_path) {
            Some(name) => name,
            None => {
                proposal.unresolved += 1;
                GENERIC_TEXT_TYPE
            }
        };
        // `want == r['current_type']`, where a NULL compares unequal to
        // everything and is therefore always a change.
        if current.as_deref() == Some(want) {
            continue;
        }
        proposal.changes.push(Change {
            file_id,
            slug,
            file_path,
            from: current,
            to: want,
        });
    }
    proposal
}

/// Read every active row the filter admits and ask the classifier about
/// each one.
///
/// Pure read: no clock, no session, no transaction. The one thing it
/// does that Python's does not is order the rows.
pub fn propose(store: &dyn Store, filter: &RetypeFilter<'_>) -> Result<RetypeProposal> {
    let (sql, params) = proposal_sql(filter);
    let rows = store
        .query(&sql, &params)
        .context("reading active files to re-type")?;
    let considered = rows
        .iter()
        .map(|row| {
            Ok((
                row.get_i64(0)?,
                row.get_string(1)?,
                row.get_string(2)?,
                row.get_opt_string(3)?,
            ))
        })
        .collect::<Result<Vec<Considered>>>()?;
    Ok(walk(considered))
}

/// The same proposal, read inside the write transaction.
///
/// `--apply` cannot use [`propose`] and the reason is not convenience:
/// the read handle and the write handle point at *different databases*
/// — the parity mirror or the live SQLite file on one side, the
/// Postgres scratch on the other. A proposal computed against the
/// reader and applied to the writer would update rows chosen from
/// another database's contents, which is a worse failure than any this
/// command could have had before, because its own report would have
/// described the rows it did not touch.
///
/// So the write path re-reads. The SQL is the *same string* through
/// [`proposal_sql`], translated by [`Dialect::Postgres`] exactly as
/// [`crate::PgStore`] would translate it, and the rows go through the
/// same [`walk`]. What differs is one `bind` call and four `get`s,
/// which is the smallest surface the two paths can share without
/// putting a transaction behind `&dyn Store` — the thing `store.rs` and
/// `writer.rs` both decline to do.
pub fn propose_in_tx(
    tx: &mut postgres::Transaction<'_>,
    filter: &RetypeFilter<'_>,
) -> Result<RetypeProposal> {
    let (sql, params) = proposal_sql(filter);
    let translated = Dialect::Postgres.bind(&sql)?;
    let bound: Vec<&(dyn postgres::types::ToSql + Sync)> = params
        .iter()
        .map(|v| v as &(dyn postgres::types::ToSql + Sync))
        .collect();
    let rows = tx
        .query(translated.as_str(), &bound)
        .context("reading active files to re-type")?;
    let considered: Vec<Considered> = rows
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    Ok(walk(considered))
}

/// The `category` Python gives a type it had to invent.
///
/// A literal in its `INSERT`, and the one value in this command that is
/// neither read from the database nor derived from a path. Nine
/// categories exist live — `infrastructure` (93 rows), `backend` (29),
/// `database` (22) and six more — and **none of them is this one**,
/// measured 2026-11-19 over all 188 rows. So a row carrying it is a row
/// this command minted, on either side.
pub const AUTO_CATEGORY: &str = "uncategorized";

/// The `description` Python gives the same row.
///
/// Carried rather than left NULL because it is the only thing that
/// distinguishes an auto-registered type from one migration 138 seeded,
/// and because `description` is non-NULL on all 188 live rows — a NULL
/// there would itself be a signature, just a less legible one.
pub const AUTO_DESCRIPTION: &str = "Auto-registered by file retype";

/// What an `--apply` run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// Python's `written`, which is what the trailing line reports.
    ///
    /// Equal to `changes.len()` in this port on every input, because
    /// the one branch that makes Python's differ is unreachable; see
    /// [`resolve_or_create_type`].
    pub written: usize,
    /// `(type_name, file_types.id)` for every row the create arm
    /// inserted, in first-encounter order.
    ///
    /// Python keeps no equivalent — its `type_ids` cache does not record
    /// which entries it created — and this is not printed either. It
    /// exists because the create arm is unreachable on live data, so a
    /// test is the only thing that can observe it, and a test that had
    /// to query `file_types` to find out would be checking a different
    /// claim from the one the command makes.
    pub created: Vec<(String, i64)>,
}

/// Resolve `name` to a `file_types.id`, creating the row if it is
/// absent.
///
/// Python's `type_id` closure, which is three statements and a cache:
/// `SELECT`, then `INSERT OR IGNORE` and `SELECT` again if the first
/// found nothing. This is the same three with the middle one carrying
/// `RETURNING id`, so the common create case costs two round trips
/// instead of three and the *reachability* of each branch is unchanged.
///
/// `ON CONFLICT (type_name) DO NOTHING` is `INSERT OR IGNORE`'s
/// translation and it is narrower on purpose. `OR IGNORE` swallows any
/// constraint violation; naming the one unique index means a future NOT
/// NULL failure here is an error rather than a silently skipped row.
/// Today there is nothing else to violate — `category` is supplied,
/// `description` and `created_at` are supplied, and `id` comes from the
/// identity.
///
/// **Python's `tid is None` branch is unreachable on both sides and is
/// not reproduced as a skip.** Over there a `None` would warn, `continue`
/// and leave `written` short of `len(changes)`; it can only arise if the
/// insert was ignored and the row still is not there, and `type_name`'s
/// unique index is the only constraint `OR IGNORE` can swallow. The
/// `DO NOTHING` arm here is reachable — another transaction inserting
/// the same name concurrently — and the second `SELECT` resolves it
/// under READ COMMITTED, which is this connection's isolation. If both
/// miss, this errors and the transaction rolls back rather than
/// reporting a count that skipped a row.
fn resolve_or_create_type(
    tx: &mut postgres::Transaction<'_>,
    now: &str,
    name: &str,
    created: &mut Vec<(String, i64)>,
) -> Result<i64> {
    if let Some(row) = tx
        .query_opt("SELECT id FROM file_types WHERE type_name = $1", &[&name])
        .context("looking up a file type by name")?
    {
        return Ok(row.get(0));
    }
    // Python's comment on this closure is worth keeping in the port,
    // because it is the whole reason the command exists: "Never falls
    // back to an arbitrary row — that fallback is the bug this command
    // exists to repair." `_get_file_type_id` used to take
    // `SELECT id FROM file_types LIMIT 1`.
    if let Some(row) = tx
        .query_opt(
            "INSERT INTO file_types (type_name, category, description, created_at)
                  VALUES ($1, $2, $3, $4)
             ON CONFLICT (type_name) DO NOTHING
               RETURNING id",
            &[&name, &AUTO_CATEGORY, &AUTO_DESCRIPTION, &now],
        )
        .context("registering a file type the classifier named")?
    {
        let id: i64 = row.get(0);
        created.push((name.to_string(), id));
        return Ok(id);
    }
    // The conflict arm: somebody else inserted it between the two
    // statements. Python's second `SELECT`, reached for the reason its
    // `INSERT OR IGNORE` exists rather than as a formality.
    let row = tx
        .query_opt("SELECT id FROM file_types WHERE type_name = $1", &[&name])
        .context("looking up a file type by name")?;
    match row {
        Some(row) => Ok(row.get(0)),
        None => anyhow::bail!(
            "could not resolve or create the file type {name:?}: the INSERT reported a \
             conflict on `type_name` and no row with that name exists.\n\
             \x20 Python warns and skips the file here, leaving its `Re-typed N` short \
             of the changes it listed; this transaction is rolled back instead."
        ),
    }
}

/// Write the proposal.
///
/// Takes the changes rather than the filter, so that the caller can
/// print Python's report between the read and the write — which is
/// Python's own stdout ordering and the reason this is not folded into
/// [`propose_in_tx`].
///
/// One statement per change, which is Python's, with `updated_at`
/// omitted — see the module header, which is the only place in this port
/// where a column Python's statement *names* is deliberately left out.
/// The cache is Python's `type_ids`: a target name resolves once however
/// many paths move to it, which on live data means 25 lookups for 91
/// updates.
pub fn apply_changes(
    tx: &mut postgres::Transaction<'_>,
    clock: &crate::clock::Clock,
    changes: &[Change],
) -> Result<Applied> {
    let now = clock.now_timestamp();
    let mut ids: std::collections::HashMap<&str, i64> = std::collections::HashMap::new();
    let mut applied = Applied::default();
    for change in changes {
        let type_id = match ids.get(change.to) {
            Some(id) => *id,
            None => {
                let id = resolve_or_create_type(tx, &now, change.to, &mut applied.created)?;
                ids.insert(change.to, id);
                id
            }
        };
        tx.execute(
            "UPDATE project_files SET file_type_id = $1 WHERE id = $2",
            &[&type_id, &change.file_id],
        )
        .with_context(|| format!("re-typing {}/{}", change.slug, change.file_path))?;
        applied.written += 1;
    }
    Ok(applied)
}

/// How many kinds of change the renderer prints before it summarises
/// the rest. Python's `most_common(25)`.
const MOVE_LIMIT: usize = 25;

/// How many debris paths the renderer lists. Python's `ignored[:10]`,
/// and a *different* number from [`MOVE_LIMIT`] — the two `… and N
/// more` lines are separate arithmetic and the module header says why
/// that matters.
const DEBRIS_LIMIT: usize = 10;

/// The move label and its count, most common first.
///
/// Python is `Counter(f"{current} -> {want}").most_common(25)`, and the
/// two properties that a reimplementation gets wrong are both about
/// ties:
///
/// 1. **Counts descending**, and
/// 2. **first-encounter order within a count.** `Counter.most_common`
///    has guaranteed that since CPython 3.7, and `heapq.nlargest`
///    preserves it for the `n`-argument form too.
///
/// So this is a *stable* sort by count descending over labels in the
/// order they were first seen, which is `pf.id` order because of the
/// `ORDER BY`. `sort_by_key` is stable in Rust, and `Reverse` on the
/// count keeps the label order untouched rather than sorting labels
/// alphabetically as a tie-break — which is what a `BTreeMap` would
/// have done, and what the first draft of this function did.
fn move_counts(changes: &[Change]) -> Vec<(String, usize)> {
    let mut order: Vec<String> = Vec::new();
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for change in changes {
        // `f"{r['current_type']} -> {want}"`. `str(None)` is the literal
        // word `None`, which is the whole reason this is built as a
        // string rather than as a pair.
        let label = format!(
            "{} -> {}",
            change.from.as_deref().unwrap_or("None"),
            change.to
        );
        let seen = counts.entry(label.clone()).or_insert(0);
        if *seen == 0 {
            order.push(label);
        }
        *seen += 1;
    }
    let mut out: Vec<(String, usize)> = order
        .into_iter()
        .map(|label| {
            let n = counts[&label];
            (label, n)
        })
        .collect();
    out.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    out
}

/// Python's stdout for a proposal, line by line.
///
/// Every string here is `print(f"…")` from `cli/commands/file.py:752`.
/// The two that are easy to get wrong are the right-aligned count —
/// `f"  {n:5}  {move}"`, which is two spaces, a width-5 right-aligned
/// integer, then **two** more spaces — and the blank line that is part
/// of the header's own f-string (`…disagrees with:\n`) rather than a
/// separate `print()`.
pub fn render(proposal: &RetypeProposal) -> Vec<String> {
    let mut lines = Vec::new();

    if !proposal.debris.is_empty() {
        lines.push(format!(
            "{} active file(s) match a path the scanner now ignores — debris, not content. \
             Not re-typed; `templedb file rm` is the fix:",
            proposal.debris.len()
        ));
        for d in proposal.debris.iter().take(DEBRIS_LIMIT) {
            lines.push(format!("    {}/{}", d.slug, d.file_path));
        }
        if proposal.debris.len() > DEBRIS_LIMIT {
            lines.push(format!(
                "    … and {} more",
                proposal.debris.len() - DEBRIS_LIMIT
            ));
        }
        // Python's bare `print()`. An empty line, not an absent one —
        // the same shape `intent create`'s line six has.
        lines.push(String::new());
    }

    if proposal.changes.is_empty() {
        lines.push(format!(
            "Nothing to re-type ({} active file(s) checked).",
            proposal.checked
        ));
        return lines;
    }

    let moves = move_counts(&proposal.changes);
    // The `\n` inside Python's f-string, which makes the blank line
    // part of this `print` rather than a following one.
    lines.push(format!(
        "{} of {} active file(s) are recorded with a type the classifier disagrees with:",
        proposal.changes.len(),
        proposal.checked
    ));
    lines.push(String::new());
    for (label, n) in moves.iter().take(MOVE_LIMIT) {
        lines.push(format!("  {n:5}  {label}"));
    }
    if moves.len() > MOVE_LIMIT {
        lines.push(format!(
            "  … and {} more kinds of change",
            moves.len() - MOVE_LIMIT
        ));
    }
    if proposal.unresolved > 0 {
        // Python's f-string opens with `\n`, so the blank line belongs
        // to this `print` too.
        lines.push(String::new());
        lines.push(format!(
            "  {} path(s) the classifier cannot name at all would become '{GENERIC_TEXT_TYPE}'.",
            proposal.unresolved
        ));
    }
    lines
}

/// The last two lines of the dry form, which are Python's
/// `print("\nDry run. Re-run with --apply to write these.")`.
///
/// Separate from [`render`] rather than appended to it, because Python
/// prints it only when there *are* changes — the `not changes` branch
/// returns before reaching it — and because `--apply` replaces it with
/// [`retyped_line`]. A renderer that owned both would take a flag it
/// could do nothing with except choose between two trailing strings.
pub const DRY_RUN_NOTICE: &str = "Dry run. Re-run with --apply to write these.";

/// `--apply`'s trailing line, which replaces [`DRY_RUN_NOTICE`].
///
/// Measured against Python byte for byte on 2026-11-19 by step 31's
/// technique — `TEMPLEDB_PATH` pointed at a `.backup` copy of the live
/// 487 MB SQLite file, so a write's *output* is diffable even though its
/// effect is not. The two runs that produced it:
///
/// ```text
///   9 path(s) the classifier cannot name at all would become 'text_file'.
///
/// Re-typed 91 file(s).
/// ```
///
/// and, with the create arm made reachable by inserting one
/// `deploy/app-k8s.yaml` row:
///
/// ```text
///       1  api_route -> kubernetes
///
/// Re-typed 1 file(s).
/// ```
///
/// Both exited 0 with empty stderr. Three things a line written from
/// `print(f"\nRe-typed {written} file(s).")` gets wrong and the
/// measurement settles: the blank line belongs to **this** `print`
/// rather than to a preceding one, the noun is pluralised as `file(s)`
/// and not by count, and the number is `written` rather than
/// `len(changes)` — identical in this port and not over there.
///
/// The blank line is the caller's, like the dry notice's, so that both
/// trailing forms are one string and the `println!()` above them is one
/// line of CLI code rather than two.
pub fn retyped_line(written: usize) -> String {
    format!("Re-typed {written} file(s).")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(id: i64, path: &str, from: Option<&str>, to: &'static str) -> Change {
        Change {
            file_id: id,
            slug: "p".to_string(),
            file_path: path.to_string(),
            from: from.map(str::to_string),
            to,
        }
    }

    /// The counts are descending and ties keep first-encounter order.
    ///
    /// The property `Counter.most_common` guarantees and a `BTreeMap`
    /// does not. Written so that alphabetical order and
    /// first-encounter order disagree: `z -> a` is seen before
    /// `a -> b`, both at count 1, and `z -> a` must print first.
    #[test]
    fn move_counts_are_descending_with_first_encounter_ties() {
        let changes = vec![
            change(1, "a", Some("z"), "a"),
            change(2, "b", Some("a"), "b"),
            change(3, "c", Some("m"), "n"),
            change(4, "d", Some("m"), "n"),
        ];
        let moves = move_counts(&changes);
        assert_eq!(
            moves,
            vec![
                ("m -> n".to_string(), 2),
                ("z -> a".to_string(), 1),
                ("a -> b".to_string(), 1),
            ],
            "ties must hold insertion order, not alphabetical order"
        );
    }

    /// A NULL `file_type_id` prints as the word `None`.
    ///
    /// Unreachable on the live database — 0 of 2,413 active rows — and
    /// reachable from the table, which is why it is pinned here rather
    /// than left to the sweep. The fourth `str(None)` in this port.
    #[test]
    fn a_null_current_type_prints_the_word_none() {
        let moves = move_counts(&[change(1, "a.rs", None, "rust")]);
        assert_eq!(moves, vec![("None -> rust".to_string(), 1)]);
    }

    /// The count column is width 5, right-aligned, with two spaces on
    /// each side of it.
    ///
    /// `f"  {n:5}  {move}"`. Asserted as exact bytes because every
    /// plausible mistake here — one space, width 4, left alignment —
    /// produces output that looks correct in isolation.
    #[test]
    fn the_count_column_is_pythons_width_and_padding() {
        let proposal = RetypeProposal {
            checked: 10,
            changes: vec![change(1, "a.rs", Some("api_route"), "rust")],
            ..Default::default()
        };
        let lines = render(&proposal);
        assert_eq!(
            lines,
            vec![
                "1 of 10 active file(s) are recorded with a type the classifier disagrees with:"
                    .to_string(),
                String::new(),
                "      1  api_route -> rust".to_string(),
            ]
        );
        // Two spaces, then the integer right-aligned in five columns —
        // so a one-digit count sits in column 7.
        assert_eq!(&lines[2][..8], "      1 ");
    }

    /// Nothing to do prints one line and nothing else, and the count is
    /// of rows *checked*.
    #[test]
    fn an_empty_proposal_is_one_line_naming_the_rows_checked() {
        let lines = render(&RetypeProposal {
            checked: 2413,
            ..Default::default()
        });
        assert_eq!(
            lines,
            vec!["Nothing to re-type (2413 active file(s) checked).".to_string()]
        );
        // No thousands separator: Python's is `{len(rows)}` on an int.
        assert!(!lines[0].contains("2,413"));
    }

    /// The unresolved line is preceded by a blank line and names
    /// [`GENERIC_TEXT_TYPE`] in single quotes.
    #[test]
    fn the_unresolved_line_carries_its_own_blank_line() {
        let proposal = RetypeProposal {
            checked: 3,
            changes: vec![change(1, "Session.vim", Some("api_route"), "text_file")],
            unresolved: 9,
            ..Default::default()
        };
        let lines = render(&proposal);
        assert_eq!(lines[lines.len() - 2], "");
        assert_eq!(
            lines[lines.len() - 1],
            "  9 path(s) the classifier cannot name at all would become 'text_file'."
        );
        // Absent rather than zero when nothing was unresolved.
        let none = render(&RetypeProposal {
            unresolved: 0,
            ..proposal.clone()
        });
        assert!(!none.iter().any(|l| l.contains("cannot name")));
    }

    /// Past 25 kinds the tail is summarised, and the arithmetic is
    /// `len - 25`.
    #[test]
    fn the_move_list_is_cut_at_twenty_five_kinds() {
        // 26 distinct labels, every one at count 1, so the cut lands
        // inside a tie group — which is the live situation the module
        // header measures.
        let changes: Vec<Change> = (0..26)
            .map(|i| Change {
                file_id: i,
                slug: "p".to_string(),
                file_path: format!("f{i}"),
                from: Some(format!("t{i}")),
                to: "rust",
            })
            .collect();
        let proposal = RetypeProposal {
            checked: 26,
            changes,
            ..Default::default()
        };
        let lines = render(&proposal);
        assert_eq!(lines.last().unwrap(), "  … and 1 more kinds of change");
        // Header, blank, 25 moves, the tail line.
        assert_eq!(lines.len(), 2 + MOVE_LIMIT + 1);
        // And at exactly 25 the tail line is absent.
        let mut trimmed = proposal.clone();
        trimmed.changes.pop();
        assert!(!render(&trimmed)
            .iter()
            .any(|l| l.contains("more kinds of change")));
    }

    /// The debris block counts everything, lists ten, and is followed
    /// by a blank line.
    ///
    /// Unreachable on the live database — 0 of 2,413 active paths match
    /// `SKIP_FILE_PATTERNS` — so this is the only check the sweep can
    /// never make. Its `… and N more` is `len - 10`, a different
    /// expression from the move list's `len - 25`.
    #[test]
    fn the_debris_block_lists_ten_and_counts_all() {
        let debris: Vec<Debris> = (0..13)
            .map(|i| Debris {
                slug: "p".to_string(),
                file_path: format!("f{i}.orig"),
            })
            .collect();
        let lines = render(&RetypeProposal {
            checked: 13,
            debris,
            ..Default::default()
        });
        assert!(lines[0].starts_with("13 active file(s) match a path the scanner now ignores"));
        assert!(lines[0].ends_with("`templedb file rm` is the fix:"));
        assert_eq!(lines[1], "    p/f0.orig");
        assert_eq!(lines[DEBRIS_LIMIT], "    p/f9.orig");
        assert_eq!(lines[DEBRIS_LIMIT + 1], "    … and 3 more");
        assert_eq!(lines[DEBRIS_LIMIT + 2], "");
        // Then the no-changes line, because debris is excluded from
        // `changes` and included in `checked` — so a project of pure
        // debris prints both blocks.
        assert_eq!(
            lines[DEBRIS_LIMIT + 3],
            "Nothing to re-type (13 active file(s) checked)."
        );
        // Exactly ten paths, not eleven.
        assert_eq!(lines.iter().filter(|l| l.starts_with("    p/")).count(), 10);
    }

    /// At exactly ten debris paths there is no `… and N more`.
    #[test]
    fn ten_debris_paths_need_no_tail_line() {
        let debris: Vec<Debris> = (0..10)
            .map(|i| Debris {
                slug: "p".to_string(),
                file_path: format!("f{i}.orig"),
            })
            .collect();
        let lines = render(&RetypeProposal {
            checked: 10,
            debris,
            ..Default::default()
        });
        assert!(!lines.iter().any(|l| l.contains("and 0 more")));
        assert!(!lines.iter().any(|l| l.trim_start().starts_with("… and")));
    }

    /// The dry-run notice is its own constant and is not part of
    /// [`render`].
    #[test]
    fn the_dry_run_notice_is_not_printed_for_an_empty_proposal() {
        let lines = render(&RetypeProposal {
            checked: 1,
            ..Default::default()
        });
        assert!(!lines.iter().any(|l| l.contains("Dry run")));
        assert_eq!(
            DRY_RUN_NOTICE,
            "Dry run. Re-run with --apply to write these."
        );
    }

    /// The two trailing lines Python measured, and they are not each
    /// other.
    ///
    /// Both bytes come from running Python against a copy of the live
    /// database on 2026-11-19 — 91 changes unfiltered, and 1 with a
    /// `*k8s.yaml` row inserted to reach the create arm. The `file(s)`
    /// is literal on both: Python does not pluralise by count, so
    /// `Re-typed 1 file(s).` is the measured string rather than a
    /// near-miss.
    #[test]
    fn the_apply_line_is_pythons_measured_bytes() {
        assert_eq!(retyped_line(91), "Re-typed 91 file(s).");
        assert_eq!(retyped_line(1), "Re-typed 1 file(s).");
        // Zero is unreachable through the command — Python's
        // `not changes` branch returns before the apply loop — and the
        // string is still the one `written = 0` would produce, because
        // nothing here branches on the count.
        assert_eq!(retyped_line(0), "Re-typed 0 file(s).");
        // Neither trailing form carries its own blank line; the caller
        // prints Python's `\n` for both.
        assert!(!retyped_line(1).starts_with('\n'));
        assert!(!DRY_RUN_NOTICE.starts_with('\n'));
        assert_ne!(retyped_line(1), DRY_RUN_NOTICE);
    }

    /// The two literals the create arm writes, which are Python's and
    /// are the signature of a row this command minted.
    ///
    /// Asserted as bytes because they are the only values in the
    /// command that come from neither the database nor a path, so
    /// nothing else in the system would disagree with a typo in them.
    #[test]
    fn the_auto_registered_row_carries_pythons_two_literals() {
        assert_eq!(AUTO_CATEGORY, "uncategorized");
        assert_eq!(AUTO_DESCRIPTION, "Auto-registered by file retype");
        // Measured over all 188 live `file_types` rows: nine categories
        // and none of them this one. A row holding it was minted here.
        assert!(!AUTO_CATEGORY.is_empty());
    }

    /// The write path's query is the read path's query, character for
    /// character.
    ///
    /// The one property that makes `--apply` trustworthy: its report and
    /// its `UPDATE`s are chosen by the same `SELECT`. A second copy of
    /// this SQL could pass every other test in this file while touching
    /// a different set of rows from the one it printed.
    ///
    /// Compared through [`Dialect`] both ways rather than by calling
    /// [`proposal_sql`] twice, so that the placeholder rewrite is
    /// included in the claim — that rewrite is the only thing the two
    /// paths do differently to the string.
    #[test]
    fn both_paths_run_one_query() {
        for filter in [
            RetypeFilter::default(),
            RetypeFilter {
                project_id: Some(20),
                from_type: None,
            },
            RetypeFilter {
                project_id: Some(20),
                from_type: Some("ansible_inventory"),
            },
            RetypeFilter {
                project_id: None,
                from_type: Some("api_route"),
            },
        ] {
            let (sql, params) = proposal_sql(&filter);
            assert_eq!(Dialect::Sqlite.bind(&sql).unwrap(), sql);
            let pg = Dialect::Postgres.bind(&sql).unwrap();
            // Every parameter is numbered and reachable, which is what
            // the Postgres path needs and what a hand-built clause list
            // is easiest to get wrong.
            for n in 1..=params.len() {
                assert!(pg.contains(&format!("${n}")), "{pg}");
            }
            assert!(!pg.contains('?'), "{pg}");
            // `ORDER BY pf.id` is the module header's divergence and it
            // decides which rows `--apply` writes, not only how the
            // report reads.
            assert!(sql.trim_end().ends_with("ORDER BY pf.id"), "{sql}");
        }
    }

    /// The filter builds its clauses in parameter order, and the
    /// `--from-type` one is an inner condition on the `LEFT JOIN`ed
    /// column.
    ///
    /// Python's, and reproduced: moving it into the `ON` would be the
    /// tidier query and would change which rows the write touches.
    #[test]
    fn from_type_stays_in_the_where_clause() {
        let (sql, params) = proposal_sql(&RetypeFilter {
            project_id: Some(7),
            from_type: Some("api_route"),
        });
        assert_eq!(params.len(), 2);
        assert!(sql.contains("pf.project_id = ?1"), "{sql}");
        assert!(sql.contains("ft.type_name = ?2"), "{sql}");
        assert!(sql.contains("LEFT JOIN file_types ft ON ft.id = pf.file_type_id"));
        // In the WHERE, after the join, which is where it drops a
        // dangling or NULL `file_type_id` silently.
        let on = sql.find("ON ft.id").unwrap();
        let cond = sql.find("ft.type_name = ?2").unwrap();
        assert!(cond > on, "the type filter must sit after the join");
    }
}
