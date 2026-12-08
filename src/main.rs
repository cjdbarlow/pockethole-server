// Libraries
use axum::{routing::get, Router};
use std::sync::{Arc, Mutex};
use axum::extract::DefaultBodyLimit;

// Source
mod database;
mod api;
mod files;
mod auth;

#[tokio::main]
async fn main() {
    // set environment variables
    // TODO make these user settable
    //// Port for server (default :9090 if not set)
    let listen = std::env::var("PORTHOLE_LISTEN").unwrap_or(String::from("127.0.0.1:9090"));
    //// Data folder (default /data if not set)
    ////// Contains sqlite database as porthole.db
    ////// Contains /attachments to store content of files that do not contain utf8 text
    let database_folder = std::env::var("PORTHOLE_DATA").unwrap_or(String::from("data"));
    ////// Maximum size of attachment that is accepted by server
    ////// Expect integer in megabytes (default 20mb if not set)
    let max_upload_mb: usize = std::env::var("PORTHOLE_MAX_UPLOAD_MB")
        .unwrap_or(String::from("20"))
        .parse()
        .expect("PORTHOLE_MAX_UPLOAD_MB must be a whole number");   

    // Set database state to hand to the endpoints
    let state = api::PortholeState {
        db: Arc::new(Mutex::new(database::db_open(&database_folder))),
        attachments_folder: std::path::Path::new(&database_folder).join("attachments"),
    };

    // Endpoints
    let app = Router::new()
        .route("/v1/about", get(api::about))
        .route("/v1/files/{*file_path}", get(api::get_file).put(api::put_file).delete(api::delete_file))
        .route("/v1/changes", get(api::get_status))
        .layer(DefaultBodyLimit::max(max_upload_mb * 1024 * 1024))
        .with_state(state);

    // Listener
    let listener = tokio::net::TcpListener::bind(listen.as_str()).await.unwrap();
    println!("Porthole listening on {listen}");

    // Wait for requests until stopped.
    axum::serve(listener, app).await.unwrap();
}