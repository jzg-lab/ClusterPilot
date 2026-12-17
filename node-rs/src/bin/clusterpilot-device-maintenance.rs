#![forbid(unsafe_code)]

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if clusterpilot_node::maintenance::device_release(&std::env::args().skip(1).collect::<Vec<_>>())
        .await
        .is_err()
    {
        eprintln!("device maintenance unavailable, review local release and state");
        std::process::exit(1);
    }
}
