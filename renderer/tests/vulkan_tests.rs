// SPDX-License-Identifier: LicenseRef-SRSL-1.1

//! Offscreen Vulkan pipeline foundation and clear-pass verification tests.

use arxant_renderer::abi::*;
use arxant_renderer::vulkan::*;
use ash::vk;
use arxant_renderer::surface::StoredImage;

#[test]
fn test_gpu_image_crop_scale_clip_premul_and_failure_isolation() {
    for format in [AtPixelFormat::Rgba8, AtPixelFormat::Bgra8] {
        let pipeline = match VulkanPipelineFoundation::new(None, format) {
            Ok(p) => p,
            Err(AtResult::Unsupported) => return,
            Err(error) => panic!("Vulkan init failed: {error:?}"),
        };
        let mut target = pipeline.create_target(4, 4).unwrap();
        // RGBA pixels, 12-byte padded rows; crop the second column then scale vertically.
        let image = StoredImage {
            revision: 9,
            width: 2,
            height: 2,
            stride: 12,
            format: AtPixelFormat::Rgba8,
            data: vec![0, 0, 0, 0, 128, 0, 0, 128, 0, 0, 0, 0,
                       0, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0, 0],
        };
        let run = AtImageRun {
            image_id: 3,
            src_rect: AtRect { x: 1, y: 0, width: 1, height: 2 },
            dst_rect: AtRect { x: 0, y: 0, width: 4, height: 4 },
            layer: 2,
            _reserved: 0,
        };
        let clip = AtRect { x: 1, y: 0, width: 2, height: 4 };
        let pixels = pipeline.render_layers_clipped(
            &target, u32::from_ne_bytes([0, 0, 255, 255]), &[], None, &[], &[(&run, &image)], clip,
        ).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4];
        let (top, bottom, clear) = if format == AtPixelFormat::Rgba8 {
            ([128, 0, 127, 255], [0, 255, 0, 255], [0, 0, 255, 255])
        } else {
            ([128, 0, 127, 255], [0, 255, 0, 255], [0, 0, 255, 255])
        };
        for (actual, expected) in at(1, 0).iter().zip(top) {
            assert!(actual.abs_diff(expected) <= 1, "premul pixel {actual} vs {expected}");
        }
        assert_eq!(at(2, 3), bottom);
        assert_eq!(at(0, 0), clear);
        assert_eq!(at(3, 3), clear);
        let opaque = StoredImage { data: vec![255, 0, 0, 255], width: 1, height: 1, stride: 4, ..image.clone() };
        let opaque_run = AtImageRun {
            src_rect: AtRect { x: 0, y: 0, width: 1, height: 1 },
            dst_rect: AtRect { x: 3, y: 3, width: 1, height: 1 },
            ..run
        };
        let red = pipeline.render_layers_clipped(
            &target, 0, &[], None, &[], &[(&opaque_run, &opaque)],
            AtRect { x: 0, y: 0, width: 4, height: 4 },
        ).unwrap();
        assert_eq!(&red[60..64], &[255, 0, 0, 255]);
        let second = StoredImage {
            format: AtPixelFormat::Bgra8,
            data: vec![255, 0, 0, 255],
            ..opaque.clone()
        };
        let ordered = pipeline.render_layers_clipped(
            &target, 0, &[], None, &[], &[(&opaque_run, &opaque), (&opaque_run, &second)],
            AtRect { x: 0, y: 0, width: 4, height: 4 },
        ).unwrap();
        assert_eq!(&ordered[60..64], &[0, 0, 255, 255]);

        let invalid = AtImageRun { src_rect: AtRect { x: -1, ..run.src_rect }, ..run };
        assert_eq!(
            pipeline.render_layers_clipped(&target, 0, &[], None, &[], &[(&invalid, &image)], clip),
            Err(AtResult::InvalidArgument),
        );
        assert_eq!(pipeline.render_clear(&target, 0).unwrap(), vec![0; 4 * 4 * 4]);
        pipeline.destroy_target(&mut target);
    }
}

#[test]
fn test_vulkan_format_translation() {
    assert_eq!(
        pixel_format_to_vk(AtPixelFormat::Rgba8),
        Ok(vk::Format::R8G8B8A8_UNORM)
    );
    assert_eq!(
        pixel_format_to_vk(AtPixelFormat::Bgra8),
        Ok(vk::Format::B8G8R8A8_UNORM)
    );
    assert_eq!(
        pixel_format_to_vk(AtPixelFormat::Unknown),
        Err(AtResult::Unsupported)
    );

    assert_eq!(
        vk_format_to_pixel_format(vk::Format::R8G8B8A8_UNORM),
        AtPixelFormat::Rgba8
    );
    assert_eq!(
        vk_format_to_pixel_format(vk::Format::R8G8B8A8_SRGB),
        AtPixelFormat::Rgba8
    );
    assert_eq!(
        vk_format_to_pixel_format(vk::Format::B8G8R8A8_UNORM),
        AtPixelFormat::Bgra8
    );
    assert_eq!(
        vk_format_to_pixel_format(vk::Format::B8G8R8A8_SRGB),
        AtPixelFormat::Bgra8
    );
    assert_eq!(
        vk_format_to_pixel_format(vk::Format::R32G32B32A32_SFLOAT),
        AtPixelFormat::Unknown
    );

    let test_color: u32 = 0xAA112233;
    let clear_rgba = clear_color_from_u32(test_color, AtPixelFormat::Rgba8);
    let clear_bgra = clear_color_from_u32(test_color, AtPixelFormat::Bgra8);

    unsafe {
        let rgba_vals = clear_rgba.float32;
        let bgra_vals = clear_bgra.float32;

        let b = test_color.to_ne_bytes();
        assert!((rgba_vals[0] - (b[0] as f32 / 255.0)).abs() < 1e-5);
        assert!((rgba_vals[1] - (b[1] as f32 / 255.0)).abs() < 1e-5);
        assert!((rgba_vals[2] - (b[2] as f32 / 255.0)).abs() < 1e-5);
        assert!((rgba_vals[3] - (b[3] as f32 / 255.0)).abs() < 1e-5);

        assert!((bgra_vals[0] - (b[2] as f32 / 255.0)).abs() < 1e-5);
        assert!((bgra_vals[1] - (b[1] as f32 / 255.0)).abs() < 1e-5);
        assert!((bgra_vals[2] - (b[0] as f32 / 255.0)).abs() < 1e-5);
        assert!((bgra_vals[3] - (b[3] as f32 / 255.0)).abs() < 1e-5);
    }
}

#[test]
fn test_offscreen_vulkan_clear_rgba8_and_readback() {
    let pipeline = match VulkanPipelineFoundation::new(None, AtPixelFormat::Rgba8) {
        Ok(p) => p,
        Err(AtResult::Unsupported) => {
            eprintln!("Vulkan physical device or loader unavailable: skipping gracefully with AtResult::Unsupported");
            return;
        }
        Err(err) => panic!("Unexpected error initializing Vulkan pipeline: {:?}", err),
    };

    println!(
        "Initialized Vulkan pipeline on device: {}",
        pipeline.context.device_name
    );

    // Invalid dimension check
    assert_eq!(
        pipeline.create_target(0, 100).err(),
        Some(AtResult::InvalidArgument)
    );
    assert_eq!(
        pipeline.create_target(100, 0).err(),
        Some(AtResult::InvalidArgument)
    );
    assert_eq!(
        pipeline.create_target(u32::MAX, 1).err(),
        Some(AtResult::InvalidArgument)
    );
    assert_eq!(
        pipeline.create_target(1, u32::MAX).err(),
        Some(AtResult::InvalidArgument)
    );

    let supported = unsafe {
        pipeline
            .context
            .instance
            .get_physical_device_image_format_properties(
                pipeline.context.physical_device,
                pipeline.format,
                vk::ImageType::TYPE_2D,
                vk::ImageTiling::OPTIMAL,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
                vk::ImageCreateFlags::empty(),
            )
    };
    let supported = match supported {
        Ok(properties) => properties,
        Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED) => {
            assert_eq!(
                pipeline.create_target(64, 48).err(),
                Some(AtResult::Unsupported)
            );
            eprintln!("Selected device lacks RGBA8 transfer support; memory fallback required");
            return;
        }
        Err(err) => panic!("Unexpected image capability query failure: {err:?}"),
    };
    if let Some(oversized_width) = supported.max_extent.width.checked_add(1) {
        if oversized_width.checked_mul(4).is_some() {
            assert_eq!(
                pipeline.create_target(oversized_width, 1).err(),
                Some(AtResult::Unsupported)
            );
        }
    }

    let width = 64u32;
    let height = 48u32;
    let mut target = pipeline
        .create_target(width, height)
        .expect("failed to create offscreen render target");

    assert_eq!(target.width, width);
    assert_eq!(target.height, height);
    assert_eq!(target.byte_size, (width * 4 * height) as usize);

    let test_color: u32 = 0xAA112233;
    let pixels = pipeline
        .render_clear(&target, test_color)
        .expect("clear pass and readback failed");

    assert_eq!(pixels.len(), (width * 4 * height) as usize);

    // Verify rendered pixels across the entire surface
    let pixel_count = (width * height) as usize;
    for i in 0..pixel_count {
        let offset = i * 4;
        let rendered_pixel = u32::from_ne_bytes([
            pixels[offset],
            pixels[offset + 1],
            pixels[offset + 2],
            pixels[offset + 3],
        ]);
        assert_eq!(
            rendered_pixel, test_color,
            "Pixel mismatch at index {}: got 0x{:08X}, expected 0x{:08X}",
            i, rendered_pixel, test_color
        );
    }

    pipeline.destroy_target(&mut target);
}

#[test]
fn test_offscreen_vulkan_clear_bgra8_and_readback() {
    let pipeline = match VulkanPipelineFoundation::new(None, AtPixelFormat::Bgra8) {
        Ok(p) => p,
        Err(AtResult::Unsupported) => {
            eprintln!("Vulkan physical device or loader unavailable: skipping gracefully with AtResult::Unsupported");
            return;
        }
        Err(err) => panic!("Unexpected error initializing Vulkan pipeline: {:?}", err),
    };

    let width = 32u32;
    let height = 32u32;
    let mut target = pipeline
        .create_target(width, height)
        .expect("failed to create offscreen render target (Bgra8)");

    let test_color: u32 = 0xAA112233;
    let pixels = pipeline
        .render_clear(&target, test_color)
        .expect("clear pass and readback failed for Bgra8");

    assert_eq!(pixels.len(), (width * 4 * height) as usize);

    let pixel_count = (width * height) as usize;
    for i in 0..pixel_count {
        let offset = i * 4;
        let rendered_pixel = u32::from_ne_bytes([
            pixels[offset],
            pixels[offset + 1],
            pixels[offset + 2],
            pixels[offset + 3],
        ]);
        assert_eq!(
            rendered_pixel, test_color,
            "Pixel mismatch in Bgra8 at index {}: got 0x{:08X}, expected 0x{:08X}",
            i, rendered_pixel, test_color
        );
    }

    pipeline.destroy_target(&mut target);
}

#[test]
fn test_offscreen_vulkan_reallocation_and_multiple_targets() {
    let pipeline = match VulkanPipelineFoundation::new(None, AtPixelFormat::Rgba8) {
        Ok(p) => p,
        Err(AtResult::Unsupported) => return,
        Err(err) => panic!("Unexpected error initializing Vulkan pipeline: {:?}", err),
    };

    // Target 1: small
    let mut target1 = pipeline.create_target(16, 16).unwrap();
    let color1: u32 = 0xAA112233;
    let pixels1 = pipeline.render_clear(&target1, color1).unwrap();
    assert_eq!(
        u32::from_ne_bytes([pixels1[0], pixels1[1], pixels1[2], pixels1[3]]),
        color1
    );

    // Target 2: larger (simulating resize)
    let mut target2 = pipeline.create_target(128, 64).unwrap();
    let color2: u32 = 0xFF556677;
    let pixels2 = pipeline.render_clear(&target2, color2).unwrap();
    assert_eq!(
        u32::from_ne_bytes([pixels2[0], pixels2[1], pixels2[2], pixels2[3]]),
        color2
    );

    pipeline.destroy_target(&mut target1);
    pipeline.destroy_target(&mut target2);
}

#[test]
fn test_offscreen_vulkan_device_filter_fallback() {
    // Attempting to match an impossible device name should gracefully return Unsupported
    let result = VulkanPipelineFoundation::new(
        Some("NonExistentSuperGpuDevice99999"),
        AtPixelFormat::Rgba8,
    );
    // Either Unsupported or success if fallback logic chooses another device
    match result {
        Ok(p) => {
            println!("Fallback selected device: {}", p.context.device_name);
        }
        Err(AtResult::Unsupported) => {
            println!("Unsupported capability returned as expected for nonexistent device");
        }
        Err(err) => panic!("Unexpected error: {:?}", err),
    }
}

#[test]
fn test_selected_vulkan_device_requires_1_3() {
    let context = match VulkanContext::new(None) {
        Ok(context) => context,
        Err(AtResult::Unsupported) => {
            eprintln!("Vulkan 1.3 loader or physical device unavailable: skipping");
            return;
        }
        Err(err) => panic!("Unexpected error initializing Vulkan context: {err:?}"),
    };
    let props = unsafe {
        context
            .instance
            .get_physical_device_properties(context.physical_device)
    };
    println!(
        "Selected {} advertises Vulkan {}.{}.{}",
        context.device_name,
        vk::api_version_major(props.api_version),
        vk::api_version_minor(props.api_version),
        vk::api_version_patch(props.api_version),
    );
    assert!(
        props.api_version >= vk::API_VERSION_1_3,
        "Selected {} advertises Vulkan {}.{} instead of 1.3+",
        context.device_name,
        vk::api_version_major(props.api_version),
        vk::api_version_minor(props.api_version),
    );
}

#[test]
fn test_nvidia_memory_transport_demotes_to_host_composition() {
    use arxant_renderer::{
        at_frame_release, at_renderer_create, at_renderer_destroy, at_renderer_get_stats,
        at_surface_create, at_surface_destroy, at_surface_poll_frame, at_surface_submit,
        AtExportedFrame, AtRenderer, AtResult, AtSurface, AT_RENDERER_ABI_VERSION,
        AT_SURFACE_FLAG_MAILBOX_COALESCE,
    };
    let context = match VulkanContext::new(None) {
        Ok(context) => context,
        Err(_) => return, // no Vulkan device: nothing to verify
    };
    if !context.is_nvidia_device() {
        return; // the glcore hazard only exists on the NVIDIA proprietary stack
    }

    unsafe {
        let mut renderer: *mut AtRenderer = std::ptr::null_mut();
        let rdesc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: std::ptr::null(),
        };
        assert_eq!(at_renderer_create(&rdesc, &mut renderer), AtResult::Success);
        let sdesc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 77,
            initial_extent: AtExtent { width: 4, height: 4 },
            scale_factor: 1.0,
            max_buffer_count: 1,
            flags: AT_SURFACE_FLAG_MAILBOX_COALESCE,
        };
        let mut surface: *mut AtSurface = std::ptr::null_mut();
        assert_eq!(at_surface_create(renderer, &sdesc, &mut surface), AtResult::Success);

        let bg = AtBgRect {
            rect: AtRect { x: 0, y: 0, width: 4, height: 4 },
            color_rgba: 0xFF112233,
        };
        let batch = AtDrawBatch {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
            sequence: 0,
            resize_generation: 1,
            clip_rect: AtRect { x: 0, y: 0, width: 4, height: 4 },
            bg_rect_count: 1,
            bg_rects: &bg,
            text_run_count: 0,
            text_runs: std::ptr::null(),
            image_run_count: 0,
            image_runs: std::ptr::null(),
            damage_count: 0,
            damage_rects: std::ptr::null(),
        };
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);
        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        assert!(!frame.memory_pixels.is_null());
        // Demoted: the host composed the frame, so the NVIDIA device was never
        // handed a pipeline or any device memory.
        let mut stats = AtRendererStats::default();
        assert_eq!(at_renderer_get_stats(renderer, &mut stats), AtResult::Success);
        assert_eq!(
            stats.device_bytes_allocated, 0,
            "NVIDIA memory transport must not build a GPU pipeline"
        );
        at_frame_release(&mut frame);
        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_unsupported_vulkan_keeps_memory_fallback_but_rejects_required_vulkan() {
    match VulkanContext::new(None) {
        Err(AtResult::Unsupported) => {}
        Ok(_) => {
            eprintln!("Vulkan 1.3 available: unsupported-device fallback not exercised");
            return;
        }
        Err(err) => panic!("Unexpected Vulkan initialization error: {err:?}"),
    }

    let desc = AtSurfaceDesc {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
        surface_id: 1,
        initial_extent: AtExtent {
            width: 16,
            height: 16,
        },
        scale_factor: 1.0,
        max_buffer_count: 1,
        flags: 0,
    };
    let resources = std::sync::Arc::new(std::sync::RwLock::new(
        arxant_renderer::surface::ResourceStore::default(),
    ));
    let surface = arxant_renderer::surface::Surface::new(&desc, None, false, resources.clone())
        .expect("memory fallback must work without Vulkan 1.3");
    assert!(surface.vulkan_pipeline.is_none());
    assert!(surface.vulkan_target.is_none());

    let renderer_desc = AtRendererDesc {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
        flags: AT_RENDERER_REQUIRE_VULKAN,
        _reserved: 0,
        preferred_device: std::ptr::null(),
    };
    let mut renderer = std::ptr::null_mut();
    let mut required_surface = std::ptr::null_mut();
    unsafe {
        assert_eq!(
            arxant_renderer::at_renderer_create(&renderer_desc, &mut renderer),
            AtResult::Success
        );
        assert_eq!(
            arxant_renderer::at_surface_create(renderer, &desc, &mut required_surface),
            AtResult::Unsupported
        );
        assert!(required_surface.is_null());
        arxant_renderer::at_renderer_destroy(renderer);
    }
}

#[test]
fn test_gpu_prepared_monochrome_mask_draw_and_readback() {
    let pipeline = match VulkanPipelineFoundation::new(None, AtPixelFormat::Rgba8) {
        Ok(p) => p,
        Err(AtResult::Unsupported) => return,
        Err(err) => panic!("Vulkan initialization: {err:?}"),
    };
    let mut target = pipeline.create_target(8, 6).unwrap();
    let glyph = arxant_renderer::StoredGlyph {
        width: 3,
        height: 2,
        bearing_x: 0,
        bearing_y: 0,
        format: AtGlyphFormat::MonochromeMask,
        data: vec![255, 128, 0, 64, 255, 255],
    };
    let run = AtTextRun {
        x: 2,
        y: 1,
        color_rgba: u32::from_ne_bytes([200, 100, 50, 255]),
        ..AtTextRun::default()
    };
    let bg = [20, 40, 60, 255];
    let pixels = pipeline
        .render_glyph_mask(&target, u32::from_ne_bytes(bg), &run, &glyph)
        .unwrap();
    for y in 0..6usize {
        for x in 0..8usize {
            let mask = if (2..5).contains(&x) && (1..3).contains(&y) {
                glyph.data[(y - 1) * 3 + (x - 2)]
            } else {
                0
            };
            let pixel = &pixels[(y * 8 + x) * 4..][..4];
            for c in 0..3 {
                let expected = (u16::from([200u8, 100, 50][c]) * u16::from(mask)
                    + u16::from(bg[c]) * u16::from(255 - mask)
                    + 127)
                    / 255;
                assert!(
                    (i16::from(pixel[c]) - expected as i16).abs() <= 1,
                    "pixel ({x},{y}) channel {c}: {pixel:?} vs {expected}"
                );
            }
            assert_eq!(pixel[3], 255, "pixel ({x},{y}) alpha");
        }
    }
    let clipped = AtTextRun {
        x: -2,
        y: -1,
        color_rgba: u32::from_ne_bytes([255, 0, 0, 128]),
        ..run
    };
    let pixels = pipeline
        .render_glyph_mask(&target, 0xff000000, &clipped, &glyph)
        .unwrap();
    assert!((i16::from(pixels[0]) - 128).abs() <= 1);
    assert_eq!(&pixels[1..4], &[0, 0, 255]);
    assert_eq!(&pixels[4..8], &[0, 0, 0, 255]);
    let pixels = pipeline
        .render_glyph_mask_clipped(
            &target,
            u32::from_ne_bytes(bg),
            &run,
            &glyph,
            AtRect {
                x: 3,
                y: 1,
                width: 1,
                height: 2,
            },
        )
        .unwrap();
    assert_eq!(&pixels[(1 * 8 + 2) * 4..][..4], &bg);
    assert_eq!(&pixels[(1 * 8 + 4) * 4..][..4], &bg);
    assert!((i16::from(pixels[(1 * 8 + 3) * 4]) - 110).abs() <= 1);
    assert_eq!(
        pipeline
            .render_glyph_mask_clipped(
                &target,
                0,
                &run,
                &glyph,
                AtRect {
                    x: 7,
                    y: 1,
                    width: 2,
                    height: 1,
                },
            )
            .err(),
        Some(AtResult::InvalidArgument)
    );
    let clear = pipeline
        .render_clear(&target, u32::from_ne_bytes(bg))
        .unwrap();
    assert_eq!(&clear[4..8], &bg);
    let mut invalid = glyph.clone();
    invalid.data.pop();
    assert_eq!(
        pipeline.render_glyph_mask(&target, 0, &run, &invalid).err(),
        Some(AtResult::InvalidArgument)
    );
    invalid = glyph.clone();
    invalid.format = AtGlyphFormat::ColorRgba8;
    assert_eq!(
        pipeline.render_glyph_mask(&target, 0, &run, &invalid).err(),
        Some(AtResult::InvalidArgument)
    );
    let alpha_run = AtTextRun {
        color_rgba: u32::from_ne_bytes([0, 255, 0, 128]),
        ..run
    };
    let transparent = pipeline
        .render_glyph_mask(&target, 0, &alpha_run, &glyph)
        .unwrap();
    let offset = (8 + 3) * 4; // 128 coverage and 128 tint alpha
    assert_eq!(transparent[offset], 0);
    assert!((i16::from(transparent[offset + 1]) - 64).abs() <= 1);
    assert_eq!(transparent[offset + 2], 0);
    assert!((i16::from(transparent[offset + 3]) - 64).abs() <= 1);
    pipeline.destroy_target(&mut target);

    let bgra_pipeline = VulkanPipelineFoundation::new(None, AtPixelFormat::Bgra8).unwrap();
    let mut bgra_target = bgra_pipeline.create_target(8, 6).unwrap();
    let bgra = bgra_pipeline
        .render_glyph_mask(&bgra_target, 0, &run, &glyph)
        .unwrap();
    let offset = (8 + 2) * 4; // full-coverage first glyph pixel
    assert_eq!(&bgra[offset..offset + 4], &[200, 100, 50, 255]);
    assert_eq!(&bgra[0..4], &[0, 0, 0, 0]);
    bgra_pipeline.destroy_target(&mut bgra_target);
}

#[test]
fn test_gpu_mask_batch_order_alpha_clip_and_preflight() {
    let pipeline = match VulkanPipelineFoundation::new(None, AtPixelFormat::Rgba8) {
        Ok(pipeline) => pipeline,
        Err(AtResult::Unsupported) => return,
        Err(error) => panic!("Vulkan initialization: {error:?}"),
    };
    let mut target = pipeline.create_target(3, 2).unwrap();
    let glyph = arxant_renderer::StoredGlyph {
        width: 1,
        height: 1,
        bearing_x: 0,
        bearing_y: 0,
        format: AtGlyphFormat::MonochromeMask,
        data: vec![255],
    };
    let first = AtTextRun {
        x: 1,
        y: 0,
        color_rgba: u32::from_ne_bytes([255, 0, 0, 128]),
        ..AtTextRun::default()
    };
    let second = AtTextRun {
        color_rgba: u32::from_ne_bytes([0, 255, 0, 128]),
        ..first
    };
    let bg = u32::from_ne_bytes([0, 0, 0, 0]);
    let full = AtRect {
        x: 0,
        y: 0,
        width: 3,
        height: 2,
    };
    let pixels = pipeline
        .render_glyph_masks_clipped(&target, bg, &[(&first, &glyph), (&second, &glyph)], full)
        .unwrap();
    assert_eq!(&pixels[0..4], &[0, 0, 0, 0]);
    assert_eq!(&pixels[4..8], &[64, 128, 0, 192]);
    assert_eq!(&pixels[8..12], &[0, 0, 0, 0]);
    let reversed = pipeline
        .render_glyph_masks_clipped(&target, bg, &[(&second, &glyph), (&first, &glyph)], full)
        .unwrap();
    assert_eq!(&reversed[4..8], &[128, 64, 0, 192]);
    let clip = AtRect {
        x: 0,
        y: 1,
        width: 3,
        height: 1,
    };
    let clipped = pipeline
        .render_glyph_masks_clipped(&target, bg, &[(&first, &glyph), (&second, &glyph)], clip)
        .unwrap();
    assert_eq!(clipped, vec![0; 3 * 2 * 4]);
    let wide = arxant_renderer::StoredGlyph {
        width: 2,
        data: vec![255, 255],
        ..glyph.clone()
    };
    let partial = AtRect {
        x: 2,
        y: 0,
        width: 1,
        height: 2,
    };
    let clipped = pipeline
        .render_glyph_masks_clipped(&target, bg, &[(&first, &wide), (&second, &wide)], partial)
        .unwrap();
    assert_eq!(&clipped[4..8], &[0, 0, 0, 0]);
    assert_eq!(&clipped[8..12], &[64, 128, 0, 192]);

    // Distinct odd-sized masks must not read the previous descriptor's
    // bytes or padding. The first starts offscreen; the last is fully clipped.
    let left = AtTextRun { x: -1, color_rgba: u32::MAX, ..first };
    let right = AtTextRun { x: 2, y: 1, color_rgba: u32::MAX, ..first };
    let outside = AtTextRun { x: i32::MAX, ..left };
    let odd = arxant_renderer::StoredGlyph {
        width: 3,
        data: vec![0, 255, 0],
        ..glyph.clone()
    };
    let mixed = pipeline.render_glyph_masks_clipped(
        &target, bg, &[(&left, &odd), (&right, &glyph), (&outside, &odd)], full,
    ).unwrap();
    assert_eq!(&mixed[..4], &[255; 4]);
    assert_eq!(&mixed[4..20], &[0; 16]);
    assert_eq!(&mixed[20..], &[255; 4]);

    let mut invalid = glyph.clone();
    invalid.format = AtGlyphFormat::ColorRgba8;
    assert_eq!(
        pipeline
            .render_glyph_masks_clipped(&target, bg, &[(&first, &glyph), (&second, &invalid)], full)
            .err(),
        Some(AtResult::InvalidArgument)
    );
    let at_limit = vec![(&first, &glyph); 1024];
    let fully_blended = pipeline
        .render_glyph_masks_clipped(&target, bg, &at_limit, full)
        .unwrap();
    assert_eq!(&fully_blended[4..8], &[255, 0, 0, 255]);
    // The only visible masks straddle the descriptor-pool boundary. They
    // must blend in order without an intervening clear or loss of clipping.
    let mut spanning = vec![(&outside, &glyph); 1023];
    spanning.extend([(&first, &wide), (&second, &wide)]);
    assert_eq!(
        pipeline
            .render_glyph_masks_clipped(&target, bg, &spanning, partial)
            .unwrap(),
        clipped
    );
    spanning[1024] = (&second, &invalid);
    assert_eq!(
        pipeline.render_glyph_masks_clipped(&target, bg, &spanning, full),
        Err(AtResult::InvalidArgument)
    );
    // Each batch fits in isolation but their total exceeds the 64 MiB budget.
    let large = arxant_renderer::StoredGlyph {
        width: 256,
        height: 256,
        data: vec![255; 256 * 256],
        ..glyph.clone()
    };
    let oversized = vec![(&first, &large); 1025];
    assert_eq!(
        pipeline.render_glyph_masks_clipped(&target, bg, &oversized, full),
        Err(AtResult::InvalidArgument)
    );
    let mut overlong = vec![(&outside, &glyph); 16 * 1024];
    overlong[16 * 1024 - 1] = (&right, &glyph);
    let last = pipeline
        .render_glyph_masks_clipped(&target, bg, &overlong, full)
        .unwrap();
    assert_eq!(&last[20..], &[255; 4]);
    overlong.push((&first, &glyph));
    assert_eq!(
        pipeline
            .render_glyph_masks_clipped(&target, bg, &overlong, full)
            .err(),
        Some(AtResult::InvalidArgument)
    );
    assert_eq!(
        pipeline
            .render_glyph_masks_clipped(&target, bg, &[], full)
            .err(),
        Some(AtResult::InvalidArgument)
    );
    pipeline.destroy_target(&mut target);
}

#[test]
#[ignore = "manual release-mode Vulkan scaling measurement; requires a GPU"]
fn glyph_clip_scaling() {
    let pipeline = VulkanPipelineFoundation::new(None, AtPixelFormat::Rgba8).unwrap();
    let mut target = pipeline.create_target(1280, 720).unwrap();
    let glyph = arxant_renderer::StoredGlyph {
        width: 8,
        height: 16,
        bearing_x: 0,
        bearing_y: 0,
        format: AtGlyphFormat::MonochromeMask,
        data: vec![255; 128],
    };
    let run = AtTextRun { color_rgba: u32::MAX, ..AtTextRun::default() };
    for n in [1, 64, 128] {
        let runs = vec![(&run, &glyph); n];
        let mut reference = None;
        for (width, height) in [(1280, 720), (8, 16)] {
            let clip = AtRect { x: 0, y: 0, width, height };
            let mut times = Vec::new();
            for i in 0..6 {
                let start = std::time::Instant::now();
                let pixels = pipeline.render_glyph_masks_clipped(&target, 0, &runs, clip).unwrap();
                if i > 0 {
                    times.push(start.elapsed());
                }
                let expected = reference.get_or_insert_with(|| pixels.clone());
                assert!(pixels == *expected);
            }
            times.sort();
            println!("glyphs={n} clip={width}x{height} median={:?}", times[2]);
        }
    }
    pipeline.destroy_target(&mut target);
}

#[test]
fn test_gpu_opaque_backgrounds_order_clip_and_bgra() {
    for format in [AtPixelFormat::Rgba8, AtPixelFormat::Bgra8] {
        let pipeline = match VulkanPipelineFoundation::new(None, format) {
            Ok(pipeline) => pipeline,
            Err(AtResult::Unsupported) => continue,
            Err(error) => panic!("Vulkan initialization: {error:?}"),
        };
        let mut target = pipeline.create_target(4, 3).unwrap();
        let full = AtBgRect {
            rect: AtRect {
                x: 0,
                y: 0,
                width: 4,
                height: 3,
            },
            color_rgba: u32::from_ne_bytes([10, 20, 30, 255]),
        };
        let first = AtBgRect {
            rect: AtRect {
                x: 0,
                y: 0,
                width: 4,
                height: 2,
            },
            color_rgba: u32::from_ne_bytes([120, 40, 20, 255]),
        };
        let second = AtBgRect {
            rect: AtRect {
                x: 2,
                y: 0,
                width: 2,
                height: 2,
            },
            color_rgba: u32::from_ne_bytes([0, 80, 160, 255]),
        };
        let backgrounds = [full, first, second];
        let glyph = arxant_renderer::StoredGlyph {
            width: 1,
            height: 1,
            bearing_x: 0,
            bearing_y: 0,
            format: AtGlyphFormat::MonochromeMask,
            data: vec![255],
        };
        let run = AtTextRun {
            x: 2,
            y: 0,
            color_rgba: u32::from_ne_bytes([255, 0, 0, 255]),
            ..AtTextRun::default()
        };
        let clip = AtRect {
            x: 1,
            y: 0,
            width: 2,
            height: 2,
        };
        let pixels = pipeline
            .render_backgrounds_and_glyphs_clipped(
                &target,
                full.color_rgba,
                &backgrounds,
                Some(0),
                &[(&run, &glyph)],
                clip,
            )
            .unwrap();
        let px = |x: usize, y: usize| &pixels[(y * 4 + x) * 4..][..4];
        assert_eq!(px(0, 0), &[10, 20, 30, 255]);
        assert_eq!(px(1, 0), &[120, 40, 20, 255]);
        assert_eq!(px(2, 0), &[255, 0, 0, 255]);
        assert_eq!(px(2, 1), &[0, 80, 160, 255]);
        assert_eq!(px(3, 1), &[10, 20, 30, 255]);
        assert_eq!(px(1, 2), &[10, 20, 30, 255]);
        let reversed = [full, second, first];
        let pixels = pipeline
            .render_backgrounds_and_glyphs_clipped(
                &target,
                full.color_rgba,
                &reversed,
                Some(0),
                &[],
                clip,
            )
            .unwrap();
        assert_eq!(&pixels[(1 * 4 + 2) * 4..][..4], &[120, 40, 20, 255]);
        let pixels = pipeline
            .render_backgrounds_and_glyphs_clipped(&target, 0, &[second], None, &[], clip)
            .unwrap();
        assert_eq!(&pixels[(1 * 4 + 2) * 4..][..4], &[0, 80, 160, 255]);
        assert_eq!(&pixels[(1 * 4 + 3) * 4..][..4], &[0, 0, 0, 0]);
        let translucent = AtBgRect {
            color_rgba: u32::from_ne_bytes([255, 0, 0, 128]),
            ..second
        };
        let pixels = pipeline
            .render_backgrounds_and_glyphs_clipped(
                &target,
                full.color_rgba,
                &[full, translucent],
                Some(0),
                &[],
                clip,
            )
            .unwrap();
        for (actual, expected) in pixels[(1 * 4 + 2) * 4..][..4]
            .iter()
            .zip([133i16, 10, 15, 255])
        {
            assert!((i16::from(*actual) - expected).abs() <= 1);
        }
        assert_eq!(&pixels[(1 * 4 + 3) * 4..][..4], &[10, 20, 30, 255]);
        let capped = vec![second; 1025];
        assert_eq!(
            pipeline
                .render_backgrounds_and_glyphs_clipped(&target, 0, &capped, None, &[], clip,)
                .err(),
            Some(AtResult::InvalidArgument)
        );
        pipeline.destroy_target(&mut target);
    }
}

#[test]
fn test_w0l_quarantine_retention_reap_and_halt_on_limit() {
    let mut ledger = QuarantineLedger::new(MAX_QUARANTINED_BATCHES);
    assert!(!ledger.is_halted());
    assert!(!ledger.is_device_lost());
    assert_eq!(ledger.quarantined_count(), 0);
    assert!(ledger.try_begin_submission().is_ok());

    // Wait timeout retains batch and bytes until fence reports idle.
    ledger.quarantine(QuarantinedBatch::empty_for_test(4096, QuarantineReason::WaitTimeout));
    assert_eq!(ledger.quarantined_count(), 1);
    assert_eq!(ledger.quarantined_bytes(), 4096);
    assert!(!ledger.is_halted());

    let reaped_none = ledger.reap_with(|_| Ok(false));
    assert!(reaped_none.is_empty());
    assert_eq!(ledger.quarantined_count(), 1);

    let reaped = ledger.reap_with(|_| Ok(true));
    assert_eq!(reaped.len(), 1);
    assert_eq!(ledger.quarantined_count(), 0);
    assert_eq!(ledger.quarantined_bytes(), 0);
    assert_eq!(ledger.retired_batches(), 1);

    // Fill ledger up to MAX_QUARANTINED_BATCHES via submit error / wait timeout.
    for _ in 0..MAX_QUARANTINED_BATCHES {
        ledger.quarantine(QuarantinedBatch::empty_for_test(1024, QuarantineReason::SubmitError));
    }
    assert_eq!(ledger.quarantined_count(), MAX_QUARANTINED_BATCHES);
    assert_eq!(ledger.quarantined_bytes(), (MAX_QUARANTINED_BATCHES as u64) * 1024);

    // Attempting a new submission once at MAX_QUARANTINED_BATCHES halts accelerated route.
    assert_eq!(ledger.try_begin_submission(), Err(AtResult::DeviceLost));
    assert!(ledger.is_halted());

    // Exceeding MAX_QUARANTINED_BATCHES directly also halts accelerated route.
    let mut overflow_ledger = QuarantineLedger::new(MAX_QUARANTINED_BATCHES);
    for _ in 0..=MAX_QUARANTINED_BATCHES {
        overflow_ledger.quarantine(QuarantinedBatch::empty_for_test(512, QuarantineReason::WaitTimeout));
    }
    assert!(overflow_ledger.is_halted());
    assert!(!overflow_ledger.is_device_lost());

    // VK_ERROR_DEVICE_LOST halts immediately and marks device_lost.
    let mut lost_ledger = QuarantineLedger::new(MAX_QUARANTINED_BATCHES);
    lost_ledger.quarantine(QuarantinedBatch::empty_for_test(2048, QuarantineReason::DeviceLost));
    assert!(lost_ledger.is_halted());
    assert!(lost_ledger.is_device_lost());
    assert_eq!(lost_ledger.try_begin_submission(), Err(AtResult::DeviceLost));
}

#[test]
fn test_w0l_orphaned_target_attachment_and_drain_recovery() {
    let mut ledger = QuarantineLedger::new(MAX_QUARANTINED_BATCHES);
    let mut batch = QuarantinedBatch::empty_for_test(1024, QuarantineReason::WaitTimeout);
    batch.referenced_target_id = Some(42);
    ledger.quarantine(batch);

    assert!(ledger.has_referenced_target(42));
    assert!(!ledger.has_referenced_target(999));

    // A failed-wait target's owned resources are retained with the quarantined batch.
    assert!(ledger.attach_orphaned_target(
        42,
        vk::Image::null(),
        vk::DeviceMemory::null(),
        vk::ImageView::null(),
        vk::Framebuffer::null(),
        vk::Buffer::null(),
        vk::DeviceMemory::null(),
        4096,
    ));
    assert_eq!(ledger.quarantined_bytes(), 1024 + 4096);
    assert_eq!(ledger.quarantined_count(), 1);

    // Unknown targets are not attached.
    assert!(!ledger.attach_orphaned_target(
        999,
        vk::Image::null(),
        vk::DeviceMemory::null(),
        vk::ImageView::null(),
        vk::Framebuffer::null(),
        vk::Buffer::null(),
        vk::DeviceMemory::null(),
        64,
    ));

    // Drain recovery releases the whole ledger and resets byte accounting.
    let drained = ledger.drain_all();
    assert_eq!(drained.len(), 1);
    assert_eq!(ledger.quarantined_count(), 0);
    assert_eq!(ledger.quarantined_bytes(), 0);
    assert!(!ledger.has_referenced_target(42));
}

#[test]
fn test_capability_probing_reject_reasons_and_uuid_matching() {
    let uuid = [0x42u8; 16];
    let other_uuid = [0x99u8; 16];
    let base_probe = VulkanProbeInfo {
        vulkan_available: true,
        device_uuid: uuid,
        has_ext_memory_fd: true,
        has_ext_semaphore_fd: true,
        has_ext_memory_fd_entrypoints: true,
        has_ext_semaphore_fd_entrypoints: true,
        has_get_physical_device_properties2: true,
        has_dedicated_allocation: true,
        has_bidirectional_binary_semaphore: true,
        requires_dedicated_allocation: false,
        format_supported: true,
        gl_internal_format: AT_GL_RGBA8,
        image_tiling: AtImageTiling::Optimal as u32,
        image_usage_flags: 0x17,
        device_local_budget_bytes: 512 * 1024 * 1024,
        host_staging_budget_bytes: 256 * 1024 * 1024,
        device_lost: false,
        accelerated_halted: false,
        has_ext_memory_dma_buf: false,
        has_ext_image_drm_format_modifier: false,
        has_dmabuf_entrypoints: false,
        dmabuf_supported: false,
        has_sync_fd_semaphore: false,
    };
    let mut gl_probe = AtGlContextProbe {
        gl_api_major: 4,
        gl_api_minor: 6,
        has_gl_ext_memory_object_fd: 1,
        has_gl_ext_semaphore_fd: 1,
        num_device_uuids: 1,
        ..AtGlContextProbe::default()
    };
    gl_probe.device_uuids[0] = uuid;
    let policy = AtRoutePolicy::default();

    let ok_caps = evaluate_capabilities(&base_probe, &policy, Some(&gl_probe));
    assert_eq!(ok_caps.opaque_fd_gl_supported, 1);
    assert_eq!(ok_caps.gl_uuid_matched, 1);
    assert_eq!(ok_caps.reject_reason, AtCapabilityRejectReason::None as u32);
    assert_eq!(ok_caps.selected_transport, AtTransportKind::OpaqueFdGl as u32);
    assert_eq!(ok_caps.selected_content_backend, AtContentBackend::Vulkan as u32);
    assert_eq!(ok_caps.max_surface_slots, AT_DEFAULT_MAX_BUFFER_POOL);
    assert_eq!(ok_caps.max_quarantined_batches, MAX_QUARANTINED_BATCHES as u32);

    // Missing GL probe -> UnverifiableIdentity
    let no_gl = evaluate_capabilities(&base_probe, &policy, None);
    assert_eq!(no_gl.opaque_fd_gl_supported, 0);
    assert_eq!(no_gl.reject_reason, AtCapabilityRejectReason::UnverifiableIdentity as u32);

    // UUID mismatch
    let mut mismatch_gl = gl_probe;
    mismatch_gl.device_uuids[0] = other_uuid;
    let mismatch = evaluate_capabilities(&base_probe, &policy, Some(&mismatch_gl));
    assert_eq!(mismatch.opaque_fd_gl_supported, 0);
    assert_eq!(mismatch.gl_uuid_matched, 0);
    assert_eq!(mismatch.reject_reason, AtCapabilityRejectReason::UuidMismatch as u32);

    // GL extension missing
    let mut no_gl_ext = gl_probe;
    no_gl_ext.has_gl_ext_semaphore_fd = 0;
    let gl_missing = evaluate_capabilities(&base_probe, &policy, Some(&no_gl_ext));
    assert_eq!(gl_missing.reject_reason, AtCapabilityRejectReason::GlExtensionMissing as u32);

    // Missing Vulkan extension / entrypoint / format / dedicated / semaphore / halted / lost / policy
    let mut p = base_probe.clone();
    p.has_ext_memory_fd = false;
    assert_eq!(
        evaluate_capabilities(&p, &policy, Some(&gl_probe)).reject_reason,
        AtCapabilityRejectReason::MissingExtension as u32
    );

    let mut p = base_probe.clone();
    p.has_ext_semaphore_fd_entrypoints = false;
    assert_eq!(
        evaluate_capabilities(&p, &policy, Some(&gl_probe)).reject_reason,
        AtCapabilityRejectReason::MissingEntrypoint as u32
    );

    let mut p = base_probe.clone();
    p.format_supported = false;
    assert_eq!(
        evaluate_capabilities(&p, &policy, Some(&gl_probe)).reject_reason,
        AtCapabilityRejectReason::UnsupportedFormatUsage as u32
    );

    let mut p = base_probe.clone();
    p.requires_dedicated_allocation = true;
    p.has_dedicated_allocation = false;
    assert_eq!(
        evaluate_capabilities(&p, &policy, Some(&gl_probe)).reject_reason,
        AtCapabilityRejectReason::DedicatedConstraint as u32
    );

    let mut p = base_probe.clone();
    p.has_bidirectional_binary_semaphore = false;
    assert_eq!(
        evaluate_capabilities(&p, &policy, Some(&gl_probe)).reject_reason,
        AtCapabilityRejectReason::SemaphoreUnsupported as u32
    );

    let mut p = base_probe.clone();
    p.accelerated_halted = true;
    assert_eq!(
        evaluate_capabilities(&p, &policy, Some(&gl_probe)).reject_reason,
        AtCapabilityRejectReason::QuarantineHalted as u32
    );

    let mut p = base_probe.clone();
    p.device_lost = true;
    assert_eq!(
        evaluate_capabilities(&p, &policy, Some(&gl_probe)).reject_reason,
        AtCapabilityRejectReason::DeviceLost as u32
    );

    let gl_policy = AtRoutePolicy {
        mode: AtRouteMode::OpenGl as u32,
        ..policy
    };
    let pol_caps = evaluate_capabilities(&base_probe, &gl_policy, Some(&gl_probe));
    assert_eq!(pol_caps.reject_reason, AtCapabilityRejectReason::PolicyDisallowed as u32);
    assert_eq!(pol_caps.selected_content_backend, AtContentBackend::OpenGl as u32);
    assert_eq!(pol_caps.selected_transport, AtTransportKind::Memory as u32);
}

#[test]
fn test_opaque_fd_preferred_falls_forward_to_dmabuf_before_memory() {
    let uuid = [0x24u8; 16];
    let other_uuid = [0x42u8; 16];
    let dmabuf_probe = VulkanProbeInfo {
        vulkan_available: true,
        device_uuid: uuid,
        has_ext_memory_fd: true,
        has_ext_semaphore_fd: true,
        has_ext_memory_fd_entrypoints: true,
        has_ext_semaphore_fd_entrypoints: true,
        has_get_physical_device_properties2: true,
        has_dedicated_allocation: true,
        has_bidirectional_binary_semaphore: true,
        requires_dedicated_allocation: false,
        format_supported: true,
        gl_internal_format: AT_GL_RGBA8,
        image_tiling: AtImageTiling::Optimal as u32,
        image_usage_flags: 0x17,
        device_local_budget_bytes: 512 * 1024 * 1024,
        host_staging_budget_bytes: 256 * 1024 * 1024,
        device_lost: false,
        accelerated_halted: false,
        has_ext_memory_dma_buf: true,
        has_ext_image_drm_format_modifier: true,
        has_dmabuf_entrypoints: true,
        dmabuf_supported: true,
        has_sync_fd_semaphore: true,
    };
    // .vulkan route policy: opaque-FD preferred, NGL GTK renderer, no strict flags.
    let vulkan_policy = AtRoutePolicy {
        mode: AtRouteMode::Vulkan as u32,
        content_backend: AtContentBackend::Vulkan as u32,
        preferred_transport: AtTransportKind::OpaqueFdGl as u32,
        gtk_renderer: AtGtkRendererKind::Ngl as u32,
        ..AtRoutePolicy::default()
    };

    // GL consumer without GL_EXT_semaphore_fd and without a matching device
    // UUID cannot import opaque-FD; the route must fall forward to DMA-BUF
    // (Vulkan content, zero-copy) instead of dropping to memory.
    let mut no_sem_gl = AtGlContextProbe {
        gl_api_major: 4,
        gl_api_minor: 6,
        has_gl_ext_memory_object_fd: 1,
        has_gl_ext_semaphore_fd: 0,
        num_device_uuids: 1,
        ..AtGlContextProbe::default()
    };
    no_sem_gl.device_uuids[0] = uuid;
    let sem_caps = evaluate_capabilities(&dmabuf_probe, &vulkan_policy, Some(&no_sem_gl));
    assert_eq!(sem_caps.opaque_fd_gl_supported, 0);
    assert_eq!(sem_caps.reject_reason, AtCapabilityRejectReason::None as u32);
    assert!(
        sem_caps.reject_detail.iter().all(|&b| b == 0),
        "accepted opaque-FD -> DMA-BUF fall-forward must not retain stale reject_detail"
    );
    assert_eq!(sem_caps.selected_content_backend, AtContentBackend::Vulkan as u32);
    assert_eq!(sem_caps.selected_transport, AtTransportKind::Dmabuf as u32);

    let mut mismatch_gl = no_sem_gl;
    mismatch_gl.device_uuids[0] = other_uuid;
    let mismatch_caps = evaluate_capabilities(&dmabuf_probe, &vulkan_policy, Some(&mismatch_gl));
    assert_eq!(mismatch_caps.opaque_fd_gl_supported, 0);
    assert_eq!(mismatch_caps.gl_uuid_matched, 0);
    assert_eq!(mismatch_caps.selected_transport, AtTransportKind::Dmabuf as u32);

    // Without a DMA-BUF-capable device the same route still lands on memory.
    let mut no_dmabuf = dmabuf_probe.clone();
    no_dmabuf.dmabuf_supported = false;
    let mem_caps = evaluate_capabilities(&no_dmabuf, &vulkan_policy, Some(&no_sem_gl));
    assert_eq!(mem_caps.selected_transport, AtTransportKind::Memory as u32);

    // strict_no_transport_fallback pins the requested transport: no fall-forward.
    let strict_policy = AtRoutePolicy {
        strict_no_transport_fallback: 1,
        ..vulkan_policy.clone()
    };
    let strict_caps = evaluate_capabilities(&dmabuf_probe, &strict_policy, Some(&no_sem_gl));
    assert_eq!(strict_caps.selected_transport, AtTransportKind::Memory as u32);
}

#[test]
fn test_vulkan_opaque_fd_export_and_reacquire_scaffolding() {
    let pipeline = match VulkanPipelineFoundation::new(None, AtPixelFormat::Rgba8) {
        Ok(p) => p,
        Err(AtResult::Unsupported) => return,
        Err(err) => panic!("Vulkan init failed: {err:?}"),
    };
    let mut slot = match pipeline.create_opaque_fd_slot_target(16, 16) {
        Ok(s) => s,
        Err(AtResult::Unsupported) => return,
        Err(err) => panic!("create_opaque_fd_slot_target failed: {err:?}"),
    };
    let mem_fd = pipeline.export_slot_memory_fd(&slot).expect("memory fd");
    drop(mem_fd);
    let prod_sync = pipeline
        .render_to_opaque_fd_slot(
            &mut slot,
            0xFF112233,
            &[],
            None,
            &[],
            &[],
            AtRect {
                x: 0,
                y: 0,
                width: 16,
                height: 16,
            },
        )
        .expect("render_to_opaque_fd_slot");
    assert!(prod_sync.is_some());
    drop(prod_sync);
    assert!(slot.needs_reacquire);
    pipeline.destroy_opaque_fd_slot_target(&mut slot);
}

#[test]
fn test_dmabuf_capability_routing_and_reject_reasons() {
    let uuid = [0x24u8; 16];
    let mut gl_probe = AtGlContextProbe {
        gl_api_major: 4,
        gl_api_minor: 6,
        has_gl_ext_memory_object_fd: 1,
        has_gl_ext_semaphore_fd: 1,
        num_device_uuids: 1,
        ..AtGlContextProbe::default()
    };
    gl_probe.device_uuids[0] = uuid;

    let base_probe = VulkanProbeInfo {
        vulkan_available: true,
        device_uuid: uuid,
        has_ext_memory_fd: true,
        has_ext_semaphore_fd: true,
        has_ext_memory_fd_entrypoints: true,
        has_ext_semaphore_fd_entrypoints: true,
        has_get_physical_device_properties2: true,
        has_dedicated_allocation: true,
        has_bidirectional_binary_semaphore: true,
        requires_dedicated_allocation: false,
        format_supported: true,
        gl_internal_format: AT_GL_RGBA8,
        image_tiling: AtImageTiling::Optimal as u32,
        image_usage_flags: 0x17,
        device_local_budget_bytes: 1024,
        host_staging_budget_bytes: 1024,
        device_lost: false,
        accelerated_halted: false,
        has_ext_memory_dma_buf: true,
        has_ext_image_drm_format_modifier: true,
        has_dmabuf_entrypoints: true,
        dmabuf_supported: true,
        has_sync_fd_semaphore: true,
    };

    // Auto route prefers DMA-BUF when supported.
    let auto_caps = evaluate_capabilities(&base_probe, &AtRoutePolicy::default(), Some(&gl_probe));
    assert_eq!(auto_caps.dmabuf_supported, 1);
    assert_eq!(auto_caps.selected_transport, AtTransportKind::Dmabuf as u32);
    assert_eq!(auto_caps.selected_content_backend, AtContentBackend::Vulkan as u32);
    assert_eq!(auto_caps.reject_reason, AtCapabilityRejectReason::None as u32);

    // Explicit Dmabuf request with support.
    let dmabuf_policy = AtRoutePolicy {
        preferred_transport: AtTransportKind::Dmabuf as u32,
        ..AtRoutePolicy::default()
    };
    let dmabuf_caps = evaluate_capabilities(&base_probe, &dmabuf_policy, Some(&gl_probe));
    assert_eq!(dmabuf_caps.selected_transport, AtTransportKind::Dmabuf as u32);
    assert_eq!(dmabuf_caps.reject_reason, AtCapabilityRejectReason::None as u32);

    // Explicit Dmabuf with missing extension -> MissingExtension, Memory fallback.
    let mut missing = base_probe.clone();
    missing.dmabuf_supported = false;
    missing.has_ext_memory_dma_buf = false;
    let missing_caps = evaluate_capabilities(&missing, &dmabuf_policy, Some(&gl_probe));
    assert_eq!(missing_caps.selected_transport, AtTransportKind::Memory as u32);
    assert_eq!(missing_caps.reject_reason, AtCapabilityRejectReason::MissingExtension as u32);

    // Explicit Dmabuf with extensions present but format unsupported -> UnsupportedFormatUsage.
    let mut unsupported = base_probe.clone();
    unsupported.dmabuf_supported = false;
    let unsupported_caps = evaluate_capabilities(&unsupported, &dmabuf_policy, Some(&gl_probe));
    assert_eq!(unsupported_caps.selected_transport, AtTransportKind::Memory as u32);
    assert_eq!(
        unsupported_caps.reject_reason,
        AtCapabilityRejectReason::UnsupportedFormatUsage as u32
    );

    // Auto with no DMA-BUF but opaque supported -> OpaqueFdGl.
    let mut opaque_only = base_probe.clone();
    opaque_only.dmabuf_supported = false;
    opaque_only.has_ext_memory_dma_buf = false;
    opaque_only.has_ext_image_drm_format_modifier = false;
    let opaque_caps = evaluate_capabilities(&opaque_only, &AtRoutePolicy::default(), Some(&gl_probe));
    assert_eq!(opaque_caps.dmabuf_supported, 0);
    assert_eq!(opaque_caps.selected_transport, AtTransportKind::OpaqueFdGl as u32);
    assert_eq!(opaque_caps.reject_reason, AtCapabilityRejectReason::None as u32);

    // Auto with neither DMA-BUF nor opaque (no GL probe) -> Memory.
    let mut neither = base_probe.clone();
    neither.dmabuf_supported = false;
    neither.has_ext_memory_dma_buf = false;
    neither.has_ext_image_drm_format_modifier = false;
    let neither_caps = evaluate_capabilities(&neither, &AtRoutePolicy::default(), None);
    assert_eq!(neither_caps.selected_transport, AtTransportKind::Memory as u32);
    assert_eq!(
        neither_caps.reject_reason,
        AtCapabilityRejectReason::UnverifiableIdentity as u32
    );
}

#[test]
fn test_dmabuf_probe_truthfulness_and_slot_target_gate() {
    let pipeline = match VulkanPipelineFoundation::new(None, AtPixelFormat::Rgba8) {
        Ok(p) => p,
        Err(AtResult::Unsupported) => return,
        Err(err) => panic!("Vulkan init failed: {err:?}"),
    };
    let caps = pipeline
        .context
        .probe_capabilities(&AtRoutePolicy::default(), None);
    // The capability report must mirror the raw device probe truthfully.
    assert_eq!(
        caps.dmabuf_supported,
        u32::from(pipeline.context.dmabuf_supported)
    );
    if pipeline.context.dmabuf_supported {
        let mut slot = pipeline
            .create_dmabuf_slot_target(16, 16)
            .expect("dmabuf slot target");
        assert_eq!(slot.plane_count, 1);
        assert_ne!(slot.plane_strides[0], 0);
        let fd = pipeline
            .export_dmabuf_memory_fd(&slot)
            .expect("dmabuf memory fd");
        drop(fd);
        pipeline
            .render_to_dmabuf_slot(
                &mut slot,
                0xFF112233,
                &[],
                None,
                &[],
                &[],
                AtRect {
                    x: 0,
                    y: 0,
                    width: 16,
                    height: 16,
                },
            )
            .expect("dmabuf render");
        pipeline.destroy_dmabuf_slot_target(&mut slot);
    } else {
        // Graceful gate on hardware lacking VK_EXT_external_memory_dma_buf (e.g. GTX 750).
        assert_eq!(
            pipeline.create_dmabuf_slot_target(16, 16).err(),
            Some(AtResult::Unsupported)
        );
    }
}

#[test]
fn test_dmabuf_export_on_capable_device() {
    // Exercise live DMA-BUF export/render/release on both the default hardware GPU
    // (when VK_EXT_external_memory_dma_buf + linear modifier are supported) and llvmpipe.
    let mut exercised = 0usize;
    for pref in [None, Some("llvmpipe")] {
        let pipeline = match VulkanPipelineFoundation::new(pref, AtPixelFormat::Rgba8) {
            Ok(p) if p.context.dmabuf_supported => p,
            Ok(p) => {
                eprintln!(
                    "Device {} lacks DMA-BUF linear export support (dma_buf_ext={} drm_mod_ext={} mem_fd={} sem_fd={}); skipping",
                    p.context.device_name,
                    p.context.has_ext_memory_dma_buf,
                    p.context.has_ext_image_drm_format_modifier,
                    p.context.has_ext_memory_fd,
                    p.context.has_ext_semaphore_fd
                );
                continue;
            }
            Err(_) => continue,
        };
        eprintln!(
            "Testing live DMA-BUF export on device: {}",
            pipeline.context.device_name
        );
        let mut slot = match pipeline.create_dmabuf_slot_target(8, 8) {
            Ok(s) => s,
            Err(err) => {
                eprintln!(
                    "{} DMA-BUF slot target creation failed ({err:?}); skipping",
                    pipeline.context.device_name
                );
                continue;
            }
        };
        assert_eq!(slot.plane_count, 1);
        assert_eq!(slot.fourcc, DRM_FORMAT_ABGR8888);
        let fd = pipeline.export_dmabuf_memory_fd(&slot).expect("dmabuf fd");
        drop(fd);
        pipeline
            .render_to_dmabuf_slot(
                &mut slot,
                0xFF112233,
                &[],
                None,
                &[],
                &[],
                AtRect {
                    x: 0,
                    y: 0,
                    width: 8,
                    height: 8,
                },
            )
            .expect("dmabuf render");
        pipeline.destroy_dmabuf_slot_target(&mut slot);
        exercised += 1;
    }
    assert!(
        exercised >= 1,
        "expected at least one DMA-BUF-capable Vulkan device (hardware or llvmpipe)"
    );
}

#[test]
fn test_dmabuf_modifier_and_fourcc_negotiation() {
    assert_eq!(
        order_dmabuf_modifier_candidates(&[]),
        Vec::<Vec<u64>>::new()
    );
    assert_eq!(
        order_dmabuf_modifier_candidates(&[DRM_FORMAT_MOD_INVALID]),
        Vec::<Vec<u64>>::new()
    );
    assert_eq!(
        order_dmabuf_modifier_candidates(&[0x1234, DRM_FORMAT_MOD_LINEAR, 0x1234, 0x5678]),
        vec![vec![DRM_FORMAT_MOD_LINEAR], vec![0x1234, 0x5678]]
    );
    assert_eq!(
        order_dmabuf_modifier_candidates(&[0x1234, DRM_FORMAT_MOD_INVALID, 0x5678]),
        vec![vec![0x1234, 0x5678]]
    );
    assert_eq!(
        pixel_format_to_drm_fourcc(AtPixelFormat::Rgba8),
        Ok(DRM_FORMAT_ABGR8888)
    );
    assert_eq!(
        pixel_format_to_drm_fourcc(AtPixelFormat::Bgra8),
        Ok(DRM_FORMAT_ARGB8888)
    );
    assert_eq!(
        pixel_format_to_drm_fourcc(AtPixelFormat::Unknown),
        Err(AtResult::Unsupported)
    );
}

#[test]
fn test_startup_route_probe_auto_vulkan_opengl_and_reject_detail() {
    let uuid = [0x55u8; 16];
    let mut gl_probe = AtGlContextProbe {
        gl_api_major: 4,
        gl_api_minor: 6,
        has_gl_ext_memory_object_fd: 1,
        has_gl_ext_semaphore_fd: 1,
        num_device_uuids: 1,
        ..AtGlContextProbe::default()
    };
    gl_probe.device_uuids[0] = uuid;

    let full_probe = VulkanProbeInfo {
        vulkan_available: true,
        device_uuid: uuid,
        has_ext_memory_fd: true,
        has_ext_semaphore_fd: true,
        has_ext_memory_fd_entrypoints: true,
        has_ext_semaphore_fd_entrypoints: true,
        has_get_physical_device_properties2: true,
        has_dedicated_allocation: true,
        has_bidirectional_binary_semaphore: true,
        requires_dedicated_allocation: false,
        format_supported: true,
        gl_internal_format: AT_GL_RGBA8,
        image_tiling: AtImageTiling::Optimal as u32,
        image_usage_flags: 0x17,
        device_local_budget_bytes: 512 * 1024 * 1024,
        host_staging_budget_bytes: 256 * 1024 * 1024,
        device_lost: false,
        accelerated_halted: false,
        has_ext_memory_dma_buf: true,
        has_ext_image_drm_format_modifier: true,
        has_dmabuf_entrypoints: true,
        dmabuf_supported: true,
        has_sync_fd_semaphore: true,
    };

    // Auto with DMA-BUF supported and no GL probe must select DMA-BUF and clear reject_detail.
    let auto_no_gl = evaluate_capabilities(&full_probe, &AtRoutePolicy::default(), None);
    assert_eq!(auto_no_gl.selected_content_backend, AtContentBackend::Vulkan as u32);
    assert_eq!(auto_no_gl.selected_transport, AtTransportKind::Dmabuf as u32);
    assert_eq!(auto_no_gl.reject_reason, AtCapabilityRejectReason::None as u32);
    assert!(
        auto_no_gl.reject_detail.iter().all(|&b| b == 0),
        "accepted Auto/DMA-BUF route must not retain stale reject_detail"
    );

    // Explicit OpaqueFdGl with valid GL probe must select OpaqueFdGl (not Dmabuf).
    let opaque_policy = AtRoutePolicy {
        mode: AtRouteMode::Vulkan as u32,
        content_backend: AtContentBackend::Vulkan as u32,
        preferred_transport: AtTransportKind::OpaqueFdGl as u32,
        ..AtRoutePolicy::default()
    };
    let opaque_ok = evaluate_capabilities(&full_probe, &opaque_policy, Some(&gl_probe));
    assert_eq!(opaque_ok.selected_transport, AtTransportKind::OpaqueFdGl as u32);
    assert_eq!(opaque_ok.reject_reason, AtCapabilityRejectReason::None as u32);

    // Explicit OpaqueFdGl without GL probe must fall back to Memory (not silently Dmabuf)
    // and preserve UnverifiableIdentity reject_reason.
    let opaque_no_gl = evaluate_capabilities(&full_probe, &opaque_policy, None);
    assert_eq!(opaque_no_gl.selected_transport, AtTransportKind::Memory as u32);
    assert_eq!(
        opaque_no_gl.reject_reason,
        AtCapabilityRejectReason::UnverifiableIdentity as u32
    );

    // Explicit Dmabuf without entrypoints -> MissingEntrypoint.
    let mut no_entry = full_probe.clone();
    no_entry.dmabuf_supported = false;
    no_entry.has_dmabuf_entrypoints = false;
    let dmabuf_policy = AtRoutePolicy {
        preferred_transport: AtTransportKind::Dmabuf as u32,
        ..AtRoutePolicy::default()
    };
    let dmabuf_missing_ep = evaluate_capabilities(&no_entry, &dmabuf_policy, Some(&gl_probe));
    assert_eq!(
        dmabuf_missing_ep.reject_reason,
        AtCapabilityRejectReason::MissingEntrypoint as u32
    );
    assert_eq!(dmabuf_missing_ep.selected_transport, AtTransportKind::Memory as u32);

    // Explicit Dmabuf when Vulkan is unavailable and non-strict -> OpenGl backend + Memory.
    let no_vk = evaluate_capabilities(&VulkanProbeInfo::default(), &dmabuf_policy, Some(&gl_probe));
    assert_eq!(no_vk.selected_content_backend, AtContentBackend::OpenGl as u32);
    assert_eq!(no_vk.selected_transport, AtTransportKind::Memory as u32);
    assert_eq!(no_vk.reject_reason, AtCapabilityRejectReason::VulkanUnavailable as u32);

    // OpenGl mode -> OpenGl backend + Memory + PolicyDisallowed.
    let gl_policy = AtRoutePolicy {
        mode: AtRouteMode::OpenGl as u32,
        ..AtRoutePolicy::default()
    };
    let gl_caps = evaluate_capabilities(&full_probe, &gl_policy, Some(&gl_probe));
    assert_eq!(gl_caps.selected_content_backend, AtContentBackend::OpenGl as u32);
    assert_eq!(gl_caps.selected_transport, AtTransportKind::Memory as u32);
    assert_eq!(gl_caps.reject_reason, AtCapabilityRejectReason::PolicyDisallowed as u32);
}

#[test]
fn test_dmabuf_per_slot_lifecycle_reacquire_and_resize_reuse() {
    use arxant_renderer::surface::{RendererAccounting, ResourceStore, Surface};
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, RwLock};

    let ctx = [None, Some("llvmpipe")]
        .into_iter()
        .find_map(|pref| VulkanContext::new(pref).ok().filter(|c| c.dmabuf_supported))
        .expect("expected at least one DMA-BUF-capable Vulkan device (hardware or llvmpipe)");
    let ctx = Arc::new(ctx);

    let desc = AtSurfaceDesc {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
        surface_id: 701,
        initial_extent: AtExtent { width: 16, height: 16 },
        scale_factor: 1.0,
        max_buffer_count: AT_DEFAULT_MAX_BUFFER_POOL,
        flags: 0,
    };
    let resources = Arc::new(RwLock::new(ResourceStore::default()));
    let accounting = Arc::new(RendererAccounting::default());
    let mut surface = Surface::new_for_renderer(
        &desc,
        Some(ctx),
        true,  // require_vulkan
        false, // use_opaque_fd
        false, // require_opaque_fd
        true,  // use_dmabuf
        true,  // require_dmabuf
        true,  // strict_no_backend_fallback
        true,  // strict_no_transport_fallback
        resources,
        accounting.clone(),
    )
    .expect("dmabuf surface creation");

    let bg = AtBgRect {
        rect: AtRect { x: 0, y: 0, width: 16, height: 16 },
        color_rgba: 0xFF224466,
    };
    let batch = AtDrawBatch {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
        sequence: 0,
        resize_generation: 1,
        clip_rect: AtRect::default(),
        bg_rect_count: 1,
        bg_rects: &bg,
        text_run_count: 0,
        text_runs: std::ptr::null(),
        image_run_count: 0,
        image_runs: std::ptr::null(),
        damage_count: 0,
        damage_rects: std::ptr::null(),
    };

    // Fill all 3 bounded slots and lease them concurrently.
    let mut leases = Vec::new();
    for _ in 0..3 {
        assert_eq!(surface.submit(&batch), Ok(()));
        let lease = surface.poll_dmabuf_frame().expect("dmabuf lease");
        assert_eq!(lease.num_planes, 1);
        assert!(lease.plane_fds[0].is_some());
        leases.push(lease);
    }
    assert_eq!(leases[0].slot_index, 0);
    assert_eq!(leases[1].slot_index, 1);
    assert_eq!(leases[2].slot_index, 2);
    assert_eq!(accounting.open_fds.load(Ordering::Acquire), 3);
    assert_eq!(surface.submit(&batch), Err(AtResult::NotReady));

    // Complete & drop lease 0 -> slot 0 becomes reusable and exercises needs_reacquire.
    let l0 = leases.remove(0);
    let completion = AtConsumerCompletion {
        surface_id: l0.surface_id,
        resize_generation: l0.resize_generation,
        allocation_generation: l0.allocation_generation,
        sequence: l0.sequence,
        lease_id: l0.lease_id,
        slot_index: l0.slot_index,
        cancelled: 0,
        sync_kind: AtSyncHandleKind::None as u32,
        sync_fd: -1,
        ..AtConsumerCompletion::default()
    };
    assert_eq!(surface.notify_consumer_done(&completion), Ok(()));
    drop(l0);
    assert_eq!(accounting.open_fds.load(Ordering::Acquire), 2);
    assert!(surface.dmabuf_targets[0].as_ref().unwrap().needs_reacquire);

    // Re-submit & re-poll slot 0 cleanly.
    assert_eq!(surface.submit(&batch), Ok(()));
    let l0_reused = surface.poll_dmabuf_frame().expect("reused slot 0 dmabuf lease");
    assert_eq!(l0_reused.slot_index, 0);
    assert_eq!(accounting.open_fds.load(Ordering::Acquire), 3);

    // Resize while l0_reused and leases[0..2] (slots 1 & 2) are leased:
    // old targets must stay retired while leased, and new generation renders cleanly.
    assert_eq!(surface.resize(&AtExtent { width: 32, height: 24 }), Ok(()));
    assert_eq!(surface.retired_dmabuf_targets.len(), 3);
    let stats_after_resize = surface.stats();
    assert_eq!(stats_after_resize.resize_generation, 2);
    assert_eq!(stats_after_resize.active_leases, 3);
    assert!(stats_after_resize.old_generation_bytes_retained > 0);

    let bg_gen2 = AtBgRect {
        rect: AtRect { x: 0, y: 0, width: 32, height: 24 },
        color_rgba: 0xFF88AA22,
    };
    let batch_gen2 = AtDrawBatch {
        resize_generation: 2,
        bg_rects: &bg_gen2,
        ..batch
    };
    assert_eq!(surface.submit(&batch_gen2), Ok(()));
    let gen2_lease = surface.poll_dmabuf_frame().expect("gen2 dmabuf lease");
    assert_eq!(gen2_lease.resize_generation, 2);
    assert_eq!(gen2_lease.extent, AtExtent { width: 32, height: 24 });

    // Drop old generation leases -> retired_dmabuf_targets are reclaimed on next submit
    // even while gen2_lease remains active!
    drop(l0_reused);
    drop(leases);
    assert_eq!(surface.submit(&batch_gen2), Ok(()));
    assert!(
        surface.retired_dmabuf_targets.is_empty(),
        "retired targets must be reclaimed as soon as their own leases drop"
    );
    let gen2_lease2 = surface.poll_dmabuf_frame().expect("second gen2 lease");
    drop(gen2_lease);
    drop(gen2_lease2);
    assert_eq!(accounting.open_fds.load(Ordering::Acquire), 0);
    assert_eq!(surface.stats().active_leases, 0);
    assert_eq!(surface.stats().old_generation_bytes_retained, 0);
}

#[test]
fn test_late_consumer_import_failure_downgrades_existing_surface_to_memory() {
    use arxant_renderer::*;
    use std::ffi::CString;
    use std::ptr;

    let mut pref_cstr: Option<CString> = None;
    for pref in [None, Some("llvmpipe")] {
        if VulkanContext::new(pref).is_ok_and(|c| c.dmabuf_supported) {
            pref_cstr = pref.map(|s| CString::new(s).unwrap());
            break;
        }
    }

    unsafe {
        let rdesc = AtRendererDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
            flags: 0,
            _reserved: 0,
            preferred_device: pref_cstr.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
        };
        let mut renderer: *mut AtRenderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&rdesc, &mut renderer), AtResult::Success);

        let mut caps = AtRendererCapabilities::default();
        assert_eq!(
            at_renderer_query_capabilities(renderer, ptr::null(), &mut caps),
            AtResult::Success
        );

        let sdesc = AtSurfaceDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
            surface_id: 702,
            initial_extent: AtExtent { width: 8, height: 8 },
            scale_factor: 1.0,
            max_buffer_count: AT_DEFAULT_MAX_BUFFER_POOL,
            flags: AT_SURFACE_FLAG_MAILBOX_COALESCE,
        };
        let mut surface: *mut AtSurface = ptr::null_mut();
        assert_eq!(at_surface_create(renderer, &sdesc, &mut surface), AtResult::Success);

        let bg = AtBgRect {
            rect: AtRect { x: 0, y: 0, width: 8, height: 8 },
            color_rgba: u32::from_ne_bytes([12, 34, 56, 255]),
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
            for unused in &frame.planes[1..] {
                assert_eq!(unused.fd, -1, "unused DMA-BUF planes must carry fd == -1");
            }
        }
        at_frame_release(&mut frame);

        // Queue one more GPU frame, then simulate late consumer-import failure by
        // downgrading renderer route policy to Memory on the existing surface.
        let batch2 = AtDrawBatch { sequence: 2, ..batch };
        assert_eq!(at_surface_submit(surface, &batch2), AtResult::Success);

        let mem_policy = AtRoutePolicy {
            preferred_transport: AtTransportKind::Memory as u32,
            ..AtRoutePolicy::default()
        };
        assert_eq!(at_renderer_set_route_policy(renderer, &mem_policy), AtResult::Success);

        // Any queued GPU-only frame is evicted cleanly (NotReady) rather than returning
        // Unsupported or leaking FDs, and the very next submit yields a Memory frame.
        let poll_after_downgrade = at_surface_poll_frame(surface, &mut frame);
        if caps.dmabuf_supported == 1 {
            assert_eq!(poll_after_downgrade, AtResult::NotReady);
        } else {
            assert_eq!(poll_after_downgrade, AtResult::Success);
            at_frame_release(&mut frame);
        }

        let batch3 = AtDrawBatch { sequence: 3, ..batch };
        assert_eq!(at_surface_submit(surface, &batch3), AtResult::Success);
        assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
        assert_eq!(frame.kind, AtFrameKind::Memory as u32);
        assert!(!frame.memory_pixels.is_null());
        assert_eq!(frame.memory_size, 8 * 8 * 4);
        let pixels = std::slice::from_raw_parts(frame.memory_pixels as *const u8, frame.memory_size);
        assert_eq!(&pixels[..4], &[12, 34, 56, 255]);
        at_frame_release(&mut frame);

        let mut rstats = AtRendererStats::default();
        assert_eq!(at_renderer_get_stats(renderer, &mut rstats), AtResult::Success);
        assert_eq!(rstats.open_fds, 0);

        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn test_renderer_loss_recovers_to_host_memory_without_replaying_turns() {
    use arxant_renderer::surface::{RendererAccounting, ResourceStore, Surface};
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, RwLock};

    let ctx = match [Some("llvmpipe"), None]
        .into_iter()
        .find_map(|pref| {
            VulkanContext::new(pref)
                .ok()
                .filter(|c| !c.is_nvidia_device() || c.dmabuf_supported)
        }) {
        Some(c) => Arc::new(c),
        None => return,
    };

    let desc = AtSurfaceDesc {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
        surface_id: 703,
        initial_extent: AtExtent { width: 8, height: 8 },
        scale_factor: 1.0,
        max_buffer_count: AT_DEFAULT_MAX_BUFFER_POOL,
        flags: AT_SURFACE_FLAG_MAILBOX_COALESCE,
    };
    let resources = Arc::new(RwLock::new(ResourceStore::default()));
    let accounting = Arc::new(RendererAccounting::default());
    let mut surface = Surface::new_for_renderer(
        &desc,
        Some(Arc::clone(&ctx)),
        false, // require_vulkan
        false, // use_opaque_fd
        false, // require_opaque_fd
        ctx.dmabuf_supported,
        false, // require_dmabuf
        false, // strict_no_backend_fallback
        false, // strict_no_transport_fallback
        Arc::clone(&resources),
        Arc::clone(&accounting),
    )
    .expect("recoverable surface creation");

    let bg1 = AtBgRect {
        rect: AtRect { x: 0, y: 0, width: 8, height: 8 },
        color_rgba: u32::from_ne_bytes([10, 20, 30, 255]),
    };
    let batch1 = AtDrawBatch {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtDrawBatch>() as u32,
        sequence: 1,
        resize_generation: 1,
        clip_rect: AtRect::default(),
        bg_rect_count: 1,
        bg_rects: &bg1,
        text_run_count: 0,
        text_runs: std::ptr::null(),
        image_run_count: 0,
        image_runs: std::ptr::null(),
        damage_count: 0,
        damage_rects: std::ptr::null(),
    };
    assert_eq!(surface.submit(&batch1), Ok(()));
    if surface.use_dmabuf {
        let lease = surface.poll_dmabuf_frame().expect("initial dmabuf lease");
        drop(lease);
    } else {
        let lease = surface.poll_frame().expect("initial memory lease");
        drop(lease);
    }

    let mut strict_surface = Surface::new_for_renderer(
        &AtSurfaceDesc { surface_id: 704, ..desc },
        Some(Arc::clone(&ctx)),
        true,
        false,
        false,
        false,
        false,
        true,
        false,
        resources,
        accounting,
    )
    .expect("strict surface creation");
    assert!(surface.vulkan_pipeline.is_some());
    assert!(strict_surface.vulkan_pipeline.is_some());

    // Simulate GPU device loss; subsequent turn must recover in-place on host CPU
    // memory without replaying batch1 or dropping the surface.
    ctx.force_device_lost_flag.store(true, Ordering::Release);

    let bg2 = AtBgRect {
        rect: AtRect { x: 0, y: 0, width: 8, height: 8 },
        color_rgba: u32::from_ne_bytes([90, 120, 150, 255]),
    };
    let batch2 = AtDrawBatch {
        sequence: 2,
        bg_rects: &bg2,
        ..batch1
    };
    assert_eq!(surface.submit(&batch2), Ok(()));
    assert!(!surface.use_dmabuf);
    assert!(surface.vulkan_pipeline.is_none());
    let recovered = surface.poll_frame().expect("recovered host memory frame");
    assert_eq!(recovered.sequence, 2);
    assert_eq!(&recovered.memory_pixels[..4], &[90, 120, 150, 255]);
    drop(recovered);

    let stats = surface.stats();
    assert_eq!(stats.quarantined_slots, 0);
    assert_eq!(stats.device_bytes_allocated, 0);
    assert_eq!(stats.open_fds, 0);

    // Strict surface refuses fallback and returns DeviceLost.
    assert_eq!(strict_surface.submit(&batch2), Err(AtResult::DeviceLost));
}
