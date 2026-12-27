//! Opt-in integration test. No arbitrary PID arguments or business processes.
//! Reuses the Phase A temporary-child harness, but exercises the product broker.
#![allow(dead_code)]
use argus_core::handle_close::{Report, Request, Status};
use serde_json::json;
use std::io::{BufRead, Write};
#[path = "../../argus-core/examples/handle_close_fixture/native.rs"]
mod native;
#[path = "../../argus-core/examples/handle_close_fixture/owned.rs"]
mod owned;
#[path = "close_handle/rules.rs"]
mod rules;
#[path = "../../argus-core/examples/handle_close_fixture/target.rs"]
mod target;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn ensure(condition: bool, message: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}
struct BrokerGuard;
impl Drop for BrokerGuard {
    fn drop(&mut self) {
        let _ = argus_service::handle_close::shutdown();
    }
}

fn fault_helper(mode: &str) -> Result<()> {
    // Fault injection exists only in this example executable, never in Argus.
    fault_channel(
        mode,
        &mut std::io::stdin().lock(),
        &mut std::io::stdout().lock(),
    )
}

pub fn fault_channel(mode: &str, input: &mut impl BufRead, output: &mut impl Write) -> Result<()> {
    let mut gate = [0];
    input.read_exact(&mut gate)?;
    ensure(gate == [1], "bad gate")?;
    let mut line = String::new();
    input.read_line(&mut line)?;
    let value: serde_json::Value = serde_json::from_str(&line)?;
    let prepared = if value.get("Prepare").is_some() {
        argus_core::handle_close::Prepared::prepare(serde_json::from_value(
            value["Prepare"].clone(),
        )?)
    } else {
        argus_core::handle_close::Prepared::prepare_rule(
            serde_json::from_value(value["PrepareRule"]["process"].clone())?,
            serde_json::from_value(value["PrepareRule"]["rule"].clone())?,
        )
    }
    .map_err(|outcome| format!("prepare: {outcome:?}"))?;
    writeln!(
        output,
        "@argus-handles {}",
        json!({"Prepared":prepared.details})
    )?;
    output.flush()?;
    line.clear();
    input.read_line(&mut line)?;
    if mode == "after" {
        let outcome = prepared.commit();
        ensure(
            outcome.status == Status::Closed,
            "fault close did not succeed",
        )?;
    }
    if mode == "timeout" {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
    // Deliberately lose the reply, either before or after the native action.
    Ok(())
}
fn request(child: &mut owned::ChildProcess, key: &str) -> Result<Request> {
    let slots = child.request(&json!({"op":"snapshot"}))?;
    let slot = target::slot(&slots, key)?;
    let process = argus_core::inspector::Request {
        pid: child.identity.pid,
        create_time: argus_core::NtBirthTicks(child.identity.birth_ticks.parse()?).to_birth_ms(),
        kind: argus_core::inspector::Kind::Handles,
    };
    let report = argus_service::inspector::query(process);
    let entry = report.entries.iter().find(|entry| matches!(entry, argus_core::inspector::Entry::Handle {value,..} if *value == slot.value)).ok_or("fixture handle missing from inspection")?;
    Request::from_entry(process, entry).ok_or_else(|| "unresolved fixture object".into())
}
fn prepared(request: Request) -> Result<u64> {
    match argus_service::handle_close::prepare(request) {
        Report::Prepared { ticket, .. } => Ok(ticket),
        other => Err(format!("not prepared: {other:?}").into()),
    }
}
fn status(report: Report, expected: Status) -> Result<()> {
    eprintln!("fixture status: expected={expected:?}; actual={report:?}");
    ensure(
        matches!(report, Report::Finished {outcome} if outcome.status == expected),
        "unexpected close outcome",
    )
}
fn valid(child: &mut owned::ChildProcess, key: &str) -> Result<bool> {
    Ok(target::slot(&child.request(&json!({"op":"snapshot"}))?, key)?.valid)
}

fn run() -> Result<()> {
    ensure(
        argus_core::handle_close::standard_user(),
        "fixture must be ordinary user",
    )?;
    let sandbox = owned::Sandbox::new()?;
    // Drop the exclusive journal before the sandbox, including error paths.
    let _broker = BrokerGuard;
    ensure(
        argus_service::handle_close::configure(&sandbox.root.join("journal")),
        "fixture journal unavailable",
    )?;
    let mut results = Vec::new();
    results.extend(rules::run(&sandbox)?);
    {
        let mut a = sandbox.target(false)?;
        let mut b = sandbox.target(true)?;
        for key in ["target", "unnamed", "semaphore", "mutex", "timer", "file_a"] {
            let request = request(&mut a, key)?;
            let ticket = prepared(request)?;
            ensure(valid(&mut a, key)?, "prepare closed source")?;
            status(argus_service::handle_close::commit(ticket), Status::Closed)?;
            ensure(!valid(&mut a, key)?, "source still valid")?;
            ensure(
                valid(&mut b, key)?
                    && valid(&mut a, "other")?
                    && valid(&mut a, "prefix")?
                    && valid(&mut a, "file_b")?,
                "scope escaped",
            )?;
            status(argus_service::handle_close::commit(ticket), Status::Expired)?;
            results.push(format!(
                "{key}: closed once; other program/object/reference intact"
            ));
        }
    }
    {
        let mut a = sandbox.target(false)?;
        let request = request(&mut a, "target")?;
        let mut wrong = request.clone();
        wrong.name.push_str(".not-this-object");
        status(argus_service::handle_close::prepare(wrong), Status::Changed)?;
        let mut wrong = request.clone();
        wrong.process.create_time.0 += 1;
        status(argus_service::handle_close::prepare(wrong), Status::Gone)?;
        let mut wrong = request.clone();
        wrong.access ^= 1;
        status(argus_service::handle_close::prepare(wrong), Status::Changed)?;
        ensure(valid(&mut a, "target")?, "rejected scope closed source")?;
        let ticket = prepared(request.clone())?;
        argus_service::handle_close::cancel(ticket);
        status(argus_service::handle_close::commit(ticket), Status::Expired)?;
        ensure(valid(&mut a, "target")?, "cancel closed source")?;
        let ticket = prepared(request.clone())?;
        let replaced = a.request(&json!({"op":"reopen","sameObject":false}))?;
        ensure(
            replaced["reused"] == true,
            "fixture did not reuse numeric slot",
        )?;
        status(argus_service::handle_close::commit(ticket), Status::Changed)?;
        ensure(valid(&mut a, "target")?, "reused source incorrectly closed")?;
        results.push("wrong name/birth/access rejected; cancel/replay rejected; reused numeric slot rejected".into());
    }
    {
        let mut a = sandbox.target(false)?;
        let request = request(&mut a, "file_a")?;
        let ticket = prepared(request)?;
        ensure(
            a.request(&json!({"op":"reopenFile"}))?["reused"] == true,
            "file slot not reused",
        )?;
        status(argus_service::handle_close::commit(ticket), Status::Changed)?;
        ensure(
            valid(&mut a, "file_a")?,
            "different file object incorrectly closed",
        )?;
        results.push(
            "same file path/access/type and numeric value, different FILE_OBJECT: rejected".into(),
        );
    }
    for mode in ["before", "after", "timeout"] {
        let mut a = sandbox.target(false)?;
        let request = request(&mut a, "target")?;
        // Environment mutation is confined to this single-threaded test driver;
        // background broker/reader threads never read or modify this variable.
        unsafe {
            std::env::set_var("ARGUS_CLOSE_FIXTURE_FAULT", mode);
        }
        let ticket = prepared(request.clone())?;
        unsafe {
            std::env::remove_var("ARGUS_CLOSE_FIXTURE_FAULT");
        }
        status(argus_service::handle_close::commit(ticket), Status::Unknown)?;
        ensure(
            valid(&mut a, "target")? == (mode != "after"),
            "fault did not bracket submission",
        )?;
        status(
            argus_service::handle_close::prepare(request.clone()),
            Status::Unknown,
        )?;
        ensure(
            argus_service::handle_close::shutdown(),
            "broker still running",
        )?;
        ensure(
            argus_service::handle_close::configure(&sandbox.root.join("journal")),
            "journal reload failed",
        )?;
        status(
            argus_service::handle_close::prepare(request),
            Status::Unknown,
        )?;
        results.push(format!(
            "lost reply {mode} submission: Unknown; blind retry blocked"
        ));
    }
    {
        let mut a = sandbox.target(false)?;
        let ticket = prepared(request(&mut a, "target")?)?;
        std::thread::sleep(std::time::Duration::from_secs(31));
        status(argus_service::handle_close::commit(ticket), Status::Expired)?;
        ensure(valid(&mut a, "target")?, "expired lease closed source")?;
        results.push("expired confirmation: no submission".into());
    }
    let counts = owned::process_counts();
    ensure(
        argus_service::handle_close::shutdown(),
        "fixture broker cleanup failed",
    )?;
    ensure(
        counts.0 == counts.1 && counts.2 == 0,
        "owned targets not reaped",
    )?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"ordinaryUser":true,"results":results,"spawned":counts.0,"reaped":counts.1,"cleanupErrors":counts.2})
        )?
    );
    Ok(())
}
pub fn main() {
    let result = if std::env::args().nth(1).as_deref() == Some("--argus-handle-close")
        && std::env::var("ARGUS_CLOSE_FIXTURE_FAULT").is_ok()
    {
        fault_helper(&std::env::var("ARGUS_CLOSE_FIXTURE_FAULT").unwrap())
    } else if let Some(code) = argus_service::run_mode() {
        std::process::exit(code)
    } else if std::env::args().nth(1).as_deref() == Some("--fixture-target") {
        target::run()
    } else if std::env::args().len() == 1 {
        run()
    } else {
        Err("only owned fixture modes are accepted".into())
    };
    if let Err(error) = result {
        eprintln!("close fixture failed: {error}");
        std::process::exit(1);
    }
}
