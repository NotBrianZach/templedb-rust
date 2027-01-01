# One shared history, and machines that work offline

Design, 2026-12-31, agreed by the user the same day. It fills in stage 3 of [PLAN.md](PLAN.md).
**Nothing here is built or tested.**

## In short

- Every machine has a complete local SQLite database. Ordinary commands use that one.
  Sections 13–14 propose explicit fleet operations after cutover.
- Each change to something shared also writes one **entry** to an outbox, in the same transaction.
- The hub is a small Postgres database: a numbered **log** of entries, the file contents, and the
  heads of the branches. It puts the entries of all machines in one order.
- Each machine sends its outbox, then reads the log from where it left off and applies what is new.
- The hub never merges. The machine whose commit arrives second does, where a person is.

## 1. The hub holds the log, not a copy of all tables

| Table on the hub | Holds |
|---|---|
| `machine` | name, database role, last position applied, format version, last seen |
| `blob` | sha256, bytes (compressed), size |
| `entry` | position, entry id, machine, number on that machine, kind, format version, payload |
| `head` | project, branch, commit |
| `setting` | kind, key, version, the entry that set it |
| `lease` | name, machine, expiry, a number that only goes up |
| `hub` | epoch, next position |

The other way is to keep all 150 or so tables in Postgres and run every command against either database.
This is smaller and safer:

- Everyday commands must work offline, so each needs SQLite whatever we choose. With the log, none
  needs Postgres as well. **Stage 2 can stop porting and testing commands on Postgres.**
- A table can change without the hub changing.
- Speed comes from the local file. No read waits for a network.

The hub exposes no general SQL over every machine's state. Section 13 adds a bounded fleet view.
The hub machine runs templedb like any other, so
the same question can be asked of its local database.

## 2. What is shared

Every table is in exactly one of four groups, listed in section 12. A check is to fail when a table is
in none, so that a new one has to be thought about.

- **Facts.** Written once and never changed: commits, file contents, tags, releases, deployments.
  They cannot conflict. Both sides are kept.
- **Settings.** One current value under a name: project settings, variables, secrets, configuration,
  scheduled tasks. They can conflict (section 5).
- **Local.** About this machine: sessions, checkouts, staging, agent runs, caches, logs.
- **Derived.** Rebuilt from the others: graph indexes, search indexes, code analysis.
  Preserve unique evidence as facts before treating an edge as rebuildable (§13).

Two things follow that differ from today:

- **Content that is not committed stays on its machine.** `file set` without a commit is seen by
  every session on that machine and by no other. It is how git behaves, and it keeps half-done work out
  of other machines' builds. Today 1,013 of 10,586 contents are in no commit. `vcs status` should say
  how many commits wait to be sent.
- Some rows sit in a shared table and are about one machine: `email.login_refused`,
  `admin.db.check.last_pin_probe`, `nixos.last_generated_*` in `system_config`. They move to a local
  table first, or one machine's mail failure would silence the others.

## 3. Names instead of row ids

An integer id is never sent. An entry names things like this:

| Thing | Name |
|---|---|
| content | sha256 |
| commit | commit id |
| project | a uid given once, with the slug as a setting, so that a rename is not a new project |
| file | project and path |
| branch | project and branch name |
| setting, variable, secret | kind, scope, name, host |
| report | project and slug |
| handoff note, deployment, generation, claim, merge | a new `uid` column (UUIDv7) |

Each machine keeps its own integers, and commands go on accepting them there. Text that travels, such as
the body of a handoff note, must use the uid or hash.

**The commit id has to change.** It is the first 16 characters of a sha256 over the message, the time and
the project's slug or *its row id*. It covers neither the files nor the parents. So it does not show
that a commit arrived whole, and the row id differs between machines. New commits get a sha256 over
project uid, parents, sorted paths with their content hashes, author, message, time and machine, and
are still shown as 16 characters. Commits made before the cutover keep the id they have.

A commit that was sent cannot be amended. `vcs commit --amend` refuses, and says so.

## 4. Sending and receiving

An entry is written in the same SQLite transaction as the change it describes, so neither exists alone.

```
entry id      UUIDv7, made by the machine
number        1, 2, 3 ... on this machine, no gaps
kind          commit, head, setting, setting-deleted, fact, purge ...
format        version of the payload
payload       JSON, by name only. Contents by sha256, sent separately
```

**Sending,** in the order of `number`:

1. Ask the hub which contents it lacks and send those.
2. Send entries in batches. In one transaction the hub checks that `number` is the next for this
   machine, that the contents are there, takes the next positions and stores them. An entry id it has already is
   answered with the position it got. So a reply lost on the way is sent again without harm.
3. The machine records the positions.

The next position is a row in `hub` that the transaction locks. It is **not** a Postgres sequence: with a
sequence, entry 8 can become visible before entry 7, and a machine that read up to 8 would never see 7.
This makes senders take turns, which costs nothing at some 230 commits a week.

**Receiving:** read entries after the last applied position, fetch missing contents, check each
against its sha256, apply in order, and store the new position in the same transaction. A machine's own entries
come back too. It skips their effect and takes their order.

**When.** A shared write starts a detached sender and does not wait for it. A timer runs the same thing every
minute, and `edit` starts a receive. Ordinary local commands never wait for the hub.

**Versions.** Machines are not upgraded together. A machine that meets a format newer than it knows
stops receiving, goes on working and queueing, and says it needs an update. It never skips an entry.

## 5. When two machines change the same thing

**Commits.** Storing a commit always succeeds. Moving the branch is a separate entry, `head`, naming the old
and new commit. The hub moves it only if the branch is still at the old one. Otherwise:

1. The commit is on the hub, under `<branch>@<machine>`, so it is already safe there.
2. The machine receives the newer commits and merges them with its own, using the three-way merge
   `vcs merge` has.
3. No overlap: it makes a merge commit with both parents and sends it. No commit is rewritten.
4. Overlap: it stops. `vcs status`, `summary` and the Emacs buffer name the files. Work and commits go on
   locally, and that branch is not published until a person, or an agent asked to, has merged it.

Two machines merging at once: the first to arrive wins, and the second merges again. Uncommitted work in a file
that a merge would change also stops it. A checkout is never rewritten under somebody.

A clean merge can still be wrong, as in git: one side renames a function and the other adds a call to it. So
an automatic merge is marked as one, and `publish run` names any since the last publish.

**Settings.** Each has a version on the hub, and an entry names the version it was made from. Same version:
applied. Same value already: nothing to do. Otherwise **the hub's value stays and the late one is kept**
in a local `conflict` table and shown until a person picks. The later clock does not win: that would
overwrite silently, and clocks differ. A deletion is a version too, so a machine that was away does not bring a
value back.

**Two projects made with one slug** while apart: the second to arrive is not accepted until renamed. The
machine's other projects are sent as usual.

**Things only one machine may do:**

- Scheduled tasks get a `runs_on` machine. Two machines that cannot see each other cannot share a claim, so
  the owner is fixed in advance. Without one, a task runs on no machine.
- Mail is sent by the machine whose run wrote it.
- Publishing and deploying take a `lease` on the hub, and need the local branch to be at the hub's head with
  nothing waiting. The lease's number goes along, so a machine that slept through its expiry is refused
  when it records the result. It cannot be stopped from having pushed.

## 6. Secrets

- Secrets are sent as they are stored: encrypted with age. The hub holds no private key and can read none.
- Every machine has its own age key. A secret is encrypted to each machine that should have it, so a new machine
  sees names only until a machine that has the key encrypts to it. That is done on purpose, by a command.
- Removing a machine: drop its database role and encrypt again without its key. It may still have the old
  values, so **the values themselves have to be changed.** The command lists which.
- A conflict shows names and times, never values.
- Variables marked secret must be encrypted before the first sync. Today one row in
  `environment_variables` is marked secret and is plain text. It is a public key, so the mark is what is wrong.

**Something secret that was committed** is removed with a `purge` entry, which deletes that content on the hub and
on each machine as it receives it. Backups and a machine that stays away keep it, so the value is changed as well.

## 7. A new machine

1. A person creates its role on the hub and adds it to the private network.
2. It reads a snapshot: the shared tables by name, as of one position, and all contents in any commit. Measured
   2026-12-31: 9,573 contents, 767 MB, about 310 MB compressed.
3. It applies the log from that position, and rebuilds the derived tables.
4. Secrets are encrypted to its key from another machine.

It can be interrupted: contents already there are not fetched again. It has full history, because offline
`vcs log`, `vcs diff` and search need it. Fetching old contents only when asked for can come later.

The log is kept 180 days. A machine away for longer sends its outbox first, and then takes a new snapshot. Its
local tables stay.

## 8. Losing the hub

A hub restored from a backup has forgotten the newest entries, while the machines have gone past that position.
Undetected, new entries would reuse those positions and be missed.

So a restore sets a new random `epoch`. A machine that sees one it does not know stops receiving and offers every
entry it has after the restored position, **its own and those it received.** They go back in their old order,
and the entry ids remove duplicates. An entry is lost only if no machine but the hub had it, and the sender always has.

For this, each machine keeps entries, sent and received, for 30 days and at least until they are in a hub backup.

## 9. Access

- Reached over the private network only. One Postgres role for each machine.
- The base protocol lets a role run the functions `offer`, `send`, `receive`, `snapshot` and `lease`, and read no table directly.
  `send` takes the machine from the login and not from the payload. So no machine can write as another or alter
  an old entry.
- Every machine with a role can read all shared data. There is no finer division, and every
  machine gets every project.

## 10. What can go wrong

| Case | What happens |
|---|---|
| Hub away for a week | Work, commit, queue. No publish, no deploy |
| Power lost between the write and the outbox | Cannot happen: one transaction |
| Reply lost after the hub stored a batch | Sent again, recognised by entry id |
| Machine restored from an old backup | Its next number is one the hub has. It refuses; the machine receives its own entries back first |
| Same database copied to two machines | The second sends a number already used for a different entry. Refused and named |
| Contents damaged on the way or on disk | sha256 does not match. Not applied, fetched again |
| Applying an entry fails on one machine | Receiving stops there and is shown. Never skipped |
| Laptop lost | Drop its role, encrypt again, change the secrets it had |

`doctor` gets these checks: entries waiting and the age of the oldest; the last position against the hub's;
branches that stopped; settings in conflict; and, daily, a hash over the shared tables that must equal
that of the other machines at the same position.

## 11. Order of work

Each can be tested alone. 1 to 4 need no hub and can be done beside stage 2.

1. `uid` columns, the new commit id, and local rows moved out of shared tables. Additive, so Python still
   runs on the same file.
2. Record the table groups as data and check that every table belongs to one group.
   Audit unique evidence on copies (§13).
3. Writing entries, in every shared write of the port. **Replay test:** apply the entries to an empty database;
   its shared tables must equal the original's.
4. Merging a diverged branch locally.
5. The hub's tables and functions. Sending and receiving, on a scratch Postgres.
6. **A random test:** three machines, random commits, settings, cuts in the connection, lost replies and kills at
   any step. At the end all are equal, and every change is either present or shown as a conflict.
7. Snapshot, epoch and lease. Restoring a hub from a backup is part of the random test.
8. The rehearsal of PLAN.md, with two real machines on copies.

**Cutover.** The one live database becomes position 0. Before that, any other machine with a templedb database
is asked what commits the live one lacks; those are brought in first, and not overwritten.

**The way back.** The local database stays SQLite with today's tables, and the additions are ignored by Python.
So the way back is to install Python again on one machine, with the sender off. Nothing is converted. This
holds only while changes are additive, so no table is dropped until Python is given up for good.

**What goes:** the cr-sqlite extension, its triggers, and the `sync_*` tables. They carry no file contents, and
merge each column by the last write, which is what section 5 rules out.

## 12. The tables

**Facts:** `acknowledged_authority_flips`, `blob_deletions`, `claim_antecedents`, `claim_applicability`,
`claim_contradictions`, `claim_evidence`, `claim_justifications`, `claims`, `content_blobs` (those in a commit),
`deployment_history`, `deployment_rollbacks`, `edge_function_deployments`, `encryption_key_audit`, `handoff_notes`,
`nix_generations`, `prompt_usage_log`, `reconciliation_items`, `reconciliations`, `releases`, `report_implementations`,
`system_deployments`, `test_run_identity`, `test_runs`, `vcs_commit_metadata`, `vcs_commit_parents`, `vcs_commit_tags`,
`vcs_commits`, `vcs_file_change_metadata`, `vcs_file_states`, `vcs_merge_files`, `vcs_merges`, `vcs_tags`,
`verification_inputs`

`handoff_notes` has two changing columns, read and acknowledged. Each becomes a fact of its own, and the first one counts.
A claim is changed by adding evidence against it, which is a fact as well.

**Settings:** `agent_providers`, `agent_tasks` (not its `last_*`, `next_run_at`, `claimed_*` and counts), `config_hosts`,
`config_node_owners`, `config_nodes`, `config_roots`, `deployment_notifications`, `deployment_scripts`,
`deployment_targets`, `deployment_triggers`, `dns_records`, `encryption_keys`, `env_vars`, `environment_variables`,
`file_metadata`, `fleet_local_services`, `fleet_machines`, `fleet_networks`, `nix_configs`, `nix_environments`,
`nixos_managed_packages`, `project_domains`, `project_env_vars`, `project_files` (purpose, owner and description; the rest follows from commits), `project_prompts`,
`project_secret_blobs`, `project_tags`, `project_test_deps`, `project_tests`, `projects` (not `active_branch_id`),
`prompt_templates`, `reports`, `secret_blobs`, `secret_key_assignments`, `system_config`, `tags`, `vcs_branches`

`config_nodes` is a tree linked by row ids and ordered by number. It needs a uid for each node, and a
conflict is per node.

**Local:** `agent_events`, `agent_finding_promotions`, `agent_messages`, `agent_notifications`, `agent_pending_asks`,
`agent_pending_events`, `agent_runs`, `agent_session_notes`, `agent_session_sections`, `agent_sessions`, `agent_user_edits`,
`agent_work_log`, `archive_sweeps`, `audit_log`, `backup_history`, `checkout_snapshots`, `checkouts`, `command_invocations`,
`commit_hash_migration_126`, `commit_hash_migration_137`, `commit_hash_migration_169`, `config_checkouts`, `config_links`,
`deploy_stage_runs`, `deployment_health_checks`, `deployment_snapshots`, `edit_intents`, `edit_sessions`, `editor_sessions`,
`file_contents`, `graph_query_log`, `hygiene_snapshots`, `ingestion_runs`, `invariant_checks`, `migration_history`,
`nix_env_sessions`, `nix_flake_validation_history`, `observations_archive`, `origination_events`, `reconcile_runs`,
`schema_version`, `tool_calls`, `unmaintained_columns_baseline`, `vcs_session_heads`, `vcs_sessions`, `vcs_working_state`

`file_contents` holds what this machine sees as current: the branch's head, and uncommitted changes on top.
Agent conversations stay where they took place. What should be read elsewhere goes in a handoff note, report or reviewed finding (§13).

**Derived:** `ast_builds`, `code_cluster_files`, `code_cluster_members`, `code_clusters`, `code_search_index`,
`code_symbol_dependencies`, `code_symbols`, `deployment_cache`, `deployment_cache_stats`, `entities`, `entity_deletions`,
`file_dependencies`, `file_types`, `impact_transitive_cache`, `nix_cache_entries`, `nix_closure_diffs`, `nix_closure_paths`,
`nix_closures`, `nix_eval_cache`, `nix_flake_metadata`, `nix_project_paths`, `nix_service_metadata`, `nix_store_paths`,
`nix_store_refs`, `relations`, `sync_cache`, and the `*_fts` tables

**Goes at the end:** `sync_entities`, `sync_environment_variables`, `sync_nixos_config`, `sync_projects`, `sync_relations`,
`sync_system_config`, `sync_vcs_branches`, `sync_vcs_commits`

## 13. Shared knowledge and the fleet graph (proposal)

A laptop should be able to explain why a deployment was rolled back even if the agent that
diagnosed it ran elsewhere. A transcript may contain credentials and unrelated conversations.
Share the reviewed explanation and supporting evidence. Leave the conversation on its machine.

| Scope | Inputs | Rebuild and access |
|---|---|---|
| Local | Working tree, local observations, shared facts | SQLite, default, offline |
| Shared | Durable claims, decisions, evidence and corrections | SQLite from snapshot and log, offline as of last receive plus pending local facts |
| Fleet | Accepted shared facts across machines | Read-only Postgres projection, explicit online query |

**Before cutover.** On copies, rebuild from declared sources and compare typed edges by stable
names. For every unexplained edge, record a durable source or retain the original locally
with its provenance. Report unresolved losses before retiring old tables. Review existing
agent promotions too. A local promotion does not imply permission to share. Keep private
evidence in machine backups. A hub restore cannot recover it.

**Promotion.** Preview the exact payload and its audience (every enrolled machine). Require
explicit approval. Exclude secrets, raw tool output, private paths and session identifiers.
Reuse the claim and evidence tables in §12. Give each assertion a UID, project UID, typed
subject, predicate and object, author, originating machine, observation time and evidence
references. Use stable names from §3. Include a reviewed summary and a durable reference
such as a commit and path or immutable report revision. A mutable report slug alone cannot
reproduce evidence. Mark unavailable evidence explicitly.

Write the approved facts and outbox entries atomically (§4). Retries keep the same IDs.
Two agents may disagree. Keep both assertions and link contradictions explicitly. Append
a correction or retraction naming the earlier UID. Default views show active assertions
with disputes marked. History explains who changed what and why. A retraction preserves
history. Use the purge process in §6 for sensitive content.

**Projection.** A hub worker consumes accepted entries in order and commits graph changes
and its cursor together. Index both directions by project, endpoint and predicate. Keep
the projector version, epoch and applied position. A version change, epoch change or gap
beyond retention triggers a rebuild from a consistent shared snapshot and subsequent
entries. Snapshots must include evidence, retractions and purge state. Suppress affected
results on purge until sanitized, including caches. Never write projected edges back to sync.

Expose a bounded, paginated `graph_query` function to authorized roles (§9). Return scope,
provenance, applied position and observed hub head. Pin pages to a projection version and
position or require a restart. Report lag. If offline or rebuilding, explain how to query
the local shared view. Never silently substitute it. Scheduling always reads authoritative
resource state directly.

**Test.** Promote a claim linking an experiment to a rollback offline. Replay twice on a
second machine without the session. Check the same evidence chain, add a contradictory
claim, retract the first, then rebuild after log expiry. Compare active and historical
shared edges at equal positions with no pending writes. Private observations must stay local.

## 14. Fleet jobs and resource reservations (proposal)

Fixed timers still use `runs_on` (§5). A separately submitted fleet job can run on any
eligible worker. Start with paired training on two GPUs on the same host. Use the same
mechanism for agent slots later. A job cannot also run through a local timer.

**Authority.** Postgres owns jobs, attempts and resource reservations. Keep these hub
tables outside SQLite replication. Register resources by machine and stable device UID.
Workers heartbeat availability using their own roles. Use hub time for expiry. Stale
workers are ineligible. Local supervisors must enforce exclusive access for managed jobs
and check actual device availability before starting.

1. An authorized submitter supplies a request UID, project, immutable revision, approved
   task type and resource requirements. A retry returns the existing job. Reject changed
   parameters under the same UID. An offline draft has no reservation.
2. A worker claims a queued job. In one transaction lock the job and eligible resource
   rows in stable order, recheck eligibility and reserve the whole set or none. Return
   an attempt UID, expiry and fencing token (hub epoch plus increasing lease number).
   A lost reply can be retried with the same claim UID to recover the same attempt.
3. The supervisor records the attempt locally before launch. Reconcile an existing attempt
   before retrying launch. Renew only while the owner, token and unexpired lease match.
   Buffer detailed metrics locally. The dashboard shows the last heartbeat and stale state.
4. Finish once under the current token. Atomically record the outcome, release resources
   and append a shared run summary through the ordered log (§4). Include the job, attempt,
   revision, inputs and artifact references. Deduplicate completion retries. Keep raw
   logs local. Review findings separately under §13.

**Failure.** On lost renewal, stop managed work before the conservative local deadline.
A sleeping or partitioned worker may still be running. Expiry, cancellation or a restored
hub puts uncertain attempts and resources in quarantine. Reject stale tokens. Require
the supervisor to confirm termination or an operator to reconcile before reuse or retry.
After restore invalidate old leases and reconcile all workers, including attempts missing
from the backup. External effects need target-side fencing or idempotency. Never retry
an uncertain publish automatically.

**Access and tests.** Grant submit/cancel to dispatchers and heartbeat/claim/renew/finish
to enrolled workers through functions only. Derive identity from login. Restrict workers
to their resources and allowlisted tasks. Expose read-only fleet status separately.
Race two requests for the same pair of GPUs. Kill the winner after launch, lose replies,
partition it and restore the hub. Verify no partial grant, duplicate launch, stale completion
or premature reassignment. Check ordinary local edits and commits throughout.
