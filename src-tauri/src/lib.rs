use std::fs;
use std::time::Duration;
use tauri::Manager;
use tauri_plugin_shell::ShellExt;

/// Standalone desktop: on launch, start the supervisor sidecar, which
/// brings up the embedded PostgreSQL and dokkan-server on loopback.
/// A heartbeat file tells the supervisor the app is alive; when the
/// app closes, the heartbeat goes stale and it shuts both down.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .setup(|app| {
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
        })
        .run(tauri::generate_context!())
        .expect("error while running dokkan desktop");
}
