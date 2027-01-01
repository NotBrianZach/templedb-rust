//! The binary installed as `templedb`: what it answers, and what it
//! hands to Python untouched.
//!
//! The hermetic tests put a shell script where the Python launcher goes.
//! It records what it was given, and most tests run it twice, directly
//! and through the door, and require the two records to be equal.
//!
//! The `#[ignore]`d one puts the installed `templedb` there and compares
//! each listed command with it. Run by `just door-oracle`.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

/// Records everything, then does as `FAKE_SIGNAL` and `FAKE_STATUS` say.
const FAKE: &str = r#"#!/bin/sh
cat "/proc/$$/environ" > "$FAKE_OUT/environ"
grep '^Sig[BI]' "/proc/$$/status" > "$FAKE_OUT/signals"
{ printf '%s\0' "$#"; printf '%s\0' "$@"; } > "$FAKE_OUT/argv"
echo "$$ $PPID" > "$FAKE_OUT/pids"
pwd > "$FAKE_OUT/cwd"
if [ -n "$FAKE_STDIN" ]; then cat > "$FAKE_OUT/stdin"; fi
echo called >> "$FAKE_OUT/calls"
echo "python answered"
echo "python warned" >&2
if [ -n "$FAKE_SIGNAL" ]; then kill -"$FAKE_SIGNAL" $$; fi
exit "${FAKE_STATUS:-0}"
"#;

/// Notes the call and becomes the program named in `REAL_PYTHON`.
const NOTING: &str = r#"#!/bin/sh
echo called >> "$FAKE_OUT/calls"
exec "$REAL_PYTHON" "$@"
"#;

const SCHEMA: &str = "
CREATE TABLE vcs_branches (id INTEGER PRIMARY KEY);
CREATE TABLE projects (
    id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT,
    repo_url TEXT, git_branch TEXT, git_ref TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    active_branch_id INTEGER REFERENCES vcs_branches(id));
CREATE TABLE project_files (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL,
    file_type_id INTEGER NOT NULL, file_path TEXT NOT NULL,
    file_name TEXT NOT NULL, status TEXT DEFAULT 'active',
    lines_of_code INTEGER, UNIQUE(project_id, file_path));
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
    version INTEGER DEFAULT 1);
CREATE TABLE command_invocations (
    id INTEGER PRIMARY KEY, command TEXT NOT NULL, args_json TEXT,
    project_slug TEXT, exit_code INTEGER, error_kind TEXT,
    duration_ms INTEGER, actor TEXT, host TEXT, session_id INTEGER,
    started_at TEXT NOT NULL DEFAULT (datetime('now')));
CREATE TABLE vcs_sessions (
    id INTEGER PRIMARY KEY, name TEXT, author TEXT, host TEXT, pid INTEGER,
    ended_at TEXT);
INSERT INTO vcs_sessions (id, name, ended_at) VALUES
    (1, 'an-agent', NULL), (2, 'an-agent', NULL), (3, 'an-agent', 'yes'), (4, 'other', NULL);
INSERT INTO projects (id, slug, name) VALUES
    (1, 'alpha', 'Alpha Project'), (2, 'alpha-two', 'second'), (3, 'beta', 'third');
";

/// Longer than a pipe holds, so a reader can leave in the middle.
const BIG: usize = 300_000;

/// Path, stored text or bytes, status.
type File = (&'static str, Result<String, Vec<u8>>, &'static str);

/// The files of project `beta`.
fn files() -> Vec<File> {
    let text = |s: &str| Ok(s.to_string());
    vec![
        ("plain.txt", text("one\ntwo\n"), "active"),
        ("no-newline.txt", text("one\ntwo"), "active"),
        ("crlf.txt", text("one\r\ntwo\r\n\r"), "active"),
        ("unicode é.txt", text("naïve → 🦀\u{feff}\n"), "active"),
        ("nul.txt", text("a\0b\n"), "active"),
        ("empty.txt", text(""), "active"),
        (
            "big.txt",
            Ok("0123456789abcde\n".repeat(BIG / 16)),
            "active",
        ),
        ("deleted.txt", text("was here\n"), "deleted"),
        ("binary.png", Err(vec![0x89, b'P', 0xff, 0]), "active"),
        ("text-as-bytes", Err(b"decodable\n".to_vec()), "active"),
    ]
}

fn database(path: &Path) {
    let db = rusqlite::Connection::open(path).expect("a new database");
    db.execute_batch(SCHEMA).expect("the schema");
    for (i, (name, body, status)) in files().into_iter().enumerate() {
        let id = i as i64 + 1;
        let (text, bytes) = match body {
            Ok(t) => (Some(t), None),
            Err(b) => (None, Some(b)),
        };
        db.execute(
            "INSERT INTO project_files (id, project_id, file_type_id, file_path, file_name, status)
             VALUES (?1, 3, 1, ?2, ?2, ?3)",
            (id, name, status),
        )
        .unwrap();
        db.execute(
            "INSERT INTO content_blobs
               (hash_sha256, content_text, content_blob, content_type, file_size_bytes)
             VALUES (?1, ?2, ?3, 'text', 1)",
            (format!("hash-{id}"), text, bytes),
        )
        .unwrap();
        db.execute(
            "INSERT INTO file_contents (file_id, content_hash, file_size_bytes)
             VALUES (?1, ?2, 1)",
            (id, format!("hash-{id}")),
        )
        .unwrap();
    }
}

/// What every test shares. Built once and before any test starts a
/// process: a script still open for writing in one thread when another
/// forks fails to run with "text file busy".
struct Shared {
    root: PathBuf,
    /// This binary, by the name it is installed under.
    door: PathBuf,
    fake: PathBuf,
    noting: PathBuf,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

/// Remove the scratch root when the test program exits, passed or not.
extern "C" fn clean() {
    if let Some(shared) = SHARED.get() {
        let _ = std::fs::remove_dir_all(&shared.root);
    }
}

fn shared() -> &'static Shared {
    SHARED.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("tdb-front-door-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("the scratch root");
        let script = |name: &str, body: &str| {
            let path = root.join(name);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
            path
        };
        let door = root.join("templedb");
        symlink(env!("CARGO_BIN_EXE_templedb-rs"), &door).unwrap();
        database(&root.join("db.sqlite"));
        // SAFETY: `clean` takes nothing and does not unwind.
        unsafe { libc::atexit(clean) };
        Shared {
            door,
            fake: script("fake-python", FAKE),
            noting: script("noting-python", NOTING),
            root,
        }
    })
}

/// A directory of one test's own, for the records.
fn out(test: &str) -> PathBuf {
    let dir = shared().root.join(test);
    std::fs::create_dir(&dir).unwrap_or_else(|e| panic!("{test} is used twice: {e}"));
    dir
}

/// `program` with the environment an agent has, less what would send
/// every command to Python.
fn command(program: &Path, out: &Path) -> Command {
    let mut cmd = Command::new(program);
    for name in ["TEMPLEDB_NO_RUST", "TEMPLEDB_DEV_MODE", "TEMPLEDB_URL"] {
        cmd.env_remove(name);
    }
    cmd.env_remove("SUDO_USER")
        .env_remove("TEMPLEDB_SESSION_ID")
        .env_remove("TEMPLEDB_NO_COMMAND_LOG")
        .env("TEMPLEDB_SESSION", "an-agent")
        .env("TEMPLEDB_PATH", shared().root.join("db.sqlite"))
        .env("TEMPLEDB_RS_PYTHON", &shared().fake)
        .env("FAKE_OUT", out)
        .stdin(Stdio::null());
    cmd
}

fn door(out: &Path) -> Command {
    command(&shared().door, out)
}

fn run(cmd: &mut Command) -> Output {
    cmd.output()
        .unwrap_or_else(|e| panic!("cannot run {cmd:?}: {e}"))
}

/// How often Python was asked, since the last time this was called.
fn calls(out: &Path) -> usize {
    let text = std::fs::read_to_string(out.join("calls")).unwrap_or_default();
    let _ = std::fs::remove_file(out.join("calls"));
    text.lines().count()
}

fn record(out: &Path, name: &str) -> Vec<u8> {
    std::fs::read(out.join(name)).unwrap_or_else(|e| panic!("no record of {name}: {e}"))
}

const CAT: [&str; 4] = ["file", "cat", "beta", "plain.txt"];

#[test]
fn a_listed_command_is_answered_here() {
    let out = out("listed");
    for name in ["templedb", "tdb"] {
        let got = run(door(&out).arg0(name).args(CAT));
        assert_eq!(got.status.code(), Some(0), "{name}");
        assert_eq!(got.stdout, b"one\ntwo\n");
        assert_eq!(got.stderr, b"");
    }
    assert_eq!(calls(&out), 0);
    // It needs no launcher for that.
    let got = run(door(&out).env_remove("TEMPLEDB_RS_PYTHON").args(CAT));
    assert_eq!(got.stdout, b"one\ntwo\n");
}

/// Under its own name it is what it was: an unknown command is an error.
#[test]
fn the_ports_own_name_never_calls_python() {
    let out = out("own-name");
    let rs = Path::new(env!("CARGO_BIN_EXE_templedb-rs"));
    let got = run(command(rs, &out).args(["no-such-command"]));
    assert_eq!(got.status.code(), Some(2));
    let got = run(command(rs, &out).env("TEMPLEDB_NO_RUST", "1").args(CAT));
    assert_eq!(got.stdout, b"one\ntwo\n");
    assert_eq!(calls(&out), 0);
}

#[test]
fn anything_not_on_the_list_goes_to_python_whole() {
    let out = out("unlisted");
    let lines: &[&[&str]] = &[
        &[],
        &["--version"],
        &["--help"],
        &["project", "list"],
        &["commit", "p", "dir", "-m", "two words\n\n`and` \"$more\""],
        &["file"],
        &["file", "cat"],
        &["file", "cat", "beta"],
        &["file", "cat", "beta", "plain.txt", "extra"],
        &["file", "cat", "beta", "plain.txt", "--unknown"],
        &["file", "cat", "beta", "plain.txt", "-h"],
        &["file", "cat", "beta", "--", "plain.txt"],
        &["file", "cat", "beta", ""],
        &["file", "cat", " ", "\t\n"],
        &["--json", "file", "cat", "beta", "plain.txt"],
        &["-C", "/", "file", "cat", "beta", "plain.txt"],
    ];
    for args in lines {
        let direct = run(command(&shared().fake, &out).args(*args));
        let expected = record(&out, "argv");
        assert_eq!(calls(&out), 1);
        let got = run(door(&out).args(*args));
        assert_eq!(got, direct, "{args:?}");
        assert_eq!(record(&out, "argv"), expected, "{args:?}");
        assert_eq!(calls(&out), 1, "{args:?}");
        // The record is of these arguments, and not merely the same.
        let said: Vec<&[u8]> = expected.split(|b| *b == 0).collect();
        assert_eq!(said[0], args.len().to_string().as_bytes());
        for (i, arg) in args.iter().enumerate() {
            assert_eq!(said[i + 1], arg.as_bytes());
        }
    }
}

#[test]
fn arguments_that_are_not_text_reach_python() {
    let out = out("bytes");
    let odd = OsString::from_vec(vec![b'a', 0xff, b' ', 0xfe]);
    let args = [OsStr::new("file"), OsStr::new("cat"), &odd, OsStr::new("x")];
    run(door(&out).args(args));
    assert_eq!(calls(&out), 1);
    assert_eq!(record(&out, "argv"), b"4\0file\0cat\0a\xff \xfe\0x\0");
}

#[test]
fn each_opt_out_sends_a_listed_command_to_python() {
    let out = out("opt-outs");
    let ways: &[(&str, &str)] = &[
        ("TEMPLEDB_NO_RUST", "1"),
        ("TEMPLEDB_NO_RUST", ""),
        ("TEMPLEDB_DEV_MODE", "1"),
        ("TEMPLEDB_URL", "postgres://localhost/x"),
        ("SUDO_USER", "someone"),
        ("TEMPLEDB_PATH", ""),
    ];
    for (name, value) in ways {
        let got = run(door(&out).env(name, value).args(CAT));
        assert_eq!(got.stdout, b"python answered\n", "{name}={value}");
        assert_eq!(calls(&out), 1, "{name}={value}");
    }
}

/// The environment, the directory, and what is done with signals.
#[test]
fn python_starts_as_if_it_had_been_called_directly() {
    let out = out("inherited");
    let start = |program: &Path| {
        let mut cmd = command(program, &out);
        cmd.args(["project", "list"])
            .current_dir("/")
            .env("TWO_LINES", "a b\nc=d")
            .env("NOT_TEXT", OsString::from_vec(vec![0xff, b'=', 0xfe]))
            .env("EMPTY", "");
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                libc::signal(libc::SIGINT, libc::SIG_IGN);
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut set);
                libc::sigaddset(&mut set, libc::SIGUSR1);
                libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
                Ok(())
            });
        }
        run(&mut cmd);
        ["environ", "signals", "cwd"].map(|name| record(&out, name))
    };
    let direct = start(&shared().fake);
    let through = start(&shared().door);
    assert_eq!(calls(&out), 2);
    assert_eq!(through, direct);

    let environ = &direct[0];
    let holds = |needle: &[u8]| environ.windows(needle.len()).any(|w| w == needle);
    assert!(holds(b"\0TWO_LINES=a b\nc=d\0") && holds(b"\0NOT_TEXT=\xff=\xfe\0"));
    // Bit n-1 is signal n: the record can tell a kept mask from a lost one.
    let signals = String::from_utf8(direct[1].clone()).unwrap();
    let mask = |name: &str| {
        let line = signals.lines().find(|l| l.starts_with(name)).unwrap();
        u64::from_str_radix(line.split_whitespace().nth(1).unwrap(), 16).unwrap()
    };
    assert_ne!(mask("SigBlk:") & (1 << (libc::SIGUSR1 - 1)), 0);
    assert_ne!(mask("SigIgn:") & (1 << (libc::SIGINT - 1)), 0);
}

/// Python reads its parent's command line, so the parent has to be the
/// caller and not this program.
#[test]
fn python_replaces_the_door_and_is_not_its_child() {
    let out = out("exec");
    let mut child = door(&out)
        .args(["project", "list"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    let pids = String::from_utf8(record(&out, "pids")).unwrap();
    assert_eq!(pids, format!("{pid} {}\n", std::process::id()));
}

#[test]
fn stdin_reaches_python_unread() {
    let out = out("stdin");
    let mut sent: Vec<u8> = (0..=255).cycle().take(200_000).collect();
    sent.extend(b"no newline at the end");
    // The second is on the list, and goes to Python only once the port
    // has tried and failed.
    for args in [
        ["file", "set", "beta", "x"],
        ["file", "cat", "beta", "no-such-file"],
    ] {
        let mut child = door(&out)
            .args(args)
            .env("FAKE_STDIN", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&sent).unwrap();
        assert!(child.wait().unwrap().success());
        assert!(record(&out, "stdin") == sent, "{args:?}");
        std::fs::remove_file(out.join("stdin")).unwrap();
    }
}

#[test]
fn the_exit_status_and_the_signal_are_pythons() {
    let out = out("status");
    for status in [0, 1, 2, 3, 120, 130, 255] {
        let got = run(door(&out).arg("x").env("FAKE_STATUS", status.to_string()));
        assert_eq!(got.status.code(), Some(status));
        assert_eq!(got.stdout, b"python answered\n");
        assert_eq!(got.stderr, b"python warned\n");
    }
    for (name, number) in [("TERM", libc::SIGTERM), ("KILL", libc::SIGKILL)] {
        let got = run(door(&out).arg("x").env("FAKE_SIGNAL", name));
        assert_eq!(got.status.signal(), Some(number), "{name}");
    }
}

#[test]
fn a_listed_command_the_port_cannot_answer_goes_to_python_once() {
    let out = out("failed");
    let absent = out.join("absent.sqlite");
    for path in ["no-such-file", ".txt", "binary.png"] {
        let got = run(door(&out).args(["file", "cat", "beta", path]));
        assert_eq!(got.stdout, b"python answered\n", "{path}");
        assert_eq!(got.stderr, b"python warned\n", "{path}");
        assert_eq!(calls(&out), 1, "{path}");
    }
    let got = run(door(&out).env("TEMPLEDB_PATH", &absent).args(CAT));
    assert_eq!(got.stdout, b"python answered\n");
    assert!(!absent.exists(), "looking for a database made one");
}

/// Half an answer is not followed by a whole one.
#[test]
fn an_answer_that_cannot_be_written_is_a_failure_and_not_a_retry() {
    let out = out("unwritable");
    for file in ["no-newline.txt", "plain.txt", "big.txt"] {
        let full = std::fs::File::create("/dev/full").unwrap();
        let mut cmd = door(&out);
        cmd.args(["file", "cat", "beta", file]);
        assert_eq!(cmd.stdout(full).status().unwrap().code(), Some(1), "{file}");
    }
    let mut child = door(&out)
        .args(["file", "cat", "beta", "big.txt"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    assert_eq!(child.wait().unwrap().code(), Some(1), "the reader left");
    assert_eq!(calls(&out), 0);
}

#[test]
fn a_launcher_that_is_missing_or_wrong_is_said_loudly() {
    let out = out("launcher");
    let not_executable = out.join("not-executable");
    std::fs::write(&not_executable, "#!/bin/sh\n").unwrap();
    let ways: &[(&OsStr, i32)] = &[
        (OsStr::new("/no/such/templedb"), 127),
        (OsStr::new("templedb"), 127),
        // Itself, which would otherwise run for ever.
        (shared().door.as_os_str(), 127),
        (not_executable.as_os_str(), 126),
        (out.as_os_str(), 126),
    ];
    for (launcher, status) in ways {
        let got = run(door(&out)
            .env("TEMPLEDB_RS_PYTHON", launcher)
            .args(["project", "list"]));
        assert_eq!(got.status.code(), Some(*status), "{launcher:?}");
        assert_eq!(got.stdout, b"", "{launcher:?}");
        let said = String::from_utf8(got.stderr).unwrap();
        assert!(said.contains(launcher.to_str().unwrap()), "{said}");
        assert!(said.contains("TEMPLEDB_RS_PYTHON"), "{said}");
    }
}

/// The command log, less what differs from run to run.
fn logged(db: &Path) -> Vec<String> {
    let db = rusqlite::Connection::open(db).unwrap();
    let mut rows = db
        .prepare(
            "SELECT json_array(command, args_json, project_slug, exit_code, error_kind,
                               actor, host, session_id)
               FROM command_invocations
              WHERE duration_ms >= 0 AND started_at >= datetime('now', '-1 hour')
           ORDER BY id",
        )
        .unwrap();
    let rows = rows.query_map([], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// One row for what is answered here and none for what is handed over,
/// which Python logs.
#[test]
fn what_is_answered_here_is_in_the_command_log() {
    let out = out("log");
    let db = out.join("db.sqlite");
    database(&db);
    let ask = |args: &[&str], vars: &[(&str, &str)]| {
        let mut cmd = door(&out);
        cmd.env("TEMPLEDB_PATH", &db)
            .env("TEMPLEDB_AUTHOR", "me")
            .args(args)
            .envs(vars.iter().copied());
        run(&mut cmd)
    };
    let row = |session: &str| {
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
        format!(
            r#"["file.cat","{{\"file_path\":\"plain.txt\",\"project\":\"beta\"}}","beta",0,null,"me","{}",{session}]"#,
            host.trim()
        )
    };
    // The newest live session of the name, unless an id is given.
    ask(&CAT, &[]);
    ask(&CAT, &[("TEMPLEDB_SESSION_ID", "77")]);
    ask(&CAT, &[("TEMPLEDB_SESSION_ID", "x")]);
    ask(&CAT, &[("TEMPLEDB_SESSION", "nobody")]);
    let mut expected = vec![row("2"), row("77"), row("2"), row("null")];
    assert_eq!(logged(&db), expected);

    ask(&CAT, &[("TEMPLEDB_NO_COMMAND_LOG", "1")]);
    ask(&CAT, &[("TEMPLEDB_NO_RUST", "1")]);
    ask(&["file", "cat", "beta", "no-such-file"], &[]);
    ask(&["project", "list"], &[]);
    assert_eq!(logged(&db), expected);
    ask(&CAT, &[("TEMPLEDB_NO_COMMAND_LOG", "")]);
    expected.push(row("2"));
    assert_eq!(logged(&db), expected);

    let full = std::fs::File::create("/dev/full").unwrap();
    let mut cmd = door(&out);
    cmd.env("TEMPLEDB_PATH", &db).args(CAT).stdout(full);
    assert_eq!(cmd.status().unwrap().code(), Some(1));
    let last = logged(&db).pop().unwrap();
    assert!(last.contains(r#""beta",1,"OSError""#), "{last}");
}

/// A log that cannot be written costs the row, not the command.
#[test]
fn a_command_log_that_cannot_be_written_changes_nothing() {
    let out = out("no-log");
    let db = out.join("db.sqlite");
    database(&db);
    let ask = || {
        let started = std::time::Instant::now();
        let got = run(door(&out).env("TEMPLEDB_PATH", &db).args(CAT));
        assert_eq!(got.status.code(), Some(0));
        assert_eq!(
            (&got.stdout[..], &got.stderr[..]),
            (&b"one\ntwo\n"[..], &b""[..])
        );
        started.elapsed()
    };
    let other = rusqlite::Connection::open(&db).unwrap();
    // As the live database is, so a writer does not stop readers.
    let mode: String = other
        .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let waited = ask();
    assert!(
        waited.as_millis() < 5_000,
        "waited {waited:?} for a busy database"
    );
    other.execute_batch("ROLLBACK").unwrap();
    assert_eq!(logged(&db).len(), 0);
    other
        .execute_batch("DROP TABLE command_invocations")
        .unwrap();
    ask();
    assert_eq!(calls(&out), 0);
}

/// Arguments of `file cat`, and who answers them.
type Case = (&'static str, &'static str, Who);

const CASES: &[Case] = &[
    ("beta", "plain.txt", Port),
    ("beta", "no-newline.txt", Port),
    ("beta", "crlf.txt", Port),
    ("beta", "unicode é.txt", Port),
    ("beta", "nul.txt", Port),
    ("beta", "empty.txt", Port),
    ("beta", "big.txt", Port),
    // Project names that are not slugs.
    ("bet", "plain.txt", Port),
    ("BETA", "plain.txt", Port),
    ("third", "plain.txt", Port),
    ("alph", "plain.txt", Python),
    ("no-such-project", "plain.txt", Python),
    ("", "plain.txt", Python),
    // Paths that are not exact, and files that are not active text.
    ("beta", "plain", Port),
    ("beta", "BIG", Port),
    ("beta", "deleted.txt", Port),
    ("beta", "text-as-bytes", Port),
    ("beta", ".txt", Python),
    ("beta", "no-such-file", Python),
    ("beta", "binary.png", Python),
    ("alpha", "plain.txt", Python),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Who {
    Port,
    Python,
}
use Who::{Port, Python};

/// Stdout and exit status of every case, with a session named and not.
///
/// Four at a time, because nearly all of it is Python starting.
#[test]
#[ignore = "needs the installed templedb on PATH as the reference implementation"]
fn the_door_answers_file_cat_as_python_does() {
    let which = run(Command::new("sh").args(["-c", "command -v templedb"]));
    assert!(which.status.success(), "`templedb` must be on PATH");
    let real = String::from_utf8(which.stdout).unwrap().trim().to_string();
    let out = out("oracle");

    let runs: Vec<_> = [None, Some("an-agent")]
        .into_iter()
        .flat_map(|session| CASES.iter().map(move |case| (session, case)))
        .collect();
    let compare = |lane: usize, share: &[(Option<&str>, &Case)]| {
        let out = out.join(lane.to_string());
        std::fs::create_dir(&out).unwrap();
        // Python writes to whatever it opens, so each side has its own.
        let dbs = ["py.sqlite", "rs.sqlite"].map(|name| out.join(name));
        dbs.iter().for_each(|db| database(db));
        let mut wrong = Vec::new();
        for (session, (project, path, who)) in share {
            let ask = |program: &Path, db: &Path| {
                let mut cmd = command(program, &out);
                cmd.args(["file", "cat", project, path])
                    .env("TEMPLEDB_PATH", db)
                    .env("TEMPLEDB_RS_PYTHON", &shared().noting)
                    .env("REAL_PYTHON", &real)
                    .env_remove("TEMPLEDB_SESSION")
                    .envs(session.map(|s| ("TEMPLEDB_SESSION", s)));
                run(&mut cmd)
            };
            let python = ask(Path::new(&real), &dbs[0]);
            let port = ask(&shared().door, &dbs[1]);
            let answered = if calls(&out) == 0 { Port } else { Python };
            let same = python.stdout == port.stdout && python.status == port.status;
            // A listed case is one Python succeeds at, so that two
            // crashes cannot agree.
            let premise = *who == Python || python.status.success();
            if !same || !premise || answered != *who {
                wrong.push(format!(
                    "{project:?} {path:?}, session {session:?}: answered by {answered:?}, \
                     expected {who:?}; {} and {}\n{}\n{}",
                    python.status,
                    port.status,
                    String::from_utf8_lossy(&python.stderr),
                    String::from_utf8_lossy(&port.stderr),
                ));
            }
        }
        // Whoever answered, the log says the same.
        let [python, port] = dbs.map(|db| logged(&db));
        assert!(python.len() >= share.len() / 2, "Python logged {python:?}");
        if python != port {
            wrong.push(format!("the command log:\n{python:#?}\n{port:#?}"));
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
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    eprintln!("door: {} runs of `file cat`, two binaries each", runs.len());
}
