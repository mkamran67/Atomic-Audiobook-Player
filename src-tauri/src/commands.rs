//! Tauri commands the UI calls through `src/api/`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::audio::effects::Settings;
use crate::audio::player::{Cmd, Event as PlayerEvent, Player};
use crate::bookmarks::{self, Bookmark};
use crate::collections::{self, Collection};
use crate::error::{Error, Result};
use crate::library::{self, Book};
use crate::progress;
use crate::scanner::{self, Event};
use crate::settings;

pub struct Db(pub Mutex<Connection>);

impl Db {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.0.lock().map_err(|_| Error::Other("database lock poisoned".into()))
    }
}

#[tauri::command]
pub async fn select_directory(app: tauri::AppHandle) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog().file().pick_folder(move |p| {
        let _ = tx.send(p);
    });
    // Waiting here is fine: async commands run off the main thread.
    rx.recv()
        .ok()
        .flatten()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn load_library(db: State<Db>) -> Result<Vec<Book>> {
    library::load_books(&*db.lock()?)
}

#[tauri::command]
pub fn update_books(db: State<Db>, ids: Vec<String>, fields: library::BookEdits) -> Result<()> {
    library::update_fields(&mut *db.lock()?, &ids, &fields)
}

#[tauri::command]
pub fn remove_books_by_directory(db: State<Db>, directory: String) -> Result<Vec<Book>> {
    library::remove_books_in(&mut *db.lock()?, &directory)
}

#[tauri::command]
pub fn load_directories(db: State<Db>) -> Result<Vec<String>> {
    library::load_directories(&*db.lock()?)
}

#[tauri::command]
pub fn save_directories(app: AppHandle, db: State<Db>, dirs: Vec<String>) -> Result<()> {
    library::save_directories(&mut *db.lock()?, &dirs)?;
    allow_files(&app, &dirs);
    Ok(())
}

/// Where embedded cover art is saved (`~/Library/Caches/atomic-audiobook-player/covers` on macOS).
pub fn covers_dir() -> Result<PathBuf> {
    Ok(dirs::cache_dir()
        .ok_or_else(|| Error::Other("no cache folder for this user".into()))?
        .join("atomic-audiobook-player")
        .join("covers"))
}

/// Lets the webview load covers (and in Phase 4, audio) from these folders.
pub fn allow_files(app: &AppHandle, dirs: &[String]) {
    let scope = app.asset_protocol_scope();
    for d in dirs {
        if let Err(e) = scope.allow_directory(d, true) {
            eprintln!("could not allow {d}: {e}");
        }
    }
}

/// The stop flag of the scan that is running, if any.
#[derive(Default)]
pub struct Scan(Mutex<Option<Arc<AtomicBool>>>);

#[tauri::command]
pub fn start_scan(app: AppHandle, scan: State<Scan>, directories: Vec<String>) -> Result<()> {
    let covers = covers_dir()?;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut running = scan.0.lock().map_err(|_| Error::Other("scan lock poisoned".into()))?;
        if let Some(old) = running.replace(cancel.clone()) {
            old.store(true, Ordering::Relaxed);
        }
    }
    allow_files(&app, &directories);
    std::thread::spawn(move || {
        let db = app.state::<Db>();
        let send = |name: &str, payload: serde_json::Value| {
            if let Err(e) = app.emit(name, payload) {
                eprintln!("could not send {name}: {e}");
            }
        };
        scanner::run(&db.0, &directories, &covers, &cancel, &mut |ev| match ev {
            Event::Progress { percent, current_dir } => {
                send("scan://progress", json!({ "percent": percent, "currentDir": current_dir }))
            }
            Event::BookFound(book) => send("scan://book-found", json!(book)),
            Event::Complete { total_books } => send("scan://complete", json!({ "totalBooks": total_books })),
            Event::Error { message, path } => send("scan://error", json!({ "message": message, "path": path })),
        });
    });
    Ok(())
}

#[tauri::command]
pub fn cancel_scan(scan: State<Scan>) -> Result<()> {
    if let Some(c) = scan.0.lock().map_err(|_| Error::Other("scan lock poisoned".into()))?.take() {
        c.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
pub fn get_settings(db: State<Db>) -> Result<std::collections::HashMap<String, serde_json::Value>> {
    settings::load_all(&*db.lock()?)
}

#[tauri::command]
pub fn set_setting(db: State<Db>, key: String, value: serde_json::Value) -> Result<()> {
    settings::set(&*db.lock()?, &key, &value)
}

#[tauri::command]
pub fn set_liked(db: State<Db>, id: String, liked: bool) -> Result<()> {
    progress::set_liked(&*db.lock()?, &id, liked)
}

#[tauri::command]
pub fn clear_playback_state(db: State<Db>, book_id: Option<String>) -> Result<()> {
    progress::clear_playback(&*db.lock()?, book_id.as_deref())
}

#[tauri::command]
pub fn list_bookmarks(db: State<Db>) -> Result<Vec<Bookmark>> {
    bookmarks::list(&*db.lock()?)
}

#[tauri::command]
pub fn add_bookmark(db: State<Db>, bookmark: Bookmark) -> Result<()> {
    bookmarks::add(&*db.lock()?, &bookmark)
}

#[tauri::command]
pub fn update_bookmark(db: State<Db>, id: String, label: String, note: Option<String>) -> Result<()> {
    bookmarks::update(&*db.lock()?, &id, &label, note.as_deref())
}

#[tauri::command]
pub fn remove_bookmark(db: State<Db>, id: String) -> Result<()> {
    bookmarks::remove(&*db.lock()?, &id)
}

#[tauri::command]
pub fn clear_bookmarks(db: State<Db>) -> Result<()> {
    bookmarks::clear(&*db.lock()?)
}

#[tauri::command]
pub fn list_collections(db: State<Db>) -> Result<Vec<Collection>> {
    collections::list(&*db.lock()?)
}

#[tauri::command]
pub fn save_collection(db: State<Db>, collection: Collection) -> Result<()> {
    collections::save(&mut *db.lock()?, &collection)
}

#[tauri::command]
pub fn delete_collection(db: State<Db>, id: String) -> Result<()> {
    collections::delete(&*db.lock()?, &id)
}

/// Starts the player thread; its events go to the UI as `player://…`.
pub fn start_player(app: AppHandle) -> Player {
    Player::spawn(move |ev| {
        let sent = match ev {
            PlayerEvent::State(s) => app.emit("player://state", s),
            PlayerEvent::Save { book_id, chapter, position, progress, finished } => {
                let db = app.state::<Db>();
                let stored = db.lock().and_then(|c| progress::record(&c, &book_id, chapter, position, progress, finished));
                match stored {
                    Ok(status) => app.emit(
                        "player://saved",
                        json!({ "bookId": book_id, "progress": if finished { 100.0 } else { progress }, "status": status }),
                    ),
                    Err(e) => app.emit("player://error", json!({ "message": format!("could not save your place: {e}") })),
                }
            }
            PlayerEvent::Ended => app.emit("player://ended", ()),
            PlayerEvent::Error(message) => app.emit("player://error", json!({ "message": message })),
        };
        if let Err(e) = sent {
            eprintln!("could not send a player event: {e}");
        }
    })
}

/// Opens a book where the listener left it (paused).
#[tauri::command]
pub fn player_open_book(db: State<Db>, player: State<Player>, book_id: String) -> Result<()> {
    let book = progress::book_to_play(&*db.lock()?, &book_id)?;
    player.send(Cmd::Open(book))
}

#[tauri::command]
pub fn player_set_chapter(player: State<Player>, index: usize) -> Result<()> {
    player.send(Cmd::Chapter(index))
}

#[tauri::command]
pub fn player_finish_book(player: State<Player>) -> Result<()> {
    player.send(Cmd::Finish)
}

#[tauri::command]
pub fn player_play(player: State<Player>) -> Result<()> {
    player.send(Cmd::Play)
}

#[tauri::command]
pub fn player_pause(player: State<Player>) -> Result<()> {
    player.send(Cmd::Pause)
}

#[tauri::command]
pub fn player_seek(player: State<Player>, secs: f64) -> Result<()> {
    player.send(Cmd::Seek(secs))
}

#[tauri::command]
pub fn player_set_speed(player: State<Player>, speed: f64) -> Result<()> {
    player.send(Cmd::SetSpeed(speed))
}

/// `bands` must be exactly five dB values (serde rejects other lengths);
/// out-of-range values are clamped by the player.
#[tauri::command]
pub fn player_set_effects(player: State<Player>, bands: [f32; 5], volume: f32, boost: bool) -> Result<()> {
    player.send(Cmd::SetEffects(Settings { bands, volume, boost }))
}
