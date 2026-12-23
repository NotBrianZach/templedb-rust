//! One scratch root, one claimant, per process.
//!
//! Every test in this crate that needs a real directory builds one under
//! `std::env::temp_dir`, and **wipes it on the way in**, because a
//! leftover from a previous run is indistinguishable from a file the
//! code under test wrote. `tempfile` is not a dependency — the
//! workspace manifest's rule is that this port has added exactly one
//! dependency and argued for it — so the roots are hand-named, and the
//! name is the only thing keeping two arms apart. `cargo test` runs the
//! arms as threads of one process, so `process::id()` is shared by all
//! of them and contributes nothing to that separation.
//!
//! Step 57 is why this module exists. Two of its oracle arms walked the
//! same fifteen cases and keyed the root on the *case* rather than on
//! the arm, so they shared all fifteen roots and each `remove_dir_all`'d
//! the other's SQLite file while CPython was executing a script into it.
//! The contract — no two arms name the same root — was held by review,
//! and review is what missed it. Worse, neither face the race showed
//! points at the test at fault: `table projects already exists` when the
//! other arm had laid the schema down first, and `disk I/O error` when
//! the file went out from under an open connection, on a machine with
//! 656 GB free and 7% of its inodes used.
//!
//! So the contract is asserted here instead. The three entry points
//! below record every root they hand out and panic on the second claim
//! of the same path, which turns a scheduling-dependent corruption into
//! a deterministic failure naming the path and the rule.
//!
//! The check is the **path** and not the *name*, deliberately: the
//! helpers here each use their own prefix, so two of them may be handed
//! the same `name` without ever sharing a directory, and a registry
//! keyed on names would reject that correct code. Measured 2026-12-02
//! over the 121 (module, name) pairs the helpers are called with: six
//! names are used by two modules each — `debris`, `ordered` and `stale`
//! by `edittree.rs` and `workingstate.rs`, `empty` and `missing` by
//! `content.rs` and `tree.rs`, `undecodable` by `content.rs` and
//! `materialize.rs`. A name-keyed registry would have rejected all six.
//!
//! This file is shared by two compile units rather than copied into
//! them: the lib declares it `#[cfg(test)] mod scratch`, and
//! `tests/tree_parity.rs` — a separate crate, which cannot see a
//! `pub(crate)` module — brings in the same source with `#[path]`. They
//! are separate *processes* and so get separate registries, which is the
//! correct scope; what the sharing buys is one implementation of the
//! invariant rather than two that have to agree. The checks live in
//! `scratch_check.rs`, declared only by the lib, so the integration
//! binary gets the guard without a second copy of the tests.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Mutex;

/// Every root claimed in this process.
///
/// `Mutex<BTreeSet>` rather than a lazy static because both constructors
/// are `const` on this toolchain, so the registry costs no dependency.
static CLAIMED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Claim `root` and touch the filesystem not at all.
///
/// Panics if anything in this process has claimed it already.
///
/// The bare form, for the three `materialize` arms that must repair
/// permissions before a wipe can succeed: those tests leave read-only
/// *directories* behind, and on Linux removal needs write permission on
/// the directory rather than on the file, so [`claim`] would fail on
/// their own leftovers. They call `mat_unlock` between the claim and the
/// wipe. Registering first is the property that matters — the claim is
/// what the next arm collides with, not the removal.
///
/// The lock is released *before* the panic, which is not tidiness: a
/// panic unwinding out of a held `MutexGuard` poisons the mutex, and the
/// `#[should_panic]` test of this very guard would then take every later
/// claim in the same binary down with it — a guard whose own test breaks
/// the suite it guards.
pub(crate) fn reserve(root: PathBuf) -> PathBuf {
    let fresh = {
        let mut claimed = CLAIMED.lock().expect("the scratch registry");
        claimed.insert(root.clone())
    };
    assert!(
        fresh,
        "two test arms claimed the scratch root {}. A scratch root is \
         wiped by whoever claims it, so the second claim deletes the \
         first arm's files mid-run — the race `scratch.rs` describes, \
         which is step 57's. Give each arm a root of its own, and name \
         it for the arm rather than numbering it.",
        root.display()
    );
    root
}

/// Claim `root`, wipe it, and create it.
///
/// The common form, and the one a new helper should reach for.
pub(crate) fn claim(root: PathBuf) -> PathBuf {
    let root = claim_absent(root);
    std::fs::create_dir_all(&root)
        .unwrap_or_else(|e| panic!("creating the scratch root {}: {e}", root.display()));
    root
}

/// Claim `root` and wipe it, leaving it **absent**.
///
/// Three arms need a path that does not exist — `materialize`'s two
/// missing-directory cases and `edittree`'s — and for them creating it
/// is the one thing that must not happen. They still wipe, so they still
/// need the claim: a path one arm asserts the absence of is a path no
/// other arm may be writing into.
pub(crate) fn claim_absent(root: PathBuf) -> PathBuf {
    let root = reserve(root);
    let _ = std::fs::remove_dir_all(&root);
    root
}
