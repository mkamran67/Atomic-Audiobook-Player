//! UI preferences: one JSON value per key. The UI owns the keys and their
//! shapes (see `src/api/prefs.ts`); Rust only stores them.

use std::collections::HashMap;

use rusqlite::{Connection, params};
use serde_json::Value;

use crate::error::Result;

pub fn load_all(conn: &Connection) -> Result<HashMap<String, Value>> {
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = HashMap::new();
    for row in rows {
        let (key, raw) = row?;
        // A value that no longer parses is skipped, so the UI falls back to its default.
        match serde_json::from_str(&raw) {
            Ok(v) => {
                out.insert(key, v);
            }
            Err(e) => eprintln!("ignoring setting {key}: {e}"),
        }
    }
    Ok(out)
}

/// Stores `value` under `key`; `null` removes the key.
pub fn set(conn: &Connection, key: &str, value: &Value) -> Result<()> {
    if value.is_null() {
        conn.execute("DELETE FROM settings WHERE key = ?1", [key])?;
    } else {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, serde_json::to_string(value)?],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use serde_json::json;

    #[test]
    fn values_round_trip_and_overwrite() {
        let c = open_in_memory();
        set(&c, "fontSize", &json!("lg")).unwrap();
        set(&c, "eq.bands", &json!([1, 2, 3, 4, 5])).unwrap();
        set(&c, "fontSize", &json!("sm")).unwrap();
        let all = load_all(&c).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all["fontSize"], json!("sm"));
        assert_eq!(all["eq.bands"], json!([1, 2, 3, 4, 5]));
    }

    #[test]
    fn null_removes_the_key() {
        let c = open_in_memory();
        set(&c, "theme", &json!("dark")).unwrap();
        set(&c, "theme", &Value::Null).unwrap();
        assert!(load_all(&c).unwrap().is_empty());
    }

    #[test]
    fn corrupt_value_is_skipped() {
        let c = open_in_memory();
        c.execute("INSERT INTO settings VALUES ('bad', '{not json')", []).unwrap();
        set(&c, "good", &json!(true)).unwrap();
        let all = load_all(&c).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all["good"], json!(true));
    }
}
