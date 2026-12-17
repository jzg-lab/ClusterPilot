#![forbid(unsafe_code)]

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if clusterpilot_node::maintenance::listener_release(
        &std::env::args().skip(1).collect::<Vec<_>>(),
    )
    .await
    .is_err()
    {
        eprintln!("listener maintenance unavailable, review local release and state");
        std::process::exit(1);
    }
}
