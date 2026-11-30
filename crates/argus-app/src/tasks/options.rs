use std::ptr;
use std::sync::atomic::{Ordering, compiler_fence};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskIdentity {
    #[default]
    Standard,
    Administrator,
    OtherUser,
    System,
    TrustedInstaller,
}

impl TaskIdentity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Administrator => "administrator",
            Self::OtherUser => "otherUser",
            Self::System => "system",
            Self::TrustedInstaller => "trustedInstaller",
        }
    }
}

/// Zeroizes its heap buffer on drop so credentials do not linger in memory.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretString(String);

impl SecretString {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for SecretString {
    type Target = str;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SecretString {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        zeroize_bytes(unsafe { self.0.as_bytes_mut() });
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskOptions {
    pub command: String,
    pub identity: TaskIdentity,
    pub all_privileges: bool,
    pub user: String,
    pub password: SecretString,
    pub other_elevated: bool,
    pub elevated: Option<bool>,
}

impl std::fmt::Debug for TaskOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskOptions")
            .field("identity", &self.effective_identity())
            .field("all_privileges", &self.all_privileges)
            .field("other_elevated", &self.other_elevated)
            .field("has_user", &!self.user.trim().is_empty())
            .field("has_password", &!self.password.is_empty())
            .finish()
    }
}

impl TaskOptions {
    pub fn effective_identity(&self) -> TaskIdentity {
        if self.identity == TaskIdentity::Standard
            && (self.elevated == Some(true) || self.all_privileges)
        {
            return TaskIdentity::Administrator;
        }
        self.identity
    }

    pub fn requires_elevation(&self) -> bool {
        match self.effective_identity() {
            TaskIdentity::Standard => false,
            TaskIdentity::Administrator | TaskIdentity::System | TaskIdentity::TrustedInstaller => {
                true
            }
            TaskIdentity::OtherUser => self.other_elevated || self.all_privileges,
        }
    }
}

/// Whether launching `options` requires the high-risk `sudo`-style warning.
pub fn requires_danger_warning(identity: TaskIdentity, all_privileges: bool) -> bool {
    all_privileges
        || matches!(
            identity,
            TaskIdentity::System | TaskIdentity::TrustedInstaller
        )
}

pub(super) fn zeroize_bytes(buf: &mut [u8]) {
    for byte in buf {
        unsafe { ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}
