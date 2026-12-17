#![forbid(unsafe_code)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if clusterpilot_node::maintenance::prepare(&args)
        .await
        .is_err()
    {
        eprintln!("prepare unavailable, check local configuration and evidence");
        std::process::exit(1)
    }
}
