//! Integration against owned copies only; never accepts external target paths.
use super::{Result, ensure, owned, request, valid};
use argus_core::handle_rules::{Candidate, Edit, Rule, State};
use argus_service::handle_rules::Runner;
use serde_json::json;
fn put(runner: &Runner, rule: Rule) -> Result<()> {
    let report = runner.edit(runner.report().revision, Edit::Put(rule));
    ensure(report.error.is_none(), "rule save failed")
}
fn candidate(child: &owned::ChildProcess) -> Result<Candidate> {
    Ok(Candidate {
        name: "Contoso.HandleFixture.exe".into(),
        pid: child.identity.pid,
        create_time: argus_core::NtBirthTicks(child.identity.birth_ticks.parse()?).to_birth_ms(),
        image: child.identity.image.clone(),
    })
}
fn rule(child: &mut owned::ChildProcess, key: &str, id: &str) -> Result<Rule> {
    let request = request(child, key)?;
    Ok(Rule {
        id: id.into(),
        image: child.identity.image.clone(),
        object_type: request.object_type,
        name: request.name,
        enabled: false,
    })
}
pub(super) fn run(sandbox: &owned::Sandbox) -> Result<Vec<String>> {
    let directory = sandbox.root.join("journal");
    let mut results = Vec::new();
    {
        let runner = Runner::open(&directory);
        let mut a = sandbox.target(false)?;
        let mut policy = rule(&mut a, "target", "write-failure")?;
        policy.enabled = true;
        put(&runner, policy)?;
        let pending = directory.join("handle-close-rules.pending");
        std::fs::write(&pending, b"fixture interruption")?;
        runner.poll(vec![candidate(&a)?]);
        ensure(
            runner.report().error == Some(State::Unavailable) && valid(&mut a, "target")?,
            "failed pre-commit write still submitted",
        )?;
        drop(runner);
        ensure(
            Runner::open(&directory).report().error.is_some(),
            "replayed unfinished storage",
        )?;
        std::fs::remove_file(pending)?;
        let runner = Runner::open(&directory);
        ensure(
            runner
                .edit(1, Edit::Delete("write-failure".into()))
                .error
                .is_none(),
            "previous revision was not preserved",
        )?;
        results.push(
            "auto: failed pre-commit intent write cancelled ticket; no close or staged replay"
                .into(),
        );
    }
    for (key, op, expected) in [
        (
            "target",
            json!({"op":"alias"}),
            argus_core::handle_close::Status::Ambiguous,
        ),
        (
            "target",
            json!({"op":"reopen","sameObject":false}),
            argus_core::handle_close::Status::Gone,
        ),
        (
            "file_unique",
            json!({"op":"reopenFile","unique":true}),
            argus_core::handle_close::Status::Changed,
        ),
    ] {
        let mut a = sandbox.target(false)?;
        let mut policy = rule(&mut a, key, "race")?;
        policy.enabled = true;
        let source = request(&mut a, key)?;
        let ticket = match argus_service::handle_close::prepare_rule(source.process, policy) {
            argus_core::handle_close::Report::Prepared { ticket, .. } => ticket,
            other => {
                return Err(
                    format!("automatic recheck for {key} / {op} not prepared: {other:?}").into(),
                );
            }
        };
        let reply = a.request(&op)?;
        if op["op"] != "alias" {
            ensure(reply["reused"] == true, "test did not force numeric reuse")?;
        }
        super::status(argus_service::handle_close::commit(ticket), expected)?;
        ensure(
            valid(&mut a, key)? && valid(&mut a, "other")?,
            "automatic recheck closed a replacement",
        )?;
        if op["op"] == "alias" {
            ensure(valid(&mut a, "alias")?, "second reference closed")?;
        }
        results.push(format!(
            "auto: {} between prepare and commit: {expected:?}, both references safe",
            op["op"]
        ));
    }
    {
        let mut a = sandbox.target(false)?;
        let mut policy = rule(&mut a, "target", "manual-unknown")?;
        policy.enabled = true;
        let original = request(&mut a, "target")?;
        unsafe {
            std::env::set_var("ARGUS_CLOSE_FIXTURE_FAULT", "before");
        }
        let ticket = super::prepared(original.clone());
        unsafe {
            std::env::remove_var("ARGUS_CLOSE_FIXTURE_FAULT");
        }
        super::status(
            argus_service::handle_close::commit(ticket?),
            argus_core::handle_close::Status::Unknown,
        )?;
        a.request(&json!({"op":"replaceTarget"}))?;
        ensure(
            request(&mut a, "target")?.value != original.value,
            "source did not change",
        )?;
        ensure(
            argus_service::handle_close::shutdown(),
            "journal still busy",
        )?;
        let runner = Runner::open(&directory);
        put(&runner, policy)?;
        let mut other = rule(&mut a, "other", "unrelated")?;
        other.enabled = true;
        put(&runner, other)?;
        runner.poll(vec![candidate(&a)?]);
        ensure(
            valid(&mut a, "target")?
                && !valid(&mut a, "other")?
                && runner.report().executions["manual-unknown"].state == State::Unknown,
            "manual Unknown did not isolate the exact automatic selector",
        )?;
        for rule in runner.report().rules {
            ensure(
                runner
                    .edit(runner.report().revision, Edit::Delete(rule.id))
                    .error
                    .is_none(),
                "cleanup edit failed",
            )?;
        }
        results.push("manual Unknown: automatic rule blocked after value change and journal reload; independent rule still executes".into());
    }
    {
        let runner = Runner::open(&directory);
        let mut a = sandbox.target(false)?;
        let mut b = sandbox.target(true)?;
        let mut first = rule(&mut a, "target", "one")?;
        let mut second = rule(&mut a, "other", "two")?;
        put(&runner, first.clone())?;
        put(&runner, second.clone())?;
        runner.poll(vec![candidate(&a)?, candidate(&b)?]);
        ensure(
            valid(&mut a, "target")? && valid(&mut a, "other")?,
            "disabled rule acted",
        )?;
        first.enabled = true;
        second.enabled = true;
        put(&runner, first.clone())?;
        put(&runner, second)?;
        runner.poll(vec![candidate(&a)?, candidate(&b)?]);
        ensure(
            !valid(&mut a, "target")? && !valid(&mut a, "other")?,
            "independent enabled rules did not close",
        )?;
        ensure(
            valid(&mut a, "prefix")? && valid(&mut b, "target")? && valid(&mut b, "other")?,
            "automatic scope escaped",
        )?;
        ensure(
            runner.report().executions["one"].closed == 1
                && runner.report().executions["two"].closed == 1,
            "independent statistics lost",
        )?;
        let mut file = rule(&mut a, "file_a", "file")?;
        file.enabled = true;
        put(&runner, file)?;
        runner.poll(vec![candidate(&a)?]);
        ensure(
            runner.report().executions["file"].state == State::Ambiguous,
            "duplicate file opens were not rejected",
        )?;
        ensure(
            valid(&mut a, "file_a")? && valid(&mut a, "file_b")?,
            "ambiguous files closed",
        )?;
        let mut unique_file = rule(&mut a, "file_unique", "unique-file")?;
        unique_file.enabled = true;
        put(&runner, unique_file)?;
        runner.poll(vec![candidate(&a)?, candidate(&b)?]);
        ensure(
            !valid(&mut a, "file_unique")?
                && valid(&mut b, "file_unique")?
                && valid(&mut a, "file_a")?
                && valid(&mut a, "file_b")?,
            "unique file rule escaped its scope",
        )?;
        let mut late = first;
        late.id = "late".into();
        late.name = late
            .name
            .strip_suffix(".target")
            .ok_or("fixture name suffix")?
            .to_owned()
            + ".late";
        put(&runner, late)?;
        for _ in 0..2 {
            runner.poll(vec![candidate(&a)?]);
        }
        ensure(
            runner.report().executions["late"].state == State::ObjectMissing,
            "missing object not reported",
        )?;
        a.request(&json!({"op":"appear"}))?;
        for _ in 0..2 {
            runner.poll(vec![candidate(&a)?]);
        }
        ensure(
            !valid(&mut a, "late")?,
            "object appearing later was not closed",
        )?;
        let old = runner.report().revision;
        ensure(
            runner.edit(old - 1, Edit::Delete("one".into())).error == Some(State::Conflict),
            "stale edit overwrote config",
        )?;
        results.push("auto: two independent rules close; other full path, prefix and ambiguous opens untouched; delayed object closes; stale edit refused".into());
    }
    {
        let runner = Runner::open(&directory);
        ensure(
            runner.report().rules.len() == 5 && runner.report().executions["late"].closed == 1,
            "rules/results did not persist",
        )?;
        for rule in runner.report().rules {
            ensure(
                runner
                    .edit(runner.report().revision, Edit::Delete(rule.id))
                    .error
                    .is_none(),
                "delete failed",
            )?;
        }
        let mut b = sandbox.target(true)?;
        let mut mismatch = rule(&mut b, "target", "forged")?;
        mismatch.image = sandbox.a.to_string_lossy().into_owned();
        mismatch.enabled = true;
        put(&runner, mismatch)?;
        let mut forged = candidate(&b)?;
        forged.image = sandbox.a.to_string_lossy().into_owned();
        runner.poll(vec![forged]);
        ensure(
            valid(&mut b, "target")?,
            "cached/forged path reached wrong program",
        )?;
        results.push("auto: persistence/reload/delete; actual process image revalidated against forged cached path".into());
    }
    for mode in ["before", "after"] {
        let runner = Runner::open(&directory);
        let mut a = sandbox.target(false)?;
        for rule in runner.report().rules {
            runner.edit(runner.report().revision, Edit::Delete(rule.id));
        }
        let mut policy = rule(&mut a, "target", mode)?;
        policy.enabled = true;
        put(&runner, policy.clone())?;
        unsafe {
            std::env::set_var("ARGUS_CLOSE_FIXTURE_FAULT", mode);
        }
        runner.poll(vec![candidate(&a)?]);
        unsafe {
            std::env::remove_var("ARGUS_CLOSE_FIXTURE_FAULT");
        }
        ensure(
            runner.report().executions[mode].state == State::Unknown,
            "auto lost reply not Unknown",
        )?;
        ensure(
            valid(&mut a, "target")? == (mode == "before"),
            "fault did not bracket close",
        )?;
        // A lost post-submit reply can leave no readable original slot.
        // Preserve its number from the intent instead of skipping that check.
        let old = runner.report().executions[mode]
            .last_value
            .ok_or("missing original source value")?;
        a.request(&json!({"op":"replaceTarget"}))?;
        let new = request(&mut a, "target")?;
        ensure(
            new.value != old && new.name == policy.name && new.object_type == policy.object_type,
            "fixture did not preserve the selector at a different value",
        )?;
        ensure(
            runner
                .edit(runner.report().revision, Edit::Delete(policy.id))
                .error
                .is_none(),
            "unknown rule delete failed",
        )?;
        policy = rule(&mut a, "target", &format!("new-{mode}"))?;
        policy.enabled = true;
        put(&runner, policy.clone())?;
        drop(runner);
        let runner = Runner::open(&directory);
        runner.poll(vec![candidate(&a)?]);
        let actual = a.request(&json!({"op":"namedSnapshot"}))?;
        ensure(
            super::target::slot(&actual, "target")?.value == new.value
                && actual["objects"]["target"]["name"] == new.name
                && actual["objects"]["target"]["kind"] == new.object_type
                && runner.report().executions[&policy.id].state == State::Unknown,
            "unknown escaped via new ID/value/reload",
        )?;
        results.push(format!("auto: Unknown {mode} submission blocks changed handle value, delete/recreate ID, and store reload"));
    }
    {
        let runner = Runner::open(&directory);
        let mut a = sandbox.target(false)?;
        for rule in runner.report().rules {
            runner.edit(runner.report().revision, Edit::Delete(rule.id));
        }
        for (index, key) in ["target", "other", "prefix", "semaphore"]
            .into_iter()
            .enumerate()
        {
            let mut policy = rule(&mut a, key, &format!("fair-{index}"))?;
            policy.enabled = true;
            put(&runner, policy)?;
        }
        unsafe {
            std::env::set_var("ARGUS_CLOSE_FIXTURE_FAULT", "timeout");
        }
        runner.poll(vec![candidate(&a)?]);
        unsafe {
            std::env::remove_var("ARGUS_CLOSE_FIXTURE_FAULT");
        }
        runner.poll(vec![candidate(&a)?]);
        ensure(
            !valid(&mut a, "semaphore")?,
            "slow earlier selectors starved fourth rule",
        )?;
        results.push("auto: slow/unknown selectors do not starve later independent rules across bounded passes".into());
    }
    // A real background runner (not just a direct poll) with owned candidates.
    {
        let mut a = sandbox.target(false)?;
        let runner = Runner::open(&directory);
        for rule in runner.report().rules {
            runner.edit(runner.report().revision, Edit::Delete(rule.id));
        }
        let mut policy = rule(&mut a, "target", "background")?;
        policy.enabled = true;
        put(&runner, policy)?;
        drop(runner);
        let mut c = candidate(&a)?;
        c.image.clear(); // No cached path: basename is only a candidate hint.
        let runner = Runner::spawn(&directory, move || vec![c.clone()]);
        let start = std::time::Instant::now();
        while valid(&mut a, "target")? && start.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        ensure(
            !valid(&mut a, "target")?,
            "background runner did not execute",
        )?;
        drop(runner);
        // Wait for the parked worker to release its exclusive rule-store file.
        let mut reopened = false;
        for _ in 0..100 {
            let check = Runner::open(&directory);
            if check.report().error.is_none() {
                reopened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        ensure(reopened, "background worker did not release rule store")?;
        results.push(format!(
            "auto: background worker actual close in {} ms; isolated owned candidates",
            start.elapsed().as_millis()
        ));
    }
    Ok(results)
}
