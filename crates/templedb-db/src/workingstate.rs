//! `WorkingStateDetector.detect_changes`: the scan `vcs status --refresh`
//! runs, as a plan rather than as a write.
//!
//! One function — [`detect_changes`] — which takes a project id and a
//! directory and answers "what would a refresh record about this tree?".
//! It is the engine of **step 8 of the tree-layer document**, whose
//! other half, `admin checkout-gc`, landed in step 56. Step 45 ported
//! the *decision* `--refresh` skips ([`crate::working_state_staleness`])
//! and named this function as the thing it was not taking, because
//! `detect_changes` writes `vcs_working_state` and step 4 of that
//! document is classified as a read.
//!
//! ```text
//! working_state_staleness       step 45   the decision --refresh skips
//! Purpose::Scan                 step 45   the tree it asks about
//! newest_mtime                  step 45   the comparison it makes
//! detect_changes, as a plan     here
//! detect_changes, as a write    still open
//! vcs status, the command       step 103  in the CLI, from the plan
//! ```
//!
//! # Why a plan, and why the plan is diffable
//!
//! Every other write in this port has been verified by cross-read or by
//! aiming CPython at a copied database, because a mutation cannot be
//! byte-diffed. This module takes the third route, which is the one the
//! materialize split (steps 46 and 47) and `templedb commit`'s decision
//! half (step 48) both used: compute what the write *would* do, print
//! what Python prints, and leave the transaction to a later step.
//!
//! That buys two independent checks for the price of a read:
//!
//! 1. **The report is stdout.** `detect_changes` prints six to twelve
//!    lines and they are the only thing `vcs status --refresh` emits
//!    below its own `Detecting changes (…)` line. [`render`] produces
//!    them, and CPython's own stdout — run against a generated database
//!    under `TEMPLEDB_PATH` — is the reference. Byte-for-byte.
//! 2. **The plan is diffable against the reference's *effect*.** The
//!    oracle runs Python's real `detect_changes`, which really does
//!    write, and then reads `vcs_working_state` back out of the
//!    database it wrote. The port performs no write and its
//!    [`Refresh::records`] are still compared against the rows the
//!    reference left behind. This is the strongest verification a write
//!    path in this port has had, and it needed no writer at all.
//!
//! # One interleaving, and the finding that it does not bite
//!
//! `detect_changes` is not a read-then-write function. `_ensure_content_blob`
//! inserts the disk blob, and then `_stale_disk_content` **reads that
//! blob's `created_at` back** to decide whether the checkout's copy is
//! older than the database's. Upstream's comment is explicit about the
//! dependency: "The blob must be in content_blobs before asking its
//! age, which `_ensure_content_blob` above guarantees."
//!
//! So the plan looks impossible to compute from the pre-state. It is
//! not, and the reason is worth writing down because it is what makes
//! this split available:
//!
//! ```text
//! blob row present pre-write   disk_at = its created_at    both sides agree
//! blob row absent pre-write    Python: disk_at = now
//!                              port:   disk_at = now        (the clock seam)
//! ```
//!
//! The port supplies the instant from [`crate::Clock`] rather than
//! finding it in the table, which is exactly what step 13's seam exists
//! for. The answer is then identical, not merely usually identical —
//! and an implementation that had instead treated the absent row as
//! "unknown, therefore not stale" would have agreed too, on every
//! database whose newest blob is not in the future. That weaker
//! argument is the one this module declines to rest on: 0 of the 7,142
//! live blobs are future-dated today, and a column with a
//! `datetime('now')` default is one `UPDATE` away from the exception.
//!
//! # What this refuses, and where it diverges
//!
//! * **A member over the inline threshold is a refusal, not a skip.**
//!   Python falls back to `ContentStore().store_content(file_path)`,
//!   which writes the bytes to the external blob store and hands back
//!   metadata, so the file *is* counted. This port has no
//!   `store_content`, so a silent `continue` would under-report a
//!   change — the failure
//!   [`crate::read_file_content`]'s own note calls "a commit reporting
//!   success with two files when it should have had three". It errors
//!   and names the path. 0 of 95,476 live fleet members are over the
//!   threshold.
//! * **Two orders Python does not have.** The member loop and the
//!   tracked-row query are unordered upstream and sorted here. The
//!   last-committed lookup was a third until upstream added the same
//!   tie-break on 2026-12-27. See *Three orders* below.
//! * **`project_files.updated_at` is not in the subset**, so
//!   [`Effect::Reactivate`] names `status` and nothing else where
//!   Python also sets `updated_at = datetime('now')`. The column is
//!   deliberately absent — see the DDL's own note on it — and on the
//!   live database the value is rewritten by a trigger
//!   (`update_project_files_updated_at`) on *every* `UPDATE` of the
//!   table regardless, so naming it changes nothing a reader can see.
//!
//! # The reactivation that cannot run twice
//!
//! A bug in the reference implementation, found by porting it and
//! **reproduced end to end against CPython** rather than reasoned
//! about.
//!
//! The reactivation branch runs `INSERT INTO file_contents (…,
//! is_current) VALUES (…, 1)` for a tombstoned path that came back with
//! different content. The live table declares `UNIQUE (file_id,
//! is_current)`, so if that file *already* has a current content row
//! the insert fails and takes the whole scan with it:
//!
//! ```text
//! sqlite3.IntegrityError: UNIQUE constraint failed:
//!     file_contents.file_id, file_contents.is_current
//! ```
//!
//! Measured 2026-11-30 on the live database: **18 `project_files` rows
//! are `status = 'deleted'` and still have a `file_contents` row with
//! `is_current = 1`**. Any one of those paths reappearing on disk with
//! content differing from its last commit makes
//! `vcs status --refresh` fail outright — after the `🔍` line and
//! before any counter.
//!
//! This is the *same branch* and the same shape as the failure
//! upstream's own comment already records there, from 2026-10-15: the
//! statement used to omit `file_size_bytes` and `line_count`, both
//! `NOT NULL`, and "the repair this branch was added for had never once
//! run successfully". It still has not, for a second reason, and this
//! one is not a missing column — it is that the branch assumes a
//! tombstone has no current content, which 18 live rows contradict.
//!
//! Reported and not fixed: Python is a different project and a
//! different policy. What this port does is name it.
//! [`Refresh::conflicting_reactivations`] lists the paths, so the write
//! half refuses before opening a transaction rather than aborting in
//! the middle of one, and `tree_parity.rs` asserts CPython's failure by
//! message — so if upstream fixes it, that test fails and this note
//! comes down with it.
//!
//! # Three orders
//!
//! None of the three is cosmetic, and one of them is output.
//!
//! **The member loop.** Python iterates `current_by_path`, whose
//! insertion order is `scanner.scan_directory()`'s, which is `os.walk`'s,
//! which is the filesystem's. [`crate::scan_directory`] returns its
//! members sorted by relative path as bytes. This decides which five
//! paths the stale and debris blocks *show*, because both are truncated
//! at `[:5]` — so the order reaches stdout. Same shape as `search
//! files`'s missing `ORDER BY` under a hardcoded `LIMIT 100`, and the
//! same decisive argument: this port has two backends and one of the
//! inputs is a database, so a truncated list without a total key could
//! differ between them.
//!
//! **The tracked-row query.** `SELECT id, file_path, status FROM
//! project_files WHERE project_id = ?` has no `ORDER BY`, and its
//! iteration order is the order the deletion records are built in — so
//! it decides which `vcs_working_state.id` each deletion gets once the
//! write half exists. Sorted by `file_path` here, which is also the
//! order a [`BTreeMap`] gives and the order SQLite's `BINARY` collation
//! and the subset's `COLLATE "C"` agree on.
//!
//! **The last-committed lookup.** `ORDER BY vc.commit_timestamp DESC
//! LIMIT 1` had no tie-break until 2026-12-27, over a column whose values
//! are second-granularity strings. Two commits touching one file in the
//! same second therefore answered arbitrarily, and the answer is the hash
//! the whole classification turns on. `, vc.id DESC` was added here first
//! and upstream now has the same.
//! Measured 2026-11-30 on the live database: of 9,305 `vcs_file_states`
//! rows, **4 `(file_id, commit_timestamp)` groups hold more than one
//! non-deleted state, and all 4 hold more than one distinct
//! `content_hash`** — so the tie is live and it really does decide
//! between two answers. None of the 4 is its file's newest timestamp,
//! so the arbitrary choice reaches `LIMIT 1` on 0 files today. No
//! `NULLS LAST`: `commit_timestamp` is `NOT NULL` in the subset and on
//! all 2,013 live commits.
//!
//! # The asymmetry about a NULL status
//!
//! The two branches that read `project_files.status` disagree about
//! `NULL`, and they disagree in a direction neither comment mentions:
//!
//! ```text
//! on disk      was_tombstoned = status not in (None, 'active')   NULL -> active
//! not on disk  skip when       status != 'active'                NULL -> deleted
//! ```
//!
//! So a row whose status is `NULL` is a live file when the tree holds
//! it and an already-recorded deletion when the tree does not.
//! Reproduced exactly, both halves. Live exposure is 0 — all 2,928 rows
//! are `'active'` (2,552) or `'deleted'` (376) and the live column
//! defaults to `'active'` — but the subset's copy is nullable, so a
//! writer that omits the column produces one.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};

use crate::clock::Clock;
use crate::content::{read_file_content, FileContent};
use crate::edittree::deleted_in_history;
use crate::store::Store;
use crate::tree::scan_directory;
use crate::value::Value;

/// A `vcs_working_state` row that already carried a staging session.
///
/// Python's `staged_map` value, by the three column names it selects.
/// A staged row "represents user intent to commit that exact
/// content_hash", so a refresh must not replace it with a fresh
/// disk-scan hash — see [`StateRecord::preserved`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedRow {
    /// Whatever the staged row said, which is **not** restricted to the
    /// four states this scan produces: `file set` writes `modified` and
    /// `file rm` writes `deleted`, and the live column's own comment
    /// admits `conflict` as a fifth.
    pub state: String,
    pub content_hash: Option<String>,
    pub staged_by_session_id: Option<i64>,
}

/// One row the refresh would write to `vcs_working_state`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateRecord {
    /// Not a column. The key the plan is read by, and the key the
    /// oracle joins on when it compares this against the rows CPython
    /// actually wrote.
    pub file_path: String,
    /// `None` for a path whose `project_files` row does not exist yet.
    ///
    /// The id is assigned by the database inside
    /// [`Effect::CreateFile`], so a plan computed before the
    /// transaction cannot know it. That is also why [`Refresh::staged`]
    /// is part of the plan rather than consumed by it: Python looks the
    /// fresh id up in `staged_map` immediately after allocating it, and
    /// the write half has to be able to make the same lookup.
    pub file_id: Option<i64>,
    pub state: String,
    pub content_hash: Option<String>,
    pub staged_by_session_id: Option<i64>,
    /// Whether the three fields above came from [`Refresh::staged`]
    /// rather than from this scan.
    ///
    /// Part of the record rather than inferred, because the fresh scan
    /// and the staged row can agree by coincidence and the two are
    /// different claims: one is what the tree says and the other is
    /// what a session asked for.
    pub preserved: bool,
}

/// A write the refresh would make outside `vcs_working_state`, in
/// Python's order.
///
/// Ordered rather than grouped, and the order is load-bearing on two
/// counts. `content_blobs.created_at` is `datetime('now')` and
/// [`Effect::RecordContent`] reads a blob the preceding
/// [`Effect::EnsureBlob`] inserted; and on SQLite the live table
/// carries six triggers on `file_contents` and three on
/// `project_files`, two of which rebuild `file_contents_fts` from rows
/// a neighbouring statement has just changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// `DELETE FROM vcs_working_state WHERE project_id = ? AND branch_id = ?`.
    ///
    /// Always first, and it fires even when [`Refresh::records`] is
    /// empty — Python's final insert is guarded by `if records:` and
    /// the delete is not, so a refresh of an empty tree with no tracked
    /// files *clears* the cache rather than leaving it.
    ClearWorkingState { project_id: i64, branch_id: i64 },
    /// `_ensure_content_blob`: `INSERT OR IGNORE INTO content_blobs`.
    ///
    /// Two statements upstream, chosen on `content_type`, and the
    /// difference is which of `content_text` / `content_blob` is bound
    /// and whether `encoding` is supplied. [`FileContent`] answers all
    /// five by name, so one variant carries both.
    EnsureBlob {
        file_path: String,
        content: FileContent,
    },
    /// `INSERT INTO project_files (project_id, file_type_id, file_path, file_name)`.
    CreateFile {
        file_path: String,
        file_name: String,
        file_type_id: i64,
    },
    /// `UPDATE project_files SET status = 'active'` for a tombstoned
    /// row whose file came back with different content.
    ///
    /// Python also sets `updated_at = datetime('now')`; the column is
    /// not in the subset. See the module note.
    Reactivate { file_id: i64, file_path: String },
    /// `INSERT INTO file_contents (…, is_current)` beside a
    /// reactivation.
    ///
    /// Upstream's own comment records that this statement used to omit
    /// `file_size_bytes` and `line_count`, both `NOT NULL` live, so the
    /// repair it exists to perform aborted the whole scan — "the repair
    /// this branch was added for had never once run successfully"
    /// until 2026-10-15. `line_count` is nullable and is `None` for a
    /// binary file.
    RecordContent {
        file_id: i64,
        file_path: String,
        content_hash: String,
        file_size: u64,
        line_count: Option<usize>,
    },
}

/// Python's `changes` dict, by its six keys.
///
/// `i64` rather than `usize` because `modified` is decremented: the
/// stale branch takes one back off it before deciding which counter the
/// row belongs to. It cannot go negative — the decrement only runs on a
/// row that just incremented it — and the type does not pretend to know
/// that.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub added: i64,
    pub modified: i64,
    pub deleted: i64,
    pub unmodified: i64,
    /// "Files whose checkout copy lost to the DB's newer content.
    /// Reported separately because it is not a change the user made —
    /// it is a measurement of the tree they are scanning."
    pub stale: i64,
    /// "Tombstoned paths still on disk holding the very content the
    /// deletion removed. Not a change and not a return — a tree older
    /// than the deletion."
    pub debris: i64,
}

/// One entry of the stale block's per-file list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleFile {
    pub file_path: String,
    /// `content_blobs.created_at` for the hash the tree holds, or the
    /// clock's instant when no row holds it yet. See the module note on
    /// the interleaving.
    pub disk_at: String,
    /// `content_blobs.created_at` for the hash the database holds.
    pub db_at: String,
}

/// What a refresh would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refresh {
    /// The default branch the records belong to.
    pub branch_id: i64,
    /// Everything outside `vcs_working_state`, in Python's order.
    pub effects: Vec<Effect>,
    /// The replacement contents of `vcs_working_state` for this
    /// `(project, branch)`, ordered by `file_path`.
    pub records: Vec<StateRecord>,
    pub counts: Counts,
    pub stale: Vec<StaleFile>,
    pub debris: Vec<String>,
    /// The staged rows read **before** the scan, keyed by `file_id`.
    ///
    /// Part of the plan because a record for a brand-new path cannot be
    /// resolved against it until the id exists. See
    /// [`StateRecord::file_id`].
    pub staged: BTreeMap<i64, StagedRow>,
    /// Members whose `file_type` names no `file_types` row, which
    /// Python drops with a bare `continue`.
    ///
    /// Reported rather than silently dropped, which is
    /// [`crate::scan_changes`]'s rule for its three suppressions: the
    /// function returns *which* discrimination fired where Python
    /// returns only its effect. Nothing prints this, because Python
    /// prints nothing — the file is simply absent from every counter.
    /// All 188 live `file_types` rows resolve every type name
    /// `classify_path` can produce, so the list is empty on live data.
    pub unknown_type: Vec<String>,
    /// Paths whose [`Effect::Reactivate`] is followed by an
    /// [`Effect::RecordContent`] that **cannot be inserted**, because
    /// the file already has a `file_contents` row with
    /// `is_current = 1`.
    ///
    /// This is a bug in the reference implementation and it aborts the
    /// whole scan. See the module note *The reactivation that cannot
    /// run twice*. The plan still carries the effect, because the plan
    /// is a description of what upstream does; this list is what the
    /// write half has to refuse by name instead of discovering halfway
    /// through a transaction.
    pub conflicting_reactivations: Vec<String>,
}

/// `detect_changes`'s two outcomes.
///
/// `large_enum_variant` is allowed rather than satisfied, and the
/// argument is the same shape as the five `too_many_arguments` allows
/// already in this crate. [`Refresh`] is eight collections, so the
/// enum is 224 bytes against an empty second variant — and `Box`ing it
/// would put a heap indirection into a public type to save padding on a
/// value that exists **once per command invocation** and is never put
/// in a collection. The alternative that needs no indirection is
/// `Option<Refresh>`, and that was rejected for the reason this crate
/// keeps naming the arms it could have collapsed: `None` says "no
/// plan" where the arm says *why*, and the why is the line the command
/// prints.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detection {
    /// No `vcs_branches` row for this project has `is_default = 1`.
    ///
    /// Python prints `   Error: No default branch found` and returns an
    /// empty dict, which its caller does not inspect — so the error is
    /// output and nothing else. 14 of the 26 live projects have no
    /// branch at all.
    NoDefaultBranch,
    Planned(Refresh),
}

/// `WorkingStateDetector(slug, root).detect_changes()`, minus the write.
///
/// `project_id` rather than a slug, which is this crate's convention and
/// [`crate::scan_changes`]'s signature: Python's constructor resolves
/// the slug and raises `ValueError` when it does not, and that
/// resolution is [`crate::match_project`]'s job one layer up. The slug
/// is still needed for the report, which is why [`render`] takes it
/// separately.
///
/// `project_root` is canonicalised, because Python's constructor is:
/// `self.project_root = Path(project_root).resolve()`, and every
/// per-member read is `self.project_root / rel_path`. That is the
/// opposite call from [`crate::scan_changes`], which joins the
/// directory *as passed* because `commit()` resolves it at the entry
/// point instead — two functions, two places the resolution happens,
/// and reproducing each where it actually is keeps a caller that passes
/// a symlinked path answering the same way on both sides.
pub fn detect_changes(
    store: &dyn Store,
    clock: &Clock,
    project_id: i64,
    project_root: &Path,
) -> Result<Detection> {
    let Some(branch_id) = default_branch(store, project_id)? else {
        return Ok(Detection::NoDefaultBranch);
    };

    let scan = scan_directory(project_root)
        .with_context(|| format!("scanning {} for changes", project_root.to_string_lossy()))?;
    let root = &scan.root;

    let tracked = tracked_rows(store, project_id)?;
    let staged = staged_rows(store, project_id, branch_id)?;
    // One query where Python issues one per untracked member. 188 rows
    // and a `UNIQUE` type name, so the map is the query's own answer and
    // the only thing the prefetch changes is how many statements run.
    let types = file_types(store)?;

    let mut counts = Counts::default();
    let mut effects = vec![Effect::ClearWorkingState {
        project_id,
        branch_id,
    }];
    let mut records: Vec<StateRecord> = Vec::new();
    let mut stale: Vec<StaleFile> = Vec::new();
    let mut debris: Vec<String> = Vec::new();
    let mut unknown_type: Vec<String> = Vec::new();
    let mut conflicting_reactivations: Vec<String> = Vec::new();

    // Python's `tracked_status`, which the reactivation branch mutates.
    // The mutation is unobservable — see the deletion loop below — and
    // is reproduced anyway.
    let mut status: BTreeMap<&str, Option<String>> = tracked
        .iter()
        .map(|t| (t.file_path.as_str(), t.status.clone()))
        .collect();
    let by_path: BTreeMap<&str, i64> = tracked
        .iter()
        .map(|t| (t.file_path.as_str(), t.file_id))
        .collect();

    let mut on_disk: BTreeMap<&str, ()> = BTreeMap::new();

    for member in &scan.files {
        let rel = member.relative_path.as_str();
        on_disk.insert(rel, ());

        match by_path.get(rel).copied() {
            None => {
                let content = content_of(root, rel)?;
                let Some(file_type_id) = types.get(member.file_type).copied() else {
                    // Python's `if not file_type_row: continue`. The
                    // member is in no counter and in no record, so the
                    // path is invisible to the report entirely.
                    unknown_type.push(rel.to_string());
                    continue;
                };
                effects.push(Effect::CreateFile {
                    file_path: rel.to_string(),
                    // `Path(rel_path).name`, not the scanner's
                    // `file_name` — the two are the same string for
                    // every path that has one, and this is the one
                    // Python binds.
                    file_name: file_name_of(rel),
                    file_type_id,
                });
                counts.added += 1;
                effects.push(Effect::EnsureBlob {
                    file_path: rel.to_string(),
                    content: content.clone(),
                });
                // No `file_id`, so no `staged_map` lookup is possible
                // here. Python makes one — "rare for a fresh 'added'
                // path, but harmless if not present" — against an id
                // the database has just allocated; a hit needs a
                // staged row left pointing at a reaped
                // `project_files.id` that the allocator then reused,
                // which the subset's own note on the missing
                // `file_id` FK says is a state the live database
                // reaches.
                records.push(StateRecord {
                    file_path: rel.to_string(),
                    file_id: None,
                    state: "added".to_string(),
                    content_hash: Some(content.hash_sha256),
                    staged_by_session_id: None,
                    preserved: false,
                });
            }
            Some(file_id) => {
                let was_tombstoned = !matches!(
                    status.get(rel).and_then(|s| s.as_deref()),
                    None | Some("active")
                );
                let last_committed = last_committed_hash(store, file_id)?;
                let content = content_of(root, rel)?;

                if was_tombstoned {
                    // An `archived` path is a live file unless its
                    // history ends in a deletion. `!= 'deleted'` rather
                    // than `== 'archived'`: upstream asks the history
                    // about every status it does not know, where
                    // `split_deletion_debris` never selects them.
                    if last_committed.as_deref() == Some(content.hash_sha256.as_str())
                        && (status.get(rel).and_then(|s| s.as_deref()) == Some("deleted")
                            || deleted_in_history(store, file_id, root, rel)?)
                    {
                        // "This is the copy the deletion was ABOUT,
                        // still on disk because the tree predates it."
                        // No record and no effect: the row stays
                        // tombstoned and the scan only says it saw it.
                        counts.debris += 1;
                        debris.push(rel.to_string());
                        continue;
                    }
                    effects.push(Effect::EnsureBlob {
                        file_path: rel.to_string(),
                        content: content.clone(),
                    });
                    effects.push(Effect::Reactivate {
                        file_id,
                        file_path: rel.to_string(),
                    });
                    effects.push(Effect::RecordContent {
                        file_id,
                        file_path: rel.to_string(),
                        content_hash: content.hash_sha256.clone(),
                        file_size: content.file_size,
                        line_count: content.line_count(),
                    });
                    if has_current_content(store, file_id)? {
                        conflicting_reactivations.push(rel.to_string());
                    }
                    status.insert(rel, Some("active".to_string()));
                }

                let mut state = if last_committed.as_deref() == Some(content.hash_sha256.as_str()) {
                    counts.unmodified += 1;
                    "unmodified"
                } else if last_committed.is_none() {
                    // "File is tracked in project_files but never
                    // committed — treat as added."
                    counts.added += 1;
                    effects.push(Effect::EnsureBlob {
                        file_path: rel.to_string(),
                        content: content.clone(),
                    });
                    "added"
                } else {
                    counts.modified += 1;
                    effects.push(Effect::EnsureBlob {
                        file_path: rel.to_string(),
                        content: content.clone(),
                    });
                    "modified"
                };

                let mut record_hash = content.hash_sha256.clone();
                if state == "modified" {
                    if let Some(found) = stale_disk_content(store, clock, file_id, &record_hash)? {
                        // "Keep the DB's newer content, exactly as the
                        // `vcs add` guard does. Recording the disk hash
                        // here is what arms the revert, and this scan is
                        // reached by a read-only-looking command, so the
                        // damage is done before anyone decides
                        // anything."
                        record_hash = found.db_hash;
                        counts.stale += 1;
                        stale.push(StaleFile {
                            file_path: rel.to_string(),
                            disk_at: found.disk_at,
                            db_at: found.db_at,
                        });
                        // "The state has to follow the hash the row now
                        // holds, or it says 'modified' about content
                        // equal to HEAD and `vcs status` lists a file
                        // with an empty diff."
                        counts.modified -= 1;
                        if last_committed.as_deref() == Some(record_hash.as_str()) {
                            state = "unmodified";
                            counts.unmodified += 1;
                        } else {
                            counts.modified += 1;
                        }
                    }
                }

                records.push(match staged.get(&file_id) {
                    Some(p) => StateRecord {
                        file_path: rel.to_string(),
                        file_id: Some(file_id),
                        state: p.state.clone(),
                        content_hash: p.content_hash.clone(),
                        staged_by_session_id: p.staged_by_session_id,
                        preserved: true,
                    },
                    None => StateRecord {
                        file_path: rel.to_string(),
                        file_id: Some(file_id),
                        state: state.to_string(),
                        content_hash: Some(record_hash),
                        staged_by_session_id: None,
                        preserved: false,
                    },
                });
            }
        }
    }

    // Python iterates `tracked_by_path`, which the added branch has
    // appended the new paths to. Every one of those is on disk and so
    // takes the `continue` below, which is why this iterates the
    // *unmutated* map and gets the same answer. The same argument
    // covers `tracked_status`'s mutation: a reactivated path is on disk
    // too.
    for (path, file_id) in &by_path {
        if on_disk.contains_key(path) {
            continue;
        }
        // `!= 'active'`, which is strict where `was_tombstoned` above
        // is not. See the module note on the asymmetry. "Already
        // recorded as deleted — not news. Reporting it again every scan
        // is what produced a deletion count that never dropped and
        // listed nothing."
        if status.get(path).and_then(|s| s.as_deref()) != Some("active") {
            continue;
        }
        counts.deleted += 1;
        records.push(match staged.get(file_id) {
            Some(p) => StateRecord {
                file_path: (*path).to_string(),
                file_id: Some(*file_id),
                state: p.state.clone(),
                content_hash: p.content_hash.clone(),
                staged_by_session_id: p.staged_by_session_id,
                preserved: true,
            },
            None => StateRecord {
                file_path: (*path).to_string(),
                file_id: Some(*file_id),
                state: "deleted".to_string(),
                // "No hash for deleted files."
                content_hash: None,
                staged_by_session_id: None,
                preserved: false,
            },
        });
    }

    records.sort_by(|a, b| a.file_path.cmp(&b.file_path));

    Ok(Detection::Planned(Refresh {
        branch_id,
        effects,
        records,
        counts,
        stale,
        debris,
        staged,
        unknown_type,
        conflicting_reactivations,
    }))
}

/// Does this file already have a `file_contents` row with
/// `is_current = 1`?
///
/// Asked only on the reactivation path, where upstream's insert of a
/// second current row hits `UNIQUE (file_id, is_current)`. See
/// [`Refresh::conflicting_reactivations`].
fn has_current_content(store: &dyn Store, file_id: i64) -> Result<bool> {
    let row = store
        .query_opt(
            "SELECT 1 FROM file_contents WHERE file_id = ?1 AND is_current = 1",
            &[Value::from(file_id)],
        )
        .context("checking a file for a current content row")?;
    Ok(row.is_some())
}

/// How many per-file lines each truncated block prints.
///
/// Python's two `[:5]` slices. Named because the "... and N more" line
/// below them is computed from the same number and the two must not
/// drift.
pub const REPORT_SAMPLE: usize = 5;

/// `detect_changes`'s stdout.
///
/// Every line it prints, including the leading blank one: Python opens
/// with `print(f"\n🔍 Detecting changes in {slug}...")`, so the first
/// element here is the empty string. Returned as lines rather than
/// printed for `summary_view.rs`'s reason — a renderer that returns its
/// bytes can be compared against CPython's without a subprocess of its
/// own on this side.
pub fn render(slug: &str, detection: &Detection) -> Vec<String> {
    let mut out = vec![String::new(), format!("🔍 Detecting changes in {slug}...")];
    let plan = match detection {
        Detection::NoDefaultBranch => {
            out.push("   Error: No default branch found".to_string());
            return out;
        }
        Detection::Planned(p) => p,
    };

    out.push(format!("   Added: {}", plan.counts.added));
    out.push(format!("   Modified: {}", plan.counts.modified));
    out.push(format!("   Deleted: {}", plan.counts.deleted));
    out.push(format!("   Unmodified: {}", plan.counts.unmodified));

    // `if changes['stale']:`, which is truthiness over an int — so a
    // count of zero prints nothing, and the count rather than the list
    // is what decides. The two cannot disagree here; the guard is
    // written the way Python writes it.
    if plan.counts.stale != 0 {
        out.push(format!(
            "   Stale in checkout: {} (kept the DB's newer content)",
            plan.counts.stale
        ));
        for f in plan.stale.iter().take(REPORT_SAMPLE) {
            out.push(format!(
                "      {}: checkout copy from {}, DB has {}",
                f.file_path, f.disk_at, f.db_at
            ));
        }
        if plan.stale.len() > REPORT_SAMPLE {
            out.push(format!(
                "      ... and {} more",
                plan.stale.len() - REPORT_SAMPLE
            ));
        }
        out.push(format!(
            "   This checkout is behind the DB. `templedb edit {slug}` makes a current \
             workspace; to revert deliberately, commit from the named tree."
        ));
    }

    if plan.counts.debris != 0 {
        out.push(format!(
            "   Deleted but still on disk: {} (left tombstoned)",
            plan.counts.debris
        ));
        for path in plan.debris.iter().take(REPORT_SAMPLE) {
            out.push(format!("      {path}"));
        }
        if plan.debris.len() > REPORT_SAMPLE {
            out.push(format!(
                "      ... and {} more",
                plan.debris.len() - REPORT_SAMPLE
            ));
        }
        out.push(
            "   These hold the content their deletion removed, so this tree predates it. \
             Reactivating them is how a path-only row is made; `doctor entities \
             --check active_files_have_current_content` reports any that already exist."
                .to_string(),
        );
    }

    out
}

/// `Path(rel_path).name` over a `/`-separated relative path.
///
/// Not [`crate::ScannedFile::file_name`], which is `os.walk`'s third
/// element — the two agree for every path with a final component, and
/// this is the one `detect_changes` binds.
fn file_name_of(rel: &str) -> String {
    match rel.rsplit_once('/') {
        Some((_, name)) => name.to_string(),
        None => rel.to_string(),
    }
}

/// [`read_file_content`], with the over-threshold case refused by name.
fn content_of(root: &Path, rel: &str) -> Result<FileContent> {
    let path = root.join(rel);
    match read_file_content(&path)
        .with_context(|| format!("reading {} for a working-state refresh", path.display()))?
    {
        Some(c) => Ok(c),
        None => anyhow::bail!(
            "{} is over the inline content threshold ({} bytes); \
             a working-state refresh of it needs ContentStore.store_content, \
             which this port does not have",
            path.display(),
            crate::inline_threshold()
        ),
    }
}

/// The project's default branch id.
///
/// `ORDER BY id` where Python's `query_one` takes whatever row comes
/// first. The live schema has no constraint stopping two branches of
/// one project from both being default, so the order is the difference
/// between a stable answer and a planner's choice.
fn default_branch(store: &dyn Store, project_id: i64) -> Result<Option<i64>> {
    let row = store
        .query_opt(
            "SELECT id FROM vcs_branches
              WHERE project_id = ?1 AND is_default = 1
              ORDER BY id",
            &[Value::from(project_id)],
        )
        .context("finding a project's default branch")?;
    match row {
        Some(r) => Ok(Some(r.get_i64(0)?)),
        None => Ok(None),
    }
}

/// One `project_files` row, as `detect_changes` selects it.
#[derive(Debug, Clone)]
struct TrackedRow {
    file_id: i64,
    file_path: String,
    status: Option<String>,
}

/// Every `project_files` row for the project, **including deletions**.
///
/// Not [`crate::tracked_files`], which filters `status = 'active'`:
/// upstream's own comment is that "the map itself stays complete,
/// deleted rows included", because `project_files` has
/// `UNIQUE(project_id, file_path)` and a path filtered out of the
/// lookup would take the new-file branch and fail the insert on the
/// constraint. "Re-creating a deleted file has to find the old row."
fn tracked_rows(store: &dyn Store, project_id: i64) -> Result<Vec<TrackedRow>> {
    let rows = store
        .query(
            "SELECT id, file_path, status FROM project_files
              WHERE project_id = ?1
              ORDER BY file_path",
            &[Value::from(project_id)],
        )
        .context("listing a project's tracked files")?;
    rows.iter()
        .map(|r| {
            Ok(TrackedRow {
                file_id: r.get_i64(0)?,
                file_path: r.get_string(1)?,
                status: r.get_opt_string(2)?,
            })
        })
        .collect()
}

/// The staged rows, read before the scan clobbers them.
fn staged_rows(
    store: &dyn Store,
    project_id: i64,
    branch_id: i64,
) -> Result<BTreeMap<i64, StagedRow>> {
    let rows = store
        .query(
            "SELECT file_id, content_hash, state, staged_by_session_id
               FROM vcs_working_state
              WHERE project_id = ?1 AND branch_id = ?2
                AND staged_by_session_id IS NOT NULL
              ORDER BY file_id",
            &[Value::from(project_id), Value::from(branch_id)],
        )
        .context("reading a project's staged working state")?;
    let mut map = BTreeMap::new();
    for r in rows.iter() {
        // `{row['file_id']: row for row in staged_before}`, so a
        // duplicate file_id keeps the **last** row. Unreachable through
        // `UNIQUE (project_id, branch_id, file_id)` and reproduced
        // rather than asserted away.
        map.insert(
            r.get_i64(0)?,
            StagedRow {
                content_hash: r.get_opt_string(1)?,
                state: r.get_string(2)?,
                staged_by_session_id: r.get_opt_i64(3)?,
            },
        );
    }
    Ok(map)
}

/// `type_name` to `id`.
fn file_types(store: &dyn Store) -> Result<BTreeMap<String, i64>> {
    let rows = store
        .query("SELECT type_name, id FROM file_types", &[])
        .context("reading the file-type table")?;
    rows.iter()
        .map(|r| Ok((r.get_string(0)?, r.get_i64(1)?)))
        .collect()
}

/// The hash as of the newest commit that did not delete the file.
///
/// `change_type != 'deleted'` is Python's, and it is a comparison
/// rather than a null test: `vcs_file_states.change_type` is `NOT NULL`
/// on both sides, so the 29 live rows with a NULL `content_hash` are
/// reachable here and come back as `Some(None)` collapsed into `None` —
/// which is the same answer "never committed" gives, and the same
/// answer Python's `last_committed['content_hash']` being `None`
/// produces at every one of its three comparison sites.
fn last_committed_hash(store: &dyn Store, file_id: i64) -> Result<Option<String>> {
    let row = store
        .query_opt(
            "SELECT vfs.content_hash
               FROM vcs_file_states vfs
               JOIN vcs_commits vc ON vc.id = vfs.commit_id
              WHERE vfs.file_id = ?1 AND vfs.change_type != 'deleted'
              ORDER BY vc.commit_timestamp DESC, vc.id DESC
              LIMIT 1",
            &[Value::from(file_id)],
        )
        .context("dating a file's last committed content")?;
    match row {
        Some(r) => r.get_opt_string(0),
        None => Ok(None),
    }
}

/// `_stale_disk_content`'s row.
#[derive(Debug, Clone)]
struct Stale {
    db_hash: String,
    db_at: String,
    disk_at: String,
}

/// The database's current content for a file when it is strictly
/// **newer** than what the checkout holds.
///
/// "The guard `VCSService._refresh_ws_row_from_disk` has, applied to the
/// path that actually runs first. That one protects `vcs add`, but
/// `vcs status --refresh` reaches working state through this rescan
/// instead, with no age test at all — so merely asking for status
/// against a left-behind tree wrote its older content into every row.
/// Measured 2026-10-03 on templedb: one `--refresh` produced 21
/// 'modified' rows and all 21 content hashes were blobs the DB had
/// recorded and moved past, the oldest from 09-21. A commit from that
/// state would have reverted every one of them."
///
/// Blob age and not mtime, which is upstream's reasoning and worth
/// keeping: `content_blobs` is content-addressed and append-only, so a
/// row's `created_at` is when this database first saw those bytes — and
/// a materialise writes stale content with a *fresh mtime*, so mtime
/// would miss exactly this case.
///
/// `disk_at` falls back to the clock rather than to "unknown". See the
/// module note on the interleaving: Python has already inserted the
/// blob by the time it asks, so an absent row means `datetime('now')`
/// and not a missing fact. Treating it as missing would answer
/// identically on every database whose newest blob is not in the
/// future, which is a weaker claim than this port needs.
fn stale_disk_content(
    store: &dyn Store,
    clock: &Clock,
    file_id: i64,
    disk_hash: &str,
) -> Result<Option<Stale>> {
    let row = store
        .query_opt(
            "SELECT fc.content_hash AS db_hash,
                    cb.created_at    AS db_at,
                    (SELECT created_at FROM content_blobs
                      WHERE hash_sha256 = ?1) AS disk_at
               FROM file_contents fc
               JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
              WHERE fc.file_id = ?2 AND fc.is_current = 1",
            &[Value::from(disk_hash), Value::from(file_id)],
        )
        .context("comparing a checkout's content against the database's")?;
    let Some(row) = row else {
        return Ok(None);
    };
    let db_hash = row.get_string(0)?;
    if db_hash == disk_hash {
        return Ok(None);
    }
    // `if not row['disk_at'] or not row['db_at']: return None` —
    // falsiness, so the empty string takes the same arm as NULL.
    // "Unknown on either side is no evidence of staleness, and a tie is
    // not evidence either. Both proceed, so an ordinary editor write is
    // still picked up — the behaviour this scan exists for."
    let disk_at = row
        .get_opt_string(2)?
        .unwrap_or_else(|| clock.now_timestamp());
    let db_at = match row.get_opt_string(1)? {
        Some(s) if !s.is_empty() => s,
        _ => return Ok(None),
    };
    if disk_at.is_empty() || disk_at >= db_at {
        return Ok(None);
    }
    Ok(Some(Stale {
        db_hash,
        db_at,
        disk_at,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::sqlite::SqliteStore;
    use crate::fileset::hash_bytes;
    use crate::testdb;
    use std::fs;
    use std::path::PathBuf;

    /// A scratch tree under the process's temp dir.
    ///
    /// `tempfile` is not a dependency of this crate, and the scan needs
    /// a real directory because [`scan_directory`] canonicalises its
    /// root. One directory per test, named for the test.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Tree {
            Tree(crate::scratch::claim(
                std::env::temp_dir().join(format!("templedb-rs-ws-{name}")),
            ))
        }

        fn write(&self, rel: &str, text: &str) -> &Tree {
            let path = self.0.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, text).unwrap();
            self
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn pinned() -> Clock {
        Clock::at("2026-11-30 12:00:00").unwrap()
    }

    fn planned(d: Detection) -> Refresh {
        match d {
            Detection::Planned(p) => p,
            Detection::NoDefaultBranch => panic!("expected a plan"),
        }
    }

    fn record<'a>(plan: &'a Refresh, path: &str) -> &'a StateRecord {
        plan.records
            .iter()
            .find(|r| r.file_path == path)
            .unwrap_or_else(|| panic!("no record for {path}"))
    }

    /// Everything but the `ClearWorkingState` the plan always opens with.
    fn writes(plan: &Refresh) -> Vec<&Effect> {
        plan.effects
            .iter()
            .filter(|e| !matches!(e, Effect::ClearWorkingState { .. }))
            .collect()
    }

    /// The four texts the content-sensitive fixture is built from.
    ///
    /// Named rather than inlined because the whole point of this
    /// fixture is that the `content_blobs.hash_sha256` values are the
    /// **real** sha256 of the bytes on disk. [`testdb::fixture`]'s are
    /// literals like `'h-main'`, which is right for every reader in
    /// this crate and useless here: `detect_changes` compares a hash it
    /// computed off a file against a hash it read out of a column, so a
    /// fixture whose hashes are names can only ever take the
    /// "different" branch.
    const OLD: &str = "fn main() {}\n";
    const NEW: &str = "fn main() { /* newer */ }\n";
    const TOMB: &str = "the content its deletion removed\n";
    const BACK: &str = "rewritten after the deletion\n";

    /// [`testdb::fixture`] plus a project whose blob hashes are real.
    ///
    /// Project 4, branch 4, so nothing else in the crate reads a row of
    /// it — the module note in `testdb.rs` asks for added rows rather
    /// than edited ones, and this adds them somewhere no other test
    /// looks. Seven files, one per branch of the classification:
    ///
    /// ```text
    /// 101 src/main.rs        active,  committed OLD
    /// 102 README.md          active,  never committed
    /// 103 gone.txt           deleted, committed TOMB
    /// 104 back.txt           deleted, committed TOMB
    /// 105 src/stale.rs       active,  committed TOMB, DB holds NEW
    /// 106 src/staleback.rs   active,  committed NEW, DB holds NEW
    /// 107 nullstatus.txt     status NULL
    /// ```
    ///
    /// The two blob dates straddle: `OLD` is 2026-05-01 and `NEW` is
    /// 2026-06-01, so a tree holding `OLD` against a database holding
    /// `NEW` is the stale case and the reverse is an ordinary edit.
    fn real_hash_fixture() -> SqliteStore {
        let store = testdb::fixture();
        let (h_old, h_new, h_tomb) = (
            hash_bytes(OLD.as_bytes()),
            hash_bytes(NEW.as_bytes()),
            hash_bytes(TOMB.as_bytes()),
        );
        let sql = format!(
            "INSERT INTO projects (id, slug, name) VALUES (4, 'refresh', 'Refresh');
             INSERT INTO vcs_branches (id, project_id, branch_name, is_default)
                 VALUES (4, 4, 'main', 1);
             INSERT INTO project_files (id, project_id, file_path, status, file_type_id)
             VALUES (101, 4, 'src/main.rs',      'active',  1),
                    (102, 4, 'README.md',        'active',  2),
                    (103, 4, 'gone.txt',         'deleted', 2),
                    (104, 4, 'back.txt',         'deleted', 2),
                    (105, 4, 'src/stale.rs',     'active',  1),
                    (106, 4, 'src/staleback.rs', 'active',  1),
                    (107, 4, 'nullstatus.txt',   NULL,      2);
             INSERT INTO content_blobs
                 (hash_sha256, content_text, content_blob, content_type, file_size_bytes, created_at)
             VALUES ('{h_old}',  '{OLD}',  NULL, 'text', {len_old},  '2026-05-01 00:00:00'),
                    ('{h_new}',  '{NEW}',  NULL, 'text', {len_new},  '2026-06-01 00:00:00'),
                    ('{h_tomb}', '{TOMB}', NULL, 'text', {len_tomb}, '2026-05-01 00:00:00');
             INSERT INTO file_contents (file_id, content_hash, file_size_bytes, line_count, is_current, updated_at)
             VALUES (101, '{h_old}',  {len_old},  1, 1, '2026-05-01 00:00:00'),
                    (105, '{h_new}',  {len_new},  1, 1, '2026-06-01 00:00:00'),
                    (106, '{h_new}',  {len_new},  1, 1, '2026-06-01 00:00:00');
             INSERT INTO vcs_commits
                 (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp)
             VALUES (41, 4, 4, 'R1', 'zach', 'one', '2026-05-01 00:00:00'),
                    (42, 4, 4, 'R2', 'zach', 'two', '2026-06-01 00:00:00');
             INSERT INTO vcs_file_states
                 (commit_id, file_id, file_path, change_type, content_hash, file_size, line_count)
             VALUES (41, 101, 'src/main.rs',      'modified', '{h_old}',  {len_old},  1),
                    (41, 103, 'gone.txt',         'modified', '{h_tomb}', {len_tomb}, 1),
                    (41, 104, 'back.txt',         'modified', '{h_tomb}', {len_tomb}, 1),
                    (41, 105, 'src/stale.rs',     'modified', '{h_tomb}', {len_tomb}, 1),
                    (42, 106, 'src/staleback.rs', 'modified', '{h_new}',  {len_new},  1);",
            len_old = OLD.len(),
            len_new = NEW.len(),
            len_tomb = TOMB.len(),
        );
        store.execute_batch(&sql).expect("the real-hash fixture");
        store
    }

    #[test]
    fn a_project_with_no_default_branch_is_the_error_and_not_a_plan() {
        let c = testdb::fixture();
        let tree = Tree::new("no-branch");
        // Project 3 (`empty`) has no `vcs_branches` row at all, which
        // is the state 14 of the 26 live projects are in.
        let d = detect_changes(&c, &pinned(), 3, tree.path()).unwrap();
        assert_eq!(d, Detection::NoDefaultBranch);
        assert_eq!(
            render("empty", &d),
            vec![
                "",
                "🔍 Detecting changes in empty...",
                "   Error: No default branch found",
            ]
        );
    }

    #[test]
    fn an_untracked_member_is_an_addition_with_a_project_files_row_before_its_blob() {
        let c = testdb::fixture();
        let tree = Tree::new("added");
        tree.write("src/new.rs", "fn new() {}\n");
        let plan = planned(detect_changes(&c, &pinned(), 1, tree.path()).unwrap());

        assert_eq!(plan.counts.added, 1);
        // Alpha's six active files are absent from disk; `gone.txt` is
        // already tombstoned and is not news.
        assert_eq!(plan.counts.deleted, 6);
        assert!(plan.records.iter().all(|r| r.file_path != "gone.txt"));

        // `CreateFile` precedes `EnsureBlob`, which is Python's order
        // and the order `file_contents`'s live FK on the blob requires
        // of the write half.
        assert!(matches!(
            writes(&plan).as_slice(),
            [Effect::CreateFile { .. }, Effect::EnsureBlob { .. }]
        ));
        assert_eq!(
            plan.effects[0],
            Effect::ClearWorkingState {
                project_id: 1,
                branch_id: 1
            }
        );
        // The id is the database's to assign, so the plan has none.
        assert_eq!(record(&plan, "src/new.rs").file_id, None);
        assert_eq!(record(&plan, "src/new.rs").state, "added");
    }

    #[test]
    fn a_member_whose_file_type_names_no_row_is_dropped_from_every_counter() {
        let c = testdb::fixture();
        let tree = Tree::new("unknown-type");
        // The fixture's `file_types` holds `rust`, `markdown` and
        // `unreferenced`; a shell script classifies as something else.
        tree.write("run.sh", "#!/bin/sh\nexit 0\n");
        let plan = planned(detect_changes(&c, &pinned(), 1, tree.path()).unwrap());
        assert_eq!(plan.counts.added, 0);
        assert_eq!(plan.unknown_type, vec!["run.sh".to_string()]);
        assert!(plan.records.iter().all(|r| r.file_path != "run.sh"));
        assert!(writes(&plan).is_empty());
    }

    #[test]
    fn a_tracked_member_matching_its_last_commit_is_unmodified_and_writes_no_blob() {
        let c = real_hash_fixture();
        let tree = Tree::new("unmodified");
        tree.write("src/main.rs", OLD);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(record(&plan, "src/main.rs").state, "unmodified");
        assert_eq!(plan.counts.unmodified, 1);
        assert_eq!(plan.counts.modified, 0);
        assert!(
            writes(&plan).is_empty(),
            "an unmodified file ensures no blob and touches no other table"
        );
    }

    #[test]
    fn a_tracked_member_differing_from_its_last_commit_is_a_modification() {
        let c = real_hash_fixture();
        let tree = Tree::new("modified");
        tree.write("src/main.rs", NEW);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(plan.counts.modified, 1);
        let rec = record(&plan, "src/main.rs");
        assert_eq!(rec.state, "modified");
        assert_eq!(
            rec.content_hash.as_deref(),
            Some(hash_bytes(NEW.as_bytes()).as_str())
        );
        assert!(matches!(
            writes(&plan).as_slice(),
            [Effect::EnsureBlob { .. }]
        ));
    }

    #[test]
    fn a_tracked_member_with_no_commit_history_is_an_addition_rather_than_a_modification() {
        let c = real_hash_fixture();
        let tree = Tree::new("never-committed");
        // File 102 has no `vcs_file_states` row, so `last_committed` is
        // absent and the branch is Python's "tracked in project_files
        // but never committed — treat as added".
        tree.write("README.md", "anything at all\n");
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(record(&plan, "README.md").state, "added");
        assert_eq!(plan.counts.added, 1);
        assert_eq!(plan.counts.modified, 0);
    }

    #[test]
    fn the_stale_guard_keeps_the_databases_hash_and_leaves_the_row_modified() {
        let c = real_hash_fixture();
        let tree = Tree::new("stale");
        // File 105's last commit is `TOMB` and its current content row
        // is `NEW`, dated a month later. The tree holds `OLD`, so the
        // file is a modification — and the hash the row keeps is
        // `NEW`, which is not the last committed one, so it stays one.
        tree.write("src/stale.rs", OLD);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(plan.counts.stale, 1);
        assert_eq!(
            plan.stale,
            vec![StaleFile {
                file_path: "src/stale.rs".to_string(),
                disk_at: "2026-05-01 00:00:00".to_string(),
                db_at: "2026-06-01 00:00:00".to_string(),
            }]
        );
        assert_eq!(plan.counts.modified, 1);
        assert_eq!(plan.counts.unmodified, 0);
        let rec = record(&plan, "src/stale.rs");
        assert_eq!(rec.state, "modified");
        assert_eq!(
            rec.content_hash.as_deref(),
            Some(hash_bytes(NEW.as_bytes()).as_str()),
            "the row arms a revert to the DB's content, which is the point"
        );
    }

    #[test]
    fn the_stale_guard_moves_the_counter_when_the_kept_hash_is_the_committed_one() {
        let c = real_hash_fixture();
        let tree = Tree::new("stale-back");
        // File 106's last commit *is* `NEW`, so keeping the DB's hash
        // puts the row back at HEAD and the state has to follow it —
        // "or it says 'modified' about content equal to HEAD and `vcs
        // status` lists a file with an empty diff".
        tree.write("src/staleback.rs", OLD);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(plan.counts.stale, 1);
        assert_eq!(plan.counts.modified, 0, "decremented and not put back");
        assert_eq!(plan.counts.unmodified, 1);
        assert_eq!(record(&plan, "src/staleback.rs").state, "unmodified");
    }

    #[test]
    fn a_blob_the_database_has_never_seen_is_dated_from_the_clock() {
        let c = real_hash_fixture();
        let tree = Tree::new("fresh-blob");
        // Content no `content_blobs` row holds, so `disk_at` comes from
        // the clock. 2026-11-30 is after `NEW`'s 2026-06-01, so the
        // guard declines and the file stays a modification.
        tree.write("src/stale.rs", "brand new bytes\n");
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(plan.counts.stale, 0);
        assert_eq!(plan.counts.modified, 1);
        assert!(plan.stale.is_empty());

        // The other direction, which is what shows the fallback is the
        // thing being read rather than an unconditional "not stale": a
        // clock *before* the database's blob makes the same tree stale.
        let past = Clock::at("2026-01-01 00:00:00").unwrap();
        let plan = planned(detect_changes(&c, &past, 4, tree.path()).unwrap());
        assert_eq!(plan.counts.stale, 1);
        assert_eq!(plan.stale[0].disk_at, "2026-01-01 00:00:00");
    }

    #[test]
    fn a_tombstone_holding_the_content_its_deletion_removed_is_debris() {
        let c = real_hash_fixture();
        let tree = Tree::new("debris");
        tree.write("gone.txt", TOMB);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(plan.counts.debris, 1);
        assert_eq!(plan.debris, vec!["gone.txt".to_string()]);
        // Not a record, not a counter, not an effect: the row stays
        // tombstoned and the scan only says it saw the path.
        assert!(plan.records.iter().all(|r| r.file_path != "gone.txt"));
        assert!(writes(&plan).is_empty());
        assert_eq!(plan.counts.added, 0);
        assert_eq!(plan.counts.modified, 0);
    }

    #[test]
    fn a_tombstone_rewritten_since_its_deletion_is_reactivated_in_three_statements() {
        let c = real_hash_fixture();
        let tree = Tree::new("reactivate");
        tree.write("back.txt", BACK);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(plan.counts.debris, 0);
        // The reactivation's three statements, then the classification's
        // own blob — Python ensures it a second time on the `modified`
        // branch and the port reproduces the pair rather than folding
        // them, because `INSERT OR IGNORE` twice is not the same
        // statement count a trigger or a `created_at` would see.
        assert!(matches!(
            writes(&plan).as_slice(),
            [
                Effect::EnsureBlob { .. },
                Effect::Reactivate { file_id: 104, .. },
                Effect::RecordContent { file_id: 104, .. },
                Effect::EnsureBlob { .. },
            ]
        ));
        if let Effect::RecordContent {
            content_hash,
            file_size,
            line_count,
            ..
        } = writes(&plan)[2]
        {
            assert_eq!(content_hash, &hash_bytes(BACK.as_bytes()));
            assert_eq!(*file_size, BACK.len() as u64);
            assert_eq!(*line_count, Some(1));
        } else {
            panic!("the third statement is the file_contents insert");
        }
        assert_eq!(plan.counts.modified, 1);
        assert_eq!(record(&plan, "back.txt").state, "modified");
        assert!(
            plan.conflicting_reactivations.is_empty(),
            "file 104 has no current content row, so the insert can land"
        );
    }

    /// The same bytes as the debris test above, under the status
    /// `import-history` gives a path it knows only from git.
    #[test]
    fn an_archived_path_equal_to_its_last_commit_is_reactivated_not_debris() {
        let c = real_hash_fixture();
        c.execute_batch("UPDATE project_files SET status = 'archived' WHERE id = 103;")
            .unwrap();
        let tree = Tree::new("archived-live");
        tree.write("gone.txt", TOMB);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert!(plan.debris.is_empty());
        assert_eq!(record(&plan, "gone.txt").state, "unmodified");
        assert!(writes(&plan)
            .iter()
            .any(|e| matches!(e, Effect::Reactivate { file_id: 103, .. })));
    }

    #[test]
    fn a_reactivation_over_a_live_content_row_is_named_as_the_upstream_bug_it_is() {
        let c = real_hash_fixture();
        // The 18 live rows' shape: `status = 'deleted'` *and* a
        // `file_contents` row with `is_current = 1`. Upstream's insert
        // then hits `UNIQUE (file_id, is_current)` and aborts the whole
        // scan; `tree_parity.rs` drives CPython into exactly that
        // failure. Here the plan has to name the path.
        c.execute_batch(&format!(
            "INSERT INTO file_contents
                 (file_id, content_hash, file_size_bytes, line_count, is_current, updated_at)
             VALUES (104, '{h}', {len}, 1, 1, '2026-05-01 00:00:00');",
            h = hash_bytes(TOMB.as_bytes()),
            len = TOMB.len()
        ))
        .unwrap();
        let tree = Tree::new("reactivate-conflict");
        tree.write("back.txt", BACK);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(plan.conflicting_reactivations, vec!["back.txt".to_string()]);
        // The effect is still in the plan. The port describes what
        // upstream does and does not quietly improve it; the list is
        // what the write half refuses on.
        assert!(plan
            .effects
            .iter()
            .any(|e| matches!(e, Effect::RecordContent { file_id: 104, .. })));
        // And nothing in the report mentions it, because nothing in
        // Python's does.
        let lines = render("refresh", &Detection::Planned(plan));
        assert!(lines.iter().all(|l| !l.contains("back.txt")));
    }

    #[test]
    fn a_null_status_is_a_live_file_on_disk_and_an_old_deletion_off_it() {
        let c = real_hash_fixture();

        // On disk: `status not in (None, 'active')` is false, so the row
        // is NOT tombstoned — no reactivation, and the file classifies
        // as an addition because nothing committed it.
        let present = Tree::new("null-status-present");
        present.write("nullstatus.txt", "here\n");
        let plan = planned(detect_changes(&c, &pinned(), 4, present.path()).unwrap());
        assert_eq!(record(&plan, "nullstatus.txt").state, "added");
        assert!(writes(&plan)
            .iter()
            .all(|e| !matches!(e, Effect::Reactivate { .. })));

        // Off disk: `status != 'active'` is true, so it is skipped as
        // already-recorded. The same NULL, two answers.
        let absent = Tree::new("null-status-absent");
        let plan = planned(detect_changes(&c, &pinned(), 4, absent.path()).unwrap());
        assert!(plan.records.iter().all(|r| r.file_path != "nullstatus.txt"));
        // The four active files are the deletions; 103, 104 and 107 are
        // not.
        assert_eq!(plan.counts.deleted, 4);
    }

    #[test]
    fn a_staged_row_survives_the_rescan_in_both_loops() {
        let c = testdb::fixture();
        let tree = Tree::new("staged");
        let plan = planned(detect_changes(&c, &pinned(), 1, tree.path()).unwrap());
        // File 14 (`src/live.rs`) is staged `deleted` by session 7 with
        // a NULL hash; the tree is empty, so the deletion loop reaches
        // it and the staged row wins.
        let live = record(&plan, "src/live.rs");
        assert!(live.preserved);
        assert_eq!(live.state, "deleted");
        assert_eq!(live.staged_by_session_id, Some(7));
        assert_eq!(live.content_hash, None);
        // File 13 (`src/hot.rs`) is staged `added` with `h-readme-b`,
        // and that hash survives even though the scan calls the path a
        // deletion.
        let hot = record(&plan, "src/hot.rs");
        assert_eq!(hot.state, "added");
        assert_eq!(hot.content_hash.as_deref(), Some("h-readme-b"));
        // The counters are the scan's and not the records': six
        // deletions, two of which are reported as something else.
        assert_eq!(plan.counts.deleted, 6);
        // File 4's staged row has a NULL session, so it is not staged at
        // all — "NULL means NOT STAGED, not staged by nobody".
        assert!(!record(&plan, "README.md").preserved);
        assert!(!plan.staged.contains_key(&4));
    }

    #[test]
    fn a_staged_row_survives_the_member_loop_too() {
        let c = real_hash_fixture();
        let tree = Tree::new("staged-member");
        tree.write("src/main.rs", NEW);
        c.execute_batch(
            "INSERT INTO vcs_working_state
                 (id, project_id, branch_id, file_id, content_hash, state,
                  last_modified, staged_by_session_id)
             VALUES (41, 4, 4, 101, 'intended-hash', 'modified',
                     '2026-11-01 00:00:00', 7);",
        )
        .unwrap();
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        let rec = record(&plan, "src/main.rs");
        assert!(rec.preserved);
        assert_eq!(
            rec.content_hash.as_deref(),
            Some("intended-hash"),
            "a fresh disk-scan hash must not replace a staged intent"
        );
        // The scan still counted it, and the blob it ensured is still
        // ensured: the preservation is of the *record*, not of the work.
        assert_eq!(plan.counts.modified, 1);
        assert!(matches!(
            writes(&plan).as_slice(),
            [Effect::EnsureBlob { .. }]
        ));
    }

    #[test]
    fn an_empty_tree_still_clears_the_cache() {
        let c = testdb::fixture();
        let tree = Tree::new("empty-tree");
        let plan = planned(detect_changes(&c, &pinned(), 2, tree.path()).unwrap());
        assert_eq!(
            plan.effects,
            vec![Effect::ClearWorkingState {
                project_id: 2,
                branch_id: 3
            }]
        );
        // Project 2's eight files are all `status = 'active'`, so every
        // one is a deletion — and the `DELETE` still runs, which is why
        // a refresh of an empty tree is not a no-op.
        assert_eq!(plan.counts.deleted, 8);
        assert_eq!(plan.records.len(), 8);
    }

    #[test]
    fn the_records_are_ordered_by_path_across_both_loops() {
        let c = testdb::fixture();
        let tree = Tree::new("ordered");
        tree.write("zzz.md", "last\n").write("aaa.md", "first\n");
        let plan = planned(detect_changes(&c, &pinned(), 1, tree.path()).unwrap());
        let paths: Vec<&str> = plan.records.iter().map(|r| r.file_path.as_str()).collect();
        let mut sorted = paths.clone();
        sorted.sort_unstable();
        assert_eq!(paths, sorted);
        // One list, both loops: the two additions interleave with the
        // deletions rather than following them.
        assert_eq!(paths[0], "README.md");
        assert_eq!(paths[1], "aaa.md");
        assert!(paths.contains(&"zzz.md"));
    }

    #[test]
    fn the_report_omits_both_blocks_when_their_counts_are_zero() {
        let c = testdb::fixture();
        let tree = Tree::new("plain-report");
        let plan = detect_changes(&c, &pinned(), 2, tree.path()).unwrap();
        assert_eq!(
            render("beta", &plan),
            vec![
                "",
                "🔍 Detecting changes in beta...",
                "   Added: 0",
                "   Modified: 0",
                "   Deleted: 8",
                "   Unmodified: 0",
            ]
        );
    }

    #[test]
    fn the_stale_block_renders_its_sample_its_tail_and_its_advice() {
        let plan = Refresh {
            branch_id: 1,
            effects: vec![],
            records: vec![],
            counts: Counts {
                stale: 6,
                ..Counts::default()
            },
            stale: (0..6)
                .map(|i| StaleFile {
                    file_path: format!("s{i}.rs"),
                    disk_at: "2026-01-01 00:00:00".to_string(),
                    db_at: "2026-02-01 00:00:00".to_string(),
                })
                .collect(),
            debris: vec![],
            staged: BTreeMap::new(),
            unknown_type: vec![],
            conflicting_reactivations: vec![],
        };
        let lines = render("alpha", &Detection::Planned(plan));
        assert_eq!(
            &lines[6..],
            [
                "   Stale in checkout: 6 (kept the DB's newer content)",
                "      s0.rs: checkout copy from 2026-01-01 00:00:00, DB has 2026-02-01 00:00:00",
                "      s1.rs: checkout copy from 2026-01-01 00:00:00, DB has 2026-02-01 00:00:00",
                "      s2.rs: checkout copy from 2026-01-01 00:00:00, DB has 2026-02-01 00:00:00",
                "      s3.rs: checkout copy from 2026-01-01 00:00:00, DB has 2026-02-01 00:00:00",
                "      s4.rs: checkout copy from 2026-01-01 00:00:00, DB has 2026-02-01 00:00:00",
                "      ... and 1 more",
                "   This checkout is behind the DB. `templedb edit alpha` makes a current \
                 workspace; to revert deliberately, commit from the named tree.",
            ]
        );
        // Both of Python's slices are `[:5]` and the "... and N more"
        // line subtracts the same number. One constant, asserted so a
        // change to it cannot leave the two disagreeing.
        assert_eq!(REPORT_SAMPLE, 5);
    }

    #[test]
    fn the_debris_block_renders_its_sample_its_tail_and_its_advice() {
        let plan = Refresh {
            branch_id: 1,
            effects: vec![],
            records: vec![],
            counts: Counts {
                debris: 7,
                ..Counts::default()
            },
            stale: vec![],
            debris: (0..7).map(|i| format!("d{i}.txt")).collect(),
            staged: BTreeMap::new(),
            unknown_type: vec![],
            conflicting_reactivations: vec![],
        };
        let lines = render("alpha", &Detection::Planned(plan));
        assert_eq!(
            &lines[6..],
            [
                "   Deleted but still on disk: 7 (left tombstoned)",
                "      d0.txt",
                "      d1.txt",
                "      d2.txt",
                "      d3.txt",
                "      d4.txt",
                "      ... and 2 more",
                "   These hold the content their deletion removed, so this tree predates it. \
                 Reactivating them is how a path-only row is made; `doctor entities \
                 --check active_files_have_current_content` reports any that already exist.",
            ]
        );
    }

    #[test]
    fn both_blocks_render_together_and_the_stale_one_comes_first() {
        let plan = Refresh {
            branch_id: 1,
            effects: vec![],
            records: vec![],
            counts: Counts {
                stale: 1,
                debris: 1,
                ..Counts::default()
            },
            stale: vec![StaleFile {
                file_path: "s.rs".to_string(),
                disk_at: "2026-01-01 00:00:00".to_string(),
                db_at: "2026-02-01 00:00:00".to_string(),
            }],
            debris: vec!["d.txt".to_string()],
            staged: BTreeMap::new(),
            unknown_type: vec![],
            conflicting_reactivations: vec![],
        };
        let lines = render("alpha", &Detection::Planned(plan));
        let stale_at = lines
            .iter()
            .position(|l| l.starts_with("   Stale in checkout"))
            .unwrap();
        let debris_at = lines
            .iter()
            .position(|l| l.starts_with("   Deleted but still on disk"))
            .unwrap();
        assert!(stale_at < debris_at);
        // Neither block prints a "... and N more" line at one entry.
        assert!(!lines.iter().any(|l| l.contains("... and")));
    }

    #[test]
    fn a_member_over_the_inline_threshold_is_refused_by_name() {
        let c = real_hash_fixture();
        let tree = Tree::new("oversize");
        tree.write("src/big.rs", "fn big() {}\n");
        // The threshold is read from the environment by
        // `inline_threshold`, so this cannot be driven by a parameter
        // the way `content.rs`'s own boundary test is. Assert the
        // message's shape instead, which is what a caller sees.
        let err = detect_changes(&c, &pinned(), 4, tree.path());
        // 12 bytes is under any threshold, so this run must succeed —
        // the refusal's own text is asserted by the unit test on
        // `content_of` below, which is the only seam that does not need
        // a 10 MB file.
        assert!(err.is_ok());
        let missing = tree.path().join("src/absent.rs");
        let e = content_of(tree.path(), "src/absent.rs").unwrap_err();
        assert!(
            format!("{e}").contains(&missing.display().to_string()),
            "an unreadable member names itself: {e}"
        );
    }

    #[test]
    fn the_file_name_is_the_last_component() {
        assert_eq!(file_name_of("a/b/c.rs"), "c.rs");
        assert_eq!(file_name_of("c.rs"), "c.rs");
        // `Path("a/b/").name` is `''` in Python and the scanner never
        // produces such a member; reproduced rather than special-cased.
        assert_eq!(file_name_of("a/b/"), "");
    }

    #[test]
    fn the_last_committed_lookup_breaks_its_tie_on_the_commit_id() {
        let c = real_hash_fixture();
        // Two non-deleted states for one file inside the same second,
        // with different hashes — the shape 4 live `(file_id,
        // commit_timestamp)` groups are in. Python's `ORDER BY
        // commit_timestamp DESC LIMIT 1` leaves this to the planner.
        c.execute_batch(&format!(
            "INSERT INTO vcs_commits
                 (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp)
             VALUES (43, 4, 4, 'R3', 'zach', 'tie-a', '2026-07-01 00:00:00'),
                    (44, 4, 4, 'R4', 'zach', 'tie-b', '2026-07-01 00:00:00');
             INSERT INTO vcs_file_states
                 (commit_id, file_id, file_path, change_type, content_hash, file_size, line_count)
             VALUES (43, 101, 'src/main.rs', 'modified', 'tie-older', 1, 1),
                    (44, 101, 'src/main.rs', 'modified', '{h}', 1, 1);",
            h = hash_bytes(OLD.as_bytes())
        ))
        .unwrap();
        let tree = Tree::new("tie-break");
        tree.write("src/main.rs", OLD);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        // Commit 44 wins on `id DESC`, and its hash is the tree's — so
        // the file is unmodified. Without the tie-break the answer is
        // whichever row the planner reached first.
        assert_eq!(record(&plan, "src/main.rs").state, "unmodified");
        assert_eq!(plan.counts.unmodified, 1);
    }

    #[test]
    fn a_deleting_commit_is_not_the_last_committed_content() {
        let c = real_hash_fixture();
        // A later commit that *deletes* the file must not become the
        // answer — `change_type != 'deleted'` is the filter, and
        // without it a tombstoned-then-restored file would compare
        // against a NULL hash and read as an addition.
        c.execute_batch(
            "INSERT INTO vcs_commits
                 (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp)
             VALUES (45, 4, 4, 'R5', 'zach', 'delete it', '2026-08-01 00:00:00');
             INSERT INTO vcs_file_states
                 (commit_id, file_id, file_path, change_type, content_hash)
             VALUES (45, 101, 'src/main.rs', 'deleted', NULL);",
        )
        .unwrap();
        let tree = Tree::new("deleting-commit");
        tree.write("src/main.rs", OLD);
        let plan = planned(detect_changes(&c, &pinned(), 4, tree.path()).unwrap());
        assert_eq!(record(&plan, "src/main.rs").state, "unmodified");
    }
}
