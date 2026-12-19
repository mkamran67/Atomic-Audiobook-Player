//! Bookmarks: a labelled moment in a book (DATA-1, DATA-2).

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: String,
    pub book_id: String,
    pub time: f64,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at: i64,
}

pub fn list(conn: &Connection) -> Result<Vec<Bookmark>> {
    let mut stmt = conn.prepare(
        "SELECT id, book_id, time, label, note, created_at FROM bookmarks ORDER BY book_id, time",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                book_id: r.get(1)?,
                time: r.get(2)?,
                label: r.get(3)?,
                note: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// An unknown book fails on the foreign key.
pub fn add(conn: &Connection, b: &Bookmark) -> Result<()> {
    conn.execute(
        "INSERT INTO bookmarks (id, book_id, time, label, note, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![b.id, b.book_id, b.time, b.label, b.note, b.created_at],
    )?;
    Ok(())
}

pub fn update(conn: &Connection, id: &str, label: &str, note: Option<&str>) -> Result<()> {
    conn.execute("UPDATE bookmarks SET label = ?2, note = ?3 WHERE id = ?1", params![id, label, note])?;
    Ok(())
}

pub fn remove(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM bookmarks WHERE id = ?1", [id])?;
    Ok(())
}

pub fn clear(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM bookmarks", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::library::{remove_books_in, sample, upsert_books};

    fn mark(id: &str, book: &str, time: f64) -> Bookmark {
        Bookmark { id: id.into(), book_id: book.into(), time, label: "L".into(), note: None, created_at: 1 }
    }

    #[test]
    fn add_update_remove_and_clear() {
        let mut c = open_in_memory();
        upsert_books(&mut c, &[sample("a", "/A")]).unwrap();
        add(&c, &mark("2", "a", 20.0)).unwrap();
        add(&c, &mark("1", "a", 10.0)).unwrap();
        update(&c, "1", "Start", Some("note")).unwrap();
        let all = list(&c).unwrap();
        assert_eq!(all.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!((all[0].label.as_str(), all[0].note.as_deref()), ("Start", Some("note")));

        remove(&c, "1").unwrap();
        assert_eq!(list(&c).unwrap().len(), 1);
        clear(&c).unwrap();
        assert!(list(&c).unwrap().is_empty());
    }

    #[test]
    fn unknown_book_is_refused_and_removed_books_take_their_marks() {
        let mut c = open_in_memory();
        upsert_books(&mut c, &[sample("a", "/A")]).unwrap();
        assert!(add(&c, &mark("x", "nope", 1.0)).is_err());
        add(&c, &mark("1", "a", 1.0)).unwrap();
        remove_books_in(&mut c, "/A").unwrap();
        assert!(list(&c).unwrap().is_empty());
    }
}
