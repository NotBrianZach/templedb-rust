//! `graph who-uses`: what names, stores or contains a string, and what to
//! suggest when no string is given. Ported from `knowledge_graph.who_uses`
//! and `graph_frecency.rank_candidates`.
//!
//! **Each query is Python's text, word for word.** None has an `ORDER BY`
//! and three have a `LIMIT`, so the query plan decides the order, and past
//! the limit which rows there are. For the same reason `%` and `_` in the
//! name are wildcards, as they are there.
//!
//! Python also stores each call in `graph_query_log`, which ranks the
//! suggestions. This reads that table and does not write it: PLAN.md, 2.5.

use crate::store::Store;
use crate::value::{Row, Value};
use anyhow::Result;

/// One kind of use, with at least one row. `columns` name the row's values.
pub struct Uses {
    pub category: &'static str,
    pub columns: &'static [&'static str],
    pub rows: Vec<Row>,
}

/// A query, and how often the pattern is bound in it.
struct Search {
    category: &'static str,
    columns: &'static [&'static str],
    patterns: usize,
    sql: &'static str,
}

const SEARCHES: [Search; 5] = [
    Search {
        category: "env_vars",
        columns: &["slug", "var_name", "var_value"],
        patterns: 1,
        sql: "SELECT p.slug, ev.var_name, ev.var_value \
              FROM environment_variables ev \
              JOIN projects p ON ev.scope_id = p.id AND ev.scope_type = 'project' \
              WHERE ev.var_name LIKE ?",
    },
    Search {
        category: "secrets",
        columns: &["slug", "secret_name"],
        patterns: 1,
        sql: "SELECT DISTINCT p.slug, sb.secret_name \
              FROM project_secret_blobs psb \
              JOIN projects p ON psb.project_id = p.id \
              JOIN secret_blobs sb ON psb.secret_blob_id = sb.id \
              WHERE sb.secret_name LIKE ?",
    },
    Search {
        category: "files_containing",
        columns: &["slug", "file_path"],
        patterns: 1,
        sql: "SELECT p.slug, pf.file_path FROM project_files pf \
              JOIN projects p ON pf.project_id = p.id \
              JOIN file_contents fc ON fc.file_id = pf.id AND fc.is_current = 1 \
              JOIN content_blobs cb ON cb.hash_sha256 = fc.content_hash \
              WHERE cb.content_text LIKE ? AND pf.status = 'active' LIMIT 50",
    },
    Search {
        category: "symbols",
        columns: &["slug", "symbol_name", "symbol_type", "file_path"],
        patterns: 1,
        sql: "SELECT p.slug, cs.symbol_name, cs.symbol_type, pf.file_path \
              FROM code_symbols cs \
              JOIN projects p ON cs.project_id = p.id \
              JOIN project_files pf ON cs.file_id = pf.id \
              WHERE cs.symbol_name LIKE ? LIMIT 20",
    },
    Search {
        category: "file_deps",
        columns: &["slug", "importer", "imported", "dependency_type"],
        patterns: 2,
        sql: "SELECT p.slug, pf1.file_path as importer, pf2.file_path as imported, \
              fd.dependency_type \
              FROM file_dependencies fd \
              JOIN project_files pf1 ON fd.parent_file_id = pf1.id \
              JOIN project_files pf2 ON fd.dependency_file_id = pf2.id \
              JOIN projects p ON pf1.project_id = p.id \
              WHERE pf2.file_path LIKE ? OR pf1.file_path LIKE ? LIMIT 20",
    },
];

/// Every kind of use that has a row, in Python's order.
pub fn who_uses(store: &dyn Store, name: &str) -> Result<Vec<Uses>> {
    let pattern = Value::from(format!("%{name}%"));
    let mut found = Vec::new();
    for s in &SEARCHES {
        let rows = store.query(s.sql, &vec![pattern.clone(); s.patterns])?;
        if !rows.is_empty() {
            found.push(Uses {
                category: s.category,
                columns: s.columns,
                rows,
            });
        }
    }
    Ok(found)
}

/// A name to suggest, and how many projects have it.
#[derive(Debug, PartialEq)]
pub struct Suggestion {
    pub name: String,
    pub projects: i64,
}

const ENV_VARS: &str = "
    SELECT var_name AS name,
           COUNT(*) AS project_count,
           MAX(is_secret) AS is_secret
      FROM environment_variables
     GROUP BY var_name
     ORDER BY project_count DESC, MAX(updated_at) DESC
     LIMIT ?";

const SECRETS: &str = "
    SELECT sb.secret_name AS name,
           COUNT(DISTINCT psb.project_id) AS project_count
      FROM secret_blobs sb
      LEFT JOIN project_secret_blobs psb ON psb.secret_blob_id = sb.id
     GROUP BY sb.id
     ORDER BY project_count DESC, sb.updated_at DESC
     LIMIT ?";

/// What each name was asked for, the recent calls counting for more.
const ASKED: &str = "
    SELECT target_key, SUM(CASE
        WHEN julianday('now') - julianday(executed_at) <  4 THEN 100
        WHEN julianday('now') - julianday(executed_at) < 14 THEN  70
        WHEN julianday('now') - julianday(executed_at) < 31 THEN  40
        WHEN julianday('now') - julianday(executed_at) < 90 THEN  20
        ELSE 0
    END) AS score
      FROM graph_query_log
     WHERE command = 'graph.who-uses' AND target_kind = ?
       AND target_key IS NOT NULL
     GROUP BY target_key";

const SUGGESTED: usize = 10;

/// The environment variables and the secrets to suggest, best first.
pub fn suggestions(store: &dyn Store) -> Result<(Vec<Suggestion>, Vec<Suggestion>)> {
    Ok((
        ranked(store, ENV_VARS, "env_var")?,
        ranked(store, SECRETS, "secret")?,
    ))
}

/// Twice as many as are shown are ranked, by projects and then by calls.
fn ranked(store: &dyn Store, base: &str, kind: &str) -> Result<Vec<Suggestion>> {
    let mut asked = std::collections::HashMap::new();
    for row in store.query(ASKED, &[Value::from(kind)])? {
        asked.insert(row.get_string(0)?, row.get_i64(1)?);
    }
    let mut scored = Vec::new();
    for row in store.query(base, &[Value::Int(2 * SUGGESTED as i64)])? {
        let (name, projects) = (row.get_string(0)?, row.get_i64(1)?);
        // Python adds half the calls' score; this is that, doubled.
        let score = 2 * projects + asked.get(&name).copied().unwrap_or(0);
        scored.push((score, Suggestion { name, projects }));
    }
    scored.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.name.cmp(&y.name)));
    scored.truncate(SUGGESTED);
    Ok(scored.into_iter().map(|(_, s)| s).collect())
}
