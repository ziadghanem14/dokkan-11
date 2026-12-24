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

    let app = router(AppState {
        db,
        jwt_secret,
        database_url,
    });
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    tracing::info!("dokkan-server listening on {bind_addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
