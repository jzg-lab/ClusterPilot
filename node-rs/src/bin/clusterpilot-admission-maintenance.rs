#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if clusterpilot_node::maintenance::admission_release(&args)
        .await
        .is_err()
    {
        eprintln!("admission maintenance refused, review local package and state");
        std::process::exit(1)
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("admission maintenance is available on Linux only");
    std::process::exit(1)
}
