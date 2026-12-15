//! Standalone operator and peer endpoint. Never print raw input on failures.
#![forbid(unsafe_code)]
use clusterpilot_node::network_command;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    match network_command(&std::env::args().skip(1).collect::<Vec<_>>()).await {
        Ok(report) => println!("{report}"),
        Err(e) => {
            if e.kind() == std::io::ErrorKind::InvalidData {
                eprintln!("network operation rejected: {e}");
            } else {
                eprintln!("network operation failed ({:?})", e.kind());
            }
            std::process::exit(1)
        }
    }
}
