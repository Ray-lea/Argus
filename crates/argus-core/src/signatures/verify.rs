//! One file's signature, as Windows tells it: the app package it was
//! installed with, the signature in the file (`WinVerifyTrust`), or the
//! catalogs installed in Windows, which list files by their hash.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::Arc;

use windows::Win32::Foundation::*;
use windows::Win32::Security::Cryptography::Catalog::*;
use windows::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
use windows::Win32::Security::WinTrust::*;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_BASIC_INFO, FILE_READ_ATTRIBUTES, FileBasicInfo,
    GetFileInformationByHandleEx,
};
use windows::core::{HRESULT, PCWSTR, w};

use super::{Look, Signature, Stamp, State};
use crate::util::{from_wide, wide};

/// Up to this size a file without a signature is hashed at once and looked
/// up in the catalogs. A larger one is only when it is one of Windows' own:
/// next to none of the others are in a catalog, and hashing hundreds of
/// megabytes to say so takes seconds. Not looked up, the others are not
/// known to be unsigned (`State::Unknown`).
const QUICK_HASH: u64 = 16 * 1024 * 1024;

pub(super) fn look(path: &str, held: Option<Stamp>, whole: bool) -> Look {
    // Nothing waits for another computer, nor asks it for a program's bytes.
    if crate::meta::is_remote_path(path) {
        return Look::Unreadable;
    }
    let Some(stamp) = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .open(path)
        .ok()
        .and_then(|file| stamp(&file))
    else {
        return Look::Unreadable;
    };
    if held == Some(stamp) {
        return Look::Unchanged;
    }
    if let Some(package) = crate::package::signed(path) {
        return Look::Checked(
            stamp,
            Signature {
                state: State::Package,
                signer: package.publisher,
            },
        );
    }
    let Ok(mut file) = File::open(path) else {
        return Look::Unreadable;
    };
    let Ok(Some(own)) = has_signature(&mut file) else {
        return Look::Unreadable;
    };
    let windows = is_in_windows(path);
    if !whole && (own || (windows && stamp.size > QUICK_HASH)) {
        return Look::Whole(stamp.size);
    }
    let mut signature = if own {
        embedded(path, &file)
    } else {
        Signature::unnamed(State::Unsigned)
    };
    if signature.state.verified() {
        return Look::Checked(stamp, signature);
    }
    if !own && !windows && stamp.size > QUICK_HASH {
        // Not looked up: no telling whether a catalog lists it, so it is not
        // said to be unsigned.
        return Look::Checked(stamp, Signature::unnamed(State::Unknown));
    }
    // A signature that does not verify may still be of a file Windows lists.
    match listed(path, &file) {
        Ok(Some(listed)) if listed.state.verified() || signature.state == State::Unsigned => {
            signature = listed;
        }
        Ok(_) => {}
        Err(code) => {
            crate::diagnostics::warn("signature catalog lookup", crate::diagnostics::code(code));
            // Not known to be unsigned; looked at again when another
            // process runs it, and in the next run.
            if signature.state == State::Unsigned {
                return Look::Unreadable;
            }
        }
    }
    Look::Checked(stamp, signature)
}

/// None for a file whose bytes are not on this computer: reading it would
/// download it.
fn stamp(file: &File) -> Option<Stamp> {
    let mut basic = FILE_BASIC_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileBasicInfo,
            (&raw mut basic).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    }
    .ok()?;
    (basic.FileAttributes & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 == 0).then_some(Stamp {
        size: file.metadata().ok()?.len(),
        written: basic.LastWriteTime,
        changed: basic.ChangeTime,
    })
}

fn is_in_windows(path: &str) -> bool {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path).to_lowercase();
    let windows = crate::meta::windows_directory().to_lowercase();
    !windows.is_empty()
        && path
            .strip_prefix(windows.trim_end_matches('\\'))
            .is_some_and(|rest| rest.starts_with('\\'))
}

/// Whether a program's header names a place for its signature; None for a
/// file that is not a program.
fn has_signature(file: &mut (impl Read + Seek)) -> std::io::Result<Option<bool>> {
    fn at<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
        bytes.get(offset..offset + N)?.try_into().ok()
    }
    let mut read = |from: u64| -> std::io::Result<Vec<u8>> {
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::with_capacity(4096);
        file.by_ref().take(4096).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let start = read(0)?;
    let Some(header) = (at(&start, 0) == Some(*b"MZ"))
        .then(|| at(&start, 0x3c).map(u32::from_le_bytes))
        .flatten()
    else {
        return Ok(None);
    };
    let bytes = read(u64::from(header))?;
    if at(&bytes, 0) != Some(*b"PE\0\0") {
        return Ok(None);
    }
    // After the signature and the file header: the optional header, whose
    // directories start later in the 64-bit form. The fifth is the signature.
    const OPTIONAL: usize = 24;
    let directories = OPTIONAL
        + match at(&bytes, OPTIONAL).map(u16::from_le_bytes) {
            Some(0x10b) => 96,
            Some(0x20b) => 112,
            _ => return Ok(None),
        };
    let count = at(&bytes, directories - 4).map_or(0, u32::from_le_bytes);
    let field = |offset| at(&bytes, directories + 4 * 8 + offset).map_or(0, u32::from_le_bytes);
    Ok(Some(count > 4 && field(0) != 0 && field(4) != 0))
}

/// The signature in the file at `path`, open as `file`.
fn embedded(path: &str, file: &File) -> Signature {
    let path = wide(path);
    let mut subject = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        ..Default::default()
    };
    verified(
        WTD_CHOICE_FILE,
        WINTRUST_DATA_0 {
            pFile: &mut subject,
        },
        State::Embedded,
    )
}

/// The file as the installed catalogs list it; None when none does. Newer
/// catalogs list SHA-256 hashes, older ones SHA-1. An error code when they
/// could not be searched through, so that whether one lists it is not known.
fn listed(path: &str, file: &File) -> Result<Option<Signature>, u32> {
    let mut failed = None;
    for algorithm in [w!("SHA256"), w!("SHA1")] {
        match listed_by(algorithm, path, file) {
            Ok(Some(signature)) => return Ok(Some(signature)),
            Ok(None) => {}
            Err(code) => {
                failed.get_or_insert(code);
            }
        }
    }
    failed.map_or(Ok(None), Err)
}

fn failure(error: windows::core::Error) -> u32 {
    error.code().0 as u32
}

struct Catalogs(isize);

impl Drop for Catalogs {
    fn drop(&mut self) {
        let _ = unsafe { CryptCATAdminReleaseContext(self.0, 0) };
    }
}

fn listed_by(algorithm: PCWSTR, path: &str, file: &File) -> Result<Option<Signature>, u32> {
    let handle = HANDLE(file.as_raw_handle());
    let mut catalogs = Catalogs(0);
    unsafe { CryptCATAdminAcquireContext2(&mut catalogs.0, None, algorithm, None, None) }
        .map_err(failure)?;
    let mut hash = [0u8; 64];
    let mut length = hash.len() as u32;
    unsafe {
        CryptCATAdminCalcHashFromFileHandle2(
            catalogs.0,
            handle,
            &mut length,
            Some(hash.as_mut_ptr()),
            None,
        )
    }
    .map_err(failure)?;
    let hash = hash
        .get_mut(..length as usize)
        .ok_or(ERROR_INSUFFICIENT_BUFFER.0)?;
    let tag: String = hash.iter().map(|byte| format!("{byte:02X}")).collect();
    let (path, tag) = (wide(path), wide(&tag));
    let mut found = None;
    let mut failed = None;
    let mut catalog = 0;
    loop {
        // Each one is released by asking for the one after it.
        catalog =
            unsafe { CryptCATAdminEnumCatalogFromHash(catalogs.0, hash, None, Some(&mut catalog)) };
        if catalog == 0 {
            // No more list it, or none does; anything else is a failure.
            let error = unsafe { GetLastError() };
            if error != ERROR_NOT_FOUND {
                failed.get_or_insert(error.0);
            }
            // A catalog that could not be read may have verified it.
            return match failed {
                Some(code) => Err(code),
                None => Ok(found),
            };
        }
        let mut info = CATALOG_INFO {
            cbStruct: size_of::<CATALOG_INFO>() as u32,
            ..Default::default()
        };
        if let Err(error) = unsafe { CryptCATCatalogInfoFromContext(catalog, &mut info, 0) } {
            failed.get_or_insert(failure(error));
            continue;
        }
        let mut subject = WINTRUST_CATALOG_INFO {
            cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
            pcwszCatalogFilePath: PCWSTR(info.wszCatalogFile.as_ptr()),
            pcwszMemberTag: PCWSTR(tag.as_ptr()),
            pcwszMemberFilePath: PCWSTR(path.as_ptr()),
            hMemberFile: handle,
            pbCalculatedFileHash: hash.as_mut_ptr(),
            cbCalculatedFileHash: hash.len() as u32,
            hCatAdmin: catalogs.0,
            ..Default::default()
        };
        let signature = verified(
            WTD_CHOICE_CATALOG,
            WINTRUST_DATA_0 {
                pCatalog: &mut subject,
            },
            State::Catalog,
        );
        if signature.state.verified() {
            let _ = unsafe { CryptCATAdminReleaseCatalogContext(catalogs.0, catalog, 0) };
            return Ok(Some(signature));
        }
        found.get_or_insert(signature);
    }
}

/// Has Windows verify `subject`, offline: neither revocation nor missing
/// certificates are asked for over the network. `good` is what a signature
/// that holds is.
fn verified(
    choice: WINTRUST_DATA_UNION_CHOICE,
    subject: WINTRUST_DATA_0,
    good: State,
) -> Signature {
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: choice,
        Anonymous: subject,
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    // No window to ask anything on.
    let window = HWND(INVALID_HANDLE_VALUE.0);
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let result = HRESULT(unsafe { WinVerifyTrust(window, &mut action, (&raw mut data).cast()) });
    let state = state(result, good);
    if state == State::Unknown {
        crate::diagnostics::warn(
            "signature verification",
            crate::diagnostics::code(result.0 as u32),
        );
    }
    let signer = (state != State::Unsigned)
        .then(|| signer(data.hWVTStateData))
        .flatten();
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe { WinVerifyTrust(window, &mut action, (&raw mut data).cast()) };
    Signature { state, signer }
}

/// What a result of `WinVerifyTrust` says of the signature.
fn state(result: HRESULT, good: State) -> State {
    match result {
        S_OK => good,
        TRUST_E_NOSIGNATURE => State::Unsigned,
        TRUST_E_BAD_DIGEST => State::Modified,
        CERT_E_EXPIRED => State::Expired,
        CERT_E_UNTRUSTEDROOT
        | CERT_E_UNTRUSTEDTESTROOT
        | CERT_E_UNTRUSTEDCA
        | CERT_E_REVOKED
        | CRYPT_E_REVOKED
        | TRUST_E_SUBJECT_NOT_TRUSTED
        | TRUST_E_EXPLICIT_DISTRUST => State::Untrusted,
        // The chain stops at a certificate that is not on this computer.
        CERT_E_CHAINING => State::Unconfirmed,
        TRUST_E_PROVIDER_UNKNOWN
        | TRUST_E_ACTION_UNKNOWN
        | TRUST_E_SUBJECT_FORM_UNKNOWN
        | TRUST_E_SYSTEM_ERROR
        | CRYPT_E_FILE_ERROR
        | CRYPT_E_SECURITY_SETTINGS => State::Unknown,
        // The rest of what is said of signatures and certificates. Any other
        // failure is one of the check, not of the signature.
        _ => match result.0 as u32 {
            0x800b_0000..=0x800b_ffff | 0x8009_2000..=0x8009_3fff | 0x8009_6000..=0x8009_6fff => {
                State::Invalid
            }
            _ => State::Unknown,
        },
    }
}

/// Whom the certificate the file was signed with names.
fn signer(state: HANDLE) -> Option<Arc<str>> {
    if state.is_invalid() {
        return None;
    }
    let certificate = unsafe {
        let data = WTHelperProvDataFromStateData(state);
        if data.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(data, 0, false, 0).as_ref()?;
        if signer.csCertChain == 0 {
            return None;
        }
        signer.pasCertChain.as_ref()?.pCert
    };
    if certificate.is_null() {
        return None;
    }
    // Longer names than certificates hold (64 characters for either part).
    let mut name = [0u16; 256];
    unsafe {
        CertGetNameStringW(
            certificate,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            0,
            None,
            Some(&mut name),
        )
    };
    let name = from_wide(&name);
    let name = name.trim();
    (!name.is_empty()).then(|| name.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::path::{Path, PathBuf};

    /// A program's header as far as the directories, at `header`.
    fn program(header: u32, magic: u16, count: u32, table: [u32; 2]) -> Vec<u8> {
        let mut bytes = vec![0u8; header as usize + 24 + 240];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c..0x40].copy_from_slice(&header.to_le_bytes());
        let at = header as usize;
        bytes[at..at + 4].copy_from_slice(b"PE\0\0");
        bytes[at + 24..at + 26].copy_from_slice(&magic.to_le_bytes());
        let directories = at + 24 + if magic == 0x10b { 96 } else { 112 };
        bytes[directories - 4..directories].copy_from_slice(&count.to_le_bytes());
        for (i, value) in table.into_iter().enumerate() {
            let field = directories + 32 + i * 4;
            bytes[field..field + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    fn own(bytes: Vec<u8>) -> Option<bool> {
        has_signature(&mut Cursor::new(bytes)).unwrap()
    }

    #[test]
    fn the_header_tells_whether_a_program_carries_a_signature() {
        for magic in [0x10b, 0x20b] {
            assert_eq!(own(program(0x80, magic, 16, [9000, 512])), Some(true));
            assert_eq!(own(program(0x80, magic, 16, [0, 0])), Some(false));
            assert_eq!(own(program(0x80, magic, 4, [9000, 512])), Some(false));
            // A header beyond the part of the file read first.
            assert_eq!(own(program(0x2000, magic, 16, [9000, 512])), Some(true));
        }
        assert_eq!(own(program(0x80, 0x107, 16, [9000, 512])), None);
        assert_eq!(own(b"MZ".to_vec()), None);
        assert_eq!(own(b"#!/bin/sh".to_vec()), None);
        let mut cut = program(0x80, 0x20b, 16, [9000, 512]);
        cut.truncate(0x82);
        assert_eq!(own(cut), None);
    }

    #[test]
    fn only_what_is_said_of_the_signature_counts_against_it() {
        let state = |code| state(code, State::Embedded);
        assert_eq!(state(S_OK), State::Embedded);
        assert_eq!(state(TRUST_E_NOSIGNATURE), State::Unsigned);
        assert_eq!(state(TRUST_E_BAD_DIGEST), State::Modified);
        assert_eq!(state(CERT_E_EXPIRED), State::Expired);
        assert_eq!(state(CERT_E_UNTRUSTEDROOT), State::Untrusted);
        assert_eq!(state(CERT_E_CHAINING), State::Unconfirmed);
        assert_eq!(state(TRUST_E_MALFORMED_SIGNATURE), State::Invalid);
        assert_eq!(state(CERT_E_WRONG_USAGE), State::Invalid);
        for failure in [
            CRYPT_E_FILE_ERROR,
            TRUST_E_SUBJECT_FORM_UNKNOWN,
            E_OUTOFMEMORY,
            E_ACCESSDENIED,
        ] {
            assert_eq!(state(failure), State::Unknown);
        }
    }

    fn checked(path: &Path) -> Signature {
        match look(path.to_str().unwrap(), None, true) {
            Look::Checked(_, signature) => signature,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn windows_files_are_verified_and_a_changed_copy_is_not() {
        let system = PathBuf::from(crate::meta::windows_directory()).join("System32");
        let listed = checked(&system.join("cmd.exe"));
        assert!(listed.state.verified(), "{listed:?}");
        assert!(listed.signer.is_some());

        // The code integrity library carries its own signature: the boot
        // loader checks it before any catalog can be read. Every edition of
        // Windows has it, unlike winload.exe, which starts only a BIOS machine.
        let library = system.join("ci.dll");
        let looked = look(library.to_str().unwrap(), None, false);
        let Look::Whole(size) = looked else {
            panic!("{looked:?}");
        };
        assert!(size > 0);
        let dir = std::env::temp_dir().join(format!("argus-verify-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("copy.dll");
        std::fs::copy(&library, &copy).unwrap();
        let signed = checked(&copy);
        assert_eq!(signed.state, State::Embedded);
        assert!(signed.signer.is_some());

        // One byte of the DOS stub's text, which nothing runs.
        let mut bytes = std::fs::read(&copy).unwrap();
        bytes[0x4e] ^= 1;
        std::fs::write(&copy, bytes).unwrap();
        let changed = checked(&copy);
        assert_eq!(changed.state, State::Modified);
        assert_eq!(changed.signer, signed.signer, "whom it claims");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// What looking at a program file tells at once, without reading it
    /// through.
    fn told(path: &Path) -> (Stamp, Signature) {
        match look(path.to_str().unwrap(), None, false) {
            Look::Checked(stamp, signature) => (stamp, signature),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn only_a_file_no_catalog_lists_is_unsigned() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let file = File::open(&manifest).unwrap();
        assert_eq!(listed(manifest.to_str().unwrap(), &file), Ok(None));

        let dir =
            std::env::temp_dir().join(format!("argus-verify-unlisted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A small program without a signature, looked up and not listed.
        let small = dir.join("small.exe");
        std::fs::write(&small, program(0x80, 0x20b, 16, [0, 0])).unwrap();
        assert_eq!(told(&small).1, Signature::unnamed(State::Unsigned));

        // One too large to hash for the catalogs outside Windows' folder:
        // not looked up, so not known to be unsigned.
        let large = dir.join("large.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &large).unwrap();
        let file = OpenOptions::new().write(true).open(&large).unwrap();
        let size = file.metadata().unwrap().len().max(QUICK_HASH + 1);
        file.set_len(size).unwrap();
        drop(file);
        assert_eq!(told(&large).1, Signature::unnamed(State::Unknown));
        let Look::Checked(_, read) = look(large.to_str().unwrap(), None, true) else {
            panic!("not read through either");
        };
        assert_eq!(read.state, State::Unknown);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_program_just_built_is_unsigned_and_other_files_tell_nothing() {
        let own = std::env::current_exe().unwrap();
        let text = own.to_str().unwrap();
        let (stamp, signature) = told(&own);
        // A test build may be too large to look up in the catalogs.
        let state = if stamp.size > QUICK_HASH {
            State::Unknown
        } else {
            State::Unsigned
        };
        assert_eq!(signature, Signature::unnamed(state));
        assert!(matches!(look(text, Some(stamp), false), Look::Unchanged));
        let missing = own.with_file_name("missing.exe");
        for path in [
            missing.to_str().unwrap(),
            own.parent().unwrap().to_str().unwrap(),
            r"\\server\share\tool.exe",
        ] {
            assert!(matches!(look(path, None, true), Look::Unreadable), "{path}");
        }
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(matches!(
            look(manifest.to_str().unwrap(), None, true),
            Look::Unreadable
        ));
    }
}

#[cfg(test)]
mod fuzz {
    use argus_fuzz::Fuzz;

    /// The headers of programs on disk.
    #[test]
    fn fuzz_program_header() {
        let own = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        Fuzz::new("core-program-header", [own[..8192].to_vec()])
            .run(|bytes| drop(super::has_signature(&mut std::io::Cursor::new(bytes))));
    }
}
