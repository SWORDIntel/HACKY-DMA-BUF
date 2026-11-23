// SPDX-License-Identifier: LicenseRef-SRSL-1.1

use arxant_renderer::*;
use std::ptr;

unsafe fn new_renderer() -> *mut AtRenderer {
    let desc = AtRendererDesc {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
        flags: 0,
        _reserved: 0,
        preferred_device: ptr::null(),
    };
    let mut renderer = ptr::null_mut();
    assert_eq!(at_renderer_create(&desc, &mut renderer), AtResult::Success);
    renderer
}

fn glyph(index: u32, width: u32, height: u32, data: *const u8, len: usize) -> AtGlyphUpload {
    AtGlyphUpload {
        glyph_index: index,
        width,
        height,
        bearing_x: 1,
        bearing_y: 2,
        format: AtGlyphFormat::MonochromeMask as u32,
        _reserved: 0,
        data,
        data_len: len,
    }
}

fn batch(font_id: u64, glyphs: &[AtGlyphUpload]) -> AtGlyphBatch {
    AtGlyphBatch {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
        font_id,
        glyph_count: glyphs.len() as u32,
        _reserved: 0,
        glyphs: glyphs.as_ptr(),
    }
}

#[test]
fn oversized_image_and_glyph_keep_prior_resources() {
    unsafe {
        let renderer = new_renderer();
        let pixels = [11u8; 4];
        let mut image = AtImageUpload {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtImageUpload>() as u32,
            image_id: 7,
            revision: 1,
            width: 1,
            height: 1,
            stride: 4,
            format: AtPixelFormat::Rgba8 as u32,
            _reserved: 0,
            data: pixels.as_ptr(),
            data_len: pixels.len(),
        };
        assert_eq!(
            at_renderer_upload_image(renderer, &image),
            AtResult::Success
        );
        let original = glyph(3, 1, 1, pixels.as_ptr(), pixels.len());
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &batch(5, &[original])),
            AtResult::Success
        );

        // Both declarations have a valid small pointer, but cannot be dereferenced at
        // their advertised size. The limit must reject before touching payload memory.
        image.revision = 2;
        image.width = 4097;
        image.height = 4096;
        image.stride = 4097 * 4;
        image.data_len = image.stride as usize * image.height as usize;
        assert_eq!(
            at_renderer_upload_image(renderer, &image),
            AtResult::InvalidArgument
        );
        let oversized = glyph(3, 4097, 16384, pixels.as_ptr(), 4097 * 16384);
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &batch(5, &[oversized])),
            AtResult::InvalidArgument
        );

        let store = (&*(renderer as *const Renderer)).resources.read().unwrap();
        assert_eq!(store.images.get(&7).unwrap().revision, 1);
        assert_eq!(store.images.get(&7).unwrap().data, pixels);
        assert_eq!(store.glyphs.get(&(5, 3)).unwrap().data, vec![11]);
        drop(store);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn oversized_count_and_cumulative_batch_are_atomic() {
    unsafe {
        let renderer = new_renderer();
        let pixel = [29u8];
        let old = glyph(1, 1, 1, pixel.as_ptr(), 1);
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &batch(8, &[old])),
            AtResult::Success
        );

        let mut huge_count = batch(8, &[old]);
        huge_count.glyph_count = u32::MAX;
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &huge_count),
            AtResult::InvalidArgument
        );

        // Each glyph fits individually. Together they exceed the 64 MiB batch budget
        // once staging metadata is included; the first replacement must not commit.
        let pixels = vec![42u8; 32 * 1024 * 1024];
        let a = glyph(1, 8192, 4096, pixels.as_ptr(), pixels.len());
        let b = glyph(2, 8192, 4096, pixels.as_ptr(), pixels.len());
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &batch(8, &[a, b])),
            AtResult::InvalidArgument
        );
        let store = (&*(renderer as *const Renderer)).resources.read().unwrap();
        assert_eq!(store.glyphs.get(&(8, 1)).unwrap().data, pixel);
        assert!(!store.glyphs.contains_key(&(8, 2)));
        drop(store);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn renderer_stats_tracks_uploads_retire_and_active_surfaces() {
    unsafe {
        let renderer = new_renderer();
        let mut stats = AtRendererStats::default();
        assert_eq!(at_renderer_get_stats(renderer, &mut stats), AtResult::Success);
        assert_eq!(stats.active_surfaces, 0);
        assert_eq!(stats.original_upload_bytes, 0);
        assert_eq!(stats.host_bytes_allocated, 0);

        let glyph_pixels = [77u8; 16];
        let g = glyph(1, 4, 4, glyph_pixels.as_ptr(), glyph_pixels.len());
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &batch(10, &[g])),
            AtResult::Success
        );

        let img_pixels = [55u8; 32];
        let image = AtImageUpload {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtImageUpload>() as u32,
            image_id: 20,
            revision: 1,
            width: 4,
            height: 2,
            stride: 16,
            format: AtPixelFormat::Rgba8 as u32,
            _reserved: 0,
            data: img_pixels.as_ptr(),
            data_len: img_pixels.len(),
        };
        assert_eq!(at_renderer_upload_image(renderer, &image), AtResult::Success);

        assert_eq!(at_renderer_get_stats(renderer, &mut stats), AtResult::Success);
        assert_eq!(stats.original_upload_bytes, 48);
        assert_eq!(stats.host_bytes_allocated, 48);

        assert_eq!(at_renderer_retire_resource(renderer, 10), AtResult::Success);
        assert_eq!(at_renderer_get_stats(renderer, &mut stats), AtResult::Success);
        assert_eq!(stats.original_upload_bytes, 48);
        assert_eq!(stats.host_bytes_allocated, 32);

        let sdesc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 1,
            initial_extent: AtExtent { width: 4, height: 4 },
            scale_factor: 1.0,
            max_buffer_count: 1,
            flags: 0,
        };
        let mut surface = ptr::null_mut();
        assert_eq!(at_surface_create(renderer, &sdesc, &mut surface), AtResult::Success);
        assert_eq!(at_renderer_get_stats(renderer, &mut stats), AtResult::Success);
        assert_eq!(stats.active_surfaces, 1);

        at_surface_destroy(surface);
        assert_eq!(at_renderer_get_stats(renderer, &mut stats), AtResult::Success);
        assert_eq!(stats.active_surfaces, 0);

        at_renderer_retire_resource(renderer, 20);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_dmabuf_export_release_fd_accounting() {
    use arxant_renderer::surface::{RendererAccounting, ResourceStore, Surface};
    use arxant_renderer::vulkan::VulkanContext;
    use std::sync::atomic::Ordering;

    let desc = AtSurfaceDesc {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
        surface_id: 42,
        initial_extent: AtExtent { width: 8, height: 8 },
        scale_factor: 1.0,
        max_buffer_count: 1,
        flags: 0,
    };
    let resources = std::sync::Arc::new(std::sync::RwLock::new(ResourceStore::default()));
    let accounting = std::sync::Arc::new(RendererAccounting::default());
    let ctx = VulkanContext::new(None).ok().map(std::sync::Arc::new);

    let mut surface = Surface::new_for_renderer(
        &desc,
        ctx,
        false,
        false, // use_opaque_fd
        false, // require_opaque_fd
        true,  // use_dmabuf
        false, // require_dmabuf
        false, // strict_no_backend_fallback
        false, // strict_no_transport_fallback
        resources,
        accounting.clone(),
    )
    .expect("surface creation");

    let bg = AtBgRect {
        rect: AtRect { x: 0, y: 0, width: 8, height: 8 },
        color_rgba: 0xFF0000FF,
    };
    let batch = AtDrawBatch {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
        sequence: 1,
        resize_generation: 1,
        clip_rect: AtRect::default(),
        bg_rect_count: 1,
        bg_rects: &bg,
        text_run_count: 0,
        text_runs: ptr::null(),
        image_run_count: 0,
        image_runs: ptr::null(),
        damage_count: 0,
        damage_rects: ptr::null(),
    };
    assert_eq!(surface.submit(&batch), Ok(()));
    let baseline_fds = accounting.open_fds.load(Ordering::Acquire);

    if surface.use_dmabuf {
        // Live DMA-BUF export (+1 plane fd) and release (-1 on lease drop).
        let lease = surface.poll_dmabuf_frame().expect("dmabuf lease");
        assert_eq!(lease.num_planes, 1);
        assert_eq!(
            accounting.open_fds.load(Ordering::Acquire),
            baseline_fds.saturating_add(1)
        );
        drop(lease);
        assert_eq!(accounting.open_fds.load(Ordering::Acquire), baseline_fds);
    } else {
        // No DMA-BUF device (e.g. GTX 750): memory fallback owns no FDs.
        let lease = surface.poll_frame().expect("memory lease");
        assert_eq!(lease.memory_pixels.len(), 8 * 8 * 4);
        assert_eq!(accounting.open_fds.load(Ordering::Acquire), baseline_fds);
        drop(lease);
    }
}
