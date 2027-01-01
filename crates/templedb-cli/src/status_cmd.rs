//! `vcs status`: Python's `VCSCommands.status`, in its order.
//!
//! Python stores the refresh in `vcs_working_state` and then answers from
//! the table. This works out the same refresh and answers from that, and
//! stores nothing. What the refresh would have stored is PLAN.md, 2.2.
//!
//! The order matters because lines are printed on the way: a session id
//! that has ended is an error only after the scan has been reported.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use templedb_db::{Detection, ProjectLookup, Purpose, SessionId, Store};

pub struct Options<'a> {
    pub project: &'a str,
    pub refresh: bool,
    pub all: bool,
    pub session: Option<&'a str>,
    pub json: bool,
}

/// An error with the code Python gives it under `--json`.
struct Failure {
    code: &'static str,
    error: anyhow::Error,
}

fn failure(code: &'static str) -> impl Fn(anyhow::Error) -> Failure {
    move |error| Failure { code, error }
}

/// Exit status 0, or 1 with the reason on stderr.
pub fn run(store: &dyn Store, options: &Options) -> Result<i32> {
    match answer(store, options) {
        Ok(()) => Ok(0),
        Err(f) if options.json => {
            eprintln!(
                "{{\"ok\": false, \"error\": {}, \"message\": {}}}",
                string(f.code),
                string(&format!("{:#}", f.error))
            );
            Ok(1)
        }
        Err(f) => {
            eprintln!("Error: {:#}", f.error);
            Ok(1)
        }
    }
}

fn answer(store: &dyn Store, o: &Options) -> Result<(), Failure> {
    let internal = failure("INTERNAL_ERROR");
    let pin = o.session.filter(|s| !s.is_empty());
    let pinned = pin
        .map(|s| templedb_db::resolve_session_strict(store, s))
        .transpose()
        .map_err(failure("NOT_FOUND"))?;
    let project = match templedb_db::match_project(store, o.project).map_err(&internal)? {
        ProjectLookup::Found(p) => p,
        _ => {
            let e = crate::resolve_project(store, o.project).unwrap_err();
            return Err(failure("NOT_FOUND")(e));
        }
    };

    let trees = Trees::read(store, project.id, pinned).map_err(&internal)?;
    let edit = templedb_db::edit_session(store, project.id).map_err(&internal)?;
    let checkout = templedb_db::checkout_info(
        &project.slug,
        &trees.rows,
        trees.repo_url.as_deref(),
        trees.session,
        edit.as_ref().map(|e| e.started_at.as_str()),
        &|s| trees.live.contains(&s),
    )
    .map_err(&internal)?;

    let refresh = refresh(store, &project, &trees, o).map_err(&internal)?;

    // A session that cannot be resolved is no error for a project with no
    // branch: Python looks for the branch first.
    if templedb_db::active_branch(store, project.id)
        .map_err(&internal)?
        .is_none()
    {
        let e = anyhow::anyhow!("No VCS branch initialized\n  Hint: templedb vcs init <project>");
        return Err(failure("NO_BRANCH")(e));
    }
    // Looked up again, and not `pinned`: Python picks the tree by any live
    // session of that name, and what is staged by the caller's own.
    let session = templedb_db::resolve_session(store, pin).map_err(failure("NOT_FOUND"))?;
    let status = templedb_db::get_status_after(store, project.id, session, refresh.as_ref())
        .map_err(&internal)?;
    let lists = status
        .lists()
        .context("the project's branch has gone")
        .map_err(&internal)?;
    let view = o
        .all
        .then(|| templedb_db::all_sessions_view_after(store, project.id, refresh.as_ref()))
        .transpose()
        .map_err(&internal)?;
    let merges = templedb_db::active_merges(store, project.id).map_err(&internal)?;

    if o.json {
        let json = to_json(
            &project.slug,
            lists,
            checkout.as_ref(),
            &merges,
            view.as_deref(),
        );
        println!("{json}");
    } else {
        for line in templedb_db::render_status(
            lists,
            &project.slug,
            checkout.as_ref(),
            &merges,
            view.as_deref(),
        ) {
            println!("{line}");
        }
    }
    Ok(())
}

/// What choosing a project's tree depends on, read once.
struct Trees {
    rows: Vec<templedb_db::Checkout>,
    live: Vec<i64>,
    repo_url: Option<String>,
    session: Option<SessionId>,
}

impl Trees {
    fn read(store: &dyn Store, project_id: i64, pinned: Option<SessionId>) -> Result<Self> {
        let rows = templedb_db::active_checkouts(store, project_id)?;
        let owners: Vec<i64> = rows.iter().filter_map(|c| c.session_id).collect();
        Ok(Trees {
            live: templedb_db::live_sessions(store, &owners)?,
            repo_url: templedb_db::repo_url(store, project_id)?,
            session: match pinned {
                Some(s) => Some(s),
                None => templedb_db::current_checkout_session(store, &|k| std::env::var(k).ok())?,
            },
            rows,
        })
    }

    /// The tree a scan reads, which need not be the one the header names.
    fn to_scan(&self) -> Option<PathBuf> {
        templedb_db::checkout_root(
            &self.rows,
            self.repo_url.as_deref(),
            Purpose::Scan,
            self.session,
            &|p| Path::new(p).is_dir(),
            &|s| self.live.contains(&s),
        )
        .map(PathBuf::from)
    }
}

/// The refresh Python would store before answering, or `None` if it would
/// answer from what is stored already.
///
/// Its report goes to stdout under `--json` too, ahead of the JSON, which
/// is what Python does.
fn refresh(
    store: &dyn Store,
    project: &templedb_db::Project,
    trees: &Trees,
    o: &Options,
) -> Result<Option<templedb_db::Refresh>> {
    let tree = trees.to_scan();
    if !o.refresh {
        let scan = templedb_db::last_scan(store, project.id)?;
        // The function that asks has no way to fail, so an error is kept
        // here and raised after it.
        let failed = std::cell::RefCell::new(None);
        let reason =
            templedb_db::working_state_staleness(&scan, tree.as_deref(), &|p| p.exists(), &|p| {
                templedb_db::newest_mtime(p).unwrap_or_else(|e| {
                    failed.replace(Some(e));
                    None
                })
            });
        if let Some(e) = failed.into_inner() {
            return Err(e).context("dating the files of the tree");
        }
        let Some(reason) = reason else {
            return Ok(None);
        };
        if !o.json {
            println!("Detecting changes ({reason})...");
        }
    }
    let Some(tree) = tree else {
        eprintln!(
            "   Error: No active checkout found for project {}",
            project.slug
        );
        return Ok(None);
    };
    if !tree.exists() {
        eprintln!("   Error: checkout path does not exist: {}", tree.display());
        return Ok(None);
    }

    println!("\n🔍 Detecting changes in {}...", project.slug);
    let clock = templedb_db::Clock::from_env()?;
    let detection = templedb_db::detect_changes(store, &clock, project.id, &tree)?;
    if let Detection::Planned(plan) = &detection {
        // Python's insert breaks UNIQUE(file_id, is_current) and the
        // command fails there, before the counts.
        if let Some(path) = plan.conflicting_reactivations.first() {
            bail!(
                "{path} is recorded as deleted, still has current content, and is \
                 back on disk with other content. It cannot be scanned"
            );
        }
    }
    // The first two lines were printed before the scan, as Python prints
    // them, so that they are there when it fails.
    for line in templedb_db::render_refresh(&project.slug, &detection)
        .iter()
        .skip(2)
    {
        println!("{line}");
    }
    Ok(match detection {
        Detection::Planned(plan) => Some(plan),
        Detection::NoDefaultBranch => None,
    })
}

/// The object Python passes to `json.dumps`, its keys in the same order.
fn to_json(
    slug: &str,
    l: &templedb_db::Lists,
    checkout: Option<&templedb_db::CheckoutInfo>,
    merges: &[templedb_db::ActiveMerge],
    view: Option<&[templedb_db::SessionGroup]>,
) -> String {
    let checkout = checkout.map(|c| {
        object(&[
            ("path", string(&c.path)),
            ("writable", c.writable.to_string()),
            ("kind", nullable(c.kind.as_deref())),
            ("owned_by_me", c.owned_by_me.to_string()),
            (
                "edit_session_started",
                nullable(c.edit_session_started.as_deref()),
            ),
            ("status_tree", nullable(c.status_tree.as_deref())),
        ])
    });
    let view = view.map(|groups| {
        array(groups.iter().map(|g| {
            object(&[
                ("sid", g.session_id.to_string()),
                ("name", nullable(g.name.as_deref())),
                ("author", nullable(g.author.as_deref())),
                ("ended", nullable(g.ended_at.as_deref())),
                ("files", strings(&g.files)),
            ])
        }))
    });
    let merges = array(merges.iter().map(|m| {
        object(&[
            ("id", m.id.to_string()),
            ("status", string(&m.status)),
            ("source_branch", string(&m.source_branch)),
            ("target_branch", string(&m.target_branch)),
            ("author", nullable(m.author.as_deref())),
            ("started_at", string(&m.started_at)),
            ("conflict_count", m.conflict_count.to_string()),
            ("auto_merged_count", m.auto_merged_count.to_string()),
        ])
    }));
    let null = || "null".to_string();
    object(&[
        ("ok", "true".to_string()),
        ("project", string(slug)),
        ("branch", string(&l.branch)),
        (
            "session_id",
            l.session_id.map_or_else(null, |i| i.to_string()),
        ),
        ("session_name", nullable(l.session_name.as_deref())),
        ("staged", strings(&l.staged)),
        ("staged_by_others", strings(&l.staged_by_others)),
        ("modified", strings(&l.modified)),
        ("untracked", strings(&l.untracked)),
        ("conflicts", strings(&l.conflicts)),
        (
            "pending_session_commits",
            l.pending_session_commits.to_string(),
        ),
        ("clean", l.clean().to_string()),
        ("checkout", checkout.unwrap_or_else(null)),
        ("all_sessions_view", view.unwrap_or_else(null)),
        ("active_merges", merges),
    ])
}

fn object(fields: &[(&str, String)]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("{}: {v}", string(k)))
        .collect();
    format!("{{{}}}", fields.join(", "))
}

fn array(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(", "))
}

fn strings(items: &[String]) -> String {
    array(items.iter().map(|s| string(s)))
}

fn nullable(s: Option<&str>) -> String {
    s.map_or_else(|| "null".to_string(), string)
}

/// A JSON string as `json.dumps` writes it: ASCII only, with a surrogate
/// pair for what does not fit in one `\u` escape.
fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The expected text is `json.dumps` of the same string.
    #[test]
    fn strings_are_escaped_as_json_dumps_escapes_them() {
        assert_eq!(
            string("a\"b\\c\n\r\t\u{8}\u{c}\u{1}\u{7f}é—🔍/~"),
            r#""a\"b\\c\n\r\t\b\f\u0001\u007f\u00e9\u2014\ud83d\udd0d/~""#
        );
    }
}
