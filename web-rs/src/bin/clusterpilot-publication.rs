#![forbid(unsafe_code)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    if clusterpilot_web_rs::assignment::publication()
        .await
        .is_err()
    {
        std::process::exit(1)
    }
}
