//! One-time import of the Electron app's `library.json` and
//! `root_directories.json`. The files are only read, never changed. Electron's
//! `localStorage` data (bookmarks, progress, settings) is not imported: the
//! Tauri webview can't read it (decision recorded in MIGRATION.md, Phase 2).

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::db;
use crate::error::Result;
use crate::library::{self, Book};

const DONE_KEY: &str = "electron_import_done";

/// Electron's `userData` folders, named after `productName`, then `name`.
/// Confirmed for macOS only (`~/Library/Application Support/...`).
pub fn electron_dirs() -> Vec<PathBuf> {
    dirs::config_dir()
        .map(|base| {
            ["Atomic Audiobook Player", "atomic-audiobook-player"]
                .iter()
                .map(|n| base.join(n))
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    pub books: usize,
    pub directories: usize,
}

/// Runs once per database. Skips if the database already holds books or
/// folders, so it never mixes old data into a library in use.
pub fn run_once(conn: &mut Connection, candidates: &[PathBuf]) -> Result<Imported> {
    if db::get_meta(conn, DONE_KEY)?.is_some() {
        return Ok(Imported::default());
    }
    let mut result = Imported::default();
    let empty = library::load_books(conn)?.is_empty() && library::load_directories(conn)?.is_empty();
    if empty {
        if let Some(dir) = candidates.iter().find(|d| has_data(d)) {
            result = import_from(conn, dir)?;
        }
    }
    db::set_meta(conn, DONE_KEY, "1")?;
    Ok(result)
}

fn has_data(dir: &Path) -> bool {
    dir.join("library.json").is_file() || dir.join("root_directories.json").is_file()
}

fn import_from(conn: &mut Connection, dir: &Path) -> Result<Imported> {
    let mut books: Vec<Book> = read_json(&dir.join("library.json"))?.unwrap_or_default();
    for b in &mut books {
        b.cover = cover_path(&b.cover);
    }
    let dirs: Vec<String> = read_json(&dir.join("root_directories.json"))?.unwrap_or_default();
    library::upsert_books(conn, &books)?;
    library::save_directories(conn, &dirs)?;
    Ok(Imported { books: books.len(), directories: dirs.len() })
}

/// Electron stored covers as `audiobook-cover://<encodeURIComponent(path)>`;
/// the Tauri app stores the plain path.
fn cover_path(cover: &str) -> String {
    let Some(enc) = cover.strip_prefix("audiobook-cover://") else {
        return cover.to_string();
    };
    let b = enc.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
        match (b[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&std::fs::read_to_string(path)?)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    const LIBRARY: &str = r#"[{
        "id": "abc", "title": "Dune", "author": "Frank Herbert", "genre": "Fiction",
        "cover": "audiobook-cover://%2FBooks%2FDune%2Fcover%20%C3%A9.jpg", "rating": 0, "status": "in-progress",
        "progress": 12.5, "year": 1965, "duration": "21:02:00", "durationMs": 75720000.4,
        "liked": true, "folderPath": "/Books/Dune/", "addedAt": 1700000000000,
        "chapters": [{"index": 0, "title": "01", "filePath": "/Books/Dune/01.mp3", "durationMs": 1000}],
        "somethingElectronAdded": 1
    }]"#;

    fn electron_dir() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("library.json"), LIBRARY).unwrap();
        std::fs::write(d.path().join("root_directories.json"), r#"["/Books"]"#).unwrap();
        d
    }

    #[test]
    fn imports_once_and_leaves_files_alone() {
        let src = electron_dir();
        let mut c = open_in_memory();
        let missing = src.path().join("nope");
        let got = run_once(&mut c, &[missing, src.path().to_path_buf()]).unwrap();
        assert_eq!(got, Imported { books: 1, directories: 1 });

        let books = library::load_books(&c).unwrap();
        assert_eq!(books[0].title, "Dune");
        assert_eq!(books[0].folder_path, "/Books/Dune");
        assert!(books[0].liked);
        assert_eq!(books[0].chapters.len(), 1);
        assert_eq!(books[0].cover, "/Books/Dune/cover é.jpg");
        assert_eq!(std::fs::read_to_string(src.path().join("library.json")).unwrap(), LIBRARY);

        // A second run does nothing, even after the library is cleared.
        library::remove_books_in(&mut c, "/").unwrap();
        assert_eq!(run_once(&mut c, &[src.path().to_path_buf()]).unwrap(), Imported::default());
        assert!(library::load_books(&c).unwrap().is_empty());
    }

    #[test]
    fn plain_and_odd_covers_pass_through() {
        assert_eq!(cover_path(""), "");
        assert_eq!(cover_path("/a/b.jpg"), "/a/b.jpg");
        assert_eq!(cover_path("audiobook-cover://50%"), "50%");
    }

    #[test]
    fn skips_when_the_library_is_in_use() {
        let src = electron_dir();
        let mut c = open_in_memory();
        library::save_directories(&mut c, &["/Mine".into()]).unwrap();
        run_once(&mut c, &[src.path().to_path_buf()]).unwrap();
        assert_eq!(library::load_directories(&c).unwrap(), ["/Mine"]);
    }

    #[test]
    fn corrupt_file_is_an_error_and_can_retry() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("library.json"), "{not json").unwrap();
        let mut c = open_in_memory();
        assert!(run_once(&mut c, &[d.path().to_path_buf()]).is_err());
        assert!(db::get_meta(&c, DONE_KEY).unwrap().is_none());
    }
}
