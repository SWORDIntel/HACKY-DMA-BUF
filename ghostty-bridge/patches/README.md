# Ghostty downstream ARXANT renderer backend

This directory documents the Ghostty-side `arxant` renderer producer adapter
that exports Ghostty's prepared terminal state (shaped glyphs, font atlases,
background rects, Kitty images, and overlays) to the ARXANT offscreen renderer
C ABI (`desktop/renderer/include/arxant_renderer.h`, Zig bindings
`desktop/renderer/arxant_renderer.zig`).

## Modified Ghostty files

- `desktop/vendor/ghostty/src/renderer/backend.zig`
  - Added `.arxant` to `Backend`.
- `desktop/vendor/ghostty/src/renderer.zig`
  - Added `pub const Arxant = @import("renderer/Arxant.zig");` and `.arxant => Arxant` in `GraphicsAPI`.
- `desktop/vendor/ghostty/src/renderer/generic.zig`
  - Updated `FrameState.resize` to call `target.resize(width, height)` when `Target` declares `resize` (so `at_surface_resize` preserves surface identity and `resize_generation`).
  - Added a `comptime @hasDecl(GraphicsAPI, "submitFrame")` path in `drawFrameLocked` that translates prepared `cells`, `font_grid` atlases, `images`, and `uniforms` into ARXANT glyph/image uploads and `at_surface_submit`, then completes the frame via `beginFrameWithSubmitted` / `Frame.complete` (`present` -> `at_surface_poll_frame` -> `ExportedFrame`).

## Added Ghostty files

- `desktop/vendor/ghostty/src/renderer/Arxant.zig`
  - Implements `GraphicsAPI` (`custom_shader_target = .glsl`, `custom_shader_y_is_down = true`, `swap_chain_count = 3`).
  - Exports an `ExportedFrame` union of `.dmabuf`, `.memory` and
    `.opaque_fd_gl`; the opaque variant wraps `at_surface_poll_opaque_fd_frame`,
    validates the descriptor, keeps the borrowed damage rects, and signals
    `at_opaque_fd_frame_notify_consumer_done` before `at_opaque_fd_frame_release`.
  - `present` honors `presentation_health`: on `.unhealthy` it downgrades the
    device to CPU memory transport (`downgradeToMemory`) so the next present
    stops polling opaque-FD frames instead of repeatedly failing GPU imports.
  - Owns the `at_surface` lifecycle (`at_surface_create` / `at_surface_destroy`), tracks `font_grid` and atlas modifications, extracts new glyph sub-rects (`font_id = 1` monochrome mask for grayscale atlas, `font_id = 2` swizzled BGRA->RGBA8 for color atlas), uploads/retires Kitty and overlay images (`at_renderer_upload_image`, `at_renderer_retire_resource`), emits `at_bg_rect`, `at_text_run` (with cursor color override), and layered `at_image_run` (`below_bg=0`, `below_text=1`, `above_text=2`, `overlay=3`) to `at_surface_submit`, and polls `at_surface_poll_frame` into `ExportedFrame` (`.dmabuf` or `.memory` with `at_frame_release` on `Memory.deinit`).
- `desktop/vendor/ghostty/src/renderer/arxant/Device.zig`
  - Negotiates the renderer route: `at_renderer_set_route_policy`, a verified
    `at_renderer_get_route_policy` readback, and `at_renderer_query_capabilities`
    against the live GL context probe, then derives the renderer/surface flags
    (`AT_SURFACE_FLAG_OPAQUE_FD_GL`, strict no-fallback flags) and the selected
    transport. `ARXANT_TERMINAL_RENDERER` (`auto|vulkan|opengl`) selects the
    startup route and `ARXANT_TERMINAL_RENDERER_STRICT` refuses substitution.
    `downgradeToMemory` re-pins the route policy to `.memory` transport after
    unhealthy presentation so `present` stops exporting opaque-FD frames.
    Also provides monotonic `surface_id` / `glyph_index` allocation across
    surfaces sharing a `Device`.
- `desktop/vendor/ghostty/src/renderer/arxant/Target.zig`
  - Wraps `*arxant.Surface` with `init` (`at_surface_create`), `fromSurface`, `resize` (`at_surface_resize`), and `deinit` (`at_surface_destroy` when owned).
- `desktop/vendor/ghostty/src/renderer/arxant/Frame.zig`
  - Implements `Frame.begin`, `renderPass`, and `complete` (polling/pushing `ExportedFrame` on `present`, notifying `.redraw`, and calling `frameCompleted`).
- `desktop/vendor/ghostty/src/renderer/arxant/shaders.zig`
  - Exports `Uniforms`, `CellText`, `CellBg`, `Image`, `BgImage`, and `Shaders` matching `generic.zig` and `cell.zig` without OpenGL dependencies.
- `desktop/vendor/ghostty/src/renderer/arxant/Texture.zig`
  - Texture wrapper that premultiplies and stages image pixel payloads for `at_renderer_upload_image` when `is_image` is set, and acts as a lightweight stub for atlas/custom-shader textures.
- `desktop/vendor/ghostty/src/renderer/arxant/buffer.zig`
- `desktop/vendor/ghostty/src/renderer/arxant/Sampler.zig`
- `desktop/vendor/ghostty/src/renderer/arxant/Pipeline.zig`
- `desktop/vendor/ghostty/src/renderer/arxant/RenderPass.zig`
  - Minimal `Buffer`, `Sampler`, `Pipeline`, and `RenderPass` stubs required by `GenericRenderer(Arxant)`.

- `desktop/vendor/ghostty/src/apprt/gtk/class/render_surface.zig`
  - Imports opaque-FD GL frames into a `GdkTexture`: `GL_EXT_memory_object_fd`
    import, producer binary-semaphore wait, `glFenceSync` handed to
    `GdkGLTextureBuilder`, one consumer completion, then lease release. A missing
    GDK GL context or missing GL extension reports unhealthy presentation so the
    renderer falls back to CPU frames; the existing DMA-BUF and memory paths are
    unchanged.
  - Imports a producer-exported `consumer_sync_fd` binary semaphore and signals
    it (`glSignalSemaphoreEXT` + `glFlush`) before deleting the imported texture,
    and clears the GDK GL context on every exit path.
  - `fillGlProbe` describes the live GL context so the renderer can decide
    whether zero-copy is verifiable before it fixes the surface transport.
- `desktop/vendor/ghostty/src/apprt/gtk/arxant_host.zig` (patch 2)
  - GTK-owned terminal host: random instance/generation/attached-session
    identity, a private 0700 socket directory under `XDG_RUNTIME_DIR`, pane grant
    table, launch registry, GTK bridge, dispatch server, and the
    `terminal_host_dispatch_ops` callbacks (`hello`, `create_tab`/`create_split`/
    `create_window` with a pending launch receipt and host-generated nonce,
    `focus`/`rename`/`close`, `send_input`, `capture` (bounded `scrollback`
    `1..60000` and `max_bytes` `1..56000`), `set_status`, `query_events`,
    `attach_launch`, `launch_status`, `cancel_active`).
- `desktop/vendor/ghostty/src/apprt/gtk/class/application.zig` (patch 2)
  - Starts the host during GApplication startup, owns it until `deinit`,
    implements the pane hooks by pane id (including `hostCapturePane` under
    `renderer_state.mutex`), and loads `ARXANT_TERMINAL_THEME_DIR`/`<theme>.css`
    ahead of `gtk-custom-css` in `loadCustomCss`.
- `desktop/vendor/ghostty/src/apprt/gtk/class/surface.zig`
  - Reports the GL probe from `renderDeviceOptions` (patch 1) and, in patch 2,
    strips inherited `ARXANT_TERMINAL_*` variables, exports
    `SOCKET`/`INSTANCE`/`GENERATION`/`SESSION`/`PANE`/`TOKEN` plus `LAUNCH_ID`
    and `LAUNCH_NONCE` for launched fork tabs, revokes the grant on dispose,
    records the PTY foreground process group for a pending launch (bounded poll
    plus resize), and fails a pending launch closed from `childExited`.

## Patch composition

- `0001-arxant-renderer.patch` — renderer producer, route negotiation, opaque-FD
  GL export, the GTK GL probe, and the renderer build wiring.
- `0002-arxant-host-control.patch` — GTK host identity, dispatch ops, child
  environment export, launch handshake, and the host archive/`glib-2.0`/
  `jansson`/`pthread`/`epoxy` link wiring.
- `0003-pin-negotiated-transport.patch` — pins the probed route before surface
  creation so the producer does not export frames the consumer did not negotiate.
  This is ARXANT's `0008-pin-negotiated-transport.patch`, unchanged except for its
  filename in the standalone patch order.
- `0004-bound-opengl-dmabuf-retries.patch` — bounds OpenGL-consumer DMA-BUF export
  retries (three per context); repeated failures degrade the context instead of
  retrying forever. ARXANT's `0009-bound-opengl-dmabuf-retries.patch`.
- `0005-restore-gl-context.patch` — saves and restores the previously-current
  GDK GL context around producer/consumer GL work instead of unconditionally
  clearing it (GLX dispatch is context-sensitive). ARXANT's
  `0010-restore-gl-context.patch`.
- `0006-renderer-frame-telemetry.patch` — per-frame produced/input timestamps
  across `Surface`, `Thread`, `generic` and the GTK snapshot path, logging
  `input_to_frame_ms`/`frame_age_ms`. ARXANT's `0019-renderer-frame-telemetry.patch`.
- `0007-dmabuf-error-free-and-early-downgrade.patch` — frees failed
  `DmabufTextureBuilder.build` `GError` values and downgrades to memory before
  `at_surface_submit` when presentation is unhealthy, so no doomed GPU-only frame
  is enqueued. ARXANT's `0021-dmabuf-error-free-and-early-downgrade.patch`.
- `0008-auto-route-requires-zero-copy.patch` — the `.auto` startup probe only
  selects Vulkan when the negotiated transport is zero-copy (`dmabuf` or
  `opaque_fd_gl`); explicit `.vulkan` keeps the plain availability probe. ARXANT's
  `0023-auto-route-requires-zero-copy.patch`.

## Linux staging and acceptance

`scripts/stage_ghostty.py` replays the pinned Ghostty archive and all eight
patches into a fresh private staging directory, verifying the archive
fingerprint, each patch digest, clean application order, and each changed
source's before/after SHA-256; it also enforces the Linux source hygiene rules
(replayed `changed_sources` must not reference Apple, Metal, Objective-C or
Rio-VT modules). `scripts/test_terminal_handoff.sh` builds the renderer crate
and runs the C ABI frame-lease handoff through a real GTK4 window against a
live `WAYLAND_DISPLAY` or `DISPLAY` (see `renderer/tests/gtk_x11_handoff.c`,
including the production DMA-BUF import scenarios B09–B13). The full Ghostty
application build/install remains in the ARXANT repository.
