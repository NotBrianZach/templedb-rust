//! `templedb vcs ...` reads.
//!
//! # `vcs log`'s three views, and the one that took a session
//!
//! The Python command has three visibility modes. `--published` shows
//! commits with `session_id IS NULL` — the shared branch view;
//! `--all-sessions` shows everything; and the default shows the
//! published set *plus the commits owned by your current session*.
//!
//! The default was absent from this port until 2026-10-23, because
//! resolving "your session" goes through
//! `VCSService.get_current_session()` — seven steps deep, and **two of
//! them insert a row**. A read command that creates a session is the one
//! thing this crate is built to make impossible.
//!
//! What closed the gap is not a reimplementation of those seven steps
//! but a decision to port two of them: `session.rs` accepts a session
//! the caller *named* and declines to guess otherwise. So [`commit_log`]
//! takes the visibility explicitly, and the CLI passes
//! [`Visibility::Session`] when a session resolved and
//! [`Visibility::Published`] when none did — printing which view it
//! used, exactly as the Python command does, so the output says what it
//! is rather than leaving the reader to assume.
//!
//! The practical difference from Python is narrow and one-directional:
//! with `TEMPLEDB_SESSION_ID` set, the two agree byte for byte; without
//! it, Python invents a session (which owns no commits, so its default
//! view *is* the published set) and this port says `published only`
//! instead of `default view`. One header line, and the honest one.

use crate::like::escape_like;
use crate::session::SessionId;
use crate::store::Store;
use crate::value::Value;
use anyhow::{Context, Result};

/// Which commits a log should include.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// `session_id IS NULL`: the shared branch view.
    Published,
    /// Published, plus the commits owned by this session. Python's
    /// default, and this port's whenever a session resolved.
    Session(SessionId),
    /// No session filter at all.
    All,
}

impl Visibility {
    /// The label the Python command prints in its header. Reproduced
    /// character for character because it is on stdout.
    pub fn label(self) -> &'static str {
        match self {
            Visibility::Published => "published only",
            Visibility::Session(_) => "default view (published + your unpublished)",
            Visibility::All => "all commits (no session filter)",
        }
    }
}

/// One line of `vcs log`.
#[derive(Debug, Clone)]
pub struct CommitEntry {
    pub commit_hash: String,
    pub branch_name: String,
    pub author: String,
    pub commit_timestamp: String,
    pub commit_message: String,
    /// `None` for a published commit. The Python command appends
    /// `(unpublished)` to the hash when this is set, which is the only
    /// thing it uses the column for.
    pub session_id: Option<i64>,
}

/// Commit history for one project, newest first.
///
/// # What is deliberately not computed
///
/// The Python query selects a `files_changed` column:
///
/// ```sql
/// COALESCE((SELECT COUNT(*) FROM vcs_file_states WHERE commit_id = c.id),
///          (SELECT COUNT(*) FROM commit_files    WHERE commit_id = c.id))
/// ```
///
/// It is omitted here for two independent reasons, and both are worth
/// recording because the expression looks load-bearing.
///
/// First, **nothing reads it.** It is not printed by the human
/// formatter and not placed in the dict the JSON formatter emits. It is
/// a correlated subquery evaluated once per returned commit whose
/// result is discarded.
///
/// Second, **the `COALESCE` fallback is unreachable.** `COUNT(*)` over
/// an empty set returns `0`, not `NULL`, so the first branch always
/// wins and the `commit_files` lookup never runs. The intent was
/// evidently "use the newer table, fall back to the legacy one", and
/// what it does is "use the newer table, and report 0 when it has no
/// rows". 354 commits in the live database have no `vcs_file_states`
/// rows at all; none of them currently has `commit_files` rows either,
/// so the mistake is latent rather than visible — but `commit_files`
/// holds 6,146 rows, so it is a live table being silently ignored.
///
/// Reproducing a discarded value would mean mirroring `commit_files`
/// for nothing. If a caller ever needs the count, it should be written
/// as a real fallback and tested against the 354 commits that exercise
/// it.
///
/// # Ordering
///
/// `(commit_timestamp DESC, id ASC)`. Python orders on the timestamp
/// alone and the timestamps tie — 1,196 commits across 1,186 distinct
/// values, with three commits sharing `2026-02-23 19:00:24` — so with
/// `-n` the planner decides which of a tied group you see.
///
/// The tie-break is `ASC`, and getting here took being wrong first.
/// `DESC` looks right by symmetry with the column above it: the log is
/// newest-first, so a tie should be too. The argument fails on two
/// counts.
///
/// The first is that it buys nothing. The defect in Python's ordering is
/// that it is *unspecified* — a tie is left to the planner. `ASC` and
/// `DESC` are equally total, so both fix it completely, and between two
/// fixes the one that also agrees byte for byte with the implementation
/// being replaced is strictly better. The divergences this port does
/// carry (`entity search`, `entity trace`) exist because there was no
/// ordering that was both stable and faithful; here there is.
///
/// The second is that the data disagrees. `slimevr_fitness_arena` has
/// two commits at `2026-05-30 19:54:32`: id 80 is "Initial commit:
/// SlimeVR Fitness Arena project" and id 81 is "Scaffold source code".
/// `id` is monotonic, so ascending shows them in the order they
/// happened and descending shows a project being scaffolded before it
/// was created. Within a tie the rows are a sequence, not a set — the
/// same reason `entity observations` sorts ascending, arrived at from
/// the opposite direction.
pub fn commit_log(
    store: &dyn Store,
    project_id: i64,
    branch: Option<&str>,
    visibility: Visibility,
    limit: i64,
) -> Result<Vec<CommitEntry>> {
    // `JOIN vcs_branches`, not `LEFT JOIN`: Python's is an inner join,
    // so a commit whose `branch_id` does not resolve is dropped rather
    // than listed with an empty branch. `branch_id` is NOT NULL and
    // declares the foreign key, so this should be unreachable —
    // reproduced rather than improved because the two are diffed.
    let visibility_clause = match visibility {
        Visibility::Published => " AND c.session_id IS NULL",
        // `?4` and not `?3`: the parameters are positional, so the
        // session has to come after the limit rather than beside the
        // clause it belongs to. Pushed below, only when this arm is
        // taken — a `?4` with no fourth parameter is an error on both
        // backends, which is the right failure for a mismatch here.
        Visibility::Session(_) => " AND (c.session_id IS NULL OR c.session_id = ?4)",
        Visibility::All => "",
    };
    // `CAST(?2 AS TEXT) IS NULL` rather than `?2 IS NULL`: Postgres
    // infers a parameter's type from its use and `IS NULL` tells it
    // nothing. Same fix as `search.rs` and `dead_imports`.
    let sql = format!(
        "SELECT c.commit_hash, b.branch_name, c.author,
                c.commit_timestamp, c.commit_message, c.session_id
           FROM vcs_commits c
           JOIN vcs_branches b ON b.id = c.branch_id
          WHERE c.project_id = ?1
            AND (CAST(?2 AS TEXT) IS NULL OR b.branch_name = ?2){visibility_clause}
          ORDER BY c.commit_timestamp DESC, c.id ASC
          LIMIT ?3"
    );

    let mut params = vec![
        Value::from(project_id),
        Value::from(branch),
        Value::from(limit),
    ];
    if let Visibility::Session(session) = visibility {
        params.push(Value::from(session.get()));
    }

    let rows = store
        .query(&sql, &params)
        .context("reading commit history")?;

    rows.iter()
        .map(|r| {
            Ok(CommitEntry {
                commit_hash: r.get_string(0)?,
                branch_name: r.get_string(1)?,
                author: r.get_string(2)?,
                commit_timestamp: r.get_string(3)?,
                commit_message: r.get_string(4)?,
                session_id: r.get_opt_i64(5)?,
            })
        })
        .collect()
}

/// The project's active branch: `projects.active_branch_id`, or whichever
/// branch is flagged default.
///
/// Python's `get_active_branch`, and both halves of it. Extracted when
/// `vcs log`'s pending advisory became the second caller — the first is
/// [`branches`], which marks the active row with a `*`.
///
/// The fallback's `ORDER BY id` is this port's addition. Nothing stops
/// two branches of one project from both being flagged default, and
/// Python's `LIMIT 1` with no ordering takes the planner's pick; ordering
/// makes the pick at least the same on every run and on both backends.
fn active_branch_id(store: &dyn Store, project_id: i64) -> Result<Option<i64>> {
    let active = store
        .query_opt(
            "SELECT vb.id
               FROM projects p
               JOIN vcs_branches vb ON vb.id = p.active_branch_id
              WHERE p.id = ?1",
            &[Value::from(project_id)],
        )
        .context("resolving the active branch")?;
    match active {
        Some(r) => Ok(Some(r.get_i64(0)?)),
        None => store
            .query_opt(
                "SELECT id FROM vcs_branches
                  WHERE project_id = ?1 AND is_default = 1
                  ORDER BY id LIMIT 1",
                &[Value::from(project_id)],
            )
            .context("resolving the default branch")?
            .map(|r| r.get_i64(0))
            .transpose(),
    }
}

/// How many commits on the active branch belong to `session` — the
/// number `vcs log --published` puts in its advisory line.
///
/// Scoped to the *active* branch and not to the project, which is
/// Python's choice and worth stating because it reads like an oversight:
/// the advisory says "re-run with `--session` to include", and `--session`
/// is not branch-scoped, so a session holding commits on another branch
/// is counted as zero here and then appears in the fuller view. Kept as
/// Python has it, because the number is on stdout.
///
/// Returns 0 when the project has no resolvable branch at all. Python
/// skips the whole block in that case, which is the same answer by a
/// different route: the advisory prints only on a non-zero count.
pub fn pending_in_session(store: &dyn Store, project_id: i64, session: SessionId) -> Result<i64> {
    let Some(branch_id) = active_branch_id(store, project_id)? else {
        return Ok(0);
    };
    let rows = store
        .query(
            "SELECT COUNT(*) FROM vcs_commits
              WHERE project_id = ?1 AND branch_id = ?2 AND session_id = ?3",
            &[
                Value::from(project_id),
                Value::from(branch_id),
                Value::from(session.get()),
            ],
        )
        .context("counting the session's pending commits")?;
    rows.first().map_or(Ok(0), |r| r.get_i64(0))
}

/// One commit's metadata, as `vcs show` heads its output with.
#[derive(Debug, Clone)]
pub struct CommitDetail {
    /// Needed by [`parent_hash`], which keys on the id rather than the
    /// hash because `vcs_commit_parents` stores ids.
    pub id: i64,
    pub commit_hash: String,
    pub branch_name: String,
    pub author: String,
    pub commit_timestamp: String,
    pub commit_message: String,
}

/// One row of `vcs show`'s changed-file list.
#[derive(Debug, Clone)]
pub struct FileChange {
    pub file_path: String,
    pub change_type: String,
    pub file_size: Option<i64>,
    pub line_count: Option<i64>,
}

impl FileChange {
    /// The parenthesised size the Python command prints.
    ///
    /// Reproduces a Python truthiness check rather than a null check:
    /// `f"({line_count} lines)" if fs['line_count'] else f"({file_size}
    /// bytes)"`. `0` is falsy in Python, so a file recorded with zero
    /// lines reports its *byte* count, not "0 lines" — and a deletion,
    /// which has NULL for both, reports "(None bytes)". Both are
    /// reproduced because this is on stdout.
    pub fn size_info(&self) -> String {
        match self.line_count {
            Some(n) if n != 0 => format!("({n} lines)"),
            _ => match self.file_size {
                Some(b) => format!("({b} bytes)"),
                // Python interpolates `None` into the f-string.
                None => "(None bytes)".to_string(),
            },
        }
    }

    /// The marker Python prefixes each line with.
    pub fn marker(&self) -> &'static str {
        match self.change_type.as_str() {
            "added" => "✨",
            "modified" => "📝",
            "deleted" => "🗑️",
            "renamed" => "📋",
            _ => "❓",
        }
    }
}

/// Resolve a commit by hash or hash prefix, with its changed files.
///
/// # The prefix is escaped, and that is a fix
///
/// Python looks the commit up with
/// `c.commit_hash = ? OR c.commit_hash LIKE ?`, where the second
/// parameter is `f"{args.commit}%"` — built by interpolation, with no
/// escaping and no `ESCAPE` clause. So a `%` or `_` in the argument is
/// a wildcard, and this one needs no coincidence in the data to reach:
///
/// ```text
/// $ templedb vcs show templedb '%' --no-diff
/// commit E067215FD8DAA5D38CA956734405C574594D3E8F7DB5EDF914D80EDBB6400F83
/// ```
///
/// That is an arbitrary commit presented as the one you asked for, and
/// `_` does the same. It is the fifth instance of this mistake in the
/// codebase and the first reachable by typing one character; the others
/// needed either an underscore in real data or a specific pair of
/// slugs. Escaped here, so `%` matches nothing and the command says the
/// commit was not found.
///
/// # And the lookup is ordered
///
/// Python's query has no `ORDER BY` and takes the first row, so among
/// several commits sharing a prefix the answer is the planner's choice.
/// Ordering by `commit_hash` makes an ambiguous prefix resolve the same
/// way on every run. It does not *report* the ambiguity — git would
/// refuse the prefix outright — because that would change the output
/// shape rather than make it deterministic, and determinism is what was
/// missing.
pub fn commit_detail(
    store: &dyn Store,
    project_id: i64,
    commit: &str,
) -> Result<Option<(CommitDetail, Vec<FileChange>)>> {
    let row = store
        .query_opt(
            "SELECT c.id, c.commit_hash, b.branch_name, c.author,
                    c.commit_timestamp, c.commit_message
               FROM vcs_commits c
               JOIN vcs_branches b ON b.id = c.branch_id
              WHERE c.project_id = ?1
                AND (c.commit_hash = ?2
                     OR c.commit_hash LIKE ?3 || '%' ESCAPE '\\')
              ORDER BY c.commit_hash
              LIMIT 1",
            &[
                Value::from(project_id),
                Value::from(commit),
                Value::from(escape_like(commit)),
            ],
        )
        .context("resolving commit")?;

    let Some(row) = row else {
        return Ok(None);
    };
    let commit_id = row.get_i64(0)?;
    let detail = CommitDetail {
        id: commit_id,
        commit_hash: row.get_string(1)?,
        branch_name: row.get_string(2)?,
        author: row.get_string(3)?,
        commit_timestamp: row.get_string(4)?,
        commit_message: row.get_string(5)?,
    };

    // `JOIN project_files`, inner, as Python has it: a file state whose
    // `file_id` no longer resolves is dropped rather than listed with an
    // empty path. `vcs_file_states.file_id` has no foreign key — the
    // row outlives the file — so this is reachable, not theoretical.
    let files = store
        .query(
            "SELECT pf.file_path, vfs.change_type, vfs.file_size, vfs.line_count
               FROM vcs_file_states vfs
               JOIN project_files pf ON pf.id = vfs.file_id
              WHERE vfs.commit_id = ?1
              ORDER BY pf.file_path",
            &[Value::from(commit_id)],
        )
        .context("reading changed files")?;

    let files = files
        .iter()
        .map(|r| {
            Ok(FileChange {
                file_path: r.get_string(0)?,
                change_type: r.get_string(1)?,
                file_size: r.get_opt_i64(2)?,
                line_count: r.get_opt_i64(3)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(Some((detail, files)))
}

/// The hash of a commit's first parent, or `None` for a root commit.
///
/// `vcs show` diffs a commit against this, which is `git show`'s
/// semantics. A root commit has no parent and is diffed against the
/// empty string, so every line reads as an addition.
///
/// `ORDER BY parent_order LIMIT 1` is Python's, and "first parent" is
/// doing real work in principle: `vcs_commit_parents` is a join table
/// built for merge commits, so a merge has two rows and only the first
/// is diffed against. In the live database there are no merges yet —
/// all 718 rows have `parent_order = 0`, which migration 123 records as
/// a known-constant column — so the ordering is currently untested by
/// the data and is reproduced rather than relied on.
///
/// The `id` tie-break is this port's. `parent_order` is not declared
/// unique, and a merge commit with two parents sharing an order would
/// otherwise leave the choice to the planner — the same defect as
/// `vcs log`'s timestamps, and reachable the moment merges start being
/// recorded.
pub fn parent_hash(store: &dyn Store, commit_id: i64) -> Result<Option<String>> {
    let row = store
        .query_opt(
            "SELECT c.commit_hash
               FROM vcs_commit_parents p
               JOIN vcs_commits c ON c.id = p.parent_commit_id
              WHERE p.commit_id = ?1
              ORDER BY p.parent_order, c.id
              LIMIT 1",
            &[Value::from(commit_id)],
        )
        .context("resolving the parent commit")?;
    row.map(|r| r.get_string(0)).transpose()
}

/// A file's text at one commit, or `None` when there is no text to show.
///
/// `None` covers six distinct situations, and Python collapses all of
/// them to the empty string at the call site — an unresolvable commit, a
/// path that is not in `project_files`, a file the commit does not
/// touch, a NULL `content_hash`, a `content_blobs` row that is not
/// there, and a blob that is not text. They are collapsed here too,
/// because reproducing the stdout means reproducing that: a binary file
/// in a commit diffs as empty-against-empty and prints
/// `No differences`, which is wrong but is what the command being
/// replaced says.
///
/// A deletion returns `Some("")` rather than `None`, which is Python's
/// behaviour and is the one case where the empty string is meant: the
/// file's content at that commit genuinely is nothing, so the diff
/// correctly shows every line being removed.
///
/// # The commit reference is escaped
///
/// Python resolves it with `commit_hash = ? OR commit_hash LIKE ?`,
/// building the second parameter as `f"{commit_ref}%"` with no escaping
/// — the same unescaped-LIKE mistake as [`commit_detail`], in a second
/// place. It is unreachable from `vcs show`, which passes full hashes it
/// read out of the database, and reachable from `vcs diff`, which passes
/// what the caller typed. Escaped here so it is not reachable from
/// either.
/// A file's text at one commit, plus the label Python puts in the diff
/// header.
///
/// The label is on stdout, so it is part of the contract rather than a
/// diagnostic — and it is present even when `content` is `None`, which
/// is how Python's `(content, label)` tuple behaves. The two fields are
/// genuinely independent: a missing blob yields no content but a
/// perfectly good hash label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitContent {
    /// `None` when there is no text to show. `Some("")` specifically
    /// for a deletion, whose content at that commit really is nothing.
    pub content: Option<String>,
    pub label: String,
    /// Why there is no content, when there is none.
    ///
    /// `content: None` alone cannot answer that, and `vcs show` prints a
    /// different line for each reason — which is the whole point of
    /// carrying it. See [`BlobKind`].
    pub kind: BlobKind,
}

/// Why a blob produced text, or did not.
///
/// Python returns this as the third element of
/// `_get_content_at_commit`'s tuple and branches `vcs show` on it, so
/// the distinction is on stdout rather than being a diagnostic.
/// `Text` with `content: Some("")` is a deletion; `Text` with real
/// content is the ordinary case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobKind {
    /// `content_text` is populated. Also the kind for a deletion and for
    /// a root commit's empty old side, both of which are genuinely empty
    /// text rather than absent content.
    Text,
    /// `content_binary` is populated and `content_text` is not.
    Binary,
    /// The blob row is absent, or present with neither column
    /// populated — a hash that names nothing.
    Missing,
    /// The commit, or the file's state within it, was not found.
    NotFound,
}

/// `commit_hash[:8]`, which is how Python abbreviates every hash it
/// prints. Slicing is by character so a short hash cannot panic.
fn short(hash: &str) -> String {
    hash.chars().take(8).collect()
}

pub fn content_at_commit(
    store: &dyn Store,
    project_id: i64,
    file_path: &str,
    commit_ref: &str,
) -> Result<CommitContent> {
    // `change_type` and `content_hash` in one go, with the file
    // resolved by path. Python issues three queries to get here; the
    // joins are the same ones, and all three are inner, so a missing
    // row at any level drops out as no row at all.
    // The commit is resolved on its own first, because its hash is in
    // three of the five labels below — including the ones where no file
    // state exists to join against.
    let commit = store
        .query_opt(
            "SELECT id, commit_hash FROM vcs_commits
              WHERE project_id = ?1
                AND (commit_hash = ?2 OR commit_hash LIKE ?3 || '%' ESCAPE '\\')
              ORDER BY commit_hash
              LIMIT 1",
            &[
                Value::from(project_id),
                Value::from(commit_ref),
                Value::from(escape_like(commit_ref)),
            ],
        )
        .context("resolving a commit")?;
    let Some(commit) = commit else {
        return Ok(CommitContent {
            content: None,
            label: format!("commit {commit_ref} not found"),
            kind: BlobKind::NotFound,
        });
    };
    let (commit_id, commit_hash) = (commit.get_i64(0)?, commit.get_string(1)?);

    let state = store
        .query_opt(
            "SELECT vfs.change_type, vfs.content_hash
               FROM vcs_file_states vfs
               JOIN project_files pf ON pf.id = vfs.file_id
              WHERE vfs.commit_id = ?1
                AND pf.project_id = ?2
                AND pf.file_path = ?3",
            &[
                Value::from(commit_id),
                Value::from(project_id),
                Value::from(file_path),
            ],
        )
        .context("resolving the file state at a commit")?;

    let Some(state) = state else {
        return Ok(CommitContent {
            content: None,
            label: format!("file not in commit {}", short(&commit_hash)),
            kind: BlobKind::NotFound,
        });
    };
    if state.get_string(0)? == "deleted" {
        return Ok(CommitContent {
            content: Some(String::new()),
            label: format!("deleted in {}", short(&commit_hash)),
            // Python's third element here is the string `"deleted"`,
            // which neither of its two callers tests for: `vcs show`
            // asks only about `binary` and `missing`, and `vcs diff`
            // ignores the kind entirely. Folded into `Text` because the
            // content really is empty text, and a variant no branch
            // reads would be a distinction this port invented.
            kind: BlobKind::Text,
        });
    }
    let Some(hash) = state.get_opt_string(1)? else {
        return Ok(CommitContent {
            content: None,
            label: format!("content unavailable at {}", short(&commit_hash)),
            kind: BlobKind::Missing,
        });
    };

    // From here the label is the hash whichever column the blob turns
    // out to hold, which is Python's shape: `content, _ =
    // get_content_by_hash` then `return content, commit_hash[:8]`. So a
    // binary or absent blob yields no content under a perfectly
    // ordinary label, and the kind is what tells the callers apart.
    let (content, kind) = blob_text(store, &hash)?;
    Ok(CommitContent {
        content,
        label: short(&commit_hash),
        kind,
    })
}

/// A blob's text, and which of the three reasons it is absent when it
/// is.
///
/// **The decision is made on the data, not on `content_type`**, and
/// that is the whole content of this function. `content_blobs.
/// content_type` is not two-valued: alongside 4,078 `text` and 37
/// genuinely binary rows the live database holds 9 `text/plain`, 5
/// `text/x-shellscript` and 2 `binary_asset`. An exact `== 'text'` test
/// calls those 14 text blobs binary — 22 `vcs_file_states` rows across
/// 15 commits — so `vcs show templedb 40E93339139FA809` printed
/// `No differences` directly under `✨ added src/services/env_logic.pl
/// (125 lines)`, and `vcs diff` of any revision of
/// `src/gui_pages/README.md` exited 1 claiming the content was deleted
/// or corrupted. `binary_asset` only came out right by falling into the
/// same else.
///
/// This port originally reproduced the `== 'text'` test, because it was
/// on stdout and the two implementations had to agree. Python has since
/// fixed it — `content_text is not None` decides — so reproducing it is
/// now the divergence rather than the parity, and the port follows.
/// `content_type` says what the file *is*, not which column holds it.
///
/// Worth noting that `source.rs`'s `snapshot_body` has always decided
/// on the columns — its comment reads "`content_type` is advisory; the
/// columns are the truth" — so the port held both answers at once, in
/// two modules, for as long as it reproduced the bug here. The
/// Python-parity argument was what kept them apart, and it only applied
/// to one of them.
fn blob_text(store: &dyn Store, hash: &str) -> Result<(Option<String>, BlobKind)> {
    // `content_blob IS NOT NULL` rather than the column itself: the
    // only question asked of it is whether it is populated, and
    // selecting it would pull a binary file's bytes across the wire — up
    // to several MB on Postgres — to be dropped. Python does fetch it,
    // because `sqlite3` hands over the whole row either way.
    //
    // The cast is because the two backends type the predicate
    // differently: SQLite gives an integer, Postgres a boolean, and
    // `get_i64` would refuse the latter.
    let blob = store
        .query_opt(
            "SELECT content_text,
                    CASE WHEN content_blob IS NOT NULL THEN 1 ELSE 0 END
               FROM content_blobs
              WHERE hash_sha256 = ?1",
            &[Value::from(hash)],
        )
        .context("reading a content blob")?;
    let Some(blob) = blob else {
        return Ok((None, BlobKind::Missing));
    };
    if let Some(text) = blob.get_opt_string(0)? {
        return Ok((Some(text), BlobKind::Text));
    }
    if blob.get_i64(1)? == 1 {
        return Ok((None, BlobKind::Binary));
    }
    // The row exists and carries no content in either column. Distinct
    // from "identical", which is what the caller would otherwise render
    // it as.
    Ok((None, BlobKind::Missing))
}

/// The file's current text, from whichever `file_contents` row is
/// flagged `is_current`.
///
/// `None` covers both "no current row" and "the blob gave no text", as
/// Python's `_get_current_content` does.
pub fn current_content(store: &dyn Store, file_id: i64) -> Result<Option<String>> {
    let row = store
        .query_opt(
            "SELECT content_hash FROM file_contents
              WHERE file_id = ?1 AND is_current = 1",
            &[Value::from(file_id)],
        )
        .context("reading current content")?;
    let Some(row) = row else {
        return Ok(None);
    };
    let Some(hash) = row.get_opt_string(0)? else {
        return Ok(None);
    };
    // The kind is dropped here because Python's `_get_current_content`
    // drops it too: it returns `content_type or "current"` as a label
    // its one caller ignores. Only the commit path branches on the kind.
    Ok(blob_text(store, &hash)?.0)
}

/// One stored revision of a file's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentVersion {
    pub version: i64,
    pub content_hash: Option<String>,
}

/// The two newest `file_contents` rows for a file, newest first.
///
/// `vcs diff <proj> <file>` with no commits diffs these two against
/// each other. Python takes `ORDER BY fc.version DESC LIMIT 2`, which
/// this reproduces — and `version` is unique per file in practice, so
/// unlike the timestamp orderings elsewhere in this crate it needs no
/// tie-break. `id` is added anyway, because nothing in the schema
/// *declares* that uniqueness and the cost of being wrong is diffing
/// the wrong pair of revisions.
pub fn content_versions(store: &dyn Store, file_id: i64) -> Result<Vec<ContentVersion>> {
    let rows = store
        .query(
            "SELECT version, content_hash FROM file_contents
              WHERE file_id = ?1
              ORDER BY version DESC, id DESC
              LIMIT 2",
            &[Value::from(file_id)],
        )
        .context("listing content versions")?;
    rows.iter()
        .map(|r| {
            Ok(ContentVersion {
                version: r.get_i64(0)?,
                content_hash: r.get_opt_string(1)?,
            })
        })
        .collect()
}

/// Text for a `file_contents` row's hash — the pairing
/// [`content_versions`] needs to render a diff.
pub fn version_text(store: &dyn Store, v: &ContentVersion) -> Result<Option<String>> {
    match &v.content_hash {
        // Kind dropped for the same reason as `current_content`: this
        // form of `vcs diff` reads only Python's content element.
        Some(h) => Ok(blob_text(store, h)?.0),
        None => Ok(None),
    }
}

/// The project's active branch id, for the two `vcs diff` forms that
/// scope their working-state query to a branch.
///
/// A public wrapper rather than making [`active_branch_id`] public,
/// because the error the callers need is "no active branch" as an
/// `Option` and not a resolution strategy.
pub fn active_branch(store: &dyn Store, project_id: i64) -> Result<Option<i64>> {
    active_branch_id(store, project_id)
}

/// One `vcs_working_state` row, as the two working-set `vcs diff` forms
/// read it.
///
/// Both forms select the same four columns and `--staged` adds a fifth,
/// so this carries the union and the staged-only field is an `Option`
/// that the unstaged form leaves `None`. One struct rather than two
/// because the *renderers* differ and the rows do not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingFile {
    pub file_id: i64,
    /// `'added'`, `'modified'`, `'deleted'` or `'unmodified'`. A
    /// `String` for the reason every status column here is one: both
    /// renderers have a fall-through that prints the header and no
    /// body, so a fifth value renders rather than failing.
    pub state: String,
    pub file_path: String,
    /// `vcs_working_state.content_hash` — documented upstream as "the
    /// hash of the file on disk (set by detect_changes / refresh)".
    /// This is the new side of the *unstaged* diff.
    pub content_hash: Option<String>,
    /// `file_contents.content_hash WHERE is_current = 1`, joined with a
    /// LEFT JOIN so a file with no current row still appears.
    ///
    /// `None` for the unstaged form, which does not select it. Present
    /// for `--staged`, where it is the **fallback** behind
    /// [`WorkingFile::content_hash`] and not the new side — which is
    /// the change step 60 made; see [`staged_files`].
    pub current_hash: Option<String>,
    /// `vcs_working_state.staged_by_session_id`.
    ///
    /// `None` for the unstaged form, which does not select it. For
    /// `--staged` the query's own predicate makes it `NOT NULL`, so a
    /// `None` here is unreachable from [`staged_files`] — the `Option`
    /// is the union's cost rather than a state.
    pub staged_by_session_id: Option<i64>,
    /// `vcs_sessions.name` for the owning session, through a LEFT JOIN.
    ///
    /// `None` when the row's owner is an id with no session row, which
    /// the live database reaches: `staged_by_session_id` carries no
    /// foreign key and `vcs session gc` deletes rows out from under it.
    /// Python renders `session_name or staged_by_session_id`, so the id
    /// is what prints then — the reason this is carried beside the id
    /// rather than resolved to one string here.
    pub session_name: Option<String>,
}

/// Staged rows for one project and branch, as `vcs diff --staged`
/// lists them.
///
/// # `ORDER BY pf.file_path` needs no tie-break, and that is checkable
///
/// Unlike the timestamp orderings elsewhere in this crate, this one is
/// already total: `project_files` declares `UNIQUE(project_id,
/// file_path)` and the query is scoped to a single project, so no two
/// rows can share a path. The constraint is unconditional rather than
/// partial on `status` — which `file set` found out the hard way, since
/// re-adding a tombstoned path fires it — so this holds for deleted
/// rows too.
///
/// # Session-scoped only when asked, and not by default
///
/// With `session` `None` the predicate is `staged_by_session_id IS NOT
/// NULL` — *any* session. `vcs commit-staged` scopes to one session and
/// refuses to include another's rows, so the two commands disagree
/// about what "staged" means: the unscoped form shows work a commit
/// would not take. That is still Python's default, and upstream's
/// answer to it since 2026-12-03 is not to change the default but to
/// *label* each row with its owner and offer `--session` to narrow it.
/// Both are carried here: [`WorkingFile::session_name`] is the label
/// and `session` is the filter.
///
/// # The `staged_hash` Python selected and did not use — fixed upstream
///
/// Python's query has always aliased `ws.content_hash AS staged_hash`
/// and, until 2026-12-03, used it in exactly one of its three branches:
/// `'added'`, as `staged_hash or current_hash`. The `'modified'` branch
/// built its new side from `current_hash` alone and labelled it
/// `(staged)`.
///
/// Since `ws.content_hash` is what the session staged and
/// `file_contents.is_current` is what the database currently holds,
/// those are different things whenever anything rewrites the file after
/// staging. This port reproduced the bug deliberately — the command's
/// output is the contract — and reported it. **Python commit
/// `C5810C28B8903AC4` fixed it**, with a commit message making this
/// document's own argument: rendering current content under a
/// `(staged)` label makes the command assert something false about the
/// row it is describing. So reproducing it stopped being the parity and
/// became the divergence, and step 60 followed.
///
/// Both branches now prefer the staged hash. The query is unchanged by
/// that — it selected both hashes all along — so what moved is the
/// renderer and this comment.
///
/// # Why the live database cannot check it
///
/// Measured 2026-12-04 over every staged row in the live file: **2
/// rows, one project, one owner, both `modified`, and both with a NULL
/// `content_hash`**. A NULL staged hash falls through `staged_hash or
/// current_hash` to exactly the hash the old code used, so the fix is
/// invisible on live data and so is the regression. The row that used
/// to pin it — `regr-test`'s single staged row, which carried a
/// genuinely different staged hash on 2026-10-31 — has since been
/// committed and is gone, which is this README's *no safe window* rule
/// arriving from the other direction: a row chosen because it was sharp
/// stopped existing.
///
/// Checked on a generated database instead, through both shipping
/// binaries: `crates/templedb-cli/tests/staged_parity.rs`.
pub fn staged_files(
    store: &dyn Store,
    project_id: i64,
    branch_id: i64,
    session: Option<i64>,
) -> Result<Vec<WorkingFile>> {
    // Python appends `AND ws.staged_by_session_id = ?` to the SQL and
    // the parameter to the tuple, so the scoped and unscoped forms are
    // two statements. Built the same way here rather than as one
    // statement with `(?3 IS NULL OR ...)`: the two plans differ, and a
    // predicate that is a no-op for one caller is the shape that made
    // `last_committed_content`'s unused `branch_id` worth removing.
    let clause = match session {
        Some(_) => "AND ws.staged_by_session_id = ?3",
        None => "",
    };
    let mut params = vec![Value::from(project_id), Value::from(branch_id)];
    if let Some(id) = session {
        params.push(Value::from(id));
    }
    let rows = store
        .query(
            &format!(
                "SELECT ws.file_id, ws.state, ws.content_hash, pf.file_path,
                        fc.content_hash, ws.staged_by_session_id, s.name
                   FROM vcs_working_state ws
                   JOIN project_files pf ON ws.file_id = pf.id
                   LEFT JOIN file_contents fc
                          ON fc.file_id = ws.file_id AND fc.is_current = 1
                   LEFT JOIN vcs_sessions s ON s.id = ws.staged_by_session_id
                  WHERE ws.project_id = ?1 AND ws.branch_id = ?2
                    AND ws.staged_by_session_id IS NOT NULL
                    {clause}
                  ORDER BY pf.file_path"
            ),
            &params,
        )
        .context("listing staged files")?;
    rows.iter()
        .map(|r| {
            Ok(WorkingFile {
                file_id: r.get_i64(0)?,
                state: r.get_string(1)?,
                content_hash: r.get_opt_string(2)?,
                file_path: r.get_string(3)?,
                current_hash: r.get_opt_string(4)?,
                staged_by_session_id: r.get_opt_i64(5)?,
                session_name: r.get_opt_string(6)?,
            })
        })
        .collect()
}

/// Every changed row for one project and branch — what a bare
/// `vcs diff <proj>` means.
///
/// `state != 'unmodified'`, which is the same comparison `vcs status`
/// uses to assign the state, so the two agree by construction. No
/// `current_hash`, no owner and no session name: this form's new side is
/// the staged/working hash on the row itself — the thing `--staged` got
/// wrong until upstream fixed it — and it labels nothing by owner,
/// because it is not a view of staged work.
pub fn changed_files(
    store: &dyn Store,
    project_id: i64,
    branch_id: i64,
) -> Result<Vec<WorkingFile>> {
    let rows = store
        .query(
            "SELECT ws.file_id, ws.state, ws.content_hash, pf.file_path
               FROM vcs_working_state ws
               JOIN project_files pf ON ws.file_id = pf.id
              WHERE ws.project_id = ?1 AND ws.branch_id = ?2
                AND ws.state != 'unmodified'
              ORDER BY pf.file_path",
            &[Value::from(project_id), Value::from(branch_id)],
        )
        .context("listing changed files")?;
    rows.iter()
        .map(|r| {
            Ok(WorkingFile {
                file_id: r.get_i64(0)?,
                state: r.get_string(1)?,
                content_hash: r.get_opt_string(2)?,
                file_path: r.get_string(3)?,
                current_hash: None,
                staged_by_session_id: None,
                session_name: None,
            })
        })
        .collect()
}

/// A file's text as of the most recent commit that touched it.
///
/// Python's `_get_last_committed_content`, including the part its
/// docstring argues for: the lookup is **not** scoped to a branch, even
/// though the caller has one and passes it. A file's history
/// legitimately spans branches and scoping it would hide the parent
/// revision after a switch. The `branch_id` parameter is therefore not
/// taken here at all, rather than taken and ignored — the port has no
/// signature-stability reason to carry it.
///
/// A row whose `content_hash` is NULL is a tombstone from before
/// `content_blobs` existed, not a corruption, and has no content.
///
/// # The tie-break, which is this port's and is needed
///
/// Python orders by `vc.commit_timestamp DESC LIMIT 1` with nothing
/// after it. Measured on the live database 2026-10-31: **4
/// `(file_id, commit_timestamp)` groups hold more than one row**, up to
/// three — all on file 3880, from commits a few seconds apart. For
/// those files `LIMIT 1` returns whichever row the planner reaches
/// first, so the "committed" side of the diff is arbitrary among them
/// and can differ between SQLite and Postgres.
///
/// `vc.id DESC` makes the key total. It cannot change any current
/// `--staged` output, which is checked rather than assumed: none of the
/// three live staged rows is file 3880. Same decision and same
/// reasoning as `intent list`'s tie-break, and the third missing one
/// found in this port's reach.
pub fn last_committed_content(store: &dyn Store, file_id: i64) -> Result<Option<String>> {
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
        .context("reading the last committed content")?;
    let Some(row) = row else {
        return Ok(None);
    };
    let Some(hash) = row.get_opt_string(0)? else {
        return Ok(None);
    };
    Ok(blob_text(store, &hash)?.0)
}

/// Text for a content hash, or `None` when the blob is absent, binary
/// or empty in both columns.
///
/// The public face of [`blob_text`]'s first element, which is what
/// Python's `_get_content_by_hash` returns to these two callers. The
/// kind is dropped because both working-set renderers branch on
/// `None`-ness alone: the unstaged one prints `(binary or unreadable
/// content — no textual diff)` for every `None`, without distinguishing
/// a binary blob from a missing one.
pub fn content_by_hash(store: &dyn Store, hash: &str) -> Result<Option<String>> {
    Ok(blob_text(store, hash)?.0)
}

/// One row of `vcs branch`'s listing.
#[derive(Debug, Clone)]
pub struct BranchEntry {
    pub branch_name: String,
    pub is_default: bool,
    /// Whether this is the project's active branch.
    pub is_active: bool,
    pub commit_count: i64,
    /// The head commit's message, if the branch has a head and that
    /// commit still exists.
    pub last_message: Option<String>,
}

/// Branches for one project, as `vcs branch` lists them.
///
/// Only the listing path. Creating and deleting branches are writes and
/// stay with the rest of the write paths.
///
/// # Ordering
///
/// `ORDER BY is_default DESC, branch_name`, as Python has it, and this
/// time no tie-break is needed: `UNIQUE(project_id, branch_name)` makes
/// the second key total on its own.
pub fn branches(store: &dyn Store, project_id: i64) -> Result<Vec<BranchEntry>> {
    let active_id = active_branch_id(store, project_id)?;

    let rows = store
        .query(
            "SELECT vb.id, vb.branch_name, vb.is_default,
                    (SELECT COUNT(*) FROM vcs_commits WHERE branch_id = vb.id),
                    (SELECT commit_message FROM vcs_commits WHERE id = vb.head_commit_id)
               FROM vcs_branches vb
              WHERE vb.project_id = ?1
              ORDER BY vb.is_default DESC, vb.branch_name",
            &[Value::from(project_id)],
        )
        .context("listing branches")?;

    rows.iter()
        .map(|r| {
            let id = r.get_i64(0)?;
            Ok(BranchEntry {
                branch_name: r.get_string(1)?,
                // `is_default` is declared BOOLEAN in SQLite, which
                // stores 1/0, and `integer` in the mirror. The backend
                // narrows a Postgres `bool` to `Int` too, so reading it
                // as an integer works on both. NULL counts as false, as
                // Python's truthiness does.
                is_default: r.get_opt_i64(2)?.unwrap_or(0) != 0,
                is_active: Some(id) == active_id,
                commit_count: r.get_i64(3)?,
                last_message: r.get_opt_string(4)?,
            })
        })
        .collect()
}

/// What the cached `vcs_working_state` rows for one project say about
/// when they were taken.
///
/// Both fields come from one query, as upstream's do:
/// `MAX(last_modified) AS scanned_at, COUNT(*) AS count`. Separate
/// queries would be two instants, and the pair is read as one fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastScan {
    /// `COUNT(*)`. Zero means the cache has never been filled, which is
    /// a different thing from "the tree is clean" and is the reason
    /// this field exists rather than being inferred from the timestamp.
    pub count: i64,
    /// `MAX(last_modified)`, which is when the newest cached row was
    /// written. `None` for an empty table; `Some("")` is possible and
    /// is treated as absent — see [`working_state_staleness`].
    pub scanned_at: Option<String>,
}

/// [`LastScan`] for one project.
pub fn last_scan(store: &dyn Store, project_id: i64) -> Result<LastScan> {
    let row = store
        .query_opt(
            "SELECT MAX(last_modified) AS scanned_at, COUNT(*) AS count
               FROM vcs_working_state
              WHERE project_id = ?1",
            &[Value::from(project_id)],
        )
        .context("dating a project's cached working state")?;
    // An aggregate with no `GROUP BY` always returns one row, so the
    // `None` arm is unreachable through either backend — reproduced
    // anyway because Python's `if not newest_row` arm is, and it
    // chooses the same answer this does.
    match row {
        Some(r) => Ok(LastScan {
            scanned_at: r.get_opt_string(0)?,
            count: r.get_i64(1)?,
        }),
        None => Ok(LastScan {
            scanned_at: None,
            count: 0,
        }),
    }
}

/// Why `vcs status`'s cached working state needs rescanning, or `None`
/// if it does not.
///
/// `cli/commands/vcs.py`'s `_working_state_staleness`. The string is a
/// reason and it is **output**: the command prints
/// `Detecting changes ({reason})...` before rescanning, so the six
/// values are part of the command's bytes and not diagnostics.
///
/// # The bug this reproduces the fix for
///
/// Upstream's test used to be `COUNT(*) == 0` — rescan only when there
/// are no rows at all — which is a cache keyed on its own emptiness and
/// therefore has no invalidation. The first scan fills it and every
/// later `vcs status` reports that scan forever. Observed on
/// `templedb-rust` itself: 45 rows all saying `unmodified`, against an
/// edit workspace with fourteen edited files, and the header named the
/// right checkout before answering about a different reading of it.
///
/// # Pure, and the three things that makes testable
///
/// Every input that is not a `vcs_working_state` row is a parameter,
/// which is [`crate::checkouts::resolve`]'s rule in this crate and buys
/// three things here. The branch table is seven outcomes over four
/// inputs and is checked without a filesystem. The tree is a closure,
/// so the `None`-is-not-fresh rule is tested without building an empty
/// directory. And `workspace` is already resolved, which keeps the
/// *purpose* visible at the call site: it must be
/// [`crate::Purpose::Scan`] and not the `Edit` the command's header
/// prints, and those genuinely differ — that mismatch is how fourteen
/// edited files read as "No changes" even after the invalidation was
/// fixed, because the invalidation was asking about the right tree and
/// the right tree was not the one being edited.
///
/// * `workspace` — the directory [`crate::Purpose::Scan`] resolves to.
///   `None` is Python's `ValueError` out of `get_checkout_path`, which
///   it catches and reports as a resolution failure rather than as a
///   staleness verdict. [`crate::checkout_root`] already returns
///   `None` for exactly that raise.
/// * `exists` — `Path.exists()`, which **follows symlinks** and is not
///   `is_dir`: a checkout path naming a regular file passes this
///   upstream and would fail an `is_dir` test. Reproduced as given
///   rather than tightened, because the next line hands the path to a
///   walk that will fail on its own terms.
/// * `newest_mtime` — [`crate::newest_mtime`] over that directory, as a
///   closure for the reason above.
///
/// # `>=`, and the second of the two time zones
///
/// The comparison is `>=` and not `>`. `last_modified` has second
/// granularity, so an edit landing inside the same second as the scan
/// is invisible to a strict test; the conservative choice costs one
/// extra scan when an edit and a scan share a second, which is the
/// trade the whole function exists to make.
///
/// `last_modified` is written by SQLite's `datetime('now')`, which is
/// **UTC**, while `vcs_commits.created_at` in the same database is
/// local. Parsed as UTC explicitly — reading it as local would place
/// the cache six hours in the future on this machine and report every
/// tree as fresh, which is the original bug with a new cause.
/// [`crate::strptime_utc_seconds`] is that parse, and it is CPython's
/// `strptime` rather than SQLite's parser; the two accept different
/// strings and the difference decides between two of these six reasons.
///
/// # The hole upstream names and this does not close
///
/// A switch to a *different* tree whose files are all older than the
/// last scan is not detected, because nothing records which tree a
/// cached scan came from. In practice a freshly provisioned workspace
/// is newer than any earlier scan, since materialising writes the
/// files; the hole is a workspace provisioned long ago, never touched,
/// and resolved to for the first time now. Closing it needs a column
/// naming the scanned tree, which is a migration — so this port carries
/// the hole, as it carries the rest of the function.
pub fn working_state_staleness(
    scan: &LastScan,
    workspace: Option<&std::path::Path>,
    exists: &dyn Fn(&std::path::Path) -> bool,
    newest_mtime: &dyn Fn(&std::path::Path) -> Option<f64>,
) -> Option<&'static str> {
    if scan.count == 0 {
        return Some("first time");
    }
    // Python's `if not scanned_at`, which is falsiness: NULL and the
    // empty string both take this arm. "Rows with no timestamp predate
    // the column's default. They cannot vouch for themselves, so they
    // are not allowed to." The opposite call from
    // `find_retired_edit_checkouts`'s `ended_at IS NOT NULL`, where a
    // blank *passes* — two columns, two rules, and the rule is whichever
    // one the expression actually writes.
    let scanned_at = match scan.scanned_at.as_deref() {
        Some(s) if !s.is_empty() => s,
        _ => return Some("cached scan has no timestamp"),
    };
    let Some(workspace) = workspace else {
        return Some("checkout could not be resolved");
    };
    if !exists(workspace) {
        return Some("checkout is missing");
    }
    let Some(scanned_epoch) = crate::strptime_utc_seconds(scanned_at) else {
        return Some("cached scan timestamp is unreadable");
    };
    // "Nothing to compare. An empty tree against non-empty cached rows
    // is itself a change — every tracked file is a deletion — so this
    // is stale, not fresh."
    let Some(newest) = newest_mtime(workspace) else {
        return Some("tree has no scannable files");
    };
    if newest >= scanned_epoch {
        return Some("tree changed since last scan");
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdb;

    fn hashes(entries: &[CommitEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.commit_hash.as_str()).collect()
    }

    /// A pinned session, without going through [`resolve`](crate::session::resolve)
    /// and its environment. The fixture's live ids are 7 and 9.
    fn session(id: i64) -> SessionId {
        SessionId::in_test(id)
    }

    /// Newest first, and the published view hides session-owned
    /// commits. `C3` is unpublished.
    #[test]
    fn published_view_hides_session_commits() {
        let c = testdb::fixture();
        assert_eq!(
            hashes(&commit_log(&c, 1, None, Visibility::Published, 10).unwrap()),
            ["C4", "C2", "C1", "ABCD1234EFFF"]
        );
    }

    #[test]
    fn all_view_includes_them() {
        let c = testdb::fixture();
        let all = commit_log(&c, 1, None, Visibility::All, 10).unwrap();
        assert_eq!(hashes(&all), ["C4", "C2", "C3", "C1", "ABCD1234EFFF"]);
        // And the session id is carried, because the caller marks those
        // lines `(unpublished)`.
        let unpublished = all.iter().find(|e| e.commit_hash == "C3").unwrap();
        assert_eq!(unpublished.session_id, Some(7));
        assert_eq!(all[0].session_id, None);
    }

    /// The default view: published plus *this* session's commits. C3
    /// belongs to session 7, so pinning 7 includes it and pinning 9 —
    /// also live, owning nothing — does not.
    #[test]
    fn the_session_view_includes_only_its_own_unpublished_commits() {
        let c = testdb::fixture();
        let mine = commit_log(&c, 1, None, Visibility::Session(session(7)), 10).unwrap();
        assert_eq!(hashes(&mine), ["C4", "C2", "C3", "C1", "ABCD1234EFFF"]);

        let theirs = commit_log(&c, 1, None, Visibility::Session(session(9)), 10).unwrap();
        assert_eq!(hashes(&theirs), ["C4", "C2", "C1", "ABCD1234EFFF"]);
        // Which is the published view exactly, and that is the point:
        // a session owning nothing sees what everyone sees.
        assert_eq!(
            hashes(&theirs),
            hashes(&commit_log(&c, 1, None, Visibility::Published, 10).unwrap())
        );
    }

    /// `IS NULL OR = ?`, not `= ?`. An implementation that filtered on
    /// the session alone would drop every published commit, and the
    /// shape of the bug is a log that suddenly holds one entry.
    #[test]
    fn the_session_view_does_not_replace_the_published_set() {
        let c = testdb::fixture();
        let mine = commit_log(&c, 1, None, Visibility::Session(session(7)), 10).unwrap();
        assert!(mine.iter().any(|e| e.session_id == Some(7)));
        assert!(mine.iter().any(|e| e.session_id.is_none()));
    }

    /// The three labels are on stdout, so they are part of the
    /// contract rather than decoration.
    #[test]
    fn each_view_prints_pythons_label() {
        assert_eq!(Visibility::Published.label(), "published only");
        assert_eq!(
            Visibility::Session(session(7)).label(),
            "default view (published + your unpublished)"
        );
        assert_eq!(Visibility::All.label(), "all commits (no session filter)");
    }

    /// Scoped to the active branch, which for `alpha` is `feature`
    /// (pinned by `active_branch_id`) — and that is where C3 sits.
    #[test]
    fn pending_counts_the_sessions_commits_on_the_active_branch() {
        let c = testdb::fixture();
        assert_eq!(pending_in_session(&c, 1, session(7)).unwrap(), 1);
        // A live session owning nothing has nothing pending, which is
        // the state just after a publish and the reason the advisory is
        // conditional.
        assert_eq!(pending_in_session(&c, 1, session(9)).unwrap(), 0);
    }

    /// Python's branch scoping, reproduced including what it costs.
    /// `beta`'s active branch is `main` by the `is_default` fallback,
    /// and session 7 owns nothing there — so a session with commits
    /// elsewhere still counts zero. The advisory says "re-run with
    /// --session to include", which is not branch-scoped, so the two
    /// numbers can disagree. Kept as Python has it: it is on stdout.
    #[test]
    fn pending_is_branch_scoped_even_though_the_advisory_is_not() {
        let c = testdb::fixture();
        assert_eq!(pending_in_session(&c, 2, session(7)).unwrap(), 0);
    }

    /// A project with no branch at all returns 0 rather than erroring.
    /// Python skips the block entirely in that case, which is the same
    /// answer by a different route — the advisory prints only on a
    /// non-zero count.
    #[test]
    fn pending_is_zero_for_a_project_with_no_resolvable_branch() {
        let c = testdb::fixture();
        assert_eq!(pending_in_session(&c, 3, session(7)).unwrap(), 0);
    }

    /// `C2` and `C3` share a timestamp. `id ASC` shows them in the
    /// order they were committed, which is what Python does and what
    /// reads correctly — a tie is a sequence, not a set.
    #[test]
    fn ties_break_on_id_descending() {
        let c = testdb::fixture();
        let all = commit_log(&c, 1, None, Visibility::All, 10).unwrap();
        let tied: Vec<&str> = all
            .iter()
            .filter(|e| e.commit_timestamp == "2026-02-02 00:00:00")
            .map(|e| e.commit_hash.as_str())
            .collect();
        assert_eq!(tied, ["C2", "C3"]);
    }

    /// The tie-break is what makes `-n` mean something: with two
    /// commits sharing a timestamp at the cutoff, which one survives
    /// has to be the same every run.
    #[test]
    fn limit_cuts_a_tie_deterministically() {
        let c = testdb::fixture();
        assert_eq!(
            hashes(&commit_log(&c, 1, None, Visibility::All, 2).unwrap()),
            ["C4", "C2"]
        );
    }

    #[test]
    fn branch_filter_is_exact_not_a_pattern() {
        let c = testdb::fixture();
        assert_eq!(
            hashes(&commit_log(&c, 1, Some("main"), Visibility::All, 10).unwrap()),
            ["C4", "C2", "C1", "ABCD1234EFFF"]
        );
        assert_eq!(
            hashes(&commit_log(&c, 1, Some("feature"), Visibility::All, 10).unwrap()),
            ["C3"]
        );
        // A branch name is compared with `=`, so a LIKE metacharacter
        // in it is literal and matches nothing.
        assert!(commit_log(&c, 1, Some("mai_"), Visibility::All, 10)
            .unwrap()
            .is_empty());
    }

    /// Another project's commits must not appear, and a project with
    /// none answers empty rather than erroring. Project 2 carries the
    /// three commits the `source` fixtures use plus its own `B1`, which
    /// is the newest of them.
    #[test]
    fn the_log_is_scoped_to_one_project() {
        let c = testdb::fixture();
        assert_eq!(
            hashes(&commit_log(&c, 2, None, Visibility::All, 10).unwrap()),
            ["B1", "DEAD0002", "CAFE0001"]
        );
        // Project 1's commits are absent from that list, and project 3
        // has none at all.
        assert!(commit_log(&c, 3, None, Visibility::All, 10)
            .unwrap()
            .is_empty());
    }

    /// A commit whose branch does not resolve is dropped, because
    /// Python's join is inner. `C9` points at a branch id that is not
    /// there.
    #[test]
    fn a_commit_with_an_unresolvable_branch_is_dropped() {
        let c = testdb::fixture();
        let all = commit_log(&c, 1, None, Visibility::All, 50).unwrap();
        assert!(
            !hashes(&all).contains(&"C9"),
            "an inner join should have dropped C9: {:?}",
            hashes(&all)
        );
    }

    #[test]
    fn commit_detail_resolves_an_exact_hash_with_its_files() {
        let c = testdb::fixture();
        let (d, files) = commit_detail(&c, 1, "ABCD1234EFFF").unwrap().unwrap();
        assert_eq!(d.commit_hash, "ABCD1234EFFF");
        assert_eq!(d.branch_name, "main");
        assert_eq!(d.author, "zach");
        assert_eq!(d.commit_message, "first");
        // Commit 1 touches alpha's src/main.rs.
        assert_eq!(
            files
                .iter()
                .map(|f| f.file_path.as_str())
                .collect::<Vec<_>>(),
            ["src/main.rs"]
        );
        assert_eq!(files[0].change_type, "modified");
    }

    #[test]
    fn a_hash_prefix_resolves() {
        let c = testdb::fixture();
        let (d, _) = commit_detail(&c, 1, "ABCD").unwrap().unwrap();
        assert_eq!(d.commit_hash, "ABCD1234EFFF");
    }

    /// The injection Python is open to. `%` and `_` must match
    /// literally, so neither resolves to an arbitrary commit.
    #[test]
    fn a_wildcard_in_the_prefix_is_literal() {
        let c = testdb::fixture();
        assert!(commit_detail(&c, 1, "%").unwrap().is_none());
        assert!(commit_detail(&c, 1, "_").unwrap().is_none());
        // And a partial pattern does not widen either: `ABC_` would
        // match `ABCD...` if the underscore were a wildcard.
        assert!(commit_detail(&c, 1, "ABC_").unwrap().is_none());
    }

    #[test]
    fn an_unknown_commit_is_none_not_an_error() {
        let c = testdb::fixture();
        assert!(commit_detail(&c, 1, "deadbeef").unwrap().is_none());
        // A real hash under the wrong project is also absent — the
        // lookup is scoped.
        assert!(commit_detail(&c, 2, "ABCD1234EFFF").unwrap().is_none());
    }

    /// A commit with no file states lists none rather than erroring.
    #[test]
    fn a_commit_with_no_file_states_has_an_empty_list() {
        let c = testdb::fixture();
        let (_, files) = commit_detail(&c, 1, "C4").unwrap().unwrap();
        assert!(files.is_empty());
    }

    /// Python's size line is a truthiness check, not a null check, so
    /// zero lines reports bytes and a deletion reports `None bytes`.
    #[test]
    fn size_info_reproduces_pythons_truthiness() {
        let mk = |line_count, file_size| FileChange {
            file_path: "x".into(),
            change_type: "modified".into(),
            file_size,
            line_count,
        };
        assert_eq!(mk(Some(12), Some(400)).size_info(), "(12 lines)");
        // 0 is falsy in Python, so it falls through to bytes.
        assert_eq!(mk(Some(0), Some(400)).size_info(), "(400 bytes)");
        assert_eq!(mk(None, Some(400)).size_info(), "(400 bytes)");
        // A deletion has neither; Python interpolates the word `None`.
        assert_eq!(mk(None, None).size_info(), "(None bytes)");
        assert_eq!(mk(Some(0), None).size_info(), "(None bytes)");
    }

    /// `alpha` pins `feature` as active via `active_branch_id` while
    /// `main` is the default, so the two markers land on different rows
    /// and a bug that conflated them would show.
    #[test]
    fn branches_mark_active_and_default_separately() {
        let c = testdb::fixture();
        let bs = branches(&c, 1).unwrap();
        // `is_default DESC` puts main first despite `feature` sorting
        // earlier alphabetically.
        assert_eq!(
            bs.iter()
                .map(|b| b.branch_name.as_str())
                .collect::<Vec<_>>(),
            ["main", "feature"]
        );
        let main = &bs[0];
        assert!(main.is_default);
        assert!(!main.is_active);
        let feature = &bs[1];
        assert!(!feature.is_default);
        assert!(feature.is_active);
    }

    /// With `active_branch_id` unset, the active branch is whichever is
    /// flagged default — Python's fallback.
    #[test]
    fn an_unset_active_branch_falls_back_to_the_default() {
        let c = testdb::fixture();
        let bs = branches(&c, 2).unwrap();
        assert_eq!(bs.len(), 1);
        assert!(bs[0].is_default);
        assert!(bs[0].is_active, "the default should be active for beta");
    }

    #[test]
    fn branches_count_commits_and_carry_the_head_message() {
        let c = testdb::fixture();
        let bs = branches(&c, 1).unwrap();
        let main = &bs[0];
        // main holds commits 1, 11, 12 and 14. The dangling C9 names
        // branch 99, so it is not one of main's — which is also why
        // `vcs log` drops it and `project show` counts 5 across both
        // branches rather than 6.
        assert_eq!(main.commit_count, 4);
        // Its head is commit 14, message "four".
        assert_eq!(main.last_message.as_deref(), Some("four"));
        // feature has one commit and no head, so no message.
        let feature = &bs[1];
        assert_eq!(feature.commit_count, 1);
        assert_eq!(feature.last_message, None);
    }

    #[test]
    fn a_project_with_no_branches_lists_none() {
        let c = testdb::fixture();
        assert!(branches(&c, 3).unwrap().is_empty());
    }

    #[test]
    fn a_root_commit_has_no_parent() {
        let c = testdb::fixture();
        // C1 (id 11) has no row in vcs_commit_parents.
        assert_eq!(parent_hash(&c, 11).unwrap(), None);
        // And neither does a commit id that does not exist.
        assert_eq!(parent_hash(&c, 9999).unwrap(), None);
    }

    #[test]
    fn a_commits_parent_resolves_to_its_hash() {
        let c = testdb::fixture();
        assert_eq!(parent_hash(&c, 12).unwrap().as_deref(), Some("C1"));
        assert_eq!(parent_hash(&c, 14).unwrap().as_deref(), Some("C2"));
    }

    /// A merge commit has one row per parent and only the first is
    /// diffed against. C9's rows are inserted with the higher
    /// `parent_order` first, so a query without the `ORDER BY` could
    /// return either and would likely return the inserted-first one.
    #[test]
    fn a_merge_commit_resolves_to_its_first_parent() {
        let c = testdb::fixture();
        assert_eq!(parent_hash(&c, 19).unwrap().as_deref(), Some("C1"));
    }

    fn at(c: &dyn Store, proj: i64, path: &str, rev: &str) -> CommitContent {
        content_at_commit(c, proj, path, rev).unwrap()
    }

    #[test]
    fn content_at_commit_reads_the_text_at_that_revision() {
        let c = testdb::fixture();
        // src/main.rs is one line at C1 and three at C2.
        let c1 = at(&c, 1, "src/main.rs", "C1");
        assert_eq!(c1.content.as_deref(), Some("fn main() {}\n"));
        assert_eq!(c1.label, "C1");
        let c2 = at(&c, 1, "src/main.rs", "C2");
        assert_eq!(c2.content.as_deref(), Some("fn main() {}\nsecond\nthird\n"));
        assert_eq!(c2.label, "C2");
    }

    /// A deletion is `Some("")`, not `None`: the file's content at that
    /// commit genuinely is nothing, so the diff shows every line being
    /// removed rather than showing nothing at all. Its label says so.
    #[test]
    fn a_deleted_file_reads_as_empty_rather_than_absent() {
        let c = testdb::fixture();
        let d = at(&c, 2, "removed.txt", "DEAD0002");
        assert_eq!(d.content, Some(String::new()));
        assert_eq!(d.label, "deleted in DEAD0002");
    }

    /// The five ways there is no text. The labels differ and are on
    /// stdout, so they are asserted too — `vcs diff` prints them in the
    /// diff header for the one case that still renders.
    #[test]
    fn the_absent_cases_carry_distinct_labels() {
        let c = testdb::fixture();

        // A commit that does not resolve names what you asked for.
        let bad = at(&c, 1, "src/main.rs", "nope");
        assert_eq!(bad.content, None);
        assert_eq!(bad.label, "commit nope not found");

        // A path that is not in project_files, and a file the commit
        // does not touch, are the same case: no file state.
        assert_eq!(at(&c, 1, "no/such.rs", "C1").label, "file not in commit C1");
        let untouched = at(&c, 1, "README.md", "C1");
        assert_eq!(untouched.content, None);
        assert_eq!(untouched.label, "file not in commit C1");

        // A content_hash naming a blob that is not there: the label is
        // the ordinary hash, because Python only discovers the absence
        // after it has committed to one.
        let orphan = at(&c, 2, "orphan.txt", "CAFE0001");
        assert_eq!(orphan.content, None);
        assert_eq!(orphan.label, "CAFE0001");

        // A genuinely binary blob: no content, under the ordinary hash
        // label, and the kind is what lets `vcs show` say so rather
        // than printing "No differences".
        let binary = at(&c, 2, "logo.png", "B1");
        assert_eq!(binary.content, None);
        assert_eq!(binary.label, "B1");
        assert_eq!(binary.kind, BlobKind::Binary);
    }

    /// `content_type` is not consulted at all: `content_text` being
    /// populated is what makes a blob text.
    ///
    /// This is the behaviour both implementations originally got wrong
    /// and Python fixed first — an exact `content_type = 'text'` test
    /// called 14 live blobs binary, so `vcs show` printed
    /// `No differences` under a 125-line addition and `vcs diff` exited
    /// 1 claiming the content was deleted or corrupted. See
    /// [`blob_text`].
    #[test]
    fn a_blob_is_text_when_it_holds_text_whatever_its_content_type_says() {
        let c = testdb::fixture();
        let r = at(&c, 2, "script.sh", "B1");
        assert_eq!(r.kind, BlobKind::Text);
        assert_eq!(r.content.as_deref(), Some("#!/bin/sh\nexit 0\n"));
        assert_eq!(r.label, "B1");
    }

    /// A blob row with neither column populated is `Missing`, not
    /// `Binary` and not empty text. Three facts, three kinds — and the
    /// reason `vcs show` can tell "nothing changed" from "the bytes are
    /// gone".
    #[test]
    fn a_blob_with_no_content_in_either_column_is_missing() {
        let c = testdb::fixture();
        let hollow = at(&c, 2, "hollow.txt", "B1");
        assert_eq!(hollow.content, None);
        assert_eq!(hollow.kind, BlobKind::Missing);

        // And so is a hash with no row at all, which is the other way
        // to reach the same kind under the same label shape.
        assert_eq!(at(&c, 2, "orphan.txt", "CAFE0001").kind, BlobKind::Missing);

        // A NULL content_hash on a non-deleted row, too — that one
        // never looks a blob up.
        assert_eq!(
            at(&c, 2, "removed.txt", "DEAD0002").kind,
            // ...except a deletion, which is empty *text*.
            BlobKind::Text
        );
    }

    /// The kinds for the two ways a lookup finds nothing to look up.
    /// Neither is `Missing`: `vcs show` prints the same line for them
    /// as for a missing blob, but only via its both-sides-absent
    /// disjunct, and collapsing them here would lose that distinction.
    #[test]
    fn an_unresolved_commit_or_file_is_not_found() {
        let c = testdb::fixture();
        assert_eq!(at(&c, 1, "src/main.rs", "nope").kind, BlobKind::NotFound);
        assert_eq!(at(&c, 1, "no/such.rs", "C1").kind, BlobKind::NotFound);
        assert_eq!(at(&c, 1, "README.md", "C1").kind, BlobKind::NotFound);
    }

    /// A NULL `content_hash` on a non-deleted row is its own label.
    #[test]
    fn a_null_hash_reports_content_unavailable() {
        let c = testdb::fixture();
        c.execute(
            "INSERT INTO vcs_file_states
                 (commit_id, file_id, change_type, content_hash, file_size, line_count)
             VALUES (11, 2, 'modified', NULL, NULL, NULL)",
            &[],
        )
        .unwrap();
        let r = at(&c, 1, "notes.md", "C1");
        assert_eq!(r.content, None);
        assert_eq!(r.label, "content unavailable at C1");
    }

    /// The lookup is scoped to the project, so one project's commit
    /// cannot read another's file.
    #[test]
    fn content_at_commit_is_scoped_to_the_project() {
        let c = testdb::fixture();
        // src/main.rs is project 1's, C1 is project 1's commit, so
        // asking project 2 resolves neither.
        assert_eq!(at(&c, 2, "src/main.rs", "C1").content, None);
    }

    /// The same unescaped-LIKE injection as `commit_detail`, in a second
    /// place. `%` must resolve nothing rather than an arbitrary commit.
    #[test]
    fn a_wildcard_commit_ref_is_literal() {
        let c = testdb::fixture();
        assert_eq!(at(&c, 1, "src/main.rs", "%").label, "commit % not found");
        assert_eq!(at(&c, 1, "src/main.rs", "_").label, "commit _ not found");
        // A prefix still works, so the escape has not broken resolution.
        assert_eq!(
            at(&c, 1, "src/main.rs", "C2").content.as_deref(),
            Some("fn main() {}\nsecond\nthird\n")
        );
    }

    #[test]
    fn current_content_reads_the_is_current_row() {
        let c = testdb::fixture();
        // file 1's current content is h-main, three lines.
        assert_eq!(
            current_content(&c, 1).unwrap().as_deref(),
            Some("fn main() {}\nsecond\nthird\n")
        );
        // file 2 is active with no content row at all.
        assert_eq!(current_content(&c, 2).unwrap(), None);
        // file 7's current blob is binary, so no text.
        assert_eq!(current_content(&c, 7).unwrap(), None);
    }

    #[test]
    fn content_versions_returns_the_two_newest() {
        let c = testdb::fixture();
        let vs = content_versions(&c, 1).unwrap();
        // The fixture gives file 1 two versions; newest first.
        assert_eq!(vs.len(), 2);
        assert!(vs[0].version > vs[1].version, "{vs:?}");
        assert_eq!(
            version_text(&c, &vs[0]).unwrap().as_deref(),
            Some("fn main() {}\nsecond\nthird\n")
        );
        assert_eq!(
            version_text(&c, &vs[1]).unwrap().as_deref(),
            Some("fn main() {}\n")
        );
    }

    /// One version means no diff is possible, which the caller reports
    /// rather than rendering an empty one.
    #[test]
    fn a_file_with_one_version_yields_one_row() {
        let c = testdb::fixture();
        assert_eq!(content_versions(&c, 5).unwrap().len(), 1);
        // And a file with no content rows yields none.
        assert!(content_versions(&c, 2).unwrap().is_empty());
    }

    #[test]
    fn markers_match_the_python_mapping() {
        let mk = |t: &str| FileChange {
            file_path: "x".into(),
            change_type: t.into(),
            file_size: None,
            line_count: None,
        };
        assert_eq!(mk("added").marker(), "✨");
        assert_eq!(mk("modified").marker(), "📝");
        assert_eq!(mk("deleted").marker(), "🗑️");
        assert_eq!(mk("renamed").marker(), "📋");
        // `unmodified` is a legal change_type with no mapping, so it
        // takes the fallback rather than being special-cased.
        assert_eq!(mk("unmodified").marker(), "❓");
        assert_eq!(mk("").marker(), "❓");
    }

    fn paths(files: &[WorkingFile]) -> Vec<&str> {
        files.iter().map(|f| f.file_path.as_str()).collect()
    }

    fn states(files: &[WorkingFile]) -> Vec<&str> {
        files.iter().map(|f| f.state.as_str()).collect()
    }

    /// `--staged` takes only rows with an owner, in path order.
    ///
    /// Three of the fixture's five rows are staged, and between them
    /// they are the three states both renderers branch on.
    #[test]
    fn staged_files_takes_only_owned_rows_in_path_order() {
        let c = testdb::fixture();
        let f = staged_files(&c, 1, 1, None).unwrap();
        assert_eq!(paths(&f), vec!["src/hot.rs", "src/live.rs", "src/main.rs"]);
        assert_eq!(states(&f), vec!["added", "deleted", "modified"]);
    }

    /// The bare form takes every row whose state is not `'unmodified'`,
    /// owner or no owner — which is the one row that separates the two
    /// commands. README.md is `modified` with a NULL
    /// `staged_by_session_id`, so it appears here and not above.
    #[test]
    fn changed_files_takes_unstaged_rows_too() {
        let c = testdb::fixture();
        let f = changed_files(&c, 1, 1).unwrap();
        assert_eq!(
            paths(&f),
            vec!["README.md", "src/hot.rs", "src/live.rs", "src/main.rs"]
        );
        // The unstaged one is present...
        assert!(f.iter().any(|x| x.file_path == "README.md"));
        // ...and the `unmodified` row is not, which is the filter's
        // only job.
        assert!(!f.iter().any(|x| x.file_path == "notes.md"));
    }

    /// A NULL `staged_by_session_id` means *unstaged*, never *unowned*.
    /// The predicate is `IS NOT NULL`, so a row with no owner must not
    /// be swept in — the same mistake `--stage` had to be argued out of.
    #[test]
    fn a_null_staging_owner_is_not_staged() {
        let c = testdb::fixture();
        let staged = staged_files(&c, 1, 1, None).unwrap();
        assert!(!staged.iter().any(|f| f.file_path == "README.md"));
        assert_eq!(staged.len(), 3);
    }

    /// The bare form does not select `current_hash` and `--staged`
    /// does. That is not tidiness: it is the difference between the two
    /// renderers' new sides, so leaving it `None` here keeps a renderer
    /// from reading a column its Python counterpart never had.
    #[test]
    fn only_the_staged_query_carries_the_current_hash() {
        let c = testdb::fixture();
        assert!(changed_files(&c, 1, 1)
            .unwrap()
            .iter()
            .all(|f| f.current_hash.is_none()));
        let staged = staged_files(&c, 1, 1, None).unwrap();
        let main = staged
            .iter()
            .find(|f| f.file_path == "src/main.rs")
            .unwrap();
        assert!(main.current_hash.is_some());
    }

    /// A deletion carries a NULL `content_hash`, which is why both
    /// renderers must branch on `'deleted'` *before* looking the
    /// content up — in the bare form a NULL hash otherwise trips the
    /// unreadable-content check and prints the wrong line.
    #[test]
    fn a_deleted_row_carries_no_content_hash() {
        let c = testdb::fixture();
        let f = changed_files(&c, 1, 1).unwrap();
        let del = f.iter().find(|x| x.state == "deleted").unwrap();
        assert_eq!(del.file_path, "src/live.rs");
        assert!(del.content_hash.is_none());
    }

    /// `--session <id>` narrows to one owner, and `None` does not.
    ///
    /// All three of the fixture's staged rows are session 7's, so the
    /// scoped form matching the unscoped one is the right answer here
    /// rather than a tautology — session 10 is live and owns nothing,
    /// which is the branch that prints `No staged changes for session`.
    #[test]
    fn the_session_scope_narrows_to_one_owner() {
        let c = testdb::fixture();
        assert_eq!(staged_files(&c, 1, 1, Some(7)).unwrap().len(), 3);
        assert!(staged_files(&c, 1, 1, Some(10)).unwrap().is_empty());
        assert_eq!(staged_files(&c, 1, 1, None).unwrap().len(), 3);
        // An id with no session row at all: the scope is on
        // `vcs_working_state`, not on the join, so this selects
        // nothing rather than erroring.
        assert!(staged_files(&c, 1, 1, Some(999)).unwrap().is_empty());
    }

    /// The scope composes with the branch rather than replacing it.
    ///
    /// Both predicates are in the same `WHERE`, so a live owner on the
    /// wrong branch selects nothing. Worth its own test because the
    /// clause is appended to the SQL by hand and an `OR` would pass
    /// every assertion above.
    #[test]
    fn the_session_scope_does_not_widen_the_branch() {
        let c = testdb::fixture();
        assert!(staged_files(&c, 1, 2, Some(7)).unwrap().is_empty());
        assert!(staged_files(&c, 2, 1, Some(7)).unwrap().is_empty());
    }

    /// The owner id and the session name, which `Staged by:` prints.
    ///
    /// Session 7's `name` is NULL in the fixture, which is the shape
    /// `vcs session start` with no `--name` leaves — so this pins the
    /// *fallback* path and the id that path needs. A named owner is
    /// pinned against CPython instead, on a generated database, in
    /// `crates/templedb-cli/tests/staged_parity.rs`.
    #[test]
    fn the_staged_rows_carry_their_owner_and_its_name() {
        let c = testdb::fixture();
        let f = staged_files(&c, 1, 1, None).unwrap();
        assert!(f.iter().all(|x| x.staged_by_session_id == Some(7)));
        assert!(f.iter().all(|x| x.session_name.is_none()));
        // And the bare form carries neither, which is what keeps its
        // renderer from printing an owner line it has no owner for.
        let bare = changed_files(&c, 1, 1).unwrap();
        assert!(bare.iter().all(|x| x.staged_by_session_id.is_none()));
        assert!(bare.iter().all(|x| x.session_name.is_none()));
    }

    /// Scoped to the project *and* the branch. A branch nothing is
    /// staged on returns nothing rather than the project's rows.
    #[test]
    fn both_queries_are_scoped_to_the_branch() {
        let c = testdb::fixture();
        assert!(staged_files(&c, 1, 2, None).unwrap().is_empty());
        assert!(changed_files(&c, 1, 2).unwrap().is_empty());
        assert!(staged_files(&c, 2, 1, None).unwrap().is_empty());
    }

    /// The committed side resolves through `vcs_file_states` and
    /// `content_blobs`, and comes back as text.
    #[test]
    fn the_committed_side_resolves_through_the_blob() {
        let c = testdb::fixture();
        let text = last_committed_content(&c, 1).unwrap();
        assert!(text.is_some(), "src/main.rs has committed states");
        assert!(text.unwrap().contains("fn main()"));
    }

    /// A file with no commit touching it has no committed content, and
    /// that is `None` rather than an empty string — the renderers'
    /// `or ""` is what turns it into one, and only after the
    /// truthiness test has already branched on it.
    #[test]
    fn a_file_with_no_commits_has_no_committed_content() {
        let c = testdb::fixture();
        assert!(last_committed_content(&c, 14).unwrap().is_none());
    }

    /// `content_by_hash` is text or nothing: a binary blob and a
    /// missing one are both `None`, which is what collapses them into
    /// one branch in the renderer.
    #[test]
    fn content_by_hash_gives_text_or_nothing() {
        let c = testdb::fixture();
        assert_eq!(
            content_by_hash(&c, "h-readme-b").unwrap().as_deref(),
            Some("shared\n")
        );
        assert!(content_by_hash(&c, "h-png").unwrap().is_none());
        assert!(content_by_hash(&c, "no-such-hash").unwrap().is_none());
    }

    /// The active branch is what both forms scope to, and the fixture's
    /// project 1 resolves to one.
    #[test]
    fn the_active_branch_resolves_for_both_forms() {
        let c = testdb::fixture();
        assert_eq!(active_branch(&c, 1).unwrap(), Some(2));
        // A project with neither an active nor a default branch is the
        // `No active branch found` exit, measured live on cathedraldb.
        assert_eq!(active_branch(&c, 3).unwrap(), None);
    }

    /// The aggregate reads the newest row and counts them, and an
    /// empty table is a count of zero rather than no row.
    ///
    /// The second half is the one worth a test: `MAX` over no rows is
    /// NULL and `COUNT(*)` is 0, so the query answers with a row whose
    /// timestamp is absent — which is a *different* reason from a row
    /// whose timestamp is blank, and the two are two lines apart in
    /// [`working_state_staleness`].
    #[test]
    fn the_last_scan_is_the_newest_cached_row() {
        let c = testdb::fixture();
        assert_eq!(
            last_scan(&c, 1).unwrap(),
            LastScan {
                count: 5,
                scanned_at: Some("2026-10-06 00:00:00".to_string()),
            }
        );
        assert_eq!(
            last_scan(&c, 2).unwrap(),
            LastScan {
                count: 0,
                scanned_at: None,
            }
        );
    }

    /// Every one of the probe's seven outcomes, in the order the
    /// function tests them.
    ///
    /// One test rather than seven, because the thing being checked is
    /// the *order*: each arm is reached by making the one before it
    /// pass, so an implementation that tested them in a different
    /// sequence would return a reason that is true about something
    /// other than what it names. The six reason strings are output —
    /// `vcs status` prints `Detecting changes ({reason})...` — so they
    /// are compared as bytes.
    #[test]
    fn the_probe_reports_each_reason_in_the_order_it_tests_them() {
        let dir = std::path::Path::new("/tmp/nowhere-this-test-cares-about");
        let there = |_: &std::path::Path| true;
        let gone = |_: &std::path::Path| false;
        let at = |t: f64| move |_: &std::path::Path| Some(t);
        let no_files = |_: &std::path::Path| None;
        let scanned = LastScan {
            count: 5,
            scanned_at: Some("2026-10-06 00:00:00".to_string()),
        };
        // `2026-10-06 00:00:00` UTC.
        let epoch = crate::strptime_utc_seconds("2026-10-06 00:00:00").unwrap();

        // 1. No rows at all.
        assert_eq!(
            working_state_staleness(
                &LastScan {
                    count: 0,
                    scanned_at: None
                },
                Some(dir),
                &there,
                &at(0.0)
            ),
            Some("first time")
        );
        // 2. Rows, but no timestamp to vouch for them — and the blank
        //    string takes the same arm as the NULL, which is Python's
        //    falsiness and the opposite call from `ended_at`'s
        //    `IS NOT NULL` one module over.
        for absent in [None, Some(String::new())] {
            assert_eq!(
                working_state_staleness(
                    &LastScan {
                        count: 5,
                        scanned_at: absent.clone()
                    },
                    Some(dir),
                    &there,
                    &at(0.0)
                ),
                Some("cached scan has no timestamp")
            );
        }
        // 3. Resolution raised.
        assert_eq!(
            working_state_staleness(&scanned, None, &there, &at(0.0)),
            Some("checkout could not be resolved")
        );
        // 4. Resolved to a directory that is not there.
        assert_eq!(
            working_state_staleness(&scanned, Some(dir), &gone, &at(0.0)),
            Some("checkout is missing")
        );
        // 5. A timestamp `strptime` will not read. `T` rather than a
        //    space, which is a value SQLite's own parser accepts — so
        //    this arm is reachable only because the two parsers differ.
        assert_eq!(
            working_state_staleness(
                &LastScan {
                    count: 5,
                    scanned_at: Some("2026-10-06T00:00:00".to_string())
                },
                Some(dir),
                &there,
                &at(0.0)
            ),
            Some("cached scan timestamp is unreadable")
        );
        // 6. A tree with no members, which is not freshness: against
        //    non-empty cached rows every tracked file is a deletion.
        assert_eq!(
            working_state_staleness(&scanned, Some(dir), &there, &no_files),
            Some("tree has no scannable files")
        );
        // 7. Something newer than the scan.
        assert_eq!(
            working_state_staleness(&scanned, Some(dir), &there, &at(epoch + 1.0)),
            Some("tree changed since last scan")
        );
        // And the only way to be fresh.
        assert_eq!(
            working_state_staleness(&scanned, Some(dir), &there, &at(epoch - 1.0)),
            None
        );
    }

    /// The comparison is `>=`, so an edit inside the scan's own second
    /// counts as a change.
    ///
    /// Its own test because the boundary is the function's one
    /// deliberate inefficiency: `last_modified` has second granularity,
    /// so a strict `>` makes an edit landing in the same second
    /// invisible, and the cost of being conservative is one extra scan.
    /// A port that wrote `>` would pass every other assertion here.
    #[test]
    fn an_edit_in_the_scans_own_second_is_a_change() {
        let dir = std::path::Path::new("/tmp/nowhere-this-test-cares-about");
        let there = |_: &std::path::Path| true;
        let scanned = LastScan {
            count: 5,
            scanned_at: Some("2026-10-06 00:00:00".to_string()),
        };
        let epoch = crate::strptime_utc_seconds("2026-10-06 00:00:00").unwrap();

        assert_eq!(
            working_state_staleness(&scanned, Some(dir), &there, &|_| Some(epoch)),
            Some("tree changed since last scan"),
            "exactly equal must be stale"
        );
        // The smallest representable step below it is fresh, which is
        // what says the boundary is at the second and not near it.
        assert_eq!(
            working_state_staleness(&scanned, Some(dir), &there, &|_| Some(
                epoch - f64::EPSILON * epoch
            )),
            None
        );
    }
}
