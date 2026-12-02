//Libraries
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

// Database functions
fn init_database(db: &Connection) {
    // create tables if not existing already
    // files table contains all file content as well as revision history
    // manifest is a smaller, subset table that just lists the file path and the latest revision number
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

// Read file from the database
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

// Write file into the database
/// enum for write outcomes
#[derive(Debug, PartialEq)]
pub enum Upload {
    Stored(i64),
    Refused,
}

pub fn write_file(db: &mut Connection, file_path: &str, base_revision: i64, content: &str) -> Upload {
    // 0. You gotta fight, for your right, to DB reads
    // (claim it before reading, so it doens't change before the read and the write
    let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();

    // 1. Get the DB current revision number from the file in question
    // Return 0 if it has never been stored
    let current_revision: i64 = transaction
        .query_row("SELECT revision_number FROM manifest WHERE file_path = ?1;", [file_path], |row| row.get(0))
        .optional()
        .unwrap()
        .unwrap_or(0);

    // 2. Abandon the write attempt if client is not synchronised with the DB
    if current_revision != base_revision {
        return Upload::Refused;
    }

    // 3. Otherwise, store it as a new revision in files
    transaction.execute("INSERT INTO files (file_path, file_content, created_at)
                            VALUES (?1, ?2, datetime('now'));",
                        (file_path, content)).unwrap();

    // 4. Update the manifest
    let new_revision = transaction.last_insert_rowid();

    transaction.execute("INSERT INTO manifest (file_path, revision_number, is_deleted)
                            VALUES (?1, ?2, 0)
                            ON CONFLICT(file_path) DO UPDATE
                            SET revision_number = excluded.revision_number,
                                is_deleted = excluded.is_deleted;",
                 (file_path, new_revision)).unwrap();

    // 5. Commit transaction
    transaction.commit().unwrap();

    // 6. Return success
    Upload::Stored(new_revision)
}

// Tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_read_file_returns_none_if_file_missing() {
        let db = Connection::open_in_memory().unwrap();
        init_database(&db);

        assert_eq!(read_file(&db, "nothing.org"), None);
    }

    #[test]
    fn test_write_file_stores_new_file() {
        // open db
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Check we can write a file
        assert_eq!(write_file(&mut db, "inbox.org", 0, "* TODO Buy milk"), Upload::Stored(1));

        // Check we can read the file
        assert_eq!(read_file(&db, "inbox.org"), Some(String::from("* TODO Buy milk")));

    }

    #[test]
    fn test_write_file_stores_edit_to_file() {
        // open db and write a file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);    
        assert_eq!(write_file(&mut db, "inbox.org", 0, "* TODO Buy milk"), Upload::Stored(1));

        // Check we can update the file
        assert_eq!(write_file(&mut db, "inbox.org", 1, "* TODO Buy cow"), Upload::Stored(2));

        // Check we can read the updated file
        assert_eq!(read_file(&db, "inbox.org"), Some(String::from("* TODO Buy cow")));
    }

    // TODO This test probably needs replacing when merge handling is sorted
    #[test]
    fn test_write_file_refuses_when_base_revision_is_wrong() {
        // open db and write a file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);    
        assert_eq!(write_file(&mut db, "inbox.org", 0, "* TODO Buy milk"), Upload::Stored(1));

        // Check we can't update the file with the incorrect revision number
        assert_eq!(write_file(&mut db, "inbox.org", 0, "* TODO Buy cow"), Upload::Refused);
        // Check that the file wasn't written
        assert_eq!(read_file(&db, "inbox.org"), Some(String::from("* TODO Buy milk")));
    }

    #[test]
    fn test_revision_numbers_shared_across_all_files() {
        // open db and write two files
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);    
        assert_eq!(write_file(&mut db, "inbox.org", 0, "* TODO Buy milk"), Upload::Stored(1)); 

        // Check if writing a new file increments the revision number
        assert_eq!(write_file(&mut db, "projects.org", 0, "* TODO World domination"), Upload::Stored(2));        
    }
}