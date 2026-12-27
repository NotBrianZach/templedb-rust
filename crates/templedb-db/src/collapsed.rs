//! What the shell deleted from a one-line `-m`, recovered from the
//! shell itself.
//!
//! Upstream's `collapsed_expansion` in `cli/commit_message.py`, with the
//! two functions under it and the part of CPython's `shlex` they need.
//! A backtick span in a double-quoted message is run as a command and
//! replaced by its output, which for a quoted identifier is nothing. By
//! the time argv exists the word is gone, but the shell that removed it
//! is this process's parent and holds its `-c` string **unexpanded** in
//! `/proc/<ppid>/cmdline`.
//!
//! What is detected is *loss*, not expansion. If deleting every
//! expansion from an argument in that string yields exactly what argv
//! holds, then every one of them produced nothing. `-m "bump to
//! $(git rev-parse --short HEAD)"` produces text, so the equality fails
//! and the message goes through. That is why there is no opt-out flag.
//!
//! # No evidence means no opinion
//!
//! Every way of not finding the original answers `None`: no `/proc`, a
//! parent that is not a shell, an interactive shell, a string `shlex`
//! cannot read. A miss costs a detection and never refuses a good
//! message.
//!
//! **The misses are upstream's and are reproduced.** The largest is the
//! plainest invocation: given `bash -c 'templedb … -m "…"'`, bash
//! `exec`s its last command instead of forking, so the shell is no
//! longer the parent. README step 93 has the measured list, and
//! `message_parity.rs` holds both sides to it.

use regex::Regex;
use std::sync::OnceLock;

/// Upstream's `_SHELLS`. Matched against the basename of the parent's
/// `argv[0]`, so a login shell's `-bash` is not one of them.
const SHELLS: [&str; 7] = ["bash", "sh", "dash", "zsh", "ksh", "mksh", "busybox"];

/// Upstream's `_EXPANSION`: both command substitutions and both
/// parameter expansions. A nested `$( $() )` is not matched as a whole,
/// which upstream chose knowingly.
fn expansion() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"`[^`]*`|\$\([^()]*\)|\$\{[^}]*\}|\$[A-Za-z_][A-Za-z0-9_]*")
            .expect("a literal pattern")
    })
}

/// Upstream's `_DQ_ESCAPE`: what bash unescapes inside double quotes and
/// `shlex` leaves alone.
fn dq_escape() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"\\([`$"\\])"#).expect("a literal pattern"))
}

/// CPython's `shlex.split(s)`, or `None` where it raises `ValueError`.
///
/// Its `read_token` in the one configuration `split` uses: POSIX rules,
/// `whitespace_split` on, no comment character. Not a shell's own
/// splitting, and the differences are load-bearing: `;`, `&` and `)` are
/// ordinary characters here, so `-m "x";` yields the token `x;`, and a
/// backslash before a newline keeps the newline.
pub fn shlex_split(s: &str) -> Option<Vec<String>> {
    /// `shlex.state`, less the end-of-input state.
    enum State {
        /// Between tokens.
        Blank,
        /// Inside a word, outside any quotes.
        Word,
        /// Inside `'…'` or `"…"`.
        Quoted(char),
        /// After a backslash: `Some('"')` inside double quotes, else
        /// `None`.
        Escaped(Option<char>),
    }
    let mut tokens = Vec::new();
    let mut token = String::new();
    // An empty token counts only if something in it was quoted, which is
    // how `''` is an argument and a run of blanks is not.
    let mut quoted = false;
    let mut state = State::Blank;
    for c in s.chars() {
        state = match state {
            State::Blank | State::Word => match c {
                ' ' | '\t' | '\r' | '\n' => {
                    if quoted || !token.is_empty() {
                        tokens.push(std::mem::take(&mut token));
                        quoted = false;
                    }
                    State::Blank
                }
                '\\' => State::Escaped(None),
                '\'' | '"' => State::Quoted(c),
                _ => {
                    token.push(c);
                    State::Word
                }
            },
            State::Quoted(q) => {
                quoted = true;
                if c == q {
                    State::Word
                } else if c == '\\' && q == '"' {
                    State::Escaped(Some(q))
                } else {
                    token.push(c);
                    State::Quoted(q)
                }
            }
            State::Escaped(within) => {
                // Inside double quotes a backslash escapes only itself
                // and the quote; before anything else it is kept.
                if within.is_some() && c != '\\' && Some(c) != within {
                    token.push('\\');
                }
                token.push(c);
                match within {
                    Some(q) => State::Quoted(q),
                    None => State::Word,
                }
            }
        };
    }
    match state {
        // "No closing quotation" and "No escaped character".
        State::Quoted(_) | State::Escaped(_) => return None,
        State::Blank | State::Word => {}
    }
    if quoted || !token.is_empty() {
        tokens.push(token);
    }
    Some(tokens)
}

/// Every `-m` argument in the raw command line, unexpanded. Upstream's
/// `_inline_arguments`.
///
/// Recursive because the command is often one token of a wrapper:
/// `eval '…'`, `ssh host '…'`, `bash -c '…'`. A false candidate is
/// harmless, since the caller demands an exact match.
fn inline_arguments(raw_command: &str, depth: usize) -> Vec<String> {
    if depth > 3 {
        return Vec::new();
    }
    let Some(tokens) = shlex_split(raw_command) else {
        return Vec::new();
    };
    let mut found: Vec<String> = tokens
        .windows(2)
        .filter(|w| w[0] == "-m" || w[0] == "--message")
        .map(|w| w[1].clone())
        .collect();
    for token in &tokens {
        if (token.contains("-m ") || token.contains("--message ")) && token != raw_command {
            found.extend(inline_arguments(token, depth + 1));
        }
    }
    found
}

/// The argument as it was written, if the shell replaced part of it with
/// nothing; `None` if nothing was lost or there is no evidence.
///
/// A candidate that arrived intact, in either spelling, answers `None`
/// for the whole line: with several commands on it there is no telling
/// which is this one, and upstream lets the clean one vouch.
pub fn collapsed_expansion(inline: &str, raw_command: Option<&str>) -> Option<String> {
    let raw_command = raw_command.filter(|raw| !raw.is_empty())?;
    if inline.is_empty() {
        return None;
    }
    let candidates = inline_arguments(raw_command, 0);
    if candidates
        .iter()
        .any(|raw| raw == inline || dq_escape().replace_all(raw, "$1") == inline)
    {
        return None;
    }
    candidates
        .into_iter()
        .find(|raw| expansion().is_match(raw) && expansion().replace_all(raw, "") == inline)
}

/// The `-c` string in a `/proc/<pid>/cmdline`, if that process is a
/// shell that was given one.
fn dash_c_of(cmdline: &[u8]) -> Option<String> {
    let argv: Vec<String> = cmdline
        .split(|b| *b == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect();
    let name = argv.first()?.rsplit('/').next()?;
    if !SHELLS.contains(&name) {
        return None;
    }
    let at = argv.iter().position(|arg| arg == "-c")?;
    argv.get(at + 1).cloned()
}

/// The parent shell's unexpanded `-c` string. Upstream's
/// `_raw_shell_command`.
pub fn raw_shell_command() -> Option<String> {
    let ppid = std::os::unix::process::parent_id();
    dash_c_of(&std::fs::read(format!("/proc/{ppid}/cmdline")).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `shlex`'s own corners, each one a rule a shell does not share or
    /// a tidier splitter would lose. `message_parity.rs` compares the
    /// function with CPython's over a generated corpus; this is the part
    /// that runs without an interpreter.
    #[test]
    fn splits_as_shlex_does_and_not_as_a_shell_does() {
        let split = |s: &str| shlex_split(s).map(|t| t.join("|"));
        for (input, want) in [
            ("a  b\tc\nd", Some("a|b|c|d")),
            ("", Some("")),
            (r#"-m "x"; exit"#, Some("-m|x;|exit")),
            (r#"a '' b"#, Some("a||b")),
            (r#"a"b c"d"#, Some("ab cd")),
            (r#""a\`b\"c\\d""#, Some(r#"a\`b"c\d"#)),
            (r#"'a\b'"#, Some(r"a\b")),
            (r"a\ b", Some("a b")),
            ("a\\\nb", Some("a\nb")),
            ("a # b", Some("a|#|b")),
            ("'open", None),
            ("end\\", None),
        ] {
            assert_eq!(split(input).as_deref(), want, "{input:?}");
        }
    }

    /// Loss is refused and expansion is not, which is the distinction
    /// the detector exists to draw.
    #[test]
    fn only_a_span_that_produced_nothing_is_a_loss() {
        let lost = |inline: &str, raw: &str| collapsed_expansion(inline, Some(raw));
        assert_eq!(
            lost("see  now", r#"t -m "see `vcs commit` now""#).as_deref(),
            Some("see `vcs commit` now")
        );
        assert_eq!(
            lost("to  now", r#"t --message "to $HOST now""#).as_deref(),
            Some("to $HOST now")
        );
        // Produced text, so it was wanted.
        assert_eq!(lost("bump to a1b2", r#"t -m "bump to $(rev)""#), None);
        // One of two produced text: still not a loss, upstream's rule.
        assert_eq!(lost("a X b ", r#"t -m "a $(x) b $Y""#), None);
        // Both safe spellings.
        assert_eq!(lost("see `x`", "t -m 'see `x`'"), None);
        assert_eq!(lost("see `x`", r#"t -m "see \`x\`""#), None);
        // A clean sibling vouches for the line.
        assert_eq!(lost("b", r#"t -m "b`x`" && t -m "b""#), None);
        // And vouches in the escaped spelling. The one case where that
        // rule decides: on its own, an escaped span fails the equality.
        assert_eq!(lost("a $1", r#"t -m "a $1`x`" && t -m "a \$1""#), None);
        assert_eq!(collapsed_expansion("anything", None), None);
        assert_eq!(collapsed_expansion("", Some(r#"t -m "`x`""#)), None);
    }

    /// The wrapper is the setting that motivated upstream's recursion,
    /// and the bound is what stops a pathological nest.
    #[test]
    fn a_wrapped_command_line_is_searched_to_a_bounded_depth() {
        let mut raw = String::from(r#"t -m "see `x` now""#);
        for depth in 0..6 {
            let want = (depth <= 3).then(|| "see `x` now".to_string());
            assert_eq!(collapsed_expansion("see  now", Some(&raw)), want, "{depth}");
            let escaped = raw.replace('\\', r"\\").replace('"', "\\\"");
            raw = format!("eval \"{escaped}\"");
        }
    }

    #[test]
    fn only_a_shell_given_a_command_string_is_evidence() {
        let of = |argv: &[u8]| dash_c_of(argv);
        assert_eq!(of(b"/bin/bash\0-c\0a b\0").as_deref(), Some("a b"));
        assert_eq!(of(b"sh\0-e\0-c\0a\0x\0").as_deref(), Some("a"));
        // An interactive shell, a login shell, `-c` with nothing after
        // it, `-ec`, something that is not a shell, and no argv at all.
        for argv in [
            &b"bash\0"[..],
            b"-bash\0-c\0a\0",
            b"bash\0-c\0",
            b"bash\0-ec\0a\0",
            b"python3\0-c\0a\0",
            b"",
        ] {
            assert_eq!(of(argv), None, "{argv:?}");
        }
    }
}
