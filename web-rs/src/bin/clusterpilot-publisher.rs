#![forbid(unsafe_code)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    if clusterpilot_web_rs::publisher::run().await.is_err() {
        eprintln!("publisher unavailable");
        std::process::exit(1)
    }
}
