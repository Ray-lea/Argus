use super::*;

impl DirectXRenderer {
    pub(crate) fn record_page_paint(&mut self, scene: &Scene, outcome: &Result<PresentOutcome>) {
        let committed = !self.skip_draws && matches!(outcome, Ok(PresentOutcome::Committed));
        self.presented_page = committed.then_some((scene.paint_revision, [self.width, self.height]));
        if committed {
            self.presented_page_epoch = scene.page_epoch;
        }
    }

    pub(crate) fn capture_page_paint(&mut self, scene: &Scene) -> Option<PlatformPagePaint> {
        if self.presented_page != Some((scene.paint_revision, [self.width, self.height]))
            || self.skip_draws
            || self.is_device_lost()
        {
            return None;
        }
        let (clip, page) = scene.page_paint()?;
        let (left, top, right, bottom) =
            (clip.left().0, clip.top().0, clip.right().0, clip.bottom().0);
        if left < 0.
            || top < 0.
            || right > self.width as f32
            || bottom > self.height as f32
            || !(right > left && bottom > top)
        {
            return None;
        }
        let region = D3D11_BOX {
            left: left as u32,
            top: top as u32,
            right: right as u32,
            bottom: bottom as u32,
            front: 0,
            back: 1,
        };
        match self
            .render_page_paint(&page)
            .and_then(|target| self.atlas.copy_page_paint(&target, region))
        {
            Ok(texture) => Some((clip, texture)),
            Err(error) => {
                log::debug!("Capturing page paint: {error:#}");
                None
            }
        }
    }

    fn render_page_paint(&mut self, scene: &Scene) -> Result<ID3D11Texture2D> {
        let devices = self
            .devices
            .as_ref()
            .context("page capture device missing")?;
        let texture = unsafe {
            let mut texture = None;
            devices.device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: self.width,
                    Height: self.height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: RENDER_TARGET_FORMAT,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut texture),
            )?;
            texture.context("page capture target missing")?
        };
        let view = unsafe {
            let mut view = None;
            devices
                .device
                .CreateRenderTargetView(&texture, None, Some(&mut view))?;
            view.context("page capture target view missing")?
        };
        let context = devices.device_context.clone();
        let resources = self
            .resources
            .as_mut()
            .context("page capture resources missing")?;
        let previous_target = resources.render_target.replace(texture.clone());
        let previous_view = resources.render_target_view.replace(view);
        let compose = std::mem::replace(&mut resources.compose_prefix, false);
        let depth = resources.depth_stencil_view.take();
        let work = self.work;
        self.pipelines.uploaded_revision = None;

        let batches = scene.batches().collect::<Vec<_>>();
        let result = (|| {
            self.pre_draw(&[0.; 4], Base::Clear)?;
            self.restore_rasterizer();
            self.upload_scene_buffers(scene)?;
            self.prepare_batches(&batches)?;
            self.draw_batches(scene, &batches, 0..batches.len())
        })();

        let resources = self.resources.as_mut().expect("page capture resources");
        resources.render_target = previous_target;
        resources.render_target_view = previous_view;
        resources.compose_prefix = compose;
        resources.depth_stencil_view = depth;
        unsafe {
            context.OMSetRenderTargets(
                Some(std::slice::from_ref(&resources.render_target_view)),
                None,
            );
        }
        self.globals.last_params = None;
        self.pipelines.uploaded_revision = None;
        self.work = work;
        result?;
        Ok(texture)
    }
}
