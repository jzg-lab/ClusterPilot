use clusterpilot_web_rs::ui::{AppState, router};
use std::{env, fs, net::SocketAddr, path::PathBuf};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port = env::var("CLUSTERPILOT_UI_PORT")
        .unwrap_or_else(|_| "7412".to_owned())
        .parse::<u16>()?;
    let token_path = PathBuf::from(env::var("CLUSTERPILOT_UI_TOKEN_FILE")?);
    let token = fs::read_to_string(token_path)?;
    let token = token.trim();
    if token.len() < 32 || token.contains(['\r', '\n']) {
        return Err("invalid UI service token".into());
    }
    let state_dir = PathBuf::from(
        env::var("PI_CODING_AGENT_DIR").unwrap_or_else(|_| "/var/lib/clusterpilot-agent".into()),
    );
    let assets = PathBuf::from(
        env::var("CLUSTERPILOT_UI_ASSET_DIR").unwrap_or_else(|_| "/opt/clusterpilot/ui".into()),
    );
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let state = AppState::open_with_authority(
        token.as_bytes().to_vec(),
        state_dir,
        assets,
        address.to_string(),
    )?;
    let listener = TcpListener::bind(address).await?;
    eprintln!("ClusterPilot local UI ready on {address}");
    axum::serve(listener, router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
