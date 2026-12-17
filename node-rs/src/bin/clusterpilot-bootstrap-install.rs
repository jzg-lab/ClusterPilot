#![forbid(unsafe_code)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if clusterpilot_node::maintenance::install_member(&args)
        .await
        .is_err()
    {
        eprintln!("bootstrap install refused, review package and target state");
        std::process::exit(1)
    }
}
