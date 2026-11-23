/* SPDX-License-Identifier: LicenseRef-SRSL-1.1 */
#ifndef ARXANT_RENDERER_H
#define ARXANT_RENDERER_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define AT_RENDERER_ABI_VERSION             1U
#define AT_RENDERER_REQUIRE_VULKAN          1U
#define AT_RENDERER_FLAG_ENABLE_OPAQUE_FD_GL (1U << 1)
#define AT_RENDERER_FLAG_NO_BACKEND_FALLBACK (1U << 2)
#define AT_RENDERER_FLAG_NO_TRANSPORT_FALLBACK (1U << 3)

#define AT_SURFACE_FLAG_MAILBOX_COALESCE (1U << 0)
#define AT_SURFACE_FLAG_OPAQUE_FD_GL     (1U << 1)

#define AT_DEFAULT_MAX_BUFFER_POOL 3U
#define AT_MAX_FRAME_BYTES         (64U * 1024U * 1024U)
#define AT_QUEUE_FAMILY_EXTERNAL   (~1U)
#define AT_VK_FORMAT_R8G8B8A8_UNORM 37U
#define AT_VK_FORMAT_B8G8R8A8_UNORM 44U
#define AT_VK_IMAGE_LAYOUT_GENERAL  1U
#define AT_GL_RGBA8                 0x8058U
#define AT_GL_BGRA8_EXT             0x93A1U

typedef enum at_result {
    AT_SUCCESS = 0,
    AT_NOT_READY = 1,
    AT_INVALID_ARGUMENT = 2,
    AT_UNSUPPORTED = 3,
    AT_OUT_OF_MEMORY = 4,
    AT_DEVICE_LOST = 5
} at_result;

typedef enum at_frame_kind {
    AT_FRAME_KIND_INVALID = 0,
    AT_FRAME_KIND_DMABUF = 1,
    AT_FRAME_KIND_MEMORY = 2,
    AT_FRAME_KIND_OPAQUE_FD_GL = 3
} at_frame_kind;

typedef enum at_route_mode {
    AT_ROUTE_MODE_AUTO = 0,
    AT_ROUTE_MODE_VULKAN = 1,
    AT_ROUTE_MODE_OPENGL = 2
} at_route_mode;

typedef enum at_content_backend {
    AT_CONTENT_BACKEND_AUTO = 0,
    AT_CONTENT_BACKEND_VULKAN = 1,
    AT_CONTENT_BACKEND_OPENGL = 2
} at_content_backend;

typedef enum at_transport_kind {
    AT_TRANSPORT_AUTO = 0,
    AT_TRANSPORT_DMABUF = 1,
    AT_TRANSPORT_OPAQUE_FD_GL = 2,
    AT_TRANSPORT_MEMORY = 3
} at_transport_kind;

typedef enum at_gtk_renderer_kind {
    AT_GTK_RENDERER_AUTO = 0,
    AT_GTK_RENDERER_NGL = 1,
    AT_GTK_RENDERER_GL = 2,
    AT_GTK_RENDERER_VULKAN = 3,
    AT_GTK_RENDERER_CAIRO = 4
} at_gtk_renderer_kind;

typedef enum at_capability_reject_reason {
    AT_CAP_REJECT_NONE = 0,
    AT_CAP_REJECT_INVALID_ARGUMENT = 1,
    AT_CAP_REJECT_VULKAN_UNAVAILABLE = 2,
    AT_CAP_REJECT_MISSING_EXTENSION = 3,
    AT_CAP_REJECT_MISSING_ENTRYPOINT = 4,
    AT_CAP_REJECT_UUID_MISMATCH = 5,
    AT_CAP_REJECT_UNVERIFIABLE_IDENTITY = 6,
    AT_CAP_REJECT_UNSUPPORTED_FORMAT_USAGE = 7,
    AT_CAP_REJECT_UNSUPPORTED_TILING = 8,
    AT_CAP_REJECT_DEDICATED_CONSTRAINT = 9,
    AT_CAP_REJECT_SEMAPHORE_UNSUPPORTED = 10,
    AT_CAP_REJECT_GL_EXTENSION_MISSING = 11,
    AT_CAP_REJECT_DEVICE_LOST = 12,
    AT_CAP_REJECT_POLICY_DISALLOWED = 13,
    AT_CAP_REJECT_QUARANTINE_HALTED = 14
} at_capability_reject_reason;

typedef enum at_sync_handle_kind {
    AT_SYNC_HANDLE_NONE = 0,
    AT_SYNC_HANDLE_OPAQUE_BINARY_SEMAPHORE_FD = 1,
    AT_SYNC_HANDLE_SYNC_FILE_FD = 2
} at_sync_handle_kind;

typedef enum at_image_tiling {
    AT_IMAGE_TILING_OPTIMAL = 0,
    AT_IMAGE_TILING_LINEAR = 1
} at_image_tiling;

typedef enum at_slot_state {
    AT_SLOT_STATE_FREE = 0,
    AT_SLOT_STATE_VK_RECORDING = 1,
    AT_SLOT_STATE_VK_SUBMITTED = 2,
    AT_SLOT_STATE_PRODUCER_READY = 3,
    AT_SLOT_STATE_EXPORTED = 4,
    AT_SLOT_STATE_GL_WAIT_QUEUED = 5,
    AT_SLOT_STATE_GDK_LEASED = 6,
    AT_SLOT_STATE_CONSUMER_RETIRING = 7,
    AT_SLOT_STATE_VK_REACQUIRED = 8,
    AT_SLOT_STATE_QUARANTINED = 9
} at_slot_state;

typedef enum at_pixel_format {
    AT_PIXEL_FORMAT_UNKNOWN = 0,
    AT_PIXEL_FORMAT_BGRA8 = 1,
    AT_PIXEL_FORMAT_RGBA8 = 2
} at_pixel_format;

typedef enum at_alpha_mode {
    AT_ALPHA_UNKNOWN = 0,
    AT_ALPHA_PREMULTIPLIED = 1,
    AT_ALPHA_OPAQUE = 2
} at_alpha_mode;

typedef enum at_orientation {
    AT_ORIENTATION_TOP_LEFT = 1,
    AT_ORIENTATION_BOTTOM_LEFT = 2
} at_orientation;

typedef enum at_color_space { AT_COLOR_SPACE_SRGB = 1, AT_COLOR_SPACE_LINEAR = 2 } at_color_space;

typedef enum at_glyph_format {
    AT_GLYPH_FORMAT_MONOCHROME_MASK = 1,
    AT_GLYPH_FORMAT_COLOR_RGBA8 = 2
} at_glyph_format;

typedef uint64_t at_resource_id;

typedef struct at_renderer at_renderer;
typedef struct at_surface at_surface;

struct at_extent {
    uint32_t width;
    uint32_t height;
};

struct at_rect {
    int32_t x;
    int32_t y;
    uint32_t width;
    uint32_t height;
};

struct at_renderer_desc {
    uint32_t abi_version;
    uint32_t struct_size;
    uint32_t flags;
    uint32_t _reserved;
    const char *preferred_device;
};

struct at_surface_desc {
    uint32_t abi_version;
    uint32_t struct_size;
    uint64_t surface_id;
    struct at_extent initial_extent;
    double scale_factor;
    uint32_t max_buffer_count;
    uint32_t flags;
};

struct at_glyph_upload {
    uint32_t glyph_index;
    uint32_t width;
    uint32_t height;
    int32_t bearing_x;
    int32_t bearing_y;
    uint32_t format;
    uint32_t _reserved;
    const uint8_t *data;
    size_t data_len;
};

struct at_glyph_batch {
    uint32_t abi_version;
    uint32_t struct_size;
    at_resource_id font_id;
    uint32_t glyph_count;
    uint32_t _reserved;
    const struct at_glyph_upload *glyphs;
};

struct at_image_upload {
    uint32_t abi_version;
    uint32_t struct_size;
    at_resource_id image_id;
    uint32_t revision;
    uint32_t width;
    uint32_t height;
    uint32_t stride;
    uint32_t format;
    uint32_t _reserved;
    const uint8_t *data;
    size_t data_len;
};

/* Color packing: native-endian RGBA byte order (byte[0]=R, byte[1]=G, byte[2]=B, byte[3]=A),
 * equivalent to uint8_t rgba[4] cast to uint32_t on the host (e.g. 0xFF0000FFu is opaque red).
 *
 * Glyph formats:
 * - AT_GLYPH_FORMAT_MONOCHROME_MASK (1): 1 byte/pixel coverage mask (data_len == width * height),
 *   tinted by text_run.color_rgba and premultiplied-alpha composited at (run.x, run.y).
 * - AT_GLYPH_FORMAT_COLOR_RGBA8 (2): 4 bytes/pixel premultiplied RGBA8 (data_len == width * height * 4),
 *   composited at (run.x, run.y) (producers converting BGRA8 atlases swizzle to RGBA8 on upload).
 *
 * Upload limits: image stride * height must be <= 64 MiB; glyph batches must fit
 * 64 MiB total including glyph payloads and per-glyph staging entries. Oversized
 * inputs return AT_INVALID_ARGUMENT without replacing existing resources; staging
 * allocation failures return AT_OUT_OF_MEMORY. These are per-call limits, not a
 * cumulative resource-store quota. Source pointers must reference valid memory.
 *
 * Image formats & layers (at_image_upload.format uses enum at_pixel_format):
 * - AT_PIXEL_FORMAT_BGRA8 (1) / AT_PIXEL_FORMAT_RGBA8 (2), premultiplied alpha.
 * - at_image_run.layer draw order in at_surface_submit:
 *   1) full-surface bg_rect clear, 2) image_runs layer==0 (below_bg),
 *   3) non-full-surface bg_rects, 4) image_runs layer==1 (below_text),
 *   5) text_runs at top-left destination (x, y), 6) image_runs layer>=2 (above_text/overlay).
 */
struct at_bg_rect {
    struct at_rect rect;
    uint32_t color_rgba;
};

struct at_text_run {
    at_resource_id font_id;
    uint32_t glyph_index;
    int32_t x; /* top-left destination pixel x (cell origin + bearing_x) */
    int32_t y; /* top-left destination pixel y (cell origin + cell_height - bearing_y) */
    uint32_t color_rgba;
    uint32_t _reserved;
};

struct at_image_run {
    at_resource_id image_id;
    struct at_rect src_rect;
    struct at_rect dst_rect;
    uint32_t layer;
    uint32_t _reserved;
};

/* Each input array is limited to 1 MiB of metadata (65,536 damage rects).
 * Larger counts return AT_INVALID_ARGUMENT before the array is read. */
struct at_draw_batch {
    uint32_t abi_version;
    uint32_t struct_size;
    uint64_t sequence;
    uint64_t resize_generation;
    struct at_rect clip_rect;
    uint32_t bg_rect_count;
    const struct at_bg_rect *bg_rects;
    uint32_t text_run_count;
    const struct at_text_run *text_runs;
    uint32_t image_run_count;
    const struct at_image_run *image_runs;
    uint32_t damage_count;
    const struct at_rect *damage_rects;
};

struct at_dmabuf_plane {
    int fd;
    uint32_t offset;
    uint32_t stride;
    uint32_t _reserved;
};

struct at_route_policy {
    uint32_t abi_version;
    uint32_t struct_size;
    uint32_t mode;
    uint32_t content_backend;
    uint32_t preferred_transport;
    uint32_t gtk_renderer;
    uint32_t strict_no_backend_fallback;
    uint32_t strict_no_transport_fallback;
};

struct at_gl_context_probe {
    uint32_t abi_version;
    uint32_t struct_size;
    uint32_t gl_api_major;
    uint32_t gl_api_minor;
    uint32_t has_gl_ext_memory_object_fd;
    uint32_t has_gl_ext_semaphore_fd;
    uint64_t context_generation;
    uint64_t share_group_generation;
    uint32_t num_device_uuids;
    uint32_t _reserved;
    uint8_t device_uuids[4][16];
};

struct at_renderer_capabilities {
    uint32_t abi_version;
    uint32_t struct_size;
    uint32_t vulkan_available;
    uint32_t opaque_fd_gl_supported;
    uint32_t dmabuf_supported;
    uint32_t memory_fallback_supported;
    uint32_t has_ext_memory_fd;
    uint32_t has_ext_semaphore_fd;
    uint32_t has_get_physical_device_properties2;
    uint32_t has_dedicated_allocation;
    uint32_t has_bidirectional_binary_semaphore;
    uint32_t requires_dedicated_allocation;
    uint32_t format_supported;
    uint32_t gl_internal_format;
    uint32_t image_tiling;
    uint32_t image_usage_flags;
    uint32_t reject_reason;
    uint32_t selected_content_backend;
    uint32_t selected_transport;
    uint32_t selected_gtk_renderer;
    uint32_t gl_uuid_matched;
    uint32_t max_surface_slots;
    uint32_t max_open_fds;
    uint32_t max_quarantined_batches;
    uint64_t device_local_budget_bytes;
    uint64_t host_staging_budget_bytes;
    uint8_t vulkan_device_uuid[16];
    char reject_detail[128];
};

/* Versioned opaque-FD + GL interop frame descriptor (AT_FRAME_KIND_OPAQUE_FD_GL).
 * Exported FDs (>= 0) remain valid until transferred to GL import (caller sets field
 * to -1 after GL takes ownership) or until at_opaque_fd_frame_release closes them. */
struct at_opaque_fd_gl_desc {
    uint32_t abi_version;
    uint32_t struct_size;
    uint64_t surface_id;
    uint64_t sequence;
    uint64_t resize_generation;
    uint64_t allocation_generation;
    uint64_t import_generation;
    uint64_t lease_id;
    struct at_extent extent;
    double scale_factor;
    uint32_t kind;
    uint32_t slot_index;
    uint32_t pixel_format;
    uint32_t vulkan_format;
    uint32_t gl_internal_format;
    uint32_t tiling;
    uint32_t samples;
    uint32_t mip_levels;
    uint32_t alpha_mode;
    uint32_t color_space;
    uint32_t orientation;
    uint32_t dedicated_allocation;
    uint8_t device_uuid[16];
    uint64_t allocation_size;
    uint64_t binding_offset;
    int memory_fd;
    uint32_t producer_sync_kind;
    int producer_sync_fd;
    uint32_t consumer_sync_kind;
    int consumer_sync_fd;
    uint32_t released_layout;
    uint32_t src_queue_family_index;
    uint32_t dst_queue_family_index;
    uint32_t damage_count;
    uint32_t _reserved;
    const struct at_rect *damage_rects;
    void *user_data;
    void (*release)(void *user_data);
    void *_internal_handle;
};

/* Reverse consumer-completion signal. If sync_fd >= 0, the renderer validates and
 * duplicates the FD on success; the caller retains ownership of its input sync_fd. */
struct at_consumer_completion {
    uint32_t abi_version;
    uint32_t struct_size;
    uint64_t surface_id;
    uint64_t resize_generation;
    uint64_t allocation_generation;
    uint64_t sequence;
    uint64_t lease_id;
    uint32_t slot_index;
    uint32_t cancelled;
    uint32_t sync_kind;
    int sync_fd;
};

struct at_surface_stats {
    uint32_t abi_version;
    uint32_t struct_size;
    uint64_t surface_id;
    uint64_t resize_generation;
    uint64_t sequence_counter;
    uint32_t allocated_slots;
    uint32_t active_leases;
    uint32_t pending_ready_frames;
    uint32_t coalesced_frames;
    uint32_t dropped_frames;
    uint32_t quarantined_slots;
    uint32_t slot_states[4];
    uint32_t open_fds;
    uint32_t full_redraw_fallbacks;
    uint64_t host_bytes_allocated;
    uint64_t device_bytes_allocated;
    uint64_t old_generation_bytes_retained;
    uint64_t diagnostic_readback_bytes;
    uint64_t gpu_copy_bytes;
};

struct at_renderer_stats {
    uint32_t abi_version;
    uint32_t struct_size;
    uint32_t active_surfaces;
    uint32_t open_fds;
    uint32_t quarantined_batches;
    uint32_t device_lost;
    uint32_t accelerated_halted;
    uint32_t _reserved;
    uint64_t host_bytes_allocated;
    uint64_t device_bytes_allocated;
    uint64_t quarantined_bytes;
    uint64_t original_upload_bytes;
    uint64_t diagnostic_readback_bytes;
    uint64_t gpu_copy_bytes;
    uint64_t retired_batches;
};

/* An exported frame is a one-owner lease. Pixel/damage pointers stay valid until
 * at_frame_release is called exactly once; release is safe from the consumer thread. */
struct at_exported_frame {
    uint32_t abi_version;
    uint32_t struct_size;
    uint64_t surface_id;
    uint64_t sequence;
    uint64_t resize_generation;
    struct at_extent extent;
    double scale_factor;
    uint32_t kind;
    uint32_t format;
    uint32_t alpha_mode;
    uint32_t orientation;
    uint32_t color_space;
    uint32_t fourcc;
    uint64_t modifier;
    uint32_t num_planes;
    struct at_dmabuf_plane planes[4];
    const void *memory_pixels;
    uint32_t memory_stride;
    size_t memory_size;
    void *user_data;
    void (*release)(void *user_data);
    uint32_t damage_count;
    const struct at_rect *damage_rects;
    void *_internal_handle;
};

/* Renderer and surface handles are bound to their creating thread. All handle calls,
 * including resource uploads, retirement, and destruction, must run on that thread.
 * Wrong-thread at_result calls return AT_INVALID_ARGUMENT without changing the handle;
 * wrong-thread void destroy calls do nothing (retry on the owner thread).
 * at_frame_release is the exception: a leased frame may be released on a consumer thread.
 * Callers must serialize handle use and destruction and keep handles alive during calls;
 * thread checks do not protect against concurrent destruction or dangling pointers. */
uint32_t at_renderer_abi_version(void);

const char *at_result_string(at_result result);

at_result at_renderer_create(const struct at_renderer_desc *desc,
                             struct at_renderer **out_renderer);

at_result at_renderer_set_route_policy(struct at_renderer *renderer,
                                       const struct at_route_policy *policy);

at_result at_renderer_get_route_policy(struct at_renderer *renderer,
                                       struct at_route_policy *out_policy);

at_result at_renderer_query_capabilities(struct at_renderer *renderer,
                                         const struct at_gl_context_probe *gl_probe,
                                         struct at_renderer_capabilities *out_caps);

at_result at_surface_create(struct at_renderer *renderer, const struct at_surface_desc *desc,
                            struct at_surface **out_surface);

at_result at_surface_resize(struct at_surface *surface, const struct at_extent *extent);

at_result at_renderer_upload_glyphs(struct at_renderer *renderer,
                                    const struct at_glyph_batch *batch);

at_result at_renderer_upload_image(struct at_renderer *renderer,
                                   const struct at_image_upload *upload);

at_result at_renderer_retire_resource(struct at_renderer *renderer, at_resource_id resource_id);

at_result at_surface_submit(struct at_surface *surface, const struct at_draw_batch *batch);

at_result at_surface_poll_frame(struct at_surface *surface, struct at_exported_frame *out_frame);

at_result at_surface_poll_opaque_fd_frame(struct at_surface *surface,
                                          struct at_opaque_fd_gl_desc *out_frame);

void at_frame_release(struct at_exported_frame *frame);

void at_opaque_fd_frame_release(struct at_opaque_fd_gl_desc *frame);

at_result at_frame_notify_consumer_done(struct at_surface *surface,
                                        const struct at_consumer_completion *completion);

/* Thread-safe reverse completion signal bound to a live opaque-FD frame lease.
 * Safe to invoke from the consumer/GTK thread before at_opaque_fd_frame_release. */
at_result at_opaque_fd_frame_notify_consumer_done(struct at_opaque_fd_gl_desc *frame,
                                                  const struct at_consumer_completion *completion);

at_result at_opaque_fd_gl_desc_validate(const struct at_opaque_fd_gl_desc *desc);

at_result at_surface_get_stats(struct at_surface *surface, struct at_surface_stats *out_stats);

at_result at_renderer_get_stats(struct at_renderer *renderer, struct at_renderer_stats *out_stats);

void at_surface_destroy(struct at_surface *surface);

void at_renderer_destroy(struct at_renderer *renderer);

#ifdef __cplusplus
}
#endif

#endif /* ARXANT_RENDERER_H */
