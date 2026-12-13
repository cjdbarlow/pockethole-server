//Libraries
use serde_json::{json, Value};
use axum::{Json};
use axum::extract::{Path, State, Query};
use axum::http::{HeaderMap, StatusCode};
use axum::body::Bytes;
use axum::response::{IntoResponse, Response};
use rusqlite::Connection;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use serde::Deserialize;

use crate::database::{self, DatabaseDeleteOutcome, DatabaseRedeemOutcome, db_find_device};
use crate::database::DatabaseStatus;
use crate::database::DatabaseWriteOutcome;
use crate::files::{FileContent, classify_file, read_attachment, save_attachment, hash_bytes};
use crate::auth::{standardise_pairing_code, generate_device_token};

// Database status shared by API handlers
#[derive(Clone)]
pub struct PocketholeState {
    pub db: Arc<Mutex<Connection>>,
    pub attachments_folder: std::path::PathBuf,
    pub pair_limit_count: u8,
    pub pair_attempt_count: Arc<tokio::sync::Mutex<u8>>
}

// Endpoints
pub async fn about() -> Json<Value> {
    Json(json!({ "name": "pockethole", "protocol": 1 }))
}


// pair a device
#[derive(Deserialize)]
pub struct PairRequest {
    code: String,
}

pub async fn pair_device(
        State(state): State<PocketholeState>,
        Json(request): Json<PairRequest>) -> Result<Json<Value>, StatusCode> {

    // Keep pairing code and code hash
    let code_raw = request.code;
    let code_hash = hash_bytes(standardise_pairing_code(&code_raw).as_bytes());

    // Generate device token and token hash from random data
    let token = generate_device_token();
    let token_hash: String = hash_bytes(&token.as_bytes());

    // Get count of consecutive wrong code entries
    let mut count = state.pair_attempt_count.lock().await;

    // Connect to db, logging the hashes of the supplied code and token
    // (in its own block so the db lock is released before the sleep below)
    let outcome = {
        let mut connection = state.db.lock().expect("Database lock unsuccessful.");
        database::db_add_device(&mut connection, &code_hash, &token_hash)
    };

    // return outcome to client
    // -- if the pairing code was valid for that device name
    //     -- return the device name and the token
    // -- if the pairing code was invalid, then return a 401
    match outcome {
        Ok(DatabaseRedeemOutcome::Paired(device)) => {
            // reset pair attempt count
            *count = 0;

            // return the code
            Ok(Json(json!({ "name" : device,
                            "token": token })))
        }
        Ok(DatabaseRedeemOutcome::PairingCodeInvalid) => {
            // advance the wrong-code count
            *count += 1;

            // If wrong-code limit reached, cancel every outstanding code
            if *count >= state.pair_limit_count {
                let connection = state.db.lock().expect("Database lock unsuccessful.");
                match database::db_delete_all_pairing_codes(&connection) {
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("Could not delete pairing codes: {e}");
                        return Err(StatusCode::INTERNAL_SERVER_ERROR);
                    }
                }
                *count = 0;
            }

            // wait 1s to limit how fast an actor could guess codes
            tokio::time::sleep(Duration::from_secs(1)).await;
            // say no
            Err(StatusCode::UNAUTHORIZED)
        }
        Err(e) => {
            eprintln!("Could not pair device: {e}");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

// check token provides valid auth
pub async fn check_token(
    State(state): State<PocketholeState>,
    headers: HeaderMap,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<Response, StatusCode> {
    // get authentication token
    let token = headers.get("Authorization")
        .ok_or(StatusCode::UNAUTHORIZED)?
        .to_str()
        .map_err(|_| StatusCode::UNAUTHORIZED)?
        .strip_prefix("Bearer ")
        .ok_or(StatusCode::UNAUTHORIZED)?;

    // hash it
    let token_hash: String = hash_bytes(&token.as_bytes());

    // get the device id for that hash
    let device_id = {
        let mut connection = state.db.lock().expect("Database lock unsuccessful.");
        db_find_device(&mut connection, &token_hash)
    }
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // If a device ID is found run the intended API call, otherwise return none
    match device_id {
        Some(_) => Ok(next.run(request).await),
        None => Err(StatusCode::UNAUTHORIZED)
    }
}


// get changes since a certain revision
/// declare a named int, which gives that revision number
#[derive(Deserialize)]
pub struct CurrentRevisionNumber {
    since: i64,
}

/// get changes since the CurrentRevisionNumber
pub async fn get_status(
    State(state): State<PocketholeState>,
    Query(query): Query<CurrentRevisionNumber>,
) -> Result<Json<DatabaseStatus>, StatusCode> {
    let mut connection = state.db.lock().expect("Database lock unsuccessful.");
    let status = database::db_get_status(&mut connection, query.since)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(status))
}


// get a file by name
pub async fn get_file(
    State(state): State<PocketholeState>,
    Path(file_path): Path<String>, ) -> Result<Response, StatusCode> {

    //// check safe path
    if !is_safe_path(&file_path) {
        return Err(StatusCode::BAD_REQUEST);
    }       

    // 1. Read the database record as a single transaction (lock not maintained)
    let record = {
        let connection = state.db.lock().expect("Database lock unsuccessful.");
        
        // handle database return
        // - returns the file if found
        // - if no file, return error File Not Found
        // - if db error, return that too and log in server
        match database::db_read_file(&connection, &file_path) {
            Ok(Some(file)) => file,
            Ok(None) => return Err(StatusCode::NOT_FOUND),
            Err(e) => {
                eprintln!("Could not read file: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
    };

    // 2. handle each side
    let file_content = if record.is_binary {
        // if binary, get the file if it exists and read it via hash
        let hash = &record.file_hash
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;

        match read_attachment(&state.attachments_folder, hash) {
            Ok(file) => FileContent::Binary(file),
            Err(e) => {
                eprintln!("Could not read attachment: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }            
        }
    
    } else {
        // otherwise read the string directly
        let file_content = record.file_content
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;

        FileContent::Utf8(file_content)
    };

    // 3. send the file back
    match file_content {
        FileContent::Utf8(text) => Ok(text.into_response()),
        FileContent::Binary(bytes) => Ok(bytes.into_response()),
    }

}

// upload a new or changed file
pub async fn put_file(
    State(state): State<PocketholeState>,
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
        let connection = state.db.lock().expect("Database lock unsuccessful.");
        
        let current_revision = database::db_get_file_current_revision(&connection, &file_path)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

        if current_revision != base_revision {
            return Err(StatusCode::CONFLICT);
        }
    }

    // declare file as utf8 or binary
    let file_type = classify_file(&body);

    // if the file is binary, then save it to the attachments folder 
    if let FileContent::Binary(_) = &file_type {
        match save_attachment(&state.attachments_folder, &body) {
            Ok(_) => {},
            Err(e) => {
                eprintln!("Could not save file: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        };
    }

    // then write the record to the database
    //// open db connection
    let mut connection = state.db.lock().expect("Database lock unsuccessful.");
    //// check outcome
    match database::db_write_file(&mut connection, &file_path, base_revision, &file_type,) {
        Ok(DatabaseWriteOutcome::Stored(revision)) => Ok(Json(json!({ "rev": revision }))),
        Ok(DatabaseWriteOutcome::Refused) => Err(StatusCode::CONFLICT),
        Err(e) => {
            eprintln!("Could not write file: {e}");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

// delete a file
pub async fn delete_file(
    State(state): State<PocketholeState>,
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

    let mut connection = state.db.lock().expect("Database lock unsuccessful.");
    match database::db_delete_file(&mut connection, &file_path, base_revision) {
        Ok(DatabaseDeleteOutcome::Deleted(revision)) => Ok(Json(json!({ "rev": revision }))),
        Ok(DatabaseDeleteOutcome::NotFound) => Err(StatusCode::NOT_FOUND),
        Ok(DatabaseDeleteOutcome::Refused) => Err(StatusCode::CONFLICT),
        Err(e) => {
            eprintln!("Could not delete file: {e}");
            Err(StatusCode::INTERNAL_SERVER_ERROR)            
        }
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