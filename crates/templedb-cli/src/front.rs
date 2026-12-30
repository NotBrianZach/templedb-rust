//! The front door: this binary, installed under the name `templedb`.
//!
//! Called as `templedb` or `tdb` it answers the commands on [`LIST`] and
//! replaces itself with the Python launcher for everything else. Called
//! by any other name, `templedb-rs` included, none of this runs.
//!
//! **When in doubt, Python answers.** A command has to be on the list
//! with every one of its flags, the environment has to be one the port
//! reads as Python does, and the port has to succeed. A listed command
//! that fails before printing anything is handed over too, so Python's
//! refusals, fuzzy matches and messages stay Python's.
//!
//! It `exec`s and never starts a child, because Python reads its
//! parent's command line (`cli/commit_message.py`) and its parent's pid
//! (`handoff`, `summary`).

use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use templedb_db::Arg;

/// One command the port answers, with everything it may be given.
struct Route {
    words: &'static [&'static str],
    /// Exactly these, by the names Python's parser gives them, which are
    /// what the command log records. Optional ones need a route each.
    positionals: &'static [&'static str],
    /// Flags that take no value, as typed, each with its name in Python.
    /// No abbreviation, no `--flag=value` and no bundling: those go to
    /// Python.
    switches: &'static [(&'static str, &'static str)],
}

/// What the port answers. Reads only: a write is added by a person, one
/// command at a time (docs/PLAN.md, rule 2).
///
/// Each entry has been compared with Python by `tests/front_door.rs`.
const LIST: &[Route] = &[Route {
    words: &["file", "cat"],
    positionals: &["project", "file_path"],
    switches: &[],
}];

/// Names the launcher when the binary is built, and overrides that when
/// it is run.
const LAUNCHER_ENV: &str = "TEMPLEDB_RS_PYTHON";
const BUILT_IN: Option<&str> = option_env!("TEMPLEDB_RS_PYTHON");

/// Any of these in the environment, even empty, means Python.
///
/// The first three are the plan's. With `SUDO_USER` Python opens that
/// user's database, which the port does not know about.
const OPT_OUTS: &[&str] = &[
    "TEMPLEDB_NO_RUST",
    "TEMPLEDB_DEV_MODE",
    "TEMPLEDB_URL",
    "SUDO_USER",
];

/// Was this process started as `templedb`?
pub fn is_front_door(argv0: Option<&OsString>) -> bool {
    let name = argv0.and_then(|a| Path::new(a).file_name());
    name == Some(OsStr::new("templedb")) || name == Some(OsStr::new("tdb"))
}

/// A command line the port is to answer.
pub struct Ours {
    pub args: Vec<String>,
    route: &'static Route,
}

/// The arguments as text, when the port is the one to answer them.
pub fn ours(args: &[OsString], env: impl Fn(&str) -> Option<OsString>) -> Option<Ours> {
    if OPT_OUTS.iter().any(|name| env(name).is_some()) || !same_database(&env) {
        return None;
    }
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_str().map(str::to_string))
        .collect::<Option<_>>()?;
    let route = LIST.iter().find(|r| r.takes(&args))?;
    Some(Ours { args, route })
}

impl Ours {
    /// Note in the command log that this was answered here, as Python
    /// does for what it answers. Never fails and never says anything.
    ///
    /// Not for a command handed to Python, which logs it itself.
    pub fn log(&self, result: &anyhow::Result<i32>, duration: Duration, host: String) {
        let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        if std::env::var_os("TEMPLEDB_NO_COMMAND_LOG").is_some_and(|v| !v.is_empty()) {
            return;
        }
        let Ok(path) = templedb_db::db_path() else {
            return;
        };
        let (exit_code, error_kind) = match result {
            Ok(code) => (*code, None),
            Err(e) => (
                templedb_db::code_of(e),
                Some(match e.downcast_ref::<OutputFailed>() {
                    Some(o) if o.0.kind() == std::io::ErrorKind::BrokenPipe => "BrokenPipeError",
                    _ => "OSError",
                }),
            ),
        };
        let _ = templedb_db::record_invocation(
            &path,
            &templedb_db::Invocation {
                command: &self.route.words.join("."),
                args: self.route.named(&self.args),
                exit_code,
                error_kind,
                duration,
                actor: ["TEMPLEDB_AUTHOR", "TEMPLEDB_ACTOR", "USER"]
                    .into_iter()
                    .find_map(set)
                    .unwrap_or_else(|| "unknown".into()),
                host,
                session_id: set("TEMPLEDB_SESSION_ID").and_then(|v| v.trim().parse().ok()),
                session_name: set("TEMPLEDB_SESSION"),
            },
        );
    }
}

/// Would both implementations open the same file?
///
/// An empty `TEMPLEDB_PATH` is "unset" to the port and a temporary
/// database to Python. An unset `HOME` is an error here and a password
/// file lookup there.
fn same_database(env: impl Fn(&str) -> Option<OsString>) -> bool {
    let usable = |v: OsString| !v.is_empty() && v.to_str().is_some();
    match env("TEMPLEDB_PATH") {
        Some(path) => usable(path),
        None => env("HOME").is_some_and(usable),
    }
}

impl Route {
    fn takes(&self, args: &[String]) -> bool {
        if args.len() < self.words.len() || self.words.iter().zip(args).any(|(w, a)| w != a) {
            return false;
        }
        let mut seen = Vec::new();
        let mut positionals = 0;
        for arg in &args[self.words.len()..] {
            if arg.starts_with('-') {
                if !self.switches.iter().any(|(s, _)| s == arg) || seen.contains(&arg) {
                    return false;
                }
                seen.push(arg);
            } else if arg.is_empty() {
                return false;
            } else {
                positionals += 1;
            }
        }
        positionals == self.positionals.len()
    }

    /// What was typed, by name. Only for arguments this route takes.
    fn named<'a>(&self, args: &'a [String]) -> Vec<(&'static str, Arg<'a>)> {
        let given = &args[self.words.len()..];
        let texts = given.iter().filter(|a| !a.starts_with('-'));
        let mut named: Vec<_> = self
            .positionals
            .iter()
            .zip(texts)
            .map(|(name, text)| (*name, Arg::Text(text)))
            .collect();
        for (typed, name) in self.switches {
            if given.iter().any(|a| a == typed) && !named.iter().any(|(n, _)| n == name) {
                named.push((name, Arg::Given));
            }
        }
        named
    }
}

/// Become the Python `templedb`. Returns only by exiting: 127 when there
/// is no launcher to run and 126 when it will not run, as a shell does.
pub fn exec_python(args: &[OsString]) -> ! {
    let launcher = launcher(
        std::env::var_os(LAUNCHER_ENV),
        BUILT_IN,
        std::env::current_exe().ok(),
    )
    .unwrap_or_else(|why| fail(127, &why));
    // Returns only on failure.
    let why = std::process::Command::new(&launcher).args(args).exec();
    fail(126, &format!("cannot run {}: {why}", launcher.display()))
}

fn fail(status: i32, why: &str) -> ! {
    eprintln!(
        "templedb: this command needs the Python templedb, and {why}.\n\
         Set {LAUNCHER_ENV} to the full path of its launcher."
    );
    std::process::exit(status)
}

/// The launcher to run, or why there is none.
///
/// A bad override is an error and not a reason to use the built-in one:
/// whoever set it believes it is what runs.
fn launcher(
    given: Option<OsString>,
    built_in: Option<&str>,
    own: Option<PathBuf>,
) -> Result<PathBuf, String> {
    let path = given
        .filter(|p| !p.is_empty())
        .or_else(|| built_in.filter(|p| !p.is_empty()).map(OsString::from))
        .map(PathBuf::from)
        .ok_or("this build does not say where that is")?;
    if !path.is_absolute() {
        return Err(format!("{} is not a full path", path.display()));
    }
    let real = path
        .canonicalize()
        .map_err(|e| format!("{} cannot be found: {e}", path.display()))?;
    if own.and_then(|p| p.canonicalize().ok()) == Some(real) {
        // It would exec itself for ever.
        return Err(format!("{} is this program, not Python", path.display()));
    }
    Ok(path)
}

/// Standard output refused what a command had to say.
///
/// A type of its own because it is the one failure Python must not be
/// asked to repeat: part of the answer may already have been read.
#[derive(Debug)]
pub struct OutputFailed(std::io::Error);

impl std::fmt::Display for OutputFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "writing to standard output: {}", self.0)
    }
}

impl std::error::Error for OutputFailed {}

/// Write a whole answer, or fail with [`OutputFailed`].
///
/// `print!` panics on a full disk, exit 101, and says nothing at all
/// when the last line has no newline. SIGPIPE is ignored for the write,
/// so a reader that leaves early gives exit 1, which is Python's.
pub fn write_stdout(bytes: &[u8]) -> Result<(), OutputFailed> {
    use std::io::Write;
    // SAFETY: setting a disposition to SIG_IGN has no precondition.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    let mut out = std::io::stdout().lock();
    out.write_all(bytes)
        .and_then(|()| out.flush())
        .map_err(OutputFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: Route = Route {
        words: &["file", "ls"],
        positionals: &["project"],
        switches: &[("-l", "long"), ("--long", "long")],
    };

    fn takes(line: &str) -> bool {
        let args: Vec<String> = line.split(' ').map(str::to_string).collect();
        SAMPLE.takes(&args)
    }

    /// The matcher takes what it was told about and nothing near it.
    #[test]
    fn a_route_takes_its_own_flags_and_no_others() {
        for line in ["file ls p", "file ls -l p", "file ls p --long"] {
            assert!(takes(line), "{line}");
        }
        for line in [
            "file",
            "file ls",
            "file ls p q",
            "file cat p",
            "ls file p",
            "file ls p -l -l",
            "file ls p --lon",
            "file ls p --long=1",
            "file ls p -lx",
            "file ls p -h",
            "file ls p --",
            "file ls -- p",
            "file ls p -",
            "file ls -1",
            "--json file ls p",
            "file --json ls p",
            // Two spaces: an empty argument.
            "file ls ",
        ] {
            assert!(!takes(line), "{line}");
        }
    }

    #[test]
    fn arguments_are_logged_by_their_python_names() {
        let named = |line: &str| -> Vec<String> {
            let args: Vec<String> = line.split(' ').map(str::to_string).collect();
            SAMPLE
                .named(&args)
                .into_iter()
                .map(|(name, value)| match value {
                    Arg::Text(text) => format!("{name}={text}"),
                    Arg::Given => name.to_string(),
                })
                .collect()
        };
        assert_eq!(named("file ls p"), ["project=p"]);
        assert_eq!(named("file ls -l p --long"), ["project=p", "long"]);
    }

    /// Python replaces the value of any argument whose name holds one of
    /// these, and leaves some out. The port does neither, so nothing on
    /// the list may have one: add that here before listing the command.
    #[test]
    fn nothing_listed_has_an_argument_python_would_hide() {
        const HIDDEN: &[&str] = &[
            "secret",
            "password",
            "passwd",
            "token",
            "apikey",
            "api_key",
            "credential",
            "private",
            "passphrase",
            "content",
            "body",
            "message",
            "value",
        ];
        const LEFT_OUT: &[&str] = &["command", "func", "handler", "json", "project_dir"];
        for route in LIST {
            let switches = route.switches.iter().map(|(_, name)| name);
            for name in route.positionals.iter().chain(switches) {
                assert!(!HIDDEN.iter().any(|h| name.contains(h)), "{name}");
                assert!(!LEFT_OUT.contains(name), "{name}");
                assert!(!name.ends_with("_command") && !name.ends_with("_subcommand"));
            }
        }
    }

    /// Set at all is set, the empty value included.
    #[test]
    fn each_environment_the_port_does_not_share_goes_to_python() {
        let args: Vec<OsString> = ["file", "cat", "p", "f"].map(OsString::from).into();
        let with = |vars: &[(&str, &str)]| {
            let vars: Vec<(String, OsString)> = vars
                .iter()
                .map(|(k, v)| (k.to_string(), OsString::from(v)))
                .collect();
            ours(&args, |name| {
                vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
            })
            .is_some()
        };
        assert!(with(&[("HOME", "/h")]));
        assert!(with(&[("TEMPLEDB_PATH", "/x.sqlite")]));
        assert!(with(&[("HOME", "/h"), ("TEMPLEDB_SESSION", "s")]));
        for name in OPT_OUTS {
            assert!(!with(&[("HOME", "/h"), (name, "1")]), "{name}");
            assert!(!with(&[("HOME", "/h"), (name, "")]), "{name} empty");
        }
        assert!(!with(&[]));
        assert!(!with(&[("HOME", "")]));
        assert!(!with(&[("HOME", "/h"), ("TEMPLEDB_PATH", "")]));
    }

    #[test]
    fn a_launcher_that_cannot_be_right_is_an_error() {
        let given = |p: &str| Some(OsString::from(p));
        let real = "/proc/self/exe";
        assert_eq!(launcher(given(real), None, None), Ok(real.into()));
        assert_eq!(launcher(None, Some(real), None), Ok(real.into()));
        assert_eq!(launcher(given(""), Some(real), None), Ok(real.into()));
        assert!(launcher(None, None, None).is_err());
        assert!(launcher(None, Some(""), None).is_err());
        assert!(launcher(given("templedb"), Some(real), None).is_err());
        // The override is wrong, so the built-in one is not used.
        assert!(launcher(given("/no/such/file"), Some(real), None).is_err());
        assert!(launcher(given(real), None, Some(real.into())).is_err());
    }

    #[test]
    fn only_the_installed_names_are_the_front_door() {
        for name in ["templedb", "tdb", "/nix/store/x/bin/templedb"] {
            assert!(is_front_door(Some(&name.into())), "{name}");
        }
        for name in ["templedb-rs", "./templedb-rs", "/templedb/templedb-rs", ""] {
            assert!(!is_front_door(Some(&name.into())), "{name}");
        }
        assert!(!is_front_door(None));
    }
}
