//! `file set` and `vcs commit-staged` against a real Postgres, verified
//! by reading them back.
//!
//! `#[ignore]`d, like the two CPython oracles, because it needs a
//! server. `just write-test` runs it. That keeps the property the
//! README advertises — no Postgres needed to build or to `cargo test` —
//! while still testing the one thing unit tests structurally cannot:
//! that the SQL is accepted by the engine it was written for, and that
//! the effect is visible to the read layer afterwards.
//!
//! The verification technique is the one the write-path design document
//! calls **cross-read**, and it is the only one available without new
//! machinery: the port writes, and the already-trusted read layer reads
//! the result back. A byte-diff against Python is not possible here and
//! will not become possible — Python writes SQLite and this writes
//! Postgres, so there is no shared input to diff.
//!
//! Every test builds its own project and cleans up after itself, so the
//! suite is re-runnable against a scratch database that is not
//! re-mirrored in between.

use templedb_db::{set_file, Clock, PgWriter, Store, Value, WRITE_URL_ENV};

/// The instant the staging fixtures write at.
///
/// Pinned, like every other clock in this file, so `last_modified` is a
/// value a test can assert rather than a column it has to exclude —
/// which is the whole reason the clock seam was a precondition for any
/// write at all.
const STAGE_INSTANT: &str = "2026-10-27 12:00:00";

/// The scratch database, or skip.
///
/// Reads [`WRITE_URL_ENV`] directly rather than going through
/// `PgWriter::open`, because the opt-in gate is a CLI-facing guard and
/// a test that had to set a process-wide variable to get past it would
/// race every other test in the binary.
fn scratch_url() -> Option<String> {
    match std::env::var(WRITE_URL_ENV) {
        Ok(v) if !v.trim().is_empty() => Some(v),
        _ => None,
    }
}

/// A project to write into, created fresh and removed at the end.
///
/// `ON DELETE CASCADE` on `project_files.project_id` and
/// `file_contents.file_id` means dropping the project takes its files
/// and their content rows with it. `content_blobs` rows are left: they
/// are content-addressed and shared, and deleting one could orphan a
/// row this test did not create.
struct Fixture {
    writer: PgWriter,
    project_id: i64,
    slug: String,
    /// `vcs_sessions` rows this fixture minted, to delete on the way
    /// out. Nothing cascades them — the reap policy orphans staged rows
    /// by design — and `MAX(id) + 1000` means a leaked row is walked
    /// past rather than collided with, which is the kind of leak that
    /// never fails and never stops growing.
    sessions: Vec<i64>,
    /// `file_types.type_name`s this fixture is responsible for, seeded
    /// or minted by `file retype --apply`.
    ///
    /// Tracked for the reason the sessions are, and one worse:
    /// `file_types` is the only table these tests touch that is scoped
    /// to **nothing** — not to a project, not to a session — so a leaked
    /// row is visible to the next run of every other test. A leak here
    /// also flips the create arm into the resolve arm silently, which
    /// would make `the_create_arm_registers_the_type_python_does` pass
    /// against a row it did not write.
    types: Vec<String>,
}

impl Fixture {
    fn new(url: &str, slug: &str) -> Fixture {
        let mut writer = PgWriter::connect(url).expect("connect to the scratch database");
        {
            let mut tx = writer.transaction().unwrap();
            tx.execute("DELETE FROM projects WHERE slug = $1", &[&slug])
                .unwrap();
            tx.commit().unwrap();
        }
        let project_id = {
            let mut tx = writer.transaction().unwrap();
            // An id above anything the mirror copies. `projects.id` is
            // not an identity column — only `project_files` and
            // `file_contents` are, because only those two are inserted
            // into by a write path.
            let row = tx
                .query_one(
                    "INSERT INTO projects (id, slug, name)
                     VALUES ((SELECT COALESCE(MAX(id), 0) + 1000 FROM projects), $1, $2)
                     RETURNING id",
                    &[&slug, &"write-parity fixture"],
                )
                .unwrap();
            let id: i64 = row.get(0);
            tx.commit().unwrap();
            id
        };
        Fixture {
            writer,
            project_id,
            slug: slug.to_string(),
            sessions: Vec::new(),
            types: Vec::new(),
        }
    }

    fn set(
        &mut self,
        path: &str,
        content: &str,
        if_match: Option<&str>,
    ) -> anyhow::Result<templedb_db::SetOutcome> {
        let clock = Clock::at("2026-10-21 12:00:00").unwrap();
        let mut tx = self.writer.transaction()?;
        // The default write: intent recorded, no session pinned, an
        // author so the column is exercised rather than left NULL on
        // every row. No session means no stage, which is what keeps the
        // commit tests below building their own staged rows — see
        // `Fixture::set_as` for the write that stages.
        let opts = templedb_db::SetOptions {
            if_match,
            allow_mojibake: false,
            skip_intent: false,
            stage: false,
            session: None,
            author: Some("write-parity"),
        };
        let outcome = set_file(&mut tx, &clock, self.project_id, path, content, &opts);
        match outcome {
            Ok(o) => {
                tx.commit()?;
                Ok(o)
            }
            Err(e) => {
                // Explicitly rolled back, which is the behaviour a
                // refusal has to have: a rejected write must leave
                // nothing behind.
                drop(tx);
                Err(e)
            }
        }
    }

    /// The content, through **the ported `file cat` reader**.
    ///
    /// `templedb_db::read_file`, not SQL written for this test. That is
    /// what makes this a cross-read rather than a round-trip: the query
    /// being exercised is the one the byte-diff sweep already verifies
    /// against Python, so a write it cannot see is a write `file cat`
    /// cannot see.
    ///
    /// It also carries the `status = 'active'` filter for free, which
    /// is the whole point of the un-delete test — a hand-written query
    /// that omitted the filter made that test pass against a
    /// soft-deleted row and assert nothing.
    fn read_back(&self, path: &str) -> Option<String> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        templedb_db::read_file(&store, &self.slug, path).ok()
    }

    /// The row's recorded size and line count, which `read_file` does
    /// not return but `file ls -l` and `source revisions` print.
    fn stats(&self, path: &str) -> Option<(i64, i64)> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        let row = store
            .query_opt(
                "SELECT fc.file_size_bytes, fc.line_count
                   FROM project_files pf
                   JOIN file_contents fc ON fc.file_id = pf.id AND fc.is_current = 1
                  WHERE pf.project_id = ?1 AND pf.file_path = ?2
                    AND pf.status = 'active'",
                &[Value::from(self.project_id), Value::from(path)],
            )
            .unwrap()?;
        Some((row.get_i64(0).unwrap(), row.get_i64(1).unwrap()))
    }

    /// Every `edit_intents` row for one path, oldest first, as
    /// `(base_revision, new_content_hash, patch_summary, author,
    /// description, status, session_id)`.
    ///
    /// Read through [`Store`] rather than the writer's own connection,
    /// which is the cross-read rule applied to the provenance table
    /// too: the write is only verified if something *else* can see it.
    #[allow(clippy::type_complexity)]
    fn intents(
        &self,
        path: &str,
    ) -> Vec<(
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        Option<i64>,
    )> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        store
            .query(
                "SELECT base_revision, new_content_hash, patch_summary, author,
                        description, status, session_id
                   FROM edit_intents
                  WHERE project_id = ?1 AND file_path = ?2
                  ORDER BY id",
                &[Value::from(self.project_id), Value::from(path)],
            )
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r.get_string(0).unwrap(),
                    r.get_string(1).unwrap(),
                    r.get_opt_string(2).unwrap(),
                    r.get_opt_string(3).unwrap(),
                    r.get_opt_string(4).unwrap(),
                    r.get_string(5).unwrap(),
                    r.get_opt_i64(6).unwrap(),
                )
            })
            .collect()
    }
}

/// The `vcs commit-staged` half of the fixture.
///
/// Everything here builds the state a commit *consumes* — a branch, a
/// live session, staged `vcs_working_state` rows. `file set` produces
/// that last one itself now, and
/// [`the_loop_closes_when_file_set_stages_its_own_commit`] is the test
/// that drives both halves with no SQL in between. [`Fixture::stage`]
/// stays, because it can build states `file set` cannot: a `deleted`
/// row, a hash naming no blob, an orphan pointing at a reaped file.
/// Those are three of the commit's refusals and they have no writer.
///
/// Ids are supplied explicitly for `vcs_branches` and `vcs_sessions`:
/// only the tables a write path inserts into carry an identity column,
/// and neither of those is written by the port. `MAX(id) + 1000` keeps
/// them clear of anything a mirror has copied, which is the same trick
/// the project id uses.
impl Fixture {
    /// A branch to commit to, made the project's active one.
    fn branch(&mut self, name: &str) -> i64 {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "INSERT INTO vcs_branches (id, project_id, branch_name, is_default)
                 VALUES ((SELECT COALESCE(MAX(id), 0) + 1000 FROM vcs_branches), $1, $2, 1)
                 RETURNING id",
                &[&self.project_id, &name],
            )
            .unwrap();
        let id: i64 = row.get(0);
        tx.execute(
            "UPDATE projects SET active_branch_id = $1 WHERE id = $2",
            &[&id, &self.project_id],
        )
        .unwrap();
        tx.commit().unwrap();
        id
    }

    /// A live session, and its `SessionId` through the real resolver.
    ///
    /// Through [`templedb_db::resolve_session_tx`] rather than a
    /// hand-made newtype, because `SessionId` has no public constructor
    /// on purpose: holding one is supposed to mean *this id named a live
    /// row*, and a test that forged one would be testing a different
    /// program.
    fn session(&mut self) -> (i64, templedb_db::SessionId) {
        let id = {
            let mut tx = self.writer.transaction().unwrap();
            let row = tx
                .query_one(
                    "INSERT INTO vcs_sessions (id, ended_at)
                     VALUES ((SELECT COALESCE(MAX(id), 0) + 1000 FROM vcs_sessions), NULL)
                     RETURNING id",
                    &[],
                )
                .unwrap();
            let id: i64 = row.get(0);
            tx.commit().unwrap();
            id
        };
        self.sessions.push(id);
        let mut tx = self.writer.transaction().unwrap();
        let resolved = templedb_db::resolve_session_tx(&mut tx, Some(&id.to_string()))
            .unwrap()
            .expect("the session just inserted must resolve");
        tx.commit().unwrap();
        (id, resolved)
    }

    /// The `project_files.id` for a path this fixture has written.
    fn file_id(&mut self, path: &str) -> i64 {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "SELECT id FROM project_files WHERE project_id = $1 AND file_path = $2",
                &[&self.project_id, &path],
            )
            .unwrap();
        let id: i64 = row.get(0);
        tx.commit().unwrap();
        id
    }

    /// Stage one file by hand: the row `vcs status --refresh` would have
    /// written.
    ///
    /// `content_hash` is the hash of the file *as the scan saw it*,
    /// which is the value the commit records — deliberately separate
    /// from whatever `file_contents` currently holds, because that
    /// difference is the whole content of a `modified` state.
    ///
    /// Still SQL, and still needed, for the states no writer produces: a
    /// `deleted` row comes from a workspace scan, and a hash naming no
    /// blob or a file_id naming no file are the two corruptions the
    /// commit's guards exist for. `file set --stage` covers the states
    /// it can reach; see [`Fixture::set_as`].
    ///
    /// The explicit id predates the identity column
    /// `vcs_working_state` gained with the auto-stage. Kept, because
    /// `MAX(id) + 1000` is what keeps a hand-built fixture row clear of
    /// a mirrored one — and because a test that supplies an id proves
    /// `BY DEFAULT` rather than `ALWAYS` is still what the DDL says.
    fn stage(
        &mut self,
        branch_id: i64,
        file_id: i64,
        state: &str,
        content_hash: Option<&str>,
        session: Option<i64>,
    ) {
        let mut tx = self.writer.transaction().unwrap();
        tx.execute(
            "INSERT INTO vcs_working_state
                 (id, project_id, branch_id, file_id, content_hash, state,
                  last_modified, staged_by_session_id)
             VALUES ((SELECT COALESCE(MAX(id), 0) + 1000 FROM vcs_working_state),
                     $1, $2, $3, $4, $5, '2026-10-25 09:00:00', $6)",
            &[
                &self.project_id,
                &branch_id,
                &file_id,
                &content_hash,
                &state,
                &session,
            ],
        )
        .unwrap();
        tx.commit().unwrap();
    }

    /// Commit, on its own transaction, rolling back on a refusal.
    fn commit(
        &mut self,
        message: &str,
        branch: Option<&str>,
        session: templedb_db::SessionId,
    ) -> anyhow::Result<templedb_db::CommitOutcome> {
        // A pinned clock, so `commit_hash` is a function of the inputs
        // and the timestamps are assertable rather than excluded.
        let clock = Clock::at("2026-10-25 12:00:00").unwrap();
        let slug = self.slug.clone();
        let project_id = self.project_id;
        let mut tx = self.writer.transaction()?;
        let outcome = templedb_db::commit_staged(
            &mut tx,
            &clock,
            project_id,
            &slug,
            &templedb_db::CommitOptions {
                message,
                author: "write-parity",
                branch,
                session,
            },
        );
        match outcome {
            Ok(o) => {
                tx.commit()?;
                Ok(o)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }

    /// `templedb commit <slug> <dir>`'s commit row, on its own
    /// transaction, rolling back on a refusal.
    ///
    /// No workspace argument, because this half reads no tree — which
    /// is the property that lets these tests exist at all. `instant` is
    /// a parameter rather than a constant so two commits in one test
    /// land at different times and the `updated_at` the second one
    /// writes is distinguishable from the first's.
    fn tree_commit(
        &mut self,
        message: &str,
        session: Option<templedb_db::SessionId>,
        instant: &str,
    ) -> anyhow::Result<templedb_db::CommitRow> {
        let clock = Clock::at(instant).unwrap();
        let project_id = self.project_id;
        let mut tx = self.writer.transaction()?;
        let outcome = templedb_db::write_commit_row(
            &mut tx,
            &clock,
            project_id,
            &templedb_db::TreeCommitOptions {
                message,
                author: "write-parity",
                session,
            },
        );
        match outcome {
            Ok(o) => {
                tx.commit()?;
                Ok(o)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }

    /// `_collect_commit_metadata` then `create_commit_metadata`, on its
    /// own transaction.
    ///
    /// The two are called together because that is how `commit()` calls
    /// them and because the interesting claim spans both: which columns
    /// the INSERT *names* is decided by which fields the collect step
    /// left `None`.
    fn tree_commit_metadata(
        &mut self,
        commit_id: i64,
        opts: &templedb_db::MetadataOptions<'_>,
        total: usize,
        instant: &str,
    ) -> anyhow::Result<(i64, templedb_db::CommitMetadata)> {
        let clock = Clock::at(instant).unwrap();
        let decided = templedb_db::collect_commit_metadata(opts, total);
        let mut tx = self.writer.transaction()?;
        let outcome = templedb_db::write_commit_metadata(&mut tx, &clock, commit_id, &decided);
        match outcome {
            Ok(id) => {
                tx.commit()?;
                Ok((id, decided))
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }

    /// The `vcs_commit_metadata` row for one commit, as all ten carried
    /// content columns plus `created_at`.
    ///
    /// Selected with SQL for `session_head`'s reason: no ported reader
    /// exists, in either implementation. The two `Option<i32>`s are the
    /// point of the whole helper — the subset declares `is_breaking` and
    /// `ai_assisted` with **no DEFAULT**, so `Some(0)` proves the INSERT
    /// named the column and `None` would prove it did not. That is the
    /// one way the dead-`DEFAULT 0` claim is observable rather than
    /// merely read off Python's source.
    #[allow(clippy::type_complexity)]
    fn metadata_row(
        &mut self,
        commit_id: i64,
    ) -> Option<(
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i32>,
        Option<String>,
        Option<i32>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
    )> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT intent, change_type, scope, is_breaking, impact_level,
                        ai_assisted, ai_tool, confidence_level, tags, created_at
                   FROM vcs_commit_metadata WHERE commit_id = $1",
                &[&commit_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| {
            (
                r.get(0),
                r.get(1),
                r.get(2),
                r.get(3),
                r.get(4),
                r.get(5),
                r.get(6),
                r.get(7),
                r.get(8),
                r.get(9),
            )
        })
    }

    /// The `vcs_session_heads` row for one (session, branch), read back
    /// as `(id, head_commit_id, base_commit_id, updated_at)`.
    ///
    /// Read with SQL rather than through a ported reader because there
    /// is no ported reader: this table has none in either
    /// implementation outside the block that writes it. That is also
    /// why it is the one table these tests verify by selecting their
    /// own columns instead of by cross-reading.
    fn session_head(
        &mut self,
        session: i64,
        branch_id: i64,
    ) -> Option<(i64, i64, Option<i64>, String)> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT id, head_commit_id, base_commit_id, updated_at
                   FROM vcs_session_heads
                  WHERE session_id = $1 AND branch_id = $2",
                &[&session, &branch_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
    }

    /// `vcs_commits.session_id` for one commit.
    fn commit_session(&mut self, commit_id: i64) -> Option<i64> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "SELECT session_id FROM vcs_commits WHERE id = $1",
                &[&commit_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.get(0)
    }

    /// The project's branches as `(id, name, is_default)`.
    fn branch_rows(&mut self) -> Vec<(i64, String, Option<i32>)> {
        let mut tx = self.writer.transaction().unwrap();
        let rows = tx
            .query(
                "SELECT id, branch_name, is_default FROM vcs_branches
                  WHERE project_id = $1 ORDER BY id",
                &[&self.project_id],
            )
            .unwrap();
        tx.commit().unwrap();
        rows.iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect()
    }

    /// The commit log, **through the ported `vcs log` reader**.
    fn log(&self) -> Vec<templedb_db::CommitEntry> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        templedb_db::commit_log(
            &store,
            self.project_id,
            None,
            templedb_db::Visibility::Published,
            10,
        )
        .unwrap()
    }

    /// `vcs show`'s changed-file list, through the ported reader.
    fn changed(&self, hash: &str) -> Vec<templedb_db::FileChange> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        templedb_db::commit_detail(&store, self.project_id, hash)
            .unwrap()
            .expect("the commit should be readable by hash")
            .1
    }

    /// `vcs_branches.head_commit_id`, read back.
    fn head(&mut self, branch_id: i64) -> Option<i64> {
        let mut tx = self.writer.transaction().unwrap();
        let head = templedb_db::branch_head(&mut tx, branch_id).unwrap();
        tx.commit().unwrap();
        head
    }

    /// `(state, staged_by_session_id)` for one staged file, or `None`
    /// when the row is gone.
    fn working_state(&mut self, file_id: i64) -> Option<(String, Option<i64>)> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT state, staged_by_session_id FROM vcs_working_state
                  WHERE project_id = $1 AND file_id = $2",
                &[&self.project_id, &file_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| (r.get(0), r.get(1)))
    }

    /// The whole staged row as the auto-stage left it:
    /// `(branch_id, state, content_hash, staged_by_session_id,
    /// last_modified, intent_id)`.
    ///
    /// Wider than [`Fixture::working_state`] because the auto-stage
    /// writes every one of these columns and the commit reads four of
    /// them. `content_hash` is the one that matters most: it is what
    /// gets committed, and Python's comment above its own INSERT says
    /// why — "without this, `file set` followed by `vcs commit` silently
    /// records the previous content".
    #[allow(clippy::type_complexity)]
    fn staged_row(
        &mut self,
        file_id: i64,
    ) -> Option<(
        i64,
        String,
        Option<String>,
        Option<i64>,
        String,
        Option<i64>,
    )> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT branch_id, state, content_hash, staged_by_session_id,
                        last_modified, intent_id
                   FROM vcs_working_state
                  WHERE project_id = $1 AND file_id = $2",
                &[&self.project_id, &file_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5)))
    }

    /// A write that names a session, and may require the stage.
    ///
    /// Separate from [`Fixture::set`] rather than four more parameters
    /// on it: thirty-odd call sites pass `None` for the session, and
    /// they are testing the content path rather than the staging one.
    fn set_as(
        &mut self,
        path: &str,
        content: &str,
        session: Option<templedb_db::SessionId>,
        stage: bool,
    ) -> anyhow::Result<templedb_db::SetOutcome> {
        let clock = Clock::at(STAGE_INSTANT)?;
        let mut tx = self.writer.transaction()?;
        let opts = templedb_db::SetOptions {
            session,
            stage,
            author: Some("write-parity"),
            ..Default::default()
        };
        let outcome = set_file(&mut tx, &clock, self.project_id, path, content, &opts);
        match outcome {
            Ok(o) => {
                tx.commit()?;
                Ok(o)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }

    /// Whether a `project_files` row exists for this path at all,
    /// whatever its status.
    ///
    /// Deliberately *not* through `read_file`, which filters on
    /// `status = 'active'` and so cannot tell "never written" from
    /// "soft-deleted". The refusal tests need the stronger claim: the
    /// write left nothing behind.
    fn file_row_exists(&mut self, path: &str) -> bool {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT 1 FROM project_files WHERE project_id = $1 AND file_path = $2",
                &[&self.project_id, &path],
            )
            .unwrap();
        tx.commit().unwrap();
        row.is_some()
    }

    /// `vcs_file_states` for one commit, as
    /// `(file_path, change_type, content_hash, file_size, line_count)`.
    ///
    /// Read with SQL rather than through a reader, because `file_path`
    /// is the column no reader names — carried so a committed deletion
    /// outlives the `project_files` row it hard-deletes, which is
    /// exactly what the deletion test asserts.
    #[allow(clippy::type_complexity)]
    fn file_states(
        &mut self,
        commit_id: i64,
    ) -> Vec<(
        Option<String>,
        String,
        Option<String>,
        Option<i64>,
        Option<i64>,
    )> {
        let mut tx = self.writer.transaction().unwrap();
        let rows = tx
            .query(
                "SELECT file_path, change_type, content_hash, file_size, line_count
                   FROM vcs_file_states WHERE commit_id = $1 ORDER BY id",
                &[&commit_id],
            )
            .unwrap();
        tx.commit().unwrap();
        rows.iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
            .collect()
    }

    /// The parent ids recorded for a commit.
    fn parents(&mut self, commit_id: i64) -> Vec<i64> {
        let mut tx = self.writer.transaction().unwrap();
        let rows = tx
            .query(
                "SELECT parent_commit_id FROM vcs_commit_parents
                  WHERE commit_id = $1 ORDER BY parent_order",
                &[&commit_id],
            )
            .unwrap();
        tx.commit().unwrap();
        rows.iter().map(|r| r.get(0)).collect()
    }
}

/// The `file retype --apply` half of the fixture.
///
/// The scratch database holds the subset's *shape* and none of its data
/// — `just pg-scratch-schema` loads the DDL and `mirror` is forbidden
/// to touch it — so `file_types` starts **empty** here. That inverts the
/// live situation, where 188 rows exist and exactly one classifier name
/// has no row: in this database every name hits the create arm unless a
/// test seeds it first. Which is convenient, and is also the one way
/// these tests could mislead, so both arms are driven explicitly rather
/// than left to whatever the table happens to hold.
impl Fixture {
    /// Seed a `file_types` row, with values that are **not**
    /// `file retype --apply`'s two literals.
    ///
    /// An explicit id for [`Fixture::branch`]'s reason — `MAX(id) +
    /// 1000` keeps a hand-built row clear of a mirrored one — and
    /// because supplying one proves the identity added for this step is
    /// `BY DEFAULT` rather than `ALWAYS`, the same thing
    /// [`Fixture::stage`] proves for `vcs_working_state`.
    fn file_type(&mut self, name: &str, category: &str) -> i64 {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "INSERT INTO file_types (id, type_name, category, description, created_at)
                 VALUES ((SELECT COALESCE(MAX(id), 0) + 1000 FROM file_types), $1, $2, $3, $4)
                 RETURNING id",
                &[&name, &category, &"seeded by write-parity", &STAGE_INSTANT],
            )
            .unwrap();
        let id: i64 = row.get(0);
        tx.commit().unwrap();
        self.types.push(name.to_string());
        id
    }

    /// A `project_files` row at `path` recorded as `type_id`, with no
    /// content.
    ///
    /// `file set` is the wrong tool for this: `retype` reads
    /// `project_files` alone and `file set` would insert a
    /// `file_contents` row and a blob as well, so the fixture would be
    /// testing two writes at once. It also cannot choose the type —
    /// `file set`'s insert takes whatever `_get_file_type_id` hands it,
    /// which is the classifier, which is the thing under test.
    fn recorded(&mut self, path: &str, type_id: i64) -> i64 {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "INSERT INTO project_files (project_id, file_path, status, file_type_id)
                 VALUES ($1, $2, 'active', $3)
                 RETURNING id",
                &[&self.project_id, &path, &type_id],
            )
            .unwrap();
        let id: i64 = row.get(0);
        tx.commit().unwrap();
        id
    }

    /// Propose and apply in one transaction, which is what the CLI does.
    ///
    /// Returns the proposal *and* the outcome, because the two together
    /// are the command: the proposal is what stdout reports and the
    /// outcome is what was written, and a test that saw only one of them
    /// could not catch the two disagreeing.
    fn retype(
        &mut self,
        clock_at: &str,
    ) -> (templedb_db::RetypeProposal, templedb_db::RetypeApplied) {
        let clock = Clock::at(clock_at).unwrap();
        let filter = templedb_db::RetypeFilter {
            project_id: Some(self.project_id),
            from_type: None,
        };
        let mut tx = self.writer.transaction().unwrap();
        let proposal = templedb_db::propose_retype_in_tx(&mut tx, &filter).unwrap();
        let applied = templedb_db::apply_retype(&mut tx, &clock, &proposal.changes).unwrap();
        tx.commit().unwrap();
        (proposal, applied)
    }

    /// One `file_types` row as `(category, description, created_at)`.
    fn type_row(&self, name: &str) -> Option<(String, Option<String>, String)> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        let row = store
            .query_opt(
                "SELECT category, description, created_at FROM file_types
                  WHERE type_name = ?1",
                &[Value::from(name)],
            )
            .unwrap()?;
        Some((
            row.get_string(0).unwrap(),
            row.get_opt_string(1).unwrap(),
            row.get_string(2).unwrap(),
        ))
    }

    /// The `type_name` a path is recorded as, **through `search files`**.
    ///
    /// The cross-read, and the only reader in either implementation that
    /// prints this column: `search files` selects `type_name` from
    /// `files_with_types_view`, which INNER joins `file_types` on
    /// `project_files.file_type_id`. So a retype this cannot see is a
    /// retype `search files` cannot see — and because the join is inner,
    /// a write that pointed the column at a non-existent id would make
    /// the file vanish from the result rather than show a wrong type,
    /// which is a failure this returns `None` for.
    fn type_through_search(&self, path: &str) -> Option<String> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        let (hits, _) = templedb_db::search_files(&store, path, Some(&self.slug)).unwrap();
        hits.into_iter()
            .find(|h| h.path == path)
            .map(|h| h.type_name)
    }

    // --- step 53: the checkout snapshot refresh ------------------------

    /// A `checkouts` row at `path`, with `last_sync_at` left NULL.
    ///
    /// NULL rather than seeded, because that is the state the sync-time
    /// assertions need to be able to see a write at all — and it is the
    /// commoner live state: 177 of the 315 rows on 2026-11-29.
    ///
    /// `id` is `MAX + 1000` for `projects`'s reason one screen up:
    /// `checkouts.id` is not an identity column in the subset — only
    /// `checkout_snapshots` is, of this pair — so the fixture picks a
    /// value the mirror cannot already hold.
    fn checkout(&mut self, path: &str) -> i64 {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "INSERT INTO checkouts
                     (id, project_id, checkout_path, checkout_at, is_active, kind)
                 VALUES ((SELECT COALESCE(MAX(id), 0) + 1000 FROM checkouts),
                         $1, $2, '2026-01-01 00:00:00', 1, 'edit')
                 RETURNING id",
                &[&self.project_id, &path],
            )
            .unwrap();
        let id: i64 = row.get(0);
        tx.commit().unwrap();
        id
    }

    /// `refresh_checkout_snapshots` on its own transaction.
    fn tree_commit_snapshots(
        &mut self,
        workspace_dir: &str,
        written: &templedb_db::FilesWritten,
    ) -> anyhow::Result<templedb_db::SnapshotRefresh> {
        let clock = Clock::at(SNAPSHOT_INSTANT).unwrap();
        let project_id = self.project_id;
        let mut tx = self.writer.transaction()?;
        let outcome = templedb_db::refresh_checkout_snapshots(
            &mut tx,
            &clock,
            project_id,
            workspace_dir,
            written,
        );
        match outcome {
            Ok(o) => {
                tx.commit()?;
                Ok(o)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }

    /// Every column of the snapshot for one `(checkout, file)` — `id`
    /// included, because `id` is what the REPLACE assertion is about.
    fn snapshot(&mut self, checkout_id: i64, file_id: i64) -> Option<(i64, String, i64, String)> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT id, content_hash, version, checked_out_at
                   FROM checkout_snapshots
                  WHERE checkout_id = $1 AND file_id = $2",
                &[&checkout_id, &file_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
    }

    /// Plant a snapshot the refresh will have to replace, and hand back
    /// the id it got — which is the value the REPLACE assertion compares
    /// against.
    fn seed_snapshot(
        &mut self,
        checkout_id: i64,
        file_id: i64,
        hash: &str,
        version: i64,
        at: &str,
    ) -> i64 {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "INSERT INTO checkout_snapshots
                     (checkout_id, file_id, content_hash, version, checked_out_at)
                 VALUES ($1, $2, $3, $4, $5)
                 RETURNING id",
                &[&checkout_id, &file_id, &hash, &version, &at],
            )
            .unwrap();
        let id: i64 = row.get(0);
        tx.commit().unwrap();
        id
    }

    /// `checkouts.last_sync_at`, which step 53 put in the subset.
    fn last_sync(&mut self, checkout_id: i64) -> Option<String> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "SELECT last_sync_at FROM checkouts WHERE id = $1",
                &[&checkout_id],
            )
            .unwrap();
        tx.commit().unwrap();
        let out: Option<String> = row.get(0);
        out
    }

    /// `file_contents.version` for the current row, which is what the
    /// refresh reads and what the per-file writers just moved.
    fn content_version(&mut self, file_id: i64) -> Option<i64> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT version FROM file_contents WHERE file_id = $1 AND is_current = 1",
                &[&file_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| r.get(0))
    }

    /// Every column of one `checkouts` row, `id` excluded because the
    /// caller already has it.
    ///
    /// All eight of the rest, deliberately: `create_or_update` names
    /// seven of the nine in its upsert, and the ninth — `last_sync_at`
    /// — is the one the statement must leave **alone**, which is the
    /// assertion upstream's REPLACE bug is about. A helper that
    /// returned only the interesting columns could not make it.
    #[allow(clippy::type_complexity)]
    fn checkout_row(
        &mut self,
        id: i64,
    ) -> Option<(
        i64,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i32>,
        Option<String>,
        Option<i64>,
    )> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT project_id, checkout_path, branch_name, checkout_at,
                        last_sync_at, is_active, kind, session_id
                   FROM checkouts WHERE id = $1",
                &[&id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| {
            (
                r.get(0),
                r.get(1),
                r.get(2),
                r.get(3),
                r.get(4),
                r.get(5),
                r.get(6),
                r.get(7),
            )
        })
    }

    /// `create_or_update` on its own transaction, at a pinned instant.
    ///
    /// The instant is a parameter rather than a constant because
    /// `checkout_at` is the **sort key** resolution orders by, so two
    /// calls that have to be distinguishable need two values — which
    /// `STAGE_INSTANT` alone could not give them.
    fn register(
        &mut self,
        at: &str,
        path: &str,
        branch: &str,
        kind: Option<templedb_db::CheckoutKind>,
        session: Option<i64>,
    ) -> anyhow::Result<i64> {
        let clock = Clock::at(at).unwrap();
        let project_id = self.project_id;
        let mut tx = self.writer.transaction()?;
        match templedb_db::create_or_update_checkout(
            &mut tx, &clock, project_id, path, branch, kind, session,
        ) {
            Ok(id) => {
                tx.commit()?;
                Ok(id)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }

    /// `deactivate`, `clear_snapshots` and `delete`, each on its own
    /// transaction. One helper per writer rather than one with a mode,
    /// for `clear_snapshots`'s own reason: the three answer different
    /// questions about the same row.
    fn retire(&mut self, checkout_id: i64) -> u64 {
        let mut tx = self.writer.transaction().unwrap();
        let n = templedb_db::deactivate_checkout(&mut tx, checkout_id).unwrap();
        tx.commit().unwrap();
        n
    }

    fn wipe_snapshots(&mut self, checkout_id: i64) -> u64 {
        let mut tx = self.writer.transaction().unwrap();
        let n = templedb_db::clear_snapshots(&mut tx, checkout_id).unwrap();
        tx.commit().unwrap();
        n
    }

    fn drop_checkout(&mut self, checkout_id: i64) -> (u64, u64) {
        let mut tx = self.writer.transaction().unwrap();
        let n = templedb_db::delete_checkout(&mut tx, checkout_id).unwrap();
        tx.commit().unwrap();
        n
    }

    /// How many snapshot rows this fixture's checkouts hold in total.
    fn snapshot_count(&mut self) -> i64 {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "SELECT COUNT(*) FROM checkout_snapshots
                  WHERE checkout_id IN (SELECT id FROM checkouts WHERE project_id = $1)",
                &[&self.project_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.get(0)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Ok(mut tx) = self.writer.transaction() {
            // Order matters now that commits exist. `vcs_commits`
            // cascades from `projects`, but `vcs_branches` is what
            // `head_commit_id` points at and nothing cascades *that*
            // pointer — so the branch rows go first, with the head
            // nulled, or the commit delete trips over nothing and the
            // branches are left behind for the next run to collide
            // with.
            let _ = tx.execute(
                "UPDATE vcs_branches SET head_commit_id = NULL WHERE project_id = $1",
                &[&self.project_id],
            );
            // Before the project, and this one is the subset's *missing*
            // FK rather than a declared one. `checkouts` CASCADEs from
            // `projects`, so those rows go on their own — but
            // `checkout_snapshots.checkout_id` declares no FK here (the
            // DDL says why: `file_id` could not safely declare one, and
            // declaring just the other would read as a judgement), so
            // nothing cascades these. A leak would be invisible rather
            // than loud: the rows are keyed on a `checkout_id` the next
            // run's `MAX + 1000` walks past, so they would accumulate
            // and make `snapshot_count` wrong for whichever test reached
            // them first. Step 53.
            let _ = tx.execute(
                "DELETE FROM checkout_snapshots
                  WHERE checkout_id IN (SELECT id FROM checkouts WHERE project_id = $1)",
                &[&self.project_id],
            );
            // Before the project, and this one is a real constraint
            // rather than a convention. `vcs_session_heads.head_commit_id`
            // references `vcs_commits` with NO ACTION — the live schema's
            // own choice, so that a commit cannot be deleted out from
            // under a session's head — so the cascade from `projects`
            // through `vcs_commits` is *refused* while a head row names
            // one of them. Leaving these behind does not merely litter;
            // it makes the project undeletable and every later run of
            // this suite collide on the slug.
            let _ = tx.execute(
                "DELETE FROM vcs_session_heads
                  WHERE branch_id IN (SELECT id FROM vcs_branches WHERE project_id = $1)",
                &[&self.project_id],
            );
            let _ = tx.execute("DELETE FROM projects WHERE slug = $1", &[&self.slug]);
            // After the project, because `vcs_working_state` and
            // `edit_intents` reference these ids in columns that declare
            // no FK and that nothing nulls — the project delete is what
            // takes those rows away.
            for id in &self.sessions {
                let _ = tx.execute("DELETE FROM vcs_sessions WHERE id = $1", &[id]);
            }
            // After the project too, because `project_files.file_type_id`
            // declares no FK here — the live schema does, and the subset
            // deliberately does not, so these would delete cleanly even
            // with files still pointing at them. Order kept anyway, so
            // the cleanup reads in the same dependency order as the
            // live constraints.
            for name in &self.types {
                let _ = tx.execute("DELETE FROM file_types WHERE type_name = $1", &[name]);
            }
            let _ = tx.commit();
        }
    }
}

macro_rules! fixture {
    ($slug:expr) => {
        match scratch_url() {
            None => {
                eprintln!("skipped: {} is unset", WRITE_URL_ENV);
                return;
            }
            Some(url) => Fixture::new(&url, $slug),
        }
    };
}

/// A write to a path that does not exist creates the `project_files`
/// row, the blob and the `file_contents` row, and the read layer sees
/// all three.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_new_file_is_created_and_reads_back() {
    let mut f = fixture!("wp-create");
    let out = f.set("src/new.rs", "fn main() {}\n", None).unwrap();

    assert!(out.created);
    assert!(!out.undeleted);
    assert!(!out.unchanged);
    assert_eq!(out.previous, None);
    assert_eq!(out.hash, templedb_db::content_hash("fn main() {}\n"));
    assert_eq!(out.size_bytes, 13);
    assert_eq!(out.line_count, 2);

    assert_eq!(f.read_back("src/new.rs").as_deref(), Some("fn main() {}\n"));
    assert_eq!(f.stats("src/new.rs"), Some((13, 2)));
}

/// Writing the same path twice replaces the content in place rather
/// than accumulating rows — the `ON CONFLICT (file_id, is_current)`
/// arm. The second write reports the first's hash as `previous`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_write_replaces_in_place() {
    let mut f = fixture!("wp-replace");
    let first = f.set("a.txt", "one\n", None).unwrap();
    let second = f.set("a.txt", "two\n", None).unwrap();

    assert_eq!(second.previous.as_deref(), Some(first.hash.as_str()));
    assert!(!second.created);
    assert_eq!(f.read_back("a.txt").as_deref(), Some("two\n"));

    // One current row, not two. The schema's UNIQUE (file_id,
    // is_current) would reject a second, so this asserts the upsert
    // took the UPDATE arm rather than that the constraint exists.
    let url = scratch_url().unwrap();
    let store = templedb_db::PgStore::connect(&url).unwrap();
    let n = store
        .query_opt(
            "SELECT COUNT(*) FROM file_contents fc
               JOIN project_files pf ON pf.id = fc.file_id
              WHERE pf.project_id = ?1 AND pf.file_path = ?2",
            &[Value::from(f.project_id), Value::from("a.txt")],
        )
        .unwrap()
        .unwrap()
        .get_i64(0)
        .unwrap();
    assert_eq!(n, 1);
}

/// Writing identical content is reported as unchanged. Python's
/// `deploy_stage_runs` classifies this as `noop`; the port reports it.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn rewriting_identical_content_is_a_noop() {
    let mut f = fixture!("wp-noop");
    f.set("b.txt", "same\n", None).unwrap();
    let again = f.set("b.txt", "same\n", None).unwrap();
    assert!(again.unchanged);
    assert_eq!(again.previous.as_deref(), Some(again.hash.as_str()));
}

/// `--if-match` lets a matching prefix through and refuses a stale one,
/// **and the refusal leaves the database untouched**. The second half
/// is the point: a guard that rejects after writing is not a guard.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn if_match_guards_the_write_and_refuses_without_writing() {
    let mut f = fixture!("wp-ifmatch");
    let first = f.set("c.txt", "original\n", None).unwrap();

    // A matching prefix proceeds.
    let ok = f
        .set("c.txt", "updated\n", Some(&first.hash[..12]))
        .unwrap();
    assert_eq!(ok.previous.as_deref(), Some(first.hash.as_str()));
    assert_eq!(f.read_back("c.txt").as_deref(), Some("updated\n"));

    // A stale base is refused, and the content is still the second
    // write's — not reverted to the first, which is the silent revert
    // this flag exists to prevent.
    let err = f
        .set("c.txt", "reverted\n", Some(&first.hash[..12]))
        .unwrap_err();
    assert!(format!("{err:#}").contains("would revert it"));
    assert_eq!(f.read_back("c.txt").as_deref(), Some("updated\n"));
}

/// A soft-deleted row is revived. Without the un-delete the blob lands
/// and everything filtering on `status = 'active'` skips the file,
/// which is how `set bza flake.nix` once looked like a success and
/// shipped nothing.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_soft_deleted_file_is_revived() {
    let mut f = fixture!("wp-undelete");
    f.set("d.txt", "before\n", None).unwrap();
    {
        let mut tx = f.writer.transaction().unwrap();
        tx.execute(
            "UPDATE project_files SET status = 'deleted'
              WHERE project_id = $1 AND file_path = $2",
            &[&f.project_id, &"d.txt"],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    // The read layer no longer sees it.
    assert!(f.read_back("d.txt").is_none());

    let out = f.set("d.txt", "after\n", None).unwrap();
    assert!(out.undeleted);
    assert!(!out.created);
    assert_eq!(f.read_back("d.txt").as_deref(), Some("after\n"), "revived");
}

/// Content containing a NUL survives the write and reads back intact.
///
/// This is the one that ties the write path to `pgtext`: the escape has
/// only ever been exercised by `mirror`, and a writer that inserted raw
/// text would be rejected by the server for the same reason the mirror
/// was. One live file does this, so it is not hypothetical.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn content_with_a_nul_round_trips_through_the_write_path() {
    let mut f = fixture!("wp-nul");
    let content = "parts.join('\0')\n";
    let out = f.set("e.ts", content, None).unwrap();
    // The hash is of the ORIGINAL bytes, not the escaped form —
    // otherwise `file cat`'s sha256 would not match the blob's key.
    assert_eq!(out.hash, templedb_db::content_hash(content));

    let text = f.read_back("e.ts").expect("should read back");
    assert_eq!(text, content);
    assert!(text.contains('\0'));
    // Size is the original byte count, not the escaped one.
    assert_eq!(f.stats("e.ts").unwrap().0, content.len() as i64);
}

/// `--verify` passes after a real write and fails when the row moved
/// underneath it. The second half needs the row changed *by something
/// else*, which is the only situation the flag exists for.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn verify_passes_after_a_write_and_catches_a_revert() {
    let mut f = fixture!("wp-verify");
    let out = f.set("v.txt", "written\n", None).unwrap();

    // A fresh transaction, as the CLI uses — reading inside the
    // writing one could only ever agree with itself.
    {
        let mut tx = f.writer.transaction().unwrap();
        templedb_db::verify_current(&mut tx, f.project_id, "v.txt", &out.hash)
            .expect("should agree with what was just written");
    }

    // Now revert the row behind the writer's back, which is what a
    // concurrent writer or a trigger would do.
    {
        let mut tx = f.writer.transaction().unwrap();
        tx.execute(
            "UPDATE file_contents SET content_hash = $1
              WHERE file_id = (SELECT id FROM project_files
                                WHERE project_id = $2 AND file_path = $3)
                AND is_current = 1",
            &[
                &templedb_db::content_hash("something else\n"),
                &f.project_id,
                &"v.txt",
            ],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let mut tx = f.writer.transaction().unwrap();
    let err = templedb_db::verify_current(&mut tx, f.project_id, "v.txt", &out.hash)
        .expect_err("should notice the row moved");
    assert_eq!(templedb_db::code_of(&err), templedb_db::NOT_FOUND);
    assert!(format!("{err:#}").contains("--verify failed"));
}

/// The mojibake guard refuses a write that introduces double-encoded
/// UTF-8, leaves the database untouched, and exits 3 — and
/// `allow_mojibake` lets the same content through.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_mojibake_guard_refuses_through_the_write_path() {
    let mut f = fixture!("wp-mojibake");
    f.set("m.tsx", "<button>done</button>\n", None).unwrap();

    // What `perl -0pi -e` did to page.tsx: encode to UTF-8, read the
    // bytes back as Latin-1.
    let corrupted: String = "<button>✓ done</button>\n"
        .as_bytes()
        .iter()
        .map(|&b| b as char)
        .collect();

    let err = f.set("m.tsx", &corrupted, None).unwrap_err();
    assert_eq!(templedb_db::code_of(&err), templedb_db::NO_PATH);
    assert!(format!("{err:#}").contains("double-encoded"));
    // Refused means nothing written, not written-then-complained.
    assert_eq!(
        f.read_back("m.tsx").as_deref(),
        Some("<button>done</button>\n")
    );

    // The escape hatch works, and the content that lands is exactly
    // what was asked for.
    let opts = templedb_db::SetOptions {
        if_match: None,
        allow_mojibake: true,
        ..Default::default()
    };
    let clock = Clock::at("2026-10-21 12:00:00").unwrap();
    let mut tx = f.writer.transaction().unwrap();
    set_file(&mut tx, &clock, f.project_id, "m.tsx", &corrupted, &opts).unwrap();
    tx.commit().unwrap();
    assert_eq!(f.read_back("m.tsx").as_deref(), Some(corrupted.as_str()));

    // And once it is in, an edit that does not *add* any more is
    // allowed — the file has to stay editable.
    let more = format!("{corrupted}// trailing\n");
    f.set("m.tsx", &more, None)
        .expect("an edit that adds no new sequences must pass");
}

/// Empty content is a legal file, with Python's line count of 0.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn empty_content_is_written_with_zero_lines() {
    let mut f = fixture!("wp-empty");
    let out = f.set("empty.txt", "", None).unwrap();
    assert_eq!(out.line_count, 0);
    assert_eq!(out.size_bytes, 0);
    assert_eq!(f.read_back("empty.txt").as_deref(), Some(""));
    assert_eq!(f.stats("empty.txt"), Some((0, 0)));
}

/// Guard five: every write leaves an `edit_intents` row, and the values
/// are Python's.
///
/// `base_revision` is the interesting one. It is `'new-file'` for the
/// first write and the *previous content hash* for the second, which is
/// what makes a stale-base overwrite auditable after the fact — the
/// column held the literal `'current'` on all 886 rows migration 123
/// catalogued, so the field designed to record what an edit was made
/// against recorded nothing at all.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn every_write_records_an_intent_with_pythons_values() {
    let mut f = fixture!("wp-intent");

    let first = f.set("src/a.rs", "one\n", None).unwrap();
    let second = f.set("src/a.rs", "two\n", None).unwrap();

    // Both ids are real and distinct, and the command reports them.
    let (id1, id2) = (
        first.intent_id.expect("first write records an intent"),
        second.intent_id.expect("second write records an intent"),
    );
    assert_ne!(id1, id2);
    assert!(id1 > 0 && id2 > id1, "ids are {id1} and {id2}");

    let rows = f.intents("src/a.rs");
    assert_eq!(rows.len(), 2, "one row per write: {rows:?}");

    // First write: no prior content.
    assert_eq!(rows[0].0, "new-file");
    assert_eq!(rows[0].1, templedb_db::content_hash("one\n"));
    assert_eq!(rows[0].2.as_deref(), Some("4 bytes"));
    assert_eq!(rows[0].3.as_deref(), Some("write-parity"));
    assert_eq!(rows[0].4.as_deref(), Some("file set"));
    assert_eq!(rows[0].5, "applied");
    // No pin, so NULL — which is what the column already permits and
    // what 976 of the 1,220 live rows hold.
    assert_eq!(rows[0].6, None);

    // Second write: the base is the hash the first write left.
    assert_eq!(rows[1].0, templedb_db::content_hash("one\n"));
    assert_eq!(rows[1].1, templedb_db::content_hash("two\n"));
    assert_eq!(rows[1].2.as_deref(), Some("4 bytes"));
}

/// `--skip-intent` writes the file and records nothing. Both halves
/// asserted, because a flag that skipped the write as well would pass
/// the half that only checks the table.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn skip_intent_writes_the_file_and_records_nothing() {
    let mut f = fixture!("wp-skip-intent");
    let clock = Clock::at("2026-10-23 12:00:00").unwrap();
    let opts = templedb_db::SetOptions {
        skip_intent: true,
        ..Default::default()
    };
    let mut tx = f.writer.transaction().unwrap();
    let out = set_file(&mut tx, &clock, f.project_id, "q.rs", "q\n", &opts).unwrap();
    tx.commit().unwrap();

    assert_eq!(out.intent_id, None);
    assert_eq!(f.read_back("q.rs").as_deref(), Some("q\n"));
    assert!(f.intents("q.rs").is_empty());
}

/// `patch_summary` is a *byte* count, not a character count — Python's
/// `len(content_bytes)`. Asserted with multibyte content, which is the
/// only input that tells the two apart.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_patch_summary_counts_bytes_not_characters() {
    let mut f = fixture!("wp-intent-bytes");
    // Four characters, seven bytes: é and ✓ are two and three.
    let content = "aé✓\n";
    assert_eq!(content.chars().count(), 4);
    assert_eq!(content.len(), 7);

    f.set("u.txt", content, None).unwrap();
    assert_eq!(f.intents("u.txt")[0].2.as_deref(), Some("7 bytes"));
}

/// A refused write records no intent, which is the whole reason the
/// insert is inside the transaction.
///
/// Python gets this by *ordering* — intent after write — and its
/// comment records what the other order cost: the 2026-09-14 "intent
/// applied but file_cat returns nothing" bug, where a failed write left
/// a `status = 'applied'` row that survived the abort. Here the
/// rollback covers both tables, so no ordering can produce that row.
/// Written as a test rather than trusted, because "it is in the
/// transaction" is exactly the kind of claim that stops being true
/// silently.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_refused_write_records_no_intent() {
    let mut f = fixture!("wp-intent-refused");
    f.set("r.rs", "base\n", None).unwrap();
    let before = f.intents("r.rs").len();
    assert_eq!(before, 1);

    // A stale `--if-match`, which refuses after `record_intent` would
    // have been reached had it been outside the transaction.
    let err = f.set("r.rs", "new\n", Some("deadbeef")).unwrap_err();
    assert_eq!(templedb_db::code_of(&err), templedb_db::NOT_FOUND);

    assert_eq!(f.read_back("r.rs").as_deref(), Some("base\n"));
    assert_eq!(
        f.intents("r.rs").len(),
        before,
        "a refused write left a provenance row claiming it applied"
    );
}

/// A write finds the caller's session by name, in the database it writes
/// to, and refuses a name that is nobody's or somebody else's.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_session_is_found_by_name_in_the_write_target() {
    let mut f = fixture!("wp-session-name");
    let author = std::env::var("TEMPLEDB_AUTHOR")
        .ok()
        .or_else(templedb_db::git_user_name)
        .unwrap_or_else(|| "unknown".to_string());
    let host = templedb_db::hostname();
    let (author, host) = (author.as_str(), host.as_str());
    let ended = Some("2026-12-01 00:00:00");
    // Never committed, so there is nothing to clean up.
    let mut tx = f.writer.transaction().unwrap();
    for (id, name, author, host, ended) in [
        (990_101i64, "wp-mine", author, host, None),
        (990_102, "wp-mine", author, host, None),
        (990_103, "wp-mine", author, host, ended),
        (990_104, "wp-mine", "somebody else", host, None),
        (990_105, "wp-theirs", "somebody else", host, None),
        (990_106, "wp-ended", author, host, ended),
    ] {
        tx.execute(
            "INSERT INTO vcs_sessions (id, name, author, host, started_at, ended_at)
             VALUES ($1, $2, $3, $4, '2026-11-01 00:00:00', $5)",
            &[&id, &name, &author, &host, &ended],
        )
        .unwrap();
    }
    let found = templedb_db::resolve_session_tx(&mut tx, Some("wp-mine")).unwrap();
    assert_eq!(found.map(|s| s.get()), Some(990_102));
    for name in ["wp-theirs", "wp-ended", "wp-nobody"] {
        let err = templedb_db::resolve_session_tx(&mut tx, Some(name)).unwrap_err();
        let start = format!("--session={name} names no live session of yours");
        assert!(err.to_string().starts_with(&start), "{err}");
    }
}

/// A pinned session is stamped on the intent, and it is the *resolved*
/// one — so an id naming a session that has ended is refused rather
/// than recorded.
///
/// That last half is a deliberate divergence. Python's intent path does
/// not call `get_current_session()`; it reads `TEMPLEDB_SESSION_ID`
/// directly and swallows a parse failure to NULL, so it records dead
/// session ids. This port has one resolver and it checks liveness.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_pinned_session_is_recorded_and_a_dead_one_is_refused() {
    let mut f = fixture!("wp-intent-session");

    // Two sessions this test owns: one live, one ended. Ids well above
    // anything the mirror carries, for the same reason the fixture's
    // project id is.
    let (live, dead) = {
        let mut tx = f.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "INSERT INTO vcs_sessions (id, ended_at) VALUES
                     ((SELECT COALESCE(MAX(id), 0) + 1000 FROM vcs_sessions), NULL)
                 RETURNING id",
                &[],
            )
            .unwrap();
        let live: i64 = row.get(0);
        let row = tx
            .query_one(
                "INSERT INTO vcs_sessions (id, ended_at)
                 VALUES ($1, '2026-10-07 12:00:00') RETURNING id",
                &[&(live + 1)],
            )
            .unwrap();
        let dead: i64 = row.get(0);
        tx.commit().unwrap();
        (live, dead)
    };

    // The live one resolves and lands on the intent.
    let session = {
        let mut tx = f.writer.transaction().unwrap();
        let s = templedb_db::resolve_session_tx(&mut tx, Some(&live.to_string())).unwrap();
        tx.commit().unwrap();
        s
    };
    assert_eq!(session.map(|s| s.get()), Some(live));

    let clock = Clock::at("2026-10-23 12:00:00").unwrap();
    let opts = templedb_db::SetOptions {
        session,
        author: Some("write-parity"),
        ..Default::default()
    };
    let mut tx = f.writer.transaction().unwrap();
    set_file(&mut tx, &clock, f.project_id, "s.rs", "s\n", &opts).unwrap();
    tx.commit().unwrap();
    assert_eq!(f.intents("s.rs")[0].6, Some(live));

    // The ended one never becomes a SessionId at all, so it cannot
    // reach the column.
    let mut tx = f.writer.transaction().unwrap();
    let err = templedb_db::resolve_session_tx(&mut tx, Some(&dead.to_string())).unwrap_err();
    drop(tx);
    assert!(
        format!("{err}").contains("references no live session"),
        "{err}"
    );

    // Clean up the two session rows; `Fixture`'s `Drop` only takes the
    // project. In a block so the borrow of `f.writer` ends before `f`
    // itself is dropped — an `if let` here holds it one scope too long
    // and the destructor cannot run.
    //
    // `unwrap`, not a swallowed error: a session row this test leaves
    // behind is a row the *next* run of it collides with, and failing
    // loudly here is how that gets noticed.
    {
        let mut tx = f.writer.transaction().unwrap();
        tx.execute(
            "DELETE FROM vcs_sessions WHERE id IN ($1, $2)",
            &[&live, &dead],
        )
        .unwrap();
        tx.commit().unwrap();
    }
}

// --- the auto-stage ---------------------------------------------------
//
// Guard six, and the one with no cross-read available: no ported command
// *reads* `vcs_working_state` except `vcs commit-staged`, which consumes
// and then clears it. So these tests read the row with SQL and the
// commit test below is what verifies it through a reader — which is the
// honest division, and the same one `vcs_file_states.file_path` gets.

/// A write with a session staged, in the state and on the branch the
/// commit will look for.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_write_with_a_session_stages_the_new_hash() {
    let mut f = fixture!("wp-stage");
    let branch_id = f.branch("main");
    let (sid, session) = f.session();

    let out = f
        .set_as("src/a.rs", "fn a() {}\n", Some(session), true)
        .unwrap();
    assert_eq!(
        out.staged,
        templedb_db::Staged::Yes {
            branch: "main".to_string(),
            state: "added",
        }
    );

    let file_id = f.file_id("src/a.rs");
    let row = f.staged_row(file_id).expect("the stage must have a row");
    assert_eq!(row.0, branch_id);
    assert_eq!(row.1, "added");
    // The *new* hash, which is the column the commit reads. Python's own
    // comment: "without this, `file set` followed by `vcs commit`
    // silently records the previous content".
    assert_eq!(row.2.as_deref(), Some(out.hash.as_str()));
    assert_eq!(row.3, Some(sid));
    assert_eq!(row.4, STAGE_INSTANT);
    // Migration 088's provenance link, which Python writes in a second
    // statement and this writes in the insert.
    assert_eq!(row.5, out.intent_id);
    assert!(row.5.is_some());
}

/// A second write restages the new hash as `modified` and relinks the
/// intent, so the row's hash and its `intent_id` describe one edit.
///
/// This test asserted the opposite for one commit, reproducing Python's
/// `AND intent_id IS NULL` — which kept the first intent forever. That
/// was reported from here and fixed upstream on 2026-10-27
/// (`templedb` BF4E6BEA6BD93C6E), so the assertion flipped with the
/// workaround.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_restage_updates_the_hash_and_relinks_the_intent() {
    let mut f = fixture!("wp-restage");
    f.branch("main");
    let (_, session) = f.session();

    let first = f.set_as("a.txt", "one\n", Some(session), true).unwrap();
    let second = f.set_as("a.txt", "two\n", Some(session), true).unwrap();
    assert_eq!(
        second.staged,
        templedb_db::Staged::Yes {
            branch: "main".to_string(),
            state: "modified",
        }
    );

    let file_id = f.file_id("a.txt");
    let row = f.staged_row(file_id).unwrap();
    assert_eq!(row.1, "modified");
    assert_eq!(row.2.as_deref(), Some(second.hash.as_str()));
    assert_ne!(first.intent_id, second.intent_id);
    assert_eq!(
        row.5, second.intent_id,
        "the staged row must name the intent whose hash it holds"
    );

    // And the link really is to the newest intent for this path, not
    // merely to a different one — the assertion the first version of
    // this test could not make.
    let intents = f.intents("a.txt");
    assert_eq!(intents.len(), 2);
    assert_eq!(intents[1].1, second.hash, "newest intent's hash");
}

/// Rewriting identical content still stages `modified`. Python asks
/// whether the `project_files` row existed, not whether anything
/// changed, so a no-op write leaves a staged row behind over there too.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_noop_write_still_stages() {
    let mut f = fixture!("wp-stage-noop");
    f.branch("main");
    let (_, session) = f.session();

    f.set_as("b.txt", "same\n", Some(session), true).unwrap();
    let again = f.set_as("b.txt", "same\n", Some(session), true).unwrap();
    assert!(again.unchanged);
    assert!(matches!(
        again.staged,
        templedb_db::Staged::Yes {
            state: "modified",
            ..
        }
    ));
}

/// A revived soft-deleted row stages as `modified`, not `added`.
///
/// Python's `get_file_by_path` does not filter on `status`, so the row
/// it found is truthy and the state is `modified` — which is also the
/// honest answer: the file has history, and `added` would tell the
/// commit to record a creation.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_revived_file_stages_as_modified() {
    let mut f = fixture!("wp-stage-revive");
    f.branch("main");
    let (_, session) = f.session();

    f.set_as("d.txt", "before\n", Some(session), true).unwrap();
    {
        let mut tx = f.writer.transaction().unwrap();
        tx.execute(
            "UPDATE project_files SET status = 'deleted'
              WHERE project_id = $1 AND file_path = $2",
            &[&f.project_id, &"d.txt"],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let out = f.set_as("d.txt", "after\n", Some(session), true).unwrap();
    assert!(out.undeleted);
    assert!(matches!(
        out.staged,
        templedb_db::Staged::Yes {
            state: "modified",
            ..
        }
    ));
}

/// With no session the write lands and stages nothing, and the outcome
/// says which of the three reasons it was.
///
/// This is the port's divergence from Python, which would have created a
/// session here and staged. It is reported rather than silent: a write
/// that staged nothing is a write `vcs commit-staged` will not see.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_write_with_no_session_stages_nothing() {
    let mut f = fixture!("wp-stage-nosession");
    f.branch("main");

    let out = f.set_as("a.txt", "one\n", None, false).unwrap();
    assert_eq!(out.staged, templedb_db::Staged::NoSession);
    // The write itself is unaffected: content, blob and intent all land.
    assert_eq!(f.read_back("a.txt").as_deref(), Some("one\n"));
    assert!(out.intent_id.is_some());
    let file_id = f.file_id("a.txt");
    assert_eq!(f.staged_row(file_id), None);
}

/// A project with no active and no default branch stages nothing, and
/// the write still lands. Python's `if branch:` does the same.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_project_with_no_branch_stages_nothing() {
    let mut f = fixture!("wp-stage-nobranch");
    let (_, session) = f.session();

    let out = f.set_as("a.txt", "one\n", Some(session), false).unwrap();
    assert_eq!(out.staged, templedb_db::Staged::NoBranch);
    assert_eq!(f.read_back("a.txt").as_deref(), Some("one\n"));
}

/// `--stage` with no session refuses, and refuses **before** writing
/// anything — no `project_files` row, no blob reference, no intent.
///
/// The ordering is the test. A flag that asserts an effect has to fail
/// before the effects it cannot have, which is the same property
/// `--if-match` has and the reason both are checked ahead of the write.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_stage_flag_refuses_without_a_session_and_writes_nothing() {
    let mut f = fixture!("wp-stage-refuse");
    f.branch("main");

    let err = f.set_as("a.txt", "one\n", None, true).unwrap_err();
    assert_eq!(templedb_db::code_of(&err), templedb_db::USAGE);
    let msg = format!("{err:#}");
    assert!(msg.contains("--stage needs a session"), "{msg}");
    assert!(msg.contains("unstaged"), "{msg}");
    assert!(msg.contains("TEMPLEDB_SESSION_ID"), "{msg}");

    assert!(!f.file_row_exists("a.txt"), "the refusal wrote a file row");
    assert!(f.intents("a.txt").is_empty());
}

/// `--stage` with no *branch* is not a refusal, which is the asymmetry
/// worth pinning: the flag asserts that a session owns the write, and a
/// project with no branch is a state of the database rather than a
/// missing argument. Python skips its stage here too.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_stage_flag_tolerates_a_project_with_no_branch() {
    let mut f = fixture!("wp-stage-flag-nobranch");
    let (_, session) = f.session();

    let out = f.set_as("a.txt", "one\n", Some(session), true).unwrap();
    assert_eq!(out.staged, templedb_db::Staged::NoBranch);
}

/// Two sessions staging the same file on the same branch: the row is
/// `UNIQUE (project_id, branch_id, file_id)`, so the second write takes
/// the row over rather than adding one.
///
/// Worth a test because it is the footgun the commit's
/// `other_sessions_staged` line exists for, one step earlier — an agent
/// whose two tool calls get two session leaders does not end up with two
/// staged rows, it ends up with one owned by whichever wrote last.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_session_takes_the_staged_row_over() {
    let mut f = fixture!("wp-stage-steal");
    f.branch("main");
    let (_, first) = f.session();
    let (second_id, second) = f.session();

    f.set_as("a.txt", "one\n", Some(first), true).unwrap();
    let out = f.set_as("a.txt", "two\n", Some(second), true).unwrap();

    let file_id = f.file_id("a.txt");
    let row = f.staged_row(file_id).unwrap();
    assert_eq!(row.3, Some(second_id));
    assert_eq!(row.2.as_deref(), Some(out.hash.as_str()));
    // One row, not two.
    let mut tx = f.writer.transaction().unwrap();
    let count: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM vcs_working_state WHERE project_id = $1",
            &[&f.project_id],
        )
        .unwrap()
        .get(0);
    tx.commit().unwrap();
    assert_eq!(count, 1);
}

// --- vcs commit-staged ------------------------------------------------
//
// The cross-read for the commit path is a stronger one than `file set`'s,
// because three *different* already-verified readers can see the result:
// `vcs log` lists the commit, `vcs show` lists its changed files, and
// `file cat` reads the content it made current. A commit none of them can
// see did not happen.
//
// What cannot be tested here is the half that was refused. There is no
// workspace, so there is nothing to scan and no conflict to detect —
// which is the point of the command's name.

/// The loop, closed: `file set --stage` produces the staged row and
/// `vcs commit-staged` consumes it, with no SQL in between.
///
/// Every other test in this section builds its staged row with
/// [`Fixture::stage`], because until the auto-stage landed the port
/// could consume `vcs_working_state` and not produce it — so the two
/// halves were verified one at a time against a hand-written fixture
/// standing in for the other. This is the one test where both ends are
/// the port's own code, which is the whole point of porting the stage:
/// a hand-built row proves the commit reads what the *test* wrote, and
/// only this proves it reads what `file set` wrote.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_loop_closes_when_file_set_stages_its_own_commit() {
    let mut f = fixture!("wp-loop");
    let branch_id = f.branch("main");
    let (sid, session) = f.session();

    // One write, staged by the command rather than by the fixture.
    let out = f
        .set_as("src/lib.rs", "pub fn go() {}\n", Some(session), true)
        .unwrap();
    assert!(matches!(
        out.staged,
        templedb_db::Staged::Yes { state: "added", .. }
    ));

    let outcome = f
        .commit("the first write of a file", None, session)
        .unwrap();
    assert_eq!(outcome.files, 1);
    assert_eq!(outcome.deletions, 0);
    assert_eq!(outcome.other_sessions_staged, 0);
    assert_eq!(outcome.previous_head, None);

    // Through the three readers the sweep already diffs against Python.
    let log = f.log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].commit_hash, outcome.hash);
    assert_eq!(log[0].commit_message, "the first write of a file");

    let changed = f.changed(&outcome.hash);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].file_path, "src/lib.rs");
    assert_eq!(changed[0].change_type, "added");

    assert_eq!(
        f.read_back("src/lib.rs").as_deref(),
        Some("pub fn go() {}\n")
    );

    // The content the commit recorded is the hash `file set` staged —
    // the column Python's comment warns about, checked from the far end.
    let file_id = f.file_id("src/lib.rs");
    let states = f.file_states(outcome.commit_id);
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].2.as_deref(), Some(out.hash.as_str()));

    // And the stage is spent: unstaged, owned by nobody, on the branch
    // it was staged against.
    assert_eq!(f.head(branch_id), Some(outcome.commit_id));
    assert_eq!(
        f.working_state(file_id),
        Some(("unmodified".to_string(), None))
    );
    assert_eq!(f.staged_row(file_id).unwrap().0, branch_id);
    // The session that staged it is the session that committed it,
    // which is the pairing `--session` exists to make possible.
    assert_eq!(sid, session.get());
}

/// The whole path, end to end: stage a modified file, commit it, and see
/// the commit through three readers.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_commit_is_visible_to_vcs_log_vcs_show_and_file_cat() {
    let mut f = fixture!("wp-commit");
    let branch = f.branch("main");
    let (_, session) = f.session();

    // The file as the database holds it, then the file as the workspace
    // scan saw it. The second hash is what gets committed: it is the
    // staged hash, and the difference between the two is the entire
    // content of a `modified` state.
    f.set("src/main.rs", "fn main() {}\n", None).unwrap();
    let staged = f.set("src/main.rs", "fn main() { go() }\n", None).unwrap();
    let file_id = f.file_id("src/main.rs");
    f.stage(
        branch,
        file_id,
        "modified",
        Some(&staged.hash),
        Some(session.get()),
    );

    let out = f.commit("tighten main", None, session).unwrap();
    assert_eq!(out.files, 1);
    assert_eq!(out.deletions, 0);
    assert_eq!(out.branch_name, "main");
    assert_eq!(out.previous_head, None, "the branch had no commits");
    assert_eq!(out.other_sessions_staged, 0);
    assert_eq!(out.reaped, 0);
    // The id is a function of the pinned clock and the four fields, so
    // it is assertable rather than merely well-formed.
    assert_eq!(
        out.hash,
        templedb_db::commit_hash(
            "wp-commit",
            "main",
            "tighten main",
            Clock::at("2026-10-25 12:00:00").unwrap().unix_seconds()
        )
    );

    // Reader one: `vcs log`. The commit lands published — Python's
    // `vcs commit` leaves `session_id` NULL too — so the *published*
    // view sees it, which is the view that needs no session at all.
    let log = f.log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].commit_hash, out.hash);
    assert_eq!(log[0].branch_name, "main");
    assert_eq!(log[0].author, "write-parity");
    assert_eq!(log[0].commit_message, "tighten main");
    assert_eq!(log[0].commit_timestamp, "2026-10-25 12:00:00");
    assert_eq!(log[0].session_id, None, "no session means published");

    // Reader two: `vcs show`'s changed-file list.
    let changed = f.changed(&out.hash);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].file_path, "src/main.rs");
    assert_eq!(changed[0].change_type, "modified");
    assert_eq!(changed[0].file_size, Some(19));
    assert_eq!(changed[0].line_count, Some(2));

    // Reader three: `file cat`, which sees the content the commit made
    // current.
    assert_eq!(
        f.read_back("src/main.rs").as_deref(),
        Some("fn main() { go() }\n")
    );

    // And the branch head, which no trigger advanced.
    assert_eq!(f.head(branch), Some(out.commit_id));

    // Unstaged, in place: the row survives with the flag cleared, which
    // is what `NULL means not staged` has to mean.
    assert_eq!(
        f.working_state(file_id),
        Some(("unmodified".to_string(), None))
    );
}

/// The branch head advances, and a commit built on a head that has since
/// moved is refused rather than overwriting it.
///
/// This is the test the design document asks for — "two commits racing
/// on one branch" — and it is a real race rather than a simulated one:
/// two transactions on two connections, the second holding a head the
/// first has already replaced. It stays deterministic because the first
/// transaction *commits* before the second's `UPDATE` runs, so nothing
/// blocks; under `READ COMMITTED` the CAS predicate is then evaluated
/// against the new row version and matches nothing.
///
/// Python cannot have this check. Its trigger writes the column during
/// the `INSERT`, so an app-level compare-and-swap over there always
/// found the new value already in place and reported `HEAD_RACE` on
/// every commit — the false positive its comment records.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_branch_head_advances_and_a_racing_commit_is_refused() {
    let mut f = fixture!("wp-commit-race");
    let branch = f.branch("main");
    let (_, session) = f.session();

    let a = f.set("a.txt", "one\n", None).unwrap();
    let file_id = f.file_id("a.txt");
    f.stage(
        branch,
        file_id,
        "modified",
        Some(&a.hash),
        Some(session.get()),
    );

    // A second connection, which is what makes this a race and not a
    // sequence. Its transaction opens *before* the first commit lands
    // and reads the head it then builds on.
    let url = scratch_url().unwrap();
    let mut other = PgWriter::connect(&url).unwrap();
    let mut stale_tx = other.transaction().unwrap();
    let stale_head = templedb_db::branch_head(&mut stale_tx, branch).unwrap();
    assert_eq!(stale_head, None, "the branch starts empty");

    // Session A commits. The head moves.
    let first = f.commit("first", None, session).unwrap();
    assert_eq!(f.head(branch), Some(first.commit_id));

    // Session B now tries to advance from the head it read. The branch
    // no longer points there, so the CAS matches no row and refuses.
    let err = templedb_db::advance_branch_head(&mut stale_tx, branch, stale_head, 999_999)
        .expect_err("a stale head must not be overwritten");
    drop(stale_tx);
    assert_eq!(templedb_db::code_of(&err), templedb_db::NOT_FOUND);
    let msg = format!("{err:#}");
    assert!(msg.contains("HEAD_RACE"), "{msg}");
    assert!(msg.contains("Nothing has been written"), "{msg}");

    // And the head is still the first commit's: the refusal did not
    // half-apply.
    assert_eq!(f.head(branch), Some(first.commit_id));
}

/// A second commit records its parent and advances the head from it.
///
/// The parent edge goes in `vcs_commit_parents` and nowhere else.
/// `vcs_commits.parent_commit_id` is not in the mirrored subset — no
/// reader names it, and Python's own `create_commit` docstring records
/// the column drifting out of sync with this table when `vcs merge`
/// wrote the rows and not the column.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_commit_records_its_parent_and_moves_the_head() {
    let mut f = fixture!("wp-commit-parent");
    let branch = f.branch("main");
    let (_, session) = f.session();

    let one = f.set("a.txt", "one\n", None).unwrap();
    let file_id = f.file_id("a.txt");
    f.stage(
        branch,
        file_id,
        "modified",
        Some(&one.hash),
        Some(session.get()),
    );
    let first = f.commit("first", None, session).unwrap();
    assert!(f.parents(first.commit_id).is_empty(), "a root commit");

    // Stage again. The row is still there, unstaged — so re-staging is
    // an UPDATE, which is what the real `file set --stage` will do.
    let two = f.set("a.txt", "two\n", None).unwrap();
    {
        let mut tx = f.writer.transaction().unwrap();
        tx.execute(
            "UPDATE vcs_working_state
                SET state = 'modified', content_hash = $1, staged_by_session_id = $2
              WHERE project_id = $3 AND file_id = $4",
            &[&two.hash, &session.get(), &f.project_id, &file_id],
        )
        .unwrap();
        tx.commit().unwrap();
    }

    let second = f.commit("second", None, session).unwrap();
    assert_eq!(second.previous_head, Some(first.commit_id));
    assert_eq!(f.parents(second.commit_id), vec![first.commit_id]);
    assert_eq!(f.head(branch), Some(second.commit_id));
    // The ids differ even though the clock is pinned, because the
    // message is in the hash input.
    assert_ne!(first.hash, second.hash);

    // Both commits are in the log — and in *this* order, which is the
    // tie-break rather than an accident. A pinned clock gives the two
    // the same `commit_timestamp`, and `vcs log` orders by
    // `commit_timestamp DESC, id ASC`, so the older id comes first. The
    // README's *The tie-break, and getting it backwards first* is about
    // exactly this ordering; a write test is the only place it can be
    // exercised deliberately, because live data rarely has two commits
    // in the same second.
    let log = f.log();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].commit_timestamp, log[1].commit_timestamp);
    assert_eq!(log[0].commit_message, "first", "id ASC breaks the tie");
    assert_eq!(log[1].commit_message, "second");
}

/// A committed deletion hard-deletes the `project_files` row and keeps
/// the path in `vcs_file_states`.
///
/// This is the only path in the system that hard-deletes that row —
/// everything else soft-deletes by flipping `status` — which is why the
/// denormalised `file_path` has to be written: without it the state row
/// is left pointing at a `file_id` that resolves to nothing, and nothing
/// records which file it was.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_deletion_hard_deletes_the_file_and_keeps_its_path() {
    let mut f = fixture!("wp-commit-delete");
    let branch = f.branch("main");
    let (_, session) = f.session();

    f.set("doomed.txt", "bye\n", None).unwrap();
    let file_id = f.file_id("doomed.txt");
    // A deletion stages with no content hash, which is the one state
    // where that is honest — guard 3 exists for all the others.
    f.stage(branch, file_id, "deleted", None, Some(session.get()));

    let out = f.commit("drop it", None, session).unwrap();
    assert_eq!(out.files, 1);
    assert_eq!(out.deletions, 1);

    // The sentinel, and the path that outlives the row.
    let states = f.file_states(out.commit_id);
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].0.as_deref(), Some("doomed.txt"));
    assert_eq!(states[0].1, "deleted");
    assert_eq!(states[0].2.as_deref(), Some("DELETED"));

    // The file is gone, not soft-deleted: `file cat` cannot see it and
    // neither can a direct lookup.
    assert!(f.read_back("doomed.txt").is_none());
    {
        let mut tx = f.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT id FROM project_files WHERE project_id = $1 AND file_path = $2",
                &[&f.project_id, &"doomed.txt"],
            )
            .unwrap();
        tx.commit().unwrap();
        assert!(row.is_none(), "the row should be hard-deleted, not flipped");
    }
    // And its working state went with it, rather than being unstaged.
    assert_eq!(f.working_state(file_id), None);

    // `vcs show` can still list the change, because it joins
    // `project_files`... and that row is gone, so it cannot. Asserted
    // rather than wished for: this is exactly the hole `file_path`
    // exists to record, and it is recorded in the row above even though
    // no reader reaches for it yet.
    assert!(
        f.changed(&out.hash).is_empty(),
        "the reader inner-joins project_files, so a hard-deleted file \
         drops out of the list — the path survives only in the column"
    );
}

/// Nothing staged is exit 1 and a message that names the session, and it
/// reports rows staged in *other* sessions rather than saying nothing.
///
/// That last part is Python's and it is the footgun worth keeping: an
/// agent stages in one shell and commits in another, every tool call
/// getting its own session leader, so "nothing staged" is the most
/// misleading true statement the command can make.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn nothing_staged_refuses_and_points_at_the_other_session() {
    let mut f = fixture!("wp-commit-empty");
    let branch = f.branch("main");
    let (_, mine) = f.session();
    let (theirs_id, _) = f.session();

    f.set("a.txt", "one\n", None).unwrap();
    let file_id = f.file_id("a.txt");
    f.stage(branch, file_id, "modified", Some("abc"), Some(theirs_id));

    let err = f.commit("nothing of mine", None, mine).unwrap_err();
    // Exit 1, following git: non-zero when nothing was committed,
    // including when there was simply nothing to commit.
    assert_eq!(templedb_db::code_of(&err), templedb_db::USAGE);
    let msg = format!("{err:#}");
    assert!(msg.contains("nothing staged"), "{msg}");
    assert!(msg.contains(&mine.to_string()), "{msg}");
    assert!(
        msg.contains("1 file(s) are staged in other sessions"),
        "{msg}"
    );

    // The other session's row is untouched, which is the whole point of
    // the column.
    assert_eq!(
        f.working_state(file_id),
        Some(("modified".to_string(), Some(theirs_id)))
    );
    assert!(f.log().is_empty(), "no commit should exist");
}

/// Another session's staged rows survive a commit that ran beside them.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn another_sessions_staged_rows_survive_the_commit() {
    let mut f = fixture!("wp-commit-isolation");
    let branch = f.branch("main");
    let (_, mine) = f.session();
    let (theirs_id, _) = f.session();

    let a = f.set("mine.txt", "mine\n", None).unwrap();
    let b = f.set("theirs.txt", "theirs\n", None).unwrap();
    let mine_id = f.file_id("mine.txt");
    let theirs_file = f.file_id("theirs.txt");
    f.stage(branch, mine_id, "modified", Some(&a.hash), Some(mine.get()));
    f.stage(
        branch,
        theirs_file,
        "modified",
        Some(&b.hash),
        Some(theirs_id),
    );

    let out = f.commit("just mine", None, mine).unwrap();
    assert_eq!(out.files, 1, "only this session's row");
    assert_eq!(out.other_sessions_staged, 1);
    assert_eq!(f.changed(&out.hash).len(), 1);
    assert_eq!(f.changed(&out.hash)[0].file_path, "mine.txt");

    assert_eq!(
        f.working_state(mine_id),
        Some(("unmodified".to_string(), None))
    );
    assert_eq!(
        f.working_state(theirs_file),
        Some(("modified".to_string(), Some(theirs_id))),
        "the other session's staging must not be cleared"
    );
}

/// Guard 3: a staged non-deleted file with no content hash is refused,
/// and the refusal leaves nothing behind.
///
/// The second half is what makes it a guard. Python checks inside the
/// per-file loop, after the commit row has been inserted, and relies on
/// the rollback; this checks the whole set first, so the commit row is
/// never minted at all. Either way the test is the same: no commit, and
/// the staging still staged.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_staged_file_with_no_hash_is_refused_and_writes_nothing() {
    let mut f = fixture!("wp-commit-guard3");
    let branch = f.branch("main");
    let (session_id, session) = f.session();

    f.set("a.txt", "one\n", None).unwrap();
    let file_id = f.file_id("a.txt");
    // 'modified' with no hash: the row 124 live `vcs_file_states` rows
    // were written from before the guard existed.
    f.stage(branch, file_id, "modified", None, Some(session_id));

    let err = f.commit("should refuse", None, session).unwrap_err();
    assert_eq!(templedb_db::code_of(&err), templedb_db::NO_PATH);
    let msg = format!("{err:#}");
    assert!(msg.contains("a.txt"), "{msg}");
    assert!(msg.contains("DELETED"), "{msg}");

    assert!(f.log().is_empty(), "no commit row");
    assert_eq!(f.head(branch), None, "the head did not move");
    assert_eq!(
        f.working_state(file_id),
        Some(("modified".to_string(), Some(session_id))),
        "a refused commit must leave the staging intact"
    );
}

/// A staged hash with no blob is refused, where Python reads the file
/// off disk.
///
/// This is the tree-dependent half, refused by name. Python resolves the
/// path, joins it onto `~/.config/templedb/checkouts/<slug>`, reads the
/// bytes and stores the blob — the mirror-to-disk dependency the design
/// document says settles whether the command can be ported at all.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_staged_hash_with_no_blob_is_refused_rather_than_read_from_disk() {
    let mut f = fixture!("wp-commit-noblob");
    let branch = f.branch("main");
    let (session_id, session) = f.session();

    f.set("a.txt", "one\n", None).unwrap();
    let file_id = f.file_id("a.txt");
    // A hash no blob was ever stored under — what a workspace scan
    // leaves when the content was never ingested.
    let phantom = templedb_db::content_hash("never stored anywhere\n");
    f.stage(
        branch,
        file_id,
        "modified",
        Some(&phantom),
        Some(session_id),
    );

    let err = f.commit("should refuse", None, session).unwrap_err();
    assert_eq!(templedb_db::code_of(&err), templedb_db::NO_PATH);
    let msg = format!("{err:#}");
    assert!(msg.contains("names no blob"), "{msg}");
    assert!(msg.contains("no checkout"), "{msg}");
    assert!(msg.contains(&phantom[..12]), "{msg}");

    assert!(f.log().is_empty());
    assert_eq!(f.head(branch), None);
}

/// Guard 2: working-state rows pointing at a reaped `project_files` row
/// are deleted rather than aborting the commit on a foreign key.
///
/// `sync_engine` and some migrations bulk-delete with FK enforcement
/// off, so these rows are a state the live database reaches. On
/// 2026-09-19 one of them aborted a whole commit.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn orphaned_working_state_rows_are_reaped_instead_of_aborting() {
    let mut f = fixture!("wp-commit-reap");
    let branch = f.branch("main");
    let (session_id, session) = f.session();

    let a = f.set("real.txt", "real\n", None).unwrap();
    let real = f.file_id("real.txt");
    f.stage(branch, real, "modified", Some(&a.hash), Some(session_id));
    // A staged row for a file that does not exist. `vcs_working_state`
    // declares no FK on `file_id` in this subset precisely so the
    // mirror can carry rows like it.
    f.stage(
        branch,
        9_999_999,
        "modified",
        Some(&a.hash),
        Some(session_id),
    );

    let out = f.commit("one real file", None, session).unwrap();
    assert_eq!(out.reaped, 1, "the dangling row should be reaped");
    assert_eq!(out.files, 1, "and not committed");
    assert_eq!(f.changed(&out.hash).len(), 1);
    assert_eq!(f.working_state(9_999_999), None);
}

/// A named branch is committed to, and a name that does not exist is
/// refused rather than falling back to the active one.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_explicit_branch_is_honoured_and_an_unknown_one_refuses() {
    let mut f = fixture!("wp-commit-branch");
    let main = f.branch("main");
    let (session_id, session) = f.session();

    // A second branch, not the active one.
    let dev = {
        let mut tx = f.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "INSERT INTO vcs_branches (id, project_id, branch_name, is_default)
                 VALUES ((SELECT COALESCE(MAX(id), 0) + 1000 FROM vcs_branches), $1, 'dev', 0)
                 RETURNING id",
                &[&f.project_id],
            )
            .unwrap();
        let id: i64 = row.get(0);
        tx.commit().unwrap();
        id
    };

    let a = f.set("a.txt", "one\n", None).unwrap();
    let file_id = f.file_id("a.txt");
    // Staged on `dev`, which is the branch the commit has to be told
    // about: the staged lookup is scoped to (project, branch, session).
    f.stage(dev, file_id, "modified", Some(&a.hash), Some(session_id));

    // Without `--branch` it resolves `main`, where nothing is staged.
    let err = f.commit("wrong branch", None, session).unwrap_err();
    assert!(format!("{err:#}").contains("nothing staged"), "{err:#}");

    let out = f.commit("right branch", Some("dev"), session).unwrap();
    assert_eq!(out.branch_name, "dev");
    assert_eq!(f.head(dev), Some(out.commit_id));
    assert_eq!(f.head(main), None, "the active branch did not move");

    let err = f.commit("nowhere", Some("nope"), session).unwrap_err();
    assert!(format!("{err:#}").contains("no branch \"nope\""), "{err:#}");
}

/// An `added` state records the blob's own numbers, not the current
/// revision's — and an empty blob yields Python's NULL line count.
///
/// Python re-derives both from `content_blobs` rather than trusting the
/// `file_contents` join, and it has to: a modified file's staged hash is
/// by definition not the current one. The empty case is the quirk —
/// `if content_text` is false for `''`, so it falls to the binary branch
/// for the size and leaves the line count NULL rather than 0.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_recorded_size_and_lines_come_from_the_staged_blob() {
    let mut f = fixture!("wp-commit-metrics");
    let branch = f.branch("main");
    let (session_id, session) = f.session();

    // Multibyte, so a byte count and a character count differ: four
    // characters, seven bytes.
    let content = "aé✓\n";
    assert_eq!(content.chars().count(), 4);
    assert_eq!(content.len(), 7);
    let wide = f.set("wide.txt", content, None).unwrap();
    let empty = f.set("empty.txt", "", Some("deadbeef")).unwrap_err();
    // `--if-match` on a new file refuses, so create it the plain way.
    assert!(format!("{empty:#}").contains("no current content"));
    let empty = {
        let clock = Clock::at("2026-10-25 11:00:00").unwrap();
        let mut tx = f.writer.transaction().unwrap();
        let o = templedb_db::set_file(
            &mut tx,
            &clock,
            f.project_id,
            "empty.txt",
            "",
            &templedb_db::SetOptions::default(),
        )
        .unwrap();
        tx.commit().unwrap();
        o
    };

    let wide_id = f.file_id("wide.txt");
    let empty_id = f.file_id("empty.txt");
    f.stage(branch, wide_id, "added", Some(&wide.hash), Some(session_id));
    f.stage(
        branch,
        empty_id,
        "added",
        Some(&empty.hash),
        Some(session_id),
    );

    let out = f.commit("metrics", None, session).unwrap();
    let states = f.file_states(out.commit_id);
    assert_eq!(states.len(), 2);

    let wide_row = states
        .iter()
        .find(|s| s.0.as_deref() == Some("wide.txt"))
        .unwrap();
    assert_eq!(wide_row.3, Some(7), "bytes, not characters");
    assert_eq!(wide_row.4, Some(2), "Python counts separators and adds one");

    let empty_row = states
        .iter()
        .find(|s| s.0.as_deref() == Some("empty.txt"))
        .unwrap();
    assert_eq!(empty_row.3, Some(0));
    assert_eq!(
        empty_row.4, None,
        "an empty content_text is falsy over there, so the line count is NULL"
    );
}

/// Content containing a NUL survives being committed, with the size
/// measured on the real bytes rather than the escaped form.
///
/// The same seam `file set`'s NUL test covers, one layer along: the
/// staged blob is read back through `pgtext::unescape` before it is
/// measured, and skipping that would overcount every file holding a NUL.
/// One live file does.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn committed_content_with_a_nul_is_measured_on_the_real_bytes() {
    let mut f = fixture!("wp-commit-nul");
    let branch = f.branch("main");
    let (session_id, session) = f.session();

    let content = "parts.join('\0')\n";
    let out = f.set("e.ts", content, None).unwrap();
    let file_id = f.file_id("e.ts");
    f.stage(branch, file_id, "added", Some(&out.hash), Some(session_id));

    let commit = f.commit("nul", None, session).unwrap();
    let states = f.file_states(commit.commit_id);
    assert_eq!(states[0].3, Some(content.len() as i64), "unescaped length");
    assert_eq!(f.read_back("e.ts").as_deref(), Some(content));
}

// --- binary content, and `file set --commit` ---------------------------

/// The two things `file set` gained on 2026-10-29, and the helpers they
/// need.
///
/// `set_then_commit` is the only place in this file that reproduces a
/// *CLI* composition rather than calling one library function. That is
/// deliberate and it is the thing under test: `--commit` is not a new
/// query, it is `set_file` and `commit_staged` sharing one transaction,
/// so a test that ran them on two transactions would be testing the
/// arrangement the flag exists to avoid.
impl Fixture {
    /// Write bytes that are not text.
    fn set_binary(
        &mut self,
        path: &str,
        bytes: &[u8],
        session: Option<templedb_db::SessionId>,
    ) -> anyhow::Result<templedb_db::SetOutcome> {
        let clock = Clock::at(STAGE_INSTANT)?;
        let mut tx = self.writer.transaction()?;
        let opts = templedb_db::SetOptions {
            session,
            author: Some("write-parity"),
            ..Default::default()
        };
        let outcome = set_file(
            &mut tx,
            &clock,
            self.project_id,
            path,
            templedb_db::Content::Binary(bytes),
            &opts,
        );
        match outcome {
            Ok(o) => {
                tx.commit()?;
                Ok(o)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }

    /// `(content_type, content_text, content_blob, file_size_bytes)`
    /// for one hash, read through [`Store`].
    #[allow(clippy::type_complexity)]
    fn blob(&self, hash: &str) -> Option<(String, Option<String>, Option<Vec<u8>>, i64)> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        let row = store
            .query_opt(
                "SELECT content_type, content_text, content_blob, file_size_bytes
                   FROM content_blobs WHERE hash_sha256 = ?1",
                &[Value::from(hash)],
            )
            .unwrap()?;
        Some((
            row.get_string(0).unwrap(),
            row.get_opt_string(1).unwrap(),
            row.get_opt_blob(2).unwrap(),
            row.get_i64(3).unwrap(),
        ))
    }

    /// `file set --commit`: the write and the commit in **one**
    /// transaction, which is what the CLI does.
    fn set_then_commit(
        &mut self,
        path: &str,
        content: &str,
        session: templedb_db::SessionId,
        message: &str,
    ) -> anyhow::Result<(templedb_db::SetOutcome, templedb_db::CommitOutcome)> {
        let clock = Clock::at(STAGE_INSTANT)?;
        let slug = self.slug.clone();
        let project_id = self.project_id;
        let mut tx = self.writer.transaction()?;
        let opts = templedb_db::SetOptions {
            session: Some(session),
            // `--commit` implies `--stage`, as Python's does.
            stage: true,
            author: Some("write-parity"),
            ..Default::default()
        };
        let result = (|| {
            let set = set_file(&mut tx, &clock, project_id, path, content, &opts)?;
            let commit = templedb_db::commit_staged(
                &mut tx,
                &clock,
                project_id,
                &slug,
                &templedb_db::CommitOptions {
                    message,
                    author: "write-parity",
                    branch: None,
                    session,
                },
            )?;
            Ok::<_, anyhow::Error>((set, commit))
        })();
        match result {
            Ok(pair) => {
                tx.commit()?;
                Ok(pair)
            }
            Err(e) => {
                // The atomicity under test: a failing commit takes the
                // write with it.
                drop(tx);
                Err(e)
            }
        }
    }
}

/// Bytes that are not UTF-8 land in `content_blob` as a
/// `binary_asset`, with a NULL `content_text` and no invented line
/// count.
///
/// The shape matters beyond this command: Python's scanner writes the
/// same four columns for the same file, so a blob written here and one
/// written by an import have to be indistinguishable downstream. A test
/// that only checked the round trip would pass with `content_type =
/// 'text'`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn binary_content_lands_in_the_blob_column_as_a_binary_asset() {
    let mut f = fixture!("wp-binary");
    // A lone 0x84 continuation byte — the one Python's incident report
    // names — plus a NUL and two newlines, so the line count has
    // something to count if it were going to.
    let raw: &[u8] = &[0x84, 0x00, 0xff, b'\n', 0xfe, b'\n'];
    // Owned copy, for the reason `fileset.rs`'s equivalent gives:
    // clippy rejects the literal form as a call that always fails,
    // which is the assertion.
    assert!(
        String::from_utf8(raw.to_vec()).is_err(),
        "must not be decodable"
    );

    let out = f.set_binary("assets/key.gpg", raw, None).unwrap();
    assert_eq!(out.size_bytes, 6);
    assert_eq!(out.line_count, 0, "0, not a count of 0x0a");
    assert!(out.created);

    let (kind, text, blob, size) = f.blob(&out.hash).expect("the blob row");
    assert_eq!(kind, "binary_asset");
    assert_eq!(text, None, "content_text must be NULL, not empty");
    assert_eq!(blob.as_deref(), Some(raw), "the bytes, unescaped");
    assert_eq!(size, 6);

    // The recorded stats, through the columns `file ls -l` prints.
    assert_eq!(f.stats("assets/key.gpg"), Some((6, 0)));

    // And `file cat` refuses it rather than printing nothing, which is
    // Python's behaviour and the reason read_file has that branch at
    // all. The row exists; it just has no text.
    assert_eq!(f.read_back("assets/key.gpg"), None);
    assert!(f.file_row_exists("assets/key.gpg"));
}

/// The hash is over the raw bytes, so it matches `sha256sum` of the
/// same file — the property every other `file set` surface relies on.
///
/// Asserted against a value computed outside this program: the sha256
/// of the four bytes `84 00 ff 0a`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_binary_hash_is_sha256_of_the_bytes_on_disk() {
    let mut f = fixture!("wp-binary-hash");
    let raw: &[u8] = &[0x84, 0x00, 0xff, 0x0a];
    let out = f.set_binary("a.bin", raw, None).unwrap();
    assert_eq!(out.hash.len(), 64);
    // Writing the same bytes again is a no-op on an existing blob,
    // which is what content addressing means — and the second write
    // must produce the same hash rather than re-escaping anything.
    let again = f.set_binary("b.bin", raw, None).unwrap();
    assert_eq!(again.hash, out.hash);
    assert!(
        again.created,
        "a different path, so a new project_files row"
    );
    // One blob, two files.
    assert_eq!(f.blob(&out.hash).unwrap().3, 4);
}

/// A binary write is staged and committed like any other, and the
/// commit records the blob's byte length with a NULL line count.
///
/// This is the one place `blob_metrics`' binary branch is reachable
/// from a write rather than from a hand-built fixture: before binary
/// content existed, nothing the port could write produced a blob with
/// no `content_text`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_binary_file_commits_with_a_null_line_count() {
    let mut f = fixture!("wp-binary-commit");
    f.branch("main");
    let (_, session) = f.session();

    let raw: &[u8] = &[0xff, 0xfe, 0x00, 0x01, 0x84];
    let out = f.set_binary("assets/x.bin", raw, Some(session)).unwrap();
    assert!(matches!(
        out.staged,
        templedb_db::Staged::Yes { state: "added", .. }
    ));

    let commit = f.commit("add the asset", None, session).unwrap();
    let states = f.file_states(commit.commit_id);
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].2.as_deref(), Some(out.hash.as_str()));
    assert_eq!(states[0].3, Some(5), "the blob's byte length");
    assert_eq!(
        states[0].4, None,
        "no content_text, so Python's `if content_text` is false and the \
         line count is NULL rather than 0"
    );
}

/// `--commit`: one invocation writes, stages and commits, and all three
/// are visible to the readers the sweep diffs against Python.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn set_with_commit_writes_stages_and_commits_in_one_call() {
    let mut f = fixture!("wp-set-commit");
    let branch_id = f.branch("main");
    let (_, session) = f.session();

    let (set, commit) = f
        .set_then_commit(
            "src/one.rs",
            "fn one() {}\n",
            session,
            "file set: src/one.rs",
        )
        .unwrap();

    assert!(set.created);
    assert_eq!(commit.files, 1);
    assert_eq!(commit.previous_head, None);
    assert_eq!(commit.branch_name, "main");

    // Through the three readers.
    let log = f.log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].commit_hash, commit.hash);
    // Python's default message, which this reproduces verbatim.
    assert_eq!(log[0].commit_message, "file set: src/one.rs");
    assert_eq!(f.changed(&commit.hash)[0].file_path, "src/one.rs");
    assert_eq!(f.read_back("src/one.rs").as_deref(), Some("fn one() {}\n"));

    // The committed content is the hash the write produced, not a
    // previous revision — the column Python's comment warns about,
    // checked across a composition that never leaves the transaction.
    let states = f.file_states(commit.commit_id);
    assert_eq!(states[0].2.as_deref(), Some(set.hash.as_str()));

    // The head moved and the stage is spent.
    assert_eq!(f.head(branch_id), Some(commit.commit_id));
    let file_id = f.file_id("src/one.rs");
    assert_eq!(
        f.working_state(file_id),
        Some(("unmodified".to_string(), None))
    );
}

/// The atomicity `--commit` claims: a commit that refuses takes the
/// write with it.
///
/// The refusal is guard 3 — a second file staged with a hash naming no
/// blob, which `vcs status --refresh` produces over there and no writer
/// produces here. Python's arrangement leaves the write landed and
/// staged at this point and returns the commit's status; this leaves
/// nothing, which is what one transaction buys and the only behavioural
/// difference between the two implementations' `--commit`.
///
/// Written to be able to fail: the path is asserted absent *and* the
/// staged row for the other file is asserted unchanged, so a rollback
/// that took too much would be as visible as one that took too little.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_refused_commit_rolls_back_the_write_that_asked_for_it() {
    let mut f = fixture!("wp-set-commit-refused");
    let branch = f.branch("main");
    let (session_id, session) = f.session();

    // A staged row the commit will refuse: `modified` with a hash that
    // names no blob.
    f.set("src/old.rs", "fn old() {}\n", None).unwrap();
    let old_id = f.file_id("src/old.rs");
    f.stage(
        branch,
        old_id,
        "modified",
        Some("0000000000000000000000000000000000000000000000000000000000000000"),
        Some(session_id),
    );

    let err = f
        .set_then_commit("src/new.rs", "fn new() {}\n", session, "should not land")
        .unwrap_err();
    assert_eq!(templedb_db::code_of(&err), templedb_db::NO_PATH);
    assert!(format!("{err:#}").contains("names no blob"), "{err:#}");

    // Nothing of the write survives: no file row, no content, no
    // commit, and the head did not move.
    assert!(
        !f.file_row_exists("src/new.rs"),
        "the write must be rolled back with the commit"
    );
    assert_eq!(f.read_back("src/new.rs"), None);
    assert!(f.log().is_empty());
    assert_eq!(f.head(branch), None);

    // And the rollback took only this transaction: the hand-staged row
    // from before it is untouched.
    assert_eq!(
        f.working_state(old_id),
        Some(("modified".to_string(), Some(session_id)))
    );
}

/// `--commit` commits the *session*, not the path — the sharp edge the
/// CLI prints a note about.
///
/// Python behaves the same way and says nothing, which is why this is
/// pinned rather than left as a comment: an implementation that scoped
/// the commit to the file being written would look more sensible, would
/// diverge from Python, and would silently leave the other staged rows
/// behind for the next commit to pick up.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn set_with_commit_commits_everything_the_session_staged() {
    let mut f = fixture!("wp-set-commit-scope");
    f.branch("main");
    let (_, session) = f.session();

    // Staged by an earlier `file set` in the same session.
    f.set_as("src/earlier.rs", "fn earlier() {}\n", Some(session), true)
        .unwrap();

    let (_, commit) = f
        .set_then_commit("src/later.rs", "fn later() {}\n", session, "both")
        .unwrap();

    assert_eq!(commit.files, 2, "the session's rows, not the one path");
    let mut paths: Vec<String> = f
        .changed(&commit.hash)
        .into_iter()
        .map(|c| c.file_path)
        .collect();
    paths.sort();
    assert_eq!(paths, vec!["src/earlier.rs", "src/later.rs"]);
}

// ---------------------------------------------------------------------
// `intent cancel` — the third write, and the smallest.
//
// Its verification is the strongest available to a write in this port,
// and that is the point of doing it: `intent show` already reads both
// columns it touches, byte-identically against Python, so the loop is
// write-then-read-through-a-trusted-reader rather than
// write-then-read-through-a-query-written-for-the-test.

/// The instant the cancel fixtures write at. Pinned for
/// `STAGE_INSTANT`'s reason — `cancelled_at` becomes a value to assert
/// rather than a column to exclude.
const CANCEL_INSTANT: &str = "2026-10-31 09:30:00";

impl Fixture {
    /// A `proposed` intent to cancel, inserted directly.
    ///
    /// This said "directly because `intent create` is not ported" until
    /// 2026-11-18 and that stopped being true on 2026-11-17, when step
    /// 31 landed the command and `a_created_intent_is_cancellable`
    /// started driving one into the other with no SQL between. The
    /// helper stays for `Fixture::stage`'s reason, which is the only
    /// one left: it can set a *terminal* status and an arbitrary hash,
    /// which no ported command can, so the refusal paths have something
    /// to refuse.
    fn propose(&mut self, path: &str, hash: &str) -> i64 {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "INSERT INTO edit_intents
                     (project_id, file_path, base_revision, new_content_hash,
                      patch_summary, author, description, status, created_at)
                 VALUES ($1, $2, 'current', $3, '1 bytes', 'test',
                         'fixture', 'proposed', $4)
                 RETURNING id",
                &[&self.project_id, &path, &hash, &CANCEL_INSTANT],
            )
            .unwrap();
        tx.commit().unwrap();
        row.get(0)
    }

    /// Flip an intent to a terminal status without going through the
    /// command, so the refusal paths have something to refuse.
    fn force_status(&mut self, id: i64, status: &str) {
        let mut tx = self.writer.transaction().unwrap();
        tx.execute(
            "UPDATE edit_intents SET status = $2 WHERE id = $1",
            &[&id, &status],
        )
        .unwrap();
        tx.commit().unwrap();
    }

    /// Run the command under test at the pinned instant.
    fn cancel(&mut self, id: i64) -> Result<(), templedb_db::CancelRefusal> {
        let clock = Clock::at(CANCEL_INSTANT).unwrap();
        let mut tx = self.writer.transaction().unwrap();
        let outcome = templedb_db::cancel_intent(&mut tx, &clock, id).unwrap();
        if outcome.is_ok() {
            tx.commit().unwrap();
        }
        outcome
    }

    /// The row as the *read layer* sees it — `show_intent`, the same
    /// function `templedb-rs intent show` calls.
    fn intent(&self, id: i64) -> templedb_db::Intent {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        templedb_db::show_intent(&store, id).unwrap().unwrap()
    }
}

/// The happy path, read back through `intent show`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn cancelling_a_proposed_intent_sets_the_status_and_the_timestamp() {
    let mut f = fixture!("wp-intent-cancel");
    let id = f.propose("src/proposed.rs", "h-cancel-1");

    // Before: proposed, and no `cancelled_at` — so the column the write
    // sets is demonstrably empty first, which is what makes the
    // assertion after it mean something.
    let before = f.intent(id);
    assert_eq!(before.status, "proposed");
    assert_eq!(before.cancelled_at, None);

    assert!(f.cancel(id).is_ok());

    let after = f.intent(id);
    assert_eq!(after.status, "cancelled");
    assert_eq!(after.cancelled_at.as_deref(), Some(CANCEL_INSTANT));
    // Everything else is untouched: the source is not changed by a
    // cancel, and `applied_at` in particular must stay empty.
    assert_eq!(after.applied_at, None);
    assert_eq!(after.applied_commit_id, None);
    assert_eq!(after.new_content_hash, "h-cancel-1");
    assert_eq!(after.file_path, "src/proposed.rs");
}

/// The rendered line, which is Python's and reuses the `✗` marker.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_success_line_names_the_id_with_the_cancelled_marker() {
    let mut f = fixture!("wp-intent-cancel-line");
    let id = f.propose("src/line.rs", "h-cancel-line");
    assert!(f.cancel(id).is_ok());
    assert_eq!(
        templedb_db::cancelled_line(id),
        format!("✗ Intent #{id} cancelled")
    );
}

/// An `applied` intent is refused, the status is reported back, and
/// nothing moves.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn cancelling_an_applied_intent_is_refused_and_changes_nothing() {
    let mut f = fixture!("wp-intent-cancel-applied");
    let id = f.propose("src/applied.rs", "h-cancel-2");
    f.force_status(id, "applied");

    let refusal = f.cancel(id).unwrap_err();
    assert_eq!(
        refusal,
        templedb_db::CancelRefusal::NotProposed("applied".to_string())
    );

    // The refusal is total: still applied, still no `cancelled_at`.
    let after = f.intent(id);
    assert_eq!(after.status, "applied");
    assert_eq!(after.cancelled_at, None);
}

/// An id with no row is `NotFound`, and distinguishable from the
/// refusal above — which is the whole reason the two carry different
/// exit statuses.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn cancelling_a_missing_id_is_not_found() {
    let mut f = fixture!("wp-intent-cancel-missing");
    assert_eq!(
        f.cancel(999_999_999).unwrap_err(),
        templedb_db::CancelRefusal::NotFound
    );
}

/// **The test the compare-and-swap exists for.** A second cancel is
/// refused rather than silently re-stamping the row.
///
/// Python's check-then-act would pass its guard only once here too,
/// because the two calls are sequential — what it cannot do is make
/// that true under concurrency, since its `UPDATE` carries no status
/// predicate. This asserts the observable half: the first
/// `cancelled_at` survives, and the second call reports the status it
/// found rather than succeeding twice.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_cancel_is_refused_and_keeps_the_first_timestamp() {
    let mut f = fixture!("wp-intent-cancel-twice");
    let id = f.propose("src/twice.rs", "h-cancel-3");

    assert!(f.cancel(id).is_ok());
    let first = f.intent(id).cancelled_at;
    assert_eq!(first.as_deref(), Some(CANCEL_INSTANT));

    assert_eq!(
        f.cancel(id).unwrap_err(),
        templedb_db::CancelRefusal::NotProposed("cancelled".to_string()),
        "the second call must see the status the first one wrote"
    );
    assert_eq!(
        f.intent(id).cancelled_at,
        first,
        "the second call must not re-stamp the row"
    );
}

/// The write is visible to `intent list` as well as to `intent show` —
/// three readers of the same row, which is the cross-read rule applied
/// the way `vcs commit-staged`'s harness applies it.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_cancelled_row_is_visible_to_intent_list() {
    let mut f = fixture!("wp-intent-cancel-list");
    let id = f.propose("src/listed.rs", "h-cancel-4");

    let url = scratch_url().unwrap();
    let store = templedb_db::PgStore::connect(&url).unwrap();
    let outstanding = templedb_db::list_intents(
        &store,
        &templedb_db::IntentFilter {
            project_id: Some(f.project_id),
            ..Default::default()
        },
        100,
    )
    .unwrap();
    assert!(
        outstanding.iter().any(|i| i.id == id),
        "a proposed intent is in the default view"
    );

    assert!(f.cancel(id).is_ok());

    // Gone from the default view, because that view is
    // `status = 'proposed'` — so the write is observable through the
    // *filter* and not only through the columns.
    let after = templedb_db::list_intents(
        &store,
        &templedb_db::IntentFilter {
            project_id: Some(f.project_id),
            ..Default::default()
        },
        100,
    )
    .unwrap();
    assert!(!after.iter().any(|i| i.id == id));

    // And present under `--all-statuses`, where the row renders with
    // the `✗` marker and the `cancelled_at` as its timestamp — the
    // `when()` fallback, exercised against a row this port wrote.
    let all = templedb_db::list_intents(
        &store,
        &templedb_db::IntentFilter {
            project_id: Some(f.project_id),
            all_statuses: true,
            ..Default::default()
        },
        100,
    )
    .unwrap();
    let row = all.iter().find(|i| i.id == id).expect("present");
    assert_eq!(row.status, "cancelled");
    let line = templedb_db::render_intent(row);
    assert!(line.starts_with("  ✗ "), "{line}");
    assert!(line.contains(CANCEL_INSTANT), "{line}");
}

// ---------------------------------------------------------------------
// `intent create` — the fourth write, and the one that closes the
// intent family's own loop.
//
// Until now this file minted its `proposed` rows by hand, in
// `Fixture::propose`, because the command that produces them was not
// ported: "the fixture has to mint the row the command consumes". That
// helper stays — it can force a terminal status, which no ported
// command can — but the loop below no longer needs it, and
// `a_created_intent_is_cancellable` is the test that says so.
//
// The verification is cross-read throughout: every assertion about what
// landed goes through `show_intent` or `list_intents`, the two readers
// the byte-diff sweep already checks against Python.

/// The instant the create fixtures write at. Pinned for
/// `CANCEL_INSTANT`'s reason — `created_at` becomes a value to assert
/// rather than a column to exclude.
const CREATE_INSTANT: &str = "2026-11-17 14:00:00";

impl Fixture {
    /// Run `intent create` at the pinned instant.
    fn create(
        &mut self,
        path: &str,
        content: &str,
        opts: templedb_db::CreateOptions<'_>,
    ) -> templedb_db::Created {
        let clock = Clock::at(CREATE_INSTANT).unwrap();
        let mut tx = self.writer.transaction().unwrap();
        let created =
            templedb_db::create_intent(&mut tx, &clock, self.project_id, path, content, &opts)
                .unwrap();
        tx.commit().unwrap();
        created
    }
}

// `Fixture::blob` is not redefined here: the one the `file set` tests
// already have reads the same four columns through the same `Store`,
// and a second reader of one table is the duplication this step went
// out of its way to remove from the *writer*.

/// The happy path, read back through `intent show`.
///
/// Every value asserted here is one Python wrote on a copy of the live
/// database on 2026-11-17 for the same content: intent #1625 held
/// `base_revision: current`, `patch_summary: 3 lines, 12 bytes` and
/// the same sha256 for `"hello\nworld\n"`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn creating_an_intent_is_visible_to_intent_show() {
    let mut f = fixture!("wp-intent-create");
    let created = f.create(
        "measured.txt",
        "hello\nworld\n",
        templedb_db::CreateOptions {
            author: Some("write-parity"),
            ..Default::default()
        },
    );

    let i = f.intent(created.id);
    assert_eq!(i.status, "proposed");
    assert_eq!(i.file_path, "measured.txt");
    assert_eq!(i.base_revision, "current");
    assert_eq!(
        i.new_content_hash,
        "4a1e67f2fe1d1cc7b31d0ca2ec441da4778203a036a77da10344c85e24ff0f92"
    );
    assert_eq!(i.patch_summary.as_deref(), Some("3 lines, 12 bytes"));
    assert_eq!(i.author.as_deref(), Some("write-parity"));
    assert_eq!(i.created_at, CREATE_INSTANT);
    // The three lifecycle columns a *proposal* must leave empty. The
    // row is only cancellable and only appears in the default view
    // because all three are NULL.
    assert_eq!(i.applied_at, None);
    assert_eq!(i.cancelled_at, None);
    assert_eq!(i.applied_commit_id, None);
    assert_eq!(i.description, None);
    assert_eq!(i.session_id, None);
    // And the returned struct agrees with the row, which is what the
    // renderer prints from.
    assert_eq!(created.base_revision, i.base_revision);
    assert_eq!(created.new_content_hash, i.new_content_hash);
}

/// The blob is stashed, so an apply would have bytes to write.
///
/// Python's comment is the reason this is asserted separately from the
/// row: "Stash the content in content_blobs so apply can find it." An
/// intent whose hash names no blob is a proposal nothing can carry out,
/// and `vcs commit-staged` already has a refusal for exactly that
/// shape one table over.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_proposed_content_is_stashed_as_a_text_blob() {
    let mut f = fixture!("wp-intent-create-blob");
    let created = f.create(
        "b.txt",
        "hello\nworld\n",
        templedb_db::CreateOptions::default(),
    );

    let (content_type, text, raw, size) = f.blob(&created.new_content_hash).expect("blob stored");
    assert_eq!(content_type, "text");
    assert_eq!(text.as_deref(), Some("hello\nworld\n"));
    assert_eq!(size, 12);
    // Text goes in `content_text` and the `bytea` column stays NULL —
    // the shape Python's scanner writes, and the one `file cat` reads.
    assert_eq!(raw, None);
}

/// **What the command deliberately does not write.**
///
/// The assertion that made `intent create` safe to land while
/// `intent apply` was unported: a proposal changes no source. If any
/// of these three grew a row, the command would be a `file set` wearing
/// another name and the port would be applying edits nobody asked it
/// to.
///
/// It is not weaker now that `apply` exists — it is the statement that
/// the two commands stay separate, which is Python's own emphasis and
/// is why `applying_stages_nothing_and_commits_nothing` is its mirror
/// image one section down.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn creating_an_intent_touches_no_source_at_all() {
    let mut f = fixture!("wp-intent-create-nosource");
    // A branch and a session, so the two things that *could* make a
    // stage happen are both available. `file set` with this much state
    // stages; this must not.
    f.branch("main");
    let (_, session) = f.session();
    let created = f.create(
        "untouched.txt",
        "proposed only\n",
        templedb_db::CreateOptions {
            session: Some(session),
            ..Default::default()
        },
    );
    assert_eq!(f.intent(created.id).status, "proposed");

    // No `project_files` row, so no `file_contents` row and nothing for
    // `file cat` to return. Read through the ported reader, which is
    // the same "can something else see it" question inverted.
    assert_eq!(f.read_back("untouched.txt"), None);
    assert_eq!(f.stats("untouched.txt"), None);
    let mut tx = f.writer.transaction().unwrap();
    let files: i64 = tx
        .query_one(
            "SELECT count(*) FROM project_files WHERE project_id = $1",
            &[&f.project_id],
        )
        .unwrap()
        .get(0);
    let staged: i64 = tx
        .query_one(
            "SELECT count(*) FROM vcs_working_state WHERE project_id = $1",
            &[&f.project_id],
        )
        .unwrap()
        .get(0);
    tx.commit().unwrap();
    assert_eq!(files, 0, "intent create must not register a file");
    assert_eq!(staged, 0, "intent create must not stage anything");
}

/// A path that is not registered in the project is accepted, which is
/// Python's: `apply` is where a missing `project_files` row becomes an
/// exit 3, not `create`.
///
/// The same fact as the test above from the other direction, and worth
/// its own name because the two are easy to conflate: that one says
/// nothing was created, this one says nothing was *required*.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_unregistered_path_is_proposable() {
    let mut f = fixture!("wp-intent-create-unreg");
    let created = f.create(
        "never/existed.txt",
        "x",
        templedb_db::CreateOptions::default(),
    );
    assert_eq!(f.intent(created.id).file_path, "never/existed.txt");
}

/// `--base-rev` is stored as given, and an empty one falls through to
/// `'current'` — Python's `args.base_rev or 'current'`, where `''` is
/// falsy.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_explicit_base_rev_is_stored_and_an_empty_one_defaults() {
    let mut f = fixture!("wp-intent-create-baserev");
    let explicit = f.create(
        "a.txt",
        "x",
        templedb_db::CreateOptions {
            base_rev: Some("deadbeef1234"),
            ..Default::default()
        },
    );
    assert_eq!(f.intent(explicit.id).base_revision, "deadbeef1234");

    let empty = f.create(
        "b.txt",
        "x",
        templedb_db::CreateOptions {
            base_rev: Some(""),
            ..Default::default()
        },
    );
    assert_eq!(f.intent(empty.id).base_revision, "current");

    let absent = f.create("c.txt", "x", templedb_db::CreateOptions::default());
    assert_eq!(f.intent(absent.id).base_revision, "current");
}

/// `-m` lands in `description` and reaches `intent list`'s line,
/// through the default `proposed`-only filter.
///
/// Two readers rather than one, for the reason `intent cancel`'s tests
/// give: a write is verified by the *view*, not only by the column.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_message_lands_in_description_and_reaches_intent_list() {
    let mut f = fixture!("wp-intent-create-msg");
    let created = f.create(
        "noted.txt",
        "x",
        templedb_db::CreateOptions {
            message: Some("a note"),
            ..Default::default()
        },
    );
    assert_eq!(f.intent(created.id).description.as_deref(), Some("a note"));

    let url = scratch_url().unwrap();
    let store = templedb_db::PgStore::connect(&url).unwrap();
    // The default filter, which is `status = 'proposed'` — so this is
    // also the assertion that a fresh proposal is *outstanding*.
    let rows = templedb_db::list_intents(
        &store,
        &templedb_db::IntentFilter {
            project_id: Some(f.project_id),
            ..Default::default()
        },
        100,
    )
    .unwrap();
    let row = rows
        .iter()
        .find(|i| i.id == created.id)
        .expect("a proposed intent is in the default view");
    let line = templedb_db::render_intent(row);
    assert!(line.starts_with("  ⋯ "), "{line}");
    assert!(line.ends_with("/noted.txt — a note"), "{line}");
    // `when()` falls through to `created_at`, because neither of the
    // other two timestamps is set.
    assert!(line.contains(CREATE_INSTANT), "{line}");
}

/// **The loop closes.** A row this port created is a row this port can
/// cancel, with no hand-written SQL in between.
///
/// Before this step the two halves were verified separately: `intent
/// cancel`'s tests built their `proposed` row with
/// `Fixture::propose`, which is a raw INSERT. That verified the cancel
/// against a row the *test* wrote. This drives `create_intent` and then
/// `cancel_intent`, so the second command's input is the first
/// command's output — the same move `the_loop_closes_when_file_set_
/// stages_its_own_commit` makes for the staging pair.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_created_intent_is_cancellable() {
    let mut f = fixture!("wp-intent-create-cancel");
    let created = f.create("loop.txt", "x", templedb_db::CreateOptions::default());
    assert_eq!(f.intent(created.id).status, "proposed");

    assert!(f.cancel(created.id).is_ok());
    let after = f.intent(created.id);
    assert_eq!(after.status, "cancelled");
    assert_eq!(after.cancelled_at.as_deref(), Some(CANCEL_INSTANT));
    // The proposal's own columns survive the cancel, which is what
    // makes a cancelled intent still an audit record.
    assert_eq!(after.created_at, CREATE_INSTANT);
    assert_eq!(after.new_content_hash, created.new_content_hash);
}

/// Empty content is **accepted**, where `file set` refuses an empty
/// pipe outright.
///
/// Both behaviours are Python's and they disagree with each other:
/// measured on a copy 2026-11-17, `printf '' | templedb intent create`
/// created intent #1627 with `patch_summary: 1 lines, 0 bytes` and
/// exited 0, where `file set` with no content exits non-zero and says
/// "no content provided". Reproduced rather than harmonised — the
/// inconsistency is upstream's and it is in the README's *Known gaps*.
///
/// `1 lines` is also the summary arithmetic's one disagreement with
/// `file set`'s line count, which is 0 for the same input.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn empty_content_is_proposable_where_file_set_refuses_it() {
    let mut f = fixture!("wp-intent-create-empty");
    let created = f.create("empty.txt", "", templedb_db::CreateOptions::default());
    let i = f.intent(created.id);
    assert_eq!(i.patch_summary.as_deref(), Some("1 lines, 0 bytes"));
    // sha256 of zero bytes, which is the hash Python recorded for
    // #1627.
    assert_eq!(
        i.new_content_hash,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    let (content_type, text, _, size) = f.blob(&i.new_content_hash).expect("empty blob stored");
    assert_eq!(content_type, "text");
    assert_eq!(text.as_deref(), Some(""));
    assert_eq!(size, 0);
}

/// A pinned session is stamped on the proposal, and it is the
/// *resolved* id.
///
/// Python reads `TEMPLEDB_SESSION_ID` through a bare `int()` and checks
/// nothing — measured on a copy, `TEMPLEDB_SESSION_ID=notanumber`
/// creates the intent with a NULL session and exits 0. This port has
/// one resolver and it requires a live row, so what reaches the column
/// is an id that existed when the write ran.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_pinned_session_is_stamped_on_the_proposal() {
    let mut f = fixture!("wp-intent-create-session");
    let (live, session) = f.session();
    let created = f.create(
        "owned.txt",
        "x",
        templedb_db::CreateOptions {
            session: Some(session),
            ..Default::default()
        },
    );
    assert_eq!(f.intent(created.id).session_id, Some(live));

    // And `intent list -s <id>` finds it, which is the filter a caller
    // uses to see their own outstanding proposals.
    let url = scratch_url().unwrap();
    let store = templedb_db::PgStore::connect(&url).unwrap();
    let rows = templedb_db::list_intents(
        &store,
        &templedb_db::IntentFilter {
            project_id: Some(f.project_id),
            session_id: Some(live),
            ..Default::default()
        },
        100,
    )
    .unwrap();
    assert_eq!(
        rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![created.id]
    );
}

/// Two proposals of identical content share one blob and are two rows.
///
/// The `ON CONFLICT DO NOTHING` half of the statement, which is
/// Python's `INSERT OR IGNORE` and is the thing that makes a second
/// proposal cheap. Verified on the live copy too: the empty blob
/// `intent create` "inserted" for #1627 already had 21 references and
/// was not rewritten.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_proposal_of_the_same_content_reuses_the_blob() {
    let mut f = fixture!("wp-intent-create-dedup");
    let first = f.create(
        "one.txt",
        "same bytes\n",
        templedb_db::CreateOptions::default(),
    );
    let second = f.create(
        "two.txt",
        "same bytes\n",
        templedb_db::CreateOptions::default(),
    );
    assert_ne!(first.id, second.id);
    assert_eq!(first.new_content_hash, second.new_content_hash);

    let mut tx = f.writer.transaction().unwrap();
    let blobs: i64 = tx
        .query_one(
            "SELECT count(*) FROM content_blobs WHERE hash_sha256 = $1",
            &[&first.new_content_hash],
        )
        .unwrap()
        .get(0);
    tx.commit().unwrap();
    assert_eq!(blobs, 1);
    assert_eq!(f.intents("one.txt").len(), 1);
    assert_eq!(f.intents("two.txt").len(), 1);
}

/// `content_blobs.created_at` comes from the clock, and it is the
/// *same* instant as the `file_contents` row written beside it.
///
/// The column joined the mirrored subset on 2026-11-23, for a reader:
/// `scan_changes`'s blob-age discriminator compares it against
/// `checkouts.checkout_at`. It is `TEXT NOT NULL` with no default in
/// the subset, so the moment it arrived the shared blob insert — which
/// had named five columns since the first write — stopped working until
/// it supplied a value. This is the cross-read for that value, and it
/// asserts the part that is this port's own: Python's two statements
/// each evaluate `datetime('now')`, so a write crossing a second
/// boundary records two timestamps; `store_blob` takes the one its
/// caller already has.
///
/// Both writers of the table are driven, because the whole argument for
/// `store_blob` being a function is that a change to a shared column
/// cannot reach one call site and miss the other.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_blob_is_dated_by_the_clock_and_matches_its_content_row() {
    let mut f = fixture!("wp-blob-created-at");
    let out = f.set("src/dated.rs", "fn dated() {}\n", None).unwrap();

    let mut tx = f.writer.transaction().unwrap();
    let row = tx
        .query_one(
            "SELECT cb.created_at, fc.updated_at
               FROM content_blobs cb
               JOIN file_contents fc ON fc.content_hash = cb.hash_sha256
               JOIN project_files pf ON pf.id = fc.file_id
              WHERE pf.project_id = $1 AND pf.file_path = $2 AND fc.is_current = 1",
            &[&f.project_id, &"src/dated.rs"],
        )
        .unwrap();
    let created: String = row.get(0);
    let updated: String = row.get(1);
    tx.commit().unwrap();

    // `Fixture::set` drives the clock at this instant, which is what
    // makes the value assertable rather than merely non-NULL.
    assert_eq!(created, "2026-10-21 12:00:00");
    assert_eq!(
        created, updated,
        "one write, one timestamp — the two statements must not be able to straddle a second"
    );
    assert!(out.created, "the fixture starts from an unknown path");

    // The other writer of the same statement. `intent create` runs its
    // own clock, so this checks the column is filled rather than that
    // it holds `set`'s instant.
    let created = f.create(
        "src/proposed.rs",
        "fn proposed() {}\n",
        templedb_db::CreateOptions::default(),
    );
    let mut tx = f.writer.transaction().unwrap();
    let row = tx
        .query_one(
            "SELECT created_at FROM content_blobs WHERE hash_sha256 = $1",
            &[&created.new_content_hash],
        )
        .unwrap();
    let proposed_at: String = row.get(0);
    tx.commit().unwrap();
    assert_eq!(
        proposed_at.len(),
        19,
        "`YYYY-MM-DD HH:MM:SS`, which is the format the discriminator's \
         string comparison depends on: {proposed_at:?}"
    );
}

/// Content with a NUL survives the proposal, through the same escape
/// `file set`'s blob insert uses.
///
/// `content_blobs.content_text` is a Postgres `text` column and cannot
/// hold a U+0000, which is why `pgtext` exists. The statement is shared
/// now, so this is the assertion that sharing it did not cost the
/// intent path the escape — the failure would be a write that aborts
/// with "unsupported Unicode escape sequence" rather than a wrong
/// value.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn proposed_content_with_a_nul_round_trips() {
    let mut f = fixture!("wp-intent-create-nul");
    let content = "before\u{0}after\n";
    let created = f.create("nul.txt", content, templedb_db::CreateOptions::default());
    let (_, text, _, size) = f.blob(&created.new_content_hash).expect("blob stored");
    assert_eq!(text.as_deref(), Some(content));
    // The size is over the real bytes, not the escaped form.
    assert_eq!(size, content.len() as i64);
    // And the summary counts the real bytes too.
    assert_eq!(
        f.intent(created.id).patch_summary.as_deref(),
        Some("2 lines, 13 bytes")
    );
}

// ---------------------------------------------------------------------
// `intent apply` — the fifth write, and the one that turns a proposal
// into source.
//
// Its verification is the strongest shape available here, and for once
// every half of it was already paid for: the input comes from
// `create_intent` (step 31), the effect is read back through
// `read_file` and `show_intent`, and both readers are byte-identical
// against Python. So no test below writes SQL to set up the thing it
// checks, except where it needs a state no ported command can produce.
//
// The refusals carry more weight than usual, because one of them is
// where this port *diverges*: `ApplyRefusal::StaleBase` is Python's
// `--no-rebase` behaviour made unconditional. Three tests below pin
// the boundary of that divergence — which bases are stale, which are
// not, and what a refusal leaves behind.

/// The instant the apply fixtures write at. `applied_at` becomes a
/// value to assert rather than a column to exclude, for
/// `CANCEL_INSTANT`'s reason.
const APPLY_INSTANT: &str = "2026-11-18 11:15:00";

impl Fixture {
    /// Run `intent apply` at the pinned instant.
    ///
    /// Commits only on success, which is the CLI arm's behaviour and is
    /// the property three tests below assert: a refusal rolls back the
    /// status claim `apply_intent` makes in its first statement.
    fn apply(&mut self, id: i64) -> Result<templedb_db::Applied, templedb_db::ApplyRefusal> {
        let clock = Clock::at(APPLY_INSTANT).unwrap();
        let mut tx = self.writer.transaction().unwrap();
        let outcome = templedb_db::apply_intent(&mut tx, &clock, id).unwrap();
        if outcome.is_ok() {
            tx.commit().unwrap();
        }
        outcome
    }

    /// The current `file_contents` row's size, line count and version.
    ///
    /// Separate from [`Fixture::stats`] because that one unwraps the
    /// line count, and a NULL there is precisely what `intent apply`
    /// writes — asserting Python's behaviour through a helper that
    /// cannot represent it is how the behaviour would get quietly
    /// fixed.
    fn content_row(&mut self, file_id: i64) -> Option<(i64, Option<i64>, Option<i64>)> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT file_size_bytes, line_count, version
                   FROM file_contents
                  WHERE file_id = $1 AND is_current = 1",
                &[&file_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| (r.get(0), r.get(1), r.get(2)))
    }

    /// Forget a blob, so the "nothing to apply" path has something to
    /// refuse.
    ///
    /// Hand-written because no ported command deletes a blob — the
    /// subset carries no `reference_count` and nothing reaps. Upstream
    /// reaches the same state through migration 127's refcounting.
    fn forget_blob(&mut self, hash: &str) {
        let mut tx = self.writer.transaction().unwrap();
        tx.execute("DELETE FROM content_blobs WHERE hash_sha256 = $1", &[&hash])
            .unwrap();
        tx.commit().unwrap();
    }

    /// Register a path with no content row at all.
    ///
    /// The `current_hash IS NULL` branch of the staleness test, which
    /// `base_is_stale` documents as "not stale" and which no ported
    /// command produces: `file set` always writes a `file_contents`
    /// row beside the `project_files` one.
    fn register_only(&mut self, path: &str) -> i64 {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_one(
                "INSERT INTO project_files (project_id, file_path, status)
                 VALUES ($1, $2, 'active')
                 RETURNING id",
                &[&self.project_id, &path],
            )
            .unwrap();
        tx.commit().unwrap();
        row.get(0)
    }
}

/// **The loop closes.** `intent create` proposes, `intent apply`
/// applies, and `file cat` reads the result — no SQL anywhere in it.
///
/// The move `a_created_intent_is_cancellable` made for the cancel and
/// `the_loop_closes_when_file_set_stages_its_own_commit` made for the
/// stage, now for the third pair. Every value asserted is produced by
/// a ported command and read by a different ported command.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_created_intent_is_applied_and_reads_back_as_the_files_content() {
    let mut f = fixture!("wp-intent-apply");
    // `file set` registers the path, which `apply` requires and
    // `create` does not.
    f.set("src/a.rs", "fn old() {}\n", None).unwrap();
    let created = f.create(
        "src/a.rs",
        "fn new() {}\n",
        templedb_db::CreateOptions::default(),
    );
    // Before: the proposal exists and the file does not hold it. That
    // is what makes the assertion after it mean something.
    assert_eq!(f.read_back("src/a.rs").as_deref(), Some("fn old() {}\n"));
    assert_eq!(f.intent(created.id).status, "proposed");

    let applied = f.apply(created.id).unwrap();
    assert_eq!(applied.id, created.id);
    assert_eq!(applied.file_path, "src/a.rs");
    assert_eq!(applied.hash, created.new_content_hash);

    // The source moved, read through `file cat`'s own function.
    assert_eq!(f.read_back("src/a.rs").as_deref(), Some("fn new() {}\n"));
    // And the intent is marked, read through `intent show`'s.
    let after = f.intent(created.id);
    assert_eq!(after.status, "applied");
    assert_eq!(after.applied_at.as_deref(), Some(APPLY_INSTANT));
    // `new_content_hash` is untouched: it records what was *proposed*,
    // which is Python's comment and matters only when the two can
    // differ — they cannot here, because the rebase is refused.
    assert_eq!(after.new_content_hash, created.new_content_hash);
    // Nothing links a commit, because apply makes none.
    assert_eq!(after.applied_commit_id, None);
    assert_eq!(after.cancelled_at, None);
}

/// The applied row leaves `intent list`'s default view and comes back
/// under `--all-statuses` with the `✓` marker.
///
/// The write is observable through the *filter* and not only through
/// the columns, which is the rule `the_cancelled_row_is_visible_to_
/// intent_list` set for the previous write.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_applied_row_leaves_the_outstanding_view() {
    let mut f = fixture!("wp-intent-apply-list");
    f.set("listed.txt", "before\n", None).unwrap();
    let created = f.create(
        "listed.txt",
        "after\n",
        templedb_db::CreateOptions::default(),
    );

    let url = scratch_url().unwrap();
    let store = templedb_db::PgStore::connect(&url).unwrap();
    // `project_id` copied out rather than read through `f`, so the
    // closure does not hold a borrow across `f.apply`.
    let project_id = f.project_id;
    let outstanding = |all: bool| {
        templedb_db::list_intents(
            &store,
            &templedb_db::IntentFilter {
                project_id: Some(project_id),
                all_statuses: all,
                ..Default::default()
            },
            100,
        )
        .unwrap()
    };
    assert!(outstanding(false).iter().any(|i| i.id == created.id));

    assert!(f.apply(created.id).is_ok());

    assert!(
        !outstanding(false).iter().any(|i| i.id == created.id),
        "an applied intent is no longer outstanding"
    );
    let all = outstanding(true);
    let row = all
        .iter()
        .find(|i| i.id == created.id)
        .expect("present under --all-statuses");
    let line = templedb_db::render_intent(row);
    assert!(line.starts_with("  ✓ "), "{line}");
    // `when()` prefers `applied_at`, so the line carries the apply's
    // instant rather than the create's.
    assert!(line.contains(APPLY_INSTANT), "{line}");
    assert!(!line.contains(CREATE_INSTANT), "{line}");
}

/// Apply clears `line_count` and resets `version`, because Python's
/// `INSERT` names four columns and the row is deleted rather than
/// updated.
///
/// Both are differences from `file set`, which writes the line count
/// and leaves the version alone, and both are reproduced rather than
/// improved. Measured on a copy of the live database 2026-11-18:
/// `file_contents` row 49986 after an apply holds a NULL `line_count`
/// and `version = 1`, for a file whose previous row had been written
/// by `file set`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn applying_clears_the_line_count_and_resets_the_version() {
    let mut f = fixture!("wp-intent-apply-cols");
    f.set("counted.txt", "a\nb\nc\n", None).unwrap();
    let file_id = f.file_id("counted.txt");
    // `file set` wrote the line count, so the column is demonstrably
    // populated before the apply clears it.
    assert_eq!(f.content_row(file_id), Some((6, Some(4), Some(1))));

    let created = f.create(
        "counted.txt",
        "x\ny\n",
        templedb_db::CreateOptions::default(),
    );
    assert!(f.apply(created.id).is_ok());

    let (size, lines, version) = f
        .content_row(file_id)
        .expect("a current row after the apply");
    assert_eq!(size, 4, "the size comes from the blob");
    assert_eq!(lines, None, "Python's INSERT does not name line_count");
    assert_eq!(version, Some(1), "DELETE + INSERT takes the column default");
    // And the size is the blob's rather than the intent's, which is
    // the same value by construction and the reason the read is its
    // own statement.
    assert_eq!(
        f.blob(&created.new_content_hash).map(|b| b.3),
        Some(4),
        "the blob's recorded size is the one that landed"
    );
}

/// Apply writes two tables and nothing else: no stage, no commit, no
/// new intent.
///
/// Driven with a branch *and* a live session available — the exact
/// state under which `file set` stages — so this is the assertion that
/// apply's restraint is deliberate rather than a consequence of a
/// fixture with nothing to stage onto. Same shape as the test
/// `intent create` has for the same property.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn applying_stages_nothing_and_commits_nothing() {
    let mut f = fixture!("wp-intent-apply-quiet");
    f.branch("main");
    let (_, session) = f.session();
    // `--skip-intent`, so the only `edit_intents` row in play is the
    // proposal — otherwise `file set`'s own provenance row would make
    // the count below ambiguous.
    f.set_as("quiet.txt", "before\n", None, false).unwrap();
    let before_intents = f.intents("quiet.txt").len();
    let created = f.create(
        "quiet.txt",
        "after\n",
        templedb_db::CreateOptions {
            session: Some(session),
            ..Default::default()
        },
    );
    assert!(f.apply(created.id).is_ok());

    assert_eq!(
        f.intents("quiet.txt").len(),
        before_intents + 1,
        "apply records no intent of its own"
    );
    let file_id = f.file_id("quiet.txt");
    assert_eq!(
        f.working_state(file_id),
        None,
        "apply must not stage: `vcs commit-staged` is a separate step on both sides"
    );
    assert!(f.log().is_empty(), "apply makes no commit");
}

/// An id with no row is `NotFound` — exit 1, the status `intent show`
/// and `intent cancel` both give for the same miss.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn applying_a_missing_id_is_not_found() {
    let mut f = fixture!("wp-intent-apply-missing");
    assert_eq!(
        f.apply(999_999_999).unwrap_err(),
        templedb_db::ApplyRefusal::NotFound
    );
}

/// A terminal status is refused with the status named, and the source
/// does not move.
///
/// Both halves matter: exit 2 is what tells a caller "already applied"
/// from "cancelled", and a second apply of an applied intent must not
/// re-point `file_contents` at content that may have been superseded
/// since.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn applying_a_terminal_intent_is_refused_and_changes_nothing() {
    let mut f = fixture!("wp-intent-apply-terminal");
    f.set("terminal.txt", "landed\n", None).unwrap();
    let created = f.create(
        "terminal.txt",
        "proposed\n",
        templedb_db::CreateOptions::default(),
    );
    f.force_status(created.id, "cancelled");

    assert_eq!(
        f.apply(created.id).unwrap_err(),
        templedb_db::ApplyRefusal::NotProposed("cancelled".to_string())
    );
    assert_eq!(
        f.read_back("terminal.txt").as_deref(),
        Some("landed\n"),
        "a refused apply leaves the source alone"
    );
    let after = f.intent(created.id);
    assert_eq!(after.status, "cancelled");
    assert_eq!(after.applied_at, None, "the refusal rolled back the claim");
}

/// **A second apply is refused**, which is what the compare-and-swap
/// is for.
///
/// Python's check-then-act passes its guard only once here too, because
/// the two calls are sequential — what it cannot do is make that true
/// under concurrency, since its `UPDATE` carries no status predicate
/// and runs *after* the content write. This asserts the observable
/// half: the first `applied_at` survives and the second call reports
/// the status it found.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_apply_is_refused_and_keeps_the_first_timestamp() {
    let mut f = fixture!("wp-intent-apply-twice");
    f.set("twice.txt", "v1\n", None).unwrap();
    let created = f.create("twice.txt", "v2\n", templedb_db::CreateOptions::default());

    assert!(f.apply(created.id).is_ok());
    assert_eq!(
        f.apply(created.id).unwrap_err(),
        templedb_db::ApplyRefusal::NotProposed("applied".to_string())
    );
    assert_eq!(
        f.intent(created.id).applied_at.as_deref(),
        Some(APPLY_INSTANT)
    );
}

/// A path that is not registered is refused with the path named, and
/// the proposal survives the refusal.
///
/// Exit 3, and it is where `intent create`'s deliberate permissiveness
/// is paid for: `an_unregistered_path_is_proposable` asserts the
/// proposal is legal, and this asserts where it stops being so. Python
/// says so too — its own comment reads "Look up or create the
/// project_files row" and its code never creates one.
///
/// The surviving `'proposed'` status is the transaction property: the
/// status claim is the *first* statement `apply_intent` runs, so a
/// refusal three statements later has to be rolled back rather than
/// undone.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn applying_against_an_unregistered_path_is_refused_and_the_proposal_survives() {
    let mut f = fixture!("wp-intent-apply-unreg");
    let created = f.create(
        "never/existed.txt",
        "x\n",
        templedb_db::CreateOptions::default(),
    );
    assert_eq!(
        f.apply(created.id).unwrap_err(),
        templedb_db::ApplyRefusal::PathNotRegistered("never/existed.txt".to_string())
    );
    let after = f.intent(created.id);
    assert_eq!(after.status, "proposed", "the claim was rolled back");
    assert_eq!(after.applied_at, None);
    assert!(!f.file_row_exists("never/existed.txt"));
}

/// **The port's one divergence in this command.** A base the file has
/// moved past is refused, where Python three-way merges onto it.
///
/// Python reaches this refusal only under `--no-rebase`. The reason
/// this port reaches it always is measured rather than asserted:
/// `merge_resolver.ThreeWayMerge` walks base, ours and theirs with
/// three indices advanced in lockstep, so it is correct only while all
/// three have the same line count. Against `git merge-file -p
/// --diff3` over eleven triples it agrees on 3; four of its clean
/// results write text neither side held, and one of those was
/// reproduced end to end upstream — `templedb intent apply 1645`
/// printed success, exited 0 and dropped a line nobody deleted. See
/// `apply_intent`'s own documentation for the table.
///
/// Everything surviving untouched is the second half of the assertion
/// and the more important one: a refused apply must leave both the
/// source and the proposal exactly as they were, so that re-proposing
/// against what landed is the caller's only next move.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_moved_base_is_refused_where_python_would_merge() {
    let mut f = fixture!("wp-intent-apply-stale");
    let first = f.set("moved.txt", "line one\n", None).unwrap();
    // Proposed against what the file held at the time.
    let created = f.create(
        "moved.txt",
        "line one changed\n",
        templedb_db::CreateOptions {
            base_rev: Some(&first.hash),
            ..Default::default()
        },
    );
    // And then the file moves, which over any real interval is the
    // normal case for an intent rather than an edge one.
    let second = f.set("moved.txt", "line one, but theirs\n", None).unwrap();
    assert_ne!(first.hash, second.hash);

    assert_eq!(
        f.apply(created.id).unwrap_err(),
        templedb_db::ApplyRefusal::StaleBase {
            file_path: "moved.txt".to_string(),
            base: first.hash.clone(),
            current: second.hash.clone(),
        }
    );
    // The source is what the second write left.
    assert_eq!(
        f.read_back("moved.txt").as_deref(),
        Some("line one, but theirs\n")
    );
    // And the proposal is still outstanding, so it can be inspected
    // and re-proposed rather than having been consumed.
    let after = f.intent(created.id);
    assert_eq!(after.status, "proposed");
    assert_eq!(after.applied_at, None);
    assert_eq!(after.new_content_hash, created.new_content_hash);
}

/// The three bases that are **not** stale, which is where the
/// divergence above stops.
///
/// `'current'` is what 886 live rows hold and what `intent create`
/// defaults to, so this is the common path and not an edge; a port
/// that treated it as a hash would refuse every proposal ever written.
/// `'new-file'` is `file set`'s sentinel for "there was nothing". And
/// a twelve-character prefix is what `intent create` *prints*, so a
/// caller who copies the `new:` line into a later `--base-rev` has to
/// be able to apply it.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_sentinels_and_a_short_prefix_all_apply() {
    let mut f = fixture!("wp-intent-apply-bases");

    // A path per base rather than one path five times. The first draft
    // reused one file and failed on the third base, correctly: an apply
    // moves the content, so `landed.hash` stopped being current and the
    // prefix really was stale. The bug was the test's, and it is worth
    // the comment because it is the command's whole subject — a base
    // goes stale the moment anything else lands.
    for (n, base) in [
        Some("current"),
        Some("new-file"),
        None,
        Some("PREFIX"),
        Some("FULL"),
    ]
    .into_iter()
    .enumerate()
    {
        let path = format!("bases{n}.txt");
        let landed = f.set(&path, "landed\n", None).unwrap();
        // The two hash forms are resolved per file, because each one
        // has its own `landed` hash.
        let base = match base {
            Some("PREFIX") => Some(&landed.hash[..12]),
            Some("FULL") => Some(landed.hash.as_str()),
            other => other,
        };
        let want = format!("applied via {}\n", base.unwrap_or("default"));
        let created = f.create(
            &path,
            &want,
            templedb_db::CreateOptions {
                base_rev: base,
                ..Default::default()
            },
        );
        assert!(
            f.apply(created.id).is_ok(),
            "base {base:?} must not be stale"
        );
        assert_eq!(f.read_back(&path).as_deref(), Some(want.as_str()));
    }
}

/// A registered path with no content row applies cleanly, which is
/// Python's `current_hash and ...` short-circuit.
///
/// No ported command produces this state — `file set` writes both rows
/// — so the `project_files` row is inserted directly. It is reachable
/// upstream, where `vcs commit-staged`'s committed deletion and
/// `file rm` both leave rows behind, and the branch is in
/// `base_is_stale`'s documentation either way.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_registered_path_with_no_content_is_not_stale() {
    let mut f = fixture!("wp-intent-apply-nocontent");
    let file_id = f.register_only("bare.txt");
    assert_eq!(f.content_row(file_id), None);

    let created = f.create(
        "bare.txt",
        "first content\n",
        templedb_db::CreateOptions {
            // A base that would be stale against *any* hash. It is not
            // stale here because there is no hash.
            base_rev: Some("deadbeefdeadbeef"),
            ..Default::default()
        },
    );
    assert!(f.apply(created.id).is_ok());
    assert_eq!(f.read_back("bare.txt").as_deref(), Some("first content\n"));
}

/// **A proposal whose blob is gone leaves the file intact**, where
/// Python leaves it with no content at all.
///
/// The transaction property, and the one place this port is *more*
/// correct rather than merely stricter. Python runs its four statements
/// through a helper that commits each one, and the `DELETE FROM
/// file_contents` comes before the `INSERT` whose scalar subquery
/// yields NULL — so the delete commits, the insert fails, and the file
/// has no current row. Measured on a copy of the live database
/// 2026-11-18: `templedb intent apply` on a crafted intent exited 1
/// with `NOT NULL constraint failed: file_contents.file_size_bytes`,
/// and `templedb file cat regr-test test.txt` then answered "Could not
/// read file content from database" for a file that had been intact a
/// moment earlier.
///
/// Here the whole apply is one transaction, so the same input is a
/// refusal that changes nothing. The status is 1 on both sides, for
/// different reasons — the accidental agreement step 12's work exists
/// to stop being mistaken for a contract.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_proposal_whose_blob_is_gone_leaves_the_file_intact() {
    let mut f = fixture!("wp-intent-apply-noblob");
    f.set("survives.txt", "still here\n", None).unwrap();
    let created = f.create(
        "survives.txt",
        // Unique, so forgetting the blob cannot affect another row.
        "proposed and then forgotten\n",
        templedb_db::CreateOptions::default(),
    );
    f.forget_blob(&created.new_content_hash);
    assert_eq!(f.blob(&created.new_content_hash), None);

    // Not an `ApplyRefusal`: this is an error, because Python's is too.
    let clock = Clock::at(APPLY_INSTANT).unwrap();
    let mut tx = f.writer.transaction().unwrap();
    let err = templedb_db::apply_intent(&mut tx, &clock, created.id).unwrap_err();
    drop(tx);
    let message = format!("{err:#}");
    assert!(
        message.contains(&created.new_content_hash),
        "the message must name the hash that is missing: {message}"
    );

    // The file is exactly as it was, which is the assertion this test
    // exists for.
    assert_eq!(
        f.read_back("survives.txt").as_deref(),
        Some("still here\n"),
        "the transaction must leave the file alone"
    );
    assert_eq!(f.intent(created.id).status, "proposed");
}

// --- `file rm`, the sixth write ---------------------------------------
//
// The deletion half of the loop. `vcs commit-staged` has handled
// `state = 'deleted'` since step 20 and nothing in this port could
// produce such a row, so every test of that branch had to mint it with
// `Fixture::stage` — whose doc comment says a `deleted` row "comes from
// a workspace scan". These drive the ported command instead, and the
// one that matters most is
// [`the_loop_closes_when_file_rm_stages_its_own_commit`]: set, rm,
// commit, read back, with no SQL anywhere in the chain.

/// The instant `file rm` writes at, pinned for `last_modified`.
///
/// Distinct from [`STAGE_INSTANT`] on purpose: a test that asserts the
/// deletion moved the timestamp needs the two writes to disagree about
/// what time it is, and two constants is the cheapest way to say which
/// write a value came from.
const RM_INSTANT: &str = "2026-11-18 09:30:00";

impl Fixture {
    /// Stage a deletion through the ported command.
    fn rm(
        &mut self,
        path: &str,
        session: templedb_db::SessionId,
    ) -> anyhow::Result<templedb_db::RmOutcome> {
        let clock = Clock::at(RM_INSTANT)?;
        let project_id = self.project_id;
        let mut tx = self.writer.transaction()?;
        let outcome = templedb_db::remove_file(&mut tx, &clock, project_id, path, session);
        match outcome {
            Ok(o) => {
                tx.commit()?;
                Ok(o)
            }
            Err(e) => {
                // Rolled back explicitly, which is what every refusal in
                // this file asserts: a rejected write leaves nothing.
                drop(tx);
                Err(e)
            }
        }
    }

    /// Flip a `project_files` row to `status = 'deleted'` — the soft
    /// delete `file set`'s un-delete guard revives.
    ///
    /// SQL, and it has to be: no ported command soft-deletes. That is
    /// the same reason `Fixture::force_status` and `Fixture::stage`
    /// survive, and the reason is worth keeping visible rather than
    /// letting the helper look like laziness.
    fn soft_delete(&mut self, path: &str) {
        let mut tx = self.writer.transaction().unwrap();
        let n = tx
            .execute(
                "UPDATE project_files SET status = 'deleted'
                  WHERE project_id = $1 AND file_path = $2",
                &[&self.project_id, &path],
            )
            .unwrap();
        assert_eq!(n, 1, "the fixture should have written {path} first");
        tx.commit().unwrap();
    }
}

/// The row the deletion leaves, column by column — and the two columns
/// Python deliberately does not touch.
///
/// `content_hash` and `intent_id` survive the upsert, which is the
/// behaviour measured on a copy of the live database 2026-11-18: the
/// row for `templedb-rust/.gitignore` held `c20683…` and a NULL
/// `intent_id` before `templedb file rm` and held exactly the same two
/// values afterwards, with only `state`, `staged_by_session_id` and
/// `last_modified` moved. It reads like an oversight upstream and it is
/// load-bearing — see the commit test below for what the surviving hash
/// buys.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_staged_deletion_moves_three_columns_and_leaves_two_alone() {
    let mut f = fixture!("wp-rm-columns");
    let branch = f.branch("main");
    let (session_id, session) = f.session();

    let set = f.set_as("gone.txt", "bye\n", Some(session), true).unwrap();
    let file_id = f.file_id("gone.txt");
    let before = f.staged_row(file_id).expect("the auto-stage wrote a row");
    assert_eq!(before.1, "added");
    assert_eq!(before.2.as_deref(), Some(set.hash.as_str()));
    assert_eq!(before.4, STAGE_INSTANT);
    let intent_before = before.5;
    assert!(intent_before.is_some(), "the set recorded an intent");

    let out = f.rm("gone.txt", session).unwrap();
    assert_eq!(out.branch, "main");
    assert_eq!(out.file_id, file_id);
    assert_eq!(out.previous_state.as_deref(), Some("added"));

    let after = f.staged_row(file_id).expect("the row is still there");
    assert_eq!(after.0, branch, "same branch");
    assert_eq!(after.1, "deleted", "the state moved");
    assert_eq!(
        after.2.as_deref(),
        Some(set.hash.as_str()),
        "content_hash must survive: Python's DO UPDATE SET does not name it"
    );
    assert_eq!(after.3, Some(session_id), "owned by the session");
    assert_eq!(after.4, RM_INSTANT, "last_modified moved to the rm's clock");
    assert_eq!(
        after.5, intent_before,
        "intent_id must survive too — the hash did not move, so the \
         migration-088 link still names the edit the row holds"
    );
}

/// Nothing is removed. The file still reads back, and its
/// `project_files` row is still `active`, until a commit.
///
/// The claim worth pinning rather than the obvious one: `file rm` reads
/// as a delete and the only thing it deletes is a word in one column.
/// Python's help text says so — "hard-delete on commit" — and a port
/// that soft-deleted the row here would look right in `file ls` and be
/// unrecoverable, because `file set`'s un-delete guard would then
/// revive a file the caller had asked to remove.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_staged_deletion_removes_nothing_yet() {
    let mut f = fixture!("wp-rm-nothing-yet");
    f.branch("main");
    let (_, session) = f.session();

    f.set_as("still.txt", "here\n", Some(session), true)
        .unwrap();
    f.rm("still.txt", session).unwrap();

    assert_eq!(
        f.read_back("still.txt").as_deref(),
        Some("here\n"),
        "`file cat` must still answer: the stage is a promise, not a delete"
    );
    assert!(f.file_row_exists("still.txt"));
    assert_eq!(f.stats("still.txt"), Some((5, 2)));
}

/// **The loop closes**: `file set` → `file rm` → `vcs commit-staged` →
/// `file cat`, with no SQL between any two of them.
///
/// This is the test the step exists for. The commit's deletion branch
/// was reachable only from `Fixture::stage` before — hand-written SQL
/// asserting that the commit does what the fixture said it would — and
/// now the row comes from the command that produces it in Python too.
///
/// It also pins what the surviving `content_hash` buys. The committed
/// `vcs_file_states` row names the **hash of the bytes that were
/// deleted**, not the `DELETED` sentinel, so the history of a committed
/// deletion records what was removed. That only happens because
/// `file rm`'s upsert leaves the column alone.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_loop_closes_when_file_rm_stages_its_own_commit() {
    let mut f = fixture!("wp-rm-loop");
    f.branch("main");
    let (_, session) = f.session();

    let set = f
        .set_as("doomed.txt", "bye\n", Some(session), true)
        .unwrap();
    let file_id = f.file_id("doomed.txt");
    f.rm("doomed.txt", session).unwrap();

    let out = f.commit("remove doomed.txt", None, session).unwrap();
    assert_eq!(out.files, 1);
    assert_eq!(out.deletions, 1);

    // The content hash, not the sentinel.
    let states = f.file_states(out.commit_id);
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].0.as_deref(), Some("doomed.txt"));
    assert_eq!(states[0].1, "deleted");
    assert_eq!(
        states[0].2.as_deref(),
        Some(set.hash.as_str()),
        "the deleted bytes are named in history, which is what the \
         untouched content_hash is for"
    );
    assert_eq!(states[0].3, Some(4), "`bye\\n` is four bytes");

    // And the file is gone for real, through the reader.
    assert!(f.read_back("doomed.txt").is_none());
    assert!(
        !f.file_row_exists("doomed.txt"),
        "hard-deleted, not flipped to status = 'deleted'"
    );
    assert_eq!(
        f.working_state(file_id),
        None,
        "its staged row went with it"
    );
}

/// With no prior staged row the insert arm runs, `content_hash` is NULL,
/// and the commit records the `DELETED` sentinel.
///
/// The other half of the test above, and the pairing is the point:
/// whether history names the deleted bytes or the sentinel depends
/// entirely on whether the file had been staged before, which is a
/// property of the *caller's* sequence rather than of this command. Both
/// are Python's.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_unstaged_file_deletes_through_the_sentinel() {
    let mut f = fixture!("wp-rm-sentinel");
    f.branch("main");
    let (_, session) = f.session();

    // `Fixture::set` pins no session, so nothing is staged.
    f.set("never-staged.txt", "content\n", None).unwrap();
    let file_id = f.file_id("never-staged.txt");
    assert_eq!(f.staged_row(file_id), None, "no row to update");

    let out = f.rm("never-staged.txt", session).unwrap();
    assert_eq!(
        out.previous_state, None,
        "None distinguishes the insert arm from the update one"
    );
    let row = f.staged_row(file_id).expect("the insert arm wrote a row");
    assert_eq!(row.1, "deleted");
    assert_eq!(row.2, None, "no hash: Python's INSERT does not name one");
    assert_eq!(row.5, None, "and no intent link either");

    let committed = f.commit("drop the unstaged one", None, session).unwrap();
    assert_eq!(committed.deletions, 1);
    let states = f.file_states(committed.commit_id);
    assert_eq!(states[0].2.as_deref(), Some("DELETED"));
    assert!(!f.file_row_exists("never-staged.txt"));
}

/// A second `file rm` reports success and changes nothing but the owner
/// and the timestamp. Python's does too — its upsert has no guard on the
/// state it is replacing.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_deletion_is_a_noop_that_still_reports_success() {
    let mut f = fixture!("wp-rm-twice");
    f.branch("main");
    let (first_id, first) = f.session();
    let (second_id, second) = f.session();

    f.set_as("twice.txt", "x\n", Some(first), true).unwrap();
    let file_id = f.file_id("twice.txt");
    f.rm("twice.txt", first).unwrap();

    let again = f.rm("twice.txt", second).unwrap();
    assert_eq!(
        again.previous_state.as_deref(),
        Some("deleted"),
        "the outcome is what tells the caller this changed nothing"
    );
    let row = f.staged_row(file_id).unwrap();
    assert_eq!(row.1, "deleted");
    assert_eq!(
        row.3,
        Some(second_id),
        "the second session takes the row over, as the auto-stage does"
    );
    assert_ne!(row.3, Some(first_id));
}

/// A soft-deleted file can still be staged for deletion, because
/// Python's lookup returns rows of any status and says so in its own
/// doc comment.
///
/// Not meaningless: the `project_files` row is still there and the
/// commit is what removes it, so staging one is how a soft-deleted row
/// is finally retired. Reproduced rather than tightened — refusing here
/// would make this port the only thing that cannot clear that state.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_soft_deleted_file_can_still_be_staged_for_deletion() {
    let mut f = fixture!("wp-rm-soft-deleted");
    f.branch("main");
    let (_, session) = f.session();

    f.set("already.txt", "gone-ish\n", None).unwrap();
    f.soft_delete("already.txt");
    assert!(
        f.read_back("already.txt").is_none(),
        "the read layer already cannot see it"
    );

    let out = f.rm("already.txt", session).unwrap();
    assert_eq!(out.previous_state, None);

    let committed = f.commit("retire it", None, session).unwrap();
    assert_eq!(committed.deletions, 1);
    assert!(
        !f.file_row_exists("already.txt"),
        "and now the row is actually gone"
    );
}

/// `file rm` records no `edit_intents` row, where every `file set`
/// records one.
///
/// Measured on a copy of the live database 2026-11-18 — 1,647 intents
/// before Python's `file rm` and 1,647 after — and reproduced rather
/// than improved. A deletion has no provenance in either
/// implementation, which is an asymmetry worth stating; inventing a
/// row would put a `status` value in the column that nothing else in
/// either implementation writes.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_staged_deletion_records_no_intent() {
    let mut f = fixture!("wp-rm-no-intent");
    f.branch("main");
    let (_, session) = f.session();

    f.set_as("tracked.txt", "one\n", Some(session), true)
        .unwrap();
    let before = f.intents("tracked.txt");
    assert_eq!(before.len(), 1, "the write recorded its own");

    f.rm("tracked.txt", session).unwrap();
    assert_eq!(
        f.intents("tracked.txt"),
        before,
        "the deletion adds nothing and changes nothing"
    );
}

/// A path with no `project_files` row is refused, and nothing is
/// written. Python's status is 1 and so is this one.
///
/// `file rm` stages a row that exists; it does not create one. That is
/// the opposite of `intent create`, where a proposal against an
/// unregistered path is legal on both sides because `apply` is where
/// the missing row becomes an error.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn removing_a_path_with_no_row_is_refused_and_writes_nothing() {
    let mut f = fixture!("wp-rm-missing");
    f.branch("main");
    let (_, session) = f.session();

    let err = f.rm("no/such/file.txt", session).unwrap_err();
    assert_eq!(templedb_db::code_of(&err), templedb_db::USAGE);
    let message = format!("{err:#}");
    assert!(
        message.contains("no/such/file.txt"),
        "the refusal must name the path: {message}"
    );
    assert!(
        !f.file_row_exists("no/such/file.txt"),
        "nothing was created"
    );
}

/// A project with no active and no default branch is refused, which is
/// Python's `No active branch found for project '<name>'` at the same
/// status 1.
///
/// Measured on a copy 2026-11-18 against `feedback`, which has eight
/// active files and zero branches — so this is a live shape and not a
/// constructed one. `file set` *tolerates* the same project, staging
/// nothing and saying so, because it has content to write either way;
/// this command has nothing left to do, which is why the two differ.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_project_with_no_branch_refuses_the_deletion() {
    let mut f = fixture!("wp-rm-no-branch");
    let (_, session) = f.session();
    f.set("orphan.txt", "no branch here\n", None).unwrap();

    let err = f.rm("orphan.txt", session).unwrap_err();
    assert_eq!(templedb_db::code_of(&err), templedb_db::USAGE);
    let message = format!("{err:#}");
    assert!(
        message.contains("no active branch"),
        "the refusal must say what is missing: {message}"
    );
    // And the file is untouched, which is the part a caller cares
    // about: a refusal here must not look like a half-done delete.
    assert_eq!(
        f.read_back("orphan.txt").as_deref(),
        Some("no branch here\n")
    );
}

/// The deletion is visible to `vcs commit-staged`'s *count* as well as
/// to its effect: a session that staged one write and one deletion
/// commits two files, and only the deletion hard-deletes.
///
/// Cross-read through the ported commit rather than through a query,
/// which is the rule the whole file follows. The reason this is a
/// separate test from the loop above is that the loop stages one file
/// and this one proves the deletion does not swallow its neighbours —
/// the bug shape a `DELETE` with a loose `WHERE` would produce.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_deletion_commits_alongside_an_ordinary_write() {
    let mut f = fixture!("wp-rm-with-neighbour");
    f.branch("main");
    let (_, session) = f.session();

    f.set_as("keep.txt", "keep me\n", Some(session), true)
        .unwrap();
    f.set_as("drop.txt", "drop me\n", Some(session), true)
        .unwrap();
    f.rm("drop.txt", session).unwrap();

    let out = f.commit("one of each", None, session).unwrap();
    assert_eq!(out.files, 2);
    assert_eq!(out.deletions, 1);

    assert_eq!(f.read_back("keep.txt").as_deref(), Some("keep me\n"));
    assert!(f.file_row_exists("keep.txt"));
    assert!(f.read_back("drop.txt").is_none());
    assert!(!f.file_row_exists("drop.txt"));
}

// --- `file mark`, the seventh write -----------------------------------
//
// The strongest cross-read available to any write in this port, and it
// is a property of the column rather than of the test: `file ls -l`
// prints `edit_mode` and `file ls --edit-mode` filters on it, and the
// sweep byte-diffs both against Python. So `mark_through_ls` below
// reads the write back through the *same function* the parity run
// verifies, which no other write here can do — `vcs_working_state` has
// only the commit, and `edit_intents` only `intent show`, and neither
// of those readers existed before the writer it verifies.
//
// No `MARK_INSTANT` beside the other two constants, and that absence is
// the point: `mark_file` takes no clock. See `filemark.rs` for the
// trigger that moves the one timestamp Python's statement does not name.

impl Fixture {
    /// Set a file's edit mode through the ported command.
    fn mark(
        &mut self,
        path: &str,
        mode: templedb_db::EditMode,
    ) -> anyhow::Result<templedb_db::MarkOutcome> {
        let project_id = self.project_id;
        let mut tx = self.writer.transaction()?;
        let outcome = templedb_db::mark_file(&mut tx, project_id, path, mode);
        match outcome {
            Ok(o) => {
                tx.commit()?;
                Ok(o)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }

    /// One file's `edit_mode` **through `file ls`**, as the reader
    /// renders it.
    ///
    /// `templedb_db::list_files`, not SQL written for this test, and the
    /// rendering rule applied on top: `file ls -l` prints a NULL as the
    /// word `immutable`. So the value this returns is the string a
    /// caller sees in a listing, which is what the sweep compares.
    ///
    /// `None` means the reader does not list the file at all — a
    /// `status = 'deleted'` row, which is the one case where this write
    /// succeeds and no reader can observe it.
    fn mode_through_ls(&self, path: &str) -> Option<String> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        templedb_db::list_files(&store, &self.slug, "")
            .unwrap()
            .into_iter()
            .find(|f| f.path == path)
            .map(|f| f.edit_mode.unwrap_or_else(|| "immutable".to_string()))
    }

    /// The paths `file ls --edit-mode <filter>` would list.
    ///
    /// The second of the two readers, and the one that makes the
    /// `immutable`-is-NULL asymmetry observable rather than theoretical.
    fn ls_filtered(&self, filter: templedb_db::EditModeFilter) -> Vec<String> {
        let url = scratch_url().unwrap();
        let store = templedb_db::PgStore::connect(&url).unwrap();
        templedb_db::list_files(&store, &self.slug, "")
            .unwrap()
            .into_iter()
            .filter(|f| filter.keeps(f.edit_mode.as_deref()))
            .map(|f| f.path)
            .collect()
    }
}

/// The write lands and **`file ls` sees it**, both ways.
///
/// The test the step exists for. `-l`'s rendered column moves, and the
/// `--edit-mode hot-reload` filter starts selecting the file — and
/// neither of those readers was written for this test or for this
/// command. Measured against Python on the copy: `file ls templedb-rust
/// -l --edit-mode hot-reload` printed one row, `    26 loc  hot-reload
/// .gitignore`, after the same write.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_mark_is_visible_to_both_of_file_ls_readers() {
    let mut f = fixture!("wp-mark-visible");
    f.set("hot.txt", "reload me\n", None).unwrap();
    f.set("cold.txt", "leave me\n", None).unwrap();

    assert_eq!(
        f.mode_through_ls("hot.txt").as_deref(),
        Some("immutable"),
        "an unmarked row is NULL and `file ls -l` prints the word"
    );
    assert!(f
        .ls_filtered(templedb_db::EditModeFilter::Exactly("hot-reload"))
        .is_empty());

    let out = f.mark("hot.txt", templedb_db::EditMode::HotReload).unwrap();
    assert_eq!(out.file_id, f.file_id("hot.txt"));
    assert_eq!(out.previous, None, "it had never been marked");

    assert_eq!(f.mode_through_ls("hot.txt").as_deref(), Some("hot-reload"));
    assert_eq!(
        f.mode_through_ls("cold.txt").as_deref(),
        Some("immutable"),
        "the neighbour must not move: the UPDATE's self-join is on the primary key"
    );
    assert_eq!(
        f.ls_filtered(templedb_db::EditModeFilter::Exactly("hot-reload")),
        vec!["hot.txt".to_string()]
    );
    assert_eq!(
        f.ls_filtered(templedb_db::EditModeFilter::NonImmutable),
        vec!["hot.txt".to_string()],
        "`non-immutable` is the filter that catches anything opted out"
    );
}

/// Marking back to `immutable` writes a NULL, and the row then fails
/// the filter of the same name.
///
/// Both halves are Python's and neither is obvious from one side alone.
/// The write is `None if args.edit_mode == 'immutable' else ...`; the
/// filter is a raw column comparison, so `--edit-mode immutable`
/// matches the string and not the NULL that means it. A port that
/// stored the word would pass a round-trip test and diverge from
/// Python's listing on every row it had written.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn immutable_is_stored_as_a_null_and_the_filter_of_that_name_misses_it() {
    let mut f = fixture!("wp-mark-immutable");
    f.set("x.txt", "hi\n", None).unwrap();

    f.mark("x.txt", templedb_db::EditMode::LiveSymlink).unwrap();
    assert_eq!(f.mode_through_ls("x.txt").as_deref(), Some("live-symlink"));

    let back = f.mark("x.txt", templedb_db::EditMode::Immutable).unwrap();
    assert_eq!(
        back.previous.as_deref(),
        Some("live-symlink"),
        "the statement returns the value it replaced"
    );
    assert_eq!(
        f.mode_through_ls("x.txt").as_deref(),
        Some("immutable"),
        "`file ls -l` renders the NULL as the word"
    );
    assert!(
        f.ls_filtered(templedb_db::EditModeFilter::Exactly("immutable"))
            .is_empty(),
        "and `--edit-mode immutable` lists nothing, because it compares the raw column"
    );
    assert!(f
        .ls_filtered(templedb_db::EditModeFilter::NonImmutable)
        .is_empty());
}

/// The single statement returns the value it replaced, across a chain
/// of marks.
///
/// Python prints `old → new` from a `SELECT` issued before its
/// `UPDATE`; this port's `RETURNING was.edit_mode` is the same value
/// from one command. The chain is what checks it rather than a single
/// transition: an implementation that returned the *new* value would
/// agree with this test on the first mark and on nothing after it.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_returned_previous_value_is_the_one_being_overwritten() {
    let mut f = fixture!("wp-mark-chain");
    f.set("c.txt", "hi\n", None).unwrap();

    let steps = [
        (templedb_db::EditMode::HotReload, None),
        (
            templedb_db::EditMode::LiveSymlink,
            Some("hot-reload".to_string()),
        ),
        (
            templedb_db::EditMode::Immutable,
            Some("live-symlink".to_string()),
        ),
        (templedb_db::EditMode::HotReload, None),
    ];
    for (mode, expected_previous) in steps {
        let out = f.mark("c.txt", mode).unwrap();
        assert_eq!(out.previous, expected_previous, "marking {mode:?}");
    }
}

/// Re-marking a file to the mode it already has succeeds and reports
/// the transition as a no-op.
///
/// Python's write is unconditional — measured on the copy, the second
/// `--edit-mode hot-reload` printed `edit_mode hot-reload →
/// hot-reload`, exited 0 and still fired the `updated_at` trigger.
/// Reproduced rather than short-circuited: a port that skipped the
/// statement would print the same line and the two databases would
/// disagree on a column neither of them mirrors, which is the worst
/// available combination.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn re_marking_the_same_mode_is_a_noop_that_still_reports_success() {
    let mut f = fixture!("wp-mark-noop");
    f.set("n.txt", "hi\n", None).unwrap();

    f.mark("n.txt", templedb_db::EditMode::HotReload).unwrap();
    let again = f.mark("n.txt", templedb_db::EditMode::HotReload).unwrap();
    assert_eq!(again.previous.as_deref(), Some("hot-reload"));
    assert_eq!(
        templedb_db::mark_line(
            "p",
            "n.txt",
            again.previous.as_deref(),
            templedb_db::EditMode::HotReload
        ),
        "\u{2713} p/n.txt: edit_mode hot-reload \u{2192} hot-reload"
    );
    assert_eq!(f.mode_through_ls("n.txt").as_deref(), Some("hot-reload"));
}

/// A soft-deleted row is markable, and the write is then invisible to
/// every reader this port has.
///
/// Python's lookup has no `status` filter and its own `get_file_by_path`
/// doc comment says rows of any status come back. Measured on the copy:
/// `templedb file mark templedb-rust src/main.py --edit-mode
/// live-symlink` printed its success line, exited 0, wrote the column —
/// and `file ls -l --edit-mode live-symlink` listed nothing, because
/// `file ls` filters on `status`.
///
/// This is the only success in the seven writes with no cross-read
/// available, and it is asserted *as* that: the column moves, read
/// through the writer's own `RETURNING`, and the reader sees no file.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_soft_deleted_row_is_markable_and_no_reader_can_see_it() {
    let mut f = fixture!("wp-mark-soft-deleted");
    f.set("ghost.txt", "boo\n", None).unwrap();
    let file_id = f.file_id("ghost.txt");
    f.soft_delete("ghost.txt");
    assert_eq!(
        f.mode_through_ls("ghost.txt"),
        None,
        "`file ls` does not list a soft-deleted row at all"
    );

    let out = f
        .mark("ghost.txt", templedb_db::EditMode::LiveSymlink)
        .unwrap();
    assert_eq!(out.file_id, file_id, "the row was found despite its status");
    assert_eq!(out.previous, None);

    assert_eq!(
        f.mode_through_ls("ghost.txt"),
        None,
        "and still does not, so the write succeeded unobservably"
    );
    // The un-delete that would make it visible is `file set`'s, and it
    // leaves the column alone — so the mode survives the revival.
    f.set("ghost.txt", "back\n", None).unwrap();
    assert_eq!(
        f.mode_through_ls("ghost.txt").as_deref(),
        Some("live-symlink"),
        "`file set`'s un-delete names `status` and not `edit_mode`"
    );
}

/// A path with no row is refused, and the refusal writes nothing.
///
/// Python's `return 1` after `File not found:`, which this port reaches
/// as [`USAGE`]. The claim worth pinning is the second one: the lookup
/// and the write are **one statement** here, so there is no ordering to
/// get wrong — a `RETURNING` with no row is both the refusal and the
/// proof that nothing was written.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn marking_a_path_with_no_row_is_refused() {
    let mut f = fixture!("wp-mark-missing");
    f.set("real.txt", "hi\n", None).unwrap();

    let err = f
        .mark("imaginary.txt", templedb_db::EditMode::HotReload)
        .expect_err("there is no such file");
    assert_eq!(templedb_db::code_of(&err), templedb_db::USAGE);
    let msg = format!("{err:#}");
    assert!(msg.contains("imaginary.txt"), "{msg}");
    assert!(msg.contains("does not create one"), "{msg}");

    assert_eq!(
        f.mode_through_ls("real.txt").as_deref(),
        Some("immutable"),
        "the neighbour is untouched"
    );
}

/// A mark names one project's row, not every row with that path.
///
/// `project_files` is `UNIQUE (project_id, file_path)` and the fixture
/// deliberately writes the same path into two projects, which is the
/// shape that catches a `WHERE file_path = $1` missing its companion —
/// the same mistake `README.md in two projects` exists for in the
/// read-side fixture.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_mark_is_scoped_to_one_project() {
    let mut a = fixture!("wp-mark-scope-a");
    let mut b = fixture!("wp-mark-scope-b");
    a.set("shared.txt", "mine\n", None).unwrap();
    b.set("shared.txt", "mine too\n", None).unwrap();

    a.mark("shared.txt", templedb_db::EditMode::HotReload)
        .unwrap();

    assert_eq!(
        a.mode_through_ls("shared.txt").as_deref(),
        Some("hot-reload")
    );
    assert_eq!(
        b.mode_through_ls("shared.txt").as_deref(),
        Some("immutable"),
        "the other project's row must not move"
    );
}

/// **What the single statement buys under a concurrent write**,
/// measured, and with the case it does *not* measure named.
///
/// What it measures: a transaction that read the row, then had the row
/// changed under it by another transaction, then marked it. Python's
/// shape — `SELECT`, decide, `UPDATE` — would print the value from its
/// own earlier read, which is a transition that never happened. The
/// single statement reads the `from` side in the same snapshot as the
/// write, so it reports what it actually overwrote.
///
/// What it does **not** measure, stated because the mechanism is easy
/// to claim and hard to produce: the interleaving where A commits while
/// B's `UPDATE` is already blocked on the row lock. That one goes
/// through Postgres's `EvalPlanQual` recheck, and reaching it needs two
/// threads rather than two transactions driven in sequence. Here A
/// commits *before* B's statement is issued, so B's per-statement
/// snapshot — this is READ COMMITTED — already includes the commit and
/// both the target scan and the `FROM` self-join see it directly. No
/// recheck is involved and none is asserted.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_racing_mark_reports_the_value_it_actually_replaced() {
    let mut f = fixture!("wp-mark-race");
    f.set("r.txt", "hi\n", None).unwrap();
    f.mark("r.txt", templedb_db::EditMode::HotReload).unwrap();
    let project_id = f.project_id;

    // B's transaction opens before A's write lands, so its snapshot
    // predates it. The `UPDATE` itself is issued afterwards.
    let url = scratch_url().unwrap();
    let mut other = PgWriter::connect(&url).unwrap();
    let mut b_tx = other.transaction().unwrap();
    // Force the snapshot to be taken now rather than at the UPDATE:
    // READ COMMITTED takes a fresh snapshot per statement, so without a
    // read here "B opened first" would not mean anything.
    let seen: Option<String> = b_tx
        .query_one(
            "SELECT edit_mode FROM project_files
              WHERE project_id = $1 AND file_path = 'r.txt'",
            &[&project_id],
        )
        .unwrap()
        .get(0);
    assert_eq!(seen.as_deref(), Some("hot-reload"));

    // A commits a different mode.
    f.mark("r.txt", templedb_db::EditMode::LiveSymlink).unwrap();

    // B now marks. Its own snapshot says `hot-reload`; the row says
    // `live-symlink`.
    let out = templedb_db::mark_file(
        &mut b_tx,
        project_id,
        "r.txt",
        templedb_db::EditMode::Immutable,
    )
    .unwrap();
    b_tx.commit().unwrap();

    // Measured 2026-11-18: `live-symlink`. Both halves of the statement
    // read the same per-statement snapshot, which already holds A's
    // commit, so `RETURNING was.edit_mode` is the value this command
    // actually overwrote and not the one B's earlier SELECT saw. That is
    // the property the single statement was written for: Python's shape
    // — and a `SELECT` then `UPDATE` in this same transaction — would
    // have printed `hot-reload → immutable`, a transition that never
    // happened.
    assert_eq!(
        out.previous.as_deref(),
        Some("live-symlink"),
        "the reported `from` must be the value overwritten, not the one read earlier"
    );
    assert_eq!(f.mode_through_ls("r.txt").as_deref(), Some("immutable"));
}

/// The mark survives a commit, and the commit does not move it.
///
/// `edit_mode` is not in `vcs_file_states` and not in anything
/// `vcs commit-staged` writes, so this is a check that the two writes
/// are independent — the one claim about a new column that is cheap to
/// get wrong and expensive to notice, since the commit's `UPDATE
/// project_files` for a deletion is a hard `DELETE`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_marked_file_keeps_its_mode_across_a_commit() {
    let mut f = fixture!("wp-mark-commit");
    f.branch("main");
    let (_, session) = f.session();

    f.set_as("m.txt", "one\n", Some(session), true).unwrap();
    f.mark("m.txt", templedb_db::EditMode::HotReload).unwrap();
    f.commit("with a mode", None, session).unwrap();

    assert_eq!(f.read_back("m.txt").as_deref(), Some("one\n"));
    assert_eq!(
        f.mode_through_ls("m.txt").as_deref(),
        Some("hot-reload"),
        "the commit writes six tables and `project_files.edit_mode` is in none of them"
    );

    // And a second write to the same file leaves it alone too: `file
    // set`'s upsert names `status` and never this column.
    f.set("m.txt", "two\n", None).unwrap();
    assert_eq!(f.mode_through_ls("m.txt").as_deref(), Some("hot-reload"));
}

// ---------------------------------------------------------------------
// `file retype --apply`, the eighth write.
//
// The one write in this file whose *dry* half is already byte-diffed
// against Python in the sweep, so these tests are about the half the
// sweep cannot reach: the two SQL arms, and whether a reader sees what
// they wrote. The stdout is pinned in `retype.rs` against bytes measured
// from Python on a copy of the live database, which is the other half of
// the verification and the half a Postgres cannot provide.
// ---------------------------------------------------------------------

/// The update arm, cross-read through `search files`.
///
/// `search files` is the only reader in *either* implementation that
/// prints `file_type_id`'s resolved name, so this is the rarest shape
/// available here — the same one `file mark` had: a write whose effect
/// is visible through output the byte-diff sweep already verifies
/// against Python.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_update_arm_is_visible_through_search_files() {
    let mut f = fixture!("wp-retype-update");
    // `api_route` is the row `_get_file_type_id`'s old `LIMIT 1`
    // fallback used to hand out, which is the bug this command exists
    // to repair. `rust` is where the classifier puts a `.rs` path.
    let wrong = f.file_type("api_route", "backend");
    let right = f.file_type("rust", "backend");
    f.recorded("src/main.rs", wrong);

    assert_eq!(
        f.type_through_search("src/main.rs").as_deref(),
        Some("api_route"),
        "the fixture has to start wrong for the write to be observable"
    );

    let (proposal, applied) = f.retype("2026-11-19 12:00:00");
    assert_eq!(proposal.checked, 1);
    assert_eq!(applied.written, 1);
    assert_eq!(proposal.changes.len(), 1);
    assert_eq!(proposal.changes[0].from.as_deref(), Some("api_route"));
    assert_eq!(proposal.changes[0].to, "rust");
    // Nothing was created: both names were already there.
    assert!(applied.created.is_empty(), "{:?}", applied.created);

    assert_eq!(
        f.type_through_search("src/main.rs").as_deref(),
        Some("rust"),
        "the retype has to be visible to the reader the sweep diffs"
    );
    // The `right` id specifically, not merely a different one. An
    // UPDATE that pointed at a dangling id would make the file vanish
    // from `search files` and the assertion above would read as a
    // missing row rather than as a wrong type.
    assert_eq!(
        f.type_row("rust").map(|r| r.0),
        Some("backend".to_string()),
        "the resolve arm must not have rewritten the row it resolved"
    );
    assert_ne!(wrong, right);
}

/// The create arm writes the row Python writes, measured literal for
/// literal.
///
/// This is the arm the whole schema change exists for and the arm the
/// sweep structurally cannot reach: on the live database exactly one
/// classifier name (`kubernetes`, entry 112) has no `file_types` row,
/// and **zero of the 2,798 live paths classify as it**. So the only way
/// to observe it is to build the situation, which this does.
///
/// The three values asserted are the three columns the subset grew for:
/// Python's `INSERT OR IGNORE INTO file_types (type_name, category,
/// description) VALUES (?, 'uncategorized', 'Auto-registered by file
/// retype')` plus a `created_at` Python takes from
/// `DEFAULT (datetime('now'))` and this takes from the injected clock.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_create_arm_registers_the_type_python_does() {
    let mut f = fixture!("wp-retype-create");
    let wrong = f.file_type("api_route", "backend");
    f.recorded("deploy/app-k8s.yaml", wrong);
    // Tracked for cleanup *before* the write, because the fixture is
    // responsible for a row it is about to cause to exist and a panic
    // between here and the end would otherwise leak it.
    f.types.push("kubernetes".to_string());

    let (proposal, applied) = f.retype("2026-11-19 12:00:00");
    assert_eq!(applied.written, 1);
    assert_eq!(proposal.changes[0].to, "kubernetes");
    assert_eq!(
        applied.created,
        vec![("kubernetes".to_string(), applied.created[0].1)],
        "the one name the live `file_types` does not hold"
    );

    assert_eq!(
        f.type_row("kubernetes"),
        Some((
            templedb_db::AUTO_CATEGORY.to_string(),
            Some(templedb_db::AUTO_DESCRIPTION.to_string()),
            "2026-11-19 12:00:00".to_string(),
        )),
        "Python's two literals, plus the clock where Python has a DEFAULT"
    );
    // The row is reachable by the reader too, which is what makes the
    // insert useful rather than merely present: a `file_types` row the
    // view cannot join is a file that disappeared from `search files`.
    assert_eq!(
        f.type_through_search("deploy/app-k8s.yaml").as_deref(),
        Some("kubernetes")
    );
    // And the id came from the identity added for this step, not from
    // the fixture: above `api_route`'s `MAX(id) + 1000`.
    assert!(applied.created[0].1 > 0);
}

/// A second apply writes nothing and says so, which is Python's
/// docstring claim measured rather than quoted.
///
/// "Only rows whose current type differs from what the classifier says
/// are touched, so running it twice is a no-op." Measured on a copy of
/// the live database 2026-11-19: the second `--apply` printed
/// `Nothing to re-type (2423 active file(s) checked).` and exited 0.
///
/// It is also what makes the one-transaction divergence defensible —
/// see `retype.rs`. A half-finished retype is finished by re-running,
/// where a half-finished commit is a state the database should not hold.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_apply_is_a_noop() {
    let mut f = fixture!("wp-retype-twice");
    let wrong = f.file_type("api_route", "backend");
    f.file_type("rust", "backend");
    f.recorded("src/lib.rs", wrong);

    let (_, first) = f.retype("2026-11-19 12:00:00");
    assert_eq!(first.written, 1);

    // A different instant, so a write would be visible as a moved
    // timestamp rather than only as a count.
    let (proposal, second) = f.retype("2026-11-20 12:00:00");
    assert_eq!(second.written, 0);
    assert!(proposal.changes.is_empty());
    // One row still checked: the denominator is rows considered, which
    // is the arithmetic that makes `--from-type x` print `N of N`.
    assert_eq!(proposal.checked, 1);
    assert!(second.created.is_empty());
    assert_eq!(
        f.type_row("rust").map(|r| r.2),
        Some(STAGE_INSTANT.to_string()),
        "a no-op apply must not re-stamp the type it resolved"
    );
}

/// One `file_types` row per name, however many paths move to it.
///
/// Python's `type_ids` cache, and the thing it buys is not round trips:
/// without it the second path's `SELECT` would still find the row the
/// first path's `INSERT` created, so the *effect* is the same. What the
/// cache makes impossible is a second `INSERT` attempt, which under
/// `ON CONFLICT (type_name) DO NOTHING` would return no row and send
/// this port down the concurrent-insert branch for no reason.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn one_created_type_serves_every_path_that_wants_it() {
    let mut f = fixture!("wp-retype-cache");
    let wrong = f.file_type("api_route", "backend");
    f.recorded("a/app-k8s.yaml", wrong);
    f.recorded("b/other-k8s.yml", wrong);
    f.recorded("c/third-k8s.yaml", wrong);
    f.types.push("kubernetes".to_string());

    let (proposal, applied) = f.retype("2026-11-19 12:00:00");
    assert_eq!(proposal.checked, 3);
    assert_eq!(applied.written, 3);
    assert_eq!(
        applied.created.len(),
        1,
        "three paths, one type: {:?}",
        applied.created
    );
    // `k8s.yml` as well as `k8s.yaml` — the pattern is `k8s\.ya?ml$`,
    // and a transcription that dropped the `?` would move two of these
    // three and report the third as unresolved `text_file`.
    for path in ["a/app-k8s.yaml", "b/other-k8s.yml", "c/third-k8s.yaml"] {
        assert_eq!(
            f.type_through_search(path).as_deref(),
            Some("kubernetes"),
            "{path}"
        );
    }
    assert_eq!(proposal.unresolved, 0);
}

/// The proposal is read from the database being written, so the report
/// and the writes cannot disagree.
///
/// The property `propose_in_tx` exists for. Driven by moving a row
/// *out* of the write target's view between two applies: the row is
/// soft-deleted, and the next apply must neither list it nor touch it,
/// because `pf.status = 'active'` is evaluated inside the same
/// transaction that does the UPDATEs.
///
/// A port that proposed from the read handle would have answered from a
/// database where the row was still active — which is not a hypothetical
/// about this test but the normal case for the CLI, whose reader is the
/// parity mirror and whose writer is the scratch.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_proposal_comes_from_the_database_being_written() {
    let mut f = fixture!("wp-retype-same-db");
    let wrong = f.file_type("api_route", "backend");
    f.file_type("rust", "backend");
    let id = f.recorded("src/gone.rs", wrong);

    {
        let mut tx = f.writer.transaction().unwrap();
        tx.execute(
            "UPDATE project_files SET status = 'deleted' WHERE id = $1",
            &[&id],
        )
        .unwrap();
        tx.commit().unwrap();
    }

    let (proposal, applied) = f.retype("2026-11-19 12:00:00");
    assert_eq!(
        proposal.checked, 0,
        "the status filter runs in the write tx"
    );
    assert_eq!(applied.written, 0);
    // Still recorded as the wrong type, which is the point: a
    // soft-deleted row is outside this command on both sides, and
    // `file set`'s un-delete would bring it back still wrong.
    let mut tx = f.writer.transaction().unwrap();
    let row = tx
        .query_one(
            "SELECT file_type_id FROM project_files WHERE id = $1",
            &[&id],
        )
        .unwrap();
    let still: i64 = row.get(0);
    tx.commit().unwrap();
    assert_eq!(still, wrong);
}

/// `updated_at` is not moved, and the test says so rather than the
/// column being absent from everything.
///
/// Python's statement names it and this port's does not, which is the
/// *Known gaps* entry this step was supposed to be the reason to close
/// and did not. There is nothing to assert about the column — the
/// subset does not carry it — so what this pins is the statement: the
/// UPDATE names exactly one column, so the divergence is a property of
/// the SQL rather than of the schema, and it will still be a divergence
/// on the day the column arrives.
///
/// Asserted by elimination, which is the only way available: every
/// column `project_files` carries here is unchanged except
/// `file_type_id`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_update_touches_one_column_and_pythons_touches_two() {
    let mut f = fixture!("wp-retype-one-column");
    let wrong = f.file_type("api_route", "backend");
    f.file_type("rust", "backend");
    let id = f.recorded("src/one.rs", wrong);
    {
        // Values on the two nullable columns the subset carries, so
        // "unchanged" is a claim about data rather than about NULLs.
        let mut tx = f.writer.transaction().unwrap();
        tx.execute(
            "UPDATE project_files SET lines_of_code = 42, edit_mode = 'hot-reload'
              WHERE id = $1",
            &[&id],
        )
        .unwrap();
        tx.commit().unwrap();
    }

    let (_, applied) = f.retype("2026-11-19 12:00:00");
    assert_eq!(applied.written, 1);

    let mut tx = f.writer.transaction().unwrap();
    let row = tx
        .query_one(
            "SELECT project_id, file_path, status, lines_of_code, edit_mode
               FROM project_files WHERE id = $1",
            &[&id],
        )
        .unwrap();
    let got: (i64, String, Option<String>, Option<i64>, Option<String>) =
        (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4));
    tx.commit().unwrap();
    assert_eq!(
        got,
        (
            f.project_id,
            "src/one.rs".to_string(),
            Some("active".to_string()),
            Some(42),
            Some("hot-reload".to_string()),
        ),
        "the UPDATE names `file_type_id` and nothing else"
    );
}

// ---------------------------------------------------------------------
// `templedb commit <slug> <dir>`'s commit row, which is step 49's half
// of the transaction step 48 stopped above.
//
// Verified by cross-read, like everything else in this file, with one
// difference worth stating: `vcs_session_heads` has no reader in either
// implementation outside the block that writes it, so these tests
// select its columns themselves rather than going through a ported
// reader. There is no third party to ask.
//
// Every one of them pins the clock, and two of them pin two different
// instants in one test — the `updated_at` a second commit writes is one
// of the four values the advance arm is responsible for, and a single
// frozen instant would make it indistinguishable from the seed's.
// ---------------------------------------------------------------------

/// A session's first commit on an empty branch: a root, with the head
/// advanced and the private head seeded.
///
/// Four claims, and the last was a bug reproduction until upstream
/// fixed the bug on 2026-12-14:
///
/// - no `vcs_commit_parents` row, because there was no head to parent
///   from. Python's comment records that omitting the *read* is what
///   made 541 of templedb's 554 commits unreachable from any branch
///   head; this asserts the absence is the branch being empty and not
///   the read being missing, which the next test is the other half of.
/// - `vcs_branches.head_commit_id` is the new commit, written by
///   `advance_branch_head` where the live trigger would have fired.
/// - `vcs_commits.session_id` carries the session: migration 107's tag.
/// - `base_commit_id` is **NULL**, which is what the live schema
///   documents for a session that forked from an empty branch and what
///   `parent_commit_id` is here. It was the commit just written until
///   step 72 followed upstream; see `treecommit.rs`. This is the one
///   assertion in this file that asserts a value no live row holds —
///   0 of 116 on 2026-12-14, of which 115 were written by the old seed
///   and one by the fixed one, from a branch that was not empty.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_first_commit_on_an_empty_branch_seeds_a_null_base() {
    let mut f = fixture!("wp-tree-first");
    let branch = f.branch("main");
    let (sid, session) = f.session();
    assert_eq!(f.head(branch), None, "the branch starts empty");

    let row = f
        .tree_commit("first", Some(session), "2026-11-26 12:00:00")
        .unwrap();

    assert_eq!(row.branch.id, branch);
    assert_eq!(row.branch.name, "main");
    assert!(!row.branch.created, "the fixture made the branch");
    assert_eq!(row.branch.previous_head, None);
    assert_eq!(row.parent_commit_id, None);
    assert_eq!(f.parents(row.commit_id), Vec::new());
    assert_eq!(f.head(branch), Some(row.commit_id));
    assert_eq!(f.commit_session(row.commit_id), Some(sid));

    let head = f.session_head(sid, branch).expect("the seed arm ran");
    assert_eq!(
        head,
        (
            row.session_head.as_ref().unwrap().id,
            row.commit_id,
            None,
            "2026-11-26 12:00:00".to_string(),
        ),
        "base_commit_id is NULL — the branch was empty, so `parent_commit_id` is, \
         and since 2026-12-14 that is what the base is assigned from"
    );
    assert!(row.session_head.as_ref().unwrap().seeded);
}

/// A second commit by the same session advances the private head and
/// leaves the base alone.
///
/// This is the shape 28 of the 115 live rows are in — `base < head` —
/// and it used to be the shape that made the row un-publishable:
/// Python's `publish_session_head` compare-and-swapped
/// `vcs_branches.head_commit_id IS base_commit_id`, and after this test
/// the shared head is the session's *second* commit while the base
/// names its fork point, so the session was told to reconcile against
/// its own work. Upstream widened that CAS on 2026-12-14 to accept the
/// session's own tip as well, in the same revision as the base fix —
/// its comment says the two have to land together — so this state is
/// publishable now. The port writes the same rows either way: it has no
/// `publish`, and the assertions below are about the rows and not about
/// the verdict.
///
/// **An earlier session commits first here, and that is the fix's
/// doing.** Until 2026-12-14 this test opened on an empty branch and
/// still reached `base < head`, because the seed wrote the session's
/// own first commit. With the base assigned from `parent_commit_id`,
/// an empty branch seeds NULL and a second commit leaves NULL — which
/// the previous test already asserts. So reaching the `base < head`
/// shape now *requires* something on the branch beforehand, and the
/// requirement is worth the extra session: with a non-NULL base, "the
/// advance arm leaves the column alone" is an observation rather than
/// a pair of NULLs that an unconditional `SET base = NULL` would also
/// satisfy.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_commit_advances_the_private_head_and_pins_the_base() {
    let mut f = fixture!("wp-tree-advance");
    let branch = f.branch("main");
    let (_, earlier) = f.session();
    let (sid, session) = f.session();

    let fork_point = f
        .tree_commit("earlier", Some(earlier), "2026-11-26 11:00:00")
        .unwrap();
    let first = f
        .tree_commit("first", Some(session), "2026-11-26 12:00:00")
        .unwrap();
    let second = f
        .tree_commit("second", Some(session), "2026-11-26 13:00:00")
        .unwrap();

    // The parent edge this time, which is the half the empty-branch
    // test could not show.
    assert_eq!(second.parent_commit_id, Some(first.commit_id));
    assert_eq!(f.parents(second.commit_id), vec![first.commit_id]);
    assert_eq!(f.head(branch), Some(second.commit_id));

    // One row, not two: `UNIQUE (session_id, branch_id)` is why the
    // advance arm needs no tie-break.
    let sh = second.session_head.as_ref().unwrap();
    assert!(!sh.seeded, "the second commit takes the UPDATE arm");
    assert_eq!(sh.id, first.session_head.as_ref().unwrap().id);
    assert_eq!(
        f.session_head(sid, branch),
        Some((
            sh.id,
            second.commit_id,
            Some(fork_point.commit_id),
            "2026-11-26 13:00:00".to_string(),
        )),
        "head moves, base stays at the fork point — not at this session's own first \
         commit, which is what it named before 2026-12-14 — and updated_at is the \
         second clock"
    );
    assert_ne!(
        sh.base_commit_id,
        Some(first.commit_id),
        "the base is the fork point and not the session's own first commit, which \
         is the whole of the difference this step followed"
    );

    // The shared head and the recorded base disagree, which is the
    // case upstream's widened CAS needs its second alternative for.
    assert_ne!(f.head(branch), sh.base_commit_id);
    assert_eq!(
        f.head(branch),
        Some(sh.head_commit_id),
        "and the shared head is this session's own tip, which is that alternative"
    );
}

/// A second *session* records the commit it actually forked from.
///
/// This was the sharpest form of the bug, because here the correct
/// answer is a real commit rather than NULL: session B opens with the
/// branch pointing at A's commit, commits once, and the row it seeded
/// used to name B's own commit. Measured against CPython on a generated
/// SQLite database in `tests/tree_parity.rs`, which produced exactly
/// that — base 2 where the fork point was 1 — and which is also where
/// the fix was caught. Now both halves of `commit()` name A's commit,
/// and this test is the Postgres-side half of asserting they agree.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_session_records_the_commit_it_forked_from() {
    let mut f = fixture!("wp-tree-fork");
    let branch = f.branch("main");
    let (sid_a, a) = f.session();
    let (sid_b, b) = f.session();

    let first = f
        .tree_commit("from A", Some(a), "2026-11-26 12:00:00")
        .unwrap();
    let second = f
        .tree_commit("from B", Some(b), "2026-11-26 13:00:00")
        .unwrap();

    // B forked from A's commit: that is what the parent edge says.
    assert_eq!(second.parent_commit_id, Some(first.commit_id));

    // And that is what the base says too, which is the whole of the
    // 2026-12-14 fix: one quantity, read once, written twice.
    let sh = second.session_head.as_ref().unwrap();
    assert!(sh.seeded);
    assert_eq!(sh.base_commit_id, Some(first.commit_id));
    assert_eq!(
        sh.base_commit_id,
        second.parent_commit_id,
        "the base and the parent edge are the same read; before the fix the base \
         named B's own commit {:?} and the edge named A's",
        Some(second.commit_id)
    );

    // Two independent rows, one per session.
    assert_eq!(
        f.session_head(sid_a, branch).map(|r| r.1),
        Some(first.commit_id)
    );
    assert_eq!(
        f.session_head(sid_b, branch).map(|r| r.1),
        Some(second.commit_id)
    );
}

/// A project with no branch gets `main`, created as the default.
///
/// The bootstrap arm, which 7 of the 26 live projects are one commit
/// away from reaching. Two things are asserted beyond the row
/// appearing: that the new branch is marked default — `is_default = 1
/// if branch_name == 'main' else 0` upstream, and the caller only ever
/// passes `'main'` — and that this commit is a root, because a branch
/// that did not exist a statement ago cannot have a head.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_project_with_no_branch_bootstraps_main_as_the_default() {
    let mut f = fixture!("wp-tree-bootstrap");
    let (sid, session) = f.session();
    assert_eq!(f.branch_rows(), Vec::new(), "no branch to start with");

    let row = f
        .tree_commit("bootstrap", Some(session), "2026-11-26 12:00:00")
        .unwrap();

    assert!(row.branch.created);
    assert_eq!(row.branch.name, "main");
    assert_eq!(row.parent_commit_id, None);
    assert_eq!(
        f.branch_rows(),
        vec![(row.branch.id, "main".to_string(), Some(1_i32))],
        "one branch, named main, marked default"
    );
    assert_eq!(f.head(row.branch.id), Some(row.commit_id));
    assert_eq!(
        f.session_head(sid, row.branch.id).map(|r| r.1),
        Some(row.commit_id)
    );
}

/// With no session, the commit lands already published and writes no
/// private head.
///
/// `_resolve_session_id` catches every exception and returns `None`,
/// which is why this is a reachable state rather than a caller's
/// mistake — and `session_id IS NULL` means published, which is what
/// 1,745 of the 1,913 live commits hold. Both halves are asserted: the
/// column stays NULL *and* the table gains nothing, because a head row
/// with no session would be the worse of the two failures.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_commit_with_no_session_writes_no_private_head() {
    let mut f = fixture!("wp-tree-nosession");
    let branch = f.branch("main");

    let row = f
        .tree_commit("published", None, "2026-11-26 12:00:00")
        .unwrap();

    assert!(row.session_head.is_none());
    assert_eq!(f.commit_session(row.commit_id), None);
    assert_eq!(f.head(branch), Some(row.commit_id));

    let mut tx = f.writer.transaction().unwrap();
    let n: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM vcs_session_heads WHERE branch_id = $1",
            &[&branch],
        )
        .unwrap()
        .get(0);
    tx.commit().unwrap();
    assert_eq!(n, 0, "no session, no row");
}

/// The commit is visible to `vcs log` and the head advance is visible
/// to `vcs branch`, which is the cross-read this half can actually do.
///
/// The point of going through the readers rather than selecting
/// `vcs_commits` is the one the file header makes: the port writes and
/// the already-trusted read layer reads it back. `Visibility::Published`
/// would hide a session-owned commit, so this one takes no session —
/// the same choice `commit_staged`'s tests make and for the same
/// reason.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_commit_row_is_what_vcs_log_and_vcs_branch_read_back() {
    let mut f = fixture!("wp-tree-crossread");
    let branch = f.branch("main");

    let row = f
        .tree_commit("a readable message", None, "2026-11-26 12:00:00")
        .unwrap();

    let log = f.log();
    assert_eq!(log.len(), 1, "{log:#?}");
    assert_eq!(log[0].commit_hash, row.hash);
    assert_eq!(log[0].commit_message, "a readable message");
    assert_eq!(log[0].author, "write-parity");
    assert_eq!(log[0].commit_timestamp, "2026-11-26 12:00:00");
    assert_eq!(log[0].session_id, None, "no session means published");
    assert_eq!(log[0].branch_name, "main");

    let url = scratch_url().unwrap();
    let store = templedb_db::PgStore::connect(&url).unwrap();
    let branches = templedb_db::branches(&store, f.project_id).unwrap();
    let main = branches
        .iter()
        .find(|b| b.branch_name == "main")
        .expect("the branch reads back");
    assert_eq!(
        main.last_message.as_deref(),
        Some("a readable message"),
        "`vcs branch` resolves the head this commit advanced"
    );
    assert_eq!(main.commit_count, 1);
    let _ = branch;
}

/// `json.dumps(["a", "b", "c"])`, which is what `--tags "a, b ,c"`
/// renders to. A const rather than a literal at the use site so the
/// `", "` separator -- the detail `serde_json` would get wrong -- is
/// declared once and visible.
const TAGS_ABC: &str = "[\"a\", \"b\", \"c\"]";

// ---------------------------------------------------------------------
// Step 50's metadata block, verified by cross-read like the rest of this
// file — with the same caveat the session-head tests carry, for the same
// reason: `vcs_commit_metadata` has no reader in either implementation,
// so these select their own columns rather than going through a ported
// reader. There is no third party to ask.
//
// What these add over the `tree_parity` arm is the *engine*. The oracle
// asks whether the rule is still upstream's; these ask whether Postgres
// stores what the rule decided — and in particular whether a column the
// INSERT does not name comes back NULL, which is the claim the whole
// twelve-column subset rests on and which SQLite's `DEFAULT 0` hides.
// ---------------------------------------------------------------------

/// A commit with no metadata flags writes three content columns, and
/// the other six come back NULL.
///
/// This is the shape **654 of the 655 live rows** have, and it is the
/// only shape `templedb commit` can produce: the top-level alias
/// declares none of the ten flags, so the auto-detect is all that runs.
///
/// The sharp assertion is `is_breaking` and `ai_assisted` coming back
/// `Some(0)` rather than `None`. The mirrored subset gives neither
/// column a DEFAULT, so a `None` would mean the INSERT omitted it —
/// which is what a reading of `create_commit_metadata` that missed the
/// `False`-not-`None` defaults would produce. The live `DEFAULT 0` is
/// dead on both sides and this is where that is observable.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_commit_with_no_flags_still_writes_three_metadata_columns() {
    let mut f = fixture!("wp-meta-default");
    f.branch("main");
    let row = f
        .tree_commit("no flags", None, "2026-11-26 12:00:00")
        .unwrap();

    let (id, decided) = f
        .tree_commit_metadata(
            row.commit_id,
            &templedb_db::MetadataOptions::default(),
            1,
            "2026-11-26 12:00:00",
        )
        .unwrap();
    assert!(id > 0, "the identity column handed out an id");
    assert_eq!(decided.impact_level, "low");

    let got = f.metadata_row(row.commit_id).expect("the row was written");
    assert_eq!(
        got,
        (
            None,                    // intent
            None,                    // change_type
            None,                    // scope
            Some(0),                 // is_breaking -- NAMED, not defaulted
            Some("low".to_string()), // impact_level
            Some(0),                 // ai_assisted -- NAMED, not defaulted
            None,                    // ai_tool
            None,                    // confidence_level
            None,                    // tags
            "2026-11-26 12:00:00".to_string(),
        ),
        "the alias writes is_breaking, impact_level and ai_assisted and nothing else"
    );
}

/// Every flag at once, which only `templedb project commit` can say.
///
/// Nine columns, including the `--impact critical` the auto-detect never
/// produces and the `tags` array `json.dumps` rendered. The count passed
/// here would have banded to `high`, so the assertion that it is
/// `critical` is also the assertion that the flag wins.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn every_metadata_flag_reaches_its_column() {
    let mut f = fixture!("wp-meta-every");
    f.branch("main");
    let row = f
        .tree_commit("every flag", None, "2026-11-26 12:00:00")
        .unwrap();

    f.tree_commit_metadata(
        row.commit_id,
        &templedb_db::MetadataOptions {
            intent: Some("why this happened"),
            change_type: Some("feature"),
            scope: Some("api"),
            breaking: true,
            impact: Some("critical"),
            ai_assisted: true,
            ai_tool: Some("Claude"),
            confidence: Some("high"),
            tags: Some("a, b ,c"),
        },
        // A count that would have banded to `high` on its own.
        500,
        "2026-11-26 13:00:00",
    )
    .unwrap();

    let got = f.metadata_row(row.commit_id).expect("the row was written");
    assert_eq!(
        got,
        (
            Some("why this happened".to_string()),
            Some("feature".to_string()),
            Some("api".to_string()),
            Some(1),
            Some("critical".to_string()),
            Some(1),
            Some("Claude".to_string()),
            Some("high".to_string()),
            Some(TAGS_ABC.to_string()),
            "2026-11-26 13:00:00".to_string(),
        ),
        "--impact beats the band, and the clock is the injected one"
    );
}

/// `--ai-tool` without `--ai-assisted` reaches the database as nothing.
///
/// Upstream reads `ai_tool` inside the `if args.ai_assisted` block.
/// Asserted here through the engine as well as in the unit tests,
/// because the thing being claimed is that the column is not named — and
/// a column that is not named is only distinguishable from one named
/// NULL by what the schema would have defaulted it to.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_ai_tool_column_stays_null_without_the_ai_assisted_flag() {
    let mut f = fixture!("wp-meta-aitool");
    f.branch("main");
    let row = f
        .tree_commit("tool alone", None, "2026-11-26 12:00:00")
        .unwrap();

    f.tree_commit_metadata(
        row.commit_id,
        &templedb_db::MetadataOptions {
            ai_tool: Some("Claude"),
            ..templedb_db::MetadataOptions::default()
        },
        1,
        "2026-11-26 12:00:00",
    )
    .unwrap();

    let got = f.metadata_row(row.commit_id).expect("the row was written");
    assert_eq!(got.5, Some(0), "ai_assisted is named and false");
    assert_eq!(got.6, None, "ai_tool was dropped by upstream's nesting");
}

/// An empty tag array and an absent one are different rows.
///
/// `--tags ","` is a truthy string whose every part strips to nothing,
/// so `json.dumps([])` writes `[]`. `--tags ""` is falsy, so the column
/// is never named. The two look alike in a summary and are distinct in
/// the table, which is why both are pinned here rather than only the
/// interesting one.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_empty_tag_array_is_not_an_absent_one() {
    let mut f = fixture!("wp-meta-tags");
    f.branch("main");

    let empty_array = f
        .tree_commit("empty array", None, "2026-11-26 12:00:00")
        .unwrap();
    f.tree_commit_metadata(
        empty_array.commit_id,
        &templedb_db::MetadataOptions {
            tags: Some(","),
            ..templedb_db::MetadataOptions::default()
        },
        1,
        "2026-11-26 12:00:00",
    )
    .unwrap();
    assert_eq!(
        f.metadata_row(empty_array.commit_id).unwrap().8,
        Some("[]".to_string()),
        "a truthy string that strips to nothing is an empty array"
    );

    let absent = f
        .tree_commit("absent", None, "2026-11-26 12:01:00")
        .unwrap();
    f.tree_commit_metadata(
        absent.commit_id,
        &templedb_db::MetadataOptions {
            tags: Some(""),
            ..templedb_db::MetadataOptions::default()
        },
        1,
        "2026-11-26 12:01:00",
    )
    .unwrap();
    assert_eq!(
        f.metadata_row(absent.commit_id).unwrap().8,
        None,
        "a falsy string never names the column"
    );
}

/// One metadata row per commit: the second write is refused.
///
/// `commit_id` is UNIQUE in the live schema and the subset reproduces
/// it. Nothing in `commit()` can reach this — the commit id is minted
/// in the same transaction — so what the test pins is that the
/// constraint is carried, which matters because it is the only thing
/// standing between a re-run and two metadata rows disagreeing about
/// one commit.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_commit_cannot_have_two_metadata_rows() {
    let mut f = fixture!("wp-meta-unique");
    f.branch("main");
    let row = f.tree_commit("once", None, "2026-11-26 12:00:00").unwrap();

    f.tree_commit_metadata(
        row.commit_id,
        &templedb_db::MetadataOptions::default(),
        1,
        "2026-11-26 12:00:00",
    )
    .unwrap();
    let second = f.tree_commit_metadata(
        row.commit_id,
        &templedb_db::MetadataOptions::default(),
        1,
        "2026-11-26 12:00:00",
    );
    assert!(
        second.is_err(),
        "the UNIQUE on commit_id refused the second row"
    );

    // And the first row is still the only one, which is the half a
    // refusal alone does not show.
    let mut tx = f.writer.transaction().unwrap();
    let n: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM vcs_commit_metadata WHERE commit_id = $1",
            &[&row.commit_id],
        )
        .unwrap()
        .get(0);
    tx.commit().unwrap();
    assert_eq!(n, 1);
}

// ---------------------------------------------------------------------
// Step 52 — the three per-file writers of `templedb commit <slug> <dir>`
// ---------------------------------------------------------------------

/// The instant the step-52 commits land at.
const FILES_INSTANT: &str = "2026-11-28 09:00:00";

impl Fixture {
    /// `write_file_changes` on its own transaction.
    ///
    /// Takes a [`templedb_db::Changes`] built by hand rather than one
    /// from `scan_changes`, which is deliberate and is the property
    /// that makes these tests cheap: the block under test reads no
    /// tree, so a scan is an input to it and not a part of it. The
    /// scan's own agreement with Python is `tree_parity.rs`'s business
    /// and is already measured there over every tree TempleDB owns.
    fn tree_commit_files(
        &mut self,
        commit_id: i64,
        changes: &templedb_db::Changes,
    ) -> anyhow::Result<templedb_db::FilesWritten> {
        let clock = Clock::at(FILES_INSTANT).unwrap();
        let project_id = self.project_id;
        let mut tx = self.writer.transaction()?;
        let outcome =
            templedb_db::write_file_changes(&mut tx, &clock, project_id, commit_id, changes);
        match outcome {
            Ok(o) => {
                tx.commit()?;
                // Every type the create arm minted, handed to the
                // fixture's cleanup. `file_types` is scoped to nothing
                // — not to a project, not to a session — so a leaked
                // row is visible to the next run of every other test in
                // this file, and it also flips some *other* test's
                // create arm into its resolve arm silently. Found the
                // hard way: against a freshly re-schema'd scratch
                // database `file_types` is empty, so the very first
                // commit test minted `rust` and four unrelated tests
                // then failed on `file_types_type_name_key`.
                self.types.extend(o.file_types_registered.iter().cloned());
                Ok(o)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }

    /// The four `project_files` columns this step writes, by path —
    /// including a tombstoned row, which is what the reactivation test
    /// needs and what `read_back` deliberately cannot see.
    #[allow(clippy::type_complexity)]
    fn file_row(
        &mut self,
        path: &str,
    ) -> Option<(
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
    )> {
        let project_id = self.project_id;
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT id, status, file_name, component_name, file_type_id
                   FROM project_files
                  WHERE project_id = $1 AND file_path = $2",
                &[&project_id, &path],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
    }

    /// The `file_contents` row for a file: hash, size, lines, version
    /// and `updated_at`.
    ///
    /// Distinct from [`Fixture::content_row`] two thousand lines up,
    /// which omits the hash and the timestamp — the two columns this
    /// step's writers are the first to supply from the injected clock.
    #[allow(clippy::type_complexity)]
    fn committed_content(
        &mut self,
        file_id: i64,
    ) -> Option<(String, i64, Option<i64>, Option<i64>, String)> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT content_hash, file_size_bytes, line_count, version, updated_at
                   FROM file_contents WHERE file_id = $1 AND is_current = 1",
                &[&file_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
    }

    /// The `vcs_file_states` row for one (commit, file), at the six
    /// columns the two upserts write between them.
    ///
    /// `old_content_hash` is here because it is the one column of the
    /// seven that only `record_file_change`'s statement writes — see
    /// that function's comment for why a port that folded the two
    /// statements together would drop it with nothing noticing.
    #[allow(clippy::type_complexity)]
    fn file_state(
        &mut self,
        commit_id: i64,
        file_id: i64,
    ) -> Option<(
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<i64>,
    )> {
        let mut tx = self.writer.transaction().unwrap();
        let row = tx
            .query_opt(
                "SELECT file_path, change_type, content_hash, old_content_hash,
                        file_size, line_count
                   FROM vcs_file_states WHERE commit_id = $1 AND file_id = $2",
                &[&commit_id, &file_id],
            )
            .unwrap();
        tx.commit().unwrap();
        row.map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5)))
    }

    /// `(state, staged_by_session_id)` for every `vcs_working_state`
    /// row naming a file, newest branch first.
    fn working_rows(&mut self, file_id: i64) -> Vec<(String, Option<i64>, Option<String>)> {
        let mut tx = self.writer.transaction().unwrap();
        let rows = tx
            .query(
                "SELECT state, staged_by_session_id, content_hash
                   FROM vcs_working_state WHERE file_id = $1
                  ORDER BY branch_id, id",
                &[&file_id],
            )
            .unwrap();
        tx.commit().unwrap();
        rows.into_iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect()
    }

    /// Tombstone a path the way `_commit_deleted_file` does, so the
    /// reactivation arm has something to find.
    ///
    /// Hand-written rather than driven through `write_file_changes`
    /// itself, because a test whose setup is the code under test
    /// cannot distinguish "the arm works" from "the arm and its
    /// inverse are consistently wrong".
    fn tombstone(&mut self, file_id: i64) {
        let mut tx = self.writer.transaction().unwrap();
        tx.execute(
            "UPDATE project_files SET status = 'deleted' WHERE id = $1",
            &[&file_id],
        )
        .unwrap();
        tx.execute("DELETE FROM file_contents WHERE file_id = $1", &[&file_id])
            .unwrap();
        tx.commit().unwrap();
    }
}

/// A text [`templedb_db::ScanChange`], hashed and counted the way
/// `ContentStore.read_file_content` would.
fn text_change(
    kind: templedb_db::ChangeKind,
    path: &str,
    text: &str,
    file_id: Option<i64>,
    old_hash: Option<&str>,
) -> templedb_db::ScanChange {
    let content = templedb_db::FileContent {
        body: templedb_db::Body::Text {
            text: text.to_string(),
            line_count: templedb_db::count_lines(text),
        },
        file_size: text.len() as u64,
        hash_sha256: sha256_hex(text.as_bytes()),
    };
    templedb_db::ScanChange {
        kind,
        file_path: path.to_string(),
        file_id,
        old_hash: old_hash.map(str::to_string),
        content: Some(content),
    }
}

/// The deletion shape: no content, an `old_hash`, a resolved `file_id`.
fn deleted_change(path: &str, file_id: i64, old_hash: Option<&str>) -> templedb_db::ScanChange {
    templedb_db::ScanChange {
        kind: templedb_db::ChangeKind::Deleted,
        file_path: path.to_string(),
        file_id: Some(file_id),
        old_hash: old_hash.map(str::to_string),
        content: None,
    }
}

/// An otherwise-empty [`templedb_db::Changes`].
fn changes_of(
    added: Vec<templedb_db::ScanChange>,
    modified: Vec<templedb_db::ScanChange>,
    deleted: Vec<templedb_db::ScanChange>,
) -> templedb_db::Changes {
    templedb_db::Changes {
        added,
        modified,
        deleted,
        tracked_count: 0,
        lost: Vec::new(),
        skipped_unscanned: Vec::new(),
        skipped_path_only: Vec::new(),
        skipped_newer_than_tree: Vec::new(),
        deleted_debris: Vec::new(),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// An addition lands all five tables, and `component_name` is the stem.
///
/// The one assertion here that is about this step rather than about
/// SQL being accepted is `component_name`: `Path('src/thing.rs').stem`
/// is `'thing'`, which is `pathlib_basename` composed with `path_stem`
/// and is the pair whose rule CPython changed between 3.13 and 3.14.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_added_file_lands_the_row_the_blob_and_both_history_records() {
    let mut f = fixture!("wp-tc-added");
    // Seeded, so this test exercises `_get_file_type_id`'s **lookup**
    // arm and its sibling below exercises the create arm. The scratch
    // database's `file_types` is empty by design — `pg-scratch-schema`
    // builds the shape and not the data, and `mirror` must never point
    // at this database — so leaving it to chance would have silently
    // tested the create arm twice. Found exactly that way.
    let seeded_type = f.file_type(
        templedb_db::classify_path("src/thing.rs").unwrap_or(templedb_db::GENERIC_TEXT_TYPE),
        "source",
    );
    let row = f.tree_commit("add one", None, FILES_INSTANT).unwrap();
    let change = text_change(
        templedb_db::ChangeKind::Added,
        "src/thing.rs",
        "fn main() {}\n",
        None,
        None,
    );
    let hash = change.content.as_ref().unwrap().hash_sha256.clone();

    let written = f
        .tree_commit_files(row.commit_id, &changes_of(vec![change], vec![], vec![]))
        .unwrap();
    assert_eq!(written.files_processed, 1);
    assert_eq!(written.files.len(), 1);
    assert_eq!(written.files[0].kind, templedb_db::ChangeKind::Added);
    assert_eq!(written.files[0].content_hash.as_deref(), Some(&hash[..]));
    // The classifier's answer was in the table, so the lookup arm ran
    // and nothing was auto-registered.
    assert!(
        written.file_types_registered.is_empty(),
        "the lookup arm ran: {:?}",
        written.file_types_registered
    );

    let file_id = written.files[0].file_id;
    let (id, status, file_name, component, type_id) = f.file_row("src/thing.rs").unwrap();
    assert_eq!(id, file_id);
    assert_eq!(status.as_deref(), Some("active"));
    assert_eq!(file_name.as_deref(), Some("thing.rs"));
    assert_eq!(component.as_deref(), Some("thing"));
    assert_eq!(
        type_id,
        Some(seeded_type),
        "the classifier resolved the seeded row rather than minting one"
    );

    // The blob, at `commit()`'s `content_type` and not `file set`'s.
    let (ctype, text, blob, size) = f.blob(&hash).unwrap();
    assert_eq!(ctype, "text");
    assert_eq!(text.as_deref(), Some("fn main() {}\n"));
    assert_eq!(blob, None);
    assert_eq!(size, 13);

    // The current content, at version 1 and the injected instant.
    let (chash, csize, clines, cversion, cupdated) = f.committed_content(file_id).unwrap();
    assert_eq!(chash, hash);
    assert_eq!(csize, 13);
    assert_eq!(clines, Some(1));
    assert_eq!(cversion, Some(1));
    assert_eq!(cupdated, FILES_INSTANT);

    // One `vcs_file_states` row from two statements: the hash, size and
    // line count are the second statement's, `old_content_hash` is the
    // first's and is NULL because an addition replaces nothing.
    let (vpath, vtype, vhash, vold, vsize, vlines) = f.file_state(row.commit_id, file_id).unwrap();
    assert_eq!(vpath.as_deref(), Some("src/thing.rs"));
    assert_eq!(vtype, "added");
    assert_eq!(vhash.as_deref(), Some(&hash[..]));
    assert_eq!(vold, None);
    assert_eq!(vsize, Some(13));
    assert_eq!(vlines, Some(1));

    // And the content is visible to `file cat`'s own reader, which is
    // what makes this a cross-read rather than a round-trip.
    assert_eq!(
        f.read_back("src/thing.rs").as_deref(),
        Some("fn main() {}\n")
    );
}

/// `component_name` is `Path(p).stem` over the **basename**, on the
/// four shapes where that is not the obvious answer.
///
/// Three of the four are shapes CPython 3.14 answers differently from
/// the 3.13.15 interpreter the installed `templedb` launcher `exec`s,
/// which is why they are pinned here through the engine as well as in
/// the unit tests: `a.` is `'a.'` on 3.13 and `'a'` on 3.14, and
/// `..a` is `'.'` on 3.13 and `'..a'` on 3.14.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_component_name_is_cpython_3_13s_stem_of_the_basename() {
    let mut f = fixture!("wp-tc-stem");
    let row = f.tree_commit("stems", None, FILES_INSTANT).unwrap();
    // (path, file_name, component_name) — the middle column is
    // `pathlib_basename` and the last is `path_stem` of it.
    let cases: [(&str, &str, &str); 5] = [
        ("deep/dir/a.tar.gz", "a.tar.gz", "a.tar"),
        ("dir/.gitignore", ".gitignore", ".gitignore"),
        ("trailing.", "trailing.", "trailing."),
        ("..leading", "..leading", "."),
        ("plain", "plain", "plain"),
    ];
    let added: Vec<_> = cases
        .iter()
        .map(|(path, _, _)| {
            text_change(
                templedb_db::ChangeKind::Added,
                path,
                &format!("content of {path}\n"),
                None,
                None,
            )
        })
        .collect();
    let written = f
        .tree_commit_files(row.commit_id, &changes_of(added, vec![], vec![]))
        .unwrap();
    assert_eq!(written.files_processed, 5);

    for (path, want_name, want_component) in cases {
        let (_, _, file_name, component, _) = f
            .file_row(path)
            .unwrap_or_else(|| panic!("no project_files row for {path}"));
        assert_eq!(file_name.as_deref(), Some(want_name), "file_name of {path}");
        assert_eq!(
            component.as_deref(),
            Some(want_component),
            "component_name of {path}"
        );
    }
}

/// Re-adding a tombstoned path reactivates the row instead of
/// colliding with `UNIQUE (project_id, file_path)`.
///
/// This is the arm upstream's comment calls out: the scan reports the
/// path as an *addition* because `get_files_for_project` filters
/// `status = 'active'` and cannot see the tombstone, so a plain INSERT
/// would raise. The assertion that matters is the id — the same row
/// came back, rather than a second one being minted beside it.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn re_adding_a_tombstoned_path_reactivates_the_row_it_already_had() {
    let mut f = fixture!("wp-tc-undelete");
    f.set("old.rs", "fn old() {}\n", None).unwrap();
    let (original_id, _, _, _, _) = f.file_row("old.rs").unwrap();
    f.tombstone(original_id);
    assert_eq!(
        f.file_row("old.rs").unwrap().1.as_deref(),
        Some("deleted"),
        "setup tombstoned the row"
    );
    // `file set`'s INSERT names neither column, so both are NULL going
    // in — which is what makes the UPDATE's effect on them visible.
    assert_eq!(f.file_row("old.rs").unwrap().2, None);

    let row = f.tree_commit("re-add", None, FILES_INSTANT).unwrap();
    let written = f
        .tree_commit_files(
            row.commit_id,
            &changes_of(
                vec![text_change(
                    templedb_db::ChangeKind::Added,
                    "old.rs",
                    "fn new() {}\n",
                    None,
                    None,
                )],
                vec![],
                vec![],
            ),
        )
        .unwrap();

    assert_eq!(
        written.files[0].file_id, original_id,
        "the tombstoned row was reactivated, not replaced"
    );
    let (id, status, file_name, component, _) = f.file_row("old.rs").unwrap();
    assert_eq!(id, original_id);
    assert_eq!(status.as_deref(), Some("active"));
    assert_eq!(file_name.as_deref(), Some("old.rs"));
    assert_eq!(component.as_deref(), Some("old"));

    // Exactly one row at that path, which is the half the id alone
    // does not establish.
    let project_id = f.project_id;
    let mut tx = f.writer.transaction().unwrap();
    let n: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM project_files
              WHERE project_id = $1 AND file_path = 'old.rs'",
            &[&project_id],
        )
        .unwrap()
        .get(0);
    tx.commit().unwrap();
    assert_eq!(n, 1);
    assert_eq!(f.read_back("old.rs").as_deref(), Some("fn new() {}\n"));
}

/// A modification bumps `version` and records `old_content_hash`.
///
/// Two claims in one test because they are the two halves of the same
/// statement pair: the version is the UPDATE's `version + 1`, and the
/// old hash is the only thing `record_file_change` contributes that
/// survives the snapshot upsert that follows it.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_modification_bumps_the_version_and_keeps_the_hash_it_replaced() {
    let mut f = fixture!("wp-tc-modified");
    f.set("src/a.rs", "fn old() {}\n", None).unwrap();
    let (file_id, _, _, _, _) = f.file_row("src/a.rs").unwrap();
    let (before_hash, _, _, before_version, _) = f.committed_content(file_id).unwrap();
    assert_eq!(before_version, Some(1));

    let row = f.tree_commit("modify", None, FILES_INSTANT).unwrap();
    let change = text_change(
        templedb_db::ChangeKind::Modified,
        "src/a.rs",
        "fn new() {}\nfn more() {}\n",
        Some(file_id),
        Some(&before_hash),
    );
    let new_hash = change.content.as_ref().unwrap().hash_sha256.clone();
    let written = f
        .tree_commit_files(row.commit_id, &changes_of(vec![], vec![change], vec![]))
        .unwrap();
    assert_eq!(written.files_processed, 1);
    assert_eq!(written.files[0].file_id, file_id);

    let (chash, _, clines, cversion, cupdated) = f.committed_content(file_id).unwrap();
    assert_eq!(chash, new_hash);
    assert_eq!(clines, Some(2));
    assert_eq!(cversion, Some(2), "version = version + 1");
    assert_eq!(cupdated, FILES_INSTANT);

    let (_, vtype, vhash, vold, vsize, vlines) = f.file_state(row.commit_id, file_id).unwrap();
    assert_eq!(vtype, "modified");
    assert_eq!(vhash.as_deref(), Some(&new_hash[..]));
    assert_eq!(
        vold.as_deref(),
        Some(&before_hash[..]),
        "old_content_hash is record_file_change's only surviving column"
    );
    assert_eq!(vsize, Some(25));
    assert_eq!(vlines, Some(2));

    // Exactly one `project_files` row and one `file_contents` row: a
    // modification adds neither.
    let (same_id, status, _, _, _) = f.file_row("src/a.rs").unwrap();
    assert_eq!(same_id, file_id);
    assert_eq!(status.as_deref(), Some("active"));
}

/// The modification whose `file_contents` row does not exist, which
/// upstream reached through `vcs status --refresh` and a bare UPDATE.
///
/// The bug this reproduces the *fix* for: a plain UPDATE touched
/// nothing, and the `vcs_file_states` row written afterwards then
/// claimed the file held content that no `file_contents` row pointed
/// at. "The commit reported success, the blob landed in
/// `content_blobs`, and the index never pointed at it." The fallback
/// INSERT is what closes it, and the assertion that it is reached is
/// `version = 1` — the UPDATE arm would have had nothing to increment.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_modification_with_no_current_content_row_inserts_one_at_version_1() {
    let mut f = fixture!("wp-tc-pathonly");
    // A path-only row: `project_files` with no `file_contents`. This is
    // exactly `Fixture::tombstone`'s effect minus the status flip, and
    // it is written by hand for the same reason — the state has to
    // exist independently of the code being tested.
    let project_id = f.project_id;
    let file_id: i64 = {
        let mut tx = f.writer.transaction().unwrap();
        let id: i64 = tx
            .query_one(
                "INSERT INTO project_files (project_id, file_path, status)
                 VALUES ($1, 'ghost.rs', 'active') RETURNING id",
                &[&project_id],
            )
            .unwrap()
            .get(0);
        tx.commit().unwrap();
        id
    };
    assert!(
        f.committed_content(file_id).is_none(),
        "setup left the path with no current content"
    );

    let row = f
        .tree_commit("fill the ghost", None, FILES_INSTANT)
        .unwrap();
    let change = text_change(
        templedb_db::ChangeKind::Modified,
        "ghost.rs",
        "fn real() {}\n",
        Some(file_id),
        None,
    );
    let hash = change.content.as_ref().unwrap().hash_sha256.clone();
    f.tree_commit_files(row.commit_id, &changes_of(vec![], vec![change], vec![]))
        .unwrap();

    let (chash, csize, clines, cversion, cupdated) = f
        .committed_content(file_id)
        .expect("the fallback INSERT created the row the UPDATE could not find");
    assert_eq!(chash, hash);
    assert_eq!(csize, 13);
    assert_eq!(clines, Some(1));
    assert_eq!(
        cversion,
        Some(1),
        "the fallback arm writes a literal 1, not version + 1"
    );
    assert_eq!(cupdated, FILES_INSTANT);
    // The history row and the index now agree, which is the thing the
    // bug broke.
    let (_, _, vhash, _, _, _) = f.file_state(row.commit_id, file_id).unwrap();
    assert_eq!(vhash.as_deref(), Some(&hash[..]));
    assert_eq!(f.read_back("ghost.rs").as_deref(), Some("fn real() {}\n"));
}

/// A deletion tombstones the row, drops the content and records
/// `'DELETED'`-or-the-old-hash.
///
/// The `project_files` row **survives**, which is where this command
/// and `vcs commit-staged` part company — that one hard-deletes it.
/// Both behaviours are upstream's and neither is ported from the other.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_deletion_tombstones_the_row_and_keeps_the_path_in_history() {
    let mut f = fixture!("wp-tc-deleted");
    f.set("gone.rs", "fn gone() {}\n", None).unwrap();
    let (file_id, _, _, _, _) = f.file_row("gone.rs").unwrap();
    let (old_hash, _, _, _, _) = f.committed_content(file_id).unwrap();

    let row = f.tree_commit("delete one", None, FILES_INSTANT).unwrap();
    let written = f
        .tree_commit_files(
            row.commit_id,
            &changes_of(
                vec![],
                vec![],
                vec![deleted_change("gone.rs", file_id, Some(&old_hash))],
            ),
        )
        .unwrap();
    assert_eq!(written.files_processed, 1);
    assert_eq!(written.files[0].kind, templedb_db::ChangeKind::Deleted);
    assert_eq!(
        written.files[0].content_hash, None,
        "a deletion names no content for the snapshot block"
    );

    // Tombstoned, not removed.
    let (same_id, status, _, _, _) = f
        .file_row("gone.rs")
        .expect("the project_files row survives a committed deletion here");
    assert_eq!(same_id, file_id);
    assert_eq!(status.as_deref(), Some("deleted"));
    // The content row is gone, so `file cat` cannot see it either.
    assert!(f.committed_content(file_id).is_none());
    assert_eq!(f.read_back("gone.rs"), None);

    // The history row keeps the path and the hash that was there.
    //
    // `file_size` is 0 and `line_count` is **NULL**, and the NULL is the
    // assertion that matters: this is the one of upstream's three
    // `vcs_file_states` upserts whose `DO UPDATE SET` names neither
    // column, so the literal zeros in its `VALUES` reach a row
    // `record_file_change` already inserted and are discarded. 0 is
    // that statement's own literal; NULL is the column it never names.
    //
    // This assertion read `Some(0)` in the first draft of step 52,
    // because the port wrote one five-column `DO UPDATE` for all three
    // writers and the test was written against the port instead of
    // against Python's source. Live on 2026-11-28: 1,012 of the 1,825
    // `change_type = 'deleted'` rows hold NULL here.
    let (vpath, vtype, vhash, vold, vsize, vlines) = f.file_state(row.commit_id, file_id).unwrap();
    assert_eq!(vpath.as_deref(), Some("gone.rs"));
    assert_eq!(vtype, "deleted");
    assert_eq!(vhash.as_deref(), Some(&old_hash[..]));
    assert_eq!(vold.as_deref(), Some(&old_hash[..]));
    assert_eq!(vsize, Some(0));
    assert_eq!(
        vlines, None,
        "upstream's deletion upsert does not name `line_count`, so the row keeps \
         the NULL `record_file_change` left"
    );
}

/// A deletion with no `old_hash` writes the `'DELETED'` sentinel.
///
/// `change.old_hash or 'DELETED'`, and the branch is reachable from a
/// real scan: `scan_changes` leaves `old_hash` NULL for a tracked path
/// whose current content row holds a NULL hash. 29 live
/// `vcs_file_states` rows carry a NULL here instead and predate the
/// sentinel.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_deletion_with_no_old_hash_writes_the_sentinel() {
    let mut f = fixture!("wp-tc-sentinel");
    f.set("nohash.rs", "fn x() {}\n", None).unwrap();
    let (file_id, _, _, _, _) = f.file_row("nohash.rs").unwrap();
    let row = f
        .tree_commit("delete unhashed", None, FILES_INSTANT)
        .unwrap();
    f.tree_commit_files(
        row.commit_id,
        &changes_of(
            vec![],
            vec![],
            vec![deleted_change("nohash.rs", file_id, None)],
        ),
    )
    .unwrap();
    let (_, vtype, vhash, vold, _, _) = f.file_state(row.commit_id, file_id).unwrap();
    assert_eq!(vtype, "deleted");
    assert_eq!(vhash.as_deref(), Some("DELETED"));
    assert_eq!(vold, None, "there was no hash to record as the old one");
}

/// `_settle_working_state` retires the row holding the committed bytes
/// and leaves a row holding different bytes alone.
///
/// The scoping is the whole of this function and the reason it exists:
/// upstream measured **38 of 288 rows on `bza` stuck at
/// `state = 'modified'` for two days** because the added and modified
/// paths did not clear them. Scoped by `content_hash` rather than by
/// `file_id`, so another session's genuinely pending edit survives —
/// which is the half a test that only checked the first row would miss.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn settling_the_working_state_retires_the_committed_hash_and_only_that() {
    let mut f = fixture!("wp-tc-settle");
    // `set_as`'s stage resolves a branch and there is none until
    // something mints one, which `a_write_with_a_session_stages_the_
    // new_hash` already establishes. Minted here rather than left to
    // `tree_commit` below, because the stage has to exist *before* the
    // commit that retires it.
    f.branch("main");
    let (session_id, session) = f.session();
    // Two files, each with a staged working-state row. One will be
    // committed with the bytes it holds; the other is committed with
    // *different* bytes, which is another session's pending edit.
    f.set_as("same.rs", "fn same() {}\n", Some(session), true)
        .unwrap();
    f.set_as("other.rs", "fn pending() {}\n", Some(session), true)
        .unwrap();
    let (same_id, _, _, _, _) = f.file_row("same.rs").unwrap();
    let (other_id, _, _, _, _) = f.file_row("other.rs").unwrap();
    let (same_hash, _, _, _, _) = f.committed_content(same_id).unwrap();
    let (other_hash, _, _, _, _) = f.committed_content(other_id).unwrap();

    // Both staged, both naming their own content.
    assert_eq!(f.working_rows(same_id).len(), 1);
    assert_eq!(f.working_rows(other_id).len(), 1);
    // `'added'`, not `'modified'`: `file set`'s stage classifies by
    // whether the file had content before, and both of these are new.
    // The state the settle test is about is "not `unmodified`", and
    // spelling the actual value keeps that from being asserted by a
    // string that happens to be right for the wrong reason.
    assert_eq!(f.working_rows(same_id)[0].0, "added");
    assert_eq!(f.working_rows(other_id)[0].0, "added");

    let row = f.tree_commit("settle", None, FILES_INSTANT).unwrap();
    f.tree_commit_files(
        row.commit_id,
        &changes_of(
            vec![],
            vec![
                // Committed with the bytes the staged row holds: its
                // row has nothing left to report.
                text_change(
                    templedb_db::ChangeKind::Modified,
                    "same.rs",
                    "fn same() {}\n",
                    Some(same_id),
                    Some(&same_hash),
                ),
                // Committed with different bytes: the staged row is a
                // real pending edit and must survive.
                text_change(
                    templedb_db::ChangeKind::Modified,
                    "other.rs",
                    "fn committed() {}\n",
                    Some(other_id),
                    Some(&other_hash),
                ),
            ],
            vec![],
        ),
    )
    .unwrap();

    let settled = f.working_rows(same_id);
    assert_eq!(settled.len(), 1, "the row is retired, not deleted");
    assert_eq!(settled[0].0, "unmodified");
    assert_eq!(settled[0].1, None, "staged_by_session_id is cleared");

    let survived = f.working_rows(other_id);
    assert_eq!(survived.len(), 1);
    assert_eq!(
        survived[0].0, "added",
        "a row holding different bytes is another session's pending edit"
    );
    assert_eq!(survived[0].1, Some(session_id), "and it keeps its session");
}

/// A committed deletion deletes the working-state row outright, where
/// an addition or a modification only retires it.
///
/// The asymmetry is upstream's, and it is unscoped by hash where
/// `_settle_working_state` is scoped — so another session's pending
/// edit to a file being deleted goes with it. Reproduced, and asserted
/// in the direction that makes the asymmetry visible rather than only
/// the direction that makes it look tidy.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_committed_deletion_deletes_the_working_state_rather_than_retiring_it() {
    let mut f = fixture!("wp-tc-settle-del");
    f.branch("main");
    let (_session_id, session) = f.session();
    f.set_as("doomed.rs", "fn doomed() {}\n", Some(session), true)
        .unwrap();
    let (file_id, _, _, _, _) = f.file_row("doomed.rs").unwrap();
    let (hash, _, _, _, _) = f.committed_content(file_id).unwrap();
    assert_eq!(f.working_rows(file_id).len(), 1);

    let row = f.tree_commit("delete staged", None, FILES_INSTANT).unwrap();
    f.tree_commit_files(
        row.commit_id,
        &changes_of(
            vec![],
            vec![],
            vec![deleted_change("doomed.rs", file_id, Some(&hash))],
        ),
    )
    .unwrap();
    assert!(
        f.working_rows(file_id).is_empty(),
        "the deletion subsumes any prior staged edit, row and all"
    );
}

/// Migration 127's `link_intent_to_commit`, reproduced: committing the
/// bytes an applied intent proposed sets its `applied_commit_id`.
///
/// The trigger is the **only writer of that column anywhere** —
/// nothing in upstream's Python issues the UPDATE — and the column is
/// in the mirrored subset, so a port that left it to a database with no
/// triggers would diverge invisibly to all three sweeps at once. Live,
/// 2026-11-28: 1,631 of 2,125 rows carry one, against the 980
/// migration 127 backfilled.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn committing_an_intents_bytes_links_it_to_the_commit() {
    let mut f = fixture!("wp-tc-intentlink");
    // `file set` records an intent and marks it applied immediately,
    // which is the state the trigger matches on.
    let out = f.set("linked.rs", "fn linked() {}\n", None).unwrap();
    let intent_id = out
        .intent_id
        .expect("`file set` recorded an applied intent");
    let (file_id, _, _, _, _) = f.file_row("linked.rs").unwrap();
    let (hash, _, _, _, _) = f.committed_content(file_id).unwrap();
    assert_eq!(f.intent(intent_id).applied_commit_id, None);

    // The commit has to be no earlier than the intent: the trigger's
    // `ei.created_at <= c.commit_timestamp` bound is what stops a file
    // that oscillates A -> B -> A from letting an old intent be claimed
    // by a much later commit.
    let row = f
        .tree_commit("land the intent", None, FILES_INSTANT)
        .unwrap();
    f.tree_commit_files(
        row.commit_id,
        &changes_of(
            vec![],
            vec![text_change(
                templedb_db::ChangeKind::Modified,
                "linked.rs",
                "fn linked() {}\n",
                Some(file_id),
                Some(&hash),
            )],
            vec![],
        ),
    )
    .unwrap();

    assert_eq!(
        f.intent(intent_id).applied_commit_id,
        Some(row.commit_id),
        "the trigger's effect, spelled out in Rust"
    );
}

/// A committed **deletion** links no intent, because the hash
/// `record_file_change` passes is the literal `'DELETED'`.
///
/// This is the one place the two `vcs_file_states` statements disagree
/// about the hash, and it decides the trigger's input: the row ends up
/// holding the file's old hash, but the trigger saw `'DELETED'`, which
/// matches no `edit_intents.new_content_hash`. A port that had fired
/// the link from the second statement instead would have linked the
/// intent here — the wrong answer, arrived at by picking the more
/// obvious of two statements.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_committed_deletion_links_no_intent_even_though_the_row_holds_the_hash() {
    let mut f = fixture!("wp-tc-intentdel");
    let out = f.set("unlinked.rs", "fn unlinked() {}\n", None).unwrap();
    let intent_id = out.intent_id.unwrap();
    let (file_id, _, _, _, _) = f.file_row("unlinked.rs").unwrap();
    let (hash, _, _, _, _) = f.committed_content(file_id).unwrap();

    let row = f.tree_commit("delete it", None, FILES_INSTANT).unwrap();
    f.tree_commit_files(
        row.commit_id,
        &changes_of(
            vec![],
            vec![],
            vec![deleted_change("unlinked.rs", file_id, Some(&hash))],
        ),
    )
    .unwrap();

    // The row holds the hash the intent proposed...
    let (_, _, vhash, _, _, _) = f.file_state(row.commit_id, file_id).unwrap();
    assert_eq!(vhash.as_deref(), Some(&hash[..]));
    // ...and the intent is still unlinked, because the statement the
    // trigger fires on passed `'DELETED'`.
    assert_eq!(
        f.intent(intent_id).applied_commit_id,
        None,
        "the trigger's input is record_file_change's hash, not the row's"
    );
}

/// The arm no live row has ever reached: a classified type the
/// `file_types` table does not have gets auto-registered.
///
/// 0 of the 188 live rows are `'uncategorized'` and 0 carry the
/// `'Auto-registered on first commit'` description, so this is the
/// create arm's only test anywhere — the same situation step 49 found
/// for `get_or_create_branch`'s resolve arm, and the same reason to
/// test it: an arm the data cannot reach is the one a port is least
/// likely to be told it got wrong.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_unregistered_classified_type_is_minted_on_first_commit() {
    let mut f = fixture!("wp-tc-filetype");
    // The classifier's answer for this path, whatever it is, minus the
    // row — so the lookup misses and the create arm runs.
    let type_name = templedb_db::classify_path("src/thing.rs")
        .unwrap_or(templedb_db::GENERIC_TEXT_TYPE)
        .to_string();
    {
        let mut tx = f.writer.transaction().unwrap();
        tx.execute("DELETE FROM file_types WHERE type_name = $1", &[&type_name])
            .unwrap();
        tx.commit().unwrap();
    }
    f.types.push(type_name.clone());

    let row = f.tree_commit("mint a type", None, FILES_INSTANT).unwrap();
    let written = f
        .tree_commit_files(
            row.commit_id,
            &changes_of(
                vec![text_change(
                    templedb_db::ChangeKind::Added,
                    "src/thing.rs",
                    "fn t() {}\n",
                    None,
                    None,
                )],
                vec![],
                vec![],
            ),
        )
        .unwrap();
    assert_eq!(written.file_types_registered, vec![type_name.clone()]);

    let mut tx = f.writer.transaction().unwrap();
    let r = tx
        .query_one(
            "SELECT id, category, description, created_at
               FROM file_types WHERE type_name = $1",
            &[&type_name],
        )
        .unwrap();
    let (minted_id, category, description, created_at): (i64, String, Option<String>, String) =
        (r.get(0), r.get(1), r.get(2), r.get(3));
    tx.commit().unwrap();
    assert_eq!(category, "uncategorized");
    assert_eq!(
        description.as_deref(),
        Some("Auto-registered on first commit")
    );
    assert_eq!(created_at, FILES_INSTANT, "from the injected clock");

    // And the file points at the row that was just minted, which is
    // what distinguishes this from "a row exists".
    let (_, _, _, _, type_id) = f.file_row("src/thing.rs").unwrap();
    assert_eq!(type_id, Some(minted_id));
}

/// A binary addition writes `content_blob` and `content_type` =
/// `'binary'`, which is **not** what `file set` writes.
///
/// `fileset::store_blob` spells the same column `'binary_asset'`, and
/// the two values really do coexist live — 102 rows are `'binary'` and
/// 2 are `'binary_asset'`. This is the assertion that keeps the two
/// writers from being folded into one statement that would have to be
/// wrong for one of them.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_binary_addition_is_binary_and_not_binary_asset() {
    let mut f = fixture!("wp-tc-binary");
    let bytes: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x00, 0x01, 0xff];
    let hash = sha256_hex(&bytes);
    let change = templedb_db::ScanChange {
        kind: templedb_db::ChangeKind::Added,
        file_path: "assets/logo.png".to_string(),
        file_id: None,
        old_hash: None,
        content: Some(templedb_db::FileContent {
            body: templedb_db::Body::Binary(bytes.clone()),
            file_size: bytes.len() as u64,
            hash_sha256: hash.clone(),
        }),
    };
    let row = f.tree_commit("add a blob", None, FILES_INSTANT).unwrap();
    let written = f
        .tree_commit_files(row.commit_id, &changes_of(vec![change], vec![], vec![]))
        .unwrap();

    let (ctype, text, blob, size) = f.blob(&hash).unwrap();
    assert_eq!(ctype, "binary", "ContentStore's value, not `file set`'s");
    assert_eq!(text, None);
    assert_eq!(blob.as_deref(), Some(&bytes[..]));
    assert_eq!(size, 7);

    // `line_count` is NULL rather than 0 for a binary file, which is
    // Python's `line_count=None` and is a different claim from the
    // literal 0 `scan_directory` writes for an asset.
    let (_, _, clines, _, _) = f.committed_content(written.files[0].file_id).unwrap();
    assert_eq!(clines, None);
    let (_, _, _, _, _, vlines) = f
        .file_state(row.commit_id, written.files[0].file_id)
        .unwrap();
    assert_eq!(vlines, None);
}

/// All three loops in one call, in Python's order, with
/// `files_processed` counting every change exactly once.
///
/// The order claim is the one worth a test: upstream runs additions,
/// then modifications, then deletions, and `write_file_changes`
/// returns them in that order rather than in the order a caller
/// happened to assemble the lists.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_three_loops_run_in_upstreams_order_and_count_every_change() {
    let mut f = fixture!("wp-tc-allthree");
    f.set("mod.rs", "fn before() {}\n", None).unwrap();
    f.set("del.rs", "fn doomed() {}\n", None).unwrap();
    let (mod_id, _, _, _, _) = f.file_row("mod.rs").unwrap();
    let (del_id, _, _, _, _) = f.file_row("del.rs").unwrap();
    let (mod_hash, _, _, _, _) = f.committed_content(mod_id).unwrap();
    let (del_hash, _, _, _, _) = f.committed_content(del_id).unwrap();

    let row = f.tree_commit("all three", None, FILES_INSTANT).unwrap();
    let written = f
        .tree_commit_files(
            row.commit_id,
            &changes_of(
                vec![text_change(
                    templedb_db::ChangeKind::Added,
                    "add.rs",
                    "fn added() {}\n",
                    None,
                    None,
                )],
                vec![text_change(
                    templedb_db::ChangeKind::Modified,
                    "mod.rs",
                    "fn after() {}\n",
                    Some(mod_id),
                    Some(&mod_hash),
                )],
                vec![deleted_change("del.rs", del_id, Some(&del_hash))],
            ),
        )
        .unwrap();

    assert_eq!(written.files_processed, 3);
    let kinds: Vec<_> = written.files.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        vec![
            templedb_db::ChangeKind::Added,
            templedb_db::ChangeKind::Modified,
            templedb_db::ChangeKind::Deleted,
        ]
    );
    let paths: Vec<&str> = written.files.iter().map(|c| c.file_path.as_str()).collect();
    assert_eq!(paths, vec!["add.rs", "mod.rs", "del.rs"]);

    // Three `vcs_file_states` rows on one commit, one per file.
    let mut tx = f.writer.transaction().unwrap();
    let n: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM vcs_file_states WHERE commit_id = $1",
            &[&row.commit_id],
        )
        .unwrap()
        .get(0);
    tx.commit().unwrap();
    assert_eq!(n, 3);

    assert_eq!(f.read_back("add.rs").as_deref(), Some("fn added() {}\n"));
    assert_eq!(f.read_back("mod.rs").as_deref(), Some("fn after() {}\n"));
    assert_eq!(f.read_back("del.rs"), None);
}

// ---------------------------------------------------------------------
// Step 53 — the checkout snapshot refresh of `templedb commit <slug> <dir>`
// ---------------------------------------------------------------------

/// The instant the step-53 refreshes stamp.
///
/// Deliberately later than [`FILES_INSTANT`], because two of the
/// assertions below are about *which* of the two timestamps a column
/// ends up holding — and a shared constant would make both pass against
/// a port that wrote the wrong one.
const SNAPSHOT_INSTANT: &str = "2026-11-29 11:00:00";

/// The workspace directory the fixtures register.
const WORKSPACE: &str = "/tmp/write-parity-tree";

/// An addition records a snapshot at the version its writer just left.
///
/// The version is the claim. `_commit_added_file` writes the literal 1
/// into `file_contents`, and the refresh reads it back rather than
/// assuming it — so this asserts both that the read happened and that
/// it happened *after* the writer, which is the ordering the whole block
/// depends on.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_addition_records_a_snapshot_at_the_version_its_writer_left() {
    let mut f = fixture!("wp-cs-added");
    let checkout_id = f.checkout(WORKSPACE);
    let row = f.tree_commit("add one", None, FILES_INSTANT).unwrap();
    let change = text_change(
        templedb_db::ChangeKind::Added,
        "src/added.rs",
        "fn added() {}\n",
        None,
        None,
    );
    let hash = change.content.as_ref().unwrap().hash_sha256.clone();
    let written = f
        .tree_commit_files(row.commit_id, &changes_of(vec![change], vec![], vec![]))
        .unwrap();
    let file_id = written.files[0].file_id;

    let out = f.tree_commit_snapshots(WORKSPACE, &written).unwrap();
    assert_eq!(out.checkout_id, Some(checkout_id));
    assert_eq!(out.recorded, 1);
    assert_eq!(out.removed, 0);

    let (_, got_hash, version, at) = f.snapshot(checkout_id, file_id).expect("a snapshot row");
    assert_eq!(got_hash, hash);
    assert_eq!(version, 1);
    // The refresh's instant, not the writers'. `record_snapshot` names
    // the column rather than letting a default supply it.
    assert_eq!(at, SNAPSHOT_INSTANT);
    // And the version really was read rather than hardcoded: it is what
    // the writer put in `file_contents`.
    assert_eq!(f.content_version(file_id), Some(1));
}

/// A modification records the **bumped** version, not the one it
/// replaced.
///
/// This is the half of the ordering claim an addition cannot make.
/// `_commit_modified_file` is `version = version + 1`, so a refresh that
/// ran before the writers — or that read a cached value — would record
/// 1 here where Python records 2.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_modification_records_the_bumped_version_and_not_the_one_it_replaced() {
    let mut f = fixture!("wp-cs-modified");
    let checkout_id = f.checkout(WORKSPACE);
    let before = f.set("src/mod.rs", "fn before() {}\n", None).unwrap();
    let file_id = f.file_id("src/mod.rs");
    let seeded = f.content_version(file_id);

    let row = f.tree_commit("modify one", None, FILES_INSTANT).unwrap();
    let change = text_change(
        templedb_db::ChangeKind::Modified,
        "src/mod.rs",
        "fn after() {}\n",
        Some(file_id),
        Some(&before.hash),
    );
    let hash = change.content.as_ref().unwrap().hash_sha256.clone();
    let written = f
        .tree_commit_files(row.commit_id, &changes_of(vec![], vec![change], vec![]))
        .unwrap();

    f.tree_commit_snapshots(WORKSPACE, &written).unwrap();

    let bumped = f.content_version(file_id).expect("current content");
    assert_eq!(
        bumped,
        seeded.expect("`set` leaves a current row") + 1,
        "the writer's UPDATE is `version = version + 1`"
    );
    let (_, got_hash, version, _) = f.snapshot(checkout_id, file_id).expect("a snapshot row");
    assert_eq!(
        version, bumped,
        "the snapshot records the post-bump version"
    );
    assert_eq!(got_hash, hash, "and the hash just committed");
}

/// **Refreshing a snapshot reassigns its id**, because `INSERT OR
/// REPLACE` is not an upsert.
///
/// The finding of this step. SQLite's REPLACE deletes the conflicting
/// row and inserts a new one, so the id moves; an
/// `ON CONFLICT (checkout_id, file_id) DO UPDATE` — the obvious and
/// shorter Postgres translation — keeps it, and agrees on every other
/// column. `checkout_snapshots.id` is in the mirrored subset and is the
/// state digest's key, so that disagreement is the silent-divergence
/// shape this README calls a defect.
///
/// Flipping `record_snapshot` to a `DO UPDATE` makes this fail on the
/// first assertion by name, and nothing else in the suite notices.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn refreshing_a_snapshot_reassigns_its_id_because_replace_is_not_an_upsert() {
    let mut f = fixture!("wp-cs-replace");
    let checkout_id = f.checkout(WORKSPACE);
    let before = f.set("src/held.rs", "fn before() {}\n", None).unwrap();
    let file_id = f.file_id("src/held.rs");
    // The baseline the tree was cut at, which is what the refresh has to
    // replace rather than update.
    let old_id = f.seed_snapshot(
        checkout_id,
        file_id,
        "the-hash-the-tree-was-cut-at",
        1,
        "2026-01-01 00:00:00",
    );

    let row = f.tree_commit("refresh it", None, FILES_INSTANT).unwrap();
    let change = text_change(
        templedb_db::ChangeKind::Modified,
        "src/held.rs",
        "fn after() {}\n",
        Some(file_id),
        Some(&before.hash),
    );
    let written = f
        .tree_commit_files(row.commit_id, &changes_of(vec![], vec![change], vec![]))
        .unwrap();
    f.tree_commit_snapshots(WORKSPACE, &written).unwrap();

    let (new_id, _, _, at) = f.snapshot(checkout_id, file_id).expect("a snapshot row");
    assert_ne!(
        new_id, old_id,
        "REPLACE deletes and re-inserts, so the id must move — a \
         `DO UPDATE` would have kept {old_id}"
    );
    assert!(
        new_id > old_id,
        "and the fresh id comes from the sequence, so it is higher: \
         {new_id} against {old_id}"
    );
    // Still exactly one row for the pair: the UNIQUE holds, which is
    // what makes this a replacement rather than a second row.
    assert_eq!(f.snapshot_count(), 1);
    // And the row is wholly new rather than partly updated.
    assert_eq!(at, SNAPSHOT_INSTANT);
}

/// A committed deletion drops the snapshot row rather than rewriting it.
///
/// Upstream's third loop is a `DELETE`, not a `record_snapshot` with a
/// tombstone hash — which is the only arm of the three that is a
/// different statement, and the reason `CommittedFile::content_hash` is
/// an `Option`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_committed_deletion_drops_the_snapshot_row() {
    let mut f = fixture!("wp-cs-deleted");
    let checkout_id = f.checkout(WORKSPACE);
    let before = f.set("src/gone.rs", "fn gone() {}\n", None).unwrap();
    let file_id = f.file_id("src/gone.rs");
    f.seed_snapshot(checkout_id, file_id, &before.hash, 1, "2026-01-01 00:00:00");
    assert_eq!(f.snapshot_count(), 1, "the baseline this will remove");

    let row = f.tree_commit("delete one", None, FILES_INSTANT).unwrap();
    let written = f
        .tree_commit_files(
            row.commit_id,
            &changes_of(
                vec![],
                vec![],
                vec![deleted_change("src/gone.rs", file_id, Some(&before.hash))],
            ),
        )
        .unwrap();

    let out = f.tree_commit_snapshots(WORKSPACE, &written).unwrap();
    assert_eq!(out.recorded, 0, "a deletion records nothing");
    assert_eq!(out.removed, 1);
    assert_eq!(f.snapshot(checkout_id, file_id), None);
    assert_eq!(f.snapshot_count(), 0);
}

/// A deletion the tree held no snapshot for removes nothing, and is not
/// an error.
///
/// Upstream's DELETE is unconditional — no existence check, no rowcount
/// — so a file this checkout never had a baseline for is a statement
/// that touches zero rows. [`templedb_db::SnapshotRefresh::removed`]
/// counts rows and not files for exactly this case, which is why it can
/// be lower than `changes.deleted`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_deletion_with_no_snapshot_removes_nothing_and_is_not_an_error() {
    let mut f = fixture!("wp-cs-deleted-nosnap");
    let checkout_id = f.checkout(WORKSPACE);
    let before = f.set("src/never.rs", "fn never() {}\n", None).unwrap();
    let file_id = f.file_id("src/never.rs");
    assert_eq!(f.snapshot_count(), 0, "no baseline was ever recorded");

    let row = f.tree_commit("delete one", None, FILES_INSTANT).unwrap();
    let written = f
        .tree_commit_files(
            row.commit_id,
            &changes_of(
                vec![],
                vec![],
                vec![deleted_change("src/never.rs", file_id, Some(&before.hash))],
            ),
        )
        .unwrap();

    let out = f.tree_commit_snapshots(WORKSPACE, &written).unwrap();
    assert_eq!(out.checkout_id, Some(checkout_id));
    assert_eq!(
        out.removed, 0,
        "one deleted file, zero snapshot rows — the count is of rows"
    );
    assert_eq!(f.snapshot_count(), 0);
}

/// The refresh stamps `checkouts.last_sync_at`.
///
/// `update_sync_time` is the first statement of upstream's
/// `if checkout:` body, and the column it writes is the one step 53 put
/// into the mirrored subset. Nothing in this port reads it; a port that
/// skipped the UPDATE would have been a silent divergence, because no
/// sweep can see a column no command prints.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_refresh_stamps_the_checkouts_sync_time() {
    let mut f = fixture!("wp-cs-sync");
    let checkout_id = f.checkout(WORKSPACE);
    assert_eq!(
        f.last_sync(checkout_id),
        None,
        "the fixture leaves it NULL, which is 177 of 315 live rows"
    );

    let row = f.tree_commit("stamp it", None, FILES_INSTANT).unwrap();
    // Zero changes, which is the point: the sync time moves because the
    // *checkout resolved*, not because a file was written.
    let written = f
        .tree_commit_files(row.commit_id, &changes_of(vec![], vec![], vec![]))
        .unwrap();
    f.tree_commit_snapshots(WORKSPACE, &written).unwrap();

    assert_eq!(
        f.last_sync(checkout_id).as_deref(),
        Some(SNAPSHOT_INSTANT),
        "the clock's instant, not `datetime('now')` and not the \
         writers' instant"
    );
}

/// An unregistered workspace directory skips the **whole** block.
///
/// Upstream's `if checkout:` guards the sync time as well as the
/// snapshots, so a commit of a path the `checkouts` table does not know
/// writes neither — and still reports success. That is live-reachable
/// rather than defensive: the command takes an arbitrary directory, and
/// only 34 of the 315 live rows are active.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_unregistered_workspace_directory_skips_the_whole_block() {
    let mut f = fixture!("wp-cs-unregistered");
    // Registered at one path, committed from another. So the project
    // *has* a checkout — the guard is about the path, not about the
    // project having any row at all.
    let checkout_id = f.checkout(WORKSPACE);

    let row = f.tree_commit("add one", None, FILES_INSTANT).unwrap();
    let written = f
        .tree_commit_files(
            row.commit_id,
            &changes_of(
                vec![text_change(
                    templedb_db::ChangeKind::Added,
                    "src/added.rs",
                    "fn added() {}\n",
                    None,
                    None,
                )],
                vec![],
                vec![],
            ),
        )
        .unwrap();
    let file_id = written.files[0].file_id;

    let out = f
        .tree_commit_snapshots("/tmp/some-other-tree-entirely", &written)
        .unwrap();
    assert_eq!(out.checkout_id, None, "the guard fell through");
    assert_eq!(out.recorded, 0);
    assert_eq!(out.removed, 0);
    assert_eq!(f.snapshot(checkout_id, file_id), None);
    assert_eq!(f.snapshot_count(), 0);
    assert_eq!(
        f.last_sync(checkout_id),
        None,
        "the sync time is inside the guard, not beside it"
    );
}

/// A modification of a file with no current content row snapshots
/// version 1.
///
/// The arm exists because `_commit_modified_file`'s counted UPDATE
/// inserts at the literal 1 when its UPDATE touched nothing — the
/// importer can index a `project_files` row with no `file_contents`, and
/// the scan then calls that path *modified*. So the refresh's version
/// read finds the row that fallback just created, which is why
/// upstream's own `else 1` is unreachable from this caller even though
/// 60 of the 2,548 live active files are in the state that would reach
/// it.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_modification_with_no_current_content_snapshots_version_1() {
    let mut f = fixture!("wp-cs-no-current");
    let checkout_id = f.checkout(WORKSPACE);
    f.set("src/bare.rs", "fn bare() {}\n", None).unwrap();
    let file_id = f.file_id("src/bare.rs");
    // Strip the current content, leaving the `project_files` row — the
    // importer's state, reproduced.
    {
        let mut tx = f.writer.transaction().unwrap();
        tx.execute("DELETE FROM file_contents WHERE file_id = $1", &[&file_id])
            .unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(f.content_version(file_id), None);

    let row = f
        .tree_commit("modify the bare one", None, FILES_INSTANT)
        .unwrap();
    let written = f
        .tree_commit_files(
            row.commit_id,
            &changes_of(
                vec![],
                vec![text_change(
                    templedb_db::ChangeKind::Modified,
                    "src/bare.rs",
                    "fn after() {}\n",
                    Some(file_id),
                    None,
                )],
                vec![],
            ),
        )
        .unwrap();
    f.tree_commit_snapshots(WORKSPACE, &written).unwrap();

    assert_eq!(
        f.content_version(file_id),
        Some(1),
        "the writer's fallback INSERT, not its bump"
    );
    let (_, _, version, _) = f.snapshot(checkout_id, file_id).expect("a snapshot row");
    assert_eq!(version, 1);
}

/// All three arms in one refresh, counted and in upstream's order.
///
/// The companion to `the_three_loops_run_in_upstreams_order_and_count_
/// every_change` one block up: that one pins the writers, this one pins
/// what the refresh does with their result — two snapshots recorded, one
/// removed, and the removed one is the deletion's.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_refresh_records_two_and_removes_one_across_the_three_arms() {
    let mut f = fixture!("wp-cs-mixed");
    let checkout_id = f.checkout(WORKSPACE);
    let mod_before = f.set("mod.rs", "fn before() {}\n", None).unwrap();
    let mod_id = f.file_id("mod.rs");
    let del_before = f.set("del.rs", "fn doomed() {}\n", None).unwrap();
    let del_id = f.file_id("del.rs");
    // Baselines for both pre-existing files. The modification's is
    // replaced; the deletion's is removed.
    f.seed_snapshot(
        checkout_id,
        mod_id,
        &mod_before.hash,
        1,
        "2026-01-01 00:00:00",
    );
    f.seed_snapshot(
        checkout_id,
        del_id,
        &del_before.hash,
        1,
        "2026-01-01 00:00:00",
    );
    assert_eq!(f.snapshot_count(), 2);

    let row = f.tree_commit("all three", None, FILES_INSTANT).unwrap();
    let written = f
        .tree_commit_files(
            row.commit_id,
            &changes_of(
                vec![text_change(
                    templedb_db::ChangeKind::Added,
                    "add.rs",
                    "fn added() {}\n",
                    None,
                    None,
                )],
                vec![text_change(
                    templedb_db::ChangeKind::Modified,
                    "mod.rs",
                    "fn after() {}\n",
                    Some(mod_id),
                    Some(&mod_before.hash),
                )],
                vec![deleted_change("del.rs", del_id, Some(&del_before.hash))],
            ),
        )
        .unwrap();
    let add_id = written.files[0].file_id;

    let out = f.tree_commit_snapshots(WORKSPACE, &written).unwrap();
    assert_eq!(out.recorded, 2, "the addition and the modification");
    assert_eq!(out.removed, 1, "the deletion");

    // Two rows left: the addition's new one and the modification's
    // replacement. The deletion's is gone.
    assert_eq!(f.snapshot_count(), 2);
    assert!(f.snapshot(checkout_id, add_id).is_some());
    assert!(f.snapshot(checkout_id, mod_id).is_some());
    assert_eq!(f.snapshot(checkout_id, del_id), None);
}

/// The refresh re-baselines the tree, so the conflict detector stops
/// accusing it.
///
/// This is the assertion the step exists for, and the only one here that
/// is about a *reader*. Upstream's comment on the block is
/// `CRITICAL ... This prevents false conflicts on next commit`: before
/// the refresh, the committed file's baseline is a version behind and
/// holds a hash the tree never saw, which is both of
/// `_detect_conflicts`'s arms at once; after it, neither fires.
///
/// Measured through the port's own detector rather than asserted about
/// the rows, because "no false conflict" is a property of the reader and
/// not of the snapshot.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_refresh_is_what_stops_the_detector_accusing_the_commit() {
    let mut f = fixture!("wp-cs-noaccuse");
    let checkout_id = f.checkout(WORKSPACE);
    let before = f.set("src/live.rs", "fn before() {}\n", None).unwrap();
    let file_id = f.file_id("src/live.rs");
    let seeded_version = f.content_version(file_id).unwrap();
    let baseline = f.seed_snapshot(
        checkout_id,
        file_id,
        &before.hash,
        seeded_version,
        "2026-01-01 00:00:00",
    );

    let row = f.tree_commit("commit it", None, FILES_INSTANT).unwrap();
    let change = text_change(
        templedb_db::ChangeKind::Modified,
        "src/live.rs",
        "fn after() {}\n",
        Some(file_id),
        Some(&before.hash),
    );
    let after_hash = change.content.as_ref().unwrap().hash_sha256.clone();
    let written = f
        .tree_commit_files(row.commit_id, &changes_of(vec![], vec![change], vec![]))
        .unwrap();

    // Before the refresh the stale baseline is exactly what a false
    // conflict is made of: an older version and a hash that is not the
    // one now current.
    let (still, stale_hash, stale_version, _) =
        f.snapshot(checkout_id, file_id).expect("the baseline");
    assert_eq!(still, baseline, "untouched by the writers");
    assert_eq!(stale_hash, before.hash);
    assert!(stale_version < f.content_version(file_id).unwrap());

    f.tree_commit_snapshots(WORKSPACE, &written).unwrap();

    let (_, fresh_hash, fresh_version, _) =
        f.snapshot(checkout_id, file_id).expect("the new baseline");
    assert_eq!(
        fresh_hash, after_hash,
        "the baseline now holds the bytes just committed, so the \
         content arm cannot fire"
    );
    assert_eq!(
        fresh_version,
        f.content_version(file_id).unwrap(),
        "and it is level with the current version, so the version arm \
         cannot fire either"
    );
}

// ---------------------------------------------------------------------
// Step 55: the four `CheckoutRepository` writers.
//
// Cross-read like everything else in this file, with one addition that
// is new here: two of these assertions are about a **constraint**
// rather than about a row. `checkouts_one_canonical` and
// `checkouts_one_edit_per_session` are partial UNIQUE indexes the
// subset gained with this step, and the only way to check that a port
// of `create_or_update` interacts with them the way upstream's does is
// to reach the collision and assert the engine refuses. A test that
// only read rows back would pass against a schema that declared
// neither index — which is exactly the silent divergence this project
// treats as a defect, one layer down in the DDL.

/// A path nothing has registered is inserted, at every column the
/// statement names.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn registering_a_new_tree_writes_the_seven_columns_the_upsert_names() {
    let mut f = fixture!("wp-checkout-create");
    let (session, _) = f.session();
    let path = "/home/t/.config/templedb/edit-workspaces/wp-checkout-create/agent-1";

    let id = f
        .register(
            "2026-05-01 00:00:00",
            path,
            "main",
            Some(templedb_db::CheckoutKind::Edit),
            Some(session),
        )
        .unwrap();

    let row = f.checkout_row(id).expect("the row the upsert inserted");
    assert_eq!(row.0, f.project_id);
    assert_eq!(row.1, path);
    assert_eq!(row.2.as_deref(), Some("main"));
    assert_eq!(row.3.as_deref(), Some("2026-05-01 00:00:00"));
    // The eighth column, and the one the statement must not touch. A
    // fresh insert has never been synced.
    assert_eq!(row.4, None);
    assert_eq!(row.5, Some(1));
    assert_eq!(row.6.as_deref(), Some("edit"));
    assert_eq!(row.7, Some(session));
}

/// With no `kind` the path decides, which is upstream's
/// `kind or self.classify_path(checkout_path)`.
///
/// Both branches that matter, in one test because they differ only in
/// the path: a canonical path takes no owner even though one was
/// passed, and an unrecognised path is `scratch`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_absent_kind_is_classified_from_the_path() {
    let mut f = fixture!("wp-checkout-classify");
    let (session, _) = f.session();

    let canonical = f
        .register(
            "2026-05-01 00:00:00",
            "/home/t/.config/templedb/checkouts/wp-checkout-classify",
            "main",
            None,
            // Passed and dropped: upstream's `if kind != 'edit':
            // session_id = None` is unconditional, so an explicit id on
            // a canonical path is discarded rather than refused.
            Some(session),
        )
        .unwrap();
    let row = f.checkout_row(canonical).unwrap();
    assert_eq!(row.6.as_deref(), Some("canonical"));
    assert_eq!(row.7, None, "only an edit tree carries an owner");

    let scratch = f
        .register(
            "2026-05-01 00:00:00",
            "/tmp/wp-checkout-classify",
            "main",
            None,
            Some(session),
        )
        .unwrap();
    let row = f.checkout_row(scratch).unwrap();
    assert_eq!(
        row.6.as_deref(),
        Some("scratch"),
        "an unrecognised path is the conservative role, not a guess"
    );
    assert_eq!(row.7, None);
}

/// The second registration of one path **updates in place**: same id,
/// and `last_sync_at` survives.
///
/// This is the assertion upstream's own comment is a bug report for.
/// The statement used to be `INSERT OR REPLACE`, which deletes the
/// conflicting row and inserts a new one — so the id moved, which
/// "silently reset last_sync_at to NULL because it isn't in the column
/// list" and "orphaned every checkout_snapshots row pointing at the old
/// checkout_id". 41 of 103 rows and 700 orphans by 2026-09-24.
///
/// So the test asserts three things that are one thing: the id is
/// stable, the sync time is untouched, and a snapshot written against
/// the old id is still reachable from the new one. A port that reached
/// for `record_snapshot`'s DELETE + INSERT spelling here — the
/// neighbouring writer, one table away — would fail all three.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn re_registering_a_tree_keeps_the_id_the_sync_time_and_the_snapshots() {
    let mut f = fixture!("wp-checkout-upsert");
    let (session, _) = f.session();
    let path = "/home/t/.config/templedb/edit-workspaces/wp-checkout-upsert/agent-1";

    let first = f
        .register(
            "2026-05-01 00:00:00",
            path,
            "main",
            Some(templedb_db::CheckoutKind::Edit),
            Some(session),
        )
        .unwrap();

    // Two things only an already-registered checkout can have: a sync
    // time, and a snapshot naming its id.
    {
        let mut tx = f.writer.transaction().unwrap();
        tx.execute(
            "UPDATE checkouts SET last_sync_at = '2026-05-02 00:00:00' WHERE id = $1",
            &[&first],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    f.set("src/a.rs", "fn a() {}\n", None).unwrap();
    let file_id = f.file_id("src/a.rs");
    f.seed_snapshot(first, file_id, "h-a", 1, "2026-05-02 00:00:00");

    let second = f
        .register(
            "2026-06-01 00:00:00",
            path,
            "release",
            Some(templedb_db::CheckoutKind::Edit),
            Some(session),
        )
        .unwrap();

    assert_eq!(second, first, "DO UPDATE keeps the identity stable");
    let row = f.checkout_row(first).unwrap();
    assert_eq!(row.2.as_deref(), Some("release"), "branch_name is replaced");
    assert_eq!(
        row.3.as_deref(),
        Some("2026-06-01 00:00:00"),
        "and so is checkout_at, which is the sort key resolution reads"
    );
    assert_eq!(
        row.4.as_deref(),
        Some("2026-05-02 00:00:00"),
        "last_sync_at is not in the column list, so the update cannot \
         reach it — this is the column REPLACE reset to NULL"
    );
    assert_eq!(
        f.snapshot(first, file_id).map(|s| s.1),
        Some("h-a".to_string()),
        "and the snapshot still names a checkout that exists"
    );
}

/// A retired row is revived rather than duplicated, and that is
/// `is_active = 1` in the update branch rather than `excluded.is_active`.
///
/// Worth its own test because the two spellings agree on every insert
/// and differ on exactly this path: the INSERT supplies a literal `1`,
/// so `excluded.is_active` would also be 1 — the distinction only
/// shows up if someone later makes `is_active` a parameter.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn re_registering_a_retired_tree_revives_the_same_row() {
    let mut f = fixture!("wp-checkout-revive");
    let path = "/tmp/wp-checkout-revive";

    let id = f
        .register("2026-05-01 00:00:00", path, "main", None, None)
        .unwrap();
    assert_eq!(f.retire(id), 1);
    assert_eq!(f.checkout_row(id).unwrap().5, Some(0));

    let again = f
        .register("2026-06-01 00:00:00", path, "main", None, None)
        .unwrap();
    assert_eq!(again, id);
    assert_eq!(f.checkout_row(id).unwrap().5, Some(1));
}

/// A NULL owner does not erase an existing one, and a different session
/// takes it over.
///
/// `COALESCE(excluded.session_id, checkouts.session_id)`, and upstream's
/// comment says what it is for: "a NULL (no session) must not erase an
/// existing owner, or an incidental materialise would orphan another
/// agent's tree."
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_ownerless_re_registration_keeps_the_owner_and_a_named_one_takes_it() {
    let mut f = fixture!("wp-checkout-owner");
    let (first_session, _) = f.session();
    let (second_session, _) = f.session();
    let path = "/home/t/.config/templedb/edit-workspaces/wp-checkout-owner/agent-1";

    let id = f
        .register(
            "2026-05-01 00:00:00",
            path,
            "main",
            None,
            Some(first_session),
        )
        .unwrap();
    assert_eq!(f.checkout_row(id).unwrap().7, Some(first_session));

    // No session: the COALESCE keeps the one that is there.
    f.register("2026-05-02 00:00:00", path, "main", None, None)
        .unwrap();
    assert_eq!(
        f.checkout_row(id).unwrap().7,
        Some(first_session),
        "a NULL owner must not orphan another agent's tree"
    );

    // A named session: ownership transfers, which is upstream's
    // "re-checking out an edit workspace transfers ownership to the
    // session doing it".
    f.register(
        "2026-05-03 00:00:00",
        path,
        "main",
        None,
        Some(second_session),
    )
    .unwrap();
    assert_eq!(f.checkout_row(id).unwrap().7, Some(second_session));
}

/// Registering a canonical tree at a new path retires the old one, and
/// re-registering the same path does not retire itself.
///
/// Migration 122's invariant, kept by construction rather than by luck.
/// The second half is what the `checkout_path != ?` scope is for, and a
/// port that dropped it would retire the row it is about to revive —
/// which still ends with one active row, so only the *intermediate*
/// state differs. Asserted through the final row's id instead: a
/// self-retiring statement followed by the upsert leaves the same id
/// active, so the observable difference is that the **other** row must
/// survive untouched when it is a different project's business. Hence
/// the third assertion.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_canonical_tree_at_a_new_path_retires_the_one_at_the_old_path() {
    let mut f = fixture!("wp-checkout-canonical");
    let old = "/home/t/.config/templedb/checkouts/wp-checkout-canonical";
    let new = "/home/u/.config/templedb/checkouts/wp-checkout-canonical";

    let first = f
        .register("2026-05-01 00:00:00", old, "main", None, None)
        .unwrap();
    // An edit row at the same project, which the retirement must not
    // touch: it is scoped `kind = 'canonical'`.
    let edit = f
        .register(
            "2026-05-01 00:00:00",
            "/home/t/.config/templedb/edit-workspaces/wp-checkout-canonical/a",
            "main",
            None,
            None,
        )
        .unwrap();

    let second = f
        .register("2026-06-01 00:00:00", new, "main", None, None)
        .unwrap();

    assert_ne!(second, first, "a different path is a different row");
    assert_eq!(
        f.checkout_row(first).unwrap().5,
        Some(0),
        "the canonical row at the old path is retired, or \
         checkouts_one_canonical would abort the insert"
    );
    assert_eq!(f.checkout_row(second).unwrap().5, Some(1));
    assert_eq!(
        f.checkout_row(edit).unwrap().5,
        Some(1),
        "and the edit row is left alone — the UPDATE is scoped by kind"
    );

    // Re-registering the path that is already canonical falls through
    // to the upsert untouched: same id, still active.
    let again = f
        .register("2026-07-01 00:00:00", new, "main", None, None)
        .unwrap();
    assert_eq!(again, second);
    assert_eq!(f.checkout_row(second).unwrap().5, Some(1));
}

/// A second *edit* tree for one session is refused by the index, and
/// the refusal is upstream's behaviour rather than this port's choice.
///
/// `create_or_update`'s retirement statement is scoped
/// `kind = 'canonical'`, so nothing clears the way for
/// `checkouts_one_edit_per_session`. The row misses the
/// `(project_id, checkout_path)` conflict target, reaches the INSERT,
/// and violates the partial UNIQUE index. Upstream raises
/// `sqlite3.IntegrityError`; here the engine raises and the transaction
/// rolls back.
///
/// **Reproduced rather than fixed.** Retiring the colliding row would
/// be a different write from upstream's on a state upstream treats as
/// an error. Reported as an upstream finding instead; see the README.
///
/// The second half of the test is the way out, and it is why this is a
/// defect rather than a dead end: `deactivate` on the first row lets
/// the second registration through, because the index is partial on
/// `is_active = 1`.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn a_second_edit_tree_for_one_session_is_refused_by_the_index() {
    let mut f = fixture!("wp-checkout-two-edits");
    let (session, _) = f.session();
    let root = "/home/t/.config/templedb/edit-workspaces/wp-checkout-two-edits";

    let first = f
        .register(
            "2026-05-01 00:00:00",
            &format!("{root}/agent-1"),
            "main",
            None,
            Some(session),
        )
        .unwrap();

    let refused = f.register(
        "2026-05-02 00:00:00",
        &format!("{root}/agent-2"),
        "main",
        None,
        Some(session),
    );
    let err = refused.expect_err("the partial UNIQUE index must refuse the second active edit row");
    let text = format!("{err:#}");
    assert!(
        text.contains("checkouts_one_edit_per_session"),
        "the failure must name the index that refused it, not just fail: {text}"
    );

    // Nothing landed, and the first row is untouched.
    assert_eq!(f.checkout_row(first).unwrap().5, Some(1));

    // And retiring the first one is the way through, because the index
    // is partial on `is_active = 1`.
    assert_eq!(f.retire(first), 1);
    let second = f
        .register(
            "2026-05-03 00:00:00",
            &format!("{root}/agent-2"),
            "main",
            None,
            Some(session),
        )
        .unwrap();
    assert_ne!(second, first);
    assert_eq!(f.checkout_row(second).unwrap().7, Some(session));
}

/// `deactivate` retires the row and leaves the directory, the snapshots
/// and every other column alone — and answers 0 for a row that is not
/// there.
///
/// The "every other column" half is the point. Upstream's docstring
/// chooses deactivation over deletion so that "the row stays the only
/// record that the tree was ever checked out", which is only true if
/// the UPDATE is the one column wide it claims to be.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn deactivating_a_checkout_touches_one_column_and_nothing_else() {
    let mut f = fixture!("wp-checkout-deactivate");
    let path = "/tmp/wp-checkout-deactivate";
    let id = f
        .register("2026-05-01 00:00:00", path, "release", None, None)
        .unwrap();
    f.set("src/a.rs", "fn a() {}\n", None).unwrap();
    let file_id = f.file_id("src/a.rs");
    f.seed_snapshot(id, file_id, "h-a", 1, "2026-05-02 00:00:00");

    let before = f.checkout_row(id).unwrap();
    assert_eq!(f.retire(id), 1);
    let after = f.checkout_row(id).unwrap();

    assert_eq!(after.5, Some(0));
    assert_eq!(
        (before.0, before.1, before.2, before.3, before.4, before.6, before.7),
        (after.0, after.1, after.2, after.3, after.4, after.6, after.7),
        "the other seven columns are the record that the tree existed"
    );
    assert_eq!(
        f.snapshot(id, file_id).map(|s| s.1),
        Some("h-a".to_string()),
        "and the snapshots are not a retirement's business"
    );

    // Already retired, and never present. Not an error on either side:
    // the prune's candidate query and this UPDATE are two statements.
    assert_eq!(
        f.retire(id),
        1,
        "an UPDATE that changes nothing still matches the row"
    );
    assert_eq!(f.retire(id + 10_000_000), 0);
}

/// `clear_snapshots` takes every snapshot for one checkout and none for
/// another.
///
/// The second half is the whole test. The successor tree-layer document
/// named the trap by name: `commit`'s fifth block deletes **one** file's
/// snapshot with a raw two-column predicate and does not call this, so
/// conflating the two "would delete a whole checkout's snapshot set on
/// every commit that removes one file". Two checkouts here, so a
/// predicate that lost its `checkout_id` scope fails rather than passes.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn clearing_snapshots_is_scoped_to_one_checkout() {
    let mut f = fixture!("wp-checkout-clear");
    let mine = f
        .register(
            "2026-05-01 00:00:00",
            "/tmp/wp-clear-mine",
            "main",
            None,
            None,
        )
        .unwrap();
    let theirs = f
        .register(
            "2026-05-01 00:00:00",
            "/tmp/wp-clear-theirs",
            "main",
            None,
            None,
        )
        .unwrap();

    f.set("src/a.rs", "fn a() {}\n", None).unwrap();
    f.set("src/b.rs", "fn b() {}\n", None).unwrap();
    let a = f.file_id("src/a.rs");
    let b = f.file_id("src/b.rs");
    f.seed_snapshot(mine, a, "h-a", 1, "2026-05-02 00:00:00");
    f.seed_snapshot(mine, b, "h-b", 1, "2026-05-02 00:00:00");
    f.seed_snapshot(theirs, a, "h-a", 1, "2026-05-02 00:00:00");
    assert_eq!(f.snapshot_count(), 3);

    assert_eq!(f.wipe_snapshots(mine), 2);
    assert_eq!(f.snapshot_count(), 1);
    assert_eq!(f.snapshot(mine, a), None);
    assert_eq!(f.snapshot(mine, b), None);
    assert_eq!(
        f.snapshot(theirs, a).map(|s| s.1),
        Some("h-a".to_string()),
        "another checkout's baseline is not this one's to clear"
    );

    // The checkout row itself is not a snapshot.
    assert!(f.checkout_row(mine).is_some());
    // And a second call clears nothing rather than failing.
    assert_eq!(f.wipe_snapshots(mine), 0);
}

/// `delete` removes the row and its snapshots, which is the live
/// schema's CASCADE done with a statement.
///
/// The subset declares no FK on `checkout_snapshots.checkout_id` — the
/// DDL says why — so the cascade is this port's two statements rather
/// than the engine's. The orphan assertion is what makes that visible:
/// upstream's 700 orphaned snapshot rows on 2026-09-24 are what
/// happens when the two come apart.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn deleting_a_checkout_takes_its_snapshots_with_it() {
    let mut f = fixture!("wp-checkout-delete");
    let doomed = f
        .register(
            "2026-05-01 00:00:00",
            "/tmp/wp-del-doomed",
            "main",
            None,
            None,
        )
        .unwrap();
    let kept = f
        .register(
            "2026-05-01 00:00:00",
            "/tmp/wp-del-kept",
            "main",
            None,
            None,
        )
        .unwrap();

    f.set("src/a.rs", "fn a() {}\n", None).unwrap();
    let a = f.file_id("src/a.rs");
    f.seed_snapshot(doomed, a, "h-a", 1, "2026-05-02 00:00:00");
    f.seed_snapshot(kept, a, "h-a", 1, "2026-05-02 00:00:00");

    assert_eq!(f.drop_checkout(doomed), (1, 1));
    assert_eq!(f.checkout_row(doomed), None);
    assert_eq!(
        f.snapshot_count(),
        1,
        "no orphan left pointing at a checkout_id that no longer exists"
    );
    assert!(f.checkout_row(kept).is_some());

    // An id that is not there deletes nothing, in both tables.
    assert_eq!(f.drop_checkout(doomed), (0, 0));
}

// ---------------------------------------------------------------------
// Step 59 — the transaction as one unit of work
// ---------------------------------------------------------------------
//
// The five blocks above each have their own tests and each runs on its
// own transaction there, which is the right shape for a block. What
// none of them can see is the ORDER, and two orderings in `tree_commit`
// are load-bearing in ways neither Python's source nor this port's
// makes obvious:
//
//   * the snapshot refresh reads `file_contents.version` and so has to
//     run AFTER the per-file writers, or it records the version the
//     tree was cut at -- which is the stale baseline it exists to
//     replace, inverting upstream's own `CRITICAL` comment.
//   * the metadata band is taken from the SCAN's total and not from the
//     writers' `files_processed`.
//
// So these two run the whole body in one transaction, as the command
// does, and assert across the blocks rather than inside one.

/// The instant the step-59 commits land at.
const WHOLE_INSTANT: &str = "2026-12-02 10:00:00";

impl Fixture {
    /// `tree_commit` -- all five blocks, one transaction, as
    /// `commit_tree` in the CLI calls it.
    fn tree_commit_whole(
        &mut self,
        workspace_dir: &str,
        message: &str,
        session: Option<templedb_db::SessionId>,
        changes: &templedb_db::Changes,
    ) -> anyhow::Result<templedb_db::TreeCommitted> {
        let clock = Clock::at(WHOLE_INSTANT).unwrap();
        let project_id = self.project_id;
        let mut tx = self.writer.transaction()?;
        let outcome = templedb_db::tree_commit(
            &mut tx,
            &clock,
            project_id,
            workspace_dir,
            changes,
            &templedb_db::TreeCommitOptions {
                message,
                author: "write-parity",
                session,
            },
            &templedb_db::MetadataOptions::default(),
        );
        match outcome {
            Ok(o) => {
                tx.commit()?;
                self.types
                    .extend(o.files.file_types_registered.iter().cloned());
                Ok(o)
            }
            Err(e) => {
                drop(tx);
                Err(e)
            }
        }
    }
}

/// One call writes the commit, its metadata, its three files and the
/// tree's new baseline -- and the baseline holds the POST-bump version.
///
/// The version is the whole claim about ordering. `commit_modified_file`
/// writes `version + 1`, so a refresh that ran before the writers would
/// record the old number; the assertion compares the snapshot against
/// what `file_contents` holds afterwards, which is the only value that
/// stops `_detect_conflicts` accusing this commit on the next run.
///
/// The other two assertions are the composition: `impact_level` comes
/// from `changes.total()` -- the scan's count, which upstream bands
/// before any writer runs -- and the parent edge is the branch head the
/// commit row read before advancing it.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn one_call_runs_the_five_blocks_and_the_baseline_holds_the_post_bump_version() {
    let mut f = fixture!("wp-whole-commit");
    let dir = "/tmp/wp-whole-commit-tree";
    let checkout_id = f.checkout(dir);
    let (_, session) = f.session();

    // A commit to be the parent, so `parent_commit_id` is a row rather
    // than a NULL.
    let parent = f
        .tree_commit("the parent", None, "2026-12-02 09:00:00")
        .unwrap();

    let before = f.set("src/live.rs", "fn before() {}\n", None).unwrap();
    let mod_id = f.file_id("src/live.rs");
    let doomed = f.set("src/gone.rs", "fn gone() {}\n", None).unwrap();
    let del_id = f.file_id("src/gone.rs");
    let seeded = f.content_version(mod_id).unwrap();
    let doomed_version = f.content_version(del_id).unwrap();
    f.seed_snapshot(
        checkout_id,
        mod_id,
        &before.hash,
        seeded,
        "2026-01-01 00:00:00",
    );
    f.seed_snapshot(
        checkout_id,
        del_id,
        &doomed.hash,
        doomed_version,
        "2026-01-01 00:00:00",
    );

    let changes = changes_of(
        vec![text_change(
            templedb_db::ChangeKind::Added,
            "src/new.rs",
            "fn new() {}\n",
            None,
            None,
        )],
        vec![text_change(
            templedb_db::ChangeKind::Modified,
            "src/live.rs",
            "fn after() {}\n",
            Some(mod_id),
            Some(&before.hash),
        )],
        vec![deleted_change("src/gone.rs", del_id, Some(&doomed.hash))],
    );

    let out = f
        .tree_commit_whole(
            dir,
            "step 59: the whole transaction",
            Some(session),
            &changes,
        )
        .unwrap();

    // Block 1 and 2.
    assert_eq!(out.row.parent_commit_id, Some(parent.commit_id));
    assert!(out.row.session_head.is_some(), "the session was tagged");
    // Block 3. Three changes is `low`, which is the band upstream
    // computes from the scan rather than from the writers.
    assert_eq!(out.metadata.impact_level, "low");
    assert!(out.metadata_id > 0);
    // Block 4.
    assert_eq!(out.files.files_processed, 3);
    // Block 5, and the ordering claim.
    assert_eq!(out.snapshots.checkout_id, Some(checkout_id));
    assert_eq!(
        out.snapshots.recorded, 2,
        "the addition and the modification"
    );
    assert_eq!(
        out.snapshots.removed, 1,
        "the deletion's baseline is dropped"
    );

    let add_id = out.files.files[0].file_id;
    let (_, add_hash, add_version, _) = f.snapshot(checkout_id, add_id).expect("the addition's");
    assert_eq!(add_version, f.content_version(add_id).unwrap());
    assert_eq!(
        add_hash,
        changes.added[0].content.as_ref().unwrap().hash_sha256
    );

    let (_, mod_hash, mod_version, _) =
        f.snapshot(checkout_id, mod_id).expect("the modification's");
    assert_eq!(
        mod_version,
        f.content_version(mod_id).unwrap(),
        "the baseline is level with the version the writer just bumped to, \
         which only holds if the refresh ran after it"
    );
    assert!(
        mod_version > seeded,
        "and that version is strictly newer than the one the tree was cut at"
    );
    assert_eq!(
        mod_hash,
        changes.modified[0].content.as_ref().unwrap().hash_sha256
    );
    assert_eq!(f.snapshot(checkout_id, del_id), None);
}

/// A directory in no `checkouts` row commits and says so.
///
/// Upstream's `if checkout:` falls through and still reports success,
/// which is live-reachable rather than defensive: this command takes an
/// arbitrary path and only 34 of the 315 live rows are active. The
/// claim here is that the whole body still succeeds and that the fact
/// is REPORTED -- `checkout_id: None` is what the CLI turns into its
/// "no snapshot baseline was written" note, and without it the two
/// outcomes are indistinguishable from the tables afterwards.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn an_unregistered_directory_commits_and_records_no_baseline() {
    let mut f = fixture!("wp-whole-nocheckout");
    let before = f.set("src/live.rs", "fn before() {}\n", None).unwrap();
    let mod_id = f.file_id("src/live.rs");

    let changes = changes_of(
        vec![],
        vec![text_change(
            templedb_db::ChangeKind::Modified,
            "src/live.rs",
            "fn after() {}\n",
            Some(mod_id),
            Some(&before.hash),
        )],
        vec![],
    );

    let out = f
        .tree_commit_whole(
            "/tmp/wp-whole-nocheckout-nowhere",
            "step 59: nowhere to re-baseline",
            None,
            &changes,
        )
        .unwrap();

    assert_eq!(out.files.files_processed, 1);
    assert_eq!(out.snapshots.checkout_id, None);
    assert_eq!(out.snapshots.recorded, 0);
    assert_eq!(out.snapshots.removed, 0);
    assert_eq!(f.snapshot_count(), 0, "nothing was baselined anywhere");
    // No session was passed, so the commit lands already published --
    // the state 1,745 of the 1,913 live commits hold.
    assert!(out.row.session_head.is_none());
}

/// The `impact_level` band is a function of the **scan's** total.
///
/// Twenty-one changes is `medium` — upstream's bands are `> 50` high,
/// `> 20` medium, else low — and that is the one claim in this block
/// that a wrong argument can get wrong silently. Every other ordering
/// in `tree_commit` is enforced by the signatures: the refresh takes a
/// [`templedb_db::FilesWritten`] and the metadata takes a commit id, so
/// a reordering does not compile. This one is free, so it is tested,
/// and it is tested across a band boundary rather than below one —
/// `changes.total()`, `added.len()` and `files_processed` are all equal
/// here and all under 20 in every other test in this file, which is
/// exactly the shape that would pass against the wrong one.
#[test]
#[ignore = "needs a Postgres scratch database; run with `just write-test`"]
fn the_metadata_band_comes_from_the_scans_total() {
    let mut f = fixture!("wp-whole-band");
    let before = f.set("src/live.rs", "fn before() {}\n", None).unwrap();
    let mod_id = f.file_id("src/live.rs");

    // One modification and twenty additions: 21 changes, so `medium`,
    // and no single list reaches the boundary on its own.
    let added: Vec<templedb_db::ScanChange> = (0..20)
        .map(|i| {
            text_change(
                templedb_db::ChangeKind::Added,
                &format!("src/add{i}.rs"),
                &format!("fn add{i}() {{}}\n"),
                None,
                None,
            )
        })
        .collect();
    let changes = changes_of(
        added,
        vec![text_change(
            templedb_db::ChangeKind::Modified,
            "src/live.rs",
            "fn after() {}\n",
            Some(mod_id),
            Some(&before.hash),
        )],
        vec![],
    );
    assert_eq!(changes.total(), 21);

    let out = f
        .tree_commit_whole(
            "/tmp/wp-whole-band-nowhere",
            "step 59: the band",
            None,
            &changes,
        )
        .unwrap();
    assert_eq!(out.files.files_processed, 21);
    assert_eq!(
        out.metadata.impact_level, "medium",
        "21 changes is `> 20`, which is upstream's middle band"
    );
    // And the row carries it, so this is a cross-read rather than a
    // claim about the value the collector returned.
    let row = f.metadata_row(out.row.commit_id).expect("the metadata row");
    assert_eq!(row.4, Some("medium".to_string()));
}
