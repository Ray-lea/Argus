//! DirectComposition pools surface storage per factory. Keep the chart pool
//! separate from the window device, whose swap visual lives until shutdown.
use super::*;

#[derive(Clone)]
pub(super) enum ChartSurfaces {
    Dedicated(IDCompositionSurfaceFactory),
    Window(IDCompositionDevice),
}

impl ChartSurfaces {
    pub(super) fn surface(
        &self,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
        alpha: DXGI_ALPHA_MODE,
    ) -> Result<IDCompositionSurface> {
        Ok(unsafe {
            match self {
                Self::Dedicated(f) => f.CreateSurface(width, height, format, alpha)?,
                Self::Window(d) => d.CreateSurface(width, height, format, alpha)?,
            }
        })
    }

    pub(super) fn virtual_surface(&self, width: u32, height: u32) -> Result<IDCompositionSurface> {
        let format = RENDER_TARGET_FORMAT;
        let alpha = DXGI_ALPHA_MODE_IGNORE;
        let surface = unsafe {
            match self {
                Self::Dedicated(f) => f.CreateVirtualSurface(width, height, format, alpha)?,
                Self::Window(d) => d.CreateVirtualSurface(width, height, format, alpha)?,
            }
        };
        Ok(surface.cast()?)
    }
}

pub(super) struct ChartSurfacePool {
    factory: ChartSurfaces,
    largest_viewport: u64,
}

/// The old tree stays alive through the root commit. Submit its final releases
/// separately since subsequent flat frames may only flip the swap chain.
#[derive(Default)]
pub(in super::super) struct SurfaceReleases {
    pool: bool,
    pub(in super::super) visuals: bool,
}

impl SurfaceReleases {
    pub(in super::super) fn commit(
        &mut self,
        commit: impl FnOnce() -> windows::core::Result<()>,
    ) -> Result<()> {
        if self.pool || self.visuals {
            commit()?;
            if self.pool && diagnostics() {
                println!("{{\"event\":\"gpu-chart-surface-pool\",\"action\":\"submitted\"}}");
            }
            *self = Self::default();
        }
        Ok(())
    }
}

impl ChartComposition {
    #[cfg(test)]
    pub(in super::super) fn surface_pool_state(&self) -> (bool, bool) {
        (self.surface_pool.is_some(), self.releases.pool)
    }

    pub(super) fn surface_factory(
        &mut self,
        device: &IDCompositionDevice,
        dxgi: &IDXGIDevice,
        width: u32,
        height: u32,
    ) -> ChartSurfaces {
        let area = u64::from(width) * u64::from(height);
        let pool = self.surface_pool.get_or_insert_with(|| {
            let factory = device
                .cast::<IDCompositionDevice2>()
                .and_then(|device| unsafe { device.CreateSurfaceFactory(dxgi) })
                .map(ChartSurfaces::Dedicated)
                .unwrap_or_else(|_| ChartSurfaces::Window(device.clone()));
            if diagnostics() {
                let separate = matches!(factory, ChartSurfaces::Dedicated(_));
                println!(
                    "{{\"event\":\"gpu-chart-surface-pool\",\"action\":\"create\",\"separate\":{separate},\"width\":{width},\"height\":{height}}}"
                );
            }
            ChartSurfacePool {
                factory,
                largest_viewport: area,
            }
        });
        pool.largest_viewport = pool.largest_viewport.max(area);
        pool.factory.clone()
    }

    pub(super) fn release_surface_pool(&mut self, reason: &str) {
        let Some(pool) = self.surface_pool.take() else {
            return;
        };
        self.releases.pool = true;
        if diagnostics() {
            let active = self.active();
            let separate = matches!(pool.factory, ChartSurfaces::Dedicated(_));
            println!(
                "{{\"event\":\"gpu-chart-surface-pool\",\"action\":\"release\",\"reason\":\"{reason}\",\"separate\":{separate},\"lastViewportPixels\":{},\"oldFrameAttached\":{active}}}",
                pool.largest_viewport,
            );
        }
    }

    pub(in super::super) fn resize_surfaces(&mut self, width: u32, height: u32) {
        self.release_transient();
        let area = u64::from(width) * u64::from(height);
        if self
            .surface_pool
            .as_ref()
            .is_some_and(|pool| area <= pool.largest_viewport / 2)
        {
            // The attached visuals retain their original surfaces until the next
            // correct frame commits. Prevent the next tree from inheriting a
            // bar sheet (and with it the whole factory) from the larger window.
            self.bars.clear();
            self.release_surface_pool("resize");
        }
    }

    pub(in super::super) fn release_unused_surfaces(&mut self, scene: &Scene) {
        if self.surface_pool.is_some()
            && scene.retained_bars.is_empty()
            && !scene.polychrome_sprites.iter().any(|s| {
                matches!(
                    s.pad,
                    PolychromeSprite::PREMULTIPLIED_AREA_FILTER
                        | PolychromeSprite::IN_SCENE_AREA_FILTER
                )
            })
        {
            // A failed or unfinished scan can own foreground/scan textures
            // even if no chart tree ever made it onto the target.
            self.deactivate();
            self.release_surface_pool("flat");
        }
    }
}
