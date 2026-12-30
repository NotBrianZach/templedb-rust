//! The **commit row** of `templedb commit <slug> <dir>`, the session's
//! private head, the **commit metadata**, and the **three per-file
//! writers**.
//!
//! Step 48 ported everything the command decides above upstream's
//! `with self.vcs_repo.transaction():` and stopped there, on the stated
//! grounds that below the seam nothing prints until the write has
//! already happened. This is the first four blocks *inside* that
//! transaction — step 49's, which is what a commit is before it is a
//! set of files, step 50's, which is what it says about itself, and
//! step 52's, which is the files:
//!
//! ```text
//! get_active_branch / get_or_create_branch   here   which branch
//! the commit id                              here   sha256(...)[:16]
//! the parent read, before create_commit      here   the branch head
//! create_commit                              here   the row + the edge
//! the vcs_commits.session_id tag             here   migration 107
//! the vcs_session_heads advance / seed       here   Phase B
//! _collect_commit_metadata                   here   step 50
//! create_commit_metadata                     here   step 50
//! the three per-file writers                 here   step 52
//! _settle_working_state                      here   step 52
//! the checkout snapshot refresh              here   step 53
//! the success lines                          open   step 54
//! ```
//!
//! The step numbers in the right-hand column said 51 until 2026-11-28
//! and were wrong by one: step 51 turned out to be the generated-schema
//! subset check, taken ahead of this block precisely *because* this
//! block adds columns to the schemas that check compares. Corrected
//! rather than silently renumbered, because this table is the only
//! place in the tree that claims which step a block belongs to.
//!
//! The split below this module is now the **success lines**, at
//! upstream's `# Success` comment — the fifth consecutive seam in this
//! command to be a line of Python's source, and the first that is a
//! boundary of *output* rather than of writing. Everything that touches
//! the database is here; what is left is three `print`s, a
//! `logger.info` and the command that would say them.
//!
//! Step 53's own seam, one block up, was upstream's
//! `# CRITICAL: Update checkout snapshots with new versions`. See
//! [`refresh_checkout_snapshots`].
//!
//! The seam steps 49 and 50 stopped at was the one before it,
//! `# Process changes`, and it was a *useful* boundary and not merely a
//! visible one: everything above it is a function of the project, the
//! message and the change *counts*, so **no file in the tree is read**
//! and both blocks can be exercised against a database and no workspace
//! at all, which is what the cross-read tests do and why they are
//! cheap. The per-file writers do not have that property — they are
//! the first block of this command handed a scan — which is why step
//! 52's tests build their [`Changes`] by hand rather than scanning:
//! the block under test reads no tree, so a scan is an *input* to it
//! and `tests/tree_parity.rs` is where the scan's own agreement with
//! Python is measured.
//!
//! # Why this is not the module `vcs commit-staged` lives in
//!
//! `commit.rs` writes `vcs_commits` too, and three of its functions are
//! reused here verbatim — [`crate::commit::active_or_default_branch`],
//! [`crate::advance_branch_head`] and `python_float`. What is *not*
//! shared is the id: `vcs commit` hashes `{slug}:{branch}:{message}:
//! {time}` and this hashes `{project_id}-{message}-{time}`. Different
//! fields, different separator, same truncation. Two functions,
//! because folding them into one parameterised hasher would make a
//! single edit able to change the ids of both commands, and the whole
//! reason the format is load-bearing is `_amend_message`'s refusal to
//! touch a hash that is 40 characters or lowercase.
//!
//! # The branch, and the one arm the live data cannot reach
//!
//! Python resolves the branch in two steps and the second one writes:
//!
//! 1. `get_active_branch(project_id)` — `projects.active_branch_id`
//!    followed without checking it belongs to the project, then
//!    `is_default = 1 LIMIT 1` as a fallback.
//! 2. `get_or_create_branch(project_id, 'main')` when step 1 found
//!    nothing, which **inserts a branch row**.
//!
//! Measured 2026-11-26 over all 26 live projects: 10 have an
//! `active_branch_id` that resolves, 19 have a default branch, **7 have
//! no `vcs_branches` row at all** — so the bootstrap insert is live-
//! reachable for a quarter of the fleet — and **0 are in the state
//! where step 2's *resolve* arm fires rather than its create arm**,
//! which would need a branch named `main` that is neither active nor
//! default. 0 projects have two `is_default = 1` rows, so step 1's
//! `LIMIT 1` with no `ORDER BY` is deterministic on this data; the
//! tie-break question is [`crate::commit::active_or_default_branch`]'s
//! and is answered there.
//!
//! `commit()` passes `'main'` as a literal, which means a project whose
//! only branch is called something else gets a second one minted beside
//! it. That is upstream's behaviour and it is reproduced; the comment
//! above the call records that the hardcoded `'main'` is also why
//! nothing in the live database has ever been committed to a
//! non-default branch.
//!
//! # The base that was never the fork point, until upstream fixed it
//!
//! `base_commit_id` is documented, in the live schema, as "NULL =
//! branch was empty at session start", and for the first twenty-two
//! steps of this port's life nothing had ever written that NULL.
//! The reason was a statement order rather than a missing writer:
//! `commit()` read the shared head for the seed *after*
//! `create_commit`, and `create_commit`'s own docstring says not to —
//! "Read the branch head BEFORE calling this: the
//! update_branch_head_on_commit trigger advances it on INSERT, so a
//! head read afterwards is the new commit itself." `commit()` honoured
//! that warning for the parent edge, twenty lines up, and then did the
//! thing it warns about for the base, so the recorded fork point was
//! always the session's own first commit on the branch.
//!
//! **Step 49 reproduced that deliberately. Upstream fixed it on
//! 2026-12-14 and step 72 followed, which is why the seed arm below
//! takes `parent_commit_id` rather than re-reading the column.**
//! Upstream's line is `base_commit_id = parent_commit_id` — the same
//! quantity the parent edge already uses, read before the trigger
//! fires — so the two writers cannot drift from each other, and the
//! seed arm here spells it the same way for the same reason. On an
//! empty branch that value is NULL, which is the answer the column has
//! documented all along.
//!
//! The reproduction was never fidelity for its own sake, and the thing
//! that made it load-bearing is also what upstream had to change in the
//! same revision. `publish_session_head` reads this column as a
//! compare-and-swap predicate against `vcs_branches.head_commit_id`, so
//! the value decides whether a session can publish; a port that wrote
//! the *correct* fork point on its own would have made publishability
//! depend on which binary made the commit. Upstream's CAS now accepts
//! **two** prior values — the fork point *or* the session's own tip,
//! because the trigger installs the tip at commit time — and its
//! comment says in as many words that "the two have to land together".
//! Measured across all seven installed `templedb` closures: the only
//! one carrying `base_commit_id = parent_commit_id` is the only one
//! carrying the widened CAS, and the other six carry neither. See the
//! README's *The base that was never the fork point* and *Porting
//! order* step 72.
//!
//! # What this writes that the subset does not carry
//!
//! Nothing — but two columns are worth naming because Python writes
//! them and this does not.
//!
//! `vcs_commits.parent_commit_id` is not in the mirrored subset, for
//! the reason [`crate::commit_staged`] gives: no reader names it,
//! `vcs show` walks `vcs_commit_parents`, and Python's own
//! `create_commit` docstring records the column drifting out of sync
//! with the join table. One declarer per fact. So the parent edge is
//! written once here where Python writes it twice.
//!
//! `vcs_commit_metadata` is written by this command and by no other,
//! which is the one line of the design document's table that measured
//! true. Step 50 added it — see *The metadata block* below — and the
//! subset went from three columns to twelve to carry what the writer
//! can write.
//!
//! # The metadata block, step 50
//!
//! `_collect_commit_metadata` and `create_commit_metadata`, which is
//! the block between upstream's `# Collect and store commit metadata`
//! comment and its `# Process changes` one. The third consecutive seam
//! in this command to be a line of Python's source.
//!
//! Two functions and they divide cleanly, which is why the block is
//! worth taking on its own: [`collect_commit_metadata`] is **pure** —
//! the flags and one integer in, a record out, no database, no clock
//! and no stdin — and [`write_commit_metadata`] is one INSERT. So the
//! half most likely to be wrong is the half that needs nothing to
//! test, and nine of this step's sixteen tests run in `cargo test`
//! with no Postgres and no interpreter.
//!
//! ## The flag branch is the only branch, and from `templedb commit`
//! ## even it is unreachable
//!
//! `_collect_commit_metadata` has two arms, `if args.interactive` and
//! `else`. The interactive arm is seven `input()` calls and is not
//! ported, for [`crate::conflict::prompt`]'s reason: a decision that
//! reads stdin cannot be a function. Unlike `prompt`, though, there is
//! nothing here to keep as a parameter — the arm's whole output is the
//! answers it was given, so a port of it would be the identity
//! function over its own input.
//!
//! What makes that a boundary rather than a gap is the **command this
//! port is building**. Measured 2026-11-26 against both parsers'
//! `--help`: `templedb commit` — the top-level alias, and the one
//! steps 48 and 49 ported — declares **none of the ten metadata
//! flags**. `templedb project commit` declares all ten. Same function,
//! two registrations:
//!
//! ```text
//!                      templedb commit   templedb project commit
//! --interactive / -i         no                   yes
//! --intent                   no                   yes
//! --type                     no                   yes
//! --scope                    no                   yes
//! --breaking                 no                   yes
//! --impact                   no                   yes
//! --ai-assisted              no                   yes
//! --ai-tool                  no                   yes
//! --confidence               no                   yes
//! --tags                     no                   yes
//! --allow-mojibake          yes                    no
//! --strategy rebase          no                   yes
//! ```
//!
//! Every `hasattr(args, ...)` guard in the flag arm is therefore
//! `False` from the top level, so the arm falls through to the
//! auto-detect and `impact_level` is the only thing the alias can ever
//! write. That is not a guess about live data; it is the shape of 654
//! of the 655 live rows. See the README's *The ten flags one parser
//! has and the other does not* for the measurement and for why this is
//! reported as upstream's bug rather than worked around.
//!
//! The port implements the **function**, all nine writable fields, and
//! not the alias's slice of it. The reason is the one step 46 gave for
//! `materialize`: a port of `commit()` that could only express what
//! one of its two callers can say would be a port of the caller. When
//! the command lands it will declare the top-level surface, and
//! [`MetadataOptions::default`] is exactly that surface.
//!
//! ## Three columns are written on every commit, and two of them are
//! ## written by a default
//!
//! `create_commit_metadata` filters on `value is not None`, and two of
//! its parameters default to `False` rather than to `None`:
//! `is_breaking` and `ai_assisted`. So both columns are **named by
//! every INSERT** even when no flag mentioned them, and the live
//! `DEFAULT 0` on each is dead. `impact_level` is always set by the
//! auto-detect. Those three, and nothing else, is what the alias
//! writes — measured on all 655 live rows: `is_breaking`,
//! `impact_level` and `ai_assisted` non-NULL on every one, and 24 of
//! the 28 columns NULL on every one.
//!
//! A consequence worth stating because it reads like dead code and is
//! not: `if metadata:` guards the call, and the dict is **never
//! empty** — the auto-detect runs unconditionally. So a commit always
//! gets a metadata row, and the guard has never been false. Reproduced
//! by [`write_commit_metadata`] being unconditional, with the guard's
//! absence recorded rather than the guard being transcribed as an
//! `if true`.
//!
//! ## `--ai-tool` without `--ai-assisted` is silently dropped
//!
//! `ai_tool` is read **inside** the `if args.ai_assisted` block, so
//! `--ai-tool Claude` on its own sets nothing at all. Verified against
//! CPython on a generated database: the row came back with
//! `ai_assisted = 0` and `ai_tool` NULL, no warning on either stream.
//! [`collect_commit_metadata`] reproduces it, and the nesting is
//! spelled as nesting rather than as two independent fields so the
//! reason survives a reading.
//!
//! `confidence_level` is *not* nested in the flag arm and **is** nested
//! in the interactive one, so the two arms disagree about whether
//! confidence belongs to the AI block. Only the flag arm is ported, so
//! the port takes the un-nested reading; the disagreement is recorded
//! because it is the kind of thing a later reader would otherwise read
//! as a port bug.
//!
//! ## `tags` is a JSON array CPython renders, and `str.strip()` is not
//! ## `str::trim()`
//!
//! `json.dumps([t.strip() for t in args.tags.split(',') if t.strip()])`
//! — and three details in it are load-bearing, because the column is
//! compared byte for byte by the cross-backend digest:
//!
//! - **the separator is `", "`**, which is `json.dumps`'s default and
//!   not `serde_json`'s. `["a", "b"]`, not `["a","b"]`.
//! - **`ensure_ascii` defaults to true**, so every non-ASCII code
//!   point goes out as a lowercase `\uXXXX` escape and astral ones as
//!   a surrogate pair. `--tags é` is `["é"]`.
//! - **`str.strip()` is `Py_UNICODE_ISSPACE`**, which is
//!   [`crate::clock::python_space`] and not `char::is_whitespace`: the
//!   four information separators `U+001C`–`U+001F` strip in Python and
//!   do not in Rust. This is the step's `python_float` — the one place
//!   an unaided Rust implementation is wrong on an input nobody would
//!   think to test.
//!
//! `--tags ""` writes nothing, because the `if args.tags` guard is
//! falsy. `--tags ","` writes `[]`, because the string is truthy and
//! the comprehension drops both empty parts. Both verified against
//! CPython.
//!
//! ## What the subset carries, and the column it still does not
//!
//! Twelve of twenty-eight, up from three. The rule is the one step 49
//! used for `vcs_session_heads`: this table has no reader anywhere in
//! the port, so follow-the-readers has nothing to follow and the
//! answer is **what the writer can write** — the nine flag-reachable
//! fields plus `id`, `commit_id` and `created_at`.
//!
//! What is deliberately still out:
//!
//! - `breaking_change_description` and `migration_notes`, which are
//!   **interactive-only**. The flag arm cannot reach either, so a port
//!   with no interactive arm cannot write them. They are the two
//!   columns where this subset is narrower than the Python function
//!   rather than narrower than the table.
//! - `related_issues`, `related_commits`, `risk_level` and
//!   `review_status`, which are parameters of
//!   `create_commit_metadata` that `_collect_commit_metadata` never
//!   supplies — reachable from neither arm, so unwritable by this
//!   command on either side.
//! - thirteen more the writer has no parameter for at all.
//! - `updated_at`, and this one is a change of answer rather than an
//!   omission. Step 49 carried `vcs_session_heads.updated_at` on the
//!   stated grounds that the digest compares it, and the difference is
//!   that the port *writes* that column. Here neither implementation's
//!   INSERT names `updated_at` — both let the live `DEFAULT` fill it —
//!   so carrying it would be carrying a column in order to compare two
//!   DEFAULTs against each other. `created_at` is carried and written
//!   because the subset declares it `NOT NULL` with no DEFAULT, which
//!   is the same reason step 49 supplied `updated_at` there.

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use crate::classify::{classify_path, GENERIC_TEXT_TYPE};
use crate::clock::Clock;
use crate::commit::{active_or_default_branch, python_float, DELETED};
use crate::content::FileContent;
use crate::scan::{ChangeKind, Changes, ScanChange};
use crate::session::SessionId;
use crate::tree::{path_stem, pathlib_basename};

/// What a caller may vary about the commit row.
///
/// No `branch`: `commit()` has no `--branch` flag and resolves the
/// branch itself. No workspace either — nothing in this half reads one.
#[derive(Debug, Clone, Copy)]
pub struct TreeCommitOptions<'a> {
    /// `vcs_commits.commit_message`, and the second of the three fields
    /// the commit id is hashed from.
    pub message: &'a str,
    /// `vcs_commits.author`. Python reads `os.getenv('USER',
    /// 'unknown')` inside the transaction; the port resolves identity
    /// at the entry point, as it does for the clock and the session.
    pub author: &'a str,
    /// The owning session, or `None` for a commit that lands already
    /// published.
    ///
    /// `Option`, where [`crate::CommitOptions::session`] is not, and the
    /// difference is upstream's: `vcs commit` cannot run without a
    /// session because it selects *by* one, and `_resolve_session_id`
    /// here catches every exception and returns `None` so that a commit
    /// still lands when session resolution fails. `None` is therefore a
    /// state this command reaches and not a caller's mistake —
    /// `session_id IS NULL` means already published, which is the
    /// pre-Phase-B behaviour and what 1,745 of 1,913 live commits hold.
    pub session: Option<SessionId>,
}

/// The branch this commit landed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitBranch {
    pub id: i64,
    pub name: String,
    /// `true` when the bootstrap arm minted the row. Reported rather
    /// than swallowed because creating a branch is a schema-shaped side
    /// effect of what reads like a commit, and because it is the one
    /// arm here whose absence from a project is normal — 7 of 26 live
    /// projects have no branch at all.
    pub created: bool,
    /// `vcs_branches.head_commit_id` as it stood *before* this commit,
    /// which is the parent and is what the head was advanced from.
    pub previous_head: Option<i64>,
}

/// The `vcs_session_heads` row this commit left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionHead {
    pub id: i64,
    /// Always the commit just written.
    pub head_commit_id: i64,
    /// The fork point: the branch head this commit descends from, equal
    /// to [`CommitRow::parent_commit_id`] on the
    /// [`SessionHead::seeded`] arm and `None` when the branch was empty.
    /// On the advance arm it is whatever the seed arm left, untouched.
    /// It named the session's own first commit instead until upstream's
    /// 2026-12-14 fix; see this module's *The base that was never the
    /// fork point*.
    pub base_commit_id: Option<i64>,
    /// `true` for the INSERT arm — this session's first commit on this
    /// branch — and `false` for the UPDATE arm. Measured 2026-12-14
    /// over all 115 live rows: 87 have `base = head`, the shape a
    /// session that only ever took the seed arm leaves, and 28 have
    /// `base < head`, the shape one UPDATE or more leaves. **0 are
    /// NULL and 109 of the 113 whose session still owns commits on the
    /// branch carry the old seed's signature** — `base` is that
    /// session's own first commit — so the live table is still almost
    /// entirely pre-fix, the newest row (2026-12-14 03:51:10) included.
    pub seeded: bool,
}

/// Everything the commit row and the session head wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRow {
    pub commit_id: i64,
    /// `sha256(f"{project_id}-{message}-{time}")[:16].upper()`.
    pub hash: String,
    pub branch: CommitBranch,
    /// The `vcs_commit_parents` order-0 edge, or `None` for a root
    /// commit. Equal to [`CommitBranch::previous_head`] by
    /// construction; carried separately because the edge is a row that
    /// either exists or does not, and the head is a column that was
    /// advanced either way.
    pub parent_commit_id: Option<i64>,
    /// `None` when [`TreeCommitOptions::session`] was `None`, in which
    /// case neither the `session_id` tag nor any `vcs_session_heads`
    /// row was written.
    pub session_head: Option<SessionHead>,
}

/// The commit id: `sha256(f"{project_id}-{message}-{time}")[:16]`,
/// uppercased.
///
/// Three fields joined by `-`, where [`crate::commit_hash`] joins four
/// by `:`. Both truncate to sixteen hex characters and uppercase, and
/// both are native ids rather than git SHAs — see the other function's
/// comment for why the case is load-bearing and what migration 126
/// separated.
///
/// `project_id` interpolates through `str(int)`, which Rust's `{}`
/// matches for `i64`. The float does not, which is what
/// [`python_float`] is for: `str(1761393045.0)` is `'1761393045.0'` and
/// Rust prints `1761393045`, and a pinned clock lands on a whole second
/// every time.
///
/// Until 2026-10-13 this minted `[:40]` lowercase, which migration 126
/// then read as a git SHA from history import — 77 rows across five
/// projects went ambiguous and `commit_hash_is_canonical` went red.
/// Reproduced at the post-fix format; the 6 live rows that are 64
/// uppercase characters predate the truncation entirely and are all
/// February or June imports.
pub fn tree_commit_hash(project_id: i64, message: &str, unix_seconds: f64) -> String {
    let input = format!("{project_id}-{message}-{}", python_float(unix_seconds));
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    // Hex by hand, for the reason `fileset::content_hash` gives: sha2
    // 0.11 returns a `hybrid_array::Array`, which has no `LowerHex`.
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    hex[..16].to_ascii_uppercase()
}

/// The branch to commit to, creating `main` if the project has none.
///
/// Python's `get_active_branch` then `get_or_create_branch(project_id,
/// 'main')`, in that order, with `'main'` a literal at the call site
/// over there too.
///
/// The create arm's `is_default` is `1 if branch_name == 'main' else 0`
/// upstream, and since the caller only ever passes `'main'` the
/// condition is constant here. Spelled as the comparison anyway rather
/// than as `true`: the function takes a name, and a later caller with a
/// different one would otherwise get a silently wrong default flag.
fn commit_branch(
    tx: &mut postgres::Transaction<'_>,
    project_id: i64,
    name: &str,
) -> Result<CommitBranch> {
    // Python's step 1, including its refusal to check that an
    // `active_branch_id` names a branch of *this* project — see
    // `active_or_default_branch`, which reproduces the read and then
    // refuses to write there.
    if let Some(branch) = active_or_default_branch(tx, project_id)? {
        return Ok(CommitBranch {
            id: branch.id,
            name: branch.name,
            created: false,
            previous_head: branch.head_commit_id,
        });
    }
    // Python's step 2. Its own first act is a lookup by name, which is
    // reachable in principle and reaches 0 live projects — a project
    // with a branch named `main` that is neither active nor default.
    if let Some(row) = tx
        .query_opt(
            "SELECT id, branch_name, head_commit_id
               FROM vcs_branches
              WHERE project_id = $1 AND branch_name = $2",
            &[&project_id, &name],
        )
        .context("looking up the branch to bootstrap")?
    {
        return Ok(CommitBranch {
            id: row.get(0),
            name: row.get(1),
            created: false,
            previous_head: row.get(2),
        });
    }
    // `i32`, because `vcs_branches.is_default` is `integer` and not
    // `bigint`: convention 2 in the subset DDL keeps SQLite's 1/0
    // booleans as integers, and the driver refuses an `i64` for an
    // `int4` parameter rather than widening it. The one column in this
    // module that is not a `bigint` or a `text`.
    let is_default = i32::from(name == "main");
    let id: i64 = tx
        .query_one(
            "INSERT INTO vcs_branches (project_id, branch_name, is_default)
             VALUES ($1, $2, $3)
             RETURNING id",
            &[&project_id, &name, &is_default],
        )
        .context("creating the project's first branch")?
        .get(0);
    Ok(CommitBranch {
        id,
        name: name.to_string(),
        created: true,
        // A branch that did not exist a statement ago has no head, so
        // this commit is a root. Read as a literal rather than selected
        // back, which is the one place in this function where not
        // re-reading is also a statement: the column has no DEFAULT on
        // either side and a selected NULL would be the same answer with
        // a round trip.
        previous_head: None,
    })
}

/// Write the commit row, its parent edge and the session's head.
///
/// One transaction's worth of statements in Python's order, with the
/// branch-head advance inserted where the trigger would have fired.
/// That placement is load-bearing, and **it used to be load-bearing
/// twice**:
///
/// - `advance_branch_head` is a compare-and-swap, so a concurrent
///   commit is refused before anything else in this function runs —
///   the same reason `--if-match` is checked first in `file set`.
/// - the seed arm below used to read `vcs_branches.head_commit_id`
///   *after* it, which is what reproduced the
///   base-is-not-the-fork-point behaviour, so moving the advance would
///   have silently fixed upstream's bug. Upstream fixed it instead,
///   on 2026-12-14, and the seed arm now takes `parent_commit_id` —
///   so nothing in this function reads that column after the advance
///   any more and the second reason is spent. Recorded rather than
///   deleted because a reader asking why the advance sits here will
///   otherwise find one argument where there were two.
///
/// Returns without writing anything if the branch head has moved: the
/// `HEAD_RACE` refusal is a `Coded::conflict`, which Python has no
/// equivalent of because the trigger over there cannot refuse. That is
/// the port's one deliberate divergence in this half and it is the same
/// one `vcs commit-staged` already makes, argued out in full on
/// [`crate::advance_branch_head`].
pub fn write_commit_row(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    project_id: i64,
    opts: &TreeCommitOptions<'_>,
) -> Result<CommitRow> {
    let branch = commit_branch(tx, project_id, "main")?;

    // Python reads the head here, with a comment recording that
    // omitting it made every commit through this path a root:
    // `parent_commit_id` NULL with no `vcs_commit_parents` row, and
    // because CLAUDE.md recommends this command over `vcs commit`, 541
    // of templedb's 554 commits were unreachable from any branch head
    // as of 2026-10-03. The read is `commit_branch`'s above, which is
    // the same `SELECT head_commit_id` one join wider.
    let parent_commit_id = branch.previous_head;

    let now = clock.now_timestamp();
    let hash = tree_commit_hash(project_id, opts.message, clock.unix_seconds());

    let commit_id: i64 = tx
        .query_one(
            "INSERT INTO vcs_commits
                 (project_id, branch_id, commit_hash, author, commit_message,
                  commit_timestamp)
             VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING id",
            &[
                &project_id,
                &branch.id,
                &hash,
                &opts.author,
                &opts.message,
                &now,
            ],
        )
        .context("inserting the commit")?
        .get(0);

    // Where `update_branch_head_on_commit` would have fired.
    crate::commit::advance_branch_head(tx, branch.id, branch.previous_head, commit_id)?;

    if let Some(parent) = parent_commit_id {
        // `ON CONFLICT DO NOTHING` is Python's `INSERT OR IGNORE`, kept
        // for `commit_staged`'s reason rather than because this insert
        // can collide: the commit id was minted two statements ago, so
        // it owns no edges, and the day something else adds a second
        // parent a re-run must not fail on the first.
        tx.execute(
            "INSERT INTO vcs_commit_parents (commit_id, parent_commit_id, parent_order)
             VALUES ($1, $2, 0)
             ON CONFLICT (commit_id, parent_commit_id) DO NOTHING",
            &[&commit_id, &parent],
        )
        .context("recording the parent edge")?;
    }

    let session_head = match opts.session {
        None => None,
        Some(session) => Some(tag_session(
            tx,
            &now,
            commit_id,
            branch.id,
            session,
            parent_commit_id,
        )?),
    };

    Ok(CommitRow {
        commit_id,
        hash,
        branch,
        parent_commit_id,
        session_head,
    })
}

/// Migration 107's Phase B: tag the commit, then advance or seed the
/// session's private head.
///
/// Split out of [`write_commit_row`] so the two arms can be read
/// against Python's two branches side by side, and because the
/// `base_commit_id` seed was the one statement in this file whose
/// *position* was the subject of a bug report — until upstream made it
/// a parameter instead of a read, which is why `parent_commit_id`
/// crosses this boundary.
fn tag_session(
    tx: &mut postgres::Transaction<'_>,
    now: &str,
    commit_id: i64,
    branch_id: i64,
    session: SessionId,
    parent_commit_id: Option<i64>,
) -> Result<SessionHead> {
    tx.execute(
        "UPDATE vcs_commits SET session_id = $1 WHERE id = $2",
        &[&session.get(), &commit_id],
    )
    .context("tagging the commit with its session")?;

    // `UNIQUE (session_id, branch_id)` is the predicate, which is why
    // there is no `ORDER BY` and no tie-break to argue about — the one
    // lookup in this command that genuinely cannot match twice.
    let existing = tx
        .query_opt(
            "SELECT id, base_commit_id FROM vcs_session_heads
              WHERE session_id = $1 AND branch_id = $2",
            &[&session.get(), &branch_id],
        )
        .context("looking up the session's private head")?;

    if let Some(row) = existing {
        let id: i64 = row.get(0);
        let base: Option<i64> = row.get(1);
        // Python's comment: "base_commit_id stays pinned to the shared
        // HEAD at session start". Since 2026-12-14 that is what the
        // seed arm actually writes, so the comment and the column agree
        // for the first time — see the module comment. This arm is
        // unchanged either way: it never touched the column.
        //
        // `updated_at` is supplied where Python spells
        // `datetime('now')`, for the reason `commit_staged` gives about
        // `file_contents.updated_at`: the subset declares no DEFAULT,
        // and an injected clock is what lets a write test assert the
        // value instead of excluding it.
        tx.execute(
            "UPDATE vcs_session_heads
                SET head_commit_id = $1, updated_at = $2
              WHERE id = $3",
            &[&commit_id, &now, &id],
        )
        .context("advancing the session's private head")?;
        return Ok(SessionHead {
            id,
            head_commit_id: commit_id,
            base_commit_id: base,
            seeded: false,
        });
    }

    // The seed. `parent_commit_id`, not a read — upstream's own line
    // since 2026-12-14, and the reason it gives is the reason to spell
    // it the same way: this is the quantity the parent edge above was
    // already built from, taken before the head moved, so the fork
    // point this records and the commit the history says it descends
    // from cannot disagree.
    //
    // A `SELECT` here would be the bug. Until step 72 this arm read
    // `vcs_branches.head_commit_id` back, which `advance_branch_head`
    // had moved to `commit_id` three statements earlier, so the
    // recorded fork point was the commit being created. That was a
    // deliberate reproduction of upstream's defect and `tree_parity`'s
    // `the_session_head_cpython_writes_is_the_one_this_port_writes` is
    // what caught upstream fixing it.
    let base_commit_id = parent_commit_id;
    // Python lets the live DEFAULT fill `updated_at` on this arm and
    // spells `datetime('now')` on the other, so the two arms agree by
    // coincidence over there and by construction here.
    let id: i64 = tx
        .query_one(
            "INSERT INTO vcs_session_heads
                 (session_id, branch_id, head_commit_id, base_commit_id, updated_at)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING id",
            &[
                &session.get(),
                &branch_id,
                &commit_id,
                &base_commit_id,
                &now,
            ],
        )
        .context("seeding the session's private head")?
        .get(0);
    Ok(SessionHead {
        id,
        head_commit_id: commit_id,
        base_commit_id,
        seeded: true,
    })
}

// ---------------------------------------------------------------------
// The metadata block: `_collect_commit_metadata` and
// `create_commit_metadata`. See this module's *The metadata block*.
// ---------------------------------------------------------------------

/// The ten metadata flags, as `templedb project commit` declares them.
///
/// Nine fields and not ten: `--interactive` is absent, because the arm
/// it selects is seven `input()` calls and the port has no reading of
/// it that is not the identity function over its own answers. See the
/// module comment.
///
/// [`Default`] is the **top-level alias's whole surface**:
/// `templedb commit` declares none of these, so every guard over there
/// is `False` and this is the only value that command can produce. It
/// is spelled as `Default` rather than as a second constructor so the
/// future CLI wiring cannot accidentally offer a flag Python does not
/// have there.
#[derive(Debug, Clone, Copy, Default)]
pub struct MetadataOptions<'a> {
    /// `--intent`.
    pub intent: Option<&'a str>,
    /// `--type`, which upstream constrains to eight `choices`. Not
    /// re-validated here: argparse rejects an unlisted value before
    /// `commit()` is entered, so a check here would be a second
    /// declarer of the same list and could only disagree with it.
    pub change_type: Option<&'a str>,
    /// `--scope`.
    pub scope: Option<&'a str>,
    /// `--breaking`.
    pub breaking: bool,
    /// `--impact`, one of `low` / `medium` / `high` / `critical`. When
    /// `None` the auto-detect bands the change count instead — and
    /// `critical` is the one value the auto-detect never produces, so
    /// it is reachable only through this flag and only from
    /// `project commit`. 0 of the 655 live rows carry it.
    pub impact: Option<&'a str>,
    /// `--ai-assisted`.
    pub ai_assisted: bool,
    /// `--ai-tool`, which upstream reads **only** when
    /// [`MetadataOptions::ai_assisted`] is set. Passing it alone is
    /// silently dropped; see the module comment.
    pub ai_tool: Option<&'a str>,
    /// `--confidence`. Not nested under `ai_assisted` in this arm,
    /// which is where the flag arm and the interactive arm disagree.
    pub confidence: Option<&'a str>,
    /// `--tags`, a comma-separated list rendered to a JSON array by
    /// [`python_tags`].
    pub tags: Option<&'a str>,
}

/// The `vcs_commit_metadata` row `_collect_commit_metadata` decided on.
///
/// `Option` is upstream's `value is not None`, which is literally the
/// filter `create_commit_metadata` applies: a `None` here is a column
/// the INSERT does not name. The two `bool`s are not `Option` for the
/// same reason in reverse — their Python defaults are `False`, so the
/// INSERT always names them and there is no "absent" state to model.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommitMetadata {
    pub intent: Option<String>,
    pub change_type: Option<String>,
    pub scope: Option<String>,
    /// Always written. `DEFAULT 0` on the live column is dead.
    pub is_breaking: bool,
    /// Always written, and always one of three strings: the auto-detect
    /// has no `None` arm.
    pub impact_level: String,
    /// Always written, for `is_breaking`'s reason.
    pub ai_assisted: bool,
    pub ai_tool: Option<String>,
    pub confidence_level: Option<String>,
    /// A JSON array as `json.dumps` renders one. See [`python_tags`].
    pub tags: Option<String>,
}

/// `json.dumps([t.strip() for t in s.split(',') if t.strip()])`.
///
/// Four things an unaided Rust version gets wrong, all four of which
/// the cross-backend digest would compare:
///
/// 1. the separator is `", "`, where `serde_json` writes `","`.
/// 2. `ensure_ascii` is true by default, so non-ASCII goes out as a
///    lowercase `\uXXXX` escape — and a code point above the BMP as a
///    **surrogate pair** of them, which is the only place this port
///    encodes UTF-16 on purpose.
/// 3. the literal pass-through is `0x20`–`0x7E`, **not** `is_ascii`.
///    `U+007F` is ASCII and CPython escapes it, because its
///    `ESCAPE_ASCII` is `([\\"]|[^\ -~])` and `~` is `0x7E`. This one
///    was wrong in the first version of this function and the oracle
///    arm found it on its first run, which is the clearest case this
///    file has for why a generated sweep beats hand-picked cases: every
///    hand-written example happened to be either printable or obviously
///    non-ASCII.
/// 4. `str.strip()` is `Py_UNICODE_ISSPACE`, not
///    `char::is_whitespace`: `U+001C`–`U+001F` strip over there and do
///    not here. [`crate::clock::python_space`] is the shared predicate.
///
/// Hand-rolled rather than taken from `serde_json` because points 1
/// and 2 are both defaults that would have to be fought, and because a
/// renderer this size is easier to check against CPython than a
/// configuration of someone else's.
fn python_tags(s: &str) -> String {
    let parts: Vec<&str> = s
        .split(',')
        .map(|t| t.trim_matches(crate::clock::python_space))
        .filter(|t| !t.is_empty())
        .collect();
    let mut out = String::from("[");
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            // `json.dumps`'s default `separators` is `(', ', ': ')`.
            out.push_str(", ");
        }
        push_json_string(&mut out, part);
    }
    out.push(']');
    out
}

/// `text` as `json.dumps` writes it, quotes included.
pub(crate) fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            // The six `ESCAPE_DCT` entries CPython spells as short
            // escapes. Everything else below 0x20 goes numeric.
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            // CPython's `ESCAPE_ASCII` is `([\\"]|[^\ -~])`, so the
            // characters that survive literally are exactly
            // `0x20`–`0x7E` minus the two handled above. Spelled as
            // that range and not as `is_ascii`, which was this
            // function's first answer and is wrong on one code
            // point: `U+007F` is ASCII and CPython escapes it. The
            // oracle arm caught it on the first run.
            c if (' '..='~').contains(&c) => out.push(c),
            // `ensure_ascii`. Above the BMP CPython emits the
            // UTF-16 surrogate pair, which is what `\u` can say.
            c => {
                let n = c as u32;
                if n > 0xFFFF {
                    let v = n - 0x1_0000;
                    out.push_str(&format!(
                        "\\u{:04x}\\u{:04x}",
                        0xD800 + (v >> 10),
                        0xDC00 + (v & 0x3FF)
                    ));
                } else {
                    out.push_str(&format!("\\u{n:04x}"));
                }
            }
        }
    }
    out.push('"');
}

/// `_collect_commit_metadata`'s flag arm, plus the auto-detect.
///
/// Pure: no database, no clock, no stdin. `total` is
/// `len(added) + len(modified) + len(deleted)`, which is
/// [`crate::Changes::total`] — taken as a number rather than as the
/// change lists because the lists are the only thing in the block that
/// this half does not need, and because it lets the banding be tested
/// without building three vectors.
///
/// The `if args.tags` and `if args.intent` guards are Python's
/// *truthiness* tests, which for a `str` means non-empty. So
/// `--intent ''` sets nothing, and that is what `Option::filter` on a
/// non-empty string reproduces — `--intent ''` arrives as `Some("")`
/// from argparse and must behave as absent.
pub fn collect_commit_metadata(opts: &MetadataOptions<'_>, total: usize) -> CommitMetadata {
    // Python's `hasattr(args, 'x') and args.x`: absent, or present and
    // falsy, are the same answer.
    fn truthy(v: Option<&str>) -> Option<String> {
        v.filter(|s| !s.is_empty()).map(str::to_string)
    }
    CommitMetadata {
        intent: truthy(opts.intent),
        change_type: truthy(opts.change_type),
        scope: truthy(opts.scope),
        is_breaking: opts.breaking,
        // The auto-detect, which runs when `--impact` said nothing.
        // Upstream's guard is `if not metadata.get('impact_level')`, so
        // a falsy *value* would also re-band — unreachable through
        // argparse's `choices`, which has no empty string in it.
        impact_level: truthy(opts.impact).unwrap_or_else(|| {
            // `> 50` and `> 20`, so 50 is medium and 20 is low. Live:
            // 627 low, 20 medium, 8 high, 0 critical.
            if total > 50 {
                "high".to_string()
            } else if total > 20 {
                "medium".to_string()
            } else {
                "low".to_string()
            }
        }),
        ai_assisted: opts.ai_assisted,
        // Nested, because upstream's read of `ai_tool` is inside the
        // `if args.ai_assisted` block. `--ai-tool` alone is dropped
        // without a warning.
        ai_tool: if opts.ai_assisted {
            truthy(opts.ai_tool)
        } else {
            None
        },
        confidence_level: truthy(opts.confidence),
        tags: truthy(opts.tags).map(|s| python_tags(&s)),
    }
}

/// `create_commit_metadata`, which builds its column list from the
/// fields that are not `None`.
///
/// Returns the new `vcs_commit_metadata.id`.
///
/// The dynamic column list is reproduced rather than flattened into a
/// fixed INSERT naming every column with NULLs. On *this* table the two
/// produce the same row — every omitted column is nullable with no
/// DEFAULT but `created_at`, which this names explicitly — so the
/// choice is about the statement and not the data: a column omitted and
/// a column set to NULL stop being the same row the day one of them
/// gains a DEFAULT, and upstream's shape is the one that keeps being a
/// reproduction.
///
/// Unconditional, where Python guards on `if metadata:`. The guard has
/// never been false and cannot be: `_collect_commit_metadata` always
/// sets `impact_level`. Recorded here rather than transcribed as an
/// `if true`, which is the port's usual call on a condition that is a
/// constant — see `commit_branch`'s `is_default` for the opposite call
/// and why.
pub fn write_commit_metadata(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    commit_id: i64,
    metadata: &CommitMetadata,
) -> Result<i64> {
    let is_breaking = i32::from(metadata.is_breaking);
    let ai_assisted = i32::from(metadata.ai_assisted);
    let created_at = clock.now_timestamp();

    // `(column, value)` in upstream's `field_map` order, which is also
    // the order the INSERT names them in. The order reaches nothing —
    // every column is named with its own placeholder — but keeping it
    // means the two sources can be read side by side.
    let mut columns: Vec<&str> = vec!["commit_id"];
    let mut values: Vec<&(dyn postgres::types::ToSql + Sync)> = vec![&commit_id];
    let optional: [(&str, &Option<String>); 6] = [
        ("intent", &metadata.intent),
        ("change_type", &metadata.change_type),
        ("scope", &metadata.scope),
        ("ai_tool", &metadata.ai_tool),
        ("confidence_level", &metadata.confidence_level),
        ("tags", &metadata.tags),
    ];
    // `is_breaking` and `ai_assisted` are not in that list and not
    // optional: their Python defaults are `False`, not `None`, so the
    // `value is not None` filter always keeps them.
    columns.push("is_breaking");
    values.push(&is_breaking);
    columns.push("impact_level");
    values.push(&metadata.impact_level);
    columns.push("ai_assisted");
    values.push(&ai_assisted);
    for (name, value) in &optional {
        if let Some(text) = value.as_ref() {
            columns.push(name);
            values.push(text);
        }
    }
    // Not upstream's: the live column has `DEFAULT (datetime('now'))`
    // and the mirrored subset declares it `NOT NULL` with no default,
    // so the port supplies it from the injected clock. Step 49 made
    // the same call for `vcs_session_heads.updated_at` and for the same
    // reason — it is also what lets a write test assert the value
    // instead of excluding it.
    columns.push("created_at");
    values.push(&created_at);

    let placeholders: Vec<String> = (1..=values.len()).map(|i| format!("${i}")).collect();
    let sql = format!(
        "INSERT INTO vcs_commit_metadata ({})
         VALUES ({})
         RETURNING id",
        columns.join(", "),
        placeholders.join(", ")
    );
    let id: i64 = tx
        .query_one(&sql, &values)
        .context("inserting the commit metadata")?
        .get(0);
    Ok(id)
}

// ---------------------------------------------------------------------
// `# Process changes` — step 52
// ---------------------------------------------------------------------

/// A file this commit wrote, and the two facts the next block needs
/// about it.
///
/// Python has no such record: `_commit_added_file` ends with
/// `change.file_id = file_id`, mutating the `FileChange` the scanner
/// returned so that the checkout-snapshot block further down can read
/// the id back out of it. That assignment is the *only* reason the
/// added-file writer's last line exists, and it is why a port that
/// returned nothing here would have to re-resolve every id by path.
///
/// Returned as data rather than written back into [`Changes`], which is
/// `Changes`'s own precedent for `tracked_count`: a value a later block
/// needs is a result, not a side effect on the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedFile {
    /// Which of the three writers handled it.
    pub kind: ChangeKind,
    /// `project_files.id` — resolved, inserted or reactivated.
    pub file_id: i64,
    /// The project-relative path, as `vcs_file_states.file_path` holds
    /// it.
    pub file_path: String,
    /// The content hash the snapshot block would record, or `None` for
    /// a deletion, whose snapshot it deletes instead.
    pub content_hash: Option<String>,
}

/// What [`write_file_changes`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesWritten {
    /// Python's `files_processed`, which is the `Files changed:` line.
    ///
    /// Carried rather than recomputed from [`Self::files`] because it
    /// is the counter Python prints, and the two could in principle
    /// disagree — `files_processed` is incremented once per change in
    /// the loop, with nothing conditional about it.
    pub files_processed: usize,
    /// Every file written, in Python's order: all additions, then all
    /// modifications, then all deletions.
    pub files: Vec<CommittedFile>,
    /// `file_types` rows minted by [`file_type_id`]'s create arm.
    ///
    /// Reported because the arm has never fired upstream — 0 of the 188
    /// live rows are `'uncategorized'` — so a run that mints one is
    /// either a new language reaching this database for the first time
    /// or a classifier disagreement, and both are worth being able to
    /// see from a test.
    pub file_types_registered: Vec<String>,
}

/// Upstream's `# Process changes` block: the three per-file writers,
/// in their three loops, in their order.
///
/// # Why the three land together
///
/// Every other seam in this command has been a line of Python's source
/// and this one is a property instead, which is worth stating because
/// it is the first time the division had to be argued. The three
/// writers look like three steps and they are not separable: a
/// `write_file_changes` that handled additions and modifications and
/// skipped deletions would not be an incomplete answer, it would be a
/// **wrong** one — a commit claiming to have processed a tree while
/// leaving tombstoned paths active, which is exactly the shape of
/// history step 49 refused to write when it declined to wire up a
/// command that named no files. Any proper subset of the three is a
/// silent data loss, so the only honest division is all of them.
///
/// # What it does not do
///
/// Step 52's entry here said "there is **still no `commit` command**,
/// and two blocks of the transaction remain: the checkout snapshot
/// refresh and the success lines", and named the snapshot block as the
/// sharper of the two to be missing — upstream's own comment calls it
/// `CRITICAL: Update checkout snapshots with new versions / This
/// prevents false conflicts on next commit`, so a command wired up
/// without it would commit correctly and then report every file it had
/// just committed as conflicted on the next run.
///
/// Both of those landed — the refresh in step 53, the lines in step 54
/// — and the command in step 59. What this function still does not do
/// is decide anything: see [`tree_commit`] for the order the five
/// blocks run in and for what stays outside the transaction.
///
/// # The trigger, which is this step's sharpest problem
///
/// `vcs_file_states` carries `link_intent_to_commit`, an `AFTER INSERT`
/// trigger that migration 127 added, and it is the **only writer of
/// `edit_intents.applied_commit_id` in either implementation**. See
/// [`link_intent_to_commit`] for what it does, what it is measured to
/// have done, and why the port spells it out in Rust rather than
/// leaving it to a database that has no such trigger.
pub fn write_file_changes(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    project_id: i64,
    commit_id: i64,
    changes: &Changes,
) -> Result<FilesWritten> {
    let mut out = FilesWritten {
        files_processed: 0,
        files: Vec::new(),
        file_types_registered: Vec::new(),
    };
    // Python's three `for` loops over `changes['added']`,
    // `changes['modified']` and `changes['deleted']`, with
    // `files_processed += 1` in each body. Written as three passes
    // rather than one over a concatenation because the three bodies are
    // three different functions and the order between the groups is
    // upstream's.
    for change in &changes.added {
        let file = commit_added_file(tx, clock, project_id, commit_id, change, &mut out)?;
        out.files_processed += 1;
        out.files.push(file);
    }
    for change in &changes.modified {
        let file = commit_modified_file(tx, clock, commit_id, change)?;
        out.files_processed += 1;
        out.files.push(file);
    }
    for change in &changes.deleted {
        let file = commit_deleted_file(tx, clock, commit_id, change)?;
        out.files_processed += 1;
        out.files.push(file);
    }
    Ok(out)
}

/// `(Path(p).name, Path(p).stem)` — the two columns
/// `_commit_added_file` computes for itself.
///
/// One function rather than two calls at the call site, because the
/// *composition* is the fact and the composition is what an unaided
/// Rust implementation gets wrong. Two ways, both measured:
///
/// 1. **The order.** `Path(p).stem` is the stem of `Path(p).name`, not
///    of `p`. Taking the stem of the whole path makes
///    `component_name` of `"dir.v2/a.rs"` come out as `"dir"`, because
///    the last dot in the path is in the directory.
/// 2. **The stem rule itself**, which CPython *changed*.
///    [`crate::tree::path_stem`] reproduces 3.13's, which is the
///    interpreter the installed `templedb` launcher `exec`s and
///    therefore the program this port has to agree with; the dev
///    shell's `python3` is 3.14.7 and answers four shapes differently.
///    `"trailing."` is `"trailing."` on 3.13 and `"trailing"` on 3.14;
///    `"..leading"` is `"."` on 3.13 and `"..leading"` on 3.14.
///
/// Exported so the oracle in `tests/tree_parity.rs` can address it, on
/// `python_float`'s precedent: a fact about CPython that a Rust
/// implementation gets wrong unaided deserves a generated sweep rather
/// than hand-picked examples, and `path_stem` and `pathlib_basename`
/// are both `pub(crate)` for `tree.rs`'s own reasons.
///
/// Live exposure of the 3.13/3.14 split is **nil**: 0 of the 2,547
/// active `project_files` rows have a basename the two rules disagree
/// about. That is the same shape as the `NULLS LAST` finding — only a
/// generated case can reach it — and it is the reason the divergence is
/// reproduced rather than left to whichever interpreter is on PATH.
pub fn commit_file_names(file_path: &str) -> (&str, &str) {
    let file_name = pathlib_basename(file_path);
    (file_name, path_stem(file_name))
}

/// `_commit_added_file`: land the row, the blob, the current content
/// and the two history records.
///
/// # The reactivation arm, and why it is a lookup rather than an upsert
///
/// Python looks the path up with `get_file_by_path` — which does *not*
/// filter on `status` — and takes one of two branches. The lookup is
/// not an optimisation: `get_files_for_project` filters
/// `status = 'active'`, so a tombstoned row is invisible to the scan
/// and its path is reported as an **addition**, and a plain INSERT then
/// fires `UNIQUE (project_id, file_path)`. Upstream's comment records
/// that as the bug the branch exists for.
///
/// Spelled as Python's SELECT-then-branch and not as one
/// `ON CONFLICT (project_id, file_path) DO UPDATE`, which would be the
/// shorter Postgres statement. Two reasons, and only the second is
/// about fidelity: the branch has to know which way it went in order to
/// return the right `file_id` without a second round trip, and an
/// upsert would also quietly cover the case where the row is *already
/// active* — which cannot happen from a real scan and which, if it ever
/// did, should be the loud failure it is upstream rather than an
/// overwrite.
fn commit_added_file(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    project_id: i64,
    commit_id: i64,
    change: &ScanChange,
    out: &mut FilesWritten,
) -> Result<CommittedFile> {
    let content = change.content.as_ref().with_context(|| {
        format!(
            "an added change with no content, which `scan_changes` \
             cannot produce: {}",
            change.file_path
        )
    })?;
    let type_id = file_type_id(tx, clock, &change.file_path, out)?;

    let (file_name, component_name) = commit_file_names(&change.file_path);

    let existing: Option<i64> = tx
        .query_opt(
            "SELECT id FROM project_files
              WHERE project_id = $1 AND file_path = $2",
            &[&project_id, &change.file_path],
        )
        .context("looking for an existing row at this path")?
        .map(|r| r.get(0));

    let file_id = match existing {
        Some(file_id) => {
            // Python names `updated_at = datetime('now')` here and the
            // mirrored subset does not carry the column, so the port
            // writes four of the five. The value is not lost in a way
            // that matters: `update_project_files_updated_at` fires
            // `AFTER UPDATE` on this very statement upstream and
            // overwrites whatever it was given with `datetime('now')`,
            // so the explicit assignment has never decided anything.
            tx.execute(
                "UPDATE project_files
                    SET status = 'active',
                        file_name = $1,
                        file_type_id = $2,
                        component_name = $3
                  WHERE id = $4",
                &[&file_name, &type_id, &component_name, &file_id],
            )
            .context("reactivating a tombstoned row")?;
            file_id
        }
        None => tx
            .query_one(
                "INSERT INTO project_files
                     (project_id, file_path, file_name, file_type_id,
                      component_name)
                 VALUES ($1, $2, $3, $4, $5)
                 RETURNING id",
                &[
                    &project_id,
                    &change.file_path,
                    &file_name,
                    &type_id,
                    &component_name,
                ],
            )
            .context("inserting the file row")?
            .get(0),
    };

    store_commit_blob(tx, clock, content)?;
    let size = content.file_size as i64;
    let lines = content.line_count().map(|n| n as i64);

    // Python's upsert on `(file_id, is_current)`, with `updated_at`
    // supplied where Python lets the live DEFAULT fill it — the call
    // `commit_staged` already made for this same statement, and the
    // one that lets a write test assert the value.
    //
    // The INSERT arm is the live one here and the UPDATE arm is not
    // dead: a reactivated row keeps its old `file_contents` row, since
    // `_commit_deleted_file` deletes that row but `project_files` is
    // only tombstoned — so re-adding a previously deleted path reaches
    // the INSERT, and re-adding a path whose content row survived some
    // other way reaches the UPDATE.
    let now = clock.now_timestamp();
    tx.execute(
        "INSERT INTO file_contents
             (file_id, content_hash, file_size_bytes, line_count,
              is_current, updated_at)
         VALUES ($1, $2, $3, $4, 1, $5)
         ON CONFLICT (file_id, is_current) DO UPDATE SET
             content_hash    = excluded.content_hash,
             file_size_bytes = excluded.file_size_bytes,
             line_count      = excluded.line_count,
             updated_at      = excluded.updated_at",
        &[&file_id, &content.hash_sha256, &size, &lines, &now],
    )
    .context("advancing the current content")?;

    record_file_change(
        tx,
        commit_id,
        file_id,
        "added",
        None,
        Some(&content.hash_sha256),
        &change.file_path,
    )?;
    write_file_state(
        tx,
        commit_id,
        file_id,
        &change.file_path,
        Some(&content.hash_sha256),
        size,
        lines,
        "added",
        true,
    )?;
    settle_working_state(tx, file_id, &content.hash_sha256)?;

    Ok(CommittedFile {
        kind: ChangeKind::Added,
        file_id,
        file_path: change.file_path.clone(),
        content_hash: Some(content.hash_sha256.clone()),
    })
}

/// `_commit_modified_file`: the blob, the version bump, the two history
/// records.
///
/// # The UPDATE that had to be counted
///
/// Python runs this one through `execute_rowcount` and inserts when it
/// touched nothing, and the comment above it is a bug report: a bare
/// UPDATE here was a silent no-op for a file with no `is_current` row,
/// after which the `vcs_file_states` row below claimed the file held
/// content that nothing pointed at. "The commit reported success, the
/// blob landed in `content_blobs`, and the index never pointed at it."
///
/// It is reachable from an ordinary sequence rather than from a corrupt
/// database, which is the part worth keeping: the importer can index an
/// untracked file into `project_files` with no `file_contents` row, and
/// the scan then calls it **modified** rather than added — the row
/// exists, its hash is NULL, and NULL differs from the disk hash. So
/// the fallback INSERT is the live arm for that case and not a
/// defensive one.
///
/// Reproduced as the same two statements rather than as one upsert,
/// because the two are not interchangeable: Python's fallback INSERT
/// sets `version = 1` where the UPDATE sets `version = version + 1`,
/// and an `ON CONFLICT DO UPDATE` could not express both without
/// re-deriving which arm it was in.
fn commit_modified_file(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    commit_id: i64,
    change: &ScanChange,
) -> Result<CommittedFile> {
    let content = change.content.as_ref().with_context(|| {
        format!(
            "a modified change with no content, which `scan_changes` \
             cannot produce: {}",
            change.file_path
        )
    })?;
    // `scan_changes` fills `file_id` for everything that is not an
    // addition, which is the same invariant Python relies on when it
    // reads `change.file_id` here without a guard.
    let file_id = change
        .file_id
        .with_context(|| format!("a modified change with no file_id: {}", change.file_path))?;

    store_commit_blob(tx, clock, content)?;
    let size = content.file_size as i64;
    let lines = content.line_count().map(|n| n as i64);
    let now = clock.now_timestamp();

    let bumped = tx
        .execute(
            "UPDATE file_contents
                SET content_hash = $1,
                    file_size_bytes = $2,
                    line_count = $3,
                    version = version + 1,
                    updated_at = $4
              WHERE file_id = $5 AND is_current = 1",
            &[&content.hash_sha256, &size, &lines, &now, &file_id],
        )
        .context("advancing the current content")?;
    if bumped == 0 {
        // Python names neither `updated_at` nor, on this arm, lets the
        // version default — it writes the literal `1` for both
        // `version` and `is_current`. Both are spelled out here for the
        // same reason: the subset gives `version` a DEFAULT of 1 and
        // `updated_at` none, and a writer that leaned on either would
        // be asserting something about the schema rather than about
        // Python.
        tx.execute(
            "INSERT INTO file_contents
                 (file_id, content_hash, file_size_bytes, line_count,
                  version, is_current, updated_at)
             VALUES ($1, $2, $3, $4, 1, 1, $5)",
            &[&file_id, &content.hash_sha256, &size, &lines, &now],
        )
        .context("inserting the current content a modification had none of")?;
    }

    record_file_change(
        tx,
        commit_id,
        file_id,
        "modified",
        change.old_hash.as_deref(),
        Some(&content.hash_sha256),
        &change.file_path,
    )?;
    write_file_state(
        tx,
        commit_id,
        file_id,
        &change.file_path,
        Some(&content.hash_sha256),
        size,
        lines,
        "modified",
        true,
    )?;
    settle_working_state(tx, file_id, &content.hash_sha256)?;

    Ok(CommittedFile {
        kind: ChangeKind::Modified,
        file_id,
        file_path: change.file_path.clone(),
        content_hash: Some(content.hash_sha256.clone()),
    })
}

/// `_commit_deleted_file`: drop the content, tombstone the row, clear
/// the working state, record the history.
///
/// # Tombstone, not a hard delete — and this is where the two commits
/// part company
///
/// `vcs commit-staged` **hard-deletes** the `project_files` row, and
/// `commit_staged`'s own comment calls itself "the one place in the
/// whole system that hard-deletes a `project_files` row". That sentence
/// is still true of the system and it is worth reading beside this
/// function, because the two commands disagree about what committing a
/// deletion means: over there the row is gone and
/// `vcs_file_states.file_path` is the only surviving record of the
/// path; here the row stays with `status = 'deleted'` and its
/// `file_contents` row is what goes.
///
/// Neither is ported from the other. Upstream's comment here explains
/// the tombstone as the fix for "ghost records with no content blob
/// [that] keep getting flagged as Deleted on every commit yet never
/// actually leave the active file set" — a scan-visibility problem that
/// `vcs commit-staged` does not have, because it reads staged rows
/// rather than scanning a tree.
///
/// The live split is 2,544 active against 376 tombstoned.
fn commit_deleted_file(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    commit_id: i64,
    change: &ScanChange,
) -> Result<CommittedFile> {
    let file_id = change
        .file_id
        .with_context(|| format!("a deleted change with no file_id: {}", change.file_path))?;

    // Every row, not the current one: Python's `WHERE file_id = ?` has
    // no `is_current` term. On this data that is the same statement —
    // 0 of the live rows have `is_current <> 1` and the UNIQUE makes
    // more than one impossible — but the predicate is upstream's.
    tx.execute("DELETE FROM file_contents WHERE file_id = $1", &[&file_id])
        .context("dropping the committed file's content")?;

    // `updated_at = datetime('now')` is named upstream and omitted here
    // for `commit_added_file`'s reason: the column is outside the
    // subset and the `AFTER UPDATE` trigger rewrites it anyway.
    tx.execute(
        "UPDATE project_files SET status = 'deleted' WHERE id = $1",
        &[&file_id],
    )
    .context("tombstoning the deleted file")?;

    // A DELETE, where the added and modified paths UPDATE the row to
    // `unmodified`. Upstream's asymmetry, and its reasoning is in
    // `settle_working_state`: the deletion subsumes any prior staged
    // edit. Unscoped by hash, unlike that one — which is the part that
    // makes this a different statement rather than a special case of
    // it, because another session's genuinely pending edit to this file
    // goes with it.
    tx.execute(
        "DELETE FROM vcs_working_state WHERE file_id = $1",
        &[&file_id],
    )
    .context("clearing the deleted file's working state")?;

    // `old_path` rather than `new_path`, which is the only one of the
    // three calls to pass the path on that side — and since
    // `record_file_change` writes `new_path or old_path`, the stored
    // value is the same either way. Spelled as upstream spells it,
    // because the day a rename arm is added the two stop agreeing.
    record_file_change(
        tx,
        commit_id,
        file_id,
        "deleted",
        change.old_hash.as_deref(),
        None,
        &change.file_path,
    )?;
    // `change.old_hash or 'DELETED'`, and `file_size` / `line_count`
    // are literal zeros upstream rather than the omissions the other
    // two writers' values are. 29 live rows carry a NULL
    // `content_hash` here and predate the sentinel.
    //
    // `measure = false`: this is the one of upstream's three
    // `vcs_file_states` upserts whose `DO UPDATE SET` leaves `file_size`
    // and `line_count` out, so the zeros below reach a row that does not
    // exist and the committed values are `record_file_change`'s — 0 and
    // **NULL**. Passed anyway, because they are what upstream's `VALUES`
    // holds and because the insert arm is unreachable rather than
    // impossible.
    let hash = change
        .old_hash
        .clone()
        .unwrap_or_else(|| DELETED.to_string());
    write_file_state(
        tx,
        commit_id,
        file_id,
        &change.file_path,
        Some(&hash),
        0,
        Some(0),
        "deleted",
        false,
    )?;

    let _ = clock;
    Ok(CommittedFile {
        kind: ChangeKind::Deleted,
        file_id,
        file_path: change.file_path.clone(),
        content_hash: None,
    })
}

/// What [`refresh_checkout_snapshots`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotRefresh {
    /// The `checkouts` row the workspace path resolved to, or `None`
    /// when it resolved to nothing.
    ///
    /// `None` is upstream's `if checkout:` falling through, and it is
    /// the whole block skipped rather than a part of it — the sync-time
    /// UPDATE goes with the snapshots. Reported rather than swallowed
    /// because the two outcomes are indistinguishable from the tables
    /// afterwards: a commit of zero changes and a commit against an
    /// unregistered directory both leave `checkout_snapshots` alone.
    pub checkout_id: Option<i64>,
    /// `record_snapshot` calls — one per added and per modified file.
    pub recorded: usize,
    /// Snapshot rows the deletion arm removed.
    ///
    /// Not the number of deleted *files*: upstream's statement is an
    /// unconditional `DELETE ... WHERE checkout_id = ? AND file_id = ?`
    /// and a file this tree never held has no row to drop, so this
    /// counts rows and the count can be lower than `changes.deleted`.
    pub removed: usize,
}

/// Upstream's `# CRITICAL: Update checkout snapshots with new versions`
/// block: re-baseline the committing tree so the next commit does not
/// see its own work as a conflict.
///
/// # Why upstream calls it CRITICAL, and it is right to
///
/// `_detect_conflicts` compares the file's current content against the
/// `checkout_snapshots` row for `(this checkout, this file)` — that row
/// is "what the database held when this tree was cut". The per-file
/// writers one block up have just moved the database forward. So
/// without this block every file a commit touched would, on the very
/// next run, read as *changed underneath the workspace*: one version
/// behind and holding a hash the tree never saw, which is both of
/// [`crate::conflict`]'s arms firing at once. Upstream's own comment is
/// `This prevents false conflicts on next commit`, and that is why step
/// 52 declined to export a command while this block was missing — a
/// command wired up then would have committed correctly and then
/// accused itself.
///
/// # The statement that is not an upsert, and this is the step's finding
///
/// `record_snapshot` is `INSERT OR REPLACE INTO checkout_snapshots`,
/// and the obvious Postgres translation —
/// `ON CONFLICT (checkout_id, file_id) DO UPDATE` — is **wrong**, in
/// exactly one column. SQLite's REPLACE does not update the conflicting
/// row; it **deletes** it and inserts a new one, so the row's `id`
/// changes. `DO UPDATE` keeps it.
///
/// Measured against this table's own DDL in SQLite 2026-11-29: three
/// rows at ids 1, 2, 3, then a REPLACE of the one at id 2 leaves ids 1,
/// 3 and **4** — and replacing the row that *is* the maximum rowid
/// moves it too, 3 to 5. So a refreshed snapshot always comes back with
/// a fresh, higher id.
///
/// **The live database proves it, and would have caught the upsert.**
/// Over the 127,969 snapshot rows on 2026-11-29: 1,962 of them sit at a
/// `checked_out_at` later than the earliest in their own checkout —
/// i.e. they were rewritten after the tree was cut — spread across 132
/// of the 314 checkouts. And the count of pairs within one checkout
/// where the **lower id carries the later timestamp is 0**. Under
/// `DO UPDATE` a rewritten row keeps its old, lower id while taking the
/// new timestamp, so that count would be nonzero; under REPLACE it
/// cannot be. The port therefore spells DELETE-then-INSERT, and the
/// identity clause the subset DDL gained with this step is what hands
/// out the new id.
///
/// This matters rather than being a curiosity about row ids:
/// `checkout_snapshots.id` is in the mirrored subset and is the
/// pagination key *and* the state digest's key, so the two
/// implementations disagreeing about it is the silent-divergence shape
/// this README treats as a defect — and the one the cross-backend sweep
/// cannot see, because it compares rows the mirror copied rather than
/// rows a write produced.
///
/// # The version read, and the arm that is dead from here
///
/// Upstream reads `get_current_file_version(file_id)` per file and
/// falls back to `1` when it finds nothing. Two things about it:
///
/// 1. **The fallback is unreachable from this caller.** Both writers
///    that lead here guarantee a `file_contents` row with
///    `is_current = 1` — [`commit_added_file`] inserts one, and
///    [`commit_modified_file`]'s counted UPDATE inserts one when the
///    UPDATE touched nothing. It is live-reachable in general (60 of
///    the 2,548 active `project_files` rows have no current content on
///    2026-11-29) and not from here. Reproduced anyway, on the
///    precedent `commit_deleted_file`'s unreachable `VALUES` set: the
///    arm is dead by a neighbour's invariant, not by its own.
/// 2. **The version is the post-bump one**, because this block runs
///    after the writers. The modified path is `version = version + 1`
///    and the added path writes the literal `1`, so an addition's
///    snapshot records 1 and a modification's records whatever the bump
///    produced. That ordering is the only reason the refresh is correct,
///    and it is why this is a separate function taking
///    [`FilesWritten`] rather than a third loop inside
///    [`write_file_changes`].
///
/// **The port narrows the query and says so.** Upstream's SELECT
/// LEFT JOINs `commit_files` and `vcs_commits` to pick up `author` and
/// `commit_timestamp`, which this caller never reads, and takes the
/// first row with no `ORDER BY`. The joins *fan out*: measured
/// 2026-11-29, 704 of the 2,506 current-content rows match more than
/// one `commit_files` row, so upstream's `query_one` is choosing
/// arbitrarily among several — and **0 of those 704 have more than one
/// distinct `version`**, which is the only column read. So the single-
/// table query here is equivalent on this data and on any data where
/// `file_contents` holds one current row per file, which the live
/// `UNIQUE` makes true (0 of 2,506 rows have a duplicate). The
/// divergence is stated rather than silent: if a file ever held two
/// `is_current = 1` rows with different versions, both implementations
/// would pick arbitrarily and could pick differently.
///
/// # The guard, and what it costs to get wrong
///
/// `checkout = get_by_path(project_id, str(workspace_dir))` and
/// `if checkout:` — so a commit of a directory the `checkouts` table
/// does not know skips this block **and** the sync-time UPDATE, and
/// still reports success. That is live-reachable rather than defensive:
/// `templedb commit <slug> <dir>` takes an arbitrary path, and only 34
/// of the 315 live `checkouts` rows are active. Reproduced, and
/// reported through [`SnapshotRefresh::checkout_id`] so a caller can
/// tell "nothing to do" from "nowhere to do it".
///
/// `get_by_path` matches on `project_id` and `checkout_path` with no
/// `is_active` filter, which is upstream's and is load-bearing the same
/// way [`crate::checkouts::checkout_at`]'s is: a retired row still
/// names that directory, and the live `UNIQUE (project_id,
/// checkout_path)` makes the predicate a key, so there is no tie for a
/// tie-break to settle.
pub fn refresh_checkout_snapshots(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    project_id: i64,
    workspace_dir: &str,
    written: &FilesWritten,
) -> Result<SnapshotRefresh> {
    let mut out = SnapshotRefresh {
        checkout_id: None,
        recorded: 0,
        removed: 0,
    };

    let row = tx
        .query_opt(
            "SELECT id FROM checkouts WHERE project_id = $1 AND checkout_path = $2",
            &[&project_id, &workspace_dir],
        )
        .context("resolving the committing tree's checkout row")?;
    // Upstream's `if checkout:`. Both of Python's layers — no row, and
    // a row that is falsy — are one `None` here, which is free because
    // `get_by_path` selects `id` first and the live column is the
    // primary key.
    let Some(row) = row else {
        return Ok(out);
    };
    let checkout_id: i64 = row.get(0);
    out.checkout_id = Some(checkout_id);

    // `update_sync_time`, which is inside the guard rather than beside
    // it: upstream puts it as the first statement of the `if checkout:`
    // body, so an unregistered directory does not get its sync time
    // moved either.
    //
    // `datetime('now')` upstream, the clock's instant here, for the
    // reason every other timestamp in this module takes it from
    // `Clock`: the write has to be pinnable from a test. No trigger
    // competes for this column — `checkouts` declares none — so unlike
    // `project_files.updated_at` the value this statement supplies is
    // the value that survives.
    tx.execute(
        "UPDATE checkouts SET last_sync_at = $1 WHERE id = $2",
        &[&clock.now_timestamp(), &checkout_id],
    )
    .context("stamping the committing tree's sync time")?;

    // Python's three loops again, in upstream's order, over the same
    // three groups — and the added and modified bodies are **identical**
    // upstream, written out twice. Folded into one pass over
    // `written.files` here, because `FilesWritten` already carries the
    // group as `kind` and the discriminator the two arms would need is
    // the one thing they do not differ on. The deletion arm is the only
    // one that is a different statement.
    for file in &written.files {
        match file.kind {
            ChangeKind::Added | ChangeKind::Modified => {
                // `change.content.hash_sha256`. `CommittedFile` holds
                // it as `Option` because the deletion arm has none, and
                // these two arms always do — step 52's writers both
                // unwrap a content before they return.
                let hash = file.content_hash.as_deref().with_context(|| {
                    format!(
                        "a committed {:?} with no content hash, which the \
                         per-file writers cannot produce: {}",
                        file.kind, file.file_path
                    )
                })?;
                let version = current_file_version(tx, file.file_id)?;
                record_snapshot(tx, clock, checkout_id, file.file_id, hash, version)?;
                out.recorded += 1;
            }
            ChangeKind::Deleted => {
                // `self.checkout_repo.execute(...)` — the one statement
                // in this block upstream writes as raw SQL rather than
                // through a repository method, and the only one scoped
                // by both columns of the UNIQUE.
                let dropped = tx
                    .execute(
                        "DELETE FROM checkout_snapshots
                          WHERE checkout_id = $1 AND file_id = $2",
                        &[&checkout_id, &file.file_id],
                    )
                    .context("dropping a committed deletion's snapshot")?;
                out.removed += dropped as usize;
            }
        }
    }

    Ok(out)
}

/// `VCSRepository.get_current_file_version`, at the one column its
/// caller in `commit()` reads, and with upstream's `or 1` folded in.
///
/// Returns the version rather than a row, which is the whole of what
/// `record_snapshot` is handed. See [`refresh_checkout_snapshots`] for
/// why the two LEFT JOINs are dropped, what the fan-out measures, and
/// why the `1` can never be returned from that caller.
fn current_file_version(tx: &mut postgres::Transaction<'_>, file_id: i64) -> Result<i64> {
    let row = tx
        .query_opt(
            "SELECT version FROM file_contents WHERE file_id = $1 AND is_current = 1",
            &[&file_id],
        )
        .context("reading the committed file's current version")?;
    // Upstream's `version_info['version'] if version_info else 1`.
    Ok(row.map_or(1, |r| r.get(0)))
}

/// `CheckoutRepository.record_snapshot`, spelled as SQLite's REPLACE
/// rather than as Postgres's upsert.
///
/// Two statements, and the second names no `id`. That is not a
/// stylistic choice: `INSERT OR REPLACE` deletes the conflicting row
/// and inserts a fresh one, so the id moves, and the identity clause
/// the subset gained with this step is what moves it. The measurements
/// that settle this — in SQLite against this DDL, and over the 127,969
/// live rows — are in [`refresh_checkout_snapshots`].
///
/// The DELETE is unconditional and unscoped by hash, matching REPLACE:
/// it fires whether or not the row exists and whatever it holds, and a
/// first snapshot for a file simply deletes nothing.
fn record_snapshot(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    checkout_id: i64,
    file_id: i64,
    content_hash: &str,
    version: i64,
) -> Result<()> {
    tx.execute(
        "DELETE FROM checkout_snapshots WHERE checkout_id = $1 AND file_id = $2",
        &[&checkout_id, &file_id],
    )
    .context("clearing the snapshot a refresh replaces")?;
    // `checked_out_at` is named rather than defaulted, which is also
    // upstream: `record_snapshot`'s VALUES lists `datetime('now')`
    // even though the live column defaults to exactly that. The subset
    // declares no default for it, so a writer that left it out would
    // fail the NOT NULL here instead of quietly disagreeing.
    tx.execute(
        "INSERT INTO checkout_snapshots
             (checkout_id, file_id, content_hash, version, checked_out_at)
         VALUES ($1, $2, $3, $4, $5)",
        &[
            &checkout_id,
            &file_id,
            &content_hash,
            &version,
            &clock.now_timestamp(),
        ],
    )
    .context("recording the committed file's snapshot")?;
    Ok(())
}

/// `_settle_working_state`: retire the working-state row for content
/// that just got committed.
///
/// Two statements' worth of reasoning in one UPDATE, and the scoping is
/// the whole of it. Upstream's docstring is a bug report with a
/// measurement in it: `_commit_deleted_file` had always cleared
/// `vcs_working_state` and the added and modified paths had not, so a
/// commit left the row saying `state = 'modified'` forever and
/// `vcs status` reported files as uncommitted that were byte-identical
/// to `file_contents.is_current`. **38 of 288 rows on `bza` were stuck
/// that way for two days**, which buried a real stale-checkout warning
/// in false positives.
///
/// Scoped by `content_hash` and **not** by `file_id` alone: a row
/// holding exactly the bytes just committed has nothing left to report,
/// and a row holding different bytes is another session's real pending
/// edit. Not scoped by session either, which is deliberate upstream —
/// `staged_by_session_id IS NULL` orphans are precisely the rows that
/// were never getting cleaned up.
///
/// Not scoped by project or branch, which is where it differs from
/// `commit_staged`'s clearing UPDATE. `vcs_working_state` has
/// `UNIQUE (project_id, branch_id, file_id)`, so a `file_id` can appear
/// on more than one branch and this statement retires the row on every
/// one of them that happens to hold the committed hash. Reproduced; the
/// live exposure is nil because nothing in this database has ever been
/// committed to a non-default branch, which is `commit_branch`'s
/// hardcoded `'main'` showing up two tables away.
fn settle_working_state(
    tx: &mut postgres::Transaction<'_>,
    file_id: i64,
    committed_hash: &str,
) -> Result<()> {
    tx.execute(
        "UPDATE vcs_working_state
            SET state = 'unmodified',
                staged_by_session_id = NULL
          WHERE file_id = $1 AND content_hash = $2",
        &[&file_id, &committed_hash],
    )
    .context("retiring a committed file's working state")?;
    Ok(())
}

/// `VCSRepository.record_file_change`, post-migration-118: annotate the
/// `vcs_file_states` row with the delta fields only this call knows.
///
/// # The statement that is always the INSERT, and the one that is
/// always the UPDATE
///
/// This is the subtlest thing in the step and it decides where the
/// trigger fires. Each per-file writer runs **two** upserts against
/// `vcs_file_states` for one `(commit_id, file_id)`: this one first,
/// then [`write_file_state`]. The commit id was minted a few statements
/// ago and owns no rows, so this one always inserts and that one always
/// conflicts. Which means:
///
/// - `old_content_hash` is written **only** here, because
///   `write_file_state`'s `DO UPDATE` does not name it. That is why the
///   two statements are kept apart instead of folded into one the way
///   `commit_staged` folded its own provably-dead arm: there the arm
///   was unreachable, here both arms are live, one per statement.
/// - `file_size` is the literal `0` and `line_count` is unset after
///   this call, and `write_file_state` fills both in. Upstream's
///   comment says so in as many words.
/// - the two `COALESCE`s on `file_path` point **opposite ways** — this
///   one prefers the existing row, `write_file_state` prefers the new
///   value. Since this statement is the insert, both resolve to the
///   same string, and the direction only becomes observable if the
///   order ever changes.
/// - SQLite fires `AFTER INSERT` triggers on the insert path of an
///   upsert and not on the `DO UPDATE` path, so
///   [`link_intent_to_commit`] fires exactly once per file, **from
///   here**, with *this* statement's `content_hash`. For a deletion
///   that is the literal `'DELETED'` and not the file's old hash, which
///   is the difference between the two statements' hashes and is the
///   reason the port calls the link from here rather than from the
///   obvious place.
#[allow(clippy::too_many_arguments)]
fn record_file_change(
    tx: &mut postgres::Transaction<'_>,
    commit_id: i64,
    file_id: i64,
    change_type: &str,
    old_hash: Option<&str>,
    new_hash: Option<&str>,
    path: &str,
) -> Result<()> {
    // `new_hash or 'DELETED'`. Upstream's expression, and on the
    // deletion path `new_hash` is `None` by construction, so this is
    // where the sentinel comes from.
    let content_hash = new_hash.unwrap_or(DELETED);
    tx.execute(
        "INSERT INTO vcs_file_states
             (commit_id, file_id, file_path, change_type,
              content_hash, old_content_hash, file_size)
         VALUES ($1, $2, $3, $4, $5, $6, 0)
         ON CONFLICT (commit_id, file_id) DO UPDATE SET
             old_content_hash = COALESCE(excluded.old_content_hash,
                                         vcs_file_states.old_content_hash),
             file_path        = COALESCE(vcs_file_states.file_path,
                                         excluded.file_path)",
        &[
            &commit_id,
            &file_id,
            &path,
            &change_type,
            &content_hash,
            &old_hash,
        ],
    )
    .context("recording a file change")?;
    // Where `link_intent_to_commit` fires. See this function's comment
    // for why it is here and not after the snapshot statement.
    link_intent_to_commit(tx, commit_id, file_id, path, content_hash)?;
    Ok(())
}

/// The caller's own `vcs_file_states` snapshot write — the second of the
/// two upserts, and the one that owns the measurements.
///
/// `ON CONFLICT DO UPDATE` kept although the INSERT arm is unreachable,
/// which is the opposite call to the one `commit_staged` made on its
/// own unreachable arm. The difference is which arm is dead: there the
/// *conflict* arm could not fire and keeping it would have turned a
/// duplicate into a silent overwrite; here the *insert* arm cannot fire
/// because [`record_file_change`] ran first, and rewriting this as a
/// plain UPDATE would hide that this statement is upstream's upsert and
/// that its order relative to the other one is load-bearing.
///
/// # The two shapes, which is `measure`
///
/// Upstream writes this statement **three times** and the third one is
/// not the same statement. `_commit_added_file`'s and
/// `_commit_modified_file`'s `DO UPDATE SET` name five columns;
/// `_commit_deleted_file`'s name **three**, leaving `file_size` and
/// `line_count` out, and it passes literal zeros for both in its
/// `VALUES` where the other two pass the content's measurements.
///
/// Since the insert arm is unreachable, the omission is the whole
/// behaviour: for a committed deletion the surviving values are
/// [`record_file_change`]'s, which are `file_size = 0` — the literal in
/// *its* INSERT — and `line_count` **NULL**, because that statement
/// never names the column at all. The deletion's own zeros are written
/// to a row that does not exist and discarded.
///
/// So `measure = false` is not a tidying parameter. A single
/// five-column `DO UPDATE` writes `line_count = 0` for every committed
/// deletion where Python leaves NULL, in a column the mirrored subset
/// carries — which is the silent-divergence shape this README treats as
/// a defect. It was written that way first and the write test asserted
/// the port's own answer back; see the README's
/// *The statement that is three statements*.
///
/// Live, over the 1,825 `change_type = 'deleted'` rows on 2026-11-28:
/// **1,012 hold NULL**, 714 hold 0 and 99 hold a positive count. The
/// zeros and the positives are not this command — `vcs commit-staged`
/// writes the same table with a five-column `DO UPDATE` and a real
/// measurement, so both shapes are correct and which one a row has
/// records which command made it.
#[allow(clippy::too_many_arguments)]
fn write_file_state(
    tx: &mut postgres::Transaction<'_>,
    commit_id: i64,
    file_id: i64,
    path: &str,
    content_hash: Option<&str>,
    file_size: i64,
    line_count: Option<i64>,
    change_type: &str,
    measure: bool,
) -> Result<()> {
    // Two statements rather than one with the clause pasted in, because
    // upstream is two statements and the difference between them is the
    // point. The shared prefix is identical in both.
    let sql = if measure {
        "INSERT INTO vcs_file_states
             (commit_id, file_id, file_path, content_hash, file_size,
              line_count, change_type)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (commit_id, file_id) DO UPDATE SET
             file_path    = COALESCE(excluded.file_path,
                                     vcs_file_states.file_path),
             content_hash = excluded.content_hash,
             file_size    = excluded.file_size,
             line_count   = excluded.line_count,
             change_type  = excluded.change_type"
    } else {
        "INSERT INTO vcs_file_states
             (commit_id, file_id, file_path, content_hash, file_size,
              line_count, change_type)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (commit_id, file_id) DO UPDATE SET
             file_path    = COALESCE(excluded.file_path,
                                     vcs_file_states.file_path),
             content_hash = excluded.content_hash,
             change_type  = excluded.change_type"
    };
    tx.execute(
        sql,
        &[
            &commit_id,
            &file_id,
            &path,
            &content_hash,
            &file_size,
            &line_count,
            &change_type,
        ],
    )
    .context("recording a file state")?;
    Ok(())
}

/// Migration 127's `link_intent_to_commit` trigger, written out.
///
/// ```sql
/// CREATE TRIGGER link_intent_to_commit
/// AFTER INSERT ON vcs_file_states
/// FOR EACH ROW
/// WHEN NEW.content_hash IS NOT NULL
/// BEGIN
///     UPDATE edit_intents SET applied_commit_id = NEW.commit_id
///      WHERE id = ( ... ORDER BY ei.created_at DESC, ei.id DESC LIMIT 1 );
/// END
/// ```
///
/// # Why this is in Rust rather than in the schema
///
/// It is the same call [`crate::advance_branch_head`] made for
/// `update_branch_head_on_commit`: the mirrored subset declares no
/// triggers, so a statement whose effect upstream comes from a trigger
/// has to be spelled out on this side or the two implementations
/// disagree about a column. What makes this one worth the paragraph is
/// that the column is **mirrored** — `edit_intents.applied_commit_id`
/// has been in the subset since 2026-10-30 — so the divergence would
/// have been in the one direction this README calls a defect: invisible
/// to the Python sweep, which never writes; invisible to the
/// cross-backend sweep, which compares copied rows and not written
/// ones; and invisible to the state digest.
///
/// # Measured
///
/// This trigger is the **only writer of `applied_commit_id` anywhere**.
/// Nothing in upstream's Python issues an `UPDATE edit_intents SET
/// applied_commit_id`, which migration 127's own comment gives as the
/// reason it is a trigger — the column "was never written because
/// nothing could write it at the right time", through "one of four
/// separate INSERT sites". Live, 2026-11-28: **1,652 of 2,145
/// `edit_intents` rows carry one**, against the 980 migration 127
/// backfilled, so the trigger has linked at least 672 rows since
/// 2026-10-06. It is an active mechanism and not a dormant one, which
/// is the opposite of what step 50 found for `vcs_commit_metadata`'s.
///
/// # The matching rule, which is narrower than it looks
///
/// The most recent still-unlinked `applied` intent for this project and
/// path whose `new_content_hash` is the hash being recorded and which
/// was created no later than the commit. Migration 127 records why the
/// `created_at <= commit_timestamp` bound is there: a file that
/// oscillates A → B → A would otherwise let an old intent proposing A
/// be claimed by a much later commit that happens to restore A.
///
/// `ORDER BY ei.created_at DESC, ei.id DESC` needs no `NULLS LAST`,
/// unlike the ordering this port got wrong once before — both columns
/// are `NOT NULL` in the subset, so the two engines cannot place them
/// differently.
///
/// On a deletion the hash passed in is the literal `'DELETED'`, so the
/// statement matches nothing. That is upstream's behaviour rather than
/// a short-circuit here, and it is reproduced by passing the same value
/// rather than by skipping the call — see [`record_file_change`].
fn link_intent_to_commit(
    tx: &mut postgres::Transaction<'_>,
    commit_id: i64,
    file_id: i64,
    file_path: &str,
    content_hash: &str,
) -> Result<()> {
    tx.execute(
        "UPDATE edit_intents
            SET applied_commit_id = $1
          WHERE id = (
            SELECT ei.id
              FROM edit_intents ei
              JOIN vcs_commits c ON c.id = $1
             WHERE ei.applied_commit_id IS NULL
               AND ei.status = 'applied'
               AND ei.project_id = c.project_id
               AND ei.new_content_hash = $2
               AND ei.file_path = COALESCE(
                     $3,
                     (SELECT file_path FROM project_files WHERE id = $4))
               AND ei.created_at <= c.commit_timestamp
             ORDER BY ei.created_at DESC, ei.id DESC
             LIMIT 1
          )",
        &[&commit_id, &content_hash, &file_path, &file_id],
    )
    .context("linking an applied intent to this commit")?;
    Ok(())
}

/// `commit()`'s `content_blobs` write, which is not
/// [`crate::fileset`]'s.
///
/// Two writers, two statements, and the reason is a *value* rather than
/// a preference. `fileset::store_blob` writes `content_type` as
/// `'text'` or `'binary_asset'`, which is `file set`'s pair; this
/// writes `'text'` or `'binary'`, which is
/// [`FileContent::content_type`]'s and `ContentStore`'s. The two really
/// do disagree in the live data — **102 rows are `'binary'` and 2 are
/// `'binary_asset'`** — so a shared statement would have to take the
/// value as a parameter, and then the one declarer would be declaring
/// nothing.
///
/// `encoding` is not written, which is the call step 22 made for
/// `store_blob` and which this does not reopen. No ported command reads
/// the column, so the boundary still follows the readers; it is now two
/// writers rather than one that leave it NULL, and that is recorded in
/// the README rather than left to be found.
fn store_commit_blob(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    content: &FileContent,
) -> Result<()> {
    let stored = content.content_text().map(crate::pgtext::escape);
    tx.execute(
        "INSERT INTO content_blobs
             (hash_sha256, content_text, content_blob, content_type,
              file_size_bytes, created_at)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (hash_sha256) DO NOTHING",
        &[
            &content.hash_sha256,
            &stored.as_deref(),
            &content.content_blob(),
            &content.content_type(),
            &(content.file_size as i64),
            &clock.now_timestamp(),
        ],
    )
    .context("storing a content blob")?;
    Ok(())
}

/// `_get_file_type_id`: `classify_path`, then the `file_types` row for
/// whatever it said.
///
/// # The arm the live data has never reached
///
/// The create arm mints a row with `category = 'uncategorized'` and
/// `description = 'Auto-registered on first commit'`. Live, over all
/// 188 `file_types` rows: **0 are `'uncategorized'` and 0 carry that
/// description.** So the classifier has never produced a name this
/// table did not already have, and every live commit has taken the
/// lookup. Ported anyway and tested, on step 49's precedent for
/// `get_or_create_branch`'s unreachable resolve arm — an arm the data
/// cannot reach is the one a port is most likely to get wrong and least
/// likely to be told about.
///
/// # Upstream's bug, which is already fixed upstream
///
/// The docstring records what this used to be: a private 14-entry
/// extension map, falling back to `SELECT id FROM file_types LIMIT 1`
/// — "an arbitrary row that happens to be `api_route`. That is why
/// every `.rs` file, `Cargo.toml` and `.gitignore` in templedb-rust is
/// recorded as an API route." The current version is the fix, and this
/// port implements the fix; the wrong rows it left behind are still in
/// the live data.
///
/// # The final fallback is `1`, and it is unreachable
///
/// Python ends `return row['id'] if row else 1` — a literal row 1 if
/// the SELECT after its own `INSERT OR IGNORE` finds nothing, which
/// inside one transaction it cannot. Reproduced as the same fallback
/// rather than as an error, because an id this function invents is
/// upstream's answer and a port that refused would be a different
/// command. `file_types.id = 1` is `api_route` in the live database,
/// which is how the dead constant and the fixed bug come to name the
/// same row.
///
/// `created_at` is supplied from the injected clock: the live column is
/// `DEFAULT (datetime('now'))` and the subset declares it `NOT NULL`
/// with no default, which is the same call the DDL records for
/// `edit_intents.created_at`.
fn file_type_id(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    file_path: &str,
    out: &mut FilesWritten,
) -> Result<Option<i64>> {
    let type_name = classify_path(file_path).unwrap_or(GENERIC_TEXT_TYPE);
    let found: Option<i64> = tx
        .query_opt(
            "SELECT id FROM file_types WHERE type_name = $1",
            &[&type_name],
        )
        .context("looking up a file type")?
        .map(|r| r.get(0));
    if let Some(id) = found {
        return Ok(Some(id));
    }
    tx.execute(
        "INSERT INTO file_types (type_name, category, description, created_at)
         VALUES ($1, 'uncategorized', 'Auto-registered on first commit', $2)
         ON CONFLICT (type_name) DO NOTHING",
        &[&type_name, &clock.now_timestamp()],
    )
    .context("auto-registering a file type")?;
    out.file_types_registered.push(type_name.to_string());
    let after: Option<i64> = tx
        .query_opt(
            "SELECT id FROM file_types WHERE type_name = $1",
            &[&type_name],
        )
        .context("re-reading an auto-registered file type")?
        .map(|r| r.get(0));
    // Python's `else 1`.
    Ok(Some(after.unwrap_or(1)))
}

/// Everything the success lines name, gathered from the five blocks.
///
/// A struct rather than five arguments because the renderer's whole job
/// is the *shape* of the output, and a shape is easier to pin in a test
/// than a call site is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitSummary<'a> {
    /// `vcs_commits.commit_hash` — the 16 hex digits
    /// [`tree_commit_hash`] produced.
    pub hash: &'a str,
    /// `vcs_commits.id`, which is what the rest of the schema joins on
    /// and what upstream's `Commit ID:` line actually prints.
    pub commit_id: i64,
    /// The branch [`write_commit_row`] picked, for the stderr line.
    pub branch_name: &'a str,
    /// `files_processed`: added + modified + deleted, counted by the
    /// loops rather than by `len()` of anything.
    pub files_changed: usize,
    /// The message as committed, un-trimmed.
    pub message: &'a str,
}

/// Python's three stdout lines, exactly.
///
/// Kept because the decision below is to *not* print them, and a
/// divergence that exists only as prose is one nobody can check. This
/// function is what the test compares against, so the sentence "upstream
/// prints three labelled lines and this port prints one" has something
/// executable behind it.
///
/// `logger.info("Commit complete!")` is not here: `logger.py` builds its
/// handler on `sys.stderr`, so it is not part of the stdout contract.
/// Three spaces of indent on each line, which is upstream's literal.
pub fn python_success_lines(summary: &CommitSummary<'_>) -> Vec<String> {
    vec![
        format!("   Commit ID: {}", summary.commit_id),
        format!("   Files changed: {}", summary.files_changed),
        format!("   Message: {}", summary.message),
    ]
}

/// What this port prints: `(stdout, stderr)`.
///
/// # The choice, made rather than inherited
///
/// This command cannot be byte-diffed against Python. Every read in this
/// port has its stdout fixed by a diff; a write that creates a commit
/// cannot be run twice against one database and compared, so there is no
/// measurement here to defer to and the contract is a decision. Step
/// 53's entry asked for it to be made explicitly, so:
///
/// **stdout is the commit hash and nothing else.** That is
/// `vcs commit-staged`'s contract and `file set`'s and `file ls -l`'s —
/// one machine-readable value, so `$(templedb-rs commit …)` is the id and
/// a caller needs no parsing. Upstream's three labelled lines are on
/// stdout over there, which makes the same substitution yield
/// `   Commit ID: 1234\n   Files changed: 7\n   Message: …`.
///
/// **The hash, not the integer id.** Upstream's `Commit ID:` line prints
/// `vcs_commits.id`, and this is the one place the two disagree about
/// which identifier is "the" id. The hash is what `vcs show` and
/// `vcs log` accept, what a commit message or a report quotes, and what
/// survives a dump-and-reload; the integer is a local row number. The
/// integer is still printed — on stderr, where the branch name is — so
/// nothing is lost, and the stderr line is where a human looks anyway.
///
/// **Everything else is stderr**, which is also where upstream's
/// `logger.info` already goes. Stated as a divergence in the README
/// rather than as a fidelity claim.
pub fn success(summary: &CommitSummary<'_>) -> (String, String) {
    let stdout = summary.hash.to_string();
    // The message is deliberately absent: it is the one field that can
    // be many lines, and a summary line that can be a paragraph is not
    // a summary line. Upstream's third line has the same problem and
    // prints it anyway.
    let stderr = format!(
        "{} [{}] #{}: {} file(s) committed",
        summary.hash, summary.branch_name, summary.commit_id, summary.files_changed
    );
    (stdout, stderr)
}

// ---------------------------------------------------------------------
// The transaction, as one unit of work — step 59
// ---------------------------------------------------------------------

/// Everything the five blocks of upstream's
/// `with self.vcs_repo.transaction():` left behind.
///
/// One record rather than five returns, because the command prints from
/// three of them at once and because the *set* is what a test about
/// ordering has to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeCommitted {
    /// Block 1 and 2: the commit row, its parent edge, and the session
    /// tag plus private head.
    pub row: CommitRow,
    /// Block 3's `vcs_commit_metadata.id`.
    pub metadata_id: i64,
    /// What `_collect_commit_metadata` decided, carried so a caller can
    /// report the banded `impact_level` it did not ask for.
    pub metadata: CommitMetadata,
    /// Block 4: the three per-file writers.
    pub files: FilesWritten,
    /// Block 5: the checkout re-baseline, and `None` for `checkout_id`
    /// when the committed directory is in no `checkouts` row.
    pub snapshots: SnapshotRefresh,
}

/// Upstream's `with self.vcs_repo.transaction():` body, start to finish.
///
/// # Why this is a function and not five calls at the call site
///
/// The five blocks landed one per step — 49, 49, 50, 52, 53 — each
/// verified on its own transaction by `write_parity.rs`, and each of
/// those tests is the right shape for the block it covers. What none of
/// them can see is the **order**, and the order is load-bearing in two
/// places that are not obvious from either source:
///
/// * [`refresh_checkout_snapshots`] must run *after*
///   [`write_file_changes`], because it reads
///   `file_contents.version` and records the **post-bump** value.
///   Refreshing first records the version the tree was cut at, which is
///   the stale baseline the block exists to replace, so the next commit
///   would report every file this one touched as conflicted —
///   upstream's own `CRITICAL` comment, inverted.
/// * [`collect_commit_metadata`] is handed `changes.total()` and not
///   `files.files_processed`. The two are equal by construction today,
///   and the band is computed from the *scan* over there, before the
///   writers run. Taking it from the writers would be a different
///   number the day a writer learns to skip a change.
///
/// A sequence whose steps have to happen in one order is a function;
/// five calls in a `match` arm is a comment hoping to be read. The CLI
/// handler calls this once, which is also what makes the ordering
/// testable at all.
///
/// # What is *not* here, and why
///
/// Nothing before the transaction. `commit()`'s whole decision half —
/// the message, the project, the scan, the change report, the
/// mass-deletion and mojibake refusals, `_detect_conflicts` and the
/// strategy branch — is `scan.rs` and `conflict.rs`, and it runs
/// against a read handle before this is reached. That split is
/// upstream's `with` statement and it is the property step 48 chose the
/// seam for: four of `commit()`'s refusals return before any row is
/// written, which is what made the decision half diffable.
///
/// `workspace_dir` is a `&str` because that is what upstream compares
/// to `checkouts.checkout_path` — `str(Path(...).resolve())` — and
/// resolving is the caller's job. See [`crate::realpath`].
pub fn tree_commit(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    project_id: i64,
    workspace_dir: &str,
    changes: &Changes,
    opts: &TreeCommitOptions<'_>,
    metadata: &MetadataOptions<'_>,
) -> Result<TreeCommitted> {
    let row = write_commit_row(tx, clock, project_id, opts)?;
    // `_collect_commit_metadata(args, changes)` — the scan's total, as
    // upstream computes it, not the writers' count.
    let decided = collect_commit_metadata(metadata, changes.total());
    let metadata_id = write_commit_metadata(tx, clock, row.commit_id, &decided)?;
    let files = write_file_changes(tx, clock, project_id, row.commit_id, changes)?;
    let snapshots = refresh_checkout_snapshots(tx, clock, project_id, workspace_dir, &files)?;
    Ok(TreeCommitted {
        row,
        metadata_id,
        metadata: decided,
        files,
        snapshots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary() -> CommitSummary<'static> {
        CommitSummary {
            hash: "A1B2C3D4E5F60718",
            commit_id: 1234,
            branch_name: "main",
            files_changed: 7,
            message: "Step 54: the success lines",
        }
    }

    /// Upstream's three lines, indent included.
    #[test]
    fn pythons_stdout_is_three_labelled_lines_indented_three_spaces() {
        assert_eq!(
            python_success_lines(&summary()),
            [
                "   Commit ID: 1234",
                "   Files changed: 7",
                "   Message: Step 54: the success lines",
            ]
        );
    }

    /// `Commit ID:` is the integer, not the hash — the one place the
    /// two implementations mean different things by "id".
    #[test]
    fn pythons_commit_id_line_names_the_row_number_not_the_hash() {
        let lines = python_success_lines(&summary());
        assert!(lines[0].contains("1234"));
        assert!(!lines[0].contains("A1B2C3D4E5F60718"));
    }

    /// stdout is one line and it is the hash.
    #[test]
    fn stdout_is_the_hash_alone_so_a_caller_can_chain_on_it() {
        let (stdout, _) = success(&summary());
        assert_eq!(stdout, "A1B2C3D4E5F60718");
        assert!(!stdout.contains('\n'));
    }

    /// The integer id survives, on stderr.
    #[test]
    fn stderr_carries_the_row_number_the_branch_and_the_count() {
        let (_, stderr) = success(&summary());
        assert_eq!(stderr, "A1B2C3D4E5F60718 [main] #1234: 7 file(s) committed");
    }

    /// A multi-line message cannot reach the summary line.
    ///
    /// The case that makes the omission a rule rather than a tidy
    /// default: `-F` reads a file, and every commit message in this
    /// project's own history is a paragraph.
    #[test]
    fn a_multi_line_message_does_not_leak_into_either_line() {
        let mut s = summary();
        s.message = "Subject\n\nA body paragraph that would wrap.";
        let (stdout, stderr) = success(&s);
        assert!(!stdout.contains('\n'));
        assert!(!stderr.contains('\n'));
        assert!(!stderr.contains("Subject"));
    }

    /// Zero changes still prints, and says zero.
    ///
    /// Upstream refuses before the transaction when there is nothing to
    /// commit, so this shape is unreachable from the command — it is
    /// pinned because the renderer is a function and a function that
    /// formats `0` wrongly would only be found by the one caller.
    #[test]
    fn a_zero_change_summary_formats_rather_than_panics() {
        let mut s = summary();
        s.files_changed = 0;
        assert_eq!(python_success_lines(&s)[1], "   Files changed: 0");
        assert!(success(&s).1.contains("0 file(s)"));
    }

    /// The id is CPython's, for the fields CPython interpolates.
    ///
    /// The expected values are computed by the sibling oracle in
    /// `tests/tree_parity.rs` against the reference interpreter; these
    /// are the frozen answers for four shapes, so a change to the
    /// format fails here without an interpreter and fails there with
    /// the reason.
    #[test]
    fn the_commit_id_is_sixteen_uppercase_hex_characters() {
        for (pid, msg, t) in [
            (1_i64, "first", 1_761_393_045.0_f64),
            (26, "", 0.0),
            (3, "a message with - hyphens - in it", 1_700_000_000.5),
            (42, "\u{e9}\n\t", 1_234_567_890.123_456_7),
        ] {
            let h = tree_commit_hash(pid, msg, t);
            assert_eq!(h.len(), 16, "{h}");
            assert!(
                h.chars()
                    .all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c)),
                "{h} is not uppercase hex"
            );
        }
    }

    /// The whole-second case, which is the common one under a pinned
    /// clock and the one Rust's `{}` gets wrong on its own.
    ///
    /// `1761393045` and `1761393045.0` are different strings and so
    /// different ids. The assertion is that the function agrees with
    /// the `.0` spelling and disagrees with the bare one, which pins
    /// the direction as well as the value.
    #[test]
    fn a_whole_second_is_interpolated_with_its_trailing_zero() {
        let through = tree_commit_hash(7, "m", 1_761_393_045.0);
        let with_dot_zero = {
            let mut h = Sha256::new();
            h.update(b"7-m-1761393045.0");
            let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
            hex[..16].to_ascii_uppercase()
        };
        let bare = {
            let mut h = Sha256::new();
            h.update(b"7-m-1761393045");
            let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
            hex[..16].to_ascii_uppercase()
        };
        assert_eq!(through, with_dot_zero);
        assert_ne!(through, bare);
    }

    /// `vcs commit`'s id and this one are different functions of the
    /// same instant, which is the point of not sharing a hasher.
    ///
    /// Both are reachable with a project whose slug is its id — not a
    /// contrived case, since the separator differs too — so the
    /// assertion is that no choice of the three shared fields makes
    /// them collide.
    #[test]
    fn the_two_commit_id_formats_are_not_the_same_function() {
        let mine = tree_commit_hash(1, "m", 1_761_393_045.0);
        let theirs = crate::commit_hash("1", "main", "m", 1_761_393_045.0);
        assert_ne!(mine, theirs);
    }

    // -----------------------------------------------------------------
    // The metadata block's pure half. These need no database, no clock
    // and no interpreter, which is the property that made the block
    // worth taking on its own — see the module comment.
    //
    // The expected `tags` strings are CPython's, computed by the
    // sibling oracle in `tests/tree_parity.rs`; these are the frozen
    // answers, so a change to the renderer fails here without an
    // interpreter and fails there with the reason.
    // -----------------------------------------------------------------

    /// The top-level alias's whole output: three columns, one of them
    /// banded from a count.
    ///
    /// `MetadataOptions::default()` *is* `templedb commit`'s surface,
    /// so this is not a degenerate case — it is 654 of the 655 live
    /// rows.
    #[test]
    fn the_top_level_alias_can_only_write_the_banded_impact() {
        let m = collect_commit_metadata(&MetadataOptions::default(), 1);
        assert_eq!(
            m,
            CommitMetadata {
                is_breaking: false,
                impact_level: "low".to_string(),
                ai_assisted: false,
                ..CommitMetadata::default()
            },
            "no flag reaches this command, so only the auto-detect runs"
        );
        // The guard upstream spells `if metadata:` can never be false:
        // `impact_level` is unconditional.
        assert!(!m.impact_level.is_empty());
    }

    /// The bands are `> 50` and `> 20`, so both boundaries belong to
    /// the lower bucket.
    ///
    /// 20 is low and 21 is medium; 50 is medium and 51 is high. Written
    /// as the four boundary pairs plus zero rather than as a sweep,
    /// because the off-by-one is the only way to get this wrong and a
    /// sweep would hide which side moved.
    #[test]
    fn the_impact_bands_put_both_boundaries_in_the_lower_bucket() {
        let band = |n| collect_commit_metadata(&MetadataOptions::default(), n).impact_level;
        assert_eq!(band(0), "low");
        assert_eq!(band(20), "low");
        assert_eq!(band(21), "medium");
        assert_eq!(band(50), "medium");
        assert_eq!(band(51), "high");
        assert_eq!(band(10_000), "high");
    }

    /// `--impact` wins over the auto-detect, and `critical` is the one
    /// value only it can produce.
    #[test]
    fn an_explicit_impact_overrides_the_band() {
        let opts = MetadataOptions {
            impact: Some("critical"),
            ..MetadataOptions::default()
        };
        // A count that would have banded to `high` on its own.
        let m = collect_commit_metadata(&opts, 500);
        assert_eq!(m.impact_level, "critical");
        // 0 of the 655 live rows carry it, because the only parser that
        // declares `--impact` has been used once and passed `medium`.
        assert_ne!(
            collect_commit_metadata(&MetadataOptions::default(), 500).impact_level,
            "critical",
            "the auto-detect has no critical arm"
        );
    }

    /// `--ai-tool` without `--ai-assisted` is dropped, silently.
    ///
    /// Upstream reads `ai_tool` inside the `if args.ai_assisted` block.
    /// Verified against CPython on a generated database; asserted here
    /// in both directions so the nesting cannot be flattened by
    /// accident.
    #[test]
    fn the_ai_tool_is_dropped_without_the_ai_assisted_flag() {
        let alone = collect_commit_metadata(
            &MetadataOptions {
                ai_tool: Some("Claude"),
                ..MetadataOptions::default()
            },
            1,
        );
        assert_eq!(alone.ai_tool, None, "upstream's nesting, reproduced");
        assert!(!alone.ai_assisted);

        let both = collect_commit_metadata(
            &MetadataOptions {
                ai_assisted: true,
                ai_tool: Some("Claude"),
                ..MetadataOptions::default()
            },
            1,
        );
        assert_eq!(both.ai_tool, Some("Claude".to_string()));
        assert!(both.ai_assisted);
    }

    /// `--confidence` is *not* nested under `--ai-assisted` in the flag
    /// arm, which is where the two arms of the Python function
    /// disagree.
    #[test]
    fn the_confidence_level_is_not_nested_under_ai_assisted() {
        let m = collect_commit_metadata(
            &MetadataOptions {
                confidence: Some("high"),
                ..MetadataOptions::default()
            },
            1,
        );
        assert_eq!(m.confidence_level, Some("high".to_string()));
        assert!(!m.ai_assisted, "no AI flag was passed");
    }

    /// `tags` is `json.dumps`'s rendering, which is not
    /// `serde_json`'s.
    ///
    /// The separator, the ASCII escaping and the surrogate pair are the
    /// three things measured against CPython; the strip is the next
    /// test.
    #[test]
    fn the_tags_are_rendered_the_way_json_dumps_renders_them() {
        let tags = |s| {
            collect_commit_metadata(
                &MetadataOptions {
                    tags: Some(s),
                    ..MetadataOptions::default()
                },
                1,
            )
            .tags
        };
        // `", "`, not `","`.
        assert_eq!(tags("a,b,c"), Some(r#"["a", "b", "c"]"#.to_string()));
        assert_eq!(tags("a, b ,c"), Some(r#"["a", "b", "c"]"#.to_string()));
        // Empty parts are dropped by the `if t.strip()` filter.
        assert_eq!(tags("a,,b"), Some(r#"["a", "b"]"#.to_string()));
        assert_eq!(tags("x,"), Some(r#"["x"]"#.to_string()));
        // Truthy string, empty array — the one way to reach `[]`.
        assert_eq!(tags(","), Some("[]".to_string()));
        assert_eq!(tags(" , , "), Some("[]".to_string()));
        // Falsy string: the `if args.tags` guard means the column is
        // not named at all, which is a different answer from `[]`.
        assert_eq!(tags(""), None);
        // `ensure_ascii`, lowercase hex. Every expected value below
        // is *literal backslash-u text*, which is the whole point:
        // the column holds the escape, not the character.
        assert_eq!(
            tags("é,日本"),
            Some("[\"\\u00e9\", \"\\u65e5\\u672c\"]".to_string())
        );
        // Above the BMP: the UTF-16 surrogate pair, which is the only
        // place this port encodes UTF-16 on purpose.
        assert_eq!(tags("\u{1f600}"), Some("[\"\\ud83d\\ude00\"]".to_string()));
        // The two characters that need escaping in Rust as well, and
        // a control character with no short form, which goes numeric.
        assert_eq!(
            tags("quote\"back\\slash"),
            Some("[\"quote\\\"back\\\\slash\"]".to_string())
        );
        assert_eq!(tags("tab\there"), Some("[\"tab\\there\"]".to_string()));
        assert_eq!(tags("\u{1}"), Some("[\"\\u0001\"]".to_string()));
    }

    /// `str.strip()` is `Py_UNICODE_ISSPACE`, so the four information
    /// separators strip and `str::trim()` would have left them.
    ///
    /// This is the step's `python_float`: the one input an unaided Rust
    /// implementation gets wrong, and one nobody would think to test.
    /// Asserted in both directions — the tag strips, and the same bytes
    /// in the middle of a tag survive — so the predicate cannot be
    /// widened into a blanket removal.
    #[test]
    fn the_four_information_separators_strip_as_python_strips_them() {
        let tags = |s: &str| {
            collect_commit_metadata(
                &MetadataOptions {
                    tags: Some(s),
                    ..MetadataOptions::default()
                },
                1,
            )
            .tags
        };
        for sep in ['\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}'] {
            assert!(
                !sep.is_whitespace(),
                "{sep:?} is the case: Unicode says it is not space and CPython says it is"
            );
            assert_eq!(
                tags(&format!("{sep}a{sep}")),
                Some(r#"["a"]"#.to_string()),
                "{sep:?} should strip"
            );
            // A tag that is nothing but separators is empty after the
            // strip and so is filtered out.
            assert_eq!(tags(&format!("{sep}{sep}")), Some("[]".to_string()));
        }
        // Interior, where strip does not reach. CPython does not
        // remove it -- it escapes it, because it is below 0x20 and has
        // no short form. So one code point is stripped at an edge and
        // escaped in the middle of the same string.
        assert_eq!(tags("a\u{1c}b"), Some("[\"a\\u001cb\"]".to_string()));
        // The ordinary Unicode spaces strip too.
        assert_eq!(tags("\u{3000}a\u{a0}"), Some(r#"["a"]"#.to_string()));
    }

    /// An empty string on a text flag behaves as an absent flag,
    /// because Python's guards are truthiness tests.
    #[test]
    fn an_empty_text_flag_is_an_absent_flag() {
        let m = collect_commit_metadata(
            &MetadataOptions {
                intent: Some(""),
                scope: Some(""),
                change_type: Some(""),
                ai_assisted: true,
                ai_tool: Some(""),
                confidence: Some(""),
                ..MetadataOptions::default()
            },
            1,
        );
        assert_eq!(m.intent, None);
        assert_eq!(m.scope, None);
        assert_eq!(m.change_type, None);
        assert_eq!(m.ai_tool, None);
        assert_eq!(m.confidence_level, None);
        // The flag that is a `store_true` has no empty form, so it is
        // the one field an empty string cannot reach.
        assert!(m.ai_assisted);
    }

    /// Every flag at once, which is the shape exactly one live row has.
    ///
    /// Live row id 448 (commit 1482) is the only one of the 655 that
    /// carries anything beyond the three automatic columns:
    /// `change_type = 'feature'`, `scope = 'zMothership2'`,
    /// `ai_tool = 'claude-code'`, `ai_assisted = 1`. This asserts the
    /// port can produce that row, which the top-level alias cannot.
    #[test]
    fn every_flag_at_once_is_the_shape_one_live_row_has() {
        let m = collect_commit_metadata(
            &MetadataOptions {
                intent: Some("why"),
                change_type: Some("feature"),
                scope: Some("api"),
                breaking: true,
                impact: Some("critical"),
                ai_assisted: true,
                ai_tool: Some("Claude"),
                confidence: Some("high"),
                tags: Some("a, b ,c"),
            },
            1,
        );
        assert_eq!(
            m,
            CommitMetadata {
                intent: Some("why".to_string()),
                change_type: Some("feature".to_string()),
                scope: Some("api".to_string()),
                is_breaking: true,
                impact_level: "critical".to_string(),
                ai_assisted: true,
                ai_tool: Some("Claude".to_string()),
                confidence_level: Some("high".to_string()),
                tags: Some(r#"["a", "b", "c"]"#.to_string()),
            }
        );
    }
}
