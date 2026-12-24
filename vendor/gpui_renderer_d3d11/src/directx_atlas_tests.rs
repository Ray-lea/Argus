//! Argus patch: tests of the atlas changes (ink rows, chart page sizes and
//! spare pages), inside the atlas tests to share their helpers.
use super::*;

#[test]
fn wide_chart_upload_preserves_odd_pitches_and_releases_staging() {
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING,
    };
    let Some(atlas) = create_atlas() else { return };
    let mut lock = atlas.state.lock();
    let backend = &mut lock.backend;
    let size = Size {
        width: DevicePixels(1297),
        height: DevicePixels(233),
    };
    let tile = backend
        .allocate(size, AtlasTextureKind::Polychrome, true)
        .unwrap();
    let pitch = size.width.0 as usize * 4;
    let data: Vec<_> = (0..pitch * size.height.0 as usize)
        .map(|i| (i % 251) as u8)
        .collect();
    assert_eq!(backend.stage_large_tile(&tile, &data), None);
    let outgoing = backend
        .allocate(size, AtlasTextureKind::Polychrome, true)
        .unwrap();
    assert_eq!(
        backend.stage_large_tile(&tile, &data[..data.len() - 1]),
        None
    );
    assert!(backend.staging.is_none());
    assert_eq!(backend.stage_large_tile(&tile, &data), Some(data.len()));
    let target = &backend.texture(tile.texture_id).unwrap().texture;
    let ctx = &backend.device_context;
    // SAFETY: Copy the whole texture into a matching CPU-readable resource.
    // Read only the uploaded rectangle, respecting the returned row pitch.
    unsafe {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        target.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut readback = None;
        backend
            .device
            .CreateTexture2D(&desc, None, Some(&mut readback))
            .unwrap();
        let readback = readback.unwrap();
        ctx.CopyResource(&readback, target);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&readback, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .unwrap();
        let matches = data.chunks_exact(pitch).enumerate().all(|(y, row)| {
            let offset = (y + tile.bounds.top().0 as usize) * mapped.RowPitch as usize
                + tile.bounds.left().0 as usize * 4;
            std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(offset), pitch) == row
        });
        ctx.Unmap(&readback, 0);
        assert!(matches);
    }
    backend.remove(outgoing);
    backend.finish_page_updates(true);
    assert!(backend.staging.is_some());
    backend.remove(tile);
    backend.finish_page_updates(true);
    assert!(backend.staging.is_none());
}

#[test]
fn popups_start_with_compact_pages_and_text_grows_on_demand() {
    let Some(atlas) = create_atlas() else { return };
    atlas.prepare_popup();
    let mut lock = atlas.state.lock();
    let backend = &mut lock.backend;
    let tile = |side| Size {
        width: DevicePixels(side),
        height: DevicePixels(side),
    };
    for kind in [AtlasTextureKind::Monochrome, AtlasTextureKind::Subpixel] {
        let first = backend.allocate(tile(24), kind, false).unwrap();
        let page = backend.texture(first.texture_id).unwrap();
        assert_eq!(page.allocator.size(), etagere::Size::new(512, 512));
        let another = backend.allocate(tile(24), kind, false).unwrap();
        assert_eq!(first.texture_id, another.texture_id);
        let overflow = backend.allocate(tile(512), kind, false).unwrap();
        let page = backend.texture(overflow.texture_id).unwrap();
        assert_eq!(page.allocator.size(), etagere::Size::new(1024, 1024));
    }
}

#[test]
fn table_windows_keep_text_together() {
    let Some(atlas) = create_atlas() else { return };
    let tile = Size {
        width: DevicePixels(24),
        height: DevicePixels(24),
    };
    for kind in [AtlasTextureKind::Monochrome, AtlasTextureKind::Subpixel] {
        let first = atlas
            .state
            .lock()
            .backend
            .allocate(tile, kind, false)
            .unwrap();
        let mut lock = atlas.state.lock();
        let other = lock.backend.allocate(tile, kind, false).unwrap();
        assert_eq!(first.texture_id, other.texture_id);
        let page = lock.backend.texture(first.texture_id).unwrap();
        assert_eq!(page.allocator.size(), etagere::Size::new(1024, 1024));
    }
}

#[test]
fn popup_previews_share_an_icon_page_but_wide_images_stay_separate() {
    let Some(atlas) = create_atlas() else { return };
    atlas.prepare_popup();
    let size = |width, height| Size {
        width: DevicePixels(width),
        height: DevicePixels(height),
    };
    let icon = insert_tile(&atlas, make_image_key(1), size(32, 32));
    let preview = insert_tile(&atlas, make_image_key(2), size(360, 110));
    let wide = insert_tile(&atlas, make_image_key(3), size(768, 110));
    let next = insert_tile(&atlas, make_image_key(4), size(320, 110));
    assert_eq!(icon.texture_id, preview.texture_id);
    assert_ne!(wide.texture_id, icon.texture_id);
    assert_eq!(next.texture_id, icon.texture_id);
    let lock = atlas.state.lock();
    assert_eq!(
        lock.backend.texture(icon.texture_id).unwrap().bytes(),
        1 << 20
    );
}

#[test]
fn small_icons_and_shared_chart_strips_do_not_keep_each_other_resident() {
    let Some(atlas) = create_atlas() else { return };
    let size = |width, height| Size {
        width: DevicePixels(width),
        height: DevicePixels(height),
    };
    let icon = insert_tile(&atlas, make_image_key(1), size(32, 32));
    let chart = insert_tile(&atlas, make_image_key(2), size(360, 110));
    let dot = insert_tile(&atlas, make_image_key(3), size(16, 16));
    assert_ne!(chart.texture_id, icon.texture_id);
    assert_eq!(dot.texture_id, icon.texture_id);
    atlas.remove(&make_image_key(2));
    let lock = atlas.state.lock();
    let page = lock.backend.texture(icon.texture_id).unwrap();
    assert_eq!(page.bytes(), 1 << 20);
    assert!(lock.backend.texture(chart.texture_id).is_none());
}

#[test]
fn chart_ink_extent_preserves_even_a_single_faint_texel() {
    let mut pixels = [0; 3 * 6 * 4];
    pixels[0] = 255; // Transparent RGB makes no contribution.
    assert_eq!(ink_rows(&pixels, 3, 6, AtlasTextureKind::Polychrome), 0..0);
    pixels[(2 * 3 + 2) * 4 + 3] = 1;
    assert_eq!(ink_rows(&pixels, 3, 6, AtlasTextureKind::Polychrome), 2..3);
    pixels[5 * 3 * 4 + 3] = 255;
    assert_eq!(ink_rows(&pixels, 3, 6, AtlasTextureKind::Polychrome), 2..6);
    let alpha: Vec<_> = pixels.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
    assert_eq!(ink_rows(&alpha, 3, 6, AtlasTextureKind::Coverage), 2..6);
}

#[test]
fn wide_chart_pages_fit_the_ink_rows_and_reject_oversized_tiles() {
    let Some(atlas) = create_atlas() else { return };
    let size = |w, h| Size {
        width: DevicePixels(w),
        height: DevicePixels(h),
    };
    let key = make_image_key(17);
    let tile = insert_tile(&atlas, key.clone(), size(4080, 114));
    {
        let lock = atlas.state.lock();
        let page = lock.backend.texture(tile.texture_id).unwrap();
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { page.texture.GetDesc(&mut desc) };
        assert_eq!((desc.Width, desc.Height), (4096, 128));
    }
    atlas.remove(&key);
    let mut lock = atlas.state.lock();
    assert!(lock.backend.texture(tile.texture_id).is_none());
    assert!(
        lock.backend
            .allocate(size(2_776_631, 114), AtlasTextureKind::Polychrome, false)
            .is_none()
    );
    assert_eq!(
        lock.backend
            .polychrome_textures
            .textures
            .iter()
            .flatten()
            .count(),
        0
    );
}

#[test]
fn chart_masks_use_r8_and_only_recycle_matching_formats() {
    let Some(atlas) = create_atlas() else { return };
    atlas.state.lock().backend.chart_rows = Some(Default::default());
    atlas.finish_page_updates(true);
    let size = Size {
        width: DevicePixels(1200),
        height: DevicePixels(8),
    };
    let key = |n| {
        AtlasKey::Coverage(RenderImageParams {
            image_id: ImageId(n),
            frame_index: 0,
        })
    };
    let put = |key, y: usize| {
        atlas
            .get_or_insert_with(key, &mut || {
                let mut bytes = vec![0; 1200 * 8];
                bytes[y * 1200] = 4;
                Ok(Some((size, Cow::Owned(bytes))))
            })
            .unwrap()
            .unwrap()
    };
    let first = put(key(70), 1);
    {
        let lock = atlas.state.lock();
        let page = lock.backend.texture(first.texture_id).unwrap();
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { page.texture.GetDesc(&mut desc) };
        assert_eq!(desc.Format, DXGI_FORMAT_R8_UNORM);
        assert_eq!(page.bytes(), u64::from(desc.Width) * u64::from(desc.Height));
    }
    let view = atlas.get_texture_view(first.texture_id).unwrap();
    assert_eq!(atlas.chart_rows(&first), 1..2);
    atlas.remove(&key(70));
    let color = insert_tile(&atlas, make_image_key(71), size);
    assert_ne!(atlas.get_texture_view(color.texture_id).unwrap(), view);
    let next = put(key(72), 7);
    assert_eq!(atlas.get_texture_view(next.texture_id).unwrap(), view);
    assert_eq!(atlas.chart_rows(&next), 7..8);
    assert_eq!(atlas.chart_rows(&color), 0..0);
}

#[test]
fn chart_revisions_reuse_the_device_page_and_replace_its_ink() {
    let Some(atlas) = create_atlas() else { return };
    atlas.state.lock().backend.chart_rows = Some(Default::default());
    atlas.finish_page_updates(true);
    let insert = |key: AtlasKey, w, h, ink: usize| {
        atlas
            .get_or_insert_with(key, &mut || {
                let mut bytes = vec![0; (w * h * 4) as usize];
                bytes[ink * w as usize * 4 + 3] = 255;
                Ok(Some((
                    Size {
                        width: DevicePixels(w),
                        height: DevicePixels(h),
                    },
                    Cow::Owned(bytes),
                )))
            })
            .unwrap()
            .unwrap()
    };
    let old = make_image_key(20);
    let a = insert(old.clone(), 1560, 105, 6);
    let view = atlas.get_texture_view(a.texture_id).unwrap();
    assert_eq!(atlas.chart_rows(&a), 6..7);
    atlas.remove(&old);
    assert!(atlas.get_texture_view(a.texture_id).is_none());
    let next = make_image_key(21);
    let b = insert(next.clone(), 1580, 117, 113);
    assert_eq!(atlas.get_texture_view(b.texture_id).unwrap(), view);
    assert_eq!(atlas.chart_rows(&b), 113..114);
    atlas.remove(&next);
    // A short upload must not expose data from either earlier revision.
    assert!(
        atlas
            .get_or_insert_with(make_image_key(22), &mut || Ok(Some((
                Size {
                    width: DevicePixels(1580),
                    height: DevicePixels(117)
                },
                Cow::Borrowed(&[0; 4])
            ))))
            .is_err()
    );
    assert!(atlas.get_texture_view(b.texture_id).is_none());
    assert!(
        atlas
            .state
            .lock()
            .backend
            .chart_rows
            .as_ref()
            .unwrap()
            .is_empty()
    );
    atlas.finish_page_updates(true);
    assert!(atlas.state.lock().backend.spares.is_empty());
}

#[test]
fn spare_pages_are_bounded_and_released_when_the_window_is_inactive() {
    let Some(atlas) = create_atlas() else { return };
    atlas.finish_page_updates(true);
    let mut lock = atlas.state.lock();
    let backend = &mut lock.backend;
    let allocate = |backend: &mut DirectXAtlasTextures, w, h| {
        backend
            .allocate(
                Size {
                    width: DevicePixels(w),
                    height: DevicePixels(h),
                },
                AtlasTextureKind::Polychrome,
                false,
            )
            .unwrap()
    };
    let tiles = (0..MAX_SPARE_PAGES + 2)
        .map(|_| allocate(backend, 1088, 64))
        .collect::<Vec<_>>();
    for t in tiles {
        backend.remove(t);
    }
    assert_eq!(backend.spares.len(), MAX_SPARE_PAGES);
    backend.finish_page_updates(true);
    let a = allocate(backend, 4096, 640);
    let b = allocate(backend, 4096, 640);
    backend.remove(a);
    backend.remove(b);
    assert_eq!(backend.spares.len(), 1);
    assert!(
        backend
            .spares
            .iter()
            .map(DirectXAtlasTexture::bytes)
            .sum::<u64>()
            <= MAX_SPARE_BYTES
    );
    backend.finish_page_updates(false);
    assert!(backend.spares.is_empty());
    let inactive = allocate(backend, 4096, 640);
    backend.remove(inactive);
    assert!(backend.spares.is_empty());
    assert_eq!(
        backend.polychrome_textures.free_list.len(),
        backend.polychrome_textures.textures.len()
    );
}

#[test]
fn small_polychrome_tiles_do_not_pin_dedicated_chart_pages() {
    let Some(atlas) = create_atlas() else { return };
    atlas.finish_page_updates(true);
    let size = |w, h| Size {
        width: DevicePixels(w),
        height: DevicePixels(h),
    };
    let chart_key = make_image_key(40);
    let icon_key = make_image_key(41);
    let next_chart_key = make_image_key(42);

    let chart = insert_tile(&atlas, chart_key.clone(), size(1560, 114));
    let chart_view = atlas.get_texture_view(chart.texture_id).unwrap();
    let icon = insert_tile(&atlas, icon_key.clone(), size(16, 16));
    assert_ne!(icon.texture_id, chart.texture_id);

    // Removing the chart strip detaches its dedicated page into spares for
    // immediate reuse even while the small icon remains live.
    atlas.remove(&chart_key);
    assert!(atlas.get_texture_view(chart.texture_id).is_none());
    let next_chart = insert_tile(&atlas, next_chart_key.clone(), size(1580, 117));
    assert_eq!(
        atlas.get_texture_view(next_chart.texture_id).unwrap(),
        chart_view
    );

    atlas.remove(&next_chart_key);
    atlas.finish_page_updates(false);
    assert!(atlas.get_texture_view(next_chart.texture_id).is_none());
    assert!(atlas.get_texture_view(icon.texture_id).is_some());
}

#[test]
fn mask_classes_reuse_only_exact_pages_with_separate_live_budgets() {
    let Some(atlas) = create_atlas() else { return };
    atlas.finish_page_updates(true);
    let mut lock = atlas.state.lock();
    let b = &mut lock.backend;
    let mask = |b: &mut DirectXAtlasTextures, h: i32| {
        b.allocate(
            Size {
                width: DevicePixels(4900),
                height: DevicePixels(h),
            },
            AtlasTextureKind::Coverage,
            true,
        )
        .unwrap()
    };
    let short = mask(b, 60);
    let live = mask(b, 710);
    let old = mask(b, 868);
    let other = mask(b, 660);
    let strip = mask(b, 68);
    let original = b.texture(old.texture_id).unwrap().texture.clone();
    for tile in [old, other, strip] {
        b.remove(tile);
    }
    b.finish_page_updates(true);
    // Both tall masks would exceed their shared allowance.
    assert_eq!(b.spares.len(), 2);
    let next = mask(b, 869);
    assert_eq!(b.texture(next.texture_id).unwrap().texture, original);
    b.remove(next);
    b.remove(live);
    b.finish_page_updates(true);
    assert_eq!(b.spares.len(), 1);
    assert_eq!(b.spares[0].allocator.size().height, 128);
    b.remove(short);
    b.finish_page_updates(true);
    assert!(b.spares.is_empty());
}

#[test]
fn short_masks_reuse_identical_pages_and_release_on_expiry_or_departure() {
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING,
    };
    let Some(atlas) = create_atlas() else { return };
    atlas.finish_page_updates(true);
    let mut lock = atlas.state.lock();
    let backend = &mut lock.backend;
    let mask = |b: &mut DirectXAtlasTextures, w: i32, h: i32, shade: u8| {
        let size = Size {
            width: DevicePixels(w),
            height: DevicePixels(h),
        };
        b.insert(
            AtlasTextureKind::Coverage,
            true,
            size,
            &vec![shade; (w * h) as usize],
        )
        .unwrap()
    };
    let live = mask(backend, 4479, 64, 18);
    let old = mask(backend, 4611, 65, 37);
    let texture = backend.texture(old.texture_id).unwrap().texture.clone();
    backend.remove(old);
    backend.finish_page_updates(true);
    assert_eq!(backend.spares.len(), 1);
    let different = mask(backend, 4610, 64, 55);
    assert_ne!(
        backend.texture(different.texture_id).unwrap().texture,
        texture
    );
    let next = mask(backend, 4637, 70, 172);
    let id = next.texture_id;
    let page = backend.texture(id).unwrap();
    assert_eq!(page.texture, texture);
    assert_eq!(page.allocator.size(), etagere::Size::new(4672, 128));
    assert_eq!(next.bounds.origin, Point::default());
    let ctx = &backend.device_context;
    unsafe {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        page.texture.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.BindFlags = 0;
        let mut dest = None;
        backend
            .device
            .CreateTexture2D(&desc, None, Some(&mut dest))
            .unwrap();
        let dest = dest.unwrap();
        ctx.CopyResource(&dest, &page.texture);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&dest, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .unwrap();
        let exact = (0..70).all(|y| {
            let offset = y * mapped.RowPitch as usize;
            std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(offset), 4637)
                .iter()
                .all(|&v| v == 172)
        });
        ctx.Unmap(&dest, 0);
        assert!(exact);
    }
    backend.remove(next);
    backend.spares[0].returned =
        Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
    backend.finish_page_updates(true);
    assert!(backend.texture(id).is_none());
    assert!(backend.spares.is_empty());
    backend.remove(different);
    backend.remove(live);
    backend.finish_page_updates(true);
    assert!(backend.spares.is_empty());
    let active = mask(backend, 4608, 66, 7);
    let spare = mask(backend, 4608, 66, 8);
    backend.remove(spare);
    backend.finish_page_updates(false);
    assert!(backend.spares.is_empty());
    backend.remove(active);
}

#[test]
fn an_emptied_shared_page_serves_the_next_sample_and_no_longer() {
    let Some(atlas) = create_atlas() else { return };
    atlas.finish_page_updates(true);
    let size = Size {
        width: DevicePixels(560),
        height: DevicePixels(180),
    };
    let mask = |n| {
        AtlasKey::Coverage(RenderImageParams {
            image_id: ImageId(n),
            frame_index: 0,
        })
    };
    let put = |key| {
        atlas
            .get_or_insert_with(key, &mut || {
                Ok(Some((size, Cow::Owned(vec![0; 560 * 180]))))
            })
            .unwrap()
            .unwrap()
    };
    let spares = || atlas.state.lock().backend.spares.len();
    // The curves of one sample share a page, and all of them leave it before
    // the next sample's are painted.
    let old = [put(mask(80)), put(mask(81))];
    assert_eq!(old[0].texture_id, old[1].texture_id);
    let view = atlas.get_texture_view(old[0].texture_id).unwrap();
    atlas.remove(&mask(80));
    assert_eq!(spares(), 0);
    atlas.remove(&mask(81));
    assert!(atlas.get_texture_view(old[0].texture_id).is_none());
    assert_eq!(spares(), 1);
    // A colour image needs the other format and leaves the page alone.
    let color = insert_tile(&atlas, make_image_key(82), size);
    assert_ne!(atlas.get_texture_view(color.texture_id).unwrap(), view);
    let next = [put(mask(83)), put(mask(84))];
    assert_eq!(next[0].texture_id, next[1].texture_id);
    assert_eq!(atlas.get_texture_view(next[0].texture_id).unwrap(), view);
    assert_eq!(spares(), 0);
    // A page nothing asked for is released at the next draw...
    atlas.remove(&mask(83));
    atlas.remove(&mask(84));
    assert_eq!(spares(), 1);
    atlas.finish_page_updates(true);
    assert_eq!(spares(), 0);
    let later = put(mask(85));
    assert_ne!(atlas.get_texture_view(later.texture_id).unwrap(), view);
    // ...and at once in a window that is hidden or shows no wide chart.
    atlas.finish_page_updates(false);
    atlas.remove(&mask(85));
    assert_eq!(spares(), 0);
    assert!(atlas.get_texture_view(later.texture_id).is_none());
}
