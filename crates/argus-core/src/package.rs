//! Packaged (MSIX) apps go by their app's display name, as Start and Task
//! Manager show them: Windows Terminal is "Terminal" (终端 in Chinese), not its
//! executable's file description "Windows Terminal Host". The name comes from
//! the shell in the Windows display language, like Task Manager's.

use std::path::Path;
use std::sync::Arc;

use windows::Data::Xml::Dom::{IXmlNode, XmlDocument, XmlLoadSettings};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::util::{activate, from_wide, wide};

// Declared here instead of enabling a `windows` feature, which would rebuild the
// `windows` crate and everything sharing it. kernel32 has them since Windows 8.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetPackageFullName(process: HANDLE, length: *mut u32, name: PWSTR) -> u32;
    fn GetApplicationUserModelId(process: HANDLE, length: *mut u32, id: PWSTR) -> u32;
    fn GetPackagePathByFullName(name: PCWSTR, length: *mut u32, path: PWSTR) -> u32;
}

/// The package and app a process runs as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    /// `Family!AppId`, e.g. `Microsoft.WindowsTerminal_8wekyb3d8bbwe!App`.
    pub aumid: Box<str>,
    pub full_name: Box<str>,
}

/// A process's package identity, None for an unpackaged process (a few µs with a
/// `PROCESS_QUERY_LIMITED_INFORMATION` handle).
pub(crate) fn identity(process: HANDLE) -> Option<Identity> {
    // Room for PACKAGE_FULL_NAME_MAX_LENGTH and APPLICATION_USER_MODEL_ID_MAX_LENGTH.
    let mut full_name = [0u16; 256];
    let mut length = full_name.len() as u32;
    if unsafe { GetPackageFullName(process, &mut length, PWSTR(full_name.as_mut_ptr())) } != 0 {
        return None;
    }
    let mut aumid = [0u16; 256];
    let mut length = aumid.len() as u32;
    // Fails for a packaged process outside any app, e.g. a package's background task.
    if unsafe { GetApplicationUserModelId(process, &mut length, PWSTR(aumid.as_mut_ptr())) } != 0 {
        return None;
    }
    Some(Identity {
        aumid: from_wide(&aumid).into(),
        full_name: from_wide(&full_name).into(),
    })
}

/// The full name of the package an executable is installed in, from its path
/// (`…\WindowsApps\<full name>\…`): for a process whose identity cannot be
/// read, such as a packaged service running as LocalSystem under a standard
/// token. Task Manager, elevated, reads that identity and puts the service in
/// its app's row.
pub(crate) fn installed_in(path: &str) -> Option<&str> {
    let mut parts = path.split(['\\', '/']);
    while let Some(part) = parts.next() {
        if part.eq_ignore_ascii_case("WindowsApps") {
            let name = parts.next()?;
            // The executable is inside the package folder, not the folder itself.
            parts.next()?;
            return full_name_like(name).then_some(name);
        }
    }
    None
}

/// `Name_Version_Architecture_ResourceId_PublisherId`: the parts hold no `_`.
fn full_name_like(name: &str) -> bool {
    let fields: Vec<&str> = name.split('_').collect();
    let [package, version, arch, _resource, publisher] = fields[..] else {
        return false;
    };
    let numbers: Vec<&str> = version.split('.').collect();
    !package.is_empty()
        && numbers.len() == 4
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && ["x86", "x64", "arm", "arm64", "neutral"]
            .iter()
            .any(|a| arch.eq_ignore_ascii_case(a))
        && publisher.len() == 13
        && publisher.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// What the shell calls a packaged app, and which of its processes go by it.
#[derive(Debug, Default)]
pub struct AppMeta {
    /// The display name, in the Windows display language.
    pub name: Option<Arc<str>>,
    /// The manifest's `Executable`, lowercase with backslashes, relative to the package.
    executable: Option<Box<str>>,
    /// Start lists the app: its manifest does not set `AppListEntry="none"`,
    /// as shell parts such as Start, Search and the lock screen do.
    pub listed: bool,
}

impl AppMeta {
    /// The name for this app's process running `path`. Only the app's own
    /// executable goes by it; helpers that inherit the identity (a terminal's
    /// console host, a background task host) keep their descriptions.
    pub fn name_for(&self, path: Option<&str>) -> Option<Arc<str>> {
        let (name, executable) = (self.name.as_ref()?, self.executable.as_deref()?);
        let path = path?.replace('/', "\\").to_lowercase();
        let own = path == executable
            || path
                .strip_suffix(executable)
                .is_some_and(|rest| rest.ends_with('\\'));
        own.then(|| name.clone())
    }
}

/// Resolves an app's name and executable; needs COM on the calling thread.
pub(crate) fn resolve(identity: &Identity) -> AppMeta {
    let Some(name) = display_name(&identity.aumid) else {
        // Not an app the shell knows: e.g. the per-package IDs of Runtime Broker.
        return AppMeta::default();
    };
    let app = identity.aumid.split_once('!').map_or("", |(_, app)| app);
    let entry = manifest(&identity.full_name)
        .and_then(|xml| application(&xml, app))
        .unwrap_or_default();
    AppMeta {
        executable: entry.executable,
        listed: entry.listed,
        name: Some(name.into()),
    }
}

/// The app's name in the shell's Applications folder, where Start lists apps.
/// It also knows apps hidden from Start (Search, the lock screen).
fn display_name(aumid: &str) -> Option<String> {
    let path = wide(&format!(r"shell:AppsFolder\{aumid}"));
    let item: IShellItem =
        unsafe { SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None) }.ok()?;
    let raw = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
    let name = unsafe { raw.to_string() };
    unsafe { CoTaskMemFree(Some(raw.0.cast_const().cast())) };
    let name = name.ok()?.trim().to_owned();
    (!name.is_empty() && name != aumid).then_some(name)
}

fn attribute(node: &IXmlNode, name: &str) -> String {
    node.Attributes()
        .and_then(|attributes| attributes.GetNamedItem(&HSTRING::from(name)))
        .and_then(|value| value.InnerText())
        .map(|value| value.to_string_lossy())
        .unwrap_or_default()
}

/// What a package's manifest says of one of its apps.
#[derive(Debug, Default, PartialEq, Eq)]
struct Application {
    /// `Executable`, lowercase with backslashes.
    executable: Option<Box<str>>,
    /// `VisualElements` does not set `AppListEntry="none"`.
    listed: bool,
}

/// The installed package's `AppxManifest.xml`.
fn manifest(full_name: &str) -> Option<String> {
    let name = wide(full_name);
    let mut path = vec![0u16; 512];
    let mut length = path.len() as u32;
    let mut status = unsafe {
        GetPackagePathByFullName(PCWSTR(name.as_ptr()), &mut length, PWSTR(path.as_mut_ptr()))
    };
    if status == 122 && (length as usize) > path.len() && length < 32_768 {
        // ERROR_INSUFFICIENT_BUFFER: `length` is the size needed.
        path.resize(length as usize, 0);
        status = unsafe {
            GetPackagePathByFullName(PCWSTR(name.as_ptr()), &mut length, PWSTR(path.as_mut_ptr()))
        };
    }
    if status != 0 {
        return None;
    }
    std::fs::read_to_string(Path::new(&from_wide(&path)).join("AppxManifest.xml")).ok()
}

/// The app `app` in the manifest `xml`.
fn application(xml: &str, app: &str) -> Option<Application> {
    // Not `XmlDocument::new()`: its process-wide factory cache outlives the
    // apartment of a metadata store that has been dropped (`util::activate`).
    let document = activate::<XmlDocument>().ok()?;
    let settings = activate::<XmlLoadSettings>().ok()?;
    settings.SetProhibitDtd(true).ok()?;
    settings.SetResolveExternals(false).ok()?;
    document
        .LoadXmlWithSettings(
            &HSTRING::from(xml.trim_start_matches('\u{feff}')),
            &settings,
        )
        .ok()?;
    let apps = document
        .SelectNodes(&HSTRING::from(
            "/*[local-name()='Package']/*[local-name()='Applications']/*[local-name()='Application']",
        ))
        .ok()?;
    let node = apps.into_iter().find(|node| attribute(node, "Id") == app)?;
    let executable = attribute(&node, "Executable")
        .trim()
        .replace('/', "\\")
        .to_lowercase();
    // `uap:VisualElements` in today's manifests, `VisualElements` in older ones.
    let listed = node
        .SelectSingleNode(&HSTRING::from("*[local-name()='VisualElements']"))
        .ok()
        .is_some_and(|visual| {
            !attribute(&visual, "AppListEntry")
                .trim()
                .eq_ignore_ascii_case("none")
        });
    Some(Application {
        executable: (!executable.is_empty()).then(|| executable.into()),
        listed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_apps_own_executable_goes_by_its_name() {
        let app = AppMeta {
            name: Some("App".into()),
            executable: Some(r"app\main.exe".into()),
            listed: true,
        };
        let root = r"C:\Program Files\WindowsApps\Example_1.0.0.0_x64__abc";
        let named = |path: &str| app.name_for(Some(path)).is_some();
        assert!(named(&format!(r"{root}\app\main.exe")));
        assert!(named(&format!(r"{root}/APP/Main.exe")));
        assert!(!named(&format!(r"{root}\app\helper.exe")));
        assert!(!named(&format!(r"{root}\app\notmain.exe")));
        assert!(!named(&format!(r"{root}\main.exe")));
        assert!(app.name_for(None).is_none());
        let unnamed = AppMeta {
            name: None,
            executable: Some("main.exe".into()),
            listed: true,
        };
        assert!(unnamed.name_for(Some(r"C:\main.exe")).is_none());
    }

    #[test]
    fn a_package_folder_names_the_package() {
        let full = "Contoso.Notes_1.2.30.0_x64__8wekyb3d8bbwe";
        let installed = |path: &str| installed_in(path).map(str::to_owned);
        assert_eq!(
            installed(&format!(r"C:\Program Files\WindowsApps\{full}\app\svc.exe")),
            Some(full.to_owned())
        );
        assert_eq!(
            installed(&format!(r"\\?\D:\windowsapps\{full}\svc.exe")),
            Some(full.to_owned())
        );
        let bundle = "Contoso.Notes_1.2.30.0_neutral_~_8wekyb3d8bbwe";
        assert_eq!(
            installed(&format!(r"C:\Program Files\WindowsApps\{bundle}\svc.exe")),
            Some(bundle.to_owned())
        );
        // Not a package folder, or no executable inside one.
        assert_eq!(
            installed(r"C:\Program Files\WindowsApps\Deleted\svc.exe"),
            None
        );
        assert_eq!(
            installed(r"C:\Program Files\WindowsApps\Contoso.Notes_8wekyb3d8bbwe\svc.exe"),
            None
        );
        assert_eq!(
            installed(&format!(r"C:\Program Files\WindowsApps\{full}")),
            None
        );
        assert_eq!(
            installed(&format!(r"C:\Program Files\Contoso\{full}\svc.exe")),
            None
        );
        assert_eq!(
            installed(r"C:\Program Files\WindowsApps\Contoso_1.0.0_x64__8wekyb3d8bbwe\a.exe"),
            None
        );
    }

    #[test]
    fn the_manifest_tells_which_apps_start_lists() {
        let xml = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>
<Package xmlns=\"http://schemas.microsoft.com/appx/manifest/foundation/windows10\"
    xmlns:uap=\"http://schemas.microsoft.com/appx/manifest/uap/windows10\">
  <Applications>
    <Application Id=\"App\" Executable=\"App/Main.exe\">
      <uap:VisualElements DisplayName=\"Contoso\" />
    </Application>
    <Application Id=\"Shell\" Executable=\"Shell.exe\">
      <uap:VisualElements DisplayName=\"Shell\" AppListEntry=\"none\" />
    </Application>
    <Application Id=\"Default\" Executable=\"Default.exe\">
      <VisualElements DisplayName=\"Default\" AppListEntry=\"default\" />
    </Application>
    <Application Id=\"Headless\" Executable=\"\" />
  </Applications>
</Package>";
        // The XML parser is a Windows Runtime class: it needs an apartment.
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            )
        };
        let entry = |app| application(xml, app);
        assert_eq!(
            entry("App"),
            Some(Application {
                executable: Some(r"app\main.exe".into()),
                listed: true,
            })
        );
        assert_eq!(entry("Shell").map(|a| a.listed), Some(false));
        assert_eq!(entry("Default").map(|a| a.listed), Some(true));
        assert_eq!(entry("Headless"), Some(Application::default()));
        assert_eq!(entry("Missing"), None);
    }
}
