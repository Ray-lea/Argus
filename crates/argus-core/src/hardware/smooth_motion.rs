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

        let read = |session| {
            if load(session) != 0 {
                return None;
            }
            let mut profile = std::ptr::null_mut();
            let mut app: Application = std::mem::zeroed();
            app.version = (1 << 16) | size_of::<Application>() as u32;
            // A full path resolves driver-specific matching rules. The
            // application profile already inherits global values.
            match find(session, name.as_ptr(), &mut profile, &mut app) {
                0 => {}
                EXECUTABLE_NOT_FOUND if global(session, &mut profile) == 0 => {}
                _ => return None,
            }
            Some(affects_direct3d(|id| {
                let mut setting: Setting = std::mem::zeroed();
                setting.version = (1 << 16) | size_of::<Setting>() as u32;
                (get(session, profile, id, &mut setting) == 0 && setting.kind == DWORD)
                    .then_some(setting.current[0])
            }))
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
        result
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
    }

    #[test]
    #[ignore = "Requires the NVIDIA driver settings library"]
    fn live_application_profile() {
        let active = read_profile().expect("read the current executable's driver profile");
        println!("NVIDIA Smooth Motion for Direct3D: {active}");
    }
}
