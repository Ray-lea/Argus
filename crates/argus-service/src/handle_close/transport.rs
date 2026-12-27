//! A one-shot ordinary-user worker, even when its UI owner is elevated.
//! The parent owns the job and journal; no operation precedes mutual PID checks.
use crate::util::{Handle, io, win};
use std::{
    fs::File,
    io::{Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, HANDLE, HLOCAL, LocalFree, WAIT_TIMEOUT,
        },
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_NONE, OPEN_EXISTING,
            PIPE_ACCESS_DUPLEX, SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT,
        },
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId,
                GetNamedPipeServerProcessId, PIPE_NOWAIT, PIPE_READMODE_BYTE,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, PeekNamedPipe,
                SetNamedPipeHandleState,
            },
            Threading::{
                GetProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, TerminateProcess,
                WaitForSingleObject,
            },
        },
    },
    core::HSTRING,
};

pub const PIPE_WORKER_ARG: &str = "--argus-handle-close-pipe";
const PREFIX: &str = r"\\.\pipe\Argus.HandleClose.";
type Launcher = fn(&str) -> Result<OwnedHandle, u32>;
static LAUNCHER: OnceLock<Launcher> = OnceLock::new();
pub fn set_standard_launcher(launcher: Launcher) {
    let _ = LAUNCHER.set(launcher);
}
pub(super) fn available() -> bool {
    LAUNCHER.get().is_some()
}

pub(super) enum Worker {
    Local(crate::handles::Worker),
    Standard(Standard),
}
impl Worker {
    pub fn spawn() -> Result<Self, u32> {
        if let Some(launch) = LAUNCHER.get() {
            // Both UI modes use the same path once the host installs it.
            return Standard::spawn(*launch).map(Self::Standard);
        }
        let mut command = std::process::Command::new(std::env::current_exe().map_err(io)?);
        command.arg(super::WORKER_ARG);
        crate::handles::Worker::interactive(command).map(Self::Local)
    }
    pub fn send<T: serde::Serialize>(&mut self, value: &T) -> Result<(), u32> {
        match self {
            Self::Local(w) => w.send(value),
            Self::Standard(w) => w.send(value),
        }
    }
    pub fn read_bounded<T: serde::de::DeserializeOwned>(
        &mut self,
        limit: usize,
    ) -> Result<Vec<T>, u32> {
        match self {
            Self::Local(w) => w.read_bounded(limit),
            Self::Standard(w) => w.read(limit),
        }
    }
}

pub(super) struct Standard {
    pipe: File,
    process: OwnedHandle,
    job: std::sync::Arc<Handle>,
    buffer: Vec<u8>,
}
impl Drop for Standard {
    fn drop(&mut self) {
        unsafe {
            let _ = TerminateJobObject(self.job.0, 0);
            WaitForSingleObject(HANDLE(self.process.as_raw_handle()), 200);
        }
    }
}
impl Standard {
    fn spawn(launch: Launcher) -> Result<Self, u32> {
        let mut random = [0u8; 16];
        unsafe { BCryptGenRandom(None, &mut random, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
            .ok()
            .map_err(win)?;
        let name = format!(
            "{PREFIX}{}.{}",
            std::process::id(),
            random
                .iter()
                .map(|n| format!("{n:02x}"))
                .collect::<String>()
        );
        let sid = crate::security::current_sid()?;
        let sddl = HSTRING::from(format!("D:P(A;;GA;;;{sid})S:(ML;;NW;;;ME)"));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &sddl,
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
        }
        .map_err(win)?;
        let attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let pipe = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(&name),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                65536,
                0,
                Some(&attrs),
            )
        };
        let error = windows::core::Error::from_thread();
        unsafe {
            let _ = LocalFree(Some(HLOCAL(sd.0)));
        }
        if pipe.is_invalid() {
            return Err(win(error));
        }
        let pipe = unsafe { File::from_raw_handle(pipe.0) };
        let job = Handle(unsafe { CreateJobObjectW(None, None) }.map_err(win)?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.ProcessMemoryLimit = 256 * 1024 * 1024;
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limits) as u32,
            )
        }
        .map_err(win)?;
        let process = launch(&name)?;
        let handle = HANDLE(process.as_raw_handle());
        if let Err(e) = unsafe { AssignProcessToJobObject(job.0, handle) } {
            unsafe {
                let _ = TerminateProcess(handle, 87);
            }
            return Err(win(e));
        }
        let mut worker = Self {
            pipe,
            process,
            job: std::sync::Arc::new(job),
            buffer: Vec::new(),
        };
        let pipe = HANDLE(worker.pipe.as_raw_handle());
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match unsafe { ConnectNamedPipe(pipe, None) } {
                Ok(()) => break,
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => break,
                Err(e) if e.code() == ERROR_PIPE_LISTENING.to_hresult() => {}
                Err(e) => return Err(win(e)),
            }
            if Instant::now() >= deadline
                || unsafe { WaitForSingleObject(handle, 0) } != WAIT_TIMEOUT
            {
                return Err(1460);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut pid = 0;
        unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) }.map_err(win)?;
        if pid != unsafe { GetProcessId(handle) }
            || !argus_core::handle_close::trusted_peer(handle.0 as usize, true)
        {
            return Err(5);
        }
        unsafe { SetNamedPipeHandleState(pipe, Some(&PIPE_WAIT), None, None) }.map_err(win)?;
        worker.pipe.write_all(&[1]).map_err(io)?;
        Ok(worker)
    }
    fn send<T: serde::Serialize>(&mut self, value: &T) -> Result<(), u32> {
        let mut bytes = serde_json::to_vec(value).map_err(|_| 87u32)?;
        if bytes.len() > 512 * 1024 {
            return Err(87);
        }
        bytes.push(b'\n');
        let job = self.job.clone();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            if matches!(
                wait.recv_timeout(Duration::from_secs(3)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                unsafe {
                    let _ = TerminateJobObject(job.0, 1460);
                }
            }
        });
        let result = self.pipe.write_all(&bytes).map_err(io);
        drop(done);
        result
    }
    fn read<T: serde::de::DeserializeOwned>(&mut self, limit: usize) -> Result<Vec<T>, u32> {
        let mut available = 0;
        unsafe {
            PeekNamedPipe(
                HANDLE(self.pipe.as_raw_handle()),
                None,
                0,
                None,
                Some(&mut available),
                None,
            )
        }
        .map_err(win)?;
        if available == 0 {
            return Ok(Vec::new());
        }
        let mut buf = vec![0; (available as usize).min(16384)];
        let n = self.pipe.read(&mut buf).map_err(io)?;
        if n == 0 {
            return Err(109);
        }
        self.buffer.extend_from_slice(&buf[..n]);
        crate::handles::decode_lines(&mut self.buffer, limit)
    }
}

pub(super) fn connect(name: &str, parent: u32) -> Result<File, u32> {
    if !argus_core::handle_close::standard_user()
        || parent <= 4
        || !name.starts_with(&format!("{PREFIX}{parent}."))
    {
        return Err(5);
    }
    let process = Handle(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, parent) }.map_err(win)?,
    );
    if !argus_core::handle_close::trusted_peer(process.0.0 as usize, false) {
        return Err(5);
    }
    let pipe = unsafe {
        CreateFileW(
            &HSTRING::from(name),
            0xC0000000,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
            None,
        )
    }
    .map_err(win)?;
    let pipe = unsafe { File::from_raw_handle(pipe.0) };
    let mut pid = 0;
    unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut pid) }.map_err(win)?;
    if pid != parent {
        return Err(5);
    }
    Ok(pipe)
}

#[cfg(test)]
mod tests;
