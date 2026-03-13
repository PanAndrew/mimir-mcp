pub mod config;
pub mod mcp;
pub mod mimir;
pub mod proto;

use axum::Router;
use config::Config;
use mcp::MimirMcpServer;
use rmcp::transport::streamable_http_server::{
    StreamableHttpService, session::local::LocalSessionManager,
};
use anyhow::{Result, Context};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();

    let config = Config::from_file("config.toml")?;

    tracing::info!("=== Mimir MCP Server ===");
    tracing::info!("Version: {}", config.mcp.version);
    tracing::info!("Mimir URL: {}", config.mimir.url);
    tracing::info!("Bind address: {}", config.mcp.bind_address);
    if let Some(ref org_id) = config.mimir.org_id {
        tracing::info!("Tenant ID: {}", org_id);
    }

    let mcp_server = MimirMcpServer::new(config.clone()).await.context("Failed to create Mimir MCP Server")?;

    let mimir_mcp_service = StreamableHttpService::new(
        move || Ok(mcp_server.clone()),
        LocalSessionManager::default().into(),
        Default::default(),
    );

    let app_router = Router::new().nest_service("/mcp", mimir_mcp_service);
    let tcp_listener = tokio::net::TcpListener::bind(config.mcp.bind_address.clone()).await?;
    tracing::info!("Mimir MCP server listening on http://{}", config.mcp.bind_address);

    let _ = axum::serve(tcp_listener, app_router)
        .with_graceful_shutdown(async {
            tokio::signal::ctrl_c().await.unwrap();
            tracing::info!("Received Ctrl+C, shutting down...");
        })
        .await
        .context(format!("Failed to start server on {}", config.mcp.bind_address))?;

    Ok(())
}
