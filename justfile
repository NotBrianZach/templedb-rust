# Checks for templedb-rust.
#
# The point of this file is `just check`, which is the full gate:
# formatting, lints, the hermetic tests and then the all-command parity
# sweep. Before it existed, the sweep was a script nothing ran — it was
# written on 2026-10-14 after an audit found three commands that had
# silently drifted behind Python, and a check that only runs when
# someone remembers it is the same failure mode one layer up.
#
# `fmt` and `clippy` are here for exactly that reason and arrived late,
# on 2026-11-17: the README had claimed both clean in four step entries
# while nothing in the gate ran either.
#
# The split between `just` and `nix flake check` follows what needs the
# live database. `nix flake check` builds in a sandbox and can run the
# unit tests and the difflib oracle; it cannot run the sweep, which
# needs the real SQLite file and the Python `templedb` on PATH. So the
# sweep lives here and only here.
#
# Note on layout: a comment block directly above a recipe becomes its
# `just --list` description, so the long explanations sit above a blank
# line and only the one-liners touch the recipe.
#
# The sweep is invoked as `bash scripts/...` rather than executed
# directly. TempleDB's content store does not carry the execute bit, so
# a fresh `templedb edit` workspace — which is where this file runs —
# has the script at 644 and the shebang is unreachable: a plain
# `scripts/parity-sweep.sh` fails with "Permission denied". `publish`
# restores the bit from git's index in the canonical checkout, which is
# read-only and not where the sweep gets run. `chmod +x` here works
# until the next materialise.

# Hermetic tests, then the sweep against Python.
default: check

# Once the front door is installed as `templedb`, this is what keeps the
# checks below comparing the port with Python and not with itself.
export TEMPLEDB_NO_RUST := "1"

# Formatting and lints, which this project claimed for twelve days and
# did not check. `cargo fmt --all --check` left two hunks unformatted in
# files.rs from 2026-11-05 to 2026-11-17 while four README step entries
# said "fmt and clippy clean", and the reason is the one the sweep's own
# comment above gives: a check that only runs when someone remembers it
# is not a check. Both are in `check` now, first, because fmt needs no
# build and clippy's is incremental.
#
# They are separate recipes rather than one so that a failure names
# which of the two it was, and `just fmt` is here because the fix for a
# failing `fmt-check` should not have to be looked up.

# Is the tree formatted? Fails without changing anything.
fmt-check:
    cargo fmt --all --check

# Format the tree in place.
fmt:
    cargo fmt --all

# Clippy over tests and benches too, warnings fatal.
lint:
    cargo clippy --all-targets -- -D warnings

# Unit tests: everything needing no database and no interpreter.
#
# Includes the two self-checks, which need neither but do read files
# outside the crate: tests/sweep_coverage.rs parses the sweep script and
# tests/gate_counts.rs parses README.md. Both find the repository root
# from CARGO_MANIFEST_DIR, so they work from any directory and inside
# the nix sandbox.
test:
    cargo test --workspace

# Every schema this port writes by hand, against the live one, column by
# column. `#[ignore]`d in `cargo test` because it needs the live SQLite
# file as its reference *schema* rather than as data, which is a reason
# no other `#[ignore]` in this tree has.
#
# This recipe is the half of step 51 that the first draft of step 51 left
# out, and it is recorded rather than quietly added because the omission
# is the exact failure the header comment of this file is about. The
# check was written, documented in three places and wired into nothing:
# `cargo test` skips an `#[ignore]`, `just check` did not name it, and
# `nix flake check` has no live database to run it against. So the one
# assertion the step existed for was the one thing no gate made.
#
# It runs BEFORE `oracle`, and the reason is substance rather than the
# 0.15 s. `tree_parity`'s four generated databases are built from the
# schemas this checks, so a wrong column there makes CPython answer
# about a table upstream does not have and the oracle then reports this
# port's faithful reproduction as the divergence. A finding has to
# arrive before the check it would mislead, not after it.
#
# No `cd` into the crate, unlike `oracle`: this target resolves both
# sides absolutely — the source walk from CARGO_MANIFEST_DIR, the
# database from `db_path()` — so it is the same check from any
# directory, and `-p` is what makes `--test` unambiguous in a workspace.
#
# It prints the two figures it compared, for the reason the sweep does
# and `oracle` no longer tries to: a count written in a comment here is
# a claim nothing can check, and a count the recipe emits is the one
# that cannot be stale.

# Hand-written schemas vs the live one, column by column (needs the live DB).
schema-check:
    cargo test -p templedb-db --test schema_subset -- --ignored --nocapture

# The CPython oracles. Four of them now:
#
#   difflib_parity  ~700 generated cases, repeated-block tie-breaks and
#                   this repository's own source, through both the
#                   unified and context renderers.
#   clock_parity    2,000 timestamp pairs through SQLite's julianday and
#                   Python's _age_hint, half of them landing on an exact
#                   truncation boundary.
#   classify_parity 24,757 generated paths through `classify_path` and
#                   `is_ignored_path`, plus both table lengths.
#   tree_parity     every tree TempleDB owns, through
#                   `FileScanner.scan_directory` -- the membership rule
#                   and, since step 39, the whole `ScannedFile` record.
#                   Plus the three tables the membership rule is a
#                   function of, 5,610 generated cases through
#                   `extract_component_name` and `count_lines`, and
#                   every one of the 1,112,064 code points through
#                   Python's `\w` and `\s`.
#
#                   Since step 41 it also drives a second Python
#                   module, `importer.content`: every member of every
#                   tree plus 1,003 generated cases through
#                   `ContentStore.read_file_content`, its
#                   `BINARY_EXTENSIONS` table, and the code points
#                   `str.lower()` folds into ASCII. Same file because
#                   the content record is taken over the member list
#                   the scan returns, so the two share a fence.
#
#                   And since step 42 a third, `cli.commands.commit`:
#                   `_scan_changes` over every (project, tree) pair the
#                   `checkouts` table names, plus one crossed pair per
#                   project. It is the one oracle here that needs the
#                   live DATABASE as well as the live trees, and so the
#                   one that fences both -- a tree digest per root and a
#                   fingerprint of every row the answer reads.
#
#                   This list stopped at the third module for four
#                   steps while the target grew two more --
#                   `repositories.checkout_repository` (steps 43/44)
#                   and `services.system_service` (steps 46/47) -- so
#                   read the README's *Layout* for the current set
#                   rather than this comment, which is prose nothing
#                   counts. Step 57 added the fifth,
#                   `importer.WorkingStateDetector`: fifteen generated
#                   (database, tree) pairs through `detect_changes`,
#                   comparing both its stdout and the
#                   `vcs_working_state` rows it writes against a port
#                   that writes nothing.
#
# All four are `#[ignore]`d in `cargo test` because they shell out to
# an interpreter, so they need their own invocation. Run from the crate
# directory because `real_source_files_diff_identically` reads
# `src/difflib.rs` by relative path.

# The CPython oracles: difflib, the clock, the path classifier and the
# tree scanner (needs `templedb` on PATH).
#
# The last two are what makes this recipe differ from the flake's
# `checkPhase`. Both import out of the installed `templedb` package --
# they read the PYTHONPATH that package's own launcher exports, so they
# diff against the same `scanner.py` the parity sweep's `templedb`
# runs -- and a Nix sandbox has neither the package nor the launcher.
# So they run here, where `just sweep` already requires `templedb` on
# PATH, and not there. See the comment in flake.nix.
#
# All four read their *interpreter* out of that launcher rather than
# taking `python3` from PATH, because step 39 measured that they are not
# the same program: the launcher execs 3.13.15, the dev shell has
# 3.14.7, and `pathlib.PurePath.suffix` was rewritten between them.
# `tree_parity` has done so since that step and the other three since
# step 91. Where there is no launcher, `difflib_parity` and
# `clock_parity` take TEMPLEDB_ORACLE_PYTHON, which flake.nix sets.
#
# `tree_parity` is the one oracle run `--release`, which is a
# measurement rather than a preference: it sha256s 1.6 GB across 254
# live trees and twice more for the fence, and that is 306 seconds
# unoptimized against 63 optimized when it was one test.
#
# This said "it is now eleven, and the wall clock for the whole target
# is less than the sum of its five fleet passes" until 2026-11-25, when
# the target held 20 tests rather than 11 and step 47 took it to 22.
# Both numbers are gone rather than corrected, for the reason the next
# comment down states about the sweep's row count: nothing counts
# either of them, so no number written here can be checked. What is
# still true is the shape -- the whole target costs less than the sum
# of its live-fleet passes, because cargo test's default thread pool
# overlaps them. It costs nothing in
# `just check`, because `sweep` already depends on `build` and builds
# the same profile.
oracle:
    cd crates/templedb-db && cargo test --test difflib_parity -- --ignored
    cd crates/templedb-db && cargo test --test clock_parity -- --ignored
    cd crates/templedb-db && cargo test --test classify_parity -- --ignored
    cd crates/templedb-db && cargo test --release --test tree_parity -- --ignored

# Every implemented invocation, diffed against the Python templedb, plus
# `summary` compared one pane at a time — its whole stdout can never
# match, because two of Python's nine panes are not ported.
#
# Impure by construction: needs the live database and `templedb` on
# PATH. Exits with the number of *unexpected* differences, so a
# deliberate divergence does not fail it — the list lives in the script.
#
# These descriptions said "all 54 invocations" until 2026-11-17, when
# the sweep had 101 rows. The count is gone rather than corrected: three
# rows are discovered at run time from the live database, so no number
# written here can be checked by anything, and the sweep prints the
# number it actually ran. Where the gate cannot count, prefer not to
# claim — see the README's *Counting what the gate claims*.

# `vcs diff --staged` against the Python `templedb`, on generated
# databases. Step 60's harness, and the first one here whose two sides
# are both *binaries*.
#
# It is separate from `sweep` rather than a stage inside it because the
# two differ in what they can choose. The sweep diffs the live database
# and so can only ask what the live rows happen to make askable; this
# builds the rows. Step 60 needed that: counted on 2026-12-04, the live
# file holds two staged rows, both with a NULL `content_hash`, which is
# precisely the shape in which the bug upstream fixed and the fix that
# replaced it produce the same output. The sweep cannot tell them apart
# and says so by agreeing.
#
# `--ignored` because it needs `templedb` on PATH as the reference
# implementation, which `cargo test` cannot promise. Before `oracle`,
# for the same ordering reason `schema-check` is before it: this is the
# cheaper and more specific check of the two, and a finding has to
# arrive before the slower check it would explain.

# `vcs diff --staged` vs Python on generated databases (needs `templedb` on PATH).
staged-oracle:
    cargo test -p templedb-cli --test staged_parity -- --ignored --nocapture

# `summary`'s doctor pane, binary against binary, on ten generated
# databases. Step 74's harness, and the third here whose reference side
# is the installed executable rather than the `templedb` package.
#
# It is separate from `sweep` for `staged-oracle`'s reason rather than
# `message-oracle`'s: the sweep already diffs this pane against Python
# and cannot choose its input. Step 73 measured the cost of that with
# seven sabotages, and two of the seven were invisible to the sweep —
# including the pane's headline number, because `len(recorded ∩ live)`
# equals `len(live)` whenever `never_run` is empty, and on live data it
# is. The three branches that go with it are reachable only from a
# database somebody built: a roster check that has never run, a
# database of retired rows only, and a pane dated by a live check while
# a ghost sits older than all of them.
#
# After `staged-oracle` and before `status-oracle`. It costs more than
# the two targets above it because each of its ten cases starts two
# whole `summary` processes over two generated files, and less than
# `status-oracle`, which drives the interpreter per arm.
#
# No fence and no retry, which for a pane rendering ages is a claim
# rather than an omission: every fixture row is stamped
# `datetime('now', '-N days', '-12 hours')` or `-10 minutes`, so the
# figure on stdout is twelve hours from the nearest boundary or is not
# printed at all. See the module doc — a hand-rolled one-shot diff with
# no such fence is what produced step 73's one false `DIFFERS`.

# `summary`'s doctor pane vs Python on generated databases (needs `templedb` on PATH).
doctor-oracle:
    cargo test -p templedb-cli --test doctor_parity -- --ignored --nocapture

# `-m` / `-F` resolution against Python, both sides binaries. Step 61's
# harness, and the second here whose reference side is an executable.
#
# It is separate from `sweep` for a reason the staged oracle's comment
# does not have, and the reason is the sweep's row FORMAT rather than
# the live data. A row is expanded unquoted, so the shell word-splits it
# on $IFS — space, tab and newline — and the one argument the multi-line
# `-m` guard is a function of is an argument containing a newline. No
# row in that array can spell it.
#
# The sweep would also be blind to the guard if it could: every refusal
# on this path is exit 1 with empty stdout, which is the sweep's whole
# contract, so it reported agreement for the three weeks the guard was
# missing. This target widens the comparison to the refusal TEXT, which
# is the only place in the tree that does — see the module doc for the
# two normalisations it needs and why they are named rather than loose.
#
# Needs no database and nothing it could write: `resolve_message` is the
# first thing both commands do. `--ignored` is only about `templedb`
# being on PATH. Before `staged-oracle` because it is the cheaper of the
# two and needs strictly less.

# `-m` / `-F` message resolution vs Python, binary against binary (needs `templedb` on PATH).
message-oracle:
    cargo test -p templedb-cli --test message_parity -- --ignored --nocapture

# What `search -p` selects, binary against binary, on one generated
# database. The sweep cannot hold this: `search content` is in its
# EXPECTED list for its layout, which tolerates a wrong project filter
# and a wrong exit code along with it.

# `search -p` against Python, both forms (needs `templedb` on PATH).
search-oracle:
    cargo test -p templedb-cli --test search_parity -- --ignored --nocapture

# The simple reads against Python, on rows and arguments the sweep
# cannot hold (needs `templedb` on PATH).
reads-oracle:
    cargo test -p templedb-cli --test reads_parity -- --ignored --nocapture

# Take the description of every command over from the installed Python
# `templedb`, for `admin schema`. `reads-oracle` and `sweep` fail until
# this is run when Python's commands change.
commands-json:
    python3 scripts/command-list.py --json

# Each command the front door answers, asked of it and of Python.
door-oracle:
    cargo test -p templedb-cli --test front_door -- --ignored --nocapture

# `doctor::CHECK_NAMES` against `EntityCommands().CHECK_NAMES`. Step 73's
# harness, and the cheapest target in this file at well under a second:
# two interpreter starts and no database at all.
#
# First of the oracles, ahead of `message-oracle`, and the ordering is
# the usual one made for an unusual reason. It is not only that it is the
# cheapest; it is that a red here explains a red in `sweep` six stages
# later. **This said "four" from the day it was written until
# 2026-12-16 and was wrong on both days**: `check`'s list had
# `message-oracle`, `staged-oracle`, `status-oracle`, `oracle` and
# `sweep` after this recipe, which is five, and step 74's
# `doctor-oracle` makes it six. Counted off the list rather than
# incremented, because incrementing a wrong number keeps it wrong —
# the README's *prose counts go stale* applied to a comment nothing
# checks, which is every number in this file. `summary`'s doctor pane prints `len(live)` and partitions the
# recorded rows by roster membership, so a roster that has fallen behind
# upstream moves the pane and the sweep's summary row is where that
# surfaces. Running the specific check before the general one means the
# failure arrives with the name of the check that moved rather than as a
# byte diff.
#
# **A red here is upstream moving, not this port regressing.** The roster
# is a hand-written restatement of upstream's list — this port runs none
# of the checks, so it has nothing to derive one from — and the names
# change as checks are written and retired. Of the six distinct revisions
# of `cli/commands/entity.py` installed on 2026-12-15, the newest carries
# 55 and the next carries 51, and they differ in six names. It happened:
# this recipe went red on 2026-12-23 over a check upstream wrote that
# same day, which is step 83.
# The remedy is to copy the new list into
# `crates/templedb-db/src/doctor.rs` and to say in the README what the
# pane now prints; the assertion message says so too.
#
# Needs no database, and asserts that rather than assuming it:
# `TEMPLEDB_PATH` is pointed at a path that cannot exist, so a reference
# that reached for a store fails here instead of opening the live one.
# `TEMPLEDB_SESSION` and `TEMPLEDB_SESSION_ID` are removed per
# invocation, which is `status-oracle`'s precaution for its reason.
#
# **Since step 84 this recipe also diffs the two classifications**, not
# just the two rosters. `services/verification_service.py` declares, per
# check name, whether its incremental verifier can reuse a verdict and
# why; `doctor::CHECK_SUBSTRATES` classifies the same names by what
# substrate each reads. The arm asserts the three directions in which a
# disagreement would mean this port is wrong — `E` is exactly upstream's
# `reads-code`, `D` is contained in `reads-host`, and no `A` is either —
# and records the two where neither side is wrong. It does **not**
# assert the partitions are equal, because they answer different
# questions: reuse against portability. So a red here is still upstream
# moving, and now there are two ways for it to move.
#
# Every number in this comment block is unchecked, like every number in
# this file — `gate_counts.rs` reads recipe names and dependencies and
# never comments, which step 77 found the hard way and step 83 found
# again. The per-bucket counts are in the README, where a guard reads
# them against the constant.

# The invariant roster and the check classification vs CPython's own
# (needs `templedb` on PATH).
roster-oracle:
    cargo test -p templedb-db --test roster_parity -- --ignored --nocapture

# `get_status`'s four lists and the `--all` grouping against CPython's
# own `VCSService`, over twelve generated SQLite databases. Step 62's
# harness.
#
# It is separate from `sweep` for the plainest reason any of these four
# targets had, and it is not the sweep's fault: **there was no command**
# until step 103, whose own check is in `reads-oracle`.
# `templedb-rs vcs status` does not exist — the renderer, `_active_merges`
# and the `--refresh` write all stand between these two functions and a
# subcommand — so there is no invocation for a sweep row to spell. The
# sweep diffs stdout and this layer has none yet.
#
# In `oracle`'s family rather than beside `staged-oracle` and
# `message-oracle`: the reference here is CPython importing the
# `templedb` package through the launcher's own PYTHONPATH, which is
# `classify_parity` and `tree_parity`'s shape, not the two
# binary-against-binary targets'. Kept as its own recipe rather than a
# fifth line inside `oracle` because `oracle`'s fourth line is the
# 1,580-second `tree_parity` run, and a check that could
# fail has no business waiting behind it. That sentence said "a
# nine-second check" until 2026-12-25, when step 88 re-timed this
# recipe at 25.39 / 25.79 / 26.21 s over three consecutive runs with
# nothing to rebuild -- the figure grew with the target, as every number
# in this file does and as nothing in this file checks. Restated with
# no numeral rather than a bigger one: what the sentence is for is the
# two orders of magnitude, and that does not decay.
#
# Writes nothing it did not create: every arm builds its own database
# under a `scratch::claim`ed root, and one arm's reference
# implementation really does insert a session row — which is the whole
# point of it, and the reason it is a generated file and not the live
# one. `TEMPLEDB_SESSION` and `TEMPLEDB_SESSION_ID` are *removed* per
# invocation, not overwritten, so a developer's exported session cannot
# aim the reference at the live store.

# `get_status` + `vcs status --all` vs CPython's VCSService on generated databases.
status-oracle:
    cargo test -p templedb-db --test status_parity -- --ignored --nocapture

# Which directory a command reads, against CPython's own
# `CheckoutRepository.resolve`, over generated SQLite databases with real
# directories on disk. Step 88's harness, and the target step 87
# nominated in so many words. Step 89 adds `SyncManager.get_checkout_path`
# over every short path spelling, which needs an interpreter and no
# database.
#
# In `oracle`'s family for `status-oracle`'s reason: the reference is
# CPython importing the `templedb` package through the launcher's own
# PYTHONPATH, not the shipping binary. Its own recipe rather than a line
# inside `oracle`, for `status-oracle`'s reason too -- `oracle`'s last
# line is the 1,580-second `tree_parity` run and a few-second check that
# could fail has no business waiting behind it.
#
# Before `status-oracle`: it is the cheaper of the two and needs strictly
# less -- three tables against ten, and no `--refresh` write anywhere in
# it. One of its arms is cheaper still and is the reason the ordering
# matters at all. `upstreams_resolution_query_is_the_one_this_port_ports`
# starts one interpreter, opens no database, and compares
# `checkouts::active`'s clause against the one it finds in
# `CheckoutRepository.resolve`'s own source. A red there is upstream
# moving, exactly as `roster-oracle`'s is, and it explains a red in the
# two comparison arms beside it rather than leaving them to report a byte
# diff.
#
# Writes nothing it did not create: every arm builds its case
# directories and its database under a `scratch::claim`ed root keyed on
# the arm as well as the case. `TEMPLEDB_SESSION` and
# `TEMPLEDB_SESSION_ID` are *set or removed* per case rather than
# inherited -- three cases are about what those variables do, so a
# developer's exported session would be answering a different question
# from the one the case asks.

# `CheckoutRepository.resolve` vs CPython on generated databases (needs `templedb` on PATH).
checkout-oracle:
    cargo test -p templedb-db --test checkout_parity -- --ignored --nocapture

# `commit`'s conflict gate through BOTH shipping binaries, over five
# generated fixtures. Step 66's harness, and the only target here that
# runs the port's `commit` binary at all.
#
# It is NOT in `check`, and that is the one recipe-placement decision in
# this file made by a limitation rather than by cost. The port's `commit`
# cannot read SQLite: `commit_tree` resolves `write_target()` and
# connects a `PgStore` before it resolves the workspace path, so the
# reference side is a generated SQLite file and the port's side is a
# generated project in the scratch Postgres. One of the two sides needs
# a server, so `check` -- the no-Postgres gate -- cannot have this.
#
# PG_SCRATCH, for `write-test`'s reason doubled: this target's own sabotage
# runs are how its arms were sized -- a sabotaged `commit` binary really
# does write, which is why every arm digests both databases before and
# after. The arms also run with --test-threads=1: both tests build the
# same five fixtures under one project slug, so two of them in parallel
# would each tear down the other's rows.
#
# After `status-oracle` and before `oracle`: it is the slowest of the
# binary-against-binary targets at ~7 s, because each arm starts two
# processes and builds two databases, and it is still three orders off
# `tree_parity`.

# `commit`'s conflict gate, binary against binary (needs `templedb` on PATH and a server).
gate-oracle:
    TEMPLEDB_WRITE_URL="{{PG_SCRATCH}}" \
        cargo test -p templedb-cli --test gate_parity -- --ignored --nocapture --test-threads=1

# What `file set --if-match` does with and without `--no-rebase`, through
# both shipping binaries. Not in `check` for `gate-oracle`'s reason: the
# port's half writes the scratch Postgres. The reference writes a
# generated SQLite file whose schema is copied from the live one.

# `file set --if-match` against Python (needs `templedb` on PATH and a server).
set-oracle:
    TEMPLEDB_WRITE_URL="{{PG_SCRATCH}}" \
        cargo test -p templedb-cli --test set_parity -- --ignored --nocapture

# Every implemented invocation plus summary's panes, diffed against the Python templedb.
sweep: build
    bash scripts/parity-sweep.sh python

# The sweep against a previous templedb-rs build (the regression form).
sweep-regress OLDBIN: build
    bash scripts/parity-sweep.sh regress {{OLDBIN}}

# Release binary, which the sweep recipes diff.
build:
    cargo build --release

# The recipe *A finished step can exist only in an edit workspace* has
# asked for since 2026-11-29, and the register's own closing sentence is
# its specification: "a check whose subject is the pair -- is every
# DB-tracked file in this tree identical to the database's copy, and if
# not, which way does the drift point".
#
# The two moments it answers a question are before the first edit of a
# step and after the commit. Run it then, and treat `points ahead` on a
# tree you have not edited as the register's state.
#
# Deliberately NOT in `check`, and not for cost -- this project's whole
# tree, under a second. No file count here: the commit that landed this
# recipe moved it from 79 to 80, which is a shorter half-life than the
# comment. A tree in the middle of a step is *supposed* to be
# ahead of the database, so a gate stage that went red on drift would be
# red for the whole middle of every step. Upstream has already run that
# experiment: `_warn_if_behind` fired on nearly every command's
# resolution path, and its own docstring records the result -- "a
# warning that fires on a current tree teaches the reader to discount
# it, and it was duly discounted". What the gate does check about this
# command is that it exists and is exempted with a reason, in
# tests/sweep_coverage.rs, and that the renderer's judgement layer
# behaves, in drift_view.rs's unit tests.
#
# Defaults to this project and this directory, which is the question a
# reader standing in a workspace has. Both are overridable because
# `classify_edit_tree` takes a project and a path and filters on
# neither `kind` nor session -- which is the whole difference from
# `admin checkout-gc`, the only other caller.

# Tree against database, per file, with the direction named.
drift PROJECT='templedb-rust' DIR='.': build
    ./target/release/templedb-rs drift {{PROJECT}} {{DIR}}

# Everything that needs SQLite and Python but not Postgres.
check: fmt-check lint test check-hermetic schema-check roster-oracle message-oracle search-oracle reads-oracle door-oracle staged-oracle doctor-oracle checkout-oracle status-oracle oracle sweep

# `nix flake check` over a copy of the sources, never over `.`. An edit
# workspace is not a git repository, so nix reads it as a `path:` flake
# and copies the whole directory into the store before evaluating
# anything, `target/` included; the filter on `src` in flake.nix runs
# too late to prevent it.
#
# In `check` and `check-all` since 2026-12-27. Until then no recipe
# reached it, and it went red without anything saying so. An unchanged
# tree is answered from the store.

# Only the half `nix flake check` can run without a live database.
check-hermetic:
    #!/usr/bin/env bash
    set -euo pipefail
    src=$(mktemp -d)
    trap 'rm -rf "$src"' EXIT
    tar --exclude=./target --exclude=./.git -cf - . | tar -xf - -C "$src"
    nix flake check --print-build-logs "path:$src"

# `check`, and the write path. Needs a running cluster: `just pg-up`.
#
# The write tests need a server until the writes go to SQLite, which is
# 2.1 and 2.2 of docs/PLAN.md. Then this recipe goes and `check` is all.

# The whole gate, the Postgres writes included.
check-all: fmt-check lint test check-hermetic schema-check roster-oracle message-oracle search-oracle reads-oracle door-oracle staged-oracle doctor-oracle checkout-oracle status-oracle gate-oracle set-oracle oracle sweep write-test

# --- Postgres ---------------------------------------------------------
#
# A cluster this project owns, from the postgresql the flake pins. Not a
# system service: the port is a separate project that owns its database,
# the scratch half is meant to be disposable, and needing
# `nixos system-switch` to change a test database would be miserable.
#
# Port 55432, not 5432, so this can never be confused with -- or collide
# with -- a host instance. PGDATA sits under the project and is
# gitignored; it is also not DB-tracked, so `templedb commit` will not
# try to swallow a database cluster.
#
# One database, `templedb_scratch`: what the write tests write to.
# Disposable.

# The cluster lives OUTSIDE the project tree, and must.
#
# It was under `.pgdata/` for one commit and that was a mistake: a
# `.gitignore` entry does not protect anything here, because TempleDB's
# importer only consults git's file list when the tree *is* a git repo,
# and an edit workspace is not one. So the scanner classified
# `postgresql.conf` and friends as `config_file` and `templedb commit`
# pulled four cluster files into the database (commit 1348, removed in
# the next one). A live database directory inside a tree that gets
# scanned and materialised is a bad arrangement in both directions:
# cluster internals end up in content_blobs, and a later materialise
# could write over a running server's state.
#
PGDATA := env_var_or_default("XDG_DATA_HOME", env_var("HOME") / ".local/share") / "templedb-rs/pgdata"
PGPORT := "55432"

# The socket directory is NOT under PGDATA, and cannot be. A Unix-domain
# socket path is capped at 107 bytes, and this project is normally
# checked out into a TempleDB edit workspace:
#
#   .../edit-workspaces/templedb-rust/claude-code-agent-22526/.pgdata/sock/.s.PGSQL.55432
#
# is 109 bytes, so the server starts, fails to create any socket, and
# exits FATAL. Nothing about that error mentions path depth until you
# read the log. $XDG_RUNTIME_DIR is short (44 bytes for the same socket),
# user-private, and cleaned up on logout.
#
# Socket only, no TCP: `listen_addresses=` is empty in pg-up, so trust
# auth is reachable solely by this user through a 0700 directory rather
# than by anyone who can open a local port.
PGHOST := env_var_or_default("XDG_RUNTIME_DIR", "/tmp") / "templedb-rs-pg"

# Initialise the cluster if absent, start it, create the database.
pg-up:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ ! -d "{{PGDATA}}" ]; then
        echo "initdb -> {{PGDATA}}"
        initdb --pgdata="{{PGDATA}}" --auth=trust --no-locale --encoding=UTF8 >/dev/null
    fi
    # Recreated every time: $XDG_RUNTIME_DIR does not survive logout, so
    # a cluster that outlives a session would otherwise fail to restart.
    mkdir -p "{{PGHOST}}" && chmod 700 "{{PGHOST}}"
    if pg_ctl --pgdata="{{PGDATA}}" status >/dev/null 2>&1; then
        echo "already running"
    else
        pg_ctl --pgdata="{{PGDATA}}" \
               --options="-p {{PGPORT}} -k {{PGHOST}} -c listen_addresses=" \
               --log="{{PGDATA}}/server.log" start
    fi
    # It may already exist.
    createdb -h "{{PGHOST}}" -p {{PGPORT}} templedb_scratch 2>/dev/null || true
    psql -h "{{PGHOST}}" -p {{PGPORT}} -d postgres -tAc \
        "SELECT datname FROM pg_database WHERE datname LIKE 'templedb%' ORDER BY datname"

pg-down:
    pg_ctl --pgdata="{{PGDATA}}" stop || true

pg-status:
    pg_ctl --pgdata="{{PGDATA}}" status || true

# Stop the cluster and delete it.
pg-nuke: pg-down
    rm -rf "{{PGDATA}}"

# What the write tests write to.
PG_SCRATCH := "postgresql://?host=" + PGHOST + "&port=" + PGPORT + "&dbname=templedb_scratch"

# The write path, against the scratch Postgres (needs a server).
#
# #[ignore]d in `cargo test` for the same reason the CPython oracles
# are: it needs something the build does not. Keeping it out means
# `cargo test` still runs with no server, which is a property the README
# advertises and which the write path must not quietly cost.
#
# --test-threads=1 because every test creates and drops a project, and
# two of them racing on `MAX(id) + 1000` would collide on the slug's
# UNIQUE constraint.
write-test:
    TEMPLEDB_WRITE_URL="{{PG_SCRATCH}}" \
        cargo test --test write_parity -- --ignored --test-threads=1

# Create the tables the write tests write to (first run).
pg-scratch-schema:
    psql "{{PG_SCRATCH}}" -q -f schema/postgres/001_read_subset.sql

# The same after the schema file has changed. Destructive.
pg-reschema:
    psql "{{PG_SCRATCH}}" -q -c "DROP SCHEMA public CASCADE; CREATE SCHEMA public;"
    just pg-scratch-schema
