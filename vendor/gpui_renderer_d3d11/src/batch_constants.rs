//! Argus patch: per-draw batch parameters in reusable constant buffers,
//! bound by offset where the device supports D3D11.1 offsetting.
use super::*;

// D3D11.1 constant-buffer windows are aligned to 16 shader constants (256 bytes).
// Keep each buffer within the 4096-constant shader limit, regardless of scene size.
const CONSTANTS_PER_BATCH: usize = 16;
const BATCHES_PER_BUFFER: usize =
    D3D11_REQ_CONSTANT_BUFFER_ELEMENT_COUNT as usize / CONSTANTS_PER_BATCH;
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct BatchSlot {
    start_index: u32,
    padding: [u32; CONSTANTS_PER_BATCH * 4 - 1],
}
pub(super) struct BatchConstants {
    pub(super) legacy: Option<ID3D11Buffer>,
    context: Option<ID3D11DeviceContext1>,
    buffers: Vec<Option<ID3D11Buffer>>,
    indices: Vec<u32>,
    staging: Vec<BatchSlot>,
    pub(super) active: usize,
}
impl BatchConstants {
    pub(super) fn new(device: &ID3D11Device) -> Result<Self> {
        let legacy = create_constant_buffer::<BatchParams>(device)?;
        let mut options = D3D11_FEATURE_DATA_D3D11_OPTIONS::default();
        let offsetting = unsafe {
            device.CheckFeatureSupport(
                D3D11_FEATURE_D3D11_OPTIONS,
                (&mut options as *mut D3D11_FEATURE_DATA_D3D11_OPTIONS).cast(),
                std::mem::size_of_val(&options) as u32,
            )
        }
        .is_ok()
            && options.ConstantBufferOffsetting.as_bool();
        let context = if offsetting {
            unsafe { device.GetImmediateContext() }
                .ok()
                .and_then(|context| context.cast().ok())
        } else {
            None
        };
        if chart_composition::diagnostics() {
            println!(
                "{{\"event\":\"gpu-batch-constants\",\"offsetting\":{}}}",
                context.is_some()
            );
        }
        Ok(Self {
            legacy,
            context,
            buffers: Vec::new(),
            indices: Vec::new(),
            staging: Vec::new(),
            active: 0,
        })
    }
    pub(super) fn release_idle(&mut self) {
        self.buffers = Vec::new();
        self.indices = Vec::new();
        self.staging = Vec::new();
        self.active = 0;
    }
    pub(super) fn prepare(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        batches: &[PrimitiveBatch],
    ) -> Result<()> {
        if self.context.is_none() {
            return Ok(());
        }
        self.prepare_with(
            batches,
            |_| create_constant_buffer::<[BatchSlot; BATCHES_PER_BUFFER]>(device),
            |buffer, slots| {
                update_buffer(
                    context,
                    buffer.as_ref().context("batch constant buffer missing")?,
                    slots,
                )
            },
        )
    }

    fn prepare_with(
        &mut self,
        batches: &[PrimitiveBatch],
        mut alloc_buffer: impl FnMut(usize) -> Result<Option<ID3D11Buffer>>,
        mut upload_slots: impl FnMut(&Option<ID3D11Buffer>, &[BatchSlot]) -> Result<()>,
    ) -> Result<()> {
        let batch_start = |batch: &PrimitiveBatch| match batch {
            PrimitiveBatch::Shadows(range)
            | PrimitiveBatch::Quads(range)
            | PrimitiveBatch::Underlines(range) => range.start as u32,
            PrimitiveBatch::MonochromeSprites { range, .. }
            | PrimitiveBatch::SubpixelSprites { range, .. }
            | PrimitiveBatch::PolychromeSprites { range, .. } => range.start as u32,
            PrimitiveBatch::Paths(_)
            | PrimitiveBatch::NativeViews(_)
            | PrimitiveBatch::Surfaces(_) => 0,
        };
        let pages_needed = batches.len().div_ceil(BATCHES_PER_BUFFER);
        if !batches.is_empty()
            && self.indices.len() == batches.len()
            && self.buffers.len() >= pages_needed
            && self.buffers[..pages_needed].iter().all(Option::is_some)
            && self
                .indices
                .iter()
                .copied()
                .eq(batches.iter().map(batch_start))
        {
            return Ok(());
        }
        // Clear cached indices before touching GPU pages so any partial page
        // allocation or upload failure forces a full upload on retry.
        self.indices.clear();
        if batches.is_empty() {
            self.staging.clear();
            return Ok(());
        }
        self.staging.clear();
        self.staging.extend(batches.iter().map(|batch| BatchSlot {
            start_index: batch_start(batch),
            padding: [0; CONSTANTS_PER_BATCH * 4 - 1],
        }));
        for (index, slots) in self.staging.chunks(BATCHES_PER_BUFFER).enumerate() {
            if self.buffers.len() <= index {
                let created = alloc_buffer(index)?;
                anyhow::ensure!(created.is_some(), "batch constant buffer missing");
                self.buffers.push(created);
            } else if self.buffers[index].is_none() {
                let created = alloc_buffer(index)?;
                anyhow::ensure!(created.is_some(), "batch constant buffer missing");
                self.buffers[index] = created;
            }
            upload_slots(&self.buffers[index], slots)?;
        }
        self.indices
            .extend(self.staging.iter().map(|slot| slot.start_index));
        Ok(())
    }
    pub(super) fn bind(&self, context: &ID3D11DeviceContext, first_instance: u32) -> Result<()> {
        if let Some(context1) = &self.context {
            anyhow::ensure!(
                self.indices.get(self.active) == Some(&first_instance),
                "batch constant index mismatch"
            );
            let buffer = self
                .buffers
                .get(self.active / BATCHES_PER_BUFFER)
                .filter(|b| b.is_some())
                .context("batch constant buffer missing")?;
            let first = ((self.active % BATCHES_PER_BUFFER) * CONSTANTS_PER_BATCH) as u32;
            let count = CONSTANTS_PER_BATCH as u32;
            unsafe {
                context1.VSSetConstantBuffers1(
                    1,
                    1,
                    Some(buffer as *const Option<ID3D11Buffer>),
                    Some(&first),
                    Some(&count),
                );
            }
            Ok(())
        } else {
            update_batch_start(
                context,
                self.legacy
                    .as_ref()
                    .context("batch constant buffer missing")?,
                first_instance,
            )
        }
    }

    /// Binds the parameters of a draw that begins at `first_instance` inside
    /// a batch, where `prepare` made none; the next `bind` replaces them.
    pub(super) fn bind_within(
        &self,
        context: &ID3D11DeviceContext,
        first_instance: u32,
    ) -> Result<()> {
        update_batch_start(
            context,
            self.legacy
                .as_ref()
                .context("batch constant buffer missing")?,
            first_instance,
        )?;
        if self.context.is_some() {
            unsafe { context.VSSetConstantBuffers(1, Some(slice::from_ref(&self.legacy))) };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BATCHES_PER_BUFFER, BatchConstants, BatchSlot, create_constant_buffer, update_buffer,
    };
    use crate::DirectXDevices;
    use anyhow::Context;
    use gpui::PrimitiveBatch;

    #[test]
    fn failed_allocation_or_upload_never_poisons_cached_indices_on_retry() -> anyhow::Result<()> {
        let devices = DirectXDevices::create(true).context("WARP device unavailable")?;
        let mut constants = BatchConstants::new(&devices.device)?;
        anyhow::ensure!(
            constants.context.is_some(),
            "WARP device should support D3D11.1 constant buffer offsetting"
        );

        let two_batches = vec![PrimitiveBatch::Quads(0..4), PrimitiveBatch::Quads(4..12)];
        constants.prepare(&devices.device, &devices.device_context, &two_batches)?;
        assert_eq!(constants.indices, vec![0, 4]);
        assert_eq!(constants.buffers.len(), 1);

        // Multi-page layout (`BATCHES_PER_BUFFER + 3` batches): page 0 uploads new
        // offsets, then page 1 allocation fails transiently.
        let multi_page: Vec<_> = (0..BATCHES_PER_BUFFER + 3)
            .map(|i| PrimitiveBatch::Quads((i * 2)..(i * 2 + 2)))
            .collect();
        let mut uploaded_pages = Vec::new();
        let err = constants.prepare_with(
            &multi_page,
            |page| {
                if page == 1 {
                    anyhow::bail!("simulated transient OOM on page 1");
                }
                create_constant_buffer::<[BatchSlot; BATCHES_PER_BUFFER]>(&devices.device)
            },
            |buffer, slots| {
                uploaded_pages.push(slots[0].start_index);
                update_buffer(
                    &devices.device_context,
                    buffer.as_ref().context("missing page")?,
                    slots,
                )
            },
        );
        assert!(err.is_err());
        assert_eq!(uploaded_pages, vec![0]);
        assert!(
            constants.indices.is_empty(),
            "failed prepare left poisoned cached indices"
        );
        constants.active = BATCHES_PER_BUFFER;
        assert!(
            constants
                .bind(&devices.device_context, (BATCHES_PER_BUFFER * 2) as u32)
                .is_err(),
            "bind must reject uncreated page after failed prepare"
        );

        // Retrying the exact same multi-page layout must NOT falsely hit the cache;
        // it must allocate page 1, re-upload both pages, and bind cleanly.
        let mut retry_uploads = 0usize;
        constants.prepare_with(
            &multi_page,
            |_| create_constant_buffer::<[BatchSlot; BATCHES_PER_BUFFER]>(&devices.device),
            |buffer, slots| {
                retry_uploads += 1;
                update_buffer(
                    &devices.device_context,
                    buffer.as_ref().context("missing page")?,
                    slots,
                )
            },
        )?;
        assert_eq!(retry_uploads, 2);
        assert_eq!(constants.buffers.len(), 2);
        assert_eq!(constants.indices.len(), multi_page.len());
        constants.active = BATCHES_PER_BUFFER + 2;
        constants.bind(
            &devices.device_context,
            ((BATCHES_PER_BUFFER + 2) * 2) as u32,
        )?;

        // Simulated transient Map/upload failure on an already-allocated page also
        // invalidates `indices`, so retrying the same layout uploads fresh data.
        let shifted = vec![PrimitiveBatch::Quads(8..16), PrimitiveBatch::Quads(16..24)];
        assert!(
            constants
                .prepare_with(
                    &shifted,
                    |_| create_constant_buffer::<[BatchSlot; BATCHES_PER_BUFFER]>(&devices.device),
                    |_, _| anyhow::bail!("simulated transient Map failure"),
                )
                .is_err()
        );
        assert!(constants.indices.is_empty());

        let mut recovered_slots = Vec::new();
        constants.prepare_with(
            &shifted,
            |_| create_constant_buffer::<[BatchSlot; BATCHES_PER_BUFFER]>(&devices.device),
            |buffer, slots| {
                recovered_slots.extend(slots.iter().map(|s| s.start_index));
                update_buffer(
                    &devices.device_context,
                    buffer.as_ref().context("missing page")?,
                    slots,
                )
            },
        )?;
        assert_eq!(recovered_slots, vec![8, 16]);
        constants.active = 1;
        constants.bind(&devices.device_context, 16)?;
        Ok(())
    }
}
