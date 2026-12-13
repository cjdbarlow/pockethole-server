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
    let listen = std::env::var("POCKETHOLE_LISTEN").unwrap_or(String::from("127.0.0.1:9090"));
    
    //// Data folder (default /data if not set)
    ////// Contains sqlite database as pockethole.db
    ////// Contains /attachments to store content of files that do not contain utf8 text
    let database_folder = std::env::var("POCKETHOLE_DATA").unwrap_or(String::from("data"));
    
    ////// Maximum size of attachment that is accepted by server
    ////// Expect integer in megabytes (default 20mb if not set, must be at least 2)
    let max_upload_mb: usize = std::env::var("POCKETHOLE_MAX_UPLOAD_MB")
        .unwrap_or(String::from("20"))
        .parse()
        .ok()
        .filter(|n| *n >= 2)
        .expect("POCKETHOLE_MAX_UPLOAD_MB must be a whole number, and at least 2.");

    // Time that a pairing code remains valid
    let pair_limit_time: u8 = std::env::var("POCKETHOLE_PAIR_LIMIT_MINUTES")
        .unwrap_or(String::from("30"))
        .parse()
        .ok()
        .filter(|n| *n >= 5)
        .expect("POCKETHOLE_PAIR_LIMIT_MINUTES must be a whole number between 5 and 255");

    // Number of pair attempts before the server makes the code invalid
    let pair_limit_count: u8 = std::env::var("POCKETHOLE_PAIR_LIMIT_COUNT")
        .unwrap_or(String::from("50"))
        .parse()
        .ok()
        .filter(|n| *n >= 10)
        .expect("POCKETHOLE_PAIR_LIMIT_COUNT must be a whole number between 10 and 255");

    // Sweep interval for when the server should clean orphaned attachments
    let auto_sweep_interval_time: u16 = std::env::var("POCKETHOLE_AUTO_SWEEP_INTERVAL_HOURS")
        .unwrap_or(String::from("168"))
        .parse()
        .ok()
        .expect("POCKETHOLE_AUTO_SWEEP_INTERVAL_HOURS must be a whole number. Set to 0 if no automated sweeping should occur.");

    // How old attachments can be before they are cleaned up
    let sweep_age_time: u16 = std::env::var("POCKETHOLE_SWEEP_AGE_HOURS")
        .unwrap_or(String::from("24"))
        .parse()
        .ok()
        .filter(|n| *n >= 1)
        .expect("POCKETHOLE_SWEEP_AGE_HOURS must be a whole number greater or equal to 1");


    // # Define server commands
    let args: Vec<String> = std::env::args().collect();

    // define the arguments that pockethole-server can be called with
    match args.get(1).map(|word| word.as_str()) {
        // start the server
        Some("start") => commands::start(&listen, &database_folder, max_upload_mb, pair_limit_count, auto_sweep_interval_time, sweep_age_time).await,
        // pair a new device
        Some("pair") => commands::pair(&database_folder, args.get(2), pair_limit_time),
        // unpair a device (or all devices)
        Some("unpair") => commands::unpair(&database_folder, args.get(2)),
        // get list of currently paired devices
        Some("devices") => commands::devices(&database_folder),
        // remove *unreferenced* attachments TODO: clean up deleted ones also
        Some("sweep") => commands::sweep(&database_folder, sweep_age_time),
        // if no argument supplied (or if you write help), bring up the help list
        _ => commands::help(),
    }
}