//! Deterministic cooperative scenarios; never accept or enumerate external targets.

use super::model::{ActorInit, Fault, Journal, Outcome, State, Ticket, completion};
use super::native::{self, Identity, Object};
use super::owned::{ChildProcess, Sandbox};
use super::{Result, ensure, target};
use serde_json::{Value, json};
use std::time::Duration;

fn snapshot(child: &mut ChildProcess) -> Result<Value> {
    child.request(&json!({"op":"snapshot"}))
}

fn current(child: &ChildProcess, slot: u64) -> Result<Object> {
    native::object(native::duplicate(child.raw(), slot)?.0)
}

fn prepare(child: &ChildProcess, source: u64) -> Result<Ticket> {
    Ticket::prepare(
        native::process_capability(child.raw())?,
        child.identity.clone(),
        source,
        current(child, source)?,
    )
    .map_err(|outcome| format!("preparation rejected: {outcome:?}").into())
}

fn expect_rejection(
    child: &ChildProcess,
    identity: Identity,
    source: u64,
    selected: Object,
    expected: Outcome,
) -> Result<()> {
    match Ticket::prepare(
        native::process_capability(child.raw())?,
        identity,
        source,
        selected,
    ) {
        Err(actual) => ensure(actual == expected, "wrong rejection classification"),
        Ok(_) => Err("out-of-scope fixture ticket was accepted".into()),
    }
}

fn check_slots(child: &mut ChildProcess, target_valid: bool) -> Result<()> {
    let state = snapshot(child)?;
    ensure(
        target::slot(&state, "target")?.valid == target_valid,
        "unexpected target handle state",
    )?;
    for key in [
        "other",
        "prefix",
        "unnamed",
        "semaphore",
        "file_a",
        "file_b",
    ] {
        ensure(
            target::slot(&state, key)?.valid,
            "an unrelated fixture handle was changed",
        )?;
    }
    Ok(())
}

fn identity_case(sandbox: &Sandbox) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let state = snapshot(&mut target)?;
    let selected = target::slot(&state, "target")?.value;
    let a = native::duplicate(target.raw(), selected)?;
    let b = native::duplicate(target.raw(), selected)?;
    let unrelated = native::duplicate(target.raw(), target::slot(&state, "other")?.value)?;
    let different_type = native::duplicate(target.raw(), target::slot(&state, "semaphore")?.value)?;
    ensure(
        native::same(a.0, b.0),
        "copies of the same object were not equal",
    )?;
    ensure(
        !native::same(a.0, unrelated.0),
        "different fixture objects compared equal",
    )?;
    ensure(
        !native::same(a.0, different_type.0),
        "different object types compared equal",
    )?;
    let anonymous = target::slot(&state, "unnamed")?.value;
    ensure(
        current(&target, anonymous)?.name.is_empty(),
        "fixture unnamed object acquired a name",
    )?;
    let mut unnamed_ticket = prepare(&target, anonymous)?;
    ensure(
        unnamed_ticket.commit() == Outcome::Closed,
        "live unnamed object could not be closed",
    )?;
    let after = snapshot(&mut target)?;
    ensure(
        !target::slot(&after, "unnamed")?.valid && target::slot(&after, "target")?.valid,
        "unnamed close crossed its fixture scope",
    )?;
    Ok(
        json!({"sameObjectCopies":true,"differentObjectRejected":true,"differentTypeRejected":true,
        "unnamedManualClose":true,"unnamedPersistentIdentityTested":false,"sourceCloseCalls":unnamed_ticket.close_calls}),
    )
}

fn scope_case(sandbox: &Sandbox) -> Result<Value> {
    let mut a = sandbox.target(false)?;
    let mut peer = sandbox.target(false)?;
    let mut b = sandbox.target(true)?;
    ensure(
        a.identity.image == sandbox.a.to_string_lossy()
            && b.identity.image == sandbox.b.to_string_lossy(),
        "owned image paths did not match their exact copies",
    )?;
    ensure(
        std::path::Path::new(&a.identity.image).file_name()
            == std::path::Path::new(&b.identity.image).file_name()
            && a.identity.image != b.identity.image,
        "fixture did not establish equal basenames at distinct paths",
    )?;
    let source = target::slot(&snapshot(&mut a)?, "target")?.value;
    let peer_source = target::slot(&snapshot(&mut peer)?, "target")?.value;
    let b_source = target::slot(&snapshot(&mut b)?, "target")?.value;
    let selected = current(&a, source)?;
    let a_copy = native::duplicate(a.raw(), source)?;
    let b_copy = native::duplicate(b.raw(), b_source)?;
    ensure(
        native::same(a_copy.0, b_copy.0),
        "cross-program fixture did not share the named object",
    )?;
    let mut wrong_image = b.identity.clone();
    wrong_image.image.clone_from(&a.identity.image);
    expect_rejection(
        &b,
        wrong_image,
        b_source,
        selected.clone(),
        Outcome::ImageMismatch,
    )?;
    expect_rejection(
        &peer,
        a.identity.clone(),
        peer_source,
        selected.clone(),
        Outcome::PidMismatch,
    )?;
    let mut wrong_birth = a.identity.clone();
    wrong_birth.birth_ticks = (wrong_birth.birth_ticks.parse::<u64>()? + 1).to_string();
    expect_rejection(
        &a,
        wrong_birth,
        source,
        selected.clone(),
        Outcome::BirthMismatch,
    )?;
    let mut wrong_owner = a.identity.clone();
    wrong_owner.owner.push(0);
    expect_rejection(
        &a,
        wrong_owner,
        source,
        selected.clone(),
        Outcome::OwnerMismatch,
    )?;
    let mut wrong_session = a.identity.clone();
    wrong_session.session = wrong_session.session.wrapping_add(1);
    expect_rejection(
        &a,
        wrong_session,
        source,
        selected.clone(),
        Outcome::SessionMismatch,
    )?;
    let mut wrong_type = selected.clone();
    wrong_type.kind = "Semaphore".into();
    expect_rejection(
        &a,
        a.identity.clone(),
        source,
        wrong_type,
        Outcome::ObjectMismatch,
    )?;
    let mut partial_name = selected.clone();
    partial_name.name = "target".into();
    expect_rejection(
        &a,
        a.identity.clone(),
        source,
        partial_name,
        Outcome::ObjectMismatch,
    )?;
    let prefix = target::slot(&snapshot(&mut a)?, "prefix")?.value;
    expect_rejection(
        &a,
        a.identity.clone(),
        prefix,
        selected,
        Outcome::ObjectMismatch,
    )?;
    check_slots(&mut a, true)?;
    check_slots(&mut peer, true)?;
    check_slots(&mut b, true)?;
    let mut ticket = prepare(&a, source)?;
    ensure(
        ticket.commit() == Outcome::Closed,
        "stable exact target close failed",
    )?;
    ensure(
        ticket.commit() == Outcome::ReplayBlocked && ticket.close_calls == 1,
        "one-use ticket replayed",
    )?;
    check_slots(&mut a, false)?;
    check_slots(&mut peer, true)?;
    check_slots(&mut b, true)?;
    Ok(
        json!({"distinctPathsSameBasename":true,"crossProgramSameKernelObject":true,
        "rejected":["wrong_image","other_instance","wrong_birth_100ns","wrong_owner_selector","wrong_session_selector","wrong_type","name_fragment","name_prefix"],
        "ownerAndSessionNegativeTests":"selector injection only; no other account/session process was launched",
        "targetClosed":true,"sameImagePeerPreserved":true,"otherImagePreserved":true,
        "unrelatedHandlesPreserved":true,"replayBlocked":true,"sourceCloseCalls":ticket.close_calls}),
    )
}

fn file_case(sandbox: &Sandbox) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let before = snapshot(&mut target)?;
    let a = target::slot(&before, "file_a")?.value;
    let b = target::slot(&before, "file_b")?.value;
    let a_copy = native::duplicate(target.raw(), a)?;
    let b_copy = native::duplicate(target.raw(), b)?;
    ensure(
        native::object(a_copy.0)? == native::object(b_copy.0)?,
        "independent file opens did not have equal displayed metadata",
    )?;
    ensure(
        !native::same(a_copy.0, b_copy.0),
        "independent opens of one file compared as one File object",
    )?;
    let mut ticket = prepare(&target, a)?;
    ensure(
        ticket.commit() == Outcome::Closed,
        "idle fixture File close failed",
    )?;
    let after = snapshot(&mut target)?;
    ensure(
        !target::slot(&after, "file_a")?.valid && target::slot(&after, "file_b")?.valid,
        "File close affected another independent open",
    )?;
    Ok(
        json!({"sameTypeAndName":true,"differentKernelObjects":true,"selectedOpenClosed":true,
        "otherOpenPreserved":true,"sourceCloseCalls":ticket.close_calls}),
    )
}

fn reuse_case(sandbox: &Sandbox) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let mut attempts = 0u64;
    let mut close_calls = 0;
    for _ in 0..32 {
        let source = target::slot(&snapshot(&mut target)?, "target")?.value;
        let mut ticket = prepare(&target, source)?;
        let reopened = target.request(&json!({"op":"reopen","sameObject":false}))?;
        ensure(
            reopened["reused"] == true,
            "bounded fixture allocation did not observe numeric handle reuse",
        )?;
        attempts += reopened["attempts"]
            .as_u64()
            .ok_or("missing allocation count")?;
        ensure(
            attempts <= 32768,
            "fixture reuse run exceeded allocation budget",
        )?;
        ensure(
            ticket.commit() == Outcome::IdentityChanged,
            "a reused handle passed object identity validation",
        )?;
        close_calls += ticket.close_calls;
        check_slots(&mut target, true)?;
    }
    ensure(
        close_calls == 0,
        "reused replacement was passed to native close",
    )?;
    Ok(
        json!({"deterministicReuses":32,"identityRejections":32,"allocationAttempts":attempts,
        "replacementsPreserved":true,"sourceCloseCalls":close_calls,"atomicSafetyProved":false}),
    )
}

fn aba_case(sandbox: &Sandbox) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let source = target::slot(&snapshot(&mut target)?, "target")?.value;
    let ticket = prepare(&target, source)?;
    let reopened = target.request(&json!({"op":"reopen","sameObject":true}))?;
    ensure(
        reopened["reused"] == true,
        "same-object handle number was not recycled within budget",
    )?;
    let current = ticket
        .check()
        .map_err(|outcome| format!("same-object ABA was classified as {outcome:?}"))?;
    ensure(
        native::same(ticket.witness.0, current.0),
        "reopened named event no longer matched held object",
    )?;
    check_slots(&mut target, true)?;
    Ok(
        json!({"classification":"limitation_observed","sameNumericValue":true,"sameKernelObject":true,
        "newReferenceGenerationDetected":false,"sourceCloseCalls":ticket.close_calls,
        "note":"No close is submitted: object equality cannot identify a handle reference generation."}),
    )
}

fn final_gap_case(sandbox: &Sandbox) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let source = target::slot(&snapshot(&mut target)?, "target")?.value;
    let ticket = prepare(&target, source)?;
    let checked = ticket
        .check()
        .map_err(|outcome| format!("initial recheck: {outcome:?}"))?;
    let reopened = target.request(&json!({"op":"reopen","sameObject":false}))?;
    ensure(
        reopened["reused"] == true,
        "post-check slot was not recycled within budget",
    )?;
    let now = native::duplicate(target.raw(), source)?;
    ensure(
        !native::same(checked.0, now.0),
        "post-check target did not change",
    )?;
    check_slots(&mut target, true)?;
    Ok(
        json!({"classification":"limitation_observed","successfulCheckCanBecomeStale":true,
        "sourceCloseCalls":ticket.close_calls,"unsafeCloseDeliberatelyNotPerformed":true}),
    )
}

fn duplicate_case(sandbox: &Sandbox) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let state = target.request(&json!({"op":"alias"}))?;
    let selected = current(&target, target::slot(&state, "target")?.value)?;
    let mut matches = 0;
    for slot in target::slots(&state)? {
        if current(&target, slot.value)? == selected {
            matches += 1;
        }
    }
    ensure(
        matches == 2,
        "fixture did not expose two references to the selected object",
    )?;
    check_slots(&mut target, true)?;
    ensure(
        target::slot(&snapshot(&mut target)?, "alias")?.valid,
        "duplicate fixture reference was changed",
    )?;
    Ok(
        json!({"registeredMatchingReferences":matches,"uniqueSelectionPermitted":matches == 1,
        "sourceCloseCalls":0,"coverage":"cooperative registered slots, not a production handle-table enumerator"}),
    )
}

fn expired_case(sandbox: &Sandbox) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let source = target::slot(&snapshot(&mut target)?, "target")?.value;
    let mut ticket = prepare(&target, source)?;
    ticket.expire();
    ensure(
        ticket.commit() == Outcome::Expired && ticket.close_calls == 0,
        "expired ticket executed",
    )?;
    check_slots(&mut target, true)?;
    Ok(json!({"expiredTicketBlocked":true,"sourceCloseCalls":ticket.close_calls}))
}

fn actor_case(sandbox: &Sandbox, fault: Fault, label: &str) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let source = target::slot(&snapshot(&mut target)?, "target")?.value;
    let capability = native::process_capability(target.raw())?;
    let mut actor = ChildProcess::spawn(&std::env::current_exe()?, "--fixture-actor")?;
    let process = native::transfer_process(capability.0, actor.raw())?;
    actor.send(&ActorInit {
        request_id: label.into(),
        process,
        expected: target.identity.clone(),
        source,
        selected: current(&target, source)?,
        fault,
    })?;
    let ready = actor.receive()?;
    ensure(
        ready["ready"] == true && ready["requestId"] == label,
        "actor did not prepare the matching request",
    )?;
    let path = sandbox.root.join(format!("{label}.jsonl"));
    let mut journal = Journal::load(&path)?;
    ensure(
        journal.begin(label, &target.identity)? == Ok(()),
        "journal refused first owned operation",
    )?;
    actor.send(&json!({"commit":true}))?;
    let reply = actor.receive_timeout(if matches!(fault, Fault::DelayAfterClose) {
        Duration::from_millis(250)
    } else {
        Duration::from_secs(5)
    });
    let state = match reply {
        Ok(reply) => completion(label, reply),
        Err(_) => State::Unknown,
    };
    let expected = if matches!(fault, Fault::None) {
        State::Closed
    } else {
        State::Unknown
    };
    ensure(state == expected, "transport uncertainty was misclassified")?;
    journal.finish(label, state)?;
    // In the timeout scenario this kills only our actor, never its target.
    drop(actor);
    let target_valid = matches!(fault, Fault::ExitBeforeClose);
    check_slots(&mut target, target_valid)?;
    let mut recovered = Journal::load(&path)?;
    ensure(
        recovered.state(label) == Some(expected),
        "restart changed the terminal result",
    )?;
    ensure(
        recovered.begin(label, &target.identity)? == Err(Outcome::ReplayBlocked),
        "restart replayed an old request",
    )?;
    if state == State::Unknown {
        ensure(
            recovered.begin("different-request-same-instance", &target.identity)?
                == Err(Outcome::UnknownTargetBlocked),
            "a fresh request ID escaped the unknown-instance barrier",
        )?;
    }
    ensure(
        recovered.submissions == 0,
        "blocked replay started a new native actor",
    )?;
    Ok(
        json!({"fault":fault,"coordinatorOutcome":state,"targetOracleHandleValid":target_valid,
        "initialSubmissions":journal.submissions,"restartSubmissions":recovered.submissions,
        "replayBlocked":true,"oracleDoesNotRewriteOutcome":true}),
    )
}

fn interrupted_case(sandbox: &Sandbox) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let path = sandbox.root.join("interrupted.jsonl");
    let mut journal = Journal::load(&path)?;
    ensure(
        journal.begin("interrupted", &target.identity)? == Ok(()),
        "could not record started intent",
    )?;
    drop(journal);
    let mut recovered = Journal::load(&path)?;
    ensure(
        recovered.state("interrupted") == Some(State::Unknown),
        "unfinished intent was treated as not submitted",
    )?;
    ensure(
        recovered.begin("new-id", &target.identity)? == Err(Outcome::UnknownTargetBlocked),
        "unfinished intent was replayed",
    )?;
    check_slots(&mut target, true)?;
    Ok(
        json!({"unfinishedIntentRecoveredAs":"unknown","sourceCloseCalls":0,"replayBlocked":true,
        "faultInjection":"coordinator restart from a real started record; no native call submitted"}),
    )
}

fn cancelled_case(sandbox: &Sandbox) -> Result<Value> {
    let mut target = sandbox.target(false)?;
    let source = target::slot(&snapshot(&mut target)?, "target")?.value;
    let capability = native::process_capability(target.raw())?;
    let mut actor = ChildProcess::spawn(&std::env::current_exe()?, "--fixture-actor")?;
    let process = native::transfer_process(capability.0, actor.raw())?;
    actor.send(&ActorInit {
        request_id: "cancelled".into(),
        process,
        expected: target.identity.clone(),
        source,
        selected: current(&target, source)?,
        fault: Fault::None,
    })?;
    ensure(
        actor.receive()?["ready"] == true,
        "cancel actor failed to prepare",
    )?;
    actor.shutdown()?;
    check_slots(&mut target, true)?;
    Ok(
        json!({"classification":"definitely_not_submitted","commitWritten":false,"targetPreserved":true}),
    )
}

fn add(cases: &mut Vec<Value>, name: &str, action: impl FnOnce() -> Result<Value>) {
    match action() {
        Ok(details) => cases.push(json!({"case":name,"passed":true,"details":details})),
        Err(error) => cases.push(json!({"case":name,"passed":false,"error":error.to_string()})),
    }
}

pub fn run(parent: Identity) -> Result<()> {
    let sandbox = Sandbox::new()?;
    let root = sandbox.root.clone();
    let mut cases = Vec::new();
    add(&mut cases, "object_identity", || identity_case(&sandbox));
    add(&mut cases, "exact_program_and_object_scope", || {
        scope_case(&sandbox)
    });
    add(&mut cases, "same_file_name_different_objects", || {
        file_case(&sandbox)
    });
    add(&mut cases, "different_object_numeric_reuse", || {
        reuse_case(&sandbox)
    });
    add(&mut cases, "same_object_reference_aba", || {
        aba_case(&sandbox)
    });
    add(&mut cases, "change_after_successful_recheck", || {
        final_gap_case(&sandbox)
    });
    add(&mut cases, "duplicate_reference_ambiguity", || {
        duplicate_case(&sandbox)
    });
    add(&mut cases, "expired_ticket", || expired_case(&sandbox));
    add(&mut cases, "acknowledged_close", || {
        actor_case(&sandbox, Fault::None, "acknowledged")
    });
    add(&mut cases, "lost_reply_before_close", || {
        actor_case(&sandbox, Fault::ExitBeforeClose, "lost-before")
    });
    add(&mut cases, "lost_reply_after_close", || {
        actor_case(&sandbox, Fault::ExitAfterClose, "lost-after")
    });
    add(&mut cases, "timeout_after_close", || {
        actor_case(&sandbox, Fault::DelayAfterClose, "timeout-after")
    });
    add(&mut cases, "restart_with_unfinished_intent", || {
        interrupted_case(&sandbox)
    });
    add(&mut cases, "cancel_before_commit", || {
        cancelled_case(&sandbox)
    });
    drop(sandbox);
    let cleaned = !root.exists();
    let (spawned, reaped, cleanup_errors) = super::owned::process_counts();
    let passed = cases.iter().filter(|case| case["passed"] == true).count();
    let count = cases.len();
    super::owned::reply(
        json!({"fixture":"handle-close-phase-a","schema":1,"elevated":parent.elevated,
        "architecture":std::env::consts::ARCH,"ownedTemporaryProcessesOnly":true,
        "externalPidArguments":false,"uiOrServiceConnected":false,"sandboxRemoved":cleaned,
        "ownedProcessesSpawned":spawned,"ownedProcessesReaped":reaped,"cleanupErrors":cleanup_errors,
        "passed":passed,"total":count,"cases":cases,
        "limitations":["test-only prototype, not production actions or a production path matcher",
            "no atomic compare-and-close guarantee","no cross-account/session live test",
            "cooperative registered slots, not full process-handle enumeration",
            "faults are deliberately injected into fixture actors, not observed service failures"]}),
    )?;
    ensure(
        passed == count && cleaned && spawned == reaped && cleanup_errors == 0,
        "one or more fixture cases or cleanup checks failed",
    )
}
