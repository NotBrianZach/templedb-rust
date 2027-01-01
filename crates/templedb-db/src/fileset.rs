//! `file set` — the port's first write.
//!
//! Chosen by the write-path design document over `vcs commit`, and the
//! reasoning is worth keeping in view: `commit` is "the widest door in
//! the system — workspace scan, three guards, conflict detection with
//! resolution strategies, session head bookkeeping, commit metadata,
//! and per-file writes across four tables". This is one logical change,
//! no workspace scan, no resolution strategies, and its entire effect
//! is visible through read commands the port already verifies byte for
//! byte — `file cat`, `source revisions`, `search content`. That last
//! property is the one that matters, because it is the only
//! verification technique available without new machinery: the document
//! calls it *cross-read*.
//!
//! # What this does NOT do
//!
//! Stated first, because the design document's sharpest finding is that
//! **the guards are the deliverable** — "a port that reproduces the SQL
//! and not these is a regression even if every byte of output matches".
//! This reproduces the SQL and five of the seven guards. The rest are
//! absent, and the writer is behind an opt-in
//! ([`OPT_IN_ENV`](crate::OPT_IN_ENV)) precisely because that is not
//! visible from a command line:
//!
//! | absent | what it protects against |
//! |---|---|
//! | the `--if-match` three-way rebase | Python merges a stale base onto what landed rather than refusing, and the engine it merges with is not a three-way merge — measured 2026-11-18, it agrees with `git merge-file --diff3` on 3 of 11 cases. Refused rather than missing, so `--no-rebase` is accepted and has nothing to switch. See *The rebase this port refuses to do* in the README |
//! | `deploy_stage_runs` | chain observability; outside the subset |
//!
//! Six guards *are* here: `--if-match` optimistic concurrency, the
//! un-delete that revives a soft-deleted row, the mojibake check,
//! `--verify`, the `edit_intents` record, and the auto-stage with
//! `--stage`. Each is below with the incident that produced it.
//!
//! `--commit` is here too, as of 2026-10-29, and it is not a guard: it
//! runs [`crate::commit_staged`] in the write's own transaction. See
//! the CLI for the one place it is stricter than Python's.
//!
//! # Binary content
//!
//! [`Content::Binary`] stores the bytes in `content_blobs.content_blob`
//! under `content_type = 'binary_asset'` with a NULL `content_text`,
//! which is what Python's scanner produces for the same file — so a blob
//! written here and one written by an import are indistinguishable
//! downstream.
//!
//! The reason the branch exists at all is Python's, and it is an
//! incident rather than a completeness argument: reading stdin as *text*
//! made `file set` fail outright on any binary input, which is why
//! `system_config`'s `.authinfo.gpg` could not be stored — and a file
//! that cannot be stored is one `publish materialize` later deletes from
//! the checkout as an untracked stray, which broke a Nix build.
//!
//! Two properties fall out of the branch rather than being chosen:
//!
//! - **The mojibake guard does not run.** Python's `_mojibake_runs`
//!   opens with `if not isinstance(text, str): return []`, so binary
//!   input skips it there too. It would be meaningless anyway — the
//!   guard looks for text that decodes back through Latin-1, and these
//!   bytes are not text.
//! - **`line_count` is 0, not NULL and not a count of `0x0a`.** Python's
//!   comment is the argument: "counting 0x0a bytes would invent a
//!   statistic about a blob".
//!
//! # The auto-stage, and why `--stage` is stricter here
//!
//! Python's auto-stage is **unconditional**: every `file set` upserts a
//! `vcs_working_state` row naming the new hash, owned by the session it
//! resolved, and `--stage` changes `✓ Set <path>` to
//! `✓ Set and staged <path>` and nothing else. So the thing that needs a
//! session over there is a side effect of every write and not the flag.
//!
//! This port cannot resolve a session it was not given — two of Python's
//! seven resolution steps *create* the row — and a NULL
//! `staged_by_session_id` means **unstaged**, not "staged by nobody":
//! `publish`'s guard is `COUNT(*) … IS NOT NULL`, so a NULL-owned row
//! ships nothing while reporting success. See the README's *Why the
//! auto-stage waits for `vcs commit`* for the five readers that agree on
//! that reading.
//!
//! What follows is the one divergence worth stating up front. With a
//! session pinned, this stages on every write, as Python does. Without
//! one it stages nothing and says so, and [`SetOptions::stage`] turns
//! that silence into a refusal — which makes `--stage` *do* something
//! here where it is message-only over there. The README argued against
//! porting the flag for exactly that reason; what changed is that this
//! port has two outcomes to distinguish and Python has one, so a flag
//! that asserts the stage happened is the honest shape. It is
//! [`verify_current`]'s bargain one column over: a caller who needs the
//! effect rather than the attempt says so.
//!
//! # Postgres, not the live SQLite
//!
//! This writes the port's own disposable Postgres. Python keeps sole
//! authority over `~/.local/share/templedb/templedb.sqlite`, which is
//! the arrangement every earlier step of the port was built to
//! preserve. A wrong write here costs a `just mirror-refresh`.

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};

use crate::clock::Clock;
use crate::commit::active_or_default_branch;
use crate::pgtext;
use crate::session::SessionId;

/// What the auto-stage did, which is not always "staged it".
///
/// Three outcomes rather than a `bool`, because the two negative ones
/// have different causes and different remedies, and because the caller
/// prints them. Python has no equivalent: its auto-stage is wrapped in
/// `except Exception: pass` and logs "Auto-stage failed (non-fatal)" at
/// debug level, so over there all three are the same silence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Staged {
    /// A `vcs_working_state` row now names this write, owned by the
    /// session that made it.
    Yes {
        branch: String,
        /// `added` for a file that had no `project_files` row, else
        /// `modified` — Python's `"modified" if file_record else
        /// "added"`, which keys off the row existing and not off the
        /// content changing.
        state: &'static str,
    },
    /// No session was pinned, so there was no id to own the row.
    NoSession,
    /// The project has no active branch and no default branch. Python
    /// skips its auto-stage here too — `if branch:` — and this is the
    /// one of the three negatives the two implementations share.
    NoBranch,
}

/// What a write did, for the caller to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetOutcome {
    /// sha256 of the content now stored.
    pub hash: String,
    /// The previous `is_current` hash, if the file had one.
    pub previous: Option<String>,
    /// True when the content was already what is stored, so the write
    /// changed nothing. Python's `deploy_stage_runs` classifies this as
    /// `noop`; the port reports it rather than recording it.
    pub unchanged: bool,
    /// True when `project_files.status` was revived from a non-active
    /// value.
    pub undeleted: bool,
    /// True when the file did not exist and a `project_files` row was
    /// created.
    pub created: bool,
    pub size_bytes: i64,
    pub line_count: i64,
    /// The `edit_intents` row this write recorded, or `None` when
    /// `--skip-intent` was passed. Python prints it as `intent: #N` "so
    /// scripted callers can inspect / cancel it later", which is the
    /// only reason it is carried out of here.
    pub intent_id: Option<i64>,
    /// Whether `vcs commit-staged` will see this write, and why not
    /// when it will not.
    pub staged: Staged,
}

/// What a write is writing: decoded text, or bytes that would not
/// decode.
///
/// Two variants rather than `&[u8]` everywhere, because three of the
/// things this command does are only defined for text — the mojibake
/// guard, the `content_text` column and the line count — and a `&[u8]`
/// parameter would make each of those a runtime question with a
/// `from_utf8` in front of it. The enum puts the question at the edge,
/// where the caller already knows the answer: the CLI decodes stdin
/// once and the variant records what happened.
///
/// `From<&str>` exists so every text call site — the CLI's, and every
/// write test — reads exactly as it did before binary was a case.
#[derive(Debug, Clone, Copy)]
pub enum Content<'a> {
    /// Valid UTF-8. Stored in `content_blobs.content_text`.
    Text(&'a str),
    /// Bytes that are not valid UTF-8. Stored in
    /// `content_blobs.content_blob` as a `binary_asset`.
    Binary(&'a [u8]),
}

impl<'a> From<&'a str> for Content<'a> {
    fn from(s: &'a str) -> Content<'a> {
        Content::Text(s)
    }
}

impl<'a> From<&'a String> for Content<'a> {
    fn from(s: &'a String) -> Content<'a> {
        Content::Text(s)
    }
}

impl<'a> Content<'a> {
    /// The bytes that get hashed and counted. For text this is the
    /// UTF-8 encoding, which is what Python's `content.encode('utf-8')`
    /// produces for the same string.
    pub fn bytes(self) -> &'a [u8] {
        match self {
            Content::Text(s) => s.as_bytes(),
            Content::Binary(b) => b,
        }
    }

    /// The text, when there is any. `None` is the whole of what the
    /// mojibake guard and the `content_text` column need to know.
    pub fn text(self) -> Option<&'a str> {
        match self {
            Content::Text(s) => Some(s),
            Content::Binary(_) => None,
        }
    }

    /// Python's `if not content` — which is false for `''` *and* for
    /// `b''`, so an empty pipe is refused whichever branch it took.
    pub fn is_empty(self) -> bool {
        self.bytes().is_empty()
    }

    /// `file_size_bytes`: the byte length, for both variants.
    pub fn size_bytes(self) -> i64 {
        self.bytes().len() as i64
    }

    /// `file_contents.line_count`.
    ///
    /// Zero for binary, which is Python's literal `0 if is_binary else
    /// …` and not a degenerate case of the text arithmetic: counting
    /// `0x0a` bytes in a PNG would invent a statistic about a blob.
    pub fn line_count(self) -> i64 {
        match self {
            Content::Text(s) => line_count(s),
            Content::Binary(_) => 0,
        }
    }

    /// sha256 of the bytes, lowercase hex.
    pub fn hash(self) -> String {
        hash_bytes(self.bytes())
    }
}

/// sha256 of `bytes`, lowercase hex.
///
/// `pub(crate)` since step 41, for `content.rs`. Shared rather than
/// copied, which is the opposite call from `tree.rs`'s own
/// `hash_bytes`: that one is an input to a digest whose format
/// `tree.rs` defines, and this one is the *identity* of a
/// `content_blobs` row. `content.rs` computes the second thing, so it
/// must be unable to drift from this.
pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    // Hex by hand rather than `{:x}` on the output: sha2 0.11 returns a
    // `hybrid_array::Array`, which does not implement `LowerHex`. The
    // zero-padded two-digit form is the one Python's `hexdigest()`
    // produces and the one `content_blobs.hash_sha256` stores.
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// sha256 of the UTF-8 bytes, lowercase hex — the same digest Python
/// takes, over the same bytes.
pub fn content_hash(content: &str) -> String {
    hash_bytes(content.as_bytes())
}

/// Python's line count: `content.count('\n') + 1`, and 0 for empty.
///
/// Not the number of lines by any ordinary definition — a file ending
/// in a newline counts the empty string after it — but it is the number
/// `file ls -l` and `source revisions` print, so it is the number to
/// reproduce.
pub fn line_count(content: &str) -> i64 {
    if content.is_empty() {
        0
    } else {
        content.matches('\n').count() as i64 + 1
    }
}

/// Sequences in `text` that are valid UTF-8 when encoded back to
/// Latin-1 — the signature of double-encoded UTF-8.
///
/// # The failure this detects
///
/// UTF-8 read as Latin-1 and written back as UTF-8 doubles every
/// non-ASCII character: an em dash's `E2 80 94` becomes
/// `C3 A2 C2 80 C2 94`. The result is **still valid UTF-8**, so every
/// decode on the way into the database accepts it, the hash matches,
/// and `--verify` passes. It renders as a stray `â` plus two C1
/// control characters that browsers draw as nothing.
///
/// `bza`'s `frontend/app/page.tsx` was corrupted this way on 2026-09-29
/// and shipped for two weeks before anyone noticed a button reading
/// `â   done` instead of `✓ done`. The cause was not TempleDB: a
/// `perl -0pi -e` one-liner reads the file as bytes, so inserting one
/// literal above U+00FF upgrades the whole buffer and re-encodes all of
/// it. Perl says "Wide character in print" and that warning went to a
/// discarded stderr. The hazard lives in throwaway shell, so the only
/// place to catch it is where content enters the database.
///
/// # Reproducing Python's regex without a regex
///
/// Python compiles three ordered alternatives over *characters* in the
/// Latin-1 range:
///
/// ```text
/// [U+00C2-U+00DF][U+0080-U+00BF]
/// [U+00E0-U+00EF][U+0080-U+00BF]{2}
/// [U+00F0-U+00F4][U+0080-U+00BF]{3}
/// ```
///
/// `finditer` scans left to right, tries the alternatives in order at
/// each position, and resumes after a match rather than inside it. That
/// ordering is reproduced here: the two-character form is tried first,
/// and a match advances the cursor past the whole run. Scanning by
/// character and not by byte is the other half — these are `char`
/// comparisons against a `str`, so a genuinely multi-byte character
/// never half-matches.
///
/// Each hit is returned as the character it would decode *back* to, so
/// a caller can say "this looks like it should be —" rather than
/// dumping bytes. A run that matches the shape but is not re-decodable
/// is ordinary text and is dropped, which is Python's `except` arm.
pub fn mojibake_runs(text: &str) -> Vec<String> {
    const CONT: std::ops::RangeInclusive<char> = '\u{80}'..='\u{bf}';
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        // Ordered exactly as Python's alternation: lead range, then how
        // many continuations it requires.
        let run = [
            ('\u{c2}'..='\u{df}', 1usize),
            ('\u{e0}'..='\u{ef}', 2),
            ('\u{f0}'..='\u{f4}', 3),
        ]
        .into_iter()
        .find_map(|(lead, conts)| {
            if !lead.contains(&chars[i]) {
                return None;
            }
            // The run needs `chars[i + 1 ..= i + conts]`, so the last
            // index touched is `i + conts`.
            if i + conts >= chars.len() {
                return None;
            }
            if (1..=conts).all(|k| CONT.contains(&chars[i + k])) {
                Some(conts + 1)
            } else {
                None
            }
        });
        match run {
            Some(len) => {
                // Latin-1 encode: every matched char is <= U+00FF by
                // construction, so this cannot fail — which is why the
                // only fallible step is the UTF-8 decode.
                let bytes: Vec<u8> = chars[i..i + len].iter().map(|&c| c as u8).collect();
                if let Ok(decoded) = String::from_utf8(bytes) {
                    out.push(decoded);
                }
                i += len;
            }
            None => i += 1,
        }
    }
    out
}

/// Python's `repr()` of one run from [`mojibake_runs`].
///
/// Every message that reports a mojibake run shows the decoded
/// characters through `repr`, in both implementations and in both
/// commands — `file set`'s refusal and `commit`'s. So this is the
/// rendering those messages are made of, and it is a function rather
/// than a `{:?}` because **`{:?}` is not `repr`**:
///
/// ```text
/// character   Python repr   Rust {:?}
/// é           'é'           "é"
/// U+00A0      '\xa0'        "\u{a0}"
/// U+2028      ' '      "\u{2028}"
/// ```
///
/// Found 2026-11-26 by running the real `templedb commit` against a
/// generated database and byte-diffing its stdout, which is the first
/// time any message carrying this rendering had been compared with
/// upstream's: `file set`'s stdout is a write's and has never been
/// diffable. `fileset.rs` and `conflict.rs` both used `{:?}` until that
/// run. See the README.
///
/// # What the inputs can be, which is what makes this tractable
///
/// A full `repr` would need Python's quote-selection rule and its
/// escaping of `\\`, `'`, `\n`, `\r` and `\t`. None of that is
/// reachable here, and the reason is [`mojibake_runs`]' regex rather
/// than an assumption: each match is one 2-, 3- or 4-character Latin-1
/// run that decoded as UTF-8, so every run is exactly **one code point,
/// at or above U+0080**. So the quote is always `'`, the string never
/// contains the quote or a backslash, and the only question left is
/// whether the one character needs escaping.
///
/// # `isprintable`, which is a Unicode category question
///
/// CPython escapes a character iff `str.isprintable()` is false, which
/// its documentation defines as the categories "Other" or "Separator"
/// excepting ASCII space — `Cc`, `Cf`, `Cs`, `Co`, `Cn`, `Zs`, `Zl`,
/// `Zp`. The space exception cannot apply to a run, which is at or
/// above U+0080.
///
/// The categories come from the `regex` crate's Unicode tables, which
/// this crate already carries for `classify.rs`. **Those tables and
/// CPython's are not the same copy** — CPython 3.13.15 reports UCD
/// 15.1.0 — so the agreement is measured rather than assumed, over
/// every code point the function can be handed. See
/// `tree_parity.rs`'s `PY_REPR` oracle; the one disagreement it is
/// built to find is a code point whose category moved between the two
/// tables' Unicode versions.
///
/// The escape widths are Python's: `\xNN` below U+0100, `\uNNNN` below
/// U+10000, `\UNNNNNNNN` above, all lowercase hex.
pub fn mojibake_repr(run: &str) -> String {
    let needs_escape = |c: char| -> bool {
        // `\p{C}` and `\p{Z}` rather than the eight two-letter
        // categories spelled out, and not for brevity: the `regex`
        // crate rejects `\p{Cn}` with "Unicode property value not
        // found", because unassigned is the *absence* of an assignment
        // rather than a listed value. The group forms include it, which
        // is what makes them the right spelling here and not merely the
        // shorter one — CPython's rule is "category begins with C or Z"
        // and these are exactly those two groups.
        //
        // The ASCII space is Python's one exception and is excluded
        // explicitly. It is unreachable from `mojibake_runs`, whose
        // output is at or above U+0080; spelled out anyway because the
        // exception belongs to the rule rather than to the caller.
        static NONPRINTABLE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        if c == ' ' {
            return false;
        }
        NONPRINTABLE
            .get_or_init(|| regex::Regex::new(r"^[\p{C}\p{Z}]$").expect("a literal category class"))
            .is_match(c.encode_utf8(&mut [0u8; 4]))
    };
    let mut out = String::from("'");
    for c in run.chars() {
        if !needs_escape(c) {
            out.push(c);
            continue;
        }
        let n = c as u32;
        if n < 0x100 {
            out.push_str(&format!("\\x{n:02x}"));
        } else if n < 0x10000 {
            out.push_str(&format!("\\u{n:04x}"));
        } else {
            out.push_str(&format!("\\U{n:08x}"));
        }
    }
    out.push('\'');
    out
}

/// Refuse content that *newly* looks double-encoded.
///
/// The test is whether this write **increases** the count, not whether
/// any is present. A file that already contains such sequences —
/// genuinely, or because it is already corrupt — has to stay editable,
/// and a repair that removes them has to pass. Only going up is
/// suspicious.
///
/// `previous` is `None` for a new file, which has no baseline; Python
/// treats a failed pre-read the same way, so an unreadable base cannot
/// block a write.
pub fn check_mojibake(content: &str, previous: Option<&str>) -> Result<()> {
    let new_runs = mojibake_runs(content);
    if new_runs.is_empty() {
        return Ok(());
    }
    let prev_runs = previous.map_or_else(Vec::new, mojibake_runs);
    if new_runs.len() <= prev_runs.len() {
        return Ok(());
    }
    let added = new_runs.len() - prev_runs.len();
    // Python shows up to eight distinct decoded characters, sorted.
    let mut sample: Vec<&String> = new_runs.iter().collect();
    sample.sort();
    sample.dedup();
    let sample: Vec<String> = sample
        .into_iter()
        .take(8)
        .map(|s| mojibake_repr(s))
        .collect();
    Err(anyhow::Error::new(crate::Coded::refused(format!(
        "content looks like double-encoded UTF-8 ({added} new sequence{}; \
         the file had {}).\n\
         \x20 These decode back to: {}\n\
         \x20 That is UTF-8 read as Latin-1 and written back as UTF-8. It is \
         valid UTF-8, so nothing downstream will catch it.\n\
         \x20 Usual cause: `perl -0pi -e` inserting a literal above U+00FF, \
         which upgrades the whole buffer and re-encodes every pre-existing \
         character. Check for 'Wide character in print'.\n\
         \x20 If the sequences are genuinely what you meant, pass \
         --allow-mojibake.",
        if added == 1 { "" } else { "s" },
        prev_runs.len(),
        sample.join(" ")
    ))))
}

/// Validate an `--if-match` argument.
///
/// Python accepts a prefix of at least 8 hex characters, lowercased,
/// "because every place that shows a hash truncates it — `file where`,
/// `source snapshot --meta`, doctor output — so requiring 64 characters
/// would mean nobody uses the flag".
///
/// # Exit 2, not 1, and this was wrong until 2026-10-29
///
/// The port exited 1 here on the stated grounds that Python "splits a
/// bad flag from a mismatched one: a malformed flag is bad input, a
/// mismatched one is a conflict". Measured against the Python
/// implementation while porting `--commit`, that split does not exist —
/// `file set … --if-match xyz` exits **2** over there, the same status
/// as a mismatch, because both refusals leave `set()` through the same
/// `return 2`.
///
/// So the claim the README and this comment carried was about a design
/// Python does not have, and nothing had ever checked it: the sweep
/// compares flag *surfaces* and whole-command stdout, and neither
/// reaches an exit status behind a flag that needs a write target. It
/// is the exact failure the error-status work of step 12 was for, one
/// command later.
pub fn normalise_if_match(expected: &str) -> Result<String> {
    let exp = expected.trim().to_ascii_lowercase();
    if exp.len() < 8 || !exp.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(anyhow::Error::new(crate::Coded::conflict(format!(
            "--if-match wants at least 8 hex chars of a sha256, got {expected:?}"
        ))));
    }
    Ok(exp)
}

/// Apply the `--if-match` guard against the hash currently stored.
///
/// # Why this guard exists
///
/// `file set` replaces the **whole** file, so content fetched earlier
/// is effectively a lock on all of it: anything written between the
/// read and the write is reverted silently, with no conflict and a
/// clean `--verify` — which only checks that what you wrote is what
/// landed, not that you meant to drop the rest.
///
/// That happened twice on 2026-10-04 to `src/cli/commands/entity.py`, a
/// 5,239-line file four separate fixes were landing in, and the first
/// instance went unnoticed for three commits.
/// Every refusal here exits 2, including a malformed argument — see
/// [`normalise_if_match`] for the measurement that corrected the last
/// of those.
pub fn check_if_match(expected: &str, current: Option<&str>) -> Result<()> {
    let exp = normalise_if_match(expected)?;
    let short = &exp[..exp.len().min(12)];
    match current {
        None => Err(anyhow::Error::new(crate::Coded::conflict(format!(
            "--if-match {short} given but the file has no current content — \
             it is a new file, so there is no base to match. Drop --if-match \
             if creating it is what you meant."
        )))),
        Some(cur) if !cur.starts_with(&exp) => {
            Err(anyhow::Error::new(crate::Coded::conflict(format!(
                "--if-match mismatch: expected {short}, the database \
                 currently holds {}. Something changed the file since you \
                 read it, and writing now would revert it.",
                &cur[..cur.len().min(12)]
            ))))
        }
        Some(_) => Ok(()),
    }
}

/// Read back `is_current` after the write and confirm it holds `hash`.
///
/// Python's `--verify`, and the gap it covers is narrow but real: the
/// write itself reported success, so the only thing left that could be
/// wrong is something *else* having changed the row — a trigger, or a
/// concurrent writer. Exits 2 on mismatch.
///
/// Called on a **fresh transaction after the commit**, deliberately.
/// Verifying inside the writing transaction would read the write's own
/// uncommitted effect and could only ever agree, which is a check that
/// cannot fail and therefore is not one.
pub fn verify_current(
    tx: &mut postgres::Transaction<'_>,
    project_id: i64,
    file_path: &str,
    hash: &str,
) -> Result<()> {
    match current_hash(tx, project_id, file_path)? {
        Some(found) if found == hash => Ok(()),
        Some(found) => Err(anyhow::Error::new(crate::Coded::conflict(format!(
            "--verify failed on {file_path}: wrote {}, but the database now \
             holds {}. Something changed the row between the write and this \
             read.",
            &hash[..12.min(hash.len())],
            &found[..12.min(found.len())]
        )))),
        None => Err(anyhow::Error::new(crate::Coded::conflict(format!(
            "--verify failed on {file_path}: wrote {} and the file now has no \
             current content at all.",
            &hash[..12.min(hash.len())]
        )))),
    }
}

/// The project id for an **exact** slug, in the write target.
///
/// Exact, where every read command accepts a fuzzy name. Python's
/// `file set` fuzzy-matches too, and this is a deliberate divergence in
/// the stricter direction: fuzzy resolution on a write is how content
/// lands in the wrong project, and the scoring function has two known
/// bugs wrapped around it (see the README's fuzzy section). A reader
/// that guesses wrong wastes a second; a writer that guesses wrong
/// overwrites a file.
///
/// Resolved inside the write transaction rather than through the read
/// `Store`, because the reader and the writer point at *different
/// databases* — `TEMPLEDB_URL` is the parity target and
/// `TEMPLEDB_WRITE_URL` is the scratch. Resolving a slug against one
/// and writing to the other would be a genuinely nasty class of bug.
pub fn resolve_project_exact(tx: &mut postgres::Transaction<'_>, slug: &str) -> Result<i64> {
    match tx.query_opt("SELECT id FROM projects WHERE slug = $1", &[&slug])? {
        Some(row) => Ok(row.get(0)),
        None => Err(no_such_project(slug)),
    }
}

/// The same answer as [`resolve_project_exact`], read through a
/// [`Store`](crate::Store) rather than through a transaction.
///
/// `commit <slug> <dir>` needs the project id *before* the transaction
/// exists: upstream's `with self.vcs_repo.transaction():` is the seam,
/// and everything above it — the scan, the mojibake baselines, the
/// conflict detector — is a read. So the CLI opens a read-only handle
/// on `TEMPLEDB_WRITE_URL` and resolves through this.
///
/// Two spellings of one query, which is a drift risk this crate
/// normally refuses (`store.rs` argues it at length). It is accepted
/// here because the alternative is worse in the direction that matters:
/// `postgres::Transaction` cannot be handed back through `&dyn Store`,
/// so a single spelling would mean resolving the slug through the read
/// `Store` and writing through the transaction — which is the exact
/// mistake [`resolve_project_exact`]'s own comment exists to prevent.
/// The refusal text is shared rather than copied, so the two cannot
/// disagree about the contract even if the SQL is written twice.
pub fn project_id_exact(store: &dyn crate::Store, slug: &str) -> Result<i64> {
    match store.query_opt(
        "SELECT id FROM projects WHERE slug = ?1",
        &[crate::Value::from(slug)],
    )? {
        Some(row) => row.get_i64(0),
        None => Err(no_such_project(slug)),
    }
}

/// The refusal both exact resolvers give.
///
/// Names no command, as of 2026-11-17: `intent create` resolves through
/// here too, and a refusal from one command that explains itself by
/// naming another is worse than a generic one. "A write" is the scope
/// the rule actually has.
fn no_such_project(slug: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "no project with slug {slug:?} in the write target.\n\
         A write takes an exact slug, not a fuzzy name — unlike every \
         read command — because a mis-resolved write overwrites a file."
    )
}

/// What a caller may vary about a write.
///
/// A struct rather than more positional parameters: `set_file` already
/// takes five, and `(.., Some("abc"), true)` at a call site says
/// nothing about which `true` that is.
#[derive(Debug, Clone, Copy, Default)]
pub struct SetOptions<'a> {
    /// Refuse unless the current hash starts with this.
    pub if_match: Option<&'a str>,
    /// Skip the double-encoding guard.
    pub allow_mojibake: bool,
    /// Do not record an `edit_intents` row. Python's `--skip-intent`.
    pub skip_intent: bool,
    /// Require the auto-stage to have happened: refuse the write
    /// outright when there is no session to own the row.
    ///
    /// Python's `--stage` is message-only, because its auto-stage cannot
    /// fail to find a session — it creates one. See the module header
    /// for why this one asserts instead.
    pub stage: bool,
    /// The session this write belongs to, if the caller pinned one.
    ///
    /// Two columns now: `edit_intents.session_id`, and the
    /// `vcs_working_state.staged_by_session_id` that decides whether
    /// `vcs commit-staged` can see the write at all.
    pub session: Option<SessionId>,
    /// `edit_intents.author`: `TEMPLEDB_AUTHOR`, then `USER`, then
    /// NULL. Resolved at the entry point rather than read here, for the
    /// reason the clock and the session are — a query module that reads
    /// the environment cannot be tested at a fixed value.
    pub author: Option<&'a str>,
}

/// The `is_current` content *text* for one path, for the mojibake
/// baseline.
///
/// Separate from [`current_hash`] and called only when the new content
/// has runs in it, which is Python's order too — the pre-read is a
/// whole blob and most writes never need it.
fn current_text(
    tx: &mut postgres::Transaction<'_>,
    project_id: i64,
    file_path: &str,
) -> Result<Option<String>> {
    let row = tx.query_opt(
        "SELECT cb.content_text
           FROM project_files pf
           JOIN file_contents fc ON fc.file_id = pf.id AND fc.is_current = 1
           JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
          WHERE pf.project_id = $1 AND pf.file_path = $2",
        &[&project_id, &file_path],
    )?;
    // Unescaped, because the baseline has to be compared in the same
    // representation as the incoming content. Comparing a run count
    // against the escaped form would be comparing two different
    // strings.
    Ok(row
        .and_then(|r| r.get::<_, Option<String>>(0))
        .map(|s| pgtext::unescape(&s).into_owned()))
}

/// The `is_current` content hash for one path, or `None`.
fn current_hash(
    tx: &mut postgres::Transaction<'_>,
    project_id: i64,
    file_path: &str,
) -> Result<Option<String>> {
    let row = tx.query_opt(
        "SELECT fc.content_hash
           FROM project_files pf
           JOIN file_contents fc ON fc.file_id = pf.id AND fc.is_current = 1
          WHERE pf.project_id = $1 AND pf.file_path = $2",
        &[&project_id, &file_path],
    )?;
    Ok(row.map(|r| r.get::<_, String>(0)))
}

/// What the write just did, for the intent to describe.
///
/// A struct rather than four more parameters: `record_intent` would
/// otherwise take eight, and `(.., &hash, size, previous)` at the one
/// call site says nothing about which `i64` is which.
struct Wrote<'a> {
    file_path: &'a str,
    hash: &'a str,
    size_bytes: i64,
    previous: Option<&'a str>,
}

/// Record this write in `edit_intents` and return the row's id.
///
/// Guard five of seven, and the one the design document describes as
/// provenance: "who set this, when, from which session". Python's
/// `_record_and_apply_intent`, with the same column values and a
/// different failure contract — see below.
///
/// # Inside the transaction, where Python's is after it
///
/// This is the one place the port deliberately departs from Python's
/// *structure* rather than from a value, so the reasoning matters.
///
/// Python records the intent **after** the write, in its own `execute`,
/// and swallows every error: "intent recording must not break the write
/// path". The ordering is load-bearing over there and the comment says
/// why — the prior arrangement wrote the intent first and caused the
/// 2026-09-14 *intent applied but `file cat` returns nothing* bug, where
/// a failed write left a `status = 'applied'` row that survived the
/// abort and lied to every later provenance query.
///
/// This port has something Python does not: the write is already one
/// transaction across three tables. Putting the intent inside it makes
/// that bug **unreachable by construction** rather than by ordering —
/// either the write and its provenance both exist or neither does, and
/// no sequence of failures can produce the lying row. The cost is the
/// property Python chose instead: here an intent failure *does* fail the
/// write.
///
/// That trade is the right way round for this command. A silent
/// provenance gap is exactly what the stale-base overwrite of
/// 2026-10-04 had no trace of, and `file set` is opt-in, partial and
/// behind an environment variable — a caller who wants the write without
/// the record can say so with `--skip-intent`, which is louder than
/// discovering later that the row is missing.
fn record_intent(
    tx: &mut postgres::Transaction<'_>,
    now: &str,
    project_id: i64,
    wrote: &Wrote<'_>,
    opts: &SetOptions<'_>,
) -> Result<i64> {
    let Wrote {
        file_path,
        hash,
        size_bytes,
        previous,
    } = *wrote;
    // `'new-file'` rather than NULL when there is no prior content,
    // which is Python's choice and a considered one: the two cases stay
    // distinguishable from a column that is merely unfilled. Worth
    // keeping because the column spent 886 rows holding the literal
    // `'current'` — migration 123 catalogues it as a constant — so "the
    // field designed to record what an edit was made against never
    // recorded anything", and a stale-base overwrite left nothing to
    // audit.
    let base_revision = previous.unwrap_or("new-file");
    // Python's `f"{len(content_bytes)} bytes"`, byte count and not
    // character count.
    let patch_summary = format!("{size_bytes} bytes");
    // `session_id` comes from the resolved pin, not from a second read
    // of the environment — and that is a real difference. Python's
    // intent path does *not* call `get_current_session()`; it reads
    // `TEMPLEDB_SESSION_ID` directly and swallows a parse failure to
    // NULL, so it will happily record an id for a session that has
    // ended. This records a live id or NULL, because there is one
    // resolver in this port and it checks liveness.
    let session = opts.session.map(SessionId::get);
    // `description` is the literal `'file set'` on Python's side: the
    // column says which surface made the edit, and this is that
    // surface. `status` is `'applied'` because the write above has
    // already happened — in this transaction, which is what makes the
    // claim true rather than hopeful.
    let row = tx.query_one(
        "INSERT INTO edit_intents
             (session_id, project_id, file_path, base_revision,
              new_content_hash, patch_summary, author, description,
              status, created_at, applied_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'file set', 'applied', $8, $8)
         RETURNING id",
        &[
            &session,
            &project_id,
            &file_path,
            &base_revision,
            &hash,
            &patch_summary,
            &opts.author,
            &now,
        ],
    )?;
    Ok(row.get(0))
}

/// What the stage records about the write that just happened.
///
/// A struct for [`Wrote`]'s reason: the two `i64`s and the two
/// `bool`-ish values next to each other are exactly the sort of argument
/// list a call site cannot be read against.
struct Staging<'a> {
    file_id: i64,
    /// The hash of what was just written, which is the column
    /// `vcs commit-staged` reads — not the one in `file_contents`.
    hash: &'a str,
    /// Whether this write created the `project_files` row, which is the
    /// only input to `added` vs `modified`.
    created: bool,
    /// The `edit_intents` row to link, `None` under `--skip-intent`.
    intent_id: Option<i64>,
}

/// Refuse `--stage` when there is no session to own the row.
///
/// Exit 1, not 2: no state of the database would satisfy the request, so
/// this is bad input rather than a conflict — the same split
/// [`normalise_if_match`] makes between a malformed flag and a
/// mismatched one.
///
/// Called from inside [`set_file`] rather than at the CLI edge, which
/// looks like the wrong place for pure argument validation and is not.
/// The session is resolved against the *write target* inside the write
/// transaction — see [`crate::resolve_session_tx`] for why — so this is
/// the first point at which both facts are known. Being first *within*
/// the write is the part that matters: a flag asserting an effect has to
/// fail before the effects it cannot have.
fn check_stage(stage: bool, session: Option<SessionId>) -> Result<()> {
    if !stage || session.is_some() {
        return Ok(());
    }
    bail!(
        "--stage needs a session: a staged row is owned by one, and a NULL \
         `staged_by_session_id` means *unstaged* rather than staged by nobody \
         — `templedb publish` would ship nothing and report success.\n\
         \x20 Pass --session, or set {} or {}. Live ones: \
         `templedb vcs session list --active`.\n\
         \x20 Without --stage the write still lands; it just stages nothing. \
         That is where Python differs — its auto-stage creates a session \
         rather than asking for one, which is the step this port does not \
         take.",
        crate::SESSION_NAME_ENV,
        crate::SESSION_ID_ENV
    )
}

/// Guard six: stage the file, so `vcs commit-staged` can see the write.
///
/// Python's `_write_content_to_db` does this on every write, and the
/// comment above its INSERT is the reason it is a guard rather than a
/// convenience:
///
/// ```text
/// # content_hash must be set here — vcs commit reads content via
/// # ws.content_hash, not file_contents. Without this, `file set`
/// # followed by `vcs commit` silently records the previous content.
/// ```
///
/// That is the shape of every incident this command's guards exist for:
/// a write that reports success and a later step that ships something
/// else. [`crate::commit_staged`] reads exactly this column, so the two
/// halves are only a loop if this row carries the new hash.
///
/// # Not swallowed, where Python's is
///
/// Python wraps the whole thing in `except Exception: pass` and logs at
/// debug level. Not reproduced, and for `reap_orphans`' reason exactly:
/// the swallow is sound over there because the stage runs in its own
/// statement outside the write's transaction, and here it is *inside*
/// one — so an error that is ignored is an error that rolls the write
/// back anyway, reported as success. The three non-error outcomes are
/// what [`Staged`] carries instead.
fn auto_stage(
    tx: &mut postgres::Transaction<'_>,
    now: &str,
    project_id: i64,
    staging: &Staging<'_>,
    opts: &SetOptions<'_>,
) -> Result<Staged> {
    let Staging {
        file_id,
        hash,
        created,
        intent_id,
    } = *staging;
    let Some(session) = opts.session else {
        return Ok(Staged::NoSession);
    };
    let Some(branch) = active_or_default_branch(tx, project_id)? else {
        return Ok(Staged::NoBranch);
    };
    // Python's `"modified" if file_record else "added"`, and the key is
    // which question it asks: `get_file_by_path` does not filter on
    // `status`, so a row that was soft-deleted and has just been revived
    // is `modified` rather than `added`. It also does not compare
    // hashes, so re-writing identical content stages `modified`.
    let state = if created { "added" } else { "modified" };
    tx.execute(
        "INSERT INTO vcs_working_state
             (project_id, branch_id, file_id, content_hash, state,
              staged_by_session_id, last_modified, intent_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (project_id, branch_id, file_id) DO UPDATE SET
             content_hash         = excluded.content_hash,
             state                = excluded.state,
             staged_by_session_id = excluded.staged_by_session_id,
             last_modified        = excluded.last_modified,
             -- Migration 088's provenance link. Always this write's
             -- intent, so the row's hash and its link describe the same
             -- edit.
             --
             -- This was `COALESCE(vcs_working_state.intent_id,
             -- excluded.intent_id)` for one commit, reproducing Python's
             -- `AND intent_id IS NULL` — which kept the *first* intent
             -- forever while the hash above tracked every later write.
             -- Reported from here on 2026-10-27 and fixed upstream the
             -- same day (`templedb` BF4E6BEA6BD93C6E), so the
             -- workaround is gone and the two sides agree again. That
             -- is the order this port is for: copy, report, drop the
             -- copy.
             intent_id            = excluded.intent_id",
        &[
            &project_id,
            &branch.id,
            &file_id,
            &hash,
            &state,
            &session.get(),
            &now,
            &intent_id,
        ],
    )
    .context("staging the write")?;
    Ok(Staged::Yes {
        branch: branch.name,
        state,
    })
}

/// Store `content` as a `content_blobs` row, keyed by its own hash.
///
/// `ON CONFLICT DO NOTHING`, which is Python's `INSERT OR IGNORE`.
/// Content is addressed by its own hash, so a blob that is already
/// there is already correct and re-writing it would be a no-op that
/// churned the row.
///
/// `encoding` and `reference_count` are absent from the mirrored
/// subset, so they are not written. Python sets them — `'utf-8'` /
/// NULL and 0, the latter so SQLite's `increment_blob_reference`
/// trigger can count the `file_contents` row that follows. Neither
/// column is read by any ported command, so the boundary still
/// follows the readers; it is recorded in the README as partial
/// fidelity rather than left to be discovered.
///
/// The two arms differ in exactly the three columns Python's two arms
/// differ in — `content_text`, `content_blob`, `content_type` — written
/// as one statement with typed NULLs rather than two, so a later change
/// to the shared columns cannot reach one arm and miss the other.
///
/// # Why this is a function as of 2026-11-17
///
/// It was inline in [`set_file`] until `intent create` became the
/// second writer of this table. Both call sites need the *identical*
/// statement — Python's two are identical too, one in
/// `_write_content_to_db` and one in `intent.create` — and the comment
/// above is the argument for one statement rather than two: a change to
/// a shared column that reached one copy and missed the other is
/// exactly the failure the single-statement form was chosen to prevent,
/// and two copies in two modules is a worse version of it than two arms
/// in one.
///
/// `hash` and `size_bytes` are parameters rather than recomputed from
/// `content`, because both call sites already have them and hashing a
/// blob twice to tidy a signature is the wrong trade.
///
/// # `created_at`, which arrived with a reader rather than with a writer
///
/// `now` is a parameter as of 2026-11-23, and the reason it was not one
/// before is that the column was not in the subset: this statement had
/// named five columns since the first write, and the live table's
/// `created_at TEXT NOT NULL DEFAULT (datetime('now'))` was simply out
/// of reach. The blob-age discriminator in `scan.rs` reads it, so the
/// subset grew — and the moment it did, a NOT NULL column with no
/// default made this insert fail. A *read* is what forced a writer to
/// start supplying a value.
///
/// Supplied from the injected clock, which is `file_types.created_at`'s
/// precedent from `file retype --apply` and
/// `edit_intents.created_at`'s from `intent create`. Same value as
/// Python's by construction. What differs is that Python's two
/// statements each evaluate `datetime('now')` independently, so a
/// `file set` that crosses a second boundary between them records two
/// different timestamps for one write; this records one. Narrower, not
/// merely different, and it is the clock seam's whole point — a
/// timestamp equal by construction is one a state diff does not have to
/// exclude.
pub(crate) fn store_blob(
    tx: &mut postgres::Transaction<'_>,
    content: Content<'_>,
    hash: &str,
    size_bytes: i64,
    now: &str,
) -> Result<()> {
    let stored = content.text().map(pgtext::escape);
    tx.execute(
        "INSERT INTO content_blobs
             (hash_sha256, content_text, content_blob, content_type,
              file_size_bytes, created_at)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (hash_sha256) DO NOTHING",
        &[
            &hash,
            &stored.as_deref(),
            &match content {
                // `&[u8]` rather than the whole `Content`, because
                // `postgres` maps that to `bytea` and `Option` to a
                // typed NULL.
                Content::Binary(b) => Some(b),
                Content::Text(_) => None,
            },
            &match content {
                Content::Text(_) => "text",
                Content::Binary(_) => "binary_asset",
            },
            &size_bytes,
            &now,
        ],
    )
    .context("storing a content blob")?;
    Ok(())
}

/// Write `content` as the current contents of `project_id`/`file_path`.
///
/// Mirrors Python's `_write_content_to_db` across four tables, in the
/// order Python uses, inside one transaction — plus the `edit_intents`
/// record, which makes five. The ordering is not incidental: the blob
/// has to exist before a `file_contents` row references its hash, the
/// intent goes after the write because it asserts that the write
/// happened, and the stage goes after the intent because it carries the
/// intent's id. That last pair is the one place the order differs from
/// Python's, which stages and *then* links in a second statement.
pub fn set_file<'a>(
    tx: &mut postgres::Transaction<'_>,
    clock: &Clock,
    project_id: i64,
    file_path: &str,
    content: impl Into<Content<'a>>,
    opts: &SetOptions<'_>,
) -> Result<SetOutcome> {
    let content: Content<'a> = content.into();
    // First, before anything is read or written. See `check_stage` for
    // why it is here and not at the CLI edge.
    check_stage(opts.stage, opts.session)?;
    let previous = current_hash(tx, project_id, file_path)?;
    // `--if-match` first, because it is the cheaper refusal and because
    // a caller who got the base wrong should hear about that rather
    // than about the content of a write that was never going to land.
    if let Some(expected) = opts.if_match {
        check_if_match(expected, previous.as_deref())?;
    }
    // Text only. Python's `_mojibake_runs` opens with
    // `if not isinstance(text, str): return []`, so binary input skips
    // the guard over there as well — and it would have nothing to say
    // about bytes that are not text in the first place.
    if let (false, Some(text)) = (opts.allow_mojibake, content.text()) {
        // The baseline is only read when the incoming content has runs
        // at all, so an ordinary write does not pay for a blob fetch.
        if !mojibake_runs(text).is_empty() {
            let prev_text = current_text(tx, project_id, file_path)?;
            check_mojibake(text, prev_text.as_deref())?;
        }
    }

    let hash = content.hash();
    let size_bytes = content.size_bytes();
    let lines = content.line_count();

    // Hoisted above the blob insert on 2026-11-23, because
    // `content_blobs.created_at` joined the subset and now needs a
    // value. One timestamp serves the whole write, where Python's two
    // statements each reach for `datetime('now')` and so can straddle a
    // second boundary; see `store_blob` for why that is the narrower
    // behaviour rather than merely a different one.
    let now = clock.now_timestamp();

    store_blob(tx, content, &hash, size_bytes, &now)?;

    let existing = tx.query_opt(
        "SELECT id, status FROM project_files WHERE project_id = $1 AND file_path = $2",
        &[&project_id, &file_path],
    )?;

    let (file_id, undeleted, created) = match existing {
        Some(row) => {
            let file_id: i64 = row.get(0);
            let status: Option<String> = row.get(1);
            // Un-delete. `file set` on a soft-deleted row revives it;
            // without this the new blob lands and `file ls`, `publish
            // materialize` and everything else filtering on
            // `status = 'active'` silently skips the file. Found when
            // `set bza flake.nix` looked like it succeeded and shipped
            // nothing.
            let undeleted = status.as_deref() != Some("active");
            if undeleted {
                tx.execute(
                    "UPDATE project_files SET status = 'active' WHERE id = $1",
                    &[&file_id],
                )?;
            }
            (file_id, undeleted, false)
        }
        None => {
            // `file_type_id` is left NULL rather than derived from the
            // extension. Python maps 14 extensions onto `file_types`
            // rows, and that table is outside the mirrored subset — the
            // only ported reader of the column is `project show`'s
            // `COUNT(DISTINCT file_type_id)`, which counts a NULL as
            // nothing. Inventing an id would be worse than omitting
            // one.
            let row = tx.query_one(
                "INSERT INTO project_files (project_id, file_path, status)
                 VALUES ($1, $2, 'active')
                 RETURNING id",
                &[&project_id, &file_path],
            )?;
            (row.get::<_, i64>(0), false, true)
        }
    };

    // `ON CONFLICT (file_id, is_current)`, which the mirrored schema
    // declares because the live one does. Python's `datetime('now')`
    // becomes the injected clock: the whole point of the clock seam is
    // that a write's timestamps are equal by construction rather than
    // excluded from a state diff, and excluding them would hide the
    // columns most likely to be wrong. `now` is bound above the blob
    // insert rather than here, because that statement needs it too.
    tx.execute(
        "INSERT INTO file_contents
             (file_id, content_hash, file_size_bytes, line_count, is_current, updated_at)
         VALUES ($1, $2, $3, $4, 1, $5)
         ON CONFLICT (file_id, is_current) DO UPDATE SET
             content_hash    = excluded.content_hash,
             file_size_bytes = excluded.file_size_bytes,
             line_count      = excluded.line_count,
             updated_at      = excluded.updated_at",
        &[&file_id, &hash, &size_bytes, &lines, &now],
    )?;

    // Inside the same transaction. See `record_intent` for why that
    // differs from Python's ordering and what it buys.
    let intent_id = if opts.skip_intent {
        None
    } else {
        Some(record_intent(
            tx,
            &now,
            project_id,
            &Wrote {
                file_path,
                hash: &hash,
                size_bytes,
                previous: previous.as_deref(),
            },
            opts,
        )?)
    };

    // Last, because it carries `intent_id`. Python stages before
    // recording the intent and links afterwards with an UPDATE; one
    // statement in this order produces the same row.
    let staged = auto_stage(
        tx,
        &now,
        project_id,
        &Staging {
            file_id,
            hash: &hash,
            created,
            intent_id,
        },
        opts,
    )?;

    Ok(SetOutcome {
        unchanged: previous.as_deref() == Some(hash.as_str()),
        hash,
        previous,
        undeleted,
        created,
        size_bytes,
        line_count: lines,
        intent_id,
        staged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The digest is over the UTF-8 bytes and nothing else, so it
    /// matches what Python's `hashlib.sha256(content.encode())`
    /// produces for the same string.
    #[test]
    fn the_hash_is_sha256_of_the_utf8_bytes() {
        // `printf '' | sha256sum`
        assert_eq!(
            content_hash(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        // `printf 'hello\n' | sha256sum`
        assert_eq!(
            content_hash("hello\n"),
            "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03"
        );
        // Multibyte hashes its bytes, not its chars.
        assert_eq!(content_hash("é").len(), 64);
        assert_ne!(content_hash("é"), content_hash("e"));
    }

    /// Python's count, including the quirk: a trailing newline adds a
    /// line, because it counts separators and adds one.
    #[test]
    fn the_line_count_reproduces_pythons_arithmetic() {
        assert_eq!(line_count(""), 0);
        assert_eq!(line_count("a"), 1);
        assert_eq!(line_count("a\n"), 2);
        assert_eq!(line_count("a\nb"), 2);
        assert_eq!(line_count("a\nb\n"), 3);
        assert_eq!(line_count("\n"), 2);
    }

    /// The incident case, built the way the incident built it: take a
    /// real string, encode it UTF-8, then read those bytes back as
    /// Latin-1. That is exactly what `perl -0pi -e` did to
    /// `page.tsx`.
    fn double_encode(s: &str) -> String {
        s.as_bytes().iter().map(|&b| b as char).collect()
    }

    /// Python's own self-check, which it runs as an `assert` at import:
    /// an em dash put through the corruption must be detected. It
    /// exists because the character classes once degraded to a
    /// two-member set that matched nothing and reported every file
    /// clean — "the worst possible behaviour for a corruption guard".
    #[test]
    fn the_em_dash_from_the_incident_is_detected() {
        let corrupted = double_encode("—");
        let runs = mojibake_runs(&corrupted);
        assert_eq!(runs, vec!["—"], "{corrupted:?}");
    }

    /// Each hit decodes back to the character it should have been, so
    /// the error message can say what was meant.
    #[test]
    fn runs_decode_back_to_the_intended_characters() {
        assert_eq!(mojibake_runs(&double_encode("✓ done")), vec!["✓"]);
        assert_eq!(mojibake_runs(&double_encode("héllo")), vec!["é"]);
        assert_eq!(mojibake_runs(&double_encode("é—✓")), vec!["é", "—", "✓"]);
        // A 4-byte character exercises the third alternative.
        assert_eq!(mojibake_runs(&double_encode("🎉")), vec!["🎉"]);
    }

    /// Clean text has no runs — including text that is merely
    /// non-ASCII, which is the false positive that would make the
    /// guard unusable.
    #[test]
    fn ordinary_text_has_no_runs() {
        for s in [
            "",
            "plain ascii\n",
            // Properly encoded non-ASCII: the chars are above U+00FF,
            // so no lead byte class can match them.
            "héllo → 世界 ✓ 🎉",
            "fn main() { println!(\"{}\", 1); }\n",
        ] {
            assert!(mojibake_runs(s).is_empty(), "false positive on {s:?}");
        }
    }

    /// A lead character with too few continuations after it is not a
    /// run, including at the very end of the string — the bounds case
    /// that would panic on an off-by-one.
    #[test]
    fn a_truncated_run_is_not_a_run_and_does_not_panic() {
        // Lead needing one continuation, with nothing after it.
        assert!(mojibake_runs("\u{c3}").is_empty());
        // Lead needing two, with one.
        assert!(mojibake_runs("\u{e2}\u{80}").is_empty());
        // Lead needing three, with two.
        assert!(mojibake_runs("\u{f0}\u{9f}\u{8e}").is_empty());
        // And a continuation with no lead.
        assert!(mojibake_runs("\u{80}\u{80}").is_empty());
    }

    /// The guard fires only when a write *increases* the count. A file
    /// that is already corrupt stays editable, and a repair passes.
    #[test]
    fn only_an_increase_is_refused() {
        let one = double_encode("é");
        let two = double_encode("éé");

        // Introducing corruption into a clean file: refused.
        assert!(check_mojibake(&one, Some("clean")).is_err());
        // Into a new file (no baseline): also refused.
        assert!(check_mojibake(&one, None).is_err());
        // Adding more to an already-corrupt file: refused.
        assert!(check_mojibake(&two, Some(&one)).is_err());
        // The same amount: allowed — an edit elsewhere in a corrupt
        // file must not be blocked.
        assert!(check_mojibake(&one, Some(&one)).is_ok());
        // Fewer: allowed, which is the repair case.
        assert!(check_mojibake(&one, Some(&two)).is_ok());
        // A repair to fully clean: allowed, and takes the early return.
        assert!(check_mojibake("clean", Some(&two)).is_ok());
    }

    /// The refusal exits 3 and names what the sequences decode back
    /// to, because "it looks like it should be —" is the only form of
    /// this message anyone can act on.
    #[test]
    fn the_refusal_exits_three_and_shows_the_intended_text() {
        let err = check_mojibake(&double_encode("✓"), Some("clean")).unwrap_err();
        assert_eq!(crate::code_of(&err), crate::NO_PATH);
        let msg = format!("{err:#}");
        assert!(msg.contains("double-encoded"), "{msg}");
        assert!(msg.contains('✓'), "{msg}");
        assert!(msg.contains("1 new sequence;"), "{msg}");
        assert!(msg.contains("--allow-mojibake"), "{msg}");
    }

    /// Plural agreement, because the message is the deliverable.
    #[test]
    fn the_refusal_counts_in_the_plural_when_it_should() {
        let err = check_mojibake(&double_encode("éé"), Some("clean")).unwrap_err();
        assert!(format!("{err:#}").contains("2 new sequences;"));
    }

    /// Every `--if-match` refusal exits 2 — the mismatch, the new file,
    /// *and* the malformed argument.
    ///
    /// The last one asserted 1 until 2026-10-29, on the strength of a
    /// split Python turned out not to make: `--if-match xyz` exits 2
    /// over there, measured. See [`normalise_if_match`].
    #[test]
    fn every_if_match_refusal_exits_two() {
        let conflict = check_if_match("deadbeef", Some("ff4938cc03ca2b40")).unwrap_err();
        assert_eq!(crate::code_of(&conflict), crate::NOT_FOUND);

        let new_file = check_if_match("deadbeef", None).unwrap_err();
        assert_eq!(crate::code_of(&new_file), crate::NOT_FOUND);

        let malformed = check_if_match("xyz", Some("ff4938cc03ca2b40")).unwrap_err();
        assert_eq!(crate::code_of(&malformed), crate::NOT_FOUND);

        // And with no current content either, which is the arm that
        // reaches `normalise_if_match` before the `None` branch.
        let both_wrong = check_if_match("zz", None).unwrap_err();
        assert_eq!(crate::code_of(&both_wrong), crate::NOT_FOUND);
    }

    /// The three columns that make a blob binary, and the two numbers
    /// derived from it.
    ///
    /// `Content` is where every one of those decisions lives, so this
    /// is the test that would fail if a later change reached for
    /// `content.len()` or `line_count(…)` directly.
    #[test]
    fn binary_content_hashes_its_bytes_and_counts_no_lines() {
        // Not valid UTF-8: a lone 0x84 continuation, which is the byte
        // Python's incident report names.
        let raw: &[u8] = &[0x84, 0x00, 0xff, b'\n', b'\n'];
        // Through an owned copy rather than `str::from_utf8(raw)`:
        // clippy const-evaluates the literal form and rejects it as a
        // call that always fails, which is exactly what this is
        // asserting. The precondition is worth stating — a "binary"
        // fixture that decoded would test the text path under a
        // binary name.
        assert!(String::from_utf8(raw.to_vec()).is_err());
        let c = Content::Binary(raw);

        assert_eq!(c.size_bytes(), 5);
        // Two newlines in there, and the count is still 0: Python's
        // `0 if is_binary`, not a line count that happens to agree.
        assert_eq!(c.line_count(), 0);
        assert!(c.text().is_none());
        assert_eq!(c.hash(), hash_bytes(raw));
        assert_eq!(c.hash().len(), 64);
    }

    /// Text reaching `Content` keeps every number it had before the
    /// enum existed — the same hash, the same size, the same quirky
    /// line count.
    #[test]
    fn text_content_is_unchanged_by_going_through_the_enum() {
        for s in ["", "a", "a\n", "héllo\n", "a\nb\n"] {
            let c = Content::Text(s);
            assert_eq!(c.hash(), content_hash(s), "{s:?}");
            assert_eq!(c.size_bytes(), s.len() as i64, "{s:?}");
            assert_eq!(c.line_count(), line_count(s), "{s:?}");
            assert_eq!(c.text(), Some(s), "{s:?}");
        }
        // Multibyte: size is bytes, not characters. The same split
        // `patch_summary` records.
        assert_eq!(Content::Text("é").size_bytes(), 2);
    }

    /// `From<&str>` is what keeps every text call site reading as it
    /// did, so it has to produce the text variant and not a byte one.
    #[test]
    fn a_str_converts_to_the_text_variant() {
        let c: Content<'_> = "hello\n".into();
        assert_eq!(c.text(), Some("hello\n"));
        assert_eq!(c.line_count(), 2);
    }

    /// Python's `if not content` is false for `''` and for `b''`, so
    /// the CLI's empty-input refusal has to see both the same way.
    #[test]
    fn emptiness_is_the_same_question_for_both_variants() {
        assert!(Content::Text("").is_empty());
        assert!(Content::Binary(b"").is_empty());
        assert!(!Content::Text("\0").is_empty());
        assert!(!Content::Binary(&[0u8]).is_empty());
    }

    #[test]
    fn if_match_needs_eight_hex_characters() {
        assert!(normalise_if_match("abcdef12").is_ok());
        // Uppercase is accepted and folded, since every display path
        // truncates and some of them upcase.
        assert_eq!(normalise_if_match("ABCDEF12").unwrap(), "abcdef12");
        assert_eq!(normalise_if_match("  abcdef12  ").unwrap(), "abcdef12");
        // Too short.
        assert!(normalise_if_match("abcdef1").is_err());
        // Not hex.
        assert!(normalise_if_match("abcdefgh").is_err());
        assert!(normalise_if_match("").is_err());
    }

    #[test]
    fn if_match_accepts_a_prefix_and_rejects_a_mismatch() {
        const HASH: &str = "ff4938cc03ca2b40be9d7c85e8b7001f";
        let current = Some(HASH);
        assert!(check_if_match("ff4938cc", current).is_ok());
        assert!(check_if_match("FF4938CC03CA2B40", current).is_ok());
        // The whole hash, not a prefix of it.
        assert!(check_if_match(HASH, current).is_ok());

        let err = check_if_match("deadbeef", current).unwrap_err();
        let msg = format!("{err:#}");
        // Both hashes in the message, truncated the way every other
        // display path truncates them.
        assert!(msg.contains("deadbeef"), "{msg}");
        assert!(msg.contains("ff4938cc03ca"), "{msg}");
        assert!(msg.contains("would revert it"), "{msg}");
    }

    /// `--if-match` against a file that does not exist is a refusal
    /// with its own message, not a silent create. Python separates the
    /// two because "it is a new file, so there is no base to match" is
    /// a different mistake from a stale base.
    #[test]
    fn if_match_on_a_new_file_refuses_and_says_why() {
        let err = check_if_match("abcdef12", None).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("no current content"), "{msg}");
        assert!(msg.contains("new file"), "{msg}");
    }

    /// `--stage` is satisfied by a session and refused without one, and
    /// a write that did not ask for it is never refused.
    #[test]
    fn the_stage_guard_needs_a_session_and_only_when_asked() {
        let session = SessionId::in_test(1163);
        assert!(check_stage(true, Some(session)).is_ok());
        // The default path: no flag, no session, no refusal. This is the
        // case every `file set` ran before the auto-stage landed, and
        // breaking it would make the command require an identity it has
        // never required.
        assert!(check_stage(false, None).is_ok());
        assert!(check_stage(false, Some(session)).is_ok());
        assert!(check_stage(true, None).is_err());
    }

    /// Exit 1, the bad-input status — and the message names the remedy
    /// and the reason, because "needs a session" alone does not explain
    /// why a NULL will not do.
    #[test]
    fn the_stage_refusal_exits_one_and_says_what_a_null_owner_means() {
        let err = check_stage(true, None).unwrap_err();
        assert_eq!(crate::code_of(&err), crate::USAGE);
        let msg = format!("{err:#}");
        assert!(msg.contains("--session"), "{msg}");
        assert!(msg.contains(crate::SESSION_ID_ENV), "{msg}");
        assert!(msg.contains("unstaged"), "{msg}");
        // The consequence, not just the rule: a reader who does not know
        // what `publish` does with a NULL owner cannot judge the risk.
        assert!(msg.contains("publish"), "{msg}");
    }

    /// A short prefix must not match a *different* hash that merely
    /// shares its first characters by accident — `starts_with` is the
    /// right test and the length minimum is what makes it safe.
    #[test]
    fn a_prefix_matches_only_a_real_prefix() {
        let current = Some("abcdef1234567890");
        assert!(check_if_match("abcdef12", current).is_ok());
        assert!(check_if_match("abcdef13", current).is_err());
        // Longer than the stored hash cannot match.
        assert!(check_if_match("abcdef1234567890ff", current).is_err());
    }
}
