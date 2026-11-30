//Libraries
use rusqlite::Connection;

// Database functions
pub fn open_database(database_folder: &str) -> Connection {
    std::fs::create_dir_all(database_folder).unwrap();

    // open db
    let db_path = std::path::Path::new(database_folder).join("porthole.db");
    let db = Connection::open(db_path).unwrap();

    // create tables if not existing already
    // manifest table lists the file path and the latest revision number
    // files table contains the file content
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS manifest (
           file_path       TEXT PRIMARY KEY,
           revision_number INTEGER NOT NULL,
           is_deleted      INTEGER NOT NULL DEFAULT 0
         );

         CREATE TABLE IF NOT EXISTS files (
           revision_number INTEGER PRIMARY KEY AUTOINCREMENT,
           file_path       TEXT NOT NULL,
           file_content    TEXT,
           is_deleted      INTEGER NOT NULL DEFAULT 0,
           created_at      TEXT NOT NULL
         );",
    )
    .unwrap();
    db
}