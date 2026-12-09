// Libraries
use axum::{routing::get, Router};
use std::sync::{Arc, Mutex};
use axum::extract::DefaultBodyLimit;

use crate::api;
use crate::database;

// Functions that define the arguments called to porthole-server
pub async fn start(listen: &str, database_folder: &str, max_upload_mb: usize, pair_limit_time: u8, pair_limit_count: u8) {
    // Set database state to hand to the endpoints
    let state = api::PortholeState {
        db: Arc::new(Mutex::new(database::db_open(&database_folder))),
        attachments_folder: std::path::Path::new(&database_folder).join("attachments"),
        pair_limit_time,
        pair_limit_count,
    };

    // Endpoints
    let app = Router::new()
        .route("/v1/about", get(api::about))
        .route("/v1/files/{*file_path}", get(api::get_file).put(api::put_file).delete(api::delete_file))
        .route("/v1/changes", get(api::get_status))
        .layer(DefaultBodyLimit::max(max_upload_mb * 1024 * 1024))
        .with_state(state);

    // Listener
    let listener = tokio::net::TcpListener::bind(listen).await.unwrap();
    println!("Porthole listening on {listen}");

    // Wait for requests until stopped.
    axum::serve(listener, app).await.unwrap();
}


pub fn help() {
    println!("Usage: porthole-server <command>

Commands:
start           Start the server
pair NAME       Make a one-time code to pair a device called NAME
devices         List paired devices
unpair NAME     Remove a device
unpair --all    Remove every device
help            Show this list"
                );
            return;
}
    