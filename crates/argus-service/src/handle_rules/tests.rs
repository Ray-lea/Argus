use super::*;
fn scope(id: &str) -> Rule {
    Rule {
        id: id.into(),
        image: r"C:\Contoso\app.exe".into(),
        object_type: "Event".into(),
        name: r"\BaseNamedObjects\Exact".into(),
        enabled: false,
    }
}
fn directory() -> PathBuf {
    // Parallel tests can observe the same Windows clock tick in this process.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    std::env::temp_dir().join(format!(
        "argus-handle-rule-test-{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}
#[test]
fn disabled_selection_round_trips_without_a_live_target() {
    let dir = directory();
    let rule = Rule {
        image: r"C:\Contoso\Sample App\viewer.exe".into(),
        object_type: "Mutant".into(),
        name: r"\BaseNamedObjects\Contoso.Exact".into(),
        ..scope("selection")
    };
    {
        let store = Runner::open(&dir);
        let saved = store.edit(0, Edit::Put(rule.clone()));
        assert_eq!(saved.error, None);
        assert_eq!(saved.revision, 1);
        assert_eq!(saved.rules, [rule.clone()]);
    }
    let reopened = Runner::open(&dir).report();
    assert_eq!(reopened.error, None);
    assert_eq!(reopened.rules, [rule]);
    assert!(!reopened.rules[0].enabled);
    let execution = &reopened.executions["selection"];
    assert_eq!(execution.state, State::Disabled);
    assert_eq!(execution.closed, 0);
    assert!(execution.last_pid.is_none());
    assert!(execution.outcome.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn independent_crud_persists_without_touching_existing_process_settings() {
    let dir = directory();
    std::fs::create_dir(&dir).unwrap();
    let original = br#"{"rules":[{"id":"old","name":"app.exe","enabled":true,"priority":"high"}]}"#;
    std::fs::write(dir.join("settings.json"), original).unwrap();
    {
        let runner = Runner::open(&dir);
        assert!(runner.edit(0, Edit::Put(scope("a"))).error.is_none());
        assert!(runner.edit(1, Edit::Put(scope("b"))).error.is_none());
        assert_eq!(
            runner.edit(1, Edit::Delete("a".into())).error,
            Some(State::Conflict)
        );
        let mut a = scope("a");
        a.enabled = true;
        assert!(runner.edit(2, Edit::Put(a)).error.is_none());
        assert_eq!(runner.report().rules.len(), 2);
        assert!(runner.edit(3, Edit::Delete("b".into())).error.is_none());
    }
    {
        let runner = Runner::open(&dir);
        assert_eq!(runner.report().rules.len(), 1);
        assert!(runner.report().rules[0].enabled);
    }
    assert_eq!(std::fs::read(dir.join("settings.json")).unwrap(), original);
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn interrupted_scope_intent_and_corrupt_store_fail_closed() {
    let dir = directory();
    {
        let runner = Runner::open(&dir);
        runner.edit(0, Edit::Put(scope("a")));
        let mut state = runner.state.lock().unwrap();
        state.data.blocks.push(Block {
            scope: scope("a"),
            pid: 1234,
            birth: argus_core::ProcessBirthMs(123456),
        });
        state.data.executions.insert(
            "a".into(),
            Execution {
                state: State::Pending,
                ..Default::default()
            },
        );
        assert!(state.save());
    }
    {
        let runner = Runner::open(&dir);
        let state = runner.state.lock().unwrap();
        assert_eq!(state.data.executions["a"].state, State::Unknown);
        let mut renamed = scope("new-id");
        renamed.enabled = true;
        assert!(state.data.blocks[0].scope.same_scope(&renamed));
    }
    std::fs::write(dir.join("handle-close-rules.json"), b"[").unwrap();
    {
        let runner = Runner::open(&dir);
        assert!(runner.report().error.is_some());
        assert!(runner.edit(0, Edit::Put(scope("new"))).error.is_some());
    }
    assert_eq!(
        std::fs::read(dir.join("handle-close-rules.json")).unwrap(),
        b"["
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inconsistent_intent_and_lost_store_never_reset_the_fence() {
    let dir = directory();
    let path = dir.join("handle-close-rules.json");
    let runner = Runner::open(&dir);
    assert!(runner.edit(0, Edit::Put(scope("a"))).error.is_none());
    assert!(Runner::open(&dir).report().error.is_some());
    drop(runner);
    let saved = std::fs::read(&path).unwrap();
    let mut data: Data = serde_json::from_slice(&saved).unwrap();
    for state in [State::Pending, State::Unknown] {
        data.executions.insert(
            "a".into(),
            Execution {
                state,
                last_pid: Some(1234),
                outcome: Some(Status::Unknown),
                ..Default::default()
            },
        );
        std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        assert!(Runner::open(&dir).report().error.is_some());
    }
    std::fs::write(&path, []).unwrap();
    assert!(Runner::open(&dir).report().error.is_some());
    std::fs::remove_file(&path).unwrap();
    assert!(Runner::open(&dir).report().error.is_some());
    assert!(!path.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_publication_keeps_previous_revision_and_blocks_writes() {
    let dir = directory();
    let path = dir.join("handle-close-rules.json");
    let runner = Runner::open(&dir);
    assert!(runner.edit(0, Edit::Put(scope("a"))).error.is_none());
    drop(runner);
    let original = std::fs::read(&path).unwrap();
    let runner = Runner::open(&dir);
    let pending = path.with_extension("pending");
    std::fs::write(&pending, b"unfinished").unwrap();
    assert!(runner.edit(1, Edit::Delete("a".into())).error.is_some());
    assert_eq!(runner.report().revision, 1);
    drop(runner);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(std::fs::read(&pending).unwrap(), b"unfinished");
    assert!(Runner::open(&dir).report().error.is_some());
    std::fs::remove_file(&pending).unwrap();
    assert_eq!(Runner::open(&dir).report().rules, vec![scope("a")]);
    std::fs::remove_dir_all(dir).unwrap();
}
