#![forbid(unsafe_code)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    if clusterpilot_web_rs::peer_snapshot::run().await.is_err() {
        eprintln!("peer snapshot unavailable, verify the local EasyTier service");
        std::process::exit(1)
    }
}
