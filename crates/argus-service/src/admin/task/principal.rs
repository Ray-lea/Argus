//! Task Scheduler may expose a friendly account name through IPrincipal
//! even when the registered task stores a SID. Use the latter only on
//! ERROR_NONE_MAPPED. The caller still compares it to the exact grant SID.
use super::{BSTR, Interface, Result, security};
use windows::Data::Xml::Dom::{XmlDocument, XmlLoadSettings};
use windows::Win32::Foundation::ERROR_NONE_MAPPED;
use windows::Win32::System::WinRT::RoActivateInstance;
use windows::core::{HSTRING, RuntimeName};

pub(super) fn resolve(user: &BSTR, xml: impl FnOnce() -> Option<BSTR>) -> Result<String> {
    let name = String::from_utf16(user).map_err(|_| 13u32)?;
    if name.is_empty() || name.contains('\0') {
        return Err(13);
    }
    resolve_with(security::account_sid(&name), xml)
}

fn resolve_with(lookup: Result<String>, xml: impl FnOnce() -> Option<BSTR>) -> Result<String> {
    match lookup {
        Err(code) if code == ERROR_NONE_MAPPED.0 => {
            xml().and_then(|raw| registered_sid(&raw)).ok_or(code)
        }
        result => result,
    }
}

// Keep activation factories within the scheduler's COM apartment.
fn create<T: Interface + RuntimeName>() -> Option<T> {
    unsafe { RoActivateInstance(&HSTRING::from(T::NAME)) }
        .ok()?
        .cast()
        .ok()
}

fn registered_sid(raw: &BSTR) -> Option<String> {
    if raw.len() > 64 * 1024 {
        return None;
    }
    let doc = create::<XmlDocument>()?;
    let settings = create::<XmlLoadSettings>()?;
    settings.SetProhibitDtd(true).ok()?;
    settings.SetResolveExternals(false).ok()?;
    doc.LoadXmlWithSettings(&HSTRING::from_wide(raw), &settings)
        .ok()?;
    // Only a single, unambiguous principal in the task namespace. Never
    // derive an identity from the task name, author, action or its folder.
    let ns = "http://schemas.microsoft.com/windows/2004/02/mit/task";
    let path = ["Task", "Principals", "Principal", "UserId"]
        .iter()
        .map(|tag| format!("/*[local-name()='{tag}' and namespace-uri()='{ns}']"))
        .collect::<String>();
    let mut nodes = doc.SelectNodes(&HSTRING::from(path)).ok()?.into_iter();
    let node = nodes.next()?;
    if nodes.next().is_some() {
        return None;
    }
    let sid = String::from_utf16(&node.InnerText().ok()?).ok()?;
    security::validate_sid(&sid).ok()?;
    Some(sid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    #[test]
    fn unmapped_name_requires_the_registered_user_sid() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.unwrap();
        let _apartment = super::super::Apartment(true);
        let expected = "S-1-5-21-1-2-3-1001";
        let another = "S-1-5-21-1-2-3-1002";
        let xml = |id| BSTR::from(super::super::xml(id, Path::new(r"C:\Contoso\app.exe")));
        assert_eq!(
            resolve_with(Err(1332), || Some(xml(expected))).as_deref(),
            Ok(expected)
        );
        assert_eq!(
            resolve_with(Err(1332), || Some(xml(another))).as_deref(),
            Ok(another)
        );
        assert_eq!(
            resolve_with(Ok(another.into()), || panic!()).as_deref(),
            Ok(another)
        );
        assert_eq!(resolve_with(Err(5), || panic!()), Err(5));
        assert_eq!(resolve_with(Err(1332), || None), Err(1332));
        for invalid in ["S-1-5-18", "Owner", ""] {
            assert_eq!(resolve_with(Err(1332), || Some(xml(invalid))), Err(1332));
        }
        let duplicate = xml(expected)
            .display()
            .to_string()
            .replace("</UserId>", &format!("</UserId><UserId>{another}</UserId>"));
        assert_eq!(registered_sid(&BSTR::from(duplicate)), None);
        assert_eq!(registered_sid(&BSTR::from("<Task/>")), None);
    }

    #[test]
    #[ignore = "uses only a temporary registration on a disposable Windows VM"]
    fn vm_registered_sid() {
        assert_eq!(std::env::var("ARGUS_VM_TEST").as_deref(), Ok("1"));
        let scheduler = super::super::Scheduler::new().unwrap();
        let sid = security::current_sid().unwrap();
        let id = format!("dev.argus.taskmanager.test.sid-{}", std::process::id());
        let image = std::env::current_exe().unwrap();
        assert!(!scheduler.exists(&id, &sid).unwrap());
        scheduler.register(&id, &sid, &image).unwrap();
        let result = (|| {
            let task = scheduler.get(&id, &sid)?;
            let owner = resolve_with(Err(1332), || unsafe { task.Xml().ok() })?;
            super::super::checked(&id, &sid, &image)?;
            Ok::<_, u32>(owner == sid)
        })();
        scheduler.remove(&id, &sid).unwrap();
        assert_eq!(result, Ok(true));
    }
}
