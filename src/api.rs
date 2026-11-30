//Libraries
use serde_json::{json, Value};
use axum::{Json};

// Endpoints
pub async fn api_about() -> Json<Value> {
    Json(json!({ "name": "porthole", "protocol": 1 }))
}
