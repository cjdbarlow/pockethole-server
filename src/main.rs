// Libraries
use axum::{routing::get, Json, Router};
use serde_json::{json, Value};

// Endpoints
async fn api_about() -> Json<Value> {
    Json(json!({ "name": "porthole", "protocol": 1 }))
}

#[tokio::main]
async fn main() {
    // Endpoints
    let app = Router::new().route("/v1/about", get(api_about));

    // Listener
    // TODO: choose port from config
    let listener = tokio::net::TcpListener::bind("0.0.0.0:9090").await.unwrap();
    
    // Wait for requests until stopped.
    axum::serve(listener, app).await.unwrap();
}