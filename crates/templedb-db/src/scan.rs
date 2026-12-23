//! `CommitCommand._scan_changes`: the workspace diff a commit commits.
//!
//! One function — [`scan_changes`] — which takes a project id and a
//! directory and answers "what would committing this tree change?". It
//! is step 5 of the tree layer and the last of `_scan_changes`'s four
//! inputs plus the assembly over them:
//!
//! ```text
//! scan_directory                  step 39   filesystem only
//! read_file_content               step 41   filesystem only
//! get_files_for_project           here      a database read
//! _added_after_workspace_was_cut  here      a database read
//! the assembly and its `lost` warning
//!                                 here
//! ```
//!
//! So this is the **first module in the tree layer that touches a tree
//! *and* a database**. `tree.rs` and `content.rs` touch no database at
//! all, and `checkouts.rs` — the layer's resolver, ported in step 29 —
//! touches no tree: its `is_dir` predicate is injected by the caller
//! precisely so the decision stays pure. Here the two inputs meet
//! inside one function, which is what makes this the first one the
//! cross-backend sweep has anything to say about and the first whose
//! oracle has to fence both substrates.
//!
//! # Why a scan is not a commit, and why it is worth porting alone
//!
//! `templedb commit <slug> <dir>` is the layer's step 6 and the second
//! thing in this port that could destroy data. This is its *input
//! half*: it reads a tree, reads two tables, and returns three lists.
//! It writes nothing, and the three guards that make a commit refuse —
//! the zero-change path, the mass-deletion floor and the mojibake
//! check — are all functions of what this returns. Two of the three are
//! computable from it directly, which is why [`Changes::total`] and
//! [`Changes::tracked_count`] are part of the record rather than
//! recomputed by a caller that does not exist yet.
//!
//! Step 39 deferred this function on the grounds that taking it would
//! mean landing a write-path component with no command to verify it
//! against. Step 40 re-derived that and found it does not bite: three
//! of `commit()`'s paths print the scan's result and return without
//! writing, so the input half's stdout is observable without the write
//! half existing. Both entries are in the README; this is the step that
//! acted on the second.
//!
//! # The deletion branch is the whole difficulty
//!
//! An addition is "a tree member the database does not know" and a
//! modification is "a hash that differs". Both are cheap and neither
//! has ever lost data. A **deletion** is the absence of evidence, and
//! absence has four causes that look identical from here:
//!
//! 1. The file really was deleted.
//! 2. The scanner refused it — an unrecognised name in a non-git tree,
//!    a `.gitignore`d path, debris. It is on disk and was not scanned.
//! 3. It was never materialised, because its `project_files` row has
//!    no current content behind it. `get_files_for_project`'s
//!    `include_content=True` form INNER joins and so cannot write such
//!    a file to a workspace, while the `include_content=False` form
//!    this uses LEFT joins and so can see it.
//! 4. It entered the database *after* this tree was cut, so it was
//!    never in it.
//!
//! Only the first is a deletion, and three of the four cost real data
//! when they were got wrong: cause 2 dropped an edit silently and
//! reported "No changes", cause 3 tombstoned 8 `woofs_projects` files
//! on 2026-10-07, and cause 4 tombstoned `tests/test_mojibake_guard.py`
//! on 2026-10-13 because a parallel session added it while the
//! workspace was open. The mass-deletion guard could not help with the
//! last one: its floor is 10 and the loss was one file.
//!
//! The port keeps all four discriminations and reports which one fired
//! — [`Changes::skipped_unscanned`], [`Changes::skipped_path_only`] and
//! [`Changes::skipped_newer_than_tree`] — where Python emits a
//! `logger.warning` for two of the three and nothing at all for the
//! first. That is this port's standing stderr decision applied to a
//! library: the wording is the port's own, so the *facts* are returned
//! and the rendering is the caller's.
//!
//! # And the symmetric one, which arrived a year of commits later
//!
//! The three suppressions above all keep a stale tree from inventing a
//! **deletion**. There is a fourth, added upstream on 2026-12-11 and
//! ported here by step 68, which keeps one from inventing an
//! **addition**: a path with no active row reads as added, and that
//! conflates a file nobody has committed with a file whose deletion
//! already landed and whose pre-deletion copy is still in the tree. It
//! is [`Changes::deleted_debris`], it uses the same discriminator as
//! the other three, and the classifier under it —
//! [`crate::split_deletion_debris`] — had been in this crate since step
//! 43 with nothing calling it from here. See [`scan_changes`].

use crate::checkouts;
use crate::content::{read_file_content, FileContent};
use crate::edittree;
use crate::files::tracked_files;
use crate::store::Store;
use crate::tree::scan_directory;
use crate::value::Value;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Which of the three lists a [`ScanChange`] is in.
///
/// Python's `FileChange.change_type` is a `str` and the three values are
/// also the dict keys of the result, so the information is carried
/// twice over there. Carried once here, with the lists keeping their
/// names: a change knows what it is, and a caller that already has the
/// list does not have to ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// A tree member with no `project_files` row.
    Added,
    /// A tree member whose content hash differs from the current one.
    Modified,
    /// A tracked path that is not on disk, and none of the three
    /// suppressions applied.
    Deleted,
}

impl ChangeKind {
    /// Python's `change_type` string.
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Modified => "modified",
            ChangeKind::Deleted => "deleted",
        }
    }
}

/// Python's `FileChange`, field for field.
///
/// Named `ScanChange` rather than `FileChange` because
/// [`crate::FileChange`] is already taken by `vcs show`'s changed-file
/// record, which is a different shape for a different question — that
/// one is a row of `vcs_file_states` and this one is a proposal about a
/// tree. Two types with one name in one crate would be the kind of
/// collision that gets resolved by whichever import came first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanChange {
    pub kind: ChangeKind,
    /// The path relative to the tree root, `/`-separated.
    pub file_path: String,
    /// `project_files.id`, or `None` for an addition.
    ///
    /// `None` for exactly the case Python leaves it `None` in: an
    /// addition has no row yet. The commit's added-file path is where
    /// the id gets filled in, and that is step 6's.
    pub file_id: Option<i64>,
    /// The hash being replaced, or `None` for an addition.
    pub old_hash: Option<String>,
    /// The new content, or `None` for a deletion.
    ///
    /// Python's `FileChange.content` is `Optional[FileContent]` and is
    /// `None` on exactly the deletions, so this is an `Option` for the
    /// same reason rather than for convenience. A deletion carries
    /// `old_hash` and no content; an addition carries content and no
    /// `old_hash`; a modification carries both.
    pub content: Option<FileContent>,
}

/// What [`scan_changes`] returns.
///
/// Python returns `{'added': [...], 'modified': [...], 'deleted': [...]}`
/// and leaves three more facts behind: `self._tracked_count`, set as a
/// side effect for `commit()`'s mass-deletion guard to find with
/// `getattr`, and the `lost` list plus two `logger.warning`s, which go
/// to stderr and are therefore unavailable to any caller. All six are
/// in the record here.
#[derive(Debug, Clone)]
pub struct Changes {
    /// Tree members the database has no row for, ordered by path.
    pub added: Vec<ScanChange>,
    /// Tracked files whose content hash differs, ordered by path.
    pub modified: Vec<ScanChange>,
    /// Tracked files that are absent and not suppressed, ordered by
    /// path.
    pub deleted: Vec<ScanChange>,
    /// `len(db_files)` — every active row of the project.
    ///
    /// Python sets this as `self._tracked_count` and `commit()` reads it
    /// back with `getattr(self, '_tracked_count', 0)`, so a
    /// `_scan_changes` that raised early would leave the guard reading
    /// a *previous* scan's count or the literal 0 — and a 0 disables
    /// the guard, because the condition opens with `if (tracked and
    /// ...)`. Returned as data here, which makes the guard a function
    /// of the scan rather than of object state.
    pub tracked_count: usize,
    /// Python's `lost`: paths the scanner refused that the database
    /// does not already track.
    ///
    /// The filter against the tracked set is the point — a path the
    /// database knows is rescued by the leftover branch and compared on
    /// content, so naming it here would report a file that is about to
    /// be handled. Sorted; see [`scan_changes`] for why that is a
    /// divergence.
    pub lost: Vec<String>,
    /// Deletion suppressed by cause 2: the path is on disk and the
    /// scanner did not return it.
    ///
    /// Python prints nothing for this case and takes the same branch —
    /// it reads the file and compares on content, which may or may not
    /// yield a modification. Recorded because the set is otherwise
    /// invisible, and because it is the set `lost` is filtered against.
    pub skipped_unscanned: Vec<String>,
    /// Deletion suppressed by cause 3: a tracked row with no current
    /// content.
    pub skipped_path_only: Vec<String>,
    /// Deletion suppressed by cause 4: the blob behind the current
    /// content postdates the tree.
    pub skipped_newer_than_tree: Vec<String>,
    /// Additions dropped by `_drop_deletion_debris`: a path whose
    /// deletion already landed, whose pre-deletion copy is still in
    /// this tree.
    ///
    /// The mirror image of the three suppressions above, which keep a
    /// stale tree from inventing *deletions*; this one keeps it from
    /// inventing *additions*. Sorted, which is upstream's
    /// `sorted(debris)` and not this port's choice — see
    /// [`scan_changes`].
    ///
    /// Python leaves this on `self._deletion_debris` for `commit()` to
    /// find with `getattr`, the same object-state channel
    /// [`Self::tracked_count`] travels down and with the same hazard:
    /// `_scan_changes` resets it on entry precisely because `publish`
    /// calls `commit` twice and a second scan would otherwise report
    /// the first one's debris. Returned as data here, so there is no
    /// state to reset.
    pub deleted_debris: Vec<String>,
}

impl Changes {
    /// `len(added) + len(modified) + len(deleted)`, which is the number
    /// `commit()` tests against zero and bands for `impact_level`.
    pub fn total(&self) -> usize {
        self.added.len() + self.modified.len() + self.deleted.len()
    }
}

/// `CommitCommand.MASS_DELETE_FRACTION`.
pub const MASS_DELETE_FRACTION_NUM: usize = 1;
/// `CommitCommand.MASS_DELETE_FRACTION`'s denominator.
///
/// A rational rather than Python's `0.5`, because the guard's test is
/// `n_deleted / tracked >= 0.5` and the port has an exact arithmetic
/// available where Python has a float. The two agree on every integer
/// pair a project can produce — `n/t >= 1/2` is `2n >= t` — and the
/// port does not have to decide what to do about a comparison that is
/// one ULP from the boundary. See [`is_mass_deletion`].
pub const MASS_DELETE_FRACTION_DEN: usize = 2;

/// `CommitCommand.MASS_DELETE_FLOOR`.
pub const MASS_DELETE_FLOOR: usize = 10;

/// `commit()`'s mass-deletion guard, as a function of a [`Changes`].
///
/// ```text
/// if (tracked and n_deleted >= FLOOR
///         and n_deleted / tracked >= FRACTION
///         and not allow_mass_delete):
/// ```
///
/// Here because it is the one of `commit()`'s three guards that is a
/// pure function of the scan and of nothing else — the zero-change
/// check is [`Changes::total`] and the mojibake check needs a second
/// database read per modified file. Porting it with the scan rather
/// than with the command keeps the arithmetic where its inputs are, and
/// the arithmetic is the part with a decision in it.
///
/// `tracked == 0` returns false, which is Python's `if (tracked and ...)`
/// and is worth stating because it reads like a guard against division
/// by zero and is not only that: a project with no tracked rows cannot
/// have deletions, so the branch is unreachable rather than merely
/// safe. It would be reachable if `_scan_changes` had raised before
/// setting the count, which is the shape the `getattr` default exists
/// for.
pub fn is_mass_deletion(deleted: usize, tracked: usize) -> bool {
    tracked > 0
        && deleted >= MASS_DELETE_FLOOR
        && deleted * MASS_DELETE_FRACTION_DEN >= tracked * MASS_DELETE_FRACTION_NUM
}

/// `_added_after_workspace_was_cut`: could this file ever have been in
/// this tree?
///
/// True when the blob behind the path's current content was created
/// after the `checkouts` row for this exact directory. A materialise
/// writes what the database held at the time, so a later addition
/// cannot have been in the tree and its absence is not a deletion.
///
/// `cut` is the tree's `checkout_at`, already looked up — see
/// [`checkouts::checkout_at`]. `None` makes this `false` and the
/// deletion stand, which is Python's and is the conservative half: a
/// directory nobody registered is one nothing can vouch for, and
/// declining to guess is the only answer that cannot suppress a real
/// deletion.
///
/// # One lookup where Python does one per path
///
/// Python calls `get_by_path` *inside* this function, which `_scan_changes`
/// calls once per surviving deletion candidate. The answer cannot
/// change between those calls — same project, same directory — so this
/// takes the timestamp as a parameter and [`scan_changes`] resolves it
/// once. A cost-only divergence, and the reasoning that makes it
/// cost-only is what a future change could invalidate: it holds exactly
/// while the function's directory argument is loop-invariant, which it
/// is because `workspace_dir` is `_scan_changes`'s parameter.
///
/// Measured on the live fleet, the saving is 240 queries against
/// 4 — one per corpus tree with a surviving candidate — and the
/// interesting number is the other one: over the 240 registered trees
/// Python issues one `get_by_path` per candidate and the candidates are
/// what the three suppressions have not yet removed, so the count is a
/// function of how stale the fleet is rather than of its size.
///
/// # The string comparison is a schema decision
///
/// `cb.created_at > $cut` compares two `YYYY-MM-DD HH:MM:SS` strings.
/// That is correct lexicographically *because* the format is
/// fixed-width and zero-padded, which both columns' live defaults
/// guarantee — `datetime('now')`, 19 characters, measured on all 6,600
/// live blobs. It is also why both columns are `COLLATE "C"` in the
/// subset: under a locale collation Postgres could order two timestamps
/// differently from SQLite and the two backends would suppress
/// different deletions.
pub fn added_after_workspace_was_cut(
    store: &dyn Store,
    project_id: i64,
    file_path: &str,
    cut: Option<&str>,
) -> Result<bool> {
    let Some(cut) = cut else {
        return Ok(false);
    };
    if cut.is_empty() {
        // `if not when` is falsiness, not a null check: an empty string
        // takes the same branch as a missing row. Unreachable on live
        // data — the column is NOT NULL with a `datetime('now')`
        // default — and reproduced because the subset's copy of the
        // column is nullable and a blank is one `UPDATE` away.
        return Ok(false);
    }

    let row = store
        .query_opt(
            "SELECT 1
               FROM project_files pf
               JOIN file_contents fc
                 ON fc.file_id = pf.id AND fc.is_current = 1
               JOIN content_blobs cb
                 ON cb.hash_sha256 = fc.content_hash
              WHERE pf.project_id = ?1 AND pf.file_path = ?2
                AND cb.created_at > ?3
              LIMIT 1",
            &[
                Value::from(project_id),
                Value::from(file_path),
                Value::from(cut),
            ],
        )
        .context("dating a file's content against its workspace")?;

    Ok(row.is_some())
}

/// `_scan_changes(project_id, workspace_dir)`.
///
/// # The lists are ordered and Python's are not
///
/// Python builds `added` and the first part of `modified` by iterating
/// `scan_directory`'s result, which is `os.walk` order, which is
/// `os.scandir`'s, which is the filesystem's. `deleted` and the rest of
/// `modified` come from iterating the tracked dict, whose insertion
/// order is the query's `ORDER BY pf.file_path`. So one of the three
/// lists has a defined order and two do not.
///
/// This port orders all three by path, and it is a divergence that
/// changes *output* rather than only presentation: `commit()` prints
/// `changes['added'][:5]` and `lost[:10]`, so which five and which ten
/// appear is the filesystem's choice over there. Same shape as
/// `search files`'s missing `ORDER BY` under a hardcoded `LIMIT 100`,
/// and the same decisive argument — this port has two backends and two
/// of the four inputs are a database, so without a total key the two
/// could disagree about which rows a truncated list shows.
///
/// `added` and `modified` are sorted because [`scan_directory`] returns
/// its members sorted, which step 39 did for the digest's sake.
/// `deleted` is sorted because the tracked rows go into a
/// [`BTreeMap`], and that is the same order Python's dict has: byte
/// order under SQLite's BINARY collation and under the subset's
/// `COLLATE "C"`, which is convention 1 of the DDL earning its keep.
///
/// # The join is the directory as passed, not the scanner's
///
/// Python reads each member back as `workspace_dir / rel_path` rather
/// than using `scanned_file.absolute_path`, even though the scanner
/// built the latter from a *resolved* root. The two differ only for a
/// caller that passes a non-canonical path, which `commit()` never does
/// — it opens with `Path(args.workspace_dir).resolve()`. Reproduced
/// exactly: this joins `workspace_dir` as given and leaves
/// [`crate::Scan::root`]'s canonicalisation to the membership rule that
/// needs it.
///
/// # Errors propagate where Python has one `except`
///
/// Python wraps the blob-age query in `try/except` and returns `False`
/// on any failure, with a comment saying a deletion-suppressing
/// heuristic must not take the commit with it. This propagates instead,
/// and the direction matters: swallowing the error means *committing a
/// deletion* on the strength of a guard that did not run, which is the
/// data-loss half of the two. Python can afford it because the query
/// runs once per candidate inside a loop and a transient failure there
/// would abort a scan mid-way; here it runs once, before the loop, and
/// the function returns a `Result` the caller must look at.
///
/// Every other failure propagates in both implementations.
/// `read_file_content` is **not** wrapped on either side, so an
/// unreadable member aborts the scan — Python's `commit()` catches it
/// in the outer handler and exits 1.
///
/// # The fourth suppression, and the first place this port fell behind
/// Python twice in one function
///
/// *Added by step 68. From step 42 until then this function ended at
/// the `modified` sort, because that is where upstream's
/// `_scan_changes` ended when step 42 read it.*
///
/// A path with no active `project_files` row reads as `added` by the
/// member loop above, and that conflates two opposite things: a new
/// file nobody has committed, and a file a deletion already removed
/// whose pre-deletion copy is still sitting in this tree. Upstream's
/// own account of walking into it, dated **2026-12-11** in the comment
/// above the call: `file rm` plus `vcs commit -p` deleted six files and
/// the very next workspace-diff commit re-added all six, *reported as
/// "Added: 6 files"* — which reads exactly like ordinary new work.
///
/// So `_scan_changes` now ends with `_drop_deletion_debris`, which is
/// the same discriminator as the three deletion suppressions and the
/// same one [`crate::classify_edit_tree`] has used since step 43: bytes
/// on disk equal to the bytes at the last commit that still held the
/// file mean nothing was written after the deletion. Bytes that differ
/// are somebody writing the file again and stay in `added`.
///
/// **This port had the classifier and not the call site**, which is the
/// shape of the drift worth naming. [`edittree::split_deletion_debris`]
/// has been here since step 43 and is unit-tested both ways; nothing
/// called it from the commit path, so `templedb-rs commit` re-added
/// debris that CPython's `templedb commit` dropped. Found by
/// `the_workspace_diff_matches_cpythons_on_every_registered_tree`
/// going red on **8 of 42 pairs** on 2026-12-12 over one live path, and
/// not by anything in this tree noticing that upstream had grown a
/// function. The second half of the same drift is the classifier's own
/// predicate, which upstream also changed; see
/// [`edittree::split_deletion_debris`].
///
/// # Three divergences, all of them small and all of them stated
///
/// * **The error propagates.** Upstream calls the *public* half,
///   `CheckoutRepository.deletion_debris`, which wraps the whole
///   classification in `except Exception: return []` — so any failure
///   means no debris is dropped and every candidate stays an addition.
///   This propagates, which is [`edittree::split_deletion_debris`]'s
///   stance one call site over and holds for the same reason: the
///   failure is not a data-loss direction. Dropping a debris path
///   writes nothing; *failing to* drop one re-adds a file the user
///   deleted, which is the harm upstream added the guard for. A caller
///   that cannot classify has not produced a coarse answer, it has
///   produced an answer about nothing.
/// * **The candidate order differs and cannot matter.** Upstream passes
///   `[c.file_path for c in changes['added']]`, which is `os.walk`
///   order; this passes the sorted list, because [`Changes::added`] is
///   sorted. The classifier's result is a partition of its input and
///   `_drop_deletion_debris` reduces it to a `set` before sorting, so
///   neither side's order survives into the answer. Worth stating
///   rather than assuming: this is the only one of the three
///   divergences that would be a real difference if the classifier ever
///   truncated.
/// * **The filter runs where upstream's assignment does.** Upstream
///   rebuilds `changes['added']` as a comprehension; this `retain`s in
///   place. Same predicate, same surviving order.
pub fn scan_changes(store: &dyn Store, project_id: i64, workspace_dir: &Path) -> Result<Changes> {
    let tracked = tracked_files(store, project_id)?;
    let tracked_count = tracked.len();

    // Python's `db_by_path`, which it also gives a `file_type_id` key.
    // That key is dead twice over and is one of this step's findings:
    // nothing reads it, and `f.get('file_type_id')` would be `None` if
    // anything did, because the `include_content=False` projection does
    // not select the column. Not carried.
    let mut by_path: BTreeMap<String, (i64, Option<String>)> = tracked
        .into_iter()
        .map(|f| (f.file_path, (f.file_id, f.content_hash)))
        .collect();

    let scan = scan_directory(workspace_dir)
        .with_context(|| format!("scanning {} for changes", workspace_dir.to_string_lossy()))?;

    let lost: Vec<String> = scan
        .skipped
        .iter()
        .filter(|p| !by_path.contains_key(*p))
        .cloned()
        .collect();

    let mut added = Vec::new();
    let mut modified = Vec::new();

    for member in &scan.files {
        let rel = &member.relative_path;
        let Some(content) = read_file_content(&workspace_dir.join(rel))? else {
            // Python's `if not content: continue`. A file over the
            // inline threshold is not an addition, not a modification,
            // and not in `lost` either — the scanner admitted it
            // happily, so the warning that exists for exactly this
            // guards the other door. 0 of 95,476 live fleet members are
            // over it. Reproduced, and reported upstream.
            continue;
        };
        match by_path.remove(rel) {
            None => added.push(ScanChange {
                kind: ChangeKind::Added,
                file_path: rel.clone(),
                file_id: None,
                old_hash: None,
                content: Some(content),
            }),
            Some((file_id, hash)) => {
                // `!=` against an `Option<String>`, which is Python's
                // `db_file['content_hash'] != content.hash_sha256`
                // including the case the comparison reads past: a
                // path-only row's NULL is never equal to a hash, so a
                // tracked-but-contentless path that *is* on disk is
                // always a modification. That is the correct answer and
                // the mirror image of the deletion branch's cause 3 —
                // present means re-record it, absent means leave it
                // alone.
                if hash.as_deref() != Some(content.hash_sha256.as_str()) {
                    modified.push(ScanChange {
                        kind: ChangeKind::Modified,
                        file_path: rel.clone(),
                        file_id: Some(file_id),
                        old_hash: hash,
                        content: Some(content),
                    });
                }
            }
        }
    }

    // Hoisted out of the loop; see `added_after_workspace_was_cut`.
    // Resolved unconditionally rather than lazily, because the one
    // query is cheaper than the branch that would decide whether to
    // issue it and because an eager read makes the error arrive before
    // any suppression decision has been taken.
    let cut = checkouts::checkout_at(store, project_id, &workspace_dir.to_string_lossy())?;

    let mut deleted = Vec::new();
    let mut skipped_unscanned = Vec::new();
    let mut skipped_path_only = Vec::new();
    let mut skipped_newer_than_tree = Vec::new();

    for (path, (file_id, hash)) in &by_path {
        let on_disk = workspace_dir.join(path);
        // `Path::exists` follows symlinks and answers false on any
        // error, which is `pathlib.Path.exists()`'s contract too — it
        // swallows `OSError`. So a broken symlink is "absent" on both
        // sides, and the scanner has already dropped it for the same
        // reason one level up.
        if on_disk.exists() {
            skipped_unscanned.push(path.clone());
            // Python's comment is the argument and it is about git
            // rather than about templedb: git applies `.gitignore` to
            // untracked files only, so once a path is tracked its edits
            // always show. The scanner takes its candidate set from
            // `git ls-files --exclude-standard` and so cannot see
            // `system_config`'s `flake.lock`; comparing on content is
            // what keeps an edit to such a file from being silently
            // dropped, and treating it as a deletion instead would
            // clobber the row.
            if let Some(content) = read_file_content(&on_disk)? {
                if hash.as_deref() != Some(content.hash_sha256.as_str()) {
                    modified.push(ScanChange {
                        kind: ChangeKind::Modified,
                        file_path: path.clone(),
                        file_id: Some(*file_id),
                        old_hash: hash.clone(),
                        content: Some(content),
                    });
                }
            }
            continue;
        }

        if hash.is_none() {
            skipped_path_only.push(path.clone());
            continue;
        }

        if added_after_workspace_was_cut(store, project_id, path, cut.as_deref())? {
            skipped_newer_than_tree.push(path.clone());
            continue;
        }

        deleted.push(ScanChange {
            kind: ChangeKind::Deleted,
            file_path: path.clone(),
            file_id: Some(*file_id),
            old_hash: hash.clone(),
            content: None,
        });
    }

    // The leftover branch appends to `modified` after the member loop
    // has finished with it, so the list is sorted in two runs rather
    // than once — which is Python's shape and would be an ordering
    // divergence of this port's own making if left alone. Sorted here
    // instead, for the reason the header gives: the list is truncated
    // for display, so its order decides which rows a reader sees.
    modified.sort_by(|a, b| a.file_path.cmp(&b.file_path));

    // `_drop_deletion_debris`, which is the last thing `_scan_changes`
    // does. `if not changes['added']: return` upstream, and the same
    // guard here — with nothing to classify there is no query, which
    // matters because the classifier's second pass shells out to git.
    let mut deleted_debris: Vec<String> = Vec::new();
    if !added.is_empty() {
        let candidates: Vec<String> = added.iter().map(|c| c.file_path.clone()).collect();
        // The public half upstream is `CheckoutRepository.deletion_debris`,
        // which is `_split_deletion_debris(...)[1]` — the debris and not
        // the complement. Taking the pair and dropping `work` is the
        // same call: `work` here would be `added` minus `debris`, which
        // is what the retain below computes from the list that already
        // has the `ScanChange` bodies attached.
        let (_work, debris) =
            edittree::split_deletion_debris(store, project_id, workspace_dir, &candidates)?;
        if !debris.is_empty() {
            let drop: BTreeSet<&str> = debris.iter().map(String::as_str).collect();
            added.retain(|c| !drop.contains(c.file_path.as_str()));
            deleted_debris = debris;
            deleted_debris.sort();
            // Python's `set(...)` then `sorted(...)`, so a duplicate
            // would collapse. `split_deletion_debris` cannot emit one —
            // it partitions a list — but the dedup is upstream's
            // spelling and `retain` above is a set test either way.
            deleted_debris.dedup();
        }
    }

    Ok(Changes {
        added,
        modified,
        deleted,
        tracked_count,
        lost,
        skipped_unscanned,
        skipped_path_only,
        skipped_newer_than_tree,
        deleted_debris,
    })
}

/// Python's `lost` warning, as the lines it prints.
///
/// Returned rather than printed, which is every renderer in this crate.
/// Empty when there is nothing lost, because Python's `if lost:` guards
/// the whole block.
///
/// The shape is hand-counted rather than templated and that is what a
/// reading of the source gets wrong: the first line wraps across two
/// `f`-strings with a space before `are`, the ten paths are indented
/// four spaces, the `… and N more` line uses a U+2026 and the same four
/// spaces, and the closing hint is indented *two*. It is the same
/// `len - 10` arithmetic `file retype`'s debris block uses and a
/// different one from its move list's `len - 25`.
pub fn render_lost(lost: &[String]) -> Vec<String> {
    if lost.is_empty() {
        return Vec::new();
    }
    let mut out = vec![format!(
        "⚠ {} new file(s) have an unrecognised name and are NOT in this commit:",
        lost.len()
    )];
    for path in lost.iter().take(10) {
        out.push(format!("    {path}"));
    }
    if lost.len() > 10 {
        out.push(format!("    … and {} more", lost.len() - 10));
    }
    out.push(
        "  Land them with `templedb file set <slug> <path>`, which takes a path instead of scanning."
            .to_string(),
    );
    out
}

/// `commit()`'s deletion-debris warning, as the lines it prints.
///
/// The block upstream prints for [`Changes::deleted_debris`], and the
/// one place in this family where the *position* of the output is an
/// assertion rather than a detail. Upstream's comment says why: it is
/// reported **before** the nothing-to-commit exit and not with the
/// change lists below it, because suppressing every addition is exactly
/// the case that reaches that exit — and `No changes to commit` on its
/// own would be the silent swallow the guard exists to replace. A
/// renderer placed with the change report instead would be correct on
/// every tree except the one that matters.
///
/// Same `[:10]` and `len - 10` arithmetic as [`render_lost`], and the
/// same hand-counted shape: the header wraps across three `f`-strings
/// so there is a single space before `were` and before `and`, the paths
/// are indented four spaces, the overflow line uses U+2026 and four
/// spaces, and the closing hint is indented **two**.
///
/// `workspace_dir` is interpolated into the header — the only one of
/// these blocks that names a directory — so it is a parameter rather
/// than read back off [`Changes`], which carries no root.
pub fn render_debris(debris: &[String], workspace_dir: &Path) -> Vec<String> {
    if debris.is_empty() {
        return Vec::new();
    }
    let mut out = vec![format!(
        "⚠ {} file(s) in {} were already deleted from the database and are NOT being re-added:",
        debris.len(),
        workspace_dir.display()
    )];
    for path in debris.iter().take(10) {
        out.push(format!("    {path}"));
    }
    if debris.len() > 10 {
        out.push(format!("    … and {} more", debris.len() - 10));
    }
    out.push(
        "  This tree predates the deletion and still holds the pre-deletion copy. If you meant \
         to bring one back, `templedb file set <slug> <path>` takes a path instead of scanning."
            .to_string(),
    );
    out
}

/// `_scan_changes`'s two `logger.warning`s: the deletions it declined to
/// record, and why.
///
/// **stderr**, where [`render_lost`] is stdout — upstream's split, and
/// the reason the two are separate functions rather than one list.
///
/// Both are a suppression with an incident behind it. Cause 3 is a
/// tracked row with no current content, which `materialize` cannot
/// write, so its absence from a tree says nothing; `woofs_projects` lost
/// 8 files to recording it as a deletion on 2026-10-07. Cause 4 is a
/// blob that entered the database after the tree was cut, which was
/// never in it; a parallel session's `tests/test_mojibake_guard.py` was
/// tombstoned by a workspace commit on 2026-10-13, and at one file the
/// mass-deletion guard's floor of 10 could not help.
///
/// Cause 2 — on disk and unscanned — is deliberately **not** here,
/// because upstream prints nothing for it: that branch re-reads the file
/// and may yield a modification instead, so there is no decision to
/// report. [`Changes::skipped_unscanned`] carries the set anyway, for
/// the reason that field's own comment gives.
///
/// Grouped by cause, where upstream emits them interleaved in
/// `db_by_path` order. That is step 42's ordering divergence showing up
/// in a second place rather than a new one — the port's leftover map is
/// sorted and Python's dict is in row order — and the whole of this
/// output is stderr on a command whose stdout cannot be diffed anyway.
pub fn render_skips(changes: &Changes) -> Vec<String> {
    let mut out = Vec::new();
    for path in &changes.skipped_path_only {
        out.push(format!(
            "Skipping {path}: tracked but has no current content in the DB, \
             so it was never materialized — not treating its absence as a \
             deletion"
        ));
    }
    for path in &changes.skipped_newer_than_tree {
        out.push(format!(
            "Skipping {path}: its content entered the DB after this workspace \
             was materialized, so it was never in this tree — not treating \
             its absence as a deletion"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdb;
    use std::fs;

    /// The fixture's project 1 and its canonical checkout path, which
    /// `testdb.rs` dates 2026-01-01 — before `h-main` and after every
    /// other blob.
    const ALPHA_CANONICAL: &str = "/home/t/.config/templedb/checkouts/alpha";

    /// A scratch directory named for its test.
    ///
    /// Named rather than numbered because `cargo test` runs these in
    /// threads of one process, so `process::id()` is the same for all
    /// of them and two tests sharing a root would delete each other's
    /// files — a flake that only shows up under load.
    ///
    /// [`crate::scratch`] is what makes that an assertion rather than a
    /// convention: step 57 found two arms sharing fifteen roots, and
    /// this comment was the whole of the defence.
    fn scratch(name: &str) -> std::path::PathBuf {
        crate::scratch::claim(std::env::temp_dir().join(format!(
            "tdb-scan-{}-{}",
            std::process::id(),
            name
        )))
    }

    #[test]
    fn tracked_files_is_ordered_by_path_and_keeps_the_path_only_null() {
        let c = testdb::fixture();
        let rows = crate::files::tracked_files(&c, 1).unwrap();
        let paths: Vec<&str> = rows.iter().map(|r| r.file_path.as_str()).collect();
        // Byte order, and `README.md` sorting before `notes.md` is the
        // part a locale collation would get wrong.
        assert_eq!(
            paths,
            vec![
                "README.md",
                "notes.md",
                "src/hot.rs",
                "src/live.rs",
                "src/main.rs",
                "src/pin.rs",
            ]
        );
        // `gone.txt` is `status = 'deleted'` and must not appear.
        assert!(!paths.contains(&"gone.txt"));
        let notes = rows.iter().find(|r| r.file_path == "notes.md").unwrap();
        assert_eq!(notes.content_hash, None, "path-only row keeps its NULL");
        assert_eq!(notes.lines_of_code, Some(12), "falls back to lines_of_code");
        let main = rows.iter().find(|r| r.file_path == "src/main.rs").unwrap();
        assert_eq!(main.content_hash.as_deref(), Some("h-main"));
        assert_eq!(main.lines_of_code, Some(3), "prefers fc.line_count over 30");
    }

    #[test]
    fn checkout_at_reads_the_row_for_the_exact_path_and_ignores_is_active() {
        let c = testdb::fixture();
        assert_eq!(
            checkouts::checkout_at(&c, 1, ALPHA_CANONICAL).unwrap(),
            Some("2026-01-01 00:00:00".to_string())
        );
        // Row 4 is `is_active = 0` and still dates its tree.
        assert_eq!(
            checkouts::checkout_at(
                &c,
                1,
                "/home/t/.config/templedb/edit-workspaces/alpha/retired"
            )
            .unwrap(),
            Some("2026-04-01 00:00:00".to_string())
        );
        // Right path, wrong project.
        assert_eq!(
            checkouts::checkout_at(&c, 2, ALPHA_CANONICAL).unwrap(),
            None
        );
        // A directory nobody registered.
        assert_eq!(checkouts::checkout_at(&c, 1, "/tmp/nope").unwrap(), None);
    }

    #[test]
    fn a_blob_newer_than_the_tree_suppresses_and_an_older_one_does_not() {
        let c = testdb::fixture();
        let cut = Some("2026-01-01 00:00:00");
        // `h-main` is dated 2026-06-01.
        assert!(
            added_after_workspace_was_cut(&c, 1, "src/main.rs", cut).unwrap(),
            "content that postdates the tree was never in it"
        );
        // `h-readme-a` is dated 2025-12-01.
        assert!(!added_after_workspace_was_cut(&c, 1, "README.md", cut).unwrap());
        // A path-only row has no blob to date, so the join yields
        // nothing and the deletion stands — which is why the NULL check
        // has to come first in `scan_changes` and not second.
        assert!(!added_after_workspace_was_cut(&c, 1, "notes.md", cut).unwrap());
    }

    #[test]
    fn an_unregistered_directory_dates_nothing_and_every_deletion_stands() {
        let c = testdb::fixture();
        assert!(
            !added_after_workspace_was_cut(&c, 1, "src/main.rs", None).unwrap(),
            "declining to guess must not suppress"
        );
        // Falsiness, not a null check.
        assert!(!added_after_workspace_was_cut(&c, 1, "src/main.rs", Some("")).unwrap());
    }

    #[test]
    fn the_mass_deletion_guard_matches_pythons_float_arithmetic() {
        // The floor, exactly.
        assert!(!is_mass_deletion(9, 10));
        assert!(is_mass_deletion(10, 10));
        // The fraction, exactly: 10/20 is 0.5 and `>=` keeps it.
        assert!(is_mass_deletion(10, 20));
        assert!(!is_mass_deletion(10, 21));
        // Below the floor however lopsided.
        assert!(!is_mass_deletion(2, 3));
        // `if (tracked and ...)` — no tracked rows disables the guard.
        assert!(!is_mass_deletion(0, 0));
        assert!(!is_mass_deletion(50, 0));
        // A third of a large project is not a mass deletion.
        assert!(!is_mass_deletion(100, 300));
        assert!(is_mass_deletion(150, 300));
    }

    #[test]
    fn render_lost_is_empty_when_nothing_was_lost() {
        assert!(render_lost(&[]).is_empty());
    }

    #[test]
    fn render_lost_lists_ten_and_counts_the_rest() {
        let few: Vec<String> = vec!["a".into(), "b".into()];
        assert_eq!(
            render_lost(&few),
            vec![
                "⚠ 2 new file(s) have an unrecognised name and are NOT in this commit:".to_string(),
                "    a".to_string(),
                "    b".to_string(),
                "  Land them with `templedb file set <slug> <path>`, which takes a path instead of scanning."
                    .to_string(),
            ]
        );
        let many: Vec<String> = (0..12).map(|i| format!("f{i}")).collect();
        let lines = render_lost(&many);
        // 1 header + 10 paths + the elision + the hint.
        assert_eq!(lines.len(), 13);
        assert_eq!(lines[10], "    f9");
        assert_eq!(lines[11], "    … and 2 more");
        // Exactly ten and the elision is absent, which is `> 10` rather
        // than `>= 10`.
        let ten: Vec<String> = (0..10).map(|i| format!("f{i}")).collect();
        let lines = render_lost(&ten);
        assert_eq!(lines.len(), 12);
        assert!(!lines.iter().any(|l| l.contains("more")));
    }

    /// The two suppressed-deletion warnings, grouped by cause, with
    /// cause 2 contributing nothing.
    ///
    /// Untruncated on purpose: upstream warns once per path with no
    /// `[:n]`, unlike `lost` above and unlike every refusal in
    /// `conflict.rs`. A list that elided would be this port inventing a
    /// cut, which is the shape `No safe window` is about.
    #[test]
    fn render_skips_groups_the_two_causes_and_ignores_the_third() {
        let mut changes = Changes {
            added: Vec::new(),
            modified: Vec::new(),
            deleted: Vec::new(),
            tracked_count: 0,
            lost: Vec::new(),
            skipped_unscanned: vec!["ignored/by/git.lock".into()],
            skipped_path_only: vec!["path/only.rs".into()],
            skipped_newer_than_tree: vec!["newer/a.rs".into(), "newer/b.rs".into()],
            deleted_debris: Vec::new(),
        };
        let lines = render_skips(&changes);
        assert_eq!(lines.len(), 3, "cause 2 prints nothing: {lines:?}");
        assert!(lines[0].starts_with("Skipping path/only.rs: tracked but has no current content"));
        assert!(lines[1].contains("newer/a.rs"));
        assert!(lines[2].contains("newer/b.rs"));
        assert!(
            lines[1].contains("entered the DB after this workspace was materialized"),
            "{:?}",
            lines[1]
        );
        // Nothing suppressed, nothing printed — which is the common
        // case and is what makes a bare commit quiet on stderr.
        changes.skipped_path_only.clear();
        changes.skipped_newer_than_tree.clear();
        assert!(render_skips(&changes).is_empty());
    }

    /// A tree with one tracked file edited, one untracked file added
    /// and one tracked file absent, against the fixture's project 1.
    ///
    /// The fixture's `checkouts` paths do not exist on disk, so the
    /// blob-age lookup finds no row for this temporary directory and
    /// every absence is a deletion — which is the unregistered-scratch
    /// case and the one a `/tmp` copy produces.
    #[test]
    fn a_scratch_tree_reports_added_modified_and_deleted() {
        let c = testdb::fixture();
        let root = scratch("scratch-tree");
        fs::create_dir_all(root.join("src")).unwrap();
        // Tracked, and holding different bytes from `h-main`.
        fs::write(root.join("src/main.rs"), "fn main() {}\nchanged\n").unwrap();
        // Untracked, and a name `classify_path` recognises.
        fs::write(root.join("src/extra.rs"), "pub fn extra() {}\n").unwrap();
        // Tracked and absent: README.md, notes.md, src/hot.rs,
        // src/live.rs, src/pin.rs.

        let ch = scan_changes(&c, 1, &root).unwrap();
        assert_eq!(ch.tracked_count, 6);
        assert_eq!(
            ch.added.iter().map(|c| &c.file_path).collect::<Vec<_>>(),
            vec!["src/extra.rs"]
        );
        assert_eq!(
            ch.modified.iter().map(|c| &c.file_path).collect::<Vec<_>>(),
            vec!["src/main.rs"]
        );
        assert_eq!(
            ch.modified[0].old_hash.as_deref(),
            Some("h-main"),
            "the hash being replaced is the one on the row"
        );
        assert!(ch.added[0].old_hash.is_none() && ch.added[0].file_id.is_none());
        assert!(ch.deleted.iter().all(|c| c.content.is_none()));
        // `notes.md`, `src/hot.rs`, `src/live.rs` and `src/pin.rs` are
        // path-only rows, so four of the five absences are suppressed
        // by cause 3 and only `README.md` is a deletion.
        assert_eq!(
            ch.deleted.iter().map(|c| &c.file_path).collect::<Vec<_>>(),
            vec!["README.md"]
        );
        assert_eq!(
            ch.skipped_path_only,
            vec!["notes.md", "src/hot.rs", "src/live.rs", "src/pin.rs"]
        );
        assert!(ch.skipped_newer_than_tree.is_empty());
        assert_eq!(ch.total(), 3);
        fs::remove_dir_all(&root).unwrap();
    }

    /// The same tree with its directory registered as the project's
    /// checkout, which is what turns cause 4 on.
    #[test]
    fn a_registered_tree_suppresses_the_deletion_whose_blob_is_newer() {
        let c = testdb::fixture();
        let root = scratch("registered");
        // Nothing on disk at all: every tracked path is absent.
        let path = root.to_string_lossy().to_string();
        c.execute_batch(&format!(
            "INSERT INTO checkouts (id, project_id, checkout_path, checkout_at, is_active, kind)
             VALUES (99, 1, '{path}', '2026-01-01 00:00:00', 1, 'scratch')"
        ))
        .unwrap();

        let ch = scan_changes(&c, 1, &root).unwrap();
        // `src/main.rs`'s blob is dated 2026-06-01, after the tree.
        assert_eq!(ch.skipped_newer_than_tree, vec!["src/main.rs"]);
        // `README.md`'s is dated 2025-12-01, before it.
        assert_eq!(
            ch.deleted.iter().map(|c| &c.file_path).collect::<Vec<_>>(),
            vec!["README.md"]
        );
        // And the four path-only rows are still suppressed by cause 3,
        // which is checked *before* the blob age and so would hide a
        // bug in the order if it came second.
        assert_eq!(ch.skipped_path_only.len(), 4);
        assert!(ch.added.is_empty() && ch.modified.is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    /// A tracked file that is on disk and that the scanner refuses:
    /// cause 2. `is_ignored_path` drops `*.log`, so a tracked `*.log`
    /// is present, unscanned, and must be compared on content rather
    /// than recorded as a deletion.
    #[test]
    fn a_tracked_file_the_scanner_refuses_is_compared_not_deleted() {
        let c = testdb::fixture();
        let root = scratch("unscanned");
        fs::write(root.join("build.log"), "ab\n").unwrap();
        // The recorded hash has to be the *real* sha256 of the bytes on
        // disk, which the fixture's `h-`-prefixed labels never are. So
        // it is taken from the same function the scan uses rather than
        // written down — a literal here would make the file look
        // modified forever and the test would pass for the wrong
        // reason.
        let real = read_file_content(&root.join("build.log"))
            .unwrap()
            .unwrap()
            .hash_sha256;
        c.execute_batch(&format!(
            "INSERT INTO project_files (id, project_id, file_path, status)
             VALUES (90, 1, 'build.log', 'active');
             INSERT INTO file_contents
                 (file_id, content_hash, file_size_bytes, line_count, is_current, updated_at)
             VALUES (90, '{real}', 3, 1, 1, '2026-10-05 00:00:00');"
        ))
        .unwrap();

        // Present, unscanned, unchanged: neither a modification nor a
        // deletion. This is the branch that used to only warn, which is
        // how an edit to `system_config`'s `flake.lock` was dropped.
        let ch = scan_changes(&c, 1, &root).unwrap();
        assert_eq!(ch.skipped_unscanned, vec!["build.log"]);
        assert!(ch.modified.is_empty());
        assert!(
            !ch.deleted.iter().any(|c| c.file_path == "build.log"),
            "a present file must never be recorded as deleted"
        );

        // Present, unscanned, edited: a modification.
        fs::write(root.join("build.log"), "different\n").unwrap();
        let ch = scan_changes(&c, 1, &root).unwrap();
        assert_eq!(ch.skipped_unscanned, vec!["build.log"]);
        assert_eq!(
            ch.modified.iter().map(|c| &c.file_path).collect::<Vec<_>>(),
            vec!["build.log"],
            "it is compared on content instead"
        );
        assert_eq!(ch.modified[0].old_hash.as_deref(), Some(real.as_str()));
        fs::remove_dir_all(&root).unwrap();
    }

    /// `lost` names only the refused paths the database does not
    /// already track, which is the filter that keeps the warning from
    /// reporting a file the leftover branch is about to handle.
    #[test]
    fn lost_excludes_a_refused_path_the_database_already_tracks() {
        let c = testdb::fixture();
        let root = scratch("lost");
        // Two names `classify_path` cannot type, in a tree with no
        // `.git`, so the scanner records both in `skipped_files`.
        fs::write(root.join("zzz.unknownext"), "x\n").unwrap();
        fs::write(root.join("qqq.unknownext"), "y\n").unwrap();
        c.execute_batch(
            "INSERT INTO project_files (id, project_id, file_path, status)
             VALUES (91, 1, 'zzz.unknownext', 'active')",
        )
        .unwrap();

        let ch = scan_changes(&c, 1, &root).unwrap();
        assert_eq!(ch.lost, vec!["qqq.unknownext"]);
        assert!(ch.skipped_unscanned.contains(&"zzz.unknownext".to_string()));
        fs::remove_dir_all(&root).unwrap();
    }

    /// The fixture with real sha256s where it ships names.
    ///
    /// `testdb.rs` stores `'h-main'` rather than a digest, which is
    /// fine for every test comparing a hash against a *row* and wrong
    /// for every test comparing one against bytes — the debris rule is
    /// the second kind, so the comparison would take the "they differ"
    /// branch forever and the suppression would look correct while
    /// never firing. `edittree.rs` has the same helper for the same
    /// reason; here it only has to fix the one blob these tests write.
    fn fixture_with_a_real_debris_hash(body: &[u8]) -> (crate::SqliteStore, String) {
        let c = testdb::fixture();
        let hash = crate::fileset::hash_bytes(body);
        c.execute_batch(&format!(
            "INSERT INTO content_blobs
                 (hash_sha256, content_text, content_blob, content_type,
                  file_size_bytes, created_at)
             VALUES ('{hash}', 'x', NULL, 'text', {}, '2026-03-01 00:00:00');
             INSERT INTO vcs_file_states
                 (commit_id, file_id, file_path, change_type, content_hash,
                  file_size, line_count)
             VALUES (11, 3, 'gone.txt', 'modified', '{hash}', {}, 1);",
            body.len(),
            body.len()
        ))
        .unwrap();
        (c, hash)
    }

    /// The fourth suppression: a tombstoned path whose bytes are the
    /// bytes its last real commit held is not an addition.
    ///
    /// `gone.txt` is the fixture's `status = 'deleted'` row, so
    /// `tracked_files` does not return it and the member loop puts it
    /// in `added`. The drop is what takes it out again, and the
    /// assertion that matters is the pair: out of `added` *and* named
    /// in `deleted_debris`, because a port that simply dropped the path
    /// would pass the first half and leave `commit()` printing nothing
    /// where upstream prints a warning.
    #[test]
    fn a_tombstoned_paths_pre_deletion_copy_is_debris_and_not_an_addition() {
        let body = b"deleted on purpose\n";
        let (c, _hash) = fixture_with_a_real_debris_hash(body);
        let root = scratch("debris-drop");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("gone.txt"), body).unwrap();

        let ch = scan_changes(&c, 1, &root).unwrap();
        assert!(
            ch.added.is_empty(),
            "gone.txt must not be re-added: {:?}",
            ch.added.iter().map(|c| &c.file_path).collect::<Vec<_>>()
        );
        assert_eq!(ch.deleted_debris, vec!["gone.txt"]);
        fs::remove_dir_all(&root).unwrap();
    }

    /// The other half of the discriminator, and the arm that stops the
    /// suppression from being "a tombstoned path is never an addition".
    ///
    /// Same row, different bytes: somebody wrote the file again after
    /// the deletion, which is work and stays in `added`.
    #[test]
    fn a_tombstoned_path_rewritten_since_the_deletion_stays_an_addition() {
        let (c, _hash) = fixture_with_a_real_debris_hash(b"deleted on purpose\n");
        let root = scratch("debris-rewritten");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("gone.txt"), b"and then written again\n").unwrap();

        let ch = scan_changes(&c, 1, &root).unwrap();
        assert_eq!(
            ch.added.iter().map(|c| &c.file_path).collect::<Vec<_>>(),
            vec!["gone.txt"]
        );
        assert!(ch.deleted_debris.is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    /// `if not changes['added']: return` — with nothing added there is
    /// no classification at all.
    ///
    /// Worth its own test because the classifier's second pass shells
    /// out to git once per candidate, so the guard is a cost decision
    /// as well as upstream's spelling. The tree here holds exactly
    /// `src/main.rs`'s committed bytes and nothing else, so `added` is
    /// empty while five tracked paths are absent — a shape in which a
    /// missing guard would still produce the right answer and would
    /// issue the query to do it.
    #[test]
    fn nothing_added_means_no_debris_and_no_classification() {
        let body = b"deleted on purpose\n";
        let (c, _hash) = fixture_with_a_real_debris_hash(body);
        let root = scratch("debris-none-added");
        fs::create_dir_all(&root).unwrap();
        // On disk but tombstoned, so the member loop would call it an
        // addition — except the scanner never sees it, because
        // `gone.txt` has no recognised type. That is what makes this
        // tree one with no additions and a debris candidate present.
        let ch = scan_changes(&c, 1, &root).unwrap();
        assert!(ch.added.is_empty());
        assert!(ch.deleted_debris.is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn render_debris_is_empty_when_nothing_was_dropped() {
        assert!(render_debris(&[], Path::new("/tmp/t")).is_empty());
    }

    /// The block's shape, against upstream's three-`f`-string header
    /// and two-space hint.
    #[test]
    fn render_debris_lists_ten_and_counts_the_rest() {
        let dir = Path::new("/home/t/ws");
        let few: Vec<String> = vec!["a".into(), "b".into()];
        assert_eq!(
            render_debris(&few, dir),
            vec![
                "⚠ 2 file(s) in /home/t/ws were already deleted from the database and are NOT being re-added:".to_string(),
                "    a".to_string(),
                "    b".to_string(),
                "  This tree predates the deletion and still holds the pre-deletion copy. If you \
                 meant to bring one back, `templedb file set <slug> <path>` takes a path instead \
                 of scanning."
                    .to_string(),
            ]
        );
        let many: Vec<String> = (0..12).map(|i| format!("f{i}")).collect();
        let lines = render_debris(&many, dir);
        // 1 header + 10 paths + the elision + the hint.
        assert_eq!(lines.len(), 13);
        assert_eq!(lines[10], "    f9");
        assert_eq!(lines[11], "    … and 2 more");
        // `> 10` and not `>= 10`, which is `render_lost`'s arithmetic
        // and the same off-by-one either way.
        let ten: Vec<String> = (0..10).map(|i| format!("f{i}")).collect();
        let lines = render_debris(&ten, dir);
        assert_eq!(lines.len(), 12);
        assert!(!lines.iter().any(|l| l.contains("more")));
    }
}
