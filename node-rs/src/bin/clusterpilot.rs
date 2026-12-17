//! Compatibility entry point. The executor keeps a separate config and process.
#![forbid(unsafe_code)]
use std::{env, io, os::unix::process::CommandExt, process::Command};
fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if let [mode, path] = args.as_slice()
        && mode == "node"
    {
        return Err(
            Command::new(env::current_exe()?.with_file_name("clusterpilot-node"))
                .arg(path)
                .exec(),
        );
    }
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(3)
        .build()?
        .block_on(clusterpilot_node::controller::run(&args))
}
