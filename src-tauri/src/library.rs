//! Books, chapters and root folders. Field names match the UI's `LibraryBook`.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::paths;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub index: i64,
    pub title: String,
    pub file_path: String,
    #[serde(default)]
    pub duration_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub rating: f64,
    #[serde(default = "not_started")]
    pub status: String,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub year: i64,
    #[serde(default)]
    pub duration: String,
    #[serde(default)]
    pub duration_ms: f64,
    #[serde(default)]
    pub liked: bool,
    pub folder_path: String,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
    #[serde(default)]
    pub added_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_played_at: Option<i64>,
}

fn not_started() -> String {
    "not-started".into()
}

const BOOK_COLUMNS: &str = "SELECT id, title, author, genre, cover, rating, status, progress, year,
        duration, duration_ms, liked, folder_path, added_at, narrator, last_played_at FROM books";

pub fn load_books(conn: &Connection) -> Result<Vec<Book>> {
    query_books(conn, &format!("{BOOK_COLUMNS} ORDER BY added_at, id"), [])
}

pub fn load_book(conn: &Connection, id: &str) -> Result<Option<Book>> {
    Ok(query_books(conn, &format!("{BOOK_COLUMNS} WHERE id = ?1"), [id])?.pop())
}

fn query_books(conn: &Connection, sql: &str, p: impl rusqlite::Params) -> Result<Vec<Book>> {
    let mut stmt = conn.prepare(sql)?;
    let mut books = stmt
        .query_map(p, |r| {
            Ok(Book {
                id: r.get(0)?,
                title: r.get(1)?,
                author: r.get(2)?,
                genre: r.get(3)?,
                cover: r.get(4)?,
                rating: r.get(5)?,
                status: r.get(6)?,
                progress: r.get(7)?,
                year: r.get(8)?,
                duration: r.get(9)?,
                duration_ms: r.get(10)?,
                liked: r.get(11)?,
                folder_path: r.get(12)?,
                chapters: Vec::new(),
                added_at: r.get(13)?,
                narrator: r.get(14)?,
                last_played_at: r.get(15)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut ch = conn.prepare(
        "SELECT idx, title, file_path, duration_ms FROM chapters WHERE book_id = ?1 ORDER BY idx",
    )?;
    for book in &mut books {
        book.chapters = ch
            .query_map([&book.id], |r| {
                Ok(Chapter {
                    index: r.get(0)?,
                    title: r.get(1)?,
                    file_path: r.get(2)?,
                    duration_ms: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
    }
    Ok(books)
}

/// Inserts or updates each book and replaces its chapters. Books not listed
/// are left alone.
pub fn upsert_books(conn: &mut Connection, books: &[Book]) -> Result<()> {
    let tx = conn.transaction()?;
    upsert_in(&tx, books)?;
    tx.commit()?;
    Ok(())
}

fn upsert_in(tx: &rusqlite::Transaction, books: &[Book]) -> Result<()> {
    let mut put = tx.prepare(
        "INSERT INTO books (id, title, author, genre, cover, rating, status, progress, year,
                            duration, duration_ms, liked, folder_path, added_at, narrator, last_played_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title, author = excluded.author, genre = excluded.genre,
            cover = excluded.cover, rating = excluded.rating, status = excluded.status,
            progress = excluded.progress, year = excluded.year, duration = excluded.duration,
            duration_ms = excluded.duration_ms, liked = excluded.liked,
            folder_path = excluded.folder_path, added_at = excluded.added_at,
            narrator = excluded.narrator, last_played_at = excluded.last_played_at",
    )?;
    let mut clear = tx.prepare("DELETE FROM chapters WHERE book_id = ?1")?;
    let mut add = tx.prepare(
        "INSERT INTO chapters (book_id, idx, title, file_path, duration_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for b in books {
        put.execute(params![
            b.id,
            b.title,
            b.author,
            b.genre,
            b.cover,
            b.rating,
            b.status,
            b.progress,
            b.year,
            b.duration,
            b.duration_ms,
            b.liked,
            paths::normalize(&b.folder_path),
            b.added_at,
            b.narrator,
            b.last_played_at,
        ])?;
        clear.execute([&b.id])?;
        for c in &b.chapters {
            add.execute(params![b.id, c.index, c.title, c.file_path, c.duration_ms])?;
        }
    }
    Ok(())
}

/// Saves a book the scanner found and returns it as stored. A book already in
/// the library keeps the user's state (likes, progress, status, rating, dates)
/// and any field the user edited in bulk edit (LIB-7); the rest comes from the files.
pub fn save_scanned(conn: &mut Connection, b: &Book) -> Result<Book> {
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO books (id, title, author, genre, cover, rating, status, progress, year,
                            duration, duration_ms, liked, folder_path, added_at, narrator)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, 'not-started', 0, ?6, ?7, ?8, 0, ?9, ?10, ?11)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title, cover = excluded.cover, duration = excluded.duration,
            duration_ms = excluded.duration_ms, folder_path = excluded.folder_path,
            author   = CASE WHEN EXISTS (SELECT 1 FROM json_each(books.edited) WHERE value = 'author')
                            THEN books.author ELSE excluded.author END,
            genre    = CASE WHEN EXISTS (SELECT 1 FROM json_each(books.edited) WHERE value = 'genre')
                            THEN books.genre ELSE excluded.genre END,
            year     = CASE WHEN EXISTS (SELECT 1 FROM json_each(books.edited) WHERE value = 'year')
                            THEN books.year ELSE excluded.year END,
            narrator = CASE WHEN EXISTS (SELECT 1 FROM json_each(books.edited) WHERE value = 'narrator')
                            THEN books.narrator ELSE excluded.narrator END",
        params![
            b.id,
            b.title,
            b.author,
            b.genre,
            b.cover,
            b.year,
            b.duration,
            b.duration_ms,
            paths::normalize(&b.folder_path),
            b.added_at,
            b.narrator,
        ],
    )?;
    tx.execute("DELETE FROM chapters WHERE book_id = ?1", [&b.id])?;
    {
        let mut add = tx.prepare(
            "INSERT INTO chapters (book_id, idx, title, file_path, duration_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for c in &b.chapters {
            add.execute(params![b.id, c.index, c.title, c.file_path, c.duration_ms])?;
        }
    }
    tx.commit()?;
    load_book(conn, &b.id)?.ok_or_else(|| Error::Other(format!("book {} vanished after saving", b.id)))
}

/// The fields bulk edit can change. Only the ones given are changed.
#[derive(Debug, Default, Deserialize)]
pub struct BookEdits {
    pub author: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i64>,
    pub narrator: Option<String>,
}

/// Applies a bulk edit and records which fields were edited, so a rescan keeps them.
pub fn update_fields(conn: &mut Connection, ids: &[String], e: &BookEdits) -> Result<()> {
    let tx = conn.transaction()?;
    for id in ids {
        let edited: String = tx
            .query_row("SELECT edited FROM books WHERE id = ?1", [id], |r| r.get(0))
            .optional()?
            .ok_or_else(|| Error::Other(format!("no book with id {id}")))?;
        let mut edited: Vec<String> = serde_json::from_str(&edited).unwrap_or_default();
        let mut mark = |f: &str| {
            if !edited.iter().any(|x| x == f) {
                edited.push(f.into());
            }
        };
        if let Some(v) = &e.author {
            tx.execute("UPDATE books SET author = ?2 WHERE id = ?1", params![id, v])?;
            mark("author");
        }
        if let Some(v) = &e.genre {
            tx.execute("UPDATE books SET genre = ?2 WHERE id = ?1", params![id, v])?;
            mark("genre");
        }
        if let Some(v) = e.year {
            tx.execute("UPDATE books SET year = ?2 WHERE id = ?1", params![id, v])?;
            mark("year");
        }
        if let Some(v) = &e.narrator {
            tx.execute("UPDATE books SET narrator = ?2 WHERE id = ?1", params![id, v])?;
            mark("narrator");
        }
        tx.execute(
            "UPDATE books SET edited = ?2 WHERE id = ?1",
            params![id, serde_json::to_string(&edited)?],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Removes books in `dir` or below it that are not in `keep`. Used after a
/// finished scan to drop books whose folder is gone; returns how many went.
pub fn prune(conn: &mut Connection, dir: &str, keep: &std::collections::HashSet<String>) -> Result<usize> {
    let tx = conn.transaction()?;
    let mut n = 0;
    {
        let rows: Vec<(String, String)> = tx
            .prepare("SELECT id, folder_path FROM books")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut del = tx.prepare("DELETE FROM books WHERE id = ?1")?;
        for (id, folder) in rows {
            if paths::is_within(&folder, dir) && !keep.contains(&id) {
                n += del.execute([id])?;
            }
        }
    }
    tx.commit()?;
    Ok(n)
}

/// Removes books in `dir` or below it, and returns the books that remain.
pub fn remove_books_in(conn: &mut Connection, dir: &str) -> Result<Vec<Book>> {
    let tx = conn.transaction()?;
    {
        let rows: Vec<(String, String)> = tx
            .prepare("SELECT id, folder_path FROM books")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut del = tx.prepare("DELETE FROM books WHERE id = ?1")?;
        for (id, folder) in rows {
            if paths::is_within(&folder, dir) {
                del.execute([id])?;
            }
        }
    }
    tx.commit()?;
    load_books(conn)
}

pub fn load_directories(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT path FROM root_directories ORDER BY position")?;
    let dirs = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(dirs)
}

/// Replaces the folder list, keeping its order and dropping duplicates.
pub fn save_directories(conn: &mut Connection, dirs: &[String]) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM root_directories", [])?;
    {
        let mut add =
            tx.prepare("INSERT OR IGNORE INTO root_directories (path, position) VALUES (?1, ?2)")?;
        for (i, d) in dirs.iter().enumerate() {
            add.execute(params![paths::normalize(d), i as i64])?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
pub fn sample(id: &str, folder: &str) -> Book {
    Book {
        id: id.into(),
        title: format!("Book {id}"),
        author: "Author".into(),
        genre: String::new(),
        cover: String::new(),
        rating: 0.0,
        status: "not-started".into(),
        progress: 0.0,
        year: 2020,
        duration: "1:00:00".into(),
        duration_ms: 3_600_000.0,
        liked: false,
        folder_path: folder.into(),
        chapters: vec![Chapter {
            index: 0,
            title: "One".into(),
            file_path: format!("{folder}/01.mp3"),
            duration_ms: 3_600_000.0,
        }],
        added_at: 1,
        narrator: Some("Reader".into()),
        last_played_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    #[test]
    fn books_round_trip_with_chapters() {
        let mut c = open_in_memory();
        let b = sample("a", "/Books/A");
        upsert_books(&mut c, std::slice::from_ref(&b)).unwrap();
        assert_eq!(load_books(&c).unwrap(), vec![b]);
    }

    #[test]
    fn removing_a_folder_keeps_its_prefix_sibling() {
        let mut c = open_in_memory();
        upsert_books(
            &mut c,
            &[sample("a", "/Books/A"), sample("b", "/Books2/B"), sample("c", "/Books")],
        )
        .unwrap();
        let left = remove_books_in(&mut c, "/Books/").unwrap();
        assert_eq!(left.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["b"]);
        let chapters: i64 = c.query_row("SELECT COUNT(*) FROM chapters", [], |r| r.get(0)).unwrap();
        assert_eq!(chapters, 1);
    }

    #[test]
    fn rescan_keeps_user_state_and_edited_fields() {
        let mut c = open_in_memory();
        let mut b = sample("a", "/A");
        save_scanned(&mut c, &b).unwrap();
        crate::progress::set_liked(&c, "a", true).unwrap();
        crate::progress::set_progress(&c, "a", 50.0, "in-progress").unwrap();
        let edit = BookEdits { author: Some("Mine".into()), ..Default::default() };
        update_fields(&mut c, &["a".into()], &edit).unwrap();

        b.author = "From tags".into();
        b.genre = "New genre".into();
        b.title = "New title".into();
        b.added_at = 999;
        let saved = save_scanned(&mut c, &b).unwrap();
        assert_eq!(saved.author, "Mine");
        assert_eq!(saved.genre, "New genre");
        assert_eq!(saved.title, "New title");
        assert!(saved.liked);
        assert_eq!((saved.progress, saved.status.as_str(), saved.added_at), (50.0, "in-progress", 1));
    }

    #[test]
    fn bulk_edit_on_unknown_book_changes_nothing() {
        let mut c = open_in_memory();
        upsert_books(&mut c, &[sample("a", "/A")]).unwrap();
        let edit = BookEdits { genre: Some("X".into()), ..Default::default() };
        assert!(update_fields(&mut c, &["a".into(), "nope".into()], &edit).is_err());
        assert_eq!(load_books(&c).unwrap()[0].genre, "");
    }

    #[test]
    fn prune_only_touches_the_folder_given() {
        let mut c = open_in_memory();
        upsert_books(&mut c, &[sample("a", "/Books/A"), sample("b", "/Books/B"), sample("c", "/Other/C")]).unwrap();
        let keep = ["a".to_string()].into_iter().collect();
        assert_eq!(prune(&mut c, "/Books", &keep).unwrap(), 1);
        let ids: Vec<String> = load_books(&c).unwrap().into_iter().map(|b| b.id).collect();
        assert_eq!(ids, ["a", "c"]);
    }

    #[test]
    fn directories_keep_order_and_skip_duplicates() {
        let mut c = open_in_memory();
        let dirs = vec!["/Z".to_string(), "/A/".to_string(), "/A".to_string()];
        save_directories(&mut c, &dirs).unwrap();
        assert_eq!(load_directories(&c).unwrap(), ["/Z", "/A"]);
    }
}
