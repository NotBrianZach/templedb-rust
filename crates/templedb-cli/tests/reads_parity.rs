//! The simple reads through both shipping binaries, on one generated
//! database, with the session an agent has and without one.
//!
//! The sweep runs these commands on live data. This holds what a sweep
//! row cannot: an empty argument, and rows the live database lacks or may
//! stop having. Stdout and exit status are compared, and Python's status
//! is written beside each case, so two crashes cannot agree.
//!
//! `#[ignore]`d because it needs the installed `templedb` on PATH. Run
//! by `just reads-oracle`.

use std::path::Path;
use std::process::{Command, Stdio};

/// The port's binary, as cargo just built it.
const RS: &str = env!("CARGO_BIN_EXE_templedb-rs");

const SCHEMA: &str = "
CREATE TABLE projects (
    id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT,
    repo_url TEXT, git_branch TEXT, git_ref TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    active_branch_id INTEGER);
CREATE TABLE project_files (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL,
    file_type_id INTEGER NOT NULL, file_path TEXT NOT NULL,
    file_name TEXT NOT NULL, status TEXT DEFAULT 'active',
    lines_of_code INTEGER, edit_mode TEXT, UNIQUE(project_id, file_path));
CREATE TABLE content_blobs (
    hash_sha256 TEXT PRIMARY KEY, content_text TEXT, content_blob BLOB,
    content_type TEXT NOT NULL, encoding TEXT DEFAULT 'utf-8',
    file_size_bytes INTEGER NOT NULL,
    storage_location TEXT DEFAULT 'inline', external_path TEXT,
    compression TEXT);
CREATE TABLE file_contents (
    id INTEGER PRIMARY KEY, file_id INTEGER NOT NULL,
    content_hash TEXT NOT NULL, file_size_bytes INTEGER NOT NULL,
    line_count INTEGER, is_current BOOLEAN DEFAULT 1,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    version INTEGER DEFAULT 1);
CREATE TABLE vcs_branches (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL,
    branch_name TEXT NOT NULL, is_default BOOLEAN DEFAULT 0,
    is_protected BOOLEAN DEFAULT 0, head_commit_id INTEGER);
CREATE TABLE vcs_commits (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL,
    branch_id INTEGER NOT NULL, commit_hash TEXT NOT NULL,
    author TEXT NOT NULL, commit_message TEXT NOT NULL,
    commit_timestamp TEXT NOT NULL DEFAULT (datetime('now')),
    session_id INTEGER);
CREATE TABLE vcs_commit_parents (
    commit_id INTEGER NOT NULL, parent_commit_id INTEGER NOT NULL,
    parent_order INTEGER NOT NULL DEFAULT 0);
CREATE TABLE vcs_file_states (
    id INTEGER PRIMARY KEY, commit_id INTEGER NOT NULL,
    file_id INTEGER NOT NULL, change_type TEXT NOT NULL,
    content_hash TEXT, file_size INTEGER, line_count INTEGER);
CREATE TABLE edit_intents (
    id INTEGER PRIMARY KEY, session_id INTEGER, project_id INTEGER NOT NULL,
    file_path TEXT NOT NULL, base_revision TEXT NOT NULL DEFAULT 'current',
    new_content_hash TEXT NOT NULL, author TEXT, description TEXT,
    status TEXT NOT NULL DEFAULT 'proposed',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    applied_at TEXT, cancelled_at TEXT);
CREATE TABLE invariant_checks (
    id INTEGER PRIMARY KEY, check_name TEXT NOT NULL,
    ran_at TEXT NOT NULL DEFAULT (datetime('now')), duration_ms INTEGER,
    status TEXT NOT NULL DEFAULT 'ok',
    issue_count INTEGER NOT NULL DEFAULT 0, sample_issues_json TEXT);
CREATE VIEW source_snapshots AS
SELECT p.slug AS project_slug, pf.file_path AS file_path,
       'current' AS revision, fc.content_hash AS content_hash,
       cb.content_text AS content_text, cb.content_blob AS content_blob,
       cb.content_type AS content_type, fc.file_size_bytes AS file_size_bytes,
       fc.line_count AS line_count, fc.updated_at AS observed_at,
       'git' AS source_authority
  FROM file_contents fc
  JOIN project_files pf ON pf.id = fc.file_id
  JOIN projects p ON p.id = pf.project_id
  JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
 WHERE fc.is_current = 1 AND pf.status = 'active'
 UNION ALL
SELECT p.slug, pf.file_path, c.commit_hash, vfs.content_hash,
       cb.content_text, cb.content_blob, cb.content_type, vfs.file_size,
       vfs.line_count, c.commit_timestamp, 'git'
  FROM vcs_file_states vfs
  JOIN vcs_commits c ON c.id = vfs.commit_id
  JOIN project_files pf ON pf.id = vfs.file_id
  JOIN projects p ON p.id = pf.project_id
  LEFT JOIN content_blobs cb ON cb.hash_sha256 = vfs.content_hash;
";

/// `alpha` has a NULL `repo_url` and `git_branch`, `empty` no files, and
/// `gone` only a deleted one. Nothing is stored twice at one second,
/// where Python leaves the order open.
const ROWS: &str = "
INSERT INTO projects (id, slug, name, repo_url, git_branch, active_branch_id) VALUES
    (1, 'alpha', 'Alpha Project', NULL, NULL, 1),
    (2, 'empty', NULL, '/srv/empty', 'main', NULL),
    (3, 'gone', 'gone', '', '', NULL);
INSERT INTO content_blobs
    (hash_sha256, content_text, content_blob, content_type, file_size_bytes, storage_location, external_path) VALUES
    ('h-old', 'one' || char(10), NULL, 'text', 4, 'inline', NULL),
    ('h-new', 'one' || char(10) || 'two', NULL, 'text', 7, 'inline', NULL),
    ('h-svg', NULL, CAST('<svg/>' AS BLOB), 'binary', 6, 'inline', NULL),
    ('h-png', NULL, x'8950ff00', 'binary', 4, 'inline', NULL),
    ('h-out', NULL, NULL, 'binary', 9, 'external', '/nonexistent/h-out');
INSERT INTO project_files
    (id, project_id, file_type_id, file_path, file_name, status, lines_of_code, edit_mode) VALUES
    (1, 1, 1, 'src/Main.rs', 'Main.rs', 'active', 99, NULL),
    (2, 1, 1, 'src/logo.svg', 'logo.svg', 'active', 41, 'hot-reload'),
    (3, 1, 2, 'src/logo.png', 'logo.png', 'active', NULL, 'immutable'),
    (4, 1, 2, 'old/removed.rs', 'removed.rs', 'deleted', 5, NULL),
    (5, 1, 2, 'big.bin', 'big.bin', 'active', NULL, NULL),
    (6, 1, 2, 'never-stored', 'never-stored', 'active', 12, NULL),
    (7, 3, 1, 'x', 'x', 'deleted', 1, NULL);
INSERT INTO file_contents
    (file_id, content_hash, file_size_bytes, line_count, updated_at) VALUES
    (1, 'h-new', 7, 2, '2026-01-05 00:00:00'),
    (2, 'h-svg', 6, NULL, '2026-01-05 00:00:01'),
    (3, 'h-png', 4, NULL, '2026-01-05 00:00:02'),
    (4, 'h-old', 4, 1, '2026-01-05 00:00:03'),
    (5, 'h-out', 9, NULL, '2026-01-05 00:00:04');
INSERT INTO vcs_branches (id, project_id, branch_name, is_default, head_commit_id) VALUES
    (1, 1, 'work', 0, 4), (2, 1, 'main', 1, 1), (3, 1, 'bare', 0, NULL);
INSERT INTO vcs_commits
    (id, project_id, branch_id, commit_hash, author, commit_message, commit_timestamp) VALUES
    (1, 1, 2, 'AA11000000000000', 'a', 'first', '2026-01-01 00:00:00'),
    (2, 1, 2, 'aa22000000000000', 'b', 'second', '2026-01-02 00:00:00'),
    (3, 1, 1, 'BB33000000000000', 'c', 'other side', '2026-01-03 00:00:00'),
    (4, 1, 1, 'CC44000000000000', 'd', 'a merge' || char(10) || 'of two', '2026-01-04 00:00:00');
INSERT INTO vcs_commit_parents (commit_id, parent_commit_id, parent_order) VALUES
    (2, 1, 0), (3, 1, 0), (4, 3, 1), (4, 2, 0);
INSERT INTO vcs_file_states
    (commit_id, file_id, change_type, content_hash, file_size, line_count) VALUES
    (1, 1, 'added', 'h-old', 4, 1), (1, 4, 'added', 'h-old', 4, 1),
    (2, 1, 'modified', 'h-new', 7, 2), (2, 4, 'deleted', NULL, NULL, NULL),
    (2, 3, 'added', 'h-png', 4, NULL), (3, 1, 'modified', 'h-lost', 3, 1),
    (4, 1, 'modified', 'h-old', 4, 1), (4, 2, 'odd', 'h-svg', 6, 0);
INSERT INTO edit_intents
    (id, session_id, project_id, file_path, new_content_hash, description, status, created_at, applied_at) VALUES
    (1, 0, 1, 'a', 'h-new', NULL, 'proposed', '2026-01-01 00:00:00', NULL),
    (2, 7, 1, 'b', 'h-new', 'why', 'applied', '2026-01-02 00:00:00', '2026-01-09 00:00:00'),
    (3, 7, 2, 'c', 'h-new', '', 'proposed', '2026-01-03 00:00:00', NULL);
INSERT INTO invariant_checks (id, check_name, ran_at, status, issue_count) VALUES
    (1, 'one', '2026-01-01 00:00:00', 'ok', 0),
    (2, 'two', '2026-01-01 00:00:00', 'violated', 3),
    (3, 'one', '2026-01-02 00:00:00', 'error', 0);
";

/// The arguments, and the status Python leaves with.
const CASES: &[(&[&str], i32)] = &[
    (&["file", "cat", "alpha", "src/Main.rs"], 0),
    (&["file", "cat", "alpha", "MAIN"], 0),
    (&["file", "cat", "alpha", "removed"], 0),
    (&["file", "cat", "alpha", "logo.svg"], 0),
    (&["file", "cat", "alpha", "logo"], 1),
    (&["file", "cat", "alpha", "logo.png"], 1),
    (&["file", "cat", "alpha", "big.bin"], 1),
    (&["file", "cat", "alpha", "never-stored"], 1),
    (&["file", "cat", "alpha", ""], 1),
    (&["file", "cat", "empty", "x"], 1),
    (&["file", "ls", "alpha", "-l"], 0),
    (&["file", "ls", "alpha", "src/"], 0),
    (&["file", "ls", "alpha", "SRC/"], 0),
    (
        &["file", "ls", "alpha", "", "--edit-mode", "non-immutable"],
        0,
    ),
    (&["file", "ls", "empty"], 0),
    (&["file", "ls", "gone", "x"], 0),
    (&["file", "ls", "nothing-like-it"], 1),
    (
        &["source", "snapshot", "alpha", "src/Main.rs", "--rev", ""],
        0,
    ),
    (
        &["source", "snapshot", "alpha", "src/Main.rs", "--rev", "aa"],
        0,
    ),
    (
        &[
            "source",
            "snapshot",
            "alpha",
            "src/Main.rs",
            "--rev",
            "BB33",
        ],
        1,
    ),
    (&["source", "snapshot", "alpha", "src/logo.png"], 0),
    (&["source", "snapshot", "alpha", "big.bin"], 1),
    (&["source", "snapshot", "alpha", "old/removed.rs"], 2),
    (
        &[
            "source",
            "snapshot",
            "alpha",
            "old/removed.rs",
            "--rev",
            "aa22",
            "--meta",
        ],
        0,
    ),
    (&["source", "revisions", "alpha", "old/removed.rs"], 0),
    (&["vcs", "show", "alpha", "AA"], 0),
    (&["vcs", "show", "alpha", "aa22", "--no-color"], 0),
    (&["vcs", "show", "alpha", "bb33"], 0),
    (&["vcs", "show", "alpha", "cc44"], 0),
    (&["vcs", "show", "alpha", "%"], 1),
    (&["vcs", "branch", "alpha"], 0),
    (&["vcs", "branch", "empty"], 0),
    (&["project", "show", "alpha"], 0),
    (&["project", "show", "empty"], 0),
    (&["project", "show", "gone"], 0),
    (&["project", "show", "alph"], 1),
    (&["intent", "list"], 0),
    (&["intent", "list", "-s", "0", "--all-statuses"], 0),
    (&["intent", "list", "-s", "7", "-p", ""], 0),
    (&["intent", "list", "--all-statuses", "--limit", "-1"], 0),
    (&["doctor", "history", "--check", ""], 0),
    (&["doctor", "history", "--check", "one", "--limit", "-1"], 0),
    (&["doctor", "history", "--violated-only", "--limit", "1"], 0),
];

const SESSIONS: [Option<&str>; 2] = [None, Some("an-agent")];

fn run(
    bin: &str,
    db: &Path,
    args: &[&str],
    session: Option<&str>,
) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(bin);
    for name in ["TEMPLEDB_URL", "TEMPLEDB_SESSION_ID", "TEMPLEDB_SESSION"] {
        cmd.env_remove(name);
    }
    let out = cmd
        .args(args)
        .env("TEMPLEDB_PATH", db)
        .envs(session.map(|s| ("TEMPLEDB_SESSION", s)))
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {bin}: {e}"));
    let text = |bytes: &[u8]| {
        // A PNG through a lossy conversion could agree by accident.
        String::from_utf8(bytes.to_vec()).unwrap_or_else(|_| format!("{bytes:?}"))
    };
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

/// Four threads, because nearly all of the time is Python starting.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn the_simple_reads_answer_as_python_does() {
    let root = std::env::temp_dir().join(format!("tdb-reads-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let runs: Vec<_> = SESSIONS
        .into_iter()
        .flat_map(|s| CASES.iter().map(move |(args, status)| (s, *args, *status)))
        .collect();
    let compare = |lane: usize, share: &[(Option<&str>, &[&str], i32)]| {
        let dir = root.join(lane.to_string());
        std::fs::create_dir_all(&dir).expect("the scratch root");
        // Python writes to whatever it opens, so each side has its own.
        let [py_db, rs_db] = ["py.sqlite", "rs.sqlite"].map(|name| {
            let path = dir.join(name);
            let db = rusqlite::Connection::open(&path).expect("a new database");
            db.execute_batch(SCHEMA).expect("the schema");
            db.execute_batch(ROWS).expect("the rows");
            path
        });
        let mut wrong = Vec::new();
        for (session, args, status) in share {
            let py = run("templedb", &py_db, args, *session);
            let rs = run(RS, &rs_db, args, *session);
            if py.0 != Some(*status) || (py.0, &py.1) != (rs.0, &rs.1) {
                wrong.push(format!(
                    "{args:?}, session {session:?}: expected {status}\n\
                     --- python {:?}\n{}{}--- port {:?}\n{}{}",
                    py.0, py.1, py.2, rs.0, rs.1, rs.2
                ));
            }
        }
        wrong
    };
    let wrong: Vec<String> = std::thread::scope(|s| {
        let compare = &compare;
        let lanes: Vec<_> = runs
            .chunks(runs.len().div_ceil(4))
            .enumerate()
            .map(|(lane, share)| s.spawn(move || compare(lane, share)))
            .collect();
        lanes
            .into_iter()
            .flat_map(|l| l.join().expect("a lane panicked"))
            .collect()
    });
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        wrong.is_empty(),
        "{} disagree:\n\n{}",
        wrong.len(),
        wrong.join("\n\n")
    );
    eprintln!("reads: {} runs, two binaries each", runs.len());
}

/// What `vcs status` reads beyond [`SCHEMA`].
const STATUS_SCHEMA: &str = "
CREATE TABLE file_types (id INTEGER PRIMARY KEY, type_name TEXT NOT NULL UNIQUE);
CREATE TABLE checkouts (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL,
    checkout_path TEXT NOT NULL, branch_name TEXT,
    checkout_at TEXT NOT NULL DEFAULT (datetime('now')), last_sync_at TEXT,
    is_active BOOLEAN DEFAULT 1, kind TEXT, session_id INTEGER);
CREATE TABLE edit_sessions (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL UNIQUE,
    started_at TEXT NOT NULL DEFAULT (datetime('now')), hostname TEXT,
    pid INTEGER, reason TEXT);
CREATE TABLE vcs_sessions (
    id INTEGER PRIMARY KEY, name TEXT, author TEXT NOT NULL,
    host TEXT NOT NULL, pid INTEGER,
    started_at TEXT NOT NULL DEFAULT (datetime('now')), ended_at TEXT);
CREATE TABLE vcs_working_state (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL,
    branch_id INTEGER NOT NULL, file_id INTEGER NOT NULL, content_hash TEXT,
    state TEXT NOT NULL DEFAULT 'unmodified',
    last_modified TEXT NOT NULL DEFAULT (datetime('now')),
    staged_by_session_id INTEGER, UNIQUE(project_id, branch_id, file_id));
CREATE TABLE vcs_merges (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL,
    source_branch TEXT NOT NULL, target_branch TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'in_progress', author TEXT,
    conflict_count INTEGER NOT NULL DEFAULT 0,
    auto_merged_count INTEGER NOT NULL DEFAULT 0,
    started_at TEXT NOT NULL DEFAULT (datetime('now')));
ALTER TABLE content_blobs ADD COLUMN created_at TEXT;
ALTER TABLE project_files ADD COLUMN updated_at TEXT;
CREATE UNIQUE INDEX one_current ON file_contents(file_id, is_current);
";

/// Path, status, committed hash, current hash, stored state, stager.
type StoredFile<'a> = (&'a str, &'a str, &'a str, Option<&'a str>, &'a str, &'a str);

/// One of each thing a scan can find, in `alpha`. `clash` is the same but
/// for a file Python fails on, and `bare` has a tree and no branch. In
/// `cached` nothing on disk is newer than the stored scan.
fn status_rows(tree: &Path) -> String {
    let hash = |text: &str| {
        use sha2::Digest;
        let digest = sha2::Sha256::digest(text.as_bytes());
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").expect("the host's name");
    let mut sql = format!(
        "INSERT INTO file_types VALUES (1, 'text'), (2, 'unknown'), (3, 'markdown'), (4, 'python');
         INSERT INTO vcs_sessions (id, name, author, host, pid, ended_at) VALUES
            (7, 'an-agent', 'ann', '{host}', 1, NULL),
            (8, 'other', 'bob', 'elsewhere', 1, NULL),
            (9, NULL, 'ann', '{host}', 1, '2026-01-01 00:00:00');
         INSERT INTO content_blobs (hash_sha256, content_text, content_type, file_size_bytes, created_at)
            VALUES ('newer', 'x', 'text', 1, '2098-01-01 00:00:00');\n",
        host = host.trim(),
    );
    for text in ["same", "old", "stale"] {
        sql += &format!(
            "INSERT INTO content_blobs (hash_sha256, content_text, content_type, file_size_bytes, created_at)
             VALUES ('{}', '{text}', 'text', 5, '2026-01-01 00:00:00');\n",
            hash(text)
        );
    }
    let projects = [
        (1, "alpha", "2026-01-01 00:00:00"),
        (2, "clash", "2026-01-01 00:00:00"),
        (3, "bare", "2026-01-01 00:00:00"),
        (4, "cached", "2099-01-01 00:00:00"),
    ];
    for (p, slug, scanned) in projects {
        sql += &format!(
            "INSERT INTO projects (id, slug, name) VALUES ({p}, '{slug}', '{slug}');
             INSERT INTO checkouts (project_id, checkout_path, kind, session_id) VALUES
                ({p}, '{0}/{slug}/canonical', 'canonical', NULL), ({p}, '{0}/{slug}/edit', 'edit', 7);\n",
            tree.display()
        );
        if slug == "bare" {
            continue;
        }
        sql += &format!(
            "INSERT INTO vcs_branches (id, project_id, branch_name, is_default) VALUES ({p}, {p}, 'main', 1);
             INSERT INTO vcs_commits (id, project_id, branch_id, commit_hash, author, commit_message, session_id)
                VALUES ({p}, {p}, {p}, 'C{p}', 'ann', 'm', 7);
             INSERT INTO vcs_merges (project_id, source_branch, target_branch, author, conflict_count, started_at)
                VALUES ({p}, 'f\u{e9}at', 'main', NULL, 2, '2026-01-05 10:00:00');\n"
        );
        let (same, old) = (hash("same"), hash("old"));
        let files: [StoredFile; 9] = [
            (
                "same.md",
                "active",
                &same,
                Some(&same),
                "unmodified",
                "NULL",
            ),
            (
                "changed.md",
                "active",
                &old,
                Some(&old),
                "unmodified",
                "NULL",
            ),
            (
                "stale.md",
                "active",
                "newer",
                Some("newer"),
                "modified",
                "NULL",
            ),
            ("gone.md", "active", &old, Some(&old), "unmodified", "NULL"),
            ("mine.md", "active", &old, Some(&old), "modified", "7"),
            ("theirs.md", "active", &old, Some(&old), "added", "9"),
            ("marked.md", "active", &old, Some(&old), "conflict", "8"),
            ("debris.md", "deleted", &same, None, "deleted", "9"),
            (
                "back.md",
                "deleted",
                &old,
                (slug == "clash").then_some(old.as_str()),
                "deleted",
                "NULL",
            ),
        ];
        for (n, (path, status, committed, current, state, stager)) in files.iter().enumerate() {
            let id = p * 100 + n;
            sql += &format!(
                "INSERT INTO project_files (id, project_id, file_type_id, file_path, file_name, status)
                    VALUES ({id}, {p}, 3, '{path}', '{path}', '{status}');
                 INSERT INTO vcs_file_states (commit_id, file_id, change_type, content_hash)
                    VALUES ({p}, {id}, 'added', '{committed}');
                 INSERT INTO vcs_working_state
                    (project_id, branch_id, file_id, content_hash, state, last_modified, staged_by_session_id)
                    VALUES ({p}, {p}, {id}, '{committed}', '{state}', '{scanned}', {stager});\n"
            );
            if let Some(current) = current {
                sql += &format!(
                    "INSERT INTO file_contents (file_id, content_hash, file_size_bytes)
                        VALUES ({id}, '{current}', 4);\n"
                );
            }
        }
    }
    sql
}

/// The edit tree has one of everything, and the canonical one two files.
fn status_trees(tree: &Path) {
    for slug in ["alpha", "clash", "bare", "cached"] {
        for (dir, files) in [
            (
                "canonical",
                &[("same.md", "same"), ("changed.md", "old")][..],
            ),
            (
                "edit",
                &[
                    ("same.md", "same"),
                    ("changed.md", "edited"),
                    ("stale.md", "stale"),
                    ("mine.md", "edited"),
                    ("theirs.md", "edited"),
                    ("marked.md", "edited"),
                    ("debris.md", "same"),
                    ("back.md", "back again"),
                    ("sub/new \u{e9}.py", "new"),
                ],
            ),
        ] {
            for (name, text) in files {
                let path = tree.join(slug).join(dir).join(name);
                std::fs::create_dir_all(path.parent().expect("a parent")).expect("the tree");
                std::fs::write(path, text).expect("a file of the tree");
            }
        }
    }
}

const STATUS_CASES: &[(&[&str], i32)] = &[
    (&["vcs", "status", "alpha"], 0),
    (&["vcs", "status", "alpha", "--refresh"], 0),
    (&["vcs", "status", "alpha", "--all"], 0),
    (&["--json", "vcs", "status", "alpha", "--all"], 0),
    (&["-j", "vcs", "status", "alpha", "-r"], 0),
    (&["vcs", "status", "alpha", "--session", "7"], 0),
    (&["vcs", "status", "alpha", "--session", "other"], 0),
    (&["vcs", "status", "alpha", "--session", "9"], 1),
    (&["vcs", "status", "alpha", "--session", ""], 0),
    (&["vcs", "status", "cached"], 0),
    (&["--json", "vcs", "status", "cached", "--all"], 0),
    (&["vcs", "status", "bare"], 1),
    (&["vcs", "status", "nothing-like-it"], 1),
];

/// Only the owner of the edit tree scans it, and only there does the scan
/// meet the file it fails on.
const STATUS_CLASH: (&[&str], i32) = (&["vcs", "status", "clash", "--session", "7"], 1);

/// Without the session Python opens when it finds none.
fn without_new_session(text: &str) -> String {
    let id = "\"session_id\": ";
    text.split_inclusive('\n')
        .filter(|l| !l.starts_with("Session: #"))
        .map(|l| match (l.find(id), l.find(", \"staged\": ")) {
            (Some(from), Some(to)) => format!("{}{}", &l[..from], &l[to..]),
            _ => l.to_string(),
        })
        .collect()
}

/// Python stores what it scans, so every run has a database of its own.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn vcs_status_answers_as_python_does() {
    std::env::set_var("TEMPLEDB_AUTHOR", "ann");
    let root = std::env::temp_dir().join(format!("tdb-status-reads-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    status_trees(&root);
    let rows = status_rows(&root);
    let runs: Vec<_> = SESSIONS
        .into_iter()
        .flat_map(|s| {
            let cases = STATUS_CASES.iter().chain([&STATUS_CLASH]);
            cases.map(move |(args, status)| (s, *args, *status))
        })
        .collect();
    let compare = |n: usize, (session, args, status): &(Option<&str>, &[&str], i32)| {
        let [py, rs] = [("templedb", "py"), (RS, "rs")].map(|(bin, side)| {
            let path = root.join(format!("{n}-{side}.sqlite"));
            let db = rusqlite::Connection::open(&path).expect("a new database");
            db.execute_batch(SCHEMA).expect("the schema");
            db.execute_batch(STATUS_SCHEMA).expect("the schema");
            db.execute_batch(&rows).expect("the rows");
            drop(db);
            let before = std::fs::read(&path).expect("the database");
            let ran = run(bin, &path, args, *session);
            let same = before == std::fs::read(&path).expect("the database");
            assert!(side == "py" || same, "{args:?} wrote to the database");
            ran
        });
        let (mut a, mut b) = (py.1.clone(), rs.1.clone());
        if *args == STATUS_CLASH.0 {
            assert!(py.2.contains("UNIQUE constraint failed"), "{}", py.2);
        }
        // `other` is somebody else's, and Python opens one of that name.
        let own = session.is_some() || args.contains(&"7");
        if !own || args.contains(&"other") {
            (a, b) = (without_new_session(&a), without_new_session(&b));
        }
        (py.0 != Some(*status) || (py.0, &a) != (rs.0, &b)).then(|| {
            format!(
                "{args:?}, session {session:?}: expected {status}\n\
                 --- python {:?}\n{}{}--- port {:?}\n{}{}",
                py.0, py.1, py.2, rs.0, rs.1, rs.2
            )
        })
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong: Vec<String> = std::thread::scope(|s| {
        let lane = || {
            let mut wrong = Vec::new();
            loop {
                let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(case) = runs.get(n) else {
                    return wrong;
                };
                wrong.extend(compare(n, case));
            }
        };
        let lanes: Vec<_> = (0..4).map(|_| s.spawn(lane)).collect();
        lanes
            .into_iter()
            .flat_map(|l| l.join().expect("a lane panicked"))
            .collect()
    });
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        wrong.is_empty(),
        "{} disagree:\n\n{}",
        wrong.len(),
        wrong.join("\n\n")
    );
    eprintln!("vcs status: {} runs, two binaries each", runs.len());
}
