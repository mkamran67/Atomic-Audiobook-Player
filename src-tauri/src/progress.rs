//! Per-book state that changes while listening: likes, progress and the
//! resume position (one row per book, PLAY-4).

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Playback {
    pub chapter_index: i64,
    pub position_secs: f64,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn one_row(changed: usize, id: &str) -> Result<()> {
    if changed == 0 {
        return Err(Error::Other(format!("no book with id {id}")));
    }
    Ok(())
}

pub fn set_liked(conn: &Connection, id: &str, liked: bool) -> Result<()> {
    one_row(conn.execute("UPDATE books SET liked = ?2 WHERE id = ?1", params![id, liked])?, id)
}

pub fn set_progress(conn: &Connection, id: &str, progress: f64, status: &str) -> Result<()> {
    one_row(
        conn.execute(
            "UPDATE books SET progress = ?2, status = ?3, last_played_at = ?4 WHERE id = ?1",
            params![id, progress, status, now_ms()],
        )?,
        id,
    )
}

pub fn get_playback(conn: &Connection, book_id: &str) -> Result<Option<Playback>> {
    Ok(conn
        .query_row(
            "SELECT chapter_index, position_secs FROM playback_state WHERE book_id = ?1",
            [book_id],
            |r| Ok(Playback { chapter_index: r.get(0)?, position_secs: r.get(1)? }),
        )
        .optional()?)
}

/// An unknown book fails on the foreign key.
pub fn save_playback(conn: &Connection, book_id: &str, chapter_index: i64, position_secs: f64) -> Result<()> {
    conn.execute(
        "INSERT INTO playback_state (book_id, chapter_index, position_secs, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(book_id) DO UPDATE SET chapter_index = excluded.chapter_index,
            position_secs = excluded.position_secs, updated_at = excluded.updated_at",
        params![book_id, chapter_index, position_secs, now_ms()],
    )?;
    Ok(())
}

/// Clears one book's resume position, or every book's when `book_id` is `None`.
pub fn clear_playback(conn: &Connection, book_id: Option<&str>) -> Result<()> {
    match book_id {
        Some(id) => conn.execute("DELETE FROM playback_state WHERE book_id = ?1", [id])?,
        None => conn.execute("DELETE FROM playback_state", [])?,
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::library::{load_books, sample, upsert_books};

    fn with_books() -> Connection {
        let mut c = open_in_memory();
        upsert_books(&mut c, &[sample("a", "/A"), sample("b", "/B")]).unwrap();
        c
    }

    #[test]
    fn like_and_progress_are_stored() {
        let c = with_books();
        set_liked(&c, "a", true).unwrap();
        set_progress(&c, "a", 42.0, "in-progress").unwrap();
        let a = &load_books(&c).unwrap()[0];
        assert!(a.liked);
        assert_eq!((a.progress, a.status.as_str()), (42.0, "in-progress"));
        assert!(a.last_played_at.is_some());
    }

    #[test]
    fn unknown_book_is_an_error() {
        let c = with_books();
        assert!(set_liked(&c, "nope", true).is_err());
        assert!(set_progress(&c, "nope", 1.0, "in-progress").is_err());
        assert!(save_playback(&c, "nope", 0, 1.0).is_err());
    }

    #[test]
    fn playback_is_per_book_and_overwrites() {
        let c = with_books();
        save_playback(&c, "a", 1, 10.0).unwrap();
        save_playback(&c, "b", 2, 20.0).unwrap();
        save_playback(&c, "a", 3, 30.0).unwrap();
        assert_eq!(get_playback(&c, "a").unwrap(), Some(Playback { chapter_index: 3, position_secs: 30.0 }));
        assert_eq!(get_playback(&c, "b").unwrap().unwrap().chapter_index, 2);

        clear_playback(&c, Some("a")).unwrap();
        assert_eq!(get_playback(&c, "a").unwrap(), None);
        assert!(get_playback(&c, "b").unwrap().is_some());
        clear_playback(&c, None).unwrap();
        assert_eq!(get_playback(&c, "b").unwrap(), None);
    }
}
