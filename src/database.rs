//Libraries
use std::collections::HashSet;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use crate::files::{FileContent, hash_bytes};

// # Database Setup and Access
// function to initialise a database on first run
fn init_database(db: &Connection) {
    // check the current database number
    let get_db_schema_version:u16 = get_schema_version(db);

    match get_db_schema_version {
        // If no current tables, then create them and advance the schema number
        0 => {
            db.execute_batch(
                "
                -- files table contains, for all files:
                    -- the location in the synced folder (file_path)
                    -- all revisions of that file
                    -- whether the file has now been deleted
                    -- the time the file was created (or updated) in created_at
                -- for utf8 text files (is_binary 0):
                    -- the text of the file in file_content
                -- for all other files (is_binary 1)
                    -- the hash of the content in file_hash
                    -- (this hash also defines the name of the file on the server, and prevents duplicate files being synced twice)

                BEGIN;
                CREATE TABLE IF NOT EXISTS files (
                    revision_number INTEGER PRIMARY KEY AUTOINCREMENT,
                    file_path       TEXT NOT NULL,
                    file_content    TEXT,
                    file_hash       TEXT,
                    is_binary       INTEGER NOT NULL DEFAULT 0,
                    is_deleted      INTEGER NOT NULL DEFAULT 0,
                    created_at      TEXT NOT NULL
                );
                
                -- manifest table is a subset of files, which keeps a list of the most recent version of each file
                CREATE TABLE IF NOT EXISTS manifest (
                    file_path       TEXT PRIMARY KEY,
                    revision_number INTEGER NOT NULL,
                    is_deleted      INTEGER NOT NULL DEFAULT 0
                );

                -- devices lists for all synced devices
                -- device_id is fixed for each device, which means the name can change
                -- device_name is a pretty name for each device
                CREATE TABLE IF NOT EXISTS devices (
                    device_id       INTEGER PRIMARY KEY,
                    device_name     TEXT NOT NULL UNIQUE,
                    token_hash      TEXT NOT NULL UNIQUE,
                    created_at      TEXT NOT NULL,
                    last_seen_at    TEXT
                );

                -- pairing_codes lists codes generated to pair a new device to the server
                -- only one code can exist for a device at a time
                CREATE TABLE IF NOT EXISTS pairing_codes (
                    code_hash       TEXT PRIMARY KEY,
                    device_name     TEXT NOT NULL UNIQUE,
                    expires_at      TEXT NOT NULL
                );
                
                PRAGMA user_version = 1;
                COMMIT;",
            )
            .unwrap_or_else(|e| panic!("Could not initialise database: {e}"));
        },
        // If the schema is at 1, leave it
        1 => return,
        // TODO implement other schema values later
        2.. => panic!("Database version is too high."),
    }

}

pub fn db_open(database_folder: &str) -> Connection {
    std::fs::create_dir_all(database_folder)
    .unwrap_or_else(|e| panic!("Could not create the data folder {database_folder}: {e}"));

    // open db
    let db_path = std::path::Path::new(database_folder).join("pockethole.db");
    let db = Connection::open(&db_path)
        .unwrap_or_else(|e| panic!("Could not open connection to {db_path:?}: {e}"));
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    
    // create tables if not existing already
    init_database(&db);

    // open db
    db
}

// Get current database schema
//// relevant if database structure updated in future
pub fn get_schema_version(db: &Connection) -> u16 {
    db.query_row(
        "PRAGMA user_version;",
        [],
        |row| row.get(0),        
    )
     .unwrap_or_else(|e| panic!("Could not read the database's version: {e}"))
}


// # Authentication functions

// Save the (hashed) device pairing code to the database
// And the time window that allows one (1) device to pair within
// the time specified by PAIR_LIMIT_TIME
#[derive(Debug, PartialEq)]
pub enum DatabasePairOutcome {
    CodeSaved,
    DeviceNameInUse,
}

pub fn db_write_pairing_code(db: &mut Connection, device_name: &str, code_hash: &str, pair_limit_time: u8) -> rusqlite::Result<DatabasePairOutcome> {
    // 0. claim the database before reading, as in db_write_file
    let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;

    // 1. Refuse pairing if the device (name) is taken
    // Check in the devices table for that device name
    // If so is is, return and do not pair
    let devices_with_name: i64 = transaction
        .query_row("SELECT count(*)
                        FROM devices
                        WHERE device_name = ?1;",
                [device_name], |row| row.get(0))?;

    if devices_with_name > 0 {
        return Ok(DatabasePairOutcome::DeviceNameInUse);
    }

    // 2. If this device is not already paired (i.e. in devices table),
    // remove any previous failed pairing attempts from the pairing_codes table
    transaction.execute("DELETE FROM pairing_codes
                            WHERE device_name = ?1;",
                        [device_name])?;

    // 3. Then save the new pairing, valid for POCKETHOLE_PAIR_LIMIT_MINUTES minutes
    let expiry = format!("+{pair_limit_time} minutes");

    transaction.execute("INSERT INTO pairing_codes (code_hash, device_name, expires_at)
                            VALUES (?1, ?2, datetime('now', ?3));",
                        (code_hash, device_name, expiry))?;

    // 4. Commit and return success
    transaction.commit()?;

    Ok(DatabasePairOutcome::CodeSaved)
}

// redeem pairing code
// device hands in a pairing code and receieves an authentication token back
#[derive(Debug, PartialEq)]
pub enum DatabaseRedeemOutcome {
    Paired(String),   // device name
    PairingCodeInvalid,
}

pub fn db_add_device(db: &mut Connection, code_hash: &str, token_hash: &str) -> rusqlite::Result<DatabaseRedeemOutcome> {
    // 0. claim the database
    let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;

    // 1. Clean up expired codes
    transaction.execute("DELETE FROM pairing_codes
                              WHERE expires_at <= datetime('now');",
                        [])?;

    // 2. Punch the ticket for a pairing code:
    // - returns the device name for that code
    // - removes that code from pairing_codes so it can't be redeemed again
    let Some(device_name): Option<String> = transaction
        .query_row("DELETE FROM pairing_codes
                        WHERE code_hash = ?1
                        RETURNING device_name;",
                [code_hash], |row| row.get(0))
        .optional()?
    // handle the Option case where there was no device name by saying code was invalid
    else {
        transaction.commit()?;
        return Ok(DatabaseRedeemOutcome::PairingCodeInvalid);
    };

    // 3. Add the device to the approved devices list
    transaction.execute("INSERT INTO devices (device_name, token_hash, created_at)
                            VALUES (?1, ?2, datetime('now'));",
                        (&device_name, token_hash))?;

    // 4. Commit and return the paired device name
    transaction.commit()?;
    Ok(DatabaseRedeemOutcome::Paired(device_name))

}

// find the device that matches at given pairing token
// returns device id if the device exists
// returns None if device not found
pub fn db_find_device(db: &mut Connection, token_hash: &str) -> rusqlite::Result<Option<i64>> {
    // get the device id for a given token
    let Some(device_id): Option<i64> = db.query_row(
        "SELECT device_id
            FROM devices
            WHERE token_hash = ?1",
            [&token_hash],
            |row| row.get(0))
        .optional()?
    // If device_id not found, return none
    else {
            return Ok(None);
    };

    // If it is found, update the last seen time
    db.execute("UPDATE devices
                    SET last_seen_at = datetime('now')
                    WHERE token_hash = ?1;",
                [&token_hash])?;

    // and return the id
    Ok(Some(device_id))
}

// Return list of devices
//// struct for an individual device
#[derive(Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub created_at: String,
    pub last_seen_at: Option<String>,
}

pub fn db_get_device_list(db: &mut Connection) -> rusqlite::Result<Vec<Device>> {
    // return list of all current devices
    db.prepare(
        "SELECT device_name, created_at, last_seen_at
              FROM devices
              ORDER BY created_at;")?
        // map each row of the returned SQL table to a device
        .query_map([], |row| {
            Ok(Device {
                name: row.get(0)?,
                created_at: row.get(1)?,
                last_seen_at: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<Device>>>()
}

pub fn db_remove_device(db: &mut Connection, device_name: &str) -> rusqlite::Result<Option<String>> {
    // Delete the device if it exists, and return its name
    // Return None if there was no device by that name
    db.query_row("DELETE FROM devices
                    WHERE device_name = ?1
                    RETURNING device_name;",
            [device_name], |row| row.get(0))
        .optional()
}

pub fn db_remove_all_devices(db: &mut Connection) -> rusqlite::Result<usize> {
    // Delete all devices and return the number of deleted rows (returns 0 if none deleted)
    db.execute("DELETE FROM devices;",
                [])
}

// cancel every outstanding pairing code when too many wrong attempts
pub fn db_delete_all_pairing_codes(db: &Connection) -> rusqlite::Result<usize> {
    db.execute("DELETE FROM pairing_codes;", [])
}

// # Routine access functions
// Get changes since a certain revision number
/// Format of reply, containing
/// - the newest revision number
/// - the list of changes
/// NB: actual changes will have to be gotten later with api_get_file
#[derive(Debug, PartialEq, Serialize)]
pub struct DatabaseStatus {
    pub newest: i64,
    pub changes: Vec<DatabaseChange>,
}

/// An individual change
#[derive(Debug, PartialEq, Serialize)]
pub struct DatabaseChange {
    pub path: String,
    pub rev: i64,
    pub deleted: bool,
}

/// The actual function
pub fn db_get_status(db: &mut Connection, since: i64) -> rusqlite::Result<DatabaseStatus> {
    // Sets SQL BEGIN without IMMEDIATE
    // Ensures consistency in read state throughout
    let transaction = db.transaction()?;

    // get the latest revision number
    // return 0 if empty
    let latest_revision: i64 = transaction
        .query_row("SELECT coalesce(max(revision_number), 0) FROM manifest;", [], |row| row.get(0))?;

    // all changes after the devices current state (since)
    let changes: Vec<DatabaseChange> = transaction.prepare(
        "SELECT file_path, revision_number, is_deleted
              FROM manifest
              WHERE revision_number >?1
              ORDER BY revision_number;")?
        // map each row of the returned SQL table to the Change struct
        .query_map([since], |row| {
            Ok(DatabaseChange {
                path: row.get(0)?,
                rev: row.get(1)?,
                deleted: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<DatabaseChange>>>()?;

    Ok(DatabaseStatus {
        newest: latest_revision,
        changes
    })
}

// Read file from the database
// Will be returned as either
// - the content of the file as a string (for utf8)
// - the hash to the file (for binary)

#[derive(Debug, PartialEq)]
pub struct DatabaseReadOutcome {
    pub is_binary: bool,
    pub file_content: Option<String>,
    pub file_hash: Option<String>,
}

// for a UTF8, the row contains the file contents and its metadata
// for a binary file, the row contains the metadata and a pointer to where the file is stored on disk
pub fn db_read_file(db: &Connection, file_path: &str) -> rusqlite::Result<Option<DatabaseReadOutcome>> {

    // NB: manifest always lists the most recent revision number, so we can just take that value
    db.query_row(
        "SELECT is_binary, file_content, file_hash FROM files
                WHERE file_path = ?1
                AND is_deleted = 0
                AND revision_number = (
                    SELECT revision_number
                    FROM manifest
                    WHERE file_path = ?1
                    );",
        [file_path],
        |row| {
            Ok(DatabaseReadOutcome {
                is_binary: row.get(0)?,
                file_content: row.get(1)?,
                file_hash: row.get(2)?,
            })
        }
    )
    .optional()
}

// Write file into the database
/// enum for write outcomes
#[derive(Debug, PartialEq)]
pub enum DatabaseWriteOutcome {
    Stored(i64),
    Refused,
}

pub fn db_write_file(db: &mut Connection, file_path: &str, base_revision: i64, content: &FileContent) -> rusqlite::Result<DatabaseWriteOutcome> {
    // 0. You gotta fight, for your right, to DB reads
    // (claim it before reading, so it doens't change before the read and the write
    let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;

    // 1. Get the DB current revision number from the file in question
    // (Returns 0 if it has never been stored)
    let current_revision = db_get_file_current_revision(&transaction, file_path)?;

    // 2. Abandon the write attempt if client is not synchronised with the DB
    if current_revision != base_revision {
        return Ok(DatabaseWriteOutcome::Refused);
    }

    // 3. Otherwise, write the file
    match content {
        // if utf8, write directly to database
        FileContent::Utf8(content) => {
            transaction.execute("INSERT INTO files (file_path, file_content, created_at)
                                    VALUES (?1, ?2, datetime('now'));",
                                (file_path, content))?;
        }
        // if binary, write the pointer to the db
        // (saving the binary file to disk is handled seperately)
        FileContent::Binary(content) => {
            let hash = hash_bytes(content);

            transaction.execute("INSERT INTO files (file_path, file_hash, is_binary, created_at)
                                    VALUES (?1, ?2, 1, datetime('now'));",
                                (file_path, hash))?;
        }
    }

    // 4. Update the manifest
    let new_revision = transaction.last_insert_rowid();

    transaction.execute("INSERT INTO manifest (file_path, revision_number, is_deleted)
                            VALUES (?1, ?2, 0)
                            ON CONFLICT(file_path) DO UPDATE
                            SET revision_number = excluded.revision_number,
                                is_deleted = excluded.is_deleted;",
                 (file_path, new_revision))?;

    // 5. Commit transaction
    transaction.commit()?;

    // 6. Return result
    Ok(DatabaseWriteOutcome::Stored(new_revision))
}

// Delete a file in the database
// NB: does not actually delete the file, just marks it as deleted and advances the db revision
/// enum for delete outcomes
#[derive(Debug, PartialEq)]
pub enum DatabaseDeleteOutcome {
    Deleted(i64),
    NotFound,
    Refused,
}

pub fn db_delete_file(db: &mut Connection, file_path: &str, base_revision: i64) -> rusqlite::Result<DatabaseDeleteOutcome> {
    // As write row, claim the transaction before reading
    let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;

    // 1. Get the DB current revision number for that file
    let current_revision = db_get_file_current_revision(&transaction, file_path)?;

    // Return NotFound if the file does not exist
    if current_revision == 0 {
        return Ok(DatabaseDeleteOutcome::NotFound);
    }

    // 2. Abandon the delete attempt if client is not synchronised with the server
    if current_revision != base_revision {
        return Ok(DatabaseDeleteOutcome::Refused);
    }

    // 3. Otherwise, 'delete' it from files by recording a new file with empty contents
    // ACTUAL deletion of the content from the database will require periodic trash collection...
    transaction.execute("INSERT INTO files (file_path, is_deleted, created_at)
                            VALUES (?1, 1, datetime('now'));",
                        [file_path])?;


    // 4. Update the manifest to show the file is deleted
    let new_revision = transaction.last_insert_rowid();

    transaction.execute("INSERT INTO manifest (file_path, revision_number, is_deleted)
                            VALUES (?1, ?2, 1)
                            ON CONFLICT(file_path) DO UPDATE
                            SET revision_number = excluded.revision_number,
                                is_deleted = excluded.is_deleted;",
                 (file_path, new_revision))?;

    // 5. Commit transaction
    transaction.commit()?;

    // 6. Return success
    Ok(DatabaseDeleteOutcome::Deleted(new_revision))
}

// function to get the current revision number of a file
// return 0 if no revisions
pub fn db_get_file_current_revision(db: &Connection, file_path: &str) -> rusqlite::Result<i64> {
    // manifest always holds the latest revision number, and its smaller, so look there
    Ok(db.query_row("SELECT revision_number
                       FROM manifest
                       WHERE file_path = ?1;",
                [file_path],
                |row| row.get(0))
        .optional()?
        .unwrap_or(0))
}

// get the hashes of all attachments (current, as well as old revisions and deleted files) and return them as a hashset
pub fn db_get_attachment_hashes_from_files(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    db.prepare("SELECT file_hash
                    FROM files
                    WHERE file_hash IS NOT NULL;")?
        .query_map([], |row| row.get(0))?
        .map(|hash| hash)
        .collect::<rusqlite::Result<HashSet<String>>>()
}

// Tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_tables_exist() {
        let db = Connection::open_in_memory().unwrap();
        init_database(&db);

        let tables: Vec<String> = db
            .prepare("SELECT name FROM sqlite_master
                    WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
                    ORDER BY name;")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|name| name.unwrap())
            .collect();

        assert_eq!(tables, vec!["devices", "files", "manifest", "pairing_codes"]);
    }

    #[test]
    fn test_read_file_returns_none_if_file_missing() {
        let db = Connection::open_in_memory().unwrap();
        init_database(&db);

        assert_eq!(db_read_file(&db, "nothing.org").unwrap(), None);
    }

    #[test]
    fn test_read_file_reads_utf8() {
        // open db and write a text file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));

        assert_eq!(
            db_read_file(&db, "inbox.org").unwrap(), 
            Some(DatabaseReadOutcome {
                is_binary: false,
                file_content: Some(String::from("* TODO Buy milk")),
                file_hash: None,
            }));
    }

    #[test]
    fn test_read_file_reads_binary() {
        // binary file to be written
        let binary_file = vec![137, 80, 78, 71];

        // open db and write a binary file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(
            db_write_file(&mut db, "map.png", 0, &FileContent::Binary(binary_file.clone())).unwrap(),
            DatabaseWriteOutcome::Stored(1));

        assert_eq!(
            db_read_file(&db, "map.png").unwrap(), 
            Some(DatabaseReadOutcome {
                is_binary: true,
                file_content: None,
                file_hash: Some(hash_bytes(&binary_file)),
            }));
    }

    #[test]
    fn test_write_file_stores_new_file() {
        // open db
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Check we can write a file
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));

        // Check we can read the file
        assert_eq!(
            db_read_file(&db, "inbox.org").unwrap(),
            Some(DatabaseReadOutcome {
                is_binary: false,
                file_content: Some(String::from("* TODO Buy milk")),
                file_hash: None,
            }));
    }

    #[test]
    fn test_write_file_stores_edit_to_file() {
        // open db and write a file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);    
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));

        // Check we can update the file
        assert_eq!(db_write_file(&mut db, "inbox.org", 1, &FileContent::Utf8(String::from("* TODO Buy cow"))).unwrap(), DatabaseWriteOutcome::Stored(2));

        // Check we can read the updated file
        assert_eq!(db_read_file(&db, "inbox.org").unwrap(),
                    Some(DatabaseReadOutcome {
                        is_binary: false,
                        file_content: Some(String::from("* TODO Buy cow")),
                        file_hash: None,
                    }));
    }

    // TODO This test probably needs replacing when merge handling is sorted
    #[test]
    fn test_write_file_refuses_when_base_revision_is_wrong() {
        // open db and write a file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);    
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));

        // Check we can't update the file with the incorrect revision number
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy cow"))).unwrap(), DatabaseWriteOutcome::Refused);

        // Check that the file wasn't written
        assert_eq!(db_read_file(&db, "inbox.org").unwrap(),
                    Some(DatabaseReadOutcome {
                        is_binary: false,
                        file_content: Some(String::from("* TODO Buy milk")),
                        file_hash: None,
                    }));
    }

    #[test]
    fn test_revision_numbers_shared_across_all_files() {
        // open db and write two files
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);    
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1)); 

        // Check if writing a new file increments the revision number
        assert_eq!(db_write_file(&mut db, "projects.org", 0, &FileContent::Utf8(String::from("* TODO World domination"))).unwrap(), DatabaseWriteOutcome::Stored(2));        
    }

    #[test]
    fn test_list_changes_empty_database() {
        // open db
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Check there are no changes if the DB is empty
        assert_eq!(
            db_get_status(&mut db, 0).unwrap(),
            DatabaseStatus { newest: 0, changes: vec![] }
        );
    }

    #[test]
    fn test_list_changes_since_zero() {
        // Open DB
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Write two files from revision 0
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));
        assert_eq!(db_write_file(&mut db, "projects.org", 0, &FileContent::Utf8(String::from("* TODO World domination"))).unwrap(), DatabaseWriteOutcome::Stored(2));        

        // Check that both changes are listed
        assert_eq!(
            db_get_status(&mut db, 0).unwrap(),
            DatabaseStatus {
                newest: 2,
                    changes: vec![
                        DatabaseChange {
                            path: String::from("inbox.org"),
                            rev: 1,
                            deleted: false
                        },
                        DatabaseChange {
                            path: String::from("projects.org"),
                            rev: 2,
                            deleted: false
                        },
                    ],
                }
        );
    }

    #[test]
    fn test_list_changes_since_one() {
        // Open DB
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Write two files from revision 0
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));
        assert_eq!(db_write_file(&mut db, "projects.org", 0, &FileContent::Utf8(String::from("* TODO World domination"))).unwrap(), DatabaseWriteOutcome::Stored(2));        

        // Check that only the second change is listed when we look from rev 1
        assert_eq!(
            db_get_status(&mut db, 1).unwrap(),
            DatabaseStatus {
                newest: 2,
                    changes: vec![
                        DatabaseChange {
                            path: String::from("projects.org"),
                            rev: 2,
                            deleted: false
                        },
                    ],
                }
        );
    }

    #[test]
    fn test_list_changes_with_revision() {
        // Open DB
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Write two files from revision 0
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));
        assert_eq!(db_write_file(&mut db, "projects.org", 0, &FileContent::Utf8(String::from("* TODO World domination"))).unwrap(), DatabaseWriteOutcome::Stored(2));        

        // Update one file
        assert_eq!(db_write_file(&mut db, "inbox.org", 1, &FileContent::Utf8(String::from("* TODO Buy cow"))).unwrap(), DatabaseWriteOutcome::Stored(3));

        // Check that only two files are reported, that the revision number is correct
        // changes should be listed in revision order
        assert_eq!(
            db_get_status(&mut db, 0).unwrap(),
            DatabaseStatus {
                newest: 3,
                    changes: vec![
                        DatabaseChange {
                            path: String::from("projects.org"),
                            rev: 2,
                            deleted: false
                        },
                        DatabaseChange {
                            path: String::from("inbox.org"),
                            rev: 3,
                            deleted: false
                        },
                    ],
                }
        );
    }

    #[test]
    fn test_get_device_list_gets_devices() {
        // open db and add two devices
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        db.execute("INSERT INTO devices (device_name, token_hash, created_at, last_seen_at)
                        VALUES ('hal', 'notarealhash', '2026-10-01 10:00:00', '2026-11-01 10:00:00')",
                    []).unwrap();
        // this one also texts that the missing 'last seen' is handled
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('dave', 'alsonotarealhash', '2026-12-02 10:00:00')",
                    []).unwrap();

        // write expected output
        let expected_output = vec![
            Device {
                name: String::from("hal"),
                created_at: String::from("2026-10-01 10:00:00"),
                last_seen_at: Some(String::from("2026-11-01 10:00:00")),
            },
            Device {
                name: String::from("dave"),
                created_at: String::from("2026-12-02 10:00:00"),
                last_seen_at: None,
            },
        ];

        // test
        assert_eq!(db_get_device_list(&mut db), Ok(expected_output));
    }

    #[test]
    fn test_delete_nonexistent_file_404() {
        // Open database
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Deleting a nonexistent file is rejected
        assert_eq!(db_delete_file(&mut db, "nothing.org", 0).unwrap(), DatabaseDeleteOutcome::NotFound);
    }


    #[test]
    fn test_delete_file_deletes_file() {
        // Open database and write a file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));

        // Check that we can delete the file, and doing so advances the revision number
        assert_eq!(db_delete_file(&mut db, "inbox.org", 1).unwrap(), DatabaseDeleteOutcome::Deleted(2));
        assert_eq!(db_read_file(&db, "inbox.org").unwrap(), None);
    }

    #[test]
    fn test_delete_file_refuses_if_client_stale() {
        // Open database, write a file, then update it
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));
        assert_eq!(db_write_file(&mut db, "inbox.org", 1, &FileContent::Utf8(String::from("* TODO Buy cow"))).unwrap(), DatabaseWriteOutcome::Stored(2));

        // Check that if we try an delete from revision 1, we fail...
        assert_eq!(db_delete_file(&mut db, "inbox.org", 1).unwrap(), DatabaseDeleteOutcome::Refused);
        // and that if we read the file, its still there at the latest revision
        assert_eq!(db_read_file(&db, "inbox.org").unwrap(),
                    Some(DatabaseReadOutcome {
                        is_binary: false,
                        file_content: Some(String::from("* TODO Buy cow")),
                        file_hash: None,
                    }));
    }
 
    #[test]
    fn test_deleted_file_is_listed_in_changes() {
        // open database, write and then delete a file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));
        assert_eq!(db_delete_file(&mut db, "inbox.org", 1).unwrap(), DatabaseDeleteOutcome::Deleted(2));

        // check that the deletion is listed in changes, and that the file is listed as deleted
        assert_eq!(
            db_get_status(&mut db, 0).unwrap(),
            DatabaseStatus {
                newest: 2,
                    changes: vec![
                        DatabaseChange {
                            path: String::from("inbox.org"),
                            rev: 2,
                            deleted: true
                        },
                    ],
                }
        );
    }

    #[test]
    fn test_upload_after_deletion_restores_file() {
        // open database, write and then delete a file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));
        assert_eq!(db_delete_file(&mut db, "inbox.org", 1).unwrap(), DatabaseDeleteOutcome::Deleted(2));

        // Reupload the file
        assert_eq!(db_write_file(&mut db, "inbox.org", 2, &FileContent::Utf8(String::from("* TODO Buy cow"))).unwrap(), DatabaseWriteOutcome::Stored(3));

        // Check the file is no longer deleted...
        assert_eq!(
            db_get_status(&mut db, 0).unwrap(),
            DatabaseStatus {
                newest: 3,
                    changes: vec![
                        DatabaseChange {
                            path: String::from("inbox.org"),
                            rev: 3,
                            deleted: false
                        },
                    ],
                }
        );

        // ...And that it has its desired content
        assert_eq!(db_read_file(&db, "inbox.org").unwrap(),
                    Some(DatabaseReadOutcome {
                        is_binary: false,
                        file_content: Some(String::from("* TODO Buy cow")),
                        file_hash: None,
                    }));

    }
 
    #[test]
    fn test_new_db_is_v1() {
        // Open database
        let db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Check that first version is v1
        assert_eq!(get_schema_version(&db), 1);
    }

    #[test]
    fn test_repeat_db_init_keeps_v1() {
        // Open database
        let db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Re-init
        init_database(&db);

        // Check that version remains v1
        assert_eq!(get_schema_version(&db), 1);
    }

    #[test]
    #[should_panic]
    fn test_init_fails_if_db_newer() {
        // Open database
        let db = Connection::open_in_memory().unwrap();

        // Advance db version number
        db.execute_batch("PRAGMA user_version = 2;")
        .unwrap();

        // Check that initialise of database causes panic
        init_database(&db);
    }

    #[test]
    fn test_write_binary_records_hash() {
        // binary file to be written
        let binary_file = vec![137, 80, 78, 71];

        // open database
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // Write binary file
        assert_eq!(
            db_write_file(&mut db, "map.png", 0, &FileContent::Binary(binary_file.clone())).unwrap(),
            DatabaseWriteOutcome::Stored(1));

        // check that the file has been recorded as binary in the db
        let is_binary: bool = db
            .query_row("SELECT is_binary
                            FROM files
                            WHERE file_path = 'map.png' AND revision_number = 1",
                        [], |row| row.get(0))
            .unwrap();

        let file_hash: String = db
            .query_row("SELECT file_hash
                            FROM files
                            WHERE file_path = 'map.png' AND revision_number = 1", [], |row| row.get(0))
            .unwrap();
        
        assert!(is_binary);
        assert_eq!(file_hash, hash_bytes(&binary_file));
    }

    #[test]
    fn test_missing_file_has_no_revision() {
        // open db
        let db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // check if there is no file function returns 0
        assert_eq!(db_get_file_current_revision(&db, "nothing.org").unwrap(), 0);        
    }

    #[test]
    fn test_new_file_is_revision_1() {
        // open db and write file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));

        // check new file returns revision 1
        assert_eq!(db_get_file_current_revision(&db, "inbox.org").unwrap(), 1);       
    }

    #[test]
    fn test_edited_file_is_revision_2() {
        // open db write file edit file etc
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));
        assert_eq!(db_write_file(&mut db, "inbox.org", 1, &FileContent::Utf8(String::from("* TODO Buy cow"))).unwrap(), DatabaseWriteOutcome::Stored(2));

        // check edited file returns revision 2
        assert_eq!(db_get_file_current_revision(&db, "inbox.org").unwrap(), 2);       
    }

    #[test]
    fn test_new_pairing_code_creates_entry() {
        // open db
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // request new device code and check the reply works
        assert_eq!(db_write_pairing_code(&mut db, "hal", "notarealhash", 30), Ok(DatabasePairOutcome::CodeSaved));

        // check the row actally exists
        let count: i64 = db.query_row(
            "SELECT count(*)
                FROM pairing_codes
                WHERE device_name = 'hal' AND code_hash = 'notarealhash'",
            [], |row| row.get(0)).unwrap();
        
        assert_eq!(count, 1);
    }

    #[test]
    fn test_update_pairing_code_creates_one_entry_with_new_hash() {
        // open db
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // request new device code and check the reply works
        assert_eq!(db_write_pairing_code(&mut db, "hal", "notarealhash", 30), Ok(DatabasePairOutcome::CodeSaved));

        // check the row actally exists
        let count: i64 = db.query_row(
            "SELECT count(*)
                FROM pairing_codes
                WHERE device_name = 'hal' AND code_hash = 'notarealhash'",
            [], |row| row.get(0)).unwrap();
        
        assert_eq!(count, 1);

        // request new device code and check the reply indicates created
        assert_eq!(db_write_pairing_code(&mut db, "hal", "alsonotarealhash", 30), Ok(DatabasePairOutcome::CodeSaved));

        // check that only one row exists
        let count: i64 = db.query_row(
            "SELECT count(*)
                FROM pairing_codes
                WHERE device_name = 'hal'",
            [], |row| row.get(0))
            .unwrap();
        
        assert_eq!(count, 1);

        // check that the hash is the new one
        let hash: String = db.query_row(
            "SELECT code_hash
                FROM pairing_codes
                WHERE device_name = 'hal'",
            [], |row| row.get(0))
            .unwrap();

        assert_eq!(hash, "alsonotarealhash");

    }

    #[test]
    fn test_pairing_code_will_not_duplicate_devices() {
        // open db
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // create a row in the devices database so we have an existing entry
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('hal', 'notarealhash', datetime('now'))",
                    []).unwrap();        
        
        // create a new pairing code
        assert_eq!(db_write_pairing_code(&mut db, "hal", "alsonotarealhash", 30), Ok(DatabasePairOutcome::DeviceNameInUse));
    }

    #[test]
    fn test_valid_code_pairs_device() {
        // open db and save a pairing code for a device
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_pairing_code(&mut db, "hal", "notarealhash", 30), Ok(DatabasePairOutcome::CodeSaved));

        // check that the device is paired
        assert_eq!(db_add_device(&mut db, "notarealhash", "notarealtoken"), Ok(DatabaseRedeemOutcome::Paired(String::from("hal"))));

        // check that the token hash for that device is corret
        let token_hash: String = db.query_row(
            "SELECT token_hash
                FROM devices
                WHERE device_name = 'hal'",
            [],
            |row| row.get(0))
        .unwrap();

        assert_eq!(token_hash, "notarealtoken");

        // check the code has gone from pairing_codes and can no longer be used for pairing
        let codes: i64 = db.query_row(
            "SELECT count(*)
                FROM pairing_codes",
                [],
            |row| row.get(0))
            .unwrap();

        assert_eq!(codes, 0)
    }

    #[test]
    fn test_invalid_code_does_not_pair() {
        // open db and save a pairing code for a device
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_pairing_code(&mut db, "hal", "notarealhash", 30), Ok(DatabasePairOutcome::CodeSaved));

        // check that an invalid code will not work
        assert_eq!(db_add_device(&mut db, "ALSOnotarealhash", "notarealtoken"), Ok(DatabaseRedeemOutcome::PairingCodeInvalid));
    }

    #[test]
    fn test_duplicate_code_fails_second_time() {
        // open db and save a pairing code for a device
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_pairing_code(&mut db, "hal", "notarealhash", 30), Ok(DatabasePairOutcome::CodeSaved));

        // check that the device is paired
        assert_eq!(db_add_device(&mut db, "notarealhash", "notarealtoken"), Ok(DatabaseRedeemOutcome::Paired(String::from("hal"))));

       // check that pairing again fails
        assert_eq!(db_add_device(&mut db, "notarealhash", "notarealtoken"), Ok(DatabaseRedeemOutcome::PairingCodeInvalid));

    }

    #[test]
    fn test_expired_code_fails() {
        // open db and save a pairing code for a device
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_pairing_code(&mut db, "hal", "notarealhash", 30), Ok(DatabasePairOutcome::CodeSaved));

        // manually move the expiry time because i don't want to wait minutes
        db.execute_batch("UPDATE pairing_codes
                             SET expires_at = datetime('now', '-1 minutes')
                             WHERE device_name = 'hal';")
        .unwrap();

       // check that pairing fails
        assert_eq!(db_add_device(&mut db, "notarealhash", "notarealtoken"), Ok(DatabaseRedeemOutcome::PairingCodeInvalid));

    }

    #[test]
    fn test_delete_all_pairing_codes_empties_table() {
        // open db and save codes for two devices
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_pairing_code(&mut db, "hal", "notarealhash", 30), Ok(DatabasePairOutcome::CodeSaved));
        assert_eq!(db_write_pairing_code(&mut db, "marvin", "alsonotarealhash", 30), Ok(DatabasePairOutcome::CodeSaved));

        // cancel every code]
        db_delete_all_pairing_codes(&db).unwrap();

        // check none are left
        let codes: i64 = db.query_row("SELECT count(*) FROM pairing_codes", [], |row| row.get(0)).unwrap();
        assert_eq!(codes, 0);
    }

    #[test]
    fn test_correct_token_returns_deviceid() {
        // open db
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // add device with made up hash to the device list
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('hal', 'notarealhash', datetime('now'))",
                    []).unwrap();        
        
        // check that we find it
        assert_eq!(db_find_device(&mut db, "notarealhash").unwrap(), Some(1));    
    }

    #[test]
    fn test_incorrect_token_returns_none() {
        // open db
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // add device with made up hash to the device list
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('hal', 'notarealhash', datetime('now'))",
                    []).unwrap();        
        
        // check that we dont find it
        assert_eq!(db_find_device(&mut db, "alsonotarealhash").unwrap(), None);    
    }

    #[test]
    fn test_find_device_updates_last_seen_at() {
        // open db
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // add device with made up hash to the device list
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('hal', 'notarealhash', datetime('now'))",
                    []).unwrap();
        
        // check that last seen time is null after creation
        // (this doesn't actually matter, except it validates the actual test)
        let seen_at: Option<String> = db.query_row(
            "SELECT last_seen_at
                FROM devices
                WHERE device_name = 'hal'", [], |row| row.get(0))
            .unwrap();

        assert_eq!(seen_at, None);
        
        // check that we find it
        assert_eq!(db_find_device(&mut db, "notarealhash").unwrap(), Some(1));

        // check again
        let seen_at: Option<String> = db.query_row(
            "SELECT last_seen_at
                FROM devices
                WHERE device_name = 'hal'", [], |row| row.get(0))
            .unwrap();

        assert!(seen_at.is_some());
    }

    #[test]
    fn test_db_remove_device_removes_paired_device() {
        // open db and add a device
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('hal', 'notarealhash', datetime('now'))",
                    []).unwrap();

        // check that removing a named device returns that devices name
        assert_eq!(db_remove_device(&mut db, "hal"), Ok(Some(String::from("hal"))));

        // check the device is actually gone from the table
        let device_name: Option<String> = db.query_row(
            "SELECT device_name
                FROM devices
                WHERE device_name = 'hal'", [], |row| row.get(0))
            .optional()
            .unwrap();

        assert_eq!(device_name, None);
    }

    #[test]
    fn test_db_remove_device_returns_none_for_no_device() {
        // open db but add no device
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // check that attempting to remove an unknown device fails
        assert_eq!(db_remove_device(&mut db, "hal"), Ok(None));
    }

    #[test]
    fn test_db_remove_device_leave_others() {
        // open db and add TWO devices
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('hal', 'notarealhash', datetime('now'))",
                    []).unwrap();
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('dave', 'alsonotarealhash', datetime('now'))",
                    []).unwrap();

        // check that removing a named device returns that devices name
        assert_eq!(db_remove_device(&mut db, "hal"), Ok(Some(String::from("hal"))));

        // check the secpmd device is still there
        let device_name: Option<String> = db.query_row(
            "SELECT device_name
                FROM devices
                WHERE device_name = 'dave'", [], |row| row.get(0))
            .unwrap();

        assert_eq!(device_name, Some(String::from("dave")));
    }

    #[test]
    fn test_db_remove_all_devices_removes_multiple_devices() {
        // open db and add a device
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('hal', 'notarealhash', datetime('now'))",
                    []).unwrap();
        db.execute("INSERT INTO devices (device_name, token_hash, created_at)
                        VALUES ('dave', 'alsonotarealhash', datetime('now'))",
                    []).unwrap();

        // remove the devices
        let devices_removed = db_remove_all_devices(&mut db);

        assert_eq!(devices_removed, Ok(2));

        // get count of devices name
        let remaining_device_count: i64 = db
            .query_row("SELECT count(*)
                        FROM devices;",
                    [], |row| row.get(0))
            .unwrap();

        assert_eq!(remaining_device_count, 0);
    }

    #[test]
    fn test_db_remove_all_devices_returns_0_if_nothing_paired() {
        // open db with no devices
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);

        // return 0 if no devices in db
        assert_eq!(db_remove_all_devices(&mut db), Ok(0));
    }

    #[test]
    fn test_get_attachment_hashes_gets_hash() {
        // open db and write a binary file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        let binary_file = vec![137, 80, 78, 71];
        assert_eq!(
            db_write_file(&mut db, "map.png", 0, &FileContent::Binary(binary_file.clone())).unwrap(),
            DatabaseWriteOutcome::Stored(1));

        // check it finds the file
        assert!(db_get_attachment_hashes_from_files(&db).unwrap().contains(&hash_bytes(&binary_file)));
    }

    #[test]
    fn test_get_attachment_hashes_gets_revised_hashes() {
        // open db and write a binary file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        let binary_file = vec![137, 80, 78, 71];
        let binary_file_new = vec![137, 80, 78, 71, 1];

        assert_eq!(
            db_write_file(&mut db, "map.png", 0, &FileContent::Binary(binary_file.clone())).unwrap(),
            DatabaseWriteOutcome::Stored(1));
        
        // write the updated version
        assert_eq!(
            db_write_file(&mut db, "map.png", 1, &FileContent::Binary(binary_file_new.clone())).unwrap(),
            DatabaseWriteOutcome::Stored(2));

        // check it finds both files
        assert!(db_get_attachment_hashes_from_files(&db).unwrap().contains(&hash_bytes(&binary_file)));
        assert!(db_get_attachment_hashes_from_files(&db).unwrap().contains(&hash_bytes(&binary_file_new)));
    }

    #[test]
    fn test_get_attachment_hashes_finds_nothing_for_utf8() {
        // open db and write a text file
        let mut db = Connection::open_in_memory().unwrap();
        init_database(&db);
        assert_eq!(db_write_file(&mut db, "inbox.org", 0, &FileContent::Utf8(String::from("* TODO Buy milk"))).unwrap(), DatabaseWriteOutcome::Stored(1));
    
        // check the vector is empty
        assert!(db_get_attachment_hashes_from_files(&db).unwrap().is_empty());
    }
}