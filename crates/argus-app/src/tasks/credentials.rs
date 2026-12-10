//! User-account validation, wide-character secret zeroization, and `Other user`
//! process launching.

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, ImpersonateLoggedOnUser, LOGON32_LOGON_INTERACTIVE,
    LOGON32_PROVIDER_DEFAULT, LogonUserW, RevertToSelf, SecurityImpersonation, TOKEN_ALL_ACCESS,
    TOKEN_ELEVATION, TOKEN_ELEVATION_TYPE, TOKEN_LINKED_TOKEN, TokenElevation, TokenElevationType,
    TokenElevationTypeFull, TokenElevationTypeLimited, TokenLinkedToken, TokenPrimary,
};
use windows::Win32::System::Environment::CreateEnvironmentBlock;
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessWithLogonW, LOGON_WITH_PROFILE, PROCESS_INFORMATION,
    STARTF_USESHOWWINDOW, STARTUPINFOW,
};
use windows::core::{PCWSTR, PWSTR};
use zeroize::Zeroize;

use super::command_line::{
    build_process_command_line, expand_for_token, fs_existing, system_directory,
};
use super::options::{TaskIdentity, TaskOptions};
use super::tokens::{
    Environment, Handle, enable_all_token_privileges, impersonate_system, spawn_with_primary_token,
    wide,
};
use super::{ErrorKind, TaskError, environment_block, valid};

const MAX_USER_CHARS: usize = 512;
const MAX_PASSWORD_CHARS: usize = 512;

struct WideSecret(Vec<u16>);

impl WideSecret {
    fn new(value: &str) -> Self {
        Self(wide(value))
    }

    fn as_pcwstr(&self) -> PCWSTR {
        PCWSTR(self.0.as_ptr())
    }
}

impl Drop for WideSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// Validates and splits `user` into `(domain, username)` for `LogonUserW` /
/// `CreateProcessWithLogonW`. UPNs (`user@domain`) take a `None` domain; bare
/// account names default to the local machine (`Some(".")`).
fn parse_user_account(user: &str) -> Result<(Option<&str>, &str), TaskError> {
    let trimmed = user.trim();
    if trimmed.is_empty()
        || trimmed.contains(['\0', '\r', '\n'])
        || trimmed.encode_utf16().count() > MAX_USER_CHARS
    {
        return Err(TaskError::code("validate user", 87));
    }
    if let Some((domain, account)) = trimmed.split_once('\\') {
        let domain = domain.trim();
        let account = account.trim();
        if domain.is_empty() || account.is_empty() || account.contains('\\') {
            return Err(TaskError::code("validate domain user", 87));
        }
        return Ok((Some(domain), account));
    }
    if let Some((local, realm)) = trimmed.split_once('@') {
        if local.trim().is_empty() || realm.trim().is_empty() || realm.contains('@') {
            return Err(TaskError::code("validate upn", 87));
        }
        return Ok((None, trimmed));
    }
    Ok((Some("."), trimmed))
}

pub(super) fn validate_options(options: &TaskOptions) -> Result<(), TaskError> {
    if !valid(&options.command) {
        return Err(TaskError::code("validate", 87));
    }
    if options.effective_identity() == TaskIdentity::OtherUser {
        parse_user_account(&options.user)?;
        if options.password.contains('\0')
            || options.password.encode_utf16().count() > MAX_PASSWORD_CHARS
        {
            return Err(TaskError::code("validate password", 87));
        }
    }
    Ok(())
}

fn account_environment(
    account: PCWSTR,
    domain: PCWSTR,
    password: &WideSecret,
) -> Result<Environment, TaskError> {
    let mut token = HANDLE::default();
    unsafe {
        LogonUserW(
            account,
            domain,
            password.as_pcwstr(),
            LOGON32_LOGON_INTERACTIVE,
            LOGON32_PROVIDER_DEFAULT,
            &mut token,
        )
    }
    .map_err(|e| TaskError::win("LogonUserW", e))?;
    let token = Handle(token);
    // A loaded profile belongs to the target account. Read it on the launch
    // worker as that account, then restore the caller before Secondary Logon.
    unsafe { ImpersonateLoggedOnUser(token.0) }
        .map_err(|e| TaskError::win("ImpersonateLoggedOnUser", e))?;
    let mut block = std::ptr::null_mut();
    let environment = unsafe { CreateEnvironmentBlock(&mut block, Some(token.0), false) }
        .map(|()| Environment(block));
    unsafe { RevertToSelf() }.map_err(|e| TaskError::win("RevertToSelf", e))?;
    environment.map_err(|e| TaskError::win("CreateEnvironmentBlock", e))
}

pub(super) fn launch_other_user_standard(options: &TaskOptions) -> Result<(), TaskError> {
    let (domain, account) = parse_user_account(&options.user)?;
    let sys_dir = system_directory()?;
    let sys_dir_w = wide(&sys_dir.to_string_lossy());
    let expanded = expand_for_token(&options.command, None)?;
    let line = build_process_command_line(&expanded, &sys_dir, &sys_dir, fs_existing)?;
    let mut line_w = wide(&line.text);

    let account_w = wide(account);
    let domain_w = domain.map(wide);
    let password_w = WideSecret::new(&options.password);
    // A document or link takes two variables in the account's environment
    // (`through_association`). Secondary Logon builds that environment only
    // when given none: build it here from a logon of the same account, as
    // `launch_other_user_elevated` does for its token.
    let opening = if line.opens() {
        let block = account_environment(
            PCWSTR(account_w.as_ptr()),
            domain_w
                .as_ref()
                .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            &password_w,
        )?;
        line.environment(unsafe { environment_block(block.0.cast()) })
    } else {
        None
    };
    // No desktop named: Secondary Logon then grants the account access to the
    // window station and desktop inherited from this process. It grants none
    // for a named one, even `WinSta0\Default`, and the program then fails to
    // start (0xC0000142).
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: line.show(),
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessWithLogonW(
            PCWSTR(account_w.as_ptr()),
            domain_w
                .as_ref()
                .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            password_w.as_pcwstr(),
            LOGON_WITH_PROFILE,
            PCWSTR::null(),
            Some(PWSTR(line_w.as_mut_ptr())),
            CREATE_UNICODE_ENVIRONMENT,
            opening.as_ref().map(|block| block.as_ptr().cast()),
            PCWSTR(sys_dir_w.as_ptr()),
            &startup,
            &mut pi,
        )
    }
    .map_err(|e| TaskError::win("CreateProcessWithLogonW", e))?;
    let finished = line.finished(pi.hProcess);
    if !pi.hProcess.is_invalid() {
        drop(Handle(pi.hProcess));
    }
    if !pi.hThread.is_invalid() {
        drop(Handle(pi.hThread));
    }
    finished
}

pub(super) fn launch_other_user_elevated(
    session_id: u32,
    options: &TaskOptions,
) -> Result<(), TaskError> {
    let (domain, account) = parse_user_account(&options.user)?;
    // Impersonate `SYSTEM` so `TokenLinkedToken` yields a full impersonation/primary
    // token rather than an identification-level token.
    let mut sys_guard = impersonate_system(session_id).ok().map(|(_, s)| s);

    let account_w = wide(account);
    let domain_w = domain.map(wide);
    let password_w = WideSecret::new(&options.password);
    let mut logon_tok = HANDLE::default();
    unsafe {
        LogonUserW(
            PCWSTR(account_w.as_ptr()),
            domain_w
                .as_ref()
                .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            password_w.as_pcwstr(),
            LOGON32_LOGON_INTERACTIVE,
            LOGON32_PROVIDER_DEFAULT,
            &mut logon_tok,
        )
    }
    .map_err(|e| TaskError::win("LogonUserW", e))?;
    drop(password_w);
    let logon_tok = Handle(logon_tok);

    let mut elev_type = TOKEN_ELEVATION_TYPE::default();
    let mut ret_len = 0u32;
    unsafe {
        GetTokenInformation(
            logon_tok.0,
            TokenElevationType,
            Some((&raw mut elev_type).cast()),
            size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &mut ret_len,
        )
    }
    .map_err(|e| TaskError::win("GetTokenInformation(TokenElevationType)", e))?;

    let source_tok = if elev_type == TokenElevationTypeLimited {
        let mut linked = TOKEN_LINKED_TOKEN::default();
        unsafe {
            GetTokenInformation(
                logon_tok.0,
                TokenLinkedToken,
                Some((&raw mut linked).cast()),
                size_of::<TOKEN_LINKED_TOKEN>() as u32,
                &mut ret_len,
            )
        }
        .map_err(|e| TaskError::win("GetTokenInformation(TokenLinkedToken)", e))?;
        Handle(linked.LinkedToken)
    } else {
        if options.other_elevated && elev_type != TokenElevationTypeFull {
            let mut elev = TOKEN_ELEVATION::default();
            let _ = unsafe {
                GetTokenInformation(
                    logon_tok.0,
                    TokenElevation,
                    Some((&raw mut elev).cast()),
                    size_of::<TOKEN_ELEVATION>() as u32,
                    &mut ret_len,
                )
            };
            if elev.TokenIsElevated == 0 {
                return Err(TaskError {
                    kind: ErrorKind::AccessDenied,
                    code: 5,
                    stage: "target account is not an administrator",
                });
            }
        }
        logon_tok
    };

    let mut primary = HANDLE::default();
    unsafe {
        DuplicateTokenEx(
            source_tok.0,
            TOKEN_ALL_ACCESS,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        )
    }
    .map_err(|e| TaskError::win("DuplicateTokenEx(OtherUser)", e))?;
    let primary = Handle(primary);

    if options.all_privileges {
        enable_all_token_privileges(primary.0)?;
    }

    if let Some(scope) = &mut sys_guard {
        scope.revert_now();
    }
    // Secondary Logon grants the other account's logon SID access to the
    // inherited window station and desktop (`spawn_with_primary_token`).
    spawn_with_primary_token(primary.0, session_id, &options.command, true, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run from a standard account in the lab. Keep a second local test
    /// account's profile loaded with ARGUS_VM_PROFILE=loaded in its user
    /// environment. Supply that account's one-time password on standard input.
    #[test]
    #[ignore = "requires a disposable Windows VM with two accounts"]
    fn vm_reads_the_other_accounts_loaded_environment() {
        use std::io::IsTerminal;
        assert_eq!(std::env::var("ARGUS_VM_TEST").as_deref(), Ok("1"));
        assert!(!argus_core::privilege::is_elevated());
        assert!(!std::io::stdin().is_terminal());
        let account = wide(&std::env::var("ARGUS_VM_ACCOUNT").unwrap());
        let domain = wide(".");
        let mut input = zeroize::Zeroizing::new(String::new());
        std::io::stdin().read_line(&mut input).unwrap();
        let password = WideSecret::new(input.trim_end_matches(['\r', '\n']));
        let block =
            account_environment(PCWSTR(account.as_ptr()), PCWSTR(domain.as_ptr()), &password)
                .unwrap();
        let marker = wide("ARGUS_VM_PROFILE=loaded");
        let data = unsafe { environment_block(block.0.cast()) };
        assert!(
            data.split(|&ch| ch == 0)
                .any(|entry| entry == &marker[..marker.len() - 1])
        );
    }

    #[test]
    fn user_account_parser_handles_domain_local_and_upn_formats() {
        assert_eq!(
            parse_user_account(r"CONTOSO\alice").unwrap(),
            (Some("CONTOSO"), "alice")
        );
        assert_eq!(
            parse_user_account(r".\operator").unwrap(),
            (Some("."), "operator")
        );
        assert_eq!(
            parse_user_account("alice@contoso.example").unwrap(),
            (None, "alice@contoso.example")
        );
        assert_eq!(
            parse_user_account("  localadmin  ").unwrap(),
            (Some("."), "localadmin")
        );

        for invalid in [
            "",
            "   ",
            r"\missingdomain",
            r"CONTOSO\",
            r"A\B\C",
            "@norealm",
            "nouser@",
            "a@b@c",
            "bad\0user",
            "bad\nuser",
        ] {
            assert!(parse_user_account(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn debug_formatting_never_exposes_credentials_or_commands() {
        let opts = TaskOptions {
            command: "cmd.exe /c secret-arg".into(),
            identity: TaskIdentity::OtherUser,
            user: r"CONTOSO\secretuser".into(),
            password: "SuperSecretPassword!42".into(),
            ..Default::default()
        };
        let rendered = format!("{opts:?}");
        assert!(!rendered.contains("SuperSecretPassword"));
        assert!(!rendered.contains("secretuser"));
        assert!(!rendered.contains("secret-arg"));
    }
}
