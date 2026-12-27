//! What `materialize` decides, with nothing it does.
//!
//! Step 5 of the tree layer is `materialize_from_db`, 353 lines that
//! write up to several hundred files, unlink an unbounded number, chmod
//! every one of them twice and then run four `git` subprocesses. It is
//! the first thing in this port that can lose a byte, and the design
//! document's verification recipe for it — digest the tree, run
//! Python's, restore, run the port's, compare — needs the port's write
//! half to exist before it says anything.
//!
//! This module is the half before that. It answers the whole question
//! `materialize` asks, as data:
//!
//! ```text
//! checkout_dir_for   which directory, built by hand and not resolved
//! conflicts          the `force = False` guard, which is a read
//! active_files       the rows that become files
//! deleted_paths      the rows that outrank a .gitignore match
//! sweep_walk         every path the stray sweep will look at
//! gitignored         `git check-ignore --stdin --no-index`
//! index_modes        `git ls-files -s -z`, which owns the exec bit
//! plan               write / unlink / preserve / rmdir, per path
//! ```
//!
//! Nothing here opens a file for writing, unlinks anything or calls
//! `chmod`. [`Plan`] is the destructive decision made visible, and the
//! step that applies it is a separate one.
//!
//! # Why the decision is worth landing without the write
//!
//! It is this port's standing move — step 26 took `file where`'s probe,
//! step 29 the resolver's read half, step 36 the classifier, step 42
//! `_scan_changes` — and the argument is sharper here than in any of
//! them, because the two incidents this layer is known for are both
//! *decisions* rather than writes. `.authinfo.gpg` was deleted because
//! `check-ignore` was asked the wrong question, and the 2026-09-24
//! `project_files` hard-delete started with a mirror-to-disk miss. In
//! both, the `unlink` call was correct for the set it was handed.
//!
//! It is also the only half that can be verified by the methods this
//! port already owns. Running Python's `materialize_from_db` against a
//! generated database in a temporary `HOME` produces a real tree, and a
//! plan is checkable against it with nothing written on this side: the
//! files that survive must be exactly the ones the plan writes and
//! preserves, the files that vanish exactly the ones it unlinks, the
//! exec bits exactly the ones it predicts. See
//! `tests/tree_parity.rs`.
//!
//! # The hardcoded path is reproduced, and that is a decision
//!
//! [`checkout_dir_for`] is `~/.config/templedb/checkouts/<slug>` with a
//! `SUDO_USER` fallback for the home directory, and it never consults
//! the `checkouts` table. Step 29 replaced exactly this shape in
//! `file where` — two mirror roots built by hand — with resolution
//! through that table, having measured the hardcoded paths wrong in
//! both directions at once. So the port now holds a resolver that is
//! *better* than the one `materialize` uses, and routing this through
//! it would make the two implementations write to different
//! directories on at least one live project: resolution **raises** for
//! `math` and `nixos_anywhere_vultr_woofs` while a materialised tree
//! sits at the canonical path, and 2 of the 14 directories under that
//! root are not projects at all.
//!
//! A "parity" improvement that destroys files is not one. The
//! divergence is upstream's to close; this reproduces the path.
//!
//! # Four behaviours reproduced rather than fixed
//!
//! 1. **The two `SKIP` sets disagree and only one of them can
//!    delete.** The sweep uses [`MATERIALIZE_SKIP_DIRS`] (13 names) and
//!    the scanner [`SCANNER_SKIP_DIRS`](crate::SCANNER_SKIP_DIRS) (18),
//!    so the sweep walks into `coverage/`, finds every file absent from
//!    the active set, and would unlink it. Step 38's argument for
//!    carrying two constants is this function; a shared set would have
//!    silently changed what gets deleted.
//!
//! 2. **`check-ignore` quotes a non-ASCII path and Python does not
//!    unquote it**, so a gitignored file with a non-ASCII name is swept
//!    rather than preserved. Measured below; an upstream bug, reported
//!    and not fixed here.
//!
//! 3. **One undecodable path in the index disables git's exec-bit
//!    authority for the whole run**, because `subprocess.run(…,
//!    text=True)` decodes strictly and the `except` around it clears
//!    the whole mapping.
//!
//! 4. **`content_type` is selected and never read.** The query names
//!    four columns and three reach a decision, which makes this the
//!    **fourth site** in this port where Python's query selects a
//!    column nothing reads — after `doctor history`'s two,
//!    `vcs log`'s one and `intent list`'s three, so **seven such
//!    columns across four sites**. Not carried, for the rule those
//!    three established: what the command *does* is a better guide to
//!    the subset than what the query selects.
//!
//! # `.resolve()` is not decoration, and it is live
//!
//! Python compares resolved absolute paths on both sides of the sweep —
//! `(checkout_dir / file_path).resolve()` against `path.resolve()` —
//! so a symlink is compared by where it points rather than by where it
//! sits. Measured 2026-11-25 over all 14 trees `materialize` can
//! target: **2,014 paths survive the `SKIP_DIRS` filter and 3 of them
//! are symlinks, all 3 in `woofs_projects` and all 3 pointing outside
//! the tree entirely** (`woofsDB/clientNotes-*.json` →
//! `/home/zach/poinkare/customerRecords/discard/`). All three are
//! tracked and active, so resolution and a lexical comparison agree on
//! every live path today.
//!
//! They agree because the symlinks are tracked. The case that
//! separates them is an **untracked** symlink pointing at a tracked
//! file: resolution calls it a database path and preserves it, a
//! lexical comparison calls it a stray and deletes it. Live exposure 0,
//! reached by the generated corpus in `tests/tree_parity.rs` instead —
//! which is step 44's technique and the reason [`realpath`] is a
//! reproduction of CPython's `posixpath.realpath` rather than a
//! `canonicalize` that would have refused the paths that do not exist
//! yet.
//!
//! # One walk where Python has three
//!
//! Upstream walks the tree three times — once for `check-ignore`'s
//! candidates, once for the sweep, once for the empty-directory
//! `rmdir` pass — and all three run *after* the files are written.
//! This walks once, before anything, and the equivalence is worth
//! stating because it is not obvious:
//!
//! * The candidate walk and the sweep walk differ from a pre-write walk
//!   by exactly the written files, and a written file is in `db_paths`,
//!   which both loops test first. So the outcome is identical.
//! * The `rmdir` walk sees the post-sweep tree, and there the
//!   difference is real: a directory that gains a written file is not
//!   empty, and a directory that loses its last stray is. [`Plan`]
//!   computes that state rather than observing it — a directory is
//!   removed exactly when no surviving entry lives anywhere beneath
//!   it, which is what bottom-up `rmdir` over an `is_dir()` list
//!   computes one level at a time.
//! * Pruning a `SKIP_DIRS`-named *directory* during the walk is
//!   equivalent to visiting it and filtering, because every path under
//!   it has that name as a component. A `SKIP_DIRS`-named **file** is
//!   not pruned and is filtered, which is the matching-rule difference
//!   step 38 found: the scanner prunes `dirs`, so only a directory can
//!   match, and this tests every part of a relative path including its
//!   last.
//!
//! # The effect, added 2026-11-25
//!
//! [`Plan::apply`] is the other half: the write loop,
//! [`ensure_writable`], the two `chmod` passes, the `unlink`s, the
//! `rmdir`s and the four `git` calls. [`materialize`] joins the two
//! and is `materialize_from_db` whole, including the two arms that
//! return `None` before anything is written.
//!
//! Three things about the join are worth stating here rather than in a
//! doc comment, because each is a place the two halves could have been
//! glued wrongly:
//!
//! 1. **The empty active set is a guard, and the read half did not
//!    have it.** `if not files: return None` sits *above* the mkdir and
//!    above the sweep, so a project whose every row is `deleted` leaves
//!    its checkout alone. [`plan_for`] has no such arm — it would
//!    happily plan zero writes and unlink every non-ignored file in the
//!    tree. The guard is in [`materialize`], where upstream has it, and
//!    [`plan_for`]'s own doc comment now says so. Found by porting the
//!    effect, which is the argument for the split working in the other
//!    direction too.
//!
//! 2. **The exec verdict is the plan's and is not recomputed.**
//!    Upstream runs `git ls-files -s` *after* the write loop; the plan
//!    ran it before. Nothing between them touches `.git/index` — a file
//!    write is not a stage — so the two readings are the same mapping,
//!    and the one call is dropped.
//!
//! 3. **The mode arithmetic is not.** `exec_bits = (current & 0o444) >>
//!    2` reads the mode of the file *as it now is*, which differs
//!    between a file the write loop created (`0o666 & ~umask`) and one
//!    it overwrote (whatever it had, with `u+w` added). So
//!    [`Plan::apply`] stats each file and does the arithmetic live; only
//!    the `want_exec` boolean comes from the plan.
//!
//! # What is still deliberately absent
//!
//! No command. Upstream's `materialize_from_db` is reachable from
//! `nixos generate-all`, `publish run` and the deploy paths — every one
//! of which writes the canonical checkouts `git-daemon` serves and
//! flake pins read. The parity sweep runs every command it knows
//! against the live database, so a `materialize` command would make the
//! gate itself destructive. The library function is the whole step; the
//! command waits for the design document's "scratch trees only"
//! constraint to be answered by something other than not having one.
//!
//! No conflict *rendering*: the two lists Python prints — ten to the
//! log and five to stderr — belong to the caller, and
//! [`Refusal::Conflicts`] carries the list rather than a rendering of
//! it.

use crate::store::Store;
use crate::tree::MATERIALIZE_SKIP_DIRS;
use crate::value::Value;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// What one `project_files` row becomes on disk.
///
/// Python's three-way `if` over two nullable columns, as a type. The
/// third arm is reachable: `content_blobs` can hold a row with neither
/// column populated — a hash that names nothing — and upstream writes
/// `b""` for it rather than skipping the file, so an empty file appears
/// where a hollow blob is current.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    /// `content_text` — written with `write_text(…, encoding='utf-8')`.
    Text(String),
    /// `content_blob` — written with `write_bytes(bytes(...))`.
    Blob(Vec<u8>),
    /// Neither column populated. `write_bytes(b"")`.
    Empty,
}

impl Payload {
    /// The bytes upstream writes.
    ///
    /// `write_text(s, encoding='utf-8')` and `write_bytes(s.encode())`
    /// differ in one respect that does not apply here: `write_text`
    /// uses the default newline translation, which on POSIX is none.
    pub fn bytes(&self) -> &[u8] {
        match self {
            Payload::Text(s) => s.as_bytes(),
            Payload::Blob(b) => b,
            Payload::Empty => &[],
        }
    }
}

/// One active file with current content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbFile {
    /// `project_files.file_path`, relative to the checkout.
    pub file_path: String,
    pub payload: Payload,
}

/// One file the plan will write, and the mode decision for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub file_path: String,
    /// `_apply_git_file_modes`' `want_exec`: git's index if it has an
    /// opinion, the content's first two bytes otherwise.
    pub exec: bool,
    /// Where that verdict came from. Not upstream's — upstream only
    /// counts how many modes it changed — and carried because the two
    /// sources answer differently and a plan that cannot say which one
    /// spoke is not reviewable.
    pub exec_from: ExecSource,
}

/// Which authority set [`Write::exec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecSource {
    /// `git ls-files -s` recorded a mode for this path.
    GitIndex,
    /// Git has never seen it; the first two bytes decide.
    Shebang,
}

/// Why a path is being removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// A `project_files` row with `status = 'deleted'`. Tested *before*
    /// the gitignore set on purpose: upstream's comment is that "a
    /// `status='deleted'` row IS an opinion", and the ordering is why
    /// `woofs_projects` stopped shipping a `TEST_ADMIN_PASSWORD` and a
    /// live `CLAUDE_API_KEY` that a same-commit ignore pattern had been
    /// preserving (2026-10-10).
    DbDeleted,
    /// On disk, not in the active set, not deleted, not ignored.
    Stale,
}

/// One path the sweep removes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub path: PathBuf,
    pub reason: Reason,
}

/// Everything `materialize` would do to one tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The directory, as [`checkout_dir_for`] builds it.
    pub root: PathBuf,
    /// In `file_path` order — see [`active_files`] for why the port has
    /// an order and Python does not.
    pub writes: Vec<Write>,
    /// Sorted by path. Python's order is the filesystem's and reaches
    /// no output: the sweep prints a count.
    pub unlinks: Vec<Removal>,
    /// Gitignored strays left alone — "not templedb's business".
    pub preserved: Vec<PathBuf>,
    /// Directories the `rmdir` pass removes, deepest first, which is
    /// Python's `len(parts)` descending with its ties ordered.
    pub empty_dirs: Vec<PathBuf>,
}

impl Plan {
    /// `written`, the number upstream puts in its log line and in the
    /// `git commit` message.
    pub fn written(&self) -> usize {
        self.writes.len()
    }

    /// `deleted`, the sweep's counter — both reasons, as upstream
    /// counts them.
    pub fn deleted(&self) -> usize {
        self.unlinks.len()
    }

    /// `preserved_ignored`.
    pub fn preserved_ignored(&self) -> usize {
        self.preserved.len()
    }
}

/// `SystemService._checkout_dir_for`, with the environment injected.
///
/// ```text
/// sudo_user = os.environ.get('SUDO_USER')
/// real_home = Path(f'/home/{sudo_user}') if sudo_user else Path.home()
/// return real_home / ".config" / "templedb" / "checkouts" / slug
/// ```
///
/// Three things in four lines are worth spelling out.
///
/// **`if sudo_user` is falsiness**, so `SUDO_USER=` — set and empty —
/// takes the `Path.home()` branch. A `get()` that returned `""` and a
/// missing variable are the same input here.
///
/// **`/home/{sudo_user}` is not the user's home directory**, it is that
/// string. `sudo -u nobody` would send this at `/home/nobody`
/// regardless of what `nobody`'s `pw_dir` is. Reproduced: the fallback
/// exists because `sudo` moves `HOME` and upstream wanted the invoking
/// user's tree, and guessing a layout is how it does that.
///
/// **`Path.home()` is `os.path.expanduser('~')`**, which tests
/// `'HOME' not in os.environ` rather than truthiness and then
/// `rstrip('/')`s the result, with `or '/'` behind it. So `HOME=`
/// resolves to `/` and `HOME=/x/` to `/x`. Both are reproduced, and
/// `home = None` means the variable is absent, which is the only case
/// that reaches the password database.
pub fn checkout_dir(slug: &str, sudo_user: Option<&str>, home: Option<&str>) -> PathBuf {
    let real_home = match sudo_user {
        Some(user) if !user.is_empty() => PathBuf::from(format!("/home/{user}")),
        _ => match home {
            // `userhome.rstrip('/')` and then `or '/'`: every trailing
            // separator goes, and a value that was nothing but
            // separators becomes the root.
            Some(h) => {
                let trimmed = h.trim_end_matches('/');
                if trimmed.is_empty() {
                    PathBuf::from("/")
                } else {
                    PathBuf::from(trimmed)
                }
            }
            // `pwd.getpwuid(os.getuid()).pw_dir`. Not reachable through
            // [`checkout_dir_for`], which always has a `HOME` under
            // every caller this port has, and left as the one input
            // this function cannot answer rather than guessed at.
            None => PathBuf::from("/"),
        },
    };
    real_home
        .join(".config")
        .join("templedb")
        .join("checkouts")
        .join(slug)
}

/// The same, reading the process environment.
///
/// One divergence, named because it is a *string* difference rather
/// than a different directory: `pathlib`'s `str()` collapses runs of
/// `/` and drops `.` components, and `PathBuf` keeps them. So a
/// `SUDO_USER` of `a//b` yields `/home/a/b` upstream and `/home/a//b`
/// here, naming the same directory. `SUDO_USER` holds a user name;
/// live exposure is 0 and the normalisation is not reproduced because
/// doing so would mean a second `normpath` whose only reader is a
/// value no `sudo` produces.
pub fn checkout_dir_for(slug: &str) -> PathBuf {
    let sudo = std::env::var("SUDO_USER").ok();
    let home = std::env::var("HOME").ok();
    checkout_dir(slug, sudo.as_deref(), home.as_deref())
}

/// The active set: every file `materialize` writes.
///
/// ```sql
/// SELECT pf.file_path, cb.content_text, cb.content_blob, cb.content_type
///   FROM project_files pf
///   JOIN file_contents fc ON fc.file_id = pf.id AND fc.is_current = 1
///   JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
///  WHERE pf.project_id = ? AND pf.status = 'active'
/// ```
///
/// Two differences from that text, both deliberate.
///
/// **`content_type` is not selected.** Nothing reads it: the write loop
/// tests the two content columns and `_apply_git_file_modes` takes
/// `file_path`. Fifth select-and-discard in this port, and the
/// mirrored subset gains nothing from it.
///
/// **`ORDER BY pf.file_path` is added**, and it changes output rather
/// than only presentation. Python's query has no `ORDER BY`, and the
/// sibling `check_checkout_conflicts` iterates the same unordered
/// result to build a list whose first ten go to the log and whose first
/// five go to stderr — so *which* conflicts a user is shown is the
/// engine's choice over there. `UNIQUE(project_id, file_path)` makes
/// the path a total key within a project, so one term suffices, and
/// this port has two backends whose unordered answers are free to
/// differ. Same argument as `intent list`'s tie-break and
/// `search files`'s.
///
/// The INNER JOIN is load-bearing and is why `notes.md` — active, with
/// no `file_contents` row — is absent from the result and therefore
/// absent from `db_paths`. A path-only row is a file `materialize`
/// cannot write and the sweep will not protect, which is the class
/// `_scan_changes`' third deletion guard exists for; see `scan.rs`.
pub fn active_files(store: &dyn Store, project_id: i64) -> Result<Vec<DbFile>> {
    let rows = store
        .query(
            "SELECT pf.file_path, cb.content_text, cb.content_blob
               FROM project_files pf
               JOIN file_contents fc
                 ON fc.file_id = pf.id AND fc.is_current = 1
               JOIN content_blobs cb
                 ON cb.hash_sha256 = fc.content_hash
              WHERE pf.project_id = ?1 AND pf.status = 'active'
              ORDER BY pf.file_path",
            &[Value::from(project_id)],
        )
        .context("reading the active file set to materialise")?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let file_path = row.get_string(0)?;
        // Python's order: text first, then blob, then the empty
        // fallback. A row with *both* columns populated is written from
        // `content_text`, which no writer produces and which the
        // ordering nevertheless decides.
        let payload = match row.get_opt_string(1)? {
            Some(text) => Payload::Text(text),
            None => match row.get_opt_blob(2)? {
                Some(blob) => Payload::Blob(blob),
                None => Payload::Empty,
            },
        };
        out.push(DbFile { file_path, payload });
    }
    Ok(out)
}

/// The paths a `status = 'deleted'` row names.
///
/// ```sql
/// SELECT file_path FROM project_files
///  WHERE project_id = ? AND status = 'deleted'
/// ```
///
/// `ORDER BY file_path` added for [`active_files`]' reason, though this
/// one becomes a set and the order reaches nothing. Live counts
/// 2026-11-25: 375 such rows across 9 projects, 292 of them `bza`'s
/// and 32 `templedb`'s — so the set is not a theoretical one, and on
/// `bza` it is comparable in size to the active set itself.
pub fn deleted_paths(store: &dyn Store, project_id: i64) -> Result<Vec<String>> {
    let rows = store
        .query(
            "SELECT file_path FROM project_files
              WHERE project_id = ?1 AND status = 'deleted'
              ORDER BY file_path",
            &[Value::from(project_id)],
        )
        .context("reading the deleted file set")?;
    rows.iter().map(|r| r.get_string(0)).collect()
}

/// `check_checkout_conflicts`: local edits a materialise would eat.
///
/// The `force = False` guard, and the only part of `materialize` that
/// already was a read. Returns the relative paths whose on-disk bytes
/// differ from the database's.
///
/// Four behaviours, all Python's:
///
/// * **A missing checkout is not a conflict.** `if not
///   checkout_dir.exists(): return []`, so the first materialise into a
///   fresh directory is never blocked.
/// * **A missing file is not a conflict.** An active row with nothing
///   on disk is an addition, not an overwrite.
/// * **An unreadable file is a conflict.** Python's `except Exception`
///   around the read appends the path, so a permission error or
///   undecodable bytes count as "differs" rather than as "same". That
///   is the safe direction for a guard that stops a write.
/// * **A hollow blob is never a conflict.** The third arm of the write
///   loop has no branch here: a row with neither content column
///   populated is skipped, so `materialize` will truncate that file to
///   empty and this guard will not mention it. Reproduced; it is the
///   one place the guard does not cover what the write does.
///
/// The text comparison is on the decoded string, matching
/// `read_text(encoding='utf-8')` against `content_text`, and the blob
/// comparison is on bytes. A UTF-8 decode failure is the unreadable
/// case above.
pub fn conflicts(store: &dyn Store, project_id: i64, checkout_dir: &Path) -> Result<Vec<String>> {
    if !checkout_dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for file in active_files(store, project_id)? {
        let path = checkout_dir.join(&file.file_path);
        if !path.exists() {
            continue;
        }
        let differs = match &file.payload {
            Payload::Text(text) => match std::fs::read(&path) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(local) => &local != text,
                    Err(_) => true,
                },
                Err(_) => true,
            },
            Payload::Blob(blob) => match std::fs::read(&path) {
                Ok(bytes) => &bytes != blob,
                Err(_) => true,
            },
            // No arm upstream, so no arm here.
            Payload::Empty => false,
        };
        if differs {
            out.push(file.file_path);
        }
    }
    Ok(out)
}

/// One directory, as the sweep sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Dir {
    /// Entries `is_file()` accepts, including symlinks to files.
    files: Vec<String>,
    /// Sub-directories the walk descended into.
    dirs: BTreeMap<String, Dir>,
    /// Entries present and untouchable: a `SKIP_DIRS`-named directory,
    /// a symlink to a directory, a broken symlink, a socket. None of
    /// them is a sweep candidate and `rmdir` removes none of them, so
    /// each one keeps its parent alive.
    held: Vec<String>,
}

/// Every path the sweep will look at, in one walk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Swept {
    root: PathBuf,
    tree: Dir,
}

impl Swept {
    /// The sweep's candidate list: `is_file()`, no `SKIP_DIRS`
    /// component, relative to the root.
    ///
    /// This is what `check-ignore` is fed, as `str(rel)` and in sorted
    /// order rather than the filesystem's. The order reaches git's
    /// output order, which reaches nothing: the result becomes a set.
    pub fn candidates(&self) -> Vec<String> {
        let mut out = Vec::new();
        collect_candidates(&self.tree, "", &mut out);
        out.sort();
        out
    }

    /// Every directory the walk descended into, relative to the root.
    ///
    /// Python's `rmdir` candidate list is this plus the symlinked
    /// directories `is_dir()` also accepts — which it then fails to
    /// remove. Those are [`Dir::held`] here, so this is the list of
    /// directories that *could* go, and [`Plan::empty_dirs`] is the
    /// subset that does. Exported for the oracle, which needs the
    /// before-and-after difference to compare against that subset.
    pub fn directories(&self) -> Vec<String> {
        let mut out = Vec::new();
        collect_dirs(&self.tree, "", &mut out);
        out.sort();
        out
    }
}

fn collect_dirs(dir: &Dir, prefix: &str, out: &mut Vec<String>) {
    for (name, sub) in &dir.dirs {
        let rel = format!("{prefix}{name}");
        out.push(rel.clone());
        collect_dirs(sub, &format!("{rel}/"), out);
    }
}

fn collect_candidates(dir: &Dir, prefix: &str, out: &mut Vec<String>) {
    for name in &dir.files {
        if !MATERIALIZE_SKIP_DIRS.contains(&name.as_str()) {
            out.push(format!("{prefix}{name}"));
        }
    }
    for (name, sub) in &dir.dirs {
        collect_candidates(sub, &format!("{prefix}{name}/"), out);
    }
}

/// `checkout_dir.rglob('*')`, once, with `SKIP_DIRS` pruned.
///
/// A missing root is an empty walk rather than an error, which is
/// Python's: `rglob` on a directory that does not exist yields nothing,
/// and the first materialise into a fresh path is exactly that case.
///
/// Symlinked directories are **not** descended into, matching
/// `pathlib.Path.glob`'s `recurse_symlinks=False` — the default since
/// 3.13 and the interpreter the reference binary runs. The link itself
/// is still an entry, and `is_dir()` follows it, so it lands in the
/// `rmdir` candidate list upstream and fails there with `ENOTDIR`. It
/// is [`Dir::held`] here instead of being listed and then refused.
pub fn sweep_walk(root: &Path) -> io::Result<Swept> {
    let tree = if root.is_dir() {
        walk_dir(root)?
    } else {
        Dir::default()
    };
    Ok(Swept {
        root: root.to_path_buf(),
        tree,
    })
}

fn walk_dir(dir: &Path) -> io::Result<Dir> {
    let mut out = Dir::default();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        // A directory that cannot be read. `rglob` swallows the error
        // and yields nothing from it; an unreadable directory is
        // therefore invisible to the sweep and keeps its parent alive,
        // which is what an empty `Dir` with the entry recorded by the
        // caller gives.
        Err(_) => return Ok(out),
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let link = entry.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        if path.is_file() {
            // `is_file()` follows links, so a symlink to a file is a
            // candidate and can be unlinked.
            out.files.push(name);
        } else if path.is_dir() {
            if link || MATERIALIZE_SKIP_DIRS.contains(&name.as_str()) {
                // A `SKIP_DIRS` directory is pruned, which is
                // equivalent to visiting it and filtering every path
                // under it on the component that named it. A symlinked
                // directory is not descended into at all.
                out.held.push(name);
            } else {
                out.dirs.insert(name, walk_dir(&path)?);
            }
        } else {
            // Neither: a broken symlink, a fifo, a socket. `is_file()`
            // and `is_dir()` both say no, so it appears in neither of
            // Python's two lists and nothing removes it.
            out.held.push(name);
        }
    }
    out.files.sort();
    out.held.sort();
    Ok(out)
}

/// `git ls-files -s -z`, as `path -> mode`.
///
/// Empty when the root is not a repository, when `git` is absent, or
/// when the output does not decode — all three are Python's `except`
/// or its `returncode != 0`, and all three mean the same thing: no
/// recorded opinion anywhere, so every file falls back to its shebang.
///
/// **The decode case is an upstream bug and is reproduced.**
/// `subprocess.run(…, text=True)` decodes strictly, so a single index
/// entry whose bytes are not UTF-8 raises inside `run`, the `except`
/// logs a warning and `git_modes` stays empty — and the exec bit of
/// every *other* file in the tree is then decided by its first two
/// bytes instead of by git. One undecodable path disables the
/// authority for the whole materialise. Reported, not fixed: the
/// alternative is to decode per entry, which is a behaviour change in
/// a function that sets file modes.
pub fn index_modes(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(output) = Command::new("git")
        .args(["ls-files", "-s", "-z"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return out;
    };
    if !output.status.success() {
        return out;
    }
    let Ok(text) = String::from_utf8(output.stdout) else {
        return out;
    };
    for entry in text.split('\0') {
        if entry.is_empty() {
            continue;
        }
        // Python's `meta, _, path = entry.partition('\t')`: an entry
        // with no tab yields an empty path, which the `if path and
        // parts` guard drops.
        let (meta, path) = match entry.split_once('\t') {
            Some(pair) => pair,
            None => continue,
        };
        let Some(mode) = meta.split_whitespace().next() else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        out.insert(path.to_string(), mode.to_string());
    }
    out
}

/// `git check-ignore --stdin --no-index`, as a set of resolved paths.
///
/// `--no-index` is the whole point and is why a reimplementation was
/// refused: without it a `git add -f`'d path counts as tracked and
/// therefore not ignored, and the sweep deletes it — which is the
/// `.authinfo.gpg` regression in its original form. Upstream's comment
/// says so.
///
/// Exit status 0 means at least one path matched and 1 means none;
/// anything else is logged upstream and treated as empty. Reproduced,
/// including that `git` being absent is the empty answer rather than
/// an error.
///
/// **A quoted path is not unquoted, and that is an upstream bug.**
/// `core.quotePath` defaults to true, so `check-ignore` prints
/// `"caf\303\251.txt"` for a non-ASCII name; Python resolves that
/// literal string against the checkout, gets a path nothing is at, and
/// the real file is swept rather than preserved. Measured 2026-11-25
/// across all 14 trees: **53 ignored paths, 0 of them quoted**, so the
/// bug is dormant on live data and reachable only by a non-ASCII — or
/// `"`- or newline-bearing — gitignored file name. Reported and
/// reproduced: fixing it here would preserve a file Python deletes,
/// and a divergence in a destructive function is a divergence either
/// way.
pub fn gitignored(root: &Path, candidates: &[String]) -> io::Result<BTreeSet<PathBuf>> {
    let mut out = BTreeSet::new();
    // Python's `if git_dir_check := (checkout_dir / ".git")` is a
    // walrus that is always truthy — a `Path` object — so the test that
    // decides anything is the `.exists()` one line below it. Dead
    // walrus reproduced as the one condition it leaves.
    if !root.join(".git").exists() {
        return Ok(out);
    }
    if candidates.is_empty() {
        return Ok(out);
    }
    let input = candidates.join("\n");
    let Ok(mut child) = Command::new("git")
        .args(["check-ignore", "--stdin", "--no-index"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        // No `git` at all. Python's `except Exception` leaves
        // `ignored_paths` empty, which means every gitignored stray
        // becomes a stale one — the destructive direction, and
        // reproduced because the alternative is a port that preserves
        // files upstream deletes.
        return Ok(out);
    };
    // The write goes on its own thread, and that is a correctness
    // requirement rather than tidiness. The input is one line per
    // candidate — 828 of them on the largest live tree — and
    // `check-ignore`'s output can be just as long, so writing it all
    // before reading any deadlocks as soon as either side exceeds a
    // pipe buffer. Python cannot hit this: `subprocess.run(input=…)`
    // goes through `communicate`, which multiplexes. A single-threaded
    // port of it would be a *defect* and not a divergence, so the
    // shape differs on purpose. `classify_parity.rs` found the same
    // thing by way of a 600-second timeout.
    //
    // The write's own error is dropped: a short write is `git` having
    // exited early, which the status check below reports, and which is
    // the EPIPE `communicate` swallows too.
    let stdin = child.stdin.take();
    let writer = std::thread::spawn(move || {
        if let Some(mut stdin) = stdin {
            use std::io::Write as _;
            let _ = stdin.write_all(input.as_bytes());
        }
    });
    let waited = child.wait_with_output();
    let _ = writer.join();
    let Ok(output) = waited else {
        return Ok(out);
    };
    match output.status.code() {
        Some(0) | Some(1) => {}
        _ => return Ok(out),
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        out.insert(realpath(&root.join(line)));
    }
    Ok(out)
}

/// Everything `materialize` would do, as data.
///
/// Pure except for the `lstat`/`readlink` [`realpath`] needs. The three
/// git answers are parameters rather than calls so that the decision is
/// testable without a repository — `checkouts.rs`'s injected `is_dir`
/// predicate, one module over.
pub fn plan(
    swept: &Swept,
    files: &[DbFile],
    deleted: &[String],
    ignored: &BTreeSet<PathBuf>,
    modes: &BTreeMap<String, String>,
) -> Plan {
    let root = &swept.root;

    // `db_paths` and `db_deleted_paths`, both resolved.
    let db_paths: BTreeSet<PathBuf> = files
        .iter()
        .map(|f| realpath(&root.join(&f.file_path)))
        .collect();
    let db_deleted: BTreeSet<PathBuf> = deleted.iter().map(|p| realpath(&root.join(p))).collect();

    let writes = files
        .iter()
        .map(|f| {
            let (exec, exec_from) = match modes.get(&f.file_path) {
                // `recorded == '100755'`: every other value — 100644,
                // 120000 for a symlink, 160000 for a gitlink — clears
                // the bit rather than leaving it alone.
                Some(mode) => (mode == "100755", ExecSource::GitIndex),
                // Python opens the file it has just written and reads
                // two bytes, so the shebang it tests is the database's
                // content and not whatever was on disk before. Read
                // from the payload here, which is the same bytes and
                // one fewer syscall.
                None => (f.payload.bytes().starts_with(b"#!"), ExecSource::Shebang),
            };
            Write {
                file_path: f.file_path.clone(),
                exec,
                exec_from,
            }
        })
        .collect();

    // The sweep, in Python's order of tests.
    let mut unlinks = Vec::new();
    let mut preserved = Vec::new();
    let mut survivors: BTreeSet<String> = BTreeSet::new();
    sweep(
        &swept.tree,
        root,
        "",
        &db_paths,
        &db_deleted,
        ignored,
        &mut unlinks,
        &mut preserved,
        &mut survivors,
    );
    unlinks.sort_by(|a, b| a.path.cmp(&b.path));
    preserved.sort();

    // Every directory a written file needs, which `mkdir(parents=True)`
    // creates before the sweep runs.
    for f in files {
        let mut acc = String::new();
        let parts: Vec<&str> = f.file_path.split('/').collect();
        for part in &parts[..parts.len().saturating_sub(1)] {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            survivors.insert(acc.clone());
        }
    }

    let mut empty_dirs = Vec::new();
    collect_empty(&swept.tree, root, "", &survivors, &mut empty_dirs);
    // Python's `key=lambda p: len(p.parts), reverse=True`. Ties are
    // the filesystem's there and the path's here; within one depth the
    // order cannot matter, because `rmdir` only ever removes an empty
    // directory and siblings are independent.
    empty_dirs.sort_by(|a: &PathBuf, b: &PathBuf| {
        b.components()
            .count()
            .cmp(&a.components().count())
            .then_with(|| a.cmp(b))
    });

    Plan {
        root: root.clone(),
        writes,
        unlinks,
        preserved,
        empty_dirs,
    }
}

/// The three-way decision, per candidate, in Python's test order.
#[allow(clippy::too_many_arguments)]
fn sweep(
    dir: &Dir,
    root: &Path,
    prefix: &str,
    db_paths: &BTreeSet<PathBuf>,
    db_deleted: &BTreeSet<PathBuf>,
    ignored: &BTreeSet<PathBuf>,
    unlinks: &mut Vec<Removal>,
    preserved: &mut Vec<PathBuf>,
    survivors: &mut BTreeSet<String>,
) {
    // Anything untouchable keeps every directory above it alive.
    for name in &dir.held {
        mark_alive(&format!("{prefix}{name}"), survivors);
    }
    for name in &dir.files {
        let rel = format!("{prefix}{name}");
        let abs = root.join(&rel);
        if MATERIALIZE_SKIP_DIRS.contains(&name.as_str()) {
            // A plain *file* named `build` or `target`. Filtered by the
            // `any(part in _SKIP_DIRS for part in rel.parts)` test,
            // which the scanner's `dirs[:]` pruning cannot express, so
            // it survives and holds its parent.
            mark_alive(&rel, survivors);
            continue;
        }
        let resolved = realpath(&abs);
        if db_paths.contains(&resolved) {
            mark_alive(&rel, survivors);
            continue;
        }
        if db_deleted.contains(&resolved) {
            unlinks.push(Removal {
                path: abs,
                reason: Reason::DbDeleted,
            });
            continue;
        }
        if ignored.contains(&resolved) {
            preserved.push(abs);
            mark_alive(&rel, survivors);
            continue;
        }
        unlinks.push(Removal {
            path: abs,
            reason: Reason::Stale,
        });
    }
    for (name, sub) in &dir.dirs {
        sweep(
            sub,
            root,
            &format!("{prefix}{name}/"),
            db_paths,
            db_deleted,
            ignored,
            unlinks,
            preserved,
            survivors,
        );
    }
}

/// Record every ancestor directory of a surviving entry.
fn mark_alive(rel: &str, survivors: &mut BTreeSet<String>) {
    let mut acc = String::new();
    let parts: Vec<&str> = rel.split('/').collect();
    for part in &parts[..parts.len().saturating_sub(1)] {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(part);
        survivors.insert(acc.clone());
    }
}

/// A directory is removed exactly when nothing survives beneath it.
///
/// Which is what bottom-up `rmdir` over an `is_dir()` list computes,
/// one level at a time: the deepest empty directory goes first, and its
/// parent becomes empty in time to be reached.
fn collect_empty(
    dir: &Dir,
    root: &Path,
    prefix: &str,
    survivors: &BTreeSet<String>,
    out: &mut Vec<PathBuf>,
) {
    for (name, sub) in &dir.dirs {
        let rel = format!("{prefix}{name}");
        if !survivors.contains(&rel) {
            out.push(root.join(&rel));
        }
        collect_empty(sub, root, &format!("{rel}/"), survivors, out);
    }
}

/// The whole decision for one project and one tree.
///
/// Four reads and two subprocesses, in the order `materialize` makes
/// them. The conflict guard is **not** here: it is the caller's
/// `force = False` branch and it returns before any of this.
///
/// **Two of upstream's three `None` arms are not here either, and one
/// of them matters.** `if not files: return None` sits above the mkdir
/// and above the sweep, so upstream leaves the checkout of a project
/// with no active rows completely alone. This function has no such arm:
/// hand it an empty active set and it returns a plan that writes
/// nothing and unlinks every non-ignored file in the tree. Applying
/// that plan would be a divergence in the destructive direction, which
/// is why the guard lives in [`materialize`] and why this doc comment
/// says so rather than leaving the arm to be noticed.
pub fn plan_for(store: &dyn Store, project_id: i64, root: &Path) -> Result<Plan> {
    let files = active_files(store, project_id)?;
    plan_from(store, project_id, root, &files)
}

/// [`plan_for`] with the active set already in hand.
///
/// Split out for [`materialize`], which needs the payloads to write and
/// would otherwise run the three-table join twice — 2,001 rows and
/// their content on the largest live tree.
fn plan_from(store: &dyn Store, project_id: i64, root: &Path, files: &[DbFile]) -> Result<Plan> {
    let deleted = deleted_paths(store, project_id)?;
    let swept = sweep_walk(root)
        .with_context(|| format!("walking {} for strays", root.to_string_lossy()))?;
    let ignored = gitignored(root, &swept.candidates()).with_context(|| {
        format!(
            "asking git which paths under {} are ignored",
            root.to_string_lossy()
        )
    })?;
    let modes = index_modes(root);
    Ok(plan(&swept, files, &deleted, &ignored, &modes))
}

// ---------------------------------------------------------------------
// The effect. Everything below here can destroy a file.
// ---------------------------------------------------------------------

/// What applying a [`Plan`] did, as upstream counts it.
///
/// Every field is a number upstream computes; three of them it only
/// logs, and one of them it does not count at all. The shape difference
/// is the usual one — a service logs, a library returns — and the
/// numbers are the same numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Materialized {
    /// The directory written, which is `materialize_from_db`'s return
    /// value on the success path.
    pub root: PathBuf,
    /// `written`. Always [`Plan::written`]: a failed write is fatal, so
    /// there is no arm in which this is smaller.
    pub written: usize,
    /// `_apply_git_file_modes`' return value — how many files the exec
    /// pass actually chmod'd, not how many it looked at.
    pub modes_changed: usize,
    /// How many files the re-lock pass cleared `0o222` on.
    ///
    /// Upstream counts nothing here, and the absence is why the field
    /// exists: the pass itself was missing long enough that 8 of 11
    /// canonical checkouts measured 100% writable on 2026-10-06, and a
    /// count is the shape of evidence that would have shown it.
    pub relocked: usize,
    /// `deleted` — and it is **successes**, not [`Plan::deleted`].
    /// Upstream increments inside the `try`, so an `unlink` that raises
    /// logs a warning and is not counted.
    pub deleted: usize,
    /// The paths whose `unlink` failed, which upstream logs one warning
    /// each for and then forgets. Carried so the caller can say which,
    /// since `deleted` being short of the plan says only how many.
    pub refused: Vec<PathBuf>,
    /// `preserved_ignored`.
    pub preserved_ignored: usize,
    /// How many of [`Plan::empty_dirs`] the `rmdir` pass removed.
    pub removed_dirs: usize,
    /// `.git` was absent, so `git init` ran and `git-daemon-export-ok`
    /// was created.
    pub initialised: bool,
    /// `git diff --cached --quiet` reported staged changes, so a commit
    /// was made. `false` is upstream's "avoid noisy empty commits" arm.
    pub committed: bool,
}

impl Materialized {
    /// Upstream's final log line, verbatim.
    ///
    /// ```text
    /// suffix = f" ({deleted} stale removed)" if deleted else ""
    /// f"Materialized {written} files to {checkout_dir}{suffix}"
    /// ```
    ///
    /// Reproduced as a string because the oracle compares against the
    /// real one: upstream's counters are captured off its own logger
    /// rather than recomputed, and a line is what there is to compare.
    pub fn log_line(&self) -> String {
        let suffix = if self.deleted > 0 {
            format!(" ({} stale removed)", self.deleted)
        } else {
            String::new()
        };
        format!(
            "Materialized {} files to {}{suffix}",
            self.written,
            self.root.to_string_lossy()
        )
    }

    /// The commit message upstream writes, which is a function of
    /// `written` alone.
    pub fn commit_message(written: usize) -> String {
        format!("TempleDB materialize ({written} files)")
    }
}

/// `materialize_from_db` returned `None` and wrote nothing.
///
/// Both arms are reads and both are above the `mkdir`, so this is the
/// outcome in which the tree is exactly as it was. That is the
/// distinction upstream cannot make — every one of its seven `None`
/// returns looks the same to a caller — and `nixos.py`'s own comment at
/// line 777 says so: "materialize_from_db() returns None for two very
/// different reasons". The port separates them because step 12's exit
/// codes made the same argument about a rejected mutation and a crashed
/// one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The active set is empty. `logger.warning("No files to
    /// materialize for {slug}")`, above the `mkdir` and above the
    /// sweep — so the checkout of a project whose every row is
    /// `deleted` is left alone rather than emptied.
    NoFiles,
    /// `force = false` and the tree differs from the database. The list
    /// is [`conflicts`]', which upstream prints ten of to its log and
    /// five of to stderr.
    Conflicts(Vec<String>),
}

/// What [`materialize`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The tree was written.
    Done(Materialized),
    /// Nothing was written, and which guard said so.
    Refused(Refusal),
}

/// A run that got far enough to change the tree and then failed.
///
/// Upstream returns `None` for all four, from two `except` clauses and
/// two explicit `return None`s. They are separated here for step 12's
/// reason, and because the four need different things done about them:
/// the first is a permission problem, the second a missing `git`, and
/// the last two mean the bytes on disk are right and **git has not
/// recorded them** — which is the state that pushes a previous head and
/// announces it as published.
#[derive(Debug)]
pub enum Failure {
    /// A `mkdir` or a file write raised. Python's `except
    /// PermissionError` and its `except Exception` both return `None`
    /// here; the first exists only so the log can say which it was.
    Write { path: PathBuf, error: io::Error },
    /// A `git` subprocess could not be started at all. `check = False`
    /// suppresses a non-zero *exit status*; a missing executable raises
    /// out of `subprocess.run` itself and reaches the outer `except`.
    Spawn { argv: String, error: io::Error },
    /// `git add -A` exited non-zero after the files were written.
    ///
    /// Fatal upstream since 2026-11-08, and `check = False` is still
    /// there — it is the explicit `return None` that makes it fatal. A
    /// read-only `.git` did exactly this: files correct on disk, git
    /// recording nothing, publish pushing the previous head.
    Stage { written: usize, stderr: String },
    /// `git commit` exited non-zero after the files were staged. Same
    /// 2026-11-08 change and the same consequence.
    Commit { written: usize, stderr: String },
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Write { path, error } => write!(
                f,
                "materialize could not write {}: {error}",
                path.to_string_lossy()
            ),
            Failure::Spawn { argv, error } => {
                write!(f, "materialize could not run `{argv}`: {error}")
            }
            Failure::Stage { written, stderr } => write!(
                f,
                "materialize wrote {written} files but `git add -A` failed: {stderr}. \
                 The files on disk are correct and git has not recorded them, so nothing \
                 downstream (mirror push, flake pin, git daemon) would see them"
            ),
            Failure::Commit { written, stderr } => write!(
                f,
                "materialize staged {written} files but `git commit` failed: {stderr}. \
                 Nothing downstream would ship them"
            ),
        }
    }
}

impl std::error::Error for Failure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Failure::Write { error, .. } | Failure::Spawn { error, .. } => Some(error),
            Failure::Stage { .. } | Failure::Commit { .. } => None,
        }
    }
}

/// `_ensure_writable`: add the owner-write bit, best effort.
///
/// Deliberately narrow, and the narrowness is upstream's point. It adds
/// `u+w` to a file that is already there, or to the **parent** of one
/// that is not, and does nothing else — unlocking the tree wholesale
/// would mean a crash mid-materialise retired the read-only guard
/// permanently.
///
/// Two details that are easy to transcribe wrongly:
///
/// * `path.exists()` follows symlinks and swallows every `OSError`, so
///   an unreadable parent and a missing file are the same input and
///   both take the parent branch. [`std::fs::metadata`] is the same
///   `stat` with the same two outcomes.
/// * the chmod is `path.chmod(mode | 0o200)` where `mode` is
///   `st_mode & 0o777`, so it **drops** setuid, setgid and sticky from
///   any file it unlocks. Reproduced rather than widened to `0o7777`:
///   the files this touches are database content and a mode this
///   function invents is one no caller asked for either way.
///
/// The directory case is the 2026-11-08 fix: creating a file needs the
/// write bit on the parent, not on the file, and `make_readonly()`
/// chmods directories to `0o555`.
pub fn ensure_writable(path: &Path) {
    if let Ok(meta) = std::fs::metadata(path) {
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o200 == 0 {
            let mut perms = meta.permissions();
            perms.set_mode(mode | 0o200);
            let _ = std::fs::set_permissions(path, perms);
        }
        return;
    }
    let Some(parent) = path.parent() else {
        return;
    };
    // `parent.is_dir()` rather than `exists()`, which is upstream's.
    let Ok(meta) = std::fs::metadata(parent) else {
        return;
    };
    if !meta.is_dir() {
        return;
    }
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o200 == 0 {
        let mut perms = meta.permissions();
        perms.set_mode(mode | 0o200);
        let _ = std::fs::set_permissions(parent, perms);
    }
}

/// `chmod` one file to a new permission word, keeping nothing else.
///
/// `os.chmod(path, st_mode | bits)` passes the file-type bits straight
/// through and the kernel ignores everything above `0o7777`, so the
/// arithmetic is done on the low twelve bits here and the comparison
/// that decides whether to call `chmod` at all is the same comparison.
fn chmod(path: &Path, mode: u32) -> io::Result<()> {
    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(mode);
    std::fs::set_permissions(path, perms)
}

/// `_apply_git_file_modes`' second half: the chmod, from the plan's
/// verdict. Returns `changed`.
///
/// The `git ls-files` call is **not** repeated — [`Plan`] holds its
/// answer, and nothing between the plan and here stages anything. What
/// is repeated is the arithmetic, because it reads the mode of the file
/// as the write loop just left it:
///
/// ```text
/// current   = stat().st_mode
/// exec_bits = (current & 0o444) >> 2
/// desired   = current | exec_bits   if want_exec
///             current & ~0o111      otherwise
/// ```
///
/// So the exec bit mirrors the *read* bits — which is what `chmod +x`
/// does and what git's `100755` means — and a file the owner alone can
/// read becomes executable by the owner alone.
///
/// Upstream's `except OSError: continue` around the shebang `open` has
/// no counterpart: the plan read the shebang from the payload, and the
/// payload is what the write loop just put on disk. Its other
/// `except OSError`, around the `stat` and the `chmod`, is a debug log
/// and is the silent skip here.
fn apply_git_file_modes(root: &Path, writes: &[Write]) -> usize {
    let mut changed = 0;
    for write in writes {
        let path = root.join(&write.file_path);
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let current = meta.permissions().mode() & 0o7777;
        let exec_bits = (current & 0o444) >> 2;
        let desired = if write.exec {
            current | exec_bits
        } else {
            current & !0o111
        };
        if desired != current && chmod(&path, desired).is_ok() {
            changed += 1;
        }
    }
    changed
}

/// The re-lock pass: clear every write bit the materialise added.
///
/// `mode & ~0o222` rather than `chmod 0o444`, and the ordering against
/// [`apply_git_file_modes`] is load-bearing both ways: the exec bit was
/// just restored from git and must survive, and re-locking first would
/// make that pass's `chmod` fail.
///
/// Returns how many files it changed. Upstream returns nothing and logs
/// nothing; see [`Materialized::relocked`] for why this counts.
fn relock(root: &Path, writes: &[Write]) -> usize {
    let mut relocked = 0;
    for write in writes {
        let path = root.join(&write.file_path);
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let mode = meta.permissions().mode() & 0o7777;
        if mode & 0o222 != 0 && chmod(&path, mode & !0o222).is_ok() {
            relocked += 1;
        }
    }
    relocked
}

/// One `git` subprocess with its output captured.
///
/// `stdin` is `/dev/null` where upstream inherits it. None of the four
/// calls reads stdin, so the difference reaches nothing — and it is
/// what [`index_modes`] already does, for the reason a library should
/// not be able to consume its caller's input.
fn git(root: &Path, args: &[&str]) -> std::result::Result<Output, Failure> {
    Command::new("git")
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| Failure::Spawn {
            argv: format!("git {}", args.join(" ")),
            error,
        })
}

/// `stderr` as upstream renders it into its log line.
fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_string()
}

impl Plan {
    /// Do it.
    ///
    /// Everything `materialize_from_db` does after the two guards, in
    /// upstream's order, which matters at three points: the exec pass
    /// is after the writes and before the re-lock, the `rmdir` sweep is
    /// after the `unlink` sweep, and the `git` calls are last so that
    /// `add -A` sees both the writes and the removals.
    ///
    /// `files` must be the active set this plan was built from —
    /// [`Plan`] carries each write's path and exec verdict but not its
    /// bytes, so that a plan stays something a human can read. The
    /// pairing is by index and is **asserted**: handing this a
    /// different list is the one way it could write the wrong bytes to
    /// the right path, and a panic is a better outcome for that than a
    /// materialise.
    ///
    /// Which failures are fatal is upstream's, not this port's, and the
    /// division is not the one a reader would guess: a write is fatal,
    /// an `unlink` is a warning, a `chmod` is a debug line, a failed
    /// `rmdir` is the normal case, `git init`'s exit status is ignored
    /// outright, and `git add` / `git commit` are fatal — the last two
    /// only since 2026-11-08. See [`Failure`].
    pub fn apply(&self, files: &[DbFile]) -> std::result::Result<Materialized, Failure> {
        assert_eq!(
            files.len(),
            self.writes.len(),
            "apply was handed {} rows for a plan with {} writes; it must be the \
             active set the plan was built from",
            files.len(),
            self.writes.len()
        );

        let fail = |path: &Path| {
            let path = path.to_path_buf();
            move |error| Failure::Write { path, error }
        };

        // `checkout_dir.mkdir(parents=True, exist_ok=True)`, after both
        // queries and before the first write.
        std::fs::create_dir_all(&self.root).map_err(fail(&self.root))?;

        for (row, write) in files.iter().zip(self.writes.iter()) {
            assert_eq!(
                row.file_path, write.file_path,
                "apply's row {} does not match the plan's write {}",
                row.file_path, write.file_path
            );
            let path = self.root.join(&row.file_path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(fail(parent))?;
            }
            ensure_writable(&path);
            // `write_text(s, encoding='utf-8')` and `write_bytes` are
            // the same open — `O_WRONLY|O_CREAT|O_TRUNC`, mode `0o666`
            // — and POSIX newline translation is none. So one call for
            // all three payload arms, including the hollow blob
            // upstream writes as `b""`.
            std::fs::write(&path, row.payload.bytes()).map_err(fail(&path))?;
        }

        let modes_changed = apply_git_file_modes(&self.root, &self.writes);
        let relocked = relock(&self.root, &self.writes);

        // The sweep. Both reasons unlink and both count into the same
        // counter; the plan's order is the path's where upstream's is
        // the filesystem's, which reaches only the order of the
        // warnings.
        let mut deleted = 0;
        let mut refused = Vec::new();
        for removal in &self.unlinks {
            ensure_writable(&removal.path);
            if std::fs::remove_file(&removal.path).is_ok() {
                deleted += 1;
            } else {
                refused.push(removal.path.clone());
            }
        }

        // The `rmdir` pass. [`Plan::empty_dirs`] is already the subset
        // that succeeds and is already deepest-first, so this attempts
        // what upstream attempts and succeeds where it succeeds; the
        // directories upstream tries and fails on are the ones not in
        // the list.
        let mut removed_dirs = 0;
        for dir in &self.empty_dirs {
            if std::fs::remove_dir(dir).is_ok() {
                removed_dirs += 1;
            }
        }

        // `git init`'s exit status is ignored upstream — `check=False`
        // and nothing reads the result. What is not ignored is the
        // `.touch()` on the next line, which raises
        // `FileNotFoundError` if `.git` is still absent, so a failed
        // `init` fails the run one statement later and by accident.
        let git_dir = self.root.join(".git");
        let mut initialised = false;
        if !git_dir.exists() {
            let _ = git(&self.root, &["init"])?;
            let marker = git_dir.join("git-daemon-export-ok");
            // `Path.touch(exist_ok=True)` tries `os.utime` first and
            // only falls through to `os.open(O_CREAT|O_WRONLY, 0o666)`
            // when that raises — so it **never truncates**, and
            // `truncate(false)` is the faithful spelling rather than
            // the one that silences the lint. Reaching here means
            // `.git` did not exist a statement ago, so the create arm
            // is the one Python takes too and the `utime` is the time
            // the create already gave it.
            std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&marker)
                .map_err(fail(&marker))?;
            initialised = true;
        }

        let add = git(&self.root, &["add", "-A"])?;
        if !add.status.success() {
            return Err(Failure::Stage {
                written: self.written(),
                stderr: stderr_of(&add),
            });
        }

        // `git diff --cached --quiet` exits 1 when the index differs
        // from `HEAD`. Upstream reads *any* non-zero as "there are
        // staged changes", which folds its 128 — a real error — into
        // the commit branch rather than into a failure. Reproduced.
        let diff = git(&self.root, &["diff", "--cached", "--quiet"])?;
        let mut committed = false;
        if !diff.status.success() {
            let message = Materialized::commit_message(self.written());
            let commit = Command::new("git")
                .args(["commit", "-m", &message])
                .current_dir(&self.root)
                // `env={**os.environ, …}`: four overrides on an
                // inherited environment, and no `GIT_AUTHOR_DATE` — so
                // the commit's timestamp is the clock's and the only
                // deterministic thing about it is its subject.
                .env("GIT_AUTHOR_NAME", "TempleDB")
                .env("GIT_AUTHOR_EMAIL", "templedb@localhost")
                .env("GIT_COMMITTER_NAME", "TempleDB")
                .env("GIT_COMMITTER_EMAIL", "templedb@localhost")
                .stdin(Stdio::null())
                .output()
                .map_err(|error| Failure::Spawn {
                    argv: "git commit".to_string(),
                    error,
                })?;
            if !commit.status.success() {
                // `(commit.stderr or commit.stdout)`: `git commit`
                // reports a rejected commit on *stdout*, so the
                // fallback is the message in the common case.
                let mut stderr = stderr_of(&commit);
                if stderr.is_empty() {
                    stderr = String::from_utf8_lossy(&commit.stdout).trim().to_string();
                }
                return Err(Failure::Commit {
                    written: self.written(),
                    stderr,
                });
            }
            committed = true;
        }

        Ok(Materialized {
            root: self.root.clone(),
            written: self.written(),
            modes_changed,
            relocked,
            deleted,
            refused,
            preserved_ignored: self.preserved_ignored(),
            removed_dirs,
            initialised,
            committed,
        })
    }
}

/// `SystemService.materialize_from_db(slug, force)`, whole.
///
/// The two halves joined, with upstream's guards in upstream's
/// positions. `project_id` stands in for the slug lookup, which is the
/// caller's everywhere else in this port — and for the third `None`
/// arm, since a project that does not exist has no id.
///
/// The order is upstream's and the first two steps are the reason this
/// function exists rather than `plan_for().apply()` being the whole
/// story:
///
/// 1. `if not force and checkout_dir.exists()` → [`conflicts`]. A
///    non-empty list is [`Refusal::Conflicts`] and nothing is written.
///    The `exists()` test is already inside [`conflicts`], which
///    answers the empty list for a tree that is not there.
/// 2. [`active_files`] → `if not files: return None`.
///    [`Refusal::NoFiles`], **above the mkdir and above the sweep**.
/// 3. the plan, then [`Plan::apply`].
///
/// Returns `Err` only where upstream's `None` means the tree has
/// already changed; see [`Failure`] and [`Refusal`] for the split.
pub fn materialize(
    store: &dyn Store,
    project_id: i64,
    root: &Path,
    force: bool,
) -> Result<Outcome> {
    if !force {
        let conflicting = conflicts(store, project_id, root)?;
        if !conflicting.is_empty() {
            return Ok(Outcome::Refused(Refusal::Conflicts(conflicting)));
        }
    }
    let files = active_files(store, project_id)?;
    if files.is_empty() {
        return Ok(Outcome::Refused(Refusal::NoFiles));
    }
    let plan = plan_from(store, project_id, root, &files)?;
    Ok(Outcome::Done(plan.apply(&files)?))
}

/// CPython's `posixpath.realpath(path, strict=False)`.
///
/// Reproduced rather than approximated, because `std::fs::canonicalize`
/// refuses a path that does not exist and half the paths compared here
/// are database rows that have not been written yet. The algorithm is
/// `_joinrealpath`'s, including its three behaviours that a naive
/// lexical normalisation does not have:
///
/// * `..` pops the **already-resolved** prefix, so a symlink followed
///   one component earlier decides where `..` lands.
/// * A symlink loop is not an error here: `strict=False` returns the
///   partially-resolved path with the rest appended unchanged.
/// * A component that does not exist is not an error either; the walk
///   continues lexically from there.
///
/// Why it matters is in the module header: the sweep compares resolved
/// paths on both sides, 3 live candidates are symlinks, and the
/// divergence between this and a lexical comparison deletes a file.
///
/// # The return is absolute, which it was not until step 59
///
/// CPython's function ends `return abspath(path)` and this one ended at
/// `_joinrealpath`, so a **relative** argument came back relative:
/// `realpath(".")` was `"."` where CPython's is the working directory.
/// Every caller inside this crate joins onto an absolute root, so the
/// omission reached exactly one call site — `materialize`'s refusal to
/// write a project's canonical checkout, which compares the requested
/// root against [`checkout_dir_for`]. Measured 2026-12-02 through the
/// shipping binary: an absolute `--root ~/.config/templedb/checkouts/
/// templedb-rust` is refused, and `--root .` from inside that same
/// directory **printed a 66-file plan**. The guard was a string compare
/// in all but name for the one spelling a shell makes easiest to type.
///
/// The tail is spelled as "prepend the working directory before the
/// walk" rather than as `abspath` after it, and the two are equal
/// here because `getcwd()` returns a path with no symlinks left in it:
/// the walk resolving a prefix that has nothing to resolve is the
/// identity, and `..` popping a symlink-free prefix is what CPython's
/// lexical `normpath` would have done anyway. Doing it before also
/// means `..` is handled in one place instead of two.
pub fn realpath(path: &Path) -> PathBuf {
    let mut seen: BTreeMap<PathBuf, Option<PathBuf>> = BTreeMap::new();
    // `abspath`'s `if not isabs(path): path = join(os.getcwd(), path)`,
    // hoisted ahead of the walk. A `getcwd` that fails leaves the old
    // behaviour, which is the only thing available and is still better
    // than a panic in a path comparison.
    let rooted = if path.is_absolute() {
        path.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    };
    let (resolved, _) = join_realpath(PathBuf::new(), &rooted, &mut seen);
    if resolved.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        resolved
    }
}

/// `_joinrealpath(path, rest, strict, seen)`, minus `strict`.
fn join_realpath(
    mut path: PathBuf,
    rest: &Path,
    seen: &mut BTreeMap<PathBuf, Option<PathBuf>>,
) -> (PathBuf, bool) {
    let mut queue: Vec<OsString> = Vec::new();
    let mut absolute = false;
    for component in rest.components() {
        match component {
            Component::RootDir => absolute = true,
            Component::CurDir => {}
            Component::ParentDir => queue.push(OsString::from("..")),
            Component::Normal(name) => queue.push(name.to_os_string()),
            // POSIX only; `Component::Prefix` cannot occur.
            Component::Prefix(_) => {}
        }
    }
    if absolute {
        path = PathBuf::from("/");
    }

    let mut index = 0;
    while index < queue.len() {
        let name = &queue[index];
        index += 1;
        if name == ".." {
            // Python's `path, name = split(path)`, with the
            // `join(path, pardir, pardir)` arm for a prefix that is
            // itself `..`.
            if path.as_os_str().is_empty() {
                path = PathBuf::from("..");
            } else {
                let tail = path
                    .file_name()
                    .map(|n| n.to_os_string())
                    .unwrap_or_default();
                let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
                if tail.is_empty() {
                    // `split('/')` gives `('/', '')`: the root absorbs
                    // `..` and stays the root.
                    path = PathBuf::from("/");
                } else if tail == ".." {
                    path = parent.join("..").join("..");
                } else {
                    path = parent;
                }
            }
            continue;
        }
        let newpath = path.join(name);
        let is_link = std::fs::symlink_metadata(&newpath)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if !is_link {
            path = newpath;
            continue;
        }
        match seen.get(&newpath) {
            Some(Some(known)) => {
                path = known.clone();
                continue;
            }
            Some(None) => {
                // A loop. `strict=False` gives up and returns the link
                // path with whatever is left joined on.
                let mut out = newpath;
                for part in &queue[index..] {
                    out.push(part);
                }
                return (out, false);
            }
            None => {}
        }
        seen.insert(newpath.clone(), None);
        let Ok(target) = std::fs::read_link(&newpath) else {
            // `os.readlink` raising after `lstat` said symlink is a
            // race. Python would propagate; treating it as a
            // non-symlink keeps the walk going, which is the same
            // answer the next `lstat` would give.
            path = newpath;
            continue;
        };
        let (next, ok) = join_realpath(path.clone(), &target, seen);
        if !ok {
            let mut out = next;
            for part in &queue[index..] {
                out.push(part);
            }
            return (out, false);
        }
        path = next.clone();
        seen.insert(newpath, Some(next));
    }
    (path, true)
}

/// `str(path)` for a path whose bytes may not be UTF-8.
///
/// Only used by the tests and by callers rendering a plan; kept here so
/// the one `OsStrExt` import has a reason beside it.
pub fn path_bytes(path: &Path) -> &[u8] {
    path.as_os_str().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdb::fixture;
    use std::fs;

    /// A scratch tree that cleans itself up.
    struct Tmp(PathBuf);

    impl Tmp {
        fn new(tag: &str) -> Self {
            Tmp(crate::scratch::claim(std::env::temp_dir().join(format!(
                "templedb-rs-materialize-{tag}-{}",
                std::process::id()
            ))))
        }

        fn file(&self, rel: &str, body: &[u8]) -> PathBuf {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, body).unwrap();
            path
        }

        fn dir(&self, rel: &str) -> PathBuf {
            let path = self.0.join(rel);
            fs::create_dir_all(&path).unwrap();
            path
        }

        fn link(&self, rel: &str, target: &str) -> PathBuf {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(target, &path).unwrap();
            path
        }

        fn root(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn text(path: &str, body: &str) -> DbFile {
        DbFile {
            file_path: path.to_string(),
            payload: Payload::Text(body.to_string()),
        }
    }

    fn plan_of(root: &Path, files: &[DbFile], deleted: &[String]) -> Plan {
        let swept = sweep_walk(root).unwrap();
        plan(&swept, files, deleted, &BTreeSet::new(), &BTreeMap::new())
    }

    /// `SUDO_USER` outranks `HOME`, and an empty one does not.
    #[test]
    fn the_checkout_directory_is_built_by_hand() {
        assert_eq!(
            checkout_dir("alpha", None, Some("/home/zach")),
            PathBuf::from("/home/zach/.config/templedb/checkouts/alpha")
        );
        assert_eq!(
            checkout_dir("alpha", Some("root"), Some("/home/zach")),
            PathBuf::from("/home/root/.config/templedb/checkouts/alpha")
        );
        // `if sudo_user` is falsiness: set-and-empty is the same input
        // as absent.
        assert_eq!(
            checkout_dir("alpha", Some(""), Some("/home/zach")),
            PathBuf::from("/home/zach/.config/templedb/checkouts/alpha")
        );
    }

    /// `expanduser` strips every trailing separator and `or '/'`
    /// catches what is left of a value that was only separators.
    #[test]
    fn an_empty_home_resolves_to_the_root() {
        assert_eq!(
            checkout_dir("a", None, Some("")),
            PathBuf::from("/.config/templedb/checkouts/a")
        );
        assert_eq!(
            checkout_dir("a", None, Some("///")),
            PathBuf::from("/.config/templedb/checkouts/a")
        );
        assert_eq!(
            checkout_dir("a", None, Some("/x/")),
            PathBuf::from("/x/.config/templedb/checkouts/a")
        );
    }

    /// The INNER JOIN drops a path-only row, and a deleted row with
    /// content is not in the active set.
    #[test]
    fn the_active_set_is_what_the_join_admits() {
        let store = fixture();
        let files = active_files(&store, 1).unwrap();
        let paths: Vec<&str> = files.iter().map(|f| f.file_path.as_str()).collect();
        // `notes.md` is active with no `file_contents` row; the three
        // `edit_mode` rows have none either; `gone.txt` has content and
        // is deleted.
        assert_eq!(paths, vec!["README.md", "src/main.rs"]);
        assert!(matches!(files[0].payload, Payload::Text(_)));
    }

    /// `content_blob` comes back as bytes and `content_text` as a
    /// string, and the text column is tested first.
    #[test]
    fn a_binary_row_is_a_blob_payload() {
        let store = fixture();
        let files = active_files(&store, 2).unwrap();
        let logo = files
            .iter()
            .find(|f| f.file_path == "logo.png")
            .expect("project 2 holds logo.png");
        assert_eq!(logo.payload, Payload::Blob(vec![0x89, 0x50, 0x4E, 0x47]));
    }

    #[test]
    fn the_deleted_set_is_the_other_status() {
        let store = fixture();
        assert_eq!(deleted_paths(&store, 1).unwrap(), vec!["gone.txt"]);
        assert!(deleted_paths(&store, 2).unwrap().is_empty());
    }

    /// Matching bytes are no conflict, differing bytes are, and a file
    /// that is not there is an addition.
    #[test]
    fn the_conflict_guard_compares_bytes() {
        let store = fixture();
        let tmp = Tmp::new("conflicts");
        // `src/main.rs` is `h-main`, three lines.
        tmp.file("src/main.rs", b"fn main() {}\nsecond\nthird\n");
        assert!(conflicts(&store, 1, tmp.root()).unwrap().is_empty());
        tmp.file("src/main.rs", b"edited\n");
        assert_eq!(
            conflicts(&store, 1, tmp.root()).unwrap(),
            vec!["src/main.rs"]
        );
        // README.md is absent from the tree: an addition, not a
        // conflict.
        assert!(!tmp.root().join("README.md").exists());
    }

    /// Undecodable bytes against a text row count as differing, which
    /// is the direction a guard that stops a write has to fail in.
    #[test]
    fn an_unreadable_file_is_a_conflict() {
        let store = fixture();
        let tmp = Tmp::new("undecodable");
        tmp.file("src/main.rs", &[0xff, 0xfe, 0x00]);
        assert_eq!(
            conflicts(&store, 1, tmp.root()).unwrap(),
            vec!["src/main.rs"]
        );
    }

    /// A checkout that does not exist blocks nothing.
    #[test]
    fn a_missing_checkout_has_no_conflicts() {
        let store = fixture();
        let missing = crate::scratch::claim_absent(
            std::env::temp_dir().join("templedb-rs-materialize-absent"),
        );
        assert!(conflicts(&store, 1, &missing).unwrap().is_empty());
    }

    /// The sweep's three outcomes, in Python's test order.
    #[test]
    fn a_db_deleted_row_outranks_a_gitignore_match() {
        let tmp = Tmp::new("precedence");
        tmp.file("keep.txt", b"");
        tmp.file("secret.env", b"");
        tmp.file("stray.txt", b"");
        let swept = sweep_walk(tmp.root()).unwrap();
        // Both `secret.env` and `stray.txt` are gitignored; only
        // `secret.env` also has a `status='deleted'` row.
        let ignored: BTreeSet<PathBuf> = ["secret.env", "stray.txt"]
            .iter()
            .map(|p| realpath(&tmp.root().join(p)))
            .collect();
        let got = plan(
            &swept,
            &[text("keep.txt", "")],
            &["secret.env".to_string()],
            &ignored,
            &BTreeMap::new(),
        );
        assert_eq!(got.unlinks.len(), 1);
        assert_eq!(got.unlinks[0].reason, Reason::DbDeleted);
        assert_eq!(got.unlinks[0].path, tmp.root().join("secret.env"));
        // `stray.txt` is ignored and not deleted, so it stays.
        assert_eq!(got.preserved, vec![tmp.root().join("stray.txt")]);
    }

    /// `SKIP_DIRS` is tested against every component of the relative
    /// path, so a *file* with one of those names is never swept —
    /// which the scanner's `dirs[:]` pruning cannot express.
    #[test]
    fn a_file_named_like_a_skip_dir_is_not_swept() {
        let tmp = Tmp::new("skipfile");
        tmp.file("build", b"a plain file");
        tmp.file("target/leftover.o", b"");
        tmp.file("stray.txt", b"");
        let got = plan_of(tmp.root(), &[], &[]);
        assert_eq!(
            got.unlinks
                .iter()
                .map(|u| u.path.clone())
                .collect::<Vec<_>>(),
            vec![tmp.root().join("stray.txt")]
        );
        // And the skipped file keeps the root alive, so nothing is
        // rmdir'd.
        assert!(got.empty_dirs.is_empty());
    }

    /// A directory is removed when nothing survives beneath it,
    /// deepest first, and a `SKIP_DIRS` directory holds its parent.
    #[test]
    fn the_rmdir_pass_is_deepest_first() {
        let tmp = Tmp::new("rmdir");
        tmp.file("a/b/stray.txt", b"");
        tmp.dir("c/d");
        tmp.dir("e/target");
        let got = plan_of(tmp.root(), &[], &[]);
        assert_eq!(
            got.empty_dirs,
            vec![
                tmp.root().join("a/b"),
                tmp.root().join("c/d"),
                tmp.root().join("a"),
                tmp.root().join("c"),
            ]
        );
        // `e` survives because `e/target` is skipped and therefore
        // never removed.
        assert!(!got.empty_dirs.contains(&tmp.root().join("e")));
    }

    /// A directory that receives a written file is not empty, even if
    /// everything that was in it is swept.
    #[test]
    fn a_written_file_keeps_its_directory() {
        let tmp = Tmp::new("writekeep");
        tmp.file("gen/old.txt", b"");
        let got = plan_of(tmp.root(), &[text("gen/new.txt", "x")], &[]);
        assert_eq!(got.unlinks.len(), 1);
        assert!(got.empty_dirs.is_empty());
    }

    /// An untracked symlink pointing at a tracked file is preserved,
    /// because both sides of the comparison are resolved. A lexical
    /// comparison would call it a stray and delete it.
    #[test]
    fn a_symlink_to_a_tracked_file_resolves_into_the_active_set() {
        let tmp = Tmp::new("symlink");
        tmp.file("real.txt", b"x");
        tmp.link("alias.txt", "real.txt");
        let got = plan_of(tmp.root(), &[text("real.txt", "x")], &[]);
        assert!(
            got.unlinks.is_empty(),
            "the alias resolves to a database path: {:?}",
            got.unlinks
        );
    }

    /// A symlink to a directory is in neither of Python's two lists:
    /// `is_file()` says no, `is_dir()` says yes and `rmdir` then fails
    /// with `ENOTDIR`. So it survives and holds its parent.
    #[test]
    fn a_symlinked_directory_survives_and_holds_its_parent() {
        let tmp = Tmp::new("linkdir");
        tmp.dir("real");
        tmp.file("real/x.txt", b"");
        tmp.link("here/alias", "../real");
        let got = plan_of(tmp.root(), &[], &[]);
        // `real/x.txt` is a stray; the link is not walked through, so
        // it is not reported twice.
        assert_eq!(got.unlinks.len(), 1);
        assert_eq!(got.unlinks[0].path, tmp.root().join("real/x.txt"));
        assert!(!got.empty_dirs.contains(&tmp.root().join("here")));
    }

    /// A broken symlink is neither a file nor a directory, so nothing
    /// removes it and its parent cannot be rmdir'd.
    #[test]
    fn a_broken_symlink_holds_its_parent() {
        let tmp = Tmp::new("broken");
        tmp.link("d/dangling", "nowhere-at-all");
        let got = plan_of(tmp.root(), &[], &[]);
        assert!(got.unlinks.is_empty());
        assert!(got.empty_dirs.is_empty());
    }

    /// Git's index wins where it has an opinion, and `100644` clears
    /// the bit rather than leaving it alone.
    #[test]
    fn the_index_decides_the_exec_bit_and_the_shebang_is_the_fallback() {
        let tmp = Tmp::new("execbit");
        let modes: BTreeMap<String, String> = [
            ("run.sh".to_string(), "100755".to_string()),
            ("plain.sh".to_string(), "100644".to_string()),
            ("link".to_string(), "120000".to_string()),
        ]
        .into_iter()
        .collect();
        let files = vec![
            text("run.sh", "no shebang here\n"),
            text("plain.sh", "#!/bin/sh\n"),
            text("link", "#!/bin/sh\n"),
            text("new.sh", "#!/bin/sh\n"),
            text("new.txt", "#not a shebang\n"),
        ];
        let swept = sweep_walk(tmp.root()).unwrap();
        let got = plan(&swept, &files, &[], &BTreeSet::new(), &modes);
        let by_path: BTreeMap<&str, &Write> = got
            .writes
            .iter()
            .map(|w| (w.file_path.as_str(), w))
            .collect();
        // Recorded 100755 with no shebang: executable anyway.
        assert!(by_path["run.sh"].exec);
        assert_eq!(by_path["run.sh"].exec_from, ExecSource::GitIndex);
        // Recorded 100644 with a shebang: not executable. The index
        // outranks the content.
        assert!(!by_path["plain.sh"].exec);
        // A gitlink or a symlink entry is not 100755, so the bit is
        // cleared.
        assert!(!by_path["link"].exec);
        // Unknown to git: the first two bytes decide.
        assert!(by_path["new.sh"].exec);
        assert_eq!(by_path["new.sh"].exec_from, ExecSource::Shebang);
        assert!(!by_path["new.txt"].exec);
    }

    /// The shebang is read from the database's bytes, not the disk's,
    /// because Python opens the file *after* writing it.
    #[test]
    fn the_shebang_comes_from_the_content_being_written() {
        let tmp = Tmp::new("shebangsource");
        // On disk: not a script. In the database: a script.
        tmp.file("s.sh", b"stale content\n");
        let got = plan_of(tmp.root(), &[text("s.sh", "#!/bin/sh\n")], &[]);
        assert!(got.writes[0].exec);
    }

    /// A hollow blob is an empty file and never a shebang.
    #[test]
    fn a_hollow_blob_writes_an_empty_file() {
        let tmp = Tmp::new("hollow");
        let files = vec![DbFile {
            file_path: "empty.txt".to_string(),
            payload: Payload::Empty,
        }];
        let got = plan_of(tmp.root(), &files, &[]);
        assert_eq!(got.written(), 1);
        assert!(!got.writes[0].exec);
        assert_eq!(Payload::Empty.bytes(), b"");
    }

    /// The candidate list is what `check-ignore` is fed: files only,
    /// relative, with the `SKIP_DIRS` components gone.
    #[test]
    fn the_candidate_list_is_the_filtered_file_set() {
        let tmp = Tmp::new("candidates");
        tmp.file("a.txt", b"");
        tmp.file("sub/b.txt", b"");
        tmp.file("node_modules/c.js", b"");
        tmp.file(".git/config", b"");
        tmp.dir("empty");
        let swept = sweep_walk(tmp.root()).unwrap();
        assert_eq!(swept.candidates(), vec!["a.txt", "sub/b.txt"]);
    }

    /// A root that is not there is an empty walk, which is the first
    /// materialise into a fresh path.
    #[test]
    fn a_missing_root_walks_to_nothing() {
        let missing = crate::scratch::claim_absent(
            std::env::temp_dir().join("templedb-rs-materialize-nowhere"),
        );
        let swept = sweep_walk(&missing).unwrap();
        assert!(swept.candidates().is_empty());
        let got = plan(
            &swept,
            &[text("a.txt", "x")],
            &[],
            &BTreeSet::new(),
            &BTreeMap::new(),
        );
        assert_eq!(got.written(), 1);
        assert!(got.unlinks.is_empty());
        assert!(got.empty_dirs.is_empty());
    }

    /// `..` pops the already-resolved prefix, which is the behaviour a
    /// lexical normalisation does not have.
    #[test]
    fn realpath_pops_the_resolved_prefix() {
        let tmp = Tmp::new("realpath");
        tmp.dir("real/deep");
        tmp.link("alias", "real/deep");
        // `alias/..` is `real`, not the tree root.
        let got = realpath(&tmp.root().join("alias/.."));
        assert_eq!(got, realpath(&tmp.root().join("real")));
        // A path that does not exist resolves lexically from where the
        // walk ran out.
        assert_eq!(
            realpath(&tmp.root().join("real/missing/./x")),
            tmp.root().join("real/missing/x")
        );
        // The root absorbs `..`.
        assert_eq!(realpath(Path::new("/../..")), PathBuf::from("/"));
    }

    /// A relative argument comes back absolute, which is CPython's
    /// trailing `abspath` and is what the canonical-checkout guard is
    /// made of.
    ///
    /// Asserted against `current_dir` rather than against a literal,
    /// because the test cannot choose the process's working directory
    /// without racing every other test in the binary — `set_current_dir`
    /// is process-wide. So this pins the *relation* (`"."` is the
    /// working directory, `"a/b"` is under it, a leading `..` pops it)
    /// and leaves the absolute value to the environment.
    ///
    /// The guard this protects: `materialize --root .` from inside
    /// `~/.config/templedb/checkouts/<slug>` printed a 66-file plan
    /// before this, because `"."` compared unequal to the absolute
    /// canonical path.
    #[test]
    fn realpath_absolutises_a_relative_argument() {
        let cwd = std::env::current_dir().expect("a working directory");
        assert_eq!(realpath(Path::new(".")), cwd);
        assert_eq!(realpath(Path::new("./")), cwd);
        assert_eq!(realpath(Path::new("a/b")), cwd.join("a/b"));
        // `..` pops the working directory, which is the one case that
        // needs the walk rather than a join — CPython reaches the same
        // answer through `normpath` afterwards.
        assert_eq!(
            realpath(Path::new("..")),
            cwd.parent().expect("a parent").to_path_buf()
        );
        // An absolute argument is untouched by the new tail.
        assert_eq!(realpath(Path::new("/tmp")), realpath(Path::new("/tmp")));
        assert!(realpath(Path::new("relative/thing")).is_absolute());
    }

    /// A symlink loop is not an error: `strict=False` returns the
    /// partially-resolved path with the remainder appended.
    #[test]
    fn realpath_survives_a_symlink_loop() {
        let tmp = Tmp::new("loop");
        tmp.link("a", "b");
        tmp.link("b", "a");
        let got = realpath(&tmp.root().join("a/x"));
        assert!(
            path_bytes(&got).ends_with(b"x"),
            "the remainder is appended: {got:?}"
        );
    }

    // --- the effect ---------------------------------------------------

    /// This file's permission word, low twelve bits.
    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    fn set_mode(path: &Path, mode: u32) {
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(mode);
        fs::set_permissions(path, perms).unwrap();
    }

    /// `git` is in the dev shell, and the four calls at the end of
    /// [`Plan::apply`] need it. The convention `edittree.rs` set is to
    /// skip rather than fail, because a unit test that needs a
    /// subprocess is one `nix flake check` has to be able to run.
    fn has_git() -> bool {
        if Command::new("git").arg("--version").output().is_err() {
            eprintln!("skipping: no git on PATH");
            return false;
        }
        true
    }

    /// `_ensure_writable` unlocks the file when it is there and the
    /// **parent** when it is not, and it drops the bits above `0o777`
    /// doing so.
    ///
    /// The sticky bit carries that last claim and setuid only repeats
    /// it. Nix's build sandbox filters syscalls and answers `EPERM` to
    /// any `chmod` naming setuid or setgid, by the file's owner
    /// included, so there the fixture cannot be built; it lets sticky
    /// through. An owner's `chmod u+s` is refused nowhere else this
    /// runs, so `EPERM` is the only error tolerated here.
    #[test]
    fn ensure_writable_unlocks_a_file_or_its_parent() {
        let tmp = Tmp::new("unlock");
        let locked = tmp.file("locked.txt", b"x");
        set_mode(&locked, 0o444);
        ensure_writable(&locked);
        assert_eq!(mode_of(&locked), 0o644);

        // The 2026-11-08 fix: a file that is not there yet needs the
        // write bit on its directory.
        let dir = tmp.dir("locked");
        set_mode(&dir, 0o555);
        ensure_writable(&dir.join("new.txt"));
        assert_eq!(mode_of(&dir), 0o755);

        // `mode = st_mode & 0o777` means the chmod it builds has none of
        // the three high bits in it, so unlocking a file clears them.
        let sticky = tmp.file("sticky.txt", b"x");
        set_mode(&sticky, 0o1444);
        ensure_writable(&sticky);
        assert_eq!(mode_of(&sticky), 0o644);

        let suid = tmp.file("suid.txt", b"x");
        match fs::set_permissions(&suid, fs::Permissions::from_mode(0o4444)) {
            Ok(()) => {
                ensure_writable(&suid);
                assert_eq!(mode_of(&suid), 0o644);
            }
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                eprintln!("setuid case not run: chmod u+s is filtered here");
            }
            Err(e) => panic!("chmod 4444 on a file this test owns: {e}"),
        }

        // Already writable: untouched, including the bits that would
        // have been dropped.
        let keep = tmp.file("keep.txt", b"x");
        set_mode(&keep, 0o1644);
        ensure_writable(&keep);
        assert_eq!(mode_of(&keep), 0o1644);
    }

    /// The exec pass mirrors the read bits rather than setting `0o111`,
    /// so an owner-only-readable file becomes owner-only-executable.
    #[test]
    fn the_exec_pass_mirrors_the_read_bits() {
        let tmp = Tmp::new("execbits");
        let wide = tmp.file("wide.sh", b"#!/bin/sh\n");
        set_mode(&wide, 0o644);
        let narrow = tmp.file("narrow.sh", b"#!/bin/sh\n");
        set_mode(&narrow, 0o600);
        let off = tmp.file("off.sh", b"#!/bin/sh\n");
        set_mode(&off, 0o755);

        let writes = vec![
            Write {
                file_path: "wide.sh".into(),
                exec: true,
                exec_from: ExecSource::Shebang,
            },
            Write {
                file_path: "narrow.sh".into(),
                exec: true,
                exec_from: ExecSource::Shebang,
            },
            Write {
                file_path: "off.sh".into(),
                exec: false,
                exec_from: ExecSource::GitIndex,
            },
        ];
        assert_eq!(apply_git_file_modes(tmp.root(), &writes), 3);
        assert_eq!(mode_of(&wide), 0o755);
        // `(0o600 & 0o444) >> 2` is `0o100`: group and other were not
        // readable, so they do not become executable.
        assert_eq!(mode_of(&narrow), 0o700);
        // `current & ~0o111`, which is what a `100644` in the index
        // means — clear the bit rather than leave it alone.
        assert_eq!(mode_of(&off), 0o644);
        // Idempotent: nothing left to change.
        assert_eq!(apply_git_file_modes(tmp.root(), &writes), 0);
        // A path that is not there is skipped, not an error.
        let missing = vec![Write {
            file_path: "nowhere.sh".into(),
            exec: true,
            exec_from: ExecSource::Shebang,
        }];
        assert_eq!(apply_git_file_modes(tmp.root(), &missing), 0);
    }

    /// The re-lock pass clears every write bit and keeps the exec bit
    /// the pass before it just restored.
    #[test]
    fn the_relock_pass_keeps_the_exec_bit() {
        let tmp = Tmp::new("relock");
        let script = tmp.file("run.sh", b"#!/bin/sh\n");
        set_mode(&script, 0o755);
        let plain = tmp.file("plain.txt", b"x");
        set_mode(&plain, 0o644);
        let already = tmp.file("already.txt", b"x");
        set_mode(&already, 0o444);

        let writes: Vec<Write> = ["run.sh", "plain.txt", "already.txt"]
            .iter()
            .map(|p| Write {
                file_path: (*p).to_string(),
                exec: false,
                exec_from: ExecSource::Shebang,
            })
            .collect();
        // Two of the three had a write bit.
        assert_eq!(relock(tmp.root(), &writes), 2);
        assert_eq!(mode_of(&script), 0o555);
        assert_eq!(mode_of(&plain), 0o444);
        assert_eq!(mode_of(&already), 0o444);
    }

    /// The whole effect over the fixture's project 1: the two writes
    /// land, the stray goes, the empty directory goes, and the tree is
    /// a git repository with one commit afterwards.
    #[test]
    fn apply_writes_the_active_set_and_sweeps_the_rest() {
        if !has_git() {
            return;
        }
        let store = fixture();
        let tmp = Tmp::new("apply");
        tmp.file("stray.txt", b"not in the database");
        tmp.file("gone.txt", b"deleted upstream");
        tmp.dir("hollow/inner");

        let files = active_files(&store, 1).unwrap();
        let plan = plan_of(tmp.root(), &files, &deleted_paths(&store, 1).unwrap());
        let done = plan.apply(&files).expect("the materialise");

        assert_eq!(done.written, 2);
        // `gone.txt` is the `status = 'deleted'` row and `stray.txt`
        // is absent from both sets; both unlink and both count into the
        // one counter.
        assert_eq!(done.deleted, 2);
        assert!(done.refused.is_empty());
        assert_eq!(done.removed_dirs, 2);
        assert!(done.initialised, "no `.git`, so `git init` ran");
        assert!(done.committed);
        assert_eq!(done.preserved_ignored, 0);

        assert!(tmp.root().join("README.md").is_file());
        assert!(!tmp.root().join("stray.txt").exists());
        assert!(!tmp.root().join("gone.txt").exists());
        assert!(!tmp.root().join("hollow").exists());
        assert!(tmp.root().join(".git/git-daemon-export-ok").is_file());

        // Every written file is read-only afterwards, which is the
        // re-lock pass: the guard that makes humans edit through
        // `templedb edit` survives its own materialise.
        for write in &plan.writes {
            assert_eq!(
                mode_of(&tmp.root().join(&write.file_path)) & 0o222,
                0,
                "{} is still writable",
                write.file_path
            );
        }
        assert_eq!(done.relocked, 2);

        // The commit subject is a function of `written`, and the index
        // holds exactly the active set.
        let subject = Command::new("git")
            .args(["log", "--format=%s"])
            .current_dir(tmp.root())
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&subject.stdout).trim(),
            "TempleDB materialize (2 files)"
        );
        assert_eq!(done.log_line(), {
            let mut s = format!("Materialized 2 files to {}", tmp.root().to_string_lossy());
            s.push_str(" (2 stale removed)");
            s
        });
    }

    /// A second apply of the same plan changes nothing, so there is
    /// nothing to commit — which is upstream's "avoid noisy empty
    /// commits" branch and the only thing `git diff --cached --quiet`
    /// decides.
    #[test]
    fn a_second_apply_stages_nothing_and_does_not_commit() {
        if !has_git() {
            return;
        }
        let store = fixture();
        let tmp = Tmp::new("idempotent");
        let files = active_files(&store, 1).unwrap();
        let first = plan_of(tmp.root(), &files, &[]);
        assert!(first.apply(&files).unwrap().committed);

        // Re-plan against the tree the first run left, which is what a
        // second `materialize` would do.
        let again = plan_of(tmp.root(), &files, &[]);
        let second = again.apply(&files).expect("the second materialise");
        assert!(!second.initialised, "`.git` is there now");
        assert!(
            !second.committed,
            "nothing changed, so there is no second commit"
        );
        assert_eq!(second.written, 2);
        assert_eq!(second.deleted, 0);
        // The write loop rewrote files the re-lock pass had made
        // read-only, which is exactly what `_ensure_writable` is for:
        // without it the second run dies with EACCES on the first file.
        assert_eq!(second.relocked, 2);
    }

    /// An `unlink` that fails is a warning, not a failure: the counter
    /// is short, the path is named, and the rest of the run proceeds.
    #[test]
    fn a_refused_unlink_is_not_fatal() {
        if !has_git() {
            return;
        }
        let store = fixture();
        let tmp = Tmp::new("refused");
        tmp.file("sealed/stray.txt", b"x");
        tmp.file("open/stray.txt", b"x");
        let files = active_files(&store, 1).unwrap();
        let plan = plan_of(tmp.root(), &files, &[]);
        assert_eq!(plan.deleted(), 2);
        // Clear the write bit on the *directory*, which is what stops
        // an unlink. `_ensure_writable` only unlocks the parent of a
        // path that does not exist, so it cannot rescue this one.
        set_mode(&tmp.root().join("sealed"), 0o555);

        let done = plan.apply(&files).expect("the run survives");
        assert_eq!(done.deleted, 1);
        assert_eq!(done.refused, vec![tmp.root().join("sealed/stray.txt")]);
        // And the counter upstream logs is the successes, so the log
        // line says one.
        assert!(done.log_line().ends_with("(1 stale removed)"));
        set_mode(&tmp.root().join("sealed"), 0o755);
    }

    /// The guard the read half did not have: an empty active set is a
    /// refusal, and the tree it would otherwise have emptied is intact.
    #[test]
    fn an_empty_active_set_refuses_before_the_sweep() {
        let store = fixture();
        let tmp = Tmp::new("nofiles");
        tmp.file("keep.txt", b"not templedb's to delete");
        // Project 3 in the fixture has no row the three-table join
        // admits.
        assert!(active_files(&store, 3).unwrap().is_empty());

        let got = materialize(&store, 3, tmp.root(), true).unwrap();
        assert_eq!(got, Outcome::Refused(Refusal::NoFiles));
        assert!(
            tmp.root().join("keep.txt").is_file(),
            "the refusal is above the sweep"
        );

        // What the plan would have done if the guard were not there,
        // asserted rather than described: this is the divergence the
        // guard closes.
        let would = plan_of(tmp.root(), &[], &[]);
        assert_eq!(would.deleted(), 1);
    }

    /// `force = false` refuses on a differing tree and writes nothing;
    /// `force = true` overwrites the same tree.
    #[test]
    fn the_force_guard_refuses_with_the_conflict_list() {
        if !has_git() {
            return;
        }
        let store = fixture();
        let tmp = Tmp::new("force");
        tmp.file("src/main.rs", b"locally edited\n");

        let refused = materialize(&store, 1, tmp.root(), false).unwrap();
        assert_eq!(
            refused,
            Outcome::Refused(Refusal::Conflicts(vec!["src/main.rs".to_string()]))
        );
        assert_eq!(
            fs::read(tmp.root().join("src/main.rs")).unwrap(),
            b"locally edited\n",
            "a refusal writes nothing"
        );

        let done = materialize(&store, 1, tmp.root(), true).unwrap();
        match done {
            Outcome::Done(m) => assert_eq!(m.written, 2),
            other => panic!("force should have written: {other:?}"),
        }
        assert_ne!(
            fs::read(tmp.root().join("src/main.rs")).unwrap(),
            b"locally edited\n"
        );
    }

    /// A write that cannot happen is fatal — and a **locked directory**
    /// is not one of those, which is the whole of the 2026-11-08 fix.
    ///
    /// The first half of this was written expecting a `0o555` parent to
    /// fail the run, which is what publish reported before that fix;
    /// `_ensure_writable`'s parent branch is exactly what makes it
    /// succeed now, so the test asserts the rescue rather than the
    /// failure. The arm that *is* fatal is the `mkdir` above it: a
    /// parent that is already a regular file cannot be made a
    /// directory, and upstream's `except Exception` turns that into
    /// `None`.
    #[test]
    fn a_locked_parent_is_rescued_and_a_file_parent_is_not() {
        if !has_git() {
            return;
        }
        let store = fixture();
        let files = active_files(&store, 1).unwrap();

        let tmp = Tmp::new("locked-parent");
        tmp.dir("src");
        set_mode(&tmp.root().join("src"), 0o555);
        let plan = plan_of(tmp.root(), &files, &[]);
        let done = plan
            .apply(&files)
            .expect("_ensure_writable unlocks the parent");
        assert_eq!(done.written, 2);
        assert!(tmp.root().join("src/main.rs").is_file());
        // The directory is left unlocked, which upstream's doc comment
        // says is deliberate: the files in it are still `0o444`.
        assert_eq!(mode_of(&tmp.root().join("src")), 0o755);

        let other = Tmp::new("file-parent");
        other.file("src", b"not a directory");
        let plan = plan_of(other.root(), &files, &[]);
        let err = plan
            .apply(&files)
            .expect_err("`mkdir` cannot make a regular file into a directory");
        match err {
            Failure::Write { path, .. } => assert_eq!(path, other.root().join("src")),
            other => panic!("wrong failure: {other}"),
        }
        // The write before it landed, which is why this is `Err` and
        // not a refusal.
        assert!(other.root().join("README.md").is_file());
    }

    /// `git add -A` failing is fatal, and the error says the files are
    /// on disk and git has not recorded them — which is the 2026-11-08
    /// change, where a cosmetic warning let publish push the previous
    /// head and announce it as published.
    #[test]
    fn a_failed_stage_is_fatal_and_says_the_files_are_written() {
        if !has_git() {
            return;
        }
        let store = fixture();
        let tmp = Tmp::new("sealed-git");
        // A `.git` that is a regular file: `exists()` is true so no
        // `init` runs, and `git add -A` then fails outright.
        tmp.file(".git", b"not a repository");
        let files = active_files(&store, 1).unwrap();
        let plan = plan_of(tmp.root(), &files, &[]);
        let err = plan.apply(&files).expect_err("`git add` cannot work here");
        match err {
            Failure::Stage { written, .. } => assert_eq!(written, 2),
            other => panic!("wrong failure: {other}"),
        }
        // The files really are on disk, which is what makes the
        // distinction worth drawing.
        assert!(tmp.root().join("README.md").is_file());
        assert!(
            format!("{err}").contains("git has not recorded them"),
            "the message is the one that stops a publish: {err}"
        );
    }
}
