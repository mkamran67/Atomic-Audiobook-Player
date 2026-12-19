//! The SQLite database: where it lives and its schema migrations.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::error::{Error, Result};

/// `~/Library/Application Support/atomic-audiobook-player/library.db` on macOS.
pub fn default_path() -> Result<PathBuf> {
    let dir = dirs::data_dir()
        .ok_or_else(|| Error::Other("no data folder for this user".into()))?
        .join("atomic-audiobook-player");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("library.db"))
}

pub fn open(path: &Path) -> Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    migrate(&mut conn)?;
    Ok(conn)
}

#[cfg(test)]
pub fn open_in_memory() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    migrate(&mut conn).unwrap();
    conn
}

/// Each entry moves the schema up one version. Only ever append: never edit a
/// migration that has shipped.
const MIGRATIONS: &[&str] = &[
    // v1
    r#"
    CREATE TABLE meta (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );

    CREATE TABLE root_directories (
        path     TEXT PRIMARY KEY,
        position INTEGER NOT NULL
    );

    CREATE TABLE books (
        id             TEXT PRIMARY KEY,
        folder_path    TEXT NOT NULL,
        title          TEXT NOT NULL,
        author         TEXT NOT NULL DEFAULT '',
        narrator       TEXT,
        genre          TEXT NOT NULL DEFAULT '',
        year           INTEGER NOT NULL DEFAULT 0,
        cover          TEXT NOT NULL DEFAULT '',
        rating         REAL NOT NULL DEFAULT 0,
        status         TEXT NOT NULL DEFAULT 'not-started',
        progress       REAL NOT NULL DEFAULT 0,
        duration       TEXT NOT NULL DEFAULT '',
        duration_ms    REAL NOT NULL DEFAULT 0,
        liked          INTEGER NOT NULL DEFAULT 0,
        added_at       INTEGER NOT NULL,
        last_played_at INTEGER
    );
    CREATE INDEX books_folder ON books(folder_path);

    CREATE TABLE chapters (
        book_id     TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        idx         INTEGER NOT NULL,
        title       TEXT NOT NULL,
        file_path   TEXT NOT NULL,
        duration_ms REAL NOT NULL DEFAULT 0,
        PRIMARY KEY (book_id, idx)
    );

    CREATE TABLE bookmarks (
        id         TEXT PRIMARY KEY,
        book_id    TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        time       REAL NOT NULL,
        label      TEXT NOT NULL,
        note       TEXT,
        created_at INTEGER NOT NULL
    );
    CREATE INDEX bookmarks_book ON bookmarks(book_id);

    CREATE TABLE collections (
        id          TEXT PRIMARY KEY,
        name        TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        created_at  INTEGER NOT NULL
    );

    CREATE TABLE collection_books (
        collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
        book_id       TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        position      INTEGER NOT NULL,
        PRIMARY KEY (collection_id, book_id)
    );

    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL  -- JSON
    );

    -- One row per book (Electron kept a single slot for the whole app, PLAY-4)
    CREATE TABLE playback_state (
        book_id       TEXT PRIMARY KEY REFERENCES books(id) ON DELETE CASCADE,
        chapter_index INTEGER NOT NULL DEFAULT 0,
        position_secs REAL NOT NULL DEFAULT 0,
        updated_at    INTEGER NOT NULL
    );
    "#,
    // v2: fields the user changed in bulk edit, as a JSON list; a rescan keeps them (LIB-7)
    r#"
    ALTER TABLE books ADD COLUMN edited TEXT NOT NULL DEFAULT '[]';
    "#,
];

fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if current as usize > MIGRATIONS.len() {
        return Err(Error::Other(format!(
            "the database is schema v{current}, newer than this app (v{}); update the app",
            MIGRATIONS.len()
        )));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn get_meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_run_once_and_reopen_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        drop(open(&path).unwrap());
        let conn = open(&path).unwrap();
        let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v as usize, MIGRATIONS.len());
    }

    #[test]
    fn v1_database_moves_to_v2() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(MIGRATIONS[0]).unwrap();
            c.pragma_update(None, "user_version", 1).unwrap();
            c.execute("INSERT INTO books (id, folder_path, title, added_at) VALUES ('a', '/A', 'A', 1)", []).unwrap();
        }
        let c = open(&path).unwrap();
        let edited: String = c.query_row("SELECT edited FROM books", [], |r| r.get(0)).unwrap();
        assert_eq!(edited, "[]");
    }

    #[test]
    fn newer_schema_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        {
            let c = Connection::open(&path).unwrap();
            c.pragma_update(None, "user_version", 99).unwrap();
        }
        assert!(open(&path).is_err());
    }
}
