//! Desktop: start the supervisor sidecar (embedded PostgreSQL +
//! dokkan-server on loopback) and keep a heartbeat file fresh so it
//! shuts down cleanly when the app closes.
//! Mobile (Android): monitoring client only — the UI talks to the
//! online mirror over HTTPS (VITE_API_URL baked in at build time),
//! so there is no sidecar and no local database.

#[cfg(desktop)]
fn setup_desktop(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use std::fs;
    use std::time::Duration;
    use tauri::Manager;
    use tauri_plugin_shell::ShellExt;

    let data_dir = app
        .path()
        .app_data_dir()
        .expect("app data dir")
        .join("data");
    let _ = fs::create_dir_all(&data_dir);
    let heartbeat = data_dir.join("heartbeat");
    let _ = fs::write(&heartbeat, b"alive");

    let heartbeat_thread = heartbeat.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(5));
        let _ = fs::write(&heartbeat_thread, b"alive");
    });

    match app.shell().sidecar("dokkan-standalone") {
        Ok(command) => {
            let spawned = command
                .env("DOKKAN_HOME", data_dir.to_string_lossy().to_string())
                .env(
                    "DOKKAN_HEARTBEAT_FILE",
                    heartbeat.to_string_lossy().to_string(),
                )
                .spawn();
            if let Err(error) = spawned {
                eprintln!("failed to start dokkan-standalone: {error}");
            }
        }
        Err(error) => {
            eprintln!("dokkan-standalone sidecar missing: {error}");
        }
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_shell::init())
        .setup(setup_desktop);
    builder
        .run(tauri::generate_context!())
        .expect("error while running dokkan");
}
