//Libraries
use serde_json::{json, Value};
use axum::{Json};
use axum::extract::{Path, State, Query};
use axum::http::{HeaderMap, StatusCode};
use rusqlite::Connection;
use std::sync::{Arc, Mutex};
use serde::Deserialize;

use crate::database::{self, Delete};
use crate::database::Changes;
use crate::database::Upload;

// Endpoints
pub async fn api_about() -> Json<Value> {
    Json(json!({ "name": "porthole", "protocol": 1 }))
}

// get a file by name
pub async fn api_get_file(
    // get current database handle (needed to see if another process has a lock)
    State(db): State<Arc<Mutex<Connection>>>,
    // get path to the file
    Path(file_path): Path<String>, ) -> Result<String, StatusCode> {

    let connection = db.lock().unwrap();

    match database::read_file(&connection, &file_path) {
        Some(text) => Ok(text),
        None => Err(StatusCode::NOT_FOUND),
    }
}

// upload a new or changed file
pub async fn api_put_file(
    State(db): State<Arc<Mutex<Connection>>>,
    Path(file_path): Path<String>,
    headers: HeaderMap,
    content: String,
) -> Result<Json<Value>, StatusCode> {
    let header = headers.get("X-Base-Rev").ok_or(StatusCode::BAD_REQUEST)?;
    let text = header.to_str().map_err(|_| StatusCode::BAD_REQUEST)?;
    let base_revision: i64 = text.parse().map_err(|_| StatusCode::BAD_REQUEST)?;

    let mut connection = db.lock().unwrap();
    match database::write_file(&mut connection, &file_path, base_revision, &content) {
        Upload::Stored(revision) => Ok(Json(json!({ "rev": revision }))),
        Upload::Refused => Err(StatusCode::CONFLICT),
    }
}

// get changes since a certain revision
/// declare a named int, which gives that revision number
#[derive(Deserialize)]
pub struct CurrentRevisionNumber {
    since: i64,
}

/// get changes since the CurrentRevisionNumber
pub async fn api_get_changes(
    State(db): State<Arc<Mutex<Connection>>>,
    Query(query): Query<CurrentRevisionNumber>,
) -> Json<Changes> {
    let mut connection = db.lock().unwrap();
    Json(database::list_changes(&mut connection, query.since))
}

// delete a file
pub async fn api_delete_file(
    State(db): State<Arc<Mutex<Connection>>>,
    Path(file_path): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    let header = headers.get("X-Base-Rev").ok_or(StatusCode::BAD_REQUEST)?;
    let text = header.to_str().map_err(|_| StatusCode::BAD_REQUEST)?;
    let base_revision: i64 = text.parse().map_err(|_| StatusCode::BAD_REQUEST)?;

    let mut connection = db.lock().unwrap();
    match database::delete_file(&mut connection, &file_path, base_revision) {
        Delete::Deleted(revision) => Ok(Json(json!({ "rev": revision }))),
        Delete::NotFound => Err(StatusCode::NOT_FOUND),
        Delete::Refused => Err(StatusCode::CONFLICT),
    }
}