// Libraries
use axum::{routing::get, Router};
use std::sync::{Arc, Mutex};

// Source
mod database;
mod api;
mod files;

#[tokio::main]
async fn main() {
    // set environment variables
    // todo; still let this be user settable, but closer
    let listen = std::env::var("PORTHOLE_LISTEN").unwrap_or(String::from("127.0.0.1:9090"));
    let database_folder = std::env::var("PORTHOLE_DATA").unwrap_or(String::from("data"));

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
        .with_state(state);

    // Listener
    let listener = tokio::net::TcpListener::bind(listen.as_str()).await.unwrap();
    println!("Porthole listening on {listen}");

    // Wait for requests until stopped.
    axum::serve(listener, app).await.unwrap();
}