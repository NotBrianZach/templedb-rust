# Plan

Agreed 2026-12-29, changed 2026-12-30: **everything moves in one cutover.** This replaces the README's *Porting order* and its *Reads only,
deliberately* and *Deferred, not refused* sections wherever they disagree.

**Goals:** speed, replacing the Python implementation entirely, and one Postgres shared by
several machines.

**One cutover** (decided by the user, 2026-12-30). Python stays in use for every command until
the port can do everything that is kept and the shared Postgres is ready. Then all of it changes
at once. Nothing is installed command by command before that. Two things follow:

- Daily use will not find the port's mistakes for us, so the rehearsal in stage 3 has to.
- Python goes on changing meanwhile. An item is done when it matches Python as installed that
  day, and the full comparison is run again on all of it just before the cutover.

## Measured, 2026-12-29, zMothership2

- `file cat`, `vcs log`, `entity stats`: Python 1.03 to 1.33 s, this port 15 to 53 ms (3 runs each).
- About 16,600 templedb calls in 598 agent transcripts over 30 days, counted by a regular
  expression over Bash calls. 24 commands are 85% of them. Terminal use, Emacs, the GUI and
  timers are not counted.

| Calls | Command | Calls | Command |
|---|---|---|---|
| 3842 | file cat | 403 | source snapshot |
| 1102 | vcs session | 398 | vcs commit |
| 1078 | file ls | 368 | publish run |
| 919 | vcs status | 302 | ai agent |
| 866 | vcs log | 297 | commit |
| 773 | doctor entities | 295 | var export |
| 553 | file set | 199 | storage backup |
| 527 | graph who-uses | 192 | admin db |
| 464 | admin schema | 170 | vcs add |
| 448 | edit | 148 | search content |
| 438 | env var | 144 | env secret |

## Rules

1. **Parity is for data.** Stored rows, exit codes, `--json`, and output that scripts read
   (`file cat`, hashes, paths) match Python exactly. Layout, colour and wording of output for
   people may differ. No new work goes into matching them.
2. **SQLite is the live database until stage 3,** and each machine's local one after it. **Commands are ported to SQLite only**
   (2026-12-31, [SYNC.md](SYNC.md)): Postgres orders shared history. Ordinary commands
   run locally. Explicit fleet operations use the narrow API in sections 13–14 of SYNC.md.
   What already runs on Postgres stays until 2.0 takes it out. Writes are tested on a copy. **Nothing writes to the live database before the
   cutover,** which a person runs.
3. **Never answer approximately.** After the cutover there is no Python to fall back on. A
   command, flag or environment the port does not fully support is refused, with a message that
   says so, and is listed as missing in `docs/COMMANDS.md`.
4. **Stop polishing.** A Known gap is worked on only if it blocks an item below.
5. **Keep the write-up short.** A README entry is at most 15 lines: what changed, what was
   measured, what differs. The reasoning goes in the commit message.

## Next

- [ ] **2.1,** taking with each write its tests, which is what is left of 2.0. Then onward in order.
      Stage 1, 2.4 and the reads of 2.0 are done.
- [ ] For a person: agree or change the *Proposal* column of [COMMANDS.md](COMMANDS.md). 2.5 waits
      for it, stage 1 does not.

## Stage 1: the reads agents use most

- [x] 1.1 **Commit the finished patch** in `~/.cache/templedb-rust-pending/file-set-no-rebase.patch`
      if it applies and passes the gate in one run. Otherwise leave it and go on to 1.2.
      Done 2026-12-29, README step 96.
- [x] 1.2 **The front door.** A mode of the binary, or a second small binary, that is to be
      installed as `templedb`. It answers commands on an explicit list and `exec`s Python for
      everything else, with the same arguments, environment, stdin and exit status.
      - Match on the command *and* every flag. An unknown flag goes to Python.
      - Go to Python when `TEMPLEDB_NO_RUST`, `TEMPLEDB_DEV_MODE` or `TEMPLEDB_URL` is set, and
        for global options (`--json`, `-C`, `--version`).
      - The Python launcher's path is set at build time and can be overridden for tests. If it
        is missing, fail loudly.
      - Use `exec` and not a child process: Python reads its parent's command line.
      - Tests: arguments with spaces and newlines, stdin, exit status, signals, each opt-out.

      Done 2026-12-30, README step 98: `crates/templedb-cli/src/front.rs`. The list holds
      `file cat`. Also decided there:
      - `SUDO_USER` set, or `TEMPLEDB_PATH` set and empty, goes to Python: it opens another database.
      - A listed command that fails before it prints goes to Python too, so refusals are Python's.
      - What the port answers is recorded in `command_invocations`, as Python records it (step 99).
        A person decided this on 2026-12-30. It is the only write to the live database that is
        turned on. Listing a command means giving Python's name for each of its arguments. The
        counts include every caller, so 2.4 can use them.

      **Not to be installed before the cutover** (decided 2026-12-30), and no more commands are
      added to its list. At the cutover it can hand a command back to Python if one is found
      missing. To install it then: build with `TEMPLEDB_RS_PYTHON` set to
      the full path of the Python launcher, and link `templedb` and `tdb` to `templedb-rs`.
      Before that:
      - The oracles find Python's interpreter by reading `templedb` on PATH as a script. They will
        fail, loudly, until they are pointed at the launcher.
- [x] 1.3 **Resolve a session by name.** `TEMPLEDB_SESSION=<name>` is set in every agent
      shell. The port ignores it with a warning, so `vcs log` shows published commits only and
      hides the caller's own. Found 2026-12-29; the README's "byte-identical" missed it.
      Done 2026-12-31, README step 101: by id, by name, and with nothing named by terminal.
      The port finds a session and does not open one. For reads that shows nowhere but in
      `vcs_sessions`. For writes it is in 2.2.
- [x] 1.4 **Check the simple reads properly.** On live data on 2026-12-29 stdout and exit status matched for
      `file cat`, `file ls [-l]`, `file where`, `source snapshot --meta`, `source revisions`,
      `vcs show`, `vcs branch`, `search files`, `project show`, `entity stats`, `intent list` and
      `doctor history`, one or two cases each. Check each properly, with the environment an agent
      has. `file ls` writes a file count to stderr that Python does not; remove it.
      Done 2026-12-31, README step 102. Not covered: `file cat` refuses content kept outside the
      database (no file has any today), and with `SUDO_USER` set the port still opens the
      caller's own database where Python opens that user's. Settle the second before the cutover.
- [x] 1.5 `vcs status`, then `graph who-uses`, then `admin schema`.
      - `vcs status`: done 2026-12-31, README step 103, `--json` included. It answers as if the
        scan had been stored and stores nothing: see 2.2. It refuses a tree that holds a file over
        10 MB, which Python keeps outside the database.
      - `graph who-uses`: done 2027-01-01, README step 104, `--json` included. It does not store the
        question: see 2.5. Its rows come in the order SQLite's plan gives them, as in Python, so
        compare it again whenever either side's SQLite changes version.
      - `admin schema`: done 2027-01-01, README step 105. It answers from a description of Python's
        commands kept in the repository. When Python's commands change the gate fails until
        `just commands-json` is run.

## Stage 2: replace Python

- [ ] 2.0 Take the commands' Postgres half out of the gate: the mirrored sweep, the write tests on Postgres and
      the generated Postgres schema. First list what SQLite does not test without them, and move those
      tests. Then remove the code only they used. Keep `pg-up` and the driver: the hub needs them.
      **The reads: done 2027-01-01,** README step 106. What SQLite did not test without Postgres:
      - Seven reads over rows the live database does not hold, 46 cases. They run on SQLite in
        `tests/generated_reads.rs` now, in the plain `cargo test`.
      - The eight entries and one pane the sweep tolerates against Python (`EXPECTED` and `SUMMARY_EXPECTED` in
        `scripts/parity-sweep.sh`) were also compared between the engines. Nothing replaces that. It showed
        that two engines agreed, not that the answer was right.
      - Every write: 146 tests in `write_parity.rs`, 2 in `gate_parity.rs`, 1 in `set_parity.rs`.

      **Left: the writes.** They exist for Postgres only, as functions that take a `postgres::Transaction`,
      so their tests cannot move before they do. Each moves with its command: `file set`, `commit` and
      `file rm` in 2.1, `vcs commit-staged` in 2.2, `intent create`, `apply` and `cancel`, `file mark` and
      `file retype --apply` in 2.5. When the last has moved, take out `check-all`, `write-test`,
      `gate-oracle`, `set-oracle`, `pg-scratch-schema`, `pg-reschema`, `schema/postgres`, `PgWriter`,
      `PgStore`, `Dialect` and `pgtext.rs`.
- [ ] 2.1 SQLite writes for what already writes to Postgres: `file set`, `commit`, `file rm`.
      `file set --if-match` first has three inputs to bring into line with Python: README, *Known gaps*.
- [ ] 2.2 `vcs session`, `edit`, `vcs add`, `vcs commit`.
      Store what `vcs status` scans, or scan in each command that reads the stored rows: `vcs add`,
      `vcs commit` and `vcs diff` without a file read `vcs_working_state`. The plan of the write
      exists (`workingstate.rs`). It also dates each new content, and a later scan uses that date to
      tell an old tree from new work.
      Then a write that finds no session opens one, as Python does. Until then `file set`,
      `file rm` and `commit` refuse a name that matches none. With nothing named and no session
      in the terminal, `file set` stages nothing and `commit` lands as already published: both
      are wrong once these write to SQLite, so settle this with 2.1.
- [ ] 2.7 (before 2.3) [SYNC.md](SYNC.md) section 11, steps 1 to 4, one at a time and on copies: names that
      hold on every machine and the new commit id; the groups of tables and the check that none is
      left out; an entry with every shared write, and the replay test; merging a diverged branch.
      Audit graph edges that cannot be rebuilt. Preserve their evidence before removing old sync
      tables. Test a fresh SQLite rebuild using shared facts alone (SYNC.md §13).
      The changes to the live schema are written down for the cutover and not made.
- [ ] 2.3 `publish run`, on a scratch repository with a local remote. Never a real one.
- [x] 2.4 `docs/COMMANDS.md`: every Python command, its use in transcripts, timers, Emacs, the
      GUI and other code, whether the port has it, and a proposal to keep or drop it. **A proposal
      only.** A person decides.
      Done 2026-12-30, README step 100. `scripts/command-list.py` refreshes its counts, and with
      `--check` says which commands Python has gained since. Run that before the cutover.
- [ ] 2.5 The rest of the table above, then what 2.4 keeps.
      With the first of them, store what `graph who-uses` was asked in `graph_query_log`, as Python does.
      It ranks the names suggested when none is given, and `graph search` and others store theirs too.
      When this is finished, `admin schema` has to describe the port's commands and not Python's: no
      dropped command in it, and a test that each flag in it is one the port takes.
- [ ] 2.6 A design for the GUI, the MCP server, the agent runner and the timers. They are Python,
      no count above includes them, and they are probably the largest part.
      The command log, counted for 2.4, does include some: the hook run before every agent tool
      call and the guard of unattended runs are a third of all calls.
      Define typed Rust results shared by CLI, Emacs, GUI and MCP. Start with sync status and
      graph queries. Keep existing script output stable. Give new JSON results a schema version.
      Show the resolved project, session and machine where relevant. Explicit flags win.
- [ ] During rehearsal measure SQLite writer wait (p50/p95/p99), retries, transaction duration
      and WAL growth under concurrent agents and indexing. Consider batching background writes
      only if measured waits justify it. Test literal and FTS5 searches separately.

## Stage 3: one shared Postgres, and machines that work offline

Not started, and not to be started by an automated run. Decided 2026-12-29: one Postgres is
shared by all machines, **and templedb must work offline.** So:

- Postgres is the hub and holds the agreed history. Each machine keeps a local SQLite database.
- Reads, edits and commits always work locally. With a connection they reach the hub at once.
  Without one they wait in a local queue and are sent on reconnecting, in order.
- Publishing and deploying need a connection.
- Two machines that commit to one branch while apart are handled as git does: the second one to
  arrive is merged, and a real overlap stops for a person. Nothing is overwritten silently.

What this means for stage 2, now:

- **The SQLite writes are permanent,** not a bridge to be thrown away. Build them to last.
- **A row's integer id means nothing on another machine.** Do not add output, files or stored
  references that rely on one where a commit hash, content hash, slug or path would do. Write
  down the places that already do.
- Keep each write in one transaction that could be recorded and replayed as a unit.

The design is in [SYNC.md](SYNC.md), drafted 2026-12-31: what is shared and what stays on its machine,
what a new machine downloads, the merge rules, secrets, and what replaces the cr-sqlite sync. It was
agreed that day. The hub holds a log of changes, the file contents and the branch heads, and not a copy
of all tables. Its steps 1 to 4 need no hub and are 2.7. Steps 5–8 are stage 3.

**The hub machine and its backups are decided** (by the user, 2026-12-29 and 30). The plan is in the
private `system_config` project, because this repository is public:
`templedb file cat system_config docs/TEMPLEDB_HUB.md`. Keep machine names, addresses and logins
out of this file. What the port needs to know:

- The hub runs Postgres 18, the version the port is tested on.
- It is reached over a private network that encrypts the traffic, so connecting without TLS is
  acceptable there and nowhere else.
- It can be away for days. Publishing and deploying require it. So do
  explicit fleet queries and new fleet reservations once enabled. Local work stays available.
- A restore from each backup must have been tried before the cutover.

Then the cutover:

1. The rest of the schema, and every kept command ported, the GUI, the MCP server, the agent
   runner and the timers included.
2. A rehearsal on copies, with two machines cut off and rejoined. It replays real command lines
   from `command_invocations` through both implementations and compares the results.
3. A way back, tried in the rehearsal: Python and its SQLite file are kept, and what was written
   after the cutover can be carried back to them.
4. One cutover, run by a person, with a fresh backup.

## Proposed follow-up after cutover · shared knowledge and fleet coordination

These features can ship independently. Keep the single Python cutover and stage 3 approval
rule above. Prepare durable evidence during 2.7 so waiting to ship fleet views loses no history.

- [ ] **Shared knowledge** ([SYNC.md](SYNC.md) §13). Preview and promote a finding offline.
      Trace it from a second machine after sync, then retract it and rebuild both graphs.
- [ ] **Fleet graph.** Serve a read-only Postgres projection with its applied position. Test
      lag, purge, restore and rebuild. Local graph queries must make zero network calls.
- [ ] **Fleet coordination** ([SYNC.md](SYNC.md) §14). Start with one job requesting two GPUs
      on one worker. Exercise competing claims, lost replies, partitions and hub recovery
      before extending the same protocol to agent jobs. Keep fixed timers on their owners.
- [ ] **Interfaces.** Show queue age, conflicts, last contact and graph freshness in the CLI,
      Emacs and dashboard. Distinguish local save, hub acceptance, confirmed backup and
      publication. Use unknown when there is no receipt. Test JSON and human views against
      the same fixtures, including an unreachable hub and an outdated client.
