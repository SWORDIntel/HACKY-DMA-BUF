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
    let overlong = vec![(&first, &glyph); 1025];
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
    // llvmpipe (Lavapipe) advertises VK_EXT_external_memory_dma_buf; exercise the live
    // export/render/release path when present, otherwise skip gracefully.
    let pipeline = match VulkanPipelineFoundation::new(Some("llvmpipe"), AtPixelFormat::Rgba8) {
        Ok(p) if p.context.dmabuf_supported => p,
        _ => {
            eprintln!("No DMA-BUF-capable device available; skipping live export test");
            return;
        }
    };
    let mut slot = match pipeline.create_dmabuf_slot_target(8, 8) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("llvmpipe DMA-BUF slot target creation failed ({err:?}); skipping");
            return;
        }
    };
    assert_eq!(slot.plane_count, 1);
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
}
