//! The reads whose two backend arms could disagree, each over inputs
//! the live mirror has never held.
//!
//! Seven case tables, one per function: [`CASES`] for
//! `invariant_results`, [`FLEET_CASES`] for `fleet_reconciles`,
//! [`GRAPH_CASES`] for `entities.rs`'s `membership`, [`SEARCH_CASES`]
//! for `search.rs`'s term escaping and the prefilter column it reads,
//! [`HYGIENE_CASES`] for `summary.rs`'s `hygiene`,
//! [`SEARCH_TERM_CASES`] for `entity search`'s
//! `LOWER(label)`/`LOWER(external_ref)` LIKE, and [`CHECKOUT_CASES`] for
//! `checkouts::active`'s `ORDER BY` on a nullable column. The
//! arrangement
//! is this target's name — the question is "do the two arms agree", not
//! "what does one function do" — and the third table is where that
//! naming stops being a convenience: `membership` is not in
//! `summary.rs`, so the title of this file is no longer *the
//! dialect-split `summary` reads*.
//!
//! With the fifth, **every dialect split in this library is compared
//! here**; `hygiene` was the last one with no comparison at all.
//!
//! **The sixth is not a dialect split**, and that is why this file is no
//! longer called *the dialect-split reads* either. `search_entities`
//! emits one SQL text for both engines; what differs is that `mirror`
//! does not store `label` and `external_ref` identically on the two
//! backends, so the same predicate reads different bytes. Step 82, and
//! the answer to the question step 81 left: *which other mirrored text
//! column feeds an expression rather than being returned whole?* It is
//! a finite list, it was counted, and this is the entry on it that had
//! no comparison. See the README.
//!
//! The sections below are the `invariant_results` half; the
//! `fleet_reconciles` half has its own, at [`FLEET_SCHEMA`] onward, the
//! `membership` half its own at [`GRAPH_SCHEMA`] onward, the
//! escaping half its own at [`SEARCH_SCHEMA`] onward, the `hygiene`
//! half its own at [`HygieneCase`] onward, the `entity search` half
//! its own at [`TermColumn`] onward, and the `checkouts::active` half
//! its own at [`CHECKOUT_SCHEMA`] onward. Every argument in a
//! later half that is a repeat of an earlier one says so rather than
//! restating it.
//!
//! They are not the same kind of comparison, and the difference is
//! worth a line each because it changes what a green run means. (This
//! sentence said "the five" from step 82 until step 87, by which time it
//! described six halves and now seven. The numeral is deleted rather
//! than corrected — step 85's rule — because nothing reads it and the
//! list below is the thing that counts.) The first
//! two compare one SQL text against another and are therefore about
//! *queries*. The third compares a predicate **builder** — the two arms
//! return different SQL and different parameter vectors for the same
//! ids — so what it holds is arithmetic rather than a clause, and the
//! walk around it (`trace`) is shared by both arms rather than being
//! part of what is compared.
//!
//! The fourth breaks the premise the other three share. Its two arms are
//! **not given the same bytes**, because `mirror` does not copy
//! `content_text` verbatim — it escapes it — and `search.rs` answers that
//! by escaping the term on one arm only. So what is compared is whether
//! two transforms compose back to one answer, and the fixture has to
//! reproduce `mirror` rather than declare an input once. See the section
//! comment at [`SEARCH_SCHEMA`] for what that makes it blind to.
//!
//! It is also the only one of the four whose arms read **different
//! columns** — `cb.content_text` against the mirror-only generated
//! `cb.text_lower` — which is a second way the same table can disagree
//! and the one step 80 added cases for. The two are not interchangeable
//! spellings: they differ by a case fold *and* by the escape, so they
//! select different candidate rows, and the difference reached the
//! printed order through `df` until step 80. Three of the eight cases are
//! about the column rather than the term, and the section comment says
//! which sabotage each of them catches.
//!
//! The fifth is the first of two that **declare a divergence instead of
//! asserting agreement**. Its arms are not given the same bytes either
//! — `mirror` escapes every text column, `external_ref` included — and
//! on two of its seven cases they return different slugs, because
//! SQLite's `substr` truncates a `text` value at an embedded NUL where
//! its own `instr` scans past one. So that half asserts the set of
//! differing cases rather than its emptiness, and checks each arm
//! against a separately written rule besides. See [`HYGIENE_DIVERGING`]
//! and `hygiene`'s doc comment.
//!
//! The sixth declares four, and is the first half here whose
//! divergences point **two ways at once**: on two cases upstream is the
//! one answering wrongly, because SQLite truncates its own `LIKE`
//! pattern at a U+0000 and a NUL-bearing term therefore degenerates to
//! `%`; on two more the Postgres arm is, because the stored escape puts
//! a plain ASCII substring into a column that holds none. It is also
//! the only half whose compared expression is a command's **whole
//! predicate** rather than a prefilter — nothing narrows
//! `search_entities`'s rows in Rust afterwards, so what is a wider
//! candidate set in the fourth half is a wrong row in this one. See
//! [`SEARCH_TERM_DIVERGING`].
//!
//! **The seventh is not a dialect split either, and it is not about
//! bytes.** `checkouts::active` emits one SQL text, both arms are given
//! the same rows, and what differs is the **engines' own sort rule**:
//! SQLite puts a NULL last on a `DESC` and Postgres puts it first. It is
//! also the only half here whose subject is not what a command *prints*
//! but which **directory a command reads** — `resolve` takes `[0]` of
//! the bucket it filtered into, so the head of that list is the tree
//! `file where` probes. Step 87, closing the gap step 44 opened; see
//! [`CHECKOUT_CASES`] and [`NULL_PLACEMENT_MOVES_THE_ANSWER`].
//!
//! # The gap this closes
//!
//! Step 74 fixed the SQLite arm's missing `id DESC` and then said what
//! it could not show:
//!
//! > The Postgres arm is unchanged and uncompared on a tie. The fix is
//! > to the SQLite arm only, and the two now agree about `id DESC` —
//! > but `just sweep-pg` cannot demonstrate that, for the reason this
//! > whole entry turns on: the two arms differ *only* on a tie, and the
//! > cross-backend sweep reads the live database, which has never held
//! > one.
//!
//! Re-measured on 2026-12-16, over 20,577 `invariant_checks` rows and
//! 56 distinct `check_name`s: **0 checks have two rows at their own
//! maximum `ran_at`**. So `sweep-pg`'s doctor pane — which really does
//! run in `backends` mode, where `SUMMARY_EXPECTED` is empty and every
//! pane must agree — compares two queries on the one shape that cannot
//! tell them apart. It reported `7 of 7 claimed panes identical` before
//! step 74's fix and after it, which is the same fact stated as a
//! measurement.
//!
//! This target supplies the shape. One declaration of six-ish rows per
//! case, rendered into **two engines**, and the two answers compared.
//!
//! # Why the reference is the other arm and not CPython
//!
//! It cannot be CPython, now or later. Python reads SQLite and only
//! SQLite — `summary.py` opens `db_path()` — so no Postgres arm in this
//! port has ever been byte-diffable against it, and this one never will
//! be. That is `write_parity.rs`'s situation exactly, and the module
//! doc there names the technique: the reference has to be something
//! else already trusted.
//!
//! The chain here has two links and both are already in the gate:
//!
//! * `doctor_parity.rs` pins the **SQLite arm** against the shipping
//!   `templedb` binary, over ten generated databases, one of which is
//!   `five-rows-tied-at-the-newest-ran-at`. That is a byte-diff against
//!   the reference implementation on a tied input.
//! * This pins the **Postgres arm** against the SQLite arm, on the same
//!   kind of input.
//!
//! Neither link is this target's to make shorter. What this adds is the
//! second one, which nothing held.
//!
//! # Why one shared input is not step 62's blind spot
//!
//! This README has a rule against rendering both sides of a comparison
//! from one hand-written list — *a hand-written key list blinds BOTH
//! sides of a byte-diff*, where one `KEYS` tuple made three arms agree
//! over twelve databases about a wrong answer. [`CASES`] is a shared
//! list and is not that, and the distinction is which side of the
//! comparison it sits on. There, the list produced both **answers**.
//! Here it produces both **inputs**, and the answers are computed by
//! two different SQL engines from two different query texts. A shared
//! input is the premise of a cross-engine comparison rather than a hole
//! in it — the same arrangement `gate_parity.rs` calls "one declaration
//! rendered into two engines and checked to be one".
//!
//! What the shared list *could* still hide is both engines being
//! wrong the same way, and that is what [`Case::expect`] is for. It is
//! a third opinion rather than an independent authority: it is a
//! reading of upstream's `ROW_NUMBER() OVER (PARTITION BY check_name
//! ORDER BY ran_at DESC, id DESC)`, which is the same reading the port
//! was written from. Its job is to make a both-arms-wrong failure say
//! *which row was picked* instead of only "they agree"; the authority
//! for the rule being right is `doctor_parity.rs`'s binary diff, one
//! link up the chain.
//!
//! # No fence, and why this one needs none
//!
//! `doctor_parity.rs` has to fence a clock, because the pane it diffs
//! renders ages. Nothing here does: [`invariant_results`] returns
//! `ran_at` as the stored string and every timestamp in [`CASES`] is a
//! literal. The two arms could run a day apart and still have to agree.
//! That is worth one paragraph only because a reader who knows the
//! neighbouring target will look for the fence and should find the
//! reason it is absent rather than its absence.
//!
//! # What this target cannot check
//!
//! **The outer `ORDER BY ran_at DESC, check_name`.** Deleting
//! `, check_name` from *either* arm leaves all four cases green,
//! measured 2026-12-16, and that is a fact about the query rather than
//! about the cases. Both arms' inner stage has to sort by `check_name`
//! — `PARTITION BY check_name` on one side, `DISTINCT ON (check_name)`
//! on the other — and both engines carry that order through an outer
//! sort whose key is tied on every row. Probed at 1,000 tied rows as
//! well as at six: SQLite still answers in `check_name` order with the
//! key gone, and **Postgres does not** (`c0002,c0003,c0004,c0005,c0001`
//! against `c0001,…`), which is the stable insertion sort giving way to
//! a quicksort somewhere between the two sizes.
//!
//! So the key is observable on one engine at a size no `doctor
//! entities` pass produces, and growing a case to 1,000 rows to reach
//! it would be pinning which sort Postgres chooses. This README's rule
//! from step 74 applies unchanged — *a guard cannot pin unspecified
//! behaviour* — so the case stays at six rows and this paragraph is the
//! record instead.
//!
//! **The absence of the `COLLATE "C"` declaration**, as against a wrong
//! one. `pg_database.datcollate` for the scratch database is `C`
//! (measured 2026-12-16, `datlocprovider = c`), so a column with no
//! explicit collation takes a database default that is the same thing
//! and deleting the clause changes nothing here. A *different*
//! collation is caught: `ALTER COLUMN check_name TYPE text COLLATE
//! "en-US-x-icu"` fails [`TIED_ACROSS_CHECKS`] and only it, 1 of 4.
//! That is the half worth having — the clause exists to make the
//! Postgres arm order names the way SQLite's `TEXT` does, and this
//! target now notices when it does not.
//!
//! **The one difference between the two table declarations**, which is
//! the live `CHECK (status IN ('ok','violated','error'))`. [`SCHEMA`]
//! keeps it and the Postgres subset drops it on purpose — a mirror has
//! to accept whatever the live database holds, and a constraint that
//! rejects a future status would turn a copy into a failure. So a case
//! with a fourth status would be rejected by one engine and accepted by
//! the other. Every status below is one of the three.

use templedb_db::{
    bucket_for, corpus_stats, fleet_reconciles, hygiene, invariant_results, search_content, trace,
    Dialect, Direction, InvariantResult, MachineReconcile, PgStore, SearchHit, SqliteStore, Store,
    Traced,
};

/// The live `invariant_checks` declaration, cut to the Postgres
/// subset's five columns.
///
/// Column names, types, `NOT NULL`s, defaults and the `CHECK` are the
/// live ones — `sqlite3 templedb.sqlite '.schema invariant_checks'`
/// with the comments dropped — so `schema_subset.rs`'s walk finds a
/// subset here as it does in every other generated schema in this tree.
/// Narrowed to five rather than copied at eight so that **the two
/// engines are given the same columns**, which is this target's whole
/// premise; the three omitted are `duration_ms`,
/// `sample_issues_json` and `ingestion_run_id`, which the Postgres
/// subset does not mirror and the query does not read.
///
/// `ingestion_run_id` could not have been copied in any case, and the
/// reason is worth a sentence because it is specific to this target's
/// substrate. The live column carries `REFERENCES ingestion_runs(id)`,
/// and rusqlite's `Connection::open_in_memory` has foreign keys **on**
/// where CPython's `sqlite3` has them off, so the clause resolves at
/// INSERT time rather than never: the first draft of this file failed
/// with `no such table: main.ingestion_runs` on its first insert.
/// `doctor_parity.rs` copies the clause and is fine because it declares
/// `ingestion_runs` as well — upstream's `summary` reads it — and
/// because CPython builds those files.
///
/// The two indexes are not copied. They cannot change an answer — the
/// query's `ORDER BY` is total on both arms since step 74 — and an
/// index that changes which plan is chosen is exactly what this target
/// must not have a hand in choosing.
const SCHEMA: &str = "\
CREATE TABLE invariant_checks (
    id INTEGER PRIMARY KEY, check_name TEXT NOT NULL,
    ran_at TEXT NOT NULL DEFAULT (datetime('now')),
    status TEXT NOT NULL DEFAULT 'ok'
      CHECK (status IN ('ok','violated','error')),
    issue_count INTEGER NOT NULL DEFAULT 0);";

/// The lowest `id` this target writes.
///
/// Every generated row is at or above it, and both the setup and the
/// teardown clear the band rather than clearing the table.
///
/// A fixed band and not `write_parity.rs`'s `MAX(id) + 1000`, which is
/// the opposite choice for the opposite reason. There the ids must not
/// collide with the mirror's, so each fixture steps past whatever it
/// finds — and a leaked row is walked past rather than noticed, which
/// that file's own comment calls "the kind of leak that never fails and
/// never stops growing". Here the rows *are* the input, so a leftover
/// one must not be silently absorbed: `id` is the primary key on both
/// engines, so an interrupted run leaves rows that the next run's
/// `DELETE … WHERE id >= ID_BAND` removes by construction and that an
/// absent teardown would make collide. Loud either way, never absorbed.
const ID_BAND: i64 = 900_000;

/// One generated `invariant_checks` row.
///
/// The five columns the query names, in the order it names them, and
/// every column [`SCHEMA`] declares. A column one engine has and the
/// other does not cannot be part of an input both engines see, which is
/// why there are five of these and not eight.
struct Check {
    id: i64,
    name: &'static str,
    ran_at: &'static str,
    status: &'static str,
    issues: i64,
}

/// One comparison: rows in, expected answer out.
struct Case {
    /// What the case is for, as the failure message prints it.
    name: &'static str,
    /// **In insert order**, which [`WINNER_INSERTED_FIRST`] depends on
    /// and nothing else does.
    rows: &'static [Check],
    /// `(check_name, status, ran_at, issue_count)`, in the order
    /// [`invariant_results`] must return them.
    expect: &'static [(&'static str, &'static str, &'static str, i64)],
}

/// Five rows at one instant, the winner inserted **last**.
///
/// Step 74's `testdb` fixture, re-declared here rather than reached
/// for: `testdb` is `pub(crate)` test support and this is an
/// integration target, and re-declaring is what makes the row ids
/// explicit at the call site where `id DESC` is the whole subject.
///
/// Five and not two, which is that step's reasoning unchanged: a tied
/// row is chosen by the planner unless the `ORDER BY` is total, so a
/// two-row tie is a coin flip and a case built on one would pass about
/// half the time whatever the two queries said. Five distinct
/// `issue_count`s behind one `ran_at` leave one right answer and four
/// wrong ones.
///
/// The sixth row is older and `violated, 99`, which is two jobs. It
/// keeps the query choosing a *maximum* rather than returning the only
/// timestamp present, and its distinct issue count means the answer
/// `ok, 0` cannot have come from it.
#[rustfmt::skip]
const TIE_AT_THE_NEWEST_RUN: &[Check] = &[
    // The row underneath: older, and must lose on `ran_at` alone.
    Check { id: ID_BAND + 1, name: "bp1_tied", ran_at: "2026-10-16 12:00:00", status: "violated", issues: 99 },
    // Five at one instant. The right answer is the highest id.
    Check { id: ID_BAND + 2, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "violated", issues:  7 },
    Check { id: ID_BAND + 3, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "violated", issues: 14 },
    Check { id: ID_BAND + 4, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "violated", issues: 21 },
    Check { id: ID_BAND + 5, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "error",    issues: 28 },
    Check { id: ID_BAND + 6, name: "bp1_tied", ran_at: "2026-10-18 09:00:00", status: "ok",       issues:  0 },
];

/// The same tie with the ids descending in insert order, so the right
/// answer is the row Postgres stores **first**.
///
/// This is the case the one above cannot be. Strip `id DESC` from the
/// Postgres arm and `DISTINCT ON (check_name) ... ORDER BY check_name,
/// ran_at DESC` has no third key, so which tied row survives is
/// whatever the sort leaves in front — and for an input this small
/// Postgres sorts with an insertion sort, which is stable, so that is
/// the row it read from the heap first. In the case above that row is
/// the lowest id and the answer is wrong; here it is the highest id and
/// the answer is right by accident.
///
/// **Measured, and it earns less than that paragraph predicts.** With
/// `, id DESC` stripped from the Postgres arm, this case is green and
/// the one above is red — so it adds no coverage; what it adds is the
/// diagnosis. One case red and the other green is the signature of a
/// rule picking by physical position, and both red is the signature of
/// a rule picking the wrong id deliberately (`id ASC`, 2 of 4) or of
/// the SQLite arm losing its own key (step 74's bug restored, 2 of 4).
/// No sabotage measured here is caught by this case alone, which is
/// recorded rather than argued away: a case whose value is telling two
/// failure modes apart is worth keeping and is not worth claiming as a
/// second guard.
#[rustfmt::skip]
const WINNER_INSERTED_FIRST: &[Check] = &[
    // The right answer, stored first rather than last.
    Check { id: ID_BAND + 16, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "ok",       issues:  0 },
    Check { id: ID_BAND + 15, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "error",    issues: 28 },
    Check { id: ID_BAND + 14, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "violated", issues: 21 },
    Check { id: ID_BAND + 13, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "violated", issues: 14 },
    Check { id: ID_BAND + 12, name: "bp2_first", ran_at: "2026-10-18 09:00:00", status: "violated", issues:  7 },
    Check { id: ID_BAND + 11, name: "bp2_first", ran_at: "2026-10-16 12:00:00", status: "violated", issues: 99 },
];

/// Five checks tied at one `ran_at`, which is the query's **other**
/// tie-break and a divergence from Python rather than a drift.
///
/// `invariant_results` ends `ORDER BY ran_at DESC, check_name`;
/// upstream ends `ORDER BY ran_at DESC` and nothing else. That is
/// deliberate and documented in `summary.rs` — one `doctor entities`
/// run stamps every check inside the same second, the pane prints only
/// the first three problems, and without a second key *which three* is
/// unspecified. It is live-exposed in its ordinary form, so the sweep
/// does compare it; what the live table cannot produce is a name that
/// sorts differently under a byte collation than under a locale one.
///
/// The five names differ in one character — `-` (0x2D), `0` (0x30),
/// `A` (0x41), `_` (0x5F), `a` (0x61) — so a byte collation orders them
/// `bp3-b bp30b bp3Ab bp3_b bp3ab` and an ICU collation would fold the
/// case and weaken the punctuation. Every live `check_name` is
/// `[a-z_]+`, which the two orders agree about.
///
/// **The ids run opposite to the names, and the first draft's did not.**
/// Written in byte order with ascending ids, the two orders coincided
/// and the case could not have distinguished a byte collation from an
/// id order at all. Reversing them is what makes the ICU-collation
/// measurement in the module doc mean something. It did *not* make the
/// outer `, check_name` sabotage visible — see that paragraph for why
/// nothing could, short of pinning which sort Postgres picks — so this
/// case is about the collation and the sequence, and the key it looks
/// like it guards is guarded by nothing.
///
/// The sixth row is a different check at an older instant, so the outer
/// `ran_at DESC` is still doing something and the five cannot pass by
/// being the whole answer in any order.
#[rustfmt::skip]
const TIED_ACROSS_CHECKS: &[Check] = &[
    // Ascending id, descending in byte order: 'a' > '_' > 'A' > '0' > '-'.
    Check { id: ID_BAND + 21, name: "bp3ab", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 5 },
    Check { id: ID_BAND + 22, name: "bp3_b", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 4 },
    Check { id: ID_BAND + 23, name: "bp3Ab", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 3 },
    Check { id: ID_BAND + 24, name: "bp30b", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 2 },
    Check { id: ID_BAND + 25, name: "bp3-b", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 1 },
    // A different check at an older instant, so `ran_at DESC` still works.
    Check { id: ID_BAND + 26, name: "bp3zz", ran_at: "2026-10-17 09:00:00", status: "violated", issues: 6 },
];

/// One row per check, no tie anywhere — the case that must be
/// identical for reasons that have nothing to do with a tie-break.
///
/// This README's *the contract can be blind to a refusal* rule applied
/// to a cross-engine diff: a comparison built only from inputs the
/// guard must reject cannot tell "the guard works" from "the
/// comparison is broken and everything disagrees". So one case has no
/// tie in it at all, and the three statuses are the three the live
/// `CHECK` allows, in three distinct seconds.
#[rustfmt::skip]
const NO_TIE_AT_ALL: &[Check] = &[
    Check { id: ID_BAND + 31, name: "bp4_alpha", ran_at: "2026-10-18 09:00:00", status: "ok",       issues: 0 },
    Check { id: ID_BAND + 32, name: "bp4_beta",  ran_at: "2026-10-17 09:00:00", status: "violated", issues: 2 },
    Check { id: ID_BAND + 33, name: "bp4_gamma", ran_at: "2026-10-16 09:00:00", status: "error",    issues: 0 },
];

/// The four comparisons.
const CASES: &[Case] = &[
    Case {
        name: "tie-at-the-newest-run",
        rows: TIE_AT_THE_NEWEST_RUN,
        expect: &[("bp1_tied", "ok", "2026-10-18 09:00:00", 0)],
    },
    Case {
        name: "the-winner-inserted-first",
        rows: WINNER_INSERTED_FIRST,
        expect: &[("bp2_first", "ok", "2026-10-18 09:00:00", 0)],
    },
    Case {
        name: "five-checks-tied-at-one-instant",
        rows: TIED_ACROSS_CHECKS,
        expect: &[
            ("bp3-b", "ok", "2026-10-18 09:00:00", 1),
            ("bp30b", "ok", "2026-10-18 09:00:00", 2),
            ("bp3Ab", "ok", "2026-10-18 09:00:00", 3),
            ("bp3_b", "ok", "2026-10-18 09:00:00", 4),
            ("bp3ab", "ok", "2026-10-18 09:00:00", 5),
            ("bp3zz", "violated", "2026-10-17 09:00:00", 6),
        ],
    },
    Case {
        name: "no-tie-at-all",
        rows: NO_TIE_AT_ALL,
        expect: &[
            ("bp4_alpha", "ok", "2026-10-18 09:00:00", 0),
            ("bp4_beta", "violated", "2026-10-17 09:00:00", 2),
            ("bp4_gamma", "error", "2026-10-16 09:00:00", 0),
        ],
    },
];

/// The scratch database, or a failure that says what to set.
///
/// A panic and not a skip, which is `gate_parity.rs`'s choice: a target
/// that returns quietly when its environment is absent is a green gate
/// that ran nothing, and the recipe always sets the variable.
/// `write_parity.rs` still skips; that predates the rule and is not
/// this step's to change.
fn scratch_url() -> String {
    match std::env::var(templedb_db::WRITE_URL_ENV) {
        Ok(v) if !v.trim().is_empty() => v,
        _ => panic!(
            "set {} to the scratch Postgres: this target compares the two dialect \
             arms of `invariant_results`, so one of its two sides is a server. \
             `just backend-test` sets it.",
            templedb_db::WRITE_URL_ENV
        ),
    }
}

/// One case's rows in an in-memory SQLite database.
///
/// The SQLite side interpolates its literals where the Postgres side
/// binds parameters, because `execute_batch` is what preserves insert
/// order as one statement list and it takes no bindings. That makes a
/// quote in a fixture field a silently malformed statement rather than
/// an error, so the premise is asserted below instead of assumed — the
/// cases here hold none, and the next one added must not.
fn sqlite_arm(case: &Case) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store.execute_batch(SCHEMA).expect("the generated schema");
    for row in case.rows {
        for field in [row.name, row.ran_at, row.status] {
            assert!(
                !field.contains('\''),
                "{}: `{field}` holds a quote, which this arm interpolates rather \
                 than binds; quote it on both sides or bind it on both",
                case.name
            );
        }
        store
            .execute_batch(&format!(
                "INSERT INTO invariant_checks (id, check_name, ran_at, status, issue_count) \
                 VALUES ({}, '{}', '{}', '{}', {});",
                row.id, row.name, row.ran_at, row.status, row.issues
            ))
            .unwrap_or_else(|e| panic!("{}: inserting id {}: {e:?}", case.name, row.id));
    }
    assert_eq!(
        store.dialect(),
        Dialect::Sqlite,
        "the SQLite side of this comparison is not SQLite"
    );
    store
}

/// One case's rows in the scratch Postgres, the band cleared first.
///
/// Returns a reader rather than the writer, which is
/// `write_parity.rs`'s cross-read rule: the rows are inserted through
/// `PgWriter` and read back through `PgStore`, the same type every
/// swept Postgres read goes through.
fn postgres_arm(case: &Case, url: &str) -> PgStore {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    {
        let mut tx = writer.transaction().unwrap();
        tx.execute("DELETE FROM invariant_checks WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        for row in case.rows {
            tx.execute(
                "INSERT INTO invariant_checks (id, check_name, ran_at, status, issue_count) \
                 VALUES ($1, $2, $3, $4, $5)",
                &[&row.id, &row.name, &row.ran_at, &row.status, &row.issues],
            )
            .unwrap_or_else(|e| panic!("{}: inserting id {}: {e:?}", case.name, row.id));
        }
        tx.commit().unwrap();
    }
    let store = PgStore::connect(url).expect("read the scratch database");
    assert_eq!(
        store.dialect(),
        Dialect::Postgres,
        "the Postgres side of this comparison is not Postgres; {} points at the \
         wrong engine and this target would be comparing SQLite with itself",
        templedb_db::WRITE_URL_ENV
    );
    // The premise the id band cannot assert on its own: nothing else
    // put rows in this table. Asserted rather than filtered out,
    // because a filter would let the comparison quietly become a
    // comparison of subsequences — and the thing being compared here is
    // an ORDER BY.
    let extra: i64 = store
        .query(
            "SELECT COUNT(*) FROM invariant_checks WHERE id < ?1",
            &[templedb_db::Value::from(ID_BAND)],
        )
        .unwrap()[0]
        .get_i64(0)
        .unwrap();
    assert_eq!(
        extra, 0,
        "the scratch `invariant_checks` holds {extra} row(s) below id {ID_BAND}. \
         Nothing in this tree writes them — `mirror` targets the parity database, \
         not this one — so clear them before reading this target's result"
    );
    store
}

/// `(check_name, status, ran_at, issue_count)` per line, in order.
///
/// A rendering rather than a `Vec` comparison so that a failure prints
/// the two answers as text a reader can diff by eye, which is what
/// every oracle in this tree reports.
fn rendered(rows: &[InvariantResult]) -> String {
    rows.iter()
        .map(|r| {
            format!(
                "{} | {} | {} | {}\n",
                r.check_name,
                r.status,
                r.ran_at.as_deref().unwrap_or("<null>"),
                r.issue_count
            )
        })
        .collect()
}

/// The same rendering, from a case's hand-written expectation.
fn rendered_expectation(case: &Case) -> String {
    case.expect
        .iter()
        .map(|(name, status, ran_at, issues)| format!("{name} | {status} | {ran_at} | {issues}\n"))
        .collect()
}

/// Both arms, over the same rows.
fn both_arms(case: &Case, url: &str) -> (String, String) {
    let sqlite = sqlite_arm(case);
    let postgres = postgres_arm(case, url);
    (
        rendered(&invariant_results(&sqlite).expect("the SQLite arm")),
        rendered(&invariant_results(&postgres).expect("the Postgres arm")),
    )
}

/// Clear the band, so the next run and the next target start clean.
fn teardown(url: &str) {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    let mut tx = writer.transaction().unwrap();
    tx.execute("DELETE FROM invariant_checks WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.commit().unwrap();
}

// --- the comparisons --------------------------------------------------

/// The two arms answer every generated case identically.
///
/// The cross-backend claim, and the one `sweep-pg` cannot make. Every
/// disagreeing case is reported rather than the first, because a
/// tie-break bug shows up in some cases and not others and the pattern
/// is the diagnosis — step 74's own fix was identified by *which* of
/// ten cases differed.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn the_two_arms_agree_on_every_generated_case() {
    let url = scratch_url();
    let mut differ = Vec::new();
    let mut compared = 0usize;
    for case in CASES {
        let (sqlite, postgres) = both_arms(case, &url);
        compared += 1;
        if sqlite != postgres {
            differ.push(format!(
                "case {}\n--- sqlite ---\n{sqlite}--- postgres ---\n{postgres}",
                case.name
            ));
        }
    }
    teardown(&url);
    assert!(
        differ.is_empty(),
        "{} of {} cases: the two dialect arms of `invariant_results` disagree.\n\n{}",
        differ.len(),
        compared,
        differ.join("\n")
    );
    // What it compared, which is the rule `schema-check` and the sweep
    // follow: a count in prose decays and a count the check prints
    // cannot. `--nocapture` in the recipe is what surfaces it.
    println!(
        "backend: {compared} generated cases, {} rows, both dialect arms identical",
        CASES.iter().map(|c| c.rows.len()).sum::<usize>()
    );
    // The count, for the reason this README keeps restating: a loop
    // that compared nothing is green, and the whole point of this
    // target is that something which compared nothing looked green for
    // as long as the sweep was the only check.
    assert_eq!(
        compared,
        CASES.len(),
        "the comparison ran {compared} times for {} cases",
        CASES.len()
    );
}

/// Both arms return the row upstream's rule names.
///
/// Separate from the comparison above because it fails differently and
/// is a different claim: that one would stay green if both engines
/// picked the same wrong row, and this names which row each picked. See
/// the module doc for why this expectation is a third opinion rather
/// than an authority.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn both_arms_return_the_row_upstreams_tie_break_names() {
    let url = scratch_url();
    let mut wrong = Vec::new();
    for case in CASES {
        let want = rendered_expectation(case);
        let (sqlite, postgres) = both_arms(case, &url);
        for (arm, got) in [("sqlite", &sqlite), ("postgres", &postgres)] {
            if *got != want {
                wrong.push(format!(
                    "case {} on {arm}\n--- want ---\n{want}--- got ---\n{got}",
                    case.name
                ));
            }
        }
    }
    teardown(&url);
    assert!(
        wrong.is_empty(),
        "{} arm-cases did not return the row `ORDER BY ran_at DESC, id DESC` names.\n\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

// --- `fleet_reconciles` -----------------------------------------------
//
// The sibling split, and a wider one. `invariant_results` differs
// between the arms only in how it spells "the latest row per group";
// `fleet_reconciles` differs in its **SELECT list** as well, because
// Python selects a bare `fm.last_deployed_at` while grouping on
// `fm.machine_name`. Postgres rejects that text outright — measured
// 2026-12-17 against the scratch database, verbatim:
//
//     ERROR:  column "fm.last_deployed_at" must appear in the GROUP BY
//     clause or be used in an aggregate function
//
// so the split is forced rather than chosen, and `summary.rs` wraps the
// column in `MAX()`. That substitution is not an identity, and the
// divergence it introduces is this step's finding; see
// [`ONE_NAME_IN_TWO_NETWORKS_M`] for what is pinned and `summary.rs`'s doc
// comment for what is not.
//
// Three properties with **zero live exposure**, counted 2026-12-17 on
// the live SQLite:
//
//     property                                       live rows
//     a machine_name held by two fleet_machines rows  0 of 6 names
//     a machine tied at its own newest ran_at          0 of 7 names
//     a machine with no reconcile_runs row at all      0 of 6 machines
//
// 234 `reconcile_runs` rows over 7 distinct `machine_name`s, against 6
// `fleet_machines` rows over 6 distinct names — so the live data cannot
// tell the correlated subquery's tie-break, the `LEFT` in the join, or
// the `MAX()` substitution from anything, and `sweep-pg`'s `fleet` pane
// agrees about all three for free. The seventh reconcile name has no
// machine row, which is the one shape below that *is* live-exposed.
//
// # What this half does not hold: the outer `ORDER BY fm.machine_name`
//
// Deleting it from the SQLite arm leaves all five cases green, for the
// reason step 75 measured on its own function: SQLite implements
// `GROUP BY` with a sort on the group key, so the order arrives whether
// the query asks for it or not.
//
// Deleting it from the **Postgres** arm is caught by one case or by
// none, and which depends on the planner rather than on the fixture.
// Measured 2026-12-17: 0 of 5 in one batch and 1 of 5 in six
// consecutive runs later the same day, with no edit in between to the
// case it concerns. The mechanism, measured and not inferred, is the
// aggregate node —
//
//     HashAggregate  (cost=5.70..6.51 rows=81 width=96)
//       Group Key: fm.machine_name
//
// — which emits groups in hash order, so the control case catches the
// deletion. `GroupAggregate` sorts on the way out and it does not.
// `reltuples` is 0 on both tables, because the id band is written and
// deleted on every case, so the estimate is a default and the choice
// can move while nothing here does.
//
// So: **this target does not claim to hold that key on either arm**,
// and a reader finding the sabotage green should not conclude the case
// is broken. The key stays in both arms because upstream has it and the
// pane's row order is part of the answer — documented intent that the
// bytes do not always need, which is the same standing this README
// gives `invariant_results`' second sort key.

/// The live `fleet_machines` and `reconcile_runs` declarations, each cut
/// to the Postgres subset's columns.
///
/// Same rule as [`SCHEMA`] and the same reason — `schema_subset.rs`
/// walks every generated `CREATE TABLE` in this tree and checks it is a
/// subset of the live one, so these are
/// `sqlite3 templedb.sqlite '.schema'` with the comments dropped.
///
/// Three clauses could not be copied, and the third is the reason
/// [`ONE_NAME_IN_TWO_NETWORKS_M`] is expressible at all:
///
/// * `network_id INTEGER NOT NULL REFERENCES fleet_networks(id)` —
///   dropped because the subset does not mirror it, and it could not
///   have been kept in any case: rusqlite's `open_in_memory` has foreign
///   keys **on**, which is [`SCHEMA`]'s `ingestion_run_id` trap exactly.
/// * `machine_uuid TEXT NOT NULL UNIQUE` — not mirrored, and a `NOT
///   NULL` with no default would make every fixture row carry a column
///   the Postgres arm has no place to put.
/// * `UNIQUE(network_id, machine_name)` — a table constraint naming a
///   column the first bullet removed, so it goes with it. **That is why
///   `machine_name` is not unique here**, and the live table's
///   uniqueness is per *network* rather than per name, so this is the
///   live shape rather than a relaxation of it.
///
/// `reconcile_runs` keeps its `CHECK (status IN (...))` and
/// `fleet_machines` has none to keep. The four statuses that `CHECK`
/// allows are a real constraint on the cases below: the newest-run
/// tie-break is observable only through `status`, so at most four rows
/// can be told apart by which one won.
const FLEET_SCHEMA: &str = "\
CREATE TABLE fleet_machines (
    id INTEGER PRIMARY KEY AUTOINCREMENT, machine_name TEXT NOT NULL,
    last_deployed_at TIMESTAMP);
CREATE TABLE reconcile_runs (
    id INTEGER PRIMARY KEY, machine_name TEXT NOT NULL,
    ran_at TEXT NOT NULL DEFAULT (datetime('now')),
    status TEXT NOT NULL DEFAULT 'ok'
      CHECK (status IN ('ok', 'drift', 'unreachable', 'error')));";

/// One generated `fleet_machines` row.
///
/// `deployed` is `Option` because the live column is nullable and 1 of
/// the 6 live machines holds a NULL — the one column in this whole
/// target whose interesting value *is* live-exposed.
struct Machine {
    id: i64,
    name: &'static str,
    deployed: Option<&'static str>,
}

/// One generated `reconcile_runs` row.
struct Run {
    id: i64,
    machine: &'static str,
    ran_at: &'static str,
    status: &'static str,
}

/// One `fleet_reconciles` comparison: two tables in, one answer out.
struct FleetCase {
    /// What the case is for, as the failure message prints it.
    name: &'static str,
    machines: &'static [Machine],
    /// **In insert order**, which [`THE_WINNER_STORED_FIRST_M`] depends on
    /// and nothing else does.
    runs: &'static [Run],
    /// `(machine_name, last_deployed_at, last_run, last_status)` in the
    /// order [`fleet_reconciles`] must return them, `<null>` spelled as
    /// [`rendered_fleet`] spells it.
    expect: &'static [(&'static str, &'static str, &'static str, &'static str)],
}

/// Four runs at one instant, the winner inserted **last**.
///
/// The correlated subquery's `ORDER BY rr2.ran_at DESC, rr2.id DESC` is
/// what this is for, and that second key is a **divergence the port
/// added**: upstream's subquery ends `ORDER BY ran_at DESC LIMIT 1` and
/// nothing else, so on a tie Python returns whichever row SQLite's plan
/// reaches first. `summary.rs` says so. What nothing said until now is
/// that the port's own two arms had never been compared on the input
/// where the key does anything.
///
/// Four tied rows and not five, which is [`FLEET_SCHEMA`]'s `CHECK`
/// rather than a choice: `status` is the only column the subquery
/// returns, the live declaration allows four of them, and a fifth tied
/// row would have to alias one of the other four and make "which row
/// won" unanswerable for two rows at once. A coin-flip rule therefore
/// passes this case 1 time in 4 rather than step 75's 1 in 5 — stated
/// because it is weaker, and the arithmetic is the reason it cannot be
/// stronger without dropping a clause the live table has.
///
/// The fifth row is older, so `MAX(rr.ran_at)` is choosing a maximum
/// rather than returning the only timestamp present. Its status is
/// `unreachable`, which aliases the **middle** tied row (id +43) and not
/// the lowest: the two failure modes worth telling apart are "picked the
/// lowest tied id" (`error`, a missing `id DESC` over an ascending scan)
/// and "picked the oldest row" (`unreachable`, a broken `ran_at DESC`),
/// and with this assignment those two answers are distinct. The row that
/// shares an answer with the oldest is one no rule named here would
/// pick.
#[rustfmt::skip]
const TIE_AT_THE_NEWEST_RECONCILE_M: &[Machine] = &[
    Machine { id: ID_BAND + 41, name: "fr1_tied", deployed: Some("2026-09-30 11:00:00") },
];
#[rustfmt::skip]
const TIE_AT_THE_NEWEST_RECONCILE_R: &[Run] = &[
    // Older than the tie, so MAX(rr.ran_at) has two values to choose from.
    Run { id: ID_BAND + 41, machine: "fr1_tied", ran_at: "2026-10-16 12:00:00", status: "unreachable" },
    // Four at one instant. The right answer is the highest id.
    Run { id: ID_BAND + 42, machine: "fr1_tied", ran_at: "2026-10-18 09:00:00", status: "error"       },
    Run { id: ID_BAND + 43, machine: "fr1_tied", ran_at: "2026-10-18 09:00:00", status: "unreachable" },
    Run { id: ID_BAND + 44, machine: "fr1_tied", ran_at: "2026-10-18 09:00:00", status: "drift"       },
    Run { id: ID_BAND + 45, machine: "fr1_tied", ran_at: "2026-10-18 09:00:00", status: "ok"          },
];

/// The same tie with the ids descending in insert order, so the right
/// answer is the row Postgres stores **first**.
///
/// [`WINNER_INSERTED_FIRST`]'s reasoning applied to the subquery instead
/// of to `DISTINCT ON`, and it is the same diagnostic rather than a
/// second guard: one case red and the other green is the signature of a
/// rule picking by physical position, both red is the signature of a
/// rule picking a wrong id on purpose. Measured below, it catches
/// nothing alone.
///
/// The subquery is a `LIMIT 1` on both arms rather than a `DISTINCT ON`,
/// which makes the physical-order argument weaker here than there: with
/// `, rr2.id DESC` gone, both engines can satisfy `ORDER BY ran_at DESC
/// LIMIT 1` by stopping at the first tied row they reach, and
/// `reconcile_runs_machine_time` — an index on `(machine_name, ran_at
/// DESC)` that the subset declares and the Postgres arm therefore has —
/// is a plan that returns them in id order within a tie on this
/// cluster. Which is to say the prediction is about an index, so the
/// measurement below is the claim and this paragraph is only the reason
/// to have looked.
#[rustfmt::skip]
const THE_WINNER_STORED_FIRST_M: &[Machine] = &[
    Machine { id: ID_BAND + 51, name: "fr2_first", deployed: Some("2026-09-30 11:00:00") },
];
#[rustfmt::skip]
const THE_WINNER_STORED_FIRST_R: &[Run] = &[
    // The right answer, stored first rather than last. Status-by-rank is
    // the case above's exactly, so the only difference between the two
    // inputs is the order they are written in.
    Run { id: ID_BAND + 56, machine: "fr2_first", ran_at: "2026-10-18 09:00:00", status: "ok"          },
    Run { id: ID_BAND + 55, machine: "fr2_first", ran_at: "2026-10-18 09:00:00", status: "drift"       },
    Run { id: ID_BAND + 54, machine: "fr2_first", ran_at: "2026-10-18 09:00:00", status: "unreachable" },
    Run { id: ID_BAND + 53, machine: "fr2_first", ran_at: "2026-10-18 09:00:00", status: "error"       },
    Run { id: ID_BAND + 52, machine: "fr2_first", ran_at: "2026-10-16 12:00:00", status: "unreachable" },
];

/// Two machines that have never been reconciled, one of them never
/// deployed either.
///
/// The `LEFT` in `LEFT JOIN reconcile_runs`, which **0 of the 6 live
/// machines can exercise** — every one of them has at least one run. An
/// inner join drops both rows here and the case fails by count rather
/// than by content, which is the failure a pane that silently lost its
/// never-reconciled machines would need.
///
/// It is also the only case where the two arms must agree about a
/// **NULL**, and that is three NULLs of two different origins:
/// `last_deployed_at` is a stored NULL, while `last_run` and
/// `last_status` are NULLs *manufactured* by the outer join and by a
/// subquery over no rows. This README's rule that `DESC` on a nullable
/// column needs `NULLS LAST` does not bite *here* —
/// `ORDER BY fm.machine_name` is `NOT NULL` on both engines — but a
/// target that compares two engines over a function returning three
/// `Option`s should be the place that says so.
///
/// **And it was the place, one half later.** This paragraph used to end
/// "nothing here orders by a nullable column", which was true when it
/// was written and stopped being true in step 87: the seventh half's
/// whole subject is `checkouts::active`'s `ORDER BY checkout_at DESC` on
/// exactly such a column. Corrected rather than deleted, because the
/// reason given above is what that half was argued into existence by.
#[rustfmt::skip]
const NEVER_RECONCILED_M: &[Machine] = &[
    Machine { id: ID_BAND + 61, name: "fr3_deployed", deployed: Some("2026-09-28 11:00:00") },
    Machine { id: ID_BAND + 62, name: "fr3_never",    deployed: None                        },
];
const NEVER_RECONCILED_R: &[Run] = &[];

/// One machine name under two ids, with the **same** `last_deployed_at`.
///
/// The live `UNIQUE(network_id, machine_name)` permits this and the
/// query groups by the name alone, so two networks each running a `web1`
/// collapse into one output row. What the case pins is that collapse
/// and that `MAX(rr.ran_at)` spans both copies of the join: the two runs
/// below are at different instants, and both are duplicated by the join
/// because each matches both machine rows.
///
/// **The equal `last_deployed_at` is the whole subtlety, and it is a
/// limit rather than a convenience.** Give the two rows *different*
/// values and the two arms disagree — measured 2026-12-17 on both real
/// engines, ids 900001/900002 named `dup` at `2026-01-01` and
/// `2026-06-01`:
///
///     arm                                   last_deployed_at
///     sqlite, bare `fm.last_deployed_at`    2026-01-01 00:00:00
///     postgres, `MAX(fm.last_deployed_at)`  2026-06-01 00:00:00
///
/// That is a real divergence in the port and it is recorded in
/// `summary.rs` rather than guarded here, because the *reference* is
/// unspecified on that input. SQLite's bare-column rule is "if there is
/// exactly one min() or max() aggregate, bare columns take values from
/// an input row which also contains the min/max" — and here the maximum
/// `rr.ran_at` appears in a join row under **each** machine row, so two
/// rows carry it and SQLite's own documentation says the bare values are
/// then chosen arbitrarily. Reversing the ids moved the answer with
/// them, so the choice is the lowest rowid in practice; practice is not
/// the contract. Pinning it would be pinning unspecified behaviour,
/// which is step 74's rule, so the equal value is what makes this case a
/// statement about the collapse and not a bet on a scan order.
///
/// # The one case where id order and `ran_at` order disagree
///
/// The two runs below are written newest-first and therefore
/// **newest at the lower id**, and that is not cosmetic. Every other
/// case in [`FLEET_CASES`] has its newest run at its highest id, and
/// while that was true everywhere, deleting `rr2.ran_at DESC` from the
/// Postgres subquery — leaving it to answer `ORDER BY rr2.id DESC LIMIT
/// 1` — was caught by **0 of 5 cases**, because picking the highest id
/// and picking the newest run were the same pick. Measured
/// 2026-12-17 and fixed here; with the ids reversed it is 1 of 5, and
/// this case is the 1.
///
/// Step 75 found the same class of error in [`TIED_ACROSS_CHECKS`],
/// where the names and the ids coincided, and found it the same way:
/// by sabotaging rather than by reading. Two instances in two
/// consecutive steps of one target is enough to name the shape — **a
/// fixture whose two orders agree cannot tell which of them a query
/// used**, and the agreement is what a hand-written table does by
/// default, because a reader writes rows in the order they think about
/// them.
#[rustfmt::skip]
const ONE_NAME_IN_TWO_NETWORKS_M: &[Machine] = &[
    Machine { id: ID_BAND + 71, name: "fr4_shared", deployed: Some("2026-09-27 11:00:00") },
    Machine { id: ID_BAND + 72, name: "fr4_shared", deployed: Some("2026-09-27 11:00:00") },
];
#[rustfmt::skip]
const ONE_NAME_IN_TWO_NETWORKS_R: &[Run] = &[
    // The newer run at the LOWER id, which is the only place in this
    // table where those two orders disagree. See the doc comment's last
    // paragraph: with them agreeing everywhere, the subquery's
    // `rr2.ran_at DESC` was caught by nothing.
    Run { id: ID_BAND + 71, machine: "fr4_shared", ran_at: "2026-10-12 09:00:00", status: "ok"    },
    Run { id: ID_BAND + 72, machine: "fr4_shared", ran_at: "2026-10-11 09:00:00", status: "drift" },
];

/// Five machines with one run each, no tie anywhere, and a run whose
/// machine does not exist.
///
/// The control, for *the contract can be blind to a refusal*: a
/// comparison built only from inputs the guard must reject cannot tell a
/// working guard from a broken comparison. It carries two more jobs
/// because they fit nowhere else.
///
/// **The collation on `fleet_machines.machine_name`.** The outer
/// `ORDER BY fm.machine_name` is the only ordering this function has,
/// and the subset declares the column `text COLLATE "C"` to make
/// Postgres sort it the way SQLite's `TEXT` does. The five names differ
/// in one character — `-` (0x2D), `0` (0x30), `A` (0x41), `_` (0x5F),
/// `a` (0x61) — so a byte collation orders them `fr5-b fr50b fr5Ab
/// fr5_b fr5ab` and a locale one would fold the case and weaken the
/// punctuation. It is a second declaration from the one
/// [`TIED_ACROSS_CHECKS`] covers, on a different column of a different
/// table, so it is coverage rather than a repeat.
///
/// **The ids and the deploy timestamps both run opposite to the byte
/// order**, which is step 75's correction applied before the fact rather
/// than after it: written in byte order with ascending ids the two
/// orders coincide and the case cannot tell a collation from a scan
/// order. Here `fr5ab` is the lowest id and the oldest deploy and must
/// come **last**.
///
/// **The orphan run.** `fr5_orphan` has a `reconcile_runs` row and no
/// `fleet_machines` row, so it must not appear at all — the join is left
/// in one direction only. This is the one shape in this half that the
/// live data does have: 7 distinct names in `reconcile_runs` against 6
/// in `fleet_machines`, so exactly one live name is already an orphan
/// and the sweep does compare it. Kept anyway, because a control whose
/// every row is unexercised live is a control that stops meaning
/// anything the day the live table changes.
///
/// # What the collation half of this case does and does not catch
///
/// Measured 2026-12-17, and it is two failures rather than one, because
/// the collated column is joined where [`TIED_ACROSS_CHECKS`]'s is not:
///
/// * **Both `machine_name`s moved to `en-US-x-icu`** reorders this case
///   and only this case, 1 of 5 — ICU folds the case and weakens the
///   punctuation, so the five names go to `fr5_b fr5-b fr50b fr5ab
///   fr5Ab` while SQLite's `TEXT` keeps byte order.
/// * **One moved and not the other** and the query stops planning:
///   `ERROR: could not determine which collation to use for string
///   hashing`, because `rr.machine_name = fm.machine_name` needs one
///   collation and finds two. The arms do not disagree, the Postgres
///   arm fails — which is still a red test, and is worth naming because
///   the two declarations sit sixteen lines apart in
///   `001_read_subset.sql`, in two separate `CREATE TABLE`s, and
///   nothing else in this tree says they must agree.
///
/// What stays uncatchable is the clause's **absence**, for step 75's
/// measured reason: `pg_database.datcollate` for the scratch database
/// is `C`, so a column with no explicit collation takes a default that
/// is the same thing.
#[rustfmt::skip]
const NO_TIE_AND_AN_ORPHAN_M: &[Machine] = &[
    // Ascending id, descending in byte order: 'a' > '_' > 'A' > '0' > '-'.
    Machine { id: ID_BAND + 81, name: "fr5ab", deployed: Some("2026-09-21 11:00:00") },
    Machine { id: ID_BAND + 82, name: "fr5_b", deployed: Some("2026-09-22 11:00:00") },
    Machine { id: ID_BAND + 83, name: "fr5Ab", deployed: Some("2026-09-23 11:00:00") },
    Machine { id: ID_BAND + 84, name: "fr50b", deployed: Some("2026-09-24 11:00:00") },
    Machine { id: ID_BAND + 85, name: "fr5-b", deployed: Some("2026-09-25 11:00:00") },
];
#[rustfmt::skip]
const NO_TIE_AND_AN_ORPHAN_R: &[Run] = &[
    Run { id: ID_BAND + 81, machine: "fr5ab",      ran_at: "2026-10-01 09:00:00", status: "ok"          },
    Run { id: ID_BAND + 82, machine: "fr5_b",      ran_at: "2026-10-02 09:00:00", status: "drift"       },
    Run { id: ID_BAND + 83, machine: "fr5Ab",      ran_at: "2026-10-03 09:00:00", status: "unreachable" },
    Run { id: ID_BAND + 84, machine: "fr50b",      ran_at: "2026-10-04 09:00:00", status: "error"       },
    Run { id: ID_BAND + 85, machine: "fr5-b",      ran_at: "2026-10-05 09:00:00", status: "ok"          },
    // No fleet_machines row: must not appear in either arm's answer.
    Run { id: ID_BAND + 89, machine: "fr5_orphan", ran_at: "2026-10-09 09:00:00", status: "drift"       },
];

/// The five `fleet_reconciles` comparisons.
const FLEET_CASES: &[FleetCase] = &[
    FleetCase {
        name: "tie-at-the-newest-reconcile",
        machines: TIE_AT_THE_NEWEST_RECONCILE_M,
        runs: TIE_AT_THE_NEWEST_RECONCILE_R,
        expect: &[(
            "fr1_tied",
            "2026-09-30 11:00:00",
            "2026-10-18 09:00:00",
            "ok",
        )],
    },
    FleetCase {
        name: "the-winner-stored-first",
        machines: THE_WINNER_STORED_FIRST_M,
        runs: THE_WINNER_STORED_FIRST_R,
        expect: &[(
            "fr2_first",
            "2026-09-30 11:00:00",
            "2026-10-18 09:00:00",
            "ok",
        )],
    },
    FleetCase {
        name: "never-reconciled",
        machines: NEVER_RECONCILED_M,
        runs: NEVER_RECONCILED_R,
        expect: &[
            ("fr3_deployed", "2026-09-28 11:00:00", "<null>", "<null>"),
            ("fr3_never", "<null>", "<null>", "<null>"),
        ],
    },
    FleetCase {
        name: "one-name-in-two-networks",
        machines: ONE_NAME_IN_TWO_NETWORKS_M,
        runs: ONE_NAME_IN_TWO_NETWORKS_R,
        expect: &[(
            "fr4_shared",
            "2026-09-27 11:00:00",
            "2026-10-12 09:00:00",
            "ok",
        )],
    },
    FleetCase {
        name: "no-tie-and-an-orphan-run",
        machines: NO_TIE_AND_AN_ORPHAN_M,
        runs: NO_TIE_AND_AN_ORPHAN_R,
        expect: &[
            ("fr5-b", "2026-09-25 11:00:00", "2026-10-05 09:00:00", "ok"),
            (
                "fr50b",
                "2026-09-24 11:00:00",
                "2026-10-04 09:00:00",
                "error",
            ),
            (
                "fr5Ab",
                "2026-09-23 11:00:00",
                "2026-10-03 09:00:00",
                "unreachable",
            ),
            (
                "fr5_b",
                "2026-09-22 11:00:00",
                "2026-10-02 09:00:00",
                "drift",
            ),
            ("fr5ab", "2026-09-21 11:00:00", "2026-10-01 09:00:00", "ok"),
        ],
    },
];

/// A fixture string as a SQL literal, or `NULL`.
///
/// The SQLite arm interpolates where the Postgres arm binds, for
/// [`sqlite_arm`]'s reason — `execute_batch` preserves insert order as
/// one statement list and takes no bindings — so a `None` has to become
/// the bare keyword rather than an empty quoted string. Getting that
/// wrong would turn [`NEVER_RECONCILED_M`]'s stored NULL into `''`, which
/// is a value the Postgres arm would then disagree with, so the one
/// place it is spelled is here.
fn literal(value: Option<&str>) -> String {
    match value {
        Some(v) => format!("'{v}'"),
        None => "NULL".to_string(),
    }
}

/// One fleet case's rows in an in-memory SQLite database.
fn fleet_sqlite_arm(case: &FleetCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(FLEET_SCHEMA)
        .expect("the generated fleet schema");
    // [`sqlite_arm`]'s assertion, over this case's fields: an
    // interpolated quote is a malformed statement rather than an error.
    for field in case
        .machines
        .iter()
        .flat_map(|m| [Some(m.name), m.deployed])
        .flatten()
        .chain(
            case.runs
                .iter()
                .flat_map(|r| [r.machine, r.ran_at, r.status]),
        )
    {
        assert!(
            !field.contains('\''),
            "{}: `{field}` holds a quote, which this arm interpolates rather \
             than binds; quote it on both sides or bind it on both",
            case.name
        );
    }
    for m in case.machines {
        store
            .execute_batch(&format!(
                "INSERT INTO fleet_machines (id, machine_name, last_deployed_at) \
                 VALUES ({}, '{}', {});",
                m.id,
                m.name,
                literal(m.deployed)
            ))
            .unwrap_or_else(|e| panic!("{}: inserting machine {}: {e:?}", case.name, m.id));
    }
    for r in case.runs {
        store
            .execute_batch(&format!(
                "INSERT INTO reconcile_runs (id, machine_name, ran_at, status) \
                 VALUES ({}, '{}', '{}', '{}');",
                r.id, r.machine, r.ran_at, r.status
            ))
            .unwrap_or_else(|e| panic!("{}: inserting run {}: {e:?}", case.name, r.id));
    }
    assert_eq!(
        store.dialect(),
        Dialect::Sqlite,
        "the SQLite side of this comparison is not SQLite"
    );
    store
}

/// One fleet case's rows in the scratch Postgres, the band cleared
/// first.
///
/// [`postgres_arm`]'s cross-read rule: written through `PgWriter`, read
/// back through `PgStore`. The clear is in dependency order only by
/// accident — the subset declares no foreign key between these two
/// tables, because a mirror of a live row whose parent was deleted has
/// to be copyable — so the order below is for a reader rather than for
/// the engine.
fn fleet_postgres_arm(case: &FleetCase, url: &str) -> PgStore {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    {
        let mut tx = writer.transaction().unwrap();
        tx.execute("DELETE FROM reconcile_runs WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        tx.execute("DELETE FROM fleet_machines WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        for m in case.machines {
            tx.execute(
                "INSERT INTO fleet_machines (id, machine_name, last_deployed_at) \
                 VALUES ($1, $2, $3)",
                &[&m.id, &m.name, &m.deployed],
            )
            .unwrap_or_else(|e| panic!("{}: inserting machine {}: {e:?}", case.name, m.id));
        }
        for r in case.runs {
            tx.execute(
                "INSERT INTO reconcile_runs (id, machine_name, ran_at, status) \
                 VALUES ($1, $2, $3, $4)",
                &[&r.id, &r.machine, &r.ran_at, &r.status],
            )
            .unwrap_or_else(|e| panic!("{}: inserting run {}: {e:?}", case.name, r.id));
        }
        tx.commit().unwrap();
    }
    let store = PgStore::connect(url).expect("read the scratch database");
    assert_eq!(
        store.dialect(),
        Dialect::Postgres,
        "the Postgres side of this comparison is not Postgres; {} points at the \
         wrong engine and this target would be comparing SQLite with itself",
        templedb_db::WRITE_URL_ENV
    );
    // [`postgres_arm`]'s premise, which matters more here: a stray row
    // in *either* table is an extra output row or an extra join row, and
    // the second kind would change an aggregate rather than add a line.
    for table in ["fleet_machines", "reconcile_runs"] {
        let extra: i64 = store
            .query(
                &format!("SELECT COUNT(*) FROM {table} WHERE id < ?1"),
                &[templedb_db::Value::from(ID_BAND)],
            )
            .unwrap()[0]
            .get_i64(0)
            .unwrap();
        assert_eq!(
            extra, 0,
            "the scratch `{table}` holds {extra} row(s) below id {ID_BAND}. \
             Nothing in this tree writes them — `mirror` targets the parity \
             database, not this one — so clear them before reading this \
             target's result"
        );
    }
    store
}

/// `(machine_name, last_deployed_at, last_run, last_status)` per line.
fn rendered_fleet(rows: &[MachineReconcile]) -> String {
    rows.iter()
        .map(|r| {
            format!(
                "{} | {} | {} | {}\n",
                r.machine_name,
                r.last_deployed_at.as_deref().unwrap_or("<null>"),
                r.last_run.as_deref().unwrap_or("<null>"),
                r.last_status.as_deref().unwrap_or("<null>")
            )
        })
        .collect()
}

/// The same rendering, from a fleet case's hand-written expectation.
fn rendered_fleet_expectation(case: &FleetCase) -> String {
    case.expect
        .iter()
        .map(|(name, deployed, run, status)| format!("{name} | {deployed} | {run} | {status}\n"))
        .collect()
}

/// Both fleet arms, over the same rows.
fn both_fleet_arms(case: &FleetCase, url: &str) -> (String, String) {
    let sqlite = fleet_sqlite_arm(case);
    let postgres = fleet_postgres_arm(case, url);
    (
        rendered_fleet(&fleet_reconciles(&sqlite).expect("the SQLite arm")),
        rendered_fleet(&fleet_reconciles(&postgres).expect("the Postgres arm")),
    )
}

/// Clear both bands, so the next run and the next target start clean.
fn fleet_teardown(url: &str) {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    let mut tx = writer.transaction().unwrap();
    tx.execute("DELETE FROM reconcile_runs WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.execute("DELETE FROM fleet_machines WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.commit().unwrap();
}

/// The two `fleet_reconciles` arms answer every generated case
/// identically.
///
/// The claim `sweep-pg`'s `fleet` pane cannot make, for the three
/// zero-exposure properties counted at the head of this section.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn the_two_fleet_arms_agree_on_every_generated_case() {
    let url = scratch_url();
    let mut differ = Vec::new();
    let mut compared = 0usize;
    for case in FLEET_CASES {
        let (sqlite, postgres) = both_fleet_arms(case, &url);
        compared += 1;
        if sqlite != postgres {
            differ.push(format!(
                "case {}\n--- sqlite ---\n{sqlite}--- postgres ---\n{postgres}",
                case.name
            ));
        }
    }
    fleet_teardown(&url);
    assert!(
        differ.is_empty(),
        "{} of {} cases: the two dialect arms of `fleet_reconciles` disagree.\n\n{}",
        differ.len(),
        compared,
        differ.join("\n")
    );
    println!(
        "fleet: {compared} generated cases, {} machines and {} runs, both dialect arms identical",
        FLEET_CASES.iter().map(|c| c.machines.len()).sum::<usize>(),
        FLEET_CASES.iter().map(|c| c.runs.len()).sum::<usize>()
    );
    assert_eq!(
        compared,
        FLEET_CASES.len(),
        "the comparison ran {compared} times for {} cases",
        FLEET_CASES.len()
    );
}

/// Both fleet arms return the rows upstream's rules name.
///
/// The third opinion, for [`both_arms_return_the_row_upstreams_tie_break_names`]'s
/// reason: the comparison above stays green if both engines pick the
/// same wrong row, and this names which row each picked. Its authority
/// is the same and is no stronger — it is a reading of
/// `summary.rs`, and the reference for the SQLite arm being right is
/// `doctor_parity.rs`'s byte-diff against the shipping binary.
///
/// One expectation here is **not** a reading of upstream, and it is
/// named rather than buried: [`ONE_NAME_IN_TWO_NETWORKS_M`]'s
/// `last_deployed_at` is a value the two arms reach by different rules
/// that happen to agree on equal inputs. On unequal inputs they do not,
/// which is this target's section comment and `summary.rs`'s.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn both_fleet_arms_return_the_rows_upstreams_rules_name() {
    let url = scratch_url();
    let mut wrong = Vec::new();
    for case in FLEET_CASES {
        let want = rendered_fleet_expectation(case);
        let (sqlite, postgres) = both_fleet_arms(case, &url);
        for (arm, got) in [("sqlite", &sqlite), ("postgres", &postgres)] {
            if *got != want {
                wrong.push(format!(
                    "case {} on {arm}\n--- want ---\n{want}--- got ---\n{got}",
                    case.name
                ));
            }
        }
    }
    fleet_teardown(&url);
    assert!(
        wrong.is_empty(),
        "{} arm-cases did not return the rows `fleet_reconciles` names.\n\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

// --- the `membership` half: one set of ids, two ways ------------------
//
// `entities.rs`'s `membership` is the third dialect split in this
// library and the first outside `summary.rs`. It is also the only one
// whose two arms differ by **arithmetic** rather than by a spelling,
// which is why step 76 nominated it over `hygiene`'s `instr`/`strpos`:
//
//     arm       predicate                     next free placeholder
//     postgres  `col = ANY(?1::bigint[])`     2, always
//     sqlite    `col IN (?1,…,?width)`        width + 1
//
// `width` is `bucket_for(ids.len())` — the frontier padded up to one of
// seven bucket sizes so both engines' prepared-statement caches see a
// handful of query texts rather than one per BFS level size. The
// padding repeats an id already in the set, which `IN` and `= ANY`
// both treat as the same set.
//
// # Step 76's premise for nominating this, and why it is wrong
//
// That entry nominated `membership` on the grounds that "an off-by-one
// in its parameter numbering is the kind of thing a sweep over
// whole-table reads would never isolate". **Measured on 2026-12-17,
// that is false**, and saying so is this half's first finding.
//
// The worry was reasonable: `next_param` is what `collect_direction`
// numbers `--via`'s kinds from, and a padded id is a perfectly good
// value to find in an `IN` list, so a shifted index looks like it should
// render a different *predicate* rather than an error. Both engines
// reject it instead, because both validate the parameter vector against
// the placeholders the statement names — see `membership`'s doc comment
// for the two verbatim messages.
//
// And it is not only loud here. The realistic form of the bug —
// `ids.len() + 1` instead of `width + 1`, correct whenever nothing is
// padded — was built into the shipping binary and pointed at the live
// database, and the sweep's one `--via` row fails on it outright:
//
//     $ templedb-rs entity trace Machine/zMothership2 --depth 3 \
//           --direction both --via ran,installs --limit 3
//     Error: fetching relations: running: SELECT …: Wrong number of
//     parameters passed to query. Got 6, needed 5
//     exit 1
//
// That row pads 3 anchors into the bucket of 4, which is all it takes.
// So the gate already held the arithmetic, and this half does not close
// the gap step 76 said it would. What it does close is below, and it is
// smaller and differently shaped — stated here rather than buried,
// because a target whose stated justification is false is the failure
// this README calls *sabotage the guard AND recount the reason its
// comment gives*.
//
// # Live exposure, measured rather than assumed
//
// Step 76 closed by saying the measurement should be the first thing
// this step did rather than the last. It was, and it is the reason the
// case table below is shaped by `--via` width instead of by frontier
// width alone.
//
// `membership` was instrumented to print `(dialect, column, n, bucket)`
// on every call, built against the live SQLite, and driven through the
// ten sweep rows that reach it — 2026-12-17. **Ten and not eight**,
// recounted off the call graph on 2026-12-18 rather than carried over:
// three public functions reach `membership`, not one. `trace` and
// `shortest_path` call `fetch_frontier` directly and `explore` arrives
// through `fetch_edges`, so the rows are one `entity explore`, six
// `entity trace` and three `entity paths`. The other ten rows naming
// those three commands all stop at `lookup_entity` — a nonexistent or
// malformed address — which is what makes the split exactly ten and
// ten. The distinct `n` below is the evidence the `paths` rows were in
// the run: a depth-3 trace from one machine cannot reach 548 anchors,
// and exhausting a component is what `entity paths` does.
//
// Every distinct `n` it was called with, and the bucket each selects:
//
//     n        1  3  7 10 20 89 139 154 205 252 253 277 363 379 412 493 548
//     bucket   1  4 16 16 64 256 …                                      1024
//
// So **padding is heavily live-exposed** and `sweep-pg` compares the two
// arms at six of the seven buckets for free. There is exactly one
// `--via` row in the 113-invocation sweep —
//
//     entity trace Machine/zMothership2 --depth 3 --direction both \
//         --via ran,installs --limit 3
//
// — and on it the frontier is 1 anchor and then 3, on both
// `r.from_entity_id` and `r.to_entity_id`, so `next_param` takes the
// values 2 and 5 and nothing else. What the live corpus has never run:
//
//     property                                    live exposure
//     a padded bucket with `--via` empty          6 of 7 buckets
//     a padded bucket with `--via` non-empty      buckets 1 and 4 only
//     `--via` with one kind                       0 — the row has two
//     `--via` with three kinds                    0 — the row has two
//     `--via` naming a kind no edge carries       0
//     the bucket of 4,096                         0 — the walks peak
//                                                 at 548 anchors
//
// # What this half actually holds, after the sabotages
//
// Twelve sabotages, each applied alone against a saved copy and
// reverted before the next, 2026-12-17. The honest summary first:
// **every sabotage these six cases catch, the existing gate also
// catches on live data.** Two measurements, not an inference — the
// `--via` arithmetic above, and `bucket_for` padding to one bucket too
// low, which takes `entity trace Machine/zMothership2 --limit 500` from
// 652 output lines to 82.
//
// What is left is worth having and is smaller than the nomination
// claimed:
//
//  1. **`BUCKETS` itself**, which nothing else in this tree can hold.
//     Two sabotage rows are *green* — padding with the first id rather
//     than the last, and not padding at all — and that is a measurement
//     rather than a disappointment: it proves no comparison of answers
//     can tell one bucket from another, so the only possible guard is
//     [`every_case_selects_the_bucket_it_claims`], which reads
//     `bucket_for` directly.
//  2. **`--via` at one and three kinds, and a kind no edge carries.**
//     Never run anywhere else. Measured to be caught as errors rather
//     than as differences, so the coverage is real and the cases are
//     not individually load-bearing.
//  3. **A hermetic failure in half a second** instead of a 30-minute
//     gate over a 988 MB SQLite and a mirrored Postgres. Not a
//     correctness claim; it is why these cases are worth their cost
//     once written.
//
// # What this half does not hold, and the planner problem it does not have
//
// **The bucket of 4,096.** It needs 1,025 anchors at one level and the
// live walks peak at 548, so it is the one bucket with no live exposure
// at all — and it is not here either, because the arithmetic is the
// same arithmetic at a cost of 2,050 generated rows per case. What is
// specific to that bucket is a **silent truncation**, recorded with
// `membership`'s doc comment and not reachable from either call site:
// both chunk the frontier at `FRONTIER_CHUNK` before calling, so no
// case in any engine can get there.
//
// **Nothing about a query plan**, and unlike step 76's half that is a
// property rather than a limitation. `collect_direction` does the
// ordering and the per-anchor cap in Rust — see its own long comment —
// so the answer is not a function of which plan either engine picks.
// Step 76 had to report `pg: outer ORDER BY gone` as a *condition*
// because `HashAggregate` and `GroupAggregate` disagree about row
// order; there is no counterpart here, which is why the indexes the
// live tables carry are omitted from [`GRAPH_SCHEMA`] without the
// hedging [`SCHEMA`] needed. The scratch database has whatever
// `001_read_subset.sql` declares and it cannot matter.
//
// **A relation naming an entity that is not there.**
// `fetch_entity_details`'s comment calls that reachable in the live
// data, because SQLite does not enforce foreign keys unless
// `PRAGMA foreign_keys` is on and it is not. The Postgres subset
// declares `REFERENCES entities(id)` and enforces it, so a dangling
// edge is a row one engine accepts and the other rejects — which is
// [`SCHEMA`]'s rule about the `CHECK` applied to a constraint instead
// of a column. It cannot be part of an input both arms see, so the drop
// stays pinned by the in-crate SQLite tests and not here.
//
// **`Direction::Both`**, which runs `collect_direction` twice with two
// anchor columns. It is not a gap: the one live `--via` row above is
// `--direction both`, so the sweep already compares both columns with a
// non-empty `via` at buckets 1 and 4. Every case below is outbound, and
// the reason is that the inbound pass over a tree finds only the edge
// the walk arrived by, which the visited set then drops — so a `both`
// case here would cost two queries to compare the same answer.

/// The live `entities` and `relations` declarations, each cut to the
/// Postgres subset's six columns.
///
/// [`SCHEMA`]'s rule and the same source — `sqlite3 templedb.sqlite
/// '.schema'` with the comments dropped — so `schema_subset.rs`'s walk
/// finds a subset here too.
///
/// What was dropped, and the two that are more than housekeeping:
///
/// * `created_at`, `attributes_json` and `sync_scope` on `entities`,
///   `attributes_json` and `sync_scope` on `relations` — not mirrored,
///   and neither query reads them. `sync_scope`'s
///   `CHECK (sync_scope IN (…))` goes with its column.
/// * **Eight triggers**, five on the live `entities` and three on
///   `relations`, counted off `sqlite_master` on 2026-12-18 rather than
///   recalled. Named rather than silently omitted because this README's
///   standing advice is to dump a table's triggers before trusting a
///   generated copy of it — and the dump is what corrected both halves
///   of this bullet, which said *six* and said they were all alike.
///
///   **Seven of the eight** write `sync_entities` or `sync_relations`,
///   tables the Postgres subset does not mirror. Copying those would
///   need the two declared on the SQLite side only, which is exactly
///   the thing this target forbids: the arms would no longer be given
///   the same input. They cannot change an answer either, because
///   neither arm's query reads either table.
///
///   **The eighth is not like them**, and it is the one worth naming.
///   `trg_entities_archive_on_update` writes `observations_archive`,
///   which the subset *does* mirror and which `entities.rs` itself
///   reads in `observations` — so both halves of the reason above, not
///   mirrored and not read, fail for this one. The reason it cannot
///   matter here is a different one: it is
///   `AFTER UPDATE OF label, source_authority` and
///   these fixtures only ever `INSERT`. There is no `UPDATE` anywhere
///   in this file, on either arm, so the trigger has nothing to fire
///   on. A future case that updates either column would need it copied
///   to both sides.
/// * **The indexes.** Four on `relations`, three on `entities`. Omitted
///   for [`SCHEMA`]'s reason with the hedge removed — see the section
///   comment above on why no plan here can reach the answer.
///
/// `REFERENCES entities(id) ON DELETE CASCADE` is **kept**, which is
/// the opposite of [`FLEET_SCHEMA`]'s choice and for the opposite
/// reason: the subset declares it too, so keeping it is what makes the
/// two arms alike. rusqlite's `open_in_memory` enforces it where
/// CPython's `sqlite3` does not, so [`graph_sqlite_arm`] inserts
/// entities before relations — which it would do anyway.
const GRAPH_SCHEMA: &str = "\
CREATE TABLE entities (
    id               INTEGER PRIMARY KEY,
    kind             TEXT NOT NULL,
    external_ref     TEXT,
    source_authority TEXT NOT NULL,
    label            TEXT,
    observed_at      TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(kind, external_ref));
CREATE TABLE relations (
    id               INTEGER PRIMARY KEY,
    from_entity_id   INTEGER NOT NULL REFERENCES entities(id)
                       ON DELETE CASCADE,
    kind             TEXT NOT NULL,
    to_entity_id     INTEGER NOT NULL REFERENCES entities(id)
                       ON DELETE CASCADE,
    source_authority TEXT NOT NULL,
    observed_at      TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(from_entity_id, kind, to_entity_id));";

/// The relation kind every root-to-child edge carries.
///
/// One kind and not several, because it decides whether the walk
/// reaches a second level at all: `via` filters every hop, so a case
/// whose `via` omits this never produces a level-2 frontier and never
/// reads `next_param` at a wide bucket. Every case below that is about
/// the arithmetic names it.
const TRUNK_KIND: &str = "ran";

/// The kinds a child's one outbound edge takes, cycled by child index.
///
/// Three, so a `via` of one, two or three kinds each selects a
/// different and non-empty subset of the second level — which is what
/// makes a mis-numbered placeholder show up as *missing rows* rather
/// than as an error. `ran` is in the list deliberately: a `--via ran`
/// case has to reach level 2, and that cannot happen unless the trunk
/// kind and some branch kind coincide.
const BRANCH_KINDS: [&str; 3] = ["installs", "ran", "wants"];

/// A relation kind that exists in no generated row.
///
/// [`VIA_MATCHING_NOTHING`]'s second `via` element. It has to be a
/// kind, not a nonsense string, for the case to mean anything: the
/// failure it catches is a binding that shifts by one and makes the
/// *last padded id* arrive where a kind was expected, and an id
/// matches no `r.kind` on either engine. So this value's job is to be
/// a kind that also matches nothing, which makes "no level-2 rows" the
/// right answer for a reason the arithmetic cannot fake.
const ABSENT_KIND: &str = "no-such-relation-kind";

/// One `membership` comparison: a generated star, a walk over it, and
/// the bucket the walk's second level selects.
///
/// The graph is generated from `fanout` rather than listed row by row,
/// which is this target's first case table that does not spell its
/// input out. The reason is the subject: a case exists to put a chosen
/// number of anchors in one frontier, and 65 hand-written entities
/// would state that number in a way a reader has to count. The shape is
/// fixed and tiny — one root, `fanout` children on [`TRUNK_KIND`], one
/// grandchild per child on a [`BRANCH_KINDS`] kind — so what varies
/// between cases is exactly the two things under test.
struct GraphCase {
    /// What the case is for, as the failure message prints it.
    name: &'static str,
    /// Prefix for every `external_ref` this case writes, so a failure
    /// names the case without a lookup.
    slug: &'static str,
    /// Children of the root, which is the size of the level-2 frontier
    /// and therefore the thing that picks the bucket.
    fanout: usize,
    /// The bucket `fanout` selects, and the claim this field makes is
    /// checked rather than asserted in prose — see
    /// [`every_case_selects_the_bucket_it_claims`]. `next_param` on the
    /// SQLite arm is this plus one.
    bucket: usize,
    /// `--via`, verbatim. Empty means every kind.
    via: &'static [&'static str],
    /// How deep the walk goes. 2 for every case whose subject is the
    /// level-2 bucket, which is all of them but the control.
    depth: usize,
}

/// One anchor, no `via`: the control, and the only case that reads no
/// placeholder arithmetic at all.
///
/// Depth 2 over a single child, so the level-2 frontier is 1 anchor and
/// the bucket is 1 — the narrowest the function has. With `via` empty
/// the `via_clause` is the empty string and `next_param` is computed
/// and discarded, which is the state 112 of the sweep's 113
/// invocations are in.
const ONE_ANCHOR_NO_VIA: GraphCase = GraphCase {
    name: "one-anchor-and-no-via",
    slug: "mp1",
    fanout: 1,
    bucket: 1,
    via: &[],
    depth: 2,
};

/// Four anchors into the bucket of four: no padding, two `via` kinds.
///
/// The shape closest to the live sweep row, kept as the control for the
/// ones below it rather than for its own sake — 3 anchors into the
/// bucket of 4 is what the live row does, and 4 is the same bucket with
/// the padding removed. So this case and the next differ only in
/// whether `width` exceeds `ids.len()`, which is the cheapest available
/// test of the claim that padding is a no-op.
const BUCKET_4_EXACT: GraphCase = GraphCase {
    name: "bucket-4-exactly-and-two-via-kinds",
    slug: "mp2",
    fanout: 4,
    bucket: 4,
    via: &[TRUNK_KIND, "installs"],
    depth: 2,
};

/// Five anchors padded to sixteen, two `via` kinds.
///
/// **The first case in this file the live data cannot produce.** The
/// sweep's one `--via` row reaches the bucket of 4 and stops, so
/// `next_param` has never been 17 in a cross-backend comparison. Eleven
/// of the sixteen placeholders repeat the fifth child's id, and the two
/// kinds are numbered from 17.
const BUCKET_16_PADDED: GraphCase = GraphCase {
    name: "bucket-16-padded-and-two-via-kinds",
    slug: "mp3",
    fanout: 5,
    bucket: 16,
    via: &[TRUNK_KIND, "installs"],
    depth: 2,
};

/// Seventeen anchors padded to sixty-four, and a `via` of **one** kind.
///
/// Two gaps at once, and they are separable: the bucket, and a `via`
/// width the live row does not have. One kind is the narrower of the
/// two mis-numbering failures — with `next_param` one too low the
/// single kind is replaced by a padded id and the level-2 answer
/// empties completely, where two kinds lose one and keep one.
///
/// The kind is [`TRUNK_KIND`], which is also a [`BRANCH_KINDS`] entry,
/// and that coincidence is what lets a one-kind `via` reach level 2 at
/// all. A third of the children carry it, so the expected answer is 17
/// level-1 rows and 6 level-2 rows rather than 17 and 17 — a case whose
/// `via` selected everything could not tell a lost kind from a kept
/// one.
const BUCKET_64_ONE_VIA_KIND: GraphCase = GraphCase {
    name: "bucket-64-padded-and-one-via-kind",
    slug: "mp4",
    fanout: 17,
    bucket: 64,
    via: &[TRUNK_KIND],
    depth: 2,
};

/// Sixty-five anchors padded to two hundred and fifty-six, and a `via`
/// of **three** kinds.
///
/// The widest bucket here and the widest `via`. 191 of the 256
/// placeholders are padding, and the three kinds are numbered 257, 258
/// and 259 — so this case is the one where a wrong `next_param` points
/// deepest into the padded run. Three kinds rather than two for the
/// same reason the one-kind case exists: the live row has exactly two
/// and a `via` length is an index the arithmetic uses.
///
/// Every [`BRANCH_KINDS`] entry is named, so `via` selects the whole
/// second level and this case cannot distinguish a lost kind. That is
/// deliberate and is why it is not the only wide case: what it is for
/// is the *index*, and a `via` that selects everything still fails
/// loudly when a padded id arrives in place of a kind, because then one
/// of the three real kinds is pushed off the end of the list.
const BUCKET_256_THREE_VIA_KINDS: GraphCase = GraphCase {
    name: "bucket-256-padded-and-three-via-kinds",
    slug: "mp5",
    fanout: 65,
    bucket: 256,
    via: &[TRUNK_KIND, "installs", "wants"],
    depth: 2,
};

/// A `via` whose second kind matches nothing.
///
/// Five anchors into the bucket of 16, as [`BUCKET_16_PADDED`], with
/// `installs` replaced by [`ABSENT_KIND`]. The level-2 answer is
/// therefore only the children whose branch kind is [`TRUNK_KIND`], and
/// the second placeholder is bound to a value no row carries.
///
/// What it adds over the cases above is the direction of the failure.
/// Those catch a binding that loses a kind; this catches one that
/// *gains* rows — a predicate rendered as `r.kind IN (?17)` with the
/// second element dropped selects more here, not less, because the
/// absent kind was doing the restricting.
const VIA_MATCHING_NOTHING: GraphCase = GraphCase {
    name: "a-via-kind-no-edge-carries",
    slug: "mp6",
    fanout: 5,
    bucket: 16,
    via: &[TRUNK_KIND, ABSENT_KIND],
    depth: 2,
};

const GRAPH_CASES: &[GraphCase] = &[
    ONE_ANCHOR_NO_VIA,
    BUCKET_4_EXACT,
    BUCKET_16_PADDED,
    BUCKET_64_ONE_VIA_KIND,
    BUCKET_256_THREE_VIA_KINDS,
    VIA_MATCHING_NOTHING,
];

/// Far above any case's fan-out, so the per-anchor cap never cuts.
///
/// `trace` takes the cap as a plain `i64` rather than an `Option`, so
/// "no cap" has to be spelled as a number. 10,000 against a widest
/// fan-out of 65 — and the comparison includes `Traced::truncated`, so
/// a cut that did happen would be a difference rather than a silence.
const NO_CAP: i64 = 10_000;

/// `(id, kind, external_ref, label)` for every entity one case writes.
///
/// Ids are laid out in three bands inside [`ID_BAND`] so a failing
/// insert names the row's role: the root, then the children, then the
/// grandchildren.
fn graph_nodes(case: &GraphCase) -> Vec<(i64, &'static str, String)> {
    let mut rows = vec![(ID_BAND + 1, "Machine", format!("{}-root", case.slug))];
    for i in 0..case.fanout {
        rows.push((
            ID_BAND + 100 + i as i64,
            "Deployment",
            format!("{}-c{i:04}", case.slug),
        ));
    }
    for i in 0..case.fanout {
        rows.push((
            ID_BAND + 1000 + i as i64,
            "StorePath",
            format!("{}-g{i:04}", case.slug),
        ));
    }
    rows
}

/// `(id, from, kind, to)` for every relation one case writes.
///
/// The trunk edges first and the branch edges second, which is insert
/// order and which nothing depends on — `collect_direction` sorts in
/// Rust. Said rather than left implicit because step 76's two findings
/// were both fixtures whose orders agreed, and this is the order that
/// cannot matter here.
fn graph_rels(case: &GraphCase) -> Vec<(i64, i64, &'static str, i64)> {
    let mut rows = Vec::new();
    for i in 0..case.fanout {
        rows.push((
            ID_BAND + 100 + i as i64,
            ID_BAND + 1,
            TRUNK_KIND,
            ID_BAND + 100 + i as i64,
        ));
    }
    for i in 0..case.fanout {
        rows.push((
            ID_BAND + 1000 + i as i64,
            ID_BAND + 100 + i as i64,
            BRANCH_KINDS[i % BRANCH_KINDS.len()],
            ID_BAND + 1000 + i as i64,
        ));
    }
    rows
}

/// One case's graph in an in-memory SQLite database.
///
/// Two `execute_batch` calls rather than [`sqlite_arm`]'s one per row,
/// because the widest case writes 131 entities and 130 relations and a
/// per-row loop there is 261 statements to save an error message. The
/// quote premise is asserted exactly as that arm asserts it — every
/// `external_ref` here is generated from a slug and an index, so the
/// assertion is checking the slug.
fn graph_sqlite_arm(case: &GraphCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(GRAPH_SCHEMA)
        .expect("the generated schema");
    let mut batch = String::new();
    for (id, kind, ext) in graph_nodes(case) {
        assert!(
            !ext.contains('\''),
            "{}: `{ext}` holds a quote, which this arm interpolates rather than binds",
            case.name
        );
        batch.push_str(&format!(
            "INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) \
             VALUES ({id}, '{kind}', '{ext}', 'templedb', NULL, '2026-10-01 00:00:00');\n"
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting entities: {e:?}", case.name));
    let mut batch = String::new();
    for (id, from, kind, to) in graph_rels(case) {
        batch.push_str(&format!(
            "INSERT INTO relations (id, from_entity_id, kind, to_entity_id, source_authority, \
             observed_at) VALUES ({id}, {from}, '{kind}', {to}, 'templedb', \
             '2026-10-01 00:00:00');\n"
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting relations: {e:?}", case.name));
    assert_eq!(
        store.dialect(),
        Dialect::Sqlite,
        "the SQLite side of this comparison is not SQLite"
    );
    store
}

/// One case's graph in the scratch Postgres, both bands cleared first.
///
/// [`postgres_arm`]'s cross-read rule unchanged: written through
/// `PgWriter`, read back through `PgStore`. Relations are deleted
/// before entities and inserted after them, which the subset's
/// `REFERENCES` requires in both directions.
fn graph_postgres_arm(case: &GraphCase, url: &str) -> PgStore {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    {
        let mut tx = writer.transaction().unwrap();
        tx.execute("DELETE FROM relations WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        tx.execute("DELETE FROM entities WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        for (id, kind, ext) in graph_nodes(case) {
            tx.execute(
                "INSERT INTO entities (id, kind, external_ref, source_authority, label, \
                 observed_at) VALUES ($1, $2, $3, 'templedb', NULL, '2026-10-01 00:00:00')",
                &[&id, &kind, &ext],
            )
            .unwrap_or_else(|e| panic!("{}: inserting entity {id}: {e:?}", case.name));
        }
        for (id, from, kind, to) in graph_rels(case) {
            tx.execute(
                "INSERT INTO relations (id, from_entity_id, kind, to_entity_id, \
                 source_authority, observed_at) \
                 VALUES ($1, $2, $3, $4, 'templedb', '2026-10-01 00:00:00')",
                &[&id, &from, &kind, &to],
            )
            .unwrap_or_else(|e| panic!("{}: inserting relation {id}: {e:?}", case.name));
        }
        tx.commit().unwrap();
    }
    let store = PgStore::connect(url).expect("read the scratch database");
    assert_eq!(
        store.dialect(),
        Dialect::Postgres,
        "the Postgres side of this comparison is not Postgres; {} points at the wrong engine",
        templedb_db::WRITE_URL_ENV
    );
    // [`postgres_arm`]'s premise, and here it is load-bearing for a
    // second reason: the walk starts by resolving `slug-root` through
    // `UNIQUE(kind, external_ref)`, so a leftover row under one of this
    // target's own refs would make the insert fail rather than the
    // answer drift. Both tables are checked because a relation below the
    // band pointing into it would add edges to a generated node.
    for table in ["entities", "relations"] {
        let extra: i64 = store
            .query(
                &format!("SELECT COUNT(*) FROM {table} WHERE id < ?1"),
                &[templedb_db::Value::from(ID_BAND)],
            )
            .unwrap()[0]
            .get_i64(0)
            .unwrap();
        assert_eq!(
            extra, 0,
            "the scratch `{table}` holds {extra} row(s) below id {ID_BAND}. Nothing in this \
             tree writes them — `mirror` targets the parity database, not this one — so clear \
             them before reading this target's result"
        );
    }
    store
}

/// `depth | relation kind | peer address` per hit, then the truncation
/// flag.
///
/// The flag is in the comparison rather than beside it because
/// `fetch_frontier` returns it from the same loop that applies the
/// predicate, so an arm that silently dropped anchors could otherwise
/// agree on a shorter list.
fn rendered_graph(walk: &Traced) -> String {
    let mut out: String = walk
        .hits
        .iter()
        .map(|h| {
            format!(
                "{} | {} | {}\n",
                h.depth,
                h.edge.relkind,
                h.edge.peer_address()
            )
        })
        .collect();
    out.push_str(if walk.truncated {
        "truncated\n"
    } else {
        "complete\n"
    });
    out
}

/// The same rendering, from the specification rather than from either
/// engine.
///
/// Not a second walk and not a reading of the SQL: it is the sentence
/// `membership`'s doc comment makes — *the predicate selects exactly
/// the anchors it was given, and `via` restricts `r.kind`* — applied to
/// the case's own declaration. Emission order comes from `trace`, which
/// walks the frontier in its own order and sorts each anchor's edges by
/// `(relkind, peer_kind, peer_ref)` in Rust: every trunk edge shares
/// the first two keys, so level 1 is `external_ref` order, and each
/// child has one branch edge, so level 2 inherits it.
///
/// Its standing is [`Case::expect`]'s and no stronger — a third opinion
/// that makes a both-arms-wrong failure say *which anchors were
/// selected* instead of only "they agree". The authority for the walk
/// itself is the sweep's ten entity rows against Python — the ten that
/// reach `membership`, counted in the section comment above.
fn rendered_graph_expectation(case: &GraphCase) -> String {
    let passes = |kind: &str| case.via.is_empty() || case.via.contains(&kind);
    let mut out = String::new();
    // `via` filters every hop, so a `via` without the trunk kind stops
    // the walk at the root and the level-2 bucket is never reached. No
    // case below is in that state; the branch is here because a future
    // one that was would otherwise get an expectation listing rows the
    // walk cannot emit.
    if passes(TRUNK_KIND) {
        for i in 0..case.fanout {
            out.push_str(&format!(
                "1 | {TRUNK_KIND} | Deployment/{}-c{i:04}\n",
                case.slug
            ));
        }
        if case.depth >= 2 {
            for i in 0..case.fanout {
                let kind = BRANCH_KINDS[i % BRANCH_KINDS.len()];
                if passes(kind) {
                    out.push_str(&format!("2 | {kind} | StorePath/{}-g{i:04}\n", case.slug));
                }
            }
        }
    }
    out.push_str("complete\n");
    out
}

/// Both arms, over the same generated graph.
fn both_graph_arms(case: &GraphCase, url: &str) -> (String, String) {
    let via: Vec<String> = case.via.iter().map(|k| k.to_string()).collect();
    let walk = |store: &dyn Store, arm: &str| {
        rendered_graph(
            &trace(
                store,
                "Machine",
                &format!("{}-root", case.slug),
                case.depth,
                Direction::Out,
                &via,
                NO_CAP,
            )
            .unwrap_or_else(|e| panic!("{}: the {arm} arm: {e:?}", case.name)),
        )
    };
    let sqlite = graph_sqlite_arm(case);
    let postgres = graph_postgres_arm(case, url);
    (walk(&sqlite, "SQLite"), walk(&postgres, "Postgres"))
}

/// Clear both bands, so the next run and the next target start clean.
fn graph_teardown(url: &str) {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    let mut tx = writer.transaction().unwrap();
    tx.execute("DELETE FROM relations WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.execute("DELETE FROM entities WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.commit().unwrap();
}

/// The two arms answer every generated walk identically.
///
/// The cross-backend claim for `membership`, and the one `sweep-pg`
/// makes only at buckets 1 and 4.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn the_two_graph_arms_agree_on_every_generated_case() {
    let url = scratch_url();
    let mut differ = Vec::new();
    let mut compared = 0usize;
    for case in GRAPH_CASES {
        let (sqlite, postgres) = both_graph_arms(case, &url);
        compared += 1;
        if sqlite != postgres {
            differ.push(format!(
                "case {}\n--- sqlite ---\n{sqlite}--- postgres ---\n{postgres}",
                case.name
            ));
        }
    }
    graph_teardown(&url);
    assert!(
        differ.is_empty(),
        "{} of {} cases: the two dialect arms of `membership` disagree.\n\n{}",
        differ.len(),
        compared,
        differ.join("\n")
    );
    // The buckets print as the distinct set rather than one per case,
    // because two cases share a width on purpose and a repeated numeral
    // would read as a mistake rather than as a second `via` over the
    // same bucket.
    let mut buckets: Vec<usize> = GRAPH_CASES.iter().map(|c| c.bucket).collect();
    buckets.sort_unstable();
    buckets.dedup();
    println!(
        "graph: {compared} generated cases, {} entities and {} relations, buckets {}, \
         both dialect arms identical",
        GRAPH_CASES
            .iter()
            .map(|c| graph_nodes(c).len())
            .sum::<usize>(),
        GRAPH_CASES
            .iter()
            .map(|c| graph_rels(c).len())
            .sum::<usize>(),
        buckets
            .iter()
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join("/")
    );
    assert_eq!(
        compared,
        GRAPH_CASES.len(),
        "the comparison ran {compared} times for {} cases",
        GRAPH_CASES.len()
    );
}

/// Both arms select the anchors `membership` names.
///
/// [`both_arms_return_the_row_upstreams_tie_break_names`]'s reason: the
/// comparison above stays green if both engines answer the same wrong
/// thing, and a padding bug is exactly the shape that would do it —
/// both arms pad from one `bucket_for`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn both_graph_arms_select_the_anchors_membership_names() {
    let url = scratch_url();
    let mut wrong = Vec::new();
    for case in GRAPH_CASES {
        let want = rendered_graph_expectation(case);
        let (sqlite, postgres) = both_graph_arms(case, &url);
        for (arm, got) in [("sqlite", &sqlite), ("postgres", &postgres)] {
            if *got != want {
                wrong.push(format!(
                    "case {} on {arm}\n--- want ---\n{want}--- got ---\n{got}",
                    case.name
                ));
            }
        }
    }
    graph_teardown(&url);
    assert!(
        wrong.is_empty(),
        "{} arm-cases did not select the anchors `membership` names.\n\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Every case selects the bucket its table entry claims.
///
/// The one guard here that is not a comparison, and it exists because
/// [`GraphCase::bucket`] is otherwise prose. Padding is a semantic
/// no-op, so widening or narrowing [`templedb_db::BUCKETS`] changes no
/// answer and no case above would notice — five cases would quietly
/// become one case run five times, and the table would still say
/// `1/4/16/64/256`. Nothing but the function itself can check that, so
/// the function is public; see its doc comment.
///
/// *An anchor with no claim* is this README's name for the failure this
/// avoids: a numeral in a table nothing reads.
#[test]
fn every_case_selects_the_bucket_it_claims() {
    for case in GRAPH_CASES {
        assert_eq!(
            bucket_for(case.fanout),
            case.bucket,
            "{}: a fan-out of {} selects the bucket of {}, not the {} this table claims",
            case.name,
            case.fanout,
            bucket_for(case.fanout),
            case.bucket
        );
    }
    // The premise the table cannot state about itself: the cases have
    // to reach *different* buckets, or the five wide ones are one case
    // written five times. Five distinct values over six cases, because
    // `a-via-kind-no-edge-carries` shares `bucket-16-padded`'s width on
    // purpose — it varies the `via` and holds the bucket fixed.
    let mut buckets: Vec<usize> = GRAPH_CASES.iter().map(|c| c.bucket).collect();
    buckets.sort_unstable();
    buckets.dedup();
    assert_eq!(
        buckets,
        vec![1, 4, 16, 64, 256],
        "the case table no longer covers the buckets its section comment claims"
    );
    // And that the padding is really padding in the cases that say so:
    // `fanout == bucket` is the unpadded control and everything above
    // it must exceed its own fan-out.
    assert_eq!(
        GRAPH_CASES.iter().filter(|c| c.bucket == c.fanout).count(),
        2,
        "the unpadded cases are `one-anchor-and-no-via` and \
         `bucket-4-exactly-and-two-via-kinds`, and nothing else"
    );
}

// --- `search_content`'s term escaping and prefilter column ------------
//
// The fourth case table, and the first whose two arms are deliberately
// **not** given the same bytes.
//
// Every table above it rests on one premise: declare the input once,
// render it into two engines, and any disagreement is the two query texts
// disagreeing. Here that premise is the thing under test and cannot hold.
// `mirror` does not copy `content_text` verbatim — it writes
// `pgtext::escape` of it, because Postgres `text` cannot carry U+0000 —
// so the Postgres corpus really is different bytes from the SQLite one,
// in production and therefore here. `search.rs` answers that by escaping
// the *term* on the Postgres arm and not on the SQLite arm, and the
// question is whether the two transforms compose back to the same answer.
//
// So the fixture reproduces `mirror`'s transform by calling the function
// `mirror` calls, and [`SEARCH_SCHEMA`] is declared twice over. Getting
// that wrong is the failure mode this arrangement has and the others do
// not: a fixture that escaped the corpus differently from `mirror` would
// make this target accuse a faithful port.
//
// # What it is therefore blind to, which is less than it looks
//
// The fixture and the port's term side call the same `pgtext::escape`, so
// the obvious reading is that a bug *inside* that function sits on both
// sides of the comparison and cannot be seen. **Measured, that is wrong:
// un-escaping the introducer — the one change that makes the encoding
// stop being prefix-free — is caught, 2 of 5 cases.**
//
// The reason is that the fixture calls `escape` and nothing else, while
// the port's Postgres read path calls `unescape` on the way out
// (`backend/pg.rs`). So the fixture supplies only one half of the
// round trip and this target really does check the other half against it.
// What it is blind to is narrower: a change self-consistent across
// `escape`, `unescape` *and* the term side at once. `pgtext.rs`'s own
// round-trip tests own that, and they are the right owner — four of them
// fail on the same sabotage.
//
// It is likewise not blind to the thing it exists for, though what that
// turns out to be is not what `search.rs` claimed. Deleting
// `pgtext::escape(term)` is caught 2 of 5 — both NUL cases and neither
// U+0001 case, because the escape of U+0001 still *contains* U+0001 and
// an unescaped pattern merely widens the prefilter. See the corrected
// comment at that branch, and the sabotage table in the README entry.
//
// # Why the ranked order is safe to compare
//
// It is sound outright as of 2026-12-19, and this paragraph used to
// argue that it was sound *despite* something. `corpus_stats` disagreed
// across the arms — so BM25 scores differed whenever a case's corpus
// held a control character, which is every case here — and the argument
// was that `norm` is a function of `length / avg_len`, so two documents
// of equal length get equal `norm` whatever `avg_len` is, which made
// each ranked order independent of the disagreement.
//
// The disagreement is closed. `corpus_stats` measures UTF-8 bytes on
// both arms, verified equal over every blob the two live copies share,
// and the four inputs to a score — `docs`, the corpus total, `tf`/`df`
// and the per-document length — are now all equal across the arms, the
// last three because they are computed in Rust over text unescaped on
// the way out of Postgres. So the two arms compute the *same* score,
// not merely the same order, and
// [`the_two_arms_measure_the_same_corpus_in_bytes`] pins the half of
// that which SQL decides.
//
// [`every_multi_hit_case_ranks_documents_of_equal_length`] still asserts
// the equal-length premise, deliberately and no longer out of necessity;
// its doc comment says which of the two it is.
//
// # The prefilter column, and what each of the three cases for it catches
//
// Step 80 added three cases because `filter_col` — `cb.content_text`
// against `cb.text_lower` — was the last split in `search_content` with
// no comparison at all, and the five cases above it could not supply one:
// they hold the term and the document in the same case, so neither column
// can be told from the other by them. Measured, not assumed. With the
// Postgres arm sabotaged back to `cb.content_text`, step 79's five cases
// are **green, 0 of 5**; the eight catch it **1 of 8**, at
// [`A_DOCUMENT_IN_UPPERCASE`].
//
// The three divide by what they pin:
//
//   * [`A_DOCUMENT_IN_UPPERCASE`] — that the pre-lowered column and
//     SQLite's folding `LIKE` are the same predicate on ASCII. The one
//     with reach over the column itself.
//   * [`A_DOCUMENT_IN_UNICODE_UPPERCASE`] — that neither arm folds
//     beyond ASCII, stated as an answer. Deliberately insensitive to the
//     mirror cluster's ctype; its doc comment says why.
//   * [`A_DOCUMENT_WHOSE_ESCAPE_ADDS_THE_TERM`] — the one the two
//     columns genuinely disagreed about, and the only case in this file
//     that **failed when it was written**. It is the escape and not the
//     fold that made them disagree: `text_lower` is generated from the
//     escaped copy, so a document holding U+0000 reads as holding a
//     `'0'`. The arms differed by one candidate row, `df` was counted
//     over candidate rows, and the ranked order came out reversed. See
//     the `df` comment in `search.rs` and step 80's entry.
//
// Disabling the `tf.contains(&0)` drop that reconciles the two candidate
// sets is caught **3 of 8** — the two NUL-term cases and the escape case
// — against 2 of 5 before. The two numbers are a measurement of where
// that branch is load-bearing, and they disagree with what `search.rs`
// used to claim about it: it fires on both arms, not only on Postgres,
// because a NUL *term* truncates SQLite's `LIKE` pattern to `%`.

/// The four tables `search_content` joins, cut to the columns it reads.
///
/// Column names, types and `NOT NULL`s are the live ones, so
/// `schema_subset.rs`'s walk finds a subset here as in every other
/// generated schema in this tree.
///
/// **`text_lower` is absent and that is the point.** It is the one column
/// the two arms differ by — a `GENERATED ALWAYS AS (lower(content_text))
/// STORED` column that only the mirror's schema has, which this README
/// records as the reason the SQLite arm reads `content_text` instead. A
/// generated column cannot be declared on SQLite in the same terms, and
/// declaring it would make the arms alike in a way production is not.
///
/// The live indexes are omitted for [`SCHEMA`]'s reason, and here with no
/// hedging at all: the candidate query's `ORDER BY p.slug, pf.file_path`
/// is total, and the ranking that follows it happens in Rust.
///
/// **Ten triggers sit on these four tables and none can change an
/// answer**, counted off `sqlite_master` on 2026-12-18: 0 on
/// `content_blobs`, 1 on `projects`, 3 on `project_files` and 6 on
/// `file_contents`. Two fire on an INSERT — `increment_blob_reference`
/// and `file_contents_fts_insert` — and three more on the teardown's
/// DELETEs; the rest are `AFTER UPDATE` and these fixtures never update.
///
/// The three `*_blob_reference` triggers write
/// `content_blobs.reference_count`, which this schema does not declare,
/// `search_content` does not read, and the Postgres subset omits on
/// purpose. The five `file_contents_fts_*` triggers maintain the FTS5
/// virtual table, which the subset does not translate and **neither arm
/// of this port queries** — step 3 moved matching into Rust. Copying any
/// of them would need `file_contents_fts` and a `reference_count` column
/// on the SQLite side only, which is the one thing this target forbids.
const SEARCH_SCHEMA: &str = "\
CREATE TABLE projects (
    id   INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT);
CREATE TABLE project_files (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    file_path  TEXT NOT NULL,
    status     TEXT);
CREATE TABLE content_blobs (
    hash_sha256     TEXT PRIMARY KEY,
    content_text    TEXT,
    content_type    TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL,
    created_at      TEXT NOT NULL);
CREATE TABLE file_contents (
    id              INTEGER PRIMARY KEY,
    file_id         INTEGER NOT NULL REFERENCES project_files(id),
    content_hash    TEXT NOT NULL REFERENCES content_blobs(hash_sha256),
    file_size_bytes INTEGER NOT NULL,
    is_current      INTEGER,
    updated_at      TEXT NOT NULL);";

/// The project slug every generated document sits under.
const SEARCH_SLUG: &str = "escapes";

/// One generated document: a path and the **raw** text, pre-mirror.
///
/// `text` is what the live SQLite would hold. The Postgres arm stores
/// `pgtext::escape(text)` and the SQLite arm stores `text`, which is the
/// asymmetry this half exists to test.
struct Doc {
    path: &'static str,
    text: &'static str,
}

/// One `search_content` comparison.
struct SearchCase {
    /// What the case is for, as the failure message prints it.
    name: &'static str,
    /// The corpus, in insert order.
    docs: &'static [Doc],
    /// The query, exactly as it reaches `Query::parse`.
    pattern: &'static str,
    /// The paths that must come back, **in ranked order**.
    expect: &'static [&'static str],
}

/// The control: a plain term, with escaping documents in the corpus.
///
/// This is the state every real query is in. Two of the three live blobs
/// that escape are in the searchable corpus, so a plain term is always
/// being matched against a corpus *containing* escaped text — and the
/// term-side escape is a no-op on every term anyone has ever typed.
///
/// `dup` matches twice and `once` matches once, and the two are **32
/// bytes each** — and 32 characters each, since both are ASCII — so the
/// order is a function of `tf` alone. The
/// U+0001 document does not match and is there to put the escape in the
/// corpus.
///
/// The lengths were 32 and 33 when this case was written, and the doc
/// comment claimed they were equal anyway.
/// [`every_multi_hit_case_ranks_documents_of_equal_length`] caught it —
/// in the default `cargo test`, not in `just backend-test`, which runs
/// `--ignored` only and filters that guard out. Which is the argument for
/// the guard being hermetic, arriving as a demonstration rather than as a
/// claim.
const PLAIN_TERM_BESIDE_ESCAPES: SearchCase = SearchCase {
    name: "a-plain-term-beside-escaping-documents",
    docs: &[
        Doc {
            path: "dup.rs",
            text: "alpha and alpha again, padded ok",
        },
        Doc {
            path: "once.rs",
            text: "alpha once, and padding to match",
        },
        Doc {
            path: "ctrl.rs",
            text: "no match here \u{1} at all",
        },
    ],
    pattern: "alpha",
    expect: &["dup.rs", "once.rs"],
};

/// A term that is one introducer, U+0001.
///
/// **Reachable from a shell**, unlike the NUL cases below: `Query::parse`
/// special-cases only `"` and whitespace, and U+0001 is neither, so
/// `search content $'\x01'` arrives here as a one-character term. Live
/// exposure is still 0 — no parity-sweep row carries a control character.
///
/// The Postgres arm must look for `U+0001 '1'`, which is what the column
/// stores. One expected hit, so no ordering question arises.
///
/// **This case cannot tell the escape from its absence**, measured rather
/// than assumed: deleting `pgtext::escape(term)` leaves it green. The
/// escape of U+0001 begins with U+0001, so an unescaped pattern is a
/// substring of the escaped one and `LIKE` still selects the row. It is
/// here for what it does pin — that the *snippet* offsets survive the
/// round trip, which the sabotage on `pgtext::escape` itself does catch
/// — and the section comment says so rather than letting the case imply
/// a reach it does not have.
const A_TERM_OF_ONE_INTRODUCER: SearchCase = SearchCase {
    name: "a-term-of-one-introducer",
    docs: &[
        Doc {
            path: "has.rs",
            text: "before \u{1} after",
        },
        Doc {
            path: "plain.rs",
            text: "before after",
        },
    ],
    pattern: "\u{1}",
    expect: &["has.rs"],
};

/// A term that is one NUL, U+0000.
///
/// **Not reachable from the command line at all** — `argv` is a vector of
/// NUL-terminated C strings, so `execve` cannot carry a U+0000 into a
/// term. Only a library caller of `search_content` can produce this case,
/// and it is here because `search.rs` handles it and an unexercised
/// branch that handles something is worth one case.
///
/// The Postgres arm must look for `U+0001 '0'`.
const A_TERM_OF_ONE_NUL: SearchCase = SearchCase {
    name: "a-term-of-one-nul",
    docs: &[
        Doc {
            path: "has.rs",
            text: "before \u{0} after",
        },
        Doc {
            path: "plain.rs",
            text: "before after",
        },
    ],
    pattern: "\u{0}",
    expect: &["has.rs"],
};

/// A term whose *stored* form is a prefix hazard: U+0001 then `'1'`.
///
/// The false-positive guard, and the case that would catch an encoding
/// that was not prefix-free. `soh1.rs` holds a real U+0001 followed by a
/// real `'1'`, which stores as `U+0001 '1' '1'`. `nul.rs` holds a real
/// U+0000, which stores as `U+0001 '0'`.
///
/// A term of `U+0001 '1'` escapes to `U+0001 '1' '1'` and must select
/// `soh1.rs` and not `nul.rs`. Getting that wrong in the other direction
/// is [`A_NUL_TERM_IS_NOT_A_STORED_ESCAPE`].
const A_TERM_RESEMBLING_A_STORED_ESCAPE: SearchCase = SearchCase {
    name: "a-term-resembling-a-stored-escape",
    docs: &[
        Doc {
            path: "soh1.rs",
            text: "x \u{1}1 y",
        },
        Doc {
            path: "nul.rs",
            text: "x \u{0} y",
        },
    ],
    pattern: "\u{1}1",
    expect: &["soh1.rs"],
};

/// The other direction: a NUL term must not match a literal `U+0001 '0'`.
///
/// `lit.rs` holds a real U+0001 followed by a real `'0'`, which stores as
/// `U+0001 '1' '0'`. A NUL term escapes to `U+0001 '0'`, and that
/// sequence does not occur in `U+0001 '1' '0'` — the introducer there is
/// followed by `'1'`. So the answer is *no hits*, and an encoding that
/// left the introducer unescaped would return one.
///
/// An empty expectation is a real expectation here, which is why the case
/// exists rather than being folded into the one above: it is the only
/// case in this half whose correct answer is nothing at all.
const A_NUL_TERM_IS_NOT_A_STORED_ESCAPE: SearchCase = SearchCase {
    name: "a-nul-term-is-not-a-stored-escape",
    docs: &[Doc {
        path: "lit.rs",
        text: "x \u{1}0 y",
    }],
    pattern: "\u{0}",
    expect: &[],
};

/// A document that matches the term only once ASCII case is folded.
///
/// **The first case in this table that `filter_col` can decide**, which
/// is why it exists: every case above it holds the term and the document
/// in the same case, so the two prefilter columns — `cb.content_text` on
/// SQLite and `cb.text_lower` on Postgres — select identically whatever
/// either engine folds. Here they must agree *because* one engine folds
/// in `LIKE` and the other folded at mirror time, which is the whole
/// claim of the split.
///
/// Both spellings are in one document rather than in two, so the case has
/// one expected hit and raises no ordering question: `ALPHA` is the
/// all-caps form and `AlPhA` the mixed one, and a fold that handled only
/// the first would still have to count two occurrences to render this
/// snippet.
///
/// `plain.rs` is there so the corpus has a document the prefilter must
/// *reject*; without it a prefilter that selected everything would be
/// green here.
const A_DOCUMENT_IN_UPPERCASE: SearchCase = SearchCase {
    name: "a-document-the-term-matches-only-after-ascii-folding",
    docs: &[
        Doc {
            path: "caps.rs",
            text: "ALPHA and AlPhA, twice over",
        },
        Doc {
            path: "plain.rs",
            text: "nothing of the sort here",
        },
    ],
    pattern: "alpha",
    expect: &["caps.rs"],
};

/// A document that would match only if something folded **non**-ASCII.
///
/// Nothing in this port does, on either arm, and this case is where that
/// is stated as an answer rather than as a comment. `Query::parse` folds
/// the *term* with `char::to_lowercase`, which is the full Unicode
/// mapping — so `ÉCOLE` typed at the shell arrives here as `école` — and
/// then every stage below it folds ASCII only: SQLite's `LIKE`,
/// Postgres's `lower()` under this cluster's `C` ctype, and
/// `textsearch::fold`. So the uppercase document is not found and the
/// lowercase one is.
///
/// It is deliberately **not** a claim about the collation, and that is
/// the useful part. If the mirror's cluster were built with a Unicode
/// ctype, `text_lower` would hold `école` for `upper.rs` and the Postgres
/// prefilter would select it — and the matcher would then drop it, so the
/// expectation below would not move. One expected hit under both
/// collations, by two different routes.
const A_DOCUMENT_IN_UNICODE_UPPERCASE: SearchCase = SearchCase {
    name: "a-document-only-a-unicode-fold-would-match",
    docs: &[
        Doc {
            path: "upper.rs",
            text: "ÉCOLE normale",
        },
        Doc {
            path: "lower.rs",
            text: "école normale",
        },
    ],
    pattern: "école",
    expect: &["lower.rs"],
};

/// The case the prefilter columns really do disagree about.
///
/// `ghost.rs` holds a NUL and no literal `'0'`. `mirror` stores it as
/// `U+0001 '0'`, so `text_lower` *contains a `'0'`* that the original
/// file does not — and the term `0` therefore selects `ghost.rs` on
/// Postgres and not on SQLite. The two candidate sets differ by one row,
/// which is the thing step 80 set out to measure and the reason this case
/// is not about case folding at all: the escape, not the collation, is
/// what makes `cb.text_lower` broader than `cb.content_text`.
///
/// The matcher then rejects `ghost.rs` on the Postgres arm — the
/// unescaped text holds no `'0'` — so the *hit list* is the same two
/// documents either way. What is not the same is `df`, which
/// `search_content` counted over the prefiltered rows before the drop, so
/// the extra row raised the Postgres arm's `df` for `alpha` from 2 to 3
/// and moved every score. See the README entry for the two orders that
/// came out of it.
///
/// The query is two terms because one term cannot show it: with a single
/// term the extra row contributes nothing to that term's own `df` (the
/// matcher finds no occurrence of it), so the divergence needs a second
/// term for the row to be counted *under*.
///
/// `a.rs` and `b.rs` are 24 bytes each and their term frequencies are
/// mirror images — `alpha` three times against `0` once, and the reverse
/// — so the two documents' scores are equal exactly when the two terms'
/// `idf`s are, and the ranked order is a direct read-out of whether the
/// arms agree about `df`.
const A_DOCUMENT_WHOSE_ESCAPE_ADDS_THE_TERM: SearchCase = SearchCase {
    name: "a-document-whose-escape-adds-the-term",
    docs: &[
        Doc {
            path: "a.rs",
            text: "alpha alpha alpha 0 pqrs",
        },
        Doc {
            path: "b.rs",
            text: "alpha 0 0 0 pqrstuvwxyza",
        },
        Doc {
            path: "ghost.rs",
            text: "alpha \u{0} and no digit",
        },
    ],
    pattern: "alpha 0",
    expect: &["a.rs", "b.rs"],
};

/// The eight, in the order the failure message prints them.
const SEARCH_CASES: &[SearchCase] = &[
    PLAIN_TERM_BESIDE_ESCAPES,
    A_TERM_OF_ONE_INTRODUCER,
    A_TERM_OF_ONE_NUL,
    A_TERM_RESEMBLING_A_STORED_ESCAPE,
    A_NUL_TERM_IS_NOT_A_STORED_ESCAPE,
    A_DOCUMENT_IN_UPPERCASE,
    A_DOCUMENT_IN_UNICODE_UPPERCASE,
    A_DOCUMENT_WHOSE_ESCAPE_ADDS_THE_TERM,
];

/// No practical limit, so `--limit` never decides the comparison.
const SEARCH_NO_LIMIT: i64 = 10_000;

/// Every document's `hash_sha256`, which is its index and not a digest.
///
/// A name rather than a hash on purpose — *fixture content hashes are
/// names* is this README's rule for exactly this, and nothing in
/// `search_content` hashes anything. The band prefix keeps these clear of
/// the 112 rows the scratch `content_blobs` already holds from other
/// targets.
fn search_hash(i: usize) -> String {
    format!("escapes-{i:04}")
}

/// One case's corpus in an in-memory SQLite database, stored **raw**.
///
/// The text is interpolated as a hex blob literal rather than as a quoted
/// string, which is this half's departure from [`sqlite_arm`] and is
/// forced: a U+0000 inside a SQL literal would truncate the statement
/// text itself, and `execute_batch` takes no bindings. `CAST(x'..' AS
/// TEXT)` puts the exact bytes in the column with no control character
/// anywhere in the SQL, so the quote-premise the other arms assert is
/// not needed here — nothing is interpolated except hex digits.
fn search_sqlite_arm(case: &SearchCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(SEARCH_SCHEMA)
        .expect("the generated schema");
    let mut batch = format!(
        "INSERT INTO projects (id, slug, name) VALUES ({ID_BAND}, '{SEARCH_SLUG}', 'escapes');\n"
    );
    for (i, doc) in case.docs.iter().enumerate() {
        let id = ID_BAND + i as i64;
        let hex: String = doc
            .text
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let bytes = doc.text.len();
        batch.push_str(&format!(
            "INSERT INTO project_files (id, project_id, file_path, status) \
             VALUES ({id}, {ID_BAND}, '{}', 'active');\n\
             INSERT INTO content_blobs (hash_sha256, content_text, content_type, \
             file_size_bytes, created_at) VALUES ('{}', CAST(x'{hex}' AS TEXT), 'text/plain', \
             {bytes}, '2026-10-01 00:00:00');\n\
             INSERT INTO file_contents (id, file_id, content_hash, file_size_bytes, \
             is_current, updated_at) VALUES ({id}, {id}, '{}', {bytes}, 1, \
             '2026-10-01 00:00:00');\n",
            doc.path,
            search_hash(i),
            search_hash(i),
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: building the corpus: {e:?}", case.name));
    assert_eq!(
        store.dialect(),
        Dialect::Sqlite,
        "the SQLite side of this comparison is not SQLite"
    );
    store
}

/// One case's corpus in the scratch Postgres, stored **escaped**.
///
/// `templedb_db::pgtext::escape` and not a copy of it — see the section
/// comment. This is `mirror`'s transform, called the way `mirror` calls
/// it, and it is the reason `pgtext` is a public module.
///
/// The four tables are cleared in dependency order. `content_blobs` is
/// keyed by text rather than by an id, so its rows are cleared by the
/// `escapes-` prefix instead of by [`ID_BAND`] — and the 112 rows other
/// targets leave in that table are left alone, which they can be: they
/// have no `file_contents` row, and `search_content` reads the join.
fn search_postgres_arm(case: &SearchCase, url: &str) -> PgStore {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    {
        let mut tx = writer.transaction().unwrap();
        tx.execute("DELETE FROM file_contents WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        tx.execute("DELETE FROM project_files WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        tx.execute("DELETE FROM projects WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        tx.execute(
            "DELETE FROM content_blobs WHERE hash_sha256 LIKE 'escapes-%'",
            &[],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO projects (id, slug, name) VALUES ($1, $2, 'escapes')",
            &[&ID_BAND, &SEARCH_SLUG],
        )
        .unwrap();
        for (i, doc) in case.docs.iter().enumerate() {
            let id = ID_BAND + i as i64;
            let hash = search_hash(i);
            let stored = templedb_db::pgtext::escape(doc.text);
            let bytes = doc.text.len() as i64;
            tx.execute(
                "INSERT INTO project_files (id, project_id, file_path, status) \
                 VALUES ($1, $2, $3, 'active')",
                &[&id, &ID_BAND, &doc.path],
            )
            .unwrap_or_else(|e| panic!("{}: inserting {}: {e:?}", case.name, doc.path));
            tx.execute(
                "INSERT INTO content_blobs (hash_sha256, content_text, content_type, \
                 file_size_bytes, created_at) \
                 VALUES ($1, $2, 'text/plain', $3, '2026-10-01 00:00:00')",
                &[&hash, &stored.as_ref(), &bytes],
            )
            .unwrap_or_else(|e| panic!("{}: inserting blob {hash}: {e:?}", case.name));
            tx.execute(
                "INSERT INTO file_contents (id, file_id, content_hash, file_size_bytes, \
                 is_current, updated_at) VALUES ($1, $2, $3, $4, 1, '2026-10-01 00:00:00')",
                &[&id, &id, &hash, &bytes],
            )
            .unwrap_or_else(|e| panic!("{}: inserting content {id}: {e:?}", case.name));
        }
        tx.commit().unwrap();
    }
    let store = PgStore::connect(url).expect("read the scratch database");
    assert_eq!(
        store.dialect(),
        Dialect::Postgres,
        "the Postgres side of this comparison is not Postgres; {} points at the wrong engine",
        templedb_db::WRITE_URL_ENV
    );
    // [`postgres_arm`]'s premise, restricted to what the join can reach.
    // A stray `file_contents` row is the one that would enter the corpus
    // and move every score, so that is the table checked.
    let extra: i64 = store
        .query(
            "SELECT COUNT(*) FROM file_contents WHERE id < ?1",
            &[templedb_db::Value::from(ID_BAND)],
        )
        .unwrap()[0]
        .get_i64(0)
        .unwrap();
    assert_eq!(
        extra, 0,
        "the scratch `file_contents` holds {extra} row(s) below id {ID_BAND}. Each one joins \
         into this target's corpus and changes `corpus_stats` for every case, so clear them \
         before reading this target's result"
    );
    store
}

/// `path | snippet` per hit, in ranked order, control characters visible.
///
/// `escape_debug` and not the raw snippet: every case here matches on a
/// character a terminal either swallows or acts on, and a failure
/// message that prints a bare U+0001 says nothing a reader can diff. The
/// project slug is omitted because every document is under one.
///
/// The snippet is in the comparison rather than beside it because it is
/// rendered from byte offsets the matcher returned over the *unescaped*
/// text, so an arm that unescaped wrongly on the way out would otherwise
/// agree on the path list.
fn rendered_search(hits: &[SearchHit]) -> String {
    hits.iter()
        .map(|h| format!("{} | {}\n", h.path, h.snippet.escape_debug()))
        .collect()
}

/// One arm's answer, or the error it failed with, rendered the same way.
///
/// **An error is an outcome here, not a panic**, and that is not
/// fastidiousness — it is required for the comparison to see more than
/// one case at a time. An unescaped NUL term reaches Postgres as
/// `invalid byte sequence for encoding "UTF8": 0x00`, so the arm fails
/// rather than answering; panicking on it aborted the loop and hid every
/// later case's disagreement. Measured while sabotaging the term escape:
/// the first version of this function reported one failing case where
/// there were three.
///
/// Rendering the error into the compared string also makes the two arms'
/// *failures* part of the claim, which is the right default for a target
/// whose whole subject is one arm transforming an input the other does
/// not.
fn search_outcome(store: &dyn Store, case: &SearchCase, arm: &str) -> String {
    match search_content(store, case.pattern, None, SEARCH_NO_LIMIT) {
        Ok((hits, dropped)) => {
            assert_eq!(
                dropped, 0,
                "{}: the {arm} arm dropped {dropped} candidates, so this case is comparing a \
                 truncated search against a complete one",
                case.name
            );
            rendered_search(&hits)
        }
        // The root cause only. The `anyhow` chain carries a backtrace and
        // the full SQL text, neither of which a two-arm diff can use.
        Err(e) => format!(
            "<error: {}>\n",
            e.chain().last().map(|c| c.to_string()).unwrap_or_default()
        ),
    }
}

/// Both arms, over the same raw corpus stored two ways.
fn both_search_arms(case: &SearchCase, url: &str) -> (String, String) {
    let sqlite = search_sqlite_arm(case);
    let postgres = search_postgres_arm(case, url);
    (
        search_outcome(&sqlite, case, "SQLite"),
        search_outcome(&postgres, case, "Postgres"),
    )
}

/// Clear what this half wrote, so the next run and target start clean.
fn search_teardown(url: &str) {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    let mut tx = writer.transaction().unwrap();
    tx.execute("DELETE FROM file_contents WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.execute("DELETE FROM project_files WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.execute("DELETE FROM projects WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.execute(
        "DELETE FROM content_blobs WHERE hash_sha256 LIKE 'escapes-%'",
        &[],
    )
    .unwrap();
    tx.commit().unwrap();
}

/// The two arms answer every generated case identically.
///
/// The cross-backend claim for the escaping split, and the one the sweep
/// cannot make: no swept row passes a control character as a term, so the
/// term-side escape is a no-op in all 113 invocations.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn the_two_search_arms_agree_on_every_generated_case() {
    let url = scratch_url();
    let mut differ = Vec::new();
    let mut compared = 0usize;
    for case in SEARCH_CASES {
        let (sqlite, postgres) = both_search_arms(case, &url);
        compared += 1;
        if sqlite != postgres {
            differ.push(format!(
                "case {}\n--- sqlite ---\n{sqlite}--- postgres ---\n{postgres}",
                case.name
            ));
        }
    }
    search_teardown(&url);
    assert!(
        differ.is_empty(),
        "{} of {} cases: the two dialect arms of `search_content`'s term escaping and \
         prefilter column disagree.\n\n{}",
        differ.len(),
        compared,
        differ.join("\n")
    );
    println!(
        "search:  {compared} generated cases, {} documents, terms U+0000 and U+0001, ASCII \
         and Unicode case, and one term the escape adds to a document; both dialect arms \
         identical",
        SEARCH_CASES.iter().map(|c| c.docs.len()).sum::<usize>()
    );
    assert_eq!(
        compared,
        SEARCH_CASES.len(),
        "the comparison ran {compared} times for {} cases",
        SEARCH_CASES.len()
    );
}

/// Both arms return the documents the escape identifies.
///
/// Separate from the comparison above for the reason
/// [`both_arms_return_the_row_upstreams_tie_break_names`] gives: that one
/// stays green if both arms are wrong in the same way, and two arms built
/// from one encoding can be. This names which documents each must find —
/// including the case whose answer is none.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn both_search_arms_find_the_documents_the_escape_identifies() {
    let url = scratch_url();
    let mut wrong = Vec::new();
    for case in SEARCH_CASES {
        let want: String = case.expect.iter().map(|p| format!("{p}\n")).collect();
        for (arm, store) in [
            (
                "sqlite",
                Box::new(search_sqlite_arm(case)) as Box<dyn Store>,
            ),
            (
                "postgres",
                Box::new(search_postgres_arm(case, &url)) as Box<dyn Store>,
            ),
        ] {
            // Paths only, and an error rendered as one — [`search_outcome`]'s
            // reason unchanged: a panicking arm hides the cases after it.
            let got: String =
                match search_content(store.as_ref(), case.pattern, None, SEARCH_NO_LIMIT) {
                    Ok((hits, _)) => hits.iter().map(|h| format!("{}\n", h.path)).collect(),
                    Err(e) => format!(
                        "<error: {}>\n",
                        e.chain().last().map(|c| c.to_string()).unwrap_or_default()
                    ),
                };
            if got != want {
                wrong.push(format!(
                    "case {} ({arm})\n--- want ---\n{want}--- got ---\n{got}",
                    case.name
                ));
            }
        }
    }
    search_teardown(&url);
    assert!(
        wrong.is_empty(),
        "{} arm-case expectations are not what the escape identifies.\n\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Each case's multi-hit expectations are length-matched.
///
/// **This guard's original justification expired on 2026-12-19 and it is
/// kept anyway.** It was written because `corpus_stats` differed across
/// the arms, so a case whose two expected hits had different lengths
/// would have had its *order* decided by a quantity the two engines
/// disagreed about — a coin flip dressed as a claim. That disagreement
/// is now closed and the two arms compute identical scores, so the
/// premise is no longer load-bearing for the ranked comparison. Saying
/// so is the point: a guard whose stated reason has quietly stopped
/// being true is the shape this tree keeps finding, and the honest
/// options were to delete it or to restate what it is still worth.
///
/// What it is still worth: the score equality it has been relieved by is
/// itself asserted in exactly one place, and that place needs Postgres
/// and is `#[ignore]`d. If `corpus_stats` ever disagrees again, equal
/// lengths keep every ranked case here meaningful instead of turning
/// them all into coin flips at once — this guard runs in the default
/// `cargo test` and that one does not.
///
/// Lengths are **bytes**, following the unit `bm25`'s `norm` is a
/// function of. For this case table the two are the same number, because
/// the length-matched documents are ASCII; the measure follows `norm`
/// rather than the corpus so that it stays correct if a multi-byte
/// character is ever added to one.
///
/// Hermetic — it reads the case table and no database — so it runs in the
/// default `cargo test`.
#[test]
fn every_multi_hit_case_ranks_documents_of_equal_length() {
    let mut checked = 0usize;
    for case in SEARCH_CASES {
        if case.expect.len() < 2 {
            continue;
        }
        checked += 1;
        let lens: Vec<usize> = case
            .expect
            .iter()
            .map(|p| {
                case.docs
                    .iter()
                    .find(|d| d.path == *p)
                    .unwrap_or_else(|| panic!("{}: `{p}` is not in the corpus", case.name))
                    .text
                    .len()
            })
            .collect();
        assert!(
            lens.iter().all(|n| *n == lens[0]),
            "{}: its expected hits are {lens:?} bytes long. Equal lengths make the ranked \
             order independent of `corpus_stats` — which the two arms now agree about, so \
             this is a second line of defence rather than the premise it was; see this \
             test's doc comment for why it is still here",
            case.name
        );
    }
    assert_eq!(
        checked, 2,
        "`a-plain-term-beside-escaping-documents` and \
         `a-document-whose-escape-adds-the-term` are the cases with more than one expected \
         hit, and this guard checked {checked}"
    );
}

/// The ghost document really is a row only one prefilter selects.
///
/// [`A_DOCUMENT_WHOSE_ESCAPE_ADDS_THE_TERM`] is the only case here whose
/// two arms are given corpora their prefilters answer differently about,
/// and the whole of its reach rests on a property of three strings: that
/// `ghost.rs` holds no `'0'` and its *stored* form does. If a later edit
/// to the fixture gave `ghost.rs` a literal digit, both prefilters would
/// select it, both matchers would keep it, the case would stay green and
/// it would have stopped asking the question — the shape *a fixture
/// whose two orders agree* describes, in the one place here where the
/// fixture is the experiment.
///
/// So the property is asserted off `pgtext::escape`, the same function
/// `mirror` and [`search_postgres_arm`] call, rather than restated. The
/// terms are taken off the pattern by splitting whitespace, which is what
/// `Query::parse` does to this pattern — asserted below, since that
/// parser is private to the crate and also lowercases and reads quotes,
/// neither of which this pattern needs.
///
/// Hermetic: three strings and one pure function, no database.
#[test]
fn the_escape_adds_the_term_to_exactly_one_document() {
    let case = A_DOCUMENT_WHOSE_ESCAPE_ADDS_THE_TERM;
    assert_eq!(
        case.pattern,
        case.pattern.to_lowercase(),
        "the terms below are split off this pattern as written, so a pattern `Query::parse` \
         would fold differently makes this guard check the wrong strings"
    );
    assert!(
        !case.pattern.contains('"'),
        "`Query::parse` reads a quote as a term delimiter, so a quoted pattern is not the \
         whitespace split this guard takes"
    );
    let terms: Vec<&str> = case.pattern.split_whitespace().collect();

    // The row the two prefilters disagree about: the term is absent from
    // the file and present in what `mirror` writes for it.
    let ghosts: Vec<&str> = case
        .docs
        .iter()
        .filter(|d| {
            terms
                .iter()
                .any(|t| !d.text.contains(t) && templedb_db::pgtext::escape(d.text).contains(t))
        })
        .map(|d| d.path)
        .collect();
    assert_eq!(
        ghosts,
        vec!["ghost.rs"],
        "{}: the documents whose escaped form holds a term their text does not are \
         {ghosts:?}. Exactly one is what this case is: it is the row the Postgres prefilter \
         selects and the SQLite prefilter does not, and without it the two arms are handed \
         the same candidate set and the case asks nothing",
        case.name
    );
    assert!(
        !case.expect.contains(&"ghost.rs"),
        "{}: `ghost.rs` is expected to be found, but the matcher must drop it — it is the \
         row the prefilter over-selects, not a hit",
        case.name
    );

    // And the disagreement is confined to that row: every expected hit
    // holds every term literally, so neither arm's prefilter can be in
    // doubt about it.
    for path in case.expect {
        let doc = case
            .docs
            .iter()
            .find(|d| d.path == *path)
            .unwrap_or_else(|| panic!("{}: `{path}` is not in the corpus", case.name));
        for term in &terms {
            assert!(
                doc.text.contains(term),
                "{}: `{path}` does not hold `{term}` literally, so whether it is a candidate \
                 depends on the escape as well — which is the one row this case wants that \
                 to be true of",
                case.name
            );
        }
    }
}

/// The two arms measure the same corpus, in the unit only one of them
/// could have measured in characters.
///
/// **This pins a repair, not a defect.** Until 2026-12-19 the two arms
/// disagreed about the length of the same corpus and this test asserted
/// that they did — the arithmetic of each arm's wrongness, pinned rather
/// than smoothed over, because nothing else in this tree could see it:
/// the score is not printed, so every comparison of *answers* here is
/// blind to it. `corpus_stats` now measures UTF-8 bytes on both arms and
/// the disagreement is gone.
///
/// # The document is built so that four different numbers are four
/// different numbers
///
/// A fixture whose character count and byte count coincide cannot tell
/// which one the query asked for, and a revert to either old expression
/// would pass. `before\0after\u{1}é` is all four at once:
///
/// ```text
/// 15   UTF-8 bytes              <- what both arms must now report
/// 14   characters               <- the true count, if it could be had
///  6   old SQLite LENGTH()      <- stops at the first NUL
/// 16   old Postgres length()    <- the escape's two expansions
/// ```
///
/// So the assertion below fails under the SQLite expression it replaced
/// (6), under the Postgres one (16), *and* under a well-meant change to
/// counting characters on both arms (14). The `é` is load-bearing for
/// that last one and for nothing else — drop it and bytes and characters
/// agree at 13, and the unit stops being pinned. (This said *14* until
/// step 79 recounted it, which is the same slip as writing a figure
/// beside a measurement rather than out of one: 14 is the character
/// count *with* the `é`, and the sentence is about the string without
/// it. `before\0after\u{1}` is 13 either way.)
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn the_two_arms_measure_the_same_corpus_in_bytes() {
    let url = scratch_url();
    // One document, so the sum is that document's length and the
    // arithmetic is readable.
    let case = SearchCase {
        name: "the-corpus-length-agreement",
        docs: &[Doc {
            path: "nul.rs",
            text: "before\u{0}after\u{1}é",
        }],
        pattern: "before",
        expect: &["nul.rs"],
    };
    let sqlite = corpus_stats(&search_sqlite_arm(&case)).expect("the SQLite arm");
    let postgres = corpus_stats(&search_postgres_arm(&case, &url)).expect("the Postgres arm");
    search_teardown(&url);

    assert_eq!(
        (sqlite.docs, postgres.docs),
        (1, 1),
        "both arms must see one document before their lengths can be compared"
    );
    // The premise the table in the doc comment rests on, asserted rather
    // than stated: this fixture's byte count and character count are
    // different numbers. Without it the equality below would hold for a
    // character count too and this test would have stopped pinning the
    // unit — the shape *a fixture whose two orders agree* describes.
    let text = case.docs[0].text;
    assert_ne!(
        text.len(),
        text.chars().count(),
        "this document no longer distinguishes bytes from characters, so the assertions \
         below no longer say which unit `corpus_stats` measures in. Put a multi-byte \
         character back."
    );
    assert_eq!(
        (sqlite.total_bytes, postgres.total_bytes),
        (15, 15),
        "the arms must agree, and at 15 — the UTF-8 byte count of `before\\0after\\u{{1}}é`. \
         6 is the SQLite character count that stops at the first NUL, 16 is the Postgres \
         character count with the escape's expansions in it, and 14 is the true character \
         count, which SQLite has no built-in that can reach. See `corpus_stats`."
    );
    println!(
        "corpus:  the two arms agree at {} bytes over {} document, where the true character \
         count is {} and neither old expression reported either",
        sqlite.total_bytes,
        sqlite.docs,
        text.chars().count()
    );
}

// --- the `hygiene` half: the 0 both functions agree about -------------
//
// `summary.rs`'s `hygiene` was the last dialect split in this library
// with no comparison at all, and step 80 nominated it by elimination
// with two sentences of prediction attached: "`instr(x, y)` and
// `strpos(x, y)` agree on argument order and on the 1-based result, and
// both return 0 for absent — so the question is not the spelling but
// whether either arm is handed text the other is not."
//
// Both halves of that are right, and neither is where the two arms
// part. Measured 2026-12-22 on PostgreSQL 18.6 and SQLite 3.53.3:
//
//     instr('ab/cd', '/')  = 3     strpos('ab/cd', '/')  = 3
//     instr('/', 'ab/cd')  = 0     strpos('/', 'ab/cd')  = 0
//
// Same order, same base, same 0. The divergence is one level out, in
// what the query does *with* that 0 — `substr(x, 1, 0 - 1)`, a negative
// length, which SQLite returns `''` for and Postgres refuses:
//
//     external_ref     sqlite   postgres (as shipped until this step)
//     proj/src/a.rs    'proj'   'proj'
//     a.rs             ''       ERROR: negative substring length not
//                               allowed
//     /a.rs            ''       ''
//     proj/            'proj'   'proj'
//     a/b/c            'a'      'a'
//     <empty>          ''       ERROR: negative substring length not
//                               allowed
//
// Six shapes, two of which did not differ between the arms but
// **aborted one of them** — the `hygiene` pane of `summary` failing
// rather than disagreeing. `/a.rs` is in the table as the control that
// says which value breaks: it yields a length of exactly 0, which
// Postgres accepts, so it is 0 - 1 and not "the separator is at the
// front" that the engine objects to.
//
// `summary.rs` now clamps the Postgres arm with `GREATEST(…, 0)` and
// leaves the SQLite arm as upstream writes it, because upstream runs on
// SQLite only and the empty slug is therefore what Python computes. See
// that function's comment for why the clamp is on one arm and not both.
//
// # The second finding, which the case table produced by failing
//
// Like [`SEARCH_CASES`], this half's two arms are deliberately **not**
// given the same bytes: `mirror` escapes every text column and not just
// `content_blobs.content_text`, so the Postgres arm reads
// `external_ref` in [`templedb_db::pgtext`]'s encoding. Unlike that
// half, nothing in `hygiene` escapes anything back.
//
// This section was first written claiming the encoding is transparent
// to the expression, and the two cases carrying a U+0000 **failed on
// their first run** — on the SQLite side, which is not the side the
// prediction was about. The cause is not the encoding. It is that
// SQLite does not agree with itself about whether a `text` value ends
// at an embedded NUL: `instr` scans past one and `substr` stops at it,
// so upstream's query returns `pr` for a ref holding `pr\0oj/a.rs`
// while Postgres, which has no such rule, returns `pr\0oj`. The
// measurement is in [`upstream_slug`] and the decision to keep the
// difference rather than parse the escape in SQL is in `hygiene`'s doc
// comment.
//
// So this half asserts a *set* of declared divergences
// ([`HYGIENE_DIVERGING`]) rather than agreement, and checks each arm
// against its own rule besides. Two tests and not one, measured: the
// sabotage that swaps the outer `SELECT`'s two expressions moves both
// arms together and is caught by the own-rule test alone, 3 runs of 3.
//
// # Live exposure: 0, and by the writer rather than by the schema
//
// Of **2,734** `File` entities on 2026-12-22, **0** have a `/`-free
// `external_ref`, because the ingester writes `<slug>/<path>`. The
// column is a plain nullable `TEXT` with no `CHECK`, so that is a
// property of what happens to have been written, and `sweep-pg`'s
// `hygiene` pane agrees across the backends for free — it cannot reach
// the clamp on this database at all. That is the same standing the
// three `fleet_reconciles` shapes have, and the reason this target
// generates rather than samples.
//
// # What this half does not hold
//
// **The bridge arithmetic**, beyond the one case that distinguishes its
// two output columns. The `defines`/`calls`/`defines` chain between
// `imports` and `bridges` is the *same SQL text on both arms* — there
// is nothing dialect-split in it to compare — so generating a wide
// range of bridge shapes here would be measuring the engines against
// each other on a query that cannot tell them apart. What the one
// bridged case below does buy is the thing a table of unbridged edges
// could not: with no bridge anywhere, `dead_candidates` equals
// `total_imports` in every row, and the two columns of the comparison
// would agree by construction — the *fixture whose two orders agree*
// shape this README names. [`A_BRIDGED_IMPORT_BESIDE_A_DEAD_ONE`] is
// what makes the pair distinguishable, and
// [`the_hygiene_cases_hold_the_shapes_this_half_claims`] asserts that
// at least one case keeps it that way.
//
// **The `LIMIT 5`.** No case here produces a sixth slug. The live pane
// does, and the clause is identical on both arms.
//
// **The `ORDER BY`'s `slug` tie-break.** Deleting it leaves every case
// green, 3 runs of 3, which is the same result and the same two reasons
// the `fleet_reconciles` half records: SQLite sorts on the group key
// whether asked to or not, and the Postgres side turns on an aggregate
// node chosen over a `reltuples` of 0. A reader finding that sabotage
// green should not conclude a case is broken — the ordering *property*
// the escape case is about is held hermetically, against
// `pgtext::escape` rather than against either engine. The key stays in
// both arms because upstream has it.

/// One generated `hygiene` fixture, as its `imports` edges.
///
/// `(from_ref, to_ref)` pairs rather than an entity list, because the
/// slug is read off the **from** side only and every entity this query
/// needs is implied by an edge. Both sides become `kind = 'File'`
/// entities, which is what the `imports` CTE filters on.
struct HygieneCase {
    name: &'static str,
    /// Edges with no bridge chain, so `bridge_count` is 0 and each one
    /// is a dead candidate.
    dead: &'static [(&'static str, &'static str)],
    /// Edges given a full `defines`/`calls`/`defines` chain, so
    /// `bridge_count` is 1 and each one counts in `total_imports`
    /// without counting in `dead_candidates`.
    bridged: &'static [(&'static str, &'static str)],
}

/// The shape the live data has and this half's five others do not: a
/// separator present, in the middle, with nothing unusual around it.
const THE_ORDINARY_SHAPE: HygieneCase = HygieneCase {
    name: "the-ordinary-shape",
    dead: &[("proj/a.rs", "proj/b.rs")],
    bridged: &[],
};

/// The defect. A `/`-free `external_ref` beside a well-formed one, so
/// the empty slug is a *second group* rather than the only row — which
/// is what makes the expected output say where it sorts as well as that
/// it exists.
///
/// Against the pre-clamp Postgres arm this case does not produce a
/// different row list; it produces `ERROR: negative substring length
/// not allowed` and no rows at all.
const A_REF_WITH_NO_SEPARATOR: HygieneCase = HygieneCase {
    name: "a-ref-with-no-separator",
    dead: &[("a.rs", "proj/b.rs"), ("proj/a.rs", "proj/c.rs")],
    bridged: &[],
};

/// The control for the case above: the separator at index 1, which
/// makes the length exactly 0 rather than negative.
///
/// Postgres accepts this one and always did. It is here so that a
/// reader cannot read the clamp as being about leading separators, and
/// so that a sabotage clamping at 1 instead of 0 has something to fail.
const A_REF_THAT_BEGINS_WITH_THE_SEPARATOR: HygieneCase = HygieneCase {
    name: "a-ref-that-begins-with-the-separator",
    dead: &[("/a.rs", "proj/b.rs")],
    bridged: &[],
};

/// The degenerate end of the same defect. `instr('', '/')` and
/// `strpos('', '/')` are both 0, so this reaches the negative length by
/// a different route than a ref that merely lacks a separator.
const AN_EMPTY_REF: HygieneCase = HygieneCase {
    name: "an-empty-ref",
    dead: &[("", "proj/b.rs")],
    bridged: &[],
};

/// The escape, from the document side. A U+0000 **before** the first
/// separator, so the stored Postgres copy is one character longer than
/// the SQLite text and the separator is at a different index on the two
/// arms — `instr` 6, `strpos` 7, measured.
///
/// **This is one of the two declared divergences.** The prediction
/// written here first was that the slug comes out the same anyway,
/// because `templedb_db::pgtext::escape` emits only U+0001, `'0'` and
/// `'1'` and so can neither introduce a separator nor remove one, and
/// because `backend/pg.rs` unescapes every `text` value it reads
/// including a computed one. Both of those are true and neither is
/// enough: SQLite's `substr` truncates the prefix at the NUL and
/// Postgres's does not, so the arms return `pr` and `pr\0oj`. See
/// [`upstream_slug`].
const A_SEPARATOR_AFTER_AN_ESCAPE: HygieneCase = HygieneCase {
    name: "a-separator-after-an-escape",
    dead: &[("pr\u{0}oj/a.rs", "pr\u{0}oj/b.rs")],
    bridged: &[],
};

/// The escape, from the `ORDER BY` side. Two slugs that differ exactly
/// where the encoding expands — `a\0b` against `a0b` — tied on both
/// counts, so the final `ORDER BY … slug` is the only thing that can
/// separate them.
///
/// SQLite compares the raw bytes under `BINARY`; Postgres compares the
/// *escaped* bytes under the `C` collation this cluster was `initdb
/// --no-locale`'d into. Those are different strings and the order comes
/// out the same, because the encoding is order-preserving: every raw
/// byte other than 00 and 01 maps to itself, and both of those map to a
/// sequence beginning 01, which is below every byte they could be
/// compared against and above 00 only where the raw bytes were too.
///
/// **What holds that claim is the assertion in
/// [`the_hygiene_cases_hold_the_shapes_this_half_claims`], not this
/// case.** Deleting the `ORDER BY`'s `slug` tie-break leaves the whole
/// table green, 3 runs of 3 — for the two reasons the
/// `fleet_reconciles` half already documents: SQLite implements `GROUP
/// BY` with a sort on the group key, so the order arrives unasked, and
/// the Postgres side depends on whether the planner picks
/// `HashAggregate` or `GroupAggregate` over a band whose `reltuples` is
/// 0. So this case is a *witness* that the two engines agree here, and
/// the property itself is pinned hermetically against
/// `pgtext::escape` instead. Also one of the two declared divergences:
/// the SQLite slug is `a`, not `a\0b`.
const TWO_SLUGS_THAT_DIFFER_AT_AN_ESCAPE: HygieneCase = HygieneCase {
    name: "two-slugs-that-differ-at-an-escape",
    dead: &[("a\u{0}b/x.rs", "z/x.rs"), ("a0b/x.rs", "z/y.rs")],
    bridged: &[],
};

/// The one case whose two output columns differ, and the reason the
/// others can be read as a comparison at all.
///
/// One slug, two edges, one of them bridged: `total_imports` 2,
/// `dead_candidates` 1. Without it every row in this half would carry
/// the same number twice and a sabotage swapping the two expressions in
/// the outer `SELECT` would be green on the whole table.
const A_BRIDGED_IMPORT_BESIDE_A_DEAD_ONE: HygieneCase = HygieneCase {
    name: "a-bridged-import-beside-a-dead-one",
    dead: &[("proj/c.rs", "proj/d.rs")],
    bridged: &[("proj/a.rs", "proj/b.rs")],
};

const HYGIENE_CASES: &[HygieneCase] = &[
    THE_ORDINARY_SHAPE,
    A_REF_WITH_NO_SEPARATOR,
    A_REF_THAT_BEGINS_WITH_THE_SEPARATOR,
    AN_EMPTY_REF,
    A_SEPARATOR_AFTER_AN_ESCAPE,
    TWO_SLUGS_THAT_DIFFER_AT_AN_ESCAPE,
    A_BRIDGED_IMPORT_BESIDE_A_DEAD_ONE,
];

/// Every `File` entity one case needs, as `(id, external_ref)`.
///
/// First-appearance order over `dead` then `bridged`, from-side before
/// to-side, so the ids are a function of the case table and not of a
/// hash map's iteration. `UNIQUE(kind, external_ref)` is declared on
/// both arms, so a ref named twice has to resolve to one entity.
fn hygiene_files(case: &HygieneCase) -> Vec<(i64, &'static str)> {
    let mut seen: Vec<&'static str> = Vec::new();
    for (from, to) in case.dead.iter().chain(case.bridged) {
        for r in [from, to] {
            if !seen.contains(r) {
                seen.push(r);
            }
        }
    }
    seen.into_iter()
        .enumerate()
        .map(|(i, r)| (ID_BAND + i as i64, r))
        .collect()
}

/// The `Symbol` entities the bridged edges need, two per edge.
///
/// Banded above the files by [`HYGIENE_SYMBOL_OFFSET`] so that adding a
/// ref to a case cannot renumber a symbol into a file's id.
fn hygiene_symbols(case: &HygieneCase) -> Vec<(i64, String)> {
    (0..case.bridged.len() * 2)
        .map(|i| {
            (
                ID_BAND + HYGIENE_SYMBOL_OFFSET + i as i64,
                format!("sym-{i}"),
            )
        })
        .collect()
}

/// Where the `Symbol` ids start, counted from [`ID_BAND`].
///
/// Larger than any case's file count by a wide margin; the assertion in
/// [`hygiene_relations`] is what actually holds it.
const HYGIENE_SYMBOL_OFFSET: i64 = 1_000;

/// Every relation one case needs, as `(id, from_id, kind, to_id)`.
///
/// The `imports` edges, plus for each bridged edge the three-hop chain
/// the `bridges` CTE walks: the from-file `defines` a symbol, that
/// symbol `calls` a second one, and the to-file `defines` that second
/// one. That is the shape which makes `dr_to.id` non-NULL and so takes
/// the edge out of `dead_candidates`.
fn hygiene_relations(case: &HygieneCase) -> Vec<(i64, i64, &'static str, i64)> {
    let files = hygiene_files(case);
    let symbols = hygiene_symbols(case);
    assert!(
        files.len() < HYGIENE_SYMBOL_OFFSET as usize,
        "{}: {} files would overlap the symbol band at +{HYGIENE_SYMBOL_OFFSET}",
        case.name,
        files.len()
    );
    let id_of = |r: &str| -> i64 {
        files
            .iter()
            .find(|(_, f)| *f == r)
            .unwrap_or_else(|| {
                panic!(
                    "{}: `{}` is not in the file list",
                    case.name,
                    r.escape_debug()
                )
            })
            .0
    };
    let mut out = Vec::new();
    let mut next = ID_BAND;
    let mut push = |from: i64, kind: &'static str, to: i64, next: &mut i64| {
        out.push((*next, from, kind, to));
        *next += 1;
    };
    for (from, to) in case.dead.iter().chain(case.bridged) {
        push(id_of(from), "imports", id_of(to), &mut next);
    }
    for (i, (from, to)) in case.bridged.iter().enumerate() {
        let (from_sym, to_sym) = (symbols[i * 2].0, symbols[i * 2 + 1].0);
        push(id_of(from), "defines", from_sym, &mut next);
        push(from_sym, "calls", to_sym, &mut next);
        push(id_of(to), "defines", to_sym, &mut next);
    }
    out
}

/// The slug **upstream** names for one ref, which is the slug SQLite
/// computes, which is not the prefix before the first `/`.
///
/// The first draft of this function was that prefix, and the two cases
/// carrying a U+0000 failed against it on the SQLite arm — which is how
/// this half found its second finding. Measured 2026-12-22, SQLite
/// 3.53.3, on a column holding all ten bytes of `pr\0oj/a.rs`:
///
///     hex(x)                  7072006F6A2F612E7273   all ten, intact
///     length(x)               2                      stops at the NUL
///     instr(x, '/')           6                      scans past it
///     hex(substr(x, 1, 6))    7072                   stops at the NUL
///     hex(substr(x, 1, 100))  7072                   stops at the NUL
///
/// `instr` measures the whole string and `substr` then truncates at the
/// NUL, so the two built-ins do not agree about where a `text` value
/// ends and the composition is neither one rule nor the other. The
/// result is the first `min(instr - 1, chars before the NUL)`
/// characters, which is what this models — and which is *not*
/// "truncate at the NUL, then take the prefix": that would give `''`
/// for `pr\0oj/a.rs`, because the truncated value holds no separator,
/// where SQLite gives `pr`.
///
/// Characters and not bytes, because `substr` and `instr` both count
/// characters. The distinction cannot reach a prefix cut at an ASCII
/// `/`, but it can reach one cut at a NUL in a ref with a multi-byte
/// character before it, so it is spelled rather than relied on.
fn upstream_slug(external_ref: &str) -> String {
    // 0 when there is no separator, which is not a default standing in
    // for "missing": `instr` returns 0 for absent, so the length is -1
    // and SQLite's `substr` returns the empty string. The two happen to
    // be the same number and the reason is arithmetic, not absence.
    let before_separator = external_ref
        .chars()
        .position(|c| c == '/')
        .unwrap_or_default();
    let before_nul = external_ref
        .chars()
        .position(|c| c == '\u{0}')
        .unwrap_or(usize::MAX);
    external_ref
        .chars()
        .take(before_separator.min(before_nul))
        .collect()
}

/// The slug the **Postgres** arm names: the prefix before the first `/`
/// with no truncation, because no Postgres built-in has SQLite's rule.
///
/// A second rule rather than a tolerance on the first. The divergence
/// this half declares is a difference between two stated answers, and
/// an expectation that accepted either would stop being able to say
/// which arm had drifted.
fn postgres_slug(external_ref: &str) -> String {
    match external_ref.find('/') {
        Some(i) => external_ref[..i].to_string(),
        None => String::new(),
    }
}

/// One arm's rule aggregated the way the outer query aggregates:
/// `dead_candidates DESC, total_imports DESC, slug`, top five.
///
/// The sort is by raw bytes, which is `BINARY` on SQLite and — after
/// the encoding, which preserves it — the `C` collation on Postgres.
/// That the two agree is [`TWO_SLUGS_THAT_DIFFER_AT_AN_ESCAPE`]'s
/// subject and is why one comparator serves both rules.
fn rendered_hygiene_expectation(case: &HygieneCase, slug_of: fn(&str) -> String) -> String {
    let mut groups: Vec<(String, i64, i64)> = Vec::new();
    for (edges, is_dead) in [(case.dead, true), (case.bridged, false)] {
        for (from, _) in edges {
            let slug = slug_of(from);
            match groups.iter_mut().find(|(s, _, _)| *s == slug) {
                Some(g) => {
                    g.1 += 1;
                    g.2 += i64::from(is_dead);
                }
                None => groups.push((slug, 1, i64::from(is_dead))),
            }
        }
    }
    groups.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then(b.1.cmp(&a.1))
            .then_with(|| a.0.as_bytes().cmp(b.0.as_bytes()))
    });
    groups
        .iter()
        .take(5)
        .map(|(slug, total, dead)| format!("{} | {total} | {dead}\n", slug.escape_debug()))
        .collect()
}

/// The cases whose two arms are expected to disagree, as a set.
///
/// A set and not a count, so that a third diverging case is a failure
/// rather than a number quietly going up. These are exactly the cases
/// carrying a U+0000 before the first separator — see `hygiene`'s doc
/// comment for why the port keeps the difference instead of
/// reproducing SQLite's truncation in SQL.
const HYGIENE_DIVERGING: &[&str] = &[
    "a-separator-after-an-escape",
    "two-slugs-that-differ-at-an-escape",
];

/// One case's graph in a fresh in-memory SQLite, reusing
/// [`GRAPH_SCHEMA`] because `entities` and `relations` are exactly the
/// two tables `hygiene` reads.
///
/// `external_ref` goes in as `CAST(x'…' AS TEXT)`, which is
/// [`search_sqlite_arm`]'s device and for its reason: two cases carry a
/// U+0000 and an interpolated statement would be truncated at it rather
/// than rejected. Uniform across every ref so that the ordinary shapes
/// and the escaped ones take the same path in — including the empty
/// one, where `CAST(x'' AS TEXT)` is `''` and not NULL, checked before
/// this was written.
fn hygiene_sqlite_arm(case: &HygieneCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(GRAPH_SCHEMA)
        .expect("the generated schema");
    let hex = |s: &str| -> String { s.as_bytes().iter().map(|b| format!("{b:02x}")).collect() };
    let mut batch = String::new();
    for (id, ext) in hygiene_files(case) {
        batch.push_str(&format!(
            "INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) \
             VALUES ({id}, 'File', CAST(x'{}' AS TEXT), 'templedb', NULL, \
             '2026-10-01 00:00:00');\n",
            hex(ext)
        ));
    }
    for (id, name) in hygiene_symbols(case) {
        batch.push_str(&format!(
            "INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) \
             VALUES ({id}, 'Symbol', '{name}', 'templedb', NULL, '2026-10-01 00:00:00');\n"
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting entities: {e:?}", case.name));
    let mut batch = String::new();
    for (id, from, kind, to) in hygiene_relations(case) {
        batch.push_str(&format!(
            "INSERT INTO relations (id, from_entity_id, kind, to_entity_id, source_authority, \
             observed_at) VALUES ({id}, {from}, '{kind}', {to}, 'templedb', \
             '2026-10-01 00:00:00');\n"
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting relations: {e:?}", case.name));
    assert_eq!(
        store.dialect(),
        Dialect::Sqlite,
        "the SQLite side of this comparison is not SQLite"
    );
    store
}

/// One case's graph in the scratch Postgres, `external_ref` stored
/// **escaped**.
///
/// `templedb_db::pgtext::escape` and not a copy of it, for
/// [`search_postgres_arm`]'s reason: this is `mirror`'s transform
/// called the way `mirror` calls it. The difference from that arm is
/// which column it lands in — `mirror` escapes every text column, and
/// `external_ref` is the one this query reads.
fn hygiene_postgres_arm(case: &HygieneCase, url: &str) -> PgStore {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    {
        let mut tx = writer.transaction().unwrap();
        tx.execute("DELETE FROM relations WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        tx.execute("DELETE FROM entities WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        for (id, ext) in hygiene_files(case) {
            let stored = templedb_db::pgtext::escape(ext);
            tx.execute(
                "INSERT INTO entities (id, kind, external_ref, source_authority, label, \
                 observed_at) VALUES ($1, 'File', $2, 'templedb', NULL, '2026-10-01 00:00:00')",
                &[&id, &stored.as_ref()],
            )
            .unwrap_or_else(|e| panic!("{}: inserting file {id}: {e:?}", case.name));
        }
        for (id, name) in hygiene_symbols(case) {
            tx.execute(
                "INSERT INTO entities (id, kind, external_ref, source_authority, label, \
                 observed_at) VALUES ($1, 'Symbol', $2, 'templedb', NULL, \
                 '2026-10-01 00:00:00')",
                &[&id, &name],
            )
            .unwrap_or_else(|e| panic!("{}: inserting symbol {id}: {e:?}", case.name));
        }
        for (id, from, kind, to) in hygiene_relations(case) {
            tx.execute(
                "INSERT INTO relations (id, from_entity_id, kind, to_entity_id, \
                 source_authority, observed_at) \
                 VALUES ($1, $2, $3, $4, 'templedb', '2026-10-01 00:00:00')",
                &[&id, &from, &kind, &to],
            )
            .unwrap_or_else(|e| panic!("{}: inserting relation {id}: {e:?}", case.name));
        }
        tx.commit().unwrap();
    }
    let store = PgStore::connect(url).expect("read the scratch database");
    assert_eq!(
        store.dialect(),
        Dialect::Postgres,
        "the Postgres side of this comparison is not Postgres; {} points at the wrong engine",
        templedb_db::WRITE_URL_ENV
    );
    // [`graph_postgres_arm`]'s premise, unchanged and for the same two
    // tables: a leftover row below the band either collides with a
    // generated `UNIQUE(kind, external_ref)` or adds an edge to the
    // aggregate, and this half's answer is a count.
    for table in ["entities", "relations"] {
        let extra: i64 = store
            .query(
                &format!("SELECT COUNT(*) FROM {table} WHERE id < ?1"),
                &[templedb_db::Value::from(ID_BAND)],
            )
            .unwrap()[0]
            .get_i64(0)
            .unwrap();
        assert_eq!(
            extra, 0,
            "the scratch `{table}` holds {extra} row(s) below id {ID_BAND}. Each one can join \
             into this half's aggregate, so clear them before reading its result"
        );
    }
    store
}

/// `slug | total_imports | dead_candidates` per row, in the order the
/// query returned them.
///
/// `escape_debug` on the slug, for [`rendered_search`]'s reason: two
/// cases produce a slug holding a U+0000, and a failure message that
/// prints one raw says nothing a reader can diff. Both counts are in the
/// comparison because [`A_BRIDGED_IMPORT_BESIDE_A_DEAD_ONE`] is the only
/// case in which they differ, and a renderer showing one of them would
/// make that case indistinguishable from the other six.
fn rendered_hygiene(rows: &[templedb_db::HygieneRow]) -> String {
    rows.iter()
        .map(|r| {
            format!(
                "{} | {} | {}\n",
                r.slug.escape_debug(),
                r.total_imports,
                r.dead_candidates
            )
        })
        .collect()
}

fn both_hygiene_arms(case: &HygieneCase, url: &str) -> (String, String) {
    let sqlite = hygiene(&hygiene_sqlite_arm(case))
        .unwrap_or_else(|e| panic!("{}: the SQLite arm: {e:?}", case.name));
    let postgres = hygiene(&hygiene_postgres_arm(case, url))
        .unwrap_or_else(|e| panic!("{}: the Postgres arm: {e:?}", case.name));
    (rendered_hygiene(&sqlite), rendered_hygiene(&postgres))
}

/// Both bands cleared, relations before entities, which the subset's
/// `REFERENCES` requires.
fn hygiene_teardown(url: &str) {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect for teardown");
    let mut tx = writer.transaction().unwrap();
    tx.execute("DELETE FROM relations WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.execute("DELETE FROM entities WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.commit().unwrap();
}

/// The comparison, with its one declared exception stated as a set.
///
/// Not `assert!(differing.is_empty())` like this file's other three
/// halves, because here two cases *must* differ and a target that
/// merely tolerated them would stop being able to tell a widening of
/// the divergence from the divergence itself. The set equality fails
/// in both directions: a third case drifting apart, and either of these
/// two quietly coming back together.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn the_two_hygiene_arms_agree_except_where_a_nul_precedes_the_separator() {
    let url = scratch_url();
    let mut differing = Vec::new();
    let mut detail = Vec::new();
    for case in HYGIENE_CASES {
        let (sqlite, postgres) = both_hygiene_arms(case, &url);
        if sqlite != postgres {
            differing.push(case.name);
            detail.push(format!(
                "case {}\n--- sqlite ---\n{sqlite}--- postgres ---\n{postgres}",
                case.name
            ));
        }
    }
    hygiene_teardown(&url);
    assert_eq!(
        differing,
        HYGIENE_DIVERGING,
        "the set of `hygiene` cases whose arms disagree is not the declared one. See \
         `hygiene`'s doc comment: exactly the two refs holding a U+0000 before their first \
         separator may differ, because SQLite's `substr` truncates there and Postgres has no \
         such rule.\n\n{}",
        detail.join("\n")
    );
    println!(
        "hygiene: {} generated cases over `instr`/`strpos`, two of them refs with no \
         separator at all — which aborted the Postgres arm before this step — and {} \
         declared divergences where a U+0000 precedes the separator",
        HYGIENE_CASES.len(),
        HYGIENE_DIVERGING.len()
    );
}

/// Each arm against its own rule, computed in Rust.
///
/// This is the test that makes the one above safe to read. Two arms
/// rendered from one query text can agree about a wrong answer — the
/// shape this README calls *a hand-written key list blinds BOTH sides
/// of a byte-diff* — and here the risk is sharper, because the arms are
/// *expected* to differ on two cases, so an agreement check alone
/// cannot tell a correct divergence from two wrong answers.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn each_hygiene_arm_returns_the_slugs_its_own_rule_names() {
    let url = scratch_url();
    let mut wrong = Vec::new();
    for case in HYGIENE_CASES {
        let (sqlite, postgres) = both_hygiene_arms(case, &url);
        for (arm, got, want) in [
            (
                "sqlite",
                &sqlite,
                rendered_hygiene_expectation(case, upstream_slug),
            ),
            (
                "postgres",
                &postgres,
                rendered_hygiene_expectation(case, postgres_slug),
            ),
        ] {
            if **got != want {
                wrong.push(format!(
                    "case {} on {arm}\n--- want ---\n{want}--- got ---\n{got}",
                    case.name
                ));
            }
        }
    }
    hygiene_teardown(&url);
    assert!(
        wrong.is_empty(),
        "{} arm-cases did not return the slugs their own rule names.\n\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The properties the section comment above claims the case table has,
/// asserted rather than described.
///
/// Hermetic: it reads the table and [`upstream_slug`], both of which are
/// arithmetic over constants, so it needs no server. The numerals are in
/// the assertions on purpose — a guard that recounts whatever it finds
/// pins nothing, which is the *anchor with no claim* shape this README
/// names.
#[test]
fn the_hygiene_cases_hold_the_shapes_this_half_claims() {
    let separatorless = HYGIENE_CASES
        .iter()
        .filter(|c| {
            c.dead
                .iter()
                .chain(c.bridged)
                .any(|(from, _)| !from.contains('/'))
        })
        .count();
    assert_eq!(
        separatorless,
        2, // a-ref-with-no-separator and an-empty-ref
        "the section comment above says two of these cases reach the negative length that \
         aborted the Postgres arm. A table with none of them would be green against the \
         unclamped query, which is the defect this half exists to hold"
    );
    let escaped = HYGIENE_CASES
        .iter()
        .filter(|c| {
            c.dead
                .iter()
                .chain(c.bridged)
                .any(|(from, _)| from.contains('\u{0}'))
        })
        .count();
    assert_eq!(
        escaped,
        2, // a-separator-after-an-escape, two-slugs-that-differ-at-an-escape
        "two cases must carry a U+0000 in the ref the slug is cut from, or nothing here \
         distinguishes the escaped Postgres column from the raw SQLite one"
    );
    // The *fixture whose two orders agree* guard. Without a case in
    // which `total_imports` and `dead_candidates` differ, every row of
    // the comparison carries one number twice and the two expressions in
    // the outer SELECT are interchangeable.
    let distinguishing: Vec<&str> = HYGIENE_CASES
        .iter()
        .filter(|c| !c.bridged.is_empty())
        .map(|c| c.name)
        .collect();
    assert_eq!(
        distinguishing,
        vec!["a-bridged-import-beside-a-dead-one"],
        "exactly one case must bridge an import, so that `total_imports` and \
         `dead_candidates` are different numbers somewhere in this half"
    );
    let bridged = A_BRIDGED_IMPORT_BESIDE_A_DEAD_ONE;
    assert_eq!(
        rendered_hygiene_expectation(&bridged, upstream_slug),
        "proj | 2 | 1\n",
        "and that case's expected row must carry two different counts"
    );
    // The declared divergence, checked against the rules rather than
    // against the engines: a case is in `HYGIENE_DIVERGING` exactly when
    // the two rules disagree about it. Without this the constant would
    // be a list someone kept up to date by hand, which is the shape the
    // two engines could then both be wrong against.
    let by_rule: Vec<&str> = HYGIENE_CASES
        .iter()
        .filter(|c| {
            rendered_hygiene_expectation(c, upstream_slug)
                != rendered_hygiene_expectation(c, postgres_slug)
        })
        .map(|c| c.name)
        .collect();
    assert_eq!(
        by_rule, HYGIENE_DIVERGING,
        "`HYGIENE_DIVERGING` must be exactly the cases the two rules disagree about, or the \
         comparison above is asserting a list rather than a property"
    );
    // Both rules, pinned on the shapes that matter rather than being
    // whatever the functions happen to return. The last two rows are
    // the whole divergence: one value each, measured off the engines.
    for (ref_, sqlite_want, postgres_want) in [
        ("proj/src/a.rs", "proj", "proj"),
        ("a.rs", "", ""),
        ("/a.rs", "", ""),
        ("proj/", "proj", "proj"),
        ("a/b/c", "a", "a"),
        ("", "", ""),
        ("pr\u{0}oj/a.rs", "pr", "pr\u{0}oj"),
        ("a\u{0}b/x.rs", "a", "a\u{0}b"),
    ] {
        assert_eq!(
            upstream_slug(ref_),
            sqlite_want,
            "upstream's rule on `{}` — SQLite's `substr` truncates at the NUL where `instr` \
             did not",
            ref_.escape_debug()
        );
        assert_eq!(
            postgres_slug(ref_),
            postgres_want,
            "the Postgres rule on `{}`",
            ref_.escape_debug()
        );
    }
    // And the ordering claim the escape case rests on, which is a
    // property of the encoding rather than of either engine: escaping
    // must not reorder two slugs. Checked over the pair the case uses,
    // in the unit both collations compare in.
    let (raw_a, raw_b) = ("a\u{0}b", "a0b");
    assert!(
        raw_a.as_bytes() < raw_b.as_bytes(),
        "the fixture's two slugs must be orderable before the escape"
    );
    assert!(
        templedb_db::pgtext::escape(raw_a).as_bytes()
            < templedb_db::pgtext::escape(raw_b).as_bytes(),
        "the escape reorders `{}` against `{}`, so Postgres's `ORDER BY slug` under `C` \
         cannot agree with SQLite's under `BINARY`",
        raw_a.escape_debug(),
        raw_b.escape_debug()
    );
}

// ---------------------------------------------------------------------
// The `entity search` half: `LOWER(label)` / `LOWER(external_ref)` LIKE.
//
// Step 82, and the sixth case table. It is here rather than in its own
// file for the reason the fifth was: the one table it needs is
// `entities`, which [`GRAPH_SCHEMA`] already declares, and the question
// is this file's question. Unlike the fifth it needs `relations` for
// nothing — `search_entities` reads `entities` alone, with no join at
// all — so it reuses `GRAPH_SCHEMA` for one of that constant's two
// tables and not for both. The justfile's `backend-test` comment is the
// other statement about this and says the same.
//
// # What makes this half different from the five above
//
// It is the only one whose compared expression is the command's
// **whole predicate**. `search.rs`'s `LIKE` (the fourth half) is a
// prefilter: `textsearch` narrows its rows in Rust afterwards, against
// the unescaped text, so a candidate the escape adds is dropped before
// anything is printed and the arm is merely broader. There is no such
// stage below `search_entities` — the rows the `LIKE` selects are the
// rows `entity search` prints. So the same escape, over the same
// alphabet, is a *wider candidate set* one file away and a **wrong row**
// here.
//
// It is also the second half to declare a divergence rather than assert
// agreement, and the first to declare one that needs **no control
// character in the input**: `A_TERM_THE_ESCAPE_CREATES` searches for
// `0b`, which is seven ASCII bytes short of exotic.
//
// # What is compared, and what is deliberately not
//
// *Which rows the predicate selects*, as a sorted set of
// `external_ref | label` lines — not the order they come back in. The
// `ORDER BY` on these columns is step 81's subject and is pinned there,
// against `pgtext::escape` rather than against either engine; comparing
// it again here would make a planner's choice of aggregate look like a
// predicate bug. `EntityMatch` carries no `id`, so the rows are
// identified by their content, which is what a ghost row has to be
// recognised by anyway.
//
// Every case passes `kind` rather than `None`, for two reasons.
// `search_entities` has no id filter — it scans the whole table, unlike
// every other query in this file — so a row another half left behind
// would be a match rather than a collision. And the `Some` branch is
// the one that renumbers the limit placeholder from `?2` to `?3`, which
// is a thing the two dialects spell differently.

/// Which of the two searched columns a case puts its payload in.
///
/// Both, across the table, and that is a fixture property rather than a
/// decoration: the predicate is a two-term `OR`, so a table that
/// exercised only `label` would stay green with the `external_ref`
/// disjunct deleted. [`the_search_term_cases_hold_the_shapes_this_half_claims`]
/// asserts the coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TermColumn {
    Label,
    ExternalRef,
}

/// One `entity search` comparison: some entities, and a query.
struct SearchTermCase {
    name: &'static str,
    column: TermColumn,
    /// The **logical** column values — what the rows mean, before
    /// `mirror`'s escape. The Postgres arm stores
    /// `pgtext::escape` of each; the SQLite arm stores them as they are.
    values: &'static [&'static str],
    /// What `entity search` is given, verbatim and unlowered.
    term: &'static str,
}

/// The kind every generated row carries, and no other row anywhere does.
///
/// A value no live ingester writes and no other half of this file
/// inserts, because it is the only thing narrowing the scan.
const TERM_KIND: &str = "Step82Term";

/// The `external_ref` a [`TermColumn::Label`] case gives its rows.
///
/// It has to be **inert** — matching no case's term under either rule —
/// or a row would be selected by the filler rather than by the payload
/// and the case would be measuring the wrong column. That is asserted,
/// not assumed: see the guard, which checks every filler against every
/// term under both rules. It is also distinct per row, because
/// `UNIQUE(kind, external_ref)` is declared on both arms.
fn filler_ref(i: usize) -> String {
    format!("zz/f{i}")
}

/// The ordinary shape, and the one a reader should be able to predict.
const AN_ORDINARY_ASCII_TERM: SearchTermCase = SearchTermCase {
    name: "an-ordinary-ascii-term",
    column: TermColumn::Label,
    values: &[
        "DeployCommands.deploy",
        "SafeDeploymentQueries",
        "unrelated",
    ],
    term: "deploy",
};

/// The first of `search_entities`'s two divergences from Python, which
/// is about `escape_like` and not about either backend.
///
/// Python interpolates the query raw, so `deploy_` is the pattern
/// `%deploy_%` and matches `deploymrun` too. Both arms here escape it,
/// so both select `deploy_run` alone — the case exists to keep that
/// true, since deleting `escape_like` would make *both* arms return two
/// rows and the agreement check would not notice.
const A_TERM_WITH_A_LIKE_METACHARACTER: SearchTermCase = SearchTermCase {
    name: "a-term-with-a-like-metacharacter",
    column: TermColumn::Label,
    values: &["deploy_run", "deploymrun"],
    term: "deploy_",
};

/// The payload in the other column, so the second disjunct is reached.
const THE_REF_COLUMN_IS_SEARCHED_TOO: SearchTermCase = SearchTermCase {
    name: "the-ref-column-is-searched-too",
    column: TermColumn::ExternalRef,
    values: &["mach/zMothership2", "mach/other"],
    term: "mothership",
};

/// The case fold, on the claim that used to sit in `search_entities`.
///
/// That comment said Postgres's `lower()` "is *not* ASCII-only — it is
/// locale-aware — so this is one of the places where a non-ASCII query
/// could disagree across backends". Measured 2026-12-22, it is false on
/// both halves: `lower()` takes its collation from its argument, the
/// schema declares both columns `COLLATE "C"`, and this cluster is
/// `datcollate=C` besides, so the fold is ASCII-only on both engines.
///
/// The case is a *match* and not an empty result, which matters — two
/// arms agreeing about nothing agree about nothing. Searching `Ä` finds
/// `ä` and does not find `Ä`, on both engines, because the pattern is
/// folded by Rust's full-Unicode `to_lowercase` and the column by SQL's
/// ASCII-only `LOWER`. That is the "half-working in both
/// implementations" behaviour the function reproduces on purpose.
const A_NON_ASCII_TERM: SearchTermCase = SearchTermCase {
    name: "a-non-ascii-term",
    column: TermColumn::Label,
    values: &["Ä", "ä"],
    term: "Ä",
};

/// A term holding the escape introducer, which is the case the term
/// escape this step added exists for.
///
/// `argv` can carry a U+0001, so this one is reachable from a shell.
/// Before the escape the Postgres pattern was a raw U+0001, which is a
/// substring of the stored form of **both** a U+0000 and a U+0001 — so
/// the arm returned two rows against SQLite's one. Escaped, the pattern
/// is U+0001 `'1'` and selects only the row that really holds a U+0001.
const A_TERM_HOLDING_THE_INTRODUCER: SearchTermCase = SearchTermCase {
    name: "a-term-holding-the-introducer",
    column: TermColumn::Label,
    values: &["a\u{1}b", "a\u{0}b", "a1b"],
    term: "\u{1}",
};

/// A term holding a U+0000, which `argv` cannot carry and a library
/// caller can.
///
/// Before the escape this did not answer wrongly on Postgres, it
/// **failed**: the server rejects a parameter containing a NUL on the
/// wire with `invalid byte sequence for encoding "UTF8": 0x00`,
/// measured. The same reach `search.rs` records for the same branch.
///
/// **A declared divergence, and the one pointing the other way.** What
/// the first run of this half found is that SQLite's `LIKE` truncates
/// its *pattern* at the NUL, so upstream's pattern degenerates to `%`
/// and `entity search` returns **every** row rather than the rows
/// holding a NUL. Three here, against the Postgres arm's one. The port
/// does not reproduce that; see [`upstream_selects`] for the
/// measurement and the README for why.
const A_TERM_HOLDING_A_NUL: SearchTermCase = SearchTermCase {
    name: "a-term-holding-a-nul",
    column: TermColumn::Label,
    values: &["a\u{0}b", "a\u{1}b", "a0b"],
    term: "\u{0}",
};

/// The control for the truncation, and the case that tells "the pattern
/// stops at the NUL" from "a NUL means match everything".
///
/// The term is `a<NUL>zzz`, so the surviving pattern is `%a` — *ends
/// with* `a`, which selects one of these three rows and not the other
/// two. Read whole, `%a<NUL>zzz%` would select none of them. The bare
/// U+0000 case above cannot make that distinction: an empty head
/// matches everything under either reading.
///
/// Declared diverging for the same reason as that one, and the Postgres
/// arm selects nothing here, because no stored value contains
/// `a` U+0001 `0zzz`.
const A_TERM_WITH_A_NUL_IN_THE_MIDDLE: SearchTermCase = SearchTermCase {
    name: "a-term-with-a-nul-in-the-middle",
    column: TermColumn::Label,
    values: &["xa", "ax", "zz"],
    term: "a\u{0}zzz",
};

/// **The first declared divergence, and the one with nothing exotic in
/// its input.**
///
/// The stored form of `a\0b` is `a` U+0001 `'0'` `b`, which contains the
/// substring `0b`. The SQLite text does not. So `entity search 0b`
/// selects that row on Postgres and not on SQLite, and the row it
/// returns has a `label` — unescaped on the way out by `backend/pg.rs`,
/// so printed as the bytes SQLite holds — with no `0b` anywhere in it.
///
/// Escaping the term cannot close this: `escape("0b")` is `0b`, because
/// the term holds neither character the encoding touches. What would
/// close it is unescaping the *column*, and that is the expression step
/// 81 declined to inline for the same reason — it spells `E'\x010'`
/// inside SQL where nothing ties it to `pgtext`. See the README.
const A_TERM_THE_ESCAPE_CREATES: SearchTermCase = SearchTermCase {
    name: "a-term-the-escape-creates",
    column: TermColumn::Label,
    values: &["a\u{0}b", "plain"],
    term: "0b",
};

/// The second declared divergence: the same thing through the other tag.
///
/// `'1'` is what a U+0001 is stored as, so `1b` is a ghost over
/// `a\u{1}b` exactly as `0b` is over `a\u{0}b`. Two cases and not one
/// because the two tags are two constants in `pgtext`, and a change to
/// either is a change to what an ASCII term can conjure.
///
/// In the `external_ref` column, so that the divergence is shown not to
/// be a property of `label`.
const A_TERM_THE_ESCAPE_CREATES_FROM_AN_INTRODUCER: SearchTermCase = SearchTermCase {
    name: "a-term-the-escape-creates-from-an-introducer",
    column: TermColumn::ExternalRef,
    values: &["a\u{1}b", "plain"],
    term: "1b",
};

const SEARCH_TERM_CASES: &[SearchTermCase] = &[
    AN_ORDINARY_ASCII_TERM,
    A_TERM_WITH_A_LIKE_METACHARACTER,
    THE_REF_COLUMN_IS_SEARCHED_TOO,
    A_NON_ASCII_TERM,
    A_TERM_HOLDING_THE_INTRODUCER,
    A_TERM_HOLDING_A_NUL,
    A_TERM_WITH_A_NUL_IN_THE_MIDDLE,
    A_TERM_THE_ESCAPE_CREATES,
    A_TERM_THE_ESCAPE_CREATES_FROM_AN_INTRODUCER,
];

/// The cases whose two arms are **expected** to return different rows.
///
/// Stated as a set and compared as one, for [`HYGIENE_DIVERGING`]'s
/// reason: a fifth case drifting apart and any of these four coming
/// back together are both failures, and a target that merely tolerated
/// a difference could tell neither. The guard below recomputes this
/// from the two rules rather than trusting the list.
///
/// **They are two kinds pointing in opposite directions**, which is why
/// this half declares rather than asserts and why the list is not
/// summarised by a count:
///
/// * The first two are SQLite truncating its pattern at a U+0000, so
///   *upstream* answers a question nobody asked — `%` — and the
///   Postgres arm answers the one that was. Only a library caller can
///   reach them; `argv` carries no NUL.
/// * The last two are the stored escape putting an ASCII substring into
///   a column that does not contain it, so the *Postgres arm* returns a
///   row upstream correctly omits. Any shell can reach them.
const SEARCH_TERM_DIVERGING: &[&str] = &[
    "a-term-holding-a-nul",
    "a-term-with-a-nul-in-the-middle",
    "a-term-the-escape-creates",
    "a-term-the-escape-creates-from-an-introducer",
];

/// One case's rows as `(id, external_ref, label)`, logical values.
fn search_term_rows(case: &SearchTermCase) -> Vec<(i64, String, Option<String>)> {
    case.values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let id = ID_BAND + i as i64;
            match case.column {
                TermColumn::Label => (id, filler_ref(i), Some((*v).to_string())),
                TermColumn::ExternalRef => (id, (*v).to_string(), None),
            }
        })
        .collect()
}

/// SQL's `LOWER()` on both engines: ASCII and nothing else.
fn sql_lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

/// Everything before the first U+0000, which is as much of a `text`
/// value as SQLite's `LIKE` reads.
fn nul_truncated(s: &str) -> &str {
    match s.find('\u{0}') {
        Some(i) => &s[..i],
        None => s,
    }
}

/// Upstream's rule, which is the SQLite arm's rule.
///
/// `LOWER(col) LIKE '%' || escape_like(lower(term)) || '%'` would reduce
/// to a substring test once `escape_like` has made the term a literal:
/// the column is ASCII-lowered by SQL, the term is Unicode-lowered by
/// Rust, and SQLite's own ASCII fold inside `LIKE` then adds nothing
/// because both sides already carry it.
///
/// **It does not reduce to that, and the first run of
/// [`each_search_term_arm_selects_the_rows_its_own_rule_names`] is what
/// said so** — this function was `sql_lower(value).contains(lower(term))`
/// and the SQLite arm returned three rows where it predicted one.
/// Measured on SQLite 3.53.3, over a column holding the three bytes of
/// `a<NUL>b`:
///
/// ```text
/// hex(v)                                610062   all three, intact
/// hex(lower(v))  on 'a<NUL>B'           610062   folds past the NUL
/// v LIKE 'a'                            1        value stops at it
/// v LIKE '%b'                           0        value stops at it
/// v LIKE 'a_b'                          0        value stops at it
/// <4 rows> WHERE v LIKE '%<NUL>%'       all 4    pattern stops at it
/// <4 rows> WHERE v LIKE '%<NUL>qqq%zzz%' all 4   pattern stops at it
/// ```
///
/// So `LIKE` truncates **both** of its arguments at the first U+0000,
/// where `lower`, `instr` and `hex` all read past one. The second
/// pattern row is the control: read whole it could match nothing, so
/// matching everything is truncation and not breadth. That makes a
/// `%<head><NUL><tail>%` pattern into `%<head>` — *ends with* `head`,
/// and *matches everything* when `head` is empty, which is what a bare
/// U+0000 term is.
///
/// This is step 81's finding one function along: that step measured
/// `substr` stopping where `instr` did not, in `summary.rs`. `LIKE` is a
/// third member of the same family and the only one whose truncation
/// reaches a shipped predicate.
fn upstream_selects(value: &str, term: &str) -> bool {
    let lowered = term.to_lowercase();
    let folded = sql_lower(nul_truncated(value));
    match lowered.find('\u{0}') {
        Some(i) => folded.ends_with(&lowered[..i]),
        None => folded.contains(&lowered),
    }
}

/// The Postgres arm's rule: the same test over the **stored** column and
/// the **escaped** pattern.
///
/// No truncation branch, and that is not an omission. Postgres `text`
/// cannot hold a U+0000 at all — which is the whole reason `pgtext`
/// exists — so neither the stored column nor the escaped pattern can
/// contain one, and there is nothing for a `LIKE` to stop at.
fn postgres_selects(value: &str, term: &str) -> bool {
    let stored = templedb_db::pgtext::escape(value);
    let pattern = templedb_db::pgtext::escape(&term.to_lowercase()).into_owned();
    sql_lower(&stored).contains(&pattern)
}

/// One match as a line, by content, since `EntityMatch` has no id.
fn rendered_match_line(external_ref: Option<&str>, label: Option<&str>) -> String {
    format!(
        "{} | {}\n",
        external_ref.unwrap_or("(null)").escape_debug(),
        label.unwrap_or("(null)").escape_debug()
    )
}

/// What a rule says the case should select, sorted and rendered.
fn search_term_expectation(case: &SearchTermCase, selects: fn(&str, &str) -> bool) -> String {
    let mut lines: Vec<String> = search_term_rows(case)
        .into_iter()
        .filter(|(_, ext, label)| {
            selects(ext, case.term) || label.as_deref().is_some_and(|l| selects(l, case.term))
        })
        .map(|(_, ext, label)| rendered_match_line(Some(&ext), label.as_deref()))
        .collect();
    lines.sort();
    lines.concat()
}

/// What an arm actually returned, in the same shape.
fn rendered_matches(rows: &[templedb_db::EntityMatch]) -> String {
    let mut lines: Vec<String> = rows
        .iter()
        .map(|r| rendered_match_line(r.external_ref.as_deref(), r.label.as_deref()))
        .collect();
    lines.sort();
    lines.concat()
}

/// One case's entities in a fresh in-memory SQLite.
///
/// Both text columns go in as `CAST(x'…' AS TEXT)`, which is
/// [`hygiene_sqlite_arm`]'s device and for its reason: three cases carry
/// a U+0000 and an interpolated statement would be truncated at it
/// rather than rejected.
fn search_term_sqlite_arm(case: &SearchTermCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(GRAPH_SCHEMA)
        .expect("the generated schema");
    let hex = |s: &str| -> String { s.as_bytes().iter().map(|b| format!("{b:02x}")).collect() };
    let mut batch = String::new();
    for (id, ext, label) in search_term_rows(case) {
        let label_sql = match &label {
            Some(l) => format!("CAST(x'{}' AS TEXT)", hex(l)),
            None => "NULL".to_string(),
        };
        batch.push_str(&format!(
            "INSERT INTO entities (id, kind, external_ref, source_authority, label, observed_at) \
             VALUES ({id}, '{TERM_KIND}', CAST(x'{}' AS TEXT), 'templedb', {label_sql}, \
             '2026-10-01 00:00:00');\n",
            hex(&ext)
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting entities: {e:?}", case.name));
    assert_eq!(
        store.dialect(),
        Dialect::Sqlite,
        "the SQLite side of this comparison is not SQLite"
    );
    store
}

/// One case's entities in the scratch Postgres, both text columns stored
/// **escaped** — `templedb_db::pgtext::escape` and not a copy of it,
/// because this is `mirror`'s transform called the way `mirror` calls
/// it. `mirror` escapes every text column, and these are the two this
/// query reads.
fn search_term_postgres_arm(case: &SearchTermCase, url: &str) -> PgStore {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    {
        let mut tx = writer.transaction().unwrap();
        tx.execute("DELETE FROM entities WHERE id >= $1", &[&ID_BAND])
            .unwrap();
        for (id, ext, label) in search_term_rows(case) {
            let stored_ref = templedb_db::pgtext::escape(&ext).into_owned();
            let stored_label = label.map(|l| templedb_db::pgtext::escape(&l).into_owned());
            tx.execute(
                "INSERT INTO entities (id, kind, external_ref, source_authority, label, \
                 observed_at) VALUES ($1, $2, $3, 'templedb', $4, '2026-10-01 00:00:00')",
                &[&id, &TERM_KIND, &stored_ref, &stored_label],
            )
            .unwrap_or_else(|e| panic!("{}: inserting entity {id}: {e:?}", case.name));
        }
        tx.commit().unwrap();
    }
    let store = PgStore::connect(url).expect("read the scratch database");
    assert_eq!(
        store.dialect(),
        Dialect::Postgres,
        "the Postgres side of this comparison is not Postgres; {} points at the wrong engine",
        templedb_db::WRITE_URL_ENV
    );
    store
}

/// A limit no case can reach, so `LIMIT` never decides an answer here.
const TERM_LIMIT: i64 = 100;

fn both_search_term_arms(case: &SearchTermCase, url: &str) -> (String, String) {
    let sqlite = templedb_db::search_entities(
        &search_term_sqlite_arm(case),
        case.term,
        Some(TERM_KIND),
        TERM_LIMIT,
    )
    .unwrap_or_else(|e| panic!("{}: the SQLite arm: {e:?}", case.name));
    let postgres = templedb_db::search_entities(
        &search_term_postgres_arm(case, url),
        case.term,
        Some(TERM_KIND),
        TERM_LIMIT,
    )
    .unwrap_or_else(|e| panic!("{}: the Postgres arm: {e:?}", case.name));
    (rendered_matches(&sqlite), rendered_matches(&postgres))
}

fn search_term_teardown(url: &str) {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect for teardown");
    let mut tx = writer.transaction().unwrap();
    tx.execute("DELETE FROM entities WHERE id >= $1", &[&ID_BAND])
        .unwrap();
    tx.commit().unwrap();
}

/// The comparison, with its two declared exceptions stated as a set.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn the_two_search_term_arms_agree_except_where_an_ascii_term_matches_the_escape() {
    let url = scratch_url();
    let mut differing = Vec::new();
    let mut detail = Vec::new();
    for case in SEARCH_TERM_CASES {
        let (sqlite, postgres) = both_search_term_arms(case, &url);
        if sqlite != postgres {
            differing.push(case.name);
            detail.push(format!(
                "case {}\n--- sqlite ---\n{sqlite}--- postgres ---\n{postgres}",
                case.name
            ));
        }
    }
    search_term_teardown(&url);
    assert_eq!(
        differing,
        SEARCH_TERM_DIVERGING,
        "the set of `entity search` cases whose arms disagree is not the declared one. Two \
         kinds may differ and nothing else: a term holding a U+0000, where SQLite truncates its \
         own LIKE pattern and upstream therefore answers `%`, and an ASCII term that is a \
         substring of the stored escape and of nothing in the SQLite text.\n\n{}",
        detail.join("\n")
    );
    // Reported as the two sets and not as their total, because the two
    // kinds point in opposite directions and a single count reads as
    // one finding. Derived from the terms rather than restated.
    let (truncating, conjuring): (Vec<&str>, Vec<&str>) =
        SEARCH_TERM_DIVERGING.iter().partition(|name| {
            SEARCH_TERM_CASES
                .iter()
                .find(|c| c.name == **name)
                .is_some_and(|c| c.term.contains('\u{0}'))
        });
    println!(
        "entity search: {} generated cases over `LOWER(label)`/`LOWER(external_ref)` LIKE. \
         Declared divergences, {} of them, in two kinds: {:?} where SQLite truncates its LIKE \
         pattern at a U+0000 so upstream answers `%` and the Postgres arm answers the question \
         asked, and {:?} where the stored escape puts a plain ASCII substring into a column \
         that holds none, so the Postgres arm returns a row upstream correctly omits",
        SEARCH_TERM_CASES.len(),
        SEARCH_TERM_DIVERGING.len(),
        truncating,
        conjuring,
    );
}

/// Each arm against its own rule, computed in Rust.
///
/// [`each_hygiene_arm_returns_the_slugs_its_own_rule_names`]'s argument,
/// and sharper here: two of these cases are *expected* to differ, so an
/// agreement check alone cannot tell a correct divergence from two wrong
/// answers. It is also the only test that can see a sabotage moving both
/// arms together — swapping the two `LOWER(...)` disjuncts, say.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn each_search_term_arm_selects_the_rows_its_own_rule_names() {
    let url = scratch_url();
    let mut wrong = Vec::new();
    for case in SEARCH_TERM_CASES {
        let (sqlite, postgres) = both_search_term_arms(case, &url);
        for (arm, got, want) in [
            (
                "sqlite",
                &sqlite,
                search_term_expectation(case, upstream_selects),
            ),
            (
                "postgres",
                &postgres,
                search_term_expectation(case, postgres_selects),
            ),
        ] {
            if **got != want {
                wrong.push(format!(
                    "case {} on {arm}\n--- want ---\n{want}--- got ---\n{got}",
                    case.name
                ));
            }
        }
    }
    search_term_teardown(&url);
    assert!(
        wrong.is_empty(),
        "{} arm-cases did not select the rows their own rule names.\n\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The properties the section comment above claims, asserted.
///
/// Hermetic: every arm of it is arithmetic over constants and
/// `pgtext::escape`, so it needs no server.
#[test]
fn the_search_term_cases_hold_the_shapes_this_half_claims() {
    // Both searched columns are reached. Without a case in each, one of
    // the predicate's two disjuncts could be deleted and this half would
    // stay green — the *fixture whose two orders agree* shape.
    for column in [TermColumn::Label, TermColumn::ExternalRef] {
        assert!(
            SEARCH_TERM_CASES.iter().any(|c| c.column == column),
            "no case puts its payload in {column:?}, so the `OR` in `search_entities`'s \
             predicate has a disjunct nothing here reads"
        );
    }
    // Exactly one term degenerates to `%` under upstream's rule, and it
    // is named. A second one appearing is not a failure of this half so
    // much as a case whose column attribution stops meaning anything,
    // so it has to be declared rather than discovered.
    let degenerate: Vec<&str> = SEARCH_TERM_CASES
        .iter()
        .filter(|c| c.term.to_lowercase().starts_with('\u{0}'))
        .map(|c| c.name)
        .collect();
    assert_eq!(
        degenerate,
        vec!["a-term-holding-a-nul"],
        "a term whose first character is a U+0000 leaves upstream the pattern `%`, which \
         selects every row by every column. Exactly one case may be that, because the filler \
         inertness below cannot hold for it — nothing is inert against `%`"
    );
    // The filler `external_ref` must otherwise be inert, or a `Label`
    // case would be selecting rows by the wrong column. Checked against
    // every non-degenerate term in the table under both rules, rather
    // than against the one case it was written beside.
    for case in SEARCH_TERM_CASES {
        for i in 0..case.values.len() {
            let filler = filler_ref(i);
            for other in SEARCH_TERM_CASES {
                if degenerate.contains(&other.name) {
                    continue;
                }
                assert!(
                    !upstream_selects(&filler, other.term)
                        && !postgres_selects(&filler, other.term),
                    "the filler ref `{filler}` matches the term of case `{}` under one of the \
                     two rules, so a `Label` case would select a row by its filler",
                    other.name
                );
            }
        }
    }
    // The declared divergence, recomputed from the two rules. Without
    // this `SEARCH_TERM_DIVERGING` is a hand-kept list, which is the
    // shape both engines could then be measured wrong against.
    let by_rule: Vec<&str> = SEARCH_TERM_CASES
        .iter()
        .filter(|c| {
            search_term_expectation(c, upstream_selects)
                != search_term_expectation(c, postgres_selects)
        })
        .map(|c| c.name)
        .collect();
    assert_eq!(
        by_rule, SEARCH_TERM_DIVERGING,
        "`SEARCH_TERM_DIVERGING` must be exactly the cases the two rules disagree about, or the \
         comparison above is asserting a list rather than a property"
    );
    // Both rules, pinned pointwise on the shapes that matter. Fifteen
    // pairs, of which **five** are pairs the two rules answer
    // differently — and they are three mechanisms and not two, which is
    // why they are grouped by the comments below rather than counted:
    // the *pattern* truncation (`zzz`/NUL and `xa`/`a<NUL>zzz`), the
    // *value* truncation (`a<NUL>b`/`b`, where the byte is really in the
    // column and only the Postgres arm can see it), and the stored
    // escape conjuring an ASCII substring (`0b`, `1b`).
    //
    // Five diverging *pairs* against four diverging *cases* is not an
    // inconsistency: a case is a term plus a table of rows, so a case
    // diverges when any of its rows does, and the value truncation
    // reaches no case's fixture. Two numbers of two different things,
    // both recomputed above rather than restated.
    //
    // The pairs the term escape closes are rows 6 to 8: a U+0001 term
    // against a U+0001 value and against a U+0000 one, and a U+0000 term
    // against the value that holds it. All three agree, and before the
    // escape the first two did not and the third was a wire error.
    let rule_pairs: &[(&str, &str, bool, bool)] = &[
        ("DeployCommands.deploy", "deploy", true, true),
        ("deploy_run", "deploy_", true, true),
        ("deploymrun", "deploy_", false, false),
        ("Ä", "Ä", false, false),
        ("ä", "Ä", true, true),
        ("a\u{1}b", "\u{1}", true, true),
        ("a\u{0}b", "\u{1}", false, false),
        // The pattern truncation: a bare NUL term is `%`, so upstream
        // selects a row with no NUL in it at all, and the Postgres arm
        // selects only the row that has one.
        ("a\u{0}b", "\u{0}", true, true),
        ("zzz", "\u{0}", true, false),
        // And the `ends with` branch, which the bare NUL cannot pin.
        ("xa", "a\u{0}zzz", true, false),
        ("ax", "a\u{0}zzz", false, false),
        // The *value* truncation, which is the other half of the same
        // measurement: `a<NUL>b` is `a` to a `LIKE` and `a\0b` to
        // `lower`, `instr` and `hex`. Both arms say `true` for `a`
        // and they part on `b`, which is really in the column and which
        // only the Postgres arm can see.
        ("a\u{0}b", "a", true, true),
        ("a\u{0}b", "b", false, true),
        // The stored escape, conjuring an ASCII substring.
        ("a\u{0}b", "0b", false, true),
        ("a\u{1}b", "1b", false, true),
    ];
    for &(value, term, sqlite_want, postgres_want) in rule_pairs {
        assert_eq!(
            upstream_selects(value, term),
            sqlite_want,
            "upstream's rule on value `{}` for term `{}`",
            value.escape_debug(),
            term.escape_debug()
        );
        assert_eq!(
            postgres_selects(value, term),
            postgres_want,
            "the Postgres rule on value `{}` for term `{}`",
            value.escape_debug(),
            term.escape_debug()
        );
    }
    // The two numerals the comment above this table states, pinned where
    // they are stated rather than counted by a reader. The README says
    // "fifteen pairs" and "five of them diverge"; that sentence was
    // written as "fourteen" once and nothing could tell.
    assert_eq!(
        rule_pairs.len(),
        15,
        "the pair count this table's comment and the README both state"
    );
    assert_eq!(
        rule_pairs.iter().filter(|p| p.2 != p.3).count(),
        5,
        "the number of pinned pairs the two rules answer differently, which is five against the \
         four diverging *cases* because a case diverges only when one of its own fixture's rows \
         does, and the value truncation reaches no case's fixture"
    );
    // And the claim the two divergences rest on, against
    // `pgtext::escape` itself rather than against a reading of it: the
    // stored form holds the ASCII term and the logical value does not.
    for (value, term) in [("a\u{0}b", "0b"), ("a\u{1}b", "1b")] {
        assert!(
            !value.contains(term) && templedb_db::pgtext::escape(value).contains(term),
            "`{}` is a declared divergence only while `{}` is absent from the value and present \
             in its stored form; give `pgtext` a different tag and the case passes while asking \
             nothing",
            term,
            term
        );
    }
    // The term escape is a no-op for every term without a control
    // character, which is what makes it affordable on a scanned column.
    for case in SEARCH_TERM_CASES {
        let lowered = case.term.to_lowercase();
        let touched = matches!(
            templedb_db::pgtext::escape(&lowered),
            std::borrow::Cow::Owned(_)
        );
        assert_eq!(
            touched,
            case.term.contains('\u{0}') || case.term.contains('\u{1}'),
            "case `{}`: `pgtext::escape` must allocate for exactly the terms holding a U+0000 \
             or a U+0001",
            case.name
        );
    }
}

// --- `checkouts::active`'s NULL sort key, and the directory it picks ---
//
// The seventh half, and the first whose subject is an `ORDER BY` on a
// **nullable** column rather than a dialect split. `checkouts::active`
// emits one SQL text for both engines, exactly as `search_entities` does
// — what differs is that the two engines place a NULL in a `DESC` sort
// oppositely, so the same query over the same rows returns them in a
// different order per backend.
//
// That makes the sentence beside [`NEVER_RECONCILED_M`] false, and it
// was true when it was written: "nothing here orders by a nullable
// column". It is corrected there rather than deleted, because the reason
// it gave — that a target comparing two engines over a function
// returning `Option`s should be the place that says so — is this half's
// own justification.
//
// # What makes this half different from the six above
//
// Every other comparison in this file is about *what a command prints*.
// This one is about **which directory a command reads**. `resolve` takes
// `[0]` of whichever bucket it filtered into, so the row the `ORDER BY`
// puts first is the tree `file where` probes. A listing in the wrong
// order is a cosmetic difference; this is a shipped command answering
// about a different tree.
//
// **One command and not two.** `file where` is the only caller of
// `active_checkouts` in `main.rs`; `status::checkout_info` is the
// library's second consumer of `resolve` and `vcs status` is not a
// ported command, so it has no caller and no sweep row — *the verdict
// that had no caller*, one function over. This comment said "`file
// where` probes and `vcs status` reports on" until that `grep` was
// actually run.
//
// # The input the live database cannot hold, and the schema that can
//
// The live column is `TEXT NOT NULL DEFAULT (datetime('now'))` and 0 of
// its rows are NULL, so no amount of diffing against real data reaches
// this. [`CHECKOUT_SCHEMA`] is the live table with that `NOT NULL`
// removed, which is what the mirrored subset declares — `checkout_at` is
// a sort key there and needs no constraint — and declaring it the live
// way on this arm would make the comparison impossible to state rather
// than merely hard to reach. So the NULL is this half's own input on
// both arms, by construction.
//
// # No session, and that is an argument rather than a convenience
//
// `resolve`'s step 1 — a tree this session owns — cannot be decided by
// an order: `checkouts_one_edit_per_session` is a partial UNIQUE index
// on `(project_id, session_id)` over active `edit` rows, so at most one
// row can match a given session and there is no `[0]` to take. Every
// case below therefore carries `session_id = NULL` and passes
// [`never_live`] for `is_live`, which **panics** if it is called at all.
// Steps 2 and 3 are the ones an order decides and the ones compared.
//
// # `is_dir` is declared, not stat'ed
//
// `resolve` is pure — `os.path.isdir` is a parameter here where it is a
// call inside upstream's decision — so a path whose leaf ends in
// [`GONE`] is the absent directory and nothing in this half touches a
// filesystem. **`the-newest-tree-is-gone` is the one case that carries
// an absent path**, which is enough: `extant` is applied to every bucket
// but the last fallback, and where it filters the head off a list the
// NULL's placement decides a different answer again. The guard below
// requires at least one such case and two surviving extant rows in each
// — not a count of the cases, which nothing reads.

/// The generated `checkouts` table: **the mirrored subset's own
/// declaration**, column for column.
///
/// Stated that way round rather than as "the live table with a
/// `NOT NULL` removed", because the subset drops **two** of them and
/// this half uses both — `checkout_at`, which is the sort key and the
/// subject, and `kind`, which live is
/// `TEXT NOT NULL DEFAULT 'scratch'` and which
/// [`NO_NULL_SORT_KEY_AT_ALL`] carries as a NULL on purpose. Verified
/// against `schema/postgres/001_read_subset.sql` and against the live
/// DDL, 2026-12-24.
///
/// Nine columns, because that is what the live table and the subset both
/// hold; `active` selects four of them and sorts on a fifth.
const CHECKOUT_SCHEMA: &str = "\
CREATE TABLE checkouts (
    id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL,
    checkout_path TEXT NOT NULL, branch_name TEXT DEFAULT 'main',
    checkout_at TEXT, last_sync_at TEXT,
    is_active INTEGER, kind TEXT, session_id INTEGER);";

/// The project every row below belongs to.
///
/// Its own id rather than [`ID_BAND`], which the `search_content` half
/// already uses for a `projects` row: both halves run under
/// `--test-threads=1` and both tear down, but a shared project id would
/// make one half's leaked row the other's fixture. The teardown here
/// names this id exactly and not a band.
const CHECKOUT_PROJECT: i64 = ID_BAND + 700;

/// The slug the generated project carries. Read by nothing — `active`
/// takes an id — and present because the live column is `NOT NULL`.
const CHECKOUT_SLUG: &str = "bp7-null-order";

/// The leaf suffix that means "this directory is not there".
///
/// A convention and not a `stat`: see the section comment.
const GONE: &str = "-gone";

/// One generated `checkouts` row, at the columns the query names.
///
/// `at` is `Option` because the whole half is about what happens when it
/// is `None`, and `active` is `Option` because one case retires a row.
#[derive(Debug, Clone, Copy)]
struct Tree {
    id: i64,
    /// The last component of `checkout_path`. The full path is
    /// [`tree_path`]'s, and a leaf ending in [`GONE`] is absent.
    leaf: &'static str,
    at: Option<&'static str>,
    kind: Option<&'static str>,
    is_active: i32,
}

/// One resolution comparison: some rows, and the three purposes.
struct CheckoutCase {
    name: &'static str,
    /// **In insert order**, which no assertion depends on and which is
    /// written newest-first anyway so a reader can see the sort invert
    /// it.
    rows: &'static [Tree],
}

/// The full `checkout_path` for a leaf.
///
/// Under `/bp7` rather than a temporary directory, so that a reader who
/// goes looking finds nothing and the section comment's claim — that
/// this half stats no path — is visible from the fixture.
fn tree_path(leaf: &str) -> String {
    format!("/bp7/{leaf}")
}

/// `os.path.isdir`, as this half declares it.
fn extant_leaf(path: &str) -> bool {
    !path.ends_with(GONE)
}

/// `is_live`, which must never be called: every row below is unowned.
fn never_live(session: i64) -> bool {
    panic!(
        "`is_live` was called for session {session}, so some case carries an owner. \
         This half's cases are all unowned on purpose — see its section comment on why \
         an owned tree cannot be chosen by an order."
    )
}

/// **The load-bearing case.** Two unowned edit trees, one with no date.
///
/// All three purposes resolve to `[0]` of a list the NULL's placement
/// reverses, so every one of them reads a different directory per
/// backend before the `NULLS LAST` this step added. `Build` reaches it
/// through `(extant(rows) or rows)[0]`, `Edit` through the adoptable
/// bucket and `Scan` through the canonical-or-newest fallback.
///
/// The third row is **retired and the newest of the three**, so the
/// `WHERE is_active = 1` the query carries is load-bearing here: drop it
/// and both arms agree on an answer the rule below says is wrong.
#[rustfmt::skip]
const TWO_UNOWNED_EDIT_TREES: &[Tree] = &[
    Tree { id: ID_BAND + 701, leaf: "a-retired", at: Some("2026-12-01 00:00:00"), kind: Some("edit"), is_active: 0 },
    Tree { id: ID_BAND + 702, leaf: "a-dated",   at: Some("2026-10-01 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 703, leaf: "a-nulled",  at: None,                       kind: Some("edit"), is_active: 1 },
];

/// The NULL row in the `canonical` bucket, where a *kind* filter
/// decides the answer after the order has already changed.
///
/// **The sharpest control in this half, and the first draft of its own
/// comment was wrong about it.** That draft said the order "cannot"
/// decide here; the guard below reported otherwise, because the two
/// placements really do return this case's two rows in opposite
/// sequences — `Build` and `Scan` then take the canonical row from
/// either end of it and `Edit` takes the one extant edit tree, so the
/// *directory* is the same and the *list* is not.
///
/// That is the distinction this whole half is about, and it is the one
/// case that exhibits it: a reversed listing that costs nothing against
/// a reversed listing that hands a command another tree. It is also the
/// control *the contract can be blind to a refusal* asks for, since a
/// table built only from inputs that must diverge cannot tell "the
/// clause works" from "the comparison is broken and everything
/// differs".
#[rustfmt::skip]
const THE_KIND_FILTER_DECIDES: &[Tree] = &[
    Tree { id: ID_BAND + 711, leaf: "b-canonical", at: None,                       kind: Some("canonical"), is_active: 1 },
    Tree { id: ID_BAND + 712, leaf: "b-edit",      at: Some("2026-10-01 00:00:00"), kind: Some("edit"),      is_active: 1 },
];

/// Two rows with no date at all, which tie on the sort key.
///
/// Step 44's lesson, stated as a case: *a NULL does not read as a value
/// that could collide*, and two rows sharing a NULL `checkout_at` are a
/// tie group exactly as two sharing a timestamp are. So this case needs
/// **both** keys — `NULLS LAST` to place the group and `id DESC` to
/// order inside it — and the two dated rows above the group tie as well,
/// so neither key is the only one doing work.
#[rustfmt::skip]
const TWO_NULLS_TIE_AND_ID_BREAKS_IT: &[Tree] = &[
    Tree { id: ID_BAND + 721, leaf: "c-dated-lo", at: Some("2026-10-02 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 722, leaf: "c-dated-hi", at: Some("2026-10-02 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 723, leaf: "c-null-lo",  at: None,                        kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 724, leaf: "c-null-hi",  at: None,                        kind: Some("edit"), is_active: 1 },
];

/// The newest tree is gone, so `extant` filters the head off the list
/// and the NULL's placement decides which of the survivors is first.
///
/// Three rows and not two, because with two the absent one is skipped on
/// both orders and the answer is the same either way — measured while
/// writing this case, and the reason it has a middle row at all.
#[rustfmt::skip]
const THE_NEWEST_TREE_IS_GONE: &[Tree] = &[
    Tree { id: ID_BAND + 731, leaf: "d-newest-gone", at: Some("2026-10-02 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 732, leaf: "d-older",       at: Some("2026-10-01 00:00:00"), kind: Some("edit"), is_active: 1 },
    Tree { id: ID_BAND + 733, leaf: "d-nulled",      at: None,                        kind: Some("edit"), is_active: 1 },
];

/// **The sharpest consequence**: the wrong arm hands a command a
/// `scratch` tree.
///
/// `scratch` is the role that may never be resolved to except through
/// the last-resort `(extant(rows) or rows)[0]`, which is why
/// `checkouts.rs` does not filter it out of `rows` on the way in. With
/// no canonical row and no owned session, `Build` and `Scan` reach that
/// branch — and with the scratch row carrying no date, a NULL-first
/// engine puts it at the head and returns it. Upstream's own words for
/// such a tree are "throwaway; NEVER resolved to, only usable when named
/// explicitly".
#[rustfmt::skip]
const A_SCRATCH_TREE_WINS_THE_LAST_RESORT: &[Tree] = &[
    Tree { id: ID_BAND + 741, leaf: "e-scratch", at: None,                        kind: Some("scratch"), is_active: 1 },
    Tree { id: ID_BAND + 742, leaf: "e-edit",    at: Some("2026-10-01 00:00:00"), kind: Some("edit"),    is_active: 1 },
];

/// No NULL anywhere, and a `kind` that *is* NULL.
///
/// The second control, and it carries the other nullable column on
/// purpose: a NULL `kind` matches no bucket in either implementation —
/// Python compares with `==` — so this row can only be reached by the
/// last-resort branch, and it is not the newest, so it is reached by
/// nothing. Two arms that agree here agree about a list with no NULL
/// sort key in it, which is the premise every diverging case above is
/// measured against.
#[rustfmt::skip]
const NO_NULL_SORT_KEY_AT_ALL: &[Tree] = &[
    Tree { id: ID_BAND + 751, leaf: "f-canonical", at: Some("2026-10-03 00:00:00"), kind: Some("canonical"), is_active: 1 },
    Tree { id: ID_BAND + 752, leaf: "f-edit",      at: Some("2026-10-02 00:00:00"), kind: Some("edit"),      is_active: 1 },
    Tree { id: ID_BAND + 753, leaf: "f-unkinded",  at: Some("2026-10-01 00:00:00"), kind: None,              is_active: 1 },
];

const CHECKOUT_CASES: &[CheckoutCase] = &[
    CheckoutCase {
        name: "two-unowned-edit-trees",
        rows: TWO_UNOWNED_EDIT_TREES,
    },
    CheckoutCase {
        name: "the-kind-filter-decides",
        rows: THE_KIND_FILTER_DECIDES,
    },
    CheckoutCase {
        name: "two-nulls-tie-and-id-breaks-it",
        rows: TWO_NULLS_TIE_AND_ID_BREAKS_IT,
    },
    CheckoutCase {
        name: "the-newest-tree-is-gone",
        rows: THE_NEWEST_TREE_IS_GONE,
    },
    CheckoutCase {
        name: "a-scratch-tree-wins-the-last-resort",
        rows: A_SCRATCH_TREE_WINS_THE_LAST_RESORT,
    },
    CheckoutCase {
        name: "no-null-sort-key-at-all",
        rows: NO_NULL_SORT_KEY_AT_ALL,
    },
];

/// The cases whose **answer** — the directory a purpose resolves to —
/// the NULL's placement moves.
///
/// Declared as a set and recomputed from the two placements by
/// [`the_checkout_cases_hold_the_shapes_this_half_claims`], which is the
/// `SEARCH_TERM_DIVERGING` rule one subject over: a case that stops
/// distinguishing the two orders is a case that has silently become a
/// control, and a seventh starting to distinguish them is a fixture
/// nobody meant to write. Neither is visible from a green agreement
/// check, because after `NULLS LAST` **all six cases agree on both
/// arms** — which is the point of the step and also the reason this
/// list cannot be derived from the comparison.
///
/// Four of six, against [`NULL_PLACEMENT_MOVES_THE_ORDER`]'s five. The
/// two lists are the half's subject: every case holding a NULL comes
/// back in a different sequence per backend, and in four of them that
/// sequence decides which tree a command reads.
const NULL_PLACEMENT_MOVES_THE_ANSWER: &[&str] = &[
    "two-unowned-edit-trees",
    "two-nulls-tie-and-id-breaks-it",
    "the-newest-tree-is-gone",
    "a-scratch-tree-wins-the-last-resort",
];

/// The cases whose **row order** the placement moves, which is a
/// superset and is every case with a NULL in it.
///
/// Kept as a separate list rather than folded into the one above
/// because the first draft of this half had only one, computed off a
/// rendering that held the order *and* the resolution — so
/// `the-kind-filter-decides` read as a diverging case when what diverges
/// there is the listing and not the answer. The guard recomputes both,
/// and requires the second to be a strict superset of the first: a case
/// that moves the answer without moving the order would mean `resolve`
/// had started reading something other than the sequence.
const NULL_PLACEMENT_MOVES_THE_ORDER: &[&str] = &[
    "two-unowned-edit-trees",
    "the-kind-filter-decides",
    "two-nulls-tie-and-id-breaks-it",
    "the-newest-tree-is-gone",
    "a-scratch-tree-wins-the-last-resort",
];

/// This port's `ORDER BY checkout_at DESC NULLS LAST, id DESC`, in Rust.
///
/// `nulls_last` is a parameter and not a constant so that the *other*
/// placement — Postgres's bare-`DESC` answer, which is what this step
/// fixed — stays computable: the guard below recomputes
/// [`NULL_PLACEMENT_MOVES_THE_ANSWER`] by running both.
fn active_order(rows: &[Tree], nulls_last: bool) -> Vec<Tree> {
    let mut out: Vec<Tree> = rows.iter().copied().filter(|t| t.is_active == 1).collect();
    out.sort_by(|a, b| {
        let key = match (a.at, b.at) {
            (None, Some(_)) => {
                if nulls_last {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Less
                }
            }
            (Some(_), None) => {
                if nulls_last {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                }
            }
            // `DESC` on the key itself, and `Equal` for two NULLs —
            // which is the tie `id DESC` then breaks.
            (x, y) => y.cmp(&x),
        };
        key.then(b.id.cmp(&a.id))
    });
    out
}

/// A `Tree` list as the rows `active` would have returned.
fn as_checkouts(rows: &[Tree]) -> Vec<templedb_db::Checkout> {
    rows.iter()
        .map(|t| templedb_db::Checkout {
            id: t.id,
            path: tree_path(t.leaf),
            kind: t.kind.map(str::to_string),
            session_id: None,
        })
        .collect()
}

/// The order, and the directory each purpose resolves to.
///
/// Both halves are compared, and the order is the first of them for a
/// reason: a case whose three purposes happen to agree would otherwise
/// hide a reversed list, and the list is what the clause decides.
///
/// `repo_url` is `None` throughout — the fallback is `file where`'s and
/// has nothing to do with an order — so a case that resolves to nothing
/// prints `<none>` rather than a directory from somewhere else.
fn rendered_resolution(rows: &[templedb_db::Checkout]) -> String {
    format!("{}{}", rendered_order(rows), rendered_purposes(rows))
}

/// The sequence `active` returned, as ids.
fn rendered_order(rows: &[templedb_db::Checkout]) -> String {
    let ids: Vec<String> = rows.iter().map(|c| c.id.to_string()).collect();
    format!("order {}\n", ids.join(" "))
}

/// The directory each purpose resolves to — the half of the rendering
/// that is an *answer* rather than a listing.
///
/// Separate from [`rendered_order`] because the two are different
/// claims: a reversed list costs nothing when a `kind` filter picks the
/// row afterwards, and costs a command its tree when nothing does. The
/// comparison between arms uses both; the guard that asks which cases
/// the placement matters for asks each on its own.
fn rendered_purposes(rows: &[templedb_db::Checkout]) -> String {
    let mut out = String::new();
    for (label, purpose) in [
        ("build", templedb_db::Purpose::Build),
        ("edit", templedb_db::Purpose::Edit),
        ("scan", templedb_db::Purpose::Scan),
    ] {
        let got = templedb_db::checkout_root(
            rows,
            None,
            purpose,
            None,
            &|p: &str| extant_leaf(p),
            &|s: i64| never_live(s),
        );
        out.push_str(&format!("{label} {}\n", got.as_deref().unwrap_or("<none>")));
    }
    out
}

/// What the rule says a case resolves to, under one NULL placement.
fn checkout_expectation(case: &CheckoutCase, nulls_last: bool) -> String {
    rendered_resolution(&as_checkouts(&active_order(case.rows, nulls_last)))
}

/// The same, as its two halves, for the guard that separates them.
fn checkout_halves(case: &CheckoutCase, nulls_last: bool) -> (String, String) {
    let rows = as_checkouts(&active_order(case.rows, nulls_last));
    (rendered_order(&rows), rendered_purposes(&rows))
}

/// One case's rows in a fresh in-memory SQLite.
///
/// No `projects` row: `active` filters on `project_id` and joins
/// nothing, so the SQLite arm needs only the one table. The Postgres arm
/// needs the project for its foreign key, which is the one asymmetry
/// between the two fixtures and is a property of the subset's DDL rather
/// than of the query.
fn checkout_sqlite_arm(case: &CheckoutCase) -> SqliteStore {
    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    store
        .execute_batch(CHECKOUT_SCHEMA)
        .expect("the generated schema");
    let mut batch = String::new();
    for t in case.rows {
        let at = match t.at {
            Some(v) => format!("'{v}'"),
            None => "NULL".to_string(),
        };
        let kind = match t.kind {
            Some(v) => format!("'{v}'"),
            None => "NULL".to_string(),
        };
        batch.push_str(&format!(
            "INSERT INTO checkouts (id, project_id, checkout_path, branch_name, checkout_at, \
             last_sync_at, is_active, kind, session_id) VALUES ({}, {CHECKOUT_PROJECT}, '{}', \
             'main', {at}, NULL, {}, {kind}, NULL);\n",
            t.id,
            tree_path(t.leaf),
            t.is_active
        ));
    }
    store
        .execute_batch(&batch)
        .unwrap_or_else(|e| panic!("{}: inserting checkouts: {e:?}", case.name));
    assert_eq!(
        store.dialect(),
        Dialect::Sqlite,
        "the SQLite side of this comparison is not SQLite"
    );
    store
}

/// One case's rows in the scratch Postgres, the project row first.
fn checkout_postgres_arm(case: &CheckoutCase, url: &str) -> PgStore {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect to the scratch database");
    {
        let mut tx = writer.transaction().unwrap();
        tx.execute(
            "DELETE FROM checkouts WHERE project_id = $1",
            &[&CHECKOUT_PROJECT],
        )
        .unwrap();
        tx.execute("DELETE FROM projects WHERE id = $1", &[&CHECKOUT_PROJECT])
            .unwrap();
        tx.execute(
            "INSERT INTO projects (id, slug, name) VALUES ($1, $2, 'bp7')",
            &[&CHECKOUT_PROJECT, &CHECKOUT_SLUG],
        )
        .unwrap();
        for t in case.rows {
            let path = tree_path(t.leaf);
            tx.execute(
                "INSERT INTO checkouts (id, project_id, checkout_path, branch_name, \
                 checkout_at, last_sync_at, is_active, kind, session_id) \
                 VALUES ($1, $2, $3, 'main', $4, NULL, $5, $6, NULL)",
                &[
                    &t.id,
                    &CHECKOUT_PROJECT,
                    &path,
                    &t.at,
                    &t.is_active,
                    &t.kind,
                ],
            )
            .unwrap_or_else(|e| panic!("{}: inserting id {}: {e:?}", case.name, t.id));
        }
        tx.commit().unwrap();
    }
    let store = PgStore::connect(url).expect("read the scratch database");
    assert_eq!(
        store.dialect(),
        Dialect::Postgres,
        "the Postgres side of this comparison is not Postgres; {} points at the wrong engine",
        templedb_db::WRITE_URL_ENV
    );
    store
}

/// Both arms, over the same rows.
fn both_checkout_arms(case: &CheckoutCase, url: &str) -> (String, String) {
    let sqlite = templedb_db::active_checkouts(&checkout_sqlite_arm(case), CHECKOUT_PROJECT)
        .unwrap_or_else(|e| panic!("{}: the SQLite arm: {e:?}", case.name));
    let postgres =
        templedb_db::active_checkouts(&checkout_postgres_arm(case, url), CHECKOUT_PROJECT)
            .unwrap_or_else(|e| panic!("{}: the Postgres arm: {e:?}", case.name));
    (rendered_resolution(&sqlite), rendered_resolution(&postgres))
}

fn checkout_teardown(url: &str) {
    let mut writer = templedb_db::PgWriter::connect(url).expect("connect for teardown");
    let mut tx = writer.transaction().unwrap();
    tx.execute(
        "DELETE FROM checkouts WHERE project_id = $1",
        &[&CHECKOUT_PROJECT],
    )
    .unwrap();
    tx.execute("DELETE FROM projects WHERE id = $1", &[&CHECKOUT_PROJECT])
        .unwrap();
    tx.commit().unwrap();
}

/// The two arms resolve the same directory for every generated case.
///
/// The claim this step is for, and the one `sweep-pg` cannot make:
/// `file where` — the one shipped caller, see the section comment — has
/// eight rows in the sweep's `INVOCATIONS`, and the live `checkouts`
/// table holds no NULL `checkout_at` for any of them to read: **0 rows**
/// are NULL or blank, re-measured 2026-12-24, and the total is left
/// uncounted because it is not what the claim rests on. Unlike the
/// `entity search` half this one declares **no**
/// divergence — `NULLS LAST` is a reproduction of SQLite's placement,
/// which is Python's, so the two arms must agree everywhere.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn the_two_checkout_arms_resolve_the_same_tree_for_every_generated_case() {
    let url = scratch_url();
    let mut detail = Vec::new();
    for case in CHECKOUT_CASES {
        let (sqlite, postgres) = both_checkout_arms(case, &url);
        if sqlite != postgres {
            detail.push(format!(
                "case {}\n--- sqlite ---\n{sqlite}--- postgres ---\n{postgres}",
                case.name
            ));
        }
    }
    checkout_teardown(&url);
    assert!(
        detail.is_empty(),
        "{} of {} `checkouts::active` cases resolve a different directory per backend. A \
         difference here is not a listing in the wrong order: `resolve` takes `[0]` of the \
         bucket it filtered into, so these are two commands reading two different trees.\n\n{}",
        detail.len(),
        CHECKOUT_CASES.len(),
        detail.join("\n")
    );
    println!(
        "checkouts::active: {} generated cases over `ORDER BY checkout_at DESC NULLS LAST, \
         id DESC`, three purposes each. The NULL sort key the live table cannot hold moves the \
         resolved directory in {} of them; both arms agree on all {}",
        CHECKOUT_CASES.len(),
        NULL_PLACEMENT_MOVES_THE_ANSWER.len(),
        CHECKOUT_CASES.len(),
    );
}

/// Each arm against the rule, rather than only against each other.
///
/// The `each_search_term_arm_...` argument, and it is the load-bearing
/// test of this half rather than a second opinion: spell `NULLS FIRST`
/// on both engines and the agreement check above stays green while every
/// case resolves the tree upstream does not. The rule is computed in
/// Rust from the fixture, and `nulls_last` is `true` because that is
/// SQLite's placement and SQLite is what Python runs on.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn each_checkout_arm_resolves_the_tree_sqlites_placement_names() {
    let url = scratch_url();
    let mut wrong = Vec::new();
    for case in CHECKOUT_CASES {
        let (sqlite, postgres) = both_checkout_arms(case, &url);
        let want = checkout_expectation(case, true);
        for (arm, got) in [("sqlite", &sqlite), ("postgres", &postgres)] {
            if **got != want {
                wrong.push(format!(
                    "case {} on {arm}\n--- want ---\n{want}--- got ---\n{got}",
                    case.name
                ));
            }
        }
    }
    checkout_teardown(&url);
    assert!(
        wrong.is_empty(),
        "{} arm-cases did not resolve the tree a NULLS-LAST order names.\n\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The premise `NULLS LAST` rests on, measured rather than remembered.
///
/// The clause is only a reproduction while the two engines really do
/// place a NULL at opposite ends of a `DESC` sort, and that fact lives
/// in two servers rather than in this tree. So the bare `DESC` the
/// clause replaced is run here as well, on both arms, over the one case
/// whose rows make the placement visible: SQLite must answer NULL-last
/// and Postgres NULL-first, and if either ever stops doing so this
/// half's rule is the thing that needs rewriting.
///
/// Read through `store.query` rather than through `active`, because the
/// point is the clause and `active` no longer has the bare one.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just backend-test`"]
fn the_bare_desc_the_clause_replaces_still_disagrees_about_the_null() {
    let url = scratch_url();
    let case = &CHECKOUT_CASES[0];
    let bare = "SELECT id FROM checkouts \
                 WHERE project_id = ?1 AND is_active = 1 \
                 ORDER BY checkout_at DESC, id DESC";
    let ids = |store: &dyn Store| -> Vec<i64> {
        store
            .query(bare, &[templedb_db::Value::from(CHECKOUT_PROJECT)])
            .expect("the bare-DESC read")
            .iter()
            .map(|r| r.get_i64(0).expect("checkouts.id"))
            .collect()
    };
    let sqlite = ids(&checkout_sqlite_arm(case));
    let postgres = ids(&checkout_postgres_arm(case, &url));
    checkout_teardown(&url);

    let nulls_last: Vec<i64> = active_order(case.rows, true).iter().map(|t| t.id).collect();
    let nulls_first: Vec<i64> = active_order(case.rows, false)
        .iter()
        .map(|t| t.id)
        .collect();
    assert_ne!(
        nulls_last, nulls_first,
        "the premise case must be one the two placements order differently, or this test \
         asserts nothing"
    );
    assert_eq!(
        sqlite, nulls_last,
        "SQLite no longer puts a NULL last on a bare `DESC`. `NULLS LAST` in \
         `checkouts::active` is a *reproduction* of that placement — Python runs on SQLite \
         only — so if this has changed, what the port should reproduce has changed with it"
    );
    assert_eq!(
        postgres, nulls_first,
        "Postgres no longer puts a NULL first on a bare `DESC`, so the divergence \
         `NULLS LAST` closes is no longer reachable and the clause is now decoration"
    );
    println!(
        "the bare `DESC` this clause replaced: sqlite {sqlite:?} (NULL last), \
         postgres {postgres:?} (NULL first) — the two ends of the same sort"
    );
}

/// The properties this half's section comment claims, asserted.
///
/// Hermetic: every arm is arithmetic over the case tables and `resolve`,
/// which is a pure function, so it needs neither server.
#[test]
fn the_checkout_cases_hold_the_shapes_this_half_claims() {
    // The declared set, recomputed by running `resolve` over both NULL
    // placements. Without this the list is hand-kept — and after the
    // fix the comparison above is green either way, so nothing else in
    // this file can tell whether a case still distinguishes them.
    let moved_answer: Vec<&str> = CHECKOUT_CASES
        .iter()
        .filter(|c| checkout_halves(c, true).1 != checkout_halves(c, false).1)
        .map(|c| c.name)
        .collect();
    assert_eq!(
        moved_answer, NULL_PLACEMENT_MOVES_THE_ANSWER,
        "`NULL_PLACEMENT_MOVES_THE_ANSWER` must be exactly the cases whose resolved directory \
         the NULL's placement changes. A case dropping off this list has quietly become a \
         control; one joining it is a fixture nobody meant to write"
    );
    // The listing half, which is a different claim and a wider set: a
    // sequence can be reversed and still resolve the same tree, and
    // exactly one case here is in that state.
    let moved_order: Vec<&str> = CHECKOUT_CASES
        .iter()
        .filter(|c| checkout_halves(c, true).0 != checkout_halves(c, false).0)
        .map(|c| c.name)
        .collect();
    assert_eq!(
        moved_order, NULL_PLACEMENT_MOVES_THE_ORDER,
        "`NULL_PLACEMENT_MOVES_THE_ORDER` must be exactly the cases the two placements return \
         in a different sequence"
    );
    assert!(
        moved_answer.iter().all(|n| moved_order.contains(n)),
        "a case moves its resolved directory without moving its row order, which would mean \
         `resolve` is reading something other than the sequence `active` returned"
    );
    assert!(
        moved_order.len() > moved_answer.len(),
        "no case has its order moved and its answer unmoved, so nothing here separates a \
         reversed listing from a command reading another tree — which is this half's subject"
    );
    // And the controls, named by the complement rather than counted: at
    // least one case must agree under both placements, or a table of
    // inputs that must diverge could not tell a working clause from a
    // broken comparison.
    assert!(
        moved_order.len() < CHECKOUT_CASES.len(),
        "every case distinguishes the two placements, so this half has no control"
    );
    // One case holds no NULL sort key at all, which is the premise the
    // diverging cases are measured against.
    assert!(
        CHECKOUT_CASES
            .iter()
            .any(|c| c.rows.iter().all(|t| t.at.is_some())),
        "no case is free of a NULL `checkout_at`, so nothing here compares the two arms over \
         an input the live table could actually hold"
    );
    // Every value the `kind` column can take, including the NULL that
    // matches no bucket. A table that reached only `edit` would stay
    // green with the canonical branch deleted.
    for kind in [Some("canonical"), Some("edit"), Some("scratch"), None] {
        assert!(
            CHECKOUT_CASES
                .iter()
                .any(|c| c.rows.iter().any(|t| t.kind == kind)),
            "no row carries kind {kind:?}, so one of `resolve`'s buckets is unreached"
        );
    }
    // A retired row, so `WHERE is_active = 1` is doing something, and it
    // must be the newest of its case or the filter would be invisible to
    // an order.
    let retired: Vec<&Tree> = CHECKOUT_CASES
        .iter()
        .flat_map(|c| c.rows.iter())
        .filter(|t| t.is_active != 1)
        .collect();
    assert!(
        !retired.is_empty(),
        "no row is retired, so `WHERE is_active = 1` could be deleted and nothing here would \
         notice"
    );
    for t in &retired {
        let case = CHECKOUT_CASES
            .iter()
            .find(|c| c.rows.iter().any(|r| r.id == t.id))
            .expect("every row belongs to a case");
        let newest = case
            .rows
            .iter()
            .filter_map(|r| r.at)
            .max()
            .expect("the case holds a dated row");
        assert_eq!(
            t.at,
            Some(newest),
            "the retired row {} is not the newest in `{}`, so dropping the `is_active` filter \
             would not change the head of the list and the filter is unguarded",
            t.id,
            case.name
        );
    }
    // An absent directory, so `extant` is reached, and it must not be
    // the only extant row of its case — a list with nothing left to
    // choose from takes the `or rows` fallback and the order stops
    // deciding.
    let gone: Vec<&CheckoutCase> = CHECKOUT_CASES
        .iter()
        .filter(|c| c.rows.iter().any(|t| !extant_leaf(&tree_path(t.leaf))))
        .collect();
    assert!(
        !gone.is_empty(),
        "no case names an absent directory, so `resolve`'s `extant` filter is unreached"
    );
    for case in &gone {
        assert!(
            case.rows
                .iter()
                .filter(|t| t.is_active == 1 && extant_leaf(&tree_path(t.leaf)))
                .count()
                >= 2,
            "`{}` has fewer than two extant active rows, so `extant` filtering the head off \
             leaves no choice for the order to make",
            case.name
        );
    }
    // Paths are distinct across the whole table: the live schema and the
    // subset both declare `UNIQUE(project_id, checkout_path)` and every
    // case here uses the same project, so a repeated leaf would make the
    // Postgres arm fail to insert rather than answer.
    let mut paths: Vec<String> = CHECKOUT_CASES
        .iter()
        .flat_map(|c| c.rows.iter().map(|t| tree_path(t.leaf)))
        .collect();
    paths.sort();
    let before = paths.len();
    paths.dedup();
    assert_eq!(
        before,
        paths.len(),
        "two rows share a `checkout_path`, which `UNIQUE(project_id, checkout_path)` forbids \
         for one project"
    );
    // Ids are distinct and in this half's own band, so no other half's
    // teardown reaches them and none of theirs reaches these.
    let mut ids: Vec<i64> = CHECKOUT_CASES
        .iter()
        .flat_map(|c| c.rows.iter().map(|t| t.id))
        .collect();
    ids.sort();
    let n = ids.len();
    ids.dedup();
    assert_eq!(n, ids.len(), "two rows share an id");
    assert!(
        ids.iter().all(|id| *id > CHECKOUT_PROJECT),
        "a row's id is at or below `CHECKOUT_PROJECT`, which this half also inserts into \
         `projects`"
    );
    // Upstream's step 1 is unreachable here, and it is unreachable by
    // construction rather than by an assertion: `Tree` carries no
    // session column at all, so every generated row is unowned and
    // `never_live`'s panic is the thing that would fire if that ever
    // stopped being true.
}
