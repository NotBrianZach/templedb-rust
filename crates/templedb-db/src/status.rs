//! `VCSService.get_status` and `vcs status --all`'s join: the reads
//! underneath the command, without the command.
//!
//! Two functions. [`get_status`] is the five lists and the pending
//! count; [`all_sessions_view`] is the `--all` grouping. Step 57's
//! closing section named exactly these two and `_active_merges` as
//! "the service reads underneath it", and the first two are here.
//!
//! ```text
//! working_state_staleness       step 45   the decision --refresh skips
//! Purpose::Scan                 step 45   the tree it asks about
//! detect_changes, as a plan     step 57   what --refresh would record
//! get_status's lists            step 62   four of the five
//! the --all grouping            step 62
//! the fifth list, `conflicts`   step 63   and the key-set guard
//! _active_merges                step 69   with the 26th table
//! its MERGE UNDERWAY line       step 69
//! the checkout header           step 70   with the 27th table
//! its one to three lines        step 70
//! the rest of _human            step 71   every line, and their order
//! detect_changes, as a write    still open
//! vcs status, the command       step 103  in the CLI, storing nothing
//! ```
//!
//! # Why this was not the command
//!
//! Until step 103. `templedb-cli`'s `status_cmd.rs` is the command now. It
//! passes the refresh to [`get_status_after`] instead of storing it, so
//! what follows about the write still holds for the write.
//!
//! Three things stood between these functions and
//! `templedb-rs vcs status`. **Steps 69, 70 and 71 closed all of them
//! except the write.** What is left is `--refresh` — and, as step 71
//! established while finishing the rendering, the *default* path
//! refreshes too:
//!
//! * ~~**`_active_merges` costs the 26th mirrored table.**~~ Done,
//!   2026-12-13. `vcs_merges` is the 26th table in the subset at nine
//!   of its twenty-three columns, [`active_merges`] is the read and
//!   [`render_active_merges`] is the line it prints. The deferral's
//!   stated grounds held to the last count — the live file holds **0
//!   `vcs_merges` rows** of any status on 2026-12-13, as on 2026-12-05
//!   and 2026-12-12, so the cross-backend digest does compare 0 against
//!   0 — and what changed is that a vacuous digest stopped being read
//!   as no evidence being possible. The rows are generated, on both
//!   engines; see [`active_merges`] and the README's step 69.
//! * **`--refresh` is a write this port cannot perform**, and so is the
//!   path with no flag on it. Step 57 built the plan and stopped;
//!   `Refresh::conflicting_reactivations` is its stated prerequisite.
//!   This matters to the *command* and not to these functions:
//!   `get_status` reads whatever `vcs_working_state` holds and never
//!   refreshes it.
//!
//!   **Step 71 narrowed what "`--refresh`" names here, and it is the
//!   whole command rather than one flag.** Upstream's `else` arm is not
//!   a no-op:
//!
//!   ```text
//!   if args.refresh:            _refresh_working_state(project)
//!   else:
//!       reason = _working_state_staleness(project)
//!       if reason:              print(f"Detecting changes ({reason})...")
//!                               _refresh_working_state(project)
//!   ```
//!
//!   So the default path writes too, whenever
//!   [`crate::working_state_staleness`] returns a reason — and *"tree
//!   changed since last scan"* is the ordinary one, returned every time
//!   the workspace has been edited since the cache was built, which is
//!   every time a user runs this command for the reason users run it.
//!   A port that skipped the refresh would not be a command missing a
//!   flag; it would be a command answering from a stale cache, which is
//!   the exact bug `_working_state_staleness` was written to fix and
//!   whose docstring records it as reporting *No changes* against this
//!   project's own workspace with fourteen edited files in it.
//!
//!   It also means one line of the command's stdout is *not* in
//!   [`render_status`] and cannot be: `Detecting changes (<reason>)...`
//!   is printed by `status()` itself and only on the branch that then
//!   writes, so it belongs to the refresh and arrives with it.
//!
//!   The README named this bullet `--refresh` from step 57 to step 70.
//!   Corrected here rather than quietly: the port's own planning
//!   document read as *one optional flag away* for four steps, and the
//!   difference between that and *every default invocation* is the
//!   difference between a gap and a blocker.
//! * ~~**The checkout header**, the part of the rendering with
//!   substance in it.~~ Done, 2026-12-14. [`checkout_info`] is the six
//!   facts and [`render_checkout_header`] is the one to three lines;
//!   `edit_sessions` is the 27th mirrored table and
//!   [`crate::checkouts::is_writable`] is the predicate behind the
//!   `writable` word. The substance was that `kind`, `owned_by_me` and
//!   `status_tree` are **three resolutions of two different purposes** —
//!   the header resolves `Purpose::Edit` and the scan resolves
//!   `Purpose::Scan`, and upstream's own comment says printing only the
//!   first cost it fourteen edited files reading as *No changes*.
//!   [`status_tree_mismatch`] is the line that says so.
//! * ~~**The rest of the rendering**, which is `_human`'s remaining
//!   `print` calls.~~ Done, 2026-12-14. [`render_status`] is the whole
//!   closure, with the two already-ported blocks composed in rather
//!   than restated.
//!
//!   Step 70 called this "a surface question with nothing left in it
//!   that is a decision", and that was right about the individual format
//!   strings and wrong about the function. Two things in it are
//!   decisions and neither is a format string: `--all` is a **different
//!   second half** rather than an extra block — it prints three of the
//!   five lists, never consults `clean`, and `return`s — and five of
//!   `_human`'s conditions are Python **truthiness** over values that
//!   are not collections, so each has a falsy-but-not-NULL input. See
//!   [`render_status`] for both, with the live exposure measured.
//!
//!   What step 70's sentence *was* right about is that no decision
//!   needed a new read or a new table: this step adds neither.
//!
//! # The session this port will not create, and what it costs
//!
//! Python's `get_status` resolves its session id through
//! `VCSService.get_current_session`, which **creates a row** when
//! nothing matches. This port finds the same session and does not create
//! one for a read (`session.rs`), so
//! [`get_status`] takes `Option<SessionId>` and the `None` arm is
//! ordinary rather than an error.
//!
//! The divergence is smaller than it looks, and the reason is worth
//! stating because it is checkable rather than plausible. A session
//! Python has just created has staged nothing and owns no commits, so
//! against the same database:
//!
//! ```text
//!                          Python, session created    this port, None
//! staged                   []                         []
//! staged_by_others         every staged row           every staged row
//! modified                 unaffected                 unaffected
//! untracked                unaffected                 unaffected
//! conflicts                unaffected                 unaffected
//! pending_session_commits  0                          0
//! session_id               the new row's id           None
//! session_name             '<host>-<sid>-<short-ts>'  None
//! ```
//!
//! So **all five lists and the count agree**, and the whole cost of the
//! refusal is the two identity fields — which is one line of `_human`'s
//! output, printed only `if d.get('session_id')`. Measured, not
//! asserted: `the_no_session_answer_is_a_fresh_sessions_answer` in
//! `crates/templedb-db/tests/status_parity.rs` lets CPython create its
//! session and compares the **eight** non-identity fields of the ten
//! against this port's `None` arm, then asserts that the two it
//! excluded are *set* on CPython's side — which is the half that would
//! otherwise pass if the reference had stopped creating.
//!
//! `conflicts` is in the agreeing column for a reason worth separating
//! from the rest: it has no session filter at all, so it is the one
//! list whose value cannot depend on which session the caller is, let
//! alone on whether there is one.
//!
//! The two identity fields are also the two that could not have been
//! compared even if this port did create a row. Python's implicit name
//! is `f'{host}-{sid}-{short_ts}'` — hostname, session-leader pid and a
//! timestamp — so it is a different string on every run and on every
//! machine. A harness that tried to diff it would be diffing the clock.
//!
//! A `None` session is **not** the same as a session that staged
//! nothing, for one field: `staged_by_others` is
//! `staged_by_session_id IS NOT NULL AND != sid`, and with no `sid` the
//! second conjunct is vacuous. That is the arm taken above and it is
//! the right one — a row staged by somebody is staged by somebody else
//! when you are nobody — but it is a decision and not an identity, so
//! it is spelled out in [`get_status`]'s body rather than left to the
//! `Option` combinator.
//!
//! # Two upstream bugs these lists carry, both reproduced
//!
//! Python's five list comprehensions partition nothing — they are five
//! independent filters over one row set — and two of the gaps that
//! leaves have live rows today. Both are reproduced, because
//! `get_status`'s answer is what the command prints and this port's
//! contract is the command's stdout. Both are reported in the README.
//!
//! * **A staged `added` row is in two lists.** `untracked` filters on
//!   `state == 'added'` alone, with no session filter and no exclusion
//!   of what `staged` already took, so the same path prints under
//!   *Changes to be committed* and again under *Untracked files*.
//!   Live exposure on 2026-12-04 and 2026-12-05 was **2 rows**, both in
//!   `woofs_projects` and both staged by session 1737 —
//!   `src/scripts/syncPoincareSupport.ts` and
//!   `tests/pullSchedules.test.ts`. Recounted on 2026-12-05 for step
//!   63, hours later: **0 rows.** Somebody committed them, which is
//!   what step 60 recorded happening to its evidence and what step
//!   62's own entry predicted about these two in the sentence
//!   beginning "which is one day of survival". The finding is
//!   unchanged — it is a property of the filter, not of the rows — and
//!   this is why the oracle generates the overlap instead of reading
//!   it.
//! * **An unstaged `deleted` row is in none of them.** `modified`
//!   requires `state == 'modified'` and `untracked` requires
//!   `'added'`, so a deletion nobody staged is in no list — and
//!   therefore [`Status::clean`] is true and the command prints
//!   *No changes*. Recounted 2026-12-05 for step 63: **13 live rows
//!   across 4 projects** — `armat-sur` 6, `neko-lan-host` 5,
//!   `woofs_projects` 1 and `bza` 1 — against 74 across 5 earlier the
//!   same day, the difference being `templedb`'s 59 going to 0. `bza`
//!   is still the sharp one and still holds exactly one, so the shape
//!   this port reproduces has held across three counts while the
//!   number has moved by a factor of six.
//!
//! The second is the shape of the bug upstream's own comment in
//! `cli/commands/vcs.py` records having already fixed once, for
//! `staged_by_others`: a list left out of `clean` made `_human` print
//! *No changes* and return before the block that would have shown it.
//! `deleted` is the same omission one list further on, and it is in
//! `clean`'s inputs rather than outside them — which is why no added
//! block would fix it.
//!
//! # The list that was not here
//!
//! **Step 62 ported four of `get_status`'s five lists and the harness
//! agreed it had ported all of them.** `conflicts` —
//! `state == 'conflict'`, no session filter — was missing from
//! [`Lists`], from the loop, and from [`Status::clean`]'s conjuncts,
//! and `status_parity.rs` compared byte-identical over twelve
//! generated databases regardless. Step 63 is that list and the reason
//! the oracle could not see it.
//!
//! The divergence was not cosmetic. `clean` is computed from exactly
//! the lists, and the command prints `No changes` *and returns* on it,
//! so a project whose only pending state was a conflict would have
//! read as clean — while [`crate::commit`] refuses on that same row
//! with "its staged state is 'conflict'". This port already carried
//! that refusal — `vcs commit-staged`'s `check_committable`, step 20 —
//! and then shipped the status layer that cannot mention it, which is
//! upstream's own stated reason for adding the
//! list: *"now that the commit paths refuse on one, a refusal naming a
//! file that status does not mention is undiagnosable."* So the port
//! reproduced one half of a pair and the half it dropped was the
//! diagnosis.
//!
//! **Why the oracle agreed.** `PY_STATUS`'s `KEYS` is a hand-written
//! tuple, and the Python arm prints `KEYS` rather than the dict. A key
//! absent from the tuple is absent from both renderings, so the
//! byte-diff agreed about nine fields and was silent about the tenth.
//! That is the failure mode `status_parity.rs`'s own module doc argues
//! a rendering avoids — "a byte-diff of two renderings cannot agree
//! about a field one side did not print" — and the argument is sound
//! about a *parser* and void against a hand-written key list, because
//! the list decides what each side prints. Fixed by
//! `the_rendered_keys_are_every_key_cpython_returns`, which asks
//! CPython for `sorted(st.keys())` and fails if the tuple does not
//! cover it. The precedent is in this tree twice: `classify_parity.rs`
//! asks CPython for the type table's own name set rather than listing
//! it, and `schema_subset.rs` walks the source rather than importing a
//! list of constants, both on the grounds that a check wired to a list
//! checks the list.
//!
//! **Live exposure is zero, and that is why it survived.** Measured
//! 2026-12-05: 0 of 2,237 `vcs_working_state` rows hold
//! `state = 'conflict'`, and `SELECT DISTINCT state` returns four
//! values — `unmodified`, `added`, `deleted`, `modified` — so the
//! column has never held the fifth. The state is written by `vcs.py`'s
//! merge path, and `vcs_merges` holds 0 rows of any status, so nothing
//! has reached the writer. A sweep row would therefore have agreed
//! too, and so would any harness reading the live file: the only thing
//! that finds this is a generated row, which is what step 63 adds.

use crate::session::SessionId;
use crate::store::Store;
use crate::value::Value;
use crate::workingstate::Refresh;
use anyhow::{Context, Result};
use std::collections::BTreeSet;

/// What `get_status` answers: the five lists, the identity and the
/// pending count.
///
/// `has_branch` is the discriminant and not a flag on an otherwise
/// populated struct, because Python's early return leaves **six of its
/// ten keys absent** from the dict rather than null — `branch`,
/// `session_id`, `session_name`, `pending_session_commits`,
/// `staged_by_others` and `conflicts`. The command's `status['branch']`
/// would raise, and it never evaluates it because
/// `if not status['has_branch']` returns first. [`Status::NoBranch`] is
/// that shape in a type: nothing to read because there was nothing to
/// compute.
///
/// *This said five of nine and named five until step 63, which is the
/// miscount the module doc's* The list that was not here *is about: the
/// two numbers were counted off a dict whose tenth key nobody had read.
/// Corrected in place with the correction visible, because the wrong
/// number is the evidence.*
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// The project resolves to no branch at all, by either route.
    ///
    /// Python's `{'has_branch': False, 'staged': [], 'modified': [],
    /// 'untracked': []}` — four keys of ten, and note that
    /// `staged_by_others` and `conflicts` are two of the six missing:
    /// they are the *lists* this return forgets, which is upstream
    /// having added a fourth and then a fifth list and not revisited
    /// the early return either time. Unreachable from the command,
    /// which refuses with `NO_BRANCH` before reading any list, so
    /// neither omission has ever been visible. Carried as a variant
    /// with no lists rather than as three empty vectors, so a caller
    /// cannot read the forgotten fields at all.
    NoBranch,
    /// The ordinary answer.
    Branch(Lists),
}

/// The five lists, the identity and the count, for a project that has a
/// branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lists {
    /// `vcs_branches.branch_name` of the branch the lists are about.
    pub branch: String,
    /// The branch's id. Not in Python's dict — its `status` dict carries
    /// the name only — and carried here because the `--all` join and
    /// the pending count are both branch-scoped and a caller that had
    /// to re-resolve would be free to resolve differently.
    pub branch_id: i64,
    /// The session the caller named, or `None`.
    ///
    /// Python cannot be `None` here: it creates. See the module doc for
    /// what the difference costs, which is this field and the next.
    pub session_id: Option<i64>,
    /// `vcs_sessions.name`, which is NULL for an implicitly created
    /// session. So `None` means two different things — no session named,
    /// or a session with no name — exactly as Python's
    /// `status.get('session_name')` does, and the command renders both
    /// as `unnamed`.
    pub session_name: Option<String>,
    /// Staged by the caller's session. Empty when there is none.
    pub staged: Vec<String>,
    /// Staged by some other session, including an ended one.
    pub staged_by_others: Vec<String>,
    /// `state = 'modified'` and staged by nobody.
    pub modified: Vec<String>,
    /// `state = 'added'`, whoever staged it. See the module doc.
    pub untracked: Vec<String>,
    /// `state = 'conflict'`, whoever staged it.
    ///
    /// The **fifth** list, and step 62 shipped without it — see the
    /// module doc's *The list that was not here*. Like [`Self::
    /// untracked`] it has no session filter, so a conflict somebody
    /// staged is in this list and in [`Self::staged`]; unlike it, the
    /// overlap has no live rows, because nothing has ever written the
    /// state.
    pub conflicts: Vec<String>,
    /// The caller's unpublished commits on this branch. 0 with no
    /// session, which is also Python's answer for a session it just
    /// created.
    pub pending_session_commits: i64,
}

impl Lists {
    /// The five conjuncts of the command's `clean`.
    ///
    /// Split out of [`Status::clean`] by step 71, which needed it: the
    /// renderer's `if d['clean']` arm is a function of the lists and
    /// nothing else, and [`Status::clean`] cannot be called with a
    /// [`Lists`] in hand. [`Status::clean`] delegates here, so the five
    /// conjuncts still exist once and `clean_reads_every_one_of_the_five_lists`
    /// still sabotages this body.
    ///
    /// See [`Status::clean`] for every argument about what it counts and
    /// what it is still deliberately wrong about.
    pub fn clean(&self) -> bool {
        self.staged.is_empty()
            && self.modified.is_empty()
            && self.untracked.is_empty()
            && self.staged_by_others.is_empty()
            && self.conflicts.is_empty()
    }
}

impl Status {
    /// The command's `clean`, which is a function of exactly the five
    /// lists and is therefore here rather than at the call site.
    ///
    /// Hoisted deliberately, and it is a structural divergence worth
    /// naming: Python computes this in `cli/commands/vcs.py`'s `data`
    /// dict, not in `get_status`. It lives next to its inputs because
    /// the one bug it has had was an input it did not read —
    /// `staged_by_others` was left out, so `_human` printed *No
    /// changes* and returned before its own "Staged in other sessions"
    /// block, making that block unreachable in the single case it
    /// exists for. A renderer is free to get that wrong again; the five
    /// lists are not.
    ///
    /// **And hoisting it did not stop the bug recurring.** Step 62
    /// wrote this function with four conjuncts against a reference that
    /// has five, so for one step this port reproduced upstream's
    /// original defect — `conflicts` left out of `clean` — in the
    /// function hoisted to prevent exactly that. Proximity to the
    /// inputs is worth less than a check that counts them, which is
    /// what the module doc's *The list that was not here* concludes and
    /// what `the_rendered_keys_are_every_key_cpython_returns` now does.
    ///
    /// Still wrong about `deleted`, on purpose. See the module doc: an
    /// unstaged deletion is in none of the five lists, so this returns
    /// `true` for the 13 live rows in that state. Reproduced because it
    /// is what the command prints.
    ///
    /// [`Status::NoBranch`] is **not** clean and not unclean — the
    /// command refuses before asking — so this returns `false` for it,
    /// which is the answer that cannot be mistaken for "nothing to
    /// report".
    pub fn clean(&self) -> bool {
        match self {
            Status::NoBranch => false,
            Status::Branch(l) => l.clean(),
        }
    }

    /// The lists, when there are any.
    pub fn lists(&self) -> Option<&Lists> {
        match self {
            Status::NoBranch => None,
            Status::Branch(l) => Some(l),
        }
    }
}

/// `VCSService.get_status`, with the session accepted rather than
/// resolved.
///
/// One query and five filters over its rows, which is Python's shape and
/// not a simplification of it: the partition could be five `WHERE`
/// clauses, and keeping it as one read means the five lists are
/// guaranteed to describe one snapshot. That matters more here than it
/// usually does, because `--refresh` rewrites this table and the
/// command's own refresh runs just before this call.
///
/// `ORDER BY pf.file_path` is Python's and is the only ordering any of
/// the five lists has. It is a total order on the result — `file_path`
/// is `UNIQUE(project_id, file_path)` and this query is scoped to one
/// project — so the two backends cannot disagree and no tie-break of
/// this port's own is needed. That is the opposite of step 23's
/// `intent list` and the difference is the uniqueness, not the
/// `ORDER BY`.
pub fn get_status(
    store: &dyn Store,
    project_id: i64,
    session: Option<SessionId>,
) -> Result<Status> {
    get_status_after(store, project_id, session, None)
}

/// [`get_status`] as it would answer once `refresh` had been stored.
///
/// The refresh rewrites the default branch's rows and the lists are read
/// from the active branch's, so it counts only when those are the same.
pub fn get_status_after(
    store: &dyn Store,
    project_id: i64,
    session: Option<SessionId>,
    refresh: Option<&Refresh>,
) -> Result<Status> {
    // Python's `get_current_branch`, which is `get_active_branch` and
    // then `get_default_branch` if that was None. One call here, which
    // is `crate::vcs::active_branch` — the same function `vcs log`'s
    // advisory and `vcs diff` resolve through, so the three cannot
    // drift apart.
    //
    // Dropping the second fallback is a deliberate narrowing, and the
    // first draft of this comment called it dead code, which is not
    // quite true. `get_active_branch` already falls back to
    // `WHERE is_default = 1` in SQL, so it returns None only when that
    // row is absent — and `get_default_branch` then asks the same
    // question in Python, `next(b for b in branches if
    // b.get('is_default'))`, which is **truthiness** rather than
    // `= 1`. The two disagree on exactly one input: a branch whose
    // `is_default` is truthy and not 1. `BOOLEAN` in SQLite is an
    // INTEGER with no constraint, so `is_default = 2` is a state the
    // file can hold, and on it Python resolves a branch where this
    // returns [`Status::NoBranch`].
    //
    // Measured 2026-12-05 over all 23 live `vcs_branches` rows: 19
    // hold the integer 1 and 4 hold the integer 0. **0 rows are
    // truthy-but-not-1**, and no writer in either implementation
    // produces one — upstream's inserts spell `is_default` as `1` or
    // `0`. So the divergence has no reachable input today, which is
    // why it is a narrowing recorded here rather than a second query:
    // reproducing it would mean a second round trip on every call to
    // cover a value nothing writes. Named rather than called dead,
    // because "no live row" and "unreachable" are different claims and
    // this README has been wrong in that exact direction before.
    let Some(branch_id) = crate::vcs::active_branch(store, project_id)? else {
        return Ok(Status::NoBranch);
    };
    let branch = store
        .query_opt(
            "SELECT branch_name FROM vcs_branches WHERE id = ?1",
            &[Value::from(branch_id)],
        )
        .context("reading the active branch's name")?;
    // A branch id with no row is not reachable through `active_branch`,
    // which resolves the id *from* a join on `vcs_branches` in both of
    // its arms. Treated as absent rather than unwrapped, because the
    // alternative is a panic on a database state no comment can rule
    // out for ever.
    let Some(branch) = branch else {
        return Ok(Status::NoBranch);
    };
    let branch = branch.get_string(0)?;

    // State, the session that staged it, and the path.
    let rows: Vec<(String, Option<i64>, String)> = match refresh {
        Some(r) if r.branch_id == branch_id => r
            .records
            .iter()
            .map(|r| (r.state.clone(), r.staged_by_session_id, r.file_path.clone()))
            .collect(),
        _ => {
            let stored = store
                .query(
                    "SELECT ws.state, ws.staged_by_session_id, pf.file_path
                       FROM vcs_working_state ws
                       JOIN project_files pf ON ws.file_id = pf.id
                      WHERE ws.project_id = ?1 AND ws.branch_id = ?2
                      ORDER BY pf.file_path",
                    &[Value::from(project_id), Value::from(branch_id)],
                )
                .context("reading the working state")?;
            stored
                .iter()
                .map(|r| Ok((r.get_string(0)?, r.get_opt_i64(1)?, r.get_string(2)?)))
                .collect::<Result<_>>()?
        }
    };

    let sid = session.map(SessionId::get);
    let mut staged = Vec::new();
    let mut staged_by_others = Vec::new();
    let mut modified = Vec::new();
    let mut untracked = Vec::new();
    let mut conflicts = Vec::new();
    for (state, owner, path) in rows {
        // Five independent filters, not a partition — Python's, and the
        // two overlaps it leaves are the module doc's two findings. A
        // `match` here would be the tidy version and would answer
        // differently for a staged `added` row.
        //
        // Five and not four since step 63. The count is load-bearing in
        // a way a reading cannot check, which is why the oracle now
        // asks CPython how many keys its dict has rather than being
        // told: a filter this loop omits is a list the port reports
        // empty, and an empty list is a plausible answer.
        //
        // `owner == sid` is the one place the `Option` is not Python's
        // `==`: with no session, `sid` is None and `owner` may be None
        // too, and `None == None` would put every *unstaged* row in
        // `staged`. So the comparison is explicitly on a named session.
        if let (Some(owner), Some(sid)) = (owner, sid) {
            if owner == sid {
                staged.push(path.clone());
            }
        }
        if owner.is_some() && owner != sid {
            staged_by_others.push(path.clone());
        }
        if owner.is_none() && state == "modified" {
            modified.push(path.clone());
        }
        if state == "added" {
            untracked.push(path.clone());
        }
        // No session filter, exactly as `untracked` has none, so a
        // staged conflict is in this list and in `staged`. Upstream's
        // third overlap and the only one with no live rows: the state
        // is written by `vcs.py`'s merge path and `vcs merge` has never
        // conflicted, so the column has held four of its five values
        // and never this one.
        if state == "conflict" {
            conflicts.push(path.clone());
        }
    }

    // Python counts unconditionally because it always has a session.
    // With none there is nothing to count and no commit can belong to
    // it, which is 0 by the same arithmetic rather than by a shortcut:
    // `session_id = NULL` matches no row under SQL's three-valued
    // logic, so running the query would also return 0. Skipped because
    // a query whose answer is known is a query that can start being
    // wrong.
    let pending_session_commits = match session {
        Some(s) => crate::vcs::pending_in_session(store, project_id, s)?,
        None => 0,
    };

    let session_name = match session {
        Some(s) => store
            .query_opt(
                "SELECT name FROM vcs_sessions WHERE id = ?1",
                &[Value::from(s.get())],
            )
            .context("reading the session's name")?
            .map(|r| r.get_opt_string(0))
            .transpose()?
            .flatten(),
        None => None,
    };

    Ok(Status::Branch(Lists {
        branch,
        branch_id,
        session_id: sid,
        session_name,
        staged,
        staged_by_others,
        modified,
        untracked,
        conflicts,
        pending_session_commits,
    }))
}

/// One session's staged files, as `vcs status --all` groups them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionGroup {
    pub session_id: i64,
    /// NULL for an implicitly created session; the command renders it
    /// as `unnamed`.
    pub name: Option<String>,
    /// `vcs_sessions.author`, which is `NOT NULL` live — carried as an
    /// `Option` anyway because the command interpolates it directly.
    /// Upstream's header is
    /// `f"\nSession #{g['sid']} ({label}) [{state}] — " f"{g['author']}:"`,
    /// and the asymmetry inside that one line is the argument: `label`
    /// is `g['name'] or 'unnamed'` and the author has no fallback at
    /// all, so a port that unwrapped would panic where Python prints
    /// `None`.
    pub author: Option<String>,
    /// `ended_at`. The command needs only whether it is set, but the
    /// value is carried rather than a bool: `_active_merges` nearby
    /// shows what truncating a timestamp at the read costs, and a
    /// renderer that later wants the date should not need a second
    /// query.
    pub ended_at: Option<String>,
    /// Staged paths, in `file_path` order within the group.
    pub files: Vec<String>,
}

impl SessionGroup {
    /// `'ended' if g['ended'] else 'active'`.
    ///
    /// Python's truthiness, not a null check: an `ended_at` of `''`
    /// reads as *active* there, and does here. No live row holds one —
    /// the column is NULL or a timestamp across all 1,434 sessions
    /// counted 2026-12-05 — so this is reproduced on the strength of
    /// being on stdout rather than on the strength of being reachable.
    /// That count was 1,742 the day before: `vcs session prune` deletes
    /// rows, so this is one of the few numbers in this tree that moves
    /// *down*, and a floor read as a ceiling would be the wrong
    /// mistake to make about it.
    pub fn state(&self) -> &'static str {
        match self.ended_at.as_deref() {
            Some("") | None => "active",
            Some(_) => "ended",
        }
    }
}

/// `vcs status --all`: every staged row in the project, grouped by the
/// session that staged it.
///
/// **Not branch-scoped**, which is Python's and reads like an oversight
/// next to [`get_status`] two functions up: that one filters
/// `ws.branch_id = ?` and this one does not, so `--all` shows staged
/// work from branches the default view cannot mention. Kept, because
/// the rows are on stdout. The join to `vcs_sessions` is inner, so a
/// row staged by a session whose row is gone disappears from this view
/// — also Python's, and the reason the counts here can be lower than
/// [`Lists::staged_by_others`]'s.
///
/// Python builds its groups by iterating a flat result and keying a
/// dict, which preserves first-appearance order; the `ORDER BY vs.id,
/// pf.file_path` makes that id order. Reproduced by grouping the same
/// way rather than by sorting afterwards, so the two agree by
/// construction on a result the engine returned in a different order.
pub fn all_sessions_view(store: &dyn Store, project_id: i64) -> Result<Vec<SessionGroup>> {
    all_sessions_view_after(store, project_id, None)
}

/// [`all_sessions_view`] as it would answer once `refresh` had been stored.
///
/// A refresh stages nothing and moves nothing between sessions. It keeps a
/// staged row or drops it, so this only leaves out the ones it drops.
pub fn all_sessions_view_after(
    store: &dyn Store,
    project_id: i64,
    refresh: Option<&Refresh>,
) -> Result<Vec<SessionGroup>> {
    let kept: Option<(i64, BTreeSet<i64>)> = refresh.map(|r| {
        let ids = r.records.iter().filter(|r| r.preserved);
        (r.branch_id, ids.filter_map(|r| r.file_id).collect())
    });
    let rows = store
        .query(
            "SELECT vs.id, vs.name, vs.author, vs.ended_at, pf.file_path,
                    ws.branch_id, ws.file_id
               FROM vcs_working_state ws
               JOIN project_files pf ON ws.file_id = pf.id
               JOIN vcs_sessions vs ON ws.staged_by_session_id = vs.id
              WHERE ws.project_id = ?1
              ORDER BY vs.id, pf.file_path",
            &[Value::from(project_id)],
        )
        .context("reading every session's staged files")?;

    let mut groups: Vec<SessionGroup> = Vec::new();
    for row in &rows {
        if let Some((branch, files)) = &kept {
            if row.get_i64(5)? == *branch && !files.contains(&row.get_i64(6)?) {
                continue;
            }
        }
        let session_id = row.get_i64(0)?;
        let path = row.get_string(4)?;
        // `groups.last_mut()` and not a lookup over the whole vector:
        // the `ORDER BY vs.id` makes one session's rows contiguous, so
        // the dict Python keys can be a run here. A `find` would agree
        // on this result and would also agree if the ordering were
        // dropped, which is the kind of agreement that hides the day
        // the ordering is dropped.
        match groups.last_mut() {
            Some(g) if g.session_id == session_id => g.files.push(path),
            _ => groups.push(SessionGroup {
                session_id,
                name: row.get_opt_string(1)?,
                author: row.get_opt_string(2)?,
                ended_at: row.get_opt_string(3)?,
                files: vec![path],
            }),
        }
    }
    Ok(groups)
}

/// One row of `_active_merges`: a merge that has not reached a terminal
/// state.
///
/// Eight fields, which is the SELECT list. Seven of them reach stdout
/// through [`render_active_merges`]; [`Self::auto_merged_count`] is the
/// eighth and reaches it through nothing, which is upstream's shape and
/// is carried for the reason given on that field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveMerge {
    pub id: i64,
    /// `'in_progress'` or `'conflicted'`. The other two values the live
    /// CHECK allows — `'completed'` and `'abandoned'` — are what the
    /// filter excludes, so this is never either of them.
    pub status: String,
    /// The branch *name*, denormalised live so the record survives the
    /// branch. `NOT NULL` there and here.
    pub source_branch: String,
    pub target_branch: String,
    /// Nullable live. The renderer's `or '?'` is the only thing between
    /// that and a `None` on stdout.
    pub author: Option<String>,
    /// `NOT NULL` live, so a `String` — but **not** a non-empty one, and
    /// the difference is visible twice below. `''` is a value the column
    /// can hold, [`crate::clock::sqlite_datetime`] returns `None` for it
    /// so it sorts with the unparseable rows, and the renderer's
    /// `(mg['started_at'] or '')[:16]` prints nothing for it.
    pub started_at: String,
    pub conflict_count: i64,
    /// Read by `_active_merges`, printed by nothing.
    ///
    /// Upstream's SELECT names it and its `_human` loop does not use it,
    /// so the only consumer is `vcs status --json`, where the whole dict
    /// is emitted. Carried here — and in the subset's DDL — because the
    /// contract this port holds itself to is the command's output in
    /// *both* forms, and a column dropped on the grounds that the human
    /// renderer ignores it would be a silent divergence in the JSON one.
    pub auto_merged_count: i64,
}

/// `cli/commands/vcs.py`'s `_active_merges`: the merges `vcs status`
/// warns about.
///
/// Step 69, and the read steps 62, 66, 67 and 68 all deferred. It is the
/// last of the three things standing between [`get_status`] and
/// `templedb-rs vcs status`; see the module doc for the other two.
///
/// # The ordering is not in the SQL, and could not be
///
/// Upstream's is `ORDER BY datetime(started_at)`. That is a SQLite
/// function Postgres does not have, so this sorts in Rust on
/// [`crate::clock::sqlite_datetime`] — the same decision, and the same
/// reasoning, as `clock.rs`'s `julianday` arithmetic one query over. The
/// SQL that *is* here orders by `id`, which both engines spell
/// identically, and the Rust sort is stable, so the result is
/// `(datetime(started_at) ASC, id ASC)`.
///
/// Dropping the function and sorting on the raw column is not an
/// available shortcut: measured 2026-12-13 over seven generated rows,
/// the two orders share no position. See
/// [`crate::clock::sqlite_datetime`] for the numbers.
///
/// **`NULL`s first, which is SQLite's and is reproduced by the type.**
/// `datetime()` returns NULL for a string it cannot read, SQLite sorts
/// NULL before everything in `ASC`, and `Option<String>`'s `Ord` puts
/// `None` before every `Some`. The agreement is by construction rather
/// than by a `NULLS FIRST` clause nobody can write here — and it is the
/// opposite of the `DESC`-on-nullable problem `checkouts::active` had
/// until step 87, because the comparison never reaches either engine.
/// That one needed a clause spelled in SQL and a cross-engine case table
/// to hold it; this one cannot have either, and gets the same answer
/// from `Option`'s `Ord`.
///
/// # The tie-break is this port's own
///
/// `datetime(started_at)` is not unique and upstream adds no second key,
/// so for rows that tie, upstream's order is whatever its engine
/// returns — unspecified by SQL. This port is `id ASC` inside a tie
/// group, which SQLite happened to produce as well when it was measured
/// (ids 3, 4 and 5, inserted in descending order, came back ascending),
/// but a coincidence is not a contract. Named as a divergence, confined
/// by `the_tie_break_is_confined_to_the_rows_datetime_leaves_tied` in
/// `status_parity.rs`, and narrower than `intent list`'s and
/// `admin checkout-gc`'s equivalents in one way worth stating: nothing
/// truncates this list, so a tie-break cannot change *which* merges are
/// printed the way a `[:3]` slice can.
///
/// # Two divergences from upstream, both stated
///
/// * **An error propagates.** Upstream wraps the whole query in
///   `except Exception: logger.debug(...); return []`, with the stated
///   reason that it "is read on a hot path that must keep working on a
///   database one migration behind". This port's `vcs_merges` is in the
///   subset's own DDL on both backends, so "one migration behind" is a
///   state neither of its databases reaches; and the direction of harm
///   points the other way from step 68's debris guard. Swallowing here
///   means printing no warning about an unfinished merge, which
///   upstream's own comment calls "the single most important thing to
///   know before touching a branch". A read that cannot answer should
///   say so rather than answer *nothing pending*.
/// * **No `datetime(started_at)` in the SQL**, which is the section
///   above and is a divergence in the statement rather than in the
///   answer.
///
/// # Live exposure is zero, for the third count running
///
/// `vcs_merges` holds **0 rows of any status** — measured 2026-12-05 for
/// step 62, 2026-12-12 for step 68 and 2026-12-13 for this one. So every
/// claim above is evidenced by generated rows and by nothing that reads
/// this machine, which is step 60's conclusion and the reason the oracle
/// builds its own corpus on both engines.
pub fn active_merges(store: &dyn Store, project_id: i64) -> Result<Vec<ActiveMerge>> {
    let rows = store
        .query(
            "SELECT id, status, source_branch, target_branch, author,
                    started_at, conflict_count, auto_merged_count
               FROM vcs_merges
              WHERE project_id = ?1
                AND status IN ('in_progress', 'conflicted')
              ORDER BY id",
            &[Value::from(project_id)],
        )
        .context("reading the active merges")?;

    let mut merges = Vec::with_capacity(rows.len());
    for row in &rows {
        merges.push(ActiveMerge {
            id: row.get_i64(0)?,
            status: row.get_string(1)?,
            source_branch: row.get_string(2)?,
            target_branch: row.get_string(3)?,
            author: row.get_opt_string(4)?,
            started_at: row.get_string(5)?,
            conflict_count: row.get_i64(6)?,
            auto_merged_count: row.get_i64(7)?,
        });
    }
    // `sort_by_cached_key` and not `sort_by`: it is stable, which is
    // what makes the `ORDER BY id` above the tie-break, and it computes
    // the key once per row rather than twice per comparison. The key
    // allocates a `String` for every parseable stamp, which is the only
    // reason caching is worth naming at all.
    merges.sort_by_cached_key(|m| crate::clock::sqlite_datetime(&m.started_at));
    Ok(merges)
}

/// `_human`'s merge loop: one `MERGE UNDERWAY` line per active merge.
///
/// `Vec<String>` rather than printing, which is
/// [`crate::render_debris`]'s shape and is here for its reason — the
/// renderer is testable and the stream is the caller's choice. Empty
/// when there is nothing underway, so the caller needs no guard;
/// upstream's `for mg in d.get('active_merges') or []` is the same
/// non-decision.
///
/// Upstream's statement, which this reproduces exactly:
///
/// ```text
/// f"MERGE UNDERWAY: #{mg['id']} [{mg['status']}] "
/// f"{mg['source_branch']} -> {mg['target_branch']}, "
/// f"started {(mg['started_at'] or '')[:16]}"
/// f" by {mg['author'] or '?'} — "
/// f"{mg['conflict_count']} conflict(s). "
/// f"`templedb vcs merge-show {mg['id']}`"
/// ```
///
/// Three details in it are decisions rather than formatting, and all
/// three are reachable:
///
/// * **`[:16]` is over the raw column, not the sort key.** So a stamp
///   written with a `T` separator prints `2026-12-01T09:30` while
///   sorting as `2026-12-01 09:30:00`, and one carrying a zone offset
///   prints the local-looking text while sorting as the instant. The
///   port must not tidy that up: the slice and the sort read the same
///   column for different purposes and upstream normalises only one of
///   them.
/// * **The slice is by code point.** Python's `[:16]` on a `str`
///   counts characters, so this is `chars().take(16)` and not
///   `&s[..16]`, which would panic mid-character on a stamp holding
///   one. The column is TEXT with no CHECK, so "a timestamp is ASCII"
///   is a fact about today's zero rows.
/// * **`or '?'` and `or ''` are truthiness**, so an empty `author`
///   prints `?` exactly as a NULL one does, and an empty `started_at`
///   prints nothing — leaving `started  by`, with the two spaces
///   upstream's own concatenation produces. Reproduced, double space
///   included, because it is on stdout.
///
/// [`ActiveMerge::auto_merged_count`] is read and not printed. That is
/// upstream's, and the field's own documentation says why it is carried
/// regardless.
pub fn render_active_merges(merges: &[ActiveMerge]) -> Vec<String> {
    merges
        .iter()
        .map(|m| {
            let started: String = m.started_at.chars().take(16).collect();
            let author = match m.author.as_deref() {
                Some("") | None => "?",
                Some(a) => a,
            };
            format!(
                "MERGE UNDERWAY: #{} [{}] {} -> {}, started {started} by {author} — \
                 {} conflict(s). `templedb vcs merge-show {}`",
                m.id, m.status, m.source_branch, m.target_branch, m.conflict_count, m.id
            )
        })
        .collect()
}

/// The `Checkout:` header's facts — `vcs status`' `checkout_info` dict.
///
/// Step 70. Six fields, which is every key upstream's dict has, and the
/// membership is checked against the reference rather than transcribed:
/// `the_header_keys_are_every_key_cpython_returns` in
/// `status_parity.rs`. Step 63 is why — a hand-written key list was
/// short by one and both sides of a byte-diff printed the same nine of
/// ten.
///
/// Two of the six reach no renderer in this port, and both are carried:
/// see [`CheckoutInfo::edit_session_started`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutInfo {
    /// The tree the header **names**, which is `Purpose::Edit`'s. Not
    /// necessarily the tree the lists below it describe; that is
    /// [`CheckoutInfo::status_tree`]'s whole subject.
    pub path: String,
    /// [`crate::checkouts::is_writable`] of [`CheckoutInfo::path`] —
    /// a question about the tree's mode, not about this caller's
    /// permissions. See that function.
    pub writable: bool,
    /// Migration 113's `kind`, verbatim and `Option` because the column
    /// is nullable. Upstream compares it with `==` against three
    /// literals and falls through to `unclassified`, so a NULL and an
    /// unrecognised string take the same arm — which is why this is not
    /// [`crate::checkouts::CheckoutKind`]: that enum has no fourth
    /// variant for "whatever the row said", and coercing a row into one
    /// of three buckets here would lose exactly the distinction the
    /// renderer's `else` is for.
    pub kind: Option<String>,
    /// Whether the **resolved row's** `session_id` is this caller's.
    ///
    /// Three things have to hold, and upstream spells all three:
    /// `bool(checkout_row and checkout_row.get('session_id') is not None
    /// and checkout_row['session_id'] == _current_session_id())`. So a
    /// row with a NULL owner is not owned by a caller with no session —
    /// `None == None` would otherwise be `True` in Python and
    /// `Option<i64>` equality would otherwise be `true` in Rust, and
    /// both would call every unowned workspace *yours*.
    ///
    /// **`_current_session_id` and not `get_current_session`**, which is
    /// upstream's own comment and this port's step 16 rule at the same
    /// time: the first never creates a session row and the second does,
    /// and `vcs status` must not open a session just by asking whose
    /// workspace this is. [`crate::checkouts::current_session`] is the
    /// port of the first.
    pub owned_by_me: bool,
    /// `edit_sessions.started_at` for this project, or `None`.
    ///
    /// **Read by upstream and printed by nothing.** `_human` never
    /// mentions it, so the only way it reaches a user is
    /// `vcs status --json`. Carried for
    /// [`ActiveMerge::auto_merged_count`]'s reason, which step 69
    /// established the day before this field arrived: the contract is
    /// the command's output in *both* forms, and a field dropped
    /// because the human renderer ignores it is a silent divergence in
    /// the other one. It is the whole reason `edit_sessions` is the
    /// 27th mirrored table.
    pub edit_session_started: Option<String>,
    /// The tree the lists below the header are **actually about**, when
    /// it is not the one named in it. `None` when they agree, which is
    /// the ordinary case.
    ///
    /// See [`status_tree_mismatch`] for why the two differ at all and
    /// for the incident upstream's comment attributes to printing only
    /// the first of them.
    pub status_tree: Option<String>,
}

/// `_status_tree_mismatch`: the scan tree's path when it is not the one
/// being displayed.
///
/// # Two purposes, one command, and fourteen files that read as clean
///
/// The header resolves [`Purpose::Edit`](crate::checkouts::Purpose),
/// which **adopts** the newest edit workspace even when no live session
/// owns it. The scan resolves
/// [`Purpose::Scan`](crate::checkouts::Purpose), which refuses an
/// unowned workspace and falls back to the canonical tree. So the two
/// disagree exactly when a workspace is adoptable but not owned — and
/// upstream's comment says what printing only the first of them cost:
/// `vcs status` named the edit workspace in its header and then
/// reported the *canonical* tree's state underneath it, which is "how
/// fourteen edited files read as *No changes* even once the cache was
/// being invalidated correctly".
///
/// Upstream reports the mismatch rather than resolving it away, and
/// says why in the same comment: making `PURPOSE_SCAN` accept an
/// adopted workspace "is the change that manufactured 63 deletions on
/// `bza`". This port reproduces the report, not a repair.
///
/// # `None` means two different things upstream and one here
///
/// Upstream's first two lines are `except ValueError: return None` and
/// `if scan is None: return None`. The second is **unreachable**:
/// `_scan_tree` is `SyncManager.get_checkout_path(PURPOSE_SCAN)`, which
/// either returns a `Path` or raises — it has no `None` return on any
/// path. Reported as an upstream finding and collapsed here, because
/// `scan: Option<&str>` carries the reachable case (`checkout_root`
/// returning `None`, which is the port of that `ValueError`) and a
/// second arm for an unreachable one would be untested code pretending
/// to be a decision.
///
/// # The comparison, and why `canonicalize` is equivalent rather than
/// approximate
///
/// Upstream is `Path(scan).resolve() == Path(shown).resolve()`, with
/// `except OSError: same = str(scan) == str(shown)`. `resolve()` is
/// **non-strict**, so a path that does not exist still comes back
/// absolute and symlink-resolved as far as possible, where Rust's
/// `fs::canonicalize` returns `Err`. That looks like a divergence and
/// is not, for a reason that is a property of the caller:
///
/// * `shown` has already passed [`crate::checkouts::path_exists`] —
///   [`checkout_info`] builds nothing otherwise — so `canonicalize`
///   succeeds on it.
/// * If `scan` exists, both canonicalize and the comparison is
///   upstream's exactly: for an existing path, strict and non-strict
///   `realpath` agree.
/// * If `scan` does **not** exist, upstream's answer is always *not
///   same*. Its resolved form cannot equal `shown`'s, because `shown`'s
///   is a path that exists and `scan`'s is one that does not — and a
///   `scan` whose components resolve onto an existing directory is a
///   `scan` that exists. This port takes the `OSError` arm instead and
///   compares the raw strings, which is also always *not same*: equal
///   strings would mean `scan` is `shown`, which exists.
///
/// So the two agree on every input, and the argument is about
/// reachability rather than about `realpath`. Pinned against CPython
/// over a seven-case tree by
/// `the_status_tree_mismatch_is_cpythons_over_a_generated_tree`.
///
/// **One divergence survives it and is stated rather than closed.** If
/// an *ancestor* of `scan` is search-denied, `canonicalize` fails with
/// `EACCES` where CPython's `posixpath.realpath` catches the error from
/// `readlink`, treats the component as a plain directory and continues
/// textually. Two paths that name one directory through such an
/// ancestor — `/x/dir` and `/x/dir/` — would then be *same* upstream
/// and *not same* here. Closing it means a non-strict `realpath` in
/// Rust, which is fifty lines of symlink-loop bookkeeping serving one
/// unreachable-in-practice case. Live exposure, measured 2026-12-13
/// over all **42** `checkouts` rows: every one of them exists, every
/// one canonicalizes, and **0** of them differ from their own
/// `realpath` — so no live path even involves a symlink, let alone a
/// search-denied ancestor. The direction is also the mild one: the port
/// prints an extra explanatory line, where the opposite error is the
/// silence that cost upstream fourteen files.
pub fn status_tree_mismatch(scan: Option<&str>, shown: &str) -> Option<String> {
    let scan = scan?;
    let same = match (real_path(scan), real_path(shown)) {
        (Some(a), Some(b)) => a == b,
        // Python's `except OSError` arm, verbatim: compare the strings
        // it was handed and not the ones it could not resolve.
        _ => scan == shown,
    };
    if same {
        None
    } else {
        Some(scan.to_string())
    }
}

/// `Path(p).resolve()` for a path that exists, `None` otherwise.
///
/// The `''` arm is [`crate::checkouts::path_exists`]', and it is here
/// for the same reason: `pathlib` normalises `''` to `'.'` at
/// construction, so `Path('').resolve()` is the working directory and
/// not an error.
fn real_path(p: &str) -> Option<String> {
    let probe = if p.is_empty() { "." } else { p };
    std::fs::canonicalize(probe)
        .ok()
        .map(|c| c.to_string_lossy().into_owned())
}

/// The header's six facts, assembled the way `vcs status` assembles
/// them.
///
/// `rows` is [`crate::checkouts::active`]'s output and is resolved
/// **twice** — once for `Purpose::Edit` and once for `Purpose::Scan` —
/// which is upstream's shape and not a redundancy: the two answers are
/// the header and the thing the header may have to disclaim. Upstream
/// resolves the display tree exactly once for a stated reason of its
/// own ("calling get_checkout_path as well would run resolve() a second
/// time and print its adopted-a-stale-tree warning twice"), and that
/// reason does not transfer, because this port emits no such warning —
/// [`crate::checkouts::resolve`] is a pure function over rows.
///
/// # `Err` is upstream's `ValueError`, which is an exit rather than a
/// blank header
///
/// `get_checkout_path` raises when nothing resolves and `repo_url` is
/// absent or carries a `://`, and `status()`'s `except Exception` turns
/// that into `Failed to get status: No active checkout found for
/// project <slug>` on stderr with a non-zero exit. So it is **not** the
/// same outcome as "the path does not exist", which is `Ok(None)` and a
/// command that prints its lists with no header at all. The two are one
/// line apart upstream and collapsing them would make a project with no
/// checkout row print a status instead of failing.
///
/// # The filesystem is read here rather than injected
///
/// Three predicates run against the real tree: `is_dir` inside
/// [`crate::checkouts::resolve`], `exists` as the gate and
/// `is_writable` for the word. They are the concrete functions in
/// `checkouts.rs`, each pinned against CPython on its own, following
/// `tree.rs`' precedent — `walk_tree` and `newest_mtime` read the disk
/// too. `is_live` stays injected because it is a *database* question
/// and `resolve` has always taken it that way.
pub fn checkout_info(
    slug: &str,
    rows: &[crate::checkouts::Checkout],
    repo_url: Option<&str>,
    session: Option<SessionId>,
    edit_started: Option<&str>,
    is_live: &dyn Fn(i64) -> bool,
) -> Result<Option<CheckoutInfo>> {
    use crate::checkouts::{self, Purpose};
    let is_dir = |p: &str| std::path::Path::new(p).is_dir();

    // Upstream's `sync_mgr.get_checkout_row()`, whose default purpose is
    // EDIT. The *row* and not just its path, because `kind` and
    // `session_id` are two of the six facts and `get_checkout_path`
    // throws both away — which is the gap upstream's own docstring says
    // this method exists to close.
    let row = checkouts::resolve(rows, Purpose::Edit, session, &is_dir, is_live);

    // `Path(checkout_row['checkout_path']) if checkout_row else
    // sync_mgr.get_checkout_path()`. The second branch re-resolves and
    // gets `None` again by construction, so what is left of it is the
    // `repo_url` fallback and the raise — which is
    // `checkout_root`'s `None`.
    let path = match row {
        Some(c) => c.path.clone(),
        None => {
            match checkouts::checkout_root(rows, repo_url, Purpose::Edit, session, &is_dir, is_live)
            {
                Some(p) => p,
                None => anyhow::bail!("No active checkout found for project {slug}"),
            }
        }
    };

    if !checkouts::path_exists(&path) {
        // `if checkout_path.exists():` — and nothing else in the command
        // depends on the header, so this is a missing section rather
        // than an error.
        return Ok(None);
    }

    let scan = checkouts::checkout_root(rows, repo_url, Purpose::Scan, session, &is_dir, is_live);

    Ok(Some(CheckoutInfo {
        writable: checkouts::is_writable(&path),
        kind: row.and_then(|c| c.kind.clone()),
        // All three of upstream's conjuncts, and the middle one is the
        // load-bearing half: without `is not None`, a caller with no
        // session would own every unowned workspace.
        owned_by_me: match (row.and_then(|c| c.session_id), session) {
            (Some(owner), Some(mine)) => owner == mine.get(),
            _ => false,
        },
        edit_session_started: edit_started.map(str::to_string),
        status_tree: status_tree_mismatch(scan.as_deref(), &path),
        path,
    }))
}

/// `_human`'s checkout block: one to three lines.
///
/// `Option<&CheckoutInfo>` and an empty `Vec` rather than a guard at the
/// call site, which is [`render_active_merges`]' shape and upstream's
/// `if d['checkout']:` in a type.
///
/// Upstream's statements, which this reproduces exactly:
///
/// ```text
/// access = "writable" if c['writable'] else "read-only"
/// kind = c.get('kind')
/// if kind == 'canonical':   role = "canonical, published tree"
/// elif kind == 'edit':      role = ("your edit workspace" if c.get('owned_by_me')
///                                   else "adopted edit workspace")
/// elif kind == 'scratch':   role = "scratch tree"
/// else:                     role = "unclassified"
/// print(f"Checkout: {c['path']}  [{role}, {access}]")
/// ```
///
/// Three details in it are decisions rather than formatting:
///
/// * **Two spaces before the bracket**, and one after the colon. On
///   stdout, so reproduced.
/// * **The `else` arm is not dead.** `kind` is nullable and upstream
///   compares with `==`, so a NULL row *and* a row carrying some fourth
///   string both print `unclassified`. Its comment names both: "a
///   pre-migration-113 row, or a DB where resolution fell back to
///   repo_url and there is no row at all". The second of those is the
///   reachable one here — the `repo_url` fallback produces a path with
///   no row behind it, so `kind` is `None` for a tree that certainly
///   exists.
/// * **`owned_by_me` is only consulted under `edit`.** A `canonical`
///   row owned by this session still prints "canonical, published
///   tree", which is right: ownership of the published tree is not a
///   licence to edit it, and the very next line says so.
///
/// The two indented continuation lines are `10` spaces of literal
/// padding in upstream's f-strings rather than any alignment to
/// `Checkout: `, which is 10 characters by coincidence. Copied as
/// written.
pub fn render_checkout_header(info: Option<&CheckoutInfo>, project: &str) -> Vec<String> {
    let Some(c) = info else { return Vec::new() };
    let access = if c.writable { "writable" } else { "read-only" };
    let role = match c.kind.as_deref() {
        Some("canonical") => "canonical, published tree",
        Some("edit") => {
            if c.owned_by_me {
                "your edit workspace"
            } else {
                "adopted edit workspace"
            }
        }
        Some("scratch") => "scratch tree",
        _ => "unclassified",
    };
    let mut lines = vec![format!("Checkout: {}  [{role}, {access}]", c.path)];
    // `if c.get('status_tree'):` is truthiness, so an empty string would
    // print nothing. It cannot be one — `str(Path(''))` is `'.'` — but
    // the condition is the emptiness test either way.
    if let Some(tree) = c.status_tree.as_deref().filter(|t| !t.is_empty()) {
        lines.push(format!(
            "          Status below describes {tree} instead — this workspace \
             is not owned by a live session, so it is not scanned. Edits here \
             are invisible to `vcs status` and to `vcs commit`; \
             `templedb commit {project} {}` still commits them.",
            c.path
        ));
    }
    if c.kind.as_deref() == Some("canonical") {
        lines.push(format!(
            "          Edits here are overwritten by the next materialise. \
             Run `templedb edit {project}` for a workspace that commits."
        ));
    }
    lines
}

/// The whole of `_human`: every line `vcs status` prints, in order.
///
/// Step 71, and the last piece of the command that is not a write.
/// [`render_checkout_header`] and [`render_active_merges`] are composed
/// in rather than re-stated — the two blocks step 69 and step 70 each
/// byte-diffed on their own — and what is new is the other eleven
/// `print` calls plus **the order they go in**, which is the one part of
/// the rendering no per-block arm could ever check.
///
/// # One `String` per line, including the blank ones
///
/// Upstream's heading prints carry a **leading** `\n`, so
/// `print("\nUntracked files:")` is two lines of stdout and not one. The
/// `Vec` reproduces that literally: the empty `String` is in it, and a
/// caller writes every element followed by `\n` to get CPython's bytes
/// back. That is why the trailing `print()` — which every terminating
/// path except *No changes* and the `NoBranch` refusal reaches — is one
/// empty element at the end rather than something the caller appends.
///
/// Joining with `\n` and adding nothing would be wrong by exactly one
/// byte at the end, which is the error a renderer returning one `String`
/// invites. The three arms in `status_parity.rs` diff against CPython's
/// own stdout, so that byte is in the comparison.
///
/// # The two paths, and what each one leaves out
///
/// `--all` is not an extra block; it is a **different second half**, and
/// upstream's `return` inside it is what makes the asymmetry invisible
/// to a reader of the first half. Over the five lists:
///
/// ```text
///                      default view        --all view
/// conflicts            yes, first, with    yes, first, with a
///                      two settle lines    different heading
/// staged               yes                 only inside the groups
/// modified             yes                 yes
/// untracked            yes                 yes
/// staged_by_others     yes                 NOT PRINTED
/// clean                "No changes"        never consulted
/// ```
///
/// So `vcs status --all` on a project whose only pending state is a file
/// staged by an ended session prints the group and never the
/// `staged_by_others` line, and `vcs status --all` on a clean project
/// prints `No staged files in any session.` where the default view
/// prints `No changes`. Both are upstream's and both are on stdout.
///
/// `staged_by_others` being absent from the `--all` half is not a bug
/// worth reporting, because the `--all` half's groups are *where the
/// other sessions' staged files are listed* — by session rather than in
/// one flat list. `clean` not being consulted is the thing that would
/// read as an oversight and is not one either: `_human` returns before
/// reaching it.
///
/// # Five truthiness tests that are not emptiness tests
///
/// Each of these is `if <value>:` in Python over something that is not a
/// collection, so each has a falsy value that is not `None`:
///
/// * **`if d.get('session_id'):`** — a session whose id is **0** prints
///   no `Session:` line. `vcs_sessions.id` is `INTEGER PRIMARY KEY`, so
///   SQLite assigns from 1 and only an explicit `INSERT ... (id) VALUES
///   (0)` produces one; the live file holds none, counted below. The
///   port spells the zero rather than testing `is_some()`, because the
///   alternative prints a line upstream does not.
/// * **`label = d.get('session_name') or 'unnamed'`** — an **empty**
///   name renders as `unnamed`, exactly as a NULL one does.
///   [`SessionGroup::state`] documents the same `or` one function up.
/// * **`if pending:`** — `pending_session_commits` of 0 prints nothing,
///   and a *negative* count would print. [`crate::vcs::pending_in_session`]
///   is a `COUNT(*)` so it cannot be negative; the comparison is `!= 0`
///   rather than `> 0` because reproducing the condition is cheaper than
///   arguing the range.
/// * **`if d['checkout']:`** and **`if c.get('status_tree')`** — both
///   handled in [`render_checkout_header`], which documents them.
/// * **`state = 'ended' if g['ended'] else 'active'`** — in
///   [`SessionGroup::state`].
///
/// **Measured 2026-12-14** over all 1,606 live `vcs_sessions` rows:
///
/// ```text
/// id = 0                 0 rows      MIN(id) is 1
/// name = ''              0 rows
/// name IS NOT NULL   1,606 rows      every row, so NULL is 0 too
/// author IS NULL         0 rows
/// ```
///
/// So neither falsy-but-not-NULL input is reachable from today's
/// database, and the third line says something the first two do not:
/// `or 'unnamed'` has **zero** live exposure in *either* direction, NULL
/// included, so the whole fallback is reproduced on the strength of
/// being on stdout rather than of being reached. That is this README's
/// standing rule and the same call [`SessionGroup::state`] made about
/// `ended_at = ''`. The fourth line is why `g.author` keeps its
/// `unwrap_or` below rather than an `expect`.
///
/// # The column widths are literal
///
/// Each file line is two spaces, then a label padded to **ten**
/// characters, then the path — `staged    `, `conflict  `,
/// `modified  `, `untracked ` and `other     `, so twelve characters
/// before the path in all five. That is a coincidence this function
/// declines to exploit: upstream pads each one by hand in its own
/// f-string, so a `{:<10}` here would be a *different program* that
/// agrees today and stops agreeing the first time upstream adds a word
/// longer than nine. Copied as written, which is
/// [`render_checkout_header`]'s call about its ten spaces of indent.
///
/// *Both numerals above were wrong in the first draft of this comment —
/// it called the whole prefix ten rather than twelve — and
/// `every_label_column_is_ten_characters` is what said so, because it
/// counts the rendered line instead of restating the sentence. Left
/// visible: this README's rule is that a prose count is checked against
/// the source, and here the check ran first.*
pub fn render_status(
    lists: &Lists,
    project: &str,
    checkout: Option<&CheckoutInfo>,
    merges: &[ActiveMerge],
    view: Option<&[SessionGroup]>,
) -> Vec<String> {
    let mut out = Vec::new();
    out.push(format!("On branch: {}", lists.branch));
    // `if d.get('session_id'):`, zero included. See the doc comment.
    if let Some(id) = lists.session_id.filter(|id| *id != 0) {
        let label = match lists.session_name.as_deref() {
            Some("") | None => "unnamed",
            Some(n) => n,
        };
        out.push(format!("Session: #{id} ({label})"));
    }
    if lists.pending_session_commits != 0 {
        out.push(format!(
            "Pending publish: {} commit(s) in this session — run \
             `templedb publish {project}` to fast-forward onto shared HEAD \
             (or `templedb vcs log --session` to view).",
            lists.pending_session_commits
        ));
    }
    out.extend(render_active_merges(merges));
    out.extend(render_checkout_header(checkout, project));

    // `if d.get('all_sessions_view') is not None:` — an `is not None`
    // and not a truthiness test, which is the one place in `_human`
    // where the two differ *and* upstream spells the stricter. `--all`
    // over a project with nothing staged anywhere gives an empty list,
    // and the next line is the message that exists for exactly it.
    if let Some(groups) = view {
        if groups.is_empty() {
            out.push(String::new());
            out.push("No staged files in any session.".to_string());
        }
        for g in groups {
            let label = match g.name.as_deref() {
                Some("") | None => "unnamed",
                Some(n) => n,
            };
            out.push(String::new());
            out.push(format!(
                "Session #{} ({label}) [{}] — {}:",
                g.session_id,
                g.state(),
                // No fallback, which is upstream's: `g['author']` is
                // interpolated bare while `label` two fields left has an
                // `or`. The column is `NOT NULL` live, so this renders
                // `None` for a row that cannot exist — and printing
                // Python's word for it is the faithful answer, not a
                // tidier one. See [`SessionGroup::author`].
                g.author.as_deref().unwrap_or("None"),
            ));
            for f in &g.files {
                out.push(format!("  staged    {f}"));
            }
        }
        // A conflict belongs to the branch rather than to a session, so
        // it is in this half too — with its own heading and without the
        // two settle lines the default view prints. Upstream's comment
        // says why it is here at all; the heading differing is not
        // commented there and is reproduced regardless.
        if !lists.conflicts.is_empty() {
            out.push(String::new());
            out.push("Unmerged paths (commit is blocked for every session):".to_string());
            for f in &lists.conflicts {
                out.push(format!("  conflict  {f}"));
            }
        }
        if !lists.modified.is_empty() {
            out.push(String::new());
            out.push("Changes not staged for commit:".to_string());
            for f in &lists.modified {
                out.push(format!("  modified  {f}"));
            }
        }
        if !lists.untracked.is_empty() {
            out.push(String::new());
            out.push("Untracked files:".to_string());
            for f in &lists.untracked {
                out.push(format!("  untracked {f}"));
            }
        }
        out.push(String::new());
        return out;
    }

    // The one terminating path with no trailing blank line.
    if lists.clean() {
        out.push("No changes".to_string());
        return out;
    }
    // First, and before the staged list: upstream's comment is that
    // while one of these exists nothing can be committed, so it is the
    // only thing on the screen the reader can act on.
    if !lists.conflicts.is_empty() {
        out.push(String::new());
        out.push("Unmerged paths (commit is blocked):".to_string());
        for f in &lists.conflicts {
            out.push(format!("  conflict  {f}"));
        }
        // Four spaces after the colon, which is upstream's own padding
        // and aligns with nothing else on this screen.
        out.push(format!(
            "  Settle them:    templedb vcs reset {project} --all"
        ));
        out.push("  (drops the markers, keeps the content the database holds)".to_string());
    }
    if !lists.staged.is_empty() {
        out.push(String::new());
        out.push("Changes to be committed:".to_string());
        for f in &lists.staged {
            out.push(format!("  staged    {f}"));
        }
    }
    if !lists.modified.is_empty() {
        out.push(String::new());
        out.push("Changes not staged for commit:".to_string());
        for f in &lists.modified {
            out.push(format!("  modified  {f}"));
        }
    }
    if !lists.untracked.is_empty() {
        out.push(String::new());
        out.push("Untracked files:".to_string());
        for f in &lists.untracked {
            out.push(format!("  untracked {f}"));
        }
    }
    if !lists.staged_by_others.is_empty() {
        out.push(String::new());
        out.push("Staged in other sessions (not included in your commit):".to_string());
        for f in &lists.staged_by_others {
            out.push(format!("  other     {f}"));
        }
    }
    out.push(String::new());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionId;
    use crate::testdb::fixture_with_status_rows;

    /// Project 4's branch 4 carries the eight rows `STATUS_ROWS`
    /// documents. Session 12 is `mine`, 13 is ended, 14 stages nothing.
    fn sid(n: i64) -> Option<SessionId> {
        Some(SessionId::in_test(n))
    }

    #[test]
    fn the_five_lists_are_pythons_five_filters() {
        let db = fixture_with_status_rows();
        let l = get_status(&db, 4, sid(12)).unwrap();
        let l = l.lists().expect("project 4 has a branch");
        assert_eq!(l.branch, "main");
        assert_eq!(l.branch_id, 4);
        assert_eq!(l.session_id, Some(12));
        assert_eq!(l.session_name.as_deref(), Some("mine"));
        assert_eq!(l.staged, ["a-staged.rs", "b-both.rs", "j-clash-held.rs"]);
        assert_eq!(l.staged_by_others, ["c-others.rs"]);
        assert_eq!(l.modified, ["d-plain.rs"]);
        // `b-both.rs` is here *and* in `staged` above. Upstream's
        // missing session filter, asserted rather than described.
        assert_eq!(l.untracked, ["b-both.rs", "e-new.rs"]);
        // The fifth list, step 63's. `j-clash-held.rs` is here *and* in
        // `staged`, for `b-both.rs`'s reason one filter further on.
        assert_eq!(l.conflicts, ["i-clash.rs", "j-clash-held.rs"]);
        // `f-gone.rs` is in none of the five, and `g-quiet.rs` is in
        // none for a reason that is not a bug.
        for list in [
            &l.staged,
            &l.staged_by_others,
            &l.modified,
            &l.untracked,
            &l.conflicts,
        ] {
            assert!(
                !list.contains(&"f-gone.rs".to_string()),
                "an unstaged deletion is in no list — upstream's second gap"
            );
            assert!(!list.contains(&"g-quiet.rs".to_string()), "unmodified");
        }
    }

    /// A conflict is in the fifth list and is therefore not clean.
    ///
    /// The regression step 63 exists for, pinned at the level the bug
    /// was at: `get_status` returned no such list, so `clean` could not
    /// read it and a project whose only pending state was a conflict
    /// printed *No changes* while [`crate::commit`] refused on the same
    /// row. Project 3 is `empty`, which the base fixture gives no
    /// branch and no working state at all, so the branch and the one
    /// row inserted here are the only things that can make it unclean —
    /// and `i-clash.rs` on project 4 cannot stand in for this, because
    /// project 4 is unclean four other ways.
    #[test]
    fn a_conflict_alone_is_not_clean() {
        let db = fixture_with_status_rows();
        db.execute_batch(
            "INSERT INTO vcs_branches (id, project_id, branch_name, is_default)
                 VALUES (6, 3, 'main', 1);
             UPDATE projects SET active_branch_id = 6 WHERE id = 3;
             INSERT INTO project_files (id, project_id, file_path, status, file_type_id)
                 VALUES (60, 3, 'only-clash.rs', 'active', 1);
             INSERT INTO vcs_working_state
                 (id, project_id, branch_id, file_id, content_hash, state,
                  last_modified, staged_by_session_id, intent_id)
                 VALUES (60, 3, 6, 60, 'h-only', 'conflict',
                         '2026-12-01 00:00:00', NULL, NULL);",
        )
        .expect("one conflict row and the branch to hang it on");

        let got = get_status(&db, 3, sid(12)).unwrap();
        let l = got.lists().expect("the branch resolves");
        assert_eq!(l.conflicts, ["only-clash.rs"]);
        for list in [&l.staged, &l.staged_by_others, &l.modified, &l.untracked] {
            assert!(
                list.is_empty(),
                "the other four lists are empty, which is what made this \
                 state read as clean before step 63"
            );
        }
        assert!(
            !got.clean(),
            "a conflict is the whole of what is pending, and `clean` has to \
             see it — the command returns on `clean` before any block"
        );
    }

    /// A staged conflict is in two lists, which is bug 1 a second time.
    ///
    /// Separate from [`Self::the_five_lists_are_pythons_five_filters`]
    /// for `a_staged_added_row_is_listed_twice`'s reason: that test
    /// would still pass if `conflicts` gained a session filter and
    /// `staged` lost the row at the same time.
    #[test]
    fn a_staged_conflict_is_listed_twice() {
        let db = fixture_with_status_rows();
        let l = get_status(&db, 4, sid(12)).unwrap();
        let l = l.lists().unwrap();
        let both: Vec<&String> = l
            .staged
            .iter()
            .filter(|p| l.conflicts.contains(p))
            .collect();
        assert_eq!(
            both,
            [&"j-clash-held.rs".to_string()],
            "reproduced: `conflicts` filters on state alone, so a staged \
             conflict prints under both headings"
        );
    }

    /// The staged `added` row is in two lists, and that is the finding.
    ///
    /// Separate from the test above because that one would still pass if
    /// `untracked` gained a session filter and `staged` lost `b-both.rs`
    /// at the same time. This one names the overlap itself.
    #[test]
    fn a_staged_added_row_is_listed_twice() {
        let db = fixture_with_status_rows();
        let l = get_status(&db, 4, sid(12)).unwrap();
        let l = l.lists().unwrap();
        let both: Vec<&String> = l
            .staged
            .iter()
            .filter(|p| l.untracked.contains(p))
            .collect();
        assert_eq!(
            both,
            [&"b-both.rs".to_string()],
            "reproduced: `untracked` filters on state alone, so a staged \
             `added` path prints under both headings"
        );
    }

    /// `pending_session_commits` is scoped to the active branch.
    ///
    /// Session 12 owns three commits on project 4 and one of them is on
    /// branch 5, so a count that forgot the branch would say 3.
    #[test]
    fn the_pending_count_is_branch_scoped() {
        let db = fixture_with_status_rows();
        let l = get_status(&db, 4, sid(12)).unwrap();
        assert_eq!(l.lists().unwrap().pending_session_commits, 2);
    }

    #[test]
    fn no_branch_is_a_variant_and_not_four_empty_lists() {
        let db = fixture_with_status_rows();
        // Project 99 does not exist, so neither branch route resolves.
        let got = get_status(&db, 99, sid(12)).unwrap();
        assert_eq!(got, Status::NoBranch);
        assert!(got.lists().is_none());
        assert!(
            !got.clean(),
            "NoBranch must not read as clean — the command refuses before asking"
        );
    }

    /// With no session named, every staged row is somebody else's.
    ///
    /// The module doc's table. Asserted here as the cheap half; the
    /// oracle asserts the expensive half, which is that CPython
    /// *creating* a session answers the same way.
    #[test]
    fn none_stages_nothing_and_owns_no_pending_commits() {
        let db = fixture_with_status_rows();
        let got = get_status(&db, 4, None).unwrap();
        let l = got.lists().unwrap();
        assert!(l.staged.is_empty(), "nobody's session staged nothing");
        assert_eq!(
            l.staged_by_others,
            ["a-staged.rs", "b-both.rs", "c-others.rs", "j-clash-held.rs"],
            "staged by somebody is staged by somebody else when you are nobody"
        );
        // And the fifth list is the one this arm cannot move: it has no
        // session filter, so it is the same list for every caller.
        assert_eq!(l.conflicts, ["i-clash.rs", "j-clash-held.rs"]);
        assert_eq!(l.session_id, None);
        assert_eq!(l.session_name, None);
        assert_eq!(l.pending_session_commits, 0);
    }

    /// A live session that staged nothing answers as `None` does.
    ///
    /// The claim the module doc's table makes, inside this crate: the
    /// refusal to create a session costs the four lists and the count
    /// nothing, only the identity. Session 14 is the fixture's stand-in
    /// for the row Python would have created.
    #[test]
    fn a_fresh_session_and_no_session_differ_only_in_identity() {
        let db = fixture_with_status_rows();
        let fresh = get_status(&db, 4, sid(14)).unwrap();
        let none = get_status(&db, 4, None).unwrap();
        let (f, n) = (fresh.lists().unwrap(), none.lists().unwrap());
        assert_eq!(f.staged, n.staged);
        assert_eq!(f.staged_by_others, n.staged_by_others);
        assert_eq!(f.modified, n.modified);
        assert_eq!(f.untracked, n.untracked);
        assert_eq!(f.conflicts, n.conflicts);
        assert_eq!(f.pending_session_commits, n.pending_session_commits);
        assert_eq!(fresh.clean(), none.clean());
        // And the two fields that do differ.
        assert_eq!((f.session_id, n.session_id), (Some(14), None));
    }

    /// `None == None` must not make an unstaged row staged.
    ///
    /// The one line in `get_status` that is not a transcription of
    /// Python's `==`, and the bug it guards is silent: with `sid` as
    /// `Option<i64>` and a plain equality, every row whose
    /// `staged_by_session_id` is NULL would land in `staged` for a
    /// caller who named no session. Four of project 4's rows are in
    /// that state, so a regression here lists four paths as staged.
    #[test]
    fn an_unstaged_row_is_not_staged_by_nobody() {
        let db = fixture_with_status_rows();
        let got = get_status(&db, 4, None).unwrap();
        assert!(
            got.lists().unwrap().staged.is_empty(),
            "with no session nothing is staged *by you*"
        );
    }

    #[test]
    fn the_all_sessions_view_groups_by_id_then_path() {
        let db = fixture_with_status_rows();
        let groups = all_sessions_view(&db, 4).unwrap();
        assert_eq!(groups.len(), 2, "sessions 12 and 13 staged something");
        let (a, b) = (&groups[0], &groups[1]);
        assert_eq!(a.session_id, 12, "ORDER BY vs.id");
        assert_eq!(a.name.as_deref(), Some("mine"));
        assert_eq!(a.author.as_deref(), Some("Zach Abel"));
        assert_eq!(a.state(), "active");
        // Four files: the three on branch 4 and `h-branch.rs` on branch
        // 5, which is the next test's subject. `ORDER BY pf.file_path`
        // puts `h-` before `j-`, so the branch-5 row is not last.
        assert_eq!(
            a.files,
            ["a-staged.rs", "b-both.rs", "h-branch.rs", "j-clash-held.rs"]
        );
        assert_eq!(b.session_id, 13);
        assert_eq!(b.state(), "ended", "session 13 ended without committing");
        assert_eq!(b.files, ["c-others.rs"]);
    }

    /// The view is not branch-scoped, and `get_status` is.
    ///
    /// Python's asymmetry, asserted so that closing it would fail here
    /// rather than pass quietly. `h-branch.rs` is staged by session 12
    /// on branch 5; project 4's active branch is 4.
    #[test]
    fn the_view_ignores_the_branch_the_lists_are_scoped_to() {
        let db = fixture_with_status_rows();
        let lists = get_status(&db, 4, sid(12)).unwrap();
        assert!(
            !lists
                .lists()
                .unwrap()
                .staged
                .contains(&"h-branch.rs".to_string()),
            "get_status filters ws.branch_id"
        );
        assert!(
            all_sessions_view(&db, 4).unwrap()[0]
                .files
                .contains(&"h-branch.rs".to_string()),
            "--all does not"
        );
    }

    /// Python's truthiness on `ended_at`, including the empty string.
    #[test]
    fn an_ended_session_reads_as_ended() {
        let g = SessionGroup {
            session_id: 13,
            name: Some("theirs".into()),
            author: None,
            ended_at: Some("2026-12-03 10:00:00".into()),
            files: vec![],
        };
        assert_eq!(g.state(), "ended");
        let empty = SessionGroup {
            ended_at: Some(String::new()),
            ..g.clone()
        };
        assert_eq!(
            empty.state(),
            "active",
            "Python's truthiness: an empty string is not an end"
        );
        let never = SessionGroup {
            ended_at: None,
            ..g
        };
        assert_eq!(never.state(), "active");
    }

    /// A project with a branch and no working state is clean.
    ///
    /// `beta` — the fixture's project 2, which has a default branch and
    /// no `vcs_working_state` row at all. The common case, and the one
    /// that would hide a `get_status` that failed on an empty result.
    #[test]
    fn a_project_with_no_working_state_is_clean() {
        let db = fixture_with_status_rows();
        let got = get_status(&db, 2, sid(12)).unwrap();
        let l = got.lists().expect("beta's default branch resolves");
        assert_eq!(l.branch, "main");
        assert!(got.clean());
        assert!(all_sessions_view(&db, 2).unwrap().is_empty());
    }

    /// `clean` reads all five lists.
    ///
    /// Sabotaging any one of the five conjuncts has to fail this, which
    /// is why it is five cases rather than one: the bug upstream had was
    /// a missing conjunct, and a test over a single unclean state would
    /// pass with four of the five.
    ///
    /// **This test was four cases and passed for a step while `clean`
    /// was wrong**, because the fifth list was not a field and so there
    /// was nothing to sabotage. A per-conjunct sabotage checks that
    /// every conjunct present is read; it cannot check that every
    /// conjunct the reference has is present, and the gap between those
    /// two is exactly step 63. What closes it is in the oracle, not
    /// here: the key-set guard counts the reference's fields rather
    /// than this port's.
    #[test]
    fn clean_reads_every_one_of_the_five_lists() {
        let base = Lists {
            branch: "main".into(),
            branch_id: 1,
            session_id: Some(7),
            session_name: None,
            staged: vec![],
            staged_by_others: vec![],
            modified: vec![],
            untracked: vec![],
            conflicts: vec![],
            pending_session_commits: 0,
        };
        assert!(Status::Branch(base.clone()).clean(), "all five empty");
        let one = |f: fn(&mut Lists)| {
            let mut l = base.clone();
            f(&mut l);
            Status::Branch(l).clean()
        };
        assert!(!one(|l| l.staged.push("a".into())), "staged counts");
        assert!(
            !one(|l| l.staged_by_others.push("a".into())),
            "staged_by_others counts — the conjunct upstream left out"
        );
        assert!(!one(|l| l.modified.push("a".into())), "modified counts");
        assert!(!one(|l| l.untracked.push("a".into())), "untracked counts");
        assert!(
            !one(|l| l.conflicts.push("a".into())),
            "conflicts counts — the conjunct *this port* left out"
        );
    }

    /// A deletion nobody staged leaves every list empty.
    ///
    /// The second finding, pinned as a property of this port's own
    /// answer rather than only reported in prose. If upstream fixes it
    /// and this port follows, this test is the one that has to change,
    /// which is where the decision should be visible.
    #[test]
    fn an_unstaged_deletion_is_in_no_list_and_reads_as_clean() {
        let l = Lists {
            branch: "main".into(),
            branch_id: 1,
            session_id: Some(7),
            session_name: None,
            staged: vec![],
            staged_by_others: vec![],
            modified: vec![],
            untracked: vec![],
            conflicts: vec![],
            pending_session_commits: 0,
        };
        // There is no list a `deleted` row could be pushed onto: that
        // is the finding, and it survives the fifth list arriving —
        // `conflicts` filters on a different state, so a deletion is in
        // none of five rather than none of four. The assertion is that
        // the port agrees, which means `clean` on a state holding one.
        assert!(
            Status::Branch(l).clean(),
            "reproduced: `bza`'s one deleted row reads as No changes"
        );
    }

    // --- step 69: `_active_merges` ------------------------------------

    /// Only `in_progress` and `conflicted`, and only this project's.
    ///
    /// Two filters and one test, because the fixture gives each of them
    /// its own evidence: 42 is `completed` and 43 is `abandoned` — one
    /// row per excluded status, so a predicate that named only one of
    /// the two would fail here — and 49 is an `in_progress` merge on
    /// project 1, which is the only thing that can distinguish the
    /// `project_id` clause from its absence.
    #[test]
    fn only_the_two_unfinished_statuses_and_only_this_project() {
        let db = fixture_with_status_rows();
        let ids: Vec<i64> = active_merges(&db, 4)
            .unwrap()
            .iter()
            .map(|m| m.id)
            .collect();
        assert!(
            !ids.contains(&42) && !ids.contains(&43),
            "`completed` and `abandoned` are the two the filter drops, got {ids:?}"
        );
        assert!(
            !ids.contains(&49),
            "49 is project 1's merge and must not be in project 4's answer"
        );
        assert_eq!(
            active_merges(&db, 1)
                .unwrap()
                .iter()
                .map(|m| m.id)
                .collect::<Vec<_>>(),
            [49],
            "and project 1's answer is its own row and nothing of project 4's"
        );
        // A project with no merge row at all, which is every live
        // project today. Empty rather than an error, because the
        // renderer's guard is upstream's `or []` and there is nothing
        // for it to guard.
        assert!(
            active_merges(&db, 3).unwrap().is_empty(),
            "a project with no merges answers with no merges"
        );
    }

    /// The order is `datetime(started_at)`, which is neither of the two
    /// orders that look like it.
    ///
    /// The fixture's seven surviving rows are built so that id order,
    /// raw-text order and `datetime()` order are three different
    /// permutations — see `STATUS_ROWS`. So this one assertion fails for
    /// a port that forgot to sort, for a port that sorted on the raw
    /// column, and for a port that sorted on the parsed instant without
    /// truncating; the two alternatives are spelled out below rather
    /// than described, so a failure says which one was taken.
    #[test]
    fn the_order_is_sqlites_datetime_and_not_the_raw_column() {
        let db = fixture_with_status_rows();
        let got: Vec<i64> = active_merges(&db, 4)
            .unwrap()
            .iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(
            got,
            [45, 48, 46, 47, 41, 44, 40],
            "`datetime(started_at)` ascending, NULLs first, id as the tie-break"
        );
        assert_ne!(
            got,
            [45, 47, 46, 44, 41, 40, 48],
            "that is `ORDER BY started_at` — the raw column, which sorts a \
             `T` above a space and ignores a zone offset entirely"
        );
        assert_ne!(
            got,
            [40, 41, 44, 45, 46, 47, 48],
            "that is the SQL's own `ORDER BY id`, i.e. no sort at all"
        );
    }

    /// The two unparseable stamps come first, in id order.
    ///
    /// `datetime('')` and `datetime('whenever')` are both NULL, SQLite
    /// sorts NULL first ascending, and `Option<String>`'s `Ord` does the
    /// same — so the NULLs-first half is reproduced by the key's *type*
    /// and not by a clause. The id order between them is this port's
    /// tie-break, asserted here and confined against CPython by
    /// `status_parity.rs`.
    #[test]
    fn the_unreadable_stamps_sort_first_and_tie() {
        let db = fixture_with_status_rows();
        let merges = active_merges(&db, 4).unwrap();
        assert_eq!(
            (merges[0].id, merges[1].id),
            (45, 48),
            "the empty stamp and the unparseable one, ahead of every real time"
        );
        for m in &merges[..2] {
            assert_eq!(
                crate::clock::sqlite_datetime(&m.started_at),
                None,
                "{:?} is what makes this row sort first",
                m.started_at
            );
        }
        assert!(
            crate::clock::sqlite_datetime(&merges[2].started_at).is_some(),
            "and the third row's stamp does parse, so the group really is two"
        );
    }

    /// A tie is decided by `id`, and only a tie is.
    ///
    /// Sub-second precision is the sharp case and the reason the sort
    /// key is a rendered string rather than a millisecond count:
    /// `datetime()` truncates, so `12:00:00.750` and `12:00:00` are one
    /// key. A port keyed on [`crate::clock::julian_day_ms`] would order
    /// them and would be imposing an order on a comparison upstream
    /// does not make.
    #[test]
    fn sub_second_precision_ties_rather_than_ordering() {
        let db = fixture_with_status_rows();
        db.execute_batch(
            "INSERT INTO vcs_merges
                 (id, project_id, source_branch, target_branch, status, author,
                  conflict_count, auto_merged_count, started_at)
             VALUES
                 (70, 4, 'frac-b', 'main', 'in_progress', 'A', 0, 0, '2026-12-04 12:00:00'),
                 (71, 4, 'frac-a', 'main', 'in_progress', 'A', 0, 0, '2026-12-04 12:00:00.750'),
                 (72, 4, 'frac-z', 'main', 'in_progress', 'A', 0, 0, '2026-12-04T12:00:00Z');",
        )
        .expect("three stamps that differ and one key");

        let ids: Vec<i64> = active_merges(&db, 4)
            .unwrap()
            .iter()
            .map(|m| m.id)
            .filter(|id| (70..=72).contains(id))
            .collect();
        assert_eq!(
            ids,
            [70, 71, 72],
            "three spellings of one truncated second, in id order"
        );
        for id in 70..=72 {
            let key = active_merges(&db, 4)
                .unwrap()
                .into_iter()
                .find(|m| m.id == id)
                .map(|m| crate::clock::sqlite_datetime(&m.started_at));
            assert_eq!(
                key,
                Some(Some("2026-12-04 12:00:00".to_string())),
                "row {id} must share the key, or this is not testing a tie"
            );
        }
    }

    /// A tie group bigger than Rust's insertion-sort cutoff.
    ///
    /// **This test exists because the obvious sabotage did not fail.**
    /// Swapping `sort_by_cached_key` for `sort_unstable_by_key` left
    /// every unit test and all eight oracle arms green, and the reason
    /// is not that the two agree: Rust's unstable sort falls back to
    /// insertion sort below about twenty elements, and insertion sort
    /// does not reorder equal keys. The largest tie group anywhere else
    /// in this tree's merge corpus is three, so nothing there could tell
    /// a stable sort from an unstable one and the `id ASC` tie-break was
    /// resting on a doc comment.
    ///
    /// Forty rows on one key is past that cutoff, so the real algorithm
    /// runs and an unstable sort permutes them. That is the whole
    /// subject here — not a behaviour upstream has, which is why it is a
    /// unit test and not an oracle arm: upstream's order inside a tie is
    /// unspecified, so there is nothing to diff. What is being pinned is
    /// that **this port's** stated tie-break is the one it performs.
    #[test]
    fn forty_rows_on_one_key_still_come_back_in_id_order() {
        let db = fixture_with_status_rows();
        let mut sql = String::from(
            "INSERT INTO vcs_merges
                 (id, project_id, source_branch, target_branch, status, author,
                  conflict_count, auto_merged_count, started_at) VALUES ",
        );
        // Inserted in *descending* id order, so a sort that lost the
        // `ORDER BY id` without reversing anything would also fail: the
        // input sequence a stable sort preserves is the query's, not the
        // insert's.
        for (n, id) in (100..140).rev().enumerate() {
            if n > 0 {
                sql.push(',');
            }
            sql.push_str(&format!(
                "({id}, 4, 'big{id}', 'main', 'in_progress', 'A', 0, 0, '2026-12-09 12:00:00')"
            ));
        }
        db.execute_batch(&sql).expect("forty merges on one second");

        let got: Vec<i64> = active_merges(&db, 4)
            .unwrap()
            .iter()
            .map(|m| m.id)
            .filter(|id| (100..140).contains(id))
            .collect();
        assert_eq!(
            got,
            (100..140).collect::<Vec<i64>>(),
            "forty rows sharing `datetime(started_at)` must come back in id \
             order; this is the only test in the tree whose group is past \
             Rust's insertion-sort cutoff, so it is the only one that can \
             tell `sort_by_cached_key` from `sort_unstable_by_key`"
        );
    }

    /// `_human`'s merge line, upstream's statement reproduced.
    ///
    /// Byte-diffed against upstream's own `print` by
    /// `the_merge_line_is_upstreams_own_print_statement` in
    /// `status_parity.rs`; this is the hermetic half, and it exists for
    /// the three decisions inside the format string that a byte-diff
    /// over one happy row would not reach.
    #[test]
    fn the_merge_line_renders_upstreams_three_fallbacks() {
        let db = fixture_with_status_rows();
        let merges = active_merges(&db, 4).unwrap();
        let lines = render_active_merges(&merges);
        assert_eq!(lines.len(), merges.len(), "one line per merge, no guard");

        // 40: the ordinary row. `[:16]` cuts the seconds off a
        // space-separated stamp, and `auto_merged_count` — 3 here — is
        // nowhere in the line.
        let ordinary = lines.iter().find(|l| l.contains("#40 ")).expect("row 40");
        assert_eq!(
            ordinary,
            "MERGE UNDERWAY: #40 [in_progress] topic -> main, started \
             2026-12-03 10:00 by Zach Abel — 0 conflict(s). \
             `templedb vcs merge-show 40`"
        );
        // And `auto_merged_count` really is absent rather than
        // coincidentally equal to something: a value no other field of
        // this row could produce, asserted not to appear.
        let loud = ActiveMerge {
            auto_merged_count: 987_654,
            ..merges.iter().find(|m| m.id == 40).expect("row 40").clone()
        };
        assert!(
            !render_active_merges(std::slice::from_ref(&loud))[0].contains("987654"),
            "auto_merged_count is read by the query and printed by nothing"
        );

        // 41: `author` is NULL, so `or '?'`.
        assert!(
            lines
                .iter()
                .any(|l| l.contains("#41 ") && l.contains("by ? — 4 conflict(s)")),
            "a NULL author prints `?`: {lines:?}"
        );
        // 45: `author` is the empty string and `started_at` is too, so
        // both truthiness fallbacks fire at once — and the empty stamp
        // leaves the double space upstream's concatenation produces.
        assert!(
            lines
                .iter()
                .any(|l| l.contains("#45 ") && l.contains("started  by ? —")),
            "an empty stamp prints nothing and keeps both spaces: {lines:?}"
        );
        // 41 again: `[:16]` is over the *raw* column, so the `T` this
        // row sorts by its normalised form survives into the output.
        assert!(
            lines
                .iter()
                .any(|l| l.contains("started 2026-12-01T09:30 by")),
            "the slice is the raw stamp, not the sort key: {lines:?}"
        );
        // 46: and a zone offset is sliced, not applied — the line says
        // 09:00 while the row sorts as 04:00.
        let zoned = lines.iter().find(|l| l.contains("#46 ")).expect("row 46");
        assert!(
            zoned.contains("started 2026-12-01 09:00 by"),
            "16 code points of `2026-12-01 09:00:00+05:00`: {zoned}"
        );
        assert!(
            !zoned.contains("04:00"),
            "the offset is sorted on and not printed; the line is the raw \
             text's first sixteen: {zoned}"
        );
        assert!(
            render_active_merges(&[]).is_empty(),
            "nothing underway renders nothing"
        );
    }

    /// The slice is by code point, which is the one way `[:16]` can
    /// panic if it is read as bytes.
    ///
    /// `started_at` is TEXT with no CHECK on either engine, so a
    /// multi-byte stamp is a value the column can hold; `&s[..16]` on
    /// one lands mid-character and aborts. Zero live rows, which is also
    /// true of every other claim about this table.
    #[test]
    fn the_sixteen_character_slice_counts_characters() {
        let m = ActiveMerge {
            id: 1,
            status: "conflicted".into(),
            source_branch: "a".into(),
            target_branch: "b".into(),
            author: None,
            // Eight three-byte characters: 24 bytes and 8 code points.
            // Under Python's `[:16]` nothing is cut; under a byte slice
            // `&s[..16]` the cut lands inside the sixth character and
            // the process aborts.
            started_at: "日本日本日本日本".into(),
            conflict_count: 0,
            auto_merged_count: 0,
        };
        let line = render_active_merges(std::slice::from_ref(&m)).remove(0);
        assert!(
            line.contains("started 日本日本日本日本 by ?"),
            "eight characters is fewer than sixteen, so nothing is cut: {line}"
        );
        let long = ActiveMerge {
            // Twenty, so the slice has to do something — and the
            // something is sixteen characters, not sixteen bytes.
            started_at: "日本".repeat(10),
            ..m
        };
        let line = render_active_merges(std::slice::from_ref(&long)).remove(0);
        assert!(
            line.contains("started 日本日本日本日本日本日本日本日本 by ?"),
            "twenty characters in, sixteen out: {line}"
        );
    }

    // --- step 70: the checkout header --------------------------------

    use crate::checkouts::Checkout;

    fn info(kind: Option<&str>, owned: bool, writable: bool) -> CheckoutInfo {
        CheckoutInfo {
            path: "/t/tree".to_string(),
            writable,
            kind: kind.map(str::to_string),
            owned_by_me: owned,
            edit_session_started: None,
            status_tree: None,
        }
    }

    /// All five role words, the two access words, and the fact that
    /// `owned_by_me` is consulted under `edit` and nowhere else.
    ///
    /// The last of those is the one a reimplementation gets wrong: a
    /// `canonical` row this session owns still prints "canonical,
    /// published tree", and printing "your edit workspace" there would
    /// invite the edit the next materialise discards.
    #[test]
    fn the_role_word_is_the_kind_and_only_edit_reads_the_owner() {
        let line = |c: &CheckoutInfo| render_checkout_header(Some(c), "proj").remove(0);
        assert_eq!(
            line(&info(Some("canonical"), false, true)),
            "Checkout: /t/tree  [canonical, published tree, writable]"
        );
        // Owned, and still canonical.
        assert_eq!(
            line(&info(Some("canonical"), true, true)),
            "Checkout: /t/tree  [canonical, published tree, writable]"
        );
        assert_eq!(
            line(&info(Some("edit"), true, true)),
            "Checkout: /t/tree  [your edit workspace, writable]"
        );
        assert_eq!(
            line(&info(Some("edit"), false, true)),
            "Checkout: /t/tree  [adopted edit workspace, writable]"
        );
        assert_eq!(
            line(&info(Some("scratch"), true, false)),
            "Checkout: /t/tree  [scratch tree, read-only]"
        );
        // The `else` arm, both ways in: a NULL column and a string
        // migration 113 never writes. Upstream compares with `==`, so
        // the two take one branch.
        assert_eq!(
            line(&info(None, true, false)),
            "Checkout: /t/tree  [unclassified, read-only]"
        );
        assert_eq!(
            line(&info(Some("something-else"), true, true)),
            "Checkout: /t/tree  [unclassified, writable]"
        );
    }

    /// How many lines each kind prints, which is the part the role word
    /// does not cover.
    ///
    /// `canonical` is two: the header and the overwritten-by-the-next-
    /// materialise warning. A mismatch adds one more, and a canonical
    /// tree with a mismatch is three — reachable, because `Purpose::Scan`
    /// falling back to canonical is exactly when the two differ.
    #[test]
    fn the_canonical_warning_and_the_mismatch_line_are_independent() {
        let plain = render_checkout_header(Some(&info(Some("edit"), true, true)), "proj");
        assert_eq!(plain.len(), 1);

        let canon = render_checkout_header(Some(&info(Some("canonical"), false, true)), "proj");
        assert_eq!(canon.len(), 2);
        assert_eq!(
            canon[1],
            "          Edits here are overwritten by the next materialise. \
             Run `templedb edit proj` for a workspace that commits."
        );

        let mismatched = CheckoutInfo {
            status_tree: Some("/t/canon".to_string()),
            ..info(Some("edit"), false, true)
        };
        let lines = render_checkout_header(Some(&mismatched), "proj");
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[1],
            "          Status below describes /t/canon instead — this workspace \
             is not owned by a live session, so it is not scanned. Edits here \
             are invisible to `vcs status` and to `vcs commit`; \
             `templedb commit proj /t/tree` still commits them."
        );

        let both = CheckoutInfo {
            status_tree: Some("/t/canon".to_string()),
            ..info(Some("canonical"), false, true)
        };
        assert_eq!(render_checkout_header(Some(&both), "proj").len(), 3);
    }

    /// `if d['checkout']:` in a type — no header at all is an empty
    /// `Vec` and not a blank line.
    #[test]
    fn no_checkout_renders_nothing() {
        assert!(render_checkout_header(None, "proj").is_empty());
    }

    /// A tree with a canonical directory, an edit workspace, and an
    /// alias for the canonical one through a symlink.
    fn header_tree(arm: &str) -> std::path::PathBuf {
        let root = crate::scratch::claim(
            std::env::temp_dir().join(format!("tdb-header-{}-{arm}", std::process::id())),
        );
        std::fs::create_dir_all(root.join(".config/templedb/checkouts/p")).expect("canonical");
        std::fs::create_dir_all(root.join(".config/templedb/edit-workspaces/p/s")).expect("edit");
        std::os::unix::fs::symlink(
            root.join(".config/templedb/checkouts/p"),
            root.join("alias"),
        )
        .expect("symlink");
        root
    }

    fn row(id: i64, path: &std::path::Path, kind: &str, session: Option<i64>) -> Checkout {
        Checkout {
            id,
            path: path.to_str().unwrap().to_string(),
            kind: Some(kind.to_string()),
            session_id: session,
        }
    }

    /// An unowned edit workspace: the header names it, the scan does
    /// not, and `status_tree` is how the command says so.
    ///
    /// This is the shape upstream's comment attributes fourteen files
    /// reading as *No changes* to, built rather than described.
    #[test]
    fn an_adopted_workspace_names_the_canonical_tree_as_the_scanned_one() {
        let root = header_tree("adopted");
        let canon = root.join(".config/templedb/checkouts/p");
        let edit = root.join(".config/templedb/edit-workspaces/p/s");
        // Newest first, which is `active`'s order.
        let rows = vec![
            row(2, &edit, "edit", None),
            row(1, &canon, "canonical", None),
        ];
        let got = checkout_info("p", &rows, None, None, None, &|_| false)
            .unwrap()
            .expect("both directories exist");
        assert_eq!(got.path, edit.to_str().unwrap(), "EDIT adopts");
        assert_eq!(got.kind.as_deref(), Some("edit"));
        assert!(!got.owned_by_me, "nobody owns it");
        assert_eq!(
            got.status_tree.as_deref(),
            Some(canon.to_str().unwrap()),
            "SCAN refuses the adopted tree and falls back"
        );
        // And the renderer's second line is the consequence.
        assert_eq!(render_checkout_header(Some(&got), "p").len(), 2);
    }

    /// The ordinary case: the session owns the workspace, so both
    /// purposes resolve to it and there is nothing to disclaim.
    #[test]
    fn an_owned_workspace_has_no_mismatch_to_report() {
        let root = header_tree("owned");
        let edit = root.join(".config/templedb/edit-workspaces/p/s");
        let rows = vec![
            row(2, &edit, "edit", Some(12)),
            row(
                1,
                &root.join(".config/templedb/checkouts/p"),
                "canonical",
                None,
            ),
        ];
        let got = checkout_info(
            "p",
            &rows,
            None,
            Some(SessionId::in_test(12)),
            None,
            &|_| true,
        )
        .unwrap()
        .expect("the workspace exists");
        assert_eq!(got.path, edit.to_str().unwrap());
        assert!(got.owned_by_me);
        assert_eq!(got.status_tree, None, "both purposes resolve to one tree");
        assert_eq!(render_checkout_header(Some(&got), "p").len(), 1);
    }

    /// `owned_by_me` needs all three of upstream's conjuncts.
    ///
    /// The middle one is the sabotage target: with `session_id is not
    /// None` dropped, a caller with no session owns every workspace
    /// nobody owns — which is most of them, because `templedb edit`
    /// leaves the column NULL. `Option<i64> == Option<i64>` is `true`
    /// for `(None, None)` in Rust exactly as `None == None` is in
    /// Python, so the trap is the same one in both languages.
    #[test]
    fn a_null_owner_is_not_owned_by_a_caller_with_no_session() {
        let root = header_tree("null-owner");
        let edit = root.join(".config/templedb/edit-workspaces/p/s");
        let rows = vec![row(2, &edit, "edit", None)];
        let got = checkout_info("p", &rows, None, None, None, &|_| false)
            .unwrap()
            .unwrap();
        assert!(
            !got.owned_by_me,
            "two Nones are not a match, however equal they compare"
        );
    }

    /// Two names for one directory are not a mismatch, and the
    /// comparison that decides it is `realpath` rather than string
    /// equality.
    ///
    /// The alias is a symlink to the canonical tree, so `shown` and
    /// `scan` are different strings naming one inode. A port comparing
    /// the raw columns would print the disclaimer on every project
    /// whose checkout row happens to be reached through a link.
    #[test]
    fn a_symlinked_alias_for_one_tree_is_not_a_mismatch() {
        let root = header_tree("alias");
        let canon = root.join(".config/templedb/checkouts/p");
        let alias = root.join("alias");
        assert_eq!(
            status_tree_mismatch(Some(canon.to_str().unwrap()), alias.to_str().unwrap()),
            None,
            "one inode, two names"
        );
        // A trailing slash is the same question with no symlink in it.
        assert_eq!(
            status_tree_mismatch(
                Some(&format!("{}/", canon.to_str().unwrap())),
                canon.to_str().unwrap()
            ),
            None
        );
        // And two genuinely different trees are a mismatch, reported as
        // the *raw* scan string rather than the resolved one.
        let edit = root.join(".config/templedb/edit-workspaces/p/s");
        assert_eq!(
            status_tree_mismatch(Some(canon.to_str().unwrap()), edit.to_str().unwrap()),
            Some(canon.to_str().unwrap().to_string())
        );
    }

    /// A scan tree that does not exist is a mismatch, and so is the
    /// absence of one — except that the absence is `None`.
    ///
    /// The missing case is the one the `canonicalize`-versus-non-strict
    /// argument in [`status_tree_mismatch`]'s documentation turns on:
    /// this port takes Python's `except OSError` arm where Python
    /// resolves textually, and both answer *mismatch* because `shown`
    /// exists and the other path does not.
    #[test]
    fn a_missing_scan_tree_is_a_mismatch_and_no_scan_tree_is_not() {
        let root = header_tree("missing-scan");
        let canon = root.join(".config/templedb/checkouts/p");
        let gone = root.join("never-made");
        assert_eq!(
            status_tree_mismatch(Some(gone.to_str().unwrap()), canon.to_str().unwrap()),
            Some(gone.to_str().unwrap().to_string())
        );
        // `checkout_root` returning None, which is the port of
        // `_scan_tree`'s `ValueError`.
        assert_eq!(status_tree_mismatch(None, canon.to_str().unwrap()), None);
    }

    /// The two outcomes one line apart upstream: no row and no usable
    /// `repo_url` is an **error**, and a resolved path that is not there
    /// is a header-shaped hole.
    ///
    /// Collapsing them would make a project with no checkout at all
    /// print a status where upstream exits non-zero.
    #[test]
    fn nothing_to_resolve_is_an_error_and_a_missing_tree_is_not() {
        let err = checkout_info("ghost", &[], None, None, None, &|_| false).unwrap_err();
        assert_eq!(
            err.to_string(),
            "No active checkout found for project ghost",
            "upstream's ValueError text, which `status()` wraps in \
             `Failed to get status: `"
        );
        // A `://` in `repo_url` reaches the same refusal — it is not a
        // directory and `checkout_root` declines to treat it as one.
        assert!(
            checkout_info("ghost", &[], Some("templedb://ghost"), None, None, &|_| {
                false
            })
            .is_err()
        );
        // A row whose directory is gone resolves (the last-resort arm
        // has no predicate on it) and then fails the existence gate.
        let rows = vec![Checkout {
            id: 1,
            path: "/definitely/not/here".to_string(),
            kind: Some("canonical".to_string()),
            session_id: None,
        }];
        assert_eq!(
            checkout_info("p", &rows, None, None, None, &|_| false).unwrap(),
            None
        );
    }

    /// `edit_session_started` is carried through and printed by nothing.
    ///
    /// Asserted rather than left implicit, because "the renderer ignores
    /// it" is exactly the argument that would delete the field — and
    /// deleting it would change `vcs status --json`.
    #[test]
    fn the_edit_session_stamp_reaches_the_struct_and_not_the_lines() {
        let root = header_tree("stamp");
        let rows = vec![row(
            1,
            &root.join(".config/templedb/checkouts/p"),
            "canonical",
            None,
        )];
        let got = checkout_info("p", &rows, None, None, Some("2026-12-10 08:15:00"), &|_| {
            false
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            got.edit_session_started.as_deref(),
            Some("2026-12-10 08:15:00")
        );
        for line in render_checkout_header(Some(&got), "p") {
            assert!(
                !line.contains("08:15"),
                "upstream's `_human` prints it nowhere: {line}"
            );
        }
    }

    // --- step 71: the whole of `_human` ------------------------------

    /// A [`Lists`] with every list empty, which is what a clean project
    /// renders from.
    fn lists() -> Lists {
        Lists {
            branch: "main".to_string(),
            branch_id: 1,
            session_id: None,
            session_name: None,
            staged: Vec::new(),
            staged_by_others: Vec::new(),
            modified: Vec::new(),
            untracked: Vec::new(),
            conflicts: Vec::new(),
            pending_session_commits: 0,
        }
    }

    fn paths(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// What a caller writes to stdout: every line, each with a newline,
    /// which is what CPython's `print` per element produces.
    fn stdout(lines: &[String]) -> String {
        lines.iter().map(|l| format!("{l}\n")).collect()
    }

    /// The clean project, which is the one path with no trailing blank
    /// line.
    ///
    /// Two bytes of claim, and both matter: `No changes` is the last
    /// line, and `_human` **returns** on it — so neither the staged list
    /// nor `staged_by_others` can follow, which is the bug upstream's
    /// own comment records against this early return.
    #[test]
    fn a_clean_project_is_two_lines_and_no_trailing_blank() {
        let got = render_status(&lists(), "proj", None, &[], None);
        assert_eq!(got, ["On branch: main", "No changes"]);
        assert_eq!(stdout(&got), "On branch: main\nNo changes\n");
    }

    /// Every block of the default view at once, in upstream's order.
    ///
    /// The order is the claim: conflicts before staged, `staged_by_others`
    /// last, and the blank line that opens each heading. A per-block test
    /// cannot see any of it.
    #[test]
    fn the_default_view_is_upstreams_order_with_its_blank_lines() {
        let l = Lists {
            session_id: Some(12),
            session_name: Some("mine".to_string()),
            pending_session_commits: 3,
            staged: paths(&["a-staged.rs"]),
            staged_by_others: paths(&["c-others.rs"]),
            modified: paths(&["d-plain.rs"]),
            untracked: paths(&["e-new.rs"]),
            conflicts: paths(&["i-clash.rs"]),
            ..lists()
        };
        let got = render_status(&l, "proj", None, &[], None);
        assert_eq!(
            got,
            [
                "On branch: main",
                "Session: #12 (mine)",
                "Pending publish: 3 commit(s) in this session — run `templedb publish proj` \
                 to fast-forward onto shared HEAD (or `templedb vcs log --session` to view).",
                "",
                "Unmerged paths (commit is blocked):",
                "  conflict  i-clash.rs",
                "  Settle them:    templedb vcs reset proj --all",
                "  (drops the markers, keeps the content the database holds)",
                "",
                "Changes to be committed:",
                "  staged    a-staged.rs",
                "",
                "Changes not staged for commit:",
                "  modified  d-plain.rs",
                "",
                "Untracked files:",
                "  untracked e-new.rs",
                "",
                "Staged in other sessions (not included in your commit):",
                "  other     c-others.rs",
                "",
            ]
        );
    }

    /// The five label columns are ten characters wide each, after a
    /// two-space indent.
    ///
    /// The coincidence the renderer declines to exploit, asserted so that
    /// "they are all ten" is a measurement rather than a claim in a
    /// comment — and so that a `{:<10}` rewrite would be visibly the same
    /// program rather than invisibly a different one.
    ///
    /// It earned that sentence immediately: the comment it checks said
    /// *ten* of the whole prefix, which is twelve, and this test is how
    /// that was found rather than shipped.
    #[test]
    fn every_label_column_is_ten_characters() {
        let l = Lists {
            session_id: Some(1),
            staged: paths(&["f"]),
            staged_by_others: paths(&["f"]),
            modified: paths(&["f"]),
            untracked: paths(&["f"]),
            conflicts: paths(&["f"]),
            ..lists()
        };
        let got = render_status(&l, "proj", None, &[], None);
        let file_lines: Vec<&String> = got.iter().filter(|s| s.ends_with(" f")).collect();
        assert_eq!(file_lines.len(), 5, "one line per list: {got:?}");
        let mut labels = Vec::new();
        for line in file_lines {
            let label = line
                .strip_prefix("  ")
                .unwrap_or_else(|| panic!("`{line}` does not open with upstream's two spaces"))
                .strip_suffix('f')
                .unwrap_or_else(|| panic!("`{line}` does not end with the path"));
            assert_eq!(
                label.len(),
                10,
                "`{line}` pads its label to {} and not ten",
                label.len()
            );
            labels.push(label.trim_end().to_string());
        }
        labels.sort_unstable();
        assert_eq!(
            labels,
            ["conflict", "modified", "other", "staged", "untracked"],
            "the five words upstream prints"
        );
    }

    /// `--all` is a different second half, not an extra block.
    ///
    /// Three of the five lists, `clean` never consulted, and the early
    /// `return` that makes the rest unreachable. The case is deliberately
    /// one where the two halves *disagree*: `staged` and
    /// `staged_by_others` are both non-empty and neither appears as a
    /// flat list.
    #[test]
    fn the_all_view_prints_three_lists_and_returns() {
        let l = Lists {
            session_id: Some(12),
            session_name: Some("mine".to_string()),
            staged: paths(&["a-staged.rs"]),
            staged_by_others: paths(&["c-others.rs"]),
            modified: paths(&["d-plain.rs"]),
            untracked: paths(&["e-new.rs"]),
            conflicts: paths(&["i-clash.rs"]),
            ..lists()
        };
        let groups = [
            SessionGroup {
                session_id: 12,
                name: Some("mine".to_string()),
                author: Some("Zach Abel".to_string()),
                ended_at: None,
                files: paths(&["a-staged.rs"]),
            },
            SessionGroup {
                session_id: 13,
                name: None,
                author: Some("Someone Else".to_string()),
                ended_at: Some("2026-12-03 10:00:00".to_string()),
                files: paths(&["c-others.rs"]),
            },
        ];
        let got = render_status(&l, "proj", None, &[], Some(&groups));
        assert_eq!(
            got,
            [
                "On branch: main",
                "Session: #12 (mine)",
                "",
                "Session #12 (mine) [active] — Zach Abel:",
                "  staged    a-staged.rs",
                "",
                "Session #13 (unnamed) [ended] — Someone Else:",
                "  staged    c-others.rs",
                "",
                "Unmerged paths (commit is blocked for every session):",
                "  conflict  i-clash.rs",
                "",
                "Changes not staged for commit:",
                "  modified  d-plain.rs",
                "",
                "Untracked files:",
                "  untracked e-new.rs",
                "",
            ]
        );
        // The two the `--all` half drops, each asserted by its own
        // heading rather than by the list's contents: `a-staged.rs` is in
        // the group above, so only the heading distinguishes.
        let text = stdout(&got);
        assert!(!text.contains("Changes to be committed:"), "{text}");
        assert!(!text.contains("Staged in other sessions"), "{text}");
        assert!(!text.contains("Settle them:"), "{text}");
    }

    /// `is not None` and not truthiness: `--all` over a project with
    /// nothing staged anywhere has a message of its own, and it is not
    /// *No changes*.
    ///
    /// The one place in `_human` where the two tests would differ and
    /// upstream spells the stricter. A port using truthiness would fall
    /// through to the default half and print `No changes`, which is a
    /// different answer to a different question.
    #[test]
    fn an_empty_all_view_is_not_the_clean_message() {
        let got = render_status(&lists(), "proj", None, &[], Some(&[]));
        assert_eq!(
            got,
            ["On branch: main", "", "No staged files in any session.", "",]
        );
        assert!(!got.iter().any(|l| l == "No changes"));
    }

    /// The three falsy-but-not-NULL inputs this function tests for, each
    /// on its own.
    ///
    /// Zero live rows reach any of them — see [`render_status`] — so
    /// these are the only executable evidence that the conditions are
    /// Python's truthiness rather than `is_some()` and `!= None`.
    #[test]
    fn a_zero_session_an_empty_name_and_a_zero_count_are_falsy() {
        // id 0: no `Session:` line at all.
        let zero = Lists {
            session_id: Some(0),
            session_name: Some("named".to_string()),
            ..lists()
        };
        let got = render_status(&zero, "proj", None, &[], None);
        assert!(
            !got.iter().any(|l| l.starts_with("Session:")),
            "a session whose id is 0 is falsy upstream: {got:?}"
        );

        // An empty name renders as `unnamed`, exactly as NULL does.
        for name in [Some(String::new()), None] {
            let l = Lists {
                session_id: Some(7),
                session_name: name.clone(),
                ..lists()
            };
            let got = render_status(&l, "proj", None, &[], None);
            assert_eq!(got[1], "Session: #7 (unnamed)", "name = {name:?}");
        }

        // A pending count of 0 prints nothing; 1 prints the line.
        let none = render_status(&lists(), "proj", None, &[], None);
        assert!(!none.iter().any(|l| l.starts_with("Pending publish:")));
        let one = Lists {
            pending_session_commits: 1,
            ..lists()
        };
        let got = render_status(&one, "proj", None, &[], None);
        assert!(
            got[1].starts_with("Pending publish: 1 commit(s)"),
            "{got:?}"
        );
    }

    /// An empty group author renders as Python's `None`.
    ///
    /// The column is `NOT NULL` live and 0 of 1,606 rows are NULL, so
    /// this pins a word rather than a reachable state — and the word is
    /// upstream's, because `g['author']` is interpolated with no
    /// fallback while `label` two fields left has one. See
    /// [`SessionGroup::author`].
    #[test]
    fn a_null_group_author_renders_as_pythons_word() {
        let groups = [SessionGroup {
            session_id: 4,
            name: Some("n".to_string()),
            author: None,
            ended_at: None,
            files: Vec::new(),
        }];
        let got = render_status(&lists(), "proj", None, &[], Some(&groups));
        assert_eq!(got[2], "Session #4 (n) [active] — None:");
    }

    /// The two already-ported blocks are composed in, in upstream's
    /// order: merges after the pending line and before the header.
    ///
    /// The whole reason this function exists rather than a caller
    /// concatenating three `Vec`s — the order is upstream's and belongs
    /// where it can be checked against upstream.
    #[test]
    fn the_merge_lines_precede_the_checkout_header() {
        let merge = ActiveMerge {
            id: 9,
            status: "conflicted".to_string(),
            source_branch: "topic".to_string(),
            target_branch: "main".to_string(),
            author: Some("Zach Abel".to_string()),
            started_at: "2026-12-01 09:30:00".to_string(),
            conflict_count: 2,
            auto_merged_count: 0,
        };
        let l = Lists {
            session_id: Some(3),
            pending_session_commits: 1,
            ..lists()
        };
        let got = render_status(
            &l,
            "proj",
            Some(&info(Some("canonical"), false, true)),
            std::slice::from_ref(&merge),
            None,
        );
        let at = |needle: &str| {
            got.iter()
                .position(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("`{needle}` is missing from {got:?}"))
        };
        assert!(at("On branch:") < at("Session: #3"));
        assert!(at("Session: #3") < at("Pending publish:"));
        assert!(at("Pending publish:") < at("MERGE UNDERWAY: #9"));
        assert!(at("MERGE UNDERWAY: #9") < at("Checkout: /t/tree"));
        // And the header's own second line is still under it.
        assert!(at("Checkout: /t/tree") < at("overwritten by the next materialise"));
        // The clean path still terminates after all four blocks.
        assert_eq!(got.last().unwrap(), "No changes");
    }
}
