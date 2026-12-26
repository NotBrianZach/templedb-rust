//! The tree digest, and the two `SKIP` sets that disagree.
//!
//! Step 1 of the tree layer's recommended order, and the only one of
//! its eight components that is not a command: a function that turns a
//! directory into one hex string, built so a tree *write* can be
//! verified the way step 15a's state digest made a database write
//! verifiable.
//!
//! # Why a digest has to come first
//!
//! Every step of this port before the tree layer was verified by
//! diffing stdout against Python's, and the seven database writes by
//! step 31's copy technique or by cross-read. Neither works on a tree.
//! `materialize`'s stdout is one log line; its effect is several
//! hundred file writes and an unbounded number of unlinks. There is no
//! table to digest, and "cross-read" means reading the tree, which is
//! the thing under test.
//!
//! The 2026-09-24 incident is what an unverified tree write looks
//! like: a mirror-to-disk miss let a refresh classify a staged file as
//! `deleted`, and the next commit hard-deleted its `project_files`
//! row — announcing `Files: 2` and committing one. So the digest is
//! not scaffolding for a later step, it is the precondition for one:
//! digest the tree, run Python's `materialize`, digest again; restore,
//! run the port's, digest; compare the two after-digests.
//!
//! # The membership rule is the whole difficulty
//!
//! A digest is a hash over a *set*, and choosing that set wrongly is
//! how this function would be useless rather than wrong. The rule here
//! is [`FileScanner.scan_directory`]'s, reproduced rather than
//! approximated, and the reason is written down in upstream's own
//! `newest_mtime` docstring: a probe that saw build output "would
//! report every tree as stale forever, which is the same as having no
//! cache at all". Measured 2026-11-21, this very workspace carries
//! **3.7 GB of `target/` beside 59 member files**. A digest over
//! everything-under-the-root would change on every `cargo build` and
//! would therefore never detect a materialize that lost a file.
//!
//! That docstring's own figures are stale — it says "a 5 GB `target/`
//! beside 49 tracked files" — and both have moved in opposite
//! directions. Reported upstream rather than fixed here, because the
//! sentence is load-bearing documentation rather than decoration,
//! which is the condition under which this project has decided a stale
//! count is worth correcting. It is this README's prose-count problem
//! one repository over.
//!
//! So the rule is reproduced in five parts, in Python's order, and
//! each one of them excludes files the next would have admitted:
//!
//! 1. `os.walk` with `dirs[:]` pruned by [`SCANNER_SKIP_DIRS`], and
//!    **directory symlinks not followed** — `os.walk`'s default. A
//!    symlink to a directory lands in `dirs` because
//!    `DirEntry.is_dir()` follows links, and is then not recursed into
//!    because `followlinks=False`, so it contributes nothing at all.
//!    Nix `result` symlinks are the live instance.
//! 2. Broken symlinks dropped, by `Path.exists()`, which follows.
//! 3. [`is_ignored_path`](crate::is_ignored_path) — checked *before*
//!    the git filter, so debris is dropped even in a repo that tracks
//!    it. Ported in step 36.
//! 4. The git file list, when the root holds a `.git`:
//!    `git ls-files --cached --others --exclude-standard`. See below.
//! 5. A type, or an authority. [`classify_path`](crate::classify_path)
//!    naming nothing is fatal to membership in a tree with no `.git`
//!    and harmless in one with it, because git tracking the path *is*
//!    the declaration that it belongs. The first case records the path
//!    in [`Tree::skipped`]; the second takes a generic type.
//!
//! and one more that upstream's own description of the scan omits and
//! that this module found by reading it:
//!
//! 6. **Readable, unless the type is in [`BINARY_ASSET_TYPES`]**.
//!    `scan_directory` reads every non-asset member for its component
//!    name and line count, and an `OSError` there is a bare
//!    `continue` — dropped, and *not* recorded in `skipped_files`,
//!    unlike the case above it. So an unreadable text file is invisible
//!    on both sides of a scan, which is the one membership rule that
//!    loses a file with nothing printed anywhere.
//!
//! # Shelling out to `git`, which is a decision rather than a shortcut
//!
//! The tree layer does not own its own rules: membership and ignore
//! semantics are delegated to the `git` binary in six separate
//! subprocess calls, so for the first time in this port **Python is not
//! the authority to diff against**. The design document's
//! recommendation is to ask the same binary the same question, and this
//! module takes it. There are good `.gitignore` crates and the argument
//! against them is the parity method rather than the difficulty: when a
//! reimplementation disagrees with Python there is no third party to
//! appeal to, because the thing both approximate is git's own
//! precedence — negation, directory-only patterns, nested
//! `.gitignore`s, and the `--no-index` override that exists in this
//! codebase specifically so a `git add -f`'d `.authinfo.gpg` still
//! counts as ignored. That file is also the layer's most famous
//! incident: `materialize` deleted it and broke a Nix build, and it was
//! a gitignore-semantics bug rather than a filesystem one.
//!
//! The cost is a runtime dependency on a `git` binary, which the
//! flake's dev shell already carries and the build sandbox does not.
//! That is why the git half of the membership rule is exercised by the
//! `#[ignore]`d oracle and not by `cargo test`: 0 of 209 edit
//! workspaces are git repos and 14 of 14 canonical checkouts are, so
//! the oracle covers both modes over real trees while the default test
//! run covers the mode that needs no subprocess. A machine with no
//! `git` at all is handled the way Python handles it — `_load_git_files`
//! swallows the failure and returns `None`, which selects the other
//! membership rule entirely.
//!
//! # The two `SKIP` sets, and why they are two
//!
//! [`SCANNER_SKIP_DIRS`] has 18 names and [`MATERIALIZE_SKIP_DIRS`]
//! has 13, and they are not nested: six names are the scanner's alone
//! and one is `materialize`'s alone. Measured against both Python
//! sources 2026-11-21 and asserted in both directions by the oracle, so
//! upstream merging them fails a test rather than quietly changing what
//! this port skips.
//!
//! The asymmetry has a direction and it is the bad one. The scanner
//! never walks into `coverage/`, so nothing under it ever reaches the
//! database; `materialize` *does* walk into it, finds every file absent
//! from the active set, and unlinks it. The only thing between a
//! `coverage/` directory and deletion is a `.gitignore` match — which
//! is why this has never been an incident, since all 14 trees
//! `materialize` can target are git repos with the usual ignores. It is
//! a guard that holds for a reason unrelated to why it was written.
//!
//! A single shared `SKIP_DIRS` here would be tidier, would read as a
//! cleanup, and would silently change which files `materialize`
//! deletes. So the port carries both, and `materialize` — step 5 — has
//! its set waiting rather than having to rediscover it.
//!
//! **The two also differ in their matching rule, which the design
//! document did not name.** The scanner prunes `dirs`, so only a
//! *directory* component can match; `materialize` tests
//! `any(part in _SKIP_DIRS for part in rel.parts)`, and a relative
//! path's last part is its file name. So a plain file named `build` or
//! `target` is a scan member and is invisible to `materialize`'s sweep,
//! which is to say preserved. Measured: **0 of the 81,532 live member
//! files across 224 trees** have any path component in
//! `MATERIALIZE_SKIP_DIRS`, so the divergence is dormant — and dormant
//! in the safe direction, since being skipped by the sweep means not
//! being deleted. Recorded because a port that shared one matching rule
//! between the two sets would be wrong here with nothing to show it.
//!
//! # The record the walk returns, which is step 2
//!
//! [`walk_tree`] answers the digest's question — which paths, with what
//! bytes — and that is a strict subset of what `scan_directory` returns.
//! [`scan_directory`] here answers the whole of it: Python's
//! `ScannedFile`, which is [`ScannedFile`], carrying a file type, a
//! component name and a line count as well as the two paths.
//!
//! **One walk, two projections, and the sharing is the point.** Step 1's
//! argument was that the digest must share the scan's membership rule
//! rather than approximate it; the same argument applies in reverse once
//! the scan exists, so both public functions are thin wrappers over one
//! private walk and a [`Work`] flag that decides only what extra work is
//! done *per accepted member*. Membership itself has one implementation
//! and cannot drift between the two.
//!
//! Three of the record's fields are not a function of the path, and each
//! one is a reproduction of a CPython behaviour rather than of a
//! TempleDB one:
//!
//! * **The decode.** Python reads with
//!   `read_text(encoding='utf-8', errors='ignore')`, and `'ignore'`
//!   *deletes* an invalid sequence where Rust's `from_utf8_lossy`
//!   *replaces* it with `U+FFFD`. Those are not the same string and the
//!   difference is visible in a captured group — see
//!   [`decode_utf8_ignoring_errors`].
//! * **The line count.** `len(content.splitlines())`, and
//!   `str.splitlines` breaks on **eleven** boundaries where Rust's
//!   `str::lines` breaks on two. See [`count_lines`], which also records
//!   that this is *not* the line count the rest of this port uses.
//! * **The component name.** Six ordered regex tables selected by
//!   `Path.suffix`, falling back to `Path.stem`. Both of those pathlib
//!   properties changed definition in CPython 3.13 and the patterns use
//!   `\w` and `\s`, whose meanings in Python's `re` are not the
//!   meanings the `regex` crate gives them. See
//!   [`extract_component_name`].
//!
//! # What consumes the record, measured rather than assumed
//!
//! Four places upstream call `scan_directory`, and **three of them read
//! `relative_path` and nothing else**: `commit.py`'s `_scan_changes`,
//! `checkout.py`'s `--force` stray purge, and `checkout.py`'s
//! uncommitted-changes probe. The only consumer of `component_name`,
//! `lines_of_code` and `file_type` is `importer/__init__.py`'s
//! `import_files`, the bulk project importer — which is not reachable
//! from any `templedb` subcommand this port has to match.
//!
//! `templedb commit <slug> <dir>` is the sharp case: it takes the
//! scanner's member list and then computes `component_name` for itself
//! as `Path(change.file_path).stem`, never calling
//! `extract_component_name`, and writes no `lines_of_code` at all. So
//! the two functions this step ports are, on the CLI path, **dead** —
//! and they are ported anyway, for the reason [`MATERIALIZE_SKIP_DIRS`]
//! is carried with no caller: the record is what a scan *is*, a later
//! consumer that needs it must not have to rediscover it, and the moment
//! to establish what a field means is before something depends on the
//! wrong answer.
//!
//! # The third projection, which is a different membership rule
//!
//! Step 3 added [`untracked_in_tree`], and it is the first caller for
//! which the sentence above — "a [`Work`] flag that decides only what
//! extra work is done *per accepted member*" — is **false**.
//! `checkout_repository.py`'s `_untracked_in_tree` does not call
//! `scan_directory`; it reimplements the walk. Against the scan it
//! leaves two of the six rules untouched, widens one, changes three,
//! and adds one the scan has no equivalent for — which is every row of
//! the table below, and the arithmetic is spelled out because the first
//! draft of this header said "keeps four of the six and changes three"
//! and no reader checked it against the table directly underneath:
//!
//! | rule | scan | untracked |
//! |---|---|---|
//! | 1 `SKIP_DIRS`, no link-dirs | same | **plus** other checkouts' roots |
//! | 2 broken symlink dropped | same | same |
//! | 2.5 already-tracked dropped | — | **new** |
//! | 3 [`is_ignored_path`](crate::is_ignored_path) | same | same |
//! | 4 `git ls-files` | filters | **never consulted** |
//! | 5 type, or an authority | generic in a repo | **always dropped** |
//! | 6 readable | drops a text file | **never reads** |
//!
//! The walk is shared anyway, and the three differences are three
//! conditions rather than three lines of a second traversal, because
//! step 1's argument survives the change of shape: a tree walk written
//! twice drifts on precisely the directory one copy learns to prune. So
//! [`Work::Untracked`] is a membership flag as well as a projection
//! flag, which is stated here rather than left for a reader to infer
//! from the arms — the previous two values are not, and the asymmetry is
//! real.
//!
//! Rule 4 needs no condition at all, which is the one piece of luck in
//! it: passing `None` for the git list makes rule 4 inert *and* selects
//! rule 5's dropping arm, and those are exactly the two behaviours
//! `_untracked_in_tree` wants. Upstream gets there by a different
//! route — it constructs a `FileScanner`, which runs `git ls-files` in
//! its constructor, and then never reads the list. This port does not
//! run it: measured over the 215 extant edit trees on 2026-11-22, that
//! is 215 subprocesses whose output cannot reach the answer. A
//! cost-only divergence, named because the reasoning that makes it
//! cost-only is the reasoning a future change could invalidate.
//!
//! [`FileScanner.scan_directory`]: # "importer/scanner.py in the
//!     installed templedb package — the oracle imports it rather than
//!     restating it"

use std::collections::BTreeSet;
use std::io;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use regex::Regex;
use sha2::{Digest, Sha256};

use crate::classify::{classify_path, is_ignored_path};

/// `scanner.py`'s `SKIP_DIRS`, in its order.
///
/// A slice rather than a set, and in source order rather than sorted,
/// for `classify.rs`'s reason: the table diffs against `scanner.py`
/// line by line, so a transcription error is a visible textual
/// difference. The lookup is linear over 18 short strings, which is
/// cheaper than hashing the name would be.
///
/// Python's trailing comment is kept on the entries it belongs to: the
/// last three are named as project-specific build artifacts, which is
/// why `library` and `usrlib` are in a list that otherwise reads as
/// generic.
#[rustfmt::skip]
pub const SCANNER_SKIP_DIRS: &[&str] = &[
    "node_modules", ".git", "venv", "__pycache__",
    "dist", "build", ".direnv", ".next", ".open-next", ".wrangler", "target",
    ".pytest_cache", "coverage", ".venv", "env",
    "bzaenv", "library", "usrlib",  // Project-specific build artifacts
];

/// `system_service.py`'s `_SKIP_DIRS`, the set `materialize`'s stray
/// sweep will not delete inside.
///
/// Carried here with no caller in this port, which is the one place
/// this module is ahead of the commands rather than behind them.
/// `materialize` is step 5 and the set is step 1's deliverable for the
/// reason the module header gives: a shared constant is the tidy
/// mistake, and the only moment to refuse it is before the second
/// consumer exists.
///
/// Upstream it is a local inside `materialize_from_db` rather than a
/// module constant, so the oracle extracts it from the function's
/// source by `ast` instead of importing it.
#[rustfmt::skip]
pub const MATERIALIZE_SKIP_DIRS: &[&str] = &[
    ".git", "node_modules", ".next", ".open-next", ".wrangler",
    ".turbo", ".direnv", "dist", "build", "target",
    "__pycache__", ".venv", "venv",
];

/// `scanner.py`'s `BINARY_ASSET_TYPES`.
///
/// Membership consults it for one reason only: a member of one of
/// these types is never read by `scan_directory`, so it survives being
/// unreadable and every other member does not. Upstream's own comment
/// explains the skip as "ContentStore will read them as bytes", which
/// is about where the content goes rather than about membership — the
/// membership consequence is a side effect of the optimisation and is
/// the sixth rule in the module header.
///
/// `binary_asset` is in the set *and* is the generic type a git-tracked
/// unrecognised binary file receives, so the fallback can land inside
/// it. Reproduced rather than tidied: that is what makes a tracked
/// unreadable binary a member while a tracked unreadable text file is
/// not.
#[rustfmt::skip]
pub const BINARY_ASSET_TYPES: &[&str] = &[
    "image_svg", "image_png", "image_jpg", "image_gif", "image_webp", "image_ico",
    "font", "pdf", "wasm", "audio", "video", "archive", "binary_asset",
    "binary_encrypted",
];

/// `scanner.py`'s `GENERIC_BINARY_TYPE`.
///
/// The text half is [`GENERIC_TEXT_TYPE`](crate::GENERIC_TEXT_TYPE),
/// which `classify.rs` already exports because `file retype` names it.
/// This one has no reader outside the scan.
pub const GENERIC_BINARY_TYPE: &str = "binary_asset";

/// Python's `ScannedFile`, field for field.
///
/// The record `FileScanner.scan_directory` returns, which is step 2's
/// deliverable. Six fields, two of which are the same path written two
/// ways because Python's dataclass holds both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedFile {
    /// `str(file_path)` — the resolved root joined with
    /// [`Self::relative_path`].
    ///
    /// Absolute because Python's is: `FileScanner.__init__` does
    /// `Path(project_root).resolve()` and `os.walk` builds every path
    /// from that, so a scanner constructed with a relative path or a
    /// path through a symlink still reports absolute, resolved paths.
    /// [`scan_directory`] canonicalises the root for the same reason,
    /// which is the one way it differs from [`walk_tree`] — that one
    /// reports [`Tree::root`] as given, because a digest is over
    /// relative paths and never needs the question answered.
    pub absolute_path: String,
    /// Path relative to the tree root, `/`-separated.
    pub relative_path: String,
    /// The final component of the path.
    ///
    /// Python's is the `file_name` from `os.walk`'s third element, not
    /// `Path.name`, and for a path that has one they are the same
    /// string.
    pub file_name: String,
    /// `classify_path`'s answer, or one of the two generic types.
    ///
    /// `&'static str` rather than `String` because every value comes
    /// from a table in this crate: `classify.rs`'s pattern list,
    /// [`GENERIC_BINARY_TYPE`] or
    /// [`GENERIC_TEXT_TYPE`](crate::GENERIC_TEXT_TYPE). Nothing reads a
    /// type name out of the database to put here, and if something ever
    /// does this field is where the change should be felt.
    pub file_type: &'static str,
    /// [`extract_component_name`]'s answer, or `None` for a member whose
    /// type is in [`BINARY_ASSET_TYPES`].
    ///
    /// `Option` because Python's is `Optional[str]` and the `None` is
    /// load-bearing: it means "not analysed", which is a different claim
    /// from "analysed and the name is empty". An asset's bytes are never
    /// read, so there is nothing to have extracted a name from.
    pub component_name: Option<String>,
    /// [`count_lines`]'s answer, or `0` for an asset type.
    ///
    /// Zero for an asset for the same reason the name is `None`, and
    /// Python writes the literal `0` there rather than counting
    /// anything. The two cases are not distinguishable in this field and
    /// are distinguishable in the one above it, which is why that one is
    /// an `Option` and this one is not.
    pub lines_of_code: usize,
}

/// What [`scan_directory`] returns: Python's `scan_directory` result
/// together with the `skipped_files` it leaves on the scanner.
///
/// Both halves, because upstream's own comment is the argument for it —
/// "a scan that drops a file and reports success is indistinguishable
/// from one that had nothing to drop" — and because a `FileScanner` is
/// an object that keeps the second half as state while this is a
/// function that has to return it.
#[derive(Debug, Clone)]
pub struct Scan {
    /// The root, canonicalised, which is what
    /// [`ScannedFile::absolute_path`] is built from.
    pub root: PathBuf,
    /// Member files, sorted by [`ScannedFile::relative_path`] as bytes.
    ///
    /// Sorted for [`Tree::files`]'s reason: Python appends in `os.walk`
    /// order, which is the filesystem's, so a list comparison between
    /// the two would be comparing inode layout.
    pub files: Vec<ScannedFile>,
    /// Python's `skipped_files`, sorted. See [`Tree::skipped`].
    pub skipped: Vec<String>,
    /// True when `git ls-files` answered. See [`Tree::git_authority`].
    pub git_authority: bool,
}

/// One member file of a tree, with everything the digest is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeFile {
    /// Path relative to the tree root, `/`-separated.
    pub rel_path: String,
    /// `sha256(bytes)` as lowercase hex, or `None` for a file that
    /// could not be read.
    ///
    /// `None` rather than an error return, which is a choice about what
    /// a fence is for. A file that vanishes between the walk and the
    /// read is the tree moving under the digest, and the right answer
    /// is a *different digest* so the caller's retry sees churn — not a
    /// failure, which would make a concurrent build look like a parity
    /// bug. A file that is genuinely unreadable digests the same way
    /// every time, so it costs nothing and loses nothing.
    pub content_hash: Option<String>,
    /// Any of the three execute bits, from metadata that follows
    /// symlinks.
    ///
    /// One bit rather than nine, because one bit is what the layer
    /// above can restore: TempleDB stores no POSIX mode anywhere, and
    /// `materialize` recovers the exec bit from `git ls-files -s`,
    /// which distinguishes `100644` from `100755` and nothing finer.
    /// A digest sensitive to the group-execute bit alone would report
    /// churn that no implementation could have caused.
    pub executable: bool,
    /// Whether the path itself is a symlink.
    ///
    /// Taken from `symlink_metadata` while [`Self::executable`] and the
    /// content are taken *through* the link, which is the split
    /// `scan_directory` makes: it drops broken links by `exists()` and
    /// reads good ones as files. Recorded separately because a
    /// materialize that wrote a regular file where a symlink belongs
    /// produces identical bytes and a different tree.
    pub symlink: bool,
}

/// What a tree holds, by the scan's rules.
#[derive(Debug, Clone)]
pub struct Tree {
    /// The root this describes, as given.
    pub root: PathBuf,
    /// Member files, sorted by [`TreeFile::rel_path`] as bytes.
    pub files: Vec<TreeFile>,
    /// Paths the scan refused to return, sorted.
    ///
    /// Python's `skipped_files`, which exists because "a scan that
    /// drops a file and reports success is indistinguishable from one
    /// that had nothing to drop". Only reachable with no git
    /// authority — rule 5 — so it is empty for all 14 canonical
    /// checkouts and holds something for a few hundred edit workspaces.
    ///
    /// Sorted, where Python's is in `os.walk` order. That order is
    /// `os.scandir`'s, which is the filesystem's, so comparing the two
    /// as lists would be comparing inode layout; the oracle compares
    /// them as sets and this field is sorted to say so.
    pub skipped: Vec<String>,
    /// True when `git ls-files` answered, which selects membership
    /// rule 4 and defuses rule 5.
    pub git_authority: bool,
    /// Bytes read while hashing.
    ///
    /// Reporting only, and deliberately **not** part of the digest: the
    /// hash of the content already determines the length, so including
    /// it would add nothing and would invite the reading that a tree
    /// with the same size is the same tree.
    pub bytes_read: u64,
}

impl Tree {
    /// The digest: `sha256` over the sorted member list.
    ///
    /// One line per member, NUL-separated fields and a newline
    /// terminator:
    ///
    /// ```text
    /// <rel_path>\0<sha256 hex | "unreadable">\0<x|->\0<l|->\n
    /// ```
    ///
    /// NUL as the separator because it is the one byte a POSIX path
    /// cannot contain, so no path can forge a field boundary — a
    /// `\t`-separated form would let a file named `a\tb` collide with a
    /// different two-field line. Sorted by `rel_path` as bytes rather
    /// than by any locale collation, so the value does not depend on
    /// the caller's environment.
    ///
    /// An empty tree digests as `sha256("")`, which is
    /// `e3b0c442…`. That is deliberate and is the one value a caller
    /// must not treat as "no answer": a materialize that emptied a tree
    /// and one that was handed an empty tree are the same tree
    /// afterwards, and the digest's job is to say so.
    pub fn digest(&self) -> String {
        let mut h = Sha256::new();
        for file in &self.files {
            h.update(file.rel_path.as_bytes());
            h.update(b"\0");
            match &file.content_hash {
                Some(hex) => h.update(hex.as_bytes()),
                None => h.update(b"unreadable"),
            }
            h.update(b"\0");
            h.update(if file.executable { b"x" } else { b"-" });
            h.update(b"\0");
            h.update(if file.symlink { b"l" } else { b"-" });
            h.update(b"\n");
        }
        // Hex by hand, for `fileset::hash_bytes`'s reason: sha2 0.11
        // returns a `hybrid_array::Array`, which has no `LowerHex`.
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Which of the two answers one walk is being asked for.
///
/// The flag exists so that the membership rule has one implementation
/// and the *per-member* work has two, because the two callers need
/// disjoint halves of it and neither half is cheap at fleet scale:
/// [`walk_tree`] hashes 1.5 GB and needs no text analysis,
/// [`scan_directory`] decodes and regex-searches every text member and
/// needs no hashes. Doing both unconditionally would cost each caller
/// the other's work for nothing.
///
/// It also decides one *read* rather than only post-processing, and that
/// half is fidelity rather than cost: Python's `scan_directory` never
/// opens a member whose type is in [`BINARY_ASSET_TYPES`], and
/// [`walk_tree`] must, because the digest is over every member's bytes.
///
/// [`Work::Untracked`] breaks the first paragraph's rule: it changes
/// *membership* and not only the per-member work. See the module
/// header's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    /// Hash every member's bytes; no decode, no analysis.
    Digest,
    /// Fill in the component name and line count; take no hashes, and
    /// do not open an asset type at all.
    Scan,
    /// Decide membership and nothing else: no read of any kind, and
    /// three of the six rules changed. [`untracked_in_tree`].
    Untracked,
    /// Keep the newest `st_mtime` and build no member record at all:
    /// no read, no classification, and two of the six rules dropped.
    /// [`newest_mtime`].
    ///
    /// The second value for which the flag changes *membership* rather
    /// than only the per-member work, and it is the only one that
    /// leaves [`walk_into`]'s loop before a [`Member`] is built. That
    /// is deliberate: the two rules it skips are rules 5 and 6, which
    /// are the two that produce a `file_type`, so a `Member` for this
    /// value would have to carry a type nobody asked for. Returning
    /// early instead keeps the arm reading the way Python's loop body
    /// does — stat, compare, continue.
    Mtime,
}

/// The two subtractive filters [`Work::Untracked`] carries.
///
/// Empty for the other two values, which is what makes both checks
/// no-ops for them without a `match` on [`Work`]: a lookup in an empty
/// [`BTreeSet`] is a length test, and the `nested` check is guarded by
/// `is_empty` because its own cost is a `canonicalize` syscall per
/// directory rather than a comparison.
struct Limits<'a> {
    /// Relative paths the caller already has a row for. Python's
    /// `if rel in tracked: continue`, which is rule 2.5 — and it is
    /// *subtractive*, so a tracked path being excluded from this
    /// answer is the whole point rather than a loss.
    tracked: &'a BTreeSet<String>,
    /// Canonicalised directories that are some other checkout's root.
    ///
    /// Python's comment is the argument and it names the incident:
    /// edit workspaces nest as
    /// `edit-workspaces/<slug>/<session-name>/`, so a walk of the
    /// parent otherwise reports every sibling session's files as
    /// untracked work and makes the parent row permanently unprunable.
    /// Live shape, measured 2026-11-22: 2 of 215 extant edit trees have
    /// nested checkouts and one of them has **88**.
    nested: &'a BTreeSet<PathBuf>,
}

/// One accepted member, carrying both projections' fields.
///
/// Private, because publishing it would be publishing the union of two
/// records that are each a reproduction of something upstream — and
/// upstream has no union. [`TreeFile`] and [`ScannedFile`] are the two
/// things that exist there, and this is the intersection of the work
/// needed to build either.
struct Member {
    rel_path: String,
    file_name: String,
    file_type: &'static str,
    content_hash: Option<String>,
    executable: bool,
    symlink: bool,
    component_name: Option<String>,
    lines_of_code: usize,
}

/// Walk a tree and hash every file the scan would return.
///
/// The membership rule is the module header's six parts. Errors are
/// returned only for a root that cannot be walked at all; everything
/// inside it is handled the way Python handles it, which is by dropping
/// the entry.
pub fn walk_tree(root: &Path) -> io::Result<Tree> {
    let walked = walk(root, Work::Digest)?;
    Ok(Tree {
        root: root.to_path_buf(),
        files: walked
            .members
            .into_iter()
            .map(|m| TreeFile {
                rel_path: m.rel_path,
                content_hash: m.content_hash,
                executable: m.executable,
                symlink: m.symlink,
            })
            .collect(),
        skipped: walked.skipped,
        git_authority: walked.git_authority,
        bytes_read: walked.bytes_read,
    })
}

/// `FileScanner.scan_directory`, as a function of a directory.
///
/// Same membership rule as [`walk_tree`] — literally the same walk —
/// and additionally the three fields the digest does not need: the file
/// type, the component name and the line count.
///
/// The root is canonicalised first, because
/// [`ScannedFile::absolute_path`] has to be what Python's is and
/// Python's comes from `Path(project_root).resolve()`. A root that
/// cannot be canonicalised is the same failure as one that cannot be
/// walked and is returned as an error rather than absorbed, for
/// [`walk_tree`]'s reason: "there is no tree" must not be reported as
/// "a tree with nothing in it".
pub fn scan_directory(root: &Path) -> io::Result<Scan> {
    let root = root.canonicalize()?;
    let walked = walk(&root, Work::Scan)?;
    Ok(Scan {
        files: walked
            .members
            .into_iter()
            .map(|m| ScannedFile {
                absolute_path: root.join(&m.rel_path).to_string_lossy().into_owned(),
                relative_path: m.rel_path,
                file_name: m.file_name,
                file_type: m.file_type,
                component_name: m.component_name,
                lines_of_code: m.lines_of_code,
            })
            .collect(),
        root,
        skipped: walked.skipped,
        git_authority: walked.git_authority,
    })
}

/// `FileScanner.newest_mtime`: the newest `st_mtime` among the members,
/// or `None` for a tree that has none.
///
/// The staleness probe `vcs status` uses to decide whether its cached
/// `vcs_working_state` rows still describe the tree. Stats rather than
/// reads: no hash, no decode, no classification.
///
/// `None` is not "fresh" and upstream's docstring says so — there is
/// nothing to compare against, and a scan is the only way to find out.
/// [`crate::working_state_staleness`] is the caller that has to honour
/// that, and it treats `None` as stale.
///
/// # Its membership rule is **not** [`scan_directory`]'s, and upstream says it is
///
/// `newest_mtime`'s own docstring opens with "Deliberately shares
/// `scan_directory`'s membership rules — SKIP_DIRS, `is_ignored_path`,
/// and the git file list — by walking the same way rather than by
/// walking everything", and the three rules it names are the three it
/// shares. The scan has six. Rules 5 and 6 — a type or an authority,
/// and readable — are the two the probe does not apply, because it
/// never classifies a path and never opens a file:
///
/// | rule | scan | newest_mtime |
/// |---|---|---|
/// | 1 `SKIP_DIRS`, no link-dirs | same | same |
/// | 2 broken symlink dropped | `exists()` | **`stat()` raising** |
/// | 3 [`is_ignored_path`](crate::is_ignored_path) | same | same |
/// | 4 `git ls-files` | filters | same |
/// | 5 type, or an authority | drops, or types generically | **never asked** |
/// | 6 readable | drops a text file | **never asked** |
///
/// Rule 2 is the same answer by a different route and is reproduced as
/// such: `stat` follows links and raises `ENOENT` on a broken one,
/// which lands exactly where `Path.exists()` does, so no behaviour
/// hangs on the difference.
///
/// Rule 5 is the one that matters, and the asymmetry has a direction.
/// In a tree with a `.git` the scan gives an unrecognised path a
/// generic type and keeps it, so the two sets agree. In a tree without
/// one the scan *drops* it into `skipped_files` while this counts its
/// mtime — and measured 2026-11-24, **14 of 14 canonical checkouts are
/// git repos and 0 of 256 edit workspaces are**, which is every tree
/// agent work happens in. So the probe is asked about a strictly wider
/// set than the scan writes, in exactly the trees it is asked about
/// most.
///
/// Measured the same day over the 271 extant trees, 103,704 scan
/// members: **62 trees hold at least one file the probe stats and the
/// scan drops, 641 such files by rule 5**, and on **21 of the 62 one of
/// them is the newest thing in the tree** — so the answer itself
/// differs there and not only the set. Rule 6's share is not in the 641
/// and cannot be: upstream records a rule-5 drop in `skipped_files` and
/// a rule-6 drop nowhere at all.
///
/// The direction is the safe one: a wider set can only make the probe
/// report a rescan that was not needed, never skip one that was. Which
/// is why this is reproduced and reported rather than narrowed — see
/// the README. A port that implemented the docstring instead of the
/// code would be *less* conservative than upstream on 21 of the trees
/// it is pointed at.
pub fn newest_mtime(root: &Path) -> io::Result<Option<f64>> {
    Ok(walk(root, Work::Mtime)?.newest_mtime)
}

/// `checkout_repository.py`'s `_untracked_in_tree`: which members of
/// this tree the caller has no row for.
///
/// Returns relative paths, sorted, which is Python's `sorted(untracked)`
/// — the one list in `classify_edit_tree`'s result that upstream orders
/// itself.
///
/// The membership rule is **not** [`walk_tree`]'s; see the module
/// header's table for the three differences. `tracked` is the set of
/// paths to subtract and `nested` the set of directories to refuse to
/// enter, both of which are the caller's business: this function asks no
/// questions of a database.
///
/// Python's import-failure arm — `return ['<scanner unavailable>']`
/// when `importer.scanner` cannot be imported, so that the caller sees
/// an unexplained `has_work` rather than a confident wrong verdict — is
/// deliberately not reproduced, because it cannot happen here. The
/// scanner is this crate; there is no import to fail.
pub fn untracked_in_tree(
    root: &Path,
    tracked: &BTreeSet<String>,
    nested: &BTreeSet<PathBuf>,
) -> io::Result<Vec<String>> {
    let walked = walk_limited(root, Work::Untracked, &Limits { tracked, nested })?;
    Ok(walked.members.into_iter().map(|m| m.rel_path).collect())
}

/// What one walk produced, for whichever of the four projections asked.
///
/// A named record rather than a wider tuple. Step 4's accumulator made
/// it five fields, which is where `clippy::type_complexity` draws the
/// line and where a reader stops being able to tell `bool` from `bool`
/// at the call site — the two accumulators and the authority flag are
/// all small scalars, so a positional form is exactly as wrong as it
/// looks.
struct Walked {
    members: Vec<Member>,
    skipped: Vec<String>,
    /// True when `git ls-files` answered. See [`Tree::git_authority`].
    git_authority: bool,
    /// Bytes read while hashing. Zero for every value of [`Work`] that
    /// does not open a file.
    bytes_read: u64,
    /// The newest `st_mtime` seen, for [`Work::Mtime`]. `None` for the
    /// other three, which never stat for it — *not* "the tree has no
    /// members", which is the same `None` and is why only
    /// [`newest_mtime`] reads this field.
    newest_mtime: Option<f64>,
}

/// The shared half: `git ls-files`, the recursive walk, and the sort.
fn walk(root: &Path, work: Work) -> io::Result<Walked> {
    let no_paths = BTreeSet::new();
    let no_dirs = BTreeSet::new();
    walk_limited(
        root,
        work,
        &Limits {
            tracked: &no_paths,
            nested: &no_dirs,
        },
    )
}

/// [`walk`], with [`Work::Untracked`]'s two extra filters available.
///
/// `git ls-files` is not run for [`Work::Untracked`], and the `None`
/// that results is what makes rule 4 inert and rule 5 drop rather than
/// type generically — which is exactly the pair of behaviours
/// `_untracked_in_tree` wants. See the module header.
fn walk_limited(root: &Path, work: Work, limits: &Limits<'_>) -> io::Result<Walked> {
    let git_files = match work {
        Work::Untracked => None,
        _ => git_files(root),
    };
    let mut acc = Walked {
        members: Vec::new(),
        skipped: Vec::new(),
        git_authority: git_files.is_some(),
        bytes_read: 0,
        newest_mtime: None,
    };
    walk_into(root, "", &git_files, work, limits, &mut acc)?;
    acc.members
        .sort_by(|a, b| a.rel_path.as_bytes().cmp(b.rel_path.as_bytes()));
    acc.skipped.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    Ok(acc)
}

/// `git ls-files --cached --others --exclude-standard`, or `None`.
///
/// Python's `_load_git_files`, including the shape of its failure
/// handling, which is load-bearing rather than defensive: `None` does
/// not mean "no restriction", it selects a *different* membership rule
/// — rule 5 starts dropping unrecognised files instead of typing them
/// generically. So every way of failing to get a list has to produce
/// `None` and not an empty set, and the two are a long way apart: an
/// empty set makes the tree empty.
///
/// `.git` is tested with `exists()` rather than `is_dir()` because
/// Python's is `(root / '.git').exists()` and a git *worktree* has a
/// `.git` file. Nothing in TempleDB makes one today; reproducing the
/// weaker test costs nothing and is what upstream would do if something
/// did.
fn git_files(root: &Path) -> Option<BTreeSet<String>> {
    if !root.join(".git").exists() {
        return None;
    }
    let out = Command::new("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .current_dir(root)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    // Python's `set(result.stdout.strip().splitlines())`. The `strip()`
    // is why an empty answer yields an empty set rather than a set
    // holding one empty string, and the `-z` form is deliberately NOT
    // used: git quotes a path with a newline in it and Python would
    // read the quoted form, so asking for the raw form here would make
    // the two disagree on exactly the paths neither can represent.
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.trim().lines().map(|l| l.to_string()).collect())
}

/// One directory, recursively.
///
/// `rel` is the prefix for this directory, `""` at the root and
/// otherwise ending in `/`.
///
/// The three `os.walk` accumulators travel in [`Walked`], which until
/// step 4 they did not: this used to take eight parameters with
/// `clippy::too_many_arguments` declared, on the argument that a sink
/// struct would "move the count under the threshold while leaving the
/// same eight things to pass and one more type to read". The thing that
/// changed is not the arity. Step 4 added a fourth accumulator, and
/// [`walk_limited`] has to *return* all of them — so the choice became
/// one type used as both sink and result, or a five-tuple return plus
/// the five separate `&mut`s. That is one type fewer than the shape the
/// old comment was defending, not one more.
fn walk_into(
    dir: &Path,
    rel: &str,
    git_files: &Option<BTreeSet<String>>,
    work: Work,
    limits: &Limits<'_>,
    acc: &mut Walked,
) -> io::Result<()> {
    // Two passes over the entries, because `os.walk` is two passes:
    // it yields `(root, dirs, files)` with the files handled before any
    // recursion, and `dirs[:]` is pruned in between. The order files
    // are appended in does not reach the digest — `walk_tree` sorts —
    // but it does reach `skipped`, and matching the shape costs one
    // small vector.
    let mut subdirs = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = match entry {
            Ok(e) => e,
            // A directory that shrinks under the walk. `os.scandir`
            // raises here and `os.walk` swallows it by default
            // (`onerror=None`), so the loop ends early rather than
            // failing — reproduced as skipping the entry.
            Err(_) => continue,
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        // `DirEntry.is_dir()` in CPython follows symlinks, so a link to
        // a directory sorts into `dirs` here. It is then not recursed
        // into below, because `os.walk`'s `followlinks` is False. The
        // net effect is that a symlinked directory contributes nothing,
        // which is what keeps a Nix `result` link out of every tree.
        let is_dir = std::fs::metadata(&path)
            .map(|m| m.is_dir())
            .unwrap_or(false);
        if is_dir {
            if !SCANNER_SKIP_DIRS.contains(&name.as_str()) {
                let is_link = std::fs::symlink_metadata(&path)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false);
                // Rule 1's second half, which belongs to
                // [`Work::Untracked`] alone. Guarded by `is_empty`
                // because the test costs a `canonicalize` syscall and
                // the other two values never have one to make.
                //
                // Python resolves and catches `(OSError, ValueError)`,
                // falling through to *keeping* the directory — so a
                // path that cannot be resolved is walked rather than
                // pruned, and `unwrap_or(false)` is that arm.
                let is_nested = !limits.nested.is_empty()
                    && path
                        .canonicalize()
                        .map(|p| limits.nested.contains(&p))
                        .unwrap_or(false);
                if !is_link && !is_nested {
                    subdirs.push((name, path));
                }
            }
            continue;
        }
        let rel_path = format!("{rel}{name}");
        // Rule 2: a broken symlink. `Path.exists()` follows, and the
        // `metadata` call above has already told us whether it
        // resolves — a path that is not a resolvable directory and
        // whose metadata is an error is exactly a broken link or an
        // unstattable entry, both of which Python drops here.
        let meta = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        // Rule 2.5, [`Work::Untracked`]'s alone and empty for the other
        // two. Python's order: after `p.exists()` and *before*
        // `is_ignored_path`, which is visible only in which of the two
        // a debris path that is also tracked is dropped by, and that
        // is nothing — but the order is free to reproduce.
        if limits.tracked.contains(&rel_path) {
            continue;
        }
        // Rule 3, before rule 4 on purpose.
        if is_ignored_path(&rel_path) {
            continue;
        }
        // Rule 4.
        if let Some(tracked) = git_files {
            if !tracked.contains(&rel_path) {
                continue;
            }
        }
        // Rules 5 and 6 do not exist for [`Work::Mtime`], so the loop
        // body ends here for it — stat, compare, continue, which is
        // `newest_mtime`'s whole body. The `meta` above is the `stat()`
        // Python makes at this point and its failure arm is rule 2's,
        // so the two tests are one syscall here and two there.
        if work == Work::Mtime {
            let seen = mtime_seconds(&meta);
            if acc.newest_mtime.is_none_or(|newest| seen > newest) {
                acc.newest_mtime = Some(seen);
            }
            continue;
        }
        // Rule 5. The classification comes before any read, which is
        // Python's order: only the generic fallback needs bytes, and
        // the read it does is `_looks_binary`'s own 8 KB one rather
        // than the whole file.
        let file_type = match classify_path(&rel_path) {
            Some(t) => t,
            None => {
                if git_files.is_none() {
                    acc.skipped.push(rel_path);
                    continue;
                }
                if looks_binary(&path) {
                    GENERIC_BINARY_TYPE
                } else {
                    crate::classify::GENERIC_TEXT_TYPE
                }
            }
        };
        let asset = BINARY_ASSET_TYPES.contains(&file_type);
        // The content read, and the one place [`Work`] changes what
        // happens on disk rather than what happens afterwards.
        // `scan_directory` never opens an asset type, which is Python's
        // `if file_type in BINARY_ASSET_TYPES` arm; the digest must
        // open it, because the digest is over every member's bytes.
        let content = match work {
            // `_untracked_in_tree` never opens a file at all: it asks
            // `scanner.get_file_type(p)`, which is a function of the
            // path, and appends. So rule 6 does not exist for it, and
            // that is a *membership* difference rather than a saving —
            // an unreadable text file is a scan non-member and an
            // untracked member.
            Work::Untracked => None,
            Work::Scan if asset => None,
            _ => std::fs::read(&path).ok(),
        };
        // Rule 6: unreadable and not an asset type is dropped, with
        // nothing recorded anywhere. An asset is a member either way,
        // which is why the arm above can decline to look.
        if work != Work::Untracked && !asset && content.is_none() {
            continue;
        }
        let (component_name, lines_of_code) = match work {
            Work::Digest | Work::Untracked => (None, 0),
            // [`Work::Mtime`] `continue`d above rule 5, so neither this
            // match nor the next can see it. Named rather than folded
            // into the arm above: a value that quietly produced
            // `(None, 0)` here would make *moving* the early return a
            // silent behaviour change, and "one walk, four
            // projections" is only safe while each value's per-member
            // work is stated rather than defaulted.
            Work::Mtime => unreachable!("Work::Mtime returns before any per-member work"),
            // `unwrap_or_default` rather than an `unwrap`: for a
            // non-asset the rule above has already guaranteed `Some`,
            // and for an asset Python takes this branch without a read,
            // so an empty slice is the input it would have had.
            Work::Scan if asset => (None, 0),
            Work::Scan => {
                let text = decode_utf8_ignoring_errors(content.as_deref().unwrap_or_default());
                (
                    Some(extract_component_name(&name, &text)),
                    count_lines(&text),
                )
            }
        };
        let content_hash = match work {
            Work::Digest => content.as_deref().map(hash_bytes),
            Work::Scan | Work::Untracked => None,
            Work::Mtime => unreachable!("Work::Mtime returns before any per-member work"),
        };
        if let Some(bytes) = content.as_deref() {
            acc.bytes_read += bytes.len() as u64;
        }
        let symlink = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        acc.members.push(Member {
            rel_path,
            file_name: name,
            file_type,
            content_hash,
            executable: executable(&meta),
            symlink,
            component_name,
            lines_of_code,
        });
    }
    for (name, path) in subdirs {
        walk_into(
            &path,
            &format!("{rel}{name}/"),
            git_files,
            work,
            limits,
            acc,
        )?;
    }
    Ok(())
}

/// `os.stat_result.st_mtime`, as CPython computes it.
///
/// `sec + 1e-9 * nsec` in IEEE-754 doubles, which is literally
/// `posixmodule.c`'s `fill_time` — `float_s = PyFloat_FromDouble(sec +
/// 1e-9*nsec)` — and the expression is reproduced rather than
/// approximated because the comparison this feeds is `>=` against a
/// *whole second*, so a value half an ULP out would decide a staleness
/// verdict at the boundary.
///
/// It is not the same as the nanosecond count: 1.76e9 seconds needs 31
/// bits, leaving 21 of a double's 53 for the fraction, so the
/// representable spacing is about **119 ns** today and `st_mtime` is a
/// rounding of `st_mtime_ns` rather than a rename of it. Doing the
/// arithmetic the other way — `(sec * 1_000_000_000 + nsec) as f64 /
/// 1e9` — rounds twice and disagrees with CPython on real files; the
/// oracle compares the two sides' **bits**, so that disagreement is a
/// test failure rather than a tolerance.
///
/// The raw `st_mtim` fields rather than `SystemTime`, for two reasons:
/// `duration_since(UNIX_EPOCH)` is an error for a pre-epoch mtime,
/// where Python simply returns a negative float; and the two fields are
/// what the C expression is over, so taking them directly means no
/// intermediate type can round first.
#[cfg(unix)]
fn mtime_seconds(meta: &std::fs::Metadata) -> f64 {
    use std::os::unix::fs::MetadataExt;
    meta.mtime() as f64 + 1e-9 * meta.mtime_nsec() as f64
}

/// [`mtime_seconds`] where there is no `st_mtim`, behind
/// [`executable`]'s `cfg` and for its reason.
///
/// `SystemTime` loses the pre-epoch case and nothing else here; a
/// platform this port does not run on does not get a worse answer than
/// no answer.
#[cfg(not(unix))]
fn mtime_seconds(meta: &std::fs::Metadata) -> f64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as f64 + 1e-9 * d.subsec_nanos() as f64)
        .unwrap_or(0.0)
}

/// `mode & 0o111`, as a bool.
///
/// Behind `cfg(unix)` because `PermissionsExt` is not portable, and
/// `false` elsewhere rather than an error: a platform with no execute
/// bit has no bit for a materialize to get wrong.
#[cfg(unix)]
fn executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_meta: &std::fs::Metadata) -> bool {
    false
}

/// `FileScanner._looks_binary`: a NUL in the first 8 KB, which is the
/// heuristic `git diff` uses.
///
/// Its own read of its own 8 KB, which is Python's shape: `_looks_binary`
/// opens the file independently of the `read_text` that may follow, and
/// the two reads are not shared upstream either. Reproducing the
/// separation matters for one member — an unrecognised, *unreadable*,
/// git-tracked file, where this returns `false`, the type becomes
/// `text_file`, and rule 6 then drops it. A shared read would reach the
/// same answer by a different route and would stop being the same
/// function if either read ever changed.
///
/// Any failure is `false`, which is Python's `except OSError: return
/// False`, and the loop rather than a single `read` is because Python's
/// `read(8192)` on a buffered reader returns 8192 bytes or EOF rather
/// than whatever one syscall gave it.
fn looks_binary(path: &Path) -> bool {
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut buf = [0u8; 8192];
    let mut filled = 0usize;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(_) => return false,
        }
    }
    buf[..filled].contains(&0)
}

/// Python's `bytes.decode('utf-8', errors='ignore')`.
///
/// **Not `String::from_utf8_lossy`**, and the difference is the whole
/// reason this function exists. `'ignore'` *deletes* each invalid
/// sequence; `from_utf8_lossy` *replaces* it with `U+FFFD`. For the line
/// count that is usually invisible, and for the component name it is
/// not: in `def f\x80oo` Python sees `def foo` and captures `foo`, while
/// a lossy decode sees `def f\u{FFFD}oo` — `U+FFFD` is not a `\w`
/// character — and captures `f`. One byte of corruption, two different
/// values in `project_files.component_name`.
///
/// Both sides drop the same *number* of bytes per error, which is the
/// other half of agreeing: CPython and `std::str::from_utf8` both
/// implement the Unicode "maximal subpart" recommendation, so
/// `e.error_len()` is the count CPython's error handler is handed. A
/// trailing truncated-but-valid prefix reports `error_len() == None` and
/// is dropped entirely, which is `b"\xe2\x82".decode("utf-8",
/// "ignore") == ""`.
///
/// Valid input takes one `from_utf8` and one allocation; nothing is
/// scanned twice.
///
/// # It does not translate newlines, and `content.rs`'s decode does
///
/// `scanner.py`'s `read_text` is text mode with `newline=None`, so
/// CPython rewrites `\r\n` and a lone `\r` to `\n` before the scanner
/// ever sees the string — exactly as
/// [`decode_universal_newlines`](crate::decode_universal_newlines)
/// reproduces for the content store. This function does **not**, and
/// the asymmetry is deliberate because for the scan's two consumers the
/// translation cannot be observed:
///
/// - [`count_lines`] treats `\n`, `\r` and `\r\n` as one boundary each,
///   so collapsing a `\r` into a `\n` cannot change a count.
/// - [`extract_component_name`]'s patterns are `re.search` with **no
///   line anchor** — no `^`, no `$`, no `re.MULTILINE` anywhere in
///   `extract_component_name` — and `\r` is in both sides' `\s`. So no
///   pattern can tell the two apart.
///
/// Recorded rather than relied on silently: the second reason is
/// contingent on upstream's pattern tables, and a pattern that gained a
/// `^` under `MULTILINE` would turn this into a real divergence on the
/// first file with a lone `\r` in it. The content store's decode is
/// where the translation *is* load-bearing, because there it decides a
/// stored hash.
pub fn decode_utf8_ignoring_errors(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                out.push_str(text);
                return out;
            }
            Err(err) => {
                let valid = err.valid_up_to();
                // Infallible by `Utf8Error`'s contract: `valid_up_to`
                // is the length of a valid prefix.
                out.push_str(std::str::from_utf8(&rest[..valid]).unwrap_or(""));
                match err.error_len() {
                    Some(bad) => rest = &rest[valid + bad..],
                    // Unexpected end of input. The remainder is a
                    // legal prefix of a character that is not there,
                    // and `'ignore'` drops it.
                    None => return out,
                }
            }
        }
    }
}

/// `FileScanner.count_lines`: `len(content.splitlines())`.
///
/// # This is not `fileset::line_count`, and both are Python's
///
/// TempleDB has **two** definitions of a file's line count and they
/// disagree about almost every file:
///
/// ```text
/// fileset::line_count   content.count('\n') + 1, and 0 for empty
///                       -> file_contents.line_count, written by `file set`
/// count_lines           len(content.splitlines())
///                       -> project_files.lines_of_code, written by the importer
/// ```
///
/// For any content ending in a newline the first is one larger, because
/// it counts the empty string after the final separator and
/// `splitlines` does not. Measured on the live database 2026-11-21:
/// **2,223 of 2,351 current text blobs end in a newline**, 94.6%, and
/// 0 hold a carriage return. So the two columns differ by exactly one
/// for 94.6% of the content TempleDB stores.
///
/// `file_repository.py` then reads them through one alias —
/// `COALESCE(fc.line_count, pf.lines_of_code) AS lines_of_code` — so a
/// file whose `file_contents` row is missing silently answers the same
/// question with the other definition. Upstream's docstring on that
/// query explains at length that the fallback column is *stale*; it does
/// not say that it is also *a different measurement*. Reported, not
/// fixed: changing either one is upstream's call and would rewrite a
/// stored column.
///
/// # Eleven boundaries, not two
///
/// `str.splitlines` breaks on `\n \r \r\n \v \f \x1c \x1d \x1e` and on
/// `U+0085`, `U+2028`, `U+2029`. Rust's `str::lines` breaks on `\n` and
/// `\r\n` and nothing else, so it is not the function to count with and
/// is not used here. `\r\n` is one boundary rather than two in both.
///
/// A trailing boundary adds no line and an empty string is zero lines,
/// which is why this counts boundaries and adds one only for a final
/// unterminated run.
pub fn count_lines(content: &str) -> usize {
    let mut lines = 0usize;
    let mut unterminated = false;
    let mut chars = content.chars().peekable();
    while let Some(ch) = chars.next() {
        if !is_line_boundary(ch) {
            unterminated = true;
            continue;
        }
        // `\r\n` is one boundary. Peek rather than remember, so a
        // `\n` that merely follows some other boundary still counts
        // on its own.
        if ch == '\r' && chars.peek() == Some(&'\n') {
            chars.next();
        }
        lines += 1;
        unterminated = false;
    }
    lines + usize::from(unterminated)
}

/// The eleven characters `str.splitlines` breaks on.
///
/// CPython's `STRINGLIB(splitlines)` consults `Py_UNICODE_ISLINEBREAK`,
/// which is this set and not `\p{White_Space}` and not the
/// `Pattern_White_Space` line terminators either. `\x1c`–`\x1e` are the
/// file, group and record separators; `U+0085` is NEL; `U+2028` and
/// `U+2029` are LINE and PARAGRAPH SEPARATOR. `\x1f`, the *unit*
/// separator, is in Python's `\s` and is **not** a line break — the one
/// member of that block that goes the other way.
fn is_line_boundary(ch: char) -> bool {
    matches!(
        ch,
        '\n' | '\r'
            | '\u{0b}'
            | '\u{0c}'
            | '\u{1c}'
            | '\u{1d}'
            | '\u{1e}'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// Python's `\w` for `str` patterns, as a character class.
///
/// `\w` is **not** written literally in the patterns below, because the
/// `regex` crate's `\w` is UTS#18's word character — `\p{Alphabetic}`,
/// `\p{M}`, `\p{Nd}`, `\p{Pc}`, `\p{Join_Control}` — and Python's `re`
/// asks `Py_UNICODE_ISALNUM(ch) || ch == '_'`, which is "alphabetic, or
/// has a numeric value". They disagree in both directions: combining
/// marks are Rust's and not Python's, and `²` and `½` are Python's and
/// not Rust's. The oracle compares this class against CPython's answer
/// for every one of the 1,112,064 code points rather than taking the
/// reasoning above on trust.
const PY_WORD: &str = r"[\p{L}\p{Nd}\p{Nl}\p{No}_]";

/// Python's `\s` for `str` patterns, as a character class.
///
/// `\p{White_Space}` plus `\x1c`–`\x1f`. CPython's `Py_UNICODE_ISSPACE`
/// includes the four information separators and Unicode's `White_Space`
/// property does not, so a bare `\s` here would fail to match
/// `def\x1cfoo` where Python's does. Pinned by the same code-point
/// sweep as [`PY_WORD`].
const PY_SPACE: &str = r"[\p{White_Space}\x1C-\x1F]";

/// `FileScanner.extract_component_name`.
///
/// Takes the file's **name**, not its path, because Python's reads only
/// `file_path.suffix` and `file_path.stem` and both are properties of
/// `Path.name`. Passing the path would invite a reader to think a
/// directory could matter.
///
/// Six ordered tables keyed by suffix, and `re.search` — so a pattern
/// matches anywhere in the file, not only at the start of a line, and
/// the *first table entry that matches anywhere* wins rather than the
/// earliest match in the file. For Rust that means
/// `pub\s+fn\s+(\w+)` beats a `fn` on line 1 if a `pub fn` appears on
/// line 400. Reproduced, including that it is almost certainly not what
/// was intended.
///
/// The fallback is the stem, which is also what every unrecognised
/// suffix gets — `.md`, `.toml`, `.nix`, `.sh` and every asset type
/// reach this function never or reach it only to be handed their own
/// name back.
///
/// # Two CPython behaviours this depends on
///
/// The suffix/stem rule is [`path_suffix`]'s, which **differs between
/// CPython 3.13 and 3.14**, and the patterns' `\w` and `\s` are
/// [`PY_WORD`] and [`PY_SPACE`] rather than the `regex` crate's.
/// Neither is argued from the documentation; both are measured against
/// the 3.13.15 interpreter the installed `templedb` launcher `exec`s,
/// which is not the one `python3` resolves to in the dev shell.
pub fn extract_component_name(file_name: &str, content: &str) -> String {
    let stem = path_stem(file_name).to_string();
    let suffix = path_suffix(file_name);
    let (js, py, rs, go, rb) = patterns();
    let table: &[Regex] = match suffix {
        ".jsx" | ".tsx" | ".ts" | ".js" | ".cjs" | ".mjs" => js,
        ".py" => py,
        ".rs" => rs,
        ".go" => go,
        ".rb" => rb,
        _ => return stem,
    };
    for pattern in table {
        if let Some(caps) = pattern.captures(content) {
            return caps[1].to_string();
        }
    }
    stem
}

/// The five pattern tables, compiled once.
///
/// `OnceLock` for `classify.rs`'s reason: a `lazy_static`-style macro
/// would be a dependency and compiling eleven patterns per file would
/// be the cost this function is most likely to be called in a loop
/// over.
///
/// The tables are in Python's order and `re.search` semantics are the
/// `regex` crate's leftmost-first, so the alternation in the first JS
/// pattern prefers `function` over `const` exactly as a backtracker
/// would.
#[allow(clippy::type_complexity)]
fn patterns() -> (
    &'static [Regex],
    &'static [Regex],
    &'static [Regex],
    &'static [Regex],
    &'static [Regex],
) {
    static TABLES: OnceLock<(Vec<Regex>, Vec<Regex>, Vec<Regex>, Vec<Regex>, Vec<Regex>)> =
        OnceLock::new();
    let (js, py, rs, go, rb) = TABLES.get_or_init(|| {
        // `{w}` and `{s}` stand in for Python's `\w` and `\s`. Written
        // as substitutions rather than as literal escapes so that the
        // two definitions have one home and the oracle can address
        // them.
        let build = |sources: &[&str]| -> Vec<Regex> {
            sources
                .iter()
                .map(|src| {
                    let expanded = src.replace("{w}", PY_WORD).replace("{s}", PY_SPACE);
                    Regex::new(&expanded).unwrap_or_else(|e| {
                        panic!("component pattern {src:?} does not compile: {e}")
                    })
                })
                .collect()
        };
        (
            build(&[
                r"export{s}+(?:default{s}+)?(?:function|const){s}+({w}+)",
                r"function{s}+({w}+)",
                r"export{s}+default{s}+({w}+)",
            ]),
            build(&[r"class{s}+({w}+)", r"def{s}+({w}+)"]),
            build(&[
                r"pub{s}+fn{s}+({w}+)",
                r"fn{s}+({w}+)",
                r"pub{s}+struct{s}+({w}+)",
                r"struct{s}+({w}+)",
            ]),
            build(&[r"func{s}+({w}+)", r"type{s}+({w}+)"]),
            build(&[r"class{s}+({w}+)", r"module{s}+({w}+)", r"def{s}+({w}+)"]),
        )
    });
    (js, py, rs, go, rb)
}

/// `PurePath.suffix` **as CPython 3.13 implements it**, which is not how
/// 3.14 implements it.
///
/// ```text
/// i = name.rfind('.')
/// if 0 < i < len(name) - 1: return name[i:]
/// return ''
/// ```
///
/// So the last dot must have something before it and something after it:
/// `a.tar.gz` is `.gz`, `.gitignore` is `''`, `a.` is `''` — and
/// `..py` is `.py` with a stem of `.`.
///
/// # Why the version is named, and why it is 3.13
///
/// CPython **3.14 rewrote both properties** to strip the leading dot run
/// first, and the two rules disagree about four shapes:
///
/// ```text
///              3.13.15            3.14.7
/// a.           '' / 'a.'          '.' / 'a'
/// a..          '' / 'a..'         '.' / 'a.'
/// ..py         '.py' / '.'        '' / '..py'
/// ....py       '.py' / '...'      '' / '....py'
/// ```
///
/// 3.13 is the one to reproduce because the installed `templedb`
/// launcher `exec`s a 3.13.15 interpreter, and that is the program this
/// port has to agree with. It is **not** the interpreter the dev shell's
/// `python3` resolves to, which is 3.14.7 — so the oracle resolves its
/// interpreter out of the launcher rather than from `PATH`, the way it
/// already resolves `PYTHONPATH` out of it. Found by measuring 2026-11-21
/// and reported in the README: before this step every oracle here diffed
/// against a *different interpreter* than the reference binary runs.
///
/// A trailing dot is not a contrived case in a tree that holds editor
/// debris, and the live consequence is confined: the suffix only selects
/// which pattern table runs, and none of the four shapes above ends in a
/// suffix any table claims, so today the divergence could only move a
/// *stem*. Reproduced rather than papered over, because "today" is doing
/// the work in that sentence.
///
/// Byte indices stand in for Python's character indices throughout:
/// `'.'` is one byte in UTF-8, so "there is a byte before it" and "there
/// is a byte after it" are exactly Python's two conditions.
/// `pub(crate)` since step 41, for `content.rs`'s `is_binary_file`.
/// Shared and not copied: this reproduces CPython **3.13**'s `suffix`,
/// 3.14 rewrote it, and two copies of a rule that has already moved
/// once is how the two consumers come to disagree about `a.`.
pub(crate) fn path_suffix(name: &str) -> &str {
    let name = pathlib_name(name);
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => &name[i..],
        _ => "",
    }
}

/// `PurePath.stem` as CPython 3.13 implements it — [`path_suffix`]'s
/// other half, under the same test and with the whole name as the
/// fallback.
///
/// `pub(crate)` since step 52, for `treecommit`'s `component_name`.
/// Shared and not copied for the reason [`path_suffix`] gives about
/// itself: the rule moved once between interpreters already, and a
/// second copy is how two consumers come to disagree about `a.`.
///
/// Takes a **name**, not a path. The commit writer composes it with
/// [`pathlib_basename`], which is the order `Path(p).stem` evaluates
/// in — `name` first, then the suffix test on that.
pub(crate) fn path_stem(name: &str) -> &str {
    let name = pathlib_name(name);
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => &name[..i],
        _ => name,
    }
}

/// `PurePath.name` for a single path component.
///
/// One special case: pathlib drops a `.` component while parsing, so
/// `Path('.').name` is `''` and `Path('..').name` is `'..'`. Both
/// interpreters agree about that and it has never been reachable —
/// `os.walk` does not put `.` or `..` in its file list — but it costs
/// one comparison and it is the difference between this pair of
/// functions being `PurePath`'s and being nearly `PurePath`'s.
fn pathlib_name(name: &str) -> &str {
    if name == "." {
        ""
    } else {
        name
    }
}

/// `PurePosixPath(path).name` for a path that may have directories in
/// it.
///
/// [`pathlib_name`] above answers this for a single component, which is
/// all [`extract_component_name`] ever needed — it is handed a file
/// name. `templedb commit <slug> <dir>` needs the multi-segment form,
/// because `_commit_added_file` writes
/// `Path(change.file_path).name` and `change.file_path` is a
/// project-relative path.
///
/// pathlib's rule is **not** "the text after the last slash". It parses
/// into components first, dropping empty ones and every `.`, and
/// `name` is the last of what is left. The difference is reachable from
/// ordinary input and the three shapes measured against the 3.13.15
/// interpreter are:
///
/// ```text
///                  last-slash      pathlib
/// "src/"           ""              "src"
/// "a/b/./"         ""              "b"
/// "a/."            "."             "a"
/// ```
///
/// A trailing slash is the one of the three a scanner could plausibly
/// hand over, and `""` is the answer that would then be written into
/// `file_name`. The dropped-`.` cases agree with
/// [`pathlib_name`]'s special case, which is why that one stays where
/// it is rather than being folded in here: `Path('..').name` is `'..'`,
/// so `..` is *not* dropped and only `.` is.
///
/// Returns `""` for a path with no surviving component, which is
/// pathlib's answer for `""`, `"."` and `"/"` alike.
pub(crate) fn pathlib_basename(path: &str) -> &str {
    path.rsplit('/')
        .find(|seg| !seg.is_empty() && *seg != ".")
        .unwrap_or("")
}

/// `str(PurePosixPath(path))` — the spelling pathlib gives a path back
/// in, which is not always the spelling it was handed.
///
/// Step 89, for [`crate::checkout_root`]. The same parse as
/// [`pathlib_basename`] directly above, keeping every surviving
/// component instead of the last one:
///
/// ```text
/// "/x/"      "/x"        a trailing slash is an empty component
/// "/a//b"    "/a/b"      so is a doubled one
/// "/a/./b"   "/a/b"      `.` is dropped
/// "/a/../b"  "/a/../b"   `..` is NOT: it may cross a symlink
/// "//x"      "//x"       exactly two leading slashes are POSIX's
/// "///x"     "/x"        three or more are one
/// ""         "."         and a path with nothing left is `.`
/// ```
///
/// Not [`std::path::Path`], which compares by component but keeps the
/// string it was built from: `Path::new("/x/")` equals
/// `Path::new("/x")` and prints a different one. A caller that keys a
/// set on the *string*, as upstream's `seen_roots` does, sees the
/// difference.
///
/// Checked against the reference interpreter over every string of up to
/// seven characters from `/`, `.` and `a`, by `checkout_parity.rs`.
pub(crate) fn pathlib_str(path: &str) -> String {
    let root = match path.bytes().take_while(|b| *b == b'/').count() {
        0 => "",
        2 => "//",
        _ => "/",
    };
    let parts: Vec<&str> = path
        .split('/')
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect();
    let spelled = format!("{root}{}", parts.join("/"));
    if spelled.is_empty() {
        ".".to_string()
    } else {
        spelled
    }
}

/// `sha256(bytes)`, lowercase hex.
///
/// A second copy of `fileset::hash_bytes`, which is private to that
/// module. Not shared, deliberately: that one is the *identity* of a
/// `content_blobs` row and has to be the function Python uses, and this
/// one is an input to a digest whose format this module defines. They
/// agree today and the reasons they must are different, so a change to
/// either should not be able to move the other.
fn hash_bytes(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// A throwaway directory under the test binary's own temp space.
    ///
    /// Hand-rolled rather than a `tempfile` dependency, for the
    /// workspace manifest's rule: `regex` is the only dependency this
    /// port has added that the lock file did not already carry, and it
    /// was argued. A fixture directory is twenty lines.
    struct Tmp(PathBuf);

    impl Tmp {
        fn new(tag: &str) -> Tmp {
            Tmp(crate::scratch::claim(std::env::temp_dir().join(format!(
                "templedb-rs-tree-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ))))
        }

        fn path(&self) -> &Path {
            &self.0
        }

        /// Write a file, creating its parents.
        fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().expect("a parent")).expect("creating parents");
            fs::write(&path, bytes).expect("writing a fixture file");
            path
        }

        fn dir(&self, rel: &str) -> PathBuf {
            let path = self.0.join(rel);
            fs::create_dir_all(&path).expect("creating a fixture dir");
            path
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn members(tree: &Tree) -> Vec<&str> {
        tree.files.iter().map(|f| f.rel_path.as_str()).collect()
    }

    /// The three tables are the sizes `scanner.py` and
    /// `system_service.py` hold.
    ///
    /// Hermetic, so it is a transcription check rather than a parity
    /// one — `tree_parity.rs` compares the names against the Python
    /// sources. Here for `classify.rs`'s reason: a table that silently
    /// lost one name would skip almost the right set, and the cheap way
    /// to notice is to count.
    #[test]
    fn the_three_tables_are_the_sizes_upstream_holds() {
        assert_eq!(SCANNER_SKIP_DIRS.len(), 18);
        assert_eq!(MATERIALIZE_SKIP_DIRS.len(), 13);
        assert_eq!(BINARY_ASSET_TYPES.len(), 14);
    }

    /// The two `SKIP` sets disagree in both directions, and the port
    /// carries the disagreement.
    ///
    /// The assertion a shared constant would fail. Both halves are
    /// named rather than counted, because the names are the thing:
    /// `coverage` being the scanner's alone is what makes
    /// `materialize`'s sweep able to walk into a directory nothing in
    /// the database can describe.
    #[test]
    fn the_two_skip_sets_are_not_nested_in_either_direction() {
        let scanner: BTreeSet<&str> = SCANNER_SKIP_DIRS.iter().copied().collect();
        let materialize: BTreeSet<&str> = MATERIALIZE_SKIP_DIRS.iter().copied().collect();
        let scanner_only: Vec<&str> = scanner.difference(&materialize).copied().collect();
        let materialize_only: Vec<&str> = materialize.difference(&scanner).copied().collect();
        assert_eq!(
            scanner_only,
            vec![
                ".pytest_cache",
                "bzaenv",
                "coverage",
                "env",
                "library",
                "usrlib"
            ]
        );
        assert_eq!(materialize_only, vec![".turbo"]);
    }

    /// No name is repeated in either set.
    ///
    /// Python's are `set` literals, so a duplicate there is invisible
    /// and here it would make the linear scan do one extra comparison
    /// and nothing else — which is why this is about transcription
    /// rather than behaviour. A repeated name is evidence a line was
    /// copied rather than read.
    #[test]
    fn neither_skip_set_repeats_a_name() {
        for set in [SCANNER_SKIP_DIRS, MATERIALIZE_SKIP_DIRS, BINARY_ASSET_TYPES] {
            let unique: BTreeSet<&str> = set.iter().copied().collect();
            assert_eq!(unique.len(), set.len(), "a repeated name in {set:?}");
        }
    }

    /// A tree with no `.git` takes the no-authority rule, and
    /// `SKIP_DIRS` prunes.
    #[test]
    fn skip_dirs_prune_the_walk() {
        let tmp = Tmp::new("prune");
        tmp.file("src/main.rs", b"fn main() {}");
        tmp.file("target/debug/build.rs", b"// build output");
        tmp.file("node_modules/pkg/index.js", b"module.exports = 1;");
        tmp.file("coverage/report.md", b"# coverage");
        tmp.file("nested/.venv/lib/x.py", b"x = 1");
        let tree = walk_tree(tmp.path()).expect("walking the fixture");
        assert!(!tree.git_authority);
        assert_eq!(members(&tree), vec!["src/main.rs"]);
    }

    /// `.turbo` is pruned by neither this walk nor the digest, because
    /// it is `materialize`'s name and not the scanner's.
    ///
    /// The behavioural half of
    /// [`the_two_skip_sets_are_not_nested_in_either_direction`]: a port
    /// that merged the sets would drop this file and pass every other
    /// test in this module.
    #[test]
    fn a_turbo_directory_is_a_scan_member_because_only_materialize_skips_it() {
        let tmp = Tmp::new("turbo");
        tmp.file(".turbo/cache.json", b"{}");
        tmp.file(".pytest_cache/v/x.json", b"{}");
        let tree = walk_tree(tmp.path()).expect("walking the fixture");
        assert_eq!(members(&tree), vec![".turbo/cache.json"]);
    }

    /// `is_ignored_path` drops debris, and the drop is silent rather
    /// than recorded.
    ///
    /// Rule 3 against rule 5: both refuse a path and only one of them
    /// says so. Python's `skipped_files` is for "no authority says this
    /// belongs", not for "this is declared out of scope", and a port
    /// that reported both would make every editor backup look like lost
    /// work.
    #[test]
    fn ignored_paths_are_dropped_without_being_recorded_as_skipped() {
        let tmp = Tmp::new("ignored");
        tmp.file("a.py", b"a = 1");
        tmp.file("a.py~", b"a = 0");
        tmp.file("src/.#a.py", b"lock");
        tmp.file(".DS_Store", b"\0\0");
        tmp.file("b.py.orig", b"merge debris");
        let tree = walk_tree(tmp.path()).expect("walking the fixture");
        assert_eq!(members(&tree), vec!["a.py"]);
        assert!(tree.skipped.is_empty(), "{:?}", tree.skipped);
    }

    /// With no git authority, an unclassifiable file is dropped *and*
    /// recorded.
    ///
    /// The branch the design document calls the one that loses files,
    /// and it runs in every tree agent work happens in — 0 of 209 edit
    /// workspaces are git repos. Reproduced, not fixed: the repair is
    /// upstream's, and it is to give edit workspaces a `.git`.
    #[test]
    fn an_unclassifiable_file_is_skipped_on_the_record_with_no_git() {
        let tmp = Tmp::new("skipped");
        tmp.file("notes.md", b"# notes");
        tmp.file("mystery.qqq", b"what am i");
        tmp.file("deep/also.zzz", b"nor i");
        let tree = walk_tree(tmp.path()).expect("walking the fixture");
        assert_eq!(members(&tree), vec!["notes.md"]);
        assert_eq!(tree.skipped, vec!["deep/also.zzz", "mystery.qqq"]);
    }

    /// A symlink to a file is a member; a symlink to a directory
    /// contributes nothing; a broken symlink is dropped.
    ///
    /// Three behaviours of one `os.walk` default, and the middle one is
    /// the live case: a Nix `result` link points at a store directory,
    /// and a walk that followed it would digest the closure.
    #[cfg(unix)]
    #[test]
    fn symlinks_are_members_targets_or_nothing_depending_on_what_they_point_at() {
        use std::os::unix::fs::symlink;
        let tmp = Tmp::new("links");
        let real = tmp.file("real.md", b"# real");
        let dir = tmp.dir("payload");
        tmp.file("payload/inner.md", b"# inner");
        symlink(&real, tmp.path().join("link.md")).expect("a file symlink");
        symlink(&dir, tmp.path().join("result")).expect("a dir symlink");
        symlink(tmp.path().join("gone.md"), tmp.path().join("broken.md"))
            .expect("a broken symlink");
        let tree = walk_tree(tmp.path()).expect("walking the fixture");
        assert_eq!(
            members(&tree),
            vec!["link.md", "payload/inner.md", "real.md"]
        );
        let link = tree
            .files
            .iter()
            .find(|f| f.rel_path == "link.md")
            .expect("the link is a member");
        let target = tree
            .files
            .iter()
            .find(|f| f.rel_path == "real.md")
            .expect("the target is a member");
        assert!(link.symlink && !target.symlink);
        assert_eq!(link.content_hash, target.content_hash);
    }

    /// The digest is a function of the tree and of nothing else.
    ///
    /// Two walks of one unchanged tree, which is the property the whole
    /// method rests on: if this can differ, a materialize diff means
    /// nothing.
    #[test]
    fn the_digest_is_stable_across_two_walks_of_one_tree() {
        let tmp = Tmp::new("stable");
        tmp.file("a.md", b"one");
        tmp.file("b/c.md", b"two");
        tmp.file("b/d/e.md", b"three");
        let first = walk_tree(tmp.path()).expect("the first walk");
        let second = walk_tree(tmp.path()).expect("the second walk");
        assert_eq!(first.digest(), second.digest());
        assert_eq!(first.files, second.files);
    }

    /// Every field in the line format moves the digest.
    ///
    /// One test over four perturbations rather than four tests, because
    /// what is being asserted is that the *set* of fields is complete:
    /// a digest missing the exec bit would pass three of them.
    #[cfg(unix)]
    #[test]
    fn each_field_of_the_line_format_changes_the_digest() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let tmp = Tmp::new("fields");
        tmp.file("a.md", b"one");
        let base = walk_tree(tmp.path()).expect("the base walk").digest();

        // Content.
        tmp.file("a.md", b"two");
        let content = walk_tree(tmp.path())
            .expect("after a content change")
            .digest();
        assert_ne!(base, content);

        // Name, same content.
        tmp.file("a.md", b"one");
        fs::rename(tmp.path().join("a.md"), tmp.path().join("b.md")).expect("a rename");
        let renamed = walk_tree(tmp.path()).expect("after a rename").digest();
        assert_ne!(base, renamed);

        // Exec bit, same name and content.
        fs::rename(tmp.path().join("b.md"), tmp.path().join("a.md")).expect("renaming back");
        assert_eq!(base, walk_tree(tmp.path()).expect("restored").digest());
        let mut perms = fs::metadata(tmp.path().join("a.md"))
            .expect("metadata")
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(tmp.path().join("a.md"), perms).expect("chmod");
        let exec = walk_tree(tmp.path()).expect("after a chmod").digest();
        assert_ne!(base, exec);

        // Symlink-ness, same bytes. A regular file replaced by a link
        // to an identical file is the one perturbation `sha256(bytes)`
        // alone cannot see.
        let other = Tmp::new("fields-target");
        let target = other.file("a.md", b"one");
        fs::remove_file(tmp.path().join("a.md")).expect("removing the regular file");
        symlink(&target, tmp.path().join("a.md")).expect("a symlink in its place");
        let linked = walk_tree(tmp.path())
            .expect("after a symlink swap")
            .digest();
        assert_ne!(base, linked);
    }

    /// A build that touches only skipped directories does not move the
    /// digest.
    ///
    /// The property the membership rule exists for, stated as a test
    /// rather than as a paragraph: `newest_mtime`'s docstring says a
    /// probe that saw build output "would report every tree as stale
    /// forever", and the digest inherits exactly that requirement.
    #[test]
    fn build_output_does_not_move_the_digest() {
        let tmp = Tmp::new("build");
        tmp.file("src/lib.rs", b"pub fn f() {}");
        let before = walk_tree(tmp.path()).expect("before").digest();
        tmp.file("target/debug/deps/libx.rlib", b"\0\0\0 lots of bytes");
        tmp.file("target/CACHEDIR.TAG", b"Signature: 8a477f597d28d172");
        tmp.file("__pycache__/x.cpython-313.pyc", b"\0\0");
        let after = walk_tree(tmp.path()).expect("after").digest();
        assert_eq!(before, after);
    }

    /// An empty tree digests as `sha256("")`.
    ///
    /// Pinned to the literal rather than computed, because the value is
    /// the contract: a caller comparing digests across a materialize
    /// has to be able to tell "nothing there" from "I could not look",
    /// and this function never returns the second.
    #[test]
    fn an_empty_tree_digests_as_the_hash_of_no_bytes() {
        let tmp = Tmp::new("empty");
        let tree = walk_tree(tmp.path()).expect("walking an empty fixture");
        assert!(tree.files.is_empty());
        assert_eq!(
            tree.digest(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    /// The NUL separator cannot be forged by a path, and a tab one
    /// can.
    ///
    /// Constructed rather than argued. One tree holds two ordinary
    /// files; the other holds a single file whose *name* spells the
    /// first tree's two lines, which is legal on Linux — a filename may
    /// hold any byte but `/` and NUL. The test renders both trees a
    /// second time with `\t` in place of `\0` and asserts those
    /// renderings are **equal**, so the collision is exhibited rather
    /// than asserted away, and then asserts the real digests differ.
    ///
    /// That is the whole argument for specifying the line format
    /// instead of leaving it as "the fields, concatenated". No live
    /// path looks like this; the format is a contract that later steps
    /// compare across a `materialize`, so it has to hold for inputs
    /// nobody intends.
    #[test]
    fn a_tab_separated_line_format_would_collide_and_a_nul_one_cannot() {
        let hash_x = hash_bytes(b"x");
        let forged = format!("a.md\t{hash_x}\t-\t-\nb.md");

        let two = Tmp::new("forge-two");
        two.file("a.md", b"x");
        two.file("b.md", b"y");
        let one = Tmp::new("forge-one");
        one.file(&forged, b"y");

        let two = walk_tree(two.path()).expect("the two-file tree");
        let one = walk_tree(one.path()).expect("the one-file tree");

        // The format this module deliberately does not use.
        let with_tabs = |tree: &Tree| -> String {
            tree.files
                .iter()
                .map(|f| {
                    format!(
                        "{}\t{}\t{}\t{}\n",
                        f.rel_path,
                        f.content_hash.as_deref().unwrap_or("unreadable"),
                        if f.executable { "x" } else { "-" },
                        if f.symlink { "l" } else { "-" },
                    )
                })
                .collect()
        };
        assert_eq!(
            with_tabs(&two),
            with_tabs(&one),
            "the forged name was supposed to spell the other tree's two lines"
        );
        assert_ne!(two.digest(), one.digest());
    }

    /// `bytes_read` counts the content and stays out of the digest.
    #[test]
    fn bytes_read_is_reported_and_not_digested() {
        let tmp = Tmp::new("bytes");
        tmp.file("a.md", b"12345");
        tmp.file("b.md", b"67890");
        let tree = walk_tree(tmp.path()).expect("walking");
        assert_eq!(tree.bytes_read, 10);
        // Same content, different distribution across two files: the
        // digest moves because the names and hashes do, so this test
        // cannot assert the negative directly. What it can assert is
        // that the field is not in the line format, by digesting a
        // `Tree` built by hand.
        let hand = Tree {
            root: tmp.path().to_path_buf(),
            files: tree.files.clone(),
            skipped: Vec::new(),
            git_authority: false,
            bytes_read: 0,
        };
        assert_eq!(hand.digest(), tree.digest());
    }

    /// `skipped` is not in the digest either.
    ///
    /// Deliberate and worth a test rather than a comment: the digest's
    /// job is to describe what a materialize would have to reproduce,
    /// and a file the scan refuses to return is a file no materialize
    /// writes. A digest that moved when a stray appeared would report
    /// churn for every `.qqq` an agent drops in a workspace.
    #[test]
    fn a_skipped_file_does_not_move_the_digest() {
        let tmp = Tmp::new("skipdigest");
        tmp.file("a.md", b"one");
        let before = walk_tree(tmp.path()).expect("before");
        tmp.file("mystery.qqq", b"not a known shape");
        let after = walk_tree(tmp.path()).expect("after");
        assert_eq!(before.digest(), after.digest());
        assert!(before.skipped.is_empty());
        assert_eq!(after.skipped, vec!["mystery.qqq"]);
    }

    /// An unreadable non-asset file is dropped and an unreadable asset
    /// is a member with no hash.
    ///
    /// Rule 6, which is the membership rule upstream's own description
    /// of the scan does not mention. Runs as a non-root user only —
    /// mode 0 is readable by root — so it checks the condition it is
    /// about and skips rather than lying when it cannot.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_is_a_member_only_if_its_type_is_an_asset() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = Tmp::new("unreadable");
        tmp.file("a.md", b"readable");
        let text = tmp.file("secret.py", b"s = 1");
        let asset = tmp.file("logo.png", b"\x89PNG not really");
        for path in [&text, &asset] {
            let mut perms = fs::metadata(path).expect("metadata").permissions();
            perms.set_mode(0o000);
            fs::set_permissions(path, perms).expect("chmod 000");
        }
        if fs::read(&text).is_ok() {
            // Running as root, or on a filesystem that ignores the
            // mode. The assertion below would pass for the wrong
            // reason, so say nothing instead.
            return;
        }
        let tree = walk_tree(tmp.path()).expect("walking");
        assert_eq!(members(&tree), vec!["a.md", "logo.png"]);
        let png = &tree.files[1];
        assert_eq!(png.content_hash, None);
        assert!(tree.skipped.is_empty(), "{:?}", tree.skipped);
    }

    /// A root that does not exist is an error, not an empty tree.
    ///
    /// The one failure this function returns rather than absorbs, and
    /// the distinction the digest's contract needs: `sha256("")` means
    /// "a tree with nothing in it", so "there is no tree" must not
    /// produce it.
    #[test]
    fn a_missing_root_is_an_error_rather_than_an_empty_digest() {
        let tmp = Tmp::new("missing");
        let gone = tmp.path().join("no-such-directory");
        assert!(walk_tree(&gone).is_err());
        // `scan_directory` canonicalises first, so its error arrives
        // from a different call. Same contract, and worth asserting
        // rather than inferring: the canonicalise is the new step and
        // is the one that could have swallowed this.
        assert!(scan_directory(&gone).is_err());
    }

    // ---- step 2: the record and its three consumers ----

    /// `splitlines` breaks on eleven characters and `str::lines` on two.
    ///
    /// The cases are the ones that separate the two implementations, not
    /// a sample: every boundary in the set, `\r\n` as one rather than
    /// two, a trailing boundary adding no line, and the empty string.
    /// `\x1f` is in the list to assert the *negative* — it is in
    /// Python's `\s` and is not a line break.
    #[test]
    fn count_lines_is_splitlines_and_not_str_lines() {
        assert_eq!(count_lines(""), 0);
        assert_eq!(count_lines("a"), 1);
        assert_eq!(count_lines("a\n"), 1);
        assert_eq!(count_lines("a\nb"), 2);
        assert_eq!(count_lines("\n"), 1);
        assert_eq!(count_lines("\n\n"), 2);
        assert_eq!(count_lines("a\n\n"), 2);
        assert_eq!(count_lines("a\r\nb"), 2);
        assert_eq!(count_lines("a\r\n"), 1);
        for sep in [
            '\n', '\r', '\u{0b}', '\u{0c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
            '\u{2029}',
        ] {
            let text = format!("a{sep}b");
            assert_eq!(count_lines(&text), 2, "{sep:?} should be a line boundary");
            assert_eq!(
                text.lines().count(),
                if sep == '\n' { 2 } else { 1 },
                "the case for not using str::lines has changed for {sep:?}"
            );
        }
        // The unit separator is not a line break.
        assert_eq!(count_lines("a\u{1f}b"), 1);
        // A `\n` that follows a *different* boundary still counts.
        assert_eq!(count_lines("a\u{0b}\nb"), 3);
    }

    /// The two line counts in this crate disagree, and by how much.
    ///
    /// Not a parity test — both halves are reproductions of Python and
    /// both are right about their own column. It is here so that a
    /// future reader who notices the duplication and merges them has to
    /// delete an assertion that says the merge is wrong. See
    /// [`count_lines`] for the measurement on live data.
    #[test]
    fn the_two_line_counts_in_this_crate_are_not_the_same_function() {
        for text in ["a\n", "a\nb\n", "x\n\n"] {
            assert_eq!(
                crate::fileset::line_count(text) as usize,
                count_lines(text) + 1,
                "file_contents.line_count counts the empty run after the \
                 final newline and project_files.lines_of_code does not"
            );
        }
        // They agree on content with no trailing newline, and on empty.
        for text in ["", "a", "a\nb"] {
            assert_eq!(crate::fileset::line_count(text) as usize, count_lines(text));
        }
    }

    /// `errors='ignore'` deletes; `from_utf8_lossy` substitutes.
    ///
    /// The third case is the one that reaches a stored column: a single
    /// stray byte inside an identifier changes which characters are
    /// adjacent, so the two decoders produce different *component
    /// names* and not merely different text.
    #[test]
    fn the_decode_deletes_invalid_bytes_rather_than_replacing_them() {
        assert_eq!(decode_utf8_ignoring_errors(b"plain ascii"), "plain ascii");
        assert_eq!(decode_utf8_ignoring_errors(b"\xff\xfe"), "");
        // A truncated-but-legal prefix at the end is dropped.
        assert_eq!(decode_utf8_ignoring_errors(b"\xe2\x82"), "");
        assert_eq!(decode_utf8_ignoring_errors(b"\xe2\x82A"), "A");
        // Surrogate bytes, which are invalid UTF-8 however they are
        // counted.
        assert_eq!(decode_utf8_ignoring_errors(b"a\xed\xa0\x80b"), "ab");
        // Valid multi-byte content survives, including the NEL that
        // `count_lines` then breaks on.
        assert_eq!(decode_utf8_ignoring_errors(b"a\xc2\x85b"), "a\u{85}b");

        let corrupt = b"def f\x80oo():";
        assert_eq!(decode_utf8_ignoring_errors(corrupt), "def foo():");
        assert_eq!(String::from_utf8_lossy(corrupt), "def f\u{fffd}oo():");
        assert_eq!(
            extract_component_name("x.py", &decode_utf8_ignoring_errors(corrupt)),
            "foo"
        );
        assert_eq!(
            extract_component_name("x.py", &String::from_utf8_lossy(corrupt)),
            "f",
            "the lossy decode is what this port must not do"
        );
    }

    /// Suffix and stem are CPython **3.13**'s, not 3.14's.
    ///
    /// The four rows marked below are where the two interpreters
    /// disagree, and they are the reason this test spells the expected
    /// values out rather than describing the rule: an upgrade of the
    /// dev shell's `python3` must not be able to quietly make the port
    /// wrong about the interpreter the reference binary actually runs.
    #[test]
    fn suffix_and_stem_are_cpython_3_13s_and_not_3_14s() {
        let cases = [
            ("a.tar.gz", ".gz", "a.tar"),
            (".gitignore", "", ".gitignore"),
            ("a", "", "a"),
            (".x.py", ".py", ".x"),
            ("x.PY", ".PY", "x"),
            ("..", "", ".."),
            (".", "", ""),
            ("", "", ""),
            // The four that moved in 3.14. 3.14 gives, in order:
            // "." / "a", "." / "a.", "" / "....py", "" / "..py".
            ("a.", "", "a."),
            ("a..", "", "a.."),
            ("....py", ".py", "..."),
            ("..py", ".py", "."),
        ];
        for (name, suffix, stem) in cases {
            assert_eq!(path_suffix(name), suffix, "suffix of {name:?}");
            assert_eq!(path_stem(name), stem, "stem of {name:?}");
        }
    }

    /// `PurePosixPath(p).name` is not "the text after the last slash".
    ///
    /// Measured against the 3.13.15 interpreter the `templedb` launcher
    /// `exec`s. The three interesting cases are the ones where pathlib
    /// drops a component that a `rsplit('/')` would keep or return:
    /// `"src/"` is `"src"` and not `""`, `"a/b/./"` is `"b"`, and
    /// `"a/."` is `"a"`. `..` is **not** dropped, which is why only `.`
    /// is filtered.
    #[test]
    fn the_basename_is_pathlibs_and_not_the_text_after_the_last_slash() {
        let cases: [(&str, &str); 14] = [
            ("src/a.rs", "a.rs"),
            ("src//a.rs", "a.rs"),
            ("src/", "src"),
            ("a/./b.rs", "b.rs"),
            ("a/b/./", "b"),
            ("./a.rs", "a.rs"),
            ("/abs/a.rs", "a.rs"),
            ("a/..", ".."),
            ("", ""),
            (".", ""),
            ("..", ".."),
            ("a/.", "a"),
            ("a//", "a"),
            ("x/./.gitignore", ".gitignore"),
        ];
        for (path, want) in cases {
            assert_eq!(pathlib_basename(path), want, "basename of {path:?}");
        }
    }

    /// `str(PurePosixPath(p))`, at one example per rule.
    ///
    /// Measured against the 3.13.15 interpreter the launcher `exec`s.
    /// This is the hermetic half; the exhaustive one is
    /// `checkout_parity.rs`, which needs that interpreter.
    #[test]
    fn a_path_is_spelled_the_way_pathlib_spells_it() {
        let cases: [(&str, &str); 14] = [
            ("/tmp/x", "/tmp/x"),
            ("/tmp/x/", "/tmp/x"),
            ("/tmp//x", "/tmp/x"),
            ("/tmp/./x", "/tmp/x"),
            ("/tmp/x/.", "/tmp/x"),
            ("/tmp/a/../b", "/tmp/a/../b"),
            ("//tmp/x", "//tmp/x"),
            ("///tmp/x", "/tmp/x"),
            ("/", "/"),
            ("//", "//"),
            ("./a", "a"),
            ("", "."),
            ("./", "."),
            ("/tmp/.x", "/tmp/.x"),
        ];
        for (path, want) in cases {
            assert_eq!(pathlib_str(path), want, "spelling of {path:?}");
        }
    }

    /// `templedb commit`'s `component_name`, which is
    /// [`pathlib_basename`] composed with [`path_stem`].
    ///
    /// The composition is what `Path(change.file_path).stem` evaluates
    /// to and the order is not interchangeable: taking the stem of the
    /// whole path first would make `component_name` of
    /// `"dir.v2/a.rs"` be `"dir"`, because the last dot in the *path*
    /// is in the directory.
    ///
    /// Four of these are shapes CPython **3.14** answers differently,
    /// and they are the reason this is pinned at the call-site shape
    /// rather than only on names: `"trailing."` is `"trailing."` here
    /// and `"trailing"` on 3.14, and `"..leading"` is `"."` here and
    /// `"..leading"` on 3.14.
    #[test]
    fn the_commit_writers_component_name_is_the_stem_of_the_basename() {
        let cases: [(&str, &str, &str); 9] = [
            ("src/thing.rs", "thing.rs", "thing"),
            ("deep/dir/a.tar.gz", "a.tar.gz", "a.tar"),
            ("dir/.gitignore", ".gitignore", ".gitignore"),
            ("dir.v2/a.rs", "a.rs", "a"),
            ("trailing.", "trailing.", "trailing."),
            ("dir/trailing..", "trailing..", "trailing.."),
            ("..leading", "..leading", "."),
            ("....x", "....x", "..."),
            ("plain", "plain", "plain"),
        ];
        for (path, want_name, want_stem) in cases {
            let name = pathlib_basename(path);
            assert_eq!(name, want_name, "file_name of {path:?}");
            assert_eq!(path_stem(name), want_stem, "component_name of {path:?}");
        }
        // The order matters, stated as an assertion rather than only in
        // the comment above: stem-then-basename gets this one wrong.
        assert_ne!(path_stem("dir.v2/a.rs"), "a");
    }

    /// Each language's table, in its order, plus the fallback.
    #[test]
    fn component_names_come_from_the_table_the_suffix_selects() {
        // The stem, for every suffix no table claims — including the
        // upper-case spelling of one that is claimed.
        assert_eq!(
            extract_component_name("notes.md", "# class Heading"),
            "notes"
        );
        assert_eq!(extract_component_name("x.PY", "class Thing:"), "x");
        assert_eq!(extract_component_name(".gitignore", "target"), ".gitignore");

        assert_eq!(
            extract_component_name("a.py", "import os\nclass Thing:\n"),
            "Thing"
        );
        assert_eq!(extract_component_name("a.py", "def f():\n    pass\n"), "f");
        // `class` beats `def` wherever each appears, because the table
        // is ordered and each entry searches the whole file.
        assert_eq!(
            extract_component_name("a.py", "def early():\n    pass\nclass Late:\n"),
            "Late"
        );

        assert_eq!(
            extract_component_name("a.rs", "fn helper() {}\npub fn api() {}"),
            "api"
        );
        assert_eq!(extract_component_name("a.rs", "fn only() {}"), "only");
        assert_eq!(extract_component_name("a.rs", "struct S;"), "S");
        assert_eq!(
            extract_component_name("a.rs", "pub struct P;\nstruct S;"),
            "P"
        );

        for ext in ["jsx", "tsx", "ts", "js", "cjs", "mjs"] {
            let name = format!("a.{ext}");
            assert_eq!(
                extract_component_name(&name, "export function Widget() {}"),
                "Widget"
            );
            assert_eq!(
                extract_component_name(&name, "export default const Thing = 1"),
                "Thing"
            );
            assert_eq!(
                extract_component_name(&name, "function plain() {}"),
                "plain"
            );
            assert_eq!(
                extract_component_name(&name, "export default Legacy"),
                "Legacy"
            );
        }

        assert_eq!(
            extract_component_name("a.go", "type T struct{}\nfunc F() {}"),
            "F"
        );
        assert_eq!(extract_component_name("a.go", "type T struct{}"), "T");

        assert_eq!(
            extract_component_name("a.rb", "module M\n  class C\n  end\nend"),
            "C"
        );
        assert_eq!(extract_component_name("a.rb", "module M\nend"), "M");
        assert_eq!(extract_component_name("a.rb", "def m\nend"), "m");

        // No pattern matches: the stem again.
        assert_eq!(extract_component_name("empty.py", ""), "empty");
    }

    /// Python's `\w` and `\s`, not the `regex` crate's.
    ///
    /// Four assertions, one per direction of each disagreement. The
    /// oracle checks all 1,112,064 code points; these are the four that
    /// would be wrong if someone replaced the classes with `\w` and
    /// `\s`, and they are in a hermetic test so the replacement fails
    /// without python3 on PATH.
    #[test]
    fn the_patterns_use_pythons_word_and_space_classes() {
        // `²` has a numeric value, so Python's `\w` matches it and the
        // regex crate's does not.
        assert_eq!(
            extract_component_name("a.py", "def f\u{b2}oo():"),
            "f\u{b2}oo"
        );
        assert_eq!(extract_component_name("a.py", "def h\u{bd}:"), "h\u{bd}");
        // A combining mark is the regex crate's `\w` and not Python's,
        // so the capture must stop before it.
        assert_eq!(extract_component_name("a.py", "def e\u{301}x:"), "e");
        // `\x1c` is Python's `\s` and is not `\p{White_Space}`.
        assert_eq!(extract_component_name("a.py", "def\u{1c}spaced:"), "spaced");
        // `\x1f` too, and it is the one that is `\s` without being a
        // line break.
        assert_eq!(extract_component_name("a.py", "class\u{1f}Sep:"), "Sep");
    }

    /// The record `scan_directory` returns, over a tree with no git.
    ///
    /// The integration of the three new fields with the membership rule:
    /// an asset type is a member with no component name and no lines, a
    /// text member is analysed, and the paths are absolute and relative
    /// forms of the same thing.
    #[test]
    fn scan_directory_fills_the_record_and_leaves_assets_unanalysed() {
        let tmp = Tmp::new("record");
        tmp.file("src/lib.rs", b"mod a;\npub fn api() {}\n");
        tmp.file("logo.png", b"\x89PNG\r\n\x1a\n not really");
        tmp.file("mystery.qqq", b"unrecognised");
        let scan = scan_directory(tmp.path()).expect("scanning the fixture");
        assert!(!scan.git_authority);
        assert_eq!(scan.skipped, vec!["mystery.qqq"]);

        let paths: Vec<&str> = scan
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .collect();
        assert_eq!(paths, vec!["logo.png", "src/lib.rs"]);

        let png = &scan.files[0];
        assert_eq!(png.file_type, "image_png");
        assert_eq!(png.file_name, "logo.png");
        assert_eq!(png.component_name, None);
        assert_eq!(png.lines_of_code, 0);

        let lib = &scan.files[1];
        assert_eq!(lib.file_type, "rust");
        assert_eq!(lib.file_name, "lib.rs");
        assert_eq!(lib.component_name.as_deref(), Some("api"));
        assert_eq!(lib.lines_of_code, 2);
        assert_eq!(
            lib.absolute_path,
            scan.root.join("src/lib.rs").to_string_lossy()
        );
        assert!(Path::new(&lib.absolute_path).is_absolute());
    }

    /// The two public walks accept the same files.
    ///
    /// The assertion the shared `walk` exists to make true. A port that
    /// implemented the scan beside the digest instead of under it would
    /// pass every other test in this module and would be free to drift
    /// on exactly the file a bad `materialize` lost.
    #[test]
    fn the_digest_and_the_scan_agree_on_membership() {
        let tmp = Tmp::new("sharedrule");
        tmp.file("a.py", b"x = 1\n");
        tmp.file("a.py~", b"backup");
        tmp.file("target/debug/x.rs", b"fn g() {}");
        tmp.file(".turbo/cache.json", b"{}");
        tmp.file("mystery.qqq", b"?");
        tmp.file("deep/nested/doc.md", b"# hi\n");
        let tree = walk_tree(tmp.path()).expect("digesting");
        let scan = scan_directory(tmp.path()).expect("scanning");
        let from_tree: Vec<&str> = tree.files.iter().map(|f| f.rel_path.as_str()).collect();
        let from_scan: Vec<&str> = scan
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .collect();
        assert_eq!(from_tree, from_scan);
        assert_eq!(tree.skipped, scan.skipped);
        assert_eq!(tree.git_authority, scan.git_authority);
    }

    /// An unreadable asset is still a member of a scan, and is not read.
    ///
    /// Rule 6 from the scan's side. `walk_tree` reports `content_hash:
    /// None` for this file; `scan_directory` never opens it at all, and
    /// the record is identical either way — which is the evidence that
    /// [`Work`]'s read decision is not observable in the answer.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_asset_is_scanned_without_being_opened() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = Tmp::new("scanunreadable");
        tmp.file("a.md", b"readable\n");
        let text = tmp.file("secret.py", b"class Hidden:\n");
        let asset = tmp.file("logo.png", b"\x89PNG");
        for path in [&text, &asset] {
            let mut perms = fs::metadata(path).expect("metadata").permissions();
            perms.set_mode(0o000);
            fs::set_permissions(path, perms).expect("chmod 000");
        }
        if fs::read(&text).is_ok() {
            return;
        }
        let scan = scan_directory(tmp.path()).expect("scanning");
        let paths: Vec<&str> = scan
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .collect();
        assert_eq!(paths, vec!["a.md", "logo.png"]);
        let png = &scan.files[1];
        assert_eq!(png.component_name, None);
        assert_eq!(png.lines_of_code, 0);
        assert!(scan.skipped.is_empty(), "{:?}", scan.skipped);
    }

    /// Rule 2.5, which is [`Work::Untracked`]'s alone: a path the caller
    /// already holds a row for is subtracted.
    ///
    /// Subtractive rather than lossy, which is the point — the question
    /// `classify_edit_tree` asks is which members the database has
    /// *never* seen, so a tracked path being absent from this answer is
    /// the answer rather than a miss.
    ///
    /// The ordering is asserted with a capital in the set because
    /// Python's `sorted()` is by code point and this walk sorts by
    /// bytes. UTF-8 makes those the same order, which is why the port is
    /// allowed to sort the cheaper way; `B.md` before `a.py` is the
    /// shortest case that fails if either side ever sorts
    /// case-insensitively.
    #[test]
    fn a_tracked_path_is_subtracted_and_the_rest_come_back_sorted() {
        let tmp = Tmp::new("untracked-tracked");
        tmp.file("a.py", b"x = 1\n");
        tmp.file("B.md", b"# b\n");
        tmp.file("deep/c.rs", b"fn c() {}\n");
        let nothing_tracked = BTreeSet::new();
        let no_nested = BTreeSet::new();

        let all = untracked_in_tree(tmp.path(), &nothing_tracked, &no_nested).expect("walking");
        assert_eq!(all, vec!["B.md", "a.py", "deep/c.rs"]);

        let tracked: BTreeSet<String> = ["a.py".to_string(), "deep/c.rs".to_string()]
            .into_iter()
            .collect();
        let rest = untracked_in_tree(tmp.path(), &tracked, &no_nested).expect("walking");
        assert_eq!(rest, vec!["B.md"]);
    }

    /// Rule 1's second half, also [`Work::Untracked`]'s alone: a
    /// directory that is some other checkout's root is not entered.
    ///
    /// The incident the filter exists for is in the `Limits` doc —
    /// workspaces nest as `edit-workspaces/<slug>/<session-name>/`, so
    /// a walk of the parent otherwise reports every sibling session's
    /// files as this tree's untracked work and makes the parent row
    /// permanently unprunable. Asserted in both directions, because a
    /// filter that pruned unconditionally would pass a one-sided test.
    #[test]
    fn a_nested_checkout_root_is_not_entered_and_an_ordinary_directory_is() {
        let tmp = Tmp::new("untracked-nested");
        tmp.file("own.py", b"x = 1\n");
        tmp.file("session-a/theirs.py", b"y = 2\n");
        let nothing_tracked = BTreeSet::new();

        let open = untracked_in_tree(tmp.path(), &nothing_tracked, &BTreeSet::new())
            .expect("walking with no nested roots");
        assert_eq!(open, vec!["own.py", "session-a/theirs.py"]);

        let nested: BTreeSet<PathBuf> = [tmp
            .path()
            .join("session-a")
            .canonicalize()
            .expect("canonicalising the nested root")]
        .into_iter()
        .collect();
        let pruned = untracked_in_tree(tmp.path(), &nothing_tracked, &nested)
            .expect("walking with one nested root");
        assert_eq!(pruned, vec!["own.py"]);
    }

    /// Rule 5 as [`Work::Untracked`] changes it: an unclassifiable file
    /// is never untracked work, in any tree.
    ///
    /// Python's test is `if scanner.get_file_type(p)`, and
    /// `get_file_type` is `classify_path` of the relative path and
    /// nothing else — no git authority and no generic fallback, so there
    /// is no tree in which it answers for a name the table does not
    /// claim. That is why the header's table says *always* dropped here
    /// where the scan's column says "generic in a repo", and it is the
    /// one of the three differences that reads like an oversight until
    /// you follow `get_file_type` to its one line.
    #[test]
    fn an_unclassifiable_file_is_never_untracked_work() {
        let tmp = Tmp::new("untracked-unclassifiable");
        tmp.file("notes.md", b"# notes\n");
        tmp.file("mystery.qqq", b"what am i\n");
        tmp.file("deep/also.zzz", b"nor i\n");
        let untracked =
            untracked_in_tree(tmp.path(), &BTreeSet::new(), &BTreeSet::new()).expect("walking");
        assert_eq!(untracked, vec!["notes.md"]);
    }

    /// Rule 6 does not exist for [`Work::Untracked`], and its absence is
    /// a *membership* difference rather than a saving.
    ///
    /// `_untracked_in_tree` asks a question of the path and appends; it
    /// never opens a file. So an unreadable text file is a scan
    /// non-member and an untracked member, and a tree holding one is
    /// unprunable on its account. Reproduced rather than smoothed over:
    /// failing toward keeping a tree is the direction upstream's
    /// docstring argues for, and this is one of the few places the two
    /// projections can be shown to disagree on a single file.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_text_file_is_untracked_work_and_not_a_scan_member() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = Tmp::new("untracked-unreadable");
        tmp.file("open.md", b"readable\n");
        let secret = tmp.file("secret.py", b"class Hidden:\n");
        let mut perms = fs::metadata(&secret).expect("metadata").permissions();
        perms.set_mode(0o000);
        fs::set_permissions(&secret, perms).expect("chmod 000");
        if fs::read(&secret).is_ok() {
            return; // running as root; the rule is untestable here
        }

        let scan = scan_directory(tmp.path()).expect("scanning");
        let scanned: Vec<&str> = scan
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .collect();
        assert_eq!(scanned, vec!["open.md"]);

        let untracked =
            untracked_in_tree(tmp.path(), &BTreeSet::new(), &BTreeSet::new()).expect("walking");
        assert_eq!(untracked, vec!["open.md", "secret.py"]);
    }

    /// The rules the table marks `same` are shared rather than
    /// reimplemented.
    ///
    /// `SKIP_DIRS` and `is_ignored_path` both run for
    /// [`Work::Untracked`] because membership has one implementation. A
    /// port that wrote the third projection beside the walk instead of
    /// under it would be free to let a `__pycache__` tree read as work,
    /// which is the exact failure upstream's docstring names: "a tree
    /// full of `__pycache__` and `.direnv` debris must not read as work,
    /// or nothing is ever prunable".
    #[test]
    fn the_shared_rules_still_run_for_the_untracked_walk() {
        let tmp = Tmp::new("untracked-shared");
        tmp.file("keep.py", b"x = 1\n");
        tmp.file("__pycache__/keep.cpython-313.pyc", b"\0\0");
        tmp.file("node_modules/pkg/index.js", b"module.exports = 1;\n");
        tmp.file("keep.py~", b"backup\n");
        tmp.file("src/.#keep.py", b"lock\n");
        let untracked =
            untracked_in_tree(tmp.path(), &BTreeSet::new(), &BTreeSet::new()).expect("walking");
        assert_eq!(untracked, vec!["keep.py"]);
    }

    /// The third projection differs from the scan in exactly the three
    /// places the module header's table says, and nowhere else.
    ///
    /// The companion to
    /// [`the_digest_and_the_scan_agree_on_membership`], and the reason
    /// [`Work::Untracked`] needed a note saying it breaks the flag's
    /// rule. Four files, each one a different cell of that table:
    /// `tracked.py` is rule 2.5, `session-a/theirs.py` is rule 1's
    /// second half, `mystery.qqq` is rule 5, and `shared.md` is the
    /// agreement the other three are measured against — without it a
    /// walk that returned nothing at all would pass.
    #[test]
    fn the_untracked_walk_differs_from_the_scan_only_where_the_table_says() {
        let tmp = Tmp::new("untracked-table");
        tmp.file("shared.md", b"# both\n");
        tmp.file("tracked.py", b"x = 1\n");
        tmp.file("mystery.qqq", b"?\n");
        tmp.file("session-a/theirs.py", b"y = 2\n");

        let tracked: BTreeSet<String> = ["tracked.py".to_string()].into_iter().collect();
        let nested: BTreeSet<PathBuf> = [tmp
            .path()
            .join("session-a")
            .canonicalize()
            .expect("canonicalising the nested root")]
        .into_iter()
        .collect();

        let scan = scan_directory(tmp.path()).expect("scanning");
        let scanned: Vec<&str> = scan
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .collect();
        assert_eq!(
            scanned,
            vec!["session-a/theirs.py", "shared.md", "tracked.py"]
        );
        assert_eq!(scan.skipped, vec!["mystery.qqq"]);

        let untracked = untracked_in_tree(tmp.path(), &tracked, &nested).expect("walking");
        assert_eq!(untracked, vec!["shared.md"]);
    }

    /// Pin a file's mtime, for the probe's tests.
    ///
    /// `tree_parity.rs`'s `pin_mtime` and the duplication is deliberate
    /// for the reason [`reference_runtime`] is duplicated: a unit test
    /// module and an integration test target do not share code without
    /// a `tests/common/`, and six lines is cheaper than the first thing
    /// two test targets can break together.
    ///
    /// [`reference_runtime`]: # "tests/tree_parity.rs"
    fn pin(path: &Path, secs: u64, nsecs: u32) {
        use std::time::{Duration, SystemTime};
        let when = SystemTime::UNIX_EPOCH + Duration::new(secs, nsecs);
        let file = fs::File::options().write(true).open(path).expect("opening");
        file.set_times(fs::FileTimes::new().set_modified(when))
            .expect("pinning an mtime");
    }

    /// The mtime a pinned file carries, as `st_mtime` is computed.
    ///
    /// Read back rather than recomputed from the pin, so a filesystem
    /// with coarse timestamps fails the pin's own assertion rather than
    /// the probe's.
    fn pinned(path: &Path, secs: u64) -> f64 {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(path).expect("stat");
        assert_eq!(meta.mtime() as u64, secs, "the pin did not take");
        meta.mtime() as f64 + 1e-9 * meta.mtime_nsec() as f64
    }

    /// The probe answers with the newest member, and `None` for a tree
    /// with none.
    ///
    /// `None` is the case worth a test of its own: it is the same value
    /// a caller would get for "nothing changed", and
    /// [`crate::working_state_staleness`] has to treat it as stale.
    #[test]
    fn the_probe_takes_the_newest_member_and_none_from_an_empty_tree() {
        let tmp = Tmp::new("mtime-basic");
        assert_eq!(newest_mtime(tmp.path()).expect("walking"), None);

        let old = tmp.file("a.rs", b"fn a() {}\n");
        let new = tmp.file("b.rs", b"fn b() {}\n");
        pin(&old, 1_700_000_000, 0);
        pin(&new, 1_700_000_010, 250_000_000);
        assert_eq!(
            newest_mtime(tmp.path()).expect("walking"),
            Some(pinned(&new, 1_700_000_010))
        );

        // Order-independent: making the older file the newer one moves
        // the answer, which a `max` over the wrong variable would not.
        pin(&old, 1_700_000_020, 0);
        assert_eq!(
            newest_mtime(tmp.path()).expect("walking"),
            Some(pinned(&old, 1_700_000_020))
        );
    }

    /// The three rules the probe shares with the scan, each one holding
    /// the newest file on disk.
    ///
    /// One tree rather than three, because the assertion is that the
    /// answer is `kept.rs` — which is only informative while every
    /// other file in the tree is newer than it. A tree per rule would
    /// pass if two of the three filters were missing and the third
    /// happened to catch everything.
    #[test]
    fn the_probe_applies_the_three_rules_it_shares_with_the_scan() {
        let tmp = Tmp::new("mtime-shared-rules");
        let kept = tmp.file("kept.rs", b"fn k() {}\n");
        let skip_dir = tmp.file("target/built.rs", b"fn b() {}\n");
        let debris = tmp.file("kept.rs~", b"fn old() {}\n");
        pin(&kept, 1_700_000_000, 0);
        pin(&skip_dir, 1_700_000_500, 0);
        pin(&debris, 1_700_000_600, 0);

        assert_eq!(
            newest_mtime(tmp.path()).expect("walking"),
            Some(pinned(&kept, 1_700_000_000)),
            "a build artifact or an editor backup must not make a tree look stale"
        );
    }

    /// The two rules it does **not** share, which is the finding.
    ///
    /// Both files are newer than the member, both are invisible to
    /// `scan_directory`, and both set the probe's answer. Asserted
    /// against the scan in the same test rather than in prose: the two
    /// sets are built by one walk, so a change that narrowed the probe
    /// to the scan's rule would fail here and nowhere else hermetic.
    #[test]
    fn the_probe_counts_the_two_kinds_of_file_the_scan_drops() {
        let tmp = Tmp::new("mtime-wider-rule");
        let member = tmp.file("a.rs", b"fn a() {}\n");
        let unrecognised = tmp.file("mystery.qqq", b"?\n");
        pin(&member, 1_700_000_000, 0);
        pin(&unrecognised, 1_700_000_500, 0);

        // Rule 5: no `.git`, so the scan records it as skipped.
        let scan = scan_directory(tmp.path()).expect("scanning");
        assert_eq!(scan.skipped, vec!["mystery.qqq"]);
        assert!(!scan.git_authority);
        assert_eq!(
            newest_mtime(tmp.path()).expect("walking"),
            Some(pinned(&unrecognised, 1_700_000_500))
        );

        // Rule 6: an unreadable text file, which the scan drops with
        // nothing recorded anywhere. Newer still, so it takes over the
        // answer — and `skipped` does not grow, which is the half of
        // this that no upstream field reports.
        let unreadable = tmp.file("notes.md", b"# secret\n");
        pin(&unreadable, 1_700_000_600, 0);
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).expect("chmod 000");
        }
        let scan = scan_directory(tmp.path()).expect("scanning");
        assert_eq!(scan.skipped, vec!["mystery.qqq"]);
        assert!(
            !scan.files.iter().any(|f| f.relative_path == "notes.md"),
            "an unreadable text file is not a scan member"
        );
        assert_eq!(
            newest_mtime(tmp.path()).expect("walking"),
            Some(pinned(&unreadable, 1_700_000_600))
        );
    }

    /// A broken symlink is dropped, and its own mtime is not the answer.
    ///
    /// The link is created last, so its `lstat` mtime is `now` and is
    /// newer than the pinned member by years. A port that stat'd the
    /// link rather than its target would return that instead, which is
    /// a failure mode no set comparison would catch — the path is
    /// absent from both sides either way.
    #[test]
    fn a_broken_symlink_is_not_the_newest_thing_in_the_tree() {
        let tmp = Tmp::new("mtime-dangling");
        let member = tmp.file("a.rs", b"fn a() {}\n");
        pin(&member, 1_700_000_000, 0);
        std::os::unix::fs::symlink("nowhere-at-all", tmp.path().join("gone"))
            .expect("a dangling symlink");

        assert_eq!(
            newest_mtime(tmp.path()).expect("walking"),
            Some(pinned(&member, 1_700_000_000))
        );
    }

    /// `st_mtime` is `sec + 1e-9 * nsec` and not the nanosecond count
    /// rescaled.
    ///
    /// The two expressions round differently at this magnitude — a
    /// double's spacing past 2^30 seconds is about 119 ns — and this
    /// pins the one CPython's `fill_time` uses. Hermetic, so it is a
    /// transcription check; `tree_parity.rs` compares the bits against
    /// CPython over the same nanosecond value.
    ///
    /// **120 ns, and the value had to be searched for.** The first
    /// draft used 999,999,999 on the reasoning that the extreme of the
    /// field is where rounding diverges, and the two expressions agree
    /// there exactly — the test failed on its own
    /// "is this discriminating" assertion rather than on the thing it
    /// was checking. Brute-forced over all 10^9 nanosecond values at
    /// this second: **the two disagree on 268,435,456 of them — which
    /// is exactly 2^28 — and 120 is the first**. Which is both the
    /// reason the obvious choice was a bad one and the argument for
    /// carrying the
    /// `assert_ne!`: without it the test would have passed, proved
    /// nothing, and read as though it had.
    #[test]
    fn the_probe_rounds_the_nanoseconds_the_way_cpython_does() {
        const SEC: i64 = 1_700_000_011;
        const NSEC: u32 = 120;
        let tmp = Tmp::new("mtime-rounding");
        let f = tmp.file("a.rs", b"x\n");
        pin(&f, SEC as u64, NSEC);

        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(&f).expect("stat");
        if meta.mtime_nsec() as u32 != NSEC {
            // A filesystem that cannot keep nanoseconds has nothing to
            // say about which rounding is right.
            return;
        }
        let got = newest_mtime(tmp.path())
            .expect("walking")
            .expect("a member");
        let cpython = SEC as f64 + 1e-9 * NSEC as f64;
        let rescaled = (SEC * 1_000_000_000 + NSEC as i64) as f64 / 1e9;
        assert_eq!(got.to_bits(), cpython.to_bits());
        assert_ne!(
            cpython.to_bits(),
            rescaled.to_bits(),
            "the two roundings agree here, so this test is no longer discriminating"
        );
    }
}
