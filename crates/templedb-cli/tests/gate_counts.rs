//! Do the numbers README.md prints still describe this tree?
//!
//! # The gap this closes
//!
//! *Known gaps* has carried **nothing in the gate counts tests** since
//! 2026-11-17, and it is the second instance of the shape the entry
//! above it names first: a check that exists and is not wired in checks
//! nothing. The evidence is four wrong numbers in a row. The *Status*
//! paragraph said 393 and the figure was 409; step 29's entry said 411
//! and the figure was 409; step 30 said 429, which was right when it
//! was written and was 438 a day later, because step 31 added nine unit
//! tests in `intent.rs` and corrected the *total* without revisiting
//! the breakdown it was a breakdown of. None of the four was off by
//! much. That is the point rather than a mitigation: a number nothing
//! checks decays at whatever rate the tree changes, and the reader has
//! no way to tell a current one from a stale one.
//!
//! So this counts, inside `cargo test`, with no database and no
//! interpreter, and compares what it counted against what the README
//! says. It counts itself too, which is the only way the number for
//! this file can be right.
//!
//! # Why it reads the prose, and not a declaration
//!
//! The same argument `sweep_coverage.rs` makes about the sweep's
//! arrays: parse the authoritative artifact rather than keep a second
//! copy of it, because a test carrying its own expected values passes
//! while the artifact says something else. Here the artifact is the
//! prose. A machine-readable block of counts in an HTML comment would
//! be easier to parse and would check the wrong thing — nobody reads
//! the comment, and the sentence a reader believes would go on
//! decaying beside it.
//!
//! The cost is that the anchors below are fragments of English, so
//! rewording a sentence breaks a test. That failure is deliberate and
//! the message says what to do: a claim that moves has to be re-aimed,
//! and the alternative is a claim that quietly stops being checked.
//! One convention follows from it, and it is why this paragraph does
//! not say "five": **a gate-checked number is written as a numeral**,
//! because the parser looks for digits.
//!
//! # Why only the prose above *Porting order*
//!
//! Everything below that heading is a step entry, and a step entry is a
//! measurement taken on a date. Step 22's "351 unit tests" is not a
//! claim about this tree and must not be rewritten to agree with it —
//! this README's method is to leave a superseded number in place with
//! the correction beside it, and a gate that forced those numbers
//! forward would destroy the record it is supposed to protect. So the
//! region this reads stops at the heading, and the claims it checks are
//! the present-tense ones.
//!
//! # The counting rule, and the one it replaces
//!
//! A test is a line whose trimmed text is exactly `#[test]`. That
//! reproduces `cargo test --workspace -- --list | grep -c ': test'`
//! exactly — 502 on 2026-11-17, before this file existed, and per
//! target as well as in total: 381 library tests in `templedb-db`, 51
//! in `templedb-cli`, and 6 + 59 + 3 + 2 across the four integration
//! targets.
//!
//! The method step 31 used by hand does not reproduce it. A plain
//! `grep -c '#\[test\]'` counts 503, and the extra one is three
//! paragraphs of `sweep_coverage.rs`'s own module doc saying "the sweep
//! should become a `#[test]`, and it cannot". Step 31 reported that
//! count as agreeing with its delta; it was one high, for the reason
//! that a file about testing talks about tests. Hence the attribute has
//! to be alone on its line, and hence the sample in
//! [`the_counting_rule_is_the_attribute_alone_on_its_line`] has a
//! mention in it.
//!
//! # The second artifact this reads, since 2026-11-27
//!
//! The justfile, for one question the README cannot answer about itself:
//! does the gate actually run the tests this file counts?
//!
//! It did not, for the length of one draft. Step 51 added
//! `schema_subset.rs` — six tests, one of them the subset assertion the
//! whole step existed for — and wired it into nothing. `cargo test`
//! skips an `#[ignore]`d test by definition, `nix flake check` has no
//! live database to point it at, and no recipe named the target. Every
//! check in the repository was green, this file counted the six tests
//! correctly, the README described them accurately, and the assertion
//! ran zero times.
//!
//! So [`every_ignored_test_target_is_run_by_a_gate_recipe`] parses the
//! justfile and fails if a target holding an `#[ignore]`d test is not
//! reachable from `check-all` by a recipe that passes `--ignored`.
//! Counting a test and running it are different claims, and this file
//! now makes both. The same argument as the section above: parse the
//! authoritative artifact, which for "what does the gate run" is the
//! justfile and not a list kept here.
//!
//! # What this still does not check
//!
//! The weaker claim, stated here rather than left to be inferred from a
//! passing test:
//!
//! - **The sweep's invocation count.** Three of its rows are discovered
//!   at run time by a search of the live database, so "101
//!   invocations" is not a function of this tree and cannot be
//!   asserted from it. The sweep prints the number it actually ran.
//! - **Every count describing a database.** Mirrored tables, mirrored
//!   columns, digested rows, "32 of the 1,346 live `created_at`
//!   values" — these describe a 483 MB SQLite file, and a hermetic
//!   test has no access to it and no business asserting about it.
//! - **What a test covers.** `#[test]` counting is counting, exactly as
//!   `sweep_coverage.rs` checks that a row exists and not that it is a
//!   good row.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The repository root, from this crate's manifest.
///
/// The same mechanism `sweep_coverage.rs` uses to find the sweep
/// script, and it works inside `nix flake check` for the same reason:
/// the flake's source filter drops only `target/`, so README.md and
/// both crates are in the sandbox.
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Which end of the anchor the number sits on.
#[derive(Clone, Copy)]
enum Side {
    /// `438 tests run by ...` — the digits end where the anchor begins.
    Before,
    /// `unit tests (438)` — the digits begin where the anchor ends.
    After,
}

/// What a claimed number is a count of.
#[derive(Clone, Copy)]
enum Of {
    /// Every test `cargo test` runs by default: all targets, less the
    /// `#[ignore]`d ones.
    DefaultRun,
    /// Every `#[test]` in these targets, `#[ignore]`d or not.
    AllIn(&'static [&'static str]),
    /// Only the `#[ignore]`d ones in these targets.
    IgnoredIn(&'static [&'static str]),
    /// The ones these targets run by default: tests less `#[ignore]`d.
    ///
    /// Added by step 51 for `schema_subset`, which is the first target
    /// in [`BREAKDOWN`] holding both kinds. The breakdown's numbers have
    /// to sum to [`Of::DefaultRun`], so a breakdown entry for a target
    /// with an `#[ignore]`d test cannot be `AllIn` — it would claim a
    /// number one larger than the figure it is a part of, and
    /// `the_readme_breakdown_sums_to_its_own_total` would fail with the
    /// README as the suspect rather than the variant.
    RunIn(&'static [&'static str]),
}

/// One number in the README, and what the tree says it should be.
struct Claim {
    /// The English immediately beside the number, after whitespace
    /// normalisation. Must occur exactly once in the region.
    anchor: &'static str,
    side: Side,
    of: Of,
}

/// A test target, named as this file names it: a crate's `src/` tree
/// collapses to the crate name, and an integration test is its file
/// stem.
const DB: &str = "templedb-db";
const CLI: &str = "templedb-cli";

/// The total: every test `cargo test` runs without `--ignored`.
const TOTAL: &str = " tests run by `cargo test`";

/// The one claim here that is not a test count: how many invariants
/// `doctor entities` defines.
///
/// Deliberately phrased so the numeral has nothing else beside it.
/// Step 73's sentence put the figure next to the word "checks", which
/// this README uses for about forty other things, and an anchor that
/// short would have matched the wrong sentence rather than failed.
/// See [`the_readme_states_the_roster_length_the_constant_holds`].
const ROSTER: &str = " checks the roster names";

/// The README's anchor for each A–E bucket, paired with the bucket it
/// claims the size of.
///
/// Phrased as the *blocker* rather than as the letter, because an
/// anchor has to be a phrase `locate` finds exactly once above
/// `## Porting order` and the bare letters are not that. The letters
/// themselves are checked in `doctor.rs`, against the enum.
const SUBSTRATES: &[(&str, templedb_db::Substrate)] = &[
    (
        " reachable from the mirrored subset",
        templedb_db::Substrate::Mirrored,
    ),
    (
        " blocked on a table outside it",
        templedb_db::Substrate::UnmirroredTable,
    ),
    (
        " whose subject is SQLite's own engine",
        templedb_db::Substrate::SqliteEngine,
    ),
    (
        " that read a filesystem",
        templedb_db::Substrate::Filesystem,
    ),
    (
        " that read Python's own parser tree",
        templedb_db::Substrate::PythonParser,
    ),
];

/// The anchors that must add up to [`TOTAL`], in the order the
/// sentence states them.
///
/// Named separately because they have a second job: *as prose* they are
/// a breakdown, and a breakdown has to sum. Step 30's figure was
/// consistent that way and stale against the tree; step 31's was
/// current in the total and stale in the parts. The two checks catch
/// different halves and neither subsumes the other.
///
/// Five since step 51, which added `tests/schema_subset.rs`. It is in
/// the breakdown rather than only in `CLAIMS` because its five
/// hermetic tests run in the default pass, and a breakdown that omits
/// a target which runs is a breakdown that stops summing.
///
/// Six since step 60, and `tests/staged_parity.rs` is the sharp case
/// for that rule: two of its three tests are `#[ignore]`d and the
/// third is not, so a target whose *point* is an oracle still
/// contributes one to the default run. Leaving it out of the breakdown
/// and putting it only in `CLAIMS` would have made the sum wrong by
/// exactly one — the quietest way for this check to stop working.
///
/// Seven since step 61, which is the same shape again at two rather
/// than one: `tests/message_parity.rs` holds `#[ignore]`d comparisons
/// and more than one hermetic test, and the hermetic ones all run in
/// the default pass.
///
/// Eight since step 62, and `tests/status_parity.rs` is the fourth in a
/// row to arrive this way — an oracle target whose case-name check is
/// hermetic. The rule is now old enough to state as a rule rather than
/// re-derive per target: **a target holding any non-`#[ignore]`d test
/// belongs in this list**, whatever the target is for, because the
/// breakdown has to sum to the default run and a `CLAIMS`-only entry
/// leaves the sum short by exactly the hermetic ones.
///
/// Nine since step 66, which is the fifth in a row to arrive the way
/// the rule above predicts, and the first whose `#[ignore]` reason is
/// two things at once — `templedb` on PATH *and* a Postgres. The rule
/// did not have to be re-derived for it, which is the first evidence
/// that stating it as a rule was worth more than the four
/// re-derivations that preceded it.
///
/// **Ten since step 74, and this comment did not say so until step 77**
/// — `tests/doctor_parity.rs` is in the list below and nothing added a
/// paragraph for it, so the running count here was one short of the
/// array it describes for three days. Counted on 2026-12-17 rather than
/// incremented. That is the same failure this file exists to catch, in
/// the file that catches it, and it is unreachable by the mechanism:
/// `every_readme_count_matches_what_the_source_holds` checks numerals
/// in README.md against the source, and these are spelled-out words in
/// a doc comment. Eleven since step 77, which adds
/// `tests/backend_parity.rs` — the sixth arrival the rule above
/// predicts, and the first where the target already existed and gained
/// its first hermetic test rather than arriving with one.
///
/// Twelve since step 88's `tests/checkout_parity.rs`, the seventh
/// arrival the rule predicts and the first written *for* the rule
/// rather than reconciled with it afterwards: its two hermetic arms —
/// the case-table coverage guard, and the one that stats a
/// declared-absent directory — were in the target before this list was
/// touched.
const BREAKDOWN: &[&str] = &[
    " in `templedb-db`'s library",
    " in `templedb-cli`'s,",
    " in `tests/sweep_coverage.rs`",
    " in `tests/gate_counts.rs`",
    " in `tests/schema_subset.rs`",
    " in `tests/staged_parity.rs`",
    " in `tests/message_parity.rs`",
    " in `tests/status_parity.rs`",
    " in `tests/gate_parity.rs`",
    " in `tests/doctor_parity.rs`",
    " in `tests/backend_parity.rs`",
    " in `tests/checkout_parity.rs`",
    " in `tests/front_door.rs`",
];

/// Every present-tense count in README.md that is a function of this
/// source tree.
const CLAIMS: &[Claim] = &[
    // --- the Status paragraph -----------------------------------------
    Claim {
        anchor: TOTAL,
        side: Side::Before,
        of: Of::DefaultRun,
    },
    Claim {
        anchor: BREAKDOWN[0],
        side: Side::Before,
        of: Of::AllIn(&[DB]),
    },
    Claim {
        anchor: BREAKDOWN[1],
        side: Side::Before,
        of: Of::AllIn(&[CLI]),
    },
    Claim {
        anchor: BREAKDOWN[2],
        side: Side::Before,
        of: Of::AllIn(&["sweep_coverage"]),
    },
    Claim {
        anchor: BREAKDOWN[3],
        side: Side::Before,
        of: Of::AllIn(&["gate_counts"]),
    },
    // Step 51. `RunIn` rather than `AllIn` because the target's sixth
    // test needs the live database: the breakdown has to sum to the
    // default run, so this entry counts five and the `IgnoredIn` one
    // below counts the sixth. The first target here counted two ways.
    Claim {
        anchor: BREAKDOWN[4],
        side: Side::Before,
        of: Of::RunIn(&["schema_subset"]),
    },
    // Step 60, and `RunIn` for the same reason the entry above is:
    // this target's other two tests need `templedb` on PATH, so the
    // breakdown counts the one that runs and the `IgnoredIn` entry
    // below counts the pair that does not.
    Claim {
        anchor: BREAKDOWN[5],
        side: Side::Before,
        of: Of::RunIn(&["staged_parity"]),
    },
    // Step 61. `RunIn` for the two entries above's reason, and it is
    // the first breakdown entry worth more than one: this target's
    // hermetic tests all run by default, so an `AllIn` here would
    // claim its comparisons as well.
    Claim {
        anchor: BREAKDOWN[6],
        side: Side::Before,
        of: Of::RunIn(&["message_parity"]),
    },
    // Step 62. `RunIn` for the three entries above's reason: this
    // target's other four tests drive CPython and the fifth asks
    // whether its fifteen case names are fifteen. Three and twelve
    // until step 63 added the key-set arm and three cases.
    Claim {
        anchor: BREAKDOWN[7],
        side: Side::Before,
        of: Of::RunIn(&["status_parity"]),
    },
    // Step 66. `RunIn` for the four entries above's reason: this
    // target's other two tests drive a binary against a binary and the
    // third asks whether its five arm names are five.
    Claim {
        anchor: BREAKDOWN[8],
        side: Side::Before,
        of: Of::RunIn(&["gate_parity"]),
    },
    // Step 74, the sixth in a row to arrive the way the rule above
    // predicts and the second to need `RunIn` for *two* hermetic tests
    // rather than one: the case-name check and the one asserting that
    // the five `RETIRED` names really are absent from the roster.
    Claim {
        anchor: BREAKDOWN[9],
        side: Side::Before,
        of: Of::RunIn(&["doctor_parity"]),
    },
    // Step 77, and the first entry here whose target was already in
    // `CLAIMS` under a different anchor. `backend_parity.rs` has been
    // counted by the Postgres `IgnoredIn` claim since step 75; what is
    // new is that it now holds one test that is **not** `#[ignore]`d —
    // the guard asserting each `membership` case reaches the bucket its
    // table claims, which needs no server because `bucket_for` is
    // arithmetic. So the rule above fires for a target that did not
    // arrive, and the two claims count the same file without
    // overlapping: `RunIn` sees the one hermetic test and `IgnoredIn`
    // sees the six beside it.
    Claim {
        anchor: BREAKDOWN[10],
        side: Side::Before,
        of: Of::RunIn(&["backend_parity"]),
    },
    // Step 88, the seventh arrival the rule above predicts, and
    // `RunIn` for the six entries above's reason: the target's other
    // three tests drive the interpreter and these two are the case
    // table's own guards.
    Claim {
        anchor: BREAKDOWN[11],
        side: Side::Before,
        of: Of::RunIn(&["checkout_parity"]),
    },
    Claim {
        anchor: BREAKDOWN[12],
        side: Side::Before,
        of: Of::RunIn(&["front_door"]),
    },
    // Step 62 adds `status_parity` here rather than to the `installed
    // templedb` anchor below, and the distinction is the one the README
    // prose draws: that anchor is about the shipping **binary**, and
    // this oracle runs the interpreter over the `templedb` **package**,
    // exactly as `classify_parity` and `tree_parity` do. Grouping it
    // with the binaries would have made the README say `templedb` and
    // mean two different things in two sentences.
    Claim {
        anchor: " more are `#[ignore]`d because they need `python3`",
        side: Side::Before,
        of: Of::IgnoredIn(&[
            "difflib_parity",
            "clock_parity",
            "classify_parity",
            "tree_parity",
            "status_parity",
            "roster_parity",
            "checkout_parity",
        ]),
    },
    Claim {
        anchor: " drive CPython's `difflib`",
        side: Side::Before,
        of: Of::AllIn(&["difflib_parity"]),
    },
    Claim {
        anchor: " drive CPython's `sqlite3`",
        side: Side::Before,
        of: Of::AllIn(&["clock_parity"]),
    },
    // The third oracle, 2026-11-19. `no_test_target_is_unaccounted_for`
    // is what required this entry rather than a reader noticing: adding
    // `classify_parity.rs` made that test fail by name, which is the
    // check working as the *Known gaps* entry above described it.
    Claim {
        anchor: " drive CPython's `importer.scanner`",
        side: Side::Before,
        of: Of::AllIn(&["classify_parity"]),
    },
    // The fourth oracle, 2026-11-21. Anchored on `FileScanner` rather
    // than on `importer.scanner` a second time, because `locate`
    // insists an anchor names exactly one place and the two oracles
    // import from the same module — the class is what distinguishes
    // the tables from the walk.
    Claim {
        anchor: " drive CPython's `FileScanner`",
        side: Side::Before,
        of: Of::AllIn(&["tree_parity"]),
    },
    // The fifth interpreter oracle, 2026-12-05, and the first entry in
    // this sub-enumeration that cannot be `AllIn`. `status_parity.rs`'s
    // case-name test is hermetic, so `AllIn` would claim 5 against a
    // part of the 52 that is 4, and the README's own 3 + 3 + 3 + 39 + 4
    // would stop adding up — the same trap `RunIn` exists for, one
    // enumeration down. Anchored on the service class rather than on
    // the method, because `get_status` is named all over the prose
    // above `## Porting order` and `locate` insists on exactly one hit.
    Claim {
        anchor: " drive CPython's `VCSService`",
        side: Side::Before,
        of: Of::IgnoredIn(&["status_parity"]),
    },
    // The sixth interpreter oracle, 2026-12-15, and the only one in the
    // family that reads no database — `EntityCommands().CHECK_NAMES` is
    // a list of string literals and upstream's own comment says the
    // property exists so `summary` can have the roster "without
    // constructing the bound methods or touching the database".
    // `IgnoredIn` and not `AllIn` only because every test in the target
    // is `#[ignore]`d, which also keeps it out of `BREAKDOWN`: there is
    // no hermetic test here to make the default run's sum short.
    //
    // Anchored on the class and not on `cli.commands.entity`, for
    // `FileScanner`'s reason one family over: `locate` insists an
    // anchor names exactly one place, and the module is named in the
    // doctor prose above `## Porting order` as well.
    Claim {
        anchor: " drive CPython's `EntityCommands`",
        side: Side::Before,
        of: Of::IgnoredIn(&["roster_parity"]),
    },
    // The seventh interpreter oracle, 2026-12-25, and the second in
    // this family to reach a *repository* rather than a service or an
    // importer. Anchored on the class and not on
    // `repositories.checkout_repository`, for `FileScanner`'s reason
    // twice over: `locate` insists an anchor names exactly one place,
    // the module is named in the *Checks* table's oracle list above
    // `## Porting order`, and `classify_parity`'s own sentence already
    // names it for the other half of the same file.
    //
    // `IgnoredIn` and not `AllIn` for `status_parity`'s reason: the
    // target's two hermetic guards are counted by the `BREAKDOWN` entry
    // above, so `AllIn` here would claim 5 against a part of the 68
    // that is 3.
    Claim {
        anchor: " drive CPython's `CheckoutRepository`",
        side: Side::Before,
        of: Of::IgnoredIn(&["checkout_parity"]),
    },
    // Two targets since step 75, counted through one anchor, which is
    // the same call `staged_parity` and `message_parity` made below:
    // the `#[ignore]` *reason* is what this claim is about and both
    // have exactly the one reason — a server, no interpreter and no
    // installed binary. `backend_parity.rs` is not a write test and the
    // README sentence says so in a clause rather than in a second
    // number, because a second anchor would make the prose state the
    // same reason twice and `locate` would then be guarding a
    // distinction that is not there.
    //
    // `IgnoredIn` and not `AllIn` for `roster_parity`'s reason above:
    // every test in the new target is `#[ignore]`d, which also keeps it
    // out of `BREAKDOWN` — there is no hermetic test there to make the
    // default run's sum short.
    Claim {
        anchor: " more are `#[ignore]`d because they need a Postgres",
        side: Side::Before,
        of: Of::IgnoredIn(&["write_parity", "backend_parity"]),
    },
    // Step 51, and the first `#[ignore]` reason here that is neither an
    // interpreter nor a Postgres: the live SQLite file, as the reference
    // schema rather than as data.
    Claim {
        anchor: " more is `#[ignore]`d because it needs the live database",
        side: Side::Before,
        of: Of::IgnoredIn(&["schema_subset"]),
    },
    // Step 60. The fourth distinct `#[ignore]` reason in this tree and
    // the first that is a *binary* rather than a runtime: the oracle
    // diffs the two shipping executables against each other, so it
    // needs the installed `templedb` on PATH and not the package the
    // interpreter oracles import.
    //
    // Two targets since step 61, counted through one anchor rather
    // than two, because the `#[ignore]` *reason* is what this claim is
    // about and both have the same one. A second anchor would make the
    // README state the same fact twice and `locate` would then be
    // guarding a distinction that is not there.
    // Three targets since step 74, still counted through one anchor.
    // `doctor_parity` belongs here rather than beside `status_parity`'s
    // `VCSService` anchor for the distinction the README prose draws and
    // this comment's second paragraph names: the reference is the
    // shipping `templedb` **binary**, invoked as `summary`, not the
    // `templedb` package imported by an interpreter.
    Claim {
        anchor: " more are `#[ignore]`d because they need the installed `templedb`",
        side: Side::Before,
        of: Of::IgnoredIn(&[
            "staged_parity",
            "message_parity",
            "doctor_parity",
            "search_parity",
            "reads_parity",
            "front_door",
        ]),
    },
    // Step 66, and a fifth distinct `#[ignore]` reason rather than a
    // third target under the anchor above, because the reason really is
    // different: this one needs the shipping `templedb` AND a running
    // server, and it needs both for the same sentence's reason — the
    // port's `commit` binary cannot read SQLite, so the two sides of the
    // comparison sit on two engines. Folding it into either neighbour
    // would make the README state a reason that is half of this target's
    // and `locate` would be guarding a distinction that is not there.
    Claim {
        anchor: " more are `#[ignore]`d because they need both at once",
        side: Side::Before,
        of: Of::IgnoredIn(&["gate_parity", "set_parity"]),
    },
    // --- the Checks section's split table -----------------------------
    //
    // The same total, stated a second time 1,800 lines away. It was
    // 296 on 2026-11-17 against an actual 438, having been written when
    // the first number was right — which is the whole argument for
    // checking both statements rather than one.
    Claim {
        anchor: "unit tests (",
        side: Side::After,
        of: Of::DefaultRun,
    },
];

/// The `#[test]` and `#[ignore]` attributes in one target.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Counts {
    tests: usize,
    ignored: usize,
}

impl Counts {
    fn add(&mut self, other: Counts) {
        self.tests += other.tests;
        self.ignored += other.ignored;
    }
}

/// Count the attributes in one file's text.
///
/// The rule is in this function and nowhere else: a line that trims to
/// exactly `#[test]`, and a line that trims to something starting
/// `#[ignore` — which covers both the bare form and
/// `#[ignore = "reason"]`. A doc comment or a string mentioning either
/// one has other characters on the line and is not counted.
fn count_attrs(text: &str) -> Counts {
    let mut counts = Counts::default();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == "#[test]" {
            counts.tests += 1;
        } else if trimmed.starts_with("#[ignore") {
            counts.ignored += 1;
        }
    }
    counts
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

/// Counts per test target.
///
/// A crate's whole `src/` tree is one entry, because each crate here
/// has exactly one target in it — `templedb-db` a lib, `templedb-cli` a
/// bin. A crate holding both would make its entry the sum of two
/// targets, and the README's wording would have to say so; nothing here
/// detects that, and it is recorded rather than guarded because the
/// `Cargo.toml` parse it would need is more machinery than the mistake
/// is worth.
fn counts_by_target() -> BTreeMap<String, Counts> {
    let crates_dir = Path::new(ROOT).join("crates");
    let mut crate_dirs: Vec<PathBuf> = std::fs::read_dir(&crates_dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", crates_dir.display()))
        .map(|e| e.expect("a directory entry").path())
        .filter(|p| p.is_dir())
        .collect();
    crate_dirs.sort();

    let mut out: BTreeMap<String, Counts> = BTreeMap::new();
    for dir in crate_dirs {
        let crate_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .expect("a crate directory name")
            .to_string();

        let src = dir.join("src");
        if src.is_dir() {
            let mut files = Vec::new();
            walk(&src, &mut files);
            files.sort();
            let mut acc = Counts::default();
            for file in &files {
                acc.add(count_attrs(&read(file)));
            }
            assert!(
                out.insert(crate_name.clone(), acc).is_none(),
                "two targets named {crate_name}"
            );
        }

        let tests = dir.join("tests");
        if !tests.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        walk(&tests, &mut files);
        files.sort();
        for file in &files {
            let target = file
                .file_stem()
                .and_then(|n| n.to_str())
                .expect("a test file stem")
                .to_string();
            assert!(
                out.insert(target.clone(), count_attrs(&read(file)))
                    .is_none(),
                "two targets named {target}"
            );
        }
    }
    out
}

/// README.md down to `## Porting order`, with every run of whitespace
/// collapsed to one space.
///
/// The normalisation is what makes an anchor a sentence rather than a
/// line: this README is hard-wrapped at about 70 columns, so `51 in
/// \`templedb-cli\`` has a newline in the middle of it and a literal
/// search for the phrase finds nothing.
fn readme_region() -> String {
    let path = Path::new(ROOT).join("README.md");
    let text = read(&path);
    let heading = "\n## Porting order";
    let end = text.find(heading).unwrap_or_else(|| {
        panic!(
            "no `{}` heading in README.md. This test reads the prose above it and \
             deliberately ignores the step entries below it — see this file's module doc.",
            heading.trim()
        )
    });
    let region = text[..end].split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        region.len() > 20_000,
        "the README region parsed to {} bytes, which is too short to be the \
         Status and Checks sections — a region that parsed to nothing would \
         fail every claim below for the wrong reason",
        region.len()
    );
    region
}

/// Where the anchor is, insisting there is exactly one.
///
/// Two occurrences would make the number checked depend on which one
/// came first in the file, which is the kind of accident this test
/// exists to catch rather than commit.
fn locate(region: &str, anchor: &str) -> usize {
    let hits: Vec<usize> = region.match_indices(anchor).map(|(i, _)| i).collect();
    assert_eq!(
        hits.len(),
        1,
        "the anchor {anchor:?} occurs {} times in README.md above `## Porting order`, \
         and a claim has to name exactly one place.\n\
         Zero means the sentence was reworded — re-aim the anchor in CLAIMS.\n\
         Two or more means the phrase is no longer distinctive — lengthen it.",
        hits.len()
    );
    hits[0]
}

/// The number the README states beside an anchor.
///
/// Digits and `,` only, both one byte, so the byte arithmetic is safe
/// on a region that otherwise holds multibyte prose.
fn claimed(region: &str, anchor: &str, side: Side) -> usize {
    let at = locate(region, anchor);
    let digits: String = match side {
        Side::Before => {
            let head = &region[..at];
            let taken = head
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit() || *c == ',')
                .count();
            head[head.len() - taken..].to_string()
        }
        Side::After => {
            let tail = &region[at + anchor.len()..];
            let taken = tail
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == ',')
                .count();
            tail[..taken].to_string()
        }
    };
    digits
        .replace(',', "")
        .parse()
        .unwrap_or_else(|_| panic!("no number beside {anchor:?} in README.md"))
}

/// What the source tree says a claim's number should be.
fn measured(by_target: &BTreeMap<String, Counts>, of: Of) -> usize {
    let get = |target: &str| -> Counts {
        *by_target.get(target).unwrap_or_else(|| {
            panic!(
                "no test target named {target:?}. Known: {:?}",
                by_target.keys().collect::<Vec<_>>()
            )
        })
    };
    match of {
        Of::DefaultRun => by_target.values().map(|c| c.tests - c.ignored).sum(),
        Of::AllIn(targets) => targets.iter().map(|t| get(t).tests).sum(),
        Of::IgnoredIn(targets) => targets.iter().map(|t| get(t).ignored).sum(),
        Of::RunIn(targets) => targets
            .iter()
            .map(|t| {
                let c = get(t);
                c.tests - c.ignored
            })
            .sum(),
    }
}

/// Every claim names exactly one place in the prose.
#[test]
fn every_claim_appears_exactly_once_in_the_readme() {
    let region = readme_region();
    for claim in CLAIMS {
        locate(&region, claim.anchor);
    }
}

/// Every number matches what the tree holds.
///
/// The test the *Known gaps* entry asks for. It reports all the
/// mismatches at once rather than the first, because the breakdown
/// moves together: adding a test to `intent.rs` changes two of these
/// numbers and failing on one of them would hide the other.
#[test]
fn every_readme_count_matches_what_the_source_holds() {
    let region = readme_region();
    let by_target = counts_by_target();
    let mut wrong = Vec::new();
    for claim in CLAIMS {
        let says = claimed(&region, claim.anchor, claim.side);
        let is = measured(&by_target, claim.of);
        if says != is {
            wrong.push(format!(
                "README says {says} beside {:?}, tree holds {is}",
                claim.anchor
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "README.md's counts no longer describe this tree:\n  {}\n\
         Recount with `cargo test --workspace -- --list | grep -c ': test'` if you \
         want the total a second way, then fix the prose. Per-target counts are:\n  {:?}",
        wrong.join("\n  "),
        by_target
    );
}

/// The README's invariant-roster count is the roster's length.
///
/// # Why this is here and not in `CLAIMS`
///
/// Every other claim in this file is a count of `#[test]` attributes,
/// so they share one measurement function and one table. This one
/// counts something else, and bending `Of` to cover it would make the
/// enum a union of unrelated questions for the sake of one row.
///
/// # Why it compares against the constant and not against upstream
///
/// `tests/roster_parity.rs` already diffs
/// [`templedb_db::CHECK_NAMES`] against `EntityCommands().CHECK_NAMES`,
/// and it needs the installed `templedb` and an interpreter to do it.
/// Duplicating that here would make this target non-hermetic for a
/// weaker reason. So the two guards are a chain: **this** link says the
/// prose equals the constant, with no database and no interpreter, and
/// `roster-oracle` says the constant equals upstream's list. Neither
/// link states a number, which is the property *A hand-written key list
/// blinds BOTH sides* asks for — the numeral lives in the README alone
/// and both sides of each comparison are read at run time.
///
/// # The gap it closes
///
/// Step 73 wrote `the roster is 55` into the prose on 2026-12-15 and
/// said in the same breath that the figure was "still prose and still
/// unchecked". Upstream added a check on 2026-12-23 and the numeral was
/// then wrong on **22 lines across 7 files** — README.md, `doctor.rs`,
/// `summary_view.rs`, `roster_parity.rs`, `doctor_parity.rs`,
/// `scratch_check.rs` and the justfile; see step 83 for the per-file
/// split. All but one are unreachable from here: they are below
/// `## Porting order`, or in a source comment, or illustrations and
/// case names that step 83 deleted or de-numeralised rather than
/// corrected. This pins the one that a reader of the *present-tense*
/// prose would believe, and those deletions are what stops the rest
/// coming back.
#[test]
fn the_readme_states_the_roster_length_the_constant_holds() {
    let region = readme_region();
    let says = claimed(&region, ROSTER, Side::Before);
    assert_eq!(
        says,
        templedb_db::CHECK_NAMES.len(),
        "README.md says {says} beside {ROSTER:?} and `doctor::CHECK_NAMES` holds {}.\n\
         If `roster-oracle` is also red, upstream moved and the constant is what needs \
         copying first — fix it there and this follows.\n\
         If `roster-oracle` is green, the constant is current and only the prose is \
         stale: edit the numeral in README.md.",
        templedb_db::CHECK_NAMES.len()
    );
}

/// The README's five bucket counts are the buckets' sizes.
///
/// # The same chain, one level up
///
/// [`the_readme_states_the_roster_length_the_constant_holds`] pins how
/// many checks there are; this pins how they are classified. Both are
/// the hermetic link of a two-link chain whose far end is
/// `roster-oracle`, and neither holds a numeral: the five figures live
/// in README.md alone and `doctor::substrate_count` recomputes them
/// from `CHECK_SUBSTRATES` at run time.
///
/// # Why it is five anchors and not one
///
/// A sum would be cheaper and would check almost nothing — the five
/// counts have to total the roster's length, and
/// `doctor::tests::every_substrate_has_a_member_and_a_distinct_letter`
/// already asserts that against the constant. Two buckets swapped, or
/// a check moved from `B` to `A`, leaves every sum intact. `A` is the
/// bucket that says *this port could run it today*, so a figure that
/// drifts upward there is the one that would mislead a reader about
/// what `doctor entities` still costs.
///
/// # The gap it closes
///
/// The A–E table was prose from 2026-11-05 to 2026-12-23 and nothing
/// read it. It was measured against a 44-name roster, the roster
/// reached 56, and the twelve arrivals went unclassified for seven
/// weeks with the whole gate green — three steps deferred them as "a
/// second item" and each deferral was itself correct, because nothing
/// made the staleness visible. Step 83 then found a second
/// classification of the same roster declared in upstream's own
/// source and recorded that nobody had diffed the two. This is the
/// hermetic half of acting on it; `roster_parity.rs`'s third arm is
/// the half that asks upstream.
#[test]
fn the_readme_states_the_substrate_counts_the_table_holds() {
    let region = readme_region();
    for (anchor, substrate) in SUBSTRATES {
        let says = claimed(&region, anchor, Side::Before);
        let holds = templedb_db::substrate_count(*substrate);
        assert_eq!(
            says,
            holds,
            "README.md says {says} beside {anchor:?} and bucket {} ({substrate:?}) holds \
             {holds}.\n\
             If `roster-oracle` is also red, upstream moved: copy the new name into \
             `CHECK_NAMES`, bucket it in `CHECK_SUBSTRATES` off its query, and this \
             numeral follows.\n\
             If `roster-oracle` is green, the classification is current and only the \
             prose is stale — edit the numeral in README.md.",
            substrate.letter()
        );
    }
}

/// The README's figure for what step 26's tree-pinning harness unblocks.
///
/// Phrased so the digits sit immediately before the anchor:
/// `3 of them read a checkout tree's content or mode`. The obvious
/// phrasing — *3 of those 11 read …* — would have made [`claimed`] pick
/// up the `11`, which is a real trap and not a hypothetical one, because
/// the sentence states both counts.
const TREE_HARNESS: &str = " of them read a checkout tree's content or mode";

/// The README's figure for what step 26's harness bought is the size of
/// the set it bought.
///
/// # Why this is a sixth anchor rather than part of the five
///
/// [`the_readme_states_the_substrate_counts_the_table_holds`] pins how
/// the roster is classified; this pins a split *inside* one of those
/// buckets. `D` is not one obstacle — a checkout tree, a nix profile
/// and `/proc` are three harnesses — and `doctor::FILESYSTEM_ROOTS` is
/// where that split became data on 2026-12-24.
///
/// # The gap it closes
///
/// Step 84 moved the A–E table out of prose and into
/// `CHECK_SUBSTRATES` because a table of five counts with no names
/// under it cannot be checked. Its own paragraph about `D` stayed
/// prose, and by the end of that step it said *three* while naming four
/// checks and accounted for 8 of `D`'s 11 members. This figure is the
/// one a reader would act on, because *what step 26's harness unblocks*
/// is the only part of that paragraph that prices future work.
#[test]
fn the_readme_states_what_the_tree_harness_unblocks() {
    let region = readme_region();
    let says = claimed(&region, TREE_HARNESS, Side::Before);
    let holds = templedb_db::fs_root_count(templedb_db::FsRoot::CheckoutTree);
    assert_eq!(
        says, holds,
        "README.md says {says} beside {TREE_HARNESS:?} and `FILESYSTEM_ROOTS` holds {holds} \
         `CheckoutTree` rows.\n\
         If a `D` check was re-rooted, the numeral follows the table. If one arrived, \
         `doctor::tests::the_filesystem_roots_are_bucket_d_in_order` is red as well and that \
         is the one to read first — it names the check that has a bucket and no root."
    );
}

/// The breakdown adds up to the total it is a breakdown of.
///
/// Prose against prose, no tree involved, and the one check that would
/// have caught step 30's figure the day it was written: 429 was 372 +
/// 51 + 6 and the parts were each measured, so the sum was consistent
/// and wrong together. This catches the other half — a total edited
/// without its parts, which is what step 31 did.
#[test]
fn the_readme_breakdown_sums_to_its_own_total() {
    let region = readme_region();
    let total = claimed(&region, TOTAL, Side::Before);
    let parts: usize = BREAKDOWN
        .iter()
        .map(|anchor| claimed(&region, anchor, Side::Before))
        .sum();
    assert_eq!(
        total, parts,
        "the README's total and its breakdown disagree: {total} against {parts}. \
         Both are prose, so this is a half-finished edit rather than drift."
    );
}

/// One recipe: what it depends on, and the commands it runs.
struct Recipe {
    deps: Vec<String>,
    /// Logical lines — a trailing `\` joins the next one, as the shell
    /// `just` hands the body to would.
    lines: Vec<String>,
}

/// The justfile, as recipe name to [`Recipe`].
///
/// A deliberately small parser, and the two rules are the whole of it: a
/// recipe header is a line starting in column 0 that holds a `:` and is
/// not an assignment (`PGDATA := ...`), and a body line is an indented
/// line after one. Comments sit in column 0 and start with `#`, so they
/// are neither.
///
/// Parameters on the left of the `:` — `sweep-backends PGURL:` — are
/// dropped, because nothing here cares what a recipe takes, only what
/// it runs and what it depends on.
///
/// **Per line, not per recipe**, and that is the whole reason this
/// function exists rather than a `contains` over the file. Sabotage-
/// testing the test below with the body held as one blob found it
/// green after `--ignored` was deleted from one of `oracle`'s four
/// lines: the other three still carried the flag and every target
/// named anywhere in the recipe was credited. A recipe is as many
/// commands as it has lines and each has to carry its own flag.
fn justfile_recipes() -> BTreeMap<String, Recipe> {
    let path = Path::new(ROOT).join("justfile");
    let text = read(&path);
    let mut out: BTreeMap<String, Recipe> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some(name) = &current {
                let lines = &mut out.get_mut(name).expect("the recipe just inserted").lines;
                let trimmed = line.trim();
                // A continuation of the line before it, which is how
                // `write-test` puts its environment variable and its
                // `cargo test` on two source lines and one command.
                match lines.last_mut() {
                    Some(prev) if prev.ends_with('\\') => {
                        prev.pop();
                        prev.push(' ');
                        prev.push_str(trimmed);
                    }
                    _ => lines.push(trimmed.to_string()),
                }
            }
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || !trimmed.contains(':') {
            continue;
        }
        if trimmed.contains(":=") {
            current = None;
            continue;
        }
        let (head, deps) = trimmed.split_once(':').expect("a `:` checked for above");
        let Some(name) = head.split_whitespace().next() else {
            continue;
        };
        let deps = deps
            .split_whitespace()
            .map(|d| d.to_string())
            .collect::<Vec<_>>();
        out.insert(
            name.to_string(),
            Recipe {
                deps,
                lines: Vec::new(),
            },
        );
        current = Some(name.to_string());
    }
    assert!(
        out.len() > 10,
        "{} recipes parsed out of the justfile, which is too few to be this one — \
         the parser is broken, not the gate",
        out.len()
    );
    out
}

/// Every recipe `just check-all` reaches, itself included.
fn reachable_from(recipes: &BTreeMap<String, Recipe>, root: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut stack = vec![root.to_string()];
    while let Some(name) = stack.pop() {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name.clone());
        if let Some(recipe) = recipes.get(&name) {
            stack.extend(recipe.deps.iter().cloned());
        }
    }
    seen
}

/// Every target holding an `#[ignore]`d test is actually run by the gate.
///
/// The hole step 51 fell into, which is why this exists and why it is
/// here rather than in a comment. `schema_subset.rs` landed written,
/// documented in three places and invoked by nothing: `cargo test` skips
/// an `#[ignore]` by definition, `nix flake check` has no live database
/// to point it at, and no `just` recipe named the target. Every other
/// check in this repository was green and the one assertion the step
/// existed for never ran once.
///
/// That is the same shape as the gap `sweep_coverage.rs` closes one
/// layer up and the same one this file's own module doc opens with — a
/// check that exists and is not wired in checks nothing — and it is the
/// third instance. So it gets a test rather than a third paragraph.
///
/// Reachability from `check-all` rather than the mere existence of a
/// recipe, because a recipe nobody calls is the same defect spelled
/// differently. `check-all` is the root because it is the recipe the
/// justfile says to point CI at.
#[test]
fn every_ignored_test_target_is_run_by_a_gate_recipe() {
    let recipes = justfile_recipes();
    let gate = reachable_from(&recipes, "check-all");
    assert!(
        gate.contains(&"test".to_string()),
        "`check-all` does not reach `test`, so this test's own root is wrong: {gate:?}"
    );

    // A target is run with `--ignored` if some reachable recipe has a
    // command naming it after `--test` *and* passing `--ignored` on that
    // same command. Per command rather than per recipe — see the parser's
    // doc for the sabotage run that made the difference matter.
    let mut run = Vec::new();
    for name in &gate {
        let Some(recipe) = recipes.get(name) else {
            continue;
        };
        for command in &recipe.lines {
            if !command.contains("--ignored") {
                continue;
            }
            let mut rest = command.as_str();
            while let Some(at) = rest.find("--test") {
                rest = &rest[at + "--test".len()..];
                // `--test foo` and not `--test-threads=1`, which
                // `write-test` passes on the same command as its
                // `--test write_parity` and which would otherwise be
                // collected as a target name.
                if !rest.starts_with([' ', '\t']) {
                    continue;
                }
                if let Some(target) = rest.split_whitespace().next() {
                    run.push(target.to_string());
                }
            }
        }
    }

    let unrun: Vec<String> = counts_by_target()
        .iter()
        .filter(|(target, counts)| counts.ignored > 0 && !run.contains(target))
        .map(|(target, counts)| format!("{target} ({} ignored)", counts.ignored))
        .collect();
    assert!(
        unrun.is_empty(),
        "these targets hold `#[ignore]`d tests that no recipe reachable from \
         `just check-all` runs: {unrun:?}.\n\
         An `#[ignore]`d test is skipped by `cargo test` by definition, so a \
         recipe passing `--ignored` is the only thing that ever runs it. Add one \
         and depend on it from `check` or `check-all`, or the test is prose.\n\
         Recipes that do run `--ignored` targets: {run:?}"
    );
}

/// No test spawns whatever `python3` is on `PATH`.
///
/// The oracles have to run the interpreter the installed `templedb`
/// launcher `exec`s, and getting that wrong is silent: step 91 found
/// three targets on the dev shell's 3.14.7 where the reference runs
/// 3.13.15, green the whole time. So the source is checked, because no
/// test result can be.
///
/// The needle is assembled so that this file does not contain it.
#[test]
fn no_oracle_takes_its_interpreter_from_path() {
    let needle = format!("Command::new({}python", '"');
    let mut files = Vec::new();
    walk(&Path::new(ROOT).join("crates"), &mut files);
    let oracles = files
        .iter()
        .filter(|f| read(f).contains("strip_prefix(\"exec \\\"\")"))
        .count();
    assert!(
        oracles > 1,
        "no oracle reads its interpreter out of the launcher, so this is \
         looking at the wrong tree or the oracles have changed shape"
    );
    let offenders: Vec<String> = files
        .iter()
        .filter(|f| read(f).contains(&needle))
        .map(|f| f.display().to_string())
        .collect();
    assert!(
        offenders.is_empty(),
        "these spawn `python3` from PATH, which is not the interpreter the \
         reference runs: {offenders:?}. Read it out of the `templedb` launcher, \
         as `reference_runtime` and `reference_python` do."
    );
}

/// Every target in the tree is counted by some claim.
///
/// The direction an exemption list cannot check by being consulted, and
/// the same one `sweep_coverage.rs`'s second test covers: a new
/// integration test file would otherwise be invisible here, and the
/// total would silently stop being the total.
#[test]
fn no_test_target_is_unaccounted_for() {
    let by_target = counts_by_target();
    let mut named = Vec::new();
    for claim in CLAIMS {
        match claim.of {
            Of::AllIn(targets) | Of::IgnoredIn(targets) | Of::RunIn(targets) => {
                named.extend_from_slice(targets)
            }
            Of::DefaultRun => {}
        }
    }
    let unaccounted: Vec<&String> = by_target
        .iter()
        .filter(|(target, counts)| counts.tests > 0 && !named.contains(&target.as_str()))
        .map(|(target, _)| target)
        .collect();
    assert!(
        unaccounted.is_empty(),
        "these test targets hold tests and no README claim counts them: {unaccounted:?}.\n\
         Add the count to the Status paragraph and a Claim here, or the total stops \
         being a total."
    );
}

/// The walk found the tree it was pointed at.
///
/// A walk that found nothing would make every measured count 0, and
/// `every_readme_count_matches_what_the_source_holds` would report ten
/// confident mismatches with the README as the suspect. Fail here
/// instead, where the message names the cause.
#[test]
fn the_source_walk_finds_both_crates_and_every_integration_target() {
    let by_target = counts_by_target();
    for expected in [
        DB,
        CLI,
        "sweep_coverage",
        "gate_counts",
        "write_parity",
        "difflib_parity",
        "clock_parity",
        // Both oracles that need the installed `templedb` package.
        // `classify_parity` was missing from this list from the day it
        // landed — harmlessly, because `no_test_target_is_unaccounted_for`
        // catches a new target through CLAIMS instead, which is how
        // step 38 found out it had to add one. Completed here rather
        // than left at eight of nine, since the list's whole content is
        // that it is exhaustive.
        "classify_parity",
        "tree_parity",
        // Step 51. Added with the target rather than left for
        // `no_test_target_is_unaccounted_for` to catch, which is the
        // lesson the `classify_parity` comment above records.
        "schema_subset",
        // Both binary-against-binary oracles, 2026-12-04. Step 60's
        // was missing from this list from the day it landed — the
        // `classify_parity` lesson two entries up, repeated at the
        // next target rather than learned — and step 61 noticed it
        // only by adding its own. Completed in one edit, because a
        // list whose whole content is that it is exhaustive is worth
        // nothing at nine of eleven.
        "staged_parity",
        "message_parity",
        // Step 62, added with the target and not after it. Three steps
        // running have now had to repair this list instead of
        // extending it; the `classify_parity` note above is the first
        // telling and the `staged_parity` note the second.
        "status_parity",
        // Step 66's `gate_parity` and step 73's `roster_parity` were
        // both missing from here from the day they landed, and step
        // 74's `doctor_parity` found them by adding itself. **Four
        // repairs now against two clean extensions**, and the three
        // comments above each predicted the next one and did not
        // prevent it, so the honest reading is that a hand-written list
        // nothing fails over is not maintained by being commented —
        // which is this repository's *an anchor with no claim* at the
        // level of a whole list rather than a numeral.
        //
        // Left hand-written anyway, and the reason is the direction of
        // the failure. The list is a floor on what the *walk* finds, so
        // deriving it from the walk would make it a tautology; the
        // thing it guards against is a parser change that silently
        // stops seeing a crate or a file, and only a name written down
        // somewhere else can catch that. A list that rots towards being
        // incomplete under-claims, which is the safe direction — unlike
        // a count, which rots towards being wrong.
        "gate_parity",
        "roster_parity",
        "doctor_parity",
        "search_parity",
        "reads_parity",
        "set_parity",
        "front_door",
    ] {
        let counts = by_target
            .get(expected)
            .unwrap_or_else(|| panic!("no target {expected:?} in {:?}", by_target.keys()));
        assert!(counts.tests > 0, "{expected} parsed to zero tests");
    }
    let total: usize = by_target.values().map(|c| c.tests).sum();
    assert!(
        total > 400,
        "{total} tests found in total, which is too few to be this tree"
    );
}

/// No target reports more ignored tests than tests.
///
/// Cheap, and it is the invariant that fails if the two rules ever stop
/// describing the same attribute pair — an `#[ignore]` counted from a
/// line the `#[test]` rule rejects.
#[test]
fn no_target_has_more_ignored_tests_than_tests() {
    for (target, counts) in counts_by_target() {
        assert!(
            counts.ignored <= counts.tests,
            "{target} has {} `#[ignore]` attributes and {} `#[test]` ones",
            counts.ignored,
            counts.tests
        );
    }
}

/// The counting rule is the attribute alone on its line.
///
/// A unit test of the mechanism everything above depends on, and the
/// case it exists for is the third line: step 31's hand count was one
/// high because `sweep_coverage.rs` *writes about* `#[test]` in its
/// module doc.
#[test]
fn the_counting_rule_is_the_attribute_alone_on_its_line() {
    const SAMPLE: &str = concat!(
        "    #[test]\n",
        "    fn indented_counts() {}\n",
        "//! a doc comment mentioning `#[test]`, which does not\n",
        "#[test]\n",
        "#[ignore = \"needs a server\"]\n",
        "fn ignored_counts_as_both() {}\n",
        "// #[test] commented out, which does not\n",
        "let s = \"#[test]\";\n",
    );
    assert_eq!(
        count_attrs(SAMPLE),
        Counts {
            tests: 2,
            ignored: 1
        }
    );
}
