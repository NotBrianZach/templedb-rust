//! What `search -p` selects, through both shipping binaries on one
//! generated database.
//!
//! `search content` is in the sweep's EXPECTED list because its layout
//! and its matching rule differ from Python's on purpose, and that
//! tolerates every other difference in the command as well. For a month
//! it hid that `-p` went through the fuzzy resolver here and never does
//! upstream. So this target reads past the layout: it compares the exit
//! code and *which projects* the hits came from, on a word both matching
//! rules find. `search files` prints the same bytes on both sides and is
//! compared that way.
//!
//! Which projects each value selects is written in the table and
//! asserted of both sides, so two binaries that agree about nothing
//! fail here.
//!
//! `#[ignore]`d because it needs the installed `templedb` on PATH. Run
//! by `just search-oracle`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The port's binary, as cargo just built it.
const RS: &str = env!("CARGO_BIN_EXE_templedb-rs");

/// The live shapes of what the two searches read. `vcs_branches` is
/// here only because `projects` references it.
const SCHEMA: &str = "
CREATE TABLE vcs_branches (id INTEGER PRIMARY KEY);
CREATE TABLE projects (
    id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT,
    repo_url TEXT, git_branch TEXT, git_ref TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    active_branch_id INTEGER REFERENCES vcs_branches(id));
CREATE TABLE file_types (
    id INTEGER PRIMARY KEY, type_name TEXT NOT NULL UNIQUE,
    category TEXT NOT NULL, description TEXT);
CREATE TABLE project_files (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    file_type_id INTEGER NOT NULL REFERENCES file_types(id),
    file_path TEXT NOT NULL, file_name TEXT NOT NULL, component_name TEXT,
    description TEXT, purpose TEXT, owner TEXT, status TEXT DEFAULT 'active',
    last_modified TEXT, lines_of_code INTEGER, complexity_score REAL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(project_id, file_path));
CREATE TABLE content_blobs (
    hash_sha256 TEXT PRIMARY KEY, content_text TEXT, content_blob BLOB,
    content_type TEXT NOT NULL, encoding TEXT DEFAULT 'utf-8',
    file_size_bytes INTEGER NOT NULL);
CREATE TABLE file_contents (
    id INTEGER PRIMARY KEY,
    file_id INTEGER NOT NULL REFERENCES project_files(id) ON DELETE CASCADE,
    content_hash TEXT NOT NULL REFERENCES content_blobs(hash_sha256) ON DELETE RESTRICT,
    file_size_bytes INTEGER NOT NULL, line_count INTEGER,
    is_current BOOLEAN DEFAULT 1, UNIQUE(file_id, is_current));
CREATE VIRTUAL TABLE file_contents_fts USING fts5(
    file_path UNINDEXED, content_text,
    tokenize='porter unicode61 remove_diacritics 1');
CREATE VIEW files_with_types_view AS
SELECT pf.id, pf.project_id, p.slug AS project_slug, pf.file_path,
       pf.file_name, pf.component_name, ft.type_name,
       ft.category AS file_category, pf.description, pf.purpose, pf.owner,
       pf.status, pf.last_modified, pf.lines_of_code, pf.complexity_score,
       pf.created_at, pf.updated_at
  FROM project_files pf
  JOIN file_types ft ON pf.file_type_id = ft.id
  JOIN projects p ON pf.project_id = p.id;
INSERT INTO file_types (id, type_name, category) VALUES (1, 'markdown', 'docs');
";

/// `(slug, name)`, ids from 1. Each project owns one `README.md` holding
/// the word `needle` and its own slug.
///
/// `alpha` is a prefix of `alpha-two`, so a fragment of it is ambiguous
/// to the resolver where one of `beta` is not. `7` is a slug that reads
/// as an id, and no project's id.
const PROJECTS: &[(&str, &str)] = &[
    ("alpha", "Alpha Project"),
    ("alpha-two", "second"),
    ("beta", "third"),
    ("7", "fourth"),
];

const EVERY: &[&str] = &["alpha", "alpha-two", "beta", "7"];

/// `-p`'s value, the projects it selects, and what the value is.
type Case = (Option<&'static str>, &'static [&'static str], &'static str);

const CASES: &[Case] = &[
    (None, EVERY, "no -p"),
    (Some("beta"), &["beta"], "an exact slug"),
    (Some("alpha"), &["alpha"], "a slug that prefixes another"),
    (Some("7"), &["7"], "a slug that reads as an id"),
    (Some(""), EVERY, "empty is falsy upstream, so no filter"),
    (Some("bet"), &[], "a fragment one project matches"),
    (Some("alph"), &[], "a fragment two projects match"),
    (Some("bta"), &[], "a typo"),
    (Some("BETA"), &[], "the slug in another case"),
    (Some("Alpha Project"), &[], "a name"),
    (Some("3"), &[], "a project's id"),
    (Some("b%"), &[], "a LIKE pattern"),
    (Some(" beta"), &[], "a leading space"),
    (Some("no-such-project"), &[], "nothing like any project"),
];

fn fixture() -> String {
    let mut sql = SCHEMA.to_string();
    for (i, (slug, name)) in PROJECTS.iter().enumerate() {
        let id = i + 1;
        let text = format!("needle in {slug}");
        let hash = templedb_db::content_hash(&text);
        let len = text.len();
        sql.push_str(&format!(
            "INSERT INTO projects (id, slug, name) VALUES ({id}, '{slug}', '{name}');
             INSERT INTO project_files
               (id, project_id, file_type_id, file_path, file_name, lines_of_code)
               VALUES ({id}, {id}, 1, 'README.md', 'README.md', 1);
             INSERT INTO content_blobs (hash_sha256, content_text, content_type, file_size_bytes)
               VALUES ('{hash}', '{text}', 'text', {len});
             INSERT INTO file_contents (file_id, content_hash, file_size_bytes, line_count)
               VALUES ({id}, '{hash}', {len}, 1);
             INSERT INTO file_contents_fts (rowid, file_path, content_text)
               VALUES ({id}, 'README.md', '{text}');\n"
        ));
    }
    sql
}

/// The interpreter the installed launcher `exec`s, to build the fixture
/// with the SQLite the reference reads it with.
fn reference_python() -> String {
    let which = Command::new("sh")
        .args(["-c", "command -v templedb"])
        .output()
        .expect("sh must be available");
    assert!(
        which.status.success(),
        "the Python `templedb` must be on PATH: it is the reference"
    );
    let launcher = String::from_utf8(which.stdout).unwrap().trim().to_string();
    let script = std::fs::read_to_string(&launcher)
        .unwrap_or_else(|e| panic!("cannot read the templedb launcher at {launcher}: {e}"));
    script
        .lines()
        .find_map(|l| Some(l.strip_prefix("exec \"")?.split_once('"')?.0.to_string()))
        .unwrap_or_else(|| panic!("no `exec \"<interpreter>\"` line in {launcher}"))
}

fn materialise(python: &str, path: &Path, sql: &str) {
    let mut child = Command::new(python)
        .arg("-c")
        .arg(
            "import sqlite3, sys\n\
             c = sqlite3.connect(sys.argv[1])\n\
             c.executescript(sys.stdin.read())\n\
             c.commit()",
        )
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {python} to build the fixture: {e}"));
    child
        .stdin
        .take()
        .unwrap()
        .write_all(sql.as_bytes())
        .unwrap();
    assert!(
        child.wait().unwrap().success(),
        "building the fixture failed"
    );
}

/// `(exit code, stdout, stderr)` of `<bin> search <form> <pattern> [-p]`.
///
/// `TEMPLEDB_URL` is cleared because the port prefers it to
/// `TEMPLEDB_PATH`, and the session variables because upstream's startup
/// reads them.
fn run(
    bin: &str,
    db: &Path,
    form: [&str; 2],
    project: Option<&str>,
) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(bin);
    cmd.arg("search").args(form);
    if let Some(p) = project {
        cmd.args(["-p", p]);
    }
    let out = cmd
        .env("TEMPLEDB_PATH", db)
        .env_remove("TEMPLEDB_URL")
        .env_remove("TEMPLEDB_SESSION_ID")
        .env_remove("TEMPLEDB_SESSION")
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {bin}: {e}"));
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The projects `search content` printed a hit for, in [`PROJECTS`]'
/// order. Both layouts start a hit's line with its slug and path.
fn projects_hit(stdout: &str) -> Vec<&'static str> {
    PROJECTS
        .iter()
        .map(|(slug, _)| *slug)
        .filter(|slug| {
            stdout.lines().any(|line| {
                let mut words = line.split_whitespace();
                words.next() == Some(slug) && words.next() == Some("README.md")
            })
        })
        .collect()
}

/// One share of the table over databases of its own, and what disagreed.
fn compare(root: &Path, python: &str, sql: &str, cases: &[Case]) -> Vec<String> {
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(root).expect("the scratch root");
    // One file per side: upstream's connect writes cr-sqlite's tables
    // into whatever it opens.
    let (py_db, rs_db) = (root.join("py.sqlite"), root.join("rs.sqlite"));
    materialise(python, &py_db, sql);
    materialise(python, &rs_db, sql);

    let mut failures = Vec::new();
    for (project, expected, about) in cases {
        let content = ["content", "needle"];
        let py = run("templedb", &py_db, content, *project);
        let rs = run(RS, &rs_db, content, *project);
        for (side, (code, out, err)) in [("python", &py), ("port", &rs)] {
            let hit = projects_hit(out);
            if *code != Some(0) || hit != *expected {
                failures.push(format!(
                    "content -p {project:?} ({about}), {side}: exit {code:?}, hits {hit:?}, \
                     expected exit 0 and {expected:?}\n{err}"
                ));
            }
        }

        let files = ["files", "README"];
        let py = run("templedb", &py_db, files, *project);
        let rs = run(RS, &rs_db, files, *project);
        // The reference against the table, so that agreeing is not enough.
        let listed = py.1.lines().filter(|l| l.contains("README.md")).count();
        if py.0 != Some(0) || listed != expected.len() {
            failures.push(format!(
                "files -p {project:?} ({about}), python: exit {:?}, {listed} listed, \
                 expected {}\n{}",
                py.0,
                expected.len(),
                py.2
            ));
        }
        if (py.0, &py.1) != (rs.0, &rs.1) {
            failures.push(format!(
                "files -p {project:?} ({about}): exit {:?} and {:?}\n--- python\n{}--- port\n{}",
                py.0, rs.0, py.1, rs.1
            ));
        }
    }
    let _ = std::fs::remove_dir_all(root);
    failures
}

/// Four threads, because nearly all of the time is upstream starting up.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn search_selects_the_projects_python_selects() {
    let (python, sql) = (reference_python(), fixture());
    let root: PathBuf =
        std::env::temp_dir().join(format!("tdb-search-parity-{}", std::process::id()));
    let failures: Vec<String> = std::thread::scope(|s| {
        let shares: Vec<_> = CASES
            .chunks(CASES.len().div_ceil(4))
            .enumerate()
            .map(|(i, share)| {
                let (root, python, sql) = (root.join(i.to_string()), &python, &sql);
                s.spawn(move || compare(&root, python, sql, share))
            })
            .collect();
        shares
            .into_iter()
            .flat_map(|t| t.join().expect("a comparing thread panicked"))
            .collect()
    });
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        failures.is_empty(),
        "{} disagreements:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
    eprintln!(
        "search: {} values of -p through both forms and both binaries",
        CASES.len()
    );
}
