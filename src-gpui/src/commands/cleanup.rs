//! Low-risk cleanup scans and deletions over the core whitelist.
pub fn scan_cleanup() -> Vec<argus_core::cleanup::CleanupCategory> {
    argus_core::cleanup::scan_cleanup()
}

pub fn apply_cleanup(categories: Vec<String>) -> argus_core::cleanup::CleanupResult {
    argus_core::cleanup::apply_cleanup(&categories)
}
