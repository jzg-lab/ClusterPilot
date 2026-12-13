//! Entry point for the standalone device verifier and roster commands.
#![forbid(unsafe_code)]
use clusterpilot_node::device_command;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    match device_command(&std::env::args().skip(1).collect::<Vec<_>>()).await {
        Ok(report) => println!("{report}"),
        Err(e) => {
            if e.kind() == std::io::ErrorKind::InvalidData {
                eprintln!("device check failed: {e}")
            } else {
                eprintln!("device operation failed ({:?})", e.kind())
            }
            std::process::exit(1)
        }
    }
}
