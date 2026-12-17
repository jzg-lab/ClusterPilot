fn main() -> std::process::ExitCode {
    let ledger = std::path::Path::new("/var/lib/clusterpilot-receipts/BC.sqlite3");
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        None if args.next().is_none() => {
            if let Ok(report) = clusterpilot_web_rs::receipts::history(ledger) {
                println!("{report}");
                return std::process::ExitCode::SUCCESS;
            }
        }
        Some("verify") if args.next().is_none() => {
            if let Ok(rows) = clusterpilot_web_rs::receipts::verify_current(ledger) {
                println!("receipt projection verified, rows {rows}");
                return std::process::ExitCode::SUCCESS;
            }
        }
        Some("publish") if args.next().is_none() => {
            if let Ok(rows) = clusterpilot_web_rs::receipts::publish_current(ledger) {
                println!("receipt projection published, rows {rows}");
                return std::process::ExitCode::SUCCESS;
            }
        }
        _ => {}
    }
    eprintln!("receipt action unavailable, check current release and local state");
    std::process::ExitCode::FAILURE
}
