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
    // # Set environment variables
    // TODO make these user settable
    //// Port for server (default :9090 if not set)
    let listen = std::env::var("PORTHOLE_LISTEN").unwrap_or(String::from("127.0.0.1:9090"));
    
    //// Data folder (default /data if not set)
    ////// Contains sqlite database as porthole.db
    ////// Contains /attachments to store content of files that do not contain utf8 text
    let database_folder = std::env::var("PORTHOLE_DATA").unwrap_or(String::from("data"));
    
    ////// Maximum size of attachment that is accepted by server
    ////// Expect integer in megabytes (default 20mb if not set, must be at least 2)
    let max_upload_mb: usize = std::env::var("PORTHOLE_MAX_UPLOAD_MB")
        .unwrap_or(String::from("20"))
        .parse()
        .ok()
        .filter(|n| *n >= 2)
        .expect("PORTHOLE_MAX_UPLOAD_MB must be a whole number, and at least 2.");

    // Time that a pairing code remains valid
    let pair_limit_time: u8 = std::env::var("PORTHOLE_PAIR_LIMIT_MINUTES")
        .unwrap_or(String::from("30"))
        .parse()
        .ok()
        .filter(|n| *n >= 5)
        .expect("PORTHOLE_PAIR_LIMIT_MINUTES must be a whole number between 5 and 255");

    // Number of pair attempts before the server makes the code invalid
    let pair_limit_count: u8 = std::env::var("PORTHOLE_PAIR_LIMIT_COUNT")
        .unwrap_or(String::from("50"))
        .parse()
        .ok()
        .filter(|n| *n >= 10)
        .expect("PORTHOLE_PAIR_LIMIT_COUNT must be a whole number between 10 and 255");


    // # Define server commands
    let args: Vec<String> = std::env::args().collect();

    // program runs with porthole-server
    // define the arguments that 
    match args.get(1).map(|word| word.as_str()) {
        // If called with start
        Some("start") => {}
        // For no command (or help), print the help page
        _ => {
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
    }
    
    // # Database setup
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
    let listener = tokio::net::TcpListener::bind(listen.as_str()).await.unwrap();
    println!("Porthole listening on {listen}");

    // Wait for requests until stopped.
    axum::serve(listener, app).await.unwrap();
}