#![forbid(unsafe_code)]

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    clusterpilot_web_rs::project_release::run(&std::env::args().skip(1).collect::<Vec<_>>()).await
}
