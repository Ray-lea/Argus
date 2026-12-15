//! Single-session commands run with the caller's rights, off the sampling thread.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Foundation::ERROR_INVALID_PARAMETER;

use super::LogonSession;
use super::native::{SessionRecord, current_session, enumerate, logoff_id, session_result};
use crate::actions::ActionError;

#[link(name = "wtsapi32")]
unsafe extern "system" {
    fn WTSConnectSessionW(session: u32, destination: u32, password: *mut u16, wait: i32) -> i32;
    fn WTSDisconnectSession(server: *mut c_void, session: u32, wait: i32) -> i32;
    fn WTSSendMessageW(
        server: *mut c_void,
        session: u32,
        title: *mut u16,
        title_bytes: u32,
        message: *mut u16,
        message_bytes: u32,
        style: u32,
        timeout: u32,
        response: *mut u32,
        wait: i32,
    ) -> i32;
}

#[derive(Clone, Copy)]
enum Operation {
    Connect,
    Disconnect,
    Logoff,
    Message,
}

struct Caller {
    id: u32,
    same_account: bool,
}

impl Caller {
    fn accepts_password(&self, password: &[u16]) -> bool {
        password.contains(&0) && (self.same_account || password[0] != 0)
    }
}

impl Operation {
    fn verify(self, target: &LogonSession) -> Result<Caller, ActionError> {
        let sessions = enumerate().map_err(ActionError::win32)?;
        self.check(target, &sessions, current_session())
    }

    /// A station can reconnect or its ID be reused while a prompt is open.
    /// Never infer the current session from the user name or trust a cached flag.
    fn check(
        self,
        target: &LogonSession,
        sessions: &[SessionRecord],
        own: Option<u32>,
    ) -> Result<Caller, ActionError> {
        // Zero is for services; WTS interprets MAX as the current session.
        let valid_id = |id| id != 0 && id != u32::MAX;
        let own = own
            .filter(|id| valid_id(*id))
            .ok_or(ActionError::NotFound)?;
        if !valid_id(target.id)
            || target.user.is_empty()
            || target.current != (own == target.id)
            || (target.current && !matches!(self, Self::Disconnect))
            || (target.disconnected && matches!(self, Self::Message | Self::Disconnect))
        {
            return Err(ActionError::NotFound);
        }
        if !sessions
            .iter()
            .any(|(id, user, domain, disconnected, station)| {
                *id == target.id
                    && user == target.user.as_ref()
                    && domain == target.domain.as_ref()
                    && *disconnected == target.disconnected
                    && station == target.session_name.as_ref()
            })
        {
            return Err(ActionError::NotFound);
        }
        let (_, user, domain, _, _) = sessions
            .iter()
            .find(|session| session.0 == own)
            .ok_or(ActionError::NotFound)?;
        Ok(Caller {
            id: own,
            same_account: user.eq_ignore_ascii_case(&target.user)
                && domain.eq_ignore_ascii_case(&target.domain),
        })
    }
}

/// Preflight only. The caller may spend time in the system credential dialog.
pub fn requires_password(target: &LogonSession) -> Result<bool, ActionError> {
    Ok(!Operation::Connect.verify(target)?.same_account)
}

/// Route the selected desktop to this session. WTS takes a non-null, terminated
/// UTF-16 buffer owned and cleared by the caller, even for the same account.
pub fn connect(target: &LogonSession, password: &mut [u16]) -> Result<(), ActionError> {
    let caller = Operation::Connect.verify(target)?;
    if !caller.accepts_password(password) {
        return Err(ActionError::AccessDenied);
    }
    session_result(unsafe { WTSConnectSessionW(target.id, caller.id, password.as_mut_ptr(), 1) })
}

pub fn disconnect(target: &LogonSession) -> Result<(), ActionError> {
    Operation::Disconnect.verify(target)?;
    session_result(unsafe { WTSDisconnectSession(null_mut(), target.id, 1) })
}

/// Only the selected, non-current session, even for a user with several desktops.
pub fn logoff(target: &LogonSession) -> Result<(), ActionError> {
    Operation::Logoff.verify(target)?;
    logoff_id(target.id)
}

fn message_text(text: &str) -> Result<(Vec<u16>, u32), ActionError> {
    let invalid = || ActionError::win32(ERROR_INVALID_PARAMETER.0);
    if text.trim().is_empty() || text.contains('\0') {
        return Err(invalid());
    }
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    // WTS takes byte counts excluding the terminator.
    let bytes = u32::try_from(size_of_val(wide.as_slice())).map_err(|_| invalid())?;
    wide.push(0);
    Ok((wide, bytes))
}

/// A successful asynchronous request does not mean the recipient has read it.
pub fn send_message(target: &LogonSession, title: &str, message: &str) -> Result<(), ActionError> {
    let (mut title, title_bytes) = message_text(title)?;
    let (mut message, message_bytes) = message_text(message)?;
    let mut response = 0;
    Operation::Message.verify(target)?;
    session_result(unsafe {
        WTSSendMessageW(
            null_mut(),
            target.id,
            title.as_mut_ptr(),
            title_bytes,
            message.as_mut_ptr(),
            message_bytes,
            0, // MB_OK
            0,
            &mut response,
            0,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::Operation::*;
    use super::*;

    fn target() -> LogonSession {
        LogonSession {
            id: 2,
            user: "Ada".into(),
            domain: "DESK".into(),
            session_name: "RDP-Tcp#7".into(),
            ..Default::default()
        }
    }

    fn sessions() -> [SessionRecord; 2] {
        [
            (1, "Ada".into(), "DESK".into(), false, "Console".into()),
            (2, "Ada".into(), "DESK".into(), false, "RDP-Tcp#7".into()),
        ]
    }

    #[test]
    fn only_disconnect_accepts_the_verified_current_session() {
        let mut target = target();
        let found = sessions();
        for operation in [Connect, Disconnect, Logoff, Message] {
            assert!(operation.check(&target, &found, Some(1)).is_ok());
            for current in [None, Some(0), Some(2), Some(3), Some(u32::MAX)] {
                assert!(operation.check(&target, &found, current).is_err());
            }
        }
        target.current = true;
        assert!(Disconnect.check(&target, &found, Some(2)).is_ok());
        for operation in [Connect, Logoff, Message] {
            assert!(operation.check(&target, &found, Some(2)).is_err());
        }
    }

    #[test]
    fn all_operations_check_the_confirmed_station_and_its_owner() {
        let mut found = sessions();
        for other in [
            (3, "Ada".into(), "DESK".into(), false, "RDP-Tcp#7".into()),
            (2, "Ada".into(), "CORP".into(), false, "RDP-Tcp#7".into()),
            (2, "Grace".into(), "DESK".into(), false, "RDP-Tcp#7".into()),
            (2, "Ada".into(), "DESK".into(), false, "RDP-Tcp#8".into()),
            (2, "Ada".into(), "DESK".into(), true, "RDP-Tcp#7".into()),
        ] {
            found[1] = other;
            for operation in [Connect, Disconnect, Logoff, Message] {
                assert!(operation.check(&target(), &found, Some(1)).is_err());
            }
        }
    }

    #[test]
    fn a_disconnected_station_can_be_connected_or_logged_off() {
        let mut target = target();
        let mut found = sessions();
        target.disconnected = true;
        target.session_name = "".into();
        found[1].3 = true;
        found[1].4.clear();
        assert!(Connect.check(&target, &found, Some(1)).is_ok());
        assert!(Logoff.check(&target, &found, Some(1)).is_ok());
        assert!(Message.check(&target, &found, Some(1)).is_err());
        assert!(Disconnect.check(&target, &found, Some(1)).is_err());
    }

    #[test]
    fn only_the_same_account_can_use_an_empty_password() {
        let mut found = sessions();
        let caller = Connect.check(&target(), &found, Some(1)).unwrap();
        assert_eq!(caller.id, 1);
        assert!(caller.accepts_password(&[0]));
        assert!(!caller.accepts_password(&[]));
        assert!(!caller.accepts_password(&[1]));
        for (user, domain) in [("Grace", "DESK"), ("Ada", "CORP")] {
            found[0].1 = user.into();
            found[0].2 = domain.into();
            let caller = Connect.check(&target(), &found, Some(1)).unwrap();
            assert!(!caller.accepts_password(&[0, 0]));
            assert!(caller.accepts_password(&[1, 0, 0]));
        }
    }

    #[test]
    fn wts_lengths_are_utf16_bytes_without_the_terminator() {
        let (wide, bytes) = message_text("A\u{1f310}").unwrap();
        assert_eq!(wide.last(), Some(&0));
        assert_eq!(bytes, 6);
        assert!(message_text("  \n").is_err());
        assert!(message_text("a\0b").is_err());
    }
}
