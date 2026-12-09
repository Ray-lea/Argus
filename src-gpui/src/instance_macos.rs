//! One live instance per identifier on macOS.
//!
//! The platform's LaunchServices only forwards a second launch of a bundled
//! application; a plain executable launched from a terminal starts a second
//! process. A Unix domain socket in the temporary directory gives that case
//! the same behavior: the second launch hands its arguments to the first and
//! ends, and the first brings its main window forward unless the second was
//! started hidden.
//!
//! A stale socket (the owner exited without removing it) is replaced: a
//! failed connection means nobody is listening on it.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use crate::native_runtime::Host;

/// Keeps the listening socket alive for as long as the application runs and
/// removes it on exit.
pub struct Owner {
    path: PathBuf,
    listener: UnixListener,
}

/// The socket of `identifier`, short enough for `sockaddr_un` (`sun_path` is
/// limited to about a hundred bytes): the identifier is hashed rather than
/// used as the name.
fn socket_path(identifier: &str) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    identifier.hash(&mut hasher);
    std::env::temp_dir().join(format!("argus-{:016x}.sock", hasher.finish()))
}

/// Becomes the one live instance, or hands `args` to the running one.
/// `Ok(None)` means another instance is running and this one should exit.
pub fn acquire(identifier: &str, args: &[String]) -> std::io::Result<Option<Owner>> {
    let path = socket_path(identifier);
    match UnixStream::connect(&path) {
        Ok(mut stream) => {
            if let Ok(payload) = serde_json::to_vec(args) {
                let _ = stream.write_all(&payload);
                let _ = stream.write_all(b"\n");
                let _ = stream.flush();
            }
            return Ok(None);
        }
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
            // The owner died without cleaning up.
            let _ = std::fs::remove_file(&path);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        // An unreadable or otherwise unusable socket: start anyway rather
        // than keep the application from running.
        Err(_) => {}
    }
    let listener = UnixListener::bind(&path)?;
    Ok(Some(Owner { path, listener }))
}

impl Owner {
    /// Starts accepting launch handoffs. `show_main` reaches the interface
    /// through the host's event queue, so this may run on its own thread.
    pub fn start(&self, host: Host) {
        let Ok(listener) = self.listener.try_clone() else {
            return;
        };
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    continue;
                };
                let mut payload = String::new();
                if stream.read_to_string(&mut payload).is_err() {
                    continue;
                }
                let hidden = serde_json::from_str::<Vec<String>>(payload.trim())
                    .is_ok_and(|args| args.iter().any(|arg| arg == "--hidden"));
                if !hidden {
                    crate::shell::show_main(&host);
                }
            }
        });
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_name_stays_within_the_socket_address_limit() {
        let path = socket_path("dev.argus.taskmanager.test.a-very-long-label");
        assert!(path.as_os_str().len() < 100, "{path:?}");
    }

    #[test]
    fn a_second_acquire_hands_off_to_the_first() {
        let identifier = format!("dev.argus.taskmanager.test.instance.{}", std::process::id());
        let owner = acquire(&identifier, &[]).unwrap().expect("first instance");
        assert!(
            acquire(&identifier, &["--hidden".into()])
                .unwrap()
                .is_none()
        );
        drop(owner);
        assert!(acquire(&identifier, &[]).unwrap().is_some());
    }
}
