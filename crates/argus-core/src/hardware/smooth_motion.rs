//! A driver presentation provider can terminate the process before a Direct3D
//! call returns (#357). Both the renderer and the capability probe must check
//! the same application profile before either of them enters the driver.
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::sync::OnceLock;

use windows::core::{s, w};

use super::vendor_gpu::Library;

const NVIDIA: u32 = 0x10de;

/// Whether Direct3D needs the isolated presentation path for this vendor.
/// This does not affect kernel counters or sensors.
pub fn smooth_motion_enabled(vendor_id: u32) -> bool {
    static ACTIVE: OnceLock<bool> = OnceLock::new();
    if vendor_id != NVIDIA {
        return false;
    }
    *ACTIVE.get_or_init(|| {
        let active = crate::diagnostics::startup_phase("gpu.smooth-motion", read_profile);
        match active {
            Some(true) => log::info!(target: "argus::gpu", "NVIDIA Smooth Motion active; skipping NVIDIA Direct3D capability queries"),
            None => log::info!(target: "argus::gpu", "NVIDIA driver profile unavailable; keeping normal Direct3D selection"),
            Some(false) => {}
        }
        active.unwrap_or(false)
    })
}

// https://github.com/Orbmu2k/nvidiaProfileInspector/blob/master/nvidiaProfileInspector/CustomSettingNames.xml
// A missing API mask allows all APIs, an explicit zero allows none.
const SMOOTH_MOTION: u32 = 0xb0d3_84c0;
const ENABLED_APIS: u32 = 0xb0cc_0875;
const D3D12: u32 = 1;
const D3D11: u32 = 2;

fn affects_direct3d(mut get: impl FnMut(u32) -> Option<u32>) -> bool {
    get(SMOOTH_MOTION) == Some(1)
        && get(ENABLED_APIS).is_none_or(|mask| mask & (D3D11 | D3D12) != 0)
}

// NVAPI nvapi.h, NVDRS_APPLICATION_V1 and NVDRS_SETTING_V1 (4-byte packing).
// Each setting union must fit NVDRS_BINARY_SETTING, including its length.
type Name = [u16; 2048];
type Value = [u32; 1 + 4096 / 4];
type Handle = *mut c_void;
type Status = i32;
const EXECUTABLE_NOT_FOUND: Status = -166;
const DWORD: u32 = 0;

#[repr(C)]
struct Application {
    version: u32,
    predefined: u32,
    name: Name,
    friendly_name: Name,
    launcher: Name,
}

#[repr(C)]
struct Setting {
    version: u32,
    name: Name,
    id: u32,
    kind: u32,
    location: u32,
    current_predefined: u32,
    predefined_valid: u32,
    predefined: Value,
    current: Value,
}

type Query = unsafe extern "C" fn(u32) -> *const c_void;
type Init = unsafe extern "C" fn() -> Status;
type Create = unsafe extern "C" fn(*mut Handle) -> Status;
type Session = unsafe extern "C" fn(Handle) -> Status;
type Find = unsafe extern "C" fn(Handle, *const u16, *mut Handle, *mut Application) -> Status;
type Global = unsafe extern "C" fn(Handle, *mut Handle) -> Status;
type Get = unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> Status;
type Info = unsafe extern "C" fn(Handle, Handle, *mut Profile) -> Status;

// NVAPI nvapi.h, NVDRS_PROFILE_V1.
#[repr(C)]
struct Profile {
    version: u32,
    name: Name,
    gpu_support: u32,
    predefined: u32,
    applications: u32,
    settings: u32,
}

/// The application profile the driver applies to Argus, for the log: the
/// driver's own profiles match programs by file name alone, and one of them
/// takes any `argus.exe` for GOM's measuring software, so that the NVIDIA
/// App counts Argus as a game (#572).
#[derive(Debug, PartialEq)]
struct Matched {
    /// A predefined profile's name. A profile the user made is not named:
    /// its name may say anything.
    name: Option<String>,
    /// Whether the rule names a full path rather than a file name.
    by_path: bool,
}

impl Matched {
    fn of(application: &Application, profile: Option<&Profile>) -> Self {
        let text = |name: &Name| {
            let end = name
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(name.len());
            String::from_utf16_lossy(&name[..end])
        };
        Self {
            name: profile
                .filter(|profile| profile.predefined != 0)
                .map(|profile| text(&profile.name)),
            by_path: text(&application.name).contains(['\\', '/']),
        }
    }

    fn note(&self) {
        let rule = if self.by_path { "path" } else { "file name" };
        match &self.name {
            Some(name) => log::info!(target: "argus::gpu",
                "NVIDIA application profile: \"{name}\" (predefined); rule={rule}"),
            None => log::info!(target: "argus::gpu",
                "NVIDIA application profile: user profile; rule={rule}"),
        }
    }
}

// Resolve every entry before initialization, so a partial driver install
// never leaves an open session. IDs are from NVIDIA's nvapi_interface.h.
fn read_profile() -> Option<bool> {
    let path = std::env::current_exe().ok()?;
    let mut name = [0u16; 2048];
    for (index, unit) in path.as_os_str().encode_wide().chain([0]).enumerate() {
        *name.get_mut(index)? = unit;
    }
    let library = Library::load(w!("nvapi64.dll"))?;
    // SAFETY: the System32 library outlives all calls. The function signatures
    // and the versioned output buffers match the read-only DRS interfaces.
    unsafe {
        let query: Query = library.export(s!("nvapi_QueryInterface"))?;
        macro_rules! entry {
            ($id:expr, $ty:ty) => {{
                let ptr = query($id);
                if ptr.is_null() {
                    return None;
                }
                std::mem::transmute::<*const c_void, $ty>(ptr)
            }};
        }
        let initialize = entry!(0x0150_e828, Init);
        let unload = entry!(0xd22b_dd7e, Init);
        let create = entry!(0x0694_d52e, Create);
        let destroy = entry!(0xdad9_cff8, Session);
        let load = entry!(0x375d_bd6b, Session);
        let find = entry!(0xeee5_66b2, Find);
        let global = entry!(0x617b_ff9f, Global);
        let get = entry!(0x73bf_8338, Get);
        // Only for the log: a driver without it still answers the rest.
        let info = query(0x61cd_6fd6);
        let info = (!info.is_null()).then(|| std::mem::transmute::<*const c_void, Info>(info));

        let read = |session| {
            if load(session) != 0 {
                return None;
            }
            let mut profile = std::ptr::null_mut();
            let mut app: Application = std::mem::zeroed();
            app.version = (1 << 16) | size_of::<Application>() as u32;
            // A full path resolves driver-specific matching rules. The
            // application profile already inherits global values.
            let matched = match find(session, name.as_ptr(), &mut profile, &mut app) {
                0 => {
                    let mut about: Profile = std::mem::zeroed();
                    about.version = (1 << 16) | size_of::<Profile>() as u32;
                    let found = info.is_some_and(|info| info(session, profile, &mut about) == 0);
                    Some(Matched::of(&app, found.then_some(&about)))
                }
                EXECUTABLE_NOT_FOUND if global(session, &mut profile) == 0 => None,
                _ => return None,
            };
            let active = affects_direct3d(|id| {
                let mut setting: Setting = std::mem::zeroed();
                setting.version = (1 << 16) | size_of::<Setting>() as u32;
                (get(session, profile, id, &mut setting) == 0 && setting.kind == DWORD)
                    .then_some(setting.current[0])
            });
            Some((active, matched))
        };
        if initialize() != 0 {
            return None;
        }
        let mut session = std::ptr::null_mut();
        let result = if create(&mut session) == 0 {
            let result = read(session);
            destroy(session);
            result
        } else {
            None
        };
        unload();
        let (active, matched) = result?;
        if let Some(matched) = matched {
            matched.note();
        }
        Some(active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_enabled_direct3d_profiles_exclude_nvidia() {
        let active = |enabled, mask| {
            affects_direct3d(|id| match id {
                SMOOTH_MOTION => enabled,
                ENABLED_APIS => mask,
                _ => unreachable!(),
            })
        };
        assert!(!active(None, None));
        assert!(!active(Some(0), Some(7)));
        assert!(!active(Some(1), Some(0)));
        assert!(!active(Some(1), Some(4)));
        assert!(active(Some(1), None));
        for mask in [D3D11, D3D12, 7] {
            assert!(active(Some(1), Some(mask)));
        }
        assert!(!smooth_motion_enabled(0x1002));
        assert!(!smooth_motion_enabled(0x1414));
    }

    #[test]
    fn drs_v1_output_buffers_match_the_sdk() {
        assert_eq!(size_of::<Application>(), 12296);
        assert_eq!(size_of::<Setting>(), 12320);
        assert_eq!(std::mem::offset_of!(Setting, current), 8220);
        assert_eq!(size_of::<Profile>(), 4116);
    }

    /// Issue 572: the log names the driver's own profile that took Argus,
    /// and how, but not a profile the user named.
    #[test]
    fn the_log_names_only_predefined_profiles() {
        fn name(text: &str) -> Name {
            let mut name = [0; 2048];
            for (unit, slot) in text.encode_utf16().zip(name.iter_mut()) {
                *slot = unit;
            }
            name
        }
        // SAFETY: both are plain integers and arrays.
        let mut app: Application = unsafe { std::mem::zeroed() };
        app.name = name("argus.exe");
        let mut profile: Profile = unsafe { std::mem::zeroed() };
        profile.name = name("GOM - Optical Measuring Techniques");
        profile.predefined = 1;
        assert_eq!(
            Matched::of(&app, Some(&profile)),
            Matched {
                name: Some("GOM - Optical Measuring Techniques".into()),
                by_path: false,
            }
        );
        profile.predefined = 0;
        app.name = name(r"D:\Contoso\Tools\argus.exe");
        assert_eq!(
            Matched::of(&app, Some(&profile)),
            Matched {
                name: None,
                by_path: true,
            }
        );
        assert_eq!(Matched::of(&app, None).name, None);
    }

    #[test]
    #[ignore = "Requires the NVIDIA driver settings library"]
    fn live_application_profile() {
        let active = read_profile().expect("read the current executable's driver profile");
        println!("NVIDIA Smooth Motion for Direct3D: {active}");
    }
}
