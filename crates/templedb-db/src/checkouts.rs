//! Which directory on disk a project's content lives in — the
//! checkout-role resolver, its read half and four of its five writers.
//!
//! # Why this exists, and what it repairs
//!
//! `file where` shipped on 2026-11-05 with its two mirror paths built by
//! hand: `~/.config/templedb/checkouts/<slug>/<path>` and
//! `~/.config/templedb/edit-workspaces/<slug>/<path>`. That was a
//! faithful reading of the Python command *as it was then*, and the
//! README argued at length that the second probe could never fire
//! because the real layout has a session directory in between.
//!
//! Both halves are now wrong, and the sweep is what said so. Measured
//! 2026-11-15 against the live database, `file where` differed from
//! Python on **three of its four tree-reading rows**, in two directions
//! at once:
//!
//!   * the `edit-work` line fires on Python and not here, for the 3 of
//!     26 projects that have an adoptable edit tree whose directory
//!     still exists (`templedb`, `templedb-rust`, `system_config`);
//!   * `woofsledger`'s `checkout ` line fires on Python and not here,
//!     because its canonical tree is not at the canonical path;
//!   * `nixos_anywhere_vultr_woofs/.envrc`'s `checkout ` line fires
//!     *here* and not on Python, which is the same mistake in the
//!     opposite direction — this port invented a mirror.
//!
//! Python's own comment says what changed: "The old hardcoded pair got
//! the edit workspace wrong in a way that could never match … so the
//! probe omitted the session component, `.exists()` was always False,
//! and step 4 skips missing mirrors silently." Upstream fixed the bug
//! this port had carefully reproduced, and reproduced *with* a
//! measurement — "none of the 24 project directories under that root
//! holds a file at depth 1" — which was true and said nothing about
//! whether Python still probed that root.
//!
//! That is the third time a reproduced bug has gone stale here and the
//! first time one has gone stale in a direction a measurement of the
//! *data* could not see. The lesson is narrow and worth keeping: a
//! reproduced bug needs a check against the other implementation's
//! behaviour, not against the state its behaviour happens to depend on.
//!
//! # Both roots come from the table, not from a path
//!
//! `checkouts` is the 22nd table in the mirrored subset and it arrives
//! as an ordinary reader's table: this module is the reader. Python
//! resolves both labels through `CheckoutRepository.resolve`, which
//! classifies rows by migration 113's `kind` column —
//!
//! | kind | meaning |
//! |------|---------|
//! | `canonical` | the materialised tree `publish` owns |
//! | `edit` | a writable working tree |
//! | `scratch` | throwaway; never resolved *to*, only ever named |
//!
//! — and picks one per [`Purpose`]. Live shape, measured 2026-11-15:
//! 96 of 250 rows are active, 9 `canonical` / 80 `edit` / 7 `scratch`,
//! and no row has a NULL `kind`.
//!
//! # What is deliberately *not* ported
//!
//! Every purpose is here, and the fourth is not a [`Purpose`].
//! `PURPOSE_WRITE` exists to refuse: it raises rather than handing a
//! writer the published tree. [`resolve`] answers with an `Option`, and
//! upstream's note on `NoEditCheckout` says why that shape will not do —
//! every attempt to express "there is no safe tree" as a value was
//! dropped by some call site. So it is a function of its own,
//! [`resolve_for_write`], returning a `Result`. The variant stays absent
//! so that `resolve(rows, Purpose::Write, ..)` cannot be written.
//!
//! It was held back until step 90 because "porting a refusal nothing
//! calls is how an untested branch gets trusted". Nothing calls it yet
//! (its two upstream callers are `vcs add` and `vcs commit`), but it is
//! no longer untested: `checkout_parity.rs` asks CPython.
//!
//! Python's three warnings are also not reproduced. They go to stderr,
//! where the README already records that the wording is this port's
//! own, and one of them (`_warn_if_behind`) hashes up to 200 files to
//! decide whether to print — a measurement that would be this module's
//! only reason to touch a filesystem.
//!
//! # The writers, added in step 55
//!
//! `CheckoutRepository` has five writers. Three of them were taken by
//! step 53 as part of `templedb commit <slug> <dir>`'s fifth block
//! (`update_sync_time`, `record_snapshot` and the one-file snapshot
//! delete, all in `treecommit.rs`, because `commit` is the only caller
//! that reaches them). The remaining four are here:
//!
//! | writer | statements | upstream caller |
//! |---|---|---|
//! | [`create_or_update`] | a conditional UPDATE, then an upsert | `templedb edit`, `project checkout`, `project set-repo --register` |
//! | [`clear_snapshots`] | one DELETE | `project checkout`, before it records the new ones |
//! | [`deactivate`] | one UPDATE | `admin checkout-gc`'s prune, the retire-on-session-end path |
//! | [`delete_checkout`] | one DELETE | `admin checkout-gc`'s stale sweep |
//!
//! They are **beside the reader rather than in a module of their own**,
//! which is `edittree.rs`'s arrangement and for the same reason: the
//! retirement statement in `create_or_update` exists only because of
//! the invariant [`active`] reads, and splitting the two would put the
//! writer a file away from the only thing that explains it.
//!
//! None has a caller in this port yet. That is the configuration the
//! successor tree-layer document named as this port's newest risk
//! class, and the argument for taking them anyway is the one step 54
//! acted on: the reason to hold a component back has to be a *safety*
//! reason about an incomplete transaction, and there is no incomplete
//! transaction here — each of the four is one or two statements with no
//! deferred half. The three commands that will call them (`project
//! checkout`, `admin checkout-gc`, `edit`) are each a separate step,
//! and none of them can be written until these exist.
//!
//! ## `_refuse_write` is not one of them
//!
//! The fifth writer is not a writer: it raises, so it is
//! [`NoEditCheckout`] beside [`resolve_for_write`]. `PURPOSE_WRITE` has
//! exactly two callers upstream, `vcs add` and `vcs commit`, both
//! through `cli/commands/vcs.py`'s `_has_write_tree`, and this port has
//! neither command. `templedb commit <slug> <dir>` does **not** go
//! through it, which is worth saying because that command is ported and
//! it would be the obvious guess.

use crate::clock::Clock;
use crate::session::SessionId;
use crate::store::Store;
use crate::tree::pathlib_str;
use crate::value::Value;
use anyhow::{Context, Result};

/// One `checkouts` row, at the columns resolution reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub id: i64,
    /// Absolute path to the tree. Not validated here — whether it still
    /// exists is the `is_dir` predicate's question, and the answer
    /// changes between two runs of the same command.
    pub path: String,
    /// migration 113's classification. `Option` because the column is
    /// nullable, even though no live row is NULL: Python compares it
    /// with `==`, so a NULL simply matches no bucket and falls through
    /// to the last-resort branch. Coalescing it to `scratch` here would
    /// read the same today and differ the moment a row arrived without
    /// one.
    pub kind: Option<String>,
    /// Which VCS session owns the tree, if any. 69 of the 96 active
    /// rows carry one.
    pub session_id: Option<i64>,
}

/// Which tree a caller is asking for.
///
/// Three of Python's four. The fourth refuses instead of answering, so
/// it is [`resolve_for_write`] and not a variant — see the module note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// `publish`'s materialised tree. Python's `PURPOSE_BUILD`.
    Build,
    /// A writable working tree, preferring this session's own. Python's
    /// `PURPOSE_EDIT`, and its default.
    Edit,
    /// The tree a whole-tree scanner may *record from*. Python's
    /// `PURPOSE_SCAN`.
    ///
    /// Same resolution as [`Purpose::Edit`] except that it does not
    /// **adopt**: an edit tree whose session has ended, or that never
    /// had one, is passed over for the canonical tree. The reason is
    /// upstream's and it is an incident rather than caution —
    /// `detect_changes` writes `vcs_working_state` from whatever tree it
    /// is handed and an absent file there is recorded as a *deletion*,
    /// so on 2026-10-16 a `vcs status --refresh` with no owned session
    /// adopted a four-day-old workspace and manufactured 63 deletions,
    /// one of them for a file live in production. `Edit` adopts the
    /// same tree on purpose, because for a reader a stale answer is
    /// merely stale and stranding the work in a dead session's
    /// workspace is not.
    ///
    /// Added in step 4 of the tree layer, with
    /// [`crate::working_state_staleness`] as the caller.
    Scan,
}

/// Active checkout rows for one project, newest first.
///
/// # The tie-break Python does not have
///
/// Python orders by `checkout_at DESC` alone and then takes `[0]` from
/// whichever bucket it filtered into, so a tie decides which *directory
/// a command reads* — not merely the order of a listing. This adds
/// `id DESC`.
///
/// Measured 2026-11-15: **zero** of the 96 active rows share a
/// `(project_id, checkout_at)` with another, so the tie-break selects
/// nothing today and costs no parity. It is here anyway, and the reason
/// is the one the README records under `intent list`: "stay inside the
/// deterministic window" is not a strategy, because the window is a
/// property of live data. `checkout_at` has second granularity and
/// `templedb edit` writes a row per workspace, so two agents
/// provisioning in the same second is an ordinary event rather than an
/// exotic one — and when it happens Python picks arbitrarily between
/// two trees that may hold different bytes.
///
/// # `NULLS LAST`, which is a reproduction and not a change
///
/// Added in step 87, and it closes the gap step 44 opened from one
/// query over. `checkout_at` is nullable in the mirrored subset — it is
/// the sort key and needs no `NOT NULL` — and the sort is `DESC`, which
/// is the shape the two engines answer oppositely. Measured 2026-12-24
/// over this predicate and this table, two unowned `edit` rows for one
/// project, ids 900001 dated and 900002 with no date:
///
/// ```text
/// engine                            ORDER BY                    ids
/// CPython sqlite3 3.51.2, bare      checkout_at DESC, id DESC   900001, 900002
/// CPython sqlite3 3.51.2            + NULLS LAST                900001, 900002
/// PostgreSQL 18.6, bare             checkout_at DESC, id DESC   900002, 900001
/// PostgreSQL 18.6                   + NULLS LAST                900001, 900002
/// ```
///
/// A no-op on SQLite and the fix on Postgres, which is what makes
/// spelling it a reproduction: Python runs on SQLite only, so the first
/// line *is* Python's answer and the last lands exactly on it.
///
/// **It is not the order of a listing.** [`resolve`] takes `[0]` of
/// whichever bucket it filtered into, so the row this puts first is the
/// directory a command reads. The reference was run rather than reasoned
/// about — `CheckoutRepository.resolve` over a generated database
/// holding those two rows returned the *dated* tree for all three
/// purposes — and before this clause the Postgres arm returned the other
/// one for all three. Live exposure is still **0**: 0 rows have a NULL
/// or blank `checkout_at`, re-measured 2026-12-24, and the live column
/// is `TEXT NOT NULL DEFAULT (datetime('now'))`. The seventh case table
/// in `backend_parity.rs` is what holds it, over the NULL the live
/// database cannot store.
pub fn active(store: &dyn Store, project_id: i64) -> Result<Vec<Checkout>> {
    let rows = store
        .query(
            "SELECT id, checkout_path, kind, session_id
               FROM checkouts
              WHERE project_id = ?1 AND is_active = 1
              ORDER BY checkout_at DESC NULLS LAST, id DESC",
            &[Value::from(project_id)],
        )
        .context("listing a project's checkouts")?;

    rows.iter()
        .map(|r| {
            Ok(Checkout {
                id: r.get_i64(0)?,
                path: r.get_string(1)?,
                kind: r.get_opt_string(2)?,
                session_id: r.get_opt_i64(3)?,
            })
        })
        .collect()
}

/// When the tree at `path` was cut, if the `checkouts` table knows it.
///
/// `CheckoutRepository.get_by_path(project_id, checkout_path)` reduced
/// to the one column its one caller reads. Python's projection is seven
/// columns and `_added_after_workspace_was_cut` is
/// `(row or {}).get('checkout_at')` — so the two layers Python
/// distinguishes, no row and a row with a NULL, are collapsed into one
/// `None` here, because both are `if not when: return False` two lines
/// later.
///
/// The collapse is free on the live schema and not on this port's:
/// live, the column is `TEXT NOT NULL DEFAULT (datetime('now'))` and 0
/// of the 240 rows are NULL, so only the missing-row case can arise.
/// The mirrored subset declares it nullable — it is the sort key and
/// `active()` orders on it, which needs no NOT NULL — so on Postgres
/// the second case is representable. Collapsing them is therefore a
/// decision rather than an observation, and it is the right one only
/// because the caller cannot tell them apart.
///
/// Two of the seven columns Python selects — `branch_name` and
/// `last_sync_at` — were not in the mirrored subset at all, so a
/// faithful projection here would have moved the boundary for a
/// select-and-discard. That is the sixth such case in this port and the
/// first where honouring the projection would have *cost* columns
/// rather than merely reading some twice.
///
/// It is **neither column now**, and both arrived the same way.
/// `last_sync_at` joined the subset in step 53 as `update_sync_time`'s
/// column, and `branch_name` in step 55 as [`create_or_update`]'s, so
/// `checkouts` is complete at nine of nine and the two columns that
/// completed it are both writers'. The argument above is unchanged in
/// kind, which is the point worth keeping and which has now survived
/// the sentence it was attached to twice: a column entering the subset
/// for a write is not a reason for a reader to start selecting it, and
/// this projection is still five columns.
///
/// **No `is_active` filter**, which is Python's and is load-bearing: a
/// retired checkout row still dates the tree at that path, and
/// migration 122 relied on the same thing for naming scratch trees. 31
/// of the 240 live rows are active, so filtering would discard the
/// dating evidence for 209 directories that are still on disk.
pub fn checkout_at(store: &dyn Store, project_id: i64, path: &str) -> Result<Option<String>> {
    let row = store
        .query_opt(
            "SELECT checkout_at
               FROM checkouts
              WHERE project_id = ?1 AND checkout_path = ?2",
            &[Value::from(project_id), Value::from(path)],
        )
        .context("dating a checkout by its path")?;

    // `query_opt` and no tie-break, which is the opposite call to
    // `active()`'s one screen up and for a reason rather than by
    // inattention: the live table declares
    // `UNIQUE(project_id, checkout_path)`, so this predicate matches at
    // most one row and there is no tie for a key to break. The subset
    // does not declare that constraint — the mirror's job is to carry
    // what is there — which is why this is `query_opt` rather than a
    // `query_one` that would be entitled to assume uniqueness.
    row.and_then(|r| r.get_opt_string(0).transpose())
        .transpose()
}

/// Which of `rows` a caller asking for `purpose` should use.
///
/// Pure, and that is the point: every input that is not a database row
/// is a parameter, so the branch table below is testable without a
/// filesystem, without an environment and without a session. Python's
/// version reads `os.path.isdir`, `os.environ` and two more tables from
/// inside the decision.
///
/// * `is_dir` — `os.path.isdir(checkout_path)`. Python calls this
///   `extant` and applies it to every bucket *except* the very last
///   fallback, which is `(extant(rows) or rows)[0]` — if no row's
///   directory exists it returns the newest row anyway, naming a
///   directory that is not there. Reproduced: the caller skips a mirror
///   that does not exist, so the two agree on an absent line.
/// * `session` — the session this process is in, or `None`. Python
///   calls `current_session_id()` here; see [`current_session`].
/// * `is_live` — whether a *row's* `session_id` still names an
///   unfinished session. Separate from `session` because an owned tree
///   and an abandoned tree are different answers: the first is
///   returned, the second is adoptable.
pub fn resolve<'a>(
    rows: &'a [Checkout],
    purpose: Purpose,
    session: Option<SessionId>,
    is_dir: &dyn Fn(&str) -> bool,
    is_live: &dyn Fn(i64) -> bool,
) -> Option<&'a Checkout> {
    if rows.is_empty() {
        // Python returns None here for every purpose but WRITE, which
        // refuses. 14 of the 26 live projects are in this state.
        return None;
    }
    let extant = |c: &&Checkout| is_dir(&c.path);
    let of_kind = |k: &'static str| move |c: &&Checkout| c.kind.as_deref() == Some(k);

    let canonical = || rows.iter().filter(of_kind("canonical")).find(extant);
    // Python's `(extant(rows) or rows)[0]`: the newest row whose
    // directory exists, and the newest row of any kind if none does.
    // This is the one branch a `scratch` row can win, which is why
    // `scratch` is not filtered out of `rows` on the way in.
    let newest = || rows.iter().find(extant).or_else(|| rows.first());

    match purpose {
        Purpose::Build => canonical().or_else(newest),
        // One arm for two purposes, where Python has one function with
        // a conditional in the middle of it. Not merged for brevity:
        // the two differ in exactly one step of five, and splitting
        // them would mean two copies of the other four — including the
        // owned-tree step, which is the one `PURPOSE_SCAN` depends on
        // being identical, since owning a tree is precisely what makes
        // a scanner willing to write from it.
        Purpose::Edit | Purpose::Scan => {
            // Steps 1 and 2 are `edit_tree`, which `Purpose::Scan` asks
            // not to adopt.
            //
            // 3. Every edit tree belongs to another live session, or
            //    there are none. Both fall back to the canonical tree,
            //    which is correct for a project nobody is editing and
            //    is the data-loss path [`resolve_for_write`] refuses.
            edit_tree(rows, purpose == Purpose::Edit, session, is_dir, is_live)
                .or_else(canonical)
                .or_else(newest)
        }
    }
}

/// The edit tree this caller may use, or `None` when there is not one.
///
/// The two steps [`resolve`] and [`resolve_for_write`] have in common.
/// One function because upstream has one: a writer and an editor differ
/// in what follows a `None`, and two copies of this could come to
/// disagree about which tree a commit is taken from.
fn edit_tree<'a>(
    rows: &'a [Checkout],
    adopt: bool,
    session: Option<SessionId>,
    is_dir: &dyn Fn(&str) -> bool,
    is_live: &dyn Fn(i64) -> bool,
) -> Option<&'a Checkout> {
    let edits: Vec<&Checkout> = rows
        .iter()
        .filter(|c| c.kind.as_deref() == Some("edit"))
        .filter(|c| is_dir(&c.path))
        .collect();

    // 1. A tree this session owns. Returned even if it is far behind
    //    the database: `templedb edit` reuses a workspace without
    //    re-materialising it, so an owned tree can be arbitrarily
    //    stale, and Python warns here rather than declining.
    if let Some(sid) = session {
        if let Some(mine) = edits.iter().find(|c| c.session_id == Some(sid.get())) {
            return Some(mine);
        }
    }

    // 2. A tree nobody live is using, adopted. Python warns when there
    //    is more than one and takes the newest either way, so the two
    //    arms differ only in the warning — which is stderr and is not
    //    reproduced.
    //
    //    `Purpose::Scan` skips this step and only this step. Upstream
    //    spells it `edits = []` before the same filter, which has the
    //    same effect; it is a parameter here because clearing a `Vec`
    //    the next line reads is the kind of trick that survives one
    //    refactor and not two.
    if !adopt {
        return None;
    }
    edits
        .into_iter()
        .find(|c| c.session_id.is_none_or(|s| !is_live(s)))
}

/// There is no tree this caller may write to — upstream's exception of
/// the same name.
///
/// `Display` is upstream's message to the byte, both remedies included,
/// and `checkout_parity.rs` holds it there. The wording is matched, where
/// this port's other errors are its own, because the message is the
/// whole product of a refusal: it names the command that fixes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoEditCheckout {
    /// What the message calls the project; see [`refusal_name`].
    pub project: String,
}

impl std::fmt::Display for NoEditCheckout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let p = &self.project;
        write!(
            f,
            "{p} has no edit workspace this caller may write to, so \
             there is no safe target: the trees that remain are the one \
             `publish` materialises and any belonging to a live session. \
             Committing against the published tree reverts whatever the \
             DB holds that the tree does not; writing into another \
             session's tree stages someone else's work.\n\
             \x20 Make your own:   templedb edit {p}\n\
             \x20 Or name a tree:  templedb commit {p} <dir>"
        )
    }
}

impl std::error::Error for NoEditCheckout {}

/// The tree a writer may commit from: `resolve(PURPOSE_WRITE)`.
///
/// [`Purpose::Edit`] up to the point where that falls back, and a
/// refusal from there on. The fallback hands over the published tree, or
/// failing that any row at all, and a commit reconciled against either
/// reverts what the database holds and the tree does not.
///
/// No rows is a refusal too, not a `None`. Upstream closed that hole
/// separately: such a project passed the write check, then took the
/// `repo_url` fallback and wrote into an imported source directory.
///
/// `project` is only read by the message; [`refusal_name`] produces it.
pub fn resolve_for_write<'a>(
    rows: &'a [Checkout],
    project: &str,
    session: Option<SessionId>,
    is_dir: &dyn Fn(&str) -> bool,
    is_live: &dyn Fn(i64) -> bool,
) -> std::result::Result<&'a Checkout, NoEditCheckout> {
    edit_tree(rows, true, session, is_dir, is_live).ok_or_else(|| NoEditCheckout {
        project: project.to_string(),
    })
}

/// What [`NoEditCheckout`] calls a project: its slug, or its id when
/// there is no row or the slug is empty.
///
/// Upstream's `(row or {}).get('slug') or str(project_id)`, so an empty
/// slug is falsy and takes the id as a missing project does.
pub fn refusal_name(store: &dyn Store, project_id: i64) -> Result<String> {
    let row = store
        .query_opt(
            "SELECT slug FROM projects WHERE id = ?1",
            &[Value::from(project_id)],
        )
        .context("naming a project in a refusal")?;
    let slug = row.map(|r| r.get_opt_string(0)).transpose()?.flatten();
    Ok(slug
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| project_id.to_string()))
}

/// The directory `purpose` resolves to, reproducing
/// `SyncManager.get_checkout_path`.
///
/// `None` is Python's `raise ValueError`, because that is what its one
/// caller here does with it: `file where` catches the exception and
/// `continue`s, so a project with no resolvable tree has an absent
/// mirror rather than an error.
///
/// # The `repo_url` fallback, and the guard inside it
///
/// A project with no active checkout row falls back to `repo_url`,
/// "for projects whose working directory IS the repo". 14 of the 26
/// live projects take this path. The guard is that `repo_url` is not
/// always a filesystem path — `neko-lan-host` carries
/// `templedb://neko-lan-host`, and 13 of the 26 projects have a `://`
/// in theirs — so a URL is refused rather than turned into a directory
/// that cannot exist. Reproduced including the test, which is
/// `'://' not in str(repo_url)` and therefore also rejects a path with
/// a `://` anywhere in it rather than only a scheme prefix.
///
/// An **empty** `repo_url` is refused too, because upstream's outer
/// guard is `if self.repo_url:` and `''` is falsy. Until step 89 this
/// returned `Some("")`, which joins to a path relative to the process's
/// working directory: `file where` hashed whatever file of that name was
/// there and reported it as a drifted checkout.
///
/// # The answer is respelled, and a caller depends on that
///
/// Upstream returns `Path(...)` and its callers use `str()` of it, so
/// both branches go through [`pathlib_str`]. That is not cosmetic.
/// `file where` drops the second of two purposes that share a root by
/// comparing the *strings*, and `UNIQUE(project_id, checkout_path)`
/// allows `/x` and `/x/` as two rows. Returned verbatim, those are two
/// roots and one directory gets reported twice. [`resolve`] itself
/// returns the row untouched, as upstream's does.
pub fn checkout_root(
    rows: &[Checkout],
    repo_url: Option<&str>,
    purpose: Purpose,
    session: Option<SessionId>,
    is_dir: &dyn Fn(&str) -> bool,
    is_live: &dyn Fn(i64) -> bool,
) -> Option<String> {
    if let Some(c) = resolve(rows, purpose, session, is_dir, is_live) {
        return Some(pathlib_str(&c.path));
    }
    match repo_url {
        Some(u) if !u.is_empty() && !u.contains("://") => Some(pathlib_str(u)),
        _ => None,
    }
}

/// `projects.repo_url` by id, for [`checkout_root`]'s fallback.
///
/// A query of its own rather than a field on [`Project`](crate::Project)
/// because `SyncManager` reads it the same way — `SELECT id, slug,
/// repo_url FROM projects WHERE slug = ?` — and because the fuzzy
/// matcher that produced the id does not select it.
pub fn repo_url(store: &dyn Store, project_id: i64) -> Result<Option<String>> {
    let row = store
        .query_opt(
            "SELECT repo_url FROM projects WHERE id = ?1",
            &[Value::from(project_id)],
        )
        .context("reading a project's repo_url")?;
    row.map(|r| r.get_opt_string(0))
        .transpose()
        .map(Option::flatten)
}

/// Which sessions among `ids` are still live, in one query.
///
/// Python asks per row (`_session_is_live`), which is a query inside a
/// loop; the answer is a set membership either way and the candidate
/// list is at most a few dozen rows.
///
/// A session that does not exist at all is not live, which is the same
/// answer Python's `bool(row) and row['ended_at'] is None` gives — and
/// it matters, because `vcs session prune` deletes rows whose
/// `checkouts.session_id` still names them.
pub fn live_sessions(store: &dyn Store, ids: &[i64]) -> Result<Vec<i64>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    // Built rather than bound as an array: the two dialects spell an
    // `IN` over a parameter list differently and the list is this
    // port's own integers, never user text. `i64` has no SQL-injectable
    // spelling, which is the property that makes the interpolation
    // safe rather than merely convenient.
    let list = ids
        .iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let rows = store
        .query(
            &format!(
                "SELECT id FROM vcs_sessions
                  WHERE id IN ({list}) AND ended_at IS NULL"
            ),
            &[],
        )
        .context("checking which sessions are live")?;
    rows.iter().map(|r| r.get_i64(0)).collect()
}

/// The session this process is in, for resolution only — Python's
/// `CheckoutRepository.current_session_id`.
///
/// # Why this reads `TEMPLEDB_SESSION` where [`crate::session`] refuses
///
/// `session.rs` declines the name variable on the grounds that
/// resolving it *creates*: `VcsService.get_current_session` inserts a
/// row for a name it does not find, and a port that creates session
/// rows has given up the read-only guarantee the architecture rests on.
///
/// This is a different Python function with an overlapping job and no
/// such side effect. Its docstring says so outright — "Deliberately NOT
/// `VCSService.get_current_session`, which creates a session when none
/// exists. Resolving a path must not have the side effect of opening a
/// session" — and its body is two `SELECT`s. So the name is resolvable
/// here, read-only, and declining it would make this port probe a
/// different directory from Python for any caller using the name
/// variable, which the agent wrapper this is usually run under does
/// export.
///
/// The two are not in tension: `session.rs` refuses a *write*, and this
/// accepts a *read*. Stated because the two functions are one grep
/// apart and the next reader will find the other one first.
pub fn current_session(
    store: &dyn Store,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<SessionId>> {
    if let Some(raw) = env(crate::session::SESSION_ID_ENV) {
        // Python wraps `int(sid)` in the same `try` as the query and
        // falls through to the name on a `ValueError`, so a malformed
        // id is not an error here — unlike `session::resolve`, where
        // the caller named it explicitly and deserves to be told.
        if let Ok(id) = raw.trim().parse::<i64>() {
            let row = store
                .query_opt(
                    "SELECT id FROM vcs_sessions WHERE id = ?1 AND ended_at IS NULL",
                    &[Value::from(id)],
                )
                .context("validating TEMPLEDB_SESSION_ID for checkout resolution")?;
            if let Some(r) = row {
                return Ok(Some(SessionId::from_live_row(r.get_i64(0)?)));
            }
        }
    }
    if let Some(name) = env(crate::session::SESSION_NAME_ENV) {
        // `ORDER BY started_at DESC LIMIT 1` with no tie-break, and
        // this one is left alone: `name` is unique in practice because
        // `vcs session start --name` is how rows get one, and adding a
        // tie-break would be a divergence with no measurement behind
        // it. The id branch above is what the sweep pins, so this is
        // the branch no byte diff reaches.
        let row = store
            .query_opt(
                "SELECT id FROM vcs_sessions
                  WHERE name = ?1 AND ended_at IS NULL
                  ORDER BY started_at DESC LIMIT 1",
                &[Value::from(name)],
            )
            .context("resolving TEMPLEDB_SESSION for checkout resolution")?;
        if let Some(r) = row {
            return Ok(Some(SessionId::from_live_row(r.get_i64(0)?)));
        }
    }
    Ok(None)
}

/// Which role a path implies — `CheckoutRepository.classify_path`.
///
/// # Not the other `classify_path`
///
/// This port already exports a [`crate::classify_path`], and it is a
/// different function in a different Python module:
/// `importer.scanner.classify_path` is 179 regex patterns deciding a
/// *file type*, pinned by `classify_parity.rs` over 24,757 generated
/// paths. This one is three lines deciding a *checkout role*. They
/// share a name upstream too, on a class and a module respectively, so
/// the collision is inherited rather than introduced — but a reader who
/// greps for `classify_path` finds the wrong one first, so this is
/// spelled `classify_checkout_path` here and the enum is what makes the
/// return value unmistakable.
///
/// # The rule, and the one other place it is written
///
/// Two substring tests against a path, in order, and anything
/// unrecognised is `scratch`. Upstream's docstring says why that
/// default is the conservative one: `scratch` is the role that can
/// never win resolution, so guessing `edit` for an unfamiliar path
/// "would hand it authority over commits".
///
/// Substrings and not prefixes, which matters and is reproduced: a path
/// with `/.config/templedb/checkouts/` anywhere in it classifies
/// `canonical` even if the root is somewhere else entirely, and the
/// `edit-workspaces` test runs first, so a path holding both reads as
/// `edit`. Neither is reachable from the live layout; both are what the
/// `in` operator does.
///
/// Migration 113 applied the same rule in SQL at backfill, and
/// upstream's docstring insists the two must agree — "a path classified
/// one way at backfill and the other at creation would make a tree
/// appear or vanish from resolution depending on which wrote the row
/// last". Measured 2026-11-29 over all 321 live rows: this function and
/// the stored `kind` agree on every one of them, 307 `edit`, 9
/// `canonical` and 5 `scratch`. So the invariant holds today and the
/// port is not inheriting a drift.
pub fn classify_checkout_path(checkout_path: &str) -> CheckoutKind {
    if checkout_path.contains("/.config/templedb/edit-workspaces/") {
        CheckoutKind::Edit
    } else if checkout_path.contains("/.config/templedb/checkouts/") {
        CheckoutKind::Canonical
    } else {
        CheckoutKind::Scratch
    }
}

/// The three values migration 113's `kind` column takes.
///
/// A typed enum where the column is `TEXT` and [`Checkout::kind`] is an
/// `Option<String>`, and the asymmetry is deliberate in both
/// directions. A *read* must be able to represent a value neither
/// implementation recognises — the reader's whole behaviour for a NULL
/// or an unknown string is "matches no bucket", which an enum cannot
/// hold. A *write* chooses one of exactly three, because upstream's
/// only producer of the value is `classify_path` and its two consumers
/// in [`create_or_update`] are `kind != 'edit'` and `kind ==
/// 'canonical'`. Spelling those as string compares would make the two
/// branches that decide whether a session owns a tree depend on a typo
/// nothing would catch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutKind {
    /// The materialised tree `publish` owns. At most one active per
    /// project, which the subset declares as `checkouts_one_canonical`.
    Canonical,
    /// A writable working tree. The only kind that carries an owner.
    Edit,
    /// Throwaway: never resolved *to*, only ever named explicitly.
    Scratch,
}

impl CheckoutKind {
    /// The stored string. Exactly migration 113's three values.
    pub fn as_str(self) -> &'static str {
        match self {
            CheckoutKind::Canonical => "canonical",
            CheckoutKind::Edit => "edit",
            CheckoutKind::Scratch => "scratch",
        }
    }
}

/// `CheckoutRepository.create_or_update`: record a tree on disk as one
/// this project resolves against, and hand back its id.
///
/// # Two statements, and the first one exists because of an index
///
/// The conditional UPDATE is migration 122's. `checkouts_one_canonical`
/// is a partial UNIQUE index — one active `canonical` row per project —
/// and the canonical path is derived from `$HOME`, so it changes for a
/// reason as ordinary as a relocated config dir or a different user. An
/// upsert keyed on `(project_id, checkout_path)` does not see the old
/// row at the *old* path, so it inserts, and the index aborts the whole
/// checkout. Upstream retires the others first, scoped `checkout_path
/// != ?` so a plain re-checkout of the same tree falls through to the
/// upsert untouched.
///
/// The upsert is `ON CONFLICT DO UPDATE`, and this is the one place in
/// this port where that is the *faithful* spelling rather than the
/// convenient one. Its sibling `record_snapshot` is an `INSERT OR
/// REPLACE`, which reassigns the row id, so the port spells that one as
/// DELETE + INSERT. This statement was `INSERT OR REPLACE` upstream too
/// and was changed, and upstream's comment records the damage: REPLACE
/// "silently reset last_sync_at to NULL because it isn't in the column
/// list" and "orphaned every checkout_snapshots row pointing at the old
/// checkout_id" — 41 of 103 rows with a NULL sync time and 700 orphaned
/// snapshots by 2026-09-24. So the two writers one table apart need
/// opposite spellings, and reading either from the other's shape
/// reproduces a bug.
///
/// `RETURNING id` rather than upstream's separate `SELECT`. Upstream
/// reads the id back in a second query with a comment saying why —
/// "lastrowid is unreliable for the DO UPDATE path" — which is a
/// statement about `sqlite3`'s cursor and not about the answer.
/// Postgres returns the row from either branch of an upsert, so the
/// second query would be the same read with one more round trip. The
/// *value* is identical; this is a statement-count divergence and is
/// named here because an unnamed one is the thing this project treats
/// as a defect.
///
/// # `session_id` is not resolved here, and that is a divergence
///
/// Upstream's signature defaults `session_id` to `None` and then fills
/// it from `current_session_id()` — the env-only resolver this module
/// ports as [`current_session`]. This takes the id and does not reach
/// for the environment, so a caller that passes `None` writes a row
/// owned by nobody where upstream might have written one owned by the
/// ambient session.
///
/// The reason is structural rather than a judgement: [`current_session`]
/// needs a [`Store`] and a transaction is not one, so the fallback
/// cannot be *inside* this function and still be the ported read. It
/// therefore belongs to the caller, which has both. Stated rather than
/// left to be discovered, because it is a silent difference — a row
/// with a NULL owner reads back fine and then `Purpose::Scan` declines
/// the tree, which is the 2026-10-16 incident `Purpose::Scan`'s own
/// note describes. The first command to call this has to pass
/// `current_session(store, &env)?` explicitly, and the type does not
/// force it.
///
/// Upstream's other two rules about the owner **are** here: only an
/// `edit` tree gets one (a canonical tree is shared by definition and a
/// scratch tree is never resolved to), and the `COALESCE` in the update
/// branch means re-checking out with no session does not *erase* an
/// existing owner — "an incidental materialise would orphan another
/// agent's tree".
///
/// # The write upstream cannot complete
///
/// `checkouts_one_edit_per_session` is the live table's second partial
/// UNIQUE index — one active `edit` row per `(project_id, session_id)`
/// — and nothing in `create_or_update` clears the way for it. The
/// retirement above is scoped `kind = 'canonical'`, so an `edit` row
/// for a session that already owns one at a *different* path misses the
/// `(project_id, checkout_path)` conflict target, reaches the INSERT,
/// and violates the index. Upstream raises
/// `sqlite3.IntegrityError: UNIQUE constraint failed:
/// checkouts.project_id, checkouts.session_id` and the caller sees a
/// traceback rather than a refusal.
///
/// Reachable rather than theoretical: `templedb project set-repo <slug>
/// <path>` registers whatever path it is given, and `templedb edit`
/// only avoids it because the workspace path is derived from the session
/// *name*, so one session asks for one path. Live exposure is nil:
/// 10 active edit rows and 10 distinct `(project, session)` pairs on
/// 2026-11-29, 11 and 11 on 2026-11-30, all owned on both days. Dated
/// because the numerator is what matters and it is a *collision* count
/// — it is 0 at two different table sizes, not 0 once.
///
/// **Reproduced, not fixed.** Retiring the colliding row here would be
/// a different write from upstream's on a state upstream treats as an
/// error, and this port does not get to decide that; the engine's
/// `unique constraint` failure is the faithful outcome and the test
/// `a_second_edit_tree_for_one_session_is_refused_by_the_index` asserts
/// it. Reported as an upstream finding instead.
#[allow(clippy::too_many_arguments)]
pub fn create_or_update(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    project_id: i64,
    checkout_path: &str,
    branch_name: &str,
    kind: Option<CheckoutKind>,
    session_id: Option<i64>,
) -> Result<i64> {
    // `kind = kind or self.classify_path(checkout_path)`. Written by
    // the statement and never left to the column default, which is
    // upstream's comment and is load-bearing: the live default is
    // `'scratch'` — fail-safe for rows nothing classified — and
    // resolution ignores scratch entirely, so a new checkout that did
    // not set it "would be invisible to every command that looks for a
    // tree". The subset declares no default at all, so here the same
    // omission would write a NULL, which matches no bucket either.
    let kind = kind.unwrap_or_else(|| classify_checkout_path(checkout_path));

    // Only an edit tree gets an owner. Upstream's `if kind != 'edit':
    // session_id = None` — unconditional, so an explicit id passed for
    // a canonical or scratch path is *dropped* rather than refused.
    let session_id = match kind {
        CheckoutKind::Edit => session_id,
        CheckoutKind::Canonical | CheckoutKind::Scratch => None,
    };

    if kind == CheckoutKind::Canonical {
        tx.execute(
            "UPDATE checkouts
                SET is_active = 0
              WHERE project_id = $1
                AND kind = 'canonical'
                AND is_active = 1
                AND checkout_path != $2",
            &[&project_id, &checkout_path],
        )
        .context("retiring the canonical checkout rows at other paths")?;
    }

    // `datetime('now')` upstream, the clock's instant here, for the
    // reason every timestamp in this port's writes takes it from
    // `Clock`: the write has to be pinnable from a test. No trigger
    // competes for the column — `checkouts` declares none, dumped
    // 2026-11-29 — so the value this statement supplies is the value
    // that survives.
    //
    // `checkout_at` is moved on the update branch as well as set on the
    // insert branch, which is upstream's `checkout_at =
    // excluded.checkout_at` and is not incidental: it is the sort key
    // resolution orders by, so re-registering a tree makes it the
    // newest and therefore the one `Purpose::Edit` adopts.
    let row = tx
        .query_one(
            "INSERT INTO checkouts
                 (project_id, checkout_path, branch_name, checkout_at,
                  is_active, kind, session_id)
             VALUES ($1, $2, $3, $4, 1, $5, $6)
             ON CONFLICT (project_id, checkout_path) DO UPDATE SET
                 branch_name = excluded.branch_name,
                 checkout_at = excluded.checkout_at,
                 is_active   = 1,
                 kind        = excluded.kind,
                 session_id  = COALESCE(excluded.session_id,
                                        checkouts.session_id)
          RETURNING id",
            &[
                &project_id,
                &checkout_path,
                &branch_name,
                &clock.now_timestamp(),
                &kind.as_str(),
                &session_id,
            ],
        )
        .context("recording the checkout")?;
    Ok(row.get(0))
}

/// `CheckoutRepository.deactivate`: retire a row without touching its
/// directory.
///
/// Upstream's docstring is the whole of the reasoning and it is a
/// decision rather than a mechanism: `get_by_path` does not filter on
/// `is_active`, so a retired row "keeps working for `templedb commit
/// <slug> <dir>`, and the row stays the only record that the tree was
/// ever checked out". Which is why this and [`delete_checkout`] are two
/// functions rather than one with a flag — they answer different
/// questions about the same row, and `admin checkout-gc` calls both on
/// different candidates.
///
/// Returns how many rows it retired, where upstream returns nothing.
/// Zero is the answer for an id that does not exist or is already
/// retired — not an error on either side, because the prune's candidate
/// query and the UPDATE are two statements and a row can be retired in
/// between.
pub fn deactivate(tx: &mut postgres::Transaction<'_>, checkout_id: i64) -> Result<u64> {
    tx.execute(
        "UPDATE checkouts SET is_active = 0 WHERE id = $1",
        &[&checkout_id],
    )
    .context("retiring a checkout row")
}

/// `CheckoutRepository.clear_snapshots`: drop every snapshot for one
/// checkout.
///
/// # Not the one-file delete, and the difference is the bug
///
/// `templedb commit <slug> <dir>` clears a snapshot too, and it does
/// **not** call this. It issues a raw `DELETE … WHERE checkout_id = ?
/// AND file_id = ?`, which step 53 ported inside
/// [`crate::refresh_checkout_snapshots`]. The successor tree-layer
/// document named the conflation explicitly as the trap here: porting
/// `clear_snapshots` does not give you that block, "and conflating the
/// two would delete a whole checkout's snapshot set on every commit
/// that removes one file — which is exactly the shape of the
/// false-conflict bug the `CRITICAL:` comment above block 5 exists to
/// prevent".
///
/// So the two are deliberately not one function with an
/// `Option<file_id>`. A predicate this consequential should not be
/// reachable by passing `None`.
///
/// Its real caller is `project checkout`, which clears the old
/// snapshots and then records one per file it wrote — the sequence
/// [`create_or_update`] opens.
///
/// `commit=False` upstream, which is the repository layer's "leave the
/// transaction open"; here the transaction is the parameter.
pub fn clear_snapshots(tx: &mut postgres::Transaction<'_>, checkout_id: i64) -> Result<u64> {
    tx.execute(
        "DELETE FROM checkout_snapshots WHERE checkout_id = $1",
        &[&checkout_id],
    )
    .context("clearing a checkout's snapshots")
}

/// `CheckoutRepository.delete`: remove the row, and its snapshots with
/// it.
///
/// Named `delete_checkout` rather than `delete` because the export is
/// flat — `templedb_db::delete` would say nothing about what it deletes
/// beside `commit_staged` and `mark_file`.
///
/// # The CASCADE is the live schema's and is declared here too
///
/// Upstream's docstring is "CASCADE removes snapshots", and that is
/// `checkout_snapshots.checkout_id REFERENCES checkouts(id) ON DELETE
/// CASCADE` in the live DDL. The mirrored subset declares **no** FK on
/// that column, for a reason recorded in the DDL: `file_id` on the same
/// table cannot have one (a committed deletion hard-deletes the
/// `project_files` row and leaves the snapshot behind, so an orphan is
/// a state the live database reaches and a mirror that enforced it
/// would refuse to load), and declaring one reference and not the other
/// "would read as a judgement about which reference matters".
///
/// So the cascade does not happen by itself here, and this function
/// does it with a statement. Two statements where upstream has one, in
/// the order the FK would have fired: snapshots first, then the row.
/// The alternative — adding the FK to the subset — was rejected because
/// it would change what `mirror` can load to make one writer shorter.
///
/// Returns `(snapshots, rows)`, which is what makes the cascade
/// *observable*: upstream's single statement returns nothing and the
/// snapshot count is only visible by querying afterwards.
pub fn delete_checkout(tx: &mut postgres::Transaction<'_>, checkout_id: i64) -> Result<(u64, u64)> {
    let snapshots = clear_snapshots(tx, checkout_id)?;
    let rows = tx
        .execute("DELETE FROM checkouts WHERE id = $1", &[&checkout_id])
        .context("deleting a checkout row")?;
    Ok((snapshots, rows))
}

/// One `checkouts` row at the two columns [`find_stale_checkouts`]
/// projects.
///
/// A separate type from [`Checkout`] rather than a reuse, because the
/// projections genuinely differ and the difference is not cosmetic:
/// upstream's stale sweep selects `id, checkout_path` and nothing else,
/// so there is no `kind` and no `session_id` to carry. Widening the
/// query to fill a shared struct would make the sweep select two columns
/// it never reads — and one of them, `kind`, is the column that decides
/// whether a *different* pass (the retire prune) may touch the row.
/// Keeping the types apart keeps the two passes' inputs apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleCheckout {
    /// `checkouts.id`, which is what the sweep hands to
    /// [`delete_checkout`].
    pub id: i64,
    /// The directory that is not there. Printed verbatim, one line per
    /// row, so the sequence these arrive in is output — see the
    /// `ORDER BY` note below.
    pub checkout_path: String,
}

/// `CheckoutRepository.find_stale_checkouts(project_id=None)` — rows
/// whose directory is gone.
///
/// `admin checkout-gc`'s **stale sweep**: the list `cleanup_checkouts`
/// prints and then passes to [`delete_checkout`] one id at a time. The
/// predicate is not SQL — upstream selects every row and filters in
/// Python on `Path(checkout_path).exists()` — which is why the test is a
/// parameter here, the convention [`resolve`] and
/// [`crate::working_state_staleness`] already follow in this crate.
///
/// Pass [`path_exists`] for the real thing. It is a separate function
/// rather than a default because the semantics are *measured* against
/// CPython rather than assumed; see its own note.
///
/// # The order is the planner's, and it is not `id`
///
/// Upstream's query carries **no `ORDER BY` at all**, and the order is
/// nonetheless output: `cleanup_checkouts` prints
/// `      - {checkout_path}` once per row in exactly the sequence the
/// cursor yields. So the port has to choose a spelling, and the obvious
/// guess is wrong.
///
/// `UNIQUE(project_id, checkout_path)` on the live table gives SQLite an
/// index that is *covering* for this projection — `id` is the rowid, and
/// every SQLite index carries the rowid — so the planner scans the index
/// rather than the table and the rows arrive in `(project_id,
/// checkout_path)` order. Measured 2026-11-30 against the live database
/// through CPython's own `sqlite3` (3.51.2, the module Python imports,
/// not the CLI), all **330 rows**:
///
/// ```text
/// EXPLAIN QUERY PLAN   SCAN checkouts USING COVERING INDEX
///                                     sqlite_autoindex_checkouts_1
/// implicit == ORDER BY project_id, checkout_path    True   (330/330)
/// implicit == ORDER BY id                           False
/// first 8 ids                     476 338 340 336 331 84 227 271
/// ```
///
/// The one-project form agrees by construction and was measured
/// separately: with `project_id` fixed the same index gives
/// `checkout_path` order, True for projects 1, 2 and 3 (5, 56 and 7
/// rows). So **one spelling reproduces both forms**, which is why there
/// is one `ORDER BY` here and not a branch.
///
/// `ORDER BY project_id, checkout_path` is therefore a *reproduction*,
/// in the same sense `NULLS LAST` is one in
/// [`crate::find_retired_edit_checkouts`]: it lands on what Python
/// already prints rather than imposing a new order. It is also the thing
/// that makes the two backends agree — Postgres has the same UNIQUE
/// constraint in the subset but no obligation to scan it, and an
/// unordered Postgres result set is heap order, which `UPDATE`s shuffle.
/// Both columns are `COLLATE "C"` in the subset, so the sort itself
/// cannot disagree across engines.
///
/// **This is a planner artefact and the comment says so on purpose.**
/// Nothing obliges SQLite to keep choosing that index; a schema change
/// that dropped the UNIQUE constraint, or a projection that added a
/// third column, would move the order and the two implementations would
/// part without either changing. That is a reason to pin it with a
/// measurement and re-take the measurement, not a reason to prefer an
/// order Python does not currently produce.
///
/// # `if project_id:` is a truthiness test, and `Some(0)` would differ
///
/// Upstream branches on `if project_id:`, not `is not None`, so
/// `project_id = 0` takes the **all projects** arm and sweeps every row
/// in the database. This takes `Option<i64>` and treats `Some(0)` as a
/// filter that matches nothing.
///
/// A divergence, named because this project treats a silent one as the
/// defect. It is unreachable rather than harmless: `projects.id` is an
/// `INTEGER PRIMARY KEY` and therefore a rowid alias, the live table's
/// minimum is 1 over 26 rows, and upstream's only two call sites pass
/// `project['id']` from a row it has already fetched. Reproducing the
/// truthiness instead would mean spelling "sweep everything" as a filter
/// argument, which is the more dangerous of the two readings to get
/// wrong by accident.
pub fn find_stale_checkouts(
    store: &dyn Store,
    project_id: Option<i64>,
    exists: &dyn Fn(&str) -> bool,
) -> Result<Vec<StaleCheckout>> {
    // Appended to the string rather than written as
    // `(?1 IS NULL OR project_id = ?1)`, which is
    // `find_retired_edit_checkouts`' call one module over and for its
    // reason: a nullable predicate plans worse than an absent one, and
    // here the absent form is also what lets the covering-index scan
    // above be the plan at all.
    let (filter, params): (&str, Vec<Value>) = match project_id {
        Some(pid) => ("WHERE project_id = ?1", vec![Value::from(pid)]),
        None => ("", Vec::new()),
    };
    let sql = format!(
        "SELECT id, checkout_path
           FROM checkouts
           {filter}
          ORDER BY project_id, checkout_path"
    );
    let rows = store
        .query(&sql, &params)
        .context("listing checkouts to test for a missing directory")?;

    let mut stale = Vec::new();
    for r in &rows {
        let checkout_path = r.get_string(1).context("checkouts.checkout_path")?;
        if !exists(&checkout_path) {
            stale.push(StaleCheckout {
                id: r.get_i64(0).context("checkouts.id")?,
                checkout_path,
            });
        }
    }
    Ok(stale)
}

/// CPython's `pathlib.Path(p).exists()`, which is **not**
/// `Path::new(p).exists()` for one input.
///
/// [`find_stale_checkouts`]' predicate, and the reason it is a named
/// function with a measurement attached rather than a closure at the
/// call site. Both languages `stat` and therefore agree on the cases
/// that matter: a symlink is **followed**, so a good one is present and
/// a dangling one is absent; a regular *file* counts as present, which
/// `is_dir` would not — upstream genuinely uses `exists` here while
/// [`resolve`] uses `os.path.isdir`, and conflating them would make a
/// checkout row naming a file sweepable; a path under a non-directory,
/// a missing path and an unreadable parent are all absent.
///
/// The exception is the empty string. `pathlib` normalises `''` to `'.'`
/// at construction, so **`Path('').exists()` is `True`** — it is asking
/// about the process's working directory — while Rust's `stat("")`
/// returns `ENOENT` and `Path::new("").exists()` is `false`. Measured
/// 2026-11-30 on the launcher's CPython 3.13.15, which is the
/// interpreter the `templedb` binary execs and not `PATH`'s `python3`:
///
/// ```text
/// ''                    True    str(Path('')) == '.'
/// '.'                   True
/// '/…/dir'              True
/// '/…/file'             True     a file, not a directory
/// '/…/goodlink'         True     symlink followed
/// '/…/deadlink'         False    dangling symlink
/// '/…/missing'          False
/// '/…/dir/'             True     trailing slash stripped
/// '/…//dir'             True     duplicate separators collapsed
/// '/…/file/x'           False    parent is not a directory
/// ' '                   False    a single space is a real name
/// ```
///
/// So the `''` arm is spelled out below. `checkout_path` is `TEXT NOT
/// NULL` with no `CHECK` on either schema, which makes `''` a
/// representable row and the divergence reachable in principle; live
/// exposure is **0 of 330 rows** — none is empty and none is relative,
/// measured the same day. Reproduced anyway, because the direction is
/// the bad one: Rust's answer would call the row stale and
/// `admin checkout-gc` deletes stale rows.
///
/// A relative path is left alone deliberately. Both implementations
/// resolve it against the process's working directory, so both are
/// equally wrong in the same way, and `find_stale_checkouts` has no
/// business inventing a root the reference implementation does not use.
pub fn path_exists(path: &str) -> bool {
    // `Path('')` is `PosixPath('.')`, and `pathlib` does that at
    // construction rather than at `stat` time — so this is the port of
    // the constructor, not a special case in the predicate.
    let probe = if path.is_empty() { "." } else { path };
    std::path::Path::new(probe).exists()
}

/// `sync/permissions.py`'s `is_writable`: the header's `writable` /
/// `read-only` word.
///
/// Step 70. Two predicates behind one name, and which one runs depends
/// on what the path *is*:
///
/// ```text
/// missing            False            Path(p).exists() is the first gate
/// a regular file     os.access(p, os.W_OK)
/// anything else      os.stat(p).st_mode & S_IWUSR
/// ```
///
/// # The asymmetry is upstream's, it is deliberate, and it is reproduced
///
/// A **directory** is judged by the owner's write bit and not by whether
/// *this* process can write to it. `/nix/store` is the measurement that
/// makes the difference concrete, taken 2026-12-13 on this machine:
/// mode `41775`, so `S_IWUSR` is set and `is_writable` answers **True**,
/// while `os.access('/nix/store', os.W_OK)` answers **False** because
/// the store is a read-only mount owned by root. Upstream's docstring
/// says what the bit is for — "this indicates edit mode for the
/// checkout" — and that is a question about the tree's state, which
/// `templedb edit` sets by `chmod`, rather than about this caller's
/// permissions. The two are different questions and upstream asks the
/// one it means.
///
/// A **regular file** is judged by `access(2)`, so the opposite choice,
/// and the shortcut of reading `S_IWUSR` for both branches is
/// measurably wrong rather than merely inexact. Over seven live
/// root-owned files on 2026-12-13:
///
/// ```text
/// path                mode   uid  S_IWUSR  access  is_writable
/// /etc/passwd         0644   0    True     False   False
/// /etc/group          0644   0    True     False   False
/// /etc/machine-id     0644   0    True     False   False
/// /etc/shadow         0640   0    True     False   False
/// /var/log/wtmp       0664   0    True     False   False
/// /etc/resolv.conf    0664   0    True     False   False
/// /etc/fstab          0444   0    False    False   False
/// ```
///
/// Six of the seven have the owner bit set and none of the seven is
/// writable by euid 1000. So the file branch calls `access(2)` through
/// `libc` — a declaration rather than a new dependency, since
/// `templedb-cli` already names the crate and the lock already carried
/// it — and the directory branch does not.
///
/// # Why the file branch is reachable at all
///
/// A `checkouts` row naming a regular file never wins [`resolve`],
/// whose `extant` filter is `os.path.isdir`. It can still *be* the
/// answer: when no row's path is a directory, the last-resort arm is
/// `rows.first()` with no predicate on it, and the caller's own gate is
/// `Path(p).exists()` — which a file passes. `repo_url` reaches the same
/// branch with no filter in front of it whatsoever.
///
/// # The empty string, again
///
/// [`path_exists`]' quirk one function over, and the same arm:
/// `Path('')` is `PosixPath('.')`, so `is_writable('')` asks about the
/// process's working directory and answered **True** when measured.
/// Spelled out here rather than inherited, because the `stat` this does
/// after the existence gate would be a second place for `''` to mean
/// `ENOENT` instead of `.`.
pub fn is_writable(path: &str) -> bool {
    let probe = if path.is_empty() { "." } else { path };
    // `Path(p).exists()` — the one gate both branches are behind, and a
    // following `stat` rather than an `lstat`, so a good symlink is
    // judged by its target and a dangling one is `False` here.
    let meta = match std::fs::metadata(probe) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if meta.is_file() {
        return access_w_ok(probe);
    }
    use std::os::unix::fs::PermissionsExt as _;
    // `stat.S_IWUSR`. Python reads `os.stat(path).st_mode`, which is the
    // same `stat` as above; one call here rather than two, which differs
    // only if the mode changes between them.
    meta.permissions().mode() & 0o200 != 0
}

/// `os.access(path, os.W_OK)`, for [`is_writable`]'s file branch.
///
/// `std::fs` has no equivalent: `Permissions::readonly` is "no write bit
/// anywhere", which is neither of the two predicates upstream uses. The
/// alternative to the syscall was opening the file for writing, which
/// answers the same question for a regular file and is a side effect on
/// anything else — and this branch is reached for regular files only
/// because [`is_writable`] has already asked.
///
/// Real uid, not effective, which is `access(2)`'s documented behaviour
/// and `os.access`'s too. The two are the same number under every way
/// this port is run; naming it is what makes that an observation rather
/// than an assumption.
fn access_w_ok(path: &str) -> bool {
    let Ok(c) = std::ffi::CString::new(path) else {
        // An interior NUL cannot be passed to `access(2)`. CPython
        // raises `ValueError` here rather than returning False, so this
        // is a divergence — and it is the one upstream cannot be
        // reproduced on, because the exception propagates out of
        // `vcs status` as an INTERNAL_ERROR exit. `checkout_path` is
        // `TEXT NOT NULL` on both schemas, so a NUL is representable in
        // principle; live exposure is **0 of the 42 rows** the table
        // held on 2026-12-13. (`path_exists`' survey said 330 on
        // 2026-11-30 and the table has been pruned since — recounted
        // rather than reused, because a number taken from a neighbouring
        // comment is a number nothing measured.)
        return false;
    };
    // SAFETY: `c` is a NUL-terminated C string that outlives the call,
    // and `access` neither retains the pointer nor writes through it.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

/// One `edit_sessions` row — `SyncManager.get_edit_session`.
///
/// Only [`EditSession::started_at`] reaches the checkout header, and the
/// other three fields are carried for the reason
/// [`crate::status::ActiveMerge::auto_merged_count`] is: upstream's
/// `SELECT` names them, so they reach `vcs status --json` even though
/// `_human` prints none of them, and dropping a field on the grounds
/// that the human renderer ignores it is the silent divergence this
/// project treats as a defect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditSession {
    pub id: i64,
    /// `TEXT NOT NULL` live, with a `datetime('now')` default the subset
    /// does not carry.
    pub started_at: String,
    pub hostname: Option<String>,
    pub pid: Option<i64>,
    pub reason: Option<String>,
}

/// The project's edit session, if it has one.
///
/// Step 70, and the 27th mirrored table comes with it.
///
/// # Not a `vcs_sessions` row, and the names are the whole trap
///
/// `edit_sessions` and `vcs_sessions` are two tables, two notions of
/// "session", and `vcs status` reads both in the same five lines. The
/// `Session: #12 (name)` line is a **`vcs_sessions`** row, resolved
/// through [`current_session`] / [`crate::session`]; this is the row
/// `templedb edit` writes to say the tree is in edit mode, it has no
/// author and no name, and it is per *project* rather than per caller.
/// They are not joined anywhere and a row of either kind can exist
/// without one of the other.
///
/// # No `ORDER BY`, and that is safe rather than overlooked
///
/// Upstream's query has none and takes `fetchone()`. The live table
/// declares `UNIQUE(project_id)` — "Only one edit session per project",
/// in its own comment — so the filter selects at most one row and there
/// is nothing for an order to decide. The subset's DDL carries the
/// constraint for exactly this reason; see the table's comment there.
/// This is the inverse of step 69's merge ordering, where upstream's
/// order inside a tie *was* unspecified and this port had to declare a
/// tie-break.
///
/// # Live exposure is zero
///
/// `edit_sessions` holds **0 rows** on 2026-12-13, so every claim about
/// this read is evidenced by generated rows on both engines and by
/// nothing that reads this machine. Two counts of that shape in two
/// days, `vcs_merges` being the other; *Known gaps* carries both.
pub fn edit_session(store: &dyn Store, project_id: i64) -> Result<Option<EditSession>> {
    let row = store
        .query_opt(
            "SELECT id, started_at, hostname, pid, reason
               FROM edit_sessions
              WHERE project_id = ?1",
            &[Value::from(project_id)],
        )
        .context("reading the project's edit session")?;
    match row {
        None => Ok(None),
        Some(r) => Ok(Some(EditSession {
            id: r.get_i64(0).context("edit_sessions.id")?,
            started_at: r.get_string(1).context("edit_sessions.started_at")?,
            hostname: r.get_opt_string(2).context("edit_sessions.hostname")?,
            pid: r.get_opt_i64(3).context("edit_sessions.pid")?,
            reason: r.get_opt_string(4).context("edit_sessions.reason")?,
        })),
    }
}

/// How many `checkout_snapshots` rows point at a `checkouts` row that is
/// no longer there.
///
/// `cleanup_checkouts`' last pass, and the one that **runs even when no
/// checkout was stale** — upstream's own comment says why: "the debris
/// below outlives the rows that created it". It is the residue of
/// [`create_or_update`]'s former `INSERT OR REPLACE`, which deleted and
/// reinserted the row under a new id and left every snapshot pointing at
/// the old one; 700 such rows had accumulated by 2026-09-24.
///
/// # Two spellings of one predicate, and they agree only by schema
///
/// Upstream counts with a `LEFT JOIN … WHERE c.id IS NULL` and deletes
/// with `WHERE checkout_id NOT IN (SELECT id FROM checkouts)`
/// ([`prune_orphaned_snapshots`]). Those are not the same predicate in
/// general: a row with a NULL `checkout_id` matches no `checkouts` row,
/// so the `LEFT JOIN` form **counts** it, while `NOT IN` evaluates to
/// NULL against it and the DELETE **skips** it. The command would then
/// print "Pruned N" having removed fewer than N, and report the same N
/// on every later run forever.
///
/// Checked rather than reasoned about: the live column is
/// `checkout_id INTEGER NOT NULL REFERENCES checkouts(id) ON DELETE
/// CASCADE` and the mirrored subset declares it `NOT NULL` too, so the
/// NULL that would separate the two spellings cannot exist and the bug
/// is not reachable. Both are ported as written — the count as a
/// `LEFT JOIN`, the DELETE as `NOT IN` — because making them one
/// spelling here would quietly repair a difference that is upstream's to
/// keep or close, and the thing worth recording is that the agreement
/// rests on a `NOT NULL` one table over rather than on the two queries
/// meaning the same thing.
///
/// Live answer **0** on 2026-11-30, against 135,679 snapshot rows and
/// 330 checkouts. The 700 are gone; this pass is a no-op upstream today.
pub fn orphaned_snapshots(store: &dyn Store) -> Result<i64> {
    let row = store
        .query_opt(
            "SELECT COUNT(*) AS n
               FROM checkout_snapshots s
          LEFT JOIN checkouts c ON c.id = s.checkout_id
              WHERE c.id IS NULL",
            &[],
        )
        .context("counting snapshots whose checkout is gone")?;
    // An aggregate with no `GROUP BY` yields exactly one row on both
    // engines, so the `None` arm is unreachable — answered with 0 rather
    // than an error for `last_scan`'s reason one module over: upstream's
    // own `(orphans or {}).get('n', 0)` chooses 0 for the same
    // impossible case, and an error here would be this port inventing a
    // failure Python does not have.
    match row {
        Some(r) => r.get_i64(0).context("orphaned snapshot count"),
        None => Ok(0),
    }
}

/// Delete the rows [`orphaned_snapshots`] counts.
///
/// `NOT IN` rather than the count's `LEFT JOIN`, which is upstream's
/// asymmetry reproduced; see [`orphaned_snapshots`] for why the two
/// agree and on what.
///
/// Returns the row count, where upstream returns nothing and prints the
/// number it counted *before* the DELETE instead. That is the second
/// half of the same hazard: the count and the delete are two statements,
/// so a `checkouts` row deleted in between makes upstream's printed
/// figure a prediction rather than a report. Handing back what the
/// statement actually did lets a caller print the truth — a divergence
/// available to the command, not taken by this function.
pub fn prune_orphaned_snapshots(tx: &mut postgres::Transaction<'_>) -> Result<u64> {
    tx.execute(
        "DELETE FROM checkout_snapshots
           WHERE checkout_id NOT IN (SELECT id FROM checkouts)",
        &[],
    )
    .context("pruning snapshots whose checkout is gone")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdb;

    fn c(id: i64, path: &str, kind: &str, session: Option<i64>) -> Checkout {
        Checkout {
            id,
            path: path.to_string(),
            kind: Some(kind.to_string()),
            session_id: session,
        }
    }

    /// Every directory exists and no session is live: the common
    /// fixture for the branch table.
    fn all_dirs(_: &str) -> bool {
        true
    }
    fn none_live(_: i64) -> bool {
        false
    }

    #[test]
    fn build_prefers_the_canonical_tree_over_a_newer_edit_one() {
        // Newest first, which is the order `active` returns.
        let rows = vec![
            c(3, "/edit/new", "edit", None),
            c(2, "/canon", "canonical", None),
            c(1, "/scratch", "scratch", None),
        ];
        let got = resolve(&rows, Purpose::Build, None, &all_dirs, &none_live).unwrap();
        assert_eq!(got.path, "/canon");
    }

    /// No canonical row at all — a project that has only ever been
    /// edited. Python falls through rather than failing, because
    /// publishing is how a canonical tree comes to exist.
    #[test]
    fn build_falls_back_to_the_newest_extant_row() {
        let rows = vec![
            c(2, "/edit/new", "edit", None),
            c(1, "/edit/old", "edit", None),
        ];
        let got = resolve(&rows, Purpose::Build, None, &all_dirs, &none_live).unwrap();
        assert_eq!(got.path, "/edit/new");
    }

    /// The last-resort branch returns a row whose directory does not
    /// exist, which is Python's `(extant(rows) or rows)[0]`. The caller
    /// then finds nothing there and skips the mirror, so reproducing
    /// the pointless answer is what makes the two agree.
    #[test]
    fn build_returns_a_missing_directory_rather_than_nothing() {
        let rows = vec![c(1, "/gone", "canonical", None)];
        let got = resolve(&rows, Purpose::Build, None, &|_| false, &none_live).unwrap();
        assert_eq!(got.path, "/gone");
    }

    /// A `scratch` row is never resolved *to* by name — but it does win
    /// the last-resort branch, which is the one place its path can be
    /// handed out.
    #[test]
    fn scratch_wins_only_the_last_resort_branch() {
        let rows = vec![c(1, "/scratch", "scratch", None)];
        assert_eq!(
            resolve(&rows, Purpose::Edit, None, &all_dirs, &none_live)
                .unwrap()
                .path,
            "/scratch"
        );
        // With a canonical tree present, the scratch row loses.
        let rows = vec![
            c(2, "/scratch", "scratch", None),
            c(1, "/canon", "canonical", None),
        ];
        assert_eq!(
            resolve(&rows, Purpose::Edit, None, &all_dirs, &none_live)
                .unwrap()
                .path,
            "/canon"
        );
    }

    /// Step 1: this session's own tree outranks a newer unowned one.
    #[test]
    fn edit_prefers_the_tree_this_session_owns() {
        let rows = vec![
            c(3, "/edit/someone-else", "edit", None),
            c(2, "/edit/mine", "edit", Some(77)),
            c(1, "/canon", "canonical", None),
        ];
        let mine = SessionId::in_test(77);
        assert_eq!(
            resolve(&rows, Purpose::Edit, Some(mine), &all_dirs, &none_live)
                .unwrap()
                .path,
            "/edit/mine"
        );
        // With no session the same rows adopt the newest unowned tree.
        assert_eq!(
            resolve(&rows, Purpose::Edit, None, &all_dirs, &none_live)
                .unwrap()
                .path,
            "/edit/someone-else"
        );
    }

    /// Step 2: a tree whose session has ended is adoptable; one whose
    /// session is live is not, and resolution falls past it to the
    /// canonical tree.
    #[test]
    fn edit_adopts_an_abandoned_tree_and_not_a_live_one() {
        let rows = vec![
            c(2, "/edit/busy", "edit", Some(5)),
            c(1, "/canon", "canonical", None),
        ];
        // 5 is live: not adoptable, so the canonical tree answers.
        let live5 = |s: i64| s == 5;
        assert_eq!(
            resolve(&rows, Purpose::Edit, None, &all_dirs, &live5)
                .unwrap()
                .path,
            "/canon"
        );
        // 5 has ended: adopted.
        assert_eq!(
            resolve(&rows, Purpose::Edit, None, &all_dirs, &none_live)
                .unwrap()
                .path,
            "/edit/busy"
        );
    }

    /// An edit tree whose directory is gone is not a candidate at all.
    /// This is the half that was failing in the live comparison: 26 of
    /// `bza`'s 80 edit rows are active and none of their directories
    /// survives, so Python prints no `edit-work` line for it.
    #[test]
    fn edit_ignores_a_row_whose_directory_is_gone() {
        let rows = vec![
            c(2, "/edit/pruned", "edit", None),
            c(1, "/canon", "canonical", None),
        ];
        let only_canon = |p: &str| p == "/canon";
        assert_eq!(
            resolve(&rows, Purpose::Edit, None, &only_canon, &none_live)
                .unwrap()
                .path,
            "/canon"
        );
    }

    /// A NULL `kind` matches no bucket. No live row has one; the column
    /// is nullable, so both implementations are reachable in principle
    /// and they agree — it falls to the last-resort branch.
    #[test]
    fn a_null_kind_matches_no_bucket() {
        let rows = vec![Checkout {
            id: 1,
            path: "/unclassified".to_string(),
            kind: None,
            session_id: None,
        }];
        assert_eq!(
            resolve(&rows, Purpose::Edit, None, &all_dirs, &none_live)
                .unwrap()
                .path,
            "/unclassified"
        );
        assert_eq!(
            resolve(&rows, Purpose::Build, None, &all_dirs, &none_live)
                .unwrap()
                .path,
            "/unclassified"
        );
    }

    #[test]
    fn no_rows_resolves_to_nothing() {
        assert!(resolve(&[], Purpose::Edit, None, &all_dirs, &none_live).is_none());
        assert!(resolve(&[], Purpose::Build, None, &all_dirs, &none_live).is_none());
        assert!(resolve(&[], Purpose::Scan, None, &all_dirs, &none_live).is_none());
    }

    /// `Purpose::Scan` declines to adopt, and the canonical tree is
    /// where it lands instead.
    ///
    /// Three rows and four assertions, because the claim is a
    /// *difference* and a test of `Scan` alone could pass against a
    /// purpose that never resolved to an edit tree at all. The same
    /// rows, the same session argument, and only the purpose changing.
    #[test]
    fn scan_refuses_the_tree_edit_would_adopt() {
        let rows = vec![
            c(3, "/edit/abandoned", "edit", None),
            c(2, "/canon", "canonical", None),
        ];
        // `Edit` adopts: a dead session's workspace must stay reachable
        // or the work in it is stranded.
        assert_eq!(
            resolve(&rows, Purpose::Edit, None, &all_dirs, &none_live)
                .unwrap()
                .path,
            "/edit/abandoned"
        );
        // `Scan` does not, because `detect_changes` would record every
        // absent file as a deletion.
        assert_eq!(
            resolve(&rows, Purpose::Scan, None, &all_dirs, &none_live)
                .unwrap()
                .path,
            "/canon"
        );

        // An owner whose session has *ended* is the same case — the
        // disjunction is "no owner or a dead one", and 22 of the 24
        // live owned rows are the other side of it.
        let owned = vec![
            c(3, "/edit/ended", "edit", Some(5)),
            c(2, "/canon", "canonical", None),
        ];
        assert_eq!(
            resolve(&owned, Purpose::Scan, None, &all_dirs, &none_live)
                .unwrap()
                .path,
            "/canon"
        );
        // And a *live* owner that is not this session is passed over by
        // both purposes, which is the one row where they already agreed.
        assert_eq!(
            resolve(&owned, Purpose::Scan, None, &all_dirs, &|_| true)
                .unwrap()
                .path,
            "/canon"
        );
    }

    /// What `Scan` does accept: a tree this session owns.
    ///
    /// The step it shares with `Edit`, and the load-bearing one —
    /// owning a tree is precisely what makes a scanner willing to write
    /// from it, so a port that short-circuited `Scan` straight to the
    /// canonical tree would pass every assertion above and make
    /// `vcs status` answer about the wrong directory for every agent.
    #[test]
    fn scan_takes_this_sessions_own_tree() {
        let rows = vec![
            c(4, "/edit/theirs", "edit", Some(9)),
            c(3, "/edit/mine", "edit", Some(7)),
            c(2, "/canon", "canonical", None),
        ];
        let mine = SessionId::in_test(7);
        for purpose in [Purpose::Edit, Purpose::Scan] {
            assert_eq!(
                resolve(&rows, purpose, Some(mine), &all_dirs, &|_| true)
                    .unwrap()
                    .path,
                "/edit/mine",
                "{purpose:?} should take the tree this session owns"
            );
        }
        // Owned but gone from disk: the `extant` filter runs before the
        // ownership test, so this falls through on both purposes — and
        // to *different* places, which is the asymmetry again.
        let not_there = |p: &str| p != "/edit/mine";
        assert_eq!(
            resolve(&rows, Purpose::Edit, Some(mine), &not_there, &none_live)
                .unwrap()
                .path,
            "/edit/theirs"
        );
        assert_eq!(
            resolve(&rows, Purpose::Scan, Some(mine), &not_there, &none_live)
                .unwrap()
                .path,
            "/canon"
        );
    }

    /// A writer gets exactly the tree an editor gets, or a refusal; it
    /// never gets the canonical tree or a scratch one.
    ///
    /// Each row pairs the two answers over one list, because the claim is
    /// where they part.
    #[test]
    fn a_writer_is_refused_where_an_editor_falls_back() {
        let canon = || c(1, "/canon", "canonical", None);
        let mine = Some(SessionId::in_test(7));
        let live = |s: i64| s != 5;
        // Rows, session, the editor's tree, the writer's.
        type Asked<'a> = (
            Vec<Checkout>,
            Option<SessionId>,
            Option<&'a str>,
            Option<&'a str>,
        );
        let table: Vec<Asked> = vec![
            (vec![], None, None, None),
            (vec![canon()], None, Some("/canon"), None),
            (
                vec![c(2, "/scratch", "scratch", None)],
                None,
                Some("/scratch"),
                None,
            ),
            (
                vec![c(2, "/theirs", "edit", Some(9)), canon()],
                mine,
                Some("/canon"),
                None,
            ),
            (
                vec![c(2, "/gone", "edit", Some(7)), canon()],
                mine,
                Some("/canon"),
                None,
            ),
            (
                vec![c(3, "/free", "edit", None), c(2, "/mine", "edit", Some(7))],
                mine,
                Some("/mine"),
                Some("/mine"),
            ),
            (
                vec![c(2, "/ended", "edit", Some(5)), canon()],
                mine,
                Some("/ended"),
                Some("/ended"),
            ),
        ];
        let is_dir = |p: &str| p != "/gone";
        for (rows, session, editor, writer) in &table {
            let edit = resolve(rows, Purpose::Edit, *session, &is_dir, &live);
            assert_eq!(edit.map(|c| c.path.as_str()), *editor, "edit {rows:?}");
            let write = resolve_for_write(rows, "alpha", *session, &is_dir, &live);
            assert_eq!(
                write.as_ref().ok().map(|c| c.path.as_str()),
                *writer,
                "write {rows:?}"
            );
            if let Err(e) = write {
                assert_eq!(e.project, "alpha");
            }
        }
    }

    /// The slug, and the id for a project with no row.
    #[test]
    fn a_refusal_names_the_project_or_its_id() {
        let s = testdb::fixture();
        assert_eq!(refusal_name(&s, 1).unwrap(), "alpha");
        assert_eq!(refusal_name(&s, 999).unwrap(), "999");
        let said = NoEditCheckout {
            project: "alpha".to_string(),
        }
        .to_string();
        assert!(said.ends_with(
            "someone else's work.\n  Make your own:   templedb edit alpha\n  \
             Or name a tree:  templedb commit alpha <dir>"
        ));
    }

    /// The `repo_url` fallback and the `://` guard, which is the whole
    /// of `get_checkout_path` beyond resolution.
    #[test]
    fn repo_url_answers_only_when_it_is_a_path() {
        let probe =
            |u: Option<&str>| checkout_root(&[], u, Purpose::Edit, None, &all_dirs, &none_live);
        assert_eq!(
            probe(Some("/home/zach/src/thing")).as_deref(),
            Some("/home/zach/src/thing")
        );
        // `templedb://neko-lan-host` is the live row this guard exists
        // for, and `https://` is the ordinary case.
        assert_eq!(probe(Some("templedb://neko-lan-host")), None);
        assert_eq!(probe(Some("https://github.com/x/y")), None);
        assert_eq!(probe(None), None);
        // `if self.repo_url:` is falsy for `''`, so it is a NULL and not
        // the relative path `""`.
        assert_eq!(probe(Some("")), None);
        // Respelled as `str(Path(...))` spells it, in this branch and in
        // the resolved one below.
        assert_eq!(probe(Some("/repo//x/")).as_deref(), Some("/repo/x"));
        assert_eq!(
            checkout_root(
                &[c(1, "/canon/", "canonical", None)],
                None,
                Purpose::Edit,
                None,
                &all_dirs,
                &none_live
            )
            .as_deref(),
            Some("/canon")
        );
        // A resolved row outranks the fallback.
        let rows = vec![c(1, "/canon", "canonical", None)];
        assert_eq!(
            checkout_root(
                &rows,
                Some("/repo"),
                Purpose::Edit,
                None,
                &all_dirs,
                &none_live
            )
            .as_deref(),
            Some("/canon")
        );
    }

    #[test]
    fn active_rows_come_back_newest_first_and_skip_inactive_ones() {
        let c = testdb::fixture();
        let rows = super::active(&c, 1).unwrap();
        // alpha has three active rows and one with is_active = 0.
        let paths: Vec<&str> = rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "/home/t/.config/templedb/edit-workspaces/alpha/owned",
                "/home/t/.config/templedb/edit-workspaces/alpha/free",
                "/home/t/.config/templedb/checkouts/alpha",
            ]
        );
        assert_eq!(rows[0].session_id, Some(7));
        assert_eq!(rows[1].session_id, Some(8));
        assert_eq!(rows[2].kind.as_deref(), Some("canonical"));
        // beta has none, which is the 14-of-27 case.
        assert!(super::active(&c, 2).unwrap().is_empty());
    }

    /// Session 7 is live in the fixture and session 8 has ended, so the
    /// two adoption branches are both reachable from the real query.
    #[test]
    fn live_sessions_reports_only_unfinished_ones() {
        let c = testdb::fixture();
        assert_eq!(super::live_sessions(&c, &[7, 8]).unwrap(), vec![7]);
        // A session id with no row is not live. `vcs session prune`
        // deletes rows that `checkouts.session_id` still names.
        assert!(super::live_sessions(&c, &[9999]).unwrap().is_empty());
        assert!(super::live_sessions(&c, &[]).unwrap().is_empty());
    }

    /// Resolution against the fixture's own rows, which is the one test
    /// here that exercises the query and the branch table together.
    #[test]
    fn the_fixtures_rows_resolve_the_way_the_branch_table_says() {
        let c = testdb::fixture();
        let rows = super::active(&c, 1).unwrap();
        let live = super::live_sessions(&c, &[7, 8]).unwrap();
        let is_live = |s: i64| live.contains(&s);
        let path = |purpose, session| {
            resolve(&rows, purpose, session, &all_dirs, &is_live)
                .unwrap()
                .path
                .clone()
        };
        // Session 7 owns `owned`; nobody else sees it, and they adopt
        // `free` because session 8 has ended.
        assert!(path(Purpose::Edit, Some(SessionId::in_test(7))).ends_with("/owned"));
        assert!(path(Purpose::Edit, Some(SessionId::in_test(9))).ends_with("/free"));
        assert!(path(Purpose::Edit, None).ends_with("/free"));
        // BUILD takes the canonical tree regardless of the session.
        assert!(path(Purpose::Build, Some(SessionId::in_test(7))).ends_with("/checkouts/alpha"));
    }

    #[test]
    fn repo_url_is_read_by_id() {
        let c = testdb::fixture();
        assert_eq!(
            super::repo_url(&c, 1).unwrap().as_deref(),
            Some("git@example:alpha.git")
        );
        // beta's is NULL, and project 9999 has no row at all. Both are
        // `None`, and the caller treats them the same way Python's
        // `if self.repo_url:` does.
        assert_eq!(super::repo_url(&c, 2).unwrap(), None);
        assert_eq!(super::repo_url(&c, 9999).unwrap(), None);
    }

    /// Both env branches, and the precedence between them.
    #[test]
    fn current_session_reads_the_id_then_the_name() {
        let c = testdb::fixture();
        let env = |pairs: Vec<(&'static str, &'static str)>| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        let id = |e: &dyn Fn(&str) -> Option<String>| {
            super::current_session(&c, e).unwrap().map(|s| s.get())
        };

        assert_eq!(id(&env(vec![("TEMPLEDB_SESSION_ID", "7")])), Some(7));
        // Ended: not accepted, and there is no name to fall back to.
        assert_eq!(id(&env(vec![("TEMPLEDB_SESSION_ID", "8")])), None);
        // Malformed: Python's `int()` raises inside the same `try` as
        // the query, so this falls through to the name rather than
        // erroring — which is the opposite of `session::resolve`, where
        // the caller named it and is told.
        assert_eq!(
            id(&env(vec![
                ("TEMPLEDB_SESSION_ID", "not-a-number"),
                ("TEMPLEDB_SESSION", "alpha-work")
            ])),
            Some(10)
        );
        // The name alone, and a name whose session has ended.
        assert_eq!(id(&env(vec![("TEMPLEDB_SESSION", "alpha-work")])), Some(10));
        assert_eq!(id(&env(vec![("TEMPLEDB_SESSION", "finished")])), None);
        assert_eq!(id(&env(vec![("TEMPLEDB_SESSION", "no-such-name")])), None);
        // The id wins when both are set and both resolve.
        assert_eq!(
            id(&env(vec![
                ("TEMPLEDB_SESSION_ID", "7"),
                ("TEMPLEDB_SESSION", "alpha-work")
            ])),
            Some(7)
        );
        // And an id that resolves to nothing falls through to a name
        // that does, which is Python's order rather than a refusal.
        assert_eq!(
            id(&env(vec![
                ("TEMPLEDB_SESSION_ID", "8"),
                ("TEMPLEDB_SESSION", "alpha-work")
            ])),
            Some(10)
        );
        assert_eq!(id(&env(vec![])), None);
    }

    /// The three branches, and the live layout each one is about. The
    /// `classify_parity` oracle is what pins this against CPython over
    /// generated paths; this is the hand-written reading of the rule,
    /// and it is here so a change to the function fails something that
    /// needs no interpreter.
    #[test]
    fn the_checkout_role_rule_reads_the_two_roots_in_order() {
        use CheckoutKind::*;
        let k = classify_checkout_path;
        assert_eq!(k("/home/t/.config/templedb/checkouts/alpha"), Canonical);
        assert_eq!(
            k("/home/t/.config/templedb/edit-workspaces/alpha/agent-1"),
            Edit
        );
        assert_eq!(k("/home/t/src/alpha"), Scratch);
        assert_eq!(k(""), Scratch);
    }

    /// Substrings and not prefixes, which is what `in` does in Python
    /// and is the half of the rule a reimplementation would get wrong
    /// by reaching for `starts_with`. Neither case is reachable from
    /// the live layout; both are reproduced.
    #[test]
    fn the_rule_matches_anywhere_in_the_path_and_edit_is_tested_first() {
        use CheckoutKind::*;
        // A root that is not `$HOME` at all.
        assert_eq!(
            classify_checkout_path("/mnt/backup/home/t/.config/templedb/checkouts/alpha"),
            Canonical
        );
        // Both substrings present: `edit-workspaces` is tested first,
        // so the later `checkouts/` does not win.
        assert_eq!(
            classify_checkout_path(
                "/home/t/.config/templedb/edit-workspaces/alpha/s/.config/templedb/checkouts/x"
            ),
            Edit
        );
        // A path that holds the directory names without the leading
        // slash the rule requires.
        assert_eq!(
            classify_checkout_path("config/templedb/checkouts/alpha"),
            Scratch
        );
    }

    /// The stored strings are migration 113's three and nothing else.
    /// Worth a test because [`create_or_update`] writes `as_str` into a
    /// column the reader matches with string equality, so a typo here
    /// would make a tree vanish from resolution rather than fail.
    #[test]
    fn the_kind_strings_are_the_ones_the_column_holds() {
        assert_eq!(CheckoutKind::Canonical.as_str(), "canonical");
        assert_eq!(CheckoutKind::Edit.as_str(), "edit");
        assert_eq!(CheckoutKind::Scratch.as_str(), "scratch");
    }

    /// A tree with every shape [`is_writable`] branches on.
    ///
    /// Built once per calling test, which is why it takes the arm's
    /// name: [`crate::scratch`]'s registry panics on a second claim of
    /// one path, and that is the assertion rather than an obstacle.
    fn writable_tree(arm: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let root = crate::scratch::claim(
            std::env::temp_dir().join(format!("tdb-writable-{}-{arm}", std::process::id())),
        );
        let chmod = |p: &std::path::Path, m: u32| {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).expect("chmod");
        };
        for (name, mode) in [("dir755", 0o755), ("dir555", 0o555), ("dir700", 0o700)] {
            let d = root.join(name);
            std::fs::create_dir_all(&d).expect("a directory");
            chmod(&d, mode);
        }
        for (name, mode) in [("file644", 0o644), ("file444", 0o444)] {
            let f = root.join(name);
            std::fs::write(&f, b"x").expect("a file");
            chmod(&f, mode);
        }
        std::os::unix::fs::symlink(root.join("dir755"), root.join("link-to-dir")).expect("symlink");
        std::os::unix::fs::symlink(root.join("nope"), root.join("deadlink")).expect("symlink");
        root
    }

    /// Every row of the table in [`is_writable`]'s documentation,
    /// measured against CPython's `sync.permissions.is_writable` on
    /// 2026-12-13 and asserted here.
    ///
    /// The two that matter are `dir555` and `file444`: the first is the
    /// only way to reach the header's `read-only` word through a
    /// directory, and together they are what distinguishes the two
    /// predicates hiding behind one name.
    #[test]
    fn is_writable_is_the_owner_bit_for_a_directory_and_access_for_a_file() {
        let root = writable_tree("branches");
        let at = |n: &str| is_writable(root.join(n).to_str().unwrap());
        assert!(at("dir755"), "owner write bit set");
        assert!(
            !at("dir555"),
            "a read-only tree, which is what `publish` leaves"
        );
        assert!(at("dir700"));
        assert!(at("file644"), "os.access(W_OK) on a file this uid owns");
        assert!(!at("file444"));
        assert!(
            at("link-to-dir"),
            "a symlink is followed, so the target decides"
        );
        assert!(
            !at("deadlink"),
            "the existence gate, which is a stat and not an lstat"
        );
        assert!(!at("missing"));
        // `pathlib` normalises `''` to `'.'` at construction, so this is
        // a question about the working directory and not an error.
        // Measured `True` under CPython, and the test that fails if the
        // arm is dropped is this one rather than the `path_exists`
        // equivalent — the `stat` here is a second place for `''` to
        // become `ENOENT`.
        assert!(is_writable(""), "Path('') is PosixPath('.')");
    }

    /// The owner-mode shortcut would answer `true` for a file this
    /// process cannot write, which is the measurement
    /// [`access_w_ok`] exists for.
    ///
    /// Not a generated case, because the point is that the shapes are
    /// ordinary: seven root-owned files were surveyed on 2026-12-13 and
    /// six had `S_IWUSR` set with `os.access` false. `/etc/passwd` is
    /// the one asserted here because it is the one a NixOS machine is
    /// guaranteed to have; the test says so rather than skipping, so a
    /// platform without it fails loudly instead of passing vacuously.
    #[test]
    fn the_owner_bit_alone_would_be_wrong_about_a_file_this_uid_cannot_write() {
        use std::os::unix::fs::PermissionsExt as _;
        let p = "/etc/passwd";
        let meta = std::fs::metadata(p).expect("/etc/passwd must exist to measure this");
        assert_ne!(
            meta.permissions().mode() & 0o200,
            0,
            "the premise: the owner write bit IS set on {p}"
        );
        assert!(
            !is_writable(p),
            "and `access(2)` still says no, which the owner bit cannot"
        );
    }

    /// A directory whose owner bit is set and which this process cannot
    /// write is still `writable`, which is the half of the asymmetry
    /// nothing else here can see.
    ///
    /// **The repair a sabotage forced.** Swapping the directory branch
    /// for `access(2)` as well left every other test in this file and
    /// all three oracle arms green, and the reason is not that the two
    /// agree: every directory in the generated tree is one this uid
    /// *owns*, so `access(W_OK)` and `S_IWUSR` return the same answer
    /// for all of them. The distinguishing input has to be a directory
    /// owned by somebody else, which a test cannot create.
    ///
    /// `/nix` is one: mode `40755` and owned by root, so `S_IWUSR` is
    /// set and `os.access` is false. This asserted on `/nix/store`
    /// until 2026-12-27, which is as good outside a build and wrong
    /// inside one: the store has to be writable by the group a Nix
    /// builder runs as, so in the sandbox `os.access` answers True and
    /// the premise is gone. `/nix` holds it in both. A platform without
    /// it fails this test by name rather than skipping, which is the
    /// call [`the_owner_bit_alone_would_be_wrong_about_a_file_this_uid_cannot_write`]
    /// already made one branch over.
    #[test]
    fn a_directory_this_uid_cannot_write_is_still_writable_if_the_owner_bit_is_set() {
        use std::os::unix::fs::PermissionsExt as _;
        let p = "/nix";
        let meta = std::fs::metadata(p).expect("/nix must exist to measure this");
        assert!(meta.is_dir(), "the premise: {p} is a directory");
        assert_ne!(
            meta.permissions().mode() & 0o200,
            0,
            "the premise: the owner write bit IS set on {p}"
        );
        assert!(
            !access_w_ok(p),
            "the premise: this uid cannot write {p}, which root owns"
        );
        assert!(
            is_writable(p),
            "and upstream says writable anyway, because the directory branch \
             asks about the tree's mode and not about this caller"
        );
    }

    /// The one row of [`edit_session`]'s table, and the `None` two
    /// projects over.
    #[test]
    fn the_edit_session_is_the_projects_row_or_nothing() {
        let db = testdb::fixture_with_status_rows();
        let got = edit_session(&db, 4).unwrap().expect("project 4 has one");
        assert_eq!(
            got,
            EditSession {
                id: 70,
                started_at: "2026-12-10 08:15:00".to_string(),
                hostname: Some("bza".to_string()),
                pid: Some(4242),
                // `templedb edit` with no `--reason`, which is the
                // common shape.
                reason: None,
            }
        );
        // `UNIQUE(project_id)` means the only other case is absence.
        assert_eq!(edit_session(&db, 3).unwrap(), None);
        assert_eq!(edit_session(&db, 1).unwrap(), None);
    }
}
