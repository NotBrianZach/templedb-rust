//! `summary`'s interpretation layer: ages, freshness, colour, columns.
//!
//! The second of the three layers the TempleDB report *`summary` is not
//! a function of the database* (2026-10-18) splits the command into.
//! `templedb-db/src/summary.rs` holds the first — facts with absolute
//! timestamps and no clock — and this holds everything that turns them
//! into bytes.
//!
//! # Why it is a function returning lines
//!
//! [`render`] takes the facts, an instant, a session identity and a
//! colour flag, and returns the lines rather than printing them. That
//! is the only reason this file can be tested at all: `summary` is the
//! first command in the port that the byte-diff sweep cannot verify,
//! because Python's reads five things that are not rows. Pinning the
//! rendering at a fixed instant against hand-built facts is what
//! replaces the sweep here, and a function that printed could not be
//! pinned without capturing stdout.
//!
//! # Two panes are missing, and they say so
//!
//! Python prints nine panes; this prints seven, and emits a `(not
//! ported)` line in place of each of the other two, in the position
//! Python puts them:
//!
//! - **Agent fleet** has no observation layer. Python's reads
//!   `agent.store.fleet_rollup()`, whose tables are outside the
//!   seventeen the mirror covers, so there is nothing to observe yet.
//! - **Systemd units** reads `systemctl`, not the database. It belongs
//!   to the third layer — environment — which is not built.
//!
//! The alternative was to omit them silently, and that is worse than a
//! wrong number: a missing systemd pane reads as "no failed units" and
//! a missing fleet pane reads as "nothing waiting on you". Python's
//! fleet pane does vanish when the agent tables are absent, so silence
//! there would even have been faithful — which is exactly why it is not
//! safe.
//!
//! # The escape codes are inside the column width, deliberately
//!
//! Python pads several coloured strings — `f"{_c(ts, colour):<40}"` —
//! which pads a string whose nine characters of ANSI escape count
//! toward the forty. The columns do not line up, and they do not line
//! up on screen either. It is on stdout, so it is reproduced. The
//! consequence worth knowing is that `--no-color` output is *not* the
//! coloured output with the escapes stripped: see
//! `no_color_is_not_the_painted_output_with_escapes_removed`.

use std::collections::BTreeSet;

use templedb_db::{
    live_check_names, Clock, Freshness, InvariantResult, MachineReconcile, Reconciliation,
    SummaryFacts,
};

use crate::{py_str_opt, thousands};

/// How recent an invariant result has to be before the doctor pane will
/// present it without a date. Python's `DOCTOR_FRESH_HOURS`, matched to
/// the hourly ingest cadence rather than the flat 24h it replaced.
const DOCTOR_FRESH_HOURS: f64 = 1.0;

/// A week, in hours, which is the reconcile pane's staleness threshold.
///
/// Note that `Clock::age_hint` reads the `ancient` cutoff as
/// `threshold * 24` — so 168 hours here means a machine renders its age
/// in hours until it is 168 *days* stale. That is Python's arithmetic
/// and the note on it is in `clock.rs`.
const FLEET_THRESHOLD_HOURS: f64 = 168.0;

/// Python's `RECONCILE_STALE_DAYS`: how long an open reconciliation has
/// to sit untouched before the pane calls it out separately.
const RECONCILE_STALE_DAYS: i64 = 7;

/// Python's `max_rows` for the reconciliations pane.
const RECONCILE_MAX_ROWS: usize = 4;

/// The five colours Python's `_c` knows, and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Colour {
    Green,
    Yellow,
    Red,
    Muted,
    Accent,
}

impl Colour {
    fn code(self) -> u8 {
        match self {
            Colour::Green => 32,
            Colour::Yellow => 33,
            Colour::Red => 31,
            Colour::Muted => 90,
            Colour::Accent => 35,
        }
    }
}

/// Python's `_c`, with the on/off switch Python does not have.
///
/// Python always colours — there is no flag — so the painted form is
/// the one that corresponds to its output and is therefore the default.
/// `--no-color` exists because every other command in this port has it
/// and because a terminal is not the only thing that reads stdout.
#[derive(Debug, Clone, Copy)]
struct Paint {
    color: bool,
}

impl Paint {
    /// Wrap `text` in the colour, or return it untouched.
    ///
    /// An empty `text` still produces `\x1b[90m\x1b[0m` when painting,
    /// which looks like a bug and is not one: Python's doctor pane
    /// writes `_c(age, 'muted')` with `age` set to `''` for a fresh
    /// check, so those nine bytes really are on its stdout.
    fn c(self, text: &str, colour: Colour) -> String {
        if self.color {
            format!("\x1b[{}m{text}\x1b[0m", colour.code())
        } else {
            text.to_string()
        }
    }
}

/// Python's freshness-to-colour mapping, which folds `ancient` and
/// `never` together: `green if ok else yellow if stale else red`.
fn freshness_colour(freshness: Freshness) -> Colour {
    match freshness {
        Freshness::Ok => Colour::Green,
        Freshness::Stale => Colour::Yellow,
        Freshness::Ancient | Freshness::Never => Colour::Red,
    }
}

/// Python's truthiness for a nullable text column: `NULL` and `''` are
/// both falsy, and `x or 'fallback'` takes the fallback for either.
fn or_else<'a>(value: Option<&'a str>, fallback: &'a str) -> &'a str {
    value.filter(|s| !s.is_empty()).unwrap_or(fallback)
}

/// Render every pane, at the instant given.
pub fn render(facts: &SummaryFacts, clock: &Clock, addressee: &str, color: bool) -> Vec<String> {
    let p = Paint { color };
    let mut out = Vec::new();

    out.push(String::new());
    out.push(p.c("═════ TempleDB Summary ═════", Colour::Accent));
    out.push(String::new());

    entity_graph(&mut out, facts, p);
    agent_fleet(&mut out, p);
    ingestion(&mut out, facts, clock, p);
    systemd(&mut out, p);
    doctor(&mut out, facts, clock, p);
    reconciliations(&mut out, facts, clock, p);
    fleet(&mut out, facts, clock, p);
    hygiene(&mut out, facts, p);
    handoffs(&mut out, facts, addressee, p);

    out.push(String::new());
    out
}

fn entity_graph(out: &mut Vec<String>, facts: &SummaryFacts, p: Paint) {
    let top = facts
        .graph
        .top_kinds
        .iter()
        .map(|(kind, n)| format!("{kind}={}", thousands(*n)))
        .collect::<Vec<_>>()
        .join(", ");
    out.push(format!(
        "  {:<18} {} entities, {} relations",
        "Entity graph",
        p.c(&thousands(facts.graph.entities), Colour::Green),
        p.c(&thousands(facts.graph.relations), Colour::Green),
    ));
    // `top: , ...` when the graph is empty, which is what Python's
    // unconditional join produces. Not worth a branch the original
    // does not have.
    out.push(format!(
        "  {:<18} {}",
        "",
        p.c(&format!("top: {top}, ..."), Colour::Muted),
    ));
}

/// The pane with no observation layer. See the module note.
fn agent_fleet(out: &mut Vec<String>, p: Paint) {
    out.push(String::new());
    out.push(p.c("── Agent fleet (per project) ──", Colour::Accent));
    out.push(format!(
        "  {}",
        p.c(
            "(not ported — the agent tables are outside the mirrored subset)",
            Colour::Muted
        ),
    ));
}

fn ingestion(out: &mut Vec<String>, facts: &SummaryFacts, clock: &Clock, p: Paint) {
    out.push(String::new());
    out.push(p.c("── Ingestion (per adapter) ──", Colour::Accent));
    if facts.adapters.is_empty() {
        out.push(format!(
            "  {}",
            p.c(
                "(no ingests recorded — run `templedb ingest all`)",
                Colour::Muted
            ),
        ));
        return;
    }
    for a in &facts.adapters {
        let age = clock.age_hint(a.last_run.as_deref(), DOCTOR_FRESH_HOURS);
        // The colour is the *timestamp's*, and the timestamp is padded
        // after being painted — so this column is nine characters
        // narrower than it looks. Python's, reproduced.
        out.push(format!(
            "  {:<10} last {:<14} {:<40} {} ok, {} err",
            a.adapter,
            age.text,
            p.c(
                or_else(a.last_run.as_deref(), "(never)"),
                freshness_colour(age.freshness)
            ),
            a.ok_count,
            a.err_count,
        ));
    }
}

/// The pane that reads the machine rather than the database. See the
/// module note.
fn systemd(out: &mut Vec<String>, p: Paint) {
    out.push(String::new());
    out.push(p.c("── Systemd units ──", Colour::Accent));
    out.push(format!(
        "  {}",
        p.c(
            "(not ported — reads systemd, not the database)",
            Colour::Muted
        ),
    ));
}

fn doctor(out: &mut Vec<String>, facts: &SummaryFacts, clock: &Clock, p: Paint) {
    out.push(String::new());
    out.push(p.c("── Doctor invariants (latest results) ──", Colour::Accent));

    // The roster, and the three lists it cuts the recorded rows into.
    //
    // `live` is the set of invariants that *exist*; the rows are what
    // has been *recorded*. They are different questions and the pane
    // asks both. See `doctor::CHECK_NAMES` for where the roster comes
    // from and what keeps it honest, and the README's *The check that
    // could not fail* for what counting the rows instead cost upstream.
    let live = live_check_names();
    let (checks, retired): (Vec<&InvariantResult>, Vec<&InvariantResult>) = facts
        .invariants
        .iter()
        .partition(|c| live.contains(c.check_name.as_str()));
    // `partition` keeps each side in the input's order, which is what
    // Python's two list comprehensions over `recorded` do. That matters
    // for `retired`, whose line prints the first three.
    let recorded: BTreeSet<&str> = facts
        .invariants
        .iter()
        .map(|c| c.check_name.as_str())
        .collect();
    // `sorted(live - recorded)`: a `BTreeSet` difference is already in
    // that order, which is why `doctor::live_check_names` returns one.
    let never_run: Vec<&str> = live.difference(&recorded).copied().collect();

    // The emptiness test is on the **filtered** list, not on the rows,
    // and the difference is reachable: a database holding results for
    // retired checks only prints this line and neither the retired line
    // nor the never-run one, because Python puts both inside the `else`.
    if checks.is_empty() {
        out.push(format!(
            "  {}",
            p.c(
                "(no doctor runs — try `templedb doctor entities`)",
                Colour::Muted
            ),
        ));
        return;
    }

    // Errored and violated are counted apart because a check that
    // errored did not run, so its `issue_count` is left over from the
    // last run that did. Python records the bug this prevented: a check
    // dead for days kept reporting `389 issue(s)`.
    let errored: Vec<&InvariantResult> = checks
        .iter()
        .filter(|c| c.could_not_run())
        .copied()
        .collect();
    let violated: Vec<&InvariantResult> = checks.iter().filter(|c| c.violated()).copied().collect();
    let summary_colour = if violated.is_empty() && errored.is_empty() {
        Colour::Green
    } else {
        Colour::Red
    };
    let mut counts = format!("{} violated", violated.len());
    if !errored.is_empty() {
        counts.push_str(&format!(", {} could not run", errored.len()));
    }

    // The *oldest* of the per-check latest results, not the newest:
    // `doctor entities --check X` persists only X, so one check run a
    // minute ago must not let the header claim the pane is current.
    // Lexicographic `min` over `YYYY-MM-DD HH:MM:SS` is chronological,
    // which is what Python's `min()` over the same strings relies on.
    let oldest = checks.iter().filter_map(|c| c.ran_at.as_deref()).min();
    let oldest_age = clock.age_hint(oldest, DOCTOR_FRESH_HOURS);
    let stale_note = if oldest_age.freshness == Freshness::Ok {
        String::new()
    } else {
        p.c(
            &format!(
                "  — stalest {}, re-run `templedb doctor entities`",
                oldest_age.text
            ),
            Colour::Yellow,
        )
    };
    // `live.len()`, not `checks.len()`: a check that exists and has
    // never been recorded is tracked and unmeasured, and printing the
    // *recorded* count as "N tracked" would be the same omission in the
    // other direction. Python's comment says exactly this.
    //
    // The two numerals this comment used to illustrate that with were
    // the roster size and a plausible result count, and the first had
    // gone stale by 2026-12-23. Removed rather than corrected, for the
    // reason `doctor::CHECK_NAMES`'s *No count, deliberately* gives:
    // the roster's size belongs in the one place a gate reads it.
    out.push(format!(
        "  {}{}{}",
        p.c(
            &format!("{} invariants tracked; ", live.len()),
            Colour::Muted
        ),
        p.c(&counts, summary_colour),
        stale_note,
    ));
    if !never_run.is_empty() {
        out.push(format!(
            "  {}",
            p.c(
                &format!(
                    "{} never run: {}{}",
                    never_run.len(),
                    never_run
                        .iter()
                        .take(3)
                        .copied()
                        .collect::<Vec<_>>()
                        .join(", "),
                    if never_run.len() > 3 { " …" } else { "" },
                ),
                Colour::Yellow
            ),
        ));
    }
    if !retired.is_empty() {
        // Named, not hidden: the rows are real history, they are just
        // not evidence about a property that still exists.
        //
        // The truncation is silent here and elided with ` …` on the
        // line above, and that asymmetry is Python's rather than this
        // port's — `never_run[:3]` has the conditional ellipsis and
        // `retired[:3]` does not. Reproduced, not tidied: it is on
        // stdout, and the sweep diffs stdout.
        out.push(format!(
            "  {}",
            p.c(
                &format!(
                    "{} retired check(s) still in invariant_checks: {}",
                    retired.len(),
                    retired
                        .iter()
                        .take(3)
                        .map(|c| c.check_name.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                Colour::Muted
            ),
        ));
    }

    // Problems first. Slicing `checks[:3]` by recency — which an
    // earlier revision of Python did — hides a violated check behind
    // three that merely ran later.
    let problems: Vec<&InvariantResult> = errored.iter().chain(violated.iter()).copied().collect();
    let spotlight: Vec<&InvariantResult> = if problems.is_empty() {
        checks.iter().take(3).copied().collect()
    } else {
        problems.iter().take(3).copied().collect()
    };
    for c in spotlight {
        let (marker, marker_colour, detail) = if c.status == "ok" {
            ("✓", Colour::Green, "OK".to_string())
        } else if c.could_not_run() {
            (
                "!",
                Colour::Yellow,
                "could not run (see `templedb doctor entities`)".to_string(),
            )
        } else {
            ("✗", Colour::Red, format!("{} issue(s)", c.issue_count))
        };
        // Per-check age as well as the pane's, because `--check X`
        // persists only X and one fresh check can sit beside twenty a
        // day old. Fresh checks print the empty string — through `_c`,
        // escapes and all.
        let age = clock.age_hint(c.ran_at.as_deref(), DOCTOR_FRESH_HOURS);
        let age = if age.freshness == Freshness::Ok {
            String::new()
        } else {
            format!("  ({})", age.text)
        };
        out.push(format!(
            "    {} {:<45} {}{}",
            p.c(marker, marker_colour),
            c.check_name,
            detail,
            p.c(&age, Colour::Muted),
        ));
    }
    let problem_count = errored.len() + violated.len();
    if problem_count > 3 {
        out.push(format!(
            "    {}",
            p.c(
                &format!(
                    "... and {} more — `templedb doctor entities`",
                    problem_count - 3
                ),
                Colour::Muted
            ),
        ));
    }
}

fn reconciliations(out: &mut Vec<String>, facts: &SummaryFacts, clock: &Clock, p: Paint) {
    let counts = &facts.reconciliation_counts;
    let rows = &facts.reconciliations;
    // Python returns before printing a header when there is nothing
    // live *and* no rows, so the pane is absent rather than empty. The
    // whole pane is optional, blank line included.
    if rows.is_empty() && !counts.any_live() {
        return;
    }
    out.push(String::new());
    out.push(p.c(
        "── Reconciliations (discrepancies being worked on) ──",
        Colour::Accent,
    ));
    let head = format!(
        "{} open, {} in progress, {} accepted",
        counts.open, counts.in_progress, counts.accepted
    );
    let colour = if counts.open != 0 {
        Colour::Red
    } else if counts.in_progress != 0 {
        Colour::Yellow
    } else {
        Colour::Green
    };
    let extra = if counts.review_due == 0 {
        String::new()
    } else {
        p.c(
            &format!(
                "  — {} acceptance(s) past their review date",
                counts.review_due
            ),
            Colour::Yellow,
        )
    };
    out.push(format!("  {}{}", p.c(&head, colour), extra));

    // The idle column is the point of this pane: a violated invariant
    // that has been red for nine days is invisible in the pane above,
    // which reports only the latest result. Python computes this in SQL
    // as `CAST(julianday('now') - julianday(last_observed_at) AS INT)`;
    // here the column arrives absolute and the clock does the
    // subtraction, which is what keeps the observation layer a
    // function.
    let idle = |r: &Reconciliation| {
        r.last_observed_at
            .as_deref()
            .and_then(|t| clock.days_since(t))
    };
    let stale: Vec<&Reconciliation> = rows
        .iter()
        .filter(|r| {
            (r.status == "open" || r.status == "in_progress")
                && idle(r).unwrap_or(0) >= RECONCILE_STALE_DAYS
        })
        .collect();
    if !stale.is_empty() {
        out.push(format!(
            "  {}",
            p.c(
                &format!("{} untouched for {RECONCILE_STALE_DAYS}+ days", stale.len()),
                Colour::Red
            ),
        ));
    }
    // `stale or rows` — the stale set *replaces* the listing rather
    // than preceding it, so a pane with anything stale shows only stale
    // rows.
    let shown: Vec<&Reconciliation> = if stale.is_empty() {
        rows.iter().take(RECONCILE_MAX_ROWS).collect()
    } else {
        stale.iter().take(RECONCILE_MAX_ROWS).copied().collect()
    };
    for r in shown {
        let (marker, colour) = if r.status == "open" {
            ("!", Colour::Red)
        } else {
            ("~", Colour::Yellow)
        };
        let owner = match r.owner.as_deref().filter(|o| !o.is_empty()) {
            Some(o) => format!("  {o}"),
            None => String::new(),
        };
        // `subject_ref[:40]` slices characters, not bytes — the refs are
        // file paths and entity addresses, which are not all ASCII.
        let subject: String = r.subject_ref.chars().take(40).collect();
        out.push(format!(
            "    {} {}/{:<40} {:>4} item(s), idle {}d{}",
            p.c(marker, colour),
            r.kind,
            subject,
            r.item_count,
            // A NULL `last_observed_at` renders `idle Noned`, because
            // Python interpolates the NULL the SQL CAST returned.
            py_str_opt(idle(r)),
            p.c(&owner, Colour::Muted),
        ));
    }
    // Against `rows`, not against `shown`: Python compares the full
    // listing to `max_rows`, so a pane showing two stale rows out of
    // fifty still says "... 46 more".
    if rows.len() > RECONCILE_MAX_ROWS {
        out.push(format!(
            "    {}",
            p.c(
                &format!(
                    "... {} more — `templedb reconcile list`",
                    rows.len() - RECONCILE_MAX_ROWS
                ),
                Colour::Muted
            ),
        ));
    }
}

fn fleet(out: &mut Vec<String>, facts: &SummaryFacts, clock: &Clock, p: Paint) {
    out.push(String::new());
    out.push(p.c("── Reconcile (per fleet machine) ──", Colour::Accent));
    if facts.machines.is_empty() {
        out.push(format!(
            "  {}",
            p.c("(no fleet_machines registered)", Colour::Muted),
        ));
        return;
    }
    // Deployed and never-deployed are split because only a machine
    // TempleDB deployed has a reconcile baseline to be measured
    // against. The second group collapses to one muted line.
    let undeployed: Vec<&MachineReconcile> =
        facts.machines.iter().filter(|m| !m.deployed()).collect();
    for m in facts.machines.iter().filter(|m| m.deployed()) {
        let Some(last_run) = m.last_run.as_deref().filter(|s| !s.is_empty()) else {
            out.push(format!(
                "  {} {:<20} {}",
                p.c("?", Colour::Yellow),
                m.machine_name,
                p.c("never reconciled", Colour::Yellow),
            ));
            continue;
        };
        let age = clock.age_hint(Some(last_run), FLEET_THRESHOLD_HOURS);
        let status = m.last_status.as_deref();
        // `no_baseline` is the one status whose label is not its stored
        // name: the machine answered and TempleDB has no deployment of
        // it to compare against, which is nobody's fault and is painted
        // that way. Upstream added it 2026-12-26 UTC (its migration
        // 170); before that such a run was recorded as `error`.
        let (marker, colour, label) = match status {
            Some("ok") => ("✓", Colour::Green, "ok"),
            Some("drift") => ("✗", Colour::Red, "drift"),
            Some("no_baseline") => ("·", Colour::Muted, "reachable, no baseline"),
            _ => ("?", Colour::Yellow, or_else(status, "?")),
        };
        out.push(format!(
            "  {} {:<20} last {:<14} {}",
            p.c(marker, colour),
            m.machine_name,
            age.text,
            p.c(label, colour),
        ));
    }
    if !undeployed.is_empty() {
        let names = undeployed
            .iter()
            .map(|m| m.machine_name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        out.push(format!(
            "  {}",
            p.c(
                &format!(
                    "({} never deployed via templedb, skipped: {names})",
                    undeployed.len()
                ),
                Colour::Muted
            ),
        ));
    }
}

fn hygiene(out: &mut Vec<String>, facts: &SummaryFacts, p: Paint) {
    out.push(String::new());
    out.push(p.c("── Python hygiene ──", Colour::Accent));
    if facts.hygiene.is_empty() {
        out.push(format!(
            "  {}",
            p.c(
                "(no python imports observed — run `templedb ingest python`)",
                Colour::Muted
            ),
        ));
        return;
    }
    for row in &facts.hygiene {
        let pct = if row.total_imports == 0 {
            0.0
        } else {
            100.0 * row.dead_candidates as f64 / row.total_imports as f64
        };
        let colour = if pct < 10.0 {
            Colour::Green
        } else if pct < 30.0 {
            Colour::Yellow
        } else {
            Colour::Red
        };
        out.push(format!(
            "  {:<28} {}/{:<4} candidate dead ({})",
            row.slug,
            p.c(&format!("{:>3}", row.dead_candidates), colour),
            row.total_imports,
            p.c(&format!("{pct:.0}%"), colour),
        ));
    }
    out.push(format!(
        "  {}",
        p.c(
            "detail: templedb entity dead-imports --slug <slug>",
            Colour::Muted
        ),
    ));
}

/// `addressee` is the handoff *address* — the string the notes were
/// sent to — and `inbox` below is the counts. Two names because the
/// parameter was `session_id` and the local was `inbox`, which made a
/// `{inbox}` in the format string below silently mean the wrong one;
/// the compiler caught it, which it would not have done had both been
/// strings.
fn handoffs(out: &mut Vec<String>, facts: &SummaryFacts, addressee: &str, p: Paint) {
    out.push(String::new());
    out.push(p.c("── Handoff inbox ──", Colour::Accent));
    let inbox = &facts.handoffs;
    if inbox.is_empty() {
        out.push(format!(
            "  {}",
            p.c("(no unacked handoffs for this session)", Colour::Muted),
        ));
        return;
    }
    if inbox.direct != 0 {
        out.push(format!(
            "  {} unacked note(s) for session {addressee}",
            p.c(&inbox.direct.to_string(), Colour::Yellow),
        ));
    }
    if inbox.broadcast != 0 {
        out.push(format!(
            "  {} unacked broadcast(s)",
            p.c(&inbox.broadcast.to_string(), Colour::Yellow),
        ));
    }
    out.push(format!(
        "  {}",
        p.c(
            &format!("view: templedb handoff list --for {addressee}"),
            Colour::Muted
        ),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use templedb_db::{
        AdapterRuns, GraphFacts, HandoffInbox, HygieneRow, ReconciliationCounts, CHECK_NAMES,
    };

    /// The instant every test below renders at. Chosen so the fixture's
    /// timestamps land on both sides of each threshold.
    const NOW: &str = "2026-10-17 12:00:00";

    fn clock() -> Clock {
        Clock::at(NOW).unwrap()
    }

    fn invariant(name: &str, status: &str, issues: i64, ran_at: &str) -> InvariantResult {
        InvariantResult {
            check_name: name.into(),
            status: status.into(),
            ran_at: Some(ran_at.into()),
            issue_count: issues,
        }
    }

    fn reconciliation(
        kind: &str,
        subject: &str,
        status: &str,
        items: i64,
        observed: Option<&str>,
    ) -> Reconciliation {
        Reconciliation {
            kind: kind.into(),
            subject_ref: subject.into(),
            status: status.into(),
            item_count: items,
            owner: None,
            last_observed_at: observed.map(str::to_string),
            first_detected_at: Some("2026-09-01 00:00:00".into()),
        }
    }

    /// Everything empty: no adapters, no checks, no machines, no rows.
    fn empty() -> SummaryFacts {
        SummaryFacts {
            graph: GraphFacts {
                entities: 0,
                relations: 0,
                top_kinds: vec![],
            },
            adapters: vec![],
            invariants: vec![],
            reconciliation_counts: ReconciliationCounts::default(),
            reconciliations: vec![],
            machines: vec![],
            hygiene: vec![],
            handoffs: HandoffInbox {
                direct: 0,
                broadcast: 0,
            },
        }
    }

    /// One row per rendering branch worth pinning.
    fn populated() -> SummaryFacts {
        SummaryFacts {
            graph: GraphFacts {
                entities: 61_234,
                relations: 128_900,
                top_kinds: vec![
                    ("Symbol".into(), 21_770),
                    ("File".into(), 13_817),
                    ("Commit".into(), 2_709),
                    ("Machine".into(), 6),
                ],
            },
            adapters: vec![
                // 30 minutes old: fresh, so green and rendered in
                // minutes.
                AdapterRuns {
                    adapter: "git".into(),
                    last_run: Some("2026-10-17 11:30:00".into()),
                    ok_count: 12,
                    err_count: 1,
                },
                // Nine days old, past `1 * 24` hours: ancient, so red
                // and rendered in days.
                AdapterRuns {
                    adapter: "python".into(),
                    last_run: Some("2026-10-08 12:00:00".into()),
                    ok_count: 3,
                    err_count: 0,
                },
                // Never run at all.
                AdapterRuns {
                    adapter: "nix".into(),
                    last_run: None,
                    ok_count: 0,
                    err_count: 0,
                },
            ],
            invariants: vec![
                // Every name here is a member of `doctor::CHECK_NAMES`,
                // and that is a requirement rather than a nicety since
                // step 73: the pane partitions the rows by roster
                // membership, so a fixture of invented names lands
                // entirely in `retired`, leaves `checks` empty and
                // renders `(no doctor runs …)`. The five were
                // `no_orphans`, `no_cycles`, `needs_python`,
                // `no_dangling_refs` and `no_dupe_paths` until then —
                // readable, and names of nothing. Same shape as the
                // README's *Fixture content hashes are names*: a
                // fixture value that only looks like the real thing
                // sends every test down one branch.
                //
                // Fresh and passing, which is the branch that prints an
                // empty age through `_c`.
                invariant("foreign_keys_hold", "ok", 0, "2026-10-17 11:59:00"),
                invariant("no_import_cycles", "violated", 3, "2026-10-16 09:00:00"),
                // The errored one is `no_undefined_names` because that
                // really is the check that reads Python and really is
                // the one `doctor.rs` calls a project to port.
                invariant("no_undefined_names", "error", 389, "2026-10-16 09:00:00"),
                invariant(
                    "relations_reference_valid_entities",
                    "violated",
                    12,
                    "2026-10-16 09:00:00",
                ),
                invariant(
                    "checkout_roles_are_unambiguous",
                    "violated",
                    1,
                    "2026-10-16 09:00:00",
                ),
            ],
            reconciliation_counts: ReconciliationCounts {
                open: 2,
                in_progress: 1,
                accepted: 1,
                review_due: 1,
            },
            reconciliations: vec![
                reconciliation("Machine", "box1", "open", 9, Some("2026-10-01 09:00:00")),
                reconciliation("File", "templedb/x.py", "in_progress", 1, Some(NOW)),
                reconciliation("Symbol", "templedb/y.py:f", "accepted", 4, None),
            ],
            machines: vec![
                MachineReconcile {
                    machine_name: "box1".into(),
                    last_deployed_at: Some("2026-09-01 00:00:00".into()),
                    last_run: Some("2026-10-17 10:00:00".into()),
                    last_status: Some("ok".into()),
                },
                MachineReconcile {
                    machine_name: "drifted".into(),
                    last_deployed_at: Some("2026-09-01 00:00:00".into()),
                    last_run: Some("2026-10-10 10:00:00".into()),
                    last_status: Some("drift".into()),
                },
                MachineReconcile {
                    machine_name: "unreconciled".into(),
                    last_deployed_at: Some("2026-09-01 00:00:00".into()),
                    last_run: None,
                    last_status: None,
                },
                MachineReconcile {
                    machine_name: "neverdeployed".into(),
                    last_deployed_at: None,
                    last_run: None,
                    last_status: None,
                },
            ],
            hygiene: vec![
                HygieneRow {
                    slug: "templedb".into(),
                    total_imports: 1200,
                    dead_candidates: 480,
                },
                HygieneRow {
                    slug: "bza".into(),
                    total_imports: 100,
                    dead_candidates: 15,
                },
                HygieneRow {
                    slug: "emacs-config".into(),
                    total_imports: 40,
                    dead_candidates: 1,
                },
            ],
            handoffs: HandoffInbox {
                direct: 2,
                broadcast: 1,
            },
        }
    }

    fn lines(facts: &SummaryFacts, color: bool) -> Vec<String> {
        render(facts, &clock(), "box1-123", color)
    }

    fn find(lines: &[String], needle: &str) -> String {
        lines
            .iter()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("no line containing {needle:?} in {lines:#?}"))
            .clone()
    }

    /// One pane's lines: its header, and everything up to the next
    /// header.
    ///
    /// Panes have to be isolated before their rows can be asserted on,
    /// because the row *shapes* repeat across them — `    ! box1` is a
    /// doctor spotlight line and also a reconciliation line, and a
    /// whole-output `find` for either picks up whichever comes first.
    /// Two of these tests were wrong in exactly that way before this
    /// existed. Unpainted output only; a painted header does not start
    /// with its box-drawing run.
    fn pane(lines: &[String], header: &str) -> Vec<String> {
        let start = lines
            .iter()
            .position(|l| l.starts_with(header))
            .unwrap_or_else(|| panic!("no pane {header:?} in {lines:#?}"));
        let mut out = vec![lines[start].clone()];
        for l in &lines[start + 1..] {
            if l.starts_with("──") || l.starts_with("══") {
                break;
            }
            out.push(l.clone());
        }
        out
    }

    /// The pane order is Python's, and the two unported panes hold
    /// their places rather than being dropped — so adding them later
    /// does not move anything.
    #[test]
    fn the_panes_come_in_pythons_order() {
        let out = lines(&populated(), false);
        let headers: Vec<&str> = out
            .iter()
            .filter(|l| l.starts_with("══") || l.starts_with("──"))
            .map(String::as_str)
            .collect();
        assert_eq!(
            headers,
            vec![
                "═════ TempleDB Summary ═════",
                "── Agent fleet (per project) ──",
                "── Ingestion (per adapter) ──",
                "── Systemd units ──",
                "── Doctor invariants (latest results) ──",
                "── Reconciliations (discrepancies being worked on) ──",
                "── Reconcile (per fleet machine) ──",
                "── Python hygiene ──",
                "── Handoff inbox ──",
            ]
        );
    }

    /// An unported pane says so. Silence would read as "no failed
    /// units" and "nothing waiting on you", which are claims this port
    /// cannot make.
    #[test]
    fn the_unported_panes_are_announced_not_omitted() {
        let out = lines(&populated(), false);
        assert!(find(&out, "Agent fleet").starts_with("── Agent fleet"));
        assert_eq!(
            find(&out, "not ported — the agent tables"),
            "  (not ported — the agent tables are outside the mirrored subset)"
        );
        assert_eq!(
            find(&out, "not ported — reads systemd"),
            "  (not ported — reads systemd, not the database)"
        );
    }

    /// Counts are grouped with Python's `{:,}`, and the top-kind line
    /// is indented to the same column as the counts it describes.
    #[test]
    fn the_graph_pane_groups_its_digits() {
        let out = lines(&populated(), false);
        assert_eq!(
            out[3],
            "  Entity graph       61,234 entities, 128,900 relations"
        );
        assert_eq!(
            out[4],
            "                     top: Symbol=21,770, File=13,817, Commit=2,709, Machine=6, ..."
        );
    }

    /// The three freshness classes and their colours, on one pane.
    /// `(never)` is red rather than yellow, because Python's ternary
    /// has no `never` arm and falls through to the `else`.
    #[test]
    fn ingest_ages_pick_their_colour_from_freshness() {
        let out = lines(&populated(), true);
        const GREEN: &str = "\x1b[32m";
        const YELLOW: &str = "\x1b[33m";
        const RED: &str = "\x1b[31m";

        let git = find(&out, "git  ");
        assert!(git.contains("last 30min ago"), "{git:?}");
        assert!(
            git.contains(&format!("{GREEN}2026-10-17 11:30:00")),
            "{git:?}"
        );

        // Nine days: `hours < threshold * 24` is false at a threshold of
        // one hour, so this is `ancient` and renders in days.
        let python = find(&out, "python ");
        assert!(python.contains("last 9d ago"), "{python:?}");
        assert!(
            python.contains(&format!("{RED}2026-10-08 12:00:00")),
            "{python:?}"
        );

        let nix = find(&out, "nix  ");
        assert!(nix.contains("last never"), "{nix:?}");
        assert!(nix.contains(&format!("{RED}(never)")), "{nix:?}");
        assert!(!nix.contains(YELLOW), "{nix:?}");
    }

    /// Python pads the *painted* timestamp to 40, so the nine bytes of
    /// escape are inside the column and the `N ok, N err` tail sits
    /// nine characters early. Reproducing a misalignment needs a test,
    /// because the obvious implementation is the one that fixes it.
    #[test]
    fn the_ingest_timestamp_column_counts_its_escape_codes() {
        let out = lines(&populated(), true);
        let git = find(&out, "git  ");
        // 19 characters of timestamp + 9 of escape = 28, padded to 40:
        // twelve spaces of padding, then the literal one in the format.
        assert!(git.contains("\x1b[0m             12 ok, 1 err"), "{git:?}");
    }

    /// Stripping the escapes from the painted output does not give the
    /// `--no-color` output, because the padding was computed over a
    /// different length. Worth pinning so nobody implements `--no-color`
    /// as a post-processing pass.
    #[test]
    fn no_color_is_not_the_painted_output_with_escapes_removed() {
        let painted = find(&lines(&populated(), true), "git  ");
        let plain = find(&lines(&populated(), false), "git  ");
        let stripped = strip_ansi(&painted);
        assert_ne!(stripped, plain);
        // The plain form is the one whose columns line up: 19 of
        // timestamp padded to 40 leaves 21 spaces before the tail.
        assert!(plain.contains("2026-10-17 11:30:00                      12 ok"));
        // And the stripped form is nine characters short of it.
        assert_eq!(stripped.len() + 9, plain.len());
    }

    fn strip_ansi(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' {
                for c in chars.by_ref() {
                    if c == 'm' {
                        break;
                    }
                }
            } else {
                out.push(ch);
            }
        }
        out
    }

    /// The header counts errored and violated separately, dates the
    /// pane by its *stalest* check rather than its newest, and counts
    /// the **roster** rather than the rows.
    #[test]
    fn the_doctor_header_separates_errors_from_violations() {
        let out = lines(&populated(), false);
        // `1d ago`, not `27h`: the `ancient` cutoff is
        // `threshold * 24`, and the doctor pane's threshold is one
        // hour, so anything past a day renders in days. The reconcile
        // pane's threshold of 168 makes the same arithmetic read very
        // differently — see `the_fleet_pane_splits_deployed_from_never_deployed`.
        //
        // The count is `live_check_names().len()` and not the literal
        // it replaced, and the fixture is what makes that a real
        // assertion rather than a tautology: five rows against the whole
        // roster, so a renderer that counted the rows
        // would say 5 here. It said 5 until step 73, which is the
        // divergence the sweep caught. Computed rather than spelled for
        // *An anchor with no claim*'s reason — the roster's length is
        // CPython's, `tests/roster_parity.rs` reads it there, and a
        // second copy here would be a numeral nothing checks.
        assert_eq!(
            find(&out, "invariants tracked"),
            format!(
                "  {} invariants tracked; 3 violated, 1 could not run  \
                 — stalest 1d ago, re-run `templedb doctor entities`",
                live_check_names().len()
            )
        );
    }

    /// Problems first, and the fresh passing check is *not* shown even
    /// though it is the most recent — which is the bug the ordering
    /// change fixed.
    #[test]
    fn the_doctor_spotlight_shows_problems_not_the_newest_three() {
        let out = lines(&populated(), false);
        let doctor = pane(&out, "── Doctor invariants");
        let spotlight: Vec<&String> = doctor
            .iter()
            .filter(|l| l.starts_with("    ✓") || l.starts_with("    ✗") || l.starts_with("    !"))
            .collect();
        assert_eq!(spotlight.len(), 3, "{doctor:#?}");
        // The errored check leads, because `errored + violated` puts it
        // first regardless of when it ran.
        assert_eq!(
            spotlight[0],
            &"    ! no_undefined_names                            \
              could not run (see `templedb doctor entities`)  (1d ago)"
        );
        // Its stale 389 issues are never printed: an errored check did
        // not run, so the count is left over from the last run that did.
        assert!(!out.iter().any(|l| l.contains("389")), "{out:#?}");
        // The fresh `ok` check is absent despite being the newest of
        // the five — which is the whole point of sorting problems
        // first rather than slicing by recency. Named in the spotlight
        // rather than in the whole pane since step 73: the fixture
        // records five of the roster, so every other name appears on the
        // *never run* line and `foreign_keys_hold` is not among them
        // only because it is one of the five.
        assert!(
            !spotlight.iter().any(|l| l.contains("foreign_keys_hold")),
            "{doctor:#?}"
        );
        // Four problems, three shown.
        assert_eq!(
            find(&doctor, "and 1 more"),
            "    ... and 1 more — `templedb doctor entities`"
        );
    }

    /// A fresh check prints an empty age *through* `_c`, so the line
    /// ends in a muted escape pair wrapping nothing. Python's output
    /// really does carry those nine bytes.
    #[test]
    fn a_fresh_check_still_emits_the_muted_escape_pair() {
        let mut facts = empty();
        facts.invariants = vec![invariant(
            "foreign_keys_hold",
            "ok",
            0,
            "2026-10-17 11:59:00",
        )];
        let out = lines(&facts, true);
        let line = find(&out, "foreign_keys_hold");
        assert!(line.ends_with("OK\x1b[90m\x1b[0m"), "{line:?}");
        // And nothing at all when the paint is off.
        let plain = find(&lines(&facts, false), "foreign_keys_hold");
        assert!(plain.ends_with("OK"), "{plain:?}");
    }

    /// One `ok` row per roster name, so the caller can take names away
    /// rather than add them.
    ///
    /// Built by iterating [`CHECK_NAMES`] rather than by listing fifty
    /// five literals, and the distinction between this and the
    /// *expectations* below is the one *A hand-written key list blinds
    /// BOTH sides* draws: the roster is pinned by
    /// `tests/roster_parity.rs` against CPython's own list, so deriving
    /// the fixture's **inputs** from it is reading the pinned value.
    /// Deriving an expectation from it as well would be the trap —
    /// which is why the assertions below spell the formats they check
    /// and never recompute a count the renderer also computes.
    fn every_invariant_recorded(ran_at: &str) -> Vec<InvariantResult> {
        CHECK_NAMES
            .iter()
            .map(|n| invariant(n, "ok", 0, ran_at))
            .collect()
    }

    /// A roster entry with no recorded result is *tracked and
    /// unmeasured*, and says so on its own line.
    ///
    /// Two fixtures, because the line has a branch: `never_run[:3]`
    /// with ` …` appended only past three. Python's `retired` line has
    /// no such ellipsis — see
    /// `the_retired_line_truncates_silently_and_pythons_never_run_line_does_not`.
    #[test]
    fn a_roster_entry_with_no_result_is_on_the_never_run_line() {
        let mut facts = empty();

        // Exactly one missing: the count is 1 and there is no ellipsis,
        // which is the `len(never_run) > 3` branch not taken.
        let all = every_invariant_recorded("2026-10-17 11:59:00");
        facts.invariants = all[1..].to_vec();
        let out = lines(&facts, false);
        assert_eq!(
            find(&out, "never run"),
            format!("  1 never run: {}", CHECK_NAMES[0])
        );

        // Four missing, so three are named and the fourth is an
        // ellipsis. The four are chosen by *sorting* and not by
        // fixture order, because Python's is `sorted(live - recorded)`
        // — so the names on the line are the alphabetically first
        // three of the four, whatever order they were dropped in.
        let mut dropped: Vec<&str> = vec![
            "wal_within_size_budget",
            "foreign_keys_hold",
            "active_files_have_current_content",
            "no_import_cycles",
        ];
        facts.invariants = all
            .iter()
            .filter(|c| !dropped.contains(&c.check_name.as_str()))
            .cloned()
            .collect();
        dropped.sort_unstable();
        let out = lines(&facts, false);
        assert_eq!(
            find(&out, "never run"),
            format!("  4 never run: {} …", dropped[..3].join(", "))
        );
        // The dropped name that sorts last is *not* on the line, which
        // is the half of `[:3]` an "and the rest are elided" assertion
        // would miss.
        assert!(!out.iter().any(|l| l.contains(dropped[3])), "{out:#?}");
    }

    /// A recorded check that is not on the roster is **named** rather
    /// than hidden, and is not counted among the invariants.
    ///
    /// This is the pane divergence step 73 closed. `symbol_refs_are_
    /// authority_disjoint` is the real retired name and the reason it
    /// is used here rather than an invented one: it is what the live
    /// database held when this was written, and the sweep row that
    /// caught the divergence printed it.
    #[test]
    fn a_recorded_check_off_the_roster_is_retired_and_not_counted() {
        let mut facts = empty();
        let mut rows = every_invariant_recorded("2026-10-17 11:59:00");
        // Stalest in the fixture by a day, which is the second half of
        // the divergence: Python's `oldest` is a `min` over the
        // *filtered* list, so a retired row cannot date the pane.
        rows.push(invariant(
            "symbol_refs_are_authority_disjoint",
            "ok",
            0,
            "2026-10-16 09:00:00",
        ));
        facts.invariants = rows;
        let out = lines(&facts, false);

        assert_eq!(
            find(&out, "retired"),
            "  1 retired check(s) still in invariant_checks: \
             symbol_refs_are_authority_disjoint"
        );
        // Counted out of the roster line: 56 rows, and the count is the
        // roster's.
        assert_eq!(
            find(&out, "invariants tracked"),
            format!(
                "  {} invariants tracked; 0 violated",
                live_check_names().len()
            )
        );
        // And out of the staleness note, which is the number that moved
        // *with* the count in the sweep row. No note at all here: every
        // roster check is a minute old, so `oldest` is fresh and the
        // whole suffix is the empty string.
        assert!(
            !out.iter().any(|l| l.contains("stalest")),
            "a retired row dated the pane: {out:#?}"
        );
        // Nor is it in the spotlight, which iterates the filtered list.
        assert!(
            !out.iter()
                .any(|l| l.starts_with("    ✓ symbol_refs_are_authority_disjoint")),
            "{out:#?}"
        );
    }

    /// The retired line truncates at three **silently** and the
    /// never-run line does not, which is Python's asymmetry and not a
    /// choice this port made.
    #[test]
    fn the_retired_line_truncates_silently_and_pythons_never_run_line_does_not() {
        let mut facts = empty();
        let mut rows = every_invariant_recorded("2026-10-17 11:59:00");
        // Four ghosts, in an order that is not alphabetical: `retired`
        // keeps the *row* order, because Python's comprehension is over
        // `recorded` and `recorded` is ordered by `ran_at`. Only
        // `never_run` sorts.
        for ghost in [
            "zz_retired_d",
            "aa_retired_a",
            "mm_retired_c",
            "bb_retired_b",
        ] {
            rows.push(invariant(ghost, "ok", 0, "2026-10-17 11:59:00"));
        }
        facts.invariants = rows;
        let out = lines(&facts, false);
        assert_eq!(
            find(&out, "retired"),
            "  4 retired check(s) still in invariant_checks: \
             zz_retired_d, aa_retired_a, mm_retired_c"
        );
        // No ` …`, and `bb_retired_b` is simply gone. The sentence that
        // makes this a reproduction rather than a bug: the never-run
        // line one branch up appends ` …` past three and this one does
        // not, in the same `if` chain, in the same function, upstream.
        assert!(!find(&out, "retired").ends_with('…'), "{out:#?}");
        assert!(!out.iter().any(|l| l.contains("bb_retired_b")), "{out:#?}");
    }

    /// Rows for retired checks **only** print `(no doctor runs …)`, and
    /// print neither the retired line nor the never-run one.
    ///
    /// The reachable consequence of Python testing `if not checks`
    /// rather than `if not recorded`, with both extra lines inside the
    /// `else`. Before step 73 the port tested the rows, so this
    /// database rendered a header and a spotlight for checks that no
    /// longer exist.
    #[test]
    fn a_database_of_only_retired_rows_reports_no_doctor_runs() {
        let mut facts = empty();
        facts.invariants = vec![invariant(
            "symbol_refs_are_authority_disjoint",
            "violated",
            7,
            "2026-10-16 09:00:00",
        )];
        let doctor = pane(&lines(&facts, false), "── Doctor invariants");
        assert_eq!(
            doctor,
            vec![
                "── Doctor invariants (latest results) ──".to_string(),
                "  (no doctor runs — try `templedb doctor entities`)".to_string(),
                // The next pane's leading blank, which `pane` hands
                // back because it stops at the next *header*. Asserted
                // rather than filtered out: this test's claim is that
                // the pane holds two lines and nothing else, and a
                // version that dropped empties would pass while an
                // extra blank crept in.
                String::new(),
            ],
            "the retired or never-run line escaped Python's `else`"
        );
    }

    /// `stale or rows`: once anything is stale the listing is replaced,
    /// not prefixed — so the in-progress row from today disappears.
    /// The "... N more" count still measures the full listing.
    #[test]
    fn stale_reconciliations_replace_the_listing() {
        let mut facts = populated();
        facts.reconciliations = vec![
            reconciliation("Machine", "box1", "open", 9, Some("2026-10-01 09:00:00")),
            reconciliation("File", "a.py", "in_progress", 1, Some(NOW)),
            reconciliation("File", "b.py", "accepted", 1, Some(NOW)),
            reconciliation("File", "c.py", "accepted", 1, Some(NOW)),
            reconciliation("File", "d.py", "accepted", 1, Some(NOW)),
        ];
        let out = lines(&facts, false);
        assert_eq!(find(&out, "untouched for"), "  1 untouched for 7+ days");
        let rows: Vec<&String> = out.iter().filter(|l| l.contains("item(s), idle")).collect();
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert!(rows[0].contains("Machine/box1"), "{rows:#?}");
        // Five rows, four of them not shown by `max_rows` — Python
        // compares the listing length, not the shown length.
        assert_eq!(
            find(&out, "more — `templedb reconcile list`"),
            "    ... 1 more — `templedb reconcile list`"
        );
    }

    /// A reconciliation never observed renders `idle Noned`, because
    /// Python interpolates the NULL its SQL `CAST` returned. It is on
    /// stdout, so it is reproduced rather than tidied to `-`.
    #[test]
    fn a_never_observed_reconciliation_prints_pythons_none() {
        let mut facts = empty();
        facts.reconciliation_counts.open = 1;
        facts.reconciliations = vec![reconciliation("Symbol", "x", "accepted", 4, None)];
        let out = lines(&facts, false);
        let row = find(&out, "item(s), idle");
        assert!(row.ends_with("item(s), idle Noned"), "{row:?}");
    }

    /// `subject_ref[:40]` slices characters and then pads to 40, so a
    /// multibyte ref must not be cut mid-character or counted in bytes.
    #[test]
    fn a_long_subject_ref_is_truncated_by_characters() {
        let mut facts = empty();
        facts.reconciliation_counts.open = 1;
        let long = "é".repeat(50);
        facts.reconciliations = vec![reconciliation("File", &long, "open", 1, Some(NOW))];
        let out = lines(&facts, false);
        let row = find(&out, "item(s), idle");
        let subject: String = "é".repeat(40);
        assert!(row.contains(&format!("File/{subject} ")), "{row:?}");
        assert!(!row.contains(&"é".repeat(41)), "{row:?}");
        // Exactly 40 characters, so the pad adds nothing.
        assert!(row.contains(&format!("{subject}    1 item(s)")), "{row:?}");
    }

    /// A machine deployed but never reconciled takes its own line and
    /// prints no age; a machine never deployed is not listed at all,
    /// only counted.
    #[test]
    fn the_fleet_pane_splits_deployed_from_never_deployed() {
        let out = pane(
            &lines(&populated(), false),
            "── Reconcile (per fleet machine)",
        );
        assert_eq!(
            find(&out, "box1"),
            "  ✓ box1                 last 2h ago         ok"
        );
        // 168 hours of threshold means `ancient` starts at 168 *days*,
        // so a week-old reconcile is still counted in hours — 170 of
        // them. Python's arithmetic; see `clock.rs`.
        assert_eq!(
            find(&out, "drifted"),
            "  ✗ drifted              last 170h ago       drift"
        );
        assert_eq!(
            find(&out, "unreconciled"),
            "  ? unreconciled         never reconciled"
        );
        assert_eq!(
            find(&out, "never deployed"),
            "  (1 never deployed via templedb, skipped: neverdeployed)"
        );
        // A machine with no baseline is muted, and its label is prose
        // where every other status prints as stored — `error` included.
        let mut facts = populated();
        facts.machines[0].last_status = Some("no_baseline".into());
        facts.machines[1].last_status = Some("error".into());
        let painted = lines(&facts, true);
        assert_eq!(
            find(&painted, "\x1b[0m box1 "),
            "  \x1b[90m·\x1b[0m box1                 last 2h ago         \
             \x1b[90mreachable, no baseline\x1b[0m"
        );
        assert_eq!(
            find(&painted, "\x1b[0m drifted "),
            "  \x1b[33m?\x1b[0m drifted              last 170h ago       \
             \x1b[33merror\x1b[0m"
        );
        // The undeployed machine is never given a row of its own.
        assert_eq!(
            out.iter().filter(|l| l.contains("neverdeployed")).count(),
            1
        );
    }

    /// The percentage picks the colour, rounds to whole percent, and
    /// the counts keep Python's `{:>3}` / `{:<4}` widths.
    #[test]
    fn hygiene_rows_colour_by_percentage() {
        let out = lines(&populated(), true);
        const GREEN: &str = "\x1b[32m";
        const YELLOW: &str = "\x1b[33m";
        const RED: &str = "\x1b[31m";

        // 480/1200 = 40%: red.
        let worst = find(&out, "templedb  ");
        assert!(worst.contains(&format!("{RED}480")), "{worst:?}");
        assert!(worst.contains(&format!("{RED}40%")), "{worst:?}");
        // 15/100 = 15%: yellow, and the count keeps its right-aligned
        // width of three.
        let mid = find(&out, "bza  ");
        assert!(mid.contains(&format!("{YELLOW} 15\x1b[0m/100 ")), "{mid:?}");
        // 1/40 = 2.5%, which `{:.0}` renders as `2` — half-to-even, the
        // same rule Python's format spec uses.
        let best = find(&out, "emacs-config");
        assert!(
            best.contains(&format!("{GREEN}  1\x1b[0m/40   ")),
            "{best:?}"
        );
        assert!(best.contains(&format!("{GREEN}2%")), "{best:?}");
    }

    /// The inbox is a function of which shell invoked the command, so
    /// the identity is threaded in and appears in two places.
    #[test]
    fn the_inbox_names_the_session_it_was_scoped_to() {
        let out = lines(&populated(), false);
        assert_eq!(
            find(&out, "unacked note(s)"),
            "  2 unacked note(s) for session box1-123"
        );
        assert_eq!(find(&out, "broadcast(s)"), "  1 unacked broadcast(s)");
        assert_eq!(
            find(&out, "view:"),
            "  view: templedb handoff list --for box1-123"
        );
    }

    /// Every pane's empty branch, in one pass — and the reconciliations
    /// pane absent entirely rather than empty, header included.
    #[test]
    fn an_empty_database_renders_every_placeholder() {
        let out = lines(&empty(), false);
        assert_eq!(out[3], "  Entity graph       0 entities, 0 relations");
        assert_eq!(out[4], "                     top: , ...");
        for needle in [
            "(no ingests recorded — run `templedb ingest all`)",
            "(no doctor runs — try `templedb doctor entities`)",
            "(no fleet_machines registered)",
            "(no python imports observed — run `templedb ingest python`)",
            "(no unacked handoffs for this session)",
        ] {
            assert_eq!(find(&out, needle), format!("  {needle}"));
        }
        // The whole pane is gone, not merely empty.
        assert!(
            !out.iter().any(|l| l.contains("Reconciliations")),
            "{out:#?}"
        );
    }

    /// One accepted row and no listing still draws the pane, because
    /// `any_live()` is true — the branch that is easy to get backwards.
    #[test]
    fn a_live_count_alone_is_enough_to_draw_the_reconciliation_pane() {
        let mut facts = empty();
        facts.reconciliation_counts.accepted = 1;
        let out = lines(&facts, false);
        assert!(
            out.iter().any(|l| l.contains("Reconciliations")),
            "{out:#?}"
        );
        assert_eq!(
            find(&out, "accepted"),
            "  0 open, 0 in progress, 1 accepted"
        );
        // Green: nothing open and nothing in progress.
        let painted = find(&lines(&facts, true), "accepted");
        assert!(painted.contains("\x1b[32m0 open"), "{painted:?}");
    }

    /// A review that has come due appends to the head line rather than
    /// recolouring it.
    #[test]
    fn a_due_review_is_appended_to_the_head_line() {
        let out = lines(&populated(), false);
        assert_eq!(
            find(&out, "open, 1 in progress"),
            "  2 open, 1 in progress, 1 accepted  \
             — 1 acceptance(s) past their review date"
        );
    }

    /// The output opens and closes with a blank line, as Python's
    /// leading and trailing `print()` do.
    #[test]
    fn the_output_is_bracketed_by_blank_lines() {
        let out = lines(&populated(), false);
        assert_eq!(out[0], "");
        assert_eq!(out[1], "═════ TempleDB Summary ═════");
        assert_eq!(out[2], "");
        assert_eq!(out.last().unwrap(), "");
    }
}
