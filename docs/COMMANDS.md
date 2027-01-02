# Every command of the Python templedb

Item 2.4 of [PLAN.md](PLAN.md). It says what "everything" is: the cutover needs each command
marked *keep*. **Keep and drop are proposals. A person decides**, by editing the Proposal column.

## Result

| | Commands |
|---|---|
| All, counting each spelling | 495 |
| Proposed to keep | 305, of which 15 are second spellings of another |
| Proposed to drop | 190 |
| Kept, and the port has all of it | 22 |
| Kept, and the port has part of it, or writes to Postgres only | 16 |
| Kept, and the port has nothing | 267 |

The port takes the global option `--json` for `vcs status` only, and `-C` for no command. A script outside
templedb uses `--json vcs log`.

**Most of the work is not in the commands agents type.** In the log, the hook that runs before
every agent tool call and the guard of unattended runs are a third of all calls. A third more is
`env var get`, nearly all of it two cron jobs that run every minute. So 2.6 and `env var get`
decide how much faster the machine feels, not only the reads in stage 1.

## Look at these before agreeing

- **`deploy fleet`**: only the list of machines is kept. The rest was not used in the period, but
  Emacs has buttons for it.
- **`sync`**: dropped because the shared Postgres replaces it. Nothing replaces it before then.
- **`nixos` second spellings**: `nixos config set` and `nixos config-set` are one command. The
  spelling with a hyphen is kept, because Emacs and the GUI use it.
- **`config-ast`, `ast`**: an unfinished migration. `doctor entities` still reads its data.
- **`env direnv`**: a wrapper script in the templedb project calls it.
- **Kept though unused**: restoring a backup, revoking a key, setting up a machine, and the
  `vcs merge` family, which stage 3 needs.

## Found on the way: calls to commands that do not exist

Python's, so reported and not changed here. `vcs_status` was run on 2026-12-30. The others were read
in the code and checked against the list of commands.

- The MCP tools `vcs_status` and `vcs_commit` run `./templedb`, which is not in the installed
  package: "No such file or directory".
- Four GUI actions run `env set`, `env rm`, `secret export` and `db migrate`. The commands are
  `env var set`, `env var unset`, `env secret export` and `admin db migrate`.
- Two scripts in other projects run `env set` and `env get`.

## How it was counted

`python3 scripts/command-list.py` refreshes the first three columns and keeps the rest. With
`--check` it only says which commands Python has gained or lost. Run that before the cutover.

- **Log** is `command_invocations`: every caller, Emacs, the GUI and timers included. It is written
  when a command ends, so one that is still running (`gui`) is missing. The port's own comparison
  runs are left out by a rule of thumb: a minute with three different commands that only they run
  together. That can hide a few real calls.
- **Transcripts** are what agents typed, found by a pattern. Calls for `--help` are in it.
- **Called by** was read out of the code on 2026-12-30. *Script* is another project's script or Nix
  module, *Python* is templedb calling itself. Emacs commands built at run time may be missed.
- **Port** says *yes* when every option exists. Item 1.4 still has to check the answers.
- The period is short. A command used twice a year looks unused, so those judged to be recovery or
  setup are kept by hand.

## The commands

<!-- table: begin -->
Counted 2026-12-30: 495 commands, 19 days of the command log, 30 days of transcripts (591 files).

| Command | Log | Transcripts | Called by | Port | Proposal | Note |
|---|---|---|---|---|---|---|
| `admin bootstrap` |  |  |  | no | keep | recovery |
| `admin cache cleanup` |  |  |  | no | drop | unused |
| `admin cache list` |  |  |  | no | drop | unused |
| `admin cache stats` |  |  |  | no | drop | unused |
| `admin checkout-forget` | 27 | 27 |  | no | keep |  |
| `admin checkout-gc` | 29 | 59 |  | `--dry-run`; the rest Postgres only | keep |  |
| `admin db check` | 35 | 78 |  | no | keep |  |
| `admin db migrate` | 38 | 67 | Emacs | no | keep |  |
| `admin db repair` |  |  |  | no | keep | recovery |
| `admin db stamp` |  |  |  | no | keep | recovery |
| `admin db status` | 20 | 31 |  | no | keep |  |
| `admin gitserver config get` |  |  |  | no | drop | unused |
| `admin gitserver config set` |  |  |  | no | drop | unused |
| `admin gitserver list-repos` |  |  |  | no | drop | unused |
| `admin gitserver start` |  | 2 |  | no | keep |  |
| `admin gitserver status` |  | 3 |  | no | keep |  |
| `admin gitserver stop` |  |  |  | no | keep |  |
| `admin lock-checkouts` | 7 | 30 |  | no | keep |  |
| `admin schema` | 209 | 455 |  | yes | keep | describes Python's commands until the cutover (PLAN 2.5) |
| `admin stage-gc` |  | 3 |  | no | keep |  |
| `admin status` | 1 | 1 |  | no | keep | same as `status` |
| `admin which` | 1 | 5 |  | no | keep |  |
| `ai agent` |  | 48 |  | no | keep | same as `ai agent sessions` |
| `ai agent ask` | 1 | 2 |  | no | keep | same as `ai agent ask list` |
| `ai agent ask expire` |  |  | Emacs | no | keep |  |
| `ai agent ask list` | 2 | 4 | Emacs | no | keep |  |
| `ai agent ask respond` | 2 | 2 | Emacs | no | keep |  |
| `ai agent broker serve` |  |  |  | no | keep |  |
| `ai agent broker status` | 2 | 2 |  | no | keep |  |
| `ai agent broker stop` |  |  |  | no | keep |  |
| `ai agent doctor` |  | 3 | Emacs | no | keep |  |
| `ai agent fleet` | 50 | 55 | Emacs | no | keep |  |
| `ai agent gc` |  |  |  | no | keep |  |
| `ai agent guard` | 12020 |  | hook | no | keep | before every tool call of an unattended run |
| `ai agent log` | 1 | 9 | Emacs | no | keep |  |
| `ai agent models` |  | 2 | Emacs | no | keep |  |
| `ai agent notify` |  | 1 |  | no | keep | same as `ai agent notify list` |
| `ai agent notify decide` |  |  | MCP | no | keep |  |
| `ai agent notify drain` |  | 2 |  | no | keep |  |
| `ai agent notify list` | 1 | 3 | Emacs | no | keep |  |
| `ai agent notify show` |  | 2 |  | no | keep |  |
| `ai agent notify test` | 1 | 4 |  | no | keep |  |
| `ai agent providers` |  | 2 | Emacs | no | keep |  |
| `ai agent resume` | 5 | 7 |  | no | keep | 2.6 |
| `ai agent run` | 10 | 5 |  | no | keep | 2.6 |
| `ai agent schedule` | 1 | 3 |  | no | keep |  |
| `ai agent serve` | 6 | 2 | Emacs | no | keep | 2.6 |
| `ai agent sessions` | 17 | 6 | Emacs | no | keep |  |
| `ai agent stop-stale` | 7 | 14 | Emacs | no | keep |  |
| `ai agent task` |  | 12 | GUI | no | keep | same as `ai agent task list` |
| `ai agent task add` | 1 | 5 | Emacs | no | keep |  |
| `ai agent task disable` | 4 | 8 |  | no | keep |  |
| `ai agent task enable` | 3 | 8 |  | no | keep |  |
| `ai agent task list` | 20 | 46 |  | no | keep |  |
| `ai agent task rm` | 1 | 2 |  | no | keep |  |
| `ai agent task show` | 20 | 51 |  | no | keep |  |
| `ai agent task update` | 4 | 14 |  | no | keep |  |
| `ai agent tick` | 1004 | 6 | timer | no | keep | 2.6 |
| `ai agent todo done` | 9 | 11 | Emacs | no | keep |  |
| `ai claude` |  | 2 |  | no | keep | starts Claude |
| `ai claude hook` | 20088 |  | hook | no | keep | before every agent tool call |
| `ai claude launch` |  | 2 |  | no | keep |  |
| `ai claude setup` |  |  |  | no | keep |  |
| `ai claude status` |  |  |  | no | drop | unused |
| `ai emacs reload` |  | 1 |  | no | keep |  |
| `ai mcp daemon` | 8 |  | service | no | keep | 2.6; it also runs the hooks |
| `ai mcp serve` | 584 | 3 | MCP | no | keep | 2.6 |
| `ai prompt create` |  |  |  | no | drop | no prompt has ever been used |
| `ai prompt list` |  |  |  | no | drop | no prompt has ever been used |
| `ai prompt project-list` |  |  |  | no | drop | no prompt has ever been used |
| `ai prompt render` |  |  |  | no | drop | no prompt has ever been used |
| `ai prompt show` |  |  |  | no | drop | no prompt has ever been used |
| `ast` | 1 | 1 |  | no | drop | an unfinished migration, as its own help says |
| `ast build` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `ast deploy` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `ast diff` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `ast list` |  | 1 |  | no | drop | an unfinished migration, as its own help says |
| `ast promote` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `ast show` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `build` |  |  |  | no | drop | unused |
| `claims explain` | 3 | 3 |  | no | keep |  |
| `claims list` | 4 | 4 |  | no | keep |  |
| `claims promote` | 1 | 1 |  | no | keep |  |
| `claims promotions` | 3 | 3 |  | no | keep |  |
| `claims show` | 5 | 5 |  | no | keep |  |
| `claims stale` |  | 1 |  | no | keep |  |
| `claims status` |  |  |  | no | drop | unused |
| `commit` | 187 | 343 |  | Postgres only | keep |  |
| `config link` |  |  |  | no | keep |  |
| `config list` | 1 | 1 | Emacs | no | keep |  |
| `config ls` |  |  |  | no | drop | same as `config list` |
| `config unlink` |  |  |  | no | keep |  |
| `config verify` |  |  | Emacs | no | keep |  |
| `config-ast` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast disable` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast enable` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast generate` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast host add` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast host list` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast import` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast import-all` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast orphans` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast owners` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast query` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast seed` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast set` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast stats` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast tree` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `config-ast unset` |  |  |  | no | drop | an unfinished migration, as its own help says |
| `context` | 1 | 4 |  | no | keep | only says that a subcommand is needed |
| `context entity` | 1 | 1 |  | no | keep |  |
| `context eval` | 1 | 3 |  | no | drop | barely used |
| `context session` | 2 | 2 |  | no | keep |  |
| `context task` | 7 | 7 |  | no | keep |  |
| `deploy appstore homebrew` |  |  |  | no | drop | unused |
| `deploy appstore snap` |  |  |  | no | drop | unused |
| `deploy bootstrap` |  |  |  | no | keep | recovery |
| `deploy changes` | 12 | 22 |  | no | keep |  |
| `deploy config` | 5 | 13 |  | no | keep |  |
| `deploy exec` |  | 2 |  | no | keep |  |
| `deploy fleet check` |  |  | Emacs | no | drop | only `machine` and `network` data are read elsewhere (its Emacs button goes too) |
| `deploy fleet deploy` |  |  | Emacs, Python | no | drop | only `machine` and `network` data are read elsewhere (its Emacs button goes too) |
| `deploy fleet destroy` |  |  | Emacs | no | drop | only `machine` and `network` data are read elsewhere (its Emacs button goes too) |
| `deploy fleet diff` |  |  | Emacs | no | drop | only `machine` and `network` data are read elsewhere (its Emacs button goes too) |
| `deploy fleet machine add` |  |  |  | no | keep | six machines are recorded; `reconcile` reads them |
| `deploy fleet machine list` |  |  | Emacs | no | keep | six machines are recorded; `reconcile` reads them |
| `deploy fleet machine remove` |  |  |  | no | keep | six machines are recorded; `reconcile` reads them |
| `deploy fleet machine update` |  |  |  | no | keep | six machines are recorded; `reconcile` reads them |
| `deploy fleet network create` |  |  |  | no | drop | only `machine` and `network` data are read elsewhere |
| `deploy fleet network info` |  |  |  | no | drop | only `machine` and `network` data are read elsewhere |
| `deploy fleet network list` |  |  |  | no | keep | six machines are recorded; `reconcile` reads them |
| `deploy fleet ssh` |  |  | Emacs | no | drop | only `machine` and `network` data are read elsewhere (its Emacs button goes too) |
| `deploy fleet status` |  |  | Emacs | no | drop | only `machine` and `network` data are read elsewhere (its Emacs button goes too) |
| `deploy fleet sweep` |  |  |  | no | drop | only `machine` and `network` data are read elsewhere |
| `deploy hardware-config` |  |  |  | no | keep | recovery |
| `deploy health-check` | 312 | 17 | Emacs, timer | no | keep |  |
| `deploy history` | 17 | 33 | Emacs | no | keep |  |
| `deploy hooks disable` |  |  |  | no | keep |  |
| `deploy hooks docs` |  |  |  | no | drop | unused |
| `deploy hooks enable` |  |  |  | no | keep |  |
| `deploy hooks list` | 2 | 2 |  | no | keep |  |
| `deploy hooks register` |  |  |  | no | keep |  |
| `deploy hooks remove` |  |  |  | no | keep |  |
| `deploy hooks show` |  |  |  | no | drop | unused |
| `deploy list` | 1 | 7 | Emacs | no | keep |  |
| `deploy migration history` |  |  |  | no | drop | unused |
| `deploy migration list` |  |  |  | no | drop | unused |
| `deploy migration mark-applied` |  | 1 |  | no | keep |  |
| `deploy migration show` |  |  |  | no | drop | unused |
| `deploy migration status` | 4 | 4 |  | no | keep |  |
| `deploy nix activate` |  |  |  | no | drop | unused |
| `deploy nix add-to-config` |  |  |  | no | drop | unused |
| `deploy nix build` |  |  |  | no | drop | unused |
| `deploy nix generate-flake` |  |  |  | no | drop | unused |
| `deploy nix health` |  |  |  | no | drop | unused |
| `deploy nix import` |  |  |  | no | drop | unused |
| `deploy nix install` |  |  |  | no | drop | unused |
| `deploy nix run` |  |  |  | no | drop | unused |
| `deploy nix transfer` |  |  |  | no | drop | unused |
| `deploy nixos-install` |  |  | Emacs | no | keep |  |
| `deploy notify add` |  |  |  | no | keep |  |
| `deploy notify list` |  |  |  | no | keep |  |
| `deploy notify remove` |  |  |  | no | keep |  |
| `deploy notify test` |  |  |  | no | keep |  |
| `deploy path` |  |  | script | no | keep |  |
| `deploy project` | 94 | 50 | script | no | keep |  |
| `deploy project-config` | 19 | 33 |  | no | keep |  |
| `deploy promote` | 11 | 15 | script | no | keep |  |
| `deploy releases` | 9 | 13 | script | no | keep |  |
| `deploy rollback` | 5 | 10 | Emacs, script | no | keep |  |
| `deploy run` | 19 | 53 | Emacs | no | keep |  |
| `deploy schedule` |  | 2 |  | no | keep |  |
| `deploy shell` |  |  |  | no | drop | unused |
| `deploy stats` |  |  | Emacs | no | drop | unused (its Emacs button goes too) |
| `deploy status` | 5 | 14 | Emacs | no | keep |  |
| `deploy targets add` | 2 | 6 |  | no | keep |  |
| `deploy targets list` | 6 | 9 |  | no | keep |  |
| `deploy targets ls` |  |  |  | no | drop | same as `deploy targets list` |
| `deploy targets remove` |  |  |  | no | keep |  |
| `deploy targets rm` |  |  |  | no | drop | same as `deploy targets remove` |
| `deploy targets show` | 2 | 4 |  | no | keep |  |
| `deploy targets update` |  |  |  | no | keep |  |
| `deploy trigger add` |  |  |  | no | keep |  |
| `deploy trigger enable` | 3 | 4 |  | no | keep |  |
| `deploy trigger list` | 4 | 4 | Emacs | no | keep |  |
| `deploy trigger remove` |  |  |  | no | keep |  |
| `dev` |  | 5 | script | no | keep |  |
| `device outbox apply` |  |  | script | no | drop | unused; only a phone script calls it |
| `device outbox discard` |  |  |  | no | drop | unused; only a phone script calls it |
| `device outbox list` |  |  |  | no | drop | unused; only a phone script calls it |
| `device outbox show` |  |  |  | no | drop | unused; only a phone script calls it |
| `device outbox submit` |  |  | script | no | drop | unused; only a phone script calls it |
| `doctor entities` | 561 | 793 |  | no | keep |  |
| `doctor history` | 73 | 60 |  | yes | keep |  |
| `domain dns apply` |  |  |  | no | drop | unused |
| `domain dns configure` |  |  |  | no | drop | unused |
| `domain dns list` |  |  |  | no | drop | unused |
| `domain dns ls` |  |  |  | no | drop | unused |
| `domain dns verify` |  |  |  | no | drop | unused |
| `domain list` | 1 | 2 | Emacs | no | keep |  |
| `domain ls` |  |  |  | no | drop | same as `domain list` |
| `domain provider add` |  |  |  | no | drop | unused |
| `domain provider list` |  |  |  | no | drop | unused |
| `domain provider ls` |  |  |  | no | drop | unused |
| `domain register` |  |  |  | no | keep |  |
| `domain remove` |  |  |  | no | keep |  |
| `domain rm` |  |  |  | no | drop | same as `domain remove` |
| `domain update` |  |  |  | no | drop | unused |
| `edit` | 251 | 449 | Emacs | no | keep |  |
| `entity dead-imports` | 7 |  |  | yes | keep |  |
| `entity explore` | 10 | 5 |  | yes | keep |  |
| `entity forget` |  | 2 |  | no | keep |  |
| `entity observations` | 9 |  |  | yes | keep |  |
| `entity observations-gc` |  |  |  | no | keep |  |
| `entity paths` | 25 |  |  | yes | keep |  |
| `entity prune-orphans` | 20 | 36 |  | no | keep |  |
| `entity search` | 21 | 8 |  | yes | keep |  |
| `entity stats` | 43 | 3 |  | yes | keep |  |
| `entity trace` | 14 |  |  | yes | keep |  |
| `env detect` |  |  |  | no | drop | unused |
| `env direnv` |  |  | script | no | drop | same as `env direnv generate`; unused |
| `env direnv diff` |  |  |  | no | drop | unused |
| `env direnv gen` |  |  |  | no | drop | unused |
| `env direnv generate` |  |  |  | no | drop | unused |
| `env enter` |  |  |  | no | drop | unused |
| `env generate` |  |  |  | no | drop | unused |
| `env key add` |  | 3 |  | no | keep |  |
| `env key disable` |  | 1 |  | no | keep | recovery |
| `env key enable` |  |  |  | no | keep | recovery |
| `env key info` |  |  |  | no | keep |  |
| `env key list` |  | 1 |  | no | keep |  |
| `env key revoke` |  |  |  | no | keep | recovery |
| `env key setup-yubikey` |  |  |  | no | keep | recovery |
| `env key show-revoked` |  |  |  | no | keep | recovery |
| `env key test` |  | 6 |  | no | keep |  |
| `env list` | 3 | 14 |  | no | keep |  |
| `env ls` | 1 |  |  | no | keep | same as `env list` |
| `env new` |  |  |  | no | drop | unused |
| `env secret delete` |  |  |  | no | keep |  |
| `env secret export` | 65 | 15 | script | no | keep |  |
| `env secret get` | 858 | 124 | script | no | keep |  |
| `env secret list` | 12 | 5 | Emacs | no | keep |  |
| `env secret set` |  | 5 |  | no | keep |  |
| `env secret share-key` |  |  |  | no | drop | unused |
| `env var edit` |  |  |  | no | drop | unused |
| `env var export` | 61 | 47 |  | no | keep |  |
| `env var get` | 33531 | 334 | script | no | keep | nearly all of it two cron jobs, every minute |
| `env var list` | 25 | 21 |  | no | keep |  |
| `env var ls` |  |  |  | no | drop | same as `env var list` |
| `env var set` | 15 | 13 |  | no | keep |  |
| `env var tag add` |  |  |  | no | drop | no project has a tag |
| `env var tag list` |  |  |  | no | drop | no project has a tag |
| `env var tag ls` |  |  |  | no | drop | no project has a tag |
| `env var tag remove` |  |  |  | no | drop | no project has a tag |
| `env var unset` | 16 | 1 |  | no | keep |  |
| `file cat` | 17261 | 3715 |  | yes | keep |  |
| `file checkout` | 35 | 18 |  | no | keep |  |
| `file edit` |  |  |  | no | drop | unused |
| `file ls` | 796 | 1050 |  | yes | keep |  |
| `file mark` |  |  |  | Postgres only | keep |  |
| `file retype` | 382 | 1 |  | yes; `--apply` Postgres only | keep |  |
| `file rm` | 110 | 27 |  | Postgres only | keep |  |
| `file set` | 804 | 522 | Python | Postgres only | keep |  |
| `file show` | 20 | 36 | Emacs | no | keep |  |
| `file where` | 150 | 34 |  | yes | keep |  |
| `graph build-deps` |  | 1 | Emacs | no | keep |  |
| `graph callers` | 1 | 1 | Emacs | no | keep |  |
| `graph deps` |  |  | Emacs | no | drop | `who-uses` answers the same question (its Emacs button goes too) |
| `graph importers` |  |  | Emacs | no | drop | `who-uses` answers the same question (its Emacs button goes too) |
| `graph overview` |  |  | Emacs | no | drop | `who-uses` answers the same question (its Emacs button goes too) |
| `graph search` | 8 | 11 | Emacs | no | keep |  |
| `graph who-uses` | 351 | 498 | Emacs | part | keep | does not store the question (PLAN 2.5) |
| `gui` |  | 5 | service | no | keep | the web console; 2.6 |
| `handoff ack` | 2 | 7 |  | no | keep |  |
| `handoff list` | 17 | 29 |  | no | keep |  |
| `handoff pop` |  |  |  | no | drop | unused |
| `handoff send` | 1 | 4 |  | no | keep |  |
| `handoff show` | 5 | 6 |  | no | keep |  |
| `hygiene diff` |  |  |  | no | drop | unused |
| `hygiene history` |  |  |  | no | drop | unused |
| `hygiene snapshot` |  |  |  | no | drop | unused |
| `impact` | 28 | 33 |  | no | keep |  |
| `ingest` | 393 | 111 | timer | no | keep |  |
| `inspect` | 3 | 5 |  | no | keep |  |
| `intent apply` |  |  |  | Postgres only | keep |  |
| `intent cancel` |  |  |  | Postgres only | keep |  |
| `intent create` |  |  |  | Postgres only | keep |  |
| `intent list` | 69 | 1 |  | yes | keep |  |
| `intent show` | 45 |  |  | yes | keep |  |
| `merge from-git` |  |  |  | no | drop | unused |
| `nix cache prepare` |  |  |  | no | drop | unused |
| `nix cache stats` |  |  |  | no | drop | unused |
| `nix closure` |  |  |  | no | drop | unused |
| `nix gc-roots` |  |  |  | no | drop | unused |
| `nix generations` |  |  |  | no | drop | unused |
| `nix mark-invalid` |  |  |  | no | drop | unused |
| `nix scan` | 1 | 2 |  | no | keep |  |
| `nix stats` |  |  |  | no | drop | unused |
| `nix who-uses` |  |  |  | no | drop | unused |
| `nixos add-package` |  |  | Emacs | no | keep |  |
| `nixos config get` |  |  |  | no | drop | same as `nixos config-get` |
| `nixos config list` | 2 | 2 |  | no | keep | same as `nixos config-list` |
| `nixos config set` |  |  |  | no | drop | same as `nixos config-set` |
| `nixos config update-input` |  |  |  | no | drop | same as `nixos update-input` |
| `nixos config-get` |  | 1 | Emacs, script | no | keep |  |
| `nixos config-list` |  |  | Emacs | no | keep |  |
| `nixos config-set` |  |  | Emacs | no | keep |  |
| `nixos detect` |  |  |  | no | drop | unused |
| `nixos doctor` |  |  | Emacs | no | keep |  |
| `nixos dotfiles add` |  |  |  | no | drop | same as `nixos dotfiles-add` |
| `nixos dotfiles apply` |  |  |  | no | drop | same as `nixos dotfiles-apply` |
| `nixos dotfiles list` |  |  |  | no | drop | same as `nixos dotfiles-list` |
| `nixos dotfiles remove` |  |  |  | no | drop | same as `nixos dotfiles-remove` |
| `nixos dotfiles-add` |  |  | Emacs, GUI | no | keep |  |
| `nixos dotfiles-apply` |  |  | Emacs, GUI | no | keep |  |
| `nixos dotfiles-list` |  |  | Emacs | no | keep |  |
| `nixos dotfiles-remove` |  |  | Emacs, GUI | no | keep |  |
| `nixos edit-template` |  | 1 | Emacs | no | keep |  |
| `nixos export` |  |  |  | no | drop | unused |
| `nixos generate` |  |  | Emacs, Python | no | keep |  |
| `nixos generate-all` | 1 | 2 | Emacs, GUI, Python | no | keep |  |
| `nixos home-rebuild` | 4 | 4 | Emacs, Python | no | keep |  |
| `nixos host activate` |  |  |  | no | keep |  |
| `nixos host clone` |  |  | Emacs, GUI | no | keep |  |
| `nixos host import` |  |  |  | no | drop | unused |
| `nixos host list` | 1 | 2 |  | no | keep |  |
| `nixos host set` |  |  |  | no | keep |  |
| `nixos host show` |  |  |  | no | keep |  |
| `nixos import-config` |  |  |  | no | drop | unused |
| `nixos init-config` |  |  |  | no | drop | unused |
| `nixos list-packages` | 2 | 2 | Emacs | no | keep |  |
| `nixos packages add` |  |  |  | no | drop | same as `nixos add-package` |
| `nixos packages list` |  |  |  | no | drop | same as `nixos list-packages` |
| `nixos packages remove` |  |  |  | no | drop | same as `nixos remove-package` |
| `nixos rebuild` | 4 | 8 | Emacs | no | keep |  |
| `nixos remove-package` |  |  | Emacs | no | keep |  |
| `nixos set-type` |  |  | Emacs, GUI | no | keep |  |
| `nixos status` | 2 | 2 | Emacs | no | keep |  |
| `nixos system history` |  |  |  | no | drop | same as `nixos system-history` |
| `nixos system home-rebuild` |  |  |  | no | drop | same as `nixos home-rebuild` |
| `nixos system rebuild` | 2 | 3 |  | no | keep | same as `nixos rebuild` |
| `nixos system rollback` |  |  |  | no | drop | same as `nixos system-rollback` |
| `nixos system status` |  |  |  | no | drop | same as `nixos system-status` |
| `nixos system switch` |  | 1 |  | no | keep | same as `nixos system-switch` |
| `nixos system test` |  |  |  | no | drop | same as `nixos system-test` |
| `nixos system-history` |  |  | Emacs | no | keep |  |
| `nixos system-rebuild` |  |  |  | no | drop | same as `nixos rebuild` |
| `nixos system-rollback` |  |  |  | no | keep | recovery |
| `nixos system-status` | 3 | 2 | Emacs | no | keep |  |
| `nixos system-switch` | 35 | 73 | Emacs | no | keep |  |
| `nixos system-test` |  | 1 |  | no | keep |  |
| `nixos update-input` | 2 | 2 | Python | no | keep |  |
| `project checkout` | 220 | 15 | Emacs, script | no | keep |  |
| `project checkout-diff` | 50 | 41 | script | no | keep |  |
| `project checkout-list` |  | 6 |  | no | keep |  |
| `project checkout-pull` | 1 | 5 |  | no | keep |  |
| `project checkout-status` |  | 1 |  | no | keep |  |
| `project commit` | 4 | 5 |  | Postgres only, part | keep | same as `commit`, plus options `commit` lacks |
| `project create` |  | 5 |  | no | keep |  |
| `project generate-envrc` |  |  |  | no | drop | unused |
| `project import` | 9 | 10 | Emacs, GUI, Python | no | keep |  |
| `project init` |  |  |  | no | keep |  |
| `project list` | 1079 | 32 | Emacs | yes | keep |  |
| `project ls` |  |  |  | no | drop | same as `project list` |
| `project rm` | 15 | 13 |  | no | keep |  |
| `project set-category` |  | 1 |  | no | keep |  |
| `project set-path` | 1 | 2 |  | no | keep |  |
| `project show` | 107 | 33 |  | yes | keep |  |
| `project sync` | 1 | 2 | Emacs, GUI | no | keep |  |
| `project validate` |  |  |  | no | drop | unused |
| `provenance callees` |  |  |  | no | drop | unused |
| `provenance callers` |  |  |  | no | drop | unused |
| `provenance commit` |  |  |  | no | drop | unused |
| `provenance deployment` |  |  |  | no | drop | unused |
| `provenance intent` |  | 1 |  | no | keep |  |
| `provenance machine` | 2 | 5 |  | no | keep |  |
| `provenance report` |  |  |  | no | drop | unused |
| `publish build` |  |  |  | no | drop | unused |
| `publish mirror-add` | 2 | 3 |  | no | keep |  |
| `publish mirror-list` | 21 | 50 |  | no | keep |  |
| `publish mirror-remove` | 1 | 1 |  | no | keep |  |
| `publish run` | 261 | 402 | Emacs, script | no | keep |  |
| `push` |  | 3 |  | no | keep |  |
| `reconcile accept` |  |  |  | no | keep |  |
| `reconcile claim` |  |  |  | no | keep |  |
| `reconcile history` | 1 | 1 |  | no | keep |  |
| `reconcile item` |  |  |  | no | keep |  |
| `reconcile list` | 3 | 4 |  | no | keep |  |
| `reconcile machine` | 22 | 3 | timer | no | keep |  |
| `reconcile note` |  | 2 |  | no | keep |  |
| `reconcile open` |  |  |  | no | keep |  |
| `reconcile schedule` |  |  |  | no | drop | unused |
| `reconcile settle` |  |  |  | no | keep |  |
| `reconcile show` |  | 2 |  | no | keep |  |
| `reload` | 8 | 12 |  | no | keep |  |
| `report confirm` |  |  |  | no | drop | unused |
| `report link` |  | 4 |  | no | keep |  |
| `report links` |  | 2 |  | no | keep |  |
| `report reject` |  |  |  | no | drop | unused |
| `reports edit` | 12 | 26 |  | no | keep |  |
| `reports list` | 8 | 18 |  | no | keep |  |
| `reports new` | 6 | 17 |  | no | keep |  |
| `reports regenerate-index` |  |  |  | no | drop | same as `reports reindex` |
| `reports reindex` | 1 | 3 |  | no | keep |  |
| `reports view` | 6 | 9 |  | no | keep |  |
| `search content` | 112 | 135 |  | part | keep | no `-i`, no `--no-fts` |
| `search files` | 100 | 3 |  | yes | keep |  |
| `search query` |  |  | Emacs | no | drop | unused (its Emacs button goes too) |
| `search reindex` |  |  |  | no | keep | recovery |
| `source revisions` | 69 | 37 |  | yes | keep |  |
| `source snapshot` | 1031 | 371 |  | yes | keep |  |
| `status` | 5 | 13 |  | no | keep |  |
| `storage backup cloud cleanup` |  |  |  | no | drop | `storage backup gcs` does this |
| `storage backup cloud init` |  |  |  | no | drop | `storage backup gcs` does this |
| `storage backup cloud providers` | 1 | 1 |  | no | drop | `storage backup gcs` does this |
| `storage backup cloud pull` |  |  |  | no | keep | recovery |
| `storage backup cloud push` |  |  |  | no | drop | `storage backup gcs` does this |
| `storage backup cloud status` |  | 1 |  | no | keep |  |
| `storage backup cloud test` | 1 | 1 |  | no | keep |  |
| `storage backup gcs` | 16 | 1 | Emacs, GUI, timer | no | keep |  |
| `storage backup local` | 1 | 1 | Emacs, GUI | no | keep |  |
| `storage backup prune` | 68 | 137 |  | no | keep |  |
| `storage backup prune-sidecars` | 28 | 69 |  | no | keep |  |
| `storage backup restore` |  |  |  | no | keep | recovery |
| `storage blob deletions` |  |  |  | no | drop | unused |
| `storage blob gc` |  |  |  | no | keep | recovery |
| `storage blob list` |  |  |  | no | drop | unused |
| `storage blob migrate` |  |  |  | no | drop | unused |
| `storage blob status` |  | 1 |  | no | keep |  |
| `storage blob verify` |  | 1 |  | no | keep |  |
| `storage cathedral export` |  |  |  | no | drop | unused |
| `storage cathedral import` |  |  |  | no | drop | unused |
| `storage cathedral inspect` |  |  |  | no | drop | unused |
| `storage cathedral verify` |  |  |  | no | drop | unused |
| `summary` | 144 | 74 |  | yes | keep |  |
| `sync init` |  |  |  | no | drop | the shared Postgres replaces it |
| `sync network connect` |  |  |  | no | drop | the shared Postgres replaces it |
| `sync network setup` |  |  |  | no | drop | the shared Postgres replaces it |
| `sync network status` |  |  |  | no | drop | the shared Postgres replaces it |
| `sync network sync-all` |  |  |  | no | drop | the shared Postgres replaces it |
| `sync pull` |  |  |  | no | drop | the shared Postgres replaces it |
| `sync push` |  |  | Emacs | no | drop | the shared Postgres replaces it (its Emacs button goes too) |
| `sync serve` |  |  |  | no | drop | the shared Postgres replaces it |
| `sync status` | 1 |  | Emacs | no | drop | the shared Postgres replaces it (its Emacs button goes too) |
| `sync sync` |  |  |  | no | drop | the shared Postgres replaces it |
| `test` | 14 | 27 |  | no | keep |  |
| `tool list` |  |  |  | no | drop | unused |
| `tool stats` |  |  |  | no | drop | unused |
| `tutorial advanced` | 1 | 1 |  | no | drop | documentation |
| `tutorial basics` | 1 | 3 |  | no | drop | documentation |
| `tutorial checkout` |  |  |  | no | drop | documentation |
| `tutorial deployment` |  |  |  | no | drop | documentation |
| `tutorial list` | 1 | 5 |  | no | drop | documentation |
| `tutorial mcp` |  |  |  | no | drop | documentation |
| `tutorial quickstart` |  | 1 |  | no | drop | documentation |
| `tutorial run` |  | 2 |  | no | drop | documentation |
| `validate` |  |  |  | no | drop | needs SWI-Prolog; only this and two GUI pages do; unused |
| `var edit` |  |  |  | no | drop | unused |
| `var export` | 168 | 295 | Emacs, GUI, script | no | keep | same as `env var export` |
| `var get` | 3 | 14 | Emacs, script | no | keep | same as `env var get` |
| `var list` | 44 | 45 | Emacs | no | keep | same as `env var list` |
| `var ls` |  |  |  | no | drop | same as `var list` |
| `var set` | 85 | 2 | Emacs, script | no | keep | same as `env var set` |
| `var tag add` |  |  | Emacs | no | drop | no project has a tag (its Emacs button goes too) |
| `var tag list` |  |  | Emacs | no | drop | no project has a tag (its Emacs button goes too) |
| `var tag ls` |  |  |  | no | drop | no project has a tag |
| `var tag remove` |  |  | Emacs | no | drop | no project has a tag (its Emacs button goes too) |
| `var unset` |  |  | Emacs | no | keep | same as `env var unset` |
| `vcs add` | 112 | 197 | Emacs, GUI, MCP | no | keep |  |
| `vcs branch` | 13 | 6 | Emacs | part | keep | lists only; creating and `--delete` missing |
| `vcs commit` | 211 | 391 | Emacs, GUI, MCP | Postgres only, part | keep | as `vcs commit-staged`: no tree scan, `--amend`, `--force` or `--allow-conflicts` |
| `vcs diff` | 561 | 67 | Emacs | yes | keep |  |
| `vcs discard` |  | 1 | Emacs | no | keep |  |
| `vcs export` | 2 | 4 | Emacs | no | keep |  |
| `vcs import-history` | 7 | 13 |  | no | keep |  |
| `vcs log` | 796 | 848 | Emacs, script | part | keep | no `--json` |
| `vcs merge` |  | 2 | Emacs | no | keep | stage 3 needs merging |
| `vcs merge-abandon` |  |  |  | no | keep | stage 3 needs merging |
| `vcs merge-list` |  |  |  | no | keep | stage 3 needs merging |
| `vcs merge-note` |  |  |  | no | keep | stage 3 needs merging |
| `vcs merge-show` |  |  |  | no | keep | stage 3 needs merging |
| `vcs reset` | 1 | 14 | Emacs, GUI | no | keep |  |
| `vcs session current` | 50 | 73 |  | no | keep |  |
| `vcs session end` | 330 | 272 | Emacs | no | keep |  |
| `vcs session gc` | 1 | 2 |  | no | keep |  |
| `vcs session list` | 229 | 295 |  | no | keep |  |
| `vcs session prune` |  |  |  | no | drop | unused |
| `vcs session reconcile` | 199 | 86 |  | no | keep |  |
| `vcs session show` | 260 | 87 |  | no | keep |  |
| `vcs session start` | 135 | 289 | Emacs | no | keep |  |
| `vcs show` | 90 | 95 | Emacs | yes | keep |  |
| `vcs status` | 536 | 929 | Emacs, GUI, MCP | part | keep | does not store its scan (PLAN 2.2) |
| `vcs switch` |  |  | Emacs | no | keep |  |
| `verify` | 1 | 11 |  | no | keep |  |
| `why` | 16 | 17 |  | no | keep |  |
<!-- table: end -->
