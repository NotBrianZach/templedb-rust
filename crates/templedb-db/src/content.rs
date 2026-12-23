//! `importer.content.ContentStore`'s read half: the record a commit
//! stores for one file.
//!
//! One function — [`read_file_content`] — plus the two tables it is a
//! function of and the decode it does. It is step 4 of the tree layer
//! and the first of `_scan_changes`'s three unported inputs; see the
//! README's porting order for why this half went first.
//!
//! # The newline translation is the whole of it
//!
//! Python's text branch is three lines and two of them move bytes:
//!
//! ```text
//! content_text  = file_path.read_text(encoding='utf-8')
//! content_bytes = content_text.encode('utf-8')
//! hash_sha256   = sha256(content_bytes)
//! ```
//!
//! `Path.read_text` opens in **text mode with `newline=None`**, which
//! is CPython's universal-newline translation: `\r\n` and a lone `\r`
//! both become `\n`. So `content_bytes` is not the file's bytes, and
//! `hash_sha256` is not the hash of the file — for any file holding a
//! carriage return they are a *translated* copy, and the stored
//! `file_size_bytes` is the translated length.
//!
//! That is the one thing in this function that a reasonable port would
//! get wrong, because nothing in the three lines says so. It is
//! reproduced rather than normalised away: the hash is the identity of
//! a `content_blobs` row, and a port that hashed the file's own bytes
//! would compute a different identity for every CRLF file TempleDB has
//! ever stored.
//!
//! The *binary* branch is `read_bytes()`, which does not translate. So
//! the two branches of the same function hash different things about
//! the same file, and which branch runs is decided by
//! [`BINARY_EXTENSIONS`] — 28 extensions — rather than by the content.
//! See [`is_binary_file`] for what that costs.
//!
//! # Two binary tests, two tables, and they are not the same question
//!
//! There are now three ways this codebase decides "is this binary",
//! and all three are Python's:
//!
//! ```text
//! tree::looks_binary        a NUL in the first 8 KB
//!                           -> scanner's generic fallback type
//! classify_path -> BINARY_ASSET_TYPES
//!                           179 path patterns, 14 asset types
//!                           -> whether the scan reads the file at all
//! is_binary_file            28 extensions
//!                           -> whether a commit stores text or bytes
//! ```
//!
//! The third is the narrowest, and it is the one that decides what gets
//! *written*. An extension that `classify_path` calls an asset type and
//! [`BINARY_EXTENSIONS`] does not know — `.webp`, `.wasm`, `.7z`,
//! `.flac`, `.class` — takes the text branch, and if its bytes happen
//! to decode as UTF-8 it is stored as text with its carriage returns
//! rewritten. Measured on the live fleet; see the README.
//!
//! # What this does not cover
//!
//! `ContentStore.store_content`, the modern path, which chooses between
//! inline and external storage and compresses. `read_file_content` is
//! the one `_scan_changes` calls, it is the only one a `templedb
//! commit` reaches, and it is marked `DEPRECATED` upstream while being
//! the live code path — the comment is older than the caller.

use std::io;
use std::path::Path;

use crate::fileset::hash_bytes;
use crate::tree::{count_lines, path_suffix};

/// `content.py`'s `BINARY_EXTENSIONS`, in its order.
///
/// A slice in source order rather than a sorted set, for
/// [`SCANNER_SKIP_DIRS`](crate::SCANNER_SKIP_DIRS)'s reason: the table
/// diffs against `content.py` line by line, so a transcription error is
/// a visible textual difference. The lookup is linear over 28 short
/// strings, which is cheaper than hashing the extension would be.
///
/// Every entry is ASCII and every entry begins with a dot, which is
/// what [`is_binary_file`] relies on to bound the damage a lowercase
/// disagreement could do.
///
/// `.svg` is in here, and it is text. That is upstream's call and it is
/// load-bearing rather than sloppy: `classify_path` also calls an
/// `.svg` an `image_svg`, which is in
/// [`BINARY_ASSET_TYPES`](crate::BINARY_ASSET_TYPES), so the scan does
/// not read it either. The two tables agree about this one.
#[rustfmt::skip]
pub const BINARY_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".bmp", ".ico", ".svg",
    ".pdf", ".zip", ".tar", ".gz", ".bz2", ".xz",
    ".exe", ".dll", ".so", ".dylib",
    ".woff", ".woff2", ".ttf", ".eot",
    ".mp3", ".mp4", ".avi", ".mov",
    ".db", ".sqlite", ".sqlite3",
];

/// `config.py`'s `TEMPLEDB_BLOB_INLINE_THRESHOLD`.
pub const INLINE_THRESHOLD_ENV: &str = "TEMPLEDB_BLOB_INLINE_THRESHOLD";

/// `config.BLOB_INLINE_THRESHOLD`'s default: 10 MiB.
pub const DEFAULT_INLINE_THRESHOLD: i128 = 10 * 1024 * 1024;

/// The size above which [`read_file_content`] answers `None`.
///
/// Read from the environment on every call, where Python reads it once
/// at `config` import. The difference is unobservable through the CLI —
/// one process, one value — and a function that reads the variable is
/// testable where a `OnceLock` would pin the first test's value for the
/// whole binary.
///
/// # A malformed value is the default here and a traceback there
///
/// Python's `int(os.environ.get(...))` raises `ValueError` at **import**
/// time, so a malformed value means no `templedb` command runs at all.
/// There is therefore no Python behaviour for this to match: a user who
/// sets `TEMPLEDB_BLOB_INLINE_THRESHOLD=big` never reaches a scan. This
/// returns the default instead of panicking, because nothing else in
/// this crate aborts a process over environment input.
///
/// # `i128`, and what a negative threshold means
///
/// Python's `int()` accepts a sign, so `-1` is a legal value and makes
/// the comparison `file_size > -1` true for every file — which is to
/// say it turns `read_file_content` off. Representable here rather than
/// clamped, because a port that silently read `-1` as `0` or as the
/// default would be the second kind of divergence this project treats
/// as a defect.
pub fn inline_threshold() -> i128 {
    match std::env::var(INLINE_THRESHOLD_ENV) {
        Ok(raw) => python_int(&raw).unwrap_or(DEFAULT_INLINE_THRESHOLD),
        Err(_) => DEFAULT_INLINE_THRESHOLD,
    }
}

/// Python's `int(str)` for the forms a byte count arrives in.
///
/// Surrounding whitespace is stripped, an optional `+`/`-` sign is
/// accepted, and a single underscore is allowed between digits —
/// `int(" 10_485_760 ")` is 10485760, and none of those three are
/// `i128::from_str`'s.
///
/// **Not** covered, and named rather than left to be discovered:
/// Python's `int()` also accepts any Unicode decimal digit, so
/// `int("١٢")` is 12. Carrying a `Nd` table for an environment variable
/// is not a trade this makes; a shell does not produce Eastern Arabic
/// numerals for a byte count, and the failure mode is the documented
/// one above — fall back to the default.
fn python_int(raw: &str) -> Option<i128> {
    // Python's `str.strip()` with no argument, which is Unicode
    // whitespace rather than ASCII. `char::is_whitespace` is the
    // `White_Space` property; CPython's `str.strip()` uses
    // `Py_UNICODE_ISSPACE`, which adds the four information
    // separators. They differ on `\x1c`-`\x1f`, which cannot appear
    // either side of a digit in anything a shell passes, so the
    // difference is named and not reproduced here. See `tree.rs` for
    // the place the same gap *is* reproduced, because there it decides
    // a stored value.
    let body = raw.trim();
    let (sign, digits) = match body.strip_prefix('-') {
        Some(rest) => (-1i128, rest),
        None => (1i128, body.strip_prefix('+').unwrap_or(body)),
    };
    if digits.is_empty() {
        return None;
    }
    let mut value: i128 = 0;
    let mut previous_was_digit = false;
    for ch in digits.chars() {
        if ch == '_' {
            // Python requires a digit on both sides of an underscore.
            if !previous_was_digit {
                return None;
            }
            previous_was_digit = false;
            continue;
        }
        let digit = ch.to_digit(10)?;
        if !ch.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(i128::from(digit))?;
        previous_was_digit = true;
    }
    if !previous_was_digit {
        return None;
    }
    Some(sign * value)
}

/// Which of the two shapes a `content_blobs` row holds.
///
/// Python's `FileContent` carries `content_type`, `content_text`,
/// `content_blob`, `encoding` and `line_count` as five independent
/// fields with a comment saying exactly one of the two payloads is
/// populated. This is the one place the port does not mirror the record
/// field for field, and the reason is that the invariant is the
/// interesting part: `content_blobs`' own DDL in this repository says
/// "exactly one of these is populated", and four loose `Option`s can
/// express three states that no writer may produce.
///
/// The five Python fields are still available by name — see
/// [`FileContent::content_type`] and its neighbours — so a writer can
/// bind five columns without destructuring an enum, and a future
/// `file set --binary` reads the same accessors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// `content_type='text'`, `encoding='utf-8'`.
    Text {
        /// The **newline-translated** decode. See the module header.
        text: String,
        /// `len(text.splitlines())`, which is
        /// [`count_lines`](crate::count_lines) and not
        /// [`line_count`](crate::line_count).
        line_count: usize,
    },
    /// `content_type='binary'`, `encoding=None`, `line_count=None`.
    ///
    /// The file's own bytes, untranslated.
    Binary(Vec<u8>),
}

/// Python's `FileContent`, by the five names its fields have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileContent {
    /// Text or bytes, and never both. See [`Body`].
    pub body: Body,
    /// `len(content_bytes)` — the length of what is *stored*, not
    /// `stat().st_size`.
    ///
    /// Equal to the file's size for a binary file and for any text file
    /// with no carriage return in it, and smaller for every other text
    /// file. The two are different measurements and only one of them
    /// reaches `content_blobs.file_size_bytes`.
    pub file_size: u64,
    /// `sha256(content_bytes)`, lowercase hex — the identity of the
    /// `content_blobs` row, over the same bytes [`Self::file_size`]
    /// counts.
    pub hash_sha256: String,
}

impl FileContent {
    /// `content_type`: `"text"` or `"binary"`.
    pub fn content_type(&self) -> &'static str {
        match self.body {
            Body::Text { .. } => "text",
            Body::Binary(_) => "binary",
        }
    }

    /// `content_text`, or `None` for a binary file.
    pub fn content_text(&self) -> Option<&str> {
        match &self.body {
            Body::Text { text, .. } => Some(text),
            Body::Binary(_) => None,
        }
    }

    /// `content_blob`, or `None` for a text file.
    pub fn content_blob(&self) -> Option<&[u8]> {
        match &self.body {
            Body::Text { .. } => None,
            Body::Binary(bytes) => Some(bytes),
        }
    }

    /// `encoding`: `Some("utf-8")` for text, `None` for binary.
    ///
    /// Python writes the literal string and never reads it back to
    /// choose a decoder, which is why it is a `&'static str` here: no
    /// value other than `utf-8` is reachable, and a column that could
    /// hold one would be a different design.
    pub fn encoding(&self) -> Option<&'static str> {
        match self.body {
            Body::Text { .. } => Some("utf-8"),
            Body::Binary(_) => None,
        }
    }

    /// `line_count`, or `None` for a binary file.
    ///
    /// `None` rather than `0`, which is Python's, and the distinction
    /// is the one [`ScannedFile::component_name`](crate::ScannedFile)
    /// makes: "not counted" is a different claim from "counted and
    /// empty". `scan_directory` writes a literal `0` for an asset and
    /// this writes `None` for a binary file, and the two really do
    /// disagree — they feed different columns.
    pub fn line_count(&self) -> Option<usize> {
        match self.body {
            Body::Text { line_count, .. } => Some(line_count),
            Body::Binary(_) => None,
        }
    }
}

/// `ContentStore.is_binary_file`: is the lowercased suffix in
/// [`BINARY_EXTENSIONS`]?
///
/// Takes the **name** rather than a path, which is
/// [`extract_component_name`](crate::extract_component_name)'s
/// precedent and is not a convenience: `PurePath.suffix` is a function
/// of `PurePath.name` alone, so a signature taking a path would be
/// claiming the directories matter. [`path_suffix`] is shared with
/// `tree.rs` rather than copied, because it reproduces CPython
/// **3.13**'s `suffix` and 3.14 rewrote it — one copy of that rule, or
/// the two consumers drift on `a.` and `..py`.
///
/// # The lowercase is Python's and the bound is the table's
///
/// `str.lower()` is Unicode full lowercasing and so is
/// `str::to_lowercase`, and they are not obviously the same function.
/// What makes the difference unable to matter is that every entry in
/// [`BINARY_EXTENSIONS`] is ASCII: a disagreement can only change this
/// answer if one side maps some code point *into* ASCII where the other
/// does not. Both sides' complete list of such code points is compared
/// in `tree_parity.rs`, and it is `A`-`Z` plus `U+212A KELVIN SIGN` on
/// each — 27 code points, same mapping, no residue.
pub fn is_binary_file(file_name: &str) -> bool {
    let suffix = path_suffix(file_name);
    if suffix.is_empty() {
        return false;
    }
    let lowered = suffix.to_lowercase();
    BINARY_EXTENSIONS.contains(&lowered.as_str())
}

/// CPython text mode with `newline=None`: strict UTF-8, then universal
/// newlines.
///
/// `None` is `UnicodeDecodeError` — which is the signal
/// [`read_file_content`] turns into its binary branch — and `Some` is
/// the string `read_text` returns.
///
/// Two translations and no others: `\r\n` becomes `\n` and a lone `\r`
/// becomes `\n`. The other nine characters
/// [`count_lines`](crate::count_lines) breaks on are untouched, which
/// is the difference between universal newlines and `str.splitlines`
/// and is why this is not that function.
///
/// Strict rather than
/// [`decode_utf8_ignoring_errors`](crate::decode_utf8_ignoring_errors):
/// the scanner reads with `errors='ignore'` and the content store reads
/// with the default, so one of them silently drops bad bytes and the
/// other refuses the file. Both are reproduced, in the module that
/// owns each.
///
/// A file with no `\r` in it is decoded and copied once; the scan for
/// `\r` is one pass over bytes already in cache.
pub fn decode_universal_newlines(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    if !text.contains('\r') {
        return Some(text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\r') {
        out.push_str(&rest[..at]);
        out.push('\n');
        // `\r` is one byte, and `\r\n` collapses to the single `\n`
        // just pushed.
        rest = &rest[at + 1..];
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    out.push_str(rest);
    Some(out)
}

/// `ContentStore.read_file_content`: the record, or `None` for a file
/// too large to store inline.
///
/// # The three answers
///
/// ```text
/// Err(..)     the file could not be stat'd or read
/// Ok(None)    stat().st_size > inline_threshold()
/// Ok(Some(_)) the record
/// ```
///
/// `Err` rather than `Ok(None)` for an unreadable file because that is
/// Python's: `read_file_content` catches `UnicodeDecodeError` and
/// nothing else, so a vanished or unreadable file raises out of it. Its
/// caller `_scan_changes` does not catch either, and `commit()`'s
/// blanket `except Exception` turns it into "Commit failed" — so a file
/// that disappears between the scan and the read aborts the whole
/// commit. Reproduced as an error return rather than smoothed over,
/// because smoothing it over would make this port commit something
/// Python refuses to.
///
/// `Ok(None)` is the answer with teeth. `_scan_changes` does `if not
/// content: continue`, so a file over the threshold is **silently
/// omitted from the commit** — it is not an addition, not a
/// modification, and not in the `skipped_files` warning either, because
/// that list is the *scanner's* and the scanner admitted this file
/// happily. A commit reporting success with two files when it should
/// have had three is the exact failure upstream's own comment on that
/// warning describes; the warning does not cover this door. Reported
/// and not fixed: see the README.
///
/// # One read where Python takes two
///
/// Python's fallback path reads the file twice — `read_text` raises
/// part-way through, and the `except` branch calls `read_bytes()`. This
/// reads once and decodes the buffer it already has.
///
/// A deliberate divergence, and not only for cost. Python's two reads
/// can disagree: a file rewritten between them is hashed as the second
/// read's bytes while having been rejected as the first read's, so the
/// `content_blobs` identity it stores belongs to bytes no decode ever
/// saw. One read cannot disagree with itself.
pub fn read_file_content(path: &Path) -> io::Result<Option<FileContent>> {
    read_file_content_at(path, inline_threshold())
}

/// [`read_file_content`] with the threshold supplied.
///
/// The seam the boundary test needs. `pub(crate)` rather than public:
/// Python has no such parameter, so a caller choosing its own threshold
/// would be answering a question `_scan_changes` cannot ask.
pub(crate) fn read_file_content_at(
    path: &Path,
    threshold: i128,
) -> io::Result<Option<FileContent>> {
    // `std::fs::metadata` follows symlinks, which is `Path.stat()`.
    let size = i128::from(std::fs::metadata(path)?.len());
    if size > threshold {
        return Ok(None);
    }
    // The name, as `PurePath.name` would give it. A non-UTF-8 name goes
    // through lossily where Python's `os.fsdecode` uses
    // `surrogateescape`, and the two cannot disagree about *this*
    // question: neither `U+FFFD` nor a lone surrogate can appear in an
    // ASCII extension, so a name whose suffix is in the table decoded
    // identically on both sides.
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = std::fs::read(path)?;
    if is_binary_file(&name) {
        return Ok(Some(binary(bytes)));
    }
    match decode_universal_newlines(&bytes) {
        Some(text) => {
            let line_count = count_lines(&text);
            let stored = text.as_bytes();
            Ok(Some(FileContent {
                file_size: stored.len() as u64,
                hash_sha256: hash_bytes(stored),
                body: Body::Text { text, line_count },
            }))
        }
        None => Ok(Some(binary(bytes))),
    }
}

/// The binary branch's record: the file's own bytes, hashed as read.
fn binary(bytes: Vec<u8>) -> FileContent {
    FileContent {
        file_size: bytes.len() as u64,
        hash_sha256: hash_bytes(&bytes),
        body: Body::Binary(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table is the one `content.py` declares, and the shape every
    /// entry has is what bounds the lowercase question.
    #[test]
    fn every_binary_extension_is_a_lowercase_ascii_dotted_suffix() {
        assert_eq!(BINARY_EXTENSIONS.len(), 28);
        for ext in BINARY_EXTENSIONS {
            assert!(ext.starts_with('.'), "{ext} does not begin with a dot");
            assert!(ext.is_ascii(), "{ext} is not ASCII");
            assert_eq!(*ext, ext.to_lowercase(), "{ext} is not already lowercase");
            assert!(
                ext.len() > 1,
                "a bare dot would match every dotfile's empty suffix"
            );
        }
    }

    /// `.lower()` runs before the lookup, so case is not part of the
    /// table.
    #[test]
    fn the_extension_test_is_case_folded_and_suffix_only() {
        assert!(is_binary_file("logo.PNG"));
        assert!(is_binary_file("logo.png"));
        assert!(is_binary_file("archive.TAR"));
        assert!(!is_binary_file("notes.md"));
        // The suffix is the last dotted run, so a binary extension in
        // the middle of a name is not one.
        assert!(!is_binary_file("logo.png.txt"));
        assert!(is_binary_file("logo.txt.png"));
    }

    /// `U+212A KELVIN SIGN` lowercases to ASCII `k`, which is the one
    /// non-ASCII code point that can reach into the table at all — and
    /// it still does not, because no entry ends in `k`.
    #[test]
    fn a_non_ascii_lowercase_cannot_enter_the_table() {
        assert_eq!("\u{212A}".to_lowercase(), "k");
        assert!(!is_binary_file("x.\u{212A}"));
        assert!(!BINARY_EXTENSIONS.iter().any(|e| e.ends_with('k')));
    }

    /// A dotfile has no suffix, and an empty suffix must not match the
    /// table by accident.
    #[test]
    fn the_shapes_with_no_suffix_are_not_binary() {
        assert!(!is_binary_file(".png"));
        assert!(!is_binary_file("justfile"));
        assert!(!is_binary_file(""));
        // CPython 3.13's rule, shared with `tree.rs`: a trailing dot is
        // not a suffix. 3.14 disagrees and the reference binary runs
        // 3.13.
        assert!(!is_binary_file("logo.png."));
    }

    /// The two translations, and the nine characters that are not
    /// translated.
    #[test]
    fn universal_newlines_rewrites_cr_and_crlf_and_nothing_else() {
        assert_eq!(decode_universal_newlines(b"a\r\nb").unwrap(), "a\nb");
        assert_eq!(decode_universal_newlines(b"a\rb").unwrap(), "a\nb");
        assert_eq!(decode_universal_newlines(b"a\nb").unwrap(), "a\nb");
        // `\r\r\n` is two boundaries and becomes two newlines, which is
        // the case a naive `replace("\r\n", "\n").replace("\r", "\n")`
        // also gets right and a `replace("\r", "\n")` first does not.
        assert_eq!(decode_universal_newlines(b"\r\r\n").unwrap(), "\n\n");
        assert_eq!(decode_universal_newlines(b"\n\r").unwrap(), "\n\n");
        assert_eq!(decode_universal_newlines(b"\r").unwrap(), "\n");
        // Everything else `splitlines` breaks on survives the decode.
        for raw in [
            "a\u{0b}b",
            "a\u{0c}b",
            "a\u{1c}b",
            "a\u{1d}b",
            "a\u{1e}b",
            "a\u{85}b",
            "a\u{2028}b",
            "a\u{2029}b",
        ] {
            assert_eq!(
                decode_universal_newlines(raw.as_bytes()).unwrap(),
                raw,
                "{raw:?} was translated and should not have been"
            );
        }
    }

    /// Strict, where the scanner's decode is `errors='ignore'`.
    #[test]
    fn an_invalid_sequence_is_a_decode_failure_and_not_a_deletion() {
        assert!(decode_universal_newlines(b"def f\x80oo").is_none());
        // The same bytes through the scanner's decode keep going.
        assert_eq!(
            crate::decode_utf8_ignoring_errors(b"def f\x80oo"),
            "def foo"
        );
    }

    /// A throwaway directory under the test binary's own temp space.
    ///
    /// Hand-rolled for `tree.rs`'s reason: this port has added exactly
    /// one dependency and argued for it.
    fn fixture(name: &str) -> std::path::PathBuf {
        crate::scratch::claim(
            std::env::temp_dir().join(format!("templedb-content-{name}-{}", std::process::id())),
        )
    }

    /// A CRLF text file stores fewer bytes than it has, and a hash of
    /// bytes that are not on disk.
    #[test]
    fn a_crlf_text_file_is_stored_translated() {
        let dir = fixture("crlf");
        let path = dir.join("notes.md");
        std::fs::write(&path, b"one\r\ntwo\r\n").unwrap();
        let got = read_file_content(&path).unwrap().unwrap();
        assert_eq!(got.content_text(), Some("one\ntwo\n"));
        assert_eq!(got.file_size, 8);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 10);
        assert_eq!(got.hash_sha256, crate::content_hash("one\ntwo\n"));
        // And the hash of the file itself is a different value, which
        // is what `file set` and `file mirror` would compute.
        assert_ne!(got.hash_sha256, crate::content_hash("one\r\ntwo\r\n"));
        assert_eq!(got.line_count(), Some(2));
        assert_eq!(got.encoding(), Some("utf-8"));
        assert_eq!(got.content_type(), "text");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The binary branch does not translate, so the same bytes keep
    /// their carriage returns — chosen by the *extension* rather than
    /// by the content.
    #[test]
    fn the_binary_branch_keeps_the_bytes_the_text_branch_would_have_rewritten() {
        let dir = fixture("branches");
        let as_binary = dir.join("blob.png");
        let as_text = dir.join("blob.md");
        std::fs::write(&as_binary, b"one\r\ntwo\r\n").unwrap();
        std::fs::write(&as_text, b"one\r\ntwo\r\n").unwrap();
        let binary = read_file_content(&as_binary).unwrap().unwrap();
        let text = read_file_content(&as_text).unwrap().unwrap();
        assert_eq!(binary.content_type(), "binary");
        assert_eq!(binary.content_blob(), Some(&b"one\r\ntwo\r\n"[..]));
        assert_eq!(binary.file_size, 10);
        assert_eq!(binary.line_count(), None);
        assert_eq!(binary.encoding(), None);
        assert_ne!(binary.hash_sha256, text.hash_sha256);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An undecodable text-extension file falls to the binary branch,
    /// with the file's own bytes.
    #[test]
    fn a_text_extension_that_does_not_decode_is_stored_as_bytes() {
        let dir = fixture("undecodable");
        let path = dir.join("broken.md");
        std::fs::write(&path, b"a\r\n\x80b").unwrap();
        let got = read_file_content(&path).unwrap().unwrap();
        assert_eq!(got.content_type(), "binary");
        assert_eq!(got.content_blob(), Some(&b"a\r\n\x80b"[..]));
        assert_eq!(got.file_size, 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `>` and not `>=`: a file of exactly the threshold is stored.
    #[test]
    fn the_size_test_is_strictly_greater_than_the_threshold() {
        let dir = fixture("threshold");
        let path = dir.join("big.md");
        std::fs::write(&path, b"0123456789").unwrap();
        assert!(read_file_content_at(&path, 9).unwrap().is_none());
        assert!(read_file_content_at(&path, 10).unwrap().is_some());
        assert!(read_file_content_at(&path, 11).unwrap().is_some());
        // Python's `-1` turns the function off, and an empty file is
        // not an exception to that.
        std::fs::write(&path, b"").unwrap();
        assert!(read_file_content_at(&path, -1).unwrap().is_none());
        assert!(read_file_content_at(&path, 0).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A missing file is an error, not an absence — which is what makes
    /// `_scan_changes` abort rather than omit.
    #[test]
    fn a_vanished_file_is_an_error_and_not_a_none() {
        let dir = fixture("missing");
        let err = read_file_content(&dir.join("never-existed.md")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `int()`'s leniency, and the forms that fall back to the default.
    #[test]
    fn the_threshold_parses_the_forms_pythons_int_accepts() {
        assert_eq!(python_int("10"), Some(10));
        assert_eq!(python_int("  12  "), Some(12));
        assert_eq!(python_int("+12"), Some(12));
        assert_eq!(python_int("-1"), Some(-1));
        assert_eq!(python_int("10_485_760"), Some(10_485_760));
        assert_eq!(python_int("0"), Some(0));
        // Python rejects all of these too, and so raises ValueError at
        // import where this falls back.
        assert_eq!(python_int(""), None);
        assert_eq!(python_int("_1"), None);
        assert_eq!(python_int("1_"), None);
        assert_eq!(python_int("1__2"), None);
        assert_eq!(python_int("1.5"), None);
        assert_eq!(python_int("10MB"), None);
        assert_eq!(python_int("-"), None);
        // The named divergence: Python accepts this one and this does
        // not.
        assert_eq!(python_int("\u{0661}\u{0662}"), None);
    }

    /// An empty file is text with zero lines, and its hash is
    /// `sha256("")`.
    #[test]
    fn an_empty_file_is_empty_text_rather_than_empty_bytes() {
        let dir = fixture("empty");
        let path = dir.join("empty.md");
        std::fs::write(&path, b"").unwrap();
        let got = read_file_content(&path).unwrap().unwrap();
        assert_eq!(got.content_type(), "text");
        assert_eq!(got.content_text(), Some(""));
        assert_eq!(got.file_size, 0);
        assert_eq!(got.line_count(), Some(0));
        assert_eq!(
            got.hash_sha256,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The line count here is `count_lines` and not `line_count`, and
    /// the two disagree about almost every file.
    #[test]
    fn the_stored_line_count_is_the_scanners_definition() {
        let dir = fixture("counts");
        let path = dir.join("three.md");
        std::fs::write(&path, b"a\nb\nc\n").unwrap();
        let got = read_file_content(&path).unwrap().unwrap();
        assert_eq!(got.line_count(), Some(3));
        assert_eq!(crate::count_lines("a\nb\nc\n"), 3);
        // `file set` would record four for the same bytes.
        assert_eq!(crate::line_count("a\nb\nc\n"), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
