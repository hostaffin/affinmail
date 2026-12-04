use affinmail_server::{create_app, state::AppState};
use std::net::SocketAddr;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // F12: fail fast when the mandatory secrets are absent. No in-code
    // fallback is used anywhere.
    for var in ["ADMIN_TOKEN", "JWT_SECRET"] {
        if std::env::var(var).map(|v| v.trim().is_empty()).unwrap_or(true) {
            eprintln!("FATAL: {var} must be set to a non-empty value");
            std::process::exit(1);
        }
    }

    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(2087);

    let state = AppState::new();
    // F-052: hydrate the in-memory suspension mirror from the DB source of
    // truth on startup, so a restart never leaves stale suspension flags.
    if affinmail_server::provision_db::database_configured() {
        let mirror_state = state.clone();
        tokio::spawn(async move {
            if let Ok(client) = affinmail_server::provision_db::connect_db().await {
                let _ = affinmail_server::provision_db::refresh_suspension_mirror(
                    &client,
                    &mirror_state,
                )
                .await;
            }
        });
    }
    tokio::spawn(affinmail_server::stats::run_collector());
    // Scheduled send dispatcher: due rows go through the normal send path.
    tokio::spawn(affinmail_server::schedule::run_dispatcher());
    let app = create_app(state);

    // F10: loopback-only bind (defence in depth; the reverse proxy fronts it).
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    println!("============================================================");
    println!("      AffinMail 100% Native Rust Backend Server             ");
    println!("   Zero PHP - Zero Docker - High-Performance Sovereign     ");
    println!("============================================================");
    println!("Listening on: http://{}", addr);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}
