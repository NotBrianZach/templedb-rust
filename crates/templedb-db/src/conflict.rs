//! Everything `templedb commit <slug> <dir>` decides and prints
//! **before it opens a transaction**: the change report, the two guards
//! step 42 left, `_detect_conflicts`, and what `commit()` does with the
//! answer.
//!
//! Step 42 ported `_scan_changes`, which is the command's *input* half
//! — read a tree, read four tables, return three lists. This is the
//! half that decides whether those lists may land. It reads two more
//! tables and writes nothing, so it is still on the read side of the
//! tree layer's step 6 and still verifiable against CPython by calling
//! the same functions on the same live data.
//!
//! ```text
//! the conflict gate               step 64   before the scan, not after
//! _scan_changes                   step 42   the three lists
//! the zero-change path            step 42   Changes::total
//! the mass-deletion arithmetic    step 42   is_mass_deletion
//! the change report               here      what `commit()` prints
//! the mass-deletion refusal       here      its four lines
//! the mojibake guard              here      one baseline read per file
//! _detect_conflicts               here      two checks, three queries
//! _prompt_resolution_strategy     here      the no-TTY half of it
//! commit()'s strategy branch      here      abort / force / else
//! the transaction                 open      the write
//! ```
//!
//! # The gate is first, and that is observable
//!
//! Step 64's [`unresolved_conflicts`] and [`conflict_refusal_lines`] are
//! at the top of that table rather than beside the other two guards,
//! because upstream puts them above `_scan_changes` and says why: *"the
//! scan is the expensive part and its result cannot change the answer."*
//! The ordering is not an internal detail. Every other refusal in this
//! module prints the change report first, so its stdout is non-empty;
//! this one returns before the report exists, so **stdout is empty** and
//! a port that refused after printing it would differ from CPython in
//! the one stream the oracle byte-diffs — see `tree_parity.rs`'s
//! `conflict-gate-refuses` and `conflict-gate-allowed`.
//!
//! **Checkable down to the report and no further**, which step 64's
//! sabotage run measured rather than assumed: moving the gate to
//! between the scan and the report leaves stdout empty and passes both
//! arms. "Above the report" is the claim with evidence; "above the
//! scan" is upstream's cost argument and nothing here observes it.
//!
//! The seam is where it is because that is where upstream's own
//! `with self.vcs_repo.transaction():` is, and because everything above
//! it is observable: three of `commit()`'s refusal paths print their
//! decision and `return 1` without writing a row, which is what lets
//! [`crate::tests`]' sibling oracle run the real command against a
//! generated database and byte-diff its stdout. Below the seam nothing
//! prints until the write has already happened.
//!
//! # Why the renderings are here and not in `scan.rs`
//!
//! `scan.rs` returns facts and leaves wording to the caller, on the
//! stated grounds that *its* wording is the port's own invention — it
//! reports three deletion suppressions upstream logs two of and names
//! none. The strings in this module are the opposite case: every one of
//! them is upstream's, down to the emoji and the two-space indents, and
//! they are what a byte diff of the command compares. So they live
//! beside the decision that selects which of them gets printed, which
//! is one block of output and one function's worth of control flow.
//!
//! # Two checks that are not two versions of one check
//!
//! Python runs both over the same `modified` list and the first one to
//! fire wins by `continue`, so the order is load-bearing rather than
//! cosmetic:
//!
//! 1. **Intent-based** (2026-09-04). An applied `edit_intents` row whose
//!    `new_content_hash` *is* the file's current content — so the
//!    database moved forward because `templedb file set` wrote it — plus
//!    a workspace that never saw that content. Committing would write
//!    the workspace's older bytes over the newer ones, which is a
//!    revert dressed as a modification.
//! 2. **Version-based**, the classic one. The `checkout_snapshots` row
//!    records the `file_contents.version` this tree was materialised
//!    from; a different current version means somebody committed in
//!    between.
//!
//! The intent check is first *and* unconditional, where the version
//! check needs both a checkout row and a snapshot. That asymmetry is
//! what makes the ordering matter: a file with an intent ahead of it and
//! no snapshot is reported by check 1 and is invisible to check 2, so
//! reversing them would silently drop the case the 2026-09-13 incident
//! is about.
//!
//! # The incidents, because the refusals are the deliverable
//!
//! `--strategy force` reverted four agent-freeze fixes and four test
//! files on 2026-09-13, and `gui.py` plus `gui_helpers.py` the same way
//! on 2026-09-14. Both times the workspace had been materialised
//! *before* a `file set` and the force resolved the conflict in the
//! stale tree's favour. Upstream's answer is not to remove the force but
//! to split it: `--strategy force` still resolves a version conflict and
//! now **refuses** an intent one unless `--allow-revert-intents` is also
//! passed. That refusal is the single most load-bearing branch in this
//! module and it is reproduced exactly, including which of the two flags
//! is the one that has to be spelled twice.
//!
//! Check 1 also has a correction inside it, from 2026-09-20, and it is
//! the reason [`detect_conflicts`] reads a snapshot even for the intent
//! branch: firing on "an intent is ahead" alone made every legitimate
//! edit-on-top-of-an-intent look like a revert. The snapshot answers the
//! question that actually distinguishes them — did this tree see the
//! intent's content when it was cut? See `workspace_saw_current` in the
//! body.
//!
//! # One table, one view, and the view costs nothing
//!
//! `checkout_snapshots` is the **24th mirrored table**, at four of its
//! six columns when this module landed and at all six since step 53 —
//! `record_snapshot` writes `checked_out_at`, and the refresh needs an
//! identity on `id`. Neither column is read here.
//! `commit_files` is the **third view** in the subset and
//! is a translation rather than a copy: upstream it is already a view,
//! over `vcs_file_states` joined to `vcs_commits`, and both of those
//! have been mirrored since steps 19 and 5. So the second of this
//! module's two new schema objects is spelled out of columns the subset
//! already carried.
//!
//! # The query nobody can have written on purpose
//!
//! Python's `current` query is the one place in this port where a
//! `query_one` over a **one-to-many** join decides what a human reads
//! before choosing whether to force. See [`detect_conflicts`] for the
//! measurement — 708 live files, up to 8 matching rows, spans up to five
//! months — and for why the port spells `cf.id ASC` rather than `DESC`
//! even though `DESC` is the answer a reader would want.

use crate::fileset::{mojibake_repr, mojibake_runs};
use crate::scan::{Changes, ScanChange};
use crate::store::Store;
use crate::value::Value;
use anyhow::{Context, Result};
use std::path::Path;

/// Paths on this branch whose working-state content is conflict-marker
/// text that nobody has settled.
///
/// Upstream's `VCSService.unresolved_conflicts`, and the input to the
/// gate [`conflict_refusal_lines`] renders. One query over
/// `vcs_working_state` filtered to `state = 'conflict'`, joined to
/// `project_files` for the path and ordered by it — upstream's own
/// comment gives the reason for the `ORDER BY` and it is about the
/// message rather than the query: *"a conflict list that reshuffles
/// reads as changing when it has not."*
///
/// **Branch-wide and not session-scoped**, which is upstream's and is
/// deliberate on its side: a conflict is a property of the branch's
/// working set, and the session that merged is routinely not the
/// session that commits next. So this takes no session at all, and
/// unlike [`crate::status::lists`]'s fifth list it cannot be made
/// session-sensitive by accident.
///
/// # Why this is re-spelled rather than taken from `status.rs`
///
/// [`crate::status::lists`] computes a `conflicts` list from the same
/// table with the same join and the same `ORDER BY pf.file_path`, so
/// over any database the two return the same `Vec` in the same order.
/// It is still a second query here, because that is upstream's shape:
/// `get_status` and `unresolved_conflicts` are two functions reading
/// one table, and the second is documented as *"one query, three
/// callers"* — the staging exclusion and the refusal in each of the two
/// commit paths. Routing this through `lists` would also drag in work
/// this gate has no use for: a session name, `pending_in_session`'s
/// count, and a `Status::NoBranch` discriminant that answers a question
/// the caller has already answered by resolving the branch id it passes
/// in.
///
/// The README's *Known gaps* entry said step 63 had "already put its
/// input in place: `get_status`'s `conflicts` list is the same query".
/// That is true about the rows and wrong about the reuse, and it is
/// recorded here rather than silently: same result, separate function,
/// for the reason above.
///
/// # Live exposure is 0 and the column has never held the value
///
/// `SELECT DISTINCT state FROM vcs_working_state` returns four values
/// on the live file — `unmodified`, `added`, `deleted`, `modified` —
/// and `conflict` is not among them, because `vcs.py`'s merge path is
/// the only writer and `vcs_merges` holds 0 rows. So this function
/// returns the empty list over every live project, no sweep row can
/// reach the refusal it feeds, and the only thing that exercises it is
/// a generated row. That is `tree_parity.rs`'s two conflict-gate arms.
pub fn unresolved_conflicts(
    store: &dyn Store,
    project_id: i64,
    branch_id: i64,
) -> Result<Vec<String>> {
    let rows = store
        .query(
            "SELECT pf.file_path
               FROM vcs_working_state ws
               JOIN project_files pf ON ws.file_id = pf.id
              WHERE ws.project_id = ?1 AND ws.branch_id = ?2
                AND ws.state = 'conflict'
              ORDER BY pf.file_path",
            &[Value::from(project_id), Value::from(branch_id)],
        )
        .context("reading the branch's unsettled conflicts")?;
    rows.iter().map(|r| r.get_string(0)).collect()
}

/// The lines every commit path prints when it refuses on conflicts.
///
/// Upstream's `format_conflict_refusal`, which exists on its side for a
/// stated reason worth keeping: three paths reach a commit — `vcs
/// commit -p`, the workspace diff `templedb commit <dir>`, and `publish
/// run` — and *"a refusal whose wording depends on which command you
/// reached it through is the kind of thing that gets read as three
/// different problems."* **This port implements one of those three**,
/// the workspace-diff route, so the sharing has no second caller here
/// yet; the function is still shaped as upstream's because the next
/// route to land must print these bytes and not its own.
///
/// All of it goes to **stderr** — upstream routes every line through
/// `logger.error` — so like [`mass_delete_lines`] this refusal adds
/// nothing to stdout. And because the gate runs *before* the scan,
/// stdout on this path is empty outright: not the change report and
/// then a refusal, but nothing at all.
///
/// ```text
/// Refusing to commit: 2 file(s) are in conflict and nobody has settled them.
///   CONFLICT  src/a.rs
///   CONFLICT  src/b.rs
///   Their working-state content is conflict-marker text — '<<<<<<< ours' and the rest — which is neither side's content.
///   Settle them:      templedb vcs reset oracle --all
///                     (drops the markers, keeps the content the database already holds)
///   Or commit them:   --allow-conflicts
/// ```
///
/// **`paths[:10]`, then `... and N more`** — the same truncation
/// [`change_report`] applies at five, and unlike that one the sample is
/// not a divergence risk: [`unresolved_conflicts`] orders by path, so
/// which ten get named is decided by the `ORDER BY` and not by the
/// order rows happen to arrive in.
pub fn conflict_refusal_lines(project_slug: &str, paths: &[String]) -> Vec<String> {
    let mut out = vec![format!(
        "Refusing to commit: {} file(s) are in conflict and nobody has settled them.",
        paths.len()
    )];
    out.extend(paths.iter().take(10).map(|p| format!("  CONFLICT  {p}")));
    if paths.len() > 10 {
        out.push(format!("  ... and {} more", paths.len() - 10));
    }
    out.extend([
        "  Their working-state content is conflict-marker text — \
         '<<<<<<< ours' and the rest — which is neither side's content."
            .to_string(),
        format!("  Settle them:      templedb vcs reset {project_slug} --all"),
        "                    (drops the markers, keeps the content the \
         database already holds)"
            .to_string(),
        "  Or commit them:   --allow-conflicts".to_string(),
    ]);
    out
}

/// `commit()`'s `📊 Changes detected:` block.
///
/// One `print` for the header, then per non-empty list a count line,
/// up to five sample lines, and an `... and N more` line. The three
/// markers are `+`, `~` and `-`, in that order, and a list that is
/// empty prints nothing at all — so a commit with only modifications
/// prints one count line and not three.
///
/// ```text
/// 📊 Changes detected:
///    Added: 7 files
///       + a.py
///       ... and 2 more
///    Modified: 1 files
///       ~ b.py
/// ```
///
/// `files` is not pluralised, which is upstream's — `Added: 1 files` is
/// what it prints and what this prints. The leading `\n` on the header
/// lands as an empty line, like [`prompt`]'s.
///
/// **Which five**: Python slices `changes['added'][:5]`, and its lists
/// are in `os.walk` order for two of the three. [`Changes`]'s are
/// sorted by path — step 42's divergence, argued there — so on a list
/// longer than five the *sample* differs even when the set agrees. That
/// is a divergence in output and is named here as well as there,
/// because this is the function where it becomes visible.
pub fn change_report(changes: &Changes) -> Vec<String> {
    let mut out = vec![String::new(), "📊 Changes detected:".to_string()];
    for (label, marker, list) in [
        ("Added", '+', &changes.added),
        ("Modified", '~', &changes.modified),
        ("Deleted", '-', &changes.deleted),
    ] {
        if list.is_empty() {
            continue;
        }
        out.push(format!("   {label}: {} files", list.len()));
        for c in list.iter().take(5) {
            out.push(format!("      {marker} {}", c.file_path));
        }
        if list.len() > 5 {
            out.push(format!("      ... and {} more", list.len() - 5));
        }
    }
    out
}

/// The four lines `commit()` logs when the mass-deletion guard fires.
///
/// All four go to **stderr** — one `logger.error` and three
/// `logger.info` — so this refusal adds nothing to stdout beyond the
/// change report above it. Returned as lines anyway, because what a
/// caller does with them is print them somewhere and the split is the
/// caller's to apply.
///
/// The percentage is `n_deleted * 100 // tracked`, integer division, so
/// a 10-of-19 deletion reports 52 and not 52.6. Reproduced with
/// integer arithmetic rather than a formatted float, which is the same
/// call [`crate::is_mass_deletion`] made about the fraction one module
/// over.
pub fn mass_delete_lines(deleted: usize, tracked: usize, workspace_dir: &Path) -> Vec<String> {
    vec![
        format!(
            "Refusing to commit: {deleted} of {tracked} tracked file(s) \
             ({}%) are missing from {} and would be committed as deletions.",
            deleted * 100 / tracked,
            workspace_dir.display()
        ),
        "  Edit workspaces are per-session: \
         ~/.config/templedb/edit-workspaces/<slug>/<session-name>/"
            .to_string(),
        "  Run `templedb edit <slug>` to print the exact path; its PARENT \
         holds every session's tree and is not itself a workspace."
            .to_string(),
        "  If the deletions are real: --allow-mass-delete".to_string(),
    ]
}

/// One modification that gained double-encoded UTF-8.
///
/// Python's `suspect` tuple: the path, how many sequences the write
/// *added*, and up to six distinct decoded characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mojibake {
    pub file_path: String,
    /// `len(new_runs) - len(prev_runs)`, which is always positive — the
    /// test is whether the count went up, not whether any is present.
    pub added: usize,
    /// `sorted(set(new_runs))[:6]`, as characters. Rendered with
    /// Python's `repr` by [`mojibake_lines`].
    pub sample: Vec<String>,
}

/// `commit()`'s double-encoding guard, over the modifications.
///
/// The same guard `file set` applies, with three differences that are
/// all upstream's and none of which is cosmetic:
///
/// * **Modifications only.** An addition has no baseline, so the count
///   test is meaningless on one; upstream warns and commits. See
///   [`mojibake_warnings`].
/// * **The baseline is read per `file_id`**, through
///   `get_file_content`, where `file set` reads it per path. Same row;
///   different key, because a commit already has the id and a `file
///   set` has only the path.
/// * **A failed baseline read is swallowed** — `except Exception` with
///   a `logger.debug` — and the file is then judged against an empty
///   baseline, which makes any run at all suspicious. Reproduced: an
///   `Err` from the query is treated as `None` rather than propagated,
///   because upstream's `try` is what decides that an unreadable base
///   cannot block a commit on its own. This is the one place in this
///   module where the port discards an error, and it discards it where
///   upstream does.
///
/// Reading is skipped entirely when the new content has no runs, which
/// is upstream's `if not new_runs: continue` and is why this costs one
/// query per *suspicious* file rather than one per modification.
///
/// Binary content is not examined. Python's `getattr(change.content,
/// 'content_text', None)` is `None` for a binary blob and
/// `_mojibake_runs` returns `[]` for a non-`str`, so the guard cannot
/// fire on one — the same conclusion `fileset.rs` records for the same
/// reason.
pub fn mojibake_suspects(store: &dyn Store, modified: &[ScanChange]) -> Result<Vec<Mojibake>> {
    let mut out = Vec::new();
    for change in modified {
        let Some(text) = change.content.as_ref().and_then(|c| c.content_text()) else {
            continue;
        };
        let new_runs = mojibake_runs(text);
        if new_runs.is_empty() {
            continue;
        }
        // `except Exception: logger.debug(...)` — the baseline's
        // absence is not the commit's problem.
        let prev = change
            .file_id
            .and_then(|id| baseline_text(store, id).ok().flatten());
        let prev_runs = prev.as_deref().map_or_else(Vec::new, mojibake_runs);
        if new_runs.len() <= prev_runs.len() {
            continue;
        }
        let mut sample: Vec<String> = new_runs.clone();
        sample.sort();
        sample.dedup();
        sample.truncate(6);
        out.push(Mojibake {
            file_path: change.file_path.clone(),
            added: new_runs.len() - prev_runs.len(),
            sample,
        });
    }
    Ok(out)
}

/// `get_file_content(file_id)`, at the one column the guard reads.
///
/// Python selects eleven and the guard uses `content_text`. That is the
/// ninth select-and-discard in this port and the widest after `intent
/// list`'s, and it would have cost the subset three columns —
/// `storage_location`, `external_path` and `compression` — had the
/// projection been honoured rather than the reader.
fn baseline_text(store: &dyn Store, file_id: i64) -> Result<Option<String>> {
    let row = store
        .query_opt(
            "SELECT cb.content_text
               FROM file_contents fc
               JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
              WHERE fc.file_id = ?1 AND fc.is_current = 1",
            &[Value::from(file_id)],
        )
        .context("reading a mojibake baseline")?;
    row.and_then(|r| r.get_opt_string(0).transpose())
        .transpose()
}

/// The lines `commit()` logs when the mojibake guard fires.
///
/// stderr throughout: two `logger.error` groups and two `logger.info`
/// tails. The per-file line shows at most five suspects and then an
/// `... and N more`, where the *sample* inside each line is at most
/// six characters — two different truncations, both upstream's.
///
/// The characters are rendered with [`mojibake_repr`], which is
/// Python's `repr` and is **not** Rust's `{:?}`. This function used the
/// latter until the generated-database arm of `tree_parity.rs` ran it
/// against the real command: `repr` single-quotes and `{:?}`
/// double-quotes, so every line of this refusal differed by two bytes
/// and no test in the port could see it. See `fileset.rs`.
pub fn mojibake_lines(suspects: &[Mojibake]) -> Vec<String> {
    let mut out = vec![format!(
        "Refusing to commit: {} file(s) gained double-encoded UTF-8.",
        suspects.len()
    )];
    for s in suspects.iter().take(5) {
        let sample: Vec<String> = s.sample.iter().map(|c| mojibake_repr(c)).collect();
        out.push(format!(
            "  {}: +{} sequence{} -> {}",
            s.file_path,
            s.added,
            if s.added == 1 { "" } else { "s" },
            sample.join(" ")
        ));
    }
    if suspects.len() > 5 {
        out.push(format!("  ... and {} more", suspects.len() - 5));
    }
    out.push(
        "  That is UTF-8 read as Latin-1 and written back as UTF-8. Valid \
         UTF-8, so nothing downstream catches it."
            .to_string(),
    );
    out.push(
        "  Usual cause: `perl -0pi -e` inserting a literal above U+00FF, \
         which upgrades the whole buffer and re-encodes every pre-existing \
         character."
            .to_string(),
    );
    out.push("  If the sequences are what you meant: --allow-mojibake".to_string());
    out
}

/// The warnings `commit()` logs for *added* files with runs in them.
///
/// One `logger.warning` per added file, and the commit proceeds. The
/// sample here is four characters rather than six, which is upstream's
/// and is the third truncation in one guard.
///
/// Why it only warns is worth keeping: an addition has no baseline, and
/// a vendored blob trips the heuristic legitimately —
/// `frontend/public/pdf.worker.min.mjs` has two such sequences inside a
/// compressed glyph table. A guard that blocks a commit has to be wrong
/// approximately never, and on additions this one is not.
pub fn mojibake_warnings(added: &[ScanChange]) -> Vec<String> {
    let mut out = Vec::new();
    for change in added {
        let Some(text) = change.content.as_ref().and_then(|c| c.content_text()) else {
            continue;
        };
        let runs = mojibake_runs(text);
        if runs.is_empty() {
            continue;
        }
        let mut sample: Vec<String> = runs.clone();
        sample.sort();
        sample.dedup();
        sample.truncate(4);
        let sample: Vec<String> = sample.iter().map(|c| mojibake_repr(c)).collect();
        out.push(format!(
            "{} is new and contains {} sequence(s) that look like \
             double-encoded UTF-8 ({}). Committing anyway -- a new file has \
             no baseline to compare against.",
            change.file_path,
            runs.len(),
            sample.join(" ")
        ));
    }
    out
}

/// Which of [`detect_conflicts`]'s two checks produced a [`Conflict`].
///
/// Python carries this nowhere — the two branches build dicts with
/// different key sets and `commit()` tells them apart afterwards by
/// testing whether the string in `changed_by` contains `"intent
/// applied"`. That re-derivation is reproduced in [`decide`] rather
/// than replaced by this field, for the reason given there; the field
/// exists so a caller that wants the fact can have it without parsing
/// a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    /// Check 1: a `file set` wrote this file after the tree was cut.
    IntentAhead,
    /// Check 2: the current version is not the one the tree recorded.
    Version,
}

/// One entry of Python's `conflicts` list.
///
/// Python's dicts are not the same shape in the two branches — the
/// intent one carries `reason` and the version one does not, and
/// `your_version` is a string in the first and an `int` in the second.
/// Both are `String` here, rendered the way the f-string in `commit()`
/// renders them, because what a caller does with either is print it.
/// [`py_int`] is the one-line function that keeps `None` printing as
/// `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub kind: ConflictKind,
    pub file_path: String,
    /// `project_files.id`. `Option` only because [`ScanChange::file_id`]
    /// is; every modification has one.
    pub file_id: Option<i64>,
    /// Python's `your_version`.
    pub your_version: String,
    /// Python's `current_version`.
    pub current_version: String,
    /// Python's `changed_by`, which `commit()` prints only when it is
    /// truthy — so an empty string suppresses the line exactly as a
    /// missing key does. [`Conflict::lines`] reproduces the falsiness
    /// rather than the `None`-ness.
    pub changed_by: Option<String>,
    /// Python's `changed_at`. Printed on the same line as `changed_by`
    /// and **not** guarded by its own test, so a `None` here reaches
    /// stdout as the four characters `None`.
    pub changed_at: Option<String>,
    /// Python's `reason`, absent on a version conflict.
    pub reason: Option<String>,
}

impl Conflict {
    /// The lines `commit()` prints for this conflict, in order.
    ///
    /// Four `print`s upstream, two of them conditional:
    ///
    /// ```text
    ///    <file_path>
    ///       Your version: <your_version>
    ///       Current version: <current_version>
    ///       Changed by: <changed_by> at <changed_at>     if truthy
    ///       Reason: <reason>                             if truthy
    /// ```
    ///
    /// These go to **stdout** where every other line of a refusal goes
    /// to stderr through `logger`, which is upstream's split and not a
    /// choice this port makes. It matters because it is the half a byte
    /// diff of stdout can see.
    ///
    /// The `commit` *command* nonetheless prints them on stderr, since
    /// step 59: six of upstream's prints are on stdout and one of them
    /// is the change report, which made `$(templedb-rs commit …)` the
    /// report rather than the commit id. This function still records
    /// where upstream sends them, because that is the fact the oracle
    /// diffs — the stream is the caller's choice and the lines are not.
    /// See `main.rs`'s `commit_tree`.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![format!("   {}", self.file_path)];
        out.push(format!("      Your version: {}", self.your_version));
        out.push(format!("      Current version: {}", self.current_version));
        // `if conflict.get('changed_by')` — falsiness, so an empty
        // string takes the same branch as an absent key. Both are
        // representable: `vcs_commits.author` is NOT NULL live and is
        // free text, and the LEFT JOIN can miss and produce a NULL.
        if let Some(by) = self.changed_by.as_deref().filter(|s| !s.is_empty()) {
            out.push(format!(
                "      Changed by: {by} at {}",
                self.changed_at.as_deref().unwrap_or("None")
            ));
        }
        if let Some(reason) = self.reason.as_deref().filter(|s| !s.is_empty()) {
            out.push(format!("      Reason: {reason}"));
        }
        out
    }

    /// `commit()`'s test for "is this one of the conflicts a force
    /// would revert".
    ///
    /// A substring search over `changed_by`, which is what upstream
    /// does:
    ///
    /// ```python
    /// intent_conflicts = [c for c in conflicts
    ///                     if 'intent applied' in (c.get('changed_by') or '')]
    /// ```
    ///
    /// Reproduced rather than replaced by `kind == IntentAhead`, and the
    /// difference is reachable: `changed_by` on a *version* conflict is
    /// `vcs_commits.author`, which is free text written from
    /// `os.getenv('USER')`, so an author literally named `intent
    /// applied` is classified by upstream as an intent conflict and
    /// protected by a flag that has nothing to do with it. Measured
    /// 2026-11-26: 0 of the 9 distinct live authors contain the
    /// substring, so the collision is unreachable on this data and
    /// representable in one `UPDATE`. The unit tests reach it.
    ///
    /// Using `kind` here would be the tidier implementation and would be
    /// a silent divergence, which is the one outcome this project treats
    /// as a defect.
    pub fn reads_as_intent_conflict(&self) -> bool {
        self.changed_by
            .as_deref()
            .unwrap_or("")
            .contains("intent applied")
    }
}

/// Python's `str()` of a value that may be `None`.
///
/// `f"{None}"` is `"None"`, and both version columns are nullable:
/// `file_contents.version` is `INTEGER DEFAULT 1` with no `NOT NULL`
/// and `checkout_snapshots.version` is `NOT NULL` live but is the sort
/// of column a mirror carries without the constraint. 0 of the live
/// rows in either table are NULL, so this is reachable only from the
/// subset and from a fixture — the `external_ref` lesson again.
fn py_int(v: Option<i64>) -> String {
    match v {
        Some(n) => n.to_string(),
        None => "None".to_string(),
    }
}

/// The `checkouts` row id for one exact directory, or `None`.
///
/// Python's `CheckoutRepository.get_by_path`, projected to the one
/// column both callers use. `commit()` reads `checkout['id']` and
/// nothing else from it, and `_detect_conflicts` the same, so selecting
/// the other six would be a select-and-discard — the seventh in this
/// port.
///
/// **No `is_active` filter**, which is Python's, and the same call
/// [`crate::checkout_at`] documents one module over: a retired row
/// still identifies the tree that was materialised at that path, and a
/// commit into a tree whose checkout was deactivated still wants its
/// snapshots. 35 of the 278 snapshot-bearing checkouts are active, so
/// filtering would throw away the conflict evidence for 243 trees.
///
/// `query_opt` with no tie-break, for `checkout_at`'s reason: the live
/// table declares `UNIQUE(project_id, checkout_path)` so the predicate
/// matches at most one row, and the subset does not declare it, which is
/// why this is not a `query_one` entitled to assume uniqueness.
/// Measured 2026-11-26: 0 duplicate `(project_id, checkout_path)`
/// groups in 278 rows.
pub fn checkout_id(store: &dyn Store, project_id: i64, path: &str) -> Result<Option<i64>> {
    let row = store
        .query_opt(
            "SELECT id
               FROM checkouts
              WHERE project_id = ?1 AND checkout_path = ?2",
            &[Value::from(project_id), Value::from(path)],
        )
        .context("finding a checkout by its path")?;

    row.map(|r| r.get_i64(0)).transpose()
}

/// What `file_contents` and `commit_files` say about one file right now.
///
/// The second and third fields are the half that is not a function of
/// the file: they name a commit, and *which* commit is the subject of
/// the long note on [`detect_conflicts`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct Current {
    version: Option<i64>,
    content_hash: String,
    author: Option<String>,
    commit_timestamp: Option<String>,
}

/// A `checkout_snapshots` row: what the database held for this file when
/// this tree was cut.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    version: Option<i64>,
    content_hash: Option<String>,
}

/// `_detect_conflicts(project_id, workspace_dir, modified_files)`.
///
/// `modified` is [`crate::Changes::modified`] — the composition is the
/// point, and it is also how the oracle drives both sides: step 42's
/// function produces the list and this one judges it, so a disagreement
/// about a conflict cannot be a disagreement about the scan.
///
/// # Three queries per modified file, and Python's count is four
///
/// Upstream calls `get_by_path` once, outside the loop, then per file
/// runs the `current` query, `get_snapshot` and the `intent_ahead`
/// query. This runs `current`, the snapshot and the intent query in the
/// same order and resolves the checkout once, which is upstream's own
/// hoist rather than an optimisation added here. The snapshot query is
/// skipped entirely when there is no checkout row, which is also
/// upstream's `if checkout:`.
///
/// The intent query runs **even when the first two produce nothing**,
/// and that is reproduced rather than short-circuited. With `current`
/// absent the bound hash is NULL, `new_content_hash = NULL` matches no
/// row, and the result is the `None` the branch below needs — so the
/// query is a guaranteed miss that upstream pays for on every modified
/// file of every project with no current content. It is reproduced
/// because skipping it would be a behaviour change the moment
/// `new_content_hash` became nullable, and because the port's rule is
/// that a cost-only divergence has to be argued from an invariant that
/// is written down. Here the invariant is `NOT NULL` on the live column,
/// which the subset does not carry.
///
/// # The `current` query names an arbitrary commit, and the port makes
/// the arbitrariness total
///
/// ```sql
/// SELECT fc.version, fc.content_hash, c.author, c.commit_timestamp
///   FROM file_contents fc
///   LEFT JOIN commit_files cf
///     ON cf.file_id = fc.file_id AND cf.new_content_hash = fc.content_hash
///   LEFT JOIN vcs_commits c ON c.id = cf.commit_id
///  WHERE fc.file_id = ? AND fc.is_current = 1
/// ```
///
/// `fc` resolves to exactly one row — the live table declares
/// `UNIQUE(file_id, is_current)` and 0 files have two current rows. The
/// **join does not**: a file whose content has ever been committed twice
/// under the same hash matches once per commit, and `query_one` takes
/// whichever the engine hands back first. So `author` and
/// `commit_timestamp` — the `Changed by: … at …` line a user reads to
/// decide whether to force — are unordered.
///
/// Measured against the live database on 2026-11-26, over CPython 3.13.15
/// driving the same SQLite the reference binary uses:
///
/// ```text
/// files where the join matches >1 row          708
/// widest match                                   8 commits
/// of those 708, natural first row == lowest cf.id
///                                              708
/// of those 708, lowest cf.id is also the
///   oldest commit_timestamp                    702
/// widest span between oldest and newest        2026-05-16 → 2026-07-26
/// ```
///
/// Two things follow, and they point opposite ways.
///
/// **The port spells `ORDER BY cf.id ASC`.** 708 of 708 says the lowest
/// `cf.id` is what Python already gets, so `ASC` is a *reproduction*
/// and `DESC` would be a divergence on every one of those files. It is
/// the same move as the `NULLS LAST` two modules over: naming the order
/// the engine happens to produce is how a total key gets added without
/// changing an answer. And a total key is needed, because this port has
/// two backends and nothing obliges Postgres to agree with SQLite about
/// which row of an unordered join arrives first.
///
/// **Upstream names the wrong commit, and it is reported rather than
/// fixed.** The row `ASC` pins is the *first* commit ever to carry the
/// file's current content, not the one that most recently set it: 702 of
/// the 708 are also the oldest by timestamp, and one example is five
/// months and eight commits stale. The line exists to tell a user who
/// changed the file under them. Changing it is a change to what the
/// command answers, which is upstream's call; see the README.
///
/// # `applied_at DESC` is a nullable sort with no tie-break
///
/// The intent query is `ORDER BY applied_at DESC LIMIT 1` and
/// `edit_intents.applied_at` is nullable, which is the divergence
/// `edittree.rs` measured both engines on: a bare `DESC` puts a NULL
/// last on SQLite and first on Postgres. Python runs on SQLite only, so
/// `NULLS LAST` is what reproduces it.
///
/// There is also no tie-break, and the predicate is not unique:
/// measured 2026-11-26, **82 `(project_id, file_path, new_content_hash)`
/// groups hold more than one applied intent**, the widest holding 5. **0
/// of the 82 have two rows sharing an `applied_at`**, so `LIMIT 1` is
/// deterministic on this data and the port's added `id DESC` changes no
/// current answer — the same verification step 24 ran on
/// `_get_last_committed_content`. It is added anyway because the thing
/// it protects against is the two backends disagreeing, and 0 is a
/// measurement of today's rows rather than a property of the column.
///
/// # What is reproduced because it is redundant only by construction
///
/// The intent branch tests `change.content.hash_sha256 !=
/// current['content_hash']`, and a file is in `modified` precisely
/// because those two differ — `_scan_changes` compared the same tree
/// hash against the same `is_current` row. So the test is a re-test.
///
/// It is kept, and not because it is harmless: the two reads are
/// unfenced, so a `file set` landing between the scan and this function
/// makes it false and suppresses the conflict. That is a real window and
/// it is upstream's, and a port that dropped the condition would close
/// a window it had not been asked to close.
pub fn detect_conflicts(
    store: &dyn Store,
    project_id: i64,
    workspace_dir: &Path,
    modified: &[ScanChange],
) -> Result<Vec<Conflict>> {
    // `str(workspace_dir)` upstream, where `workspace_dir` is already
    // `Path(args.workspace_dir).resolve()`. The caller resolves; this
    // takes the path it is given, so the two agree exactly when the
    // caller does what `commit()` does.
    let dir = workspace_dir.to_string_lossy();
    let checkout = checkout_id(store, project_id, &dir)?;

    let mut conflicts = Vec::new();

    for change in modified {
        let current = current_content(store, change.file_id)?;

        // `if checkout:` — no snapshot query at all without a row,
        // which is upstream's and is the difference between three
        // queries per file and two.
        let snapshot = match (checkout, change.file_id) {
            (Some(cid), Some(fid)) => snapshot_of(store, cid, fid)?,
            _ => None,
        };

        let intent = intent_ahead(
            store,
            project_id,
            &change.file_path,
            current.as_ref().map(|c| c.content_hash.as_str()),
        )?;

        // `bool(snapshot and current and snapshot['content_hash'] ==
        // current['content_hash'])`. The 2026-09-20 correction: a
        // workspace that was materialised *with* the intent's content
        // is editing on top of it, not reverting it.
        //
        // A NULL `snapshot.content_hash` is falsy in Python and
        // compares unequal here, and the two agree: `and` on a `None`
        // yields `None`, `bool(None)` is false, and so is
        // `None == Some(h)`. The live column is `TEXT NOT NULL` with 0
        // NULLs; the subset's is not.
        let workspace_saw_current = match (&snapshot, &current) {
            (Some(s), Some(c)) => s.content_hash.as_deref() == Some(c.content_hash.as_str()),
            _ => false,
        };

        if let (Some(intent), Some(cur)) = (&intent, &current) {
            let workspace_hash = change.content.as_ref().map(|c| c.hash_sha256.as_str());
            if workspace_hash != Some(cur.content_hash.as_str()) && !workspace_saw_current {
                let applied_at = intent.applied_at.clone();
                conflicts.push(Conflict {
                    kind: ConflictKind::IntentAhead,
                    file_path: change.file_path.clone(),
                    file_id: change.file_id,
                    your_version: "workspace (stale)".to_string(),
                    current_version: format!("DB (via intent #{})", intent.id),
                    changed_by: Some(format!(
                        "file set intent applied {}",
                        applied_at.as_deref().unwrap_or("None")
                    )),
                    changed_at: applied_at,
                    reason: Some(format!(
                        "workspace is behind DB — a `templedb file set` wrote this file \
                         after the workspace was last synced. Committing would revert \
                         that write. Refresh with `templedb file cat <slug> {}` > \
                         workspace-path, or pass --strategy force to overwrite.",
                        change.file_path
                    )),
                });
                // Python's `continue`: one conflict per file, and the
                // intent one wins.
                continue;
            }
        }

        // `if not checkout or not snapshot: continue`. The `checkout`
        // half is redundant given the `snapshot` half — no checkout
        // means no snapshot query ran — and is reproduced because it is
        // upstream's shape, not because it decides anything.
        let (Some(snap), Some(cur)) = (&snapshot, &current) else {
            continue;
        };

        if cur.version != snap.version {
            conflicts.push(Conflict {
                kind: ConflictKind::Version,
                file_path: change.file_path.clone(),
                file_id: change.file_id,
                your_version: py_int(snap.version),
                current_version: py_int(cur.version),
                changed_by: cur.author.clone(),
                changed_at: cur.commit_timestamp.clone(),
                reason: None,
            });
        }
    }

    Ok(conflicts)
}

/// The `current` query. See [`detect_conflicts`] for the `cf.id ASC`
/// measurement.
fn current_content(store: &dyn Store, file_id: Option<i64>) -> Result<Option<Current>> {
    // Python binds `change.file_id` whatever it is; a `None` would make
    // the predicate match nothing. A modification always has one, so
    // this arm is `_scan_changes`'s invariant restated rather than a
    // case either implementation handles.
    let Some(file_id) = file_id else {
        return Ok(None);
    };

    let row = store
        .query_opt(
            "SELECT fc.version, fc.content_hash, c.author, c.commit_timestamp
               FROM file_contents fc
               LEFT JOIN commit_files cf
                 ON cf.file_id = fc.file_id
                AND cf.new_content_hash = fc.content_hash
               LEFT JOIN vcs_commits c ON c.id = cf.commit_id
              WHERE fc.file_id = ?1 AND fc.is_current = 1
              ORDER BY cf.id ASC
              LIMIT 1",
            &[Value::from(file_id)],
        )
        .context("reading a file's current content for the conflict check")?;

    row.map(|r| {
        Ok(Current {
            version: r.get_opt_i64(0)?,
            content_hash: r.get_string(1)?,
            author: r.get_opt_string(2)?,
            commit_timestamp: r.get_opt_string(3)?,
        })
    })
    .transpose()
}

/// `CheckoutRepository.get_snapshot`, at two of its three columns.
///
/// `checked_out_at` is selected upstream and read by nobody —
/// `_detect_conflicts` touches `version` and `content_hash` only — so it
/// is the eighth select-and-discard in this port. It *was* also the
/// reason `checkout_snapshots` was mirrored at four columns rather than
/// six, and is not any more: step 53's `record_snapshot` writes it. The
/// projection here is unchanged, because what a reader discards is not a
/// reason to select it.
fn snapshot_of(store: &dyn Store, checkout_id: i64, file_id: i64) -> Result<Option<Snapshot>> {
    let row = store
        .query_opt(
            "SELECT version, content_hash
               FROM checkout_snapshots
              WHERE checkout_id = ?1 AND file_id = ?2",
            &[Value::from(checkout_id), Value::from(file_id)],
        )
        .context("reading a checkout snapshot")?;

    // No tie-break and no `LIMIT`: the live table declares
    // `UNIQUE(checkout_id, file_id)`, so the predicate is a key. Same
    // call as `checkout_id` above and for the same stated reason.
    row.map(|r| {
        Ok(Snapshot {
            version: r.get_opt_i64(0)?,
            content_hash: r.get_opt_string(1)?,
        })
    })
    .transpose()
}

/// An applied `edit_intents` row whose content *is* the file's current
/// content.
#[derive(Debug, Clone, PartialEq, Eq)]
struct IntentAhead {
    id: i64,
    applied_at: Option<String>,
}

/// The `intent_ahead` query. See [`detect_conflicts`] for why
/// `NULLS LAST` and `id DESC` are spelled out.
fn intent_ahead(
    store: &dyn Store,
    project_id: i64,
    file_path: &str,
    current_hash: Option<&str>,
) -> Result<Option<IntentAhead>> {
    let hash = match current_hash {
        Some(h) => Value::from(h),
        // `current['content_hash'] if current else None`. A NULL bound
        // into an `=` makes the predicate unknown for every row, so the
        // query is a guaranteed miss rather than a match-anything.
        None => Value::Null,
    };

    let row = store
        .query_opt(
            "SELECT id, applied_at
               FROM edit_intents
              WHERE project_id = ?1
                AND file_path = ?2
                AND status = 'applied'
                AND new_content_hash = ?3
              ORDER BY applied_at DESC NULLS LAST, id DESC
              LIMIT 1",
            &[Value::from(project_id), Value::from(file_path), hash],
        )
        .context("looking for an applied intent ahead of the workspace")?;

    row.map(|r| {
        Ok(IntentAhead {
            id: r.get_i64(0)?,
            applied_at: r.get_opt_string(1)?,
        })
    })
    .transpose()
}

/// `commit()`'s three-way branch on `strategy`.
///
/// Python compares the string against `'abort'` and `'force'` and sends
/// everything else to one `else`, so three variants is the whole
/// surface. `Unimplemented` carries the string because the message
/// prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Strategy {
    Abort,
    Force,
    /// Python's `else`: `Strategy '<s>' not yet implemented`.
    ///
    /// **Unreachable from the CLI**, and worth saying because it looks
    /// like a live branch: `--strategy` is declared
    /// `choices=['abort', 'force']`, so argparse rejects anything else
    /// with its own exit 2 before `commit()` runs. The only way in is
    /// [`prompt`] returning `rebase`, which needs a TTY and a user
    /// typing `r`. So this arm exists in the port for the same reason it
    /// exists upstream — the prompt offers an option the command cannot
    /// honour.
    Unimplemented(String),
}

impl Strategy {
    /// `strategy == 'abort'` / `== 'force'` / else, as a parse.
    pub fn parse(s: &str) -> Strategy {
        match s {
            "abort" => Strategy::Abort,
            "force" => Strategy::Force,
            other => Strategy::Unimplemented(other.to_string()),
        }
    }
}

/// What `_prompt_resolution_strategy` prints, and what it decides
/// without a terminal.
///
/// The TTY half of upstream's function is an `input()` loop and is not
/// here: a decision that reads stdin cannot be a function, and the port
/// keeps the decision testable by making the terminal an input. The
/// caller supplies `stdin_is_tty` and gets back the lines to print plus
/// either a strategy or `None` meaning "upstream would now block on
/// `input()`".
///
/// The no-TTY branch is the one that matters, and upstream's comment
/// says why: a scripted or agent invocation would otherwise hang
/// forever. It prints one extra line and returns `abort`. Every sweep
/// row, every subprocess and every `templedb ai agent` run takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    /// The lines upstream prints, in order, to **stdout**.
    pub lines: Vec<String>,
    /// `abort` without a terminal; `None` where upstream reads stdin.
    pub strategy: Option<Strategy>,
}

/// `_prompt_resolution_strategy()`, minus the `input()` loop.
pub fn prompt(stdin_is_tty: bool) -> Prompt {
    // The leading `\n` is upstream's and lands as an empty line.
    let mut lines = vec![
        String::new(),
        "How would you like to resolve?".to_string(),
        "  [a] Abort commit (recommended)".to_string(),
        "  [f] Force commit (overwrite other changes)".to_string(),
        "  [r] Attempt auto-rebase (not yet implemented)".to_string(),
    ];
    if stdin_is_tty {
        return Prompt {
            lines,
            strategy: None,
        };
    }
    lines.push("Choice: (no TTY — auto-abort; pass --strategy force to override)".to_string());
    Prompt {
        lines,
        strategy: Some(Strategy::Abort),
    }
}

/// What `commit()` does once it has a conflict list and a strategy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Continue to the write. Either there were no conflicts, or
    /// `--force` meant none were looked for, or a `force` strategy
    /// resolved them.
    ///
    /// `reverting` counts the intent conflicts being deliberately
    /// reverted under `--allow-revert-intents`, which upstream warns
    /// about and then proceeds; it is 0 on every other path here.
    Proceed { reverting: usize },
    /// `strategy == 'abort'`, explicit or auto. Exit 1.
    Abort,
    /// `--strategy force` over intent conflicts with no
    /// `--allow-revert-intents`. Exit 1. The paths are the ones
    /// upstream lists under `intent-conflict:`.
    RefuseRevert { paths: Vec<String> },
    /// Python's `else`. Exit 1.
    Unimplemented { strategy: String },
}

/// `commit()`'s conflict branch, as a function.
///
/// `force` is the `--force` flag, which is **not** `--strategy force`:
/// it suppresses [`detect_conflicts`] entirely rather than resolving its
/// output, so with it set there is no conflict list to print and no
/// strategy to choose. Two flags with one word between them, and the
/// difference is whether the user ever sees which files were in
/// conflict.
///
/// `strategy` is `None` where upstream would have blocked on `input()`;
/// that cannot happen without a terminal, and [`prompt`] is where the
/// terminal is decided. A `None` here is reported as [`Decision::Abort`]
/// — the same answer the no-TTY branch gives — because a library has no
/// third thing to do and abort is upstream's own default for the case it
/// could not ask about.
pub fn decide(conflicts: &[Conflict], strategy: Option<Strategy>, allow_revert: bool) -> Decision {
    if conflicts.is_empty() {
        return Decision::Proceed { reverting: 0 };
    }
    match strategy.unwrap_or(Strategy::Abort) {
        Strategy::Abort => Decision::Abort,
        Strategy::Force => {
            let paths: Vec<String> = conflicts
                .iter()
                .filter(|c| c.reads_as_intent_conflict())
                .map(|c| c.file_path.clone())
                .collect();
            if !paths.is_empty() && !allow_revert {
                return Decision::RefuseRevert { paths };
            }
            Decision::Proceed {
                reverting: if allow_revert { paths.len() } else { 0 },
            }
        }
        Strategy::Unimplemented(s) => Decision::Unimplemented { strategy: s },
    }
}

/// The lines upstream prints after `Commit aborted by user`.
///
/// stdout, where the `logger.info` above them is stderr.
pub fn abort_lines(project_slug: &str, workspace_dir: &Path) -> Vec<String> {
    vec![
        String::new(),
        "To resolve:".to_string(),
        format!(
            "  1. Checkout fresh copy: templedb project checkout {project_slug} \
             /tmp/{project_slug}-fresh"
        ),
        format!(
            "  2. Manually merge your changes from {}",
            workspace_dir.display()
        ),
        "  3. Commit again".to_string(),
    ]
}

/// The lines upstream prints when `--strategy force` refuses to revert.
///
/// One `intent-conflict: <path>` per refused file, then one `print` of a
/// four-line block built with `\n` inside a single string — so the blank
/// line before `Options:` is part of that literal rather than a separate
/// call. Reproduced line for line because this is the message standing
/// between a user and the 2026-09-13 incident.
pub fn refuse_revert_lines(
    paths: &[String],
    project_slug: &str,
    workspace_dir: &Path,
) -> Vec<String> {
    let mut out: Vec<String> = paths
        .iter()
        .map(|p| format!("  intent-conflict: {p}"))
        .collect();
    out.push(String::new());
    out.push("Options:".to_string());
    out.push("  A. Refresh workspace from DB:".to_string());
    out.push(format!(
        "     templedb project checkout {project_slug} {} --force",
        workspace_dir.display()
    ));
    out.push("     then commit again — the file_set content will be preserved.".to_string());
    out.push(
        "  B. Really want to revert those file_sets? pass --allow-revert-intents \
         in addition to --strategy force."
            .to_string(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{Body, FileContent};
    use crate::scan::ChangeKind;
    use crate::testdb;

    /// Checkout 1: the snapshot for file 1 is `h-main` at version 2,
    /// which is what is current.
    const CANONICAL: &str = "/home/t/.config/templedb/checkouts/alpha";
    /// Checkout 3: the snapshot for file 1 is `h-main-old` at version
    /// 1, so it is a version behind and never saw the current content.
    const OWNED: &str = "/home/t/.config/templedb/edit-workspaces/alpha/owned";
    /// No `checkouts` row names this, so `get_by_path` misses and no
    /// snapshot query runs at all.
    const UNREGISTERED: &str = "/tmp/not-a-checkout";

    /// One entry of `changes['modified']`, which is the only list
    /// `_detect_conflicts` is ever given.
    fn modified(path: &str, file_id: i64, hash: &str) -> ScanChange {
        ScanChange {
            kind: ChangeKind::Modified,
            file_path: path.to_string(),
            file_id: Some(file_id),
            old_hash: Some("h-whatever".to_string()),
            content: Some(FileContent {
                body: Body::Text {
                    text: "x\n".to_string(),
                    line_count: 1,
                },
                file_size: 2,
                hash_sha256: hash.to_string(),
            }),
        }
    }

    /// `src/main.rs` edited in a tree, which is the case every test
    /// below varies one input of.
    fn main_rs() -> Vec<ScanChange> {
        vec![modified("src/main.rs", 1, "h-mine")]
    }

    /// Flip the fixture's proposed intent on `src/main.rs` — whose
    /// `new_content_hash` is already `h-main`, the file's current
    /// content — into an applied one. That is exactly the shape check 1
    /// looks for, and it is one `UPDATE` away in the fixture because
    /// the row is the `file set` that wrote the content.
    const APPLY_INTENT_2: &str = "UPDATE edit_intents \
         SET status = 'applied', applied_at = '2026-10-05 00:00:00' \
         WHERE id = 2";

    #[test]
    fn a_tree_whose_snapshot_matches_current_has_no_conflict() {
        let c = testdb::fixture();
        let got = detect_conflicts(&c, 1, Path::new(CANONICAL), &main_rs()).unwrap();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn a_tree_a_version_behind_is_a_version_conflict() {
        let c = testdb::fixture();
        let got = detect_conflicts(&c, 1, Path::new(OWNED), &main_rs()).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].kind, ConflictKind::Version);
        assert_eq!(got[0].file_path, "src/main.rs");
        assert_eq!(got[0].your_version, "1");
        assert_eq!(got[0].current_version, "2");
        // Commit 12 is the one carrying `h-main` for file 1.
        assert_eq!(got[0].changed_by.as_deref(), Some("zach"));
        assert_eq!(got[0].changed_at.as_deref(), Some("2026-02-02 00:00:00"));
        assert_eq!(got[0].reason, None);
        assert!(!got[0].reads_as_intent_conflict());
    }

    #[test]
    fn a_file_with_no_snapshot_in_this_tree_is_not_a_conflict() {
        // `if not checkout or not snapshot: continue`. Checkout 3 has a
        // row for file 1 and none for file 4, so the same tree answers
        // differently for two files — which is the point.
        let c = testdb::fixture();
        let got = detect_conflicts(
            &c,
            1,
            Path::new(OWNED),
            &[modified("README.md", 4, "h-mine")],
        )
        .unwrap();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn an_unregistered_directory_produces_no_version_conflicts() {
        let c = testdb::fixture();
        let got = detect_conflicts(&c, 1, Path::new(UNREGISTERED), &main_rs()).unwrap();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn a_file_with_no_current_content_is_not_a_conflict() {
        // `notes.md` is the fixture's path-only row: a `project_files`
        // row with no `is_current` content behind it. `current` is
        // `None`, so neither check can fire — and the intent query
        // still runs, with a NULL bound into its `=`.
        let c = testdb::fixture();
        let got = detect_conflicts(
            &c,
            1,
            Path::new(CANONICAL),
            &[modified("notes.md", 2, "h-mine")],
        )
        .unwrap();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn an_applied_intent_ahead_of_a_stale_tree_is_an_intent_conflict() {
        let c = testdb::fixture();
        c.execute_batch(APPLY_INTENT_2).unwrap();
        let got = detect_conflicts(&c, 1, Path::new(OWNED), &main_rs()).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].kind, ConflictKind::IntentAhead);
        assert_eq!(got[0].your_version, "workspace (stale)");
        assert_eq!(got[0].current_version, "DB (via intent #2)");
        assert_eq!(
            got[0].changed_by.as_deref(),
            Some("file set intent applied 2026-10-05 00:00:00")
        );
        assert_eq!(got[0].changed_at.as_deref(), Some("2026-10-05 00:00:00"));
        assert!(got[0].reason.as_deref().unwrap().contains("src/main.rs"));
        assert!(got[0].reads_as_intent_conflict());
    }

    #[test]
    fn the_intent_check_wins_over_the_version_check_on_the_same_file() {
        // Checkout 3 would also fire the version check — 1 against 2 —
        // and upstream `continue`s after the intent one, so exactly one
        // conflict is reported and it is the intent.
        let c = testdb::fixture();
        c.execute_batch(APPLY_INTENT_2).unwrap();
        let got = detect_conflicts(&c, 1, Path::new(OWNED), &main_rs()).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, ConflictKind::IntentAhead);
    }

    #[test]
    fn a_tree_that_saw_the_intents_content_is_editing_on_top_of_it() {
        // The 2026-09-20 correction, on the same rows as the test two
        // above with only the tree changed: checkout 1's snapshot hash
        // *is* the current one, so this is a progression rather than a
        // revert — and the version check then finds 2 against 2.
        let c = testdb::fixture();
        c.execute_batch(APPLY_INTENT_2).unwrap();
        let got = detect_conflicts(&c, 1, Path::new(CANONICAL), &main_rs()).unwrap();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn an_intent_is_reported_even_with_no_checkout_row_at_all() {
        // The asymmetry the module comment names: check 1 needs no
        // checkout and check 2 needs one, so an unregistered tree is
        // invisible to the version check and still protected from a
        // revert.
        let c = testdb::fixture();
        c.execute_batch(APPLY_INTENT_2).unwrap();
        let got = detect_conflicts(&c, 1, Path::new(UNREGISTERED), &main_rs()).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].kind, ConflictKind::IntentAhead);
    }

    #[test]
    fn a_workspace_already_holding_the_current_content_is_not_a_revert() {
        // `change.content.hash_sha256 != current['content_hash']`. A
        // modification cannot normally have the current hash — that is
        // what made it a modification — so this is the window between
        // `_scan_changes` and here, reproduced rather than closed.
        let c = testdb::fixture();
        c.execute_batch(APPLY_INTENT_2).unwrap();
        let got = detect_conflicts(
            &c,
            1,
            Path::new(OWNED),
            &[modified("src/main.rs", 1, "h-main")],
        )
        .unwrap();
        // Falls through to the version check, which still fires.
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, ConflictKind::Version);
    }

    #[test]
    fn an_intent_naming_a_hash_that_is_not_current_is_not_ahead() {
        // Intent 1 is already `applied` and names `h-main-old`, which
        // is file 1's *previous* content. It did not write what is
        // there now, so it is not ahead of anything.
        let c = testdb::fixture();
        let got = detect_conflicts(&c, 1, Path::new(OWNED), &main_rs()).unwrap();
        assert_eq!(got[0].kind, ConflictKind::Version);
    }

    #[test]
    fn a_proposed_intent_is_not_ahead() {
        // Intent 2 names the current hash and is `proposed`, which is
        // the fixture's default state and the reason APPLY_INTENT_2
        // exists.
        let c = testdb::fixture();
        let got = detect_conflicts(&c, 1, Path::new(UNREGISTERED), &main_rs()).unwrap();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn the_newest_applied_intent_wins_and_a_null_applied_at_loses() {
        // `ORDER BY applied_at DESC NULLS LAST, id DESC`. Three rows
        // naming the current hash: a NULL, an older one and a newer
        // one. On SQLite a bare `DESC` already puts the NULL last; the
        // clause is what makes Postgres agree.
        let c = testdb::fixture();
        c.execute_batch(
            "INSERT INTO edit_intents
                 (id, project_id, file_path, new_content_hash, status,
                  created_at, applied_at)
             VALUES
                 (90, 1, 'src/main.rs', 'h-main', 'applied',
                     '2026-10-01 00:00:00', NULL),
                 (91, 1, 'src/main.rs', 'h-main', 'applied',
                     '2026-10-02 00:00:00', '2026-10-02 00:00:00'),
                 (92, 1, 'src/main.rs', 'h-main', 'applied',
                     '2026-10-03 00:00:00', '2026-10-03 00:00:00')",
        )
        .unwrap();
        let got = detect_conflicts(&c, 1, Path::new(OWNED), &main_rs()).unwrap();
        assert_eq!(got[0].current_version, "DB (via intent #92)");
    }

    #[test]
    fn a_tied_applied_at_is_broken_by_the_highest_id() {
        // 0 of the 82 live groups with more than one applied intent
        // have a tie, so this is the fixture reaching what the data
        // does not.
        let c = testdb::fixture();
        c.execute_batch(
            "INSERT INTO edit_intents
                 (id, project_id, file_path, new_content_hash, status,
                  created_at, applied_at)
             VALUES
                 (90, 1, 'src/main.rs', 'h-main', 'applied',
                     '2026-10-02 00:00:00', '2026-10-02 00:00:00'),
                 (91, 1, 'src/main.rs', 'h-main', 'applied',
                     '2026-10-02 00:00:00', '2026-10-02 00:00:00')",
        )
        .unwrap();
        let got = detect_conflicts(&c, 1, Path::new(OWNED), &main_rs()).unwrap();
        assert_eq!(got[0].current_version, "DB (via intent #91)");
    }

    #[test]
    fn the_commit_named_is_the_first_to_carry_the_hash_not_the_last() {
        // The upstream finding as a test. A second commit carries
        // `h-main` for file 1, so the join matches twice; `cf.id ASC`
        // pins the older row, which is what SQLite already hands Python
        // for all 708 live files with this shape.
        let c = testdb::fixture();
        c.execute_batch(
            "INSERT INTO vcs_commits
                 (id, project_id, branch_id, commit_hash, author,
                  commit_message, commit_timestamp)
             VALUES (90, 1, 1, 'LATER90', 'later-author', 'later',
                     '2026-11-01 00:00:00');
             INSERT INTO vcs_file_states
                 (commit_id, file_id, file_path, change_type, content_hash,
                  file_size, line_count)
             VALUES (90, 1, 'src/main.rs', 'modified', 'h-main', 26, 3)",
        )
        .unwrap();
        let got = detect_conflicts(&c, 1, Path::new(OWNED), &main_rs()).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].changed_by.as_deref(), Some("zach"));
        assert_eq!(got[0].changed_at.as_deref(), Some("2026-02-02 00:00:00"));
    }

    #[test]
    fn a_deletion_row_is_never_the_commit_a_conflict_names() {
        // The view's `CASE`: a deleted row's `new_content_hash` is
        // NULL, so the join cannot match it however new the commit is.
        // Without the `CASE` this row's `content_hash` would be NULL
        // anyway — so the case is built with a non-NULL hash on a
        // `deleted` row, which the live table permits and 29 live rows
        // do not have.
        let c = testdb::fixture();
        c.execute_batch(
            "INSERT INTO vcs_commits
                 (id, project_id, branch_id, commit_hash, author,
                  commit_message, commit_timestamp)
             VALUES (90, 1, 1, 'LATER90', 'later-author', 'later',
                     '2026-11-01 00:00:00');
             INSERT INTO vcs_file_states
                 (commit_id, file_id, file_path, change_type, content_hash,
                  file_size, line_count)
             VALUES (90, 1, 'src/main.rs', 'deleted', 'h-main', 26, 3)",
        )
        .unwrap();
        let got = detect_conflicts(&c, 1, Path::new(OWNED), &main_rs()).unwrap();
        assert_eq!(got[0].changed_by.as_deref(), Some("zach"));
    }

    #[test]
    fn a_file_whose_content_no_commit_carries_names_no_author() {
        // The LEFT JOIN missing. File 5 is beta's `a_b.txt`, whose
        // `h-ab` appears in no `vcs_file_states` row, so `author` and
        // `commit_timestamp` are NULL and the `Changed by` line is
        // suppressed.
        let c = testdb::fixture();
        c.execute_batch(
            "INSERT INTO checkouts
                 (id, project_id, checkout_path, checkout_at, is_active, kind)
             VALUES (90, 2, '/tmp/beta-tree', '2026-05-01 00:00:00', 1, 'edit');
             INSERT INTO checkout_snapshots
                 (checkout_id, file_id, content_hash, version, checked_out_at)
             VALUES (90, 5, 'h-ab-old', 7, '2026-05-01 00:00:00')",
        )
        .unwrap();
        let got = detect_conflicts(
            &c,
            2,
            Path::new("/tmp/beta-tree"),
            &[modified("a_b.txt", 5, "h-mine")],
        )
        .unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].changed_by, None);
        assert_eq!(got[0].changed_at, None);
        assert_eq!(got[0].lines().len(), 3, "no `Changed by` line");
    }

    #[test]
    fn a_null_version_prints_as_none_and_still_differs() {
        // `current['version'] != snapshot['version']` with a `None` on
        // one side: Python's `!=` says they differ and so does
        // `Option`'s. 0 live rows in either column are NULL.
        let c = testdb::fixture();
        c.execute_batch(
            "UPDATE file_contents SET version = NULL WHERE file_id = 1 AND is_current = 1",
        )
        .unwrap();
        let got = detect_conflicts(&c, 1, Path::new(OWNED), &main_rs()).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].current_version, "None");
        assert_eq!(got[0].your_version, "1");
    }

    #[test]
    fn only_one_of_the_two_versions_can_be_null() {
        // The asymmetry is worth a test rather than a sentence, because
        // the two columns read alike and are not alike:
        // `file_contents.version` is `INTEGER DEFAULT 1` with no `NOT
        // NULL`, so the test above reaches it; `checkout_snapshots.
        // version` is `NOT NULL` live *and* in the mirrored subset, so
        // the symmetric case — both NULL, which Python's `!=` would
        // call equal — is unreachable by constraint on both backends.
        //
        // `Snapshot::version` is still an `Option` so the row reader
        // asserts nothing the DDL already guarantees. This pins that
        // the guarantee is real rather than assumed.
        let c = testdb::fixture();
        let err = c
            .execute_batch("UPDATE checkout_snapshots SET version = NULL WHERE id = 3")
            .expect_err("the NOT NULL is what makes the both-NULL case unreachable");
        assert!(format!("{err:#}").contains("NOT NULL"), "{err:#}");
    }

    #[test]
    fn a_retired_checkout_still_supplies_its_snapshots() {
        // No `is_active` filter, which is Python's. Checkout 4 is
        // inactive; give it a stale snapshot and the conflict stands.
        let c = testdb::fixture();
        c.execute_batch(
            "INSERT INTO checkout_snapshots
                 (checkout_id, file_id, content_hash, version, checked_out_at)
             VALUES (4, 1, 'h-main-old', 1, '2026-04-01 00:00:00')",
        )
        .unwrap();
        let got = detect_conflicts(
            &c,
            1,
            Path::new("/home/t/.config/templedb/edit-workspaces/alpha/retired"),
            &main_rs(),
        )
        .unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].kind, ConflictKind::Version);
    }

    #[test]
    fn the_right_path_in_the_wrong_project_finds_no_checkout() {
        let c = testdb::fixture();
        let got = detect_conflicts(&c, 2, Path::new(OWNED), &main_rs()).unwrap();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn checkout_id_reads_the_row_for_the_exact_path() {
        let c = testdb::fixture();
        assert_eq!(checkout_id(&c, 1, CANONICAL).unwrap(), Some(1));
        assert_eq!(checkout_id(&c, 1, OWNED).unwrap(), Some(3));
        assert_eq!(checkout_id(&c, 1, UNREGISTERED).unwrap(), None);
        assert_eq!(checkout_id(&c, 2, CANONICAL).unwrap(), None);
    }

    #[test]
    fn every_modified_file_is_judged_independently() {
        let c = testdb::fixture();
        let got = detect_conflicts(
            &c,
            1,
            Path::new(OWNED),
            &[
                modified("README.md", 4, "h-mine"),
                modified("src/main.rs", 1, "h-mine"),
            ],
        )
        .unwrap();
        // Order is the input's, which is `Changes::modified`'s, which
        // step 42 sorted by path. README.md has no snapshot in this
        // tree and src/main.rs does.
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].file_path, "src/main.rs");
    }

    // ---- the lines, and the decision over them ----

    fn version_conflict(path: &str, by: Option<&str>, at: Option<&str>) -> Conflict {
        Conflict {
            kind: ConflictKind::Version,
            file_path: path.to_string(),
            file_id: Some(1),
            your_version: "3".to_string(),
            current_version: "5".to_string(),
            changed_by: by.map(str::to_string),
            changed_at: at.map(str::to_string),
            reason: None,
        }
    }

    #[test]
    fn the_conflict_block_is_pythons_four_prints() {
        let c = version_conflict("a.py", Some("zach"), Some("2026-11-01 00:00:00"));
        assert_eq!(
            c.lines(),
            vec![
                "   a.py",
                "      Your version: 3",
                "      Current version: 5",
                "      Changed by: zach at 2026-11-01 00:00:00",
            ]
        );
    }

    #[test]
    fn an_empty_author_suppresses_the_line_as_a_missing_one_does() {
        assert_eq!(
            version_conflict("a.py", Some(""), Some("t")).lines().len(),
            3
        );
        assert_eq!(version_conflict("a.py", None, Some("t")).lines().len(), 3);
    }

    #[test]
    fn a_missing_timestamp_reaches_stdout_as_the_word_none() {
        let c = version_conflict("a.py", Some("zach"), None);
        assert_eq!(c.lines()[3], "      Changed by: zach at None");
    }

    #[test]
    fn an_author_named_intent_applied_reads_as_an_intent_conflict() {
        // Upstream's substring test, and the collision it admits. 0 of
        // the 9 distinct live authors reach it; this is what does.
        let c = version_conflict("a.py", Some("intent applied by hand"), Some("t"));
        assert_eq!(c.kind, ConflictKind::Version);
        assert!(c.reads_as_intent_conflict());
        assert_eq!(
            decide(&[c], Some(Strategy::Force), false),
            Decision::RefuseRevert {
                paths: vec!["a.py".to_string()]
            }
        );
    }

    #[test]
    fn no_conflicts_proceeds_whatever_the_strategy() {
        for s in [None, Some(Strategy::Abort), Some(Strategy::Force)] {
            assert_eq!(decide(&[], s, false), Decision::Proceed { reverting: 0 });
        }
    }

    #[test]
    fn a_version_conflict_under_force_proceeds_and_reverts_nothing() {
        let c = version_conflict("a.py", Some("zach"), Some("t"));
        assert_eq!(
            decide(&[c], Some(Strategy::Force), false),
            Decision::Proceed { reverting: 0 }
        );
    }

    #[test]
    fn an_intent_conflict_under_force_alone_is_refused() {
        let c = Conflict {
            changed_by: Some("file set intent applied 2026-11-01 00:00:00".to_string()),
            ..version_conflict("a.py", None, None)
        };
        assert_eq!(
            decide(std::slice::from_ref(&c), Some(Strategy::Force), false),
            Decision::RefuseRevert {
                paths: vec!["a.py".to_string()]
            }
        );
        assert_eq!(
            decide(&[c], Some(Strategy::Force), true),
            Decision::Proceed { reverting: 1 }
        );
    }

    #[test]
    fn a_mixed_list_refuses_on_the_intent_half_alone() {
        let intent = Conflict {
            changed_by: Some("file set intent applied t".to_string()),
            ..version_conflict("b.py", None, None)
        };
        let plain = version_conflict("a.py", Some("zach"), Some("t"));
        assert_eq!(
            decide(&[plain, intent], Some(Strategy::Force), false),
            Decision::RefuseRevert {
                paths: vec!["b.py".to_string()]
            }
        );
    }

    #[test]
    fn an_absent_strategy_aborts_rather_than_asking() {
        let c = version_conflict("a.py", Some("zach"), Some("t"));
        assert_eq!(decide(&[c], None, false), Decision::Abort);
    }

    #[test]
    fn a_strategy_neither_implementation_has_is_reported_by_name() {
        let c = version_conflict("a.py", Some("zach"), Some("t"));
        assert_eq!(
            decide(&[c], Some(Strategy::parse("rebase")), false),
            Decision::Unimplemented {
                strategy: "rebase".to_string()
            }
        );
    }

    #[test]
    fn the_two_strategies_the_cli_offers_parse_and_the_rest_do_not() {
        assert_eq!(Strategy::parse("abort"), Strategy::Abort);
        assert_eq!(Strategy::parse("force"), Strategy::Force);
        assert_eq!(
            Strategy::parse("Force"),
            Strategy::Unimplemented("Force".to_string())
        );
    }

    #[test]
    fn without_a_terminal_the_prompt_decides_for_itself() {
        let p = prompt(false);
        assert_eq!(p.strategy, Some(Strategy::Abort));
        assert_eq!(p.lines.len(), 6);
        assert_eq!(p.lines[0], "");
        assert_eq!(p.lines[1], "How would you like to resolve?");
        assert_eq!(
            p.lines[5],
            "Choice: (no TTY — auto-abort; pass --strategy force to override)"
        );
    }

    #[test]
    fn with_a_terminal_the_prompt_declines_to_decide() {
        let p = prompt(true);
        assert_eq!(p.strategy, None);
        assert_eq!(p.lines.len(), 5);
    }

    #[test]
    fn the_abort_hint_names_the_directory_it_was_given() {
        let lines = abort_lines("templedb", Path::new("/tmp/ws"));
        assert_eq!(lines[0], "");
        assert_eq!(lines[1], "To resolve:");
        assert_eq!(
            lines[2],
            "  1. Checkout fresh copy: templedb project checkout templedb /tmp/templedb-fresh"
        );
        assert_eq!(lines[3], "  2. Manually merge your changes from /tmp/ws");
        assert_eq!(lines[4], "  3. Commit again");
    }

    #[test]
    fn the_refusal_lists_one_line_per_path_then_the_options_block() {
        let lines = refuse_revert_lines(
            &["a.py".to_string(), "b.py".to_string()],
            "templedb",
            Path::new("/tmp/ws"),
        );
        assert_eq!(lines[0], "  intent-conflict: a.py");
        assert_eq!(lines[1], "  intent-conflict: b.py");
        assert_eq!(lines[2], "");
        assert_eq!(lines[3], "Options:");
        assert_eq!(lines[4], "  A. Refresh workspace from DB:");
        assert_eq!(
            lines[5],
            "     templedb project checkout templedb /tmp/ws --force"
        );
    }

    // ---- guard 0, the conflict gate ----

    /// Both conflicts on the branch, in path order, whoever staged them.
    ///
    /// The fixture's two conflict rows are deliberately split on the one
    /// axis upstream does *not* filter: 48 is `i-clash.rs` and unstaged,
    /// 49 is `j-clash-held.rs` and staged by session 12. So a port that
    /// gave this query the session filter `modified` has would return
    /// one row and pass a test asserting "some conflicts are found".
    /// Asserting the whole `Vec` is what makes the omission the failure.
    #[test]
    fn the_gate_names_both_conflicts_whoever_staged_them() {
        let db = testdb::fixture_with_status_rows();
        assert_eq!(
            unresolved_conflicts(&db, 4, 4).unwrap(),
            ["i-clash.rs", "j-clash-held.rs"],
            "branch-wide and not session-scoped, which is upstream's"
        );
    }

    /// A conflict on a sibling branch is not this branch's.
    ///
    /// Branch 5 carries one row, `h-branch.rs`, and it is `modified`.
    /// The point is the `branch_id` conjunct rather than the state one:
    /// a gate that read the project and not the branch would refuse a
    /// commit to `topic` because `main` is mid-merge, which is a refusal
    /// upstream does not make and the kind that cannot be worked around.
    #[test]
    fn a_conflict_on_another_branch_is_not_this_branchs() {
        let db = testdb::fixture_with_status_rows();
        assert!(unresolved_conflicts(&db, 4, 5).unwrap().is_empty());
    }

    /// The refusal is upstream's seven lines for two paths.
    ///
    /// Spelled out rather than summarised because these bytes are the
    /// contract: `conf_check` byte-diffs the command's stdout and this
    /// block is on stderr, where the comparison is per-line and a line
    /// this port invents would be a line CPython's stderr does not
    /// contain.
    #[test]
    fn the_refusal_is_pythons_lines_in_pythons_order() {
        let lines =
            conflict_refusal_lines("oracle", &["src/a.rs".to_string(), "src/b.rs".to_string()]);
        assert_eq!(
            lines,
            [
                "Refusing to commit: 2 file(s) are in conflict and nobody has settled them.",
                "  CONFLICT  src/a.rs",
                "  CONFLICT  src/b.rs",
                "  Their working-state content is conflict-marker text — '<<<<<<< ours' \
                 and the rest — which is neither side's content.",
                "  Settle them:      templedb vcs reset oracle --all",
                "                    (drops the markers, keeps the content the database \
                 already holds)",
                "  Or commit them:   --allow-conflicts",
            ]
        );
    }

    /// One path still reads `1 file(s)`, which is upstream's f-string.
    ///
    /// Separate from the test above because the plural is the sort of
    /// thing a port tidies on the way past, and tidying it here would
    /// be a silent divergence in a refusal's first line.
    #[test]
    fn a_single_conflict_is_still_announced_as_file_s() {
        let lines = conflict_refusal_lines("oracle", &["only.rs".to_string()]);
        assert_eq!(
            lines[0],
            "Refusing to commit: 1 file(s) are in conflict and nobody has settled them."
        );
    }

    /// Ten named, then a tail counting the rest.
    ///
    /// `paths[:10]` and `len(paths) - 10` upstream. Twelve paths rather
    /// than eleven so the tail's count is a number that cannot be
    /// confused with the off-by-one it would be if the slice were `[:11]`.
    #[test]
    fn more_than_ten_conflicts_name_ten_and_count_the_rest() {
        let paths: Vec<String> = (0..12).map(|i| format!("f{i:02}.rs")).collect();
        let lines = conflict_refusal_lines("oracle", &paths);
        assert_eq!(
            lines[0].split(' ').nth(3),
            Some("12"),
            "the header counts all"
        );
        let named: Vec<&String> = lines.iter().filter(|l| l.contains("CONFLICT")).collect();
        assert_eq!(named.len(), 10);
        assert_eq!(named[0], "  CONFLICT  f00.rs");
        assert_eq!(named[9], "  CONFLICT  f09.rs");
        assert_eq!(lines[11], "  ... and 2 more");
    }

    /// Exactly ten prints no tail.
    ///
    /// The boundary `> 10` rather than `>= 10`, and the sibling of
    /// [`Self::exactly_five_prints_no_tail`] one guard over.
    #[test]
    fn exactly_ten_conflicts_print_no_tail() {
        let paths: Vec<String> = (0..10).map(|i| format!("f{i:02}.rs")).collect();
        let lines = conflict_refusal_lines("oracle", &paths);
        assert!(
            !lines.iter().any(|l| l.contains("more")),
            "ten is not more than ten"
        );
    }

    // ---- the change report and the two guards ----

    /// `Changes` with the three lists supplied and the rest at their
    /// empty values. Only the lists are read by anything here.
    fn changes_of(added: &[&str], modified: &[&str], deleted: &[&str]) -> Changes {
        let mk = |paths: &[&str], kind: ChangeKind| -> Vec<ScanChange> {
            paths
                .iter()
                .enumerate()
                .map(|(i, p)| ScanChange {
                    kind,
                    file_path: (*p).to_string(),
                    file_id: Some(i as i64 + 1),
                    old_hash: None,
                    content: None,
                })
                .collect()
        };
        Changes {
            added: mk(added, ChangeKind::Added),
            modified: mk(modified, ChangeKind::Modified),
            deleted: mk(deleted, ChangeKind::Deleted),
            tracked_count: 10,
            lost: Vec::new(),
            skipped_unscanned: Vec::new(),
            skipped_path_only: Vec::new(),
            skipped_newer_than_tree: Vec::new(),
            deleted_debris: Vec::new(),
        }
    }

    #[test]
    fn an_empty_list_contributes_nothing_to_the_report() {
        let c = changes_of(&[], &["b.py"], &[]);
        assert_eq!(
            change_report(&c),
            vec![
                "",
                "📊 Changes detected:",
                "   Modified: 1 files",
                "      ~ b.py",
            ]
        );
    }

    #[test]
    fn the_report_names_three_markers_in_pythons_order() {
        let c = changes_of(&["a"], &["b"], &["c"]);
        let lines = change_report(&c);
        assert_eq!(lines[2], "   Added: 1 files");
        assert_eq!(lines[3], "      + a");
        assert_eq!(lines[4], "   Modified: 1 files");
        assert_eq!(lines[5], "      ~ b");
        assert_eq!(lines[6], "   Deleted: 1 files");
        assert_eq!(lines[7], "      - c");
    }

    #[test]
    fn the_report_shows_five_then_counts_the_rest() {
        // `[:5]` and `len - 5`, and `files` is not pluralised either
        // way — `Added: 1 files` is what upstream prints.
        let paths: Vec<String> = (0..7).map(|i| format!("f{i}.py")).collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let c = changes_of(&refs, &[], &[]);
        let lines = change_report(&c);
        assert_eq!(lines[2], "   Added: 7 files");
        assert_eq!(lines.len(), 2 + 1 + 5 + 1);
        assert_eq!(lines[8], "      ... and 2 more");
    }

    #[test]
    fn exactly_five_prints_no_tail() {
        let paths: Vec<String> = (0..5).map(|i| format!("f{i}.py")).collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let c = changes_of(&refs, &[], &[]);
        assert_eq!(change_report(&c).len(), 2 + 1 + 5);
    }

    #[test]
    fn the_mass_delete_percentage_is_integer_division() {
        // 10 of 19 is 52.6%, and upstream's `//` prints 52.
        let lines = mass_delete_lines(10, 19, Path::new("/tmp/ws"));
        assert!(
            lines[0].contains("10 of 19 tracked file(s) (52%)"),
            "{lines:?}"
        );
        assert!(lines[0].contains("missing from /tmp/ws"), "{lines:?}");
        assert_eq!(lines.len(), 4);
        assert!(lines[3].ends_with("mass-delete"), "{lines:?}");
    }

    /// UTF-8 read as Latin-1 and written back as UTF-8, which is what
    /// the guard looks for. The same helper shape `fileset.rs`'s tests
    /// use.
    fn double_encode(s: &str) -> String {
        s.bytes().map(|b| b as char).collect()
    }

    fn text_change(kind: ChangeKind, path: &str, file_id: Option<i64>, text: &str) -> ScanChange {
        ScanChange {
            kind,
            file_path: path.to_string(),
            file_id,
            old_hash: None,
            content: Some(FileContent {
                body: Body::Text {
                    text: text.to_string(),
                    line_count: 1,
                },
                file_size: text.len() as u64,
                hash_sha256: "h-mine".to_string(),
            }),
        }
    }

    #[test]
    fn clean_text_is_never_suspect() {
        let c = testdb::fixture();
        let m = [text_change(
            ChangeKind::Modified,
            "src/main.rs",
            Some(1),
            "plain\n",
        )];
        assert!(mojibake_suspects(&c, &m).unwrap().is_empty());
    }

    #[test]
    fn a_modification_that_gains_sequences_is_suspect() {
        // File 1's baseline is `fn main() {}\n` — no runs — so one
        // added sequence is one more than zero.
        let c = testdb::fixture();
        let body = double_encode("héllo\n");
        let m = [text_change(
            ChangeKind::Modified,
            "src/main.rs",
            Some(1),
            &body,
        )];
        let got = mojibake_suspects(&c, &m).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].added, 1);
        assert_eq!(got[0].sample, vec!["é"]);
        let lines = mojibake_lines(&got);
        assert_eq!(
            lines[0],
            "Refusing to commit: 1 file(s) gained double-encoded UTF-8."
        );
        // Single-quoted, because Python's `repr` is, and `{:?}` is not.
        assert_eq!(lines[1], "  src/main.rs: +1 sequence -> 'é'");
    }

    #[test]
    fn a_count_that_does_not_rise_is_not_suspect() {
        // The test is on the count, not on presence: a file that is
        // already corrupt stays editable and a repair lands.
        let c = testdb::fixture();
        let corrupt = double_encode("héllo — ✓\n");
        c.execute_batch(&format!(
            "UPDATE content_blobs SET content_text = '{}' WHERE hash_sha256 = 'h-main'",
            corrupt.replace('\'', "''")
        ))
        .unwrap();
        // The same three sequences: not a rise.
        let m = [text_change(
            ChangeKind::Modified,
            "src/main.rs",
            Some(1),
            &corrupt,
        )];
        assert!(mojibake_suspects(&c, &m).unwrap().is_empty());
        // One fewer: a repair.
        let repaired = double_encode("héllo\n");
        let m = [text_change(
            ChangeKind::Modified,
            "src/main.rs",
            Some(1),
            &repaired,
        )];
        assert!(mojibake_suspects(&c, &m).unwrap().is_empty());
    }

    #[test]
    fn a_file_with_no_baseline_is_judged_against_nothing() {
        // `notes.md` is the fixture's path-only row, so the baseline
        // query misses and the guard fires on any run at all — which is
        // upstream's swallowed-read behaviour rather than a special
        // case.
        let c = testdb::fixture();
        let body = double_encode("é\n");
        let m = [text_change(
            ChangeKind::Modified,
            "notes.md",
            Some(2),
            &body,
        )];
        assert_eq!(mojibake_suspects(&c, &m).unwrap().len(), 1);
    }

    #[test]
    fn binary_content_cannot_be_suspect() {
        let c = testdb::fixture();
        let m = [ScanChange {
            kind: ChangeKind::Modified,
            file_path: "logo.png".to_string(),
            file_id: Some(7),
            old_hash: None,
            content: Some(FileContent {
                body: Body::Binary(vec![0x89, 0x50, 0xc3, 0xa9]),
                file_size: 4,
                hash_sha256: "h-mine".to_string(),
            }),
        }];
        assert!(mojibake_suspects(&c, &m).unwrap().is_empty());
    }

    #[test]
    fn the_refusal_shows_five_files_and_six_characters() {
        // Two truncations in one message, both upstream's: five files,
        // and six characters inside each line.
        let suspects: Vec<Mojibake> = (0..7)
            .map(|i| Mojibake {
                file_path: format!("f{i}.py"),
                added: 2,
                sample: "abcdef".chars().map(|c| c.to_string()).collect(),
            })
            .collect();
        let lines = mojibake_lines(&suspects);
        assert_eq!(
            lines[0],
            "Refusing to commit: 7 file(s) gained double-encoded UTF-8."
        );
        assert_eq!(lines[1], "  f0.py: +2 sequences -> 'a' 'b' 'c' 'd' 'e' 'f'");
        assert_eq!(lines[6], "  ... and 2 more");
    }

    #[test]
    fn an_addition_only_warns_and_shows_four_characters() {
        let body = double_encode("é—✓…\u{a0}\n");
        let a = [text_change(ChangeKind::Added, "new.py", None, &body)];
        let warn = mojibake_warnings(&a);
        assert_eq!(warn.len(), 1);
        assert!(
            warn[0].starts_with("new.py is new and contains 5 sequence(s)"),
            "{warn:?}"
        );
        assert!(warn[0].ends_with("no baseline to compare against."));
    }

    #[test]
    fn the_two_mojibake_halves_are_split_by_the_caller_not_by_the_kind() {
        // Worth pinning because it reads like a bug: handed an
        // *addition*, `mojibake_suspects` reports it. The split is
        // upstream's and is positional — `commit()` runs the blocking
        // loop over `changes['modified']` and the warning loop over
        // `changes['added']` — so neither function inspects
        // `change_type`, and a port that filtered on `ChangeKind` here
        // would be making a decision upstream makes one frame up.
        let c = testdb::fixture();
        let body = double_encode("é\n");
        let a = [text_change(ChangeKind::Added, "new.py", None, &body)];
        assert_eq!(mojibake_suspects(&c, &a).unwrap().len(), 1);
        let m = [text_change(
            ChangeKind::Modified,
            "src/main.rs",
            Some(1),
            &body,
        )];
        assert_eq!(mojibake_warnings(&m).len(), 1);
    }

    #[test]
    fn a_clean_addition_warns_about_nothing() {
        let a = [text_change(ChangeKind::Added, "new.py", None, "plain\n")];
        assert!(mojibake_warnings(&a).is_empty());
    }
}
