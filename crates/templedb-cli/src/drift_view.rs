//! `templedb-rs drift` — which way does this tree and the database
//! disagree?
//!
//! # The gap this closes, and the three things that could already tell
//!
//! *A finished step can exist only in an edit workspace, and nothing in
//! this repository can tell* has been under **Known gaps** since
//! 2026-11-29. No rate is stated here, and the first draft of this
//! comment stated one — "an instance on most days since" — which the
//! README entry for this same step explicitly declines to claim, for
//! the reason that register is prose per occurrence and a frequency
//! read off it would be chosen rather than counted. The register names
//! four dates, every one of them between 2026-11-29 and 2026-12-02.
//! Its closing paragraph names the shape of the answer: "a check whose
//! subject is the *pair* — is every DB-tracked file in this tree
//! identical to the database's copy, and if not, which way does the
//! drift point. That is a plausible `just` recipe and is not written."
//!
//! The recipe was not written. The *check* was, in step 43, and it is
//! `templedb_db::classify_edit_tree` — the same question, the same two
//! sides, and a three-way verdict whose middle value is the direction.
//! It has been pinned against CPython over every registered tree since
//! that same step — `tree_parity.rs`'s
//! `the_prune_verdict_matches_cpythons_on_every_registered_tree`, which
//! re-runs on every gate pass. So
//! the register's sentence is wrong in a way worth recording rather
//! than quietly fixing, and this module is the correction: **the
//! engine existed and the caller could not reach the trees the
//! register is about.**
//!
//! Three things in the system could have answered, and each declines
//! for a different reason:
//!
//! | what | why it does not answer |
//! |---|---|
//! | `classify_edit_tree` | reachable from one command, `admin checkout-gc`, which asks `find_retired_edit_checkouts` for its rows — `kind = 'edit'` **and** the owning session ended. Every tree the register's instances are about had a live session or a re-stamped row, so the filter excludes exactly them. |
//! | `_warn_if_behind` | upstream's own direction warning, deliberately not ported — see `checkouts.rs`, which declines it because it "hashes up to 200 files to decide whether to print". It is also the WARNING the register calls misleading. |
//! | `workingstate::detect_changes` | ported as a plan in step 57 and has no command; `vcs status` is still open. |
//!
//! So the one thing this adds to the port is a **caller**: a project
//! and a directory, with no `kind` filter and no session predicate.
//! Every fact it prints comes from `classify_edit_tree` and is verified
//! there; nothing here reads a database or a disk.
//!
//! # The judgement this layer adds, and why it is not in the library
//!
//! `classify_edit_tree` splits differing files in two — `stale`, where
//! the tree's bytes hash to a blob the database stored *earlier* than
//! its current one, and `has_work`, which is everything else. Upstream
//! declines to subdivide the second, and its comment says why: "A blob
//! at least as new as the DB's current one is something stranger —
//! content stored but not current, i.e. a revert or a write that lost a
//! race — and guessing is not this function's job."
//!
//! That refusal is correct and it is also the whole question the
//! register asks, so this renderer makes the distinction upstream
//! declines to make, out of a field the ported fact already carries and
//! without guessing:
//!
//! ```text
//! keyword   list       tree_blob_created   means
//! behind    stale      Some, older         the database stored these bytes before its current ones
//! ahead     has_work   None                content_blobs has never held these bytes
//! unclear   has_work   Some, not older     stored, and not the older one -- upstream's "stranger"
//! ```
//!
//! `ahead` is the only one of the three that is a *claim* rather than a
//! comparison, and it is the strong one: a sha256 absent from
//! `content_blobs` is content no `file set`, no commit and no
//! materialise in the history of this database has carried. That is
//! exactly the evidence a finished-but-uncommitted step leaves, and it
//! is why the register's instances are findable at all.
//!
//! It lives here and not in `edittree.rs` for the reason the rest of
//! this port keeps rendering out of the library: `EditTreeReport`'s
//! lists are CPython's answer and must stay diffable against it, and a
//! split derived from them is this port's opinion. Opinions go where
//! the sweep can see them.
//!
//! # Why `points` is a list and not a precedence
//!
//! The summary line names every direction present, in a fixed order,
//! rather than picking a winner. A tree mid-step is routinely ahead on
//! the files the step edited and behind on files another session
//! committed meanwhile — which is the register's own step-55 instance,
//! and the shape a reader is most likely to misread. Collapsing it to
//! one word is how `vcs status` came to say "No changes" and a WARNING
//! pointing the other way in the same breath.
//!
//! # Why this exits 0 whatever it finds
//!
//! A verdict is not a failure here, and the reason is that `stale` is
//! the verdict upstream's callers are hoping for and the one a reader
//! standing in a workspace must not ignore. `admin checkout-gc`
//! retires a `stale` tree and `admin checkout-forget` deregisters one,
//! both because stale means the tree holds nothing the database has
//! not got, which is what makes the action safe. To somebody about to
//! edit that tree the same word means reconcile first — the opposite
//! instruction about the same fact. So there is no mapping from
//! verdict to "wrong" that serves both readings, and this command
//! reports while the caller decides.
//!
//! The second half of that argument is in this database. `_warn_if_behind`
//! fired on the resolution path of nearly every command and told
//! callers that were only reading that "committing from it may revert
//! them"; upstream's docstring records the consequence — "a warning
//! that fires on a current tree teaches the reader to discount it, and
//! it was duly discounted". A gate stage that is red for the whole
//! middle of every step is the same mistake with a build number on it.

use templedb_db::{EditTreeReport, TreeFileAge};

/// The width of the keyword column, which is `untracked` plus one.
const KEY: usize = 10;

/// The width of a `content_blobs.created_at`, `2026-12-24 06:21:12`.
const WHEN: usize = 19;

/// The three directions, in the order [`points`] names them.
///
/// Ordered because the summary line is output: a set would be free to
/// print `ahead and behind` on one tree and `behind and ahead` on the
/// next, and the two backends sort text differently enough that the
/// order would not even be stable per run.
const ORDER: [&str; 3] = ["behind", "ahead", "unclear"];

/// Which of [`ORDER`]'s three a `has_work` entry is.
///
/// `stale` never reaches here — it is `behind` by construction, which
/// is the comparison `classify_edit_tree` already made.
fn has_work_kind(f: &TreeFileAge) -> &'static str {
    match f.tree_blob_created {
        None => "ahead",
        Some(_) => "unclear",
    }
}

/// The directions present in this report, in [`ORDER`], joined.
///
/// `absent` counts as `behind` and `untracked` as `ahead`: a file the
/// database has and the tree does not is a file the tree has not caught
/// up to, and a member with no row at all is content nothing has
/// recorded. `deleted_debris` counts as neither — it is a tree member
/// a deletion already accounts for — and `nested_checkouts` is not this
/// tree's content at all.
pub fn points(r: &EditTreeReport) -> String {
    if r.error.is_some() {
        return "unknown".to_string();
    }
    let behind = !r.stale.is_empty() || !r.absent.is_empty();
    let ahead = !r.untracked.is_empty() || r.has_work.iter().any(|f| has_work_kind(f) == "ahead");
    let unclear = r.has_work.iter().any(|f| has_work_kind(f) == "unclear");
    let present: Vec<&str> = ORDER
        .iter()
        .copied()
        .zip([behind, ahead, unclear])
        .filter(|(_, p)| *p)
        .map(|(k, _)| k)
        .collect();
    match present.len() {
        0 => "in sync".to_string(),
        1 => present[0].to_string(),
        _ => {
            let last = present[present.len() - 1];
            format!("{} and {last}", present[..present.len() - 1].join(", "))
        }
    }
}

/// `2026-12-24 06:21:12`, or a parenthesised reason, left-padded to
/// [`WHEN`].
///
/// Two different absences and they are not the same fact, so they do
/// not print the same word. `(no blob)` is `content_blobs` holding no
/// row for the hash — the `ahead` evidence. `(none)` is a row whose
/// `created_at` is NULL or blank, which the subset permits and which
/// `classify_edit_tree` treats as missing rather than as a date; 0 of
/// the live blobs have one.
fn when(v: Option<&String>, absent: &str) -> String {
    match v {
        Some(s) if !s.is_empty() => format!("{s:<WHEN$}"),
        Some(_) => format!("{:<WHEN$}", "(none)"),
        None => format!("{absent:<WHEN$}"),
    }
}

/// One line per differing file: keyword, the two blob dates, the path.
fn file_line(key: &str, f: &TreeFileAge, absent: &str) -> String {
    format!(
        "{key:<KEY$} {} -> {} {}",
        when(f.tree_blob_created.as_ref(), absent),
        when(f.db_blob_created.as_ref(), "(no blob)"),
        f.file_path
    )
}

/// The whole report, one line per fact.
///
/// Fixed keyword column so `drift … | grep '^ahead'` is the question a
/// reader actually has, and a `counts` line last so a reader who wants
/// one number does not have to count lines. Every list arrives in
/// `classify_edit_tree`'s order and is not re-sorted here — three of
/// them are sorted there precisely because upstream's queries are not,
/// and `debris` is deliberately left in upstream's two-run order.
pub fn render(slug: &str, r: &EditTreeReport) -> Vec<String> {
    let mut out = Vec::new();
    out.push(format!("{:<KEY$} {}", "tree", r.checkout_path));
    out.push(format!("{:<KEY$} {slug}", "project"));
    out.push(format!("{:<KEY$} {}", "verdict", r.verdict.as_str()));
    out.push(format!("{:<KEY$} {}", "points", points(r)));
    if let Some(e) = &r.error {
        out.push(format!("{:<KEY$} {e}", "error"));
    }
    for f in &r.stale {
        // `stale`'s `tree_blob_created` is `Some` by construction --
        // the branch tested it -- so the absent word cannot print, and
        // naming it anyway is cheaper than an `unwrap` that documents
        // the same invariant less clearly.
        out.push(file_line("behind", f, "(no blob)"));
    }
    for f in &r.has_work {
        out.push(file_line(has_work_kind(f), f, "(no blob)"));
    }
    for p in &r.absent {
        out.push(format!("{:<KEY$} {p}", "absent"));
    }
    for p in &r.untracked {
        out.push(format!("{:<KEY$} {p}", "untracked"));
    }
    for p in &r.deleted_debris {
        out.push(format!("{:<KEY$} {p}", "debris"));
    }
    for p in &r.nested_checkouts {
        out.push(format!("{:<KEY$} {p}", "nested"));
    }
    let ahead = r
        .has_work
        .iter()
        .filter(|f| has_work_kind(f) == "ahead")
        .count();
    out.push(format!(
        "{:<KEY$} behind={} ahead={ahead} unclear={} absent={} untracked={} debris={} nested={}",
        "counts",
        r.stale.len(),
        r.has_work.len() - ahead,
        r.absent.len(),
        r.untracked.len(),
        r.deleted_debris.len(),
        r.nested_checkouts.len(),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::{points, render};
    use templedb_db::{EditTreeReport, TreeFileAge, TreeVerdict};

    fn empty() -> EditTreeReport {
        EditTreeReport {
            checkout_path: "/tmp/t".to_string(),
            stale: Vec::new(),
            has_work: Vec::new(),
            absent: Vec::new(),
            untracked: Vec::new(),
            deleted_debris: Vec::new(),
            nested_checkouts: Vec::new(),
            verdict: TreeVerdict::Clean,
            error: None,
        }
    }

    fn age(path: &str, tree: Option<&str>, db: Option<&str>) -> TreeFileAge {
        TreeFileAge {
            file_path: path.to_string(),
            tree_blob_created: tree.map(str::to_string),
            db_blob_created: db.map(str::to_string),
        }
    }

    /// The whole point: `has_work` with no blob row is `ahead` and
    /// `has_work` with one is `unclear`, and upstream folds both into
    /// one list.
    #[test]
    fn has_work_splits_on_whether_the_database_ever_held_the_bytes() {
        let mut r = empty();
        r.verdict = TreeVerdict::HasWork;
        r.has_work
            .push(age("new.rs", None, Some("2026-12-24 06:00:00")));
        r.has_work.push(age(
            "odd.rs",
            Some("2026-12-24 07:00:00"),
            Some("2026-12-24 06:00:00"),
        ));
        let lines = render("p", &r);
        assert!(lines
            .iter()
            .any(|l| l.starts_with("ahead ") && l.ends_with("new.rs")));
        assert!(lines
            .iter()
            .any(|l| l.starts_with("unclear ") && l.ends_with("odd.rs")));
        assert_eq!(points(&r), "ahead and unclear");
        assert!(lines
            .iter()
            .any(|l| l.contains("behind=0 ahead=1 unclear=1")));
    }

    /// `(no blob)` is the `ahead` evidence and has to be visible in the
    /// line, not inferred from the keyword.
    #[test]
    fn the_ahead_line_says_the_database_has_no_such_blob() {
        let mut r = empty();
        r.has_work
            .push(age("new.rs", None, Some("2026-12-24 06:00:00")));
        let lines = render("p", &r);
        let line = lines.iter().find(|l| l.starts_with("ahead")).unwrap();
        assert_eq!(
            line,
            "ahead      (no blob)           -> 2026-12-24 06:00:00 new.rs"
        );
    }

    /// A blob row with a blank or NULL `created_at` is a different
    /// absence from no row, and `classify_edit_tree` treats it as
    /// missing rather than as a date — so it must not print as one.
    #[test]
    fn a_blank_blob_date_is_not_the_same_absence_as_no_blob() {
        let mut r = empty();
        r.has_work.push(age("odd.rs", Some(""), Some("")));
        let line = render("p", &r)
            .into_iter()
            .find(|l| l.starts_with("unclear"))
            .unwrap();
        assert_eq!(
            line,
            "unclear    (none)              -> (none)              odd.rs"
        );
    }

    /// `points` names every direction present, in `ORDER`, because a
    /// tree mid-step is both at once.
    #[test]
    fn points_names_both_directions_rather_than_picking_one() {
        let mut r = empty();
        assert_eq!(points(&r), "in sync");
        r.stale.push(age(
            "old.rs",
            Some("2026-12-01 00:00:00"),
            Some("2026-12-24 00:00:00"),
        ));
        assert_eq!(points(&r), "behind");
        r.has_work
            .push(age("new.rs", None, Some("2026-12-24 00:00:00")));
        assert_eq!(points(&r), "behind and ahead");
        r.has_work.push(age(
            "odd.rs",
            Some("2026-12-25 00:00:00"),
            Some("2026-12-24 00:00:00"),
        ));
        assert_eq!(points(&r), "behind, ahead and unclear");
    }

    /// `absent` is behind and `untracked` is ahead, with no differing
    /// file in either list to carry the verdict.
    #[test]
    fn absent_points_behind_and_untracked_points_ahead() {
        let mut r = empty();
        r.absent.push("gone.rs".to_string());
        assert_eq!(points(&r), "behind");
        let mut r = empty();
        r.untracked.push("notes.txt".to_string());
        assert_eq!(points(&r), "ahead");
    }

    /// Debris and nested checkouts are listed and point nowhere: the
    /// first is a tree member a deletion accounts for, the second is
    /// another checkout's content.
    #[test]
    fn debris_and_nested_checkouts_point_in_no_direction() {
        let mut r = empty();
        r.deleted_debris.push("old.txt".to_string());
        r.nested_checkouts.push("/tmp/t/inner".to_string());
        assert_eq!(points(&r), "in sync");
        let lines = render("p", &r);
        assert!(lines.iter().any(|l| l == "debris     old.txt"));
        assert!(lines.iter().any(|l| l == "nested     /tmp/t/inner"));
        assert!(lines
            .iter()
            .any(|l| l.ends_with("untracked=0 debris=1 nested=1")));
    }

    /// A root that is not a directory: upstream's `has_work` verdict,
    /// its error text, and a direction this command refuses to name.
    #[test]
    fn a_missing_directory_points_nowhere_and_says_so() {
        let mut r = empty();
        r.verdict = TreeVerdict::HasWork;
        r.error = Some(templedb_db::NO_DIRECTORY.to_string());
        let lines = render("p", &r);
        assert_eq!(lines[2], "verdict    has_work");
        assert_eq!(lines[3], "points     unknown");
        assert_eq!(lines[4], "error      directory does not exist");
    }

    /// The four header lines are first and in this order, because the
    /// two a reader needs — the resolved root and the direction — must
    /// not be below a list of 70 files.
    #[test]
    fn the_header_is_four_lines_and_the_direction_is_one_of_them() {
        let mut r = empty();
        r.stale.push(age(
            "old.rs",
            Some("2026-12-01 00:00:00"),
            Some("2026-12-24 00:00:00"),
        ));
        r.verdict = TreeVerdict::Stale;
        let lines = render("templedb-rust", &r);
        assert_eq!(lines[0], "tree       /tmp/t");
        assert_eq!(lines[1], "project    templedb-rust");
        assert_eq!(lines[2], "verdict    stale");
        assert_eq!(lines[3], "points     behind");
        assert_eq!(
            lines[4],
            "behind     2026-12-01 00:00:00 -> 2026-12-24 00:00:00 old.rs"
        );
        assert_eq!(lines.len(), 6);
    }
}
