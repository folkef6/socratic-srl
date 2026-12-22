//! Opening the SQLite database and bringing its schema up to date.

use std::path::Path;

use rusqlite::Connection;

use crate::error::{Error, Result};

/// The schema, one migration per entry. A database's `user_version` is the number of
/// migrations applied to it. Never edit a migration once it has been used: add one.
const MIGRATIONS: &[&str] = &[
    include_str!("schema/001_initial.sql"),
    include_str!("schema/002_settings.sql"),
    include_str!("schema/003_reviews.sql"),
    include_str!("schema/004_put_off.sql"),
];

/// Opens (or creates) the database at `path` and applies any pending migrations.
pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    }
    prepare(Connection::open(path)?)
}

/// An in-memory database with the full schema, for tests.
pub fn open_in_memory() -> Result<Connection> {
    prepare(Connection::open_in_memory()?)
}

fn prepare(mut conn: Connection) -> Result<Connection> {
    conn.pragma_update(None, "foreign_keys", true)?;
    // WAL lets the UI read while a session writes. In-memory databases answer
    // "memory" instead, which is fine.
    conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    migrate(&mut conn)?;
    Ok(conn)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let applied: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    // A negative version can only come from outside the app; treat it as too new.
    let applied = usize::try_from(applied).unwrap_or(usize::MAX);
    if applied > MIGRATIONS.len() {
        return Err(Error::Invalid(format!(
            "the database is from a newer version of the app (schema {applied}, this app knows {})",
            MIGRATIONS.len()
        )));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(applied) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", schema_version(index + 1))?;
        tx.commit()?;
    }
    Ok(())
}

fn schema_version(migrations: usize) -> i64 {
    i64::try_from(migrations).expect("fewer than 2^63 migrations")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_version(conn: &Connection) -> i64 {
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn applies_every_migration_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("test.sqlite");
        let conn = open(&path).unwrap();
        assert_eq!(user_version(&conn), schema_version(MIGRATIONS.len()));
        drop(conn);

        // Opening again finds nothing to apply.
        let conn = open(&path).unwrap();
        assert_eq!(user_version(&conn), schema_version(MIGRATIONS.len()));
    }

    #[test]
    fn refuses_a_database_from_a_newer_app() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let conn = open(&path).unwrap();
        conn.pragma_update(None, "user_version", schema_version(MIGRATIONS.len() + 1))
            .unwrap();
        drop(conn);

        assert!(matches!(open(&path), Err(Error::Invalid(_))));
    }

    #[test]
    fn enforces_foreign_keys() {
        let conn = open_in_memory().unwrap();
        let result = conn.execute(
            "INSERT INTO areas (subject_id, name, position, note_path, created_at)
             VALUES (999, 'Orphan', 0, 'x/area.md', 0)",
            [],
        );
        assert!(result.is_err());
    }
}
