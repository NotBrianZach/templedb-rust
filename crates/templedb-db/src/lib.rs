//! Database access for the TempleDB port, over SQLite or Postgres.
//!
//! Scope note: this layer is deliberately READ-ONLY. The Python
//! implementation owns every write path to the live SQLite database, and
//! those write paths are where the hard-won invariants live —
//! session-scoped staging, checkout role resolution, blob-age guards. A
//! reader cannot violate any of them, so porting reads first lets the
//! two implementations coexist against one live database instead of
//! racing for authority over it.
//!
//! # The backend split
//!
//! There is one [`Store`] trait with one interesting method, and two
//! implementations of it. Query modules write SQLite-flavoured SQL with
//! `?N` placeholders; [`Dialect::bind`] translates the placeholders for
//! Postgres, and the two or three queries that genuinely cannot be
//! written once `match` on [`Dialect`] in the module that owns them.
//!
//! The alternative — a trait method per command, implemented twice —
//! was rejected because it would mean two copies of every query when
//! fewer than a tenth of them differ, and two copies drift. See
//! `store.rs` for the full argument.
//!
//! What this buys, concretely: the cross-backend diff becomes a test of
//! the port rather than of the translation. Where the Python comparison
//! asks "does this answer the same as the implementation we are
//! replacing", the backend comparison asks "does this answer the same
//! regardless of where the bytes live", and a query that passes both is
//! pinned from two directions.
//!
//! The command that forced the sharpest version of this was
//! `search content`. Built on FTS5's `MATCH`, `snippet()` and bm25
//! `rank`, it had no Postgres translation that returned the same rows —
//! measured, the two indexes disagree on roughly a quarter of the hit
//! set, because FTS5 stems with Porter and Postgres with Porter2. So
//! matching, ranking and snippet rendering all moved into Rust
//! ([`textsearch`]), with SQL left to narrow candidates using a `LIKE`
//! both engines read identically. The command now means one thing; the
//! cost is that its semantics are substring rather than stemmed, which
//! is a deliberate break from the Python implementation. See
//! `textsearch.rs`.
//!
//! # Two properties inherited from specific Python bugs
//!
//! 1. `journal_size_limit` is set on the SQLite backend. It was unset
//!    there (`-1`, unlimited) and nothing in the tree configured it, so
//!    a WAL that spiked once stayed spiked: 5.9 GB against a 776 MB
//!    database on 2026-10-04.
//!
//! 2. Statements cannot be left open across caller code. The Python
//!    side pinned WAL checkpoints twice by leaving an un-exhausted
//!    cursor holding a read transaction. In the original version of
//!    this crate that was a property of `rusqlite::Statement`'s `Drop`;
//!    it is now a property of [`Store::query`], which materialises
//!    every row and hands back owned values, so there is no cursor for
//!    a caller to hold.
//!
//! # Module layout
//!
//! One module per Python command family, so the SQL for a given noun
//! lives in exactly one place and the CLI cannot reach around it. Names
//! are re-exported flat: callers write `templedb_db::list_projects`, not
//! `templedb_db::projects::list_projects`.

mod backend;
mod checkouts;
mod classify;
mod clock;
mod collapsed;
mod commit;
mod conflict;
mod conn;
mod content;
mod dialect;
mod difflib;
mod doctor;
mod edittree;
mod entities;
mod exit;
mod filemark;
mod filerm;
mod files;
mod fileset;
mod fuzzy;
mod intent;
mod invocation;
mod like;
mod materialize;
mod mirror;
// `pub` for one reason: `tests/backend_parity.rs`'s search half has to
// build the Postgres arm's corpus the way `mirror` really builds it, and
// the only faithful way to do that is to call the function `mirror`
// calls. A hand-rolled copy of the encoding in the fixture would make the
// comparison agree with its own mistake — step 62's blind spot, where one
// declaration rendered both sides of a byte-diff.
pub mod pgtext;
mod projects;
mod retype;
mod scan;
mod search;
mod session;
mod source;
mod statediff;
mod status;
mod store;
mod summary;
mod textsearch;
mod tree;
mod treecommit;
mod value;
mod vcs;
mod workingstate;
mod writer;

pub use backend::pg::PgStore;
pub use backend::sqlite::SqliteStore;
pub use invocation::{record_invocation, Arg, Invocation};
// The four writers are ahead of the CLI, like `tree`'s, `content`'s,
// `scan`'s, `edittree`'s, `conflict`'s and `materialize`'s exports
// before them, and for a reason that is now the ordinary one rather
// than a concession: each is one or two statements with no deferred
// half, so the step-50 argument that gates an incomplete transaction
// has nothing to apply to. What they are missing is three commands —
// `project checkout`, `admin checkout-gc` and `edit` — and none of
// those can be written before these exist. See `checkouts.rs`.
//
// `classify_checkout_path` is spelled out rather than aliased, and the
// name differs from upstream's on purpose: `classify_path` directly
// above is `importer.scanner`'s 179-pattern file-type classifier, and
// upstream calls this three-line role rule by the same name on a
// different class. `delete_checkout` likewise — a flat
// `templedb_db::delete` would say nothing about what it deletes.
// Step 56 adds `admin checkout-gc`'s three reads and the one write its
// library layer was still missing — `find_stale_checkouts`,
// `orphaned_snapshots`, `prune_orphaned_snapshots` and `path_exists`,
// with the fourth read (`orphaned_file_entities`) in `entities.rs`
// beside the table it reads. With these the command needs no library
// function this crate does not have; what it needs is its stdout, and
// that is a surface rather than a safety question — step 54's
// distinction, applied to a command that cannot be measured here at
// all. See the module note for why the measurement is what is missing.
pub use checkouts::{
    active as active_checkouts, checkout_at, checkout_root, classify_checkout_path,
    clear_snapshots, create_or_update as create_or_update_checkout,
    current_session as current_checkout_session, deactivate as deactivate_checkout,
    delete_checkout, edit_session, find_stale_checkouts, is_writable, live_sessions,
    orphaned_snapshots, path_exists, prune_orphaned_snapshots, refusal_name, repo_url,
    resolve_for_write, Checkout, CheckoutKind, EditSession, NoEditCheckout, Purpose, StaleCheckout,
};
pub use classify::{
    classify_path, is_ignored_path, pattern_count, skip_pattern_count, GENERIC_TEXT_TYPE,
};
pub use clock::{
    julian_day, julian_day_ms, sqlite_datetime, strptime_utc_seconds, timestamp_of_ms, Age, Clock,
    Freshness, NOW_ENV,
};
pub use collapsed::{collapsed_expansion, raw_shell_command, shlex_split};
pub use commit::{
    advance_branch_head, branch_head, commit_hash, commit_staged, CommitOptions, CommitOutcome,
};
// Ahead of the CLI, like `tree`'s, `content`'s, `scan`'s, `edittree`'s
// and `materialize`'s exports, and for the sixth time with the same
// reasoning: this is `templedb commit <slug> <dir>`'s conflict decision
// without its write. It is verifiable against CPython on its own —
// `_detect_conflicts` is a read, so the oracle can call the reference
// implementation on the live database — and the alternative is landing
// the refusal that stands between a user and the 2026-09-13 revert at
// the same time as the write it refuses. `detect_conflicts` is spelled
// out rather than aliased because `materialize::conflicts` already owns
// the plural name for a different question. See `conflict.rs`.
pub use conflict::{
    abort_lines, change_report, checkout_id, conflict_refusal_lines, decide as decide_conflicts,
    detect_conflicts, mass_delete_lines, mojibake_lines, mojibake_suspects, mojibake_warnings,
    prompt as strategy_prompt, refuse_revert_lines, unresolved_conflicts, Conflict, ConflictKind,
    Decision, Mojibake, Prompt, Strategy,
};
pub use conn::{db_path, open_ro, target, Target, URL_ENV};
// Ahead of the CLI, like `tree`'s exports and for the same reason: this
// is `_scan_changes`'s content record, and the moment to establish what
// a stored hash is a hash *of* is before a write depends on the wrong
// answer. `read_file_content_at` is deliberately absent — see
// `content.rs`.
pub use content::{
    decode_universal_newlines, inline_threshold, is_binary_file, read_file_content, Body,
    FileContent, BINARY_EXTENSIONS, DEFAULT_INLINE_THRESHOLD, INLINE_THRESHOLD_ENV,
};
pub use dialect::Dialect;
pub use difflib::{context_diff, splitlines, unified_diff, Match, Opcode, SequenceMatcher, Tag};
pub use doctor::{
    check_history, fs_root_count, live_check_names, render as render_check_run, substrate_count,
    CheckRun, FsRoot, HistoryFilter, Substrate, CHECK_NAMES, CHECK_SUBSTRATES, FILESYSTEM_ROOTS,
    NO_HISTORY,
};
// Ahead of the CLI, like `tree`'s, `content`'s and `scan`'s exports.
// `classify_edit_tree` is the *prune*'s question rather than a
// command's, so the commands that will reach it — `admin checkout-gc`
// and the retire-on-session-end path — are both writes that deactivate
// a `checkouts` row. The verdict is verifiable against CPython on its
// own and nothing it does touches a row, so it lands before them. See
// `edittree.rs`.
//
// `find_retired_edit_checkouts` is ahead of the CLI for the same
// reason and is the *other* half of the same phase: those two writes
// are the only callers either function has, so the pair lands together
// and the commands follow.
pub use edittree::{
    classify_edit_tree, find_retired_edit_checkouts, split_deletion_debris,
    split_git_deletion_debris, EditTreeReport, RetiredEditCheckout, TreeFileAge, TreeVerdict,
    NO_DIRECTORY,
};
pub use entities::{
    bucket_for, dead_imports, entity_stats, explore, observations, orphaned_file_entities,
    search_entities, shortest_path, trace, DeadImport, Direction, Edge, EntityMatch, Explored,
    GraphStats, Observation, PathResult, TraceHit, Traced, BUCKETS,
};
pub use exit::{code_of, Coded, NOT_FOUND, NO_PATH, STALE_BASE, USAGE};
pub use filemark::{mark_file, mark_line, EditMode, MarkOutcome};
pub use filerm::{remove_file, rm_line, RmOutcome};
pub use files::{
    current_hash, current_text, list_files, read_file, tracked_files, EditModeFilter, FileEntry,
    TrackedFile,
};
pub use fileset::{
    check_mojibake, content_hash, line_count, mojibake_repr, mojibake_runs, project_id_exact,
    resolve_project_exact, set_file, verify_current, Content, SetOptions, SetOutcome, Staged,
};
pub use fuzzy::{match_file, match_project, simple_score, FileLookup, FileRef, ProjectLookup};
pub use intent::{
    applied_lines, apply_intent, base_is_stale, cancel_intent, cancelled_line, create_intent,
    created_lines, list_intents, marker as intent_marker, patch_summary, render as render_intent,
    render_full as render_intent_full, show_intent, Applied, ApplyRefusal, CancelRefusal,
    CreateOptions, Created, Intent, IntentFilter, IntentSummary, NO_INTENTS,
};
// Ahead of the CLI, like `tree`'s, `content`'s, `scan`'s and
// `edittree`'s exports, and the last of the five that can be: this is
// `materialize`'s decision without `materialize`'s effect. Exported
// now because the decision is verifiable against Python on its own —
// run the reference implementation in a temporary `HOME` and diff the
// tree it produces against what the plan predicted — and because the
// alternative is landing the port's first file-destroying write at the
// same time as the rules it destroys by. See `materialize.rs`.
// Since 2026-11-25 this is the decision *and* the effect: step 5's
// write half landed with it, so the comment above is history rather
// than the current boundary. `Materialized` is spelled out rather than
// aliased, and `intent`'s `Applied` is why — three types in this crate
// would otherwise want the same name.
pub use materialize::{
    active_files, checkout_dir, checkout_dir_for, conflicts, deleted_paths, ensure_writable,
    gitignored, index_modes, materialize, path_bytes, plan, plan_for, realpath, sweep_walk, DbFile,
    ExecSource, Failure as MaterializeFailure, Materialized, Outcome as MaterializeOutcome,
    Payload, Plan, Reason, Refusal as MaterializeRefusal, Removal, Swept, Write,
};
pub use mirror::{
    check_freshness, mirror, Drift, FreshnessReport, TableReport, MIRRORED_TABLES, READ_SUBSET_DDL,
};
pub use projects::{
    list_projects, list_projects_filtered, project_detail, Project, ProjectDetail, ProjectFilter,
};
pub use retype::{
    apply_changes as apply_retype, propose as propose_retype,
    propose_in_tx as propose_retype_in_tx, render as render_retype, retyped_line,
    Applied as RetypeApplied, Change, Debris, RetypeFilter, RetypeProposal, AUTO_CATEGORY,
    AUTO_DESCRIPTION, DRY_RUN_NOTICE,
};
// Ahead of the CLI for the third time, and the last of the three that
// can be: `scan_changes` is `templedb commit <slug> <dir>`'s input
// half, and that command is the tree layer's step 6. Exported now
// because the half that reads is verifiable on its own — see `scan.rs`
// — and because the alternative is landing it together with the first
// thing in this port that can destroy a file.
pub use scan::{
    added_after_workspace_was_cut, is_mass_deletion, render_debris, render_lost, render_skips,
    scan_changes, ChangeKind, Changes, ScanChange, MASS_DELETE_FLOOR, MASS_DELETE_FRACTION_DEN,
    MASS_DELETE_FRACTION_NUM,
};
// `corpus_stats` and `CorpusStats` are exported for the same kind of
// reason step 77 made `bucket_for` public, and for no other: the
// divergence between its two dialect arms is invisible to any comparison
// of *answers*, because the score it feeds is not printed. The only
// possible guard is one that reads the function itself. No command calls
// either name.
pub use search::{corpus_stats, search_content, search_files, FileNameHit, SearchHit};
pub use session::{
    git_user_name, hostname, resolve as resolve_session, resolve_id_tx as resolve_session_id_tx,
    resolve_strict as resolve_session_strict, resolve_tx as resolve_session_tx, SessionId,
    SESSION_ID_ENV, SESSION_NAME_ENV,
};
pub use source::{revisions, snapshot, snapshot_body, Revision, Snapshot, SnapshotBody};
pub use statediff::{capture, compare, diff, DbState, TableDelta, TableState};
pub use textsearch::CorpusStats;
// `vcs status`'s reads. The command arrived in step 103; what follows was
// written before it. The third export
// here that is ahead of the CLI rather than behind it, after
// `workingstate` and `treecommit`'s decision half, and the reason is the
// same one step 57 gave for not inventing a caller: what is missing is
// the rendering, not a safety question. The functions are verified
// against CPython on generated databases by `tests/status_parity.rs`,
// which is a stronger check than a port-only subcommand could be —
// Python has no such surface to diff against.
//
// This comment named `_active_merges`' 26th mirrored table as the
// second thing missing until step 69, which landed it: the table is in
// the subset, `active_merges` is the read and `render_active_merges` is
// one of `_human`'s 25 prints. So the export is *more* ahead of the CLI
// than it was, and the one function here that renders is the measure of
// it — nothing in this crate prints, and `render_active_merges` returns
// lines nobody passes to a stream yet.
//
// Step 71 finished the rendering and did not change that sentence's
// point, only its arithmetic: `render_status` is the **whole** of
// `_human`, so what is ahead of the CLI is now every line the command
// prints rather than one of them. The gap left is no longer a rendering
// at all — it is `--refresh`, which is a write, and the `fuzzy_match` /
// `emit_error` wiring above it. See `status.rs`' *Why this is not the
// command*.
pub use status::{
    active_merges, all_sessions_view, all_sessions_view_after, checkout_info, get_status,
    get_status_after, render_active_merges, render_checkout_header, render_status,
    status_tree_mismatch, ActiveMerge, CheckoutInfo, Lists, SessionGroup, Status,
};
pub use store::Store;
pub use summary::{
    fleet_reconciles, graph_facts, handoff_inbox, hygiene, ingest_adapters, invariant_results,
    live_reconciliations, observe, reconciliation_counts, AdapterRuns, GraphFacts, HandoffInbox,
    HygieneRow, InvariantResult, MachineReconcile, Reconciliation, ReconciliationCounts,
    SummaryFacts,
};
// No command reaches this module yet, which makes it the one export
// here that is ahead of the CLI rather than behind it. Deliberate: the
// tree digest is the *precondition* for porting a tree write, so it
// lands before the first one, and the two `SKIP` sets land with it so
// that `materialize` cannot be written against a merged copy of them.
// See `tree.rs`.
pub use tree::{
    count_lines, decode_utf8_ignoring_errors, extract_component_name, newest_mtime, scan_directory,
    untracked_in_tree, walk_tree, Scan, ScannedFile, Tree, TreeFile, BINARY_ASSET_TYPES,
    GENERIC_BINARY_TYPE, MATERIALIZE_SKIP_DIRS, SCANNER_SKIP_DIRS,
};
// Ahead of the CLI, like the six exports above it, and for a reason
// none of those had: this is the first *database* write in the port
// exported before its command. Five of the six were reads, and the
// argument was always that a read is verifiable on its own; the sixth
// was `materialize`'s effect, which writes files and completed a
// decision half that was already exported.
//
// Here the decision half of the transaction is precisely what is
// missing. `templedb commit <slug> <dir>`'s transaction has four more
// blocks in it — the three per-file writers, `_settle_working_state`
// and the snapshot refresh — and a command wired up now would be one
// that commits a branch head, a session head and a metadata row and no
// files: history naming no content. So the blocks land, tested through
// the writer directly, and the command waits for the half that moves
// content. See `treecommit.rs`.
//
// Step 50 added the metadata block and did not change that argument,
// only the count. It is worth saying why it did not weaken it: a
// metadata row is a row *about* a commit, so landing it ahead of the
// per-file writers makes the incomplete history more completely
// described rather than more complete. `collect_commit_metadata` is
// also the first export here that is a pure function of flags the port
// has no flags for yet, which is why `MetadataOptions::default()` is
// documented as the top-level alias's entire surface.
//
// Step 52 added `write_file_changes`, which is the block that moves
// content, and step 53 added `refresh_checkout_snapshots`, which is the
// one that kept the argument alive — upstream labels it
// `CRITICAL ... This prevents false conflicts on next commit`, and the
// conflict detector reads `checkout_snapshots`, so a command wired up
// without it would have committed correctly and then reported every
// file it had just committed as conflicted on the next run.
//
// **That argument is now spent, and this is the honest statement of
// where the command stands.** What is left of upstream's `commit()`
// below the seam is three `print`s and a `logger.info`: no statement,
// no table, nothing a wrong answer could corrupt. So the reason there
// is still no command here is no longer "a block is missing that would
// make it unsafe" — it is only that the lines and the wiring are step
// 54's, and claiming otherwise would be this README's own
// *Blocked-reasons go stale* failure written into the tree. The next
// step is a surface, not a safety question.
pub use treecommit::{
    collect_commit_metadata, commit_file_names, python_success_lines, refresh_checkout_snapshots,
    success as commit_success, tree_commit, tree_commit_hash, write_commit_metadata,
    write_commit_row, write_file_changes, CommitBranch, CommitMetadata, CommitRow, CommitSummary,
    CommittedFile, FilesWritten, MetadataOptions, SessionHead, SnapshotRefresh, TreeCommitOptions,
    TreeCommitted,
};
pub use value::{Row, Value};
pub use vcs::{
    active_branch, branches, changed_files, commit_detail, commit_log, content_at_commit,
    content_by_hash, content_versions, current_content, last_committed_content, last_scan,
    parent_hash, pending_in_session, staged_files, version_text, working_state_staleness, BlobKind,
    BranchEntry, CommitContent, CommitDetail, CommitEntry, ContentVersion, FileChange, LastScan,
    Visibility, WorkingFile,
};
pub use workingstate::{
    detect_changes, render as render_refresh, Counts as RefreshCounts, Detection, Effect, Refresh,
    StagedRow, StaleFile, StateRecord, REPORT_SAMPLE,
};
pub use writer::{write_target, PgWriter, OPT_IN_ENV, WRITE_URL_ENV};

// Nothing from `rusqlite` or `postgres` is re-exported. The previous
// revision of this file re-exported `rusqlite::Connection` "so the CLI
// crate never names rusqlite itself", with a comment noting that a CLI
// which *could* name the driver would eventually reach around the SQL
// layer. Supporting a second backend settled it: there is no longer a
// single driver type to export, and the CLI now holds a `dyn Store`,
// which it cannot run SQL through without coming here first.

#[cfg(test)]
pub(crate) mod testdb;

// The scratch-root registry, and the two tests that are about *it*
// rather than about any one helper. `scratch` is `pub(crate)` because
// every test module in this crate claims through it;
// `tests/tree_parity.rs` is a separate crate and brings the same file in
// with `#[path]`, which is why the checks are a second module rather
// than a `mod tests` inside it.
#[cfg(test)]
pub(crate) mod scratch;

#[cfg(test)]
mod scratch_check;
