//! Books, chapters and root folders. Field names match the UI's `LibraryBook`.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::error::Result;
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

pub fn load_books(conn: &Connection) -> Result<Vec<Book>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, author, genre, cover, rating, status, progress, year,
                duration, duration_ms, liked, folder_path, added_at, narrator, last_played_at
         FROM books ORDER BY added_at, id",
    )?;
    let mut books = stmt
        .query_map([], |r| {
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

/// Makes the stored library exactly `books`. Kept for the UI's `saveLibrary`
/// until the scanner and progress code move to `upsert_books` (Phases 3 and 4).
pub fn replace_books(conn: &mut Connection, books: &[Book]) -> Result<()> {
    let tx = conn.transaction()?;
    {
        let keep: std::collections::HashSet<&str> = books.iter().map(|b| b.id.as_str()).collect();
        let ids: Vec<String> = tx
            .prepare("SELECT id FROM books")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut del = tx.prepare("DELETE FROM books WHERE id = ?1")?;
        for id in ids.iter().filter(|id| !keep.contains(id.as_str())) {
            del.execute([id])?;
        }
        upsert_in(&tx, books)?;
    }
    tx.commit()?;
    Ok(())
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
    fn replace_drops_unlisted_books() {
        let mut c = open_in_memory();
        upsert_books(&mut c, &[sample("a", "/A"), sample("b", "/B")]).unwrap();
        let mut b = sample("b", "/B");
        b.liked = true;
        replace_books(&mut c, &[b.clone()]).unwrap();
        assert_eq!(load_books(&c).unwrap(), vec![b]);
    }

    #[test]
    fn directories_keep_order_and_skip_duplicates() {
        let mut c = open_in_memory();
        let dirs = vec!["/Z".to_string(), "/A/".to_string(), "/A".to_string()];
        save_directories(&mut c, &dirs).unwrap();
        assert_eq!(load_directories(&c).unwrap(), ["/Z", "/A"]);
    }
}
