// SPDX-License-Identifier: LicenseRef-SRSL-1.1

//! ARXANT Terminal offscreen Vulkan renderer adapter and C ABI.

pub mod abi;
pub mod surface;
pub mod vulkan;

use std::ffi::{c_char, c_void, CStr};
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
use std::panic::catch_unwind;
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use std::thread::{self, ThreadId};
use surface::{DmabufFrameLease, FrameLease, OpaqueFdFrameLease, Surface};

const MAX_UPLOAD_BYTES: usize = 64 * 1024 * 1024;

pub use abi::*;
pub use surface::{
    AllocationKey, RendererAccounting, ResourceStore, StoredGlyph, StoredImage,
};
pub use vulkan::*;

pub struct Renderer {
    creator_thread: ThreadId,
    pub flags: u32,
    pub preferred_device: Option<String>,
    pub resources: Arc<RwLock<ResourceStore>>,
    pub route_policy: AtRoutePolicy,
    pub shared_route_policy: Arc<RwLock<AtRoutePolicy>>,
    pub accounting: Arc<RendererAccounting>,
    vulkan_context: Option<Arc<VulkanContext>>,
    vulkan_probed: bool,
}

impl Renderer {
    fn effective_route_policy(&self) -> AtRoutePolicy {
        let mut policy = self.route_policy;
        if (self.flags & AT_RENDERER_FLAG_NO_BACKEND_FALLBACK) != 0 {
            policy.strict_no_backend_fallback = 1;
        }
        if (self.flags & AT_RENDERER_FLAG_NO_TRANSPORT_FALLBACK) != 0 {
            policy.strict_no_transport_fallback = 1;
        }
        policy
    }

    fn ensure_vulkan_context(&mut self) -> Option<Arc<VulkanContext>> {
        if !self.vulkan_probed {
            self.vulkan_probed = true;
            self.vulkan_context = VulkanContext::new(self.preferred_device.as_deref())
                .ok()
                .map(Arc::new);
        }
        self.vulkan_context.clone()
    }

    pub fn probe_capabilities(
        &mut self,
        gl_probe: Option<&AtGlContextProbe>,
    ) -> AtRendererCapabilities {
        let policy = self.effective_route_policy();
        match self.ensure_vulkan_context() {
            Some(ctx) => ctx.probe_capabilities(&policy, gl_probe),
            None => probe_capabilities_without_vulkan(&policy, gl_probe),
        }
    }

    pub fn stats(&self) -> AtRendererStats {
        let vk_stats = self
            .vulkan_context
            .as_ref()
            .map(|c| c.stats_snapshot())
            .unwrap_or_default();
        let host_bytes = self
            .accounting
            .host_bytes_allocated
            .load(Ordering::Acquire)
            .saturating_add(self.accounting.resource_host_bytes.load(Ordering::Acquire))
            .saturating_add(vk_stats.host_bytes_allocated);
        AtRendererStats {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtRendererStats>() as u32,
            active_surfaces: self.accounting.active_surfaces.load(Ordering::Acquire),
            open_fds: self.accounting.open_fds.load(Ordering::Acquire),
            quarantined_batches: vk_stats.quarantined_batches,
            device_lost: u32::from(vk_stats.device_lost),
            accelerated_halted: u32::from(vk_stats.accelerated_halted),
            _reserved: 0,
            host_bytes_allocated: host_bytes,
            device_bytes_allocated: vk_stats.device_bytes_allocated,
            quarantined_bytes: vk_stats.quarantined_bytes,
            original_upload_bytes: self.accounting.original_upload_bytes.load(Ordering::Acquire),
            diagnostic_readback_bytes: vk_stats.diagnostic_readback_bytes,
            gpu_copy_bytes: vk_stats.gpu_copy_bytes,
            retired_batches: vk_stats.retired_batches,
        }
    }
}

pub struct AtSurface {
    creator_thread: ThreadId,
    surface: Surface,
}

struct FrameReleaseContext {
    _lease: FrameLease,
}

struct OpaqueFdReleaseContext {
    lease: OpaqueFdFrameLease,
}

struct DmabufFrameReleaseContext {
    _lease: DmabufFrameLease,
}

unsafe extern "C" fn frame_release(user_data: *mut c_void) {
    if user_data.is_null() {
        return;
    }
    let _ = catch_unwind(|| {
        let _ = Box::from_raw(user_data as *mut FrameReleaseContext);
    });
}

unsafe extern "C" fn opaque_fd_frame_release_cb(user_data: *mut c_void) {
    if user_data.is_null() {
        return;
    }
    let _ = catch_unwind(|| {
        let _ = Box::from_raw(user_data as *mut OpaqueFdReleaseContext);
    });
}

unsafe extern "C" fn dmabuf_frame_release_cb(user_data: *mut c_void) {
    if user_data.is_null() {
        return;
    }
    let _ = catch_unwind(|| {
        let _ = Box::from_raw(user_data as *mut DmabufFrameReleaseContext);
    });
}

#[no_mangle]
pub extern "C" fn at_renderer_abi_version() -> u32 {
    AT_RENDERER_ABI_VERSION
}

#[no_mangle]
pub extern "C" fn at_result_string(result: AtResult) -> *const c_char {
    match result {
        AtResult::Success => b"Success\0".as_ptr() as *const c_char,
        AtResult::NotReady => b"Not Ready\0".as_ptr() as *const c_char,
        AtResult::InvalidArgument => b"Invalid Argument\0".as_ptr() as *const c_char,
        AtResult::Unsupported => b"Unsupported Capability\0".as_ptr() as *const c_char,
        AtResult::OutOfMemory => b"Out of Memory\0".as_ptr() as *const c_char,
        AtResult::DeviceLost => b"Device Lost\0".as_ptr() as *const c_char,
    }
}

#[no_mangle]
pub unsafe extern "C" fn at_renderer_create(
    desc: *const AtRendererDesc,
    out_renderer: *mut *mut AtRenderer,
) -> AtResult {
    let result = catch_unwind(|| {
        if desc.is_null() || out_renderer.is_null() {
            return AtResult::InvalidArgument;
        }
        let desc = &*desc;
        if desc.abi_version != AT_RENDERER_ABI_VERSION
            || desc.struct_size < std::mem::size_of::<AtRendererDesc>() as u32
        {
            return AtResult::InvalidArgument;
        }

        let preferred_device = if !desc.preferred_device.is_null() {
            match CStr::from_ptr(desc.preferred_device).to_str() {
                Ok(s) => Some(s.to_string()),
                Err(_) => return AtResult::InvalidArgument,
            }
        } else {
            None
        };

        let default_policy = AtRoutePolicy::default();
        let renderer = Box::new(Renderer {
            creator_thread: thread::current().id(),
            flags: desc.flags,
            preferred_device,
            resources: Arc::new(RwLock::new(ResourceStore::default())),
            route_policy: default_policy,
            shared_route_policy: Arc::new(RwLock::new(default_policy)),
            accounting: Arc::new(RendererAccounting::default()),
            vulkan_context: None,
            vulkan_probed: false,
        });

        *out_renderer = Box::into_raw(renderer) as *mut AtRenderer;
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_renderer_set_route_policy(
    renderer: *mut AtRenderer,
    policy: *const AtRoutePolicy,
) -> AtResult {
    let result = catch_unwind(|| {
        if renderer.is_null() || policy.is_null() {
            return AtResult::InvalidArgument;
        }
        let renderer = &mut *(renderer as *mut Renderer);
        if renderer.creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let policy = &*policy;
        if let Err(err) = validate_route_policy(policy) {
            return err;
        }
        renderer.route_policy = *policy;
        let effective = renderer.effective_route_policy();
        *renderer
            .shared_route_policy
            .write()
            .unwrap_or_else(|e| e.into_inner()) = effective;
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_renderer_get_route_policy(
    renderer: *mut AtRenderer,
    out_policy: *mut AtRoutePolicy,
) -> AtResult {
    let result = catch_unwind(|| {
        if renderer.is_null() || out_policy.is_null() {
            return AtResult::InvalidArgument;
        }
        let renderer = &*(renderer as *const Renderer);
        if renderer.creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        *out_policy = renderer.route_policy;
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_renderer_query_capabilities(
    renderer: *mut AtRenderer,
    gl_probe: *const AtGlContextProbe,
    out_caps: *mut AtRendererCapabilities,
) -> AtResult {
    let result = catch_unwind(|| {
        if renderer.is_null() || out_caps.is_null() {
            return AtResult::InvalidArgument;
        }
        let renderer = &mut *(renderer as *mut Renderer);
        if renderer.creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let probe_ref = if gl_probe.is_null() {
            None
        } else {
            let p = &*gl_probe;
            if let Err(err) = validate_gl_context_probe(p) {
                return err;
            }
            Some(p)
        };
        *out_caps = renderer.probe_capabilities(probe_ref);
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_surface_create(
    renderer: *mut AtRenderer,
    desc: *const AtSurfaceDesc,
    out_surface: *mut *mut AtSurface,
) -> AtResult {
    let result = catch_unwind(|| {
        if renderer.is_null() || desc.is_null() || out_surface.is_null() {
            return AtResult::InvalidArgument;
        }
        let desc = &*desc;
        if desc.abi_version != AT_RENDERER_ABI_VERSION
            || desc.struct_size < std::mem::size_of::<AtSurfaceDesc>() as u32
        {
            return AtResult::InvalidArgument;
        }

        let renderer = &mut *(renderer as *mut Renderer);
        if renderer.creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }

        let policy = renderer.effective_route_policy();
        let policy_forces_opengl = policy.mode == AtRouteMode::OpenGl as u32
            || policy.content_backend == AtContentBackend::OpenGl as u32;
        let require_vulkan = (renderer.flags & AT_RENDERER_REQUIRE_VULKAN != 0)
            || (policy.strict_no_backend_fallback != 0
                && (policy.mode == AtRouteMode::Vulkan as u32
                    || policy.content_backend == AtContentBackend::Vulkan as u32));
        if policy_forces_opengl && require_vulkan {
            return AtResult::Unsupported;
        }

        let policy_disallows_vulkan_transport = policy_forces_opengl
            || policy.preferred_transport == AtTransportKind::Memory as u32
            || policy.gtk_renderer == AtGtkRendererKind::Cairo as u32;
        let policy_disallows_opaque = policy_disallows_vulkan_transport
            || policy.preferred_transport == AtTransportKind::Dmabuf as u32;
        let wants_opaque_fd = !policy_disallows_opaque
            && ((desc.flags & AT_SURFACE_FLAG_OPAQUE_FD_GL) != 0
                || (renderer.flags & AT_RENDERER_FLAG_ENABLE_OPAQUE_FD_GL) != 0
                || policy.preferred_transport == AtTransportKind::OpaqueFdGl as u32);
        let require_opaque_fd = policy.strict_no_transport_fallback != 0
            && ((desc.flags & AT_SURFACE_FLAG_OPAQUE_FD_GL) != 0
                || policy.preferred_transport == AtTransportKind::OpaqueFdGl as u32);
        if require_opaque_fd && policy_disallows_opaque {
            return AtResult::Unsupported;
        }

        // DMA-BUF is preferred over opaque-FD; both are Vulkan transports.
        let wants_dmabuf = !policy_disallows_vulkan_transport
            && (policy.preferred_transport == AtTransportKind::Auto as u32
                || policy.preferred_transport == AtTransportKind::Dmabuf as u32);
        let require_dmabuf = policy.strict_no_transport_fallback != 0
            && policy.preferred_transport == AtTransportKind::Dmabuf as u32;

        let vulkan_context = if policy_forces_opengl {
            None
        } else {
            renderer.ensure_vulkan_context()
        };

        let mut surface = match Surface::new_for_renderer(
            desc,
            vulkan_context,
            require_vulkan,
            wants_opaque_fd,
            require_opaque_fd,
            wants_dmabuf,
            require_dmabuf,
            policy.strict_no_backend_fallback != 0,
            policy.strict_no_transport_fallback != 0,
            Arc::clone(&renderer.resources),
            Arc::clone(&renderer.accounting),
        ) {
            Ok(s) => s,
            Err(err) => return err,
        };
        *renderer
            .shared_route_policy
            .write()
            .unwrap_or_else(|e| e.into_inner()) = policy;
        surface.attach_shared_route_policy(Arc::clone(&renderer.shared_route_policy));

        *out_surface = Box::into_raw(Box::new(AtSurface {
            creator_thread: thread::current().id(),
            surface,
        })) as *mut AtSurface;
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_surface_resize(
    surface: *mut AtSurface,
    extent: *const AtExtent,
) -> AtResult {
    let result = catch_unwind(|| {
        if surface.is_null() || extent.is_null() {
            return AtResult::InvalidArgument;
        }
        if (*surface).creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let surface = &mut *surface;
        let extent = &*extent;

        match surface.surface.resize(extent) {
            Ok(()) => AtResult::Success,
            Err(err) => err,
        }
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_renderer_upload_glyphs(
    renderer: *mut AtRenderer,
    batch: *const AtGlyphBatch,
) -> AtResult {
    let result = catch_unwind(|| {
        if renderer.is_null() || batch.is_null() {
            return AtResult::InvalidArgument;
        }
        let batch = &*batch;
        if batch.abi_version != AT_RENDERER_ABI_VERSION
            || batch.struct_size < std::mem::size_of::<AtGlyphBatch>() as u32
        {
            return AtResult::InvalidArgument;
        }
        if batch.glyph_count > 0 && batch.glyphs.is_null() {
            return AtResult::InvalidArgument;
        }

        let renderer = &*(renderer as *const Renderer);
        if renderer.creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let glyph_count = batch.glyph_count as usize;
        let Some(staging_bytes) =
            glyph_count.checked_mul(std::mem::size_of::<(u32, StoredGlyph)>())
        else {
            return AtResult::InvalidArgument;
        };
        if staging_bytes > MAX_UPLOAD_BYTES {
            return AtResult::InvalidArgument;
        }
        let mut remaining_bytes = MAX_UPLOAD_BYTES - staging_bytes;
        let mut staged = Vec::new();
        if staged.try_reserve_exact(glyph_count).is_err() {
            return AtResult::OutOfMemory;
        }

        if glyph_count > 0 {
            let glyphs = std::slice::from_raw_parts(batch.glyphs, glyph_count);
            for g in glyphs {
                let format = match g.format {
                    x if x == AtGlyphFormat::MonochromeMask as u32 => AtGlyphFormat::MonochromeMask,
                    x if x == AtGlyphFormat::ColorRgba8 as u32 => AtGlyphFormat::ColorRgba8,
                    _ => return AtResult::InvalidArgument,
                };
                let Some(pixel_count) = (g.width as usize).checked_mul(g.height as usize) else {
                    return AtResult::InvalidArgument;
                };
                let Some(required_len) = (match format {
                    AtGlyphFormat::MonochromeMask => Some(pixel_count),
                    AtGlyphFormat::ColorRgba8 => pixel_count.checked_mul(4),
                }) else {
                    return AtResult::InvalidArgument;
                };
                let Some(next_remaining) = remaining_bytes.checked_sub(required_len) else {
                    return AtResult::InvalidArgument;
                };
                remaining_bytes = next_remaining;
                if g.data_len < required_len {
                    return AtResult::InvalidArgument;
                }
                if g.data_len > 0 && g.data.is_null() {
                    return AtResult::InvalidArgument;
                }
                let data = if required_len > 0 {
                    if g.data.is_null() {
                        return AtResult::InvalidArgument;
                    }
                    let mut data = Vec::new();
                    if data.try_reserve_exact(required_len).is_err() {
                        return AtResult::OutOfMemory;
                    }
                    data.extend_from_slice(std::slice::from_raw_parts(g.data, required_len));
                    data
                } else {
                    Vec::new()
                };
                staged.push((
                    g.glyph_index,
                    StoredGlyph {
                        width: g.width,
                        height: g.height,
                        bearing_x: g.bearing_x,
                        bearing_y: g.bearing_y,
                        format,
                        data,
                    },
                ));
            }
        }

        let mut uploaded_bytes = 0u64;
        let mut store = renderer
            .resources
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if store.glyphs.try_reserve(staged.len()).is_err() {
            return AtResult::OutOfMemory;
        }
        for (glyph_index, glyph) in staged {
            uploaded_bytes = uploaded_bytes.saturating_add(glyph.data.len() as u64);
            store.glyphs.insert((batch.font_id, glyph_index), glyph);
        }
        let total_res_bytes = store.total_host_bytes();
        drop(store);
        renderer
            .accounting
            .original_upload_bytes
            .fetch_add(uploaded_bytes, Ordering::Relaxed);
        renderer
            .accounting
            .resource_host_bytes
            .store(total_res_bytes, Ordering::Release);

        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_renderer_upload_image(
    renderer: *mut AtRenderer,
    upload: *const AtImageUpload,
) -> AtResult {
    let result = catch_unwind(|| {
        if renderer.is_null() || upload.is_null() {
            return AtResult::InvalidArgument;
        }
        let upload = &*upload;
        if upload.abi_version != AT_RENDERER_ABI_VERSION
            || upload.struct_size < std::mem::size_of::<AtImageUpload>() as u32
        {
            return AtResult::InvalidArgument;
        }
        let format = match upload.format {
            x if x == AtPixelFormat::Bgra8 as u32 => AtPixelFormat::Bgra8,
            x if x == AtPixelFormat::Rgba8 as u32 => AtPixelFormat::Rgba8,
            _ => return AtResult::InvalidArgument,
        };
        if upload.width == 0 || upload.height == 0 {
            return AtResult::InvalidArgument;
        }
        let Some(min_stride) = (upload.width as usize).checked_mul(4) else {
            return AtResult::InvalidArgument;
        };
        if (upload.stride as usize) < min_stride {
            return AtResult::InvalidArgument;
        }
        let Some(required_len) = (upload.stride as usize).checked_mul(upload.height as usize)
        else {
            return AtResult::InvalidArgument;
        };
        if required_len > MAX_UPLOAD_BYTES
            || upload.data.is_null()
            || upload.data_len < required_len
        {
            return AtResult::InvalidArgument;
        }

        let renderer = &*(renderer as *const Renderer);
        if renderer.creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let mut data = Vec::new();
        if data.try_reserve_exact(required_len).is_err() {
            return AtResult::OutOfMemory;
        }
        data.extend_from_slice(std::slice::from_raw_parts(upload.data, required_len));
        let mut store = renderer
            .resources
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if store.images.try_reserve(1).is_err() {
            return AtResult::OutOfMemory;
        }
        let uploaded_bytes = data.len() as u64;
        store.images.insert(
            upload.image_id,
            StoredImage {
                revision: upload.revision,
                width: upload.width,
                height: upload.height,
                stride: upload.stride,
                format,
                data,
            },
        );
        let total_res_bytes = store.total_host_bytes();
        drop(store);
        renderer
            .accounting
            .original_upload_bytes
            .fetch_add(uploaded_bytes, Ordering::Relaxed);
        renderer
            .accounting
            .resource_host_bytes
            .store(total_res_bytes, Ordering::Release);

        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_renderer_retire_resource(
    renderer: *mut AtRenderer,
    resource_id: AtResourceId,
) -> AtResult {
    let result = catch_unwind(|| {
        if renderer.is_null() {
            return AtResult::InvalidArgument;
        }
        let renderer = &*(renderer as *const Renderer);
        if renderer.creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let mut store = renderer.resources.write().unwrap_or_else(|e| e.into_inner());
        store
            .glyphs
            .retain(|(font_id, _), _| *font_id != resource_id);
        store.images.remove(&resource_id);
        let total_res_bytes = store.total_host_bytes();
        drop(store);
        renderer
            .accounting
            .resource_host_bytes
            .store(total_res_bytes, Ordering::Release);
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_surface_submit(
    surface: *mut AtSurface,
    batch: *const AtDrawBatch,
) -> AtResult {
    let result = catch_unwind(|| {
        if surface.is_null() || batch.is_null() {
            return AtResult::InvalidArgument;
        }
        let batch = &*batch;
        if batch.abi_version != AT_RENDERER_ABI_VERSION
            || batch.struct_size < std::mem::size_of::<AtDrawBatch>() as u32
        {
            return AtResult::InvalidArgument;
        }

        if (*surface).creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let surface = &mut *surface;
        match surface.surface.submit(batch) {
            Ok(()) => AtResult::Success,
            Err(err) => err,
        }
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_surface_poll_frame(
    surface: *mut AtSurface,
    out_frame: *mut AtExportedFrame,
) -> AtResult {
    let result = catch_unwind(|| {
        if surface.is_null() || out_frame.is_null() {
            return AtResult::InvalidArgument;
        }
        if (*surface).creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let out_frame = &mut *out_frame;
        let surface = &mut *surface;
        surface.surface.sync_route_policy();

        let dmabuf_lease = if surface.surface.use_dmabuf {
            match surface.surface.poll_dmabuf_frame() {
                Ok(lease) => Some(lease),
                Err(AtResult::Unsupported)
                    if !surface.surface.require_dmabuf
                        && !surface.surface.strict_no_transport_fallback =>
                {
                    None
                }
                Err(err) => return err,
            }
        } else {
            None
        };

        let frame = if let Some(mut lease) = dmabuf_lease {
            let damage_count = lease.damage_rects.len() as u32;
            let damage_rects = lease.damage_rects.as_ptr();
            let surface_id = lease.surface_id;
            let sequence = lease.sequence;
            let resize_generation = lease.resize_generation;
            let extent = lease.extent;
            let scale_factor = lease.scale_factor;
            let num_planes = lease.num_planes.min(4);
            let fourcc = lease.fourcc;
            let modifier = lease.modifier;
            let pixel_format = lease.pixel_format;
            let mut planes = [AtDmabufPlane::default(); 4];
            for (i, plane) in planes.iter_mut().enumerate().take(num_planes as usize) {
                plane.fd = lease.plane_fds[i]
                    .take()
                    .map_or(-1, |fd| fd.into_raw_fd());
                plane.offset = u32::try_from(lease.plane_offsets[i]).unwrap_or(u32::MAX);
                plane.stride = u32::try_from(lease.plane_strides[i]).unwrap_or(u32::MAX);
            }
            let context = Box::new(DmabufFrameReleaseContext { _lease: lease });
            AtExportedFrame {
                abi_version: AT_RENDERER_ABI_VERSION,
                struct_size: std::mem::size_of::<AtExportedFrame>() as u32,
                surface_id,
                sequence,
                resize_generation,
                extent,
                scale_factor,
                kind: AtFrameKind::Dmabuf as u32,
                format: pixel_format,
                alpha_mode: AtAlphaMode::Premultiplied as u32,
                orientation: AtOrientation::TopLeft as u32,
                color_space: AtColorSpace::Srgb as u32,
                fourcc,
                modifier,
                num_planes,
                planes,
                memory_pixels: std::ptr::null(),
                memory_stride: 0,
                memory_size: 0,
                user_data: Box::into_raw(context) as *mut c_void,
                release: Some(dmabuf_frame_release_cb),
                damage_count,
                damage_rects,
                _internal_handle: std::ptr::null_mut(),
            }
        } else {
            let lease = match surface.surface.poll_frame() {
                Ok(lease) => lease,
                Err(err) => return err,
            };
            let memory_pixels = lease.memory_pixels.as_ptr() as *const c_void;
            let damage_count = lease.damage_rects.len() as u32;
            let damage_rects = lease.damage_rects.as_ptr();
            let memory_size = lease.memory_pixels.len();
            let memory_stride = lease.memory_stride;
            let surface_id = lease.surface_id;
            let sequence = lease.sequence;
            let resize_generation = lease.resize_generation;
            let extent = lease.extent;
            let scale_factor = lease.scale_factor;
            let context = Box::new(FrameReleaseContext { _lease: lease });
            AtExportedFrame {
                abi_version: AT_RENDERER_ABI_VERSION,
                struct_size: std::mem::size_of::<AtExportedFrame>() as u32,
                surface_id,
                sequence,
                resize_generation,
                extent,
                scale_factor,
                kind: AtFrameKind::Memory as u32,
                format: AtPixelFormat::Rgba8 as u32,
                alpha_mode: AtAlphaMode::Premultiplied as u32,
                orientation: AtOrientation::TopLeft as u32,
                color_space: AtColorSpace::Srgb as u32,
                fourcc: 0,
                modifier: 0,
                num_planes: 0,
                planes: [AtDmabufPlane::default(); 4],
                memory_pixels,
                memory_stride,
                memory_size,
                user_data: Box::into_raw(context) as *mut c_void,
                release: Some(frame_release),
                damage_count,
                damage_rects,
                _internal_handle: std::ptr::null_mut(),
            }
        };
        *out_frame = frame;
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_surface_poll_opaque_fd_frame(
    surface: *mut AtSurface,
    out_frame: *mut AtOpaqueFdGlDesc,
) -> AtResult {
    let result = catch_unwind(|| {
        if surface.is_null() || out_frame.is_null() {
            return AtResult::InvalidArgument;
        }
        if (*surface).creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let out_frame = &mut *out_frame;
        let surface = &mut *surface;
        surface.surface.sync_route_policy();

        let mut lease = match surface.surface.poll_opaque_fd_frame() {
            Ok(lease) => lease,
            Err(err) => return err,
        };
        let memory_fd = lease
            .memory_fd
            .take()
            .map_or(-1, |fd| fd.into_raw_fd());
        let producer_sync_fd = lease
            .producer_sync_fd
            .take()
            .map_or(-1, |fd| fd.into_raw_fd());
        let consumer_sync_kind = lease.consumer_sync_kind;
        let consumer_sync_fd = lease
            .consumer_sync_fd
            .take()
            .map_or(-1, |fd| fd.into_raw_fd());
        let damage_count = lease.damage_rects.len() as u32;
        let damage_rects = lease.damage_rects.as_ptr();
        let surface_id = lease.surface_id;
        let sequence = lease.sequence;
        let resize_generation = lease.resize_generation;
        let allocation_generation = lease.allocation_generation;
        let import_generation = lease.import_generation;
        let lease_id = lease.lease_id;
        let extent = lease.extent;
        let scale_factor = lease.scale_factor;
        let slot_index = lease.slot_index;
        let pixel_format = lease.pixel_format;
        let vulkan_format = lease.vulkan_format;
        let gl_internal_format = lease.gl_internal_format;
        let tiling = lease.tiling;
        let dedicated_allocation = lease.dedicated_allocation;
        let device_uuid = lease.device_uuid;
        let allocation_size = lease.allocation_size;
        let binding_offset = lease.binding_offset;
        let producer_sync_kind = lease.producer_sync_kind;
        let src_queue_family_index = lease.src_queue_family_index;
        let dst_queue_family_index = lease.dst_queue_family_index;

        let ctx_ptr = Box::into_raw(Box::new(OpaqueFdReleaseContext { lease })) as *mut c_void;
        *out_frame = AtOpaqueFdGlDesc {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: std::mem::size_of::<AtOpaqueFdGlDesc>() as u32,
            surface_id,
            sequence,
            resize_generation,
            allocation_generation,
            import_generation,
            lease_id,
            extent,
            scale_factor,
            kind: AtFrameKind::OpaqueFdGl as u32,
            slot_index,
            pixel_format,
            vulkan_format,
            gl_internal_format,
            tiling,
            samples: 1,
            mip_levels: 1,
            alpha_mode: AtAlphaMode::Premultiplied as u32,
            color_space: AtColorSpace::Srgb as u32,
            orientation: AtOrientation::TopLeft as u32,
            dedicated_allocation,
            device_uuid,
            allocation_size,
            binding_offset,
            memory_fd,
            producer_sync_kind,
            producer_sync_fd,
            consumer_sync_kind,
            consumer_sync_fd,
            released_layout: AT_VK_IMAGE_LAYOUT_GENERAL,
            src_queue_family_index,
            dst_queue_family_index,
            damage_count,
            _reserved: 0,
            damage_rects,
            user_data: ctx_ptr,
            release: Some(opaque_fd_frame_release_cb),
            _internal_handle: ctx_ptr,
        };
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_frame_release(frame: *mut AtExportedFrame) {
    let _ = catch_unwind(|| {
        if frame.is_null() {
            return;
        }
        let frame = &mut *frame;
        for plane in frame.planes.iter_mut().take(frame.num_planes as usize) {
            if plane.fd >= 0 {
                let _ = OwnedFd::from_raw_fd(plane.fd);
                plane.fd = -1;
            }
        }
        frame.num_planes = 0;
        if let Some(release_cb) = frame.release {
            if !frame.user_data.is_null() {
                release_cb(frame.user_data);
                frame.user_data = std::ptr::null_mut();
            }
        }
        frame.release = None;
        frame.memory_pixels = std::ptr::null();
        frame.damage_rects = std::ptr::null();
        frame.damage_count = 0;
        frame._internal_handle = std::ptr::null_mut();
    });
}

#[no_mangle]
pub unsafe extern "C" fn at_opaque_fd_frame_release(frame: *mut AtOpaqueFdGlDesc) {
    let _ = catch_unwind(|| {
        if frame.is_null() {
            return;
        }
        let frame = &mut *frame;
        if frame.memory_fd >= 0 {
            let _ = OwnedFd::from_raw_fd(frame.memory_fd);
            frame.memory_fd = -1;
        }
        if frame.producer_sync_fd >= 0 {
            let _ = OwnedFd::from_raw_fd(frame.producer_sync_fd);
            frame.producer_sync_fd = -1;
        }
        if frame.consumer_sync_fd >= 0 {
            let _ = OwnedFd::from_raw_fd(frame.consumer_sync_fd);
            frame.consumer_sync_fd = -1;
        }
        if let Some(release_cb) = frame.release {
            if !frame.user_data.is_null() {
                release_cb(frame.user_data);
                frame.user_data = std::ptr::null_mut();
            }
        }
        frame._internal_handle = std::ptr::null_mut();
        frame.release = None;
        frame.damage_rects = std::ptr::null();
        frame.damage_count = 0;
    });
}

#[no_mangle]
pub unsafe extern "C" fn at_frame_notify_consumer_done(
    surface: *mut AtSurface,
    completion: *const AtConsumerCompletion,
) -> AtResult {
    let result = catch_unwind(|| {
        if surface.is_null() || completion.is_null() {
            return AtResult::InvalidArgument;
        }
        if (*surface).creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        let surface = &mut *surface;
        match surface.surface.notify_consumer_done(&*completion) {
            Ok(()) => AtResult::Success,
            Err(err) => err,
        }
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_opaque_fd_frame_notify_consumer_done(
    frame: *mut AtOpaqueFdGlDesc,
    completion: *const AtConsumerCompletion,
) -> AtResult {
    let result = catch_unwind(|| {
        if frame.is_null() || completion.is_null() {
            return AtResult::InvalidArgument;
        }
        let frame = &*frame;
        if frame.abi_version != AT_RENDERER_ABI_VERSION
            || frame.struct_size != std::mem::size_of::<AtOpaqueFdGlDesc>() as u32
            || frame._internal_handle.is_null()
        {
            return AtResult::InvalidArgument;
        }
        let ctx = &*(frame._internal_handle as *const OpaqueFdReleaseContext);
        match ctx.lease.notify_consumer_done(&*completion) {
            Ok(()) => AtResult::Success,
            Err(err) => err,
        }
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_opaque_fd_gl_desc_validate(desc: *const AtOpaqueFdGlDesc) -> AtResult {
    let result = catch_unwind(|| {
        if desc.is_null() {
            return AtResult::InvalidArgument;
        }
        match validate_opaque_fd_gl_desc(&*desc) {
            Ok(()) => AtResult::Success,
            Err(err) => err,
        }
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_surface_get_stats(
    surface: *mut AtSurface,
    out_stats: *mut AtSurfaceStats,
) -> AtResult {
    let result = catch_unwind(|| {
        if surface.is_null() || out_stats.is_null() {
            return AtResult::InvalidArgument;
        }
        if (*surface).creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        *out_stats = (*surface).surface.stats();
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_renderer_get_stats(
    renderer: *mut AtRenderer,
    out_stats: *mut AtRendererStats,
) -> AtResult {
    let result = catch_unwind(|| {
        if renderer.is_null() || out_stats.is_null() {
            return AtResult::InvalidArgument;
        }
        let renderer = &*(renderer as *const Renderer);
        if renderer.creator_thread != thread::current().id() {
            return AtResult::InvalidArgument;
        }
        *out_stats = renderer.stats();
        AtResult::Success
    });

    result.unwrap_or(AtResult::DeviceLost)
}

#[no_mangle]
pub unsafe extern "C" fn at_surface_destroy(surface: *mut AtSurface) {
    let _ = catch_unwind(|| {
        if !surface.is_null() && (*surface).creator_thread == thread::current().id() {
            let _ = Box::from_raw(surface);
        }
    });
}

#[no_mangle]
pub unsafe extern "C" fn at_renderer_destroy(renderer: *mut AtRenderer) {
    let _ = catch_unwind(|| {
        if !renderer.is_null()
            && (*(renderer as *const Renderer)).creator_thread == thread::current().id()
        {
            let _ = Box::from_raw(renderer as *mut Renderer);
        }
    });
}

// Opaque type for C FFI. Renderer remains separate from the surface handle.
pub enum AtRenderer {}
