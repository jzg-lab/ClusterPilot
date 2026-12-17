#![forbid(unsafe_code)]

#[tokio::main(flavor = "current_thread")]
async fn main() {
    clusterpilot_web_rs::links::standby::entry().await;
}
