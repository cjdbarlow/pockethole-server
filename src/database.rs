//Libraries
use rusqlite::Connection;


pub fn open_database() -> Connection {
    std::fs::create_dir_all("data").unwrap();
    let db = Connection::open("data/porthole.db").unwrap();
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