//! Temporary executable copies and job-contained child ownership, with bounded I/O.

use super::{Result, ensure, native};
use serde::Serialize;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

pub const LIMIT: Duration = Duration::from_secs(5);

static SPAWNED: AtomicUsize = AtomicUsize::new(0);
static REAPED: AtomicUsize = AtomicUsize::new(0);
static CLEANUP_ERRORS: AtomicUsize = AtomicUsize::new(0);

pub fn process_counts() -> (usize, usize, usize) {
    (
        SPAWNED.load(Ordering::Relaxed),
        REAPED.load(Ordering::Relaxed),
        CLEANUP_ERRORS.load(Ordering::Relaxed),
    )
}

fn reap(child: &mut Child) {
    let _ = child.kill();
    if child.wait().is_ok() {
        REAPED.fetch_add(1, Ordering::Relaxed);
    } else {
        CLEANUP_ERRORS.fetch_add(1, Ordering::Relaxed);
    }
}

pub struct Sandbox {
    pub root: PathBuf,
    pub a: PathBuf,
    pub b: PathBuf,
    pub namespace: String,
}

impl Sandbox {
    pub fn new() -> Result<Self> {
        let nonce = format!(
            "{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        );
        let root = std::env::temp_dir().join(format!("argus-handle-fixture-{nonce}"));
        std::fs::create_dir(&root)?;
        // Establish cleanup ownership before doing any further fallible work.
        let mut sandbox = Self {
            a: root.join("a/Contoso.HandleFixture.exe"),
            b: root.join("b/Contoso.HandleFixture.exe"),
            root,
            namespace: format!("Local\\Argus.HandleFixture.{nonce}"),
        };
        for path in [&sandbox.a, &sandbox.b] {
            std::fs::create_dir(path.parent().ok_or("missing sandbox parent")?)?;
            std::fs::copy(std::env::current_exe()?, path)?;
        }
        // QueryFullProcessImageNameW uses a DOS path, not canonicalize's extended prefix.
        sandbox.a = absolute_dos(&sandbox.a)?;
        sandbox.b = absolute_dos(&sandbox.b)?;
        Ok(sandbox)
    }

    pub fn target(&self, program_b: bool) -> Result<ChildProcess> {
        let mut child = ChildProcess::spawn(
            if program_b { &self.b } else { &self.a },
            "--fixture-target",
        )?;
        child.send(&serde_json::json!({"namespace":self.namespace}))?;
        let hello = child.receive()?;
        ensure(
            hello["ready"] == true && hello["elevated"] == false,
            "invalid or elevated target handshake",
        )?;
        Ok(child)
    }
}

fn absolute_dos(path: &Path) -> Result<PathBuf> {
    let canonical = std::fs::canonicalize(path)?;
    let text = canonical.to_str().ok_or("non-Unicode fixture image path")?;
    Ok(dos_path(text))
}

fn dos_path(text: &str) -> PathBuf {
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
}

#[test]
fn canonical_fixture_paths_remain_absolute() {
    for (incoming, expected) in [
        (r"\\?\UNC\server\share\t.exe", r"\\server\share\t.exe"),
        (r"\\?\C:\Temp\t.exe", r"C:\Temp\t.exe"),
        (r"\\server\share\t.exe", r"\\server\share\t.exe"),
    ] {
        let path = dos_path(incoming);
        assert!(path.is_absolute());
        assert_eq!(path, Path::new(expected));
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        // Only our newly created direct child of the temporary directory is removed.
        if self.root.parent() == Some(std::env::temp_dir().as_path())
            && self
                .root
                .file_name()
                .is_some_and(|s| s.to_string_lossy().starts_with("argus-handle-fixture-"))
        {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

pub struct ChildProcess {
    child: Child,
    input: Option<ChildStdin>,
    replies: Receiver<std::result::Result<Value, String>>,
    reader: Option<JoinHandle<()>>,
    _job: native::Owned,
    pub identity: native::Identity,
}

impl ChildProcess {
    pub fn spawn(exe: &Path, role: &str) -> Result<Self> {
        let job = native::Owned(unsafe { CreateJobObjectW(None, None) }?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limits) as u32,
            )
        }?;
        let child = Command::new(exe)
            .arg(role)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        SPAWNED.fetch_add(1, Ordering::Relaxed);
        let raw = HANDLE(child.as_raw_handle());
        // Child code waits for our first line before creating any objects or acting.
        if let Err(error) = unsafe { AssignProcessToJobObject(job.0, raw) } {
            let mut child = child;
            reap(&mut child);
            return Err(error.into());
        }
        let mut child = child;
        let identity = match native::identity(raw) {
            Ok(identity) if !identity.elevated => identity,
            _ => {
                reap(&mut child);
                return Err("cannot verify non-elevated owned child".into());
            }
        };
        let output = child.stdout.take().ok_or("missing child output")?;
        let input = child.stdin.take().ok_or("missing child input")?;
        let (tx, replies) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut reader = BufReader::new(output);
            loop {
                let mut line = Vec::new();
                match reader.by_ref().take(65537).read_until(b'\n', &mut line) {
                    Ok(0) => break,
                    Ok(_) if line.len() <= 65536 => {
                        let parsed = serde_json::from_slice(&line).map_err(|e| e.to_string());
                        if tx.send(parsed).is_err() {
                            break;
                        }
                    }
                    _ => {
                        let _ = tx.send(Err("oversized or unreadable fixture reply".into()));
                        break;
                    }
                }
            }
        });
        Ok(Self {
            child,
            input: Some(input),
            replies,
            reader: Some(reader),
            _job: job,
            identity,
        })
    }

    pub fn raw(&self) -> HANDLE {
        HANDLE(self.child.as_raw_handle())
    }

    pub fn send(&mut self, value: &impl Serialize) -> Result<()> {
        let input = self.input.as_mut().ok_or("closed fixture input")?;
        serde_json::to_writer(&mut *input, value)?;
        input.write_all(b"\n")?;
        input.flush()?;
        Ok(())
    }

    pub fn receive(&self) -> Result<Value> {
        self.receive_timeout(LIMIT)
    }

    pub fn receive_timeout(&self, timeout: Duration) -> Result<Value> {
        self.replies
            .recv_timeout(timeout)
            .map_err(|e| format!("fixture transport: {e}"))?
            .map_err(Into::into)
    }

    pub fn request(&mut self, value: &impl Serialize) -> Result<Value> {
        self.send(value)?;
        self.receive()
    }

    pub fn shutdown(&mut self) -> Result<()> {
        self.input.take();
        let deadline = std::time::Instant::now() + LIMIT;
        while self.child.try_wait()?.is_none() {
            if std::time::Instant::now() >= deadline {
                self.child.kill()?;
                self.child.wait()?;
                return Err("owned child exceeded shutdown deadline".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        self.input.take();
        reap(&mut self.child);
        if let Some(reader) = self.reader.take()
            && reader.join().is_err()
        {
            CLEANUP_ERRORS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub fn read_line(reader: &mut impl BufRead) -> Result<Option<Value>> {
    let mut bytes = Vec::new();
    let n = reader.take(16385).read_until(b'\n', &mut bytes)?;
    if n == 0 {
        return Ok(None);
    }
    ensure(bytes.len() <= 16384, "oversized fixture command")?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

pub fn reply(value: Value) -> Result<()> {
    let mut output = std::io::stdout().lock();
    serde_json::to_writer(&mut output, &value)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}
