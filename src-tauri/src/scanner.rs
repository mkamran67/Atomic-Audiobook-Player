//! The library scanner (LIB-1 to LIB-3). Finds folders that hold audio files,
//! reads their tags with lofty and saves each book as soon as it is read.
//!
//! B1: a book is added or updated, never the whole library replaced. Books
//! whose folder is gone are removed only after a scan that ran to the end, and
//! never under a root folder that couldn't be read (an unplugged drive).

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use lofty::config::ParseOptions;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::MimeType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::library::{self, Book, Chapter};

/// `.wma` is left out: lofty can't read it and macOS can't play it.
const AUDIO: &[&str] = &["mp3", "m4a", "m4b", "flac", "ogg", "opus", "wav", "aac"];
const IMAGES: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "gif"];
const COVER_NAMES: &[&str] = &["cover", "folder", "front", "album", "artwork"];

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Progress { percent: u32, current_dir: String },
    BookFound(Box<Book>),
    Complete { total_books: usize },
    Error { message: String, path: Option<String> },
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Electron's id, so imported books keep theirs: the first 16 hex digits of
/// the SHA-256 of the folder path.
pub fn book_id(folder: &str) -> String {
    Sha256::digest(folder.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Compares names the way people number files: "2" before "10", case ignored.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(|c| c.is_ascii_digit()) {
                        s.push(c);
                    }
                    s
                };
                let (n, m) = (take(&mut x), take(&mut y));
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let o = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// "01 - Chapter One" → "Chapter One", "03 Track 3" → "Chapter 3".
fn chapter_title(stem: &str, index: usize) -> String {
    let rest = stem.trim_start_matches(|c: char| c.is_ascii_digit());
    let mut s = if rest.len() < stem.len() {
        rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '_' | '-'))
    } else {
        stem
    }
    .to_string();
    for p in ["track", "chapter"] {
        if s.get(..p.len()).is_some_and(|h| h.eq_ignore_ascii_case(p)) {
            s = format!("Chapter {}", s[p.len()..].trim_start());
            break;
        }
    }
    let s = s.trim();
    if s.is_empty() { format!("Chapter {}", index + 1) } else { s.to_string() }
}

fn format_duration(ms: f64) -> String {
    let t = (ms / 1000.0) as u64;
    let (h, m, s) = (t / 3600, (t % 3600) / 60, t % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[derive(Debug, Default)]
struct Discovery {
    dirs: Vec<PathBuf>,
    wma_only: Vec<PathBuf>,
    unreadable_roots: Vec<String>,
}

/// Every folder under the roots that holds audio files, sorted. Symlinks are not followed.
fn discover(roots: &[String]) -> Discovery {
    let mut d = Discovery::default();
    let mut stack: Vec<(PathBuf, bool)> = roots.iter().map(|r| (PathBuf::from(r), true)).collect();
    while let Some((dir, is_root)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            if is_root {
                d.unreadable_roots.push(dir.to_string_lossy().into_owned());
            }
            continue;
        };
        let (mut audio, mut wma) = (false, false);
        for e in entries.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push((e.path(), false));
            } else if t.is_file() {
                let x = ext(&e.path());
                audio |= AUDIO.contains(&x.as_str());
                wma |= x == "wma";
            }
        }
        if audio {
            d.dirs.push(dir);
        } else if wma {
            d.wma_only.push(dir);
        }
    }
    d.dirs.sort();
    d.wma_only.sort();
    d
}

fn read_tags(path: &Path, covers: bool) -> Option<TaggedFile> {
    Probe::open(path).ok()?.options(ParseOptions::new().read_cover_art(covers)).read().ok()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Reads one book folder. Files whose tags can't be read fall back to the
/// folder and file names, as in Electron.
fn read_book(dir: &Path, covers_dir: &Path) -> Result<Book> {
    let mut audio = Vec::new();
    let mut images = Vec::new();
    for e in std::fs::read_dir(dir)?.flatten() {
        if !e.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let p = e.path();
        let x = ext(&p);
        if AUDIO.contains(&x.as_str()) {
            audio.push(p);
        } else if IMAGES.contains(&x.as_str()) {
            images.push(p);
        }
    }
    let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    audio.sort_by(|a, b| natural_cmp(&name(a), &name(b)));
    images.sort_by(|a, b| natural_cmp(&name(a), &name(b)));
    if audio.is_empty() {
        return Err(Error::Other("no audio files left in this folder".into()));
    }

    let folder = dir.to_string_lossy().into_owned();
    let id = book_id(&folder);
    let mut book = Book {
        id: id.clone(),
        title: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| folder.clone()),
        author: "Unknown Author".into(),
        genre: String::new(),
        cover: String::new(),
        rating: 0.0,
        status: "not-started".into(),
        progress: 0.0,
        year: 0,
        duration: String::new(),
        duration_ms: 0.0,
        liked: false,
        folder_path: folder,
        chapters: Vec::new(),
        added_at: now_ms(),
        narrator: None,
        last_played_at: None,
    };

    let mut embedded = String::new();
    if let Some(tag) = read_tags(&audio[0], true).as_ref().and_then(|f| f.primary_tag().or_else(|| f.first_tag())) {
        if let Some(album) = tag.album() {
            book.title = album.into_owned();
        } else if let (Some(t), 1) = (tag.title(), audio.len()) {
            book.title = t.into_owned();
        }
        if let Some(a) = tag.artist() {
            book.author = a.into_owned();
        }
        if let Some(g) = tag.genre() {
            book.genre = g.into_owned();
        }
        if let Some(d) = tag.date() {
            book.year = d.year as i64;
        }
        book.narrator = tag.get_string(ItemKey::Composer).map(str::to_string);
        if let Some(pic) = tag.pictures().first() {
            let x = if pic.mime_type() == Some(&MimeType::Png) { "png" } else { "jpg" };
            let path = covers_dir.join(format!("{id}.{x}"));
            match std::fs::create_dir_all(covers_dir).and_then(|_| std::fs::write(&path, pic.data())) {
                Ok(()) => embedded = path.to_string_lossy().into_owned(),
                Err(e) => eprintln!("could not save the cover of {}: {e}", book.folder_path),
            }
        }
    }

    for (i, file) in audio.iter().enumerate() {
        let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut ch = Chapter {
            index: i as i64,
            title: chapter_title(&stem, i),
            file_path: file.to_string_lossy().into_owned(),
            duration_ms: 0.0,
        };
        if let Some(f) = read_tags(file, false) {
            ch.duration_ms = f.properties().duration().as_millis() as f64;
            if let Some(t) = f.primary_tag().or_else(|| f.first_tag()).and_then(|t| t.title()) {
                ch.title = t.into_owned();
            }
        }
        book.duration_ms += ch.duration_ms;
        book.chapters.push(ch);
    }
    book.duration = format_duration(book.duration_ms);

    // An image in the folder wins over embedded art.
    let lower = |p: &PathBuf| name(p).to_lowercase();
    book.cover = COVER_NAMES
        .iter()
        .find_map(|n| images.iter().find(|p| lower(p).starts_with(n)))
        .or(images.first())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or(embedded);
    Ok(book)
}

fn lock(db: &Mutex<Connection>) -> Result<std::sync::MutexGuard<'_, Connection>> {
    db.lock().map_err(|_| Error::Other("database lock poisoned".into()))
}

/// Scans `roots`, saving each book and reporting through `emit`. When
/// `cancel` is set it stops at the next folder and sends no `Complete`.
pub fn run(db: &Mutex<Connection>, roots: &[String], covers_dir: &Path, cancel: &AtomicBool, emit: &mut dyn FnMut(Event)) {
    let err = |message: String, path: &Path| Event::Error { message, path: Some(path.to_string_lossy().into_owned()) };
    emit(Event::Progress { percent: 0, current_dir: "Looking for audiobook folders…".into() });
    let found = discover(roots);
    for r in &found.unreadable_roots {
        emit(err("This folder can't be read, so its books were left as they are".into(), Path::new(r)));
    }
    for d in &found.wma_only {
        emit(err("Skipped: WMA files can't be read or played on this system".into(), d));
    }

    // Ids to keep when pruning: every book saved, and every folder we couldn't read.
    let mut keep = HashSet::new();
    let mut saved = 0;
    let total = found.dirs.len().max(1);
    for (i, dir) in found.dirs.iter().enumerate() {
        if cancel.load(AtomicOrdering::Relaxed) {
            return;
        }
        let result = read_book(dir, covers_dir).and_then(|b| library::save_scanned(&mut *lock(db)?, &b));
        match result {
            Ok(book) => {
                keep.insert(book.id.clone());
                saved += 1;
                emit(Event::BookFound(Box::new(book)));
            }
            Err(e) => {
                keep.insert(book_id(&dir.to_string_lossy()));
                emit(err(e.to_string(), dir));
            }
        }
        emit(Event::Progress {
            percent: ((i + 1) * 100 / total) as u32,
            current_dir: dir.to_string_lossy().into_owned(),
        });
    }
    if cancel.load(AtomicOrdering::Relaxed) {
        return;
    }

    for root in roots.iter().filter(|r| !found.unreadable_roots.contains(r)) {
        if let Err(e) = lock(db).and_then(|mut c| library::prune(&mut c, root, &keep)) {
            emit(err(e.to_string(), Path::new(root)));
        }
    }
    emit(Event::Complete { total_books: saved });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use lofty::config::WriteOptions;
    use lofty::picture::{Picture, PictureType};
    use lofty::tag::{Tag, TagExt, TagType};

    /// A silent mono 8 kHz 8-bit WAV of `secs` seconds.
    fn wav(path: &Path, secs: u32) {
        let n = 8000 * secs;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + n).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes()); // PCM
        b.extend_from_slice(&1u16.to_le_bytes()); // mono
        b.extend_from_slice(&8000u32.to_le_bytes());
        b.extend_from_slice(&8000u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&8u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&n.to_le_bytes());
        b.resize(b.len() + n as usize, 128);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b).unwrap();
    }

    fn tag_it(path: &Path) {
        let mut t = Tag::new(TagType::Id3v2);
        t.set_album("The Album".into());
        t.set_artist("An Author".into());
        t.set_genre("Fantasy".into());
        t.set_title("Opening".into());
        t.insert_text(ItemKey::RecordingDate, "2001".into());
        t.insert_text(ItemKey::Composer, "A Narrator".into());
        t.push_picture(
            Picture::unchecked(b"\x89PNG fake".to_vec()).pic_type(PictureType::CoverFront).mime_type(MimeType::Png).build(),
        );
        t.save_to_path(path, WriteOptions::default()).unwrap();
    }

    struct Fixture {
        dir: tempfile::TempDir,
        db: Mutex<Connection>,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let r = dir.path().join("root");
            wav(&r.join("Plain/10 - End.wav"), 1);
            wav(&r.join("Plain/2.wav"), 2);
            wav(&r.join("Plain/01 - Start.wav"), 1);
            std::fs::write(r.join("Plain/Cover.JPG"), b"jpg").unwrap();
            std::fs::write(r.join("Plain/notes.txt"), b"x").unwrap();
            wav(&r.join("Series/Tagged/a.wav"), 3);
            tag_it(&r.join("Series/Tagged/a.wav"));
            std::fs::create_dir_all(r.join("Junk")).unwrap();
            std::fs::write(r.join("Junk/readme.txt"), b"x").unwrap();
            std::fs::create_dir_all(r.join("Old")).unwrap();
            std::fs::write(r.join("Old/a.wma"), b"x").unwrap();
            std::fs::create_dir_all(r.join("Broken")).unwrap();
            std::fs::write(r.join("Broken/01 Track 1.mp3"), b"not audio").unwrap();
            Fixture { dir, db: Mutex::new(open_in_memory()) }
        }
        fn root(&self) -> String {
            self.dir.path().join("root").to_string_lossy().into_owned()
        }
        fn covers(&self) -> PathBuf {
            self.dir.path().join("covers")
        }
        fn scan(&self, roots: &[String], cancel: bool) -> Vec<Event> {
            let mut events = Vec::new();
            run(&self.db, roots, &self.covers(), &AtomicBool::new(cancel), &mut |e| events.push(e));
            events
        }
        fn books(&self) -> Vec<Book> {
            let mut b = library::load_books(&self.db.lock().unwrap()).unwrap();
            b.sort_by(|x, y| x.title.cmp(&y.title));
            b
        }
    }

    #[test]
    fn natural_order_and_titles() {
        let mut v = vec!["10.mp3", "2.mp3", "1.mp3", "Part 01b", "part 1a"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["1.mp3", "2.mp3", "10.mp3", "part 1a", "Part 01b"]);
        assert_eq!(chapter_title("01 - Chapter One", 0), "Chapter One");
        assert_eq!(chapter_title("03 Track 3", 2), "Chapter 3");
        assert_eq!(chapter_title("007", 6), "Chapter 7");
        assert_eq!(chapter_title("Prologue", 0), "Prologue");
        assert_eq!(format_duration(3_723_000.0), "1:02:03");
        assert_eq!(format_duration(65_000.0), "1:05");
    }

    #[test]
    fn id_matches_electron() {
        // createHash('sha256').update('/Books/Dune').digest('hex').slice(0, 16)
        let full: String = Sha256::digest(b"/Books/Dune").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(book_id("/Books/Dune"), full[..16]);
    }

    #[test]
    fn scans_books_tags_covers_and_skips_junk() {
        let f = Fixture::new();
        let events = f.scan(&[f.root()], false);
        assert_eq!(events.last(), Some(&Event::Complete { total_books: 3 }));
        let wma_warning = events.iter().any(|e| matches!(e, Event::Error { message, path: Some(p) }
            if message.contains("WMA") && p.ends_with("Old")));
        assert!(wma_warning);

        let books = f.books();
        let titles: Vec<&str> = books.iter().map(|b| b.title.as_str()).collect();
        assert_eq!(titles, ["Broken", "Plain", "The Album"]);

        let broken = &books[0];
        assert_eq!((broken.author.as_str(), broken.duration_ms), ("Unknown Author", 0.0));
        assert_eq!(broken.chapters[0].title, "Chapter 1");

        let plain = &books[1];
        let files: Vec<&str> = plain.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(files, ["Start", "Chapter 2", "End"]);
        assert_eq!((plain.duration_ms, plain.duration.as_str()), (4000.0, "0:04"));
        assert!(plain.cover.ends_with("Cover.JPG"));
        assert_eq!(plain.id, book_id(&plain.folder_path));

        let tagged = &books[2];
        assert_eq!(tagged.author, "An Author");
        assert_eq!(tagged.genre, "Fantasy");
        assert_eq!(tagged.year, 2001);
        assert_eq!(tagged.narrator.as_deref(), Some("A Narrator"));
        assert_eq!(tagged.chapters[0].title, "Opening");
        assert_eq!(tagged.cover, f.covers().join(format!("{}.png", tagged.id)).to_string_lossy());
        assert_eq!(std::fs::read(&tagged.cover).unwrap(), b"\x89PNG fake");
        // Nothing is written into the user's folders.
        assert!(!Path::new(&tagged.folder_path).join(".cover_embedded.png").exists());
    }

    #[test]
    fn cancelled_scan_keeps_other_books_and_sends_no_complete() {
        let f = Fixture::new();
        f.scan(&[f.root()], false);
        library::upsert_books(&mut f.db.lock().unwrap(), &[library::sample("gone", &format!("{}/Gone", f.root()))])
            .unwrap();
        let events = f.scan(&[f.root()], true);
        assert!(!events.iter().any(|e| matches!(e, Event::Complete { .. })));
        assert_eq!(f.books().len(), 4);
    }

    #[test]
    fn rescanning_one_folder_leaves_the_rest_and_prunes_only_inside_it() {
        let f = Fixture::new();
        f.scan(&[f.root()], false);
        std::fs::remove_dir_all(Path::new(&f.root()).join("Plain")).unwrap();
        f.scan(&[format!("{}/Series", f.root())], false);
        assert_eq!(f.books().len(), 3, "Plain is outside the rescanned folder, so it stays");
        f.scan(&[f.root()], false);
        let titles: Vec<String> = f.books().into_iter().map(|b| b.title).collect();
        assert_eq!(titles, ["Broken", "The Album"]);
    }

    #[test]
    fn unreadable_root_is_not_pruned() {
        let f = Fixture::new();
        f.scan(&[f.root()], false);
        let moved = f.dir.path().join("unplugged");
        std::fs::rename(f.root(), &moved).unwrap();
        let events = f.scan(&[f.root()], false);
        assert!(matches!(events.last(), Some(Event::Complete { total_books: 0 })));
        assert_eq!(f.books().len(), 3);
    }

    #[test]
    fn rescan_keeps_likes_and_bulk_edits() {
        let f = Fixture::new();
        f.scan(&[f.root()], false);
        let id = f.books()[2].id.clone();
        {
            let mut c = f.db.lock().unwrap();
            crate::progress::set_liked(&c, &id, true).unwrap();
            let edit = library::BookEdits { author: Some("Edited".into()), ..Default::default() };
            library::update_fields(&mut c, std::slice::from_ref(&id), &edit).unwrap();
        }
        f.scan(&[f.root()], false);
        let b = &f.books()[2];
        assert!(b.liked);
        assert_eq!((b.author.as_str(), b.genre.as_str()), ("Edited", "Fantasy"));
    }
}
