//! Platform adapters own native window, activation and shell integration.
#[cfg(target_os = "windows")]
mod collation;
#[cfg(target_os = "windows")]
mod fonts;
#[cfg(target_os = "windows")]
pub(crate) use fonts::{family_usable, find_family, installed_families};
#[cfg(target_os = "windows")]
mod regional;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(crate) use windows::*;

/// Registers platform-specific collation and regional format providers with
/// `argus_view_logic`.
pub(crate) fn register_view_providers() {
    #[cfg(target_os = "windows")]
    {
        argus_view_logic::collation::set_provider(collation::Win32CollationProvider::default());
        argus_view_logic::regional::set_provider(regional::Win32RegionalProvider);
    }
}
