//! `templedb search ...` reads.
//!
//! The division of labour here is the point. SQL narrows the candidate
//! files with a `LIKE` that both engines read identically; everything
//! that decides the answer — which files match, their order, the
//! excerpt — happens in [`crate::textsearch`], once, for both
//! backends. Neither engine's full-text index is consulted.
//!
//! That is not the arrangement this port started with, and the reason
//! for the change is in `textsearch.rs`: FTS5 and Postgres `tsvector`
//! disagree about a quarter of the hit set on this corpus, because one
//! stems with Porter and the other with Porter2. A command whose
//! answer depends on which database it is pointed at, with nothing in
//! the output to say so, is the failure this port exists to remove.

use crate::dialect::Dialect;
use crate::like::escape_like;
use crate::store::Store;
use crate::textsearch::{bm25, occurrences, snippet, CorpusStats, Query};
use crate::value::Value;
use anyhow::{Context, Result};

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub project: String,
    pub path: String,
    pub snippet: String,
}

/// One row of `search files`, which matches on the *path* and reads no
/// content at all.
///
/// `lines_of_code` stays an `Option` rather than being coalesced,
/// because Python prints `str(None)` — the literal word `None` — for the
/// 576 of 2,780 rows that have no count, and that is in the table being
/// diffed. Coalescing to 0 here would be the same divergence this README
/// records for `project list`, reintroduced in a command where it is
/// avoidable.
#[derive(Debug, Clone)]
pub struct FileNameHit {
    pub project: String,
    pub path: String,
    pub type_name: String,
    pub lines_of_code: Option<i64>,
}

/// How many candidate files are read before ranking.
///
/// Ranking needs every candidate's text, so this is the one place the
/// command's memory use is bounded. The live corpus has 2,591 current
/// text files in total — recounted 2026-12-21 off the same three
/// predicates [`corpus_stats`] counts, which is the quantity this
/// sentence always meant and said 2,063 of until then — so the cap
/// cannot bite today; it exists so that
/// a corpus ten times larger degrades by dropping documents loudly
/// rather than by reading gigabytes silently. [`search_content`]
/// reports when it truncates.
const MAX_CANDIDATES: usize = 20_000;

/// Full-text search over current file contents.
///
/// Returns the hits in descending relevance, with `(project, path)` as
/// the tie-break so two runs agree and so the two backends agree. The
/// candidate query's own `ORDER BY` fixes the order ties are broken in
/// before the sort ever sees them.
///
/// The second return value is the number of candidates dropped by
/// [`MAX_CANDIDATES`], so the caller can say so rather than present a
/// truncated search as a complete one.
pub fn search_content(
    store: &dyn Store,
    pattern: &str,
    project: Option<&str>,
    limit: i64,
) -> Result<(Vec<SearchHit>, usize)> {
    let query = Query::parse(pattern);
    if query.is_empty() {
        anyhow::bail!("empty search query");
    }

    // One case-insensitive substring test per term, ANDed.
    //
    // # The prefilter does not have to agree with the matcher
    //
    // It only has to be *no narrower*. The authority on what matches is
    // `textsearch`, which folds ASCII only; the prefilter may fold more
    // and merely hand over candidates that the matcher then discards.
    // That asymmetry is what lets the operator differ per dialect:
    //
    //   * SQLite's `LIKE` is already case-insensitive for ASCII, so it
    //     matches the matcher exactly and needs no help.
    //   * Postgres's `LIKE` is case-sensitive, so it reads a
    //     pre-lowercased copy of the column instead.
    //
    // **On case the two are the same predicate, not one broader than
    // the other** — this said that `lower()` folds the full Unicode
    // range until 2026-12-21, which depends on a ctype the cluster this
    // port owns does not have. See the measurement at the `tf` drop
    // below. What does make the Postgres side broader is the escape:
    // `text_lower` is generated from the *escaped* `content_text`, so a
    // document holding U+0000 reads as holding a `'0'`. Broader is the
    // safe direction for the candidate set and was the unsafe one for
    // `df`; step 80 is that fix.
    //
    // The pre-lowercased column is also what makes this affordable on
    // Postgres, and the two obvious alternatives were measured first:
    // `ILIKE` on `content_text` costs 1,341 ms for `run` (the trigram
    // index is not even used, because `%run%` is one trigram present in
    // nearly every document, so a sequential scan wins and
    // case-insensitive matching is slow per byte), and
    // `LOWER(content_text) LIKE` costs 1,237 ms even for a rare term
    // because the function call hides the column from the planner.
    // Against `text_lower`, case-sensitive `LIKE` does `run` in 249 ms.
    //
    // # `CAST(?1 AS TEXT)`
    //
    // Not decoration. Postgres resolves a parameter's type from how it
    // is used, and `$1 IS NULL` says nothing — it rejects the statement
    // outright with "could not determine data type of parameter $1".
    // `CAST` tells it, and `CAST(x AS TEXT)` is the spelling both
    // engines accept; Postgres's own `?1::text` is a syntax error in
    // SQLite. The predicate had been written the uncast way since
    // before there was a Postgres backend to reject it.
    //
    // `?1` is the project filter so the per-term placeholders can be
    // numbered from 2 without the count depending on whether a project
    // was given.
    // The column the prefilter reads is the one thing here that is not
    // the same on both backends. `text_lower` is a generated column
    // that only the mirror's schema has; SQLite reads the original,
    // because its `LIKE` already folds case.
    let filter_col = match store.dialect() {
        Dialect::Sqlite => "cb.content_text",
        Dialect::Postgres => "cb.text_lower",
    };
    let mut params: Vec<Value> = vec![Value::from(project)];
    let mut clauses = String::new();
    for (i, term) in query.terms.iter().enumerate() {
        clauses.push_str(&format!(
            "\n            AND {filter_col} LIKE ?{} ESCAPE '\\'",
            i + 2
        ));
        // The term is a literal, not a pattern. `_` is in a third of
        // the identifiers in this corpus and LIKE would read it as "any
        // character", which is the same bug the README records for
        // `entity search` and `file ls`.
        //
        // On Postgres the pattern is additionally escaped the way the
        // *stored* text is, because `text_lower` is generated from the
        // escaped `content_text`. `pgtext::escape` leaves every other
        // term untouched, so this is a no-op for real queries and
        // correct for the ones it is not.
        //
        // **This comment used to say the prefilter "silently drops the
        // candidate" without it, and that is wrong for both characters.**
        // Measured 2026-12-18 by deleting this branch and running
        // `tests/backend_parity.rs`'s five cases — 2 of 5 caught, and not
        // the two the sentence predicted:
        //
        //   * **U+0001: nothing is dropped.** The escape maps U+0001 to
        //     U+0001 `'1'`, so the raw introducer is still a substring of
        //     the stored form and an unescaped `LIKE` still selects the
        //     row. The prefilter merely gets broader, which this
        //     function's own doctrine says is the safe direction — and
        //     `textsearch` then narrows it correctly. Both NUL cases
        //     fail; neither U+0001 case does.
        //   * **U+0000: nothing is silent.** Postgres `text` cannot hold
        //     a NUL, so an unescaped NUL term is rejected on the wire
        //     with `invalid byte sequence for encoding "UTF8": 0x00`.
        //     The arm fails loudly rather than answering wrongly.
        //
        // So the branch is load-bearing for U+0000 only, where it turns
        // an error into an answer, and `argv` cannot carry a U+0000 — only
        // a library caller reaches it. Kept because the cost is one
        // `Cow::Borrowed` on every real term and the alternative is a
        // crash on an input the function accepts.
        //
        // The LIKE escaping happens *after*, since U+0001 is not a LIKE
        // metacharacter and the order would not matter — reading it in
        // one direction only is clearer. That claim is measured too:
        // applying the two in the reverse order is green on all five
        // cases. The reason is that neither transform can disturb the
        // other's alphabet: `pgtext::escape` never *introduces* a `%`,
        // `_` or `\` — the only characters it writes that were not in
        // its input are U+0001, `'0'` and `'1'` — and `escape_like`
        // neither reads nor writes U+0000 or U+0001, while the `\` it
        // does add is a character `escape` passes through untouched.
        // "Never emits" was the wording here until 2026-12-19 and is
        // false as written: `escape("50%")` returns `50%`. What the
        // commutation needs is *introduces*, and that is what holds.
        let term: &str = match store.dialect() {
            Dialect::Sqlite => term,
            Dialect::Postgres => &crate::pgtext::escape(term),
        };
        params.push(Value::from(format!("%{}%", escape_like(term))));
    }

    let rows = store
        .query(
            &format!(
                "SELECT p.slug, pf.file_path, cb.content_text
                   FROM file_contents fc
                   JOIN project_files pf ON pf.id = fc.file_id
                   JOIN projects p       ON p.id = pf.project_id
                   JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
                  WHERE fc.is_current = 1
                    AND pf.status = 'active'
                    AND cb.content_text IS NOT NULL
                    AND (CAST(?1 AS TEXT) IS NULL OR p.slug = ?1){clauses}
                  ORDER BY p.slug, pf.file_path"
            ),
            &params,
        )
        .context("searching file contents")?;

    let dropped = rows.len().saturating_sub(MAX_CANDIDATES);
    let corpus = corpus_stats(store)?;

    // Term frequencies and match positions per candidate, in one pass.
    struct Candidate {
        project: String,
        path: String,
        text: String,
        tf: Vec<usize>,
        spans: Vec<(usize, usize)>,
        bytes: usize,
    }
    let mut candidates = Vec::with_capacity(rows.len().min(MAX_CANDIDATES));
    let mut df = vec![0usize; query.terms.len()];

    for row in rows.iter().take(MAX_CANDIDATES) {
        let text = row.get_string(2)?;
        let mut tf = Vec::with_capacity(query.terms.len());
        let mut spans = Vec::new();
        for term in query.terms.iter() {
            let hits = occurrences(&text, term);
            tf.push(hits.len());
            spans.extend(hits.into_iter().map(|at| (at, at + term.len())));
        }
        // Not an edge case — this is where the prefilter being *broader*
        // than the matcher gets reconciled. The matcher is the authority
        // and it folds ASCII only, so a row the prefilter handed over
        // and the matcher does not count is dropped here, and the two
        // backends agree about the hit list.
        //
        // **What makes the Postgres prefilter broader is the escape, not
        // the collation**, measured 2026-12-21 and the other way round
        // from what this comment said until then. It said Postgres
        // `ILIKE` folds the full Unicode range, so `search content
        // ECOLE` hands over a file containing `école` and the branch is
        // reachable on Postgres and dead on SQLite. Neither half of that
        // survived measurement:
        //
        //   * The operator has not been `ILIKE` since this read moved
        //     to `text_lower`, and `lower()` folds under the database's
        //     ctype. The cluster this port owns is `initdb --no-locale`
        //     — `datcollate` and `datctype` are both `C` — so
        //     `lower('ÉCOLE')` is `École`, measured on PostgreSQL 18.6.
        //     ASCII and nothing else, which is exactly what SQLite's
        //     `LIKE` folds and exactly what `textsearch::fold` folds. On
        //     *case* the two prefilters are the same predicate, not one
        //     broader than the other.
        //   * The escape is what makes it broader. `mirror` stores a
        //     document's U+0000 as `U+0001 '0'`, so `text_lower` holds a
        //     `'0'` the file does not, and the term `0` selects that row
        //     on Postgres and not on SQLite. Reachable from a shell,
        //     unlike every other input `pgtext` decides: `0` and `1` are
        //     ordinary search terms.
        //
        // **Neither set contains the other**, and the first draft of
        // this comment claimed Postgres's was always the superset. The
        // containment argument for that direction holds: `escape` maps
        // one character at a time, so it distributes over concatenation,
        // and a term that is a substring of the raw text is a substring
        // of the escaped text once the term is escaped too. What it
        // misses is that a term carrying a U+0000 never reaches
        // SQLite's `LIKE` intact — the pattern is a NUL-terminated
        // string by the time the operator sees it, so `'%' || NUL ||
        // '%'` truncates to `%` and selects the whole corpus. Measured
        // on SQLite 3.53.3: `'abc' LIKE '%'||char(0)||'%'` is 1, and the
        // pattern's `length()` is 1 against 3 bytes. So SQLite's
        // prefilter is the broader one for a NUL term and the narrower
        // one for a `'0'`.
        //
        // Which is why the fix below is the one it is: `df` is made a
        // function of the matcher alone, so no containment claim has to
        // hold in either direction.
        if tf.contains(&0) {
            continue;
        }
        // **`df` counts survivors, not candidate rows**, and the
        // placement is the whole of step 80's fix.
        //
        // Counting it in the loop above — where it was until 2026-12-21
        // — counted a row the prefilter admitted and the matcher then
        // threw away. Since the Postgres prefilter is a strict superset
        // of SQLite's, that is the one quantity in this function the two
        // backends could still disagree about, and they did: a corpus of
        // three documents where one holds a NUL, searched for `alpha 0`,
        // gave `df` of `(2, 2)` on SQLite and `(3, 2)` on Postgres. Two
        // equal-length documents with mirror-image term frequencies then
        // ranked `a.rs, b.rs` on one engine and `b.rs, a.rs` on the
        // other. See `tests/backend_parity.rs`'s
        // `a-document-whose-escape-adds-the-term`.
        //
        // Below the drop, every survivor has a non-zero `tf` for every
        // term, so this adds 1 to every element and `idf` is a per-query
        // constant. That is not a change of ranking model: it is already
        // what the SQLite arm computed before the move, because there
        // the prefilter and the matcher are the same predicate and
        // nothing was ever dropped. The `tf`-conditional spelling is
        // kept rather than collapsed to `+= 1` because it says which
        // quantity this is, and because a future narrowing of the drop
        // rule would otherwise silently start counting documents that do
        // not contain the term.
        for (slot, n) in df.iter_mut().zip(&tf) {
            if *n > 0 {
                *slot += 1;
            }
        }
        spans.sort_unstable();
        candidates.push(Candidate {
            project: row.get_string(0)?,
            path: row.get_string(1)?,
            // UTF-8 bytes, and `corpus_stats` measures the corpus in
            // the same unit. This was `text.chars().count()` until
            // 2026-12-19; see `corpus_stats` for why the unit moved and
            // what it moved on live data. Every other length in this
            // loop was already a byte length — `occurrences` returns
            // byte offsets and `term.len()` is bytes — so this is the
            // cheap side of the change as well as the consistent one:
            // `len()` is O(1) where `chars().count()` walked the file a
            // second time.
            bytes: text.len(),
            text,
            tf,
            spans,
        });
    }

    // Score, then order by score descending with `(project, path)`
    // breaking ties. `sort_by` is stable and the candidate query
    // already returned them in `(slug, file_path)` order, so the
    // tie-break is implicit — but it is spelled out anyway, because
    // relying on a stable sort over an upstream `ORDER BY` is the kind
    // of invariant that survives until someone parallelises the loop.
    let mut scored: Vec<(f64, Candidate)> = candidates
        .into_iter()
        .map(|c| (bm25(&c.tf, &df, c.bytes, corpus), c))
        .collect();
    scored.sort_by(|(sa, a), (sb, b)| {
        sb.partial_cmp(sa)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| (&a.project, &a.path).cmp(&(&b.project, &b.path)))
    });

    let hits = scored
        .into_iter()
        .take(limit.max(0) as usize)
        .map(|(_, c)| SearchHit {
            project: c.project,
            path: c.path,
            snippet: snippet(&c.text, &c.spans),
        })
        .collect();
    Ok((hits, dropped))
}

/// Python's hardcoded `LIMIT 100` on `search files`, reproduced.
///
/// Unlike `search content`'s `--limit`, this is not a flag. Python's FTS
/// path applies no limit at all, which is what made a flag there the one
/// place this port is deliberately more capable; here Python *has* a
/// limit, so a flag would be a surface divergence bought for nothing.
const FILE_NAME_LIMIT: usize = 100;

/// Search file *paths*, reading no content.
///
/// Returns the hits in `project_files.id` order and a flag saying
/// whether the [`FILE_NAME_LIMIT`] cut the list short.
///
/// # The `ORDER BY` Python does not have
///
/// Python's query is `WHERE file_path LIKE ? LIMIT 100` with no
/// `ORDER BY` whatsoever, so *which* hundred rows it prints is the query
/// planner's choice. That is worse than an unstable order: it changes
/// which files you are told about. Measured 2026-11-17 over 55 patterns,
/// 48 of them matching more than 100 rows, SQLite returns exactly the
/// `ORDER BY id` sequence for every one of them — its plan is
/// `SCAN pf`, a rowid scan, and the view's leading table is
/// `project_files`. So `ORDER BY id` is what Python prints today, said
/// out loud.
///
/// Spelling it out is not tidiness. This port has two backends and the
/// sweep compares them against each other: a Postgres sequential scan
/// returns heap order, which after a `mirror` is insert order and after
/// anything else is not. Without a total key the two backends would
/// disagree about which hundred rows `LIMIT 100` keeps, and `id` is the
/// only total key this view carries that also reproduces Python.
///
/// # The pattern is escaped, and Python's is not
///
/// Python interpolates `f"%{pattern}%"` raw, so `_` means "any
/// character". Measured on the live corpus: 1,112 of the 2,780 paths
/// contain a literal underscore, and `search files get_` returns ten
/// rows of which **zero** contain `get_` — every hit is a wildcard
/// artefact. `set_` returns 321 against 5, `api_` 128 against 4. Same
/// bug `entity search` and the `file ls` prefix had, both since fixed
/// upstream; this is the copy that is still live. Escaping it is a
/// deliberate difference and the sweep carries a row for it.
pub fn search_files(
    store: &dyn Store,
    pattern: &str,
    project: Option<&str>,
) -> Result<(Vec<FileNameHit>, bool)> {
    // `?1` is the project filter, so the pattern's placeholder number
    // does not depend on whether one was given — the same arrangement
    // `search_content` uses, and `CAST(?1 AS TEXT)` for the same reason:
    // Postgres cannot infer a parameter's type from `$1 IS NULL` alone.
    //
    // One row past the cap is read so the caller can say the list was
    // cut, rather than a second `COUNT(*)` over the same predicate.
    //
    // # `LOWER(file_path)`, and why the pattern is ASCII-folded
    //
    // Python writes a bare `file_path LIKE ?` and gets
    // case-insensitive matching for free, because SQLite's `LIKE` folds
    // ASCII case. Postgres's does not. Left bare, this query found
    // `bza/NIX_FLAKE_GUIDE.md` for `search files flake` on SQLite and
    // not on Postgres — caught by the cross-backend sweep on
    // 2026-11-17, which is the failure that stage exists for and the
    // one a byte-diff against Python could never see, since Python has
    // only the one engine.
    //
    // `LOWER(col) LIKE <folded pattern>` is `entity search`'s shape and
    // it agrees on both: SQLite's `LOWER()` is ASCII-only, and so is
    // Postgres's on a `COLLATE "C"` column — measured, both return
    // `École_Ä.md` for `ÉCOLE_Ä.md`.
    //
    // The fold is `to_ascii_lowercase`, *not* `to_lowercase`, and that
    // is the one place this diverges from `entity search`. There Python
    // itself calls `.lower()`, so the port reproduces full Unicode
    // folding on the pattern against an ASCII-only `LOWER()` on the
    // column — a half-working arrangement the README records rather
    // than fixes. Here Python folds nothing, and SQLite's `LIKE` does
    // not fold non-ASCII either (`'ÉCOLE' LIKE '%école%'` is false), so
    // folding the pattern beyond ASCII would make this port match where
    // Python does not.
    let params = vec![
        Value::from(project),
        Value::from(format!("%{}%", escape_like(&pattern.to_ascii_lowercase()))),
    ];
    let rows = store
        .query(
            &format!(
                "SELECT id, project_slug, file_path, type_name, lines_of_code
                   FROM files_with_types_view
                  WHERE LOWER(file_path) LIKE ?2 ESCAPE '\\'
                    AND (CAST(?1 AS TEXT) IS NULL OR project_slug = ?1)
                  ORDER BY id
                  LIMIT {}",
                FILE_NAME_LIMIT + 1
            ),
            &params,
        )
        .context("searching file names")?;

    let truncated = rows.len() > FILE_NAME_LIMIT;
    let hits = rows
        .iter()
        .take(FILE_NAME_LIMIT)
        .map(|row| {
            Ok(FileNameHit {
                project: row.get_string(1)?,
                path: row.get_string(2)?,
                type_name: row.get_string(3)?,
                lines_of_code: row.get_opt_i64(4)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((hits, truncated))
}

/// Document count and total length, in UTF-8 bytes, over every file the
/// search can see.
///
/// Corpus-wide rather than over the candidates, because `idf` computed
/// against the candidate set is zero whenever every candidate contains
/// every term — which is every single-term query.
///
/// The sum is `CAST` to `BIGINT` so neither `AVG`'s return type nor its
/// rounding enters into it: SQLite's `AVG` is a float that `CAST`
/// truncates, Postgres's is a `numeric` that `CAST` rounds, and dividing
/// in Rust avoids having to care.
///
/// # The unit is bytes because characters are not available on one arm
///
/// This function measured **characters** until 2026-12-19 and the two
/// backends disagreed about how many there were. The disagreement was a
/// defect rather than a decision — the one this port knew about in a
/// shipped command — and closing it is what moved the unit. Both halves
/// of the old wrongness are worth keeping, because they are what rules
/// the obvious repair out:
///
/// * **The escape expands.** The Postgres copy stores U+0000 and U+0001
///   as two characters each ([`crate::pgtext`]), so `length()` there was
///   `true_chars + introducers`.
/// * **SQLite's `LENGTH` stops at the first NUL**, which is documented
///   behaviour, so its answer was the characters *before* that NUL.
///
/// Measured per blob, the same `hash_sha256` read on both engines so the
/// mirror's staleness is not in the figures. Every column is unchanged
/// across 2026-12-18, 2026-12-19 (read twice) and 2026-12-20, because
/// they are properties of three blobs rather than of a corpus that grows:
///
/// ```text
/// blob       sqlite LENGTH   pg length   true chars   BOTH ARMS NOW
/// 0b1f2a71       4,973,687   4,973,689    4,973,687       4,973,787
/// 51a2fd1e       1,244,051   1,244,070    1,244,051       1,244,253
/// ff4938cc          10,332      13,354       13,353          13,410
/// ```
///
/// Over the searchable corpus the old disagreement was
/// `19 x 3 + 3,022 x 1 = 3,079` characters. **Characters cannot be
/// repaired in place.** The Postgres half can:
/// `length(replace(content_text, chr(1), ''))` returns the `true chars`
/// column exactly, verified against all three blobs. The SQLite half
/// cannot, and that was measured rather than assumed — on SQLite 3.53.3,
/// against a six-byte, five-character value whose second byte is NUL:
///
/// ```text
/// expression                                    returns   wanted 5
/// LENGTH(x)                                           1   stops at NUL
/// substr(x, 2)                                       ''   stops at NUL
/// replace(x, char(0), ' ')         x, byte-identical     needle is empty
/// replace(x, CAST(x'00' AS TEXT), ' ')  x, byte-identical    likewise
/// replace(CAST(x AS BLOB), x'00', x'20')  x, byte-identical  casts to text
/// LENGTH(CAST(x AS BLOB))                             6   exact, in BYTES
/// ```
///
/// `char(0)` and `CAST(x'00' AS TEXT)` both have `length()` 0 and
/// `octet_length()` 1, so `replace` is handed a zero-length needle and
/// returns its input unchanged — confirmed by `hex()` on the result, not
/// by the length alone. There is no built-in that counts characters past
/// a NUL, so a character count is available on one of this port's two
/// backends and not the other.
///
/// Bytes are exact on both, which is the last line of that table and
/// `octet_length(replace(content_text, chr(1), ''))` on Postgres —
/// removing one introducer per escape sequence returns each escaped
/// character to the single byte it was. **Measured over every blob the
/// two copies share: 0 `(hash, bytes)` pairs disagree, against 3 for
/// the two old expressions — the three blobs above and nothing else.**
///
/// The two numerators are the durable half and the denominator is not,
/// so the denominator is deliberately not in that sentence. It is the
/// count of text blobs the two copies have in common, which is bounded
/// by whatever the last `just mirror-refresh` copied: 8,096 on
/// 2026-12-19, and on 2026-12-20 **8,096 before a refresh and 8,175
/// after it** — the live file had moved +79 and the stale mirror was
/// the limiting side. Recount it rather than quoting one, with
/// `SELECT count(*) FROM content_blobs WHERE content_text IS NOT NULL`
/// on either copy. 0 and 3 were read on all three.
///
/// And the same four expressions run as *this whole query*, over the
/// live corpus with the mirror freshly refreshed, which is what makes
/// the per-blob result a statement about `corpus_stats` and not only
/// about `content_blobs`. 2026-12-20, 2,591 documents on both arms:
///
/// ```text
///                 SQLite        Postgres      difference
/// new (bytes) 59,865,802      59,865,802               0
/// old         59,477,320      59,480,399           3,079
/// ```
///
/// 3,079 is the figure step 78 predicted from the three blobs and their
/// multiplicities, `19 x 3 + 3,022 x 1`. **This is the first time the
/// two arms have been measured against each other over the live corpus
/// with both copies current** — step 78's pair was read off a mirror
/// that had drifted, which is why its two totals also disagreed about
/// how many documents there were.
///
/// # What this changes, and it is not only the three blobs
///
/// Bytes are not characters for any file with a multi-byte character in
/// it, so `avg_len` moves corpus-wide and not just on the three. On the
/// numbers above, the SQLite arm's `avg_len` goes from 22,955.35 to
/// 23,105.29 — **+388,482 over the corpus, against the 3,079 the defect
/// itself was worth, so the unit change is 126 times the size of the
/// bug it closes**.
///
/// That ratio is two numerators over one denominator on purpose. Written
/// as percentages it is 0.65% against 0.0052%, whose quotient is 125 and
/// not 126: both percentages round before dividing, and the corpus they
/// round over grows daily. The two counts do not.
///
/// *And "characters" throughout names what the old code reported rather
/// than the truth: the old SQLite total is short of the real character
/// count by the 3,021 characters past `ff4938cc`'s NUL.*
///
/// What it buys is that the two backends now compute **identical** BM25
/// scores rather than close ones. `docs`, this sum, `tf`, `df` and the
/// per-document length are then all equal across the arms — the last
/// three because they are computed in Rust over text
/// [`crate::pgtext::unescape`]d on the way out of Postgres.
///
/// That last point is also why agreeing on the *escaped* length — the
/// cheaper repair, and the one this port's own README nominated as the
/// design question — is wrong. The per-document length is measured in
/// Rust on unescaped text; an escaped corpus total would make `avg_len`
/// and the `|D|` it normalises two different units on **both** arms, to
/// fix a disagreement between them.
///
/// # The one way this can still be wrong
///
/// `replace(content_text, chr(1), '')` assumes every U+0001 in the
/// mirror is an escape introducer, which holds for anything
/// [`crate::pgtext::escape`] wrote and not for a foreign write. That is
/// the same fault domain [`crate::pgtext::unescape`] already documents
/// and accepts, and a foreign writer would corrupt the text itself long
/// before it mattered to a length.
pub fn corpus_stats(store: &dyn Store) -> Result<CorpusStats> {
    // The dialect split `summary.rs` uses for `instr`/`strpos`, and for
    // a sharper reason: these two expressions are not spellings of one
    // thing, they are two routes to the original file's byte count from
    // two different stored forms. SQLite holds the bytes and cannot
    // count their characters; Postgres holds an escaped copy and can
    // count either, once the introducers are gone.
    //
    // The contrast that sentence draws is **weaker than it was written
    // to be**, and step 81 is why. `instr`/`strpos` really are one
    // spelling — same argument order, same 1-based result, same 0 for
    // absent, measured — but the *expressions* built on them are not:
    // `substr(x, 1, pos - 1)` takes a negative length when the
    // separator is absent, which SQLite returns `''` for and Postgres
    // refuses outright, and SQLite's `substr` additionally truncates at
    // an embedded NUL where its own `instr` does not. So that split is
    // two routes to one answer in the same sense this one is. See
    // `summary.rs`'s `hygiene`.
    let len_expr = match store.dialect() {
        // `LENGTH` of a BLOB is bytes and is not NUL-terminated. The
        // cast is what makes it a blob; without it this is the character
        // count that stops at the first NUL.
        Dialect::Sqlite => "LENGTH(CAST(cb.content_text AS BLOB))",
        // One introducer per escaped character, each one byte, so
        // removing them turns the stored octet count back into the
        // original's. `OCTET_LENGTH` and not `LENGTH`: after the
        // `replace` the two still differ by every multi-byte character
        // in the file.
        Dialect::Postgres => "OCTET_LENGTH(REPLACE(cb.content_text, CHR(1), ''))",
    };
    let row = store
        .query_opt(
            &format!(
                "SELECT COUNT(*),
                        CAST(COALESCE(SUM({len_expr}), 0) AS BIGINT)
                   FROM file_contents fc
                   JOIN project_files pf ON pf.id = fc.file_id
                   JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
                  WHERE fc.is_current = 1
                    AND pf.status = 'active'
                    AND cb.content_text IS NOT NULL"
            ),
            &[],
        )
        .context("measuring the corpus")?;
    let Some(row) = row else {
        return Ok(CorpusStats {
            docs: 0,
            total_bytes: 0,
        });
    };
    Ok(CorpusStats {
        docs: row.get_i64(0)?,
        total_bytes: row.get_i64(1)?,
    })
}

#[cfg(test)]
mod tests {
    use crate::testdb;

    fn hits(
        c: &crate::SqliteStore,
        pattern: &str,
        project: Option<&str>,
        limit: i64,
    ) -> Vec<(String, String)> {
        super::search_content(c, pattern, project, limit)
            .unwrap()
            .0
            .into_iter()
            .map(|h| (h.project, h.path))
            .collect()
    }

    /// The regression this port was built around: two projects own a
    /// `README.md`, only one contains the term. The original bug joined
    /// the FTS table on `file_path`, which is not unique across
    /// projects; this implementation never touches the FTS table at
    /// all, but the property still has to hold.
    #[test]
    fn hits_are_attributed_to_the_owning_project_only() {
        let c = testdb::fixture();
        assert_eq!(
            hits(&c, "distinctiveword", None, 100),
            [("alpha".to_string(), "README.md".to_string())]
        );
        // And the project filter must not pass for the project whose
        // README never contained the term.
        assert!(hits(&c, "distinctiveword", Some("beta"), 100).is_empty());
    }

    #[test]
    fn limit_is_applied() {
        let c = testdb::fixture();
        assert_eq!(hits(&c, "shared", None, 1).len(), 1);
        assert_eq!(hits(&c, "shared", None, 10).len(), 2);
    }

    /// Several terms are ANDed: a file must contain all of them.
    #[test]
    fn multiple_terms_all_have_to_match() {
        let c = testdb::fixture();
        // alpha's README has both words, beta's has only `shared`.
        assert_eq!(
            hits(&c, "distinctiveword shared", None, 10),
            [("alpha".to_string(), "README.md".to_string())]
        );
        assert!(hits(&c, "distinctiveword nosuchword", None, 10).is_empty());
    }

    /// Matching is substring, which is the deliberate break from FTS5.
    /// `distinctivewor` is a prefix of a word in the corpus and no
    /// token at all.
    #[test]
    fn matching_is_substring_not_tokenised() {
        let c = testdb::fixture();
        assert_eq!(hits(&c, "istinctivewor", None, 10).len(), 1);
    }

    /// Case-insensitive on both the query and the content.
    #[test]
    fn matching_folds_case() {
        let c = testdb::fixture();
        assert_eq!(hits(&c, "DISTINCTIVEWORD", None, 10).len(), 1);
    }

    /// A literal `_` must not act as a LIKE wildcard in the prefilter.
    /// The fixture has `fn main() {}` — `fn_main` would match it if the
    /// underscore were a wildcard.
    #[test]
    fn query_underscores_are_literal() {
        let c = testdb::fixture();
        assert!(hits(&c, "fn_main", None, 10).is_empty());
        assert_eq!(hits(&c, "fn main", None, 10).len(), 1);
    }

    /// Binary blobs have NULL `content_text` and must not be searched
    /// or crash the scan.
    #[test]
    fn binary_blobs_are_skipped() {
        let c = testdb::fixture();
        assert!(hits(&c, "PNG", None, 10).is_empty());
    }

    /// Deleted files are not searchable even though their content row
    /// is still current.
    #[test]
    fn deleted_files_are_not_searched() {
        let c = testdb::fixture();
        // `gone.txt` is status 'deleted' and shares alpha's main.rs
        // blob, so a hit on `second` must name only the active file.
        let found = hits(&c, "second", None, 10);
        assert_eq!(found, [("alpha".to_string(), "src/main.rs".to_string())]);
    }

    #[test]
    fn an_empty_query_is_an_error() {
        let c = testdb::fixture();
        assert!(super::search_content(&c, "   ", None, 10).is_err());
    }

    #[test]
    fn no_match_is_an_empty_list_not_an_error() {
        let c = testdb::fixture();
        assert!(hits(&c, "nothinghereatall", None, 10).is_empty());
    }

    /// Ranking has to put the file that mentions the term more first,
    /// and the snippet has to bracket it.
    #[test]
    fn results_are_ranked_and_bracketed() {
        let c = testdb::fixture();
        let out = super::search_content(&c, "shared", None, 10).unwrap().0;
        assert_eq!(out.len(), 2);
        // beta's README is `shared\n` (7 chars); alpha's is
        // `distinctiveword shared\n` (23). Same single mention, so the
        // shorter file scores higher under BM25's length normalisation.
        assert_eq!(out[0].project, "beta");
        for h in &out {
            assert!(h.snippet.contains("[shared]"), "{:?}", h.snippet);
        }
    }

    /// Nothing is dropped on a corpus this size, and the count is
    /// reported rather than inferred.
    #[test]
    fn nothing_is_silently_truncated() {
        let c = testdb::fixture();
        let (_, dropped) = super::search_content(&c, "shared", None, 10).unwrap();
        assert_eq!(dropped, 0);
    }

    mod files {
        use crate::testdb;

        fn paths(
            c: &crate::SqliteStore,
            pattern: &str,
            project: Option<&str>,
        ) -> Vec<(String, String)> {
            super::super::search_files(c, pattern, project)
                .unwrap()
                .0
                .into_iter()
                .map(|h| (h.project, h.path))
                .collect()
        }

        /// The order is `project_files.id`, which the fixture makes
        /// distinguishable from alphabetical on purpose: alpha's `.rs`
        /// files are ids 1, 13, 14, 15 for `src/main.rs`, `src/hot.rs`,
        /// `src/live.rs`, `src/pin.rs`, so id order and path order
        /// differ in the first element.
        #[test]
        fn results_are_ordered_by_id_not_by_path() {
            let c = testdb::fixture();
            let got: Vec<String> = paths(&c, ".rs", Some("alpha"))
                .into_iter()
                .map(|(_, p)| p)
                .collect();
            assert_eq!(
                got,
                ["src/main.rs", "src/hot.rs", "src/live.rs", "src/pin.rs"]
            );
        }

        /// The INNER JOIN on `file_types` is the live view's, and it
        /// means a file with no resolved type is not findable. beta's
        /// `README.md` has a NULL `file_type_id`; alpha's does not. No
        /// live row can show this — all 2,780 resolve a type.
        #[test]
        fn a_file_with_no_resolved_type_is_invisible() {
            let c = testdb::fixture();
            assert_eq!(
                paths(&c, "README", None),
                [("alpha".to_string(), "README.md".to_string())]
            );
            assert!(paths(&c, "README", Some("beta")).is_empty());
        }

        /// There is no `status` filter in the view, so a deleted file is
        /// listed. `file ls` excludes `gone.txt` and this does not — an
        /// upstream behaviour reproduced for parity, not endorsed.
        #[test]
        fn deleted_files_are_listed() {
            let c = testdb::fixture();
            assert_eq!(
                paths(&c, "gone", None),
                [("alpha".to_string(), "gone.txt".to_string())]
            );
        }

        /// `_` and `%` are literals here and wildcards in Python.
        /// `s_c` would match `src/` if the underscore were a wildcard,
        /// and `R%E` would match `README.md`.
        #[test]
        fn pattern_metacharacters_are_literal() {
            let c = testdb::fixture();
            assert!(paths(&c, "s_c", None).is_empty());
            assert!(paths(&c, "R%E", None).is_empty());
            // The same queries without the metacharacter do match, so
            // the empties above are the escaping and not a typo.
            assert_eq!(paths(&c, "src", Some("alpha")).len(), 4);
            assert_eq!(paths(&c, "RE", Some("alpha")).len(), 1);
        }

        /// The project filter is an exact slug: Python's `search`
        /// module never resolves one, so an unmatched name selects
        /// nothing rather than erroring.
        #[test]
        fn an_unmatched_project_selects_nothing_and_is_not_an_error() {
            let c = testdb::fixture();
            assert!(paths(&c, "README", Some("alph")).is_empty());
            assert!(paths(&c, "README", Some("no-such-project")).is_empty());
        }

        /// The unreferenced `file_types` row must not widen anything —
        /// the join is driven from `project_files`.
        #[test]
        fn an_unreferenced_file_type_adds_no_rows() {
            let c = testdb::fixture();
            // alpha's seven files all resolve a type; beta's and
            // empty's resolve none. So the whole view is seven rows and
            // `''` matches every one of them.
            assert_eq!(paths(&c, "", None).len(), 7);
        }

        /// `lines_of_code` survives as NULL rather than being
        /// coalesced, because Python prints the word `None`.
        #[test]
        fn a_missing_line_count_stays_null() {
            let c = testdb::fixture();
            let hits = super::super::search_files(&c, "README.md", Some("alpha"))
                .unwrap()
                .0;
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].lines_of_code, None);
            assert_eq!(hits[0].type_name, "markdown");
        }

        #[test]
        fn no_match_is_an_empty_list_not_an_error() {
            let c = testdb::fixture();
            assert!(paths(&c, "nothinghereatall", None).is_empty());
        }

        /// ASCII case is folded, which is what SQLite's bare `LIKE`
        /// gives Python and what `LOWER()` has to give Postgres. Both
        /// directions are here because the fixture has both cases:
        /// `src/main.rs` is lower and `README.md` is upper, so one
        /// query folds down to the column and the other folds the
        /// column down to it.
        #[test]
        fn ascii_case_is_folded_in_both_directions() {
            let c = testdb::fixture();
            assert_eq!(paths(&c, "MAIN.RS", Some("alpha")).len(), 1);
            assert_eq!(paths(&c, "readme.md", Some("alpha")).len(), 1);
            assert_eq!(paths(&c, "ReAdMe", Some("alpha")).len(), 1);
        }

        /// The cap is not reached on a seven-row fixture, and the flag
        /// says so rather than being left to be inferred.
        #[test]
        fn the_cap_is_reported_and_is_not_reached_here() {
            let c = testdb::fixture();
            let (hits, truncated) = super::super::search_files(&c, "", None).unwrap();
            assert_eq!(hits.len(), 7);
            assert!(!truncated);
        }
    }
}
