//! Where a commit message comes from, byte-diffed against the shipping
//! `templedb` — the refusal **text** included, which is new here.
//!
//! # Why this target exists, and why it is not sweep rows
//!
//! Step 61's subject is the multi-line `-m` refusal: upstream's
//! `resolve_message` has refused a `-m` containing a newline since
//! 2026-11-11 and this port accepted one until 2026-12-04. The parity
//! sweep is the usual place for a refusal — step 60 put four
//! empty-stdout refusals there — and it cannot take this one, for two
//! independent reasons.
//!
//! **The sweep's rows cannot spell the input.** A row is a string that
//! the script expands unquoted (`a=$("$RS" $inv)`), so the shell word-
//! splits it on `$IFS` — space, tab and *newline*. The one argument
//! this guard is a function of is an argument with a newline in it,
//! which no row in that array can carry. This is not a gap in the
//! sweep's coverage list; it is a limit of its row format, and it is
//! the first time the limit has mattered.
//!
//! **And stdout plus the exit code are blind to the guard anyway.**
//! That is the sharper reason. The sweep's declared contract is stdout
//! and the status, because the two implementations disagree about
//! stderr by design. Measured on 2026-12-04, with the guard absent:
//!
//! | invocation | Python | this port, no guard |
//! |---|---|---|
//! | `commit p d -m $'a\nb'` | exit 1, stdout empty | exit 1, stdout empty |
//!
//! Python refuses the message; the port accepted it and then refused at
//! the write opt-in one line later. **Every** failure on this path is
//! exit 1 with empty stdout, so a contract-only comparison reports
//! agreement whether the guard exists or not — and would have reported
//! it for the three weeks the guard was missing. A harness that cannot
//! fail when the subject is absent is the thing step 60's module doc is
//! about, arriving from a third direction: not a sampled output that
//! drifted, not a sharp row that was committed away, but a contract
//! that does not include the evidence.
//!
//! # So this target widens the comparison to the refusal text
//!
//! Deliberately, and this was the only place in the tree that did it
//! until 2026-12-09: step 66's `gate_parity.rs` is the second, and it
//! arrives at the same necessity from the other direction. Here stdout
//! cannot tell the guard's presence from its absence; there stdout
//! cannot tell the gate's *position*, because this port moved every one
//! of upstream's `print`s off stdout.
//!
//! Its rule is an ordered equality over the whole of stderr rather than
//! this file's find-the-message test, and it needs **one** of the two
//! normalisations below rather than both: upstream routes the conflict
//! refusal through `logger.error` exactly as it routes this one, so the
//! level prefix is in the way there too — but the port emits those
//! lines with a bare `eprintln!` and no `Error: ` of its own, so there
//! is no colon for a lowercased first word to follow and no second
//! divergence to pin. The one-character divergence below is a property
//! of `Error: {e:#}`, not of this comparison.
//! stderr cannot be byte-diffed raw — Python formats through `logging`
//! with `'%(levelname)-8s %(message)s'` and this port writes
//! `Error: {e:#}` — so the comparison strips exactly one prefix per
//! side and compares what is left. Two normalisations, both named:
//!
//!  1. the level prefix, `ERROR    ` against `Error: `. Mechanical, and
//!     the README has carried it as a known gap since the read layer.
//!  2. **one character**: the port lowercases the first word, because
//!     its own prefix ends in a colon and every other refusal in
//!     `resolve_commit_message` reads that way. So Python says `A
//!     multi-line…` and this port says `a multi-line…`. Pinned
//!     explicitly by [`the_divergence_is_one_character`] rather than
//!     normalised away silently, which is the difference between a
//!     documented divergence and a hole in the comparison.
//!
//! Everything after that first character is compared byte for byte —
//! 603 bytes of it, including the em dash, the ellipsis and the
//! heredoc's indentation. A reworded refusal upstream shows up here as
//! a diff rather than as nothing.
//!
//! # No database, and that is a property rather than a convenience
//!
//! `resolve_message` is the **first** thing `CommitCommand.commit` does
//! and the first thing this port's `commit_tree` does, before the
//! workspace path is resolved and before any row is read. So a case
//! here is a function of argv alone: no tree, no clock, no fence, and
//! nothing that could write. Each side still gets its own throwaway
//! `TEMPLEDB_PATH`, because `templedb`'s startup opens the file it
//! names whether the command gets that far or not — measured, it leaves
//! a `-wal` and a `-shm` beside it — and the default is the live 820 MB
//! database.
//!
//! The slug and the directory are deliberately names that do not exist.
//! Every case either refuses in the message layer or refuses at the
//! next guard down, so no case can commit anything even if the subject
//! of this target were removed entirely.
//!
//! # One command, and the reason is upstream's order
//!
//! `commit <slug> <dir>` only. Upstream shares `resolve_message`
//! between that command and `vcs commit`, as this port shares
//! `resolve_commit_message` between `commit` and `vcs commit-staged` —
//! but the two differ in *where* the call sits. `VCSCommands.commit`
//! fuzzy-matches the project first and resolves the message second, so
//! `templedb vcs commit -p nosuch -m $'a\nb'` reports the project and
//! never reaches the guard; measured 2026-12-04. This port resolves the
//! message first in both commands, for the reason both call sites
//! state — `-F -` reads stdin, and a refusal on it must not leave a
//! connection waiting.
//!
//! That ordering difference is invisible on the contract (both sides
//! refuse something, exit 1, print nothing on stdout) and it is not
//! this step's subject, so it is recorded in the README rather than
//! changed here. What *is* checked is that the guard reaches the second
//! command at all: [`the_guard_reaches_vcs_commit_staged_too`], which
//! asks the port alone and so needs neither an interpreter nor a row.
//!
//! # The one-line guard needs a shell in between
//!
//! Step 93 ports `collapsed_expansion`, which reads the *parent's*
//! `-c` string and has no opinion unless the parent is a shell. The
//! parent of every case above is this test binary, so the table cannot
//! see it. [`every_shell_shape_agrees_with_pythons`] puts a real `bash
//! -c` in between and runs [`SHAPES`] through both binaries, and
//! [`the_detector_agrees_with_cpythons_over_a_generated_corpus`] asks
//! the reference's own functions about lines no shell was run on.
//!
//! # `#[ignore]`d, and run by `just message-oracle`
//!
//! The comparing tests need the installed `templedb` on PATH as the
//! reference implementation, which `cargo test` cannot promise and a
//! Nix sandbox does not have — step 60's reason, and the recipe is
//! enforced by `gate_counts.rs`'s
//! `every_ignored_test_target_is_run_by_a_gate_recipe`.

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// The port's binary, as cargo just built it. Never a path into
/// `target/release`, which can be a build from before the edit.
const RS: &str = env!("CARGO_BIN_EXE_templedb-rs");

/// Python's `logging` prefix: `'%(levelname)-8s %(message)s'` with
/// `ERROR` padded to eight columns, so five letters and four spaces.
///
/// Spelled out rather than matched loosely, because a loose match is
/// how a comparison stops comparing: `trim_start` would also eat the
/// four-space indentation of the heredoc block if the first line ever
/// moved, and the indentation is part of what this target checks.
const PY_PREFIX: &str = "ERROR    ";

/// This port's, from `main`'s `eprintln!("Error: {e:#}")`.
const RS_PREFIX: &str = "Error: ";

/// What the message layer did with the arguments.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// Refused *in* `resolve_message`, so the refusal text is the
    /// answer and both sides must agree on it after the two
    /// normalisations the module doc names.
    Refused,
    /// Accepted by the message layer, so the command ran on and refused
    /// at the next guard down — which is a different guard on each
    /// side and whose text is therefore *not* comparable. These cases
    /// carry the opposite assertion: neither side may have printed the
    /// multi-line refusal.
    ///
    /// They are the half that makes the table load-bearing. A port that
    /// refused a bare `\r`, or that stripped the trailing newline off
    /// `-m` the way the `-F` branch does, would pass every `Refused`
    /// row and fail here.
    PastTheGuard,
}

/// One invocation, and what the message layer should make of it.
struct Case {
    /// Also the scratch-root key, so it has to be unique — see
    /// [`the_case_names_are_distinct`].
    name: &'static str,
    about: &'static str,
    /// Everything after `commit`, built per case because two of them
    /// need a path inside the scratch root.
    args: Vec<String>,
    outcome: Outcome,
}

/// A slug and a workspace directory that do not exist.
///
/// Both sides refuse before either is read — upstream resolves the
/// message first and so does this port — but naming something real
/// would make that ordering claim the only thing standing between this
/// target and a write.
const SLUG: &str = "no-such-project-ever-61";
const DIR: &str = "/nonexistent/templedb-message-parity";

/// The table.
///
/// Fourteen cases over one function, which is the whole of what `-m`
/// and `-F` resolution is. Grouped by which branch of upstream's
/// `resolve_message` they land in, in that function's own order.
fn cases(body_file: &str, empty_file: &str) -> Vec<Case> {
    let case = |name, about, args: &[&str], outcome| Case {
        name,
        about,
        args: args.iter().map(|s| (*s).to_string()).collect(),
        outcome,
    };
    vec![
        // --- the both-flags refusal, which precedes the newline one ---
        //
        // First in upstream's order and therefore first here: a
        // multi-line `-m` passed *with* `-F` must report the pair and
        // not the newline. A port that checked the newline earlier
        // would still exit 1 and still print nothing on stdout, so
        // this row exists only because the text is compared.
        case(
            "both-flags-and-multiline",
            "-m with a newline AND -F: the pair wins",
            &["-m", "subject\nbody", "-F", body_file],
            Outcome::Refused,
        ),
        // --- the -F branch, which takes bodies and strips newlines ---
        case(
            "file-holds-a-body",
            "-F with a subject, a blank line and prose: accepted",
            &["-F", body_file],
            Outcome::PastTheGuard,
        ),
        case(
            "file-is-empty",
            "-F naming a file with no message",
            &["-F", empty_file],
            Outcome::Refused,
        ),
        // --- `if not inline`, which `-m ''` reaches ---
        //
        // The refusal is the *required* one and not the newline one,
        // which an empty string could not reach anyway. Here because
        // the text comparison can tell the two refusals apart where
        // the contract cannot.
        case(
            "inline-is-empty",
            "-m '' falls through to the required-message refusal",
            &["-m", ""],
            Outcome::Refused,
        ),
        case(
            "no-message-at-all",
            "neither -m nor -F",
            &[],
            Outcome::Refused,
        ),
        // --- the guard: `'\n' in inline` ---
        case(
            "subject-blank-body",
            "the shape every real commit message has",
            &["-m", "subject line\n\nBody prose with `backticks`.\n"],
            Outcome::Refused,
        ),
        case(
            "subject-then-body",
            "two lines, no blank between them",
            &["-m", "subject\nbody"],
            Outcome::Refused,
        ),
        // The sharp one. One line of text plus a trailing newline,
        // which is what `$(…)` and a heredoc both produce and what the
        // `-F` branch strips. Upstream does NOT strip it on this
        // branch, so the message is refused; a port that shared one
        // `trim_end_matches` between the branches commits it.
        case(
            "trailing-newline-only",
            "-m $'subject\\n': one line, refused anyway",
            &["-m", "subject\n"],
            Outcome::Refused,
        ),
        case(
            "leading-newline-only",
            "the other end of the same rule",
            &["-m", "\nsubject"],
            Outcome::Refused,
        ),
        // A newline alone is a non-empty string, so `if not inline` is
        // false and the newline guard is what answers. Two refusals one
        // branch apart, and the only thing that distinguishes them is
        // the text.
        case(
            "inline-is-one-newline",
            "-m $'\\n' is not empty, so the newline guard answers",
            &["-m", "\n"],
            Outcome::Refused,
        ),
        case(
            "crlf",
            "a Windows line ending contains \\n, so it is refused",
            &["-m", "subject\r\nbody"],
            Outcome::Refused,
        ),
        // --- past the guard ---
        //
        // A bare CR is NOT a newline to this test, on either side. 0 of
        // 2,088 live messages are shaped this way, so the branch has no
        // live instance and the row is here to stop a tidy-up from
        // inventing a third behaviour.
        case(
            "cr-without-lf",
            "a bare \\r is not refused by either side",
            &["-m", "subject\rcontinued"],
            Outcome::PastTheGuard,
        ),
        case(
            "one-line-subject",
            "the form -m is for",
            &["-m", "a one-line subject"],
            Outcome::PastTheGuard,
        ),
        // Backticks that SURVIVED into argv. Upstream's own argument is
        // that such a span was never substituted — it was single-quoted
        // or escaped — so it is already safe, and `collapsed_expansion`
        // is about the spans that vanished. It agrees here for a second
        // reason as well, and the reason is worth stating because it is
        // why this row is honest rather than lucky: upstream's detector
        // reads `/proc/<ppid>/cmdline` and returns None unless the
        // parent's argv[0] is a shell. The parent here is a Rust test
        // binary, so Python degrades to no protection — which is the
        // documented degradation and not a port-side absence.
        case(
            "one-line-with-live-backticks",
            "backticks that reached argv are already the safe spelling",
            &["-m", "bumped `file set` to the new path"],
            Outcome::PastTheGuard,
        ),
    ]
}

/// A directory this arm owns, wiped first.
///
/// Keyed on the pid *and* the arm *and* the case, which is step 57's
/// lesson and step 60's reproduction of it: two tests building the same
/// case name into one root put each other's `remove_dir_all` inside the
/// other's work. `templedb-db`'s `scratch` registry would enforce this
/// and is `pub(crate)`, so the premise is asserted here instead by
/// [`the_case_names_are_distinct`]. See `scratch_check.rs`'s `EXEMPT`.
fn root(arm: &str, case: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("tdb-msg-{}-{arm}-{case}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("the scratch root");
    path
}

/// `(exit code, stdout, stderr)` from one binary over one case.
///
/// `TEMPLEDB_PATH` names a file inside this arm's root rather than
/// being left to default, because `templedb`'s startup opens whatever
/// it resolves — and unset, that is the live database. `TEMPLEDB_URL`
/// is cleared for the reason `staged_parity` clears it: this port
/// prefers the URL when both are present, so a developer with a mirror
/// exported would otherwise have the port reading Postgres.
///
/// `TEMPLEDB_LOG_LEVEL` is cleared and not set, which is the one
/// environment variable this target's *comparison* depends on: at
/// `DEBUG`, Python's console format becomes
/// `'%(asctime)s [%(levelname)-8s] %(name)s:%(lineno)d - %(message)s'`
/// and [`PY_PREFIX`] stops being the prefix. Clearing it takes the
/// default, which is `INFO`.
///
/// `TEMPLEDB_RS_ALLOW_WRITES` is *not* set, and that is deliberate
/// rather than an oversight. Every case refuses, so the opt-in is never
/// reached by a case that should be accepted — and leaving it off means
/// this target cannot write even if a guard is removed.
fn run(bin: &str, arm: &str, case: &Case) -> (Option<i32>, String, String) {
    let dir = root(arm, case.name);
    let output = Command::new(bin)
        .arg("commit")
        .arg(SLUG)
        .arg(DIR)
        .args(&case.args)
        .env("TEMPLEDB_PATH", dir.join("empty.sqlite"))
        .env_remove("TEMPLEDB_URL")
        .env_remove("TEMPLEDB_WRITE_URL")
        .env_remove("TEMPLEDB_RS_ALLOW_WRITES")
        .env_remove("TEMPLEDB_LOG_LEVEL")
        .env_remove("TEMPLEDB_SESSION_ID")
        .env_remove("TEMPLEDB_SESSION")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {bin}: {e}"));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// The refusal text, with the implementation's level prefix removed.
///
/// `None` when stderr does not begin with the expected prefix, which
/// means the run refused somewhere else — a case that was supposed to
/// refuse in the message layer and did not. Reported as a failure by
/// the caller rather than papered over, because a comparison of two
/// `None`s would agree.
///
/// Only the FIRST line carries a prefix: `logging` formats one record
/// and writes it whole, so the embedded newlines arrive raw on both
/// sides.
fn refusal(stderr: &str, prefix: &str) -> Option<String> {
    stderr.strip_prefix(prefix).map(|rest| rest.to_string())
}

/// The file bodies the two `-F` cases need.
fn write_fixtures(arm: &str) -> (String, String) {
    let dir = root(arm, "fixtures");
    let body = dir.join("body.txt");
    let empty = dir.join("empty.txt");
    // A real body: subject, blank line, prose with the characters a
    // shell would have eaten. The `-F` branch is what this is for, and
    // the branch rstrips the trailing newline, so the file has one.
    std::fs::write(
        &body,
        "subject line\n\nBody prose, with `backticks`, $vars and ! all safe.\n",
    )
    .expect("the body fixture");
    std::fs::write(&empty, "\n\n").expect("the empty fixture");
    (
        body.to_string_lossy().into_owned(),
        empty.to_string_lossy().into_owned(),
    )
}

/// The one sentence this step ported, as Python spells it.
///
/// Used by the `PastTheGuard` rows to assert the guard did *not* fire,
/// and by the premise test to assert the reference implementation still
/// has it. Deliberately the shared substring of both sides' wording,
/// so it matches whichever implementation printed it.
const GUARD_SENTENCE: &str = "multi-line message must come from a file, not -m.";

/// Every case's stdout, exit code and refusal text.
///
/// One test over the whole table rather than one per case, for
/// `staged_parity`'s reason: the useful failure message is "which of
/// the fourteen branches moved", and it reports every mismatch before
/// failing so a reworded refusal is diagnosed in one run.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn every_message_form_agrees_with_pythons() {
    let (body, empty) = write_fixtures("bytes");
    let cases = cases(&body, &empty);
    let mut failures = Vec::new();
    let mut texts_compared = 0usize;
    // Emitted at the end rather than written in a comment, for the
    // reason the sweep gives about its own row count: a figure in prose
    // is a claim nothing can check, and this one is a property of
    // upstream's wording rather than of anything in this tree.
    let mut bytes_compared = 0usize;

    for case in &cases {
        let (py_code, py_out, py_err) = run("templedb", "bytes-py", case);
        let (rs_code, rs_out, rs_err) = run(RS, "bytes-rs", case);

        // The contract first, which is what the sweep would compare.
        if py_out != rs_out || py_code != rs_code {
            failures.push(format!(
                "case {} ({}): the CONTRACT differs\n  exit: python {py_code:?}, \
                 port {rs_code:?}\n--- python stdout\n{py_out}--- port stdout\n{rs_out}",
                case.name, case.about
            ));
            continue;
        }

        match case.outcome {
            Outcome::Refused => {
                let (Some(py_text), Some(rs_text)) =
                    (refusal(&py_err, PY_PREFIX), refusal(&rs_err, RS_PREFIX))
                else {
                    failures.push(format!(
                        "case {} ({}): one side did not refuse in the message layer, so \
                         there is no text to compare — a run whose stderr does not start \
                         with its own level prefix refused somewhere further down.\n\
                         --- python stderr\n{py_err}--- port stderr\n{rs_err}",
                        case.name, case.about
                    ));
                    continue;
                };
                // The documented one-character divergence, and nothing
                // else. Compared from the second character on, so a
                // reworded sentence is a diff.
                let py_tail: String = py_text.chars().skip(1).collect();
                let rs_tail: String = rs_text.chars().skip(1).collect();
                texts_compared += 1;
                bytes_compared = bytes_compared.max(py_tail.len());
                if py_tail != rs_tail {
                    failures.push(format!(
                        "case {} ({}): the refusal TEXT differs after the first \
                         character\n--- python\n{py_text}\n--- port\n{rs_text}",
                        case.name, case.about
                    ));
                }
            }
            Outcome::PastTheGuard => {
                // The assertion that makes an accepted case mean
                // something: the message layer let it through on BOTH
                // sides. Without this, a port that refused every `-m`
                // would pass the table, because every refusal below the
                // message layer is also exit 1 with empty stdout.
                for (side, err) in [("python", &py_err), ("port", &rs_err)] {
                    if err.contains(GUARD_SENTENCE) {
                        failures.push(format!(
                            "case {} ({}): {side} refused this with the multi-line \
                             guard and should have accepted it\n{err}",
                            case.name, case.about
                        ));
                    }
                }
            }
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} message forms disagree with the reference implementation:\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );
    // Printed, not written in a comment: a count in prose is a claim
    // nothing checks, and this one is a function of the table.
    eprintln!(
        "message: {} invocations over {} cases, contract identical; \
         {texts_compared} refusal texts identical after the two normalisations, \
         the longest {bytes_compared} bytes",
        cases.len() * 2,
        cases.len()
    );
}

/// The reference implementation still refuses a multi-line `-m`.
///
/// The premise, and it is not hypothetical. This whole target would
/// agree about nothing against a `templedb` from before 2026-11-11:
/// every `Refused` row would land in the `PastTheGuard` shape on the
/// Python side, the contract would still match — exit 1, empty stdout,
/// because the next refusal down is also exit 1 with empty stdout — and
/// the only thing that would fail is the prefix lookup, which reads
/// like a harness bug rather than like a missing subject.
///
/// So this asserts the sentence is there, in the reference
/// implementation, for the exact input the port now refuses. It is
/// `staged_parity`'s `the_oracle_resolves_the_staged_content_and_not_
/// the_current_row` with a different subject: guard the premise, not
/// the port.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn the_reference_implementation_refuses_a_multi_line_inline_message() {
    let (body, empty) = write_fixtures("premise");
    let cases = cases(&body, &empty);
    let case = cases
        .iter()
        .find(|c| c.name == "subject-blank-body")
        .expect("the subject-blank-body case");
    let (code, out, err) = run("templedb", "premise", case);
    assert_eq!(
        code,
        Some(1),
        "the reference implementation exited {code:?}"
    );
    assert!(out.is_empty(), "stdout was not empty: {out}");
    assert!(
        err.contains(GUARD_SENTENCE),
        "the reference implementation did NOT refuse a multi-line -m, so this target \
         is measuring nothing: every case would agree by both sides falling through. \
         Either PATH holds a `templedb` from before 2026-11-11 or the guard was \
         removed upstream. stderr was:\n{err}"
    );
    // And the heredoc recipe, which is the half of the refusal a reader
    // acts on. Asserted separately because the sentence above could
    // survive a rewrite that dropped the rest.
    assert!(
        err.contains("<<'EOF'") && err.contains("-F /tmp/msg.txt"),
        "the reference implementation's refusal no longer carries the heredoc recipe, \
         so the 603 bytes this target byte-diffs have been reworded:\n{err}"
    );
}

/// The divergence is exactly one character, and it is the first one.
///
/// [`every_message_form_agrees_with_pythons`] compares from the second
/// character on, which would also pass if the two sides disagreed about
/// the first. This pins what that skip is hiding, so the divergence
/// stays a documented one rather than becoming a blind spot — the
/// README's own rule about the one outcome this project treats as a
/// defect.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn the_divergence_is_one_character() {
    let (body, empty) = write_fixtures("onechar");
    let cases = cases(&body, &empty);
    let case = cases
        .iter()
        .find(|c| c.name == "subject-then-body")
        .expect("the subject-then-body case");
    let (_, _, py_err) = run("templedb", "onechar-py", case);
    let (_, _, rs_err) = run(RS, "onechar-rs", case);
    let py = refusal(&py_err, PY_PREFIX).expect("python's level prefix");
    let rs = refusal(&rs_err, RS_PREFIX).expect("the port's level prefix");
    assert_eq!(
        (py.chars().next(), rs.chars().next()),
        (Some('A'), Some('a')),
        "the first characters are no longer `A` and `a`. If upstream reworded the \
         opening, re-aim this test and the skip in \
         `every_message_form_agrees_with_pythons` together — the skip exists only \
         because of this pair.\n--- python\n{py}\n--- port\n{rs}"
    );
}

/// The guard reaches `vcs commit-staged` as well.
///
/// Upstream shares `resolve_message` between its two commit commands
/// and this port shares `resolve_commit_message`, so the sharing is the
/// thing to check rather than the text a second time. Asked of the port
/// alone, which is what makes it hermetic: `vcs commit-staged` is a
/// name only this port has, so there is no reference side at all.
///
/// # It needs an empty database, and `commit` does not
///
/// Measured on the first run of this test, which failed with `no
/// database at …`. `Command::Commit` is dispatched *before* `run`
/// opens the read store — its own arm says why, and the message is
/// therefore the first thing it resolves — but `vcs commit-staged`
/// falls through the `match` below that `open_ro`, so the read store is
/// opened before its arm is entered and before its message is touched.
///
/// The two commit commands in this port therefore reach the message
/// layer at two different points, which is a second ordering
/// difference on top of the one the module doc records against
/// upstream. Both are confined to stderr — the refusal that wins is
/// still a refusal, still exit 1, still nothing on stdout — so neither
/// is a contract divergence, and neither is this step's subject. A
/// zero-byte file is a valid empty SQLite database, so one `File::
/// create` is the whole cost of working around it here rather than
/// reordering a command this item did not come to change.
///
/// Not `#[ignore]`d, deliberately, and for the reason `staged_parity`'s
/// third test is not: a guard that stopped reaching one of its two
/// callers should fail in the gate that needs nothing.
#[test]
fn the_guard_reaches_vcs_commit_staged_too() {
    let dir = root("staged", "reaches");
    std::fs::File::create(dir.join("empty.sqlite")).expect("an empty SQLite database");
    let output = Command::new(RS)
        .args(["vcs", "commit-staged", SLUG, "-m", "subject\nbody"])
        .env("TEMPLEDB_PATH", dir.join("empty.sqlite"))
        .env_remove("TEMPLEDB_URL")
        .env_remove("TEMPLEDB_WRITE_URL")
        .env_remove("TEMPLEDB_RS_ALLOW_WRITES")
        .stdin(Stdio::null())
        .output()
        .expect("cannot run the port's binary");
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "exit code");
    assert!(
        output.stdout.is_empty(),
        "stdout was not empty: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        err.contains(GUARD_SENTENCE),
        "`vcs commit-staged` did not refuse a multi-line -m. Both commit commands \
         resolve their message through one function and this is the one that checks \
         the second caller still does; the refusal it printed instead was:\n{err}"
    );
}

/// No two cases share a scratch root.
///
/// `cargo test`'s threads share a pid, so two cases named the same would
/// build into one directory and each would delete the other's. That race
/// reproduced 5 times out of 5 in step 57 and again on the first run of
/// step 60's target, showing two unrelated faces — `table projects
/// already exists` and SQLite's `disk I/O error` — neither of which
/// names the cause. The registry step 58 added for it is `pub(crate)` in
/// `templedb-db` and out of reach here, so the premise is checked
/// directly.
///
/// Hermetic, like the test above and for the same reason.
#[test]
fn the_case_names_are_distinct() {
    let cases = cases("/dev/null", "/dev/null");
    let mut names: Vec<&str> = cases.iter().map(|c| c.name).collect();
    let before = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names.len(),
        before,
        "two cases share a name and so would share a scratch root: {names:?}"
    );
    assert!(before >= 12, "the case table shrank to {before} rows");
    // `fixtures` is a root as well, built by `write_fixtures`, and a
    // case of that name would collide with it.
    assert!(
        !names.contains(&"fixtures"),
        "a case named `fixtures` collides with the root `write_fixtures` builds"
    );
}

/// The one-line guard's own sentence, less the first character.
const LOSS_SENTENCE: &str = "he shell deleted part of this message before it got here.";

/// One `bash -c` string, and whether the guard sees the loss in it.
///
/// `{T}` stands for `<binary> commit <slug> <dir>`.
struct Shape {
    about: &'static str,
    line: &'static str,
    caught: bool,
}

const fn shape(about: &'static str, line: &'static str, caught: bool) -> Shape {
    Shape {
        about,
        line,
        caught,
    }
}

/// Down to the apostrophe every line loses its spans to the shell, so a
/// `false` there is a miss: upstream's, reproduced. Below it are the
/// lines upstream means to let through, and one for the order of the two
/// guards.
///
/// Four causes. Bash `exec`s the last command of a `-c` string rather
/// than forking, so it is no longer the parent. `shlex` takes `;` and
/// `)` for ordinary characters and glues them to the argument. And a
/// joined `-m"…"` or `--message=…` is not a flag token of its own. And an
/// apostrophe in a comment leaves the whole line unreadable to `shlex`.
const SHAPES: &[Shape] = &[
    shape(
        "followed by a command",
        "{T} -m \"fix `true` now\" && true",
        true,
    ),
    shape(
        "a spaced semicolon",
        "{T} -m \"fix `true` now\" ; exit $?",
        true,
    ),
    shape("a second line", "{T} -m \"fix `true` now\"\ntrue", true),
    shape("in a pipeline", "{T} -m \"fix `true` now\" | cat", true),
    shape("$( )", "{T} --message \"fix $(true) now\" && true", true),
    shape(
        "an unset variable",
        "{T} -m \"to $TDB_UNSET_93 now\" && true",
        true,
    ),
    shape(
        "an unset ${ }",
        "{T} -m \"to ${TDB_UNSET_93} now\" && true",
        true,
    ),
    shape(
        "the whole message but a word",
        "{T} -m \"`true` $(true)x\" && true",
        true,
    ),
    shape(
        "eval, one level down",
        "eval '{T} -m \"fix `true` now\"' ; true",
        true,
    ),
    shape(
        "two shells down",
        "bash -c '{T} -m \"fix `true` now\"; true' ; true",
        false,
    ),
    shape(
        "a wrapper that execs",
        "bash -c '{T} -m \"fix `true` now\"' ; true",
        true,
    ),
    shape(
        "alone, so bash execs it",
        "{T} -m \"fix `true` now\"",
        false,
    ),
    shape(
        "last, so bash execs it",
        "cd / && {T} -m \"fix `true` now\"",
        false,
    ),
    shape(
        "a glued semicolon",
        "{T} -m \"fix `true` now\"; exit $?",
        false,
    ),
    shape(
        "a glued parenthesis",
        "({T} -m \"fix `true` now\"); true",
        false,
    ),
    shape("joined to -m", "{T} -m\"fix `true` now\" && true", false),
    shape(
        "joined to --message",
        "{T} --message=\"fix `true` now\" && true",
        false,
    ),
    shape(
        "an apostrophe elsewhere",
        "{T} -m \"fix `true` now\" && true # it's",
        false,
    ),
    shape(
        "one span of two gave text",
        "{T} -m \"a `true` $(echo b)\" && true",
        false,
    ),
    shape(
        "gave text",
        "{T} -m \"bump to $(echo a1b2)\" && true",
        false,
    ),
    shape("single-quoted", "{T} -m 'fix `true` now' && true", false),
    shape("escaped", "{T} -m \"fix \\`true\\` now\" && true", false),
    shape(
        "a clean sibling vouches",
        "true -m \"x `true`\"; {T} -m \"x \" && true",
        false,
    ),
    shape(
        "a newline as well, and the newline guard is first",
        "{T} -m \"a\nb `true`\" && true",
        false,
    ),
];

/// `(exit code, stdout, stderr)` from one shape through a real shell.
fn run_shape(bin: &str, arm: &str, at: usize) -> (Option<i32>, String, String) {
    let dir = root(arm, &format!("shape-{at}"));
    let line = SHAPES[at]
        .line
        .replace("{T}", &format!("{bin} commit {SLUG} {DIR}"));
    let output = Command::new("bash")
        .args(["-c", &line])
        .env("TEMPLEDB_PATH", dir.join("empty.sqlite"))
        .env_remove("BASH_ENV")
        .env_remove("TDB_UNSET_93")
        .env_remove("TEMPLEDB_URL")
        .env_remove("TEMPLEDB_WRITE_URL")
        .env_remove("TEMPLEDB_RS_ALLOW_WRITES")
        .env_remove("TEMPLEDB_LOG_LEVEL")
        .env_remove("TEMPLEDB_SESSION_ID")
        .env_remove("TEMPLEDB_SESSION")
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("cannot run bash: {e}"));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Each shape through both binaries, under a shell that really expanded
/// it: the contract, whether the guard fired, and the refusal's text.
///
/// `caught` is asserted of both sides rather than only compared, so a
/// shell that stopped `exec`ing its last command, or a parent that was
/// never a shell, is a failure here and not two sides agreeing.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn every_shell_shape_agrees_with_pythons() {
    // Four at a time: a reference start is over a second.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(shape) = SHAPES.get(at) else { break };
                let (py_code, py_out, py_err) = run_shape("templedb", "shape-py", at);
                let (rs_code, rs_out, rs_err) = run_shape(RS, "shape-rs", at);
                let text = |err: &str, prefix| {
                    refusal(err, prefix)
                        .map(|t| t.chars().skip(1).collect::<String>())
                        .filter(|t| t.starts_with(LOSS_SENTENCE))
                };
                let py = text(&py_err, PY_PREFIX);
                let rs = text(&rs_err, RS_PREFIX);
                if (py_code, &py_out) != (rs_code, &rs_out)
                    || py != rs
                    || py.is_some() != shape.caught
                {
                    failures.lock().unwrap().push(format!(
                        "{} ({}): wanted caught={}\n--- python {py_code:?}\n{py_out}{py_err}\
                         --- port {rs_code:?}\n{rs_out}{rs_err}",
                        shape.about, shape.line, shape.caught
                    ));
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(
        failures.is_empty(),
        "{} of {} shell shapes disagree:\n\n{}",
        failures.len(),
        SHAPES.len(),
        failures.join("\n\n")
    );
    eprintln!(
        "message: {} shell shapes agree, {} of them refused",
        SHAPES.len(),
        SHAPES.iter().filter(|s| s.caught).count()
    );
}

/// The one-line guard reaches `vcs commit-staged` as well, through a
/// real shell and with no reference side. Not `#[ignore]`d, for
/// [`the_guard_reaches_vcs_commit_staged_too`]'s reason.
#[test]
fn the_one_line_guard_reaches_both_commit_commands() {
    let dir = root("staged", "one-line");
    std::fs::File::create(dir.join("empty.sqlite")).expect("an empty SQLite database");
    for command in [
        format!("commit {SLUG} {DIR}"),
        format!("vcs commit-staged {SLUG}"),
    ] {
        let line = format!("{RS} {command} -m \"fix $(true) now\" ; exit $?");
        let output = Command::new("bash")
            .args(["-c", &line])
            .env("TEMPLEDB_PATH", dir.join("empty.sqlite"))
            .env_remove("BASH_ENV")
            .env_remove("TEMPLEDB_URL")
            .env_remove("TEMPLEDB_WRITE_URL")
            .env_remove("TEMPLEDB_RS_ALLOW_WRITES")
            .stdin(Stdio::null())
            .output()
            .expect("cannot run bash");
        let err = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{command}: {err}");
        assert!(output.stdout.is_empty(), "{command}: stdout was not empty");
        assert!(
            err.contains(LOSS_SENTENCE)
                && err.contains("you wrote:  -m \"fix $(true) now\"")
                && err.contains("I received: \"fix  now\""),
            "{command} did not refuse the loss:\n{err}"
        );
    }
}

/// The reference's interpreter and `PYTHONPATH`, out of its launcher.
/// Copied per target, for the reason `roster_parity.rs` gives.
fn reference_runtime() -> (String, String) {
    let which = Command::new("sh")
        .args(["-c", "command -v templedb"])
        .output()
        .expect("sh must be available");
    assert!(which.status.success(), "`templedb` must be on PATH");
    let launcher = String::from_utf8(which.stdout).unwrap().trim().to_string();
    let script = std::fs::read_to_string(&launcher)
        .unwrap_or_else(|e| panic!("cannot read the templedb launcher at {launcher}: {e}"));
    let after = |prefix: &str| {
        script
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap_or_else(|| panic!("no `{prefix}` line in {launcher}; its shape has changed"))
    };
    (
        after("exec \"").split('"').next().unwrap().to_string(),
        after("export PYTHONPATH=")
            .trim_matches(['\'', '"'])
            .to_string(),
    )
}

/// Answers `<shlex.split> <collapsed_expansion>` per line of
/// `<inline> <raw>`. Everything is hex, so no quoting is in play.
const PY_DETECTOR: &str = r#"
import shlex, sys
from cli.commit_message import collapsed_expansion
h = lambda s: 'x' + s.encode().hex()
for line in sys.stdin:
    inline, raw = (bytes.fromhex(f[1:]).decode() for f in line.split())
    try:
        tokens = ','.join(map(h, shlex.split(raw)))
    except ValueError:
        tokens = '!'
    lost = collapsed_expansion(inline, raw)
    print(tokens + ' ' + ('-' if lost is None else h(lost)))
"#;

fn hex(s: &str) -> String {
    s.bytes().fold(String::from("x"), |mut out, b| {
        out.push_str(&format!("{b:02x}"));
        out
    })
}

/// Command lines a shell could have been given, each with a message that
/// could have arrived from it. Seeded, so a failure reproduces.
///
/// The arrived text is assembled beside the written one rather than by
/// running a shell, because the question is what the detector says about
/// a pair. A tenth of the lines are character noise, for `shlex`.
fn corpus(n: usize) -> Vec<(String, String)> {
    let mut seed = 0x9393_9393_u64;
    let mut below = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n
    };
    // What is written, and what it becomes when nothing is produced.
    let pieces = [
        ("fix ", "fix "),
        ("é–now", "é–now"),
        (" ", " "),
        ("use -m here", "use -m here"),
        ("`vcs commit`", ""),
        ("$(git x)", ""),
        ("$( $(a) )", ""),
        ("${X:-}", ""),
        ("$HOST", ""),
        ("$1", ""),
        ("$", "$"),
        ("\\`x\\`", "`x`"),
        ("\\$Y", "$Y"),
        ("\\\"q\\\"", "\"q\""),
        ("it's", "it's"),
        ("\\\\", "\\"),
    ];
    let noise = [
        "'", "\"", "\\", " ", "\n", "\t", "\r", "a", "-m ", "`", "$b", ";", "#", "é", "\u{a0}",
    ];
    // The one line written by hand: an escaped sibling vouching for the
    // rest, which the generator does not reach.
    let escaped_sibling = (
        "a $1".to_string(),
        r#"t -m "a $1`x`" && t -m "a \$1""#.to_string(),
    );
    std::iter::once(escaped_sibling)
        .chain((1..n).map(|_| {
            if below(10) == 0 {
                let raw = (0..below(14)).map(|_| noise[below(noise.len())]).collect();
                return (["a", " ", "b"][below(3)].to_string(), raw);
            }
            let mut raw = String::new();
            let mut inline = String::new();
            for _ in 0..=below(3) {
                raw.push_str(["cd /x && ", "", "true; ", "x -m 'other' ; "][below(4)]);
                raw.push_str("t c p");
                raw.push_str([" -m ", " --message ", " -m ", " -m", " --message=", " "][below(6)]);
                let (mut written, mut arrived) = (String::new(), String::new());
                for _ in 0..=below(4) {
                    let (w, a) = pieces[below(pieces.len())];
                    written.push_str(w);
                    arrived.push_str(a);
                    if a.is_empty() && below(6) == 0 {
                        arrived.push_str("out");
                    }
                }
                match below(5) {
                    0 => {
                        raw.push_str(&format!("'{written}'"));
                        arrived = written;
                    }
                    _ => raw.push_str(&format!("\"{written}\"")),
                }
                inline = arrived;
                raw.push_str(["", " ", ";", " ; ", " && "][below(5)]);
            }
            for _ in 0..below(6).saturating_sub(1) {
                raw = match below(2) {
                    0 => format!("eval '{}'", raw.replace('\'', "'\\''")),
                    _ => {
                        let escaped = raw.replace('\\', "\\\\").replace('"', "\\\"");
                        format!("bash -c \"{escaped}\"")
                    }
                };
            }
            (inline, raw)
        }))
        .collect()
}

/// `shlex_split` and `collapsed_expansion` against CPython's `shlex` and
/// the reference's own function, over [`corpus`].
///
/// The shapes above can only show a disagreement a shell produced. This
/// one compares the pure half on lines chosen for the splitter: glued
/// quotes, stray backslashes, unterminated strings, nesting past the
/// depth bound.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn the_detector_agrees_with_cpythons_over_a_generated_corpus() {
    use std::io::Write;
    let corpus = corpus(20_000);
    let input: String = corpus
        .iter()
        .map(|(inline, raw)| format!("{} {}\n", hex(inline), hex(raw)))
        .collect();
    let (interpreter, pythonpath) = reference_runtime();
    let mut child = Command::new(&interpreter)
        .args(["-c", PY_DETECTOR])
        .env("PYTHONPATH", pythonpath)
        .env("TEMPLEDB_PATH", root("corpus", "db").join("empty.sqlite"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {interpreter}: {e}"));
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap().expect("writing the corpus");
    assert!(output.status.success(), "the reference failed");
    let answers = String::from_utf8(output.stdout).unwrap();
    assert_eq!(answers.lines().count(), corpus.len(), "one answer a line");

    let (mut lost, mut unreadable, mut differ) = (0usize, 0usize, Vec::new());
    for ((inline, raw), want) in corpus.iter().zip(answers.lines()) {
        let tokens = templedb_db::shlex_split(raw).map_or("!".to_string(), |tokens| {
            tokens.iter().map(|t| hex(t)).collect::<Vec<_>>().join(",")
        });
        let found = templedb_db::collapsed_expansion(inline, Some(raw));
        let got = format!("{tokens} {}", found.as_deref().map_or("-".into(), hex));
        lost += usize::from(!want.ends_with(" -"));
        unreadable += usize::from(want.starts_with('!'));
        if got != want {
            differ.push(format!(
                "{inline:?} from {raw:?}\n  python {want}\n  port   {got}"
            ));
        }
    }
    assert!(
        differ.is_empty(),
        "{} of {} disagree, the first:\n{}",
        differ.len(),
        corpus.len(),
        differ[0]
    );
    // The reference's own counts, so the corpus is known to reach both
    // answers and the splitter's refusal.
    assert!(lost > 500 && unreadable > 1_000, "{lost} {unreadable}");
    eprintln!(
        "message: {} generated lines agree; the reference finds a loss in {lost} \
         and cannot read {unreadable}",
        corpus.len()
    );
}
