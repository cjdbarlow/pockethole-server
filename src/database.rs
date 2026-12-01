//Libraries
use rusqlite::{Connection, OptionalExtension};

// Database functions
pub fn open_database(database_folder: &str) -> Connection {
    std::fs::create_dir_all(database_folder).unwrap();

    // open db
    let db_path = std::path::Path::new(database_folder).join("porthole.db");
    let db = Connection::open(db_path).unwrap();

    // create tables if not existing already
    init_database(&db);

    // open db
    db
}

pub fn read_file(db: &Connection, file_path: &str) -> Option<String> {
    // NB: manifest always lists the most recent revision number, so we can just take that value
    db.query_row(
        "SELECT file_content FROM files
                WHERE file_path = ?1
                AND is_deleted = 0
                AND revision_number = (
                    SELECT revision_number
                    FROM manifest
                    WHERE file_path = ?1
                    );",
        [file_path],
        |row| row.get(0),        
    )
    .optional()
    .unwrap()
}

fn init_database(db: &Connection) {
    // create tables if not existing already
    // files table contains all file content as well as revision history
    // manifest is a smaller, subset table that just lists the file content and the latest revision
    db.execute_batch(
        "
         CREATE TABLE IF NOT EXISTS files (
           revision_number INTEGER PRIMARY KEY AUTOINCREMENT,
           file_path       TEXT NOT NULL,
           file_content    TEXT,
           is_deleted      INTEGER NOT NULL DEFAULT 0,
           created_at      TEXT NOT NULL
         );
         
         CREATE TABLE IF NOT EXISTS manifest (
           file_path       TEXT PRIMARY KEY,
           revision_number INTEGER NOT NULL,
           is_deleted      INTEGER NOT NULL DEFAULT 0
         );
",
    )
    .unwrap();
}

// Tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_read_file_returns_latest_text() {
        let db = Connection::open_in_memory().unwrap();
        init_database(&db);
        db.execute_batch(
            "INSERT INTO files (file_path, file_content, created_at)
                    VALUES ('inbox.org', '* TODO Buy milk', datetime('now'));
                INSERT INTO manifest (file_path, revision_number)
                    VALUES ('inbox.org', last_insert_rowid());",
        )
        .unwrap();

        assert_eq!(
            read_file(&db, "inbox.org"),
            Some(String::from("* TODO Buy milk"))
        );
    }

    #[test]
    fn test_read_file_returns_none_if_file_missing() {
        let db = Connection::open_in_memory().unwrap();
        init_database(&db);

        assert_eq!(read_file(&db, "nothing.org"), None);
    }
}