//! One row in `command_invocations` for a command the port answered.
//!
//! This is the one thing the port writes to the live database, decided
//! by a person on 2026-12-30. Python's half is
//! `cli/invocation_log.py`, and its three rules hold here: it can never
//! break a command, never make one wait, and never record a secret.

use crate::treecommit::push_json_string;
use anyhow::Result;
use rusqlite::{params, Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

/// A busy database costs a dropped row and not a wait.
const TIMEOUT: Duration = Duration::from_millis(250);
/// In characters, as Python slices.
const MAX_VALUE: usize = 120;
/// All of `args_json` is ASCII, so bytes are characters.
const MAX_JSON: usize = 2048;

/// The value of one argument, under the name Python's parser gives it.
pub enum Arg<'a> {
    Text(&'a str),
    /// A flag that was given.
    Given,
}

pub struct Invocation<'a> {
    /// Dotted, as Python's dispatcher resolves it: `file.cat`.
    pub command: &'a str,
    pub args: Vec<(&'a str, Arg<'a>)>,
    pub exit_code: i32,
    /// The name of the exception Python would have ended with.
    pub error_kind: Option<&'a str>,
    pub duration: Duration,
    pub actor: String,
    pub host: String,
    pub session_id: Option<i64>,
    pub session_name: Option<String>,
}

/// Write the row. The caller ignores the error: a lost row is the
/// designed failure.
///
/// The file has to exist. `synchronous` is NORMAL, which in WAL mode
/// means a power cut can lose the row and nothing else.
pub fn record_invocation(path: &Path, row: &Invocation) -> Result<()> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(TIMEOUT)?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    let project = ["project", "slug", "project_slug"].iter().find_map(|key| {
        row.args.iter().find_map(|(dest, value)| match value {
            Arg::Text(text) if dest == key && !text.is_empty() => Some(cut(text).0),
            _ => None,
        })
    });
    conn.execute(
        "INSERT INTO command_invocations
             (command, args_json, project_slug, exit_code, error_kind,
              duration_ms, actor, host, session_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                 COALESCE(?9, (SELECT id FROM vcs_sessions
                                WHERE name = ?10 AND ended_at IS NULL
                             ORDER BY id DESC LIMIT 1)))",
        params![
            row.command,
            args_json(&row.args),
            project,
            row.exit_code,
            row.error_kind,
            row.duration.as_millis() as i64,
            row.actor,
            row.host,
            row.session_id,
            row.session_name,
        ],
    )?;
    Ok(())
}

/// The first [`MAX_VALUE`] characters, and whether that dropped any.
fn cut(text: &str) -> (&str, bool) {
    match text.char_indices().nth(MAX_VALUE) {
        Some((end, _)) => (&text[..end], true),
        None => (text, false),
    }
}

/// `_shape`: compact JSON, sorted by name, or `None` with no arguments.
///
/// It does not redact. `templedb-cli`'s front door has a test that no
/// command it lists has an argument Python would.
fn args_json(args: &[(&str, Arg)]) -> Option<String> {
    let mut args: Vec<_> = args.iter().collect();
    args.sort_by_key(|(dest, _)| *dest);
    let list = |write: &dyn Fn(&mut String, &(&str, Arg))| {
        let mut out = String::new();
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write(&mut out, arg);
        }
        out
    };
    if args.is_empty() {
        return None;
    }
    let full = list(&|out, (dest, value)| {
        push_json_string(out, dest);
        out.push(':');
        match value {
            Arg::Given => out.push_str("true"),
            Arg::Text(text) => match cut(text) {
                (all, false) => push_json_string(out, all),
                (start, true) => push_json_string(out, &format!("{start}…")),
            },
        }
    });
    if full.len() + 2 <= MAX_JSON {
        return Some(format!("{{{full}}}"));
    }
    let keys = list(&|out, (dest, _)| push_json_string(out, dest));
    Some(format!("{{\"_truncated\":true,\"_keys\":[{keys}]}}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values are what Python's `_shape` gives.
    #[test]
    fn arguments_are_written_as_python_writes_them() {
        let text = |t: &str| args_json(&[("project", Arg::Text(t))]).unwrap();
        assert_eq!(args_json(&[]), None);
        assert_eq!(
            args_json(&[("project", Arg::Text("p")), ("long", Arg::Given)]).unwrap(),
            r#"{"long":true,"project":"p"}"#
        );
        assert_eq!(
            text("é🦀\"\n\u{7f}"),
            r#"{"project":"\u00e9\ud83e\udd80\"\n\u007f"}"#
        );
        let (whole, over) = ("é".repeat(120), "é".repeat(121));
        let escaped = "\\u00e9".repeat(120);
        assert_eq!(text(&whole), format!("{{\"project\":\"{escaped}\"}}"));
        assert_eq!(text(&over), format!("{{\"project\":\"{escaped}\\u2026\"}}"));
        // Two values of 120 crabs are 2,880 characters once escaped.
        let crabs = "🦀".repeat(120);
        assert_eq!(
            args_json(&[
                ("project", Arg::Text(&crabs)),
                ("file_path", Arg::Text(&crabs))
            ])
            .unwrap(),
            r#"{"_truncated":true,"_keys":["file_path","project"]}"#
        );
    }
}
