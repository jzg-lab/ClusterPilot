#![forbid(unsafe_code)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if clusterpilot_web_rs::links::run(&args.iter().map(String::as_str).collect::<Vec<_>>())
        .await
        .is_err()
    {
        eprintln!("links unavailable, verify provisioning and local state");
        std::process::exit(1)
    }
}
