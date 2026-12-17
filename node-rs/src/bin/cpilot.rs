#![forbid(unsafe_code)]
fn main() {
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    match clusterpilot_node::operator::run(std::env::args().skip(1).collect()) {
        Ok(v) if v.is_null() => {}
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("cpilot: {e}");
            std::process::exit(1)
        }
    }
}
