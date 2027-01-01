//! Every schema this port writes by hand is a subset of the live one.
//!
//! The port declares SQLite schemas in **nine** places and keeps all
//! nine in step with `~/.local/share/templedb/templedb.sqlite` by hand.
//! Five are generated oracle databases in `tree_parity.rs` —
//! `SYNTHETIC_SCHEMA`, `MAT_SCHEMA`, `CONF_SCHEMA`, `ROW_SCHEMA` and
//! `WS_SCHEMA` — three are the newer oracles' own, `staged_parity.rs`'s
//! `SCHEMA`, `status_parity.rs`'s `STATUS_SCHEMA` and
//! `doctor_parity.rs`'s `DOCTOR_SCHEMA`, and the ninth is
//! `testdb::fixture()`'s, which most of the library's unit tests run
//! against. Until this file existed, nothing checked any of them.
//!
//! **This paragraph said "five" and named four until 2026-12-05**, by
//! which time there were seven — `WS_SCHEMA` arrived with step 57 and
//! `staged_parity.rs`'s with step 60, and neither step amended the
//! sentence. Step 62's `STATUS_SCHEMA` made it eight and prompted the
//! recount. Step 74's `DOCTOR_SCHEMA` makes it nine and was amended by
//! the step that added it, which is the first time that has happened
//! here — and the recount came out of the recipe rather than a reading,
//! because this target *prints* what it compared: 106 declarations
//! across 7 files and 905 columns in that step's baseline run against
//! 114 across 8 and 1,013 after it. The *check* was never wrong,
//! because it walks the source
//! instead of reading a list; this comment is the list, and it rotted
//! for precisely the reason
//! [`the_walk_finds_every_schema_the_port_declares`]'s own doc gives for
//! not being a count. The number here is still prose and still
//! unchecked — what the gate asserts is a floor on the tables found,
//! not a census of the schemas that hold them.
//!
//! The failure mode is specific and it is the worst direction available.
//! A generated schema that declares a column the live table does not
//! have makes an oracle measure a program upstream does not have, and
//! when the two then disagree the oracle accuses *this port's faithful
//! reproduction* of being the divergence. It is not a test that goes
//! red; it is a test that goes red about the wrong thing.
//!
//! Step 50 found one instance and fixed it: `ROW_SCHEMA` declared a
//! `vcs_commit_metadata` with four columns the live table lacks and
//! missing seventeen it has, including `ai_tool`. It had been wrong for
//! weeks and silent, because step 49's arms wrote only the three columns
//! the two declarations happened to share. That is the asymmetry this
//! file exists for: a hand-written schema is checked by exactly the
//! columns some test happens to select, which is not a check.
//!
//! Three more instances were open when this file landed, all of them
//! dead declarations that no `INSERT` named and no query read:
//!
//! | schema | table | column | live |
//! |---|---|---|---|
//! | `CONF_SCHEMA` | `projects` | `description` | absent |
//! | `CONF_SCHEMA` | `vcs_sessions` | `session_name` | it is `name` |
//! | `ROW_SCHEMA` | `projects` | `description` | absent |
//! | `ROW_SCHEMA` | `vcs_sessions` | `session_name` | it is `name` |
//! | `ROW_SCHEMA` | `vcs_sessions` | `sid` | it is `pid` |
//!
//! # What runs this
//!
//! `just schema-check`, which `just check` and `just check-all` both
//! depend on, ahead of `oracle` for the reason that recipe's comment
//! gives: the oracles' generated databases are built from the schemas
//! checked here, so a finding has to arrive before the check it would
//! mislead.
//!
//! Said in the file as well as in the justfile because of how the first
//! draft of this one shipped. It was written, documented in three places
//! and run by nothing — `cargo test` skips an `#[ignore]`, no recipe
//! named the target, and `nix flake check` has no live database to point
//! it at. A test nobody invokes is the failure this repository's own
//! justfile header is about, and it is the same shape as the gap
//! `sweep_coverage.rs` exists for one layer up.
//!
//! `gate_counts.rs::every_ignored_test_target_is_run_by_a_gate_recipe`
//! is what keeps that from recurring: it parses the justfile and fails
//! if any target holding an `#[ignore]`d test is not reachable from
//! `check-all` by a recipe that passes `--ignored`.
//!
//! # Subset, not equality
//!
//! The contract is one-directional on purpose. A fixture may declare
//! fewer columns than the live table — `testdb::fixture()`'s `projects`
//! has a fraction of the live seventeen and is meant to — so "the live
//! table has a column this schema omits" is not a finding. The reverse
//! is: a column here that is not there describes a database nobody has.
//!
//! One consequence is worth naming because it looks like a miss.
//! `CONF_SCHEMA`'s `vcs_sessions` had `session_name` and no `name` at
//! all, so the fix was a rename rather than a deletion. The *missing*
//! `name` was outside this check's contract, and it was safe in the way
//! the contract assumes: a query for `name` against that database would
//! have failed loudly rather than read a wrong value.
//!
//! # Why the live side uses `PRAGMA` and not `sqlite_master`
//!
//! The obvious implementation parses `sqlite_master.sql` with the same
//! parser used on the Rust sources. That is the wrong shape: a bug in
//! the parser then applies to both sides and cancels out, so a schema
//! could drift in exactly the way the parser is blind to and this file
//! would stay green. `PRAGMA table_info` is SQLite's own answer, which
//! makes the live side independent of anything here.
//!
//! # What this does not check
//!
//! **Declared types.** Measured on 2026-11-27, ten columns across three
//! schemas declare a type the live table spells differently, and nine of
//! the ten are `INTEGER` where live says `BOOLEAN` (the tenth is
//! `fleet_machines.last_deployed_at`, `TEXT` against `TIMESTAMP`). Those
//! are uniform and deliberate rather than drift — SQLite's declared type
//! is advisory and `INTEGER` for a boolean is idiomatic — so enforcing
//! the spelling would demand ten edits that change no behaviour, and a
//! check whose first act is ten no-op edits is a check someone turns
//! off. It is stated here rather than silently dropped, and it is the
//! one dimension of the *Known gaps* entry this file leaves open.
//!
//! **Triggers, defaults and `NOT NULL`.** The gap entry names a missing
//! trigger and a stale `DEFAULT` alongside a wrong column. Only the
//! column half is covered here. Triggers are the harder half and have
//! their own entry in *Known gaps*; a trigger absent from a generated
//! database makes the oracle accuse a faithful reproduction in the same
//! direction as a wrong column, so the argument for checking them is the
//! argument above, unchanged.
//!
//! **Postgres.** `schema/postgres/001_read_subset.sql` is a ninth
//! hand-written schema, checked by `just sweep-pg` through the commands
//! that read it rather than by a column comparison. It is out of scope
//! here because its reference is not the live SQLite file — and since
//! step 62 there is a column in it that `sweep-pg` cannot reach either:
//! `vcs_sessions.author` was mirrored for `all_sessions_view`, which has
//! no command above it, so no invocation drives the column and the
//! cross-backend sweep agrees about it by never asking. Recorded here
//! because this file is where the gap in schema coverage belongs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use templedb_db::{SqliteStore, Store, Value};

/// The crates directory, relative to this test target's manifest.
const CRATES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");

/// Tables this port owns rather than reproduces.
///
/// An exemption list is the part of this file most likely to rot, so it
/// is two entries and each one names why it cannot be checked against a
/// live table.
///
/// - `t` is the scratch table three `SqliteStore` unit tests create in
///   an in-memory database to prove the connection works. It is not a
///   reproduction of anything.
/// - `mirror_provenance` is the port's own, written into the mirrored
///   Postgres by `mirror.rs` to record which SQLite file a copy came
///   from and when. It has no live SQLite counterpart by design — the
///   authority it describes is the thing it is absent from.
const PORT_OWNED: &[&str] = &["t", "mirror_provenance"];

/// A `CREATE TABLE` found in the port's own source.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Declared {
    /// Path relative to `crates/`, for a failure message that names the
    /// file rather than the table alone — two schemas declare the same
    /// table names and a bare name would not say which drifted.
    file: String,
    table: String,
    columns: Vec<String>,
}

/// Pull every `CREATE TABLE` out of a blob of source text.
///
/// Deliberately textual. The schemas are Rust string literals, so there
/// is no way to get at them as data without moving all five into the
/// library and importing them — and that would check only the ones
/// somebody remembered to wire up, which is the failure this file is
/// about one level removed. A walk over the source finds the ones a
/// future step adds without being told.
fn declared_in(file: &str, text: &str) -> Vec<Declared> {
    let mut out = Vec::new();
    let lowered = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lowered[from..].find("create table") {
        let head = from + found + "create table".len();
        from = head;
        let rest = &text[head..];
        // `IF NOT EXISTS`, then the name, then the opening paren. A
        // `CREATE TABLE` with no paren before the next one is not a
        // table definition this file can read, and is skipped rather
        // than guessed at.
        let Some(paren) = rest.find('(') else {
            continue;
        };
        let name = rest[..paren]
            .replace("IF NOT EXISTS", " ")
            .replace("if not exists", " ")
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_string();
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let body_start = paren + 1;
        let Some(body_len) = balanced(&rest[body_start..]) else {
            continue;
        };
        out.push(Declared {
            file: file.to_string(),
            table: name,
            columns: columns_of(&rest[body_start..body_start + body_len]),
        });
        from = head + body_start + body_len;
    }
    out
}

/// Length of the text up to the paren that closes the one just opened.
fn balanced(text: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Column names from the inside of a `CREATE TABLE (...)`.
///
/// Comments are stripped **before** the body is split on commas, which
/// is the one ordering in this function that matters: a `--` comment
/// holding a comma otherwise splits into two fragments and the second
/// one's first word is read as a column name. Writing it the other way
/// round reported `as`, `and`, `so` and `reproduced` as columns of
/// `testdb`'s schema.
fn columns_of(body: &str) -> Vec<String> {
    let uncommented: String = body
        .lines()
        .map(|line| match line.find("--") {
            Some(at) => &line[..at],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut items = Vec::new();
    let mut depth = 0usize;
    let mut current = String::new();
    for c in uncommented.chars() {
        match c {
            '(' => {
                depth += 1;
                current.push(c);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                current.push(c);
            }
            ',' if depth == 0 => items.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    items.push(current);

    items
        .iter()
        .filter_map(|item| {
            let item = item.trim();
            // A table constraint, not a column. `UNIQUE(a, b)` has no
            // space before its paren, so the first token is taken up to
            // the paren rather than by whitespace alone.
            let first = item
                .split(|c: char| c.is_whitespace() || c == '(')
                .find(|t| !t.is_empty())?;
            const CONSTRAINTS: &[&str] = &["primary", "foreign", "unique", "check", "constraint"];
            if CONSTRAINTS.contains(&first.to_ascii_lowercase().as_str()) {
                return None;
            }
            Some(first.trim_matches(|c| c == '"' || c == '\'').to_string())
        })
        .collect()
}

/// Every `.rs` file under `crates/`, `target/` excluded.
fn rust_sources() -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk(Path::new(CRATES), &mut out);
    out.sort();
    out
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// This file, which cannot be its own subject.
///
/// The `CREATE TABLE`s below are inputs to the parser — `sample`, `one`,
/// `two` — and are deliberately not reproductions of live tables, so a
/// walk that included them would report three findings about its own
/// fixtures on every run. Excluded by name rather than by adding the
/// names to [`PORT_OWNED`], which is for tables the port genuinely owns
/// and would otherwise become a list of two real entries and three
/// test-local ones.
const SELF: &str = "templedb-db/tests/schema_subset.rs";

/// Every table the port declares in its own source.
fn declared_everywhere() -> Vec<Declared> {
    let root = Path::new(CRATES);
    let mut out = Vec::new();
    for path in rust_sources() {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .to_string();
        if rel == SELF {
            continue;
        }
        out.extend(declared_in(&rel, &text));
    }
    out
}

/// The live table's columns, by `PRAGMA table_info`.
fn live_columns(store: &SqliteStore, table: &str) -> Option<BTreeSet<String>> {
    // The name is interpolated because SQLite does not bind parameters
    // in a PRAGMA. It is safe for the reason the caller is: every name
    // reaching here came out of this repository's own source and was
    // checked to be alphanumeric-or-underscore by `declared_in`.
    let sql = format!("PRAGMA table_info(\"{table}\")");
    let rows = store.query(&sql, &[] as &[Value]).ok()?;
    if rows.is_empty() {
        return None;
    }
    Some(
        rows.iter()
            .filter_map(|row| row.get_string(1).ok())
            .collect(),
    )
}

/// Open the live database, or explain why the test is being skipped.
///
/// Returns `None` rather than panicking when the file is absent, so that
/// this target behaves the same way on a machine with no TempleDB as the
/// `#[ignore]` makes it behave in the sandbox.
fn live() -> Option<SqliteStore> {
    let path = templedb_db::db_path().ok()?;
    if !path.exists() {
        eprintln!("no live database at {}; skipping", path.display());
        return None;
    }
    SqliteStore::open_ro(&path).ok()
}

/// The check: no hand-written schema names a column the live one lacks.
#[test]
#[ignore = "needs the live SQLite database as the reference schema"]
fn every_generated_table_is_a_subset_of_the_live_schema() {
    let Some(store) = live() else { return };
    let declared = declared_everywhere();
    assert!(
        !declared.is_empty(),
        "no CREATE TABLE found under {CRATES} — the walk is broken, not the schemas"
    );

    let mut missing_tables: Vec<String> = Vec::new();
    let mut missing_columns: Vec<String> = Vec::new();
    let mut compared_tables = 0usize;
    let mut compared_columns = 0usize;

    for decl in &declared {
        if PORT_OWNED.contains(&decl.table.as_str()) {
            continue;
        }
        let Some(live_cols) = live_columns(&store, &decl.table) else {
            missing_tables.push(format!("{}: {}", decl.file, decl.table));
            continue;
        };
        compared_tables += 1;
        for column in &decl.columns {
            compared_columns += 1;
            if !live_cols.contains(column) {
                missing_columns.push(format!("{}: {}.{column}", decl.file, decl.table));
            }
        }
    }

    // Printed rather than written down. `just schema-check` passes
    // `--nocapture` so the recipe reports the size of what it compared,
    // on this README's rule that a figure a check emits cannot be stale
    // while a figure in prose about one decays at the rate of the tree.
    // It also distinguishes the two ways this test can be green: a run
    // that compared 60 tables and a run that compared none both pass the
    // assertions below, and only one of them is a check.
    let files: BTreeSet<&str> = declared.iter().map(|d| d.file.as_str()).collect();
    eprintln!(
        "schema subset: {compared_tables} declarations across {} files, \
         {compared_columns} columns, against PRAGMA table_info",
        files.len()
    );

    assert!(
        missing_tables.is_empty(),
        "these tables are declared here and absent from the live database:\n  {}\n\
         Either the table is this port's own — add it to PORT_OWNED with a reason \
         — or the declaration names a table upstream does not have.",
        missing_tables.join("\n  ")
    );
    assert!(
        missing_columns.is_empty(),
        "these columns are declared here and absent from the live table:\n  {}\n\
         A generated oracle database with a column upstream lacks measures a program \
         upstream does not have, and blames this port when the two disagree.",
        missing_columns.join("\n  ")
    );
}

/// The walk finds every file that holds a schema, so the check cannot
/// pass vacuously.
///
/// Named individually rather than counted. A count would survive the
/// case this exists to catch — a schema renamed or moved such that the
/// walk stops seeing it — by the next step adding another and restoring
/// the total. The module doc's own count is the demonstration: it sat at
/// "five" through two additions, and a test asserting a total would have
/// gone green across both.
///
/// The list is the part that rots instead, so it is a list of **files**
/// and not of schema constants: a constant renamed inside a file this
/// walk already reaches is not the failure mode here, and a file nobody
/// added is.
#[test]
fn the_walk_finds_every_schema_the_port_declares() {
    let declared = declared_everywhere();
    let by_file: BTreeMap<&str, usize> = declared.iter().fold(BTreeMap::new(), |mut acc, decl| {
        *acc.entry(decl.file.as_str()).or_default() += 1;
        acc
    });

    for expected in [
        "templedb-db/src/testdb.rs",
        "templedb-db/tests/tree_parity.rs",
        // Step 60's and step 62's oracles, added 2026-12-05 when the
        // module doc above was recounted. Both had been walked since
        // the day they landed and neither was named here, which is the
        // same omission the doc records and the reason this list is now
        // the thing that fails rather than the sentence.
        "templedb-cli/tests/staged_parity.rs",
        "templedb-db/tests/status_parity.rs",
        // Step 66's conflict-gate oracle, added the day it landed
        // rather than two steps later, which is the correction the two
        // entries above record. It is also the first file in this list
        // whose schema was *grown* by this check's own subject: its
        // `no-branch` arm needs `vcs_branches.created_at`, which
        // `tree_parity.rs`'s `CONF_SCHEMA` does not declare, because
        // upstream reaches that column only when `get_active_branch`
        // returns nothing.
        "templedb-cli/tests/gate_parity.rs",
        // Step 88's checkout-resolution oracle, added the day it landed.
        // Its `checkouts` declaration is the one in this list that has
        // to be a subset in *both* directions at once: nine columns
        // because upstream's `resolve` selects nine and a missing one is
        // the `OperationalError` cascade this file's header warns about,
        // and two of those nine relaxed from the live `NOT NULL` because
        // its subject is a NULL the live table cannot store.
        "templedb-db/tests/checkout_parity.rs",
        "templedb-cli/tests/search_parity.rs",
        "templedb-cli/tests/reads_parity.rs",
        "templedb-cli/tests/front_door.rs",
    ] {
        assert!(
            by_file.contains_key(expected),
            "no CREATE TABLE found in {expected}; found: {:?}",
            by_file.keys()
        );
    }

    // `tree_parity.rs` holds five schemas and they share table names, so
    // the floor is the count of tables rather than of schemas. Five
    // schemas declaring at least `projects` and `vcs_sessions` each is
    // the weakest claim that still fails if one stops being found. The
    // floor stays at 8 rather than rising with `WS_SCHEMA`, for this
    // test's own stated reason: a floor raised to the current total
    // becomes a census, and a census passes as soon as the next schema
    // lands.
    let in_tree_parity = by_file["templedb-db/tests/tree_parity.rs"];
    assert!(
        in_tree_parity >= 8,
        "{in_tree_parity} tables found in tree_parity.rs, too few for its five schemas"
    );
}

/// A table constraint is not a column.
#[test]
fn table_constraints_are_not_read_as_columns() {
    let found = declared_in(
        "x.rs",
        "CREATE TABLE sample (\n\
         \x20   id INTEGER PRIMARY KEY,\n\
         \x20   project_id INTEGER NOT NULL,\n\
         \x20   file_path TEXT NOT NULL,\n\
         \x20   UNIQUE(project_id, file_path),\n\
         \x20   PRIMARY KEY (id),\n\
         \x20   FOREIGN KEY (project_id) REFERENCES projects(id),\n\
         \x20   CHECK (id > 0));",
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].table, "sample");
    assert_eq!(found[0].columns, ["id", "project_id", "file_path"]);
}

/// Comments are stripped before the body is split on commas.
///
/// The regression is the one the real parser hit first: the comment here
/// holds a comma, so splitting first leaves `and updated_at too` as an
/// item whose first word reads as a column named `and`.
#[test]
fn a_comment_holding_a_comma_does_not_invent_a_column() {
    let found = declared_in(
        "x.rs",
        "CREATE TABLE sample (\n\
         \x20   id INTEGER PRIMARY KEY, -- the id, and updated_at too\n\
         \x20   slug TEXT);",
    );
    assert_eq!(found[0].columns, ["id", "slug"]);
}

/// A default holding a paren does not end the table body early.
#[test]
fn a_parenthesised_default_does_not_truncate_the_table() {
    let found = declared_in(
        "x.rs",
        "CREATE TABLE sample (\n\
         \x20   id INTEGER PRIMARY KEY,\n\
         \x20   created_at TEXT NOT NULL DEFAULT (datetime('now')),\n\
         \x20   slug TEXT);",
    );
    assert_eq!(found[0].columns, ["id", "created_at", "slug"]);
}

/// Two schemas in one file are both found, and the second is not eaten.
///
/// `tree_parity.rs` holds four, and an earlier draft of `declared_in`
/// resumed scanning from the wrong offset and found only the first in
/// each file — which would have made the check pass while reading one
/// schema of four.
#[test]
fn every_schema_in_a_file_is_found_not_just_the_first() {
    let found = declared_in(
        "x.rs",
        "const A: &str = \"CREATE TABLE one (id INTEGER, slug TEXT);\";\n\
         const B: &str = \"CREATE TABLE two (id INTEGER, name TEXT);\";\n",
    );
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].table, "one");
    assert_eq!(found[1].table, "two");
    assert_eq!(found[1].columns, ["id", "name"]);
}
