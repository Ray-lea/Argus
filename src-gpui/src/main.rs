#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static ALLOCATOR: argus_native::CountingAllocator = argus_native::CountingAllocator::new();

fn main() -> anyhow::Result<()> {
    ALLOCATOR.register();
    argus_native::run()
}
