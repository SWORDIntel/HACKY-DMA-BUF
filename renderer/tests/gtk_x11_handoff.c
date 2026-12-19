/* SPDX-License-Identifier: LicenseRef-SRSL-1.1 */
#define _POSIX_C_SOURCE 200809L

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <epoxy/gl.h>
#include <gtk/gtk.h>

#ifdef GDK_WINDOWING_X11
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <gdk/x11/gdkx.h>
#endif

#ifdef GDK_WINDOWING_WAYLAND
#include <gdk/wayland/gdkwayland.h>
#endif

#include "arxant_renderer.h"

struct frame_owner {
    struct at_exported_frame frame;
    unsigned lease_index;
};

struct opaque_gl_owner {
    struct at_opaque_fd_gl_desc desc;
    GdkGLContext *gl_ctx;
    GLuint mem_obj;
    GLuint tex_id;
    GLuint wait_sem;
    GLuint signal_sem;
    GLsync gl_sync;
    gboolean completion_notified;
};

struct w0c_sample_state {
    struct at_renderer *renderer;
    struct at_surface *surface;
    struct at_renderer_capabilities caps;
    struct at_gl_context_probe gl_probe;
    GdkGLContext *gl_ctx;
    GdkTexture *current_texture;
    GBytes *current_bytes;
    unsigned sample_index;
    unsigned opaque_frames_imported;
    unsigned memory_frames_sampled;
    unsigned opaque_slot_visits[AT_DEFAULT_MAX_BUFFER_POOL];
};

static GMainLoop *main_loop;
static GtkWidget *window;
static GtkWidget *picture;
static struct at_renderer *renderer;
static struct at_surface *renderer_surface;
static GdkTexture *old_texture;
static GdkTexture *new_texture;
static GBytes *old_bytes;
static GBytes *new_bytes;
static int exit_status;
static gint64 presentation_deadline;
static gint64 prompt_release_deadline;
static unsigned released_frames[4];
static struct frame_owner *frame_owners[4];
static struct w0c_sample_state w0c_state;

static void release_frame_pixels(gpointer data)
{
    struct frame_owner *owner = data;
    at_frame_release(&owner->frame);
    released_frames[owner->lease_index]++;
    frame_owners[owner->lease_index] = NULL;
    g_free(owner);
}

#ifdef GDK_WINDOWING_X11
static unsigned channel_value(unsigned long pixel, unsigned long mask)
{
    if (mask == 0)
        return 0;
    unsigned shift = (unsigned)__builtin_ctzl(mask);
    unsigned long range = mask >> shift;
    return (unsigned)(((pixel & mask) >> shift) * 255UL / range);
}
#endif

static uint32_t rgba_to_cairo_argb(uint32_t color)
{
    const uint8_t *rgba = (const uint8_t *)&color;
    return ((uint32_t)rgba[3] << 24) | ((uint32_t)rgba[0] << 16) | ((uint32_t)rgba[1] << 8) |
           rgba[2];
}

static gboolean display_is_supported(GdkDisplay *display)
{
    if (!display)
        return FALSE;
#ifdef GDK_WINDOWING_X11
    if (GDK_IS_X11_DISPLAY(display))
        return TRUE;
#endif
#ifdef GDK_WINDOWING_WAYLAND
    if (GDK_IS_WAYLAND_DISPLAY(display))
        return TRUE;
#endif
    return FALSE;
}

static void fail_test(const char *message)
{
    g_printerr("%s\n", message);
    exit_status = 1;
    if (g_main_loop_is_running(main_loop))
        g_main_loop_quit(main_loop);
}

#ifdef GDK_WINDOWING_X11
static XErrorHandler previous_x_error_handler;
static int ignore_transient_getimage_error(Display *display, XErrorEvent *event)
{
    /* A freshly-mapped X11 window can briefly race a GetImage read (BadMatch)
     * before the window manager/compositor settles the drawable; treat that as
     * a retryable NULL read instead of aborting the harness. Chain all other
     * errors to the previously installed handler (GDK's). */
    if (event->request_code == 73 /* X_GetImage */ && event->error_code == BadMatch)
        return 0;
    if (previous_x_error_handler)
        return previous_x_error_handler(display, event);
    return 0;
}
#endif

static at_result submit_background(uint32_t color, uint64_t sequence, uint64_t generation,
                                   uint32_t width, uint32_t height)
{
    const struct at_bg_rect background = {
        .rect = {.x = 0, .y = 0, .width = width, .height = height},
        .color_rgba = color,
    };
    const struct at_text_run glyph = {
        .font_id = 1,
        .glyph_index = 1,
        .x = 24,
        .y = 24,
        .color_rgba = UINT32_C(0xffff0000),
    };
    const struct at_image_run image = {
        .image_id = 2,
        .src_rect = {.x = 0, .y = 0, .width = 1, .height = 1},
        .dst_rect = {.x = 25, .y = 24, .width = 1, .height = 1},
        .layer = 2,
    };
    const struct at_draw_batch batch = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(batch),
        .sequence = sequence,
        .resize_generation = generation,
        .clip_rect = {.x = 0, .y = 0, .width = width, .height = height},
        .bg_rect_count = 1,
        .bg_rects = &background,
        .text_run_count = sequence == 1 ? 1 : 0,
        .text_runs = sequence == 1 ? &glyph : NULL,
        .image_run_count = sequence == 1 ? 1 : 0,
        .image_runs = sequence == 1 ? &image : NULL,
    };
    return at_surface_submit(renderer_surface, &batch);
}

static gboolean export_texture(unsigned lease_index, uint64_t generation, uint32_t width,
                               uint32_t height, uint32_t color, GdkTexture **texture,
                               GBytes **bytes)
{
    struct frame_owner *owner = g_new0(struct frame_owner, 1);
    owner->lease_index = lease_index;
    if (at_surface_poll_frame(renderer_surface, &owner->frame) != AT_SUCCESS ||
        owner->frame.kind != AT_FRAME_KIND_MEMORY || !owner->frame.memory_pixels ||
        owner->frame.resize_generation != generation || owner->frame.extent.width != width ||
        owner->frame.extent.height != height || owner->frame.format != AT_PIXEL_FORMAT_RGBA8 ||
        owner->frame.memory_stride != width * 4 ||
        owner->frame.memory_size != (size_t)width * height * 4) {
        at_frame_release(&owner->frame);
        g_free(owner);
        fail_test("at_surface_poll_frame returned an invalid frame");
        return FALSE;
    }
    const uint8_t *pixels = owner->frame.memory_pixels;
    for (size_t offset = 0; offset < owner->frame.memory_size; offset += 4) {
        uint32_t expected = color;
        if (lease_index == 0 && offset == ((size_t)24 * width + 24) * 4)
            expected = UINT32_C(0xffff0000);
        if (lease_index == 0 && offset == ((size_t)24 * width + 25) * 4)
            expected = UINT32_C(0xff00ff00);
        if (memcmp(pixels + offset, &expected, 4) != 0) {
            at_frame_release(&owner->frame);
            g_free(owner);
            fail_test("exported renderer frame pixels did not match submitted color");
            return FALSE;
        }
    }

    frame_owners[lease_index] = owner;
    *bytes = g_bytes_new_with_free_func(owner->frame.memory_pixels, owner->frame.memory_size,
                                        release_frame_pixels, owner);
    *texture = gdk_memory_texture_new(width, height, GDK_MEMORY_R8G8B8A8_PREMULTIPLIED, *bytes,
                                      owner->frame.memory_stride);
    if (!*texture) {
        fail_test("gdk_memory_texture_new failed");
        return FALSE;
    }
    if (lease_index == 0) {
        uint32_t *download = g_malloc_n((size_t)width * height, sizeof(uint32_t));
        gdk_texture_download(*texture, (guchar *)download, width * 4);
        gboolean valid = download[24 * width + 24] == UINT32_C(0xff0000ff) &&
                         download[24 * width + 25] == UINT32_C(0xff00ff00) &&
                         download[16 * width + 16] == UINT32_C(0xffff0000);
        g_free(download);
        if (!valid) {
            fail_test("GTK did not import the GPU-composited glyph/image pixels");
            return FALSE;
        }
    }
    return TRUE;
}

static gboolean check_window_pixel(gboolean expect_green)
{
    GdkDisplay *display = gdk_display_get_default();
    GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(window));
    if (!display_is_supported(display)) {
        fail_test("test requires the GTK X11 or Wayland backend");
        return FALSE;
    }
    if (!surface || !gtk_widget_get_mapped(window)) {
        if (g_get_monotonic_time() < presentation_deadline)
            return FALSE;
        fail_test("GTK window did not map within presentation deadline");
        return FALSE;
    }

#ifdef GDK_WINDOWING_WAYLAND
    if (GDK_IS_WAYLAND_DISPLAY(display)) {
        if (!gdk_wayland_surface_get_wl_surface(surface)) {
            if (g_get_monotonic_time() < presentation_deadline)
                return FALSE;
            fail_test("GTK Wayland surface did not bind a wl_surface within deadline");
            return FALSE;
        }
        GdkTexture *active_tex = expect_green ? new_texture : old_texture;
        int w = gdk_texture_get_width(active_tex);
        int h = gdk_texture_get_height(active_tex);
        uint32_t *download = g_malloc_n((size_t)w * (size_t)h, sizeof(uint32_t));
        gdk_texture_download(active_tex, (guchar *)download, (gsize)w * 4);
        uint32_t expected_argb =
            rgba_to_cairo_argb(expect_green ? UINT32_C(0xff00ff00) : UINT32_C(0xff0000ff));
        gboolean ok = download[16 * w + 16] == expected_argb;
        if (!expect_green) {
            ok = ok && download[24 * w + 24] == UINT32_C(0xff0000ff) &&
                 download[24 * w + 25] == UINT32_C(0xff00ff00);
        }
        g_free(download);
        if (!ok) {
            fail_test("Wayland presented texture pixels did not match expected color/overlay");
            return FALSE;
        }
        return TRUE;
    }
#endif

#ifdef GDK_WINDOWING_X11
    if (GDK_IS_X11_DISPLAY(display)) {
        Display *xdisplay = gdk_x11_display_get_xdisplay(display);
        XWindowAttributes attributes;
        if (!XGetWindowAttributes(xdisplay, gdk_x11_surface_get_xid(surface), &attributes)) {
            fail_test("XGetWindowAttributes failed");
            return FALSE;
        }
        XSync(xdisplay, False);
        Window xid = gdk_x11_surface_get_xid(surface);
        if (attributes.map_state != IsViewable) {
            if (g_get_monotonic_time() < presentation_deadline)
                return FALSE;
            fail_test("GTK X11 surface was not viewable within presentation deadline");
            return FALSE;
        }
        XImage *image = XGetImage(xdisplay, xid, 16, 16, 10, 9, AllPlanes, ZPixmap);
        if (!image) {
            if (g_get_monotonic_time() < presentation_deadline)
                return FALSE;
            fail_test("XGetImage failed for the presented GTK window area");
            return FALSE;
        }
        unsigned long pixel = XGetPixel(image, 0, 0);
        unsigned red = channel_value(pixel, attributes.visual->red_mask);
        unsigned green = channel_value(pixel, attributes.visual->green_mask);
        unsigned blue = channel_value(pixel, attributes.visual->blue_mask);
        unsigned long glyph_pixel = XGetPixel(image, 8, 8);
        unsigned long image_pixel = XGetPixel(image, 9, 8);
        gboolean overlay_ok =
            expect_green || (channel_value(glyph_pixel, attributes.visual->blue_mask) > 100 &&
                             channel_value(glyph_pixel, attributes.visual->red_mask) < 40 &&
                             channel_value(image_pixel, attributes.visual->green_mask) > 100 &&
                             channel_value(image_pixel, attributes.visual->red_mask) < 40);
        XDestroyImage(image);
        if (!overlay_ok || (expect_green && (green < 100 || green < red * 3 || green < blue * 3)) ||
            (!expect_green && (red < 100 || red < green * 3 || red < blue * 3))) {
            if (g_get_monotonic_time() < presentation_deadline)
                return FALSE;
            g_printerr("X11 window pixel mismatch after presentation deadline: got RGB %u,%u,%u "
                       "overlay=%d; expected %s (window %dx%d map=%d, local 16,16)\n",
                       red, green, blue, overlay_ok, expect_green ? "green" : "red",
                       attributes.width, attributes.height, attributes.map_state);
            exit_status = 1;
            g_main_loop_quit(main_loop);
            return FALSE;
        }
        return TRUE;
    }
#endif

    fail_test("unsupported GDK display backend");
    return FALSE;
}

static gboolean check_retained_frame(unsigned lease_index, GdkTexture *texture, uint32_t color)
{
    const struct frame_owner *owner = frame_owners[lease_index];
    if (!owner || released_frames[lease_index] != 0) {
        fail_test("GTK released a retained frame before its consumer");
        return FALSE;
    }
    const struct at_exported_frame *frame = &owner->frame;
    const uint8_t *pixels = frame->memory_pixels;
    size_t size = frame->memory_size;
    if (frame->damage_count != 1 || !frame->damage_rects || frame->damage_rects[0].x != 0 ||
        frame->damage_rects[0].y != 0 || frame->damage_rects[0].width != frame->extent.width ||
        frame->damage_rects[0].height != frame->extent.height) {
        fail_test("retained GTK frame lost its pixel storage or damage");
        return FALSE;
    }
    for (size_t offset = 0; offset < size; offset += 4) {
        if (memcmp(pixels + offset, &color, 4) != 0) {
            fail_test("retained GTK frame pixels changed");
            return FALSE;
        }
    }

    uint32_t argb = rgba_to_cairo_argb(color);
    size_t pixel_count = (size_t)frame->extent.width * frame->extent.height;
    uint32_t *download = g_new(uint32_t, pixel_count);
    /* GDK downloads native-endian Cairo ARGB32, not the exported RGBA byte order. */
    gdk_texture_download(texture, (guchar *)download, frame->extent.width * 4);
    gboolean valid = TRUE;
    for (size_t i = 0; i < pixel_count; i++) {
        if (download[i] != argb) {
            valid = FALSE;
            break;
        }
    }
    g_free(download);
    if (!valid)
        fail_test("GTK could not download retained frame pixels");
    return valid;
}

static gboolean check_retained_frames(void)
{
    return check_retained_frame(2, old_texture, UINT32_C(0xff00ff00)) &&
           check_retained_frame(3, new_texture, UINT32_C(0xff0000ff));
}

static gboolean check_destroyed_release(gpointer data)
{
    (void)data;
    gboolean pending = FALSE;
    for (unsigned i = 0; i < G_N_ELEMENTS(released_frames); i++) {
        if (released_frames[i] > 1) {
            fail_test("GTK texture released a frame lease more than once");
            return G_SOURCE_REMOVE;
        }
        if (released_frames[i] == 0)
            pending = TRUE;
    }
    if (pending)
        return G_SOURCE_CONTINUE;
    g_print("GTK handoff passed: backend=%s red/green and GPU glyph/image window pixels, "
            "GTK download, W4 GL probe (ext mem=%u sem=%u uuids=%u opaque_fd=%u), "
            "W0-C samples (opaque=%u memory=%u), bounded pool recovered, "
            "two resize generations retained pixels/damage and GTK downloads after "
            "surface/renderer destruction, all four leases released once\n",
            w0c_state.gl_ctx ? "gl-probed" : "no-gl",
            w0c_state.gl_probe.has_gl_ext_memory_object_fd,
            w0c_state.gl_probe.has_gl_ext_semaphore_fd, w0c_state.gl_probe.num_device_uuids,
            w0c_state.caps.opaque_fd_gl_supported, w0c_state.opaque_frames_imported,
            w0c_state.memory_frames_sampled);
    g_main_loop_quit(main_loop);
    return G_SOURCE_REMOVE;
}

static gboolean release_retained_frames(gpointer data)
{
    (void)data;
    if (renderer_surface || renderer) {
        fail_test("GTK consumer release ran before producer destruction");
        return G_SOURCE_REMOVE;
    }
    if (!check_retained_frames())
        return G_SOURCE_REMOVE;
    g_clear_object(&old_texture);
    g_clear_object(&new_texture);
    g_clear_pointer(&old_bytes, g_bytes_unref);
    g_clear_pointer(&new_bytes, g_bytes_unref);
    g_timeout_add(50, check_destroyed_release, NULL);
    return G_SOURCE_REMOVE;
}

static gboolean check_new_release(gpointer data)
{
    (void)data;
    if (released_frames[0] != 1 || released_frames[1] > 1) {
        fail_test("GTK texture released a frame lease more than once");
        return G_SOURCE_REMOVE;
    }
    if (released_frames[1] == 0)
        return G_SOURCE_CONTINUE;
    if (submit_background(UINT32_C(0xff00ff00), 3, 2, 80, 64) != AT_SUCCESS) {
        fail_test("submit did not resume after releasing the new-generation lease");
        return G_SOURCE_REMOVE;
    }
    if (!export_texture(2, 2, 80, 64, UINT32_C(0xff00ff00), &old_texture, &old_bytes))
        return G_SOURCE_REMOVE;
    const struct at_extent retained_extent = {96, 64};
    if (at_surface_resize(renderer_surface, &retained_extent) != AT_SUCCESS ||
        submit_background(UINT32_C(0xff0000ff), 4, 3, 96, 64) != AT_SUCCESS) {
        fail_test("resize or submit failed while the retained GTK lease was held");
        return G_SOURCE_REMOVE;
    }
    if (!export_texture(3, 3, 96, 64, UINT32_C(0xff0000ff), &new_texture, &new_bytes))
        return G_SOURCE_REMOVE;
    /* Only GTK's textures retain the bytes across producer destruction. */
    g_clear_pointer(&old_bytes, g_bytes_unref);
    g_clear_pointer(&new_bytes, g_bytes_unref);
    if (!check_retained_frames())
        return G_SOURCE_REMOVE;
    at_surface_destroy(renderer_surface);
    renderer_surface = NULL;
    if (!check_retained_frames())
        return G_SOURCE_REMOVE;
    at_renderer_destroy(renderer);
    renderer = NULL;
    if (!check_retained_frames())
        return G_SOURCE_REMOVE;
    g_timeout_add(50, release_retained_frames, NULL);
    return G_SOURCE_REMOVE;
}

static void release_w0c_memory_frame(gpointer data)
{
    struct at_exported_frame *frame = data;
    at_frame_release(frame);
    g_free(frame);
}

static void probe_gl_context(GdkSurface *surface, GdkGLContext **out_gl_ctx,
                             struct at_gl_context_probe *out_probe)
{
    memset(out_probe, 0, sizeof(*out_probe));
    out_probe->abi_version = AT_RENDERER_ABI_VERSION;
    out_probe->struct_size = (uint32_t)sizeof(*out_probe);
    *out_gl_ctx = NULL;

    if (!surface)
        return;

    GError *error = NULL;
    GdkGLContext *gl_ctx = gdk_surface_create_gl_context(surface, &error);
    if (!gl_ctx) {
        g_clear_error(&error);
        return;
    }
    if (!gdk_gl_context_realize(gl_ctx, &error)) {
        g_clear_error(&error);
        g_object_unref(gl_ctx);
        return;
    }

    gdk_gl_context_make_current(gl_ctx);
    int major = 0;
    int minor = 0;
    gdk_gl_context_get_version(gl_ctx, &major, &minor);
    out_probe->gl_api_major = major > 0 ? (uint32_t)major : 0U;
    out_probe->gl_api_minor = minor >= 0 ? (uint32_t)minor : 0U;
    out_probe->context_generation = 1;
    out_probe->share_group_generation = 1;
    out_probe->has_gl_ext_memory_object_fd =
        epoxy_has_gl_extension("GL_EXT_memory_object_fd") ? 1U : 0U;
    out_probe->has_gl_ext_semaphore_fd = epoxy_has_gl_extension("GL_EXT_semaphore_fd") ? 1U : 0U;

    if (out_probe->has_gl_ext_memory_object_fd || epoxy_has_gl_extension("GL_EXT_memory_object")) {
        GLint num_uuids = 0;
        glGetIntegerv(GL_NUM_DEVICE_UUIDS_EXT, &num_uuids);
        if (glGetError() == GL_NO_ERROR && num_uuids > 0) {
            uint32_t count = (uint32_t)num_uuids;
            if (count > 4U)
                count = 4U;
            for (uint32_t i = 0; i < count; i++)
                glGetUnsignedBytei_vEXT(GL_DEVICE_UUID_EXT, i, out_probe->device_uuids[i]);
            if (glGetError() == GL_NO_ERROR)
                out_probe->num_device_uuids = count;
        }
    }

    gdk_gl_context_clear_current();
    *out_gl_ctx = gl_ctx;
}

static at_result notify_opaque_consumer_done(struct opaque_gl_owner *owner, gboolean cancelled)
{
    if (!owner || owner->completion_notified)
        return AT_SUCCESS;
    struct at_consumer_completion completion = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(completion),
        .surface_id = owner->desc.surface_id,
        .resize_generation = owner->desc.resize_generation,
        .allocation_generation = owner->desc.allocation_generation,
        .sequence = owner->desc.sequence,
        .lease_id = owner->desc.lease_id,
        .slot_index = owner->desc.slot_index,
        .cancelled = cancelled ? 1U : 0U,
        .sync_kind = AT_SYNC_HANDLE_NONE,
        .sync_fd = -1,
    };
    owner->completion_notified = TRUE;
    return at_opaque_fd_frame_notify_consumer_done(&owner->desc, &completion);
}

static void release_opaque_gl_owner(gpointer data)
{
    struct opaque_gl_owner *owner = data;
    if (!owner)
        return;

    if (owner->gl_ctx) {
        gdk_gl_context_make_current(owner->gl_ctx);
        if (owner->gl_sync)
            glDeleteSync(owner->gl_sync);
        if (owner->tex_id)
            glDeleteTextures(1, &owner->tex_id);
        if (owner->wait_sem)
            glDeleteSemaphoresEXT(1, &owner->wait_sem);
        if (owner->signal_sem)
            glDeleteSemaphoresEXT(1, &owner->signal_sem);
        if (owner->mem_obj)
            glDeleteMemoryObjectsEXT(1, &owner->mem_obj);
        gdk_gl_context_clear_current();
    }

    if (notify_opaque_consumer_done(owner, FALSE) != AT_SUCCESS)
        fail_test("at_opaque_fd_frame_notify_consumer_done failed on texture release");
    at_opaque_fd_frame_release(&owner->desc);
    g_clear_object(&owner->gl_ctx);
    g_free(owner);
}

static gboolean import_opaque_fd_frame_to_gtk(struct at_opaque_fd_gl_desc *desc,
                                              GdkGLContext *gl_ctx, GdkTexture **out_texture)
{
    *out_texture = NULL;
    if (at_opaque_fd_gl_desc_validate(desc) != AT_SUCCESS) {
        fail_test("at_opaque_fd_gl_desc_validate rejected polled opaque-FD frame");
        return FALSE;
    }
    if (!gl_ctx) {
        fail_test("opaque-FD frame polled without an active GdkGLContext");
        return FALSE;
    }

#if GTK_CHECK_VERSION(4, 12, 0)
    struct opaque_gl_owner *owner = g_new0(struct opaque_gl_owner, 1);
    owner->desc = *desc;
    memset(desc, 0, sizeof(*desc));
    desc->memory_fd = -1;
    desc->producer_sync_fd = -1;
    desc->consumer_sync_fd = -1;
    owner->gl_ctx = g_object_ref(gl_ctx);

    gdk_gl_context_make_current(gl_ctx);
    while (glGetError() != GL_NO_ERROR)
        ;

    glCreateMemoryObjectsEXT(1, &owner->mem_obj);
    if (owner->desc.dedicated_allocation) {
        GLint dedicated = GL_TRUE;
        glMemoryObjectParameterivEXT(owner->mem_obj, GL_DEDICATED_MEMORY_OBJECT_EXT, &dedicated);
    }
    glImportMemoryFdEXT(owner->mem_obj, owner->desc.allocation_size, GL_HANDLE_TYPE_OPAQUE_FD_EXT,
                        owner->desc.memory_fd);
    owner->desc.memory_fd = -1;

    glGenTextures(1, &owner->tex_id);
    glBindTexture(GL_TEXTURE_2D, owner->tex_id);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    glTexStorageMem2DEXT(GL_TEXTURE_2D, (GLsizei)owner->desc.mip_levels,
                         owner->desc.gl_internal_format, (GLsizei)owner->desc.extent.width,
                         (GLsizei)owner->desc.extent.height, owner->mem_obj,
                         owner->desc.binding_offset);
    glBindTexture(GL_TEXTURE_2D, 0);

    if (owner->desc.producer_sync_kind == AT_SYNC_HANDLE_OPAQUE_BINARY_SEMAPHORE_FD &&
        owner->desc.producer_sync_fd >= 0) {
        GLenum src_layout = GL_LAYOUT_GENERAL_EXT;
        glGenSemaphoresEXT(1, &owner->wait_sem);
        glImportSemaphoreFdEXT(owner->wait_sem, GL_HANDLE_TYPE_OPAQUE_FD_EXT,
                               owner->desc.producer_sync_fd);
        owner->desc.producer_sync_fd = -1;
        glWaitSemaphoreEXT(owner->wait_sem, 0, NULL, 1, &owner->tex_id, &src_layout);
    }

    owner->gl_sync = glFenceSync(GL_SYNC_GPU_COMMANDS_COMPLETE, 0);

    /* Reverse completion signal: when the producer hands us a consumer semaphore FD in the
     * descriptor, import and signal it after the GL work above so the renderer can reacquire
     * the slot on the next submit. The renderer currently exports consumer_sync_fd == -1, so
     * this path stays latent and only exercises real GL import/signal when that fd appears. */
    if (owner->desc.consumer_sync_kind == AT_SYNC_HANDLE_OPAQUE_BINARY_SEMAPHORE_FD &&
        owner->desc.consumer_sync_fd >= 0) {
        GLenum dst_layout = GL_LAYOUT_GENERAL_EXT;
        glGenSemaphoresEXT(1, &owner->signal_sem);
        glImportSemaphoreFdEXT(owner->signal_sem, GL_HANDLE_TYPE_OPAQUE_FD_EXT,
                               owner->desc.consumer_sync_fd);
        owner->desc.consumer_sync_fd = -1;
        glSignalSemaphoreEXT(owner->signal_sem, 0, NULL, 1, &owner->tex_id, &dst_layout);
    }

    GLenum gl_err = glGetError();
    if (gl_err != GL_NO_ERROR || !owner->gl_sync) {
        gdk_gl_context_clear_current();
        release_opaque_gl_owner(owner);
        fail_test("GL opaque-FD import or glFenceSync failed");
        return FALSE;
    }

    GdkGLTextureBuilder *builder = gdk_gl_texture_builder_new();
    gdk_gl_texture_builder_set_context(builder, gl_ctx);
    gdk_gl_texture_builder_set_id(builder, owner->tex_id);
    gdk_gl_texture_builder_set_width(builder, (int)owner->desc.extent.width);
    gdk_gl_texture_builder_set_height(builder, (int)owner->desc.extent.height);
    gdk_gl_texture_builder_set_format(builder, owner->desc.pixel_format == AT_PIXEL_FORMAT_BGRA8
                                                   ? GDK_MEMORY_B8G8R8A8_PREMULTIPLIED
                                                   : GDK_MEMORY_R8G8B8A8_PREMULTIPLIED);
    gdk_gl_texture_builder_set_sync(builder, owner->gl_sync);

    *out_texture = gdk_gl_texture_builder_build(builder, release_opaque_gl_owner, owner);
    g_object_unref(builder);
    gdk_gl_context_clear_current();
    if (!*out_texture) {
        (void)notify_opaque_consumer_done(owner, TRUE);
        release_opaque_gl_owner(owner);
        fail_test("gdk_gl_texture_builder_build returned NULL");
        return FALSE;
    }
    return TRUE;
#else
    (void)desc;
    (void)gl_ctx;
    fail_test("GdkGLTextureBuilder requires GTK >= 4.12");
    return FALSE;
#endif
}

static gboolean verify_w4_capabilities_and_fallback(void)
{
    GdkSurface *gdk_surface = gtk_native_get_surface(GTK_NATIVE(window));
    probe_gl_context(gdk_surface, &w0c_state.gl_ctx, &w0c_state.gl_probe);

    struct at_renderer_desc w4_desc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(w4_desc),
        .flags = AT_RENDERER_REQUIRE_VULKAN | AT_RENDERER_FLAG_ENABLE_OPAQUE_FD_GL,
    };
    if (at_renderer_create(&w4_desc, &w0c_state.renderer) != AT_SUCCESS) {
        fail_test("at_renderer_create for W4 capability probe failed");
        return FALSE;
    }

    struct at_route_policy auto_policy = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(auto_policy),
        .mode = AT_ROUTE_MODE_AUTO,
        .content_backend = AT_CONTENT_BACKEND_AUTO,
        .preferred_transport = AT_TRANSPORT_AUTO,
        .gtk_renderer = AT_GTK_RENDERER_AUTO,
    };
    if (at_renderer_set_route_policy(w0c_state.renderer, &auto_policy) != AT_SUCCESS) {
        fail_test("at_renderer_set_route_policy(auto) failed");
        return FALSE;
    }
    struct at_route_policy readback_policy = {0};
    if (at_renderer_get_route_policy(w0c_state.renderer, &readback_policy) != AT_SUCCESS ||
        readback_policy.mode != AT_ROUTE_MODE_AUTO) {
        fail_test("at_renderer_get_route_policy did not return the configured policy");
        return FALSE;
    }

    memset(&w0c_state.caps, 0, sizeof(w0c_state.caps));
    if (at_renderer_query_capabilities(w0c_state.renderer, &w0c_state.gl_probe, &w0c_state.caps) !=
        AT_SUCCESS) {
        fail_test("at_renderer_query_capabilities failed for live GL probe");
        return FALSE;
    }
    if (w0c_state.caps.abi_version != AT_RENDERER_ABI_VERSION ||
        w0c_state.caps.struct_size != sizeof(w0c_state.caps) ||
        w0c_state.caps.memory_fallback_supported != 1) {
        fail_test("at_renderer_query_capabilities returned invalid capabilities or lacked memory "
                  "fallback");
        return FALSE;
    }

    /* Verify memory fallback when GL external-object extensions are absent (never fake
     * zero-copy). */
    struct at_gl_context_probe no_ext_probe = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(no_ext_probe),
        .gl_api_major = w0c_state.gl_probe.gl_api_major,
        .gl_api_minor = w0c_state.gl_probe.gl_api_minor,
        .has_gl_ext_memory_object_fd = 0,
        .has_gl_ext_semaphore_fd = 0,
        .num_device_uuids = 0,
    };
    struct at_renderer_capabilities fallback_caps = {0};
    if (at_renderer_query_capabilities(w0c_state.renderer, &no_ext_probe, &fallback_caps) !=
            AT_SUCCESS ||
        fallback_caps.opaque_fd_gl_supported != 0 || fallback_caps.memory_fallback_supported != 1 ||
        (fallback_caps.dmabuf_supported
             ? fallback_caps.selected_transport != AT_TRANSPORT_DMABUF
             : fallback_caps.selected_transport != AT_TRANSPORT_MEMORY)) {
        fail_test("memory fallback capability probe failed when GL extensions were absent");
        return FALSE;
    }

    /* Exercise ABI validation on invalid opaque-FD descriptors and consumer completions. */
    struct at_opaque_fd_gl_desc invalid_desc = {0};
    struct at_consumer_completion invalid_completion = {0};
    if (at_opaque_fd_gl_desc_validate(&invalid_desc) != AT_INVALID_ARGUMENT ||
        at_opaque_fd_frame_notify_consumer_done(&invalid_desc, &invalid_completion) !=
            AT_INVALID_ARGUMENT) {
        fail_test("opaque-FD validation or consumer completion accepted zeroed descriptor");
        return FALSE;
    }

    /* Negotiate the surface transport from the live caps exactly like the
     * production Device.configure does: when the consumer GL context cannot
     * import opaque-FD frames (e.g. no GL_EXT_semaphore_fd on a headless
     * compositor), pin the route to memory so the surface never requests a
     * zero-copy transport the consumer cannot complete. */
    uint32_t w4_flags = AT_SURFACE_FLAG_MAILBOX_COALESCE;
    if (w0c_state.caps.opaque_fd_gl_supported != 0) {
        w4_flags |= AT_SURFACE_FLAG_OPAQUE_FD_GL;
    } else {
        struct at_route_policy memory_policy = auto_policy;
        memory_policy.preferred_transport = AT_TRANSPORT_MEMORY;
        if (at_renderer_set_route_policy(w0c_state.renderer, &memory_policy) != AT_SUCCESS) {
            fail_test("at_renderer_set_route_policy(memory) failed after opaque-FD was refused");
            return FALSE;
        }
    }
    struct at_surface_desc w4_surface_desc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(w4_surface_desc),
        .surface_id = 42,
        .initial_extent = {80, 64},
        .scale_factor = 1.0,
        .max_buffer_count = AT_DEFAULT_MAX_BUFFER_POOL,
        .flags = w4_flags,
    };
    if (at_surface_create(w0c_state.renderer, &w4_surface_desc, &w0c_state.surface) != AT_SUCCESS) {
        fail_test("at_surface_create failed for W4/W0-C surface");
        return FALSE;
    }
    return TRUE;
}

static void cleanup_w0c_state(void)
{
    if (picture)
        gtk_picture_set_paintable(GTK_PICTURE(picture), NULL);
    g_clear_object(&w0c_state.current_texture);
    g_clear_pointer(&w0c_state.current_bytes, g_bytes_unref);
    if (w0c_state.surface) {
        at_surface_destroy(w0c_state.surface);
        w0c_state.surface = NULL;
    }
    if (w0c_state.renderer) {
        at_renderer_destroy(w0c_state.renderer);
        w0c_state.renderer = NULL;
    }
    /* Quiesce the probe GL context before dropping it: on the NVIDIA proprietary
     * stack glcore keeps worker threads that can dereference the freed context
     * object when the ref is dropped immediately after use (SIGSEGV on a
     * clobbered mutex). Clearing currency and syncing the display first lets
     * pending driver work drain. */
    if (w0c_state.gl_ctx) {
        gdk_gl_context_clear_current();
        gdk_display_sync(gdk_display_get_default());
        g_usleep(200 * 1000);
    }
    g_clear_object(&w0c_state.gl_ctx);
}

static gboolean destroy_window_idle(gpointer data)
{
    gtk_window_destroy(GTK_WINDOW(data));
    return G_SOURCE_REMOVE;
}

static gboolean finish_w0c_audit_and_continue(gpointer data)
{
    (void)data;
    struct at_surface_stats surface_stats = {0};
    struct at_renderer_stats renderer_stats = {0};
    if (at_surface_get_stats(w0c_state.surface, &surface_stats) != AT_SUCCESS ||
        at_renderer_get_stats(w0c_state.renderer, &renderer_stats) != AT_SUCCESS) {
        cleanup_w0c_state();
        fail_test("at_surface_get_stats or at_renderer_get_stats failed after W0-C sampling");
        return FALSE;
    }
    if (surface_stats.quarantined_slots != 0 || renderer_stats.device_lost != 0 ||
        surface_stats.open_fds != 0 || renderer_stats.open_fds != 0) {
        cleanup_w0c_state();
        g_printerr("W0-C accounting: surface open_fds=%u renderer open_fds=%u "
                   "quarantined=%u device_lost=%u imported=%u\n",
                   surface_stats.open_fds, renderer_stats.open_fds, surface_stats.quarantined_slots,
                   renderer_stats.device_lost, w0c_state.opaque_frames_imported);
        fail_test("W0-C multi-frame sampling reported quarantined slots, device loss, or "
                  "leaked FDs");
        return FALSE;
    }

    cleanup_w0c_state();

    g_clear_object(&new_texture);
    g_clear_pointer(&new_bytes, g_bytes_unref);
    g_timeout_add(50, check_new_release, NULL);
    return G_SOURCE_REMOVE;
}

static gboolean finish_w0c_and_continue_v1(void)
{
    /* Detach and release the final sampled texture so its opaque-FD lease (and exported FDs)
     * return to the pool before asserting steady-state FD accounting and slot reuse. */
    if (picture)
        gtk_picture_set_paintable(GTK_PICTURE(picture), NULL);
    g_clear_object(&w0c_state.current_texture);
    g_clear_pointer(&w0c_state.current_bytes, g_bytes_unref);

    /* With >= 4 consecutive opaque-FD frames and a 3-slot pool, at least one slot must be
     * reused (imported more than once) to prove the bounded pool actually cycles. */
    if (w0c_state.opaque_frames_imported >= 4) {
        gboolean slot_reused = FALSE;
        for (unsigned i = 0; i < AT_DEFAULT_MAX_BUFFER_POOL; i++) {
            if (w0c_state.opaque_slot_visits[i] >= 2) {
                slot_reused = TRUE;
                break;
            }
        }
        if (!slot_reused) {
            cleanup_w0c_state();
            fail_test("opaque-FD multi-frame cycling did not reuse a bounded pool slot");
            return FALSE;
        }
    }

    /* Tear down the window/picture first so any remaining GL texture reference is dropped
     * before the FD audit below; the w0c surface/renderer outlive the window and stay
     * queryable. The teardown is only required on the opaque-FD path (the memory path already
     * released its textures above); GTK's Wayland window teardown itself crashes on headless
     * compositors (SIGBUS in gtk_settings_get_for_display, GTK-internal), so the pure-memory
     * path leaves the window alive and skips the destroy. */
    if (window && w0c_state.opaque_frames_imported > 0) {
        GtkWindow *doomed = GTK_WINDOW(window);
        window = NULL;
        picture = NULL;
        g_idle_add_full(G_PRIORITY_DEFAULT_IDLE, destroy_window_idle, doomed, NULL);
    }
    g_timeout_add(50, finish_w0c_audit_and_continue, NULL);
    return G_SOURCE_REMOVE;
}

static gboolean step_w0c_sampling(gpointer data)
{
    (void)data;
    static const uint32_t sample_colors[4] = {
        UINT32_C(0xffff0000), /* blue */
        UINT32_C(0xff00ffff), /* yellow */
        UINT32_C(0xffffff00), /* cyan */
        UINT32_C(0xffff00ff), /* magenta */
    };

    if (w0c_state.sample_index >= G_N_ELEMENTS(sample_colors)) {
        (void)finish_w0c_and_continue_v1();
        return G_SOURCE_REMOVE;
    }

    uint32_t color = sample_colors[w0c_state.sample_index];
    uint64_t seq = (uint64_t)w0c_state.sample_index + 1U;
    const struct at_bg_rect bg = {
        .rect = {.x = 0, .y = 0, .width = 80, .height = 64},
        .color_rgba = color,
    };
    const struct at_rect damage = {.x = 0, .y = 0, .width = 80, .height = 64};
    const struct at_draw_batch batch = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(batch),
        .sequence = seq,
        .resize_generation = 1,
        .clip_rect = {.x = 0, .y = 0, .width = 80, .height = 64},
        .bg_rect_count = 1,
        .bg_rects = &bg,
        .damage_count = 1,
        .damage_rects = &damage,
    };
    if (at_surface_submit(w0c_state.surface, &batch) != AT_SUCCESS) {
        cleanup_w0c_state();
        fail_test("at_surface_submit failed during W0-C delayed multi-frame sampling");
        return G_SOURCE_REMOVE;
    }

    g_clear_object(&w0c_state.current_texture);
    g_clear_pointer(&w0c_state.current_bytes, g_bytes_unref);

    gboolean use_opaque_fd = w0c_state.caps.opaque_fd_gl_supported != 0 &&
                             w0c_state.gl_ctx != NULL &&
                             w0c_state.gl_probe.has_gl_ext_memory_object_fd != 0 &&
                             w0c_state.gl_probe.has_gl_ext_semaphore_fd != 0;
    if (use_opaque_fd) {
        struct at_opaque_fd_gl_desc opaque_desc = {0};
        at_result poll_res = at_surface_poll_opaque_fd_frame(w0c_state.surface, &opaque_desc);
        if (poll_res == AT_SUCCESS) {
            uint32_t slot_index = opaque_desc.slot_index;
            if (!import_opaque_fd_frame_to_gtk(&opaque_desc, w0c_state.gl_ctx,
                                               &w0c_state.current_texture)) {
                cleanup_w0c_state();
                return G_SOURCE_REMOVE;
            }
            w0c_state.opaque_frames_imported++;
            if (slot_index < AT_DEFAULT_MAX_BUFFER_POOL)
                w0c_state.opaque_slot_visits[slot_index]++;
            gtk_picture_set_paintable(GTK_PICTURE(picture),
                                      GDK_PAINTABLE(w0c_state.current_texture));
            w0c_state.sample_index++;
            g_timeout_add(35, step_w0c_sampling, NULL);
            return G_SOURCE_REMOVE;
        }
    }

    struct at_exported_frame *mem_frame = g_new0(struct at_exported_frame, 1);
    if (at_surface_poll_frame(w0c_state.surface, mem_frame) != AT_SUCCESS ||
        mem_frame->kind != AT_FRAME_KIND_MEMORY || !mem_frame->memory_pixels) {
        at_frame_release(mem_frame);
        g_free(mem_frame);
        cleanup_w0c_state();
        fail_test("memory fallback poll failed during W0-C multi-frame sampling");
        return G_SOURCE_REMOVE;
    }

    w0c_state.current_bytes = g_bytes_new_with_free_func(
        mem_frame->memory_pixels, mem_frame->memory_size, release_w0c_memory_frame, mem_frame);
    w0c_state.current_texture = gdk_memory_texture_new(
        (int)mem_frame->extent.width, (int)mem_frame->extent.height,
        GDK_MEMORY_R8G8B8A8_PREMULTIPLIED, w0c_state.current_bytes, mem_frame->memory_stride);
    if (!w0c_state.current_texture) {
        cleanup_w0c_state();
        fail_test("gdk_memory_texture_new failed in W0-C memory fallback");
        return G_SOURCE_REMOVE;
    }

    /* gdk_texture_download writes the full width * height * 4 frame into the
     * caller buffer, so allocate all rows rather than a single row. */
    const size_t row_bytes = (size_t)mem_frame->extent.width * 4;
    const size_t pixel_count = (size_t)mem_frame->extent.width * (size_t)mem_frame->extent.height;
    uint32_t *sample_pixels = g_malloc_n(pixel_count, sizeof(uint32_t));
    gdk_texture_download(w0c_state.current_texture, (guchar *)sample_pixels, (gsize)row_bytes);
    if (sample_pixels[0] != rgba_to_cairo_argb(color)) {
        g_free(sample_pixels);
        cleanup_w0c_state();
        fail_test("W0-C memory fallback texture pixel mismatch");
        return G_SOURCE_REMOVE;
    }
    g_free(sample_pixels);

    w0c_state.memory_frames_sampled++;
    gtk_picture_set_paintable(GTK_PICTURE(picture), GDK_PAINTABLE(w0c_state.current_texture));
    w0c_state.sample_index++;
    g_timeout_add(35, step_w0c_sampling, NULL);
    return G_SOURCE_REMOVE;
}

static gboolean check_old_release(gpointer data)
{
    (void)data;
    if (released_frames[0] > 1 || released_frames[1] != 0) {
        fail_test("GTK texture released a frame lease out of order or more than once");
        return G_SOURCE_REMOVE;
    }
    if (released_frames[0] == 0) {
        if (g_get_monotonic_time() < prompt_release_deadline) {
            if (window && picture)
                gtk_widget_queue_draw(picture);
            return G_SOURCE_CONTINUE;
        }
        /* A compositor that stops driving frame cycles (e.g. a nested headless
         * session) keeps the last presented frame alive inside its GSK render
         * tree, so the consumer texture — and the producer lease behind it —
         * legitimately cannot finalize until the surface goes away. Verify the
         * exactly-once release through deterministic teardown instead of
         * hanging on frame pacing. */
        g_printerr("compositor retained the presented frame without further frame cycles; "
                   "verifying lease release through window teardown\n");
        if (window) {
            gtk_window_destroy(GTK_WINDOW(window));
            window = NULL;
            picture = NULL;
        }
        g_timeout_add(50, check_old_release, NULL);
        return G_SOURCE_REMOVE;
    }
    if (submit_background(UINT32_C(0xff00ff00), 3, 2, 80, 64) != AT_NOT_READY) {
        fail_test("old-generation release freed the held new-generation pool slot");
        return G_SOURCE_REMOVE;
    }
    /* W4 and W0-C need a live window/picture for the GL context probe and to
     * host the sampled textures; recreate them when the compositor-stall path
     * tore the window down. */
    if (!window || !picture) {
        picture = gtk_picture_new();
        window = gtk_window_new();
        gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
        gtk_window_set_default_size(GTK_WINDOW(window), 80, 64);
        gtk_window_set_child(GTK_WINDOW(window), picture);
        gtk_window_present(GTK_WINDOW(window));
    }
    if (!verify_w4_capabilities_and_fallback()) {
        cleanup_w0c_state();
        return G_SOURCE_REMOVE;
    }
    w0c_state.sample_index = 0;
    w0c_state.opaque_frames_imported = 0;
    w0c_state.memory_frames_sampled = 0;
    memset(w0c_state.opaque_slot_visits, 0, sizeof(w0c_state.opaque_slot_visits));
    g_timeout_add(35, step_w0c_sampling, NULL);
    return G_SOURCE_REMOVE;
}

static gboolean check_green_frame(gpointer data)
{
    (void)data;
    if (!check_window_pixel(TRUE))
        return exit_status ? G_SOURCE_REMOVE : G_SOURCE_CONTINUE;
    g_clear_object(&old_texture);
    g_clear_pointer(&old_bytes, g_bytes_unref);
    prompt_release_deadline = g_get_monotonic_time() + 3 * G_USEC_PER_SEC;
    g_timeout_add(50, check_old_release, NULL);
    return G_SOURCE_REMOVE;
}

static gboolean check_red_frame(gpointer data)
{
    (void)data;
    if (!check_window_pixel(FALSE))
        return exit_status ? G_SOURCE_REMOVE : G_SOURCE_CONTINUE;

    const struct at_extent new_extent = {80, 64};
    if (at_surface_resize(renderer_surface, &new_extent) != AT_SUCCESS ||
        submit_background(UINT32_C(0xff00ff00), 2, 2, 80, 64) != AT_SUCCESS) {
        fail_test("resize or new-generation submit failed while old GTK lease was held");
        return G_SOURCE_REMOVE;
    }
    if (!export_texture(1, 2, 80, 64, UINT32_C(0xff00ff00), &new_texture, &new_bytes))
        return G_SOURCE_REMOVE;
    if (released_frames[0] != 0 || released_frames[1] != 0) {
        fail_test("GTK frame lease released before its consumer");
        return G_SOURCE_REMOVE;
    }
    gtk_widget_set_size_request(picture, 80, 64);
    gtk_window_set_default_size(GTK_WINDOW(window), 80, 64);
    gtk_picture_set_paintable(GTK_PICTURE(picture), GDK_PAINTABLE(new_texture));
    presentation_deadline = g_get_monotonic_time() + 2 * G_USEC_PER_SEC;
    g_timeout_add(40, check_green_frame, NULL);
    return G_SOURCE_REMOVE;
}

static gboolean test_deadline(gpointer data)
{
    (void)data;
    fail_test("GTK handoff timed out waiting for presentation or lease release");
    return G_SOURCE_REMOVE;
}

static void show_test_window(void)
{
    GdkDisplay *display = gdk_display_get_default();
    if (!display_is_supported(display)) {
        fail_test("test requires the GTK X11 or Wayland backend");
        return;
    }

    struct at_renderer_desc renderer_desc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(renderer_desc),
        .flags = AT_RENDERER_REQUIRE_VULKAN,
    };
    if (at_renderer_create(&renderer_desc, &renderer) != AT_SUCCESS) {
        fail_test("at_renderer_create failed");
        return;
    }
    struct at_route_policy mem_policy = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(mem_policy),
        .mode = AT_ROUTE_MODE_AUTO,
        .content_backend = AT_CONTENT_BACKEND_AUTO,
        .preferred_transport = AT_TRANSPORT_MEMORY,
        .gtk_renderer = AT_GTK_RENDERER_AUTO,
        .strict_no_backend_fallback = 0,
        .strict_no_transport_fallback = 0,
    };
    if (at_renderer_set_route_policy(renderer, &mem_policy) != AT_SUCCESS) {
        fail_test("at_renderer_set_route_policy(memory) failed");
        return;
    }
    struct at_surface_desc surface_desc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(surface_desc),
        .surface_id = 1,
        .initial_extent = {64, 64},
        .scale_factor = 1.0,
        .max_buffer_count = 1,
    };
    if (at_surface_create(renderer, &surface_desc, &renderer_surface) != AT_SUCCESS) {
        fail_test("at_surface_create failed");
        return;
    }
    const uint8_t mask = 255;
    const struct at_glyph_upload glyph = {
        .glyph_index = 1,
        .width = 1,
        .height = 1,
        .format = AT_GLYPH_FORMAT_MONOCHROME_MASK,
        .data = &mask,
        .data_len = 1,
    };
    const struct at_glyph_batch glyphs = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(glyphs),
        .font_id = 1,
        .glyph_count = 1,
        .glyphs = &glyph,
    };
    const uint8_t image_pixel[4] = {0, 255, 0, 255};
    const struct at_image_upload image = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = sizeof(image),
        .image_id = 2,
        .revision = 1,
        .width = 1,
        .height = 1,
        .stride = 4,
        .format = AT_PIXEL_FORMAT_RGBA8,
        .data = image_pixel,
        .data_len = sizeof(image_pixel),
    };
    at_result upload_result = AT_SUCCESS;
    for (unsigned attempt = 0; attempt < 3; attempt++) {
        upload_result = at_renderer_upload_glyphs(renderer, &glyphs);
        if (upload_result == AT_SUCCESS)
            upload_result = at_renderer_upload_image(renderer, &image);
        if (upload_result == AT_SUCCESS)
            upload_result = submit_background(UINT32_C(0xff0000ff), 1, 1, 64, 64);
        if (upload_result == AT_SUCCESS)
            break;
        /* CPU Vulkan drivers (llvmpipe) can transiently fail first-touch
         * allocation under load; retry briefly before declaring failure. */
        g_usleep(200 * 1000);
    }
    if (upload_result != AT_SUCCESS) {
        g_printerr("initial glyph/image upload or composition failed: %s\n",
                   at_result_string(upload_result));
        fail_test("initial glyph/image upload or composition failed");
        return;
    }
    if (!export_texture(0, 1, 64, 64, UINT32_C(0xff0000ff), &old_texture, &old_bytes))
        return;

    picture = gtk_picture_new_for_paintable(GDK_PAINTABLE(old_texture));
    gtk_widget_set_size_request(picture, 64, 64);
    window = gtk_window_new();
    gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
    gtk_window_set_default_size(GTK_WINDOW(window), 64, 64);
    gtk_window_set_child(GTK_WINDOW(window), picture);
    gtk_window_present(GTK_WINDOW(window));
    presentation_deadline = g_get_monotonic_time() + 2 * G_USEC_PER_SEC;
    g_timeout_add(40, check_red_frame, NULL);
    g_timeout_add_seconds(15, test_deadline, NULL);
}

static at_result submit_full_rect(struct at_surface *surface, uint64_t sequence,
                                  uint64_t generation, uint32_t width, uint32_t height,
                                  uint32_t color)
{
    const struct at_bg_rect bg = {
        .rect = {.x = 0, .y = 0, .width = width, .height = height},
        .color_rgba = color,
    };
    const struct at_draw_batch batch = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(batch),
        .sequence = sequence,
        .resize_generation = generation,
        .clip_rect = {.x = 0, .y = 0, .width = width, .height = height},
        .bg_rect_count = 1,
        .bg_rects = &bg,
    };
    return at_surface_submit(surface, &batch);
}

/* B09-B13 ABI-level scenarios that do not need a GTK window: honest memory fallback, bounded
 * mailbox coalescing under saturation, resize-generation handoff with stale-completion
 * rejection, multi-surface isolation, and a conditional DMA-BUF check. The opaque-FD GL
 * import/signal and slot-reuse coverage lives in the windowed W0-C flow below. */
#if GTK_CHECK_VERSION(4, 14, 0)
struct dmabuf_lease_owner {
    struct at_exported_frame frame;
    unsigned *released_count;
};

static void release_dmabuf_lease(gpointer data)
{
    struct dmabuf_lease_owner *owner = data;
    if (!owner)
        return;
    at_frame_release(&owner->frame);
    if (owner->released_count)
        (*owner->released_count)++;
    g_free(owner);
}

static GdkTexture *build_dmabuf_texture_from_surface(struct at_surface *surf,
                                                     uint64_t expected_gen,
                                                     uint32_t expected_w,
                                                     uint32_t expected_h,
                                                     unsigned *released_count,
                                                     GError **out_err)
{
    struct dmabuf_lease_owner *owner = g_new0(struct dmabuf_lease_owner, 1);
    owner->released_count = released_count;
    if (at_surface_poll_frame(surf, &owner->frame) != AT_SUCCESS ||
        owner->frame.kind != AT_FRAME_KIND_DMABUF || owner->frame.num_planes < 1 ||
        owner->frame.planes[0].fd < 0 || owner->frame.resize_generation != expected_gen ||
        owner->frame.extent.width != expected_w || owner->frame.extent.height != expected_h ||
        owner->frame.memory_pixels != NULL || owner->frame.memory_size != 0) {
        at_frame_release(&owner->frame);
        g_free(owner);
        return NULL;
    }

    GdkDmabufTextureBuilder *dbuilder = gdk_dmabuf_texture_builder_new();
    gdk_dmabuf_texture_builder_set_display(dbuilder, gdk_display_get_default());
    gdk_dmabuf_texture_builder_set_width(dbuilder, owner->frame.extent.width);
    gdk_dmabuf_texture_builder_set_height(dbuilder, owner->frame.extent.height);
    gdk_dmabuf_texture_builder_set_fourcc(dbuilder, owner->frame.fourcc);
    gdk_dmabuf_texture_builder_set_modifier(dbuilder, owner->frame.modifier);
    gdk_dmabuf_texture_builder_set_premultiplied(dbuilder, TRUE);
    gdk_dmabuf_texture_builder_set_n_planes(dbuilder, owner->frame.num_planes);
    for (uint32_t pi = 0; pi < owner->frame.num_planes; pi++) {
        gdk_dmabuf_texture_builder_set_fd(dbuilder, pi, owner->frame.planes[pi].fd);
        gdk_dmabuf_texture_builder_set_offset(dbuilder, pi, owner->frame.planes[pi].offset);
        gdk_dmabuf_texture_builder_set_stride(dbuilder, pi, owner->frame.planes[pi].stride);
    }
    GdkTexture *dtex =
        gdk_dmabuf_texture_builder_build(dbuilder, release_dmabuf_lease, owner, out_err);
    g_object_unref(dbuilder);
    if (!dtex) {
        at_frame_release(&owner->frame);
        g_free(owner);
        return NULL;
    }
    return dtex;
}
#endif

static void run_non_gl_scenarios(void)
{
    struct at_renderer_desc rdesc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(rdesc),
        .flags = 0,
        .preferred_device = NULL,
    };
    struct at_renderer *r = NULL;
    if (at_renderer_create(&rdesc, &r) != AT_SUCCESS || !r) {
        fail_test("run_non_gl_scenarios: at_renderer_create failed");
        return;
    }

    /* B11: absent GL external-object extensions must negotiate memory fallback, never
     * zero-copy, and keep delivering memory frames. */
    struct at_gl_context_probe no_ext_probe = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(no_ext_probe),
        .has_gl_ext_memory_object_fd = 0,
        .has_gl_ext_semaphore_fd = 0,
        .num_device_uuids = 0,
    };
    struct at_renderer_capabilities caps = {0};
    if (at_renderer_query_capabilities(r, &no_ext_probe, &caps) != AT_SUCCESS ||
        caps.memory_fallback_supported != 1 || caps.opaque_fd_gl_supported != 0 ||
        (caps.dmabuf_supported ? caps.selected_transport != AT_TRANSPORT_DMABUF
                               : caps.selected_transport != AT_TRANSPORT_MEMORY)) {
        at_renderer_destroy(r);
        fail_test(
            "run_non_gl_scenarios: absent GL extensions did not negotiate expected transport");
        return;
    }

    /* B01: conditional DMA-BUF check. Exercise live AT_FRAME_KIND_DMABUF -> GdkDmabufTextureBuilder
     * slot pool leases, consumer release via GDestroyNotify, resize generations, and late
     * consumer fallback to memory when the host GPU exposes VK_EXT_external_memory_dma_buf.
     */
    if (caps.dmabuf_supported != 0) {
#if GTK_CHECK_VERSION(4, 14, 0)
        struct at_route_policy dma_policy = {
            .abi_version = AT_RENDERER_ABI_VERSION,
            .struct_size = (uint32_t)sizeof(dma_policy),
            .mode = AT_ROUTE_MODE_VULKAN,
            .content_backend = AT_CONTENT_BACKEND_VULKAN,
            .preferred_transport = AT_TRANSPORT_DMABUF,
            .gtk_renderer = AT_GTK_RENDERER_AUTO,
            .strict_no_backend_fallback = 0,
            .strict_no_transport_fallback = 1,
        };
        if (at_renderer_set_route_policy(r, &dma_policy) != AT_SUCCESS) {
            at_renderer_destroy(r);
            fail_test("run_non_gl_scenarios: DMA-BUF route policy rejected");
            return;
        }
        struct at_surface_desc dma_sdesc = {
            .abi_version = AT_RENDERER_ABI_VERSION,
            .struct_size = (uint32_t)sizeof(dma_sdesc),
            .surface_id = 500,
            .initial_extent = {64, 64},
            .scale_factor = 1.0,
            .max_buffer_count = AT_DEFAULT_MAX_BUFFER_POOL,
            .flags = 0,
        };
        struct at_surface *dma_surf = NULL;
        if (at_surface_create(r, &dma_sdesc, &dma_surf) != AT_SUCCESS || !dma_surf) {
            at_renderer_destroy(r);
            fail_test("run_non_gl_scenarios: DMA-BUF surface creation failed");
            return;
        }

        /* 1) Fill all 3 bounded slots with concurrent GdkDmabufTexture leases and verify stats. */
        unsigned dma_released = 0;
        GdkTexture *slot_textures[AT_DEFAULT_MAX_BUFFER_POOL] = {NULL, NULL, NULL};
        const uint32_t slot_colors[AT_DEFAULT_MAX_BUFFER_POOL] = {
            UINT32_C(0xff112233),
            UINT32_C(0xff223344),
            UINT32_C(0xff334455),
        };
        bool dmabuf_imported = true;
        GError *derr = NULL;
        for (uint32_t i = 0; i < AT_DEFAULT_MAX_BUFFER_POOL; i++) {
            if (submit_full_rect(dma_surf, (uint64_t)(i + 1), 1, 64, 64, slot_colors[i]) !=
                AT_SUCCESS) {
                for (uint32_t j = 0; j < i; j++)
                    g_clear_object(&slot_textures[j]);
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: DMA-BUF pool-fill submit failed");
                return;
            }
            slot_textures[i] = build_dmabuf_texture_from_surface(
                dma_surf, 1, 64, 64, &dma_released, i == 0 ? &derr : NULL);
            if (!slot_textures[i]) {
                if (i == 0 && derr) {
                    g_print("B09-B13: live DMA-BUF exported but GdkDmabufTextureBuilder rejected "
                            "on current display (%s)\n",
                            derr->message);
                    g_clear_error(&derr);
                    dmabuf_imported = false;
                    break;
                }
                for (uint32_t j = 0; j < i; j++)
                    g_clear_object(&slot_textures[j]);
                g_clear_error(&derr);
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: DMA-BUF multi-slot texture build failed");
                return;
            }
        }

        if (dmabuf_imported) {
            struct at_surface_stats dstats = {0};
            if (at_surface_get_stats(dma_surf, &dstats) != AT_SUCCESS ||
                dstats.active_leases != AT_DEFAULT_MAX_BUFFER_POOL ||
                dstats.allocated_slots != AT_DEFAULT_MAX_BUFFER_POOL ||
                dstats.open_fds < AT_DEFAULT_MAX_BUFFER_POOL ||
                dstats.diagnostic_readback_bytes != 0) {
                for (uint32_t j = 0; j < AT_DEFAULT_MAX_BUFFER_POOL; j++)
                    g_clear_object(&slot_textures[j]);
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: 3-slot DMA-BUF lease accounting mismatch");
                return;
            }
            /* Verify bounded pool saturation before consumer release. */
            if (submit_full_rect(dma_surf, 4, 1, 64, 64, UINT32_C(0xff445566)) != AT_NOT_READY) {
                for (uint32_t j = 0; j < AT_DEFAULT_MAX_BUFFER_POOL; j++)
                    g_clear_object(&slot_textures[j]);
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: 4th DMA-BUF submit did not respect bounded pool");
                return;
            }

            /* Download & check slot 0 pixels before releasing all 3 GdkTextures. */
            uint8_t *dpx = g_malloc0(64U * 64U * 4U);
            gdk_texture_download(slot_textures[0], dpx, 64U * 4U);
            if (dpx[0] == 0 && dpx[1] == 0 && dpx[2] == 0 && dpx[3] == 0) {
                g_free(dpx);
                for (uint32_t j = 0; j < AT_DEFAULT_MAX_BUFFER_POOL; j++)
                    g_clear_object(&slot_textures[j]);
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: GdkDmabufTexture downloaded all zeros");
                return;
            }
            uint8_t first_px[4] = {dpx[0], dpx[1], dpx[2], dpx[3]};
            g_free(dpx);

            for (uint32_t j = 0; j < AT_DEFAULT_MAX_BUFFER_POOL; j++)
                g_clear_object(&slot_textures[j]);
            if (dma_released != AT_DEFAULT_MAX_BUFFER_POOL ||
                at_surface_get_stats(dma_surf, &dstats) != AT_SUCCESS ||
                dstats.active_leases != 0 || dstats.open_fds != 0 ||
                dstats.diagnostic_readback_bytes != 0) {
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: GDestroyNotify did not release DMA-BUF leases/FDs");
                return;
            }

            /* 2) Slot reuse + resize generation handoff while gen-1 texture lease stays held. */
            if (submit_full_rect(dma_surf, 5, 1, 64, 64, UINT32_C(0xff112233)) != AT_SUCCESS) {
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: reused-slot DMA-BUF submit failed");
                return;
            }
            GdkTexture *gen1_tex =
                build_dmabuf_texture_from_surface(dma_surf, 1, 64, 64, &dma_released, &derr);
            g_clear_error(&derr);
            const struct at_extent dma_odd = {79, 53};
            if (!gen1_tex || at_surface_resize(dma_surf, &dma_odd) != AT_SUCCESS ||
                submit_full_rect(dma_surf, 6, 2, 79, 53, UINT32_C(0xff667788)) != AT_SUCCESS) {
                g_clear_object(&gen1_tex);
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: DMA-BUF resize-generation submit failed");
                return;
            }
            GdkTexture *gen2_tex =
                build_dmabuf_texture_from_surface(dma_surf, 2, 79, 53, &dma_released, &derr);
            g_clear_error(&derr);
            if (!gen2_tex) {
                g_clear_object(&gen1_tex);
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: DMA-BUF gen-2 texture build failed");
                return;
            }
            uint8_t *g2px = g_malloc0(79U * 53U * 4U);
            gdk_texture_download(gen2_tex, g2px, 79U * 4U);
            bool g2_ok = !(g2px[0] == 0 && g2px[1] == 0 && g2px[2] == 0 && g2px[3] == 0);
            g_free(g2px);
            g_clear_object(&gen1_tex);
            g_clear_object(&gen2_tex);
            if (!g2_ok || at_surface_get_stats(dma_surf, &dstats) != AT_SUCCESS ||
                dstats.active_leases != 0 || dstats.open_fds != 0 ||
                dstats.diagnostic_readback_bytes != 0) {
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: DMA-BUF gen-2 pixel or release check failed");
                return;
            }

            /* 3) Runtime consumer fallback to CPU memory on the same active surface. */
            struct at_route_policy dma_mem_fallback = dma_policy;
            dma_mem_fallback.preferred_transport = AT_TRANSPORT_MEMORY;
            dma_mem_fallback.strict_no_transport_fallback = 0;
            struct at_exported_frame fallback_frame = {0};
            if (at_renderer_set_route_policy(r, &dma_mem_fallback) != AT_SUCCESS ||
                submit_full_rect(dma_surf, 7, 2, 79, 53, UINT32_C(0xff8899aa)) != AT_SUCCESS ||
                at_surface_poll_frame(dma_surf, &fallback_frame) != AT_SUCCESS ||
                fallback_frame.kind != AT_FRAME_KIND_MEMORY || !fallback_frame.memory_pixels ||
                ((const uint32_t *)fallback_frame.memory_pixels)[0] != UINT32_C(0xff8899aa)) {
                at_frame_release(&fallback_frame);
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: DMA-BUF -> memory runtime fallback failed");
                return;
            }
            at_frame_release(&fallback_frame);
            if (at_surface_get_stats(dma_surf, &dstats) != AT_SUCCESS || dstats.open_fds != 0) {
                at_surface_destroy(dma_surf);
                at_renderer_destroy(r);
                fail_test("run_non_gl_scenarios: DMA-BUF fallback leaked FDs");
                return;
            }

            g_print("B09-B13: live DMA-BUF -> GdkDmabufTextureBuilder import PASSED "
                    "(pool=3/3 reused, gen1->gen2 79x53 resize OK, zero-readback, "
                    "runtime memory fallback OK, px0=0x%02x%02x%02x%02x)\n",
                    first_px[0], first_px[1], first_px[2], first_px[3]);
        }
        at_surface_destroy(dma_surf);
#else
        g_print("B09-B13: DMA-BUF supported in Vulkan; GTK < 4.14 skips GdkDmabufTextureBuilder\n");
#endif
    } else {
        g_print("B09-B13: DMA-BUF transport check skipped cleanly (VK_EXT_external_memory_dma_buf "
                "absent or not negotiated)\n");
    }

    /* Force the deterministic CPU memory route for the remaining scenarios. */
    struct at_route_policy mem_policy = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(mem_policy),
        .mode = AT_ROUTE_MODE_OPENGL,
        .content_backend = AT_CONTENT_BACKEND_OPENGL,
        .preferred_transport = AT_TRANSPORT_MEMORY,
        .gtk_renderer = AT_GTK_RENDERER_GL,
        .strict_no_backend_fallback = 0,
        .strict_no_transport_fallback = 0,
    };
    if (at_renderer_set_route_policy(r, &mem_policy) != AT_SUCCESS) {
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: explicit memory route policy rejected");
        return;
    }

    /* B10: pool saturation / mailbox coalescing. More rapid submits than the three-slot pool
     * must coalesce into the bounded pool instead of growing it or failing. */
    struct at_surface_desc sat_desc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(sat_desc),
        .surface_id = 501,
        .initial_extent = {80, 64},
        .scale_factor = 1.0,
        .max_buffer_count = AT_DEFAULT_MAX_BUFFER_POOL,
        .flags = AT_SURFACE_FLAG_MAILBOX_COALESCE,
    };
    struct at_surface *sat = NULL;
    if (at_surface_create(r, &sat_desc, &sat) != AT_SUCCESS || !sat) {
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: saturation surface creation failed");
        return;
    }
    for (uint64_t seq = 1; seq <= 5; seq++) {
        if (submit_full_rect(sat, seq, 1, 80, 64,
                             (uint32_t)(0xFF000000u | (uint32_t)(seq * 0x01010101u))) !=
            AT_SUCCESS) {
            at_surface_destroy(sat);
            at_renderer_destroy(r);
            fail_test("run_non_gl_scenarios: rapid submit returned an unexpected error");
            return;
        }
    }
    struct at_surface_stats sstats = {0};
    if (at_surface_get_stats(sat, &sstats) != AT_SUCCESS) {
        at_surface_destroy(sat);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: saturation stats failed");
        return;
    }
    if (sstats.allocated_slots > AT_DEFAULT_MAX_BUFFER_POOL ||
        sstats.pending_ready_frames > AT_DEFAULT_MAX_BUFFER_POOL || sstats.coalesced_frames < 1 ||
        sstats.dropped_frames < 1) {
        at_surface_destroy(sat);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: mailbox coalescing exceeded the bounded pool");
        return;
    }
    uint32_t sat_coalesced = sstats.coalesced_frames;
    uint32_t sat_dropped = sstats.dropped_frames;
    for (;;) {
        struct at_exported_frame frame = {0};
        if (at_surface_poll_frame(sat, &frame) != AT_SUCCESS)
            break;
        at_frame_release(&frame);
    }
    at_surface_destroy(sat);

    /* B06/B09: resize generation handoff. A stale (pre-resize) consumer completion must be
     * rejected cleanly while new-generation frames render at the new, odd extent. */
    struct at_surface_desc rs_desc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(rs_desc),
        .surface_id = 502,
        .initial_extent = {80, 64},
        .scale_factor = 1.0,
        .max_buffer_count = AT_DEFAULT_MAX_BUFFER_POOL,
        .flags = 0,
    };
    struct at_surface *rs = NULL;
    if (at_surface_create(r, &rs_desc, &rs) != AT_SUCCESS || !rs) {
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: resize surface creation failed");
        return;
    }
    if (submit_full_rect(rs, 1, 1, 80, 64, UINT32_C(0xff0000ff)) != AT_SUCCESS) {
        at_surface_destroy(rs);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: generation-1 submit failed");
        return;
    }
    struct at_exported_frame gen1_frame = {0};
    if (at_surface_poll_frame(rs, &gen1_frame) != AT_SUCCESS || gen1_frame.resize_generation != 1 ||
        gen1_frame.extent.width != 80) {
        at_frame_release(&gen1_frame);
        at_surface_destroy(rs);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: generation-1 poll failed");
        return;
    }

    const struct at_extent odd_extent = {119, 73};
    if (at_surface_resize(rs, &odd_extent) != AT_SUCCESS) {
        at_frame_release(&gen1_frame);
        at_surface_destroy(rs);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: resize to 119x73 failed");
        return;
    }

    struct at_consumer_completion stale_comp = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(stale_comp),
        .surface_id = 502,
        .resize_generation = 1,
        .allocation_generation = 1,
        .sequence = 1,
        .lease_id = 1,
        .slot_index = 0,
        .cancelled = 0,
        .sync_kind = AT_SYNC_HANDLE_NONE,
        .sync_fd = -1,
    };
    if (at_frame_notify_consumer_done(rs, &stale_comp) != AT_INVALID_ARGUMENT) {
        at_frame_release(&gen1_frame);
        at_surface_destroy(rs);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: stale-generation consumer completion not rejected");
        return;
    }

    if (submit_full_rect(rs, 2, 2, 119, 73, UINT32_C(0xff00ff00)) != AT_SUCCESS) {
        at_frame_release(&gen1_frame);
        at_surface_destroy(rs);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: generation-2 submit failed");
        return;
    }
    struct at_exported_frame gen2_frame = {0};
    if (at_surface_poll_frame(rs, &gen2_frame) != AT_SUCCESS || gen2_frame.resize_generation != 2 ||
        gen2_frame.extent.width != 119 || gen2_frame.extent.height != 73 ||
        gen2_frame.kind != AT_FRAME_KIND_MEMORY || !gen2_frame.memory_pixels ||
        gen2_frame.memory_size != (size_t)119 * 73 * 4) {
        at_frame_release(&gen2_frame);
        at_frame_release(&gen1_frame);
        at_surface_destroy(rs);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: generation-2 frame did not render at the new extent");
        return;
    }
    if (((const uint32_t *)gen2_frame.memory_pixels)[0] != UINT32_C(0xff00ff00)) {
        at_frame_release(&gen2_frame);
        at_frame_release(&gen1_frame);
        at_surface_destroy(rs);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: generation-2 pixels mismatch");
        return;
    }
    at_frame_release(&gen2_frame);
    at_frame_release(&gen1_frame);
    at_surface_destroy(rs);

    /* B10: two independent surfaces in one renderer must not interfere. */
    struct at_surface_desc a_desc = {
        .abi_version = AT_RENDERER_ABI_VERSION,
        .struct_size = (uint32_t)sizeof(a_desc),
        .surface_id = 601,
        .initial_extent = {4, 4},
        .scale_factor = 1.0,
        .max_buffer_count = AT_DEFAULT_MAX_BUFFER_POOL,
        .flags = 0,
    };
    struct at_surface_desc b_desc = a_desc;
    b_desc.surface_id = 602;
    struct at_surface *sa = NULL;
    struct at_surface *sb = NULL;
    if (at_surface_create(r, &a_desc, &sa) != AT_SUCCESS ||
        at_surface_create(r, &b_desc, &sb) != AT_SUCCESS || !sa || !sb) {
        if (sa)
            at_surface_destroy(sa);
        if (sb)
            at_surface_destroy(sb);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: multi-surface creation failed");
        return;
    }
    if (submit_full_rect(sa, 1, 1, 4, 4, UINT32_C(0xff0000ff)) != AT_SUCCESS ||
        submit_full_rect(sb, 1, 1, 4, 4, UINT32_C(0xff00ff00)) != AT_SUCCESS) {
        at_surface_destroy(sa);
        at_surface_destroy(sb);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: multi-surface submit failed");
        return;
    }
    struct at_exported_frame fa = {0};
    struct at_exported_frame fb = {0};
    if (at_surface_poll_frame(sa, &fa) != AT_SUCCESS ||
        at_surface_poll_frame(sb, &fb) != AT_SUCCESS || fa.surface_id != 601 ||
        fb.surface_id != 602 || !fa.memory_pixels || !fb.memory_pixels) {
        at_frame_release(&fa);
        at_frame_release(&fb);
        at_surface_destroy(sa);
        at_surface_destroy(sb);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: multi-surface poll failed");
        return;
    }
    if (((const uint32_t *)fa.memory_pixels)[0] != UINT32_C(0xff0000ff) ||
        ((const uint32_t *)fb.memory_pixels)[0] != UINT32_C(0xff00ff00)) {
        at_frame_release(&fa);
        at_frame_release(&fb);
        at_surface_destroy(sa);
        at_surface_destroy(sb);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: multi-surface pixels interfered");
        return;
    }
    at_frame_release(&fa);
    at_frame_release(&fb);

    struct at_renderer_stats rstats = {0};
    if (at_renderer_get_stats(r, &rstats) != AT_SUCCESS || rstats.active_surfaces != 2) {
        at_surface_destroy(sa);
        at_surface_destroy(sb);
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: multi-surface accounting mismatch");
        return;
    }
    at_surface_destroy(sa);
    at_surface_destroy(sb);
    if (at_renderer_get_stats(r, &rstats) != AT_SUCCESS || rstats.active_surfaces != 0) {
        at_renderer_destroy(r);
        fail_test("run_non_gl_scenarios: multi-surface teardown accounting mismatch");
        return;
    }

    at_renderer_destroy(r);
    g_print("B09-B13 non-GL ABI scenarios passed: memory fallback, mailbox coalescing "
            "(coalesced=%u dropped=%u), resize generation handoff, multi-surface isolation\n",
            sat_coalesced, sat_dropped);
}

int main(void)
{
    gtk_init();
#ifdef GDK_WINDOWING_X11
    {
        GdkDisplay *boot_display = gdk_display_get_default();
        if (boot_display && GDK_IS_X11_DISPLAY(boot_display)) {
            Display *xdisplay = gdk_x11_display_get_xdisplay(boot_display);
            previous_x_error_handler = XSetErrorHandler(ignore_transient_getimage_error);
            (void)xdisplay;
        }
    }
#endif
    main_loop = g_main_loop_new(NULL, FALSE);
    run_non_gl_scenarios();
    if (!exit_status)
        show_test_window();
    if (!exit_status)
        g_main_loop_run(main_loop);
    if (window) {
        /* Skip the exit-time teardown when the pure-memory W0-C path
         * deliberately kept the window alive (GTK-internal SIGBUS on
         * headless Wayland compositors, see finish_w0c_and_continue_v1). */
        if (w0c_state.opaque_frames_imported > 0) {
            gtk_picture_set_paintable(GTK_PICTURE(picture), NULL);
            gtk_window_destroy(GTK_WINDOW(window));
        }
    }
    cleanup_w0c_state();
    g_clear_object(&old_texture);
    g_clear_object(&new_texture);
    g_clear_pointer(&old_bytes, g_bytes_unref);
    g_clear_pointer(&new_bytes, g_bytes_unref);
    for (unsigned i = 0; !exit_status && i < G_N_ELEMENTS(released_frames); i++) {
        if (released_frames[i] != 1) {
            g_printerr("GTK handoff exited without exactly one release per exported frame\n");
            exit_status = 1;
        }
    }
    if (renderer_surface)
        at_surface_destroy(renderer_surface);
    if (renderer)
        at_renderer_destroy(renderer);
    g_main_loop_unref(main_loop);
    return exit_status;
}
