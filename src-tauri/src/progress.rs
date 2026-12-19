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

/// Stores what the player reports. A finished book forgets its resume point,
/// so it starts from the beginning next time.
pub fn record(conn: &Connection, book_id: &str, chapter: usize, position: f64, progress: f64, finished: bool) -> Result<&'static str> {
    if finished {
        clear_playback(conn, Some(book_id))?;
        set_progress(conn, book_id, 100.0, "completed")?;
        Ok("completed")
    } else {
        save_playback(conn, book_id, chapter as i64, position)?;
        set_progress(conn, book_id, progress, "in-progress")?;
        Ok("in-progress")
    }
}

/// What the player needs to open a book where the listener left it. Only
/// files inside the library's folders are played: the UI is not trusted with paths.
pub fn book_to_play(conn: &Connection, id: &str) -> Result<crate::audio::player::Book> {
    let book = crate::library::load_book(conn, id)?.ok_or_else(|| Error::Other(format!("no book with id {id}")))?;
    let roots = crate::library::load_directories(conn)?;
    let mut chapters = Vec::with_capacity(book.chapters.len());
    for c in &book.chapters {
        if !roots.iter().any(|r| crate::paths::is_within(&c.file_path, r)) {
            return Err(Error::Other(format!("{} is not in a library folder", c.file_path)));
        }
        chapters.push((c.file_path.clone().into(), c.duration_ms / 1000.0));
    }
    let (chapter, position) = match get_playback(conn, id)? {
        Some(p) if book.status != "completed" && (p.chapter_index as usize) < chapters.len() && p.chapter_index >= 0 => {
            (p.chapter_index as usize, p.position_secs)
        }
        _ => (0, 0.0),
    };
    Ok(crate::audio::player::Book { id: book.id, chapters, chapter, position })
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

    #[test]
    fn record_saves_the_place_or_finishes_the_book() {
        let c = with_books();
        assert_eq!(record(&c, "a", 2, 30.0, 40.0, false).unwrap(), "in-progress");
        assert_eq!(get_playback(&c, "a").unwrap(), Some(Playback { chapter_index: 2, position_secs: 30.0 }));
        assert_eq!(load_books(&c).unwrap()[0].progress, 40.0);

        assert_eq!(record(&c, "a", 2, 31.0, 99.0, true).unwrap(), "completed");
        assert_eq!(get_playback(&c, "a").unwrap(), None);
        let a = &load_books(&c).unwrap()[0];
        assert_eq!((a.progress, a.status.as_str()), (100.0, "completed"));
    }

    #[test]
    fn a_book_opens_where_it_was_left() {
        let mut c = with_books();
        crate::library::save_directories(&mut c, &["/A".into()]).unwrap();
        let b = book_to_play(&c, "a").unwrap();
        assert_eq!((b.chapter, b.position), (0, 0.0), "never played: the start");
        assert_eq!(b.chapters, [("/A/01.mp3".into(), 3_600.0)]);

        save_playback(&c, "a", 0, 75.0).unwrap();
        assert_eq!(book_to_play(&c, "a").unwrap().position, 75.0);
        // A chapter that no longer exists, or a finished book, starts over.
        save_playback(&c, "a", 5, 75.0).unwrap();
        assert_eq!(book_to_play(&c, "a").unwrap().chapter, 0);
        save_playback(&c, "a", 0, 75.0).unwrap();
        set_progress(&c, "a", 100.0, "completed").unwrap();
        assert_eq!(book_to_play(&c, "a").unwrap().position, 0.0);
    }

    #[test]
    fn files_outside_the_library_folders_are_refused() {
        let mut c = with_books();
        crate::library::save_directories(&mut c, &["/A".into()]).unwrap();
        assert!(book_to_play(&c, "b").is_err(), "/B is not a library folder");
        assert!(book_to_play(&c, "nope").is_err());
    }
}
