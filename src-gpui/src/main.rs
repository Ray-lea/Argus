#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static ALLOCATOR: argus_native::CountingAllocator = argus_native::CountingAllocator::new();

fn main() -> anyhow::Result<()> {
    // The Storage Spaces pool lookup runs as a short-lived copy of this
    // executable so it can set COM security before the UI toolkit does.
    if std::env::args().nth(1).as_deref() == Some(argus_core::hardware::POOL_HELPER_ARG) {
        argus_core::hardware::print_storage_pools();
        return Ok(());
    }
    ALLOCATOR.register();
    argus_native::run()
}
