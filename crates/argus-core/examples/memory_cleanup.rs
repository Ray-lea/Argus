//! Read-only by default. System-wide actions are restricted to disposable labs.
use argus_core::memory_cleanup::{self, CleanupOperation, CleanupStatus};

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() {
        println!(
            "{}",
            serde_json::to_string_pretty(&memory_cleanup::observe()).unwrap()
        );
        return;
    }
    if std::env::var("ARGUS_DISPOSABLE_MACHINE").as_deref() != Ok("1") {
        eprintln!("Execution requires ARGUS_DISPOSABLE_MACHINE=1 in a disposable lab.");
        std::process::exit(2);
    }
    let operation = match args.as_slice() {
        [arg] if arg == "low-priority-standby" => CleanupOperation::LowPriorityStandby,
        [arg] if arg == "working-sets" => CleanupOperation::WorkingSets,
        [arg] if arg == "both" => CleanupOperation::Both,
        _ => {
            eprintln!("Use no arguments (observe), low-priority-standby, working-sets or both.");
            std::process::exit(2);
        }
    };
    let report = memory_cleanup::execute(operation);
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    if report.status != CleanupStatus::Succeeded {
        std::process::exit(1);
    }
}
