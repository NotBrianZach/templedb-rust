//! Which VCS session a command is running in.
//!
//! Python's `VcsService.get_current_session()`, in its order:
//!
//! | source | matches a live session by |
//! |---|---|
//! | `--session <id\|name>` | id, or name; the environment is not read |
//! | `TEMPLEDB_SESSION_ID` | id |
//! | `TEMPLEDB_SESSION` | author, host and name |
//! | `os.getsid(0)`, then `os.getppid()` | author, host and pid, started within a day |
//!
//! An id that names no live session is an error. For the other two Python
//! **opens a session** when none matches, and this port does not:
//!
//! * A read ([`resolve`]) answers `None`. A session opened this moment
//!   would own nothing, so the answer is the same and only the row Python
//!   leaves behind is missing.
//! * A write ([`resolve_tx`]) refuses a *name* that matches nothing,
//!   because the caller said whose work it is. With nothing named it
//!   answers `None` and the command decides.
//!
//! `CheckoutRepository.current_session_id()` is a different function,
//! with no author, host or pid in it: [`crate::current_checkout_session`].

use crate::clock::{julian_day_ms, timestamp_of_ms, Clock};
use crate::dialect::Dialect;
use crate::store::Store;
use crate::value::Value;
use anyhow::{bail, Context, Result};
use std::fmt;

/// The variable naming a session by id.
pub const SESSION_ID_ENV: &str = "TEMPLEDB_SESSION_ID";

/// The variable naming a session by name. Every agent shell sets it.
pub const SESSION_NAME_ENV: &str = "TEMPLEDB_SESSION";

/// A `vcs_sessions.id` that was live when it was resolved.
///
/// There is no public constructor, so holding one means a function here
/// or [`crate::current_checkout_session`] found the live row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionId(i64);

impl SessionId {
    /// The id, for the one thing that needs it: a query parameter.
    pub fn get(self) -> i64 {
        self.0
    }

    /// An id this crate has just confirmed names a row with
    /// `ended_at IS NULL`.
    pub(crate) const fn from_live_row(id: i64) -> Self {
        SessionId(id)
    }

    /// A `SessionId` without a lookup behind it, for this crate's tests.
    #[cfg(test)]
    pub(crate) const fn in_test(id: i64) -> Self {
        SessionId(id)
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// What the caller asked for, before any database is consulted. The
/// string is where it came from, so a refusal can name it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    Id(&'static str, i64),
    Name(&'static str, String),
    /// Nothing was named: the session of this terminal, if it has one.
    Terminal,
}

/// Python's precedence and parsing. All three are stripped, and an empty
/// value is an unset one.
///
/// The flag is an id when `isdigit()` and a name otherwise, where the
/// variable goes through `int()`. So `--session -5` is a name and
/// `TEMPLEDB_SESSION_ID=-5` an id that matches no row. `isdigit()` is
/// also true of non-ASCII digits, which are a name here.
fn asked(pin: Option<&str>, id: Option<&str>, name: Option<&str>) -> Result<Asked> {
    if let Some(flag) = stripped(pin) {
        if !flag.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(Asked::Name("--session", flag.to_string()));
        }
        return Ok(Asked::Id("--session", integer("--session", flag)?));
    }
    if let Some(id) = stripped(id) {
        return Ok(Asked::Id(SESSION_ID_ENV, integer(SESSION_ID_ENV, id)?));
    }
    Ok(match stripped(name) {
        Some(name) => Asked::Name(SESSION_NAME_ENV, name.to_string()),
        None => Asked::Terminal,
    })
}

/// `str.strip()`, whose whitespace includes four separators Rust's does
/// not, and `None` for what is left empty.
fn stripped(value: Option<&str>) -> Option<&str> {
    value
        .map(|v| v.trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)))
        .filter(|v| !v.is_empty())
}

/// The message is Python's, byte for byte, except for its rare quoting
/// of a value that itself holds a single quote.
fn integer(origin: &str, raw: &str) -> Result<i64> {
    raw.parse()
        .map_err(|_| anyhow::anyhow!("{origin} must be an integer, got '{raw}'"))
}

/// Who is asking: what Python compares a session's row with.
struct Caller {
    author: String,
    host: String,
    /// The session leader, and the parent. The same for every command in
    /// one terminal, and for one inside `$(...)`.
    pids: [i64; 2],
    /// A terminal's session is only its own for a day: pids are reused.
    since: String,
}

impl Caller {
    fn here() -> Result<Caller> {
        let now = Clock::from_env()?.now_timestamp();
        let now = julian_day_ms(&now).context("the clock's own timestamp")?;
        // SAFETY: neither takes a pointer. `getsid` returns -1 on
        // failure, which matches no row, and the parent is tried next.
        let pids = unsafe { [libc::getsid(0), libc::getppid()] };
        Ok(Caller {
            author: author()?,
            host: hostname(),
            pids: pids.map(i64::from),
            since: timestamp_of_ms(now - 86_400_000),
        })
    }
}

/// `VcsService._resolve_author`: `TEMPLEDB_AUTHOR`, then git, then the
/// word `unknown`.
fn author() -> Result<String> {
    let named = variable("TEMPLEDB_AUTHOR")?;
    if let Some(named) = stripped(named.as_deref()) {
        return Ok(named.to_string());
    }
    Ok(git_user_name().unwrap_or_else(|| "unknown".to_string()))
}

/// `git config user.name`, or `None` when there is no git or no name.
pub fn git_user_name() -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["config", "user.name"])
        .output()
        .ok()?;
    let name = String::from_utf8(out.stdout).ok()?;
    stripped(Some(&name)).map(str::to_string)
}

/// `socket.gethostname()`, or empty where Python would raise.
pub fn hostname() -> String {
    // HOST_NAME_MAX is 64 on Linux. A name that did not fit may come
    // back without a NUL, so the end is searched for.
    let mut buf = [0u8; 256];
    // SAFETY: the pointer and length describe `buf` exactly.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast::<libc::c_char>(), buf.len()) };
    if rc != 0 {
        return String::new();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

/// A variable, with a value that is not text refused: ignoring it would
/// answer for a different session.
fn variable(name: &str) -> Result<Option<String>> {
    match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(raw)) => bail!("{name} is not text: {raw:?}"),
    }
}

/// [`asked`], of this process.
fn asked_here(pin: Option<&str>) -> Result<Asked> {
    let id = variable(SESSION_ID_ENV)?;
    let name = variable(SESSION_NAME_ENV)?;
    asked(pin, id.as_deref(), name.as_deref())
}

/// Run one lookup of a session's id. The two kinds of connection differ
/// in this and nothing else.
type Lookup<'a> = dyn FnMut(&str, &[Value]) -> Result<Option<i64>> + 'a;

/// The live session that was asked for, if there is one.
///
/// The newest of several, by id. `caller` is asked only when it is
/// needed, because it runs git.
fn find(
    asked: &Asked,
    caller: &dyn Fn() -> Result<Caller>,
    lookup: &mut Lookup,
) -> Result<Option<SessionId>> {
    let found = match asked {
        Asked::Id(_, id) => lookup(
            "SELECT id FROM vcs_sessions WHERE id = ?1 AND ended_at IS NULL",
            &[Value::from(*id)],
        )?,
        Asked::Name(_, name) => {
            let caller = caller()?;
            lookup(
                "SELECT id FROM vcs_sessions
                  WHERE ended_at IS NULL AND author = ?1 AND host = ?2 AND name = ?3
                  ORDER BY id DESC LIMIT 1",
                &[
                    Value::from(caller.author),
                    Value::from(caller.host),
                    Value::from(name.as_str()),
                ],
            )?
        }
        Asked::Terminal => {
            let caller = caller()?;
            let mut found = None;
            for pid in caller.pids {
                found = lookup(
                    "SELECT id FROM vcs_sessions
                      WHERE ended_at IS NULL AND author = ?1 AND host = ?2 AND pid = ?3
                        AND started_at > ?4
                      ORDER BY id DESC LIMIT 1",
                    &[
                        Value::from(caller.author.as_str()),
                        Value::from(caller.host.as_str()),
                        Value::from(pid),
                        Value::from(caller.since.as_str()),
                    ],
                )?;
                if found.is_some() {
                    break;
                }
            }
            found
        }
    };
    Ok(found.map(SessionId))
}

/// The caller's session, for a read.
///
/// `None` means there is none yet, so nothing is staged or committed in
/// it. `Err` is an id that names no live session, with Python's exit
/// status 1 and the first line of its message.
pub fn resolve(store: &dyn Store, pin: Option<&str>) -> Result<Option<SessionId>> {
    resolve_as(store, &asked_here(pin)?, &Caller::here)
}

fn resolve_as(
    store: &dyn Store,
    asked: &Asked,
    caller: &dyn Fn() -> Result<Caller>,
) -> Result<Option<SessionId>> {
    let found = find(asked, caller, &mut |sql, params| {
        let row = store
            .query_opt(sql, params)
            .context("looking up the session")?;
        row.map(|r| r.get_i64(0)).transpose()
    })?;
    match (found, asked) {
        (None, Asked::Id(origin, id)) => bail!(
            "{origin}={id} references no live session\n\
             Pick a live id from `templedb vcs session list --active`, or unset it."
        ),
        _ => Ok(found),
    }
}

/// The caller's session, for a write: looked up in the write target and
/// inside its transaction, so the liveness checked is that of the row the
/// write will name.
pub fn resolve_tx(
    tx: &mut postgres::Transaction<'_>,
    pin: Option<&str>,
) -> Result<Option<SessionId>> {
    resolve_tx_as(tx, &asked_here(pin)?, &Caller::here)
}

/// [`resolve_tx`] from `TEMPLEDB_SESSION_ID` alone, which is all that
/// Python's `intent create` reads.
pub fn resolve_id_tx(tx: &mut postgres::Transaction<'_>) -> Result<Option<SessionId>> {
    match asked(None, variable(SESSION_ID_ENV)?.as_deref(), None)? {
        Asked::Terminal => Ok(None),
        id => resolve_tx_as(tx, &id, &Caller::here),
    }
}

fn resolve_tx_as(
    tx: &mut postgres::Transaction<'_>,
    asked: &Asked,
    caller: &dyn Fn() -> Result<Caller>,
) -> Result<Option<SessionId>> {
    let found = find(asked, caller, &mut |sql, params| {
        let params: Vec<&(dyn postgres::types::ToSql + Sync)> = params
            .iter()
            .map(|v| v as &(dyn postgres::types::ToSql + Sync))
            .collect();
        let row = tx
            .query_opt(&Dialect::Postgres.bind(sql)?, &params)
            .context("looking up the session in the write target")?;
        Ok(row.map(|r| r.get(0)))
    })?;
    match (found, asked) {
        (None, Asked::Id(origin, id)) => bail!(
            "{origin}={id} references no live session in the write target\n\
             Pick a live id from `templedb vcs session list --active`. Unsetting \
             it is not the same as fixing it: what a write with no session does \
             depends on the write."
        ),
        (None, Asked::Name(origin, name)) => bail!(
            "{origin}={name} names no live session of yours in the write target\n\
             Python would open one here and this port does not yet. Start it with \
             `templedb vcs session start --name <name>`. Nothing has been written."
        ),
        _ => Ok(found),
    }
}

/// `--session <id|name>` as a command-line argument, resolved strictly.
///
/// Python's `VcsCommands._resolve_session_strict`, which `vcs diff
/// --staged` grew on 2026-12-03 and is so far its only caller. Distinct
/// from [`resolve`] in two ways that both matter:
///
/// * **A name is anybody's.** It is matched without the author and the
///   host, and the newest by `started_at` wins.
/// * **It cannot return `None`.** `resolve` answers "no session was
///   named", because for its callers that is a legitimate state. Here
///   the caller named one, so the only two answers are a live id and a
///   refusal, which is Python's rule too: the docstring says "never creating one" and the
///   reason it gives is that a typo would otherwise open a junk session
///   and then report "No staged changes" about a session a millisecond
///   old.
///
/// An **empty** value is not this function's business and never reaches
/// it. Python tests `if session_filter`, so `--session ''` is *absent*
/// rather than a name that matches nothing; the CLI applies that
/// truthiness before calling, the same way the renderers do.
///
/// # One deliberate divergence: which strings are ids
///
/// Python branches on `value.isdigit()` and then calls `int(value)`,
/// and those two are **not the same set**. `str.isdigit()` accepts any
/// character with a Unicode digit property; `int()` accepts only
/// decimal ones. Measured 2026-12-04 through the shipping `templedb`
/// against a generated database:
///
/// | `--session` | Python | this port |
/// |---|---|---|
/// | `7` | id 7 | id 7 |
/// | `٧` (U+0667, Nd) | **id 7**, header `(session ٧, id 7)` | refused as a name |
/// | `²` (U+00B2, digit not decimal) | **crashes**: `Error: invalid literal for int() with base 10: '²'` | refused as a name |
///
/// The middle row is a stdout divergence and is stated rather than
/// hidden. Reproducing it needs the Unicode decimal *value* of an
/// arbitrary `Nd` code point, which `std` does not expose —
/// `char::to_digit` handles ASCII and the Latin letters and nothing
/// else — so faithfulness here costs a 60-block table for a form no
/// caller has. Live exposure is zero in both directions: no live
/// session's `name` is a non-ASCII numeral, so the name branch finds
/// nothing and the refusal is the whole answer.
///
/// The third row is an upstream bug this port declines to copy, and the
/// *contract* still agrees: exit 1 and nothing on stdout on both sides.
/// Only the stderr text differs, and the sweep compares stdout and the
/// exit code.
pub fn resolve_strict(store: &dyn Store, value: &str) -> Result<SessionId> {
    // `!is_empty()` because `"".bytes().all(..)` is vacuously true and
    // would make the empty string an id of no digits. The CLI filters
    // empty out before calling; this is the second line of defence, not
    // the first.
    let row = if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        // `parse` and not `unwrap`: all-ASCII-digits still overflows an
        // i64 at twenty characters, and Python's `int` is unbounded, so
        // a value too long to be an id is a value that names no row.
        // Falling to the name branch would be wrong — Python asks about
        // the id — so it is a refusal with no query behind it.
        match value.parse::<i64>() {
            Ok(id) => store
                .query_opt(
                    "SELECT id FROM vcs_sessions WHERE id = ?1 AND ended_at IS NULL",
                    &[Value::from(id)],
                )
                .context("resolving --session by id")?,
            Err(_) => None,
        }
    } else {
        // `ORDER BY started_at DESC LIMIT 1` with no tie-break, which
        // is Python's and is left alone for the reason
        // `current_session` gives one module over: `name` is unique in
        // practice because `vcs session start --name` is how a row gets
        // one, and a tie-break here would be a divergence with no
        // measurement behind it.
        store
            .query_opt(
                "SELECT id FROM vcs_sessions
                  WHERE name = ?1 AND ended_at IS NULL
                  ORDER BY started_at DESC LIMIT 1",
                &[Value::from(value)],
            )
            .context("resolving --session by name")?
    };
    match row {
        Some(row) => Ok(SessionId::from_live_row(row.get_i64(0)?)),
        // Python's first line exactly. Its `solution=` keyword carries
        // the second and third, and its CLI prints neither — the hint
        // written and thrown away that [`lookup`] notes above — so they
        // are this port's, on stderr, where the sweep does not compare
        // them and a caller still gets them.
        None => bail!(
            "--session={value} references no live session\n\
             Pick a live one from `templedb vcs session list --active`, or start it \
             with `templedb vcs session start --name <name>`."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixture's sessions, `testdb.rs`: 7, 9 and 10 are live, 8 and
    /// 11 have ended, and 10 is `alpha-work` of `ann` on `here`.
    fn ann() -> Result<Caller> {
        caller("ann", "here", [0, 0])
    }

    fn caller(author: &str, host: &str, pids: [i64; 2]) -> Result<Caller> {
        Ok(Caller {
            author: author.to_string(),
            host: host.to_string(),
            pids,
            since: "2026-10-03 12:00:00".to_string(),
        })
    }

    fn nobody() -> Result<Caller> {
        panic!("an id does not need to know who is asking")
    }

    fn name(name: &str) -> Asked {
        Asked::Name(SESSION_NAME_ENV, name.to_string())
    }

    #[test]
    fn the_flag_then_the_id_then_the_name_then_the_terminal() {
        let (a, b, c) = (Some("55"), Some("1163"), Some("agent"));
        let id = |origin, id| Asked::Id(origin, id);
        assert_eq!(asked(a, b, c).unwrap(), id("--session", 55));
        assert_eq!(asked(None, b, c).unwrap(), id(SESSION_ID_ENV, 1163));
        assert_eq!(asked(None, None, c).unwrap(), name("agent"));
        assert_eq!(asked(None, None, None).unwrap(), Asked::Terminal);
        // A flag hides the environment even when that is unusable.
        assert_eq!(asked(a, Some("x"), None).unwrap(), id("--session", 55));
    }

    /// Python strips all three and tests the result for truth.
    #[test]
    fn a_blank_value_reads_as_unset() {
        for blank in ["", "   ", "\t\n", "\x1c\x1f"] {
            let blank = Some(blank);
            assert_eq!(asked(blank, blank, blank).unwrap(), Asked::Terminal);
            assert_eq!(asked(blank, blank, Some(" n ")).unwrap(), name("n"));
            assert_eq!(
                asked(blank, Some(" 12 "), Some("n")).unwrap(),
                Asked::Id(SESSION_ID_ENV, 12)
            );
        }
    }

    /// `"-5".isdigit()` is false and `int("-5")` is not an error.
    #[test]
    fn a_sign_means_different_things_to_the_flag_and_the_variable() {
        assert_eq!(
            asked(Some("-5"), None, None).unwrap(),
            Asked::Name("--session", "-5".to_string())
        );
        assert_eq!(
            asked(None, Some("-5"), None).unwrap(),
            Asked::Id(SESSION_ID_ENV, -5)
        );
    }

    /// Python's own wording, compared whole. The name is not a fallback
    /// for an id that is not a number.
    #[test]
    fn a_non_integer_variable_is_an_error_naming_the_variable() {
        let err = asked(None, Some("notanint"), Some("agent")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "TEMPLEDB_SESSION_ID must be an integer, got 'notanint'"
        );
        assert_eq!(crate::code_of(&err), crate::USAGE);
    }

    #[test]
    fn an_id_has_to_be_live() {
        let c = crate::testdb::fixture();
        for origin in ["--session", SESSION_ID_ENV] {
            let live = resolve_as(&c, &Asked::Id(origin, 7), &nobody).unwrap();
            assert_eq!(live, Some(SessionId(7)));
            for id in [8, 99999] {
                let err = resolve_as(&c, &Asked::Id(origin, id), &nobody).unwrap_err();
                let start = format!("{origin}={id} references no live session\n");
                assert!(err.to_string().starts_with(&start), "{err}");
                assert_eq!(crate::code_of(&err), crate::USAGE);
            }
        }
    }

    /// Two people, or two machines, may use one name.
    #[test]
    fn a_name_is_the_callers_own_live_session() {
        let c = crate::testdb::fixture();
        let find = |n: &str, who: &dyn Fn() -> Result<Caller>| {
            resolve_as(&c, &name(n), who).unwrap().map(SessionId::get)
        };
        assert_eq!(find("alpha-work", &ann), Some(10));
        assert_eq!(find("finished", &ann), None);
        assert_eq!(find("no-such-name", &ann), None);
        assert_eq!(find("alpha-work", &|| caller("bob", "here", [0, 0])), None);
        assert_eq!(find("alpha-work", &|| caller("ann", "there", [0, 0])), None);
    }

    /// 9 has pid 900 and is older than `since`; 10 has 1000; the ended 11
    /// has 1100.
    #[test]
    fn a_terminal_is_its_leaders_session_and_then_its_parents() {
        let c = crate::testdb::fixture();
        let find = |pids| {
            resolve_as(&c, &Asked::Terminal, &|| caller("ann", "here", pids))
                .unwrap()
                .map(SessionId::get)
        };
        assert_eq!(find([1000, 1]), Some(10));
        assert_eq!(find([1, 1000]), Some(10));
        assert_eq!(find([1, 2]), None);
        assert_eq!(find([1100, 1100]), None, "ended");
        assert_eq!(find([900, 900]), None, "started over a day ago");
    }

    /// `resolve_strict` takes an id or a live name, and liveness is the
    /// predicate on both branches.
    ///
    /// The fixture's five sessions are what makes this checkable
    /// without a second fixture: 7, 9 and 10 are live, 8 and 11 have an
    /// `ended_at`, and 10 is the only live one with a name.
    #[test]
    fn a_strict_resolve_takes_an_id_or_a_live_name() {
        let c = crate::testdb::fixture();
        assert_eq!(resolve_strict(&c, "10").unwrap(), SessionId(10));
        assert_eq!(resolve_strict(&c, "alpha-work").unwrap(), SessionId(10));
        // Leading zeros are an id, because `int('007')` is 7 and so is
        // `"007".parse()`.
        assert_eq!(resolve_strict(&c, "007").unwrap(), SessionId(7));
    }

    /// An ended session is refused on both branches, not silently
    /// resolved.
    ///
    /// The id half is the one with history behind it: Python's *other*
    /// lookup accepted an ended session until 2026-10-07, which is the
    /// bug [`lookup`]'s comment records. `_resolve_session_strict`
    /// arrived after that and has always carried `ended_at IS NULL`.
    #[test]
    fn a_strict_resolve_refuses_an_ended_session() {
        let c = crate::testdb::fixture();
        for value in ["8", "11", "finished", "no-such-name"] {
            let e = resolve_strict(&c, value).unwrap_err();
            assert!(
                format!("{e}").contains("references no live session"),
                "{value} was not refused with Python's wording: {e}"
            );
            assert_eq!(crate::code_of(&e), crate::USAGE);
        }
    }

    /// Which strings are ids, including the two cases where this port
    /// and Python disagree.
    ///
    /// Both of the last two are *refusals* here. Python's `isdigit()`
    /// accepts them as ids and then its `int()` either resolves one
    /// (U+0667) or crashes (U+00B2) — measured 2026-12-04 and written
    /// up on [`resolve_strict`]. Pinned as a test rather than left to
    /// prose because a later "tidy-up" reaching for `char::is_numeric`
    /// would silently take U+0667 into the id branch and then refuse to
    /// parse it, which is a third behaviour neither side has.
    #[test]
    fn only_ascii_digits_are_an_id() {
        let c = crate::testdb::fixture();
        // A name that merely looks numeric is still a name, and no live
        // row has it, so the refusal is the answer on both sides.
        assert!(resolve_strict(&c, " 10").is_err());
        assert!(resolve_strict(&c, "10x").is_err());
        assert!(resolve_strict(&c, "").is_err());
        // An id too long for an i64 is refused without falling through
        // to the name branch: Python asks about the id.
        assert!(resolve_strict(&c, "99999999999999999999").is_err());
        // U+0667 ARABIC-INDIC DIGIT SEVEN. Python resolves this to
        // session 7; this port treats it as a name.
        assert!(resolve_strict(&c, "\u{667}").is_err());
        // U+00B2 SUPERSCRIPT TWO. Python crashes on it.
        assert!(resolve_strict(&c, "\u{b2}").is_err());
    }
}
