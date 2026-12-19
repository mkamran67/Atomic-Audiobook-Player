mod bookmarks;
mod collections;
mod commands;
mod db;
mod error;
mod import;
mod library;
mod paths;
mod progress;
mod settings;

use std::sync::Mutex;

fn open_database() -> error::Result<rusqlite::Connection> {
    let mut conn = db::open(&db::default_path()?)?;
    match import::run_once(&mut conn, &import::electron_dirs()) {
        Ok(n) if n.books + n.directories > 0 => {
            eprintln!("imported {} books and {} folders from the Electron app", n.books, n.directories)
        }
        Ok(_) => {}
        // Not fatal: the app works without the old data, and it retries next launch.
        Err(e) => eprintln!("Electron import failed: {e}"),
    }
    Ok(conn)
}

pub fn run() {
    let conn = open_database().expect("could not open the library database");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::Db(Mutex::new(conn)))
        .invoke_handler(tauri::generate_handler![
            commands::select_directory,
            commands::load_library,
            commands::save_library,
            commands::remove_books_by_directory,
            commands::load_directories,
            commands::save_directories,
            commands::get_settings,
            commands::set_setting,
            commands::set_liked,
            commands::set_book_progress,
            commands::get_playback_state,
            commands::save_playback_state,
            commands::clear_playback_state,
            commands::list_bookmarks,
            commands::add_bookmark,
            commands::update_bookmark,
            commands::remove_bookmark,
            commands::clear_bookmarks,
            commands::list_collections,
            commands::save_collection,
            commands::delete_collection,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}
