// Libraries
use axum::{Router, routing::{get, post}};
use std::{sync::{Arc, Mutex}, time::Duration};
use axum::extract::DefaultBodyLimit;

use crate::{api, database::db_remove_all_devices};
use crate::database;
use crate::auth;
use crate::files;

// Functions that define the arguments called to pockethole-server
pub async fn start(listen: &str, database_folder: &str, max_upload_mb: usize, pair_limit_count: u8, auto_sweep_interval_time: u16, sweep_age_time: u16) {
    // Set database state to hand to the endpoints
    let state = api::PocketholeState {
        db: Arc::new(Mutex::new(database::db_open(&database_folder))),
        attachments_folder: std::path::Path::new(&database_folder).join("attachments"),
        pair_limit_count,
        pair_attempt_count: Arc::new(tokio::sync::Mutex::new(0))
    };

    // Start the sweep job, if enabled
    if auto_sweep_interval_time > 0 {
        // copy the state
        let sweep_state = state.clone();
        let sweep_age = Duration::from_hours(sweep_age_time as u64);

        // start the async process
        tokio::spawn(async move {
            let mut sweep_timer = tokio::time::interval(Duration::from_hours(auto_sweep_interval_time as u64));

            // delay the sweep process one tick
            sweep_timer.tick().await;

            // thereafter, every tick do the sweep
            loop {
                sweep_timer.tick().await;

                // 1. get list of files to be retained
                let retained = {
                    // skip the sweep if the database lock isn't available, rather than crash the task
                    let Ok(connection) = sweep_state.db.lock() else {
                        eprintln!("Automatic sweep skipped: database lock not established.");
                        continue;
                    };

                    // otherwise get the hashes of attachments still pointed to by the files table
                    match database::db_get_attachment_hashes_from_files(&connection) {
                        Ok(hashes) => hashes,
                        Err(e) => {
                            eprintln!("Automatic sweep skipped: could not read the attachment list: {e}");
                            continue;
                        }
                    }
                };

                // 2. Delete orphaned files older than sweep_age
                match files::sweep_attachments(&sweep_state.attachments_folder, &retained, sweep_age) {
                    Ok(count) => println!("Automatic sweep removed {count} leftover files."),
                    Err(e) => eprintln!("Automatic sweep failed: {e}"),
                }
            }
        });
    }

    // Define API endpoints
    //// Open routes accessible without a valid token
    let open = Router::new()
        .route("/v1/about", get(api::about))
        .route("/v1/pair", post(api::pair_device));

    // Protected routes that require a valid token
    //// All new ew routes go ABOVE route_layer, or they won't be checked
    let protected = Router::new()
        .route("/v1/files/{*file_path}", get(api::get_file).put(api::put_file).delete(api::delete_file))
        .route("/v1/changes", get(api::get_status))
        .route_layer(axum::middleware::from_fn_with_state(state.clone(), api::check_token));

    // Merge both groups
    let app = open
        .merge(protected)
        // open and protected routes share state and upload limits
        .layer(DefaultBodyLimit::max(max_upload_mb * 1024 * 1024))
        .with_state(state);

    // Listener
    let listener = tokio::net::TcpListener::bind(listen).await.unwrap_or_else(|e| panic!("Could not listen on {listen}: {e}"));
    println!("Pockethole listening on {listen}");

    // Wait for requests until stopped.
    axum::serve(listener, app).await.expect("Server stopped with an error");
}

// Generate a one-time code for pairing a new device
pub fn pair(database_folder: &str, device_name: Option<&String>, pair_limit_time: u8) {
    // Stop if a name argument was not given
    let Some(device_name) = device_name else {
        println!("Oh no! Pairing requires a device name. Usage: pockethole-server pair NAME");
        return;
    };

    // Otherwise, generate a code, standardise it (hash the version without -, but send it back with -) and hash it
    let code = auth::generate_pairing_code();
    let code_hash = files::hash_bytes(auth::standardise_pairing_code(&code).as_bytes());

    // open db
    let mut db = database::db_open(database_folder);

    match database::db_write_pairing_code(&mut db, device_name, &code_hash, pair_limit_time) {
        Ok(database::DatabasePairOutcome::CodeSaved) =>
            println!("Pairing code for {device_name}: {code}\nValid for {pair_limit_time} minutes."),
        Ok(database::DatabasePairOutcome::DeviceNameInUse) =>
            println!("A device called {device_name} is already paired. Unpair it with `pockethole-server unpair {device_name}` first."),
        Err(e) => 
            eprintln!("Error. Could not save pairing code to device: {e}")
    }
}

// unpair a named device
pub fn unpair(database_folder: &str, device_name: Option<&String>) {
    // Match argument
    match device_name.map(|word| word.as_str()) {
        // If contains --all, them remove all paired devices
        Some("--all") => {
            // confirm first
            println!("Are you sure you want to unpair all devices? Type yes to continue:");

            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer).ok();

            // anything other than yes (in any capitalisation) cancels
            if !answer.trim().eq_ignore_ascii_case("yes") {
                println!("Cancelled. No devices were unpaired.");
                return;
            }
            
            // open db
            let mut db = database::db_open(database_folder);            

            // remove all devices
            let devices_removed = match db_remove_all_devices(&mut db) {
                Ok(deleted_rows ) => deleted_rows,
                Err(e) => {
                    eprintln!("Error. Could not remove devices: {e}");
                    std::process::exit(1);
                }
            };
            println!("Unpaired {devices_removed} devices.")
        }
        // If a valid device name
        Some(device_name) => {
            // open db
            let mut db = database::db_open(database_folder);

            match database::db_remove_device(&mut db, device_name) {
                Ok(Some(_)) =>
                    println!("Unpaired {device_name}."),
                Ok(None) =>
                    println!("Unpairing failed. No device called {device_name} is paired."),
                Err(e) =>
                    eprintln!("Error. Unpairing cancelled. Could not access database: {e}")                    
            }
        }
        // If the device name isn't known
        _ => {
            println!("Unpairing requires a device name. Usage: pockethole-server unpair NAME");
            return;
        } 
    }
}

pub fn devices(database_folder: &str) {
    let mut db = database::db_open(database_folder);            
    let devices = match database::db_get_device_list(&mut db) {
        Ok(devices) => devices,
        Err(e) => {
            eprintln!("Could not read the device list: {e}");
            std::process::exit(1);
        }
    };

    // If no devices, then quit
    if devices.len() == 0 {
        println!("No devices currently paired.");
        return;
    }

    // get maximum width of the name column
    let name_width = devices
        .iter()
        .map(|device| device.name.len())
        .max()
        .unwrap_or(0)
        .max("Device".len());

    // print table header
    println!("{:<name_width$}  {:<19}  {}", "Device", "Paired", "Last seen");
    for device in devices.iter() {
        let name = &device.name;
        let created_at = &device.created_at;
        let last_seen_at = &device.last_seen_at.as_deref()
        .unwrap_or("Never connected");
        println!("{name:<name_width$}  {created_at:<19}  {last_seen_at}");
    }
    
    return;
}

pub fn sweep(database_folder: &str, sweep_age_time: u16) {
    let db = database::db_open(database_folder);
    let attachments_folder = std::path::Path::new(&database_folder).join("attachments");
    let sweep_age_time = std::time::Duration::from_hours(sweep_age_time as u64);

    let retained_files = match database::db_get_attachment_hashes_from_files(&db) {
        Ok(files  ) => files,
        Err(e) => {
            eprintln!("Could not get file list from database: {e}");
            std::process::exit(1);
        }
    };

    match files::sweep_attachments(&attachments_folder, &retained_files, sweep_age_time) {
        Ok(count) => println!("Removed {count} unreferenced attachments."),
        Err(e) => {
            eprintln!("Failed during sweeping attachments: {e}.");
            std::process::exit(1);
        }
    }
}


pub fn help() {
    println!("Usage: pockethole-server <command>

Commands:
start           Start the server
pair NAME       Make a one-time code to pair a device called NAME
devices         List paired devices
unpair NAME     Remove a device
unpair --all    Remove every device
sweep           Remove unreferenced attachments
help            Show this list"
                );
            return;
}
    