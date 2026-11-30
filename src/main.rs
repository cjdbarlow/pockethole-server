// Libraries
use axum::{routing::get, Router};

// Source
mod database;
mod api;

#[tokio::main]
async fn main() {
    // Open database
    let _db = database::open_database();
    
    // Endpoints
    let app = Router::new().route("/v1/about", get(api::api_about));

    // Listener
    // TODO: choose port from config
    let listener = tokio::net::TcpListener::bind("0.0.0.0:9090").await.unwrap();
    
    // Wait for requests until stopped.
    axum::serve(listener, app).await.unwrap();
}