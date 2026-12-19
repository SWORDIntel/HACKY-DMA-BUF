// SPDX-License-Identifier: LicenseRef-SRSL-1.1

//! C ABI structures, enums and type definitions for ARXANT Terminal renderer.

use std::ffi::{c_char, c_int, c_void};
use std::mem::size_of;
use std::os::fd::{BorrowedFd, OwnedFd};

pub const AT_RENDERER_ABI_VERSION: u32 = 1;
pub const AT_RENDERER_REQUIRE_VULKAN: u32 = 1;
pub const AT_RENDERER_FLAG_ENABLE_OPAQUE_FD_GL: u32 = 1 << 1;
pub const AT_RENDERER_FLAG_NO_BACKEND_FALLBACK: u32 = 1 << 2;
pub const AT_RENDERER_FLAG_NO_TRANSPORT_FALLBACK: u32 = 1 << 3;

pub const AT_SURFACE_FLAG_MAILBOX_COALESCE: u32 = 1 << 0;
pub const AT_SURFACE_FLAG_OPAQUE_FD_GL: u32 = 1 << 1;

pub const AT_DEFAULT_MAX_BUFFER_POOL: u32 = 3;
pub const AT_MAX_FRAME_BYTES: u32 = 64 * 1024 * 1024;
pub const AT_MAX_DAMAGE_RECTS: u32 = 65_536;
pub const AT_QUEUE_FAMILY_EXTERNAL: u32 = !1u32;
pub const AT_VK_FORMAT_R8G8B8A8_UNORM: u32 = 37;
pub const AT_VK_FORMAT_B8G8R8A8_UNORM: u32 = 44;
pub const AT_VK_IMAGE_LAYOUT_GENERAL: u32 = 1;
pub const AT_GL_RGBA8: u32 = 0x8058;
pub const AT_GL_BGRA8_EXT: u32 = 0x93A1;

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtResult {
    Success = 0,
    NotReady = 1,
    InvalidArgument = 2,
    Unsupported = 3,
    OutOfMemory = 4,
    DeviceLost = 5,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtFrameKind {
    Invalid = 0,
    Dmabuf = 1,
    Memory = 2,
    OpaqueFdGl = 3,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtRouteMode {
    Auto = 0,
    Vulkan = 1,
    OpenGl = 2,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtContentBackend {
    Auto = 0,
    Vulkan = 1,
    OpenGl = 2,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtTransportKind {
    Auto = 0,
    Dmabuf = 1,
    OpaqueFdGl = 2,
    Memory = 3,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtGtkRendererKind {
    Auto = 0,
    Ngl = 1,
    Gl = 2,
    Vulkan = 3,
    Cairo = 4,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtCapabilityRejectReason {
    None = 0,
    InvalidArgument = 1,
    VulkanUnavailable = 2,
    MissingExtension = 3,
    MissingEntrypoint = 4,
    UuidMismatch = 5,
    UnverifiableIdentity = 6,
    UnsupportedFormatUsage = 7,
    UnsupportedTiling = 8,
    DedicatedConstraint = 9,
    SemaphoreUnsupported = 10,
    GlExtensionMissing = 11,
    DeviceLost = 12,
    PolicyDisallowed = 13,
    QuarantineHalted = 14,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtSyncHandleKind {
    None = 0,
    OpaqueBinarySemaphoreFd = 1,
    SyncFileFd = 2,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtImageTiling {
    Optimal = 0,
    Linear = 1,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtSlotState {
    Free = 0,
    VkRecording = 1,
    VkSubmitted = 2,
    ProducerReady = 3,
    Exported = 4,
    GlWaitQueued = 5,
    GdkLeased = 6,
    ConsumerRetiring = 7,
    VkReacquired = 8,
    Quarantined = 9,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtPixelFormat {
    Unknown = 0,
    Bgra8 = 1,
    Rgba8 = 2,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtAlphaMode {
    Unknown = 0,
    Premultiplied = 1,
    Opaque = 2,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtOrientation {
    TopLeft = 1,
    BottomLeft = 2,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtColorSpace {
    Srgb = 1,
    Linear = 2,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtGlyphFormat {
    MonochromeMask = 1,
    ColorRgba8 = 2,
}

pub type AtResourceId = u64;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AtExtent {
    pub width: u32,
    pub height: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AtRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct AtRendererDesc {
    pub abi_version: u32,
    pub struct_size: u32,
    pub flags: u32,
    pub _reserved: u32,
    pub preferred_device: *const c_char,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct AtSurfaceDesc {
    pub abi_version: u32,
    pub struct_size: u32,
    pub surface_id: u64,
    pub initial_extent: AtExtent,
    pub scale_factor: f64,
    pub max_buffer_count: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct AtGlyphUpload {
    pub glyph_index: u32,
    pub width: u32,
    pub height: u32,
    pub bearing_x: i32,
    pub bearing_y: i32,
    pub format: u32,
    pub _reserved: u32,
    pub data: *const u8,
    pub data_len: usize,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct AtGlyphBatch {
    pub abi_version: u32,
    pub struct_size: u32,
    pub font_id: AtResourceId,
    pub glyph_count: u32,
    pub _reserved: u32,
    pub glyphs: *const AtGlyphUpload,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct AtImageUpload {
    pub abi_version: u32,
    pub struct_size: u32,
    pub image_id: AtResourceId,
    pub revision: u32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: u32,
    pub _reserved: u32,
    pub data: *const u8,
    pub data_len: usize,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AtBgRect {
    pub rect: AtRect,
    pub color_rgba: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AtTextRun {
    pub font_id: AtResourceId,
    pub glyph_index: u32,
    pub x: i32,
    pub y: i32,
    pub color_rgba: u32,
    pub _reserved: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AtImageRun {
    pub image_id: AtResourceId,
    pub src_rect: AtRect,
    pub dst_rect: AtRect,
    pub layer: u32,
    pub _reserved: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct AtDrawBatch {
    pub abi_version: u32,
    pub struct_size: u32,
    pub sequence: u64,
    pub resize_generation: u64,
    pub clip_rect: AtRect,
    pub bg_rect_count: u32,
    pub bg_rects: *const AtBgRect,
    pub text_run_count: u32,
    pub text_runs: *const AtTextRun,
    pub image_run_count: u32,
    pub image_runs: *const AtImageRun,
    pub damage_count: u32,
    pub damage_rects: *const AtRect,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtDmabufPlane {
    pub fd: c_int,
    pub offset: u32,
    pub stride: u32,
    pub _reserved: u32,
}

impl Default for AtDmabufPlane {
    fn default() -> Self {
        Self {
            fd: -1,
            offset: 0,
            stride: 0,
            _reserved: 0,
        }
    }
}

pub type AtReleaseCallback = unsafe extern "C" fn(user_data: *mut c_void);

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct AtExportedFrame {
    pub abi_version: u32,
    pub struct_size: u32,
    pub surface_id: u64,
    pub sequence: u64,
    pub resize_generation: u64,
    pub extent: AtExtent,
    pub scale_factor: f64,
    pub kind: u32,
    pub format: u32,
    pub alpha_mode: u32,
    pub orientation: u32,
    pub color_space: u32,
    pub fourcc: u32,
    pub modifier: u64,
    pub num_planes: u32,
    pub planes: [AtDmabufPlane; 4],
    pub memory_pixels: *const c_void,
    pub memory_stride: u32,
    pub memory_size: usize,
    pub user_data: *mut c_void,
    pub release: Option<AtReleaseCallback>,
    pub damage_count: u32,
    pub damage_rects: *const AtRect,
    pub _internal_handle: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtRoutePolicy {
    pub abi_version: u32,
    pub struct_size: u32,
    pub mode: u32,
    pub content_backend: u32,
    pub preferred_transport: u32,
    pub gtk_renderer: u32,
    pub strict_no_backend_fallback: u32,
    pub strict_no_transport_fallback: u32,
}

impl Default for AtRoutePolicy {
    fn default() -> Self {
        Self {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: size_of::<Self>() as u32,
            mode: AtRouteMode::Auto as u32,
            content_backend: AtContentBackend::Auto as u32,
            preferred_transport: AtTransportKind::Auto as u32,
            gtk_renderer: AtGtkRendererKind::Auto as u32,
            strict_no_backend_fallback: 0,
            strict_no_transport_fallback: 0,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtGlContextProbe {
    pub abi_version: u32,
    pub struct_size: u32,
    pub gl_api_major: u32,
    pub gl_api_minor: u32,
    pub has_gl_ext_memory_object_fd: u32,
    pub has_gl_ext_semaphore_fd: u32,
    pub context_generation: u64,
    pub share_group_generation: u64,
    pub num_device_uuids: u32,
    pub _reserved: u32,
    pub device_uuids: [[u8; 16]; 4],
}

impl Default for AtGlContextProbe {
    fn default() -> Self {
        Self {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: size_of::<Self>() as u32,
            gl_api_major: 0,
            gl_api_minor: 0,
            has_gl_ext_memory_object_fd: 0,
            has_gl_ext_semaphore_fd: 0,
            context_generation: 0,
            share_group_generation: 0,
            num_device_uuids: 0,
            _reserved: 0,
            device_uuids: [[0; 16]; 4],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtRendererCapabilities {
    pub abi_version: u32,
    pub struct_size: u32,
    pub vulkan_available: u32,
    pub opaque_fd_gl_supported: u32,
    pub dmabuf_supported: u32,
    pub memory_fallback_supported: u32,
    pub has_ext_memory_fd: u32,
    pub has_ext_semaphore_fd: u32,
    pub has_get_physical_device_properties2: u32,
    pub has_dedicated_allocation: u32,
    pub has_bidirectional_binary_semaphore: u32,
    pub requires_dedicated_allocation: u32,
    pub format_supported: u32,
    pub gl_internal_format: u32,
    pub image_tiling: u32,
    pub image_usage_flags: u32,
    pub reject_reason: u32,
    pub selected_content_backend: u32,
    pub selected_transport: u32,
    pub selected_gtk_renderer: u32,
    pub gl_uuid_matched: u32,
    pub max_surface_slots: u32,
    pub max_open_fds: u32,
    pub max_quarantined_batches: u32,
    pub device_local_budget_bytes: u64,
    pub host_staging_budget_bytes: u64,
    pub vulkan_device_uuid: [u8; 16],
    pub reject_detail: [c_char; 128],
}

impl Default for AtRendererCapabilities {
    fn default() -> Self {
        Self {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: size_of::<Self>() as u32,
            vulkan_available: 0,
            opaque_fd_gl_supported: 0,
            dmabuf_supported: 0,
            memory_fallback_supported: 1,
            has_ext_memory_fd: 0,
            has_ext_semaphore_fd: 0,
            has_get_physical_device_properties2: 0,
            has_dedicated_allocation: 0,
            has_bidirectional_binary_semaphore: 0,
            requires_dedicated_allocation: 0,
            format_supported: 0,
            gl_internal_format: 0,
            image_tiling: AtImageTiling::Optimal as u32,
            image_usage_flags: 0,
            reject_reason: AtCapabilityRejectReason::None as u32,
            selected_content_backend: AtContentBackend::Auto as u32,
            selected_transport: AtTransportKind::Memory as u32,
            selected_gtk_renderer: AtGtkRendererKind::Auto as u32,
            gl_uuid_matched: 0,
            max_surface_slots: AT_DEFAULT_MAX_BUFFER_POOL,
            max_open_fds: 0,
            max_quarantined_batches: 0,
            device_local_budget_bytes: 0,
            host_staging_budget_bytes: 0,
            vulkan_device_uuid: [0; 16],
            reject_detail: [0; 128],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct AtOpaqueFdGlDesc {
    pub abi_version: u32,
    pub struct_size: u32,
    pub surface_id: u64,
    pub sequence: u64,
    pub resize_generation: u64,
    pub allocation_generation: u64,
    pub import_generation: u64,
    pub lease_id: u64,
    pub extent: AtExtent,
    pub scale_factor: f64,
    pub kind: u32,
    pub slot_index: u32,
    pub pixel_format: u32,
    pub vulkan_format: u32,
    pub gl_internal_format: u32,
    pub tiling: u32,
    pub samples: u32,
    pub mip_levels: u32,
    pub alpha_mode: u32,
    pub color_space: u32,
    pub orientation: u32,
    pub dedicated_allocation: u32,
    pub device_uuid: [u8; 16],
    pub allocation_size: u64,
    pub binding_offset: u64,
    pub memory_fd: c_int,
    pub producer_sync_kind: u32,
    pub producer_sync_fd: c_int,
    pub consumer_sync_kind: u32,
    pub consumer_sync_fd: c_int,
    pub released_layout: u32,
    pub src_queue_family_index: u32,
    pub dst_queue_family_index: u32,
    pub damage_count: u32,
    pub _reserved: u32,
    pub damage_rects: *const AtRect,
    pub user_data: *mut c_void,
    pub release: Option<AtReleaseCallback>,
    pub _internal_handle: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtConsumerCompletion {
    pub abi_version: u32,
    pub struct_size: u32,
    pub surface_id: u64,
    pub resize_generation: u64,
    pub allocation_generation: u64,
    pub sequence: u64,
    pub lease_id: u64,
    pub slot_index: u32,
    pub cancelled: u32,
    pub sync_kind: u32,
    pub sync_fd: c_int,
}

impl Default for AtConsumerCompletion {
    fn default() -> Self {
        Self {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: size_of::<Self>() as u32,
            surface_id: 0,
            resize_generation: 0,
            allocation_generation: 0,
            sequence: 0,
            lease_id: 0,
            slot_index: 0,
            cancelled: 0,
            sync_kind: AtSyncHandleKind::None as u32,
            sync_fd: -1,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtSurfaceStats {
    pub abi_version: u32,
    pub struct_size: u32,
    pub surface_id: u64,
    pub resize_generation: u64,
    pub sequence_counter: u64,
    pub allocated_slots: u32,
    pub active_leases: u32,
    pub pending_ready_frames: u32,
    pub coalesced_frames: u32,
    pub dropped_frames: u32,
    pub quarantined_slots: u32,
    pub slot_states: [u32; 4],
    pub open_fds: u32,
    pub full_redraw_fallbacks: u32,
    pub host_bytes_allocated: u64,
    pub device_bytes_allocated: u64,
    pub old_generation_bytes_retained: u64,
    pub diagnostic_readback_bytes: u64,
    pub gpu_copy_bytes: u64,
}

impl Default for AtSurfaceStats {
    fn default() -> Self {
        Self {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: size_of::<Self>() as u32,
            surface_id: 0,
            resize_generation: 0,
            sequence_counter: 0,
            allocated_slots: 0,
            active_leases: 0,
            pending_ready_frames: 0,
            coalesced_frames: 0,
            dropped_frames: 0,
            quarantined_slots: 0,
            slot_states: [0; 4],
            open_fds: 0,
            full_redraw_fallbacks: 0,
            host_bytes_allocated: 0,
            device_bytes_allocated: 0,
            old_generation_bytes_retained: 0,
            diagnostic_readback_bytes: 0,
            gpu_copy_bytes: 0,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtRendererStats {
    pub abi_version: u32,
    pub struct_size: u32,
    pub active_surfaces: u32,
    pub open_fds: u32,
    pub quarantined_batches: u32,
    pub device_lost: u32,
    pub accelerated_halted: u32,
    pub _reserved: u32,
    pub host_bytes_allocated: u64,
    pub device_bytes_allocated: u64,
    pub quarantined_bytes: u64,
    pub original_upload_bytes: u64,
    pub diagnostic_readback_bytes: u64,
    pub gpu_copy_bytes: u64,
    pub retired_batches: u64,
}

impl Default for AtRendererStats {
    fn default() -> Self {
        Self {
            abi_version: AT_RENDERER_ABI_VERSION,
            struct_size: size_of::<Self>() as u32,
            active_surfaces: 0,
            open_fds: 0,
            quarantined_batches: 0,
            device_lost: 0,
            accelerated_halted: 0,
            _reserved: 0,
            host_bytes_allocated: 0,
            device_bytes_allocated: 0,
            quarantined_bytes: 0,
            original_upload_bytes: 0,
            diagnostic_readback_bytes: 0,
            gpu_copy_bytes: 0,
            retired_batches: 0,
        }
    }
}

pub fn dup_fd_cloexec(fd: c_int) -> Result<OwnedFd, AtResult> {
    if fd < 0 {
        return Err(AtResult::InvalidArgument);
    }
    // SAFETY: Caller-provided fd is checked non-negative; try_clone_to_owned uses
    // fcntl(F_DUPFD_CLOEXEC) and returns EBADF on closed/invalid descriptors without
    // taking ownership of the caller's fd.
    let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
    borrowed
        .try_clone_to_owned()
        .map_err(|_| AtResult::InvalidArgument)
}

pub fn is_valid_fd(fd: c_int) -> bool {
    dup_fd_cloexec(fd).is_ok()
}

pub fn validate_route_policy(policy: &AtRoutePolicy) -> Result<(), AtResult> {
    if policy.abi_version != AT_RENDERER_ABI_VERSION
        || policy.struct_size != size_of::<AtRoutePolicy>() as u32
    {
        return Err(AtResult::InvalidArgument);
    }
    if policy.mode > AtRouteMode::OpenGl as u32
        || policy.content_backend > AtContentBackend::OpenGl as u32
        || policy.preferred_transport > AtTransportKind::Memory as u32
        || policy.gtk_renderer > AtGtkRendererKind::Cairo as u32
        || policy.strict_no_backend_fallback > 1
        || policy.strict_no_transport_fallback > 1
    {
        return Err(AtResult::InvalidArgument);
    }
    Ok(())
}

pub fn validate_gl_context_probe(probe: &AtGlContextProbe) -> Result<(), AtResult> {
    if probe.abi_version != AT_RENDERER_ABI_VERSION
        || probe.struct_size != size_of::<AtGlContextProbe>() as u32
    {
        return Err(AtResult::InvalidArgument);
    }
    if probe.has_gl_ext_memory_object_fd > 1
        || probe.has_gl_ext_semaphore_fd > 1
        || probe.num_device_uuids > 4
    {
        return Err(AtResult::InvalidArgument);
    }
    Ok(())
}

pub fn validate_sync_field(sync_kind: u32, sync_fd: c_int) -> Result<(), AtResult> {
    if sync_kind == AtSyncHandleKind::None as u32 {
        if sync_fd >= 0 {
            return Err(AtResult::InvalidArgument);
        }
        return Ok(());
    }
    if sync_kind != AtSyncHandleKind::OpaqueBinarySemaphoreFd as u32
        && sync_kind != AtSyncHandleKind::SyncFileFd as u32
    {
        return Err(AtResult::InvalidArgument);
    }
    if !is_valid_fd(sync_fd) {
        return Err(AtResult::InvalidArgument);
    }
    Ok(())
}

pub fn validate_opaque_fd_gl_desc(desc: &AtOpaqueFdGlDesc) -> Result<(), AtResult> {
    if desc.abi_version != AT_RENDERER_ABI_VERSION
        || desc.struct_size != size_of::<AtOpaqueFdGlDesc>() as u32
    {
        return Err(AtResult::InvalidArgument);
    }
    if desc.kind != AtFrameKind::OpaqueFdGl as u32 || desc.surface_id == 0 {
        return Err(AtResult::InvalidArgument);
    }
    if desc.extent.width == 0
        || desc.extent.height == 0
        || !desc.scale_factor.is_finite()
        || desc.scale_factor <= 0.0
    {
        return Err(AtResult::InvalidArgument);
    }
    let logical_bytes = desc
        .extent
        .width
        .checked_mul(desc.extent.height)
        .and_then(|px| px.checked_mul(4))
        .ok_or(AtResult::InvalidArgument)?;
    if logical_bytes > AT_MAX_FRAME_BYTES {
        return Err(AtResult::InvalidArgument);
    }
    if desc.slot_index >= AT_DEFAULT_MAX_BUFFER_POOL {
        return Err(AtResult::InvalidArgument);
    }
    let format_ok = match desc.pixel_format {
        x if x == AtPixelFormat::Bgra8 as u32 => {
            desc.vulkan_format == AT_VK_FORMAT_B8G8R8A8_UNORM
                && desc.gl_internal_format == AT_GL_BGRA8_EXT
        }
        x if x == AtPixelFormat::Rgba8 as u32 => {
            desc.vulkan_format == AT_VK_FORMAT_R8G8B8A8_UNORM
                && desc.gl_internal_format == AT_GL_RGBA8
        }
        _ => false,
    };
    if !format_ok {
        return Err(AtResult::InvalidArgument);
    }
    if desc.tiling > AtImageTiling::Linear as u32 || desc.samples != 1 || desc.mip_levels != 1 {
        return Err(AtResult::InvalidArgument);
    }
    if desc.alpha_mode > AtAlphaMode::Opaque as u32
        || (desc.color_space != AtColorSpace::Srgb as u32
            && desc.color_space != AtColorSpace::Linear as u32)
        || (desc.orientation != AtOrientation::TopLeft as u32
            && desc.orientation != AtOrientation::BottomLeft as u32)
        || desc.dedicated_allocation > 1
    {
        return Err(AtResult::InvalidArgument);
    }
    if desc.device_uuid == [0u8; 16] {
        return Err(AtResult::InvalidArgument);
    }
    if desc.allocation_size == 0 || desc.binding_offset >= desc.allocation_size {
        return Err(AtResult::InvalidArgument);
    }
    let usable_bytes = desc
        .allocation_size
        .checked_sub(desc.binding_offset)
        .ok_or(AtResult::InvalidArgument)?;
    if usable_bytes < u64::from(logical_bytes) {
        return Err(AtResult::InvalidArgument);
    }
    if !is_valid_fd(desc.memory_fd) {
        return Err(AtResult::InvalidArgument);
    }
    validate_sync_field(desc.producer_sync_kind, desc.producer_sync_fd)?;
    validate_sync_field(desc.consumer_sync_kind, desc.consumer_sync_fd)?;
    if desc.released_layout != AT_VK_IMAGE_LAYOUT_GENERAL {
        return Err(AtResult::InvalidArgument);
    }
    if desc.damage_count > AT_MAX_DAMAGE_RECTS
        || (desc.damage_count > 0 && desc.damage_rects.is_null())
    {
        return Err(AtResult::InvalidArgument);
    }
    Ok(())
}

pub fn validate_consumer_completion(completion: &AtConsumerCompletion) -> Result<(), AtResult> {
    if completion.abi_version != AT_RENDERER_ABI_VERSION
        || completion.struct_size != size_of::<AtConsumerCompletion>() as u32
    {
        return Err(AtResult::InvalidArgument);
    }
    if completion.surface_id == 0
        || completion.slot_index >= AT_DEFAULT_MAX_BUFFER_POOL
        || completion.cancelled > 1
    {
        return Err(AtResult::InvalidArgument);
    }
    validate_sync_field(completion.sync_kind, completion.sync_fd)?;
    Ok(())
}
