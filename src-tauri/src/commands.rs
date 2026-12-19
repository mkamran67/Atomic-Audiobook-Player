//! Tauri commands the UI calls through `src/api/`.

use std::sync::Mutex;

use rusqlite::Connection;
use tauri::State;
use tauri_plugin_dialog::DialogExt;

use crate::error::{Error, Result};
use crate::library::{self, Book};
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
pub fn save_library(db: State<Db>, books: Vec<Book>) -> Result<()> {
    library::replace_books(&mut *db.lock()?, &books)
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
pub fn save_directories(db: State<Db>, dirs: Vec<String>) -> Result<()> {
    library::save_directories(&mut *db.lock()?, &dirs)
}

#[tauri::command]
pub fn get_settings(db: State<Db>) -> Result<std::collections::HashMap<String, serde_json::Value>> {
    settings::load_all(&*db.lock()?)
}

#[tauri::command]
pub fn set_setting(db: State<Db>, key: String, value: serde_json::Value) -> Result<()> {
    settings::set(&*db.lock()?, &key, &value)
}
