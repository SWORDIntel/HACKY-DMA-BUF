# D2 renderer mapping: Ghostty frames to a Linux offscreen Vulkan presenter

This is a source mapping and an implementation gate, **not** a runnable D2 implementation or a
performance result. The pinned inputs are `desktop/vendor/ghostty` and `desktop/vendor/rio`; paths
below refer to those materialized trees. Keep Ghostty's terminal engine and GTK frontend as the
single owners of terminal semantics and window presentation. The target is the per-surface renderer
boundary described in `docs/design/ARXANT_TERMINAL_LINUX_SPEC.md:95-127`, not a second Rio terminal.

## Actual producer and consumer boundary

The following source paths are relative to `desktop/vendor/ghostty/`.

- **Terminal-to-renderer preparation:** `src/renderer/generic.zig` `Renderer.updateFrame`
  (1371-1405, 1420-1487) reads terminal state under its lock and builds retained renderer state;
  `Renderer` stores `cells`, `font_grid`, `images` and `uniforms` (172-210). Adapt *after* Ghostty
  has interpreted and shaped the terminal. Do not pass raw VT or reconstitute Rio's cell model.
- **Prepared cells and glyphs:** `src/renderer/cell.zig` `Contents` (34-74) has flat `bg_cells` and
  per-row `fg_rows` including cursor/decorations. `src/renderer/opengl/shaders.zig` `CellText`,
  `CellBg`, `Image` (233-268) specifies GPU-oriented positions, atlas selector/color and image
  geometry; these OpenGL layouts are **not** an established cross-language ABI. Specify an owned
  frame/adapter with sizes, row ordering, alpha/color space and atlas generation. Map Ghostty glyph
  bitmaps/atlas coordinates; do not assume Rio's POD cells match these structs.
- **Draw composition:** `src/renderer/generic.zig` `Renderer.drawFrameLocked` (1868-1909,
  1921-2009) uploads Kitty images, syncs backgrounds/foregrounds and grayscale/color atlases, then
  draws background image/color, Kitty images below backgrounds, cell backgrounds, Kitty images below
  text, text and images above text/overlay. Preserve order, placements/crops, decorations/cursor,
  color/alpha and custom-shader policy in feature tests. No ready-made public `PreparedFrame` ABI
  exists in these sources.
- **Frame lifetime:** `src/renderer/generic.zig` `Renderer.pushFrame`/`takeFrame` (1055-1072)
  replaces unconsumed exported frames and transfers the latest frame to GTK; `frameCompleted`
  (2045-2066) releases an in-flight slot. Define GPU completion, FD and old-frame lifetime across
  render/GTK threads before replacing the backend.
- **GTK consumption:** `src/apprt/gtk/class/render_surface.zig` `snapshot` (149-174, 182-204)
  takes a frame, chooses a texture, scales to device pixels and flips OpenGL Y; `rebuildTexture`
  (305-311) accepts DMA-BUF or CPU memory. Retain GTK compositing; report Vulkan origin and
  fractional scaling correctly instead of presenting to a separate X11 child window.

## Export, import and fallback

- Ghostty OpenGL `src/renderer/opengl/Target.zig` `Target.init` (55-139) allocates an sRGB render
  attachment plus a plain RGBA8 export texture. `Target.exportDmabuf` (148-214) blits into that
  texture with framebuffer-sRGB disabled, creates an EGL image, exports planes and records fourcc,
  modifier and premultiplied alpha. `src/renderer/Dmabuf.zig` `Dmabuf`/`Planes` (13-75) owns up to
  four FDs and carries dimensions, strides and offsets. This is the existing **OpenGL/EGL**
  exporter, not a Vulkan exporter.
- `src/renderer/OpenGL.zig` `OpenGL.present` (273-324) attempts DMA-BUF only when presentation
  health is good; otherwise `Target.readPixelsAlloc` (Target.zig:217-242) supplies tightly packed
  premultiplied RGBA8. The fallback still performs GPU rendering and readback, not CPU
  rasterization.
- GTK `src/apprt/gtk/class/render_surface.zig` `rebuildDmabufTexture` (314-376) fills
  `GdkDmabufTextureBuilder` with fourcc/modifier/premultiplication/plane FDs and leaves FD disposal
  to its asynchronous destroy callback. `snapshot` (157-172) reports import failure as unhealthy
  and asks subsequent presents for CPU memory; `rebuildMemoryTexture` (387-435) gives the data to
  `GdkMemoryTexture`/`GBytes` with a destroy callback. A Vulkan exporter must satisfy this same
  ownership and import contract, including failure and driver/modifier negotiation.

## Why Rio's Vulkan backend cannot be dropped into GTK

Rio `sugarloaf/src/context/vulkan.rs` `VulkanContext::new` (208-258) loads `libvulkan`, builds a
surface from `SugarloafWindow`, selects a graphics-**and-present** queue, enables a device, then
creates a KHR swapchain and sync objects. `create_surface` (1244-1295) accepts Xlib/Xcb/Wayland
window handles; `pick_physical_device` (1298-1342) requires presentation support on that surface.
`create_device` (1364-1385) enables `VK_KHR_swapchain`, Vulkan 1.3 dynamic rendering and sync2;
`create_swapchain` (1391-1469) queries surface formats/capabilities and makes presentation images.
`acquire_frame` (370-439), `present_frame` (443-485) and `resize`/`recreate_swapchain` (320-365)
are coupled to acquire/present and swapchain recreation. `VkShared` (29-84) holds the Vulkan device
alive until dependent GPU objects are destroyed; preserve this lifetime when changing the target.
`sugarloaf/src/sugarloaf.rs` `Sugarloaf` (23-70) likewise owns its context after GPU resource
fields.
None of these functions implements GTK-compatible offscreen DMA-BUF export.

D2 therefore needs an **offscreen Vulkan target**, replacing surface selection, present-capable
queue checks, swapchain image acquire/present and resize with allocated render images, layout
transitions, synchronization and a frame completion/release contract. Export an image through
Vulkan external-memory DMA-BUF support with a GTK-importable fourcc/modifier/plane layout, or
provide a correctly packed, synchronized readback frame when export/import is unavailable. Validate
capabilities per device and GTK display, including multi-GPU cases; do not infer Vulkan 1.3 alone
implies DMA-BUF export. Match Ghostty's premultiplied alpha and color-space expectations and GTK's
Y orientation. Reuse the existing GTK texture builder rather than handing Rio an application
window. Rio's `libsugarloaf/src/lib.rs` (1-16) describes an AppKit/`NSView`-oriented C ABI; its
`Cargo.toml` (16-22) links Sugarloaf, so it is not a ready Linux offscreen ABI.

## Dependency and license gate

- Ghostty's pinned `build.zig.zon:1-7` specifies **Zig 0.17.0 minimum**; `build.zig:14-17`
  enforces it. The GTK build imports `gdk4`, `gtk4`, `adw1`, GLib/GIO/GObject/Graphene and Xlib
  modules and links GTK4/libadwaita-1 (`src/build/SharedDeps.zig:704-756`); the pinned Debian
  recipe installs `libgtk-4-dev`, `libadwaita-1-dev`, `libgtk4-layer-shell-dev` and
  `blueprint-compiler` (`src/build/docker/debian/Dockerfile:4-21`). `GdkDmabufTextureBuilder` is
  a GTK 4.14-era API: require a build/runtime GTK with this API and test actual import rather than
  assuming the package name suffices. For the retained OpenGL fallback, EGL and OpenGL 4.3 are
  required (`src/build/SharedDeps.zig:665-672`, `src/renderer/OpenGL.zig:38-40, 52-89`).
- Sugarloaf's `Cargo.toml:39-117,132-151` lists `rio-graphics`, `rio-fonts`, `rio-unicode`, font
  and raster/image libraries, native Linux `ash`, and an optional `wgpu`/`librashader` filter
  chain. `sugarloaf/build.rs:6-27,41-52` compiles GLSL to SPIR-V using `glslc` or
  `glslangValidator` for the native Linux path. `rio-graphics/Cargo.toml:11-33` makes the
  `skrifa`/`parking_lot` glyph path available while its image and wgpu dependencies are separate
  features; `rio-fonts/Cargo.toml:11-17` makes its embedded font optional. The Rio workspace pins
  Rust >= 1.99.1 and MIT for its own packages (`Cargo.toml:22-29`). Inventory the resolved
  **transitive** Cargo graph, target/features and bundled assets before vendoring/linking: the
  crate's `license.workspace = true` (`sugarloaf/Cargo.toml:1-5`) does not license every dependency
  or shader. Avoid importing Rio's VT/parser/frontend packages as collateral renderer dependencies.
- Concrete incompatible asset: `sugarloaf/src/components/filters/builtin/fubax_vr/VR.slang`,
  `FilmicSharpen.slang` and `Chromatic.slang` (each 14-15) declare **CC BY-NC-SA 4.0**. They
  are not evidence that the native Vulkan path executes these filters: `sugarloaf/Cargo.toml:72-79`
  and `:136-150` gate `librashader` behind `wgpu`, while `:8-21` includes filter assets in
  the crate package. Exclude these assets from any reused/distributed subset pending license
  review. This project's `AGENTS.md` also prohibits GPL libraries: audit every *resolved* Cargo
  dependency and any C/system link inputs for GPL/other incompatible terms rather than asserting
  that a Cargo.lock version list proves a clean license tree. No complete transitive license audit
  or distribution clearance is established by this source mapping.

## Minimum D2 runnable slice (work remaining)

1. Pin and verify Zig >= 0.17, GTK with `GdkDmabufTextureBuilder`, libadwaita, EGL/OpenGL fallback,
   Rust >= 1.99.1/Cargo, Vulkan loader/driver and GLSL compiler on the target Linux display; run a
   baseline Ghostty GTK terminal before altering renderer selection. Audit resolved Sugarloaf
   dependencies, features and bundled assets before integration.
2. Specify the Ghostty prepared drawing adapter at `Renderer.updateFrame`/`drawFrameLocked` with
   glyph/atlas update and Kitty/background-image ordering, color spaces and resource ownership;
   keep the terminal parser and shaping in Ghostty. Prove a minimal text/cursor/image frame using
   deterministic fixtures before claiming parity.
3. Implement Linux-only offscreen Vulkan rendering and its owned exported-frame interface without
   a Rio WSI swapchain; handle device loss, resize, sync, release, format/modifier negotiation and
   a memory-frame fallback. Keep OpenGL available when Vulkan or DMA-BUF cannot be used. Make
   backend selection per surface explicit; Ghostty `src/renderer.zig:35-45` selects a backend at
   build time now.
4. Feed the exported frame through Ghostty's GTK snapshot path and check FD lifetimes, orientation,
   fractional scale, glyph/color/image parity, repeated resize/unrealize, import rejection and
   fallback on real X11 and Wayland/driver combinations. A successful GPU render or mocked import
   alone does not establish that D2 runs end-to-end; report measured performance only after a
   reproducible benchmark against the retained baseline.
