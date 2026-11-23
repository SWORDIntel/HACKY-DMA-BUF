// SPDX-License-Identifier: LicenseRef-SRSL-1.1

use arxant_renderer::*;
use std::ptr;

fn renderer_desc() -> AtRendererDesc {
    AtRendererDesc {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtRendererDesc>() as u32,
        flags: 0,
        _reserved: 0,
        preferred_device: ptr::null(),
    }
}

fn surface_desc() -> AtSurfaceDesc {
    AtSurfaceDesc {
        abi_version: AT_RENDERER_ABI_VERSION,
        struct_size: std::mem::size_of::<AtSurfaceDesc>() as u32,
        surface_id: 19,
        initial_extent: AtExtent {
            width: 2,
            height: 2,
        },
        scale_factor: 1.0,
        max_buffer_count: 1,
        flags: 0,
    }
}

fn draw_batch() -> AtDrawBatch {
    AtDrawBatch {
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
    }
}

#[test]
fn handles_reject_non_creator_thread_without_losing_owner_access() {
    unsafe {
        let mut renderer = ptr::null_mut();
        assert_eq!(
            at_renderer_create(&renderer_desc(), &mut renderer),
            AtResult::Success
        );
        let mut surface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &surface_desc(), &mut surface),
            AtResult::Success
        );

        // Pass only addresses; the worker is joined before the creator reuses either handle.
        let renderer_addr = renderer as usize;
        let surface_addr = surface as usize;
        std::thread::spawn(move || {
            let renderer = renderer_addr as *mut AtRenderer;
            let surface = surface_addr as *mut AtSurface;
            let mut refused_surface = ptr::null_mut();
            assert_eq!(
                at_surface_create(renderer, &surface_desc(), &mut refused_surface),
                AtResult::InvalidArgument
            );
            assert!(refused_surface.is_null());
            assert_eq!(
                at_surface_resize(
                    surface,
                    &AtExtent {
                        width: 3,
                        height: 3
                    }
                ),
                AtResult::InvalidArgument
            );
            let glyphs = AtGlyphBatch {
                abi_version: AT_RENDERER_ABI_VERSION,
                struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
                font_id: 7,
                glyph_count: 0,
                _reserved: 0,
                glyphs: ptr::null(),
            };
            assert_eq!(
                at_renderer_upload_glyphs(renderer, &glyphs),
                AtResult::InvalidArgument
            );
            let pixels = [0_u8; 4];
            let image = AtImageUpload {
                abi_version: AT_RENDERER_ABI_VERSION,
                struct_size: std::mem::size_of::<AtImageUpload>() as u32,
                image_id: 9,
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
                AtResult::InvalidArgument
            );
            assert_eq!(
                at_renderer_retire_resource(renderer, 9),
                AtResult::InvalidArgument
            );
            assert_eq!(
                at_surface_submit(surface, &draw_batch()),
                AtResult::InvalidArgument
            );
            let mut frame = std::mem::zeroed::<AtExportedFrame>();
            assert_eq!(
                at_surface_poll_frame(surface, &mut frame),
                AtResult::InvalidArgument
            );
            assert!(frame.release.is_none());
            let mut opaque = std::mem::zeroed::<AtOpaqueFdGlDesc>();
            assert_eq!(
                at_surface_poll_opaque_fd_frame(surface, &mut opaque),
                AtResult::InvalidArgument
            );
            let policy = AtRoutePolicy::default();
            assert_eq!(
                at_renderer_set_route_policy(renderer, &policy),
                AtResult::InvalidArgument
            );
            let mut out_policy = AtRoutePolicy::default();
            assert_eq!(
                at_renderer_get_route_policy(renderer, &mut out_policy),
                AtResult::InvalidArgument
            );
            let mut caps = AtRendererCapabilities::default();
            assert_eq!(
                at_renderer_query_capabilities(renderer, ptr::null(), &mut caps),
                AtResult::InvalidArgument
            );
            let completion = AtConsumerCompletion {
                surface_id: 19,
                ..AtConsumerCompletion::default()
            };
            assert_eq!(
                at_frame_notify_consumer_done(surface, &completion),
                AtResult::InvalidArgument
            );
            let mut sstats = AtSurfaceStats::default();
            assert_eq!(
                at_surface_get_stats(surface, &mut sstats),
                AtResult::InvalidArgument
            );
            let mut rstats = AtRendererStats::default();
            assert_eq!(
                at_renderer_get_stats(renderer, &mut rstats),
                AtResult::InvalidArgument
            );
            at_surface_destroy(surface);
            at_renderer_destroy(renderer);
        })
        .join()
        .unwrap();

        assert_eq!(
            at_renderer_upload_glyphs(
                renderer,
                &AtGlyphBatch {
                    abi_version: AT_RENDERER_ABI_VERSION,
                    struct_size: std::mem::size_of::<AtGlyphBatch>() as u32,
                    font_id: 7,
                    glyph_count: 0,
                    _reserved: 0,
                    glyphs: ptr::null(),
                }
            ),
            AtResult::Success
        );
        assert_eq!(at_renderer_retire_resource(renderer, 9), AtResult::Success);
        assert_eq!(
            at_surface_resize(
                surface,
                &AtExtent {
                    width: 2,
                    height: 2
                }
            ),
            AtResult::Success
        );
        assert_eq!(at_surface_submit(surface, &draw_batch()), AtResult::Success);
        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        assert_eq!(frame.extent.width, 2);
        at_frame_release(&mut frame);
        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

/// The exact failure this guards: a renderer/surface pair built on the UI
/// thread and then driven from the render worker resigns every frame.
///
/// Handles are bound to their creating thread, so a surface created before the
/// worker starts (or on any thread other than the one that will draw) returns
/// `AtResult::InvalidArgument` from every later resize/submit/poll — the
/// terminal opens but never paints. Both directions are pinned here: the
/// wrong-thread arrangement must fail closed, and a worker-owned arrangement
/// must succeed, which is why `Arxant.threadEnter` creates the pair.
#[test]
fn surface_built_before_worker_rejects_worker_driven_frames() {
    unsafe {
        // "Created before the worker started": both handles live on this thread.
        let mut renderer = ptr::null_mut();
        assert_eq!(
            at_renderer_create(&renderer_desc(), &mut renderer),
            AtResult::Success
        );
        let mut surface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &surface_desc(), &mut surface),
            AtResult::Success
        );

        // The render worker may only observe and refuse; it takes addresses so
        // the creator keeps the real handles.
        let renderer_addr = renderer as usize;
        let surface_addr = surface as usize;
        std::thread::spawn(move || {
            let _renderer = renderer_addr as *mut AtRenderer;
            let surface = surface_addr as *mut AtSurface;

            // Every frame-driving call must fail closed rather than draw into
            // another thread's device state.
            assert_eq!(
                at_surface_resize(
                    surface,
                    &AtExtent {
                        width: 4,
                        height: 4
                    }
                ),
                AtResult::InvalidArgument
            );
            assert_eq!(
                at_surface_submit(surface, &draw_batch()),
                AtResult::InvalidArgument
            );
            let mut frame = std::mem::zeroed::<AtExportedFrame>();
            assert_eq!(
                at_surface_poll_frame(surface, &mut frame),
                AtResult::InvalidArgument
            );
            // A refused poll must not hand out a lease the worker could leak.
            assert!(frame.release.is_none());
            assert!(frame.user_data.is_null());
            let mut opaque = std::mem::zeroed::<AtOpaqueFdGlDesc>();
            assert_eq!(
                at_surface_poll_opaque_fd_frame(surface, &mut opaque),
                AtResult::InvalidArgument
            );
            // Refused before any lease existed, so the descriptor is untouched.
            assert!(opaque._internal_handle.is_null());
            assert!(opaque.consumer_sync_fd <= 0);
            assert!(opaque.producer_sync_fd <= 0);
        })
        .join()
        .unwrap();

        // The creator is untouched by the refusals and can still drive frames.
        assert_eq!(
            at_surface_resize(
                surface,
                &AtExtent {
                    width: 2,
                    height: 2
                }
            ),
            AtResult::Success
        );
        assert_eq!(at_surface_submit(surface, &draw_batch()), AtResult::Success);
        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        at_frame_release(&mut frame);
        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

/// The supported arrangement: one thread owns the whole handle lifecycle, which
/// is what the render worker does in `Arxant.threadEnter`/`threadExit`.
#[test]
fn worker_owned_lifecycle_creates_and_draws_on_one_thread() {
    std::thread::spawn(|| unsafe {
        let mut renderer = ptr::null_mut();
        assert_eq!(
            at_renderer_create(&renderer_desc(), &mut renderer),
            AtResult::Success
        );
        let mut surface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &surface_desc(), &mut surface),
            AtResult::Success
        );
        assert_eq!(
            at_surface_resize(
                surface,
                &AtExtent {
                    width: 3,
                    height: 2
                }
            ),
            AtResult::Success
        );
        assert_eq!(at_surface_submit(surface, &draw_batch()), AtResult::Success);
        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        assert_eq!(frame.extent.width, 3);
        assert_eq!(frame.extent.height, 2);
        at_frame_release(&mut frame);
        // Teardown order the worker uses: surface before renderer.
        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    })
    .join()
    .unwrap();
}

#[test]
fn leased_frame_can_be_released_from_consumer_thread() {
    unsafe {
        let mut renderer = ptr::null_mut();
        assert_eq!(
            at_renderer_create(&renderer_desc(), &mut renderer),
            AtResult::Success
        );
        let mut surface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &surface_desc(), &mut surface),
            AtResult::Success
        );
        assert_eq!(at_surface_submit(surface, &draw_batch()), AtResult::Success);
        let mut frame = std::mem::zeroed::<AtExportedFrame>();
        assert_eq!(
            at_surface_poll_frame(surface, &mut frame),
            AtResult::Success
        );
        // The frame is exclusively held by the consumer until its thread joins.
        let frame_addr = (&mut frame as *mut AtExportedFrame) as usize;
        std::thread::spawn(move || {
            at_frame_release(frame_addr as *mut AtExportedFrame);
        })
        .join()
        .unwrap();
        assert!(frame.release.is_none());
        assert!(frame.user_data.is_null());
        assert_eq!(at_surface_submit(surface, &draw_batch()), AtResult::Success);
        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}

#[test]
fn opaque_fd_frame_notify_and_release_safe_on_consumer_thread() {
    unsafe {
        let mut rdesc = renderer_desc();
        rdesc.flags = AT_RENDERER_FLAG_ENABLE_OPAQUE_FD_GL;
        let mut renderer = ptr::null_mut();
        assert_eq!(at_renderer_create(&rdesc, &mut renderer), AtResult::Success);
        let mut sdesc = surface_desc();
        sdesc.flags = AT_SURFACE_FLAG_OPAQUE_FD_GL;
        let mut surface = ptr::null_mut();
        assert_eq!(
            at_surface_create(renderer, &sdesc, &mut surface),
            AtResult::Success
        );
        let mut batch = draw_batch();
        let bg = AtBgRect {
            rect: AtRect {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            color_rgba: 0xFF112233,
        };
        batch.bg_rect_count = 1;
        batch.bg_rects = &bg;
        assert_eq!(at_surface_submit(surface, &batch), AtResult::Success);

        let mut opaque = std::mem::zeroed::<AtOpaqueFdGlDesc>();
        if at_surface_poll_opaque_fd_frame(surface, &mut opaque) == AtResult::Success {
            assert_eq!(at_opaque_fd_gl_desc_validate(&opaque), AtResult::Success);
            let opaque_addr = (&mut opaque as *mut AtOpaqueFdGlDesc) as usize;
            std::thread::spawn(move || {
                let desc = &mut *(opaque_addr as *mut AtOpaqueFdGlDesc);
                let completion = AtConsumerCompletion {
                    surface_id: desc.surface_id,
                    resize_generation: desc.resize_generation,
                    allocation_generation: desc.allocation_generation,
                    sequence: desc.sequence,
                    lease_id: desc.lease_id,
                    slot_index: desc.slot_index,
                    cancelled: 0,
                    sync_kind: AtSyncHandleKind::None as u32,
                    sync_fd: -1,
                    ..AtConsumerCompletion::default()
                };
                assert_eq!(
                    at_opaque_fd_frame_notify_consumer_done(desc, &completion),
                    AtResult::Success
                );
                at_opaque_fd_frame_release(desc);
            })
            .join()
            .unwrap();
            assert!(opaque._internal_handle.is_null());
            assert_eq!(opaque.memory_fd, -1);
            // Notify after release fails closed.
            let completion = AtConsumerCompletion {
                surface_id: 19,
                ..AtConsumerCompletion::default()
            };
            assert_eq!(
                at_opaque_fd_frame_notify_consumer_done(&mut opaque, &completion),
                AtResult::InvalidArgument
            );
        } else {
            let mut frame = std::mem::zeroed::<AtExportedFrame>();
            assert_eq!(at_surface_poll_frame(surface, &mut frame), AtResult::Success);
            at_frame_release(&mut frame);
        }

        at_surface_destroy(surface);
        at_renderer_destroy(renderer);
    }
}
