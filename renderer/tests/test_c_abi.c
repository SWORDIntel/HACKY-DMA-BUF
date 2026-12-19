/* SPDX-License-Identifier: LicenseRef-SRSL-1.1 */

#include <assert.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#include "arxant_renderer.h"

/* Field-relationship invariants shared by memory and DMA-BUF exported frames.
 * A memory frame carries host pixels and no planes; a DMA-BUF frame carries 1..4 planes
 * and no host pixels. */
static void check_exported_frame_invariants(const struct at_exported_frame *frame)
{
    if (frame->kind == AT_FRAME_KIND_MEMORY) {
        assert(frame->memory_pixels != NULL);
        assert(frame->memory_size > 0);
        assert(frame->memory_stride == frame->extent.width * 4);
        assert(frame->num_planes == 0);
        assert(frame->fourcc == 0);
        assert(frame->modifier == 0);
    } else if (frame->kind == AT_FRAME_KIND_DMABUF) {
        assert(frame->memory_pixels == NULL);
        assert(frame->memory_size == 0);
        assert(frame->memory_stride == 0);
        assert(frame->num_planes >= 1 && frame->num_planes <= 4);
        assert(frame->fourcc != 0);
    }
}

int main(void)
{
    printf("1. Verifying ABI version...\n");
    assert(at_renderer_abi_version() == 1);

    printf("2. Verifying result strings...\n");
    assert(strcmp(at_result_string(AT_SUCCESS), "Success") == 0);
    assert(strcmp(at_result_string(AT_NOT_READY), "Not Ready") == 0);
    assert(strcmp(at_result_string(AT_INVALID_ARGUMENT), "Invalid Argument") == 0);
    assert(strcmp(at_result_string(AT_UNSUPPORTED), "Unsupported Capability") == 0);
    assert(strcmp(at_result_string(AT_OUT_OF_MEMORY), "Out of Memory") == 0);
    assert(strcmp(at_result_string(AT_DEVICE_LOST), "Device Lost") == 0);

    printf("3. Verifying struct sizes and alignments...\n");
    assert(sizeof(struct at_extent) == 8);
    assert(sizeof(struct at_rect) == 16);
    assert(sizeof(struct at_renderer_desc) == 24);
    assert(sizeof(struct at_surface_desc) == 40);
    assert(sizeof(struct at_glyph_upload) == 48);
    assert(sizeof(struct at_glyph_batch) == 32);
    assert(sizeof(struct at_image_upload) == 56);
    assert(sizeof(struct at_bg_rect) == 20);
    assert(sizeof(struct at_text_run) == 32);
    assert(sizeof(struct at_image_run) == 48);
    assert(sizeof(struct at_draw_batch) == 104);
    assert(sizeof(struct at_dmabuf_plane) == 16);
    assert(sizeof(struct at_exported_frame) == 216);
    assert(sizeof(struct at_route_policy) == 32);
    assert(sizeof(struct at_gl_context_probe) == 112);
    assert(sizeof(struct at_renderer_capabilities) == 256);
    assert(sizeof(struct at_opaque_fd_gl_desc) == 224);
    assert(sizeof(struct at_consumer_completion) == 64);
    assert(sizeof(struct at_surface_stats) == 120);
    assert(sizeof(struct at_renderer_stats) == 88);

    printf("4. Verifying renderer creation and validation...\n");
    struct at_renderer *renderer = NULL;
    assert(at_renderer_create(NULL, &renderer) == AT_INVALID_ARGUMENT);

    struct at_renderer_desc bad_ver = {
        .abi_version = 42,
        .struct_size = sizeof(struct at_renderer_desc),
        .flags = 0,
        .preferred_device = NULL,
    };
    assert(at_renderer_create(&bad_ver, &renderer) == AT_INVALID_ARGUMENT);

    struct at_renderer_desc rdesc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(struct at_renderer_desc),
        .flags = 0,
        .preferred_device = "NVIDIA GeForce GTX 750",
    };
    assert(at_renderer_create(&rdesc, &renderer) == AT_SUCCESS);
    assert(renderer != NULL);

    /* Force memory transport so host pixel readback checks stay deterministic on
     * DMA-BUF-capable devices (default Auto would emit a DMA-BUF frame). */
    struct at_route_policy memory_transport = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(struct at_route_policy),
        .mode = AT_ROUTE_MODE_AUTO,
        .content_backend = AT_CONTENT_BACKEND_AUTO,
        .preferred_transport = AT_TRANSPORT_MEMORY,
        .gtk_renderer = AT_GTK_RENDERER_AUTO,
        .strict_no_backend_fallback = 0,
        .strict_no_transport_fallback = 0,
    };
    assert(at_renderer_set_route_policy(renderer, &memory_transport) == AT_SUCCESS);

    printf("5. Verifying surface creation and validation...\n");
    struct at_surface *surface = NULL;
    struct at_surface_desc sdesc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(struct at_surface_desc),
        .surface_id = 999,
        .initial_extent = {.width = 320, .height = 240},
        .scale_factor = 1.0,
        .max_buffer_count = 3,
        .flags = 0,
    };
    assert(at_surface_create(renderer, &sdesc, &surface) == AT_SUCCESS);
    assert(surface != NULL);

    printf("6. Verifying empty poll returns AT_NOT_READY...\n");
    struct at_exported_frame frame;
    memset(&frame, 0, sizeof(frame));
    assert(at_surface_poll_frame(surface, &frame) == AT_NOT_READY);

    printf("7. Verifying draw batch submission and rendered pixels...\n");
    uint32_t test_color = 0xFF112233;
    struct at_bg_rect bg = {
        .rect = {.x = 0, .y = 0, .width = 160, .height = 120},
        .color_rgba = test_color,
    };
    struct at_draw_batch batch = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(struct at_draw_batch),
        .sequence = 10,
        .resize_generation = 1,
        .clip_rect = {.x = 0, .y = 0, .width = 320, .height = 240},
        .bg_rect_count = 1,
        .bg_rects = &bg,
        .text_run_count = 0,
        .text_runs = NULL,
        .image_run_count = 0,
        .image_runs = NULL,
        .damage_count = 0,
        .damage_rects = NULL,
    };
    assert(at_surface_submit(surface, &batch) == AT_SUCCESS);

    printf("8. Verifying polled frame metadata and release...\n");
    assert(at_surface_poll_frame(surface, &frame) == AT_SUCCESS);
    assert(frame.surface_id == 999);
    assert(frame.sequence == 10);
    assert(frame.resize_generation == 1);
    assert(frame.extent.width == 320);
    assert(frame.extent.height == 240);
    assert(frame.kind == AT_FRAME_KIND_MEMORY);
    assert(frame.memory_pixels != NULL);
    assert(frame.release != NULL);

    /* Verify rendered pixel */
    const uint32_t *pixels = (const uint32_t *)frame.memory_pixels;
    assert(pixels[0] == test_color);

    /* Memory-frame field invariants: host pixels, no DMA-BUF planes/metadata. */
    assert(frame.num_planes == 0);
    assert(frame.fourcc == 0);
    assert(frame.modifier == 0);
    assert(frame.memory_size == (size_t)320 * 240 * 4);
    assert(frame.memory_stride == 320 * 4);
    check_exported_frame_invariants(&frame);

    at_frame_release(&frame);
    assert(frame.release == NULL);
    assert(frame.memory_pixels == NULL);

    printf("9. Verifying route policy, capability query, validation, and stats...\n");
    struct at_route_policy policy = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(struct at_route_policy),
        .mode = AT_ROUTE_MODE_OPENGL,
        .content_backend = AT_CONTENT_BACKEND_OPENGL,
        .preferred_transport = AT_TRANSPORT_MEMORY,
        .gtk_renderer = AT_GTK_RENDERER_GL,
        .strict_no_backend_fallback = 0,
        .strict_no_transport_fallback = 0,
    };
    assert(at_renderer_set_route_policy(renderer, &policy) == AT_SUCCESS);

    struct at_route_policy out_policy;
    memset(&out_policy, 0, sizeof(out_policy));
    assert(at_renderer_get_route_policy(renderer, &out_policy) == AT_SUCCESS);
    assert(out_policy.mode == AT_ROUTE_MODE_OPENGL);

    struct at_renderer_capabilities caps;
    memset(&caps, 0, sizeof(caps));
    assert(at_renderer_query_capabilities(renderer, NULL, &caps) == AT_SUCCESS);
    assert(caps.abi_version == AT_RENDERER_ABI_VERSION);
    assert(caps.struct_size == sizeof(struct at_renderer_capabilities));
    assert(caps.opaque_fd_gl_supported == 0);
    assert(caps.reject_reason == AT_CAP_REJECT_POLICY_DISALLOWED);
    assert(caps.selected_transport == AT_TRANSPORT_MEMORY);
    assert(caps.max_surface_slots == AT_DEFAULT_MAX_BUFFER_POOL);

    struct at_surface_stats sstats;
    memset(&sstats, 0, sizeof(sstats));
    assert(at_surface_get_stats(surface, &sstats) == AT_SUCCESS);
    assert(sstats.surface_id == 999);
    assert(sstats.allocated_slots >= 1);
    assert(sstats.active_leases == 0);

    struct at_renderer_stats rstats;
    memset(&rstats, 0, sizeof(rstats));
    assert(at_renderer_get_stats(renderer, &rstats) == AT_SUCCESS);
    assert(rstats.active_surfaces == 1);

    struct at_opaque_fd_gl_desc odesc;
    memset(&odesc, 0, sizeof(odesc));
    assert(at_surface_poll_opaque_fd_frame(surface, &odesc) == AT_UNSUPPORTED);
    assert(at_opaque_fd_gl_desc_validate(&odesc) == AT_INVALID_ARGUMENT);

    int null_fd = open("/dev/null", O_RDONLY);
    assert(null_fd >= 0);
    odesc.abi_version = AT_RENDERER_ABI_VERSION;
    odesc.struct_size = sizeof(struct at_opaque_fd_gl_desc);
    odesc.surface_id = 999;
    odesc.sequence = 1;
    odesc.resize_generation = 1;
    odesc.allocation_generation = 1;
    odesc.import_generation = 1;
    odesc.lease_id = 1;
    odesc.extent.width = 4;
    odesc.extent.height = 4;
    odesc.scale_factor = 1.0;
    odesc.kind = AT_FRAME_KIND_OPAQUE_FD_GL;
    odesc.slot_index = 0;
    odesc.pixel_format = AT_PIXEL_FORMAT_RGBA8;
    odesc.vulkan_format = AT_VK_FORMAT_R8G8B8A8_UNORM;
    odesc.gl_internal_format = AT_GL_RGBA8;
    odesc.tiling = AT_IMAGE_TILING_OPTIMAL;
    odesc.samples = 1;
    odesc.mip_levels = 1;
    odesc.alpha_mode = AT_ALPHA_PREMULTIPLIED;
    odesc.color_space = AT_COLOR_SPACE_SRGB;
    odesc.orientation = AT_ORIENTATION_TOP_LEFT;
    odesc.device_uuid[0] = 0x55;
    odesc.allocation_size = 4096;
    odesc.binding_offset = 0;
    odesc.memory_fd = null_fd;
    odesc.producer_sync_kind = AT_SYNC_HANDLE_NONE;
    odesc.producer_sync_fd = -1;
    odesc.consumer_sync_kind = AT_SYNC_HANDLE_NONE;
    odesc.consumer_sync_fd = -1;
    odesc.released_layout = AT_VK_IMAGE_LAYOUT_GENERAL;
    odesc.dst_queue_family_index = AT_QUEUE_FAMILY_EXTERNAL;
    assert(at_opaque_fd_gl_desc_validate(&odesc) == AT_SUCCESS);
    close(null_fd);

    struct at_consumer_completion comp;
    memset(&comp, 0, sizeof(comp));
    comp.abi_version = AT_RENDERER_ABI_VERSION;
    comp.struct_size = sizeof(struct at_consumer_completion);
    comp.surface_id = 999;
    comp.sync_fd = -1;
    assert(at_frame_notify_consumer_done(surface, &comp) == AT_INVALID_ARGUMENT);

    printf("10. Verifying exported frame DMA-BUF vs memory field invariants...\n");
    struct at_exported_frame dmabuf_frame;
    memset(&dmabuf_frame, 0, sizeof(dmabuf_frame));
    dmabuf_frame.kind = AT_FRAME_KIND_DMABUF;
    dmabuf_frame.fourcc = 0x34325258u; /* DRM_FORMAT_XR24 */
    dmabuf_frame.num_planes = 1;
    dmabuf_frame.planes[0].fd = -1;
    dmabuf_frame.planes[0].stride = 320 * 4;
    check_exported_frame_invariants(&dmabuf_frame);

    printf("11. Verifying route policy transport validation...\n");
    struct at_route_policy tpolicy = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(struct at_route_policy),
        .mode = AT_ROUTE_MODE_AUTO,
        .content_backend = AT_CONTENT_BACKEND_AUTO,
        .preferred_transport = AT_TRANSPORT_DMABUF,
        .gtk_renderer = AT_GTK_RENDERER_AUTO,
        .strict_no_backend_fallback = 0,
        .strict_no_transport_fallback = 0,
    };
    assert(at_renderer_set_route_policy(renderer, &tpolicy) == AT_SUCCESS);
    memset(&out_policy, 0, sizeof(out_policy));
    assert(at_renderer_get_route_policy(renderer, &out_policy) == AT_SUCCESS);
    assert(out_policy.preferred_transport == AT_TRANSPORT_DMABUF);

    tpolicy.preferred_transport = AT_TRANSPORT_OPAQUE_FD_GL;
    assert(at_renderer_set_route_policy(renderer, &tpolicy) == AT_SUCCESS);

    tpolicy.preferred_transport = AT_TRANSPORT_MEMORY;
    assert(at_renderer_set_route_policy(renderer, &tpolicy) == AT_SUCCESS);

    tpolicy.preferred_transport = 99; /* out of range */
    assert(at_renderer_set_route_policy(renderer, &tpolicy) == AT_INVALID_ARGUMENT);

    tpolicy.preferred_transport = AT_TRANSPORT_MEMORY;
    tpolicy.strict_no_transport_fallback = 2; /* out of range */
    assert(at_renderer_set_route_policy(renderer, &tpolicy) == AT_INVALID_ARGUMENT);

    tpolicy.strict_no_transport_fallback = 1;
    assert(at_renderer_set_route_policy(renderer, &tpolicy) == AT_SUCCESS);

    printf("12. Verifying opaque-FD consumer sync kind/FD invariants...\n");
    int sync_fd = open("/dev/null", O_RDONLY);
    int mem_fd = open("/dev/null", O_RDONLY);
    assert(sync_fd >= 0 && mem_fd >= 0);
    odesc.memory_fd = mem_fd; /* re-arm the descriptor whose memory FD was closed above */

    odesc.consumer_sync_kind = AT_SYNC_HANDLE_NONE;
    odesc.consumer_sync_fd = -1;
    assert(at_opaque_fd_gl_desc_validate(&odesc) == AT_SUCCESS);

    odesc.consumer_sync_kind = AT_SYNC_HANDLE_NONE;
    odesc.consumer_sync_fd = sync_fd; /* NONE forbids a live FD */
    assert(at_opaque_fd_gl_desc_validate(&odesc) == AT_INVALID_ARGUMENT);

    odesc.consumer_sync_kind = AT_SYNC_HANDLE_OPAQUE_BINARY_SEMAPHORE_FD;
    odesc.consumer_sync_fd = -1; /* semaphore requires a valid FD */
    assert(at_opaque_fd_gl_desc_validate(&odesc) == AT_INVALID_ARGUMENT);

    odesc.consumer_sync_kind = AT_SYNC_HANDLE_OPAQUE_BINARY_SEMAPHORE_FD;
    odesc.consumer_sync_fd = sync_fd;
    assert(at_opaque_fd_gl_desc_validate(&odesc) == AT_SUCCESS);

    odesc.consumer_sync_kind = AT_SYNC_HANDLE_SYNC_FILE_FD;
    odesc.consumer_sync_fd = sync_fd;
    assert(at_opaque_fd_gl_desc_validate(&odesc) == AT_SUCCESS);

    odesc.consumer_sync_kind = 0xFFFFFFFFu; /* unknown kind */
    odesc.consumer_sync_fd = sync_fd;
    assert(at_opaque_fd_gl_desc_validate(&odesc) == AT_INVALID_ARGUMENT);

    odesc.consumer_sync_kind = AT_SYNC_HANDLE_NONE;
    odesc.consumer_sync_fd = -1;
    assert(at_opaque_fd_gl_desc_validate(&odesc) == AT_SUCCESS);
    close(sync_fd);
    close(mem_fd);

    printf("13. Verifying surface destruction and cleanup...\n");
    at_surface_destroy(surface);
    assert(at_renderer_get_stats(renderer, &rstats) == AT_SUCCESS);
    assert(rstats.active_surfaces == 0);
    at_renderer_destroy(renderer);

    printf("ALL C ABI TESTS PASSED!\n");
    return 0;
}
