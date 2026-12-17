#![forbid(unsafe_code)]
#[tokio::main(worker_threads = 4)]
async fn main() -> std::io::Result<()> {
    clusterpilot_web_rs::gateway::run().await
}
