use super::*;
use std::{
    os::windows::{io::AsHandle, process::CommandExt},
    process::{Child, Command, Stdio},
    sync::Mutex,
};

#[test]
fn failed_standard_launch_never_falls_back_to_inherited_permissions() {
    let result = Standard::spawn(|_| Err(5));
    assert!(matches!(result, Err(5)));
}
#[test]
fn a_pipe_argument_is_not_authority_to_contact_an_arbitrary_server() {
    for (name, pid) in [(r"\\.\pipe\other", 1234), (PREFIX, 0), (PREFIX, 4)] {
        assert!(connect(name, pid).is_err());
    }
}
#[test]
fn local_peer_identity_is_verified_not_just_a_pid_number() {
    use windows::Win32::System::Threading::GetCurrentProcess;
    assert!(argus_core::handle_close::trusted_peer(
        unsafe { GetCurrentProcess() }.0 as usize,
        false
    ));
    assert!(!argus_core::handle_close::trusted_peer(0, false));
}

// All children below are this test executable, held by their own process handles.
static CHILDREN: Mutex<Vec<Child>> = Mutex::new(Vec::new());
struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        for mut child in CHILDREN.lock().unwrap().drain(..) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
fn child(test: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            &format!("handle_close::transport::tests::{test}"),
            "--ignored",
        ])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}
#[test]
#[ignore = "owned sleeping child of the live pipe identity test"]
fn pipe_waiting_fixture() {
    std::thread::sleep(Duration::from_secs(15));
}

#[test]
#[ignore = "owned connector of the live pipe identity test"]
fn pipe_connecting_fixture() {
    let name = std::env::var("ARGUS_PIPE_IDENTITY_FIXTURE").unwrap();
    let parent = std::env::var("ARGUS_PIPE_IDENTITY_PARENT")
        .unwrap()
        .parse()
        .unwrap();
    let mut pipe = connect(&name, parent).unwrap();
    let mut byte = [0];
    // An authenticated executable with the wrong PID must receive no gate or request.
    assert!(pipe.read_exact(&mut byte).is_err());
}

fn unexpected_client(name: &str) -> Result<OwnedHandle, u32> {
    let waiting = child("pipe_waiting_fixture").spawn().map_err(io)?;
    let process = waiting.as_handle().try_clone_to_owned().map_err(io)?;
    CHILDREN.lock().unwrap().push(waiting);
    let connector = child("pipe_connecting_fixture")
        .env("ARGUS_PIPE_IDENTITY_FIXTURE", name)
        .env("ARGUS_PIPE_IDENTITY_PARENT", std::process::id().to_string())
        .spawn()
        .map_err(io)?;
    CHILDREN.lock().unwrap().push(connector);
    Ok(process)
}
#[test]
#[ignore = "ordinary-user live named-pipe check; creates only owned hidden children"]
fn a_same_image_but_wrong_client_pid_never_receives_the_gate() {
    assert!(argus_core::handle_close::standard_user());
    let _cleanup = Cleanup;
    let result = Standard::spawn(unexpected_client);
    assert!(matches!(result, Err(5)));
    let mut children = CHILDREN.lock().unwrap();
    let connector = &mut children[1];
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(status) = connector.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}
