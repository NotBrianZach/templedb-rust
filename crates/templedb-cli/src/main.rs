//! `templedb-rs` — the Rust port's CLI.
//!
//! Named `templedb-rs`, not `templedb`, on purpose: the Python binary is
//! on PATH as `templedb` and is the one every script, systemd unit and
//! agent wrapper invokes. A port that shadows it while incomplete would
//! break callers silently, which is the opposite of what a port is for.
//! Installed under that name it is the front door instead: `front.rs`
//! answers a short list and hands the rest to Python.
//!
//! Subcommands mirror the Python verb/noun shape (`project list`,
//! `file cat`) so muscle memory and documentation transfer. Output
//! formats mirror it too, down to the box-drawing arrows in
//! `entity trace`, so the two can be diffed rather than eyeballed.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use std::collections::BTreeSet;
use std::io::Write;
use templedb_db::{Direction, ProjectLookup, SnapshotBody};

mod drift_view;
mod front;
mod summary_view;
mod table;
mod where_view;

#[derive(Parser)]
#[command(
    name = "templedb-rs",
    version,
    about = "TempleDB, ported to Rust — read-only subset",
    long_about = "A port in progress. Reads the same \
~/.local/share/templedb/templedb.sqlite the Python implementation owns; \
writes are deliberately not implemented yet."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Project management (read-only subset)
    Project {
        #[command(subcommand)]
        command: ProjectCmd,
    },
    /// File management (read-only subset)
    File {
        #[command(subcommand)]
        command: FileCmd,
    },
    /// Entity graph queries
    Entity {
        #[command(subcommand)]
        command: EntityCmd,
    },
    /// Search file contents and metadata
    Search {
        #[command(subcommand)]
        command: SearchCmd,
    },
    /// Read-only observations of source state (snapshots)
    Source {
        #[command(subcommand)]
        command: SourceCmd,
    },
    /// Version control history (read-only subset)
    Vcs {
        #[command(subcommand)]
        command: VcsCmd,
    },
    /// Invariant-check results. **`history` only — see below.**
    ///
    /// Python's `doctor` has two subcommands and this carries one.
    /// `doctor entities` is not ported **yet**: its checks are
    /// classified by what each one reads in
    /// [`templedb_db::CHECK_SUBSTRATES`], one row per name, and its exit
    /// status is computed over the whole set, so a partial run cannot
    /// reproduce even that.
    ///
    /// **This comment restated the whole A–E table until 2026-12-23 and
    /// every number in it was stale**, which is the thing step 84 was
    /// about: it was a fourth copy of a five-row table, present tense,
    /// in the one file here that is neither the table's home nor its
    /// guard. Step 83 counted the roster size as stale on 22 lines
    /// across 7 files and this file was not among them, because it
    /// states the *classification* and not the roster's length. So the
    /// figures are gone rather than corrected — read them off
    /// `substrate_count`, or out of the README table that
    /// `gate_counts.rs` checks against it.
    ///
    /// "Yet" since 2026-10-31, with one exception found on 2026-11-05:
    /// `cli_help_is_populated` has the *Python implementation* as its
    /// subject, so there is no Rust statement of it and the whole-set
    /// exit status is unreachable however many of the rest are ported.
    /// `help_groups_cover_all_commands` has since joined it. That is a
    /// reason to decide what `doctor entities` means here, not a
    /// refusal to port it.
    ///
    /// The filesystem checks are not one obstacle: only three of them
    /// read a checkout tree, so step 26's tree-pinning harness unblocks
    /// three, while the engine checks are blocked on the verification
    /// backend instead — a different and harder thing. See
    /// `templedb-db/src/doctor.rs` for the table and the README's
    /// *Deferred, not refused*.
    ///
    /// Clap refuses a bare `doctor` and prints the subcommands, which
    /// is Python's `required=True` behaviour.
    Doctor {
        #[command(subcommand)]
        command: DoctorCmd,
    },
    /// Proposed source edits. **All five of Python's, as of
    /// 2026-11-18.**
    ///
    /// `list` and `show` are reads and landed first on purpose, which
    /// is what makes the three writes verifiable: a write here is
    /// checked by reading its row back through the two commands the
    /// byte-diff sweep already compares against Python.
    ///
    /// The reads were taken before `cancel`, which is what the README
    /// had queued, because they are what `cancelled_at` and
    /// `applied_commit_id` were actually waiting for: `intent show`
    /// prints both, so a read is what moved the mirror's boundary, not
    /// a write. See `templedb-db/src/intent.rs`.
    ///
    /// `apply` carries the family's one behavioural divergence: a base
    /// the file has moved past is refused rather than merged onto, and
    /// the reason is measured rather than scoped — see *The rebase
    /// this port refuses to do*.
    Intent {
        #[command(subcommand)]
        command: IntentCmd,
    },
    /// Copy the read subset from SQLite into a Postgres database.
    ///
    /// The one write path in this binary, and it writes only to the
    /// destination: SQLite is read through the same read-only handle
    /// every other command uses, so the Python implementation's
    /// exclusive authority over the live file is untouched. The mirror
    /// is a read replica and a parity target, and is exactly as stale
    /// as the last run of this command.
    Mirror {
        /// Postgres connection string for the destination.
        #[arg(long = "to", value_name = "URL")]
        to: String,
        /// Run the read-subset DDL before copying.
        ///
        /// Off by default because it is the destructive half: on an
        /// existing mirror the `CREATE TABLE`s fail and nothing is
        /// copied, which is the right outcome for a typo'd URL.
        #[arg(long)]
        create_schema: bool,
        /// Report whether the mirror is still current, and copy
        /// nothing.
        ///
        /// Compares the row counts `mirror` recorded against the live
        /// SQLite and exits 4 if they disagree. Exists because a stale
        /// mirror does not announce itself: on 2026-10-16 a `publish`
        /// added rows and the cross-backend sweep went from 40 of 40
        /// identical to six differences, every one of them replication
        /// lag rather than a bug in this port. Six rows of parity
        /// failure is a very convincing way to be wrong.
        ///
        /// Catches inserts and deletes, not updates in place. See
        /// `compare_counts`.
        #[arg(long, conflicts_with = "create_schema")]
        check: bool,
    },
    /// Administration — the one subcommand of it this port has.
    ///
    /// A family with a single leaf, which is how `doctor` is shaped here
    /// too: `admin` upstream has ten subcommands and nine of them
    /// (`status`, `which`, `db`, `cache`, `schema`, `bootstrap`,
    /// `gitserver`, `checkout-forget`, `lock-checkouts`) are unported.
    /// The family exists rather than a top-level `checkout-gc` because
    /// the name a user types has to be the name upstream takes.
    Admin {
        #[command(subcommand)]
        cmd: AdminCmd,
    },
    /// Write a project's active files to a directory, as
    /// `materialize_from_db` does.
    ///
    /// **The first tree-writing command in this port**, 2026-11-29, and
    /// the first command here whose library half landed two steps before
    /// its surface did: `materialize.rs`'s plan was diffed against
    /// CPython's in step 46 and its *effect* in step 47 — two trees in
    /// two `HOME`s, materialised by each implementation and compared
    /// entry for entry on path, permission word, bytes and symlink
    /// target, plus what `git` recorded for each. It had no caller but
    /// its own tests for four steps.
    ///
    /// Not a port of a Python *command*: upstream has no
    /// `templedb materialize`. `materialize_from_db` is a service method
    /// with five callers — `publish run`, `project checkout`, `nixos`,
    /// `deploy_ops` and `new_machine` — none of them ported. So this is
    /// the fourth command here with no counterpart, after `mirror`,
    /// `state` and `vcs commit-staged`, and it is in
    /// `sweep_coverage.rs`'s allow-list for that reason.
    ///
    /// **`--root` is required and the canonical path is refused.** The
    /// tree-layer design document's standing restriction is scratch
    /// trees only until cutover: the canonical checkouts are what
    /// `git-daemon` serves and what flake pins read, so a wrong run
    /// there is a bad deploy rather than a bad test. The refusal names
    /// the path it declined so the restriction is visible rather than
    /// implied.
    Materialize {
        /// Project name or slug. Fuzzy, as everywhere but `search`.
        project: String,
        /// Directory to write. Required, and may not be the project's
        /// canonical checkout.
        #[arg(long, value_name = "DIR")]
        root: String,
        /// Print the plan and write nothing.
        ///
        /// The whole command as a read, and the form the sweep can
        /// cover: `plan_for` is the function step 46 pinned against
        /// CPython's `materialize_from_db` before any of it ran.
        #[arg(long)]
        dry_run: bool,
        /// Write even though the tree disagrees with the database.
        ///
        /// Upstream's `force=True`, which `publish run` passes and
        /// nothing else does. Without it a tree holding edits the
        /// database does not have is refused with the conflicting paths
        /// listed, which is the guard that makes this safe to point at
        /// a workspace by mistake.
        #[arg(long)]
        force: bool,
    },
    /// Commit a workspace directory back into the database.
    ///
    /// **The eleventh write**, 2026-12-02, and the one this port built
    /// in six pieces before giving it a surface: the decision half
    /// (`conflict.rs`, step 48 — the change report, the mass-deletion
    /// and mojibake refusals, `_detect_conflicts` and the strategy
    /// branch) over the scan (`scan.rs`, step 42), then the five blocks
    /// of the transaction (steps 49, 50, 52, 53) and its success lines
    /// (step 54). Nothing here is new behaviour; what is new is that
    /// the behaviour is reachable.
    ///
    /// Python's `templedb commit <slug> <dir>`, which is a top-level
    /// alias for `project commit` with a *narrower* flag surface —
    /// `cli/__init__.py` declares it separately and gives it none of
    /// the nine metadata options. This reproduces the top-level one,
    /// flag for flag. Upstream's own comment on that registration says
    /// why the distinction matters: "Three parsers declare this command
    /// … so an option added to one of the other two is invisible from
    /// the top level, which is how -F reached `vcs commit` and not this
    /// one."
    ///
    /// **The slug is exact, not fuzzy**, which is the one place this
    /// port's usual write-side strictness costs nothing: upstream's
    /// `commit()` calls `get_by_slug` and fuzzy-matches nowhere.
    ///
    /// **stdout is the commit hash and nothing else**, where upstream
    /// prints three labelled lines. The counts, the row number and the
    /// branch are on stderr. See `treecommit.rs`'s `success` for the
    /// argument; this command cannot be byte-diffed against Python, so
    /// its stdout contract is a decision rather than a measurement.
    ///
    /// Not swept, and `sweep_coverage.rs` says so: it is a write, so
    /// there is no shared input to diff. Its **flag surface** is swept,
    /// because the name is Python's.
    Commit {
        /// Project slug. Exact, which is upstream's here too.
        project: String,
        /// The workspace directory to diff against the database.
        ///
        /// Resolved with CPython's `Path(...).resolve()`, because the
        /// resolved string is what the `checkouts` lookup compares and
        /// a relative path has to land on the same row an absolute one
        /// does.
        workspace_dir: String,
        /// Commit message — one line. A body comes from `-F`.
        #[arg(short, long)]
        message: Option<String>,
        /// Read the message from a file (`-` for stdin).
        #[arg(short = 'F', long, value_name = "PATH")]
        message_file: Option<String>,
        /// Commit without looking for conflicts at all.
        ///
        /// Not `--strategy force`, which resolves a conflict list after
        /// printing it. This suppresses `_detect_conflicts` entirely,
        /// so nobody ever sees which files were in conflict — two flags
        /// one word apart, and the difference is upstream's.
        #[arg(long)]
        force: bool,
        /// Resolve conflicts without the prompt: `abort` or `force`.
        ///
        /// Upstream's `choices=['abort', 'force']`. Absent, a run with
        /// no terminal auto-aborts, which is every caller here.
        #[arg(long, value_parser = ["abort", "force"])]
        strategy: Option<String>,
        /// With `--strategy force`, allow reverting a `file set` write.
        ///
        /// Off by default because forcing through an intent-based
        /// conflict overwrites content the database already holds: on
        /// 2026-09-13 one such commit reverted four agent-freeze fixes
        /// and four test files.
        #[arg(long)]
        allow_revert_intents: bool,
        /// Commit even though most tracked files are missing from the
        /// tree and would be recorded as deletions.
        #[arg(long)]
        allow_mass_delete: bool,
        /// Permit modifications that gained double-encoded UTF-8.
        #[arg(long)]
        allow_mojibake: bool,
        /// Commit even though files still hold unsettled conflict
        /// markers.
        ///
        /// Refused by default: that content is the marker rendering a
        /// conflicted merge wrote, not either side, and nobody chose
        /// it. `templedb vcs reset <slug> --all` drops the markers and
        /// keeps what the database holds.
        ///
        /// The gate this bypasses is branch-wide and runs before the
        /// scan, so it fires on a conflicted file that is not among
        /// this tree's changes at all — which is the point, because
        /// this route never reads `vcs_working_state.state` otherwise
        /// and a conflicted merge is invisible to it.
        #[arg(long)]
        allow_conflicts: bool,
    },
    /// Digest every mirrored table, for comparison across a write.
    ///
    /// The state-diff harness the write-path design document asks for,
    /// in the only form a shell needs: one line per table, `rows` and
    /// a 128-bit digest, deterministic and ordered by the table list.
    /// Capture before and after a mutation and `diff` the two files.
    ///
    /// Reads whichever backend the environment selects, so the two
    /// captures can come from different engines — which is the point.
    /// `mirror` at a known instant, let Python write to SQLite and the
    /// port write to its Postgres, and compare. The digest is
    /// order-independent precisely so the two engines' disagreement
    /// about TEXT collation cannot show up as a false difference.
    ///
    /// Unlike `mirror --check`, this catches an update in place: a
    /// flipped `is_current` leaves every row count alone and changes
    /// the digest.
    ///
    /// Reads every row of the subset, `content_blobs` included. It is
    /// not cheap and is not meant to be run in a loop.
    State,
    /// Which way this tree and the database disagree, per file.
    ///
    /// The *caller* for `classify_edit_tree`, which has been in this
    /// port since step 43 and pinned against CPython over every
    /// registered tree by `tree_parity.rs` in that same step. The
    /// verdict it computes is
    /// exactly the question *A finished step can exist only in an edit
    /// workspace* asks under **Known gaps** — "is every DB-tracked file
    /// in this tree identical to the database's copy, and if not, which
    /// way does the drift point" — and that register says it "is not
    /// written". The check was written; the caller was not.
    ///
    /// `admin checkout-gc` is the only other caller, and it cannot
    /// reach the trees the register is about: its rows come from
    /// `find_retired_edit_checkouts`, which is `kind = 'edit'` **and**
    /// the owning session ended. Every instance in that register had a
    /// live session or a re-stamped row. This command takes a project
    /// and a directory and filters on neither.
    ///
    /// Reads the database and hashes every tracked file on disk. It
    /// writes nothing, and it exits 0 whatever it finds — see
    /// `drift_view.rs` for why a verdict is not a failure here.
    ///
    /// **A name only this port has.** `templedb drift` does not exist;
    /// upstream reaches the same verdict from three call sites and
    /// prints the per-file lists at none of them.
    Drift {
        /// The project, fuzzily, like every read in this port.
        project: String,
        /// The tree to classify. Defaults to the working directory,
        /// which is the question a reader standing in a workspace has.
        ///
        /// Not resolved against `checkouts` and not required to be a
        /// registered path. A tree whose row was pruned is one of the
        /// states worth asking about, so demanding a row would exclude
        /// it.
        dir: Option<String>,
    },
    /// Health at a glance — ingest, doctor, reconcile, handoff.
    ///
    /// The first command in this port that is not a pure function of
    /// the database, and the only one whose output the byte-diff sweep
    /// cannot verify: Python's reads the wall clock, the hostname,
    /// `os.getppid()`, systemd and `TEMPLEDB_SESSION_ID` alongside the
    /// rows. The facts come from `templedb-db/src/summary.rs`, which
    /// reads none of those; the clock and the session identity are
    /// resolved here and passed in.
    ///
    /// **Seven of Python's nine panes.** The agent-fleet pane has no
    /// observation layer — its tables are outside the mirrored subset —
    /// and the systemd pane reads `systemctl` rather than the database.
    /// Both print a `(not ported)` line in place, because a pane that
    /// silently vanishes reads as good news.
    Summary {
        /// Print without ANSI colour.
        ///
        /// Not equivalent to piping the coloured output through a
        /// filter: Python pads several strings *after* painting them,
        /// so the column widths differ between the two forms. See
        /// `summary_view.rs`.
        #[arg(long)]
        no_color: bool,
    },
}

#[derive(Subcommand)]
enum SearchCmd {
    /// Search current file contents.
    ///
    /// Whitespace-separated terms must all appear; double quotes group
    /// one. Matching is case-insensitive substring, not stemmed and not
    /// tokenised — `run` finds `runtime`. There are no operators: FTS5's
    /// query language and Postgres's are different languages, and the
    /// part of this command that decides the answer is in Rust so that
    /// it means the same thing on both backends.
    ///
    /// `--project` is an exact slug, for the reason `search files` gives.
    Content {
        pattern: String,
        /// Limit to one project (exact slug)
        #[arg(short, long)]
        project: Option<String>,
        #[arg(short, long, default_value_t = 100)]
        limit: i64,
    },
    /// Search file names.
    ///
    /// Matches the pattern as a literal substring of the path. Python
    /// treats it as a LIKE pattern, so `_` is a wildcard there; see
    /// `search.rs` for the measurement and the README for why this one
    /// diverges.
    ///
    /// No `--limit`: Python's hundred is hardcoded and reproduced, and
    /// a flag only this side has would be a surface divergence bought
    /// for nothing. When the hundred cuts the list short, this says so
    /// on stderr — stdout is Python's table, byte for byte.
    ///
    /// `--project` is an exact slug in both searches, because Python's
    /// `search` module is the one that never calls the fuzzy matcher. A
    /// name that matches nothing selects nothing and exits 0, and an
    /// empty one is no filter at all, as in Python.
    Files {
        pattern: String,
        /// Limit to one project (exact slug)
        #[arg(short, long)]
        project: Option<String>,
    },
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// List all projects.
    ///
    /// The three filters are Python's and select rows only — the counts
    /// a project shows are the same whether you filtered or not. Python
    /// runs a separate query under any of them, with a different file
    /// count, a different line source and a different order, and then
    /// prints two tables. See `projects.rs`.
    #[command(alias = "ls")]
    List {
        /// Only projects with `is_nix_project = 1`
        #[arg(long)]
        nix_only: bool,
        /// Only projects in one category
        #[arg(long, value_enum)]
        category: Option<Category>,
        /// Only projects of one type.
        ///
        /// A different column from `--category`, despite the names:
        /// `--type service` and `--category service` are two questions
        /// that happen to share a word for an answer, and the live data
        /// varies them independently. Python's own note says the flag
        /// replaced `nixos list-configs`, which was this query with the
        /// type hardcoded to `nixos-config`.
        #[arg(long = "type", value_enum, value_name = "TYPE")]
        project_type: Option<ProjectType>,
    },
    /// Show one project's details.
    ///
    /// Takes an exact slug, not a fuzzy name — which is what the Python
    /// command does, and the one place it differs from every other
    /// project argument.
    Show { slug: String },
}

#[derive(Subcommand)]
enum FileCmd {
    /// Print a tracked file's current contents
    Cat { project: String, path: String },
    /// Write a file's contents. **The port's first write, and the only
    /// one that changes source.**
    ///
    /// Writes the port's own Postgres — the one named by
    /// `TEMPLEDB_WRITE_URL` — and never the live SQLite database, which
    /// the Python implementation keeps sole authority over. Requires
    /// `TEMPLEDB_RS_ALLOW_WRITES=1`.
    ///
    /// **Partial.** Python's `file set` carries seven guards; this
    /// carries six — `--if-match`, the un-delete, the mojibake check,
    /// `--verify`, the `edit_intents` record and the auto-stage.
    /// Absent: the `--if-match` three-way rebase, so `--no-rebase` is
    /// what happens with or without it. The opt-in exists because none
    /// of that is visible from a command line. See the README's *The
    /// first write*.
    ///
    /// Takes an exact slug, not a fuzzy name — the one place this port
    /// is deliberately stricter than Python, because a mis-resolved
    /// write overwrites a file.
    Set {
        project: String,
        path: String,
        /// Content to write. Reads stdin when absent.
        #[arg(short, long)]
        content: Option<String>,
        /// Refuse unless the file currently hashes to HASH.
        ///
        /// A full sha256 or a prefix of at least 8 hex characters.
        /// `file set` replaces the whole file, so content read earlier
        /// is a lock on all of it: anything written in between is
        /// reverted silently, with no conflict. Use this whenever the
        /// content being written was derived from a copy read earlier.
        #[arg(long = "if-match", value_name = "HASH")]
        if_match: Option<String>,
        /// With --if-match, refuse (exit 2) on any base mismatch
        /// instead of three-way merging onto what landed.
        ///
        /// Accepted, and what it selects is what happens either way,
        /// for the reason `intent apply`'s is: it asks for a refusal
        /// and this port always refuses.
        #[arg(long = "no-rebase")]
        no_rebase: bool,
        /// After the write, confirm `is_current` holds what was
        /// written. Exits 2 on mismatch.
        ///
        /// Checked on a fresh transaction after the commit, so it can
        /// actually fail: reading inside the writing transaction would
        /// see the write's own uncommitted effect and could only agree.
        #[arg(long)]
        verify: bool,
        /// Permit content that newly looks double-encoded.
        ///
        /// The guard refuses when a write *increases* the number of
        /// such sequences, not when any are present — a file that is
        /// already corrupt has to stay editable and a repair has to
        /// pass. Exits 3.
        #[arg(long)]
        allow_mojibake: bool,
        /// Do not record an `edit_intents` row for this write.
        ///
        /// The record is provenance — who set this, when, from which
        /// session — and it is written inside the same transaction as
        /// the write, so unlike Python's it cannot fail independently
        /// of it. That is also why this flag matters more here than
        /// there: Python swallows an intent failure and still writes,
        /// and this refuses the write. A caller who wants the one
        /// without the other says so.
        #[arg(long)]
        skip_intent: bool,
        /// Require the stage: refuse the write unless a session owns it.
        ///
        /// Every `file set` with a session stages the file, so this
        /// flag adds no effect — it withdraws the silence. Without it,
        /// a write with no session stages nothing and says so on
        /// stderr; with it, that becomes a refusal before anything is
        /// written.
        ///
        /// Stricter than Python's, deliberately. Over there `--stage`
        /// only changes the success message, because its auto-stage
        /// *creates* the session it needs and so cannot fail to find
        /// one. This port will not create a session row, and a staged
        /// row with no owner means unstaged — `templedb publish` would
        /// ship nothing and report success. See the README's
        /// *The auto-stage*.
        #[arg(short = 's', long)]
        stage: bool,
        /// Record the intent against this session, and stage the write
        /// as it. A numeric id naming a live row; outranks
        /// `TEMPLEDB_SESSION_ID`.
        ///
        /// An id and not a name. Python accepts `ID|NAME` and its name
        /// path *creates* the session when none matches, which is the
        /// one thing this port will not do — see *Sessions* in the
        /// README. `--session 1163` works; `--session my-agent` is
        /// refused and says why.
        ///
        /// Python's reason for having the flag at all applies here
        /// unchanged, and it is a subprocess problem: identity is
        /// resolved independently by whichever process writes, so
        /// `templedb reports reindex` shelling out to `file set` lands
        /// its stage in a session the parent is not looking at. That
        /// bit twice on 2026-10-08, each time blocking a publish. This
        /// port now has a stage to misplace the same way, so pin the
        /// same id for the `file set` and the `vcs commit-staged` that
        /// follows it or the commit will find nothing.
        #[arg(long, value_name = "ID")]
        session: Option<String>,
        /// After writing, commit this session's staged files. Implies
        /// `--stage`.
        ///
        /// Runs `vcs commit-staged` in **the write's own transaction**,
        /// so either the content is committed or nothing happened.
        /// Python runs the two as separate transactions and keeps the
        /// write when the commit fails; that partial state is still
        /// reachable here, by passing `-s` instead of this.
        ///
        /// **Not scoped to this file.** It commits every row this
        /// session has staged on the branch, which is what Python's
        /// `--commit` does too — the commit selects by session, not by
        /// path. Anything staged by an earlier `file set` in the same
        /// session goes with it.
        #[arg(long)]
        commit: bool,
        /// Commit message when `--commit` is passed. Defaults to
        /// `file set: <path>`, which is Python's default.
        #[arg(short = 'm', long = "commit-msg", value_name = "MSG")]
        commit_msg: Option<String>,
    },
    /// Stage a file for deletion (hard-delete on commit; history preserved)
    ///
    /// **The sixth write.** Writes the port's own Postgres and requires
    /// `TEMPLEDB_RS_ALLOW_WRITES=1`, like every other write here.
    ///
    /// Nothing is deleted by this command. It flips one
    /// `vcs_working_state` row to `state = 'deleted'` and names the
    /// session that owns it; `vcs commit-staged` is what hard-deletes
    /// the `project_files` row, and until then `file cat` still answers
    /// and `file ls` still lists the file.
    ///
    /// **No flags, on purpose**, which is a decision rather than an
    /// omission: Python's `file rm` has none either, so the surfaces
    /// agree exactly and the sweep's flag stage needs no allow-list
    /// entry for this command. The session therefore comes from
    /// `TEMPLEDB_SESSION_ID` only — there is no `--session` here, where
    /// `file set` has one because *Python* has one. Inventing the flag
    /// would widen a surface for this port's convenience, which is the
    /// thing `file where` was given no `--no-color` to avoid.
    ///
    /// Takes an exact slug, not a fuzzy name, for `file set`'s reason.
    Rm { project: String, path: String },
    /// Set the edit_mode of a file (immutable | hot-reload | live-symlink)
    ///
    /// **The seventh write**, and the smallest: one column on one row.
    /// Writes the port's own Postgres and requires
    /// `TEMPLEDB_RS_ALLOW_WRITES=1`, like every other write here.
    ///
    /// `project_files.edit_mode` was mirrored for `file ls` and is read
    /// by it two ways — `-l` prints it and `--edit-mode` filters on it —
    /// so this is the rare write whose effect shows up in output the
    /// sweep already byte-diffs against Python.
    ///
    /// **No session and no clock**, neither of them omitted: Python
    /// resolves no session here, and the `updated_at` its `UPDATE` moves
    /// is moved by a trigger this port does not have, on a column it
    /// does not mirror. That divergence is in `filemark.rs` and in the
    /// README's *Known gaps*, and it predates this command — `file set`
    /// has fired the same trigger since step 15.
    ///
    /// Takes an exact slug, not a fuzzy name, for `file set`'s reason —
    /// and here fuzzy matching is also what makes Python's success line
    /// able to name a project that does not exist. See
    /// *The mode that is spelled by a NULL*.
    Mark {
        project: String,
        path: String,
        /// The mode to set. Python's three `choices=` verbatim.
        ///
        /// Required, as Python's is. Three values and not `file ls`'s
        /// four: `non-immutable` is a predicate over the column rather
        /// than a value it can take, and upstream's two `choices=` lists
        /// differ for exactly that reason.
        #[arg(long, value_enum, value_name = "MODE")]
        edit_mode: MarkMode,
    },
    /// List tracked files, optionally under a path prefix
    Ls {
        project: String,
        #[arg(default_value = "")]
        prefix: String,
        /// Show detailed info (lines of code)
        #[arg(short, long)]
        long: bool,
        /// Filter by edit_mode (migration 106).
        ///
        /// `non-immutable` matches anything opted out of the default —
        /// which on current data is nothing, because all 2,491 live
        /// rows have a NULL `edit_mode`. So does `immutable`: Python
        /// compares the raw column, and NULL is not the string.
        #[arg(long, value_enum, value_name = "MODE")]
        edit_mode: Option<EditMode>,
    },
    /// Re-run the classifier over recorded files and report the
    /// `file_type_id`s it disagrees with
    ///
    /// **A read, and the dry half of a command whose other half writes.**
    /// `project_files.file_type_id` is stamped once, when a file is
    /// first recorded, so it is a snapshot of whatever classifier was in
    /// play then rather than a derived value. This re-runs
    /// `importer.scanner`'s current one over every active row and
    /// reports the disagreements, grouped by the move they would make.
    ///
    /// Python's is dry by default too, which is what makes this the one
    /// command in the `file` family whose interesting behaviour has a
    /// diffable stdout — so it is in the parity sweep and byte-diffed
    /// against Python on live data, where every other `file` write had
    /// to be verified by cross-read.
    ///
    /// **`--apply` landed 2026-11-19 and is the eighth write.** It was
    /// absent from this parser until then, because
    /// `file_types.category` is `TEXT NOT NULL` and the subset carried
    /// that table at two of five columns, so Python's resolve-or-create
    /// arm had no faithful translation. The subset now carries all five.
    ///
    /// **The project resolves differently on each side of that flag,
    /// and the flag is the seam.** Dry, it is a fuzzy pattern, which is
    /// Python's on both forms. With `--apply` it is the exact slug,
    /// which is every other write here — forced rather than chosen,
    /// because the reader and the writer point at different databases
    /// and a fuzzy read-side match would stamp one database's id into
    /// another. See `retype.rs`.
    Retype {
        /// Project name or pattern (default: all projects)
        ///
        /// Fuzzy without `--apply` and an exact slug with it; see the
        /// command's own help above.
        project: Option<String>,
        /// Only consider rows currently recorded as this type, e.g.
        /// `--from-type api_route`
        ///
        /// A filter on the joined `file_types.type_name`, which is
        /// Python's — and note that it therefore drops every row whose
        /// `file_type_id` is NULL or dangling, which are the rows most
        /// likely to need re-typing. The same string on both sides of
        /// `--apply`: it is compared against a column rather than
        /// resolved, so there is nothing for the write to tighten.
        #[arg(long = "from-type", value_name = "TYPE")]
        from_type: Option<String>,
        /// Write the changes (default: dry run)
        ///
        /// One transaction, where Python runs one per change. The report
        /// above the trailing line is Python's and is printed before the
        /// writes commit, so a failure rolls them back and leaves no
        /// `Re-typed` line claiming otherwise.
        #[arg(long)]
        apply: bool,
    },
    /// Show every mirror location for a file with content-hash drift status
    ///
    /// **The port's first command that reads a filesystem.** It hashes
    /// the checkout, the edit workspace and any `/nix/store` overlay
    /// copy, and compares each against the hash the database holds. It
    /// writes nothing and resolves nothing, so it competes with the
    /// Python implementation for authority over nothing — which is why
    /// it lands before the tree *layer* rather than after it.
    ///
    /// What it waited on was the sweep's tree fence, not the write
    /// path: the two binaries run sequentially, so a tree edited
    /// between them is a difference neither produced. See
    /// `scripts/parity-sweep.sh` for why that is a fence and not a pin,
    /// and `where_view.rs` for the three places this reproduces
    /// something upstream has wrong — including an `edit-work` probe
    /// that can never fire.
    Where { project: String, path: String },
}

#[derive(Subcommand)]
enum EntityCmd {
    /// Entity counts by kind
    Stats,
    /// One hop out of and into an entity, addressed <kind>/<external_ref>
    Explore {
        /// e.g. Commit/1CC0818B7CC9085A
        entity: String,
    },
    /// Recursive BFS walk from an entity — multi-hop graph queries
    Trace {
        /// e.g. Machine/zMothership2
        entity: String,
        /// Max hops
        #[arg(long, default_value_t = 3)]
        depth: usize,
        /// Follow outbound (default), inbound, or both
        #[arg(long, value_enum, default_value_t = Dir::Out)]
        direction: Dir,
        /// Comma-separated relation kinds to follow (default: all)
        #[arg(long)]
        via: Option<String>,
        /// Per-node fan-out cap, per direction
        #[arg(long, default_value_t = 10)]
        limit: i64,
    },
    /// Case-insensitive substring search across label and external_ref
    Search {
        /// Substring to look for (literal: `_` and `%` are not wildcards)
        query: String,
        /// Restrict to one entity kind — see `entity stats` for the list
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, default_value_t = 30)]
        limit: i64,
    },
    /// Shortest path between two entities (BFS)
    Paths {
        /// <kind>/<ref>
        #[arg(value_name = "FROM")]
        from: String,
        /// <kind>/<ref>
        #[arg(value_name = "TO")]
        to: String,
        /// BFS cutoff
        #[arg(long, default_value_t = 6)]
        max_depth: usize,
        /// Traversal direction
        #[arg(long, value_enum, default_value_t = Dir::Both)]
        direction: Dir,
        /// Comma-separated relation kinds to follow (default: all)
        #[arg(long)]
        via: Option<String>,
    },
    /// Files that import another file without any Symbol call landing
    /// in it.
    ///
    /// Investigation only — side-effect imports (plugin registration,
    /// monkeypatching) legitimately have no calls.
    DeadImports {
        /// Restrict to one project (default: all)
        #[arg(long)]
        slug: Option<String>,
        /// Max candidates
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// Archive history for one entity — when did label /
    /// source_authority change
    Observations {
        /// <kind>/<ref>
        entity: String,
        /// Max rows
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
}

#[derive(Subcommand)]
enum VcsCmd {
    /// Show commit history.
    ///
    /// Defaults to Python's default view — the published commits plus
    /// the ones owned by your session — when a session is identified,
    /// and to the published view alone when none is. A session is
    /// identified by `TEMPLEDB_SESSION_ID` naming a live row and by
    /// nothing else: Python would additionally guess from the process
    /// tree and *create* a row if it had to, which is a write a read
    /// command must not perform. The view is printed in the header
    /// either way, so the output says which one you got.
    Log {
        project: String,
        /// Number of commits to show
        #[arg(short = 'n', default_value_t = 10)]
        n: i64,
        /// Filter by branch name (exact)
        #[arg(short, long)]
        branch: Option<String>,
        /// Accepted and ignored, as Python's is: including your
        /// session's unpublished commits is the default.
        ///
        /// Python marks it `[deprecated no-op — this is now the
        /// default]` and that is exactly what it is on both sides. The
        /// `--no-fts` test applies and passes: a no-op flag is only
        /// harmful when the thing it names is absent, and here the
        /// default view it asks for is the default view you get.
        #[arg(long)]
        session: bool,
        /// Show every commit, including other sessions' unpublished
        /// ones. The one view that consults no session at all.
        #[arg(long)]
        all_sessions: bool,
        /// Show only published commits, hiding your session's
        /// unpublished ones.
        ///
        /// No longer a no-op: until the session view landed this
        /// selected the behaviour the port already had, and now it
        /// selects a narrower one. It is still the most portable of
        /// Python's three views, being the only one that needs no
        /// session at all.
        ///
        /// `--all-sessions` wins if both are passed, which is Python's
        /// precedence inverted — its `--published` overrides
        /// `--all-sessions`. Reproducing the inversion would mean
        /// `--published` silently discarding a view the caller asked
        /// for; conflicting flags are better refused, so clap refuses
        /// them.
        #[arg(long, conflicts_with = "all_sessions")]
        published: bool,
    },
    /// List branches, with the active one marked.
    ///
    /// Listing only — creating and deleting branches are writes.
    Branch { project: String },
    /// Diff one file between revisions.
    ///
    /// Three forms, mirroring Python:
    ///
    /// - `diff <proj> <file> <c1> <c2>` — between two commits.
    /// - `diff <proj> <file> <c1>` — a commit against current.
    /// - `diff <proj> <file>` — the two newest stored revisions. This
    ///   one can never produce a diff against the live database:
    ///   `file_contents` keeps no history, so it always reports that
    ///   only one version exists. Ported anyway, because the message is
    ///   the command's answer.
    ///
    /// Python's `--staged` and its no-file working-set form are absent:
    /// staging is session-scoped and the working set is written by
    /// `vcs status --refresh`. Same boundary as `vcs log`'s default.
    Diff {
        project: String,
        /// File path or pattern (fuzzy). Not required with `--staged`,
        /// and omitting it diffs the whole working set.
        ///
        /// `Option` since 2026-10-31. It was a required positional,
        /// which is a divergence the sweep cannot see: the flag-surface
        /// stage parses the `options:` block and never compares
        /// positional arity. Python has had `nargs='?'` here for as
        /// long as `_diff_working` has existed.
        file: Option<String>,
        /// Commit hash or prefix
        commit1: Option<String>,
        /// Commit hash or prefix
        commit2: Option<String>,
        /// Diff the staged changes instead of a file's revisions.
        ///
        /// Shows every staged row on the active branch, from **any**
        /// session — not just this one. `vcs commit-staged` scopes to
        /// one session, so this can show work a commit would not take.
        /// Python's behaviour; see `staged_files`. Each row carries a
        /// `Staged by:` line so the blend is readable as one, and
        /// `--session` narrows it.
        #[arg(long)]
        staged: bool,
        /// With `--staged`, only show work staged by this session.
        ///
        /// An id or the name of a live session, resolved strictly: a
        /// name matching no live session errors rather than opening
        /// one. See `resolve_session_strict`, which documents the one
        /// divergence — which strings count as an id.
        ///
        /// Without `--staged` this is an error rather than a silent
        /// no-op, which is Python's choice and the right one: the flag
        /// reads like it would scope a commit-range diff too.
        #[arg(long, value_name = "ID|NAME")]
        session: Option<String>,
        /// Render as a context diff rather than a unified one.
        ///
        /// The name is Python's and it is wrong: this prints each hunk's
        /// old block and then its new block, one above the other, not in
        /// two columns. `difflib.context_diff` is what the flag selects.
        /// Kept because the flag name is the contract — `-s` is in
        /// scripts and in `templedb vcs diff --help`.
        #[arg(long, short = 's')]
        side_by_side: bool,
        /// Print the diff without ANSI colour.
        #[arg(long)]
        no_color: bool,
    },
    /// Commit this session's staged rows. **Writes.**
    ///
    /// Deliberately NOT called `vcs commit`. Python's scans a workspace,
    /// reconciles it against the database, and carries nine guards —
    /// five of which compare a tree this port does not have. This
    /// command commits what is already staged and refuses anything that
    /// would need a tree, which is the operation `publish` performs
    /// rather than a reduced `vcs commit`. Sharing the name would
    /// promise `--amend`, `--strategy` and the whole scan-and-reconcile
    /// workflow and then refuse them.
    ///
    /// Writes the port's own Postgres — the one named by
    /// `TEMPLEDB_WRITE_URL` — and never the live SQLite database.
    /// Requires `TEMPLEDB_RS_ALLOW_WRITES=1`.
    ///
    /// Needs an explicit session: `TEMPLEDB_SESSION_ID` or
    /// `--session <id>`. Python would guess from the process tree and
    /// *create* a row if it had to; this accepts or declines. Staged
    /// rows belong to a session, so there is nothing to commit without
    /// one — it refuses rather than staging into a guess.
    ///
    /// Takes an exact slug, not a fuzzy name, for the reason `file set`
    /// does: a mis-resolved write lands in the wrong project's history.
    CommitStaged {
        project: String,
        /// Commit message — one line. A body comes from `-F`.
        ///
        /// The one line is enforced and not advised: an inline message
        /// is a double-quoted shell string, so each backtick span is
        /// command-substituted before argv is built. Commit 217092EC
        /// lost three quoted command names that way and reported
        /// success. A `-m` holding a newline is refused; see
        /// `resolve_commit_message`.
        #[arg(short, long)]
        message: Option<String>,
        /// Read the message from a file; `-` for stdin.
        #[arg(short = 'F', long = "message-file", value_name = "PATH")]
        message_file: Option<String>,
        /// Branch by exact name (default: the project's active branch).
        #[arg(short, long)]
        branch: Option<String>,
        /// `vcs_commits.author`. Defaults to `git config user.name`,
        /// then the literal `unknown` — Python's chain.
        #[arg(long)]
        author: Option<String>,
        /// Whose staged rows to commit. A numeric id naming a live row;
        /// outranks `TEMPLEDB_SESSION_ID`.
        ///
        /// An id and not a name, as everywhere else in this port: the
        /// name path *creates* the session over there.
        #[arg(long, value_name = "ID")]
        session: Option<String>,
    },
    /// Show commit metadata, its changed-file list, and a diff of each
    /// file against the commit's first parent.
    ///
    /// The diff is rendered by this port's reimplementation of CPython's
    /// `difflib.SequenceMatcher` — see `difflib.rs`. A Myers-based crate
    /// would not do: on 16 of 28 real revision pairs from this database
    /// difflib places hunks differently from `diff -u`, six of them at
    /// identical line counts.
    Show {
        project: String,
        /// Commit hash or prefix
        commit: String,
        /// Print metadata and the changed-file list only.
        #[arg(long)]
        no_diff: bool,
        /// Print the diff without ANSI colour.
        #[arg(long)]
        no_color: bool,
    },
}

#[derive(Subcommand)]
enum AdminCmd {
    /// Remove `checkouts` rows whose directory is gone, retire edit
    /// trees whose session ended and which hold nothing new, and name
    /// the graph rows the first pass strands.
    ///
    /// **The tenth write**, 2026-11-30, and the one that finally has a
    /// caller for the tree verdict: `classify_edit_tree` and
    /// `find_retired_edit_checkouts` landed in step 43 and had none
    /// until now. The live `checkouts` table is the argument for taking
    /// it — `scratch` rows went from 44 to 6 and active rows from 105 to
    /// 30 between 2026-11-19 and 2026-11-27, which is upstream's GC
    /// running weekly on a function this port could reproduce and not
    /// invoke.
    ///
    /// Three passes, in upstream's order, because the second strands
    /// what the third reports and the order is the only thing that makes
    /// the report true.
    ///
    /// **Reports the graph orphans, never prunes them.** Deleting a
    /// `checkouts` row cascades to its snapshots, which can remove the
    /// last `project_files` row backing a `File` entity; ingest is
    /// add-and-refresh only and never deletes, so the entity survives
    /// and `entity_counts_match_source_tables` goes red later. On
    /// 2026-10-04 retiring six dead workspaces orphaned 1,969 `File`
    /// entities in projects the sweep never named. Upstream inverts its
    /// usual convention here on purpose and so does this.
    #[command(name = "checkout-gc")]
    CheckoutGc {
        /// Limit to one project (default: every project).
        ///
        /// Fuzzy, like every read here and unlike `file retype
        /// --apply`'s. The difference is which database the name is
        /// resolved against: `retype --apply` resolves a slug on the
        /// *writer* and so cannot use the reader's matcher, while every
        /// decision this command makes is read from the reader and
        /// applied by checkout **id**. The slug never reaches the write
        /// transaction, so there is no second database for it to
        /// disagree about.
        project: Option<String>,
        /// List what would change and write nothing.
        ///
        /// Runs **all three passes**, which is upstream's behaviour and
        /// worth naming because the obvious implementation returns
        /// early: a `--dry-run` that found a stale row and then reported
        /// nothing about the edit trees or the snapshots would preview
        /// less than the real run, which is worse than no preview.
        #[arg(long)]
        dry_run: bool,
        /// Required for any deletion.
        ///
        /// **A divergence, deliberately.** Upstream prompts on stdin
        /// (`Remove N stale checkout(s)? (yes/no):`) and declines when
        /// there is no tty. This port refuses instead and names the two
        /// flags, which is the same answer `intent apply` and `file rm`
        /// give: every caller here is an agent tool call with no
        /// terminal, so the prompt is a branch that would never be taken
        /// and a confirmation nobody sees is not a confirmation.
        #[arg(long, short)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum DoctorCmd {
    /// Show recent invariant check history (drift over time)
    History {
        /// Filter to one invariant name
        #[arg(long, value_name = "NAME")]
        check: Option<String>,
        /// Only show violations / errors
        #[arg(long)]
        violated_only: bool,
        /// Max rows (default 30)
        ///
        /// `i64` where Python takes the argument as a *string* and
        /// calls `int()` on it at the end of the function — so a
        /// non-numeric value gets as far as building the query there
        /// and raises, while clap refuses it during parsing. Both
        /// refuse; the statuses differ (clap's 2, Python's 1) and the
        /// flag surfaces do not, which is what the sweep compares.
        #[arg(long, default_value_t = 30)]
        limit: i64,
    },
}

#[derive(Subcommand)]
enum IntentCmd {
    /// Propose an edit (does not apply). **Writes.**
    ///
    /// Postgres only and opt-in, like the other three writes. It writes
    /// `edit_intents` and `content_blobs` and **nothing else** — no
    /// `file_contents`, no `project_files`, no stage. That is the
    /// command's point on both sides: a proposal is a row, and
    /// `intent apply` is what turns it into source.
    ///
    /// Takes an exact slug, not a fuzzy name, where Python fuzzy-matches
    /// — `file set`'s divergence and for `file set`'s reason, plus one
    /// that is forced: the id is resolved inside the write transaction,
    /// because the reader and the writer point at different databases.
    ///
    /// Its restraint — two tables and no source change — is what made
    /// it safe to land while `apply` was unported. `apply` arrived on
    /// 2026-11-18, so a proposal made here is now one this binary can
    /// turn into source.
    Create {
        /// Project slug (exact, not fuzzy)
        project: String,
        /// File path within project
        file_path: String,
        /// New content as string
        ///
        /// Wins over `--from-file` when both are passed, which is
        /// Python's order — and `-c ''` counts as content, because it
        /// tests `is not None`. An empty proposal is therefore
        /// accepted here where `file set` refuses an empty pipe; see
        /// the README's *Known gaps*.
        #[arg(short, long)]
        content: Option<String>,
        /// Read new content from a file
        #[arg(short = 'f', long = "from-file", value_name = "PATH")]
        from_file: Option<String>,
        /// Base revision (default: current)
        #[arg(long = "base-rev", value_name = "REV")]
        base_rev: Option<String>,
        /// Description / commit note
        #[arg(short, long)]
        message: Option<String>,
    },
    /// List intents (default: outstanding)
    List {
        /// Filter by project slug
        #[arg(short, long)]
        project: Option<String>,
        /// Filter by session id
        #[arg(short, long, value_name = "ID")]
        session: Option<i64>,
        /// Include applied + cancelled
        #[arg(long)]
        all_statuses: bool,
        /// Max rows (default 50)
        ///
        /// `i64` where Python's `--limit` has no `type=`, so it is a
        /// string that `int()` is called on inside the query build —
        /// `doctor history`'s note exactly, including that clap
        /// refuses a non-numeric value at parse time with status 2
        /// where Python raises inside the function with status 1.
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// Show one intent in full
    Show {
        /// Intent id (integer)
        id: i64,
    },
    /// Apply a proposed intent. **Writes.**
    ///
    /// Postgres only and opt-in, like the other four writes. The fifth
    /// one, and the third at zero schema cost: it points
    /// `file_contents` at the proposed hash and marks the row
    /// `'applied'`, both in tables this port already mirrors, reads and
    /// writes.
    ///
    /// It does **not** make a commit, which is Python's own emphasis —
    /// apply changes source, `vcs commit-staged` makes history, and
    /// keeping them apart is what lets several intents land in one
    /// commit.
    ///
    /// **One deliberate divergence, and it is the whole of
    /// `--no-rebase`.** A base the file has moved past is refused here
    /// with exit 4 — always, not only when the flag is given. Python
    /// three-way merges instead, and the engine it merges with is not a
    /// three-way merge: measured 2026-11-18 against `git merge-file
    /// --diff3` over eleven triples, it agrees on 3, and four of its
    /// "clean" results write content neither side ever held. One of
    /// them was reproduced end to end upstream — `templedb intent apply
    /// 1645` exited 0 and dropped a line nobody deleted. See the
    /// README's *The rebase this port refuses to do*.
    Apply {
        /// Intent id (integer)
        id: i64,
        /// Refuse (exit 4) if the file has moved since the intent was
        /// written, instead of three-way merging the proposal onto what
        /// landed.
        ///
        /// Accepted, and what it selects is what happens either way.
        /// That is not the `--no-fts` shape this port rejected as
        /// "accepted and ignored": `--no-fts` promises matching the
        /// port cannot deliver, where this promises a refusal the port
        /// *does* deliver. Omitting it would make the stricter
        /// implementation the one that errors on the flag a caller
        /// passes to ask for strictness — and it is the reason the
        /// surface agrees with Python's exactly, with no allow-list
        /// entry.
        #[arg(long = "no-rebase")]
        no_rebase: bool,
    },
    /// Cancel a proposed intent. **Writes.**
    ///
    /// Postgres only and opt-in, like the other four writes. The
    /// smallest one in the port: it sets `status` and `cancelled_at` on
    /// a table already mirrored and already read, so it adds no table
    /// and no column.
    Cancel {
        /// Intent id (integer)
        id: i64,
    },
}

#[derive(Subcommand)]
enum SourceCmd {
    /// Print a file's content at a revision (default: current)
    Snapshot {
        project: String,
        file_path: String,
        /// Commit hash, prefix accepted (default: current state)
        #[arg(long, value_name = "COMMIT")]
        rev: Option<String>,
        /// Print observation metadata instead of content
        #[arg(long)]
        meta: bool,
    },
    /// List every known revision of a file (for --rev lookup)
    Revisions { project: String, file_path: String },
}

/// The five categories Python's `argparse` offers as `choices`.
///
/// An enum here, and a plain `String` in the query layer, on purpose.
/// Input validation is the edge's job and reproducing Python's fixed
/// list means a bad value exits 2 with a list of the valid ones on both
/// implementations. But the live `project_category` column has no CHECK
/// constraint, so a sixth category added after this binary was built
/// must still filter correctly rather than be unrepresentable — which
/// it would be if the query took this type.
///
/// `clap` derives the kebab-case spellings, which are the ones Python
/// accepts: `desktop-app`, `nixos-module`, `home-module`.
#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum Category {
    Package,
    Service,
    DesktopApp,
    NixosModule,
    HomeModule,
}

impl Category {
    fn as_str(self) -> &'static str {
        match self {
            Category::Package => "package",
            Category::Service => "service",
            Category::DesktopApp => "desktop-app",
            Category::NixosModule => "nixos-module",
            Category::HomeModule => "home-module",
        }
    }
}

/// `project list --type`, Python's three values.
///
/// A separate enum from [`Category`] rather than a shared one, for the
/// same reason the two columns are separate: they overlap on `service`
/// and on nothing else, so one enum covering both would accept
/// `--type package` and `--category nixos-config` — spellings Python
/// refuses — and a refusal is half of what the flag surface compares.
#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum ProjectType {
    Regular,
    NixosConfig,
    Service,
}

impl ProjectType {
    fn as_str(self) -> &'static str {
        match self {
            ProjectType::Regular => "regular",
            ProjectType::NixosConfig => "nixos-config",
            ProjectType::Service => "service",
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum Dir {
    Out,
    In,
    Both,
}

impl From<Dir> for Direction {
    fn from(d: Dir) -> Self {
        match d {
            Dir::Out => Direction::Out,
            Dir::In => Direction::In,
            Dir::Both => Direction::Both,
        }
    }
}

/// `file ls --edit-mode`'s four accepted values, which are Python's
/// `choices=` list verbatim. The first three are `edit_mode` values;
/// `non-immutable` is the catch-all.
#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum EditMode {
    Immutable,
    #[value(name = "hot-reload")]
    HotReload,
    #[value(name = "live-symlink")]
    LiveSymlink,
    #[value(name = "non-immutable")]
    NonImmutable,
}

impl From<EditMode> for templedb_db::EditModeFilter {
    fn from(m: EditMode) -> Self {
        use templedb_db::EditModeFilter as F;
        match m {
            EditMode::Immutable => F::Exactly("immutable"),
            EditMode::HotReload => F::Exactly("hot-reload"),
            EditMode::LiveSymlink => F::Exactly("live-symlink"),
            EditMode::NonImmutable => F::NonImmutable,
        }
    }
}

/// `file mark --edit-mode`'s three accepted values, which are a
/// *different* `choices=` list from [`EditMode`] above — Python's `ls`
/// takes four and its `mark` takes three.
///
/// A second enum rather than a reuse with a runtime rejection, so the
/// flag surface clap prints is the surface Python's prints and
/// `file mark --edit-mode non-immutable` fails at parse time on both
/// sides rather than in this port's own code.
#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum MarkMode {
    Immutable,
    #[value(name = "hot-reload")]
    HotReload,
    #[value(name = "live-symlink")]
    LiveSymlink,
}

impl From<MarkMode> for templedb_db::EditMode {
    fn from(m: MarkMode) -> Self {
        use templedb_db::EditMode as E;
        match m {
            MarkMode::Immutable => E::Immutable,
            MarkMode::HotReload => E::HotReload,
            MarkMode::LiveSymlink => E::LiveSymlink,
        }
    }
}

/// Die on `SIGPIPE` the way every other Unix filter does.
///
/// Rust's runtime sets `SIGPIPE` to `SIG_IGN` before `main`, so a write
/// to a closed pipe returns `EPIPE` instead of killing the process —
/// and `println!` panics on a write error. The effect is that
/// `templedb-rs file cat x | head` printed a Rust panic and a backtrace
/// hint where `templedb file cat x | head` exits quietly:
///
/// ```text
/// thread 'main' panicked at library/std/src/io/stdio.rs:1168:9:
/// failed printing to stdout: Broken pipe (os error 32)
/// ```
///
/// This was not introduced by any one command — it is how the binary
/// has always behaved, and it reproduced on `file cat`, `project list`
/// and `entity search` as soon as anything was piped into `head`.
/// `entity stats` happened not to trigger it only because its output
/// fits in the pipe buffer before the reader exits, which is exactly
/// the kind of accident that keeps a bug like this unnoticed.
///
/// The Python implementation is not uniform here either, and the
/// difference is smaller than it first looked: `project list` exits
/// quietly, while `file cat` catches the error and logs
/// `ERROR Failed to show file: [Errno 32] Broken pipe`. So the claim
/// is not that Python is silent — it is that neither of its behaviours
/// is a panic with a backtrace hint.
///
/// Restoring the default disposition is the conventional fix and
/// better than either: the process dies by signal, the shell reports
/// it as such, and nothing is printed on any command.
fn die_on_sigpipe() {
    // SAFETY: `signal` with `SIG_DFL` is async-signal-safe and this runs
    // before any thread is spawned. Restoring a default disposition
    // cannot fail in a way that matters, so the result is discarded.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

fn main() {
    die_on_sigpipe();
    let argv: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if !front::is_front_door(argv.first()) {
        finish(run(Cli::parse()));
    }
    // `try_parse_from` cannot refuse what the list accepted unless the
    // list is wrong about the command, and then Python answers.
    let ours = front::ours(&argv[1..], |name| std::env::var_os(name));
    if let Some(ours) = ours {
        let words = std::iter::once("templedb").chain(ours.args.iter().map(String::as_str));
        if let Ok(cli) = Cli::try_parse_from(words) {
            let started = std::time::Instant::now();
            match run(cli) {
                Err(e) if !e.is::<front::OutputFailed>() => {}
                answered => {
                    ours.log(&answered, started.elapsed(), hostname());
                    finish(answered)
                }
            }
        }
    }
    front::exec_python(&argv[1..])
}

/// Leave with the status a command's result calls for.
fn finish(result: Result<i32>) -> ! {
    // Return an exit code rather than letting a panic print a backtrace:
    // this is a CLI, and "Error: no database at ..." is the useful output.
    match result {
        // Which status an error leaves with is the error's own
        // property, not this arm's: `templedb_db::code_of` reads it
        // back off the chain and gives 1 for everything that does not
        // say otherwise. Python separates bad input (1) from an
        // address that names nothing (2), and collapsing both into 1
        // here is what the README carried as a known gap. See
        // `templedb-db/src/exit.rs`.
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(templedb_db::code_of(&e));
        }
        // Not every non-zero exit is an error. `entity paths` answers
        // "no path" on stdout and exits 3, which is a result a script can
        // branch on; collapsing it into 1 would make it indistinguishable
        // from a missing database. `println!` writes through a
        // `LineWriter`, so everything printed is already flushed by the
        // time we get here.
        Ok(code) => std::process::exit(code),
    }
}

fn run(cli: Cli) -> Result<i32> {
    // `mirror` is handled before the read store is opened, because it
    // is the one command that does not read through the backend the
    // environment selects — it always goes SQLite -> Postgres. Opening
    // the environment's store first would make `mirror --to <url>`
    // fail whenever `TEMPLEDB_URL` happened to be set, which is
    // precisely when someone is working on the mirror.
    if let Command::Mirror {
        to,
        create_schema,
        check,
    } = &cli.command
    {
        let src = templedb_db::SqliteStore::open_ro(&templedb_db::db_path()?)?;
        if *check {
            let report = templedb_db::check_freshness(&src, to)?;
            match &report.copied_at {
                None => {
                    eprintln!(
                        "mirror has no provenance: it predates `--check`, so it cannot\n\
                         vouch for itself. Re-run `mirror` to record one."
                    );
                    return Ok(4);
                }
                Some(at) => println!("mirrored at {at}"),
            }
            if report.drift.is_empty() {
                println!(
                    "fresh: all {} tables match the source",
                    templedb_db::MIRRORED_TABLES
                );
                return Ok(0);
            }
            eprintln!(
                "STALE: {} table(s) have moved since the mirror",
                report.drift.len()
            );
            for d in &report.drift {
                let was = if d.mirrored < 0 {
                    "absent".to_string()
                } else {
                    d.mirrored.to_string()
                };
                eprintln!(
                    "  {:<20} mirrored {:>9}  source {:>9}",
                    d.table, was, d.source
                );
            }
            eprintln!("\nRe-run `mirror` before trusting a cross-backend comparison.");
            return Ok(4);
        }
        let reports = templedb_db::mirror(&src, to, *create_schema)?;
        let total: u64 = reports.iter().map(|r| r.rows).sum();
        for r in &reports {
            println!("{:<20} {:>9}", r.table, r.rows);
        }
        println!("{:<20} {:>9}", "TOTAL", total);
        return Ok(0);
    }

    // `commit` is handled here for `mirror`'s reason and one more of
    // its own. It never reads the backend the environment selects: its
    // scan, its mojibake baselines and its conflict detector all have
    // to address the database the commit will be *written* to, which is
    // `TEMPLEDB_WRITE_URL`. Letting `open_ro` run first would make the
    // command depend on a read target it never consults — and on this
    // machine that target is the live 776 MB SQLite file, which is
    // Python's.
    if matches!(cli.command, Command::Commit { .. }) {
        let Command::Commit {
            project,
            workspace_dir,
            message,
            message_file,
            force,
            strategy,
            allow_revert_intents,
            allow_mass_delete,
            allow_mojibake,
            allow_conflicts,
        } = cli.command
        else {
            unreachable!("guarded by the `matches!` above")
        };
        return commit_tree(
            &project,
            &workspace_dir,
            message.as_deref(),
            message_file.as_deref(),
            &CommitFlags {
                force,
                strategy: strategy.as_deref(),
                allow_revert_intents,
                allow_mass_delete,
                allow_mojibake,
                allow_conflicts,
            },
        );
    }

    let store = templedb_db::open_ro()?;

    match cli.command {
        Command::Project { command } => match command {
            ProjectCmd::List {
                nix_only,
                category,
                project_type,
            } => {
                let filter = templedb_db::ProjectFilter {
                    nix_only,
                    category: category.map(|c| c.as_str().to_string()),
                    project_type: project_type.map(|t| t.as_str().to_string()),
                };
                let projects = templedb_db::list_projects_filtered(&store, &filter)?;
                println!("{:<28} {:>7} {:>10}", "SLUG", "FILES", "LINES");
                for p in &projects {
                    println!("{:<28} {:>7} {:>10}", p.slug, p.files, p.lines);
                }
                // The count goes to stderr so stdout stays a table, and
                // it is the one place a filter is visible in the output:
                // an empty filtered list is otherwise a bare header.
                // Python prints `No projects found matching filters` on
                // stdout instead, which this cannot match anyway — see
                // the README's format divergence.
                eprintln!("\n{} project(s)", projects.len());
            }
            ProjectCmd::Show { slug } => {
                let Some(d) = templedb_db::project_detail(&store, &slug)? else {
                    anyhow::bail!("no project with slug {slug:?}");
                };
                println!();
                println!("Project: {}", d.slug);
                // Python prints these through f-strings over values that
                // may be None, so a missing name renders as the bare
                // word `None` and a missing repo_url as `N/A` — it uses
                // `.get(..., 'N/A')` for the latter two and plain
                // interpolation for the name. Reproduced, because this
                // is the output being diffed.
                println!("Name: {}", d.name.as_deref().unwrap_or("None"));
                println!("Repository: {}", d.repo_url.as_deref().unwrap_or("N/A"));
                println!("Branch: {}", d.git_branch.as_deref().unwrap_or("None"));
                println!();
                println!("Files: {}", d.file_count);
                // The one deliberate divergence: Python formats this
                // with `{:,}` and raises TypeError when the SUM is
                // NULL, printing six of its eight lines and exiting 1.
                // 10 of the 30 live projects hit it. `0` is the honest
                // answer for "no file records a line count".
                println!("Lines of code: {}", thousands(d.total_lines.unwrap_or(0)));
                println!("File types: {}", d.file_types);
                // Python guards this block on `branch_count > 0`, so a
                // project with no branches prints nothing here rather
                // than two zeroes.
                if d.branch_count > 0 {
                    println!();
                    println!("VCS Branches: {}", d.branch_count);
                    println!("VCS Commits: {}", d.commit_count);
                }
                println!();
            }
        },
        Command::File { command } => match command {
            FileCmd::Cat { project, path } => {
                let slug = resolve_project(&store, &project)?;
                // The bytes and nothing after them: the stored blob
                // keeps its own trailing newline, and adding one makes
                // `| sha256sum` disagree with Python's `file cat`.
                front::write_stdout(templedb_db::read_file(&store, &slug, &path)?.as_bytes())?;
            }
            FileCmd::Set {
                project,
                path,
                content,
                if_match,
                no_rebase,
                verify,
                allow_mojibake,
                skip_intent,
                stage,
                session: pin,
                commit,
                commit_msg,
            } => {
                // Nothing to switch: `check_if_match` refuses a stale
                // base unconditionally. `tests/set_parity.rs` holds the
                // flag to that.
                let _ = no_rebase;
                // Read the content before opening anything, so a
                // refusal on stdin does not leave a connection or a
                // transaction waiting on it.
                //
                // stdin is read as BYTES and decoded only if it is
                // valid UTF-8, which is Python's order and Python's
                // reason: reading it as text made `file set` fail
                // outright on any binary file — "'utf-8' codec can't
                // decode byte 0x84 in position 0" — with nothing
                // written. That is why `system_config`'s
                // `.authinfo.gpg` could not be put into the database at
                // all, which let `materialize` delete it from the
                // checkout as an untracked stray and broke a Nix build.
                //
                // `--content` is argv, so it is a `String` already and
                // takes the text path unconditionally. Python's is the
                // same: only the stdin branch can produce bytes.
                let input: Result<String, Vec<u8>> = match content {
                    Some(c) => Ok(c),
                    None => {
                        use std::io::Read;
                        let mut buf = Vec::new();
                        std::io::stdin()
                            .read_to_end(&mut buf)
                            .map_err(|e| anyhow::anyhow!("reading stdin: {e}"))?;
                        // The error carries the bytes back, so an
                        // undecodable pipe costs no second read.
                        String::from_utf8(buf).map_err(|e| e.into_bytes())
                    }
                };
                let content = match &input {
                    Ok(text) => templedb_db::Content::Text(text),
                    Err(bytes) => templedb_db::Content::Binary(bytes),
                };
                if content.is_empty() && if_match.is_none() {
                    // Python refuses empty input outright, on the
                    // grounds that it is almost always a pipe that
                    // produced nothing. `--if-match` makes truncation
                    // explicit, so it is allowed through.
                    anyhow::bail!(
                        "no content provided (use --content, or pipe to stdin).\n\
                         To truncate a file deliberately, pass --if-match with \
                         its current hash."
                    );
                }

                let mut writer = templedb_db::PgWriter::open()?;
                let clock = templedb_db::Clock::from_env()?;
                // The author, like the clock and the session, is read
                // here and nowhere deeper. Python's order exactly:
                // TEMPLEDB_AUTHOR, then USER, then NULL — and an
                // exported-but-empty variable falls through, because
                // Python's `or` treats `''` as unset.
                let author = edit_author();
                let mut tx = writer.transaction()?;
                // Resolved against the *write* target and inside the
                // write transaction, for the same reason the slug is:
                // the reader and the writer point at different
                // databases, and validating a session against one while
                // stamping it into the other would be a nasty bug.
                let session = templedb_db::resolve_session_tx(&mut tx, pin.as_deref())?;
                // `--commit` needs a session for a reason `--stage`'s
                // refusal does not cover, so it gets its own check and
                // names the flag the caller actually typed: the commit
                // selects staged rows *by session*, so with none there
                // is nothing for it to find and the refusal underneath
                // would be `vcs commit-staged`'s, about a command the
                // caller did not run.
                if commit && session.is_none() {
                    anyhow::bail!(
                        "--commit needs a session: the commit selects staged rows by \
                         session, so without one it would find nothing to commit.\n\
                         \x20 Pass --session <ID>, or set {}. Live ids: \
                         `templedb vcs session list --active`.\n\
                         \x20 Nothing has been written.",
                        templedb_db::SESSION_ID_ENV
                    );
                }
                let opts = templedb_db::SetOptions {
                    if_match: if_match.as_deref(),
                    allow_mojibake,
                    skip_intent,
                    // Python's `want_stage = args.stage or want_commit`.
                    // Here the implication is load-bearing rather than
                    // cosmetic: over there `--stage` only picks a
                    // success message, and here it asserts the stage
                    // happened — which is exactly what `--commit`
                    // depends on.
                    stage: stage || commit,
                    session,
                    author: author.as_deref(),
                };
                let project_id = templedb_db::resolve_project_exact(&mut tx, &project)?;
                let outcome =
                    templedb_db::set_file(&mut tx, &clock, project_id, &path, content, &opts);
                // `?` before the commit, deliberately: on the error path
                // `tx` is dropped without `commit`, and `postgres`
                // rolls an un-committed transaction back on drop. A
                // refusal has to leave nothing behind — `--if-match`
                // exists to *prevent* a write, not to report one — and
                // the ordering here is what makes that true.
                let outcome = outcome?;

                // `--commit`, in the write's own transaction.
                //
                // Python runs the two separately: its write commits,
                // then `VCSCommands().commit()` opens its own
                // transaction, and a failure there returns the commit's
                // status with the write already landed and staged. That
                // outcome is honest over there and it is reachable here
                // too — it is what `-s` without `--commit` produces —
                // so making `--commit` atomic costs no capability and
                // buys the thing the flag's name claims: either the
                // content is committed or nothing happened.
                //
                // It also removes the one genuinely awkward interleave.
                // Two transactions means a HEAD_RACE can land the write,
                // stage it, and exit non-zero, leaving a caller who
                // asked for `file set --commit` to know that the
                // remedy is a *different* command.
                //
                // The author chain is the commit's and not the write's,
                // which is Python's: its `Namespace(author=None)` sends
                // `vcs commit` to resolve its own, so one invocation can
                // stamp `TEMPLEDB_AUTHOR` on the intent and
                // `git config user.name` on the commit. Reproduced
                // rather than unified — they are two columns in two
                // tables answering two questions.
                let committed = if commit {
                    let message = commit_msg
                        .clone()
                        .unwrap_or_else(|| format!("file set: {path}"));
                    let session = session.expect("checked above");
                    let out = templedb_db::commit_staged(
                        &mut tx,
                        &clock,
                        project_id,
                        &project,
                        &templedb_db::CommitOptions {
                            message: &message,
                            author: &commit_author(None),
                            branch: None,
                            session,
                        },
                    )?;
                    Some(out)
                } else {
                    None
                };
                tx.commit()?;

                // After the commit, on its own transaction. Inside the
                // writing one this could only ever agree with itself.
                if verify {
                    let mut tx = writer.transaction()?;
                    templedb_db::verify_current(&mut tx, project_id, &path, &outcome.hash)?;
                }

                // stdout is the hash, so a script can chain on it.
                // Everything else is commentary and goes to stderr,
                // which is the same division `file ls` already uses for
                // its count.
                println!("{}", outcome.hash);
                let mut notes = Vec::new();
                if outcome.created {
                    notes.push("created".to_string());
                }
                if outcome.undeleted {
                    notes.push("revived from deleted".to_string());
                }
                if outcome.unchanged {
                    notes.push("unchanged".to_string());
                } else if let Some(prev) = &outcome.previous {
                    notes.push(format!("was {}", &prev[..12.min(prev.len())]));
                }
                // Python prints `  intent: #N` on stdout, after its
                // `✓ Set <path>` line. Here it joins the stderr
                // commentary, because this command's stdout is the hash
                // and nothing else — a script chains on it. The id is
                // still worth printing for the reason Python gives:
                // "so scripted callers can inspect / cancel it later".
                match outcome.intent_id {
                    Some(id) => notes.push(format!("intent #{id}")),
                    None => notes.push("no intent recorded".to_string()),
                }
                // The stage, always stated — including when it did not
                // happen, which is the case worth a line. Python says
                // nothing here either way: its auto-stage cannot miss,
                // and `--stage` only decorates the success message. A
                // write that staged nothing is a write
                // `vcs commit-staged` will not see, and the two
                // sentences that could follow it are "nothing staged
                // for commit" and, through `publish`, nothing at all.
                notes.push(match &outcome.staged {
                    templedb_db::Staged::Yes { branch, state } => {
                        format!("staged on {branch} as {state}")
                    }
                    templedb_db::Staged::NoSession => {
                        "not staged: no session (pass --session, or -s to refuse \
                         instead)"
                            .to_string()
                    }
                    templedb_db::Staged::NoBranch => {
                        "not staged: the project has no active or default branch".to_string()
                    }
                });
                eprintln!(
                    "{project}/{path}: {} bytes, {} lines{}",
                    outcome.size_bytes,
                    outcome.line_count,
                    if notes.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", notes.join(", "))
                    }
                );
                // The commit goes to stderr, and **stdout stays one
                // line holding the content hash**.
                //
                // That is the part worth arguing. `vcs commit-staged`
                // prints its commit id on stdout because that is what
                // a caller chains on; here the caller chained on the
                // content hash before `--commit` existed, and a flag
                // that changes stdout's shape is how a script breaks
                // without saying so. The cost is real and is not
                // hidden: a `--commit` run cannot pipe its commit id,
                // and a caller who needs it reads stderr or runs
                // `vcs log -n 1`.
                if let Some(c) = &committed {
                    eprintln!(
                        "  committed {} [{}] #{}: {} file(s){}",
                        c.hash,
                        c.branch_name,
                        c.commit_id,
                        c.files,
                        match c.previous_head {
                            Some(h) => format!(", parent #{h}"),
                            None => ", root commit".to_string(),
                        }
                    );
                    // Named when it happened, because `--commit` reads
                    // as "commit this file" and commits the session.
                    // Python has the same behaviour and says nothing.
                    if c.files > 1 {
                        eprintln!(
                            "  note: --commit commits the session, not the path — \
                             {} other staged file(s) went with it",
                            c.files - 1
                        );
                    }
                    if c.other_sessions_staged > 0 {
                        eprintln!(
                            "  note: {} file(s) staged in other sessions were not included",
                            c.other_sessions_staged
                        );
                    }
                }
            }
            FileCmd::Rm { project, path } => {
                let mut writer = templedb_db::PgWriter::open()?;
                let clock = templedb_db::Clock::from_env()?;
                let mut tx = writer.transaction()?;
                // No pin, because there is no flag to carry one: the
                // resolver reads `TEMPLEDB_SESSION_ID` and checks
                // liveness. Resolved against the write target inside
                // the write transaction, for the reason `file set`'s
                // is — the reader and the writer are different
                // databases.
                let session = templedb_db::resolve_session_tx(&mut tx, None)?;
                let Some(session) = session else {
                    // The documented cost of *resolve never, accept
                    // always*, and here it is the whole command rather
                    // than a side effect of one: `file set` without a
                    // session still writes the content and stages
                    // nothing, and this has nothing left to do.
                    //
                    // The `TEMPLEDB_SESSION` note is included, unlike
                    // `intent create`'s, and that is the measured call
                    // rather than a copy: Python's `file rm` goes
                    // through `get_current_session`, whose step 3 reads
                    // the *name* variable and creates the session when
                    // none matches. Measured on a copy of the live
                    // database 2026-11-18 — `TEMPLEDB_SESSION=zz-no-
                    // such-name templedb file rm …` exited 0 and minted
                    // session 1333. So ignoring the name genuinely
                    // changes the answer here, which is the condition
                    // `ignored_name`'s doc comment sets for warning
                    // about it.
                    let scattered = match templedb_db::ignored_name(None) {
                        Some(name) => format!(
                            "\n{} is set to {name:?}, which this port does not resolve — \
                             the name path creates the session when none matches, and \
                             Python's `file rm` takes it. Pass the id instead.",
                            templedb_db::SESSION_NAME_ENV
                        ),
                        None => String::new(),
                    };
                    anyhow::bail!(
                        "`file rm` needs a session: set {}.\n\
                         A staged row is owned by one, and a NULL \
                         `staged_by_session_id` means *unstaged* rather than staged \
                         by nobody — `vcs commit-staged` would find nothing and \
                         `templedb publish` would ship nothing and report success.\n\
                         There is no --session flag here because Python has none on \
                         this command; this port will not guess either, where Python \
                         resolves through the process tree and creates a row when \
                         that fails.\n\
                         Pick a live id from `templedb vcs session list --active`.{scattered}",
                        templedb_db::SESSION_ID_ENV
                    );
                };
                let project_id = templedb_db::resolve_project_exact(&mut tx, &project)?;
                let outcome = templedb_db::remove_file(&mut tx, &clock, project_id, &path, session);
                // `?` before the commit, for `file set`'s reason: a
                // refusal has to leave nothing behind, and dropping an
                // un-committed `postgres::Transaction` rolls it back.
                let outcome = outcome?;
                tx.commit()?;

                // Python's line, byte for byte, and the only thing on
                // stdout.
                println!("{}", templedb_db::rm_line(&path));
                // The branch and the state that was replaced go to
                // stderr, where this port already puts everything
                // Python does not print. Both are worth saying: the
                // branch because `vcs commit-staged` has to be run
                // against the same one, and the previous state because
                // `Some("deleted")` means this run changed nothing but
                // the owner and the timestamp.
                eprintln!(
                    "{project}/{path}: staged for deletion on {} (was {}, session {session})",
                    outcome.branch,
                    outcome
                        .previous_state
                        .as_deref()
                        .unwrap_or("not staged at all"),
                );
            }
            FileCmd::Mark {
                project,
                path,
                edit_mode,
            } => {
                let mode: templedb_db::EditMode = edit_mode.into();
                let mut writer = templedb_db::PgWriter::open()?;
                let mut tx = writer.transaction()?;
                // No `Clock::from_env()`, and it is the only write here
                // without one. Python's statement names one column and
                // the `updated_at` it moves is moved by a trigger — see
                // `filemark.rs`, which argues why this port does not
                // reproduce the bump and why fixing it for this command
                // alone would be worse than recording it.
                let project_id = templedb_db::resolve_project_exact(&mut tx, &project)?;
                let outcome = templedb_db::mark_file(&mut tx, project_id, &path, mode);
                // `?` before the commit, for `file set`'s reason: a
                // refusal has to leave nothing behind, and dropping an
                // un-committed `postgres::Transaction` rolls it back.
                let outcome = outcome?;
                tx.commit()?;

                // Python's line, byte for byte, and the only thing on
                // stdout. The project it names is the string the caller
                // typed, which is Python's `args.project` — identical to
                // the slug written here only because
                // `resolve_project_exact` accepts nothing else. Over
                // there the two can differ and the line can name a
                // project that does not exist; see `filemark.rs`.
                println!(
                    "{}",
                    templedb_db::mark_line(&project, &path, outcome.previous.as_deref(), mode)
                );
                // The id goes to stderr, where this port already puts
                // everything Python does not print. Worth saying for
                // the one success no reader can observe: a
                // `status = 'deleted'` row takes the column and
                // `file ls` lists neither the file nor its new mode.
                eprintln!("  project_files.id {}", outcome.file_id);
            }
            FileCmd::Ls {
                project,
                prefix,
                long,
                edit_mode,
            } => {
                let slug = resolve_project(&store, &project)?;
                let keep: Option<templedb_db::EditModeFilter> = edit_mode.map(Into::into);
                let files: Vec<_> = templedb_db::list_files(&store, &slug, &prefix)?
                    .into_iter()
                    .filter(|f| keep.is_none_or(|k| k.keeps(f.edit_mode.as_deref())))
                    .collect();
                for f in &files {
                    if long {
                        // `{:>6}`, not `{:>7}`: Python's width is 6 and
                        // this printed one space wider on every row of
                        // every `-l` listing. The `edit_mode` column was
                        // missing outright — NULL renders as the word
                        // `immutable`, which is what the column means.
                        println!(
                            "{:>6} loc  {:<13}  {}",
                            f.lines,
                            f.edit_mode.as_deref().unwrap_or("immutable"),
                            f.path
                        );
                    } else {
                        println!("{}", f.path);
                    }
                }
                eprintln!("\n{} file(s)", files.len());
            }
            FileCmd::Retype {
                project,
                from_type,
                apply,
            } if !apply => {
                // Fuzzy, because Python's is and because this writes
                // nothing. `resolve_project_row` reports ambiguity the
                // way the Python matcher does and bails otherwise,
                // which lands on exit 1 — Python's
                // `Project '{x}' not found` is a bare `return 1` too.
                let project_id = match &project {
                    Some(pattern) => Some(resolve_project_row(&store, pattern)?.id),
                    None => None,
                };
                let filter = templedb_db::RetypeFilter {
                    project_id,
                    from_type: from_type.as_deref(),
                };
                let proposal = templedb_db::propose_retype(&store, &filter)?;
                for line in templedb_db::render_retype(&proposal) {
                    println!("{line}");
                }
                // Python prints this only when there were changes: the
                // `not changes` branch returns before reaching it. Not
                // folded into the renderer, because `--apply` replaces
                // this line rather than following it.
                if !proposal.changes.is_empty() {
                    println!();
                    println!("{}", templedb_db::DRY_RUN_NOTICE);
                }
            }
            FileCmd::Retype {
                project,
                from_type,
                apply: _,
            } => {
                let clock = templedb_db::Clock::from_env()?;
                let mut writer = templedb_db::PgWriter::open()?;
                let mut tx = writer.transaction()?;
                // **The exact slug, where the dry form two arms up is
                // fuzzy.** Not a tightening on principle: the proposal
                // below is read from the write target, and resolving a
                // pattern against `store` — which is the parity mirror
                // or the live SQLite file — would score a name against
                // one database and update rows in another. The same
                // forcing `intent create` recorded, and the first
                // command here where both resolutions are visible side
                // by side. `None` still means every project, which is
                // Python's `nargs='?'`.
                let project_id = match &project {
                    Some(slug) => Some(templedb_db::resolve_project_exact(&mut tx, slug)?),
                    None => None,
                };
                let filter = templedb_db::RetypeFilter {
                    project_id,
                    from_type: from_type.as_deref(),
                };
                // Read inside the transaction, so the rows the report
                // names are the rows the UPDATEs touch. See
                // `propose_in_tx`.
                let proposal = templedb_db::propose_retype_in_tx(&mut tx, &filter)?;
                let applied = if proposal.changes.is_empty() {
                    // Python returns 0 from the `not changes` branch
                    // *before* its apply loop, so `--apply` with
                    // nothing to do prints only the no-changes line and
                    // never `Re-typed 0 file(s).`
                    None
                } else {
                    Some(templedb_db::apply_retype(
                        &mut tx,
                        &clock,
                        &proposal.changes,
                    )?)
                };
                tx.commit()?;

                // Printed after the commit and in Python's order, which
                // are two separate claims. The order is Python's: the
                // report, a blank line, then the trailing line. The
                // *timing* is this port's — Python prints the report
                // before writing and leaves it on stdout when a write
                // fails, where this rolls back and prints nothing. A
                // report describing rows that were not re-typed is
                // worse than no report.
                for line in templedb_db::render_retype(&proposal) {
                    println!("{line}");
                }
                if let Some(applied) = applied {
                    println!();
                    println!("{}", templedb_db::retyped_line(applied.written));
                    // The created types go to stderr, where this port
                    // already puts everything Python does not print.
                    // Worth saying: a `file_types` row minted here
                    // carries the category `uncategorized`, which
                    // nothing else in the live table uses, and a human
                    // is the only thing that can give it a real one.
                    for (name, id) in &applied.created {
                        eprintln!(
                            "  registered file type {name:?} as id {id} in category {:?}",
                            templedb_db::AUTO_CATEGORY
                        );
                    }
                }
            }
            FileCmd::Where { project, path } => {
                // Python resolves the project first and exits **2** if
                // it does not match — not 1. That is the one place in
                // the port where a fuzzy-resolution failure is not
                // `USAGE`, so it cannot go through `resolve_project`,
                // whose error carries 1. `where`'s docstring says "2 if
                // the DB has no current row for the path" and its code
                // returns 2 for the unresolved project as well, which
                // is a conflation rather than a documented choice —
                // reproduced, because a script branching on 2 sees both.
                //
                // Ambiguity collapses into the same 2, because
                // `fuzzy_match_project` returns `None` for it and
                // `where` cannot tell the two apart. Python prints its
                // candidate list on *stdout* before that and this port
                // writes its own on stderr, which is the stderr gap the
                // README already records for every other command — it
                // only becomes visible here for a pattern matching more
                // than one project, which no sweep row uses.
                // The whole row rather than the slug: resolution needs
                // the project id, and Python's `SyncManager(slug)`
                // re-reads `id` and `repo_url` for the same reason.
                let found = match templedb_db::match_project(&store, &project)? {
                    ProjectLookup::Found(p) => p,
                    ProjectLookup::NotFound => {
                        eprintln!("Project '{project}' not found");
                        return Ok(templedb_db::NOT_FOUND);
                    }
                    ProjectLookup::Ambiguous(_) => {
                        // Delegated so the ● / ○ listing stays in one
                        // place; only the status differs here.
                        let e = resolve_project(&store, &project).unwrap_err();
                        eprintln!("Error: {e:#}");
                        return Ok(templedb_db::NOT_FOUND);
                    }
                };
                let slug = found.slug.clone();

                // `HOME` rather than a home-directory crate: Python
                // builds every probe from `Path.home()`, and the two
                // must agree about what home is or they probe different
                // trees and report drift that is not there.
                let home = std::env::var("HOME").context("HOME is not set")?;
                let home = std::path::Path::new(&home);

                let db_hash = templedb_db::current_hash(&store, &slug, &path)?;

                // Resolve both mirror roots from the `checkouts` table,
                // which is what Python does and what the hardcoded
                // paths this replaces got wrong in both directions —
                // see `where_view`'s decision 1.
                //
                // Resolved ONCE per purpose and with the row list read
                // once, which is also Python's instruction to its own
                // callers ("Resolve ONCE per command through this").
                // Here the reason is weaker but real: `active` is a
                // query and `is_dir` is a `stat` per row, and the two
                // purposes share both.
                let rows = templedb_db::active_checkouts(&store, found.id)?;
                let session =
                    templedb_db::current_checkout_session(&store, &|k| std::env::var(k).ok())?;
                let owners: Vec<i64> = rows.iter().filter_map(|c| c.session_id).collect();
                let live = templedb_db::live_sessions(&store, &owners)?;
                let repo_url = templedb_db::repo_url(&store, found.id)?;
                let is_dir = |p: &str| std::path::Path::new(p).is_dir();
                let is_live = |s: i64| live.contains(&s);
                let root = |purpose| {
                    templedb_db::checkout_root(
                        &rows,
                        repo_url.as_deref(),
                        purpose,
                        session,
                        &is_dir,
                        &is_live,
                    )
                };
                let build_root = root(templedb_db::Purpose::Build);
                let edit_root = root(templedb_db::Purpose::Edit);

                let mut mirrors = where_view::templedb_mirrors(
                    home,
                    &slug,
                    &path,
                    build_root.as_deref(),
                    edit_root.as_deref(),
                );
                mirrors.extend(where_view::overlay_mirrors(home, &path));

                // Probed only when there is something to compare
                // against: Python returns before the probe loop when
                // the DB has no current row, so an absent file never
                // gets its mirrors hashed.
                let probed: Vec<_> = match db_hash.as_deref() {
                    None => Vec::new(),
                    Some(h) => mirrors
                        .iter()
                        .filter_map(|m| where_view::probe(m, h).map(|f| (m.label.clone(), f)))
                        .collect(),
                };

                let (lines, code) = where_view::render(&slug, &path, db_hash.as_deref(), &probed);
                for l in &lines {
                    println!("{l}");
                }
                return Ok(code);
            }
        },
        Command::Entity { command } => match command {
            EntityCmd::Explore { entity } => {
                let (kind, eref) = split_entity(&entity)?;
                let e = templedb_db::explore(&store, kind, eref)?;
                println!("● {kind}/{eref}");
                println!(
                    "  label:            {}",
                    e.label.as_deref().unwrap_or("(none)")
                );
                println!("  source_authority: {}", e.source_authority);
                println!("  observed_at:      {}", e.observed_at);
                // Empty sections are omitted rather than printed as
                // "(0)", matching the Python command this replaces.
                if !e.outbound.is_empty() {
                    println!();
                    println!("  outbound ({}):", e.outbound.len());
                    for edge in &e.outbound {
                        println!(
                            "    -[{}]→ {}{}",
                            edge.relkind,
                            edge.peer_address(),
                            label_suffix(edge.peer_label.as_deref())
                        );
                    }
                }
                if !e.inbound.is_empty() {
                    println!();
                    println!("  inbound ({}):", e.inbound.len());
                    for edge in &e.inbound {
                        println!(
                            "    {}{} -[{}]→",
                            edge.peer_address(),
                            label_suffix(edge.peer_label.as_deref()),
                            edge.relkind
                        );
                    }
                }
            }
            EntityCmd::Trace {
                entity,
                depth,
                direction,
                via,
                limit,
            } => {
                let (kind, eref) = split_entity(&entity)?;
                let via = parse_via(via.as_deref());
                let traced =
                    templedb_db::trace(&store, kind, eref, depth, direction.into(), &via, limit)?;
                let hits = &traced.hits;
                println!("● {kind}/{eref}");
                for hit in hits {
                    let arrow = match hit.edge.direction {
                        Direction::In => format!("←[{}]─", hit.edge.relkind),
                        // `Both` is a traversal mode, never an edge's
                        // own direction; `fetch_edges` always tags a row
                        // with the end it came from.
                        _ => format!("─[{}]→", hit.edge.relkind),
                    };
                    println!(
                        "{}{arrow} {}{}",
                        "  ".repeat(hit.depth),
                        hit.edge.peer_address(),
                        label_suffix(hit.edge.peer_label.as_deref())
                    );
                }
                if hits.is_empty() {
                    eprintln!("no edges within depth {depth}");
                }
                // Say so when the cap bit. A capped list that looks
                // complete is the defect that made `entity paths`
                // report "no path" across an existing edge; the cap
                // itself is fine here, because in `trace` the fan-out
                // *is* the output.
                if traced.truncated {
                    println!();
                    println!(
                        "  (fan-out capped at {limit} per node and direction; \
                         some edges not shown — raise with --limit N)"
                    );
                }
            }
            EntityCmd::Search { query, kind, limit } => {
                let hits = templedb_db::search_entities(&store, &query, kind.as_deref(), limit)?;
                if hits.is_empty() {
                    // On stdout, exit 0: "nothing matched" is an answer.
                    let in_kind = kind.map_or_else(String::new, |k| format!(" in kind={k}"));
                    println!("(no entities match {}{in_kind})", py_repr(&query));
                    return Ok(0);
                }
                for h in &hits {
                    // Column widths, and the trailing spaces a short
                    // source_authority leaves behind when there is no
                    // label, are the Python format string's — this is
                    // diffed, not eyeballed.
                    println!(
                        "  {:<14} {:<50} {:<12}{}",
                        h.kind,
                        h.external_ref.as_deref().unwrap_or("(none)"),
                        h.source_authority,
                        label_suffix(h.label.as_deref())
                    );
                }
            }
            EntityCmd::Paths {
                from,
                to,
                max_depth,
                direction,
                via,
            } => {
                let (from_kind, from_ref) = split_entity(&from)?;
                let (to_kind, to_ref) = split_entity(&to)?;
                let via = parse_via(via.as_deref());
                let found = templedb_db::shortest_path(
                    &store,
                    (from_kind, from_ref),
                    (to_kind, to_ref),
                    max_depth,
                    direction.into(),
                    &via,
                )?;
                match found {
                    templedb_db::PathResult::SameEntity => {
                        println!("● {from_kind}/{from_ref}  (source == target)");
                    }
                    templedb_db::PathResult::NoPath => {
                        println!(
                            "(no path within depth {max_depth} between \
                             {from_kind}/{from_ref} and {to_kind}/{to_ref})"
                        );
                        return Ok(templedb_db::NO_PATH);
                    }
                    templedb_db::PathResult::Found { source_label, hops } => {
                        println!(
                            "● {from_kind}/{from_ref}{}",
                            label_suffix(source_label.as_deref())
                        );
                        for (i, hop) in hops.iter().enumerate() {
                            // A bare `→`/`←` here, not the `─[kind]→`
                            // box-drawing `trace` uses: the two commands
                            // format arrows differently and this one is
                            // `trace`'s simpler form.
                            let arrow = match hop.direction {
                                Direction::In => '←',
                                _ => '→',
                            };
                            println!(
                                "{}{arrow}[{}] {}{}",
                                "  ".repeat(i + 1),
                                hop.relkind,
                                hop.peer_address(),
                                label_suffix(hop.peer_label.as_deref())
                            );
                        }
                        println!();
                        println!("  Path length: {} hops", hops.len());
                    }
                }
            }
            EntityCmd::Stats => {
                // Python's layout, which this command did not previously
                // reproduce: a `kind: total` line, then the kinds
                // indented two spaces and padded to 20 with the count
                // unpadded after one space. The old form right-aligned
                // the counts in a wider column and added a `TOTAL` row,
                // which reads better and is not what the other binary
                // prints.
                let stats = templedb_db::entity_stats(&store)?;
                let section = |head: &str, total: i64, rows: &[(String, i64)]| {
                    println!("{head}{total}");
                    for (kind, n) in rows {
                        println!("  {kind:<20} {n}");
                    }
                };
                section("entities:  ", stats.entity_total(), &stats.entities);
                println!();
                // The second section was missing entirely. The counts
                // the command did print all agreed with Python; the
                // nineteen relation kinds were simply absent.
                section("relations: ", stats.relation_total(), &stats.relations);
            }
            EntityCmd::DeadImports { slug, limit } => {
                // Not fuzzy-resolved, unlike every other project
                // argument: this one is matched as a prefix of
                // `external_ref` rather than looked up in `projects`,
                // and the Python command takes it raw too. Resolving it
                // here would make `--slug` accept names that the filter
                // then cannot match.
                let hits = templedb_db::dead_imports(&store, slug.as_deref(), limit)?;
                if hits.is_empty() {
                    let scope = slug.map_or(String::new(), |s| format!(" for '{s}'"));
                    println!("No candidate dead imports found{scope}.");
                    return Ok(0);
                }
                println!("Found {} candidate dead import(s):", hits.len());
                println!();
                // Grouped under the importing file, which is only
                // correct because the query orders by `from_ref` — the
                // run of rows per source file is contiguous.
                let mut current = None;
                for h in &hits {
                    if current.as_deref() != Some(h.from_ref.as_str()) {
                        println!("● {}", h.from_ref);
                        current = Some(h.from_ref.clone());
                    }
                    println!("    imports (no call resolved) → {}", h.to_ref);
                }
                println!();
                println!("Note: side-effect imports (plugin/monkeypatch) may be legit.");
            }
            EntityCmd::Observations { entity, limit } => {
                let (kind, eref) = split_entity(&entity)?;
                let rows = templedb_db::observations(&store, kind, eref, limit)?;
                if rows.is_empty() {
                    println!("(no archived observations for {kind}/{eref})");
                    println!(
                        "  This means the entity hasn't been mutated since \
                         migration 097 landed, or doesn't exist."
                    );
                    return Ok(0);
                }
                println!("Observation history for {kind}/{eref}:");
                for r in &rows {
                    // Python renders the before/after with `!r`, so a
                    // present value prints single-quoted and a NULL
                    // prints as the bare word `None`. Reproduced rather
                    // than improved: these lines are diffed against it.
                    let mut line = format!("  #{:<5} {}", r.id, r.observed_at);
                    if r.label_changed() {
                        line.push_str(&format!(
                            " label: {} → {}",
                            py_repr_opt(r.prior_label.as_deref()),
                            py_repr_opt(r.label.as_deref())
                        ));
                    }
                    if r.authority_changed() {
                        line.push_str(&format!(
                            " authority: {} → {}",
                            py_repr_opt(r.prior_source_authority.as_deref()),
                            py_repr_opt(r.source_authority.as_deref())
                        ));
                    }
                    println!("{line}");
                }
            }
        },
        Command::Search { command } => match command {
            SearchCmd::Content {
                pattern,
                project,
                limit,
            } => {
                let project = search_project(project);
                let (hits, dropped) =
                    templedb_db::search_content(&store, &pattern, project.as_deref(), limit)?;
                if hits.is_empty() {
                    eprintln!("no files containing {pattern:?}");
                    return Ok(0);
                }
                for h in &hits {
                    println!("{}  {}", h.project, h.path);
                    // Snippets are one line so output stays greppable.
                    println!("    {}", h.snippet.replace('\n', " "));
                }
                eprintln!("\n{} hit(s)", hits.len());
                // A search that read only part of the corpus must say
                // so. Presenting a truncated ranking as a complete one
                // is the same failure as the fan-out cap in `entity
                // paths`: it turns "no match" into a wrong answer with
                // nothing in the output to question.
                if dropped > 0 {
                    eprintln!(
                        "warning: {dropped} further candidate file(s) were not read or ranked"
                    );
                }
            }
            SearchCmd::Files { pattern, project } => {
                let project = search_project(project);
                let (hits, truncated) =
                    templedb_db::search_files(&store, &pattern, project.as_deref())?;
                if hits.is_empty() {
                    println!("No files found matching '{pattern}'");
                    return Ok(0);
                }
                // Python runs two queries with two column lists; the
                // difference is only which columns are printed, so this
                // is one query and two projections. `lines_of_code` is
                // selected and discarded in the unfiltered form — the
                // fifth select-and-discard in this port, and the first
                // where the discarded column is printed by the *other*
                // form of the same command.
                let (columns, rows): (&[&str], Vec<Vec<String>>) = if project.is_some() {
                    (
                        &["file_path", "type_name", "lines_of_code"],
                        hits.iter()
                            .map(|h| {
                                vec![
                                    h.path.clone(),
                                    h.type_name.clone(),
                                    table::py_str_opt_i64(h.lines_of_code),
                                ]
                            })
                            .collect(),
                    )
                } else {
                    (
                        &["project_slug", "file_path", "type_name"],
                        hits.iter()
                            .map(|h| vec![h.project.clone(), h.path.clone(), h.type_name.clone()])
                            .collect(),
                    )
                };
                println!(
                    "{}",
                    table::format_table(
                        &rows,
                        columns,
                        &format!("Files matching '{pattern}' ({} results)", hits.len()),
                    )
                );
                // Python prints `(100 results)` and nothing else when
                // the cap bites, which reads as "there are a hundred".
                // Saying so on stderr keeps stdout identical and is the
                // same call `search content` makes about its own
                // candidate cap.
                if truncated {
                    eprintln!(
                        "warning: more files match; the list is capped at {} as Python's is",
                        hits.len()
                    );
                }
            }
        },
        Command::Source { command } => match command {
            SourceCmd::Snapshot {
                project,
                file_path,
                rev,
                meta,
            } => {
                let slug = resolve_project(&store, &project)?;
                let snap = templedb_db::snapshot(&store, &slug, &file_path, rev.as_deref())?;
                if meta {
                    println!("project:           {}", snap.project_slug);
                    println!("path:              {}", snap.file_path);
                    println!("revision:          {}", snap.revision);
                    // All three are nullable and all three are reachable
                    // from live data: a `change_type = 'deleted'` row
                    // has no hash, no size and no line count. Python
                    // interpolates them raw, so each prints `None`.
                    println!(
                        "content_hash:      {}",
                        py_str_opt(snap.content_hash.as_deref())
                    );
                    println!(
                        "size:              {} bytes",
                        py_str_opt(snap.file_size_bytes)
                    );
                    println!("lines:             {}", py_str_opt(snap.line_count));
                    println!("observed_at:       {}", snap.observed_at);
                    println!("source_authority:  {}", snap.source_authority);
                    return Ok(0);
                }
                // Content goes to stdout as bytes. A snapshot can be a
                // PNG, and `println!` would both mangle it and append a
                // newline the stored blob does not have.
                let mut out = std::io::stdout().lock();
                match templedb_db::snapshot_body(&store, &snap)? {
                    SnapshotBody::Text(t) => out.write_all(t.as_bytes())?,
                    SnapshotBody::Binary(b) => out.write_all(&b)?,
                }
                out.flush()?;
            }
            SourceCmd::Revisions { project, file_path } => {
                let slug = resolve_project(&store, &project)?;
                let revs = templedb_db::revisions(&store, &slug, &file_path)?;
                println!("{slug}/{file_path}");
                println!("{} snapshot(s), newest first:", revs.len());
                println!();
                for r in &revs {
                    println!("{}", revision_line(r));
                }
            }
        },
        Command::Vcs { command } => match command {
            VcsCmd::Log {
                project,
                n,
                branch,
                all_sessions,
                published,
                // Accepted and intentionally unread, as Python's is:
                // the session view is the default on both sides, so the
                // flag names what happens anyway. Bound rather than
                // matched with `..` so that adding a fourth view cannot
                // quietly leave this one unhandled.
                session: _,
            } => {
                let p = resolve_project_row(&store, &project)?;
                // Before the queries, and at the edge: the identity is
                // an argument from here down, exactly as the clock is.
                // `None` for the pin because `vcs log` has no
                // `--session <id>` — Python's is a boolean no-op on this
                // command, and the `ID|NAME` form lives on the staging
                // commands.
                let session = templedb_db::resolve_session(store.as_ref(), None)?;
                if let Some(name) = templedb_db::ignored_name(session) {
                    eprintln!(
                        "warning: {} is set to {name:?} and this port does not resolve a \
                         session by name, so the view below may differ from Python's. \
                         Set {} to an id to pin one.",
                        templedb_db::SESSION_NAME_ENV,
                        templedb_db::SESSION_ID_ENV
                    );
                }
                let visibility = match (all_sessions, published, session) {
                    (true, _, _) => templedb_db::Visibility::All,
                    // `--published` is the only way to ask for the
                    // narrow view once a session resolves.
                    (_, true, _) => templedb_db::Visibility::Published,
                    (_, _, Some(s)) => templedb_db::Visibility::Session(s),
                    // Python invents a session here. Its view is then
                    // the published set anyway — a fresh session owns
                    // nothing — so the rows agree and only the header
                    // label differs.
                    (_, _, None) => templedb_db::Visibility::Published,
                };
                let commits =
                    templedb_db::commit_log(&store, p.id, branch.as_deref(), visibility, n)?;

                println!();
                println!("Commit log for {} [{}]", p.slug, visibility.label());
                // The advisory, which Python prints only under the
                // published view and only when the count is non-zero.
                // It needs a session, and when none resolved there is
                // nothing to count: Python would have created one, and a
                // session created a moment ago owns no commits, so the
                // line is absent on both sides for the same reason.
                if visibility == templedb_db::Visibility::Published {
                    if let Some(s) = session {
                        let pending = templedb_db::pending_in_session(store.as_ref(), p.id, s)?;
                        if pending > 0 {
                            println!(
                                "  * {pending} pending commit(s) in your session \
                                 — re-run with --session to include, or `templedb publish` \
                                 to fast-forward onto shared HEAD."
                            );
                        }
                    }
                }
                println!();
                if commits.is_empty() {
                    println!("No commits found");
                    return Ok(0);
                }
                for c in &commits {
                    // Python appends this marker from `session_id`
                    // alone; under `--all-sessions` it is how another
                    // session's commits are distinguishable.
                    let marker = if c.session_id.is_some() {
                        " (unpublished)"
                    } else {
                        ""
                    };
                    println!("commit {}{marker}", c.commit_hash);
                    println!("Branch: {}", c.branch_name);
                    println!("Author: {}", c.author);
                    println!("Date:   {}", c.commit_timestamp);
                    println!();
                    println!("    {}", c.commit_message);
                    println!();
                }
            }
            VcsCmd::CommitStaged {
                project,
                message,
                message_file,
                branch,
                author,
                session: pin,
            } => {
                // The message first, before anything is opened: `-F -`
                // reads stdin, and a refusal on it must not leave a
                // connection or a transaction waiting. Same ordering
                // `file set` uses for its content.
                let message = resolve_commit_message(message.as_deref(), message_file.as_deref())?;

                let mut writer = templedb_db::PgWriter::open()?;
                let clock = templedb_db::Clock::from_env()?;
                let author = commit_author(author.as_deref());
                let mut tx = writer.transaction()?;
                // Against the write target, inside the write
                // transaction, for the reason `file set`'s is: the
                // reader and the writer point at different databases,
                // and a liveness claim about the wrong server is a
                // nasty bug.
                let session = templedb_db::resolve_session_tx(&mut tx, pin.as_deref())?;
                let Some(session) = session else {
                    // The documented cost of *resolve never, accept
                    // always*. Python would guess from the process tree
                    // and create a row rather than refuse.
                    let scattered = match templedb_db::ignored_name(None) {
                        Some(name) => format!(
                            "\n{} is set to {name:?}, which this port does not resolve — \
                             the name path creates the session when none matches. Pass the \
                             id instead.",
                            templedb_db::SESSION_NAME_ENV
                        ),
                        None => String::new(),
                    };
                    anyhow::bail!(
                        "`vcs commit-staged` needs an explicit session: set {} or pass \
                         --session <id>.\n\
                         Staged rows belong to a session, so there is nothing to commit \
                         without one. This port will not guess — Python resolves through \
                         the process tree and creates a row when that fails.\n\
                         Pick a live id from `templedb vcs session list --active`.{scattered}",
                        templedb_db::SESSION_ID_ENV
                    );
                };
                let project_id = templedb_db::resolve_project_exact(&mut tx, &project)?;
                let outcome = templedb_db::commit_staged(
                    &mut tx,
                    &clock,
                    project_id,
                    &project,
                    &templedb_db::CommitOptions {
                        message: &message,
                        author: &author,
                        branch: branch.as_deref(),
                        session,
                    },
                );
                // `?` before the commit, as `file set` does: on the
                // error path `tx` drops un-committed and `postgres`
                // rolls it back. Every refusal in this command —
                // HEAD_RACE, guard 3, a missing blob — has to leave
                // nothing behind, and the ordering here is what makes
                // that true rather than hoped.
                let outcome = outcome?;
                tx.commit()?;

                // stdout is the commit id and nothing else, so a script
                // can chain on it — the same division `file set` and
                // `file ls` use. Python prints seven labelled lines;
                // this is not a diffable command, so the stdout
                // contract is chosen for callers rather than copied.
                println!("{}", outcome.hash);
                let mut notes = vec![format!("{} file(s)", outcome.files)];
                if outcome.deletions > 0 {
                    notes.push(format!("{} deleted", outcome.deletions));
                }
                notes.push(match outcome.previous_head {
                    Some(h) => format!("parent #{h}"),
                    None => "root commit".to_string(),
                });
                if outcome.reaped > 0 {
                    notes.push(format!("{} orphan(s) reaped", outcome.reaped));
                }
                eprintln!(
                    "{project} [{}] #{}: {}",
                    outcome.branch_name,
                    outcome.commit_id,
                    notes.join(", ")
                );
                if outcome.other_sessions_staged > 0 {
                    // Python prints this too, and it is the footgun
                    // worth repeating: an agent that stages in one tool
                    // call and commits in another is in two sessions.
                    eprintln!(
                        "  note: {} file(s) staged in other sessions were not included",
                        outcome.other_sessions_staged
                    );
                }
            }
            VcsCmd::Branch { project } => {
                let p = resolve_project_row(&store, &project)?;
                let branches = templedb_db::branches(&store, p.id)?;
                if branches.is_empty() {
                    println!("No branches found");
                    return Ok(0);
                }
                for b in &branches {
                    let marker = if b.is_active { "* " } else { "  " };
                    let default_tag = if b.is_default { " (default)" } else { "" };
                    // Python appends the head message only when it is
                    // truthy, so an empty message renders as nothing
                    // rather than a bare dash.
                    let msg = match b.last_message.as_deref() {
                        Some(m) if !m.is_empty() => format!(" - {m}"),
                        _ => String::new(),
                    };
                    println!(
                        "{marker}{}{default_tag}  [{} commits]{msg}",
                        b.branch_name, b.commit_count
                    );
                }
            }
            VcsCmd::Diff {
                project,
                file,
                commit1,
                commit2,
                side_by_side,
                no_color,
                staged,
                session,
            } => {
                let p = resolve_project_row(&store, &project)?;

                // Python's `if session_filter`, so an empty `--session`
                // is *absent* in both places it is consulted: it does
                // not scope the staged view and it does not trip the
                // refusal below. `--session ''` is a shell accident
                // rather than a request, and upstream treats it as one.
                let session = truthy(session.as_deref());

                // `--session` scopes the staged view and nothing else,
                // and saying so beats ignoring it: the flag reads like
                // it would filter a commit-range diff too, and a quiet
                // no-op there would have you believing you reviewed one
                // session's work. Python's position for this check is
                // exactly here — after `--staged` is dispatched and
                // *before* the no-file working-set form — so
                // `vcs diff <proj> --session x`, which names no file, is
                // refused rather than silently diffing everything.
                if !staged {
                    if let Some(s) = session {
                        eprintln!("--session only applies with --staged");
                        eprintln!("Use: templedb-rs vcs diff {project} --staged --session {s}");
                        return Ok(1);
                    }
                }

                // The two working-set forms come next, because both
                // short-circuit before the file is resolved — Python
                // checks `--staged` before touching `args.file`, and
                // then treats a missing file as "the whole working
                // set" rather than as an error.
                if staged || file.is_none() {
                    // The branch comes before the session, which is
                    // `_diff_staged`'s own order and is visible: on a
                    // project with no active and no default branch, a
                    // `--session` naming nothing still reports the
                    // branch and never runs the lookup.
                    let Some(branch_id) = templedb_db::active_branch(store.as_ref(), p.id)? else {
                        eprintln!("No active branch found");
                        return Ok(1);
                    };
                    return if staged {
                        // The typed value is carried beside the
                        // resolved id because the header prints both —
                        // `(session <what you typed>, id <what it
                        // resolved to>)`, which is how `--session
                        // <name>` tells you which row it picked.
                        let scope = match session {
                            Some(s) => {
                                let id = templedb_db::resolve_session_strict(store.as_ref(), s)?;
                                Some((s, id))
                            }
                            None => None,
                        };
                        diff_staged(store.as_ref(), &p, branch_id, scope, side_by_side, no_color)
                    } else {
                        diff_working(store.as_ref(), &p, branch_id, side_by_side, no_color)
                    };
                }
                let file = file.expect("the None case returned above");

                let f = match templedb_db::match_file(&store, p.id, &file)? {
                    templedb_db::FileLookup::Found(f) => f,
                    templedb_db::FileLookup::NotFound => {
                        eprintln!("No file matches '{file}'");
                        eprintln!("Use: templedb-rs file ls {project} to see available files");
                        return Ok(1);
                    }
                    templedb_db::FileLookup::Ambiguous(list) => {
                        eprintln!("Multiple files match '{file}':");
                        for (path, score) in &list {
                            // ● above 0.8, ○ below — Python's threshold.
                            let marker = if *score > 0.8 { '●' } else { '○' };
                            eprintln!("  {marker} {path}");
                        }
                        eprintln!("Please specify exact file name");
                        return Ok(1);
                    }
                };

                // Which pair of texts to compare, and what to label
                // them. The three arms are Python's three forms.
                let (old, new, label1, label2) = match (&commit1, &commit2) {
                    (Some(c1), Some(c2)) => {
                        let a = templedb_db::content_at_commit(&store, p.id, &f.file_path, c1)?;
                        let b = templedb_db::content_at_commit(&store, p.id, &f.file_path, c2)?;
                        (a.content, b.content, a.label, b.label)
                    }
                    (Some(c1), None) => {
                        let a = templedb_db::content_at_commit(&store, p.id, &f.file_path, c1)?;
                        let b = templedb_db::current_content(&store, f.id)?;
                        // Python's early exit, before the None checks
                        // below: identical content prints a pointer at
                        // `vcs show` rather than an empty diff. The
                        // unbalanced parentheses are Python's too.
                        if let (Some(x), Some(y)) = (&a.content, &b) {
                            if x == y {
                                let short: String = c1.chars().take(8).collect();
                                println!("No differences");
                                println!("  ({short}'s content matches the current worktree.");
                                println!("   To see what {short} itself changed, use:");
                                println!("     templedb vcs show {project} {c1})");
                                return Ok(0);
                            }
                        }
                        (a.content, b, a.label, "current".to_string())
                    }
                    // `commit2` without `commit1` is unreachable:
                    // clap fills positionals in order.
                    (None, _) => {
                        let versions = templedb_db::content_versions(&store, f.id)?;
                        if versions.len() < 2 {
                            println!("Only one version exists, no diff available");
                            return Ok(0);
                        }
                        let (newer, older) = (&versions[0], &versions[1]);
                        (
                            templedb_db::version_text(&store, older)?,
                            templedb_db::version_text(&store, newer)?,
                            format!("version {}", older.version),
                            format!("version {} (current)", newer.version),
                        )
                    }
                };

                // Absent content is an error here, where `vcs show`
                // coerces it to empty. Both messages go to stderr, so
                // stdout stays comparable either way.
                let (Some(old), Some(new)) = (old, new) else {
                    eprintln!("Could not retrieve old version");
                    eprintln!("The content may have been deleted or corrupted");
                    return Ok(1);
                };

                let (old_lines, new_lines) =
                    (templedb_db::splitlines(&old), templedb_db::splitlines(&new));
                // Same labels and same `n` either way — Python switches
                // only the renderer, and the two take identical
                // arguments because they consume the same grouped
                // opcodes.
                let render = if side_by_side {
                    templedb_db::context_diff
                } else {
                    templedb_db::unified_diff
                };
                let diff = render(
                    &old_lines,
                    &new_lines,
                    &format!("{} ({label1})", f.file_path),
                    &format!("{} ({label2})", f.file_path),
                    3,
                );
                if diff.is_empty() {
                    println!("No differences");
                } else {
                    for line in &diff {
                        println!("{}", colorize_diff_line(line, !no_color));
                    }
                }
            }
            VcsCmd::Show {
                project,
                commit,
                no_diff,
                no_color,
            } => {
                let color = !no_color;
                let p = resolve_project_row(&store, &project)?;
                let Some((d, files)) = templedb_db::commit_detail(&store, p.id, &commit)? else {
                    eprintln!("Commit not found: {commit}");
                    eprintln!("Use: templedb-rs vcs log {project} to see available commits");
                    return Ok(1);
                };

                println!("commit {}", d.commit_hash);
                println!("Branch: {}", d.branch_name);
                println!("Author: {}", d.author);
                println!("Date:   {}", d.commit_timestamp);
                println!();
                println!("    {}", d.commit_message);
                println!();

                if !files.is_empty() {
                    println!("Changed files ({}):", files.len());
                    for f in &files {
                        println!(
                            "  {} {:<10} {} {}",
                            f.marker(),
                            f.change_type,
                            f.file_path,
                            f.size_info()
                        );
                    }
                }

                // Diff against the first parent, which is `git show`'s
                // semantics and Python's. A root commit has no parent
                // and is diffed against the empty string, so every line
                // reads as an addition.
                if !files.is_empty() && !no_diff {
                    use templedb_db::BlobKind;
                    let parent = templedb_db::parent_hash(&store, d.id)?;
                    for f in &files {
                        // `vcs show` discards the labels and builds its
                        // own `a/path (hash)` pair. It coerces absent
                        // content to the empty string, but only after
                        // the two checks below — without them "nothing
                        // changed", "it is binary" and "the bytes are
                        // gone" all printed `No differences`, which is
                        // right for one of the three. `vcs diff` treats
                        // the same absence as an error instead. Both are
                        // Python's.
                        let new = templedb_db::content_at_commit(
                            &store,
                            p.id,
                            &f.file_path,
                            &d.commit_hash,
                        )?;
                        // A root commit's old side is empty *text*, not
                        // absent content — so it diffs as a whole-file
                        // addition rather than tripping either check.
                        let old = match &parent {
                            Some(h) => {
                                templedb_db::content_at_commit(&store, p.id, &f.file_path, h)?
                            }
                            None => templedb_db::CommitContent {
                                content: Some(String::new()),
                                label: String::new(),
                                kind: BlobKind::Text,
                            },
                        };

                        let kinds = [old.kind, new.kind];
                        if kinds.contains(&BlobKind::Binary) {
                            println!();
                            println!("  {}: binary file, no textual diff", f.file_path);
                            continue;
                        }
                        // The second disjunct is Python's and is not
                        // redundant: two `NotFound` sides are neither
                        // missing nor binary, and would otherwise reach
                        // the diff as empty-against-empty and print
                        // `No differences`.
                        if kinds.contains(&BlobKind::Missing)
                            || (old.content.is_none() && new.content.is_none())
                        {
                            println!();
                            println!(
                                "  {}: content not stored for this revision \
                                 (hash present, blob absent) — cannot diff",
                                f.file_path
                            );
                            continue;
                        }

                        let (old, new) = (
                            old.content.unwrap_or_default(),
                            new.content.unwrap_or_default(),
                        );

                        println!();
                        // `∅` for a root commit, matching Python.
                        let parent_label =
                            parent.as_deref().map_or("∅", |h| &h[..8.min(h.len())]);
                        let labels = (
                            format!("a/{} ({})", f.file_path, parent_label),
                            format!(
                                "b/{} ({})",
                                f.file_path,
                                &d.commit_hash[..8.min(d.commit_hash.len())]
                            ),
                        );
                        let (old_lines, new_lines) =
                            (templedb_db::splitlines(&old), templedb_db::splitlines(&new));
                        let diff = templedb_db::unified_diff(
                            &old_lines, &new_lines, &labels.0, &labels.1, 3,
                        );
                        if diff.is_empty() {
                            println!("No differences");
                            continue;
                        }
                        for line in &diff {
                            println!("{}", colorize_diff_line(line, color));
                        }
                    }
                }
            }
        },
        Command::Doctor { command } => match command {
            DoctorCmd::History {
                check,
                violated_only,
                limit,
            } => {
                let runs = templedb_db::check_history(
                    store.as_ref(),
                    &templedb_db::HistoryFilter {
                        check: check.as_deref(),
                        violated_only,
                    },
                    limit,
                )?;
                // Python prints this and returns 0 — an empty table is
                // not an error, it is a database nobody has run
                // `doctor entities` against. Reproduced including the
                // status, because a script distinguishing "no history"
                // from "the query failed" would read the wrong thing
                // from a non-zero exit.
                if runs.is_empty() {
                    println!("{}", templedb_db::NO_HISTORY);
                } else {
                    for r in &runs {
                        println!("{}", templedb_db::render_check_run(r));
                    }
                }
            }
        },
        Command::Intent { command } => match command {
            IntentCmd::Create {
                project,
                file_path,
                content,
                from_file,
                base_rev,
                message,
            } => {
                // The content first, before anything is opened — the
                // order `file set` takes and for its reason: a refusal
                // on stdin must not leave a connection waiting on it.
                //
                // Python's three sources in Python's order:
                // `--content` if it is not None (so `-c ''` counts),
                // then `--from-file`, then stdin when stdin is not a
                // tty. All three are text; there is no binary branch
                // over there and so none here. See `create_intent`.
                let content: String = match (content, from_file) {
                    (Some(c), _) => c,
                    (None, Some(path)) => {
                        // Python's message, which names the path and
                        // the OS error, and exits 1.
                        std::fs::read_to_string(&path)
                            .with_context(|| format!("Could not read {path}"))?
                    }
                    (None, None) => {
                        use std::io::{IsTerminal, Read};
                        if std::io::stdin().is_terminal() {
                            // Python's `if not sys.stdin.isatty()`
                            // guard, which is what keeps an
                            // interactive invocation from hanging on a
                            // read nobody is feeding.
                            anyhow::bail!("Need content via --content, --from-file, or stdin");
                        }
                        let mut buf = Vec::new();
                        std::io::stdin()
                            .read_to_end(&mut buf)
                            .map_err(|e| anyhow::anyhow!("reading stdin: {e}"))?;
                        // Python's `sys.stdin.read()` raises on
                        // undecodable bytes and the CLI turns that into
                        // exit 1 — measured on a copy: "Error: 'utf-8'
                        // codec can't decode byte 0x84 in position 0".
                        // So this refuses too, rather than taking
                        // `file set`'s binary branch: `intent create`
                        // has no `binary_asset` path upstream, and
                        // inventing one would store a blob Python
                        // cannot produce under a hash an unported
                        // `apply` is supposed to read.
                        String::from_utf8(buf).map_err(|e| {
                            anyhow::anyhow!(
                                "stdin is not valid UTF-8: {e}.\n\
                                 `intent create` is text-only in both \
                                 implementations — Python's reads stdin through \
                                 a text decode and exits 1 here too. \
                                 `file set` takes binary content."
                            )
                        })?
                    }
                };
                // Empty content is *accepted*, which is Python's and is
                // the opposite of `file set`'s refusal one command
                // over. Not tidied: an empty proposal is a proposal to
                // truncate, `intent create` records rather than
                // applies, and the two commands disagreeing about an
                // empty pipe is upstream's inconsistency to own. In the
                // README's *Known gaps*.

                let mut writer = templedb_db::PgWriter::open()?;
                let clock = templedb_db::Clock::from_env()?;
                // `TEMPLEDB_AUTHOR`, then `USER`, then NULL — the same
                // chain `file set`'s intent reads, because it is the
                // same column and Python fills it from the same two
                // variables in both paths.
                let author = edit_author();
                let mut tx = writer.transaction()?;
                // No `--session` flag, because Python has none here:
                // the only input is `TEMPLEDB_SESSION_ID`, so the pin
                // is `None` and the resolver reads the variable. It
                // also checks liveness, where Python's `int()` does
                // not — the divergence `record_intent` documents.
                // No `ignored_name` warning, unlike `vcs log`'s, and
                // that is the measured call rather than an omission:
                // `TEMPLEDB_SESSION` changes nothing *on either side*
                // here, because Python's `_current_session_id` reads
                // `TEMPLEDB_SESSION_ID` and stops. The warning exists
                // for the case where ignoring the name makes this port
                // answer differently from Python, and this is not one.
                let session = templedb_db::resolve_session_tx(&mut tx, None)?;
                let project_id = templedb_db::resolve_project_exact(&mut tx, &project)?;
                let created = templedb_db::create_intent(
                    &mut tx,
                    &clock,
                    project_id,
                    &file_path,
                    &content,
                    &templedb_db::CreateOptions {
                        base_rev: base_rev.as_deref(),
                        message: message.as_deref(),
                        author: author.as_deref(),
                        session,
                    },
                )?;
                tx.commit()?;
                // The slug printed is the one the caller typed, where
                // Python prints the one it resolved. Equal by
                // construction: the match is exact, so there is one
                // string.
                for line in templedb_db::created_lines(&created, &project) {
                    println!("{line}");
                }
            }
            IntentCmd::List {
                project,
                session,
                all_statuses,
                limit,
            } => {
                // Python fuzzy-matches `--project` and exits 1 when it
                // does not resolve, so the resolution is the edge's job
                // and the filter takes an id. `resolve_project_row`
                // rather than `resolve_project` because the query
                // filters on `project_id`, not on the slug — the join
                // supplies the slug for printing.
                let project_id = match project {
                    Some(p) => Some(resolve_project_row(store.as_ref(), &p)?.id),
                    None => None,
                };
                let rows = templedb_db::list_intents(
                    store.as_ref(),
                    &templedb_db::IntentFilter {
                        project_id,
                        session_id: session,
                        all_statuses,
                    },
                    limit,
                )?;
                // Python prints this and returns 0. An empty result is
                // the answer to "what is outstanding" on a database
                // where nothing is, which is the healthy state — so a
                // non-zero status here would make the good case look
                // like a failure.
                if rows.is_empty() {
                    println!("{}", templedb_db::NO_INTENTS);
                } else {
                    for r in &rows {
                        println!("{}", templedb_db::render_intent(r));
                    }
                }
            }
            IntentCmd::Show { id } => {
                match templedb_db::show_intent(store.as_ref(), id)? {
                    Some(i) => {
                        for line in templedb_db::render_intent_full(&i) {
                            println!("{line}");
                        }
                    }
                    // Exit 1, not `Coded::not_found`'s 2 — and that is
                    // Python's, measured rather than assumed. The read
                    // commands that return 2 for a missing thing
                    // (`source snapshot`, `entity explore`) all route
                    // through a helper that does; `intent show` is a
                    // bare `logger.error(...); return 1`. Reproducing
                    // the inconsistency is the point of step 12: the
                    // contract is Python's status, not a tidy one.
                    None => anyhow::bail!("Intent #{id} not found"),
                }
            }
            IntentCmd::Apply { id, no_rebase } => {
                // Read and discarded. The refusal it selects is this
                // port's behaviour with or without it, so there is
                // nothing to branch on — and the binding is named
                // rather than `_` because the flag is not inert in
                // Python and a future rebase would branch here.
                let _ = no_rebase;
                let mut writer = templedb_db::PgWriter::open()?;
                let clock = templedb_db::Clock::from_env()?;
                let mut tx = writer.transaction()?;
                match templedb_db::apply_intent(&mut tx, &clock, id)? {
                    Ok(applied) => {
                        tx.commit()?;
                        for line in templedb_db::applied_lines(&applied) {
                            println!("{line}");
                        }
                    }
                    // Every refusal below drops `tx` without
                    // committing, which rolls back the status claim
                    // `apply_intent` made in its first statement. That
                    // is the point of claiming first: the intent is
                    // still `'proposed'` afterwards without a second
                    // statement to put it back.
                    Err(templedb_db::ApplyRefusal::NotFound) => {
                        // Exit 1, which is `intent show`'s and
                        // `intent cancel`'s status for the same miss.
                        anyhow::bail!("Intent #{id} not found");
                    }
                    Err(templedb_db::ApplyRefusal::NotProposed(status)) => {
                        // Exit 2, and the message names the status —
                        // the part that tells "already applied" from
                        // "cancelled".
                        return Err(anyhow::Error::new(templedb_db::Coded::conflict(format!(
                            "Intent #{id} has status '{status}' (only 'proposed' can be applied)"
                        ))));
                    }
                    Err(templedb_db::ApplyRefusal::PathNotRegistered(path)) => {
                        // Exit 3. Python's message points at `file set`
                        // and so does this: `intent create` accepts a
                        // path that is not registered, deliberately on
                        // both sides, so this is where that choice is
                        // paid for.
                        return Err(anyhow::Error::new(templedb_db::Coded::refused(format!(
                            "file_path '{path}' not registered in project — create the file \
                             first via `templedb file set`"
                        ))));
                    }
                    Err(templedb_db::ApplyRefusal::StaleBase {
                        file_path,
                        base,
                        current,
                    }) => {
                        // Exit 4. Python's status and Python's facts;
                        // the wording and the last two lines are this
                        // port's, because the reason differs — over
                        // there this is what `--no-rebase` asked for,
                        // here it is what the command does.
                        return Err(anyhow::Error::new(templedb_db::Coded::stale_base(format!(
                            "Intent #{id} was written against {} but {file_path} now holds \
                             {}; this port refuses a moved base rather than merging onto \
                             it.\n\
                             \x20 Python would three-way merge here, and the engine it uses \
                             is not a three-way merge — measured, it agrees with `git \
                             merge-file --diff3` on 3 of 11 cases and four of its clean \
                             results write content neither side held.\n\
                             \x20 Re-propose against what landed: `templedb-rs file cat \
                             <slug> {file_path}`, then `templedb-rs intent create`.",
                            // Twelve, like Python's `base[:12]` — and
                            // `min` because `base_revision` is
                            // whatever `--base-rev` was given and
                            // nothing validates its length.
                            &base[..12.min(base.len())],
                            &current[..12.min(current.len())],
                        ))));
                    }
                }
            }
            IntentCmd::Cancel { id } => {
                let mut writer = templedb_db::PgWriter::open()?;
                let clock = templedb_db::Clock::from_env()?;
                let mut tx = writer.transaction()?;
                match templedb_db::cancel_intent(&mut tx, &clock, id)? {
                    Ok(()) => {
                        tx.commit()?;
                        println!("{}", templedb_db::cancelled_line(id));
                    }
                    // Both refusals leave the transaction unused rather
                    // than rolled back after a partial write: the CAS
                    // matched nothing, so there is nothing to undo.
                    Err(templedb_db::CancelRefusal::NotFound) => {
                        // Exit 1, which is `intent show`'s status for
                        // the same miss and Python's here too.
                        anyhow::bail!("Intent #{id} not found");
                    }
                    Err(templedb_db::CancelRefusal::NotProposed(status)) => {
                        // Exit 2. Python's, and the message names the
                        // status it found — which is the part a caller
                        // reads to tell "already cancelled" from
                        // "already applied".
                        return Err(anyhow::Error::new(templedb_db::Coded::conflict(format!(
                            "Intent #{id} is '{status}', only 'proposed' intents can be cancelled"
                        ))));
                    }
                }
            }
        },
        Command::State => {
            let state = templedb_db::capture(store.as_ref())?;
            // Fixed-width columns and a zero-padded hex digest, so the
            // output diffs line-for-line and a changed table is one
            // changed line rather than a reflowed block.
            for t in &state.tables {
                println!("{:<22} {:>9} {:032x}", t.table, t.rows, t.digest);
            }
        }
        Command::Drift { project, dir } => {
            // The project row, not just its id: the report names the
            // slug it resolved, because a fuzzy match that picked the
            // wrong project would otherwise print a confident verdict
            // about the wrong database rows.
            let row = resolve_project_row(store.as_ref(), &project)?;
            // No default inside `classify_edit_tree` — it takes the
            // path upstream's callers pass and `resolve_lenient`s it,
            // so the working directory is resolved here, where the
            // machine is already this binary's business.
            let root = match dir {
                Some(d) => std::path::PathBuf::from(d),
                None => std::env::current_dir()
                    .context("resolving the working directory for `drift`")?,
            };
            let report = templedb_db::classify_edit_tree(store.as_ref(), row.id, &root)?;
            for line in drift_view::render(&row.slug, &report) {
                println!("{line}");
            }
        }
        Command::Summary { no_color } => {
            // Both inputs that are not rows, resolved here and nowhere
            // deeper. `Clock::from_env` honours `TEMPLEDB_RS_NOW`, which
            // is what makes a rendered pane reproducible at all.
            let clock = templedb_db::Clock::from_env()?;
            // The handoff address, NOT a VCS session id. `summary` has
            // no business resolving the latter: no pane reads
            // `vcs_sessions`, and passing a validated integer here
            // would silently change which notes the inbox matches. See
            // `handoff_identity`.
            let inbox = handoff_identity();
            // One call, so no pane can read a database that moved
            // between it and the pane above — the live file is being
            // written by the Python implementation while this runs.
            let facts = templedb_db::observe(store.as_ref(), &clock, &inbox)?;
            for line in summary_view::render(&facts, &clock, &inbox, !no_color) {
                println!("{line}");
            }
        }
        Command::Admin {
            cmd:
                AdminCmd::CheckoutGc {
                    project,
                    dry_run,
                    force,
                },
        } => {
            // The three reads first, against the read store, before any
            // writer is opened. Upstream interleaves read and write per
            // row; this port cannot, because the two halves address
            // different databases — so every decision is made from the
            // reader and then applied, which also makes `--dry-run` the
            // same code path minus one block rather than a second one.
            let project_id = match project.as_deref() {
                Some(pattern) => Some(resolve_project_row(store.as_ref(), pattern)?.id),
                None => None,
            };

            // Pass 1: rows whose directory is gone.
            let stale = templedb_db::find_stale_checkouts(
                store.as_ref(),
                project_id,
                &templedb_db::path_exists,
            )?;
            if stale.is_empty() {
                println!("   No stale checkouts found");
            } else {
                println!("   Found {} stale checkout(s):", stale.len());
                for row in &stale {
                    println!("      - {}", row.checkout_path);
                }
            }

            // Pass 2: edit trees whose session has ended. A read here
            // even on the real run — the verdict decides, the write
            // below acts.
            let retired = templedb_db::find_retired_edit_checkouts(store.as_ref(), project_id)?;
            let mut prunable: Vec<(&templedb_db::RetiredEditCheckout, String)> = Vec::new();
            if retired.is_empty() {
                println!("   No edit checkouts with an ended session");
            } else {
                println!(
                    "\n   Edit checkouts whose session has ended: {}",
                    retired.len()
                );
                // Classified first, then printed in two groups. Upstream
                // prints every `retire` before every `keep`, and the
                // grouping is not cosmetic: the retires are what the run
                // will do and the keeps are what it declined, so a
                // single pass in row order interleaves a decision list
                // with an exception list. Measured against Python on
                // 2026-11-30 — three live trees, and row order put a
                // `keep` first.
                let mut kept: Vec<(
                    &templedb_db::RetiredEditCheckout,
                    templedb_db::EditTreeReport,
                )> = Vec::new();
                let mut retiring: Vec<(
                    &templedb_db::RetiredEditCheckout,
                    templedb_db::EditTreeReport,
                )> = Vec::new();
                for row in &retired {
                    let report = templedb_db::classify_edit_tree(
                        store.as_ref(),
                        row.project_id,
                        std::path::Path::new(&row.checkout_path),
                    )?;
                    // `HasWork` is the only verdict that keeps a tree.
                    // `Stale` means the DB has moved past it, which is
                    // the whole reason to retire it.
                    match report.verdict {
                        templedb_db::TreeVerdict::HasWork => kept.push((row, report)),
                        _ => retiring.push((row, report)),
                    }
                }

                for (row, report) in &retiring {
                    let why = if report.stale.is_empty() {
                        "matches the DB".to_string()
                    } else {
                        format!("{} file(s) older than the DB", report.stale.len())
                    };
                    let absent = if report.absent.is_empty() {
                        String::new()
                    } else {
                        format!(", {} not in the tree", report.absent.len())
                    };
                    // `session_name` and `ended_at` are `Option` for the
                    // dangling-owner branch, not a nullable column: the
                    // join is a LEFT JOIN, so a `session_id` pointing at
                    // a row `vcs session prune` deleted yields NULL for
                    // every `s.*` column at once. Python interpolates
                    // `None` there, which is the literal word, so that
                    // is what this prints.
                    println!("      retire  {}", row.checkout_path);
                    println!(
                        "              session '{}' ended {}; {why}{absent}",
                        row.session_name.as_deref().unwrap_or("None"),
                        row.ended_at.as_deref().unwrap_or("None")
                    );
                    prunable.push((row, row.checkout_path.clone()));
                }
                for (row, report) in &kept {
                    println!("      keep    {}", row.checkout_path);
                    if let Some(err) = &report.error {
                        println!("              {err}");
                    }
                    if !report.has_work.is_empty() {
                        println!(
                            "              {} file(s) with content the DB has never stored: {}",
                            report.has_work.len(),
                            first_three(report.has_work.iter().map(|f| f.file_path.as_str()))
                        );
                    }
                    if !report.untracked.is_empty() {
                        println!(
                            "              {} untracked file(s): {}",
                            report.untracked.len(),
                            first_three(report.untracked.iter().map(|s| s.as_str()))
                        );
                    }
                    if !report.deleted_debris.is_empty() {
                        println!(
                            "              {} deleted file(s) still on disk, unchanged since \
                             their deletion — not work: {}",
                            report.deleted_debris.len(),
                            first_three(report.deleted_debris.iter().map(|s| s.as_str()))
                        );
                    }
                    // The WARNING and the suggestion under it are one
                    // decision, and upstream's comment records why: a
                    // tree holding new work *and* files the DB has moved
                    // past is the one shape where committing it reverts
                    // somebody, so printing the whole-tree command two
                    // lines after "copy the work out" was printing both
                    // halves of a contradiction.
                    if !report.stale.is_empty() {
                        let oldest = report
                            .stale
                            .iter()
                            .filter_map(|f| f.tree_blob_created.as_deref())
                            .min()
                            .unwrap_or("None");
                        println!(
                            "              WARNING: also {} file(s) older than the DB \
                             (oldest from {oldest}) — copy the work out rather than \
                             committing from this tree",
                            report.stale.len()
                        );
                        let work: Vec<&str> = report
                            .has_work
                            .iter()
                            .map(|f| f.file_path.as_str())
                            .chain(report.untracked.iter().map(|s| s.as_str()))
                            .collect();
                        println!(
                            "              → rescue the work into a current workspace; \
                             do NOT commit this tree:"
                        );
                        println!(
                            "                  WS=$(templedb edit {} | grep -o '/.*{}/.*')",
                            row.project_slug, row.project_slug
                        );
                        for p in work.iter().take(5) {
                            println!("                  cp {}/{p} $WS/{p}", row.checkout_path);
                        }
                        if work.len() > 5 {
                            println!(
                                "                  # ... and {} more file(s) listed above",
                                work.len() - 5
                            );
                        }
                        println!(
                            "                  templedb commit {} $WS -m \"\u{2026}\"",
                            row.project_slug
                        );
                    } else {
                        println!(
                            "              commit it, or name the tree explicitly: \
                             templedb commit {} {}",
                            row.project_slug, row.checkout_path
                        );
                    }
                }
            }

            // The dry-run notice belongs to the edit-tree pass and
            // prints *before* the orphan pass, which is upstream's
            // order. It does not return here, for upstream's stated
            // reason: a `--dry-run` that stopped at the first pass with
            // something to say would preview less than the real run.
            // Only when there is something to retire: upstream returns
            // from the prune pass on an empty `prunable` *before* this
            // line, so a dry run with nothing to retire prints no notice
            // at all and falls straight through to the orphan pass.
            if dry_run && !prunable.is_empty() {
                println!(
                    "\n   --dry-run: would retire {} edit checkout row(s). \
                     The directories are not touched.",
                    prunable.len()
                );
            }

            // Pass 3: what the cascade would strand, and the snapshots
            // a previous run already stranded.
            let orphan_snaps = templedb_db::orphaned_snapshots(store.as_ref())?;
            let orphan_entities = templedb_db::orphaned_file_entities(store.as_ref())?;
            if orphan_snaps > 0 {
                println!("\n   {orphan_snaps} snapshot row(s) point at no checkout");
            } else {
                println!("   No orphaned snapshot rows");
            }
            if orphan_entities > 0 {
                println!(
                    "   {orphan_entities} File entit(ies) now have no source row — \
                     `entity prune-orphans` reports them; nothing here deletes them"
                );
            }

            let mutations = stale.len() + prunable.len() + (orphan_snaps > 0) as usize;
            if dry_run {
                return Ok(0);
            }
            if mutations == 0 {
                return Ok(0);
            }
            if !force {
                // Refuse rather than prompt. Named flags, both of them,
                // because this is reachable from a bare invocation.
                anyhow::bail!(
                    "{mutations} change(s) to make and no --force.\n\
                     Upstream prompts on stdin here; this port refuses, because every \
                     caller is a tool call with no terminal and a confirmation nobody \
                     sees is not one.\n\
                     Pass --force to apply, or --dry-run to preview."
                );
            }

            let mut writer = templedb_db::PgWriter::open()?;
            let mut tx = writer.transaction()?;
            let mut removed = 0usize;
            let mut snapshots_dropped = 0u64;
            for row in &stale {
                let (snaps, _) = templedb_db::delete_checkout(&mut tx, row.id)?;
                snapshots_dropped += snaps;
                removed += 1;
            }
            // Retiring is `is_active = 0` and a snapshot clear, not a
            // delete: the row is evidence of a workspace that existed,
            // and `vcs status`'s warning reads it. Upstream's prune pass
            // does the same.
            let mut retired_rows = 0usize;
            for (row, _) in &prunable {
                templedb_db::clear_snapshots(&mut tx, row.id)?;
                templedb_db::deactivate_checkout(&mut tx, row.id)?;
                retired_rows += 1;
            }
            let pruned_snaps = templedb_db::prune_orphaned_snapshots(&mut tx)?;
            // `?` on every statement above, then commit — `file set`'s
            // ordering, so a refusal partway leaves nothing behind.
            tx.commit()?;

            eprintln!(
                "checkout-gc: {removed} removed, {retired_rows} retired, \
                 {} snapshot row(s) dropped",
                snapshots_dropped + pruned_snaps
            );
        }
        Command::Materialize {
            project,
            root,
            dry_run,
            force,
        } => {
            let row = resolve_project_row(store.as_ref(), &project)?;
            let (project_id, slug) = (row.id, row.slug);
            let requested = std::path::PathBuf::from(&root);

            // The restriction, checked before anything is read and
            // before the directory is touched. Compared through
            // `realpath` so `.`, a trailing slash and a symlink into
            // the canonical root all land on the same answer — a
            // string compare here would be a guard that `--root
            // ~/.config/templedb/checkouts/foo/.` walks straight past.
            let canonical = templedb_db::checkout_dir_for(&slug);
            if templedb_db::realpath(&requested) == templedb_db::realpath(&canonical) {
                anyhow::bail!(
                    "refusing to materialize {slug} into its canonical checkout\n  \
                     {}\n\
                     That tree is what `git-daemon` serves and what flake pins read, so this \
                     port does not write it before cutover — see the tree-layer design \
                     document's standing restriction. Point --root at a scratch directory.",
                    canonical.display()
                );
            }

            if dry_run {
                let plan = templedb_db::plan_for(store.as_ref(), project_id, &requested)?;
                // One line per action, prefixed by what it is, so the
                // output greps and diffs. The plan is the thing step 46
                // pinned against CPython, so this is the sweepable form
                // of the command.
                for write in &plan.writes {
                    println!("write   {}", write.file_path);
                }
                for removal in &plan.unlinks {
                    println!("remove  {}", removal.path.display());
                }
                for dir in &plan.empty_dirs {
                    println!("rmdir   {}", dir.display());
                }
                eprintln!(
                    "{slug} -> {}: {} to write, {} to remove, {} dir(s) to drop, \
                     {} preserved (dry run)",
                    requested.display(),
                    plan.writes.len(),
                    plan.unlinks.len(),
                    plan.empty_dirs.len(),
                    plan.preserved.len()
                );
                return Ok(0);
            }

            match templedb_db::materialize(store.as_ref(), project_id, &requested, force)? {
                templedb_db::MaterializeOutcome::Done(done) => {
                    // The written root on stdout, which is
                    // `materialize_from_db`'s return value and the one
                    // thing a caller chains on; counts on stderr, as
                    // `vcs commit-staged` does.
                    println!("{}", done.root.display());
                    eprintln!(
                        "{slug}: {} written, {} mode(s) changed, {} re-locked",
                        done.written, done.modes_changed, done.relocked
                    );
                }
                templedb_db::MaterializeOutcome::Refused(
                    templedb_db::MaterializeRefusal::NoFiles,
                ) => {
                    // Upstream logs a warning and returns before the
                    // `mkdir`, so an all-deleted project's tree is left
                    // alone rather than emptied. Exit 0: nothing is
                    // wrong, there is just nothing to write.
                    eprintln!("{slug}: no active files to materialize; tree left alone");
                }
                templedb_db::MaterializeOutcome::Refused(
                    templedb_db::MaterializeRefusal::Conflicts(paths),
                ) => {
                    eprintln!(
                        "{slug}: {} file(s) in {} differ from the database:",
                        paths.len(),
                        requested.display()
                    );
                    // Five, which is what upstream prints to stderr out
                    // of the ten it logs.
                    for path in paths.iter().take(5) {
                        eprintln!("  {path}");
                    }
                    if paths.len() > 5 {
                        eprintln!("  ... and {} more", paths.len() - 5);
                    }
                    eprintln!("Pass --force to overwrite them.");
                    return Ok(templedb_db::STALE_BASE);
                }
            }
        }
        // Handled above, before the read store is opened.
        Command::Mirror { .. } => unreachable!("handled before open_ro"),
        Command::Commit { .. } => unreachable!("handled before open_ro"),
    }
    Ok(0)
}

/// The six flags of `commit <slug> <dir>` that are not its message.
///
/// A struct because `commit_tree` would otherwise take ten arguments,
/// five of them `bool`, and `(.., true, false, true)` at the call site
/// says nothing about which `true` that is. Same call `SetOptions` made
/// one write over.
///
/// *Five until step 64 added `allow_conflicts`. The count is in this
/// doc rather than only in the struct because it was wrong about itself
/// once already — and because the README's own rule is that a
/// hand-written count is checked by nothing.*
struct CommitFlags<'a> {
    /// Skip conflict detection entirely. Not `--strategy force`.
    force: bool,
    /// `abort` or `force`, pre-validated by `clap`'s `value_parser`,
    /// which is why this is a `&str` and not an enum here —
    /// `conflict::Strategy::parse` owns the mapping and its third arm
    /// stays unreachable from the command line exactly as upstream's
    /// `argparse` makes it.
    strategy: Option<&'a str>,
    allow_revert_intents: bool,
    allow_mass_delete: bool,
    allow_mojibake: bool,
    /// Bypass the branch-wide conflict gate that runs before the scan.
    ///
    /// The only one of these six that switches off a refusal this
    /// command reaches *without reading the tree at all* — the other
    /// five are all decided out of `_scan_changes`'s three lists.
    allow_conflicts: bool,
}

/// `vcs_commits.author` for a *tree* commit: `os.getenv('USER',
/// 'unknown')`.
///
/// A **third** identity chain, and all three are upstream's doing.
/// [`edit_author`] is `TEMPLEDB_AUTHOR` then `USER` for
/// `edit_intents.author`; [`commit_author`] is the flag then
/// `git config user.name` then `unknown` for `vcs commit`; and
/// `commit()` here reads `USER` alone. The sessions design document's
/// closing note is about exactly this hazard, so they stay separate
/// rather than being unified into one resolver that would be wrong for
/// two of the three.
///
/// `getenv` with a default is **not** an `or` chain: an exported but
/// empty `USER` yields the empty string over there rather than falling
/// through to `unknown`. Reproduced, because `vcs_commits.author` is
/// `NOT NULL` and an empty author is a row both implementations can
/// write.
fn tree_commit_author() -> String {
    std::env::var("USER").unwrap_or_else(|_| "unknown".to_string())
}

/// `templedb commit <slug> <dir>` — `CommitCommand.commit`, in
/// upstream's order.
///
/// # The order is the port, as much as the SQL is
///
/// Every refusal below returns before the next read, which is what
/// makes the sequence worth writing out rather than reorganising: four
/// of upstream's refusals print and `return 1` with no row written, and
/// that is the property step 48 chose the seam on. The one place this
/// reorders Python is at the top, and it is forced: the opt-in and the
/// write URL have to be resolved before a tree is walked, because
/// otherwise a caller with no `TEMPLEDB_RS_ALLOW_WRITES` pays for a
/// whole scan and then gets told the command is off.
///
/// ```text
/// -m / -F                 refuse before anything opens    (Python's order)
/// the opt-in, the URL     this port's own, and first
/// Path(dir).resolve()     and `exists()`
/// get_by_slug             exact
/// _scan_changes           prints `lost` to stdout, the skips to stderr
/// total == 0              exit 0, "No changes to commit"
/// the change report       stdout
/// the mass-deletion guard stderr, exit 1
/// the mojibake guard      stderr, exit 1; additions only warn
/// _detect_conflicts       unless --force
/// the strategy branch     abort / refuse-revert / unimplemented, exit 1
/// ---- the transaction ----
/// tree_commit             five blocks, one unit of work
/// the success lines       the hash on stdout
/// ```
///
/// # Two divergences, and the first is also a correction
///
/// **stdout is the hash alone**, not upstream's three labelled lines —
/// see `treecommit.rs`'s `success`, which carries upstream's form as an
/// executable function so the claim is checkable.
///
/// **And nothing else is on stdout either**, which is wider than step
/// 54 decided and is a correction to it rather than an extension.
/// Upstream `print`s six things there — `_scan_changes`'s `lost` block,
/// the change report, each conflict's four lines, the resolution menu,
/// the abort recipe and the refuse-revert options — with only its
/// `logger` calls on stderr. Step 54 promised that
/// `$(templedb-rs commit …)` would be the id; measured through the
/// shipping binary on 2026-12-02, it was the change report *and* the
/// id, because the report is a `print`. So all six move to stderr and
/// the rule is **stdout carries the outcome, stderr carries the
/// narration** — stdout is one line on success and empty on every
/// refusal.
///
/// The library keeps upstream's split rather than this one: every
/// renderer in `conflict.rs` and `scan.rs` returns lines and says which
/// stream upstream sends them to, because that is the fact, and the
/// oracle in `tree_parity.rs` diffs the *functions* against CPython's
/// stdout. Only the command chooses differently, and it can afford to:
/// it is a write, so no sweep row compares its output to anything.
///
/// **A moved branch head exits 4**, through `advance_branch_head`'s
/// compare-and-swap, where upstream's trigger cannot refuse. The same
/// divergence `vcs commit-staged` makes, and it is a refusal rather
/// than a different answer.
///
/// # And one upstream behaviour this reproduces rather than improving
///
/// `commit()` wraps the whole body in `except Exception` and returns 1
/// with `Commit failed: {e}`. This propagates the error instead, so the
/// message is the same information without the status collapse — every
/// one of those paths is a `bail!` and `exit.rs` maps a plain error to
/// 1, which is upstream's number. The one exception is the head race,
/// above, where the port has a status upstream lacks.
fn commit_tree(
    project: &str,
    workspace_dir: &str,
    message: Option<&str>,
    message_file: Option<&str>,
    flags: &CommitFlags<'_>,
) -> Result<i32> {
    // The message first, before anything is opened: `-F -` reads
    // stdin, and a refusal on it must not leave a connection waiting.
    // `file set`'s ordering and `vcs commit-staged`'s.
    let message = resolve_commit_message(message, message_file)?;

    // The write target, resolved before a tree is walked. Everything
    // below reads it — the scan, the mojibake baselines and the
    // conflict detector — because the ids the scan resolves are the ids
    // the writers insert, and resolving them against the read target
    // would be `file set`'s named hazard with a whole tree behind it.
    //
    // Read-only at the server, which is what `PgStore::connect` pins:
    // the decision half must not be able to write even by mistake, and
    // the writer below is a second handle on the same URL.
    let url = templedb_db::write_target()?;
    let store = templedb_db::PgStore::connect(&url)?;

    // `workspace_dir = Path(args.workspace_dir).resolve()`. The
    // resolved *string* is what the `checkouts` lookups compare against
    // `checkout_path`, so this has to be CPython's answer and not a
    // lexical normalisation — see `materialize.rs`'s `realpath`.
    let dir = templedb_db::realpath(std::path::Path::new(workspace_dir));
    if !dir.exists() {
        anyhow::bail!("workspace directory does not exist: {}", dir.display());
    }

    let project_id = templedb_db::project_id_exact(&store, project)?;

    // Guard 0, and the number is the point: upstream puts this *above*
    // `_scan_changes` and says why — "the scan is the expensive part and
    // its result cannot change the answer." So unlike the three guards
    // below it, this one returns before the change report has been
    // built, and **stdout on this path is empty** rather than being the
    // report followed by a refusal. That is the observable half of the
    // ordering and it is what `tree_parity.rs`'s `conflict-gate-refuses`
    // compares: a gate that refused after the report would agree about
    // every word and differ by 604 bytes in the one stream the oracle
    // byte-diffs. The half between here and `scan_changes` is *not*
    // observable — step 64 measured that — so this sits above the scan
    // on upstream's authority rather than on a test's.
    //
    // Branch-wide and not session-scoped, which is upstream's: a
    // conflict is a property of the branch's working set and the
    // session that merged is routinely not the session that commits
    // next. This route never reads `vcs_working_state.state` otherwise
    // — it diffs the workspace against the database — so a conflicted
    // merge is invisible to it, and the commit it would write excludes
    // the conflicted file while recording everything else as settled.
    //
    // `if branch:` upstream, so no branch means no gate rather than a
    // refusal: there is no working set to be in conflict.
    if !flags.allow_conflicts {
        if let Some(branch_id) = templedb_db::active_branch(&store, project_id)? {
            let conflicted = templedb_db::unresolved_conflicts(&store, project_id, branch_id)?;
            if !conflicted.is_empty() {
                for line in templedb_db::conflict_refusal_lines(project, &conflicted) {
                    eprintln!("{line}");
                }
                return Ok(1);
            }
        }
    }

    let changes = templedb_db::scan_changes(&store, project_id, &dir)?;
    // `_scan_changes`'s own output, which belongs to the scan rather
    // than to the report below it: the `lost` block is `print` upstream
    // and the two suppressed-deletion warnings are `logger.warning`.
    // Both go to stderr here — see this function's note on the one
    // output divergence.
    for line in templedb_db::render_lost(&changes.lost) {
        eprintln!("{line}");
    }
    for line in templedb_db::render_skips(&changes) {
        eprintln!("{line}");
    }
    // `commit()`'s block rather than `_scan_changes`'s, and it has to
    // stay above the exit below it: suppressing every addition is
    // exactly the case `changes.total() == 0` catches, so a debris
    // report printed with the change list would be unreachable in the
    // one case it exists for. Upstream's own comment makes that
    // argument; see `render_debris`.
    for line in templedb_db::render_debris(&changes.deleted_debris, &dir) {
        eprintln!("{line}");
    }

    // `if total_changes == 0: logger.info("No changes to commit"); return 0`.
    // Exit 0 and not 1: nothing is wrong, there is just nothing to do.
    if changes.total() == 0 {
        eprintln!("No changes to commit");
        return Ok(0);
    }

    for line in templedb_db::change_report(&changes) {
        eprintln!("{line}");
    }

    // Guard 1. Four lines on stderr, and the arithmetic is `scan.rs`'s
    // because its inputs are.
    if !flags.allow_mass_delete
        && templedb_db::is_mass_deletion(changes.deleted.len(), changes.tracked_count)
    {
        for line in
            templedb_db::mass_delete_lines(changes.deleted.len(), changes.tracked_count, &dir)
        {
            eprintln!("{line}");
        }
        return Ok(1);
    }

    // Guard 2. Modifications refuse and additions warn, which is
    // upstream's split and is in `conflict.rs`'s comment: an addition
    // has no baseline, and a vendored blob trips the heuristic
    // legitimately.
    if !flags.allow_mojibake {
        let suspects = templedb_db::mojibake_suspects(&store, &changes.modified)?;
        if !suspects.is_empty() {
            for line in templedb_db::mojibake_lines(&suspects) {
                eprintln!("{line}");
            }
            return Ok(1);
        }
        for line in templedb_db::mojibake_warnings(&changes.added) {
            eprintln!("{line}");
        }
    }

    // Guard 3. `if not force and changes['modified']` — so `--force`
    // means the conflict list is never built and never shown, which is
    // the whole difference between it and `--strategy force`.
    let conflicts = if !flags.force && !changes.modified.is_empty() {
        templedb_db::detect_conflicts(&store, project_id, &dir, &changes.modified)?
    } else {
        Vec::new()
    };
    if !conflicts.is_empty() {
        eprintln!("CONFLICTS DETECTED: {} file(s)", conflicts.len());
        for conflict in &conflicts {
            for line in conflict.lines() {
                eprintln!("{line}");
            }
        }
    }
    // `_prompt_resolution_strategy()` when no `--strategy` was given,
    // and the terminal is the input: with no tty it prints its menu,
    // adds one line and auto-aborts. Every caller of this port is a
    // tool call with no terminal, which is the branch upstream's own
    // comment says exists so a scripted invocation cannot hang.
    //
    // Inside the `if conflicts` arm, as upstream's is — with no
    // conflicts there is nothing to resolve and the menu is not printed.
    let strategy = match flags.strategy {
        Some(s) => Some(templedb_db::Strategy::parse(s)),
        None if conflicts.is_empty() => None,
        None => {
            let prompt =
                templedb_db::strategy_prompt(std::io::IsTerminal::is_terminal(&std::io::stdin()));
            for line in &prompt.lines {
                eprintln!("{line}");
            }
            prompt.strategy
        }
    };
    match templedb_db::decide_conflicts(&conflicts, strategy, flags.allow_revert_intents) {
        templedb_db::Decision::Abort => {
            eprintln!("Commit aborted by user");
            for line in templedb_db::abort_lines(project, &dir) {
                eprintln!("{line}");
            }
            return Ok(1);
        }
        templedb_db::Decision::RefuseRevert { paths } => {
            eprintln!(
                "--strategy force refuses to revert {} intent-based conflict(s): forcing \
                 would overwrite the newer content that `templedb file set` wrote.",
                paths.len()
            );
            for line in templedb_db::refuse_revert_lines(&paths, project, &dir) {
                eprintln!("{line}");
            }
            return Ok(1);
        }
        templedb_db::Decision::Unimplemented { strategy } => {
            anyhow::bail!("strategy '{strategy}' not yet implemented");
        }
        templedb_db::Decision::Proceed { reverting } => {
            if reverting > 0 {
                eprintln!(
                    "--allow-revert-intents: DELIBERATELY reverting {reverting} \
                     file_set write(s)."
                );
            }
        }
    }

    // Resolved *before* the transaction, which is upstream's hoist and
    // upstream's stated reason: creating a session is not part of this
    // commit and must survive a rollback. `None` is a state this
    // command reaches rather than a caller's mistake — upstream catches
    // every exception out of session resolution and commits anyway,
    // with `session_id IS NULL` meaning already published.
    //
    // *Resolve never, accept always*: this port takes the id from
    // `TEMPLEDB_SESSION_ID` or nothing, where Python guesses from the
    // process tree and creates a row when the guess fails. No
    // `--session` flag was invented for it, for `file rm`'s reason —
    // the surface stays Python's, and the environment variable is the
    // way in.
    let clock = templedb_db::Clock::from_env()?;
    let author = tree_commit_author();
    let mut writer = templedb_db::PgWriter::connect(&url)?;
    let mut tx = writer.transaction()?;
    let session = templedb_db::resolve_session_tx(&mut tx, None)?;

    let outcome = templedb_db::tree_commit(
        &mut tx,
        &clock,
        project_id,
        &dir.to_string_lossy(),
        &changes,
        &templedb_db::TreeCommitOptions {
            message: &message,
            author: &author,
            session,
        },
        // The top-level alias declares none of `project commit`'s nine
        // metadata options, so this is the only value that command can
        // produce — which `MetadataOptions`'s `Default` documents.
        &templedb_db::MetadataOptions::default(),
    );
    // `?` before the commit, as every write here does: on the error
    // path `tx` drops un-committed and `postgres` rolls it back, so a
    // head race leaves nothing behind.
    let outcome = outcome?;
    tx.commit()?;

    let (stdout, stderr) = templedb_db::commit_success(&templedb_db::CommitSummary {
        hash: &outcome.row.hash,
        commit_id: outcome.row.commit_id,
        branch_name: &outcome.row.branch.name,
        files_changed: outcome.files.files_processed,
        message: &message,
    });
    println!("{stdout}");
    eprintln!("{stderr}");
    // What the five blocks did beyond the headline, on stderr. None of
    // it is upstream's — `logger.info("Commit complete!")` is the whole
    // of its epilogue — and each line is a decision a caller cannot see
    // from the tables afterwards.
    if outcome.row.branch.created {
        eprintln!("  note: created branch {}", outcome.row.branch.name);
    }
    match outcome.snapshots.checkout_id {
        Some(_) => eprintln!(
            "  {} snapshot(s) re-baselined, {} dropped",
            outcome.snapshots.recorded, outcome.snapshots.removed
        ),
        // Upstream skips the whole block and still reports success, so
        // this is the one line that distinguishes "nothing to do" from
        // "nowhere to do it" — and the consequence is real: without a
        // baseline the next commit of this tree detects no conflicts
        // at all.
        None => eprintln!(
            "  note: {} is in no checkouts row, so no snapshot baseline was written",
            dir.display()
        ),
    }
    if !outcome.files.file_types_registered.is_empty() {
        eprintln!(
            "  note: auto-registered file type(s): {}",
            outcome.files.file_types_registered.join(", ")
        );
    }
    Ok(0)
}

/// The **handoff** identity: `TEMPLEDB_SESSION_ID`, or
/// `{hostname}-{getppid()}`.
///
/// # Not the VCS session, and the distinction is load-bearing
///
/// This returns a `String` address matched against
/// `handoff_notes.to_session`. [`resolve_session`](templedb_db::resolve_session)
/// returns an integer naming a live `vcs_sessions` row. They read the
/// same environment variable and they are not the same identity — one
/// is "who should see this note", the other is "which staging session
/// owns this commit" — and nothing converts between them.
///
/// **Reproduced, including the conflation.** Python has these as two
/// functions that happen to read one variable:
/// `handoff.py::_current_session_id` returns a string "so unregistered
/// shells still get a nameable sender", and
/// `VcsService.get_current_session` returns a row that must exist and
/// be live. So does this port, deliberately: `summary`'s handoff pane
/// is byte-identical with Python's and unifying the two would break
/// that to fix someone else's schema.
///
/// They are kept as separate functions with this note rather than
/// folded together, because folding them is the obvious cleanup and it
/// is wrong. The variable is one name for two things.
///
/// **What the conflation costs, in the live database.** One
/// `handoff_notes` row has `to_session = '328'` — a note addressed by
/// the integer scheme, from a sender using the `<hostname>-<ppid>` one.
/// 328 is not a `vcs_sessions` id at all, so reading that note requires
/// `TEMPLEDB_SESSION_ID=328`, which is the pin that makes `vcs log`
/// exit 1 for naming no live session. The note is unacked and
/// unreachable: the two meanings of its address are mutually exclusive.
/// That is a TempleDB bug rather than a port bug, and it is why this
/// comment is longer than the function.
///
/// # Why it is two system calls rather than a query
///
/// This is the third of `summary`'s three layers — environment. The
/// handoff inbox is scoped to it, which means the pane's answer depends
/// on *which shell* invoked the command: the same database, read from
/// two terminals, reports two different inbox counts. Resolving it at
/// the entry point does not remove that dependency, but it puts it
/// where a caller can see it and a test can fix it.
///
/// An exported-but-empty variable falls back, because Python's `or`
/// treats `''` as unset — the same reading `conn.rs` gives an empty
/// `TEMPLEDB_PATH`.
fn handoff_identity() -> String {
    match std::env::var("TEMPLEDB_SESSION_ID") {
        Ok(v) if !v.is_empty() => v,
        // SAFETY: `getppid` takes no arguments, cannot fail, and
        // touches no memory this program owns.
        _ => format!("{}-{}", hostname(), unsafe { libc::getppid() }),
    }
}

/// `edit_intents.author`: `TEMPLEDB_AUTHOR`, then `USER`, then NULL.
///
/// Python's order and Python's emptiness rule — its `or` chain treats
/// `''` as unset, so an exported-but-empty variable falls through rather
/// than recording an empty author. The same reading `conn.rs` gives an
/// empty `TEMPLEDB_PATH` and `session_id` gives an empty
/// `TEMPLEDB_SESSION_ID`.
///
/// Not `_resolve_author()`, which is what the *commit* path uses: that
/// one falls back to `git config user.name` and then the literal
/// `'unknown'`. `file set`'s intent reads these two variables and
/// nothing else, and reproducing the richer chain here would make the
/// column disagree with Python's on the machines where git is
/// configured and `USER` is not.
fn edit_author() -> Option<String> {
    for key in ["TEMPLEDB_AUTHOR", "USER"] {
        if let Ok(v) = std::env::var(key) {
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// The commit message, from `-m` or `-F`.
///
/// Python's `cli/commit_message.resolve_message`, whose docstring
/// records why `-F` exists at all: "`-m` cannot carry this codebase's
/// own prose. An inline message is a double-quoted shell string, so each
/// backtick span in it is command-substituted before argv is built:
/// commit 217092EC lost three quoted command names, printed three
/// 'command not found' lines on stderr, and reported success."
///
/// Neither option is `required` on its own, because the rule is that
/// *one* of the two must be present and `clap` cannot express that any
/// more than `argparse` can. So the check is here, where the error gets
/// to name both.
///
/// `rstrip('\n')` and nothing else, which is Python's: leading
/// whitespace can be deliberate and a body's indentation certainly is.
/// And the stripping is on the **`-F` branch only**, which matters more
/// than it looks — see the multi-line guard below.
///
/// # The one-line case
///
/// The multi-line guard cannot see a one-line `-m` whose backtick span
/// the shell already replaced with nothing.
/// [`collapsed_expansion`](templedb_db::collapsed_expansion) can, from
/// the parent shell's own command line, and it runs after the newline
/// test as upstream's does.
fn resolve_commit_message(inline: Option<&str>, path: Option<&str>) -> Result<String> {
    match (inline, path) {
        (Some(_), Some(_)) => anyhow::bail!("pass either -m or -F, not both."),
        (None, Some(path)) => {
            let text = if path == "-" {
                use std::io::Read;
                let mut buf = String::new();
                std::io::stdin()
                    .read_to_string(&mut buf)
                    .context("reading the commit message from stdin")?;
                buf
            } else {
                std::fs::read_to_string(path)
                    .with_context(|| format!("could not read the message file {path}"))?
            };
            let text = text.trim_end_matches('\n').to_string();
            if text.trim().is_empty() {
                anyhow::bail!("{path} holds no message.");
            }
            Ok(text)
        }
        (Some(inline), None) => {
            // Python tests `if not inline`, so `-m ''` falls through to
            // the same refusal as passing neither. Reproduced: an empty
            // message is a pipe that produced nothing, not a decision.
            if inline.is_empty() {
                anyhow::bail!(
                    "a commit message is required: -m \"…\" or -F <path> \
                     (-F for anything with backticks)."
                );
            }
            // A BODY MAY NOT COME FROM `-m`. Structural upstream since
            // 2026-11-11, and a refusal rather than a warning on
            // purpose: `cli/commit_message.py`'s docstring had
            // described the hazard since commit 217092EC ate three
            // command names, and describing it did not work — the same
            // trap was hit twice more in one session by someone who had
            // already written the warning down. "Remember to use -F for
            // prose" is a judgement call made at the moment attention
            // is on the prose.
            //
            // **A newline and not a length**, which is upstream's call
            // and is measurable rather than a guess. Counted over the
            // live `vcs_commits` on 2026-12-04: 2,088 messages, of
            // which 606 contain a backtick and **every one of the 606
            // is multi-line**. Single-line messages holding a backtick:
            // **0 of 634.** So on this database the newline rule is not
            // a proxy for "quotes a command name" — it is an exact
            // cover of it, which is the empirical half of upstream's
            // argument that a subject is one line and a body quotes
            // commands constantly.
            //
            // # `\n` anywhere, and that is not the same as "has a body"
            //
            // `'\n' in inline`, so `-m $'subject\n'` — one line of text
            // with a trailing newline — is **refused**, and this is the
            // sharp case. The `-F` branch twelve lines up calls
            // `trim_end_matches('\n')` and this branch does not, both
            // of which are Python's; a port that factored the stripping
            // out of the two branches would accept that message and
            // commit it. Verified against the reference implementation
            // in `tests/message_parity.rs` rather than argued here.
            //
            // A bare `\r` is *not* refused, for the same reason — the
            // test is `\n` and nothing else. 0 of 2,088 live messages
            // hold a CR without an LF, so that branch has no live
            // instance in either direction; it is pinned because the
            // failure mode is a later tidy-up reaching for
            // `str::lines` or `is_whitespace` and inventing a third
            // behaviour. Same shape as `only_ascii_digits_are_an_id`.
            //
            // # Upstream's one exemption has no caller here
            //
            // Python guards this with `and not getattr(args,
            // 'message_is_internal', False)`, and the exemption is
            // about **provenance** rather than trust: `publish`
            // resolves its own `-m`/`-F` and then calls
            // `VCSCommands.commit` in-process with a hand-built
            // Namespace, so that string never passed through a shell
            // and a newline in it means a real body from a file. Only
            // `publish` sets the flag and nothing parses it from the
            // command line.
            //
            // `publish` is not ported, and neither `commit` nor `vcs
            // commit-staged` has an in-process caller here — both
            // reach this function straight from a clap arm. So the
            // parameter is deliberately absent rather than threaded
            // through unused: there is no reachable input on which this
            // port's unconditional guard and upstream's conditional one
            // disagree. It arrives with `publish`, if `publish` ever
            // does.
            if inline.contains('\n') {
                anyhow::bail!(
                    "a multi-line message must come from a file, not -m.\n\
                     \n\
                     Inline messages are double-quoted shell strings, so every \
                     backtick span in one is command-substituted before this program \
                     sees it. The quoted word disappears, the rest of the message \
                     renders normally, and the commit reports success — which is why \
                     this is refused rather than warned about.\n\
                     \n\
                     Write it with a quoted heredoc, which disables substitution \
                     entirely, and pass the file:\n\
                     \n\
                     \x20   cat > /tmp/msg.txt <<'EOF'\n\
                     \x20   subject line\n\
                     \n\
                     \x20   Body prose, with `backticks`, $vars and ! all safe.\n\
                     \x20   EOF\n\
                     \x20   … -F /tmp/msg.txt\n\
                     \n\
                     Use -m for a one-line subject."
                );
            }
            // A one-line message the shell deleted part of. Upstream's
            // `message_is_internal` exemption covers this guard too and
            // is absent here for the reason given above.
            let raw_command = templedb_db::raw_shell_command();
            if let Some(original) = templedb_db::collapsed_expansion(inline, raw_command.as_deref())
            {
                anyhow::bail!(
                    "the shell deleted part of this message before it got here.\n\
                     \n\
                     \x20 you wrote:  -m \"{original}\"\n\
                     \x20 I received: \"{inline}\"\n\
                     \n\
                     Every backtick span in a double-quoted shell string is run as a \
                     command and replaced by its output — which for a quoted identifier \
                     is nothing at all, plus a \"command not found\" on stderr that \
                     scrolls past. The commit would have succeeded with the word \
                     missing.\n\
                     \n\
                     Single-quote the message, escape the backticks, or pass a file:\n\
                     \n\
                     \x20   … -m '{original}'\n\
                     \x20   … -F /tmp/msg.txt\n\
                     \n\
                     A deliberate substitution that produces text is not refused — only \
                     one that produced nothing."
                );
            }
            Ok(inline.to_string())
        }
        (None, None) => anyhow::bail!(
            "a commit message is required: -m \"…\" or -F <path> \
             (-F for anything with backticks)."
        ),
    }
}

/// `vcs_commits.author`: the flag, then `git config user.name`, then the
/// literal `unknown`.
///
/// Python's `_get_author`, and a *different* chain from
/// [`edit_author`]'s `TEMPLEDB_AUTHOR` / `USER` — which is also Python's
/// doing: `edit_intents.author` and `vcs_commits.author` are filled by
/// two unrelated code paths over there. Kept separate rather than
/// unified, because the sessions design document's closing note is about
/// exactly this hazard one table over: two identity schemes that "should
/// not share a resolver, and today they nearly do".
///
/// A subprocess at the edge, like the clock and the session: a query
/// module that shelled out could not be tested at a fixed value. Python
/// passes `timeout=5`; `std::process` has no timeout and none is added,
/// because `git config user.name` reads a local file and a hang there
/// needs an environment pathological enough to have bigger problems.
fn commit_author(explicit: Option<&str>) -> String {
    if let Some(a) = explicit {
        return a.to_string();
    }
    let from_git = std::process::Command::new("git")
        .args(["config", "user.name"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    // Python's fallback is the literal string, not NULL — and the column
    // is NOT NULL, so there is nowhere else to go.
    from_git.unwrap_or_else(|| "unknown".to_string())
}

/// `socket.gethostname()`.
///
/// Empty on failure rather than an error: Python raises here, but a
/// hostname this process cannot read would fail `summary` outright over
/// one line of one pane, and the inbox query it feeds returns zero rows
/// for an unmatched session either way.
fn hostname() -> String {
    // HOST_NAME_MAX is 64 on Linux. POSIX leaves truncation unspecified
    // when the buffer is too small — it may come back without a NUL —
    // so the terminator is searched for rather than assumed.
    let mut buf = [0u8; 256];
    // SAFETY: the pointer and length describe `buf` exactly, and
    // `gethostname` writes at most `len` bytes into it.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast::<libc::c_char>(), buf.len()) };
    if rc != 0 {
        return String::new();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

/// Colour one diff line the way Python's `_colorize_diff_line` does.
///
/// The branch order is Python's and it is load-bearing: `---` and `+++`
/// are tested *before* the bare `-` and `+` cases, so the two file
/// headers come out cyan rather than red and green. Testing `-` first
/// would colour `--- a/foo` red, which is what a reimplementation that
/// reorders the obvious-looking cases produces.
///
/// A context line — leading space — and anything else fall through
/// uncoloured. Python has no branch for `\ No newline at end of file`
/// either, and difflib with `lineterm=''` never emits one.
fn colorize_diff_line(line: &str, color: bool) -> String {
    const RED: &str = "\x1b[31m";
    const GREEN: &str = "\x1b[32m";
    const CYAN: &str = "\x1b[36m";
    const RESET: &str = "\x1b[0m";

    if !color {
        return line.to_string();
    }
    let paint = |c: &str| format!("{c}{line}{RESET}");
    if line.starts_with("---") || line.starts_with("+++") || line.starts_with("@@") {
        paint(CYAN)
    } else if line.starts_with('-') {
        paint(RED)
    } else if line.starts_with('+') {
        paint(GREEN)
    } else {
        line.to_string()
    }
}

/// `<kind>/<external_ref>`, split on the FIRST slash only: refs
/// routinely contain slashes themselves (File entities are
/// `<slug>/<path>`, StorePaths start with `/nix/store/`), so splitting
/// on the last would mangle every one of them.
fn split_entity(entity: &str) -> Result<(&str, &str)> {
    entity
        .split_once('/')
        .filter(|(kind, _)| !kind.is_empty())
        .ok_or_else(|| anyhow::anyhow!("expected <kind>/<external_ref>, got {entity:?}"))
}

/// `--via a,b,` → `["a", "b"]`. Empty segments are dropped, as on the
/// Python side, so a trailing comma is not a relation kind named "".
fn parse_via(via: Option<&str>) -> Vec<String> {
    via.into_iter()
        .flat_map(|s| s.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// The per-file header both working-set diff forms print, which is
/// Python's four `print`s with a `\n` on the last one — five since
/// 2026-12-03, and `owner` is the fifth.
///
/// `owner` is `true` only for an unscoped `--staged`: it prints
/// `Staged by: <session name or id>` between the state and the closing
/// rule. The bare `vcs diff` form passes `false`, which is not a
/// decision about layout but about the row — [`diff_working`]'s query
/// selects no owner, so there is nothing to print and
/// [`templedb_db::WorkingFile::session_name`] is `None` for a reason
/// rather than by omission.
///
/// # The doc comment that used to be here
///
/// This function carried [`resolve_project_row`]'s doc comment, with
/// its own one-line description welded onto the end of it, and
/// `resolve_project_row` 260 lines below carried none. Step 60 found it
/// by editing the function and moved it back. Worth a note rather than
/// a silent fix: the two were adjacent when the comment was written and
/// an insertion between them left the block on the wrong side, which is
/// a failure mode no check in this tree looks for — `cargo doc` renders
/// a wrong comment as happily as a right one.
fn print_working_header(f: &templedb_db::WorkingFile, owner: bool) {
    let rule = "=".repeat(70);
    println!("{rule}");
    println!("File: {}", f.file_path);
    println!("State: {}", f.state);
    if owner {
        // `session_name or staged_by_session_id` — Python's `or`, so a
        // row owned by a session whose name is NULL *or empty* falls
        // back to the id. The second half is the reason this is
        // `truthy` and not `is_some`: `vcs session start` with no
        // `--name` leaves the column NULL, and the live table holds
        // both NULL and `''`.
        match truthy(f.session_name.as_deref()) {
            Some(name) => println!("Staged by: {name}"),
            // An owner id with no session row and no name: the id is
            // what upstream prints, and `None` here would be a row the
            // query cannot return — the predicate is
            // `staged_by_session_id IS NOT NULL`.
            None => match f.staged_by_session_id {
                Some(id) => println!("Staged by: {id}"),
                None => println!("Staged by: None"),
            },
        }
    }
    println!("{rule}");
    println!();
}

/// Python's `_display_diff`, which the single-file form inlines and the
/// two working-set forms call.
fn print_diff(old: &str, new: &str, old_label: &str, new_label: &str, sbs: bool, color: bool) {
    let (old_lines, new_lines) = (templedb_db::splitlines(old), templedb_db::splitlines(new));
    let render = if sbs {
        templedb_db::context_diff
    } else {
        templedb_db::unified_diff
    };
    let diff = render(&old_lines, &new_lines, old_label, new_label, 3);
    if diff.is_empty() {
        println!("No differences");
        return;
    }
    for line in &diff {
        println!("{}", colorize_diff_line(line, color));
    }
}

/// Python's truthiness for a `TEXT` column: NULL *and* the empty string
/// are both falsy, and several branches here turn on that rather than
/// on NULL-ness alone.
fn truthy(s: Option<&str>) -> Option<&str> {
    s.filter(|v| !v.is_empty())
}

/// `vcs diff <proj> --staged`.
///
/// `scope` is `--session`, as the pair the header needs: the string the
/// caller typed and the live id it resolved to. `None` is the unscoped
/// form, which is the one that labels each row by owner.
fn diff_staged(
    store: &dyn templedb_db::Store,
    p: &templedb_db::Project,
    branch_id: i64,
    scope: Option<(&str, templedb_db::SessionId)>,
    sbs: bool,
    no_color: bool,
) -> Result<i32> {
    let files = templedb_db::staged_files(store, p.id, branch_id, scope.map(|(_, id)| id.get()))?;
    if files.is_empty() {
        match scope {
            // Both lines are on stdout upstream, `print` rather than
            // `logger`, and exit 0: a scoped view with nothing in it is
            // an answer, not a failure. The second line points at the
            // unscoped form because that is the question the first
            // answer provokes — and it names `<slug>` literally, as
            // upstream does, rather than this project's slug.
            Some((typed, id)) => {
                println!("No staged changes for session {typed} (id {id})");
                println!(
                    "  Other sessions may still have work staged here; \
                     see 'templedb vcs diff <slug> --staged'."
                );
            }
            None => println!("No staged changes"),
        }
        return Ok(0);
    }
    match scope {
        Some((typed, id)) => println!("Staged changes for {} (session {typed}, id {id}):", p.slug),
        None => {
            println!("Staged changes for {}:", p.slug);
            // The blend warning, and it counts *owners* rather than
            // sessions that exist: a row whose `staged_by_session_id`
            // names a deleted session is still a distinct owner here,
            // because Python's set is built from the id column and not
            // from the join. Printed only above one, so the common
            // single-session case says nothing.
            //
            // Both of upstream's `print`s end in `\n` inside the
            // f-string, so each is followed by a blank line. That is
            // what the `println!()` after this match is: the header's
            // blank line when there is no warning, and the warning's
            // when there is one. The `println!()` here is the header's
            // in the second case. Four lines for two, which is the
            // cost of not restating the blank line twice.
            let owners: BTreeSet<Option<i64>> =
                files.iter().map(|f| f.staged_by_session_id).collect();
            if owners.len() > 1 {
                println!();
                println!(
                    "  {} files staged across {} sessions. Only the current session's \
                     files would be committed — pass --session to scope this to one.",
                    files.len(),
                    owners.len()
                );
            }
        }
    }
    println!();

    for f in &files {
        // The owner line is printed only by the unscoped form: with
        // `--session` every row has the same owner and the header
        // already named it.
        print_working_header(f, scope.is_none());
        match f.state.as_str() {
            "added" => {
                // `staged_hash or current_hash` — Python's `or`, so an
                // empty staged hash falls through to the current one.
                let hash = truthy(f.content_hash.as_deref())
                    .or(truthy(f.current_hash.as_deref()))
                    .map(str::to_string);
                let content = match &hash {
                    Some(h) => templedb_db::content_by_hash(store, h)?,
                    // Python passes None into the query, which matches
                    // no row. Skipping the round trip is the same answer.
                    None => None,
                };
                if let Some(c) = truthy(content.as_deref()) {
                    println!("+++ New file");
                    for line in templedb_db::splitlines(c) {
                        println!("+{line}");
                    }
                }
                // Outside the `if`, which is Python's indentation.
                println!();
            }
            "deleted" => {
                let old = templedb_db::last_committed_content(store, f.file_id)?;
                match truthy(old.as_deref()) {
                    Some(o) => {
                        for line in templedb_db::splitlines(o) {
                            println!("-{line}");
                        }
                    }
                    // An *empty* committed file reaches this too, not
                    // only a missing one: Python's test is truthiness.
                    None => println!("--- File deleted (no committed content to show)"),
                }
                println!();
            }
            "modified" => {
                let old = templedb_db::last_committed_content(store, f.file_id)?;
                // `staged_hash or current_hash`, the same expression
                // the `added` branch above uses — which is the whole
                // of step 60's behavioural change. This branch read
                // `current_hash` alone and labelled it `(staged)` on
                // both sides until Python commit `C5810C28B8903AC4`;
                // the mismatch was reported here for a month and is
                // now fixed upstream, so reproducing it would be the
                // divergence. See `staged_files`.
                let new =
                    match truthy(f.content_hash.as_deref()).or(truthy(f.current_hash.as_deref())) {
                        Some(h) => templedb_db::content_by_hash(store, h)?,
                        None => None,
                    };
                if let Some(n) = truthy(new.as_deref()) {
                    print_diff(
                        old.as_deref().unwrap_or(""),
                        n,
                        &format!("{} (committed)", f.file_path),
                        &format!("{} (staged)", f.file_path),
                        sbs,
                        !no_color,
                    );
                }
                println!();
            }
            // Any other state prints the header and nothing else — not
            // even the trailing blank line, because Python's `print()`
            // calls are inside the three branches. `'unmodified'` is
            // the reachable one: a commit sets the state and clears the
            // staging owner together, so a staged-and-unmodified row
            // should not exist, and nothing enforces that.
            _ => {}
        }
    }
    Ok(0)
}

/// A bare `vcs diff <proj>` — every changed row, staged or not.
///
/// Structurally close to [`diff_staged`] and deliberately not merged
/// with it. Three things differ and each one is a behaviour: the new
/// side comes from `ws.content_hash` rather than `file_contents`, the
/// unreadable-content check is an explicit `is None` rather than a
/// truthiness test, and the final branch catches every state instead of
/// only `'modified'`. A shared renderer taking three flags would hide
/// exactly the differences worth seeing.
fn diff_working(
    store: &dyn templedb_db::Store,
    p: &templedb_db::Project,
    branch_id: i64,
    sbs: bool,
    no_color: bool,
) -> Result<i32> {
    let files = templedb_db::changed_files(store, p.id, branch_id)?;
    if files.is_empty() {
        println!("No changes");
        println!(
            "  (run `templedb vcs status {} --refresh` if you expected some \
             — working state is only as current as the last scan)",
            p.slug
        );
        return Ok(0);
    }

    for f in &files {
        // `false`: the bare form's query selects no owner, and upstream
        // prints no owner line here either — `Staged by:` belongs to
        // `--staged`, which is the only form whose rows have one.
        print_working_header(f, false);
        if f.state == "deleted" {
            let old = templedb_db::last_committed_content(store, f.file_id)?;
            match truthy(old.as_deref()) {
                Some(o) => {
                    for line in templedb_db::splitlines(o) {
                        println!("-{line}");
                    }
                }
                None => println!("--- File deleted (no committed content to show)"),
            }
            println!();
            continue;
        }

        let new = match f.content_hash.as_deref() {
            Some(h) => templedb_db::content_by_hash(store, h)?,
            None => None,
        };
        // `is None`, not truthiness — so an *empty* staged file falls
        // through to the diff below and renders as an empty-vs-old
        // comparison, where `--staged` would have skipped it. The two
        // forms genuinely disagree here.
        let Some(new) = new else {
            println!("(binary or unreadable content — no textual diff)");
            println!();
            continue;
        };

        if f.state == "added" {
            println!("+++ New file");
            for line in templedb_db::splitlines(&new) {
                println!("+{line}");
            }
            println!();
            continue;
        }

        let old = templedb_db::last_committed_content(store, f.file_id)?;
        print_diff(
            old.as_deref().unwrap_or(""),
            &new,
            &format!("{} (committed)", f.file_path),
            &format!("{} (working)", f.file_path),
            sbs,
            !no_color,
        );
        println!();
    }
    Ok(0)
}

/// Resolve a project name to its whole row, not just its slug.
///
/// The `vcs` commands need the id — their queries filter on
/// `c.project_id`, as the Python ones do — where every other command
/// only needs the slug. Sharing [`resolve_project`]'s ambiguity
/// formatting matters more than the two extra lines: the ●/○ listing is
/// on stdout and has to read the same whichever command produced it.
fn resolve_project_row(
    store: &dyn templedb_db::Store,
    pattern: &str,
) -> Result<templedb_db::Project> {
    match templedb_db::match_project(store, pattern)? {
        ProjectLookup::Found(p) => Ok(p),
        // Delegate both failure shapes so the messages stay in one
        // place; `resolve_project` always errors on these.
        _ => {
            resolve_project(store, pattern)?;
            unreachable!("resolve_project errors unless it found exactly one project")
        }
    }
}

/// Resolve a user-supplied project name to a slug, reporting ambiguity
/// the way the Python matcher does (● for a strong match, ○ for weak).
/// `", ".join(xs[:3])` — the three-item preview `checkout-gc` prints.
///
/// Three and not all of them because the list is unbounded: the bza
/// workspace this ran against on 2026-11-30 held 43 stale files. The
/// count beside it is the full one, so the preview truncating does not
/// hide the size.
fn first_three<'a>(items: impl Iterator<Item = &'a str>) -> String {
    items.take(3).collect::<Vec<_>>().join(", ")
}

fn resolve_project(store: &dyn templedb_db::Store, pattern: &str) -> Result<String> {
    match templedb_db::match_project(store, pattern)? {
        ProjectLookup::Found(p) => Ok(p.slug),
        ProjectLookup::NotFound => {
            anyhow::bail!("no project matches {pattern:?} (try `templedb-rs project list`)")
        }
        ProjectLookup::Ambiguous(candidates) => {
            let listed = candidates
                .iter()
                .map(|(key, score)| {
                    let mark = if *score > 0.8 { '●' } else { '○' };
                    format!("\n  {mark} {key}")
                })
                .collect::<String>();
            anyhow::bail!("{pattern:?} matches several projects:{listed}\nUse an exact slug")
        }
    }
}

/// `search -p` as Python's `search` module reads it, for both forms.
///
/// Not [`resolve_project`]: that module is the one command family that
/// never calls the fuzzy matcher, so the value is an exact slug and one
/// that matches nothing is an empty answer with exit 0. Its test for the
/// flag is `if args.project`, so an empty value is no filter and searches
/// every project. `tests/search_parity.rs` holds both to the reference.
fn search_project(project: Option<String>) -> Option<String> {
    project.filter(|p| !p.is_empty())
}

/// Python's `repr()` for a string, which `entity search`'s
/// empty-result line and `entity observations`' change lines both
/// print with `{!r}` — so it is part of the output being diffed.
///
/// Rust's `{:?}` always double-quotes. Python prefers single quotes and
/// only switches to double when the string contains a single quote and
/// no double quote, in which case it switches rather than escaping.
fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            // C0 and C1 controls. Python also escapes a wider set of
            // non-printable Unicode, which no label in this database
            // contains; going further would mean reimplementing
            // `unicodedata` for a case that has never occurred.
            c if (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32)) => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// [`py_repr`] for a nullable column. `None` is the bare word, not
/// `'None'` — which is why `Observation` carries these as `Option` all
/// the way here instead of unwrapping to `""` at the query.
fn py_repr_opt(value: Option<&str>) -> String {
    value.map_or_else(|| "None".to_string(), py_repr)
}

fn label_suffix(label: Option<&str>) -> String {
    match label {
        Some(l) if !l.is_empty() => format!(" — {l}"),
        _ => String::new(),
    }
}

/// One row of `source revisions`, as its own function so the column
/// widths can be tested — they are the part of this command most likely
/// to drift, and the drift is one space.
///
/// Python's line is
///
/// ```text
/// f"  {rev:<14} {observed_at}  "
/// f"{h[:12] if h else '(deleted)  '}  "
/// f"{size if size is not None else '-'} bytes, "
/// f"{lines if lines is not None else '-'} lines"
/// ```
///
/// Two details are deliberate reproductions rather than choices:
///
/// - **The deleted placeholder is eleven characters** where a truncated
///   hash is twelve, so the size column sits one place left on a
///   deletion. Padding `(deleted)` to 12 lines the table up and
///   disagrees with Python on all 29 live rows that have no hash. This
///   port did exactly that until it was diffed.
/// - **A NULL size or line count is `-`**, not `None`. The same two
///   columns print `None` under `source snapshot --meta`, because that
///   command interpolates them with no fallback — see [`py_str_opt`].
///   One schema, two renderings, and both are on stdout.
fn revision_line(r: &templedb_db::Revision) -> String {
    let rev: String = r.revision.chars().take(12).collect();
    let hash: String = match &r.content_hash {
        Some(h) => h.chars().take(12).collect(),
        None => "(deleted)  ".to_string(),
    };
    let dash = |v: Option<i64>| v.map_or_else(|| "-".to_string(), |n| n.to_string());
    format!(
        "  {rev:<14} {}  {hash}  {} bytes, {} lines",
        r.observed_at,
        dash(r.file_size_bytes),
        dash(r.line_count)
    )
}

/// A nullable column the way an f-string interpolates it: `str(None)`
/// is the bare word `None`.
///
/// Ugly, and it is Python's `None` leaking into the output rather than a
/// considered choice of placeholder — but `source snapshot --meta` is a
/// labelled dump of a row, nothing is misreported by it, and the status
/// table claims the command is byte-identical. An earlier revision
/// printed `(none)` and `?` here, which is nicer and was a silent,
/// undocumented divergence in three fields.
///
/// This is `str`, not [`py_repr_opt`]'s `repr`: `entity observations`
/// prints `'text'` with quotes because Python builds that line with
/// `{!r}`, and this one has no quotes because `--meta` does not.
fn py_str_opt<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "None".to_string(), |x| x.to_string())
}

/// Group digits in threes with commas, as Python's `{:,}` does.
///
/// `project show` prints its line count that way, so the separators are
/// part of the output being diffed. Negative values keep the sign
/// outside the grouping, which is also what Python does — not that a
/// line count can be negative, but the function should not be the
/// reason anyone finds out.
fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if n < 0 {
        out.push('-');
    }
    for (i, ch) in digits.char_indices() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file headers must be cyan, not red and green. `---` starts
    /// with `-` and `+++` with `+`, so a colouriser that tests the
    /// single-character cases first gets both wrong — and the output
    /// still looks like a plausible coloured diff, which is why this is
    /// worth a test rather than a glance.
    #[test]
    fn diff_headers_are_cyan_not_red_and_green() {
        const CYAN: &str = "\x1b[36m";
        const RED: &str = "\x1b[31m";
        const GREEN: &str = "\x1b[32m";

        assert!(colorize_diff_line("--- a/x (abc12345)", true).starts_with(CYAN));
        assert!(colorize_diff_line("+++ b/x (def67890)", true).starts_with(CYAN));
        assert!(colorize_diff_line("@@ -1,3 +1,3 @@", true).starts_with(CYAN));
        assert!(colorize_diff_line("-removed", true).starts_with(RED));
        assert!(colorize_diff_line("+added", true).starts_with(GREEN));
        // A context line is untouched — no escape, and no reset either.
        assert_eq!(colorize_diff_line(" context", true), " context");
        // An empty context line (a blank line in the file) renders as
        // the single space difflib emits, uncoloured.
        assert_eq!(colorize_diff_line(" ", true), " ");
    }

    /// `--no-color` must leave every line exactly as difflib produced
    /// it, including the ones that would otherwise be painted.
    #[test]
    fn no_color_passes_every_line_through_unchanged() {
        for line in [
            "--- a/x (abc)",
            "+++ b/x (def)",
            "@@ -1 +1 @@",
            "-gone",
            "+new",
            " same",
        ] {
            assert_eq!(colorize_diff_line(line, false), line);
        }
    }

    fn rev(hash: Option<&str>, size: Option<i64>, lines: Option<i64>) -> templedb_db::Revision {
        templedb_db::Revision {
            revision: "ed5de8b09e24".into(),
            content_hash: hash.map(str::to_string),
            observed_at: "2026-10-07 20:36:44".into(),
            file_size_bytes: size,
            line_count: lines,
        }
    }

    /// The two lines below are copied from `templedb source revisions
    /// templedb CHANGELOG.md`, which is why they are asserted as whole
    /// strings rather than field by field: the thing being pinned is the
    /// run of spaces between the columns, and a field-wise test cannot
    /// see it.
    #[test]
    fn a_revision_line_matches_pythons_columns() {
        assert_eq!(
            revision_line(&rev(Some("f74e31da94bfaaaa"), Some(0), Some(12))),
            "  ed5de8b09e24   2026-10-07 20:36:44  f74e31da94bf  0 bytes, 12 lines"
        );
    }

    /// A deletion: `-` for both numbers, and the placeholder is one
    /// character *narrower* than a hash, so the size column shifts left.
    /// Padding `(deleted)` to 12 is the obvious thing to write and is
    /// wrong on all 29 live rows that reach this branch.
    #[test]
    fn a_deleted_revision_keeps_pythons_off_by_one_padding() {
        let line = revision_line(&rev(None, None, None));
        assert_eq!(
            line,
            "  ed5de8b09e24   2026-10-07 20:36:44  (deleted)    - bytes, - lines"
        );
        // Four spaces after the placeholder, not five.
        assert!(line.contains("(deleted)    -"));
        assert!(!line.contains("(deleted)     "));
    }

    /// A NULL line count alone, which is the common case: the blob is
    /// there and empty, so only one column falls back.
    #[test]
    fn a_null_line_count_alone_renders_one_dash() {
        assert_eq!(
            revision_line(&rev(Some("f74e31da94bf"), Some(0), None)),
            "  ed5de8b09e24   2026-10-07 20:36:44  f74e31da94bf  0 bytes, - lines"
        );
    }

    /// The same two columns print `None` under `--meta` and `-` here,
    /// because Python writes the two lines differently. Asserted
    /// together so a future simplification to one helper fails rather
    /// than silently picking one.
    #[test]
    fn meta_and_revisions_render_the_same_null_differently() {
        assert_eq!(py_str_opt(None::<i64>), "None");
        assert_eq!(py_str_opt(Some(12)), "12");
        assert_eq!(py_str_opt(None::<&str>), "None");
        assert!(revision_line(&rev(None, None, None)).contains("- bytes, - lines"));
    }

    #[test]
    fn entity_addresses_split_on_the_first_slash() {
        assert_eq!(split_entity("Machine/box1").unwrap(), ("Machine", "box1"));
        // StorePath refs are absolute paths; everything after the first
        // slash is the ref, leading slash included.
        assert_eq!(
            split_entity("StorePath//nix/store/abc").unwrap(),
            ("StorePath", "/nix/store/abc")
        );
        assert_eq!(
            split_entity("File/templedb/src/x.py").unwrap(),
            ("File", "templedb/src/x.py")
        );
        assert!(split_entity("Machine").is_err());
        // A leading slash would ask for the empty kind.
        assert!(split_entity("/box1").is_err());
    }

    #[test]
    fn via_parsing_drops_empty_segments() {
        assert_eq!(parse_via(None), Vec::<String>::new());
        assert_eq!(parse_via(Some("")), Vec::<String>::new());
        assert_eq!(parse_via(Some("ran")), vec!["ran"]);
        assert_eq!(
            parse_via(Some(" ran , installs ,")),
            vec!["ran", "installs"]
        );
    }

    /// The empty-result line is on stdout, so Python's `repr()` quoting
    /// is part of what gets diffed.
    #[test]
    fn query_echo_matches_python_repr_quoting() {
        assert_eq!(py_repr("plain"), "'plain'");
        assert_eq!(py_repr(""), "''");
        // A string containing a single quote switches to double quotes
        // rather than escaping, which is Python's rule.
        assert_eq!(py_repr("it's"), "\"it's\"");
        // Unless it also contains a double quote, in which case Python
        // keeps single quotes and escapes.
        assert_eq!(py_repr("it's \"x\""), "'it\\'s \"x\"'");
        assert_eq!(py_repr("a\\b"), "'a\\\\b'");
        // Control characters take their short escapes, not \xNN.
        assert_eq!(py_repr("a\nb\tc"), "'a\\nb\\tc'");
        assert_eq!(py_repr("\r"), "'\\r'");
        // And anything else non-printable is hex. A label carrying a
        // raw control byte would otherwise emit it to the terminal.
        assert_eq!(py_repr("\u{1}"), "'\\x01'");
        assert_eq!(py_repr("\u{7f}"), "'\\x7f'");
        // Non-ASCII is printable and passes through, as Python 3 does.
        assert_eq!(py_repr("héllo"), "'héllo'");
    }

    /// `entity observations` prints a NULL label as the bare word
    /// `None`, because Python's `!r` on `None` does. `'None'` would be
    /// indistinguishable from a label whose text is "None".
    #[test]
    fn null_columns_render_as_pythons_bare_none() {
        assert_eq!(py_repr_opt(None), "None");
        assert_eq!(py_repr_opt(Some("None")), "'None'");
        assert_eq!(py_repr_opt(Some("x")), "'x'");
    }

    /// `project show` prints its line count with Python's `{:,}`, so
    /// the separators are part of the diffed output.
    #[test]
    fn thousands_groups_like_python() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(1), "1");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(12345), "12,345");
        assert_eq!(thousands(1234567), "1,234,567");
        // The sign sits outside the grouping, as Python puts it.
        assert_eq!(thousands(-1234), "-1,234");
        assert_eq!(thousands(i64::MIN), "-9,223,372,036,854,775,808");
    }

    #[test]
    fn labels_render_only_when_present() {
        assert_eq!(label_suffix(None), "");
        assert_eq!(label_suffix(Some("")), "");
        assert_eq!(label_suffix(Some("gen 1")), " — gen 1");
    }

    /// `clap` configuration errors only surface at runtime, so assert
    /// the command tree is well-formed rather than discovering it on
    /// first use.
    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
