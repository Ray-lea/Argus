use std::sync::Mutex;

pub use argus_app::settings::*;
pub type SettingsView = argus_app::settings::SettingsView<crate::hotkey::HotkeyError>;

#[derive(Default)]
pub(crate) struct HostGraphicsPort;

impl argus_app::ports::GraphicsPort for HostGraphicsPort {
    fn apply(&self, settings: &Settings) {
        apply_graphics_settings(settings);
    }

    fn list_adapters(&self, refresh: bool) -> Vec<SelectedAdapter> {
        list_graphics_adapters(refresh)
    }
}

static GRAPHICS_ADAPTERS: Mutex<Option<Vec<SelectedAdapter>>> = Mutex::new(None);

/// Applies `hardware_acceleration` and `graphics_adapter` to the Windows renderer.
pub fn apply_graphics_settings(settings: &Settings) {
    #[cfg(target_os = "windows")]
    {
        let request = if !settings.hardware_acceleration {
            gpui_kit::gpui::WindowsGraphicsRequest::Software
        } else {
            match &settings.graphics_adapter {
                GraphicsAdapter::Auto => gpui_kit::gpui::WindowsGraphicsRequest::Auto,
                GraphicsAdapter::Adapter(adapter) => {
                    gpui_kit::gpui::WindowsGraphicsRequest::Adapter(
                        gpui_kit::gpui::WindowsAdapterTarget {
                            vendor_id: adapter.vendor_id,
                            device_id: adapter.device_id,
                            sub_sys_id: adapter.sub_sys_id,
                            pci: adapter.pci,
                        },
                    )
                }
            }
        };
        gpui_kit::gpui::set_windows_graphics_request(request);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = settings;
}

/// Numeric adapter identifier safe for diagnostic logs.
pub fn graphics_adapter_log(adapter: &GraphicsAdapter) -> String {
    match adapter {
        GraphicsAdapter::Auto => "auto".into(),
        GraphicsAdapter::Adapter(adapter) => {
            format!("0x{:04X}:0x{:04X}", adapter.vendor_id, adapter.device_id)
        }
    }
}

/// Returns the selectable hardware graphics adapters, refreshing from DXGI when requested.
pub fn list_graphics_adapters(refresh: bool) -> Vec<SelectedAdapter> {
    if !refresh && let Some(cached) = GRAPHICS_ADAPTERS.lock().unwrap().clone() {
        return cached;
    }
    // Listed with the lock released: the settings page lists them again in
    // the background, while the answers to settings commands read the list,
    // some of them on the interface thread.
    let fresh = gpui_kit::gpui::windows_graphics_adapters()
        .into_iter()
        .map(|info| SelectedAdapter {
            vendor_id: info.target.vendor_id,
            device_id: info.target.device_id,
            sub_sys_id: info.target.sub_sys_id,
            pci: info.target.pci,
            name: info.name,
        })
        .collect::<Vec<_>>();
    *GRAPHICS_ADAPTERS.lock().unwrap() = Some(fresh.clone());
    fresh
}
