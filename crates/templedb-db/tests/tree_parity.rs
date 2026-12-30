//! The fourth CPython oracle: [`templedb_db::walk_tree`]'s membership
//! rule and [`templedb_db::scan_directory`]'s record against
//! `importer.scanner.FileScanner`, over every tree TempleDB owns.
//!
//! Since step 41 it also diffs
//! [`templedb_db::read_file_content`] against
//! `importer.content.ContentStore` over the *members* that rule
//! returns. A second module and the same subject: the scan says which
//! files a commit sees and the content store says what it stores for
//! each, so the two questions share a member list, a fence and an
//! interpreter. See the block comment above [`PY_CONTENT`] for why
//! that argued against a `content_parity.rs` of its own.
//!
//! Step 42 added `cli.commands.commit._scan_changes` and step 43
//! `repositories.checkout_repository.classify_edit_tree`, which is the
//! first oracle anywhere in this port with **three** substrates to
//! fence: a tree, four tables, and a git history belonging to a
//! *different* directory from the one being classified. Four Python
//! modules in one file now, for step 41's reason each time — they
//! share a corpus, a fence and an interpreter, and the alternative is
//! four files that each re-derive all three. See the block comment
//! above [`PY_CLASSIFY`].
//!
//! # The interpreter is read out of the launcher, not taken from `PATH`
//!
//! Step 2 of the tree layer found that these are not the same program.
//! The installed `templedb` wrapper `exec`s a **3.13.15** interpreter;
//! the dev shell's `python3` is **3.14.7**; and
//! `pathlib.PurePath.suffix` was rewritten between them, so the two
//! disagree about the suffix of any name ending in a dot. An oracle on
//! `PATH`'s interpreter would have diffed this port against a `pathlib`
//! the reference binary never runs, and would have demanded the wrong
//! answer.
//!
//! So [`reference_runtime`] reads both the interpreter and the
//! `PYTHONPATH` out of the wrapper script, which is the same technique
//! applied to one more field. Every other CPython oracle in this crate
//! does the same since step 91.
//!
//! # What is being checked, and what cannot be
//!
//! The *digest* has no counterpart upstream — Python has no tree digest
//! and that absence is why step 38 exists — so nothing here diffs a
//! digest against anything. What is diffed is the **membership rule**
//! the digest is taken over, which is the half that can be wrong in a
//! way no later step would notice: a digest over the right formula and
//! the wrong set would be stable, fast, and blind to exactly the file a
//! `materialize` lost.
//!
//! So this asks CPython the two questions `scan_directory` answers —
//! which relative paths does it return, and which does it record in
//! `skipped_files` — and compares both as sets. It also compares the
//! three tables the rule is a function of against their Python sources,
//! which for one of them means reading the source rather than importing
//! it; see [`PY_TABLES`].
//!
//! Step 2 added three more tests on the same subject, in three kinds of
//! evidence. [`PY_RECORDS`] compares the whole `ScannedFile` record
//! over the same live trees — which is the only input that can show the
//! two new functions are being *called* correctly. [`PY_COMPONENTS`]
//! compares them over 5,610 generated cases, which is where the
//! hypotheses about how they could be wrong live. And [`PY_CLASSES`]
//! compares the two character classes the component patterns are built
//! from over every code point, because they are not the classes the
//! `regex` crate spells `\w` and `\s`.
//!
//! Set comparison rather than list, deliberately. Python appends in
//! `os.walk` order, which is `os.scandir`'s, which is the filesystem's
//! — so a list comparison would be comparing inode layout and would
//! fail on a tree that was merely rewritten. `Tree::files` is sorted
//! for the same reason.
//!
//! # The subject is live data, so the fence is part of the test
//!
//! 228 trees, 83,382 member files and 1.58 GB as of 2026-11-21, and
//! agents write into them continuously — one of them is the workspace
//! this test was written in. (224, 81,532 and 1.5 GB eight hours
//! earlier, in the same day's step 38. The figures are printed by the
//! test rather than asserted, for the reason the README's *Known gaps*
//! gives about every count describing something outside this source
//! tree.) The byte-diff method's own hazard applies:
//! the two implementations run sequentially, so a tree edited between
//! them produces a difference neither implementation made.
//!
//! Step 26's answer was to digest the roots, run both sides, digest
//! again, retry up to three times, and report a row that churns through
//! every attempt as `churned` — counted in neither pass nor fail,
//! because a tree moving says nothing about whether the two
//! implementations agree. This reuses that, with one change: the eager
//! fence is **global** and the retry is **per root**.
//!
//! One batched subprocess costs about 31 seconds for all 228 trees and
//! one subprocess per tree costs about 80, so the common path batches
//! and accepts a wide window; any root that then disagrees is
//! re-checked alone, between two digests of just that root, up to three
//! times. A root that disagrees because it moved resolves on the
//! retry; a root that disagrees because this port is wrong disagrees
//! every time. The pleasing part is that the fence is the thing under
//! test: step 38's digest is what decides whether a tree held still.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
// Step 5a's oracle: it reads the exec bit CPython's `materialize` set,
// and re-adds the write bit the same function's re-lock cleared so the
// scratch tree can be removed afterwards.
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

/// The scratch-root registry, as source rather than as an import.
///
/// This file is its own crate, so a `pub(crate)` module in the library
/// is out of reach and the alternative to `#[path]` is a second copy of
/// the invariant. The two binaries are separate processes and therefore
/// get separate registries, which is the right scope — every root in
/// this file carries `process::id()`, and the two binaries never share
/// one. `dead_code` because `claim_absent` has no caller here: every
/// scratch root in this file is a directory that gets created, and the
/// absent form is the library's.
///
/// Step 57's race, which this is the guard for, was two of the arms
/// below sharing fifteen roots. See `scratch.rs`.
#[path = "../src/scratch.rs"]
#[allow(dead_code)]
mod scratch;

/// The two Python sources, read rather than transcribed.
///
/// `SKIP_DIRS` and `BINARY_ASSET_TYPES` are module constants and are
/// imported. `materialize`'s set is **not**: it is a local named
/// `_SKIP_DIRS` inside `SystemService.materialize_from_db`, so there is
/// nothing to import, and the two ways to reach it are to re-run the
/// 353-line method or to read it out of the source.
///
/// This parses it with `ast` out of `inspect.getsource`, which is the
/// choice `gate_counts.rs` makes about README.md one substrate over:
/// parse the authoritative artifact rather than keep a second copy of
/// it. A regex over the source text would have done it in one line and
/// would silently match a comment or a second assignment; `ast` fails
/// loudly if the shape changes, and the shape changing is exactly the
/// event this test exists to catch.
///
/// The `if 1:` wrapper is because `getsource` of a method is indented
/// and `ast.parse` rejects a leading indent.
const PY_TABLES: &str = r#"
import ast, inspect, json, sys
from importer.scanner import SKIP_DIRS, BINARY_ASSET_TYPES
import services.system_service as ss

src = inspect.getsource(ss.SystemService.materialize_from_db)
found = []
for node in ast.walk(ast.parse("if 1:\n" + src)):
    if isinstance(node, ast.Assign):
        for t in node.targets:
            if isinstance(t, ast.Name) and t.id == "_SKIP_DIRS":
                found.append(ast.literal_eval(node.value))
if len(found) != 1:
    sys.exit(f"expected one _SKIP_DIRS assignment in materialize_from_db, found {len(found)}")

json.dump({
    "scanner": sorted(SKIP_DIRS),
    "materialize": sorted(found[0]),
    "binary_assets": sorted(BINARY_ASSET_TYPES),
}, sys.stdout)
"#;

/// `FileScanner.scan_directory` over every root on stdin.
///
/// Imports the reference implementation rather than restating it, which
/// is `classify_parity.rs`'s rule and the reason that oracle is the
/// deliverable as much as the module is: a transcribed oracle only ever
/// proves that two transcriptions agree.
///
/// The line protocol is one `ROOT` line per tree followed by its `I`
/// and `S` lines. A path holding a newline would break it, so the
/// oracle refuses one rather than mis-reporting it — and `walk_tree`'s
/// own unit tests cover that such a path is digested distinctly, so
/// the refusal is about the protocol and not about the rule.
const PY_SCAN: &str = r#"
import sys
from importer.scanner import FileScanner

out = sys.stdout
for line in sys.stdin:
    root = line.rstrip("\n")
    fs = FileScanner(root)
    files = fs.scan_directory()
    out.write(f"ROOT\t{root}\t{0 if fs._git_files is None else 1}\n")
    for f in files:
        if "\n" in f.relative_path:
            sys.exit(f"a member path holds a newline: {f.relative_path!r}")
        out.write(f"I\t{f.relative_path}\n")
    for p in fs.skipped_files:
        if "\n" in p:
            sys.exit(f"a skipped path holds a newline: {p!r}")
        out.write(f"S\t{p}\n")
    out.flush()
"#;

/// `FileScanner.scan_directory`'s full record for every root on stdin.
///
/// Step 1's [`PY_SCAN`] compares membership and is left alone, because
/// it is the record of what step 38 established and it should keep
/// failing for its own reason. This one asks for all six fields of
/// `ScannedFile`.
///
/// Every string field is **hex-encoded**, where `PY_SCAN` sends raw
/// paths and refuses a newline. Not tidiness: `component_name` falls
/// back to `Path.stem`, so a file named `a<tab>b.md` makes the component
/// name hold a tab, and a tab-separated line would then be
/// unparseable — in a *protocol*, which is the one place a path that
/// cannot be represented must not become a silent mis-comparison. 606
/// skipped paths live on this machine and they are the paths most likely
/// to be strangely named.
const PY_RECORDS: &str = r#"
import sys
from importer.scanner import FileScanner

out = sys.stdout
h = lambda s: s.encode("utf-8", "surrogateescape").hex()
for line in sys.stdin:
    root = bytes.fromhex(line.rstrip("\n")).decode("utf-8")
    fs = FileScanner(root)
    files = fs.scan_directory()
    out.write(f"ROOT\t{h(root)}\t{0 if fs._git_files is None else 1}\t{h(str(fs.project_root))}\n")
    for f in files:
        comp = "-" if f.component_name is None else h(f.component_name)
        out.write(
            f"I\t{h(f.relative_path)}\t{h(f.absolute_path)}\t{h(f.file_name)}"
            f"\t{h(f.file_type)}\t{comp}\t{f.lines_of_code}\n"
        )
    for p in fs.skipped_files:
        out.write(f"S\t{h(p)}\n")
    out.flush()
"#;

/// `extract_component_name` and `count_lines` over generated cases.
///
/// Reaches the two methods **without** `FileScanner.__init__`, which is
/// deliberate: the constructor resolves a root and shells out to `git`,
/// and neither method touches `self`. `__new__` gives the bound methods
/// with no tree involved, so this oracle is about the two functions
/// rather than about any directory.
///
/// The content arrives as hex and is decoded with `errors='ignore'`
/// **here**, in Python, so that the decode is the reference
/// implementation's own rather than something the test re-stated — the
/// Rust side feeds the same raw bytes through
/// [`templedb_db::decode_utf8_ignoring_errors`], and a disagreement
/// about the decode shows up as a disagreement about the answer.
const PY_COMPONENTS: &str = r#"
import sys
from pathlib import Path
from importer.scanner import FileScanner

fs = FileScanner.__new__(FileScanner)
out = sys.stdout
for line in sys.stdin:
    # `rstrip("\n")` and not `strip()`: the empty content case sends an
    # empty hex field, and `strip()` would eat the tab that separates it.
    name_hex, content_hex = line.rstrip("\n").split("\t")
    name = bytes.fromhex(name_hex).decode("utf-8")
    content = bytes.fromhex(content_hex).decode("utf-8", errors="ignore")
    comp = fs.extract_component_name(Path(name), content)
    out.write(f"{comp.encode('utf-8').hex()}\t{fs.count_lines(content)}\n")
"#;

/// Every code point Python's `\w` and `\s` match, as ranges.
///
/// The authority for [`templedb_db::extract_component_name`]'s two
/// character classes. Surrogates are reported as matching neither, which
/// is the truth — `Cs` is neither alphanumeric nor whitespace — and also
/// the only answer a `char`-based port could be compared against.
/// A third set comes back with them: which code points CPython's
/// database has **assigned**. The two sides embed different Unicode
/// versions, so agreeing everywhere is not available and asking for it
/// would be asking for the wrong thing; see the test for what is asked
/// instead.
const PY_CLASSES: &str = r#"
import re, sys, unicodedata

word = re.compile(r"\w")
space = re.compile(r"\s")

def emit(tag, pred):
    start = None
    for cp in range(0x110000):
        ok = False if 0xD800 <= cp <= 0xDFFF else bool(pred(chr(cp)))
        if ok and start is None:
            start = cp
        elif not ok and start is not None:
            sys.stdout.write(f"{tag}\t{start}\t{cp - 1}\n")
            start = None
    if start is not None:
        sys.stdout.write(f"{tag}\t{start}\t{0x10FFFF}\n")

sys.stdout.write(f"V\t{unicodedata.unidata_version}\t0\n")
emit("W", word.match)
emit("S", space.match)
emit("A", lambda ch: unicodedata.category(ch) != "Cn")
"#;

/// What CPython said about one tree.
#[derive(Debug, Default, PartialEq, Eq)]
struct PyTree {
    included: BTreeSet<String>,
    skipped: BTreeSet<String>,
    git_authority: bool,
}

/// The `PYTHONPATH` the `templedb` launcher on `PATH` exports.
///
/// `classify_parity.rs`'s function, for its reason: read rather than
/// guessed, so the oracle diffs against the same `scanner.py` the
/// parity sweep's `templedb` runs. Duplicated rather than shared
/// because integration test targets do not share code without a
/// `tests/common/` module, and a module shared by two oracles would be
/// the first thing in this tree that two parity targets could break
/// together.
/// The interpreter **and** the `PYTHONPATH` the `templedb` launcher uses.
///
/// Both are read out of the wrapper script rather than taken from
/// `PATH`, and the interpreter half is step 2's correction to this
/// file's method. Measured 2026-11-21: the launcher `exec`s
/// `…-python3-3.13.15-env/bin/python3` while the dev shell's `python3`
/// resolves to **3.14.7**, and the two interpreters do not agree about
/// `pathlib.PurePath.suffix` — 3.14 rewrote it. An oracle on `PATH`'s
/// interpreter would therefore have diffed this port against a
/// *different* `pathlib` than the reference binary runs, and would have
/// demanded the wrong answer for any name ending in a dot.
///
/// `scanner.py` is pure Python and imports cleanly under either, which
/// is why the mismatch was invisible until a step depended on a
/// standard-library behaviour that moved between them.
fn reference_runtime() -> (String, String) {
    let which = Command::new("sh")
        .arg("-c")
        .arg("command -v templedb")
        .output()
        .expect("sh must be available");
    assert!(
        which.status.success(),
        "the Python `templedb` must be on PATH: it owns the `scanner.py` and the \
         `system_service.py` this test diffs against"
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
        // `exec "<interpreter>"  <launcher.py> "$@"`. The quotes are
        // the wrapper generator's and are what makes the path
        // extractable without a shell parse.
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

/// Run one of the oracle scripts, feeding it `stdin_text`.
///
/// The write goes on its own thread for `classify_parity.rs`'s reason,
/// found there by a 600-second timeout rather than by reasoning: this
/// one sends 224 lines and gets about 82,000 back, and writing all of
/// the input before reading any output deadlocks once either pipe
/// buffer fills.
fn run_python(script: &str, stdin_text: &str) -> String {
    run_python_against(script, stdin_text, None)
}

/// The same, with the oracle pointed at a database of the caller's
/// choosing rather than at the live one.
///
/// `db` becomes `TEMPLEDB_PATH`, which `db_utils` reads **at import**
/// into a module-level `DB_PATH` — so the only way to redirect the
/// reference implementation is to set it in the child's environment
/// before the interpreter starts, which is what this does. Step 31's
/// copy technique with the copy chosen rather than taken: there the
/// point was that a write's stdout can be diffed if Python is aimed at
/// a duplicate of the live file, and here it is that a *read*'s answer
/// can be diffed over rows the live file does not contain.
///
/// Two cautions, both measured rather than assumed:
///
/// * **The oracle mutates the file it is handed.** Python's connect
///   loads cr-sqlite, which writes `crsql_master`, `crsql_site_id` and
///   `crsql_tracked_peers` into whatever database `DB_PATH` names. It
///   adds no trigger and touches no row of the three tables this
///   oracle's query reads, but a caller that wants its input provably
///   unperturbed should hand over a copy — which
///   [`run_candidates_on`] does.
/// * **`sqlite3.connect` creates a missing file**, so a typo in the
///   path produces an empty database and an empty answer rather than
///   an error. The callers assert on a non-empty expected row count for
///   that reason.
fn run_python_against(script: &str, stdin_text: &str, db: Option<&Path>) -> String {
    let (interpreter, pythonpath) = reference_runtime();
    let mut cmd = Command::new(&interpreter);
    if let Some(path) = db {
        cmd.env("TEMPLEDB_PATH", path);
    }
    let mut child = cmd
        .arg("-c")
        .arg(script)
        .env("PYTHONPATH", pythonpath)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run the launcher's interpreter {interpreter}: {e}"));
    let mut stdin = child.stdin.take().unwrap();
    let owned = stdin_text.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(owned.as_bytes()));
    let output = child.wait_with_output().unwrap();
    // The writer's own error is ignored on purpose: a script that exits
    // early — which `PY_SCAN` does on a newline in a path — makes the
    // write fail with EPIPE, and the useful message is the script's
    // stderr below rather than "broken pipe".
    let _ = writer.join().expect("the stdin writer thread panicked");
    assert!(
        output.status.success(),
        "oracle failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the oracle's stdout is UTF-8")
}

/// Parse `PY_SCAN`'s output into one entry per root, in order.
fn parse_scan(text: &str) -> Vec<(String, PyTree)> {
    let mut out: Vec<(String, PyTree)> = Vec::new();
    for line in text.lines() {
        let (tag, rest) = line.split_once('\t').expect("a tagged oracle line");
        match tag {
            "ROOT" => {
                let (root, git) = rest.split_once('\t').expect("a ROOT line's two fields");
                out.push((
                    root.to_string(),
                    PyTree {
                        git_authority: git == "1",
                        ..PyTree::default()
                    },
                ));
            }
            "I" => {
                out.last_mut()
                    .expect("an I line before any ROOT line")
                    .1
                    .included
                    .insert(rest.to_string());
            }
            "S" => {
                out.last_mut()
                    .expect("an S line before any ROOT line")
                    .1
                    .skipped
                    .insert(rest.to_string());
            }
            other => panic!("unknown oracle tag {other:?}"),
        }
    }
    out
}

/// Every tree TempleDB owns: the canonical checkouts and the edit
/// workspaces.
///
/// Enumerated from the filesystem rather than from the `checkouts`
/// table, and the reason is the design document's problem three: the
/// table does not describe this root. Measured at step 26 and recounted
/// 2026-12-12: **8 of the 15** canonical directories have a
/// `kind = 'canonical'` row, against 9 of 14 when the sentence was
/// first written — and the denominator moved from 14 to 15 between two
/// recounts twenty minutes apart while this paragraph was being
/// rewritten, which is the whole subject of the section below. Two of
/// them are not projects at all and resolution *raises* for two more
/// (step 26's figures, not re-derived). A test that asked the table
/// which trees exist would skip the trees the table is wrong about,
/// which are the interesting ones.
///
/// The root is `materialize`'s hardcoded one, overridable by
/// `TEMPLEDB_TREE_ROOT` so the test can be pointed at a copy.
///
/// # The premise is a coverage claim, not a tree count
///
/// This asserted `roots.len() > 50` from step 26 until 2026-12-12, and
/// that one line was the whole of five red arms from the 2026-12-11
/// `check-all` run that found it: the figure was sized on a fleet of
/// 254 trees and the machine holds **30**, because upstream's weekly
/// sweep does what step 56 ported `admin checkout-gc` to do.
///
/// **The repair is not a smaller numeral.** A guard that says "more
/// than fifty trees or this is not the machine" encodes a live-data
/// volume as a constant, which is the README's *no safe window* rule
/// broken in the one place it is hardest to see — a guard is the last
/// thing anybody re-derives, and nothing re-derived this one between
/// step 26 and the `check-all` run that tripped over it.
///
/// So the premise now asks the question the guard was always for, and
/// asks the database instead of a memory of the machine: **did this
/// walk find the trees the `checkouts` table says are here?** Every row
/// whose path is an extant directory under `base` has to be a root or
/// the parent of one. The second case is real rather than a loophole:
/// `edit-workspaces/<project>` is itself a registered checkout and is
/// deliberately *not* a tree this walk returns, while
/// `edit-workspaces/<project>/<session>` is. A walk that stopped
/// descending, that skipped a substrate, or that was pointed at a moved
/// layout fails on the rows it cannot account for and names them.
///
/// Three attempts, because the two halves are read a moment apart and
/// the table moves: it gained three `canonical` rows between two
/// `sqlite3` invocations while this function was being rewritten. A row
/// still unaccounted for on the third attempt, whose path is still a
/// directory, is the walk's fault and not a race.
///
/// Under `TEMPLEDB_TREE_ROOT` the claim is only that the copy is
/// non-empty. The database's paths do not point into a copy, so the
/// caller owns the input and the coverage question is not the
/// database's to answer — which is the generated-root half of the
/// *Known gaps* entry this replaced.
fn extant_trees() -> Vec<PathBuf> {
    let copied = std::env::var_os("TEMPLEDB_TREE_ROOT").is_some();
    let base = match std::env::var("TEMPLEDB_TREE_ROOT") {
        Ok(v) => PathBuf::from(v),
        Err(_) => {
            let home = std::env::var("HOME").expect("HOME must be set");
            PathBuf::from(home).join(".config/templedb")
        }
    };
    let dirs = |at: PathBuf| -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = match std::fs::read_dir(&at) {
            Ok(entries) => entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect(),
            Err(_) => Vec::new(),
        };
        out.sort();
        out
    };
    let walk = || -> Vec<PathBuf> {
        let mut roots = dirs(base.join("checkouts"));
        for project in dirs(base.join("edit-workspaces")) {
            roots.extend(dirs(project));
        }
        roots
    };
    if copied {
        let roots = walk();
        assert!(
            !roots.is_empty(),
            "no trees under TEMPLEDB_TREE_ROOT={}; a copy the walk finds nothing in \
             would make every arm pass having compared nothing",
            base.display()
        );
        return roots;
    }
    let mut last: Vec<String> = Vec::new();
    for _ in 0..3 {
        let roots = walk();
        let registered = registered_trees_under(&base);
        assert!(
            !registered.is_empty(),
            "the `checkouts` table registers no extant directory under {} — there is \
             nothing for this walk to be checked against. Set TEMPLEDB_TREE_ROOT if the \
             layout moved",
            base.display()
        );
        last = registered
            .iter()
            .filter(|row| !roots.iter().any(|r| r.starts_with(row)))
            .map(|p| p.display().to_string())
            .collect();
        if last.is_empty() {
            return roots;
        }
    }
    panic!(
        "the walk under {} missed {} registered checkout(s) through three attempts, \
         and each is still a directory: {:?}. Either the walk stopped short or the \
         layout moved — set TEMPLEDB_TREE_ROOT if it is the latter",
        base.display(),
        last.len(),
        last
    );
}

/// The `checkouts` rows that name an extant directory under `base`.
///
/// [`extant_trees`]' premise, and the opposite call to [`scan_corpus`]'s
/// for the opposite reason: that one needs a project id per directory
/// and only the table has one, while this one needs the *set* the table
/// claims so that a filesystem walk can be checked for having covered
/// it. Neither is the enumeration — the walk still is.
///
/// Rows outside `base` are not this walk's business and are dropped:
/// the five `kind = 'scratch'` rows live in `/tmp` and `$HOME`, and
/// asserting about them here would be asserting about a different
/// layout.
fn registered_trees_under(base: &Path) -> Vec<PathBuf> {
    use templedb_db::Store as _;
    let store =
        templedb_db::SqliteStore::open_ro(&templedb_db::db_path().expect("a database path"))
            .expect("the live SQLite database must be readable");
    let rows = store
        .query("SELECT checkout_path FROM checkouts ORDER BY id", &[])
        .expect("the live checkouts table must be readable");
    let mut out: Vec<PathBuf> = Vec::new();
    for r in &rows {
        let Some(raw) = r.get_opt_string(0).expect("checkout_path reads") else {
            continue;
        };
        let path = PathBuf::from(raw);
        if path.starts_with(base) && path != *base && path.is_dir() {
            out.push(path);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// How one root compared.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Agree,
    /// The sets differ, with the two directions named.
    Differ(String),
    /// The tree moved through every attempt, so neither side's answer
    /// describes one tree. Counted in neither column.
    Churned,
    /// The root could not be walked at all — removed between
    /// enumeration and the walk, most likely.
    Vanished,
}

/// Compare one root, with no fence. The fence is the caller's.
fn compare(root: &Path, py: &PyTree) -> Verdict {
    let tree = match templedb_db::walk_tree(root) {
        Ok(t) => t,
        Err(_) => return Verdict::Vanished,
    };
    let rs_included: BTreeSet<&str> = tree.files.iter().map(|f| f.rel_path.as_str()).collect();
    let rs_skipped: BTreeSet<&str> = tree.skipped.iter().map(|s| s.as_str()).collect();
    let py_included: BTreeSet<&str> = py.included.iter().map(|s| s.as_str()).collect();
    let py_skipped: BTreeSet<&str> = py.skipped.iter().map(|s| s.as_str()).collect();

    let mut notes = Vec::new();
    if tree.git_authority != py.git_authority {
        notes.push(format!(
            "git authority: Python {}, port {}",
            py.git_authority, tree.git_authority
        ));
    }
    let sample = |label: &str, set: BTreeSet<&str>| -> Option<String> {
        if set.is_empty() {
            return None;
        }
        let shown: Vec<&str> = set.iter().take(6).copied().collect();
        Some(format!("{} {}: {:?}", set.len(), label, shown))
    };
    notes.extend(sample(
        "members only the port returns",
        rs_included.difference(&py_included).copied().collect(),
    ));
    notes.extend(sample(
        "members only Python returns",
        py_included.difference(&rs_included).copied().collect(),
    ));
    notes.extend(sample(
        "skipped only the port records",
        rs_skipped.difference(&py_skipped).copied().collect(),
    ));
    notes.extend(sample(
        "skipped only Python records",
        py_skipped.difference(&rs_skipped).copied().collect(),
    ));
    if notes.is_empty() {
        Verdict::Agree
    } else {
        Verdict::Differ(notes.join("; "))
    }
}

/// Re-check one root between two digests of it, three times.
///
/// Step 26's fence, narrowed to one row. A disagreement that survives
/// three attempts on a tree that held still through at least one of
/// them is a disagreement between the two implementations; anything
/// else is the tree moving.
fn compare_fenced(root: &Path) -> Verdict {
    let mut last = Verdict::Churned;
    for _ in 0..3 {
        let before = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        let text = run_python(PY_SCAN, &format!("{}\n", root.display()));
        let parsed = parse_scan(&text);
        let after = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        if before != after {
            continue;
        }
        let Some((_, py)) = parsed.into_iter().next() else {
            return Verdict::Vanished;
        };
        last = compare(root, &py);
        if last == Verdict::Agree {
            return last;
        }
    }
    last
}

/// The three tables this port carries are the three Python holds.
///
/// Names, not counts — `tree.rs`'s own unit tests count, and a count
/// cannot tell `coverage` from `.turbo`. The two asymmetry assertions
/// are the load-bearing ones: upstream merging the sets, or adding
/// `coverage` to `materialize`'s, makes this fail rather than quietly
/// changing which files a future `materialize` deletes.
#[test]
#[ignore = "needs python3 and the installed templedb package as the reference oracle"]
fn both_skip_sets_and_the_asset_types_match_their_python_sources() {
    let json = run_python(PY_TABLES, "");
    // A four-line hand parse rather than a `serde_json` dependency, on
    // the workspace manifest's rule. The shape is three string arrays
    // under known keys and the oracle writes it, so the parse is as
    // narrow as the producer.
    let field = |key: &str| -> Vec<String> {
        let at = json
            .find(&format!("\"{key}\": ["))
            .unwrap_or_else(|| panic!("no {key:?} in the oracle's JSON: {json}"));
        let rest = &json[at..];
        let open = rest.find('[').unwrap();
        let close = rest.find(']').expect("an unterminated array");
        rest[open + 1..close]
            .split(',')
            .map(|s| s.trim().trim_matches('"').to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };

    let sorted = |names: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    };

    assert_eq!(
        field("scanner"),
        sorted(templedb_db::SCANNER_SKIP_DIRS),
        "scanner.py's SKIP_DIRS and SCANNER_SKIP_DIRS disagree"
    );
    assert_eq!(
        field("materialize"),
        sorted(templedb_db::MATERIALIZE_SKIP_DIRS),
        "system_service.py's _SKIP_DIRS and MATERIALIZE_SKIP_DIRS disagree"
    );
    assert_eq!(
        field("binary_assets"),
        sorted(templedb_db::BINARY_ASSET_TYPES),
        "scanner.py's BINARY_ASSET_TYPES and BINARY_ASSET_TYPES disagree"
    );

    // The asymmetry, against the Python sources rather than against
    // `tree.rs`'s copy of them. Both directions, so convergence is as
    // visible as divergence — the mistake this port must not make is
    // sharing one set, and the mistake upstream might make is deciding
    // to share one and nobody here noticing.
    let py_scanner: BTreeSet<String> = field("scanner").into_iter().collect();
    let py_materialize: BTreeSet<String> = field("materialize").into_iter().collect();
    let scanner_only: Vec<&String> = py_scanner.difference(&py_materialize).collect();
    let materialize_only: Vec<&String> = py_materialize.difference(&py_scanner).collect();
    assert_eq!(
        scanner_only,
        vec![
            ".pytest_cache",
            "bzaenv",
            "coverage",
            "env",
            "library",
            "usrlib"
        ],
        "the six names only the scanner skips have changed upstream"
    );
    assert_eq!(
        materialize_only,
        vec![".turbo"],
        "the one name only materialize skips has changed upstream"
    );
}

/// The membership rule agrees with CPython's on every extant tree.
///
/// One test over every root rather than one per root, because they
/// share a subprocess and the batched pass is what makes the cost
/// bearable — see the module header on the global fence and the
/// per-root retry.
#[test]
#[ignore = "needs python3, the installed templedb package, the live trees and the live database"]
fn membership_matches_cpythons_scanner_on_every_extant_tree() {
    let roots = extant_trees();
    let listing: String = roots.iter().map(|r| format!("{}\n", r.display())).collect();

    // The global fence's first half. Digesting every root before the
    // Python pass and again after it is what tells a disagreement
    // caused by this port from one caused by an agent writing into a
    // workspace while the test runs.
    let digest_all = || -> Vec<Option<(String, usize, u64)>> {
        roots
            .iter()
            .map(|r| {
                templedb_db::walk_tree(r)
                    .ok()
                    .map(|t| (t.digest(), t.files.len(), t.bytes_read))
            })
            .collect()
    };
    let before = digest_all();
    let text = run_python(PY_SCAN, &listing);
    let after = digest_all();

    let parsed = parse_scan(&text);
    assert_eq!(
        parsed.len(),
        roots.len(),
        "the oracle answered for {} of {} roots",
        parsed.len(),
        roots.len()
    );

    let mut agreed = 0usize;
    let mut churned = Vec::new();
    let mut vanished = Vec::new();
    let mut differ = Vec::new();
    for (i, root) in roots.iter().enumerate() {
        let (answered, py) = &parsed[i];
        assert_eq!(
            answered,
            &root.display().to_string(),
            "the oracle's roots came back out of order"
        );
        let moved = before[i].is_none() || before[i] != after[i];
        let verdict = if moved {
            // Outside the fence already. Go straight to the narrow one
            // rather than reporting churn from a 31-second window.
            compare_fenced(root)
        } else {
            match compare(root, py) {
                Verdict::Differ(_) => compare_fenced(root),
                other => other,
            }
        };
        match verdict {
            Verdict::Agree => agreed += 1,
            Verdict::Churned => churned.push(root.display().to_string()),
            Verdict::Vanished => vanished.push(root.display().to_string()),
            Verdict::Differ(note) => differ.push(format!("{}: {note}", root.display())),
        }
    }

    // Printed rather than asserted, for the reason *Known gaps* gives
    // about every count describing something outside this source tree:
    // the number of trees on this machine is not a function of this
    // repository and no figure written here could be right about it.
    // `--nocapture` shows it; a failure prints it below regardless.
    let members: usize = before.iter().flatten().map(|(_, n, _)| n).sum();
    let bytes: u64 = before.iter().flatten().map(|(_, _, b)| b).sum();
    eprintln!(
        "tree membership: {agreed} agreed, {} differ, {} churned, {} vanished, of {} trees; \
         digested {members} member files and {:.1} MB",
        differ.len(),
        churned.len(),
        vanished.len(),
        roots.len(),
        bytes as f64 / 1e6,
    );

    assert!(
        differ.is_empty(),
        "the membership rule disagrees with CPython's FileScanner on {} of {} trees:\n  {}\n\
         Each of these survived three attempts between two digests of the tree, so it is \
         not churn. {agreed} agreed, {} churned, {} vanished.",
        differ.len(),
        roots.len(),
        differ.join("\n  "),
        churned.len(),
        vanished.len()
    );
    // A machine where everything churned would pass the assertion
    // above having checked nothing, which is the `summary_parity`
    // failure mode one substrate over.
    assert!(
        agreed * 2 > roots.len(),
        "only {agreed} of {} trees were compared at all; {} churned and {} vanished. \
         That is too few for a pass to mean anything.",
        roots.len(),
        churned.len(),
        vanished.len()
    );
}

// ---------------------------------------------------------------------
// Step 2: the record, and the three CPython behaviours it depends on.
// ---------------------------------------------------------------------

/// Hex to bytes, for the record and component protocols.
fn unhex(text: &str) -> Vec<u8> {
    assert!(
        text.len().is_multiple_of(2),
        "an odd-length hex field from the oracle: {text:?}"
    );
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("a hex byte pair"))
        .collect()
}

/// Bytes to hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A hex field the port must be able to hold in a `String`.
///
/// Python sends paths through `surrogateescape`, so a filename that is
/// not UTF-8 arrives here as its raw bytes. This port's walk renders
/// names with `to_string_lossy`, so it could not agree about such a path
/// and must not *appear* to. Step 38 measured 0 of 81,534 member paths
/// in that state; if one appears, this says so by name instead of
/// comparing two different renderings of it.
fn unhex_str(text: &str) -> String {
    let bytes = unhex(text);
    String::from_utf8(bytes.clone()).unwrap_or_else(|_| {
        panic!(
            "a path on this machine is not valid UTF-8: {:?}. The port renders names \
             lossily and Python escapes them, so neither side can be compared against \
             the other here — see tree.rs on `to_string_lossy`.",
            String::from_utf8_lossy(&bytes)
        )
    })
}

/// Python's `\w` and `\s` are the classes this port compiles into its
/// component patterns — on every code point CPython has heard of.
///
/// Checked over all 1,112,064, because the two disagreements that
/// motivated the explicit classes were found by *reading* CPython's
/// `Py_UNICODE_ISALNUM` and `Py_UNICODE_ISSPACE`, and reading is how a
/// third would be missed. `\p{L}\p{Nd}\p{Nl}\p{No}_` against
/// "alphabetic, or has a numeric value" is an argument; this is a
/// measurement.
///
/// The classes are not public API, so they are exercised *through*
/// `extract_component_name`, which is better evidence than addressing
/// them directly would be: what has to be right is the behaviour of the
/// patterns, not the spelling of a constant. For each code point `c`,
/// with `.py` as the suffix because its table is two patterns and
/// neither fixture contains `class`:
///
/// ```text
/// "def X{c}:"   captures "X{c}" iff c is a word character
/// "def{c}X:"    captures "X"    iff c is a space character
/// ```
///
/// # The residue is a Unicode version, and that is asserted rather than
/// tolerated
///
/// Agreeing on all 1,112,064 is **not available**: CPython 3.13.15
/// embeds Unicode **15.1.0** and `regex` 1.13.2 embeds a later one, so
/// `\p{L}` claims thousands of letters that CPython's database has not
/// yet assigned. Measured 2026-11-21: **4,382 code points** where this
/// port says word and CPython says not, and **0** in the other
/// direction, and **0** `\s` disagreements in either direction.
///
/// So the assertion is the sharp form rather than the loose one: the two
/// must agree on every code point CPython's `unicodedata` has
/// **assigned**, every disagreement must be on an unassigned one, and
/// every disagreement must be in the direction a *newer* table
/// explains. A rule error shows up as the first; a Unicode bump shows up
/// as a changed count in the message and passes, which is correct —
/// upgrading `regex` is not a parity regression and must not read as
/// one.
///
/// What this cannot assert is which answer is *right*, because there is
/// no right answer: it is a disagreement about what exists. The live
/// consequence is bounded by
/// [`the_scanned_file_record_matches_cpythons_on_every_extant_tree`],
/// which compares real component names over 81,534 real files and finds
/// none affected.
#[test]
#[ignore = "needs python3 and the installed templedb package as the reference oracle"]
fn pythons_word_and_space_classes_are_the_ones_the_patterns_use() {
    let text = run_python(PY_CLASSES, "");
    let mut word = vec![false; 0x11_0000];
    let mut space = vec![false; 0x11_0000];
    let mut assigned = vec![false; 0x11_0000];
    let mut unidata = String::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let tag = parts.next().expect("a tag");
        let lo = parts.next().expect("a low bound");
        if tag == "V" {
            unidata = lo.to_string();
            continue;
        }
        let lo: usize = lo.parse().expect("a number");
        let hi: usize = parts
            .next()
            .expect("a high bound")
            .parse()
            .expect("a number");
        let table = match tag {
            "W" => &mut word,
            "S" => &mut space,
            "A" => &mut assigned,
            other => panic!("unknown class tag {other:?}"),
        };
        table[lo..=hi].fill(true);
    }
    let py_words = word.iter().filter(|b| **b).count();
    let py_spaces = space.iter().filter(|b| **b).count();
    let py_assigned = assigned.iter().filter(|b| **b).count();
    assert!(
        py_words > 100_000 && py_spaces > 10 && py_assigned > py_words,
        "the oracle reported {py_words} word, {py_spaces} space and {py_assigned} assigned \
         code points, which is not CPython's shape"
    );
    assert!(
        !unidata.is_empty(),
        "the oracle did not report a `unicodedata.unidata_version`"
    );

    // Four buckets, because the direction and the assignment status are
    // the two things that tell a rule error from a table version.
    let mut word_wrong_assigned = Vec::new();
    let mut word_extra_unassigned = Vec::new();
    let mut word_missing_unassigned = Vec::new();
    let mut space_wrong_assigned = Vec::new();
    let mut space_wrong_unassigned = Vec::new();
    for cp in 0..0x11_0000u32 {
        let i = cp as usize;
        let Some(ch) = char::from_u32(cp) else {
            // A surrogate. CPython reported neither class and `Cs` is
            // assigned, so there is nothing a `char`-based port could
            // be compared against and nothing to compare.
            assert!(!word[i] && !space[i]);
            continue;
        };
        let is_word =
            templedb_db::extract_component_name("a.py", &format!("def X{ch}:")) == format!("X{ch}");
        if is_word != word[i] {
            if assigned[i] {
                word_wrong_assigned.push(cp);
            } else if is_word {
                word_extra_unassigned.push(cp);
            } else {
                word_missing_unassigned.push(cp);
            }
        }
        let is_space = templedb_db::extract_component_name("a.py", &format!("def{ch}X:")) == "X";
        if is_space != space[i] {
            if assigned[i] {
                space_wrong_assigned.push(cp);
            } else {
                space_wrong_unassigned.push(cp);
            }
        }
    }
    let sample =
        |v: &[u32]| -> Vec<String> { v.iter().take(8).map(|cp| format!("U+{cp:04X}")).collect() };

    eprintln!(
        "character classes: 1,112,064 code points against CPython's Unicode {unidata} \
         ({py_assigned} assigned, {py_words} word, {py_spaces} space); \
         0 disagreements on assigned code points, \
         {} unassigned code points the newer table calls word characters",
        word_extra_unassigned.len()
    );

    assert!(
        word_wrong_assigned.is_empty(),
        "the `\\w` class disagrees with CPython's on {} code points it has assigned: {:?}. \
         These are rule errors, not table skew — PY_WORD is meant to be \
         `Py_UNICODE_ISALNUM(ch) or ch == '_'`.",
        word_wrong_assigned.len(),
        sample(&word_wrong_assigned)
    );
    assert!(
        space_wrong_assigned.is_empty(),
        "the `\\s` class disagrees with CPython's on {} code points it has assigned: {:?}. \
         PY_SPACE is meant to be `Py_UNICODE_ISSPACE`, which is \
         `\\p{{White_Space}}` plus the four information separators.",
        space_wrong_assigned.len(),
        sample(&space_wrong_assigned)
    );
    // A newer Unicode table only ever *adds*, so the port claiming
    // fewer word characters than CPython anywhere is a rule error
    // wearing a version number.
    assert!(
        word_missing_unassigned.is_empty(),
        "CPython calls {} unassigned code points word characters and this port does not: {:?}. \
         A table version cannot explain that direction.",
        word_missing_unassigned.len(),
        sample(&word_missing_unassigned)
    );
    assert!(
        space_wrong_unassigned.is_empty(),
        "the `\\s` class disagrees on {} unassigned code points: {:?}. Whitespace is not \
         what a new Unicode version adds, so this is a rule error.",
        space_wrong_unassigned.len(),
        sample(&space_wrong_unassigned)
    );
}

/// The file names the generated cases cross.
///
/// Every suffix a table claims, the upper-case spelling of one that is
/// claimed, the four shapes where CPython 3.13 and 3.14 disagree about
/// `suffix`, and three names that make the *component name* hold a
/// character the protocol would otherwise have to encode.
const CASE_NAMES: &[&str] = &[
    "a.py",
    "a.rs",
    "a.ts",
    "a.tsx",
    "a.jsx",
    "a.js",
    "a.cjs",
    "a.mjs",
    "a.go",
    "a.rb",
    "a.md",
    "a.toml",
    "a",
    "a.PY",
    "x.b.rs",
    ".hidden.py",
    "a.",
    "a..",
    "....py",
    "..py",
    "a\tb.md",
    "a b.py",
    "héllo.rs",
];

/// The content fragments the generated cases cross.
///
/// Three groups, and each one is a hypothesis about how the port could
/// be wrong: the patterns and their ordering; the eleven line
/// boundaries; and the bytes that are not UTF-8.
const CASE_CONTENT: &[&[u8]] = &[
    b"",
    b"\n",
    b"\n\n\n",
    b"x",
    b"x\n",
    // The pattern tables, including the orderings that matter.
    b"class Thing:\n    pass\n",
    b"def f():\n    pass\n",
    b"def early():\n    pass\nclass Late:\n",
    b"class Early:\n    pass\ndef late():\n",
    b"fn helper() {}\npub fn api() {}\n",
    b"pub fn api() {}\nfn helper() {}\n",
    b"struct S;\npub struct P;\n",
    b"pub struct P;\nstruct S;\n",
    b"fn f() {}\nstruct S;\n",
    b"struct S;\nfn f() {}\n",
    b"export function Widget() {}\n",
    b"export default function Widget() {}\n",
    b"export const Thing = 1\n",
    b"export default const Thing = 1\n",
    b"function plain() {}\n",
    b"export default Legacy\n",
    b"function first() {}\nexport default Second\n",
    b"export default Second\nfunction first() {}\n",
    b"exportdefault function X() {}\n",
    b"export  default   function   Spaced() {}\n",
    b"func F() {}\ntype T struct{}\n",
    b"type T struct{}\nfunc F() {}\n",
    b"module M\n  class C\n  end\nend\n",
    b"class C\nmodule M\nend\n",
    b"def m\nend\n",
    // No separator at all, and a separator that is not whitespace.
    b"deff():\n",
    b"def():\n",
    b"def_f():\n",
    b"class:\n",
    // The eleven line boundaries, and the one that is not.
    b"a\rb\rc",
    b"a\r\nb\r\nc",
    b"a\r\n\nb",
    b"a\n\rb",
    b"a\x0bb",
    b"a\x0cb",
    b"a\x1cb",
    b"a\x1db",
    b"a\x1eb",
    b"a\x1fb",
    b"a\xc2\x85b",
    b"a\xe2\x80\xa8b",
    b"a\xe2\x80\xa9b",
    b"a\x1f\x1cb\x1d",
    // Python's `\s` where the regex crate's differs.
    b"def\x1cfoo:\n",
    b"def\x1ffoo:\n",
    b"class\x1dThing:\n",
    b"fn\xc2\xa0spaced() {}\n",
    b"def\xe2\x80\x83wide():\n",
    b"def\xe2\x80\xa8nel():\n",
    // Python's `\w` where the regex crate's differs: a numeric-valued
    // character, a fraction, a combining mark, and a Han ideograph.
    b"def f\xc2\xb2oo():\n",
    b"def h\xc2\xbd():\n",
    b"def e\xcc\x81x():\n",
    b"def \xe4\xb8\xad\xe6\x96\x87():\n",
    b"def _under():\n",
    b"def \xcf\x80():\n",
    b"class \xe2\x85\xa0First:\n",
    // Not UTF-8. The `'ignore'` handler deletes, and deleting changes
    // which characters are adjacent.
    b"def f\x80oo():\n",
    b"def \x80foo():\n",
    b"def foo\x80():\n",
    b"\xff\xfe\xff",
    b"def f\xe2\x82oo():\n",
    b"def foo():\n\xe2\x82",
    b"def f\xed\xa0\x80oo():\n",
    b"class\x80Thing:\n",
    b"a\x80\n\x80b",
];

/// Deterministic pseudo-random cases, on top of the cross product.
///
/// An LCG rather than a seeded RNG dependency, and the alphabet is the
/// interesting bytes rather than all 256: a uniform random byte string
/// almost never contains `def` and would test the fallback a thousand
/// times over. `classify_parity.rs`'s argument for generating 24,757
/// paths, with its lesson applied — the generator has to be able to
/// produce the thing under test.
fn generated_cases() -> Vec<(String, Vec<u8>)> {
    const CHUNKS: &[&[u8]] = &[
        b"def",
        b"class",
        b"fn",
        b"pub",
        b"struct",
        b"func",
        b"type",
        b"module",
        b"export",
        b"default",
        b"function",
        b"const",
        b" ",
        b"  ",
        b"\t",
        b"\n",
        b"\r",
        b"\r\n",
        b"\x0b",
        b"\x1c",
        b"\x1f",
        b"\xc2\x85",
        b"\xe2\x80\xa8",
        b"\xc2\xa0",
        b"name",
        b"X",
        b"_",
        b"9",
        b"\xc2\xb2",
        b"\xcc\x81",
        b"\xe4\xb8\xad",
        b"\x80",
        b"\xe2\x82",
        b"(",
        b")",
        b":",
        b"{",
        b"}",
        b";",
        b"//",
        b"#",
    ];
    let mut state: u64 = 0x2026_1121;
    let mut next = |bound: usize| -> usize {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) as usize) % bound
    };
    let mut cases = Vec::new();
    for _ in 0..4_000 {
        let name = CASE_NAMES[next(CASE_NAMES.len())].to_string();
        let mut content = Vec::new();
        for _ in 0..next(14) {
            content.extend_from_slice(CHUNKS[next(CHUNKS.len())]);
        }
        cases.push((name, content));
    }
    cases
}

/// `extract_component_name` and `count_lines` agree with CPython's.
///
/// The cross product of [`CASE_NAMES`] and [`CASE_CONTENT`] plus 4,000
/// generated cases. The cross product is where the hypotheses are and
/// the generated half is for the combinations nobody thought of; both
/// are needed, and the live-tree test below is a third kind of evidence
/// again — real source files, which is the only input that can show the
/// functions are being *called* correctly.
#[test]
#[ignore = "needs python3 and the installed templedb package as the reference oracle"]
fn component_names_and_line_counts_match_cpythons() {
    let mut cases: Vec<(String, Vec<u8>)> = Vec::new();
    for name in CASE_NAMES {
        for content in CASE_CONTENT {
            cases.push((name.to_string(), content.to_vec()));
        }
    }
    let crossed = cases.len();
    cases.extend(generated_cases());

    let stdin: String = cases
        .iter()
        .map(|(name, content)| format!("{}\t{}\n", hex(name.as_bytes()), hex(content)))
        .collect();
    let text = run_python(PY_COMPONENTS, &stdin);
    let answers: Vec<&str> = text.lines().collect();
    assert_eq!(
        answers.len(),
        cases.len(),
        "the oracle answered {} of {} cases",
        answers.len(),
        cases.len()
    );

    let mut differ = Vec::new();
    for ((name, content), answer) in cases.iter().zip(&answers) {
        let (comp_hex, lines) = answer.split_once('\t').expect("a two-field answer");
        let py_component = unhex_str(comp_hex);
        let py_lines: usize = lines.parse().expect("a line count");

        let decoded = templedb_db::decode_utf8_ignoring_errors(content);
        let rs_component = templedb_db::extract_component_name(name, &decoded);
        let rs_lines = templedb_db::count_lines(&decoded);

        if rs_component != py_component || rs_lines != py_lines {
            differ.push(format!(
                "{name:?} over {:?}: Python ({py_component:?}, {py_lines}), \
                 port ({rs_component:?}, {rs_lines})",
                String::from_utf8_lossy(content)
            ));
        }
    }
    eprintln!(
        "component names and line counts: {} cases ({crossed} crossed, {} generated), \
         {} differ",
        cases.len(),
        cases.len() - crossed,
        differ.len()
    );
    assert!(
        differ.is_empty(),
        "{} of {} cases disagree with CPython:\n  {}",
        differ.len(),
        cases.len(),
        differ
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<String>>()
            .join("\n  ")
    );
}

/// One tree's worth of `ScannedFile` records, keyed by relative path.
type PyRecords = (bool, String, BTreeSet<String>, Vec<(String, String)>);

/// Parse [`PY_RECORDS`]' output into one entry per root, in order.
///
/// The records are kept as `(relative_path, rendered rest)` pairs so a
/// mismatch prints as one readable line. Sorted by path, for the module
/// header's reason.
fn parse_records(text: &str) -> Vec<(String, PyRecords)> {
    let mut out: Vec<(String, PyRecords)> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let tag = parts.next().expect("a tagged oracle line");
        match tag {
            "ROOT" => {
                let root = unhex_str(parts.next().expect("a ROOT path"));
                let git = parts.next().expect("a ROOT git flag") == "1";
                let resolved = unhex_str(parts.next().expect("a ROOT resolved path"));
                out.push((root, (git, resolved, BTreeSet::new(), Vec::new())));
            }
            "I" => {
                let rel = unhex_str(parts.next().expect("a relative path"));
                let abs = unhex_str(parts.next().expect("an absolute path"));
                let name = unhex_str(parts.next().expect("a file name"));
                let file_type = unhex_str(parts.next().expect("a file type"));
                let comp_field = parts.next().expect("a component name field");
                let component = if comp_field == "-" {
                    "None".to_string()
                } else {
                    format!("{:?}", unhex_str(comp_field))
                };
                let lines = parts.next().expect("a line count");
                out.last_mut()
                    .expect("an I line before any ROOT line")
                    .1
                    .3
                    .push((
                        rel,
                        format!("abs={abs:?} name={name:?} type={file_type} comp={component} loc={lines}"),
                    ));
            }
            "S" => {
                let path = unhex_str(parts.next().expect("a skipped path"));
                out.last_mut()
                    .expect("an S line before any ROOT line")
                    .1
                     .2
                    .insert(path);
            }
            other => panic!("unknown oracle tag {other:?}"),
        }
    }
    for (_, entry) in out.iter_mut() {
        entry.3.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    }
    out
}

/// Render this port's scan the way [`parse_records`] renders Python's.
///
/// One function for both sides' formatting, so a difference in the
/// rendering cannot be mistaken for a difference in the answer.
fn render_scan(scan: &templedb_db::Scan) -> Vec<(String, String)> {
    scan.files
        .iter()
        .map(|f| {
            let component = match &f.component_name {
                Some(name) => format!("{name:?}"),
                None => "None".to_string(),
            };
            (
                f.relative_path.clone(),
                format!(
                    "abs={:?} name={:?} type={} comp={component} loc={}",
                    f.absolute_path, f.file_name, f.file_type, f.lines_of_code
                ),
            )
        })
        .collect()
}

/// Compare one root's records, with no fence. The fence is the caller's.
fn compare_records(root: &Path, py: &PyRecords) -> Verdict {
    let scan = match templedb_db::scan_directory(root) {
        Ok(s) => s,
        Err(_) => return Verdict::Vanished,
    };
    let (py_git, py_root, py_skipped, py_files) = py;
    let mut notes = Vec::new();
    if scan.git_authority != *py_git {
        notes.push(format!(
            "git authority: Python {py_git}, port {}",
            scan.git_authority
        ));
    }
    if scan.root.to_string_lossy() != *py_root {
        notes.push(format!(
            "resolved root: Python {py_root:?}, port {:?}",
            scan.root.display()
        ));
    }
    let rs_skipped: BTreeSet<String> = scan.skipped.iter().cloned().collect();
    if rs_skipped != *py_skipped {
        let only_port: Vec<&String> = rs_skipped.difference(py_skipped).take(4).collect();
        let only_py: Vec<&String> = py_skipped.difference(&rs_skipped).take(4).collect();
        notes.push(format!(
            "skipped differ: port-only {only_port:?}, Python-only {only_py:?}"
        ));
    }
    let rs_files = render_scan(&scan);
    if rs_files.len() != py_files.len() {
        notes.push(format!(
            "{} members from Python, {} from the port",
            py_files.len(),
            rs_files.len()
        ));
    }
    let mut shown = 0;
    for (a, b) in py_files.iter().zip(&rs_files) {
        if a != b && shown < 4 {
            shown += 1;
            notes.push(format!("{}: Python {}; port {} {}", a.0, a.1, b.0, b.1));
        }
    }
    if notes.is_empty() {
        Verdict::Agree
    } else {
        Verdict::Differ(notes.join("; "))
    }
}

/// Re-check one root's records between two digests of it, three times.
///
/// [`compare_fenced`]'s body with the comparison swapped. Not shared,
/// because sharing it would mean threading a closure through two
/// subprocess protocols to save eight lines.
fn compare_records_fenced(root: &Path) -> Verdict {
    let mut last = Verdict::Churned;
    for _ in 0..3 {
        let before = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        let text = run_python(
            PY_RECORDS,
            &format!("{}\n", hex(root.display().to_string().as_bytes())),
        );
        let parsed = parse_records(&text);
        let after = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        if before != after {
            continue;
        }
        let Some((_, py)) = parsed.into_iter().next() else {
            return Verdict::Vanished;
        };
        last = compare_records(root, &py);
        if last == Verdict::Agree {
            return last;
        }
    }
    last
}

/// The whole `ScannedFile` record matches CPython's on every extant
/// tree.
///
/// The third kind of evidence, after the hermetic unit tests and the
/// generated cases: real source files, which is what shows the
/// functions are *called* correctly — on the file's name rather than its
/// path, over `errors='ignore'` rather than lossy bytes, and not at all
/// for an asset type.
///
/// Fenced the way
/// [`membership_matches_cpythons_scanner_on_every_extant_tree`] is
/// fenced, and for the same reason: one of the 224 trees is the
/// workspace this was written in.
#[test]
#[ignore = "needs python3, the installed templedb package, the live trees and the live database"]
fn the_scanned_file_record_matches_cpythons_on_every_extant_tree() {
    let roots = extant_trees();
    let listing: String = roots
        .iter()
        .map(|r| format!("{}\n", hex(r.display().to_string().as_bytes())))
        .collect();

    let digest_all = || -> Vec<Option<String>> {
        roots
            .iter()
            .map(|r| templedb_db::walk_tree(r).ok().map(|t| t.digest()))
            .collect()
    };
    // Both passes are timed, because `Work`'s existence is a cost
    // claim and a cost claim this README has to show numbers for. The
    // two passes walk the same trees and read the same bytes; one
    // hashes them and the other decodes and regex-searches them.
    let t_digest = Instant::now();
    let before = digest_all();
    let digest_elapsed = t_digest.elapsed();
    let text = run_python(PY_RECORDS, &listing);
    let after = digest_all();
    let t_scan = Instant::now();
    let scan_only: usize = roots
        .iter()
        .filter_map(|r| templedb_db::scan_directory(r).ok())
        .map(|s| s.files.len())
        .sum();
    let scan_elapsed = t_scan.elapsed();

    let parsed = parse_records(&text);
    assert_eq!(
        parsed.len(),
        roots.len(),
        "the oracle answered for {} of {} roots",
        parsed.len(),
        roots.len()
    );

    let mut agreed = 0usize;
    let mut members = 0usize;
    let mut analysed = 0usize;
    let mut churned = Vec::new();
    let mut vanished = Vec::new();
    let mut differ = Vec::new();
    for (i, root) in roots.iter().enumerate() {
        let (answered, py) = &parsed[i];
        assert_eq!(
            answered,
            &root.display().to_string(),
            "the oracle's roots came back out of order"
        );
        members += py.3.len();
        analysed +=
            py.3.iter()
                .filter(|(_, rest)| !rest.contains("comp=None"))
                .count();
        let moved = before[i].is_none() || before[i] != after[i];
        let verdict = if moved {
            compare_records_fenced(root)
        } else {
            match compare_records(root, py) {
                Verdict::Differ(_) => compare_records_fenced(root),
                other => other,
            }
        };
        match verdict {
            Verdict::Agree => agreed += 1,
            Verdict::Churned => churned.push(root.display().to_string()),
            Verdict::Vanished => vanished.push(root.display().to_string()),
            Verdict::Differ(note) => differ.push(format!("{}: {note}", root.display())),
        }
    }

    eprintln!(
        "scanned records: one `Work::Digest` pass over {scan_only} members in {:.1} s, \
         one `Work::Scan` pass in {:.1} s",
        digest_elapsed.as_secs_f64(),
        scan_elapsed.as_secs_f64(),
    );
    eprintln!(
        "scanned records: {agreed} agreed, {} differ, {} churned, {} vanished, of {} trees; \
         {members} records compared, {analysed} of them analysed for a component name",
        differ.len(),
        churned.len(),
        vanished.len(),
        roots.len(),
    );

    assert!(
        differ.is_empty(),
        "the `ScannedFile` record disagrees with CPython's on {} of {} trees:\n  {}\n\
         Each survived three attempts between two digests of the tree, so it is not churn. \
         {agreed} agreed, {} churned, {} vanished.",
        differ.len(),
        roots.len(),
        differ.join("\n  "),
        churned.len(),
        vanished.len()
    );
    assert!(
        agreed * 2 > roots.len(),
        "only {agreed} of {} trees were compared at all; {} churned and {} vanished. \
         That is too few for a pass to mean anything.",
        roots.len(),
        churned.len(),
        vanished.len()
    );
    // A fleet where nothing was analysed would pass the assertions
    // above having checked the membership rule twice and the two new
    // functions never.
    //
    // `members > 10_000` was the second half of this line until
    // 2026-12-12, when the fleet's members came to **9,353** and it
    // went red one `check-all` after `extant_trees`' own volume
    // constant did. Dropped rather than lowered, for that guard's
    // reason: a count of live files is not a thing a test can be owed.
    // What it was protecting against — a one-record fleet satisfying
    // the ratio 1 of 1 — is what `extant_trees`' coverage claim and
    // the `agreed * 2 > roots.len()` line above now establish between
    // them, and this keeps the ratio, which is the sentence above's
    // actual claim.
    assert!(
        analysed * 2 > members && members > 0,
        "{analysed} of {members} records carried a component name, which is too few for \
         this to have exercised the analysis path"
    );
}

/// `CheckoutRepository._untracked_in_tree` over every root on stdin,
/// twice per root.
///
/// A `@staticmethod`, which is what makes this oracle possible at all:
/// the surrounding class is a `BaseRepository` and instantiating one
/// wants a database, but the function under test takes a path and two
/// sets and asks nothing of `self`. Imported rather than restated, for
/// [`PY_SCAN`]'s reason.
///
/// Two answers per root, because the rule has two *subtractive* inputs
/// and an oracle that only ever passed empty ones would check four of
/// the six rules and call it parity. `A` is the pure membership rule
/// over the whole tree — the widest comparison available — and `B` is
/// the same tree with the caller's `tracked` and `nested_roots`
/// supplied, which is the only way rules 2.5 and 1's second half reach
/// CPython at all.
///
/// The sets come from the Rust side and are echoed back here rather
/// than derived independently on both, which is deliberate: two
/// derivations that drifted would feed the two implementations
/// different questions and the disagreement would show up as a
/// membership failure pointing at the wrong rule.
///
/// Hex-encoded throughout, like [`PY_RECORDS`] and unlike [`PY_SCAN`].
/// `nested_roots` holds `Path` objects rather than strings because
/// Python compares them against `(Path(dirpath) / d).resolve()`, and a
/// string would never equal one — a set that silently matches nothing
/// is exactly the shape that makes a filter look implemented and tested
/// while being inert.
const PY_UNTRACKED: &str = r#"
import sys
from pathlib import Path
from repositories.checkout_repository import CheckoutRepository

f = CheckoutRepository._untracked_in_tree
out = sys.stdout
h = lambda s: s.encode("utf-8", "surrogateescape").hex()
u = lambda s: bytes.fromhex(s).decode("utf-8", "surrogateescape")

root = None
tracked = set()
nested = set()

def emit():
    if root is None:
        return
    out.write("R\t" + h(root) + "\n")
    for rel in f(root, set(), set()):
        out.write("A\t" + h(rel) + "\n")
    for rel in f(root, tracked, nested):
        out.write("B\t" + h(rel) + "\n")
    out.flush()

for line in sys.stdin:
    line = line.rstrip("\n")
    if not line:
        continue
    tag, _, payload = line.partition("\t")
    if tag == "ROOT":
        emit()
        root = u(payload)
        tracked = set()
        nested = set()
    elif tag == "T":
        tracked.add(u(payload))
    elif tag == "N":
        nested.add(Path(u(payload)))
emit()
"#;

/// One root's two answers from [`PY_UNTRACKED`], in the order sent.
type PyUntracked = (String, Vec<String>, Vec<String>);

fn parse_untracked(text: &str) -> Vec<PyUntracked> {
    let mut out: Vec<PyUntracked> = Vec::new();
    for line in text.lines() {
        let (tag, payload) = line.split_once('\t').unwrap_or((line, ""));
        match tag {
            "R" => out.push((unhex_str(payload), Vec::new(), Vec::new())),
            "A" => out
                .last_mut()
                .expect("an A line before any R line")
                .1
                .push(unhex_str(payload)),
            "B" => out
                .last_mut()
                .expect("a B line before any R line")
                .2
                .push(unhex_str(payload)),
            _ => panic!("unexpected oracle line: {line:?}"),
        }
    }
    out
}

/// The two subtractive inputs for one tree, chosen on this side so both
/// sides are asked the same question.
///
/// `tracked` is every other path in the unfiltered answer, which
/// exercises rule 2.5 on any tree with a member and — because it is
/// every *other* one — fails loudly if the rule subtracts too much as
/// well as too little. `nested` is the alphabetically first unpruned,
/// non-symlinked immediate subdirectory, sorted before it is taken
/// because `read_dir` order is the filesystem's and a nondeterministic
/// input would make a disagreement unreproducible.
fn untracked_inputs(root: &Path) -> (BTreeSet<String>, BTreeSet<PathBuf>) {
    let no_paths = BTreeSet::new();
    let no_dirs = BTreeSet::new();
    let all = templedb_db::untracked_in_tree(root, &no_paths, &no_dirs).unwrap_or_default();
    let tracked: BTreeSet<String> = all.iter().step_by(2).cloned().collect();

    let mut subdirs: Vec<PathBuf> = match std::fs::read_dir(root) {
        Ok(entries) => entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && !std::fs::symlink_metadata(p)
                        .map(|m| m.file_type().is_symlink())
                        .unwrap_or(true)
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| !templedb_db::SCANNER_SKIP_DIRS.contains(&n))
                        .unwrap_or(false)
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    subdirs.sort();
    let nested: BTreeSet<PathBuf> = subdirs
        .into_iter()
        .filter_map(|p| p.canonicalize().ok())
        .take(1)
        .collect();
    (tracked, nested)
}

/// The stdin block for one root: the root, then its two input sets.
fn untracked_request(
    root: &Path,
    tracked: &BTreeSet<String>,
    nested: &BTreeSet<PathBuf>,
) -> String {
    let mut out = format!("ROOT\t{}\n", hex(root.display().to_string().as_bytes()));
    for rel in tracked {
        out.push_str(&format!("T\t{}\n", hex(rel.as_bytes())));
    }
    for dir in nested {
        out.push_str(&format!(
            "N\t{}\n",
            hex(dir.display().to_string().as_bytes())
        ));
    }
    out
}

/// Compare one root's two answers. No fence; the fence is the caller's.
///
/// `inputs` is passed in rather than re-derived, because re-deriving
/// would be asking the two sides a different question whenever the tree
/// moved between the oracle call and this one: `tracked` is every other
/// member, so one file appearing shifts the whole set and the
/// disagreement would read as a rule failure. The fence would recover
/// it, which is how a real but misattributed difference gets spent as
/// churn.
fn compare_untracked(
    root: &Path,
    py: &PyUntracked,
    inputs: &(BTreeSet<String>, BTreeSet<PathBuf>),
) -> Verdict {
    let (tracked, nested) = inputs;
    let no_paths = BTreeSet::new();
    let no_dirs = BTreeSet::new();
    let Ok(mine_a) = templedb_db::untracked_in_tree(root, &no_paths, &no_dirs) else {
        return Verdict::Vanished;
    };
    let Ok(mine_b) = templedb_db::untracked_in_tree(root, tracked, nested) else {
        return Verdict::Vanished;
    };
    // Lists, not sets, and this is the one tree oracle where that is
    // right: `_untracked_in_tree` ends in `return sorted(untracked)`, so
    // the order is upstream's own answer rather than `os.walk`'s. The
    // membership oracle must compare sets for exactly the opposite
    // reason.
    for (label, mine, theirs) in [
        ("empty inputs", &mine_a, &py.1),
        ("supplied inputs", &mine_b, &py.2),
    ] {
        if mine != theirs {
            let mine_set: BTreeSet<&String> = mine.iter().collect();
            let theirs_set: BTreeSet<&String> = theirs.iter().collect();
            let only_mine: Vec<&&String> = mine_set.difference(&theirs_set).collect();
            let only_theirs: Vec<&&String> = theirs_set.difference(&mine_set).collect();
            if only_mine.is_empty() && only_theirs.is_empty() {
                return Verdict::Differ(format!(
                    "{label}: same {} paths in a different order, so the sort disagrees",
                    mine.len()
                ));
            }
            return Verdict::Differ(format!(
                "{label}: {} mine only {only_mine:?}, {} theirs only {only_theirs:?}",
                only_mine.len(),
                only_theirs.len()
            ));
        }
    }
    Verdict::Agree
}

/// [`compare_untracked`] between two digests of the tree, three times.
fn compare_untracked_fenced(root: &Path) -> Verdict {
    let mut last = Verdict::Churned;
    for _ in 0..3 {
        let before = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        let inputs = untracked_inputs(root);
        let text = run_python(PY_UNTRACKED, &untracked_request(root, &inputs.0, &inputs.1));
        let parsed = parse_untracked(&text);
        let after = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        if before != after {
            continue;
        }
        let Some(py) = parsed.into_iter().next() else {
            return Verdict::Vanished;
        };
        last = compare_untracked(root, &py, &inputs);
        if last == Verdict::Agree {
            return last;
        }
    }
    last
}

/// The third projection matches CPython's on every extant tree, with
/// both of its subtractive inputs empty and supplied.
///
/// The live-data half of step 3's evidence. The unit tests state each of
/// the three changed rules once; this one asks whether the rule as a
/// whole still answers what upstream answers over every tree on the
/// machine — including the two that actually hold a nested checkout and
/// the ones that are git repositories, which is where rule 4's "never
/// consulted" becomes observable rather than argued. A hermetic test
/// cannot reach that case without creating a repository, and creating
/// one would make the unit tests depend on the `git` binary.
///
/// Fenced like the two oracles above it, and for the same reason: one of
/// these trees is the workspace this was written in.
#[test]
#[ignore = "needs python3, the installed templedb package, the live trees and the live database"]
fn the_untracked_rule_matches_cpythons_on_every_extant_tree() {
    let roots = extant_trees();
    let inputs: Vec<(BTreeSet<String>, BTreeSet<PathBuf>)> =
        roots.iter().map(|r| untracked_inputs(r)).collect();
    let listing: String = roots
        .iter()
        .zip(&inputs)
        .map(|(r, (tracked, nested))| untracked_request(r, tracked, nested))
        .collect();

    let digest_all = || -> Vec<Option<String>> {
        roots
            .iter()
            .map(|r| templedb_db::walk_tree(r).ok().map(|t| t.digest()))
            .collect()
    };
    let before = digest_all();
    let t_untracked = Instant::now();
    let text = run_python(PY_UNTRACKED, &listing);
    let oracle_elapsed = t_untracked.elapsed();
    let after = digest_all();

    let parsed = parse_untracked(&text);
    assert_eq!(
        parsed.len(),
        roots.len(),
        "the oracle answered for {} of {} roots",
        parsed.len(),
        roots.len()
    );

    let mut agreed = 0usize;
    let mut compared = 0usize;
    let mut subtracted = 0usize;
    let mut pruned_trees = 0usize;
    let mut churned = Vec::new();
    let mut vanished = Vec::new();
    let mut differ = Vec::new();
    for (i, root) in roots.iter().enumerate() {
        let py = &parsed[i];
        assert_eq!(
            py.0,
            root.display().to_string(),
            "the oracle's roots came back out of order"
        );
        compared += py.1.len();
        subtracted += py.1.len() - py.2.len().min(py.1.len());
        if !inputs[i].1.is_empty() {
            pruned_trees += 1;
        }
        let moved = before[i].is_none() || before[i] != after[i];
        let verdict = if moved {
            compare_untracked_fenced(root)
        } else {
            match compare_untracked(root, py, &inputs[i]) {
                Verdict::Differ(_) => compare_untracked_fenced(root),
                other => other,
            }
        };
        match verdict {
            Verdict::Agree => agreed += 1,
            Verdict::Churned => churned.push(root.display().to_string()),
            Verdict::Vanished => vanished.push(root.display().to_string()),
            Verdict::Differ(note) => differ.push(format!("{}: {note}", root.display())),
        }
    }

    eprintln!(
        "untracked: {agreed} agreed, {} differ, {} churned, {} vanished, of {} trees; \
         {compared} paths compared on the pure rule, {subtracted} of them subtracted by the \
         supplied inputs, {pruned_trees} trees had a nested root to prune; oracle {:.1} s",
        differ.len(),
        churned.len(),
        vanished.len(),
        roots.len(),
        oracle_elapsed.as_secs_f64(),
    );

    assert!(
        differ.is_empty(),
        "the untracked rule disagrees with CPython's on {} of {} trees:\n  {}\n\
         Each survived three attempts between two digests of the tree, so it is not churn. \
         {agreed} agreed, {} churned, {} vanished.",
        differ.len(),
        roots.len(),
        differ.join("\n  "),
        churned.len(),
        vanished.len()
    );
    assert!(
        agreed * 2 > roots.len(),
        "only {agreed} of {} trees were compared at all; {} churned and {} vanished. \
         That is too few for a pass to mean anything.",
        roots.len(),
        churned.len(),
        vanished.len()
    );
    // Both subtractive inputs have to have done something somewhere, or
    // this passed by comparing the pure rule twice. The three numbers
    // are the only evidence that rules 2.5 and 1's second half were
    // asked of CPython at all.
    //
    // "Somewhere" is the whole claim, and until 2026-12-12 the line
    // spelled it `compared > 10_000 && subtracted > 1_000 &&
    // pruned_trees > 10`. On the 30-tree fleet it read 9,350 / 4,834 /
    // 27 and failed on the first term — the same remembered volume
    // `extant_trees` carried, in the arm one layer down. All three are
    // now the claim the sentence above makes, which is a claim about
    // zero and not about ten thousand; the strength given up is
    // "widely", and the README says why that cannot be asserted
    // without a dated fleet size.
    assert!(
        compared > 0 && subtracted > 0 && pruned_trees > 0,
        "{compared} paths compared, {subtracted} subtracted, {pruned_trees} trees pruned — \
         too little for the supplied-input half to have been exercised"
    );
}

// ---------------------------------------------------------------------
// Step 41: `ContentStore.read_file_content`, the record a commit stores.
//
// Four more oracles, in this file rather than in a `content_parity.rs`
// of their own. The reason is the one step 38 gave for sharing the
// walk: the fleet half needs the member list, the eager fence, the
// interpreter resolution and the per-root retry that already live here,
// and a second target would have had to copy all four. A copy of a
// fence is the thing most likely to drift into agreeing with itself.
//
// The Python module *is* different — `importer.content` rather than
// `importer.scanner` — so each script below names its own import, and
// `gate_counts.rs`'s ` drive CPython's `FileScanner`` anchor now counts
// tests that drive both. Named here because that anchor's wording is
// now narrower than what it counts.
// ---------------------------------------------------------------------

/// `ContentStore.read_file_content` over a root and a list of members.
///
/// The member list comes from the **Rust** side and is echoed here,
/// which is [`PY_UNTRACKED`]'s rule and for its reason: step 39's
/// oracle already pins that the two sides agree about membership, so
/// deriving it twice would only let a membership disagreement show up
/// as a content disagreement pointing at the wrong function.
///
/// `config.BLOB_INLINE_THRESHOLD` is deliberately **not** overridden.
/// `content.py` reads it through the module at call time, so this
/// oracle could have set it to something small and cheap — and then it
/// would be testing a threshold no `templedb` run uses. The generated
/// corpus carries two files either side of the real 10 MiB instead.
///
/// Three answers are distinguished, because [`read_file_content`]'s
/// three are not interchangeable: `C` is a record, `N` is the
/// over-threshold `None` that makes `_scan_changes` drop the file
/// silently, and `E` is a raise, which aborts the commit. An oracle
/// that folded `N` and `E` together would be blind to the difference
/// between a lost file and a refused commit.
///
/// The exception names are translated to `io::ErrorKind`'s, for the
/// two kinds that can occur here plus `other`. `IsADirectoryError` is
/// neither of the two in Python and `ErrorKind::IsADirectory` is
/// neither of the two in Rust, so both land in `other` together.
const PY_CONTENT: &str = r#"
import sys, os
from pathlib import Path
from importer.content import ContentStore

out = sys.stdout
h = lambda s: s.encode("utf-8", "surrogateescape").hex()
root = None
for line in sys.stdin:
    tag, _, rest = line.rstrip("\n").partition("\t")
    if tag == "ROOT":
        root = bytes.fromhex(rest).decode("utf-8", "surrogateescape")
        out.write(f"ROOT\t{rest}\n")
        continue
    if tag != "F":
        sys.exit(f"unknown tag {tag!r}")
    rel = bytes.fromhex(rest).decode("utf-8", "surrogateescape")
    try:
        c = ContentStore.read_file_content(Path(os.path.join(root, rel)))
    except FileNotFoundError:
        out.write(f"E\t{rest}\tNotFound\n")
        continue
    except PermissionError:
        out.write(f"E\t{rest}\tPermissionDenied\n")
        continue
    except Exception:
        out.write(f"E\t{rest}\tother\n")
        continue
    if c is None:
        out.write(f"N\t{rest}\n")
        continue
    lc = "-" if c.line_count is None else str(c.line_count)
    enc = "-" if c.encoding is None else c.encoding
    out.write(f"C\t{rest}\t{c.content_type}\t{enc}\t{c.file_size}\t{lc}\t{c.hash_sha256}\n")
"#;

/// `content.py`'s `BINARY_EXTENSIONS`, imported.
///
/// A module constant, so there is nothing to parse out of a source
/// file — unlike `materialize`'s `_SKIP_DIRS`. See [`PY_TABLES`].
const PY_BINARY_EXTENSIONS: &str = r#"
import sys
from importer.content import BINARY_EXTENSIONS
for e in sorted(BINARY_EXTENSIONS):
    sys.stdout.write(e + "\n")
"#;

/// Every code point whose `str.lower()` is pure ASCII and not itself.
///
/// The complete set of ways a non-ASCII character could reach into
/// [`BINARY_EXTENSIONS`](templedb_db::BINARY_EXTENSIONS), which is all
/// ASCII. `str.lower()` and `str::to_lowercase` are both Unicode full
/// lowercasing and are not obviously the same function — `regex`'s
/// `\p{L}` and CPython's `\w` were not, over the same alphabet, and
/// that was step 39's sharpest finding. So this asks for the mapping
/// rather than assuming it.
///
/// Surrogates are **not** skipped. `chr(0xD800)` is a legal `str` in
/// CPython and `char` cannot hold one, so if `.lower()` ever moved a
/// surrogate into ASCII the comparison below would report a code point
/// the port has no answer for — which is the right failure. Today it
/// emits none.
const PY_LOWER: &str = r#"
import sys
out = sys.stdout
for cp in range(0x110000):
    lo = chr(cp).lower()
    if lo != chr(cp) and lo.isascii():
        out.write(f"{cp:X}\t{lo.encode('utf-8').hex()}\n")
"#;

/// What one member's content record renders to, on either side.
///
/// One line per member so that a disagreement is a string diff naming
/// the field, rather than a struct comparison naming the member.
fn render_content(root: &Path, rel: &str) -> String {
    match templedb_db::read_file_content(&root.join(rel)) {
        Err(e) => {
            let kind = match e.kind() {
                std::io::ErrorKind::NotFound => "NotFound",
                std::io::ErrorKind::PermissionDenied => "PermissionDenied",
                _ => "other",
            };
            format!("E\t{kind}")
        }
        Ok(None) => "N".to_string(),
        Ok(Some(c)) => format!(
            "C\t{}\t{}\t{}\t{}\t{}",
            c.content_type(),
            c.encoding().unwrap_or("-"),
            c.file_size,
            match c.line_count() {
                Some(n) => n.to_string(),
                None => "-".to_string(),
            },
            c.hash_sha256
        ),
    }
}

/// Parse [`PY_CONTENT`]'s stream into one map per root, in order.
fn parse_content(text: &str) -> Vec<(String, BTreeMap<String, String>)> {
    let mut out: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    for line in text.lines() {
        let (tag, rest) = line.split_once('\t').expect("a tagged oracle line");
        if tag == "ROOT" {
            out.push((unhex_str(rest), BTreeMap::new()));
            continue;
        }
        let (rel, fields) = match rest.split_once('\t') {
            Some((rel, fields)) => (rel, format!("{tag}\t{fields}")),
            None => (rest, tag.to_string()),
        };
        let entry = out.last_mut().expect("a ROOT line before a member line");
        let previous = entry.1.insert(unhex_str(rel), fields);
        assert!(
            previous.is_none(),
            "the oracle answered twice for one member"
        );
    }
    out
}

/// What the fleet held, for the README rather than for the assertion.
#[derive(Default, Debug)]
struct ContentStats {
    compared: usize,
    text: usize,
    binary: usize,
    /// Text members whose stored size is not their size on disk, which
    /// is exactly the members holding a carriage return.
    translated: usize,
    /// Over the 10 MiB threshold, so `_scan_changes` drops them.
    over_threshold: usize,
    errors: usize,
    /// Members `classify_path` calls a binary asset type and
    /// `BINARY_EXTENSIONS` does not know, so the content store takes
    /// the text branch over them.
    asset_without_binary_extension: usize,
    /// Of those, the ones whose bytes decoded and so were stored as
    /// text.
    asset_stored_as_text: usize,
    /// Of those, the ones that were also newline-translated — which is
    /// binary data stored with its bytes changed.
    asset_translated: usize,
    /// The asset types in the third bucket, named rather than counted,
    /// because the count alone says nothing about which table entry is
    /// missing.
    asset_types: BTreeSet<&'static str>,
}

/// Does this record hold text whose stored length is not the file's?
///
/// Which is to say: did the universal-newline translation move bytes.
/// Shared between the fleet pass and the generated corpus, so that the
/// fleet reporting `0` is a fact about the fleet rather than about this
/// expression — the corpus asserts the same function returns true.
fn is_translated(path: &Path, rendered: &str) -> bool {
    let mut fields = rendered.split('\t');
    if fields.next() != Some("C") || fields.next() != Some("text") {
        return false;
    }
    let stored: u64 = match fields.nth(1).and_then(|s| s.parse().ok()) {
        Some(n) => n,
        None => return false,
    };
    std::fs::metadata(path)
        .map(|m| m.len() != stored)
        .unwrap_or(false)
}

/// Compare one root's members, with no fence. The fence is the
/// caller's.
///
/// `stats` is filled only on the unfenced call, so a retry cannot
/// double-count.
fn compare_content(
    root: &Path,
    py: &BTreeMap<String, String>,
    members: &[templedb_db::ScannedFile],
    stats: Option<&mut ContentStats>,
) -> Verdict {
    let mut notes = Vec::new();
    let mut counted = ContentStats::default();
    for member in members {
        let rel = member.relative_path.as_str();
        let rs = render_content(root, rel);
        match py.get(rel) {
            None => notes.push(format!("{rel}: Python did not answer")),
            Some(theirs) if theirs != &rs => {
                notes.push(format!("{rel}: Python {theirs:?}, port {rs:?}"))
            }
            Some(_) => {}
        }
        counted.compared += 1;
        let asset = templedb_db::BINARY_ASSET_TYPES.contains(&member.file_type)
            && !templedb_db::is_binary_file(&member.file_name);
        if asset {
            counted.asset_without_binary_extension += 1;
            counted.asset_types.insert(member.file_type);
        }
        let translated = is_translated(&root.join(rel), &rs);
        if translated {
            counted.translated += 1;
        }
        match rs.split('\t').next() {
            Some("N") => counted.over_threshold += 1,
            Some("E") => counted.errors += 1,
            _ => {
                if rs.starts_with("C\ttext\t") {
                    counted.text += 1;
                    if asset {
                        counted.asset_stored_as_text += 1;
                        if translated {
                            counted.asset_translated += 1;
                        }
                    }
                } else {
                    counted.binary += 1;
                }
            }
        }
    }
    for rel in py.keys() {
        if !members.iter().any(|m| &m.relative_path == rel) {
            notes.push(format!("{rel}: the port did not ask"));
        }
    }
    if let Some(stats) = stats {
        stats.compared += counted.compared;
        stats.text += counted.text;
        stats.binary += counted.binary;
        stats.translated += counted.translated;
        stats.over_threshold += counted.over_threshold;
        stats.errors += counted.errors;
        stats.asset_without_binary_extension += counted.asset_without_binary_extension;
        stats.asset_stored_as_text += counted.asset_stored_as_text;
        stats.asset_translated += counted.asset_translated;
        stats
            .asset_types
            .extend(counted.asset_types.iter().copied());
    }
    if notes.is_empty() {
        Verdict::Agree
    } else {
        let shown: Vec<String> = notes.iter().take(6).cloned().collect();
        Verdict::Differ(format!("{} differ: {}", notes.len(), shown.join("; ")))
    }
}

/// The Rust side's request for one root: the canonicalised root and the
/// member list, hex-encoded.
fn content_request(scan: &templedb_db::Scan) -> String {
    let mut out = format!(
        "ROOT\t{}\n",
        hex(scan.root.display().to_string().as_bytes())
    );
    for f in &scan.files {
        out.push_str(&format!("F\t{}\n", hex(f.relative_path.as_bytes())));
    }
    out
}

/// Re-check one root between two digests of it, three times. Step 26's
/// fence, narrowed to one row — [`compare_fenced`]'s shape.
fn compare_content_fenced(root: &Path) -> Verdict {
    let mut last = Verdict::Churned;
    for _ in 0..3 {
        let before = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        let Ok(scan) = templedb_db::scan_directory(root) else {
            return Verdict::Vanished;
        };
        let text = run_python(PY_CONTENT, &content_request(&scan));
        let after = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        if before != after {
            continue;
        }
        let Some((_, py)) = parse_content(&text).into_iter().next() else {
            return Verdict::Vanished;
        };
        last = compare_content(root, &py, &scan.files, None);
        if last == Verdict::Agree {
            return last;
        }
    }
    last
}

/// The content record matches CPython's for every member of every tree
/// TempleDB owns.
///
/// The widest input available for this function, and the one that
/// cannot be reasoned about in advance: the fleet holds the files with
/// CRLF line endings, the undecodable ones, and the asset types whose
/// extension `BINARY_EXTENSIONS` does not know. The generated corpus
/// below holds the combinations nobody has.
#[test]
#[ignore = "needs python3, the installed templedb package, the live trees and the live database"]
fn the_content_record_matches_cpythons_on_every_scanned_member() {
    let roots = extant_trees();
    let scans: Vec<Option<templedb_db::Scan>> = roots
        .iter()
        .map(|r| templedb_db::scan_directory(r).ok())
        .collect();
    let listing: String = scans
        .iter()
        .filter_map(|s| s.as_ref())
        .map(content_request)
        .collect();

    let digest_all = || -> Vec<Option<String>> {
        roots
            .iter()
            .map(|r| templedb_db::walk_tree(r).ok().map(|t| t.digest()))
            .collect()
    };
    let before = digest_all();
    let started = Instant::now();
    let text = run_python(PY_CONTENT, &listing);
    let python_elapsed = started.elapsed();
    let after = digest_all();

    let parsed = parse_content(&text);
    let asked: Vec<&PathBuf> = roots
        .iter()
        .zip(scans.iter())
        .filter(|(_, s)| s.is_some())
        .map(|(r, _)| r)
        .collect();
    assert_eq!(
        parsed.len(),
        asked.len(),
        "the oracle answered for {} of {} roots",
        parsed.len(),
        asked.len()
    );

    let mut stats = ContentStats::default();
    let mut agreed = 0usize;
    let mut churned = Vec::new();
    let mut vanished = Vec::new();
    let mut differ = Vec::new();
    let mut answer = 0usize;
    for (i, root) in roots.iter().enumerate() {
        let Some(scan) = scans[i].as_ref() else {
            vanished.push(root.display().to_string());
            continue;
        };
        let (answered, py) = &parsed[answer];
        answer += 1;
        assert_eq!(
            answered,
            &scan.root.display().to_string(),
            "the oracle's roots came back out of order"
        );
        let moved = before[i].is_none() || before[i] != after[i];
        let verdict = if moved {
            compare_content_fenced(root)
        } else {
            match compare_content(&scan.root, py, &scan.files, Some(&mut stats)) {
                Verdict::Differ(_) => compare_content_fenced(root),
                other => other,
            }
        };
        match verdict {
            Verdict::Agree => agreed += 1,
            Verdict::Churned => churned.push(root.display().to_string()),
            Verdict::Vanished => vanished.push(root.display().to_string()),
            Verdict::Differ(note) => differ.push(format!("{}: {note}", root.display())),
        }
    }

    eprintln!(
        "content records: {agreed} agreed, {} differ, {} churned, {} vanished, of {} trees; \
         CPython's pass took {:.1} s",
        differ.len(),
        churned.len(),
        vanished.len(),
        roots.len(),
        python_elapsed.as_secs_f64(),
    );
    eprintln!(
        "content records: {} members compared — {} text, {} binary, {} newline-translated, \
         {} over the 10 MiB threshold, {} unreadable",
        stats.compared,
        stats.text,
        stats.binary,
        stats.translated,
        stats.over_threshold,
        stats.errors,
    );
    eprintln!(
        "content records: {} members are a BINARY_ASSET_TYPE with no BINARY_EXTENSIONS entry \
         ({:?}); {} of those were stored as text and {} of those were also translated",
        stats.asset_without_binary_extension,
        stats.asset_types,
        stats.asset_stored_as_text,
        stats.asset_translated,
    );

    assert!(
        differ.is_empty(),
        "the content record disagrees with CPython's on {} of {} trees:\n  {}\n\
         Each survived three attempts between two digests of the tree, so it is not churn. \
         {agreed} agreed, {} churned, {} vanished.",
        differ.len(),
        roots.len(),
        differ.join("\n  "),
        churned.len(),
        vanished.len()
    );
    assert!(
        agreed * 2 > roots.len(),
        "only {agreed} of {} trees were compared at all; {} churned and {} vanished. \
         That is too few for a pass to mean anything.",
        roots.len(),
        churned.len(),
        vanished.len()
    );
    // Both branches have to have run somewhere, or this passed having
    // tested one of the two things the function does.
    //
    // `> 10_000` and `> 100` until 2026-12-12; 9,037 text and 316
    // binary records on the 30-tree fleet, so the first term was red
    // and the second had 216 of headroom left on a figure that is
    // falling. Both are now the "somewhere" the sentence above claims.
    // The generated-corpus arm below keeps its own `> 100` on each
    // branch and keeps it legitimately: that corpus is this file's
    // input rather than the machine's, which is the whole difference.
    assert!(
        stats.text > 0 && stats.binary > 0,
        "{} text and {} binary records is too few for both branches to have been exercised",
        stats.text,
        stats.binary
    );
}

/// A pseudo-random byte, from the LCG step 39's generated corpus uses.
///
/// Not `rand`: a dependency for a test generator is not a trade this
/// port makes, and a fixed multiplier means the corpus is the same one
/// every run — a generated case that only fails sometimes is worse than
/// no generated case.
fn lcg(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 33
}

/// The generated corpus: a name crossed with a body, plus the two
/// sizes either side of the real threshold, plus a random tail.
fn content_cases() -> Vec<(String, Vec<u8>)> {
    // Every shape of name that changes which branch runs, including the
    // four `pathlib.suffix` shapes CPython 3.14 disagrees with 3.13
    // about and the Kelvin sign, which is the only non-ASCII character
    // that lowercases into ASCII.
    let names = [
        "a.md",
        "a.PNG",
        "a.png",
        "a.jpeg",
        "a.svg",
        "a.txt",
        "a.",
        "a..",
        "..py",
        "....py",
        "a.py",
        "justfile",
        "a.tar.gz",
        "a.gz.tar",
        "a.SQLite3",
        "a.WOFF2",
        "a.mp4",
        "a.nosuchext",
        "a.\u{212A}",
        "a.K",
    ];
    // Every shape of body that changes a stored field: the two newline
    // translations, the characters `splitlines` breaks on that are
    // *not* translated, and four ways to be invalid UTF-8.
    let bodies: [&[u8]; 20] = [
        b"",
        b"hello",
        b"a\n",
        b"a\r\n",
        b"a\r",
        b"\r\r\n",
        b"\n\r",
        b"a\r\nb\rc\nd",
        b"a\x00b",
        b"a\x80b",
        b"\xe2\x82",
        b"\xed\xa0\x80",
        b"\xc0\x80",
        b"\xef\xbb\xbfhi\r\n",
        "h\u{e9}llo\r\n".as_bytes(),
        b"a\x0bb\x0cc\x1cd\x1de\x1ef",
        "a\u{85}b\u{2028}c\u{2029}d".as_bytes(),
        b"\r",
        b"\n",
        b"line1\r\nline2\r\nline3",
    ];
    let mut out = Vec::new();
    for name in names {
        for body in bodies {
            out.push((name.to_string(), body.to_vec()));
        }
    }
    // The threshold itself, which is the one case the fleet cannot be
    // relied on to hold and the one the generated corpus cannot fake
    // cheaply: `config.BLOB_INLINE_THRESHOLD` is read at call time on
    // both sides, so testing it means writing the real 10 MiB.
    let threshold = templedb_db::DEFAULT_INLINE_THRESHOLD as usize;
    out.push(("at-threshold.md".to_string(), vec![b'x'; threshold]));
    out.push((
        "one-over-threshold.md".to_string(),
        vec![b'x'; threshold + 1],
    ));
    out.push(("at-threshold.png".to_string(), vec![0u8; threshold]));
    let mut state = 0x5eed_1234_u64;
    let alphabet: &[u8] = b"abPN.gGzZ\x2emd";
    for _ in 0..600 {
        let len = (lcg(&mut state) % 6 + 1) as usize;
        let mut name: String = (0..len)
            .map(|_| alphabet[(lcg(&mut state) % alphabet.len() as u64) as usize] as char)
            .collect();
        // A name that is `.` or `..` is not a file, and one that is
        // empty cannot be created. Nudge rather than reject, so the
        // corpus size is a constant.
        if name.chars().all(|c| c == '.') {
            name.push('x');
        }
        let body_len = (lcg(&mut state) % 40) as usize;
        let body: Vec<u8> = (0..body_len)
            .map(|_| (lcg(&mut state) % 256) as u8)
            .collect();
        out.push((name, body));
    }
    out
}

/// The content record matches CPython's over the generated corpus.
///
/// The fleet above is live data and holds what it holds; this is where
/// the hypotheses about how the function could be wrong live. Each case
/// is written into its own numbered directory so that the *name* under
/// test is exactly the name — a corpus that prefixed an index onto the
/// file name would be testing a different suffix.
#[test]
#[ignore = "needs python3 and the installed templedb package as the reference oracle"]
fn the_content_record_matches_cpythons_on_generated_cases() {
    let cases = content_cases();
    let root = scratch::claim(
        std::env::temp_dir().join(format!("templedb-content-oracle-{}", std::process::id())),
    );
    let mut rels = Vec::new();
    for (i, (name, body)) in cases.iter().enumerate() {
        let dir = root.join(i.to_string());
        std::fs::create_dir_all(&dir).expect("creating a case directory");
        std::fs::write(dir.join(name), body).expect("writing a case file");
        rels.push(format!("{i}/{name}"));
    }
    let mut request = format!("ROOT\t{}\n", hex(root.display().to_string().as_bytes()));
    for rel in &rels {
        request.push_str(&format!("F\t{}\n", hex(rel.as_bytes())));
    }
    let text = run_python(PY_CONTENT, &request);
    let parsed = parse_content(&text);
    assert_eq!(parsed.len(), 1, "one root was sent");
    let py = &parsed[0].1;

    let mut differ = Vec::new();
    let mut seen_none = 0usize;
    let mut seen_text = 0usize;
    let mut seen_binary = 0usize;
    let mut seen_translated = 0usize;
    for rel in &rels {
        let rs = render_content(&root, rel);
        match py.get(rel.as_str()) {
            None => differ.push(format!("{rel}: Python did not answer")),
            Some(theirs) if theirs != &rs => {
                differ.push(format!("{rel}: Python {theirs:?}, port {rs:?}"))
            }
            Some(_) => {}
        }
        if is_translated(&root.join(rel), &rs) {
            seen_translated += 1;
        }
        match rs.split('\t').next() {
            Some("N") => seen_none += 1,
            Some("C") => {
                if rs.starts_with("C\ttext\t") {
                    seen_text += 1;
                } else {
                    seen_binary += 1;
                }
            }
            _ => {}
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    eprintln!(
        "content cases: {} compared, {} differ — {seen_text} text, {seen_binary} binary, \
         {seen_none} over the threshold, {seen_translated} newline-translated",
        rels.len(),
        differ.len()
    );
    assert!(
        differ.is_empty(),
        "{} of {} generated cases disagree with CPython:\n  {}",
        differ.len(),
        rels.len(),
        differ
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n  ")
    );
    // All three answers have to appear, or the corpus stopped covering
    // what it was built for. The `None` count is 1 and not 2: the
    // at-threshold file is stored and only the one-byte-larger file is
    // dropped, which is the `>` in `file_size > threshold`.
    assert_eq!(seen_none, 1, "the threshold cases did not produce one drop");
    assert!(seen_text > 100 && seen_binary > 100);
    // And the translation counter counts. The fleet pass above reports
    // `0 newline-translated`, which is a fact about this machine's
    // trees and not about `is_translated` — no file under
    // `~/.config/templedb` holds a carriage return. Without this
    // assertion the fleet's 0 would read as coverage while being the
    // absence of it.
    assert!(
        seen_translated > 20,
        "{seen_translated} translated cases, so the counter the fleet pass reports 0 for \
         has not been shown to count anything"
    );
}

/// The 28-entry table is the one `content.py` declares.
#[test]
#[ignore = "needs python3 and the installed templedb package as the reference oracle"]
fn the_binary_extension_table_is_pythons() {
    let text = run_python(PY_BINARY_EXTENSIONS, "");
    let theirs: BTreeSet<&str> = text.lines().collect();
    let ours: BTreeSet<&str> = templedb_db::BINARY_EXTENSIONS.iter().copied().collect();
    assert_eq!(
        ours.len(),
        templedb_db::BINARY_EXTENSIONS.len(),
        "the port's table holds a duplicate, which a set comparison would hide"
    );
    assert_eq!(
        theirs, ours,
        "BINARY_EXTENSIONS disagrees with `importer.content`'s"
    );
    // The two tables that both answer "is this binary" must not have
    // been merged upstream, because the port carries them as two and a
    // merge would change which files a commit stores as bytes.
    let assets: BTreeSet<&str> = templedb_db::BINARY_ASSET_TYPES.iter().copied().collect();
    assert!(
        assets.is_disjoint(&ours),
        "BINARY_ASSET_TYPES and BINARY_EXTENSIONS now share an entry, so one of them has \
         changed shape: the first holds file *types* and the second holds *extensions*"
    );
}

/// The complete list of code points that lowercase into ASCII is the
/// same on both sides, and it is the 27 the port's comment claims.
///
/// Step 39 asked this question about `\w` and `\s` and found 4,382
/// disagreements, all on code points CPython has not assigned. It is
/// the same question — two Unicode tables of different vintages — and
/// here the answer is zero, which is worth pinning rather than
/// assuming: `is_binary_file` lowercases before the lookup, and a code
/// point one side folds into ASCII and the other does not is the only
/// way that step can disagree.
#[test]
#[ignore = "needs python3 and the installed templedb package as the reference oracle"]
fn the_code_points_that_lowercase_into_ascii_are_the_same_on_both_sides() {
    let text = run_python(PY_LOWER, "");
    let mut theirs: BTreeMap<u32, String> = BTreeMap::new();
    for line in text.lines() {
        let (cp, lowered) = line.split_once('\t').expect("a tab-separated mapping");
        theirs.insert(
            u32::from_str_radix(cp, 16).expect("a hex code point"),
            unhex_str(lowered),
        );
    }
    let mut ours: BTreeMap<u32, String> = BTreeMap::new();
    for cp in 0..0x11_0000u32 {
        // `None` is a surrogate, which `char` cannot hold. Python's
        // `.lower()` is the identity on those, so it emits nothing for
        // them and an absence here is agreement.
        let Some(ch) = char::from_u32(cp) else {
            continue;
        };
        let lowered = ch.to_lowercase().collect::<String>();
        if lowered != ch.to_string() && lowered.is_ascii() {
            ours.insert(cp, lowered);
        }
    }
    let only_theirs: Vec<u32> = theirs
        .keys()
        .filter(|k| !ours.contains_key(k))
        .copied()
        .collect();
    let only_ours: Vec<u32> = ours
        .keys()
        .filter(|k| !theirs.contains_key(k))
        .copied()
        .collect();
    let disagree: Vec<u32> = theirs
        .iter()
        .filter(|(k, v)| ours.get(k).map(|o| o != *v).unwrap_or(false))
        .map(|(k, _)| *k)
        .collect();
    eprintln!(
        "lowercase into ASCII: {} code points on CPython's side, {} on the port's, \
         {} only CPython's, {} only the port's, {} mapped differently",
        theirs.len(),
        ours.len(),
        only_theirs.len(),
        only_ours.len(),
        disagree.len()
    );
    assert!(
        only_theirs.is_empty() && only_ours.is_empty() && disagree.is_empty(),
        "the two lowercase tables disagree: {only_theirs:?} only CPython's, \
         {only_ours:?} only the port's, {disagree:?} mapped differently"
    );
    // And the set is the one `content.rs`'s comment names, which is
    // what bounds the claim that the lowercase cannot move an answer:
    // no entry in BINARY_EXTENSIONS ends in `k`, so the one non-letter
    // in here reaches nothing.
    let expected: BTreeSet<u32> = ('A'..='Z').map(|c| c as u32).chain([0x212A]).collect();
    assert_eq!(
        ours.keys().copied().collect::<BTreeSet<u32>>(),
        expected,
        "the set of code points that fold into ASCII has changed"
    );
}

// ---------------------------------------------------------------------
// Step 42: `CommitCommand._scan_changes`, the workspace diff.
//
// The fifth consumer of this file's machinery, and the first that has
// to fence a **database** as well as a tree. Everything above is a
// function of bytes on disk; `scan_changes` reads `project_files`,
// `file_contents`, `content_blobs` and `checkouts` as well, and both
// sides read the *live* SQLite file rather than a copy.
//
// A copy was the obvious alternative and was rejected on cost rather
// than on principle: the file is ~500 MB plus its `-wal` and `-shm`,
// step 31's technique exists because a *write*'s stdout cannot be
// measured any other way, and nothing here writes. What a copy would
// have bought is exactly what the fingerprint below buys — a guarantee
// that the two sides were asked about one database — and the
// fingerprint is 2,446 rows where the copy is half a gigabyte.
//
// The fence is therefore two-dimensional: a tree digest per root, as
// above, *and* a fingerprint of every database row the answer depends
// on. Either moving is churn rather than a difference, which is step
// 26's argument applied to a second substrate. The pleasing part is
// that both halves are this port's own deliverables — step 38's digest
// and step 42's own reads.
// ---------------------------------------------------------------------

/// `_scan_changes` over a list of `(root, project_id)` pairs.
///
/// Python's stdout is **captured** for the duration of the call and
/// re-emitted as one hex field, because `_scan_changes` prints: the
/// `lost` warning is a `print` block inside the function, not a
/// `logger` call, so it would otherwise corrupt this protocol.
///
/// # The `lost` list is checked twice, and the two checks pin each other
///
/// `lost` is a local that `_scan_changes` never returns, and its print
/// shows only the first ten paths. So the two things worth asserting —
/// that the *set* agrees and that the *rendering* agrees — cannot both
/// come from one field:
///
/// * The `L` lines are the full list, and the one line of Python
///   restated anywhere in this file: `[p for p in
///   scanner.skipped_files if p not in db_by_path]`, over the
///   scanner's own state and the repository's own method. Restating is
///   against this file's rule, and the rule's reason — a transcribed
///   oracle only proves two transcriptions agree — is what the second
///   check answers.
/// * The `P` field is what Python *printed*, computed by Python from
///   its own `lost`. Its header carries `len(lost)`, so if the restated
///   filter above were wrong the two would disagree on the count.
///
/// The Rust side therefore compares the sorted `L` lines against
/// `Changes::lost` and compares
/// [`templedb_db::render_lost`] of the `L` lines **in Python's order**
/// against `P`. That factors the ordering divergence out of the
/// renderer check instead of hiding it: `skipped_files` is `os.walk`
/// order and `Changes::lost` is sorted, so which ten a tree with more
/// than ten lost paths prints genuinely differs. Measured below.
///
/// `logger.warning` goes to stderr by TempleDB's own default — its
/// docstring says stdout is reserved for stdio protocol servers — so
/// the two suppressions that log rather than print stay out of the way.
///
/// The exception arm reports a type name and nothing else. A message
/// would name a path and the two implementations word their errors
/// differently anyway, so what is compared is whether the scan raised,
/// which is the difference `commit()` acts on: an exception there is
/// caught by the outer handler and becomes exit 1.
const PY_SCAN_CHANGES: &str = r#"
import sys, io
from pathlib import Path
from cli.commands.commit import CommitCommand
from importer.scanner import FileScanner

real = sys.stdout
h = lambda s: s.encode("utf-8", "surrogateescape").hex()
u = lambda s: bytes.fromhex(s).decode("utf-8", "surrogateescape")

cmd = CommitCommand()

for line in sys.stdin:
    line = line.rstrip("\n")
    if not line:
        continue
    tag, _, payload = line.partition("\t")
    if tag != "ROOT":
        continue
    hexroot, _, pid = payload.partition("\t")
    root = u(hexroot)
    pid = int(pid)
    real.write("R\t" + hexroot + "\t" + str(pid) + "\n")
    buf = io.StringIO()
    err = None
    try:
        cmd.scanner = FileScanner(Path(root))
        sys.stdout = buf
        changes = cmd._scan_changes(pid, Path(root))
    except Exception as e:
        err = type(e).__name__
    finally:
        sys.stdout = real
    if err is not None:
        real.write("X\t" + h(err) + "\n")
        real.flush()
        continue
    real.write("T\t" + str(getattr(cmd, "_tracked_count", -1)) + "\n")
    for c in changes["added"]:
        real.write("A\t" + h(c.file_path) + "\t" + c.content.hash_sha256 + "\n")
    for c in changes["modified"]:
        real.write("M\t" + h(c.file_path) + "\t" + (c.old_hash or "-")
                   + "\t" + c.content.hash_sha256 + "\n")
    for c in changes["deleted"]:
        real.write("D\t" + h(c.file_path) + "\t" + (c.old_hash or "-") + "\n")
    # `_drop_deletion_debris`'s record, which `_scan_changes` leaves on
    # the command object rather than returning. Read with `getattr` and
    # the same default `commit()` uses, so a reference that stopped
    # setting it reports an empty list here instead of raising — the
    # difference between "CPython dropped nothing" and "this protocol
    # broke" belongs in the comparison, not in a traceback.
    for p in getattr(cmd, "_deletion_debris", []):
        real.write("B\t" + h(p) + "\n")
    tracked_paths = {f["file_path"] for f in
                     cmd.file_repo.get_files_for_project(pid, include_content=False)}
    for p in cmd.scanner.skipped_files:
        if p not in tracked_paths:
            real.write("L\t" + h(p) + "\n")
    printed = buf.getvalue()
    if printed:
        real.write("P\t" + h(printed) + "\n")
    real.flush()
"#;

/// One root's answer from [`PY_SCAN_CHANGES`].
#[derive(Debug, Default, PartialEq, Eq)]
struct PyChanges {
    root: String,
    project_id: i64,
    /// `None` when the scan raised; the string is the exception's type.
    raised: Option<String>,
    tracked: i64,
    /// `(relative_path, new_hash)`, as sent.
    added: Vec<(String, String)>,
    /// `(relative_path, old_hash, new_hash)`, as sent.
    modified: Vec<(String, String, String)>,
    /// `(relative_path, old_hash)`, as sent.
    deleted: Vec<(String, String)>,
    /// `self._deletion_debris`: the additions `_drop_deletion_debris`
    /// took back out, already `sorted()` by upstream.
    debris: Vec<String>,
    /// The full `lost` list, in `os.walk` order.
    lost: Vec<String>,
    /// Whatever `_scan_changes` printed, which is the `lost` block or
    /// nothing at all.
    printed: String,
}

fn parse_scan_changes(text: &str) -> Vec<PyChanges> {
    let mut out: Vec<PyChanges> = Vec::new();
    for line in text.lines() {
        let (tag, payload) = line.split_once('\t').unwrap_or((line, ""));
        match tag {
            "R" => {
                let (root, pid) = payload.split_once('\t').expect("an R line's two fields");
                out.push(PyChanges {
                    root: unhex_str(root),
                    project_id: pid.parse().expect("a numeric project id"),
                    ..PyChanges::default()
                });
            }
            "X" => out.last_mut().expect("an X before any R").raised = Some(unhex_str(payload)),
            "T" => {
                out.last_mut().expect("a T before any R").tracked =
                    payload.parse().expect("a numeric tracked count")
            }
            "A" => {
                let (rel, hash) = payload.split_once('\t').expect("an A line's two fields");
                out.last_mut()
                    .expect("an A before any R")
                    .added
                    .push((unhex_str(rel), hash.to_string()));
            }
            "M" => {
                let mut f = payload.split('\t');
                let rel = unhex_str(f.next().expect("an M line's path"));
                let old = f.next().expect("an M line's old hash").to_string();
                let new = f.next().expect("an M line's new hash").to_string();
                out.last_mut()
                    .expect("an M before any R")
                    .modified
                    .push((rel, old, new));
            }
            "D" => {
                let (rel, hash) = payload.split_once('\t').expect("a D line's two fields");
                out.last_mut()
                    .expect("a D before any R")
                    .deleted
                    .push((unhex_str(rel), hash.to_string()));
            }
            "B" => out
                .last_mut()
                .expect("a B before any R")
                .debris
                .push(unhex_str(payload)),
            "L" => out
                .last_mut()
                .expect("an L before any R")
                .lost
                .push(unhex_str(payload)),
            "P" => out.last_mut().expect("a P before any R").printed = unhex_str(payload),
            other => panic!("unknown scan-changes tag {other:?}"),
        }
    }
    out
}

/// The `(project_id, directory)` pairs to scan.
///
/// Taken from the `checkouts` table rather than from the filesystem,
/// which is the opposite call to [`extant_trees`]'s and is right for
/// the opposite reason. That one enumerates directories because the
/// table does not describe the tree root and a test that asked the
/// table would skip the trees the table is wrong about. This one needs
/// a *project id* per directory, and the table is the only thing that
/// knows which project a tree belongs to — it is also the exact pairing
/// `templedb commit <slug> <dir>` is given, and the only pairing for
/// which the blob-age discriminator has a `checkout_at` to compare
/// against.
///
/// **Plus one crossed pair per project**, which is the other half of
/// the corpus and not a flourish: every registered pair resolves a
/// `checkouts` row, so without the crossed pairs the branch where
/// `get_by_path` finds nothing — and every absence is therefore a
/// deletion — would never be asked of CPython at all. A crossed pair
/// is a real tree with the *wrong* project's id, which is also the
/// shape of the mistake the mass-deletion guard exists for: a path that
/// was never this project's root makes every tracked file look deleted.
fn scan_corpus(store: &templedb_db::SqliteStore) -> Vec<(i64, PathBuf)> {
    use templedb_db::Store as _;
    let rows = store
        .query(
            "SELECT project_id, checkout_path FROM checkouts ORDER BY id",
            &[],
        )
        .expect("the live checkouts table must be readable");
    let mut pairs: Vec<(i64, PathBuf)> = Vec::new();
    for r in &rows {
        let pid = r.get_i64(0).expect("project_id is NOT NULL");
        let path = PathBuf::from(r.get_string(1).expect("checkout_path is NOT NULL"));
        if path.is_dir() {
            pairs.push((pid, path));
        }
    }
    assert!(
        pairs.len() > 20,
        "only {} of {} checkout rows name an extant directory, which is too few \
         to be this machine",
        pairs.len(),
        rows.len()
    );

    // One crossed pair per project, built deterministically: the
    // projects in id order, each project's first extant tree, paired
    // with the *next* project's id. `Date.now`-free and
    // `Math.random`-free by construction, because a corpus that
    // differed between the two sides' runs would be unfenceable.
    let mut projects: Vec<i64> = pairs.iter().map(|(p, _)| *p).collect();
    projects.sort_unstable();
    projects.dedup();
    let crossed: Vec<(i64, PathBuf)> = projects
        .iter()
        .enumerate()
        .filter_map(|(i, _)| {
            let owner = projects[i];
            let borrower = projects[(i + 1) % projects.len()];
            if owner == borrower {
                return None;
            }
            let tree = pairs.iter().find(|(p, _)| *p == owner)?.1.clone();
            Some((borrower, tree))
        })
        .collect();
    pairs.extend(crossed);
    pairs
}

/// The corpus without any directory that encloses another in it.
///
/// The table holds two old rows for `edit-workspaces/<slug>`, the parent of
/// every session's tree. Committing one is a mistake, not a scan anybody
/// asks for, and bza's held 34,184 files across its copies: the workspace
/// diff test had stopped finishing. The prune test keeps them, because its
/// nested rule needs them, so nothing here goes unasked.
fn without_parents(mut corpus: Vec<(i64, PathBuf)>) -> Vec<(i64, PathBuf)> {
    let all: Vec<PathBuf> = corpus.iter().map(|(_, p)| p.clone()).collect();
    corpus.retain(|(_, p)| !all.iter().any(|o| o != p && o.starts_with(p)));
    corpus
}

/// Everything in the database that `scan_changes` can read, as one
/// string.
///
/// The database half of the fence. `(file_path, content_hash)` per
/// project covers both tables the assembly compares against, and
/// `checkout_at` per pair covers the discriminator's other input.
/// `content_blobs.created_at` needs no entry of its own: it is keyed by
/// a hash, so a row's creation date cannot change without the hash
/// changing, and the hash is in here.
///
/// A string rather than a digest, because a mismatch wants to be
/// readable — and 2,446 live active rows is about 200 KB, which is
/// cheaper than the comparison it replaces.
fn db_fingerprint(store: &templedb_db::SqliteStore, corpus: &[(i64, PathBuf)]) -> String {
    let mut projects: Vec<i64> = corpus.iter().map(|(p, _)| *p).collect();
    projects.sort_unstable();
    projects.dedup();
    let mut out = String::new();
    for pid in projects {
        for f in templedb_db::tracked_files(store, pid).expect("the live subset must be readable") {
            out.push_str(&format!(
                "{pid}\t{}\t{}\n",
                f.file_path,
                f.content_hash.as_deref().unwrap_or("-")
            ));
        }
    }
    for (pid, path) in corpus {
        let at = templedb_db::checkout_at(store, *pid, &path.to_string_lossy())
            .expect("the live checkouts table must be readable");
        out.push_str(&format!(
            "@{pid}\t{}\t{}\n",
            path.display(),
            at.as_deref().unwrap_or("-")
        ));
    }
    out
}

/// The stdin block for one pair.
fn scan_changes_request(pid: i64, root: &Path) -> String {
    format!(
        "ROOT\t{}\t{pid}\n",
        hex(root.display().to_string().as_bytes())
    )
}

/// Compare one pair's answer. No fence; the fence is the caller's.
fn compare_scan_changes(
    store: &templedb_db::SqliteStore,
    pid: i64,
    root: &Path,
    py: &PyChanges,
) -> Verdict {
    let mine = templedb_db::scan_changes(store, pid, root);
    match (&mine, &py.raised) {
        (Err(_), Some(_)) => return Verdict::Agree,
        (Err(e), None) => {
            return Verdict::Differ(format!("this port raised {e:#} and CPython did not"))
        }
        (Ok(_), Some(kind)) => {
            return Verdict::Differ(format!("CPython raised {kind} and this port did not"))
        }
        (Ok(_), None) => {}
    }
    let mine = mine.expect("the Ok arm");

    if mine.tracked_count as i64 != py.tracked {
        return Verdict::Differ(format!(
            "tracked_count {} mine, {} theirs",
            mine.tracked_count, py.tracked
        ));
    }

    // `added` and `modified` are compared as **sorted** lists and
    // `deleted` as an exact one, and the asymmetry is the finding
    // rather than a convenience. Python builds the first two by
    // iterating `os.walk`'s output, so their order is the filesystem's;
    // it builds `deleted` by iterating a dict whose insertion order is
    // the query's `ORDER BY pf.file_path`. So one of the three has an
    // order that is upstream's answer and two have an order that is
    // upstream's inode layout. This port sorts all three — see
    // `scan.rs` — which is a real divergence in what `commit()` prints,
    // and the only honest comparison for the two unordered lists is
    // after a sort.
    let mut their_added = py.added.clone();
    their_added.sort();
    let my_added: Vec<(String, String)> = mine
        .added
        .iter()
        .map(|c| {
            (
                c.file_path.clone(),
                c.content
                    .as_ref()
                    .expect("an addition carries content")
                    .hash_sha256
                    .clone(),
            )
        })
        .collect();
    if my_added != their_added {
        return Verdict::Differ(describe_pairs("added", &my_added, &their_added));
    }

    let mut their_modified = py.modified.clone();
    their_modified.sort();
    let my_modified: Vec<(String, String, String)> = mine
        .modified
        .iter()
        .map(|c| {
            (
                c.file_path.clone(),
                c.old_hash.clone().unwrap_or_else(|| "-".to_string()),
                c.content
                    .as_ref()
                    .expect("a modification carries content")
                    .hash_sha256
                    .clone(),
            )
        })
        .collect();
    if my_modified != their_modified {
        let mine_s: Vec<String> = my_modified.iter().map(|t| format!("{t:?}")).collect();
        let theirs_s: Vec<String> = their_modified.iter().map(|t| format!("{t:?}")).collect();
        return Verdict::Differ(describe_strings("modified", &mine_s, &theirs_s));
    }

    let my_deleted: Vec<(String, String)> = mine
        .deleted
        .iter()
        .map(|c| {
            (
                c.file_path.clone(),
                c.old_hash.clone().unwrap_or_else(|| "-".to_string()),
            )
        })
        .collect();
    if my_deleted != py.deleted {
        return Verdict::Differ(describe_pairs("deleted", &my_deleted, &py.deleted));
    }

    // `_deletion_debris`, compared **exactly** and not after a sort,
    // which is the one list in this function that can be: upstream
    // writes `sorted(debris)` and `Changes::deleted_debris` sorts too,
    // so an order difference here is a real difference rather than
    // `os.walk`'s. Step 68's, and the arm that found the call site was
    // missing — the port put this tree's `added` where CPython put
    // debris, so `added` differed and this field was absent on one
    // side.
    if mine.deleted_debris != py.debris {
        return Verdict::Differ(describe_strings(
            "deleted_debris",
            &mine.deleted_debris,
            &py.debris,
        ));
    }

    // The `lost` set, in full. Sorted on both sides, because this port
    // sorts and `skipped_files` is `os.walk` order — the divergence is
    // measured by the caller rather than tolerated here.
    let mut their_lost = py.lost.clone();
    their_lost.sort();
    if mine.lost != their_lost {
        return Verdict::Differ(describe_strings("lost", &mine.lost, &their_lost));
    }

    // And the rendering, against the bytes Python actually printed,
    // over Python's own list in Python's own order. Empty on both sides
    // is the common case and is still an assertion: a port that printed
    // a block where Python prints nothing fails here.
    let mut rendered = templedb_db::render_lost(&py.lost).join("\n");
    if !rendered.is_empty() {
        rendered.push('\n');
    }
    if rendered != py.printed {
        return Verdict::Differ(format!(
            "the lost warning renders differently:\n    mine   {:?}\n    theirs {:?}",
            rendered, py.printed
        ));
    }

    Verdict::Agree
}

fn describe_pairs(label: &str, mine: &[(String, String)], theirs: &[(String, String)]) -> String {
    let mine_s: Vec<String> = mine.iter().map(|t| format!("{t:?}")).collect();
    let theirs_s: Vec<String> = theirs.iter().map(|t| format!("{t:?}")).collect();
    describe_strings(label, &mine_s, &theirs_s)
}

fn describe_strings(label: &str, mine: &[String], theirs: &[String]) -> String {
    let mine_set: BTreeSet<&String> = mine.iter().collect();
    let theirs_set: BTreeSet<&String> = theirs.iter().collect();
    let only_mine: Vec<&&String> = mine_set.difference(&theirs_set).take(5).collect();
    let only_theirs: Vec<&&String> = theirs_set.difference(&mine_set).take(5).collect();
    if only_mine.is_empty() && only_theirs.is_empty() {
        return format!(
            "{label}: the same {} entries in a different order",
            mine.len()
        );
    }
    format!(
        "{label}: {} mine ({} total) {only_mine:?}, {} theirs ({} total) {only_theirs:?}",
        mine_set.difference(&theirs_set).count(),
        mine.len(),
        theirs_set.difference(&mine_set).count(),
        theirs.len()
    )
}

/// [`compare_scan_changes`] between two tree digests *and* two database
/// fingerprints, three times.
fn compare_scan_changes_fenced(store: &templedb_db::SqliteStore, pid: i64, root: &Path) -> Verdict {
    let one = [(pid, root.to_path_buf())];
    let mut last = Verdict::Churned;
    for _ in 0..3 {
        let tree_before = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        let db_before = db_fingerprint(store, &one);
        let text = run_python(PY_SCAN_CHANGES, &scan_changes_request(pid, root));
        let db_after = db_fingerprint(store, &one);
        let tree_after = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        if tree_before != tree_after || db_before != db_after {
            continue;
        }
        let Some(py) = parse_scan_changes(&text).into_iter().next() else {
            return Verdict::Vanished;
        };
        last = compare_scan_changes(store, pid, root, &py);
        if last == Verdict::Agree {
            return last;
        }
    }
    last
}

/// The workspace diff matches CPython's on every registered tree, plus
/// one crossed pair per project.
///
/// The live-data half of step 5's evidence, and the widest oracle in
/// this file: it is the only one whose answer is a function of four
/// tables *and* a tree, so it is the only one that could be wrong
/// because of a join. The hermetic tests in `scan.rs` state each of the
/// four deletion causes once; this asks whether the assembly over them
/// still answers what upstream answers on real trees with real
/// staleness in them.
///
/// Two of the four causes are unreachable here and are named rather
/// than left to be inferred from a pass: **0 of the live database's
/// 2,446 active rows are path-only**, so cause 3 is hermetic-only
/// today, and nothing on this machine is over the 10 MiB inline
/// threshold. Cause 4 is very much live — 16,770 `(checkout, file)`
/// pairs have a blob newer than the tree — and cause 2 is what every
/// `.gitignore`d tracked file produces.
///
/// # The arm that caught upstream moving, 2026-12-12
///
/// This is the only check in this tree that would have noticed, and
/// the only reason it did is that it compares against the *installed*
/// `templedb` rather than against a transcription of it. Upstream added
/// `_drop_deletion_debris` to `_scan_changes` on 2026-12-11 and this
/// port did not have it; the arm went red on **8 of 42 pairs** the next
/// day, each one the same path — `frontend/components/upload/
/// BrowseTab.tsx`, deleted from `bza` at commit 2246 and still sitting
/// in the canonical tree and seven edit workspaces. Every pair was a
/// disagreement about `added`, which is the symptom; the cause was a
/// field CPython filled and this port had no name for. See step 68.
///
/// The `B` lines and the `deleted_debris` comparison were added in the
/// same step, and the order of those two facts is the point: the
/// divergence was visible *before* the field existed, because
/// suppressing an addition changes `added`. A port that had grown the
/// field without the comparison would still have been caught here. What
/// the comparison adds is the ability to fail on the *reason* rather
/// than on the consequence — a port that dropped the right paths and
/// recorded nothing would agree about `added` and print no warning.
#[test]
#[ignore = "needs python3, the installed templedb package, the live database and the live trees"]
fn the_workspace_diff_matches_cpythons_on_every_registered_tree() {
    let store =
        templedb_db::SqliteStore::open_ro(&templedb_db::db_path().expect("a database path"))
            .expect("the live SQLite database must be readable");
    let corpus = without_parents(scan_corpus(&store));
    let listing: String = corpus
        .iter()
        .map(|(pid, root)| scan_changes_request(*pid, root))
        .collect();

    let digest_all = || -> Vec<Option<String>> {
        corpus
            .iter()
            .map(|(_, r)| templedb_db::walk_tree(r).ok().map(|t| t.digest()))
            .collect()
    };
    let tree_before = digest_all();
    let db_before = db_fingerprint(&store, &corpus);
    let t_scan = Instant::now();
    let text = run_python(PY_SCAN_CHANGES, &listing);
    let oracle_elapsed = t_scan.elapsed();
    let db_after = db_fingerprint(&store, &corpus);
    let tree_after = digest_all();
    let db_moved = db_before != db_after;

    let parsed = parse_scan_changes(&text);
    assert_eq!(
        parsed.len(),
        corpus.len(),
        "the oracle answered for {} of {} pairs",
        parsed.len(),
        corpus.len()
    );

    let mut agreed = 0usize;
    let mut churned = Vec::new();
    let mut vanished = Vec::new();
    let mut differ = Vec::new();
    let mut raised = 0usize;
    let mut tracked_total = 0i64;
    let (mut n_added, mut n_modified, mut n_deleted, mut n_lost) = (0usize, 0usize, 0usize, 0usize);
    let mut pairs_with_deletions = 0usize;
    let mut lost_reordered = 0usize;
    let mut lost_reordered_over_ten = 0usize;
    // Step 68's premise, printed and not asserted. The live exposure of
    // the fourth suppression is one path in eight bza trees today and
    // was zero yesterday, so a floor here would be a remembered volume
    // of exactly the kind step 67 spent a gate on. What owns this
    // input is `scan.rs`'s three hermetic tests; what this counts is
    // whether the live fleet happened to supply the category too.
    let (mut n_debris, mut pairs_with_debris) = (0usize, 0usize);
    for (i, (pid, root)) in corpus.iter().enumerate() {
        let py = &parsed[i];
        assert_eq!(
            (&py.root, py.project_id),
            (&root.display().to_string(), *pid),
            "the oracle's pairs came back out of order"
        );
        if py.raised.is_some() {
            raised += 1;
        }
        tracked_total += py.tracked;
        n_added += py.added.len();
        n_modified += py.modified.len();
        n_deleted += py.deleted.len();
        if !py.deleted.is_empty() {
            pairs_with_deletions += 1;
        }
        if !py.printed.is_empty() {
            n_lost += 1;
        }
        n_debris += py.debris.len();
        if !py.debris.is_empty() {
            pairs_with_debris += 1;
        }
        // How wide the ordering divergence actually is: a pair whose
        // `lost` list is the same set in a different order is a pair
        // whose printed block differs on real data. Counted rather than
        // asserted about, because it is a fact about this machine's
        // trees.
        let mut sorted = py.lost.clone();
        sorted.sort();
        if sorted != py.lost {
            lost_reordered += 1;
            if py.lost.len() > 10 {
                lost_reordered_over_ten += 1;
            }
        }
        let tree_moved = tree_before[i].is_none() || tree_before[i] != tree_after[i];
        let verdict = if tree_moved || db_moved {
            compare_scan_changes_fenced(&store, *pid, root)
        } else {
            match compare_scan_changes(&store, *pid, root, py) {
                Verdict::Differ(_) => compare_scan_changes_fenced(&store, *pid, root),
                other => other,
            }
        };
        match verdict {
            Verdict::Agree => agreed += 1,
            Verdict::Churned => churned.push(root.display().to_string()),
            Verdict::Vanished => vanished.push(root.display().to_string()),
            Verdict::Differ(note) => {
                differ.push(format!("{} (project {pid}): {note}", root.display()))
            }
        }
    }

    eprintln!(
        "scan_changes: {agreed} agreed, {} differ, {} churned, {} vanished, of {} pairs \
         ({} answered); {tracked_total} tracked rows read, {n_added} added, \
         {n_modified} modified, {n_deleted} deleted across {pairs_with_deletions} pairs, \
         {n_debris} debris additions dropped across {pairs_with_debris} pairs, \
         {n_lost} pairs printed a lost warning of which {lost_reordered} are a set CPython \
         walks in a different order than this port sorts it \
         ({lost_reordered_over_ten} of those hold more than ten, so the printed ten differ \
         in membership and not only in order), {raised} raised on both sides; \
         the database {} during the batch; oracle {:.1} s",
        differ.len(),
        churned.len(),
        vanished.len(),
        corpus.len(),
        parsed.len(),
        if db_moved { "moved" } else { "held still" },
        oracle_elapsed.as_secs_f64(),
    );

    assert!(
        differ.is_empty(),
        "the workspace diff disagrees with CPython's on {} of {} pairs:\n  {}\n\
         Each survived three attempts between two tree digests and two database \
         fingerprints, so it is not churn. {agreed} agreed, {} churned, {} vanished.",
        differ.len(),
        corpus.len(),
        differ.join("\n  "),
        churned.len(),
        vanished.len()
    );
    assert!(
        agreed * 2 > corpus.len(),
        "only {agreed} of {} pairs were compared at all; {} churned and {} vanished. \
         That is too few for a pass to mean anything.",
        corpus.len(),
        churned.len(),
        vanished.len()
    );
    // The three lists and the suppression the crossed pairs exist for
    // all have to have been non-empty somewhere, or this passed by
    // comparing empty vectors. `n_deleted` is the one that needs the
    // crossed pairs: a registered tree in sync has none.
    assert!(
        tracked_total > 10_000 && n_added > 100 && n_deleted > 100,
        "{tracked_total} tracked rows, {n_added} added, {n_modified} modified, \
         {n_deleted} deleted — too little for the assembly to have been exercised"
    );
}

// ---------------------------------------------------------------------
// Step 7 of the tree layer: `classify_edit_tree`, the prune's verdict
// ---------------------------------------------------------------------

/// `CheckoutRepository.classify_edit_tree` over one `(project, tree)`
/// pair.
///
/// # This is the first oracle in this port with three substrates
///
/// `scan_changes`'s oracle fences a tree and a database. This one has a
/// **third** input and it is the expensive one: `_split_git_deletion_debris`
/// runs `git cat-file`, `git log --diff-filter=D` and `git show` in the
/// project's *canonical* checkout, which is a different directory from
/// the tree being classified and one this test does not otherwise touch.
/// So the fence has a third dimension — see [`classify_fingerprint`],
/// which carries each canonical repository's `HEAD`.
///
/// Measured 2026-11-24, that half is not a corner: of **3,388 debris
/// classifications across the corpus, 742 come from the database pass
/// and 2,646 from git**, over **5,146 candidates** handed to it in 112
/// calls. A port that skipped the git pass would have called 2,646
/// paths work and kept trees this command exists to retire.
///
/// # Every field is sent, and three of them are compared as sets
///
/// `stale`, `has_work` and `absent` come from a query with no
/// `ORDER BY`, so their order is the plan's. This port sorts them —
/// which changes what `admin checkout-gc` prints, because it shows
/// `has_work[:3]` — and the comparison below is therefore after a sort
/// on both sides. **395 of 771** of those lists come back from CPython
/// in an order that is not path order, so the divergence is live rather
/// than theoretical.
///
/// `untracked`, `deleted_debris` and `nested_checkouts` are compared
/// **exactly**, and that asymmetry is the point rather than an
/// inconsistency. All three have a defined order upstream:
/// `untracked` and `deleted_debris` derive from `_untracked_in_tree`,
/// which sorts, and `nested_checkouts` is `sorted(...)` outright. So
/// `deleted_debris` is two concatenated ascending runs — the database
/// pass's findings, then git's — and 51 of the 257 pairs hold one that
/// is not in sorted order. Reproducing it exactly costs nothing and
/// pins which three `checkout-gc` prints; sorting it would have been a
/// divergence with no argument behind it.
///
/// The verdict and `error` are compared as strings, because both are
/// output: `vcs_service` logs the verdict word and `checkout-gc` prints
/// the error text verbatim.
const PY_CLASSIFY: &str = r#"
import sys
from repositories.checkout_repository import CheckoutRepository

h = lambda s: s.encode("utf-8", "surrogateescape").hex()
u = lambda s: bytes.fromhex(s).decode("utf-8", "surrogateescape")
d = lambda v: "-" if v is None else h(v)

repo = CheckoutRepository()

for line in sys.stdin:
    line = line.rstrip("\n")
    if not line:
        continue
    tag, _, payload = line.partition("\t")
    if tag != "ROOT":
        continue
    hexroot, _, pid = payload.partition("\t")
    root = u(hexroot)
    pid = int(pid)
    sys.stdout.write("R\t" + hexroot + "\t" + str(pid) + "\n")
    try:
        v = repo.classify_edit_tree(pid, root)
    except Exception as e:
        sys.stdout.write("X\t" + h(type(e).__name__) + "\n")
        sys.stdout.flush()
        continue
    sys.stdout.write("C\t" + h(v["checkout_path"]) + "\n")
    sys.stdout.write("V\t" + h(v["verdict"]) + "\n")
    if v.get("error"):
        sys.stdout.write("E\t" + h(v["error"]) + "\n")
    for f in v["stale"]:
        sys.stdout.write("S\t" + h(f["file_path"]) + "\t"
                         + d(f["tree_blob_created"]) + "\t"
                         + d(f["db_blob_created"]) + "\n")
    for f in v["has_work"]:
        sys.stdout.write("W\t" + h(f["file_path"]) + "\t"
                         + d(f["tree_blob_created"]) + "\t"
                         + d(f["db_blob_created"]) + "\n")
    for p in v["absent"]:
        sys.stdout.write("B\t" + h(p) + "\n")
    for p in v["untracked"]:
        sys.stdout.write("U\t" + h(p) + "\n")
    for p in v.get("deleted_debris") or []:
        sys.stdout.write("G\t" + h(p) + "\n")
    for p in v.get("nested_checkouts") or []:
        sys.stdout.write("N\t" + h(p) + "\n")
    sys.stdout.flush()
"#;

/// One pair's answer from [`PY_CLASSIFY`].
#[derive(Debug, Default, PartialEq, Eq)]
struct PyClassify {
    root: String,
    project_id: i64,
    /// `Some` when the classification raised; the exception's type.
    raised: Option<String>,
    checkout_path: String,
    verdict: String,
    error: Option<String>,
    /// `(file_path, tree_blob_created, db_blob_created)`, `-` for None.
    stale: Vec<(String, String, String)>,
    has_work: Vec<(String, String, String)>,
    absent: Vec<String>,
    untracked: Vec<String>,
    deleted_debris: Vec<String>,
    nested_checkouts: Vec<String>,
}

fn parse_classify(text: &str) -> Vec<PyClassify> {
    let triple = |payload: &str, what: &str| -> (String, String, String) {
        let mut f = payload.split('\t');
        let path = unhex_str(f.next().unwrap_or_else(|| panic!("{what}: a path")));
        let tree = f.next().unwrap_or_else(|| panic!("{what}: a tree date"));
        let db = f.next().unwrap_or_else(|| panic!("{what}: a db date"));
        let date = |s: &str| {
            if s == "-" {
                "-".to_string()
            } else {
                unhex_str(s)
            }
        };
        (path, date(tree), date(db))
    };
    let mut out: Vec<PyClassify> = Vec::new();
    for line in text.lines() {
        let (tag, payload) = line.split_once('\t').unwrap_or((line, ""));
        match tag {
            "R" => {
                let (root, pid) = payload.split_once('\t').expect("an R line's two fields");
                out.push(PyClassify {
                    root: unhex_str(root),
                    project_id: pid.parse().expect("a numeric project id"),
                    ..PyClassify::default()
                });
            }
            "X" => out.last_mut().expect("an X before any R").raised = Some(unhex_str(payload)),
            "C" => out.last_mut().expect("a C before any R").checkout_path = unhex_str(payload),
            "V" => out.last_mut().expect("a V before any R").verdict = unhex_str(payload),
            "E" => out.last_mut().expect("an E before any R").error = Some(unhex_str(payload)),
            "S" => out
                .last_mut()
                .expect("an S before any R")
                .stale
                .push(triple(payload, "an S line")),
            "W" => out
                .last_mut()
                .expect("a W before any R")
                .has_work
                .push(triple(payload, "a W line")),
            "B" => out
                .last_mut()
                .expect("a B before any R")
                .absent
                .push(unhex_str(payload)),
            "U" => out
                .last_mut()
                .expect("a U before any R")
                .untracked
                .push(unhex_str(payload)),
            "G" => out
                .last_mut()
                .expect("a G before any R")
                .deleted_debris
                .push(unhex_str(payload)),
            "N" => out
                .last_mut()
                .expect("an N before any R")
                .nested_checkouts
                .push(unhex_str(payload)),
            other => panic!("unknown classify tag {other:?}"),
        }
    }
    out
}

/// The stdin block for one pair.
fn classify_request(pid: i64, root: &Path) -> String {
    format!(
        "ROOT\t{}\t{pid}\n",
        hex(root.display().to_string().as_bytes())
    )
}

/// Everything a classification reads that is not a tree, as one string.
///
/// Wider than [`db_fingerprint`], because `classify_edit_tree` reads
/// more than `scan_changes` does, and the three additions are each a
/// way for a verdict to move without the tree moving:
///
/// * **Tombstoned rows and their last non-deleted hash.** The database
///   debris pass's whole input. `tracked_files` only returns active
///   rows, so this is a query of its own. With each row's status and
///   newest change, which decide an `archived` path since step 95.
/// * **Every `checkouts` row's path, kind and `is_active`.** The nested
///   set is taken over the unfiltered table and the canonical lookup
///   filters on `kind` and `is_active`, so a `templedb edit` landing
///   mid-run changes both.
/// * **Each canonical repository's `HEAD`.** The third substrate. A
///   commit into one of the nine canonical checkouts changes what
///   `git log --diff-filter=D` answers for every candidate in that
///   project, and no tree digest over the *classified* tree would
///   notice.
///
/// Active rows still go in through `tracked_files`, and
/// `content_blobs.created_at` still needs no entry of its own for step
/// 42's reason: a blob is keyed by its hash, so its creation date
/// cannot move without the hash moving.
///
/// About 200 KB over 2,450 active rows, 375 tombstones and 245 checkout
/// rows, plus nine `git rev-parse` invocations — against the half
/// gigabyte a database copy would cost.
fn classify_fingerprint(store: &templedb_db::SqliteStore, corpus: &[(i64, PathBuf)]) -> String {
    use templedb_db::Store as _;
    let mut projects: Vec<i64> = corpus.iter().map(|(p, _)| *p).collect();
    projects.sort_unstable();
    projects.dedup();
    let mut out = String::new();
    for pid in &projects {
        for f in templedb_db::tracked_files(store, *pid).expect("the live subset must be readable")
        {
            out.push_str(&format!(
                "{pid}\t{}\t{}\n",
                f.file_path,
                f.content_hash.as_deref().unwrap_or("-")
            ));
        }
        let tombstones = store
            .query(
                "SELECT pf.file_path, (
                          SELECT vfs.content_hash
                            FROM vcs_file_states vfs
                            JOIN vcs_commits vc ON vc.id = vfs.commit_id
                           WHERE vfs.file_id = pf.id
                             AND vfs.change_type <> 'deleted'
                           ORDER BY vc.commit_timestamp DESC LIMIT 1
                        ), pf.status, (
                          SELECT vfs.change_type
                            FROM vcs_file_states vfs
                            JOIN vcs_commits vc ON vc.id = vfs.commit_id
                           WHERE vfs.file_id = pf.id
                           ORDER BY vc.commit_timestamp DESC,
                                    vfs.commit_id DESC LIMIT 1
                        )
                   FROM project_files pf
                  WHERE pf.project_id = ?1 AND pf.status <> 'active'
                  ORDER BY pf.file_path",
                &[templedb_db::Value::from(*pid)],
            )
            .expect("the live project_files table must be readable");
        for r in &tombstones {
            out.push_str(&format!(
                "#{pid}\t{}\t{}\t{}\t{}\n",
                r.get_string(0).expect("file_path is NOT NULL"),
                r.get_opt_string(1)
                    .expect("a nullable hash")
                    .as_deref()
                    .unwrap_or("-"),
                r.get_string(2).expect("not NULL, or the filter drops it"),
                r.get_opt_string(3)
                    .expect("a nullable change_type")
                    .as_deref()
                    .unwrap_or("-")
            ));
        }
    }
    // The whole table, unfiltered, because the nested set is.
    let rows = store
        .query(
            "SELECT id, project_id, checkout_path, kind, is_active
               FROM checkouts ORDER BY id",
            &[],
        )
        .expect("the live checkouts table must be readable");
    for r in &rows {
        out.push_str(&format!(
            "@{}\t{}\t{}\t{}\t{}\n",
            r.get_i64(0).expect("id is NOT NULL"),
            r.get_i64(1).expect("project_id is NOT NULL"),
            r.get_string(2).expect("checkout_path is NOT NULL"),
            r.get_opt_string(3)
                .expect("a nullable kind")
                .as_deref()
                .unwrap_or("-"),
            r.get_opt_i64(4).expect("a nullable flag").unwrap_or(-1),
        ));
    }
    // And the third substrate, one `HEAD` per canonical repository.
    for pid in &projects {
        let row = store
            .query_opt(
                "SELECT checkout_path FROM checkouts
                  WHERE project_id = ?1 AND kind = 'canonical' AND is_active = 1
                  ORDER BY id LIMIT 1",
                &[templedb_db::Value::from(*pid)],
            )
            .expect("the live checkouts table must be readable");
        let Some(path) = row.and_then(|r| r.get_opt_string(0).ok().flatten()) else {
            continue;
        };
        let head = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&path)
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "-".to_string());
        out.push_str(&format!("${pid}\t{path}\t{head}\n"));
    }
    out
}

/// Compare one pair's verdict. No fence; the fence is the caller's.
fn compare_classify(
    store: &templedb_db::SqliteStore,
    pid: i64,
    root: &Path,
    py: &PyClassify,
) -> Verdict {
    let mine = templedb_db::classify_edit_tree(store, pid, root);
    match (&mine, &py.raised) {
        (Err(_), Some(_)) => return Verdict::Agree,
        (Err(e), None) => {
            return Verdict::Differ(format!("this port raised {e:#} and CPython did not"))
        }
        (Ok(_), Some(kind)) => {
            return Verdict::Differ(format!("CPython raised {kind} and this port did not"))
        }
        (Ok(_), None) => {}
    }
    let mine = mine.expect("the Ok arm");

    if mine.checkout_path != py.checkout_path {
        return Verdict::Differ(format!(
            "checkout_path {:?} mine, {:?} theirs",
            mine.checkout_path, py.checkout_path
        ));
    }
    if mine.verdict.as_str() != py.verdict {
        return Verdict::Differ(format!(
            "verdict {:?} mine, {:?} theirs ({} stale / {} work / {} untracked mine against \
             {} / {} / {})",
            mine.verdict.as_str(),
            py.verdict,
            mine.stale.len(),
            mine.has_work.len(),
            mine.untracked.len(),
            py.stale.len(),
            py.has_work.len(),
            py.untracked.len()
        ));
    }
    if mine.error.as_deref() != py.error.as_deref() {
        return Verdict::Differ(format!(
            "error {:?} mine, {:?} theirs",
            mine.error, py.error
        ));
    }

    // The three the query does not order, compared after a sort on both
    // sides. See `PY_CLASSIFY`.
    let render = |f: &templedb_db::TreeFileAge| {
        (
            f.file_path.clone(),
            f.tree_blob_created
                .clone()
                .unwrap_or_else(|| "-".to_string()),
            f.db_blob_created.clone().unwrap_or_else(|| "-".to_string()),
        )
    };
    for (label, mut theirs, mine_list) in [
        ("stale", py.stale.clone(), &mine.stale),
        ("has_work", py.has_work.clone(), &mine.has_work),
    ] {
        theirs.sort();
        let ours: Vec<(String, String, String)> = mine_list.iter().map(render).collect();
        if ours != theirs {
            let a: Vec<String> = ours.iter().map(|t| format!("{t:?}")).collect();
            let b: Vec<String> = theirs.iter().map(|t| format!("{t:?}")).collect();
            return Verdict::Differ(describe_strings(label, &a, &b));
        }
    }
    let mut their_absent = py.absent.clone();
    their_absent.sort();
    if mine.absent != their_absent {
        return Verdict::Differ(describe_strings("absent", &mine.absent, &their_absent));
    }

    // And the three that have a defined order, compared exactly.
    if mine.untracked != py.untracked {
        return Verdict::Differ(describe_strings(
            "untracked",
            &mine.untracked,
            &py.untracked,
        ));
    }
    if mine.deleted_debris != py.deleted_debris {
        return Verdict::Differ(describe_strings(
            "deleted_debris",
            &mine.deleted_debris,
            &py.deleted_debris,
        ));
    }
    if mine.nested_checkouts != py.nested_checkouts {
        return Verdict::Differ(describe_strings(
            "nested_checkouts",
            &mine.nested_checkouts,
            &py.nested_checkouts,
        ));
    }
    Verdict::Agree
}

/// [`compare_classify`] between two tree digests *and* two
/// three-substrate fingerprints, three times.
fn compare_classify_fenced(store: &templedb_db::SqliteStore, pid: i64, root: &Path) -> Verdict {
    let one = [(pid, root.to_path_buf())];
    let mut last = Verdict::Churned;
    for _ in 0..3 {
        let tree_before = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        let fp_before = classify_fingerprint(store, &one);
        let text = run_python(PY_CLASSIFY, &classify_request(pid, root));
        let fp_after = classify_fingerprint(store, &one);
        let tree_after = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        if tree_before != tree_after || fp_before != fp_after {
            continue;
        }
        let Some(py) = parse_classify(&text).into_iter().next() else {
            return Verdict::Vanished;
        };
        last = compare_classify(store, pid, root, &py);
        if last == Verdict::Agree {
            return last;
        }
    }
    last
}

/// The prune's verdict matches CPython's on every registered tree, plus
/// one crossed pair per project.
///
/// The sixth oracle in this file and the first whose answer depends on
/// three substrates: a tree, four tables and a git history. The
/// hermetic tests in `edittree.rs` state each verdict and each debris
/// branch once against a fixture; this asks whether the assembly over
/// them still answers what upstream answers on 257 real pairs with real
/// staleness, real nesting and real deletions in them.
///
/// The corpus is [`scan_corpus`]'s, unchanged and shared on purpose.
/// Both functions are given a `(project_id, directory)` pair by their
/// caller and both have a branch that only a *wrong* pairing reaches —
/// there, "every absence is a deletion"; here, "every tracked file is
/// absent and every member is untracked", which is the `has_work`
/// verdict arrived at from the opposite direction. One corpus, two
/// questions.
///
/// Nothing here is unreachable on live data, which is the first time
/// that has been true of a tree-layer oracle: measured 2026-11-24, the
/// corpus produces 17 `clean`, 159 `stale` and 81 `has_work` verdicts,
/// 9,399 stale files, 22 work files, 11,491 absences, 2,500 untracked
/// members, 3,388 debris classifications and 157 nested checkouts, with
/// 0 errors. The `error` branch is hermetic-only — all 245 live
/// `checkout_path` values name an extant directory.
#[test]
#[ignore = "needs python3, the installed templedb package, the live database, the live trees and git"]
fn the_prune_verdict_matches_cpythons_on_every_registered_tree() {
    let store =
        templedb_db::SqliteStore::open_ro(&templedb_db::db_path().expect("a database path"))
            .expect("the live SQLite database must be readable");
    let corpus = scan_corpus(&store);
    let listing: String = corpus
        .iter()
        .map(|(pid, root)| classify_request(*pid, root))
        .collect();

    let digest_all = || -> Vec<Option<String>> {
        corpus
            .iter()
            .map(|(_, r)| templedb_db::walk_tree(r).ok().map(|t| t.digest()))
            .collect()
    };
    let tree_before = digest_all();
    let fp_before = classify_fingerprint(&store, &corpus);
    let t_py = Instant::now();
    let text = run_python(PY_CLASSIFY, &listing);
    let oracle_elapsed = t_py.elapsed();
    let fp_after = classify_fingerprint(&store, &corpus);
    let tree_after = digest_all();
    let fp_moved = fp_before != fp_after;

    let parsed = parse_classify(&text);
    assert_eq!(
        parsed.len(),
        corpus.len(),
        "the oracle answered for {} of {} pairs",
        parsed.len(),
        corpus.len()
    );

    let mut agreed = 0usize;
    let mut churned = Vec::new();
    let mut vanished = Vec::new();
    let mut differ = Vec::new();
    let mut raised = 0usize;
    let (mut n_stale, mut n_work, mut n_absent) = (0usize, 0usize, 0usize);
    let (mut n_untracked, mut n_debris, mut n_nested) = (0usize, 0usize, 0usize);
    // How many *pairs* contributed to each category, which is the claim
    // the premise guard at the bottom of this arm actually makes. The
    // sums beside them are a measurement and are printed; see that
    // guard's comment for why they stopped being assertions.
    let (mut p_stale, mut p_absent, mut p_untracked) = (0usize, 0usize, 0usize);
    let mut verdicts: BTreeMap<String, usize> = BTreeMap::new();
    let mut errors = 0usize;
    let mut unordered = 0usize;
    let mut unordered_lists = 0usize;
    let mut debris_unsorted = 0usize;
    let t_mine = Instant::now();
    for (i, (pid, root)) in corpus.iter().enumerate() {
        let py = &parsed[i];
        assert_eq!(
            (&py.root, py.project_id),
            (&root.display().to_string(), *pid),
            "the oracle's pairs came back out of order"
        );
        if py.raised.is_some() {
            raised += 1;
        }
        n_stale += py.stale.len();
        n_work += py.has_work.len();
        n_absent += py.absent.len();
        n_untracked += py.untracked.len();
        n_debris += py.deleted_debris.len();
        n_nested += py.nested_checkouts.len();
        p_stale += usize::from(!py.stale.is_empty());
        p_absent += usize::from(!py.absent.is_empty());
        p_untracked += usize::from(!py.untracked.is_empty());
        *verdicts.entry(py.verdict.clone()).or_default() += 1;
        if py.error.is_some() {
            errors += 1;
        }
        // How wide the two order divergences actually are on this
        // machine. Counted rather than asserted about: they are facts
        // about the fleet's trees, and the README says what they cost.
        let paths = |v: &[(String, String, String)]| -> Vec<String> {
            v.iter().map(|t| t.0.clone()).collect()
        };
        let mut any = false;
        for list in [paths(&py.stale), paths(&py.has_work), py.absent.clone()] {
            let mut sorted = list.clone();
            sorted.sort();
            if sorted != list {
                unordered_lists += 1;
                any = true;
            }
        }
        if any {
            unordered += 1;
        }
        let mut sorted_debris = py.deleted_debris.clone();
        sorted_debris.sort();
        if sorted_debris != py.deleted_debris {
            debris_unsorted += 1;
        }

        let tree_moved = tree_before[i].is_none() || tree_before[i] != tree_after[i];
        let verdict = if tree_moved || fp_moved {
            compare_classify_fenced(&store, *pid, root)
        } else {
            match compare_classify(&store, *pid, root, py) {
                Verdict::Differ(_) => compare_classify_fenced(&store, *pid, root),
                other => other,
            }
        };
        match verdict {
            Verdict::Agree => agreed += 1,
            Verdict::Churned => churned.push(root.display().to_string()),
            Verdict::Vanished => vanished.push(root.display().to_string()),
            Verdict::Differ(note) => {
                differ.push(format!("{} (project {pid}): {note}", root.display()))
            }
        }
    }
    let mine_elapsed = t_mine.elapsed();

    // What the `checkouts` table itself says the nested-checkout
    // exclusion has to find. Every corpus root is a registered, extant
    // directory, so a corpus root strictly inside another corpus root
    // *is* a nested checkout by `nested_checkouts`' own rule — a proper
    // ancestor test over every row of the table, with no project filter
    // and no `is_dir` filter. The table's unfiltered set is a superset
    // of this one, so this is a floor and `>=` is the sound comparison.
    //
    // Derived rather than remembered, and it is the stronger guard of
    // the two: `n_nested > 10` passed on any fleet with eleven nestings
    // anywhere, where this fails the moment the exclusion stops
    // reporting a nesting the table puts in front of it. Printed
    // beside the figure it bounds, because a floor nobody can read is
    // a numeral in a guard again.
    let mut distinct: Vec<PathBuf> = corpus.iter().map(|(_, r)| r.clone()).collect();
    distinct.sort();
    distinct.dedup();
    let mut nest_floor = 0usize;
    for parent in &distinct {
        for child in &distinct {
            if child != parent && child.starts_with(parent) {
                nest_floor += 1;
            }
        }
    }

    eprintln!(
        "classify_edit_tree: {agreed} agreed, {} differ, {} churned, {} vanished, of {} pairs \
         ({} answered); verdicts {verdicts:?}, {errors} errors, {raised} raised on both sides; \
         {n_stale} stale, {n_work} work, {n_absent} absent, {n_untracked} untracked, \
         {n_debris} debris, {n_nested} nested against a floor of {nest_floor} the \
         `checkouts` table puts inside the corpus's own roots; {unordered} pairs hold at least one \
         query-ordered list that is not in path order ({unordered_lists} of {} lists), and \
         {debris_unsorted} hold a deleted_debris that is not sorted — which this port \
         reproduces rather than sorts; the fingerprint {} during the batch; \
         oracle {:.1} s, this port {:.1} s",
        differ.len(),
        churned.len(),
        vanished.len(),
        corpus.len(),
        parsed.len(),
        corpus.len() * 3,
        if fp_moved { "moved" } else { "held still" },
        oracle_elapsed.as_secs_f64(),
        mine_elapsed.as_secs_f64(),
    );

    assert!(
        differ.is_empty(),
        "the prune verdict disagrees with CPython's on {} of {} pairs:\n  {}\n\
         Each survived three attempts between two tree digests and two three-substrate \
         fingerprints, so it is not churn. {agreed} agreed, {} churned, {} vanished.",
        differ.len(),
        corpus.len(),
        differ.join("\n  "),
        churned.len(),
        vanished.len()
    );
    assert!(
        agreed * 2 > corpus.len(),
        "only {agreed} of {} pairs were compared at all; {} churned and {} vanished. \
         That is too few for a pass to mean anything.",
        corpus.len(),
        churned.len(),
        vanished.len()
    );
    // All three verdicts, and every category the live fleet still
    // supplies, have to have been non-empty somewhere — or this passed
    // by comparing empty vectors.
    assert!(
        verdicts.len() == 3,
        "only {:?} of the three verdicts were produced",
        verdicts.keys().collect::<Vec<_>>()
    );
    // Pair counts, not path sums, and that is the 2026-12-12 repair.
    // This line read `n_stale > 100 && n_absent > 100 &&
    // n_untracked > 100 && n_debris > 100 && n_nested > 10` and was
    // red: the fleet it was sized on held 326 `checkouts` rows and
    // holds 33, so `n_debris` is 0 and `n_nested` 9. The sums are
    // live-data volumes and the sentence above them never claimed a
    // volume — it claimed each category was "non-empty somewhere",
    // which is a count of *pairs* and is what is asserted now.
    assert!(
        p_stale > 0 && p_absent > 0 && p_untracked > 0,
        "{p_stale} pairs carried a stale file, {p_absent} an absent one and \
         {p_untracked} an untracked one, of {} — a category no pair supplies was \
         never asked of CPython at all",
        corpus.len()
    );
    assert!(
        nest_floor > 0,
        "no corpus root lies inside another, so the nested-checkout exclusion was \
         never asked of CPython. That is a fact about the fleet rather than about \
         the port: `edit-workspaces/<project>` rows are what put one there"
    );
    assert!(
        n_nested >= nest_floor,
        "{n_nested} nested checkouts reported over {} pairs, but {} of the corpus's \
         own roots lie strictly inside another corpus root — the exclusion is \
         missing at least one nesting the table puts in front of it",
        corpus.len(),
        nest_floor
    );
    // **`deleted_debris` has no premise guard any more, and that is a
    // deliberate loss rather than an oversight.** It had
    // `n_debris > 100`, justified by a comment reading "`debris` is the
    // one that needs the git pass: 2,646 of the 3,388 come from it, so
    // a port with no git half fails this line before it fails a
    // comparison". Both halves of that are now false. Measured
    // 2026-12-12 over this corpus: **0 debris paths of 39 pairs**.
    // 377 of 3,019 `project_files` rows are tombstoned with no active
    // row at the same path, which is the necessary condition; crossed
    // against the registered trees that is 5 `(tree, path)` pairs over
    // 4 distinct paths naming a file that exists, and all 5 are
    // dropped by the scan's own rules before they can be untracked
    // (`.wrangler/cache/...`, and `tests/test_output.log` in four
    // trees). The 3,388 the old comment counted are dated to the
    // 326-row fleet of step 55; the README attributes the shrinkage to
    // upstream's sweep doing what `admin checkout-gc` does.
    //
    // No implication was put in its place, and that was tried first:
    // "either debris was reported or the database explains why it
    // could not be" is unsound in *both* directions. Candidate paths
    // exist today and debris does not, because debris needs the bytes
    // to match the last non-deleted commit; and restating that
    // condition in the test would be asserting the port against
    // itself. The category's parity evidence was the live fleet and
    // the fleet no longer supplies it, which is step 60's conclusion
    // arriving one arm over: sharp evidence has to be owned. The
    // owned-input arm is in the README's *Known gaps*.
}

// --- step 44: the prune's candidate query --------------------------
//
// `CheckoutRepository.find_retired_edit_checkouts`, the other half of
// upstream's phase 4 and the seventh oracle in this file. It reads no
// tree at all, which makes it the first thing here whose fence has one
// dimension rather than two or three — and the reason it lives beside
// `PY_CLASSIFY` anyway is not the shared corpus, because there is
// none. It is that the two functions are one phase, that the database
// state this one's answer depends on is a strict *subset* of
// `classify_fingerprint`'s database half, and that it needs the same
// interpreter and the same importable `templedb` package. One of step
// 41's three reasons rather than all three, said out loud so the next
// oracle's author weighs it rather than inheriting it.
//
// The live corpus is the weak half here and the generated one is the
// point. Measured 2026-11-24, the live database holds **2 candidates**:
// 28 active `edit` rows, 24 with an owner, 22 of those owned by a
// session that has not ended. So a live-only oracle would compare two
// rows, reach neither the dangling-owner arm nor any tie, and pass for
// reasons that have nothing to do with being right. That is the
// situation every tree-layer oracle so far has been spared by the
// fleet's size, and the answer is the one `classify_parity.rs` reached
// for a different shortage: generate the corpus.

/// `find_retired_edit_checkouts` for every project id on stdin.
///
/// `-` is the `project_id=None` form. The projection is the seven
/// fields this port carries plus the two it does not, so a divergence
/// in the *discarded* columns would still show up here rather than
/// being defined away by the comparison — see [`PyCandidate`].
const PY_CANDIDATES: &str = r#"
import sys
from repositories.checkout_repository import CheckoutRepository

h = lambda s: s.encode("utf-8", "surrogateescape").hex()
d = lambda v: "-" if v is None else h(str(v))

repo = CheckoutRepository()

for line in sys.stdin:
    line = line.rstrip("\n")
    if not line:
        continue
    tag, _, payload = line.partition("\t")
    if tag != "P":
        continue
    pid = None if payload == "-" else int(payload)
    sys.stdout.write("Q\t" + payload + "\n")
    try:
        rows = repo.find_retired_edit_checkouts(pid)
    except Exception as e:
        sys.stdout.write("X\t" + h(type(e).__name__) + "\n")
        sys.stdout.flush()
        continue
    for r in rows:
        sys.stdout.write("C\t" + "\t".join([
            str(r["id"]), str(r["project_id"]), h(r["checkout_path"]),
            str(r["session_id"]), h(r["project_slug"]),
            d(r["session_name"]), d(r["ended_at"]),
            d(r["kind"]), d(r["checkout_at"]),
        ]) + "\n")
    sys.stdout.flush()
"#;

/// One candidate row as the oracle reports it.
///
/// Nine fields where [`templedb_db::RetiredEditCheckout`] has seven.
/// The extra two are the select-and-discards, carried here on purpose:
/// the port's reason for dropping them is that no caller reads them,
/// and that reason is only safe if nothing *else* about them differs.
/// `kind` is asserted to be the literal `edit` on every row — which is
/// the claim that made dropping it free — and `checkout_at` is checked
/// to be the key the order is actually in.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PyCandidate {
    id: i64,
    project_id: i64,
    checkout_path: String,
    session_id: i64,
    project_slug: String,
    session_name: Option<String>,
    ended_at: Option<String>,
    kind: Option<String>,
    checkout_at: Option<String>,
}

/// One answer: the id asked for, and the rows that came back.
#[derive(Debug, Default)]
struct PyAnswer {
    /// The `P` line's payload, verbatim — `-` or a number.
    asked: String,
    /// `Some` when the call raised; the exception's type.
    raised: Option<String>,
    rows: Vec<PyCandidate>,
}

fn parse_candidates(text: &str) -> Vec<PyAnswer> {
    let opt = |s: &str| {
        if s == "-" {
            None
        } else {
            Some(unhex_str(s))
        }
    };
    let mut out: Vec<PyAnswer> = Vec::new();
    for line in text.lines() {
        let (tag, payload) = line.split_once('\t').unwrap_or((line, ""));
        match tag {
            "Q" => out.push(PyAnswer {
                asked: payload.to_string(),
                ..PyAnswer::default()
            }),
            "X" => out.last_mut().expect("an X before any Q").raised = Some(unhex_str(payload)),
            "C" => {
                let f: Vec<&str> = payload.split('\t').collect();
                assert_eq!(f.len(), 9, "a C line's nine fields, got {payload:?}");
                let num = |s: &str, what: &str| -> i64 {
                    s.parse()
                        .unwrap_or_else(|e| panic!("{what} is not an integer: {s:?} ({e})"))
                };
                out.last_mut()
                    .expect("a C before any Q")
                    .rows
                    .push(PyCandidate {
                        id: num(f[0], "checkouts.id"),
                        project_id: num(f[1], "checkouts.project_id"),
                        checkout_path: unhex_str(f[2]),
                        session_id: num(f[3], "checkouts.session_id"),
                        project_slug: unhex_str(f[4]),
                        session_name: opt(f[5]),
                        ended_at: opt(f[6]),
                        kind: opt(f[7]),
                        checkout_at: opt(f[8]),
                    });
            }
            other => panic!("unknown candidate tag {other:?}"),
        }
    }
    out
}

/// This port's answer rendered into the oracle's shape.
///
/// `kind` and `checkout_at` are supplied from what the port *knows*
/// rather than from what it selected, which is the honest way to
/// compare a narrower projection: `kind` is `edit` because the `WHERE`
/// clause says so, and `checkout_at` is read back out of the store by
/// [`checkout_at_of`] rather than being asserted away.
fn render_candidate(
    c: &templedb_db::RetiredEditCheckout,
    checkout_at: Option<String>,
) -> PyCandidate {
    PyCandidate {
        id: c.id,
        project_id: c.project_id,
        checkout_path: c.checkout_path.clone(),
        session_id: c.session_id,
        project_slug: c.project_slug.clone(),
        session_name: c.session_name.clone(),
        ended_at: c.ended_at.clone(),
        kind: Some("edit".to_string()),
        checkout_at,
    }
}

/// `checkouts.checkout_at` by id, for the column the port discards.
fn checkout_at_of(store: &dyn templedb_db::Store, id: i64) -> Option<String> {
    store
        .query_opt(
            "SELECT checkout_at FROM checkouts WHERE id = ?1",
            &[templedb_db::Value::from(id)],
        )
        .expect("reading a checkout's date")
        .and_then(|r| r.get_opt_string(0).expect("checkouts.checkout_at"))
}

/// The stdin block for one form.
fn candidate_request(project_id: Option<i64>) -> String {
    match project_id {
        Some(pid) => format!("P\t{pid}\n"),
        None => "P\t-\n".to_string(),
    }
}

/// Everything the candidate query reads, as one string.
///
/// Three tables at the columns the predicates and the projection name,
/// and that is the whole fence — no tree digest, because this function
/// reads no tree. It is a strict subset of [`classify_fingerprint`]'s
/// database half: the same `checkouts` scan, plus `projects.slug` and
/// two `vcs_sessions` columns, minus the tracked files, the tombstones
/// and the nine `HEAD`s.
///
/// Cheap enough to take twice per form rather than once per batch —
/// about 1,400 rows against the half gigabyte the file holds — which
/// is why this oracle fences every call rather than fencing the batch
/// and retrying the rows that disagree. `templedb edit` writes a
/// `checkouts` row and a `vcs_sessions` row, and the fleet does that
/// several times an hour.
fn candidate_fingerprint(store: &templedb_db::SqliteStore) -> String {
    use templedb_db::Store as _;
    let mut out = String::new();
    for (label, sql) in [
        (
            "checkouts",
            "SELECT id, project_id, checkout_path, checkout_at, is_active, kind, session_id
               FROM checkouts ORDER BY id",
        ),
        ("projects", "SELECT id, slug FROM projects ORDER BY id"),
        (
            "sessions",
            "SELECT id, name, ended_at FROM vcs_sessions ORDER BY id",
        ),
    ] {
        out.push_str(label);
        out.push('\n');
        for r in store
            .query(sql, &[])
            .expect("fingerprinting the candidate query's inputs")
        {
            // `{:?}` over the `Value` rather than `get_opt_string` per
            // column, because three of the seven are integers and that
            // accessor refuses one. A fingerprint only has to change
            // when a value does, so the rendering is Debug and the
            // variant name is part of it — which is what makes a 1 and
            // a '1' distinguishable here.
            for i in 0..r.len() {
                out.push_str(&format!(
                    "{:?}\u{1}",
                    r.value(i).expect("an in-range column")
                ));
            }
            out.push('\n');
        }
    }
    out
}

/// Compare one form's rows, in order, field for field.
fn compare_candidates(
    store: &dyn templedb_db::Store,
    project_id: Option<i64>,
    py: &PyAnswer,
) -> Verdict {
    let mine = templedb_db::find_retired_edit_checkouts(store, project_id);
    match (&mine, &py.raised) {
        (Err(_), Some(_)) => return Verdict::Agree,
        (Err(e), None) => {
            return Verdict::Differ(format!("this port raised {e:#} and CPython did not"))
        }
        (Ok(_), Some(kind)) => {
            return Verdict::Differ(format!("CPython raised {kind} and this port did not"))
        }
        (Ok(_), None) => {}
    }
    let mine: Vec<PyCandidate> = mine
        .expect("the Ok arm")
        .iter()
        .map(|c| render_candidate(c, checkout_at_of(store, c.id)))
        .collect();
    if mine == py.rows {
        return Verdict::Agree;
    }
    let render = |v: &[PyCandidate]| -> Vec<String> {
        v.iter()
            .map(|c| {
                format!(
                    "#{} {} ({} @{}) session {} {:?} ended {:?} kind {:?}",
                    c.id,
                    c.checkout_path,
                    c.project_slug,
                    c.checkout_at.as_deref().unwrap_or("NULL"),
                    c.session_id,
                    c.session_name,
                    c.ended_at,
                    c.kind
                )
            })
            .collect()
    };
    Verdict::Differ(describe_strings(
        &format!(
            "candidates for {}",
            project_id.map_or("every project".to_string(), |p| format!("project {p}"))
        ),
        &render(&mine),
        &render(&py.rows),
    ))
}

/// Run the oracle against one **generated** database, handing it a copy.
///
/// The copy exists because Python's connect loads cr-sqlite and writes
/// three bookkeeping tables into the file — see [`run_python_against`].
/// Harmless to this query, and still worth not doing to the input this
/// port is about to read: an oracle that perturbs its own subject is
/// one more thing to rule out when it disagrees.
///
/// For the live database use [`run_candidates_live`], which does not
/// copy. See its note for why that is not an inconsistency.
fn run_candidates_on(db: &Path, forms: &[Option<i64>]) -> Vec<PyAnswer> {
    let copy = db.with_extension("oracle.sqlite");
    std::fs::copy(db, &copy)
        .unwrap_or_else(|e| panic!("copying {} for the oracle: {e}", db.display()));
    let out = ask_candidates(forms, Some(&copy));
    let _ = std::fs::remove_file(&copy);
    out
}

/// The same question against the **live** database, with no copy.
///
/// `TEMPLEDB_PATH` is left unset, so `db_utils` resolves its own
/// default and the oracle reads exactly the file the sweep's `templedb`
/// reads — which is what the other six oracles in this file do.
///
/// Split from [`run_candidates_on`] rather than sharing its copy, and
/// the reason is a measurement: the live database is **586 MB**, the
/// live test asks 27 forms, and copying per form moved 15.8 GB through
/// `~/.local/share/templedb/` to protect a file cr-sqlite has already
/// initialised. The copy earns its keep on a generated corpus of a few
/// kilobytes and nowhere else.
fn run_candidates_live(forms: &[Option<i64>]) -> Vec<PyAnswer> {
    ask_candidates(forms, None)
}

/// The shared half: ask, parse, and check the echo.
fn ask_candidates(forms: &[Option<i64>], db: Option<&Path>) -> Vec<PyAnswer> {
    let listing: String = forms.iter().copied().map(candidate_request).collect();
    let text = run_python_against(PY_CANDIDATES, &listing, db);
    let parsed = parse_candidates(&text);
    assert_eq!(
        parsed.len(),
        forms.len(),
        "the oracle answered {} of {} forms",
        parsed.len(),
        forms.len()
    );
    // The `Q` line echoes what was asked, and it is checked rather
    // than trusted for `PY_CLASSIFY`'s reason: the answers are matched
    // to the questions by *position*, so an oracle that skipped one
    // form would otherwise shift every later comparison onto the wrong
    // question and report a cascade of differences instead of a bug in
    // the protocol.
    for (answer, form) in parsed.iter().zip(forms) {
        let expected = form.map_or("-".to_string(), |p| p.to_string());
        assert_eq!(
            answer.asked, expected,
            "the oracle's answers came back out of order"
        );
    }
    parsed
}

/// A scratch directory for one generated database.
fn candidate_scratch(name: &str) -> PathBuf {
    scratch::claim(
        std::env::temp_dir().join(format!("tdb-candidates-{}-{name}", std::process::id())),
    )
}

/// The three tables the query names, at the columns the mirrored subset
/// carries.
///
/// One file both implementations read, rather than two descriptions
/// that have to agree — which is why the schema is here as text and
/// [`materialise`] runs it, instead of each side building its own.
///
/// The column *set* is the mirrored subset's and not the live schema's,
/// deliberately: the live `checkout_at` is
/// `TEXT NOT NULL DEFAULT (datetime('now'))` and the subset's is
/// nullable, and a NULL sort key is one of the things this corpus
/// exists to insert. So the corpus describes the database this port
/// can be asked about, not the one Python happens to have.
const SYNTHETIC_SCHEMA: &str = "
CREATE TABLE projects (
    id   INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE
);
CREATE TABLE vcs_sessions (
    id         INTEGER PRIMARY KEY,
    name       TEXT,
    started_at TEXT,
    ended_at   TEXT
);
CREATE TABLE checkouts (
    id            INTEGER PRIMARY KEY,
    project_id    INTEGER NOT NULL,
    checkout_path TEXT NOT NULL,
    checkout_at   TEXT,
    is_active     INTEGER,
    kind          TEXT,
    session_id    INTEGER
);
";

/// The six slugs, five session states and the predicate matrix.
///
/// The slugs are chosen so the first sort key is not trivially ordered:
/// under SQLite's BINARY collation and the subset's `COLLATE "C"` they
/// come back `A`, `a`, `a-b`, `a.b`, `a/b`, `ab`, because `-` is 0x2D,
/// `.` is 0x2E, `/` is 0x2F and `b` is 0x62 — an order no locale
/// collation and no case-insensitive sort produces. The same five bytes
/// that made `nested_checkouts` sort as strings rather than as paths.
const SLUGS: &[&str] = &["ab", "a.b", "A", "a/b", "a", "a-b"];

/// `(id, name, ended_at)`. Id 999 is deliberately absent from the
/// table and is what a dangling `session_id` points at.
const SESSIONS: &[(i64, Option<&str>, Option<&str>)] = &[
    // Live: the 22-of-24 case on live data.
    (1, Some("live"), None),
    // Ended, named.
    (2, Some("done"), Some("2026-02-01 00:00:00")),
    // Ended, and `ended_at` is the empty string. `IS NOT NULL` is TRUE
    // for a blank, so this *is* a candidate — which is the opposite of
    // how `classify_edit_tree` treats a blank `created_at`, where the
    // test is Python's falsiness. Two columns, two rules, and the rule
    // is whichever one the expression actually writes.
    (3, Some("blank"), Some("")),
    // Ended, with no name: proves `session_name` being `None` does not
    // identify the dangling case.
    (4, None, Some("2026-03-01 00:00:00")),
];

/// `(label, is_active, kind, session_id, checkout_at)` for one row.
type SynRow = (
    String,
    Option<i64>,
    Option<&'static str>,
    Option<i64>,
    Option<String>,
);

/// The predicate cross-product, one row per combination per project.
///
/// `is_active` includes 2 because the predicate is `= 1` and not
/// truthiness; `kind` includes NULL because `NULL = 'edit'` is NULL
/// rather than false; `session_id` includes 999, which no session row
/// has. `checkout_at` is derived from the row's index so that every
/// row inside a slug has a distinct one — the tie-free corpus — and
/// [`tied_rows`] is the corpus that does the opposite.
fn matrix_rows() -> Vec<SynRow> {
    let mut out = Vec::new();
    let mut n = 0u32;
    for active in [Some(1i64), Some(0), None, Some(2)] {
        for kind in [Some("edit"), Some("canonical"), Some("scratch"), None] {
            for session in [None, Some(1i64), Some(2), Some(3), Some(4), Some(999)] {
                n += 1;
                // 2026-01-01 plus n minutes, so the dates ascend with
                // the id and `DESC` is the reverse of insertion.
                let at = format!("2026-01-01 {:02}:{:02}:00", n / 60, n % 60);
                out.push((
                    format!(
                        "a{}-k{}-s{}",
                        active.map_or("N".to_string(), |v| v.to_string()),
                        kind.unwrap_or("NULL"),
                        session.map_or("NULL".to_string(), |v| v.to_string())
                    ),
                    active,
                    kind,
                    session,
                    Some(at),
                ));
            }
        }
    }
    // The NULL sort key, which the live table cannot hold: `TEXT NOT
    // NULL DEFAULT (datetime('now'))` there, nullable in the subset.
    //
    // Exactly **one** per project, and the first draft had two — which
    // made this corpus not tie-free and failed all seven forms with
    // "the same entries in a different order". Two rows sharing a slug
    // and a NULL date are a tie group like any other, so they belong
    // in [`tied_rows`] and did not belong here. Worth leaving the note:
    // a NULL does not read as a value that could collide, and the
    // whole point of this corpus is that the only order divergence it
    // can show is a real one.
    out.push(("at-NULL".to_string(), Some(1), Some("edit"), Some(2), None));
    out
}

/// Rows that tie on `(slug, checkout_at)` — the corpus for the one
/// place this port and Python are entitled to disagree.
fn tied_rows() -> Vec<SynRow> {
    let mut out = Vec::new();
    for group in 0..4 {
        let at = format!("2026-05-0{} 00:00:00", group + 1);
        for member in 0..3 {
            out.push((
                format!("tie{group}-{member}"),
                Some(1),
                Some("edit"),
                Some(2),
                Some(at.clone()),
            ));
        }
    }
    // A fifth group whose shared key is NULL. Three rows with no
    // `checkout_at` tie on `(slug, NULL)` exactly as three with the
    // same date do, and the group has to land in the same *position*
    // on both sides as well — last within its slug, because a bare
    // `DESC` on SQLite and this port's `DESC NULLS LAST` both put a
    // NULL there. That is the half of the NULL-ordering question
    // CPython can answer; the other half is Postgres's and is diffed
    // through `psql` instead.
    for member in 0..3 {
        out.push((
            format!("tieNULL-{member}"),
            Some(1),
            Some("edit"),
            Some(2),
            None,
        ));
    }
    out
}

/// Materialise a SQL script into a file, using CPython's own `sqlite3`.
///
/// Not [`templedb_db::SqliteStore`], which has no create-a-file
/// constructor and should not grow one for a test: `open_ro` is
/// `SQLITE_OPEN_READ_ONLY` on purpose, and the README's note on that
/// constructor is that the read-only guarantee is enforced by SQLite
/// rather than by a Rust-side promise. Widening it so a test can write
/// a fixture would spend the guarantee on the one caller that does not
/// need it.
///
/// Plain `sqlite3`, not `db_utils` — so no cr-sqlite extension is
/// loaded and the corpus file holds exactly the three tables the
/// script creates. The oracle run afterwards is handed a copy, which
/// is where the extension's three bookkeeping tables land.
const PY_MATERIALISE: &str = r#"
import sqlite3, sys
path = sys.argv[1] if len(sys.argv) > 1 else None
c = sqlite3.connect(path)
c.executescript(sys.stdin.read())
c.commit()
c.close()
"#;

fn materialise(path: &Path, sql: &str) {
    let (interpreter, pythonpath) = reference_runtime();
    let mut child = Command::new(&interpreter)
        .arg("-c")
        .arg(PY_MATERIALISE)
        .arg(path)
        .env("PYTHONPATH", pythonpath)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {interpreter} to build the corpus: {e}"));
    let mut stdin = child.stdin.take().unwrap();
    let owned = sql.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(owned.as_bytes()));
    let output = child.wait_with_output().unwrap();
    let _ = writer.join().expect("the stdin writer thread panicked");
    assert!(
        output.status.success(),
        "building the generated corpus failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Write one generated database and return its path and row count.
fn build_synthetic(dir: &Path, rows: &[SynRow]) -> (PathBuf, usize) {
    let path = dir.join("corpus.sqlite");
    let mut sql = SYNTHETIC_SCHEMA.to_string();
    for (i, slug) in SLUGS.iter().enumerate() {
        sql.push_str(&format!(
            "INSERT INTO projects (id, slug) VALUES ({}, '{slug}');\n",
            i + 1
        ));
    }
    for (id, name, ended) in SESSIONS {
        let lit = |v: &Option<&str>| v.map_or("NULL".to_string(), |s| format!("'{s}'"));
        sql.push_str(&format!(
            "INSERT INTO vcs_sessions (id, name, started_at, ended_at) \
             VALUES ({id}, {}, '2026-01-01 00:00:00', {});\n",
            lit(name),
            lit(ended)
        ));
    }
    let mut id = 0i64;
    for (p, slug) in SLUGS.iter().enumerate() {
        for (label, active, kind, session, at) in rows {
            id += 1;
            sql.push_str(&format!(
                "INSERT INTO checkouts (id, project_id, checkout_path, checkout_at, \
                 is_active, kind, session_id) VALUES ({id}, {}, '/w/{slug}/{label}', {}, {}, {}, {});\n",
                p + 1,
                at.as_ref().map_or("NULL".to_string(), |s| format!("'{s}'")),
                active.map_or("NULL".to_string(), |v| v.to_string()),
                kind.map_or("NULL".to_string(), |k| format!("'{k}'")),
                session.map_or("NULL".to_string(), |v| v.to_string()),
            ));
        }
    }
    materialise(&path, &sql);
    (path, id as usize)
}

/// The candidate query matches CPython's on the live database.
///
/// The seventh oracle in this file, and the weak half of step 44's
/// evidence on purpose: measured 2026-11-24 the live database holds
/// **2 candidates**, so this compares two rows across 27 forms and its
/// job is to catch a *regression* and to prove the port is reading the
/// real table correctly. The branches live in the generated corpus
/// below.
///
/// 27 forms: the `project_id=None` call both callers make, plus one per
/// project. The per-project calls are what `admin checkout-gc
/// <slug>` reaches, and running all of them is also how the unfiltered
/// answer gets checked against the concatenation of its parts — the
/// property the hermetic test asserts on three rows, here on the
/// fleet's.
#[test]
#[ignore = "needs python3, the installed templedb package and the live database"]
fn the_candidate_query_matches_cpythons_on_the_live_database() {
    use templedb_db::Store as _;
    let store =
        templedb_db::SqliteStore::open_ro(&templedb_db::db_path().expect("a database path"))
            .expect("the live SQLite database must be readable");
    let mut projects: Vec<i64> = store
        .query("SELECT id FROM projects ORDER BY id", &[])
        .expect("listing projects")
        .iter()
        .map(|r| r.get_i64(0).expect("projects.id"))
        .collect();
    assert!(
        projects.len() > 10,
        "only {} projects — this is not the live database",
        projects.len()
    );
    let mut forms: Vec<Option<i64>> = vec![None];
    forms.extend(projects.drain(..).map(Some));

    let mut agreed = 0usize;
    let mut churned = Vec::new();
    let mut differ = Vec::new();
    let mut total_rows = 0usize;
    let mut dangling = 0usize;
    let mut tied = 0usize;
    // Per form rather than per batch: the fingerprint is ~1,400 rows,
    // and `templedb edit` writes into both tables several times an
    // hour. A form that disagrees is retried between two fingerprints
    // up to three times, which is `compare_classify_fenced`'s shape
    // with the tree digest removed because there is no tree.
    for form in &forms {
        let mut verdict = Verdict::Churned;
        for _ in 0..3 {
            let before = candidate_fingerprint(&store);
            let py = run_candidates_live(std::slice::from_ref(form));
            let after = candidate_fingerprint(&store);
            if before != after {
                continue;
            }
            let answer = &py[0];
            // The two columns the port drops, checked rather than
            // defined away.
            for row in &answer.rows {
                assert_eq!(
                    row.kind.as_deref(),
                    Some("edit"),
                    "the WHERE clause pins `kind` to 'edit' and row #{} is {:?}",
                    row.id,
                    row.kind
                );
            }
            if form.is_none() {
                total_rows = answer.rows.len();
                dangling = answer.rows.iter().filter(|r| r.ended_at.is_none()).count();
                let mut keys: Vec<(&str, Option<&str>)> = answer
                    .rows
                    .iter()
                    .map(|r| (r.project_slug.as_str(), r.checkout_at.as_deref()))
                    .collect();
                let n = keys.len();
                keys.sort_unstable();
                keys.dedup();
                tied = n - keys.len();
            }
            verdict = compare_candidates(&store, *form, answer);
            if verdict == Verdict::Agree {
                break;
            }
        }
        match verdict {
            Verdict::Agree => agreed += 1,
            Verdict::Churned => churned.push(format!("{form:?}")),
            Verdict::Vanished => unreachable!("no tree to vanish"),
            Verdict::Differ(note) => differ.push(note),
        }
    }

    eprintln!(
        "find_retired_edit_checkouts: {agreed} agreed, {} differ, {} churned, of {} forms; \
         {total_rows} candidates on the unfiltered call, {dangling} of them with a session \
         `vcs_sessions` does not hold and {tied} sharing a (slug, checkout_at) with another \
         — both of which the generated corpus is what actually exercises",
        differ.len(),
        churned.len(),
        forms.len(),
    );

    assert!(
        differ.is_empty(),
        "the candidate query disagrees with CPython's on {} of {} forms:\n  {}\n\
         Each survived three attempts between two fingerprints, so it is not churn. \
         {agreed} agreed, {} churned.",
        differ.len(),
        forms.len(),
        differ.join("\n  "),
        churned.len(),
    );
    assert!(
        agreed * 2 > forms.len(),
        "only {agreed} of {} forms were compared at all; {} churned.",
        forms.len(),
        churned.len()
    );
}

/// The candidate query matches CPython's over a generated predicate
/// matrix, row for row and in order.
///
/// The strong half of step 44's evidence, and the reason it exists is
/// arithmetic rather than thoroughness: the live database holds 2
/// candidates and reaches 2 of the four predicate arms. This builds a
/// database holding **582 rows — 97 per project across 6 projects** —
/// every combination of four `is_active` values, four `kind` values and
/// six `session_id` values, plus one row with a NULL sort key — and
/// asks CPython for all seven forms over it.
///
/// It is also the first oracle in this port to *construct* the
/// database the reference implementation reads, which `TEMPLEDB_PATH`
/// makes possible and step 31 found for a write's stdout. What it buys
/// here is the branches live data cannot hold: a `session_id` naming no
/// session (0 of 24 live rows), a NULL `checkout_at` (0 of 253), an
/// `is_active` that is neither 0 nor 1, a NULL `kind` (0 of 253) and an
/// `ended_at` that is the empty string.
///
/// Exact order, not set equality: this corpus is deliberately tie-free
/// inside each slug, so the port's extra `c.id DESC` can select nothing
/// and the two orders have to be identical. The tie case is the next
/// test, where they are entitled to differ.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_candidate_query_matches_cpythons_over_a_generated_predicate_matrix() {
    let dir = candidate_scratch("matrix");
    let rows = matrix_rows();
    let (path, written) = build_synthetic(&dir, &rows);
    let store = templedb_db::SqliteStore::open_ro(&path).expect("the generated database");

    let mut forms: Vec<Option<i64>> = vec![None];
    forms.extend((1..=SLUGS.len() as i64).map(Some));
    let answers = run_candidates_on(&path, &forms);

    let unfiltered = &answers[0];
    // Five candidates per project: `is_active = 1` and `kind = 'edit'`
    // leave one row per `session_id`, of which 2, 3, 4 and 999 qualify
    // and NULL and 1 (live) do not — plus the one NULL-dated row.
    assert_eq!(
        unfiltered.rows.len(),
        SLUGS.len() * 5,
        "the matrix should produce five candidates per project, got {} over {written} rows",
        unfiltered.rows.len()
    );
    // The corpus reaches every arm, or a pass means nothing.
    assert!(
        unfiltered.rows.iter().any(|r| r.ended_at.is_none()),
        "no dangling-session row survived — the corpus does not reach that arm"
    );
    assert!(
        unfiltered.rows.iter().any(|r| r.checkout_at.is_none()),
        "no NULL-dated row survived — the corpus does not reach that arm"
    );
    assert!(
        unfiltered
            .rows
            .iter()
            .any(|r| r.ended_at.as_deref() == Some("")),
        "no blank-`ended_at` row survived — `IS NOT NULL` is not falsiness"
    );
    assert!(
        unfiltered
            .rows
            .iter()
            .any(|r| r.session_name.is_none() && r.ended_at.is_some()),
        "no named-NULL session survived — `session_name` alone would identify the dangle"
    );

    let mut differ = Vec::new();
    for (i, form) in forms.iter().enumerate() {
        if let Verdict::Differ(note) = compare_candidates(&store, *form, &answers[i]) {
            differ.push(note);
        }
    }
    // The concatenation property, over 36 rows rather than 3 — and the
    // concatenation is in **slug** order rather than project-id order,
    // because `ORDER BY p.slug` is the first key and `SLUGS` is
    // deliberately not in sorted order. A port that filtered correctly
    // and sorted by `c.project_id` would pass the per-form comparisons
    // above and fail here.
    let ids_of = |pid: Option<i64>| -> Vec<i64> {
        templedb_db::find_retired_edit_checkouts(&store, pid)
            .expect("a candidate call")
            .iter()
            .map(|c| c.id)
            .collect()
    };
    let mut in_slug_order: Vec<(&str, i64)> = SLUGS
        .iter()
        .enumerate()
        .map(|(i, s)| (*s, i as i64 + 1))
        .collect();
    in_slug_order.sort_unstable();
    let parts: Vec<i64> = in_slug_order
        .iter()
        .flat_map(|(_, pid)| ids_of(Some(*pid)))
        .collect();
    assert_eq!(
        ids_of(None),
        parts,
        "the unfiltered answer is not the per-project answers concatenated in slug order \
         ({in_slug_order:?})"
    );

    eprintln!(
        "find_retired_edit_checkouts, generated: {written} rows over {} projects, \
         {} candidates, {} forms, {} differ",
        SLUGS.len(),
        unfiltered.rows.len(),
        forms.len(),
        differ.len()
    );
    assert!(
        differ.is_empty(),
        "the candidate query disagrees with CPython's over the generated matrix:\n  {}",
        differ.join("\n  ")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The tie-break is confined to rows Python leaves unordered.
///
/// The one place the two implementations are entitled to disagree, and
/// the claim worth pinning is that it is *only* that place. Over a
/// corpus of five three-member tie groups per project — four sharing a
/// date and one sharing a NULL:
///
/// * the two answers hold the same rows, as sets — so the tie-break
///   adds and drops nothing;
/// * the sequence of `(slug, checkout_at)` **groups** is identical, so
///   the keys Python does order are still ordered the same way;
/// * inside a group this port is `id DESC`, which Python is not
///   entitled to be and on this corpus is not.
///
/// A tie group with three members rather than two is deliberate: a
/// pair can come back in this port's order by accident half the time,
/// and `--limit` cutting inside a group — `intent list`'s finding — is
/// only visible when a group is bigger than the slice.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_tie_break_is_confined_to_rows_python_leaves_unordered() {
    let dir = candidate_scratch("ties");
    let (path, written) = build_synthetic(&dir, &tied_rows());
    let store = templedb_db::SqliteStore::open_ro(&path).expect("the generated database");
    let answers = run_candidates_on(&path, &[None]);
    let py = &answers[0];
    let mine = templedb_db::find_retired_edit_checkouts(&store, None).expect("the unfiltered call");

    assert_eq!(
        mine.len(),
        SLUGS.len() * 15,
        "five three-member groups per project, got {} over {written} rows",
        mine.len()
    );
    assert_eq!(
        mine.len(),
        py.rows.len(),
        "the two answers hold {} and {} rows",
        mine.len(),
        py.rows.len()
    );

    // 1. Same rows.
    let ids = |v: &[i64]| -> BTreeSet<i64> { v.iter().copied().collect() };
    let my_ids: Vec<i64> = mine.iter().map(|c| c.id).collect();
    let their_ids: Vec<i64> = py.rows.iter().map(|r| r.id).collect();
    assert_eq!(
        ids(&my_ids),
        ids(&their_ids),
        "the tie-break changed which rows come back, which it must never do"
    );

    // 2. Same sequence of groups.
    let groups = |keys: Vec<(String, Option<String>)>| -> Vec<(String, Option<String>)> {
        let mut out: Vec<(String, Option<String>)> = Vec::new();
        for k in keys {
            if out.last() != Some(&k) {
                out.push(k);
            }
        }
        out
    };
    let my_groups = groups(
        mine.iter()
            .map(|c| (c.project_slug.clone(), checkout_at_of(&store, c.id)))
            .collect(),
    );
    let their_groups = groups(
        py.rows
            .iter()
            .map(|r| (r.project_slug.clone(), r.checkout_at.clone()))
            .collect(),
    );
    assert_eq!(
        my_groups, their_groups,
        "the keys Python does order came back in a different sequence, which is not a \
         tie-break but a different sort"
    );
    assert_eq!(
        my_groups.len(),
        SLUGS.len() * 5,
        "the corpus should hold five groups per project"
    );
    // One of the five has a NULL key, and it has to be the *last*
    // inside its slug on both sides. A group sequence that agreed
    // except for where the NULL sat would have failed the comparison
    // above; this says which group that was, so a future NULLS
    // regression names itself.
    assert!(
        my_groups
            .chunks(5)
            .all(|slug_groups| slug_groups.last().is_some_and(|(_, at)| at.is_none())),
        "the NULL-dated group is not last within every slug: {my_groups:?}"
    );

    // 3. `id DESC` inside each group here, and not necessarily there.
    let mut theirs_descending = 0usize;
    for g in &my_groups {
        let pick = |rows: Vec<(String, Option<String>, i64)>| -> Vec<i64> {
            rows.into_iter()
                .filter(|(s, a, _)| (s, a) == (&g.0, &g.1))
                .map(|(_, _, id)| id)
                .collect()
        };
        let my_members = pick(
            mine.iter()
                .map(|c| (c.project_slug.clone(), checkout_at_of(&store, c.id), c.id))
                .collect(),
        );
        let their_members = pick(
            py.rows
                .iter()
                .map(|r| (r.project_slug.clone(), r.checkout_at.clone(), r.id))
                .collect(),
        );
        assert_eq!(
            ids(&my_members),
            ids(&their_members),
            "group {g:?} holds different rows on the two sides"
        );
        let mut sorted = my_members.clone();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(
            my_members, sorted,
            "group {g:?} is not in `id DESC` order here: {my_members:?}"
        );
        let mut theirs_sorted = their_members.clone();
        theirs_sorted.sort_unstable_by(|a, b| b.cmp(a));
        if their_members == theirs_sorted {
            theirs_descending += 1;
        }
    }

    eprintln!(
        "the tie-break: {} groups of 3 over {} projects, all of them in `id DESC` here \
         and {theirs_descending} of {} on CPython — same rows, same group sequence",
        my_groups.len(),
        SLUGS.len(),
        my_groups.len(),
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------
// Step 4 of the tree layer: `FileScanner.newest_mtime`.
// ---------------------------------------------------------------------

/// `FileScanner.newest_mtime` over every root on stdin, with the
/// measurement the finding needs beside it.
///
/// Four numbers per tree. The first is the function under test. The
/// second is the newest `st_mtime` among the paths `scan_directory`
/// *returns*, which upstream never computes and which is the whole
/// point: the probe's docstring says it "deliberately shares
/// `scan_directory`'s membership rules", and the two numbers differ
/// exactly when it does not. The last two say how big the gap is —
/// `skipped_files` is rule 5's contribution to it, counted by the
/// reference implementation rather than inferred here.
///
/// `newest_mtime` is called **before** `scan_directory`, because that
/// is the order the staleness probe would use if it computed both, and
/// because the narrower window belongs to the function being diffed.
///
/// Floats go over the pipe as **big-endian IEEE-754 bits in hex**, not
/// as `repr`. `st_mtime` is a double and the Rust side computes it from
/// `st_mtim` with the same expression CPython uses, so the claim being
/// tested is bit equality; `repr` would be lossless too but would make
/// a parse the test's problem, and `float.hex` has no `std` reader on
/// the other side. 16 hex characters and `struct.unpack` is the inverse.
const PY_MTIME: &str = r#"
import os, struct, sys
from importer.scanner import FileScanner

def bits(v):
    return "-" if v is None else struct.pack(">d", v).hex()

out = sys.stdout
for line in sys.stdin:
    root = line.rstrip("\n")
    if "\t" in root:
        sys.exit(f"a root holds a tab: {root!r}")
    fs = FileScanner(root)
    probe = fs.newest_mtime()
    files = fs.scan_directory()
    member = None
    for f in files:
        try:
            m = os.stat(f.absolute_path).st_mtime
        except OSError:
            # A member that vanished between the scan and this stat.
            # `newest_mtime` would have dropped it too.
            continue
        if member is None or m > member:
            member = m
    out.write("M\t%s\t%s\t%s\t%d\t%d\t%d\n" % (
        root, bits(probe), bits(member), len(files), len(fs.skipped_files),
        0 if fs._git_files is None else 1))
    out.flush()
"#;

/// What CPython said about one tree's mtimes.
#[derive(Debug, Clone, PartialEq)]
struct PyMtime {
    /// `newest_mtime()`.
    probe: Option<f64>,
    /// The newest `st_mtime` among `scan_directory`'s members.
    member: Option<f64>,
    members: usize,
    skipped: usize,
    git_authority: bool,
}

/// Parse [`PY_MTIME`]'s output, keyed by root.
fn parse_mtime(text: &str) -> BTreeMap<String, PyMtime> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), 7, "an M line has seven fields: {line:?}");
        assert_eq!(f[0], "M", "unknown oracle tag in {line:?}");
        let float = |s: &str| -> Option<f64> {
            if s == "-" {
                return None;
            }
            assert_eq!(s.len(), 16, "a double is 16 hex characters: {s:?}");
            Some(f64::from_bits(
                u64::from_str_radix(s, 16).expect("hex bits"),
            ))
        };
        out.insert(
            f[1].to_string(),
            PyMtime {
                probe: float(f[2]),
                member: float(f[3]),
                members: f[4].parse().expect("a member count"),
                skipped: f[5].parse().expect("a skipped count"),
                git_authority: f[6] == "1",
            },
        );
    }
    out
}

/// The two sides' answers for one tree, as bits.
///
/// Compared as `u64` rather than as `f64` on purpose: `==` on floats is
/// the right comparison here — there is no NaN in an `st_mtime` and no
/// tolerance is wanted — but reporting a difference as two `f64`s loses
/// the ULP that caused it, and the whole reason [`mtime_seconds`] is
/// written the way it is is that the wrong arithmetic is wrong by one.
///
/// [`mtime_seconds`]: # "tree.rs, private"
fn same_mtime(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.to_bits() == y.to_bits(),
        _ => false,
    }
}

/// A float as the test should print it: the value and the bits.
fn show_mtime(v: Option<f64>) -> String {
    match v {
        None => "none".to_string(),
        Some(x) => format!("{x:.9} ({:016x})", x.to_bits()),
    }
}

/// `newest_mtime` agrees with CPython's on every tree TempleDB owns.
///
/// # The digest is not a valid fence for this function, and that is new
///
/// Every tree oracle before this one fences with
/// [`templedb_db::walk_tree`]'s digest: take it before, run Python,
/// take it after, and retry when the two disagree. That fence is
/// **unsound here**. The digest is over paths and bytes, so `touch`
/// moves this function's answer and not the digest, and `touch` is
/// precisely what the probe exists to detect. A digest-fenced
/// comparison of mtimes would call a window quiet in exactly the case
/// the window was not.
///
/// So the fence is the function's own answer, which is also the
/// cheapest fence in this file: stats only, no reads, no hashes, and no
/// database. Same structure as step 38's otherwise — a global eager
/// fence around one batched subprocess, then a per-root retry for any
/// root that disagrees, up to three times.
#[test]
#[ignore = "needs python3, the installed templedb package, the live trees and the live database"]
fn the_staleness_probe_matches_cpythons_on_every_extant_tree() {
    let roots = extant_trees();
    let probe_all = |roots: &[PathBuf]| -> Vec<Option<Option<f64>>> {
        roots
            .iter()
            .map(|r| templedb_db::newest_mtime(r).ok())
            .collect()
    };

    let started = Instant::now();
    let before = probe_all(&roots);
    let stdin: String = roots
        .iter()
        .map(|r| format!("{}\n", r.display()))
        .collect::<Vec<_>>()
        .join("");
    let answers = parse_mtime(&run_python(PY_MTIME, &stdin));
    let after = probe_all(&roots);
    let batched = started.elapsed();

    let (mut agree, mut churned, mut vanished) = (0usize, 0usize, 0usize);
    let mut differ: Vec<String> = Vec::new();
    // The measurement, taken only on roots that held still: how often
    // the probe's answer is a file `scan_directory` would not return.
    let (mut wider, mut answer_differs) = (0usize, 0usize);
    let (mut skipped_total, mut member_total) = (0usize, 0usize);

    for (i, root) in roots.iter().enumerate() {
        let key = root.display().to_string();
        let Some(py) = answers.get(&key) else {
            vanished += 1;
            continue;
        };
        let moved = before[i] != after[i];
        let mine = match &after[i] {
            Some(v) => *v,
            None => {
                vanished += 1;
                continue;
            }
        };
        if moved {
            // Re-check this root alone, between two probes of just it.
            match retry_mtime(root) {
                Some(true) => agree += 1,
                Some(false) => differ.push(key),
                None => churned += 1,
            }
            continue;
        }
        if !same_mtime(mine, py.probe) {
            differ.push(format!(
                "{key}: port {} vs CPython {}",
                show_mtime(mine),
                show_mtime(py.probe)
            ));
            continue;
        }
        agree += 1;
        skipped_total += py.skipped;
        member_total += py.members;
        if py.skipped > 0 {
            wider += 1;
        }
        if !same_mtime(py.probe, py.member) {
            answer_differs += 1;
        }
    }

    eprintln!(
        "newest_mtime: {agree} trees agree, {} differ, {churned} churned, {vanished} vanished \
         ({member_total} scan members, batched in {:.1}s)",
        differ.len(),
        batched.as_secs_f64(),
    );
    eprintln!(
        "  the rule the docstring claims to share: {wider} of {agree} trees hold a file the \
         probe stats and the scan drops ({skipped_total} such files by rule 5), and on \
         {answer_differs} of them one of those files is the newest thing in the tree"
    );
    assert!(
        differ.is_empty(),
        "{} trees disagree with CPython: {:?}",
        differ.len(),
        differ.iter().take(8).collect::<Vec<_>>()
    );
    // A ratio, not a count, and that is the 2026-12-12 repair rather
    // than the original shape: this said `agree > 50` and the five
    // sibling arms below all said `agreed * 2 > roots.len()`. On a
    // 30-tree machine the constant is not merely stale, it is
    // **unsatisfiable** — `agree` can never exceed `roots.len()` — so
    // the arm could not have gone green again however well the port
    // behaved. It was invisible because `extant_trees` failed first.
    assert!(
        agree * 2 > roots.len(),
        "only {agree} of {} trees held still, which is too few to call this checked",
        roots.len()
    );
}

/// One root, re-probed between two probes of itself, three times.
///
/// `Some(true)` agrees, `Some(false)` disagrees, `None` churned through
/// every attempt and is evidence of nothing.
fn retry_mtime(root: &Path) -> Option<bool> {
    for _ in 0..3 {
        let before = templedb_db::newest_mtime(root).ok()?;
        let text = run_python(PY_MTIME, &format!("{}\n", root.display()));
        let after = templedb_db::newest_mtime(root).ok()?;
        if before != after {
            continue;
        }
        let py = parse_mtime(&text);
        let theirs = py.get(&root.display().to_string())?;
        if same_mtime(after, theirs.probe) {
            return Some(true);
        }
        return Some(false);
    }
    None
}

/// One generated tree, and what the probe must say about it.
struct MtimeCase {
    root: PathBuf,
    /// Which rule of the table this tree is the instance of.
    why: &'static str,
    /// The member whose mtime must come back, and that mtime. `None`
    /// for a tree the probe has no answer for.
    newest: Option<(&'static str, i64, u32)>,
    /// Whether `scan_directory` returns that same path. `false` is a
    /// divergence between the probe's rule and the scan's, and the test
    /// asserts it against **CPython's own** `scan_directory` rather
    /// than against this field alone.
    scan_sees_newest: bool,
}

/// The base second every generated mtime is an offset from.
///
/// A fixed instant rather than `now`, so the corpus is the same corpus
/// on every run and a failure quotes a number that can be reproduced.
/// 2023-11-14T22:13:20Z, chosen only for being a round decimal that
/// needs 31 bits — which is the regime where a double's spacing is
/// ~119 ns and `st_mtime` stops being `st_mtime_ns` renamed.
const MTIME_BASE: i64 = 1_700_000_000;

/// Pin one file's mtime.
///
/// `File::set_times` rather than a `filetime` dependency, and it is
/// called **before** any `chmod`, because setting times needs the file
/// opened for writing and one of the cases is a file with mode 000.
fn pin_mtime(path: &Path, secs: i64, nsecs: u32) {
    use std::time::{Duration, SystemTime};
    let when = if secs >= 0 {
        SystemTime::UNIX_EPOCH + Duration::new(secs as u64, nsecs)
    } else {
        SystemTime::UNIX_EPOCH - Duration::new(secs.unsigned_abs(), 0) + Duration::new(0, nsecs)
    };
    let file = std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap_or_else(|e| panic!("cannot open {} to pin its mtime: {e}", path.display()));
    file.set_times(std::fs::FileTimes::new().set_modified(when))
        .unwrap_or_else(|e| panic!("cannot pin the mtime of {}: {e}", path.display()));
}

/// Write one file with a pinned mtime.
fn pinned_file(root: &Path, rel: &str, body: &str, secs: i64, nsecs: u32) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("a parent directory");
    }
    std::fs::write(&path, body).expect("a generated file");
    pin_mtime(&path, secs, nsecs);
}

/// `git init` plus `git add -A`, for the two cases where git is the
/// authority for membership.
///
/// No commit: `ls-files --cached --others --exclude-standard` reports
/// the index and the unignored untracked files, so the index is all
/// that has to exist — and a commit would need an identity the sandbox
/// may not have configured.
fn git_index(root: &Path) {
    for args in [vec!["init", "-q"], vec!["add", "-A"]] {
        let out = Command::new("git")
            .args(&args)
            .current_dir(root)
            .output()
            .expect("git must be on PATH for the generated corpus");
        assert!(
            out.status.success(),
            "git {args:?} failed in {}: {}",
            root.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// The probe's rule table, one tree per cell, with every mtime pinned.
///
/// The live corpus cannot reach most of these. Measured 2026-11-24, no
/// extant tree holds a dangling symlink that is newer than every member,
/// no tree has a pre-epoch mtime, and the two git-authority rows need a
/// repository whose index disagrees with its worktree. Step 44's
/// technique one substrate over: generate the input the reference
/// implementation reads, rather than fence the input it is given.
///
/// Every case names one rule of [`templedb_db::newest_mtime`]'s table,
/// and the three interesting ones are the rows where that table
/// *differs* from `scan_directory`'s — which is the claim this corpus
/// exists to prove rather than assert.
fn mtime_cases(base: &Path) -> Vec<MtimeCase> {
    let mut cases = Vec::new();
    let mk = |name: &str| -> PathBuf {
        let p = base.join(name);
        std::fs::create_dir_all(&p).expect("a case directory");
        p
    };

    // Rule 0: the ordinary answer.
    let root = mk("plain");
    pinned_file(&root, "a.rs", "fn a() {}\n", MTIME_BASE + 10, 123_456_789);
    pinned_file(&root, "b.rs", "fn b() {}\n", MTIME_BASE + 9, 0);
    cases.push(MtimeCase {
        root,
        why: "the newest of two members",
        newest: Some(("a.rs", MTIME_BASE + 10, 123_456_789)),
        scan_sees_newest: true,
    });

    // No members at all, which the caller must not read as fresh.
    let root = mk("empty");
    cases.push(MtimeCase {
        root,
        why: "a tree with no scannable files",
        newest: None,
        scan_sees_newest: true,
    });

    // The nanosecond value where `sec + 1e-9*nsec` and
    // `(sec*1e9 + nsec)/1e9` land on *different* doubles — see
    // `tree.rs`'s rounding test for how 120 was arrived at, and for why
    // the obvious choice of 999,999,999 is one of the values where the
    // two agree. Which double CPython produces is not asserted here;
    // the bit comparison against CPython is the assertion.
    let root = mk("nsec-rounding");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 11, 120);
    cases.push(MtimeCase {
        root,
        why: "nsec = 120, where the two candidate roundings diverge",
        newest: Some(("a.rs", MTIME_BASE + 11, 120)),
        scan_sees_newest: true,
    });

    // And the field at its maximum, which is where a port that stored
    // the fraction in anything narrower than a double would overflow it.
    let root = mk("nsec-max");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 12, 999_999_999);
    cases.push(MtimeCase {
        root,
        why: "nsec = 999999999, the top of the field",
        newest: Some(("a.rs", MTIME_BASE + 12, 999_999_999)),
        scan_sees_newest: true,
    });

    // Rule 1: a skipped directory, holding the newest file on disk.
    let root = mk("skip-dir");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 10, 0);
    pinned_file(&root, "node_modules/newer.rs", "x\n", MTIME_BASE + 500, 0);
    pinned_file(&root, "target/newer.rs", "x\n", MTIME_BASE + 600, 0);
    cases.push(MtimeCase {
        root,
        why: "rule 1: SKIP_DIRS, which is why a build does not make every tree stale",
        newest: Some(("a.rs", MTIME_BASE + 10, 0)),
        scan_sees_newest: true,
    });

    // Rule 3: declared debris, newest on disk.
    let root = mk("ignored");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 10, 0);
    pinned_file(&root, "backup~", "x\n", MTIME_BASE + 500, 0);
    pinned_file(&root, ".DS_Store", "x\n", MTIME_BASE + 501, 0);
    cases.push(MtimeCase {
        root,
        why: "rule 3: is_ignored_path, before the git filter",
        newest: Some(("a.rs", MTIME_BASE + 10, 0)),
        scan_sees_newest: true,
    });

    // Rule 5, and the divergence. No `.git`, so `scan_directory` drops
    // `mystery.qqq` into `skipped_files` — and the probe, which never
    // classifies anything, answers with its mtime.
    let root = mk("unrecognised-no-git");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 10, 0);
    pinned_file(&root, "mystery.qqq", "x\n", MTIME_BASE + 500, 0);
    cases.push(MtimeCase {
        root,
        why: "rule 5 in a tree with no .git: the scan skips it and the probe counts it",
        newest: Some(("mystery.qqq", MTIME_BASE + 500, 0)),
        scan_sees_newest: false,
    });

    // Rule 6, the other divergence: a text file the scan cannot read is
    // dropped with nothing recorded anywhere, and is still the newest
    // thing the probe sees.
    let root = mk("unreadable");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 10, 0);
    pinned_file(&root, "notes.md", "x\n", MTIME_BASE + 500, 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            root.join("notes.md"),
            std::fs::Permissions::from_mode(0o000),
        )
        .expect("chmod 000");
    }
    cases.push(MtimeCase {
        root,
        why: "rule 6: an unreadable text member, dropped by the scan and stat'd by the probe",
        newest: Some(("notes.md", MTIME_BASE + 500, 0)),
        scan_sees_newest: false,
    });

    // Rule 2: a broken symlink. Its own lstat mtime is `now`, which is
    // newer than everything pinned here, so a port that stat'd the link
    // instead of its target would fail this case loudly.
    let root = mk("dangling-link");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 10, 0);
    #[cfg(unix)]
    std::os::unix::fs::symlink("nowhere-at-all", root.join("gone")).expect("a dangling symlink");
    cases.push(MtimeCase {
        root,
        why: "rule 2: a broken symlink, whose own mtime is now",
        newest: Some(("a.rs", MTIME_BASE + 10, 0)),
        scan_sees_newest: true,
    });

    // Rule 1's second half: `os.walk` does not follow directory links,
    // so a link to a tree of newer files contributes nothing. The
    // target is outside the root, because a subdirectory would be
    // walked on its own account and would not isolate the rule.
    let outside = mk("outside-the-roots");
    pinned_file(&outside, "far.rs", "x\n", MTIME_BASE + 500, 0);
    let root = mk("dir-link");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 10, 0);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, root.join("link")).expect("a directory symlink");
    cases.push(MtimeCase {
        root,
        why: "rule 1: followlinks=False, so a linked directory contributes nothing",
        newest: Some(("a.rs", MTIME_BASE + 10, 0)),
        scan_sees_newest: true,
    });

    // A pre-epoch mtime, which is a negative double. `SystemTime`
    // cannot express it through `duration_since(UNIX_EPOCH)`, which is
    // why `mtime_seconds` reads `st_mtim` directly.
    let root = mk("pre-epoch");
    pinned_file(&root, "old.rs", "x\n", -86_400, 0);
    cases.push(MtimeCase {
        root,
        why: "a 1969 mtime, where SystemTime's epoch arithmetic would have failed",
        newest: Some(("old.rs", -86_400, 0)),
        scan_sees_newest: true,
    });

    // Rule 5 again, with git as the authority — where the scan types
    // the unrecognised path generically instead of dropping it, so the
    // two rules agree. This is the cell that makes the divergence above
    // specific to trees with no `.git`, which is every edit workspace.
    let root = mk("unrecognised-git");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 10, 0);
    pinned_file(&root, "mystery.qqq", "x\n", MTIME_BASE + 500, 0);
    git_index(&root);
    cases.push(MtimeCase {
        root,
        why: "rule 5 with a .git: the scan types it generically, so the two rules agree",
        newest: Some(("mystery.qqq", MTIME_BASE + 500, 0)),
        scan_sees_newest: true,
    });

    // Rule 4: the git file list excludes an ignored path, and the probe
    // honours it.
    let root = mk("git-ignored");
    pinned_file(&root, "a.rs", "x\n", MTIME_BASE + 10, 0);
    pinned_file(&root, ".gitignore", "secret.rs\n", MTIME_BASE + 11, 0);
    git_index(&root);
    pinned_file(&root, "secret.rs", "x\n", MTIME_BASE + 500, 0);
    cases.push(MtimeCase {
        root,
        why: "rule 4: git ls-files, which is the only thing that reads .gitignore",
        newest: Some((".gitignore", MTIME_BASE + 11, 0)),
        scan_sees_newest: true,
    });

    cases
}

/// `newest_mtime` over a generated tree per rule, including the three
/// cells the live corpus cannot hold.
///
/// Three claims per case, and the middle one is the deliverable:
///
/// 1. the port's answer is **bit-identical** with CPython's;
/// 2. that answer is the mtime this corpus pinned on the member the
///    rule table says wins — so a corpus that agreed about the wrong
///    file fails here rather than passing twice;
/// 3. on the two divergence cases, CPython's *own* `scan_directory`
///    does not return that file. The claim that the probe's rule is
///    wider than the scan's is therefore measured against the reference
///    implementation rather than asserted from reading it.
#[test]
#[ignore = "needs python3, the installed templedb package and git"]
fn the_staleness_probe_matches_cpythons_over_the_generated_rule_table() {
    let base = candidate_scratch("mtime");
    let cases = mtime_cases(&base);
    let stdin: String = cases
        .iter()
        .map(|c| format!("{}\n", c.root.display()))
        .collect();
    let answers = parse_mtime(&run_python(PY_MTIME, &stdin));
    assert_eq!(
        answers.len(),
        cases.len(),
        "the oracle answered about {} of {} generated trees",
        answers.len(),
        cases.len()
    );

    let mut diverging = 0usize;
    for case in &cases {
        let key = case.root.display().to_string();
        let py = answers.get(&key).expect("an answer per generated tree");
        let mine = templedb_db::newest_mtime(&case.root).expect("a generated tree walks");

        // 1. Bit equality with CPython.
        assert!(
            same_mtime(mine, py.probe),
            "{} ({}): port {} vs CPython {}",
            case.why,
            key,
            show_mtime(mine),
            show_mtime(py.probe)
        );

        // 2. The answer is the file the rule table says, at the pinned
        //    mtime — read back off the filesystem rather than recomputed
        //    here, so the expectation is the file and not a float.
        match case.newest {
            None => assert!(
                mine.is_none(),
                "{}: expected no answer, got {}",
                case.why,
                show_mtime(mine)
            ),
            Some((rel, secs, nsecs)) => {
                let want = expected_mtime(&case.root.join(rel), secs, nsecs);
                assert!(
                    same_mtime(mine, Some(want)),
                    "{} ({}): expected {rel}'s mtime {} and got {}",
                    case.why,
                    key,
                    show_mtime(Some(want)),
                    show_mtime(mine)
                );
            }
        }

        // 3. Whether the scan agrees, checked against CPython's scan.
        let scan_agrees = same_mtime(py.probe, py.member);
        assert_eq!(
            scan_agrees,
            case.scan_sees_newest,
            "{} ({}): CPython's scan_directory {} the probe's answer — probe {}, newest \
             member {}, {} members and {} skipped",
            case.why,
            key,
            if scan_agrees { "returns" } else { "drops" },
            show_mtime(py.probe),
            show_mtime(py.member),
            py.members,
            py.skipped
        );
        if !case.scan_sees_newest {
            diverging += 1;
        }
    }

    eprintln!(
        "newest_mtime over the generated rule table: {} trees, 0 differ, {diverging} of them \
         answering with a file CPython's own scan_directory does not return",
        cases.len()
    );
    assert_eq!(
        diverging, 2,
        "the corpus should hold exactly the two cells where the probe's rule is wider"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// The mtime a pinned file actually carries, with the pin verified.
///
/// Read back rather than recomputed from the pin, because a filesystem
/// that cannot store nanoseconds would otherwise make this test demand
/// a value no `stat` on this machine returns — and would make the
/// *CPython comparison* above the only real assertion. The pin is
/// checked to the second, which every filesystem keeps, so a tmpfs with
/// coarse timestamps reports a clear failure here instead of a confusing
/// one two lines up.
fn expected_mtime(path: &Path, secs: i64, nsecs: u32) -> f64 {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path)
        .unwrap_or_else(|e| panic!("cannot stat the pinned {}: {e}", path.display()));
    assert_eq!(
        meta.mtime(),
        secs,
        "the pin on {} did not take: wanted {secs}s, got {}s",
        path.display(),
        meta.mtime()
    );
    if meta.mtime_nsec() as u32 != nsecs {
        eprintln!(
            "  note: {} kept {} ns of the {nsecs} ns pinned — a coarse filesystem",
            path.display(),
            meta.mtime_nsec()
        );
    }
    meta.mtime() as f64 + 1e-9 * meta.mtime_nsec() as f64
}

// ---------------------------------------------------------------------
// Step 5a: the materialize plan, against CPython's materialize_from_db.
//
// The twelfth and thirteenth oracles here, and the first two that need
// **no fence at all**. Every tree oracle from step 38 on had to prove
// the substrate held still while CPython looked at it — a tree digest
// before and after, a row fingerprint beside it, three substrates at
// once by step 43. These need none, because both substrates are built
// by the test: the database is generated (step 44's technique) and the
// tree is generated (step 45's), in a temporary `HOME` that nothing
// else on the machine knows about. Nothing can churn what nothing else
// can reach.
//
// That is also the only way this comparison could exist. The reference
// implementation here *writes a tree*, and the live trees it would
// write are the 14 canonical checkouts that `git-daemon` serves and
// that flake pins read — which the design document rules out for
// exactly this reason ("scratch trees only, deliberately"). Pointing
// CPython at `$HOME/.config/templedb/checkouts/<slug>` under a
// temporary `HOME` is what makes a destructive function diffable
// without a destructive run.
// ---------------------------------------------------------------------

/// The four tables `materialize_from_db`'s two queries name.
///
/// Column sets are the live schema's at the columns the queries touch,
/// plus `content_type`, which Python selects and never reads — carried
/// here because the *oracle* must hand the reference implementation
/// the shape it asks for even where the port declines to select it.
const MAT_SCHEMA: &str = "
CREATE TABLE projects (
    id   INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE
);
CREATE TABLE project_files (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL,
    file_path  TEXT NOT NULL,
    status     TEXT DEFAULT 'active',
    UNIQUE(project_id, file_path)
);
CREATE TABLE content_blobs (
    hash_sha256  TEXT PRIMARY KEY,
    content_text TEXT,
    content_blob BLOB,
    content_type TEXT
);
CREATE TABLE file_contents (
    file_id      INTEGER NOT NULL,
    content_hash TEXT,
    is_current   INTEGER NOT NULL DEFAULT 1
);
";

/// One corpus row: a `project_files` path and the blob behind it.
///
/// `None` content means a hollow blob — a row in `content_blobs` with
/// neither column populated, which upstream writes as an empty file.
/// `Some(Err(bytes))` is the binary column.
struct MatFile {
    path: &'static str,
    text: Option<&'static str>,
    blob: Option<&'static [u8]>,
    /// `status = 'deleted'` rather than `'active'`.
    deleted: bool,
    /// Seeded on disk before the run, and with what. `None` means the
    /// path is absent from the tree the plan is computed from.
    on_disk: Option<&'static [u8]>,
    /// Seeded executable, so `git add` records `100755` for it.
    seeded_exec: bool,
}

const PNG: &[u8] = &[0x89, 0x50, 0x4E, 0x47];

/// The `.gitignore` both the database and the seeded tree carry.
///
/// `café.txt` is the entry that reaches the quoting bug: `check-ignore`
/// prints the name back as `"caf\303\251.txt"` and Python resolves that
/// literal, so the real file is swept rather than preserved.
const MAT_GITIGNORE: &str = "secret.env\nlocal/\ncaf\u{e9}.txt\n";

/// The corpus.
///
/// Seven active rows, two deleted ones, and the on-disk state chosen so
/// that every arm of both functions is reached. The comments name the
/// arm rather than the file.
fn mat_files() -> Vec<MatFile> {
    vec![
        // Tracked, identical on disk: no conflict, rewritten, preserved.
        MatFile {
            path: ".gitignore",
            text: Some(MAT_GITIGNORE),
            blob: None,
            deleted: false,
            on_disk: Some(MAT_GITIGNORE.as_bytes()),
            seeded_exec: false,
        },
        MatFile {
            path: "README.md",
            text: Some("# matz\n"),
            blob: None,
            deleted: false,
            on_disk: Some(b"# matz\n"),
            seeded_exec: false,
        },
        // Tracked and different on disk: a conflict.
        MatFile {
            path: "src/main.rs",
            text: Some("fn main() {}\n"),
            blob: None,
            deleted: false,
            on_disk: Some(b"locally edited\n"),
            seeded_exec: false,
        },
        // Index records 100755 and the content has no shebang: git wins.
        MatFile {
            path: "bin/run.sh",
            text: Some("echo hi\n"),
            blob: None,
            deleted: false,
            on_disk: Some(b"echo hi\n"),
            seeded_exec: true,
        },
        // Index records 100644 and the content *has* a shebang: git
        // wins again, in the other direction.
        MatFile {
            path: "bin/plain.sh",
            text: Some("#!/bin/sh\necho no\n"),
            blob: None,
            deleted: false,
            on_disk: Some(b"#!/bin/sh\necho no\n"),
            seeded_exec: false,
        },
        // Binary, and different on disk: a conflict on bytes.
        MatFile {
            path: "assets/logo.png",
            text: None,
            blob: Some(PNG),
            deleted: false,
            on_disk: Some(b"not a png"),
            seeded_exec: false,
        },
        // A hollow blob with content on disk. Upstream truncates it to
        // empty and the conflict guard says nothing, which is the one
        // place the guard does not cover what the write does.
        MatFile {
            path: "empty.dat",
            text: None,
            blob: None,
            deleted: false,
            on_disk: Some(b"this will be truncated\n"),
            seeded_exec: false,
        },
        // Unknown to git, absent from disk, shebang in the database:
        // the fallback's positive arm, in a directory that has to be
        // created.
        MatFile {
            path: "nested/deep/new.sh",
            text: Some("#!/bin/sh\nnew\n"),
            blob: None,
            deleted: false,
            on_disk: None,
            seeded_exec: false,
        },
        // Unknown to git, absent from disk, no shebang.
        MatFile {
            path: "nested/deep/leaf.txt",
            text: Some("leaf\n"),
            blob: None,
            deleted: false,
            on_disk: None,
            seeded_exec: false,
        },
        // Deleted and on disk and gitignored: the precedence case.
        MatFile {
            path: "secret.env",
            text: Some("TOKEN=1\n"),
            blob: None,
            deleted: true,
            on_disk: Some(b"TOKEN=1\n"),
            seeded_exec: false,
        },
        // Deleted and absent: nothing to do, and it must not appear in
        // the active set either.
        MatFile {
            path: "already-gone.txt",
            text: Some("x\n"),
            blob: None,
            deleted: true,
            on_disk: None,
            seeded_exec: false,
        },
    ]
}

/// Untracked paths seeded into the tree, as `(relative, bytes)`.
///
/// Each one names a different branch of the sweep.
const MAT_STRAYS: &[(&str, &[u8])] = &[
    // Not in the active set, not deleted, not ignored: swept.
    ("stray.txt", b"stray"),
    // Matches `local/`: preserved as "not templedb's business".
    ("local/keep.me", b"local secret"),
    // Matches `caf\u{e9}.txt`, and `check-ignore` quotes the answer, so
    // Python never resolves it and sweeps the file anyway.
    ("caf\u{e9}.txt", b"mojibake bait"),
    // A path component in MATERIALIZE_SKIP_DIRS: never looked at.
    ("target/debris.o", b"object"),
    // A plain *file* with a skip name. The scanner's `dirs[:]` pruning
    // cannot express this and `any(part in _SKIP_DIRS …)` can.
    ("build", b"a file, not a directory"),
    // A stray alone in a directory, so the directory goes too.
    ("old/gone.txt", b"old"),
];

/// Build the generated database and return its path.
fn mat_database(dir: &Path, slug: &str, files: &[MatFile]) -> PathBuf {
    let path = dir.join("corpus.sqlite");
    let mut sql = MAT_SCHEMA.to_string();
    sql.push_str(&format!(
        "INSERT INTO projects (id, slug) VALUES (1, '{slug}');\n"
    ));
    for (i, f) in files.iter().enumerate() {
        let id = i as i64 + 1;
        let status = if f.deleted { "deleted" } else { "active" };
        sql.push_str(&format!(
            "INSERT INTO project_files (id, project_id, file_path, status) \
             VALUES ({id}, 1, '{}', '{status}');\n",
            f.path.replace('\'', "''")
        ));
        let hash = format!("h-{id}");
        let text = match f.text {
            Some(t) => format!("'{}'", t.replace('\'', "''")),
            None => "NULL".to_string(),
        };
        let blob = match f.blob {
            Some(b) => format!("X'{}'", hex(b)),
            None => "NULL".to_string(),
        };
        // `content_type` is a value the port never selects; the oracle
        // supplies it because Python's query names it.
        let kind = if f.blob.is_some() { "binary" } else { "text" };
        sql.push_str(&format!(
            "INSERT INTO content_blobs (hash_sha256, content_text, content_blob, content_type) \
             VALUES ('{hash}', {text}, {blob}, '{kind}');\n"
        ));
        sql.push_str(&format!(
            "INSERT INTO file_contents (file_id, content_hash, is_current) \
             VALUES ({id}, '{hash}', 1);\n"
        ));
    }
    materialise(&path, &sql);
    path
}

/// Seed the tree the plan is computed from.
///
/// `with_git` decides which of the two modes this run exercises: a
/// repository whose index owns the exec bit and whose `.gitignore` the
/// sweep honours, or a bare directory where `_load_git_files` returns
/// nothing, `index_modes` is empty and no path is ignored. Measured
/// 2026-11-25, 14 of 14 trees `materialize` can target are the first
/// kind — but the first materialise into a fresh path is the second,
/// and so is every edit workspace.
fn mat_seed(root: &Path, files: &[MatFile], with_git: bool) {
    std::fs::create_dir_all(root).expect("the scratch checkout");
    let mut exec_paths: Vec<&str> = Vec::new();
    for f in files {
        if let Some(bytes) = f.on_disk {
            let path = root.join(f.path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            if f.seeded_exec {
                exec_paths.push(f.path);
            }
        }
    }
    for (rel, bytes) in MAT_STRAYS {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
    // Two empty directories, one of them nested, so the `rmdir` pass
    // has something to do at two depths.
    std::fs::create_dir_all(root.join("hollowdir")).unwrap();
    std::fs::create_dir_all(root.join("hollowdir2/inner")).unwrap();
    // An untracked symlink at a tracked file. Resolution preserves it;
    // a lexical comparison would call it a stray and delete it.
    std::os::unix::fs::symlink("README.md", root.join("alias.txt")).unwrap();
    // A symlink to a directory: `is_file()` says no, `is_dir()` says
    // yes, `rmdir` fails with ENOTDIR.
    std::os::unix::fs::symlink("nested", root.join("linkdir")).unwrap();
    // A broken symlink: in neither of Python's two lists.
    std::os::unix::fs::symlink("nowhere-at-all", root.join("dangling")).unwrap();

    if !with_git {
        return;
    }
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(root)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@localhost")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@localhost")
            .output()
            .expect("git must be on PATH for this oracle");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    for rel in &exec_paths {
        let path = root.join(rel);
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
    }
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "seed"]);
}

/// The reference implementation, in a `HOME` this test owns.
///
/// Three modes. `conflicts` prints `check_checkout_conflicts`' list,
/// one `C` line per path; `materialize` runs
/// `materialize_from_db(slug, force=True)` and prints its return value
/// plus the three counters, captured off the module's own logger rather
/// than recomputed — so the numbers compared are the ones upstream
/// reports, not a second reading of its output. `refuse` is the same
/// call with `force=False`, which is step 5b's "a refusal writes
/// nothing" arm and the one mode that is expected to print `R\tNone`.
///
/// `force=True` is not a shortcut. The seeded tree holds three
/// deliberate conflicts, so `force=False` would return `None` and
/// write nothing, and the guard is diffed by the other two modes.
const PY_MATERIALIZE: &str = r#"
import logging, sys
from services import system_service

slug, mode = sys.argv[1], sys.argv[2]
svc = system_service.SystemService()

if mode == 'conflicts':
    for path in svc.check_checkout_conflicts(slug):
        print('C\t' + path)
    sys.exit(0)

lines = []
class Grab(logging.Handler):
    def emit(self, record):
        lines.append(record.getMessage())
system_service.logger.addHandler(Grab())
system_service.logger.setLevel(logging.DEBUG)

result = svc.materialize_from_db(slug, force=(mode != 'refuse'))
print('R\t' + ('None' if result is None else str(result)))
for line in lines:
    print('L\t' + line.replace('\n', ' '))
"#;

/// Run [`PY_MATERIALIZE`] with `HOME` and `TEMPLEDB_PATH` redirected.
///
/// `SUDO_USER` is removed rather than left alone: the variable is set
/// whenever this suite is run under `sudo`, and `_checkout_dir_for`
/// prefers it, so an inherited one would point the reference
/// implementation at `/home/<someone>/.config/templedb/checkouts/<slug>`
/// — a real path outside the test's `HOME`. That is the one environment
/// variable in this file whose absence is load-bearing.
fn run_materialize(home: &Path, db: &Path, slug: &str, mode: &str) -> String {
    let (interpreter, pythonpath) = reference_runtime();
    let output = Command::new(&interpreter)
        .arg("-c")
        .arg(PY_MATERIALIZE)
        .arg(slug)
        .arg(mode)
        .env("PYTHONPATH", pythonpath)
        .env("TEMPLEDB_PATH", db)
        .env("HOME", home)
        .env_remove("SUDO_USER")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("cannot run the launcher's interpreter {interpreter}: {e}"));
    assert!(
        output.status.success(),
        "the materialize oracle failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the oracle's stdout is UTF-8")
}

/// Relative path of `abs` under `root`, as a string.
fn mat_rel(root: &Path, abs: &Path) -> String {
    abs.strip_prefix(root)
        .unwrap_or_else(|_| panic!("{} is not under {}", abs.display(), root.display()))
        .to_string_lossy()
        .into_owned()
}

/// Make a tree removable again.
///
/// `materialize` re-locks every file it writes — `mode & ~0o222` — so a
/// plain `remove_dir_all` after a successful run fails on the first
/// directory whose write bit upstream cleared. Nothing in the port does
/// this; it is cleanup after the reference implementation.
fn mat_unlock(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let link = entry.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        if link {
            continue;
        }
        if path.is_dir() {
            mat_unlock(&path);
        }
        if let Ok(meta) = std::fs::metadata(&path) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o200);
            let _ = std::fs::set_permissions(&path, perms);
        }
    }
}

/// Is this path executable to its owner?
fn mat_exec(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// One run of the whole comparison, in one mode.
///
/// Returns `(candidates_before, writes, unlinks, preserved, rmdirs)`
/// for the summary line.
fn mat_compare(with_git: bool) -> (usize, usize, usize, usize, usize) {
    let slug = "matz";
    // `reserve` rather than `claim`: this arm leaves read-only
    // *directories* behind, and removal needs write permission on the
    // directory, so the wipe has to follow `mat_unlock`. The claim is
    // still the first thing that happens.
    let base = scratch::reserve(std::env::temp_dir().join(format!(
        "templedb-rs-matplan-{}-{}",
        if with_git { "git" } else { "bare" },
        std::process::id()
    )));
    mat_unlock(&base);
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let dbdir = base.join("db");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&dbdir).unwrap();

    let files = mat_files();
    let db = mat_database(&dbdir, slug, &files);
    let root = home
        .join(".config")
        .join("templedb")
        .join("checkouts")
        .join(slug);

    // The port's own path arithmetic, checked against the directory the
    // reference implementation is about to write to.
    assert_eq!(
        templedb_db::checkout_dir(slug, None, Some(&home.to_string_lossy())),
        root,
        "checkout_dir must name the tree `_checkout_dir_for` builds"
    );

    mat_seed(&root, &files, with_git);

    let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");

    // --- the `force = False` guard, before anything overwrites it ----
    let mine_conflicts = templedb_db::conflicts(&store, 1, &root).expect("the conflict guard");
    let theirs_text = run_materialize(&home, &db, slug, "conflicts");
    let mut theirs_conflicts: Vec<String> = theirs_text
        .lines()
        .filter_map(|l| l.strip_prefix("C\t"))
        .map(str::to_string)
        .collect();
    // Python's list is the query's order, which has none. The port's
    // `ORDER BY pf.file_path` is the divergence; comparing sorted is
    // what makes the two comparable, and the port's being already
    // sorted is asserted rather than assumed.
    let mut sorted = mine_conflicts.clone();
    sorted.sort();
    assert_eq!(
        mine_conflicts, sorted,
        "the port's conflict list must come back in path order"
    );
    theirs_conflicts.sort();
    assert_eq!(
        mine_conflicts, theirs_conflicts,
        "the conflict guard disagrees with CPython's"
    );

    // --- the plan, computed from the tree as seeded -------------------
    let before = templedb_db::sweep_walk(&root).expect("the pre-run walk");
    let candidates_before = before.candidates();
    let dirs_before: BTreeSet<String> = before.directories().into_iter().collect();
    let plan = templedb_db::plan_for(&store, 1, &root).expect("the plan");

    // --- the reference implementation writes the tree ----------------
    let out = run_materialize(&home, &db, slug, "materialize");
    let returned = out
        .lines()
        .find_map(|l| l.strip_prefix("R\t"))
        .expect("the oracle prints its return value");
    assert_eq!(
        returned,
        root.to_string_lossy(),
        "materialize_from_db refused the run: {out}"
    );
    let logged: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("L\t")).collect();

    // --- the tree afterwards -----------------------------------------
    let after = templedb_db::sweep_walk(&root).expect("the post-run walk");
    let after_files: BTreeSet<String> = after.candidates().into_iter().collect();
    let dirs_after: BTreeSet<String> = after.directories().into_iter().collect();

    let unlinked: BTreeSet<String> = plan
        .unlinks
        .iter()
        .map(|u| mat_rel(&root, &u.path))
        .collect();
    let written: BTreeSet<String> = plan.writes.iter().map(|w| w.file_path.clone()).collect();
    let mut expected: BTreeSet<String> = candidates_before
        .iter()
        .filter(|c| !unlinked.contains(*c))
        .cloned()
        .collect();
    expected.extend(written.iter().cloned());

    assert!(
        expected == after_files,
        "the tree CPython left is not the one the plan predicted — {}",
        describe_strings(
            "survivors",
            &expected.iter().cloned().collect::<Vec<_>>(),
            &after_files.iter().cloned().collect::<Vec<_>>()
        )
    );

    // Every write's bytes, and its exec verdict.
    let active = templedb_db::active_files(&store, 1).expect("the active set");
    assert_eq!(
        active.len(),
        plan.writes.len(),
        "one write per active row, in the same order"
    );
    for (row, write) in active.iter().zip(plan.writes.iter()) {
        assert_eq!(row.file_path, write.file_path);
        let path = root.join(&row.file_path);
        let got = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{} should exist after materialize: {e}", row.file_path));
        assert_eq!(
            hex(&got),
            hex(row.payload.bytes()),
            "{} holds different bytes than the plan would write",
            row.file_path
        );
        assert_eq!(
            mat_exec(&path),
            write.exec,
            "{} exec bit: plan said {} (from {:?}), CPython left {}",
            row.file_path,
            write.exec,
            write.exec_from,
            mat_exec(&path)
        );
    }

    // The directories the `rmdir` pass removed.
    let gone_dirs: Vec<String> = dirs_before.difference(&dirs_after).cloned().collect();
    let planned_dirs: Vec<String> = {
        let mut v: Vec<String> = plan.empty_dirs.iter().map(|p| mat_rel(&root, p)).collect();
        v.sort();
        v
    };
    assert!(
        planned_dirs == gone_dirs,
        "the empty-directory sweep removed a different set — {}",
        describe_strings("rmdir", &planned_dirs, &gone_dirs)
    );

    // The three counters, off upstream's own log lines.
    let materialized = logged
        .iter()
        .find(|l| l.starts_with("Materialized "))
        .unwrap_or_else(|| panic!("no 'Materialized' log line in {logged:?}"));
    assert!(
        materialized.starts_with(&format!("Materialized {} files ", plan.written())),
        "upstream counted differently: {materialized:?} against {} writes",
        plan.written()
    );
    if plan.deleted() > 0 {
        assert!(
            materialized.contains(&format!("({} stale removed)", plan.deleted())),
            "upstream counted a different number of removals: {materialized:?} against {}",
            plan.deleted()
        );
    }
    let preserved_line = logged.iter().find(|l| l.starts_with("Preserved "));
    match (preserved_line, plan.preserved_ignored()) {
        (Some(line), n) if n > 0 => assert!(
            line.starts_with(&format!("Preserved {n} gitignored")),
            "upstream preserved a different number: {line:?} against {n}"
        ),
        (None, 0) => {}
        (line, n) => panic!("preserved-count mismatch: upstream {line:?}, plan {n}"),
    }

    let counts = (
        candidates_before.len(),
        plan.written(),
        plan.deleted(),
        plan.preserved_ignored(),
        plan.empty_dirs.len(),
    );
    mat_unlock(&base);
    let _ = std::fs::remove_dir_all(&base);
    counts
}

/// The plan predicts the tree CPython's `materialize_from_db` leaves.
///
/// The strongest form of evidence available for a function whose effect
/// is a filesystem: not "the two implementations agree about a list"
/// but "the list says exactly which files the reference implementation
/// will leave, which bytes each will hold, which it will remove, which
/// directories will go, and what its own counters will say" — checked
/// against a real run, in both of the scanner's two membership modes.
///
/// Why it needs no fence is at the top of this section. Why `force =
/// True` is in [`PY_MATERIALIZE`]'s doc comment.
#[test]
#[ignore = "needs python3, the installed templedb package and a git binary"]
fn the_materialize_plan_predicts_the_tree_cpython_writes() {
    for with_git in [true, false] {
        let (candidates, written, deleted, preserved, rmdirs) = mat_compare(with_git);
        eprintln!(
            "materialize plan ({}): {candidates} candidates, {written} writes, \
             {deleted} removals, {preserved} preserved, {rmdirs} directories — 0 differ",
            if with_git { "with .git" } else { "no .git" }
        );
    }
}

/// The two behaviours this step reproduces rather than fixes, pinned.
///
/// Both are upstream bugs, both are dormant on live data, and both are
/// pinned *here* rather than only described in the README — so if
/// upstream fixes either one this test fails and the note comes down
/// with it. Step 45's rule about asserting a divergence instead of
/// skipping the case.
///
/// 1. **A gitignored non-ASCII name is swept.** `check-ignore` prints
///    `"caf\303\251.txt"` because `core.quotePath` defaults to true,
///    Python resolves that literal against the checkout, and the real
///    `café.txt` never enters `ignored_paths`. Measured 2026-11-25:
///    53 ignored paths across the 14 trees `materialize` can target,
///    0 of them quoted.
///
/// 2. **`local/keep.me` survives and `café.txt` does not**, in the same
///    run, from the same `.gitignore`. That is what makes it a quoting
///    bug rather than an ignore-semantics one.
#[test]
#[ignore = "needs a git binary"]
fn a_gitignored_non_ascii_name_is_swept_because_git_quotes_it() {
    let base = scratch::claim(
        std::env::temp_dir().join(format!("templedb-rs-matquote-{}", std::process::id())),
    );
    std::fs::write(base.join(".gitignore"), MAT_GITIGNORE).unwrap();
    std::fs::write(base.join("caf\u{e9}.txt"), b"bait").unwrap();
    std::fs::create_dir_all(base.join("local")).unwrap();
    std::fs::write(base.join("local/keep.me"), b"kept").unwrap();
    let out = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&base)
        .output()
        .expect("git must be on PATH");
    assert!(out.status.success());

    let swept = templedb_db::sweep_walk(&base).expect("the walk");
    let candidates = swept.candidates();
    assert!(
        candidates.contains(&"caf\u{e9}.txt".to_string()),
        "the non-ASCII name is a candidate: {candidates:?}"
    );
    let ignored = templedb_db::gitignored(&base, &candidates).expect("check-ignore");

    // `local/keep.me` resolves and is preserved.
    assert!(
        ignored.contains(&templedb_db::realpath(&base.join("local/keep.me"))),
        "an ASCII ignored path is preserved: {ignored:?}"
    );
    // `café.txt` does not, because what came back was the quoted form.
    assert!(
        !ignored.contains(&templedb_db::realpath(&base.join("caf\u{e9}.txt"))),
        "the non-ASCII ignored path must NOT be preserved — that is the bug: {ignored:?}"
    );
    // And the quoted literal is what landed in the set instead, which
    // is the evidence that this is quoting and not an ignore rule.
    assert!(
        ignored.contains(&templedb_db::realpath(&base.join("\"caf\\303\\251.txt\""))),
        "the quoted literal is what Python resolves: {ignored:?}"
    );

    // Confirm against git directly, so the test fails if `quotePath`
    // stops defaulting on rather than if this port stops reproducing it.
    let raw = Command::new("git")
        .args(["check-ignore", "--stdin", "--no-index"])
        .current_dir(&base)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"caf\xc3\xa9.txt\nlocal/keep.me\n")?;
            child.wait_with_output()
        })
        .expect("git check-ignore");
    let text = String::from_utf8_lossy(&raw.stdout);
    assert!(
        text.contains("\"caf\\303\\251.txt\""),
        "git quoted the non-ASCII path: {text:?}"
    );

    let _ = std::fs::remove_dir_all(&base);
}

/// The plan is computable over every tree `materialize` can target.
///
/// Read-only, and the only tree test in this file that runs **no
/// reference implementation at all** — deliberately. CPython's
/// `materialize_from_db` writes, and the trees it would write here are
/// the 14 canonical checkouts `git-daemon` serves and flake pins read,
/// which the design document rules out ("scratch trees only,
/// deliberately"). So the live corpus gets the half that is safe: the
/// plan is computed against the real database and the real trees, and
/// nothing is applied.
///
/// What that is worth, stated rather than implied. It is **not** a
/// parity measurement — there is nothing to diff against. It checks
/// three things a generated corpus cannot: that the queries run against
/// the live schema, that the walk and both `git` calls survive real
/// trees at real scale, and what `materialize` would *currently* do if
/// it ran. The third is the reason to print the table.
#[test]
#[ignore = "needs the live database, the live trees and a git binary"]
fn the_plan_is_computable_over_every_canonical_checkout() {
    use templedb_db::Store as _;
    let store = templedb_db::SqliteStore::open_ro(&templedb_db::db_path().expect("a database"))
        .expect("the live database");
    let rows = store
        .query("SELECT id, slug FROM projects ORDER BY slug", &[])
        .expect("the project list");

    let started = Instant::now();
    let mut trees = 0usize;
    let (mut writes, mut stale, mut db_deleted, mut preserved, mut rmdirs) = (0, 0, 0, 0, 0);
    for row in &rows {
        let id = row.get_i64(0).expect("an id");
        let slug = row.get_string(1).expect("a slug");
        let root = templedb_db::checkout_dir_for(&slug);
        if !root.is_dir() {
            continue;
        }
        let plan = templedb_db::plan_for(&store, id, &root)
            .unwrap_or_else(|e| panic!("planning {slug}: {e}"));
        trees += 1;
        let s = plan
            .unlinks
            .iter()
            .filter(|u| u.reason == templedb_db::Reason::Stale)
            .count();
        let d = plan.deleted() - s;
        writes += plan.written();
        stale += s;
        db_deleted += d;
        preserved += plan.preserved_ignored();
        rmdirs += plan.empty_dirs.len();
        eprintln!(
            "  {slug:30} writes={:5} stale={:4} db-deleted={:3} preserved={:3} rmdir={:3}",
            plan.written(),
            s,
            d,
            plan.preserved_ignored(),
            plan.empty_dirs.len()
        );
    }
    eprintln!(
        "materialize plan over {trees} live trees in {:.1} s: {writes} writes, \
         {stale} stale removals, {db_deleted} db-deleted removals, {preserved} preserved, \
         {rmdirs} directories",
        started.elapsed().as_secs_f64()
    );
    // The fleet has 14 directories under the canonical root and 2 of
    // them are not projects, so the loop reaches at most 12 — and the
    // assertion is on the floor rather than the figure, because a
    // checkout is a materialise away from existing.
    assert!(
        trees >= 10,
        "only {trees} canonical checkouts resolved; the corpus should be about a dozen"
    );
    assert!(writes > 0, "no tree had anything to write");
}

// ---------------------------------------------------------------------
// Step 5b: the materialize *effect*, diffed as two trees.
//
// The fourteenth and fifteenth oracles in this file, and the first two
// anywhere in this port that compare what two implementations *did*
// rather than what they said about it. Step 5a could only ask whether
// the port's plan described the tree CPython went on to write; this
// writes both trees — same corpus, same seeding, two `HOME`s that
// differ in nothing else — and diffs them entry for entry: relative
// path, kind, permission word, bytes, symlink target. Then it diffs
// what `git` recorded, which is the only part of a materialise that a
// mirror push, a flake pin or `git-daemon` can see.
//
// `.git` is excluded from the entry diff and compared through git
// instead. `git ls-files -s` is the index — mode, blob hash, stage and
// path per entry — so identical output means identical bytes *and*
// identical recorded modes; `git log --format=%s` is the subjects. The
// object database cannot be compared directly, because a commit holds
// the clock and step 13's injectable instant does not reach `git`.
//
// It needs no fence, for step 5a's reason and one more: both substrates
// are built by the test, and now *both effects* are too. Nothing can
// churn what nothing else can reach.
// ---------------------------------------------------------------------

/// Make the reference implementation's `git` read the same
/// configuration the port's does.
///
/// The one asymmetry in this comparison, and it is structural:
/// `_checkout_dir_for` is built from `HOME`, so CPython must run under
/// a redirected one, while the port's four `git` calls are in-process
/// and run under the real one. Git reads `$HOME/.gitconfig` and
/// `$HOME/.config/git/{config,ignore}`, so without this the two sides
/// could disagree about `core.autocrlf` (blob hashes),
/// `init.defaultBranch` (where the commit lands) or `core.excludesFile`
/// (which strays survive the sweep) — and every one of those would read
/// as a parity failure.
///
/// Measured 2026-11-25 on this machine: the three files hold a name, an
/// email, two `gh` credential helpers and **one** ignore pattern,
/// `**/.claude/settings.local.json`, which no path in this corpus
/// matches. So the exposure today is nil and copying is what keeps it
/// nil rather than what fixes it. Step 5a's oracle carries the same
/// asymmetry and does not need this, because only one side of that
/// comparison runs `git` at all — which is exactly the sort of
/// dependency that is invisible until a second side appears.
fn mat_share_git_config(home: &Path) {
    let Ok(real) = std::env::var("HOME") else {
        return;
    };
    let real = PathBuf::from(real);
    if real == home {
        return;
    }
    let global = real.join(".gitconfig");
    if global.is_file() {
        std::fs::copy(&global, home.join(".gitconfig")).expect("copying ~/.gitconfig");
    }
    let xdg = real.join(".config").join("git");
    if !xdg.is_dir() {
        return;
    }
    let dest = home.join(".config").join("git");
    std::fs::create_dir_all(&dest).expect("the scratch XDG git directory");
    for entry in std::fs::read_dir(&xdg).expect("~/.config/git").flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), dest.join(entry.file_name()))
                .expect("copying an XDG git config file");
        }
    }
}

/// This path's permission word, low twelve bits.
fn mat_mode(path: &Path) -> u32 {
    std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o7777)
        .unwrap_or_else(|e| panic!("stat {}: {e}", path.display()))
}

/// Every entry under `root` with `.git` excluded, as relative path →
/// everything a materialise decides about it.
///
/// Directories are in the map in their own right, so an `rmdir` that
/// happened on one side and not the other is a difference here rather
/// than an absence nothing notices. Symlinks are recorded by target and
/// never followed: the corpus holds one pointing at a tracked file, one
/// at a directory and one at nothing, and following any of the three
/// would make this agree with itself instead of with CPython. File
/// contents are hex rather than a hash, because the corpus is eleven
/// small rows and a hash would make a failure say only "different".
fn mat_entries(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    mat_walk(root, root, &mut out);
    out
}

fn mat_walk(root: &Path, at: &Path, out: &mut BTreeMap<String, String>) {
    let entries = std::fs::read_dir(at).unwrap_or_else(|e| panic!("reading {}: {e}", at.display()));
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy() == ".git" {
            continue;
        }
        let path = entry.path();
        let rel = mat_rel(root, &path);
        let kind = entry.file_type().expect("a dirent type");
        if kind.is_symlink() {
            let target = std::fs::read_link(&path).expect("a symlink target");
            out.insert(rel, format!("symlink -> {}", target.to_string_lossy()));
        } else if kind.is_dir() {
            out.insert(rel, format!("dir {:04o}", mat_mode(&path)));
            mat_walk(root, &path, out);
        } else {
            let bytes =
                std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
            out.insert(rel, format!("file {:04o} {}", mat_mode(&path), hex(&bytes)));
        }
    }
}

/// A [`mat_entries`] map as lines, for [`describe_strings`].
fn mat_lines(entries: &BTreeMap<String, String>) -> Vec<String> {
    entries.iter().map(|(k, v)| format!("{k}\t{v}")).collect()
}

/// What `git` recorded about the tree.
///
/// The index is read with `ls-files -s` rather than `status`, because
/// the mode is the point: `100755` against `100644` is the difference
/// two outages came from, and it is recorded in the index whether or
/// not the working tree agrees.
fn mat_git_state(root: &Path) -> Vec<String> {
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(root)
            .stdin(Stdio::null())
            .output()
            .expect("git must be on PATH for this oracle");
        assert!(
            out.status.success(),
            "git {args:?} failed in {}: {}",
            root.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let mut lines = Vec::new();
    for line in git(&["ls-files", "-s"]).lines() {
        lines.push(format!("index\t{line}"));
    }
    for line in git(&["log", "--format=%s"]).lines() {
        lines.push(format!("subject\t{line}"));
    }
    lines.push(format!(
        "export-ok\t{}",
        root.join(".git").join("git-daemon-export-ok").is_file()
    ));
    lines
}

/// Seed one scratch `HOME`, as `(home, the checkout inside it)`.
///
/// The checkout is named by the port's own [`templedb_db::checkout_dir`]
/// rather than by joining four components here, which is what makes it
/// the same directory `_checkout_dir_for` is about to build — step 5a
/// asserts that equality and this relies on it.
fn mat_home(
    base: &Path,
    name: &str,
    slug: &str,
    files: &[MatFile],
    with_git: bool,
) -> (PathBuf, PathBuf) {
    let home = base.join(name);
    std::fs::create_dir_all(&home).expect("the scratch HOME");
    mat_share_git_config(&home);
    let root = templedb_db::checkout_dir(slug, None, Some(&home.to_string_lossy()));
    mat_seed(&root, files, with_git);
    (home, root)
}

/// One run of the effect comparison, in one membership mode.
///
/// Returns `(entries, writes, removals, rmdirs)` for the summary line.
fn mat_apply_compare(with_git: bool) -> (usize, usize, usize, usize) {
    let slug = "matz";
    // `reserve` for [`mat_compare`]'s reason: the wipe follows the
    // permission repair, and the claim precedes both.
    let base = scratch::reserve(std::env::temp_dir().join(format!(
        "templedb-rs-mateffect-{}-{}",
        if with_git { "git" } else { "bare" },
        std::process::id()
    )));
    mat_unlock(&base);
    let _ = std::fs::remove_dir_all(&base);

    let files = mat_files();
    let dbdir = base.join("db");
    std::fs::create_dir_all(&dbdir).expect("the scratch database directory");
    let db = mat_database(&dbdir, slug, &files);

    // One database and two `HOME`s. The database is read by both and
    // written by neither, so sharing it removes a way the two sides
    // could be handed different rows.
    let (home, theirs) = mat_home(&base, "theirs", slug, &files, with_git);
    let (_, mine) = mat_home(&base, "mine", slug, &files, with_git);

    let seeded = mat_entries(&theirs);
    assert!(
        seeded == mat_entries(&mine),
        "the two seeded trees must start identical — {}",
        describe_strings("seed", &mat_lines(&seeded), &mat_lines(&mat_entries(&mine)))
    );
    let seeded_git = with_git.then(|| mat_git_state(&theirs));

    let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");

    // --- force = false: both refuse, and a refusal writes nothing ----
    //
    // *Which* paths the guard names is step 5a's comparison and is not
    // repeated here. What this arm is for is the effect: upstream's
    // `return None` is above the mkdir and the port's
    // `Refused(Conflicts)` is above `Plan::apply`, so both trees must
    // still be the seeded one afterwards.
    let refused_text = run_materialize(&home, &db, slug, "refuse");
    assert!(
        refused_text.lines().any(|l| l == "R\tNone"),
        "materialize_from_db(force=False) should have refused the seeded tree: {refused_text}"
    );
    match templedb_db::materialize(&store, 1, &mine, false).expect("the refusal") {
        templedb_db::MaterializeOutcome::Refused(templedb_db::MaterializeRefusal::Conflicts(
            list,
        )) => assert!(!list.is_empty(), "a refusal with an empty conflict list"),
        other => panic!("the port should have refused: {other:?}"),
    }
    assert!(
        mat_entries(&theirs) == seeded,
        "CPython's refusal changed the tree — {}",
        describe_strings(
            "after refusal",
            &mat_lines(&seeded),
            &mat_lines(&mat_entries(&theirs))
        )
    );
    assert!(
        mat_entries(&mine) == seeded,
        "the port's refusal changed the tree — {}",
        describe_strings(
            "after refusal",
            &mat_lines(&seeded),
            &mat_lines(&mat_entries(&mine))
        )
    );
    if let Some(before) = &seeded_git {
        assert_eq!(
            *before,
            mat_git_state(&theirs),
            "CPython's refusal reached git"
        );
        assert_eq!(
            *before,
            mat_git_state(&mine),
            "the port's refusal reached git"
        );
    }

    // --- force = true: both write ------------------------------------
    let out = run_materialize(&home, &db, slug, "materialize");
    let returned = out
        .lines()
        .find_map(|l| l.strip_prefix("R\t"))
        .expect("the oracle prints its return value");
    assert_eq!(
        returned,
        theirs.to_string_lossy(),
        "materialize_from_db refused the run: {out}"
    );
    let logged: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("L\t")).collect();

    let done = match templedb_db::materialize(&store, 1, &mine, true).expect("the materialise") {
        templedb_db::MaterializeOutcome::Done(m) => m,
        other => panic!("the port refused a forced run: {other:?}"),
    };
    assert!(
        done.refused.is_empty(),
        "an unlink was refused in a tree this test owns: {:?}",
        done.refused
    );
    assert_eq!(
        done.initialised, !with_git,
        "`git init` should run exactly when the seed had no `.git`"
    );

    // --- the two trees, entry for entry ------------------------------
    let theirs_state = mat_entries(&theirs);
    let mine_state = mat_entries(&mine);
    assert!(
        theirs_state == mine_state,
        "the two materialised trees differ — {}",
        describe_strings(
            "entries",
            &mat_lines(&mine_state),
            &mat_lines(&theirs_state)
        )
    );

    // --- what git recorded -------------------------------------------
    let theirs_git = mat_git_state(&theirs);
    let mine_git = mat_git_state(&mine);
    assert!(
        theirs_git == mine_git,
        "git recorded different things — {}",
        describe_strings("git", &mine_git, &theirs_git)
    );
    assert!(
        mine_git
            .iter()
            .any(|l| l == &format!("subject\tTempleDB materialize ({} files)", done.written)),
        "no materialize commit in {mine_git:?}"
    );

    // --- the counters, off upstream's own logger ---------------------
    //
    // `log_line` is the port's rendering of upstream's final line, and
    // the only thing in it that is not a counter is the path — so
    // substituting one root for the other turns it into a whole-line
    // comparison rather than three number comparisons.
    let materialized = logged
        .iter()
        .find(|l| l.starts_with("Materialized "))
        .unwrap_or_else(|| panic!("no 'Materialized' log line in {logged:?}"));
    assert_eq!(
        *materialized,
        done.log_line()
            .replace(&*mine.to_string_lossy(), &theirs.to_string_lossy())
            .as_str(),
        "upstream's final line is not the one the port would print"
    );
    if done.deleted > 0 {
        assert!(
            logged.iter().any(|l| *l
                == format!(
                    "Removed {} stale files no longer in DB active set",
                    done.deleted
                )),
            "upstream counted a different number of removals than {} in {logged:?}",
            done.deleted
        );
    }
    let preserved_line = logged.iter().find(|l| l.starts_with("Preserved "));
    match (preserved_line, done.preserved_ignored) {
        (Some(line), n) if n > 0 => assert!(
            line.starts_with(&format!("Preserved {n} gitignored")),
            "upstream preserved a different number: {line:?} against {n}"
        ),
        (None, 0) => {}
        (line, n) => panic!("preserved-count mismatch: upstream {line:?}, port {n}"),
    }

    let counts = (
        theirs_state.len(),
        done.written,
        done.deleted,
        done.removed_dirs,
    );
    mat_unlock(&base);
    let _ = std::fs::remove_dir_all(&base);
    counts
}

/// The port's materialise leaves the tree CPython's leaves.
///
/// The strongest evidence this project can produce about a destructive
/// function: not "the plan predicted the run" but "the two runs are the
/// same tree" — every surviving path, its permission word, its bytes,
/// every symlink's target, every directory that survived the `rmdir`
/// pass, what the index records for each file, what the history says,
/// and upstream's own three counters against the port's. In both of the
/// scanner's two membership modes, and with the `force = False` arm
/// checked first so that a refusal is shown to write nothing while the
/// seeded tree is still there to be equal to.
#[test]
#[ignore = "needs python3, the installed templedb package and a git binary"]
fn the_materialize_effect_is_the_tree_cpython_writes() {
    for with_git in [true, false] {
        let (entries, written, deleted, rmdirs) = mat_apply_compare(with_git);
        eprintln!(
            "materialize effect ({}): {entries} surviving entries, {written} writes, \
             {deleted} removals, {rmdirs} directories removed — 0 differ",
            if with_git { "with .git" } else { "no .git" }
        );
    }
}

/// An empty active set leaves the tree alone in both implementations.
///
/// The guard the read half did not have, and the one arm of this step
/// where the port had to *add* a branch rather than transcribe one:
/// `if not files: return None` sits above the mkdir and above the
/// sweep, so [`templedb_db::plan_for`] — which has no such arm — would
/// plan zero writes and unlink every non-ignored file in the tree. The
/// unit test asserts the port refuses; this asserts the thing that
/// makes refusing correct, which is that CPython refuses too and leaves
/// the tree untouched.
///
/// One membership mode is enough and the reason is the guard's
/// position: it is above everything that reads git, so neither
/// `index_modes` nor `check-ignore` is reached either way.
#[test]
#[ignore = "needs python3, the installed templedb package and a git binary"]
fn an_empty_active_set_leaves_both_trees_alone() {
    let slug = "matz";
    // `reserve` for [`mat_compare`]'s reason.
    let base = scratch::reserve(
        std::env::temp_dir().join(format!("templedb-rs-matnofiles-{}", std::process::id())),
    );
    mat_unlock(&base);
    let _ = std::fs::remove_dir_all(&base);

    // Every row `deleted`, so the three-table join admits none — which
    // is the live shape this is standing in for: 375 `status =
    // 'deleted'` rows across 9 projects, and a project whose rows are
    // all of that kind is one `file rm` sweep away.
    let files: Vec<MatFile> = mat_files()
        .into_iter()
        .map(|f| MatFile { deleted: true, ..f })
        .collect();
    let dbdir = base.join("db");
    std::fs::create_dir_all(&dbdir).expect("the scratch database directory");
    let db = mat_database(&dbdir, slug, &files);

    let (home, theirs) = mat_home(&base, "theirs", slug, &files, true);
    let (_, mine) = mat_home(&base, "mine", slug, &files, true);
    let seeded = mat_entries(&theirs);
    assert!(
        !seeded.is_empty(),
        "the seeded tree should have something to lose"
    );
    assert!(seeded == mat_entries(&mine), "the two seeded trees differ");

    let out = run_materialize(&home, &db, slug, "materialize");
    assert!(
        out.lines().any(|l| l == "R\tNone"),
        "materialize_from_db should refuse a project with no active rows: {out}"
    );
    assert!(
        out.lines()
            .any(|l| l == format!("L\tNo files to materialize for {slug}")),
        "upstream should say why it refused: {out}"
    );

    let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");
    assert_eq!(
        templedb_db::materialize(&store, 1, &mine, true).expect("the refusal"),
        templedb_db::MaterializeOutcome::Refused(templedb_db::MaterializeRefusal::NoFiles)
    );

    assert!(
        mat_entries(&theirs) == seeded,
        "CPython emptied the tree — {}",
        describe_strings(
            "after",
            &mat_lines(&seeded),
            &mat_lines(&mat_entries(&theirs))
        )
    );
    assert!(
        mat_entries(&mine) == seeded,
        "the port emptied the tree — {}",
        describe_strings(
            "after",
            &mat_lines(&seeded),
            &mat_lines(&mat_entries(&mine))
        )
    );
    eprintln!(
        "empty active set: {} entries seeded, 0 written, 0 removed, both refused",
        seeded.len()
    );

    mat_unlock(&base);
    let _ = std::fs::remove_dir_all(&base);
}

// =====================================================================
// `cli.commands.commit.CommitCommand._detect_conflicts`, the layer's
// step 6 read half — the seventh Python module in this file, for the
// reason the block above `PY_CONTENT` gives each time: it shares this
// file's corpus, its fence and its interpreter.
//
// Two arms, because the subject has two halves and only one of them is
// reachable on live data.
//
//   * [`PY_CONFLICTS`] drives `_detect_conflicts` itself over the same
//     `(project, tree)` pairs [`scan_corpus`] builds, and compares the
//     conflict records field for field. That is the queries and the
//     decision.
//   * [`PY_COMMIT_ABORT`] runs the whole `templedb commit` command
//     against a *generated* database and byte-diffs its stdout. That
//     is the rendering, and it is the only way to get it: the print
//     block lives in `commit()` rather than in `_detect_conflicts`, so
//     an oracle that reassembled the lines would be comparing two
//     transcriptions. The command returns 1 from the conflict branch
//     without opening its transaction, which is what makes running it
//     safe.
// =====================================================================

/// `_detect_conflicts` over the pairs `_scan_changes` is scanned over.
///
/// The two functions are called in `commit()`'s own order and with
/// `commit()`'s own arguments, so the second one's input is the first
/// one's output rather than a list this oracle built. A disagreement
/// about a conflict therefore cannot be a disagreement about the scan —
/// and if it were, the scan's own oracle above would have said so
/// first.
///
/// stdout is captured for the duration, exactly as [`PY_SCAN_CHANGES`]
/// does and for the same reason: `_scan_changes` prints its `lost`
/// block, which would otherwise corrupt this protocol. Nothing in
/// `_detect_conflicts` prints.
///
/// `C` lines carry six fields and **not** the `kind`, because Python
/// has no such field — the two branches are told apart downstream by a
/// substring test on `changed_by`, which the port reproduces. So what
/// is compared here is the six values a conflict *is*, and the port's
/// `ConflictKind` is checked against the same substring test on the
/// Rust side rather than against a field the oracle could not supply.
///
/// The exception arm reports a type name only, for
/// [`PY_SCAN_CHANGES`]'s reason: what `commit()` does with an
/// exception from either call is the same outer `except`, and the two
/// implementations word their messages differently.
const PY_CONFLICTS: &str = r#"
import sys, io
from pathlib import Path
from cli.commands.commit import CommitCommand
from importer.scanner import FileScanner

real = sys.stdout
h = lambda s: s.encode("utf-8", "surrogateescape").hex()
u = lambda s: bytes.fromhex(s).decode("utf-8", "surrogateescape")
o = lambda v: "-" if v is None else h(str(v))

cmd = CommitCommand()

for line in sys.stdin:
    line = line.rstrip("\n")
    if not line:
        continue
    tag, _, payload = line.partition("\t")
    if tag != "ROOT":
        continue
    hexroot, _, pid = payload.partition("\t")
    root = u(hexroot)
    pid = int(pid)
    real.write("R\t" + hexroot + "\t" + str(pid) + "\n")
    buf = io.StringIO()
    err = None
    try:
        cmd.scanner = FileScanner(Path(root))
        sys.stdout = buf
        changes = cmd._scan_changes(pid, Path(root))
        conflicts = cmd._detect_conflicts(pid, Path(root), changes["modified"])
    except Exception as e:
        err = type(e).__name__
    finally:
        sys.stdout = real
    if err is not None:
        real.write("X\t" + h(err) + "\n")
        real.flush()
        continue
    real.write("N\t" + str(len(changes["modified"])) + "\n")
    for c in conflicts:
        real.write("C\t" + "\t".join([
            h(c["file_path"]),
            o(c.get("file_id")),
            o(c.get("your_version")),
            o(c.get("current_version")),
            o(c.get("changed_by")),
            o(c.get("changed_at")),
            o(c.get("reason")),
        ]) + "\n")
    real.flush()
"#;

/// One pair's answer from [`PY_CONFLICTS`].
#[derive(Debug, Default, PartialEq, Eq)]
struct PyConflicts {
    root: String,
    project_id: i64,
    /// `Some` when either call raised; the string is the type name.
    raised: Option<String>,
    /// `len(changes['modified'])` — how many files were judged.
    judged: usize,
    /// `(path, file_id, your_version, current_version, changed_by,
    /// changed_at, reason)`, each rendered the way Python's f-strings
    /// render it and `-` for an absent key.
    conflicts: Vec<[String; 7]>,
}

fn parse_conflicts(text: &str) -> Vec<PyConflicts> {
    let mut out: Vec<PyConflicts> = Vec::new();
    for line in text.lines() {
        let (tag, payload) = line.split_once('\t').unwrap_or((line, ""));
        match tag {
            "R" => {
                let (root, pid) = payload.split_once('\t').expect("an R line's two fields");
                out.push(PyConflicts {
                    root: unhex_str(root),
                    project_id: pid.parse().expect("a numeric project id"),
                    ..PyConflicts::default()
                });
            }
            "X" => out.last_mut().expect("an X before any R").raised = Some(unhex_str(payload)),
            "N" => {
                out.last_mut().expect("an N before any R").judged =
                    payload.parse().expect("a numeric modified count")
            }
            "C" => {
                let f: Vec<&str> = payload.split('\t').collect();
                assert_eq!(f.len(), 7, "a C line's seven fields: {payload:?}");
                let mut row: [String; 7] = Default::default();
                for (i, v) in f.iter().enumerate() {
                    row[i] = if *v == "-" {
                        "-".to_string()
                    } else {
                        unhex_str(v)
                    };
                }
                out.last_mut()
                    .expect("a C before any R")
                    .conflicts
                    .push(row);
            }
            other => panic!("unknown conflict tag {other:?}"),
        }
    }
    out
}

/// Render one of the port's [`templedb_db::Conflict`]s into the seven
/// fields [`PY_CONFLICTS`] sends.
///
/// `-` for an absent value, which is the protocol's `None`, and the
/// *rendered* string for everything else — which is the whole reason
/// `Conflict`'s two version fields are `String`. Comparing the
/// rendering rather than the value is what makes `None` printing as
/// `None` part of what this oracle checks.
fn render_conflict(c: &templedb_db::Conflict) -> [String; 7] {
    let dash = |v: Option<&str>| v.map_or_else(|| "-".to_string(), str::to_string);
    [
        c.file_path.clone(),
        c.file_id.map_or_else(|| "-".to_string(), |i| i.to_string()),
        c.your_version.clone(),
        c.current_version.clone(),
        dash(c.changed_by.as_deref()),
        dash(c.changed_at.as_deref()),
        dash(c.reason.as_deref()),
    ]
}

/// Everything in the database a conflict verdict is a function of,
/// beyond what [`db_fingerprint`] already covers.
///
/// The fence has to be a function of the whole answer or it cannot tell
/// a parity difference from churn — which is the lesson a previous
/// step's oracle learned by fencing with its own output. A conflict
/// reads four things `db_fingerprint` does not:
///
/// ```text
/// file_contents.version          the version check's right-hand side
/// checkout_snapshots             its left-hand side
/// the commit_files join           author and commit_timestamp
/// applied edit_intents           check 1 entirely
/// ```
///
/// Scoped to the corpus's projects, and a string rather than a digest
/// for `db_fingerprint`'s stated reason: a mismatch wants to be
/// readable. The snapshot half is the big one — 112,118 live rows — so
/// it is restricted to the checkouts the corpus actually names, which
/// is 278 at most and in practice the extant ones.
fn conflict_fingerprint(store: &templedb_db::SqliteStore, corpus: &[(i64, PathBuf)]) -> String {
    use templedb_db::Store as _;
    let mut out = db_fingerprint(store, corpus);
    let mut projects: Vec<i64> = corpus.iter().map(|(p, _)| *p).collect();
    projects.sort_unstable();
    projects.dedup();

    for pid in &projects {
        // `file_contents.version` plus the author and timestamp the
        // `commit_files` join resolves, per active file. One query
        // rather than one per file, and ordered so the string is
        // stable.
        for r in store
            .query(
                "SELECT pf.file_path, fc.version, c.author, c.commit_timestamp, cf.id
                   FROM project_files pf
                   JOIN file_contents fc ON fc.file_id = pf.id AND fc.is_current = 1
                   LEFT JOIN commit_files cf
                     ON cf.file_id = fc.file_id
                    AND cf.new_content_hash = fc.content_hash
                   LEFT JOIN vcs_commits c ON c.id = cf.commit_id
                  WHERE pf.project_id = ?1 AND pf.status = 'active'
                  ORDER BY pf.file_path, cf.id",
                &[templedb_db::Value::from(*pid)],
            )
            .expect("the live subset must be readable")
        {
            out.push_str(&format!(
                "V{pid}\t{}\t{}\t{}\t{}\t{}\n",
                r.get_string(0).unwrap_or_default(),
                r.get_opt_i64(1).ok().flatten().unwrap_or(-1),
                r.get_opt_string(2).ok().flatten().unwrap_or_default(),
                r.get_opt_string(3).ok().flatten().unwrap_or_default(),
                r.get_opt_i64(4).ok().flatten().unwrap_or(-1),
            ));
        }
        // Every applied intent, because check 1's `ORDER BY` picks
        // among them and `--limit`-style truncation is not what decides
        // it: the whole set is what the answer is a function of.
        for r in store
            .query(
                "SELECT id, file_path, new_content_hash, applied_at
                   FROM edit_intents
                  WHERE project_id = ?1 AND status = 'applied'
                  ORDER BY id",
                &[templedb_db::Value::from(*pid)],
            )
            .expect("the live subset must be readable")
        {
            out.push_str(&format!(
                "I{pid}\t{}\t{}\t{}\t{}\n",
                r.get_i64(0).unwrap_or(-1),
                r.get_string(1).unwrap_or_default(),
                r.get_string(2).unwrap_or_default(),
                r.get_opt_string(3).ok().flatten().unwrap_or_default(),
            ));
        }
    }

    for (pid, path) in corpus {
        let Some(cid) = templedb_db::checkout_id(store, *pid, &path.to_string_lossy())
            .expect("the live checkouts table must be readable")
        else {
            out.push_str(&format!("S{pid}\t{}\t-\n", path.display()));
            continue;
        };
        for r in store
            .query(
                "SELECT file_id, content_hash, version
                   FROM checkout_snapshots
                  WHERE checkout_id = ?1
                  ORDER BY file_id",
                &[templedb_db::Value::from(cid)],
            )
            .expect("the live subset must be readable")
        {
            out.push_str(&format!(
                "S{cid}\t{}\t{}\t{}\n",
                r.get_i64(0).unwrap_or(-1),
                r.get_string(1).unwrap_or_default(),
                r.get_opt_i64(2).ok().flatten().unwrap_or(-1),
            ));
        }
    }
    out
}

/// Compare one pair's conflict list. No fence; the fence is the
/// caller's.
fn compare_conflicts(
    store: &templedb_db::SqliteStore,
    pid: i64,
    root: &Path,
    py: &PyConflicts,
) -> Verdict {
    let changes = match templedb_db::scan_changes(store, pid, root) {
        Ok(c) => c,
        Err(e) => {
            return match py.raised {
                Some(_) => Verdict::Agree,
                None => {
                    Verdict::Differ(format!("the port's scan raised and CPython's did not: {e}"))
                }
            }
        }
    };
    let mine = match templedb_db::detect_conflicts(store, pid, root, &changes.modified) {
        Ok(c) => c,
        Err(e) => {
            return match py.raised {
                Some(_) => Verdict::Agree,
                None => Verdict::Differ(format!(
                    "the port's conflict check raised and CPython's did not: {e}"
                )),
            }
        }
    };
    if let Some(kind) = &py.raised {
        return Verdict::Differ(format!(
            "CPython raised {kind} and the port returned {} conflict(s)",
            mine.len()
        ));
    }
    if changes.modified.len() != py.judged {
        return Verdict::Differ(format!(
            "the two sides judged different file counts: {} against {}",
            changes.modified.len(),
            py.judged
        ));
    }
    let as_lines = |rows: &[[String; 7]]| -> Vec<String> {
        let mut v: Vec<String> = rows.iter().map(|r| r.join(" | ")).collect();
        v.sort();
        v
    };
    let ours: Vec<[String; 7]> = mine.iter().map(render_conflict).collect();
    let a = as_lines(&ours);
    let b = as_lines(&py.conflicts);
    if a != b {
        return Verdict::Differ(describe_strings("conflicts", &a, &b));
    }
    // `ConflictKind` has no counterpart to diff against, so it is
    // checked against upstream's own discriminator instead: a conflict
    // the port calls `IntentAhead` must be one whose `changed_by`
    // upstream would read as an intent conflict, and conversely. That
    // makes the field's two values consistent with the only test
    // `commit()` applies to them.
    for c in &mine {
        let reads = c.reads_as_intent_conflict();
        let is_intent = c.kind == templedb_db::ConflictKind::IntentAhead;
        if reads != is_intent {
            return Verdict::Differ(format!(
                "{}: kind is {:?} and upstream's substring test says {reads}",
                c.file_path, c.kind
            ));
        }
    }
    Verdict::Agree
}

/// One pair, fenced on both substrates, retried up to three times.
fn compare_conflicts_fenced(store: &templedb_db::SqliteStore, pid: i64, root: &Path) -> Verdict {
    let one = [(pid, root.to_path_buf())];
    let mut last = Verdict::Churned;
    for _ in 0..3 {
        let tree_before = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        let db_before = conflict_fingerprint(store, &one);
        let text = run_python(PY_CONFLICTS, &scan_changes_request(pid, root));
        let db_after = conflict_fingerprint(store, &one);
        let tree_after = match templedb_db::walk_tree(root) {
            Ok(t) => t.digest(),
            Err(_) => return Verdict::Vanished,
        };
        if tree_before != tree_after || db_before != db_after {
            continue;
        }
        let Some(py) = parse_conflicts(&text).into_iter().next() else {
            return Verdict::Vanished;
        };
        last = compare_conflicts(store, pid, root, &py);
        if last == Verdict::Agree {
            return last;
        }
    }
    last
}

/// The conflict verdict matches CPython's on every registered tree.
///
/// The live-data half of the layer's step 6 read half, and the second
/// oracle in this file whose answer is a function of a tree *and* a
/// database — the first being the scan it is composed over. What it can
/// show that the hermetic tests cannot is that the three queries are
/// being *called* correctly against real rows: the hermetic set states
/// each branch once over nine fixture files, and this asks the same
/// questions of 112,118 snapshot rows, 1,978 applied intents and the
/// `commit_files` join over 8,966 of them.
///
/// Two branches are reachable here and are named rather than inferred
/// from a pass. The version check is live — 306 `(snapshot, current)`
/// pairs on active checkouts disagree about `version` — and so is the
/// intent check, with 361 files whose current content is an applied
/// intent's. What is *not* reachable is a NULL in either version
/// column, which 0 live rows have; `conflict.rs`'s unit tests are where
/// that is pinned, and only one of the two is representable at all.
#[test]
#[ignore = "needs python3, the installed templedb package, the live database and the live trees"]
fn the_conflict_verdict_matches_cpythons_on_every_registered_tree() {
    let store =
        templedb_db::SqliteStore::open_ro(&templedb_db::db_path().expect("a database path"))
            .expect("the live SQLite database must be readable");
    let corpus = without_parents(scan_corpus(&store));
    let listing: String = corpus
        .iter()
        .map(|(pid, root)| scan_changes_request(*pid, root))
        .collect();

    let digest_all = || -> Vec<Option<String>> {
        corpus
            .iter()
            .map(|(_, r)| templedb_db::walk_tree(r).ok().map(|t| t.digest()))
            .collect()
    };
    let tree_before = digest_all();
    let db_before = conflict_fingerprint(&store, &corpus);
    let t0 = Instant::now();
    let text = run_python(PY_CONFLICTS, &listing);
    let oracle_elapsed = t0.elapsed();
    let db_after = conflict_fingerprint(&store, &corpus);
    let tree_after = digest_all();
    let db_moved = db_before != db_after;

    let parsed = parse_conflicts(&text);
    assert_eq!(
        parsed.len(),
        corpus.len(),
        "the oracle answered for {} of {} pairs",
        parsed.len(),
        corpus.len()
    );

    let mut agreed = 0usize;
    let mut churned = Vec::new();
    let mut vanished = Vec::new();
    let mut differ = Vec::new();
    let mut raised = 0usize;
    let mut judged = 0usize;
    let mut n_conflicts = 0usize;
    let mut n_intent = 0usize;
    let mut pairs_with_conflicts = 0usize;
    for (i, (pid, root)) in corpus.iter().enumerate() {
        let py = &parsed[i];
        assert_eq!(
            (&py.root, py.project_id),
            (&root.display().to_string(), *pid),
            "the oracle's pairs came back out of order"
        );
        if py.raised.is_some() {
            raised += 1;
        }
        judged += py.judged;
        n_conflicts += py.conflicts.len();
        if !py.conflicts.is_empty() {
            pairs_with_conflicts += 1;
        }
        n_intent += py
            .conflicts
            .iter()
            .filter(|c| c[4].contains("intent applied"))
            .count();

        let moved = db_moved || tree_before[i].is_none() || tree_before[i] != tree_after[i];
        let verdict = if moved {
            compare_conflicts_fenced(&store, *pid, root)
        } else {
            match compare_conflicts(&store, *pid, root, py) {
                Verdict::Agree => Verdict::Agree,
                other => {
                    // One disagreement under a wide window is retried
                    // under a narrow one before it is believed, which
                    // is step 26's rule and the reason a churned row is
                    // counted in neither column.
                    let retried = compare_conflicts_fenced(&store, *pid, root);
                    if retried == Verdict::Churned {
                        Verdict::Churned
                    } else if retried == Verdict::Agree {
                        Verdict::Agree
                    } else {
                        other
                    }
                }
            }
        };
        match verdict {
            Verdict::Agree => agreed += 1,
            Verdict::Churned => churned.push(root.display().to_string()),
            Verdict::Vanished => vanished.push(root.display().to_string()),
            Verdict::Differ(d) => differ.push(format!("{}\n{d}", root.display())),
        }
    }

    eprintln!(
        "conflict parity: {agreed} agree, {} churned, {} vanished, {} differ \
         over {} pairs — {judged} modified files judged, {n_conflicts} conflicts \
         ({n_intent} intent-based) across {pairs_with_conflicts} pairs, \
         {raised} raised; oracle {:.1}s",
        churned.len(),
        vanished.len(),
        differ.len(),
        corpus.len(),
        oracle_elapsed.as_secs_f64()
    );
    assert!(differ.is_empty(), "{}", differ.join("\n\n"));
    assert!(
        agreed > 0,
        "every pair churned or vanished, so nothing was compared"
    );
}

// ---------------------------------------------------------------------
// The rendering, which no amount of live data can check.
//
// `_detect_conflicts` returns records; the lines a user reads are built
// by `commit()` around it, and `commit()` writes. So the oracle above
// can verify every field and nothing at all about the words — and
// transcribed words are exactly what this file's own rule warns about,
// because an oracle that reassembled them would be comparing two
// transcriptions of the same source.
//
// What makes a byte diff possible anyway is a property of upstream
// rather than a trick: **four of `commit()`'s refusal paths print their
// decision and `return 1` above `with self.vcs_repo.transaction():`**.
// So the whole command can be run, against a generated database and a
// scratch tree, and its stdout compared byte for byte with what the
// port renders — with nothing written anywhere, which the arms below
// assert rather than assume by digesting the database on both sides of
// the run.
//
// A generated database rather than a copy of the live one, for step
// 44's reason: `TEMPLEDB_PATH` aims the reference implementation at any
// SQLite file, the live file is 586 MB, and the four states wanted here
// — a version conflict, an intent conflict, a mass deletion and a
// mojibake gain — are four rows each.
// ---------------------------------------------------------------------

/// The generated database's schema.
///
/// Wider than [`MAT_SCHEMA`] because the subject is a whole command
/// rather than one function: `commit()` resolves a project, scans,
/// reads content, reads snapshots, reads intents and resolves a branch,
/// and `argparse` plus `resolve_message` run before any of it. Columns
/// are the live ones for every table the command touches, including the
/// ones this port does not mirror — `old_content_hash` is here because
/// the live `commit_files` view selects it, and leaving it out would
/// make the view unbuildable rather than make the test smaller.
///
/// `commit_files` is created **from the live definition**, not from the
/// four-column projection the subset carries. That is deliberate: the
/// reference implementation has to run against the view it actually
/// has, or this would be comparing the port against a schema the port
/// wrote.
const CONF_SCHEMA: &str = "
CREATE TABLE projects (
    id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT,
    project_type TEXT, project_category TEXT, repo_url TEXT,
    -- Never written here and read on the way to every arm below:
    -- `get_active_branch` JOINs `p.active_branch_id` to
    -- `vcs_branches.id`, so its absence killed CPython before it
    -- could refuse. Left NULL, which is the fallback branch of that
    -- query and the route 16 of the live file's 26 projects take.
    -- Added 2026-12-05 by step 63 as a repair.
    active_branch_id INTEGER,
    created_at TEXT, updated_at TEXT);
CREATE TABLE file_types (
    id INTEGER PRIMARY KEY, type_name TEXT, category TEXT, description TEXT);
CREATE TABLE project_files (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, file_path TEXT NOT NULL,
    file_name TEXT, file_type_id INTEGER, lines_of_code INTEGER, edit_mode TEXT,
    status TEXT DEFAULT 'active', UNIQUE(project_id, file_path));
CREATE TABLE content_blobs (
    hash_sha256 TEXT PRIMARY KEY, content_text TEXT, content_blob BLOB,
    content_type TEXT NOT NULL, encoding TEXT, file_size_bytes INTEGER NOT NULL,
    storage_location TEXT, external_path TEXT, compression TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE file_contents (
    id INTEGER PRIMARY KEY, file_id INTEGER NOT NULL, content_hash TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL, line_count INTEGER, is_current BOOLEAN DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')), version INTEGER DEFAULT 1,
    UNIQUE(file_id, is_current));
CREATE TABLE vcs_branches (
    id INTEGER PRIMARY KEY, project_id INTEGER, branch_name TEXT,
    is_default INTEGER DEFAULT 0, head_commit_id INTEGER,
    -- `is_protected` is read and never written here: upstream's
    -- `get_active_branch` selects it in both of its arms, so without
    -- it CPython dies with `no such column: vb.is_protected`, exits 1
    -- and prints nothing — and `conf_check` then reports the port's
    -- correct stdout as the divergence. Added 2026-12-05 by step 63
    -- as a repair; see the README's generated-schema gap, whose
    -- *missing*-column half this is.
    is_protected INTEGER DEFAULT 0);
CREATE TABLE vcs_sessions (
    id INTEGER PRIMARY KEY, name TEXT, started_at TEXT, ended_at TEXT);
-- Declared and left empty. Upstream's commit path reads this table on
-- the way to the refusals these arms measure — `commit.py` both
-- `UPDATE`s and `DELETE`s it — and when the table was simply absent
-- CPython died with `no such table` before printing anything, so
-- `conf_check` reported the port's correct stdout as the divergence.
-- Copied column-for-column from [`WS_SCHEMA`] rather than trimmed to
-- the readers, because the point here is that nothing in this arm
-- *writes* it: an empty table of the right shape is the state these
-- refusals are about. Added 2026-12-05 by step 63 as a repair.
CREATE TABLE vcs_working_state (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, branch_id INTEGER NOT NULL,
    file_id INTEGER NOT NULL, content_text TEXT, content_blob BLOB,
    content_hash TEXT, state TEXT NOT NULL DEFAULT 'unmodified',
    last_modified TEXT NOT NULL DEFAULT (datetime('now')),
    staged_by_session_id INTEGER, intent_id INTEGER,
    UNIQUE(project_id, branch_id, file_id));
CREATE TABLE checkouts (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, checkout_path TEXT NOT NULL,
    branch_name TEXT DEFAULT 'main', checkout_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_sync_at TEXT, is_active BOOLEAN DEFAULT 1,
    kind TEXT NOT NULL DEFAULT 'scratch', session_id INTEGER,
    UNIQUE(project_id, checkout_path));
CREATE TABLE checkout_snapshots (
    id INTEGER PRIMARY KEY, checkout_id INTEGER NOT NULL, file_id INTEGER NOT NULL,
    content_hash TEXT NOT NULL, version INTEGER NOT NULL,
    checked_out_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(checkout_id, file_id));
CREATE TABLE vcs_commits (
    id INTEGER PRIMARY KEY, project_id INTEGER, branch_id INTEGER, commit_hash TEXT,
    author TEXT, commit_message TEXT, commit_timestamp TEXT, session_id INTEGER);
CREATE TABLE vcs_file_states (
    id INTEGER PRIMARY KEY, commit_id INTEGER, file_id INTEGER, file_path TEXT,
    change_type TEXT, content_hash TEXT, old_content_hash TEXT,
    file_size INTEGER, line_count INTEGER, UNIQUE(commit_id, file_id));
CREATE TABLE edit_intents (
    id INTEGER PRIMARY KEY, session_id INTEGER, project_id INTEGER NOT NULL,
    file_path TEXT NOT NULL, base_revision TEXT NOT NULL DEFAULT 'current',
    new_content_hash TEXT NOT NULL, patch_summary TEXT, author TEXT, description TEXT,
    status TEXT NOT NULL DEFAULT 'proposed',
    created_at TEXT NOT NULL DEFAULT (datetime('now')), applied_at TEXT,
    cancelled_at TEXT, applied_commit_id INTEGER);
CREATE VIEW commit_files AS
SELECT v.id AS id, v.commit_id AS commit_id, v.file_id AS file_id,
       v.change_type AS change_type, v.old_content_hash AS old_content_hash,
       CASE WHEN v.change_type = 'deleted' THEN NULL
            ELSE v.content_hash END AS new_content_hash,
       CASE WHEN v.change_type = 'deleted' THEN v.file_path
            ELSE NULL END AS old_file_path,
       CASE WHEN v.change_type = 'deleted' THEN NULL
            ELSE v.file_path END AS new_file_path,
       0 AS lines_added, 0 AS lines_removed, c.commit_timestamp AS created_at
  FROM vcs_file_states v JOIN vcs_commits c ON c.id = v.commit_id;
INSERT INTO projects (id, slug, name) VALUES (1, 'oracle', 'oracle');
INSERT INTO file_types (id, type_name, category) VALUES
    (1, 'rust', 'source'), (2, 'markdown', 'docs'), (3, 'python', 'source');
INSERT INTO vcs_branches (id, project_id, branch_name, is_default) VALUES (1, 1, 'main', 1);
";

/// One tracked file in a generated commit case.
struct ConfFile {
    /// The `project_files.file_path`.
    path: &'static str,
    /// The `content_blobs.content_text` behind its current content.
    db_text: &'static str,
    /// What the scratch tree holds, or `None` to leave it absent — a
    /// deletion.
    on_disk: Option<&'static str>,
    /// `file_contents.version`.
    version: i64,
    /// The `checkout_snapshots.version` for this tree, or `None` for no
    /// snapshot row.
    snapshot_version: Option<i64>,
    /// `true` to record the snapshot against the *current* hash, which
    /// is the "this tree saw the intent's content" case. `false`
    /// records it against a hash nothing has, which is "stale".
    snapshot_is_current: bool,
    /// An applied `edit_intents` row naming this file's current hash.
    applied_intent: bool,
}

impl ConfFile {
    /// A tracked file that matches the database and conflicts with
    /// nothing, which every case needs so the mass-deletion fraction
    /// has a denominator.
    const fn quiet(path: &'static str, text: &'static str) -> Self {
        ConfFile {
            path,
            db_text: text,
            on_disk: Some(text),
            version: 1,
            snapshot_version: Some(1),
            snapshot_is_current: true,
            applied_intent: false,
        }
    }
}

/// The scratch root for one arm, named for the arm.
///
/// Named rather than numbered for `scan.rs`'s reason: `cargo test`
/// threads share a pid, so two arms under one root would delete each
/// other's files.
fn conf_scratch(name: &str) -> PathBuf {
    scratch::claim(std::env::temp_dir().join(format!("tdb-conf-{}-{name}", std::process::id())))
}

/// `sha256` of a string, as `content_blobs.hash_sha256` holds it.
///
/// The port's own [`templedb_db::content_hash`], so the generated rows
/// and the scanner agree about identity by construction rather than by
/// a second implementation of the same digest.
fn conf_hash(text: &str) -> String {
    templedb_db::content_hash(text)
}

/// Build the generated database and the scratch tree for one arm.
///
/// Returns the database path and the tree root. The tree is **not** a
/// git repository, which is every edit workspace's shape and the one
/// `scan_directory` falls back to `git ls-files`-less membership for.
fn conf_case(name: &str, files: &[ConfFile]) -> (PathBuf, PathBuf) {
    let root = conf_scratch(name);
    let tree = root.join("tree");
    std::fs::create_dir_all(&tree).expect("the scratch tree");

    let mut sql = CONF_SCHEMA.to_string();
    sql.push_str(&format!(
        "INSERT INTO checkouts (id, project_id, checkout_path, checkout_at, is_active, kind) \
         VALUES (1, 1, '{}', '2026-01-01 00:00:00', 1, 'edit');\n",
        tree.display().to_string().replace('\'', "''")
    ));
    for (i, f) in files.iter().enumerate() {
        let id = i as i64 + 1;
        let hash = conf_hash(f.db_text);
        let kind = if f.path.ends_with(".md") {
            2
        } else if f.path.ends_with(".py") {
            3
        } else {
            1
        };
        sql.push_str(&format!(
            "INSERT OR IGNORE INTO content_blobs \
             (hash_sha256, content_text, content_type, encoding, file_size_bytes, created_at) \
             VALUES ('{hash}', '{}', 'text', 'utf-8', {}, '2026-01-01 00:00:00');\n",
            f.db_text.replace('\'', "''"),
            f.db_text.len()
        ));
        sql.push_str(&format!(
            "INSERT INTO project_files \
             (id, project_id, file_path, file_name, file_type_id, status) \
             VALUES ({id}, 1, '{}', '{}', {kind}, 'active');\n",
            f.path,
            f.path.rsplit('/').next().unwrap()
        ));
        sql.push_str(&format!(
            "INSERT INTO file_contents \
             (file_id, content_hash, file_size_bytes, line_count, is_current, version) \
             VALUES ({id}, '{hash}', {}, 1, 1, {});\n",
            f.db_text.len(),
            f.version
        ));
        if let Some(v) = f.snapshot_version {
            let snap = if f.snapshot_is_current {
                hash.clone()
            } else {
                conf_hash("a hash this corpus gives to nothing")
            };
            sql.push_str(&format!(
                "INSERT INTO checkout_snapshots \
                 (checkout_id, file_id, content_hash, version) \
                 VALUES (1, {id}, '{snap}', {v});\n"
            ));
        }
        if f.applied_intent {
            sql.push_str(&format!(
                "INSERT INTO edit_intents \
                 (id, project_id, file_path, new_content_hash, status, created_at, applied_at) \
                 VALUES ({id}, 1, '{}', '{hash}', 'applied', \
                 '2026-03-01 00:00:00', '2026-03-01 00:00:00');\n",
                f.path
            ));
        }
        // One commit carrying every file's current content, so the
        // `Changed by` line has an author and a timestamp to name.
        sql.push_str(&format!(
            "INSERT INTO vcs_commits \
             (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp) \
             VALUES ({id}, 1, 1, 'HASH{id:04}', 'bob', 'c{id}', '2026-02-02 03:04:05');\n\
             INSERT INTO vcs_file_states \
             (commit_id, file_id, file_path, change_type, content_hash) \
             VALUES ({id}, {id}, '{}', 'modified', '{hash}');\n",
            f.path
        ));
        if let Some(disk) = f.on_disk {
            let path = tree.join(f.path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, disk).unwrap();
        }
    }
    let db = root.join("corpus.sqlite");
    materialise(&db, &sql);
    (db, tree)
}

/// `templedb commit <slug> <dir> -m <msg>` plus any extra flags, under
/// `TEMPLEDB_PATH`.
///
/// Returns `(exit status, stdout, stderr)`. The reference implementation
/// is reached through `_launcher.py` rather than through the installed
/// wrapper script, because the wrapper hardcodes nothing this needs and
/// `reference_runtime` already extracts the two things it does set.
///
/// **stdin is `/dev/null`**, which is the whole reason this is runnable:
/// `_prompt_resolution_strategy` tests `sys.stdin.isatty()` and auto-
/// aborts without one, so the conflict arm resolves without a human and
/// without hanging. Upstream's comment says that branch exists for
/// "scripted / agent invocation", which is exactly what this is.
fn run_commit(db: &Path, tree: &Path, extra: &[&str]) -> (Option<i32>, String, String) {
    let (interpreter, pythonpath) = reference_runtime();
    let launcher = PathBuf::from(&pythonpath).join("_launcher.py");
    let output = Command::new(&interpreter)
        .arg(&launcher)
        .arg("commit")
        .arg("oracle")
        .arg(tree)
        .arg("-m")
        .arg("oracle message")
        .args(extra)
        .env("PYTHONPATH", &pythonpath)
        .env("TEMPLEDB_PATH", db)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", launcher.display()));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Every row of the generated database that a commit would write, as
/// one string.
///
/// The assertion that these arms write nothing, rather than the belief
/// that they do not. Taken before and after the reference
/// implementation runs *and* before and after the port's rendering is
/// computed, so a write by either side is a failure rather than a
/// surprise in the next arm.
///
/// `crsql_*` is excluded: Python's connect loads cr-sqlite, which
/// writes three bookkeeping tables into whatever file `DB_PATH` names.
/// [`run_python_against`]'s own comment measured that and it is not a
/// commit.
fn conf_state(db: &Path) -> String {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    use templedb_db::Store as _;
    let mut out = String::new();
    for table in [
        "project_files",
        "file_contents",
        "content_blobs",
        "vcs_commits",
        "vcs_file_states",
        "checkouts",
        "checkout_snapshots",
        "edit_intents",
        "vcs_branches",
        // Step 64. The table the gate reads and the commit path both
        // `UPDATE`s and `DELETE`s, so a gate arm that let the command
        // through to the write would show up here rather than in the
        // next arm's fixture.
        "vcs_working_state",
    ] {
        let n = store
            .query(&format!("SELECT COUNT(*) FROM {table}"), &[])
            .expect("a countable table")[0]
            .get_i64(0)
            .expect("a count");
        out.push_str(&format!("{table}\t{n}\n"));
    }
    // Counts alone miss an update in place, which is `statediff.rs`'s
    // whole subject, so the two columns a commit would move are listed
    // outright.
    for r in store
        .query(
            "SELECT file_id, content_hash, version FROM file_contents \
              WHERE is_current = 1 ORDER BY file_id",
            &[],
        )
        .expect("the current content rows")
    {
        out.push_str(&format!(
            "fc\t{}\t{}\t{}\n",
            r.get_i64(0).unwrap_or(-1),
            r.get_string(1).unwrap_or_default(),
            r.get_opt_i64(2).ok().flatten().unwrap_or(-1),
        ));
    }
    out
}

/// What the port prints for one case, as one string with a trailing
/// newline per line.
///
/// This is `commit()`'s pre-transaction control flow assembled out of
/// the port's pieces, and assembling it here rather than driving the
/// port's binary is the honest boundary — with a cost step 64 names
/// rather than leaves implicit. The *order* of the blocks is this
/// test's claim about upstream and the blocks themselves are the
/// library's; what no arm here can see is whether
/// `templedb-rs`'s own `commit_tree` calls them in this order. For the
/// four guards below that is cheap to live with, because each of them
/// prints to stdout and the sweep's `commit p d` row runs both binaries
/// over live data. For step 64's gate it is not: live exposure is 0
/// rows, so the sweep cannot reach it, and the guard on the wiring is
/// `-D dead-code` plus the unit tests in `conflict.rs`. Written up in
/// the README's *Known gaps* under the step's own entry.
///
/// Returns `(stdout, stderr)`, split where upstream splits them: `print`
/// to stdout and `logger` to stderr.
fn conf_render(
    db: &Path,
    tree: &Path,
    strategy: Option<&str>,
    allow_revert: bool,
    allow_mass_delete: bool,
    allow_mojibake: bool,
    allow_conflicts: bool,
) -> (String, String) {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    let mut out = String::new();
    let mut err = String::new();
    let push = |s: &mut String, lines: Vec<String>| {
        for l in lines {
            s.push_str(&l);
            s.push('\n');
        }
    };

    // Guard 0, above the scan, which is why it is above `scan_changes`
    // here too rather than beside the other three. Upstream's reason is
    // cost — "the scan is the expensive part and its result cannot
    // change the answer."
    //
    // **What the arms below can see is narrower than that, and the
    // sabotage run is what established it.** The observable boundary is
    // the change report, not the scan: this is the only refusal in the
    // command that leaves stdout empty, so a port that ran the gate
    // *after* the report would print the whole report and then refuse,
    // and `conflict-gate-refuses` fails by 604 bytes. A port that ran
    // it between `scan_changes` and the report prints the same empty
    // stdout and **passes** — measured 2026-12-07, that sabotage was
    // green on both arms. So the position checked here is "above the
    // report"; "above the scan" is upstream's reason and a cost
    // property, and nothing in this tree observes it.
    if !allow_conflicts {
        if let Some(branch_id) =
            templedb_db::active_branch(&store, 1).expect("the branch resolves or does not")
        {
            let conflicted = templedb_db::unresolved_conflicts(&store, 1, branch_id)
                .expect("the gate's one query");
            if !conflicted.is_empty() {
                push(
                    &mut err,
                    templedb_db::conflict_refusal_lines("oracle", &conflicted),
                );
                return (out, err);
            }
        }
    }

    let changes = templedb_db::scan_changes(&store, 1, tree).expect("the port's scan");
    if changes.total() == 0 {
        // `logger.info("No changes to commit")` and exit 0, with
        // nothing on stdout at all.
        err.push_str("No changes to commit\n");
        return (out, err);
    }
    push(&mut out, templedb_db::change_report(&changes));

    if !allow_mass_delete
        && templedb_db::is_mass_deletion(changes.deleted.len(), changes.tracked_count)
    {
        push(
            &mut err,
            templedb_db::mass_delete_lines(changes.deleted.len(), changes.tracked_count, tree),
        );
        return (out, err);
    }

    if !allow_mojibake {
        let suspects =
            templedb_db::mojibake_suspects(&store, &changes.modified).expect("the baseline reads");
        if !suspects.is_empty() {
            push(&mut err, templedb_db::mojibake_lines(&suspects));
            return (out, err);
        }
        push(&mut err, templedb_db::mojibake_warnings(&changes.added));
    }

    let conflicts = templedb_db::detect_conflicts(&store, 1, tree, &changes.modified)
        .expect("the port's conflict check");
    if conflicts.is_empty() {
        return (out, err);
    }
    err.push_str(&format!(
        "CONFLICTS DETECTED: {} file(s)\n",
        conflicts.len()
    ));
    for c in &conflicts {
        push(&mut out, c.lines());
    }
    let strategy = match strategy {
        Some(s) => Some(templedb_db::Strategy::parse(s)),
        None => {
            let p = templedb_db::strategy_prompt(false);
            push(&mut out, p.lines.clone());
            p.strategy
        }
    };
    match templedb_db::decide_conflicts(&conflicts, strategy, allow_revert) {
        templedb_db::Decision::Abort => {
            err.push_str("Commit aborted by user\n");
            push(&mut out, templedb_db::abort_lines("oracle", tree));
        }
        templedb_db::Decision::RefuseRevert { paths } => {
            err.push_str(&format!(
                "--strategy force refuses to revert {} intent-based conflict(s): \
                 forcing would overwrite the newer content that `templedb file set` wrote.\n",
                paths.len()
            ));
            push(
                &mut out,
                templedb_db::refuse_revert_lines(&paths, "oracle", tree),
            );
        }
        templedb_db::Decision::Unimplemented { strategy } => {
            err.push_str(&format!("Strategy '{strategy}' not yet implemented\n"));
        }
        templedb_db::Decision::Proceed { .. } => {}
    }
    (out, err)
}

/// Compare one arm's stdout, and assert nothing was written.
///
/// stdout only. Upstream's stderr goes through `logger`, which prefixes
/// a left-padded level name and is configured by a module this port
/// does not have — so comparing it would be comparing log formatting.
/// What *is* checked about stderr is that each of the port's lines
/// appears in it as a substring, which pins the wording without
/// pinning the formatting; see [`conf_check_stderr`].
fn conf_check(
    name: &str,
    files: &[ConfFile],
    extra: &[&str],
    render: (Option<&str>, bool, bool, bool, bool),
) {
    conf_check_with_conflicts(name, files, &[], extra, render)
}

/// [`conf_check`] plus some `state = 'conflict'` rows on the branch.
///
/// Split out rather than folded into [`conf_case`] so the four
/// pre-step-64 arms keep their argument lists, and because the rows go
/// in through a *second* [`materialise`] pass on the file
/// [`conf_case`] has already written — [`CONF_SCHEMA`]'s
/// `CREATE TABLE`s and its one `vcs_branches` row run exactly once.
///
/// That branch row is why the four arms above are the gate's
/// **accepting** cases and not merely unaffected by it:
/// `active_branch` resolves on every generated database here, so the
/// gate's query runs on all six arms and finds nothing on four of them.
/// A gate that refused whenever it could resolve a branch would turn
/// those four red rather than leaving them alone.
///
/// `conflicted` names paths that must already be in `files`, because a
/// `vcs_working_state` row needs a `project_files.id` to point at and a
/// gate refusing on a path the project does not have would be a test of
/// the fixture rather than of the gate.
///
/// **The first of those rows is staged and the rest are not**, which is
/// not decoration. Upstream's query filters on `state` alone, and the
/// tidy-looking repair — `AND staged_by_session_id IS NULL` — is the
/// one divergence a reviewer is most likely to introduce here, because
/// it is what `get_status`'s `modified` list does one function over.
/// Measured 2026-12-07: with every generated row unstaged that sabotage
/// passed both arms and was caught only by the unit test in
/// `conflict.rs`. Staging one row costs a `vcs_sessions` insert and
/// makes the oracle see it too.
fn conf_check_with_conflicts(
    name: &str,
    files: &[ConfFile],
    conflicted: &[&str],
    extra: &[&str],
    render: (Option<&str>, bool, bool, bool, bool),
) {
    let (db, tree) = conf_case(name, files);
    let (strategy, allow_revert, allow_mass_delete, allow_mojibake, allow_conflicts) = render;
    if !conflicted.is_empty() {
        let mut sql = String::from(
            "INSERT INTO vcs_sessions (id, name, started_at, ended_at) \
             VALUES (9, 'merger', '2026-12-01 08:00:00', NULL);\n",
        );
        for (i, path) in conflicted.iter().enumerate() {
            let file_id = files
                .iter()
                .position(|f| f.path == *path)
                .map(|p| p as i64 + 1)
                .unwrap_or_else(|| panic!("{name}: `{path}` is not one of this arm's files"));
            let staged = if i == 0 { "9" } else { "NULL" };
            sql.push_str(&format!(
                "INSERT INTO vcs_working_state \
                 (id, project_id, branch_id, file_id, content_hash, state, last_modified, \
                  staged_by_session_id) \
                 VALUES ({}, 1, 1, {file_id}, 'h-conflict', 'conflict', \
                 '2026-12-01 00:00:00', {staged});\n",
                i as i64 + 1
            ));
        }
        materialise(&db, &sql);
    }

    let before = conf_state(&db);
    let (code, py_out, py_err) = run_commit(&db, &tree, extra);
    let after = conf_state(&db);
    assert_eq!(
        before, after,
        "{name}: the reference implementation wrote to the database, so this arm \
         is not a refusal path"
    );
    assert_eq!(
        code,
        Some(1),
        "{name}: expected a refusal; stderr was\n{py_err}"
    );

    let (mine_out, mine_err) = conf_render(
        &db,
        &tree,
        strategy,
        allow_revert,
        allow_mass_delete,
        allow_mojibake,
        allow_conflicts,
    );
    assert_eq!(
        conf_state(&db),
        after,
        "{name}: the port wrote to the database"
    );

    assert_eq!(
        mine_out, py_out,
        "{name}: stdout differs\n--- port ---\n{mine_out}--- cpython ---\n{py_out}"
    );
    conf_check_stderr(name, &mine_err, &py_err);
    eprintln!(
        "{name}: {} stdout bytes identical, {} stderr line(s) matched",
        py_out.len(),
        mine_err.lines().count()
    );
    let _ = std::fs::remove_dir_all(tree.parent().unwrap());
}

/// Every line the port would log appears in CPython's stderr.
///
/// A substring test rather than an equality one, and the reason is
/// formatting rather than content: upstream's `logger` writes
/// `ERROR    <message>` with the level left-padded to eight columns and
/// a configuration this port does not carry. So what is compared is the
/// message, which is upstream's words, and not the frame around it.
///
/// Lines are compared after collapsing runs of whitespace, because a
/// multi-line `logger` message arrives wrapped differently from the way
/// the port joins it — the port's `mass_delete_lines[0]` is one string
/// built from a Python f-string that spanned four source lines.
fn conf_check_stderr(name: &str, mine: &str, theirs: &str) {
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let haystack = flat(theirs);
    for line in mine.lines() {
        let needle = flat(line);
        if needle.is_empty() {
            continue;
        }
        assert!(
            haystack.contains(&needle),
            "{name}: the port's stderr line is not in CPython's\n  port:    {needle}\n  \
             cpython: {haystack}"
        );
    }
}

/// The version-conflict arm: a tree one version behind, no strategy, no
/// terminal.
///
/// The arm the no-TTY auto-abort exists for, and the longest stdout of
/// the four: the change report, the conflict block, the prompt's five
/// lines and the three-step hint.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_version_conflict_refusal_is_byte_identical_with_cpythons() {
    conf_check(
        "version",
        &[
            ConfFile {
                path: "src/main.rs",
                db_text: "fn main() {}\n",
                on_disk: Some("fn main() { edited(); }\n"),
                version: 4,
                snapshot_version: Some(2),
                snapshot_is_current: true,
                applied_intent: false,
            },
            ConfFile::quiet("README.md", "# oracle\n"),
        ],
        &[],
        (None, false, false, false, false),
    );
}

/// The intent-conflict arm under `--strategy force`.
///
/// The refusal the 2026-09-13 incident produced, and the one branch in
/// this module whose words stand between a user and four reverted
/// files. `snapshot_is_current: false` is what makes the tree stale
/// enough for check 1 to fire — a tree that saw the intent's content is
/// the arm below.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_intent_revert_refusal_is_byte_identical_with_cpythons() {
    conf_check(
        "intent",
        &[
            ConfFile {
                path: "src/main.rs",
                db_text: "fn main() {}\n",
                on_disk: Some("fn main() { edited(); }\n"),
                version: 1,
                snapshot_version: Some(1),
                snapshot_is_current: false,
                applied_intent: true,
            },
            ConfFile::quiet("README.md", "# oracle\n"),
        ],
        &["--strategy", "force"],
        (Some("force"), false, false, false, false),
    );
}

/// The mass-deletion arm.
///
/// Thirteen tracked files and ten missing from the tree, which clears
/// the floor of 10 and the fraction of a half. Its interest is the
/// **split**: all four refusal lines are `logger` calls, so stdout is
/// the change report and nothing else — which is a claim about where
/// upstream prints that only running it can settle.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_mass_deletion_refusal_is_byte_identical_with_cpythons() {
    const QUIET: [(&str, &str); 3] = [
        ("README.md", "# oracle\n"),
        ("src/a.rs", "fn a() {}\n"),
        ("src/b.rs", "fn b() {}\n"),
    ];
    let mut files: Vec<ConfFile> = QUIET.iter().map(|(p, t)| ConfFile::quiet(p, t)).collect();
    const GONE: [&str; 10] = [
        "g/one.rs",
        "g/two.rs",
        "g/three.rs",
        "g/four.rs",
        "g/five.rs",
        "g/six.rs",
        "g/seven.rs",
        "g/eight.rs",
        "g/nine.rs",
        "g/ten.rs",
    ];
    for p in GONE {
        files.push(ConfFile {
            path: p,
            db_text: "fn gone() {}\n",
            on_disk: None,
            version: 1,
            snapshot_version: Some(1),
            snapshot_is_current: true,
            applied_intent: false,
        });
    }
    conf_check(
        "massdelete",
        &files,
        &[],
        (None, false, false, false, false),
    );
}

/// The mojibake arm.
///
/// `é` as `U+00C3 U+00A9` — UTF-8 read as Latin-1 and written back —
/// in a file
///
/// The pair is named by code point rather than written out, and that is
/// not fastidiousness: writing it out puts two double-encoded
/// characters in this file, and `templedb file set` then refuses to
/// store the file at all. Its mojibake guard is the guard this arm
/// tests, so the first attempt to commit this test was blocked by its
/// own subject. The seed below already uses `\u{c3}\u{a9}` escapes for
/// the same reason — only the prose had the literal.
///
/// whose baseline has none. Same split as the arm above and the same
/// reason to check it: the refusal is `logger` and the report is
/// `print`, so stdout is one block and stderr is five lines.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_mojibake_refusal_is_byte_identical_with_cpythons() {
    conf_check(
        "mojibake",
        &[
            ConfFile {
                path: "notes.md",
                db_text: "plain\n",
                on_disk: Some("caf\u{c3}\u{a9}\n"),
                version: 1,
                snapshot_version: Some(1),
                snapshot_is_current: true,
                applied_intent: false,
            },
            ConfFile::quiet("README.md", "# oracle\n"),
        ],
        &[],
        (None, false, false, false, false),
    );
}

/// The conflict gate, step 64's, and the arm whose subject is **where**
/// a refusal happens rather than what it says.
///
/// Two `state = 'conflict'` rows on the branch and a workspace that
/// would otherwise commit one clean modification. Upstream refuses
/// before `FileScanner` is constructed, so:
///
/// - **stdout is empty.** Not the change report and then a refusal —
///   nothing at all. Every other refusal in this command prints
///   `📊 Changes detected:` first, so this is the one arm where a
///   byte-identical stdout is an empty string, and that is exactly what
///   makes the gate's *position* checkable instead of merely asserted.
///   A port that ran the gate after the scan would agree about all
///   seven lines of the message and differ by the whole report.
/// - **stderr carries the seven lines** and `conf_check_stderr` finds
///   each of them in CPython's, which is where the wording is pinned.
///
/// `b-clash.rs` is in the conflict list and *not* modified on disk,
/// `a-edit.rs` is modified and not in conflict: the gate is branch-wide
/// and has nothing to do with this tree's changes, which is upstream's
/// stated reason for having it at all on a route that never reads
/// `vcs_working_state.state`.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_conflict_gate_refusal_is_byte_identical_with_cpythons() {
    conf_check_with_conflicts(
        "conflict-gate-refuses",
        &[
            ConfFile {
                path: "a-edit.rs",
                db_text: "fn a() {}\n",
                on_disk: Some("fn a() { edited(); }\n"),
                version: 1,
                snapshot_version: Some(1),
                snapshot_is_current: true,
                applied_intent: false,
            },
            ConfFile::quiet("b-clash.rs", "fn b() {}\n"),
            ConfFile::quiet("README.md", "# oracle\n"),
        ],
        &["b-clash.rs", "README.md"],
        &[],
        (None, false, false, false, false),
    );
}

/// `--allow-conflicts` gets past the gate and into the next refusal.
///
/// The arm that stops the one above from passing for the wrong reason.
/// Same database, same rows, one flag added — and the expected output
/// is *not* "no refusal", because this port cannot run a successful
/// commit against a generated database and `conf_check` asserts
/// nothing was written. It is the **version-conflict** refusal:
/// `a-edit.rs` is a version behind with a stale snapshot, so with the
/// gate bypassed the command reaches the scan, prints the change report
/// and refuses further down.
///
/// So the pair measures the bypass as a change of *which* refusal
/// fires, with stdout going from empty to the full report and the
/// conflict block. A `--allow-conflicts` wired to nothing would make
/// this arm identical to the one above and fail on the report.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn allow_conflicts_reaches_the_refusal_below_the_gate() {
    conf_check_with_conflicts(
        "conflict-gate-allowed",
        &[
            ConfFile {
                path: "a-edit.rs",
                db_text: "fn a() {}\n",
                on_disk: Some("fn a() { edited(); }\n"),
                version: 4,
                snapshot_version: Some(1),
                snapshot_is_current: false,
                applied_intent: false,
            },
            ConfFile::quiet("b-clash.rs", "fn b() {}\n"),
            ConfFile::quiet("README.md", "# oracle\n"),
        ],
        &["b-clash.rs", "README.md"],
        &["--allow-conflicts"],
        (None, false, false, false, true),
    );
}

/// A tree that saw the intent's content is editing on top of it, and
/// the command says nothing about conflicts.
///
/// The 2026-09-20 correction as an end-to-end arm, and the one case
/// here that is **not** a refusal: with no conflict the command falls
/// through to its transaction and writes. So this arm asserts the
/// *decision* rather than diffing the command — it runs the reference
/// implementation's `_detect_conflicts` through [`PY_CONFLICTS`] on the
/// generated database instead, which is the same comparison the live
/// oracle makes over rows the live database does not have.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn a_tree_that_saw_the_intent_is_not_in_conflict_on_either_side() {
    let (db, tree) = conf_case(
        "ontop",
        &[
            ConfFile {
                path: "src/main.rs",
                db_text: "fn main() {}\n",
                on_disk: Some("fn main() { edited(); }\n"),
                version: 1,
                snapshot_version: Some(1),
                // The tree saw the intent-applied content, so the edit
                // is a progression.
                snapshot_is_current: true,
                applied_intent: true,
            },
            ConfFile::quiet("README.md", "# oracle\n"),
        ],
    );
    let before = conf_state(&db);
    let text = run_python_against(PY_CONFLICTS, &scan_changes_request(1, &tree), Some(&db));
    let py = parse_conflicts(&text)
        .into_iter()
        .next()
        .expect("one answer");
    assert_eq!(
        conf_state(&db),
        before,
        "the conflict check wrote to the database"
    );
    assert_eq!(py.judged, 1, "one modification was judged");
    assert!(
        py.conflicts.is_empty(),
        "CPython reported {:?}",
        py.conflicts
    );

    let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");
    let changes = templedb_db::scan_changes(&store, 1, &tree).expect("the port's scan");
    assert_eq!(changes.modified.len(), 1);
    let mine = templedb_db::detect_conflicts(&store, 1, &tree, &changes.modified)
        .expect("the port's conflict check");
    assert!(mine.is_empty(), "the port reported {mine:?}");
    eprintln!("edit-on-top-of-an-intent: both sides report 0 conflicts over 1 modification");
    let _ = std::fs::remove_dir_all(tree.parent().unwrap());
}

/// `repr(chr(c))` and the general category, for every code point a
/// mojibake run can decode to.
///
/// One line per code point CPython *escapes*, which is the half the
/// port has to predict and — at 962,406 of 1,112,064 — also the large
/// half, almost all of it unassigned. The category comes along because
/// the disagreement this oracle exists to find is a categorical one and
/// counting it needs the category; see the test.
///
/// Surrogates are skipped. `chr(0xD800)` exists in CPython and has no
/// Rust `char`, and a `String` cannot hold one, so a run can never
/// decode to one — `mojibake_runs` returns `String`s.
const PY_REPR: &str = r#"
import sys, unicodedata
out = sys.stdout
for c in range(0x80, 0x110000):
    if 0xD800 <= c <= 0xDFFF:
        continue
    ch = chr(c)
    if ch.isprintable():
        continue
    out.write("%x\t%s\t%s\n" % (c, unicodedata.category(ch), repr(ch)))
"#;

/// `mojibake_repr` is CPython's `repr`, and where it is not, the
/// difference is a Unicode version and nothing else.
///
/// The third oracle in this file over a character property rather than
/// over a tree, after [`PY_CLASSES`] and [`PY_LOWER`], and it is here
/// for their reason: the property is a *table*, the two
/// implementations read different copies of it, and a disagreement
/// surfaces as two bytes in a refusal message that no amount of diffing
/// real trees would reach.
///
/// # The divergence, which is real and is confined
///
/// The copies are genuinely different. CPython 3.13.15 reports Unicode
/// **15.1.0**; the `regex` crate ships its own, newer tables. CPython's
/// `isprintable` is false for an *unassigned* code point, so every code
/// point assigned since 15.1.0 is non-printable to CPython and
/// printable to the port — `U+A7CB`, `U+31E4` and `U+105C0` among them.
///
/// This test therefore asserts a **shape** rather than equality, and
/// the shape is the whole claim:
///
/// 1. Every code point CPython prints bare, the port prints bare and
///    identically. A disagreement here would be the port escaping
///    something real text contains, which is a bug.
/// 2. Every code point the port escapes, CPython escapes identically.
///    So the escape *widths* — `\xNN`, `\uNNNN`, `\UNNNNNNNN` — and
///    the quote character are exact.
/// 3. The remainder is one-directional and categorical: CPython escapes
///    it, the port does not, and CPython's category for it is `Cn`.
///    Any other remainder fails.
///
/// The count is printed rather than asserted, for the reason this
/// file's other counts are: it describes two tables outside this source
/// tree and moves when either is upgraded. What is asserted is that the
/// set is *only* `Cn`, which is the property that makes the divergence
/// a version skew rather than a defect.
///
/// # Why the port does not freeze CPython's table
///
/// It could: the `Cn` set is enumerable and could be carried here.
/// That was rejected, and the reason is this README's most-repeated
/// finding rather than a preference — a frozen copy of Unicode 15.1.0
/// is a stale count that nothing would recompute, and it goes wrong in
/// the *other* direction the moment the reference interpreter is
/// upgraded. A table that tracks its own crate is wrong about an
/// unassigned code point; a frozen one would be wrong about an assigned
/// one.
///
/// And the reach is nil in practice, which is measured rather than
/// assumed: for the divergence to print, a file would have to contain
/// the UTF-8 encoding of a code point assigned after Unicode 15.1.0,
/// read as Latin-1 and written back — so the text would have to be
/// newer than the interpreter reading it. The decision the guard makes
/// is identical either way: same suspects, same counts, same exit. Only
/// the rendering of one character differs. Named in the README all the
/// same, because an unnamed divergence is the one outcome this project
/// treats as a defect.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_mojibake_repr_is_cpythons_up_to_one_unicode_version() {
    let text = run_python(PY_REPR, "");
    let mut escaped: BTreeMap<u32, (String, String)> = BTreeMap::new();
    for line in text.lines() {
        let mut f = line.split('\t');
        let cp = u32::from_str_radix(f.next().expect("a code point"), 16).expect("hex");
        let cat = f.next().expect("a category").to_string();
        let repr = f.next().expect("a repr").to_string();
        escaped.insert(cp, (cat, repr));
    }
    assert!(
        escaped.len() > 900_000,
        "only {} escaped code points, which is too few to be the real table",
        escaped.len()
    );

    let mut checked = 0usize;
    let mut bare_agree = 0usize;
    let mut escape_agree = 0usize;
    let mut newly_assigned = 0usize;
    let mut differ: Vec<String> = Vec::new();
    for cp in 0x80..0x11_0000u32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        checked += 1;
        let mine = templedb_db::mojibake_repr(&c.to_string());
        let bare = format!("'{c}'");
        match escaped.get(&cp) {
            // CPython prints it bare.
            None => {
                if mine == bare {
                    bare_agree += 1;
                } else {
                    differ.push(format!(
                        "U+{cp:04X}: CPython prints it bare and the port escaped it as {mine}"
                    ));
                }
            }
            // CPython escapes it.
            Some((cat, theirs)) => {
                if &mine == theirs {
                    escape_agree += 1;
                } else if mine == bare && cat == "Cn" {
                    // The version skew: unassigned to CPython,
                    // assigned to the `regex` crate.
                    newly_assigned += 1;
                } else {
                    differ.push(format!(
                        "U+{cp:04X} ({cat}): port {mine} against CPython {theirs}"
                    ));
                }
            }
        }
        if differ.len() > 20 {
            break;
        }
    }
    eprintln!(
        "mojibake repr: {checked} code points, {bare_agree} bare and {escape_agree} escaped \
         identically, {newly_assigned} assigned after CPython's Unicode 15.1.0, {} differ",
        differ.len()
    );
    assert!(differ.is_empty(), "{}", differ.join("\n"));
    // The skew is a fact about two tables and is allowed; a skew of
    // this size would mean the port had stopped reading a table at all.
    assert!(
        newly_assigned < 10_000,
        "{newly_assigned} code points disagree, which is too many to be one Unicode release"
    );
    assert!(
        escape_agree > 900_000,
        "only {escape_agree} escapes agreed, so the escape forms are not being compared"
    );
}

// ---------------------------------------------------------------------
// Step 49: the commit row, and the session's private head.
//
// Two arms, and they verify different kinds of thing.
//
// The first is a function oracle over the commit id. `tree_commit_hash`
// interpolates three fields and one of them is a float, which is the
// part Rust and Python disagree about on their own — so the triples go
// out to CPython and the hex comes back.
//
// The second runs the real `templedb commit` against a generated
// database **and reads the rows back**, which is new here: step 48's
// four arms byte-diffed stdout on paths that refuse before the
// transaction, and this block is inside it. There is nothing to
// byte-diff, because the port writes Postgres and the reference writes
// SQLite — so the comparison is between the rule `treecommit.rs`
// implements and the rows CPython actually leaves behind. The Rust side
// of that rule is exercised against a real engine by the three
// `vcs_session_heads` tests in `tests/write_parity.rs`; what this arm
// is for is the question those cannot ask, which is whether the rule is
// still upstream's.
//
// That is the staleness guard this README keeps finding it needs:
// upstream fixes the bugs the port reproduces for parity, and a
// reproduction with no oracle behind it silently becomes a divergence.
// Here the reproduced behaviour was `base_commit_id`, and the
// assertions below were written to fail if upstream ever stopped
// reading the head after `create_commit`.
//
// **It fired on 2026-12-14**, which makes this the one arm in this file
// with a result rather than only a job: upstream replaced the read with
// `base_commit_id = parent_commit_id` and the first assertion failed
// with `left: (1, 7, 1, 1, None)` against a hardcoded `Some(1)`. Step
// 72 moved the port and these expectations together. They now assert
// the fixed rule, so they fail in the other direction too — if
// upstream reverts, or if this port's seed arm goes back to reading the
// column, the same assertion names the same row.
// ---------------------------------------------------------------------

/// The generated database for the commit-row arms.
///
/// Wider than [`CONF_SCHEMA`] in three ways that are all consequences
/// of being *inside* the transaction rather than above it:
///
/// - **`update_branch_head_on_commit` is here.** `CONF_SCHEMA` has no
///   triggers and did not need any: every one of its arms refuses
///   before the `INSERT` that would fire one. This arm's whole subject
///   is a value read after that trigger has run, so a schema without it
///   would measure a program upstream does not have. The live database
///   has 61 triggers and this is the one that matters to a commit.
/// - **`vcs_session_heads`, `vcs_commit_parents` and
///   `vcs_commit_metadata`** are the three tables the transaction
///   writes that the decision half never touched. The third is at all
///   28 of its live columns since step 50, and the note on it records
///   why the 15 it had before were not merely fewer.
/// - **`projects.active_branch_id`, `project_files.component_name` and
///   `vcs_commits.parent_commit_id`** are columns the writers name.
///
/// No `vcs_branches` row is seeded, deliberately: the bootstrap arm
/// needs a project with none, and the arms that want one commit first
/// to create it. That also makes the first commit of the sequence a
/// root, which is the state 7 of the 26 live projects are one commit
/// away from.
const ROW_SCHEMA: &str = "
CREATE TABLE projects (
    id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT,
    project_type TEXT, project_category TEXT, repo_url TEXT,
    created_at TEXT, updated_at TEXT,
    active_branch_id INTEGER);
CREATE TABLE file_types (
    id INTEGER PRIMARY KEY, type_name TEXT, category TEXT, description TEXT);
CREATE TABLE project_files (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, file_path TEXT NOT NULL,
    file_name TEXT, file_type_id INTEGER, component_name TEXT,
    lines_of_code INTEGER, edit_mode TEXT, status TEXT DEFAULT 'active',
    created_at TEXT DEFAULT (datetime('now')),
    updated_at TEXT DEFAULT (datetime('now')), UNIQUE(project_id, file_path));
CREATE TABLE content_blobs (
    hash_sha256 TEXT PRIMARY KEY, content_text TEXT, content_blob BLOB,
    content_type TEXT NOT NULL, encoding TEXT, file_size_bytes INTEGER NOT NULL,
    storage_location TEXT, external_path TEXT, compression TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE file_contents (
    id INTEGER PRIMARY KEY, file_id INTEGER NOT NULL, content_hash TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL, line_count INTEGER, is_current BOOLEAN DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')), version INTEGER DEFAULT 1,
    UNIQUE(file_id, is_current));
CREATE TABLE vcs_branches (
    id INTEGER PRIMARY KEY, project_id INTEGER, branch_name TEXT,
    is_default INTEGER DEFAULT 0, head_commit_id INTEGER, is_protected INTEGER DEFAULT 0,
    -- Read by a *different* upstream query from the one that wants
    -- `is_protected` above: `get_branches` selects `vb.created_at`,
    -- and the commit path reaches it, so its absence killed CPython
    -- before it could write the rows these arms diff. Added
    -- 2026-12-05 by step 63 as a repair. `NOT NULL` with the live
    -- default, so the inserts below need not name it.
    created_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE vcs_sessions (
    id INTEGER PRIMARY KEY, name TEXT, author TEXT, host TEXT,
    pid INTEGER, started_at TEXT DEFAULT (datetime('now')), ended_at TEXT);
CREATE TABLE checkouts (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, checkout_path TEXT NOT NULL,
    branch_name TEXT DEFAULT 'main', checkout_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_sync_at TEXT, is_active BOOLEAN DEFAULT 1,
    kind TEXT NOT NULL DEFAULT 'scratch', session_id INTEGER,
    UNIQUE(project_id, checkout_path));
CREATE TABLE checkout_snapshots (
    id INTEGER PRIMARY KEY, checkout_id INTEGER NOT NULL, file_id INTEGER NOT NULL,
    content_hash TEXT NOT NULL, version INTEGER NOT NULL,
    checked_out_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(checkout_id, file_id));
CREATE TABLE vcs_commits (
    id INTEGER PRIMARY KEY, project_id INTEGER, branch_id INTEGER, commit_hash TEXT,
    author TEXT, commit_message TEXT, commit_timestamp TEXT, session_id INTEGER,
    parent_commit_id INTEGER, git_commit_hash TEXT);
CREATE TABLE vcs_commit_parents (
    commit_id INTEGER NOT NULL, parent_commit_id INTEGER NOT NULL,
    parent_order INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (commit_id, parent_commit_id));
CREATE TABLE vcs_session_heads (
    id INTEGER PRIMARY KEY,
    session_id INTEGER NOT NULL REFERENCES vcs_sessions(id) ON DELETE CASCADE,
    branch_id INTEGER NOT NULL REFERENCES vcs_branches(id) ON DELETE CASCADE,
    head_commit_id INTEGER NOT NULL REFERENCES vcs_commits(id),
    base_commit_id INTEGER REFERENCES vcs_commits(id),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(session_id, branch_id));
CREATE TABLE vcs_file_states (
    id INTEGER PRIMARY KEY, commit_id INTEGER, file_id INTEGER, file_path TEXT,
    change_type TEXT, content_hash TEXT, old_content_hash TEXT,
    file_size INTEGER, line_count INTEGER, UNIQUE(commit_id, file_id));
-- All 28 columns, copied from the live `sqlite_master` entry rather
-- than written out from the port's own subset.
--
-- It was 15 columns until step 50, and 4 of those 15 were wrong:
-- `ai_model`, `files_changed`, `lines_added` and `lines_removed` do
-- not exist in the live table, and `ai_tool` plus 16 others did -- 15
-- declared columns against the live 28, only 11 of them real. The
-- existing commit-row arms passed anyway, because `templedb commit`
-- writes only `is_breaking`, `impact_level` and `ai_assisted` and all
-- three happened to exist in both. Step 50's arm drives the metadata
-- *flags*, and against the old declaration CPython died with
-- `table vcs_commit_metadata has no column named ai_tool` — measured,
-- not predicted.
--
-- Same class as the trigger this schema carries: a generated oracle
-- database whose schema is not the live schema measures a program
-- upstream does not have, and would then report the port's faithful
-- reproduction as the divergence.
CREATE TABLE vcs_commit_metadata (
    id INTEGER PRIMARY KEY,
    commit_id INTEGER NOT NULL UNIQUE REFERENCES vcs_commits(id) ON DELETE CASCADE,
    intent TEXT, change_type TEXT, scope TEXT,
    is_breaking BOOLEAN DEFAULT 0,
    breaking_change_description TEXT, migration_notes TEXT,
    related_issues TEXT, related_commits TEXT, related_prs TEXT,
    impact_level TEXT, affected_systems TEXT, risk_level TEXT,
    ai_assisted BOOLEAN DEFAULT 0, ai_tool TEXT, confidence_level TEXT,
    review_status TEXT, reviewed_by TEXT, reviewed_at TEXT,
    test_coverage_change REAL,
    refactor_reason TEXT, performance_impact TEXT, security_impact TEXT,
    tags TEXT, categories TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE edit_intents (
    id INTEGER PRIMARY KEY, session_id INTEGER, project_id INTEGER NOT NULL,
    file_path TEXT NOT NULL, base_revision TEXT NOT NULL DEFAULT 'current',
    new_content_hash TEXT NOT NULL, patch_summary TEXT, author TEXT,
    description TEXT, status TEXT NOT NULL DEFAULT 'proposed',
    created_at TEXT NOT NULL DEFAULT (datetime('now')), applied_at TEXT,
    cancelled_at TEXT, applied_commit_id INTEGER);
CREATE TABLE vcs_working_state (
    id INTEGER PRIMARY KEY, project_id INTEGER, branch_id INTEGER, file_id INTEGER,
    state TEXT, content_hash TEXT, last_modified TEXT, intent_id INTEGER,
    staged_by_session_id INTEGER, UNIQUE(project_id, branch_id, file_id));
CREATE VIEW commit_files AS
SELECT v.id AS id, v.commit_id AS commit_id, v.file_id AS file_id,
       v.change_type AS change_type, v.old_content_hash AS old_content_hash,
       CASE WHEN v.change_type = 'deleted' THEN NULL
            ELSE v.content_hash END AS new_content_hash,
       CASE WHEN v.change_type = 'deleted' THEN v.file_path
            ELSE NULL END AS old_file_path,
       CASE WHEN v.change_type = 'deleted' THEN NULL
            ELSE v.file_path END AS new_file_path,
       0 AS lines_added, 0 AS lines_removed, c.commit_timestamp AS created_at
  FROM vcs_file_states v JOIN vcs_commits c ON c.id = v.commit_id;
CREATE TRIGGER update_branch_head_on_commit
AFTER INSERT ON vcs_commits FOR EACH ROW
BEGIN
    UPDATE vcs_branches SET head_commit_id = NEW.id WHERE id = NEW.branch_id;
END;
INSERT INTO projects (id, slug, name) VALUES (1, 'oracle', 'oracle');
INSERT INTO file_types (id, type_name, category) VALUES (1, 'rust', 'source');
INSERT INTO vcs_sessions (id, name, ended_at) VALUES (7, 'alpha', NULL), (8, 'beta', NULL);
";

/// Build the commit-row arm's database and its scratch tree.
///
/// Two tracked files, one of which the tree disagrees with, so each run
/// has exactly one modification to commit — and a denominator for the
/// mass-deletion fraction, which is the guard that would otherwise
/// refuse a two-file project with one file missing.
fn build_row_db(root: &Path) -> (PathBuf, PathBuf) {
    let tree = root.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    let mut sql = String::from(ROW_SCHEMA);
    for (id, path, text) in [(1_i64, "a.rs", "old\n"), (2, "b.rs", "quiet\n")] {
        let hash = conf_hash(text);
        sql.push_str(&format!(
            "INSERT INTO project_files \
             (id, project_id, file_path, file_name, file_type_id, status) \
             VALUES ({id}, 1, '{path}', '{path}', 1, 'active');\n\
             INSERT INTO content_blobs \
             (hash_sha256, content_text, content_type, encoding, file_size_bytes) \
             VALUES ('{hash}', '{text}', 'text', 'utf-8', {});\n\
             INSERT INTO file_contents \
             (file_id, content_hash, file_size_bytes, line_count, is_current, version) \
             VALUES ({id}, '{hash}', {}, 1, 1, 1);\n",
            text.len(),
            text.len()
        ));
        std::fs::write(tree.join(path), text).unwrap();
    }
    let db = root.join("rows.sqlite");
    materialise(&db, &sql);
    (db, tree)
}

/// `templedb commit oracle <tree> -m <message>` with a session pinned,
/// under `TEMPLEDB_PATH`.
///
/// Separate from [`run_commit`] because this one has to carry
/// `TEMPLEDB_SESSION_ID`: the Phase B block is `if session_id is not
/// None`, and `_resolve_session_id` goes through
/// `get_current_session`, whose resolution order puts that variable
/// first. Without it the resolver would reach step 6 and *create* a
/// session row — a write this oracle does not want and could not
/// predict the id of.
fn run_commit_as(db: &Path, tree: &Path, session: &str, message: &str) -> (Option<i32>, String) {
    let (interpreter, pythonpath) = reference_runtime();
    let launcher = PathBuf::from(&pythonpath).join("_launcher.py");
    let output = Command::new(&interpreter)
        .arg(&launcher)
        .arg("commit")
        .arg("oracle")
        .arg(tree)
        .arg("-m")
        .arg(message)
        .env("PYTHONPATH", &pythonpath)
        .env("TEMPLEDB_PATH", db)
        .env("TEMPLEDB_SESSION_ID", session)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", launcher.display()));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// Every `vcs_session_heads` row as
/// `(id, session_id, branch_id, head_commit_id, base_commit_id)`.
fn session_head_rows(db: &Path) -> Vec<(i64, i64, i64, i64, Option<i64>)> {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    use templedb_db::Store as _;
    store
        .query(
            "SELECT id, session_id, branch_id, head_commit_id, base_commit_id \
               FROM vcs_session_heads ORDER BY id",
            &[],
        )
        .expect("the session heads")
        .iter()
        .map(|r| {
            (
                r.get_i64(0).unwrap(),
                r.get_i64(1).unwrap(),
                r.get_i64(2).unwrap(),
                r.get_i64(3).unwrap(),
                r.get_opt_i64(4).unwrap(),
            )
        })
        .collect()
}

/// Every commit as `(id, branch_id, session_id, commit_hash)`.
fn commit_id_rows(db: &Path) -> Vec<(i64, i64, Option<i64>, String)> {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    use templedb_db::Store as _;
    store
        .query(
            "SELECT id, branch_id, session_id, commit_hash FROM vcs_commits ORDER BY id",
            &[],
        )
        .expect("the commits")
        .iter()
        .map(|r| {
            (
                r.get_i64(0).unwrap(),
                r.get_i64(1).unwrap(),
                r.get_opt_i64(2).unwrap(),
                r.get_string(3).unwrap(),
            )
        })
        .collect()
}

/// `templedb commit`'s commit id is CPython's, over generated fields.
///
/// `sha256(f"{project_id}-{message}-{time.time()}")[:16].upper()`, and
/// the only interesting part is the interpolation: `project_id` goes
/// through `str(int)`, which Rust's `{}` matches, and the float does
/// not. `str(1761393045.0)` is `'1761393045.0'` where Rust prints
/// `1761393045`, so a pinned clock — which lands on a whole second
/// every time — is the *common* case rather than an edge one.
///
/// The triples cross three axes: whole seconds against fractional ones,
/// messages with the separator character in them, and messages that are
/// empty, multi-line or non-ASCII. Nothing about the format is
/// transcribed into the Python side — the floats go over as their IEEE
/// bit patterns and the messages as hex, so CPython does its own
/// rendering of both and the comparison is of two independent answers.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_commit_id_is_cpythons_over_generated_fields() {
    let messages: Vec<String> = [
        "",
        "first",
        "a-message-made-of-separators",
        "two\nlines",
        "tab\there",
        "\u{e9}\u{4e2d}\u{1f600}",
        "quote'and\"quote",
        "trailing space ",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .chain((0..4).map(|i| format!("generated message {i} with a longer tail")))
    .collect();
    let seconds: Vec<f64> = vec![
        0.0,
        1.0,
        1_761_393_045.0,
        1_761_393_045.5,
        1_700_000_000.123_456_7,
        1_234_567_890.000_001,
        1_999_999_999.999_999_9,
    ];
    let ids: Vec<i64> = vec![1, 7, 26, 1_000_000];

    let mut cases: Vec<(i64, String, f64)> = Vec::new();
    for pid in &ids {
        for msg in &messages {
            for t in &seconds {
                cases.push((*pid, msg.clone(), *t));
            }
        }
    }

    // Hex for the message bytes and the float's bit pattern, so no
    // escaping question and no decimal rendering crosses the boundary.
    let mut stdin = String::new();
    for (pid, msg, t) in &cases {
        stdin.push_str(&format!(
            "{pid}\t{}\t{:016x}\n",
            msg.as_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            t.to_bits()
        ));
    }

    let script = r#"
import hashlib, struct, sys
for line in sys.stdin.read().splitlines():
    if not line:
        continue
    pid, msg_hex, bits_hex = line.split("\t")
    msg = bytes.fromhex(msg_hex).decode()
    t = struct.unpack(">d", bytes.fromhex(bits_hex))[0]
    s = f"{int(pid)}-{msg}-{t}"
    print(hashlib.sha256(s.encode()).hexdigest()[:16].upper())
"#;
    let out = run_python(script, &stdin);
    let expected: Vec<&str> = out.lines().collect();
    assert_eq!(
        expected.len(),
        cases.len(),
        "the oracle answered {} of {} cases",
        expected.len(),
        cases.len()
    );

    let mut agreed = 0usize;
    for ((pid, msg, t), want) in cases.iter().zip(&expected) {
        let got = templedb_db::tree_commit_hash(*pid, msg, *t);
        assert_eq!(
            &got, want,
            "id for ({pid}, {msg:?}, {t}) — the port says {got}, CPython says {want}"
        );
        agreed += 1;
    }
    assert_eq!(agreed, cases.len());
    // The whole-second rows are the ones `python_float` exists for, and
    // a run that happened not to include any would pass for the wrong
    // reason.
    let whole = cases.iter().filter(|(_, _, t)| t.fract() == 0.0).count();
    assert!(
        whole >= cases.len() / 4,
        "only {whole} of {} cases land on a whole second",
        cases.len()
    );
    eprintln!(
        "commit id: {} cases identical, {whole} of them on a whole second",
        cases.len()
    );
}

/// Every path a segment alphabet can spell, crossed against pathlib's
/// own `name` and `stem`.
///
/// Sixteen segments, which is the alphabet rather than the corpus: the
/// cases are every one-, two- and three-segment join of them plus a
/// leading-slash and a trailing-slash variant of each, deduplicated —
/// 12,304 paths.
///
/// Four groups, and each one is a hypothesis about how an unaided Rust
/// implementation of `Path(p).name` and `Path(p).stem` goes wrong:
///
/// * `""`, `"."` and `".."` are the components pathlib **parses away**,
///   except that it keeps `..`. They are why `name` is not the text
///   after the last slash.
/// * `"a."`, `"a.."`, `"..py"` and `"....py"` are the four shapes
///   CPython **3.14 answers differently from 3.13**, which
///   [`CASE_NAMES`] already crosses for the same reason one layer up.
/// * `"dir.v2"` is the one that only matters once the two calls are
///   composed: the last dot in `"dir.v2/a.rs"` is in the *directory*,
///   so a `stem` taken of the whole path answers `"dir"`.
/// * the rest are ordinary — a suffix, two suffixes, a dotfile — plus
///   three carrying a space, a tab and a non-ASCII character, because
///   both columns are stored as text and the protocol below is the only
///   thing that has to escape them.
const PATH_SEGMENTS: &[&str] = &[
    "",
    ".",
    "..",
    "a",
    "a.rs",
    ".gitignore",
    "a.tar.gz",
    "a.",
    "a..",
    "..py",
    "....py",
    "dir.v2",
    "...",
    "sp ace.rs",
    "héllo.py",
    "a\tb.md",
];

/// Every path [`PATH_SEGMENTS`] can spell, in a stable order.
fn generated_paths() -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut push = |p: String, seen: &mut std::collections::HashSet<String>| {
        if seen.insert(p.clone()) {
            out.push(p);
        }
    };
    for a in PATH_SEGMENTS {
        for joined in depths(a) {
            for variant in [joined.clone(), format!("/{joined}"), format!("{joined}/")] {
                push(variant, &mut seen);
            }
        }
    }
    out
}

/// The one-, two- and three-segment joins beginning with `first`.
fn depths(first: &str) -> Vec<String> {
    let mut out = vec![first.to_string()];
    for b in PATH_SEGMENTS {
        out.push(format!("{first}/{b}"));
        for c in PATH_SEGMENTS {
            out.push(format!("{first}/{b}/{c}"));
        }
    }
    out
}

/// `templedb commit`'s two computed columns are CPython's, over every
/// generated path.
///
/// `_commit_added_file` writes `file_name = Path(change.file_path).name`
/// and `component_name = Path(change.file_path).stem`, and
/// [`templedb_db::commit_file_names`] is both at once. This is the
/// generated sweep its doc comment promises, on
/// [`the_commit_id_is_cpythons_over_generated_fields`]'s precedent: a
/// fact about CPython that a Rust implementation gets wrong unaided
/// deserves an oracle rather than hand-picked examples.
///
/// The hand-picked examples exist too, in `tree.rs`'s unit tests, and
/// they are not what this replaces — they run in `cargo test` with no
/// interpreter and they pin the *composition order*. What they cannot
/// do is be wrong in a way nobody thought of, which is this file's job.
///
/// **Nothing about either rule crosses the boundary.** The paths go over
/// as hex and both answers come back as hex, so CPython parses its own
/// path and renders its own two strings, and the comparison is of two
/// independent answers rather than of a transcription. Hex is also what
/// makes the tab and the space in the alphabet free: there is no
/// escaping question left to get wrong.
///
/// # What the figures it prints are for
///
/// Two, on the sweep's rule that a check which passes vacuously and a
/// check which passes are indistinguishable from the exit code:
///
/// * **how many paths pathlib disagrees with `rsplit('/')` about.**
///   4,883 of 12,304 when this landed. A corpus where that number were
///   zero would pass against a one-line `name` and prove nothing.
/// * **how many cases hold a dot-edged name** — every dot leading or
///   every dot trailing, which is the family CPython 3.14 rewrote.
///   5,262 of 12,304, and it is a *superset* of the cases the two
///   interpreters actually answer differently rather than a count of
///   them: `"..."` is dot-edged and both versions agree about it. The
///   exact figure is a measurement rather than something this test can
///   assert, because it would need the other interpreter: run against
///   the dev shell's 3.14.7 instead of the launcher's 3.13.15 on
///   2026-11-28, the same corpus disagreed with this port about
///   **3,508 of the 12,304**, and all 3,508 were `stem` — `name` is
///   identical under both. That is what makes the interpreter choice in
///   [`reference_runtime`] observable rather than merely principled.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_commit_writers_two_names_are_cpythons_over_generated_paths() {
    let cases = generated_paths();
    assert_eq!(
        cases.len(),
        12_304,
        "the generated corpus changed size; the figures in this test's doc comment \
         were measured over 12,304 paths"
    );

    let mut stdin = String::new();
    for path in &cases {
        stdin.push_str(&hex(path.as_bytes()));
        stdin.push('\n');
    }

    // `Path`, not `PurePosixPath`: upstream writes `Path`, and on the
    // platform either implementation runs on the two are the same class.
    let script = r#"
import sys
from pathlib import Path
for line in sys.stdin.read().splitlines():
    p = Path(bytes.fromhex(line).decode())
    print(p.name.encode().hex() + "\t" + p.stem.encode().hex())
"#;
    let out = run_python(script, &stdin);
    let answers: Vec<(String, String)> = out
        .lines()
        .map(|line| {
            let (name, stem) = line.split_once('\t').expect("a name/stem pair");
            (unhex_str(name), unhex_str(stem))
        })
        .collect();
    assert_eq!(
        answers.len(),
        cases.len(),
        "the oracle answered {} of {} cases",
        answers.len(),
        cases.len()
    );

    let mut naive_differs = 0usize;
    let mut dot_edged = 0usize;
    for (path, (want_name, want_stem)) in cases.iter().zip(&answers) {
        let (got_name, got_stem) = templedb_db::commit_file_names(path);
        assert_eq!(
            got_name, want_name,
            "file_name of {path:?} — the port says {got_name:?}, CPython says {want_name:?}"
        );
        assert_eq!(
            got_stem, want_stem,
            "component_name of {path:?} — the port says {got_stem:?}, \
             CPython says {want_stem:?}"
        );
        if path.rsplit('/').next().unwrap_or("") != want_name {
            naive_differs += 1;
        }
        // The family 3.14 rewrote, recognised by what its members have
        // in common: a name whose dots are all trailing, or all
        // leading. A superset of the cases the two versions disagree
        // about — `"..."` is here and they agree about it — which is
        // why the floor below is a floor and not an equality.
        let dotted = want_name.ends_with('.')
            || (want_name.starts_with("..") && want_name != ".." && !want_name.ends_with('.'));
        if dotted {
            dot_edged += 1;
        }
    }
    assert!(
        naive_differs > 1_000,
        "only {naive_differs} of {} paths have a pathlib `name` that differs from the \
         text after the last slash — the corpus no longer exercises the parse",
        cases.len()
    );
    assert!(
        dot_edged > 1_000,
        "only {dot_edged} of {} paths hold a dot-edged name — the corpus no longer \
         reaches the family CPython 3.14 rewrote",
        cases.len()
    );
    eprintln!(
        "commit file names: {} paths identical, {naive_differs} of them parsed rather \
         than split, {dot_edged} holding a dot-edged name",
        cases.len()
    );
}

/// The `vcs_session_heads` rows CPython writes are the rows
/// `treecommit.rs` writes — and since 2026-12-14 they are also the
/// rows the column documents.
///
/// Three commits, which is the smallest sequence that reaches all three
/// shapes the seed and advance arms can produce:
///
/// 1. session 7 commits onto an **empty** branch. The branch does not
///    exist yet, so this also exercises `get_or_create_branch`.
/// 2. session 8 commits onto a branch whose head is 7's commit — so
///    8's fork point is a real commit and the correct base is nameable.
/// 3. session 8 commits again, which takes the UPDATE arm.
///
/// Four assertions, and the second is the one that moved:
///
/// - `head_commit_id` is the session's newest commit on the branch.
/// - `base_commit_id` is the **fork point**: NULL for row 1, because
///   the branch was empty when session 7 opened on it, and commit 1 for
///   row 2, because that is what session 8 forked from. Both are
///   `parent_commit_id`, which `commit()` now assigns the base from
///   instead of re-reading `vcs_branches.head_commit_id` after
///   `create_commit` had let the trigger move it. Until this arm
///   failed on 2026-12-14 the expectations here were `Some(1)` and
///   `Some(2)` — the session's own first commit in both cases — and
///   this test's job was to pin that defect so an upstream fix could
///   not pass unnoticed.
/// - row 1's base **is** NULL, which is what the live column comment
///   has always documented and what 0 of the 115 live rows hold: every
///   one of them was written by the old seed.
/// - the **parent edge** names the same commit as the base, which is
///   the assertion that makes "it reads the right quantity now" a
///   measurement rather than a restatement — before the fix the edge
///   named 1 where the base named 2, out of the same function.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_session_head_cpython_writes_is_the_one_this_port_writes() {
    let root = conf_scratch("row-heads");
    let (db, tree) = build_row_db(&root);

    // Each run needs one modification, so the file changes each time.
    let land = |session: &str, text: &str, message: &str| {
        std::fs::write(tree.join("a.rs"), text).unwrap();
        let (code, out) = run_commit_as(&db, &tree, session, message);
        assert_eq!(code, Some(0), "commit as session {session} failed:\n{out}");
    };
    land("7", "one\n", "from alpha");
    land("8", "two\n", "from beta");
    land("8", "three\n", "from beta again");

    let commits = commit_id_rows(&db);
    assert_eq!(commits.len(), 3, "{commits:#?}");
    let (c1, c2, c3) = (commits[0].0, commits[1].0, commits[2].0);
    assert_eq!(
        commits.iter().map(|c| c.2).collect::<Vec<_>>(),
        vec![Some(7), Some(8), Some(8)],
        "each commit carries the session that made it"
    );
    let branch = commits[0].1;
    assert!(
        commits.iter().all(|c| c.1 == branch),
        "all three land on the bootstrapped branch"
    );

    // The branch was created by the first commit and marked default.
    let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");
    use templedb_db::Store as _;
    let branches = store
        .query(
            "SELECT id, branch_name, is_default, head_commit_id FROM vcs_branches ORDER BY id",
            &[],
        )
        .expect("the branches");
    assert_eq!(branches.len(), 1, "one branch, bootstrapped");
    assert_eq!(branches[0].get_string(1).unwrap(), "main");
    assert_eq!(branches[0].get_opt_i64(2).unwrap(), Some(1));
    assert_eq!(
        branches[0].get_opt_i64(3).unwrap(),
        Some(c3),
        "the trigger left the head at the newest commit"
    );

    // The parent edges, which are the half that reads the head at the
    // right moment.
    let edges: Vec<(i64, i64, i64)> = store
        .query(
            "SELECT commit_id, parent_commit_id, parent_order \
               FROM vcs_commit_parents ORDER BY commit_id",
            &[],
        )
        .expect("the parent edges")
        .iter()
        .map(|r| {
            (
                r.get_i64(0).unwrap(),
                r.get_i64(1).unwrap(),
                r.get_i64(2).unwrap(),
            )
        })
        .collect();
    assert_eq!(
        edges,
        vec![(c2, c1, 0), (c3, c2, 0)],
        "the first commit is a root; each later one parents from the head it found"
    );

    let heads = session_head_rows(&db);
    assert_eq!(heads.len(), 2, "one row per (session, branch): {heads:#?}");
    assert_eq!(
        heads[0],
        (1, 7, branch, c1, None),
        "session 7 forked from an EMPTY branch, so the base is the NULL the column \
         documents. This read `Some(c1)` — CPython's own first commit — until \
         upstream assigned the base from `parent_commit_id` on 2026-12-14."
    );
    assert_eq!(
        heads[1],
        (2, 8, branch, c3, Some(c1)),
        "session 8 forked from commit {c1} and CPython records {c1}, which is what \
         the parent edge above says too. It recorded {c2} — session 8's own first \
         commit — until the same fix."
    );
    assert_eq!(
        heads.iter().filter(|h| h.4.is_none()).count(),
        1,
        "exactly one base is NULL — the empty-branch row, and only that one. 0 of the \
         116 live rows held the value on 2026-12-14, and the fix is not what decides \
         that: a NULL base needs the branch to have been empty at fork, and the single \
         row written since the fix forked from a branch that was not"
    );

    // The base is the fork point iff it is the parent edge of the
    // session's own first commit on the branch. Asserted against the
    // edges read above rather than against a constant, because that is
    // the form in which "the two reads cannot drift" is a claim: row 1
    // has no edge and a NULL base, row 2's edge names c1 and so does
    // its base.
    assert_eq!(
        heads[1].4,
        edges.iter().find(|e| e.0 == c2).map(|e| e.1),
        "the base and the parent edge of session 8's first commit are the same \
         commit, which is the one quantity `commit()` now reads once"
    );

    // `publish_session_head` compare-and-swaps the shared head against
    // the base, and upstream widened it in the same revision: the head
    // may be the fork point OR the session's own tip, because
    // `update_branch_head_on_commit` installs the tip at commit time.
    // Row 2 is the case that needed the second alternative — asserted
    // rather than described, because with only the first one a fixed
    // base would have made publish refuse where the old bug let it pass
    // by coincidence.
    let shared = branches[0].get_opt_i64(3).unwrap();
    assert_ne!(
        shared, heads[1].4,
        "the shared head is session 8's own tip and the base is its fork point, so \
         the CAS passes only on its second alternative"
    );
    assert_eq!(shared, Some(heads[1].3), "and that alternative is the tip");
    eprintln!(
        "session heads: 3 commits, 2 rows, 1 NULL base; row 2 base={:?} fork point={c1}",
        heads[1].4
    );
}

// ---------------------------------------------------------------------
// Step 50's metadata block. Two arms, and they split the same way the
// block does: the renderer is a pure function and gets a generated
// sweep, the writer is inside the transaction and gets a cross-read.
//
// The second arm is the first here to drive `templedb project commit`
// rather than `templedb commit`, and it has to: the top-level alias
// declares none of the ten metadata flags, so from there the whole flag
// arm of `_collect_commit_metadata` is unreachable and there would be
// nothing to diff. See `treecommit.rs`'s *The metadata block*.
// ---------------------------------------------------------------------

/// `templedb project commit` with an arbitrary set of metadata flags,
/// under `TEMPLEDB_PATH` and a pinned session.
///
/// `project commit` and not `commit`, which is the whole reason this
/// helper exists beside [`run_commit_as`]: the two parsers declare
/// different flags for the same function and only this one declares the
/// metadata ten.
fn run_project_commit_with(
    db: &Path,
    tree: &Path,
    session: &str,
    message: &str,
    flags: &[&str],
) -> (Option<i32>, String) {
    let (interpreter, pythonpath) = reference_runtime();
    let launcher = PathBuf::from(&pythonpath).join("_launcher.py");
    let output = Command::new(&interpreter)
        .arg(&launcher)
        .arg("project")
        .arg("commit")
        .arg("oracle")
        .arg(tree)
        .arg("-m")
        .arg(message)
        .args(flags)
        .env("PYTHONPATH", &pythonpath)
        .env("TEMPLEDB_PATH", db)
        .env("TEMPLEDB_SESSION_ID", session)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", launcher.display()));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// One `vcs_commit_metadata` row, as the nine fields the port can write
/// plus the two it cannot.
///
/// The last two are returned so a test can assert they are **NULL** —
/// `breaking_change_description` is interactive-only and `risk_level` is
/// reachable from neither arm, so a non-NULL value in either would mean
/// the port's column list is too narrow rather than merely different.
type MetaRow = (
    Option<String>, // intent
    Option<String>, // change_type
    Option<String>, // scope
    Option<i64>,    // is_breaking
    Option<String>, // impact_level
    Option<i64>,    // ai_assisted
    Option<String>, // ai_tool
    Option<String>, // confidence_level
    Option<String>, // tags
    Option<String>, // breaking_change_description -- must be NULL
    Option<String>, // risk_level                  -- must be NULL
);

/// Read the metadata row for one commit out of the generated database.
fn metadata_row(db: &Path, commit_id: i64) -> Option<MetaRow> {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    use templedb_db::Store as _;
    let rows = store
        .query(
            "SELECT intent, change_type, scope, is_breaking, impact_level, \
                    ai_assisted, ai_tool, confidence_level, tags, \
                    breaking_change_description, risk_level \
               FROM vcs_commit_metadata WHERE commit_id = ?",
            &[templedb_db::Value::Int(commit_id)],
        )
        .expect("the metadata row");
    rows.first().map(|r| {
        (
            r.get_opt_string(0).unwrap(),
            r.get_opt_string(1).unwrap(),
            r.get_opt_string(2).unwrap(),
            r.get_opt_i64(3).unwrap(),
            r.get_opt_string(4).unwrap(),
            r.get_opt_i64(5).unwrap(),
            r.get_opt_string(6).unwrap(),
            r.get_opt_string(7).unwrap(),
            r.get_opt_string(8).unwrap(),
            r.get_opt_string(9).unwrap(),
            r.get_opt_string(10).unwrap(),
        )
    })
}

/// `tags` is `json.dumps`'s rendering of a stripped, filtered split, and
/// this is CPython's answer over generated inputs.
///
/// Three things an unaided Rust version gets wrong and all three are
/// swept here: the `", "` separator, `ensure_ascii`'s `BACKSLASHuXXXX`
/// escapes (including the surrogate pair above the BMP), and
/// `str.strip()` being `Py_UNICODE_ISSPACE` rather than
/// `char::is_whitespace`. The third is this step's `python_float` — the
/// four information separators `U+001C`-`U+001F` are space to CPython
/// and are not to Unicode, so they strip over there and would not here.
///
/// The cases cross five axes: where the separators sit, which
/// whitespace does the stripping, whether a part survives it, how deep
/// the escaping goes, and the two `[]`-versus-absent answers that look
/// the same and are not. Nothing about the rendering is transcribed —
/// the inputs go over as hex and CPython calls `json.dumps` itself, so
/// the comparison is of two independent answers.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_tags_render_as_cpythons_json_dumps() {
    let mut cases: Vec<String> = vec![
        // Ordinary, and the separator-spacing question.
        "a,b,c",
        "a, b ,c",
        "one",
        "a,,b",
        "x,",
        ",x",
        ",",
        ",,",
        " , , ",
        // The empty string, which the truthiness guard makes absent
        // rather than `[]`.
        "",
        // ASCII whitespace that strips.
        " a ",
        "a\tb",
        "a\nb",
        "\ta\t",
        "\ra\r",
        // The four information separators: the case.
        "\u{1c}a\u{1c}",
        "\u{1d}a",
        "b\u{1e}",
        "\u{1f}\u{1f}",
        "\u{1c}",
        "a\u{1c}b",
        // Unicode whitespace that strips on both sides.
        "\u{a0}a\u{a0}",
        "\u{3000}a",
        "\u{2028}a\u{2029}",
        "\u{85}a\u{b}\u{c}",
        // Escaping: the short forms, the numeric fallback, non-ASCII,
        // and an astral code point.
        "quote\"here",
        "back\\slash",
        "\u{1}",
        "\u{1f}x\u{7f}",
        "\u{e9}",
        "\u{4e2d}\u{6587}",
        "\u{1f600}",
        "\u{10ffff}",
        "\u{e9},\u{4e2d}\u{6587},\u{1f600}",
        // A tag that is only whitespace, beside one that is not.
        "a, ,b",
        "\u{3000},b",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    // A generated tail, so the arm is not only hand-picked shapes.
    for i in 0..12u32 {
        // The separator goes in as a binding, because `\u{1c}` and a
        // format string's `{{` cannot share a literal.
        let fs = '\u{1c}';
        cases.push(format!("tag{i}, spaced {i} ,{fs}sep{i}{fs}"));
    }

    // Hex in, so no escaping question crosses the boundary — and every
    // line carries a leading `x` so that no line is ever empty. The
    // empty *input* is one of the cases here, and without the sentinel
    // it would be indistinguishable from the trailing newline: the
    // first run of this arm answered 49 cases out of 48 for exactly
    // that reason.
    let mut stdin = String::new();
    for s in &cases {
        stdin.push('x');
        stdin.push_str(
            &s.as_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
        );
        stdin.push('\n');
    }

    let script = r#"
import json, sys
for line in sys.stdin.read().splitlines():
    s = bytes.fromhex(line[1:]).decode()
    if not s:
        # `if args.tags` is falsy, so the key is never set and the
        # column is not named — which is not the same answer as `[]`.
        print("ABSENT")
        continue
    out = json.dumps([t.strip() for t in s.split(",") if t.strip()])
    print(out.encode().hex())
"#;
    let out = run_python(script, &stdin);
    let answers: Vec<&str> = out.lines().collect();
    assert_eq!(
        answers.len(),
        cases.len(),
        "the oracle answered {} of {} cases",
        answers.len(),
        cases.len()
    );

    let mut absent = 0usize;
    let mut escaped = 0usize;
    let mut stripped_separators = 0usize;
    for (s, want) in cases.iter().zip(&answers) {
        let got = templedb_db::collect_commit_metadata(
            &templedb_db::MetadataOptions {
                tags: Some(s),
                ..templedb_db::MetadataOptions::default()
            },
            1,
        )
        .tags;
        if *want == "ABSENT" {
            assert_eq!(
                got, None,
                "tags {s:?}: CPython never sets the key, so the column must not be named"
            );
            absent += 1;
            continue;
        }
        let expected = String::from_utf8(
            (0..want.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&want[i..i + 2], 16).unwrap())
                .collect::<Vec<u8>>(),
        )
        .expect("CPython's json.dumps output is ASCII");
        assert_eq!(
            got.as_deref(),
            Some(expected.as_str()),
            "tags {s:?} -- the port says {got:?}, CPython says {expected:?}"
        );
        if expected.contains("\\u") {
            escaped += 1;
        }
        if s.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
            stripped_separators += 1;
        }
    }

    // A run that happened to include none of the interesting shapes
    // would pass for the wrong reason, so each is counted and floored.
    assert!(absent >= 1, "no absent-key case ran");
    assert!(escaped >= 6, "only {escaped} cases needed an escape");
    assert!(
        stripped_separators >= 5,
        "only {stripped_separators} cases carried an information separator"
    );
    eprintln!(
        "tags: {} cases identical ({absent} absent, {escaped} escaped, \
         {stripped_separators} with U+001C-001F)",
        cases.len()
    );
}

/// The metadata row CPython writes is the row `treecommit.rs` decides
/// on, over every flag the one parser that has them declares.
///
/// Four commits through `templedb project commit`, which is the only
/// registration that can reach these flags at all:
///
/// 1. no metadata flags -- the auto-detect alone, which is the shape
///    654 of the 655 live rows have.
/// 2. every flag at once, including `--impact critical`, which is the
///    one `impact_level` the auto-detect never produces and which 0
///    live rows carry.
/// 3. `--ai-tool` WITHOUT `--ai-assisted`, which upstream silently
///    drops because the read is nested inside the flag's block.
/// 4. `--tags ","` -- a truthy string whose every part strips to
///    nothing, so the column is `[]` rather than absent.
///
/// What is asserted is not just the nine values but **two NULLs**:
/// `breaking_change_description` is interactive-only and `risk_level` is
/// reachable from neither arm of `_collect_commit_metadata`, so either
/// one coming back non-NULL would mean the port's column list is too
/// narrow rather than merely narrower than the table. That is the
/// assertion a column census cannot make and this one can, and it is
/// what the step-50 mirror widening rests on.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_metadata_cpython_writes_is_the_one_this_port_decides_on() {
    let root = conf_scratch("row-metadata");
    let (db, tree) = build_row_db(&root);

    let land = |text: &str, message: &str, flags: &[&str]| {
        std::fs::write(tree.join("a.rs"), text).unwrap();
        let (code, out) = run_project_commit_with(&db, &tree, "7", message, flags);
        assert_eq!(code, Some(0), "project commit {flags:?} failed:\n{out}");
    };

    // Each run commits exactly one modification, so `total` is 1 and
    // the auto-detect bands to `low` throughout. The banding itself is
    // pinned by the unit tests, which can vary the count for free;
    // what this arm is for is the flags.
    land("one\n", "no flags", &[]);
    land(
        "two\n",
        "every flag",
        &[
            "--intent",
            "why this happened",
            "--type",
            "feature",
            "--scope",
            "api",
            "--breaking",
            "--impact",
            "critical",
            "--ai-assisted",
            "--ai-tool",
            "Claude",
            "--confidence",
            "high",
            "--tags",
            "a, b ,c",
        ],
    );
    land("three\n", "tool without assisted", &["--ai-tool", "Claude"]);
    land("four\n", "empty tag list", &["--tags", ","]);

    let commits = commit_id_rows(&db);
    assert_eq!(commits.len(), 4, "{commits:#?}");

    // What the port says each of the four should be, from the same
    // flags, through the exported pure function.
    let predict = |opts: templedb_db::MetadataOptions<'_>| {
        let m = templedb_db::collect_commit_metadata(&opts, 1);
        (
            m.intent,
            m.change_type,
            m.scope,
            Some(i64::from(m.is_breaking)),
            Some(m.impact_level),
            Some(i64::from(m.ai_assisted)),
            m.ai_tool,
            m.confidence_level,
            m.tags,
            // The two the port cannot write, asserted NULL.
            None,
            None,
        )
    };
    let expected: Vec<MetaRow> = vec![
        predict(templedb_db::MetadataOptions::default()),
        predict(templedb_db::MetadataOptions {
            intent: Some("why this happened"),
            change_type: Some("feature"),
            scope: Some("api"),
            breaking: true,
            impact: Some("critical"),
            ai_assisted: true,
            ai_tool: Some("Claude"),
            confidence: Some("high"),
            tags: Some("a, b ,c"),
        }),
        predict(templedb_db::MetadataOptions {
            ai_tool: Some("Claude"),
            ..templedb_db::MetadataOptions::default()
        }),
        predict(templedb_db::MetadataOptions {
            tags: Some(","),
            ..templedb_db::MetadataOptions::default()
        }),
    ];

    for (i, (commit, want)) in commits.iter().zip(&expected).enumerate() {
        let got = metadata_row(&db, commit.0)
            .unwrap_or_else(|| panic!("commit {} has no metadata row", commit.0));
        assert_eq!(
            &got,
            want,
            "commit {} (case {}) -- the port decides {want:#?}, CPython wrote {got:#?}",
            commit.0,
            i + 1
        );
    }

    // The four claims the cases exist for, restated against the rows
    // CPython actually wrote so that a reordering cannot hide one.
    let row = |i: usize| metadata_row(&db, commits[i].0).unwrap();
    assert_eq!(
        (row(0).0, row(0).1, row(0).2, row(0).6, row(0).7, row(0).8),
        (None, None, None, None, None, None),
        "no flags: only the three automatic columns"
    );
    assert_eq!(
        (row(0).3, row(0).4, row(0).5),
        (Some(0), Some("low".to_string()), Some(0)),
        "is_breaking and ai_assisted are named by the INSERT even unset,          because their Python defaults are False and not None"
    );
    assert_eq!(
        row(1).4,
        Some("critical".to_string()),
        "--impact reaches a value the auto-detect never produces"
    );
    assert_eq!(
        (row(2).5, row(2).6),
        (Some(0), None),
        "--ai-tool without --ai-assisted is dropped, silently"
    );
    assert_eq!(
        row(3).8,
        Some("[]".to_string()),
        "a truthy tag string that strips to nothing is [], not absent"
    );
    assert_eq!(
        row(0).8,
        None,
        "and an absent --tags is absent, which is the answer [] is not"
    );

    // Every commit got a row: the `if metadata:` guard upstream has
    // never been false, because the auto-detect always sets
    // `impact_level`.
    assert!(
        commits.iter().all(|c| metadata_row(&db, c.0).is_some()),
        "a commit with no metadata row would mean the guard can be false"
    );
    eprintln!(
        "metadata: {} commits, {} rows, all identical; critical reached, \
         ai_tool dropped, [] distinguished from absent",
        commits.len(),
        expected.len()
    );
}

// ---------------------------------------------------------------------
// Step 57: `WorkingStateDetector.detect_changes`, the scan
// `vcs status --refresh` runs.
// ---------------------------------------------------------------------
//
// The fourth Python module this file drives, after `importer.scanner`,
// `importer.content` and `cli.commands.commit`. Same file for
// `importer.content`'s reason: the answer is taken over the member list
// the scan returns, so the two share a fence — and here the fence is
// stronger than a digest, because every tree is generated and so is
// every database.
//
// What makes this arm different from the other three is what is being
// compared. `detect_changes` **writes**, so its stdout is only half the
// evidence and the rows it leaves are the other half. The port writes
// nothing: it returns a plan. So the comparison is
//
//     port's rendered report   ==   CPython's stdout        (bytes)
//     port's planned records   ==   the rows CPython wrote  (joined on path)
//
// which verifies a write path against the reference implementation's
// actual effect with no writer on this side at all.

/// The generated database's schema, copied from the live
/// `sqlite_master` rather than written out from the port's subset.
///
/// Three things in here are not optional and the step that needed each
/// is worth naming, because a generated oracle database whose schema is
/// not the live schema measures a program upstream does not have — the
/// lesson `ROW_SCHEMA`'s own comment records about `vcs_commit_metadata`
/// and the branch-head trigger.
///
/// * **`file_contents`'s `UNIQUE (file_id, is_current)`.** The whole of
///   this arm's upstream-bug case is that constraint firing. Omit it
///   and CPython succeeds where the live database makes it fail.
/// * **The six triggers on the two tables `detect_changes` writes.**
///   `increment_blob_reference` moves `content_blobs.reference_count`,
///   which is not in the port's subset at all, and the three FTS
///   triggers rebuild `file_contents_fts` from rows a neighbouring
///   statement has just changed. Neither reaches the report or the
///   working-state rows — but a trigger whose target table is absent
///   makes the statement fail, so a schema carrying one without the
///   other would report the port's faithful reproduction as the
///   divergence.
/// * **`file_contents_fts` as a real FTS5 virtual table**, for the same
///   reason. It is created here rather than stubbed as an ordinary
///   table because the three triggers insert into it by `rowid`, and a
///   stub would silently accept a shape FTS5 rejects.
const WS_SCHEMA: &str = "
CREATE TABLE projects (
    id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE file_types (
    id INTEGER PRIMARY KEY, type_name TEXT NOT NULL UNIQUE,
    category TEXT NOT NULL, description TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE project_files (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    file_type_id INTEGER NOT NULL REFERENCES file_types(id),
    file_path TEXT NOT NULL, file_name TEXT NOT NULL, component_name TEXT,
    description TEXT, purpose TEXT, owner TEXT, status TEXT DEFAULT 'active',
    last_modified TEXT, last_commit_hash TEXT, documentation_url TEXT,
    inline_documentation TEXT, lines_of_code INTEGER, complexity_score REAL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')), edit_mode TEXT,
    UNIQUE(project_id, file_path));
CREATE TABLE content_blobs (
    hash_sha256 TEXT PRIMARY KEY, content_text TEXT, content_blob BLOB,
    content_type TEXT NOT NULL, encoding TEXT DEFAULT 'utf-8',
    file_size_bytes INTEGER NOT NULL, reference_count INTEGER DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    first_seen_at TEXT NOT NULL DEFAULT (datetime('now')),
    storage_location TEXT DEFAULT 'inline', external_path TEXT,
    chunk_count INTEGER DEFAULT 1, compression TEXT, remote_url TEXT,
    fetch_count INTEGER DEFAULT 0, last_fetched_at TEXT);
CREATE TABLE file_contents (
    id INTEGER PRIMARY KEY,
    file_id INTEGER NOT NULL REFERENCES project_files(id) ON DELETE CASCADE,
    content_hash TEXT NOT NULL REFERENCES content_blobs(hash_sha256) ON DELETE RESTRICT,
    file_size_bytes INTEGER NOT NULL, line_count INTEGER,
    is_current BOOLEAN DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')), version INTEGER DEFAULT 1,
    UNIQUE(file_id, is_current));
CREATE VIRTUAL TABLE file_contents_fts USING fts5(
    file_path UNINDEXED, content_text,
    tokenize='porter unicode61 remove_diacritics 1');
CREATE TABLE vcs_branches (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    branch_name TEXT NOT NULL, parent_branch_id INTEGER,
    is_default BOOLEAN DEFAULT 0, is_protected BOOLEAN DEFAULT 0,
    head_commit_id INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now')), created_by TEXT,
    UNIQUE(project_id, branch_name));
CREATE TABLE vcs_sessions (
    id INTEGER PRIMARY KEY, name TEXT, author TEXT NOT NULL, host TEXT,
    pid INTEGER, started_at TEXT NOT NULL DEFAULT (datetime('now')),
    ended_at TEXT, ended_reason TEXT);
CREATE TABLE vcs_commits (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, branch_id INTEGER NOT NULL,
    commit_hash TEXT NOT NULL UNIQUE, parent_commit_id INTEGER,
    merge_parent_commit_id INTEGER, author TEXT NOT NULL, author_email TEXT,
    committer TEXT, committer_email TEXT, commit_message TEXT NOT NULL,
    commit_timestamp TEXT NOT NULL DEFAULT (datetime('now')),
    files_changed INTEGER DEFAULT 0, lines_added INTEGER DEFAULT 0,
    lines_removed INTEGER DEFAULT 0, git_commit_hash TEXT, git_branch TEXT,
    session_id INTEGER, UNIQUE(project_id, commit_hash));
CREATE TABLE vcs_file_states (
    id INTEGER PRIMARY KEY,
    commit_id INTEGER NOT NULL REFERENCES vcs_commits(id) ON DELETE CASCADE,
    file_id INTEGER NOT NULL, file_path TEXT,
    change_type TEXT NOT NULL
      CHECK(change_type IN ('added','modified','deleted','renamed','unmodified')),
    content_hash TEXT, old_content_hash TEXT, previous_path TEXT,
    file_size INTEGER, line_count INTEGER, UNIQUE(commit_id, file_id));
CREATE TABLE vcs_working_state (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, branch_id INTEGER NOT NULL,
    file_id INTEGER NOT NULL, content_text TEXT, content_blob BLOB,
    content_hash TEXT, state TEXT NOT NULL DEFAULT 'unmodified',
    last_modified TEXT NOT NULL DEFAULT (datetime('now')),
    staged_by_session_id INTEGER, intent_id INTEGER,
    UNIQUE(project_id, branch_id, file_id));
CREATE TRIGGER update_project_files_updated_at
AFTER UPDATE ON project_files FOR EACH ROW
BEGIN
    UPDATE project_files SET updated_at = datetime('now') WHERE id = NEW.id;
END;
CREATE TRIGGER file_contents_fts_file_delete
AFTER DELETE ON project_files
BEGIN
    DELETE FROM file_contents_fts WHERE rowid = OLD.id;
END;
CREATE TRIGGER file_contents_fts_file_update
AFTER UPDATE OF file_path, status ON project_files
BEGIN
    DELETE FROM file_contents_fts WHERE rowid = NEW.id;
    INSERT INTO file_contents_fts (rowid, file_path, content_text)
    SELECT pf.id, pf.file_path, cb.content_text
      FROM project_files pf
      JOIN file_contents fc ON fc.file_id = pf.id AND fc.is_current = 1
      JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
     WHERE pf.id = NEW.id AND pf.status = 'active' AND cb.content_text IS NOT NULL;
END;
CREATE TRIGGER increment_blob_reference
AFTER INSERT ON file_contents FOR EACH ROW
BEGIN
    UPDATE content_blobs SET reference_count = reference_count + 1
     WHERE hash_sha256 = NEW.content_hash;
END;
CREATE TRIGGER decrement_blob_reference
AFTER DELETE ON file_contents FOR EACH ROW
BEGIN
    UPDATE content_blobs SET reference_count = MAX(0, reference_count - 1)
     WHERE hash_sha256 = OLD.content_hash;
END;
CREATE TRIGGER update_blob_reference
AFTER UPDATE OF content_hash ON file_contents FOR EACH ROW
WHEN OLD.content_hash IS NOT NEW.content_hash
BEGIN
    UPDATE content_blobs SET reference_count = MAX(0, reference_count - 1)
     WHERE hash_sha256 = OLD.content_hash;
    UPDATE content_blobs SET reference_count = reference_count + 1
     WHERE hash_sha256 = NEW.content_hash;
END;
CREATE TRIGGER file_contents_fts_insert
AFTER INSERT ON file_contents WHEN NEW.is_current = 1
BEGIN
    DELETE FROM file_contents_fts WHERE rowid = NEW.file_id;
    INSERT INTO file_contents_fts (rowid, file_path, content_text)
    SELECT pf.id, pf.file_path, cb.content_text
      FROM project_files pf
      JOIN content_blobs cb ON cb.hash_sha256 = NEW.content_hash
     WHERE pf.id = NEW.file_id AND pf.status = 'active'
       AND cb.content_text IS NOT NULL;
END;
CREATE TRIGGER file_contents_fts_update
AFTER UPDATE ON file_contents WHEN NEW.is_current = 1
BEGIN
    DELETE FROM file_contents_fts WHERE rowid = NEW.file_id;
    INSERT INTO file_contents_fts (rowid, file_path, content_text)
    SELECT pf.id, pf.file_path, cb.content_text
      FROM project_files pf
      JOIN content_blobs cb ON cb.hash_sha256 = NEW.content_hash
     WHERE pf.id = NEW.file_id AND pf.status = 'active'
       AND cb.content_text IS NOT NULL;
END;
CREATE TRIGGER file_contents_fts_delete
AFTER DELETE ON file_contents
BEGIN
    DELETE FROM file_contents_fts WHERE rowid = OLD.file_id;
END;
INSERT INTO projects (id, slug, name) VALUES (1, 'oracle', 'oracle');
INSERT INTO vcs_branches (id, project_id, branch_name, is_default)
    VALUES (1, 1, 'main', 1);
INSERT INTO vcs_sessions (id, name, author, ended_at)
    VALUES (7, 'alpha', 'zach', NULL);
";

/// `WorkingStateDetector(slug, root).detect_changes()`.
///
/// Imports the reference implementation rather than restating it, which
/// is this file's rule everywhere: a transcribed oracle only ever
/// proves that two transcriptions agree. Two arguments rather than a
/// line protocol, because each case needs its own database file and so
/// cannot share a process with the next one.
const PY_REFRESH: &str = r#"
import sys
from importer import WorkingStateDetector
WorkingStateDetector(sys.argv[1], sys.argv[2]).detect_changes()
"#;

/// One generated `(database, tree)` pair.
struct WsCase {
    name: &'static str,
    /// SQL appended to [`WS_SCHEMA`], usually with hashes interpolated.
    rows: String,
    /// `(relative path, contents)` written into the tree.
    files: Vec<(&'static str, &'static str)>,
    /// `file_types` rows to omit, so the unknown-type `continue` fires.
    withhold_types: &'static [&'static str],
}

/// Build one case's database and tree.
///
/// The `file_types` rows are generated **from the port's own scan** of
/// the tree rather than listed by hand: scan first, collect the
/// distinct [`templedb_db::ScannedFile::file_type`] values, insert one
/// row per value. That is what keeps a case from failing for an
/// uninteresting reason — a member whose type has no row is silently
/// dropped by `detect_changes`, which looks exactly like a parity
/// difference — and it is also what makes `withhold_types` an explicit
/// choice rather than an accident.
///
/// `arm` names the **calling test**, and it is in the scratch path for
/// the reason [`conf_scratch`]'s own comment gives: `cargo test` threads
/// share a pid, so that function defends against two arms colliding by
/// requiring the name to identify the arm. A case name alone does not.
/// Two arms here — `the_refresh_report_is_cpythons_over_generated_trees`
/// and `the_planned_rows_are_the_rows_cpython_writes` — walk the *same*
/// fifteen [`ws_cases`], so keyed on `case.name` they shared all fifteen
/// roots and each wiped the other's database mid-`executescript`. That
/// reproduced 5 times out of 5 and is written up with step 57; the two
/// faces it showed, `table projects already exists` and SQLite's
/// `disk I/O error`, are the same race caught before and after the
/// `remove_dir_all`. Passing the arm restores the premise rather than
/// numbering the roots, which is the defence that comment chose.
fn ws_case(arm: &str, case: &WsCase) -> (PathBuf, PathBuf) {
    let root = conf_scratch(&format!("ws-{arm}-{}", case.name));
    let tree = root.join("tree");
    std::fs::create_dir_all(&tree).expect("the scratch tree");
    for (rel, text) in &case.files {
        let path = tree.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a member's directory");
        }
        std::fs::write(&path, text).expect("a member");
    }

    let scan = templedb_db::scan_directory(&tree).expect("the port's own scan of the case tree");
    let mut types: Vec<&str> = scan.files.iter().map(|f| f.file_type).collect();
    types.sort_unstable();
    types.dedup();

    let mut sql = WS_SCHEMA.to_string();
    for (i, name) in types.iter().enumerate() {
        if case.withhold_types.contains(name) {
            continue;
        }
        sql.push_str(&format!(
            "INSERT INTO file_types (id, type_name, category) \
             VALUES ({}, '{name}', 'generated');\n",
            i + 1
        ));
    }
    sql.push_str(&case.rows);

    let db = root.join("ws.sqlite");
    materialise(&db, &sql);
    (db, tree)
}

/// Run CPython's `detect_changes` over a generated pair.
///
/// Returns `(exit code, stdout, stderr)`. The exit code is part of the
/// answer because one case is an upstream crash.
fn run_refresh(db: &Path, tree: &Path) -> (Option<i32>, String, String) {
    let (interpreter, pythonpath) = reference_runtime();
    let output = Command::new(&interpreter)
        .arg("-c")
        .arg(PY_REFRESH)
        .arg("oracle")
        .arg(tree)
        .env("PYTHONPATH", &pythonpath)
        .env("TEMPLEDB_PATH", db)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {interpreter}: {e}"));
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Every `vcs_working_state` row CPython left, as
/// `(file_path, state, content_hash, staged_by_session_id)`.
///
/// Joined onto `project_files` rather than keyed by `file_id`, because
/// the port's plan has no id for a path whose row the write would
/// create. `LEFT JOIN`, so a row pointing at no file still appears —
/// that is a state the live database reaches and silently dropping it
/// would make the comparison agree by losing a row.
fn ws_rows(db: &Path) -> Vec<(String, String, Option<String>, Option<i64>)> {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    use templedb_db::Store as _;
    let mut rows: Vec<(String, String, Option<String>, Option<i64>)> = store
        .query(
            "SELECT COALESCE(pf.file_path, '<orphan ' || w.file_id || '>'),
                    w.state, w.content_hash, w.staged_by_session_id
               FROM vcs_working_state w
               LEFT JOIN project_files pf ON pf.id = w.file_id",
            &[],
        )
        .expect("the working state")
        .iter()
        .map(|r| {
            (
                r.get_string(0).unwrap(),
                r.get_string(1).unwrap(),
                r.get_opt_string(2).unwrap(),
                r.get_opt_i64(3).unwrap(),
            )
        })
        .collect();
    rows.sort();
    rows
}

/// The port's plan in [`ws_rows`]'s shape.
fn ws_plan_rows(plan: &templedb_db::Refresh) -> Vec<(String, String, Option<String>, Option<i64>)> {
    let mut rows: Vec<(String, String, Option<String>, Option<i64>)> = plan
        .records
        .iter()
        .map(|r| {
            (
                r.file_path.clone(),
                r.state.clone(),
                r.content_hash.clone(),
                r.staged_by_session_id,
            )
        })
        .collect();
    rows.sort();
    rows
}

/// The port's answer for a generated pair.
fn ws_detect(db: &Path, tree: &Path) -> templedb_db::Detection {
    let store = templedb_db::SqliteStore::open_ro(db).expect("the generated database");
    // The clock only reaches `disk_at`'s fallback, and that fallback
    // stands in for Python's `datetime('now')` at the moment
    // `_ensure_content_blob` inserts the blob. So it has to be an
    // instant at or after the run, not a pinned historical one: a
    // pinned past instant would make every freshly-seen blob look older
    // than the database's and manufacture staleness CPython does not
    // report.
    let clock = templedb_db::Clock::system();
    templedb_db::detect_changes(&store, &clock, 1, tree).expect("the port's plan")
}

/// Three texts and their hashes, shared by the cases below.
fn ws_texts() -> (&'static str, &'static str, &'static str) {
    ("fn main() {}\n", "fn main() { /* newer */ }\n", "gone\n")
}

/// The case table.
///
/// One case per branch of `detect_changes`'s classification, plus the
/// two whose answers are about the *report* rather than about a row.
/// Every tree is generated and so is every database, which is step
/// 44's technique: `TEMPLEDB_PATH` aims the reference implementation at
/// any SQLite file, and the live data cannot reach most of these
/// branches — `project_files.status` is `'active'` or `'deleted'` with
/// no NULLs, and 0 live rows are path-only.
fn ws_cases() -> Vec<WsCase> {
    let (old, new, tomb) = ws_texts();
    let (h_old, h_new, h_tomb) = (conf_hash(old), conf_hash(new), conf_hash(tomb));
    let blob = |h: &str, text: &str, at: &str| {
        format!(
            "INSERT INTO content_blobs \
             (hash_sha256, content_text, content_type, encoding, file_size_bytes, created_at) \
             VALUES ('{h}', '{text}', 'text', 'utf-8', {}, '{at}');\n",
            text.len()
        )
    };
    let file = |id: i64, path: &str, status: &str| {
        format!(
            "INSERT INTO project_files \
             (id, project_id, file_type_id, file_path, file_name, status) \
             VALUES ({id}, 1, 1, '{path}', '{path}', {status});\n"
        )
    };
    let commit = |id: i64, at: &str| {
        format!(
            "INSERT INTO vcs_commits \
             (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp) \
             VALUES ({id}, 1, 1, 'H{id}', 'zach', 'm{id}', '{at}');\n"
        )
    };
    let state = |commit_id: i64, file_id: i64, path: &str, kind: &str, hash: &str| {
        format!(
            "INSERT INTO vcs_file_states \
             (commit_id, file_id, file_path, change_type, content_hash) \
             VALUES ({commit_id}, {file_id}, '{path}', '{kind}', {hash});\n"
        )
    };
    let current = |file_id: i64, h: &str, len: usize| {
        format!(
            "INSERT INTO file_contents \
             (file_id, content_hash, file_size_bytes, line_count, is_current) \
             VALUES ({file_id}, '{h}', {len}, 1, 1);\n"
        )
    };

    vec![
        // Nothing tracked and three members on disk: three additions,
        // each creating its own `project_files` row.
        WsCase {
            name: "added",
            rows: String::new(),
            files: vec![("a.rs", old), ("doc/b.md", "# b\n"), ("c.rs", new)],
            withhold_types: &[],
        },
        // Tracked and equal to the last commit.
        WsCase {
            name: "unmodified",
            rows: format!(
                "{}{}{}{}",
                file(1, "a.rs", "'active'"),
                blob(&h_old, old, "2026-05-01 00:00:00"),
                commit(1, "2026-05-01 00:00:00"),
                state(1, 1, "a.rs", "modified", &format!("'{h_old}'")),
            ),
            files: vec![("a.rs", old)],
            withhold_types: &[],
        },
        // Tracked and different: a modification, with no `file_contents`
        // row so the stale guard finds nothing.
        WsCase {
            name: "modified",
            rows: format!(
                "{}{}{}{}",
                file(1, "a.rs", "'active'"),
                blob(&h_old, old, "2026-05-01 00:00:00"),
                commit(1, "2026-05-01 00:00:00"),
                state(1, 1, "a.rs", "modified", &format!("'{h_old}'")),
            ),
            files: vec![("a.rs", new)],
            withhold_types: &[],
        },
        // Tracked and never committed: Python's "treat as added".
        WsCase {
            name: "never-committed",
            rows: file(1, "a.rs", "'active'"),
            files: vec![("a.rs", old)],
            withhold_types: &[],
        },
        // Tracked, active, and absent from the tree.
        WsCase {
            name: "deleted",
            rows: format!(
                "{}{}",
                file(1, "a.rs", "'active'"),
                file(2, "b.rs", "'active'"),
            ),
            files: vec![("b.rs", old)],
            withhold_types: &[],
        },
        // Tombstoned and absent: not news, so no row and no counter.
        WsCase {
            name: "already-deleted",
            rows: format!(
                "{}{}",
                file(1, "a.rs", "'deleted'"),
                file(2, "b.rs", "'active'"),
            ),
            files: vec![("b.rs", old)],
            withhold_types: &[],
        },
        // Tombstoned, on disk, holding the content its deletion
        // removed: debris.
        WsCase {
            name: "debris",
            rows: format!(
                "{}{}{}{}",
                file(1, "a.rs", "'deleted'"),
                blob(&h_tomb, tomb, "2026-05-01 00:00:00"),
                commit(1, "2026-05-01 00:00:00"),
                state(1, 1, "a.rs", "modified", &format!("'{h_tomb}'")),
            ),
            files: vec![("a.rs", tomb)],
            withhold_types: &[],
        },
        // Tombstoned, on disk, rewritten since: a reactivation, which
        // is three more statements. No current `file_contents` row, or
        // this is the crash case below.
        WsCase {
            name: "reactivate",
            rows: format!(
                "{}{}{}{}",
                file(1, "a.rs", "'deleted'"),
                blob(&h_tomb, tomb, "2026-05-01 00:00:00"),
                commit(1, "2026-05-01 00:00:00"),
                state(1, 1, "a.rs", "modified", &format!("'{h_tomb}'")),
            ),
            files: vec![("a.rs", new)],
            withhold_types: &[],
        },
        // The stale guard: the database's current content is a month
        // newer than the copy on disk, and it is not the committed one,
        // so the row keeps the database's hash and stays modified.
        WsCase {
            name: "stale",
            rows: format!(
                "{}{}{}{}{}{}{}",
                file(1, "a.rs", "'active'"),
                blob(&h_old, old, "2026-05-01 00:00:00"),
                blob(&h_new, new, "2026-06-01 00:00:00"),
                blob(&h_tomb, tomb, "2026-04-01 00:00:00"),
                current(1, &h_new, new.len()),
                commit(1, "2026-04-01 00:00:00"),
                state(1, 1, "a.rs", "modified", &format!("'{h_tomb}'")),
            ),
            files: vec![("a.rs", old)],
            withhold_types: &[],
        },
        // The same guard where the kept hash *is* the committed one, so
        // the state follows it back to `unmodified` and `modified` nets
        // to zero.
        WsCase {
            name: "stale-back",
            rows: format!(
                "{}{}{}{}{}{}",
                file(1, "a.rs", "'active'"),
                blob(&h_old, old, "2026-05-01 00:00:00"),
                blob(&h_new, new, "2026-06-01 00:00:00"),
                current(1, &h_new, new.len()),
                commit(1, "2026-06-01 00:00:00"),
                state(1, 1, "a.rs", "modified", &format!("'{h_new}'")),
            ),
            files: vec![("a.rs", old)],
            withhold_types: &[],
        },
        // A staged row in each loop: one for a member on disk, one for
        // a path that is gone. Both must survive the rescan with their
        // hash and their session.
        WsCase {
            name: "staged",
            rows: format!(
                "{}{}{}{}{}{}",
                file(1, "a.rs", "'active'"),
                file(2, "b.rs", "'active'"),
                blob(&h_old, old, "2026-05-01 00:00:00"),
                commit(1, "2026-05-01 00:00:00"),
                state(1, 1, "a.rs", "modified", &format!("'{h_old}'")),
                "INSERT INTO vcs_working_state \
                 (project_id, branch_id, file_id, content_hash, state, \
                  last_modified, staged_by_session_id) \
                 VALUES (1, 1, 1, 'intended-a', 'modified', '2026-11-01 00:00:00', 7), \
                        (1, 1, 2, 'intended-b', 'added',    '2026-11-01 00:00:00', 7);\n",
            ),
            files: vec![("a.rs", new)],
            withhold_types: &[],
        },
        // A NULL status, on disk: treated as a live file rather than as
        // a tombstone, because `status not in (None, 'active')` is
        // false. 0 live rows can reach this.
        WsCase {
            name: "null-status-present",
            rows: file(1, "a.rs", "NULL"),
            files: vec![("a.rs", old)],
            withhold_types: &[],
        },
        // The same NULL, off disk: skipped as already-recorded, because
        // the deletion loop's test is a strict `!= 'active'`.
        WsCase {
            name: "null-status-absent",
            rows: format!("{}{}", file(1, "a.rs", "NULL"), file(2, "b.rs", "'active'")),
            files: vec![("b.rs", old)],
            withhold_types: &[],
        },
        // An empty tree against tracked rows: every one a deletion, and
        // the `DELETE` still runs.
        WsCase {
            name: "empty-tree",
            rows: format!(
                "{}{}",
                file(1, "a.rs", "'active'"),
                file(2, "b.rs", "'active'"),
            ),
            files: vec![],
            withhold_types: &[],
        },
        // A member whose `file_type` names no row: dropped from every
        // counter with a bare `continue`, which is invisible in the
        // report and is why the port keeps a list.
        WsCase {
            name: "unknown-type",
            rows: String::new(),
            files: vec![("a.rs", old), ("doc/b.md", "# b\n")],
            withhold_types: &["markdown"],
        },
    ]
}

/// `detect_changes`'s report is CPython's, byte for byte, over fifteen
/// generated `(database, tree)` pairs.
///
/// One pair per branch of the classification. The database is generated
/// for step 44's reason — the live data cannot reach most of these
/// branches at all — and so is the tree, which means this arm needs no
/// fence: both substrates are built by the test and neither is read by
/// anything else.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_refresh_report_is_cpythons_over_generated_trees() {
    let cases = ws_cases();
    let mut compared = 0usize;
    for case in &cases {
        let (db, tree) = ws_case("report", case);
        let plan = ws_detect(&db, &tree);
        let mine = templedb_db::render_refresh("oracle", &plan);
        // The port's plan is computed BEFORE CPython runs, because
        // CPython writes: reading the pre-state afterwards would be
        // reading the reference implementation's own effect back as the
        // port's input.
        let (code, stdout, stderr) = run_refresh(&db, &tree);
        assert_eq!(
            code,
            Some(0),
            "case {}: CPython failed\n{stderr}",
            case.name
        );
        let theirs: Vec<String> = stdout.lines().map(str::to_string).collect();
        assert_eq!(mine, theirs, "case {}: the report differs", case.name);
        compared += 1;
    }
    assert_eq!(compared, cases.len());
    eprintln!("refresh report: {compared} generated cases, byte-identical");
}

/// The planned `vcs_working_state` rows are the rows CPython writes.
///
/// The other half of the comparison, and the half a stdout diff cannot
/// make: `detect_changes`'s four count lines are a summary, and two
/// different record sets can produce the same summary — a preserved
/// staged row is counted as whatever the scan said while being *written*
/// as whatever the session asked for, which is exactly the shape that
/// summary hides.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_planned_rows_are_the_rows_cpython_writes() {
    let cases = ws_cases();
    let mut rows = 0usize;
    for case in &cases {
        let (db, tree) = ws_case("rows", case);
        let plan = ws_detect(&db, &tree);
        let planned = match &plan {
            templedb_db::Detection::Planned(p) => ws_plan_rows(p),
            templedb_db::Detection::NoDefaultBranch => vec![],
        };
        let (code, _, stderr) = run_refresh(&db, &tree);
        assert_eq!(code, Some(0), "case {}: {stderr}", case.name);
        assert_eq!(
            planned,
            ws_rows(&db),
            "case {}: the planned rows are not the rows written",
            case.name
        );
        rows += planned.len();
    }
    eprintln!(
        "refresh rows: {rows} rows across {} cases, identical to CPython's",
        cases.len()
    );
}

/// No default branch is the error line and nothing else.
///
/// Its own test rather than a case, because the shared cases assert a
/// successful plan and this one has none — and because the database has
/// to be built without the `vcs_branches` row [`WS_SCHEMA`] inserts.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn no_default_branch_is_cpythons_error_line() {
    let root = conf_scratch("ws-no-branch");
    let tree = root.join("tree");
    std::fs::create_dir_all(&tree).expect("the scratch tree");
    std::fs::write(tree.join("a.rs"), "fn main() {}\n").expect("a member");
    let sql = WS_SCHEMA.replace(
        "INSERT INTO vcs_branches (id, project_id, branch_name, is_default)\n    VALUES (1, 1, 'main', 1);",
        "",
    );
    assert!(
        !sql.contains("INSERT INTO vcs_branches"),
        "the branch row must actually be removed, or this tests nothing"
    );
    let db = root.join("ws.sqlite");
    materialise(&db, &sql);

    let plan = ws_detect(&db, &tree);
    assert_eq!(plan, templedb_db::Detection::NoDefaultBranch);
    let (code, stdout, stderr) = run_refresh(&db, &tree);
    assert_eq!(code, Some(0), "CPython failed: {stderr}");
    assert_eq!(
        templedb_db::render_refresh("oracle", &plan),
        stdout.lines().map(str::to_string).collect::<Vec<_>>()
    );
    // And it is a return rather than a write: the table stays empty.
    assert!(ws_rows(&db).is_empty());
}

/// **Reproduced upstream bug.** A reactivation over a live
/// `file_contents` row aborts the whole scan.
///
/// `detect_changes`'s reactivation branch inserts a second
/// `file_contents` row with `is_current = 1` for a tombstoned path that
/// came back with different content, and the live table declares
/// `UNIQUE (file_id, is_current)`. 18 live `project_files` rows are
/// `status = 'deleted'` with a current content row, so any one of them
/// reappearing on disk makes `vcs status --refresh` fail outright.
///
/// Asserted rather than skipped, for the reason the Unicode-digit
/// divergence in `checkouts.rs` is: if upstream fixes this, **this test
/// fails** and the port's note comes down with it. The assertion is on
/// the message because the exception type is a `sqlite3.IntegrityError`
/// that upstream's handler re-raises after logging, so the exit code
/// alone would not distinguish this from any other failure.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn a_reactivation_over_a_live_content_row_crashes_cpython() {
    let (old, new, tomb) = ws_texts();
    let case = WsCase {
        name: "reactivate-conflict",
        rows: format!(
            "INSERT INTO project_files \
             (id, project_id, file_type_id, file_path, file_name, status) \
             VALUES (1, 1, 1, 'a.rs', 'a.rs', 'deleted');\n\
             INSERT INTO content_blobs \
             (hash_sha256, content_text, content_type, encoding, file_size_bytes, created_at) \
             VALUES ('{h_tomb}', '{tomb}', 'text', 'utf-8', {len_tomb}, '2026-05-01 00:00:00');\n\
             INSERT INTO file_contents \
             (file_id, content_hash, file_size_bytes, line_count, is_current) \
             VALUES (1, '{h_tomb}', {len_tomb}, 1, 1);\n\
             INSERT INTO vcs_commits \
             (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp) \
             VALUES (1, 1, 1, 'H1', 'zach', 'm1', '2026-05-01 00:00:00');\n\
             INSERT INTO vcs_file_states \
             (commit_id, file_id, file_path, change_type, content_hash) \
             VALUES (1, 1, 'a.rs', 'modified', '{h_tomb}');\n",
            h_tomb = conf_hash(tomb),
            len_tomb = tomb.len(),
        ),
        files: vec![("a.rs", new)],
        withhold_types: &[],
    };
    let _ = old;
    let (db, tree) = ws_case("crash", &case);

    // The port names the path before anything is attempted.
    let plan = ws_detect(&db, &tree);
    match &plan {
        templedb_db::Detection::Planned(p) => assert_eq!(
            p.conflicting_reactivations,
            vec!["a.rs".to_string()],
            "the port has to name the path the write half must refuse"
        ),
        templedb_db::Detection::NoDefaultBranch => panic!("expected a plan"),
    }

    let (code, stdout, stderr) = run_refresh(&db, &tree);
    assert_eq!(code, Some(1), "CPython is expected to fail here");
    assert!(
        stderr
            .contains("UNIQUE constraint failed: file_contents.file_id, file_contents.is_current"),
        "the failure is expected to be the UNIQUE violation; got:\n{stderr}"
    );
    assert!(
        stderr.contains("in detect_changes"),
        "and to be raised inside detect_changes; got:\n{stderr}"
    );
    // It dies after the header and before any counter, so the user sees
    // a scan start and nothing else.
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["", "🔍 Detecting changes in oracle..."],
        "the report upstream manages to print before failing"
    );
    // Nothing was written: the `DELETE` and the per-file statements are
    // all `commit=False`, so the rollback takes them.
    assert!(ws_rows(&db).is_empty());
    eprintln!(
        "upstream bug reproduced: a reactivation over a live file_contents row \
         aborts detect_changes; 18 live project_files rows are in that state"
    );
}

/// The truncated lists agree on everything their order cannot decide.
///
/// Python iterates the scan in filesystem order and this port sorts, so
/// **which five** paths a `[:5]` block shows is not a question the two
/// can be made to agree on — see `workingstate.rs`'s note on the three
/// orders. What they must agree on is the count line, the "... and N
/// more" tail, the advice line, and that every path shown is one of the
/// ones the scan found. Seven debris paths, so the boundary is crossed
/// in both directions.
#[test]
#[ignore = "needs python3 and the installed templedb package"]
fn the_truncated_debris_block_agrees_on_everything_order_cannot_decide() {
    let (_, new, tomb) = ws_texts();
    let names = [
        "d0.rs", "d1.rs", "d2.rs", "d3.rs", "d4.rs", "d5.rs", "d6.rs",
    ];
    let h_tomb = conf_hash(tomb);
    let mut rows = format!(
        "INSERT INTO content_blobs \
         (hash_sha256, content_text, content_type, encoding, file_size_bytes, created_at) \
         VALUES ('{h_tomb}', '{tomb}', 'text', 'utf-8', {}, '2026-05-01 00:00:00');\n\
         INSERT INTO vcs_commits \
         (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp) \
         VALUES (1, 1, 1, 'H1', 'zach', 'm1', '2026-05-01 00:00:00');\n",
        tomb.len()
    );
    for (i, name) in names.iter().enumerate() {
        let id = i + 1;
        rows.push_str(&format!(
            "INSERT INTO project_files \
             (id, project_id, file_type_id, file_path, file_name, status) \
             VALUES ({id}, 1, 1, '{name}', '{name}', 'deleted');\n\
             INSERT INTO vcs_file_states \
             (commit_id, file_id, file_path, change_type, content_hash) \
             VALUES (1, {id}, '{name}', 'modified', '{h_tomb}');\n"
        ));
    }
    let case = WsCase {
        name: "debris-truncated",
        rows,
        files: names.iter().map(|n| (*n, tomb)).collect(),
        withhold_types: &[],
    };
    let _ = new;
    let (db, tree) = ws_case("truncation", &case);

    let plan = ws_detect(&db, &tree);
    let mine = templedb_db::render_refresh("oracle", &plan);
    let (code, stdout, stderr) = run_refresh(&db, &tree);
    assert_eq!(code, Some(0), "CPython failed: {stderr}");
    let theirs: Vec<String> = stdout.lines().map(str::to_string).collect();

    assert_eq!(
        mine.len(),
        theirs.len(),
        "same shape: {mine:?} vs {theirs:?}"
    );
    // Everything but the five sampled lines is identical. The sample is
    // the block's third line onwards, so compare by predicate rather
    // than by index.
    let sampled = |l: &String| l.starts_with("      d");
    let fixed_mine: Vec<&String> = mine.iter().filter(|l| !sampled(l)).collect();
    let fixed_theirs: Vec<&String> = theirs.iter().filter(|l| !sampled(l)).collect();
    assert_eq!(fixed_mine, fixed_theirs);
    assert!(fixed_mine
        .iter()
        .any(|l| *l == "   Deleted but still on disk: 7 (left tombstoned)"));
    assert!(fixed_mine.iter().any(|l| *l == "      ... and 2 more"));

    // And both sides show five of the seven known paths.
    for lines in [&mine, &theirs] {
        let shown: Vec<&String> = lines.iter().filter(|l| sampled(l)).collect();
        assert_eq!(shown.len(), templedb_db::REPORT_SAMPLE);
        for line in shown {
            let path = line.trim_start();
            assert!(names.contains(&path), "unexpected sampled path {path:?}");
        }
    }
    eprintln!(
        "truncation: 7 debris paths, {} lines identical on both sides, \
         5 sampled lines are a filesystem-order choice upstream",
        fixed_mine.len()
    );
}

// ---------------------------------------------------------------------
// Step 95: which `archived` paths are deletions.
// ---------------------------------------------------------------------

/// What [`WS_SCHEMA`] lacks and `classify_edit_tree` reads.
const HIST_CHECKOUTS: &str = "
CREATE TABLE checkouts (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, checkout_path TEXT NOT NULL,
    branch_name TEXT DEFAULT 'main', checkout_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_sync_at TEXT, is_active BOOLEAN DEFAULT 1,
    kind TEXT NOT NULL DEFAULT 'scratch', session_id INTEGER,
    UNIQUE(project_id, checkout_path));
";

/// One path, its imported history, and which guards call it debris.
struct HistCase {
    path: &'static str,
    status: &'static str,
    /// `(commit id, change_type, content_hash)`; `H` is the disk's hash.
    /// Commits 1 and 2 share a timestamp, 3 is later.
    states: &'static [(i64, &'static str, &'static str)],
    /// Staged in the tree that is a git repository.
    in_git: bool,
    /// Debris to `split_deletion_debris`: `[plain tree, git tree]`.
    split: [bool; 2],
    /// Debris to `detect_changes`: the same two trees.
    refresh: [bool; 2],
}

/// Every answer is written here and asserted of both sides, so the two
/// cannot agree by both being wrong.
const HIST_CASES: &[HistCase] = &[
    // The defect: history-only, live, and equal to its last commit.
    HistCase {
        path: "live.txt",
        status: "archived",
        states: &[(1, "added", "H")],
        in_git: false,
        split: [false, false],
        refresh: [false, false],
    },
    HistCase {
        path: "gone.txt",
        status: "archived",
        states: &[(1, "added", "H"), (3, "deleted", "H")],
        in_git: false,
        split: [true, true],
        refresh: [true, true],
    },
    // Deleted on some branch, tracked by git in the tree being asked.
    HistCase {
        path: "tracked.txt",
        status: "archived",
        states: &[(1, "added", "H"), (3, "deleted", "H")],
        in_git: true,
        split: [true, false],
        refresh: [true, false],
    },
    HistCase {
        path: "edited.txt",
        status: "archived",
        states: &[(1, "added", "OTHER"), (3, "deleted", "OTHER")],
        in_git: false,
        split: [false, false],
        refresh: [false, false],
    },
    // One timestamp, so the commit id decides, in both directions.
    HistCase {
        path: "tie_deleted.txt",
        status: "archived",
        states: &[(1, "added", "H"), (2, "deleted", "H")],
        in_git: false,
        split: [true, true],
        refresh: [true, true],
    },
    HistCase {
        path: "tie_restored.txt",
        status: "archived",
        states: &[(1, "deleted", "H"), (2, "added", "H")],
        in_git: false,
        split: [false, false],
        refresh: [false, false],
    },
    // The newest row has no usable hash and still ends the history.
    HistCase {
        path: "sentinel.txt",
        status: "archived",
        states: &[(1, "added", "H"), (3, "deleted", "DELETED")],
        in_git: false,
        split: [true, true],
        refresh: [true, true],
    },
    HistCase {
        path: "no_history.txt",
        status: "archived",
        states: &[],
        in_git: false,
        split: [false, false],
        refresh: [false, false],
    },
    // As a pathspec this matches `lit_1.txt`, which git does track.
    HistCase {
        path: "lit_*.txt",
        status: "archived",
        states: &[(1, "added", "H"), (3, "deleted", "H")],
        in_git: false,
        split: [true, true],
        refresh: [true, true],
    },
    HistCase {
        path: "lit_1.txt",
        status: "archived",
        states: &[(1, "added", "H")],
        in_git: true,
        split: [false, false],
        refresh: [false, false],
    },
    // A `deleted` row is a tombstone outright: neither its history nor
    // git is asked.
    HistCase {
        path: "tombstone.txt",
        status: "deleted",
        states: &[(1, "added", "H")],
        in_git: true,
        split: [true, true],
        refresh: [true, true],
    },
    // A status neither side names. The two guards part here, upstream too.
    HistCase {
        path: "unknown.txt",
        status: "retired",
        states: &[(1, "added", "H"), (3, "deleted", "H")],
        in_git: false,
        split: [false, false],
        refresh: [true, true],
    },
    HistCase {
        path: "unknown_live.txt",
        status: "retired",
        states: &[(1, "added", "H")],
        in_git: false,
        split: [false, false],
        refresh: [false, false],
    },
];

/// Every row whose `status` is not `active`, by path.
fn hist_inactive(db: &Path) -> Vec<String> {
    use templedb_db::Store as _;
    templedb_db::SqliteStore::open_ro(db)
        .expect("the generated database")
        .query(
            "SELECT file_path FROM project_files WHERE status <> 'active' ORDER BY file_path",
            &[],
        )
        .expect("project_files")
        .iter()
        .map(|r| r.get_string(0).unwrap())
        .collect()
}

/// `_scan_changes`, `classify_edit_tree` and `detect_changes` agree with
/// CPython about which archived paths are deletions, over one generated
/// database and two trees holding the same bytes.
#[test]
#[ignore = "needs python3, the installed templedb package and a git binary"]
fn an_archived_path_is_debris_only_when_cpython_says_its_history_ends_deleted() {
    let root = conf_scratch("archived-history");
    let body = |c: &HistCase| format!("the bytes of {}\n", c.path);
    let mut sql = format!(
        "{WS_SCHEMA}{HIST_CHECKOUTS}
         INSERT INTO file_types (id, type_name, category) VALUES (1, 'placeholder', 'x');
         INSERT INTO vcs_commits
             (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp)
         VALUES (1, 1, 1, 'H1', 'zach', 'one', '2026-05-01 00:00:00'),
                (2, 1, 1, 'H2', 'zach', 'two', '2026-05-01 00:00:00'),
                (3, 1, 1, 'H3', 'zach', 'three', '2026-06-01 00:00:00');\n"
    );
    for (i, c) in HIST_CASES.iter().enumerate() {
        let id = i + 1;
        sql.push_str(&format!(
            "INSERT INTO project_files
                 (id, project_id, file_type_id, file_path, file_name, status)
             VALUES ({id}, 1, 1, '{p}', '{p}', '{}');\n",
            c.status,
            p = c.path
        ));
        for (commit, kind, hash) in c.states {
            let hash = match *hash {
                "H" => conf_hash(&body(c)),
                "OTHER" => conf_hash("what it held before the edit\n"),
                other => other.to_string(),
            };
            sql.push_str(&format!(
                "INSERT INTO vcs_file_states
                     (commit_id, file_id, file_path, change_type, content_hash)
                 VALUES ({commit}, {id}, '{}', '{kind}', '{hash}');\n",
                c.path
            ));
        }
    }

    let expected = |arm: usize, pick: fn(&HistCase) -> [bool; 2]| -> Vec<String> {
        let mut v: Vec<String> = HIST_CASES
            .iter()
            .filter(|c| pick(c)[arm])
            .map(|c| c.path.to_string())
            .collect();
        v.sort();
        v
    };

    for (arm, kind) in ["plain", "git"].into_iter().enumerate() {
        let tree = root.join(kind);
        std::fs::create_dir_all(&tree).expect("the scratch tree");
        for c in HIST_CASES {
            std::fs::write(tree.join(c.path), body(c)).expect("a member");
        }
        if kind == "git" {
            let git = |args: &[&str]| {
                let ok = Command::new("git")
                    .args(args)
                    .current_dir(&tree)
                    .stdout(Stdio::null())
                    .status()
                    .expect("git must be on PATH");
                assert!(ok.success(), "git {args:?}");
            };
            git(&["init", "-q"]);
            for c in HIST_CASES.iter().filter(|c| c.in_git) {
                git(&["--literal-pathspecs", "add", "--", c.path]);
            }
        }
        // One file per run: CPython writes to the database it is given.
        let fresh = |name: &str| {
            let db = root.join(format!("{kind}-{name}.sqlite"));
            materialise(&db, &sql);
            db
        };

        let want = expected(arm, |c| c.split);
        let db = fresh("scan");
        let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");
        let mine = templedb_db::scan_changes(&store, 1, &tree).expect("the port's scan");
        assert_eq!(mine.deleted_debris, want, "{kind}: the port's scan");
        let py = parse_scan_changes(&run_python_against(
            PY_SCAN_CHANGES,
            &scan_changes_request(1, &tree),
            Some(&db),
        ));
        assert_eq!(py.len(), 1);
        assert_eq!(py[0].raised, None, "{kind}: CPython's scan");
        assert_eq!(py[0].debris, want, "{kind}: CPython's scan");
        if let Verdict::Differ(why) = compare_scan_changes(&store, 1, &tree, &py[0]) {
            panic!("{kind}: _scan_changes: {why}");
        }

        let db = fresh("classify");
        let store = templedb_db::SqliteStore::open_ro(&db).expect("the generated database");
        let py = parse_classify(&run_python_against(
            PY_CLASSIFY,
            &classify_request(1, &tree),
            Some(&db),
        ));
        assert_eq!(py.len(), 1);
        assert_eq!(py[0].raised, None, "{kind}: CPython's classification");
        assert_eq!(py[0].deleted_debris, want, "{kind}: CPython's verdict");
        if let Verdict::Differ(why) = compare_classify(&store, 1, &tree, &py[0]) {
            panic!("{kind}: classify_edit_tree: {why}");
        }

        // The report's sample is cut at five in filesystem order, so the
        // rows left behind are compared instead of its text.
        let want = expected(arm, |c| c.refresh);
        let db = fresh("refresh");
        let templedb_db::Detection::Planned(plan) = ws_detect(&db, &tree) else {
            panic!("{kind}: a default branch exists");
        };
        assert_eq!(plan.debris, want, "{kind}: the port's refresh");
        let (code, _, stderr) = run_refresh(&db, &tree);
        assert_eq!(code, Some(0), "{kind}: CPython failed\n{stderr}");
        assert_eq!(hist_inactive(&db), want, "{kind}: CPython's refresh");
        assert_eq!(ws_plan_rows(&plan), ws_rows(&db), "{kind}: the rows");
    }
    eprintln!(
        "archived history: {} paths x 2 trees x 3 entry points agree with CPython",
        HIST_CASES.len()
    );
}
