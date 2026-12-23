//! [`templedb_db::CHECK_NAMES`] against the list CPython runs its own
//! checks from.
//!
//! Step 73's guard. The reference is `EntityCommands().CHECK_NAMES` —
//! asked, not restated — which upstream defines as
//! `[name for name, _fn in self._checks()]`, the same list that drives
//! `doctor entities`. So the reference for "which invariants exist" is
//! the thing that decides which invariants run, and there is no way for
//! upstream's roster and upstream's behaviour to disagree.
//!
//! # Why this target exists at all
//!
//! `summary`'s doctor pane prints `len(live)` and partitions the
//! recorded rows by membership in `live`. This port runs none of the 55
//! checks — see `doctor.rs` for the classification and the bill — so it
//! cannot derive a roster from a list of bound methods the way upstream
//! does, and `CHECK_NAMES` is a **hand-written restatement** of
//! upstream's list. That is this step's one divergence and it is of
//! mechanism rather than of answer.
//!
//! A hand-written list is exactly the thing this README has already
//! been burned by. Step 62's `status` oracle rendered *both* sides of
//! its byte-diff from one hand-written `KEYS` tuple and reported
//! identity over twelve databases while the port had no `conflicts`
//! list at all. The rule that came out of it is in the README as *A
//! hand-written key list blinds BOTH sides of a byte-diff*, and it says
//! what this file does: **ask the reference for its own list**, read the
//! port's out of the source, and put no count in the guard.
//!
//! So there is no numeral in this file. Both arms compare two values
//! read at run time, and neither says 55.
//!
//! # What a failure here means
//!
//! **Upstream moved.** That is the expected cause, not a regression in
//! this port: the roster gains and loses names as checks are written
//! and retired, and every such change is a change this port has to
//! copy. Measured 2026-12-15 over the seven installed `templedb`
//! closures: the newest carries 55 names and the next carries 51, and
//! they differ in six — five arrivals and one departure. So the list
//! moved twice in whatever interval separates two closures, which is
//! the argument for a guard rather than for a careful reading.
//!
//! The remedy is to copy the new list into `doctor.rs` and to say in
//! the README what the pane now prints. The assertion messages below
//! say so, because a developer who hits this will read them before
//! reading this paragraph.
//!
//! # Why it is `#[ignore]`d
//!
//! It needs the installed `templedb` on PATH, as the *package* an
//! interpreter imports rather than as a shipping binary — the same
//! requirement as `classify_parity`, `tree_parity` and `status_parity`,
//! and the same `#[ignore]` reason. `nix flake check` builds in a
//! sandbox with no `templedb`, so these cannot run there.
//!
//! It needs **no database**, which is the one way it is cheaper than
//! every other oracle in this crate. `EntityCommands()` constructs and
//! `CHECK_NAMES` evaluates without a connection — upstream's own
//! comment on the property says that is the point of it, "the roster
//! without constructing the bound methods or touching the database" —
//! so this target creates no scratch root, copies no file and reads
//! neither the live store nor a generated one. Checked rather than
//! assumed: the arms below run with `TEMPLEDB_PATH` pointed at a path
//! that does not exist, so a reference implementation that reached for
//! a database would fail loudly here instead of quietly opening the
//! authoritative one.
//!
//! # The interpreter is read out of the launcher
//!
//! `tree_parity.rs`'s correction, applied from the start here rather
//! than after a divergence: the installed `templedb` wrapper `exec`s a
//! 3.13.15 interpreter and the dev shell's `python3` is 3.14.7, so an
//! oracle on `PATH`'s interpreter diffs this port against a different
//! standard library than the reference binary runs. Nothing in
//! `CHECK_NAMES` depends on a standard-library behaviour that moved
//! between the two — it is a list of string literals — but the cost of
//! being right by accident is that the next thing added here is wrong
//! by accident, so the launcher is parsed.

use std::collections::BTreeSet;
use std::process::Command;

use templedb_db::{live_check_names, CHECK_NAMES};

/// The interpreter **and** the `PYTHONPATH` the `templedb` launcher
/// uses, both read out of the wrapper script.
///
/// `tree_parity.rs`'s function, duplicated for its stated reason:
/// integration targets do not share code without a `tests/common/`
/// module, and a module shared by two parity targets would be the first
/// thing in this tree that two oracles could break together.
fn reference_runtime() -> (String, String) {
    let which = Command::new("sh")
        .arg("-c")
        .arg("command -v templedb")
        .output()
        .expect("sh must be available");
    assert!(
        which.status.success(),
        "the Python `templedb` must be on PATH: it owns the `EntityCommands.CHECK_NAMES` \
         this test diffs against"
    );
    let launcher = String::from_utf8(which.stdout).unwrap().trim().to_string();
    let script = std::fs::read_to_string(&launcher)
        .unwrap_or_else(|e| panic!("cannot read the templedb launcher at {launcher}: {e}"));
    let mut pythonpath = None;
    let mut interpreter = None;
    for line in script.lines() {
        if let Some(rest) = line.strip_prefix("export PYTHONPATH=") {
            pythonpath = Some(rest.trim_matches('\'').trim_matches('"').to_string());
        }
        if let Some(rest) = line.strip_prefix("exec \"") {
            if let Some((path, _)) = rest.split_once('"') {
                interpreter = Some(path.to_string());
            }
        }
    }
    (
        interpreter.unwrap_or_else(|| {
            panic!(
                "no `exec \"<interpreter>\"` line in {launcher}; the wrapper's shape has changed"
            )
        }),
        pythonpath.unwrap_or_else(|| {
            panic!("no `export PYTHONPATH=` line in {launcher}; the wrapper's shape has changed")
        }),
    )
}

/// Run a one-liner against the reference package and return its stdout.
///
/// `TEMPLEDB_PATH` is pointed at a path that cannot exist, and
/// `TEMPLEDB_SESSION` / `TEMPLEDB_SESSION_ID` are *removed* rather than
/// overwritten. Both are `status_parity.rs`'s precaution for its
/// reason: a developer's exported session or database must not be able
/// to aim the reference at the live store, and here it is doubled as an
/// assertion — the roster is supposed to need no database, so a
/// reference that opened one would hit a path with no file.
fn ask_cpython(code: &str) -> String {
    let (interpreter, pythonpath) = reference_runtime();
    let out = Command::new(&interpreter)
        .arg("-c")
        .arg(code)
        .env("PYTHONPATH", pythonpath)
        .env(
            "TEMPLEDB_PATH",
            "/nonexistent/roster_parity/the-roster-reads-no-database.sqlite",
        )
        .env_remove("TEMPLEDB_SESSION")
        .env_remove("TEMPLEDB_SESSION_ID")
        .output()
        .unwrap_or_else(|e| panic!("cannot run the reference interpreter {interpreter}: {e}"));
    assert!(
        out.status.success(),
        "the reference interpreter failed. A non-zero exit with empty stdout is CPython \
         *crashing*, not disagreeing — see the README's *A crashed reference looks like a \
         refusal*.\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("the reference printed non-UTF-8")
}

/// Python's `live`, which is what the pane counts and partitions by.
///
/// `sorted(set(...))` on the reference side against
/// [`live_check_names`] on this one, compared as two newline-joined
/// texts rather than as two collections. A text diff is what `cargo
/// test`'s failure output can actually show: a `BTreeSet` of 55 strings
/// printed by `Debug` is one line and the reader has to find the
/// difference in it.
#[test]
#[ignore = "needs the installed templedb and cli.commands.entity as the reference oracle"]
fn the_roster_is_the_set_cpython_partitions_the_pane_by() {
    let expected = ask_cpython(
        "from cli.commands.entity import EntityCommands\n\
         print('\\n'.join(sorted(set(EntityCommands().CHECK_NAMES))))",
    );
    let ours = live_check_names()
        .into_iter()
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        expected.trim_end_matches('\n'),
        ours,
        "`doctor::CHECK_NAMES` is not the roster CPython runs its checks from.\n\
         \n\
         The expected cause is that **upstream moved**, not that this port regressed: a \
         check was written or retired and this port's restatement of the list has not \
         caught up. The remedy is to copy the names above into \
         `crates/templedb-db/src/doctor.rs` and to say in the README what \
         `summary`'s doctor pane now prints — the `N invariants tracked` count is \
         `len(live)`, so every change here moves it.\n\
         \n\
         `<` is CPython's list and `>` is this port's."
    );
}

/// Neither list repeats a name, measured on both sides rather than
/// asserted on one.
///
/// The arm above compares *sets*, so a duplicate on either side is
/// invisible to it — and a duplicate is not cosmetic here. The pane
/// prints `len(live)` and upstream computes `live` with `set()`, which
/// this port reproduces in [`live_check_names`]; a duplicate in
/// [`CHECK_NAMES`] would therefore be absorbed on both sides and change
/// nothing. The reason to check anyway is the direction that is *not*
/// symmetric: if upstream ever registers one name twice, its
/// `_checks()` list runs it twice while `len(live)` counts it once, and
/// a reader of this port would have no way to tell that from a typo in
/// the restatement.
///
/// Stated as raw-length against set-length on each side, so the guard
/// carries no numeral of its own — see this file's header.
#[test]
#[ignore = "needs the installed templedb and cli.commands.entity as the reference oracle"]
fn neither_roster_repeats_a_name() {
    let raw = ask_cpython(
        "from cli.commands.entity import EntityCommands\n\
         names = EntityCommands().CHECK_NAMES\n\
         print(len(names)); print(len(set(names)))",
    );
    let mut lines = raw.lines();
    let cpython_raw: usize = lines.next().unwrap().trim().parse().unwrap();
    let cpython_set: usize = lines.next().unwrap().trim().parse().unwrap();
    assert_eq!(
        cpython_raw, cpython_set,
        "upstream's `_checks()` registers a name twice. The pane's `N invariants tracked` \
         is `len(set(...))`, so it counts the name once while `doctor entities` runs it \
         twice; this port reproduces the count and cannot reproduce the double run. \
         Record it in the README before widening the roster."
    );
    let ours: BTreeSet<&str> = CHECK_NAMES.iter().copied().collect();
    assert_eq!(
        CHECK_NAMES.len(),
        ours.len(),
        "`doctor::CHECK_NAMES` repeats a name. The set above absorbs it, so the pane's \
         count stays right and the duplicate is otherwise silent — which is why this is \
         checked rather than left to the arm that compares sets."
    );
    assert_eq!(
        cpython_raw,
        CHECK_NAMES.len(),
        "the two rosters are different lengths. The arm that compares names will say \
         which ones; this one exists so the count is in the comparison even if that arm \
         is ever narrowed."
    );
}
