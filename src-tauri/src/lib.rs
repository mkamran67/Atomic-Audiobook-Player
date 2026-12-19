mod audio;
mod bookmarks;
mod collections;
mod commands;
mod db;
mod error;
mod import;
mod library;
mod paths;
mod progress;
mod scanner;
mod settings;
#[cfg(test)]
mod testutil;

use std::sync::Mutex;

use tauri::Manager;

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
    let mut allowed = library::load_directories(&conn).unwrap_or_default();
    if let Ok(c) = commands::covers_dir() {
        allowed.push(c.to_string_lossy().into_owned());
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::Db(Mutex::new(conn)))
        .manage(commands::Scan::default())
        .setup(move |app| {
            commands::allow_files(app.handle(), &allowed);
            app.manage(commands::start_player(app.handle().clone()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::select_directory,
            commands::load_library,
            commands::update_books,
            commands::start_scan,
            commands::cancel_scan,
            commands::player_open_book,
            commands::player_set_chapter,
            commands::player_finish_book,
            commands::player_play,
            commands::player_pause,
            commands::player_seek,
            commands::player_set_speed,
            commands::player_set_effects,
            commands::remove_books_by_directory,
            commands::load_directories,
            commands::save_directories,
            commands::get_settings,
            commands::set_setting,
            commands::set_liked,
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
        .build(tauri::generate_context!())
        .expect("error while building the Tauri application")
        .run(|app, event| {
            // Quitting keeps the listener's place.
            if matches!(event, tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit)
                && let Some(player) = app.try_state::<audio::player::Player>()
            {
                player.save_and_wait();
            }
        });
}
