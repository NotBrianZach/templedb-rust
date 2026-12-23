# Dolt insights for TempleDB — deep dive, with measurements and worked examples

**Date:** 2026-12-05
**Status:** analysis; still nothing implemented
**Extends:** `docs/2026-12-03-dolt-insights-for-templedb.md`
**Corrects:** that report's Insight 1 mechanism, and one row of its
"already here" table

---

## 0. What changed since 2026-12-03

Nothing was built. Verified against the live database today:

| Sequencing item from the 2026-12-03 report | State |
| --- | --- |
| 1. The two history views | Not present — no `file_history`, no `commit_diff` |
| 2. `vcs_conflicts` migration + conflict write | No such table; `state='conflict'` still 0 rows |
| 3. `vcs resolve` + the commit gate | No such command; no gate |
| 4. Mirror `vcs_conflicts` as the 26th table | Blocked on 2 |
| 5. `vcs conflicts` / `vcs conflict show` | Blocked on 2 |
| 6. diff3 replacing `ThreeWayMerge` | `src/merge_resolver.py` untouched since 2026-10-07 |
| 7. miniPG | Not attempted |

What *did* change is the evidence. Four of the things that report asserted
turn out to be stronger or differently shaped than stated, and one is wrong:

1. **TempleDB already implements Dolt's conflict model.** Not partially —
   the table, the enum, the base/ours/theirs triple, the resolution states
   and the "markers live in the working set" doctrine all exist, in
   `vcs_merges` + `vcs_merge_files` (2026-10-16). They are scoped to
   `vcs merge`, which has never produced a conflict, which is why the
   previous report found `state='conflict'` empty and concluded nothing
   writes it. **Something does** — `vcs.py:2831`. §1 rebuilds the proposal
   around that.
2. **There is no commit gate, and staging actively works against one.**
   `stage_files` stages every row with `state != 'unmodified'`, which
   includes `'conflict'`. Conflict markers are committable today. §1.6.
3. **The merge engine is worse than "3 of 11 triples".** Re-measured today
   on five hand-built cases: one agreement, and one case that returns
   `success=True` while silently dropping both appended lines. §2.2–2.3.
4. **`file_contents` holds no history at all** — 2,605 rows, 2,605 distinct
   files, zero non-current rows, structurally impossible to have more.
   The "per-row history" row of that report's table overstates what is
   there. §4.1.
5. **`reference_count` is not a liveness count**, and a GC that trusts it
   would delete 4,499 blobs that are the content of committed file states.
   §5.

---

## 1. Insight 1 — conflicts as rows

### 1.1 What Dolt actually does, mechanically

Four pieces, worth separating because TempleDB has three of them:

1. **The merge completes.** A conflicting merge is not rolled back. The
   merge lands, and the conflicting rows are set aside rather than
   discarded.
2. **Conflicts are a relation.** `dolt_conflicts` lists tables with
   conflicts and a count; `dolt_conflicts_<table>` has one row per
   conflicted row with `base_*`, `our_*` and `their_*` columns side by
   side, plus `our_diff_type` / `their_diff_type` (`added` / `modified` /
   `removed`). You can `SELECT` them, `JOIN` them, aggregate them.
3. **Resolution is ordinary DML.** `UPDATE` the target table to whatever
   you want, then `DELETE FROM dolt_conflicts_<table>` to mark it settled —
   or `CALL dolt_conflicts_resolve('--ours', 't')` for the bulk case. The
   decision is made per row, *after* the conflict is visible.
4. **The gate.** While conflicts remain, `dolt_commit` refuses. The
   repository sits in a legible intermediate state with a name
   (`dolt_merge_status`) rather than being either finished or reverted.

### 1.2 What TempleDB has, by path

The crucial structure the previous report missed: **TempleDB has two
conflict paths, and they implement opposite models.**

**Path A — `vcs merge` (the Dolt model, essentially complete):**

```
src/cli/commands/vcs.py:2695   merger = ThreeWayMerge()
                      :2758   success, merged, conflict = merger.merge_files(...)
                      :2773   self._merge_file(merge_id, path, 'conflict',
                                 ours_hash=…, theirs_hash=…, base_hash=…,
                                 conflict_type=…, confidence=…, reasoning=…)
                      :2831   INSERT INTO vcs_working_state (… state …)
                              VALUES (…, 'conflict', NULL, <markers>)
                              ON CONFLICT … DO UPDATE SET state = 'conflict'
                      :2842   self._merge_close(merge_id, 'conflicted', …)
```

And the schema behind it is the proposed `vcs_conflicts` table, already
written and already CHECK-constrained:

```sql
CREATE TABLE vcs_merge_files (
    id            INTEGER PRIMARY KEY,
    merge_id      INTEGER NOT NULL REFERENCES vcs_merges(id) ON DELETE CASCADE,
    file_id       INTEGER,            -- nullable: path is the identity
    file_path     TEXT NOT NULL,
    disposition   TEXT NOT NULL
                    CHECK (disposition IN ('auto_merged', 'fast_forward',
                                           'conflict', 'resolved',
                                           'taken_ours', 'taken_theirs',
                                           'skipped')),
    conflict_type TEXT,
    ours_hash     TEXT,
    theirs_hash   TEXT,
    base_hash     TEXT,
    reasoning     TEXT,
    confidence    TEXT,
    decided_by    TEXT,               -- 'three-way' | 'strategy:ours' | agent id
    resolved_at   TEXT,
    created_at    TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(merge_id, file_path)
)
```

Compare that against the 2026-12-03 proposal's DDL: `base_hash`,
`ours_hash`, `theirs_hash`, `kind` (here `conflict_type`), `reason` (here
`reasoning`), `resolution` (here `disposition`, with four settled values
instead of three), `resolved_at`, `detected_at` (here `created_at`). The
proposal was a re-derivation of a table that shipped on 2026-10-16. Even
the doctrine is written down — `vcs_merges.status` carries the comment
*"conflicted — stopped with conflicts; markers are in `vcs_working_state`
and someone must resolve them."*

**Path B — `file set` / `templedb commit <dir>` (the throwaway model):**

```
src/cli/commands/commit.py:1210  _detect_conflicts() → List[Dict]
                          :1268  check 2: intent_ahead (a file set got there first)
                          :1311  check 1: version mismatch vs checkout snapshot
                          :376   conflicts = self._detect_conflicts(...)
                          :384   print each conflict to stdout
                          :396   strategy = getattr(args, 'strategy', None)
                          :398         or self._prompt_resolution_strategy()
                          :1341        → no TTY? return 'abort'
                          :400   abort → return 1, list discarded
                          :407   force → overwrite, list discarded
                          :456   anything else → "not yet implemented"
```

Nothing durable is written on either branch. The dict list built at 1293
and 1316 dies with the process.

### 1.3 Why the empty table is not the evidence it looked like

`vcs_working_state.state='conflict'` has 0 rows. So do `vcs_merges` and
`vcs_merge_files` — **0 and 0**, with 0 merge commits
(`vcs_commits.merge_parent_commit_id IS NOT NULL` → 0) against 1,844
`vcs_commit_parents` rows. The writer exists and has never been reached,
because no branch merge in this database has ever conflicted.

Meanwhile path B has run constantly: **2,332 applied `edit_intents`**, 2
proposed, 1 cancelled, spanning 2026-09-03 to today.

So the asymmetry is not "the conflict model is unbuilt." It is:

> The conflict model is built on the path that almost never runs, and
> absent from the path that runs thousands of times.

### 1.4 Worked example A — the intent-ahead conflict, as it behaves today

Setup: an agent writes through `file set`, then a second agent commits
from a workspace materialised before that write.

```bash
# agent 1
templedb file set templedb src/foo.py --if-match a1b2c3d4e5f6 < new.py
#   → edit_intents row, status='applied', new_content_hash=<N>
#   → file_contents.content_hash = <N>, version += 1
#   → the OLD content is now unreachable except via content_blobs (§4.1)

# agent 2, workspace materialised when the hash was <O>
templedb commit templedb ~/.config/templedb/edit-workspaces/templedb/agent-2 -m "…"
```

What agent 2 sees (`commit.py:384-394`, verbatim shape):

```
CONFLICTS DETECTED: 1 file(s)
   src/foo.py
      Your version: workspace (stale)
      Current version: DB (via intent #2318)
      Changed by: file set intent applied 2026-12-05 04:19:05
      Reason: workspace is behind DB — a `templedb file set` wrote this
              file after the workspace was last synced. Committing would
              revert that write. Refresh with `templedb file cat templedb
              src/foo.py` > workspace-path, or pass --strategy force to
              overwrite.

How would you like to resolve?
  [a] Abort commit (recommended)
  [f] Force commit (overwrite other changes)
  [r] Attempt auto-rebase (not yet implemented)
Choice: (no TTY — auto-abort; pass --strategy force to override)
```

Three things are wrong with this as an *agent* interface, and they are all
consequences of the conflict not being a row:

- **The only two reachable outcomes are "nothing happened" and "clobber."**
  `[r]` is `Decision::Unimplemented`. Every agent caller gets `[a]`, because
  `prompt()` is gated on `stdin_is_tty`.
- **The next invocation starts from zero.** There is no record that a
  conflict was seen, so a retry loop re-detects, re-prints and re-aborts
  forever. An agent cannot tell "I have already looked at this" from "this
  is new."
- **You cannot see what you would be choosing between.** The message names
  a version and an intent id. The *content* of the three sides is nowhere
  in the output, and no command assembles it — `vcs diff` diffs the
  working state against HEAD, not ours-against-theirs-against-base.

Under Dolt's model the same situation reads:

```bash
templedb vcs conflicts templedb
#  src/foo.py   intent_ahead   base d4e5f6…  ours a1b2c3…  theirs 9f8e7d…
#               detected 2026-12-05 04:21   unresolved

templedb vcs conflict show 1 --side-by-side      # the three sides, rendered
templedb vcs resolve 1 --take theirs             # or --take ours, or edit and mark resolved
templedb vcs commit -p templedb -m "…"           # refused until nothing is unresolved
```

### 1.5 Worked example B — the version conflict, and the blindness check 1 inherits

Check 1 (`commit.py:1311-1323`) compares `file_contents.version` against
`checkout_snapshots.version`. It reports:

```
   src/bar.py
      Your version: 41
      Current version: 44
      Changed by: zach
      Changed at: 2026-12-04 08:52:17
```

Two integers and an author. Not *which* three commits moved it, not what
changed. And note the ordering in `_detect_conflicts`: check 2 `continue`s
(line 1309) so a file flagged as intent-ahead is never version-checked — a
deliberate no-double-report that also means a file with *both* problems is
reported as the intent one only.

The base is also not always available. The 2026-12-03 report's note that
`base_hash` needs no `NOT NULL` is right, and the reason is visible here:
check 1 bails entirely when `not checkout or not snapshot` (line 1312), so
the "no snapshot" case — precisely what check 2 exists to catch — has no
base to render. A conflict row must be able to say *"base unknown"* rather
than fail to exist.

### 1.6 The gate, and the hazard that is live right now

Dolt refuses to commit while conflicts remain. TempleDB does the opposite,
in two steps:

**Step 1 — staging does not exclude conflicts.** `src/services/vcs_service.py:1183`
and `:1193`:

```sql
FROM vcs_working_state ws
 WHERE ws.project_id = ? AND ws.branch_id = ?
   AND ws.state != 'unmodified'          -- 'conflict' passes this filter
```

```sql
UPDATE vcs_working_state
   SET staged_by_session_id = ?
 WHERE project_id = ? AND branch_id = ? AND state != 'unmodified'
```

**Step 2 — commit filters on session, not on state.** `src/cli/commands/vcs.py:819`:

```sql
SELECT ws.*, cb.content_text, fc.file_size_bytes, fc.line_count, pf.file_path
  FROM vcs_working_state ws
  … WHERE ws.project_id = ? AND ws.branch_id = ? AND ws.staged_by_session_id = ?
```

So the reachable sequence is:

```bash
templedb vcs merge templedb feature-x      # → conflicts; markers written to working state
templedb vcs add -p templedb --all         # → stages the conflict rows too
templedb vcs commit -p templedb -m "merge" # → commits `<<<<<<< ours` into history
```

The one thing standing in the way is that `vcs.py:2838` sets
`staged_by_session_id = NULL` on the conflict row, so an *immediate* commit
skips it — which is its own bug (the conflicted file silently drops out of
the merge commit) and is undone by any `vcs add`.

This is unexercised: 0 merges, 0 conflicts, ever. It is not hypothetical —
every statement above is deployed code.

**The gate is small.** One refusal in the commit path:

```sql
SELECT COUNT(*) FROM vcs_working_state
 WHERE project_id = ? AND branch_id = ? AND state = 'conflict'
```

and one exclusion in `stage_files` (`AND state != 'conflict'`), so that
`vcs add --all` cannot stage markers. Both are additive and neither needs
the schema work in §1.7.

### 1.7 Revised proposal — generalise `vcs_merges`, do not add `vcs_conflicts`

The 2026-12-03 proposal (new table, 1:1 with `vcs_working_state`) should be
withdrawn in favour of reusing what shipped on 2026-10-16. Two reasons
beyond not duplicating thirteen columns:

- `vcs_merge_files.disposition` already enumerates the resolution states,
  including `taken_ours` / `taken_theirs` / `resolved`, which the proposed
  `resolution` column had three of. A second enum for the same concept is
  how you get two spellings of "settled."
- `vcs_merges` already carries the *episode*: who, which session, which
  three commits, a `plan_md` for agent testimony, and a status lifecycle
  (`in_progress` → `conflicted` → `completed` | `abandoned`). A conflict
  from `file set` has exactly the same shape minus the branch triple.

What has to change to let path B write there:

```sql
-- vcs_merges: make the branch/commit triple optional, and name the kind
-- of episode. A file-set conflict has no source branch.
ALTER TABLE vcs_merges ADD COLUMN kind TEXT NOT NULL DEFAULT 'branch_merge';
  -- 'branch_merge' | 'intent_ahead' | 'version_skew'
-- source_branch / target_branch are already NOT NULL TEXT; for a non-merge
-- episode both are the current branch, which is true and not a lie.

-- vcs_merge_files: the two integers check 1 reports, which have nowhere to
-- go today. TEXT, not INTEGER, for the reason the earlier report gave —
-- the two Python dicts disagree on the type and every caller prints it.
ALTER TABLE vcs_merge_files ADD COLUMN your_version    TEXT;
ALTER TABLE vcs_merge_files ADD COLUMN current_version TEXT;

-- The index the "is anything unresolved?" gate wants.
CREATE INDEX vcs_merge_files_unresolved
    ON vcs_merge_files (merge_id) WHERE resolved_at IS NULL;
```

`detected_at` is `created_at`, already defaulted. `kind` goes on the
episode rather than the file because a `file set` conflict and a version
skew are different *episodes*, whereas one episode's files can mix
dispositions.

Then `_detect_conflicts` stops returning a list and starts opening an
episode:

```python
# commit.py, replacing the 'conflicts = []' accumulate-and-return
merge_id = self._merge_open(project_id, kind='intent_ahead',
                            branch=current_branch, session_id=sid,
                            plan_md=None)
for change in modified_files:
    …                                   # detection unchanged
    self._merge_file(merge_id, change.file_path, 'conflict',
                     file_id=change.file_id,
                     conflict_type='intent_ahead',
                     base_hash=snapshot['content_hash'] if snapshot else None,
                     ours_hash=change.content.hash_sha256,
                     theirs_hash=current['content_hash'],
                     your_version='workspace (stale)',
                     current_version=f"DB (via intent #{intent_ahead['id']})",
                     reasoning=…, decided_by='detect')
    self._mark_working_state_conflict(change.file_id, markers=None)
self._merge_close(merge_id, 'conflicted', n_conflicts, 0)
```

Note `markers=None`. `vcs merge` writes conflict-marker text into
`vcs_working_state.content_text`; a `file set` conflict should **not**,
because the workspace file on disk is the user's own content and
overwriting it with markers would be a third way to lose work. The row
records the three hashes; the renderer assembles the view on demand.

### 1.8 The three surfaces, with the output they should produce

Reusing `merge-show`'s existing ordering (`vcs.py:2494`, conflicts first)
and its `!` marker (`:2527`):

```
$ templedb vcs conflicts templedb
Episode #7  intent_ahead  opened 2026-12-05 04:21:14  by agent-2  (conflicted)
  !  src/foo.py       intent_ahead   base ──────────  ours a1b2c3d4e5f6  theirs 9f8e7d6c5b4a
     src/baz.py       version_skew   base d4e5f6a7b8c9  ours 112233445566  theirs 778899aabbcc
                      your 41 → current 44, zach, 2026-12-04 08:52:17

2 unresolved.  `vcs conflict show <path>` to see them, `vcs resolve` to settle.
Commit is blocked until then.
```

`base ──────────` rather than `base (none)`: an absent base is the
interesting case (§1.5) and should be visually distinct from a hash.

```
$ templedb vcs conflict show templedb src/foo.py --side-by-side
```

renders through the already-ported `SequenceMatcher` + `grouped_opcodes`
path that `vcs diff --side-by-side` uses. **This is the piece no current
command can produce**, and the justification for the whole insight: today
the choice between "abort" and "force" is made without ever seeing the two
candidates.

```
$ templedb vcs resolve templedb src/foo.py --take theirs
Resolved src/foo.py: took theirs (9f8e7d6c5b4a).
  vcs_merge_files #14 disposition=taken_theirs resolved_at=2026-12-05 04:24:02
  vcs_working_state state → modified
1 unresolved remaining.
```

`--take ours|theirs`, plus `--mark-resolved` for the case where the user
edited the file themselves (disposition `resolved`, `decided_by` = the
session). Deliberately no `--all`: Dolt has the bulk form, and the whole
argument for this insight is that per-file decisions beat one blind flag.

### 1.9 What this does to `--strategy force`

It does not need removing. It becomes a shorthand for "open the episode,
then resolve every file `taken_ours`", which has two properties the current
flag lacks: it leaves a record of what it overrode, and `provenance` can
answer "what did force throw away on 2026-09-13?" — today the answer is
only in that module's doc comment, which is how the two historical
incidents (four agent-freeze fixes and four test files; then `gui.py` and
`gui_helpers.py`) came to be documented in prose rather than queryable.

### 1.10 Tests, and the oracle problem this does not have

Unlike §2, this needs no external oracle. The gate and the surfaces are
testable against rows:

- `vcs commit` refuses with exit 1 while a `state='conflict'` row exists;
  passes once resolved. (Fixture: write the row directly.)
- `vcs add --all` leaves a `state='conflict'` row unstaged.
- An episode with 2 conflicts, resolve 1 → `conflicts` lists 1, commit
  still refuses.
- `resolve --take theirs` sets `file_contents` to `theirs_hash` and
  `disposition='taken_theirs'`, and is idempotent.
- The invariant `every_conflicted_working_state_row_has_an_open_episode` —
  a doctor check, because the pair can now disagree.

Each is a row assertion. The reason this is cheap is the reason §1.7 is
the right shape: the state is in the database, so the test can look at it.

---

## 2. Insight 2 — the merge engine

### 2.1 Dolt's half, and the line to draw

Dolt merges at cell granularity because storage is a Prolly tree —
content-addressed, history-independent, chunk boundaries from a rolling
hash of content — so diff and merge are O(change) and "both sides touched
disjoint regions" is a structural question about chunk identity rather than
a textual guess.

The 2026-12-03 recommendation to not build that stands, and the strongest
argument for it is not the asymptotics (929 files / 199k lines is nothing)
but §4.1 below: **TempleDB does not retain per-version content outside
commits**, so there is no row-level history for a row-level merge to
operate over. A storage rewrite would have to come first, and it is not the
thing that is broken.

What is broken is the text merge, and it is worse than the previous report
recorded.

### 2.2 Re-measured today: five cases, one agreement

Harness (reproducible; `src/merge_resolver.py` + a stub `logger`, compared
against `git merge-file -p --diff3`):

```python
B = "alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\n"
m = ThreeWayMerge()
ok, merged, conflict = m.merge_files("f.txt", ours=fv(o), theirs=fv(t), base=fv(b))
```

| # | Case | git | `ThreeWayMerge` | Agree |
| --- | --- | --- | --- | --- |
| 1 | both substitute a different line, line counts equal | clean | clean, identical | **yes** |
| 2 | ours inserts a line; theirs edits a later line | clean | **false conflict**, and drops `foxtrot` | no |
| 3 | ours deletes a line; theirs edits another | clean | **false conflict**, pairs `echo` against `DELTA` | no |
| 4 | ours appends 2 lines at EOF; theirs edits line 1 | clean, keeps the appended lines | **`success=True`, appended lines silently gone** | no |
| 5 | both edit the same line | conflict, `|||||||` base section | conflict, no base section | no |

Case 4 is the one that matters, because it reports success:

```
-- base --            -- ours --            -- theirs --
alpha                 alpha                 ALPHA
bravo                 bravo                 bravo
charlie               charlie               charlie
delta                 delta                 delta
echo                  echo                  echo
foxtrot               foxtrot               foxtrot
                      golf                        ← added by ours
                      hotel                       ← added by ours

-- ThreeWayMerge: success=True conflict=no --
ALPHA bravo charlie delta echo foxtrot          ← golf and hotel are gone

-- git merge-file --diff3: exit=0 --
ALPHA bravo charlie delta echo foxtrot golf hotel
```

No conflict, no warning, exit 0, two lines of content that one side wrote
and nobody deleted. This is the same failure class as the
`intent apply 1645` instance the earlier report reproduced, with a minimal
repro and a named cause.

Case 2's output is worth printing too, because it is not merely a false
conflict — the conflict region it emits is nonsense, pairing an unrelated
line from each side, and the tail is lost:

```
alpha
bravo
NEW
charlie
<<<<<<< ours
delta
=======
ECHO
>>>>>>> theirs
echo
          ← `foxtrot` never emitted
```

### 2.3 Root cause, exactly

`src/merge_resolver.py:130-239`, `_merge_with_diff3`. Three faults, all in
plain sight:

**(a) Three indices advanced in lockstep over one loop bounded by base.**

```python
while i_base < len(base_lines):               # :157
    base_line   = base_lines[i_base]
    ours_line   = ours_lines[i_ours]     if i_ours   < len(ours_lines)   else None
    theirs_line = theirs_lines[i_theirs] if i_theirs < len(theirs_lines) else None

    if base_line == ours_line == theirs_line: # :163
        merged_lines.append(base_line);  i_base += 1; i_ours += 1; i_theirs += 1
    elif base_line == theirs_line and ours_line != base_line:   # :170
        merged_lines.append(ours_line);  i_base += 1; i_ours += 1; i_theirs += 1
    …
```

Every branch increments all three. An insertion on one side shifts that
side's cursor permanently out of alignment, and from the next line on the
comparisons are between unrelated lines. This is not a diff3
implementation; it is a zip of three lists that happens to be correct when
all three have the same length and differ only by substitution — exactly
case 1, exactly the 3 of 11 the earlier measurement found.

**(b) The loop ends when base ends, so appended lines are never emitted.**
`while i_base < len(base_lines)` with no drain of `ours_lines[i_ours:]` or
`theirs_lines[i_theirs:]`. That is case 4 and the tail loss in cases 2–3.
Nothing reports it, because `conflicts` is empty and line 226 returns
`True`.

**(c) The actual diffs are computed and thrown away.**

```python
ours_diff   = list(difflib.unified_diff(base_lines, ours_lines,   lineterm=''))  # :145
theirs_diff = list(difflib.unified_diff(base_lines, theirs_lines, lineterm=''))  # :146
```

Neither variable is read again. The information needed for a correct merge
is produced and discarded two lines before the broken loop begins.

And the method name claims an algorithm it does not implement: real diff3
emits a `|||||||` base section (case 5), which `_generate_conflict_markers`
does not.

### 2.4 Where it is armed, and how often it has fired

Three live call sites:

| Call site | Command | Fired |
| --- | --- | --- |
| `src/cli/commands/file.py:174` (`rebase_onto_current`, imported at `:143`) | `file set --if-match` when the base moved | 4 times |
| same function | `intent apply` on a stale `base_revision` | (included above) |
| `src/cli/commands/vcs.py:2758` | `vcs merge` | 0 times |

The 4: `edit_intents` rows 1270, 1275, 1282, 1287 — every one on
`patch_summary LIKE '%rebased%'`, every one on project `regr-test`,
every one on 2026-10-27 between 23:23 and 23:43, which is the hour the
rebase feature shipped. **The rebase path has never run on real content in
this database.** Of 2,335 intents, 4 rebased, 0 outside the test project.

That is the good news and the deadline at once. CLAUDE.md now tells every
agent that `--if-match` "costs you nothing" because a moved base is
three-way merged rather than refused — and the engine behind that promise
drops appended lines and reports success. Appending to a file is the most
common edit an agent makes.

### 2.5 The replacement

Standard diff3, over the matcher already ported for `vcs diff`:

```python
def merge3(base, ours, theirs):
    """Longest-common-subsequence diff3. Returns (merged_lines, conflicts)."""
    ours_ops   = SequenceMatcher(None, base, ours).get_opcodes()
    theirs_ops = SequenceMatcher(None, base, theirs).get_opcodes()
    # Walk base once, carrying BOTH opcode streams. At each base position
    # classify the region as: unchanged | ours-only | theirs-only | both.
    #   - unchanged      → emit base
    #   - ours-only      → emit ours' replacement for that base range
    #   - theirs-only    → emit theirs'
    #   - both, equal    → emit either (false conflict avoided)
    #   - both, differing→ conflict region (base, ours, theirs) — no invention
    # Then drain the tails of ours and theirs beyond the last base hunk,
    # which is the bug in (b).
```

Two invariants the current code violates and the replacement must hold,
both checkable as properties rather than cases:

1. **No invention.** Every line in the output appears in `base`, `ours` or
   `theirs`. Case 2 violates this by construction once indices desync.
2. **No silent loss.** If a line is in `ours` and not in `base`, it is
   either in the output or inside a conflict region. Case 4 violates this.

### 2.6 The oracle

The earlier report is right that this diverges from Python and cannot be
byte-diffed, and right that `search content` is the precedent for a
deliberate divergence in *what a command answers*. Concretely:

- **Differential against `git merge-file -p --diff3`** on generated
  triples. Not as a golden-output test — marker text and labels differ —
  but on three decidable facts: did both report a conflict; is the
  conflict-free output identical; does the output satisfy the two
  invariants above.
- **Property tests** for the invariants, over random edit scripts applied
  to a base (insert / delete / replace at random offsets). The two failure
  modes found today are both caught by a few hundred random triples; they
  were not caught because nothing generated any.
- **Regression fixtures** from the five cases in §2.2, plus intent 1645.

And the sequencing from §1 matters here: with the conflict gate in place, a
region the merge cannot settle becomes a `vcs_merge_files` row and a
blocked commit, instead of invented content written to `file_contents`.
Insight 2 is only safe to land *after* Insight 1, which is the reverse of
how urgency reads.

---

## 3. Insight 3 — history as a query surface

### 3.1 Dolt's version

`SELECT … FROM t AS OF 'branch~2'`; `dolt_history_t` (one row per row per
commit); `dolt_diff_t` (`from_*` / `to_*` columns plus `diff_type`);
`dolt_log`; `dolt_blame_t`. New questions cost a query, not a command.

### 3.2 TempleDB's version, and the cost

Five commands — `vcs log`, `vcs show`, `vcs diff`, `source snapshot`,
`source revisions` — each a hand-written query plus a renderer, each a
parity target for the port. The subset is 25 tables and 3 views
(`source_snapshots`, `files_with_types_view`, `commit_files`), and
`commit_files` is already the proof that a view is the cheap way to add a
read: it is spelled out of columns the subset carries, with a `CASE` to
null `new_content_hash` on deletes.

### 3.3 `file_history`, written and run against the live database

```sql
CREATE VIEW file_history AS
SELECT p.slug                               AS project_slug,
       COALESCE(vfs.file_path, pf.file_path) AS file_path,
       c.commit_hash                        AS revision,
       c.commit_timestamp                   AS observed_at,
       c.author                             AS author,
       vfs.change_type                      AS change_type,
       vfs.old_content_hash                 AS old_content_hash,
       vfs.content_hash                     AS content_hash,
       vfs.line_count                       AS line_count
  FROM vcs_file_states vfs
  JOIN vcs_commits   c  ON c.id = vfs.commit_id
  JOIN projects      p  ON p.id = c.project_id
  LEFT JOIN project_files pf ON pf.id = vfs.file_id;
```

Run today for `templedb` / `src/merge_resolver.py`:

| revision | observed_at | change_type | old_h | new_h | lines | author |
| --- | --- | --- | --- | --- | --- | --- |
| 7B162DFC645E5640 | 2026-10-07 20:38:11 | added | — | 771d05c75fd6 | 506 | zach |
| ED5DE8B09E2469CC | 2026-10-07 20:36:44 | deleted | 771d05c75fd6 | 771d05c75fd6 | — | zach |
| D3631E5DFD2BDD03 | 2026-07-18 22:38:48 | added | — | 771d05c75fd6 | 507 | Zach Abel |

Three design facts fall out of running it rather than writing it:

- **`project_id` comes from `vcs_commits`, not `project_files`.** The join
  through `project_files` would drop history for any file whose row was
  hard-deleted — which is why migration 118 denormalised `file_path` onto
  `vcs_file_states` in the first place.
- **The `COALESCE` is load-bearing: 14 of 9,652 `vcs_file_states` rows have
  `file_path IS NULL`** (pre-118 rows). Without the fallback they vanish;
  with it they resolve while their `project_files` row survives.
- **A `deleted` row carries a non-null `content_hash`** — see row 2 above,
  where old and new are the same hash. That is exactly what
  `commit_files`'s `CASE WHEN change_type = 'deleted' THEN NULL` exists to
  mask, and `file_history` should mask it the same way or it will be read
  as "the delete produced content."

The view also makes the add/delete/add churn legible at a glance, which is
the kind of question that currently needs `source revisions` plus reading.

### 3.4 `commit_diff`

```sql
CREATE VIEW commit_diff AS
SELECT p.slug        AS project_slug,
       c.commit_hash AS revision,
       c.commit_timestamp AS committed_at,
       c.author      AS author,
       COALESCE(vfs.file_path, pf.file_path) AS file_path,
       vfs.change_type AS change_type,
       vfs.old_content_hash AS old_content_hash,
       CASE WHEN vfs.change_type = 'deleted' THEN NULL
            ELSE vfs.content_hash END       AS new_content_hash,
       vfs.line_count AS line_count
  FROM vcs_commits c
  JOIN vcs_file_states vfs ON vfs.commit_id = c.id
  JOIN projects p ON p.id = c.project_id
  LEFT JOIN project_files pf ON pf.id = vfs.file_id;
```

Verified against `templedb-rust` commit `C11F19FB53BC98C8` (step 61):
`added 1, modified 6`, matching its `vcs show`.

With these two, the long-tail questions stop needing commands:

```sql
-- churn by file, last 30 days
SELECT file_path, COUNT(*) FROM commit_diff
 WHERE project_slug='templedb' AND committed_at > date('now','-30 days')
 GROUP BY file_path ORDER BY 2 DESC LIMIT 20;

-- files whose only history is an add (never touched since)
SELECT file_path FROM file_history WHERE project_slug='templedb'
 GROUP BY file_path HAVING COUNT(*)=1 AND MIN(change_type)='added';

-- who last touched each file in a directory
SELECT file_path, MAX(observed_at), author FROM file_history
 WHERE project_slug='templedb' AND file_path LIKE 'src/services/%' GROUP BY file_path;
```

### 3.5 The honest limit, restated

Upstream has no such views, so nothing byte-diffs them — same position as
the tree digest. The mitigation is narrower than "a generated-database
oracle": both views are pure projections of tables already mirrored, so a
**row-count and checksum equality between the SQLite view and the Postgres
view** on the same mirrored data is a real gate, even without a Python
implementation to compare against. That is weaker than parity and stronger
than nothing, and it is what `commit_files` already relies on.

---

## 4. Insight 4 — the working set, and what "authoritative" costs

### 4.1 The correction: there is no uncommitted history

The 2026-12-03 "already here" table lists *per-row history* against
`file_contents.version` + `source snapshot` / `revisions`. Measured:

```
is_current=1 → 2,605 rows, 2,605 distinct files, max(version)=75
is_current=0 → 0 rows
```

And `UNIQUE(file_id, is_current)` makes more than one non-current row per
file **structurally impossible**. So:

- `version` is a counter, not an index into anything. It reaches 75 for
  some file; 74 of those contents are not in `file_contents`.
- Historical content is recoverable only through `vcs_file_states` → i.e.
  only for *committed* states. The chain of `file set` writes between two
  commits is unrecoverable by design.
- `content_blobs` usually still holds the bytes (nothing deletes them
  today), but nothing *references* them, so "the previous version of this
  file" is not a query — it is a hash you must already have.

This matters for Insight 1 directly: a conflict row's `base_hash` is the
materialise point, which is frequently an *uncommitted* intermediate state.
The hash is meaningful only while the blob survives, which §5 turns into a
hard constraint.

### 4.2 The drift, measured

`vcs_working_state`: **2,287 rows** (up from the 2,168 of two days ago).

| state | rows | ws hash ≠ current DB hash | ws hash NULL |
| --- | --- | --- | --- |
| unmodified | 2,027 | **3** | 69 |
| added | 182 | 0 | 0 |
| deleted | 72 | 0 | 72 (correct) |
| modified | 6 | 0 | 2 |
| conflict | 0 | — | — |

The three are live, not historical — `bza`, `last_modified 2026-12-05
04:33:08`, today:

```
frontend/tests/atlas.mjs                    ws ec1f8945999d  db ed771da69175
frontend/lib/concepts/ontology-structure.ts ws 902e29863a56  db 63107bd3d1ff
frontend/lib/concepts/armature.ts           ws b524d5d0ce91  db 168dbf36ea5e
```

Each row says `unmodified` while holding a different hash from
`file_contents`. Under "the table is a shadow" that is a stale shadow; once
the table is authoritative it is a contradiction, and a doctor check.

The 69 `unmodified` rows with a NULL `content_hash` are the other half:
rows that assert cleanliness while recording nothing to be clean about.

### 4.3 Listed but unreadable: 62 files

`project_files` rows with `status='active'` and no `is_current` content:

| project | count |
| --- | --- |
| templedb | 59 |
| bza, armat-sur, woofs_projects | 1 each |

The 59 are not the `scratch.rs` failure mode the earlier report described.
They are all `reports/*.html`, all created `2026-11-27 22:26:35` — the
reports-into-the-database migration, which created the `project_files`
rows and left the contents behind. Observable:

```
$ templedb file ls templedb reports/ -l
     0 loc  immutable      reports/2026-08-08-readonly-viewing-surface.html
     …

$ templedb file cat templedb reports/2026-08-08-readonly-viewing-surface.html
ERROR    Could not read file content from database
$ echo $?
0
```

**`file cat` prints an error and exits 0.** A caller that checks the exit
status — a script, an agent, a `publish` step — reads this as success with
empty content, which is the shape of hazard 1 in CLAUDE.md with no
`--if-match` to save it. That is a separate bug from the migration
leavings, and it is the cheaper of the two to fix.

### 4.4 What making it authoritative actually requires

Not one change but four, in order:

1. **A writer for every path.** `file set` writes `vcs_working_state`
   today; `templedb commit <dir>`'s scan does not uniformly, which is where
   the 3 divergent rows and 69 NULL hashes come from.
2. **`drift` becomes a join, not a tree walk** — the earlier report's
   point, and the payoff.
3. **Three doctor invariants**, each of which the live data would fail
   right now:
   `working_state_unmodified_rows_match_file_contents` (3 failures),
   `working_state_rows_have_a_content_hash_unless_deleted` (69),
   `active_project_files_have_readable_content` (62).
4. **A decision about `content_text` / `content_blob`.** The Postgres
   subset mirrors 9 of 11 columns, omitting exactly these two. If the table
   becomes authoritative, the content it holds is no longer derivable from
   `file_contents`, and the mirror omission stops being free — the same
   shape as the `reference_count` omission in §5, found before it bites
   rather than after.

---

## 5. The trigger audit, deepened: `reference_count` is not a liveness count

The earlier report's conclusion — the three refcount triggers are safe by
omission, and anything adding `reference_count` to the subset must port all
three — is correct and understates the hazard. The column does not mean
what a GC would read it as.

```
content_blobs                              7,449
  reference_count = 0                      5,011   (67%)
    …also referenced by vcs_file_states     4,499
    …also referenced by edit_intents        1,798
```

The triggers count references from `file_contents` only — one row per file,
the current version. They do not count `vcs_file_states` (committed
history), `edit_intents.new_content_hash` (proposals), `checkout_snapshots`
or `vcs_merge_files.{base,ours,theirs}_hash`. So `reference_count = 0`
means "not the current content of any file," not "unreferenced."

A blob GC deleting zero-refcount blobs would delete **4,499 blobs that are
the content of committed file states** — i.e. most of this database's
history — and `source snapshot --rev` would start returning nothing for
commits that still exist. `checkout-gc` already has three passes and the
earlier report names a fourth for resolved conflicts; this is the trap
waiting at that work.

Two consequences for the §1 design:

- `vcs_merge_files.{base,ours,theirs}_hash` must be understood as pinning
  blobs. Either a real FK to `content_blobs(hash_sha256)` with
  `ON DELETE RESTRICT` (as `file_contents.content_hash` already has) or an
  explicit note that a GC must consult this table.
- The right name for a liveness check is not `reference_count` but a view
  that unions every referencing column. That is an Insight 3 view, and it
  is the one with a concrete caller.

---

## 6. Revised sequencing

Dependencies, not preferences:

```
(A) file cat exits 0 on read failure               ← independent, smallest
(B) commit gate + stage_files excludes 'conflict'   ← independent of schema
(C) file_history / commit_diff views                ← port-side, unblocked
(D) vcs_merges.kind + the two version columns        ← upstream migration
(E) _detect_conflicts opens an episode               ← needs D
(F) vcs conflicts / conflict show / resolve          ← needs E
(G) mirror vcs_merges + vcs_merge_files (26th/27th)  ← needs D
(H) diff3 replacing ThreeWayMerge                    ← needs B+F to fail safe
(I) blob-liveness view; GC decision                  ← needs nothing, blocks GC
(J) miniPG                                           ← independent
```

(A) and (B) are hours and reduce live risk. (H) is the one with a measured
data-loss bug behind it, and it should still not go first: without (B) and
(F) an unresolvable region has nowhere to go but into `file_contents`.

## 7. What not to take from Dolt — unchanged, with specifics

- **Prolly trees.** Wrong unit of change, and §4.1 shows there is no
  per-version row history for cell-level merge to work over.
- **MySQL wire compatibility.** The value here is the agent-facing surface;
  dialect fidelity would constrain it and buy nothing.
- **`dolt_conflicts_resolve('--ours', …)` as the primary interface.** Take
  the table, not the bulk flag — the bulk flag is `--strategy force` with
  better provenance, and the whole argument of §1 is that the per-file
  decision is the point.
- **Merge-on-pull.** No remotes in Dolt's sense.

## 8. Open questions

- **Does `vcs_merges` want renaming** if it hosts non-merge episodes?
  `vcs_conflict_episodes` is more honest and costs a migration plus five
  command names. Leaning no: the table's own comments already generalise.
- **Retention.** `vcs_merges` rows accumulate per conflict episode rather
  than per branch merge once (E) lands — orders of magnitude more rows than
  the table was sized for. A `checkout-gc` pass or a retention window has
  to be decided before, not after.
- **Should `file set` ever write markers?** §1.7 says no. The counter-case
  is an agent that wants the three-way view in the file it is editing;
  `vcs conflict show > file` covers it without the write path doing it
  unasked.
- **miniPG role enforcement** — unverified, `pg-verify-ro` decides it.
- **Does the Postgres subset need `content_text`/`content_blob` on
  `vcs_working_state`** once §4.4 lands?
