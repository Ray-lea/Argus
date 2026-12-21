//! SDK declarations absent from the projected DXCore bindings.
use super::*;
use windows::Win32::Graphics::DXCore::{DXCoreAdapterState, IDXCoreAdapter_Vtbl};
use windows::core::Result;

const PHYSICAL_COUNT: DXCoreAdapterProperty = DXCoreAdapterProperty(15);
const ENGINE_COUNT: DXCoreAdapterProperty = DXCoreAdapterProperty(16);
const RUNNING_US: DXCoreAdapterState = DXCoreAdapterState(4);

// IDXCoreAdapter1 extends IDXCoreAdapter with GetPropertyWithInput.
windows::core::imp::define_interface!(
    Adapter1,
    Adapter1Vtbl,
    0xa0783366_cfa3_43be_9d79_55b2da97c63c
);
#[repr(C)]
pub struct Adapter1Vtbl {
    base: IDXCoreAdapter_Vtbl,
    get_property_with_input: unsafe extern "system" fn(
        *mut c_void,
        DXCoreAdapterProperty,
        usize,
        *const c_void,
        usize,
        *mut c_void,
    ) -> HRESULT,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Engine {
    physical: u32,
    index: u32,
    process_id: u32,
}

pub(super) fn engines(adapter: &IDXCoreAdapter) -> Result<Vec<Engine>> {
    unsafe {
        if !adapter.IsQueryStateSupported(RUNNING_US) {
            return Err(windows::Win32::Foundation::E_NOTIMPL.into());
        }
        let extended = adapter.cast::<Adapter1>()?;
        let mut physical_count = 0u32;
        adapter.GetProperty(
            PHYSICAL_COUNT,
            size_of::<u32>(),
            (&raw mut physical_count).cast(),
        )?;
        let mut engines = Vec::new();
        for physical in 0..physical_count.min(MAX_ADAPTERS) {
            let mut count = 0u32;
            (extended.vtable().get_property_with_input)(
                extended.as_raw(),
                ENGINE_COUNT,
                size_of::<u32>(),
                (&raw const physical).cast(),
                size_of::<u32>(),
                (&raw mut count).cast(),
            )
            .ok()?;
            let remaining = MAX_NODES - engines.len() as u32;
            engines.extend((0..count.min(remaining)).map(|index| Engine {
                physical,
                index,
                process_id: 0,
            }));
            if engines.len() == MAX_NODES as usize {
                break;
            }
        }
        if engines.is_empty() {
            return Err(E_INVALIDARG.into());
        }
        Ok(engines)
    }
}

impl Engine {
    pub(super) fn running_us(&self, adapter: &IDXCoreAdapter) -> Result<u64> {
        let mut us = 0u64;
        unsafe {
            adapter.QueryState(
                RUNNING_US,
                size_of::<Self>(),
                Some(std::ptr::from_ref(self).cast()),
                size_of::<u64>(),
                (&raw mut us).cast(),
            )?;
        }
        Ok(us)
    }
}
