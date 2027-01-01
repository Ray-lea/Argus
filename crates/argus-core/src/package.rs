//! Packaged (MSIX) apps go by their app's display name, as Start and Task
//! Manager show them: Windows Terminal is "Terminal" (终端 in Chinese), not its
//! executable's file description "Windows Terminal Host". The name comes from
//! the shell in the Windows display language, like Task Manager's.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::Data::Xml::Dom::{IXmlNode, XmlDocument, XmlLoadSettings};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::util::{activate, from_wide, wide};

const FOLDERID_SYSTEM: &str = "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}";
const FOLDERID_SYSTEM_X86: &str = "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}";
const FOLDERID_WINDOWS: &str = "{F38BF404-1D43-42F2-9305-67DE0B28FC23}";
const FOLDERID_PROGRAM_FILES_X64: &str = "{6D809377-6AF0-444B-8957-A3773F02200E}";
const FOLDERID_PROGRAM_FILES_X86: &str = "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}";

/// Normalized installation folders used to build Known-Folder AUMIDs for
/// unpackaged desktop executables.
#[derive(Debug, Default, Clone)]
pub(crate) struct DesktopRoots {
    windows: String,
    program_files: String,
    program_files_x86: String,
}

impl DesktopRoots {
    pub(crate) fn new(windows: &str, program_files: &str, program_files_x86: &str) -> Self {
        let folder = |path: &str| {
            path.trim_end_matches(['\\', '/'])
                .replace('/', "\\")
                .to_lowercase()
        };
        Self {
            windows: folder(windows),
            program_files: folder(program_files),
            program_files_x86: folder(program_files_x86),
        }
    }

    pub(crate) fn current(windows_dir: &str) -> Self {
        let variable = |name: &str| std::env::var(name).unwrap_or_default();
        let program_files =
            std::env::var("ProgramW6432").unwrap_or_else(|_| variable("ProgramFiles"));
        Self::new(windows_dir, &program_files, &variable("ProgramFiles(x86)"))
    }
}

// Declared here instead of enabling a `windows` feature, which would rebuild the
// `windows` crate and everything sharing it. kernel32 has them since Windows 8.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetPackageFullName(process: HANDLE, length: *mut u32, name: PWSTR) -> u32;
    fn GetApplicationUserModelId(process: HANDLE, length: *mut u32, id: PWSTR) -> u32;
    fn GetPackagePathByFullName(name: PCWSTR, length: *mut u32, path: PWSTR) -> u32;
}

/// The package and optional app a process runs as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    /// `Family!AppId`, e.g. `Microsoft.WindowsTerminal_8wekyb3d8bbwe!App`,
    /// or `None` for a packaged process outside any app (such as a background
    /// task host without an AUMID or a packaged service identified by path).
    pub aumid: Option<Box<str>>,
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
    // Fails for a packaged process outside any app, e.g. a package's background
    // task; keep the package full name so it can still group with its family.
    let aumid =
        (unsafe { GetApplicationUserModelId(process, &mut length, PWSTR(aumid.as_mut_ptr())) }
            == 0)
            .then(|| from_wide(&aumid).into());
    Some(Identity {
        aumid,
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

/// `Name_PublisherId`, which the package's versions share.
fn family_name(full_name: &str) -> Option<String> {
    let (package, _) = full_name.split_once('_')?;
    let (_, publisher) = full_name.rsplit_once('_')?;
    Some(format!("{package}_{publisher}"))
}

/// What the shell calls a packaged app, and which of its processes go by it.
#[derive(Debug, Default, Clone)]
pub struct AppMeta {
    pub artwork: Option<Arc<crate::artwork::Artwork>>,
    pub(crate) retry_at: Option<std::time::Instant>,
    pub(crate) retries: u8,
    /// The display name, in the Windows display language.
    pub name: Option<Arc<str>>,
    /// The manifest's `Executable`, lowercase with backslashes, relative to the package.
    executable: Option<Box<str>>,
    /// Start lists the app: its manifest does not set `AppListEntry="none"`,
    /// as shell parts such as Start, Search and the lock screen do.
    pub listed: bool,
    /// Number of Start-listed `<Application>` entries (`AppListEntry != "none"`)
    /// declared in the package's `AppxManifest.xml`. Matches Task Manager's
    /// `StateRepositoryApplicationInfoProvider::GetAppCountForAppUserModelId`.
    pub package_apps: Option<u16>,
}

impl AppMeta {
    pub(crate) fn has_executable(&self) -> bool {
        self.executable.is_some()
    }

    /// Only the app's own executable gets the application's name and
    /// artwork. Helpers can inherit its AUMID but have their own identity.
    pub(crate) fn for_executable(&self, path: Option<&str>) -> Option<&Self> {
        self.owns(path).then_some(self)
    }

    /// The app's artwork for an executable of its package that has no icon of
    /// its own, such as the program a packaged launcher starts.
    pub(crate) fn artwork_within(
        &self,
        full_name: &str,
        path: Option<&str>,
    ) -> Option<Arc<crate::artwork::Artwork>> {
        installed_in(path?)
            .filter(|package| package.eq_ignore_ascii_case(full_name))
            .and(self.artwork.clone())
    }

    fn owns(&self, path: Option<&str>) -> bool {
        let (Some(path), Some(executable)) = (path, self.executable.as_deref()) else {
            return false;
        };
        let path = path.replace('/', "\\").to_lowercase();
        path == executable
            || path
                .strip_suffix(executable)
                .is_some_and(|rest| rest.ends_with('\\'))
    }
}

/// Resolves an app's name, executable, and its package's listed app count;
/// needs COM on the calling thread.
pub(crate) fn resolve_with(
    identity: &Identity,
    artwork: impl FnOnce(&IShellItem) -> Option<Arc<crate::artwork::Artwork>>,
) -> AppMeta {
    let item = identity.aumid.as_deref().and_then(shell_item);
    let name = item
        .as_ref()
        .and_then(|i| display_name(i, identity.aumid.as_deref()?));
    let app = item.as_ref().and_then(|_| {
        identity
            .aumid
            .as_deref()?
            .split_once('!')
            .map(|(_, app)| app)
    });
    let manifest_info = manifest(&identity.full_name).and_then(|xml| manifest_apps(&xml, app));
    let (package_apps, only, entry) = match manifest_info {
        Some(info) => (
            Some(info.listed_count),
            info.only,
            info.entry.unwrap_or_default(),
        ),
        None => (None, None, Application::default()),
    };
    // A process outside any app belongs to the package's only one, if it has
    // just one; its name stays its own.
    let shown = if identity.aumid.is_none() {
        family_name(&identity.full_name)
            .zip(only)
            .and_then(|(family, app)| shell_item(&format!("{family}!{app}")))
    } else {
        item.filter(|_| entry.executable.is_some())
    };
    AppMeta {
        retry_at: None,
        retries: 0,
        artwork: shown.as_ref().and_then(artwork),
        executable: entry.executable,
        listed: entry.listed,
        name: name.map(Into::into),
        package_apps,
    }
}

/// The app's name in the shell's Applications folder, where Start lists apps.
/// It also knows apps hidden from Start (Search, the lock screen).
pub(crate) fn shell_item(aumid: &str) -> Option<IShellItem> {
    let path = wide(&format!(r"shell:AppsFolder\{aumid}"));
    unsafe { SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None) }.ok()
}

fn display_name(item: &IShellItem, aumid: &str) -> Option<String> {
    let raw = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
    let name = unsafe { raw.to_string() };
    unsafe { CoTaskMemFree(Some(raw.0.cast_const().cast())) };
    let name = name.ok()?.trim().to_owned();
    (!name.is_empty() && name.to_lowercase() != aumid.to_lowercase()).then_some(name)
}

/// Start's localized display name for an unpackaged local desktop executable
/// registered in `shell:AppsFolder` (for example `File Explorer` for
/// `%SystemRoot%\explorer.exe` or a Start Menu shortcut's display name);
/// needs COM on the calling thread.
#[cfg(test)]
pub(crate) fn desktop_display_name(path: &str, roots: &DesktopRoots) -> Option<String> {
    desktop_item(path, roots).map(|(name, _)| name)
}

pub(crate) fn desktop_item(path: &str, roots: &DesktopRoots) -> Option<(String, IShellItem)> {
    let aumid = desktop_aumid(path, roots)?;
    let item = shell_item(&aumid)?;
    Some((display_name(&item, &aumid)?, item))
}

/// Maps a local unpackaged `.exe` path to the AppUserModelID under which
/// `shell:AppsFolder` indexes path-identified desktop apps.
fn desktop_aumid(path: &str, roots: &DesktopRoots) -> Option<String> {
    let trimmed = path.trim();
    let local = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix(r"\??\"))
        .unwrap_or(trimmed);
    let bytes = local.as_bytes();
    if bytes.len() < 4
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || (bytes[2] != b'\\' && bytes[2] != b'/')
        || installed_in(local).is_some()
    {
        return None;
    }
    let lower = local.replace('/', "\\").to_lowercase();
    if !lower.ends_with(".exe") {
        return None;
    }
    let under = |root: &str| -> Option<&str> {
        (!root.is_empty())
            .then(|| lower.strip_prefix(root)?.strip_prefix('\\'))
            .flatten()
            .filter(|rest| !rest.is_empty())
    };
    if let Some(rel) = under(&roots.windows) {
        if rel == "explorer.exe" {
            return Some("Microsoft.Windows.Explorer".to_owned());
        }
        if let Some(sys) = rel.strip_prefix(r"system32\") {
            return (!sys.is_empty()).then(|| format!(r"{FOLDERID_SYSTEM}\{sys}"));
        }
        if let Some(wow) = rel.strip_prefix(r"syswow64\") {
            return (!wow.is_empty()).then(|| format!(r"{FOLDERID_SYSTEM_X86}\{wow}"));
        }
        return Some(format!(r"{FOLDERID_WINDOWS}\{rel}"));
    }
    if let Some(rel) = under(&roots.program_files_x86) {
        return Some(format!(r"{FOLDERID_PROGRAM_FILES_X86}\{rel}"));
    }
    if let Some(rel) = under(&roots.program_files) {
        return Some(format!(r"{FOLDERID_PROGRAM_FILES_X64}\{rel}"));
    }
    Some(lower)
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

/// The folder a package is installed in, as Windows has it.
fn folder(full_name: &str) -> Option<PathBuf> {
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
    Some(from_wide(&path).into())
}

/// The installed package's `AppxManifest.xml`.
fn manifest(full_name: &str) -> Option<String> {
    std::fs::read_to_string(folder(full_name)?.join("AppxManifest.xml")).ok()
}

/// A package that was signed when Windows installed it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Signed {
    /// The publisher's name for display, when the manifest gives it as text.
    pub publisher: Option<Arc<str>>,
}

/// The signed package the file at `path` belongs to. Windows keeps the
/// signature it verified in the package's folder; a package registered from
/// a developer's folder has none.
pub(crate) fn signed(path: &str) -> Option<Signed> {
    let folder = folder(installed_in(path)?)?;
    // A folder that only looks like a package's holds none of its files.
    // Packages on other drives are reached through links.
    let within = within(Path::new(path), &folder)
        || std::fs::canonicalize(path)
            .ok()
            .zip(std::fs::canonicalize(&folder).ok())
            .is_some_and(|(path, folder)| within(&path, &folder));
    if !within || !folder.join("AppxSignature.p7x").is_file() {
        return None;
    }
    let publisher = std::fs::read_to_string(folder.join("AppxManifest.xml"))
        .ok()
        .and_then(|xml| publisher(&xml));
    Some(Signed { publisher })
}

fn within(path: &Path, folder: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(folder))
}

/// The `PublisherDisplayName` of the manifest `xml`, unless it names a
/// resource. Read as text: the parser `application` uses needs an apartment,
/// and files are looked at on any thread.
fn publisher(xml: &str) -> Option<Arc<str>> {
    let (_, rest) = xml.split_once("<PublisherDisplayName>")?;
    let (name, _) = rest.split_once("</PublisherDisplayName>")?;
    let name = name
        .trim()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    (!name.is_empty() && !name.starts_with("ms-resource:")).then(|| name.into())
}

/// Summary of the `<Applications>` section of a package's `AppxManifest.xml`.
#[derive(Debug, Default, PartialEq, Eq)]
struct ManifestApps {
    /// Count of `<Application>` entries with `VisualElements` and
    /// `AppListEntry != "none"`.
    listed_count: u16,
    /// The `Id` of the listed app, when there is just one.
    only: Option<Box<str>>,
    /// Details of the requested `Id`, when asked for and present.
    entry: Option<Application>,
}

/// Parses `<Applications>` from `xml`, counting Start-listed apps and
/// optionally locating `app` by `Id`.
fn manifest_apps(xml: &str, app: Option<&str>) -> Option<ManifestApps> {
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
    let mut listed_count: u16 = 0;
    let mut only = None;
    let mut entry = None;
    for node in apps {
        // `uap:VisualElements` in today's manifests, `VisualElements` in older ones.
        let listed = node
            .SelectSingleNode(&HSTRING::from("*[local-name()='VisualElements']"))
            .ok()
            .is_some_and(|visual| {
                !attribute(&visual, "AppListEntry")
                    .trim()
                    .eq_ignore_ascii_case("none")
            });
        if listed {
            listed_count = listed_count.saturating_add(1);
            only = (listed_count == 1).then(|| attribute(&node, "Id").into());
        }
        if entry.is_none()
            && let Some(target) = app
            && attribute(&node, "Id") == target
        {
            let executable = attribute(&node, "Executable")
                .trim()
                .replace('/', "\\")
                .to_lowercase();
            entry = Some(Application {
                executable: (!executable.is_empty()).then(|| executable.into()),
                listed,
            });
        }
    }
    Some(ManifestApps {
        listed_count,
        only,
        entry,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_apps_own_executable_goes_by_its_name() {
        let app = AppMeta {
            artwork: None,
            retry_at: None,
            retries: 0,
            name: Some("App".into()),
            executable: Some(r"app\main.exe".into()),
            listed: true,
            package_apps: Some(1),
        };
        let root = r"C:\Program Files\WindowsApps\Example_1.0.0.0_x64__abc";
        let named = |path: &str| {
            app.for_executable(Some(path))
                .and_then(|a| a.name.as_ref())
                .is_some()
        };
        assert!(named(&format!(r"{root}\app\main.exe")));
        assert!(named(&format!(r"{root}/APP/Main.exe")));
        assert!(!named(&format!(r"{root}\app\helper.exe")));
        assert!(!named(&format!(r"{root}\app\notmain.exe")));
        assert!(!named(&format!(r"{root}\main.exe")));
        assert!(app.for_executable(None).is_none());
        let unnamed = AppMeta {
            artwork: None,
            retry_at: None,
            retries: 0,
            name: None,
            executable: Some("main.exe".into()),
            listed: true,
            package_apps: Some(1),
        };
        let own = unnamed.for_executable(Some(r"C:\main.exe")).unwrap();
        assert!(own.name.is_none());
        assert!(unnamed.for_executable(Some(r"C:\helper.exe")).is_none());
    }

    #[test]
    fn only_executables_inside_the_package_may_take_the_apps_artwork() {
        let full = "Contoso.Notes_1.2.30.0_x64__8wekyb3d8bbwe";
        let app = AppMeta {
            artwork: Some(Default::default()),
            ..Default::default()
        };
        let takes = |path: &str| app.artwork_within(full, Some(path)).is_some();
        let root = r"C:\Program Files\WindowsApps";
        assert!(takes(&format!(r"{root}\{full}\app\root.exe")));
        assert!(takes(&format!(r"{root}\{}\root.exe", full.to_uppercase())));
        assert!(!takes(r"C:\Windows\System32\RuntimeBroker.exe"));
        assert!(!takes(&format!(
            r"{root}\Contoso.Other_1.0.0.0_x64__8wekyb3d8bbwe\root.exe"
        )));
        assert!(app.artwork_within(full, None).is_none());
        assert_eq!(
            family_name(full).as_deref(),
            Some("Contoso.Notes_8wekyb3d8bbwe")
        );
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
    fn the_manifest_names_the_publisher() {
        let named = |name: &str| {
            publisher(&format!(
                "<Properties>\n<PublisherDisplayName>{name}</PublisherDisplayName></Properties>"
            ))
        };
        assert_eq!(named("Contoso Ltd.").as_deref(), Some("Contoso Ltd."));
        assert_eq!(
            named(" Fabrikam &amp; Co ").as_deref(),
            Some("Fabrikam & Co")
        );
        assert_eq!(named("&amp;lt;").as_deref(), Some("&lt;"));
        assert_eq!(named("ms-resource:Publisher"), None);
        assert_eq!(named(""), None);
        assert_eq!(publisher("<Properties />"), None);
    }

    #[test]
    fn a_folder_named_like_a_package_is_not_one() {
        let path = r"C:\Program Files\WindowsApps\Contoso.Notes_1.2.30.0_x64__8wekyb3d8bbwe\a.exe";
        assert!(installed_in(path).is_some());
        assert_eq!(signed(path), None);
        let folder = Path::new(r"C:\Apps\Contoso");
        assert!(within(Path::new(r"c:\apps\contoso\bin\a.exe"), folder));
        assert!(!within(Path::new(r"C:\Apps\Contoso.Other\a.exe"), folder));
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
        let entry = |app| manifest_apps(xml, Some(app)).and_then(|m| m.entry);
        assert_eq!(manifest_apps(xml, None).map(|m| m.listed_count), Some(2));
        // Two apps to choose from; one, once the other is not listed.
        let only = |xml: &str| manifest_apps(xml, None).and_then(|m| m.only);
        assert_eq!(only(xml), None);
        assert_eq!(
            only(&xml.replace("\"default\"", "\"none\"")).as_deref(),
            Some("App")
        );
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

    #[test]
    fn desktop_paths_map_to_shell_apps_folder_ids() {
        let roots = DesktopRoots::new(
            r"C:\Windows\",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
        );
        let aumid = |path: &str| desktop_aumid(path, &roots);
        assert_eq!(
            aumid(r"C:\Windows\explorer.exe").as_deref(),
            Some("Microsoft.Windows.Explorer")
        );
        assert_eq!(
            aumid(r"\\?\c:/WINDOWS/Explorer.EXE").as_deref(),
            Some("Microsoft.Windows.Explorer")
        );
        assert_eq!(
            aumid(r"C:\Windows\System32\cmd.exe").as_deref(),
            Some(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cmd.exe")
        );
        assert_eq!(
            aumid(r"C:\Windows\SysWOW64\WindowsPowerShell\v1.0\powershell.exe").as_deref(),
            Some(r"{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}\windowspowershell\v1.0\powershell.exe")
        );
        assert_eq!(
            aumid(r"C:\Windows\regedit.exe").as_deref(),
            Some(r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\regedit.exe")
        );
        assert_eq!(
            aumid(r"C:\Program Files\Contoso\App\contoso.exe").as_deref(),
            Some(r"{6D809377-6AF0-444B-8957-A3773F02200E}\contoso\app\contoso.exe")
        );
        assert_eq!(
            aumid(r"C:\Program Files (x86)\Contoso\legacy.exe").as_deref(),
            Some(r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\contoso\legacy.exe")
        );
        assert_eq!(
            aumid(r"D:\Portable\Contoso\client.exe").as_deref(),
            Some(r"d:\portable\contoso\client.exe")
        );
        // Packaged, device, UNC and non-executable paths do not query desktop AUMIDs.
        assert_eq!(
            aumid(
                r"C:\Program Files\WindowsApps\Contoso.Notes_1.2.30.0_x64__8wekyb3d8bbwe\app.exe"
            ),
            None
        );
        assert_eq!(
            aumid(r"\\?\GLOBALROOT\Device\HarddiskVolume3\Windows\explorer.exe"),
            None
        );
        assert_eq!(aumid(r"\\server\share\tool.exe"), None);
        assert_eq!(aumid(r"C:\Windows\System32\kernel32.dll"), None);
    }

    #[test]
    fn explorer_resolves_its_apps_folder_display_name() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            )
        };
        let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let roots = DesktopRoots::current(&system_root);
        let explorer = format!(r"{system_root}\explorer.exe");
        let name = desktop_display_name(&explorer, &roots);
        assert!(name.as_deref().is_some_and(|s| !s.is_empty()));
        assert_eq!(
            desktop_display_name(r"C:\NonExistent\Contoso\missing.exe", &roots),
            None
        );
    }
}
