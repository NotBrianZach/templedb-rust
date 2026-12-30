//! `file set --if-match`, with and without `--no-rebase`, through both
//! shipping binaries.
//!
//! The sweep compares flag names, so it says the two surfaces agree and
//! nothing about what the flag does. This runs the command: for each
//! case, the exit code, what the file holds afterwards and how many
//! intents were recorded, on each side, with the flag and without.
//!
//! With the flag the two sides are the same command, a compare-and-swap.
//! Without it Python merges a stale base and this port refuses, which is
//! the README's *The rebase this port refuses to do*. Every outcome is
//! written in the table and asserted, so a divergence is a row that says
//! so and not a row left out.
//!
//! Python writes a generated SQLite file whose schema is copied from the
//! live database, triggers included. The port writes the scratch
//! Postgres. `#[ignore]`d because it needs both. Run by `just
//! set-oracle`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use templedb_db::{content_hash, PgStore, PgWriter, SqliteStore, Store};

/// The port's binary, as cargo just built it.
const RS: &str = env!("CARGO_BIN_EXE_templedb-rs");

const SLUG: &str = "set-oracle";

/// Clear of `gate_parity.rs`'s ids in the same scratch database.
const ID: i64 = 992_001;

/// What the caller read.
const BASE: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
/// What landed after that, and what both existing files hold.
const LANDED: &str = "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
/// The caller's edit of [`BASE`], in lines `LANDED` left alone.
const APART: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\nEIGHT\n";
/// The caller's edit of the line `LANDED` changed.
const CLASH: &str = "uno\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
/// Upstream's merge of [`APART`] onto [`LANDED`].
const MERGED: &str = "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\nEIGHT\n";
/// Not UTF-8, so upstream has nothing to merge.
const BYTES: &[u8] = &[0x84, 0x00, 0xff];

/// Holds [`LANDED`].
const KEPT: &str = "kept.txt";
/// Holds [`LANDED`] and is soft-deleted.
const GONE: &str = "gone.txt";
/// Not in the project.
const NEW: &str = "new.txt";

/// `--if-match`'s value.
#[derive(Clone, Copy)]
enum Match {
    Absent,
    Is(&'static str),
    /// The hash of a text, cut to so many characters.
    HashOf(&'static str, usize),
    /// The same, in capitals and between spaces.
    Shouted(&'static str),
}

impl Match {
    fn value(self) -> Option<String> {
        match self {
            Match::Absent => None,
            Match::Is(s) => Some(s.to_string()),
            Match::HashOf(text, n) => Some(content_hash(text)[..n].to_string()),
            Match::Shouted(text) => Some(format!(" {} ", content_hash(text).to_uppercase())),
        }
    }
}

/// How a run ended: the exit code, then what the file holds.
type End = (i32, Option<&'static [u8]>);

const fn wrote(content: &'static [u8]) -> End {
    (0, Some(content))
}

/// Refused, and an existing file still holds what landed.
const fn refused(code: i32) -> End {
    (code, Some(LANDED.as_bytes()))
}

struct Case {
    about: &'static str,
    path: &'static str,
    if_match: Match,
    input: &'static [u8],
    /// CPython without `--no-rebase`, then with it.
    python: [End; 2],
    /// The port, which the flag must not move.
    port: End,
}

/// A case both sides answer alike, flag or no flag.
const fn same(
    about: &'static str,
    path: &'static str,
    if_match: Match,
    input: &'static [u8],
    end: End,
) -> Case {
    Case {
        about,
        path,
        if_match,
        input,
        python: [end, end],
        port: end,
    }
}

const CASES: &[Case] = &[
    same(
        "no --if-match, so the flag has nothing to qualify",
        KEPT,
        Match::Absent,
        APART.as_bytes(),
        wrote(APART.as_bytes()),
    ),
    same(
        "no --if-match on a new file",
        NEW,
        Match::Absent,
        APART.as_bytes(),
        wrote(APART.as_bytes()),
    ),
    same(
        "the current hash",
        KEPT,
        Match::HashOf(LANDED, 64),
        APART.as_bytes(),
        wrote(APART.as_bytes()),
    ),
    same(
        "eight characters of the current hash",
        KEPT,
        Match::HashOf(LANDED, 8),
        APART.as_bytes(),
        wrote(APART.as_bytes()),
    ),
    same(
        "the current hash, capitals and spaces",
        KEPT,
        Match::Shouted(LANDED),
        APART.as_bytes(),
        wrote(APART.as_bytes()),
    ),
    // The one the flag is for.
    Case {
        about: "a stale base, edits apart",
        path: KEPT,
        if_match: Match::HashOf(BASE, 64),
        input: APART.as_bytes(),
        python: [wrote(MERGED.as_bytes()), refused(2)],
        port: refused(2),
    },
    same(
        "a stale base, edits overlapping",
        KEPT,
        Match::HashOf(BASE, 64),
        CLASH.as_bytes(),
        refused(2),
    ),
    same(
        "a stale base no blob holds",
        KEPT,
        Match::Is("deadbeef"),
        APART.as_bytes(),
        refused(2),
    ),
    same(
        "a stale base and bytes that are not text",
        KEPT,
        Match::HashOf(BASE, 64),
        BYTES,
        refused(2),
    ),
    same(
        "seven characters",
        KEPT,
        Match::HashOf(LANDED, 7),
        APART.as_bytes(),
        refused(2),
    ),
    same(
        "not hexadecimal",
        KEPT,
        Match::Is("not-a-hash"),
        APART.as_bytes(),
        refused(2),
    ),
    same(
        "a base for a new file",
        NEW,
        Match::HashOf(BASE, 64),
        APART.as_bytes(),
        (2, None),
    ),
    // Three the two sides answer differently whatever the flag. They are
    // in the README's *Known gaps*.
    Case {
        about: "a soft-deleted file and the hash it holds",
        path: GONE,
        if_match: Match::HashOf(LANDED, 64),
        input: APART.as_bytes(),
        python: [refused(2), refused(2)],
        port: wrote(APART.as_bytes()),
    },
    Case {
        about: "an empty --if-match",
        path: KEPT,
        if_match: Match::Is(""),
        input: APART.as_bytes(),
        python: [wrote(APART.as_bytes()), wrote(APART.as_bytes())],
        port: refused(2),
    },
    Case {
        about: "empty content and the current hash",
        path: KEPT,
        if_match: Match::HashOf(LANDED, 64),
        input: b"",
        python: [refused(1), refused(1)],
        port: wrote(b""),
    },
    same("empty content", KEPT, Match::Absent, b"", refused(1)),
];

/// The rows both engines get. Every column named here exists on both
/// sides; what only one side has is in the caller.
fn rows() -> String {
    let mut sql = String::new();
    for text in [BASE, LANDED] {
        sql.push_str(&format!(
            "INSERT INTO content_blobs
               (hash_sha256, content_text, content_type, file_size_bytes, created_at)
               VALUES ('{}', '{text}', 'text', {}, '2026-01-01 00:00:00')
               ON CONFLICT DO NOTHING;\n",
            content_hash(text),
            text.len()
        ));
    }
    sql.push_str(&format!(
        "INSERT INTO projects (id, slug, name) VALUES ({ID}, '{SLUG}', '{SLUG}');
         INSERT INTO vcs_branches (id, project_id, branch_name, is_default)
           VALUES ({ID}, {ID}, 'main', 1);
         INSERT INTO file_types (id, type_name, category, created_at)
           VALUES ({ID}, 'set-oracle-text', 'docs', '2026-01-01 00:00:00');\n"
    ));
    for (id, path, status) in [(ID, KEPT, "active"), (ID + 1, GONE, "deleted")] {
        sql.push_str(&format!(
            "INSERT INTO project_files
               (id, project_id, file_type_id, file_path, file_name, status)
               VALUES ({id}, {ID}, {ID}, '{path}', '{path}', '{status}');
             INSERT INTO file_contents
               (file_id, content_hash, file_size_bytes, line_count, is_current, updated_at)
               VALUES ({id}, '{}', {}, 9, 1, '2026-01-01 00:00:00');\n",
            content_hash(LANDED),
            LANDED.len()
        ));
    }
    sql
}

/// `projects` cascades to everything but the file type.
const PG_TEARDOWN: &str = "
DELETE FROM projects WHERE slug = 'set-oracle';
DELETE FROM file_types WHERE type_name = 'set-oracle-text';
";

fn pg_execute(url: &str, sql: &str) {
    let mut writer = PgWriter::connect(url).expect("connect to the scratch database");
    let mut tx = writer.transaction().expect("a transaction");
    tx.batch_execute(sql)
        .unwrap_or_else(|e| panic!("the Postgres fixture: {e:?}"));
    tx.commit().expect("commit the fixture");
}

/// The interpreter the installed launcher `exec`s.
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

/// The live database's schema with none of its rows, then the fixture.
///
/// Copied and not declared, so that it cannot fall behind the live one
/// and the triggers come with it. The live file is opened read-only.
const PY_BUILD: &str = r#"
import sqlite3, sys
live = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
made = live.execute(
    "SELECT type, name, sql FROM sqlite_master WHERE sql IS NOT NULL"
    " AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'crsql_%'").fetchall()
virtual = [n for t, n, s in made if s.upper().startswith('CREATE VIRTUAL')]
shadow = {f"{v}_{part}" for v in virtual
          for part in ('data', 'idx', 'content', 'docsize', 'config')}
c = sqlite3.connect(sys.argv[2])
for kind in ('table', 'index', 'view', 'trigger'):
    for t, n, s in made:
        if t == kind and n not in shadow:
            c.execute(s)
c.executescript(sys.stdin.read())
c.commit()
"#;

fn build(python: &str, path: &Path) {
    let mut child = Command::new(python)
        .args(["-c", PY_BUILD])
        .arg(templedb_db::db_path().expect("the live database's path"))
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {python} to build the fixture: {e}"));
    let sent = child.stdin.take().unwrap().write_all(rows().as_bytes());
    assert!(
        child.wait().unwrap().success() && sent.is_ok(),
        "building the fixture failed"
    );
}

/// Run `file set` and return its exit code, stdout and stderr.
///
/// `HOME` is the case's own directory: upstream copies the write into
/// `~/.config/templedb/checkouts/<slug>` when there is one. The bytecode
/// cache is shared, because the installed package ships none and spends
/// about four seconds recompiling itself on every start without one.
fn run(bin: &str, case: &Case, flag: bool, home: &Path, env: &[(&str, &str)]) -> Ran {
    let mut cmd = Command::new(bin);
    cmd.args(["file", "set", SLUG, case.path]);
    if let Some(hash) = case.if_match.value() {
        cmd.args(["--if-match", &hash]);
    }
    if flag {
        cmd.arg("--no-rebase");
    }
    let mut child = cmd
        .env_remove("TEMPLEDB_URL")
        .env_remove("TEMPLEDB_SESSION_ID")
        .env_remove("TEMPLEDB_SESSION")
        .env_remove("SUDO_USER")
        .env("HOME", home)
        .env("PYTHONPYCACHEPREFIX", home.with_file_name("pycache"))
        .env("USER", "set-oracle-user")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {bin}: {e}"));
    // A side that refuses its arguments never reads this.
    let _ = child.stdin.take().unwrap().write_all(case.input);
    let out = child.wait_with_output().unwrap();
    Ran {
        code: out.status.code().unwrap_or(-1),
        silent: out.stdout.is_empty(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

struct Ran {
    code: i32,
    silent: bool,
    stderr: String,
}

/// What `path` holds now, and how many intents name it.
fn after(store: &dyn Store, path: &str) -> (Option<String>, i64) {
    let held = store
        .query(
            &format!(
                "SELECT fc.content_hash FROM project_files pf
                   JOIN file_contents fc ON fc.file_id = pf.id AND fc.is_current = 1
                  WHERE pf.project_id = {ID} AND pf.file_path = '{path}'"
            ),
            &[],
        )
        .expect("the current content")
        .first()
        .map(|r| r.get_string(0).expect("a hash"));
    let intents = store
        .query(
            &format!(
                "SELECT COUNT(*) FROM edit_intents
                  WHERE project_id = {ID} AND file_path = '{path}'"
            ),
            &[],
        )
        .expect("the intents")[0]
        .get_i64(0)
        .expect("a count");
    (held, intents)
}

/// What is wrong with one run, if anything is. A refusal prints nothing
/// on stdout and records no intent; a write does both.
fn judge(
    who: &str,
    case: &Case,
    flag: bool,
    ran: &Ran,
    now: (Option<String>, i64),
    end: End,
) -> Option<String> {
    let (code, held) = end;
    let want = (
        code,
        code != 0,
        held.map(|bytes| templedb_db::Content::Binary(bytes).hash()),
        i64::from(code == 0),
    );
    let got = (ran.code, ran.silent, now.0, now.1);
    (got != want).then(|| {
        format!(
            "{} ({}), {who}{}\n  want {want:?}\n  got  {got:?}\n{}",
            case.about,
            case.path,
            if flag { " --no-rebase" } else { "" },
            ran.stderr
        )
    })
}

fn python_side(root: &Path, template: &Path, case: &Case, flag: bool) -> Option<String> {
    std::fs::create_dir_all(root).expect("the case's root");
    let db = root.join("py.sqlite");
    std::fs::copy(template, &db).expect("copy the generated database");
    let ran = run(
        "templedb",
        case,
        flag,
        root,
        &[("TEMPLEDB_PATH", db.to_str().unwrap())],
    );
    let store = SqliteStore::open_ro(&db).expect("reopen the generated database");
    let end = case.python[usize::from(flag)];
    judge("python", case, flag, &ran, after(&store, case.path), end)
}

/// `TEMPLEDB_PATH` is the generated file because the binary opens it on
/// startup whatever the command. `file set` does not read it.
fn port_side(url: &str, root: &Path, template: &Path, case: &Case, flag: bool) -> Option<String> {
    pg_execute(url, &format!("{PG_TEARDOWN}{}", rows()));
    let ran = run(
        RS,
        case,
        flag,
        root,
        &[
            ("TEMPLEDB_RS_ALLOW_WRITES", "1"),
            ("TEMPLEDB_WRITE_URL", url),
            ("TEMPLEDB_PATH", template.to_str().unwrap()),
        ],
    );
    let store = PgStore::connect(url).expect("read the scratch database");
    judge(
        "port",
        case,
        flag,
        &ran,
        after(&store, case.path),
        case.port,
    )
}

/// Python's half runs on four threads, a database each, because nearly
/// all of it is upstream starting up. The port's cases share one project
/// in one Postgres and take turns.
#[test]
#[ignore = "needs the installed templedb on PATH and a Postgres (`just set-oracle`)"]
fn no_rebase_makes_file_set_the_same_command() {
    let url = std::env::var(templedb_db::WRITE_URL_ENV)
        .expect("TEMPLEDB_WRITE_URL must name the scratch Postgres; run `just set-oracle`");
    let root: PathBuf = std::env::temp_dir().join(format!("tdb-set-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("the scratch root");
    let template = root.join("template.sqlite");
    build(&reference_python(), &template);

    let runs: Vec<(usize, &Case, bool)> = CASES
        .iter()
        .flat_map(|c| [(c, false), (c, true)])
        .enumerate()
        .map(|(i, (c, flag))| (i, c, flag))
        .collect();
    let failures: Vec<String> = std::thread::scope(|s| {
        let shares: Vec<_> = (0..4)
            .map(|t| {
                let (root, template, runs) = (&root, &template, &runs);
                s.spawn(move || {
                    runs.iter()
                        .filter(|(i, ..)| i % 4 == t)
                        .filter_map(|(i, c, flag)| {
                            python_side(&root.join(i.to_string()), template, c, *flag)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let port: Vec<String> = runs
            .iter()
            .filter_map(|(_, c, flag)| port_side(&url, &root, &template, c, *flag))
            .collect();
        shares
            .into_iter()
            .flat_map(|t| t.join().expect("a comparing thread panicked"))
            .chain(port)
            .collect()
    });
    pg_execute(&url, PG_TEARDOWN);
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        failures.is_empty(),
        "{} disagreements:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
    eprintln!(
        "file set: {} cases, with and without --no-rebase, through both binaries",
        CASES.len()
    );
}
