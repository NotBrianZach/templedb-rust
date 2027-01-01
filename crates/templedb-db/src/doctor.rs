//! `templedb doctor history` — the read half of the doctor family.
//!
//! # Why only the read half, with numbers
//!
//! `doctor` has two subcommands. The README's porting order said for a
//! long time that both sat behind the write-path design document, on
//! the grounds that `doctor entities` inserts into `invariant_checks`.
//! That reasoning expired when the write path landed, so the entry was
//! re-measured on 2026-10-29 and the real obstacle is a different one.
//!
//! **`doctor entities` is 56 checks, classified by what each one
//! reads**, and the classification is [`CHECK_SUBSTRATES`] — one row
//! per roster name, read out of the check's own body:
//!
//! | | blocker |
//! |---|---|
//! | **A** | every table the query names is in the mirrored subset |
//! | **B** | the query names a table outside it |
//! | **C** | the *subject* is SQLite's own engine or catalogue: `pragma_foreign_key_check`, `pragma_function_list`, an enumeration of `sqlite_master`, the `-wal` sidecar |
//! | **D** | reads a filesystem |
//! | **E** | reads the Python implementation's own argparse tree |
//!
//! **No counts in this table, deliberately.** It carried five of them
//! from 2026-11-05 to 2026-12-23 and nothing read any of them; the
//! per-bucket figures are in the README, where
//! `gate_counts::the_readme_states_the_substrate_counts_the_table_holds`
//! derives them from [`CHECK_SUBSTRATES`]. The precedence between
//! buckets, which three checks need and the old table never stated, is
//! on that constant.
//!
//! # What the prose table cost, 2026-11-05 to 2026-12-23
//!
//! It was measured against a **44**-name roster and the roster reached
//! 56. Step 73 made the tense honest and said the difference was
//! unclassified; step 83 priced it at twelve and deferred it again. The
//! twelve were re-derived in step 84 and so were the other 44, because
//! **the 44 were never recorded as a set** — only as five counts — so
//! no reader could tell which names the old table had or where it put
//! them. That is this README's own rule arriving late: a number
//! recounted later can only be checked against the thing it counted.
//!
//! Three of the old table's statements were wrong about *today*, and
//! all three are corrected below rather than above, because the
//! paragraphs they sat in are still the right explanation:
//!
//! * **The subset is 27 tables, not 21.** Bucket A is defined by
//!   membership in it, so the A/B line moved when the mirror grew and
//!   the definition did not follow. `MIRRORED_TABLES` is the count, and
//!   it is `TABLES.len()` rather than a numeral.
//! * **`checkout_roles_are_unambiguous` was described two ways in this
//!   one doc, and they contradict each other.** *What the
//!   re-derivation moved* called it "pure SQL"; the paragraph on D
//!   listed it among the four that "read a checkout tree". Its body is
//!   a query over `checkouts`, `projects` and `vcs_sessions` — all
//!   mirrored — plus one `Path(...).is_dir()` that filters the rows, so
//!   it is neither. It is **D**: a filesystem read, load-bearing, of
//!   directory existence only.
//! * **Three of D read a checkout tree, not four**, which follows. The
//!   other three — `checkout_matches_db`, `checkout_files_are_mode_locked`
//!   and `generated_file_matches_generator` — read file content or a
//!   `st_mode` and genuinely need the tree fixture pinned. This one
//!   needs a directory to exist, which is cheaper than step 26's
//!   harness, so that harness unblocks three of these and the fourth
//!   was already unblocked by something smaller.
//!
//! # Upstream classifies its own checks, and step 84 diffed the two
//!
//! `services/verification_service.py` carries a `(reason, detail)` pair
//! per check name — `reads-host`, `reads-clock`, `digest-costlier`,
//! `reads-code`, `derived-wide` — for every check whose verdict its
//! incremental verifier cannot reuse, plus a `FOOTPRINTS` registry of
//! the ones it can. Found 2026-12-23 while bucketing the arrival below
//! and recorded then; compared in step 84.
//!
//! The two are not the same partition and neither is wrong, because
//! they answer different questions: upstream asks whether a *verdict*
//! can be carried forward, this table asks whether this port can
//! evaluate the check at all. `roster_parity.rs`'s third arm asserts
//! the three directions in which a disagreement would mean this port is
//! wrong, and records the two where it would not. The sharpest of those
//! is `every_generation_with_commit_has_relation`: upstream calls it
//! `reads-host` and its body is pure SQL over `nix_generations`, which
//! is a fact about where that table's rows come from rather than about
//! what the check does.
//!
//! **And the growth is not only growth, which is why the table cannot
//! be patched by addition.** Of the six distinct revisions of
//! `cli/commands/entity.py` installed on 2026-12-15 — counted in
//! revisions rather than in closures, because a rebuild landed an eighth
//! closure of the same revision within hours of the first reading — the
//! newest carries a 55-name roster and the next carries **51**, and the
//! two differ in six names rather than four:
//! `authority_claims_are_stable`, `branch_heads_are_published`,
//! `session_bases_are_not_self_owned`,
//! `commit_project_matches_branch_project` and
//! `test_claims_rest_on_verified_runs` arrived, and
//! `symbol_refs_are_authority_disjoint` **left**. Whether that name was
//! among the 44 is not checkable from here — no closure from
//! 2026-11-05 is still installed to count — so the claim is the weaker
//! and sufficient one: the roster loses names as well as gaining them,
//! so the table cannot be brought current by addition, and a reader who
//! read it as a subset of today's roster could be wrong by name and not
//! only by count. The departed name is the subject of step 73 — see
//! [`CHECK_NAMES`] and `summary_view.rs`.
//!
//! **Re-measured 2026-12-23 and the roster had moved again**, which is
//! eight days. Four distinct revisions of `cli/commands/entity.py` are
//! installed across seven closures, and the spread is wider than step
//! 73's: the newest carries **56**, two revisions carry 55 with
//! identical rosters, and the oldest has no `_checks()` and no
//! `CHECK_NAMES` at all, so the roster is not readable from it by the
//! mechanism `roster_parity.rs` uses. The newest differs from the two
//! 55-name revisions in exactly one name: it gained
//! `promoted_findings_are_reconciled` and lost nothing. That check's
//! own docstring is dated 2026-12-23, so it was written the same day
//! this step copied it.
//!
//! It goes in **B**, by upstream's query rather than by its name: it
//! reads `agent_finding_promotions LEFT JOIN agent_session_sections`
//! and neither table is in the mirrored subset. That is the bucket this
//! port cannot reach, so the arrival moves the bill in the direction
//! that keeps `doctor entities` deferred.
//!
//! **D is not one obstacle, and which root each of its members opens is
//! [`FILESYSTEM_ROOTS`]** — one row per D check, so the split is data
//! and not a count. Step 26's tree-pinning harness unblocks the
//! `FsRoot::CheckoutTree` rows and nothing else there. This paragraph
//! named `checkout_roles_are_unambiguous` among them until 2026-12-23;
//! it reads a directory's existence and no file, so the harness was
//! never what it needed.
//!
//! **This paragraph was itself a table with no reader until step 85** —
//! step 84's own defect, one level finer and in step 84's own prose.
//! Here it got the three right and the *rest* wrong: it listed four
//! roots with one check each, which accounted for 8 of D's 11 members,
//! and `/proc` was absent though two checks read it. The README's copy
//! of the same paragraph failed differently, saying "Only 3" above a
//! list of four names and closing with "unblocks four" — two prose
//! copies of one split, each stale in its own way, neither readable by
//! any stage. That is the argument for the constant rather than for a
//! third correction.
//!
//! The split is by **what would unblock the check**, not by whether the
//! path sits under a checkout, and `exec_targets_are_executable` is why
//! that distinction had to be written down. Two of its three roots are
//! `~/.config/templedb/checkouts` and `~/.config/templedb/edit-workspaces`,
//! so it does `stat` files inside a checkout — but the paths come from
//! `systemctl show` by way of `services.systemd_health.exec_targets`,
//! and pinning a tree pins nothing about what a unit's `ExecStart`
//! names. A classification by path prefix would have put it in the
//! harness's bucket and been wrong.
//!
//! # What the re-derivation moved
//!
//! The old table had one bucket of 15 called "read something that is
//! not a database" and it was doing two jobs. Splitting it reports a
//! blocker the single bucket hid:
//!
//! **C is blocked by the verification backend, not by the tree.** Those
//! checks ask SQLite about itself — the numeral this sentence carried
//! said *eight* and the bucket holds seven, which is the same defect
//! again and in the same paragraph's neighbour. A mirrored Postgres has no
//! `sqlite_master`, no `pragma_function_list` and no `-wal` sidecar, so
//! there is nothing for the cross-backend digest to compare and nothing
//! for the byte-diff sweep to run against. That is a harder constraint
//! than the tree-pinning harness and it was not visible while the two
//! categories shared a row.
//!
//! **One check the old table counted as a filesystem read is pure
//! SQL.** `working_state_references_valid_files` is a `LEFT JOIN`
//! orphan check over `vcs_working_state` and `project_files`, both
//! already mirrored, and it is portable today — bucket A.
//!
//! **This paragraph said "two" and the second was wrong**, which step
//! 84 found by reading the body rather than the prose.
//! `checkout_roles_are_unambiguous` is a query over `checkouts`,
//! `projects` and `vcs_sessions` plus exactly one `Path(...).is_dir()`
//! liveness filter. That filter decides which rows are compared, so the
//! check is not pure SQL and cannot run without a filesystem: it is
//! **D**. What is true of it, and what this paragraph was reaching for,
//! is the weaker claim — it reads no file *content* and needs no
//! pinning, only directory existence, which is why it is the one member
//! of D that step 26's harness was never needed for. The paragraph on D
//! above simultaneously listed it among the checks that "read a
//! checkout tree", so this one name was described two incompatible ways
//! in one module doc for seven weeks, and nothing compared the two
//! sentences because nothing compared the bucket. That is the shape
//! step 82's closing observation names, found one level down from where
//! step 83 looked for it.
//!
//! **One check is unportable in principle, not yet.**
//! `cli_help_is_populated` imports `cli.core` and walks argparse's
//! `_choices_actions`; its subject is the Python CLI's own parser tree.
//! There is no Rust statement of that invariant, so "arrives whole,
//! late" is not reachable for `doctor entities` either — one short of
//! the whole set, the exit status still cannot be reproduced. It is two
//! checks rather than one since `help_groups_cover_all_commands`
//! arrived; both are bucket E, and `roster_parity.rs`'s third arm pins
//! that bucket against upstream's own `reads-code` in both directions.
//!
//! **One is portable but is a project.** `no_undefined_names` reads
//! templedb's Python source *out of `content_blobs`*, not off the disk,
//! so it is in category A — but running it means a Python parser and
//! scope analyser in Rust. The substrate is mirrored; the analysis is
//! not written.
//!
//! So a ported `doctor entities` would run **22 of 56** and print
//! `(not ported)` 34 times. Stated as the pair of counts rather than as
//! a percentage, which is this README's rule for a ratio; the figures
//! were 17 of 44 while the roster was 44. That is the shape `summary`
//! already has — seven panes of nine — at a ratio that inverts the
//! argument: `summary` names what is missing and this would mostly be
//! naming. Its exit status is `0 if not problems else 1`
//! over the *whole* set, so a partial run cannot even reproduce the
//! status, which is the one part of a diagnostic command a script reads.
//!
//! It also writes three things, not one. `invariant_checks` is mirrored;
//! the claims it asserts on success and the `reconciliations` episodes
//! it opens and settles are a second and third write path, and the
//! claims tables are outside the subset entirely.
//!
//! None of that is an argument about difficulty. It is the boundary rule
//! the subset has followed since it was built — follow the readers — and
//! `doctor entities` is on the far side of it for the same reason the
//! systemd pane is.
//!
//! # `doctor history`, which is none of that
//!
//! A single `SELECT` over `invariant_checks`, already in the mirrored
//! subset, and the projection turns out to be **exactly the five
//! columns already carried**. The query names seven: `duration_ms` and
//! `sample_issues_json` are selected and never printed — the same shape
//! as `vcs log`'s `files_changed`, a value computed and thrown away, and
//! the reason the mirror does not need to grow for this command.
//!
//! So this port is a new command that adds no table, no column and no
//! new verification machinery. It is byte-diffable, which is the
//! property `doctor entities` could never have.

use std::collections::BTreeSet;

use anyhow::{Context, Result};

use crate::store::Store;
use crate::value::Value;

/// The names `doctor entities` defines, in upstream's own source order.
///
/// # Why a roster lives in a port that does not run the checks
///
/// `summary`'s doctor pane needs to know which invariants *exist*, and
/// that is a different question from which have ever been recorded.
/// Deriving the first from the second is the bug upstream fixed on
/// 2026-12-14, and its own comment records what it cost: a check that
/// had been renamed went on being counted as a passing invariant for 67
/// days, and because the pane dates itself by its **oldest** per-check
/// result, the ghost also pinned a permanent `stalest 67d ago` — a
/// staleness warning that never clears, which reads as no warning.
///
/// So the roster has to come from code on both sides. Python's comes
/// from its own: `set(EntityCommands().CHECK_NAMES)`, which is
/// `[name for name, _fn in self._checks()]` — the list that drives the
/// run, so upstream's roster and upstream's behaviour cannot disagree.
/// This port runs none of the checks (see the table above), so it has
/// no equivalent list to derive one from and this constant is a
/// **restatement** of upstream's. That is the first divergence in this
/// step and it is a divergence of mechanism rather than of answer: the
/// two lists agree today, and nothing structural keeps them agreeing.
///
/// # The second divergence: this port cannot degrade
///
/// Upstream's lookup is wrapped in `try: … except Exception:`, and the
/// fallback is `live = {c['check_name'] for c in recorded}` — the
/// recorded names, which is the pane this port printed *before* this
/// step and the bug the step closes. Its comment: "Never let the roster
/// lookup break the pane; fall back to the old behaviour, which is wrong
/// in one way rather than absent entirely."
///
/// So upstream has two panes and this port has one. A `const` in a
/// compiled binary has no import to fail and nothing to fall back to, so
/// on the day upstream's `entity.py` does not import — it is the largest
/// module in the package, and a bare `except Exception` catches a syntax
/// error in a half-written check as readily as a missing dependency —
/// this port prints the correct pane and the reference prints the old
/// one. Recorded rather than reproduced: a fallback here would be a
/// branch whose trigger condition cannot occur, which is unreachable
/// code asserting nothing. See the README's *The second divergence: the
/// port cannot degrade* for the reachability argument in full.
///
/// # What keeps it honest
///
/// `tests/roster_parity.rs` asks the reference for its own list — it
/// `exec`s the launcher's interpreter, imports `EntityCommands` and
/// diffs `CHECK_NAMES` against this constant. It does **not** restate
/// the list, and it does not state its length, for the reason the
/// README's *A hand-written key list blinds BOTH sides* entry gives:
/// a guard fed from the same hand-written source as the thing it
/// guards agrees with it by construction.
///
/// A red `roster-oracle` therefore means **upstream moved**, not that
/// this port regressed. The remedy is to copy the new list, and the
/// test's failure message says so.
///
/// # No count, deliberately
///
/// Spelled `&[&str]` rather than `[&str; N]`. An array length is a
/// numeral in the source, and this README's own rule is that a
/// gate-checked number must be the one the gate reads: the length that
/// matters is CPython's, which the oracle reads at run time, and a
/// second copy of it here would be a number nothing checks.
///
/// **This paragraph wrote `[&str; 55]` until 2026-12-23 and the
/// illustration had itself decayed** — the roster was 56 by then. The
/// numeral is gone rather than corrected, because a doc arguing that an
/// unchecked copy of a number rots is the last place that should hold
/// one. It is the cheapest possible instance of the claim it makes.
pub const CHECK_NAMES: &[&str] = &[
    "edit_intent_applied_to_valid_commit",
    "every_edit_intent_has_entity",
    "every_commit_has_entity",
    "relations_reference_valid_entities",
    "report_impls_reference_valid_reports",
    "report_impls_reference_valid_commits",
    "every_tool_call_has_entity",
    "every_generation_with_commit_has_relation",
    "every_deployment_has_entity",
    "fleet_machines_reconciled_within_7_days",
    "entity_counts_match_source_tables",
    "every_entity_has_sync_scope",
    "machine_local_kinds_never_fleet_scope",
    "no_import_cycles",
    "hygiene_no_untracked_dead_growth",
    "no_expired_active_sessions",
    "deploy_stages_have_no_stale_runs",
    "working_state_references_valid_files",
    // Arrived 2026-12-23, and at index 18 rather than at the end: this
    // list is in upstream's source order and `_checks()` registers it
    // here, among the dangling-reference checks and immediately before
    // `foreign_keys_hold`, which its neighbour's docstring calls the
    // generic form of the same question. Both arms of
    // `roster_parity.rs` compare sets, so nothing in the gate would
    // notice it appended instead — the order is a property this doc
    // claims and only a reading can keep.
    "promoted_findings_are_reconciled",
    "foreign_keys_hold",
    "checkout_matches_db",
    "checkout_roles_are_unambiguous",
    "nix_path_references_are_tracked",
    "exec_targets_are_executable",
    "wal_within_size_budget",
    "offsite_backup_is_recent",
    "local_backups_within_budget",
    "crsqlite_extension_loads",
    "no_new_unmaintained_columns",
    "deployed_build_matches_db",
    "profile_matches_system_closure",
    "long_lived_processes_match_installed_build",
    "checkout_files_are_mode_locked",
    "ingested_authorities_not_emptied",
    "commit_hash_is_canonical",
    "cli_help_is_populated",
    "help_groups_cover_all_commands",
    "generated_file_matches_generator",
    "blob_refcount_is_accurate",
    "blob_orphans_within_budget",
    "views_are_runnable",
    "no_long_uncommitted_content",
    "baseline_rows_still_describe_reality",
    "file_states_have_recoverable_content",
    "active_files_have_current_content",
    "authority_claims_are_stable",
    "machines_with_generations_are_registered",
    "generation_log_covers_profile_links",
    "no_undefined_names",
    // ── transition invariants ──────────────────────────────────────
    "health_verdict_describes_current_address",
    "read_handoffs_are_acked",
    "active_sessions_have_live_processes",
    // ── revision-scope invariants ──────────────────────────────────
    "branch_heads_are_published",
    "session_bases_are_not_self_owned",
    "commit_project_matches_branch_project",
    "test_claims_rest_on_verified_runs",
];

/// Python's `live`, which is `set(EntityCommands().CHECK_NAMES)`.
///
/// A set rather than the slice, and that is load-bearing in one place
/// rather than tidy everywhere: the pane prints `len(live)`, so a
/// duplicate in [`CHECK_NAMES`] would inflate the count on this side
/// and not on Python's. Collecting through a set reproduces the `set()`
/// upstream writes, so the two counts agree even if the list ever
/// repeats a name.
///
/// `BTreeSet` and not `HashSet` because one caller needs the iteration
/// order: `summary`'s *never run* line is `sorted(live - recorded)`,
/// and a `BTreeSet` difference is already in that order.
pub fn live_check_names() -> BTreeSet<&'static str> {
    CHECK_NAMES.iter().copied().collect()
}

/// What stands between this port and running a given `doctor entities`
/// check.
///
/// The five buckets are the A–E the module doc above has tabulated
/// since 2026-11-05. They were prose until 2026-12-23, which is the
/// whole reason this type exists: a table of five counts with no names
/// under them cannot be checked against anything, and over seven weeks
/// it drifted from a 44-name roster to a 56-name one without a single
/// guard noticing. A number recounted later can only be checked against
/// the thing it counted, so the thing it counted is now the artefact
/// and the counts are derived from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Substrate {
    /// **A** — every table the check's own query names is in the
    /// mirrored subset, so this port could run it today.
    Mirrored,
    /// **B** — the query names a table outside the subset. The comment
    /// beside each row says which; that is the whole blocker, and it
    /// moves when the subset grows.
    UnmirroredTable,
    /// **C** — the check's *subject* is SQLite's own engine or
    /// catalogue: `pragma_foreign_key_check`, `pragma_function_list`,
    /// an enumeration of `sqlite_master`, the `-wal` sidecar's size. A
    /// mirrored Postgres has none of those, so there is nothing for the
    /// cross-backend digest to compare and nothing for the sweep to
    /// byte-diff.
    SqliteEngine,
    /// **D** — reads a filesystem: file content, a `st_mode`, a
    /// directory's existence, or the process table.
    Filesystem,
    /// **E** — reads the Python CLI's own `argparse` tree. There is no
    /// Rust statement of the invariant, so this is unportable in
    /// principle rather than not yet.
    PythonParser,
}

impl Substrate {
    /// The letter the module doc's table uses for this bucket.
    pub fn letter(self) -> char {
        match self {
            Substrate::Mirrored => 'A',
            Substrate::UnmirroredTable => 'B',
            Substrate::SqliteEngine => 'C',
            Substrate::Filesystem => 'D',
            Substrate::PythonParser => 'E',
        }
    }
}

/// Every name in [`CHECK_NAMES`], bucketed by what blocks porting it.
///
/// # The precedence, which has to be written down
///
/// Three of these checks match more than one bucket —
/// `no_new_unmaintained_columns` and
/// `baseline_rows_still_describe_reality` each enumerate
/// `sqlite_master` *and* read `unmaintained_columns_baseline`, and
/// `generation_log_covers_profile_links` reads the profile symlink farm
/// *and* `nix_generations` — so a classification is not well defined
/// without an order. Hardest blocker first:
///
/// `E` > `C` > `D` > `B` > `A`
///
/// which is "how far is this from something this port could verify":
/// E is unportable in principle, C is blocked by the verification
/// backend and not merely by a harness, D is blocked by the tree
/// fixture, B is blocked only by the subset's size, and A is blocked by
/// nothing. The old prose table never stated an order, which is why two
/// of its sentences contradicted each other — see the module doc.
///
/// **This paragraph said "nine" before the count was run**, and named
/// `checkout_matches_db` and `wal_within_size_budget` as examples: the
/// first matches only D and the second only C, because reading mirrored
/// tables is the *absence* of a blocker rather than a second one. Three
/// is the measured figure, and a bucket is only contested when two of
/// B/C/D/E apply.
///
/// # Bucketed off the query, never off the name
///
/// The 2026-11-05 re-derivation's correction, kept: every row below was
/// read out of the check's own body, not inferred from what it is
/// called. Two consequences that a reading by name gets wrong:
///
/// * **`sqlite_master` is not always bucket C.**
///   `test_claims_rest_on_verified_runs` and
///   `ingested_authorities_not_emptied` query it only as
///   `WHERE type='table' AND name = '<one table>'` — a table-existence
///   guard, which `information_schema` answers on Postgres. Their real
///   blocker is the unmirrored tables they guard *for*, so they are B.
///   The rows in C enumerate the catalogue or ask the engine about
///   itself, which is a different question with no Postgres spelling.
/// * **A host read can be one call deep.** A few checks import a
///   service or a repository inside the body. Every one was checked by
///   hand and every one also touches a path directly, so no row here
///   rests on a call this port did not open — but the AST sweep that produced the
///   first draft of this table could not have told the difference, and
///   `every_generation_with_commit_has_relation` is the case that
///   proves it matters: upstream calls it `reads-host` and its body is
///   pure SQL.
///
/// # No counts here, deliberately
///
/// [`CHECK_NAMES`]'s rule, for [`CHECK_NAMES`]'s reason. The module
/// doc's table above states none either, and that is the change step 84
/// made to it: the five per-bucket figures live in the README, where
/// `gate_counts::the_readme_states_the_substrate_counts_the_table_holds`
/// derives them from this slice. The prose is checked against the data
/// rather than against a second copy of itself, and there is exactly
/// one copy of each figure in the tree.
/// One row per line, which `fn_call_width` would otherwise break for
/// the dozen longest names — `classify_parity.rs`'s convention for
/// tabular data, and the table is the artefact here.
#[rustfmt::skip]
pub const CHECK_SUBSTRATES: &[(&str, Substrate)] = &[
    ("edit_intent_applied_to_valid_commit", Substrate::Mirrored),
    ("every_edit_intent_has_entity", Substrate::Mirrored),
    ("every_commit_has_entity", Substrate::Mirrored),
    ("relations_reference_valid_entities", Substrate::Mirrored),
    ("report_impls_reference_valid_reports", Substrate::UnmirroredTable),  // report_implementations, reports
    ("report_impls_reference_valid_commits", Substrate::UnmirroredTable),  // report_implementations
    ("every_tool_call_has_entity", Substrate::UnmirroredTable),  // tool_calls
    ("every_generation_with_commit_has_relation", Substrate::UnmirroredTable),  // nix_generations
    ("every_deployment_has_entity", Substrate::UnmirroredTable),  // deployment_history
    ("fleet_machines_reconciled_within_7_days", Substrate::Mirrored),
    ("entity_counts_match_source_tables", Substrate::UnmirroredTable),  // agent_sessions, ast_builds, deployment_history, tool_calls
    ("every_entity_has_sync_scope", Substrate::Mirrored),
    ("machine_local_kinds_never_fleet_scope", Substrate::Mirrored),
    ("no_import_cycles", Substrate::Mirrored),
    ("hygiene_no_untracked_dead_growth", Substrate::UnmirroredTable),  // hygiene_snapshots
    ("no_expired_active_sessions", Substrate::Mirrored),
    ("deploy_stages_have_no_stale_runs", Substrate::UnmirroredTable),  // deploy_stage_runs
    ("working_state_references_valid_files", Substrate::Mirrored),
    ("promoted_findings_are_reconciled", Substrate::UnmirroredTable),  // agent_finding_promotions, agent_session_sections
    ("foreign_keys_hold", Substrate::SqliteEngine),
    ("checkout_matches_db", Substrate::Filesystem),
    ("checkout_roles_are_unambiguous", Substrate::Filesystem),
    ("nix_path_references_are_tracked", Substrate::Mirrored),
    ("exec_targets_are_executable", Substrate::Filesystem),
    ("wal_within_size_budget", Substrate::SqliteEngine),
    ("offsite_backup_is_recent", Substrate::UnmirroredTable),  // backup_history
    ("local_backups_within_budget", Substrate::Filesystem),
    ("crsqlite_extension_loads", Substrate::SqliteEngine),
    ("no_new_unmaintained_columns", Substrate::SqliteEngine),
    ("deployed_build_matches_db", Substrate::Filesystem),
    ("profile_matches_system_closure", Substrate::Filesystem),
    ("long_lived_processes_match_installed_build", Substrate::Filesystem),
    ("checkout_files_are_mode_locked", Substrate::Filesystem),
    ("ingested_authorities_not_emptied", Substrate::UnmirroredTable),  // entity_deletions
    ("commit_hash_is_canonical", Substrate::Mirrored),
    ("cli_help_is_populated", Substrate::PythonParser),
    ("help_groups_cover_all_commands", Substrate::PythonParser),
    ("generated_file_matches_generator", Substrate::Filesystem),
    ("blob_refcount_is_accurate", Substrate::Mirrored),
    ("blob_orphans_within_budget", Substrate::SqliteEngine),
    ("views_are_runnable", Substrate::SqliteEngine),
    ("no_long_uncommitted_content", Substrate::Mirrored),
    ("baseline_rows_still_describe_reality", Substrate::SqliteEngine),
    ("file_states_have_recoverable_content", Substrate::Mirrored),
    ("active_files_have_current_content", Substrate::Mirrored),
    ("authority_claims_are_stable", Substrate::UnmirroredTable),  // acknowledged_authority_flips
    ("machines_with_generations_are_registered", Substrate::UnmirroredTable),  // nix_generations
    ("generation_log_covers_profile_links", Substrate::Filesystem),
    ("no_undefined_names", Substrate::Mirrored),
    ("health_verdict_describes_current_address", Substrate::Mirrored),
    ("read_handoffs_are_acked", Substrate::Mirrored),
    ("active_sessions_have_live_processes", Substrate::Filesystem),
    ("branch_heads_are_published", Substrate::Mirrored),
    ("session_bases_are_not_self_owned", Substrate::Mirrored),
    ("commit_project_matches_branch_project", Substrate::Mirrored),
    ("test_claims_rest_on_verified_runs", Substrate::UnmirroredTable),  // claim_evidence, claims, test_run_identity, test_runs
];

/// How many checks sit in one bucket, derived rather than stated.
///
/// Exists so that the module doc's table and the README's copy of it
/// can be gate-checked against [`CHECK_SUBSTRATES`] without either
/// guard holding a numeral of its own.
pub fn substrate_count(substrate: Substrate) -> usize {
    CHECK_SUBSTRATES
        .iter()
        .filter(|(_, s)| *s == substrate)
        .count()
}

/// Which root a [`Substrate::Filesystem`] check opens, and therefore
/// which harness would unblock it.
///
/// # Why D needs a second column
///
/// [`CHECK_SUBSTRATES`] answers *what substrate does this check read*.
/// It does not answer *which filesystem*, and the module doc's claim
/// about step 26's tree-pinning harness is a claim about the second
/// question. That claim was prose with no reader — the exact shape step
/// 84 existed to remove from the A–E table — and by the end of
/// 2026-12-23 it had drifted the same way, differently in each of its
/// two copies: the module doc above listed four roots with one check
/// each, covering 8 of D's 11 members and omitting `/proc`, which two
/// read; the README's copy said "Only 3" above a list of four names and
/// closed by saying the harness unblocks four.
///
/// # Unblocked-by, not path-prefix
///
/// The variants partition by what would let this port evaluate the
/// check, which is not the same as asking whether the path sits under a
/// checkout. `exec_targets_are_executable` is the case that forces the
/// distinction: two of its three roots are TempleDB checkout roots, so
/// it really does `stat` files inside a checkout, but the paths come
/// from `systemctl show` and a pinned tree pins nothing about what a
/// unit's `ExecStart` names. It is [`FsRoot::Elsewhere`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FsRoot {
    /// The checkout tree's own membership is the input: file content or
    /// an `st_mode`, read for the files the tree holds. These are what
    /// step 26's tree-pinning harness unblocks, and all it unblocks.
    CheckoutTree,
    /// A checkout path, read only for a directory's *existence* — no
    /// content, no mode, nothing a fixture has to pin.
    CheckoutDirOnly,
    /// A root that is not a checkout, or one a tree fixture cannot
    /// reach: a nix profile, a backup directory, `/proc`, a path named
    /// by systemd. The harness that would unblock these is not step
    /// 26's.
    Elsewhere,
}

/// What each `D` check opens, in [`CHECK_SUBSTRATES`]'s order.
///
/// Read off the bodies on 2026-12-23 beside the buckets themselves and
/// re-read on 2026-12-24 when this constant replaced the prose. The
/// third column is the root as the check names it and is documentation;
/// the second is the only part a guard compares.
///
/// No counts here, for [`CHECK_SUBSTRATES`]'s reason. The module doc
/// above names no total either, and the one numeral the README states
/// is derived by `gate_counts::the_readme_states_what_the_tree_harness_unblocks`.
/// One row per line for [`CHECK_SUBSTRATES`]'s reason.
#[rustfmt::skip]
pub const FILESYSTEM_ROOTS: &[(&str, FsRoot, &str)] = &[
    ("checkout_matches_db", FsRoot::CheckoutTree, "every member file's content, under `checkouts.checkout_path`"),
    ("checkout_roles_are_unambiguous", FsRoot::CheckoutDirOnly, "`Path(checkout_path).is_dir()`, which decides which rows are compared"),
    ("exec_targets_are_executable", FsRoot::Elsewhere, "`st_mode` of the `ExecStart` paths `systemctl show` names under three TempleDB roots"),
    ("local_backups_within_budget", FsRoot::Elsewhere, "`~/.local/share/templedb/backups`, for `st_size`"),
    ("deployed_build_matches_db", FsRoot::Elsewhere, "`~/.nix-profile` resolved into the store"),
    ("profile_matches_system_closure", FsRoot::Elsewhere, "`/nix/var/nix/profiles/system` against `~/.nix-profile`"),
    ("long_lived_processes_match_installed_build", FsRoot::Elsewhere, "`/proc/<pid>/exe` against `~/.nix-profile`"),
    ("checkout_files_are_mode_locked", FsRoot::CheckoutTree, "every member file's `st_mode`, under `checkouts.checkout_path`"),
    ("generated_file_matches_generator", FsRoot::CheckoutTree, "the `system_config` checkout's `configuration.nix` and `home.nix`"),
    ("generation_log_covers_profile_links", FsRoot::Elsewhere, "the `/nix/var/nix/profiles` symlink farm"),
    ("active_sessions_have_live_processes", FsRoot::Elsewhere, "`/proc/<pid>` and `os.kill(pid, 0)`"),
];

/// How many `D` checks open one kind of root, derived rather than
/// stated.
///
/// [`substrate_count`]'s role one level finer, and for the same reason:
/// so the README can state the figure once and a guard can recompute it
/// rather than hold a second copy.
pub fn fs_root_count(root: FsRoot) -> usize {
    FILESYSTEM_ROOTS
        .iter()
        .filter(|(_, r, _)| *r == root)
        .count()
}

/// One row of invariant-check history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    pub id: i64,
    pub check_name: String,
    pub ran_at: String,
    /// `'ok'`, `'violated'` or `'error'` in practice. Not an enum: the
    /// column has no CHECK on either side, the renderer has a `?`
    /// fallback for anything else, and inventing a variant for a value
    /// the live database does not hold would be the port deciding what
    /// a status is.
    pub status: String,
    pub issue_count: i64,
}

/// What a caller may vary.
#[derive(Debug, Clone, Copy, Default)]
pub struct HistoryFilter<'a> {
    /// One invariant by exact name. Python's `--check`.
    pub check: Option<&'a str>,
    /// Only rows whose status is not `'ok'`.
    pub violated_only: bool,
}

/// Recent invariant-check results, newest first.
///
/// # `id DESC` is a tie-break and it is load-bearing
///
/// Reproduced from Python, including the comment's reasoning, because
/// an implementation that dropped it would pass every small fixture and
/// be wrong on the live data. `ran_at` has second granularity and a
/// `doctor entities` pass inserts one row per check in well under a
/// second, so a full run leaves ~44 rows sharing a timestamp. `ORDER BY
/// ran_at DESC LIMIT 20` then returns an arbitrary 20 of those ties —
/// neither engine promises an order among equal keys — so the newest run
/// is reported as a random subset of itself, and which subset moves with
/// physical row layout.
///
/// That is the wrong answer to the one question the command exists to
/// answer, and over there it made a test pass or fail depending on what
/// had run before it. `id` is monotonic per insert, so within a tied
/// second it recovers the order the checks actually ran in.
///
/// This is also the one ordering in the port that is right on both
/// backends for the same reason rather than by coincidence: the tie-break
/// makes the key total, so there are no equal keys left for SQLite and
/// Postgres to break differently.
pub fn check_history(
    store: &dyn Store,
    filter: &HistoryFilter<'_>,
    limit: i64,
) -> Result<Vec<CheckRun>> {
    // Built the way Python builds it — a clause list joined with AND —
    // rather than as one query with `(?1 IS NULL OR check_name = ?1)`.
    // The second form reads better and plans worse: a nullable
    // predicate on `check_name` cannot use `invariant_checks_name_time`,
    // which is the index the mirror carries for exactly this lookup.
    let mut clauses: Vec<String> = Vec::new();
    let mut params: Vec<Value> = Vec::new();
    if let Some(name) = filter.check {
        params.push(Value::from(name));
        clauses.push(format!("check_name = ?{}", params.len()));
    }
    if filter.violated_only {
        clauses.push("status != 'ok'".to_string());
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    // SQLite reads a negative LIMIT as none; Postgres refuses it.
    let limit = if limit < 0 { i64::MAX } else { limit };
    params.push(Value::from(limit));
    let sql = format!(
        "SELECT id, check_name, ran_at, status, issue_count
           FROM invariant_checks
           {where_sql}
          ORDER BY ran_at DESC, id DESC
          LIMIT ?{}",
        params.len()
    );

    let rows = store
        .query(&sql, &params)
        .context("reading invariant check history")?;
    rows.iter()
        .map(|r| {
            Ok(CheckRun {
                id: r.get_i64(0)?,
                check_name: r.get_string(1)?,
                ran_at: r.get_string(2)?,
                status: r.get_string(3)?,
                issue_count: r.get_i64(4)?,
            })
        })
        .collect()
}

/// The marker character for a status — Python's
/// `{'ok': '✓', 'violated': '✗', 'error': '!'}.get(status, '?')`.
pub fn marker(status: &str) -> char {
    match status {
        "ok" => '✓',
        "violated" => '✗',
        "error" => '!',
        _ => '?',
    }
}

/// The right-hand summary column.
///
/// Note what `'error'` does *not* print: Python has the row's
/// `sample_issues_json`, which holds the exception text for an errored
/// check, and prints the bare word `error` anyway. So the one column
/// that would explain a failure is in the table, selected by the query,
/// and discarded — which is why the mirror does not carry it.
pub fn summary(status: &str, issue_count: i64) -> String {
    match status {
        "ok" => "OK".to_string(),
        "violated" => format!("{issue_count} issue(s)"),
        _ => "error".to_string(),
    }
}

/// One rendered line, which is Python's
/// `f"  {m} #{r['id']:<5} {r['ran_at']}  {r['check_name']:<40} {summary}"`.
///
/// Both widths are minimums and neither truncates, so a check name past
/// 40 characters pushes the column rather than being cut —
/// `machines_with_generations_are_registered` is exactly 40 and
/// `every_generation_with_commit_has_relation` is 41, so the live data
/// reaches the overflow on every full run.
///
/// Padding by *character* and not by byte, which costs nothing today and
/// is the bug `summary`'s `subject_ref[:40]` slice already had to have
/// pointed out once: `{:<40}` in Rust counts chars, as Python's does,
/// and a byte-based pad would differ the first time a check name is not
/// ASCII.
pub fn render(run: &CheckRun) -> String {
    format!(
        "  {} #{:<5} {}  {:<40} {}",
        marker(&run.status),
        run.id,
        run.ran_at,
        run.check_name,
        summary(&run.status, run.issue_count)
    )
}

/// What Python prints when the table is empty.
pub const NO_HISTORY: &str =
    "(no invariant check history yet — run `templedb doctor entities` first)";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdb;

    fn run(id: i64, name: &str, ran_at: &str, status: &str, issues: i64) -> CheckRun {
        CheckRun {
            id,
            check_name: name.to_string(),
            ran_at: ran_at.to_string(),
            status: status.to_string(),
            issue_count: issues,
        }
    }

    /// [`CHECK_SUBSTRATES`] classifies the whole roster and nothing
    /// else, in the roster's own order.
    ///
    /// The one guard that makes the A–E table un-decayable, and the
    /// reason it is worth having is the direction a set comparison
    /// would miss. `roster_parity.rs` already pins [`CHECK_NAMES`]
    /// against upstream's list, so when upstream adds a check that
    /// oracle goes red and the name gets copied in — and *nothing*
    /// would then require it to be bucketed. A name present in
    /// [`CHECK_NAMES`] and absent from [`CHECK_SUBSTRATES`] is exactly
    /// the state the old prose table was in for seven weeks, twelve
    /// names deep, with every stage of the gate green.
    ///
    /// Compared as two newline-joined texts and in order, not as two
    /// sets: order is what makes a missing row point at its neighbours,
    /// and this slice claims to be in upstream's source order for the
    /// same documentary reason [`CHECK_NAMES`] does.
    ///
    /// Hermetic — no database, no interpreter, no installed `templedb`.
    /// It is a statement about two constants in this file.
    #[test]
    fn the_substrate_table_covers_exactly_the_roster_in_order() {
        let roster = CHECK_NAMES.join("\n");
        let bucketed = CHECK_SUBSTRATES
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            roster, bucketed,
            "`CHECK_SUBSTRATES` is not `CHECK_NAMES`.\n\
             \n\
             The expected cause is a roster move that was copied into `CHECK_NAMES` and \
             not bucketed: `roster_parity.rs` fires when upstream adds a check, and \
             copying the name in satisfies that oracle while leaving the new check \
             unclassified. Read the check's body — off its query, never off its name — \
             and add a row in the same position, with the precedence rule on \
             `CHECK_SUBSTRATES` deciding between buckets.\n\
             \n\
             `<` is the roster and `>` is the classification."
        );
    }

    /// [`FILESYSTEM_ROOTS`] is bucket `D`, in bucket `D`'s order.
    ///
    /// The same guard as
    /// [`the_substrate_table_covers_exactly_the_roster_in_order`] one
    /// level finer, and it exists because that guard cannot see this
    /// drift. A check that arrives in `D` satisfies `roster-oracle` by
    /// being in [`CHECK_NAMES`] and satisfies the substrate guard by
    /// being in [`CHECK_SUBSTRATES`], and *nothing* would then require
    /// anyone to say which filesystem it reads — which is the state the
    /// module doc's prose was in on 2026-12-23, three members short and
    /// naming a fourth check it had already said was not one.
    ///
    /// Ordered text rather than two sets, for the parent guard's reason:
    /// a missing row should point at its neighbours, and a row moved to
    /// the end without being deleted is a set comparison's blind spot —
    /// step 83 measured that sabotage green.
    ///
    /// Hermetic. Two constants in this file and no numeral between
    /// them.
    #[test]
    fn the_filesystem_roots_are_bucket_d_in_order() {
        let bucketed = CHECK_SUBSTRATES
            .iter()
            .filter(|(_, s)| *s == Substrate::Filesystem)
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join("\n");
        let rooted = FILESYSTEM_ROOTS
            .iter()
            .map(|(name, _, _)| *name)
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            bucketed, rooted,
            "`FILESYSTEM_ROOTS` is not bucket `D`.\n\
             \n\
             The expected cause is a check newly bucketed `Filesystem` in `CHECK_SUBSTRATES` \
             and given no root: every stage that reads the roster or the buckets stays green \
             when that happens, which is why this guard is separate from the one above. Read \
             the body for the path it opens and add a row in the same position.\n\
             \n\
             Choose the variant by what would *unblock* the check, not by whether the path \
             sits under a checkout — see `FsRoot`, where \
             `exec_targets_are_executable` is the case that distinguishes them.\n\
             \n\
             `<` is the bucket and `>` is the root table."
        );
        for (name, _, root) in FILESYSTEM_ROOTS {
            assert!(
                !root.trim().is_empty(),
                "{name} has a root variant and no description of what it opens. The third \
                 column is the evidence the second one was read off a body rather than \
                 guessed from the name."
            );
        }
    }

    /// Every bucket the [`Substrate`] enum spells has a member, and
    /// every member's letter round-trips.
    ///
    /// A bucket that empties is not an error, but it is a change to the
    /// argument the module doc makes — `E` emptying would mean
    /// `doctor entities` had become portable in principle — so it
    /// should not happen silently. The letters are checked here because
    /// `gate_counts` reads them out of the README's table and a typo
    /// there would make that guard compare the wrong row.
    #[test]
    fn every_substrate_has_a_member_and_a_distinct_letter() {
        let all = [
            Substrate::Mirrored,
            Substrate::UnmirroredTable,
            Substrate::SqliteEngine,
            Substrate::Filesystem,
            Substrate::PythonParser,
        ];
        for s in all {
            assert!(
                substrate_count(s) > 0,
                "bucket {} ({s:?}) has no members. That is a change to the module doc's \
                 argument rather than a bug — say what moved before deleting the variant.",
                s.letter()
            );
        }
        let letters: BTreeSet<char> = all.iter().map(|s| s.letter()).collect();
        assert_eq!(
            letters.len(),
            all.len(),
            "two buckets share a letter, so the README table's rows cannot be told apart"
        );
        assert_eq!(
            all.iter().map(|s| substrate_count(*s)).sum::<usize>(),
            CHECK_NAMES.len(),
            "the buckets do not partition the roster: some check is counted twice or not \
             at all. No numeral is stated on either side of this comparison."
        );
    }

    /// The three markers Python defines, and the fallback for anything
    /// else. The column has no CHECK on either side, so the fallback is
    /// reachable rather than defensive.
    #[test]
    fn markers_are_pythons_three_plus_a_fallback() {
        assert_eq!(marker("ok"), '✓');
        assert_eq!(marker("violated"), '✗');
        assert_eq!(marker("error"), '!');
        assert_eq!(marker("running"), '?');
        assert_eq!(marker(""), '?');
    }

    /// `OK` for ok, a count for violated, and the bare word `error`
    /// otherwise — including for a status Python has no marker for,
    /// because its `if/elif/else` has no third test.
    #[test]
    fn the_summary_column_is_pythons_three_way_expression() {
        assert_eq!(summary("ok", 0), "OK");
        // An `ok` row with a non-zero count still says OK: Python
        // branches on the status, not on the number.
        assert_eq!(summary("ok", 7), "OK");
        assert_eq!(summary("violated", 1), "1 issue(s)");
        // No plural agreement, which is Python's — `issue(s)` always.
        assert_eq!(summary("violated", 2), "2 issue(s)");
        assert_eq!(summary("violated", 0), "0 issue(s)");
        assert_eq!(summary("error", 0), "error");
        assert_eq!(summary("something-new", 3), "error");
    }

    /// The exact line, against a hand-built row. Two leading spaces,
    /// the id left-padded to five *after* the `#`, two spaces after the
    /// timestamp, and the name left-padded to forty.
    #[test]
    fn a_line_matches_pythons_format_string() {
        let r = run(7061, "no_undefined_names", "2026-10-28 21:49:31", "ok", 0);
        assert_eq!(
            render(&r),
            "  ✓ #7061  2026-10-28 21:49:31  no_undefined_names                       OK"
        );
    }

    /// A violated row, and a name at exactly the column width — the
    /// boundary where a `<` pad adds nothing and a `truncate` would
    /// remove something.
    #[test]
    fn a_name_of_exactly_forty_characters_is_neither_padded_nor_cut() {
        let name = "machines_with_generations_are_registered";
        assert_eq!(name.len(), 40);
        let r = run(12, name, "2026-10-28 21:49:30", "violated", 3);
        assert_eq!(
            render(&r),
            format!("  ✗ #12    2026-10-28 21:49:30  {name} 3 issue(s)")
        );
    }

    /// Past the width the column grows, because Python's `{:<40}` is a
    /// minimum. The live data reaches this on every full run.
    #[test]
    fn a_longer_name_pushes_the_column_rather_than_truncating() {
        let name = "every_generation_with_commit_has_relation";
        assert_eq!(name.len(), 41);
        let line = render(&run(1, name, "2026-10-28 00:00:00", "ok", 0));
        assert!(line.contains(name), "{line}");
        assert!(line.ends_with(" OK"), "{line}");
    }

    /// A six-digit id overflows its own column the same way. `#{:<5}`
    /// stops padding rather than cutting, so the row stays readable and
    /// the columns after it shift — which is what Python does and what
    /// the table will do as soon as the id passes 99,999. It is at
    /// 7,061 today.
    #[test]
    fn an_id_past_the_column_width_shifts_the_row() {
        let line = render(&run(1_234_567, "c", "t", "ok", 0));
        assert!(line.starts_with("  ✓ #1234567 t  c"), "{line}");
    }

    /// Newest first, with `id DESC` deciding the ties — the property
    /// the whole command rests on.
    ///
    /// The fixture was built for `summary` and happens to be the right
    /// shape for this: three of its five rows share
    /// `2026-10-17 12:00:00`, because one `doctor entities` stamps
    /// every check in the same second, and their ids are 5, 3 and 2 —
    /// not contiguous, so an implementation that returned them in
    /// insertion order rather than by the tie-break would still look
    /// plausible and be wrong.
    #[test]
    fn ties_on_the_timestamp_are_broken_by_id_descending() {
        let c = testdb::fixture();
        let rows = check_history(&c, &HistoryFilter::default(), 100).unwrap();
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![5, 3, 2, 1, 4]);
        // And the timestamps really are descending, which is the half
        // the tie-break does not cover.
        let times: Vec<&str> = rows.iter().map(|r| r.ran_at.as_str()).collect();
        let mut sorted = times.clone();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(times, sorted);
    }

    /// `--limit` cuts from the newest end, which is the only cut that
    /// answers "what happened most recently" — and it cuts *inside*
    /// the tied second, which is the case the tie-break exists for.
    #[test]
    fn the_limit_takes_the_newest_rows() {
        let c = testdb::fixture();
        let rows = check_history(&c, &HistoryFilter::default(), 2).unwrap();
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![5, 3]);
    }

    /// `--check` is an exact name match, not a prefix and not a LIKE.
    #[test]
    fn the_check_filter_matches_one_name_exactly() {
        let c = testdb::fixture();
        let f = HistoryFilter {
            check: Some("no_orphans"),
            violated_only: false,
        };
        let rows = check_history(&c, &f, 100).unwrap();
        // Both of that name's runs, newest first.
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![2, 1]);
        // A prefix of a real name selects nothing, which is what
        // `= ?` means and what a LIKE would get wrong. The fixture
        // carries a `mod_a` / `modxa` pair for this question one table
        // over; here the point is that the predicate is not a pattern
        // at all.
        for near_miss in ["no_orph", "no_orphans ", "NO_ORPHANS", "%orphans"] {
            let f = HistoryFilter {
                check: Some(near_miss),
                violated_only: false,
            };
            assert!(
                check_history(&c, &f, 100).unwrap().is_empty(),
                "{near_miss:?} should select nothing"
            );
        }
    }

    /// `--violated-only` is `status != 'ok'`, so it keeps errors as
    /// well as violations. A filter that kept only `'violated'` would
    /// hide exactly the rows a drift hunt is looking for.
    #[test]
    fn violated_only_keeps_errors_too() {
        let c = testdb::fixture();
        let f = HistoryFilter {
            check: None,
            violated_only: true,
        };
        let rows = check_history(&c, &f, 100).unwrap();
        // ids 5 (error), 3 (violated), 1 (violated) — the two `ok`
        // rows are gone and the error is not.
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![5, 3, 1]);
        let statuses: Vec<&str> = rows.iter().map(|r| r.status.as_str()).collect();
        assert!(statuses.contains(&"violated"), "{statuses:?}");
        assert!(statuses.contains(&"error"), "{statuses:?}");
    }

    /// Both filters at once are ANDed, which is the combination the
    /// clause-list build could get wrong by emitting `WHERE` twice or
    /// by numbering the placeholder against the wrong position.
    ///
    /// `no_orphans` is the right name to ask it with: it has one `ok`
    /// run and one `violated` one, so a build that dropped either
    /// clause returns two rows instead of one.
    #[test]
    fn the_two_filters_combine_with_and() {
        let c = testdb::fixture();
        let f = HistoryFilter {
            check: Some("no_orphans"),
            violated_only: true,
        };
        let rows = check_history(&c, &f, 100).unwrap();
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1]);
        assert_eq!(rows[0].status, "violated");
    }

    /// A filter selecting nothing returns no rows rather than
    /// everything — the failure a mis-built `WHERE` produces, and the
    /// one a non-empty fixture hides when the assertion is only
    /// `is_empty() == false`.
    #[test]
    fn an_unknown_check_name_selects_nothing() {
        let c = testdb::fixture();
        let f = HistoryFilter {
            check: Some("no_such_invariant"),
            violated_only: false,
        };
        assert!(check_history(&c, &f, 100).unwrap().is_empty());
    }
}
