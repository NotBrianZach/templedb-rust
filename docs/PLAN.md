# Plan

Agreed 2026-12-29. This replaces the README's *Porting order* and its *Reads only,
deliberately* and *Deferred, not refused* sections wherever they disagree.

**Goals:** speed, replacing the Python implementation entirely, and one Postgres shared by
several machines. **In that order,** because Python writes only to SQLite: moving to Postgres
while Python still writes anything would leave two databases that disagree.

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
2. **SQLite is the live database until stage 3,** and each machine's local one after it. Writes are ported to SQLite as well as
   Postgres. They are tested on a copy. **Turning a write on against the live database is a
   person's decision, one command at a time.** Automated runs never do it.
3. **When in doubt, Python answers.** A command, flag or environment the port does not fully
   support goes to Python. It never answers approximately.
4. **Stop polishing.** A Known gap is worked on only if it blocks an item below.
5. **Keep the write-up short.** A README entry is at most 15 lines: what changed, what was
   measured, what differs. The reasoning goes in the commit message.

## Stage 1: speed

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

      **To install it** (a person, in the `templedb` flake): build with `TEMPLEDB_RS_PYTHON` set to
      the full path of the Python launcher, and link `templedb` and `tdb` to `templedb-rs`.
      Before that, two things:
      - **Decide about `command_invocations`.** Python records every command there. What the port
        answers is not recorded, and this port may not write to the live database. `file cat` is
        16,499 of its 101,978 rows. No other code in the `templedb` package reads the table.
        It also counts every caller, so 2.4 should use it, and before the counts stop.
      - The oracles find Python's interpreter by reading `templedb` on PATH as a script. They will
        fail, loudly, until they are pointed at the launcher.
- [ ] 1.3 **Resolve a session by name.** `TEMPLEDB_SESSION=<name>` is set in every agent
      shell. The port ignores it with a warning, so `vcs log` shows published commits only and
      hides the caller's own. Found 2026-12-29; the README's "byte-identical" missed it. Until
      this lands `vcs log` stays off the list.
- [ ] 1.4 **First list.** On live data on 2026-12-29 stdout and exit status matched for
      `file cat`, `file ls [-l]`, `file where`, `source snapshot --meta`, `source revisions`,
      `vcs show`, `vcs branch`, `search files`, `project show`, `entity stats`, `intent list` and
      `doctor history`, one or two cases each. Check each properly, with the environment an agent
      has, before listing it. `file ls` writes a file count to stderr that Python does not; remove it.
- [ ] 1.5 `vcs status`, then `graph who-uses`, then `admin schema`.

Packaging is a change to the `templedb` flake, another project. A person installs it.

## Stage 2: replace Python

- [ ] 2.1 SQLite writes for what already writes to Postgres: `file set`, `commit`, `file rm`.
      `file set --if-match` first has three inputs to bring into line with Python: README, *Known gaps*.
- [ ] 2.2 `vcs session`, `edit`, `vcs add`, `vcs commit`.
- [ ] 2.3 `publish run`, on a scratch repository with a local remote. Never a real one.
- [ ] 2.4 `docs/COMMANDS.md`: every Python command, its use in transcripts, timers, Emacs, the
      GUI and other code, and a proposal to keep or drop it. **A proposal only.** A person decides.
- [ ] 2.5 The rest of the table above, then what 2.4 keeps.
- [ ] 2.6 A design for the GUI, the MCP server, the agent runner and the timers. They are Python,
      no count above includes them, and they are probably the largest part.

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

Still to be designed: what is shared and what stays on its machine (agent sessions, checkouts
and caches probably stay), what a new machine downloads, the merge rule for things that are not
files, secrets, and what replaces the cr-sqlite sync, which carries no file contents.

**The hub machine and its backups are decided** (by the user, 2026-12-29 and 30). The plan is in the
private `system_config` project, because this repository is public:
`templedb file cat system_config docs/TEMPLEDB_HUB.md`. Keep machine names, addresses and logins
out of this file. What the port needs to know:

- The hub runs Postgres 18, the version the port is tested on.
- It is reached over a private network that encrypts the traffic, so connecting without TLS is
  acceptable there and nowhere else.
- It can be away for days. Only publishing and deploying may depend on it.
- A restore from each backup must have been tried before the cutover.

Then: the rest of the schema, a rehearsal on copies with two machines cut off and rejoined, one
cutover, and a way back.
