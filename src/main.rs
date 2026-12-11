// Libraries

// Source
mod database;
mod commands;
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

    // define the arguments that porthole-server can be called with
    match args.get(1).map(|word| word.as_str()) {
        // start the server
        Some("start") => commands::start(&listen, &database_folder, max_upload_mb, pair_limit_count).await,
        // pair a new device
        Some("pair") => commands::pair(&database_folder, args.get(2), pair_limit_time),
        // unpair a device (or all devices)
        Some("unpair") => commands::unpair(&database_folder, args.get(2)),
        // get list of currently paired devices
        Some("devices") => commands::devices(&database_folder),
        // if no argument supplied (or if you write help), bring up the help list
        _ => commands::help(),
    }
}