// Libraries
use axum::{routing::get, Router};
use std::sync::{Arc, Mutex};

// Source
mod database;
mod api;
mod content;

#[tokio::main]
async fn main() {
    // set environment variables
    // todo; still let this be user settable, but closer
    let listen = std::env::var("PORTHOLE_LISTEN").unwrap_or(String::from("127.0.0.1:9090"));
    let database_folder = std::env::var("PORTHOLE_DATA").unwrap_or(String::from("data"));

    // Open database
    let db = Arc::new(Mutex::new(database::open_database(&database_folder)));
    
    // Endpoints
    let app = Router::new()
        .route("/v1/about", get(api::api_about))
        .route("/v1/files/{*file_path}", get(api::api_get_file).put(api::api_put_file).delete(api::api_delete_file))
        .route("/v1/changes", get(api::api_get_changes))
        .with_state(db);

    // Listener
    let listener = tokio::net::TcpListener::bind(listen.as_str()).await.unwrap();
    println!("Porthole listening on {listen}");

    // Wait for requests until stopped.
    axum::serve(listener, app).await.unwrap();
}