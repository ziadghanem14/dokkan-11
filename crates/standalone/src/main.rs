//! Standalone supervisor: one double-click runs everything.
//!
//! On first launch it initializes an embedded PostgreSQL cluster in
//! the user's app-data folder with locally generated secrets, starts
//! PostgreSQL on a loopback-only port, starts dokkan-server against
//! it, waits for /health, then supervises both until interrupted —
//! then stops them cleanly. If a previous instance is still serving,
//! it exits quietly and the app uses that one.
//!
//! Overrides (used by tests and support):
//!   DOKKAN_HOME, DOKKAN_PG_BIN, DOKKAN_SERVER_BIN,
//!   DOKKAN_API_PORT (default 18080), DOKKAN_PG_PORT (default 15432)

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const EXE_SUFFIX: &str = if cfg!(windows) { ".exe" } else { "" };

fn log(message: &str) {
    eprintln!("[dokkan-standalone] {message}");
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).map(PathBuf::from)
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn default_home() -> PathBuf {
    if let Some(home) = env_path("DOKKAN_HOME") {
        return home;
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = env_path("APPDATA") {
            return appdata.join("Dokkan");
        }
    }
    if let Some(home) = env_path("HOME") {
        return home.join(".local/share/dokkan");
    }
    PathBuf::from("cashier-data")
}

fn find_pg_bin() -> Option<PathBuf> {
    if let Some(dir) = env_path("DOKKAN_PG_BIN") {
        return Some(dir);
    }
    let base = exe_dir();
    // Tauri resources layout, sidecar-adjacent layout, and dev layout.
    let candidates = [
        base.join("resources/postgres/bin"),
        base.join("../resources/postgres/bin"),
        base.join("postgres/bin"),
        base.join("../postgres/bin"),
    ];
    candidates
        .into_iter()
        .find(|dir| dir.join(format!("initdb{EXE_SUFFIX}")).exists())
}

fn find_web_dir() -> Option<PathBuf> {
    if let Some(dir) = env_path("DOKKAN_WEB_DIR") {
        return Some(dir);
    }
    let base = exe_dir();
    let candidates = [
        base.join("resources/web"),
        base.join("../resources/web"),
        base.join("web"),
    ];
    candidates
        .into_iter()
        .find(|dir| dir.join("index.html").exists())
}

fn find_server_bin() -> PathBuf {
    if let Some(path) = env_path("DOKKAN_SERVER_BIN") {
        return path;
    }
    exe_dir().join(format!("dokkan-server{EXE_SUFFIX}"))
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("OS random source");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

struct Secrets {
    pg_password: String,
    jwt_secret: String,
}

fn load_or_create_secrets(home: &Path) -> std::io::Result<Secrets> {
    let path = home.join("secrets.env");
    if let Ok(content) = fs::read_to_string(&path) {
        let mut pg_password = String::new();
        let mut jwt_secret = String::new();
        for line in content.lines() {
            if let Some(value) = line.strip_prefix("PG_PASSWORD=") {
                pg_password = value.trim().to_string();
            }
            if let Some(value) = line.strip_prefix("JWT_SECRET=") {
                jwt_secret = value.trim().to_string();
            }
        }
        if !pg_password.is_empty() && jwt_secret.len() >= 32 {
            return Ok(Secrets {
                pg_password,
                jwt_secret,
            });
        }
    }
    let secrets = Secrets {
        pg_password: random_hex(24),
        jwt_secret: random_hex(32),
    };
    fs::write(
        &path,
        format!(
            "PG_PASSWORD={}\nJWT_SECRET={}\n",
            secrets.pg_password, secrets.jwt_secret
        ),
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(secrets)
}

fn command(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn health_ok(api_port: u16) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(
        &format!("127.0.0.1:{api_port}").parse().unwrap(),
        Duration::from_millis(700),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if stream
        .write_all(b"GET /health HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    response.contains("200") && response.contains("\"status\":\"ok\"")
}

fn run_checked(cmd: &mut Command, what: &str) -> Result<(), String> {
    let status = cmd
        .status()
        .map_err(|e| format!("{what}: cannot start ({e})"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{what}: exited with {status}"))
    }
}

fn main() {
    if let Err(error) = run() {
        log(&format!("ERROR: {error}"));
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let home = default_home();
    let api_port: u16 = std::env::var("DOKKAN_API_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(18080);
    let pg_port: u16 = std::env::var("DOKKAN_PG_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15432);

    if health_ok(api_port) {
        log("server already running, reusing it");
        return Ok(());
    }

    let pg_bin = find_pg_bin().ok_or(
        "embedded PostgreSQL binaries not found (expected resources/postgres/bin next to the app)",
    )?;
    let server_bin = find_server_bin();
    if !server_bin.exists() {
        return Err(format!(
            "dokkan-server binary not found at {}",
            server_bin.display()
        ));
    }

    fs::create_dir_all(home.join("logs")).map_err(|e| e.to_string())?;
    let secrets = load_or_create_secrets(&home).map_err(|e| e.to_string())?;
    let pgdata = home.join("pgdata");

    if !pgdata.join("PG_VERSION").exists() {
        log("first launch: initializing database");
        let pwfile = home.join(".pwfile");
        fs::write(&pwfile, format!("{}\n", secrets.pg_password)).map_err(|e| e.to_string())?;
        let result = run_checked(
            command(&pg_bin.join(format!("initdb{EXE_SUFFIX}")))
                .arg("-D")
                .arg(&pgdata)
                .args(["-U", "dokkan", "--auth=scram-sha-256", "-E", "UTF8"])
                .arg(format!("--pwfile={}", pwfile.display()))
                .stdout(Stdio::null()),
            "initdb",
        );
        let _ = fs::remove_file(&pwfile);
        result?;
    }

    log("starting PostgreSQL");
    let pg_log = home.join("logs/postgres.log");
    let started = run_checked(
        command(&pg_bin.join(format!("pg_ctl{EXE_SUFFIX}")))
            .arg("-D")
            .arg(&pgdata)
            .arg("-l")
            .arg(&pg_log)
            .arg("-o")
            .arg(format!("-p {pg_port} -h 127.0.0.1"))
            .args(["-w", "-t", "60", "start"])
            .stdout(Stdio::null()),
        "pg_ctl start",
    );
    if let Err(error) = started {
        // A previous crashed run may have left PostgreSQL up; that is
        // fine as long as the server can connect below.
        log(&format!("{error} (continuing, may already be running)"));
    }

    log("starting dokkan-server");
    let server_log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("logs/server.log"))
        .map_err(|e| e.to_string())?;
    let server_log_err = server_log.try_clone().map_err(|e| e.to_string())?;
    let mut server: Child = command(&server_bin)
        .env(
            "DATABASE_URL",
            format!(
                "postgres://cashier:{}@127.0.0.1:{pg_port}/postgres",
                secrets.pg_password
            ),
        )
        .env("JWT_SECRET", &secrets.jwt_secret)
        .env("DOKKAN_HOME", &home)
        .env("DOKKAN_PG_BIN", &pg_bin)
        .env(
            "BIND_ADDR",
            format!(
                "{}:{api_port}",
                std::env::var("DOKKAN_BIND").unwrap_or_else(|_| "0.0.0.0".to_string())
            ),
        )
        .envs(find_web_dir().map(|dir| ("DOKKAN_WEB_DIR", dir)))
        .stdout(Stdio::from(server_log))
        .stderr(Stdio::from(server_log_err))
        .spawn()
        .map_err(|e| format!("cannot start dokkan-server: {e}"))?;

    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        if health_ok(api_port) {
            break;
        }
        if let Ok(Some(status)) = server.try_wait() {
            stop_postgres(&pg_bin, &pgdata);
            return Err(format!(
                "dokkan-server exited during startup ({status}); see {}",
                home.join("logs/server.log").display()
            ));
        }
        if Instant::now() > deadline {
            let _ = server.kill();
            stop_postgres(&pg_bin, &pgdata);
            return Err("dokkan-server did not become healthy in 90s".into());
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    log(&format!("ready on http://127.0.0.1:{api_port}"));

    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    let _ = ctrlc::set_handler(move || {
        stop_flag.store(true, Ordering::SeqCst);
    });

    // The desktop shell touches a heartbeat file while it runs; when
    // it stops (app closed or crashed) we shut everything down cleanly
    // instead of leaving PostgreSQL and the server orphaned.
    let heartbeat = env_path("DOKKAN_HEARTBEAT_FILE");

    // Supervise until interrupted or the server dies on its own.
    let mut server_exit = None;
    while !stop.load(Ordering::SeqCst) {
        if let Some(path) = &heartbeat {
            let stale = fs::metadata(path)
                .and_then(|m| m.modified())
                .map(|modified| {
                    modified
                        .elapsed()
                        .map(|age| age > Duration::from_secs(25))
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if stale {
                log("desktop app closed, shutting down");
                break;
            }
        }
        match server.try_wait() {
            Ok(Some(status)) => {
                server_exit = Some(status);
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(300)),
            Err(error) => return Err(error.to_string()),
        }
    }

    log("shutting down");
    if server_exit.is_none() {
        let _ = server.kill();
        let _ = server.wait();
    }
    stop_postgres(&pg_bin, &pgdata);
    if let Some(status) = server_exit {
        if !status.success() {
            return Err(format!("dokkan-server exited with {status}"));
        }
    }
    Ok(())
}

fn stop_postgres(pg_bin: &Path, pgdata: &Path) {
    let _ = command(&pg_bin.join(format!("pg_ctl{EXE_SUFFIX}")))
        .arg("-D")
        .arg(pgdata)
        .args(["-m", "fast", "-w", "-t", "30", "stop"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
