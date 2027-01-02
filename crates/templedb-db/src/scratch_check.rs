//! Does the scratch registry work, and does every root go through it?
//!
//! Two different questions, and neither subsumes the other. The first
//! four tests drive [`crate::scratch`] directly. The last two read this
//! repository's own source, because the runtime guard is only ever as
//! wide as its call sites: a ninth helper written outside it would leave
//! the guard green and the race live, which is the shape of this
//! project's own *a green gate may not have run the check*.
//!
//! Separate from `scratch.rs` so that `tests/tree_parity.rs`, which
//! brings that file in with `#[path]`, gets the guard without a second
//! copy of these tests — a duplicate source walk in a second binary
//! would assert the same thing twice and count as two tests in the
//! README's breakdown.

use crate::scratch::{claim, claim_absent, reserve};
use std::path::{Path, PathBuf};

// --- the registry ----------------------------------------------------

/// A root nothing else claims, under this binary's temp space.
///
/// Built by hand rather than through `claim`, because these are the
/// tests *of* `claim` and three of them need a path that has never been
/// registered. This function is why this file is in [`EXEMPT`].
fn probe(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tdb-scratch-probe-{}-{name}", std::process::id()))
}

/// A first claim wipes what was there and creates the root.
#[test]
fn a_first_claim_wipes_and_creates() {
    let root = probe("first");
    std::fs::create_dir_all(root.join("stale")).unwrap();
    std::fs::write(root.join("stale/leftover"), b"from a previous run").unwrap();
    let got = claim(root.clone());
    assert_eq!(got, root);
    assert!(root.is_dir(), "the root exists");
    assert!(!root.join("stale").exists(), "the leftover is gone");
    let _ = std::fs::remove_dir_all(&root);
}

/// The second claim of one root is step 57's bug, and it panics.
///
/// The message is asserted and not just the panic. The whole value of
/// the guard over the race it replaces is that the failure *names the
/// path*, and a `#[should_panic]` with no `expected` would pass on any
/// panic at all — including the `create_dir_all` one, which is the
/// failure mode a wrong implementation would reach instead.
#[test]
#[should_panic(expected = "two test arms claimed the scratch root")]
fn a_second_claim_of_one_root_panics() {
    let root = probe("twice");
    claim(root.clone());
    claim(root);
}

/// `claim_absent` removes the root and does not create it.
///
/// And it still claims: the test above would pass against an
/// implementation that registered nothing, so the second half here is
/// what ties the absent form to the same registry.
#[test]
#[should_panic(expected = "two test arms claimed the scratch root")]
fn claim_absent_removes_without_creating_and_still_claims() {
    let root = probe("absent");
    std::fs::create_dir_all(&root).unwrap();
    let got = claim_absent(root.clone());
    assert_eq!(got, root);
    assert!(!root.exists(), "the root is absent");
    reserve(root);
}

/// Two roots differing only in their prefix are not a collision.
///
/// The case a name-keyed registry would have failed on, and the reason
/// `scratch.rs` keys on the path. The first draft of this comment named
/// `scan.rs` and `edittree.rs` as the pair sharing names: both do have a
/// `scratch` helper called with the name of the test, and they share
/// **none** of their 30 names. Recounted over all 121 (module, name)
/// pairs, six names really are shared, and by three other pairs of
/// modules — `debris`, `ordered` and `stale` between `edittree.rs` and
/// `workingstate.rs`, `empty` and `missing` between `content.rs` and
/// `tree.rs`, and `undecodable` between `content.rs` and
/// `materialize.rs`. Right in kind, wrong in instance, which is why the
/// number is here rather than the appeal to a reading.
#[test]
fn two_prefixes_over_one_name_are_independent() {
    let a = claim(
        std::env::temp_dir().join(format!("tdb-scratch-probeA-{}-shared", std::process::id())),
    );
    let b = claim(
        std::env::temp_dir().join(format!("tdb-scratch-probeB-{}-shared", std::process::id())),
    );
    assert_ne!(a, b);
    assert!(a.is_dir() && b.is_dir(), "both roots exist");
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

// --- the source walk -------------------------------------------------

/// The `crates/` directory, from this crate's manifest.
///
/// `gate_counts.rs`'s mechanism, and it works inside `nix flake check`
/// for its reason: the flake's source filter drops only `target/`, so
/// both crates are in the sandbox.
const CRATES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");

/// The call every scratch root is built from.
///
/// Split by `concat!` so that this file does not match its own marker.
/// A self-counting check that counts itself is off by however many times
/// it mentions the thing it counts, and the arithmetic in [`EXEMPT`]
/// would then be a fact about this file's prose.
const MARKER: &str = concat!("temp_", "dir()");

/// The three entry points, as a call site spells them.
///
/// Each is matched as a substring, so a `crate::`-qualified call counts
/// too. The open parenthesis is part of the marker, which is what makes
/// the three disjoint: without it, `claim` would be a prefix of
/// `claim_absent` and every absent root would count twice.
///
/// Spelled by `concat!` for [`MARKER`]'s reason, and so is every
/// mention of them in this file's prose — a comment here naming one of
/// these strings in full would count as a call site, which is the
/// mistake this file made on its first run.
const CLAIMS: &[&str] = &[
    concat!("scratch::", "claim("),
    concat!("scratch::", "claim_absent("),
    concat!("scratch::", "reserve("),
];

/// Files holding a scratch root the registry does not see, with the
/// count and the reason.
///
/// An exemption is a number as well as a path, so a second unclaimed
/// root in an already-exempt file is a change to this table rather than
/// something it silently inherits.
const EXEMPT: &[(&str, usize, &str)] = &[
    (
        "templedb-db/src/scratch_check.rs",
        3,
        "the tests of `claim` itself — `probe`, and the two literals in \
         `two_prefixes_over_one_name_are_independent` — which have to be \
         able to build a path the registry has never seen",
    ),
    (
        "templedb-cli/src/where_view.rs",
        1,
        "`hash_file`'s fixture, in the other crate. `scratch` is \
         `pub(crate)` test support in `templedb-db`; exporting it would \
         put a test helper on the library's public surface for one root \
         with one claimant, which has nothing to collide with. The \
         `#[path]` trick `tree_parity.rs` uses does not reach across a \
         crate boundary in any form worth having",
    ),
    (
        "templedb-cli/tests/staged_parity.rs",
        1,
        "step 60's `vcs diff --staged` oracle, also in the other crate \
         and for the same `pub(crate)` reason as `where_view.rs` above. \
         Unlike that one it has something to collide with — seventeen \
         cases times two test arms — and the collision is not \
         hypothetical: it happened on the target's first run and failed \
         as `table projects already exists`, one of step 57's two \
         faces. So the premise the registry would have enforced is \
         enforced there instead: the root is keyed on the arm as well \
         as the case, and `the_case_names_are_distinct` asserts the \
         seventeen names are seventeen. That is weaker than the \
         registry in exactly one way, which is the way this whole \
         exemption list is weak — it checks the names rather than the \
         paths that get built from them",
    ),
    (
        "templedb-cli/tests/message_parity.rs",
        1,
        "step 61's `-m`/`-F` oracle, in the other crate for the same \
         `pub(crate)` reason as the two above, and keyed on the arm as \
         well as the case for the same reason as `staged_parity.rs` — \
         five test arms share one fourteen-row case table. Its root \
         holds no database and never did: the message is resolved \
         before anything opens, so what the directory carries is a \
         `TEMPLEDB_PATH` that exists only to stop `templedb`'s startup \
         from opening the live one, plus the two `-F` fixtures. \
         `the_case_names_are_distinct` there also rejects a case named \
         `fixtures`, which is the one name that would collide with a \
         root the arm does not key",
    ),
    (
        "templedb-cli/tests/gate_parity.rs",
        1,
        "step 66's conflict-gate oracle, in the other crate for the same \
         `pub(crate)` reason as the three above. Unlike them it does not \
         key the root on the arm, and that is a decision rather than an \
         omission: its two comparing tests are `#[ignore]`d and the \
         recipe passes `--test-threads=1`, because both of them build \
         the same five fixtures under one project slug in one Postgres \
         and would tear down each other's rows long before they raced \
         over a directory. So the serialisation the Postgres half \
         already needs subsumes the one the tree half would. \
         `the_arm_names_are_distinct` asserts the five names are five",
    ),
    (
        "templedb-cli/tests/doctor_parity.rs",
        1,
        "step 74's doctor-pane oracle, in the other crate for the same \
         `pub(crate)` reason as the four above, and keyed on the arm as \
         well as the case for `staged_parity.rs`'s reason rather than \
         `gate_parity.rs`'s: its two comparing tests run in parallel and \
         both build the `three-live-two-retired-rest-never-run` and \
         `only-retired-rows` cases, so there is nothing serialising them \
         the way a shared Postgres project slug serialises that one. \
         `the_case_names_are_distinct` asserts the ten names are ten",
    ),
    (
        "templedb-cli/tests/search_parity.rs",
        1,
        "the `search -p` oracle, in the other crate for the same \
         `pub(crate)` reason as the five above. It has one test and one \
         root, so nothing in the target can collide with it",
    ),
    (
        "templedb-cli/tests/reads_parity.rs",
        4,
        "the simple reads' oracle, for `search_parity.rs`'s reason. Four \
         tests with a root each, of different names. Under one there is a \
         directory for each thread, under the others a database for each run",
    ),
    (
        "templedb-cli/tests/front_door.rs",
        1,
        "the front door's tests, in the other crate for the same \
         `pub(crate)` reason. One root for the process, built once, with \
         a directory per test under it that a second use panics on",
    ),
    (
        "templedb-cli/tests/set_parity.rs",
        1,
        "the `file set --if-match` oracle, for `search_parity.rs`'s \
         reason: one test and one root, with a numbered directory under \
         it for each run",
    ),
];

/// Every scratch root in the tree comes through the registry.
///
/// Per-file counts rather than a parse, and the reason is `rustfmt`: it
/// is free to put the claim and the root it wraps on different lines, so
/// a line-local rule would be a rule about formatting. Counting is
/// counting, in `gate_counts.rs`'s sense — this asserts that a root
/// flows through the registry, not that its name is a good name.
#[test]
fn every_scratch_root_in_the_tree_is_claimed() {
    let mut files = Vec::new();
    walk(Path::new(CRATES), &mut files);
    files.sort();

    let mut total = 0usize;
    let mut claimed = 0usize;
    let mut wrong = Vec::new();
    for path in &files {
        let text = read(path);
        let roots = text.matches(MARKER).count();
        if roots == 0 {
            continue;
        }
        let claims = claims_in(&text);
        total += roots;
        claimed += claims;
        let rel = relative(path);
        let exempt = exempt_count(&rel);
        if claims + exempt != roots {
            wrong.push(format!(
                "{rel}: {roots} scratch roots, {claims} claimed, {exempt} exempt"
            ));
        }
    }

    // A walk that found nothing would pass the assertion below it, which
    // is this repository's own *a green gate may not have run the
    // check*. 24 roots across 13 files on 2026-12-05 — 18 claimed and 6
    // exempt; it was 23 across 12 with 6 exempt on 2026-12-04 and 21
    // across 10 with 4 exempt on 2026-12-02, and steps 60 and 61 added
    // the eleventh and twelfth files on the same day. Step 62's
    // `tests/status_parity.rs` is the thirteenth, and the first new
    // oracle target since this registry landed that needed **no**
    // [`EXEMPT`] entry: it sits in `templedb-db`'s own `tests/`
    // directory, so the `#[path]` trick reaches `scratch.rs` where it
    // cannot reach across to `templedb-cli`.
    // **28 across 17 on 2026-12-16 — 20 claimed and 8 exempt**, step
    // 74's `tests/doctor_parity.rs` being the seventeenth file and the
    // eighth exemption. Measured rather than incremented from the
    // reading above it, because four steps landed between the two
    // dates and only one of them amended this comment; the arithmetic
    // 24 + 1 would have produced 25 and been wrong by three.
    // The floor is well under 24 on purpose:
    // it is here to catch
    // a walk that has stopped walking, not to be a count of the tree,
    // which is what the per-file arithmetic below already is.
    assert!(
        total >= 15,
        "the source walk found {total} scratch roots in {} files, which is too few to \
         be this tree — suspect the walk, not the tree",
        files.len()
    );
    assert!(
        wrong.is_empty(),
        "these files build a scratch root the registry never sees:\n  {}\n\
         Route it through `scratch::claim`, or add it to `EXEMPT` with a reason. An \
         unclaimed root is step 57's race: two arms sharing a directory each of them \
         wipes, failing as a `disk I/O error` that names neither of them.",
        wrong.join("\n  ")
    );
    assert!(
        claimed > 0,
        "the walk matched {total} roots and not one claim, so the markers no longer \
         describe how a call site is spelled"
    );
}

/// Every exemption names a file that exists and really holds that many
/// unclaimed roots.
///
/// Without this a stale entry is invisible: routing an exempt file's
/// root through `claim`, or deleting the file, leaves an exemption that
/// covers nothing and quietly forgives the next root to appear there.
#[test]
fn no_exemption_is_stale() {
    for (rel, count, _) in EXEMPT {
        let path = Path::new(CRATES).join(rel);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("EXEMPT names {rel}, which does not read: {e}"));
        let unclaimed = text
            .matches(MARKER)
            .count()
            .saturating_sub(claims_in(&text));
        assert_eq!(
            unclaimed, *count,
            "EXEMPT says {rel} holds {count} unclaimed scratch roots; it holds \
             {unclaimed}. Correct the number or drop the entry."
        );
    }
}

fn claims_in(text: &str) -> usize {
    CLAIMS.iter().map(|m| text.matches(m).count()).sum()
}

fn exempt_count(rel: &str) -> usize {
    EXEMPT
        .iter()
        .find(|(p, _, _)| p == &rel)
        .map(|(_, n, _)| *n)
        .unwrap_or(0)
}

/// Every `.rs` file under a directory.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

/// `crates/`-relative, with forward slashes, as [`EXEMPT`] spells it.
fn relative(path: &Path) -> String {
    path.strip_prefix(Path::new(CRATES))
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}
