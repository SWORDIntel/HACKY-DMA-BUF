// SPDX-License-Identifier: LicenseRef-SRSL-1.1

//! Comprehensive ABI and unit tests for ARXANT Terminal renderer C ABI.

use arxant_renderer::abi::*;
use arxant_renderer::*;
use std::ffi::CString;
use std::ptr;

fn select_memory_transport(renderer: *mut AtRenderer) {
    unsafe {
        let policy = AtRoutePolicy {
            preferred_transport: AtTransportKind::Memory as u32,
            ..AtRoutePolicy::default()
        };
        assert_eq!(
            at_renderer_set_route_policy(renderer, &policy),
            AtResult::Success
        );
    }
}

#[test]
fn test_abi_version() {
    assert_eq!(at_renderer_abi_version(), 1);
}

#[test]
fn test_result_strings() {
    unsafe {
        let s = std::ffi::CStr::from_ptr(at_result_string(AtResult::Success));
        assert_eq!(s.to_str().unwrap(), "Success");

        let s = std::ffi::CStr::from_ptr(at_result_string(AtResult::NotReady));
        assert_eq!(s.to_str().unwrap(), "Not Ready");

        let s = std::ffi::CStr::from_ptr(at_result_string(AtResult::InvalidArgument));
        assert_eq!(s.to_str().unwrap(), "Invalid Argument");

        let s = std::ffi::CStr::from_ptr(at_result_string(AtResult::Unsupported));
        assert_eq!(s.to_str().unwrap(), "Unsupported Capability");

        let s = std::ffi::CStr::from_ptr(at_result_string(AtResult::OutOfMemory));
        assert_eq!(s.to_str().unwrap(), "Out of Memory");

        let s = std::ffi::CStr::from_ptr(at_result_string(AtResult::DeviceLost));
        assert_eq!(s.to_str().unwrap(), "Device Lost");
    }
}

#[test]
fn test_renderer_create_validation() {
    unsafe {
        // Null checks
        assert_eq!(at_renderer_create(ptr::null(), ptr::null_mut()), AtResult::InvalidArgument);

        let mut renderer: *mut AtRenderer = ptr::null_mut();
        assert_eq!(at_renderer_create(ptr::null(), &mut renderer), AtResult::InvalidArgument);

        // Invalid ABI version
        let desc_bad_ver = AtRendererDesc {
            abi_version: 999,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        assert_eq!(at_renderer_create(&desc_bad_ver, &mut renderer), AtResult::InvalidArgument);

        // Invalid struct size
        let desc_bad_size = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: 4,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        assert_eq!(at_renderer_create(&desc_bad_size, &mut renderer), AtResult::InvalidArgument);

        // Valid creation without device
        let desc_valid = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        assert_eq!(at_renderer_create(&desc_valid, &mut renderer), AtResult::Success);
        assert!(!renderer.is_null());
        at_renderer_destroy(renderer);

        // Valid creation with preferred device string
        let dev_name = CString::new("NVIDIA GeForce GTX 750").unwrap();
        let desc_dev = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 1,
            _reserved: 0,
            preferred_device: dev_name.as_ptr(),
        };
        renderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&desc_dev, &mut renderer), AtResult::Success);
        assert!(!renderer.is_null());
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_oversize_damage_preserves_one_buffer_frame_and_sequence() {
    unsafe {
        let renderer_desc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&renderer_desc, &mut renderer), AtResult::Success);
        select_memory_transport(renderer);
        let surface_desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 204,
            initial_extent: AtExtent { width: 4, height: 4 },
            scale_factor: 1.0,
            max_buffer_count: 1,
            flags: 0,
        };
        let mut surface = ptr::null_mut();
        assert_eq!(at_surface_create(renderer, &surface_desc, &mut surface), AtResult::Success);

        let damage = AtRect { x: 1, y: 1, width: 2, height: 2 };
        let mut batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 0,
            resize_generation: 1,
            clip_rect: AtRect::default(),
            bg_rect_count: 0,
            bg_rects: ptr::null(),
            text_run_count: 0,
            text_runs: ptr::null(),
            image_run_count: 0,
            image_runs: ptr::null(),
            damage_count: 65_537,
            damage_rects: &damage,
        };
        let bg = AtBgRect::default();
        let text = AtTextRun::default();
        let image = AtImageRun::default();
        let oversized = [
            AtDrawBatch {
                bg_rect_count: (1_048_576 / std::mem::size_of::<AtBgRect>() + 1) as u32,
                bg_rects: &bg,
                damage_count: 0,
                ..batch
            },
            AtDrawBatch {
                text_run_count: (1_048_576 / std::mem::size_of::<AtTextRun>() + 1) as u32,
                text_runs: &text,
                damage_count: 0,
                ..batch
            },
            AtDrawBatch {
                image_run_count: (1_048_576 / std::mem::size_of::<AtImageRun>() + 1) as u32,
                image_runs: &image,
                damage_count: 0,
                ..batch
            },
        ];
        for oversized_batch in &oversized {
            assert_eq!(at_surface_submit(surface, oversized_batch), AtResult::InvalidArgument);
        }
        // The single valid pointer must not be interpreted as a 65,537-element array.
        assert_eq!(at_surface_submit(surface, &batch), AtResult::InvalidArgument);
        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::NotReady);

        batch.damage_count = 1;
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        for oversized_batch in &oversized {
            assert_eq!(at_surface_submit(surface, oversized_batch), AtResult::InvalidArgument);
        }
        batch.damage_count = 65_537;
        assert_eq!(at_surface_submit(surface, &batch), AtResult::InvalidArgument);
        batch.damage_count = 1;
        assert_eq!(at_surface_submit(surface, &batch), AtResult::NotReady);
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        assert_eq!(frame.sequence, 1);
        assert_eq!(frame.damage_count, 1);
        assert_eq!(*frame.damage_rects, damage);
        assert_eq!(frame.memory_size, 64);
        assert_eq!(at_surface_submit(surface, &batch), AtResult::NotReady);
        at_frame_release(&mut frame);

        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        assert_eq!(frame.sequence, 2);
        assert_eq!(*frame.damage_rects, damage);
        at_frame_release(&mut frame);
        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_surface_lifecycle_and_bounded_pool() {
    unsafe {
        let desc_ren = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer: *mut AtRenderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&desc_ren, &mut renderer), AtResult::Success);
        select_memory_transport(renderer);

        let mut surface: *mut AtSurface = ptr::null_mut();

        // Invalid zero extent
        let surf_desc_zero = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 101,
            initial_extent: AtExtent { width: 0, height: 100 },
            scale_factor: 1.0,
            max_buffer_count: 3,
            flags: 0,
        };
        assert_eq!(at_surface_create(renderer, &surf_desc_zero, &mut surface), AtResult::InvalidArgument);

        // Valid surface
        let surf_desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 101,
            initial_extent: AtExtent { width: 640, height: 480 },
            scale_factor: 1.0,
            max_buffer_count: 3,
            flags: 0,
        };
        assert_eq!(at_surface_create(renderer, &surf_desc, &mut surface), AtResult::Success);
        assert!(!surface.is_null());

        // Polling an empty surface returns NotReady
        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::NotReady);

        // Submit 3 frames to fill the bounded pool (pool size = 3)
        let bg_color = 0xFF0000FFu32; // Red
        let bg = AtBgRect {
            rect: AtRect { x: 0, y: 0, width: 320, height: 240 },
            color_rgba: bg_color,
        };
        let batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 1,
            resize_generation: 1,
            clip_rect: AtRect { x: 0, y: 0, width: 640, height: 480 },
            bg_rect_count: 1,
            bg_rects: &bg,
            text_run_count: 0,
            text_runs: ptr::null(),
            image_run_count: 0,
            image_runs: ptr::null(),
            damage_count: 0,
            damage_rects: ptr::null(),
        };

        // Frame 1
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        // Frame 2
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        // Frame 3
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);

        // Submitting frame 4 before release returns NotReady per bounded pool contract
        assert_eq!(at_surface_submit(surface, &batch), AtResult::NotReady);

        // Poll frame 1
        let mut frame1 = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut frame1), AtResult::Success);
        assert_eq!(frame1.surface_id, 101);
        assert_eq!(frame1.sequence, 1);
        assert_eq!(frame1.resize_generation, 1);
        assert_eq!(frame1.extent.width, 640);
        assert_eq!(frame1.extent.height, 480);
        assert_eq!(frame1.kind, AtFrameKind::Memory as u32);
        assert!(!frame1.memory_pixels.is_null());
        assert!(frame1.release.is_some());

        // Check rendered pixel color at (10, 10)
        let pixel_bytes = std::slice::from_raw_parts(frame1.memory_pixels as *const u8, frame1.memory_size);
        let pixel_offset = (10 * (640 * 4) + 10 * 4) as usize;
        let rendered_pixel = u32::from_ne_bytes([
            pixel_bytes[pixel_offset],
            pixel_bytes[pixel_offset + 1],
            pixel_bytes[pixel_offset + 2],
            pixel_bytes[pixel_offset + 3],
        ]);
        assert_eq!(rendered_pixel, bg_color);

        // Release frame 1
        at_frame_release(&mut frame1);
        assert!(frame1.release.is_none());
        assert!(frame1.memory_pixels.is_null());

        // Now that one slot is released, submission can succeed again
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);

        // Test resize invalidates old-generation frames
        let new_extent = AtExtent { width: 800, height: 600 };
        assert_eq!(at_surface_resize(surface, &new_extent), AtResult::Success);

        // After resize, ready queue was purged
        let mut frame_resized = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut frame_resized), AtResult::NotReady);

        // Submitting on new size works and carries new generation
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        assert_eq!(at_surface_poll_frame(surface, &mut frame_resized), AtResult::Success);
        assert_eq!(frame_resized.resize_generation, 2);
        assert_eq!(frame_resized.extent.width, 800);
        assert_eq!(frame_resized.extent.height, 600);
        at_frame_release(&mut frame_resized);

        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_frame_lease_survives_resize_and_surface_destroy() {
    unsafe {
        let renderer_desc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer = ptr::null_mut();
        assert_eq!(
            at_renderer_create(&renderer_desc, &mut renderer),
            AtResult::Success
        );
        select_memory_transport(renderer);

        let surface_desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 202,
            initial_extent: AtExtent {
                width: 4,
                height: 4,
            },
            scale_factor: 1.0,
            max_buffer_count: 1,
            flags: 0,
        };
        let mut surface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &surface_desc, &mut surface),
            AtResult::Success
        );

        let bg = AtBgRect {
            rect: AtRect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            color_rgba: 0xFF0000FF,
        };
        let batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 7,
            resize_generation: 1,
            clip_rect: AtRect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            bg_rect_count: 1,
            bg_rects: &bg,
            text_run_count: 0,
            text_runs: ptr::null(),
            image_run_count: 0,
            image_runs: ptr::null(),
            damage_count: 0,
            damage_rects: ptr::null(),
        };
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);

        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        let pixels =
            std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        assert_eq!(&pixels[..4], &0xFF0000FFu32.to_ne_bytes());

        let resized = AtExtent {
            width: 256,
            height: 256,
        };
        assert_eq!(at_surface_resize(surface, &resized), AtResult::Success);
        assert_eq!(&pixels[..4], &0xFF0000FFu32.to_ne_bytes());

        at_surface_destroy(surface);
        assert_eq!(&pixels[..4], &0xFF0000FFu32.to_ne_bytes());
        at_frame_release(&mut frame);
        assert!(frame.memory_pixels.is_null());
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_old_frame_release_does_not_unlock_resized_buffer() {
    unsafe {
        let renderer_desc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer = ptr::null_mut();
        assert_eq!(
            at_renderer_create(&renderer_desc, &mut renderer),
            AtResult::Success
        );
        select_memory_transport(renderer);

        let surface_desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 203,
            initial_extent: AtExtent {
                width: 4,
                height: 4,
            },
            scale_factor: 1.0,
            max_buffer_count: 1,
            flags: 0,
        };
        let mut surface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &surface_desc, &mut surface),
            AtResult::Success
        );

        let bg = AtBgRect {
            rect: AtRect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            color_rgba: 0xFF0000FF,
        };
        let batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 1,
            resize_generation: 1,
            clip_rect: AtRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            bg_rect_count: 1,
            bg_rects: &bg,
            text_run_count: 0,
            text_runs: ptr::null(),
            image_run_count: 0,
            image_runs: ptr::null(),
            damage_count: 0,
            damage_rects: ptr::null(),
        };
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        let mut old_frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut old_frame),
            AtResult::Success
        );
        assert_eq!(old_frame.resize_generation, 1);
        assert_eq!(old_frame.memory_size, 4 * 4 * 4);
        assert_eq!(
            std::slice::from_raw_parts(old_frame.memory_pixels as *const u8, 4),
            &0xFF0000FFu32.to_ne_bytes()
        );

        let resized = AtExtent {
            width: 8,
            height: 8,
        };
        assert_eq!(at_surface_resize(surface, &resized), AtResult::Success);
        assert_eq!(
            std::slice::from_raw_parts(old_frame.memory_pixels as *const u8, 4),
            &0xFF0000FFu32.to_ne_bytes()
        );
        let resized_bg = AtBgRect {
            rect: AtRect {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
            color_rgba: 0xFF00FF00,
        };
        let resized_batch = AtDrawBatch {
            bg_rects: &resized_bg,
            resize_generation: 2,
            ..batch
        };
        assert_eq!(
            at_surface_submit(surface, &resized_batch),
            AtResult::Success
        );
        let mut new_frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut new_frame),
            AtResult::Success
        );
        assert_eq!(new_frame.resize_generation, 2);
        assert_eq!(new_frame.memory_size, 8 * 8 * 4);
        assert_eq!(
            std::slice::from_raw_parts(old_frame.memory_pixels as *const u8, 4),
            &0xFF0000FFu32.to_ne_bytes()
        );
        assert_eq!(
            std::slice::from_raw_parts(new_frame.memory_pixels as *const u8, 4),
            &0xFF00FF00u32.to_ne_bytes()
        );

        at_frame_release(&mut old_frame);
        assert_eq!(
            at_surface_submit(surface, &resized_batch),
            AtResult::NotReady
        );
        at_frame_release(&mut new_frame);
        assert_eq!(
            at_surface_submit(surface, &resized_batch),
            AtResult::Success
        );

        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_resource_uploads_and_retire() {
    unsafe {
        let desc_ren = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer: *mut AtRenderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&desc_ren, &mut renderer), AtResult::Success);

        // Upload glyph
        let glyph_data = [255u8; 64];
        let glyph_up = AtGlyphUpload {
            glyph_index: 42,
            width: 8,
            height: 8,
            bearing_x: 0,
            bearing_y: 8,
            format: AtGlyphFormat::MonochromeMask as u32,
            _reserved: 0,
            data: glyph_data.as_ptr(),
            data_len: glyph_data.len(),
        };
        let glyph_batch = AtGlyphBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
            font_id: 1,
            glyph_count: 1,
            _reserved: 0,
            glyphs: &glyph_up,
        };
        assert_eq!(at_renderer_upload_glyphs(renderer, &glyph_batch), AtResult::Success);

        // Upload image
        let img_data = [128u8; 16];
        let img_up = AtImageUpload {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtImageUpload>() as u32,
            image_id: 10,
            revision: 1,
            width: 2,
            height: 2,
            stride: 8,
            format: AtPixelFormat::Rgba8 as u32,
            _reserved: 0,
            data: img_data.as_ptr(),
            data_len: img_data.len(),
        };
        assert_eq!(at_renderer_upload_image(renderer, &img_up), AtResult::Success);

        // Retire resources
        assert_eq!(at_renderer_retire_resource(renderer, 1), AtResult::Success);
        assert_eq!(at_renderer_retire_resource(renderer, 10), AtResult::Success);

        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_upload_validation_and_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Renderer>();
    assert_send_sync::<ResourceStore>();
    assert_send_sync::<surface::Surface>();
    assert_send_sync::<surface::FrameLease>();

    unsafe {
        let desc_ren = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer: *mut AtRenderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&desc_ren, &mut renderer), AtResult::Success);

        // Undersized monochrome glyph buffer
        let small_buf = [255u8; 4];
        let bad_mono = AtGlyphUpload {
            glyph_index: 1,
            width: 4,
            height: 4,
            bearing_x: 0,
            bearing_y: 4,
            format: AtGlyphFormat::MonochromeMask as u32,
            _reserved: 0,
            data: small_buf.as_ptr(),
            data_len: small_buf.len(),
        };
        let batch_bad_mono = AtGlyphBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
            font_id: 1,
            glyph_count: 1,
            _reserved: 0,
            glyphs: &bad_mono,
        };
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &batch_bad_mono),
            AtResult::InvalidArgument
        );

        // Null glyph data with non-zero dimensions
        let null_glyph = AtGlyphUpload {
            glyph_index: 2,
            width: 2,
            height: 2,
            bearing_x: 0,
            bearing_y: 2,
            format: AtGlyphFormat::ColorRgba8 as u32,
            _reserved: 0,
            data: ptr::null(),
            data_len: 16,
        };
        let batch_null = AtGlyphBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
            font_id: 1,
            glyph_count: 1,
            _reserved: 0,
            glyphs: &null_glyph,
        };
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &batch_null),
            AtResult::InvalidArgument
        );

        // Invalid glyph format
        let bad_fmt_glyph = AtGlyphUpload {
            glyph_index: 3,
            width: 2,
            height: 2,
            bearing_x: 0,
            bearing_y: 2,
            format: 99,
            _reserved: 0,
            data: small_buf.as_ptr(),
            data_len: 4,
        };
        let batch_bad_fmt = AtGlyphBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
            font_id: 1,
            glyph_count: 1,
            _reserved: 0,
            glyphs: &bad_fmt_glyph,
        };
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &batch_bad_fmt),
            AtResult::InvalidArgument
        );

        // Invalid image format
        let img_data = [255u8; 16];
        let mut img_up = AtImageUpload {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtImageUpload>() as u32,
            image_id: 50,
            revision: 1,
            width: 2,
            height: 2,
            stride: 8,
            format: AtPixelFormat::Unknown as u32,
            _reserved: 0,
            data: img_data.as_ptr(),
            data_len: img_data.len(),
        };
        assert_eq!(
            at_renderer_upload_image(renderer, &img_up),
            AtResult::InvalidArgument
        );

        // Undersized image stride
        img_up.format = AtPixelFormat::Rgba8 as u32;
        img_up.stride = 4;
        assert_eq!(
            at_renderer_upload_image(renderer, &img_up),
            AtResult::InvalidArgument
        );

        // Undersized image data_len
        img_up.stride = 8;
        img_up.data_len = 12;
        assert_eq!(
            at_renderer_upload_image(renderer, &img_up),
            AtResult::InvalidArgument
        );

        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_required_vulkan_single_mask_submit_and_partial_background_fallback() {
    unsafe {
        let renderer_desc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: AT_RENDERER_REQUIRE_VULKAN,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer = ptr::null_mut();
        assert_eq!(
            at_renderer_create(&renderer_desc, &mut renderer),
            AtResult::Success
        );
        select_memory_transport(renderer);
        let surface_desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 302,
            initial_extent: AtExtent {
                width: 8,
                height: 6,
            },
            scale_factor: 1.0,
            max_buffer_count: 1,
            flags: 0,
        };
        let mut surface = ptr::null_mut();
        match at_surface_create(renderer, &surface_desc, &mut surface) {
            AtResult::Unsupported => {
                at_renderer_destroy(renderer);
                return;
            }
            result => assert_eq!(result, AtResult::Success),
        }
        let mask = [255u8, 128, 0, 64, 255, 255];
        let upload = AtGlyphUpload {
            glyph_index: 65,
            width: 3,
            height: 2,
            bearing_x: 0,
            bearing_y: 0,
            format: AtGlyphFormat::MonochromeMask as u32,
            _reserved: 0,
            data: mask.as_ptr(),
            data_len: mask.len(),
        };
        let glyphs = AtGlyphBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
            font_id: 7,
            glyph_count: 1,
            _reserved: 0,
            glyphs: &upload,
        };
        assert_eq!(
            at_renderer_upload_glyphs(renderer, &glyphs),
            AtResult::Success
        );
        let bg = AtBgRect {
            rect: AtRect {
                x: 0,
                y: 0,
                width: 8,
                height: 6,
            },
            color_rgba: u32::from_ne_bytes([20, 40, 60, 255]),
        };
        let run = AtTextRun {
            font_id: 7,
            glyph_index: 65,
            x: 2,
            y: 1,
            color_rgba: u32::from_ne_bytes([200, 100, 50, 128]),
            _reserved: 0,
        };
        let batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 11,
            resize_generation: 1,
            clip_rect: AtRect {
                x: 3,
                y: 1,
                width: 2,
                height: 2,
            },
            bg_rect_count: 1,
            bg_rects: &bg,
            text_run_count: 1,
            text_runs: &run,
            image_run_count: 0,
            image_runs: ptr::null(),
            damage_count: 0,
            damage_rects: ptr::null(),
        };
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        assert_eq!(frame.sequence, 11);
        let pixels =
            std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        let px = |x: usize, y: usize| &pixels[(y * 8 + x) * 4..][..4];
        assert_eq!(px(2, 1), &[20, 40, 60, 255]);
        assert_eq!(px(4, 1), &[20, 40, 60, 255]);
        assert_eq!(px(0, 0), &[20, 40, 60, 255]);
        let once = [65i16, 55, 57, 255];
        for (actual, expected) in px(3, 1).iter().zip(once) {
            assert!(
                (i16::from(*actual) - expected).abs() <= 2,
                "glyph blended more than once"
            );
        }
        assert_eq!(px(3, 2)[3], 255);
        at_frame_release(&mut frame);

        let partial = AtBgRect {
            rect: AtRect {
                x: 3,
                y: 1,
                width: 1,
                height: 1,
            },
            color_rgba: u32::from_ne_bytes([100, 20, 0, 255]),
        };
        let fallback_batch = AtDrawBatch {
            sequence: 12,
            bg_rects: &partial,
            ..batch
        };
        assert_eq!(
            at_surface_submit(surface, &fallback_batch),
            AtResult::Success
        );
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        let pixels =
            std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        assert_eq!(&pixels[(1 * 8 + 3) * 4..][..4], &[125, 40, 13, 255]);
        assert_eq!(&pixels[(1 * 8 + 2) * 4..][..4], &[0, 0, 0, 0]);
        at_frame_release(&mut frame);

        let green_pixel = [0u8, 255, 0, 255];
        let magenta_pixel = [255u8, 0, 255, 255];
        for (image_id, data) in [(301, &green_pixel), (302, &magenta_pixel)] {
            let upload = AtImageUpload {
                abi_version: AT_RENDERER_ABI_VERSION,
                struct_size: std::mem::size_of::<AtImageUpload>() as u32,
                image_id,
                revision: 1,
                width: 1,
                height: 1,
                stride: 4,
                format: AtPixelFormat::Rgba8 as u32,
                _reserved: 0,
                data: data.as_ptr(),
                data_len: data.len(),
            };
            assert_eq!(
                at_renderer_upload_image(renderer, &upload),
                AtResult::Success
            );
        }
        let image_runs = [
            AtImageRun {
                image_id: 301,
                src_rect: AtRect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                dst_rect: AtRect {
                    x: 4,
                    y: 1,
                    width: 1,
                    height: 1,
                },
                layer: 0,
                _reserved: 0,
            },
            AtImageRun {
                image_id: 302,
                src_rect: AtRect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                dst_rect: AtRect {
                    x: 3,
                    y: 1,
                    width: 1,
                    height: 1,
                },
                layer: 2,
                _reserved: 0,
            },
        ];
        let image_backgrounds = [bg, partial];
        let image_batch = AtDrawBatch {
            sequence: 22,
            bg_rect_count: image_backgrounds.len() as u32,
            bg_rects: image_backgrounds.as_ptr(),
            image_run_count: image_runs.len() as u32,
            image_runs: image_runs.as_ptr(),
            ..batch
        };
        assert_eq!(
            at_surface_submit(surface, &image_batch),
            AtResult::Success
        );
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        assert_eq!(frame.sequence, 22);
        let pixels =
            std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        assert_eq!(&pixels[(1 * 8 + 4) * 4..][..4], &green_pixel);
        assert_eq!(&pixels[(1 * 8 + 3) * 4..][..4], &magenta_pixel);
        for (actual, expected) in pixels[(2 * 8 + 3) * 4..][..4]
            .iter()
            .zip([110i16, 70, 55, 255])
        {
            assert!((i16::from(*actual) - expected).abs() <= 2);
        }
        at_frame_release(&mut frame);

        let red = AtBgRect {
            rect: AtRect {
                x: 2,
                y: 1,
                width: 3,
                height: 2,
            },
            color_rgba: u32::from_ne_bytes([100, 20, 0, 255]),
        };
        let blue = AtBgRect {
            rect: AtRect {
                x: 3,
                y: 1,
                width: 2,
                height: 1,
            },
            color_rgba: u32::from_ne_bytes([0, 70, 90, 255]),
        };
        let layered = [bg, red, blue];
        let layered_batch = AtDrawBatch {
            sequence: 19,
            bg_rect_count: layered.len() as u32,
            bg_rects: layered.as_ptr(),
            ..batch
        };
        assert_eq!(
            at_surface_submit(surface, &layered_batch),
            AtResult::Success
        );
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        let pixels =
            std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        let px = |x: usize, y: usize| &pixels[(y * 8 + x) * 4..][..4];
        assert_eq!(px(2, 1), &[20, 40, 60, 255]); // outside clip
        assert_eq!(px(4, 1), &[0, 70, 90, 255]); // second rect wins
        assert_eq!(px(4, 2), &[150, 60, 25, 255]); // first rect beneath text
        assert_eq!(px(5, 1), &[20, 40, 60, 255]);
        for (actual, expected) in px(3, 1).iter().zip([50i16, 77, 80, 255]) {
            assert!((i16::from(*actual) - expected).abs() <= 2);
        }
        at_frame_release(&mut frame);

        let alpha = AtBgRect {
            color_rgba: u32::from_ne_bytes([200, 0, 0, 128]),
            ..red
        };
        let translucent = [bg, alpha];
        let alpha_batch = AtDrawBatch {
            sequence: 20,
            bg_rect_count: 2,
            bg_rects: translucent.as_ptr(),
            text_run_count: 0,
            text_runs: ptr::null(),
            ..batch
        };
        assert_eq!(at_surface_submit(surface, &alpha_batch), AtResult::Success);
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        let pixels =
            std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        assert_eq!(&pixels[(1 * 8 + 3) * 4..][..4], &[110, 20, 30, 255]);
        assert_eq!(&pixels[(1 * 8 + 2) * 4..][..4], &[20, 40, 60, 255]);
        at_frame_release(&mut frame);

        let runs = [run, run];
        let two_run_batch = AtDrawBatch {
            sequence: 13,
            text_run_count: 2,
            text_runs: runs.as_ptr(),
            ..batch
        };
        assert_eq!(at_surface_submit(surface, &two_run_batch), AtResult::Success);
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        let pixels =
            std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        assert_eq!(&pixels[(1 * 8 + 3) * 4..][..4], &[99, 66, 56, 255]);
        at_frame_release(&mut frame);

        let green = AtTextRun {
            color_rgba: u32::from_ne_bytes([0, 255, 0, 128]),
            ..run
        };
        let ordered = [run, green];
        let ordered_batch = AtDrawBatch {
            sequence: 16,
            text_runs: ordered.as_ptr(),
            text_run_count: 2,
            ..batch
        };
        assert_eq!(
            at_surface_submit(surface, &ordered_batch),
            AtResult::Success
        );
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        assert_eq!(frame.sequence, 16);
        let pixels =
            std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        for (actual, expected) in pixels[(1 * 8 + 3) * 4..][..4]
            .iter()
            .zip([49i16, 105, 43, 255])
        {
            assert!((i16::from(*actual) - expected).abs() <= 2);
        }
        at_frame_release(&mut frame);

        let missing = AtTextRun {
            glyph_index: 999,
            ..green
        };
        let missing_runs = [run, missing];
        let missing_batch = AtDrawBatch {
            sequence: 17,
            text_runs: missing_runs.as_ptr(),
            text_run_count: 2,
            ..batch
        };
        assert_eq!(
            at_surface_submit(surface, &missing_batch),
            AtResult::Success
        );
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        let pixels =
            std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        for (actual, expected) in pixels[(1 * 8 + 3) * 4..][..4].iter().zip(once) {
            assert!((i16::from(*actual) - expected).abs() <= 2);
        }
        at_frame_release(&mut frame);

        let many = [run; 129];
        let capped_batch = AtDrawBatch {
            sequence: 18,
            text_runs: many.as_ptr(),
            text_run_count: many.len() as u32,
            ..batch
        };
        assert_eq!(
            at_surface_submit(surface, &capped_batch),
            AtResult::Success
        );
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        assert_eq!(frame.sequence, 18);
        at_frame_release(&mut frame);

        let offscreen_run = AtTextRun {
            x: i32::MIN,
            ..run
        };
        for fallback_batch in [
            AtDrawBatch {
                sequence: 14,
                clip_rect: AtRect {
                    x: 100,
                    y: 100,
                    width: 1,
                    height: 1,
                },
                ..batch
            },
            AtDrawBatch {
                sequence: 15,
                clip_rect: AtRect::default(),
                text_runs: &offscreen_run,
                ..batch
            },
        ] {
            assert_eq!(
                at_surface_submit(surface, &fallback_batch),
                AtResult::Success
            );
            assert_eq!(
                at_surface_poll_frame(surface, &mut frame),
                AtResult::Success
            );
            let pixels =
                std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
            assert_eq!(
                &pixels[(1 * 8 + 3) * 4..][..4],
                &bg.color_rgba.to_ne_bytes()
            );
            at_frame_release(&mut frame);
        }

        assert_eq!(
            at_surface_submit(surface, &layered_batch),
            AtResult::Success
        );
        let mut old = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut old), AtResult::Success);
        let old_pixels =
            std::slice::from_raw_parts(old.memory_pixels as *const u8, old.memory_size);
        assert_eq!(&old_pixels[(1 * 8 + 4) * 4..][..4], &[0, 70, 90, 255]);
        assert_eq!(
            at_surface_resize(
                surface,
                &AtExtent {
                    width: 10,
                    height: 8
                }
            ),
            AtResult::Success
        );
        let new_bg = AtBgRect {
            rect: AtRect {
                x: 0,
                y: 0,
                width: 10,
                height: 8,
            },
            color_rgba: u32::from_ne_bytes([10, 20, 30, 255]),
        };
        let new_partial = AtBgRect {
            rect: AtRect {
                x: 3,
                y: 1,
                width: 2,
                height: 2,
            },
            color_rgba: u32::from_ne_bytes([90, 100, 110, 255]),
        };
        let new_rects = [new_bg, new_partial];
        let resized_batch = AtDrawBatch {
            sequence: 21,
            resize_generation: 2,
            bg_rect_count: 2,
            bg_rects: new_rects.as_ptr(),
            ..batch
        };
        assert_eq!(
            at_surface_submit(surface, &resized_batch),
            AtResult::Success
        );
        let mut resized = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut resized),
            AtResult::Success
        );
        assert_eq!(resized.resize_generation, 2);
        let new_pixels =
            std::slice::from_raw_parts(resized.memory_pixels as *const u8, resized.memory_size);
        assert_eq!(&new_pixels[(1 * 10 + 4) * 4..][..4], &[90, 100, 110, 255]);
        assert_eq!(&old_pixels[(1 * 8 + 4) * 4..][..4], &[0, 70, 90, 255]);
        at_frame_release(&mut old);
        assert_eq!(
            at_surface_submit(surface, &resized_batch),
            AtResult::NotReady
        );
        at_frame_release(&mut resized);
        assert_eq!(
            at_surface_submit(surface, &resized_batch),
            AtResult::Success
        );

        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_monochrome_glyph_tint_clipping_and_retire() {
    unsafe {
        let desc_ren = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer: *mut AtRenderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&desc_ren, &mut renderer), AtResult::Success);
        select_memory_transport(renderer);

        let surf_desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 301,
            initial_extent: AtExtent { width: 16, height: 16 },
            scale_factor: 1.0,
            max_buffer_count: 2,
            flags: 0,
        };
        let mut surface: *mut AtSurface = ptr::null_mut();
        assert_eq!(at_surface_create(renderer, &surf_desc, &mut surface), AtResult::Success);

        let glyph_mask: [u8; 16] = [
            255, 128, 0, 255,
            255, 255, 255, 255,
            0, 0, 255, 255,
            64, 128, 192, 255,
        ];
        let glyph_up = AtGlyphUpload {
            glyph_index: 65,
            width: 4,
            height: 4,
            bearing_x: 0,
            bearing_y: 4,
            format: AtGlyphFormat::MonochromeMask as u32,
            _reserved: 0,
            data: glyph_mask.as_ptr(),
            data_len: glyph_mask.len(),
        };
        let glyph_batch = AtGlyphBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
            font_id: 7,
            glyph_count: 1,
            _reserved: 0,
            glyphs: &glyph_up,
        };
        assert_eq!(at_renderer_upload_glyphs(renderer, &glyph_batch), AtResult::Success);

        let black = u32::from_ne_bytes([0, 0, 0, 255]);
        let tint = u32::from_ne_bytes([200, 100, 50, 255]);
        let bg = AtBgRect {
            rect: AtRect { x: 0, y: 0, width: 16, height: 16 },
            color_rgba: black,
        };
        let text = AtTextRun {
            font_id: 7,
            glyph_index: 65,
            x: 2,
            y: 2,
            color_rgba: tint,
            _reserved: 0,
        };
        let batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 1,
            resize_generation: 1,
            clip_rect: AtRect { x: 2, y: 2, width: 3, height: 3 },
            bg_rect_count: 1,
            bg_rects: &bg,
            text_run_count: 1,
            text_runs: &text,
            image_run_count: 0,
            image_runs: ptr::null(),
            damage_count: 0,
            damage_rects: ptr::null(),
        };
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);

        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        let pixels = std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        let px = |x: usize, y: usize| -> [u8; 4] {
            let off = (y * 16 + x) * 4;
            [pixels[off], pixels[off + 1], pixels[off + 2], pixels[off + 3]]
        };
        assert_eq!(px(2, 2), [200, 100, 50, 255]);
        assert_eq!(px(3, 2), [100, 50, 25, 255]);
        assert_eq!(px(4, 2), [0, 0, 0, 255]);
        // Clipped outside clip_rect (2,2,3,3)
        assert_eq!(px(5, 2), [0, 0, 0, 255]);
        assert_eq!(px(2, 5), [0, 0, 0, 255]);
        at_frame_release(&mut frame);

        // Zeroed clip_rect {0,0,0,0} treats clip as full surface extent
        let batch_zero_clip = AtDrawBatch {
            clip_rect: AtRect::default(),
            sequence: 2,
            ..batch
        };
        assert_eq!(at_surface_submit(surface, &batch_zero_clip), AtResult::Success);
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        let pixels = std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        let px = |x: usize, y: usize| -> [u8; 4] {
            let off = (y * 16 + x) * 4;
            [pixels[off], pixels[off + 1], pixels[off + 2], pixels[off + 3]]
        };
        assert_eq!(px(5, 2), [200, 100, 50, 255]);
        assert_eq!(px(5, 5), [200, 100, 50, 255]);
        at_frame_release(&mut frame);

        // Retire font_id = 7 and verify glyph is no longer drawn
        assert_eq!(at_renderer_retire_resource(renderer, 7), AtResult::Success);
        let batch_after_retire = AtDrawBatch {
            sequence: 3,
            ..batch_zero_clip
        };
        assert_eq!(at_surface_submit(surface, &batch_after_retire), AtResult::Success);
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        let pixels = std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        let off = (2 * 16 + 2) * 4;
        assert_eq!(&pixels[off..off + 4], &[0, 0, 0, 255]);
        at_frame_release(&mut frame);

        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_color_rgba8_glyph_and_renderer_destroyed_before_surface() {
    unsafe {
        let desc_ren = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer: *mut AtRenderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&desc_ren, &mut renderer), AtResult::Success);
        select_memory_transport(renderer);

        let surf_desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 302,
            initial_extent: AtExtent { width: 8, height: 8 },
            scale_factor: 1.0,
            max_buffer_count: 2,
            flags: 0,
        };
        let mut surface: *mut AtSurface = ptr::null_mut();
        assert_eq!(at_surface_create(renderer, &surf_desc, &mut surface), AtResult::Success);

        let color_glyph_pixels: [u8; 16] = [
            255, 128, 0, 255, // (0,0) opaque orange
            128, 0, 0, 128,   // (1,0) 50% premul red
            0, 0, 0, 0,       // (0,1) transparent
            0, 200, 200, 255, // (1,1) opaque cyan
        ];
        let glyph_up = AtGlyphUpload {
            glyph_index: 1,
            width: 2,
            height: 2,
            bearing_x: 0,
            bearing_y: 2,
            format: AtGlyphFormat::ColorRgba8 as u32,
            _reserved: 0,
            data: color_glyph_pixels.as_ptr(),
            data_len: color_glyph_pixels.len(),
        };
        let glyph_batch = AtGlyphBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
            font_id: 9,
            glyph_count: 1,
            _reserved: 0,
            glyphs: &glyph_up,
        };
        assert_eq!(at_renderer_upload_glyphs(renderer, &glyph_batch), AtResult::Success);

        // Destroy renderer BEFORE submitting to surface (Arc<RwLock<ResourceStore>> keeps resources alive)
        at_renderer_destroy(renderer);

        let bg_color = u32::from_ne_bytes([10, 20, 40, 255]);
        let bg = AtBgRect {
            rect: AtRect { x: 0, y: 0, width: 8, height: 8 },
            color_rgba: bg_color,
        };
        let text = AtTextRun {
            font_id: 9,
            glyph_index: 1,
            x: 3,
            y: 3,
            color_rgba: 0,
            _reserved: 0,
        };
        let batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 1,
            resize_generation: 1,
            clip_rect: AtRect::default(),
            bg_rect_count: 1,
            bg_rects: &bg,
            text_run_count: 1,
            text_runs: &text,
            image_run_count: 0,
            image_runs: ptr::null(),
            damage_count: 0,
            damage_rects: ptr::null(),
        };
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);

        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        let pixels = std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        let px = |x: usize, y: usize| -> [u8; 4] {
            let off = (y * 8 + x) * 4;
            [pixels[off], pixels[off + 1], pixels[off + 2], pixels[off + 3]]
        };
        assert_eq!(px(3, 3), [255, 128, 0, 255]);
        assert_eq!(px(4, 3), [133, 10, 20, 255]);
        assert_eq!(px(3, 4), [10, 20, 40, 255]);
        assert_eq!(px(4, 4), [0, 200, 200, 255]);

        at_frame_release(&mut frame);
        at_surface_destroy(surface);
    }
}

#[test]
fn test_layered_kitty_images_scaling_and_bgra8_swizzle() {
    unsafe {
        let desc_ren = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer: *mut AtRenderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&desc_ren, &mut renderer), AtResult::Success);
        select_memory_transport(renderer);

        let surf_desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 303,
            initial_extent: AtExtent { width: 8, height: 8 },
            scale_factor: 1.0,
            max_buffer_count: 2,
            flags: 0,
        };
        let mut surface: *mut AtSurface = ptr::null_mut();
        assert_eq!(at_surface_create(renderer, &surf_desc, &mut surface), AtResult::Success);

        // Layer 0 image (BGRA8, 2x2): opaque blue [B=255, G=0, R=0, A=255]
        let bgra_blue: [u8; 16] = [
            255, 0, 0, 255, 255, 0, 0, 255,
            255, 0, 0, 255, 255, 0, 0, 255,
        ];
        let img0 = AtImageUpload {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtImageUpload>() as u32,
            image_id: 100,
            revision: 1,
            width: 2,
            height: 2,
            stride: 8,
            format: AtPixelFormat::Bgra8 as u32,
            _reserved: 0,
            data: bgra_blue.as_ptr(),
            data_len: bgra_blue.len(),
        };
        assert_eq!(at_renderer_upload_image(renderer, &img0), AtResult::Success);

        // Layer 1 image (RGBA8, 1x1): opaque yellow [R=255, G=255, B=0, A=255]
        let rgba_yellow: [u8; 4] = [255, 255, 0, 255];
        let img1 = AtImageUpload {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtImageUpload>() as u32,
            image_id: 101,
            revision: 1,
            width: 1,
            height: 1,
            stride: 4,
            format: AtPixelFormat::Rgba8 as u32,
            _reserved: 0,
            data: rgba_yellow.as_ptr(),
            data_len: rgba_yellow.len(),
        };
        assert_eq!(at_renderer_upload_image(renderer, &img1), AtResult::Success);

        // Layer 2 image (BGRA8, 1x1): opaque white [B=255, G=255, R=255, A=255]
        let bgra_white: [u8; 4] = [255, 255, 255, 255];
        let img2 = AtImageUpload {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtImageUpload>() as u32,
            image_id: 102,
            revision: 1,
            width: 1,
            height: 1,
            stride: 4,
            format: AtPixelFormat::Bgra8 as u32,
            _reserved: 0,
            data: bgra_white.as_ptr(),
            data_len: bgra_white.len(),
        };
        assert_eq!(at_renderer_upload_image(renderer, &img2), AtResult::Success);

        // Text glyph (2x2 full coverage)
        let glyph_mask: [u8; 4] = [255, 255, 255, 255];
        let glyph_up = AtGlyphUpload {
            glyph_index: 1,
            width: 2,
            height: 2,
            bearing_x: 0,
            bearing_y: 2,
            format: AtGlyphFormat::MonochromeMask as u32,
            _reserved: 0,
            data: glyph_mask.as_ptr(),
            data_len: glyph_mask.len(),
        };
        let glyph_batch = AtGlyphBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
            font_id: 1,
            glyph_count: 1,
            _reserved: 0,
            glyphs: &glyph_up,
        };
        assert_eq!(at_renderer_upload_glyphs(renderer, &glyph_batch), AtResult::Success);

        let bg_green = AtBgRect {
            rect: AtRect { x: 0, y: 0, width: 4, height: 4 },
            color_rgba: u32::from_ne_bytes([0, 255, 0, 255]),
        };
        let text_magenta = AtTextRun {
            font_id: 1,
            glyph_index: 1,
            x: 2,
            y: 2,
            color_rgba: u32::from_ne_bytes([255, 0, 255, 255]),
            _reserved: 0,
        };
        // Submit image runs out-of-layer-order to verify layer sorting/filtering
        let image_runs = [
            AtImageRun {
                image_id: 102,
                src_rect: AtRect { x: 0, y: 0, width: 1, height: 1 },
                dst_rect: AtRect { x: 3, y: 3, width: 1, height: 1 },
                layer: 2,
                _reserved: 0,
            },
            AtImageRun {
                image_id: 100,
                src_rect: AtRect { x: 0, y: 0, width: 2, height: 2 },
                dst_rect: AtRect { x: 0, y: 0, width: 6, height: 6 },
                layer: 0,
                _reserved: 0,
            },
            AtImageRun {
                image_id: 101,
                src_rect: AtRect { x: 0, y: 0, width: 1, height: 1 },
                dst_rect: AtRect { x: 1, y: 1, width: 2, height: 2 },
                layer: 1,
                _reserved: 0,
            },
        ];

        let batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 1,
            resize_generation: 1,
            clip_rect: AtRect::default(),
            bg_rect_count: 1,
            bg_rects: &bg_green,
            text_run_count: 1,
            text_runs: &text_magenta,
            image_run_count: image_runs.len() as u32,
            image_runs: image_runs.as_ptr(),
            damage_count: 0,
            damage_rects: ptr::null(),
        };
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);

        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        let pixels = std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        let px = |x: usize, y: usize| -> [u8; 4] {
            let off = (y * 8 + x) * 4;
            [pixels[off], pixels[off + 1], pixels[off + 2], pixels[off + 3]]
        };

        // Layer 0 (scaled 2x2 -> 6x6, BGRA8->RGBA8 blue) visible outside bg_rect
        assert_eq!(px(5, 0), [0, 0, 255, 255]);
        // Partial bg_rect green overwrites Layer 0 at (0, 0)
        assert_eq!(px(0, 0), [0, 255, 0, 255]);
        // Layer 1 yellow overwrites bg_rect at (1, 1)
        assert_eq!(px(1, 1), [255, 255, 0, 255]);
        // Text run magenta overwrites Layer 1 at (2, 2)
        assert_eq!(px(2, 2), [255, 0, 255, 255]);
        // Layer 2 white overwrites text run at (3, 3)
        assert_eq!(px(3, 3), [255, 255, 255, 255]);
        // Untouched pixel outside all runs
        assert_eq!(px(7, 7), [0, 0, 0, 0]);

        at_frame_release(&mut frame);

        // Negative source coordinates are deliberately outside the bounded GPU subset;
        // the unchanged CPU mapping skips out-of-image samples and still draws valid ones.
        let mut unsupported_runs = image_runs;
        unsupported_runs[1].src_rect.x = -1;
        let unsupported = AtDrawBatch {
            sequence: 2,
            image_runs: unsupported_runs.as_ptr(),
            ..batch
        };
        assert_eq!(at_surface_submit(surface, &unsupported), AtResult::Success);
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        let pixels = std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        assert_eq!(&pixels[5 * 4..5 * 4 + 4], &[0, 0, 255, 255]);
        assert_eq!(&pixels[4 * 4..4 * 4 + 4], &[0, 0, 255, 255]);
        assert_eq!(&pixels[7 * 4..7 * 4 + 4], &[0, 0, 0, 0]);
        at_frame_release(&mut frame);

        // Retire image 100 and verify layer 0 no longer draws after fallback.
        assert_eq!(at_renderer_retire_resource(renderer, 100), AtResult::Success);
        let batch2 = AtDrawBatch { sequence: 3, ..batch };
        assert_eq!(at_surface_submit(surface, &batch2), AtResult::Success);
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        let pixels = std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        let off = 5 * 4;
        assert_eq!(&pixels[off..off + 4], &[0, 0, 0, 0]);
        at_frame_release(&mut frame);

        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_surface_create_rejects_overflow_and_byte_budget_before_vulkan() {
    unsafe {
        for flags in [0, AT_RENDERER_REQUIRE_VULKAN] {
            let renderer_desc = AtRendererDesc {
                abi_version: AT_RENDERER_ABI_VERSION,
                struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
                flags,
                _reserved: 0,
                preferred_device: ptr::null(),
            };
            let mut renderer = ptr::null_mut();
            assert_eq!(
                at_renderer_create(&renderer_desc, &mut renderer),
                AtResult::Success
            );
            for extent in [
                AtExtent {
                    width: 0,
                    height: 4,
                },
                AtExtent {
                    width: u32::MAX,
                    height: 1,
                },
                AtExtent {
                    width: u32::MAX,
                    height: u32::MAX,
                },
                AtExtent {
                    width: 1,
                    height: 16_777_217,
                },
                AtExtent {
                    width: 4096,
                    height: 4097,
                },
                AtExtent {
                    width: 4097,
                    height: 4096,
                },
            ] {
                let desc = AtSurfaceDesc {
                    abi_version: AT_RENDERER_ABI_VERSION,
                    struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
                    surface_id: 204,
                    initial_extent: extent,
                    scale_factor: 1.0,
                    max_buffer_count: 1,
                    flags: 0,
                };
                let mut surface = ptr::null_mut();
                assert_eq!(
                    at_surface_create(renderer, &desc, &mut surface),
                    AtResult::InvalidArgument
                );
                assert!(surface.is_null());
            }
            at_renderer_destroy(renderer);
        }
    }
}

#[test]
fn test_rejected_surface_resize_preserves_lease_ready_frame_and_generation() {
    unsafe {
        let renderer_desc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer = ptr::null_mut();
        assert_eq!(
            at_renderer_create(&renderer_desc, &mut renderer),
            AtResult::Success
        );
        select_memory_transport(renderer);
        let surface_desc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 205,
            initial_extent: AtExtent {
                width: 4,
                height: 4,
            },
            scale_factor: 1.0,
            max_buffer_count: 2,
            flags: 0,
        };
        let mut surface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &surface_desc, &mut surface),
            AtResult::Success
        );
        let color = 0xFF0000FFu32;
        let bg = AtBgRect {
            rect: AtRect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            color_rgba: color,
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
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        let mut leased = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut leased),
            AtResult::Success
        );
        assert_eq!(leased.kind, AtFrameKind::Memory as u32);
        assert_eq!(leased.resize_generation, 1);
        assert_eq!(leased.memory_size, 4 * 4 * 4);
        let pixels = leased.memory_pixels;
        assert!(!pixels.is_null());
        assert_eq!(
            std::slice::from_raw_parts(pixels as *const u8, 4),
            &color.to_ne_bytes()
        );

        let queued_batch = AtDrawBatch {
            sequence: 2,
            ..batch
        };
        assert_eq!(at_surface_submit(surface, &queued_batch), AtResult::Success);
        for extent in [
            AtExtent {
                width: 0,
                height: 4,
            },
            AtExtent {
                width: u32::MAX,
                height: 1,
            },
            AtExtent {
                width: u32::MAX,
                height: u32::MAX,
            },
            AtExtent {
                width: 1,
                height: 16_777_217,
            },
            AtExtent {
                width: 4096,
                height: 4097,
            },
            AtExtent {
                width: 4097,
                height: 4096,
            },
        ] {
            assert_eq!(
                at_surface_resize(surface, &extent),
                AtResult::InvalidArgument
            );
            assert_eq!(leased.resize_generation, 1);
            assert_eq!(leased.extent.width, 4);
            assert_eq!(leased.memory_pixels, pixels);
            assert!(leased.release.is_some());
            assert_eq!(
                std::slice::from_raw_parts(pixels as *const u8, 4),
                &color.to_ne_bytes()
            );
        }
        let mut ready = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut ready),
            AtResult::Success
        );
        assert_eq!(ready.sequence, 2);
        assert_eq!(ready.resize_generation, 1);
        assert_eq!(ready.extent.width, 4);
        assert_eq!(ready.extent.height, 4);
        assert_eq!(ready.memory_size, 4 * 4 * 4);
        assert_eq!(
            std::slice::from_raw_parts(ready.memory_pixels as *const u8, 4),
            &color.to_ne_bytes()
        );
        at_frame_release(&mut ready);

        let next_batch = AtDrawBatch {
            sequence: 3,
            ..batch
        };
        assert_eq!(at_surface_submit(surface, &next_batch), AtResult::Success);
        let mut next = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut next), AtResult::Success);
        assert_eq!(next.sequence, 3);
        assert_eq!(next.resize_generation, 1);
        assert_eq!(next.extent.width, 4);
        assert_eq!(next.extent.height, 4);
        assert_eq!(
            std::slice::from_raw_parts(pixels as *const u8, 4),
            &color.to_ne_bytes()
        );
        at_frame_release(&mut next);
        at_frame_release(&mut leased);
        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_route_policy_and_capability_query_validation() {
    unsafe {
        let rdesc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&rdesc, &mut renderer), AtResult::Success);

        let mut policy = AtRoutePolicy::default();
        assert_eq!(at_renderer_get_route_policy(renderer, &mut policy), AtResult::Success);
        assert_eq!(policy.mode, AtRouteMode::Auto as u32);

        // Invalid enum / struct size rejected without mutating stored policy.
        let bad_policy = AtRoutePolicy {
            mode: 99,
            ..AtRoutePolicy::default()
        };
        assert_eq!(
            at_renderer_set_route_policy(renderer, &bad_policy),
            AtResult::InvalidArgument
        );
        let mut bad_size_policy = AtRoutePolicy::default();
        bad_size_policy.struct_size = 8;
        assert_eq!(
            at_renderer_set_route_policy(renderer, &bad_size_policy),
            AtResult::InvalidArgument
        );

        let gl_policy = AtRoutePolicy {
            mode: AtRouteMode::OpenGl as u32,
            content_backend: AtContentBackend::OpenGl as u32,
            preferred_transport: AtTransportKind::Memory as u32,
            gtk_renderer: AtGtkRendererKind::Gl as u32,
            strict_no_backend_fallback: 1,
            strict_no_transport_fallback: 1,
            ..AtRoutePolicy::default()
        };
        assert_eq!(at_renderer_set_route_policy(renderer, &gl_policy), AtResult::Success);
        let mut roundtrip = AtRoutePolicy::default();
        assert_eq!(
            at_renderer_get_route_policy(renderer, &mut roundtrip),
            AtResult::Success
        );
        assert_eq!(roundtrip, gl_policy);

        // Invalid GL probe rejected.
        let mut caps = AtRendererCapabilities::default();
        let bad_probe = AtGlContextProbe {
            num_device_uuids: 5,
            ..AtGlContextProbe::default()
        };
        assert_eq!(
            at_renderer_query_capabilities(renderer, &bad_probe, &mut caps),
            AtResult::InvalidArgument
        );

        // Valid capability query with policy disallowing opaque-FD.
        assert_eq!(
            at_renderer_query_capabilities(renderer, ptr::null(), &mut caps),
            AtResult::Success
        );
        assert_eq!(caps.opaque_fd_gl_supported, 0);
        assert_eq!(caps.memory_fallback_supported, 1);
        assert_eq!(
            caps.reject_reason,
            AtCapabilityRejectReason::PolicyDisallowed as u32
        );
        assert_eq!(caps.selected_content_backend, AtContentBackend::OpenGl as u32);
        assert_eq!(caps.selected_transport, AtTransportKind::Memory as u32);
        assert_eq!(caps.selected_gtk_renderer, AtGtkRendererKind::Gl as u32);
        assert_eq!(caps.max_surface_slots, AT_DEFAULT_MAX_BUFFER_POOL);

        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_w2_opaque_fd_gl_desc_and_completion_validation() {
    use std::os::fd::AsRawFd;
    unsafe {
        assert_eq!(at_opaque_fd_gl_desc_validate(ptr::null()), AtResult::InvalidArgument);

        let file = std::fs::File::open("/dev/null").unwrap();
        let valid_fd = file.as_raw_fd();

        let mut desc = AtOpaqueFdGlDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtOpaqueFdGlDesc>() as u32,
            surface_id: 77,
            sequence: 1,
            resize_generation: 1,
            allocation_generation: 1,
            import_generation: 1,
            lease_id: 1,
            extent: AtExtent { width: 8, height: 8 },
            scale_factor: 1.0,
            kind: AtFrameKind::OpaqueFdGl as u32,
            slot_index: 0,
            pixel_format: AtPixelFormat::Rgba8 as u32,
            vulkan_format: AT_VK_FORMAT_R8G8B8A8_UNORM,
            gl_internal_format: AT_GL_RGBA8,
            tiling: AtImageTiling::Optimal as u32,
            samples: 1,
            mip_levels: 1,
            alpha_mode: AtAlphaMode::Premultiplied as u32,
            color_space: AtColorSpace::Srgb as u32,
            orientation: AtOrientation::TopLeft as u32,
            dedicated_allocation: 0,
            device_uuid: [0x11; 16],
            allocation_size: 4096,
            binding_offset: 0,
            memory_fd: valid_fd,
            producer_sync_kind: AtSyncHandleKind::OpaqueBinarySemaphoreFd as u32,
            producer_sync_fd: valid_fd,
            consumer_sync_kind: AtSyncHandleKind::None as u32,
            consumer_sync_fd: -1,
            released_layout: AT_VK_IMAGE_LAYOUT_GENERAL,
            src_queue_family_index: 0,
            dst_queue_family_index: AT_QUEUE_FAMILY_EXTERNAL,
            damage_count: 0,
            _reserved: 0,
            damage_rects: ptr::null(),
            user_data: ptr::null_mut(),
            release: None,
            _internal_handle: ptr::null_mut(),
        };
        assert_eq!(at_opaque_fd_gl_desc_validate(&desc), AtResult::Success);

        // Bad FD (-1) fails closed.
        desc.memory_fd = -1;
        assert_eq!(at_opaque_fd_gl_desc_validate(&desc), AtResult::InvalidArgument);
        desc.memory_fd = valid_fd;

        // Zero device UUID fails closed.
        desc.device_uuid = [0; 16];
        assert_eq!(at_opaque_fd_gl_desc_validate(&desc), AtResult::InvalidArgument);
        desc.device_uuid = [0x11; 16];

        // Mismatched format/GL format fails closed.
        desc.gl_internal_format = AT_GL_BGRA8_EXT;
        assert_eq!(at_opaque_fd_gl_desc_validate(&desc), AtResult::InvalidArgument);
        desc.gl_internal_format = AT_GL_RGBA8;

        // Insufficient allocation_size after binding_offset fails closed.
        desc.binding_offset = 4000;
        assert_eq!(at_opaque_fd_gl_desc_validate(&desc), AtResult::InvalidArgument);
        desc.binding_offset = 0;

        // Invalid released layout or slot_index >= AT_DEFAULT_MAX_BUFFER_POOL fails closed.
        desc.released_layout = 0;
        assert_eq!(at_opaque_fd_gl_desc_validate(&desc), AtResult::InvalidArgument);
        desc.released_layout = AT_VK_IMAGE_LAYOUT_GENERAL;
        desc.slot_index = AT_DEFAULT_MAX_BUFFER_POOL;
        assert_eq!(at_opaque_fd_gl_desc_validate(&desc), AtResult::InvalidArgument);
        desc.slot_index = 0;

        // Sync kind None with >= 0 sync_fd fails closed.
        desc.consumer_sync_fd = valid_fd;
        assert_eq!(at_opaque_fd_gl_desc_validate(&desc), AtResult::InvalidArgument);
        desc.consumer_sync_fd = -1;

        // Null damage pointer with non-zero count fails closed.
        desc.damage_count = 1;
        assert_eq!(at_opaque_fd_gl_desc_validate(&desc), AtResult::InvalidArgument);

        // Validate consumer completion struct bounds.
        let mut comp = AtConsumerCompletion {
            surface_id: 77,
            slot_index: 0,
            sync_kind: AtSyncHandleKind::OpaqueBinarySemaphoreFd as u32,
            sync_fd: valid_fd,
            ..AtConsumerCompletion::default()
        };
        assert!(validate_consumer_completion(&comp).is_ok());
        comp.sync_fd = -1;
        assert_eq!(validate_consumer_completion(&comp), Err(AtResult::InvalidArgument));
        comp.sync_kind = AtSyncHandleKind::None as u32;
        comp.slot_index = 3;
        assert_eq!(validate_consumer_completion(&comp), Err(AtResult::InvalidArgument));
    }
}

#[test]
fn test_w3_lazy_3_slot_saturation_mailbox_coalescing_and_stats() {
    unsafe {
        let rdesc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&rdesc, &mut renderer), AtResult::Success);

        // Force OpenGL/memory route so host_bytes_allocated & slot states are deterministic.
        let gl_policy = AtRoutePolicy {
            mode: AtRouteMode::OpenGl as u32,
            content_backend: AtContentBackend::OpenGl as u32,
            preferred_transport: AtTransportKind::Memory as u32,
            ..AtRoutePolicy::default()
        };
        assert_eq!(at_renderer_set_route_policy(renderer, &gl_policy), AtResult::Success);

        let sdesc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 501,
            initial_extent: AtExtent { width: 4, height: 4 },
            scale_factor: 1.0,
            max_buffer_count: AT_DEFAULT_MAX_BUFFER_POOL,
            flags: 0,
        };
        let mut surface = ptr::null_mut();
        assert_eq!(at_surface_create(renderer, &sdesc, &mut surface), AtResult::Success);

        // Lazy pool: 0 slots allocated before first submit.
        let mut sstats = AtSurfaceStats::default();
        assert_eq!(at_surface_get_stats(surface, &mut sstats), AtResult::Success);
        assert_eq!(sstats.allocated_slots, 0);
        assert_eq!(sstats.active_leases, 0);
        assert_eq!(sstats.slot_states, [0, 0, 0, 0]);

        let batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 0,
            resize_generation: 1,
            clip_rect: AtRect::default(),
            bg_rect_count: 0,
            bg_rects: ptr::null(),
            text_run_count: 0,
            text_runs: ptr::null(),
            image_run_count: 0,
            image_runs: ptr::null(),
            damage_count: 0,
            damage_rects: ptr::null(),
        };

        // Submit & poll 3 frames -> lazily allocates 3 slots and saturates pool.
        let mut frames = [std::mem::zeroed::<AtExportedFrame>(); 3];
        for i in 0..3 {
            assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
            assert_eq!(at_surface_poll_frame(surface, &mut frames[i]), AtResult::Success);
            assert_eq!(at_surface_get_stats(surface, &mut sstats), AtResult::Success);
            assert_eq!(sstats.allocated_slots, (i + 1) as u32);
            assert_eq!(sstats.active_leases, (i + 1) as u32);
        }
        assert_eq!(sstats.slot_states[0], AtSlotState::GdkLeased as u32);
        assert_eq!(sstats.slot_states[1], AtSlotState::GdkLeased as u32);
        assert_eq!(sstats.slot_states[2], AtSlotState::GdkLeased as u32);
        assert_eq!(at_surface_submit(surface, &batch), AtResult::NotReady);

        // Release slot 0 and resize -> verifies old_generation_bytes_retained for leased slots 1 & 2.
        at_frame_release(&mut frames[0]);
        assert_eq!(
            at_surface_resize(surface, &AtExtent { width: 8, height: 8 }),
            AtResult::Success
        );
        assert_eq!(at_surface_get_stats(surface, &mut sstats), AtResult::Success);
        assert_eq!(sstats.resize_generation, 2);
        assert_eq!(sstats.allocated_slots, 0);
        assert_eq!(sstats.active_leases, 2);
        assert_eq!(sstats.old_generation_bytes_retained, 128);

        at_frame_release(&mut frames[1]);
        at_frame_release(&mut frames[2]);
        assert_eq!(at_surface_get_stats(surface, &mut sstats), AtResult::Success);
        assert_eq!(sstats.active_leases, 0);
        assert_eq!(sstats.old_generation_bytes_retained, 0);

        // Mailbox coalescing surface: carries forward damage rects and falls back on > 64 rects.
        let mailbox_desc = AtSurfaceDesc {
            surface_id: 502,
            flags: AT_SURFACE_FLAG_MAILBOX_COALESCE,
            ..sdesc
        };
        let mut msurface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &mailbox_desc, &mut msurface),
            AtResult::Success
        );
        let r1 = AtRect { x: 0, y: 0, width: 1, height: 1 };
        let r2 = AtRect { x: 2, y: 2, width: 1, height: 1 };
        let b1 = AtDrawBatch {
            sequence: 10,
            damage_count: 1,
            damage_rects: &r1,
            ..batch
        };
        let b2 = AtDrawBatch {
            sequence: 11,
            damage_count: 1,
            damage_rects: &r2,
            ..batch
        };
        assert_eq!(at_surface_submit(msurface, &b1), AtResult::Success);
        assert_eq!(at_surface_submit(msurface, &b2), AtResult::Success);
        assert_eq!(at_surface_get_stats(msurface, &mut sstats), AtResult::Success);
        assert_eq!(sstats.pending_ready_frames, 1);
        assert_eq!(sstats.coalesced_frames, 1);
        assert_eq!(sstats.dropped_frames, 1);

        let mut coalesced = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(msurface, &mut coalesced),
            AtResult::Success
        );
        assert_eq!(coalesced.sequence, 11);
        assert_eq!(coalesced.damage_count, 2);
        let dmg = std::slice::from_raw_parts(coalesced.damage_rects, 2);
        assert_eq!(dmg, &[r1, r2]);
        at_frame_release(&mut coalesced);

        // Coalescing > 64 damage rects triggers full-redraw fallback.
        let many_rects: Vec<AtRect> = (0..40)
            .map(|i| AtRect {
                x: i,
                y: 0,
                width: 1,
                height: 1,
            })
            .collect();
        let more_rects: Vec<AtRect> = (40..80)
            .map(|i| AtRect {
                x: i,
                y: 1,
                width: 1,
                height: 1,
            })
            .collect();
        let b_many1 = AtDrawBatch {
            sequence: 12,
            damage_count: many_rects.len() as u32,
            damage_rects: many_rects.as_ptr(),
            ..batch
        };
        let b_many2 = AtDrawBatch {
            sequence: 13,
            damage_count: more_rects.len() as u32,
            damage_rects: more_rects.as_ptr(),
            ..batch
        };
        assert_eq!(at_surface_submit(msurface, &b_many1), AtResult::Success);
        assert_eq!(at_surface_submit(msurface, &b_many2), AtResult::Success);
        assert_eq!(at_surface_get_stats(msurface, &mut sstats), AtResult::Success);
        assert_eq!(sstats.full_redraw_fallbacks, 1);
        assert_eq!(
            at_surface_poll_frame(msurface, &mut coalesced),
            AtResult::Success
        );
        assert_eq!(coalesced.damage_count, 1);
        assert_eq!(
            *coalesced.damage_rects,
            AtRect {
                x: 0,
                y: 0,
                width: 4,
                height: 4
            }
        );
        at_frame_release(&mut coalesced);

        // Memory-route surface rejects opaque-FD poll with Unsupported without consuming ready queue.
        assert_eq!(at_surface_submit(msurface, &b1), AtResult::Success);
        let mut opaque = std::mem::zeroed::<AtOpaqueFdGlDesc>();
        assert_eq!(
            at_surface_poll_opaque_fd_frame(msurface, &mut opaque),
            AtResult::Unsupported
        );
        assert_eq!(
            at_surface_poll_frame(msurface, &mut coalesced),
            AtResult::Success
        );
        at_frame_release(&mut coalesced);

        let mut rstats = AtRendererStats::default();
        assert_eq!(at_renderer_get_stats(renderer, &mut rstats), AtResult::Success);
        assert_eq!(rstats.active_surfaces, 2);

        at_surface_destroy(msurface);
        at_surface_destroy(surface);
        assert_eq!(at_renderer_get_stats(renderer, &mut rstats), AtResult::Success);
        assert_eq!(rstats.active_surfaces, 0);
        assert_eq!(rstats.host_bytes_allocated, 0);

        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_strict_transport_policy_prevents_silent_memory_fallback() {
    unsafe {
        let rdesc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&rdesc, &mut renderer), AtResult::Success);

        // Policy disallowing opaque-FD combined with AT_SURFACE_FLAG_OPAQUE_FD_GL + strict fallback
        // must fail-closed rather than silently dropping down to memory transport.
        let strict_policy = AtRoutePolicy {
            mode: AtRouteMode::OpenGl as u32,
            content_backend: AtContentBackend::OpenGl as u32,
            preferred_transport: AtTransportKind::Memory as u32,
            strict_no_transport_fallback: 1,
            ..AtRoutePolicy::default()
        };
        assert_eq!(
            at_renderer_set_route_policy(renderer, &strict_policy),
            AtResult::Success
        );
        let sdesc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 601,
            initial_extent: AtExtent { width: 4, height: 4 },
            scale_factor: 1.0,
            max_buffer_count: 1,
            flags: AT_SURFACE_FLAG_OPAQUE_FD_GL,
        };
        let mut surface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &sdesc, &mut surface),
            AtResult::Unsupported
        );
        assert!(surface.is_null());

        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_sync_file_fd_and_opaque_consumer_completion_validation() {
    use std::os::fd::AsRawFd;
    let file = std::fs::File::open("/dev/null").unwrap();
    let fd = file.as_raw_fd();

    // SyncFileFd is accepted alongside OpaqueBinarySemaphoreFd by sync-field validation.
    assert_eq!(
        validate_sync_field(AtSyncHandleKind::SyncFileFd as u32, fd),
        Ok(())
    );
    assert_eq!(
        validate_sync_field(AtSyncHandleKind::OpaqueBinarySemaphoreFd as u32, fd),
        Ok(())
    );
    // None kind with a live fd is rejected.
    assert_eq!(
        validate_sync_field(AtSyncHandleKind::None as u32, fd),
        Err(AtResult::InvalidArgument)
    );

    let comp = AtConsumerCompletion {
        surface_id: 1,
        slot_index: 0,
        sync_kind: AtSyncHandleKind::SyncFileFd as u32,
        sync_fd: fd,
        ..AtConsumerCompletion::default()
    };
    assert!(validate_consumer_completion(&comp).is_ok());

    let opaque_comp = AtConsumerCompletion {
        sync_kind: AtSyncHandleKind::OpaqueBinarySemaphoreFd as u32,
        ..comp
    };
    assert!(validate_consumer_completion(&opaque_comp).is_ok());
}

#[test]
fn test_dmabuf_transport_fallback_or_export_via_abi() {
    unsafe {
        let rdesc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: ptr::null(),
        };
        let mut renderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&rdesc, &mut renderer), AtResult::Success);

        // Default Auto policy probes DMA-BUF truthfully.
        let mut caps = AtRendererCapabilities::default();
        assert_eq!(
            at_renderer_query_capabilities(renderer, ptr::null(), &mut caps),
            AtResult::Success
        );

        let sdesc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 901,
            initial_extent: AtExtent { width: 8, height: 8 },
            scale_factor: 1.0,
            max_buffer_count: 1,
            flags: 0,
        };
        let mut surface = ptr::null_mut();
        assert_eq!(at_surface_create(renderer, &sdesc, &mut surface), AtResult::Success);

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
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);

        if caps.dmabuf_supported == 1 {
            assert_eq!(frame.kind, AtFrameKind::Dmabuf as u32);
            assert_eq!(frame.num_planes, 1);
            assert!(frame.planes[0].fd >= 0);
        } else {
            // DMA-BUF unavailable (e.g. GTX 750): clean fallback to Memory.
            assert_eq!(frame.kind, AtFrameKind::Memory as u32);
        }
        at_frame_release(&mut frame);
        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}
