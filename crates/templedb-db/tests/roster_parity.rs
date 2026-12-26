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
//! recorded rows by membership in `live`. This port runs none of the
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
//! So no assertion in this file holds a numeral. All three arms
//! compare two values read at run time, and none states the roster's
//! length or any bucket's size.
//!
//! The qualifier is load-bearing and was added on 2026-12-23 with the
//! third arm: that arm's doc comment makes claims about *proportions* —
//! which of upstream's reason codes are large, and where the two
//! classifications part company — and a proportion is a measurement.
//! Those carry a date, the way the one below already does, and the
//! per-bucket counts live in the README table that
//! `gate_counts::the_readme_states_the_substrate_counts_the_table_holds`
//! derives from `CHECK_SUBSTRATES`. A count that a guard recomputes
//! belongs where the guard can read it; a count in a doc comment here
//! would be the thing this paragraph forbids.
//!
//! **That sentence ended "and neither says 55" until 2026-12-23**, and
//! the roster was 56 by then — a stale copy of the count inside the
//! sentence asserting there is no copy of the count. The arms were
//! never wrong; only the prose was, which is the whole distinction
//! this file is built on. Three sentences in this module doc carried
//! it; the one measurement below carries a date and is left alone.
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

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use templedb_db::{live_check_names, Substrate, CHECK_NAMES, CHECK_SUBSTRATES};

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
/// test`'s failure output can actually show: a `BTreeSet` of the whole
/// roster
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

/// Upstream classifies its own checks, and this arm is the comparison
/// nobody had run.
///
/// # Two partitions of one roster, answering different questions
///
/// `services/verification_service.py` carries `UNSUPPORTED`, a
/// `{check_name: (reason, detail)}` map over every check whose verdict
/// the incremental verifier cannot reuse, plus a `FOOTPRINTS` registry
/// of the ones it can. Together those are total over the roster — asked
/// and confirmed below, because it is upstream's invariant and not
/// this port's. `doctor::CHECK_SUBSTRATES` is a second classification
/// of that same roster, and until 2026-12-23 the two had never been
/// diffed against each other. Step 83 found the pair while bucketing an
/// arrival and recorded it rather than acting on it; this is the acting.
///
/// **They are not the same partition and this arm does not pretend they
/// are.** Upstream asks *can a verdict be carried forward*, so its axis
/// is the stability of the check's inputs. This port asks *can this
/// port evaluate the check at all*, so its axis is the substrate those
/// inputs live on. The two axes agree about machines and disagree about
/// clocks, and asserting equality would be asserting something false.
///
/// # What is asserted, and why these three
///
/// Each is a direction in which a disagreement would mean *this port*
/// is wrong, rather than merely differently organised:
///
/// 1. **`E` is exactly `reads-code`, both ways.** The only bucket where
///    the two classifications are answering the same question with the
///    same words: a check that walks the live `argparse` tree is
///    unreusable for upstream and unportable in principle here, for one
///    reason. An asymmetry means a new check reads the interpreter and
///    one of the two noticed.
/// 2. **`D` is contained in `reads-host`.** If this port says a check
///    reads a filesystem, upstream — which declares its own host reads
///    beside the code that runs — must agree. The converse is false and
///    deliberately not asserted: upstream has `reads-host` names that
///    are correctly not `D`, and two of them are the finding below.
/// 3. **No `A` is `reads-host` or `reads-code`.** The safety direction,
///    and the only one of the three that could ever hide a shipped
///    defect. `A` means "this port could run it today over the mirrored
///    subset"; if upstream says the same check reads the machine, then
///    either the bucket is wrong or a host read is hiding one call deep
///    where a reading of the body would not find it.
///
/// # The disagreement that is recorded rather than asserted
///
/// Two checks are `reads-host` upstream and `B` here —
/// `every_generation_with_commit_has_relation` and
/// `machines_with_generations_are_registered`. Both bodies are pure SQL
/// over `nix_generations` and mirrored tables; neither opens a path.
/// Upstream's reason is `nix_generations is refreshed by probing
/// nix-store`, which is a fact about where the *table's rows* come from
/// rather than about what the check does, and it is the right answer to
/// upstream's question: a digest of that table is not a stable input.
/// It is the wrong answer to this port's, which is why they differ.
/// Neither is a defect, so neither is asserted — but assertion 3 is
/// what keeps this from being a licence, because it would fire if such
/// a check were ever called `A`.
///
/// The other two `reads-host`-but-not-`D` names are
/// `wal_within_size_budget` and `crsqlite_extension_loads`, which are
/// `C`: both do read the host, and the precedence rule puts the engine
/// first because a mirrored Postgres has no `-wal` file and no
/// `pragma_function_list` to read even with a tree fixture in place.
///
/// # Where this port is ahead
///
/// Half of upstream's `reads-clock` is `A` here — measured 2026-12-24,
/// and the per-bucket figures are in the README rather than here, for
/// this file's stated reason. That is not a disagreement about a fact:
/// a clock read makes a verdict unreusable for upstream, and it blocks
/// nothing here because step 13 bought the clock seam — one injectable
/// instant, pinned against CPython driving SQLite.
///
/// **This paragraph called `reads-clock` upstream's second-largest
/// unsupported bucket and the clock the largest structural difference
/// between the two classifications, and both were wrong.** It is the
/// fourth-largest of five, and the largest this-port-is-ahead cell is
/// `derived-wide`→`A`, better than twice `reads-clock`'s. The
/// difference that correction makes is not cosmetic: `derived-wide` is
/// upstream saying a verdict rests on a cross-product too wide for a
/// footprint digest, and a mirror answers a wide join as cheaply as a
/// narrow one — so the biggest structural gap is a consequence of this
/// port copying tables where upstream digests columns, rather than a
/// seam this port happened to have bought. Worth knowing before anyone
/// reads the two bucket counts as rival estimates of the same bill.
#[test]
#[ignore = "needs the installed templedb and services.verification_service as the reference oracle"]
fn the_substrate_table_does_not_contradict_upstreams_own_classification() {
    // `repr` of neither map: printed as `name<TAB>reason` lines so a
    // failure shows which name moved, for the arm above's reason.
    let raw = ask_cpython(
        "from cli.commands.entity import EntityCommands\n\
         from services import verification_service as vs\n\
         names = sorted(set(EntityCommands().CHECK_NAMES))\n\
         fp = set(getattr(vs, 'FOOTPRINTS', {}))\n\
         for n in names:\n\
         \x20   if n in vs.UNSUPPORTED: print(n + '\\t' + vs.UNSUPPORTED[n][0])\n\
         \x20   elif n in fp: print(n + '\\t' + 'declared-footprint')\n\
         \x20   else: print(n + '\\t' + 'UNCLASSIFIED')",
    );
    let upstream: BTreeMap<&str, &str> = raw
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (name, reason) = l
                .split_once('\t')
                .unwrap_or_else(|| panic!("the reference printed a line with no tab: {l:?}"));
            (name, reason)
        })
        .collect();

    // Upstream's own invariant, asked rather than assumed: a check it
    // neither declares a footprint for nor registers as unsupported is
    // a check its planner would have no decision for. This port is not
    // the right place to fix that, but it is a cheap place to notice.
    let unclassified: Vec<&&str> = upstream
        .iter()
        .filter(|(_, r)| **r == "UNCLASSIFIED")
        .map(|(n, _)| n)
        .collect();
    assert!(
        unclassified.is_empty(),
        "upstream's own classification is not total over its own roster: {unclassified:?} \
         are in `EntityCommands().CHECK_NAMES` but in neither `UNSUPPORTED` nor \
         `FOOTPRINTS`. That is an upstream gap, not a divergence in this port — report \
         it rather than bucketing around it."
    );

    let ours: BTreeMap<&str, Substrate> = CHECK_SUBSTRATES.iter().copied().collect();
    assert_eq!(
        ours.len(),
        CHECK_NAMES.len(),
        "`CHECK_SUBSTRATES` collapsed under a duplicate name; the hermetic arm in \
         `doctor.rs` says which"
    );

    let bucket = |want: Substrate| -> BTreeSet<&str> {
        ours.iter()
            .filter(|(_, s)| **s == want)
            .map(|(n, _)| *n)
            .collect()
    };
    let reason = |want: &str| -> BTreeSet<&str> {
        upstream
            .iter()
            .filter(|(_, r)| **r == want)
            .map(|(n, _)| *n)
            .collect()
    };

    // 1. E is exactly reads-code.
    assert_eq!(
        bucket(Substrate::PythonParser),
        reason("reads-code"),
        "bucket `E` and upstream's `reads-code` have stopped being the same set. These \
         are the checks whose subject is the Python CLI's own parser tree, and the two \
         classifications reach that conclusion independently — an asymmetry means a \
         check started or stopped reading the interpreter and only one side noticed.\n\
         \n\
         `<` is this port's `E` and `>` is upstream's `reads-code`."
    );

    // 2. D is contained in reads-host.
    let host = reason("reads-host");
    let d_not_host: Vec<&str> = bucket(Substrate::Filesystem)
        .difference(&host)
        .copied()
        .collect();
    assert!(
        d_not_host.is_empty(),
        "this port buckets {d_not_host:?} as `D` — reads a filesystem — and upstream \
         does not call them `reads-host`. Upstream declares its host reads beside the \
         code that performs them, so it is the better-placed of the two: re-read the \
         body before trusting the bucket. Containment is asserted in this direction \
         only; upstream has `reads-host` names that are correctly not `D`."
    );

    // 3. No A is reads-host or reads-code.
    // `get` and not `[]`: if the two rosters have diverged, the arm
    // above names the missing names and this one must not pre-empt it
    // with a bare index panic. A name upstream does not have cannot
    // contradict upstream, so it is skipped here rather than reported.
    let a_on_host: Vec<&str> = bucket(Substrate::Mirrored)
        .into_iter()
        .filter(|n| matches!(upstream.get(n), Some(&("reads-host" | "reads-code"))))
        .collect();
    assert!(
        a_on_host.is_empty(),
        "{a_on_host:?} are bucket `A` — reachable from the mirrored subset, i.e. this \
         port could run them today — and upstream says they read the machine. This is \
         the one assertion here that can hide a shipped defect, because `A` is the \
         bucket that would be ported first.\n\
         \n\
         The likely cause is a host read one call deep: some checks import a service or \
         a repository inside the body, and a reading of the body alone cannot see what \
         those do. Open the call before re-bucketing.\n\
         \n\
         `every_generation_with_commit_has_relation` is *not* this: it is `reads-host` \
         upstream and `B` here, and its body really is pure SQL — see this arm's doc."
    );
}
