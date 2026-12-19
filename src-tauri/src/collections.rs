//! Collections: a named, ordered list of books (DATA-3).

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub book_ids: Vec<String>,
    pub created_at: i64,
}

/// Newest first, the order the page shows them.
pub fn list(conn: &Connection) -> Result<Vec<Collection>> {
    let mut cols = conn
        .prepare("SELECT id, name, description, created_at FROM collections ORDER BY created_at DESC, id")?
        .query_map([], |r| {
            Ok(Collection {
                id: r.get(0)?,
                name: r.get(1)?,
                description: r.get(2)?,
                book_ids: Vec::new(),
                created_at: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut books =
        conn.prepare("SELECT book_id FROM collection_books WHERE collection_id = ?1 ORDER BY position")?;
    for c in &mut cols {
        c.book_ids = books.query_map([&c.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    }
    Ok(cols)
}

/// Inserts or updates the collection and replaces its book list, keeping its
/// order. Duplicate ids keep their first place; an unknown book fails the whole save.
pub fn save(conn: &mut Connection, c: &Collection) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO collections (id, name, description, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, description = excluded.description",
        params![c.id, c.name, c.description, c.created_at],
    )?;
    tx.execute("DELETE FROM collection_books WHERE collection_id = ?1", [&c.id])?;
    {
        let mut add = tx.prepare(
            "INSERT OR IGNORE INTO collection_books (collection_id, book_id, position) VALUES (?1, ?2, ?3)",
        )?;
        for (i, b) in c.book_ids.iter().enumerate() {
            add.execute(params![c.id, b, i as i64])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn delete(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM collections WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::library::{remove_books_in, sample, upsert_books};

    fn col(id: &str, books: &[&str], at: i64) -> Collection {
        Collection {
            id: id.into(),
            name: format!("C {id}"),
            description: String::new(),
            book_ids: books.iter().map(|s| s.to_string()).collect(),
            created_at: at,
        }
    }

    fn with_books() -> Connection {
        let mut c = open_in_memory();
        upsert_books(&mut c, &[sample("a", "/A"), sample("b", "/B"), sample("c", "/C")]).unwrap();
        c
    }

    #[test]
    fn save_keeps_order_and_replaces_books() {
        let mut c = with_books();
        save(&mut c, &col("x", &["c", "a", "c"], 1)).unwrap();
        save(&mut c, &col("y", &["b"], 2)).unwrap();
        let all = list(&c).unwrap();
        assert_eq!(all.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["y", "x"]);
        assert_eq!(all[1].book_ids, ["c", "a"]);

        let mut x = col("x", &["b", "c"], 1);
        x.name = "Renamed".into();
        save(&mut c, &x).unwrap();
        assert_eq!(list(&c).unwrap()[1], x);
    }

    #[test]
    fn unknown_book_fails_without_partial_save() {
        let mut c = with_books();
        save(&mut c, &col("x", &["a"], 1)).unwrap();
        assert!(save(&mut c, &col("x", &["b", "nope"], 1)).is_err());
        assert_eq!(list(&c).unwrap()[0].book_ids, ["a"]);
    }

    #[test]
    fn delete_and_book_removal() {
        let mut c = with_books();
        save(&mut c, &col("x", &["a", "b"], 1)).unwrap();
        remove_books_in(&mut c, "/A").unwrap();
        assert_eq!(list(&c).unwrap()[0].book_ids, ["b"]);
        delete(&c, "x").unwrap();
        assert!(list(&c).unwrap().is_empty());
        let n: i64 = c.query_row("SELECT COUNT(*) FROM collection_books", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }
}
