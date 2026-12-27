use dokkan_db::Db;
use dokkan_server::{router, AppState};
use std::net::SocketAddr;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "dokkan_server=info,tower_http=info".into()),
        )
        .init();

    let database_url = std::env::var("DATABASE_URL").map_err(|_| {
        "DATABASE_URL is required, e.g. postgres://dokkan:dokkan@localhost:5432/dokkan"
    })?;
    let jwt_secret =
        std::env::var("JWT_SECRET").map_err(|_| "JWT_SECRET is required (long random string)")?;
    if jwt_secret.len() < 32 {
        return Err("JWT_SECRET must be at least 32 characters".into());
    }
    let bind_addr: SocketAddr = std::env::var("BIND_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8080".into())
        .parse()?;

    let db = Db::connect(&database_url).await?;
    db.migrate().await?;
    tracing::info!("migrations applied");

    // Local-master mirror: push a snapshot to the cloud copy every few
    // minutes when configured in Settings. Sales never wait for this;
    // a failed sync just retries next cycle.
    {
        let db = db.clone();
        tokio::spawn(async move {
            let mut last_attempt: Option<std::time::Instant> = None;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                let Some(config) = dokkan_server::load_cloud_sync_config() else {
                    continue;
                };
                // Event-driven: a write syncs seconds later (debounced).
                // The interval remains a fallback, and also pulls
                // purchases entered on the mirror.
                let interval_due = last_attempt
                    .map(|t| t.elapsed().as_secs() >= config.interval_minutes * 60)
                    .unwrap_or(true);
                let pending_due = !interval_due
                    && last_attempt
                        .map(|t| t.elapsed().as_secs() >= 30)
                        .unwrap_or(false)
                    && dokkan_server::cloud_has_pending_purchases().await;
                if !interval_due && !pending_due && !dokkan_server::data_dirty_for_sync() {
                    continue;
                }
                dokkan_server::clear_data_dirty();
                last_attempt = Some(std::time::Instant::now());
                if let Ok(Some(company_id)) = db.first_company_id().await {
                    match dokkan_server::run_cloud_sync(&db, company_id).await {
                        Ok(body) => tracing::info!("cloud mirror synced: {body}"),
                        Err(error) => { dokkan_server::mark_data_dirty(); tracing::warn!("cloud mirror sync failed: {error}"); }
                    }
                }
            }
        });
    }

    {
        let database_url = database_url.clone();
        tokio::spawn(async move {
            loop {
                dokkan_server::auto_backup(&database_url).await;
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            }
        });
    }

    let app = router(AppState {
        db,
        jwt_secret,
        database_url,
        login_failures: Default::default(),
    });
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    tracing::info!("dokkan-server listening on {bind_addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
