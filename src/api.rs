//Libraries
use serde_json::{json, Value};
use axum::{Json};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use rusqlite::Connection;
use std::sync::{Arc, Mutex};

use crate::database;

// Endpoints
pub async fn api_about() -> Json<Value> {
    Json(json!({ "name": "porthole", "protocol": 1 }))
}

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