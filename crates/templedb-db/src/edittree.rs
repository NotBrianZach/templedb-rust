//! `CheckoutRepository.classify_edit_tree`: does this tree hold work?
//!
//! Step 7 of the tree layer, and the question the **prune** turns on.
//! Upstream files it under *phase 4: retiring edit trees nobody is
//! using*, and the whole phase is one candidate query plus one verdict
//! over three authorities:
//!
//! ```text
//! find_retired_edit_checkouts here     three tables, no tree
//! classify_edit_tree          here     a tree + four tables
//! _untracked_in_tree          step 40  filesystem only
//! _split_deletion_debris      here     two tables
//! _split_git_deletion_debris  here     a git repository
//! ```
//!
//! The first of those is step 8 and the whole of what upstream's phase 4
//! holds besides the verdict. It reads no tree at all, so it could
//! equally have gone in `checkouts.rs`, which owns every other
//! `checkouts` query this port has. It is here instead for two reasons
//! that both point the same way: upstream's own `--- phase 4 ---`
//! section header puts the two functions together, and **both callers
//! pair them in a loop** — `_prune_retired_edit_checkouts` and
//! `_retire_empty_edit_checkouts` each ask this for a candidate list
//! and then ask [`classify_edit_tree`] about every row in it. A reader
//! following the prune should not have to change file to see its other
//! half. `checkouts.rs` is the *resolver*'s module and this is not
//! resolution; see [`find_retired_edit_checkouts`].
//!
//! So this is the **second** module in the tree layer that touches a
//! tree and a database — `scan.rs` was the first — and the first
//! anywhere in this port whose answer depends on a *third* substrate:
//! `git log` over the project's canonical checkout. That is one more
//! thing the oracle has to fence and one more thing a verdict can be
//! wrong because of.
//!
//! # The question is not "does this tree have changes"
//!
//! Migration 122 phrased it that way and it would spare exactly the
//! trees causing the problem. Upstream's measurement is the argument:
//! on templedb's `claude-code-agent-6352`, 2026-10-03, **21 files
//! differed from the DB and all 21 held a blob the DB had recorded and
//! moved past**, the oldest from 09-21. A has-changes rule reads that
//! as 21 reasons to keep a tree whose every byte is older than what is
//! published.
//!
//! So the discriminator is **blob age**, the same one `scan.rs`'s
//! [`crate::added_after_workspace_was_cut`] uses and for the same
//! reason: real work produces content this database has never stored,
//! while a stale workspace holds content it stored and then superseded.
//! The two use it in opposite directions, which is worth saying out
//! loud — there, a blob *newer* than the tree means the file was never
//! in it; here, a blob *older* than the DB's current one means the tree
//! is behind rather than ahead.
//!
//! # Three verdicts and four counted-not-judged categories
//!
//! ```text
//! clean     every tracked file matches the DB
//! stale     differences exist and every one is an older blob
//! has_work  some file's content has no content_blobs row, or has one
//!           at least as new as the DB's current blob
//! ```
//!
//! and alongside them:
//!
//! ```text
//! absent          the DB has the file, the tree does not. A file that
//!                 is not there holds nothing.
//! untracked       a tree member with no ACTIVE project_files row.
//!                 These DO count as work.
//! deleted_debris  split back out of `untracked`: deliberately deleted,
//!                 still present in a tree cut earlier, byte-identical
//!                 to the content at the last non-deleted commit.
//! nested_checkouts  subtrees that are themselves registered checkouts,
//!                 excluded from the walk.
//! ```
//!
//! The last two are the expensive half and each exists because of a
//! specific loss. `deleted_debris` made **four of templedb's edit trees
//! permanently unprunable off one path** — `src/cli/commands/workitem.py`,
//! dropped by `43b437da` — because "no active row" conflated a file
//! nobody has committed yet with one that was deliberately deleted.
//! `nested_checkouts` exists because edit workspaces nest
//! (`edit-workspaces/<slug>/<session-name>/`), so walking a parent
//! otherwise reports every sibling session's files as untracked work and
//! makes the parent row permanently unprunable.
//!
//! # `deleted-on-purpose` is the one case this gets wrong
//!
//! A file deleted from the tree on purpose is indistinguishable from
//! `absent` here, and upstream says so. It costs nothing recoverable:
//! the prune deactivates a row, it does not remove a directory, and
//! `templedb commit <slug> <dir>` still reaches a named tree through
//! `get_by_path`, which does not filter on `is_active`. Reproduced
//! rather than improved, because improving it would mean this port
//! answering a question upstream declines to.
//!
//! # Debris is asked of two authorities, and the second one is live
//!
//! `_split_deletion_debris` consults tombstoned `project_files` rows
//! first and **git** second, and the second pass is not a fallback for
//! completeness' sake. A path the *database* has never heard of can
//! still be unambiguous debris: templedb retired
//! `src/cli/commands/nixops4.py` by removing its `project_files` row
//! outright rather than tombstoning it, so there is nothing in the
//! database to compare against — while git holds both the add
//! (`7776c31`) and the delete (`fcbabea`), and the tree's copy is
//! byte-identical to the add. Without the git pass, `gc` called that
//! file unrescued work and printed a cp-and-commit recipe for
//! resurrecting a module migration 130 retired.
//!
//! Measured over the 257-pair corpus on 2026-11-24: of **3,388 debris
//! classifications, 742 come from the database pass and 2,646 from
//! git**. The second authority is not the tail, it is the bulk.
//!
//! # Both halves fail toward keeping the tree
//!
//! Every uncertainty in this module resolves to "work", and that is the
//! direction that costs a prunable tree rather than an edit. No
//! canonical checkout, no `.git`, git absent or erroring, an unreadable
//! file, a hash that differs — all of them keep the path in
//! `untracked`, which makes the verdict `has_work`, which keeps the
//! row. [`split_deletion_debris`]'s own `except` arm is upstream's
//! clearest statement of it: a diagnostic that breaks the verdict is
//! worse than a coarse verdict.
//!
//! This port keeps that direction and narrows *where* it applies — see
//! [`split_deletion_debris`] for the one place it declines to swallow a
//! failure, and the reasoning is `scan.rs`'s rather than new.

use crate::fileset::hash_bytes;
use crate::store::Store;
use crate::tree::untracked_in_tree;
use crate::value::Value;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// The error text upstream puts in `result['error']`, printed verbatim
/// by `admin checkout-gc`.
pub const NO_DIRECTORY: &str = "directory does not exist";

/// `TREE_CLEAN` / `TREE_STALE` / `TREE_HAS_WORK`.
///
/// Three constants on the repository class upstream, where they are
/// compared as strings against `verdict['verdict']`. An enum here, with
/// [`TreeVerdict::as_str`] producing the same three words — the
/// `vcs_service` caller logs the string, so the words are output and
/// not merely an internal tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeVerdict {
    /// Every tracked file matches the DB.
    Clean,
    /// Differences exist and every one is an older blob.
    Stale,
    /// Content this database has never stored, or an untracked member.
    HasWork,
}

impl TreeVerdict {
    /// The three words upstream's constants hold.
    pub fn as_str(self) -> &'static str {
        match self {
            TreeVerdict::Clean => "clean",
            TreeVerdict::Stale => "stale",
            TreeVerdict::HasWork => "has_work",
        }
    }
}

/// One differing file, with the two dates the verdict compared.
///
/// Upstream builds the same three-key dict for a `stale` entry and for
/// a `has_work` entry, so one type carries both. The invariants differ
/// and are worth stating rather than encoding, because encoding them
/// would mean two types and a conversion:
///
/// * In `stale`, both dates are `Some` — that is what the branch tested.
/// * In `has_work`, `tree_blob_created` is `None` exactly when the
///   bytes on disk hash to nothing `content_blobs` holds, which is the
///   ordinary shape of unreviewed work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeFileAge {
    pub file_path: String,
    /// `content_blobs.created_at` for the hash of the bytes on disk, or
    /// `None` when no blob row has that hash.
    pub tree_blob_created: Option<String>,
    /// `content_blobs.created_at` for the DB's current blob.
    ///
    /// `Option` because the subset's column is nullable and upstream
    /// tests it for *falsiness* — a NULL or a blank sends the file to
    /// `has_work` rather than letting the comparison decide. 0 of the
    /// 6,600 live blobs have one, and the live column is `NOT NULL`.
    pub db_blob_created: Option<String>,
}

/// `classify_edit_tree`'s whole answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditTreeReport {
    /// The resolved root, as upstream's `str(root)`.
    pub checkout_path: String,
    /// Differs from the DB, and the tree's bytes are the older blob.
    pub stale: Vec<TreeFileAge>,
    /// Differs from the DB, and the tree's bytes are not an older blob.
    pub has_work: Vec<TreeFileAge>,
    /// The DB has the file and the tree does not.
    pub absent: Vec<String>,
    /// Tree members with no active row that are not debris.
    pub untracked: Vec<String>,
    /// Tree members with no active row that are accounted for by a
    /// deletion.
    pub deleted_debris: Vec<String>,
    /// Registered checkouts living inside this one, excluded from the
    /// walk. Sorted as strings — see [`classify_edit_tree`].
    pub nested_checkouts: Vec<String>,
    pub verdict: TreeVerdict,
    /// [`NO_DIRECTORY`] when the root is not a directory.
    pub error: Option<String>,
}

impl EditTreeReport {
    /// The three lists `_prune_retired_edit_checkouts` offers to rescue,
    /// in the order it concatenates them.
    ///
    /// `has_work` then `untracked`, which is upstream's
    /// `[f['file_path'] for f in v['has_work']] + list(v['untracked'])`.
    /// Carried as a method because the caller prints `work[:5]` and the
    /// concatenation order therefore decides which five, and a CLI that
    /// rebuilt the list would be free to get that wrong.
    pub fn rescuable(&self) -> Vec<&str> {
        self.has_work
            .iter()
            .map(|f| f.file_path.as_str())
            .chain(self.untracked.iter().map(|p| p.as_str()))
            .collect()
    }
}

/// One candidate row from [`find_retired_edit_checkouts`].
///
/// Seven fields where upstream's query selects nine, which is the
/// port's standing projection rule — *what does the caller read*, not
/// what does the query select — applied to a row rather than to a
/// table. The two left out are both select-and-discard, and they are
/// not equally uninteresting:
///
/// * **`c.kind`.** Neither caller touches `row['kind']`, and it could
///   not tell them anything if they did: the `WHERE` clause pins it to
///   the literal `'edit'`, so the column is a constant in every row the
///   query can return. Carrying it would be carrying the predicate back
///   out as data.
/// * **`c.checkout_at`.** Neither caller reads it either, but unlike
///   `kind` it is not dead weight in the query — it is the second sort
///   key, so it decides the order the rows arrive in. Selected and
///   discarded, read by the `ORDER BY`.
///
/// That makes this the seventh select-and-discard in the port, after
/// `doctor history`'s two, `vcs log`'s `files_changed`, `intent list`'s
/// three, `checkout_at`'s six and `scan_changes`'s one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetiredEditCheckout {
    /// `checkouts.id`, which is what `_retire_empty_edit_checkouts`
    /// passes to `deactivate`.
    pub id: i64,
    pub project_id: i64,
    pub checkout_path: String,
    /// The owner. Never `None` in a returned row — `session_id IS NOT
    /// NULL` is one of the four predicates — and typed `i64` rather
    /// than `Option<i64>` to say so, because
    /// `_retire_empty_edit_checkouts` compares it for equality against
    /// the ending session and a `None` on either side of that test
    /// would be a silent no-match.
    pub session_id: i64,
    /// `projects.slug`, the first sort key. `project show`'s column and
    /// `NOT NULL UNIQUE` on both schemas.
    pub project_slug: String,
    /// `vcs_sessions.name`, or `None` when `session_id` names no row.
    ///
    /// Both of these are `Option` for the same reason and it is the
    /// dangling-owner branch, not a nullable column: the join is a
    /// `LEFT JOIN`, so a `session_id` pointing at a row `vcs session
    /// prune` deleted yields NULL for every `s.*` column at once. That
    /// row **is** a candidate on purpose — see
    /// [`find_retired_edit_checkouts`] — and upstream's prune prints
    /// `session 'None' ended None` for it, the literal word, because
    /// the line is an f-string over the two values. 0 of the live rows
    /// are in that state today; `vcs_sessions.name` itself is non-NULL
    /// on all 1,125 rows.
    pub session_name: Option<String>,
    /// `vcs_sessions.ended_at`. `None` only in the dangling case: a
    /// matched row has passed `s.ended_at IS NOT NULL`.
    pub ended_at: Option<String>,
}

/// `find_retired_edit_checkouts(project_id=None)` — active edit rows
/// whose owning session has ended.
///
/// Step 8 of the tree layer and the prune's **candidate query**: the
/// list `_prune_retired_edit_checkouts` and
/// `_retire_empty_edit_checkouts` both iterate, asking
/// [`classify_edit_tree`] about each row. Four predicates, and every
/// one of them is a decision upstream argues for rather than a filter:
///
/// ```text
/// is_active = 1            a retired row is already retired
/// kind = 'edit'            canonical and scratch are not this phase's
/// session_id IS NOT NULL   requires an owner — see below
/// s.id IS NULL OR
///   s.ended_at IS NOT NULL missing or finished owner
/// ```
///
/// # Requiring an owner is the load-bearing one
///
/// A `session_id IS NULL` row is **not** a candidate even though
/// `resolve()` treats it as equally adoptable, and upstream's reason is
/// provenance rather than caution: migration 113's backfill left the
/// column NULL rather than matching leaf names against `vcs_sessions`,
/// so "no owner" means "nobody recorded one" and not "the owner
/// finished". Retiring those on content alone would be inferring the
/// thing the backfill deliberately refused to guess. They stay for a
/// human, and `checkout_roles_are_unambiguous` keeps naming them.
///
/// 4 of the 28 live active edit rows are in that state, measured
/// 2026-11-24, so this is the difference between 2 candidates and 6.
///
/// # A dangling `session_id` is a candidate too
///
/// `s.id IS NULL` can only mean the join found nothing, since
/// `vcs_sessions.id` is the primary key — so the first arm of that
/// disjunction is "this row names a session that no longer exists".
/// Upstream includes it with its reasoning in a SQL comment: such a
/// session "cannot be live either, and `resolve()` already treats that
/// tree as adoptable, so leaving it out would make the prune blind to
/// exactly the rows the invariant complains about". `vcs session prune`
/// deletes ended sessions and nothing nulls the checkout rows that
/// named them, which is the same reason the mirrored `vcs_commits`
/// declares no foreign key on its `session_id`.
///
/// Unreachable on live data and reproduced anyway: measured 2026-11-24,
/// **0 of the 24 active edit rows with an owner name a session
/// `vcs_sessions` does not hold**. It is pinned hermetically and by the
/// generated oracle instead, which is the only reason this port can
/// claim the branch at all.
///
/// # One deliberate divergence: the order has no total key
///
/// Upstream's `ORDER BY p.slug, c.checkout_at DESC` is not a total
/// order, and the order is *output* rather than presentation —
/// `_prune_retired_edit_checkouts` prints a two-line `retire` or `keep`
/// block per row in exactly this sequence, and a tie would shuffle two
/// blocks naming two different directories. This port adds `c.id DESC`,
/// which is `checkouts.rs`'s tie-break on the same column, one query
/// over.
///
/// Measured 2026-11-24: **0 of the 238 live `edit` rows share a
/// `(slug, checkout_at)` with another**, and 0 of the 24 that are
/// current candidates do, so the tie-break selects nothing today and
/// costs no parity.
///
/// What it does cost when a tie *does* happen is not a guess either,
/// because the generated oracle built the ties the live table does not
/// have: over **30 three-member tie groups, 0 came back in `id DESC`
/// order on CPython** — it returns them ascending, every time. So the
/// divergence is certain rather than possible once two workspaces share
/// a second, which `checkout_at`'s granularity and one `templedb edit`
/// row per workspace make an ordinary event. The narrower claim is what
/// the test pins: same rows, same sequence of `(slug, checkout_at)`
/// groups, `id DESC` only inside a group.
///
/// `slug` and `checkout_at` are both `COLLATE "C"` in the subset, so
/// the sort itself agrees across backends; what does not agree without
/// a total key is which of two tied rows comes first — and this port
/// has measured the two engines disagreeing on an unordered result set,
/// 202 of 245 rows apart on the one unordered query in
/// [`classify_edit_tree`].
///
/// Note the direction: `id DESC`, not `id`. `checkout_at DESC` is
/// newest-first and `id` ascends with `checkout_at`, so `DESC` is the
/// tie-break that agrees with the key it breaks. `split_git_deletion_debris`
/// one screen down uses plain `c.id` for the opposite reason — there
/// the sort key is absent entirely and the choice is "the oldest
/// registration".
///
/// # `NULLS LAST` is spelled out, and it is not a divergence
///
/// `checkout_at` is nullable and the sort is `DESC`, which is the exact
/// shape of the divergence the README records under *A NULL-ordering
/// divergence the live data cannot expose*: the two engines sort NULLs
/// oppositely, so a bare `DESC` puts a NULL **last** on SQLite and
/// **first** on Postgres. Measured 2026-11-24 over three rows, one
/// NULL, ordered `a DESC, id DESC` — both engines run rather than one
/// reasoned about:
///
/// ```text
/// CPython sqlite3 3.51.2, bare DESC   3, 1, 2   NULL last
/// Postgres 18.6, bare DESC            2, 3, 1   NULL FIRST
/// Postgres 18.6, DESC NULLS LAST      3, 1, 2   agrees with SQLite
/// ```
///
/// Python runs on SQLite only, so the first line *is* Python's answer
/// and the third lands exactly on it — which makes `NULLS LAST` a
/// reproduction rather than a change.
///
/// 0 of the 253 live `checkouts` rows have a NULL `checkout_at` and the
/// live column is `TEXT NOT NULL DEFAULT (datetime('now'))`, so no
/// amount of diffing against real data would have found this — the
/// `external_ref` entry's lesson, one column over. The mirrored subset
/// declares the column nullable because it is the sort key and needs no
/// `NOT NULL`, which is precisely what makes the NULL representable on
/// Postgres and the divergence reachable there and nowhere else. The
/// generated oracle inserts the row the live database does not have.
///
/// **`checkouts.rs`'s `active()` had the same `ORDER BY checkout_at
/// DESC` on the same nullable column and did *not* say `NULLS LAST`** —
/// and there the row chosen decides which directory a command reads
/// rather than the order of a listing. Found by this step, left for its
/// own with the measurement in *Known gaps*, and closed by **step 87**,
/// which re-ran the placement over `checkouts` itself and ran
/// `CheckoutRepository.resolve` to find what directory the reference
/// names. The standing check is `backend_parity.rs`'s seventh case
/// table; this one is unchanged.
///
/// # No error is swallowed, because upstream swallows none
///
/// Unlike [`split_deletion_debris`] this has no `try/except` upstream
/// to diverge from. `query_all` raises and
/// `_prune_retired_edit_checkouts` lets it through;
/// `_retire_empty_edit_checkouts` wraps its *whole body* rather than
/// this call, under the contract that "a session must end even if the
/// bookkeeping cannot". That is the caller's arm and belongs to the
/// write, which this port does not have — so the `Result` here is
/// propagated and the question of who catches it stays with the step
/// that adds a caller.
pub fn find_retired_edit_checkouts(
    store: &dyn Store,
    project_id: Option<i64>,
) -> Result<Vec<RetiredEditCheckout>> {
    // Upstream appends the project predicate to the string and this
    // does the same, rather than making it `(?1 IS NULL OR
    // c.project_id = ?1)`: `intent list`'s note applies — a nullable
    // predicate plans worse than an absent one — and here the absent
    // form is also what lets `checkouts_project_active` be used at all.
    let (filter, params): (&str, Vec<Value>) = match project_id {
        Some(pid) => ("AND c.project_id = ?1", vec![Value::from(pid)]),
        None => ("", Vec::new()),
    };
    let sql = format!(
        "SELECT c.id, c.project_id, c.checkout_path, c.session_id,
                p.slug, s.name, s.ended_at
           FROM checkouts c
           JOIN projects p ON p.id = c.project_id
      LEFT JOIN vcs_sessions s ON s.id = c.session_id
          WHERE c.is_active = 1
            AND c.kind = 'edit'
            AND c.session_id IS NOT NULL
            AND (s.id IS NULL OR s.ended_at IS NOT NULL)
            {filter}
          ORDER BY p.slug, c.checkout_at DESC NULLS LAST, c.id DESC"
    );
    let rows = store
        .query(&sql, &params)
        .context("listing edit checkouts whose session has ended")?;

    rows.iter()
        .map(|r| {
            Ok(RetiredEditCheckout {
                id: r.get_i64(0).context("checkouts.id")?,
                project_id: r.get_i64(1).context("checkouts.project_id")?,
                checkout_path: r.get_string(2).context("checkouts.checkout_path")?,
                // `get_i64` and not `get_opt_i64`: the predicate above
                // excludes NULL, so a NULL here would be the engine
                // disagreeing with its own `WHERE` clause and an error
                // is the right answer rather than a `None` the caller
                // would compare and silently miss.
                session_id: r.get_i64(3).context("checkouts.session_id")?,
                project_slug: r.get_string(4).context("projects.slug")?,
                session_name: r.get_opt_string(5).context("vcs_sessions.name")?,
                ended_at: r.get_opt_string(6).context("vcs_sessions.ended_at")?,
            })
        })
        .collect()
}

/// `Path.resolve()` with `strict=False`, which is what upstream calls.
///
/// [`Path::canonicalize`] is the strict form and fails on a path that
/// does not exist — and the root here routinely does not, because
/// `admin checkout-gc` classifies rows pointing at reaped workspaces.
/// Upstream sets `checkout_path` from the resolved root **before**
/// testing `is_dir`, so the resolution has to survive a missing
/// directory.
///
/// So: canonicalize if that works, and otherwise normalise lexically
/// and canonicalize the longest existing prefix. The two forms differ
/// from CPython's only where a *non-existent* tail follows a symlink or
/// where a `..` crosses one, and neither is reachable from a
/// `checkouts` row today: measured 2026-11-24, **245 of 245 live
/// `checkout_path` values resolve to themselves**, none is relative,
/// and none contains `.` or `..`.
fn resolve_lenient(p: &Path) -> PathBuf {
    if let Ok(real) = p.canonicalize() {
        return real;
    }
    // Absolute first, because `resolve()` is relative to the process's
    // cwd and every live row is already absolute.
    let absolute = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let mut out = PathBuf::new();
    for c in absolute.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    // Then the longest existing prefix, so a reaped workspace under a
    // symlinked parent still resolves the parent the way CPython does.
    let mut prefix = out.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !prefix.as_os_str().is_empty() {
        if let Ok(real) = prefix.canonicalize() {
            let mut joined = real;
            for part in tail.iter().rev() {
                joined.push(part);
            }
            return joined;
        }
        match prefix.file_name() {
            Some(name) => tail.push(name.to_os_string()),
            None => break,
        }
        if !prefix.pop() {
            break;
        }
    }
    out
}

/// `classify_edit_tree(project_id, root)`.
///
/// # The three query-ordered lists are sorted and Python's are not
///
/// The tracked-file query carries no `ORDER BY`, so `stale`, `has_work`
/// and `absent` come out in whatever order SQLite's plan produces. This
/// port adds `ORDER BY pf.file_path`, and it changes *output* rather
/// than presentation: `admin checkout-gc` prints
/// `has_work[:3]`, `untracked[:3]`, `deleted_debris[:3]` and the first
/// five of [`EditTreeReport::rescuable`], and
/// `min(f['tree_blob_created'] for f in stale)` is the only one of the
/// four that does not depend on order.
///
/// Measured over the 257-pair corpus on 2026-11-24: **395 of 771
/// list-order checks** — three per pair, one per unordered list — came
/// back in an order that is not path order. So this is not a
/// theoretical divergence on a query that happens to be sorted
/// already; upstream really does print a different three.
///
/// Same shape and same decisive argument as `search files`'s missing
/// `ORDER BY` under a hardcoded `LIMIT 100` and `scan_changes`'s two
/// unordered lists: this port has two backends, so without a total key
/// the two are free to disagree about which three a truncated list
/// shows.
///
/// # `deleted_debris` is *not* sorted, and that is the opposite call
///
/// It is two concatenated ascending runs — the database pass's
/// findings in `untracked` order, then git's — and 51 of the 257 pairs
/// hold one that is therefore not in sorted order. It is reproduced
/// exactly anyway, because unlike the three above it is a *defined*
/// answer: both runs derive from [`untracked_in_tree`], which sorts, so
/// the order is a function of the inputs rather than of the query plan,
/// and both backends produce it identically. The port sorts where
/// upstream has no answer and reproduces where it has an odd one.
///
/// # `nested_checkouts` sorts as strings, not as paths
///
/// Upstream's `sorted(str(p) for p in nested)` sorts the rendered
/// strings. Sorting [`PathBuf`]s instead would compare component by
/// component, and the two orders genuinely differ: `/a.b` precedes
/// `/a/b` as a string (`.` is 0x2E, `/` is 0x2F) and follows it as a
/// path (component `a.b` against component `a`). So the set is kept
/// twice — a `BTreeSet<PathBuf>` for [`untracked_in_tree`]'s filter and
/// a sorted `Vec<String>` for the report.
///
/// # `tracked` is the INNER join, which is narrower than "active"
///
/// The query INNER joins `file_contents` and `content_blobs`, so a
/// path-only row and a row whose blob was pruned are **not** in
/// `tracked` — and therefore reach [`untracked_in_tree`] as untracked
/// members if they are on disk. That reads like an oversight and is
/// reproduced; it is also unreachable on this machine, measured
/// 2026-11-24: of 2,450 active rows, **0 have no current content and 0
/// name a hash `content_blobs` does not hold**.
///
/// # The `checkouts` scan is unfiltered on purpose
///
/// `SELECT checkout_path FROM checkouts` takes every row — every
/// project's, active or not. Both omissions are load-bearing: a nested
/// workspace belonging to another project is still not this tree's
/// content, and a nested row that was deactivated still names a
/// directory full of someone else's files. 245 live rows, 35 active.
///
/// It is also the only query here with **no** `ORDER BY`, which is
/// safe only because the answer is a set. Measured 2026-11-24 against
/// the Postgres mirror: the two engines return those 245 rows in
/// genuinely different orders — **202 of them in a different
/// position** — so this is the query that demonstrates the argument
/// the sorted lists above are justified by, rather than one more place
/// it is asserted. The `BTreeSet` is what makes the disagreement
/// invisible; printing from the query's order would have made two
/// backends print two different threes.
pub fn classify_edit_tree(
    store: &dyn Store,
    project_id: i64,
    root: &Path,
) -> Result<EditTreeReport> {
    let root = resolve_lenient(root);
    let mut report = EditTreeReport {
        checkout_path: root.to_string_lossy().into_owned(),
        stale: Vec::new(),
        has_work: Vec::new(),
        absent: Vec::new(),
        untracked: Vec::new(),
        deleted_debris: Vec::new(),
        nested_checkouts: Vec::new(),
        verdict: TreeVerdict::Clean,
        error: None,
    };
    if !root.is_dir() {
        // Upstream: "Caller's problem (admin checkout-gc deletes these
        // rows); say nothing rather than claim a verdict about no
        // tree." `has_work` is the conservative answer and the two
        // callers both branch on `error` before the verdict.
        report.verdict = TreeVerdict::HasWork;
        report.error = Some(NO_DIRECTORY.to_string());
        return Ok(report);
    }

    let rows = store
        .query(
            "SELECT pf.file_path,
                    fc.content_hash,
                    cb.created_at
               FROM project_files pf
               JOIN file_contents fc
                 ON fc.file_id = pf.id AND fc.is_current = 1
               JOIN content_blobs cb
                 ON cb.hash_sha256 = fc.content_hash
              WHERE pf.project_id = ?1 AND pf.status = 'active'
              ORDER BY pf.file_path",
            &[Value::from(project_id)],
        )
        .context("reading a project's tracked files and their blob dates")?;

    let mut tracked: BTreeSet<String> = BTreeSet::new();
    for r in &rows {
        let file_path = r.get_string(0).context("project_files.file_path")?;
        let db_hash = r.get_opt_string(1).context("file_contents.content_hash")?;
        let db_blob_created = r.get_opt_string(2).context("content_blobs.created_at")?;
        tracked.insert(file_path.clone());

        let bytes = match std::fs::read(root.join(&file_path)) {
            Ok(b) => b,
            // Python's `except OSError`, which also catches a directory
            // sitting where a file should be. Absence holds nothing.
            Err(_) => {
                report.absent.push(file_path);
                continue;
            }
        };
        // sha256 of the raw bytes, which is `ContentStore.calculate_hash`
        // and therefore the hash the DB stores. Comparing anything else
        // — a decoded string, a normalised newline — would make every
        // file look changed.
        let disk_hash = hash_bytes(&bytes);
        if Some(&disk_hash) == db_hash.as_ref() {
            continue;
        }

        let seen = blob_created(store, &disk_hash)?;
        let older = match (&seen, &db_blob_created) {
            // `if seen and r['db_blob_created'] and seen[...] < ...`.
            // Falsiness on both, so a blank date is a missing one.
            (Some(s), Some(d)) => !s.is_empty() && !d.is_empty() && s < d,
            _ => false,
        };
        let entry = TreeFileAge {
            file_path,
            tree_blob_created: seen,
            db_blob_created,
        };
        if older {
            report.stale.push(entry);
        } else {
            // Upstream: "No blob row at all is unreviewed work. A blob
            // at least as new as the DB's current one is something
            // stranger — content stored but not current, i.e. a revert
            // or a write that lost a race — and guessing is not this
            // function's job, so it counts as work and a human looks."
            report.has_work.push(entry);
        }
    }

    let (nested_paths, nested_strings) = nested_checkouts(store, &root)?;
    report.nested_checkouts = nested_strings;
    let untracked = untracked_in_tree(&root, &tracked, &nested_paths)
        .with_context(|| format!("walking {} for untracked members", root.display()))?;
    let (work, debris) = split_deletion_debris(store, project_id, &root, &untracked)?;
    report.untracked = work;
    report.deleted_debris = debris;

    report.verdict = if !report.has_work.is_empty() || !report.untracked.is_empty() {
        TreeVerdict::HasWork
    } else if !report.stale.is_empty() {
        TreeVerdict::Stale
    } else {
        TreeVerdict::Clean
    };
    Ok(report)
}

/// `content_blobs.created_at` for one hash, or `None`.
///
/// One query per differing file, which is upstream's shape and is kept.
/// `scan.rs` hoisted its loop-invariant lookup out of its loop; this
/// one is keyed on the file's own hash, so there is nothing invariant
/// to hoist and no divergence to justify. Differing files are rare in
/// practice — 9,399 `stale` plus 22 `has_work` against 11,491 absences
/// over the whole corpus.
fn blob_created(store: &dyn Store, hash: &str) -> Result<Option<String>> {
    let row = store
        .query_opt(
            "SELECT created_at FROM content_blobs WHERE hash_sha256 = ?1",
            &[Value::from(hash)],
        )
        .context("dating the blob behind a tree's bytes")?;
    match row {
        Some(r) => r.get_opt_string(0).context("content_blobs.created_at"),
        None => Ok(None),
    }
}

/// Registered checkouts strictly inside `root`, twice over.
///
/// Returns the resolved paths for [`untracked_in_tree`]'s filter and
/// the string-sorted rendering for the report. See
/// [`classify_edit_tree`] for why the two sorts are not the same sort.
///
/// `op != root and root in op.parents` is a *proper* ancestor test, and
/// `starts_with` plus an inequality is the same test: `Path::starts_with`
/// is component-wise, so it cannot match a sibling whose name merely
/// shares a prefix.
fn nested_checkouts(store: &dyn Store, root: &Path) -> Result<(BTreeSet<PathBuf>, Vec<String>)> {
    let rows = store
        .query("SELECT checkout_path FROM checkouts", &[])
        .context("listing every registered checkout")?;
    let mut paths: BTreeSet<PathBuf> = BTreeSet::new();
    let mut strings: BTreeSet<String> = BTreeSet::new();
    for r in &rows {
        // `if not raw: continue` — falsiness, so a blank path is
        // skipped like a NULL one. The subset's column is `NOT NULL`
        // and 0 live rows are blank.
        let Some(raw) = r.get_opt_string(0).context("checkouts.checkout_path")? else {
            continue;
        };
        if raw.is_empty() {
            continue;
        }
        let op = resolve_lenient(Path::new(&raw));
        if op != *root && op.starts_with(root) {
            strings.insert(op.to_string_lossy().into_owned());
            paths.insert(op);
        }
    }
    Ok((paths, strings.into_iter().collect()))
}

/// Untracked paths asked about in one statement.
const MAX_PATHS_PER_QUERY: usize = 30_000;

/// `_split_deletion_debris(project_id, root, untracked)` — returns
/// `(still_work, debris)`.
///
/// "No active `project_files` row" conflates two opposite things. A new
/// file nobody has committed is this codebase's most expensive
/// recurring loss and keeps the tree; a file that was deliberately
/// deleted and is still sitting in a tree cut before the deletion is
/// debris. The discriminator is the importer's own: if the bytes on
/// disk are the bytes recorded at the last commit that still held the
/// file, nothing was written after the deletion, so there is no work
/// here. Bytes that **differ** are a genuine edit at a deleted path and
/// stay work.
///
/// # "The last commit that still held it" is the newest real hash, not
/// the newest non-deletion row
///
/// *This read `change_type <> 'deleted'` from step 43 until step 68,
/// which is what upstream read when step 43 copied it. Upstream changed
/// the predicate and this is the port catching up; the paragraph below
/// is upstream's reasoning and the measurement is this port's.*
///
/// A deletion row carries the hash the deletion **removed** — upstream
/// writes `old_hash` into `vcs_file_states.content_hash` when it
/// records the delete — so for a path that was never committed while it
/// existed, that row is the only record of its pre-deletion bytes. That
/// is every file written with `file set`, which lands content without a
/// commit. Filtering deletions out therefore left `last_hash` NULL for
/// exactly those paths and called every one of them work, which is
/// upstream's own account of why its first attempt at this guard still
/// let six `file set` files be re-added.
///
/// So the subquery takes the newest row carrying a *real* hash, whatever
/// its `change_type`. Both sentinels are excluded because either would
/// be compared against a disk hash and could never match: `'DELETED'`
/// and the empty string.
///
/// **Measured 2026-12-12 over the live file**, the two predicates across
/// all 378 tombstoned rows:
///
/// ```text
/// tombstoned `project_files` rows                      378
/// `change_type <> 'deleted'` yields no hash             52
/// the real-hash predicate yields no hash                32
/// the two disagree                                      20
///   of those, old NULL and new a real hash              20
///   of those, both real and different                    0
///   of those, old real and new NULL                      0
/// ```
///
/// The change is one-directional today: it can only turn "no evidence,
/// so call it work" into "there is a hash to compare", never the
/// reverse. **0 of the 20 are on disk in any registered tree**, so no
/// live verdict moves — which is why `the_prune_verdict…` agreed with
/// CPython across this change rather than being the thing that found
/// it. What found it is `the_workspace_diff…`, and only because step 68
/// added the call site; see [`crate::scan_changes`].
///
/// # The tie-break, which here is Python's own
///
/// `ORDER BY vc.commit_timestamp DESC, vfs.commit_id DESC` — and the
/// second term is upstream's, not this port's, which is the opposite of
/// `intent list`'s and `checkouts::active`'s situation. `vcs_commits`
/// stamps `datetime('now')` and so has second granularity, and two
/// states of one file at one second with different hashes would
/// otherwise be resolved by the engine. Measured 2026-12-12: **0** of
/// the 378 tombstoned rows have more than one real-hash state at their
/// newest timestamp, so the term decides nothing today and is spelled
/// because upstream spells it.
///
/// # The one failure this does not swallow
///
/// Python wraps the tombstone query in `try/except` and returns
/// `(untracked, [])` on any failure, with a comment saying a diagnostic
/// that breaks the verdict is worse than a coarse verdict. The
/// fallback is the conservative half — everything is work, the tree is
/// kept — and this port keeps that direction for every *per-path*
/// failure: an unreadable file, a missing canonical checkout, a git
/// invocation that errors.
///
/// What it does not keep is swallowing a failure of the query itself.
/// That is `scan.rs`'s argument in the other direction and it holds
/// here too: the query runs **once**, before any per-path work, and
/// this function returns a `Result` the caller has to look at. A
/// `classify_edit_tree` that cannot read `project_files` has not
/// produced a coarse verdict, it has produced a verdict about nothing
/// — and unlike `scan.rs`'s case the cost is not data: the caller
/// reports an error instead of keeping a tree it would have kept
/// anyway. Narrower rather than merely different.
///
/// # Only `deleted` is a tombstone outright
///
/// *This read `status <> 'active'` until step 95, as upstream's did
/// until 2026-12-26.* `import-history` gives a path it knows only from
/// git the status `archived`. Bytes matching such a path's last commit
/// are a live file the database has not recorded yet, so they are work
/// unless [`deleted_in_history`] says the history ends in a deletion.
/// Any other status, NULL included, never supplies a debris hash.
///
/// Python asks about every archived row before it compares any bytes.
/// Here the bytes come first, because only a match can use the answer
/// and each answer may cost a `git` process.
pub fn split_deletion_debris(
    store: &dyn Store,
    project_id: i64,
    root: &Path,
    untracked: &[String],
) -> Result<(Vec<String>, Vec<String>)> {
    if untracked.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }

    // `file_path` to `(id, is it 'deleted' outright, last_hash)`.
    let mut last_held: BTreeMap<String, (i64, bool, Option<String>)> = BTreeMap::new();
    // In batches, because the SQLite this port bundles takes 32,766
    // parameters in one statement and a tree can hold more paths. The
    // Python one is built with a higher limit and asks once.
    for chunk in untracked.chunks(MAX_PATHS_PER_QUERY) {
        // `?1` is the project so the per-path placeholders can be numbered
        // from 2, which is `search.rs`'s convention for the same shape.
        let marks: Vec<String> = (2..=chunk.len() + 1).map(|i| format!("?{i}")).collect();
        let mut params: Vec<Value> = Vec::with_capacity(chunk.len() + 1);
        params.push(Value::from(project_id));
        params.extend(chunk.iter().map(|p| Value::from(p.as_str())));
        let sql = format!(
            "SELECT pf.id, pf.file_path, pf.status, (
                      SELECT vfs.content_hash
                        FROM vcs_file_states vfs
                        JOIN vcs_commits vc ON vc.id = vfs.commit_id
                       WHERE vfs.file_id = pf.id
                         AND vfs.content_hash IS NOT NULL
                         AND vfs.content_hash <> ''
                         AND vfs.content_hash <> 'DELETED'
                       ORDER BY vc.commit_timestamp DESC,
                                vfs.commit_id DESC LIMIT 1
                    ) AS last_hash
               FROM project_files pf
              WHERE pf.project_id = ?1 AND pf.status IN ('deleted', 'archived')
                AND pf.file_path IN ({})",
            marks.join(", ")
        );
        let rows = store
            .query(&sql, &params)
            .context("looking up the content a deleted path last held")?;
        for r in &rows {
            last_held.insert(
                r.get_string(1).context("project_files.file_path")?,
                (
                    r.get_i64(0).context("project_files.id")?,
                    r.get_string(2).context("project_files.status")? == "deleted",
                    r.get_opt_string(3)
                        .context("vcs_file_states.content_hash")?,
                ),
            );
        }
    }

    let mut work: Vec<String> = Vec::new();
    let mut debris: Vec<String> = Vec::new();
    for rel in untracked {
        // `if not want` — falsiness. A tombstoned row with no
        // real-hash state at all has a NULL `last_hash` and takes the
        // same branch as a path with no row at all, which is why the
        // git pass sees both. 32 of the 378 live tombstoned rows are
        // in that position, measured 2026-12-12.
        //
        // The `!h.is_empty()` arm is now reachable only through a
        // database the SQL above cannot have produced, since it
        // excludes the empty string itself. Kept rather than tidied,
        // because `if not want` is the predicate Python evaluates
        // *after* its own query and the two filters agreeing is a
        // property of the current SQL rather than of the rule — the
        // same argument `added_after_workspace_was_cut` makes about
        // its empty-`cut` branch.
        let (file_id, tombstoned, want) = match last_held.get(rel) {
            Some((id, t, Some(h))) if !h.is_empty() => (*id, *t, h),
            _ => {
                work.push(rel.clone());
                continue;
            }
        };
        match std::fs::read(root.join(rel)) {
            Ok(bytes)
                if hash_bytes(&bytes) == *want
                    && (tombstoned || deleted_in_history(store, file_id, root, rel)?) =>
            {
                debris.push(rel.clone())
            }
            _ => work.push(rel.clone()),
        }
    }

    // Second pass, over what the DB could not account for. Same
    // discriminator, asked of the other authority.
    if !work.is_empty() {
        let (still_work, git_debris) = split_git_deletion_debris(store, project_id, root, &work)?;
        work = still_work;
        debris.extend(git_debris);
    }
    Ok((work, debris))
}

/// `deleted_in_history(file_id, root, rel)`: does an `archived` path's
/// imported history end in a deletion?
///
/// `import-history` leaves such a path `archived` rather than marking it
/// `deleted`, because `materialize` unlinks `deleted` paths even when
/// `.gitignore` matches them, and a `.env` committed once and then
/// untracked would go with them.
///
/// Two questions. The newest state must be a deletion, with the commit id
/// breaking a timestamp tie. Then, because that order spans branches, a
/// path git tracks in `root` itself is live whatever another branch did.
/// `--literal-pathspecs` keeps a name holding `*` or `[` from matching
/// its neighbours.
///
/// A `git` that cannot be started answers `false`: a wrong "deleted"
/// drops an edit. A `git` that runs and fails answers `true`, which is
/// upstream's `returncode != 0` and is what a tree with no repository
/// gets. Python also gives up after 15 seconds; this does not, see the
/// README's *Known gaps*.
pub(crate) fn deleted_in_history(
    store: &dyn Store,
    file_id: i64,
    root: &Path,
    rel: &str,
) -> Result<bool> {
    let last = store
        .query_opt(
            "SELECT vfs.change_type
               FROM vcs_file_states vfs
               JOIN vcs_commits vc ON vc.id = vfs.commit_id
              WHERE vfs.file_id = ?1
              ORDER BY vc.commit_timestamp DESC, vfs.commit_id DESC
              LIMIT 1",
            &[Value::from(file_id)],
        )
        .context("reading how an archived path's history ends")?;
    let ends_deleted = match last {
        Some(r) => r
            .get_opt_string(0)
            .context("vcs_file_states.change_type")?
            .is_some_and(|c| c == "deleted"),
        None => false,
    };
    if !ends_deleted {
        return Ok(false);
    }
    Ok(Command::new("git")
        .args([
            "--literal-pathspecs",
            "ls-files",
            "--error-unmatch",
            "--",
            rel,
        ])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| !s.success()))
}

/// `_split_git_deletion_debris(project_id, root, candidates)`.
///
/// Asks git whether these untracked paths were deliberately deleted. A
/// path qualifies as debris only when all three hold in the project's
/// canonical checkout:
///
/// 1. it does not exist at `HEAD`, so it really is gone rather than
///    merely missing from `project_files`,
/// 2. some commit deleted it, and
/// 3. the content immediately before that deletion is byte-identical to
///    the tree's copy, i.e. nothing was written after the delete.
///
/// Anything else stays work. One `git log` first drops every candidate
/// no commit deleted; up to three git invocations follow for each of the
/// rest.
///
/// # Two divergences, both in the invocation rather than the rule
///
/// * **The canonical checkout is picked by `id`.** Python's `LIMIT 1`
///   carries no `ORDER BY`, so which canonical row answers is the query
///   plan's choice — and the row decides which *git history* the whole
///   pass reads, which is a wider blast radius than the usual
///   truncated-list case. `ORDER BY c.id` makes it the oldest
///   registration. Zero live projects are affected: measured
///   2026-11-24, **9 active canonical rows across 9 projects**, so no
///   project has two.
/// * **There is no 15-second timeout.** Python passes `timeout=15` and
///   turns `TimeoutExpired` into "still work" through its
///   `except SubprocessError`. [`std::process::Command`] has no
///   timeout and reproducing one means a watchdog thread per
///   invocation, up to three per candidate. Not taken, and the
///   consequence is stated rather than hidden: a hung `git` hangs the
///   classification here where upstream would have called the path
///   work after 15 seconds and moved on. The same gap already exists
///   in `tree.rs`'s `git_files`, whose Python has `timeout=30` — see
///   the README's *Known gaps*.
///
/// # Failure is not an error
///
/// Every way of failing to get an answer about a path appends it to
/// `work`, so the signature's `Result` is reserved for the one database
/// read. That is upstream's `except (OSError, SubprocessError,
/// ValueError)` arm with a wider mouth: a non-zero exit, a missing
/// `git`, a root commit with no `^` to show, and bytes that will not
/// read all take the same branch.
pub fn split_git_deletion_debris(
    store: &dyn Store,
    project_id: i64,
    root: &Path,
    candidates: &[String],
) -> Result<(Vec<String>, Vec<String>)> {
    let row = store
        .query_opt(
            "SELECT c.checkout_path
               FROM checkouts c
              WHERE c.project_id = ?1 AND c.kind = 'canonical' AND c.is_active = 1
              ORDER BY c.id
              LIMIT 1",
            &[Value::from(project_id)],
        )
        .context("resolving a project's canonical checkout")?;
    let repo = match row {
        Some(r) => match r.get_opt_string(0).context("checkouts.checkout_path")? {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            // `if not row or not row.get('checkout_path')`.
            _ => return Ok((candidates.to_vec(), Vec::new())),
        },
        None => return Ok((candidates.to_vec(), Vec::new())),
    };
    // `exists()` rather than `is_dir()`, which is Python's and is also
    // what a git *worktree* needs: its `.git` is a file.
    if !repo.join(".git").exists() {
        return Ok((candidates.to_vec(), Vec::new()));
    }

    // One log for the whole pass. A path no commit ever deleted is work
    // whether or not HEAD has it, and nearly every candidate is one.
    // `--no-renames` because a rename reads as a deletion to the
    // single-path log below, and this list may not leave one out.
    let Some(log) = git_bytes(
        &repo,
        &[
            "log",
            "--diff-filter=D",
            "--no-renames",
            "--name-only",
            "-z",
            "--format=",
        ],
    ) else {
        return Ok((candidates.to_vec(), Vec::new()));
    };
    let ever_deleted: std::collections::HashSet<&[u8]> = log.split(|b| *b == 0).collect();

    let mut work: Vec<String> = Vec::new();
    let mut debris: Vec<String> = Vec::new();
    for rel in candidates {
        if !ever_deleted.contains(rel.as_bytes()) {
            work.push(rel.clone());
            continue;
        }
        // Present at HEAD means git still tracks it; whatever this path
        // is, it is not a deletion. `cat-file -e` prints nothing, so
        // the test upstream makes is `is not None` — success, not
        // output — and an empty stdout is a *hit*.
        if git(&repo, &["cat-file", "-e", &format!("HEAD:{rel}")]).is_some() {
            work.push(rel.clone());
            continue;
        }
        let sha = match git(
            &repo,
            &["log", "--diff-filter=D", "-1", "--format=%H", "--", rel],
        ) {
            // `if not sha` — an empty answer is no deletion commit, and
            // takes the same branch as a failed invocation.
            Some(s) if !s.trim().is_empty() => s.trim().to_string(),
            _ => {
                work.push(rel.clone());
                continue;
            }
        };
        let Some(before) = git_bytes(&repo, &["show", &format!("{sha}^:{rel}")]) else {
            // A root commit has no `^`, so `git show` exits non-zero
            // and the path stays work.
            work.push(rel.clone());
            continue;
        };
        match std::fs::read(root.join(rel)) {
            Ok(on_disk) if hash_bytes(&before) == hash_bytes(&on_disk) => debris.push(rel.clone()),
            _ => work.push(rel.clone()),
        }
    }
    Ok((work, debris))
}

/// `git(*args)` — stdout as text, or `None` on any failure.
///
/// Python decodes with `'replace'` and strips. The strip is reproduced
/// at the call sites that need it rather than here, because
/// `cat-file -e`'s caller tests presence and must not be handed an
/// empty-string-means-absent value.
fn git(repo: &Path, args: &[&str]) -> Option<String> {
    git_bytes(repo, args).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The same, as bytes — Python's `binary=True`.
///
/// `git show` of a binary blob is the reason the binary form exists:
/// decoding it with `'replace'` first and hashing the result would
/// compare a lossy rendering against the file's real bytes, and every
/// binary debris candidate would read as work.
fn git_bytes(repo: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(out.stdout)
}

/// The scanner's gate, re-asked for one path.
///
/// Not used by [`classify_edit_tree`] — [`untracked_in_tree`] applies
/// the same two filters inside the walk — and present because the
/// hermetic tests need to state what the walk will and will not admit
/// without building a tree for each case. `classify_path` is step 36's
/// table and `is_ignored_path` step 39's.
#[cfg(test)]
fn would_be_tracked(rel: &str) -> bool {
    !crate::classify::is_ignored_path(rel) && crate::classify::classify_path(rel).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdb;
    use std::fs;

    /// A scratch directory named for its test, which is `scan.rs`'s
    /// convention and for its reason: `cargo test` runs these in
    /// threads of one process, so `process::id()` is shared and two
    /// tests on one root would delete each other's files.
    fn scratch(name: &str) -> PathBuf {
        crate::scratch::claim(std::env::temp_dir().join(format!(
            "tdb-edittree-{}-{}",
            std::process::id(),
            name
        )))
    }

    fn write(root: &Path, rel: &str, body: &[u8]) {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, body).unwrap();
    }

    /// The fixture's project 1 holds four active rows with current
    /// content and a blob behind it: `README.md` (`h-readme-a`, dated
    /// 2025-12-01), `src/hot.rs`, `src/live.rs`, `src/pin.rs` — the
    /// last three path-only, so the INNER join drops them — plus
    /// `src/main.rs` (`h-main`, dated 2026-06-01). `notes.md` is
    /// path-only too. So the query returns exactly `README.md` and
    /// `src/main.rs`.
    const README_BODY: &str = "distinctiveword shared\n";
    const MAIN_BODY: &str = "fn main() {}\nsecond\nthird\n";
    /// `h-main-old`, dated 2026-05-01 — older than `h-main`.
    const MAIN_OLD_BODY: &str = "fn main() {}\n";

    /// The fixture stores invented hashes (`h-main`), so a tree holding
    /// the matching *bytes* would still not match. These rows give the
    /// two readable blobs their real sha256 so a "clean" tree exists.
    fn fixture_with_real_hashes() -> crate::SqliteStore {
        let store = testdb::fixture();
        let readme = hash_bytes(README_BODY.as_bytes());
        let main = hash_bytes(MAIN_BODY.as_bytes());
        let main_old = hash_bytes(MAIN_OLD_BODY.as_bytes());
        store
            .execute_batch(&format!(
                "UPDATE content_blobs SET hash_sha256 = '{readme}' WHERE hash_sha256 = 'h-readme-a';
                 UPDATE file_contents SET content_hash = '{readme}' WHERE content_hash = 'h-readme-a';
                 UPDATE content_blobs SET hash_sha256 = '{main}' WHERE hash_sha256 = 'h-main';
                 UPDATE file_contents SET content_hash = '{main}' WHERE content_hash = 'h-main';
                 UPDATE content_blobs SET hash_sha256 = '{main_old}' WHERE hash_sha256 = 'h-main-old';
                 UPDATE file_contents SET content_hash = '{main_old}' WHERE content_hash = 'h-main-old';"
            ))
            .unwrap();
        store
    }

    #[test]
    fn a_tree_holding_exactly_the_db_is_clean() {
        let store = fixture_with_real_hashes();
        let root = scratch("clean");
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.verdict, TreeVerdict::Clean);
        assert_eq!(r.verdict.as_str(), "clean");
        assert!(r.stale.is_empty() && r.has_work.is_empty() && r.absent.is_empty());
        assert!(r.untracked.is_empty() && r.deleted_debris.is_empty());
        assert_eq!(r.error, None);
        assert_eq!(
            r.checkout_path,
            root.canonicalize().unwrap().to_string_lossy()
        );
    }

    /// The whole point of the function: an older blob is staleness, not
    /// work. `h-main-old` is dated 2026-05-01 and `h-main` 2026-06-01.
    #[test]
    fn content_the_db_has_moved_past_is_stale_and_not_work() {
        let store = fixture_with_real_hashes();
        let root = scratch("stale");
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_OLD_BODY.as_bytes());
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.verdict, TreeVerdict::Stale);
        assert_eq!(
            r.stale,
            vec![TreeFileAge {
                file_path: "src/main.rs".to_string(),
                tree_blob_created: Some("2026-05-01 00:00:00".to_string()),
                db_blob_created: Some("2026-06-01 00:00:00".to_string()),
            }]
        );
        assert!(r.has_work.is_empty());
    }

    /// Bytes no blob row holds. This is the branch that keeps a tree.
    #[test]
    fn bytes_the_database_has_never_stored_are_work() {
        let store = fixture_with_real_hashes();
        let root = scratch("work");
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", b"fn main() { todo!() }\n");
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.verdict, TreeVerdict::HasWork);
        assert_eq!(r.has_work.len(), 1);
        assert_eq!(r.has_work[0].file_path, "src/main.rs");
        assert_eq!(r.has_work[0].tree_blob_created, None, "no blob row at all");
        assert_eq!(
            r.has_work[0].db_blob_created.as_deref(),
            Some("2026-06-01 00:00:00")
        );
        assert!(r.stale.is_empty());
    }

    /// A blob that exists and is *not* older is the stranger case
    /// upstream declines to guess about: stored but not current. It
    /// counts as work, and the entry carries both dates — which is what
    /// distinguishes it from the branch above.
    #[test]
    fn a_blob_at_least_as_new_as_the_dbs_current_one_is_work_with_both_dates() {
        let store = fixture_with_real_hashes();
        let root = scratch("newer");
        // `h-readme-b` is dated 2025-12-02, the DB's `README.md` blob
        // 2025-12-01. Give the newer blob real bytes and write them.
        let body = "shared\n";
        let hash = hash_bytes(body.as_bytes());
        store
            .execute_batch(&format!(
                "UPDATE content_blobs SET hash_sha256 = '{hash}' WHERE hash_sha256 = 'h-readme-b';"
            ))
            .unwrap();
        write(&root, "README.md", body.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.verdict, TreeVerdict::HasWork);
        assert_eq!(
            r.has_work,
            vec![TreeFileAge {
                file_path: "README.md".to_string(),
                tree_blob_created: Some("2025-12-02 00:00:00".to_string()),
                db_blob_created: Some("2025-12-01 00:00:00".to_string()),
            }]
        );
    }

    /// Equal dates take the work branch, not the stale one: the test is
    /// `<`, so "at least as new" includes "the same age".
    #[test]
    fn an_equally_dated_blob_is_work_because_the_test_is_strict() {
        let store = fixture_with_real_hashes();
        let root = scratch("equal");
        let body = "shared\n";
        let hash = hash_bytes(body.as_bytes());
        store
            .execute_batch(&format!(
                "UPDATE content_blobs SET hash_sha256 = '{hash}', created_at = '2025-12-01 00:00:00'
                   WHERE hash_sha256 = 'h-readme-b';"
            ))
            .unwrap();
        write(&root, "README.md", body.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.verdict, TreeVerdict::HasWork);
        assert_eq!(r.has_work.len(), 1);
        assert_eq!(r.stale.len(), 0);
    }

    /// A missing file holds nothing, and an empty tree is `clean` —
    /// which is the `deleted-on-purpose` case upstream names as the one
    /// it gets wrong, reproduced rather than improved.
    #[test]
    fn a_file_the_tree_does_not_have_is_absent_and_an_empty_tree_is_clean() {
        let store = fixture_with_real_hashes();
        let root = scratch("absent");
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.verdict, TreeVerdict::Clean);
        // Path order, which is the port's `ORDER BY` and not SQLite's
        // plan: `README.md` before `src/main.rs`.
        assert_eq!(r.absent, vec!["README.md", "src/main.rs"]);
    }

    /// A directory sitting where a tracked file should be reads as
    /// absent, because `read` fails and Python's `except OSError`
    /// catches `IsADirectoryError`.
    #[test]
    fn a_directory_where_a_file_belongs_is_absent() {
        let store = fixture_with_real_hashes();
        let root = scratch("isadir");
        fs::create_dir_all(root.join("README.md")).unwrap();
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.absent, vec!["README.md"]);
        assert_eq!(r.verdict, TreeVerdict::Clean);
    }

    /// No tree, no verdict. `has_work` is the conservative answer and
    /// the error text is printed verbatim by `admin checkout-gc`.
    #[test]
    fn a_missing_directory_is_an_error_and_a_has_work_verdict() {
        let store = fixture_with_real_hashes();
        let root = crate::scratch::claim_absent(
            std::env::temp_dir().join("tdb-edittree-does-not-exist-at-all"),
        );
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.verdict, TreeVerdict::HasWork);
        assert_eq!(r.error.as_deref(), Some(NO_DIRECTORY));
        assert_eq!(r.error.as_deref(), Some("directory does not exist"));
        // Everything else is empty, and `checkout_path` is still set —
        // upstream fills it before the `is_dir` test.
        assert!(r.stale.is_empty() && r.has_work.is_empty() && r.absent.is_empty());
        assert!(r
            .checkout_path
            .ends_with("tdb-edittree-does-not-exist-at-all"));
    }

    /// A file the walk admits and the DB has no active row for is work,
    /// and it is what makes a verdict `has_work` without any tracked
    /// file differing at all.
    #[test]
    fn an_untracked_member_is_work_on_its_own() {
        let store = fixture_with_real_hashes();
        let root = scratch("untracked");
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "src/new.rs", b"fn new() {}\n");
        assert!(would_be_tracked("src/new.rs"));
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.verdict, TreeVerdict::HasWork);
        assert_eq!(r.untracked, vec!["src/new.rs"]);
        assert!(r.stale.is_empty() && r.has_work.is_empty());
    }

    /// The path-only rows are *not* in `tracked`, because the query
    /// INNER joins — so a path-only row that is on disk comes back as
    /// untracked work. Unreachable on live data (0 of 2,450 active rows
    /// are path-only) and reproduced.
    #[test]
    fn a_path_only_row_on_disk_reads_as_untracked_rather_than_tracked() {
        let store = fixture_with_real_hashes();
        let root = scratch("pathonly");
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        // `notes.md` is `project_files` id 2, active, with no
        // `file_contents` row at all.
        write(&root, "notes.md", b"# notes\n");
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.untracked, vec!["notes.md"]);
        assert!(!r.absent.contains(&"notes.md".to_string()));
        assert_eq!(r.verdict, TreeVerdict::HasWork);
    }

    /// Debris does not keep a tree. `gone.txt` is the fixture's
    /// tombstoned row; giving it a non-deleted commit state whose hash
    /// is the bytes on disk is the whole discriminator.
    #[test]
    fn a_deleted_path_whose_bytes_are_unchanged_is_debris_and_not_work() {
        let store = fixture_with_real_hashes();
        let root = scratch("debris");
        let body = b"was deleted on purpose\n";
        let hash = hash_bytes(body);
        store
            .execute_batch(&format!(
                "INSERT INTO content_blobs
                     (hash_sha256, content_text, content_blob, content_type,
                      file_size_bytes, created_at)
                 VALUES ('{hash}', 'was deleted on purpose' || char(10), NULL,
                         'text', 23, '2026-03-01 00:00:00');
                 INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (11, 3, 'gone.txt', 'modified', '{hash}', 23, 1);"
            ))
            .unwrap();
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "gone.txt", body);
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.deleted_debris, vec!["gone.txt"]);
        assert!(r.untracked.is_empty());
        assert_eq!(
            r.verdict,
            TreeVerdict::Clean,
            "debris is counted, not judged"
        );
    }

    /// The other half of the same discriminator: bytes that differ at a
    /// deleted path are a genuine edit and stay work.
    #[test]
    fn a_deleted_path_whose_bytes_differ_is_still_work() {
        let store = fixture_with_real_hashes();
        let root = scratch("edited-deleted");
        let committed = b"was deleted on purpose\n";
        let hash = hash_bytes(committed);
        store
            .execute_batch(&format!(
                "INSERT INTO content_blobs
                     (hash_sha256, content_text, content_blob, content_type,
                      file_size_bytes, created_at)
                 VALUES ('{hash}', 'x', NULL, 'text', 23, '2026-03-01 00:00:00');
                 INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (11, 3, 'gone.txt', 'modified', '{hash}', 23, 1);"
            ))
            .unwrap();
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "gone.txt", b"and then I edited it\n");
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.untracked, vec!["gone.txt"]);
        assert!(r.deleted_debris.is_empty());
        assert_eq!(r.verdict, TreeVerdict::HasWork);
    }

    /// The latest state carrying a real hash wins. Commit 12 is
    /// 2026-02-02 and commit 14 is 2026-02-03; the deletion at 14 must
    /// not be the hash the comparison uses.
    ///
    /// *Named `the_hash_compared_is_the_last_non_deleted_commits` until
    /// step 68, and the rename is the finding rather than tidying. The
    /// assertion was green across step 68's predicate change without a
    /// character moving, because commit 14's `content_hash` here is
    /// NULL — so what excludes it is the NULL and not the
    /// `change_type`, and the old name named the wrong reason. A
    /// deletion row that carries a hash is the case that separates the
    /// two, and no test in this file had one; see
    /// [`a_deletions_own_hash_is_what_a_file_set_path_is_compared_against`].*
    #[test]
    fn the_hash_compared_is_the_last_state_carrying_a_real_hash() {
        let store = fixture_with_real_hashes();
        let root = scratch("lastnondeleted");
        let old = b"first version\n";
        let new = b"second version\n";
        let (h_old, h_new) = (hash_bytes(old), hash_bytes(new));
        store
            .execute_batch(&format!(
                "INSERT INTO content_blobs
                     (hash_sha256, content_text, content_blob, content_type,
                      file_size_bytes, created_at)
                 VALUES ('{h_old}', 'a', NULL, 'text', 14, '2026-03-01 00:00:00'),
                        ('{h_new}', 'b', NULL, 'text', 15, '2026-03-02 00:00:00');
                 INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (11, 3, 'gone.txt', 'added',    '{h_old}', 14, 1),
                        (12, 3, 'gone.txt', 'modified', '{h_new}', 15, 1),
                        (14, 3, 'gone.txt', 'deleted',  NULL,      NULL, NULL);"
            ))
            .unwrap();
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "gone.txt", new);
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.deleted_debris, vec!["gone.txt"], "the 2026-02-02 hash");
        // And the earlier version is not debris.
        let root2 = scratch("lastnondeleted-old");
        write(&root2, "README.md", README_BODY.as_bytes());
        write(&root2, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root2, "gone.txt", old);
        let r2 = classify_edit_tree(&store, 1, &root2).unwrap();
        assert_eq!(r2.untracked, vec!["gone.txt"]);
    }

    /// The case upstream's predicate change exists for, and the only
    /// test in this file the old predicate fails.
    ///
    /// A path written with `file set` lands content without a commit,
    /// so when it is deleted the deletion row is the **first and only**
    /// `vcs_file_states` row it ever gets — and upstream writes the
    /// removed hash into that row's `content_hash`. Under
    /// `change_type <> 'deleted'` there is nothing left to select,
    /// `last_hash` is NULL, and the pre-deletion copy sitting in a
    /// stale tree is called work and re-added. Under the real-hash
    /// predicate the deletion's own hash is the thing compared.
    ///
    /// 20 of the 378 live tombstoned rows are in this shape, measured
    /// 2026-12-12 — see [`split_deletion_debris`] — and 0 of them are
    /// on disk, which is why this is generated rather than read.
    #[test]
    fn a_deletions_own_hash_is_what_a_file_set_path_is_compared_against() {
        let store = fixture_with_real_hashes();
        let root = scratch("fileset-delete");
        let body = b"landed by file set, never committed\n";
        let hash = hash_bytes(body);
        store
            .execute_batch(&format!(
                "INSERT INTO content_blobs
                     (hash_sha256, content_text, content_blob, content_type,
                      file_size_bytes, created_at)
                 VALUES ('{hash}', 'x', NULL, 'text', 36, '2026-03-01 00:00:00');
                 INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (11, 3, 'gone.txt', 'deleted', '{hash}', 36, 1);"
            ))
            .unwrap();
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "gone.txt", body);
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(
            r.deleted_debris,
            vec!["gone.txt"],
            "the deletion row's own hash is the pre-deletion content"
        );
        assert!(r.untracked.is_empty());
    }

    /// And the other half: a deletion row whose hash differs from the
    /// bytes on disk is somebody writing the file again, which stays
    /// work. Without this the predicate change could be read as
    /// "deletions are always debris".
    #[test]
    fn a_file_set_path_rewritten_after_its_deletion_is_still_work() {
        let store = fixture_with_real_hashes();
        let root = scratch("fileset-rewritten");
        let removed = b"landed by file set, never committed\n";
        let hash = hash_bytes(removed);
        store
            .execute_batch(&format!(
                "INSERT INTO content_blobs
                     (hash_sha256, content_text, content_blob, content_type,
                      file_size_bytes, created_at)
                 VALUES ('{hash}', 'x', NULL, 'text', 36, '2026-03-01 00:00:00');
                 INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (11, 3, 'gone.txt', 'deleted', '{hash}', 36, 1);"
            ))
            .unwrap();
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "gone.txt", b"and then written again\n");
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.untracked, vec!["gone.txt"]);
        assert!(r.deleted_debris.is_empty());
    }

    /// The two sentinels, which are excluded because either would be
    /// compared against a disk hash and could never match.
    ///
    /// `'DELETED'` is upstream's marker for "content not recoverable"
    /// and the empty string is the other spelling of the same thing.
    /// Both are *present* values, so `content_hash IS NOT NULL` does
    /// not reach them and the two extra conjuncts are load-bearing: a
    /// port that dropped them would select `'DELETED'`, compare it
    /// against a sha256 and call every such path work — which is the
    /// old predicate's answer arrived at by a different route, and
    /// therefore invisible to every other test here.
    #[test]
    fn neither_sentinel_is_taken_for_a_content_hash() {
        for sentinel in ["DELETED", ""] {
            let store = fixture_with_real_hashes();
            let root = scratch(&format!("sentinel-{}", sentinel.len()));
            let body = b"was deleted on purpose\n";
            let hash = hash_bytes(body);
            store
                .execute_batch(&format!(
                    "INSERT INTO content_blobs
                         (hash_sha256, content_text, content_blob, content_type,
                          file_size_bytes, created_at)
                     VALUES ('{hash}', 'x', NULL, 'text', 23, '2026-03-01 00:00:00');
                     INSERT INTO vcs_file_states
                         (commit_id, file_id, file_path, change_type, content_hash,
                          file_size, line_count)
                     VALUES (11, 3, 'gone.txt', 'added',   '{hash}',    23, 1),
                            (14, 3, 'gone.txt', 'deleted', '{sentinel}', NULL, NULL);"
                ))
                .unwrap();
            write(&root, "README.md", README_BODY.as_bytes());
            write(&root, "src/main.rs", MAIN_BODY.as_bytes());
            write(&root, "gone.txt", body);
            let r = classify_edit_tree(&store, 1, &root).unwrap();
            assert_eq!(
                r.deleted_debris,
                vec!["gone.txt"],
                "the {sentinel:?} row at commit 14 must not win over the \
                 real hash at commit 11"
            );
        }
    }

    /// A tombstoned row whose every state is `deleted` has a NULL
    /// `last_hash`, and falsiness sends it down the same branch as a
    /// path with no row at all — which is what hands it to git.
    #[test]
    fn a_tombstone_with_only_deleted_states_has_no_hash_to_compare() {
        let store = fixture_with_real_hashes();
        let root = scratch("onlydeleted");
        store
            .execute_batch(
                "INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (11, 3, 'gone.txt', 'deleted', NULL, NULL, NULL);",
            )
            .unwrap();
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "gone.txt", b"anything\n");
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.untracked, vec!["gone.txt"]);
        assert!(r.deleted_debris.is_empty());
    }

    /// An `archived` path is known only from imported git history. Bytes
    /// equal to its last commit are a live file nobody has recorded, and
    /// step 95 is the day this port stopped calling them debris.
    ///
    /// The scratch tree is no repository, so `ls-files` fails and the
    /// history alone decides the second half.
    #[test]
    fn an_archived_path_is_work_until_its_history_ends_in_a_deletion() {
        let store = fixture_with_real_hashes();
        let root = scratch("archived");
        let body = b"known only from git\n";
        let hash = hash_bytes(body);
        store
            .execute_batch(&format!(
                "UPDATE project_files SET status = 'archived' WHERE id = 3;
                 INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (11, 3, 'gone.txt', 'added', '{hash}', 20, 1);"
            ))
            .unwrap();
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "gone.txt", body);
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.untracked, vec!["gone.txt"]);
        // `Clean` here is what let gc retire the tree holding it.
        assert_eq!(r.verdict, TreeVerdict::HasWork);

        if Command::new("git").arg("--version").output().is_err() {
            eprintln!("skipping the second half: no git on PATH");
            return;
        }
        store
            .execute_batch(&format!(
                "INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (14, 3, 'gone.txt', 'deleted', '{hash}', 20, 1);"
            ))
            .unwrap();
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.deleted_debris, vec!["gone.txt"]);
        assert_eq!(r.verdict, TreeVerdict::Clean);
    }

    /// `split_deletion_debris` with nothing to do issues no query at
    /// all, which is the guard `if not untracked` and is also what
    /// keeps the `IN ()` clause — illegal SQL on both backends — from
    /// ever being built.
    #[test]
    fn an_empty_candidate_list_short_circuits_before_the_sql() {
        let store = fixture_with_real_hashes();
        let root = scratch("nocands");
        let (work, debris) = split_deletion_debris(&store, 1, &root, &[]).unwrap();
        assert!(work.is_empty() && debris.is_empty());
    }

    /// More paths than one SQLite statement takes. The debris is last, so
    /// it is found only if every batch is asked.
    #[test]
    fn more_paths_than_one_statement_holds_are_still_looked_up() {
        let store = fixture_with_real_hashes();
        let root = scratch("manypaths");
        let body = b"deleted and unchanged\n";
        let hash = hash_bytes(body);
        store
            .execute_batch(&format!(
                "UPDATE project_files SET status = 'deleted' WHERE id = 3;
                 INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (11, 3, 'gone.txt', 'added', '{hash}', 22, 1);"
            ))
            .unwrap();
        write(&root, "gone.txt", body);
        let mut cands: Vec<String> = (0..40_000).map(|i| format!("new/{i}.rs")).collect();
        cands.push("gone.txt".to_string());
        let (work, debris) = split_deletion_debris(&store, 1, &root, &cands).unwrap();
        assert_eq!(debris, vec!["gone.txt"]);
        assert_eq!(work.len(), 40_000);
    }

    /// A project with no active canonical row cannot ask git anything,
    /// and every candidate stays work. The fixture's project 1 has one
    /// `canonical` row pointing at a path that does not exist, so the
    /// `.git` test fails for the same outcome by the next branch down.
    #[test]
    fn without_a_canonical_git_repository_every_candidate_stays_work() {
        let store = fixture_with_real_hashes();
        let root = scratch("nogit");
        let cands = vec!["a.rs".to_string(), "b.rs".to_string()];
        let (work, debris) = split_git_deletion_debris(&store, 1, &root, &cands).unwrap();
        assert_eq!(work, cands, "failing toward keeping the tree");
        assert!(debris.is_empty());
        // Project 2 has no `checkouts` row at all, which is the other
        // branch and the same answer.
        let (work2, debris2) = split_git_deletion_debris(&store, 2, &root, &cands).unwrap();
        assert_eq!(work2, cands);
        assert!(debris2.is_empty());
    }

    /// Git is the second authority and this is its whole rule, over a
    /// real repository: a path absent at HEAD, deleted by a commit, and
    /// byte-identical to the content before that deletion.
    ///
    /// Three candidates and three outcomes, so one test pins all three
    /// branches against one history. `git` is in the dev shell; the
    /// test skips rather than fails without it, because a unit test
    /// that needs a subprocess is one `nix flake check` has to be able
    /// to run.
    #[test]
    fn git_calls_a_deleted_path_debris_only_when_the_bytes_match_the_delete() {
        if Command::new("git").arg("--version").output().is_err() {
            eprintln!("skipping: no git on PATH");
            return;
        }
        let store = fixture_with_real_hashes();
        let repo = scratch("gitrepo");
        let run = |args: &[&str]| {
            let out = Command::new("git")
                .args(args)
                .current_dir(&repo)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
        };
        run(&["init", "-q", "-b", "main"]);
        fs::write(repo.join("kept.rs"), b"kept\n").unwrap();
        fs::write(repo.join("dropped.rs"), b"dropped v1\n").unwrap();
        fs::write(repo.join("edited.rs"), b"edited v1\n").unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-qm", "one"]);
        fs::remove_file(repo.join("dropped.rs")).unwrap();
        fs::remove_file(repo.join("edited.rs")).unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-qm", "two"]);

        // Point the fixture's project-1 canonical row at this repo.
        let path = repo.to_string_lossy().replace('\'', "''");
        store
            .execute_batch(&format!(
                "UPDATE checkouts SET checkout_path = '{path}'
                  WHERE kind = 'canonical' AND project_id = 1;"
            ))
            .unwrap();

        let tree = scratch("gittree");
        // Still at HEAD — not a deletion however it looks from here.
        fs::write(tree.join("kept.rs"), b"kept\n").unwrap();
        // Deleted, bytes unchanged since the delete: debris.
        fs::write(tree.join("dropped.rs"), b"dropped v1\n").unwrap();
        // Deleted, then written to: a genuine edit at a deleted path.
        fs::write(tree.join("edited.rs"), b"edited v2\n").unwrap();
        // Never in git at all: no deletion commit, so work.
        fs::write(tree.join("brand-new.rs"), b"new\n").unwrap();

        let cands: Vec<String> = ["brand-new.rs", "dropped.rs", "edited.rs", "kept.rs"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (work, debris) = split_git_deletion_debris(&store, 1, &tree, &cands).unwrap();
        assert_eq!(debris, vec!["dropped.rs"]);
        assert_eq!(work, vec!["brand-new.rs", "edited.rs", "kept.rs"]);
    }

    /// `deleted_debris` is two concatenated ascending runs rather than
    /// one sorted list, which is upstream's order and is reproduced
    /// because it is *defined* — see the function's doc comment. 51 of
    /// the 257 live pairs hold one.
    #[test]
    fn debris_keeps_pythons_two_run_order_rather_than_being_sorted() {
        if Command::new("git").arg("--version").output().is_err() {
            eprintln!("skipping: no git on PATH");
            return;
        }
        let store = fixture_with_real_hashes();
        let repo = scratch("tworun-repo");
        let run = |args: &[&str]| {
            let out = Command::new("git")
                .args(args)
                .current_dir(&repo)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
        };
        run(&["init", "-q", "-b", "main"]);
        // `zz.rs` sorts last and is git's debris; `gone.txt` sorts
        // first and is the database's. A sorted answer would put
        // `gone.txt` first either way, so the pair that proves the
        // order is `gone.txt` *after* nothing and `zz.rs` after it —
        // use a middle path the DB accounts for to separate the runs.
        fs::write(repo.join("zz.rs"), b"zz v1\n").unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-qm", "one"]);
        fs::remove_file(repo.join("zz.rs")).unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-qm", "two"]);
        let path = repo.to_string_lossy().replace('\'', "''");
        let body = b"was deleted on purpose\n";
        let hash = hash_bytes(body);
        store
            .execute_batch(&format!(
                "UPDATE checkouts SET checkout_path = '{path}'
                   WHERE kind = 'canonical' AND project_id = 1;
                 INSERT INTO content_blobs
                     (hash_sha256, content_text, content_blob, content_type,
                      file_size_bytes, created_at)
                 VALUES ('{hash}', 'x', NULL, 'text', 23, '2026-03-01 00:00:00');
                 INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash,
                      file_size, line_count)
                 VALUES (11, 3, 'gone.txt', 'modified', '{hash}', 23, 1);"
            ))
            .unwrap();
        let tree = scratch("tworun-tree");
        write(&tree, "gone.txt", body);
        write(&tree, "zz.rs", b"zz v1\n");
        // `mm.rs` is neither: a plain untracked file between the two.
        write(&tree, "mm.rs", b"fn mm() {}\n");
        let cands: Vec<String> = ["gone.txt", "mm.rs", "zz.rs"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (work, debris) = split_deletion_debris(&store, 1, &tree, &cands).unwrap();
        assert_eq!(work, vec!["mm.rs"]);
        // The database run first, then git's — both ascending, the
        // concatenation not.
        assert_eq!(debris, vec!["gone.txt", "zz.rs"]);
    }

    /// A registered checkout inside the tree is another session's work,
    /// not this one's, and excluding it is what keeps a parent row
    /// prunable. The fixture's rows 2, 3 and 4 live under
    /// `edit-workspaces/alpha/`, so classifying that directory finds
    /// three.
    #[test]
    fn a_nested_checkout_is_excluded_from_the_walk_and_named_in_the_report() {
        let store = fixture_with_real_hashes();
        let parent = scratch("nested");
        // Re-point the fixture's three edit rows under this scratch
        // root so the nesting is real on disk.
        let p = parent.to_string_lossy().replace('\'', "''");
        store
            .execute_batch(&format!(
                "UPDATE checkouts SET checkout_path = '{p}/free'  WHERE id = 2;
                 UPDATE checkouts SET checkout_path = '{p}/owned' WHERE id = 3;
                 UPDATE checkouts SET checkout_path = '{p}/gone'  WHERE id = 4;"
            ))
            .unwrap();
        write(&parent, "README.md", README_BODY.as_bytes());
        write(&parent, "src/main.rs", MAIN_BODY.as_bytes());
        // Two nested trees that exist, one row that points at nothing.
        write(&parent, "free/their.rs", b"fn theirs() {}\n");
        write(&parent, "owned/also.rs", b"fn also() {}\n");
        let r = classify_edit_tree(&store, 1, &parent).unwrap();
        let real = parent.canonicalize().unwrap();
        assert_eq!(
            r.nested_checkouts,
            vec![
                format!("{}/free", real.display()),
                format!("{}/gone", real.display()),
                format!("{}/owned", real.display()),
            ],
            "every row is named, including the one pointing at no directory"
        );
        assert!(
            r.untracked.is_empty(),
            "the nested sessions' files are not this tree's work: {:?}",
            r.untracked
        );
        assert_eq!(r.verdict, TreeVerdict::Clean);
    }

    /// `root` itself is never nested in itself, which is the `op !=
    /// root` half, and a sibling sharing a name prefix is not nested
    /// either, which is what makes the test component-wise.
    #[test]
    fn the_tree_itself_and_a_prefix_sibling_are_not_nested() {
        let store = fixture_with_real_hashes();
        let base = scratch("prefix");
        let root = base.join("ws");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(base.join("ws-other")).unwrap();
        let b = base.to_string_lossy().replace('\'', "''");
        store
            .execute_batch(&format!(
                "UPDATE checkouts SET checkout_path = '{b}/ws'       WHERE id = 2;
                 UPDATE checkouts SET checkout_path = '{b}/ws-other' WHERE id = 3;"
            ))
            .unwrap();
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert!(
            r.nested_checkouts.is_empty(),
            "neither the tree nor its prefix sibling nests: {:?}",
            r.nested_checkouts
        );
    }

    /// The three unordered lists come out in path order, which is the
    /// port's `ORDER BY` rather than the query plan's choice. 395 of
    /// 771 live list-order checks differ from sorted, so this is the
    /// divergence that changes which three `checkout-gc` prints.
    #[test]
    fn the_query_ordered_lists_are_in_path_order() {
        let store = fixture_with_real_hashes();
        let root = scratch("ordered");
        // Both tracked files differ and neither has a blob: two
        // `has_work` entries, and `README.md` must precede
        // `src/main.rs`.
        write(&root, "README.md", b"changed\n");
        write(&root, "src/main.rs", b"also changed\n");
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        let paths: Vec<&str> = r.has_work.iter().map(|f| f.file_path.as_str()).collect();
        assert_eq!(paths, vec!["README.md", "src/main.rs"]);
        let mut sorted = paths.clone();
        sorted.sort_unstable();
        assert_eq!(paths, sorted);
    }

    /// `rescuable` is `has_work` then `untracked`, which is the order
    /// `checkout-gc` prints five of.
    #[test]
    fn rescuable_puts_has_work_before_untracked() {
        let store = fixture_with_real_hashes();
        let root = scratch("rescue");
        write(&root, "README.md", b"changed\n");
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "src/aaa.rs", b"fn aaa() {}\n");
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        // `src/aaa.rs` sorts before `README.md` in neither list, so a
        // merged-and-sorted answer would differ from this one.
        assert_eq!(r.rescuable(), vec!["README.md", "src/aaa.rs"]);
    }

    /// The scanner's gate is the walk's, not a second definition —
    /// debris the scanner refuses cannot be work, because no commit
    /// from that tree would have included it either.
    #[test]
    fn scanner_debris_in_the_tree_is_not_untracked_work() {
        let store = fixture_with_real_hashes();
        let root = scratch("debris-gate");
        write(&root, "README.md", README_BODY.as_bytes());
        write(&root, "src/main.rs", MAIN_BODY.as_bytes());
        write(&root, "src/.tmp.1234", b"half a write\n");
        write(&root, "__pycache__/x.pyc", b"\x00\x01");
        assert!(!would_be_tracked("src/.tmp.1234"));
        let r = classify_edit_tree(&store, 1, &root).unwrap();
        assert_eq!(r.verdict, TreeVerdict::Clean);
        assert!(r.untracked.is_empty(), "{:?}", r.untracked);
    }

    // --- the candidate query ------------------------------------------
    //
    // `testdb::fixture()` already holds the base case, and it holds it
    // because `checkouts.rs` needed the same four rows: alpha carries a
    // canonical row with no owner, an `edit` row owned by session 8
    // (ended 2026-10-07), an `edit` row owned by session 7 (live) and
    // an inactive `edit` row. So the unaugmented fixture answers with
    // exactly one candidate — row 2 — and three rows each excluded by a
    // different predicate.
    //
    // What it does not hold is a second project with a candidate, a
    // dangling `session_id`, a NULL `kind` or a tie, so the helpers
    // below add those. They add rather than rewrite: the resolver's
    // ordering assertions are a function of rows 1 to 4 and the comment
    // in `testdb.rs` says as much.

    /// The fixture plus one candidate per branch the live data cannot
    /// reach.
    ///
    /// Ids from 10 so the two sets never collide, and `checkout_at`
    /// ascending with the id so a test that means to exercise the
    /// tie-break has to build its own tie rather than stumble into one.
    fn fixture_with_candidates() -> crate::SqliteStore {
        let store = testdb::fixture();
        store
            .execute_batch(
                "INSERT INTO checkouts
                     (id, project_id, checkout_path, checkout_at,
                      is_active, kind, session_id)
                 VALUES
                   -- beta, owned by session 11 ('finished', ended
                   -- 2026-11-01): a candidate under a second slug, so
                   -- `ORDER BY p.slug` has two groups to put in order
                   -- and the `JOIN projects` has somewhere to be wrong.
                   (10, 2, '/w/beta/ended',    '2026-05-01 00:00:00', 1, 'edit',    11),
                   -- alpha, owned by a session `vcs_sessions` does not
                   -- hold: the `s.id IS NULL` arm, which is 0 of 24
                   -- live rows.
                   (11, 1, '/w/alpha/dangle',  '2026-05-02 00:00:00', 1, 'edit',   999),
                   -- Owned by session 10 ('alpha-work'), which is live.
                   (12, 1, '/w/alpha/live',    '2026-05-03 00:00:00', 1, 'edit',    10),
                   -- The four exclusions, each owned by an *ended*
                   -- session so that exactly one column disqualifies
                   -- it. A predicate this port dropped would show up as
                   -- one extra row and name itself.
                   (13, 1, '/w/alpha/scratch', '2026-05-04 00:00:00', 1, 'scratch', 11),
                   (14, 1, '/w/alpha/retired', '2026-05-05 00:00:00', 0, 'edit',    11),
                   (15, 1, '/w/alpha/noowner', '2026-05-06 00:00:00', 1, 'edit',  NULL),
                   (16, 1, '/w/alpha/nokind',  '2026-05-07 00:00:00', 1, NULL,      11);",
            )
            .unwrap();
        store
    }

    /// The whole predicate set at once: three candidates out of eleven
    /// rows, in `(slug, checkout_at DESC)` order.
    #[test]
    fn the_candidates_are_active_edit_rows_whose_owner_has_finished() {
        let store = fixture_with_candidates();
        let rows = find_retired_edit_checkouts(&store, None).unwrap();
        let ids: Vec<i64> = rows.iter().map(|c| c.id).collect();
        // alpha before beta; inside alpha, 2026-05-02 before 2026-02-01.
        assert_eq!(ids, vec![11, 2, 10], "{rows:?}");
        let paths: Vec<&str> = rows.iter().map(|c| c.checkout_path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "/w/alpha/dangle",
                "/home/t/.config/templedb/edit-workspaces/alpha/free",
                "/w/beta/ended",
            ]
        );
        let slugs: Vec<&str> = rows.iter().map(|c| c.project_slug.as_str()).collect();
        assert_eq!(slugs, vec!["alpha", "alpha", "beta"]);
        assert_eq!(
            rows.iter().map(|c| c.project_id).collect::<Vec<_>>(),
            vec![1, 1, 2]
        );
        assert_eq!(
            rows.iter().map(|c| c.session_id).collect::<Vec<_>>(),
            vec![999, 8, 11]
        );
    }

    /// Each of the four predicates, named one at a time, against the
    /// row it is the only thing excluding.
    ///
    /// The previous test would also fail if a predicate were dropped —
    /// but it would fail with a list, and this fails with a name. Both
    /// are worth having for the reason the README gives about the
    /// gate's counts: a test that says *which* rule broke is the one
    /// that gets fixed correctly.
    #[test]
    fn each_predicate_excludes_exactly_the_row_it_is_for() {
        let store = fixture_with_candidates();
        let kept: BTreeSet<String> = find_retired_edit_checkouts(&store, None)
            .unwrap()
            .into_iter()
            .map(|c| c.checkout_path)
            .collect();
        for (path, why) in [
            ("/w/alpha/live", "its session has not ended"),
            ("/w/alpha/scratch", "kind is not 'edit'"),
            ("/w/alpha/retired", "is_active is 0"),
            ("/w/alpha/noowner", "session_id is NULL"),
            // Upstream compares `kind == 'edit'` in SQL, so a NULL
            // matches no bucket rather than defaulting to one. Same
            // reasoning as `checkouts.rs`'s `kind: Option<String>`.
            ("/w/alpha/nokind", "kind is NULL, which = 'edit' is not"),
            (
                "/home/t/.config/templedb/checkouts/alpha",
                "it is the canonical tree",
            ),
        ] {
            assert!(!kept.contains(path), "{path} is a candidate but {why}");
        }
    }

    /// A `session_id` naming no `vcs_sessions` row is a candidate, and
    /// both session columns come back `None` together.
    ///
    /// The branch the live data cannot reach — 0 of 24 — and the one
    /// upstream's SQL comment argues for explicitly: a session that is
    /// gone cannot be live, `resolve()` already adopts that tree, and
    /// excluding it would make the prune blind to the rows the
    /// `checkout_roles_are_unambiguous` invariant complains about.
    #[test]
    fn a_session_id_naming_no_row_is_still_a_candidate() {
        let store = fixture_with_candidates();
        let rows = find_retired_edit_checkouts(&store, Some(1)).unwrap();
        let dangling = rows
            .iter()
            .find(|c| c.checkout_path == "/w/alpha/dangle")
            .expect("the dangling row is a candidate");
        assert_eq!(dangling.session_id, 999);
        // Both NULL, from the one LEFT JOIN that found nothing — which
        // is what makes upstream's prune print `session 'None' ended
        // None` for this row.
        assert_eq!(dangling.session_name, None);
        assert_eq!(dangling.ended_at, None);

        // And a row whose session *does* resolve carries both.
        let matched = rows
            .iter()
            .find(|c| c.id == 2)
            .expect("session 8's row is a candidate");
        assert_eq!(matched.ended_at.as_deref(), Some("2026-10-07 12:00:00"));
        // Fixture session 8 has a NULL `name`, so a matched row can
        // carry `None` here too: `session_name` being absent does not
        // identify the dangling case and `ended_at` is what does.
        assert_eq!(matched.session_name, None);
    }

    /// The project filter narrows and changes nothing else.
    #[test]
    fn the_project_filter_selects_one_projects_rows() {
        let store = fixture_with_candidates();
        let alpha = find_retired_edit_checkouts(&store, Some(1)).unwrap();
        assert_eq!(alpha.iter().map(|c| c.id).collect::<Vec<_>>(), vec![11, 2]);
        let beta = find_retired_edit_checkouts(&store, Some(2)).unwrap();
        assert_eq!(beta.iter().map(|c| c.id).collect::<Vec<_>>(), vec![10]);
        // Project 3 has no checkout rows at all, which is the state 14
        // of the 26 live projects are in.
        assert!(find_retired_edit_checkouts(&store, Some(3))
            .unwrap()
            .is_empty());
        // An id no project has: empty rather than an error, because the
        // caller resolves the slug first and reports its own miss.
        assert!(find_retired_edit_checkouts(&store, Some(404))
            .unwrap()
            .is_empty());
        // The filter is a narrowing of the unfiltered answer and not a
        // different query — concatenating the per-project answers in
        // slug order has to reproduce it.
        let all = find_retired_edit_checkouts(&store, None).unwrap();
        assert_eq!([alpha, beta].concat(), all);
    }

    /// The tie-break Python does not have: `c.id DESC` inside a
    /// `(slug, checkout_at)` group.
    ///
    /// 0 of the 238 live `edit` rows are tied, so this is the only
    /// place the divergence is exercised. `id DESC` rather than `id`,
    /// because it is breaking a `DESC` key.
    #[test]
    fn two_rows_cut_in_the_same_second_are_ordered_by_id_descending() {
        let store = fixture_with_candidates();
        store
            .execute_batch(
                "INSERT INTO checkouts
                     (id, project_id, checkout_path, checkout_at,
                      is_active, kind, session_id)
                 VALUES
                   (20, 1, '/w/alpha/tie-a', '2026-06-01 00:00:00', 1, 'edit', 11),
                   (21, 1, '/w/alpha/tie-b', '2026-06-01 00:00:00', 1, 'edit', 11);",
            )
            .unwrap();
        let rows = find_retired_edit_checkouts(&store, Some(1)).unwrap();
        assert_eq!(
            rows.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![21, 20, 11, 2],
            "the tied pair must be newest-id first and both must sort \
             above the 2026-05-02 row"
        );
    }

    /// A project with candidates but no ended session answers empty,
    /// which is the message `_prune_retired_edit_checkouts` prints
    /// instead of a list.
    #[test]
    fn a_project_whose_sessions_are_all_live_has_no_candidates() {
        let store = testdb::fixture();
        // Retire the one candidate rows 1 to 4 hold by making its owner
        // live again. Nothing else in the fixture qualifies.
        store
            .execute_batch("UPDATE vcs_sessions SET ended_at = NULL WHERE id = 8;")
            .unwrap();
        assert!(find_retired_edit_checkouts(&store, None)
            .unwrap()
            .is_empty());
    }

    /// `resolve_lenient` is a no-op on an absolute existing path, which
    /// is every live `checkout_path`, and still answers for one that
    /// does not exist.
    #[test]
    fn resolve_lenient_survives_a_directory_that_is_not_there() {
        let root = scratch("resolve");
        let real = root.canonicalize().unwrap();
        assert_eq!(resolve_lenient(&real), real);
        assert_eq!(
            resolve_lenient(&real.join("./sub/../sub")),
            real.join("sub")
        );
        let gone = real.join("reaped").join("deeper");
        assert_eq!(resolve_lenient(&gone), gone);
    }
}
