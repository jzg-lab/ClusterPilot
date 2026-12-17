#![forbid(unsafe_code)]

#[tokio::main]
async fn main() -> std::io::Result<()> {
    clusterpilot_web_rs::web_release::run(&std::env::args().skip(1).collect::<Vec<_>>()).await
}
