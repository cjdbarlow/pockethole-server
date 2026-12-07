//Libraries
use serde_json::{json, Value};
use axum::{Json};
use axum::extract::{Path, State, Query};
use axum::http::{HeaderMap, StatusCode};
use axum::body::Bytes;
use rusqlite::Connection;
use std::sync::{Arc, Mutex};
use serde::Deserialize;

use crate::database::{self, DatabaseDeleteOutcome};
use crate::database::DatabaseStatus;
use crate::database::DatabaseWriteOutcome;
use crate::files::{classify_file, save_attachment, FileContent};

// Database status shared by API handlers
#[derive(Clone)]
pub struct PortholeState {
    pub db: Arc<Mutex<Connection>>,
    pub attachments_folder: std::path::PathBuf,
}

// Endpoints
pub async fn about() -> Json<Value> {
    Json(json!({ "name": "porthole", "protocol": 1 }))
}


// get changes since a certain revision
/// declare a named int, which gives that revision number
#[derive(Deserialize)]
pub struct CurrentRevisionNumber {
    since: i64,
}

/// get changes since the CurrentRevisionNumber
pub async fn get_status(
    State(state): State<PortholeState>,
    Query(query): Query<CurrentRevisionNumber>,
) -> Json<DatabaseStatus> {
    let mut connection = state.db.lock().unwrap();
    Json(database::db_get_status(&mut connection, query.since))
}


// get a file by name
pub async fn get_file(
    // get current database handle (needed to see if another process has a lock)
    State(state): State<PortholeState>,
    // get path to the file
    Path(file_path): Path<String>, ) -> Result<String, StatusCode> {

     // check safe path
    if !is_safe_path(&file_path) {
        return Err(StatusCode::BAD_REQUEST);
    }       

    let connection = state.db.lock().unwrap();

    match database::db_read_file(&connection, &file_path) {
        Some(record) => Ok(record.file_content.expect("placeholder until binary download read")),
        None => Err(StatusCode::NOT_FOUND),
    }
}

// upload a new or changed file
pub async fn put_file(
    State(state): State<PortholeState>,
    Path(file_path): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, StatusCode> {
    // check safe API path
    if !is_safe_path(&file_path) {
        return Err(StatusCode::BAD_REQUEST);
    }

    let header = headers.get("X-Base-Rev").ok_or(StatusCode::BAD_REQUEST)?;
    let text = header.to_str().map_err(|_| StatusCode::BAD_REQUEST)?;
    let base_revision: i64 = text.parse().map_err(|_| StatusCode::BAD_REQUEST)?;
    
    // check the base is current before saving anything
    // this is a bit clunky because there is a lock for getting database version currency...
    // and a second lock for writing the record
    // the issue is balancing:
    // a) avoiding locking the db whilst save_file is uploading a large binary to the /attachments
    //    outside of sqlite
    // b) if the db is only read AFTER the attachment is uploaded, and then the client discovers its
    //    stale then an upload will 'fail' despite the attachment already having gone
    // So, the approach is:
    // 1. check the database version and make sure we are current
    // 2. save file to disk
    // 3. check db version (again) and write the database record
    // - as stated above, if the version has changed between step 1 and 3, then:
    //      - the file will have been written 
    //      - the database update will fail
    //      - therefore the file will be on disk but without a corresponding record
    //      - TODO: find a fix for this later if its an issue
    //      - my reckon is it won't be - if the upload is tried again then the hashes will match
    //      - so the 'save file' process will be v quick and the db is unlikely to advance in that time
    {
        let connection = state.db.lock().unwrap();
        if database::db_get_file_current_revision(&connection, &file_path) != base_revision {
            return Err(StatusCode::CONFLICT);
        }
    }

    // declare file as utf8 or binary
    let content = classify_file(&body);

    // if the file is binary, then save it to the attachments folder 
    if let FileContent::Binary(_) = &content {
        save_attachment(&state.attachments_folder, &body);
    }

    // then write the record to the database
    //// open db connection
    let mut connection = state.db.lock().unwrap();
    //// check outcome
    match database::db_write_file(&mut connection, &file_path, base_revision, &content,) {
        DatabaseWriteOutcome::Stored(revision) => Ok(Json(json!({ "rev": revision }))),
        DatabaseWriteOutcome::Refused => Err(StatusCode::CONFLICT),
    }
}

// delete a file
pub async fn delete_file(
    State(state): State<PortholeState>,
    Path(file_path): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    // check safe path
    if !is_safe_path(&file_path) {
       return Err(StatusCode::BAD_REQUEST);
    }

    let header = headers.get("X-Base-Rev").ok_or(StatusCode::BAD_REQUEST)?;
    let text = header.to_str().map_err(|_| StatusCode::BAD_REQUEST)?;
    let base_revision: i64 = text.parse().map_err(|_| StatusCode::BAD_REQUEST)?;

    let mut connection = state.db.lock().unwrap();
    match database::db_delete_file(&mut connection, &file_path, base_revision) {
        DatabaseDeleteOutcome::Deleted(revision) => Ok(Json(json!({ "rev": revision }))),
        DatabaseDeleteOutcome::NotFound => Err(StatusCode::NOT_FOUND),
        DatabaseDeleteOutcome::Refused => Err(StatusCode::CONFLICT),
    }
}

// Other functions
// return TRUE if a path is safe
// return FALSE if a path is unsafe
// unsafe paths aim to modify files outside of the directory (contains .. or /, etc)
// ensure assets written outside of the db are only written to allowed directories
fn is_safe_path(file_path: &str) -> bool {

    // declare the unsafe paths
    let starts_at_root = file_path.starts_with('/');
    let climbs = file_path.split('/').any(|piece| piece == "..");

    // check for unsafe paths
    if starts_at_root || climbs {
        return false;
    } else {
        return true;
    }
}

// Tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safe_paths_allowed() {
        assert!(is_safe_path("inbox.org"));
        assert!(is_safe_path("work/projects.org"));
        assert!(is_safe_path("notes..org"));
    }

    #[test]
    fn test_unsafe_paths_refused() {
        // system root
        assert!(!is_safe_path("/inbox.org"));
        // one level up
        assert!(!is_safe_path("../inbox.org"));
        // two levels up
        assert!(!is_safe_path("../../inbox.org"));
        // sneaky up
        assert!(!is_safe_path("work/../../inbox.org"));
        // ends in ..
        assert!(!is_safe_path("work/.."));
        // important places
        assert!(!is_safe_path("/etc/hosts"));
        // important places
        assert!(!is_safe_path("/etc/hosts"));
    }
}