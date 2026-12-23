# Dolt insights for TempleDB, and miniPG — a design report

**Date:** 2026-12-03
**Status:** proposal; nothing implemented
**Scope:** what TempleDB should take from Dolt, what it should not, what the
trigger audit found, and whether miniPG changes the Postgres story

---

## 0. The one-sentence version

TempleDB already has Dolt's **history** model and, as of this audit, most of its
**working-set** model too. What it does not have is Dolt's **conflict** model:
conflicts as durable rows rather than a pre-transaction printout resolved by a
flag the caller chose before the conflict list existed. The landing spot for it
is cheaper than first thought — `vcs_working_state.state` already declares a
`'conflict'` value that nothing populates.

---

## 1. What is already here, and must not be rebuilt

| Dolt capability | TempleDB today |
| --- | --- |
| Content-addressed storage | `content_blobs.hash_sha256`, `fileset::hash_bytes` |
| Commit DAG | `vcs_commits`, `vcs_commit_parents`, `vcs_branches` |
| Per-commit changed set | `vcs_file_states`, surfaced as the `commit_files` view |
| Per-row history | `file_contents.version`, `source snapshot` / `revisions` |
| Structural diff | ported `difflib.SequenceMatcher` + `grouped_opcodes`, three `vcs diff` forms, `--side-by-side` |
| **Working set as a table** | **`vcs_working_state`, 2,168 live rows, mirrored at 9 of 11 columns** |
| Conflict *detection* | `conflict.rs`, two ordered checks, parity-tested |
| — (no Dolt analogue) | `edit_intents` + `intent create` / `apply` / `cancel` |

**The `vcs_working_state` row corrects an earlier draft of this report**, which
proposed building it. It exists upstream, has been mirrored since 2026-10-27
when it joined `file set`'s write path, and is keyed
`UNIQUE(project_id, branch_id, file_id)` with `content_text`, `content_blob`,
`content_hash`, `state`, `staged_by_session_id` and `intent_id`.

Its `state` column carries an inline enum comment:

```sql
state TEXT NOT NULL DEFAULT 'unmodified',
  -- 'unmodified', 'modified', 'added', 'deleted', 'conflict'
```

and the live distribution is:

```
unmodified 1999    added 97    deleted 67    modified 5    conflict 0
```

**`'conflict'` is declared and unused.** That single fact is the most useful
thing in this report, and §2 is built on it.

---

## 2. The four insights, ranked by value

### Insight 1 — conflicts are rows, not a printout  **(highest value)**

**Dolt's model.** A merge that hits a conflict still completes. Conflicted rows
are materialised into a per-table conflicts relation holding the base, ours and
theirs versions side by side; they persist in the working set; `status` reports
them; a commit is refused while any remain; resolution is ordinary SQL. The
decision is made *after* the conflict is visible, and per row.

**TempleDB's model.** `detect_conflicts()` runs before the transaction opens and
returns `Vec<Conflict>`; `decide(conflicts, strategy, allow_revert)` collapses it
to `Proceed` / `Abort` / `RefuseRevert` / `Unimplemented`; the list is then
discarded. The strategy is a *command flag*, chosen before the conflict list
exists in any durable form — and for every agent caller `strategy` is `None`,
because `prompt()` has no TTY, which `decide` maps to `Abort`.

**The evidence is in the module's own doc comment.** `--strategy force` reverted
four agent-freeze fixes and four test files on 2026-09-13, and `gui.py` plus
`gui_helpers.py` on 2026-09-14; both times the workspace had been materialised
before a `file set` and the force resolved in the stale tree's favour. Upstream's
fix split the flag (`--strategy force` now refuses an intent conflict without
`--allow-revert-intents`) — which narrows the blast radius and leaves the model
intact: decide blind, then act irreversibly. A conflict is either fatal or
steamrolled, and there is no third state in which it is merely *pending*.

**Revised proposal — complete the upstream enum rather than invent a table.**

An earlier draft proposed a standalone `vcs_conflicts` table and flagged, as an
open question, whether that would be the port's first *additive* divergence —
every divergence to date being a refusal or a rendering. **The audit answers
that question.** `state = 'conflict'` is upstream's own declared value with zero
rows behind it, so populating it completes an upstream design instead of
inventing one. The additive-divergence objection does not apply.

What `vcs_working_state` cannot hold is the other two sides: it has one
`content_hash`, and a three-way view needs base, ours and theirs. So:

```sql
-- One row per conflicted working-state row. 1:1, not 1:N.
CREATE TABLE vcs_conflicts (
    id                 bigint PRIMARY KEY,
    working_state_id   bigint NOT NULL UNIQUE
                         REFERENCES vcs_working_state(id) ON DELETE CASCADE,
    kind               text COLLATE "C" NOT NULL,   -- 'intent_ahead' | 'version'
    base_hash          text COLLATE "C",            -- the materialise point
    ours_hash          text COLLATE "C",            -- the workspace's bytes
    theirs_hash        text COLLATE "C",            -- what the DB now holds
    your_version       text COLLATE "C",
    current_version    text COLLATE "C",
    changed_by         text COLLATE "C",
    changed_at         text COLLATE "C",
    reason             text COLLATE "C",
    detected_at        text COLLATE "C" NOT NULL,
    resolution         text COLLATE "C",            -- 'ours'|'theirs'|'manual'|NULL
    resolved_at        text COLLATE "C"
);
CREATE INDEX vcs_conflicts_unresolved
    ON vcs_conflicts (working_state_id) WHERE resolution IS NULL;
```

Notes on the DDL, each tracking an existing rule in this repo:

- **`COLLATE "C"` on every text column.** The schema file already treats this as
  load-bearing rather than conventional wherever a string comparison decides an
  answer — `content_blobs.created_at` carries a note of its own saying so.
- **`your_version` / `current_version` are `text`, not `bigint`.** Python's two
  conflict dicts disagree on the type — a string in the intent branch, an `int`
  in the version branch — and `conflict.rs` already stores both as `String`
  because what a caller does with either is print it.
- **No `NOT NULL` on the three hashes.** `base_hash` is absent for an intent
  conflict with no snapshot, which is precisely the case check 1 exists to catch
  and check 2 is blind to.
- **If this is ever ordered by `resolved_at`, it needs explicit `NULLS LAST`.**
  The two engines place NULLs oppositely and Python runs on SQLite only.
- **`id` needs `GENERATED BY DEFAULT AS IDENTITY`** added via the `IDENTITY_TABLES`
  block, like the seven tables already there, because a write has to generate it.

Three surfaces on top:

- `templedb vcs conflicts <project>` — read; unresolved rows, `--json`.
- `templedb vcs conflict show <id>` — read; base/ours/theirs through the existing
  difflib renderer. **This is the piece no current command can do**, and the one
  that makes the decision informed rather than blind.
- `templedb vcs resolve <id> --take ours|theirs` — write; one decision per file.

Then `commit` refuses while unresolved rows exist. That is Dolt's status gate.

### Insight 2 — the merge engine, and why the storage half is a trap

**Dolt's model.** Cell-level merge, because storage is a Prolly tree: a
content-addressed, history-independent B-tree whose chunk boundaries come from a
rolling hash of the content. Diff and merge are O(change) rather than O(tree),
and a three-way merge becomes a tree merge over chunk identity, so "both sides
changed disjoint regions" is decidable structurally rather than textually.

**TempleDB's model.** Whole file content per version, so a merge can only be a
text merge. And the text merge is measured bad: Python's `ThreeWayMerge` agrees
with `git merge-file --diff3` on 3 of 11 triples, and four of its "clean" results
write content neither side ever held. One was reproduced end to end —
`templedb intent apply 1645` exited 0 and dropped a line nobody deleted.

**Do not build Prolly trees.** It is a storage-engine rewrite; TempleDB's unit of
change is a file, not a row; the asymptotic win is nothing at this size (largest
project: 929 files, 199k lines); and it would reset the read layer's parity story
to zero.

**Take the narrow half.** Replace `ThreeWayMerge` with a correct line-level
diff3 over the already-ported `SequenceMatcher` and `grouped_opcodes`, and gate
it behind Insight 1 so an unresolvable region produces a conflict row rather than
invented content.

**This diverges from Python and so cannot be byte-diffed** — it needs its own
oracle. Not unprecedented: `search content`'s matching move was "the port's first
deliberate change to *what a command answers* rather than how it says it", taken
because the two full-text indexes disagreed on the hit set. Same shape, same
justification, and the measurement is already done.

### Insight 3 — history as a query surface, not a command surface

**Dolt's model.** Every question about the past is SQL: `AS OF` a revision,
per-table diff and history relations, a log relation. New questions need no new
command.

**TempleDB's model.** History goes through commands — `vcs log`, `vcs show`,
`vcs diff`, `source snapshot`, `source revisions` — each a hand-written query
plus a renderer, and each therefore a parity target. The README notices this from
the other end: `summary` landed at seven panes of nine and raised "a question
about what a command *is*."

**Recommendation: add views, not commands.** The subset is 25 tables and 3 views.
A `file_history` view (per-file version chain) and a `commit_diff` view (most of
`commit_files` already) cost zero rows and zero Python divergence, because a view
is a translation layer this port already does — `commit_files` is "spelled out of
columns the subset already carried." That makes `templedb query` the general
answer to the long tail, which is where the two missing `summary` panes live.

**Honest limit.** Upstream has no such views, so nothing diffs them — the same
position as the tree digest, which Known gaps already flags as unchecked. A
generated-database oracle is the only available gate.

### Insight 4 — the working set belongs in the database  *(largely already true)*

This was the largest item in the first draft and the audit shrank it. The table
exists, it is mirrored, and it has 2,168 live rows. What remains is not building
it but **making it authoritative**: today the directory is the truth and
`vcs_working_state` is a partial shadow, and the two drift silently.

Measured during the session that produced this report, `vcs status templedb-rust`
printed three WARNINGs, named one tree on its `Checkout:` line, reported on a
*different* tree in its body, and ended with `No changes`. The
workspace-ahead-of-database failure has four recorded instances, the fourth
reaching the live table — a `project_files` row for `scratch.rs` listed by
`file ls` with zero `file_contents` rows, unreadable by `file cat`, left by a run
that died inside its own commit.

With Insight 1 landed, `drift` becomes a join against `vcs_working_state` rather
than a tree walk, and "the workspace is ahead of the database" becomes a
representable state. That ordering is the argument for doing Insight 1 first.

---

## 3. The trigger audit

Run against the live SQLite database because triggers are the gate's one total
blind spot — a column a trigger writes and the subset omits diverges invisibly to
the Python byte-diff, the cross-backend sweep **and** the state digest at once.

**61 triggers live. The Postgres subset defines 0.** Four matter here:

| Trigger | On | Writes | Verdict |
| --- | --- | --- | --- |
| `increment` / `decrement` / `update_blob_reference` | `file_contents` | `content_blobs.reference_count` | **Safe by omission** — see below |
| `update_project_files_updated_at` | `project_files` | `project_files.updated_at` | Known gap, mechanism now named |
| `update_branch_head_on_commit` | `vcs_commits` | `vcs_branches.head_commit_id` | Known gap, mechanism now named |
| `link_intent_to_commit` | `vcs_file_states` | `edit_intents.applied_commit_id` | **Open, and it belongs to item 28** |

**The refcount triggers are safe, and the reason is worth recording.**
`intent apply` updates `file_contents.content_hash`, and in SQLite
`update_blob_reference` fires on exactly that — `AFTER UPDATE OF content_hash
... WHEN OLD IS NOT NEW` — decrementing the old blob (floored at 0) and
incrementing the new. Postgres has no such trigger, so the obvious conclusion is
a live divergence in a shipped write. **It is not one**: `reference_count` is not
a mirrored column. It appears zero times in `schema/postgres/001_read_subset.sql`,
so there is nothing on the Postgres side for the trigger to disagree with.

That makes the omission **load-bearing rather than incidental**, which it is not
currently documented as being. Anything that later adds `reference_count` to the
subset — a blob GC pass is the obvious candidate, and `checkout-gc` already has
three passes — must port all three triggers in the same step, and all three
sweeps will stay green while it drifts.

**`link_intent_to_commit` is the one genuinely open item.** It fires
`AFTER INSERT ON vcs_file_states` and back-fills `edit_intents.applied_commit_id`
by matching project, status `'applied'`, `new_content_hash` and `file_path`,
ordered `created_at DESC, id DESC LIMIT 1`. Any port of `vcs commit` — which is
porting-order item 28 — has to reproduce that selection exactly, including the
tie-break, or applied intents silently stop linking to their commits. It is not a
blocker for Insight 1, which writes no `vcs_file_states` row.

**Also noted:** 18 of the 61 are `crsql_*` triggers on `sync_*` tables — that is
cr-sqlite's CRDT replication layer, untouched by anything here.

---

## 4. miniPG

[`progrium/minipg`](https://github.com/progrium/minipg) is one executable that
embeds a real Postgres server and client and is used the way `sqlite3` is: point
it at a path and the path is the database. It embeds the official
`postgres:18-alpine` image and runs Alpine's own Postgres binaries under hyper9,
whose Linux personality executes them on the host hypervisor with a Plan 9 kernel
answering syscalls — no Linux kernel boot, no VM image, no Docker.

**It fits this project unusually well, and the reason is specific.** Four things
had to be true and all four are:

1. **`pg_trgm` is available.** Extensions from the official Alpine image —
   `pgcrypto`, `hstore`, `pg_trgm` — work via `CREATE EXTENSION`. And `pg_trgm`
   is the *only* extension this schema needs; it is already wrapped in a `DO`
   block that degrades to a sequential scan if it is missing. Third-party
   extensions are not supported, which costs nothing here.
2. **A persistent listener exists.** `minipg serve --listen` runs in the
   foreground on `127.0.0.1` by default, which is what `mirror`, `sweep-pg` and
   `pg-verify-ro` need. Background servers also exist, shared between concurrent
   commands with a configurable idle timeout.
3. **Linux x86_64 works without KVM.** h9's emulator needs no privileges and no
   devices; `MINIPG_ENGINE=sud` gives a faster, less-sandboxed native backend.
   Static musl binaries work across glibc distros. Requires Linux 5.11+.
4. **`max_connections` defaults to 100.** Far past anything the sweep does.

**What it would actually buy.** The flake currently pins the `postgresql`
*server* and `just pg-up` runs `initdb`, starts a cluster, creates two databases
and a read-only role. The README's stated reasons for owning that cluster are
reproducibility, disposability, and not needing `nixos system-switch` to change a
test database. **miniPG serves all three strictly better**: the database is a
directory, disposal is `rm -rf`, and there is no cluster lifecycle to get wrong.

**Where it does not fit, and this is the blocker.** `just pg-verify-ro` proves the
`templedb_ro` role is *enforced, not assumed*, and that guarantee is what replaced
`SQLITE_OPEN_READ_ONLY` when the file handle went away. The two-database split —
`templedb_parity` written only by `mirror` and read through `templedb_ro`, versus
`templedb_scratch` read-write and disposable — exists because sharing one would
make a sweep after a write test report the port's own writes as parity failures.
None of that depends on *how* the server is started, so it should survive, but
**role enforcement under miniPG is unverified by this report** and `pg-verify-ro`
is exactly the test that would say. It is also worth checking whether `--pg
MAJOR` can pin the same major the flake pins, since a reproducible parity run is
the stated reason the version is pinned at all.

**Recommendation.** Treat miniPG as a **candidate replacement for `just pg-up`,
not for the Postgres backend**, and gate the decision on one experiment: bring up
a miniPG instance, apply `001_read_subset.sql`, create the `templedb_ro` role,
and run `just pg-verify-ro` and `just sweep-pg` against it. If both pass, the
flake drops a server dependency and CI gets a Postgres it can cache
(`~/.cache/minipg`) rather than build. If `pg-verify-ro` fails, stop — the
read-only guarantee is worth more than the convenience.

---

## 5. Where the conflict rows can live — and why Insight 1 is not a port step

This was the first thing attempted after the audit, and it does not work. The
reason is structural rather than a matter of ordering, and it is worth stating
before the sequencing because it moves Insight 1 to a different repository.

**The port has no durable write target.** Three facts compose:

1. `mirror` is "the one write path in the binary and it writes only to the
   destination: SQLite is read through the same read-only handle every other
   command uses, so the Python implementation's exclusive authority over the live
   file is untouched." The port never writes SQLite — not in `mirror`, and not in
   any of the eight opt-in writes, every one of which is Postgres-only.
2. `templedb_parity` is written **only** by `mirror`, which opens with
   `TRUNCATE`, and the port reads it through the `templedb_ro` role. A row the
   port wrote there would be both forbidden and erased.
3. `templedb_scratch` is explicitly disposable — the justfile says in as many
   words that it is a TRUNCATE target and "a write test that landed there would
   be destroyed."

So a `vcs_conflicts` row written by this binary can only land in a database whose
whole design is that it can be thrown away. Persisted conflicts in a disposable
store are not persisted conflicts.

**Consequence: Insight 1 is an upstream Python change, not a port step.** The
order has to be:

1. **Upstream, in Python.** A migration adding `vcs_conflicts` to the live SQLite
   schema, and `_detect_conflicts` writing `state='conflict'` on
   `vcs_working_state` plus the side row — which is where the detection code
   already lives, and where the authority over the file already is.
2. **Then the port mirrors it.** `vcs_conflicts` becomes the 26th table in the
   subset; `vcs_working_state` needs nothing, being mirrored already.
3. **Then the reads port**, with the ordinary read-first discipline intact and
   real rows to be verified against.

This also dissolves the ordering problem the previous section raised. "Reads
first" failed only because `state='conflict'` has zero rows; once step 1 lands
upstream the rows exist, and no generated oracle is needed to stand in for them.
The generated-oracle route stays available for the *error* paths, which is what
it is good at.

**What the port can do today, with no upstream change:** Insight 3's two views,
because a view is a translation over columns the subset already carries. That is
the only item here that is unblocked.

---

## 6. Sequencing

**In this repository, now:**

1. **The two history views** (Insight 3). The only item here that needs no
   upstream change: zero schema rows, zero Python divergence.

**Upstream, in Python, before the port can follow:**

2. **`vcs_conflicts` migration + `state='conflict'` detection write.** See §5 —
   the port has no durable place to put these rows.
3. **`vcs resolve` + the commit gate.**

**In this repository, after 2–3 land upstream:**

4. **Mirror `vcs_conflicts`** as the 26th table.
5. **The two reads** — `vcs conflicts`, `vcs conflict show` — with real rows
   behind them and the read-first discipline intact.
6. **diff3 replacing `ThreeWayMerge`.** Declared divergence, own oracle.

**Independent of all of the above:**

7. **miniPG.** Not an experiment that can be run as specified; see §4.

---

## 6. What not to take from Dolt

- **Prolly trees / a storage rewrite.** Wrong unit of change; resets parity for a
  win this data size cannot notice.
- **MySQL wire compatibility.** The value here is the agent-facing surface —
  intents, sessions, entities, observations. Dialect compatibility would
  constrain it and buy nothing.
- **Merge-on-pull.** No remotes in Dolt's sense, and the measured merge engine is
  why `intent apply` refuses in the first place.

---

## 7. Open questions

- **Does upstream Python get `vcs_conflicts` too?** Less sharp than it was, since
  `state='conflict'` is upstream's own enum value — but the side table is still
  new, and which implementation owns it should be settled before it lands.
- **Garbage collection.** Resolved `vcs_conflicts` rows need a `checkout-gc`
  fourth pass or a retention policy. Deciding late means a table that only grows.
- **Role enforcement under miniPG.** Unverified here; `pg-verify-ro` decides it.
- **Can miniPG pin the flake's Postgres major?** `--pg MAJOR` exists; whether it
  reaches the same version the flake pins is unchecked.
