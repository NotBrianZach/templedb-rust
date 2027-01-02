//! Which database to open.

use crate::backend::sqlite::SqliteStore;
use crate::store::Store;
use anyhow::{Context, Result};
use std::path::PathBuf;

/// Once named a Postgres to read. No command runs on one (docs/PLAN.md,
/// rule 2), so a value is refused. Ignoring it would answer from another
/// database than the caller named.
pub const URL_ENV: &str = "TEMPLEDB_URL";

/// Resolve the SQLite database path exactly as the Python side does:
/// `$TEMPLEDB_PATH`, else `~/.local/share/templedb/templedb.sqlite`.
///
/// Matching it matters more than being clever — the two implementations
/// read one file, and a client that guesses a different default would
/// silently report on an empty database instead of failing.
pub fn db_path() -> Result<PathBuf> {
    if let Ok(p) = std::env::var("TEMPLEDB_PATH") {
        if !p.is_empty() {
            return Ok(PathBuf::from(p));
        }
    }
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("templedb")
        .join("templedb.sqlite"))
}

/// Open the local database, read-only.
pub fn open_ro() -> Result<Box<dyn Store>> {
    if std::env::var_os(URL_ENV).is_some_and(|v| !v.is_empty()) {
        anyhow::bail!(
            "{URL_ENV} is set, and commands do not run on Postgres; unset it to read {}",
            db_path()?.display()
        );
    }
    Ok(Box::new(SqliteStore::open_ro(&db_path()?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `db_path` is the one function both implementations must agree on
    /// character for character; a disagreement means the port silently
    /// reads a different — probably absent — database.
    #[test]
    fn db_path_prefers_env_var() {
        with_scratch_env(|| {
            std::env::set_var("TEMPLEDB_PATH", "/tmp/elsewhere.sqlite");
            assert_eq!(db_path().unwrap(), PathBuf::from("/tmp/elsewhere.sqlite"));
        });
    }

    /// An empty `TEMPLEDB_PATH` must fall through to the default rather
    /// than being honoured: `sqlite3.connect("")` on the Python side
    /// opens a *temporary* database, which answers "0 projects" instead
    /// of failing, and an exported-but-empty variable is a common shell
    /// accident.
    #[test]
    fn empty_env_var_falls_back_to_default() {
        with_scratch_env(|| {
            std::env::set_var("TEMPLEDB_PATH", "");
            std::env::set_var("HOME", "/home/someone");
            assert_eq!(
                db_path().unwrap(),
                PathBuf::from("/home/someone/.local/share/templedb/templedb.sqlite")
            );
        });
    }

    /// An exported but empty variable means unset.
    #[test]
    fn a_url_is_refused_and_an_empty_one_is_not() {
        with_scratch_env(|| {
            std::env::set_var("TEMPLEDB_PATH", "/nonexistent/x.sqlite");
            for url in ["postgres://u:secret@localhost/x", "host=/tmp", "typo"] {
                std::env::set_var(URL_ENV, url);
                let err = open_ro().err().unwrap().to_string();
                assert!(
                    err.contains(URL_ENV) && err.contains("/nonexistent"),
                    "{err}"
                );
                assert!(!err.contains("secret"), "{err}");
            }
            std::env::set_var(URL_ENV, "");
            let err = format!("{:#}", open_ro().err().unwrap());
            assert!(!err.contains(URL_ENV), "{err}");
        });
    }

    /// Serialise the env-mutating tests and restore what they clobber.
    /// `cargo test` runs test threads in one process, so without this
    /// they race on `TEMPLEDB_PATH` and `TEMPLEDB_URL`.
    fn with_scratch_env(f: impl FnOnce()) {
        use std::sync::Mutex;
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved: Vec<(&str, Option<String>)> = ["TEMPLEDB_PATH", URL_ENV, "HOME"]
            .into_iter()
            .map(|k| (k, std::env::var(k).ok()))
            .collect();
        // Start from a known state: a stray TEMPLEDB_URL in the
        // developer's shell must not change what these tests assert.
        std::env::remove_var(URL_ENV);
        f();
        for (key, value) in saved {
            match value {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }
}
