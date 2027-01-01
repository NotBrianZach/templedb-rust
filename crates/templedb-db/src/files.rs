//! `templedb file ...` reads.

use crate::store::Store;
use crate::value::Value;
use anyhow::{Context, Result};

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: String,
    pub lines: i64,
    /// `project_files.edit_mode` (migration 106), raw.
    ///
    /// NULL *is* the default and means `immutable`, but the NULL is kept
    /// rather than coalesced here because the two readers need different
    /// things from it: `-l` renders NULL as the word `immutable`, and
    /// `--edit-mode non-immutable` has to exclude both NULL and the
    /// literal `'immutable'`, which it cannot do once they are the same
    /// value. All 2,491 live rows are NULL today, so coalescing in SQL
    /// would have looked correct indefinitely.
    pub edit_mode: Option<String>,
}

/// Active files whose path starts with `prefix`, with line counts.
///
/// The count recorded at import stands in where the current content has
/// none, as in Python.
pub fn list_files(store: &dyn Store, slug: &str, prefix: &str) -> Result<Vec<FileEntry>> {
    let rows = store
        .query(
            "SELECT pf.file_path, COALESCE(fc.line_count, pf.lines_of_code, 0), pf.edit_mode
               FROM project_files pf
               JOIN projects p ON p.id = pf.project_id
          LEFT JOIN file_contents fc
                 ON fc.file_id = pf.id AND fc.is_current = 1
              WHERE p.slug = ?1
                AND pf.status = 'active'
              ORDER BY pf.file_path",
            &[Value::from(slug)],
        )
        .context("listing files")?;

    // The prefix is compared here and not with LIKE, which on SQLite
    // ignores the case of ASCII letters.
    let entries: Vec<FileEntry> = rows
        .iter()
        .map(|r| {
            Ok(FileEntry {
                path: r.get_string(0)?,
                lines: r.get_i64(1)?,
                edit_mode: r.get_opt_string(2)?,
            })
        })
        .collect::<Result<_>>()?;
    Ok(entries
        .into_iter()
        .filter(|f| f.path.starts_with(prefix))
        .collect())
}

/// Which files `file ls --edit-mode` keeps.
///
/// Python filters this in Python rather than in SQL, and so does this —
/// not for symmetry but because `non-immutable` is "not NULL and not
/// `'immutable'`", which is two conditions on a column whose NULL is
/// meaningful, and expressing it in SQL would need an `IS NOT NULL` that
/// is easy to drop. The set is already in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditModeFilter {
    /// An exact `edit_mode` value. `immutable` matches only the literal
    /// string, *not* the NULL that means the same thing — which is
    /// Python's behaviour (`em != edit_mode_filter` with `em` as the raw
    /// column) and matches nothing at all on current data, where every
    /// row is NULL.
    Exactly(&'static str),
    /// Anything that opted out of the default: not NULL, not
    /// `'immutable'`.
    NonImmutable,
}

impl EditModeFilter {
    pub fn keeps(self, edit_mode: Option<&str>) -> bool {
        match self {
            EditModeFilter::NonImmutable => !matches!(edit_mode, None | Some("immutable")),
            EditModeFilter::Exactly(want) => edit_mode == Some(want),
        }
    }
}

/// What `file cat` prints for a file [`crate::match_file`] resolved.
///
/// Whatever its status, because Python prints a deleted file's last
/// content. A blob held as bytes is text if it decodes as UTF-8. One
/// with neither text nor bytes is refused: that is a file kept outside
/// the database, which this does not read.
pub fn current_text(store: &dyn Store, file_id: i64) -> Result<String> {
    let row = store
        .query_opt(
            "SELECT cb.content_text, cb.content_blob
               FROM file_contents fc
               JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
              WHERE fc.file_id = ?1 AND fc.is_current = 1",
            &[Value::from(file_id)],
        )
        .context("reading file")?
        .context("the database holds no current content for this file")?;
    if let Some(text) = row.get_opt_string(0)? {
        return Ok(text);
    }
    match row.get_opt_blob(1)? {
        Some(bytes) => String::from_utf8(bytes)
            .ok()
            .context("the file is binary and cannot be shown as text"),
        None => anyhow::bail!(
            "the content is not stored in the database, and reading it from \
             external storage is not supported"
        ),
    }
}

/// Current contents of one active file, by its exact path.
///
/// The join through `content_blobs` is the part worth getting right:
/// `file_contents` holds the hash, not the bytes, and the same query
/// shape is what `reports.py` uses. `content_text` is NULL for binary
/// blobs, which is reported as an error rather than an empty file —
/// silently printing nothing for a PNG is how you lose an afternoon.
pub fn read_file(store: &dyn Store, slug: &str, path: &str) -> Result<String> {
    let row = store
        .query_opt(
            "SELECT cb.content_text
               FROM project_files pf
               JOIN projects p ON p.id = pf.project_id
               JOIN file_contents fc
                 ON fc.file_id = pf.id AND fc.is_current = 1
               JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash
              WHERE p.slug = ?1 AND pf.file_path = ?2 AND pf.status = 'active'",
            &[Value::from(slug), Value::from(path)],
        )
        .context("reading file")?;

    match row {
        None => anyhow::bail!("{slug}: no active file at {path}"),
        Some(r) => match r.get_opt_string(0)? {
            None => anyhow::bail!("{slug}: {path} has no text content (binary blob?)"),
            Some(s) => Ok(s),
        },
    }
}

/// The current `content_hash` for a project's path, or `None`.
///
/// `file where`'s one database read, and the whole of its left column.
/// Python's `_get_current_hash` carries a `LIMIT 1` that cannot select
/// anything: `(project_id, file_path)` is unique among active rows and
/// `is_current = 1` is unique per file, so the join yields at most one
/// row. It is reproduced as `query_opt`, which is the same contract
/// without pretending there is a choice being made.
///
/// `None` is both "no such file" and "the file is deleted", because
/// `status = 'active'` is inside the predicate rather than beside it.
/// The caller needs that collapse — Python prints one message for both
/// and exits 2 — so it is not disentangled here.
pub fn current_hash(store: &dyn Store, slug: &str, path: &str) -> Result<Option<String>> {
    let row = store
        .query_opt(
            "SELECT fc.content_hash
               FROM file_contents fc
               JOIN project_files pf ON pf.id = fc.file_id
               JOIN projects p ON p.id = pf.project_id
              WHERE p.slug = ?1 AND pf.file_path = ?2
                AND pf.status = 'active' AND fc.is_current = 1",
            &[Value::from(slug), Value::from(path)],
        )
        .context("reading the current content hash")?;

    // `content_hash` is declared NOT NULL, so a row without one is a
    // schema violation rather than a deleted file -- `get_string`
    // refusing NULL is the right answer and is why this is not
    // `get_opt_string`, which would silently report the file as absent.
    row.map(|r| r.get_string(0)).transpose()
}

/// One row of `get_files_for_project(include_content=False)`.
///
/// Python's projection is seven columns and `_scan_changes` reads three
/// of them. Six are here, which is a deliberate middle: this is
/// `FileRepository`'s shared read rather than `_scan_changes`'s private
/// query, so trimming it to the three that one caller uses would make
/// the next caller re-widen it — and the three it does use are then
/// visible as a choice instead of as the query's whole content.
///
/// **`file_name` is the seventh and is not here**, because
/// `project_files.file_name` is not in the mirrored subset and nothing
/// in this port reads it. Carrying a column so that a projection could
/// be complete is the one move the subset's own rule forbids: the
/// boundary follows the readers. Noted rather than silently dropped,
/// because "six of seven" is the kind of count this README has watched
/// decay — and here the missing one is named in the type's own doc
/// instead of in a paragraph somewhere else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedFile {
    /// `pf.id`, aliased `file_id` by the query.
    pub file_id: i64,
    pub file_path: String,
    /// `COALESCE(fc.line_count, pf.lines_of_code)`.
    ///
    /// The two are **different measurements of the same bytes** and the
    /// alias hides it: `fc.line_count` is `file set`'s
    /// `count('\n') + 1` and `pf.lines_of_code` is the importer's
    /// `len(splitlines())`, which differ by one for any content ending
    /// in a newline — 2,223 of 2,351 current text blobs. Upstream's
    /// docstring explains at length that the fallback column is *stale*
    /// and does not say that it is also a different question. See
    /// `tree::count_lines`.
    pub lines_of_code: Option<i64>,
    pub edit_mode: Option<String>,
    /// `fc.content_hash`, or `None` for a **path-only** row.
    ///
    /// The `LEFT JOIN` is the whole reason `_scan_changes` is careful:
    /// `include_content=True` INNER joins, so a tracked row with no
    /// current content is invisible to the materializer and visible
    /// here. A file that was never written to a workspace cannot have
    /// been deleted from it, and recording the absence as a deletion is
    /// how `woofs_projects` lost 8 files on 2026-10-07.
    pub content_hash: Option<String>,
    pub version: Option<i64>,
}

/// `FileRepository.get_files_for_project(project_id, include_content=False)`.
///
/// Every active file of one project, ordered by `file_path`. The
/// ordering is Python's and is load-bearing twice over: it decides the
/// order of `scan_changes`'s `deleted` list, and it is a sort on text,
/// so it is byte order under SQLite's BINARY collation and under the
/// subset's `COLLATE "C"` — the two backends agree by the schema
/// convention rather than by luck.
///
/// Keyed on `project_id` rather than on a slug, unlike every other read
/// in this module. That is Python's signature and it is not cosmetic:
/// the one caller is a *commit*, which has already resolved its project
/// and must not resolve it a second time against a possibly fuzzy name.
pub fn tracked_files(store: &dyn Store, project_id: i64) -> Result<Vec<TrackedFile>> {
    let rows = store
        .query(
            "SELECT pf.id,
                    pf.file_path,
                    COALESCE(fc.line_count, pf.lines_of_code),
                    pf.edit_mode,
                    fc.content_hash,
                    fc.version
               FROM project_files pf
          LEFT JOIN file_contents fc
                 ON fc.file_id = pf.id AND fc.is_current = 1
              WHERE pf.project_id = ?1
                AND pf.status = 'active'
              ORDER BY pf.file_path",
            &[Value::from(project_id)],
        )
        .context("listing a project's tracked files")?;

    rows.iter()
        .map(|r| {
            Ok(TrackedFile {
                file_id: r.get_i64(0)?,
                file_path: r.get_string(1)?,
                lines_of_code: r.get_opt_i64(2)?,
                edit_mode: r.get_opt_string(3)?,
                content_hash: r.get_opt_string(4)?,
                version: r.get_opt_i64(5)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::testdb;

    /// The three answers `file where`'s left column can have, on the
    /// fixture rows built for exactly this: an active file with a
    /// current hash, an active file with no content row, and a row
    /// whose status is `deleted`.
    #[test]
    fn current_hash_distinguishes_present_absent_and_deleted() {
        let c = testdb::fixture();
        assert!(super::current_hash(&c, "alpha", "src/main.rs")
            .unwrap()
            .is_some());
        // Active, but no `file_contents` row is current -- the join
        // drops it, so there is no hash to report.
        assert_eq!(super::current_hash(&c, "alpha", "notes.md").unwrap(), None);
        // status = 'deleted': Python prints "(no current row -- file is
        // deleted or never existed)" and exits 2 for this and for a
        // path that was never there, so both collapse to None here.
        assert_eq!(super::current_hash(&c, "alpha", "gone.txt").unwrap(), None);
        assert_eq!(
            super::current_hash(&c, "alpha", "no/such/file").unwrap(),
            None
        );
        assert_eq!(
            super::current_hash(&c, "no-such-project", "README.md").unwrap(),
            None
        );
    }

    #[test]
    fn lists_active_files_under_prefix() {
        let c = testdb::fixture();
        let all = super::list_files(&c, "alpha", "").unwrap();
        let paths: Vec<_> = all.iter().map(|f| f.path.as_str()).collect();
        // gone.txt is status 'deleted'; notes.md is active but has no
        // current content row, so it lists with the count its import
        // recorded.
        assert_eq!(
            paths,
            vec![
                "README.md",
                "notes.md",
                "src/hot.rs",
                "src/live.rs",
                "src/main.rs",
                "src/pin.rs",
            ]
        );
        assert_eq!(all[1].lines, 12);
        assert_eq!(all[4].lines, 3);

        let under = super::list_files(&c, "alpha", "src/").unwrap();
        assert_eq!(under.len(), 4);
    }

    /// `edit_mode` comes back raw, NULL included, because `-l` and
    /// `--edit-mode non-immutable` need to tell NULL from the literal
    /// `'immutable'` and cannot once it is coalesced. Every row in the
    /// live database is NULL, so the fixture is the only place this is
    /// observable.
    #[test]
    fn edit_mode_is_returned_raw_including_its_null() {
        use super::EditModeFilter as F;
        let c = testdb::fixture();
        let all = super::list_files(&c, "alpha", "").unwrap();
        let mode = |p: &str| all.iter().find(|f| f.path == p).unwrap().edit_mode.clone();
        assert_eq!(mode("src/main.rs"), None);
        assert_eq!(mode("src/hot.rs").as_deref(), Some("hot-reload"));
        assert_eq!(mode("src/pin.rs").as_deref(), Some("immutable"));

        // `non-immutable` excludes both NULL and the literal.
        let kept: Vec<&str> = all
            .iter()
            .filter(|f| F::NonImmutable.keeps(f.edit_mode.as_deref()))
            .map(|f| f.path.as_str())
            .collect();
        assert_eq!(kept, vec!["src/hot.rs", "src/live.rs"]);

        // And `--edit-mode immutable` matches the literal only, not the
        // NULL that means the same thing — Python compares the raw
        // column, so on live data this selects nothing at all.
        let pinned: Vec<&str> = all
            .iter()
            .filter(|f| F::Exactly("immutable").keeps(f.edit_mode.as_deref()))
            .map(|f| f.path.as_str())
            .collect();
        assert_eq!(pinned, vec!["src/pin.rs"]);
    }

    #[test]
    fn a_prefix_is_case_sensitive() {
        let c = testdb::fixture();
        assert!(super::list_files(&c, "alpha", "SRC/").unwrap().is_empty());
        assert_eq!(super::list_files(&c, "alpha", "src/").unwrap().len(), 4);
    }

    /// `_` must not act as a LIKE wildcard. `beta` has `a_b.txt` and
    /// `axb.txt`; an unescaped prefix of `a_b` matches both.
    #[test]
    fn prefix_underscore_is_literal() {
        let c = testdb::fixture();
        let hits = super::list_files(&c, "beta", "a_b").unwrap();
        let paths: Vec<_> = hits.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["a_b.txt"]);
    }

    #[test]
    fn reads_current_text_content() {
        let c = testdb::fixture();
        assert_eq!(
            super::read_file(&c, "alpha", "src/main.rs").unwrap(),
            "fn main() {}\nsecond\nthird\n"
        );
    }

    /// A binary blob has NULL `content_text`. Printing nothing and
    /// exiting 0 would be indistinguishable from an empty file.
    #[test]
    fn binary_blob_is_an_error_not_an_empty_file() {
        let c = testdb::fixture();
        let err = super::read_file(&c, "beta", "logo.png")
            .unwrap_err()
            .to_string();
        assert!(err.contains("no text content"), "{err}");
    }

    #[test]
    fn missing_file_is_an_error() {
        let c = testdb::fixture();
        assert!(super::read_file(&c, "alpha", "nope.txt").is_err());
        // Deleted rows are not readable either.
        assert!(super::read_file(&c, "alpha", "gone.txt").is_err());
    }
}
